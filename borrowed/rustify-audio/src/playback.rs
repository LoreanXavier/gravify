use crate::eq::{EqRuntime, EqShared};
use crate::mix::{Blend, Blender, Phrase, Tempo};
#[cfg(target_os = "linux")]
use crate::pulse;
use crate::StreamDecoder;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use gravify_beat::{Clock, Ear, Stage};
use gravify_pitch::{Tuner, Way};
#[cfg(target_os = "linux")]
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const FADE_SECS: f32 = 0.12;
const LEVEL_SECS: f32 = 1.;
/// More frames of a song than ever go by with one of the output: twice the tempo, and what a transition adds.
const MOST_PER_FRAME: f64 = 4.;
/// How far ahead of the output a song goes over into another key or tempo, and how long that takes.
const TURN_MS: usize = 60;
const TURN_FADE_MS: usize = 25;
const TURN_REACH_MS: usize = 10;

/// Spotify's 50 dB logarithmic volume slider curve.
fn amplitude(slider: f32) -> f32 {
    if slider > 0. {
        10f32.powf(2.5 * (slider.min(1.) - 1.))
    } else {
        0.
    }
}

/// How one output channel takes samples of a source frame.
#[derive(Clone, Copy)]
enum Tap {
    Silent,
    One(usize, f32),
    Two(usize, f32, usize, f32),
}

impl Tap {
    fn sample(self, source: impl Fn(usize) -> f32) -> f32 {
        match self {
            Self::Silent => 0.,
            Self::One(c, gain) => source(c) * gain,
            Self::Two(a, ga, b, gb) => source(a) * ga + source(b) * gb,
        }
    }
}

fn output_taps(src: usize, dst: usize) -> Vec<Tap> {
    let src = src.max(1);
    let dst = dst.max(1);
    if src == dst || src > 2 {
        return (0..dst).map(|c| Tap::One(c % src, 1.)).collect();
    }
    const S: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let one = |c: usize, g: f32| Tap::One(c, g);
    let left = |g: f32| one(0, g);
    let right = |g: f32| one(1, g);
    let center = Tap::Two(0, 0.5, 1, 0.5);
    if src == 1 {
        return (0..dst)
            .map(|c| {
                if matches!(dst, 6..=8) && c == 3 {
                    Tap::Silent
                } else if dst >= 3 && c >= 2 && !matches!(dst, 4 | 5) {
                    one(0, S)
                } else {
                    one(0, 1.)
                }
            })
            .collect();
    }
    match dst {
        1 => vec![Tap::Two(0, 0.5, 1, 0.5)],
        2 => vec![left(1.), right(1.)],
        3 => vec![left(1.), right(1.), center],
        4 => vec![left(1.), right(1.), left(S), right(S)],
        5 => vec![left(1.), right(1.), center, left(S), right(S)],
        6 => vec![left(1.), right(1.), center, Tap::Silent, left(S), right(S)],
        7 => vec![left(1.), right(1.), center, Tap::Silent, center, left(S), right(S)],
        8 => vec![
            left(1.),
            right(1.),
            center,
            Tap::Silent,
            left(S),
            right(S),
            left(S),
            right(S),
        ],
        _ => {
            let mut out: Vec<Tap> = (0..dst)
                .map(|c| match c {
                    0 => left(1.),
                    1 => right(1.),
                    2 => center,
                    3 => Tap::Silent,
                    c if c % 2 == 0 => left(S),
                    _ => right(S),
                })
                .collect();
            out.truncate(dst);
            out
        }
    }
}

/// On Windows cpal starts the output thread at normal priority unless its `realtime` feature is
/// on. Register it with MMCSS so heavy CPU or disk load cannot starve the callback.
#[cfg(target_os = "windows")]
mod mmcss {
    use std::ffi::c_void;

    #[link(name = "avrt")]
    extern "system" {
        fn AvSetMmThreadCharacteristicsW(task_name: *const u16, task_index: *mut u32) -> *mut c_void;
        fn AvSetMmThreadPriority(handle: *mut c_void, priority: i32) -> i32;
        #[cfg(all(feature = "lab", not(test)))]
        fn AvRevertMmThreadCharacteristics(handle: *mut c_void) -> i32;
    }
    #[cfg(not(test))]
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }

    const PRO_AUDIO: [u16; 10] = [
        b'P' as u16, b'r' as u16, b'o' as u16, b' ' as u16, b'A' as u16,
        b'u' as u16, b'd' as u16, b'i' as u16, b'o' as u16, 0,
    ];
    const AUDIO: [u16; 6] = [b'A' as u16, b'u' as u16, b'd' as u16, b'i' as u16, b'o' as u16, 0];

    fn register(task: &[u16]) -> *mut c_void {
        let mut index = 0u32;
        unsafe { AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut index) }
    }

    pub struct Boost {
        handle: *mut c_void,
        attempts: u32,
    }
    unsafe impl Send for Boost {}

    impl Boost {
        pub fn new() -> Self {
            Self { handle: std::ptr::null_mut(), attempts: 0 }
        }

        pub fn ensure(&mut self) {
            if !self.handle.is_null() || self.attempts >= 64 {
                return;
            }
            self.attempts += 1;
            let mut handle = register(&PRO_AUDIO);
            if handle.is_null() {
                handle = register(&AUDIO);
            }
            if !handle.is_null() {
                self.handle = handle;
                unsafe { AvSetMmThreadPriority(handle, 2); }
            }
        }
    }

    #[cfg(not(test))]
    pub fn boost_stream_worker() {
        let handle = register(&AUDIO);
        if handle.is_null() {
            unsafe { SetThreadPriority(GetCurrentThread(), 2); }
        } else {
            unsafe { AvSetMmThreadPriority(handle, 2); }
        }
    }

    #[cfg(all(feature = "lab", not(test)))]
    pub struct SilentGuard(*mut c_void);

    #[cfg(all(feature = "lab", not(test)))]
    impl SilentGuard {
        pub fn enter() -> Self {
            let handle = register(&AUDIO);
            if handle.is_null() {
                unsafe { SetThreadPriority(GetCurrentThread(), 2); }
            } else {
                unsafe { AvSetMmThreadPriority(handle, 2); }
            }
            Self(handle)
        }
    }

    #[cfg(all(feature = "lab", not(test)))]
    impl Drop for SilentGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { AvRevertMmThreadCharacteristics(self.0); }
                self.0 = std::ptr::null_mut();
            }
        }
    }
}

/// Hides a cut in the sound, as after a seek or when the decoder was late.
struct Splice {
    last: Vec<f32>,
    rest: Vec<f32>,
    decay: f32,
}

impl Splice {
    fn new(channels: usize, rate: u32) -> Self {
        let silence = vec![0.; channels];
        let decay = (-1. / (0.004 * rate.max(1) as f32)).exp();
        Self { last: silence.clone(), rest: silence, decay }
    }
    fn cut(&mut self) {
        self.rest.copy_from_slice(&self.last)
    }
    fn frame(&mut self, frame: &mut [f32]) {
        for ((x, rest), last) in frame.iter_mut().zip(&mut self.rest).zip(&mut self.last) {
            *x = (*x + *rest).clamp(-1., 1.);
            *rest *= self.decay;
            *last = *x
        }
    }
    fn silence(&mut self, output: &mut [f32]) {
        output.fill(0.);
        output.chunks_exact_mut(self.last.len()).for_each(|frame| self.frame(frame))
    }
}

/// Tracks which frame of the song is actually heard at the speakers.
#[derive(Clone, Copy, Default)]
struct Heard {
    end: u64,
    at: Option<Instant>,
    from: u64,
    faster: f64,
}

impl Heard {
    fn new(from: u64) -> Self {
        Self { end: from, at: None, from, faster: 0. }
    }
    fn took(&mut self, end: u64, frames: usize, now: Instant, delay: Option<Duration>, rate: u32) {
        if end < self.end {
            self.from = end
        }
        self.end = end;
        self.at = delay.map(|d| {
            now + d.min(Duration::from_secs(2))
                + Duration::from_secs_f64(frames as f64 / rate.max(1) as f64)
        });
    }
    /// The same for those who nod to it.
    fn clock(&self, song: u64, now: Instant, frames: usize, rate: u32) -> Clock {
        let seconds = |frames: u64| frames as f64 / rate.max(1) as f64;
        let at = self.at.unwrap_or(now + Duration::from_secs_f64(seconds(frames as u64)));
        Clock { song, at, place: seconds(self.end), from: seconds(self.from), speed: 1. + self.faster }
    }
    fn frame(&self, now: Instant, rate: u32) -> u64 {
        let left = self
            .at
            .map_or(0., |at| at.saturating_duration_since(now).as_secs_f64() * rate as f64);
        self.end.saturating_sub((left * (1. + self.faster)) as u64).max(self.from)
    }
}

/// Fixed-capacity ring for decoded samples.
struct SampleRing {
    data: Vec<f32>,
    head: usize,
    len: usize,
}

impl SampleRing {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            data: vec![0.; capacity.max(1)],
            head: 0,
            len: 0,
        }
    }
    fn len(&self) -> usize {
        self.len
    }
    fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }
    fn push(&mut self, samples: &[f32]) {
        let cap = self.data.len();
        let n = samples.len().min(cap - self.len);
        if n == 0 {
            return;
        }
        let start = (self.head + self.len) % cap;
        let first = (cap - start).min(n);
        self.data[start..start + first].copy_from_slice(&samples[..first]);
        let rest = n - first;
        if rest > 0 {
            self.data[..rest].copy_from_slice(&samples[first..first + rest]);
        }
        self.len += n;
    }
    /// Goes over into `new` within `fade` samples, from `at` on. What was behind that is dropped.
    fn turn(&mut self, at: usize, fade: usize, channels: usize, new: &[f32]) {
        let cap = self.data.len();
        let fade = fade.min(new.len()).min(self.len.saturating_sub(at)) / channels * channels;
        for (i, y) in new[..fade].iter().enumerate() {
            let t = (i / channels + 1) as f32 / (fade / channels + 1) as f32;
            let x = &mut self.data[(self.head + at + i) % cap];
            *x += (y - *x) * t;
        }
        self.len = self.len.min(at + fade);
        self.push(&new[fade..]);
    }
    /// A part of what is still to come.
    fn copy(&self, at: usize, count: usize, out: &mut Vec<f32>) {
        out.clear();
        let count = count.min(self.len.saturating_sub(at));
        out.extend((0..count).map(|i| self.data[(self.head + at + i) % self.data.len()]));
    }
    fn take(&mut self, out: &mut [f32]) -> usize {
        let cap = self.data.len();
        let n = out.len().min(self.len);
        if n == 0 {
            return 0;
        }
        let first = (cap - self.head).min(n);
        out[..first].copy_from_slice(&self.data[self.head..self.head + first]);
        let rest = n - first;
        if rest > 0 {
            out[first..first + rest].copy_from_slice(&self.data[..rest]);
        }
        self.head = (self.head + n) % cap;
        self.len -= n;
        n
    }
}

struct StreamQueue {
    samples: SampleRing,
    eof: bool,
    error: Option<String>,
    generation: u64,
    tempo: Tempo,
    /// The key and tempo the listener wants. The decoder follows.
    way: Way,
    /// The one that `tempo` was made for. The decoder begins with it, because `way` can be a newer one by then.
    begun: Way,
    /// The frame from which on the samples go by another tempo.
    turn: Option<(u64, Tempo)>,
    /// Frames since `tempo` began.
    played: u64,
    gain: f32,
    level: f32,
    level_step: f32,
    /// What a transition repeats of the outgoing song. It belongs to that one, so that its worker frees it and not
    /// the callback.
    phrase: Option<Phrase>,
    stop: bool,
}

impl StreamQueue {
    fn position(&self) -> u64 {
        self.tempo.position(self.played) as u64
    }

    fn cue(&mut self, from: u64) {
        self.samples.clear();
        self.tempo = Tempo::steady(from, self.way.speed());
        self.begun = self.way;
        self.turn = None;
        self.played = 0;
        self.eof = false;
        self.error = None;
        self.generation = self.generation.wrapping_add(1);
    }

    fn next_level(&mut self) -> f32 {
        self.level += (self.gain - self.level).clamp(-self.level_step, self.level_step);
        self.level
    }

    /// The samples are to be made in another way than `way`, and there is something to go over from.
    fn turns(&self, way: Way, enough: usize) -> bool {
        self.way != way && self.turn.is_none() && (self.eof || self.samples.len() >= enough)
    }

    fn is_late(&self) -> bool {
        self.samples.is_empty() && !self.eof
    }

    /// Enough is there to start a blend.
    fn is_ready(&self) -> bool {
        self.error.is_none()
            && (self.samples.len() >= self.samples.data.len() / 4
                || self.eof && !self.samples.is_empty())
    }
}

struct Song {
    queue: Mutex<StreamQueue>,
    wake: Condvar,
    duration_ms: u64,
    /// Finds its beat. The one that decodes takes it, and the number stays.
    ear: Mutex<Option<Ear>>,
    beat: u64,
}

impl Song {
    fn new(rate: u32, channels: usize, duration_ms: u64, gain: f32, way: Way) -> Self {
        Self {
            queue: Mutex::new(StreamQueue {
                samples: SampleRing::with_capacity((rate as usize * 2).max(1) * channels),
                eof: false,
                error: None,
                generation: 0,
                tempo: Tempo::steady(0, way.speed()),
                way: way.clamped(),
                begun: way.clamped(),
                turn: None,
                played: 0,
                gain,
                level: gain,
                level_step: 1. / (LEVEL_SECS * rate.max(1) as f32),
                phrase: None,
                stop: false,
            }),
            wake: Condvar::new(),
            duration_ms,
            ear: Mutex::new(None),
            beat: 0,
        }
    }

    fn heard_by(self, ear: Ear) -> Self {
        Self { beat: ear.song(), ear: Mutex::new(Some(ear)), ..self }
    }

    fn take(&self, q: &mut StreamQueue, out: &mut [f32], channels: usize) -> usize {
        let low = q.samples.data.len() * 3 / 4;
        let before = q.samples.len();
        let count = q.samples.take(out);
        q.played += (count / channels) as u64;
        let turned = q.turn.take_if(|(at, _)| q.played >= *at);
        if let Some((at, tempo)) = turned {
            q.tempo = tempo;
            q.played -= at;
        }
        if before > low && q.samples.len() <= low || turned.is_some() {
            self.wake.notify_one();
        }
        count
    }

    fn stop(&self) {
        if let Ok(mut q) = self.queue.lock() {
            q.stop = true;
            self.wake.notify_one();
        }
    }
}

struct Next {
    song: Arc<Song>,
    blend: Blend,
    leave: u64,
    /// 0 when it does not blend and comes right after the last frame of the other.
    length: u64,
    /// Frames of the blend that were played. 0 while it has not begun.
    at: u64,
}

/// What the callback plays.
struct Mix {
    channels: usize,
    song: Arc<Song>,
    next: Option<Next>,
    /// Counts the times a blend handed over to the incoming song.
    handovers: u64,
    cuts: u64,
}

impl Mix {
    fn new(song: Arc<Song>, channels: usize) -> Self {
        Self { channels, song, next: None, handovers: 0, cuts: 0 }
    }

    fn is_mixing(&self) -> bool {
        self.next.as_ref().is_some_and(|next| next.at > 0)
    }

    /// The song a listener would name: the incoming one as soon as it starts playing over the
    /// outgoing one, while the tail of the outgoing one still sounds underneath.
    fn shown(&self) -> &Arc<Song> {
        match &self.next {
            Some(next) if next.at > 0 => &next.song,
            _ => &self.song,
        }
    }

    #[cfg(test)]
    fn position(&self) -> u64 {
        self.status().0
    }

    fn status(&self) -> (u64, f64, bool) {
        self.shown().queue.lock().map_or((0, 1., false), |q| {
            let finished = !self.is_mixing() && q.eof && q.samples.is_empty() && (q.error.is_some() || !self.joins());
            (q.position(), q.tempo.speed(q.played), finished)
        })
    }

