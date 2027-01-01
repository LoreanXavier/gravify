use super::*;

const RATE: u32 = 44_100;

/// The next made-up random number, -1 to 1.
fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1 << 23) as f32 - 1.0
}

struct Made(Vec<f32>);

impl Made {
    fn new(seconds: f64) -> Self {
        Self(vec![0.0; (seconds * f64::from(RATE)) as usize])
    }

    fn add(&mut self, at: f64, long: f64, mut one: impl FnMut(f64) -> f32) {
        let from = (at * f64::from(RATE)) as usize;
        for i in 0..(long * f64::from(RATE)) as usize {
            if let Some(x) = self.0.get_mut(from + i) {
                *x += one(i as f64 / f64::from(RATE));
            }
        }
    }

    fn kick(&mut self, at: f64) {
        self.add(at, 0.18, |t| {
            0.6 * ((-t * 22.0).exp() * (300.0 * t - 60.0 * (1.0 - (-t * 30.0).exp()) * t).sin()) as f32
        });
    }

    fn hiss(&mut self, at: f64, fall: f64, loud: f32) {
        let mut seed = (at * 1e4) as u32 + 7;
        self.add(at, 6.0 / fall, |t| loud * noise(&mut seed) * (-t * fall).exp() as f32);
    }

    /// A tone with six partials, `height` semitones above the C of 65 Hz.
    fn tone(&mut self, at: f64, long: f64, height: f64, loud: f32) {
        let hz = 65.406_4 * 2f64.powf(height / 12.0);
        self.add(at, long, |t| {
            let shape = (t * 80.0).min(1.0).min((long - t) * 30.0) * (-t * 1.2).exp();
            let partials = (1..=6).map(|n| (std::f64::consts::TAU * hz * f64::from(n) * t).sin() / f64::from(n * n));
            loud * (shape * partials.sum::<f64>()) as f32
        });
    }

    /// Kick on one and three, snare on two and four, and hats on each half beat, the second one `late` parts of a beat late.
    fn drums(&mut self, from: f64, until: f64, bpm: f64, late: f64) {
        let beat = 60.0 / bpm;
        for n in 0.. {
            let at = from + f64::from(n) * beat;
            if at >= until {
                return;
            }
            if n % 2 == 0 {
                self.kick(at)
            } else {
                self.hiss(at, 25.0, 0.3)
            }
            self.hiss(at, 90.0, 0.12);
            self.hiss(at + beat * (0.5 + late), 90.0, 0.09);
        }
    }

    /// Tonic, subdominant, dominant and tonic, with the bass below and the scale above. The dominant is major in minor
    /// too, as in most songs. Without it the song has the very same tones as its relative key.
    fn chords(&mut self, from: f64, until: f64, bpm: f64, (root, minor): (u8, bool), off: f64) {
        let third = if minor { 3 } else { 4 };
        let scale = if minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
        let beat = 60.0 / bpm;
        let mut at = from;
        for bar in 0.. {
            let step = [0, 5, 7, 0][bar % 4];
            let third = if step == 7 { 4 } else { third };
            for (n, height) in [-12, 0, third, 7].into_iter().enumerate() {
                let height = f64::from((i32::from(root) + step) % 12 + 12 + height) + off;
                self.tone(at, 4.0 * beat, height, if n == 0 { 0.14 } else { 0.07 });
            }
            for n in 0..4 {
                let height = f64::from(i32::from(root) + 24 + scale[(bar * 3 + n * 2) % 7]) + off;
                self.tone(at + n as f64 * beat, beat, height, 0.05);
            }
            at += 4.0 * beat;
            if at >= until {
                return;
            }
        }
    }

    fn listener(&self) -> Listener {
        let mut listener = Listener::new(RATE, 1);
        self.0.chunks(4096).for_each(|part| listener.push(part));
        listener
    }

    fn heard(&self) -> Song {
        self.listener().finish()
    }

    /// The key that fits best is this one. It is shown only when it is very clear, and never another one.
    #[track_caller]
    fn is_in(&self, key: (u8, bool), what: &str) {
        let listener = self.listener();
        assert_eq!(listener.tones.likeliest().map(|(key, _)| key), Some(key), "{what}");
        let song = listener.finish();
        assert!(song.key.is_none() || song.key == Some(key), "{what}: {:?}", song.key);
        assert!(song.key_guess.is_none() || song.key.is_none() && song.key_guess == Some(key), "{what}");
    }
}

