//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

#[cfg(all(test, windows))]
pub(crate) mod memory_probe;

#[cfg(target_os = "macos")]
mod mac_bar;
#[cfg(windows)]
mod covered;
#[cfg(windows)]
mod mini;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
pub use mini::MiniWindow;

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, Window, WindowId};

use crate::clipboard::Clipboard;
use crate::color::Color;
use crate::context::{Context, Cursor, HostCommand, Waker};
use crate::geometry::{Rect, vec2};
pub use crate::gpu::{FrameStats, GraphicsMemory, Quality};
use crate::gpu::{Acquired, Gpu, Output as Format, Renderer, Screen};
use crate::input::{Event, Key, Modifiers};

/// Timings of recent frames, passed to [`App::update`].
///
/// `ui_ms`, `encode_ms`, `interval_ms` and `gpu.gpu_ms` are smoothed over
/// many frames, which suits a readout. To find a hitch, look at [`Self::last`]
/// and [`Self::peak`], or set the environment variable `RUST_GLASS_TRACE` to a
/// file name to have every frame written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    /// Current native window state for the caption controls.
    pub maximized: bool,
    /// Borderless fullscreen is active.
    pub fullscreen: bool,
    /// Windows high-contrast caption colors are requested.
    pub high_contrast: bool,
    /// Width at the left, in UI points, of the buttons that macOS draws into the app's own top bar. See
    /// [`Options::mac_bar`]. 0 elsewhere and in full screen, where they are gone.
    pub system_buttons: f32,
    /// The native Alt menu command arrived since the previous frame.
    pub open_menu: bool,
    /// Time spent in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time spent sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// What the renderer did.
    pub gpu: FrameStats,
    /// Time between frames while animating, in milliseconds.
    pub interval_ms: f32,
    /// The last frame, not smoothed.
    pub last: FrameTimes,
    /// The slowest values of the frames in the last two seconds.
    pub peak: FrameTimes,
    /// Frames per second of the display the window is on, 0 while unknown.
    pub refresh_hz: f32,
}

/// Timings of one frame, or the largest of several. See [`FrameInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Time in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// GPU time in milliseconds, where the GPU can measure it. The GPU
    /// reports it a frame or two late.
    pub gpu_ms: Option<f32>,
    /// Time since the frame before, in milliseconds. 0 after an idle gap.
    pub interval_ms: f32,
}

impl FrameTimes {
    fn max(self, o: FrameTimes) -> FrameTimes {
        FrameTimes {
            ui_ms: self.ui_ms.max(o.ui_ms),
            encode_ms: self.encode_ms.max(o.encode_ms),
            gpu_ms: match (self.gpu_ms, o.gpu_ms) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            interval_ms: self.interval_ms.max(o.interval_ms),
        }
    }
}

/// The largest timings of the last two seconds.
#[derive(Default)]
pub(crate) struct Peaks(VecDeque<(f64, FrameTimes)>);

impl Peaks {
    pub(crate) fn add(&mut self, time: f64, t: FrameTimes) -> FrameTimes {
        self.0.push_back((time, t));
        while self.0.front().is_some_and(|(at, _)| time - at > 2.0) {
            self.0.pop_front();
        }
        self.0.iter().fold(FrameTimes::default(), |m, (_, t)| m.max(*t))
    }
}

/// Your application. [`run`] calls it to draw each frame.
pub trait App {
    /// Return Some while the always-on-top Windows player should be open.
    /// Changes to revision repaint it. Setup and shared fonts belong to the main view.
    #[cfg(windows)]
    fn mini_window(&self) -> Option<MiniWindow> { None }
    /// The player's own state, events, scale and frame. Image IDs are shared.
    #[cfg(windows)]
    fn update_mini(&mut self, _ctx: &mut Context, _info: &FrameInfo) {}
    /// Called before the first mini frame. Do not retain a window past close.
    #[cfg(windows)]
    fn mini_created(&mut self, _window: &Window) {}
    /// On a close request or creation failure, clear the open flag. The host
    /// waits for mini_window to return None before accepting a new request.
    #[cfg(windows)]
    fn mini_closed(&mut self) {}
    /// Save these bounds into MiniWindow.frame.placement for the next opening.
    /// Runs before mini_closed, on app-driven dismissal and on host shutdown.
    #[cfg(windows)]
    fn mini_placement(&mut self, _placement: crate::WindowPlacement) {}

    /// Use native window frames unless the application draws its own.
    fn decorations(&self) -> bool { true }
    /// Corner radius of the window in points, for an application that draws its
    /// own frame. Corners stay square when maximized, in full screen and where
    /// the surface cannot be transparent. Read when the window is created.
    fn corner_radius(&self) -> f32 { 0.0 }
    /// Lets the desktop show where [`Context::clear_color`] is not opaque and nothing is painted.
    /// Read when the window is created.
    fn see_through(&self) -> bool { false }
    /// Width in UI points from the left edge that reveals the desktop behind the
    /// window through a native sidebar backdrop on macOS, and whether that backdrop
    /// uses a dark appearance. The rest of the window stays opaque for direct
    /// Metal compositing. Returning `0.0` keeps the whole window opaque.
    fn see_through_left(&self) -> (f32, bool) { (0.0, true) }
    /// Minimum time between scheduled frames. None allows display refresh rate.
    fn frame_limit(&self) -> Option<Duration> { None }
    /// How much larger than usual the interface is drawn. It stops where the window
    /// would have less room than [`Options::min_size`].
    fn zoom(&self) -> f32 { 1.0 }
    /// Opt in to servicing background work without drawing a minimized window.
    fn minimized_interval(&self) -> Option<Duration> { None }
    /// Tear down the Windows device and surface during tray sleep. Return
    /// false for overlays which retain native queue pointers across sleeps.
    #[cfg(windows)]
    fn release_device_on_hide(&self) -> bool { true }
    /// How long to keep a hidden window warm after hiding or tray activity. `quick`
    /// says that the device is back in a fraction of a second, as with Direct3D 11.
    #[cfg(windows)]
    fn tray_sleep_delay(&self, quick: bool) -> Duration { if quick { QUICK_SLEEP_AFTER } else { SLEEP_AFTER } }
    /// Also release the Windows device after a prolonged minimize. The
    /// default keeps the swap chain for immediate taskbar restoration.
    #[cfg(windows)]
    fn release_after_minimize(&self) -> Option<Duration> { None }
    /// Service non-visual work at the interval requested above.
    fn minimized_update(&mut self) {}
    /// The window has been out of sight for a while. Drop images and pages that the
    /// frame it comes back with does not need.
    fn rest(&mut self, _ctx: &mut Context) {}
    /// The app keeps running without a window, so what draws is gone, and with it every image that was
    /// added. Drop their ids, and what else only a window needs.
    fn sleep(&mut self, _ctx: &mut Context) {}
    /// The window is about to be back after [`Self::sleep`]. Load the images again that
    /// [`Self::setup`] loaded.
    fn awake(&mut self, _ctx: &mut Context) {}
    /// Images for the restored frame are still loading. The Windows host
    /// retries without showing the window until this returns false. Clear the
    /// flag on errors too so a missing picture cannot prevent restoration.
    fn loading(&self) -> bool { false }
    /// Retain the host window when native integration needs a live window handle.
    /// Called again when a window that Wayland had to destroy to hide it is back.
    fn host_window(&mut self, window: Arc<Window>) { self.window_created(&window); }
    /// The window is about to be destroyed, because Wayland cannot hide one or the app
    /// ends there. Drop every handle from [`Self::host_window`], or it stays open.
    fn window_dropped(&mut self) {}
    /// A [`Waker`] was used. Runs at once, also while the window is hidden or gets no frames.
    fn woken(&mut self, _ctx: &mut Context) {}
    /// Called last, when the window is gone. Slow goodbyes belong here.
    fn closed(&mut self) {}
    /// Called once, before the first frame. Load images here.
    fn setup(&mut self, _ctx: &mut Context) {}
    /// An optional diagnostic after pending uploads. Taking a snapshot scans all
    /// textures and allocator records. Only invoke the closure on demand.
    fn inspect_graphics(&mut self, _snapshot: &dyn Fn() -> GraphicsMemory) {}
    /// Describes the whole interface for this frame. Runs only when something
    /// changed or an animation is running.
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo);
    /// Called when a file is dropped on the window.
    fn file_dropped(&mut self, _ctx: &mut Context, _path: &std::path::Path) {}
    /// Called when the user closes the window. Return `false` to keep the
    /// app running, for example after hiding the window with
    /// [`Context::hide_window`] to keep it in the tray.
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    /// Called once with the window, after it is created and before it is
    /// shown. It gives the platform handle for calls rust-glass does not make
    /// itself, through `winit::raw_window_handle::HasWindowHandle`.
    fn window_created(&mut self, _window: &winit::window::Window) {}
}

/// An image for the window and the task bar, in RGBA order with 8 bits per
/// channel.
#[derive(Clone, Debug)]
pub struct WindowIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, row by row.
    pub rgba: Vec<u8>,
}

/// Settings of the window opened by [`run`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Opt into a native, app-drawn Windows frame. See [`Options::desktop`].
    pub windows_frame: Option<crate::WindowsFrame>,
    /// Window title.
    pub title: String,
    /// Wayland app id and X11 window class: the name of the `.desktop` file.
    pub app_id: String,
    /// Initial size in points. The window is made smaller if the screen is.
    pub size: (f32, f32),
    /// Smallest size in points.
    pub min_size: (f32, f32),
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Prefer the integrated GPU on machines with two. With `false` the system
    /// chooses. That is the default on Windows, where the first GPU is usually
    /// the one driving the main display and Settings > Display > Graphics can
    /// change it per app.
    pub low_power: bool,
    /// Draw without the graphics card.
    pub software: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// macOS: height in UI points of the bar that the app draws in place of the title bar. The content reaches to the
    /// upper edge of the window, and the three round buttons stand in the middle of that height.
    pub mac_bar: Option<f32>,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            windows_frame: None,
            title: "rust-glass".into(),
            app_id: String::new(),
            size: (1180.0, 780.0),
            min_size: (480.0, 360.0),
            vsync: true,
            low_power: !cfg!(windows),
            software: false,
            visible: true,
            icon: None,
            title_bar_follows_theme: true,
            mac_bar: None,
            title_bar_colors: None,
        }
    }
}

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    #[cfg(windows)]
    Caption(WindowId, Event),
    #[cfg(windows)]
    AppMenu(WindowId),
    #[cfg(windows)]
    Prepared,
    Access(accesskit_winit::Event),
    Wake,
}

impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

impl Trace {
    fn open() -> Option<Self> {
        let path = std::env::var_os("RUST_GLASS_TRACE")?;
        match std::fs::File::create(&path) {
            Ok(f) => Some(Trace { out: std::io::BufWriter::new(f), input: None }),
            Err(e) => {
                log::warn!("cannot write the trace to {}: {e}", path.to_string_lossy());
                None
            }
        }
    }
}

impl Trace {
    fn note(&mut self, text: std::fmt::Arguments) {
        let _ = writeln!(self.out, "{text}").and_then(|()| self.out.flush());
    }
}

