//! What a picture of the user behind the panels costs at 2560 x 1440, without a window. One case for each process, so
//! that the memory is that of the case alone.
//!
//! `backdrop_cost make <folder>` draws the films. `backdrop_cost <file or -> [blur 0..1] [seconds]` measures one.
//! `backdrop_cost read <file>` measures how long a frame takes to read, and to make smaller in two sizes.
use gravify_lab::films::Film;
use std::path::Path;
use std::time::Instant;

/// Cycles of the processor, and MiB now and at most. The times that Windows gives are counted in steps of 16 ms, which
/// says nothing about threads that work for a moment at a time.
#[cfg(windows)]
fn used() -> (f64, f64, f64) {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::System::WindowsProgramming::QueryProcessCycleTime;
    let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut cycles = 0;
    unsafe {
        GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
        QueryProcessCycleTime(GetCurrentProcess(), &mut cycles);
    }
    let mib = |bytes: usize| bytes as f64 / (1 << 20) as f64;
    (cycles as f64, mib(c.PagefileUsage), mib(c.PeakPagefileUsage))
}

#[cfg(not(windows))]
fn used() -> (f64, f64, f64) {
    (0., 0., 0.)
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [read, path] = &args[..] {
        if read == "read" {
            let mut frames = gravify_runtime::own_picture::open(path).ok_or("it cannot be opened")?.frames;
            let (mut times, mut count) = ([0.; 4], 0);
            loop {
                let begun = Instant::now();
                if frames.next().is_none() {
                    break;
                }
                times[0] += begun.elapsed().as_secs_f64();
                for (i, within) in [(1920, 1200), (640, 400), (240, 240)].into_iter().enumerate() {
                    let begun = Instant::now();
                    std::hint::black_box(frames.picture(within));
                    times[i + 1] += begun.elapsed().as_secs_f64();
                }
                count += 1;
            }
            let [next, large, middle, small] = times.map(|t| t * 1000. / f64::from(count.max(1)));
            println!(
                "{count} frames: next {next:.2} ms, large {large:.2} ms, middle {middle:.2} ms, small {small:.2} ms"
            );
            return Ok(());
        }
    }
    if let [make, folder] = &args[..] {
        if make == "make" {
            let films = [
                ("small", Film { size: (480, 270), frames: 24, ms: 50, light: false }),
                ("light", Film { size: (480, 360), frames: 24, ms: 50, light: true }),
                ("large", Film { size: (1920, 1080), frames: 40, ms: 40, light: false }),
                ("long", Film { size: (640, 360), frames: 600, ms: 40, light: false }),
            ];
            return std::thread::scope(|s| {
                let all = films
                    .map(|(name, film)| s.spawn(move || film.write(&Path::new(folder).join(format!("{name}.gif")))));
                all.into_iter().try_for_each(|film| film.join().map_err(|_| "a film failed".to_owned())?)
            });
        }
    }
    let number = |n: usize, usual: f64| args.get(n).map_or(usual, |v| v.parse().expect("a number"));
    let path = args.first().filter(|path| *path != "-");
    // What one busy core counts in a second. The best of a few, because others may be given the core meanwhile.
    let busy = || {
        let (begun, cycles) = (Instant::now(), used().0);
        while begun.elapsed().as_millis() < 50 {}
        (used().0 - cycles) / begun.elapsed().as_secs_f64()
    };
    let core = (0..8).map(|_| busy()).fold(1., f64::max);
    let mut before = (0., 0., 0.);
    let cost = gravify_lab::frames::backdrop(path.map(|p| p.as_str()), number(1, 0.) as f32, number(2, 8.), || {
        before = used();
    })?;
    let (cpu, now, most) = used();
    println!(
        "{:.1} frames/s, {:.1} % of a core, ui {:.2} ms, send {:.2} ms, gpu {:.2} ms, {now:.0} MiB private (at most {most:.0}), ready after {:.1} s",
        cost.frames as f64 / cost.seconds,
        (cpu - before.0) / core / cost.seconds * 100.,
        cost.ui,
        cost.send,
        cost.gpu,
        cost.ready,
    );
    Ok(())
}