    /// Another song is ready to take over once this one has ended.
    fn joins(&self) -> bool {
        let next = self.next.as_ref().filter(|next| next.length == 0);
        next.is_some_and(|next| next.song.queue.lock().is_ok_and(|n| n.is_ready()))
    }

    /// Writes what comes next. Returns less than asked when a decoder is late or the music is over.
    fn fill(&mut self, out: &mut [f32], blender: &mut Blender) -> usize {
        let channels = self.channels;
        let mut done = 0;
        while done < out.len() {
            let out = &mut out[done..];
            let mut count = out.len();
            let Ok(mut q) = self.song.queue.lock() else { break };
            if let Some(next) = self.next.as_mut().filter(|next| next.length > 0) {
                let Ok(mut n) = next.song.queue.lock() else { break };
                let past = q.tempo.position(q.played) - next.leave as f64;
                // After a seek to somewhere behind it, the chance is gone.
                if next.at > 0 || (0. ..MOST_PER_FRAME).contains(&past) && n.is_ready() {
                    if next.at == 0 {
                        blender.begin();
                    }
                    let before = next.at;
                    for frame in out.chunks_exact_mut(channels).take((next.length - before) as usize) {
                        // One that waits alone would lose the beat of the other.
                        if q.is_late() || n.is_late() {
                            break;
                        }
                        if self.song.take(&mut q, &mut blender.from, channels) == 0 {
                            blender.die_away(true);
                        }
                        if next.song.take(&mut n, &mut blender.to, channels) == 0 {
                            blender.die_away(false);
                        }
                        if let Some(phrase) = &mut q.phrase {
                            phrase.apply(&next.blend, next.at, next.length, &mut blender.from);
                        }
                        blender.levels = [q.next_level(), n.next_level()];
                        blender.mix(&next.blend, next.at, next.length, frame);
                        next.at += 1;
                    }
                    self.handovers += (before == 0 && next.at > 0) as u64;
                    done += (next.at - before) as usize * channels;
                    if next.at == before {
                        break;
                    }
                    if next.at == next.length {
                        drop((q, n));
                        if let Some(song) = self.next.take().map(|next| next.song) {
                            std::mem::replace(&mut self.song, song).stop();
                        }
                    }
                    continue;
                }
                if past < 0. {
                    count = q.tempo.frames_until(q.played, next.leave as f64, count / channels) * channels;
                }
            }
            // One that begins right here is taken over with the samples.
            if let Some((at, _)) = q.turn.filter(|(at, _)| *at > q.played) {
                count = count.min((at - q.played) as usize * channels);
            }
            let got = self.song.take(&mut q, &mut out[..count], channels);
            if got == 0 {
                let over = q.eof && q.error.is_none();
                drop(q);
                if !over || !self.joins() {
                    break;
                }
                if let Some(next) = self.next.take() {
                    std::mem::replace(&mut self.song, next.song).stop();
                    self.handovers += 1;
                }
                continue;
            }
            if q.gain != 1. || q.level != 1. {
                for frame in out[..got].chunks_exact_mut(channels) {
                    let level = q.next_level();
                    frame.iter_mut().for_each(|x| *x *= level);
                }
            }
            done += got;
        }
        done
    }

    /// Goes on with the shown song at another place. That ends a blend, and one to come stays.
    fn seek(&mut self, target: u64) -> Result<(), String> {
        self.cuts += 1;
        if let Some(next) = self.next.take_if(|next| next.at > 0) {
            std::mem::replace(&mut self.song, next.song).stop();
        }
        let mut q = self.song.queue.lock().map_err(|_| "audio queue unavailable")?;
        q.cue(target);
        self.song.wake.notify_one();
        Ok(())
    }

    /// The shown song goes on in another key or tempo, from a moment that is just ahead.
    fn set_way(&self, way: Way) {
        let song = self.shown();
        if let Ok(mut q) = song.queue.lock() {
            q.way = way.clamped();
            song.wake.notify_one();
        }
    }
}

struct StreamShared {
    mix: Mutex<Mix>,
    heard: Mutex<Heard>,
    handovers: AtomicU64,
    underruns: AtomicU64,
    mixing: AtomicBool,
    playing: AtomicBool,
    finished: AtomicBool,
    volume: AtomicU32,
    gain: AtomicU32,
}

pub struct Player {
    stream: Stream,
    shared: Arc<StreamShared>,
    out_rate: u32,
    lost: Arc<AtomicBool>,
    seen_handovers: AtomicU64,
    beat: Arc<Stage>,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Ok(mix) = self.shared.mix.lock() {
            mix.song.stop();
            if let Some(next) = &mix.next {
                next.song.stop();
            }
        }
    }
}

/// How many of the first `reach` frames of `new` to leave out, so that `old` goes over into it with the waves in step.
/// Out of step they would cancel each other out for a moment.
fn in_step(old: &[f32], new: &[f32], reach: usize, channels: usize) -> usize {
    const STEP: usize = 4;
    let frames = old.len() / channels;
    let Some(most) = (new.len() / channels).checked_sub(frames) else { return 0 };
    let most = most.min(reach);
    let mono = |sound: &[f32], frame: usize| sound[frame * channels..][..channels].iter().sum::<f32>();
    let alike = |shift: usize| {
        let (mut both, mut size) = (0., 1e-6);
        for i in (0..frames).step_by(STEP) {
            let (a, b) = (mono(new, shift + i), mono(old, i));
            both += a * b;
            size += a * a;
        }
        both / f32::sqrt(size)
    };
    let best = |places: &mut dyn Iterator<Item = usize>, start: usize| {
        places.map(|p| (p, alike(p))).fold((start, f32::MIN), |a, b| if b.1 > a.1 { b } else { a }).0
    };
    let near = best(&mut (0..=most).step_by(STEP), reach.min(most) / 2);
    best(&mut (near.saturating_sub(STEP - 1)..=(near + STEP - 1).min(most)), near)
}

/// A song on its way from the file to the format of the output.
struct Source {
    reader: StreamDecoder,
    /// The frame of the song that the next packet begins with, and who listens to it.
    at: u64,
    ear: Option<Ear>,
    way: Way,
    /// `None` for a song that is played as it is.
    tuner: Option<Tuner>,
    /// How loud the song may get before it is made as loud as the others.
    ceiling: f32,
    /// Samples in the key and tempo that is wanted, at the rate of the song, and how many of the next ones only got
    /// the tuner going.
    buf: Vec<f32>,
    skip: usize,
    packet: Result<bool, String>,
    tempo: Tempo,
    /// Frames for the output since `tempo` began.
    made: u64,
    phase: u64,
    rates: [u64; 2],
    taps: Vec<Tap>,
    sinc: Option<crate::resample::Sinc>,
}

impl Source {
    fn new(reader: StreamDecoder, way: Way, tempo: Tempo, rate: u32, channels: usize) -> Self {
        let rates = [reader.rate as u64, rate as u64];
        let taps = output_taps(reader.channels, channels);
        let mut source = Self {
            reader,
            at: 0,
            ear: None,
            way,
            tuner: None,
            ceiling: 1.,
            buf: Vec::new(),
            skip: 0,
            packet: Ok(true),
            tempo,
            made: 0,
            phase: 0,
            rates,
            taps,
            sinc: None,
        };
        source.tuner = source.tuner();
        source
    }

    fn tuner(&self) -> Option<Tuner> {
        (!self.way.is_neutral()).then(|| Tuner::new(self.way, self.reader.channels, self.reader.rate))
    }

    /// The factor that the output puts on it. Peaks that another key makes higher must fit under full scale then.
    fn heard(&mut self, gain: f32) {
        self.ceiling = if gain > 0. { 1. / gain } else { f32::INFINITY };
    }

    /// Goes on where `tempo` begins.
    fn go(&mut self, tempo: Tempo, way: Way) {
        (self.tempo, self.way, self.made, self.phase) = (tempo, way, 0, 0);
        self.buf.clear();
        self.tuner = self.tuner();
        let at = tempo.from.saturating_mul(self.rates[0]) / self.rates[1];
        let lead = at.min((way.lead() * self.rates[0] as f64) as u64);
        self.skip = (lead as f64 / way.speed()).round() as usize * self.reader.channels;
        self.at = at - lead;
        self.packet = self.reader.seek(self.at);
    }

    /// One more packet.
    fn more(&mut self) {
        let (samples, channels) = (self.reader.samples(), self.reader.channels);
        if let Some(ear) = &mut self.ear {
            ear.hear(self.at, samples, channels, self.reader.rate, self.way.speed());
        }
        self.at += (samples.len() / channels) as u64;
        match &mut self.tuner {
            Some(tuner) => {
                tuner.limit(self.ceiling);
                tuner.push(self.reader.samples(), &mut self.buf);
            }
            None => self.buf.extend_from_slice(self.reader.samples()),
        }
        self.packet = self.reader.advance();
        if !self.is_open() {
            self.tuner.iter_mut().for_each(|t| t.finish(&mut self.buf));
        }
        let skip = self.skip.min(self.buf.len());
        self.buf.drain(..skip);
        self.skip -= skip;
    }

    fn is_open(&self) -> bool {
        matches!(self.packet, Ok(true))
    }

    /// Adds up to `space` samples to `out`. `true` when the song is over.
    fn render(&mut self, space: usize, out: &mut Vec<f32>) -> bool {
        let [src_rate, dst_rate] = self.rates;
        let src_ch = self.reader.channels;
        // Fractions of a source frame are counted this finely, so the speed can change a little at a time.
        let one = dst_rate << 16;
        let filtered = src_rate != dst_rate && self.tempo.is_steady();
        let history = if filtered { crate::resample::RADIUS } else { 0 };
        let lookahead = history.max(1);
        if filtered && self.sinc.is_none() {
            self.sinc = Some(crate::resample::Sinc::new(src_rate, dst_rate, src_ch));
        }
        while self.is_open() && self.phase / one + lookahead as u64 >= (self.buf.len() / src_ch) as u64 {
            self.more();
        }
        let ready = self.is_open();
        let (buf, mut phase) = (&self.buf, self.phase);
        let frames = buf.len() / src_ch;
        let end = out.len() + space;
        // Behind these frames of the song there are enough others for a frame of the output.
        let open = if ready { frames.saturating_sub(lookahead) } else { frames };
        let first = (phase / one) as usize;
        if let Some(filter) = self.sinc.as_mut().filter(|_| filtered && first < open) {
            // As many frames as `space` takes, and one for the parts of a frame at both ends.
            let count = (space / self.taps.len() + 1) as u64 * src_rate / dst_rate + 2;
            filter.load(buf, first, (count as usize).min(open - first));
            // The speed stays the same, so the place is counted on without a division for each frame.
            let (whole, rest) = ((src_rate / dst_rate) as usize, (src_rate % dst_rate) << 16);
            let (mut at, mut part) = (first, phase % one);
            while out.len() < end && at < open {
                let frame = filter.sample(at - first, part as f64 / one as f64);
                out.extend(self.taps.iter().map(|tap| tap.sample(|sc| frame[sc])));
                (at, part) = (at + whole, part + rest);
                if part >= one {
                    (at, part) = (at + 1, part - one);
                }
                self.made += 1;
            }
            phase = at as u64 * one + part;
        }
        while !filtered && out.len() < end {
            let i = (phase / one) as usize;
            if i >= open {
                break;
            }
            if phase.is_multiple_of(one) {
                let base = i * src_ch;
                for tap in &self.taps {
                    out.push(tap.sample(|sc| buf[base + sc]));
                }
            } else {
                let frac = (phase % one) as f32 / one as f32;
                let base0 = i * src_ch;
                let base1 = (i + 1).min(frames - 1) * src_ch;
                for tap in &self.taps {
                    let a = tap.sample(|sc| buf[base0 + sc]);
                    let b = tap.sample(|sc| buf[base1 + sc]);
                    out.push(a + (b - a) * frac);
                }
            }
            phase += ((src_rate << 16) as f64 * self.tempo.bend(self.made)) as u64;
            self.made += 1;
        }
        let consumed = (phase / one).min(frames as u64);
        let ended = !ready && consumed == frames as u64;
        let used = if ended { consumed } else { consumed.saturating_sub(history as u64) };
        self.phase = phase - used * one;
        self.buf.drain(..used as usize * src_ch);
        ended
    }

    /// Goes over to the way the listener wants now while the sound goes on. Behind it `chunk` is used up.
    fn turn(&mut self, song: &Song, generation: u64, channels: usize, chunk: &mut Vec<f32>) {
        let frames = |ms: usize| self.rates[1] as usize * ms / 1000;
        let (fade, reach) = (frames(TURN_FADE_MS), frames(TURN_REACH_MS));
        let mut old = Vec::new();
        let mut ahead = frames(TURN_MS);
        let mut moved = false;
        loop {
            let mut q = song.queue.lock().unwrap();
            if q.stop || q.generation != generation {
                return;
            }
            let there = q.samples.len() / channels;
            if there < ahead + fade {
                if moved {
                    // The decoder is elsewhere by now, so the only way on is a cut.
                    let at = q.position();
                    q.cue(at);
                } else if q.eof {
                    // The last moment of a song stays as it is.
                    self.way = q.way;
                }
                // Otherwise the output took some since the look at it, and the turn comes with the next samples.
                return;
            }
            let at = q.played + ahead as u64;
            let way = q.way;
            self.heard(q.gain.max(q.level));
            // It may begin a little before or behind that, wherever the waves fit.
            let early = (reach as f64 / 2. * way.speed()) as u64;
            let mut tempo = q.tempo.later(at, way.speed());
            tempo.from = tempo.from.saturating_sub(early);
            let enough = q.samples.data.len() / 4 + (fade + reach) * channels;
            q.samples.copy(ahead * channels, fade * channels, &mut old);
            drop(q);
            self.go(tempo, way);
            moved = true;
            chunk.clear();
            let mut ended = false;
            while !ended && chunk.len() < enough {
                let before = chunk.len();
                ended = self.render(enough - before, chunk);
            }
            let shift = in_step(&old, chunk, reach, channels);
            let mut q = song.queue.lock().unwrap();
            if q.stop || q.generation != generation {
                return;
            }
            if q.played <= at {
                let from = (at - q.played) as usize * channels;
                q.samples.turn(from, fade * channels, channels, &chunk[shift * channels..]);
                q.turn = Some((at, tempo.later(shift as u64, way.speed())));
                q.eof = ended;
                q.error = self.packet.as_ref().err().cloned().filter(|_| ended);
                return;
            }
            // The output was faster.
            ahead *= 2;
        }
    }
}

fn run_stream_producer(reader: StreamDecoder, song: Arc<Song>, out_rate: u32, out_channels: u16) {
    #[cfg(all(target_os = "windows", not(test)))]
    mmcss::boost_stream_worker();
    let channels = out_channels as usize;
    let limit = (out_rate as usize * 2).max(1) * channels;
    let max_chunk = (out_rate as usize / 10).max(1) * channels;
    let turning = out_rate as usize * (TURN_MS + TURN_FADE_MS + 5) / 1000 * channels;
    let mut generation = 0u64;
    let mut chunk = Vec::with_capacity(max_chunk);
    let mut source = {
        let q = song.queue.lock().unwrap();
        Source::new(reader, q.begun, Tempo::steady(0, q.begun.speed()), out_rate, channels)
    };
    source.ear = song.ear.lock().ok().and_then(|mut ear| ear.take());
    loop {
        let mut q = song.queue.lock().unwrap();
        while !q.stop
            && generation == q.generation
            && !q.turns(source.way, turning)
            && (q.samples.len() >= limit || q.eof)
        {
            q = song.wake.wait(q).unwrap();
        }
        if q.stop {
            break;
        }
        let current = q.generation;
        let (tempo, way) = (q.tempo, q.begun);
        source.heard(q.gain.max(q.level));
        let turns = current == generation && q.turns(source.way, turning);
        let space = (limit - q.samples.len()).min(max_chunk);
        drop(q);
        if turns {
            source.turn(&song, generation, channels, &mut chunk);
            continue;
        }
        if current != generation {
            generation = current;
            source.go(tempo, way);
        }
        chunk.clear();
        let ended = source.render(space, &mut chunk);
        let mut q = song.queue.lock().unwrap();
        if generation == q.generation {
            q.samples.push(&chunk);
            if ended {
                q.error = source.packet.as_ref().err().cloned();
                q.eof = true;
            }
        }
    }
    drop(source);
    while Arc::strong_count(&song) > 1 {
        thread::sleep(Duration::from_millis(10));
    }
}

