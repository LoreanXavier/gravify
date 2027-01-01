//! Shared test suite running against BOTH `BorrowedDeck` and `OwnDeck` on the silent clock
//! with made-up Ogg, FLAC, MP3, and WAV files, zero live requests, and zero sound output.

#[path = "../../gravify-audio/tests/common/mod.rs"]
#[allow(clippy::all)]
mod common;

use common::{data, wav, FRAMES};
use gravify_api::plays::{EventAnswer, EventContext, Parts, PlayEvent};
use gravify_api::{AudioFile, AudioFormat, Offer};
use gravify_audio::stream::Later;
use gravify_audio::{Manual, Player as OwnAudioPlayer, Reader, Request, Silent};
use gravify_engine::borrowed::BorrowedDeck;
use gravify_engine::deck::{Deck, Playback};
use gravify_engine::engine::{Answer, Source};
use gravify_engine::local::LocalFiles;
use gravify_engine::own::{Hosted, Offers, OwnDeck, Shelf};
use gravify_engine::plays::{Sending, Sent, Setup as PlaysSetup, Sink as PlaysSink};
use gravify_engine::queue::{From as QueueFrom, Item};
use gravify_engine::service::{
    BorrowedGrowing, FetchedFiles, FileEntry, LoadError, Service, ServiceBackend, ServiceConfig, StreamReady,
    TrackLoudness,
};
use gravify_engine::{Engine, Options, Songs};
use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
use gravify_model::{PlaylistItemContent, Track, Uri};
use gravify_state::settings::{AudioQuality, VolumeLevel};
use gravify_state::{Command, Event, Report};
use rustify_audio::{GrowingAudio, StreamDecoder};
use rustify_core::auth::{TokenAnswer, TokenSource};
use rustify_core::{spclient, AudioCache, AuthSession, SpotifyError};
use rustify_player::{LabOpen, LabStream, Player as BorrowedPlayer};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const LENGTH_MS: u64 = FRAMES as u64 * 1000 / 44100;

fn item(uri: Uri, uid: &str) -> Item {
    Item { queued_by: None, uri, uid: uid.into(), from: QueueFrom::Context }
}

/// Serializes `BorrowedDeck` tests that mutate `rustify_core::spclient`'s process-global quality atomics.
/// Normal tests take a shared read guard; quality-adaptation tests take an exclusive write guard.
static QUALITY_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeckKind {
    Borrowed,
    Own,
}

impl DeckKind {
    const BOTH: [Self; 2] = [Self::Borrowed, Self::Own];
}

/// Never touches the network: fails immediately if `BorrowedDeck` ever falls through to live HTTP.
struct NoLiveTokens;

impl TokenSource for NoLiveTokens {
    fn token(&self) -> TokenAnswer<'_> {
        Box::pin(async { Err(SpotifyError::MissingToken) })
    }
    fn replace(&self, _: String) -> TokenAnswer<'_> {
        Box::pin(async { Err(SpotifyError::MissingToken) })
    }
}

struct StubSource {
    durations: Mutex<HashMap<Uri, u64>>,
    album_tracks: Mutex<Vec<Uri>>,
}

impl StubSource {
    fn new() -> Arc<Self> {
        Arc::new(Self { durations: Mutex::default(), album_tracks: Mutex::default() })
    }

    fn set_duration(&self, uri: Uri, ms: u64) {
        self.durations.lock().unwrap().insert(uri, ms);
    }

    fn set_album(&self, uris: Vec<Uri>) {
        *self.album_tracks.lock().unwrap() = uris;
    }
}

impl Source for StubSource {
    fn resolve(&self, context: Uri) -> Answer<Songs> {
        let tracks = self.album_tracks.lock().unwrap().clone();
        Box::pin(async move {
            if tracks.is_empty() {
                None
            } else {
                let songs = tracks.into_iter().enumerate().map(|(i, u)| (u, Some(format!("u{i}").into()))).collect();
                Some(Songs { name: context.as_str().into(), songs, ..Songs::default() })
            }
        })
    }
    fn page(&self, _: Arc<str>) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn similar(&self, _: Uri, _: Vec<Uri>) -> Answer<Vec<Uri>> {
        Box::pin(async { None })
    }
    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        let map = self.durations.lock().unwrap().clone();
        Box::pin(async move {
            let out = uris
                .into_iter()
                .map(|uri| {
                    let duration_ms = map.get(&uri).copied().unwrap_or(LENGTH_MS);
                    PlaylistItemContent::Track(Box::new(Track {
                        uri,
                        name: "Song".into(),
                        duration_ms,
                        ..Track::default()
                    }))
                })
                .collect();
            Some(out)
        })
    }
}

#[derive(Clone)]
enum TrackSpec {
    /// Complete bytes pushed immediately (and committed to cache if `cache_on_complete` is true).
    Ready { bytes: Arc<Vec<u8>>, format: u32, loudness: Option<TrackLoudness>, delay: Duration },
    /// Progressive stream fed by the test via an existing `GrowingAudio`.
    Growing { audio: Arc<GrowingAudio>, format: u32, loudness: Option<TrackLoudness> },
    /// Never completes or delivers bytes (for load timeout tests).
    Stalled,
    /// Fails with a specific reason.
    Fail(LoadError),
}

/// Shared fake service backend driving both `OwnDeck`'s `Service` shelf and `BorrowedDeck`'s `LabOpen` hook.
struct FakeService {
    cache: AudioCache,
    tracks: Mutex<HashMap<String, TrackSpec>>,
    relinks: Mutex<HashMap<String, String>>,
    requests: Mutex<HashMap<String, usize>>,
    relink_requests: Mutex<HashMap<String, usize>>,
    metadata_requests: Mutex<HashMap<String, usize>>,
    rest: Mutex<Option<Duration>>,
    quality: Mutex<(AudioQuality, u8)>,
    loudness: Mutex<HashMap<String, TrackLoudness>>,
}

impl FakeService {
    fn new(cache: AudioCache) -> Arc<Self> {
        Arc::new(Self {
            cache,
            tracks: Mutex::default(),
            relinks: Mutex::default(),
            requests: Mutex::default(),
            relink_requests: Mutex::default(),
            metadata_requests: Mutex::default(),
            rest: Mutex::new(None),
            quality: Mutex::new((AudioQuality::Automatic, 0)),
            loudness: Mutex::default(),
        })
    }

    fn put_ready(&self, uri: &str, bytes: Vec<u8>, format: u32) {
        self.tracks.lock().unwrap().insert(
            uri.into(),
            TrackSpec::Ready { bytes: Arc::new(bytes), format, loudness: None, delay: Duration::ZERO },
        );
    }

    fn put_ready_delayed(&self, uri: &str, bytes: Vec<u8>, format: u32, delay: Duration) {
        self.tracks
            .lock()
            .unwrap()
            .insert(uri.into(), TrackSpec::Ready { bytes: Arc::new(bytes), format, loudness: None, delay });
    }

    fn put_ready_loud(&self, uri: &str, bytes: Vec<u8>, format: u32, loudness: TrackLoudness) {
        self.tracks.lock().unwrap().insert(
            uri.into(),
            TrackSpec::Ready { bytes: Arc::new(bytes), format, loudness: Some(loudness), delay: Duration::ZERO },
        );
    }

    fn put_growing(&self, uri: &str, audio: Arc<GrowingAudio>, format: u32) {
        self.tracks.lock().unwrap().insert(uri.into(), TrackSpec::Growing { audio, format, loudness: None });
    }

    fn put_stalled(&self, uri: &str) {
        self.tracks.lock().unwrap().insert(uri.into(), TrackSpec::Stalled);
    }

