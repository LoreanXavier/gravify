use super::*;
use crate::decoder::{pair, Foundation, Reader};
use gravify_runtime::{DiskCache, RuntimeConfig};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use windows::core::{Interface, Result, PCWSTR};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

const URL: &str = "https://127.0.0.1:1/test.mp4";
const W: u32 = 360;
const H: u32 = 640;
const FPS: u32 = 30;

// A silent one-second movie with a moving vertical stripe. No player or window is created.
fn generate(path: &Path) -> Result<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    let path_w: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let writer = MFCreateSinkWriterFromURL(PCWSTR(path_w.as_ptr()), None, None)?;
        let media = |subtype: &windows::core::GUID| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(W, H))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            Ok(t)
        };
        let encoded = media(&MFVideoFormat_H264)?;
        encoded.SetUINT32(&MF_MT_AVG_BITRATE, 1_200_000)?;
        let index = writer.AddStream(&encoded)?;
        let raw = media(&MFVideoFormat_NV12)?;
        raw.SetUINT32(&MF_MT_DEFAULT_STRIDE, W)?;
        writer.SetInputMediaType(index, &raw, None)?;
        writer.BeginWriting()?;
        let size = W * H * 3 / 2;
        for i in 0..FPS {
            let buffer = MFCreateMemoryBuffer(size)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            let bytes = std::slice::from_raw_parts_mut(ptr, size as usize);
            bytes.fill(128);
            for (y, row) in bytes[..(W * H) as usize].as_chunks_mut::<{ W as usize }>().0.iter_mut().enumerate() {
                row.fill(if y < H as usize / 2 { 60 } else { 150 });
                let x = (i * 10) as usize;
                row[x..x + 40].fill(215);
            }
            buffer.Unlock()?;
            buffer.SetCurrentLength(size)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            let time = |n: u32| i64::from(n) * 10_000_000 / i64::from(FPS);
            sample.SetSampleTime(time(i))?;
            sample.SetSampleDuration(time(i + 1) - time(i))?;
            writer.WriteSample(index, &sample)?;
        }
        writer.Finalize()?;
    }
    Ok(std::fs::read(path).unwrap())
}

fn process() -> Result<(u64, usize)> {
    unsafe {
        let handle = GetCurrentProcess();
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = std::mem::size_of_val(&counters) as u32;
        counters.cb = size;
        GetProcessMemoryInfo(handle, (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), size)?;
        let mut create = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        GetProcessTimes(handle, &mut create, &mut exit, &mut kernel, &mut user)?;
        let ticks = |t: FILETIME| pair(t.dwHighDateTime, t.dwLowDateTime);
        Ok((ticks(kernel) + ticks(user), counters.PrivateUsage))
    }
}

fn gpu(adapter: &IDXGIAdapter3) -> Result<(u64, u64)> {
    let usage = |group| -> Result<u64> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        unsafe {
            adapter.QueryVideoMemoryInfo(0, group, &mut info)?;
        }
        Ok(info.CurrentUsage)
    };
    Ok((usage(DXGI_MEMORY_SEGMENT_GROUP_LOCAL)?, usage(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)?))
}

fn runtime(dir: &Path) -> Runtime {
    std::fs::write(dir.join("manifest.jsonl"), []).unwrap();
    let replay = gravify_api::ReplayTransport::open(dir).unwrap();
    let mut config = RuntimeConfig::custom(Arc::new(replay), true);
    config.pictures.cache_dir = dir.join("pictures");
    config.settings_path = dir.join("settings.json");
    Runtime::start(config, || {}).unwrap()
}

