//! Keeps a guest at the place of the host: `docs/spec/jam-together.md` §7. Only numbers, no sound and no clock.

use std::collections::VecDeque;

/// Below this nobody hears an echo.
const NEAR_MS: f64 = 45.;
/// Until here the speed goes on to be another one, so that it does not change again soon.
const THERE_MS: f64 = 15.;
/// What is further away is no matter of speed.
const FAR_MS: f64 = 500.;
/// At the beginning of a song, or after somebody has moved it, one jump bothers less than a long way at another speed.
const FAR_AT_FIRST_MS: f64 = 90.;
const AT_FIRST: f64 = 8.;
/// How much faster or slower. The key stays with the first and moves by 5 cents with the second.
const STRETCH: f32 = 0.01;
const TURN: f32 = 0.003;
/// Seconds without a correction, after somebody has moved something.
const CALM: f64 = 1.5;
/// Jumps within `PATIENCE` seconds that did not help. Then nothing is done for as long.
const JUMPS: usize = 3;
const PATIENCE: f64 = 30.;
/// A host that jumps without end is followed once in so many seconds.
const HURRIES_EVERY: f64 = 1.;
const LATEST_MS: f64 = 800.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Nothing,
    /// The song runs at this times its speed from now on.
    Speed(f32),
    /// To the place of the host, and so many milliseconds ahead of it.
    Jump(f64),
}

#[derive(Debug)]
pub struct Steer {
    seen: VecDeque<f64>,
    speed: f32,
    calm_until: f64,
    /// When the song began or was moved.
    since: f64,
    jumps: VecDeque<f64>,
    /// By how much the player was late after the last jump.
    late_ms: f64,
    jumped: bool,
    /// The host has jumped, and nobody has to think about it.
    hurry: bool,
    /// Before this moment it is not followed once more.
    hurries_at: f64,
}

impl Default for Steer {
    fn default() -> Self {
        let (seen, jumps) = Default::default();
        Self {
            seen,
            speed: 1.,
            calm_until: 0.,
            since: f64::NEG_INFINITY,
            jumps,
            late_ms: 0.,
            jumped: false,
            hurry: false,
            hurries_at: 0.,
        }
    }
}

impl Steer {
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// The next look decides alone.
    pub fn hurry(&mut self) {
        (self.hurry, self.calm_until) = (true, 0.);
        self.seen.clear();
    }

    pub fn hurries(&self) -> bool {
        self.hurry
    }

    /// There is nothing to compare.
    pub fn rest(&mut self) {
        self.seen.clear();
        (self.hurry, self.jumped, self.speed) = (false, false, 1.);
    }

    /// Spotify or the user moved something, or another song began. Says whether the speed has to go back.
    pub fn disturbed(&mut self, now: f64) -> bool {
        self.seen.clear();
        (self.jumped, self.hurry) = (false, false);
        (self.calm_until, self.since) = (now + CALM, now);
        std::mem::replace(&mut self.speed, 1.) != 1.
    }