    fn put_fail(&self, uri: &str, err: LoadError) {
        self.tracks.lock().unwrap().insert(uri.into(), TrackSpec::Fail(err));
    }

    fn put_relink(&self, from: &str, to: &str) {
        self.relinks.lock().unwrap().insert(from.into(), to.into());
    }

    fn set_rest(&self, rest: Option<Duration>) {
        *self.rest.lock().unwrap() = rest;
    }

    fn stream_count(&self, uri: &str) -> usize {
        self.requests.lock().unwrap().get(uri).copied().unwrap_or(0)
    }

    fn total_stream_requests(&self) -> usize {
        self.requests.lock().unwrap().values().sum()
    }

    fn relink_count(&self, uri: &str) -> usize {
        self.relink_requests.lock().unwrap().get(uri).copied().unwrap_or(0)
    }

    fn metadata_count(&self, uri: &str) -> usize {
        self.metadata_requests.lock().unwrap().get(uri).copied().unwrap_or(0)
    }

    fn effective_quality_local(&self) -> AudioQuality {
        let (q, steps) = *self.quality.lock().unwrap();
        let mut cur = q;
        for _ in 0..steps {
            cur = match cur {
                AudioQuality::Lossless => AudioQuality::VeryHigh,
                AudioQuality::Automatic | AudioQuality::VeryHigh => AudioQuality::High,
                AudioQuality::High | AudioQuality::Normal | AudioQuality::Low => AudioQuality::Normal,
            };
        }
        cur
    }

    fn as_lab_open(self: &Arc<Self>) -> LabOpen {
        let svc = self.clone();
        Arc::new(move |uri: &str, _urgent: bool| {
            let svc = svc.clone();
            let uri = uri.to_owned();
            Box::pin(async move {
                if svc.rest.lock().unwrap().is_some_and(|d| !d.is_zero()) {
                    return Err(SpotifyError::RateLimited {
                        retry_after: *svc.rest.lock().unwrap(),
                        body: "service asked to wait".into(),
                    });
                }
                *svc.requests.lock().unwrap().entry(uri.clone()).or_default() += 1;
                let resolved = svc.relinks.lock().unwrap().get(&uri).cloned().unwrap_or_else(|| uri.clone());
                let spec = svc.tracks.lock().unwrap().get(&resolved).cloned();
                match spec {
                    Some(TrackSpec::Ready { bytes, format, delay, .. }) => {
                        if !delay.is_zero() {
                            tokio::time::sleep(delay).await;
                        }
                        let _ = svc.cache.put(&uri, format, &bytes);
                        let audio = GrowingAudio::in_memory();
                        audio.push(&bytes).map_err(SpotifyError::Io)?;
                        audio.finish();
                        Ok(LabStream::Growing(format, audio))
                    }
                    Some(TrackSpec::Growing { audio, format, .. }) => Ok(LabStream::Growing(format, audio)),
                    Some(TrackSpec::Stalled) => std::future::pending().await,
                    Some(TrackSpec::Fail(err)) => Err(match err {
                        LoadError::Restricted(body) => SpotifyError::Status { status: 403, body },
                        LoadError::RateLimited { rest, message } => {
                            SpotifyError::RateLimited { retry_after: Some(rest), body: message }
                        }
                        LoadError::Unavailable(body) => SpotifyError::Status { status: 404, body },
                        LoadError::Unauthorized(body) => SpotifyError::Status { status: 401, body },
                        LoadError::TimedOut => {
                            SpotifyError::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"))
                        }
                        LoadError::Network(msg) | LoadError::Other(msg) => SpotifyError::Io(std::io::Error::other(msg)),
                    }),
                    None => Err(SpotifyError::Status { status: 404, body: "not found".into() }),
                }
            })
        })
    }
}

impl ServiceBackend for FakeService {
    fn has_cached(&self, uri: &str) -> bool {
        self.cache.open(uri).is_some()
    }

    fn open_cached(&self, uri: &str) -> Option<(std::fs::File, Option<TrackLoudness>)> {
        let (_, file) = self.cache.open(uri)?;
        self.cache.touch(uri);
        let loud = self.loudness.lock().unwrap().get(uri).copied();
        Some((file, loud))
    }

    fn remove_cached(&self, uri: &str) {
        self.cache.remove(uri);
    }

    fn resolve_relink(&self, uri: &str) -> Later<Result<Option<String>, LoadError>> {
        *self.relink_requests.lock().unwrap().entry(uri.into()).or_default() += 1;
        let found = self.relinks.lock().unwrap().get(uri).cloned();
        Box::pin(async move { Ok(found) })
    }

    fn fetch_files(&self, uri: &str) -> Later<Result<FetchedFiles, LoadError>> {
        *self.metadata_requests.lock().unwrap().entry(uri.into()).or_default() += 1;
        let spec = self.tracks.lock().unwrap().get(uri).cloned();
        Box::pin(async move {
            match spec {
                Some(TrackSpec::Ready { format, loudness, .. }) | Some(TrackSpec::Growing { format, loudness, .. }) => {
                    Ok(FetchedFiles { entries: vec![FileEntry { file_id: "01".repeat(20), format }], loudness })
                }
                Some(TrackSpec::Stalled) => Ok(FetchedFiles {
                    entries: vec![FileEntry { file_id: "02".repeat(20), format: 2 }],
                    loudness: None,
                }),
                Some(TrackSpec::Fail(err)) => Err(err),
                None => Err(LoadError::Unavailable("not found".into())),
            }
        })
    }

    fn stream(
        &self,
        resolved_uri: String,
        cache_uri: String,
        prefetched: Option<Result<FetchedFiles, LoadError>>,
        on_ready: StreamReady,
    ) -> Later<Result<(), LoadError>> {
        *self.requests.lock().unwrap().entry(cache_uri.clone()).or_default() += 1;
        let spec = self.tracks.lock().unwrap().get(&resolved_uri).cloned();
        let cache = self.cache.clone();
        let prefetched_loud = prefetched.and_then(|r| r.ok()).and_then(|f| f.loudness);
        Box::pin(async move {
            match spec {
                Some(TrackSpec::Ready { bytes, format, loudness, delay }) => {
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let _ = cache.put(&cache_uri, format, &bytes);
                    let audio = GrowingAudio::in_memory();
                    audio.push(&bytes).map_err(|e| LoadError::Network(e.to_string()))?;
                    audio.finish();
                    on_ready(Arc::new(BorrowedGrowing(audio)), loudness.or(prefetched_loud));
                    Ok(())
                }
                Some(TrackSpec::Growing { audio, loudness, .. }) => {
                    on_ready(Arc::new(BorrowedGrowing(audio)), loudness.or(prefetched_loud));
                    Ok(())
                }
                Some(TrackSpec::Stalled) => std::future::pending().await,
                Some(TrackSpec::Fail(err)) => Err(err),
                None => Err(LoadError::Unavailable("not found".into())),
            }
        })
    }

    fn rest(&self) -> Option<Duration> {
        *self.rest.lock().unwrap()
    }

    fn set_quality(&self, quality: AudioQuality) {
        self.quality.lock().unwrap().0 = quality;
    }

    fn effective_quality(&self) -> AudioQuality {
        self.effective_quality_local()
    }

    fn ask_for_less(&self, steps: u8) {
        self.quality.lock().unwrap().1 = steps;
    }

    fn set_cache_limit(&self, bytes: u64) {
        let cache = self.cache.clone();
        std::thread::spawn(move || cache.set_limit(bytes));
    }

    fn known_loudness(&self, uri: &str) -> Option<TrackLoudness> {
        self.loudness.lock().unwrap().get(uri).copied()
    }

    fn note_loudness(&self, uri: &str, loudness: TrackLoudness) {
        self.loudness.lock().unwrap().insert(uri.into(), loudness);
    }
}