/// Runs one frame of UI code, again when sizes were guessed.
pub(crate) fn run_ui(
    ctx: &mut Context,
    app: &mut dyn App,
    info: &FrameInfo,
    size: crate::geometry::Vec2,
    ppp: f32,
    time: f64,
    events: &[Event],
) {
    ctx.begin_frame(size, ppp, time, events);
    app.update(ctx, info);
    ctx.end_frame();
    let mut tries = 0;
    while ctx.wants_relayout() && tries < 3 {
        tries += 1;
        ctx.begin_frame(size, ppp, time, &[]);
        app.update(ctx, info);
        ctx.end_frame();
    }
    if ctx.wants_relayout() {
        ctx.request_repaint();
    }
}

struct Live {
    #[cfg(windows)]
    custom: Option<std::rc::Rc<crate::window_frame::native::Frame>>,
    window: Arc<Window>,
    gpu: Gpu,
    screen: Screen,
    renderer: Option<Renderer>,
    raster: Option<crate::raster::Raster>,
    /// Radius of the window corners in points, 0 for a surface without alpha.
    corner: f32,
    cursor: Cursor,
    access: accesskit_winit::Adapter,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
    /// macOS split-layer surfaces: transparent sidebar over `NSVisualEffectView`
    /// plus an opaque main `CAMetalLayer`.
    #[cfg(target_os = "macos")]
    split: Option<macos_split::SplitViews>,
}

/// What draws in a window, all of it made with the same device.
struct Graphics {
    gpu: Gpu,
    screen: Screen,
    renderer: Option<Renderer>,
    raster: Option<crate::raster::Raster>,
    corner: f32,
    #[cfg(target_os = "macos")]
    split: Option<macos_split::SplitViews>,
}

/// What outlives a destroyed window, so that images and glyphs are still there in the next one.
struct Parked {
    gpu: Gpu,
    format: Format,
    renderer: Option<Renderer>,
    maximized: bool,
    fullscreen: bool,
}

fn round_corners(window: &Window, gpu: &Gpu, screen: &mut Screen, radius: f32, see_through: bool) -> f32 {
    if radius <= 0.0 && !see_through {
        return 0.0;
    }
    if screen.set_transparent(gpu, true) {
        return radius;
    }
    window.set_transparent(false);
    0.0
}

/// Wayland has no way to hide a window.
fn hides_by_closing(_el: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    return winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(_el);
    #[cfg(not(target_os = "linux"))]
    false
}

/// Whether a key event is one that the user typed here. A window that gets the focus also hears of the keys that are
/// held at that moment, such as Tab after Alt+Tab.
fn typed(state: ElementState, synthetic: bool) -> bool {
    state == ElementState::Pressed && !synthetic
}

#[test]
fn keys_held_when_the_window_gets_the_focus_are_not_typed() {
    assert!(typed(ElementState::Pressed, false));
    assert!(!typed(ElementState::Pressed, true));
    assert!(!typed(ElementState::Released, false));
}

/// The sign that AltGr makes of a key. Windows calls AltGr "Ctrl and Alt", and `with_all` is what the keyboard writes with
/// both held: `#`, `@` or `€` on many keyboards, and nothing for a shortcut like Ctrl+Alt+F.
fn sign(m: Modifiers, with_all: Option<&str>) -> Option<&str> {
    with_all.filter(|t| m.ctrl && m.alt && !t.is_empty() && !t.chars().any(char::is_control))
}

/// What the keyboard writes with everything that is held. Other systems have a key of its own for AltGr.
fn with_all(event: &KeyEvent) -> Option<&str> {
    #[cfg(target_os = "windows")]
    return winit::platform::modifier_supplement::KeyEventExtModifierSupplement::text_with_all_modifiers(event);
    #[cfg(not(target_os = "windows"))]
    {
        let _ = event;
        None
    }
}

#[test]
fn altgr_writes_signs_and_leaves_shortcuts_alone() {
    let held = |ctrl, alt| Modifiers { ctrl, alt, command: ctrl, ..Default::default() };
    assert_eq!(sign(held(true, true), Some("#")), Some("#"));
    assert_eq!(sign(held(true, true), Some("€")), Some("€"));
    assert_eq!(sign(held(true, true), None), None, "Ctrl+Alt+F");
    assert_eq!(sign(held(true, false), Some("\u{1}")), None, "Ctrl+A");
    assert_eq!(sign(held(false, false), Some("a")), None, "typed as ever");
}

/// Ends what a destroyed window was in the middle of, so that it does not go on in the next one.
fn abandoned_input() -> Vec<Event> {
    vec![Event::Focus(false), Event::PointerLeft, Event::Modifiers(Modifiers::default()), Event::Preedit(String::new(), None)]
}

#[test]
fn a_press_does_not_outlive_its_window() {
    let mut input = crate::input::Input::new();
    let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
    input.begin(&[Event::PointerMoved(vec2(9.0, 9.0)), Event::PointerDown, Event::Modifiers(ctrl)], 0.0);
    assert!(input.down);
    input.begin(&abandoned_input(), 1.0);
    assert!(!input.down && input.pointer.is_none(), "the release must not click what was under the pointer");
    assert_eq!(input.modifiers, Modifiers::default());
}

/// How long a window has to be out of sight before its memory is given back.
const REST_AFTER: Duration = Duration::from_secs(20);
/// How long the app has to be without a window before all that draws goes.
const SLEEP_AFTER: Duration = Duration::from_secs(if cfg!(windows) { 60 } else { 4 });
/// The same where the way back is short.
#[cfg(windows)]
const QUICK_SLEEP_AFTER: Duration = Duration::from_secs(10);
// Lack of a timer must not keep an empty window alive. A client that
// never opted into background work may rely on its image IDs surviving.
fn release_after(closed: bool, background: bool, no_images: bool) -> (Duration, bool) {
    let sleep = closed && (background || no_images);
    (if sleep { SLEEP_AFTER } else { REST_AFTER }, sleep)
}

#[test]
fn hidden_release_does_not_require_periodic_wakes_or_lose_unmanaged_images() {
    assert_eq!(release_after(true, false, true), (SLEEP_AFTER, true));
    assert_eq!(release_after(true, false, false), (REST_AFTER, false));
    assert_eq!(release_after(true, true, false), (SLEEP_AFTER, true));
    assert_eq!(release_after(false, true, true), (REST_AFTER, false));
}

#[cfg(windows)]
#[test]
fn a_device_that_comes_back_quickly_goes_sooner() {
    struct Plain;
    impl App for Plain {
        fn update(&mut self, _: &mut Context, _: &FrameInfo) {}
    }
    assert_eq!(Plain.tray_sleep_delay(true), Duration::from_secs(10));
    assert_eq!(Plain.tray_sleep_delay(false), Duration::from_secs(60));
}

/// How long a window that comes back waits for its images at most.
const LOADING: Duration = Duration::from_millis(150);

/// Hands new images and glyphs to the renderer, and takes away those that were removed.
fn send_images(renderer: &mut Renderer, ctx: &mut Context) {
    for u in ctx.uploads.drain(..) {
        renderer.upload_image(u);
    }
    for id in ctx.removed_images.drain(..) {
        renderer.remove_image(id);
    }
    renderer.upload_atlas(&mut ctx.text);
}

/// Shortest time between frames that the GPU surface does not pace.
const UNPACED_INTERVAL: Duration = Duration::from_micros(16666);
/// How often an app runs that is covered by other windows, unless it says so itself.
const COVERED_INTERVAL: Duration = Duration::from_millis(400);

/// What the next frame has to wait for.
#[derive(Clone, Copy, PartialEq)]
enum Paced {
    /// The last frame reached the GPU surface, whose present mode paces the next.
    Display,
    /// It looked like the one before, so the window kept that.
    Same,
    /// It returned at once: software rendering, or a surface with nothing to present to.
    No,
}

/// Minimum time between frames. Without a surface that paces them an uncapped
/// frame rate would spin the event loop. Explicit limits (60/90 fps or Energy
/// saver) are honored in any case.
fn frame_interval(limit: Option<Duration>, paced: Paced, refresh_hz: f32) -> Option<Duration> {
    match paced {
        Paced::Display => limit,
        Paced::Same if refresh_hz > 0.0 => limit.max(Some(Duration::from_secs_f32(1.0 / refresh_hz))),
        _ => limit.or(Some(UNPACED_INTERVAL)),
    }
}

#[test]
fn frames_the_surface_does_not_pace_are_limited() {
    let eco = Duration::from_micros(33333);
    let fps90 = Duration::from_micros(11111);
    assert_eq!(frame_interval(None, Paced::Display, 144.0), None);
    assert_eq!(frame_interval(Some(eco), Paced::Display, 144.0), Some(eco));
    assert_eq!(frame_interval(None, Paced::No, 144.0), Some(UNPACED_INTERVAL));
    assert_eq!(frame_interval(Some(eco), Paced::No, 144.0), Some(eco));
    assert_eq!(frame_interval(Some(fps90), Paced::No, 144.0), Some(fps90));
    // What looks the same is not shown, so the display does not hold it back either.
    assert_eq!(frame_interval(None, Paced::Same, 100.0), Some(Duration::from_millis(10)));
    assert_eq!(frame_interval(Some(eco), Paced::Same, 100.0), Some(eco));
    assert_eq!(frame_interval(None, Paced::Same, 0.0), Some(UNPACED_INTERVAL));
}

/// Pixels per point of a window of `size` pixels, with the zoom of the app as far as it leaves
/// the window `min` points.
fn pixels_per_point(size: PhysicalSize<u32>, scale: f64, zoom: f32, min: (f32, f32)) -> f32 {
    let scale = scale as f32;
    let room = (size.width as f32 / min.0).min(size.height as f32 / min.1) / scale;
    scale * zoom.min(room.max(1.0))
}

#[test]
fn zoom_leaves_room_for_the_smallest_window() {
    let ppp = |w, h, scale, zoom| pixels_per_point(PhysicalSize::new(w, h), scale, zoom, (760.0, 540.0));
    assert_eq!(ppp(1520, 1080, 1.0, 1.5), 1.5);
    assert_eq!(ppp(1520, 1080, 1.0, 3.0), 2.0);
    assert_eq!(ppp(1520, 1080, 2.0, 1.5), 2.0, "no room, and the scale of the display stays");
    assert_eq!(ppp(400, 300, 1.0, 1.0), 1.0, "a tiled window can be smaller than allowed");
    assert_eq!(ppp(400, 300, 1.0, 0.5), 0.5);
}

