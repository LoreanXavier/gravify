//! Runs an app without a window: scripted input, fixed time steps, pixels
//! back. Use it for tests and to render screenshots.

use crate::app::{App, FrameInfo, FrameTimes, Peaks, run_ui};
use crate::context::Context;
use crate::geometry::vec2;
use crate::gpu::{Gpu, Offscreen, Renderer};
use crate::input::Event;

/// What the pictures are drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    /// The library that Linux and macOS draw with.
    Wgpu,
    /// Only on Windows, where windows use it.
    Direct3d11,
}

impl Card {
    /// `RUST_GLASS_BACKEND`, or else wgpu where there is one, so that pictures are the same on every system.
    fn asked() -> Self {
        let wgpu = cfg!(glass_wgpu) && std::env::var("RUST_GLASS_BACKEND").as_deref() != Ok("d3d11");
        if wgpu { Self::Wgpu } else { Self::Direct3d11 }
    }
}

/// An app host without a window, for tests and screenshots.
///
/// It still needs a GPU. Time only moves when you call [`Headless::step`].
pub struct Headless {
    /// The window state, for reading what widgets did.
    pub ctx: Context,
    gpu: Gpu,
    renderer: Renderer,
    target: Offscreen,
    see_through: bool,
    size: (u32, u32),
    ppp: f32,
    time: f64,
    /// Timings of the last frame.
    pub info: FrameInfo,
    /// CPU time for image and glyph uploads, included in encode_ms.
    pub upload_ms: f32,
    peaks: Peaks,
    on_demand: bool,
    /// The last frame was not drawn yet.
    pending: bool,
}

impl Headless {
    /// Creates a host that renders `width` by `height` pixels at
    /// `pixels_per_point`.
    ///
    /// # Errors
    ///
    /// Returns an error when no graphics adapter is available.
    pub fn new(width: u32, height: u32, pixels_per_point: f32) -> Result<Self, String> {
        Self::with(width, height, pixels_per_point, false)
    }

    /// The same for an app that is [`see_through`](App::see_through). The
    /// renderer keeps other formats then, and [`Self::pixels`] are clear where
    /// the desktop would show, with their color multiplied by the opacity.
    ///
    /// # Errors
    ///
    /// Returns an error when no graphics adapter is available.
    pub fn new_see_through(width: u32, height: u32, pixels_per_point: f32) -> Result<Self, String> {
        Self::with(width, height, pixels_per_point, true)
    }

    fn with(width: u32, height: u32, ppp: f32, see_through: bool) -> Result<Self, String> {
        Self::on(Card::asked(), width, height, ppp, see_through)
    }

    /// The same as [`Self::new`] and, with `see_through`, [`Self::new_see_through`], on a certain card.
    ///
    /// # Errors
    ///
    /// Returns an error when it is not to be had here.
    pub fn on(card: Card, width: u32, height: u32, ppp: f32, see_through: bool) -> Result<Self, String> {
        // `RUST_GLASS_SOFTWARE`: the processor draws, which shows how much work a frame is on every computer alike.
        // One device for the process. Drivers crash when tests open and close devices on several threads at once.
        type Opened = std::sync::OnceLock<Result<Gpu, String>>;
        static GPUS: [Opened; 2] = [const { Opened::new() }; 2];
        let gpu = GPUS[card as usize].get_or_init(|| {
            let software = std::env::var_os("RUST_GLASS_SOFTWARE").is_some_and(|v| v != "0");
            // Match `Options::default().low_power`: on Windows, let the system / high-performance GPU draw.
            let low_power = !cfg!(windows);
            Gpu::bare(card, software, low_power)
        });
        let gpu = gpu.clone()?;
        let target = Offscreen::new(&gpu, width, height);
        let renderer = Renderer::new(&gpu, target.format(), see_through)?;
        let mut ctx = Context::new();
        ctx.quality = crate::Quality::Full;
        #[cfg(windows)]
        {
            ctx.device = gpu.device();
        }
        Ok(Self {
            ctx,
            gpu,
            renderer,
            target,
            see_through,
            size: (width, height),
            ppp,
            time: 0.0,
            info: FrameInfo::default(),
            upload_ms: 0.,
            peaks: Peaks::default(),
            on_demand: std::env::var("RUST_GLASS_DRAW").is_ok_and(|v| v == "on-demand"),
            pending: false,
        })
    }