#[test]
fn plays_generated_clip_and_measures_loop() -> Result<()> {
    let dir = TempDir::new().unwrap();
    let bytes = {
        let _mf = Foundation::start()?;
        generate(&dir.path().join("generated.mp4"))?
    };
    let rt = runtime(dir.path());
    let pictures = rt.picture_service();
    let key = DiskCache::key_for_url(URL);
    pictures.cache().put(&key, b"broken");
    assert!(rt.handle().block_on(pictures.canvas_clip(URL)).is_none());
    assert!(pictures.cache().is_empty());
    pictures.cache().put(&key, &bytes);
    for rejected in ["http://127.0.0.1/clip.mp4", "file:///local.mp4", "https://user@127.0.0.1/clip.mp4", "data:,clip"]
    {
        assert!(rt.handle().block_on(pictures.canvas_clip(rejected)).is_none());
    }
    let hit = rt.handle().block_on(pictures.canvas_clip(URL)).expect("generated MP4 should pass validation");
    assert!(hit == bytes);
    let adapter: IDXGIAdapter3 = unsafe { CreateDXGIFactory1::<IDXGIFactory1>()?.EnumAdapters1(0)?.cast()? };
    let baseline = gpu(&adapter)?;
    let (_, private_base) = process()?;
    let (tx, rx) = mpsc::channel();
    let mut video = Video::new(move || {
        let _ = tx.send(());
    });
    let request = Request::new(&rt, URL.into(), 480);
    video.want(Some(request.clone()));
    let next = || {
        rx.recv_timeout(Duration::from_secs(60)).expect("frame wake");
        video.frame().expect("one frame per wake")
    };
    let first = next();
    assert_eq!((first.width, first.height, first.stride), (270, 480, 1080));
    assert_eq!(first.pixels.len(), 270 * 480 * 4);
    assert!(first.pixels[540] < first.pixels[479 * 1080 + 540], "inverted output");
    assert!(first.pixels[0] > first.pixels[540]);
    drop(first);
    rx.recv_timeout(Duration::from_secs(60)).unwrap();
    std::thread::sleep(Duration::from_millis(160));
    assert!(rx.try_recv().is_err(), "a hidden consumer must not keep waking");
    assert!(video.frame().is_some());
    for _ in 0..8 {
        drop(next());
    }
    let (cpu0, _) = process()?;
    let start = Instant::now();
    let mut peak = baseline;
    let mut private_peak = private_base;
    let mut loops = 0;
    let mut previous = Duration::ZERO;
    for i in 0..120 {
        let frame = next();
        let expected = Duration::from_secs_f64(f64::from((i + 10) % FPS) / f64::from(FPS));
        assert!(
            frame.timestamp.abs_diff(expected) < Duration::from_millis(2),
            "frame {i}: expected {expected:?}, received {:?}",
            frame.timestamp
        );
        if frame.timestamp < previous {
            loops += 1;
        }
        previous = frame.timestamp;
        let memory = gpu(&adapter)?;
        peak.0 = peak.0.max(memory.0);
        peak.1 = peak.1.max(memory.1);
        private_peak = private_peak.max(process()?.1);
    }
    let elapsed = start.elapsed().as_secs_f64();
    let (cpu1, private) = process()?;
    println!("Canvas 360x640 -> 270x480: {:.2}fps, {loops} loops, {:.2}% of one CPU core, private bytes baseline={private_base} peak={private_peak} running={private}, DXGI local/nonlocal baseline={baseline:?} peak={peak:?}",120./elapsed,(cpu1-cpu0) as f64/100000./elapsed);
    assert_eq!(loops, 4);
    // A busy machine can delay a wake. Frames must never be sent ahead of the clip clock.
    assert!(elapsed >= 3.5);
    video.want(None);
    let _ = rx.try_recv();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !video.worker.idle() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(video.worker.idle(), "decoder thread and MF must shut down on hide");
    assert!(video.frame().is_none() && rx.try_recv().is_err());
    video.want(Some(request));
    rx.recv_timeout(Duration::from_secs(8)).unwrap();
    video.want(Some(Request::new(&rt, URL.into(), 320)));
    rx.recv_timeout(Duration::from_secs(8)).unwrap();
    assert_eq!(video.frame().unwrap().height, 320);
    drop(video);
    let _mf = Foundation::start()?;
    let mut sw = Reader::open(&decoder::Clip::new(bytes)?, 320, false, None)?;
    assert_eq!(sw.read(URL.into(), false)?.unwrap().0.width, 180);
    drop(sw);
    drop(_mf);
    #[cfg(feature = "ui")]
    panel_playback(&rt);
    Ok(())
}