    /// `off_ms` is the guest's place minus that of the host, and `stretches` whether the sound is changed anyway.
    pub fn look(&mut self, now: f64, off_ms: f64, error_ms: f64, stretches: bool) -> Do {
        if now < self.calm_until || !off_ms.is_finite() {
            return Do::Nothing;
        }
        if self.hurry && now < self.hurries_at {
            return Do::Nothing;
        }
        self.seen.push_back(off_ms);
        if std::mem::take(&mut self.hurry) && off_ms.abs() > FAR_MS {
            self.disturbed(now);
            (self.jumped, self.hurries_at) = (true, now + HURRIES_EVERY);
            return Do::Jump(self.late_ms);
        }
        if self.seen.len() < 3 {
            return Do::Nothing;
        }
        self.seen.truncate(3);
        let mut three: Vec<f64> = self.seen.iter().copied().collect();
        self.seen.pop_front();
        three.sort_by(f64::total_cmp);
        let off = three[1];
        if std::mem::take(&mut self.jumped) {
            self.late_ms = (self.late_ms - off).clamp(0., LATEST_MS);
        }
        let near = NEAR_MS + error_ms.clamp(0., 150.);
        let far = if now - self.since < AT_FIRST { FAR_AT_FIRST_MS.max(near) } else { FAR_MS };
        if off.abs() > far {
            self.jumps.retain(|at| now - at < PATIENCE);
            if self.jumps.len() >= JUMPS {
                self.calm_until = now + PATIENCE;
                self.seen.clear();
                return Do::Nothing;
            }
            self.disturbed(now);
            self.jumps.push_back(now);
            self.jumped = true;
            return Do::Jump(self.late_ms);
        }
        let to = if self.speed == 1. {
            let rate = if stretches { STRETCH } else { TURN };
            if off > near {
                1. - rate
            } else if off < -near {
                1. + rate
            } else {
                1.
            }
        } else if off.abs() < THERE_MS || (off > 0.) != (self.speed < 1.) {
            1.
        } else {
            self.speed
        };
        if to == self.speed {
            return Do::Nothing;
        }
        self.speed = to;
        Do::Speed(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guest whose player needs `lag` ms more than it should for each jump. Gives the differences after each look, two in
    /// a second, and what was done.
    fn run(mut off: f64, lag: f64, first: bool, stretches: bool, seconds: usize) -> (Vec<f64>, Vec<Do>) {
        let (mut steer, mut did, mut all) = (Steer::default(), Vec::new(), Vec::new());
        if first {
            steer.disturbed(10.);
        }
        for n in 0..seconds * 2 {
            off += f64::from(steer.speed() - 1.) * 500.;
            // A player tells its place with a few milliseconds of noise.
            let noise = [0., 9., -7., 4.][n % 4];
            match steer.look(10. + n as f64 / 2., off + noise, 1., stretches) {
                Do::Nothing => {}
                done => {
                    if let Do::Jump(ahead) = done {
                        off = ahead - lag;
                    }
                    did.push(done);
                }
            }
            all.push(off);
        }
        (all, did)
    }

    #[test]
    fn a_small_difference_goes_away_without_a_jump() {
        for (off, stretches) in [(300., true), (-300., true), (120., false), (-120., false)] {
            let (all, did) = run(off, 0., false, stretches, 60);
            assert!(all.last().unwrap().abs() < 30., "{off}: {all:?}");
            assert_eq!(did.len(), 2, "there and back: {did:?}");
            assert!(did.iter().all(|d| matches!(d, Do::Speed(s) if (s - 1.).abs() < 0.011)));
        }
        assert_eq!(run(30., 0., false, false, 60).1, [], "nobody hears that");
    }

    #[test]
    fn a_large_one_is_one_jump_and_the_next_jump_is_better() {
        let (all, did) = run(4000., 90., false, true, 30);
        assert!(all.last().unwrap().abs() < 30., "{all:?}");
        assert_eq!(did.iter().filter(|d| matches!(d, Do::Jump(_))).count(), 1, "{did:?}");
        // At the start of a song 90 ms are enough, later they are not.
        assert!(matches!(run(200., 0., true, false, 4).1[..], [Do::Jump(_)]));
        assert!(matches!(run(200., 0., false, false, 4).1[..], [Do::Speed(_)]));
        // The first jump came 400 ms late. At the start of a song the second makes up for it.
        let (all, did) = run(3000., 400., true, false, 12);
        assert_eq!(did[..2], [Do::Jump(0.), Do::Jump(did_ahead(&did))], "{did:?}");
        assert!(all.last().unwrap().abs() < 40., "{all:?}");
    }

    fn did_ahead(did: &[Do]) -> f64 {
        let Do::Jump(ahead) = did[1] else { panic!("{did:?}") };
        assert!((380. ..420.).contains(&ahead));
        ahead
    }

    #[test]
    fn a_player_that_never_arrives_is_left_alone() {
        let mut steer = Steer::default();
        let jumps = (0..120).filter(|n| matches!(steer.look(f64::from(*n), 9000., 0., false), Do::Jump(_)));
        let jumps = jumps.count();
        assert!((3..=14).contains(&jumps), "{jumps}");
        assert_eq!(steer.look(500., f64::NAN, 0., false), Do::Nothing);
    }

    #[test]
    fn a_host_that_jumps_without_end_does_not_tear_the_sound() {
        let mut steer = Steer::default();
        let mut jumps = Vec::new();
        for n in 0..1000 {
            steer.hurry();
            let now = f64::from(n) / 100.;
            if let Do::Jump(_) = steer.look(now, if n % 2 == 0 { 9000. } else { -9000. }, 0., false) {
                jumps.push(now);
            }
        }
        assert!((5..=10).contains(&jumps.len()), "{jumps:?}");
        // The last one is not forgotten.
        assert!(steer.hurries() && matches!(steer.look(11., 9000., 0., false), Do::Jump(_)));
    }

    #[test]
    fn what_others_do_is_not_undone() {
        let mut steer = Steer::default();
        for n in 0..3 {
            steer.look(f64::from(n), 100., 0., true);
        }
        assert_eq!(steer.speed(), 0.99);
        assert!(steer.disturbed(3.) && steer.speed() == 1.);
        // Spotify has moved us, and the host's word is older than that.
        assert!((0..3).all(|n| steer.look(3.1 + f64::from(n) * 0.5, 9000., 0., true) == Do::Nothing));
        assert!(!steer.disturbed(9.));
        // The host itself has jumped: that is followed at once, and only once.
        steer.hurry();
        assert_eq!((steer.hurries(), steer.look(9.1, 9000., 0., true)), (true, Do::Jump(0.)));
        assert_eq!((steer.hurries(), steer.look(9.2, 9000., 0., true)), (false, Do::Nothing));
    }
}
