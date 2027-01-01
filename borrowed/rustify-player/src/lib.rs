//! Self-contained background player service: track loading/caching/decoding and
//! audio output. `gravify-engine` owns queue, shuffle, repeat and autoplay; this
//! crate plays the current track and prefetches the queued next track.

mod level;
mod loader;
mod slow;

#[cfg(feature = "lab")]
pub use loader::{LabOpen, LabStream};
use loader::{Load, Loaded, Loader};
pub use rustify_audio::Tune;
use rustify_audio::{Blend, EqShared, Player as AudioOutput, StreamDecoder, Way, EQ_BANDS};
use gravify_log::{note, trouble};
use rustify_core::catalog::Track;
use rustify_core::{
    loudness::Levels, ApiClient, AudioCache, AuthSession, Loudness, SongLoudness, SpClient,
    SpotifyError, VolumeLevel,
};
use slow::Slow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How many consecutive license-restricted tracks auto-advance may skip before
/// stopping with the last error.
const MAX_AUTO_SKIPS: u8 = 8;
/// Maximum time without progress while waiting for a track to start.
const TRACK_LOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// So many times longer somebody who has heard the start of a song waits for the rest: the loader looks for a new
/// connection meanwhile.
const PATIENCE_WITHIN: u32 = 3;
/// A song that stands for so long while it arrives is shown as one that loads.
const STANDS: Duration = Duration::from_millis(500);
/// An output that takes nothing for so long is worth a line in the log.
/// After twice that time it is opened again.
const MUTE: Duration = Duration::from_secs(3);
/// Milliseconds between the tries to open an output that refuses. Bluetooth headphones need some seconds.
const OUTPUT_WAITS: [u64; 5] = if cfg!(test) { [20; 5] } else { [300, 700, 1500, 3000, 5000] };
/// How long before a blend the next song is fetched, and how long before its decoder starts.
const BLEND_FETCH_MS: u64 = 20_000;
const BLEND_OPEN_MS: u64 = 8_000;

fn license_restricted(err: &SpotifyError) -> bool {
    matches!(err, SpotifyError::Status { status, .. } if *status == 403)
}

fn load_timed_out(err: &SpotifyError) -> bool {
    matches!(err, SpotifyError::Io(e) if e.kind() == std::io::ErrorKind::TimedOut)
}

/// Whether Spotify can be asked for it. The address of a song on this PC tells what lies there.
fn can_load(uri: &str) -> bool {
    uri.starts_with("spotify:") && !uri.starts_with("spotify:local:")
}

fn is_local(uri: &str) -> bool {
    uri.starts_with("spotify:local:")
}

/// Where a song is that none of Spotify's servers has.
pub enum Found {
    /// On this PC.
    Here(PathBuf),
    /// On its way from another one, and what kind of file it is.
    Comes(Arc<rustify_audio::GrowingAudio>, &'static str),
}

/// Finds the song with such an address. It may read folders and wait, so it is asked on a thread of its own.
pub type Files = Arc<dyn Fn(&str) -> Option<Found> + Send + Sync>;

/// The number of a format that is none of Spotify's.
const OTHER_FORMAT: u32 = u32::MAX;

/// `ms`, but not behind the end of a song that is `length` long. 0 is a length that nobody knows yet: the name of the song
/// is on the way, and an Ogg file tells it only when all of it is there.
fn within(ms: u64, length: u64) -> u64 {
    if length == 0 {
        ms
    } else {
        ms.min(length)
    }
}

fn open_local(files: &Files, uri: &str) -> Result<(u32, StreamDecoder), String> {
    let audio = match files(uri).ok_or("this file is not there")? {
        Found::Here(path) => StreamDecoder::file(&path)?,
        Found::Comes(audio, kind) => StreamDecoder::arriving(audio, kind)?,
    };
    Ok((OTHER_FORMAT, audio))
}

/// Whether a stored file is another song than `track`. Earlier versions kept what Spotify
/// offered for a song that is gone without looking at it, and the length tells them apart.
fn is_other_song(track: &Track, audio: &StreamDecoder) -> bool {
    let (wanted, stored) = (track.duration_ms, audio.duration_ms());
    !track.playable && wanted > 0 && stored > 0 && wanted.abs_diff(stored) > 5_000
}

fn relinked_uris() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn known_relink(uri: &str) -> Option<String> {
    relinked_uris().lock().ok()?.get(uri).cloned()
}

async fn resolve_track_uri(sp: &SpClient, uri: &str) -> String {
    if !uri.starts_with("spotify:track:") {
        return uri.to_string();
    }
    if let Some(resolved) = known_relink(uri) {
        return resolved;
    }
    // Without an answer nothing is kept, so the next try asks again.
    let Ok(resolved) = sp.resolved_track_uri(uri).await else {
        return uri.to_string();
    };
    if let Ok(mut guard) = relinked_uris().lock() {
        // A track that needs no relink stays without one for this run.
        guard.insert(
            uri.to_string(),
            resolved.clone().unwrap_or_else(|| uri.to_string()),
        );
        if let Some(resolved) = &resolved {
            guard.insert(resolved.clone(), resolved.clone());
        }
    }
    resolved.unwrap_or_else(|| uri.to_string())
}

#[derive(Clone)]
pub struct PlayerState {
    pub now_playing: Option<Track>,
    pub context_uri: String,
    pub audio_loading: bool,
    pub playing: bool,
    pub paused: bool,
    pub position_ms: u64,
    /// Changes on every track start, even for two occurrences of the same URI.
    pub playback_generation: u64,
    /// Changes on a confirmed transport discontinuity, including short seeks.
    pub seek_serial: u64,
    pub duration_ms: u64,
    pub volume: f32,
    /// How fast podcasts are played.
    pub pace: f32,
    /// How fast the song that plays now goes on.
    pub tempo: f32,
    /// Two songs are blending in the output right now.
    pub mixing: bool,
    pub error_serial: u64,
    pub error: Option<String>,
    /// A short message about a track that was skipped, such as after it took too long to load.
    pub notice_serial: u64,
    pub notice: Option<String>,
    /// Counts how often the output did not open, also after some time. The song waits where it was.
    pub mute_serial: u64,
    /// Audio format number of the stream that is playing, when known.
    pub stream_format: Option<u32>,
    /// Sample rate in Hz of the stream that is playing, or 0 when unknown.
    pub sample_rate: u32,
    /// Number of output underruns (decoder buffer starvations or silent-clock slips).
    pub underruns: u64,
    /// What the last track was played through. Empty before the first one.
    pub audio_backend: &'static str,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            now_playing: None,
            context_uri: String::new(),
            audio_loading: false,
            playing: false,
            paused: false,
            position_ms: 0,
            playback_generation: 0,
            seek_serial: 0,
            duration_ms: 0,
            volume: 0.8,
            pace: 1.,
            tempo: 1.,
            mixing: false,
            error_serial: 0,
            error: None,
            notice_serial: 0,
            notice: None,
            mute_serial: 0,
            stream_format: None,
            sample_rate: 0,
            underruns: 0,
            audio_backend: "",
        }
    }
}

impl PlayerState {
    /// How fast what plays now goes on.
    pub fn speed(&self) -> f32 {
        if self.now_playing.as_ref().is_some_and(is_speech) {
            self.pace
        } else {
            self.tempo
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing && !self.paused && self.now_playing.is_some()
    }

    /// Whether it plays, or will as soon as the song is there.
    pub fn is_on(&self) -> bool {
        (self.playing || self.audio_loading) && !self.paused && self.now_playing.is_some()
    }
}

/// The key and tempo a song is to be played in. It is asked for each song by itself, so no song ever plays with the
/// setting of another one.
pub type Tunes = Arc<dyn Fn(&str) -> Tune + Send + Sync>;

/// Commands accepted by the player service.
pub enum PlayerCommand {
    PlayContext {
        uri: String,
        tracks: Vec<Track>,
        start: usize,
    },
    SetPaused(bool),
    LoadPaused {
        track: Track,
        position_ms: u64,
    },
    Next,
    SeekMs(u64),
    SetVolume(f32),
    SetEqualizer {
        enabled: bool,
        gains: [f32; EQ_BANDS],
    },
    /// Plays all songs equally loud, or as they are.
    Normalize(Option<VolumeLevel>),
    /// Pairs of `(outgoing_uri, incoming_uri)` to blend in `context_uri`. An empty map turns it off.
    SetMix {
        context_uri: String,
        blends: HashMap<(String, String), Blend>,
    },
    /// The default output for `None`. With `true` no other program can use it meanwhile.
    SetOutput(Option<String>, bool),
    /// The next song begins right after the last sound of this one, unless they blend.
    SetGapless(bool),
    /// Asks for smaller files while the connection is too slow for the chosen quality.
    AdaptQuality(bool),
    ClearQueue,
    PlayNext(Track),
    /// The length of a song that was asked for before anybody knew it.
    Length { uri: String, ms: u64 },
    /// How fast podcasts are played.
    SetPace(f32),
    /// The key and tempo of each song.
    SetTunes(Tunes),
    Stop,
}

/// Whether this is an episode, which can be played faster.
fn is_speech(t: &Track) -> bool {
    t.uri.starts_with("spotify:episode:")
}

#[derive(Default)]
struct PlaybackNotifier {
    callback: OnceLock<Box<dyn Fn() + Send + Sync>>,
    queued: AtomicBool,
}

impl PlaybackNotifier {
    fn notify(&self) {
        if let Some(wake) = self.callback.get() {
            if !self.queued.swap(true, Ordering::AcqRel) {
                wake()
            }
        }
    }

    fn acknowledge(&self) {
        self.queued.store(false, Ordering::Release);
    }
}

type PlaybackWake = Arc<PlaybackNotifier>;

/// A handle to the background player service.
#[derive(Clone)]
pub struct Player {
    tx: Sender<PlayerCommand>,
    shared: Arc<Mutex<Arc<PlayerState>>>,
    eq: Arc<EqShared>,
    playback_wake: PlaybackWake,
}

impl Player {
    pub fn spawn_with(session: AuthSession, cache: AudioCache, device_id: String) -> Self {
        Self::spawn(session, cache, device_id, Arc::new(|_| None))
    }

    /// Plays songs of this PC too, where `files` finds them.
    pub fn spawn(session: AuthSession, cache: AudioCache, device_id: String, files: Files) -> Self {
        let (tx, rx) = mpsc::channel::<PlayerCommand>();
        let shared = Arc::new(Mutex::new(Arc::new(PlayerState::default())));
        let shared2 = shared.clone();
        let eq = Arc::new(EqShared::new());
        let eq2 = eq.clone();
        let playback_wake = PlaybackWake::default();
        let engine_wake = playback_wake.clone();
        let account = session.username().unwrap_or_default();
        std::thread::spawn(move || {
            rustify_core::spclient::restore_format_access(cache.dir(), &account);
            let loader = match Loader::new(ApiClient::from_session(&session), cache.clone(), device_id) {
                Ok(loader) => loader,
                Err(e) => {
                    trouble!("player", "no runtime: {e}");
                    return;
                }
            };
            let sp = loader.sp.clone();
            loader.spawn(async move { sp.warm_up().await });
            let mut engine = Engine::new(shared2, rx, loader, cache, eq2);
            engine.playback_wake = engine_wake;
            engine.files = files;
            engine.run();
        });
        Self {
            tx,
            shared,
            eq,
            playback_wake,
        }
    }

    /// Spawns a player wired to a fake loader and custom timings for silent lab tests (no live requests).
    #[cfg(feature = "lab")]
    pub fn spawn_lab(
        session: AuthSession,
        cache: AudioCache,
        device_id: String,
        files: Files,
        hook: LabOpen,
        load_timeout: Duration,
        long_wait: Duration,
        calm: Duration,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<PlayerCommand>();
        let shared = Arc::new(Mutex::new(Arc::new(PlayerState::default())));
        let shared2 = shared.clone();
        let eq = Arc::new(EqShared::new());
        let eq2 = eq.clone();
        let playback_wake = PlaybackWake::default();
        let engine_wake = playback_wake.clone();
        std::thread::spawn(move || {
            let mut loader = match Loader::new(ApiClient::from_session(&session), cache.clone(), device_id) {
                Ok(loader) => loader,
                Err(e) => {
                    trouble!("player", "no runtime: {e}");
                    return;
                }
            };
            loader.lab = Some(hook);
            let mut engine = Engine::new(shared2, rx, loader, cache, eq2);
            engine.playback_wake = engine_wake;
            engine.files = files;
            engine.load_timeout = load_timeout;
            engine.slow.set_timings(long_wait, calm);
            engine.run();
        });
        Self {
            tx,
            shared,
            eq,
            playback_wake,
        }
    }

    pub fn equalizer(&self) -> &EqShared {
        &self.eq
    }

    /// Plays all songs equally loud, or as they are.
    pub fn normalize(&self, level: Option<VolumeLevel>) {
        self.send(PlayerCommand::Normalize(level));
    }

    /// Wake the event loop on transport changes, not on normal playback ticks.
    /// The callback runs on the player thread, after the new snapshot is available.
    pub fn on_playback_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.playback_wake.callback.set(Box::new(wake));
    }

    /// The event-loop handler acknowledges before reading the newest snapshot.
    /// Changes racing with that read can therefore wake it again.
    pub fn acknowledge_playback_change(&self) {
        self.playback_wake.acknowledge();
    }

    /// Cheap snapshot of the full player state.
    pub fn snapshot(&self) -> Arc<PlayerState> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn send(&self, cmd: PlayerCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn play_context(&self, uri: String, tracks: Vec<Track>, start: usize) {
        self.send(PlayerCommand::PlayContext { uri, tracks, start });
    }

    pub fn next(&self) {
        self.send(PlayerCommand::Next);
    }

    pub fn seek_ms(&self, ms: u64) {
        self.send(PlayerCommand::SeekMs(ms));
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(PlayerCommand::SetVolume(volume));
    }

    pub fn stop(&self) {
        self.send(PlayerCommand::Stop);
    }
}

/// Minimal track queue for the current item and prefetched follow-up.
#[derive(Default)]
struct QueueModel {
    context_tracks: Vec<Track>,
    context_uri: String,
    context_index: usize,
    up_next: Vec<Track>,
    /// Songs Spotify said cannot be played, and that indeed could not.
    broken: HashSet<String>,
    mix_context: String,
    blends: HashMap<(String, String), Blend>,
    gapless: bool,
}

impl QueueModel {
    fn new() -> Self {
        Self::default()
    }