#[cfg(feature = "ui")]
fn panel_playback(rt: &Runtime) {
    use gravify_model::{PlaylistItemContent, Track, Uri};
    use gravify_state::{player::Playing, App, Effect, Event, PlayingKind, Query, Report, RightPanel};
    use gravify_ui::{
        rust_glass::{vec2, Context},
        Interface,
    };
    let uri = Uri::track("test");
    let track = Track { uri: uri.clone(), ..Default::default() };
    let report = Report {
        playing: Some(Arc::new(Playing {
            item: PlaylistItemContent::Track(Box::new(track)),
            uid: "one".into(),
            kind: PlayingKind::Audio,
        })),
        is_playing: true,
        ..Default::default()
    };
    let mut ui = Interface::new(App::new(1440, &Default::default()));
    ui.event(Event::SignedIn, 0.);
    ui.event(Event::Player(Box::new(report.clone())), 0.);
    ui.app.panels.with_right(|p| p.button(RightPanel::NowPlaying, false));
    let (tx, rx) = mpsc::channel();
    let mut canvas = Canvas::new(move || {
        let _ = tx.send(());
    });
    let mut ctx = Context::new();
    let mut paint = |canvas: &mut Canvas, ui: &mut Interface, now| {
        ctx.begin_frame(vec2(1440., 900.), 1., now, &[]);
        let todo = canvas.frame(&mut ctx, ui, Some(rt));
        ctx.end_frame();
        todo.effects.iter().any(|e| matches!(e, Effect::Fetch(Query::Canvas(_))))
    };
    ui.app.show_canvas = false;
    assert!(!paint(&mut canvas, &mut ui, 0.));
    assert!(!canvas.active());
    ui.app.show_canvas = true;
    assert!(paint(&mut canvas, &mut ui, 0.1));
    let clip = gravify_state::Canvas { url: URL.into(), ..Default::default() };
    ui.app.store.canvases.fill(&uri, Ok(Some(clip)), 0.2);
    paint(&mut canvas, &mut ui, 0.2);
    assert!(canvas.active());
    rx.recv_timeout(Duration::from_secs(60)).unwrap();
    // The mini window has painted a cover since the panel requested its clip.
    ui.local.video.wanted = None;
    paint(&mut canvas, &mut ui, 0.3);
    assert!(ui.local.video.frame.is_some());
    // A pause keeps the last frame and leaves the next one where it is. The host need not wake for it.
    rx.recv_timeout(Duration::from_secs(60)).unwrap();
    let paused = Report { is_playing: false, ..report.clone() };
    ui.event(Event::Player(Box::new(paused.clone())), 0.4);
    let kept = ui.local.video.frame.clone();
    for now in [0.4, 0.5, 0.6] {
        paint(&mut canvas, &mut ui, now);
        assert!(!canvas.active() && ui.local.video.frame == kept);
    }
    while rx.try_recv().is_ok() {}
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "the decoder sleeps during the pause");
    ui.event(Event::Player(Box::new(report.clone())), 0.7);
    paint(&mut canvas, &mut ui, 0.7);
    assert!(canvas.active());
    rx.recv_timeout(Duration::from_secs(60)).unwrap();
    canvas.suspend();
    assert!(!canvas.active());
    // A window that comes back during a pause shows the first frame of the clip.
    ui.event(Event::Player(Box::new(paused)), 0.8);
    paint(&mut canvas, &mut ui, 0.8);
    assert!(ui.local.video.frame.is_none());
    rx.recv_timeout(Duration::from_secs(60)).unwrap();
    paint(&mut canvas, &mut ui, 0.9);
    assert!(ui.local.video.frame.is_some());
}

fn threads() -> Result<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?;
        let mut entry = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut count = 0;
        let mut ok = Thread32First(snapshot, &mut entry);
        while ok.is_ok() {
            count += u32::from(entry.th32OwnerProcessID == std::process::id());
            ok = Thread32Next(snapshot, &mut entry);
        }
        CloseHandle(snapshot)?;
        Ok(count)
    }
}