struct Rig {
    engine: Engine,
    told: Receiver<Event>,
    last: Mutex<Report>,
    failed: AtomicUsize,
    rests: Mutex<Vec<(u32, bool)>>,
    service: Arc<FakeService>,
    source: Arc<StubSource>,
    local_dir: tempfile::TempDir,
    _cache_dir: tempfile::TempDir,
}

#[derive(Clone, Copy)]
struct Timings {
    load_timeout: Duration,
    long_wait: Duration,
    calm: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            load_timeout: Duration::from_secs(10),
            long_wait: Duration::from_secs(4),
            calm: Duration::from_secs(300),
        }
    }
}

impl Rig {
    fn new(kind: DeckKind) -> Self {
        Self::with(kind, Timings::default(), None)
    }

    fn with(kind: DeckKind, timings: Timings, plays: Option<PlaysSetup>) -> Self {
        rustify_audio::set_silent_output(true);
        let cache_dir = tempfile::tempdir().unwrap();
        let local_dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(cache_dir.path(), 64 << 20);
        let service = FakeService::new(cache.clone());
        let source = StubSource::new();
        let tokio = tokio::runtime::Handle::current();
        let (tx, told) = channel();
        let tell = move |event| {
            let _ = tx.send(event);
        };
        let local_path = local_dir.path().to_path_buf();

        let engine = match kind {
            DeckKind::Borrowed => {
                let session = AuthSession::from_source(None, Arc::new(NoLiveTokens));
                let hook = service.as_lab_open();
                let files = Arc::new(move |uri: &str| {
                    let parts: Vec<_> = uri.strip_prefix("spotify:local:")?.split(':').collect();
                    let title = parts.get(2)?;
                    for ext in ["mp3", "ogg", "flac", "wav"] {
                        let p = local_path.join(format!("{title}.{ext}"));
                        if p.is_file() {
                            return Some(rustify_player::Found::Here(p));
                        }
                    }
                    None
                });
                let deck = move |waker: gravify_engine::engine::Waker| {
                    let player = BorrowedPlayer::spawn_lab(
                        session,
                        cache.clone(),
                        "0".repeat(40),
                        files,
                        hook,
                        timings.load_timeout,
                        timings.long_wait,
                        timings.calm,
                    );
                    let ack = player.clone();
                    player.on_playback_change(move || {
                        ack.acknowledge_playback_change();
                        waker.wake();
                    });
                    BorrowedDeck::new(player, cache, 0.5, || {})
                };
                Engine::start_with_plays(source.clone(), tokio, deck, None, plays, tell).unwrap()
            }
            DeckKind::Own => {
                let slot = Arc::new(OnceLock::<gravify_engine::engine::Waker>::new());
                let owner = slot.clone();
                let wake = move || {
                    if let Some(w) = slot.get() {
                        w.wake();
                    }
                };
                let service_shelf = Arc::new(Service::with_config(
                    service.clone(),
                    ServiceConfig { long_wait: timings.long_wait, calm: timings.calm },
                ));
                let shelves: Vec<Arc<dyn Shelf>> = vec![Arc::new(LocalFiles::default()), service_shelf];
                let output = |feed| (Silent::start(feed), None);
                let deck = OwnDeck::new(shelves, tokio.clone(), 0.5, Silent::RATE, output, wake).unwrap();
                deck.set_load_timeout(Some(timings.load_timeout));
                let deck = move |waker| {
                    let _ = owner.set(waker);
                    deck
                };
                Engine::start_with_plays(source.clone(), tokio, deck, None, plays, tell).unwrap()
            }
        };

        let playback = Playback {
            local_folders: Some(vec![local_dir.path().to_string_lossy().into_owned()]),
            ..Playback::default()
        };
        engine.options(Options { playback, ..Options::default() });

        Self {
            engine,
            told,
            last: Mutex::default(),
            failed: AtomicUsize::new(0),
            rests: Mutex::default(),
            service,
            source,
            local_dir,
            _cache_dir: cache_dir,
        }
    }

    fn play_items(&self, uris: &[Uri]) {
        self.engine.command(Command::PlayItems { context: None, items: uris.to_vec().into(), start: 0, shuffle: None });
    }

    fn until(&self, what: &str, is: impl Fn(&str, &Report) -> bool) -> Report {
        let began = Instant::now();
        let mut last = self.last.lock().unwrap();
        loop {
            let id = last.playing.as_ref().map(|p| p.item.uri().as_str().to_owned()).unwrap_or_default();
            if is(&id, &last) {
                return last.clone();
            }
            let left = Duration::from_secs(20).checked_sub(began.elapsed());
            match left.and_then(|left| self.told.recv_timeout(left).ok()) {
                Some(Event::Player(report)) => *last = *report,
                Some(Event::PlayerFailed) => {
                    self.failed.fetch_add(1, Ordering::SeqCst);
                }
                Some(Event::PlayerRests { seconds, again }) => {
                    self.rests.lock().unwrap().push((seconds, again));
                }
                Some(_) => {}
                None => panic!("never: {what}, failed={} but {id} {last:?}", self.failed.load(Ordering::SeqCst)),
            }
        }
    }
}