    fn is_blocked(&self, track: &Track) -> bool {
        self.broken.contains(&track.uri)
    }

    fn set_context(&mut self, uri: String, tracks: Vec<Track>, start: usize) {
        if tracks.is_empty() {
            return;
        }
        let start = start.min(tracks.len() - 1);
        self.context_tracks = tracks;
        self.context_uri = uri;
        self.context_index = start;
        self.up_next.clear();
        self.broken.clear();
    }

    fn current_track(&self) -> Option<Track> {
        self.context_tracks.get(self.context_index).cloned()
    }

    fn next_track(&mut self) -> Option<Track> {
        while let Some(track) = self.up_next.first().cloned() {
            self.up_next.remove(0);
            if track.is_playable() && !self.is_blocked(&track) {
                return Some(track);
            }
        }
        let len = self.context_tracks.len();
        while self.context_index + 1 < len {
            self.context_index += 1;
            if let Some(track) = self.context_tracks.get(self.context_index) {
                if track.is_playable() && !self.is_blocked(track) {
                    return Some(track.clone());
                }
            }
        }
        None
    }

    fn peek_next(&self) -> Option<&Track> {
        let plays = |t: &&Track| t.is_playable() && !self.is_blocked(t);
        if let Some(track) = self.up_next.iter().find(plays) {
            return Some(track);
        }
        self.context_tracks
            .get(self.context_index + 1..)?
            .iter()
            .find(plays)
    }

    fn play_next(&mut self, track: Track) {
        self.up_next.insert(0, track);
    }

    /// The song `current` is to be blended into, and how.
    fn next_blend(&self, current: &Track) -> Option<(&Track, Blend)> {
        if self.blends.is_empty() || self.context_uri != self.mix_context {
            return None;
        }
        let next = self.peek_next()?;
        let blend = self.blends.get(&(current.uri.clone(), next.uri.clone()))?;
        Some((next, *blend))
    }

    /// The song that begins right after the last sound of `current`.
    fn next_join(&self, current: &Track) -> Option<&Track> {
        let next = self.peek_next().filter(|_| self.gapless)?;
        (!is_speech(current) && !is_speech(next)).then_some(next)
    }

    /// Advances to a song that already plays. The queue may have changed since it was chosen.
    fn advance_to(&mut self, uri: &str) {
        if self.peek_next().is_some_and(|t| t.uri == uri) {
            self.next_track();
        } else if let Some(i) = self.up_next.iter().position(|t| t.uri == uri) {
            self.up_next.drain(..=i);
        } else if let Some(i) = self
            .context_tracks
            .get(self.context_index + 1..)
            .and_then(|rest| rest.iter().position(|t| t.uri == uri))
        {
            self.up_next.clear();
            self.context_index += 1 + i;
        }
    }
}

struct ComingSong {
    track: Track,
    /// `None` when it begins after the last sound of the current one.
    blend: Option<Blend>,
    way: Way,
    stage: ComingStage,
}

enum ComingStage {
    Fetching,
    Opening(Receiver<Result<(u32, StreamDecoder), String>>),
    Ready(u32, u32),
    Failed,
}

struct Engine {
    shared: Arc<Mutex<Arc<PlayerState>>>,
    playback_wake: PlaybackWake,
    rx: Receiver<PlayerCommand>,
    loader: Loader,
    /// The download behind the current track, if it did not come from the cache.
    active: Option<Arc<Load>>,
    cache: AudioCache,
    queue: QueueModel,
    state: PlayerState,
    player: Option<AudioOutput>,
    pending: Option<Track>,
    pending_seek: Option<u64>,
    /// A delayed user seek must not be reported before the selected track accepts it.
    pending_seek_notify: bool,
    stop_requested: bool,
    eq: Arc<EqShared>,
    /// The device, and whether it is ours alone.
    output: (Option<String>, bool),
    files: Files,
    slow: Slow,
    coming: Option<ComingSong>,
    normalize: Option<VolumeLevel>,
    tunes: Option<Tunes>,
    levels: Arc<Levels>,
    /// The state of `levels` that is in the sound.
    levels_seen: u64,
    /// Songs whose loudness was or is being measured since the start.
    measured: HashSet<String>,
    /// The pending track was chosen by playback finishing, not by a user action.
    pending_auto: bool,
    auto_skips: u8,
    load_timeout: Duration,
    /// See [`MUTE`].
    mute_after: Duration,
    device_losses: Vec<Instant>,
    /// How often in a row the output did not open, or took nothing.
    output_tries: usize,
    /// The usual way to the output failed or lost its device, so the songs go the other way from now on.
    own_output: bool,
}

fn transport_changed(old: &PlayerState, next: &PlayerState) -> bool {
    old.playback_generation != next.playback_generation
        || old.seek_serial != next.seek_serial
        || old.now_playing.as_ref().map(|t| &t.uri) != next.now_playing.as_ref().map(|t| &t.uri)
        || (old.playing, old.paused, old.audio_loading)
            != (next.playing, next.paused, next.audio_loading)
        || old.duration_ms != next.duration_ms
        || old.volume != next.volume
        || old.speed() != next.speed()
        || old.position_ms.abs_diff(next.position_ms) > 1500
}

impl Engine {
    fn new(
        shared: Arc<Mutex<Arc<PlayerState>>>,
        rx: Receiver<PlayerCommand>,
        loader: Loader,
        cache: AudioCache,
        eq: Arc<EqShared>,
    ) -> Self {
        Self {
            shared,
            playback_wake: PlaybackWake::default(),
            rx,
            loader,
            active: None,
            eq,
            output: Default::default(),
            files: Arc::new(|_| None),
            slow: Slow::default(),
            coming: None,
            levels: cache.levels(),
            levels_seen: 0,
            measured: HashSet::new(),
            normalize: Some(VolumeLevel::default()),
            tunes: None,
            cache,
            queue: QueueModel::new(),
            state: PlayerState::default(),
            player: None,
            pending: None,
            pending_seek: None,
            pending_seek_notify: false,
            stop_requested: false,
            pending_auto: false,
            auto_skips: 0,
            load_timeout: TRACK_LOAD_TIMEOUT,
            mute_after: MUTE,
            device_losses: Vec::new(),
            output_tries: 0,
            own_output: false,
        }
    }

    fn prefetch_uri(&mut self, uri: &str) {
        self.measure(uri);
        self.slow.relax();
        if !can_load(uri) || self.cache.open(uri).is_some() {
            return;
        }
        if self.state.is_playing()
            && self
                .state
                .now_playing
                .as_ref()
                .is_some_and(|t| t.uri == uri)
        {
            return;
        }
        self.loader.open(uri, false);
    }

    /// Warm the shared in-memory/disk cache for the next queue item in the
    /// background so auto-advance can start without a network round trip.
    fn prefetch_next(&mut self) {
        let Some(next) = self.queue.peek_next().cloned() else {
            return;
        };
        if next.duration_ms > 10 * 60 * 1000 {
            return;
        }
        self.prefetch_uri(&next.uri);
    }

    fn publish(&self) {
        let mut next = self.state.clone();
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        next.underruns = self.player.as_ref().map_or(0, AudioOutput::underruns);
        let wake = self.playback_wake.callback.get().is_some() && transport_changed(&g, &next);
        *g = Arc::new(next);
        drop(g);
        if wake {
            self.playback_wake.notify()
        }
    }

    /// Replace a pending position and its provenance together. A play/next
    /// that supersedes a seek must not inherit its notification.
    fn defer_seek(&mut self, position: Option<u64>, notify: bool) {
        self.pending_seek = position;
        self.pending_seek_notify = notify && position.is_some();
    }

    fn accept_seek(&mut self, position: u64, result: Result<(), String>, notify: bool) -> bool {
        if result.is_err() {
            return false;
        }
        if notify {
            self.state.seek_serial = self.state.seek_serial.wrapping_add(1);
        }
        self.state.position_ms = position;
        true
    }

    fn sync_queue_state(&mut self) {
        self.state.context_uri = self.queue.context_uri.clone();
        self.refresh_duration();
    }

    fn fade_player(&mut self) {
        // The next track can load while the old one fades out.
        if let Some(uri) = self.pending.as_ref().map(|t| t.uri.clone()) {
            self.start_load(&uri);
        }
        if let Some(player) = self.player.take() {
            player.fade_out(Duration::from_millis(190));
        }
        self.end_blend();
    }

    /// How long the player bar shows for a song: cut at the point where a mix takes over, so
    /// the outgoing song's scale ends when the incoming one starts, while its tail blends under.
    fn display_duration(&self, track: &Track, full: u64) -> u64 {
        if full == 0 || !self.queue.current_track().is_some_and(|c| c.uri == track.uri) {
            return full;
        }
        self.queue
            .next_blend(track)
            .map_or(full, |(_, blend)| blend.leave_ms.clamp(1, full))
    }

    /// The length the bar should show now, when it differs from the one it has.
    fn shown_duration(&self) -> Option<u64> {
        let track = self.state.now_playing.as_ref()?;
        let full = if track.duration_ms == 0 {
            self.player.as_ref().map_or(0, |p| p.total_ms())
        } else {
            track.duration_ms
        };
        let shown = self.display_duration(track, full);
        (shown > 0 && shown != self.state.duration_ms).then_some(shown)
    }

    /// Keeps the shown length equal to the transition the queue would take from here.
    fn refresh_duration(&mut self) -> bool {
        if let Some(shown) = self.shown_duration() {
            self.state.duration_ms = shown;
            return true;
        }
        false
    }

    /// Starts downloading a track that is not cached.
    fn start_load(&mut self, uri: &str) {
        self.release_load(Some(uri));
        self.slow.relax();
        if self.active.is_none() && can_load(uri) && self.cache.open(uri).is_none() {
            self.active = Some(self.loader.open(uri, true));
        }
    }

    /// Stops the current track's download unless it is `keep`.
    fn release_load(&mut self, keep: Option<&str>) {
        if let Some(load) = self.active.take() {
            if keep == Some(load.uri.as_str()) && !load.is_done() {
                self.active = Some(load);
            } else {
                self.loader.cancel(&load);
            }
        }
    }

    /// Opens a finished download. A file that does not play is deleted, so the
    /// track is fetched again instead of failing every time.
    fn open_cached(&self, uri: &str) -> Option<(u32, StreamDecoder)> {
        let (format, file) = self.cache.open(uri)?;
        self.cache.touch(uri);
        match StreamDecoder::cached(file) {
            Ok(decoder) => Some((format, decoder)),
            Err(e) => {
                trouble!("player", "a kept file does not play and goes: {uri}: {e}");
                self.cache.remove(uri);
                None
            }
        }
    }