/// Pictures left on the device of the window are the ones that otherwise go through the memory.
#[test]
fn a_shared_device_gets_the_same_pictures() -> Result<()> {
    use windows::Win32::Graphics::Direct3D11::*;
    let dir = TempDir::new().unwrap();
    let _mf = Foundation::start()?;
    let clip = decoder::Clip::new(generate(&dir.path().join("generated.mp4"))?)?;
    let Ok(device) = decoder::own_device() else {
        eprintln!("not compared: no graphics card decodes video here");
        return Ok(());
    };
    let mut shared = Reader::open(&clip, 480, true, Some(&device))?;
    let on_card: Vec<_> = (0..3).map(|_| shared.read(URL.into(), false)).collect::<Result<_>>()?;
    drop(shared);
    let mut own = Reader::open(&clip, 480, true, None)?;
    for frame in on_card {
        let (frame, wanted) = (frame.unwrap().0, own.read(URL.into(), false)?.unwrap().0);
        assert!(wanted.surface.is_none() && frame.pixels.is_empty());
        assert_eq!((frame.width, frame.height, frame.timestamp), (wanted.width, wanted.height, wanted.timestamp));
        let surface = frame.surface.expect("a picture on the card");
        let row = frame.width as usize * 4;
        let mut off = 0;
        unsafe {
            let context = device.GetImmediateContext()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            surface.texture.GetDesc(&mut desc);
            (desc.Usage, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32);
            (desc.ArraySize, desc.BindFlags, desc.MiscFlags) = (1, 0, 0);
            let mut near = None;
            device.CreateTexture2D(&desc, None, Some(&mut near))?;
            let near = near.unwrap();
            context.CopySubresourceRegion(&near, 0, 0, 0, 0, &surface.texture, surface.slice, None);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&near, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for (y, wanted) in wanted.pixels.chunks_exact(row).enumerate() {
                let got = std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), row);
                let colors = got.iter().zip(wanted).enumerate().filter(|(i, _)| i % 4 != 3);
                off = colors.map(|(_, (a, b))| a.abs_diff(*b)).fold(off, u8::max);
            }
            context.Unmap(&near, 0);
        }
        assert!(off <= 1, "{off} off at {:?}", frame.timestamp);
    }
    Ok(())
}

// Keep the encoder and the other decoder's driver allocations out of both baselines.
#[test]
#[ignore = "separate processes, 10 seconds hidden per path"]
fn canvas_memory() -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let Ok(mode) = std::env::var("GRAVIFY_CANVAS_BENCH") else {
        let fixture = TempDir::new().unwrap();
        {
            let _mf = Foundation::start()?;
            generate(&fixture.path().join("generated.mp4"))?;
        }
        for mode in ["d3d11", "software"] {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "tests::canvas_memory", "--nocapture"])
                .env("GRAVIFY_CANVAS_BENCH", mode)
                .current_dir(fixture.path())
                .creation_flags(0x08000000)
                .status()
                .unwrap();
            assert!(status.success(), "{mode}");
        }
        return Ok(());
    };
    let dir = TempDir::new().unwrap();
    let rt = runtime(dir.path());
    let key = DiskCache::key_for_url(URL);
    rt.picture_service().cache().put(&key, &std::fs::read("generated.mp4").unwrap());
    drop(rt.handle().block_on(rt.picture_service().canvas_clip(URL)).unwrap());
    let adapter: IDXGIAdapter3 = unsafe { CreateDXGIFactory1::<IDXGIFactory1>()?.EnumAdapters1(0)?.cast()? };
    let (tx, rx) = mpsc::channel();
    let mut video = Video::start(
        move || {
            let _ = tx.send(());
        },
        true,
    );
    let mut request = Request::new(&rt, URL.into(), 480);
    request.backends = match mode.as_str() {
        "d3d11" => &[Backend::D3d11],
        "software" => &[Backend::Software],
        _ => panic!("unknown decoder"),
    };
    let baseline_gpu = gpu(&adapter)?;
    let baseline_threads = threads()?;
    let baseline = process()?.1;
    video.want(Some(request));
    let next = || {
        rx.recv_timeout(Duration::from_secs(15)).unwrap();
        let frame = video.frame().unwrap();
        assert_eq!((frame.width, frame.height), (270, 480));
    };
    for _ in 0..30 {
        next();
    }
    let running_threads = threads()?;
    let mut peak = process()?.1;
    let mut peak_gpu = gpu(&adapter)?;
    let cpu = process()?.0;
    let start = Instant::now();
    for _ in 0..240 {
        next();
        peak = peak.max(process()?.1);
        let (local, shared) = gpu(&adapter)?;
        peak_gpu = (peak_gpu.0.max(local), peak_gpu.1.max(shared));
    }
    let elapsed = start.elapsed().as_secs_f64();
    let (cpu_end, running) = process()?;
    video.want(None);
    std::thread::sleep(Duration::from_secs(10));
    assert!(video.worker.idle() && video.frame().is_none());
    let hidden = process()?.1;
    let hidden_gpu = gpu(&adapter)?;
    let hidden_threads = threads()?;
    println!("{mode}: {:.2} fps, {:.2}% one core, CPU ticks={}, wall={elapsed:.4}s, private base={baseline} running={running} peak={peak} hidden={hidden}, threads={baseline_threads}/{running_threads}/{hidden_threads}, DXGI={baseline_gpu:?}/{peak_gpu:?}/{hidden_gpu:?}", 240./elapsed, (cpu_end-cpu) as f64 / 100000. / elapsed, cpu_end-cpu);
    Ok(())
}

