//! Plays one song and goes on with the next one, without a gap or with an overlap.
//!
//! One thread decodes, mixes and writes into the [`ring`](crate::ring) and sleeps while there is enough in it. What happens at a certain
//! frame, such as the start of the next song, is written down as a mark and takes effect when that frame is heard.
//! Commands change what [`Player::state`] tells at once and reach the thread in their order.
//!
//! The ring holds more than a second. For a setting to be heard at once, the thread takes back what is not heard yet,
//! goes back in the songs and makes it again.

use crate::effects::{factor, Chain, Loudness, Sound};
use crate::output::Output;
use crate::ring::{ring, Feed, Feeder, Knobs};
use crate::stream::{Later, Notify, Reader};
use crate::transition::{Span, Strip, Transition};
use crate::voice::{Attempt, Glide, Loud, Slot, Supply, Track, Voice};
use gravify_beat::{Heard, Stage};
use gravify_pitch::{Tune, Tunes};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Default maximum time without progress while waiting for a playing track to load.
pub const DEFAULT_LOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// So many times longer somebody who has heard the start of a song waits for the rest: the loader looks for a new
/// connection meanwhile.
const PATIENCE_WITHIN: u32 = 3;

/// Frames of decoded sound, about a second and a half.
const RING: usize = 1 << 16;
/// Decoding goes on when less than this is left.
const LOW: usize = RING / 2;
/// The same for whoever nods, in so many seconds from the start of a song or from a jump: his beat takes 1.25 s of sound
/// to be found and up to 6 s to be clear, and it has to be known before it is heard.
const LOW_NEW: usize = RING - 2 * BLOCK;
const NEW: f64 = 6.0;
/// The next song is loaded when this much of the current one is still to be decoded.
const EARLY: Duration = Duration::from_secs(30);
/// The same for one that is costly, and what is added when the two overlap.
const EARLY_COSTLY: Duration = Duration::from_secs(12);
const EARLY_BLEND: Duration = Duration::from_secs(8);
/// A costly next song is loaded once for each song as soon as nothing else is, after so many seconds of listening.
const AT_EASE: f64 = 1.5;
/// Longer ones wait until they are needed.
const LONG: Duration = Duration::from_secs(600);
/// Seconds before the last frame at which the player stops waiting for the next song or for word of one.
const LATE: f64 = 0.1;
/// The output may be this far ahead of what it has told.
const MARGIN: f64 = 0.1;
/// Seconds in which the sound with new settings takes over from the old one.
const BLEND: f64 = 0.020;
/// Seconds that are made before that and thrown away, so that filters and limiter are settled.
const LEAD: f64 = 0.050;
/// Extra warmup when the phase vocoder is active (covers 1.5x the 4096-sample FFT window).
const LEAD_TUNE: f64 = 0.140;
/// Seconds of silence between two songs when they shall not follow without a gap. Ours, not confirmed.
const GAP: f64 = 0.2;
/// A transition that has less than these seconds left is not begun any more.
const TOO_LATE: f64 = 0.25;
/// A next song that came too late for the start of the transition is tried again after so many seconds.
const AGAIN: f64 = 0.5;
/// The next overlap begins at the earliest so many seconds after the last sound of the song before.
const PAST_OLD: f64 = 0.15;
/// Frames that are mixed at a time.
const BLOCK: usize = 2048;
/// A song of which nobody knows how long it is.
const ENDLESS: Duration = Duration::from_secs(1 << 20);
/// How slow and how fast a podcast can be.
const SPEEDS: std::ops::RangeInclusive<f32> = 0.5..=3.5;

/// A file, and what is known of how loud it is.
pub struct Media {
    pub reader: Reader,
    pub loudness: Option<Loudness>,
    /// Loudness of the whole album from metadata, when available.
    pub album_loudness: Option<Loudness>,
    /// If the loudness is not known, it may be measured. All of the file has to be on this PC for that.
    pub measure: bool,
    /// Called when the file turns out to be damaged. `true` if it is out of the way now, so that asking again helps.
    pub damaged: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl From<Reader> for Media {
    fn from(reader: Reader) -> Self {
        Self { reader, loudness: None, album_loudness: None, measure: false, damaged: None }
    }
}

pub type Open = Arc<dyn Fn(Notify) -> Later<Result<Media, String>> + Send + Sync>;
pub type SlowHook = Arc<dyn Fn(&str) + Send + Sync>;

/// A song that can be asked for.
#[derive(Clone)]
pub struct Request {
    /// Two requests with the same id lead to the same sound.
    pub id: Arc<str>,
    /// Shown in system mixers that have a place for the current song.
    pub title: Option<Arc<str>>,
    /// As far as it is known. The file has the last word.
    pub duration: Option<Duration>,
    /// Somebody talks: the speed can be changed, and it does not overlap with others.
    pub spoken: bool,
    /// Somebody counts how often it is asked for. It is not opened in a pause, and as the next song only when it is
    /// certain enough that its turn comes.
    pub costly: bool,
    pub open: Open,
}

/// How the next song takes over.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Handover {
    /// As the settings say.
    #[default]
    Usual,
    /// Without an overlap, whatever the settings say.
    Direct,
    /// As it was planned for these two songs. If that is not possible, as the settings say.
    Mixed(Arc<Transition>),
}

/// The start of an overlap.
struct Entry {
    plan: Transition,
    span: Span,
    /// The place in the new song.
    from: Duration,
    glide: Option<Glide>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Counts the songs that were started, also when one song starts twice.
    pub starts: u64,
    pub id: Option<Arc<str>>,
    pub playing: bool,
    /// Nothing can be heard because nothing is there yet.
    pub loading: bool,
    pub position: Duration,
    pub duration: Duration,
    pub volume: f32,
    /// Only spoken things have another one than 1.
    pub speed: f32,
    pub failures: u64,
    /// Why the last song failed.
    pub error: Option<Arc<str>>,
    pub ends: u64,
}

enum Mark {
    Start {
        ticket: u64,
        request: Request,
        total: Option<Duration>,
        at: Duration,
        speed: f64,
    },
    /// From here on it goes on at another speed.
    Pace {
        time: Duration,
        speed: f64,
    },
    End,
    Fail(Arc<str>),
}

/// What everybody can see. The output never touches it.
#[derive(Default)]
struct Board {
    /// Every song that is played or may be played next has its own number.
    tickets: u64,
    /// The number of the song that is heard.
    song: u64,
    /// The song that was heard when somebody looked last. Commands are about this one.
    seen: u64,
    request: Option<Request>,
    /// `id`, `loading`, `position` and `duration` are not kept here. `speed` is the one that is asked for.
    state: State,
    total: Option<Duration>,
    /// A frame of the ring, where in the song it is, and how fast it goes on.
    anchor: (u64, Duration, f64),
    /// Those before the last changes of speed, as long as what sounds may still be from before them. The oldest is first.
    past: Vec<(u64, Duration, f64)>,
    /// The place of a jump that the thread has not seen yet.
    target: Option<Duration>,
    jumps: u64,
    marks: VecDeque<(u64, Mark)>,
    /// The thread waits for data.
    starving: bool,
    /// The song is only opened when it shall play.
    unopened: bool,
    /// The song ended or failed and nothing followed.
    over: bool,
    /// How often the thread had something to do.
    turns: u64,
}

impl Board {
    fn ticket(&mut self) -> u64 {
        self.tickets += 1;
        self.tickets
    }