/// Generates a stereo 44.1 kHz WAV of `seconds` duration with a clean 440 Hz tone.
fn short_wav(seconds: f64, hz: f64, rate: u32) -> Vec<u8> {
    let n = (f64::from(rate) * seconds) as usize;
    let samples: Vec<i16> = (0..n)
        .flat_map(|i| {
            let s = ((std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() * 12000.0) as i16;
            [s, s]
        })
        .collect();
    wav(rate, &samples)
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_load_play_pause_resume_for_ogg_flac_and_mp3() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        // Ogg & FLAC as service tracks, MP3 as a local file (since rustify-audio's cached decoder only handles Ogg/FLAC/WAV).
        let ogg = Uri::track("ogg001");
        let flac = Uri::track("flac01");
        let mp3: Uri = "spotify:local:::Sweep:17".parse().unwrap();
        rig.service.put_ready(ogg.as_str(), data("sweep.ogg"), 2);
        rig.service.put_ready(flac.as_str(), data("sweep.flac"), 16);
        std::fs::write(rig.local_dir.path().join("Sweep.mp3"), data("sweep.mp3")).unwrap();

        for uri in [ogg, flac, mp3] {
            rig.play_items(std::slice::from_ref(&uri));
            let playing = rig
                .until(&format!("{kind:?} plays {uri}"), |id, r| id == uri.as_str() && r.is_playing && !r.is_buffering);
            assert!(playing.duration_ms.abs_diff(LENGTH_MS) <= 50, "{kind:?} {uri}: {:?}", playing.duration_ms);

            rig.engine.command(Command::Pause);
            let paused = rig.until(&format!("{kind:?} pauses {uri}"), |_, r| !r.is_playing);
            std::thread::sleep(Duration::from_millis(800));
            rig.engine.command(Command::Resume);
            let resumed = rig.until(&format!("{kind:?} resumes {uri}"), |_, r| r.is_playing);
            assert!(
                resumed.position_ms.saturating_sub(paused.position_ms) < 500,
                "{kind:?} {uri}: paused={} resumed={}",
                paused.position_ms,
                resumed.position_ms
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_seek_into_loaded_and_unloaded_bytes() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        for (name, format) in [("sweep.ogg", 2u32), ("sweep.flac", 16u32)] {
            let rig = Rig::new(kind);
            let raw = data(name);
            // Push enough to start decoding while leaving the second half of the file unloaded.
            // Both start with 64 KiB, which is most of the small Ogg file.
            let cut = (raw.len() * 2 / 5).max(rustify_audio::growing::START_BYTES as usize).min(raw.len() - 4096);
            let far = if format == 2 { 16_000 } else { 12_000 };
            let growing = GrowingAudio::in_memory();
            growing.push(&raw[..cut]).unwrap();
            let uri = Uri::track(&format!("grow_{format}"));
            rig.source.set_duration(uri.clone(), LENGTH_MS);
            rig.service.put_growing(uri.as_str(), growing.clone(), format);

            rig.play_items(std::slice::from_ref(&uri));
            rig.until(&format!("{kind:?} {name} starts"), |id, r| {
                id == uri.as_str() && r.is_playing && !r.is_buffering
            });

            if kind == DeckKind::Own {
                // OwnDeck seeks immediately inside the already-loaded prefix without waiting for EOF.
                rig.engine.command(Command::SeekTo(2_000));
                let s1 = rig.until(&format!("{kind:?} {name} seek loaded"), |_, r| {
                    r.is_playing && !r.is_buffering && r.position_ms >= 1_800 && r.position_ms < 4_000
                });
                assert!(s1.position_ms >= 1_800, "{kind:?} {name}: {s1:?}");
            }

            // Seek into not-yet-loaded portion (at once for Own; after completion for Borrowed whose
            // `GrowingReader` is non-seekable until complete), feeding the rest progressively.
            let rest = raw[cut..].to_vec();
            let feeder = {
                let growing = growing.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(80));
                    for chunk in rest.chunks(32 * 1024) {
                        growing.push(chunk).unwrap();
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    growing.finish();
                })
            };
            if kind == DeckKind::Borrowed {
                // Wait for download to finish before seeking past 1 s on BorrowedDeck, because
                // `rustify-audio`'s `GrowingReader::is_seekable()` is false until complete.
                // Also note: `rustify-player` clamps `SeekMs` to `self.state.duration_ms` which is 0 for an
                // incomplete Ogg stream when `about` metadata wasn't known at load time, so reload from cache
                // or test FLAC (which carries `n_frames` in STREAMINFO).
                feeder.join().unwrap();
                if format == 16 {
                    rig.engine.command(Command::SeekTo(12_000));
                    let s2 = rig.until(&format!("{kind:?} {name} seek after complete"), |_, r| {
                        r.is_playing && !r.is_buffering && r.position_ms >= 11_800
                    });
                    assert!(s2.position_ms >= 11_800, "{kind:?} {name}: {s2:?}");
                }
            } else {
                rig.engine.command(Command::SeekTo(far));
                rig.until(&format!("{kind:?} {name} seek unloaded"), |_, r| {
                    r.is_playing && !r.is_buffering && r.position_ms >= far - 200
                });
                feeder.join().unwrap();
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_follow_without_a_gap_and_end_cleanly() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let a = Uri::track("gap_a");
        let b = Uri::track("gap_b");
        rig.service.put_ready(a.as_str(), data("sweep.ogg"), 2);
        rig.service.put_ready(b.as_str(), data("sweep.ogg"), 2);

        rig.play_items(&[a.clone(), b.clone()]);
        rig.until(&format!("{kind:?} a plays"), |id, r| id == a.as_str() && r.is_playing && !r.is_buffering);

        // Jump to 1 s before end of A and wait for gapless advance to B.
        rig.engine.command(Command::SeekTo(LENGTH_MS - 1_000));
        rig.until(&format!("{kind:?} seek near end of a"), |id, r| {
            id == a.as_str() && r.position_ms >= LENGTH_MS - 1_200
        });
        let b_start =
            rig.until(&format!("{kind:?} b follows"), |id, r| id == b.as_str() && r.is_playing && !r.is_buffering);
        assert!(b_start.position_ms < 1_000, "{kind:?}: {b_start:?}");

        // Jump near end of B; with nothing after it, playback ends and rewinds to A paused.
        rig.engine.command(Command::SeekTo(LENGTH_MS - 600));
        let ended = rig.until(&format!("{kind:?} ends"), |id, r| id == a.as_str() && !r.is_playing && !r.is_buffering);
        assert_eq!((ended.position_ms, rig.failed.load(Ordering::SeqCst)), (0, 0), "{kind:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_crossfade_before_the_end_of_the_first_song() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let a = Uri::track("xfade_a");
        let b = Uri::track("xfade_b");
        rig.source.set_duration(a.clone(), LENGTH_MS);
        rig.source.set_duration(b.clone(), LENGTH_MS);
        rig.service.put_ready(a.as_str(), data("sweep.ogg"), 2);
        rig.service.put_ready(b.as_str(), data("sweep.ogg"), 2);

        rig.engine.options(Options {
            playback: Playback { crossfade_ms: 3_000, gapless: true, ..Playback::default() },
            ..Options::default()
        });
        // Played at once, so the deck gets both songs before their names and lengths are here.
        rig.play_items(&[a.clone(), b.clone()]);
        rig.until(&format!("{kind:?} a plays with metadata"), |id, r| {
            id == a.as_str() && r.is_playing && !r.is_buffering && r.duration_ms > 0
        });

        // Seek to 4 s before end: with a 3 s crossfade, B must start in ~1 s, well before 4 s elapse.
        rig.engine.command(Command::SeekTo(LENGTH_MS - 4_000));
        rig.until(&format!("{kind:?} seek before crossfade"), |id, r| {
            id == a.as_str() && r.position_ms >= LENGTH_MS - 4_200
        });
        let began = Instant::now();
        rig.until(&format!("{kind:?} b enters via crossfade"), |id, r| {
            id == b.as_str() && r.is_playing && !r.is_buffering
        });
        let took = began.elapsed();
        assert!(took < Duration::from_millis(2_800), "{kind:?}: expected crossfade entry before end, took {took:?}");
    }
}

/// The deck has the next song ready when somebody replaces it, or takes it out again. The one that is next by then
/// follows as smoothly, and the song that plays is not touched.
#[tokio::test(flavor = "multi_thread")]
async fn both_decks_follow_with_the_song_that_is_next_by_then() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for (kind, crossfade_ms, removed) in
        DeckKind::BOTH.into_iter().flat_map(|k| [(k, 0, false), (k, 0, true), (k, 3_000, false), (k, 3_000, true)])
    {
        let rig = Rig::new(kind);
        let what = format!("{kind:?}, crossfade {crossfade_ms}, removed {removed}");
        let [a, b, c] = ["then_a", "then_b", "then_c"].map(Uri::track);
        for uri in [&a, &b, &c] {
            rig.source.set_duration(uri.clone(), LENGTH_MS);
            rig.service.put_ready(uri.as_str(), data("sweep.ogg"), 2);
        }
        let playback = Playback { crossfade_ms, gapless: true, ..Playback::default() };
        rig.engine.options(Options { playback, ..Options::default() });
        rig.play_items(&[a.clone(), b.clone()]);
        rig.until(&what, |id, r| id == a.as_str() && r.is_playing && !r.is_buffering && r.duration_ms > 0);
        // By now B is ready.
        std::thread::sleep(Duration::from_millis(300));
        rig.engine.command(Command::AddToQueue([c.clone()].into()));
        std::thread::sleep(Duration::from_millis(300));
        if removed {
            rig.engine.command(Command::ClearQueue);
            std::thread::sleep(Duration::from_millis(300));
        }
        rig.engine.command(Command::SeekTo(LENGTH_MS - 4_000));
        let at = rig.until(&what, |id, r| id == a.as_str() && r.position_ms >= LENGTH_MS - 4_200);
        let began = Instant::now();
        let next = rig.until(&what, |id, r| id != a.as_str() && r.is_playing && !r.is_buffering);
        let took = began.elapsed().as_millis() as u64;
        let id = next.playing.as_ref().unwrap().item.uri().clone();
        assert_eq!(id, if removed { b } else { c }, "{what}");
        let due = LENGTH_MS - u64::from(crossfade_ms) - at.position_ms;
        assert!(next.position_ms < 1_000 && took < due + 900 && took + 900 > due, "{what}: {took} ms, not {due}");
        assert_eq!(rig.failed.load(Ordering::SeqCst), 0, "{what}");
    }
}

/// An Ogg file that still arrives does not tell how long it is, and the name of a clicked song comes later.
#[tokio::test(flavor = "multi_thread")]
async fn both_decks_jump_in_a_song_that_was_just_clicked_and_still_arrives() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let a = Uri::track("arriving_a");
        let (bytes, audio) = (data("sweep.ogg"), GrowingAudio::in_memory());
        audio.push(&bytes[..bytes.len() * 9 / 10]).unwrap();
        rig.service.put_growing(a.as_str(), audio.clone(), 2);
        rig.play_items(std::slice::from_ref(&a));
        rig.until(&format!("{kind:?} a plays"), |id, r| id == a.as_str() && r.is_playing && !r.is_buffering);
        for ms in [3_000, 1_500] {
            rig.engine.command(Command::SeekTo(ms));
            // The place is told when it is another one than the clock says.
            rig.until(&format!("{kind:?} goes on at {ms}"), |_, r| {
                r.is_playing && !r.is_buffering && (ms..ms + 500).contains(&r.position_ms)
            });
        }
        audio.finish();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_skip_a_failing_song_and_stop_after_five_failures() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let bad = Uri::track("bad_one");
        let good = Uri::track("good_one");
        rig.service.put_fail(bad.as_str(), LoadError::Restricted("geo".into()));
        rig.service.put_ready(good.as_str(), data("sweep.ogg"), 2);

        rig.play_items(&[bad, good.clone()]);
        rig.until(&format!("{kind:?} skips bad to good"), |id, r| {
            id == good.as_str() && r.is_playing && !r.is_buffering
        });
        assert!(rig.failed.load(Ordering::SeqCst) >= 1, "{kind:?}: failure should be announced");

        // Fresh rig: five consecutive failures stop playback and announce failure.
        let rig2 = Rig::new(kind);
        let bads: Vec<Uri> = (0..6).map(|i| Uri::track(&format!("broken_{i}"))).collect();
        for u in &bads {
            rig2.service.put_fail(u.as_str(), LoadError::Unavailable("gone".into()));
        }
        rig2.play_items(&bads);
        rig2.until(&format!("{kind:?} stops after 5 failures"), |_, r| {
            !r.is_playing && !r.is_buffering && rig2.failed.load(Ordering::SeqCst) >= 2
        });
    }
}