/// Run each variant in a fresh process so device and heap high-water marks are independent.
#[cfg(feature = "ui")]
#[test]
#[ignore = "needs an isolated Windows desktop and a hardware adapter"]
fn canvas_window() -> Result<()> {
    use gravify_ui::rust_glass::{app, context::HostCommand, rect, vec2, Context, ImageId, Waker};

    struct Player {
        runtime: Runtime,
        replace: bool,
        video: Option<Video>,
        image: Option<ImageId>,
        count: u32,
        start: Instant,
        cpu: u64,
        peak: usize,
        slept: Option<Instant>,
        wake: Option<Waker>,
    }

    impl app::App for Player {
        fn tray_sleep_delay(&self, _: bool) -> Duration {
            Duration::from_secs(1)
        }

        fn sleep(&mut self, _: &mut Context) {
            self.video.as_mut().unwrap().want(None);
            (self.image, self.slept) = (None, Some(Instant::now()));
        }

        fn minimized_interval(&self) -> Option<Duration> {
            Some(Duration::from_millis(250))
        }

        fn minimized_update(&mut self) {
            if self.slept.is_none_or(|at| at.elapsed() < Duration::from_secs(2)) {
                return;
            }
            let Some(wake) = self.wake.take() else { return };
            let adapter: IDXGIAdapter3 =
                unsafe { CreateDXGIFactory1::<IDXGIFactory1>().unwrap().EnumAdapters1(0).unwrap().cast().unwrap() };
            let (local, shared) = gpu(&adapter).unwrap();
            println!("hidden={} gpu={local} shared={shared}", process().unwrap().1);
            // The decoder worked on the device of the window, and must not keep it.
            assert!(self.video.as_ref().unwrap().worker.idle() && local < 4 << 20, "{local} bytes stay on the card");
            wake.wake();
        }

        fn inspect_graphics(&mut self, snapshot: &dyn Fn() -> app::GraphicsMemory) {
            if self.count == 210 {
                println!("{:?}", snapshot());
            }
        }

        fn woken(&mut self, ctx: &mut Context) {
            if self.slept.is_some() && self.wake.is_none() {
                ctx.show_window_no_activate();
            }
            ctx.request_repaint();
        }

        fn update(&mut self, ctx: &mut Context, _: &app::FrameInfo) {
            if self.slept.is_some() {
                return ctx.window_command(HostCommand::Close);
            }
            if self.video.is_none() {
                if ctx.time < 1.0 {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                println!("baseline={}", process().unwrap().1);
                let wake = ctx.waker().unwrap();
                self.wake = Some(wake.clone());
                let mut video = Video::start(move || wake.wake(), true);
                // As before with GRAVIFY_COPY: a device of its own, and every frame through the memory.
                let device = ctx.graphics_device().filter(|_| std::env::var_os("GRAVIFY_COPY").is_none());
                println!("shared={}", device.is_some());
                video.want(Some(Request::new(&self.runtime, URL.into(), 480).on(device)));
                self.video = Some(video);
            }
            assert!(ctx.time < 30., "decoder timeout");
            ctx.request_repaint_after(Duration::from_secs(2));
            if let Some(frame) = self.video.as_ref().unwrap().frame() {
                assert_eq!((frame.width, frame.height), (270, 480));
                self.image = Some(if self.replace {
                    if let Some(id) = self.image {
                        ctx.remove_image(id);
                    }
                    ctx.add_image(frame.width, frame.height, frame.pixels)
                } else {
                    crate::ui::upload(ctx, self.image, frame)
                });
                self.count += 1;
                let (cpu, private) = process().unwrap();
                if self.count == 30 {
                    self.start = Instant::now();
                    self.cpu = cpu;
                }
                if self.count >= 30 {
                    self.peak = self.peak.max(private);
                }
                if self.count == 210 {
                    let wall = self.start.elapsed().as_secs_f64();
                    println!(
                        "replace={} private={} peak={} cpu={:.3} fps={:.2}",
                        self.replace,
                        private,
                        self.peak,
                        (cpu - self.cpu) as f64 / 100_000. / wall,
                        180. / wall
                    );
                    ctx.hide_window();
                }
            }
            if let Some(id) = self.image {
                let mut p = ctx.background();
                p.cover(rect(0., 0., 1600., 900.), 0., id, vec2(270., 480.), 16.);
                p.cover(rect(665., 210., 270., 480.), 8., id, vec2(270., 480.), 0.);
            }
        }
    }

    let dir = TempDir::new().unwrap();
    let bytes = {
        let _mf = Foundation::start()?;
        generate(&dir.path().join("generated.mp4"))?
    };
    let options = app::Options { size: (1600., 900.), ..Default::default() };
    let path = dir.path().to_owned();
    app::run_isolated(options, move || {
        let runtime = runtime(&path);
        runtime.picture_service().cache().put(&DiskCache::key_for_url(URL), &bytes);
        Player {
            runtime,
            replace: std::env::var_os("GRAVIFY_REPLACE").is_some(),
            video: None,
            image: None,
            count: 0,
            start: Instant::now(),
            cpu: 0,
            peak: 0,
            slept: None,
            wake: None,
        }
    })
    .unwrap();
    Ok(())
}

/// A device on each graphics card, set up as the decoder's own one.
fn devices() -> Vec<windows::Win32::Graphics::Direct3D11::ID3D11Device> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::{Direct3D::D3D_DRIVER_TYPE_UNKNOWN, Direct3D11::*};
    let mut all = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return all };
        for card in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            let mut device = None;
            let desc = card.GetDesc1().unwrap();
            let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let (kind, none) = (D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default());
            let made =
                D3D11CreateDevice(&card, kind, none, flags, None, D3D11_SDK_VERSION, Some(&mut device), None, None);
            if made.is_ok() && desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                eprintln!("maker {:#x}", desc.VendorId);
                all.extend(device);
            }
        }
    }
    all
}