struct Host<A: App> {
    #[cfg(windows)]
    mini: Option<mini::Mini>,
    #[cfg(windows)]
    tray: tray::Tray,
    #[cfg(windows)]
    mini_closed: bool,
    in_mini: bool,
    app: A,
    ctx: Context,
    options: Options,
    live: Option<Live>,
    /// Set instead of `live` while the window is hidden on Wayland.
    parked: Option<Parked>,
    /// Since when the window is out of sight, and whether its memory was given back since.
    away: Option<(Instant, bool)>,
    proxy: EventLoopProxy<HostEvent>,
    events: Vec<Event>,
    start: Instant,
    last: Instant,
    info: FrameInfo,
    clipboard: Option<Clipboard>,
    redraw: bool,
    was_animating: bool,
    paced: Paced,
    /// The window may have lost what it shows, so the next frame is presented in any case.
    exposed: bool,
    /// Since when a redraw that this loop asked for is on its way. Any other one comes from the system.
    asked: Option<Instant>,
    /// It has been on its way for so long that nobody can see the window.
    unseen: bool,
    /// When the refresh rate of the display is read again.
    look_at: Instant,
    error: Option<String>,
    /// See [`Host::sleep`].
    asleep: bool,
    /// When the app asked for a frame with `request_repaint_after`.
    wake_at: Option<Instant>,
    #[cfg(windows)]
    covered: covered::Covered,
    peaks: Peaks,
    trace: Option<Trace>,
    window_dark: Option<bool>,
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    #[cfg(windows)]
    let options = if options.windows_frame.is_some() {
        let min_size = crate::window_frame::native::smallest(options.min_size);
        Options { min_size, ..options }
    } else { options };
    let el = EventLoop::<HostEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    run_with_loop(options, app, el)
}

/// Run a window benchmark on a new Windows desktop. Never switch the input
/// desktop. Fail before creating a window if isolation is unavailable.
/// Like `run`, this can create only one winit event loop per process.
#[cfg(windows)]
pub fn run_isolated<A: App + 'static>(
    options: Options, create: impl FnOnce() -> A + Send + 'static,
) -> Result<(), String> {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    isolated_desktop(move || {
        let el = EventLoop::<HostEvent>::with_user_event().with_any_thread(true)
            .build().map_err(|e| e.to_string())?;
        run_with_loop(options, create(), el)
    })
}