    /// Draws a frame only when [`Self::pixels`] asks for it. The app runs every frame as before. For computers without
    /// a graphics card, where drawing takes a hundred times longer than everything else. `RUST_GLASS_DRAW=on-demand`
    /// switches it on from outside. Returns what was set before.
    pub fn set_on_demand(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.on_demand, on)
    }

    fn draw(&mut self) {
        self.renderer.render(&self.ctx.paint.data, self.target.target(), self.size.0, self.size.1);
        self.pending = false;
    }

    /// Change the viewport without recreating the UI, textures, or clock.
    pub fn resize(&mut self, width: u32, height: u32) {
        if self.size == (width, height) {
            return;
        }
        self.size = (width, height);
        self.target = Offscreen::new(&self.gpu, width, height);
    }

    /// Returns the name and backend of the GPU in use.
    pub fn describe(&self) -> String {
        self.gpu.describe()
    }

    /// Advances time by `dt` seconds, runs one frame of `app` with `events` and
    /// renders it.
    pub fn step(&mut self, app: &mut dyn App, dt: f64, events: &[Event]) {
        self.time += dt;
        let ppp = self.ppp * app.zoom();
        let size = vec2(self.size.0 as f32, self.size.1 as f32) / ppp;
        let t0 = std::time::Instant::now();
        run_ui(&mut self.ctx, app, &self.info, size, ppp, self.time, events);
        self.info.ui_ms = t0.elapsed().as_secs_f32() * 1000.0;
        // Count all CPU submission work, including glyph and cover uploads.
        let t1 = std::time::Instant::now();
        for u in self.ctx.uploads.drain(..) {
            self.renderer.upload_image(u);
        }
        self.renderer.upload_atlas(&mut self.ctx.text);
        for id in self.ctx.removed_images.drain(..) {
            self.renderer.remove_image(id);
        }
        self.upload_ms = t1.elapsed().as_secs_f32() * 1000.;
        if self.on_demand {
            self.pending = true;
            // Sends the uploads off, which would pile up otherwise.
            self.gpu.flush();
        } else {
            self.draw();
        }
        self.info.encode_ms = t1.elapsed().as_secs_f32() * 1000.0;
        self.gpu.wait();
        let stats = self.renderer.poll_stats();
        self.ctx.apply_stats(stats);
        self.info.gpu = *self.renderer.stats();
        let last = FrameTimes {
            ui_ms: self.info.ui_ms,
            encode_ms: self.info.encode_ms,
            gpu_ms: self.info.gpu.gpu_ms_last,
            interval_ms: (dt * 1000.0) as f32,
        };
        self.info.last = last;
        self.info.peak = self.peaks.add(self.time, last);
    }

    /// What happens to a window that is closed for a while and then opened again: everything on the
    /// graphics card goes, and the app loads its images again.
    pub fn sleep(&mut self, app: &mut dyn App) {
        if self.pending {
            self.draw();
        }
        self.ctx.forget_drawing();
        app.sleep(&mut self.ctx);
        self.renderer = Renderer::new(&self.gpu, self.target.format(), self.see_through).expect("a renderer like the one before");
        app.awake(&mut self.ctx);
    }

    /// Runs frames of 1/60 second until nothing animates any more, for at most
    /// `max` seconds. Frames asked for later with
    /// [`Context::request_repaint_after`](crate::Context::request_repaint_after)
    /// count too, as long as they fall before the end.
    pub fn settle(&mut self, app: &mut dyn App, max: f64) {
        let end = self.time + max;
        let mut quiet = 0;
        while self.time < end && quiet < 6 {
            self.step(app, 1.0 / 60.0, &[]);
            let waiting = self.ctx.repaint_deadline().is_some_and(|at| at <= end);
            quiet = if self.ctx.wants_repaint() || waiting { 0 } else { quiet + 1 };
        }
    }

    /// Draws every frame in full when `on`, instead of only the part that
    /// changed. Use it to time how long a whole frame takes.
    pub fn set_full_redraw(&mut self, on: bool) {
        self.renderer.set_full_redraw(on);
    }

    /// Draws the inside of large blurred glass at half resolution when `on`,
    /// the default. Turn it off to compare with a frame drawn at full
    /// resolution everywhere.
    pub fn set_half_resolution(&mut self, on: bool) {
        self.renderer.set_half_resolution(on);
    }

    /// Returns `true` if the last frame was drawn only in part, because the
    /// rest did not change.
    pub fn last_frame_partial(&self) -> bool {
        let (w, h) = (self.size.0.next_multiple_of(32) as u64, self.size.1.next_multiple_of(32) as u64);
        self.info.gpu.redrawn_px < w * h
    }

    /// Returns the pixels of the last frame, row by row, in RGBA order with 8
    /// bits per channel.
    pub fn pixels(&mut self) -> Vec<u8> {
        if self.pending {
            self.draw();
        }
        self.target.read(&self.gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;

    /// Glass over stripes, clear or blurred.
    struct Pane(f32);
    impl App for Pane {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            for i in 0..20 {
                ctx.background().fill(Rect::from_min_size(vec2(i as f32 * 20., 0.), vec2(9., 200.)), 0., Color::WHITE);
            }
            let mut g = Glass::new(Rect::from_min_size(vec2(60., 40.), vec2(260., 120.)), 20., Material { blur: self.0, ..ctx.theme.regular });
            ctx.prepare_glass(Id::new("pane"), &mut g, false);
            ctx.background().glass(&g)
        }
    }

    #[test]
    fn a_frame_drawn_on_demand_looks_the_same() {
        let picture = |on_demand: bool| {
            let mut h = Headless::new(400, 200, 1.).unwrap();
            h.set_on_demand(on_demand);
            for _ in 0..4 {
                h.step(&mut Pane(0.), 1. / 60., &[]);
            }
            assert_eq!(h.pending, on_demand);
            let first = h.pixels();
            h.step(&mut Pane(0.), 1. / 60., &[]);
            h.sleep(&mut Pane(0.));
            assert!(!h.pending);
            (first, h.pixels())
        };
        let drawn = picture(false);
        assert!(drawn.0.iter().any(|&p| p != drawn.0[0]));
        assert!(drawn == picture(true));
    }
    /// Before a window takes a picture, the host asks what changed. macOS takes none for a window that is not on the
    /// screen yet, and every window starts like that. It used to stay black.
    #[test]
    fn what_a_hidden_window_did_not_take_is_drawn_once_it_is_there() {
        let mut shown = Headless::new(400, 200, 1.).unwrap();
        shown.step(&mut Pane(0.), 1. / 60., &[]);
        let mut late = Headless::new(400, 200, 1.).unwrap();
        late.set_on_demand(true);
        late.step(&mut Pane(0.), 1. / 60., &[]);
        assert!(late.renderer.changed(&late.ctx.paint.data, 400, 200));
        assert!(late.renderer.changed(&late.ctx.paint.data, 400, 200), "nobody has seen it");
        assert!(late.pixels() == shown.pixels());
        assert!(!late.renderer.changed(&late.ctx.paint.data, 400, 200), "now they have");
    }

    fn drawn(host: &mut Headless, blur: f32) -> Vec<u8> {
        for _ in 0..120 {
            host.step(&mut Pane(blur), 0.016, &[]);
        }
        host.pixels()
    }

    /// Shapes, pictures, text and glass, all of it moving, so that most frames are drawn in part.
    #[cfg(all(windows, glass_wgpu))]
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn both_cards_draw_the_same() {
        struct Page(Option<crate::ImageId>, u32);
        impl App for Page {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                self.1 += 1;
                let n = self.1 as f32;
                let tone = |i: u32| (i * 37 + self.1 * 3) as u8;
                let pixels = |size: u32| (0..size * size).flat_map(|i| [tone(i), tone(i / 7), 90, 255]).collect::<Vec<_>>();
                // Every third frame a video goes on, whose smaller levels the card makes.
                if self.1 % 3 == 1 {
                    self.0 = Some(ctx.upload_rgba(self.0, 64, 64, pixels(64)));
                }
                let id = self.0.unwrap();
                let (all, regular) = (ctx.screen, ctx.theme.regular);
                let text = ctx.layout_text("Quick brown fox 0123", &TextStyle::new(18.));
                let mut p = ctx.background();
                p.gradient(all, 0., Color::hex(0x4a1fa8), Color::hex(0x101820), vec2(0.3, 1.));
                for i in 0..6 {
                    let at = vec2(20. + i as f32 * 60., 20. + (n * 2.3 + i as f32 * 31.) % 120.);
                    p.shadow(Rect::from_min_size(at, vec2(50., 50.)), 8., 9., Color::black(0.5));
                    p.image(Rect::from_min_size(at, vec2(50., 41.)), 8., id, Rect::from_min_size(Vec2::ZERO, vec2(1., 1.)), Color::WHITE);
                }
                p.text(vec2(30., 90.), &text, Color::WHITE);
                p.clip_rounded(Rect::from_min_size(vec2(250., 100.), vec2(120., 70.)), 16., 2., |p| {
                    p.fill(all, 0., Color::hex(0x1db954));
                });
                for (i, blur) in [0.5, 24.].into_iter().enumerate() {
                    let at = vec2(40. + n + i as f32 * 150., 50.);
                    let mut g = Glass::new(Rect::from_min_size(at, vec2(130., 100.)), 20., Material { blur, ..regular });
                    ctx.prepare_glass(Id::new(("pane", i)), &mut g, false);
                    ctx.background().glass(&g);
                }
            }
        }
        for see_through in [false, true] {
            for ppp in [1., 1.5] {
                let run = |card| {
                    let mut host = Headless::on(card, 400, 200, ppp, see_through).unwrap();
                    assert_eq!(host.describe().contains("Direct3D 11"), card == Card::Direct3d11);
                    let mut page = Page(None, 0);
                    let mut frame = |n| {
                        host.step(&mut page, 0.016, &[]);
                        (n % 10 == 9).then(|| host.pixels())
                    };
                    (0..60).filter_map(&mut frame).collect::<Vec<_>>()
                };
                for (n, (a, b)) in run(Card::Wgpu).iter().zip(&run(Card::Direct3d11)).enumerate() {
                    let off = |by| a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > by).count();
                    assert!(a.iter().any(|p| *p != a[0]), "nothing was drawn");
                    println!("see through {see_through}, {ppp}, {n}: {} of {} differ", off(0), a.len());
                    assert!(off(2) == 0 && off(1) < a.len() / 1000, "{} by more than 1, {} than 2", off(1), off(2));
                }
            }
        }
    }

    /// The corners of a plate are cut before it leans, so they stay on its outline.
    #[cfg(all(windows, glass_wgpu))]
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn a_leaning_plate_has_round_corners_on_both_cards() {
        const PLATE: Rect = Rect { min: Vec2 { x: 60., y: 60. }, max: Vec2 { x: 340., y: 340. } };
        const EYE: f32 = 1000.;
        struct Page(Option<crate::ImageId>, Vec2, f32);
        impl App for Page {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                ctx.clear_color = Color::black(1.);
                let id = *self.0.get_or_insert_with(|| ctx.add_image(8, 8, vec![255; 256]));
                let all = Rect::from_min_size(Vec2::ZERO, vec2(1., 1.));
                ctx.background().leaning(PLATE, self.2, id, all, Color::WHITE, self.1, EYE, 0.2, 0.);
            }
        }
        // Where a point of the plate is on the screen, as in shape.wgsl.
        let seen = |p: Vec2, lean: Vec2| {
            let d = p - PLATE.center();
            let (x, back) = (d.x * lean.y.cos(), -d.x * lean.y.sin());
            let (y, z) = (d.y * lean.x.cos() - back * lean.x.sin(), d.y * lean.x.sin() + back * lean.x.cos());
            PLATE.center() + vec2(x, y) * (1. / (1. - z / EYE))
        };
        for ppp in [1., 1.5] {
            for lean in [Vec2::ZERO, vec2(0.2, -0.14), vec2(-0.1, 0.2)] {
                let run = |card, radius| {
                    let side = (400. * ppp) as u32;
                    let mut host = Headless::on(card, side, side, ppp, false).unwrap();
                    host.step(&mut Page(None, lean, radius), 0.016, &[]);
                    (host.pixels(), side as usize)
                };
                let (a, side) = run(Card::Wgpu, 40.);
                let (b, _) = run(Card::Direct3d11, 40.);
                assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 2), "the cards differ at {lean:?}");
                let (sharp, _) = run(Card::Direct3d11, 0.);
                for (u, v) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)] {
                    let corner = PLATE.min + vec2(u * PLATE.width(), v * PLATE.height());
                    let inwards = vec2(1. - 2. * u, 1. - 2. * v);
                    let at = |pixels: &[u8], deep: f32| {
                        let p = seen(corner + inwards * deep, lean) * ppp;
                        pixels[4 * (p.y as usize * side + p.x as usize)]
                    };
                    // The arc of a radius of 40 crosses the diagonal 11.7 from each edge.
                    assert!(at(&sharp, 4.) > 250 && at(&b, 4.) < 5 && at(&b, 9.) < 5, "{lean:?}, {u} {v} is not cut");
                    assert!(at(&b, 15.) > 250, "{lean:?}, {u} {v}: too much is cut");
                }
            }
        }
    }

    /// A video decoder that works on the same device leaves its pictures there.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn a_video_on_the_card_looks_like_one_from_memory() {
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};
        const SIZE: (u32, u32) = (100, 60);
        struct Page(crate::ImageId);
        impl App for Page {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                let mut p = ctx.background();
                p.cover(Rect::from_min_size(Vec2::ZERO, vec2(200., 100.)), 0., self.0, vec2(100., 60.), 16.);
                p.cover(Rect::from_min_size(vec2(20., 20.), vec2(100., 60.)), 8., self.0, vec2(100., 60.), 0.);
            }
        }
        let color = |x: u32, y: u32| [(x * 2) as u8, (y * 4) as u8, if (x / 5 + y / 5) % 2 == 0 { 220 } else { 30 }];
        let kept = std::sync::Arc::new(());
        let run = |on_card: bool| {
            let mut host = Headless::on(Card::Direct3d11, 200, 100, 1., false).unwrap();
            let id = if on_card {
                // The second of two pictures, in a texture with room to spare as decoders have. The last byte means nothing.
                let wide = (0..64).flat_map(|y| (0..128).map(move |x| (x, y)));
                let bytes: Vec<u8> = wide.flat_map(|(x, y)| { let [r, g, b] = color(x, y); [b, g, r, 7] }).collect();
                let empty = vec![0u8; bytes.len()];
                let data = [&empty, &bytes].map(|b| D3D11_SUBRESOURCE_DATA { pSysMem: b.as_ptr().cast(), SysMemPitch: 128 * 4, SysMemSlicePitch: 0 });
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: 128,
                    Height: 64,
                    MipLevels: 1,
                    ArraySize: 2,
                    Format: DXGI_FORMAT_B8G8R8X8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..Default::default()
                };
                let mut texture = None;
                unsafe { host.ctx.graphics_device().unwrap().CreateTexture2D(&desc, Some(data.as_ptr()), Some(&mut texture)).unwrap() };
                let surface = crate::context::VideoSurface { texture: texture.unwrap(), slice: 1, keep: Box::new(kept.clone()) };
                host.ctx.upload_surface(None, SIZE.0, SIZE.1, surface)
            } else {
                let small = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y)));
                let bytes = small.flat_map(|(x, y)| { let [r, g, b] = color(x, y); [r, g, b, 255] }).collect();
                host.ctx.upload_rgba(None, SIZE.0, SIZE.1, bytes)
            };
            host.step(&mut Page(id), 0.016, &[]);
            host.pixels()
        };
        let (card, memory) = (run(true), run(false));
        assert_eq!(std::sync::Arc::strong_count(&kept), 1, "the decoder does not get its picture back");
        assert!(memory.iter().any(|v| *v > 200));
        let off = card.iter().zip(&memory).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(off <= Some(1), "{off:?} off");
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn glass_that_turns_clear_reads_the_sharp_backdrop() {
        for see_through in [false, true] {
            let new = || Headless::with(400, 200, 1., see_through).unwrap();
            let (clear, blurred) = (drawn(&mut new(), 0.5), drawn(&mut new(), 24.));
            assert_ne!(clear, blurred);
            let mut host = new();
            for (blur, wanted) in [(24., &blurred), (0.5, &clear), (24., &blurred), (0.5, &clear)] {
                let off = drawn(&mut host, blur).iter().zip(wanted).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(off <= Some(1), "blur {blur}, see through {see_through}: {off:?} off");
            }
        }
    }

    /// Of a large shape only the part in its clip is handed to the graphics card. That part looks like it does without one,
    /// and nothing of the shape is beside it.
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn a_large_shape_that_is_cut_loses_only_what_is_cut_off() {
        const KINDS: usize = 13;
        const SIDE: f32 = 300.;
        struct Page(crate::ImageId, usize, Rect);
        impl App for Page {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                let (image, all) = (self.0, Rect::from_min_size(Vec2::ZERO, vec2(1., 1.)));
                let area = Rect::from_min_size(vec2(20.3, 15.6), vec2(255., 262.4));
                let (white, blue) = (Color::white(0.8), Color::hex(0x2040ff));
                let text = ctx.text.layout("Wide", &TextStyle::new(130.));
                let mut p = ctx.background();
                p.clip = self.2;
                match self.1 {
                    0 => p.fill(area, 40., white),
                    1 => p.fill(area, Corner::Radii([60., 0., 20., 90.]), white),
                    2 => p.stroke(area, 40., 7., white),
                    3 => p.shadow(area, 20., 30., white),
                    4 => p.gradient(area, 20., white, blue, vec2(0.3, 0.7)),
                    5 => p.image(area, 40., image, all, white),
                    6 => p.image(area, 0., image, Rect::from_min_size(vec2(0.2, 0.3), vec2(0.5, 0.4)), white),
                    7 => p.cover(area, 0., image, vec2(8., 8.), 16.),
                    8 => p.arc(area.center(), 110., 12., 0.4, 4., white, blue),
                    9 => p.line(area.min, area.max, 9., white),
                    10 => p.waves(area, 0.5, [0.; 4]),
                    11 => p.text(vec2(10., 60.), &text, white),
                    _ => {
                        let mask = p.add_mask(area.shrink(30.), 50., false, Default::default());
                        p.with_mask(mask, |p| p.fill(area, 10., white));
                    }
                }
            }
        }
        for ppp in [1., 1.25, 2.] {
            let side = (SIDE * ppp) as usize;
            for kind in 0..KINDS {
                let mut host = Headless::new(side as u32, side as u32, ppp).unwrap();
                host.ctx.clear_color = Color::black(1.);
                let bytes = (0..64u32).flat_map(|i| [(i * 4) as u8, (255 - i * 3) as u8, (i % 8 * 30) as u8, 255]).collect();
                let image = host.ctx.add_image(8, 8, bytes);
                let mut draw = |clip| {
                    host.step(&mut Page(image, kind, clip), 0.016, &[]);
                    host.pixels()
                };
                let whole = draw(Rect::from_min_size(Vec2::ZERO, vec2(SIDE, SIDE)));
                assert!(whole.chunks(4).any(|p| p[0] > 60), "kind {kind} shows nothing");
                // A strip at each edge, one across the middle, a corner, a spot in it, and one that lies beside it.
                for (x, y, w, h) in [
                    (0., 0., 34.4, 300.),
                    (250.2, 0., 50., 300.),
                    (0., 0., 300., 33.3),
                    (0., 260.7, 300., 40.),
                    (0., 140.5, 300., 3.),
                    (200., 200., 100., 100.),
                    (130.5, 120.5, 41., 47.),
                    (290., 0., 10., 300.),
                ] {
                    let clip = Rect::from_min_size(vec2(x, y), vec2(w, h));
                    let cut = draw(clip);
                    for (i, (a, b)) in cut.chunks(4).zip(whole.chunks(4)).enumerate() {
                        let at = vec2((i % side) as f32 + 0.5, (i / side) as f32 + 0.5) * (1. / ppp);
                        // A pixel whose middle lies on an edge belongs to what ends there.
                        let inside = at.x > clip.min.x && at.y > clip.min.y && at.x <= clip.max.x && at.y <= clip.max.y;
                        let wanted = if inside { b } else { &[0, 0, 0, 255] };
                        let off = a.iter().zip(wanted).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                        // The waves are sharp and have a noise over them, which rounds the other way here and there.
                        assert!(off <= if kind == 10 { 3 } else { 1 }, "kind {kind} at {at:?} in {clip:?}, {ppp}: {a:?} instead of {wanted:?}");
                    }
                }
            }
        }
    }

    /// A page that scrolls below glass, over layers as large as the window that seldom change.
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn what_lies_still_below_a_page_looks_the_same_when_it_is_kept() {
        struct Layers(crate::ImageId, u32);
        impl App for Layers {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                self.1 += 1;
                let (all, n) = (ctx.screen, self.1);
                let top = if n < 60 { Color::hex(0x4a1fa8) } else { Color::hex(0x1f6ea8) };
                let mut p = ctx.background();
                p.image(all, 0., self.0, Rect::from_min_size(Vec2::ZERO, vec2(1., 1.)), Color::WHITE);
                p.gradient(all, 0., top.fade(0.4), Color::black(0.6), vec2(0.3, 1.));
                p.gradient(all, 0., Color::black(0.3), Color::black(0.), vec2(0., 1.));
                for i in 0..12 {
                    let y = i as f32 * 40. - (n % 90) as f32 * 1.7;
                    p.shadow(Rect::from_min_size(vec2(20., y), vec2(300., 30.)), 8., 6., Color::black(0.4));
                    p.fill(Rect::from_min_size(vec2(20., y), vec2(300., 30.)), 8., Color::white(0.1 + 0.05 * i as f32));
                }
                let mut g = Glass::new(Rect::from_min_size(vec2(60., 40.), vec2(200., 110.)), 20., ctx.theme.regular);
                ctx.prepare_glass(Id::new("pane"), &mut g, false);
                ctx.background().glass(&g)
            }
        }
        for see_through in [false, true] {
            let run = |full: bool| {
                let mut host = Headless::with(400, 200, 1., see_through).unwrap();
                host.set_full_redraw(full);
                let pixels = (0..16u32).flat_map(|i| [(i * 16) as u8, (255 - i * 9) as u8, 120, 255]).collect();
                let mut page = Layers(host.ctx.add_image(4, 4, pixels), 0);
                let mut out = Vec::new();
                for n in 0..100 {
                    // The light of the glass follows the pointer.
                    host.step(&mut page, 0.016, &[Event::PointerMoved(vec2(n as f32 * 4., 30.))]);
                    out.push((host.pixels(), host.info.gpu.kept));
                }
                out
            };
            let (kept, whole) = (run(false), run(true));
            assert!(kept[40].1 == 3 && kept[90].1 == 3 && whole.iter().all(|f| f.1 == 0), "{} {}", kept[40].1, kept[90].1);
            for (n, (a, b)) in kept.iter().zip(&whole).enumerate() {
                let off = a.0.iter().zip(&b.0).map(|(a, b)| a.abs_diff(*b)).filter(|v| *v > 0);
                let (count, most) = off.fold((0, 0), |(n, most), v| (n + 1, most.max(v)));
                assert!(count == 0, "frame {n}, see through {see_through}: {count} values are up to {most} off");
            }
        }
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn a_window_looks_the_same_after_it_was_closed() {
        #[derive(Default)]
        struct Page(Option<crate::ImageId>, u8);
        impl Page {
            fn load(&mut self, ctx: &mut Context) {
                self.0 = Some(ctx.add_image(2, 2, [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255; 4]].concat()));
            }
        }
        impl App for Page {
            fn sleep(&mut self, _: &mut Context) {
                self.0 = None;
                self.1 += 1
            }
            fn awake(&mut self, ctx: &mut Context) {
                self.load(ctx)
            }
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                let mut p = ctx.background();
                p.image(Rect::from_min_size(vec2(4., 4.), vec2(60., 60.)), 8., self.0.unwrap(), Rect::from_min_size(Vec2::ZERO, vec2(1., 1.)), Color::WHITE);
                p.icon(vec2(100., 30.), 24., Icon::Play, Color::WHITE);
                let l = ctx.text.layout("After a while", &TextStyle::new(16.));
                ctx.background().text(vec2(80., 60.), &l, Color::WHITE);
            }
        }
        let (mut host, mut page) = (Headless::new(240, 90, 1.).unwrap(), Page::default());
        host.ctx.clear_color = Color::black(1.);
        // Numbers of images go on where they were.
        for _ in 0..3 {
            let id = host.ctx.add_image(1, 1, vec![0; 4]);
            host.ctx.remove_image(id)
        }
        page.load(&mut host.ctx);
        host.step(&mut page, 0.016, &[]);
        let before = host.pixels();
        assert!(before.iter().filter(|v| **v > 200).count() > 9000);
        for n in 1..4 {
            // One that arrives meanwhile has nowhere to go.
            host.ctx.add_image(1, 1, vec![9; 4]);
            host.sleep(&mut page);
            assert_eq!(page.1, n);
            host.step(&mut page, 0.016, &[]);
            assert!(host.pixels() == before, "round {n}");
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires hardware rendering"]
fn canvas_upload_and_rounded_clipping() {
    use crate::prelude::*;
    struct Page {
        id: Option<ImageId>,
        tone: u8,
        width: u32,
    }
    impl App for Page {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            ctx.clear_color = Color::hex(0x111111);
            let mut bytes = Vec::new();
            for y in 0..128 {
                for x in 0..self.width {
                    let stripe = if (x / 4 + y / 4) % 2 == 0 { 220 } else { 30 };
                    bytes.extend_from_slice(&[self.tone, stripe, 120, 255]);
                }
            }
            let id = ctx.upload_rgba(self.id, self.width, 128, bytes);
            self.id = Some(id);
            let mut p = ctx.background();
            let size = vec2(self.width as f32, 128.);
            let corners = Corner::Radii([44., 0., 28., 8.]);
            p.cover(rect(0., 0., 480., 240.), 0., id, size, 16.);
            p.shadow(rect(24., 24., 192., 192.), corners, 16., Color::black(0.8));
            p.cover(rect(24., 24., 192., 192.), corners, id, size, 0.);
            p.stroke(rect(24., 24., 192., 192.), corners, 2., Color::WHITE);
            let stops = [(0., Color::hex(0x162b4a)), (0.4, Color::hex(0x465baf)), (1., Color::hex(0xa942b9))];
            p.clip_rounded(rect(248., 24., 208., 88.), corners, 4., |p| {
                p.linear_gradient(rect(248., 24., 208., 88.), 0., vec2(0., 0.), vec2(1., 0.), &stops);
            });
            p.radial_gradient(rect(248., 128., 208., 88.), corners, vec2(0.5, 0.5), vec2(0.6, 0.7), &stops);
        }
    }
    let mut host = Headless::new(480, 240, 1.).unwrap();
    let mut page = Page { id: None, tone: 40, width: 128 };
    host.step(&mut page, 0.016, &[]);
    let id = page.id.unwrap();
    let texture = host.renderer.test_texture(id).unwrap();
    assert_eq!(texture.1, 8);
    let before = host.pixels();
    page.tone = 230;
    host.step(&mut page, 0.016, &[]);
    let after = host.pixels();
    assert_eq!(host.renderer.test_texture(id), Some(texture));
    assert_eq!(page.id, Some(id));
    let pixel = |x: usize, y: usize| 4 * (y * 480 + x);
    if let Some(dir) = std::env::var_os("RUST_GLASS_SNAPSHOT_DIR") {
        std::fs::write(std::path::PathBuf::from(dir).join("canvas.rgba"), &after).unwrap();
    }
    // The left margin contains the card's black shadow. Sample the
    // unobscured right margin for the background's red channel.
    for i in [pixel(90, 90), pixel(470, 125)] {
        assert!(before[i] < 50 && after[i] > 220, "sample {i}: {} -> {}",before[i],after[i]);
        assert!(after[i] > before[i]);
    }
    assert!(after[pixel(25, 25) + 1].abs_diff(after[pixel(30, 25) + 1]) < 20);
    assert!(after[pixel(212, 27) + 1].abs_diff(after[pixel(208, 27) + 1]) > 140);
    assert!(after[pixel(270, 80)] < after[pixel(430, 80)]);
    assert!(after[pixel(352, 172)] < after[pixel(420, 172)]);
    page.width = 97;
    host.step(&mut page, 0.016, &[]);
    assert_eq!(page.id, Some(id));
    assert_ne!(host.renderer.test_texture(id), Some(texture));
    host.renderer.remove_image(id);
    assert!(host.renderer.test_texture(id).is_none());
}