/// The window may keep the last picture, or only get round to dropping it, long after the decoder has gone.
#[test]
fn a_picture_on_the_card_outlives_its_decoder() -> Result<()> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let dir = TempDir::new().unwrap();
    let bytes = {
        let _mf = Foundation::start()?;
        generate(&dir.path().join("generated.mp4"))?
    };
    let rt = runtime(dir.path());
    rt.picture_service().cache().put(&DiskCache::key_for_url(URL), &bytes);
    // Without COM on this thread the decoder takes the last of it away. With it as on the thread of the window.
    for (device, window) in devices().iter().flat_map(|d| [(d, false), (d, true)]) {
        if window {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? }
        }
        for round in 0..4 {
            let (tx, rx) = mpsc::channel();
            let wake = move || {
                let _ = tx.send(());
            };
            let mut video = Video::start(wake, true);
            video.want(Some(Request::new(&rt, URL.into(), 480).on(Some(device.clone()))));
            let mut kept = Vec::new();
            for _ in 0..1 + round % 3 {
                rx.recv_timeout(Duration::from_secs(60)).unwrap();
                kept.push(video.frame().unwrap());
            }
            let on_card = kept.iter().filter(|f| f.surface.is_some()).count();
            if round == 0 {
                eprintln!("{on_card} of {} stay on the card", kept.len());
            }
            video.want(None);
            let deadline = Instant::now() + Duration::from_secs(10);
            while !video.worker.idle() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(video.worker.idle());
            std::thread::sleep(Duration::from_millis(50));
            if round % 2 == 0 {
                drop(video);
                drop(kept);
            } else {
                drop(kept);
                drop(video);
            }
        }
        if window {
            unsafe { CoUninitialize() };
        }
    }
    Ok(())
}