#[cfg(windows)]
fn isolated_desktop(task: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    use windows_sys::Win32::System::StationsAndDesktops::*;
    let name: Vec<u16> = format!("GlassMemory-{}\0", std::process::id()).encode_utf16().collect();
    let desk = unsafe {
        CreateDesktopW(
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            DESKTOP_CREATEWINDOW
                | DESKTOP_CREATEMENU
                | DESKTOP_ENUMERATE
                | DESKTOP_READOBJECTS
                | DESKTOP_WRITEOBJECTS
                | DESKTOP_HOOKCONTROL,
            std::ptr::null(),
        )
    };
    if desk == 0 { return Err(std::io::Error::last_os_error().to_string()); }
    let result = std::thread::spawn(move || {
        if unsafe { SetThreadDesktop(desk) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        task()
    })
    .join();
    unsafe {
        CloseDesktop(desk);
    }
    result.expect("isolated window thread")
}

pub(crate) fn run_with_loop(
    options: Options, app: impl App + 'static, el: EventLoop<HostEvent>,
) -> Result<(), String> {
    let start = Instant::now();
    let mut host = Host {
        #[cfg(windows)]
        mini: None,
        #[cfg(windows)]
        tray: tray::Tray::default(),
        #[cfg(windows)]
        mini_closed: false,
        in_mini: false,
        app,
        ctx: Context::new(),
        options,
        live: None,
        parked: None,
        away: None,
        proxy: el.create_proxy(),
        events: Vec::new(),
        start,
        last: Instant::now(),
        info: FrameInfo::default(),
        clipboard: None,
        redraw: true,
        was_animating: false,
        paced: Paced::No,
        exposed: true,
        asked: None,
        unseen: false,
        look_at: start,
        error: None,
        asleep: false,
        wake_at: None,
        #[cfg(windows)]
        covered: covered::Covered::default(),
        peaks: Peaks::default(),
        trace: Trace::open(),
        window_dark: None,
    };
    let ran = el.run_app(&mut host).map_err(|e| e.to_string());
    host.app.closed();
    ran?;
    match host.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<A: App> Host<A> {
    fn open_window(&mut self, el: &ActiveEventLoop, maximized: bool, fullscreen: bool) -> Result<(Arc<Window>, accesskit_winit::Adapter), String> {
        let o = &self.options;
        let attrs = Window::default_attributes()
            .with_decorations(self.app.decorations())
            .with_transparent(self.app.corner_radius() > 0.0 || self.app.see_through())
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_min_inner_size(LogicalSize::new(o.min_size.0, o.min_size.1))
            .with_maximized(maximized)
            .with_fullscreen(fullscreen.then_some(winit::window::Fullscreen::Borderless(None)))
            // Shown after the first frame, so there is no flash.
            .with_visible(false);
        #[cfg(windows)]
        let attrs = if let Some(frame) = o.windows_frame {
            attrs.with_decorations(false).with_active(frame.activate)
                .with_transparent(false).with_theme(Some(WinitTheme::Dark))
        } else { attrs };
        #[cfg(target_os = "linux")]
        let attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, &o.app_id, &o.app_id);
        #[cfg(target_os = "macos")]
        let attrs = if o.mac_bar.is_some() {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attrs.with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true)
        } else {
            attrs
        };
        let attrs = match &o.icon {
            Some(i) => match winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height) {
                Ok(icon) => {
                    #[cfg(windows)]
                    let attrs = {
                        use winit::platform::windows::WindowAttributesExtWindows;
                        // winit sets only ICON_SMALL from with_window_icon; the
                        // taskbar button uses ICON_BIG and needs this as well.
                        attrs
                            .with_window_icon(Some(icon.clone()))
                            .with_taskbar_icon(Some(icon))
                    };
                    #[cfg(not(windows))]
                    let attrs = attrs.with_window_icon(Some(icon));
                    attrs
                }
                Err(e) => {
                    log::warn!("window icon: {e}");
                    attrs
                }
            },
            None => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        // Must exist before the window is shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        if !cfg!(windows) || o.windows_frame.is_none() {
            fit_on_screen(&window);
        }
        Ok((window, access))
    }

    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let (window, access) = self.open_window(el, false, false)?;
        #[cfg(windows)]
        let custom = self.options.windows_frame.map(|config|
            crate::window_frame::native::Frame::install(&window, config, &self.options, self.proxy.clone())
        ).transpose()?;
        let proxy = self.proxy.clone();
        self.ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        let Graphics { gpu, screen, renderer, raster, corner, #[cfg(target_os = "macos")] split } = self.graphics(&window)?;
        Ok(Live { #[cfg(windows)] custom, window, gpu, screen, renderer, raster, corner, cursor: Cursor::Default, access, ime: None, #[cfg(target_os = "macos")] split })
    }

    fn graphics(&mut self, window: &Arc<Window>) -> Result<Graphics, String> {
        let o = &self.options;
        let (gpu, screen) = Gpu::open(Some(window), o.software, o.low_power)?;
        #[cfg(windows)]
        if matches!(gpu, Gpu::D3d11(_)) {
            let (software, low_power) = (o.software, o.low_power);
            // Dropped before the window takes another surface.
            match self.finish_graphics(window, gpu, screen.ok_or("no surface")?, None) {
                Ok(made) if made.screen.works() => return Ok(made),
                Ok(_) => log::warn!("Direct3D 11 opens, but shows nothing in this window"),
                Err(e) => log::warn!("{e}"),
            }
            let (gpu, screen) = Gpu::open_with(Some(window), software, low_power, false)?;
            return self.finish_graphics(window, gpu, screen.ok_or("no surface")?, None);
        }
        self.finish_graphics(window, gpu, screen.ok_or("no surface")?, None)
    }

    fn finish_graphics(&mut self, window: &Arc<Window>, gpu: Gpu, mut screen: Screen,
                       prepared: Option<(Format, Renderer)>) -> Result<Graphics, String> {
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        self.ctx.paint.software = gpu.is_cpu();
        let cpu = cfg!(windows) && self.ctx.paint.software;
        screen.set_vsync(self.options.vsync);
        let corner = round_corners(window, &gpu, &mut screen, self.app.corner_radius(), self.app.see_through());
        #[cfg(target_os = "macos")]
        let (split, scene_alpha) = {
            let (side_ui, dark) = self.app.see_through_left();
            if !cpu && !self.app.see_through() && side_ui > 0.0 {
                let sf = window.scale_factor();
                let ppp = pixels_per_point(size, sf, self.app.zoom(), self.options.min_size);
                let side_px = (side_ui * ppp).round().max(0.0) as u32;
                match macos_split::SplitViews::create(window, &gpu.instance, &gpu, screen.config.format, screen.config.present_mode, side_px, dark) {
                    Ok(s) => {
                        // Keep the base winit surface minimal so it holds no 4K drawables.
                        screen.resize(&gpu, 1, 1);
                        (Some(s), true)
                    }
                    Err(e) => {
                        log::warn!("split sidebar surface unavailable: {e}");
                        screen.resize(&gpu, width, height);
                        (None, false)
                    }
                }
            } else {
                if !cpu { screen.resize(&gpu, width, height); }
                (None, self.app.see_through())
            }
        };
        #[cfg(not(target_os = "macos"))]
        let scene_alpha = {
            if !cpu { screen.resize(&gpu, width, height); }
            self.app.see_through()
        };
        let renderer = match prepared {
            _ if cpu => None,
            Some((format, renderer)) if format == screen.format() => Some(renderer),
            _ => Some(Renderer::new(&gpu, screen.format(), scene_alpha)?),
        };
        let raster = cpu.then(crate::raster::Raster::default);
        log::info!("rendering on {}", gpu.describe());
        self.ctx.graphics = gpu.details();
        #[cfg(not(windows))]
        if let Some(t) = &mut self.trace {
            t.note(format_args!("graphics: {}; surface {}", gpu.details(), screen.describe()));
        }
        #[cfg(windows)]
        {
            self.ctx.device = gpu.device();
        }
        Ok(Graphics { gpu, screen, renderer, raster, corner, #[cfg(target_os = "macos")] split })
    }

    /// Replaces a graphics device that is gone, for example after a driver update, and all that was
    /// made with it. A driver that restarts takes a moment, so this tries for some seconds.
    fn restore(&mut self) -> bool {
        #[cfg(windows)]
        {
            // Only the main surface can replace the shared device. Recreate
            // the mini surface and its caches after recovery.
            if self.in_mini { return false; }
            self.mini = None;
            self.ctx.device = None;
        }
        let Some(live) = self.live.take() else { return false };
        let Live { #[cfg(windows)] custom, window, access, gpu, screen, renderer, cursor, ime, #[cfg(target_os = "macos")] split, .. } = live;
        // The window takes a new surface only when the old one is gone.
        #[cfg(target_os = "macos")]
        drop(split);
        drop((renderer, screen));
        // Overlays such as RivaTuner go on using the queue they saw first, and crash without it.
        std::mem::forget(gpu);
        let mut made = self.graphics(&window);
        for _ in 0..20 {
            // While the driver is away there may be a software one to be had.
            if made.as_ref().is_ok_and(|g| g.raster.is_none()) {
                break;
            }
            drop(made);
            std::thread::sleep(Duration::from_millis(250));
            made = self.graphics(&window);
        }
        match made {
            Ok(Graphics { gpu, screen, renderer, raster, corner, #[cfg(target_os = "macos")] split }) => {
                self.live = Some(Live { #[cfg(windows)] custom, window, gpu, screen, renderer, raster, corner, cursor, access, ime, #[cfg(target_os = "macos")] split });
                self.ctx.forget_drawing();
                self.app.sleep(&mut self.ctx);
                self.app.awake(&mut self.ctx);
                self.exposed = true;
                self.redraw = true;
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// Gives back what only a window in sight needs.
    fn rest(&mut self) {
        self.app.rest(&mut self.ctx);
        let renderer = match (&mut self.live, &mut self.parked) {
            (Some(l), _) => l.renderer.as_mut(),
            (_, Some(p)) => p.renderer.as_mut(),
            _ => None,
        };
        if let Some(renderer) = renderer {
            send_images(renderer, &mut self.ctx);
            renderer.rest();
        }
        if let Some(raster) = self.live.as_mut().and_then(|l| l.raster.as_mut()) {
            raster.upload(&mut self.ctx);
            raster.rest()
        }
    }

    /// Windows can give up the device as well. Other platforms and
    /// queue-dependent overlays retain it with a minimal surface.
    fn sleep(&mut self) {
        #[cfg(windows)]
        if self.release_device() { return; }
        let gpu = match (&mut self.live, &mut self.parked) {
            (Some(l), _) => {
                if l.renderer.take().is_some() {
                    // As small as a surface gets. The first frame gives it its size again.
                    l.screen.resize(&l.gpu, 1, 1);
                    #[cfg(target_os = "macos")]
                    if let Some(split) = &mut l.split {
                        split.sleep(&l.gpu.device);
                    }
                }
                l.raster = l.raster.take().map(|_| Default::default());
                &l.gpu
            }
            (_, Some(p)) => {
                p.renderer = None;
                &p.gpu
            }
            _ => return,
        };
        gpu.wait();
        self.asleep = true;
        self.ctx.forget_drawing();
        self.app.sleep(&mut self.ctx);
    }

    /// Gets a window that is there ready to draw again after [`Self::sleep`].
    fn wake(&mut self) -> bool {
        #[cfg(windows)]
        if self.tray.window().is_some() { return self.rebuild_device(); }
        let Some(live) = self.live.as_mut().filter(|_| self.asleep) else { return false };
        self.asleep = false;
        if live.gpu.lost() {
            return self.restore();
        }
        if live.raster.is_none() {
            let alpha = self.app.see_through() || (cfg!(target_os = "macos") && self.app.see_through_left().0 > 0.0);
            match Renderer::new(&live.gpu, live.screen.format(), alpha) {
                Ok(renderer) => live.renderer = Some(renderer),
                Err(e) => {
                    log::warn!("{e}");
                    return self.restore();
                }
            }
        }
        self.app.awake(&mut self.ctx);
        self.exposed = true;
        self.redraw = true;
        true
    }

    fn hide(&mut self, el: &ActiveEventLoop) {
        #[cfg(windows)]
        {
            self.tray.cancel_show();
            if let Some(window) = self.tray.window() {
                window.set_visible(false);
                return;
            }
        }
        if !hides_by_closing(el) {
            if let Some(l) = &self.live {
                #[cfg(windows)]
                if let Some(frame) = &l.custom {
                    frame.hide();
                    return;
                }
                l.window.set_visible(false);
            }
            return;
        }
        let Some(Live { window, gpu, screen, renderer, .. }) = self.live.take() else { return };
        let (maximized, fullscreen) = (window.is_maximized(), window.fullscreen().is_some());
        if !maximized && !fullscreen {
            let size = window.inner_size().to_logical(window.scale_factor());
            self.options.size = (size.width, size.height);
        }
        self.app.window_dropped();
        self.parked = Some(Parked { gpu, format: screen.format(), renderer, maximized, fullscreen });
        self.events = abandoned_input();
        self.ctx.set_accessibility(false);
        self.window_dark = None;
        self.was_animating = false;
        (self.asked, self.unseen) = (None, false);
    }

    /// Opens the window again after [`Self::hide`] destroyed it.
    fn reopen(&mut self, el: &ActiveEventLoop) {
        let Some(p) = self.parked.take() else { return };
        let opened = self.open_window(el, p.maximized, p.fullscreen).and_then(|(window, access)| {
            let mut screen = p.gpu.screen(&window)?;
            if screen.format() != p.format {
                return Err("the surface has another format than the one before".into());
            }
            screen.set_vsync(self.options.vsync);
            let corner = round_corners(&window, &p.gpu, &mut screen, self.app.corner_radius(), self.app.see_through());
            Ok((window, access, screen, corner))
        });
        match opened {
            Ok((window, access, screen, corner)) => {
                self.app.host_window(window.clone());
                let Parked { gpu, renderer, .. } = p;
                self.live = Some(Live { #[cfg(windows)] custom: None, window, gpu, screen, renderer, raster: None, corner, cursor: Cursor::Default, access, ime: None, #[cfg(target_os = "macos")] split: None });
            }
            Err(e) => {
                log::error!("the window stays hidden: {e}");
                self.parked = Some(p);
            }
        }
    }

    fn frame(&mut self) {
        let Some(live) = self.live.as_mut().filter(|_| !self.asleep) else { return };
        let size = live.window.inner_size();
        #[cfg(windows)]
        let size = if self.in_mini { size } else { self.tray.draw_size(size) };
        let PhysicalSize { width, height } = size;
        if width == 0 || height == 0 || live.gpu.lost() && !self.restore() {
            return;
        }
        let Some(live) = &mut self.live else { return };
        #[cfg(target_os = "macos")]
        let using_split_base = live.split.is_some();
        #[cfg(not(target_os = "macos"))]
        let using_split_base = false;
        if !using_split_base && (width, height) != live.screen.size() {
            live.screen.resize(&live.gpu, width, height);
            self.exposed = true;
        }
        let now = Instant::now();
        if now >= self.look_at {
            self.look_at = now + Duration::from_secs(2);
            let hz = live.window.current_monitor().and_then(|m| m.refresh_rate_millihertz());
            self.info.refresh_hz = hz.unwrap_or(0) as f32 / 1000.0;
        }
        let mut interval = 0.0;
        if self.was_animating {
            interval = (now - self.last).as_secs_f32() * 1000.0;
            self.info.interval_ms = if self.info.interval_ms == 0.0 {
                interval
            } else {
                self.info.interval_ms * 0.9 + interval * 0.1
            };
        }
        self.last = now;
        self.wake_at = None;
        self.paced = Paced::No;

        if let Some(renderer) = &mut live.renderer { self.ctx.apply_stats(renderer.poll_stats()); }
        if live.gpu.lost() {
            self.redraw = true;
            return;
        }
        let scale = live.window.scale_factor();
        let ppp = pixels_per_point(PhysicalSize { width, height }, scale, if self.in_mini { 1. } else { self.app.zoom() }, self.options.min_size);
        let size = vec2(width as f32, height as f32) / ppp;
        let mut events = std::mem::take(&mut self.events);
        // A new scale moves everything under a pointer that rests.
        let old = self.ctx.pixels_per_point;
        if old != ppp
            && let Some(p) = self.ctx.input.pointer
        {
            events.insert(0, Event::PointerMoved(p * (old / ppp)));
        }
        let time = (now - self.start).as_secs_f64();
        self.info.maximized = live.window.is_maximized();
        self.info.fullscreen = live.window.fullscreen().is_some();
        #[cfg(target_os = "macos")]
        if let Some(bar) = self.options.mac_bar {
            let points = ppp / scale as f32;
            let there = !self.info.fullscreen && mac_bar::place(&live.window, f64::from(bar * points));
            self.info.system_buttons = if there { mac_bar::WIDTH / points } else { 0. };
        }
        #[cfg(windows)]
        if let Some(frame) = &live.custom {
            frame.update(&mut self.info);
        }
        #[cfg(not(windows))]
        let app: &mut dyn App = &mut self.app;
        #[cfg(windows)]
        let mut player;
        #[cfg(windows)]
        let app: &mut dyn App = if self.in_mini {
            player = mini::MiniApp(&mut self.app);
            &mut player
        } else { &mut self.app };
        #[cfg(windows)]
        {
            let now_used = events.iter().rev().find_map(|e| if let Event::Focus(on) = e { Some(*on) } else { None });
            let used = self.in_mini || now_used.unwrap_or(self.ctx.input.focused);
            self.ctx.covered = self.covered.look(&live.window, used, now);
        }
        run_ui(&mut self.ctx, app, &self.info, size, ppp, time, &events);
        self.info.open_menu = false;
        #[cfg(windows)]
        if let Some(frame) = &live.custom {
            frame.layout(&mut self.ctx.frame_areas, ppp);
        }
        if self.ctx.accessibility() {
            let (ctx, title) = (&self.ctx, &self.options.title);
            live.access.update_if_active(|| ctx.access_update(title));
        }
        if live.ime != self.ctx.ime_area {
            match self.ctx.ime_area {
                Some(r) => {
                    if live.ime.is_none() {
                        live.window.set_ime_allowed(true);
                    }
                    live.window.set_ime_cursor_area(
                        PhysicalPosition::new(r.min.x * ppp, r.min.y * ppp),
                        PhysicalSize::new(r.width().max(1.0) * ppp, r.height().max(1.0) * ppp),
                    );
                }
                None => live.window.set_ime_allowed(false),
            }
            live.ime = self.ctx.ime_area;
        }
        let ui_done = Instant::now();
        let smooth = |old: f32, new: f32| if old == 0.0 { new } else { old * 0.9 + new * 0.1 };
        let ui_ms = (ui_done - now).as_secs_f32() * 1000.0;
        self.info.ui_ms = smooth(self.info.ui_ms, ui_ms);

        if let Some(renderer) = &mut live.renderer {
            send_images(renderer, &mut self.ctx);
            self.app.inspect_graphics(&|| renderer.memory(live.gpu.describe()));
        } else if let Some(raster)=&mut live.raster {raster.upload(&mut self.ctx); }

        #[cfg(windows)]
        if !self.in_mini && self.tray.presenting() && self.app.loading() {
            // Upload partial results but keep the window hidden until the
            // application has rebuilt the images for its first frame.
            return;
        }

        // On macOS, lazily activate or update split-layer sidebar vibrancy while keeping
        // the main content surface opaque for direct Metal compositing.
        #[cfg(target_os = "macos")]
        let split_side_px: Option<u32> = if live.renderer.is_some() && !self.app.see_through() {
            let (side_ui, dark) = self.app.see_through_left();
            let side_px = if side_ui > 0.0 {
                ((side_ui * ppp).round() as u32).min(width.saturating_sub(1))
            } else {
                0
            };
            if side_px > 0 && live.split.is_none() {
                match macos_split::SplitViews::create(
                    &live.window,
                    &live.gpu.instance,
                    &live.gpu,
                    live.screen.config.format,
                    live.screen.config.present_mode,
                    side_px,
                    dark,
                ) {
                    Ok(s) => {
                        live.screen.resize(&live.gpu, 1, 1);
                        live.split = Some(s);
                        self.exposed = true;
                    }
                    Err(e) => log::warn!("split sidebar surface unavailable: {e}"),
                }
            }
            if let Some(split) = &mut live.split {
                if let Some(renderer) = &mut live.renderer {
                    let want_alpha = side_px > 0;
                    if renderer.has_scene_alpha() != want_alpha {
                        renderer.set_scene_alpha(want_alpha);
                        self.exposed = true;
                    }
                }
                if split.sync(&live.window, &live.gpu.device, width, height, side_px, dark) {
                    self.exposed = true;
                }
                Some(side_px)
            } else {
                None
            }
        } else {
            None
        };

        let mut enc = Instant::now();
        let same = live.renderer.as_mut().is_some_and(|r| !r.changed(&self.ctx.paint.data, width, height)) && !self.exposed;
        if same {
            self.info.gpu = live.renderer.as_mut().map(|r| *r.stats()).unwrap_or_default();
            self.paced = Paced::Same;
        } else if let Some(renderer) = &mut live.renderer {
            #[cfg(target_os = "macos")]
            let handled_split = if let (Some(split), Some(side_px)) = (&mut live.split, split_side_px) {
                use wgpu::CurrentSurfaceTexture as C;
                let looked = enc.elapsed();
                let (side_dirty, main_dirty) = renderer.dirty_split(side_px);
                let need_side = side_px > 0 && (side_dirty || !split.side_drawn || self.exposed);
                let need_main = width > side_px && (main_dirty || !split.main_drawn || self.exposed);
                let acquire = |surf: &wgpu::Surface<'static>, cfg: &mut wgpu::SurfaceConfiguration, dev: &wgpu::Device| -> Result<Option<wgpu::SurfaceTexture>, bool> {
                    match surf.get_current_texture() {
                        C::Success(t) => Ok(Some(t)),
                        C::Suboptimal(t) => {
                            cfg.width = 0;
                            Ok(Some(t))
                        }
                        C::Outdated | C::Lost => {
                            surf.configure(dev, cfg);
                            Err(true)
                        }
                        C::Occluded => Err(false),
                        _ => Err(true),
                    }
                };
                let main_frame = if need_main {
                    match acquire(&split.main_surface, &mut split.main_config, &live.gpu.device) {
                        Ok(f) => f,
                        Err(false) => {
                            self.wake_at = Some(now + self.app.minimized_interval().unwrap_or(COVERED_INTERVAL));
                            return;
                        }
                        Err(true) => {
                            renderer.forget();
                            self.exposed = true;
                            self.redraw = !live.window.is_minimized().unwrap_or(false);
                            return;
                        }
                    }
                } else {
                    None
                };
                let side_frame = if need_side {
                    match acquire(&split.side_surface, &mut split.side_config, &live.gpu.device) {
                        Ok(f) => f,
                        Err(false) => {
                            self.wake_at = Some(now + self.app.minimized_interval().unwrap_or(COVERED_INTERVAL));
                            return;
                        }
                        Err(true) => {
                            renderer.forget();
                            self.exposed = true;
                            self.redraw = !live.window.is_minimized().unwrap_or(false);
                            return;
                        }
                    }
                } else {
                    None
                };
                enc = Instant::now() - looked;
                let main_view = main_frame.as_ref().map(|f| f.texture.create_view(&Default::default()));
                let side_view = side_frame.as_ref().map(|f| f.texture.create_view(&Default::default()));
                renderer.set_corner(0.0);
                renderer.render_split(&self.ctx.paint.data, main_view.as_ref(), side_view.as_ref(), side_px, width, height);
                self.info.gpu = *renderer.stats();
                live.window.pre_present_notify();
                if let Some(f) = main_frame {
                    live.gpu.queue.present(f);
                    split.main_drawn = true;
                }
                if let Some(f) = side_frame {
                    live.gpu.queue.present(f);
                    split.side_drawn = true;
                }
                self.paced = Paced::Display;
                self.exposed = false;
                true
            } else {
                false
            };
            #[cfg(not(target_os = "macos"))]
            let handled_split = false;
            if !handled_split {
            let looked = enc.elapsed();
            let frame = match live.screen.acquire(&live.gpu) {
                Acquired::Frame(frame) => frame,
                Acquired::Again => {
                    if let Some(t) = &mut self.trace {
                        t.note(format_args!("t={time:.3} the surface was set up again"));
                    }
                    renderer.forget();
                    self.exposed = true;
                    self.redraw = true;
                    return;
                }
                // Other windows cover all of it. The app goes on at the pace of a minimized one, and
                // input, a wake or the window coming into view draw at once.
                Acquired::Covered => {
                    if let Some(t) = &mut self.trace {
                        t.note(format_args!("t={time:.3} not on the screen"));
                    }
                    self.wake_at = Some(now + self.app.minimized_interval().unwrap_or(COVERED_INTERVAL));
                    return;
                }
                Acquired::Later => {
                    if let Some(t) = &mut self.trace {
                        t.note(format_args!("t={time:.3} no picture to draw on"));
                    }
                    renderer.forget();
                    self.exposed = true;
                    self.redraw = !live.window.is_minimized().unwrap_or(false);
                    return;
                }
            };
            // Without the wait for the display.
            enc = Instant::now() - looked;
            let square = live.corner <= 0.0
                || live.window.is_maximized()
                || live.window.fullscreen().is_some();
            renderer.set_corner(if square { 0.0 } else { live.corner * ppp });
            renderer.render(&self.ctx.paint.data, frame.target(), width, height);
            self.info.gpu = *renderer.stats();
            live.window.pre_present_notify();
            live.screen.present(&live.gpu, frame);
            self.paced = Paced::Display;
            self.exposed = false;
            }
        } else {
            #[cfg(windows)]
            if let Some(raster) = &mut live.raster {
                let pixels = raster.draw(&self.ctx, width as usize, height as usize);
                live.window.pre_present_notify();
                crate::raster::present(&live.window, pixels, width, height);
                // Drawn in full, and how long that took is in `encode_ms`.
                self.info.gpu = crate::FrameStats { redrawn_px: u64::from(width) * u64::from(height), ..Default::default() };
            }
        }
        #[cfg(windows)]
        if !self.in_mini && self.tray.presenting() {
            // A hidden surface can finish presenting asynchronously. Only
            // wait at this transition, never during normal visible frames.
            if live.renderer.is_some() && live.window.is_visible() == Some(false)
                && !live.gpu.wait()
            {
                self.exposed = true;
                return;
            }
            self.tray.presented(live);
        }
        #[cfg(windows)]
        if let Some(frame) = &live.custom {
            frame.presented();
        }
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);

        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
            );
            if let Some((at, what)) = t.input.take() {
                let _ = write!(t.out, ", {what} to present {:.1} ms", at.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = writeln!(t.out);
            let _ = t.out.flush();
        }

        if live.cursor != self.ctx.cursor {
            if (live.cursor == Cursor::Hidden) != (self.ctx.cursor == Cursor::Hidden) {
                live.window.set_cursor_visible(self.ctx.cursor != Cursor::Hidden);
            }
            live.cursor = self.ctx.cursor;
            live.window.set_cursor(match live.cursor {
                Cursor::Default | Cursor::Hidden => CursorIcon::Default,
                Cursor::Pointer => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Grab => CursorIcon::Default,
                Cursor::ResizeHorizontal => CursorIcon::EwResize,
                Cursor::ResizeVertical => CursorIcon::NsResize,
                Cursor::ResizeNwSe => CursorIcon::NwseResize,
                Cursor::ResizeNeSw => CursorIcon::NeswResize,
                Cursor::NotAllowed => CursorIcon::NotAllowed,
            });
        }
        self.was_animating = self.ctx.wants_repaint();
        self.redraw |= self.was_animating;
        self.wake_at =
            self.ctx.repaint_deadline().map(|at| self.start + Duration::from_secs_f64(at.max(0.0)));
        self.sync_window_theme();
    }

    /// A dark title bar on a dark theme, and the title bar colors of the
    /// options.
    fn sync_window_theme(&mut self) {
        let Some(live) = &self.live else { return };
        let dark = self.ctx.theme.dark;
        if (cfg!(windows) && self.options.windows_frame.is_some()) || !self.options.title_bar_follows_theme || self.window_dark == Some(dark) {
            return;
        }
        self.window_dark = Some(dark);
        live.window.set_theme(Some(if dark { WinitTheme::Dark } else { WinitTheme::Light }));
        #[cfg(target_os = "windows")]
        if let Some(colors) = self.options.title_bar_colors {
            use winit::platform::windows::{Color as WinColor, WindowExtWindows};
            let c = colors[dark as usize].to_array();
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let background = WinColor::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]));
            live.window.set_title_background_color(Some(background));
            let text = if dark { WinColor::from_rgb(255, 255, 255) } else { WinColor::from_rgb(0, 0, 0) };
            live.window.set_title_text_color(text);
        }
    }

    fn run_commands(&mut self, el: &ActiveEventLoop) {
        for c in std::mem::take(&mut self.ctx.host_commands) {
            match c {
                #[cfg(windows)]
                HostCommand::PrepareWindow => self.prepare(),
                #[cfg(windows)]
                HostCommand::TrayMenu(open) => {
                    self.tray.menu = open;
                    self.away = None;
                    if open { self.prepare(); }
                }
                HostCommand::SetTitle(title) => {
                    if self.options.title != title {
                        if let Some(live) = &self.live {
                            live.window.set_title(&title);
                        }
                        self.options.title = title;
                    }
                }
                HostCommand::Paste => {
                    if self.clipboard.is_none() {
                        self.clipboard = Clipboard::new(el);
                    }
                    if let Some(t) = self.clipboard.as_mut().and_then(Clipboard::text) {
                        self.events.push(Event::Paste(t));
                        self.redraw = true;
                    }
                }
                HostCommand::Copy(s) => {
                    if self.clipboard.is_none() {
                        self.clipboard = Clipboard::new(el);
                    }
                    if let Some(cb) = &mut self.clipboard {
                        cb.set_text(s);
                    }
                }
                HostCommand::OpenUrl(u) => open_url(&u),
                #[cfg(windows)]
                HostCommand::Close | HostCommand::Hide if self.in_mini => {
                    self.mini_closed = true;
                    return;
                }
                HostCommand::Close => if self.app.close_requested(&mut self.ctx) {
                    self.hide(el);
                    el.exit();
                },
                HostCommand::Hide => self.hide(el),
                #[cfg(windows)]
                HostCommand::Restore if self.tray.window().is_some() => {
                    self.show_when_ready(false);
                }
                HostCommand::Minimize | HostCommand::Maximize | HostCommand::Restore
                | HostCommand::StartDrag | HostCommand::SystemMenu(_) | HostCommand::Fullscreen(_) => {
                    let Some(live) = self.live.as_ref() else { continue };
                    let window = &live.window;
                    #[cfg(windows)]
                    if let Some(frame) = &live.custom {
                        if frame.command(&c) {
                            self.exposed = true;
                            self.redraw = true;
                            continue;
                        }
                    }
                    match c {
                        HostCommand::Minimize => window.set_minimized(true),
                        HostCommand::Maximize => window.set_maximized(true),
                        HostCommand::Restore => {
                            if window.is_minimized() == Some(true) { window.set_minimized(false); }
                            else { window.set_maximized(false); }
                        }
                        HostCommand::StartDrag => { let _ = window.drag_window(); }
                        HostCommand::SystemMenu(at) => {
                            let at = at * self.ctx.pixels_per_point;
                            window.show_window_menu(PhysicalPosition::new(at.x.round() as i32, at.y.round() as i32));
                        }
                        HostCommand::Fullscreen(on) => window.set_fullscreen(on.then_some(winit::window::Fullscreen::Borderless(None))),
                        _ => unreachable!(),
                    }
                }
                HostCommand::Show | HostCommand::ShowNoActivate => {
                    let activate = matches!(c, HostCommand::Show);
                    // X11 says a moment later that the window is there.
                    self.away = None;
                    self.reopen(el);
                    #[cfg(windows)]
                    if !self.in_mini {
                        self.show_when_ready(activate);
                        continue;
                    }
                    #[cfg(windows)]
                    if let Some(frame) = self.live.as_ref().and_then(|l| l.custom.as_ref()) {
                        frame.request_show(activate);
                        self.wake();
                        self.redraw = true;
                        self.exposed = true;
                        self.frame();
                        continue;
                    }
                    // The first picture is there before the window is.
                    if self.wake() {
                        let begun = Instant::now();
                        self.frame();
                        // macOS may keep back the frames of a window that nobody sees.
                        while self.app.loading() && begun.elapsed() < LOADING && !cfg!(target_os = "macos") {
                            std::thread::sleep(Duration::from_millis(8));
                            self.frame()
                        }
                    }
                    if let Some(l) = &self.live {
                        #[cfg(windows)]
                        if !activate {
                            crate::window_frame::native::show_no_activate(&l.window);
                        } else {
                            l.window.set_visible(true);
                        }
                        #[cfg(not(windows))]
                        l.window.set_visible(true);
                        if activate {
                            l.window.set_minimized(false);
                            l.window.focus_window();
                        }
                        self.exposed = true;
                        self.redraw = true;
                    }
                }
            }
        }
    }

    fn key(&mut self, k: &WKey, physical: PhysicalKey) -> Option<Key> {
        Some(match k {
            WKey::Named(n) => match n {
                NamedKey::Enter => Key::Enter,
                NamedKey::Escape => Key::Escape,
                NamedKey::Tab => Key::Tab,
                NamedKey::Space => Key::Space,
                NamedKey::Backspace => Key::Backspace,
                NamedKey::Delete => Key::Delete,
                NamedKey::ArrowLeft => Key::Left,
                NamedKey::ArrowRight => Key::Right,
                NamedKey::ArrowUp => Key::Up,
                NamedKey::ArrowDown => Key::Down,
                NamedKey::Home => Key::Home,
                NamedKey::End => Key::End,
                NamedKey::PageUp => Key::PageUp,
                NamedKey::PageDown => Key::PageDown,
                NamedKey::F1 => Key::F(1),
                NamedKey::F2 => Key::F(2),
                NamedKey::F3 => Key::F(3),
                NamedKey::F4 => Key::F(4),
                NamedKey::F5 => Key::F(5),
                NamedKey::F6 => Key::F(6),
                NamedKey::F7 => Key::F(7),
                NamedKey::F8 => Key::F(8),
                NamedKey::F9 => Key::F(9),
                NamedKey::F10 => Key::F(10),
                NamedKey::F11 => Key::F(11),
                NamedKey::F12 => Key::F(12),
                NamedKey::F13 => Key::F(13),
                NamedKey::F14 => Key::F(14),
                NamedKey::F15 => Key::F(15),
                NamedKey::F16 => Key::F(16),
                NamedKey::F17 => Key::F(17),
                NamedKey::F18 => Key::F(18),
                NamedKey::F19 => Key::F(19),
                NamedKey::F20 => Key::F(20),
                NamedKey::F21 => Key::F(21),
                NamedKey::F22 => Key::F(22),
                NamedKey::F23 => Key::F(23),
                NamedKey::F24 => Key::F(24),
                _ => return None,
            },
            WKey::Character(s) => Key::Char(shortcut_letter(s.chars().next()?, physical)),
            // With Option some letters of macOS wait for the one they are an accent of.
            WKey::Dead(_) => Key::Char(letter(physical).or_else(|| place(physical))?),
            _ => return None,
        })
    }
}

// Preserve logical Latin shortcuts (e.g. AZERTY). With a non-Latin layout
// use the physical letter key for commands only. Text stays in event.text.
fn shortcut_letter(logical: char, physical: PhysicalKey) -> char {
    if logical.is_ascii_alphabetic() {
        return logical.to_ascii_lowercase();
    }
    letter(physical).unwrap_or(logical)
}

/// The letter a US keyboard has there.
fn letter(physical: PhysicalKey) -> Option<char> {
    use KeyCode::*;
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    Some(match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        _ => return None,
    })
}

/// The digit or symbol a US keyboard has there.
fn place(physical: PhysicalKey) -> Option<char> {
    use KeyCode::*;
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    Some(match code {
        Digit1 => '1',
        Digit2 => '2',
        Digit3 => '3',
        Digit4 => '4',
        Digit5 => '5',
        Digit6 => '6',
        Digit7 => '7',
        Digit8 => '8',
        Digit9 => '9',
        Digit0 => '0',
        Minus => '-',
        Equal => '=',
        BracketLeft => '[',
        BracketRight => ']',
        Backslash => '\\',
        Semicolon => ';',
        Quote => '\'',
        Comma => ',',
        Period => '.',
        Slash => '/',
        Backquote => '`',
        _ => return None,
    })
}

#[test]
fn shortcut_letters_follow_non_latin_key_positions() {
    assert_eq!(shortcut_letter('ь', KeyCode::KeyM.into()), 'm');
    assert_eq!(shortcut_letter('А', KeyCode::KeyF.into()), 'f');
    assert_eq!(shortcut_letter('М', KeyCode::KeyV.into()), 'v');
    assert_eq!(shortcut_letter('Q', KeyCode::KeyA.into()), 'q');
    assert_eq!(shortcut_letter('!', KeyCode::Digit1.into()), '!');
    assert_eq!((place(KeyCode::Digit1.into()), place(KeyCode::KeyA.into())), (Some('1'), None));
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, el: &ActiveEventLoop, ev: HostEvent) {
        #[cfg(windows)]
        {
            let id = match &ev {
                HostEvent::Access(ev) => Some(ev.window_id),
                HostEvent::Caption(id, _) | HostEvent::AppMenu(id) => Some(*id),
                HostEvent::Wake | HostEvent::Prepared => None,
            };
            if let Some(id) = id {
                if self.is_mini(id) {
                    self.with_mini(|host| host.dispatch_user(el, ev));
                    return;
                }
                if self.live.as_ref().is_none_or(|l| l.window.id() != id) { return; }
            }
        }
        self.dispatch_user(el, ev);
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        #[cfg(windows)]
        self.drop_player();
        self.clipboard = None;
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        #[cfg(windows)]
        if self.tray.window().is_some() { return; }
        if self.live.is_some() || self.parked.is_some() {
            return;
        }
        match self.create(el) {
            Ok(l) => {
                self.clipboard = Clipboard::new(el);
                self.app.host_window(l.window.clone());
                self.live = Some(l);
                self.app.setup(&mut self.ctx);
                self.frame();
                if let Some(l) = &self.live
                    && self.options.visible
                    && (!cfg!(windows) || self.options.windows_frame.is_none())
                {
                    l.window.set_visible(true);
                }
                self.redraw = true;
                self.run_commands(el);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        #[cfg(windows)]
        if self.is_mini(id) {
            self.with_mini(|host| host.dispatch_window(el, id, ev));
            return;
        }
        self.dispatch_window(el, id, ev);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.run_commands(el);
        if self.error.is_some() {
            el.exit();
        }
        if el.exiting() {
            return;
        }
        #[cfg(windows)]
        {
            if self.live.as_ref().is_some_and(|l| l.gpu.lost()) && !self.restore() {
                el.exit();
                return;
            }
            self.sync_mini(el);
        }
        self.schedule(el);
        #[cfg(windows)]
        if self.mini.is_some() {
            let main = el.control_flow();
            self.with_mini(|host| host.schedule(el));
            if let ControlFlow::WaitUntil(deadline) = main {
                match el.control_flow() {
                    ControlFlow::WaitUntil(earlier) if earlier < deadline => {}
                    _ => el.set_control_flow(main),
                }
            }
        }
    }
}

impl<A: App> Host<A> {
    fn dispatch_user(&mut self, el: &ActiveEventLoop, ev: HostEvent) {
        use accesskit_winit::WindowEvent as W;
        let ev = match ev {
            #[cfg(windows)]
            HostEvent::Caption(_, event) => {
                self.events.push(event);
                self.redraw = true;
                return;
            }
            #[cfg(windows)]
            HostEvent::AppMenu(_) => {
                self.info.open_menu = true;
                self.redraw = true;
                return;
            }
            #[cfg(windows)]
            HostEvent::Prepared => {
                self.finish_prepare();
                return;
            }
            HostEvent::Access(ev) => ev,
            HostEvent::Wake => {
                self.redraw = true;
                #[cfg(windows)]
                if let Some(m) = &mut self.mini { m.redraw = true; }
                self.ctx.pass_time(self.start.elapsed().as_secs_f64());
                self.app.woken(&mut self.ctx);
                self.run_commands(el);
                return;
            }
        };
        match ev.window_event {
            W::InitialTreeRequested => self.ctx.set_accessibility(true),
            W::ActionRequested(req) => {
                if let Some((id, a)) = crate::accessibility::from_accesskit(&req, self.ctx.access_nodes()) {
                    self.events.push(Event::Access(id, a));
                }
            }
            W::AccessibilityDeactivated => self.ctx.set_accessibility(false),
        }
        self.redraw = true;
    }

    fn dispatch_window(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        #[cfg(windows)]
        if !el.exiting() && self.tray.window().is_some_and(|w| w.id() == id) {
            if matches!(ev, WindowEvent::CloseRequested) && self.app.close_requested(&mut self.ctx) {
                el.exit();
            }
            return;
        }
        // The app has shut down, or this is the rest of a window that was destroyed to hide it.
        if el.exiting() || self.live.as_ref().is_none_or(|l| l.window.id() != id) {
            return;
        }
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| {
            let (size, scale) = (l.window.inner_size(), l.window.scale_factor());
            pixels_per_point(size, scale, if self.in_mini { 1. } else { self.app.zoom() }, self.options.min_size).into()
        });
        let mut dirty = true;
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            _ => "input",
        };
        match ev {
            #[cfg(windows)]
            WindowEvent::CloseRequested if self.in_mini => {
                self.mini_closed = true;
                return;
            }
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
                    self.hide(el);
                    el.exit();
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw = false;
                self.exposed |= self.asked.take().is_none();
                self.unseen = false;
                self.frame();
                dirty = false;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
            }
            WindowEvent::CursorLeft { .. } => self.events.push(Event::PointerLeft),
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                (ElementState::Pressed, MouseButton::Left) => {
                    #[cfg(windows)]
                    {
                        // The user may change it at any time.
                        self.ctx.input.double_time = crate::window_frame::native::double_click_time();
                    }
                    self.events.push(Event::PointerDown);
                }
                (ElementState::Released, MouseButton::Left) => self.events.push(Event::PointerUp),
                (ElementState::Pressed, MouseButton::Right) => self.events.push(Event::SecondaryDown),
                (ElementState::Pressed, MouseButton::Middle) => self.events.push(Event::MiddleDown),
                (ElementState::Released, MouseButton::Middle) => self.events.push(Event::MiddleUp),
                (ElementState::Pressed, MouseButton::Back) => self.events.push(Event::Back),
                (ElementState::Pressed, MouseButton::Forward) => self.events.push(Event::Forward),
                _ => dirty = false,
            },
            WindowEvent::Touch(t) => {
                let p = t.location.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
                match t.phase {
                    winit::event::TouchPhase::Started => self.events.push(Event::PointerDown),
                    winit::event::TouchPhase::Moved => {}
                    winit::event::TouchPhase::Ended => {
                        self.events.push(Event::PointerUp);
                        self.events.push(Event::PointerLeft);
                    }
                    winit::event::TouchPhase::Cancelled => {
                        self.events.push(Event::PointerCanceled);
                        self.events.push(Event::PointerLeft);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let ev = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        wheel_event(x, y)
                    }
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(ppp);
                        let d = vec2(p.x, p.y);
                        // Preserve continuous pixel-accurate trackpad deltas on macOS and Windows.
                        if cfg!(any(target_os = "macos", target_os = "windows")) {
                            Event::ScrollPrecise(d)
                        } else {
                            Event::Scroll(d)
                        }
                    }
                };
                self.events.push(ev);
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.events.push(Event::Modifiers(Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    command: if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() },
                    system: !cfg!(target_os = "macos") && s.super_key(),
                }));
            }
            WindowEvent::KeyboardInput { event, is_synthetic, .. } if typed(event.state, is_synthetic) => {
                // A whole chord may arrive between redraws. Use the most
                // recent queued modifiers, not just the previous frame.
                let m = self.events.iter().rev().find_map(|e| match e {
                    Event::Modifiers(m) => Some(*m),
                    _ => None,
                }).unwrap_or(self.ctx.input.modifiers);
                // Not also the key: AltGr and A would select everything.
                if let Some(t) = sign(m, with_all(&event)) {
                    self.events.push(Event::Text(t.to_owned()));
                } else if let Some(k) = self.key(&event.logical_key, event.physical_key) {
                    if let Some(c) = place(event.physical_key) {
                        self.events.push(Event::Place(c));
                    }
                    if k == Key::Char('v') && m.command && !m.alt {
                        if self.clipboard.is_none() {
                            self.clipboard = Clipboard::new(el);
                        }
                        if let Some(t) = self.clipboard.as_mut().and_then(Clipboard::text) {
                            self.events.push(Event::Paste(t));
                        }
                    } else {
                        self.events.push(if event.repeat { Event::Repeat(k) } else { Event::Key(k) });
                    }
                }
                if !m.command
                    && let Some(t) = &event.text
                    && !t.chars().all(char::is_control)
                {
                    self.events.push(Event::Text(t.to_string()));
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => self.events.push(Event::Focus(f)),
            WindowEvent::DroppedFile(p) if !self.in_mini => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Moved(_) => {
                self.look_at = Instant::now();
                dirty = false
            }
            WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Occluded(false)
            | WindowEvent::ThemeChanged(_) => self.exposed = true,
            _ => dirty = false,
        }
        self.redraw |= dirty;
        if dirty
            && let Some(t) = &mut self.trace
            && t.input.is_none()
        {
            t.input = Some((Instant::now(), label));
        }
        self.run_commands(el);
    }

    fn background_update(&mut self, now: Instant) -> Option<Instant> {
        self.app.minimized_interval().map(|dt| {
            if now.duration_since(self.last) >= dt {
                self.last = now;
                self.app.minimized_update();
            }
            self.last + dt
        })
    }

    fn schedule(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        #[cfg(windows)]
        if !self.in_mini {
            if let Some(next) = self.try_show() {
                el.set_control_flow(ControlFlow::WaitUntil(next));
                return;
            }
            if let Some(window) = self.tray.window() {
                if window.is_visible() == Some(true) && window.is_minimized() != Some(true) {
                    if !self.rebuild_device() {
                        el.set_control_flow(ControlFlow::Wait);
                        return;
                    }
                } else {
                    let next = self.background_update(now);
                    el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
                    return;
                }
            }
        }
        let hidden = match &self.live {
            Some(l) => l.window.is_minimized() == Some(true) || l.window.is_visible() == Some(false),
            None => self.parked.is_some(),
        };
        if hidden && self.in_mini {
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        if !hidden && !self.in_mini {
            self.away = None;
            // Something else than this program may have shown the window.
            self.wake();
        }
        // Closed, and not only minimized.
        let closed = hidden && self.live.as_ref().is_none_or(|l| l.window.is_visible() == Some(false));
        if hidden {
            let mut until = self.background_update(now);
            #[cfg(windows)]
            if self.mini.is_some() || self.tray.menu {
                // The other surface is still using our device, atlases and images.
                self.away = None;
                self.redraw = true;
                el.set_control_flow(until.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
                return;
            }
            let (since, rested) = *self.away.get_or_insert((now, false));
            let (delay, sleep) = release_after(closed, until.is_some(), self.ctx.has_no_image_ids());
            #[cfg(windows)]
            let (delay, sleep) = if sleep {
                (self.app.tray_sleep_delay(self.live.as_ref().is_some_and(|l| l.gpu.returns_quickly())), true)
            } else if !closed && let Some(after) = self.app.release_after_minimize() {
                if !rested && after > REST_AFTER {
                    until = Some(until.map_or(since + after, |t| t.min(since + after)));
                    (REST_AFTER, false)
                } else {
                    (after, true)
                }
            } else { (delay, sleep) };
            if !self.asleep && (sleep || !rested) {
                let deadline = since + delay;
                if now < deadline {
                    until = Some(until.map_or(deadline, |at| at.min(deadline)));
                } else if sleep {
                    self.sleep();
                } else {
                    self.away = Some((since, true));
                    self.rest();
                }
            }
            self.was_animating = false;
            self.redraw = true;
            el.set_control_flow(until.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
            return;
        }
        let Some(live) = &mut self.live else { return el.set_control_flow(ControlFlow::Wait) };
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        if self.redraw {
            if let Some(dt) = frame_interval(self.app.frame_limit(), self.paced, self.info.refresh_hz) {
                let ready = self.last + dt;
                if now < ready {
                    el.set_control_flow(ControlFlow::WaitUntil(ready));
                    return;
                }
            }
            let rest_at = *self.asked.get_or_insert(now) + REST_AFTER;
            live.window.request_redraw();
            // Wayland does not tell that a window is minimized or covered, but it gets no frames.
            if !self.unseen && now >= rest_at {
                self.unseen = true;
                if !self.in_mini { self.rest(); }
            }
            el.set_control_flow(if self.unseen { ControlFlow::Wait } else { ControlFlow::WaitUntil(rest_at) });
            return;
        }
        // Nothing to draw, but measurements may still be on their way.
        let mut until = self.wake_at;
        if let Some(renderer)=&mut live.renderer && renderer.stats_pending() {
            let stats = renderer.poll_stats();
            if self.ctx.apply_stats(stats) {
                self.asked.get_or_insert(now);
                live.window.request_redraw();
            }
            let soon = now + Duration::from_millis(8);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        el.set_control_flow(match until {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

// winit reports fractions of a notch on Windows. Chromium uses 100/3
// logical pixels per system line (WebMouseWheelEventBuilder::Build).
#[cfg(windows)]
fn wheel_event(x: f32, y: f32) -> Event {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, out: *mut u32, flags: u32) -> i32;
    }
    let query = |action, fallback| {
        let mut value = 0;
        // Both SPI_GETWHEELSCROLL* queries write a single UINT.
        if unsafe { SystemParametersInfoW(action, 0, &mut value, 0) } != 0 { value } else { fallback }
    };
    let lines = query(0x0068, 3);
    if lines == u32::MAX && y != 0.0 {
        return Event::ScrollPage(y);
    }
    let chars = if x != 0.0 { query(0x006c, 1) } else { 0 };
    Event::Scroll(vec2(x * chars as f32, y * lines as f32) * (100.0 / 3.0))
}

#[cfg(not(windows))]
fn wheel_event(x: f32, y: f32) -> Event {
    Event::Scroll(vec2(x, y) * 56.0)
}

/// Center the window on its monitor, smaller if it would not fit.
fn fit_on_screen(window: &Window) {
    let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) else { return };
    let (area, at) = (m.size(), m.position());
    // Room for a taskbar or dock and the title bar.
    let reserve = (96.0 * m.scale_factor()) as u32;
    let size = window.inner_size();
    let w = size.width.min(area.width.saturating_sub(reserve / 4));
    let h = size.height.min(area.height.saturating_sub(reserve));
    if (w, h) != (size.width, size.height) {
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
    }
    let x = at.x + (area.width.saturating_sub(w) / 2) as i32;
    let y = at.y + (area.height.saturating_sub(h + reserve / 2) / 3) as i32;
    window.set_outer_position(PhysicalPosition::new(x, y));
}

#[cfg(target_os = "windows")]
fn open_url_windows(u: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let file: Vec<u16> = std::ffi::OsStr::new(u)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if result > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Opens a web address in the browser.
pub fn open_url(u: &str) {
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    let r = open_url_windows(u);
    // Something has to wait for the program, or it stays in the process list until this one ends.
    #[cfg(not(target_os = "windows"))]
    let r = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
        .arg(u)
        .spawn()
        .map(|mut child| drop(std::thread::spawn(move || child.wait())));
    if let Err(e) = r {
        log::warn!("could not open {u}: {e}");
    }
}

/// Native macOS split-layer presentation: an `NSVisualEffectView` (Sidebar, BehindWindow)
/// plus a narrow transparent `CAMetalLayer` on the left, paired with a fully opaque
/// `CAMetalLayer` covering the rest of the window. Both subviews override `hitTest:` to
/// return `nil` so all mouse, scroll, drag, and titlebar events pass straight through to
/// winit's `NSView`.
#[cfg(target_os = "macos")]
mod macos_split {
    use std::ffi::{c_char, c_void};
    use std::sync::Once;
    use winit::raw_window_handle::{
        AppKitDisplayHandle, AppKitWindowHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };
    use winit::window::Window;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn objc_allocateClassPair(superclass: *mut c_void, name: *const c_char, extra: usize) -> *mut c_void;
        fn objc_registerClassPair(cls: *mut c_void);
        fn class_addMethod(cls: *mut c_void, sel: *mut c_void, imp: *const c_void, types: *const c_char) -> bool;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    unsafe fn sel(name: &[u8]) -> *mut c_void {
        unsafe { sel_registerName(name.as_ptr().cast()) }
    }
    unsafe fn cls(name: &[u8]) -> *mut c_void {
        unsafe { objc_getClass(name.as_ptr().cast()) }
    }

    unsafe extern "C" fn pass_through_hit_test(
        _this: *mut c_void,
        _cmd: *mut c_void,
        _point: CGPoint,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }

    fn register_classes() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| unsafe {
            let hit_sel = sel(b"hitTest:\0");
            let types = b"@24@0:8{CGPoint=dd}16\0".as_ptr().cast();
            for (super_name, sub_name) in [
                (b"NSView\0".as_slice(), b"RustGlassMetalView\0".as_slice()),
                (b"NSVisualEffectView\0".as_slice(), b"RustGlassBackdropView\0".as_slice()),
            ] {
                if cls(sub_name).is_null() {
                    let sup = cls(super_name);
                    let pair = objc_allocateClassPair(sup, sub_name.as_ptr().cast(), 0);
                    if !pair.is_null() {
                        class_addMethod(pair, hit_sel, pass_through_hit_test as *const c_void, types);
                        objc_registerClassPair(pair);
                    }
                }
            }
        });
    }

    unsafe fn msg0_ptr(obj: *mut c_void, s: *mut c_void) -> *mut c_void {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s) }
    }
    unsafe fn msg0_void(obj: *mut c_void, s: *mut c_void) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s) }
    }
    unsafe fn msg1_void_bool(obj: *mut c_void, s: *mut c_void, v: bool) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, i8) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, v as i8) }
    }
    unsafe fn msg1_void_isize(obj: *mut c_void, s: *mut c_void, v: isize) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, isize) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, v) }
    }
    unsafe fn msg1_void_usize(obj: *mut c_void, s: *mut c_void, v: usize) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, v) }
    }
    unsafe fn msg1_void_ptr(obj: *mut c_void, s: *mut c_void, v: *mut c_void) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, v) }
    }
    unsafe fn msg1_ptr_rect(obj: *mut c_void, s: *mut c_void, r: CGRect) -> *mut c_void {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, CGRect) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, r) }
    }
    unsafe fn msg1_void_rect(obj: *mut c_void, s: *mut c_void, r: CGRect) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, CGRect) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, r) }
    }
    unsafe fn msg1_ptr_ptr(obj: *mut c_void, s: *mut c_void, a: *mut c_void) -> *mut c_void {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s, a) }
    }
    unsafe fn set_vfx_appearance(vfx: *mut c_void, dark: bool) {
        let name: &[u8] = if dark { b"NSAppearanceNameDarkAqua\0" } else { b"NSAppearanceNameAqua\0" };
        let f_str: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let ns_str = unsafe { f_str(cls(b"NSString\0"), sel(b"stringWithUTF8String:\0"), name.as_ptr().cast()) };
        let app_obj = unsafe { msg1_ptr_ptr(cls(b"NSAppearance\0"), sel(b"appearanceNamed:\0"), ns_str) };
        unsafe { msg1_void_ptr(vfx, sel(b"setAppearance:\0"), app_obj) };
    }

    struct NativeViews {
        vfx: *mut c_void,
        side: *mut c_void,
        main: *mut c_void,
    }

    impl Drop for NativeViews {
        fn drop(&mut self) {
            unsafe {
                let remove = sel(b"removeFromSuperview\0");
                let release = sel(b"release\0");
                for v in [self.main, self.side, self.vfx] {
                    if !v.is_null() {
                        msg0_void(v, remove);
                        msg0_void(v, release);
                    }
                }
            }
        }
    }

    pub struct SplitViews {
        // Declared before `views` so Rust drops both wgpu surfaces before the
        // underlying NSViews are removed and released.
        pub side_surface: wgpu::Surface<'static>,
        pub side_config: wgpu::SurfaceConfiguration,
        pub main_surface: wgpu::Surface<'static>,
        pub main_config: wgpu::SurfaceConfiguration,
        views: NativeViews,
        last_w: u32,
        last_h: u32,
        last_side_px: u32,
        last_dark: bool,
        pub side_drawn: bool,
        pub main_drawn: bool,
    }

    impl SplitViews {
        pub fn create(
            window: &Window,
            instance: &wgpu::Instance,
            gpu: &crate::gpu::Gpu,
            format: wgpu::TextureFormat,
            present_mode: wgpu::PresentMode,
            side_px: u32,
            dark: bool,
        ) -> Result<Self, String> {
            register_classes();
            let handle = window.window_handle().map_err(|e| e.to_string())?;
            let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
                return Err("not an AppKit window".into());
            };
            let page = raw.ns_view.as_ptr();
            let size = window.inner_size();
            let sf = window.scale_factor().max(1.0);
            let w_px = size.width.max(1);
            let h_px = size.height.max(1);
            let side_px = side_px.min(w_px.saturating_sub(1));
            let main_px = w_px.saturating_sub(side_px).max(1);
            let side_pt = side_px as f64 / sf;
            let main_pt = main_px as f64 / sf;
            let h_pt = h_px as f64 / sf;

            let side_rect = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize { width: side_pt.max(1.0), height: h_pt.max(1.0) },
            };
            let main_rect = CGRect {
                origin: CGPoint { x: side_pt, y: 0.0 },
                size: CGSize { width: main_pt.max(1.0), height: h_pt.max(1.0) },
            };

            unsafe {
                let vfx_cls = {
                    let c = cls(b"RustGlassBackdropView\0");
                    if c.is_null() { cls(b"NSVisualEffectView\0") } else { c }
                };
                let metal_cls = {
                    let c = cls(b"RustGlassMetalView\0");
                    if c.is_null() { cls(b"NSView\0") } else { c }
                };

                let vfx = msg1_ptr_rect(msg0_ptr(vfx_cls, sel(b"alloc\0")), sel(b"initWithFrame:\0"), side_rect);
                msg1_void_isize(vfx, sel(b"setMaterial:\0"), 7); // NSVisualEffectMaterialSidebar
                msg1_void_isize(vfx, sel(b"setBlendingMode:\0"), 0); // BehindWindow
                msg1_void_isize(vfx, sel(b"setState:\0"), 0); // FollowsWindowActiveState
                msg1_void_usize(vfx, sel(b"setAutoresizingMask:\0"), 16); // ViewHeightSizable
                set_vfx_appearance(vfx, dark);
                msg1_void_bool(vfx, sel(b"setHidden:\0"), side_px == 0);

                let side_view = msg1_ptr_rect(msg0_ptr(metal_cls, sel(b"alloc\0")), sel(b"initWithFrame:\0"), side_rect);
                msg1_void_bool(side_view, sel(b"setWantsLayer:\0"), true);
                msg1_void_usize(side_view, sel(b"setAutoresizingMask:\0"), 16);
                msg1_void_bool(side_view, sel(b"setHidden:\0"), side_px == 0);

                let main_view = msg1_ptr_rect(msg0_ptr(metal_cls, sel(b"alloc\0")), sel(b"initWithFrame:\0"), main_rect);
                msg1_void_bool(main_view, sel(b"setWantsLayer:\0"), true);
                msg1_void_usize(main_view, sel(b"setAutoresizingMask:\0"), 16 | 2);

                let views = NativeViews { vfx, side: side_view, main: main_view };
                msg1_void_ptr(page, sel(b"addSubview:\0"), views.vfx);
                msg1_void_ptr(page, sel(b"addSubview:\0"), views.side);
                msg1_void_ptr(page, sel(b"addSubview:\0"), views.main);

                let make_surface = |v: *mut c_void| -> Result<wgpu::Surface<'static>, String> {
                    let ptr = std::ptr::NonNull::new(v).ok_or("null NSView")?;
                    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
                        raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
                        raw_window_handle: RawWindowHandle::AppKit(AppKitWindowHandle::new(ptr)),
                    };
                    instance.create_surface_unsafe(target).map_err(|e| e.to_string())
                };
                let side_surface = make_surface(views.side)?;
                let main_surface = make_surface(views.main)?;

                let mut side_config = side_surface
                    .get_default_config(&gpu.adapter, side_px.max(1), if side_px > 0 { h_px } else { 1 })
                    .ok_or("side surface unsupported")?;
                side_config.format = format;
                side_config.present_mode = present_mode;
                side_config.desired_maximum_frame_latency = 2;
                side_config.alpha_mode = wgpu::CompositeAlphaMode::PostMultiplied;
                side_surface.configure(&gpu.device, &side_config);

                let mut main_config = main_surface
                    .get_default_config(&gpu.adapter, main_px, h_px)
                    .ok_or("main surface unsupported")?;
                main_config.format = format;
                main_config.present_mode = present_mode;
                main_config.desired_maximum_frame_latency = 2;
                main_config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
                main_surface.configure(&gpu.device, &main_config);

                Ok(Self {
                    side_surface,
                    side_config,
                    main_surface,
                    main_config,
                    views,
                    last_w: w_px,
                    last_h: h_px,
                    last_side_px: side_px,
                    last_dark: dark,
                    side_drawn: false,
                    main_drawn: false,
                })
            }
        }

        pub fn sync(
            &mut self,
            window: &Window,
            device: &wgpu::Device,
            w_px: u32,
            h_px: u32,
            side_px: u32,
            dark: bool,
        ) -> bool {
            let mut changed = false;
            if dark != self.last_dark {
                self.last_dark = dark;
                unsafe { set_vfx_appearance(self.views.vfx, dark); }
            }
            let side_px = side_px.min(w_px.saturating_sub(1));
            let main_px = w_px.saturating_sub(side_px).max(1);
            let need_reconfig = (w_px, h_px, side_px) != (self.last_w, self.last_h, self.last_side_px)
                || self.main_config.width != main_px
                || self.main_config.height != h_px
                || (side_px > 0 && (self.side_config.width != side_px || self.side_config.height != h_px));
            if need_reconfig {
                self.last_w = w_px;
                self.last_h = h_px;
                self.last_side_px = side_px;
                let sf = window.scale_factor().max(1.0);
                let side_pt = side_px as f64 / sf;
                let main_pt = main_px as f64 / sf;
                let h_pt = h_px as f64 / sf;
                unsafe {
                    let tx = cls(b"CATransaction\0");
                    if !tx.is_null() {
                        msg0_void(tx, sel(b"begin\0"));
                        msg1_void_bool(tx, sel(b"setDisableActions:\0"), true);
                    }
                    let hide_side = side_px == 0;
                    msg1_void_bool(self.views.vfx, sel(b"setHidden:\0"), hide_side);
                    msg1_void_bool(self.views.side, sel(b"setHidden:\0"), hide_side);
                    if !hide_side {
                        let sr = CGRect {
                            origin: CGPoint { x: 0.0, y: 0.0 },
                            size: CGSize { width: side_pt, height: h_pt },
                        };
                        msg1_void_rect(self.views.vfx, sel(b"setFrame:\0"), sr);
                        msg1_void_rect(self.views.side, sel(b"setFrame:\0"), sr);
                    }
                    let mr = CGRect {
                        origin: CGPoint { x: side_pt, y: 0.0 },
                        size: CGSize { width: main_pt, height: h_pt },
                    };
                    msg1_void_rect(self.views.main, sel(b"setFrame:\0"), mr);
                    if !tx.is_null() {
                        msg0_void(tx, sel(b"commit\0"));
                    }
                }
                if side_px > 0 {
                    self.side_config.width = side_px;
                    self.side_config.height = h_px;
                } else {
                    self.side_config.width = 1;
                    self.side_config.height = 1;
                }
                self.side_surface.configure(device, &self.side_config);
                self.main_config.width = main_px;
                self.main_config.height = h_px;
                self.main_surface.configure(device, &self.main_config);
                self.side_drawn = false;
                self.main_drawn = false;
                changed = true;
            }
            changed
        }

        pub fn sleep(&mut self, device: &wgpu::Device) {
            (self.side_config.width, self.side_config.height) = (1, 1);
            self.side_surface.configure(device, &self.side_config);
            (self.main_config.width, self.main_config.height) = (1, 1);
            self.main_surface.configure(device, &self.main_config);
            self.side_drawn = false;
            self.main_drawn = false;
        }
    }
}
