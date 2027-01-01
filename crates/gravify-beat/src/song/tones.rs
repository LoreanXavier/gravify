//! The key of a whole song.

use super::fft::Two;
use super::weights::KEY;

const SIZE: usize = 4096;
const HOP: usize = 1024;
/// The lowest tone, an E of 41 Hz, and how many semitones follow.
const LOWEST: f32 = 41.203_4;
const TONES: usize = 67;
/// Parts of a semitone.
const FINE: usize = 10;
/// So many looks belong to one part of the song, about five seconds.
const PART: usize = 26;
/// How much is heard of steady tones at each look, in the middle of a song. Music has 0.6 to 4, speech up to 0.42.
const TONAL: f32 = 0.5;
/// The part of all belief that a key needs. A wrong key is worse than none: at this limit 87 % are right, and more belief
/// does not help.
const SURE: f32 = 0.85;
/// From here on it is worth a guess that says so. Between the two 75 % are right.
const LIKELY: f32 = 0.55;

pub(super) struct Tones {
    rate: f64,
    fft: Two,
    sound: Vec<f32>,
    energy: [Vec<f32>; 2],
    looks: usize,
    /// How much of each pitch was heard in each part.
    parts: Vec<Vec<f32>>,
    /// Bins that are looked at.
    bins: std::ops::Range<usize>,
}

impl Tones {
    pub fn new(rate: f64) -> Self {
        let bin = |hz: f64| (hz / rate * SIZE as f64) as usize;
        let highest = f64::from(LOWEST) * 2f64.powf(TONES as f64 / 12.0);
        Self {
            rate,
            fft: Two::new(SIZE),
            sound: Vec::new(),
            energy: Default::default(),
            looks: 0,
            parts: Vec::new(),
            bins: bin(40.0)..bin(highest).min(SIZE / 2 - 10),
        }
    }

    pub fn push(&mut self, sound: &[f32]) {
        self.sound.extend_from_slice(sound);
        let mut at = 0;
        while at + HOP + SIZE <= self.sound.len() {
            self.fft.run([&self.sound[at..], &self.sound[at + HOP..]], &mut self.energy);
            for i in 0..2 {
                self.look(i);
            }
            at += 2 * HOP;
        }
        self.sound.drain(..at);
    }

    fn look(&mut self, which: usize) {
        if self.looks.is_multiple_of(PART) {
            self.parts.push(vec![0.0; TONES * FINE]);
        }
        self.looks += 1;
        let Some(part) = self.parts.last_mut() else { return };
        let energy = &self.energy[which];
        let all: f32 = energy[self.bins.clone()].iter().sum();
        if all < 1e-9 {
            return;
        }
        // Loud places count more, but not as much more as they are louder.
        let by = all.powf(0.1) / all.powf(0.25);
        const AROUND: usize = 9;
        let mut near: f32 = energy[self.bins.start - AROUND..self.bins.start + AROUND].iter().sum();
        for k in self.bins.clone() {
            near += energy[k + AROUND] - energy[k - AROUND];
            let e = energy[k];
            if e <= energy[k - 1] || e < energy[k + 1] {
                continue;
            }
            // A tone stands out from what is around it, noise does not.
            let pure = (e * 2.0 * AROUND as f32 / near.max(1e-20) - 2.0) / 4.0;
            if pure <= 0.0 {
                continue;
            }
            let [a, b, c] = [energy[k - 1], e, energy[k + 1]].map(|e| (e + 1e-20).ln());
            let off = 0.5 * (a - c) / (a - 2.0 * b + c);
            let hz = (k as f32 + off) * (self.rate / SIZE as f64) as f32;
            let place = 12.0 * (hz / LOWEST).log2() * FINE as f32;
            if place >= 0.0 {
                if let Some(sum) = part.get_mut(place as usize) {
                    *sum += e.powf(0.25) * pure.min(1.0) * by;
                }
            }
        }
    }

    /// How many semitones the song is off, -0.5 to 0.5.
    fn off(&self) -> f32 {
        let (mut x, mut y) = (0.0, 0.0);
        for part in &self.parts {
            // The deepest tones are not known that exactly.
            for (i, v) in part.iter().enumerate().skip(17 * FINE) {
                let turn = std::f32::consts::TAU * ((i % FINE) as f32 + 0.5) / FINE as f32;
                x += v * turn.cos();
                y += v * turn.sin();
            }
        }
        y.atan2(x) / std::f32::consts::TAU
    }

    /// Deep, middle and high tones from C to B, for each part.
    fn chroma(&self) -> Vec<[[f32; 12]; 3]> {
        let off = self.off();
        let one = |part: &Vec<f32>| {
            let mut out = [[0.0; 12]; 3];
            for (i, v) in part.iter().enumerate() {
                let place = (i as f32 + 0.5) / FINE as f32 - off;
                let near = place.round().max(0.0);
                let height = near as usize;
                let register = if height < 24 {
                    0
                } else if height < 48 {
                    1
                } else {
                    2
                };
                // The lowest one is an E.
                out[register][(height + 4) % 12] += v * (1.0 - 2.0 * (place - near).abs()).max(0.0);
            }
            out
        };
        self.parts.iter().map(one).collect()
    }

    /// The one key of the song, or the one that it is in for most of the time, and beside it the one that it may be in
    /// when that is not clear. Never both.
    pub fn key(&self) -> [Option<(u8, bool)>; 2] {
        match self.likeliest() {
            Some((key, belief)) if belief > SURE => [Some(key), None],
            Some((key, belief)) if belief > LIKELY => [None, Some(key)],
            _ => [None, None],
        }
    }

    /// The key that fits best, and how much belief it has, up to 1. `None` for what is no music.
    pub(super) fn likeliest(&self) -> Option<((u8, bool), f32)> {
        // A voice that speaks has hardly a tone that stays where it is.
        let mut steady: Vec<f32> = self.parts.iter().map(|part| part.iter().sum::<f32>() / PART as f32).collect();
        let middle = steady.len() / 2;
        if steady.is_empty() || *steady.select_nth_unstable_by(middle, f32::total_cmp).1 < TONAL {
            return None;
        }
        let mut heard = [[0.0f32; 12]; 3];
        for part in self.chroma() {
            let all: f32 = part.as_flattened().iter().sum();
            // Each part counts the same, a loud end does not decide alone. The root brings out the quiet tones.
            if all > 1e-6 {
                let sums = heard.as_flattened_mut().iter_mut().zip(part.as_flattened());
                sums.for_each(|(sum, v)| *sum += (v / all).sqrt());
            }
        }
        for register in &mut heard {
            let mean = register.iter().sum::<f32>() / 12.0;
            register.iter_mut().for_each(|v| *v -= mean);
            let size = (register.iter().map(|v| v * v).sum::<f32>() / 12.0).sqrt() + 1e-3;
            register.iter_mut().for_each(|v| *v /= size);
        }
        let points: [f32; 24] = std::array::from_fn(|key| {
            let (root, minor) = (key / 2, key % 2);
            let tones = KEY[minor * 36..][..36].iter().enumerate();
            tones.map(|(i, by)| by * heard[i / 12][(i + root) % 12]).sum::<f32>() + KEY[72 + minor]
        });
        let best = (0..24).max_by(|a, b| points[*a].total_cmp(&points[*b]))?;
        let share = points.map(|p| (p - points[best]).exp());
        Some(((best as u8 / 2, best % 2 == 1), 1.0 / share.iter().sum::<f32>()))
    }
}
