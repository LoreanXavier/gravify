//! The tempo and the key of a whole song, and how loud it is from place to place. For songs nobody else knows anything
//! about. How it works and how often it is right: `docs/spec/key-and-tempo.md`.

mod fft;
mod pulse;
#[cfg(test)]
mod tests;
mod tones;
mod weights;

use pulse::Pulse;
use tones::Tones;

/// Steps in a second in [`Song::bands`].
pub const BANDS_A_SECOND: u32 = 50;
/// Where the deep band ends and where the high one begins, in Hz.
const EDGES: [f64; 2] = [200.0, 2500.0];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    /// Beats in a minute. `None` without a beat.
    pub bpm: Option<f64>,
    /// The root, 0 for C to 11 for B, and whether it is minor. `None` when it is not clear.
    pub key: Option<(u8, bool)>,
    /// The key that it may be in when `key` is not clear. One of four is wrong.
    pub key_guess: Option<(u8, bool)>,
    /// How loud the deep, the middle and the high tones are, [`BANDS_A_SECOND`] times.
    pub bands: Vec<[u8; 3]>,
}

/// Halves the rate. What does not fit into it any more is taken away first.
#[derive(Default)]
struct Half {
    last: Vec<f32>,
}

/// Every second of the others is 0, and in the middle stands a half.
const HALF: [f32; 6] = [0.311_1, -0.086_2, 0.035_1, -0.013_2, 0.003_7, -0.000_5];

impl Half {
    fn run(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        const REACH: usize = 2 * HALF.len() - 1;
        if self.last.is_empty() {
            self.last.resize(REACH, 0.0);
        }
        self.last.extend_from_slice(sound);
        let mut at = 0;
        while at + 2 * REACH < self.last.len() {
            let around: &[f32; 2 * REACH + 1] = self.last[at..].first_chunk().expect("looked at above");
            let sides = HALF.iter().enumerate();
            let sides = sides.map(|(i, by)| by * (around[REACH - 1 - 2 * i] + around[REACH + 1 + 2 * i]));
            out.push(0.5 * around[REACH] + sides.sum::<f32>());
            at += 2;
        }
        self.last.drain(..at);
    }
}

/// Listens to a song from its first to its last frame.
pub struct Listener {
    channels: usize,
    /// Each halves the rate once more, first for the beat, then for the tones.
    halves: [Vec<Half>; 2],
    sound: [Vec<f32>; 2],
    waves: Waves,
    pulse: Pulse,
    tones: Tones,
}

impl Listener {
    pub fn new(rate: u32, channels: usize) -> Self {
        let mut rate = f64::from(rate.max(8000));
        let mut halves = |most: f64| {
            let mut halves = Vec::new();
            while rate >= most {
                rate /= 2.0;
                halves.push(Half::default());
            }
            (halves, rate)
        };
        let ((first, high), (second, low)) = (halves(40_000.0), halves(8_500.0));
        Self {
            channels: channels.max(1),
            halves: [first, second],
            sound: Default::default(),
            waves: Waves::new(high),
            pulse: Pulse::new(high),
            tones: Tones::new(low),
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        let by = 1.0 / self.channels as f32;
        let clean = |x: f32| if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 };
        let [sound, other] = &mut self.sound;
        sound.clear();
        match self.channels {
            2 => sound.extend(samples.as_chunks::<2>().0.iter().map(|f| clean(0.5 * (f[0] + f[1])))),
            n => sound.extend(samples.chunks_exact(n).map(|f| clean(f.iter().sum::<f32>() * by))),
        }
        let mut thinner = |halves: &mut [Half], sound: &mut Vec<f32>| {
            for half in halves {
                other.clear();
                half.run(sound, other);
                std::mem::swap(sound, other);
            }
        };
        thinner(&mut self.halves[0], sound);
        self.waves.push(sound);
        self.pulse.push(sound);
        thinner(&mut self.halves[1], sound);
        self.tones.push(sound);
    }

    pub fn finish(self) -> Song {
        let [key, key_guess] = self.tones.key();
        Song { bpm: self.pulse.bpm(), key, key_guess, bands: self.waves.bands }
    }
}

/// How loud three bands are, in steps.
struct Waves {
    rate: f64,
    by: [f32; 2],
    kept: [[f32; 2]; 2],
    /// Of the step that is not over: how many samples, and until which one it lasts.
    sums: [f32; 3],
    count: u32,
    taken: u64,
    ends: u64,
    bands: Vec<[u8; 3]>,
}

impl Waves {
    fn new(rate: f64) -> Self {
        let by = EDGES.map(|hz| (1.0 - (-std::f64::consts::TAU * hz / rate).exp()) as f32);
        let ends = (rate / f64::from(BANDS_A_SECOND)) as u64;
        Self { rate, by, kept: Default::default(), sums: [0.0; 3], count: 0, taken: 0, ends, bands: Vec::new() }
    }

    fn push(&mut self, sound: &[f32]) {
        for x in sound {
            for (kept, by) in self.kept.iter_mut().zip(self.by) {
                kept[0] += (x + 1e-9 - kept[0]) * by;
                kept[1] += (kept[0] - kept[1]) * by;
            }
            let [low, mid] = self.kept.map(|kept| kept[1]);
            for (sum, x) in self.sums.iter_mut().zip([low, mid - low, x - mid]) {
                *sum += x * x;
            }
            self.count += 1;
            self.taken += 1;
            if self.taken >= self.ends {
                let count = self.count as f32;
                self.bands.push(self.sums.map(|sum| ((sum / count).sqrt() * 420.0).round().min(255.0) as u8));
                (self.sums, self.count) = ([0.0; 3], 0);
                let next = (self.bands.len() + 1) as f64;
                self.ends = (next * self.rate / f64::from(BANDS_A_SECOND)) as u64;
            }
        }
    }
}