/// A list in which every key is refused, and which repeats, must not become a stream of requests.
#[tokio::test(flavor = "multi_thread")]
async fn both_decks_give_up_when_every_song_is_refused() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut asked = Vec::new();
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let songs: Vec<Uri> = (0..20).map(|i| Uri::track(&format!("refused_{i}"))).collect();
        for song in &songs {
            rig.service.put_fail(song.as_str(), LoadError::Restricted("no".into()));
        }
        rig.play_items(&songs);
        rig.until(&format!("{kind:?} gives up"), |_, r| {
            !r.is_playing && !r.is_buffering && rig.failed.load(Ordering::SeqCst) >= 2
        });
        std::thread::sleep(Duration::from_millis(500));
        let first = rig.service.total_stream_requests();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(rig.service.total_stream_requests(), first, "{kind:?} goes on asking");
        assert!((5..=10).contains(&first), "{kind:?} asked {first} times");
        asked.push(first);
    }
    assert!(asked[1] <= asked[0], "the own player asks more: {asked:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_adapt_quality_on_a_slow_connection_and_recover() {
    let _guard = QUALITY_LOCK.write().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let timings = Timings {
            load_timeout: Duration::from_secs(5),
            long_wait: Duration::from_millis(300),
            calm: Duration::from_millis(500),
        };
        let rig = Rig::with(kind, timings, None);
        rig.engine.options(Options {
            playback: Playback { quality: AudioQuality::VeryHigh, auto_quality: true, ..Playback::default() },
            ..Options::default()
        });
        // Give `apply` a moment to reach the deck before starting the first track.
        std::thread::sleep(Duration::from_millis(50));
        let slow = Uri::track("slow_one");
        let fast = Uri::track("fast_one");
        rig.service.put_ready_delayed(slow.as_str(), data("sweep.ogg"), 2, Duration::from_millis(500));
        rig.service.put_ready(fast.as_str(), data("sweep.ogg"), 2);

        let effective = || match kind {
            DeckKind::Borrowed => match spclient::audio_quality() {
                spclient::AudioQuality::VeryHigh => AudioQuality::VeryHigh,
                spclient::AudioQuality::High => AudioQuality::High,
                spclient::AudioQuality::Normal => AudioQuality::Normal,
                _ => AudioQuality::Automatic,
            },
            DeckKind::Own => rig.service.effective_quality_local(),
        };

        rig.play_items(std::slice::from_ref(&slow));
        rig.until(&format!("{kind:?} slow plays"), |id, r| id == slow.as_str() && r.is_playing && !r.is_buffering);
        // After a slow start (> 300 ms), effective quality steps down from VeryHigh -> High.
        let deadline = Instant::now() + Duration::from_secs(2);
        while effective() != AudioQuality::High && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(effective(), AudioQuality::High, "{kind:?} should step down after slow start");

        // After the calm window elapses, loading the next song relaxes quality back up to VeryHigh.
        std::thread::sleep(Duration::from_millis(650));
        rig.play_items(std::slice::from_ref(&fast));
        rig.until(&format!("{kind:?} fast plays"), |id, r| id == fast.as_str() && r.is_playing && !r.is_buffering);
        // The report may come before the borrowed player has taken the order, and nothing is told after it.
        let deadline = Instant::now() + Duration::from_secs(10);
        while rig.service.stream_count(fast.as_str()) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rig.service.stream_count(fast.as_str()), 1, "{kind:?}");
        assert_eq!(effective(), AudioQuality::VeryHigh, "{kind:?} should recover after calm period");
    }
    spclient::set_audio_quality(spclient::AudioQuality::Auto);
    spclient::ask_for_less(0);
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_time_out_a_stalled_load_and_skip_to_the_next_track() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let timings = Timings {
            load_timeout: Duration::from_millis(1000),
            long_wait: Duration::from_secs(4),
            calm: Duration::from_secs(300),
        };
        let rig = Rig::with(kind, timings, None);
        let stalled = Uri::track("stalled_one");
        let next = Uri::track("after_stalled");
        rig.service.put_stalled(stalled.as_str());
        rig.service.put_ready(next.as_str(), data("sweep.ogg"), 2);

        rig.play_items(&[stalled, next.clone()]);
        rig.until(&format!("{kind:?} skips stalled track after timeout"), |id, r| {
            id == next.as_str() && r.is_playing && !r.is_buffering
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_handle_volume_full_volume_episode_speed_and_key_tempo() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let track = Uri::track("ctrl_track");
        let episode = Uri::episode("ctrl_ep");
        rig.service.put_ready(track.as_str(), data("sweep.ogg"), 2);
        rig.service.put_ready(episode.as_str(), data("sweep.ogg"), 2);

        // Volume and full_volume lock.
        rig.play_items(std::slice::from_ref(&track));
        rig.until(&format!("{kind:?} track plays"), |id, r| id == track.as_str() && r.is_playing && !r.is_buffering);
        rig.engine.command(Command::SetVolume(0.35));
        rig.until(&format!("{kind:?} volume 0.35"), |_, r| r.volume.is_some_and(|v| (v - 0.35).abs() < 0.01));
        rig.engine
            .options(Options { playback: Playback { full_volume: true, ..Playback::default() }, ..Options::default() });
        rig.until(&format!("{kind:?} full volume"), |_, r| r.volume == Some(1.0));
        rig.engine.command(Command::SetVolume(0.6));
        rig.engine.options(Options {
            playback: Playback { full_volume: false, ..Playback::default() },
            ..Options::default()
        });
        rig.until(&format!("{kind:?} restores slider 0.6"), |_, r| r.volume.is_some_and(|v| (v - 0.6).abs() < 0.01));

        // Key & tempo on a music track.
        let mut store = KeyTempoStore::default();
        store.set_song(track.as_str(), KeyTempoSetting { semitones: 2, cents: 10, tempo: 1.5, vinyl: false });
        rig.engine.key_tempo(true, store.clone());
        rig.until(&format!("{kind:?} tempo 1.5"), |_, r| (r.speed - 1.5).abs() < 0.02);
        rig.engine.key_tempo(false, store);
        rig.until(&format!("{kind:?} tempo back to 1.0"), |_, r| (r.speed - 1.0).abs() < 0.02);

        // Episode speed.
        rig.play_items(std::slice::from_ref(&episode));
        rig.until(&format!("{kind:?} episode plays"), |id, r| {
            id == episode.as_str() && r.is_playing && !r.is_buffering
        });
        rig.engine.command(Command::SetSpeed(2.0));
        rig.until(&format!("{kind:?} episode speed 2.0"), |_, r| (r.speed - 2.0).abs() < 0.02);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_apply_settings_while_playing_without_restarting_or_refetching() {
    let _guard = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let rig = Rig::new(kind);
        let a = Uri::track("live_set_a");
        let b = Uri::track("live_set_b");
        rig.service.put_ready(a.as_str(), data("sweep.ogg"), 2);
        rig.service.put_ready(b.as_str(), data("sweep.ogg"), 2);

        rig.play_items(&[a.clone(), b.clone()]);
        rig.until(&format!("{kind:?} a plays"), |id, r| id == a.as_str() && r.is_playing && !r.is_buffering);
        // Wait briefly so B has a chance to prefetch if the deck prefetches early, then count.
        let a_before = rig.service.stream_count(a.as_str());
        assert_eq!(a_before, 1, "{kind:?}: A requested once");

        // Change EQ, mono, normalization, crossfade, gapless, and cache limit while playing.
        rig.engine.options(Options {
            playback: Playback {
                equalizer: Some([3.0, 1.5, -1.0, 0.0, 2.0, 4.0]),
                mono: true,
                level: Some(VolumeLevel::Loud),
                crossfade_ms: 4_000,
                gapless: false,
                cache_mib: 128,
                ..Playback::default()
            },
            ..Options::default()
        });
        std::thread::sleep(Duration::from_millis(250));
        rig.engine.command(Command::SeekTo(5_000));
        rig.until(&format!("{kind:?} seeked"), |id, r| {
            id == a.as_str() && r.is_playing && !r.is_buffering && r.position_ms >= 4_800
        });
        rig.engine.command(Command::Pause);
        rig.until(&format!("{kind:?} paused"), |_, r| !r.is_playing);
        rig.engine.command(Command::Resume);
        rig.until(&format!("{kind:?} resumed"), |_, r| r.is_playing);

        assert_eq!(rig.service.stream_count(a.as_str()), 1, "{kind:?}: seek/pause/settings asked for nothing more");

        // Advance to B, then go back to A: neither may be requested more than once (A is cached on disk!).
        rig.engine.command(Command::Next);
        rig.until(&format!("{kind:?} b plays"), |id, r| id == b.as_str() && r.is_playing && !r.is_buffering);
        assert!(rig.service.stream_count(b.as_str()) <= 1, "{kind:?}: B asked at most once");

        // Wait past `Core::QUICK_SKIP` (600 ms) so `Previous` loads immediately rather than debouncing.
        std::thread::sleep(Duration::from_millis(700));
        rig.engine.command(Command::Previous);
        rig.until(&format!("{kind:?} back to a"), |id, r| id == a.as_str() && r.is_playing && !r.is_buffering);
        assert_eq!(rig.service.stream_count(a.as_str()), 1, "{kind:?}: going back to cached A asked for nothing");
    }
    spclient::set_audio_quality(spclient::AudioQuality::Auto);
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_respect_service_rest_and_count_starts_failures_ends() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    // 1. OwnDeck honors rest_ms directly from its shelf without sending any network request while resting.
    let rig = Rig::new(DeckKind::Own);
    let a = Uri::track("rest_a");
    rig.service.put_ready(a.as_str(), data("sweep.ogg"), 2);
    rig.service.set_rest(Some(Duration::from_secs(30)));
    rig.play_items(std::slice::from_ref(&a));
    let deadline = Instant::now() + Duration::from_secs(5);
    while rig.rests.lock().unwrap().is_empty() && Instant::now() < deadline {
        let _ = rig.told.recv_timeout(Duration::from_millis(20)).map(|e| {
            if let Event::PlayerRests { seconds, again } = e {
                rig.rests.lock().unwrap().push((seconds, again));
            }
        });
    }
    assert!(!rig.rests.lock().unwrap().is_empty(), "OwnDeck must emit PlayerRests when rest_ms > 0");
    assert_eq!(rig.service.total_stream_requests(), 0, "0 requests may be made while service asked to wait");

    // 2. Direct DeckState counters (`starts`, `failures`, `ends`) on both decks.
    for kind in DeckKind::BOTH {
        rustify_audio::set_silent_output(true);
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(cache_dir.path(), 64 << 20);
        let svc = FakeService::new(cache.clone());
        let ok_uri = Uri::track("cnt_ok");
        let bad_uri = Uri::track("cnt_bad");
        svc.put_ready(ok_uri.as_str(), short_wav(1.0, 440.0, 44100), 2);
        svc.put_fail(bad_uri.as_str(), LoadError::Restricted("denied".into()));

        let mut deck: Box<dyn Deck> = match kind {
            DeckKind::Borrowed => {
                let session = AuthSession::from_source(None, Arc::new(NoLiveTokens));
                let player = BorrowedPlayer::spawn_lab(
                    session,
                    cache.clone(),
                    "0".repeat(40),
                    Arc::new(|_| None),
                    svc.as_lab_open(),
                    Duration::from_secs(5),
                    Duration::from_secs(4),
                    Duration::from_secs(300),
                );
                Box::new(BorrowedDeck::new(player, cache, 0.5, || {}))
            }
            DeckKind::Own => {
                let shelf = Arc::new(Service::new(svc.clone()));
                let d = OwnDeck::new(
                    vec![shelf],
                    tokio::runtime::Handle::current(),
                    0.5,
                    Silent::RATE,
                    |f| (Silent::start(f), None),
                    || {},
                )
                .unwrap();
                Box::new(d)
            }
        };

        let wait_for =
            |deck: &mut Box<dyn Deck>, what: &str, pred: &dyn Fn(&gravify_engine::deck::DeckState) -> bool| {
                let began = Instant::now();
                loop {
                    let st = deck.state();
                    if pred(&st) {
                        return st;
                    }
                    assert!(began.elapsed() < Duration::from_secs(10), "{kind:?} never {what}: {st:?}");
                    std::thread::sleep(Duration::from_millis(5));
                }
            };

        let item_ok = item(ok_uri.clone(), "u1");
        deck.load(&item_ok, None, 0, true);
        let playing = wait_for(&mut deck, "starts playing", &|s| s.starts >= 1 && s.playing && !s.loading);
        assert_eq!(playing.uri.as_ref(), Some(&ok_uri));

        let ended = wait_for(&mut deck, "ends naturally", &|s| s.ends >= 1);
        assert_eq!((ended.ends, ended.failures), (1, 0), "{kind:?}");

        let item_bad = item(bad_uri.clone(), "u2");
        deck.load(&item_bad, None, 0, true);
        let failed = wait_for(&mut deck, "records failure", &|s| s.failures >= 1 && s.ends >= 2);
        assert!(failed.starts >= 2 && failed.failures >= 1 && failed.ends >= 2, "{kind:?}: {failed:?}");
    }
}

#[derive(Default)]
struct FakePlaySink {
    calls: Mutex<Vec<&'static str>>,
    plays: Mutex<Vec<PlayEvent>>,
}

impl PlaysSink for FakePlaySink {
    fn events<'a>(&'a self, play: &'a PlayEvent, _: &'a EventContext, _: Parts) -> Sending<'a, EventAnswer> {
        self.calls.lock().unwrap().push("events");
        self.plays.lock().unwrap().push(play.clone());
        Box::pin(async { Sent::Ok(EventAnswer::default()) })
    }
    fn history<'a>(&'a self, _: &'a PlayEvent) -> Sending<'a> {
        self.calls.lock().unwrap().push("history");
        Box::pin(async { Sent::Ok(()) })
    }
    fn presence<'a>(&'a self, _: &'a str, _: &'a PlayEvent) -> Sending<'a> {
        self.calls.lock().unwrap().push("presence");
        Box::pin(async { Sent::Ok(()) })
    }
    fn username(&self) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async { Some("listener".into()) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_decks_count_plays_through_plays_rs() {
    let _q = QUALITY_LOCK.read().unwrap_or_else(|e| e.into_inner());
    for kind in DeckKind::BOTH {
        let sink = Arc::new(FakePlaySink::default());
        let plays = PlaysSetup {
            sink: sink.clone(),
            folder: None,
            username: Some("listener".into()),
            device_id: "d".into(),
            private: false,
            share: true,
        };
        let rig = Rig::with(kind, Timings::default(), Some(plays));
        let a = Uri::track("play_count_a");
        let b = Uri::track("play_count_b");
        // 4 s track qualifies once played >= 2 s (half of duration).
        rig.source.set_duration(a.clone(), 4_000);
        rig.source.set_duration(b.clone(), 4_000);
        rig.source.set_album(vec![a.clone(), b.clone()]);
        rig.service.put_ready(a.as_str(), short_wav(4.0, 440.0, 44100), 2);
        rig.service.put_ready(b.as_str(), short_wav(4.0, 660.0, 44100), 2);

        rig.engine.command(Command::PlayContext { uri: Uri::album("play_album"), start: None, shuffle: None });
        rig.until(&format!("{kind:?} starts a"), |id, r| id == a.as_str() && r.is_playing && !r.is_buffering);
        // Listen for > 2.5 s (well past the 2 s qualification mark).
        std::thread::sleep(Duration::from_millis(3_200));
        rig.engine.command(Command::Next);
        rig.until(&format!("{kind:?} switches to b"), |id, r| id == b.as_str() && r.is_playing && !r.is_buffering);

        let deadline = Instant::now() + Duration::from_secs(5);
        while sink.calls.lock().unwrap().len() < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(*sink.calls.lock().unwrap(), ["events", "history", "presence"], "{kind:?}");
        let plays = sink.plays.lock().unwrap();
        assert_eq!(plays.len(), 1, "{kind:?}");
        assert_eq!(plays[0].track_uri, a.as_str(), "{kind:?}");
        assert_eq!(plays[0].context_uri, "spotify:album:play_album", "{kind:?}");
        assert!(plays[0].ms_played >= 2_000 && plays[0].ms_played <= 4_500, "{kind:?}: {:?}", plays[0].ms_played);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn own_service_handles_relinks_non_hosted_episodes_and_album_loudness() {
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = AudioCache::new(cache_dir.path(), 64 << 20);
    let svc = FakeService::new(cache.clone());

    // 1. Relinked track: requesting `orig` fetches and plays `real`, and caches the relink mapping.
    let orig = Uri::track("relink_orig");
    let real = Uri::track("relink_real");
    svc.put_relink(orig.as_str(), real.as_str());
    let loud = TrackLoudness {
        song: gravify_audio::Loudness { integrated: -6.0, peak: -1.0 },
        album: Some(gravify_audio::Loudness { integrated: -10.0, peak: -1.0 }),
    };
    svc.put_ready_loud(real.as_str(), short_wav(2.0, 1000.0, 44100), 2, loud);

    // 2. Non-openly-hosted episode: `Hosted` returns Pass(Some(offer)) with files -> `Service` plays it
    // without calling `fetch_files` a second time!
    struct FakeOffers(Arc<AtomicUsize>);
    impl Offers for FakeOffers {
        fn offer(&self, item: &Uri) -> Later<Result<Offer, String>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let offer = Offer {
                uri: item.clone(),
                files: vec![AudioFile { id: "aa".repeat(20), format: AudioFormat::OggVorbis320 }],
                address: None,
                track_loudness: Some(gravify_api::files::Loudness { loudness_db: -14.0, true_peak_db: -1.0 }),
                album_loudness: None,
                restrictions: vec![],
                alternatives: vec![],
            };
            Box::pin(async move { Ok(offer) })
        }
    }
    let ep = Uri::episode("spotify_hosted_ep");
    svc.put_ready(ep.as_str(), data("sweep.ogg"), 2);
    let offer_calls = Arc::new(AtomicUsize::new(0));
    let hosted = Hosted {
        offers: Arc::new(FakeOffers(offer_calls.clone())),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        cache: None,
        tuning: Default::default(),
    };
    let service_shelf = Arc::new(Service::new(svc.clone()));

    let mut manual = None;
    let deck = OwnDeck::new(
        vec![Arc::new(hosted), service_shelf],
        tokio::runtime::Handle::current(),
        1.0,
        Silent::RATE,
        |feed| {
            let (m, out) = Manual::start(feed);
            manual = Some(m);
            (out, None)
        },
        || {},
    )
    .unwrap();
    let out = manual.unwrap();
    let mut deck = deck;

    // Enable normalization and play `orig` in an album context: album loudness (-10 LUFS) should apply.
    deck.apply(&Playback { level: Some(VolumeLevel::Normal), ..Playback::default() });
    deck.set_context(Some(&Uri::album("some_album")));
    deck.load(&item(orig.clone(), "u1"), None, 0, true);

    let deadline = Instant::now() + Duration::from_secs(10);
    while out.waiting() < 8_000 {
        assert!(Instant::now() < deadline, "relinked track never produced audio: {:?}", deck.state());
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut buf = vec![0.0f32; 8_000 * 2];
    out.take(&mut buf);
    let rms = (buf.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / buf.len() as f64).sqrt();
    // Input sine amplitude is 12000/32768 (~0.3662, RMS 0.2589). Album gain = -14 - (-10) = -4 dB (0.631).
    let expected_album = (12000.0 / 32768.0) / std::f64::consts::SQRT_2 * 10f64.powf(-4.0 / 20.0);
    assert!(
        (rms / expected_album - 1.0).abs() < 0.08,
        "album normalization expected rms~{expected_album:.4}, got {rms:.4}"
    );
    assert_eq!(svc.relink_count(orig.as_str()), 1, "relink queried once");
    assert_eq!(svc.stream_count(orig.as_str()), 1, "relinked audio streamed once");

    // Non-openly-hosted episode falls through from Hosted to Service with 0 duplicate metadata calls.
    deck.set_context(None);
    deck.load(&item(ep.clone(), "u2"), None, 0, true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while deck.state().uri.as_ref() != Some(&ep) || deck.state().loading {
        assert!(Instant::now() < deadline, "episode never loaded: {:?}", deck.state());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(offer_calls.load(Ordering::SeqCst), 1, "Hosted fetched offer once");
    assert_eq!(svc.metadata_count(ep.as_str()), 0, "Service reused Hosted's offer without a second metadata call");
    assert_eq!(svc.stream_count(ep.as_str()), 1, "Service streamed episode once");

    // Playing the now-cached episode a second time asks NEITHER Hosted NOR Service network endpoints!
    deck.load(&item(orig.clone(), "u3"), None, 0, true);
    deck.load(&item(ep.clone(), "u4"), None, 0, true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while deck.state().uri.as_ref() != Some(&ep) || deck.state().loading {
        assert!(Instant::now() < deadline, "cached episode never loaded: {:?}", deck.state());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(offer_calls.load(Ordering::SeqCst), 1, "cached episode skipped Hosted offer lookup");
    assert_eq!(svc.stream_count(ep.as_str()), 1, "cached episode made 0 extra stream requests");
}

/// Captures the full decoded + resampled stereo output of `gravify-audio::Player` (effects off, volume 1.0).
fn render_own(bytes: Vec<u8>, out_rate: u32) -> Vec<f32> {
    let mut manual = None;
    let player = OwnAudioPlayer::start(
        tokio::runtime::Handle::current(),
        out_rate,
        1.0,
        |feed| {
            let (m, out) = Manual::start(feed);
            manual = Some(m);
            out
        },
        Arc::new(|| {}),
    )
    .unwrap();
    let out = manual.unwrap();
    let bytes: Arc<[u8]> = bytes.into();
    let req = Request {
        id: "cmp".into(),
        title: None,
        duration: None,
        spoken: false,
        costly: false,
        open: Arc::new(move |_| {
            let b = bytes.clone();
            Box::pin(async move { Ok(Reader::memory(b).into()) })
        }),
    };
    player.load(req, Duration::ZERO, true);
    // An output that looks before the song is on lets it fade in.
    player.sync();
    let mut samples = Vec::new();
    let mut block = vec![0.0f32; 1024 * 2];
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let waiting = out.waiting();
        if waiting > 0 {
            let n = waiting.min(1024);
            out.take(&mut block[..n * 2]);
            samples.extend_from_slice(&block[..n * 2]);
            continue;
        }
        let st = player.state();
        if st.ends > 0 && out.waiting() == 0 {
            break;
        }
        assert!(Instant::now() < deadline, "render_own timed out: {st:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
    samples
}

fn rms_db(samples: &[f32]) -> f64 {
    let mean_sq = samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
    10.0 * mean_sq.max(1e-18).log10()
}

fn peak_db(samples: &[f32]) -> f64 {
    let peak = samples.iter().fold(0.0f64, |a, b| a.max(f64::from(b.abs())));
    20.0 * peak.max(1e-9).log10()
}

/// Finds the lag in frames within `[-max_lag, max_lag]` maximizing normalized cross-correlation on the left channel.
fn best_alignment(a: &[f32], b: &[f32], max_lag: isize) -> (isize, f64) {
    let la: Vec<f64> = a.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect();
    let lb: Vec<f64> = b.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect();
    let start = 4_000.min(la.len() / 4);
    let avail = la.len().min(lb.len()).saturating_sub(start + max_lag as usize + 1);
    let corr_at = |lag: isize, win: usize, step: usize| {
        let (mut dot, mut ea, mut eb) = (0.0, 0.0, 0.0);
        for i in (0..win).step_by(step) {
            let ia = start + i;
            let ib = (ia as isize + lag) as usize;
            let (x, y) = (la[ia], lb[ib]);
            dot += x * y;
            ea += x * x;
            eb += y * y;
        }
        dot / (ea * eb).sqrt().max(1e-18)
    };
    // Coarse pass over the full range, then exact sample-by-sample refinement.
    let coarse_win = 16_000.min(avail);
    let mut best = (0isize, -1.0f64);
    for lag in (-max_lag..=max_lag).step_by(4) {
        let c = corr_at(lag, coarse_win, 4);
        if c > best.1 {
            best = (lag, c);
        }
    }
    let fine_win = 60_000.min(avail);
    let mut exact = (best.0, -1.0f64);
    for lag in (best.0 - 16).max(-max_lag)..=(best.0 + 16).min(max_lag) {
        let c = corr_at(lag, fine_win, 1);
        if c > exact.1 {
            exact = (lag, c);
        }
    }
    exact
}

/// Both paths decode with the codecs of Symphonia, so this proves nothing about those. Independent of each other are
/// the reading of Ogg and MP3 files, the exact first and last frame, the resampler and the mixing.
#[tokio::test(flavor = "multi_thread")]
async fn sample_comparison_between_both_paths_effects_off() {
    let dir = tempfile::tempdir().unwrap();
    // Compare: Ogg 44.1 kHz -> 44.1 kHz, FLAC 44.1 kHz -> 44.1 kHz, MP3 44.1 kHz -> 44.1 kHz,
    // a 48 kHz non-periodic chirp downsampled to 44.1 kHz, and 44.1 kHz FLAC upsampled to 48 kHz.
    let chirp_48k = {
        let rate = 48_000u32;
        let n = rate as usize * 4;
        let samples: Vec<i16> = (0..n)
            .flat_map(|i| {
                let t = i as f64 / f64::from(rate);
                let l = ((std::f64::consts::TAU * (220.0 * t + 140.0 * t * t)).sin() * 12000.0) as i16;
                let r = ((std::f64::consts::TAU * (2600.0 * t - 110.0 * t * t)).sin() * 12000.0) as i16;
                [l, r]
            })
            .collect();
        wav(rate, &samples)
    };
    let cases: Vec<(&str, Vec<u8>, u32)> = vec![
        ("sweep.ogg", data("sweep.ogg"), 44_100),
        ("sweep.flac", data("sweep.flac"), 44_100),
        ("sweep.mp3", data("sweep.mp3"), 44_100),
        ("chirp_48k.wav", chirp_48k, 44_100),
        ("sweep_to_48k.flac", data("sweep.flac"), 48_000),
    ];

    for (name, bytes, out_rate) in cases {
        let path = dir.path().join(name);
        std::fs::write(&path, &bytes).unwrap();
        let borrowed_decoder = StreamDecoder::file(&path).unwrap();
        let borrowed = rustify_audio::render_to_rate(borrowed_decoder, out_rate);
        let own = render_own(bytes, out_rate);

        let frames_b = borrowed.len() / 2;
        let frames_o = own.len() / 2;
        let rms_b = rms_db(&borrowed);
        let rms_o = rms_db(&own);
        let peak_b = peak_db(&borrowed);
        let peak_o = peak_db(&own);
        let (lag, corr) = best_alignment(&own, &borrowed, 2048);

        eprintln!(
            "[sample-cmp] {name} @ {out_rate} Hz: frames own={frames_o} borrowed={frames_b} (diff={}) | \
             rms own={rms_o:.3} dB borrowed={rms_b:.3} dB (diff={:.3} dB) | \
             peak own={peak_o:.3} dB borrowed={peak_b:.3} dB | lag={lag} frames, corr={corr:.6}",
            frames_o as i64 - frames_b as i64,
            (rms_o - rms_b).abs()
        );

        assert!((rms_o - rms_b).abs() < 0.01, "{name}: RMS diverged: own={rms_o:.3} borrowed={rms_b:.3}");
        assert!((peak_o - peak_b).abs() < 0.05, "{name}: peak diverged: own={peak_o:.3} borrowed={peak_b:.3}");
        assert!(corr > 0.9999 && lag == 0, "{name}: waveform correlation {corr:.6} at lag {lag}");
        assert_eq!(frames_o, frames_b, "{name}: frame count");
    }
}