/// Runs them on a few threads: each one is a song.
fn each<T: Sync>(all: &[T], check: impl Fn(&T) + Sync) {
    std::thread::scope(|s| {
        for part in all.chunks(all.len().div_ceil(4)) {
            s.spawn(|| part.iter().for_each(&check));
        }
    });
}

#[track_caller]
fn is_near(song: &Song, bpm: f64, what: &str) {
    assert!(song.bpm.is_some_and(|b| (b - bpm).abs() < 0.1), "{what}: {:?} instead of {bpm}", song.bpm);
}

/// A minor key has the tones of a major one, and these simple songs may be taken for that. Then it is not shown.
#[test]
fn all_24_keys() {
    let keys: Vec<(u8, bool)> = (0..12).flat_map(|root| [(root, false), (root, true)]).collect();
    each(&keys, |key| {
        let mut song = Made::new(40.0);
        song.chords(0.0, 40.0, 110.0, *key, 0.0);
        song.drums(0.0, 40.0, 110.0, 0.0);
        let listener = song.listener();
        let (guess, belief) = listener.tones.likeliest().expect("music");
        let Song { key: shown, key_guess, .. } = listener.finish();
        // What is not clear is told as a guess, as long as it is more than one of many.
        assert_eq!(key_guess, (shown.is_none() && belief > 0.55).then_some(guess), "{key:?} with {belief}");
        match key {
            (_, false) => assert_eq!(shown, Some(*key)),
            (root, true) => {
                assert!(guess == *key || guess == ((root + 3) % 12, false), "{key:?}: {guess:?}");
                assert!(shown.is_none() || shown == Some(*key), "{key:?}: {shown:?} with {belief}");
            }
        }
    });
}

#[test]
fn a_song_that_is_out_of_tune_has_the_key_next_to_it() {
    let songs =
        [(2, true, 0.45), (7, false, -0.45), (9, true, -0.3), (0, false, 0.2), (5, false, 0.4), (10, true, -0.4)];
    each(&songs, |(root, minor, off)| {
        let mut song = Made::new(40.0);
        song.chords(0.0, 40.0, 100.0, (*root, *minor), *off);
        song.is_in((*root, *minor), &format!("{off} semitones off"));
    });
}

#[test]
fn a_song_that_goes_up_at_the_end_has_the_key_of_most_of_it() {
    let mut song = Made::new(80.0);
    song.chords(0.0, 56.0, 100.0, (0, false), 0.0);
    song.chords(57.6, 80.0, 100.0, (2, false), 0.0);
    song.is_in((0, false), "C, and D at the end");
}

#[test]
fn a_steady_tempo_is_right_to_a_tenth() {
    each(&[84.0, 93.4, 104.0, 118.3, 128.0, 140.0], |bpm| {
        let mut song = Made::new(60.0);
        song.drums(0.4, 60.0, *bpm, 0.0);
        song.chords(0.4, 60.0, *bpm, (4, true), 0.0);
        is_near(&song.heard(), *bpm, "with chords");
    });
}

/// Very slow and very fast songs may be counted at half or at double the tempo, or be left out, but nothing else.
#[test]
fn a_tempo_of_60_to_200_is_never_beside_the_beat() {
    each(&[60.0, 66.0, 70.0, 75.0, 110.0, 133.0, 150.0, 160.0, 174.0, 188.0, 200.0], |bpm| {
        let mut song = Made::new(60.0);
        song.drums(0.4, 60.0, *bpm, 0.0);
        song.chords(0.4, 60.0, *bpm, (4, true), 0.0);
        let Some(found) = song.heard().bpm else { return };
        let fits = [0.5, 1.0, 2.0].iter().any(|by| (found / by - bpm).abs() < 0.2);
        assert!(fits, "{found} instead of {bpm}");
    });
}

#[test]
fn drums_alone_have_a_tempo_and_swing_does_not_change_it() {
    each(&[(110.0, 0.0), (124.0, 0.0), (92.0, 1.0 / 6.0), (120.0, 1.0 / 6.0)], |(bpm, late)| {
        let mut song = Made::new(60.0);
        song.drums(0.2, 60.0, *bpm, *late);
        let song = song.heard();
        is_near(&song, *bpm, "drums alone");
        assert_eq!(song.key, None, "drums have no key");
    });
}