    /// Everything that the output took was heard.
    fn settle(&mut self, knobs: &Knobs) {
        let heard = knobs.heard();
        while let Some((at, mark)) = self.marks.front() {
            // A song that failed is passed over when somebody wants to hear it, not while it is paused.
            if *at > heard || (matches!(mark, Mark::Fail(_)) && !self.state.playing) {
                return;
            }
            let Some((at, mark)) = self.marks.pop_front() else { return };
            match mark {
                Mark::Start { ticket, request, total, at: from, speed } => {
                    self.state.starts += 1;
                    self.song = ticket;
                    self.request = Some(request);
                    self.total = total;
                    self.place((at, from, speed));
                    self.target = None;
                }
                Mark::Pace { time, speed } => {
                    self.past.push(std::mem::replace(&mut self.anchor, (at, time, speed)));
                    let sounds = knobs.sounding();
                    let over = self.past.iter().rposition(|(at, ..)| *at <= sounds).unwrap_or(0);
                    self.past.drain(..over);
                }
                Mark::End => self.finish(),
                Mark::Fail(reason) => {
                    self.state.failures += 1;
                    self.state.error = Some(reason);
                    self.finish();
                }
            }
        }
    }

    /// Another song or another place.
    fn place(&mut self, anchor: (u64, Duration, f64)) {
        self.anchor = anchor;
        self.past.clear();
    }

    fn finish(&mut self) {
        self.state.ends += 1;
        self.state.playing = false;
        self.over = true;
    }

    /// The place that is heard, and how fast it goes on there.
    fn heard(&self, knobs: &Knobs, rate: u32) -> (Duration, f64) {
        let sounds = knobs.sounding();
        let known = || self.past.iter().chain([&self.anchor]);
        let (at, from, speed) = *known().rfind(|(at, ..)| *at <= sounds).or(known().next()).unwrap_or(&self.anchor);
        let passed = Duration::from_secs_f64(sounds.saturating_sub(at) as f64 / f64::from(rate) * speed);
        (self.target.unwrap_or(from + passed), speed)
    }

    fn read(&self, knobs: &Knobs, rate: u32) -> State {
        let (position, _) = self.heard(knobs, rate);
        State {
            id: self.request.as_ref().map(|r| r.id.clone()),
            loading: !self.over && (self.target.is_some() || self.starving && knobs.waiting() == 0),
            position: self.total.map_or(position, |t| position.min(t)),
            speed: if self.request.as_ref().is_some_and(|r| r.spoken) {
                self.state.speed
            } else {
                self.anchor.2 as f32
            },
            duration: self.total.or(self.request.as_ref().and_then(|r| r.duration)).unwrap_or_default(),
            ..self.state.clone()
        }
    }
}

enum Message {
    Load {
        ticket: u64,
        request: Request,
        at: Duration,
        play: bool,
        jump: u64,
        keep_next: bool,
    },
    Follow {
        of: u64,
        next: Option<(u64, Request)>,
        how: Handover,
    },
    Play(bool),
    Seek {
        of: u64,
        at: Duration,
        jump: u64,
    },
    /// The file of the attempt with this number.
    Opened(u64, Result<Media, String>),
    /// What the measurement with this number found.
    Measured(u64, Option<Loudness>),
    Sound(Box<Sound>),
    AlbumNormalization(bool),
    LoadTimeout(Option<Duration>),
    SlowHook(Option<SlowHook>),
    Speed(f64),
    Tunes(Box<Tunes>),
    /// Something that was missing is there.
    Data,
    Sync(Sender<bool>),
    Stop,
}

/// Lives as long as something should be heard.
pub struct Player {
    board: Arc<Mutex<Board>>,
    knobs: Knobs,
    beat: Arc<Stage>,
    rate: u32,
    tx: Sender<Message>,
    wake: Notify,
    thread: Option<JoinHandle<()>>,
}

fn lock(board: &Mutex<Board>) -> MutexGuard<'_, Board> {
    board.lock().unwrap_or_else(|e| e.into_inner())
}

impl Player {
    /// `wake` is called from any thread when there is something new to see and must not wait.
    pub fn start(
        tokio: tokio::runtime::Handle,
        rate: u32,
        volume: f32,
        output: impl FnOnce(Feed) -> Box<dyn Output>,
        wake: Notify,
    ) -> std::io::Result<Self> {
        Self::try_start(tokio, rate, volume, |feed| Ok::<_, std::io::Error>(output(feed)), wake)
    }

    /// Like [`Self::start`], for outputs whose startup can fail (for example when no sound server runs).
    pub fn try_start<E>(
        tokio: tokio::runtime::Handle,
        rate: u32,
        volume: f32,
        output: impl FnOnce(Feed) -> Result<Box<dyn Output>, E>,
        wake: Notify,
    ) -> Result<Self, E>
    where
        E: From<std::io::Error>,
    {
        let (feeder, knobs, feed) = ring(RING, rate, volume);
        let output = output(feed)?;
        let (tx, rx) = mpsc::channel();
        let mut first = Board::default();
        (first.state.volume, first.state.speed, first.anchor.2) = (volume, 1.0, 1.0);
        let board = Arc::new(Mutex::new(first));
        let beat = Arc::<Stage>::default();
        let run = Run {
            board: board.clone(),
            knobs: knobs.clone(),
            beat: beat.clone(),
            rate,
            feeder,
            output,
            tokio,
            tx: tx.clone(),
            wake: wake.clone(),
            told: State::default(),
            label: None,
            attempts: 0,
            now: None,
            old: None,
            settled: true,
            next: None,
            how: Handover::Usual,
            meet: None,
            sound: Sound::default(),
            album_norm: false,
            load_timeout: Some(DEFAULT_LOAD_TIMEOUT),
            slow_hook: None,
            stall: None,
            notified_slow: None,
            eased: 0,
            speed: 1.0,
            tunes: Tunes::default(),
            redo: false,
            chain: Chain::new(rate, &Sound::default()),
            mixed: 0,
            lead: 0,
            from: 0,
            blend: Vec::new(),
            blended: 0,
            raw: Vec::new(),
            block: Vec::new(),
            ready: Vec::new(),
            sent: 0,
            filling: false,
            ended: false,
            asked: Vec::new(),
        };
        let thread = thread::Builder::new().name("decoder".into()).spawn(move || run.until_stopped(&rx))?;
        Ok(Self { board, knobs, beat, rate, tx, wake, thread: Some(thread) })
    }

    fn send(&self, message: Message) {
        let _ = self.tx.send(message);
        (self.wake)();
    }

    pub fn load(&self, request: Request, at: Duration, play: bool) {
        self.begin(request, at, play, false);
    }

    fn begin(&self, request: Request, at: Duration, play: bool, keep_next: bool) {
        let mut b = lock(&self.board);
        let ticket = b.ticket();
        b.jumps += 1;
        (b.song, b.seen) = (ticket, ticket);
        b.request = Some(request.clone());
        b.state.starts += 1;
        b.state.playing = play;
        (b.total, b.target, b.over) = (None, Some(at), false);
        b.marks.clear();
        let jump = b.jumps;
        drop(b);
        self.send(Message::Load { ticket, request, at, play, jump, keep_next });
    }

    /// What goes on without a gap when the current song ends.
    pub fn follow(&self, next: Option<Request>) {
        self.follow_with(next, Handover::Usual);
    }

    /// The same for two songs that go over into each other in their own way.
    pub fn follow_with(&self, next: Option<Request>, how: Handover) {
        let mut b = lock(&self.board);
        let of = b.seen;
        let next = next.map(|request| (b.ticket(), request));
        drop(b);
        self.send(Message::Follow { of, next, how });
    }

    pub fn play(&self) {
        let mut b = lock(&self.board);
        if b.over {
            // It starts again, or goes on where somebody jumped to since.
            let request = b.request.clone();
            drop(b);
            if let Some(request) = request {
                self.begin(request, Duration::ZERO, true, true);
            }
            return;
        }
        b.state.playing = true;
        b.starving |= b.unopened;
        drop(b);
        self.send(Message::Play(true));
    }

    pub fn pause(&self) {
        lock(&self.board).state.playing = false;
        self.send(Message::Play(false));
    }

    pub fn seek(&self, at: Duration) {
        let mut b = lock(&self.board);
        let Some(request) = b.request.clone() else { return };
        if b.over {
            drop(b);
            self.begin(request, at, false, true);
            return;
        }
        let at = b.total.map_or(at, |t| at.min(t));
        b.target = Some(at);
        b.jumps += 1;
        let (of, jump) = (b.seen, b.jumps);
        drop(b);
        self.send(Message::Seek { of, at, jump });
    }