    /// Waits for a download to become playable while commands keep working.
    /// `None` means another command took over.
    fn wait_for_load(&mut self, load: &Load) -> Option<Result<Loaded, SpotifyError>> {
        let mut progress = load.buffered_bytes();
        let began = Instant::now();
        let mut last_change = began;
        loop {
            // Commands that arrived during the last wait take priority over a timeout.
            if self.drain_load_commands(&mut last_change) {
                return None;
            }
            let buffered = load.buffered_bytes();
            if buffered != progress {
                last_change = Instant::now();
                progress = buffered;
            }
            let left = self.load_timeout.saturating_sub(last_change.elapsed());
            if let Some(res) = load.wait(left.min(Duration::from_millis(15))) {
                if res.is_ok() && began.elapsed() > self.slow.long_wait() {
                    self.slow.note(&load.uri);
                }
                return Some(res);
            }
            if left.is_zero() {
                self.slow.note(&load.uri);
                self.release_load(None);
                return Some(Err(SpotifyError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "track load timed out",
                ))));
            }
        }
    }

    /// Looks for a song on this PC while commands keep working. `None` means another command took over.
    fn wait_for_file(&mut self, uri: &str) -> Option<Option<(u32, StreamDecoder)>> {
        let (tx, rx) = mpsc::channel();
        let (files, uri) = (self.files.clone(), uri.to_owned());
        std::thread::spawn(move || {
            let _ = tx.send(open_local(&files, &uri));
        });
        loop {
            if self.drain_during_load() {
                return None;
            }
            match rx.recv_timeout(Duration::from_millis(15)) {
                Ok(Ok(found)) => return Some(Some(found)),
                Ok(Err(e)) => {
                    trouble!("player", "a local file does not play: {e}");
                    return Some(None);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Some(None),
            }
        }
    }

    /// Tells the UI that the current song was skipped while the next one loads.
    fn announce_skip(&mut self) {
        self.state.notice = Some("Skipped track: took too long to load".into());
        self.state.notice_serial = self.state.notice_serial.wrapping_add(1);
        self.publish();
    }

    /// Picks the track after one that cannot be played. Only for tracks the
    /// player chose itself: a track the user picked should report its error.
    fn skip_broken(&mut self, auto: bool, track: &Track) -> Option<Track> {
        if !auto {
            return None;
        }
        if !track.playable {
            // It was only a try. Not again, and any number of these may follow each other.
            self.queue.broken.insert(track.uri.clone());
        } else if self.auto_skips >= MAX_AUTO_SKIPS {
            return None;
        } else {
            self.auto_skips += 1;
        }
        let next = self.queue.next_track()?;
        self.sync_queue_state();
        Some(next)
    }

    /// The key and tempo of a song, or the speed of an episode.
    fn way(&self, track: &Track) -> Way {
        if is_speech(track) {
            return Way::Speech(self.state.pace);
        }
        self.tunes.as_ref().map_or(Way::PLAIN, |tunes| Way::Music(tunes(&track.uri))).clamped()
    }

    /// The song that is shown takes on what was chosen for it. Says whether its speed is another one now.
    fn tune(&mut self) -> bool {
        let Some(way) = self.state.now_playing.as_ref().map(|t| self.way(t)) else { return false };
        if let Some(player) = &self.player {
            player.set_way(way);
        }
        let tempo = if let Way::Music(_) = way { way.speed() as f32 } else { 1. };
        std::mem::replace(&mut self.state.tempo, tempo) != tempo
    }

    /// Milliseconds of the song that go by in `ms`.
    fn of_song(&self, ms: u64) -> u64 {
        (ms as f64 * f64::from(self.state.speed())) as u64
    }

    /// Forgets the coming song once the output that was to play it is gone.
    fn end_blend(&mut self) {
        self.coming = None;
        if self.state.mixing {
            self.state.mixing = false;
            self.publish();
        }
    }

    /// Gets the next song ready for its blend or for the end of this one, and takes it back when that is no longer wanted.
    fn prepare_blend(&mut self, pos: u64) {
        let Some(player) = &self.player else { return };
        if self.state.mixing {
            return;
        }
        let full = self.full_duration(0);
        let wanted = self.state.now_playing.as_ref().and_then(|current| {
            // At `leave_ms` itself the output is just about to begin.
            let near = |b: &Blend| pos <= b.leave_ms && b.leave_ms - pos <= self.of_song(BLEND_FETCH_MS);
            let blend = self.queue.next_blend(current).filter(|(_, b)| near(b)).map(|(t, b)| (t, Some(b)));
            let ends = || full.saturating_sub(pos) <= self.of_song(BLEND_FETCH_MS);
            let next = blend.or_else(|| self.queue.next_join(current).filter(|_| ends()).map(|t| (t, None)));
            next.map(|(track, blend)| (track, blend, self.way(track)))
        });
        let same = match (&self.coming, &wanted) {
            (Some(coming), Some((track, blend, way))) => {
                coming.track.uri == track.uri && coming.blend == *blend && coming.way == *way
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            let wanted = wanted.map(|(track, blend, way)| (track.clone(), blend, way));
            if !player.drop_next() {
                // It began just now, and runs to its end.
                return;
            }
            self.coming = None;
            if let Some((track, blend, way)) = wanted {
                self.prefetch_uri(&track.uri);
                self.coming = Some(ComingSong {
                    track,
                    blend,
                    way,
                    stage: ComingStage::Fetching,
                });
            }
        }
        let gain = self.coming.as_ref().map_or(1., |c| self.gain(&c.track.uri));
        let open = self.of_song(BLEND_OPEN_MS);
        let (Some(coming), Some(player)) = (&mut self.coming, &self.player) else {
            return;
        };
        match &coming.stage {
            ComingStage::Fetching
                if coming.blend.map_or(full, |b| b.leave_ms).saturating_sub(pos) <= open =>
            {
                let uri = coming.track.uri.clone();
                let (tx, rx) = mpsc::channel();
                if is_local(&uri) {
                    let files = self.files.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(open_local(&files, &uri));
                    });
                } else {
                    let Some((format, file)) = self
                        .cache
                        .open(&uri)
                        .or_else(|| self.cache.open(&known_relink(&uri)?))
                    else {
                        return;
                    };
                    std::thread::spawn(move || {
                        let _ = tx.send(StreamDecoder::cached(file).map(|audio| (format, audio)));
                    });
                }
                coming.stage = ComingStage::Opening(rx);
            }
            ComingStage::Opening(rx) => match rx.try_recv() {
                Ok(Ok((_, audio))) if is_other_song(&coming.track, &audio) => {
                    coming.stage = ComingStage::Failed
                }
                Ok(Ok((format, audio))) => {
                    let rate = audio.sample_rate();
                    let (audio, length_ms) = (audio.levelled(gain), coming.track.duration_ms);
                    let taken = match coming.blend {
                        Some(blend) => player.blend_into(audio, coming.way, length_ms, blend),
                        None => player.join(audio, coming.way, length_ms),
                    };
                    coming.stage =
                        if taken { ComingStage::Ready(format, rate) } else { ComingStage::Failed };
                }
                Err(TryRecvError::Empty) => {}
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => coming.stage = ComingStage::Failed,
            },
            _ => {}
        }
    }

    /// Keeps up with a blend in the output. `true` when the incoming song has become the current one.
    fn follow_blend(&mut self) -> bool {
        let Some(player) = &self.player else { return false };
        let coming = if player.take_handover() {
            self.coming.take()
        } else {
            None
        };
        let mixing = player.is_mixing();
        let mut changed = self.state.mixing != mixing;
        if !mixing && self.state.mixing {
            self.coming = None;
        }
        self.state.mixing = mixing;
        let handed_over = coming.is_some();
        if let Some(ComingSong { track, stage: ComingStage::Ready(format, sample_rate), .. }) = coming {
            note!("player", "{} takes over, format {format}, {sample_rate} Hz", track.uri);
            self.queue.advance_to(&track.uri);
            self.auto_skips = 0;
            self.state.playback_generation = self.state.playback_generation.wrapping_add(1);
            self.state.position_ms = player.position_ms();
            self.state.now_playing = Some(track.clone());
            let full = if track.duration_ms == 0 {
                player.total_ms()
            } else {
                track.duration_ms
            };
            self.state.duration_ms = self.display_duration(&track, full);
            self.state.stream_format = Some(format);
            self.state.sample_rate = sample_rate;
            self.state.error = None;
            self.sync_queue_state();
            changed = true;
            self.apply_gain();
            self.tune();
        }
        if changed {
            self.publish();
        }
        handed_over
    }
    fn fail(&mut self, message: String) {
        note!("player", "stopped at {} ms: {message}", self.state.position_ms);
        self.state.audio_loading = false;
        self.state.playing = false;
        self.state.paused = false;
        self.state.error = Some(message);
        self.state.error_serial = self.state.error_serial.wrapping_add(1);
        self.player = None;
        self.publish();
    }

    /// Takes a track queued by a command received while the previous load was
    /// in flight. Returns `false` when loading should stop.
    fn take_loaded_pending(&mut self, track: &mut Track, auto: &mut bool) -> bool {
        match self.pending.take() {
            Some(next) => {
                *auto = self.pending_auto;
                self.pending_auto = false;
                *track = next;
                true
            }
            None => false,
        }
    }

    fn start_pending(&mut self, mut track: Track) {
        // Load/decrypt/decode with command draining between blocking stages.
        let mut auto = self.pending_auto;
        self.pending_auto = false;
        'load: loop {
            track = self.begin_track(track);
            self.release_load(Some(&track.uri));
            let mut opened: Option<Result<(u32, StreamDecoder), SpotifyError>> =
                self.open_cached(&track.uri).map(Ok);
            if matches!(&opened, Some(Ok((_, audio))) if is_other_song(&track, audio)) {
                opened = None;
                self.cache.remove(&track.uri);
            }
            if opened.is_none() {
                self.start_load(&track.uri);
                // Finished between the two checks above.
                opened = self.open_cached(&track.uri).map(Ok);
            }
            let load = self.active.clone();
            let interrupted = match (&opened, load) {
                (None, Some(load)) => match self.wait_for_load(&load) {
                    Some(res) => {
                        opened = Some(match res {
                            Ok(Loaded::Cached(uri)) => self
                                .open_cached(&uri)
                                .map(Ok)
                                .unwrap_or_else(|| {
                                    Err(SpotifyError::Io(std::io::Error::other(
                                        "cache entry is not playable",
                                    )))
                                }),
                            Ok(Loaded::Stream(format, audio)) => {
                                match StreamDecoder::growing(audio) {
                                    Ok(decoder) => Ok((format, decoder)),
                                    Err(e) => {
                                        // The stream cannot be decoded; stop feeding it.
                                        self.release_load(None);
                                        self.cache.remove(&track.uri);
                                        self.fail(format!("Decode error: {e}"));
                                        return;
                                    }
                                }
                            }
                            Err(e) => Err(e),
                        });
                        false
                    }
                    None => true,
                },
                (None, None) if is_local(&track.uri) => match self.wait_for_file(&track.uri) {
                    Some(found) => {
                        opened = found.map(Ok);
                        false
                    }
                    None => true,
                },
                _ => self.drain_during_load(),
            };
            if interrupted {
                if self.take_loaded_pending(&mut track, &mut auto) {
                    continue 'load;
                }
                // A paused load goes on so that resuming is quick.
                if self.stop_requested {
                    self.release_load(None);
                }
                return;
            }
            match opened {
                Some(Ok((format, decoder))) => self.play_stream(track, format, decoder),
                Some(Err(e)) => {
                    let timed_out = load_timed_out(&e);
                    if license_restricted(&e) || !track.playable || timed_out {
                        if let Some(next) = self.skip_broken(auto, &track) {
                            note!("player", "{} is passed over: {e}", track.uri);
                            if timed_out {
                                self.announce_skip();
                            }
                            track = next;
                            continue 'load;
                        }
                    }
                    self.fail(format!("Playback error: {e}"));
                }
                None => {
                    if let Some(next) = self.skip_broken(auto, &track) {
                        note!("player", "{} is passed over: it cannot be played", track.uri);
                        track = next;
                        continue 'load;
                    }
                    self.fail("Playback error: this track cannot be played".into());
                }
            }
            return;
        }
    }

    fn play_stream(&mut self, track: Track, format: u32, audio: StreamDecoder) {
        let sample_rate = audio.sample_rate();
        self.measure(&track.uri);
        let from = if self.active.is_some() { "the download" } else { "the disk" };
        note!("player", "{} opens from {from}: format {format}, {sample_rate} Hz, {} ms", track.uri, audio.duration_ms());
        let output = AudioOutput::play_on(
            (self.output.0.as_deref(), self.output.1, self.own_output),
            audio.levelled(self.gain(&track.uri)),
            self.way(&track),
            track.duration_ms,
            self.eq.clone(),
            self.state.volume,
            &track.label,
        );
        self.start_output(output, track.duration_ms, format, sample_rate);
    }

    fn start_output(
        &mut self,
        output: Result<AudioOutput, String>,
        duration_ms: u64,
        format: u32,
        sample_rate: u32,
    ) {
        let player = match output {
            Ok(p) => p,
            Err(e) => return self.output_refused(&e),
        };
        let duration_ms = if duration_ms == 0 {
            player.total_ms()
        } else {
            duration_ms
        };
        let shown = self
            .state
            .now_playing
            .as_ref()
            .map(|track| self.display_duration(track, duration_ms))
            .filter(|ms| *ms > 0)
            .unwrap_or(duration_ms);
        self.auto_skips = 0;
        self.state.audio_loading = false;
        self.state.playing = true;
        self.state.paused = false;
        self.state.position_ms = 0;
        self.state.duration_ms = shown;
        self.state.stream_format = Some(format);
        self.state.sample_rate = sample_rate;
        self.state.audio_backend = player.backend();
        self.state.error = None;
        let notify_seek = std::mem::take(&mut self.pending_seek_notify);
        if let Some(ms) = self.pending_seek.take() {
            let target = within(ms, duration_ms);
            let _ = self.accept_seek(target, player.seek_ms(target), notify_seek);
        }
        self.publish();
        self.player = Some(player);
        self.run_active(duration_ms);
        self.end_blend();
    }

    /// A device that is just being connected does not open at once. That says nothing about the song, so the song waits
    /// for it, and stays where it is when it never comes.
    fn output_refused(&mut self, error: &str) {
        note!("player", "the output does not open: {error}");
        let Some(wait) = OUTPUT_WAITS.get(self.output_tries) else { return self.mute() };
        self.output_tries += 1;
        self.leave_the_usual_way();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(*wait) {
            if self.drain_during_load() {
                self.output_tries = 0;
                if self.stop_requested {
                    self.release_load(None);
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        self.pending = self.state.now_playing.clone();
        self.pending_auto = false;
    }

    /// On Windows the library that opens the usual device breaks when a device goes away: its listener leaves a thread of
    /// Windows in a mode in which Windows cannot open the usual device, and every later try may come to that thread. So
    /// gravify's own output takes over, which also follows the usual device by itself.
    fn leave_the_usual_way(&mut self) {
        if cfg!(windows) && !self.own_output {
            note!("player", "takes the other way to the output");
            self.own_output = true;
        }
    }

    /// Pauses at the same place, because nothing can be heard. The next press on play tries it again.
    fn mute(&mut self) {
        let at = self.pending_seek.unwrap_or(self.state.position_ms);
        note!("player", "waits at {at} ms for an output");
        self.output_tries = 0;
        self.player = None;
        self.defer_seek(Some(at), false);
        self.state.position_ms = at;
        self.state.audio_loading = false;
        self.state.playing = false;
        self.state.paused = true;
        self.state.mute_serial = self.state.mute_serial.wrapping_add(1);
        self.publish();
    }

    fn begin_track(&mut self, track: Track) -> Track {
        let at = self.pending_seek.unwrap_or_default();
        note!("player", "{} is to play from {at} ms, {} ms long", track.uri, track.duration_ms);
        self.state.playback_generation = self.state.playback_generation.wrapping_add(1);
        self.state.now_playing = Some(track.clone());
        self.state.audio_loading = true;
        self.state.playing = false;
        self.state.paused = false;
        self.state.position_ms = within(at, track.duration_ms);
        self.state.duration_ms = self.display_duration(&track, track.duration_ms);
        self.state.error = None;
        self.state.stream_format = None;
        self.state.sample_rate = 0;
        self.stop_requested = false;
        self.tune();
        self.publish();
        track
    }

    /// Drains commands while a track is loading. Returns `true` if the current
    /// load was superseded by a new playback request or a stop.
    fn drain_during_load(&mut self) -> bool {
        self.drain_load_commands(&mut Instant::now())
    }

    fn drain_load_commands(&mut self, last_change: &mut Instant) -> bool {
        let mut interrupted = false;
        // The track that was paused before it started.
        let mut held: Option<Track> = None;
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                PlayerCommand::PlayContext { uri, tracks, start } => {
                    self.queue.set_context(uri, tracks, start);
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    self.sync_queue_state();
                    if let Some(t) = self.queue.current_track() {
                        self.pending = Some(t);
                        self.defer_seek(None, false);
                        interrupted = true;
                    }
                }
                PlayerCommand::Next => {
                    if let Some(t) = self.queue.next_track() {
                        self.sync_queue_state();
                        self.pending = Some(t);
                        self.defer_seek(None, false);
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        interrupted = true;
                    }
                }
                // Pausing a track that has not started yet keeps it from
                // starting; resuming continues.
                PlayerCommand::SetPaused(false) if held.is_some() => {
                    self.pending = held.take();
                    self.pending_auto = false;
                    self.state.paused = false;
                    self.state.audio_loading = true;
                }
                cmd @ PlayerCommand::LoadPaused { .. } => {
                    self.apply_meta_command(cmd);
                    interrupted = true;
                }
                PlayerCommand::SetPaused(true) => {
                    held = self.pending.take().or_else(|| self.state.now_playing.clone());
                    self.state.now_playing = held.clone();
                    self.state.duration_ms = held.as_ref().map_or(0, |t| t.duration_ms);
                    self.state.playing = false;
                    self.state.paused = true;
                    self.state.audio_loading = false;
                    let target = self.pending_seek.unwrap_or_default();
                    let notify = std::mem::take(&mut self.pending_seek_notify);
                    let _ = self.accept_seek(target, Ok(()), notify);
                    interrupted = true;
                }
                PlayerCommand::Stop => {
                    self.pending = None;
                    self.defer_seek(None, false);
                    self.state.audio_loading = false;
                    self.state.playing = false;
                    self.state.paused = false;
                    self.stop_requested = true;
                    self.publish();
                    interrupted = true;
                }
                PlayerCommand::SeekMs(ms) => {
                    self.defer_seek(Some(ms), true);
                    *last_change = Instant::now();
                }
                other => {
                    self.apply_meta_command(other);
                }
            }
        }
        if interrupted {
            self.publish();
        }
        interrupted
    }

    /// Applies commands that don't need an active audio stream. Returns true if
    /// the command changed playback context / requested a new track.
    fn apply_meta_command(&mut self, cmd: PlayerCommand) -> bool {
        match cmd {
            PlayerCommand::SetVolume(v) => {
                self.state.volume = v.clamp(0.0, 1.5);
                self.publish();
            }
            PlayerCommand::SetEqualizer { enabled, gains } => {
                self.eq.set(enabled, &gains);
            }
            PlayerCommand::Normalize(level) => {
                self.normalize = level;
                if let Some(uri) = self.state.now_playing.as_ref().map(|t| t.uri.clone()) {
                    self.measure(&uri);
                }
                self.apply_gain();
            }
            PlayerCommand::SetGapless(on) => self.queue.gapless = on,
            PlayerCommand::AdaptQuality(on) => self.slow.set(on),
            PlayerCommand::SetOutput(id, alone) => {
                let output = (id, alone);
                if self.output == output {
                    return false;
                }
                self.output = output;
                self.output_tries = 0;
                if let Some(stream) = self.player.take() {
                    self.defer_seek(Some(stream.position_ms()), false);
                    stream.fade_out(Duration::from_millis(120));
                    self.end_blend();
                    if self.state.playing {
                        self.pending = self.state.now_playing.clone();
                        self.pending_auto = false;
                    }
                    return true;
                }
            }
            PlayerCommand::SetMix { context_uri, mut blends } => {
                // NaN equals nothing, so it would look like a change all the time.
                blends
                    .values_mut()
                    .filter(|b| b.speed.is_nan())
                    .for_each(|b| b.speed = 1.);
                self.queue.mix_context = context_uri;
                self.queue.blends = blends;
                if self.refresh_duration() {
                    self.publish();
                }
            }
            PlayerCommand::Length { uri, ms } => {
                let queued = self.queue.context_tracks.iter_mut().chain(&mut self.queue.up_next);
                let coming = self.coming.iter_mut().map(|coming| &mut coming.track);
                let songs = queued.chain(coming).chain(&mut self.state.now_playing);
                songs.filter(|t| t.uri == uri && t.duration_ms == 0).for_each(|t| t.duration_ms = ms);
                if self.refresh_duration() {
                    self.publish();
                }
            }
            PlayerCommand::ClearQueue => {
                self.queue.up_next.clear();
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::SetPace(pace) => {
                self.state.pace = if pace.is_finite() {
                    pace.clamp(0.5, 3.)
                } else {
                    1.
                };
                self.tune();
                self.publish();
            }
            PlayerCommand::SetTunes(tunes) => {
                self.tunes = Some(tunes);
                if self.tune() {
                    self.publish();
                }
            }
            PlayerCommand::PlayNext(t) => {
                self.queue.play_next(t);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::PlayContext { uri, tracks, start } => {
                self.queue.set_context(uri, tracks, start);
                self.auto_skips = 0;
                self.pending_auto = false;
                self.sync_queue_state();
                self.pending = self.queue.current_track();
                self.defer_seek(None, false);
                return true;
            }
            PlayerCommand::Next => {
                if let Some(t) = self.queue.next_track() {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.defer_seek(None, false);
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    return true;
                }
            }
            PlayerCommand::Stop => {
                self.pending = None;
                self.defer_seek(None, false);
                self.stop_requested = true;
                self.state.playing = false;
                self.state.paused = false;
                self.state.audio_loading = false;
                self.state.position_ms = 0;
                self.publish();
            }
            PlayerCommand::SetPaused(false)
                if !self.state.playing && !self.state.audio_loading =>
            {
                self.pending = self.state.now_playing.clone();
                self.pending_auto = false;
                return self.pending.is_some();
            }
            PlayerCommand::SetPaused(_) | PlayerCommand::SeekMs(_) => {}
            PlayerCommand::LoadPaused { track, position_ms } => {
                self.state.playing = false;
                self.state.paused = true;
                self.state.audio_loading = false;
                self.state.error = None;
                self.state.stream_format = None;
                self.state.sample_rate = 0;
                self.queue.set_context(String::new(), vec![track], 0);
                self.queue.up_next.clear();
                self.auto_skips = 0;
                self.pending_auto = false;
                self.state.position_ms = position_ms;
                self.state.now_playing = self.queue.current_track();
                self.state.duration_ms = self.state.now_playing.as_ref().map_or(0, |t| {
                    if t.duration_ms == 0 {
                        self.player.as_ref().map_or(0, |p| p.total_ms())
                    } else {
                        t.duration_ms
                    }
                });
                self.state.playback_generation = self.state.playback_generation.wrapping_add(1);
                self.defer_seek((position_ms > 0).then_some(position_ms), false);
                self.sync_queue_state();
                self.tune();
                self.publish();
                self.pending = None;
                return true;
            }
        }
        false
    }

    /// The whole length of the current song, `known` when nothing tells it.
    fn full_duration(&self, known: u64) -> u64 {
        match &self.state.now_playing {
            Some(t) if t.duration_ms > 0 => t.duration_ms,
            Some(_) => self.player.as_ref().map_or(known, |p| p.total_ms()),
            None => known,
        }
    }

    fn run_active(&mut self, mut duration_ms: u64) {
        let mut warmed = false;
        let mut gaps = self.player.as_ref().map_or(0, AudioOutput::underruns);
        // Since when neither the song nor its download moves.
        let mut stuck = (None, 0, Instant::now());
        let mut stands = (0, Instant::now());
        // Since when the output takes nothing of a song that is all there, and whether that is written down.
        let mut mute = (0, Instant::now(), false);
        // What was heard of it, as long as the output is not trusted again.
        let mut heard = (self.pending_seek.unwrap_or(self.state.position_ms), 0);
        loop {
            loop {
                let cmd = match self.rx.try_recv() {
                    Ok(cmd) => cmd,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.fade_player();
                        return;
                    }
                };
                // The output may have gone over to the next song since the last look, and then
                // the command is about that one.
                if self.follow_blend() {
                    duration_ms = self.full_duration(duration_ms);
                    warmed = false;
                }
                match cmd {
                    PlayerCommand::SetPaused(paused) => {
                        if let Some(player) = self.player.as_ref() {
                            if paused {
                                player.pause();
                            } else {
                                player.resume();
                            }
                            self.state.paused = paused;
                            self.state.playing = !paused;
                            self.state.audio_loading = false;
                            self.publish();
                        }
                    }
                    PlayerCommand::SetVolume(v) => {
                        self.state.volume = v.clamp(0.0, 1.5);
                        if let Some(player) = self.player.as_ref() {
                            player.set_volume(self.state.volume);
                        }
                        self.publish();
                    }
                    PlayerCommand::SeekMs(ms) => {
                        let target = within(within(ms, self.state.duration_ms), duration_ms);
                        if target == self.state.duration_ms && target < duration_ms {
                            if let Some((_, blend)) = self
                                .state
                                .now_playing
                                .as_ref()
                                .and_then(|t| self.queue.next_blend(t))
                            {
                                if let Some(next) = self.queue.next_track() {
                                    self.pending = Some(next);
                                    self.defer_seek(Some(blend.enter_ms), false);
                                    self.sync_queue_state();
                                    self.fade_player();
                                    return;
                                }
                            }
                        }
                        let Some(player) = self.player.as_ref() else {
                            continue;
                        };
                        note!(
                            "player",
                            "jump from {} to {target} ms, asked for {ms} of {duration_ms}",
                            player.position_ms()
                        );
                        let result = player.seek_ms(target);
                        if !self.accept_seek(target, result, true) {
                            continue;
                        }
                        self.publish();
                    }
                    PlayerCommand::Stop => {
                        self.stop_requested = true;
                        self.state.playing = false;
                        self.state.paused = false;
                        self.state.audio_loading = false;
                        self.state.position_ms = 0;
                        self.state.stream_format = None;
                        self.state.sample_rate = 0;
                        self.publish();
                        self.fade_player();
                        self.release_load(None);
                        return;
                    }
                    PlayerCommand::Next => {
                        if let Some(t) = self.queue.next_track() {
                            self.sync_queue_state();
                            self.pending = Some(t);
                            self.defer_seek(None, false);
                            self.auto_skips = 0;
                            self.pending_auto = false;
                            self.fade_player();
                            return;
                        }
                    }
                    other => {
                        let changes_track = self.apply_meta_command(other);
                        if changes_track {
                            self.fade_player();
                            return;
                        }
                        duration_ms = self.full_duration(duration_ms);
                    }
                }
            }
            if self.stop_requested || self.pending.is_some() {
                self.fade_player();
                return;
            }
            let Some(player) = self.player.as_ref() else {
                return;
            };
            let mut pos = player.position_ms();
            if self.follow_blend() {
                duration_ms = self.full_duration(duration_ms);
                warmed = false;
                pos = self.state.position_ms;
            }
            self.prepare_blend(pos);
            self.follow_levels();
            let Some(player) = self.player.as_ref() else {
                return;
            };
            if player.is_lost() {
                self.reopen_output(pos);
                return;
            }
            let missing = player.underruns();
            if missing > gaps {
                gaps = missing;
                // The song is played faster than it arrives.
                if let Some(load) = self.active.as_ref().filter(|load| !load.is_done()) {
                    self.slow.note(&load.uri);
                }
            }
            if player.is_finished() {
                if let Some(error) = player.stream_error() {
                    let interrupted = self.active.as_ref().and_then(|l| l.interrupted());
                    self.release_load(None);
                    let error = match interrupted {
                        Some(reason) => format!("Playback error: {reason}"),
                        None => {
                            if let Some(track) = &self.state.now_playing {
                                self.cache.remove(&track.uri);
                            }
                            format!("Decode error: {error}")
                        }
                    };
                    self.fail(error);
                    self.defer_seek(Some(pos), false);
                    return;
                }
                note!("player", "over at {pos} of {duration_ms} ms, {gaps} gaps");
                let next = self.queue.next_track();
                self.state.playing = false;
                self.state.paused = false;
                self.state.audio_loading = false;
                self.state.position_ms = duration_ms;
                self.state.duration_ms = duration_ms;
                self.publish();
                if let Some(t) = next {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_auto = true;
                }
                self.player = None;
                return;
            }
            let arriving = self.active.as_ref().filter(|load| self.state.playing && !load.is_done());
            let arrived = arriving.map(|load| load.buffered_bytes());
            if arrived.is_none() || (arrived, pos) != (stuck.0, stuck.1) {
                stuck = (arrived, pos, Instant::now());
            } else if stuck.2.elapsed() >= self.load_timeout * PATIENCE_WITHIN {
                self.release_load(None);
                self.fail("Playback error: track load timed out".into());
                self.defer_seek(Some(pos), false);
                return;
            }
            if arrived.is_none() || pos != stands.0 {
                stands = (pos, Instant::now());
            }
            if self.output_tries > 0 {
                let step = pos.saturating_sub(heard.0);
                heard = (pos, heard.1 + if step < 1000 { step } else { 0 });
                if heard.1 >= 1000 {
                    self.output_tries = 0;
                }
            }
            if arrived.is_some() || !self.state.playing || pos != mute.0 {
                mute = (pos, Instant::now(), false);
            } else if mute.1.elapsed() >= self.mute_after * 2 {
                self.player = None;
                self.defer_seek(Some(pos), false);
                self.output_refused("it takes nothing");
                return;
            } else if !mute.2 && mute.1.elapsed() >= self.mute_after {
                note!("player", "the output takes nothing since {pos} ms");
                mute.2 = true;
            }
            let waits = stands.1.elapsed() >= STANDS;
            if waits != self.state.audio_loading {
                let what = if waits { "stands still" } else { "goes on" };
                note!("player", "{what} at {pos} ms, {} gaps so far", player.underruns());
            }
            let mut changed = self.state.position_ms != pos || self.state.audio_loading != waits;
            self.state.position_ms = pos;
            self.state.audio_loading = waits;
            // Without its file the next song does not take over, and this one goes on to its end.
            if pos > self.state.duration_ms && self.state.duration_ms < duration_ms {
                self.state.duration_ms = duration_ms;
                changed = true;
            } else if pos < self.state.duration_ms && self.state.duration_ms == duration_ms {
                let blend = self.state.now_playing.as_ref().and_then(|t| self.queue.next_blend(t));
                if let Some((_, b)) = blend.filter(|(_, b)| pos <= b.leave_ms && b.leave_ms < duration_ms) {
                    self.state.duration_ms = b.leave_ms.max(1);
                    changed = true;
                }
            }
            // Warm the next track once the current download has finished or we near the end.
            let arrived = self.active.as_ref().is_none_or(|load| load.is_done());
            if !warmed
                && self.state.playing
                && (pos >= 1500 && arrived || duration_ms.saturating_sub(pos) <= self.of_song(12000))
            {
                warmed = true;
                self.prefetch_next();
            }
            if changed {
                self.publish();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Continues on the device that is there now after the output was unplugged
    /// or reconfigured, while refusing to loop on a device that keeps vanishing.
    fn reopen_output(&mut self, position_ms: u64) {
        const WINDOW: Duration = Duration::from_secs(15);
        note!("player", "the output is gone at {position_ms} ms");
        self.player = None;
        self.leave_the_usual_way();
        self.defer_seek(Some(position_ms), false);
        self.device_losses.retain(|at| at.elapsed() < WINDOW);
        self.device_losses.push(Instant::now());
        if !self.state.playing {
            return;
        }
        if self.device_losses.len() > 4 {
            note!("player", "the output keeps disconnecting");
            self.device_losses.clear();
            self.mute();
            return;
        }
        // Our own output waits for the device by itself.
        if !cfg!(test) && !self.own_output {
            std::thread::sleep(Duration::from_secs(1));
        }
        self.pending = self.state.now_playing.clone();
        self.pending_auto = false;
    }

    fn run(mut self) {
        loop {
            if self.player.is_none() && self.pending.is_none() {
                let Ok(command) = self.rx.recv() else { return };
                match command {
                    PlayerCommand::SeekMs(ms) if self.state.paused => {
                        if self.state.now_playing.is_some() {
                            let position = within(ms, self.state.duration_ms);
                            let _ = self.accept_seek(position, Ok(()), true);
                            self.defer_seek(Some(position), false);
                            self.publish();
                        }
                        continue;
                    }
                    PlayerCommand::SeekMs(ms) => {
                        if let Some(track) = self.state.now_playing.clone() {
                            self.pending = Some(track);
                            self.defer_seek(Some(ms), true);
                        }
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        continue;
                    }
                    cmd => {
                        let changes = self.apply_meta_command(cmd);
                        if !changes && self.pending.is_none() {
                            continue;
                        }
                    }
                }
            }
            while let Some(track) = self.pending.take() {
                self.stop_requested = false;
                self.start_pending(track);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustify_core::catalog::Track;

    /// For tests that must see something at the moment it happens. They run one after another, and each waits until the
    /// PC is calm. When the PC stood still in the middle, a failure says nothing about the player: the whole test runs
    /// again. Without such a gap the first failure counts, and nothing that a test checks is less strict here.
    fn in_real_time(test: impl Fn()) {
        static ALONE: Mutex<()> = Mutex::new(());
        const GAP: Duration = Duration::from_millis(120);
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let nap = || {
            let start = Instant::now();
            std::thread::sleep(Duration::from_millis(5));
            start.elapsed()
        };
        for tries_left in (0..5).rev() {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(20) && (0..40).any(|_| nap() > GAP / 2) {}
            let done = AtomicBool::new(false);
            let (result, gap) = std::thread::scope(|s| {
                let watch = s.spawn(|| {
                    let mut longest = Duration::ZERO;
                    while !done.load(Ordering::Relaxed) {
                        longest = longest.max(nap());
                    }
                    longest
                });
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&test));
                done.store(true, Ordering::Relaxed);
                (result, watch.join().unwrap())
            });
            match result {
                Ok(()) => return,
                Err(_) if gap > GAP && tries_left > 0 => eprintln!("the PC stood still for {gap:?}, once more"),
                Err(why) => std::panic::resume_unwind(why),
            }
        }
    }

    fn track(id: &str) -> Track {
        Track {
            uri: format!("spotify:track:{id}"),
            playable: true,
            ..Default::default()
        }
    }

    fn id(track: &Track) -> &str {
        track.uri.strip_prefix("spotify:track:").unwrap_or(&track.uri)
    }

    fn engine() -> (Engine, Sender<PlayerCommand>) {
        let (tx, rx) = mpsc::channel();
        let dir = std::env::temp_dir().join(format!("player-engine-{}", std::process::id()));
        let cache = AudioCache::new(dir, 1 << 20);
        let loader = Loader::new(ApiClient::new("test"), cache.clone(), String::new()).unwrap();
        let engine = Engine::new(Default::default(), rx, loader, cache, Arc::new(EqShared::new()));
        (engine, tx)
    }

    /// A track that is loading and will never arrive.
    fn loading() -> (Engine, Sender<PlayerCommand>, Arc<Load>) {
        let (mut engine, tx) = engine();
        let tracks = vec![track("a"), track("b")];
        engine
            .queue
            .set_context("spotify:album:x".into(), tracks, 0);
        engine.begin_track(track("a"));
        let load = engine.loader.stalled("spotify:track:a");
        engine.active = Some(load.clone());
        (engine, tx, load)
    }

    #[test]
    fn a_song_that_loads_is_not_stopped() {
        let state = |playing, audio_loading, paused| PlayerState {
            playing,
            audio_loading,
            paused,
            now_playing: Some(Track::default()),
            ..Default::default()
        };
        assert!(state(true, false, false).is_on());
        assert!(state(false, true, false).is_on() && !state(false, true, false).is_playing());
        assert!(
            !state(false, true, true).is_on() && !state(true, false, true).is_on(),
            "paused, also while it loads"
        );
        assert!(!state(false, false, false).is_on());
        assert!(
            !PlayerState {
                audio_loading: true,
                ..Default::default()
            }
            .is_on(),
            "nothing to play"
        );
    }

    #[test]
    fn license_restricted_is_only_403() {
        let status = |code| SpotifyError::Status {
            status: code,
            body: String::new(),
        };
        assert!(license_restricted(&status(403)));
        assert!(!license_restricted(&status(401)));
        assert!(!license_restricted(&status(429)));
        assert!(!license_restricted(&SpotifyError::MissingToken));
    }

    #[test]
    fn play_next_wins_over_context() {
        let mut q = QueueModel::new();
        q.set_context("c".into(), vec![track("a"), track("b")], 0);
        q.play_next(track("q1"));
        assert_eq!(id(&q.next_track().unwrap()), "q1");
        assert_eq!(id(&q.next_track().unwrap()), "b");
        assert!(q.next_track().is_none());
    }

    #[test]
    fn blend_selection_and_queue_handover() {
        let tracks: Vec<Track> = ["a", "b", "c"]
            .map(|n| Track { duration_ms: 3000, ..track(n) })
            .into();
        let blend = Blend { leave_ms: 1500, enter_ms: 0, length_ms: 800, speed: 1., ..Default::default() };
        let mut q = QueueModel::new();
        q.set_context("ctx".into(), tracks.clone(), 0);
        q.mix_context = "ctx".into();
        q.blends.insert((tracks[0].uri.clone(), tracks[1].uri.clone()), blend);
        assert_eq!(q.next_blend(&tracks[0]).map(|(t, _)| id(t)), Some("b"));
        q.mix_context = "other".into();
        assert!(q.next_blend(&tracks[0]).is_none());
        q.mix_context = "ctx".into();
        q.play_next(track("x"));
        assert!(q.next_blend(&tracks[0]).is_none());
        q.advance_to(&tracks[1].uri);
        assert_eq!(q.context_index, 1);
        assert_eq!(q.peek_next().map(id), Some("c"));
    }

    #[test]
    fn output_mix_equalizer_normalize_and_paused_load_commands() {
        let (mut engine, _tx) = engine();
        let tracks = [
            Track { duration_ms: 20_000, ..track("a") },
            Track { duration_ms: 20_000, ..track("b") },
        ];
        engine.apply_meta_command(PlayerCommand::LoadPaused {
            track: tracks[0].clone(),
            position_ms: 5_000,
        });
        assert!(engine.state.paused && !engine.state.playing);
        assert_eq!(engine.state.position_ms, 5_000);
        assert_eq!(engine.state.playback_generation, 1);
        assert_eq!(engine.pending_seek, Some(5_000));

        engine.apply_meta_command(PlayerCommand::PlayNext(tracks[1].clone()));
        let mut blends = HashMap::new();
        blends.insert(
            (tracks[0].uri.clone(), tracks[1].uri.clone()),
            Blend { leave_ms: 15_000, length_ms: 5_000, speed: f32::NAN, ..Default::default() },
        );
        engine.apply_meta_command(PlayerCommand::SetMix { context_uri: String::new(), blends });
        assert_eq!(engine.state.duration_ms, 15_000);
        assert_eq!(
            engine.queue.blends.get(&(tracks[0].uri.clone(), tracks[1].uri.clone())).unwrap().speed,
            1.
        );

        engine.apply_meta_command(PlayerCommand::SetEqualizer {
            enabled: true,
            gains: [1., 2., 0., -1., 0., 3.],
        });
        engine.apply_meta_command(PlayerCommand::Normalize(Some(VolumeLevel::Quiet)));
        assert_eq!(engine.normalize, Some(VolumeLevel::Quiet));
        engine.apply_meta_command(PlayerCommand::SetOutput(Some("Speakers".into()), true));
        assert_eq!(engine.output, (Some("Speakers".into()), true));
    }

    #[test]
    fn published_transport_changes_wake_without_a_playback_timer() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (mut engine, _) = engine();
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let snapshot = engine.shared.clone();
        let _ = engine.playback_wake.callback.set(Box::new(move || {
            assert!(snapshot.try_lock().is_ok());
            seen.fetch_add(1, Ordering::Relaxed);
        }));
        engine.state.now_playing = Some(track("a"));
        engine.state.playing = true;
        engine.publish();
        assert_eq!(calls.swap(0, Ordering::Relaxed), 1);
        engine.playback_wake.acknowledge();
        for _ in 0..500 {
            engine.state.position_ms += 25;
            engine.publish();
        }
        assert_eq!(calls.swap(0, Ordering::Relaxed), 0);
        engine.state.paused = true;
        engine.publish();
        assert_eq!(calls.swap(0, Ordering::Relaxed), 1);
        engine.state.paused = false;
        engine.publish();
        assert_eq!(calls.swap(0, Ordering::Relaxed), 0);
        engine.playback_wake.acknowledge();
        assert!(!engine.accept_seek(engine.state.position_ms + 200, Err("failed".into()), true));
        engine.publish();
        assert_eq!(calls.swap(0, Ordering::Relaxed), 0, "failed seek");
        assert!(engine.accept_seek(engine.state.position_ms + 200, Ok(()), true));
        engine.publish();
        assert_eq!(calls.swap(0, Ordering::Relaxed), 1, "short seek");
        engine.playback_wake.acknowledge();
        for n in 1..100 {
            engine.state.volume = n as f32 / 100.;
            engine.publish();
        }
        assert_eq!(calls.swap(0, Ordering::Relaxed), 1, "slider burst coalesces");
        engine.playback_wake.acknowledge();
        engine.state.now_playing = Some(track("b"));
        engine.publish();
        assert_eq!(calls.swap(0, Ordering::Relaxed), 1);
    }

    #[test]
    fn commands_work_while_a_download_hangs() {
        let (mut engine, tx, load) = loading();
        tx.send(PlayerCommand::Next).unwrap();
        let start = Instant::now();
        assert!(engine.wait_for_load(&load).is_none());
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(id(engine.pending.as_ref().unwrap()), "b");

        let (mut engine, tx, load) = loading();
        tx.send(PlayerCommand::Stop).unwrap();
        assert!(engine.wait_for_load(&load).is_none());
        assert!(engine.stop_requested && engine.pending.is_none());
        engine.release_load(None);
        assert!(load.is_done());
    }

    #[test]
    fn pausing_a_loading_track_holds_it_and_resuming_continues() {
        let (mut engine, tx, load) = loading();
        engine.pending_seek = Some(5000);
        tx.send(PlayerCommand::SetPaused(true)).unwrap();
        assert!(engine.wait_for_load(&load).is_none());
        assert!(engine.pending.is_none());
        assert!(engine.state.paused && !engine.state.audio_loading);
        assert_eq!(engine.state.position_ms, 5000);
        assert_eq!(engine.pending_seek, Some(5000));
        assert!(!load.is_done(), "the download goes on");

        let (mut engine, tx, load) = loading();
        tx.send(PlayerCommand::Next).unwrap();
        tx.send(PlayerCommand::SetPaused(true)).unwrap();
        assert!(engine.wait_for_load(&load).is_none());
        assert!(engine.pending.is_none() && engine.state.paused);
        assert_eq!(id(engine.state.now_playing.as_ref().unwrap()), "b");

        let (mut engine, tx, load) = loading();
        tx.send(PlayerCommand::SetPaused(true)).unwrap();
        tx.send(PlayerCommand::SetPaused(false)).unwrap();
        assert!(engine.wait_for_load(&load).is_none());
        assert_eq!(id(engine.pending.as_ref().unwrap()), "a");
        assert!(!engine.state.paused);
    }

    #[test]
    fn switching_tracks_drops_only_the_old_download() {
        let (mut engine, _tx, load) = loading();
        engine.release_load(Some("spotify:track:a"));
        assert!(!load.is_done() && engine.active.is_some());
        engine.release_load(Some("spotify:track:b"));
        assert!(load.is_done() && engine.active.is_none());
    }

    #[test]
    fn a_broken_cache_entry_is_removed() {
        let (engine, _tx) = engine();
        engine
            .cache
            .put("spotify:track:broken", 2, &[9; 500])
            .unwrap();
        assert!(engine.open_cached("spotify:track:broken").is_none());
        assert!(engine.cache.open("spotify:track:broken").is_none());
        let _ = std::fs::remove_dir_all(engine.cache.dir());
    }

    #[test]
    fn a_relink_that_could_not_be_asked_for_is_asked_again() {
        let sp = SpClient::new(ApiClient::new(""));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let uri = "spotify:track:no-answer";
        assert_eq!(rt.block_on(resolve_track_uri(&sp, uri)), uri);
        assert_eq!(known_relink(uri), None);
    }

    #[test]
    fn an_unfinished_relink_lookup_is_not_cached() {
        let sp = SpClient::new(ApiClient::new(""));
        let uri = "spotify:track:unfinished";
        let fut = resolve_track_uri(&sp, uri);
        drop(fut);
        assert_eq!(known_relink(uri), None);
    }

    #[test]
    fn a_song_that_is_gone_is_not_another_one() {
        let mut wav = b"RIFF".to_vec();
        wav.extend(32_036u32.to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(8_000u32.to_le_bytes());
        wav.extend(16_000u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend(32_000u32.to_le_bytes());
        wav.resize(44 + 32_000, 0);
        let audio = StreamDecoder::bytes(Arc::new(wav), "wav").unwrap();
        let song = |playable, duration_ms| Track {
            playable,
            duration_ms,
            ..track("a")
        };
        assert!(is_other_song(&song(false, 180_000), &audio));
        assert!(!is_other_song(&song(false, 3_000), &audio));
        assert!(!is_other_song(&song(false, 0), &audio));
        assert!(!is_other_song(&song(true, 180_000), &audio));
    }

    #[test]
    fn stalled_auto_advance_stops_after_limit() {
        let (mut engine, _tx) = engine();
        let tracks: Vec<Track> = (0..12).map(|i| track(&i.to_string())).collect();
        engine
            .queue
            .set_context("spotify:album:x".into(), tracks, 0);
        let mut current = track("0");
        for _ in 0..MAX_AUTO_SKIPS {
            current = engine.skip_broken(true, &current).unwrap();
        }
        assert!(engine.skip_broken(true, &current).is_none());
    }

    #[test]
    fn load_timeout_tracks_inactivity_and_seek() {
        in_real_time(|| {
            for seek in [false, true] {
                let (mut engine, tx) = engine();
                // Shorter than all steps together, and long enough for a busy PC.
                engine.load_timeout = Duration::from_millis(900);
                let load = engine.loader.stalled("spotify:track:slow");
                let audio = rustify_audio::GrowingAudio::in_memory();
                load.ready(2, audio.clone());
                let worker = std::thread::spawn(move || {
                    for _ in 0..4 {
                        std::thread::sleep(Duration::from_millis(250));
                        if seek {
                            tx.send(PlayerCommand::SeekMs(1000)).unwrap();
                        } else {
                            audio.push(&[1]).unwrap();
                        }
                    }
                    audio.finish();
                });
                let result = engine.wait_for_load(&load);
                worker.join().unwrap();
                assert!(matches!(result, Some(Ok(Loaded::Stream(..)))), "seek={seek}");
                if seek {
                    assert_eq!(engine.pending_seek, Some(1000));
                }
            }
        });
    }

    #[test]
    fn a_timed_out_automatic_track_is_skipped_and_announced() {
        let (mut engine, _tx) = engine();
        engine.load_timeout = Duration::from_millis(60);
        let a = track("a");
        let mut b = track("b");
        b.uri = "local:file:b".into();
        engine
            .queue
            .set_context("spotify:album:x".into(), vec![a.clone(), b], 0);
        let load = engine.loader.stalled(&a.uri);
        engine.active = Some(load);
        engine.pending_auto = true;
        engine.start_pending(a);
        assert_eq!(engine.state.notice_serial, 1);
        assert!(engine
            .state
            .notice
            .as_deref()
            .is_some_and(|n| n.starts_with("Skipped track")));
        assert_eq!(engine.auto_skips, 2);
        assert!(engine.state.error.is_some());
    }

    #[test]
    fn a_timed_out_track_the_user_picked_reports_its_error() {
        let (mut engine, _tx) = engine();
        engine.load_timeout = Duration::from_millis(60);
        let a = track("a");
        engine
            .queue
            .set_context("spotify:album:x".into(), vec![a.clone(), track("b")], 0);
        let load = engine.loader.stalled(&a.uri);
        engine.active = Some(load);
        engine.start_pending(a);
        assert_eq!(engine.state.notice_serial, 0);
        assert!(engine
            .state
            .error
            .as_deref()
            .is_some_and(|e| e.contains("track load timed out")));
        assert_eq!(id(engine.state.now_playing.as_ref().unwrap()), "a");
        assert_eq!(id(engine.queue.peek_next().unwrap()), "b");
    }

    #[test]
    fn stopping_or_pausing_a_stalled_load_does_not_skip_the_track() {
        let (mut stopped, stop_tx) = engine();
        stopped.load_timeout = Duration::from_millis(60);
        let a = track("a");
        stopped
            .queue
            .set_context("spotify:album:x".into(), vec![a.clone(), track("b")], 0);
        let load = stopped.loader.stalled(&a.uri);
        stopped.active = Some(load);
        stopped.pending_auto = true;
        stop_tx.send(PlayerCommand::Stop).unwrap();
        stopped.start_pending(a.clone());
        assert_eq!(stopped.state.notice_serial, 0);
        assert!(stopped.state.error.is_none());
        assert!(
            stopped.state.now_playing.is_some()
                && !stopped.state.audio_loading
                && !stopped.state.playing
        );
        assert_eq!(stopped.auto_skips, 0);

        let (mut paused, pause_tx) = engine();
        paused.load_timeout = Duration::from_millis(60);
        paused
            .queue
            .set_context("spotify:album:x".into(), vec![a.clone(), track("b")], 0);
        let load = paused.loader.stalled(&a.uri);
        paused.active = Some(load);
        paused.pending_auto = true;
        pause_tx.send(PlayerCommand::SetPaused(true)).unwrap();
        paused.start_pending(a);
        assert_eq!(paused.state.notice_serial, 0);
        assert!(paused.state.error.is_none());
        assert!(paused.state.paused && !paused.state.audio_loading);
        assert_eq!(paused.auto_skips, 0);
        assert!(paused.active.is_some(), "a paused download goes on");
    }

    #[test]
    fn a_broken_stream_releases_its_download() {
        let (mut engine, _tx) = engine();
        engine
            .queue
            .set_context("spotify:album:x".into(), vec![track("a")], 0);
        let audio = rustify_audio::GrowingAudio::in_memory();
        audio
            .push(&vec![9; rustify_audio::growing::START_BYTES as usize])
            .unwrap();
        let load = engine.loader.stalled("spotify:track:a");
        load.ready(2, audio);
        engine.active = Some(load);
        engine.start_pending(track("a"));
        assert!(engine.active.is_none());
        assert!(engine
            .state
            .error
            .as_deref()
            .is_some_and(|e| e.contains("unrecognized cached audio")));
    }

    #[test]
    fn a_lost_output_resumes_at_the_same_place() {
        let (mut engine, _tx) = engine();
        engine.begin_track(track("a"));
        engine.state.playing = true;
        engine.reopen_output(42_000);
        assert_eq!(id(&engine.pending.take().unwrap()), "a");
        assert_eq!(engine.pending_seek, Some(42_000));
        assert_eq!(engine.own_output, cfg!(windows), "the usual way may be broken until the next start");
        engine.apply_meta_command(PlayerCommand::SetOutput(Some("Speakers".into()), false));
        assert_eq!(engine.own_output, cfg!(windows), "also for another device");
        for _ in 0..4 {
            engine.pending = None;
            engine.state.playing = true;
            engine.reopen_output(42_000);
        }
        assert!(engine.pending.is_none() && engine.state.paused && !engine.state.playing);
        assert_eq!((engine.state.mute_serial, engine.state.error_serial), (1, 0), "no fault of the song");
        assert_eq!((engine.state.position_ms, engine.pending_seek), (42_000, Some(42_000)));

        engine.pending = None;
        engine.state.playing = false;
        engine.reopen_output(1_000);
        assert!(engine.pending.is_none());
    }

    /// Headphones were connected: the song that played was passed over, and so was every one after it.
    #[test]
    fn a_song_waits_for_an_output_that_does_not_open_yet() {
        let (mut engine, tx) = engine();
        let refused = || Err("build output stream: the device is not there".to_owned());
        engine.defer_seek(Some(42_000), false);
        for n in 0..OUTPUT_WAITS.len() {
            let song = engine.begin_track(track("a"));
            engine.start_output(refused(), song.duration_ms, 2, 44_100);
            assert_eq!(id(&engine.pending.take().unwrap()), "a", "try {n}");
            assert_eq!(engine.own_output, cfg!(windows), "the usual way may be broken until the next start");
            assert_eq!(engine.pending_seek, Some(42_000));
            assert!(engine.state.audio_loading && engine.state.is_on());
        }
        engine.begin_track(track("a"));
        engine.start_output(refused(), 0, 2, 44_100);
        assert!(engine.pending.is_none() && engine.state.paused && !engine.state.audio_loading);
        assert_eq!((engine.state.mute_serial, engine.state.error_serial, engine.state.position_ms), (1, 0, 42_000));
        assert!(engine.apply_meta_command(PlayerCommand::SetPaused(false)), "play tries it again");
        assert_eq!((id(&engine.pending.take().unwrap()), engine.pending_seek), ("a".into(), Some(42_000)));

        // Another song is chosen meanwhile.
        engine.begin_track(track("a"));
        tx.send(PlayerCommand::PlayContext { uri: "spotify:album:x".into(), tracks: vec![track("b")], start: 0 }).unwrap();
        engine.start_output(refused(), 0, 2, 44_100);
        assert_eq!((id(&engine.pending.take().unwrap()), engine.pending_seek), ("b".into(), None));
    }

    #[test]
    fn an_output_that_takes_nothing_is_opened_again() {
        rustify_audio::set_silent_output(true);
        let (mut engine, _tx) = engine();
        engine.mute_after = Duration::from_millis(100);
        let audio = rustify_audio::GrowingAudio::in_memory();
        audio.push(&wav()).unwrap();
        audio.finish();
        let decoder = StreamDecoder::growing(audio).unwrap();
        let output = AudioOutput::play_decoder(decoder, Way::PLAIN, LENGTH_MS, None, engine.eq.clone(), 1., "dry").unwrap();
        // The player believes that it plays.
        output.pause();
        engine.begin_track(track("a"));
        engine.start_output(Ok(output), LENGTH_MS, 2, 44_100);
        assert_eq!(id(&engine.pending.take().unwrap()), "a");
        assert_eq!((engine.output_tries, engine.state.error_serial), (1, 0));
        assert!(engine.pending_seek.is_some() && engine.player.is_none());
    }

    #[test]
    fn only_automatic_tracks_are_skipped_when_broken() {
        let (mut engine, _tx) = engine();
        let tracks = vec![track("a"), track("b")];
        engine
            .queue
            .set_context("spotify:album:x".into(), tracks, 0);
        assert!(engine.skip_broken(false, &track("a")).is_none());
        assert_eq!(id(&engine.skip_broken(true, &track("a")).unwrap()), "b");
    }

    #[test]
    fn songs_that_may_have_another_edition_are_tried_once() {
        let (mut engine, _tx) = engine();
        let doubtful = |n: usize| Track {
            playable: false,
            duration_ms: 180_000,
            ..track(&format!("x{n}"))
        };
        let gone = Track {
            playable: false,
            duration_ms: 0,
            ..track("gone")
        };
        let mut tracks = vec![track("a"), gone];
        tracks.extend((0..12).map(doubtful));
        tracks.push(track("b"));
        engine
            .queue
            .set_context("spotify:playlist:x".into(), tracks, 0);
        let mut now = engine.queue.next_track().unwrap();
        assert_eq!(id(&now), "x0");
        for _ in 0..12 {
            now = engine.skip_broken(true, &now).unwrap();
        }
        assert_eq!(id(&now), "b");
    }

    #[test]
    fn a_song_can_begin_in_the_middle() {
        let (mut engine, tx, _load) = loading();
        tx.send(PlayerCommand::PlayContext {
            uri: String::new(),
            tracks: vec![track("b")],
            start: 0,
        })
        .unwrap();
        tx.send(PlayerCommand::SeekMs(12_000)).unwrap();
        assert!(engine.drain_during_load());
        assert_eq!(
            (id(engine.pending.as_ref().unwrap()), engine.pending_seek),
            ("b", Some(12_000))
        );
        assert!(engine.pending_seek_notify);
        assert_eq!(engine.shared.lock().unwrap().seek_serial, 0);
        engine.apply_meta_command(PlayerCommand::PlayContext {
            uri: String::new(),
            tracks: vec![track("c")],
            start: 0,
        });
        assert!(engine.pending_seek.is_none() && !engine.pending_seek_notify);
    }

    #[test]
    fn a_song_on_this_pc_is_not_asked_for() {
        let (mut engine, _tx) = engine();
        let uri = "spotify:local:x:x:a:3";
        engine.prefetch_uri(uri);
        assert!(!engine.loader.loading(uri));
        engine.start_load(uri);
        assert!(engine.active.is_none());
    }

    const LENGTH_MS: u64 = 5000;
    const LEAVE_MS: u64 = 2500;

    /// Five seconds of a quiet tone.
    fn wav() -> Vec<u8> {
        let frames = LENGTH_MS as u32 * 8;
        let mut wav = b"RIFF".to_vec();
        wav.extend((frames * 2 + 36).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend([8000u32, 16_000].map(u32::to_le_bytes).concat());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((frames * 2).to_le_bytes());
        wav.extend((0..frames).flat_map(|n| ((n % 80) as i16 * 200 - 8000).to_le_bytes()));
        wav
    }

    /// Four songs that are in the cache, so nothing is asked for. `name` keeps tests apart.
    fn songs(name: &str) -> (AudioCache, Vec<Track>) {
        // Whatever the surroundings say, a test is never heard.
        rustify_audio::set_silent_output(true);
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("player-songs-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(dir, 64 << 20);
        let songs = ["a", "b", "c", "d"].map(|n| Track { duration_ms: LENGTH_MS, ..track(n) });
        for song in &songs {
            cache.put(&song.uri, 2, &wav()).unwrap();
        }
        (cache, songs.into())
    }

    /// A player that nobody hears, with the first of the four songs.
    fn playing(name: &str) -> (Player, Vec<Track>) {
        let (cache, tracks) = songs(name);
        let session = AuthSession::from_access_token("none".into(), None);
        let player = Player::spawn_with(session, cache, "0".repeat(40));
        player.play_context("mix".into(), tracks.clone(), 0);
        until(&player, "the start", |s| s.playing);
        assert_eq!(player.snapshot().audio_backend, "silent lab output");
        (player, tracks)
    }

    fn until(player: &Player, what: &str, done: impl Fn(&PlayerState) -> bool) -> Arc<PlayerState> {
        let start = Instant::now();
        loop {
            let state = player.snapshot();
            if done(&state) {
                return state;
            }
            assert!(state.error.is_none(), "{:?}", state.error);
            assert!(start.elapsed() < Duration::from_secs(20), "waited in vain: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn name(state: &PlayerState) -> &str {
        state.now_playing.as_ref().map_or("", id)
    }

    fn blends(tracks: &[Track]) -> PlayerCommand {
        let blend = Blend { leave_ms: LEAVE_MS, enter_ms: 500, length_ms: 800, speed: 1., ..Default::default() };
        let pairs = tracks.windows(2).map(|t| ((t[0].uri.clone(), t[1].uri.clone()), blend));
        PlayerCommand::SetMix { context_uri: "mix".into(), blends: pairs.collect() }
    }

    #[test]
    fn a_blend_hands_over_at_its_start_and_the_next_song_comes_without_one() {
        in_real_time(|| {
            let (player, tracks) = playing("handover");
            player.send(blends(&tracks[..2]));
            let before = until(&player, "the shortened first song", |s| s.duration_ms == LEAVE_MS);
            assert_eq!(name(&before), "a");
            let after = until(&player, "the blend", |s| {
                assert!(!s.audio_loading && s.playing);
                name(s) == "b"
            });
            assert!(after.mixing, "handed over without a blend");
            assert!((500..2000).contains(&after.position_ms), "{}", after.position_ms);
            assert_eq!(after.playback_generation, before.playback_generation + 1);
            assert_eq!(after.duration_ms, LENGTH_MS);
            until(&player, "the end of the blend", |s| {
                assert!(!s.audio_loading && name(s) == "b");
                !s.mixing
            });
            // Nothing is known about b and c.
            let end = until(&player, "the next song", |s| {
                assert!(!s.mixing);
                name(s) == "c" && s.playing
            });
            assert_eq!(end.playback_generation, after.playback_generation + 1);
        });
    }

    /// The song that is ready already is opened again. Nobody hears that: it has not begun, and its file is here.
    fn tunes(of: impl Fn(&str) -> (i8, f32) + Send + Sync + 'static) -> PlayerCommand {
        PlayerCommand::SetTunes(Arc::new(move |uri| {
            let (semitones, tempo) = of(uri.rsplit(':').next().unwrap());
            Tune { semitones, cents: 0, tempo, vinyl: false }
        }))
    }

    /// How fast the position moves, by the clock.
    fn pace(player: &Player) -> f64 {
        let (at, start) = (player.snapshot().position_ms, Instant::now());
        std::thread::sleep(Duration::from_millis(600));
        (player.snapshot().position_ms - at) as f64 / start.elapsed().as_secs_f64() / 1000.
    }

    /// The song moves `speed` times as fast. The output stands while a busy computer has made nothing for it, so this waits
    /// for a calm moment, each time from the same place in the song.
    fn paced(player: &Player, speed: f64, from_ms: u64) {
        let began = Instant::now();
        loop {
            let now = pace(player);
            if (now / speed - 1.).abs() < 0.12 {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{now} and not {speed} times as fast");
            player.seek_ms(from_ms);
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    #[test]
    fn each_song_goes_on_in_its_own_tempo_and_says_so() {
        in_real_time(|| {
            let (player, tracks) = playing("tempo");
            assert_eq!(player.snapshot().speed(), 1.);
            player.send(tunes(|song| if song == "a" { (3, 2.) } else { (0, 0.5) }));
            until(&player, "the new speed", |s| s.speed() == 2.);
            std::thread::sleep(Duration::from_millis(400));
            paced(&player, 2., 200);
            // A seek stays in the tempo, and the blend begins at its place in the song.
            player.seek_ms(200);
            player.send(blends(&tracks[..2]));
            let before = until(&player, "the shortened first song", |s| s.duration_ms == LEAVE_MS);
            assert_eq!((name(&before), before.speed()), ("a", 2.));
            let after = until(&player, "the blend", |s| {
                assert!(name(s) == "b" || s.position_ms < LEAVE_MS + 300, "{}", s.position_ms);
                name(s) == "b"
            });
            assert!(after.mixing, "handed over without a blend");
            assert_eq!(after.speed(), 0.5, "the next song has its own");
            until(&player, "the end of the blend", |s| !s.mixing);
            paced(&player, 0.5, 1_500);
            // Without the extension everything is as it was, and the song goes on.
            player.send(tunes(|_| (0, 1.)));
            let plain = until(&player, "the usual speed", |s| s.speed() == 1.);
            assert_eq!((name(&plain), plain.playback_generation), ("b", after.playback_generation));
        });
    }

    #[test]
    fn a_song_that_follows_without_a_blend_has_its_own_tempo_too() {
        in_real_time(|| {
            let (player, _) = playing("tempo-next");
            player.send(tunes(|song| if song == "a" { (0, 2.) } else { (0, 1.25) }));
            until(&player, "the new speed", |s| s.speed() == 2.);
            player.seek_ms(LENGTH_MS - 400);
            let next = until(&player, "the next song", |s| name(s) == "b" && s.playing);
            assert_eq!(next.speed(), 1.25);
            assert_eq!(next.duration_ms, LENGTH_MS);
        });
    }

    #[test]
    fn a_paused_song_shows_its_tempo_and_an_episode_keeps_out_of_it() {
        let (mut engine, _tx) = engine();
        engine.apply_meta_command(tunes(|_| (0, 0.8)));
        engine.apply_meta_command(PlayerCommand::LoadPaused { track: track("a"), position_ms: 0 });
        assert_eq!(engine.state.speed(), 0.8);
        let episode = Track { uri: "spotify:episode:e".into(), ..track("e") };
        engine.apply_meta_command(PlayerCommand::LoadPaused { track: episode.clone(), position_ms: 0 });
        assert_eq!(engine.state.speed(), 1.);
        engine.apply_meta_command(PlayerCommand::SetPace(1.5));
        assert_eq!((engine.state.speed(), engine.way(&episode)), (1.5, Way::Speech(1.5)));
        engine.apply_meta_command(PlayerCommand::LoadPaused { track: track("b"), position_ms: 0 });
        assert_eq!(engine.state.speed(), 0.8, "the speed of podcasts is not that of songs");
    }

    #[test]
    fn a_transition_changed_shortly_before_it_begins_comes_as_it_is_now() {
        in_real_time(|| {
            let (player, tracks) = playing("changed");
            player.send(blends(&tracks[..2]));
            let before = until(&player, "the last moment", |s| s.position_ms > LEAVE_MS - 600);
            assert_eq!((name(&before), before.duration_ms, before.mixing), ("a", LEAVE_MS, false));
            let blend = Blend { leave_ms: LEAVE_MS, enter_ms: 1500, length_ms: 400, speed: 1., ..Default::default() };
            let pair = (tracks[0].uri.clone(), tracks[1].uri.clone());
            player.send(PlayerCommand::SetMix { context_uri: "mix".into(), blends: [(pair, blend)].into() });
            let last = std::cell::Cell::new(before.position_ms);
            let after = until(&player, "the blend", |s| {
                assert!(s.playing && !s.audio_loading);
                if name(s) == "a" {
                    assert!(s.position_ms.abs_diff(last.get()) < 500, "the song goes on");
                    last.set(s.position_ms);
                }
                name(s) == "b"
            });
            assert!(after.mixing && last.get() <= LEAVE_MS + 100, "left at {}", last.get());
            assert!((1500..2500).contains(&after.position_ms), "{}", after.position_ms);
            assert_eq!(after.playback_generation, before.playback_generation + 1);
        });
    }

    #[test]
    fn seeking_to_where_a_blend_begins_goes_on_with_the_next_song() {
        in_real_time(|| {
            let (player, tracks) = playing("seek-end");
            player.send(blends(&tracks));
            let before = until(&player, "the shortened first song", |s| s.duration_ms == LEAVE_MS);
            player.seek_ms(LEAVE_MS);
            let next = until(&player, "the next song", |s| name(s) == "b" && s.playing);
            assert_eq!(next.playback_generation, before.playback_generation + 1);
            assert!((500..2000).contains(&next.position_ms), "{}", next.position_ms);
        });
    }

    /// The player tells every change on its own thread, so not even a short stop is missed.
    #[test]
    fn songs_follow_each_other_without_a_stop_only_when_that_is_wanted() {
        in_real_time(|| {
            for (on, tempo) in [(false, 1.), (true, 1.), (true, 1.5)] {
                let (player, _) = playing(&format!("gapless-{on}-{tempo}"));
                player.send(PlayerCommand::SetGapless(on));
                player.send(PlayerCommand::SetTunes(Arc::new(move |_| Tune { tempo, ..Tune::NEUTRAL })));
                let stopped = Arc::new(AtomicBool::new(false));
                let (seen, told) = (stopped.clone(), player.clone());
                player.on_playback_change(move || {
                    told.acknowledge_playback_change();
                    let s = told.snapshot();
                    seen.fetch_or(!s.playing || s.audio_loading, Ordering::Relaxed);
                });
                let before = player.snapshot().playback_generation;
                player.seek_ms(LENGTH_MS - 2000);
                let after = until(&player, "the next song", |s| name(s) == "b" && s.playing);
                assert_eq!(stopped.load(Ordering::Relaxed), !on, "gapless: {on}, tempo {tempo}");
                assert_eq!((after.playback_generation, after.mixing), (before + 1, false));
                assert!(after.position_ms < 1000, "from its start: {}", after.position_ms);
                assert_eq!(after.duration_ms, LENGTH_MS);
            }
        });
    }

    #[test]
    fn songs_of_this_pc_play_and_follow_others() {
        in_real_time(|| {
            let (cache, tracks) = songs("local");
            let path = cache.dir().join("mine.wav");
            std::fs::write(&path, wav()).unwrap();
            let mine = Track { uri: "spotify:local:me:x:mine:5".into(), ..tracks[0].clone() };
            let gone = Track { uri: "spotify:local:me:x:gone:5".into(), ..tracks[0].clone() };
            let files: Files = Arc::new(move |uri| uri.contains(":mine:").then(|| Found::Here(path.clone())));
            let player = Player::spawn(AuthSession::from_access_token("none".into(), None), cache, "0".repeat(40), files);
            player.send(PlayerCommand::SetGapless(true));
            player.play_context("x".into(), vec![mine.clone(), tracks[1].clone(), mine.clone()], 0);
            until(&player, "the file", |s| s.playing && s.position_ms > 100);
            assert_eq!(player.snapshot().now_playing.as_ref().unwrap().uri, mine.uri);
            player.seek_ms(LENGTH_MS - 1000);
            until(&player, "the song of Spotify", |s| name(s) == "b" && s.playing);
            player.seek_ms(LENGTH_MS - 1000);
            until(&player, "the file again", |s| name(s) == mine.uri && s.playing);
            player.play_context("x".into(), vec![gone], 0);
            let start = Instant::now();
            while player.snapshot().error.is_none() {
                assert!(start.elapsed() < Duration::from_secs(20), "a file that is not there is reported");
                std::thread::sleep(Duration::from_millis(1));
            }
        });
    }

    /// One test for all of it, because what songs are asked for in is the same for the whole program.
    #[test]
    fn a_slow_connection_asks_for_less_and_a_calm_one_for_more_again() {
        use rustify_core::spclient::{audio_quality, chosen_quality};
        let (mut engine, tx, load) = loading();
        let wish = chosen_quality();
        engine.load_timeout = Duration::ZERO;
        assert!(matches!(engine.wait_for_load(&load), Some(Err(_))));
        assert_eq!(audio_quality(), wish, "not without the switch");
        engine.apply_meta_command(PlayerCommand::AdaptQuality(true));
        for _ in 0..2 {
            let load = engine.loader.stalled("spotify:track:a");
            assert!(matches!(engine.wait_for_load(&load), Some(Err(_))));
            assert_eq!(audio_quality(), wish.lower(), "one song counts once");
        }
        let here = "spotify:local:x:x:a:3";
        engine.prefetch_uri(here);
        assert_eq!(audio_quality(), wish.lower());
        engine.slow.calm();
        engine.prefetch_uri(here);
        assert_eq!(audio_quality(), wish);

        // A song that is played faster than it arrives.
        rustify_audio::set_silent_output(true);
        let audio = rustify_audio::GrowingAudio::in_memory();
        audio.push(&wav()[..40_000]).unwrap();
        let decoder = StreamDecoder::growing(audio.clone()).unwrap();
        let output = AudioOutput::play_decoder(decoder, Way::PLAIN, LENGTH_MS, None, engine.eq.clone(), 1., "starved").unwrap();
        engine.player = Some(output);
        engine.active = Some(engine.loader.stalled("spotify:track:b"));
        let watch = std::thread::spawn(move || {
            let start = Instant::now();
            while audio_quality() == wish && start.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let now = audio_quality();
            tx.send(PlayerCommand::Stop).unwrap();
            now
        });
        engine.run_active(LENGTH_MS);
        assert_eq!(watch.join().unwrap(), wish.lower());
        engine.apply_meta_command(PlayerCommand::AdaptQuality(false));
        assert_eq!(audio_quality(), wish, "switched off it asks for what was chosen at once");
        audio.finish();
    }

    #[test]
    fn a_song_whose_rest_never_comes_ends_and_a_pause_is_not_counted() {
        rustify_audio::set_silent_output(true);
        let (mut engine, tx, load) = loading();
        engine.load_timeout = Duration::from_millis(200);
        engine.state.playing = true;
        // A second and a bit of it is there.
        let audio = rustify_audio::GrowingAudio::in_memory();
        audio.push(&wav()[..20_000]).unwrap();
        load.ready(2, audio.clone());
        let decoder = StreamDecoder::growing(audio.clone()).unwrap();
        let output = AudioOutput::play_decoder(decoder, Way::PLAIN, LENGTH_MS, None, engine.eq.clone(), 1., "dry").unwrap();
        engine.player = Some(output);
        let shared = engine.shared.clone();
        let (over, ended) = mpsc::channel();
        let watch = std::thread::spawn(move || {
            tx.send(PlayerCommand::SetPaused(true)).unwrap();
            std::thread::sleep(Duration::from_millis(1200));
            let paused = shared.lock().unwrap().clone();
            tx.send(PlayerCommand::SetPaused(false)).unwrap();
            // Whoever waits for this test in vain.
            let _ = ended.recv_timeout(Duration::from_secs(20));
            let _ = tx.send(PlayerCommand::Stop);
            paused
        });
        engine.run_active(LENGTH_MS);
        over.send(()).unwrap();
        let end = engine.shared.lock().unwrap().clone();
        assert!(end.error.as_ref().is_some_and(|e| e.contains("timed out")) && !end.playing && !end.audio_loading);
        assert!(engine.active.is_none(), "the download is stopped");
        assert!(engine.pending_seek.is_some_and(|at| at > 500), "it goes on there: {:?}", engine.pending_seek);
        let paused = watch.join().unwrap();
        assert!(paused.paused && paused.error.is_none());
    }

    /// A song that was just clicked has no name yet, so its length is not known, and a file that still arrives does
    /// not tell it either.
    #[test]
    fn a_song_of_unknown_length_goes_on_where_it_is_told_to() {
        const SONG: &[u8] = include_bytes!("../../rustify-audio/testdata/sweep.ogg");
        rustify_audio::set_silent_output(true);
        let (mut engine, tx, load) = loading();
        let audio = rustify_audio::GrowingAudio::in_memory();
        audio.push(&SONG[..SONG.len() * 9 / 10]).unwrap();
        load.ready(2, audio.clone());
        let song = Track { duration_ms: 0, ..track("b") };
        let decoder = StreamDecoder::growing(audio.clone()).unwrap();
        assert_eq!(decoder.duration_ms(), 0);
        let output = AudioOutput::play_decoder(decoder, Way::PLAIN, 0, None, engine.eq.clone(), 1., "dry").unwrap();
        // It was at this place when the program was closed.
        engine.defer_seek(Some(1500), false);
        let song = engine.begin_track(song);
        assert_eq!(engine.state.position_ms, 1500, "shown while it loads");
        assert!(song.duration_ms == 0 && engine.state.duration_ms == 0);
        let shared = engine.shared.clone();
        let watch = std::thread::spawn(move || {
            let until = |is: &dyn Fn(&PlayerState) -> bool| {
                let start = Instant::now();
                loop {
                    let now = shared.lock().unwrap().clone();
                    if is(&now) || start.elapsed() > Duration::from_secs(20) {
                        return now.position_ms;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            let begun = until(&|s| s.playing);
            tx.send(PlayerCommand::SeekMs(3000)).unwrap();
            let jumped = until(&|s| s.seek_serial > 0);
            let _ = tx.send(PlayerCommand::Stop);
            [begun, jumped]
        });
        engine.start_output(Ok(output), 0, 2, 44_100);
        let [begun, jumped] = watch.join().unwrap();
        assert!((1500..2900).contains(&begun), "it begins at {begun}");
        assert!((3000..4500).contains(&jumped), "it goes on at {jumped}");
        audio.finish();
    }

    #[test]
    fn a_song_that_waits_for_its_rest_is_shown_as_one_that_loads() {
        rustify_audio::set_silent_output(true);
        let (mut engine, tx, load) = loading();
        engine.state.playing = true;
        engine.state.audio_loading = false;
        let audio = rustify_audio::GrowingAudio::in_memory();
        audio.push(&wav()[..20_000]).unwrap();
        load.ready(2, audio.clone());
        let decoder = StreamDecoder::growing(audio.clone()).unwrap();
        let output = AudioOutput::play_decoder(decoder, Way::PLAIN, LENGTH_MS, None, engine.eq.clone(), 1., "dry").unwrap();
        engine.player = Some(output);
        let shared = engine.shared.clone();
        let watch = std::thread::spawn(move || {
            let until = |is: &dyn Fn(&PlayerState) -> bool| {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(20) {
                    let now = shared.lock().unwrap().clone();
                    if is(&now) {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                false
            };
            let waits = until(&|s| s.audio_loading && s.is_on() && s.position_ms > 0);
            tx.send(PlayerCommand::SetPaused(true)).unwrap();
            let rests = until(&|s| s.paused && !s.audio_loading);
            tx.send(PlayerCommand::SetPaused(false)).unwrap();
            let again = until(&|s| s.audio_loading && s.is_on());
            audio.push(&wav()[20_000..]).unwrap();
            audio.finish();
            let goes_on = until(&|s| !s.audio_loading && s.is_playing());
            let _ = tx.send(PlayerCommand::Stop);
            [waits, rests, again, goes_on]
        });
        engine.run_active(LENGTH_MS);
        assert_eq!(watch.join().unwrap(), [true; 4], "waits, rests in a pause, waits again, goes on");
    }

    /// The first song of a list starts before its name is known, and an Ogg file does not tell its length until all of it
    /// is there. A length of 0 made every jump one to the start, while the interface showed the place asked for.
    #[test]
    fn a_jump_in_a_song_of_unknown_length_goes_where_it_was_asked_to() {
        rustify_audio::set_silent_output(true);
        let play = |first: PlayerCommand, then: Option<PlayerCommand>| {
            let (mut engine, tx) = engine();
            let song = track("nameless");
            engine.queue.set_context(String::new(), vec![song.clone()], 0);
            let audio = rustify_audio::GrowingAudio::in_memory();
            audio.push(include_bytes!("../../rustify-audio/testdata/sweep.ogg")).unwrap();
            let load = engine.loader.stalled(&song.uri);
            load.ready(2, audio.clone());
            engine.active = Some(load);
            let shared = engine.shared.clone();
            tx.send(first).unwrap();
            let watch = std::thread::spawn(move || {
                let start = Instant::now();
                let until = |is: &dyn Fn(&PlayerState) -> bool| loop {
                    let now = shared.lock().unwrap().clone();
                    if is(&now) {
                        return now;
                    }
                    assert!(start.elapsed() < Duration::from_secs(20), "it never came");
                    std::thread::sleep(Duration::from_millis(2));
                };
                until(&|s| s.playing);
                then.into_iter().for_each(|c| tx.send(c).unwrap());
                let after = until(&|s| s.playing && s.seek_serial == 1);
                let _ = tx.send(PlayerCommand::Stop);
                audio.finish();
                (after.duration_ms, after.position_ms)
            });
            engine.start_pending(song);
            watch.join().unwrap()
        };
        let jump = || PlayerCommand::SeekMs(3000);
        for (what, (length, at)) in [
            ("while it plays", play(PlayerCommand::SetVolume(1.), Some(jump()))),
            ("while it loads", play(jump(), None)),
        ] {
            assert_eq!(length, 0, "the test needs a song of unknown length");
            assert!((3000..4500).contains(&at), "{what}: {at} ms");
        }

        let (mut engine, tx) = engine();
        engine.apply_meta_command(PlayerCommand::LoadPaused { track: track("nameless"), position_ms: 1000 });
        engine.pending = None;
        tx.send(jump()).unwrap();
        drop(tx);
        let shared = engine.shared.clone();
        engine.run();
        assert_eq!(shared.lock().unwrap().position_ms, 3000, "in a pause");
    }

    #[test]
    fn a_seek_another_output_and_next_leave_a_blend_cleanly() {
        in_real_time(|| {
            let (player, tracks) = playing("leave");
            player.send(blends(&tracks));
            until(&player, "the blend", |s| s.mixing && name(s) == "b");
            player.seek_ms(200);
            let state = until(&player, "the seek", |s| !s.mixing);
            assert!(name(&state) == "b" && state.position_ms < 2000, "{} at {}", name(&state), state.position_ms);
            until(&player, "the next blend", |s| s.mixing && name(s) == "c");
            player.send(PlayerCommand::SetOutput(Some("Speakers".into()), false));
            let state = until(&player, "the other output", |s| !s.mixing && s.playing && !s.audio_loading);
            assert!(name(&state) == "c" && state.position_ms >= 500, "{} at {}", name(&state), state.position_ms);
            player.next();
            let state = until(&player, "next", |s| name(s) == "d" && s.playing);
            assert!(!state.mixing);
        });
    }

    #[test]
    fn a_blend_that_cannot_happen_leaves_the_song_its_whole_length() {
        in_real_time(|| {
            let (player, tracks) = playing("missing");
            // Its file never comes.
            let gone = Track { uri: "spotify:local:x:x:gone:5".into(), ..tracks[1].clone() };
            player.send(PlayerCommand::PlayNext(gone.clone()));
            player.send(blends(&[tracks[0].clone(), gone]));
            until(&player, "the shortened song", |s| s.duration_ms == LEAVE_MS);
            let tail = until(&player, "the rest of the song", |s| {
                assert!(!s.mixing && name(s) == "a");
                s.position_ms > LEAVE_MS + 200
            });
            assert_eq!(tail.duration_ms, LENGTH_MS);
            player.send(PlayerCommand::ClearQueue);
            // Called off while there is time.
            until(&player, "b", |s| name(s) == "b" && s.playing);
            player.send(blends(&tracks));
            until(&player, "the shortened b", |s| s.duration_ms == LEAVE_MS && s.position_ms > 1500);
            player.send(blends(&[]));
            let next = until(&player, "c", |s| {
                assert!(!s.mixing);
                name(s) == "c" && s.playing
            });
            assert!(next.position_ms < 500, "from its start");
        });
    }

    /// Plays a and has b ready, both without sound.
    fn before_a_blend(name: &str) -> (Engine, Sender<PlayerCommand>, Vec<Track>) {
        let (cache, tracks) = songs(name);
        let (tx, rx) = mpsc::channel();
        let loader = Loader::new(ApiClient::new("test"), cache.clone(), String::new()).unwrap();
        let mut engine = Engine::new(Default::default(), rx, loader, cache, Arc::new(EqShared::new()));
        engine.queue.set_context("mix".into(), tracks.clone(), 0);
        engine.apply_meta_command(blends(&tracks[..2]));
        engine.begin_track(tracks[0].clone());
        engine.state.playing = true;
        engine.state.audio_loading = false;
        let blend = Blend { leave_ms: 300, enter_ms: 500, length_ms: 800, speed: 1., ..Default::default() };
        let open = |t: &Track| StreamDecoder::cached(engine.cache.open(&t.uri).unwrap().1).unwrap();
        let output = AudioOutput::play_decoder(open(&tracks[0]), Way::PLAIN, LENGTH_MS, None, engine.eq.clone(), 1., name).unwrap();
        assert!(output.blend_into(open(&tracks[1]), Way::PLAIN, LENGTH_MS, blend));
        engine.player = Some(output);
        engine.coming = Some(ComingSong { track: tracks[1].clone(), blend: Some(blend), way: Way::PLAIN, stage: ComingStage::Ready(2, 8000) });
        (engine, tx, tracks)
    }

    #[test]
    fn a_command_right_after_the_handover_is_about_the_new_song() {
        in_real_time(|| {
            let (mut engine, tx, _) = before_a_blend("race");
            let start = Instant::now();
            while !engine.player.as_ref().unwrap().is_mixing() {
                assert!(start.elapsed() < Duration::from_secs(20), "no blend");
                std::thread::sleep(Duration::from_millis(1));
            }
            // The output is in b already, and the player has not looked yet.
            tx.send(PlayerCommand::SeekMs(4000)).unwrap();
            drop(tx);
            engine.run_active(LENGTH_MS);
            assert!(engine.pending.is_none(), "nothing starts again");
            assert_eq!((name(&engine.state), engine.state.position_ms), ("b", 4000));
        });
    }

    #[test]
    fn another_loudness_also_reaches_the_song_that_is_about_to_come() {
        in_real_time(|| {
            let (mut engine, _tx, tracks) = before_a_blend("level");
            for t in &tracks {
                let song = Loudness { level: -14., peak: 0. };
                engine.levels.note(&t.uri, SongLoudness { song, album: None });
            }
            engine.apply_meta_command(PlayerCommand::Normalize(Some(VolumeLevel::Quiet)));
            let wanted = [0, 1].map(|n| engine.gain(&tracks[n].uri));
            assert!(wanted[1] < 0.9);
            assert_eq!(engine.player.as_ref().unwrap().gains(), (wanted[0], Some(wanted[1])));
        });
    }
}