fn ends_stream(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::*;
    matches!(kind, DeviceNotAvailable | StreamInvalidated | HostUnavailable)
}

fn on_stream_error(lost: &Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    let lost = lost.clone();
    move |err| {
        gravify_log::trouble!("output", "{err} ({:?})", err.kind());
        if ends_stream(err.kind()) {
            lost.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(any(test, feature = "lab"))]
static SILENT_OUTPUT: AtomicBool = AtomicBool::new(false);

/// Forces the silent clock output when built with the `lab` feature.
#[cfg(any(test, feature = "lab"))]
pub fn set_silent_output(enabled: bool) {
    SILENT_OUTPUT.store(enabled, Ordering::Relaxed);
}

/// A song on its way to the rate of an output, before anything mixes it or changes its level. For measuring.
#[cfg(feature = "lab")]
pub struct Converter(Source);

#[cfg(feature = "lab")]
impl Converter {
    pub fn new(reader: StreamDecoder, way: Way, out_rate: u32, channels: usize) -> Self {
        Self(Source::new(reader, way, Tempo::steady(0, way.speed()), out_rate, channels))
    }

    /// Goes on `frame` frames of the output into the song.
    pub fn seek(&mut self, frame: u64, way: Way) {
        self.0.go(Tempo::steady(frame, way.speed()), way);
    }

    /// Adds up to `space` samples to `out`. `true` when the song is over.
    pub fn render(&mut self, space: usize, out: &mut Vec<f32>) -> bool {
        self.0.render(space, out)
    }
}

/// Renders a decoded stream through the borrowed resampler and mixer (effects off, unity volume)
/// into interleaved stereo f32 frames at `out_rate`. Used to compare samples against `gravify-audio`.
#[cfg(feature = "lab")]
pub fn render_to_rate(reader: StreamDecoder, out_rate: u32) -> Vec<f32> {
    let out_ch = 2usize;
    let song =
        Arc::new(Song::new(out_rate, out_ch, reader.duration_ms, reader.gain, Way::Music(gravify_pitch::Tune::NEUTRAL)));
    let producer = {
        let song = song.clone();
        thread::spawn(move || run_stream_producer(reader, song, out_rate, out_ch as u16))
    };
    let mut mix = Mix::new(song.clone(), out_ch);
    let mut blender = Blender::new(out_rate, out_ch);
    let mut fx = EqRuntime::new(Arc::new(EqShared::new()), out_rate as f32, out_ch);
    let mut out = Vec::new();
    let mut block = vec![0.0f32; 2048 * out_ch];
    loop {
        fx.begin_buffer();
        let count = mix.fill(&mut block, &mut blender);
        if count > 0 {
            for frame in block[..count].chunks_exact_mut(out_ch) {
                fx.frame(frame, 1.0);
            }
            out.extend_from_slice(&block[..count]);
            continue;
        }
        let (_, _, finished) = mix.status();
        if finished {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    song.stop();
    drop(mix);
    drop(song);
    let _ = producer.join();
    out
}

/// Renders how one song goes over into the next, through the borrowed decoder, mixer and tempo, as fast as it can be made.
/// The first is heard from `from_ms` on. Without a blend the second comes right after the last frame of the first.
#[cfg(feature = "lab")]
pub fn render_blend(
    readers: [StreamDecoder; 2],
    ways: [Way; 2],
    lengths_ms: [u64; 2],
    blend: Option<Blend>,
    from_ms: u64,
    out_rate: u32,
    frames: usize,
) -> Vec<f32> {
    let channels = 2usize;
    let at = |ms: u64| ms * out_rate as u64 / 1000;
    let blend = blend.and_then(|b| b.fit(lengths_ms[0], lengths_ms[1], ways.map(|w| w.speed())));
    let length = blend.map_or(0, |b| at(b.length_ms));
    let [first, second] = [0, 1].map(|i| Arc::new(Song::new(out_rate, channels, lengths_ms[i], readers[i].gain, ways[i])));
    if let Ok(mut q) = first.queue.lock() {
        (q.tempo, q.generation) = (Tempo::steady(at(from_ms), ways[0].speed()), 1);
        q.phrase = blend.and_then(|b| Phrase::new(&b, out_rate, channels, length));
    }
    if let (Ok(mut q), Some(b)) = (second.queue.lock(), blend) {
        (q.tempo, q.generation) = (Tempo::matched(at(b.enter_ms), ways[1].speed(), b.speed, length, out_rate), 1);
    }
    let workers: Vec<_> = readers
        .into_iter()
        .zip([first.clone(), second.clone()])
        .map(|(reader, song)| thread::spawn(move || run_stream_producer(reader, song, out_rate, channels as u16)))
        .collect();
    let ready = |song: &Song| song.queue.lock().is_ok_and(|q| q.is_ready() || q.eof);
    while !ready(&first) || !ready(&second) {
        thread::sleep(Duration::from_millis(1));
    }
    let mut mix = Mix::new(first.clone(), channels);
    let blend = blend.unwrap_or_default();
    mix.next = Some(Next { song: second.clone(), blend, leave: at(blend.leave_ms), length, at: 0 });
    let mut blender = Blender::new(out_rate, channels);
    let mut out = vec![0.; frames * channels];
    let mut done = 0;
    while done < out.len() && !mix.status().2 {
        let until = (done + 1024 * channels).min(out.len());
        let count = mix.fill(&mut out[done..until], &mut blender);
        done += count;
        if count == 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    first.stop();
    second.stop();
    drop((mix, first, second));
    workers.into_iter().for_each(|w| drop(w.join()));
    out
}

#[cfg(any(test, feature = "lab"))]
fn silent() -> bool {
    cfg!(test)
        || SILENT_OUTPUT.load(Ordering::Relaxed)
        || std::env::var_os("GRAVIFY_SILENT_AUDIO").is_some()
}

enum Output {
    #[cfg(any(test, feature = "lab"))]
    Silent,
    /// The sound server, and one of its sinks if not the default.
    #[cfg(target_os = "linux")]
    Server(pulseaudio::Client, Option<String>),
    /// A device that no other program can use meanwhile.
    #[cfg(all(windows, not(any(test, feature = "lab"))))]
    Alone(gravify_audio::device::Choice),
    Device(cpal::Device, cpal::StreamConfig),
}

#[cfg(any(test, feature = "lab"))]
mod silent_clock {
    use std::thread;
    use std::time::{Duration, Instant};

    pub const MAX_CATCHUP_STEPS: usize = 4;
    pub const MAX_LAG: Duration = Duration::from_millis(500);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Step {
        Wait(Duration),
        Render { underrun: bool },
    }

    pub struct SilentClock {
        origin: Instant,
        rendered_frames: u64,
        rate: u32,
        chunk_frames: u64,
    }

    impl SilentClock {
        pub fn new(origin: Instant, rate: u32, chunk_frames: u64) -> Self {
            Self {
                origin,
                rendered_frames: 0,
                rate: rate.max(1),
                chunk_frames: chunk_frames.max(1),
            }
        }

        fn elapsed_for(frames: u64, rate: u32) -> Duration {
            let nanos = u128::from(frames) * 1_000_000_000 / u128::from(rate.max(1));
            Duration::new(
                (nanos / 1_000_000_000) as u64,
                (nanos % 1_000_000_000) as u32,
            )
        }

        #[cfg(test)]
        pub fn pause_for(&mut self, dur: Duration) {
            self.origin += dur;
        }

        pub fn step(&mut self, now: Instant) -> Step {
            let due = self.origin + Self::elapsed_for(self.rendered_frames, self.rate);
            if now < due {
                return Step::Wait(due - now);
            }
            let lag = now.duration_since(due);
            let underrun = lag > MAX_LAG;
            if underrun {
                self.origin = now;
                self.rendered_frames = 0;
            }
            self.rendered_frames = self.rendered_frames.saturating_add(self.chunk_frames);
            Step::Render { underrun }
        }
    }

    #[cfg(all(target_os = "windows", feature = "lab", not(test)))]
    pub fn boost_silent_clock() -> super::mmcss::SilentGuard {
        super::mmcss::SilentGuard::enter()
    }

    #[cfg(not(all(target_os = "windows", feature = "lab", not(test))))]
    pub fn boost_silent_clock() {}

    #[cfg(target_os = "windows")]
    pub struct WaitTimer {
        handle: *mut std::ffi::c_void,
    }

    #[cfg(target_os = "windows")]
    impl WaitTimer {
        pub fn new() -> Self {
            use std::ptr::null;
            const CREATE_WAITABLE_TIMER_MANUAL_RESET: u32 = 0x0000_0001;
            const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
            const TIMER_ALL_ACCESS: u32 = 0x001F_0003;

            #[link(name = "kernel32")]
            extern "system" {
                fn CreateWaitableTimerExW(
                    attrs: *const std::ffi::c_void,
                    name: *const u16,
                    flags: u32,
                    access: u32,
                ) -> *mut std::ffi::c_void;
            }

            let mut handle = unsafe {
                CreateWaitableTimerExW(
                    null(),
                    null(),
                    CREATE_WAITABLE_TIMER_MANUAL_RESET | CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            if handle.is_null() {
                handle = unsafe {
                    CreateWaitableTimerExW(
                        null(),
                        null(),
                        CREATE_WAITABLE_TIMER_MANUAL_RESET,
                        TIMER_ALL_ACCESS,
                    )
                };
            }
            Self { handle }
        }

        pub fn sleep(&self, dur: Duration) {
            if dur.is_zero() {
                return;
            }
            if self.handle.is_null() {
                thread::sleep(dur);
                return;
            }
            #[link(name = "kernel32")]
            extern "system" {
                fn SetWaitableTimer(
                    timer: *mut std::ffi::c_void,
                    due_time: *const i64,
                    period: i32,
                    completion: *const std::ffi::c_void,
                    arg: *const std::ffi::c_void,
                    resume: i32,
                ) -> i32;
                fn WaitForSingleObject(handle: *mut std::ffi::c_void, millis: u32) -> u32;
            }
            const INFINITE: u32 = 0xFFFF_FFFF;
            let ticks = (dur.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64;
            let due = -ticks;
            let ok = unsafe {
                SetWaitableTimer(
                    self.handle,
                    &due,
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                )
            };
            if ok != 0 {
                unsafe {
                    WaitForSingleObject(self.handle, INFINITE);
                }
            } else {
                thread::sleep(dur);
            }
        }
    }

    #[cfg(target_os = "windows")]
    impl Drop for WaitTimer {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                #[link(name = "kernel32")]
                extern "system" {
                    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
                }
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub struct WaitTimer;

    #[cfg(not(target_os = "windows"))]
    impl WaitTimer {
        pub fn new() -> Self {
            Self
        }

        pub fn sleep(&self, dur: Duration) {
            if !dur.is_zero() {
                thread::sleep(dur);
            }
        }
    }
}

enum Stream {
    #[cfg(any(test, feature = "lab"))]
    Silent {
        _stream: Arc<()>,
        clock_underruns: Arc<AtomicU64>,
    },
    #[cfg(target_os = "linux")]
    Server(pulse::Stream),
    #[cfg(all(windows, not(any(test, feature = "lab"))))]
    Alone {
        _stream: Arc<()>,
    },
    Device {
        _stream: cpal::Stream,
        _device: cpal::Device,
    },
}

impl Output {
    fn find(
        id: Option<&str>,
        #[allow(unused_variables)] alone: bool,
        #[allow(unused_variables)] own: bool,
    ) -> Result<Self, String> {
        #[cfg(any(test, feature = "lab"))]
        if silent() {
            return Ok(Self::Silent);
        }
        #[cfg(all(windows, not(any(test, feature = "lab"))))]
        if own || alone && id.is_some() {
            // Ids of cpal begin with the name of the system.
            let id = id.map(|id| id.split_once(':').map_or(id, |(_, id)| id).to_owned());
            return Ok(Self::Alone(gravify_audio::device::Choice { id, exclusive: alone }));
        }
        #[cfg(target_os = "linux")]
        if id.is_none_or(|id| id.starts_with(pulse::SCHEME)) {
            if let Some(server) = pulse::connect() {
                let sink = id.and_then(|id| id.strip_prefix(pulse::SCHEME));
                return Ok(Self::Server(server, sink.map(str::to_owned)));
            }
        }
        let host = cpal::default_host();
        // A chosen device that is unplugged must not leave the player silent.
        let device = id
            .and_then(|raw| raw.parse().ok())
            .and_then(|id| host.device_by_id(&id))
            .or_else(|| host.default_output_device())
            .ok_or("audio output device unavailable")?;
        // The usual device is opened by a name that stands for whichever it is. Where that fails, its own one may do.
        let by_itself = || host.device_by_id(&device.id().ok()?);
        let asked = device.default_output_config().or_else(|first| {
            gravify_log::trouble!("output", "the format of the device: {first} ({:?})", first.kind());
            by_itself().ok_or(first)?.default_output_config()
        });
        let mut config = match asked {
            Ok(config) => config.config(),
            // Windows turns every format into that of the device.
            Err(e) if cfg!(windows) => {
                gravify_log::trouble!("output", "it does not tell its format: {e} ({:?})", e.kind());
                cpal::StreamConfig { channels: 2, sample_rate: 48_000, buffer_size: cpal::BufferSize::Default }
            }
            Err(e) => return Err(format!("default output config: {e}")),
        };
        #[cfg(target_os = "windows")]
        {
            config.buffer_size =
                cpal::BufferSize::Fixed(((config.sample_rate as u64 * 80 / 1000) as u32).max(1));
        }
        Ok(Self::Device(device, config))
    }

    fn format(&self, #[allow(unused_variables)] rate: u32) -> (u32, u16) {
        match self {
            #[cfg(any(test, feature = "lab"))]
            Self::Silent => (rate.max(44_100), 2),
            #[cfg(target_os = "linux")]
            Self::Server(..) => (rate.max(44_100), pulse::CHANNELS),
            #[cfg(all(windows, not(any(test, feature = "lab"))))]
            Self::Alone(_) => (crate::alone::RATE, 2),
            Self::Device(_, config) => (config.sample_rate, config.channels),
        }
    }

    fn play(
        self,
        #[allow(unused_variables)] rate: u32,
        #[allow(unused_variables)] title: &str,
        lost: Arc<AtomicBool>,
        #[allow(unused_mut)] mut fill: impl FnMut(&mut [f32], Option<Duration>) + Send + 'static,
    ) -> Result<Stream, String> {
        match self {
            #[cfg(any(test, feature = "lab"))]
            Self::Silent => {
                let stream = Arc::new(());
                let playing = Arc::downgrade(&stream);
                let clock_underruns = Arc::new(AtomicU64::new(0));
                let slipped = clock_underruns.clone();
                #[cfg(test)]
                let tape = clicks::tape(title);
                thread::spawn(move || {
                    #[allow(clippy::let_unit_value)] // A guard only on Windows, outside of tests.
                    let _boost = silent_clock::boost_silent_clock();
                    let chunk_frames = (rate as usize / 100).max(1);
                    let mut buffer = vec![0.; chunk_frames * 2];
                    let timer = silent_clock::WaitTimer::new();
                    let mut clock =
                        silent_clock::SilentClock::new(Instant::now(), rate, chunk_frames as u64);
                    while playing.strong_count() > 0 {
                        let mut catchup = 0usize;
                        loop {
                            if playing.strong_count() == 0 {
                                break;
                            }
                            match clock.step(Instant::now()) {
                                silent_clock::Step::Wait(wait) => {
                                    timer.sleep(wait);
                                    break;
                                }
                                silent_clock::Step::Render { underrun } => {
                                    if underrun {
                                        slipped.fetch_add(1, Ordering::Relaxed);
                                    }
                                    fill(&mut buffer, None);
                                    #[cfg(test)]
                                    {
                                        let cue_pause = Instant::now();
                                        tape.lock().unwrap().extend(&buffer);
                                        clock.pause_for(cue_pause.elapsed());
                                    }
                                    catchup += 1;
                                    if catchup >= silent_clock::MAX_CATCHUP_STEPS {
                                        thread::yield_now();
                                        break;
                                    }
                                }
                            }
                        }
                    }
                });
                Ok(Stream::Silent {
                    _stream: stream,
                    clock_underruns,
                })
            }
            #[cfg(target_os = "linux")]
            Self::Server(server, sink) => {
                let fill = move |output: &mut [f32]| {
                    // What was asked for is a part of the buffer that is empty already.
                    let asked =
                        Duration::from_secs_f64((output.len() / pulse::CHANNELS as usize) as f64 / rate.max(1) as f64);
                    fill(output, Some(pulse::BUFFER.saturating_sub(asked)))
                };
                pulse::play(&server, sink.as_deref(), rate, title, fill).map(Stream::Server)
            }
            #[cfg(all(windows, not(any(test, feature = "lab"))))]
            Self::Alone(choice) => Ok(Stream::Alone { _stream: crate::alone::play(choice, fill) }),
            Self::Device(device, config) => {
                let fill = Arc::new(Mutex::new(fill));
                let build = |device: &cpal::Device, config: cpal::StreamConfig| {
                    let fill = fill.clone();
                    #[cfg(target_os = "windows")]
                    let mut boost = mmcss::Boost::new();
                    device.build_output_stream(
                        config,
                        move |output: &mut [f32], info: &cpal::OutputCallbackInfo| {
                            #[cfg(target_os = "windows")]
                            boost.ensure();
                            if let Ok(mut fill) = fill.lock() {
                                let time = info.timestamp();
                                fill(output, Some(time.playback.duration_since(time.callback)));
                            } else {
                                output.fill(0.);
                            }
                        },
                        on_stream_error(&lost),
                        None,
                    )
                };
                let stream = build(&device, config).or_else(|first| {
                    gravify_log::trouble!("output", "the device does not open: {first} ({:?})", first.kind());
                    let plain = cpal::StreamConfig { buffer_size: cpal::BufferSize::Default, ..config };
                    build(&device, plain).or_else(|second| {
                        let itself = device.id().ok().and_then(|id| cpal::default_host().device_by_id(&id));
                        let third = itself.as_ref().ok_or(second).and_then(|device| build(device, plain));
                        third.map_err(|e| format!("build output stream: {first}; retry: {e} ({:?})", e.kind()))
                    })
                })?;
                stream.play().map_err(|e| format!("play stream: {e}"))?;
                Ok(Stream::Device {
                    _stream: stream,
                    _device: device,
                })
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn one_way_each(list: Vec<(String, String)>) -> Vec<(String, String)> {
    let shared = |id: &str| id.starts_with("alsa:sysdefault:CARD=");
    // Some systems list cards by name and by number. By number is what cpal adds to all of them.
    let direct = |id: &str| {
        id.strip_prefix("alsa:plughw:CARD=")
            .is_some_and(|card| card.starts_with(|c: char| c.is_ascii_digit()))
    };
    let names: HashSet<_> = list
        .iter()
        .filter(|(id, _)| shared(id))
        .map(|(_, name)| name.clone())
        .collect();
    list.into_iter()
        .filter(|(id, name)| shared(id) || direct(id) && !names.contains(name))
        .collect()
}

impl Player {
    /// Stable host ID and user-facing name of each local audio output.
    pub fn outputs() -> Vec<(String, String)> {
        #[cfg(any(test, feature = "lab"))]
        if silent() {
            return ["Headphones", "Speakers"]
                .map(|name| (name.into(), name.into()))
                .to_vec();
        }
        #[cfg(target_os = "linux")]
        if let Some(server) = pulse::connect() {
            return pulse::outputs(&server);
        }
        let host = cpal::default_host();
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        let list = devices
            .filter_map(|d| {
                Some((
                    d.id().ok()?.to_string(),
                    d.description().ok()?.name().to_owned(),
                ))
            })
            .collect();
        #[cfg(target_os = "linux")]
        let list = one_way_each(list);
        list
    }

    /// The id of the output the system uses by default.
    pub fn usual_output() -> Option<String> {
        Some(cpal::default_host().default_output_device()?.id().ok()?.to_string())
    }

    pub fn play_decoder(
        reader: StreamDecoder,
        way: Way,
        duration_ms: u64,
        id: Option<&str>,
        eq: Arc<EqShared>,
        initial_volume: f32,
        title: &str,
    ) -> Result<Self, String> {
        Self::play_on((id, false, false), reader, way, duration_ms, eq, initial_volume, title)
    }

    /// Plays on a device, with `alone` so that no other program can use that device meanwhile, and with `own` through
    /// gravify's own output, where there is one.
    pub fn play_on(
        (id, alone, own): (Option<&str>, bool, bool),
        reader: StreamDecoder,
        way: Way,
        duration_ms: u64,
        eq: Arc<EqShared>,
        initial_volume: f32,
        title: &str,
    ) -> Result<Self, String> {
        let duration_ms = if duration_ms == 0 {
            reader.duration_ms
        } else {
            duration_ms
        };
        let output = Output::find(id, alone, own)?;
        let (out_rate, out_channels) = output.format(reader.rate);
        let out_ch = out_channels.max(1) as usize;
        let device = if id.is_some() { "a chosen device" } else { "the usual device" };
        let whose = if alone { ", for gravify alone" } else if own { ", the second way" } else { "" };
        gravify_log::note!("output", "{device}{whose}: {out_rate} Hz, {out_ch} channels, volume {initial_volume:.2}, way {way:?}");
        let beat = eq.beat.clone();
        let song = Arc::new(Song::new(out_rate, out_ch, duration_ms, reader.gain, way).heard_by(beat.ear()));
        let shared = Arc::new(StreamShared {
            mix: Mutex::new(Mix::new(song.clone(), out_ch)),
            heard: Mutex::new(Heard::default()),
            handovers: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            mixing: AtomicBool::new(false),
            playing: AtomicBool::new(true),
            finished: AtomicBool::new(false),
            volume: AtomicU32::new(amplitude(initial_volume).to_bits()),
            gain: AtomicU32::new(0.0f32.to_bits()),
        });
        #[cfg(test)]
        let name = title.to_owned();
        let sh = shared.clone();
        let told = beat.clone();
        let fade_step = 1.0 / (FADE_SECS * out_rate.max(1) as f32).max(1.0);
        let mut fx = EqRuntime::new(eq, out_rate as f32, out_ch);
        let mut blender = Blender::new(out_rate, out_ch);
        let mut level = amplitude(initial_volume);
        let mut splice = Splice::new(out_ch, out_rate);
        let mut cuts = 0u64;
        let mut handovers = 0u64;
        let mut started_audio = false;
        let lost = Arc::new(AtomicBool::new(false));
        let stream = output.play(out_rate, title, lost.clone(), move |output: &mut [f32], delay| {
            let now = Instant::now();
            #[cfg(test)]
            clicks::wait_for_decoder(&name, &sh, output.len());
            fx.begin_buffer();
            let frames = output.len() / out_ch;
            let playing_now = sh.playing.load(Ordering::Relaxed);
            let mut fade = f32::from_bits(sh.gain.load(Ordering::Relaxed));
            let volume = f32::from_bits(sh.volume.load(Ordering::Relaxed));
            if !playing_now && fade <= 0.0001 {
                sh.gain.store(0f32.to_bits(), Ordering::Relaxed);
                level = volume;
                splice.silence(output);
                return;
            }
            let target = if playing_now { 1.0 } else { 0.0 };
            let wanted = if playing_now {
                frames
            } else {
                frames.min((fade / fade_step).ceil() as usize)
            };
            let Ok(mut mix) = sh.mix.lock() else {
                output.fill(0.);
                return;
            };
            if std::mem::replace(&mut cuts, mix.cuts) != mix.cuts {
                splice.cut();
                fade = 0.;
                started_audio = false;
            }
            let count = mix.fill(&mut output[..wanted * out_ch], &mut blender);
            let (end, speed, finished) = mix.status();
            if count > 0 {
                started_audio = true;
            }
            if playing_now && started_audio && !finished && wanted > 0 && count < wanted * out_ch {
                sh.underruns.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut heard) = sh.heard.try_lock() {
                if count > 0 || end != heard.end {
                    heard.took(end, count / out_ch, now, delay, out_rate);
                    heard.faster = speed - 1.;
                }
                if std::mem::replace(&mut handovers, mix.handovers) != mix.handovers {
                    heard.from = end;
                }
                if count > 0 {
                    told.tell(|| heard.clock(mix.shown().beat, now, count / out_ch, out_rate));
                }
            }
            sh.mixing.store(mix.is_mixing(), Ordering::Release);
            sh.handovers.store(mix.handovers, Ordering::Release);
            if playing_now && finished {
                sh.finished.store(true, Ordering::Relaxed);
            }
            drop(mix);
            for frame in output[..count].chunks_exact_mut(out_ch) {
                fade = if playing_now {
                    (fade + fade_step).min(target)
                } else {
                    (fade - fade_step).max(target)
                };
                level += (volume - level).clamp(-fade_step, fade_step);
                fx.frame(frame, level * fade);
                splice.frame(frame);
            }
            if count < output.len() {
                splice.cut();
                fade = 0.;
                splice.silence(&mut output[count..]);
            }
            sh.gain.store(fade.to_bits(), Ordering::Relaxed);
        })?;
        thread::spawn(move || run_stream_producer(reader, song, out_rate, out_channels));
        Ok(Self {
            stream,
            shared,
            out_rate,
            lost,
            seen_handovers: AtomicU64::new(0),
            beat,
        })
    }

    /// Mixes the start of another song into the end of this one, in the same stream. Replaces a
    /// blend that has not begun. `false` when there is nothing to blend.
    pub fn blend_into(&self, reader: StreamDecoder, way: Way, duration_ms: u64, blend: Blend) -> bool {
        if reader.rate > self.out_rate * 5 / 4 {
            return false;
        }
        let duration_ms = if duration_ms == 0 { reader.duration_ms } else { duration_ms };
        let Ok(mix) = self.shared.mix.lock() else { return false };
        let (song_ms, channels) = (mix.song.duration_ms, mix.channels);
        let pace = mix.song.queue.lock().map_or(1., |q| q.way.speed());
        drop(mix);
        // Whoever chose the moment knew the length, also when the file did not tell it.
        let song_ms = match song_ms {
            0 => blend.leave_ms + (blend.length_ms as f64 * pace).ceil() as u64,
            ms => ms,
        };
        let Some(blend) = blend.fit(song_ms, duration_ms, [pace, way.speed()]) else { return false };
        let frames = |ms: u64| ms * self.out_rate as u64 / 1000;
        let length = frames(blend.length_ms);
        let song = Song::new(self.out_rate, channels, duration_ms, reader.gain, way);
        let song = Arc::new(song.heard_by(self.beat.ear()));
        if let Ok(mut q) = song.queue.lock() {
            q.tempo = Tempo::matched(frames(blend.enter_ms), way.speed(), blend.speed, length, self.out_rate);
            q.generation = 1;
        }
        let phrase = Phrase::new(&blend, self.out_rate, channels, length);
        let next = Next { song: song.clone(), blend, leave: frames(blend.leave_ms), length, at: 0 };
        let Ok(mut mix) = self.shared.mix.lock() else { return false };
        if mix.is_mixing() {
            return false;
        }
        let Ok(mut q) = mix.song.queue.lock() else { return false };
        let old_phrase = std::mem::replace(&mut q.phrase, phrase);
        drop(q);
        let old = mix.next.replace(next);
        drop(mix);
        drop(old_phrase);
        if let Some(old) = old {
            old.song.stop();
        }
        let out_rate = self.out_rate;
        thread::spawn(move || run_stream_producer(reader, song, out_rate, channels as u16));
        true
    }

    /// Lets another song begin right after the last frame of this one, in the same stream. Replaces what was to come.
    pub fn join(&self, reader: StreamDecoder, way: Way, duration_ms: u64) -> bool {
        let duration_ms = if duration_ms == 0 { reader.duration_ms } else { duration_ms };
        let Ok(mut mix) = self.shared.mix.lock() else { return false };
        if mix.is_mixing() {
            return false;
        }
        let channels = mix.channels;
        let song = Song::new(self.out_rate, channels, duration_ms, reader.gain, way);
        let song = Arc::new(song.heard_by(self.beat.ear()));
        let next = Next { song: song.clone(), blend: Blend::default(), leave: 0, length: 0, at: 0 };
        let old = mix.next.replace(next);
        drop(mix);
        if let Some(old) = old {
            old.song.stop();
        }
        let out_rate = self.out_rate;
        thread::spawn(move || run_stream_producer(reader, song, out_rate, channels as u16));
        true
    }

    /// Calls off a blend that has not begun. `false` once both songs are already sounding.
    pub fn drop_next(&self) -> bool {
        let Ok(mut mix) = self.shared.mix.lock() else { return true };
        if mix.handovers != self.seen_handovers.load(Ordering::Relaxed) {
            // The other song has just taken over, and nobody has looked yet.
            return false;
        }
        if let Some(next) = mix.next.take_if(|next| next.at == 0) {
            drop(mix);
            next.song.stop();
            return true;
        }
        !mix.is_mixing()
    }

    /// Both songs of a blend to come have enough to begin with.
    #[cfg(test)]
    fn blend_ready(&self) -> bool {
        let mix = self.shared.mix.lock().unwrap();
        let ready = |song: &Song| song.queue.lock().unwrap().is_ready();
        ready(&mix.song) && mix.next.as_ref().is_some_and(|next| ready(&next.song))
    }

    pub fn is_mixing(&self) -> bool {
        self.shared.mixing.load(Ordering::Acquire)
    }

    pub fn take_handover(&self) -> bool {
        let now = self.shared.handovers.load(Ordering::Acquire);
        self.seen_handovers.swap(now, Ordering::Relaxed) != now
    }

    /// Another key or tempo for the song that is shown. The sound goes over to it without a gap.
    pub fn set_way(&self, way: Way) {
        if let Ok(mix) = self.shared.mix.lock() {
            mix.set_way(way);
        }
    }

    /// `now` for the song that is shown, reached slowly, and `next` for one that is still to come.
    pub fn set_gain(&self, now: f32, next: f32) {
        let Ok(mix) = self.shared.mix.lock() else { return };
        if let Ok(mut q) = mix.shown().queue.lock() {
            q.gain = now;
        }
        if let Some(coming) = mix.next.as_ref().filter(|n| n.at == 0) {
            if let Ok(mut q) = coming.song.queue.lock() {
                (q.gain, q.level) = (next, next);
            }
        }
    }

    /// What the shown song goes to, and what the one to come begins with.
    #[cfg(any(test, feature = "lab"))]
    pub fn gains(&self) -> (f32, Option<f32>) {
        let mix = self.shared.mix.lock().unwrap();
        let now = mix.shown().queue.lock().unwrap().gain;
        let next = mix.next.as_ref().filter(|n| n.at == 0).map(|n| n.song.queue.lock().unwrap().level);
        (now, next)
    }

    pub fn backend(&self) -> &'static str {
        match &self.stream {
            #[cfg(any(test, feature = "lab"))]
            Stream::Silent { .. } => "silent lab output",
            #[cfg(target_os = "linux")]
            Stream::Server(_) => "PulseAudio protocol",
            #[cfg(all(windows, not(any(test, feature = "lab"))))]
            Stream::Alone { .. } => "WASAPI, gravify's own",
            Stream::Device { .. } => cpal::default_host().id().name(),
        }
    }

    pub fn set_volume(&self, slider: f32) {
        self.shared
            .volume
            .store(amplitude(slider).to_bits(), Ordering::Relaxed);
    }

    pub fn underruns(&self) -> u64 {
        let buffer_underruns = self.shared.underruns.load(Ordering::Relaxed);
        let clock_underruns = match &self.stream {
            #[cfg(any(test, feature = "lab"))]
            Stream::Silent { clock_underruns, .. } => clock_underruns.load(Ordering::Relaxed),
            #[cfg(target_os = "linux")]
            Stream::Server(_) => 0,
            #[cfg(all(windows, not(any(test, feature = "lab"))))]
            Stream::Alone { .. } => 0,
            Stream::Device { .. } => 0,
        };
        buffer_underruns.saturating_add(clock_underruns)
    }

    pub fn position_ms(&self) -> u64 {
        let heard = self
            .shared
            .heard
            .lock()
            .map_or_else(|e| **e.get_ref(), |h| *h);
        heard.frame(Instant::now(), self.out_rate) * 1000 / self.out_rate.max(1) as u64
    }

    pub fn total_ms(&self) -> u64 {
        self.shared
            .mix
            .lock()
            .map_or(0, |mix| mix.shown().duration_ms)
    }

    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Ordering::Relaxed)
    }

    pub fn is_lost(&self) -> bool {
        match &self.stream {
            #[cfg(any(test, feature = "lab"))]
            Stream::Silent { .. } => false,
            #[cfg(target_os = "linux")]
            Stream::Server(stream) => stream.is_lost(),
            // It looks for another device by itself.
            #[cfg(all(windows, not(any(test, feature = "lab"))))]
            Stream::Alone { .. } => false,
            Stream::Device { .. } => self.lost.load(Ordering::Relaxed),
        }
    }

    pub fn stream_error(&self) -> Option<String> {
        self.shared
            .mix
            .lock()
            .ok()?
            .shown()
            .queue
            .lock()
            .ok()?
            .error
            .clone()
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    pub fn fade_out(&self, wait: Duration) {
        self.shared.playing.store(false, Ordering::Relaxed);
        let start = Instant::now();
        while start.elapsed() < wait {
            let gain = f32::from_bits(self.shared.gain.load(Ordering::Relaxed));
            if gain <= 0.001 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn seek_ms(&self, ms: u64) -> Result<(), String> {
        let frames = |ms: u64, rate: u32| (ms * rate as u64).div_ceil(1000);
        let mut mix = self
            .shared
            .mix
            .lock()
            .map_err(|_| "audio queue unavailable")?;
        let target = frames(ms, self.out_rate);
        let total = match mix.shown().duration_ms {
            0 => target,
            ms => ms * self.out_rate as u64 / 1000,
        };
        let target = target.min(total);
        mix.seek(target)?;
        self.shared.mixing.store(false, Ordering::Release);
        *self
            .shared
            .heard
            .lock()
            .map_err(|_| "audio position unavailable")? = Heard::new(target);
        self.shared.finished.store(false, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod clicks {
    use super::*;
    use std::collections::HashMap;
    use std::sync::mpsc;

    pub(super) static TAPES: std::sync::LazyLock<Mutex<HashMap<String, Arc<Mutex<Tape>>>>> =
        std::sync::LazyLock::new(Default::default);
    const RATE: u32 = 44_100;
    const TIMEOUT: Duration = Duration::from_secs(60);

    pub(super) fn tape(title: &str) -> Arc<Mutex<Tape>> {
        TAPES
            .lock()
            .unwrap()
            .entry(title.to_owned())
            .or_default()
            .clone()
    }

    #[derive(Default)]
    pub(super) struct Tape {
        left: Vec<f32>,
        cue: Option<Cue>,
        /// The output waits for a decoder that is late, so a slow computer leaves no gaps.
        patient: bool,
        /// The output waits with its first frame until a command is set, so that a slow test thread misses nothing.
        pub(super) held: bool,
        /// The frames where a blend had begun and was over, in turns.
        pub(super) blends: Vec<usize>,
    }

    struct Cue {
        frame: usize,
        from_blend: bool,
        reached: mpsc::Sender<usize>,
        resume: mpsc::Receiver<()>,
    }

    impl Tape {
        pub(super) fn extend(&mut self, buffer: &[f32]) {
            self.left.extend(buffer.iter().step_by(2).copied());
            if let Some(cue) = self.cue.take_if(|cue| {
                if cue.from_blend {
                    self.blends.first().is_some_and(|start| self.left.len() >= start + cue.frame)
                } else {
                    self.left.len() >= cue.frame
                }
            }) {
                let _ = cue.reached.send(self.left.len());
                let _ = cue.resume.recv_timeout(TIMEOUT);
            }
        }
    }

    pub(super) fn wait_for_decoder(title: &str, shared: &StreamShared, samples: usize) {
        let start = Instant::now();
        while tape(title).lock().unwrap().held && start.elapsed() < TIMEOUT {
            thread::sleep(Duration::from_millis(1))
        }
        {
            let tape = tape(title);
            let mut tape = tape.lock().unwrap();
            if shared.mixing.load(Ordering::Acquire) != (tape.blends.len() % 2 == 1) {
                let len = tape.left.len();
                tape.blends.push(len)
            }
            if !tape.patient {
                return;
            }
        }
        let late = || {
            let Ok(mix) = shared.mix.lock() else { return false };
            // The next one begins only when it is ready, which is more than one buffer.
            let next = mix.next.as_ref().filter(|next| next.at == 0).map(|next| &next.song);
            let songs = [Some(&mix.song), mix.next.as_ref().map(|next| &next.song)];
            let late = songs.into_iter().flatten().any(|song| {
                song.queue.lock().is_ok_and(|q| q.samples.len() < samples && !q.eof && !q.stop)
            }) || next.is_some_and(|song| {
                song.queue.lock().is_ok_and(|q| !q.is_ready() && q.error.is_none() && !q.eof && !q.stop)
            });
            late
        };
        while late() && start.elapsed() < TIMEOUT {
            thread::sleep(Duration::from_millis(1))
        }
    }

    /// Before the player is made: its output waits for the decoders, and for the first command.
    pub(super) fn hold(title: &str) {
        let tape = tape(title);
        let mut tape = tape.lock().unwrap();
        (tape.patient, tape.held) = (true, true);
    }

    /// Run a player command between two output buffers, after `ms` of recorded audio.
    /// The callback holds that title's tape until the command returns, so don't read the tape in `command`.
    pub(super) fn after(title: &str, ms: usize, command: impl FnOnce()) -> usize {
        cue_at(title, ms, false, command)
    }

    // Schedule before the transition. A busy test thread can miss most of a
    // short overlap if it polls is_mixing() before starting its delay.
    pub(super) fn after_blend_start(title: &str, ms: usize, command: impl FnOnce()) {
        cue_at(title, ms, true, command);
    }

    fn cue_at(title: &str, ms: usize, from_blend: bool, command: impl FnOnce()) -> usize {
        let (reached, recorded) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        {
            let tape = tape(title);
            let mut tape = tape.lock().unwrap();
            let start = if from_blend { 0 } else { tape.left.len() };
            let frame = start + RATE as usize * ms / 1000;
            tape.cue = Some(Cue { frame, from_blend, reached, resume: paused });
            tape.held = false;
        }
        let frames = recorded.recv_timeout(TIMEOUT).unwrap_or_else(|e| panic!("{title}: no audio callback: {e}"));
        command();
        resume.send(()).expect("audio callback timed out waiting for the command");
        frames
    }

    pub(super) fn heard(title: &str) -> Vec<f32> {
        tape(title).lock().unwrap().left.clone()
    }

    pub fn wav(rate: u32, channels: u16, samples: impl Iterator<Item = f32>) -> StreamDecoder {
        let samples: Vec<u8> = samples
            .flat_map(|x| ((x * 32_767.) as i16).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((samples.len() as u32 + 36).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        wav.extend(channels.to_le_bytes());
        wav.extend([rate, rate * 2 * channels as u32].map(u32::to_le_bytes).concat());
        wav.extend((channels * 2).to_le_bytes());
        wav.extend(b"\x10\0data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        StreamDecoder::open(Box::new(std::io::Cursor::new(wav)), "wav").unwrap()
    }

    fn tone() -> impl Iterator<Item = f32> {
        (0..RATE * 4).map(|n| (n as f32 * std::f32::consts::TAU * 220. / RATE as f32).sin() * 0.9)
    }

    #[test]
    fn nothing_a_listener_does_to_a_song_clicks() {
        nothing_clicks("song", Way::PLAIN);
    }

    #[test]
    fn nothing_a_listener_does_to_a_song_in_another_key_and_tempo_clicks() {
        let tune = |tempo, vinyl| Way::Music(gravify_pitch::Tune { semitones: 2, cents: 0, tempo, vinyl });
        nothing_clicks("a tuned song", tune(1.3, false));
        nothing_clicks("a slow song", tune(0.7, false));
        nothing_clicks("a record", tune(1.05, true));
    }

    fn nothing_clicks(title: &str, way: Way) {
        let player =
            Player::play_decoder(wav(RATE, 1, tone()), way, 0, None, Arc::new(EqShared::new()), 1., title).unwrap();
        after(title, 250, || player.seek_ms(2_003).unwrap());
        after(title, 200, || player.set_volume(0.2));
        after(title, 50, || player.set_volume(1.));
        after(title, 200, || player.pause());
        after(title, 30, || player.seek_ms(1_001).unwrap());
        after(title, 200, || player.set_volume(0.));
        let muted = after(title, 50, || player.resume());
        after(title, 200, || {});
        let heard = heard(title);
        assert!(heard.iter().any(|x| *x > 0.85), "it was loud");
        let jump = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
        assert!(jump < 0.04, "a jump of {jump}");
        let rest = heard[muted..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(rest < 1e-3, "muted while paused, and still {rest} on");
    }

    #[test]
    fn the_beat_is_told_for_the_place_that_is_heard() {
        // A kick twice in a second.
        let kick = |t: f32| (t * std::f32::consts::TAU * 50.).sin() * (-t / 0.1).exp() * 0.8;
        let kicks = || (0..RATE * 12).map(move |n| kick((n % (RATE / 2)) as f32 / RATE as f32));
        let eq = Arc::new(EqShared::new());
        let beat = eq.beat.clone();
        let play = || Player::play_decoder(wav(RATE, 1, kicks()), Way::PLAIN, 0, None, eq.clone(), 1., "beat").unwrap();
        let quiet = play();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(beat.taken(), 0, "nobody asked");
        drop(quiet);
        beat.ask(None);
        let player = play();
        let right = |what: &str| {
            beat.ask(None);
            let position = || player.position_ms() as f64 / 1000.;
            // The position goes on with every buffer and the beat by the clock, so both are looked at after a buffer that
            // was not there at `looked`. A busy computer may have been late since then, and by so much the beat is ahead.
            let (start, mut looked, mut end) = (Instant::now(), Instant::now(), position());
            while position() == end {
                assert!(start.elapsed() < TIMEOUT, "{what}: the output stands still");
                thread::sleep(Duration::from_millis(1));
                let now = Instant::now();
                if position() == end {
                    looked = now;
                }
            }
            end = position();
            let heard = beat.heard().unwrap();
            let late = looked.elapsed().as_secs_f64() * heard.speed;
            let (position, near) = (position(), end - 0.012..position() + late + 0.012);
            assert!(near.contains(&heard.place), "{what}: {} and not in {near:?}", heard.place);
            let next = heard.plan.around(heard.place).1.unwrap_or_else(|| panic!("{what}: no nod after {position}"));
            assert!((next.at * 2. - (next.at * 2.).round()).abs() < 0.03, "{what}: {next:?}");
            heard.speed
        };
        thread::sleep(Duration::from_millis(700));
        assert_eq!(right("as it is"), 1.);
        player.set_way(Way::Music(gravify_pitch::Tune { semitones: 0, cents: 0, tempo: 1.2, vinyl: true }));
        let start = Instant::now();
        while (player.shared.heard.lock().unwrap().faster - 0.2).abs() > 1e-3 && start.elapsed() < TIMEOUT {
            thread::sleep(Duration::from_millis(5));
        }
        assert!((right("faster") - 1.2).abs() < 1e-3);
        player.seek_ms(6_320).unwrap();
        thread::sleep(Duration::from_millis(500));
        right("elsewhere");
    }

    /// The nods are laid over what the output was given, so this holds for whatever lies between the two.
    #[test]
    fn his_nods_are_on_the_kicks_that_are_heard_at_every_key_and_tempo() {
        let ways = [(0, 1., false), (0, 0.85, false), (0, 0.96, false), (0, 1.04, false), (0, 1.2, false)];
        let ways = ways.into_iter().chain([(3, 0.85, false), (-4, 1.2, false), (0, 1.2, true)]);
        thread::scope(|scope| {
            for (n, (semitones, tempo, vinyl)) in ways.enumerate() {
                scope.spawn(move || nods_on_kicks(&format!("nods {n}"), semitones, tempo, vinyl));
            }
        });
    }

    fn nods_on_kicks(title: &str, semitones: i8, tempo: f32, vinyl: bool) {
        // 100 kicks in a minute.
        let kick = |t: f32| (t * std::f32::consts::TAU * 60.).sin() * (-t / 0.06).exp() * 0.8;
        let kicks = (0..RATE * 14).map(|n| kick((n % (RATE * 6 / 10)) as f32 / RATE as f32));
        let eq = Arc::new(EqShared::new());
        let beat = eq.beat.clone();
        beat.ask(None);
        let way = Way::Music(gravify_pitch::Tune { semitones, cents: 0, tempo, vinyl });
        // A gap would move the kicks after it away from the nods that were told before.
        tape(title).lock().unwrap().patient = true;
        let player = Player::play_decoder(wav(RATE, 1, kicks), way, 0, None, eq, 1., title).unwrap();
        let mut nods: Vec<f64> = Vec::new();
        let (start, mut given) = (Instant::now(), 0.);
        // By what was played, because the output of a busy computer is slower than the clock.
        while given < 6. || nods.iter().filter(|t| **t < given - 0.1).count() < 20 {
            assert!(start.elapsed() < TIMEOUT, "{title}: {given} seconds and {} nods", nods.len());
            thread::sleep(Duration::from_millis(120));
            beat.ask(None);
            // How much the output has, and the place in the song where that ends, of the same buffer.
            // The tape first: the output waits for that one, but plays on without telling its place while `heard` is held.
            let tape = tape(title);
            let tape = tape.lock().unwrap();
            let end = player.shared.heard.lock().unwrap().end as f64 / RATE as f64;
            given = tape.left.len() as f64 / RATE as f64;
            drop(tape);
            // On a busy computer the output has not begun yet.
            let Some(told) = beat.heard() else { continue };
            assert!((told.speed - f64::from(tempo)).abs() < 1e-3, "{title}: {}", told.speed);
            if let (true, Some(nod)) = (given > 2., told.plan.around(end).1) {
                nods.push(given + (nod.at - end) / told.speed);
            }
        }
        let sound = tape(title).lock().unwrap().left.clone();
        let part = RATE as usize / 500;
        let loud: Vec<f32> = sound.chunks(part).map(|c| c.iter().fold(0f32, |m, x| m.max(x.abs()))).collect();
        let mut heard: Vec<usize> = Vec::new();
        for i in 40..loud.len() {
            let before = loud[i - 40..i - 5].iter().copied().fold(0f32, f32::max);
            if loud[i] > 0.35 && before < 0.2 && heard.last().is_none_or(|last| i > last + 100) {
                heard.push(i);
            }
        }
        let heard: Vec<f64> = heard.iter().map(|i| (i * part) as f64 / RATE as f64).collect();
        let off = |t: f64| heard.iter().map(|k| t - k).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap() * 1000.;
        let length = sound.len() as f64 / RATE as f64;
        let away: Vec<f64> = nods.iter().filter(|t| **t < length - 0.1).map(|t| off(*t)).collect();
        let mean = away.iter().sum::<f64>() / away.len() as f64;
        let most = away.iter().fold(0f64, |m, a| m.max(a.abs()));
        let what = format!("{semitones:+} at {:.0} %, vinyl {vinyl}", tempo * 100.);
        println!("{what}: {} kicks, {} looks at a nod, {mean:+.0} ms, at most {most:.0}", heard.len(), away.len());
        assert!(heard.len() >= 6 && away.len() >= 20, "{what}: {heard:?} {nods:?}");
        assert!(most <= 40. && mean.abs() < 20., "{what}: {away:?}");
    }

    #[test]
    fn the_position_is_what_is_heard_and_not_what_was_sent() {
        let (start, ms) = (Instant::now(), Duration::from_millis);
        let mut heard = Heard::default();
        heard.took(48 * 80, 48 * 80, start, Some(ms(0)), 48_000);
        for n in 1..50 {
            heard.took(48 * (80 + 10 * n), 480, start + ms(10 * n), Some(ms(70)), 48_000);
            for later in [0, 4, 9] {
                let at = 10 * n + later;
                assert!(heard.frame(start + ms(at), 48_000).abs_diff(48 * at) <= 1, "{at} ms");
            }
        }
        assert_eq!(heard.frame(start + ms(5000), 48_000), 48 * 570);
        heard = Heard::new(48 * 200);
        assert_eq!(heard.frame(start, 48_000), 48 * 200);
        heard.took(48 * 210, 480, start, Some(ms(90)), 48_000);
        assert_eq!(
            [50, 90, 95, 100].map(|t| heard.frame(start + ms(t), 48_000) / 48),
            [200, 200, 205, 210]
        );
        heard = Heard { faster: 1., ..Heard::new(0) };
        heard.took(48 * 400, 480, start, Some(ms(90)), 48_000);
        assert_eq!(
            [0, 50, 100].map(|t| heard.frame(start + ms(t), 48_000) / 48),
            [200, 300, 400]
        );
        heard.took(48 * 5, 480, start + ms(10), Some(ms(90)), 48_000);
        assert_eq!(heard.frame(start + ms(20), 48_000), 48 * 5);
    }

    #[test]
    fn only_errors_that_end_the_stream_count_as_a_lost_device() {
        for (kind, lost) in [
            (cpal::ErrorKind::DeviceNotAvailable, true),
            (cpal::ErrorKind::StreamInvalidated, true),
            (cpal::ErrorKind::HostUnavailable, true),
            (cpal::ErrorKind::DeviceChanged, false),
            (cpal::ErrorKind::RealtimeDenied, false),
            (cpal::ErrorKind::Xrun, false),
        ] {
            let flag = Arc::new(AtomicBool::new(false));
            on_stream_error(&flag)(cpal::Error::new(kind));
            assert_eq!(flag.load(Ordering::Relaxed), lost, "{kind:?}");
        }
    }
}

#[cfg(test)]
mod stream_tests {
    use super::clicks::{after, after_blend_start, heard, hold, tape, wav};
    use super::*;
    use crate::{EqBlend, FilterBlend, VolumeBlend};

    const RATE: u32 = 44_100;

    fn wait(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(60), "waited in vain: {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn start(reader: StreamDecoder) -> Arc<Song> {
        start_at(reader, None)
    }

    fn start_at(reader: StreamDecoder, tempo: Option<Tempo>) -> Arc<Song> {
        let song = Arc::new(Song::new(RATE, 1, reader.duration_ms, reader.gain, Way::PLAIN));
        if let Some(tempo) = tempo {
            let mut q = song.queue.lock().unwrap();
            (q.tempo, q.generation) = (tempo, 1);
        }
        let ours = song.clone();
        thread::spawn(move || run_stream_producer(reader, song, RATE, 1));
        wait("the decoder", || {
            let q = ours.queue.lock().unwrap();
            q.error.is_none() && (q.samples.len() >= q.samples.data.len() / 4 || q.eof && !q.samples.is_empty())
        });
        ours
    }

    fn play(mix: &mut Mix, blender: &mut Blender, frames: usize) -> Vec<f32> {
        let mut out = vec![0.; frames];
        let mut done = 0;
        let start = Instant::now();
        while done < frames {
            assert!(start.elapsed() < Duration::from_secs(10), "the decoder never came");
            match mix.fill(&mut out[done..], blender) {
                0 => thread::sleep(Duration::from_millis(1)),
                n => done += n,
            }
        }
        out
    }

    fn next(song: Arc<Song>, blend: Blend) -> Next {
        let leave = blend.leave_ms * RATE as u64 / 1000;
        let length = blend.length_ms * RATE as u64 / 1000;
        Next { song, blend, leave, length, at: 0 }
    }

    fn blend(volume: VolumeBlend) -> Blend {
        Blend { leave_ms: 1000, enter_ms: 500, length_ms: 600, speed: 1., volume, ..Default::default() }
    }

    /// A transition is changed while the next song waits for its turn: that song goes and comes back.
    #[test]
    fn taking_the_next_song_back_is_not_heard_in_this_one() {
        let title = "taken-back";
        let steady = |x: f32| wav(RATE, 1, (0..RATE * 3).map(move |_| x));
        hold(title);
        let player = Player::play_decoder(steady(0.5), Way::PLAIN, 0, None, Arc::new(EqShared::new()), 1., title).unwrap();
        let volume = crate::mix::VolumeBlend::Linear;
        let blend = |length_ms| Blend { leave_ms: 700, enter_ms: 0, length_ms, speed: 1., volume, ..Default::default() };
        assert!(player.blend_into(steady(-0.5), Way::PLAIN, 0, blend(800)));
        let changed = after(title, 300, || {
            assert!(player.drop_next());
            assert!(player.blend_into(steady(-0.5), Way::PLAIN, 0, blend(300)));
        });
        after(title, 1200, || {});
        assert!(player.take_handover());
        let heard = heard(title);
        let first = heard.iter().position(|x| *x > 0.49).unwrap();
        let left = heard.iter().rposition(|x| *x > 0.49).unwrap();
        assert!(first < changed && left > changed, "{first} {changed} {left}");
        assert!(heard[first..left].iter().all(|x| (*x - 0.5).abs() < 0.02), "the song is not touched before its end");
        // The shorter transition is the one that is heard.
        let length = heard.iter().position(|x| *x < -0.49).unwrap() - left;
        assert!(length < RATE as usize * 400 / 1000, "{length} frames");
    }

    /// The last frame of one song and the first of the next are neighbours, also when the second has another rate.
    #[test]
    fn a_joined_song_begins_right_after_the_last_frame() {
        for rate in [RATE, 48_000] {
            let title = format!("joined {rate}");
            hold(&title);
            let steady = |rate: u32, x: f32| wav(rate, 1, (0..rate).map(move |_| x));
            let player = Player::play_decoder(steady(RATE, 0.5), Way::PLAIN, 0, None, Default::default(), 1., &title).unwrap();
            assert!(player.join(steady(RATE, 0.2), Way::PLAIN, 0));
            assert!(player.join(steady(rate, -0.5), Way::PLAIN, 0), "the later one counts");
            after(&title, 500, || assert!(!player.is_mixing() && !player.take_handover()));
            after(&title, 800, || {
                assert!(!player.drop_next(), "it plays already");
                assert!(player.take_handover() && !player.is_finished() && !player.is_mixing());
            });
            wait("the end of the second song", || player.is_finished());
            // The player is finished as soon as the last block is taken, a moment before the test has it.
            let whole = || heard(&title).iter().filter(|x| **x < -0.4).count() + 50 > RATE as usize;
            wait("the last block", whole);
            let heard = heard(&title);
            let end = heard.iter().rposition(|x| *x > 0.4).unwrap();
            assert!((heard[end], heard[end + 1]) < (0.51, -0.4), "{:?}", &heard[end..end + 3]);
            assert!(heard[end + 1..].iter().all(|x| *x < 0.1));
            let second = heard[end + 1..].iter().filter(|x| **x < -0.4).count();
            assert!(second.abs_diff(RATE as usize) < 50, "all of it: {second}");
        }
    }

    /// Each song keeps its own key and tempo where one follows the other without a pause.
    #[test]
    fn a_joined_song_has_its_own_tempo_from_its_first_moment() {
        let title = "joined faster";
        hold(title);
        let tone = |hz: f32| wav(RATE, 1, (0..RATE).map(move |n| 0.5 * (std::f32::consts::TAU * hz * n as f32 / RATE as f32).sin()));
        let player = Player::play_decoder(tone(440.), Way::PLAIN, 0, None, Default::default(), 1., title).unwrap();
        let faster = Way::Music(gravify_pitch::Tune { tempo: 1.25, ..gravify_pitch::Tune::NEUTRAL });
        after(title, 0, || assert!(player.join(tone(440.), faster, 0)));
        wait("the end of the second song", || player.is_finished());
        let expected = RATE as usize + RATE as usize * 4 / 5;
        let sound = || heard(title).iter().filter(|x| x.abs() > 0.001).count();
        wait("the last block", || sound() + RATE as usize / 50 > expected);
        let heard = heard(title);
        let first = heard.iter().position(|x| x.abs() > 0.001).unwrap();
        let last = heard.iter().rposition(|x| x.abs() > 0.001).unwrap();
        let length = last - first;
        assert!(length.abs_diff(expected) < RATE as usize / 50, "{length} frames instead of {expected}");
        // No hole where the songs meet. The first song fades in, and the end of the last one dies away.
        let quiet = heard[first..last - 1323].chunks(441).skip(2).filter(|c| c.iter().all(|x| x.abs() < 0.1)).count();
        assert_eq!(quiet, 0, "blocks without sound");
    }

    #[test]
    fn the_incoming_song_starts_on_the_right_frame() {
        // Same format, and another rate with other channels.
        for (rate, channels) in [(RATE, 1), (48_000, 2)] {
            let title = format!("impulses {rate}");
            let impulse = |rate: u32, channels: u32, ms: u32| {
                (0..rate * 3 * channels).map(move |n| if n / channels == rate / 1000 * ms { 0.8 } else { 0. })
            };
            // At 44.1 kHz a millisecond is no whole number of frames, so `rate / 1000 * ms` is a bit early.
            let first = wav(RATE, 1, impulse(RATE, 1, 700));
            let player = Player::play_decoder(first, Way::PLAIN, 0, None, Default::default(), 1., &title).unwrap();
            assert!(player.blend_into(wav(rate, channels, impulse(rate, channels as u32, 800)), Way::PLAIN, 0, blend(VolumeBlend::Overlap)));
            wait("the start of the blend", || player.take_handover());
            wait("the end of the blend", || !player.is_mixing());
            let heard = heard(&title);
            let peaks: Vec<usize> = (1..heard.len() - 1)
                .filter(|&n| heard[n] > 0.3 && heard[n] >= heard[n - 1] && heard[n] > heard[n + 1])
                .collect();
            assert_eq!(peaks.len(), 2, "{peaks:?}");
            // 1000 ms - the first impulse, + the second one - 500 ms.
            let second = (rate / 1000 * 800) as f64 * RATE as f64 / rate as f64;
            let expected = 44_100. - (44 * 700) as f64 + second - 22_050.;
            let distance = (peaks[1] - peaks[0]) as f64;
            assert!((distance - expected).abs() <= 1., "{distance} instead of {expected}");
        }
    }

    #[test]
    fn nothing_clicks_during_a_blend() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Then {
            Listen,
            Pause,
            SeekEarly,
            SeekLate,
            EndEarly,
        }
        let play = |volume: VolumeBlend, then: Then| {
            let title = format!("{volume:?} {then:?}");
            let tone = |hz: f32, ms: u32| {
                (0..RATE * ms / 1000).map(move |n| (n as f32 * std::f32::consts::TAU * hz / RATE as f32).sin() * 0.45)
            };
            let first = wav(RATE, 1, tone(220., if then == Then::EndEarly { 1201 } else { 4000 }));
            let second = wav(RATE, 1, tone(330., 3000));
            hold(&title);
            let player = Player::play_decoder(first, Way::PLAIN, 4000, None, Default::default(), 1., &title).unwrap();
            let blend = Blend { eq: EqBlend::BassSwap, filter: FilterBlend::LowPass, ..blend(volume) };
            assert!(player.blend_into(second, Way::PLAIN, 0, blend));
            wait("both songs", || player.blend_ready());
            match then {
                Then::Listen | Then::EndEarly => after_blend_start(&title, 0, || {}),
                Then::Pause => {
                    after_blend_start(&title, 100, || player.pause());
                    after(&title, 250, || {});
                    let at = player.position_ms();
                    after(&title, 50, || {});
                    assert!(player.is_mixing() && player.position_ms() == at, "both wait");
                    player.resume();
                }
                Then::SeekEarly | Then::SeekLate => {
                    let (delay, target) = if then == Then::SeekEarly { (100, 2010) } else { (400, 1510) };
                    after_blend_start(&title, delay, || {
                        assert!(player.is_mixing() && player.take_handover(), "{title}");
                        player.seek_ms(target).unwrap();
                        assert!(!player.is_mixing());
                        assert_eq!((player.total_ms(), player.position_ms()), (3000, target));
                    });
                }
            }
            wait("the end", || !player.is_mixing());
            if matches!(then, Then::Listen | Then::Pause | Then::EndEarly) {
                assert!(player.take_handover() && player.total_ms() == 3000);
            }
            after(&title, 250, || {});
            let heard = heard(&title);
            assert!(heard[heard.len() - 2000..].iter().any(|x| *x > 0.4), "{title}: it goes on");
            let jump = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
            assert!(jump < 0.045, "{title}: a jump of {jump}, and both tones together make steps of 0.036");
        };
        // Each case also runs an output thread and two decoders.
        for batch in VolumeBlend::ALL.chunks(2) {
            thread::scope(|scope| {
                for &volume in batch {
                    for then in [Then::Listen, Then::Pause, Then::SeekEarly, Then::SeekLate, Then::EndEarly] {
                        scope.spawn(move || play(volume, then));
                    }
                }
            });
        }
    }

    #[test]
    fn the_position_in_the_song_is_right_at_another_speed_and_the_old_song_is_freed() {
        // The sound itself tells where it is from.
        let count = |rate: u32, secs: u32| (0..rate * secs).map(|n| (n % 30_000) as f32 / 32_767. + 1e-5);
        for rate in [RATE, 48_000] {
            let first = start(wav(RATE, 1, count(RATE, 3)));
            let old = Arc::downgrade(&first);
            let mut mix = Mix::new(first, 1);
            let mut blender = Blender::new(RATE, 1);
            let song = start_at(wav(rate, 1, count(rate, 20)), Some(Tempo::matched(22_050, 1., 1.05, 22_050, RATE)));
            mix.next = Some(next(song, Blend { length_ms: 500, ..blend(VolumeBlend::Cut) }));
            play(&mut mix, &mut blender, 44_100 + 12_000);
            assert!(mix.is_mixing() && mix.handovers == 1);
            assert!(mix.position().abs_diff(22_050 + 12_600) <= 1);
            for _ in 0..1100 {
                let expected = {
                    let q = mix.shown().queue.lock().unwrap();
                    q.tempo.position(q.played) * rate as f64 / RATE as f64 % 30_000.
                };
                let heard = play(&mut mix, &mut blender, 441)[0] as f64 * 32_767.;
                if expected < 29_998. && expected > 1. {
                    assert!((heard - expected).abs() < 1., "at {heard}, not at {expected}");
                }
            }
            assert!(!mix.is_mixing() && mix.next.is_none());
            // Half a second at 1.05 and eight that come down from there: 0.025 + 0.2 seconds ahead.
            let played = 12_000 + 1100 * 441;
            assert!(mix.position().abs_diff(22_050 + played + RATE as u64 * 225 / 1000) <= 1);
            wait("the old song to be freed", || old.strong_count() == 0);
        }
    }

    /// The sound itself tells where the outgoing song is, and how fast the incoming one goes by.
    #[test]
    fn a_transition_repeats_a_phrase_and_keeps_to_the_beat() {
        let title = "phrase";
        hold(title);
        let count = |n: u32| n as f32 / 200_000.;
        let first = wav(RATE, 1, (0..RATE * 3).map(count));
        let player = Player::play_decoder(first, Way::PLAIN, 0, None, Default::default(), 1., title).unwrap();
        let silence = wav(RATE, 1, (0..RATE * 20).map(|_| 0.));
        let blend = Blend { loop_ms: 100, speed: 1.05, ..blend(VolumeBlend::Overlap) };
        assert!(player.blend_into(silence, Way::PLAIN, 0, blend));
        wait("both songs", || player.blend_ready());
        let mut place = 0;
        after_blend_start(title, 300, || place = player.position_ms());
        assert!(place.abs_diff(500 + 315) <= 12, "{place} ms");
        let from = tape(title).lock().unwrap().blends[0];
        let heard = heard(title);
        let (period, seam) = (RATE as usize / 10, RATE as usize / 250);
        // The blend begins somewhere in this buffer: at the first frame that is not one further than the last.
        let begins = 44_100usize;
        assert!(begins.abs_diff(from) <= 441, "{from}");
        for at in (0..RATE as usize / 5).filter(|at| at % period > seam) {
            let there = heard[begins + at] * 200_000.;
            let wanted = (begins + at % period) as f32;
            assert!((there - wanted).abs() < 12., "{there} instead of {wanted}, {at} frames in");
        }
        drop(player);
    }

    #[test]
    fn sinc_keeps_first_and_last_frames_and_channel_alignment() {
        for (src, dst, inputs, outputs) in [
            (44_100, 48_000, 1, 2),
            (48_000, 44_100, 2, 1),
            (44_100, 48_000, 2, 6),
        ] {
            let frames = src / 4 + 1;
            let input = (0..frames).flat_map(|i| {
                let x = if i == src / 10 { 0.8 } else { 0.2 };
                [x, 0.].into_iter().take(inputs)
            });
            let decoder = wav(src, inputs as u16, input);
            let song = Arc::new(Song::new(dst, outputs, decoder.duration_ms, 1., Way::PLAIN));
            let worker = song.clone();
            let thread =
                thread::spawn(move || run_stream_producer(decoder, worker, dst, outputs as u16));
            wait("resampled tail", || song.queue.lock().unwrap().eof);
            let count = (u64::from(frames) * u64::from(dst)).div_ceil(u64::from(src)) as usize;
            let mut samples = vec![0.; count * outputs];
            {
                let mut q = song.queue.lock().unwrap();
                assert_eq!(q.samples.len(), samples.len());
                q.samples.take(&mut samples);
            }
            song.stop();
            drop(song);
            thread.join().unwrap();
            for (c, tap) in output_taps(inputs, outputs).iter().enumerate() {
                let gain = tap.sample(|sc| if sc == 0 { 1. } else { 0. });
                let lane = samples[c..].iter().step_by(outputs).copied();
                if gain == 0. {
                    assert!(lane.into_iter().all(|x| x == 0.));
                    continue;
                }
                assert!((samples[c] - 0.2 * gain).abs() < 0.001);
                assert!((samples[samples.len() - outputs + c] - 0.2 * gain).abs() < 0.001);
                let peak = lane
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap()
                    .0;
                assert_eq!(peak, dst as usize / 10);
            }
        }
    }

    #[test]
    fn fixed_rate_stream_preserves_duration_and_filters_foldback() {
        let rate = 96_000;
        let frames = rate / 2;
        let tone = (0..frames).map(|n| {
            (std::f64::consts::TAU * 30_000. * f64::from(n) / f64::from(rate)).sin() as f32 * 0.5
        });
        let song = start(wav(rate, 1, tone));
        let mut mix = Mix::new(song.clone(), 1);
        let mut blender = Blender::new(RATE, 1);
        let out = play(&mut mix, &mut blender, RATE as usize / 2);
        wait("the end", || song.queue.lock().unwrap().eof);
        assert!(song.queue.lock().unwrap().samples.is_empty());
        assert!(out[512..out.len() - 512].iter().all(|sample| sample.abs() < 0.001));
    }

    fn tone(hz: f32, secs: u32) -> StreamDecoder {
        let step = std::f32::consts::TAU * hz / RATE as f32;
        wav(RATE, 1, (0..RATE * secs).map(move |n| (n as f32 * step).sin() * 0.5))
    }

    fn pitch(heard: &[f32]) -> f64 {
        let ups: Vec<usize> = (1..heard.len()).filter(|&n| heard[n - 1] < 0. && heard[n] >= 0.).collect();
        (ups.len() - 1) as f64 * RATE as f64 / (ups[ups.len() - 1] - ups[0]) as f64
    }

    fn music(semitones: i8, cents: i8, tempo: f32, vinyl: bool) -> Way {
        Way::Music(gravify_pitch::Tune { semitones, cents, tempo, vinyl })
    }

    /// The quietest and the loudest hundredth of a second.
    fn levels(heard: &[f32]) -> (f32, f32) {
        let peak = |part: &[f32]| part.iter().fold(0f32, |m, x| m.max(x.abs()));
        let peaks = heard.as_chunks::<{ RATE as usize / 100 }>().0.iter().map(|part| peak(part));
        peaks.fold((f32::MAX, 0.), |(low, high), x| (low.min(x), high.max(x)))
    }

    /// The listener chooses another tempo before the decoder has looked at the song, at its start or behind a seek.
    #[test]
    fn a_tempo_that_comes_before_the_decoder_is_counted_too() {
        let fast = music(0, 0, 2., false);
        for seek in [false, true] {
            let song = Arc::new(Song::new(RATE, 1, 20_000, 1., Way::PLAIN));
            let worker = song.clone();
            let decode = move || run_stream_producer(tone(220., 20), worker, RATE, 1);
            if seek {
                thread::spawn(decode);
                wait("the decoder", || song.queue.lock().unwrap().is_ready());
                let mut q = song.queue.lock().unwrap();
                q.cue(5 * RATE as u64);
                q.way = fast;
                song.wake.notify_one();
            } else {
                song.queue.lock().unwrap().way = fast;
                thread::spawn(decode);
            }
            wait("the decoder", || song.queue.lock().unwrap().is_ready());
            let (mut mix, mut blender) = (Mix::new(song.clone(), 1), Blender::new(RATE, 1));
            let turned = (0..200).any(|_| {
                play(&mut mix, &mut blender, 441);
                thread::sleep(Duration::from_millis(2));
                mix.status().1 == 2.
            });
            assert!(turned, "the position does not know the other tempo, after a seek: {seek}");
            let before = mix.position();
            play(&mut mix, &mut blender, RATE as usize / 10);
            assert_eq!(mix.position() - before, RATE as u64 / 5, "after a seek: {seek}");
            song.stop();
        }
    }

    /// The decoder is done just when the output comes to the frame where the other tempo begins.
    #[test]
    fn a_turn_at_the_very_next_frame_leaves_no_gap() {
        for ahead in [0, 1, 441] {
            let song = Arc::new(Song::new(RATE, 1, 10_000, 1., Way::PLAIN));
            {
                let mut q = song.queue.lock().unwrap();
                q.samples.push(&vec![0.5; 4410]);
                q.played = 1000;
                q.turn = Some((1000 + ahead, Tempo::steady(1000 + ahead, 2.)));
            }
            let mut mix = Mix::new(song, 1);
            let mut out = [0.; 882];
            assert_eq!(mix.fill(&mut out, &mut Blender::new(RATE, 1)), 882, "{ahead} frames ahead");
            assert!(out.iter().all(|x| *x == 0.5));
            assert_eq!(mix.position(), 1000 + ahead + (882 - ahead) * 2);
        }
    }

    /// The output takes a block between the look whether there is enough and the turn.
    #[test]
    fn another_tempo_is_not_forgotten_when_the_output_was_faster() {
        let song = Song::new(RATE, 1, 10_000, 1., Way::PLAIN);
        let mut source = Source::new(tone(220., 10), Way::PLAIN, Tempo::steady(0, 1.), RATE, 1);
        let mut chunk = Vec::new();
        source.render(RATE as usize * (TURN_MS + TURN_FADE_MS - 5) / 1000, &mut chunk);
        {
            let mut q = song.queue.lock().unwrap();
            q.samples.push(&chunk);
            q.way = music(0, 0, 2., false);
        }
        source.turn(&song, 0, 1, &mut chunk);
        assert!(song.queue.lock().unwrap().turn.is_none(), "too little is there to go over from");
        chunk.clear();
        while chunk.len() < RATE as usize {
            source.render(RATE as usize - chunk.len(), &mut chunk);
        }
        {
            let mut q = song.queue.lock().unwrap();
            q.samples.push(&chunk);
            assert!(q.turns(source.way, RATE as usize / 2), "it is still to be done");
        }
        source.turn(&song, 0, 1, &mut chunk);
        assert_eq!(song.queue.lock().unwrap().turn.map(|(_, tempo)| tempo.speed(0)), Some(2.));

        // The last moment of a song stays as it is, and the decoder does not try again and again.
        let mut q = song.queue.lock().unwrap();
        q.cue(0);
        (q.eof, q.way) = (true, Way::PLAIN);
        drop(q);
        source.turn(&song, 1, 1, &mut chunk);
        assert!(!song.queue.lock().unwrap().turns(source.way, 0));
    }

    #[test]
    fn a_song_goes_on_in_another_key_and_tempo_from_where_it_is() {
        let song = start(tone(220., 40));
        let mut mix = Mix::new(song.clone(), 1);
        let mut blender = Blender::new(RATE, 1);
        play(&mut mix, &mut blender, RATE as usize);
        let (mut place, mut pace) = (RATE as f64, 1.);
        let vinyl = 220. * 2f64.powf(-3. / 12.) * 0.8;
        for (way, hz) in [
            (music(0, 0, 2., false), 220.),
            (music(0, 40, 2., false), 220. * 2f64.powf(0.4 / 12.)),
            (music(-3, 0, 0.8, true), vinyl),
            (music(4, 0, 0.5, false), 220. * 2f64.powf(4. / 12.)),
            (Way::PLAIN, 220.),
            (Way::Speech(2.), 220.),
            (Way::Speech(0.5), 220.),
            (Way::Speech(1.), 220.),
        ] {
            mix.set_way(way);
            wait("the decoder to turn", || song.queue.lock().unwrap().turn.is_some());
            let (ahead, begins) = {
                let q = song.queue.lock().unwrap();
                let (at, tempo) = q.turn.unwrap();
                ((at - q.played) as usize, tempo.from as f64)
            };
            assert!(ahead <= RATE as usize, "{way:?}: only after {ahead} frames");
            let out = play(&mut mix, &mut blender, ahead + RATE as usize);
            let heard = pitch(&out[ahead + 2205..]);
            assert!((heard / hz - 1.).abs() < 0.012, "{way:?}: {heard} Hz instead of {hz}");
            place += ahead as f64 * pace;
            assert!((begins - place).abs() <= 0.005 * RATE as f64 * way.speed() + 2., "{way:?}: {begins}, not {place}");
            place = begins + RATE as f64 * way.speed();
            pace = way.speed();
            assert!((mix.position() as f64 - place).abs() < 3., "{way:?}: {} instead of {place}", mix.position());
            let (low, high) = levels(&out);
            assert!(low > 0.4 && high < 0.6, "{way:?}: from {low} to {high}");
            let jump = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
            assert!(jump < 0.045, "{way:?}: a jump of {jump}");
        }
        // Another place in the song keeps it.
        mix.set_way(music(2, 0, 1.5, false));
        mix.seek(10 * RATE as u64).unwrap();
        wait("the decoder", || song.queue.lock().unwrap().is_ready());
        let out = play(&mut mix, &mut blender, RATE as usize);
        assert!((mix.position() as f64 / RATE as f64 - 11.5).abs() < 0.001);
        assert!((pitch(&out[2205..]) - 246.94).abs() < 1.5);
        assert!(levels(&out).0 > 0.4, "it is there at once");
        song.stop();
    }

    /// The sound itself tells where it is from: a beat every half a second.
    #[test]
    fn a_song_in_another_tempo_is_where_it_says_it_is() {
        let beats = |rate: u32| {
            wav(rate, 1, (0..rate * 12).map(move |n| {
                let at = n % (rate / 2);
                (at as f32 * 0.3).sin() * 0.8 * (-(at as f32) / (0.01 * rate as f32)).exp()
            }))
        };
        for rate in [RATE, 48_000] {
            for (tempo, vinyl) in [(0.5, false), (0.8, false), (1.25, false), (2., false), (1.25, true)] {
                let song = start(beats(rate));
                let mut mix = Mix::new(song.clone(), 1);
                let mut blender = Blender::new(RATE, 1);
                play(&mut mix, &mut blender, 4410);
                mix.set_way(music(0, 0, tempo, vinyl));
                wait("the decoder to turn", || song.queue.lock().unwrap().turn.is_some());
                let (at, begins) = song.queue.lock().unwrap().turn.unwrap();
                let (ahead, from) = (at as usize - 4410, begins.from as f64);
                play(&mut mix, &mut blender, ahead);
                let out = play(&mut mix, &mut blender, RATE as usize * 3);
                let beat = RATE as f64 / 2.;
                let mut seen = 0;
                for n in 1..(from + out.len() as f64 * tempo as f64) as usize / beat as usize {
                    let expected = (n as f64 * beat - from) / tempo as f64;
                    if expected < 900. || expected > out.len() as f64 - 900. {
                        continue;
                    }
                    let near = &out[expected as usize - 900..expected as usize + 900];
                    let top = near.iter().fold(0f32, |m, x| m.max(x.abs()));
                    let first = near.iter().position(|x| x.abs() > 0.3 * top).unwrap() as f64 - 900.;
                    assert!(top > 0.4 && first.abs() < 0.004 * RATE as f64, "{rate} {tempo}: beat {n} is {first} frames late");
                    seen += 1;
                }
                assert!(seen >= 2);
                song.stop();
            }
        }
    }

    /// A chord pressed against full scale. In another key its waves meet elsewhere and get higher than that.
    #[test]
    fn another_key_does_not_push_a_loud_song_past_full_scale() {
        for (gain, most) in [(1., 1.), (0.5, 2.)] {
            let chord = (0..RATE * 4).map(|n| {
                let turn = std::f32::consts::TAU * n as f32 / RATE as f32;
                let sum: f32 = [82.4, 164.8, 247., 392., 659., 988.].iter().map(|hz| (turn * hz).sin()).sum();
                sum.clamp(-1., 1.)
            });
            let song = Arc::new(Song::new(RATE, 1, 4000, gain, music(2, 0, 1., false)));
            let (worker, reader) = (song.clone(), wav(RATE, 1, chord));
            thread::spawn(move || run_stream_producer(reader, worker, RATE, 1));
            wait("the decoder", || song.queue.lock().unwrap().is_ready());
            let q = song.queue.lock().unwrap();
            let mut made = Vec::new();
            q.samples.copy(0, q.samples.len(), &mut made);
            let peak = made.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.9 && peak <= most * 1.0001, "{peak} with a gain of {gain}");
            drop(q);
            song.stop();
        }
    }

    #[test]
    fn a_tuned_song_ends_when_it_is_over() {
        for tempo in [0.5, 1.3, 2.] {
            let song = Arc::new(Song::new(RATE, 1, 3000, 1., music(3, 0, tempo, false)));
            let worker = song.clone();
            thread::spawn(move || run_stream_producer(tone(220., 3), worker, RATE, 1));
            let mut mix = Mix::new(song.clone(), 1);
            let mut blender = Blender::new(RATE, 1);
            let mut frames = 0;
            wait("the end", || {
                let mut out = [0.; 4410];
                frames += mix.fill(&mut out, &mut blender);
                mix.status().2
            });
            assert!((frames as f64 - 3. * RATE as f64 / tempo as f64).abs() < 3., "{tempo}: {frames} frames");
            assert!(mix.position().abs_diff(3 * RATE as u64) < 5, "{tempo}: {}", mix.position());
            song.stop();
        }
    }

    /// Each of two songs keeps what was chosen for it, also while both sound.
    #[test]
    fn two_songs_with_settings_of_their_own_blend() {
        for (leave_ms, first, second) in [
            (1000, music(0, 0, 2., false), music(5, 0, 0.5, false)),
            (1001, music(0, 0, 0.5, true), Way::PLAIN),
            (1003, Way::PLAIN, music(0, 0, 2., true)),
        ] {
            let song = Arc::new(Song::new(RATE, 1, 6000, 1., first));
            let worker = song.clone();
            thread::spawn(move || run_stream_producer(tone(220., 6), worker, RATE, 1));
            let coming = Arc::new(Song::new(RATE, 1, 20_000, 1., second));
            {
                let mut q = coming.queue.lock().unwrap();
                q.tempo = Tempo::matched(22_050, second.speed(), 1.05, 22_050, RATE);
                q.generation = 1;
            }
            let worker = coming.clone();
            thread::spawn(move || run_stream_producer(tone(330., 20), worker, RATE, 1));
            wait("both", || song.queue.lock().unwrap().is_ready() && coming.queue.lock().unwrap().is_ready());
            let mut mix = Mix::new(song.clone(), 1);
            let blend = Blend { leave_ms, length_ms: 500, ..blend(VolumeBlend::Cut) };
            mix.next = Some(next(coming.clone(), blend));
            let leave = leave_ms as f64 * RATE as f64 / 1000. / first.speed();
            let mut blender = Blender::new(RATE, 1);
            let before = play(&mut mix, &mut blender, leave as usize - 10);
            assert!(!mix.is_mixing());
            play(&mut mix, &mut blender, 20);
            assert!(mix.is_mixing() && mix.handovers == 1, "the place to begin was missed at {leave_ms} ms");
            play(&mut mix, &mut blender, 22_050);
            assert!(!mix.is_mixing());
            let both = 22_050 + 20 - (leave.ceil() as u64 - (leave as u64 - 10));
            let place = Tempo::matched(22_050, second.speed(), 1.05, 22_050, RATE).position(both);
            assert!((mix.position() as f64 - place).abs() < 3., "{} instead of {place}", mix.position());
            let after = play(&mut mix, &mut blender, RATE as usize * 9);
            let own = |way: Way| match way {
                Way::Music(tune) => tune.pitch_ratio(),
                Way::Speech(_) => 1.,
            };
            assert!((pitch(&before[2205..]) / 220. / own(first) - 1.).abs() < 0.01);
            assert!((pitch(&after[RATE as usize * 8..]) / 330. / own(second) - 1.).abs() < 0.01);
            coming.stop();
        }
    }

    #[test]
    fn a_change_in_the_middle_of_a_transition_goes_to_the_song_that_comes() {
        let songs = [start(tone(220., 6)), start(tone(330., 20))];
        let [first, second] = songs.clone();
        let mut mix = Mix::new(first.clone(), 1);
        mix.next = Some(next(second.clone(), blend(VolumeBlend::Smooth)));
        let mut blender = Blender::new(RATE, 1);
        play(&mut mix, &mut blender, 44_100 + 4410);
        assert!(mix.is_mixing());
        mix.set_way(music(0, 0, 1.5, false));
        wait("the decoder to turn", || second.queue.lock().unwrap().turn.is_some());
        play(&mut mix, &mut blender, RATE as usize);
        assert!(!mix.is_mixing() && first.queue.lock().unwrap().way == Way::PLAIN);
        let out = play(&mut mix, &mut blender, RATE as usize);
        assert!((pitch(&out) - 330.).abs() < 2. && mix.status().1 == 1.5);
        second.stop();
    }

    #[test]
    fn turning_the_knobs_does_not_click_or_stop_the_sound() {
        let title = "knobs";
        hold(title);
        let player =
            Player::play_decoder(tone(220., 20), Way::PLAIN, 0, None, Arc::new(EqShared::new()), 1., title).unwrap();
        after(title, 300, || {});
        for n in 0..40 {
            after(title, 20, || player.set_way(music(-(n % 5) as i8, n as i8, 1. - n as f32 / 100., n % 7 == 0)));
        }
        after(title, 100, || player.pause());
        after(title, 200, || player.set_way(music(-2, 0, 0.7, false)));
        let paused = player.position_ms();
        after(title, 100, || player.set_way(music(-1, 0, 1.2, false)));
        assert_eq!(player.position_ms(), paused);
        after(title, 50, || player.resume());
        // What was decoded before is played until the decoder has turned, which takes longer on a busy computer.
        wait("the last setting", || (player.shared.heard.lock().unwrap().faster - 0.2).abs() < 1e-3);
        after(title, 700, || {});
        let heard = heard(title);
        let jump = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
        assert!(jump < 0.03, "a jump of {jump}");
        let (low, high) = levels(&heard[RATE as usize * 3 / 10..RATE as usize * 11 / 10]);
        // Two tones up to 4.4 semitones apart are out of step at both ends of a fade, wherever it begins.
        assert!(low > 0.33 && high < 0.56, "from {low} to {high}");
        let last = pitch(&heard[heard.len() - 8820..]);
        assert!((last - 220. * 2f64.powf(-1. / 12.)).abs() < 3., "the last setting counts: {last}");
        // Not `underruns()`, which also counts when a busy computer lets the silent output itself run late.
        assert_eq!(player.shared.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn every_song_has_a_level_of_its_own_also_while_two_of_them_sound() {
        let flat = |level: f32| wav(RATE, 1, (0..RATE * 6).map(move |_| level));
        let first = start(flat(0.5));
        let second = start(flat(0.1));
        for (song, gain) in [(&first, 0.4), (&second, 2.)] {
            let mut q = song.queue.lock().unwrap();
            (q.gain, q.level) = (gain, gain);
        }
        let blend = Blend {
            leave_ms: 1000,
            enter_ms: 0,
            length_ms: 500,
            speed: 1.,
            volume: VolumeBlend::Linear,
            ..Default::default()
        };
        let mut mix = Mix::new(first, 1);
        mix.next = Some(next(second, blend));
        let mut blender = Blender::new(RATE, 1);
        // Both come out at 0.2, and so does what they make together.
        let heard = play(&mut mix, &mut blender, 44_100 + 22_050 + 4410);
        assert!(mix.handovers == 1 && mix.next.is_none());
        assert!(
            heard.iter().all(|x| (x - 0.2).abs() < 1e-3),
            "{:?}",
            heard.iter().find(|x| (*x - 0.2).abs() >= 1e-3)
        );
        // A change comes slowly, and stays.
        mix.song.queue.lock().unwrap().gain = 1.;
        let heard = play(&mut mix, &mut blender, 66_150);
        let step = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
        assert!(step < 1e-5 && heard[4410] > 0.18, "{step}");
        assert!((heard[66_149] - 0.1).abs() < 1e-3, "{}", heard[66_149]);
        mix.song.stop();
    }

    #[test]
    fn a_seek_drops_one_song_and_a_place_that_was_missed_starts_none() {
        let silence = || wav(RATE, 1, (0..RATE * 4).map(|_| 0.));
        let blend = Blend { leave_ms: 1000, enter_ms: 0, length_ms: 500, speed: 1., ..Default::default() };
        let mut blender = Blender::new(RATE, 1);
        for (played, stays) in [(44_200, 1), (44_100 + 11_100, 1)] {
            let songs = [start(silence()), start(silence())];
            let weak = songs.each_ref().map(Arc::downgrade);
            let [first, second] = songs;
            let mut mix = Mix::new(first, 1);
            mix.next = Some(next(second, blend));
            play(&mut mix, &mut blender, played);
            assert!(mix.is_mixing());
            mix.seek(60_000).unwrap();
            assert!(mix.next.is_none() && mix.position() == 60_000);
            assert!(std::ptr::eq(weak[stays].as_ptr(), &*mix.song));
            wait("the other song to be freed", || weak[1 - stays].strong_count() == 0);
            mix.song.stop();
        }
        // Behind the place, and with a decoder that brings nothing.
        let mut mix = Mix::new(start(silence()), 1);
        mix.next = Some(next(start(silence()), blend));
        mix.seek(44_110).unwrap();
        play(&mut mix, &mut blender, 30_000);
        assert!(!mix.is_mixing() && mix.position() == 74_110);
        mix.seek(40_000).unwrap();
        mix.next = Some(next(Arc::new(Song::new(RATE, 1, 4000, 0., Way::PLAIN)), blend));
        play(&mut mix, &mut blender, 30_000);
        assert!(!mix.is_mixing() && mix.handovers == 0 && mix.position() == 70_000);
    }
}

#[test]
fn the_slider_goes_down_like_the_one_of_spotify() {
    assert_eq!((amplitude(0.), amplitude(1.), amplitude(9.)), (0., 1., 1.));
    assert!((amplitude(0.2) - 0.01).abs() < 1e-6 && (amplitude(0.6) - 0.1).abs() < 1e-6);
}

#[test]
fn a_cut_in_the_sound_does_not_click() {
    let tone = |n: usize| (n as f32 * std::f32::consts::TAU * 220. / 44_100.).cos();
    let mut splice = Splice::new(1, 44_100);
    let mut heard = Vec::new();
    let mut play = |splice: &mut Splice, x: f32| {
        let mut frame = [x];
        splice.frame(&mut frame);
        heard.push(frame[0])
    };
    (0..801).for_each(|n| play(&mut splice, tone(n)));
    splice.cut();
    (0..400).for_each(|_| play(&mut splice, 0.));
    splice.cut();
    let step = 1. / (FADE_SECS * 44_100.);
    (0..8000).for_each(|n| play(&mut splice, tone(n + 57) * (n as f32 * step).min(1.)));
    let jump = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
    assert!(jump < 0.04, "a jump of {jump}");
    assert!(heard.iter().all(|x| x.abs() <= 1.));
    assert_eq!(*heard.last().unwrap(), tone(8056));
}

#[cfg(test)]
mod channel_tests {
    use super::*;

    #[test]
    fn stereo_spreads_over_surround_without_reaching_the_subwoofer() {
        let sample = |taps: &[Tap], i: usize| taps[i].sample(|c| [0.8f32, -0.2][c]);
        let taps = output_taps(2, 8);
        assert_eq!(taps.len(), 8);
        for (i, want) in [
            (0, 0.8),
            (1, -0.2),
            (2, 0.3),
            (3, 0.0),
            (4, 0.8 * std::f32::consts::FRAC_1_SQRT_2),
            (5, -0.2 * std::f32::consts::FRAC_1_SQRT_2),
            (6, 0.8 * std::f32::consts::FRAC_1_SQRT_2),
            (7, -0.2 * std::f32::consts::FRAC_1_SQRT_2),
        ] {
            assert!((sample(&taps, i) - want).abs() < 1e-6, "{i}");
        }
        let mono = output_taps(2, 1);
        assert!((mono[0].sample(|c| [0.8f32, -0.2][c]) - 0.3).abs() < 1e-6);
        let stereo = output_taps(1, 2);
        assert_eq!([0, 1].map(|i| stereo[i].sample(|_| 0.5)), [0.5, 0.5]);
    }
}

#[cfg(test)]
mod ring_tests {
    use super::*;

    #[test]
    fn sample_ring_wraps_without_losing_order() {
        let mut ring = SampleRing::with_capacity(5);
        ring.push(&[1., 2., 3.]);
        let mut out = [0.; 2];
        assert_eq!(ring.take(&mut out), 2);
        assert_eq!(out, [1., 2.]);
        ring.push(&[4., 5., 6., 7.]);
        let mut rest = [0.; 8];
        assert_eq!(ring.take(&mut rest), 5);
        assert_eq!(&rest[..5], &[3., 4., 5., 6., 7.]);
        assert!(ring.is_empty());
        ring.push(&[8., 9., 10., 11., 12., 13.]);
        assert_eq!(ring.len(), 5);
        assert_eq!(ring.take(&mut rest), 5);
        assert_eq!(&rest[..5], &[8., 9., 10., 11., 12.]);
    }

    #[test]
    fn silent_clock_keeps_real_time_over_minutes_and_counts_bounded_slips() {
        let rate = 44_100u32;
        let chunk = (rate / 100) as u64;
        let origin = Instant::now();
        let mut clock = silent_clock::SilentClock::new(origin, rate, chunk);

        let mut now = origin;
        let end = origin + Duration::from_secs(300);
        let mut rendered_chunks = 0u64;
        let mut underruns = 0u64;
        while now < end {
            match clock.step(now) {
                silent_clock::Step::Render { underrun } => {
                    rendered_chunks += 1;
                    underruns += u64::from(underrun);
                }
                silent_clock::Step::Wait(wait) => {
                    now += wait + Duration::from_micros(2300);
                }
            }
        }
        assert_eq!(underruns, 0);
        let rendered_ms = rendered_chunks * chunk * 1000 / u64::from(rate);
        let wall_ms = now.duration_since(origin).as_millis() as u64;
        assert!(rendered_ms.abs_diff(wall_ms) <= 15);

        now += Duration::from_millis(35);
        let mut caught_up = 0u64;
        while let silent_clock::Step::Render { underrun } = clock.step(now) {
            assert!(!underrun);
            caught_up += 1;
        }
        assert!((3..=4).contains(&caught_up));

        now += Duration::from_millis(750);
        assert_eq!(
            clock.step(now),
            silent_clock::Step::Render { underrun: true }
        );
        assert!(matches!(clock.step(now), silent_clock::Step::Wait(_)));
    }

    #[test]
    fn stream_counts_buffer_underruns_when_decoder_stalls() {
        let rate = 44_100u32;
        let channels = 2u16;
        let total_frames = rate as usize * 2;
        let pcm: Vec<u8> = (0..total_frames * channels as usize)
            .flat_map(|i| {
                let sample = ((i as f32 * 0.01).sin() * 12_000.0) as i16;
                sample.to_le_bytes()
            })
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((pcm.len() as u32 + 36).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        wav.extend(channels.to_le_bytes());
        wav.extend([rate, rate * 2 * u32::from(channels)].map(u32::to_le_bytes).concat());
        wav.extend((channels * 2).to_le_bytes());
        wav.extend(b"\x10\0data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);

        let initial = (crate::growing::START_BYTES as usize + 8_192).min(wav.len() / 2);
        let audio = crate::GrowingAudio::in_memory();
        audio.push(&wav[..initial]).unwrap();
        let decoder = StreamDecoder::open(
            Box::new(crate::growing::GrowingReader::new(&audio)),
            "wav",
        )
        .expect("open growing wav");

        let player = Player::play_decoder(
            decoder,
            Way::PLAIN,
            2_000,
            None,
            Arc::new(EqShared::new()),
            1.0,
            "stalled-growing-wav",
        )
        .expect("play");

        let started = Instant::now();
        while player.underruns() == 0 {
            assert!(started.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(20));
        }
        assert!(player.underruns() > 0);
        audio.finish();
        drop(player);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn alsa_devices_are_listed_once() {
        let (mic, screen) = ("fifine Microphone, USB Audio", "HDA ATI HDMI, PL2445H");
        let list = [
            (
                "alsa:null",
                "Discard all samples (playback) or generate zero samples (capture)",
            ),
            ("alsa:default", "Default ALSA Output"),
            ("alsa:plughw:CARD=HDMI,DEV=10", screen),
            ("alsa:sysdefault:CARD=Microphone", mic),
            ("alsa:front:CARD=Microphone,DEV=0", mic),
            ("alsa:surround51:CARD=Microphone,DEV=0", mic),
            ("alsa:hdmi:CARD=HDMI,DEV=4", screen),
            ("alsa:hw:CARD=0,DEV=0", mic),
            ("alsa:plughw:CARD=0,DEV=0", mic),
            ("alsa:plughw:CARD=2,DEV=10", screen),
            ("alsa:plughw:CARD=2,DEV=11", screen),
        ];
        let list = list
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .to_vec();
        let ids: Vec<_> = one_way_each(list).into_iter().map(|(id, _)| id).collect();
        assert_eq!(
            ids,
            [
                "alsa:sysdefault:CARD=Microphone",
                "alsa:plughw:CARD=2,DEV=10",
                "alsa:plughw:CARD=2,DEV=11",
            ]
        );
    }
}