    /// The factor for the samples.
    pub fn set_volume(&self, gain: f32) {
        lock(&self.board).state.volume = gain;
        self.knobs.set_volume(gain);
        (self.wake)();
    }

    pub fn set_sound(&self, sound: Sound) {
        self.send(Message::Sound(Box::new(sound)));
    }

    /// When enabled and normalization is on, tracks with album loudness metadata use the album level.
    pub fn set_album_normalization(&self, on: bool) {
        self.send(Message::AlbumNormalization(on));
    }

    /// Maximum time without progress while waiting for a playing track to load. `None` disables the timeout.
    pub fn set_load_timeout(&self, timeout: Option<Duration>) {
        self.send(Message::LoadTimeout(timeout));
    }

    /// Called when a playing track times out or runs dry while loading.
    pub fn set_slow_hook(&self, hook: Option<SlowHook>) {
        self.send(Message::SlowHook(hook));
    }

    /// For spoken things only. It is kept for the next one.
    pub fn set_speed(&self, speed: f32) {
        let speed = if speed.is_finite() { speed.clamp(*SPEEDS.start(), *SPEEDS.end()) } else { 1.0 };
        lock(&self.board).state.speed = speed;
        self.send(Message::Speed(f64::from(speed)));
    }

    /// Pitch and tempo adjustment for all music tracks (never applied to spoken items).
    pub fn set_tune(&self, tune: Tune) {
        self.set_tunes(Tunes { default: tune.clamped(), songs: Default::default() });
    }

    /// Global and per-track pitch/tempo adjustments (never applied to spoken items).
    pub fn set_tunes(&self, tunes: Tunes) {
        self.send(Message::Tunes(Box::new(tunes)));
    }