#[test]
fn a_song_that_drifts_has_one_tempo_in_its_middle() {
    let mut song = Made::new(90.0);
    let (mut at, mut n) = (0.3, 0);
    while at < 90.0 {
        if n % 2 == 0 {
            song.kick(at)
        } else {
            song.hiss(at, 25.0, 0.3)
        }
        song.hiss(at, 90.0, 0.12);
        // From 116 to 120, like a band that gets warm.
        at += 60.0 / (116.0 + 4.0 * at / 90.0);
        n += 1;
    }
    let bpm = song.heard().bpm.expect("a tempo");
    assert!((116.5..119.5).contains(&bpm), "{bpm}");
}

#[test]
fn a_bass_alone_never_gets_a_wrong_key() {
    let mut song = Made::new(40.0);
    for n in 0..80 {
        let height = [0, 0, 3, 5, 7, 7, 10, 0][n % 8];
        song.tone(n as f64 * 0.5, 0.45, f64::from(height + 9), 0.3);
    }
    let key = song.heard().key;
    assert!(key.is_none() || key == Some((9, true)), "{key:?}");
}

#[test]
fn silence_noise_and_a_drone_have_neither() {
    let mut seed = 5;
    let mut hiss = Made::new(40.0);
    hiss.add(0.0, 40.0, |_| 0.2 * noise(&mut seed));
    let nothing = Made::new(40.0).heard();
    for song in [&nothing, &hiss.heard()] {
        assert_eq!((song.bpm, song.key), (None, None));
    }
    // The last step may not be full.
    assert!((1999..=2000).contains(&nothing.bands.len()));
    // Tones that come and go slowly, without any beat.
    let mut drone = Made::new(40.0);
    drone.add(0.0, 40.0, |t| {
        let wave = |hz: f64, slow: f64| (std::f64::consts::TAU * hz * t).sin() * (1.0 + (slow * t).sin());
        0.1 * (wave(110.0, 0.31) + wave(165.0, 0.23) + wave(220.0, 0.17)) as f32
    });
    assert_eq!(drone.heard().bpm, None);
}

/// Syllables of 0.1 to 0.35 seconds with breaks for breath, and a voice that goes up and down all the time.
#[test]
fn speech_has_neither() {
    let mut seed = 11;
    let mut speech = Made::new(60.0);
    let mut at = 0.0;
    while at < 60.0 {
        let long = 0.18 + 0.1 * f64::from(noise(&mut seed));
        let (start, slide) = (110.0 + 25.0 * f64::from(noise(&mut seed)), 60.0 * f64::from(noise(&mut seed)));
        let loud = 0.12 + 0.05 * noise(&mut seed);
        speech.add(at, long, |t| {
            let turn = std::f64::consts::TAU * (start * t + 0.5 * slide * t * t);
            let shape = (std::f64::consts::PI * t / long).sin();
            loud * (shape * (1..12).map(|n| (turn * f64::from(n)).sin() / f64::from(n)).sum::<f64>()) as f32
        });
        if noise(&mut seed) > 0.3 {
            speech.hiss(at + long, 40.0, 0.05);
        }
        at += long + 0.04 + 0.03 * f64::from(noise(&mut seed));
        if noise(&mut seed) > 0.8 {
            at += 0.6 + 0.3 * f64::from(noise(&mut seed));
        }
    }
    let song = speech.heard();
    assert_eq!((song.bpm, song.key), (None, None));
}

/// Other rates, more channels and broken samples. A file that is too short has neither.
#[test]
fn any_kind_of_file() {
    for rate in [8000, 11_025, 22_050, 32_000, 48_000, 96_000, 192_000] {
        let mut listener = Listener::new(rate, 1);
        let turn = std::f32::consts::TAU * 440.0 / rate as f32;
        let sound: Vec<f32> = (0..rate * 2).map(|i| 0.5 * (i as f32 * turn).sin()).collect();
        sound.chunks(1000).for_each(|part| listener.push(part));
        let song = listener.finish();
        assert!(song.bpm.is_none() && (99..=100).contains(&song.bands.len()), "{rate}: {}", song.bands.len());
        let [low, mid, high] = song.bands[50];
        assert!(mid > 3 * low.max(high), "{rate}: {low} {mid} {high}");
    }
    let mut broken = Listener::new(RATE, 6);
    broken.push(&[f32::NAN, f32::INFINITY, 1e30, 0.1, 0.1, 0.1].repeat(RATE as usize * 8));
    broken.finish();
    assert_eq!(Listener::new(RATE, 2).finish(), Song::default());
}
