//! Plays on a device that no other program can use meanwhile. gravify's own output opens it; this hands it the frames.
//! When Windows does not allow it, or another program was first, that output shares the device.
//!
//! It is also the second way to a device that the usual output does not open. It asks Windows anew for everything, tries
//! for as long as it takes, and goes along when another device becomes the usual one.

use gravify_audio::ring::{ring, Feeder, Knobs};
#[cfg(not(any(test, feature = "lab")))]
use gravify_audio::{device::Choice, wasapi};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// What the ring is filled with. The output adapts it to the device.
pub const RATE: u32 = 44_100;
/// A bit less than a tenth of a second.
const AHEAD: usize = 4096;
const BLOCK: usize = 441;
/// A PC that is too busy is written down once in this time.
const AGAIN: Duration = Duration::from_secs(60);
/// So long nothing but silence, and other programs may use the device.
#[cfg(not(any(test, feature = "lab")))]
const QUIET: Duration = Duration::from_secs(5);

#[cfg(not(any(test, feature = "lab")))]
pub fn play(choice: Choice, fill: impl FnMut(&mut [f32], Option<Duration>) + Send + 'static) -> Arc<()> {
    let (feeder, knobs, feed) = ring(AHEAD, RATE, 1.);
    let (output, _) = wasapi::start(feed, choice, |_| {});
    let playing = Arc::new(());
    let alive = Arc::downgrade(&playing);
    spawn(move || pump(feeder, &knobs, || output.wake(), QUIET, &alive, fill));
    playing
}

/// A thread that gets its turn in time, also while a game or a build takes all it can get. The usual output fills its
/// buffer on such a thread too.
fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
    std::thread::spawn(move || {
        let _first = crate::playback::mmcss::First::enter();
        work()
    })
}

/// Keeps the ring full until nobody wants to hear it any more.
fn pump(
    mut feeder: Feeder,
    knobs: &Knobs,
    wake: impl Fn(),
    quiet: Duration,
    alive: &Weak<()>,
    mut fill: impl FnMut(&mut [f32], Option<Duration>),
) {
    let time = |frames: usize| Duration::from_secs_f64(frames as f64 / RATE as f64);
    let longest = (quiet.as_secs_f64() * RATE as f64) as usize;
    let mut block = [0.; BLOCK * 2];
    // Begins at rest, so the device is opened with the first sound.
    let mut silent = longest;
    let (mut written, mut told) = (0, None::<Instant>);
    while alive.strong_count() > 0 {
        let rests = silent >= longest;
        if !rests && feeder.room() < BLOCK {
            std::thread::sleep(time(BLOCK) / 2);
            continue;
        }
        fill(&mut block, Some(time(feeder.waiting())));
        silent = if block.iter().all(|x| *x == 0.) { silent.saturating_add(BLOCK) } else { 0 };
        if silent >= longest {
            // What is in the ring stays there for later. It is silence as well.
            knobs.play(false);
            written = 0;
            std::thread::sleep(time(BLOCK));
            continue;
        }
        // The ring was full once since the device plays, and now there is nothing left in it.
        if !rests && written > AHEAD && feeder.waiting() == 0 && told.is_none_or(|at| at.elapsed() > AGAIN) {
            gravify_log::note!("output", "ran dry, the PC is very busy");
            told = Some(Instant::now());
        }
        written += feeder.write(&block);
        if rests {
            knobs.play(true);
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_audio::ring::Fed;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn wait(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// It was an ordinary thread, and the sound broke off next to a game.
    #[test]
    fn the_ring_is_filled_by_a_thread_that_goes_first() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn GetThreadPriority(thread: *mut std::ffi::c_void) -> i32;
        }
        let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let (usual, ours) = (std::thread::spawn(priority).join().unwrap(), spawn(priority).join().unwrap());
        assert!(ours > usual, "{ours} {usual}");
    }

    /// No device: the test takes the frames that one would get.
    #[test]
    fn a_device_of_our_own_gets_every_frame_and_is_let_go_in_a_pause() {
        let (feeder, knobs, mut feed) = ring(AHEAD, RATE, 1.);
        let (playing, paused, wakes) = (Arc::new(()), Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        let (alive, off, woken) = (Arc::downgrade(&playing), paused.clone(), wakes.clone());
        let mut n = 0;
        let fill = move |out: &mut [f32], delay: Option<Duration>| {
            assert!(delay.unwrap() < Duration::from_millis(100));
            out.fill(0.);
            if !off.load(Ordering::Relaxed) {
                for frame in out.as_chunks_mut::<2>().0 {
                    n += 1;
                    frame.fill(n as f32 / 1e6);
                }
            }
        };
        let wake = move || _ = woken.fetch_add(1, Ordering::Relaxed);
        let quiet = Duration::from_millis(30);
        let pump = std::thread::spawn(move || pump(feeder, &knobs, wake, quiet, &alive, fill));
        wait("the first sound opens the device", || wakes.load(Ordering::Relaxed) == 1 && feed.waiting() >= 2 * BLOCK);
        let mut heard = vec![0.; 6000];
        wait("the ring is filled again", || {
            let there = feed.waiting();
            there + BLOCK > AHEAD
        });
        assert_eq!(feed.fill(&mut heard), Fed::Sound);
        // The ring fades in at the start, so the frames behind that are compared.
        let steps = heard[4000..].as_chunks::<2>().0.iter().map(|f| (f[0] * 1e6).round() as i32).collect::<Vec<_>>();
        assert!(steps.windows(2).all(|w| w[1] == w[0] + 1), "no frame is lost or comes twice");
        paused.store(true, Ordering::Relaxed);
        let mut rest = vec![0.; 512];
        let start = Instant::now();
        while feed.fill(&mut rest) != Fed::Resting {
            assert!(start.elapsed() < Duration::from_secs(10), "the device is kept in a pause");
            std::thread::sleep(Duration::from_millis(1));
        }
        paused.store(false, Ordering::Relaxed);
        wait("it is opened again", || wakes.load(Ordering::Relaxed) == 2 && feed.playing());
        drop(playing);
        pump.join().unwrap();
    }
}