    /// Waits until all commands so far have taken effect. Only for tests and measurements.
    pub fn sync(&self) {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Message::Sync(tx)).is_ok() {
            let _ = rx.recv();
        }
    }

    /// Whether the next song, if one is known, is open. For tests that hear faster than anybody else: there it would come
    /// too late for its overlap.
    pub fn next_is_open(&self) -> impl Fn() -> bool + Send + 'static {
        let to = self.tx.clone();
        move || {
            let (tx, rx) = mpsc::channel();
            to.send(Message::Sync(tx)).is_ok() && rx.recv().unwrap_or_default()
        }
    }

    /// Tells the peak of what is heard, from 0 to 1. See [`Knobs::level`].
    pub fn meter(&self) -> impl Fn() -> f32 + Send + Sync + 'static {
        let knobs = self.knobs.clone();
        move || knobs.level()
    }

    /// Asks for the beat, with the tempo of the song if it is known, and tells what is heard now. The beat is looked for
    /// from the first question on, until [`Stage::leave`].
    pub fn beat(&self) -> impl Fn(Option<f64>) -> Option<Heard> + Send + 'static {
        let (board, knobs, stage, rate) = (self.board.clone(), self.knobs.clone(), self.beat.clone(), self.rate);
        move |hint| {
            stage.ask(hint);
            let mut b = lock(&board);
            b.settle(&knobs);
            let ((place, speed), song) = (b.heard(&knobs, rate), b.song);
            drop(b);
            stage.heard_at(song, place.as_secs_f64(), speed)
        }
    }

    /// Where it is told that nobody asks for the beat any more.
    pub fn stage(&self) -> Arc<Stage> {
        self.beat.clone()
    }

    /// How often the decoding thread woke up so far.
    pub fn turns(&self) -> u64 {
        lock(&self.board).turns
    }

    pub fn state(&self) -> State {
        let mut b = lock(&self.board);
        b.settle(&self.knobs);
        b.seen = b.song;
        b.read(&self.knobs, self.rate)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

enum Turn {
    Go,
    /// Data is missing.
    Starve,
    /// Nothing to do for now.
    Rest,
}

struct Run {
    board: Arc<Mutex<Board>>,
    knobs: Knobs,
    beat: Arc<Stage>,
    rate: u32,
    feeder: Feeder,
    output: Box<dyn Output>,
    tokio: tokio::runtime::Handle,
    tx: Sender<Message>,
    wake: Notify,
    told: State,
    /// The song title last handed to the output.
    label: Option<Arc<str>>,
    attempts: u64,
    /// The song that is decoded.
    now: Option<Voice>,
    /// The song before it, as long as something of it may still be heard.
    old: Option<Voice>,
    /// The start of `now` was heard.
    settled: bool,
    next: Option<Track>,
    how: Handover,
    /// The frame at which a next song that was late may come in.
    meet: Option<u64>,
    sound: Sound,
    album_norm: bool,
    load_timeout: Option<Duration>,
    slow_hook: Option<SlowHook>,
    /// `(ticket, stage, byte_progress, since)` while playing and waiting for data.
    stall: Option<(u64, u8, u64, Instant)>,
    /// Ticket already reported to `slow_hook`.
    notified_slow: Option<u64>,
    /// The song during which the next one was loaded early.
    eased: u64,
    speed: f64,
    tunes: Tunes,
    /// What is in the ring was made with settings that are out of date.
    redo: bool,
    chain: Chain,
    /// The frame of the ring at which the next mixed frame will be.
    mixed: u64,
    /// Frames that still have to be thrown away, and the first one after them.
    lead: usize,
    from: u64,
    /// The old sound from here on, and how much of it is blended already.
    blend: Vec<f32>,
    blended: usize,
    raw: Vec<f32>,
    block: Vec<f32>,
    /// Samples for the ring, and how many of them it has taken.
    ready: Vec<f32>,
    sent: usize,
    /// The ring is being filled up.
    filling: bool,
    /// The end of the current song is written down.
    ended: bool,
    /// Who waits in [`Player::sync`].
    asked: Vec<Sender<bool>>,
}

impl Run {
    fn until_stopped(mut self, rx: &Receiver<Message>) {
        loop {
            self.settle();
            if std::mem::take(&mut self.redo) {
                self.make_again();
            }
            self.pump();
            self.settle();
            for to in self.asked.drain(..) {
                let _ = to.send(self.next.as_ref().is_none_or(Track::ready));
            }
            let message = match self.sleep() {
                None => rx.recv().unwrap_or(Message::Stop),
                Some(time) => match rx.recv_timeout(time) {
                    Ok(message) => message,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => Message::Stop,
                },
            };
            if matches!(message, Message::Stop) {
                return;
            }
            self.handle(message);
            // Whoever drags the position along sends many at once. Only then is it time to decode.
            while let Ok(message) = rx.try_recv() {
                if matches!(message, Message::Stop) {
                    return;
                }
                self.handle(message);
            }
        }
    }

    fn frames(&self, seconds: f64) -> u64 {
        (seconds * f64::from(self.rate)) as u64
    }

    /// Lets the marks take effect that were passed, and tells the owner if anything is new.
    fn settle(&mut self) {
        let board = self.board.clone();
        let mut b = lock(&board);
        self.settle_on(&mut b);
        let label = (!b.over).then(|| b.request.as_ref().and_then(|r| r.title.clone())).flatten();
        let state = State { position: Duration::ZERO, ..b.read(&self.knobs, self.rate) };
        drop(b);
        if label != self.label {
            self.label = label;
            self.output.label(self.label.as_deref());
        }
        if state != self.told {
            self.told = state;
            (self.wake)();
        }
    }

    fn settle_on(&mut self, b: &mut Board) {
        b.settle(&self.knobs);
        if b.over {
            // The output can sleep as well.
            self.knobs.play(false);
        }
        self.settled |= self.now.as_ref().is_some_and(|n| n.track.ticket == b.song);
        // Back at its own tempo it needs nothing any more to keep its pitch.
        let near = self.knobs.heard() + self.frames(MARGIN);
        self.redo |= self.settled && self.now.as_ref().is_some_and(|n| n.glide.is_some_and(|g| near >= g.to));
        if self.settled && self.old.as_ref().is_some_and(|o| self.knobs.heard() >= o.until()) {
            self.old = None;
        }
        if let Some(now) = self.now.as_mut().filter(|_| self.settled) {
            now.strip.take_if(|s| s.rests(self.knobs.heard()));
        }
    }

    /// Decoding goes on when less than this waits to be heard.
    fn low(&self) -> usize {
        let new = |n: &Voice| n.track.ear.is_some() && self.feeder.end() < n.start + self.frames(NEW);
        if self.beat.is_asked() && self.now.as_ref().is_some_and(new) {
            LOW_NEW
        } else {
            LOW
        }
    }

    /// Until when nothing happens by itself.
    fn sleep(&self) -> Option<Duration> {
        let unsent = self.sent < self.ready.len();
        // The output has yet to pass what was skipped, or just did.
        if unsent && self.feeder.waiting() < LOW {
            return Some(Duration::from_millis(5));
        }
        let b = lock(&self.board);
        if !b.state.playing {
            return None;
        }
        let (waiting, heard) = (self.feeder.waiting() as u64, self.knobs.heard());
        let mark = b.marks.front().map(|(at, _)| at.saturating_sub(heard));
        let done = !unsent && self.now.as_ref().is_none_or(|n| n.track.done && n.ready.is_empty());
        let supply = match &self.old {
            _ if b.starving => (waiting > 0).then_some(waiting),
            Some(old) if self.filling && !unsent => Some(old.until().saturating_sub(heard)),
            _ if !done => Some(waiting.saturating_sub(self.low() as u64)),
            _ if self.ended || self.now.is_none() => None,
            Some(old) => Some(old.until().saturating_sub(heard)),
            None => Some(waiting.saturating_sub(self.frames(LATE))),
        };
        // The output takes a hundredth of a second at a time. Nobody has to look before it has.
        let supply = supply.map(|frames| frames + self.frames(0.01));
        let frame_wait = mark
            .into_iter()
            .chain(supply)
            .min()
            .map(|frames| Duration::from_secs_f64(frames as f64 / f64::from(self.rate)) + Duration::from_millis(1));
        let timeout_wait = if b.starving {
            self.patience()
                .zip(self.stall)
                .map(|(t, (_, _, _, since))| t.saturating_sub(since.elapsed()) + Duration::from_millis(1))
        } else {
            None
        };
        match (frame_wait, timeout_wait) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn handle(&mut self, message: Message) {
        let board = self.board.clone();
        let mut b = lock(&board);
        self.settle_on(&mut b);
        match message {
            Message::Load { ticket, request, at, play, jump, keep_next } => {
                // A later load is already on its way, and this one was never heard.
                if b.song != ticket {
                    return;
                }
                let next = if keep_next { None } else { self.next.take() };
                let voices = [self.now.take(), self.old.take()].into_iter().flatten().map(|v| v.track);
                let mut track = Track::new(ticket, request).heard_by(&self.beat);
                if let Some(old) = next.into_iter().chain(voices).find(|t| t.serves(&track.request)) {
                    (track.slot, track.loud, track.album_loud, track.total, track.damaged) =
                        (old.slot, old.loud, old.album_loud, old.total, old.damaged);
                }
                self.stall = None;
                b.total = track.total;
                self.jump(&mut b, track, at, jump, at.is_zero());
                self.knobs.play(play);
                self.output.wake();
            }
            Message::Follow { of, next, how } => self.follow(&mut b, of, next, how),
            Message::Play(on) => {
                if !on {
                    self.stall = None;
                }
                self.knobs.play(on && !b.over);
                self.output.wake();
            }
            Message::Seek { of, at, jump } => {
                self.stall = None;
                if self.leaving(of) {
                    self.undo_join();
                }
                match self.now.take_if(|n| n.track.ticket == of && b.song == of && !n.track.failed()) {
                    Some(now) => {
                        self.jump(&mut b, now.track, at, jump, false);
                        self.output.wake();
                    }
                    // It failed, or the song was over before the jump came.
                    None if b.jumps == jump => b.target = None,
                    None => {}
                }
            }
            Message::Opened(attempt, result) => {
                if let Some(track) = self.track(|t| matches!(&t.slot, Slot::Asked(a) if a.0 == attempt)) {
                    match result {
                        Ok(Media { reader, loudness, album_loudness, measure, damaged }) => {
                            track.loud = match reader.again() {
                                Ok(again) if measure && loudness.is_none() => Loud::Unknown(again),
                                _ => Loud::Known(loudness),
                            };
                            (track.album_loud, track.damaged) = (album_loudness, damaged);
                            track.slot = Slot::Opened(reader);
                        }
                        Err(reason) => track.slot = Slot::Failed(reason.into()),
                    }
                }
            }
            Message::Measured(attempt, loudness) => {
                if let Some(track) = self.track(|t| matches!(t.loud, Loud::Asked(a) if a == attempt)) {
                    track.loud = Loud::Known(loudness);
                    self.redo |= self.now.as_ref().is_some_and(|n| n.gain.is_some_and(|g| g != self.gain(&n.track)));
                }
            }
            Message::Sound(sound) => {
                self.redo |= self.sound != *sound;
                self.sound = *sound;
            }
            Message::AlbumNormalization(on) => {
                self.redo |= self.album_norm != on && self.sound.normalize.is_some();
                self.album_norm = on;
            }
            Message::LoadTimeout(timeout) => self.load_timeout = timeout,
            Message::SlowHook(hook) => self.slow_hook = hook,
            Message::Speed(speed) => {
                self.redo |= self.speed != speed && self.now.as_ref().is_some_and(|n| n.track.request.spoken);
                self.speed = speed;
            }
            Message::Tunes(tunes) => {
                let affected = [&self.now, &self.old]
                    .into_iter()
                    .flatten()
                    .any(|v| !v.track.request.spoken && v.tune != tunes.of(&v.track.request.id));
                self.redo |= affected;
                self.tunes = *tunes;
            }
            Message::Sync(to) => self.asked.push(to),
            Message::Data | Message::Stop => {}
        }
    }

    fn track(&mut self, is: impl Fn(&Track) -> bool) -> Option<&mut Track> {
        let voices = [&mut self.now, &mut self.old].into_iter().flatten().map(|v| &mut v.track);
        voices.chain(&mut self.next).find(|t| is(t))
    }

    /// Whether this song is still heard although the next one is being decoded.
    fn leaving(&self, ticket: u64) -> bool {
        !self.settled && self.old.as_ref().is_some_and(|o| o.track.ticket == ticket)
    }

    fn tune_of(&self, request: &Request) -> Tune {
        if request.spoken {
            Tune::NEUTRAL
        } else {
            self.tunes.of(&request.id)
        }
    }

    fn speed_of(&self, request: &Request) -> f64 {
        if request.spoken {
            self.speed
        } else {
            self.tune_of(request).tempo_ratio()
        }
    }

    fn gain(&self, track: &Track) -> f32 {
        let song = match &track.loud {
            Loud::Known(song) => *song,
            _ => None,
        };
        let chosen = if self.album_norm { track.album_loud.or(song) } else { song };
        match (self.sound.normalize, chosen) {
            (Some(level), Some(loud)) => factor(level.gain(loud)),
            _ => 1.0,
        }
    }

    fn notify_slow(&mut self, id: &str, ticket: u64) {
        if self.notified_slow != Some(ticket) {
            self.notified_slow = Some(ticket);
            if let Some(hook) = &self.slow_hook {
                hook(id);
            }
        }
    }

    /// Everything in the ring is left out, and what is decoded next belongs to another place.
    fn jump(&mut self, b: &mut Board, mut track: Track, at: Duration, jump: u64, sharp: bool) {
        self.feeder.skip(sharp);
        track.go_to(at);
        let (start, speed, tune) = (self.feeder.end(), self.speed_of(&track.request), self.tune_of(&track.request));
        self.now = Some(Voice::new(track, start, at, speed, tune));
        (self.old, self.settled) = (None, true);
        self.fresh(start);
        b.marks.clear();
        b.place((start, at, speed));
        b.starving = true;
        if b.jumps == jump {
            b.target = None;
        }
    }

    /// Nothing that was made and not written counts any more.
    fn fresh(&mut self, at: u64) {
        (self.mixed, self.from) = (at, at);
        self.chain = Chain::new(self.rate, &self.sound);
        (self.lead, self.blended, self.sent) = (0, 0, 0);
        self.blend.clear();
        self.ready.clear();
        self.ended = false;
    }

    fn follow(&mut self, b: &mut Board, of: u64, next: Option<(u64, Request)>, how: Handover) {
        if self.leaving(of) {
            let coming = self.now.as_ref().map(|n| &n.track.request.id);
            let same = next.as_ref().map(|n| &n.1.id) == coming;
            if same && self.how == how {
                return;
            }
            // Another song was already on its way to the output, or the same one in another way.
            let start = self.now.as_ref().map_or(0, Voice::begun);
            let blend = self.frames(BLEND);
            if !self.rewind(b, start.saturating_sub(blend)) && !self.rewind(b, start.saturating_sub(1)) {
                if same {
                    return;
                }
                // Too late to do it well. What is heard already is cut off.
                self.undo_join();
                self.feeder.skip(true);
                b.marks.clear();
                self.fresh(self.feeder.end());
                if let Some(now) = &mut self.now {
                    let end = now.track.total.unwrap_or(now.track.decoded);
                    let how = (now.speed, now.tune);
                    now.place(self.mixed, (self.mixed, end.as_secs_f64()), how, None, f64::from(self.rate));
                    (now.track.done, now.flushed) = (true, true);
                    b.place((self.mixed, end, now.speed));
                }
            }
        } else if self.now.as_ref().is_none_or(|n| n.track.ticket != of) {
            // Meant for a song that is over. For the new one there will be word soon.
            return;
        }
        self.how = how;
        let old = self.next.take();
        self.next = next.map(|(ticket, request)| match old {
            // One that failed stays so. It gets another try when its turn comes.
            Some(old) if old.request.id == request.id => Track { ticket, request, ..old }.heard_by(&self.beat),
            _ => Track::new(ticket, request).heard_by(&self.beat),
        });
        let failed = self.now.as_ref().is_some_and(|n| n.track.failed());
        if self.ended && !b.over && !failed {
            b.marks.retain(|(_, mark)| !matches!(mark, Mark::End));
            self.ended = false;
        }
    }

    /// Back to the song that is still heard. The one that had begun comes next, from its start.
    fn undo_join(&mut self) {
        let Some(mut old) = self.old.take() else { return };
        old.stay();
        if let Some(mut begun) = self.now.replace(old) {
            begun.track.go_to(Duration::ZERO);
            self.next = Some(begun.track);
        }
        self.settled = true;
    }

    /// Settings were changed.
    fn make_again(&mut self) {
        let board = self.board.clone();
        let mut b = lock(&board);
        self.settle_on(&mut b);
        if b.over || self.rewind(&mut b, self.knobs.heard() + self.frames(MARGIN)) {
            return;
        }
        // Hardly anything is in the ring. What comes next gets the new settings.
        self.drain();
        self.chain = Chain::new(self.rate, &self.sound);
        let Some(mut now) = self.now.take() else { return };
        now.gain = now.gain.map(|_| self.gain(&now.track));
        let (speed, tune) = (self.speed_of(&now.track.request), self.tune_of(&now.track.request));
        let overlap = self.old.as_ref().and_then(|o| Some((o.speed, o.strip.as_ref()?.span.end())));
        let glide = now.glide.and_then(|g| g.again(self.mixed, overlap, speed, self.rate));
        if (now.speed != speed || now.tune != tune || now.glide != glide) && !now.track.failed() {
            let rate = f64::from(self.rate);
            let (before, time) = (now.speed_at(self.mixed, rate), now.time(self.mixed, rate));
            now.place(self.mixed, (self.mixed, time), (speed, tune), glide, rate);
            let speed = now.speed_at(self.mixed, rate);
            if before != speed {
                b.marks.push_back((self.mixed, Mark::Pace { time: now.from, speed }));
            }
        }
        self.now = Some(now);
    }

    /// Makes everything from this frame of the ring on once more. `false` if that is not possible.
    fn rewind(&mut self, b: &mut Board, at: u64) -> bool {
        let rate = f64::from(self.rate);
        let undo = !self.settled && self.now.as_ref().is_some_and(|n| n.begun() > at);
        let (first, second) = if undo { (&self.old, &None) } else { (&self.now, &self.old) };
        let second = second.as_ref().filter(|o| at < o.until());
        let able = |v: &Voice| v.track.ready() && v.gain.is_some() && v.begun() <= at;
        if !first.as_ref().is_some_and(able) || !second.is_none_or(able) || at >= self.feeder.end() {
            return false;
        }
        let blend = self.feeder.look(at, self.frames(BLEND) as usize);
        if !self.feeder.take_back(at, self.frames(MARGIN / 2.0)) {
            return false;
        }
        if undo {
            self.undo_join();
        }
        b.marks.retain(|(frame, _)| *frame <= at);
        // The rest of the overlap takes as long as the old song needs for it now.
        let overlap = self.old.as_ref().and_then(|o| {
            let (span, speed) = (o.strip.as_ref()?.span, self.speed_of(&o.track.request));
            // Once it only rings on, nothing changes about that.
            let left = span.place(at) < 1.0;
            let rest = Span { at, place: span.place(at), step: span.step * speed / o.speed };
            Some((speed, if left { rest } else { span }))
        });
        // All voices start a little earlier, but not before their songs do.
        let mut places = Vec::new();
        let mut tuned = false;
        for voice in [&self.now, &self.old].into_iter().flatten().filter(|v| at < v.until()) {
            let (time, speed, tune) =
                (voice.time(at, rate), self.speed_of(&voice.track.request), self.tune_of(&voice.track.request));
            let end = overlap.map(|(speed, span)| (speed, span.end()));
            let glide = voice.glide.and_then(|g| g.again(at, end, speed, self.rate));
            tuned |= !tune.is_neutral() || glide.is_some();
            places.push((voice.track.ticket, time, (speed, tune), self.gain(&voice.track), glide));
        }
        let mut lead = self.frames(if tuned { LEAD_TUNE } else { LEAD }).min(at);
        for &(_, time, (speed, _), _, glide) in &places {
            lead = lead.min((time / (speed * glide.map_or(1.0, |g| g.bend.max(1.0))) * rate) as u64);
        }
        let before = self.now.as_ref().map(|n| n.speed_at(at, rate));
        for voice in [&mut self.now, &mut self.old].into_iter().flatten() {
            if let Some((_, time, how, gain, glide)) = places.iter().find(|p| p.0 == voice.track.ticket) {
                voice.place(at - lead, (at, *time), *how, *glide, rate);
                voice.gain = Some(*gain);
                voice.strip = voice.strip.take().map(|s| {
                    let span = overlap.map_or(s.span, |o| o.1);
                    s.again(at - lead, span)
                });
                voice.out = voice.out.map(|out| voice.strip.as_ref().map_or(out, Strip::until));
            }
        }
        if let (Some(now), Some((_, time, ..))) = (&self.now, places.first()) {
            let speed = now.speed_at(at, rate);
            if before != Some(speed) {
                b.marks.push_back((at, Mark::Pace { time: Duration::from_secs_f64(*time), speed }));
            }
        }
        self.fresh(at - lead);
        (self.lead, self.from, self.blend) = (lead as usize, at, blend);
        true
    }

    /// Decodes until the ring is full or something is missing.
    fn pump(&mut self) {
        // What was missing may have come in the meantime. A second time nobody tries at once: a reader that is dry has
        // asked for a word when there is more.
        if self.pump_once(true) {
            self.pump_once(false);
        }
    }

    /// How long the song may give nothing.
    fn patience(&self) -> Option<Duration> {
        let heard = self.now.as_ref().is_some_and(|now| self.feeder.end() > now.start);
        self.load_timeout.map(|limit| if heard { limit * PATIENCE_WITHIN } else { limit })
    }

    /// `true` if it is worth another try at once, which only the `first` may ask for.
    fn pump_once(&mut self, first: bool) -> bool {
        if self.feeder.waiting() < self.low() {
            self.filling = true;
        }
        self.prepare_next();
        if let Handover::Mixed(plan) = self.how.clone() {
            // The bytes for the start of the overlap may have come.
            self.planned(&plan);
        }
        let mut starving = false;
        loop {
            if self.sent < self.ready.len() {
                self.sent += self.feeder.write(&self.ready[self.sent..]) * 2;
                if self.sent < self.ready.len() {
                    self.filling = false;
                    break;
                }
                self.ready.clear();
                self.sent = 0;
            }
            if !self.filling {
                break;
            }
            match self.turn() {
                Turn::Go => {}
                Turn::Rest => break,
                Turn::Starve => {
                    starving = true;
                    break;
                }
            }
        }
        let mut b = lock(&self.board);
        let playing = b.state.playing && !b.over;
        let blocked = b.target.is_some() || self.feeder.waiting() == 0;
        b.starving = starving;
        b.unopened = !starving && self.now.as_ref().is_some_and(|n| matches!(n.track.slot, Slot::Idle));
        b.turns += 1;
        drop(b);
        if starving && playing && blocked {
            if let Some(now) = &self.now {
                let ticket = now.track.ticket;
                if let Some((stage, progress)) = now.track.progress() {
                    let begun = self.feeder.end() > now.start;
                    if stage == 2 && begun && self.feeder.waiting() == 0 && now.track.refill == 0 {
                        let id = now.track.request.id.clone();
                        self.notify_slow(&id, ticket);
                        let enough = self.now.as_mut().is_some_and(|n| n.track.run_dry(first));
                        if enough {
                            return true;
                        }
                    }
                    let timed_out = match self.stall {
                        Some((t, s, p, since)) if (t, s, p) == (ticket, stage, progress) => {
                            self.patience().is_some_and(|limit| since.elapsed() >= limit)
                        }
                        _ => {
                            self.stall = Some((ticket, stage, progress, Instant::now()));
                            false
                        }
                    };
                    if timed_out {
                        let id = self.now.as_ref().map(|n| n.track.request.id.clone());
                        if let Some(now) = &mut self.now {
                            now.track.slot = Slot::Failed("track load timed out".into());
                        }
                        self.stall = None;
                        if let Some(id) = id {
                            self.notify_slow(&id, ticket);
                        }
                        // It has failed, and that is passed on now.
                        return first || self.pump_once(false);
                    }
                } else {
                    self.stall = None;
                }
            } else {
                self.stall = None;
            }
        } else {
            self.stall = None;
        }
        false
    }

    /// Starts to open a file, or to measure one if the settings need that. `true` if one has to wait for it.
    fn ask(&mut self, which: fn(&mut Self) -> Option<&mut Track>) -> bool {
        let normal = self.sound.normalize.is_some();
        let number = self.attempts + 1;
        let (tx, tokio) = (self.tx.clone(), self.tokio.clone());
        let Some(track) = which(self) else { return false };
        if matches!(track.slot, Slot::Idle) {
            let (open, data) = (track.request.open.clone(), tx.clone());
            let notify: Notify = Arc::new(move || {
                let _ = data.send(Message::Data);
            });
            let task = tokio.spawn(async move {
                let result = open(notify).await;
                let _ = tx.send(Message::Opened(number, result));
            });
            track.slot = Slot::Asked(Attempt(number, task));
        } else if normal && track.ready() && matches!(track.loud, Loud::Unknown(_)) {
            if let Loud::Unknown(file) = std::mem::replace(&mut track.loud, Loud::Asked(number)) {
                tokio.spawn_blocking(move || {
                    let _ = tx.send(Message::Measured(number, crate::loudness::measure(&file)));
                });
            }
        } else {
            return normal && matches!(track.loud, Loud::Asked(_));
        }
        self.attempts = number;
        true
    }

    fn prepare_next(&mut self) {
        let (ease, blend) = (self.frames(AT_EASE), self.sound.crossfade);
        let Some(next) = &mut self.next else { return };
        next.try_open();
        next.look_at_total();
        // One that cannot be done says nothing about when the next song is needed.
        let plan = match &self.how {
            Handover::Mixed(plan) => {
                let [old, new] = [self.now.as_ref().map(|n| &n.track), Some(&*next)];
                let long = |t: Option<&Track>| t.and_then(|t| t.total.or(t.request.duration)).unwrap_or(ENDLESS);
                let spoken = [old, new].into_iter().flatten().any(|t| t.request.spoken);
                (!spoken && plan.room(long(old), long(new)).is_some()).then_some(plan.leave)
            }
            _ => None,
        };
        let early = match next.request.costly {
            false if plan.is_some() => EARLY,
            true if plan.is_some() => EARLY_COSTLY + EARLY_BLEND,
            false => EARLY + blend,
            true if blend.is_zero() => EARLY_COSTLY,
            true => EARLY_COSTLY + EARLY_BLEND + blend,
        };
        let near = self.now.as_ref().is_none_or(|now| {
            let total = plan.or(now.track.total).or(now.track.request.duration);
            now.track.done || total.is_some_and(|t| t.saturating_sub(now.track.decoded) <= early)
        });
        let mut wanted = near || !matches!(next.slot, Slot::Idle);
        if next.request.costly && matches!(next.slot, Slot::Idle) {
            // After a song that failed, the owner says what comes.
            if !lock(&self.board).state.playing || self.now.as_ref().is_some_and(|n| n.track.failed()) {
                return;
            }
            if let Some(now) = &self.now {
                let first = self.eased != now.track.ticket;
                let heard = self.settled && now.track.whole() && self.knobs.heard() >= now.start + ease;
                let short = next.request.duration.is_none_or(|d| d <= LONG);
                // A song that has to join this one without a gap may be fetched late, instead of the one before it.
                let joins = self.sound.gapless || !blend.is_zero() || plan.is_some();
                wanted = near && joins || first && short && (near || heard);
                if wanted {
                    self.eased = now.track.ticket;
                }
            }
        }
        if wanted {
            self.ask(|run| run.next.as_mut());
        }
    }

    fn turn(&mut self) -> Turn {
        let Some(now) = &mut self.now else { return Turn::Rest };
        match &now.track.slot {
            Slot::Idle => {
                if now.track.request.costly && !lock(&self.board).state.playing {
                    return Turn::Rest;
                }
                self.ask(|run| run.now.as_mut().map(|n| &mut n.track));
                return Turn::Starve;
            }
            Slot::Asked(_) => return Turn::Starve,
            Slot::Opened(_) => {
                if !now.track.try_open() {
                    return Turn::Starve;
                }
                self.tell_total();
                return Turn::Go;
            }
            Slot::Failed(_) => now.track.done = true,
            Slot::Ready(_) => {}
        }
        if now.track.look_at_total() {
            self.tell_total();
        }
        let waits = self.ask(|run| run.now.as_mut().map(|n| &mut n.track));
        let gain = self.now.as_ref().map(|n| self.gain(&n.track));
        let Some(now) = &mut self.now else { return Turn::Rest };
        if now.gain.is_none() {
            if waits {
                return Turn::Starve;
            }
            now.gain = gain;
        }
        match self.overlap() {
            Some((_, Some(entry))) => {
                self.join(self.mixed, Some(entry));
                Turn::Go
            }
            Some((0, None)) => Turn::Rest,
            until => self.mix(until.map_or(BLOCK, |(u, _)| (u as usize).min(BLOCK))),
        }
    }

    /// Frames until the next song begins while this one is still playing, and how it does when that is now.
    fn overlap(&mut self) -> Option<(u64, Option<Entry>)> {
        match self.how.clone() {
            Handover::Usual => {}
            Handover::Direct => return None,
            Handover::Mixed(plan) => {
                if let Some(planned) = self.planned(&plan) {
                    return planned;
                }
            }
        }
        let (rate, wish) = (f64::from(self.rate), self.frames(self.sound.crossfade.as_secs_f64()));
        let (now, next) = (self.now.as_ref()?, self.next.as_ref()?);
        let spoken = now.track.request.spoken || next.request.spoken;
        if wish == 0 || spoken || !self.may_overlap() {
            return None;
        }
        let half = |t: Duration, spd: f64| (t.as_secs_f64() / spd * rate / 2.0) as u64;
        let next_speed = self.speed_of(&next.request);
        let length = wish.min(half(now.track.total?, now.speed)).min(half(next.total?, next_speed));
        let left = now.end(rate)?.saturating_sub(self.mixed);
        if left == 0 || length == 0 {
            return None;
        }
        let entry = (left <= length).then(|| Entry {
            plan: Transition::new(Duration::ZERO, Duration::ZERO, Duration::ZERO),
            span: Span { at: self.mixed, place: 0.0, step: 1.0 / left as f64 },
            from: Duration::ZERO,
            glide: None,
        });
        Some((left.saturating_sub(length), entry))
    }

    /// Everything is there for two songs at once.
    fn may_overlap(&self) -> bool {
        let (Some(now), Some(next)) = (&self.now, &self.next) else { return false };
        let loud = self.sound.normalize.is_none() || matches!(next.loud, Loud::Known(_));
        self.old.is_none() && next.ready() && !now.track.failed() && loud
    }

    /// The same as [`Self::overlap`] for a transition that was planned. `None` if it is over or cannot be done.
    #[allow(clippy::option_option)]
    fn planned(&mut self, plan: &Transition) -> Option<Option<(u64, Option<Entry>)>> {
        let (rate, mixed, may) = (f64::from(self.rate), self.mixed, self.may_overlap());
        let own = self.next.as_ref().map(|n| self.speed_of(&n.request))?;
        let (now, next) = (self.now.as_ref()?, self.next.as_mut()?);
        if now.track.request.spoken || next.request.spoken {
            return None;
        }
        // A file that still arrives does not tell its length.
        let [old, new] = [&now.track, &*next].map(|t| t.total.or(t.request.duration));
        let length = plan.room(old?, new?)?;
        let end = now.frame((plan.leave + length).as_secs_f64(), rate);
        // After a jump into the overlap its start is not in the ring. Else a tempo that still glides counts too.
        let whole = if plan.leave < now.from {
            length.as_secs_f64() / now.speed * rate
        } else {
            end.saturating_sub(now.frame(plan.leave.as_secs_f64(), rate)).max(1) as f64
        };
        let first = end.saturating_sub(whole.round() as u64);
        let passed = (mixed as f64 - (end as f64 - whole)) / rate;
        if (end.saturating_sub(mixed) as f64) < (TOO_LATE * rate).min(whole / 2.0) {
            return None;
        }
        if let Some(old) = &self.old {
            // It is let go when its end is heard. Nothing is made ahead of that, or this overlap would come in late.
            let from = first.max(old.until() + (PAST_OLD * rate) as u64);
            return Some(Some((from.saturating_sub(mixed), None)));
        }
        if !may {
            return Some(None);
        }
        let plan = plan.made_for(length);
        let glide = plan.pace.and_then(|beat| Glide::new(beat, now.speed, own, end, self.rate));
        // One that comes late comes in where it would be by now.
        let at = if mixed <= first { first } else { self.meet.filter(|m| *m >= mixed).unwrap_or(mixed) };
        let passed = if mixed <= first { 0.0 } else { passed + (at - mixed) as f64 / rate };
        let from = plan.enter + Duration::from_secs_f64(passed.max(0.0) * own * glide.map_or(1.0, |g| g.bend));
        let there = next.prime(from);
        if at > mixed {
            return Some(Some((at - mixed, None)));
        }
        if !there {
            self.meet = Some(mixed + (AGAIN * rate) as u64);
            return Some(None);
        }
        let step = 1.0 / whole;
        let span = Span { at, place: (passed.max(0.0) * rate * step).min(1.0), step };
        Some(Some((0, Some(Entry { plan, span, from, glide }))))
    }

    /// Makes up to so many frames.
    fn mix(&mut self, frames: usize) -> Turn {
        let Some(now) = &mut self.now else { return Turn::Rest };
        match now.supply(frames, self.rate, &mut self.raw) {
            Supply::Enough => {}
            Supply::Dry => return Turn::Starve,
            Supply::End => return self.at_end(),
        }
        let mut n = frames.min(now.ready.len() / 2);
        let gain = now.gain.unwrap_or(1.0);
        let before = self.old.as_ref().and_then(|o| o.gain).unwrap_or(gain);
        let mut both = false;
        if let Some((old, end)) = self.old.as_mut().and_then(|o| o.strip.as_ref().map(|s| s.span.end()).map(|e| (o, e)))
        {
            let [left, sounds] = [old.until(), end].map(|to| to.saturating_sub(self.mixed) as usize);
            if left > 0 {
                n = n.min(if sounds > 0 { sounds } else { left });
                if sounds == 0 {
                    // Only what still rings is heard of it.
                    old.ready.clear();
                    old.ready.resize(n * 2, 0.0);
                }
                while old.ready.len() < n * 2 {
                    match old.supply(n, self.rate, &mut self.raw) {
                        Supply::Dry => return Turn::Starve,
                        Supply::Enough if old.ready.len() >= n * 2 => break,
                        _ if !old.flushed => old.flush(),
                        _ => old.ready.resize(n * 2, 0.0),
                    }
                }
                both = true;
            }
        }
        let limit = gain > 1.0 || (both || !self.settled) && before > 1.0;
        let tuned = now.tuned;
        self.block.clear();
        self.block.extend_from_slice(&now.ready[..n * 2]);
        now.ready.drain(..n * 2);
        let strip = now.strip.as_mut().filter(|s| !s.rests(self.mixed));
        let shaped = strip.is_some();
        if let Some(strip) = strip {
            strip.run(self.mixed, &mut self.block);
        }
        // The last frames of the song before may have come out of the same resampler.
        let others = if self.settled { 0 } else { now.begun().saturating_sub(self.mixed).min(n as u64) as usize };
        let (first, rest) = self.block.split_at_mut(others * 2);
        first.iter_mut().for_each(|s| *s *= before);
        rest.iter_mut().for_each(|s| *s *= gain);
        if let Some(old) = self.old.as_mut().filter(|_| both) {
            let sound = &mut old.ready[..n * 2];
            if let Some(strip) = &mut old.strip {
                strip.run(self.mixed, sound);
            }
            self.block.iter_mut().zip(sound.iter()).for_each(|(to, f)| *to += f * before);
            old.ready.drain(..n * 2);
        }
        let until = self.mixed + n as u64;
        self.tell_paces(until);
        self.mixed = until;
        let had = self.ready.len();
        // Another key or tempo moves the peaks, and those of a loud song get past full scale.
        self.chain.run(&self.block, limit, both || shaped || tuned, &mut self.ready);
        self.take_over(had);
        Turn::Go
    }

    /// Writes down the changes of the speed that lie in what is mixed now.
    fn tell_paces(&self, until: u64) {
        let (Some(now), rate) = (&self.now, f64::from(self.rate)) else { return };
        if now.glide.is_none() {
            return;
        }
        let mut frame = self.mixed.max(self.from);
        while let Some((at, speed)) = now.turn(frame, rate).filter(|(at, _)| *at <= until) {
            self.mark(at, Mark::Pace { time: Duration::from_secs_f64(now.time(at, rate)), speed });
            frame = at;
        }
    }

    /// Leaves out the lead of what was added to `ready`, and lets the new sound take over from the old one.
    fn take_over(&mut self, had: usize) {
        let gone = self.lead.min((self.ready.len() - had) / 2);
        self.ready.drain(had..had + gone * 2);
        self.lead -= gone;
        if self.lead > 0 || self.blend.is_empty() {
            return;
        }
        let old = self.blend[self.blended..].as_chunks::<2>().0.iter();
        let (length, mut done) = ((self.blend.len() / 2) as f32, self.blended / 2);
        for (new, old) in self.ready[had..].as_chunks_mut::<2>().0.iter_mut().zip(old) {
            let up = done as f32 / length;
            for (new, old) in new.iter_mut().zip(old) {
                *new = old + (*new - old) * up;
            }
            done += 1;
        }
        self.blended = done * 2;
        if self.blended == self.blend.len() {
            (self.blend, self.blended) = (Vec::new(), 0);
        }
    }

    fn tell_total(&self) {
        let Some(now) = &self.now else { return };
        let mut b = lock(&self.board);
        if b.song == now.track.ticket {
            b.total = now.track.total;
        }
        for (_, mark) in &mut b.marks {
            if let Mark::Start { ticket, total, .. } = mark {
                if *ticket == now.track.ticket {
                    *total = now.track.total;
                }
            }
        }
    }

    fn mark(&self, at: u64, mark: Mark) {
        let mut b = lock(&self.board);
        // Another song may have been loaded in the meantime.
        if [&self.old, &self.now].into_iter().flatten().any(|v| v.track.ticket == b.song) {
            b.marks.push_back((at, mark));
        }
    }

    /// Gets out what the limiter keeps.
    fn drain(&mut self) {
        let had = self.ready.len();
        self.chain.drain(&mut self.ready);
        self.take_over(had);
    }

    /// Everything of the current song is mixed.
    fn at_end(&mut self) -> Turn {
        // The song before has to be over first, so that only one change is ever on its way.
        if let Some(old) = &mut self.old {
            // This one was much shorter than it claimed to be.
            if old.until() > self.mixed {
                (old.strip, old.out) = (None, Some(self.mixed));
            }
            // The output has to reach the end of the song before, whatever the limiter keeps.
            self.drain();
            return if self.ready.is_empty() { Turn::Rest } else { Turn::Go };
        }
        if self.ended {
            return Turn::Rest;
        }
        self.prepare_next();
        let time = self.feeder.waiting() as u64 > self.frames(LATE);
        let Some(now) = &mut self.now else { return Turn::Rest };
        let from = now.resampler.as_ref().filter(|_| now.stretch.is_none() && now.shifter.is_none()).map(|r| r.from());
        let normal = self.sound.normalize.is_some();
        let next = self.next.as_ref();
        let ready = next.is_some_and(|n| n.failed() || n.ready() && !(normal && matches!(n.loud, Loud::Asked(_))));
        let usual = next.is_some_and(|n| {
            if n.request.spoken {
                self.speed == 1.0
            } else {
                self.tunes.of(&n.request.id).is_neutral()
            }
        });
        let same = ready && usual && self.sound.gapless && from.is_some() && next.and_then(Track::rate) == from;
        let failed = match &now.track.slot {
            Slot::Failed(reason) => Some(reason.clone()),
            _ => None,
        };
        if !now.flushed && (!same || failed.is_some()) {
            if failed.is_none() && !ready && time {
                return Turn::Rest;
            }
            now.flush();
            return Turn::Go;
        }
        if let Some(mark) = failed.map(Mark::Fail).or(self.next.is_none().then_some(Mark::End)) {
            self.drain();
            self.mark(self.mixed, mark);
            self.ended = true;
            return Turn::Go;
        }
        if !self.sound.gapless {
            let (gap, had) = (self.frames(GAP), self.ready.len());
            self.chain.run(&vec![0.0; gap as usize * 2], false, false, &mut self.ready);
            self.mixed += gap;
            self.take_over(had);
        }
        // What the resampler still holds of this song comes first.
        let late = self.now.as_ref().and_then(|n| n.resampler.as_ref()).map_or(0, |r| r.delay() as u64);
        self.join(self.mixed + late, None);
        if !ready || self.now.as_ref().is_some_and(|n| matches!(n.track.slot, Slot::Idle)) {
            self.drain();
            // Whoever looks right after the last frame shall see that it is loading.
            lock(&self.board).starving = true;
        }
        Turn::Go
    }

    /// The next song starts at this frame of the ring.
    fn join(&mut self, start: u64, entry: Option<Entry>) {
        let Some(mut next) = self.next.take() else { return };
        next.try_again();
        self.meet = None;
        let (speed, tune, rate) = (self.speed_of(&next.request), self.tune_of(&next.request), f64::from(self.rate));
        let (ticket, request, total) = (next.ticket, next.request.clone(), next.total);
        let at = entry.as_ref().map_or(Duration::ZERO, |e| e.from);
        let mut voice = Voice::new(next.starting(at), start, at, speed, tune);
        voice.born = Some(start);
        if let (Some(old), Some(Entry { plan, span, glide, .. })) = (&mut self.now, &entry) {
            let [leaving, coming] = [true, false].map(|old_one| Strip::new(plan, old_one, *span, self.rate, old.speed));
            (old.out, old.strip, voice.strip) = (Some(leaving.until()), Some(leaving), Some(coming));
            voice.set_glide(*glide, rate);
            if let Some(phrase) = plan.phrase {
                old.repeat(phrase, plan.leave, plan.length);
            }
        } else if let Some(old) = &mut self.now {
            voice.resampler = old.resampler.take();
            // It is silent from here on.
            (old.out, old.strip) = (Some(start), None);
        }
        let speed = voice.speed_at(start, rate);
        self.old = self.now.replace(voice);
        self.settled = false;
        self.mark(start, Mark::Start { ticket, request, total, at, speed });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Manual, Reader};

    /// The output never waits for whoever looks at the player or changes it, also not while two songs are heard.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_output_goes_on_while_the_board_is_held() {
        let song = |id: &str| {
            let size = 44_100u32 * 4 * 6;
            let head = |n: u32| n.to_le_bytes().to_vec();
            let wave = [b"RIFF".to_vec(), head(36 + size), b"WAVEfmt ".to_vec(), head(16), vec![1, 0, 2, 0]].concat();
            let rest = [head(44_100), head(44_100 * 4), vec![4, 0, 16, 0], b"data".to_vec(), head(size)].concat();
            let file: Arc<[u8]> = [wave, rest, vec![9; size as usize]].concat().into();
            let open: Open = Arc::new(move |_| {
                let reader = Reader::memory(file.clone());
                Box::pin(async move { Ok(reader.into()) })
            });
            Request { id: id.into(), title: None, duration: None, spoken: false, costly: false, open }
        };
        let mut out = None;
        let output = |feed| {
            let (manual, output) = Manual::start(feed);
            out = Some(manual);
            output
        };
        let player = Player::start(tokio::runtime::Handle::current(), 44_100, 1.0, output, Arc::new(|| {})).unwrap();
        let (out, second) = (out.unwrap(), Duration::from_secs(1));
        player.load(song("a"), Duration::ZERO, true);
        player.follow_with(Some(song("b")), Handover::Mixed(Arc::new(Transition::new(second, second, 2 * second))));
        while out.waiting() < 60_000 {
            thread::sleep(Duration::from_millis(1));
        }
        let held = lock(&player.board);
        let (tx, rx) = mpsc::channel();
        // Beyond the start of the overlap.
        thread::spawn(move || {
            let mut block = [0.0; 882];
            tx.send((0..120).all(|_| out.take(&mut block) == crate::ring::Fed::Sound))
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(true));
        drop(held);
    }
}
