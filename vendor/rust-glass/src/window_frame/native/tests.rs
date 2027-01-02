use super::*;
use crate::{Context, Options, rect};
use windows_sys::Win32::System::StationsAndDesktops::*;
use winit::{event_loop::EventLoop, platform::windows::EventLoopBuilderExtWindows};

#[test]
fn physical_edges_take_precedence_and_layout_scales_with_zoom() {
    let mut areas = Areas::default();
    areas.buttons = Some([rect(665., 0., 45., 64.), rect(710., 0., 45., 64.), rect(755., 0., 45., 64.)]);
    areas.caption.push(rect(0., 0., 800., 64.));
    areas.client.push(rect(80., 8., 100., 40.));
    for scale in [1., 1.25, 1.5, 2.] {
        let size = RECT { left: 0, top: 0, right: (800. * scale) as i32, bottom: (600. * scale) as i32 };
        let hit = |x: f32, y: f32| {
            hit_test(&areas, POINT { x: (x * scale) as i32, y: (y * scale) as i32 }, size, (8, 8), scale)
        };
        assert_eq!(hit(685., 20.), HTMINBUTTON);
        assert_eq!(hit(732., 20.), HTMAXBUTTON);
        assert_eq!(hit(776., 20.), HTCLOSE);
        assert_eq!(hit(100., 20.), HTCLIENT);
        assert_eq!(hit(200., 20.), HTCAPTION);
        assert_eq!(hit(400., 200.), HTCLIENT);
        assert_eq!(hit(732., 1.), HTTOP);
        assert_eq!(hit(799., 1.), HTTOPRIGHT);
        assert_eq!(hit(1., 1.), HTTOPLEFT);
        assert_eq!(hit(1., 599.), HTBOTTOMLEFT);
        assert_eq!(hit(799., 599.), HTBOTTOMRIGHT);
        assert_eq!(hit(799., 150.), HTRIGHT);
        assert_eq!(hit(2., 150.), HTLEFT);
        assert_eq!(hit(100., 599.), HTBOTTOM);
    }
    areas.clear();
    assert!(areas.buttons.is_none() && areas.caption.is_empty() && areas.client.is_empty());
}

#[test]
fn the_window_never_gets_smaller_than_800_by_600_points() {
    let least = smallest(Options::desktop().min_size);
    for (scale, size) in [(1., (800, 600)), (1.25, (1000, 750)), (1.5, (1200, 900)), (2., (1600, 1200))] {
        let p = pixels(least, scale);
        assert_eq!((p.x, p.y), size);
    }
    assert_eq!(smallest((1000., 200.)), (1000., 600.));
}

#[test]
fn screen_coordinates_are_signed() {
    let p = screen_point(((-150i32 as u16 as isize) << 16) | (-1900i32 as u16 as isize));
    assert_eq!((p.x, p.y), (-1900, -150));
}

// Do not switch desktops. No user input, desktop capture, or foreground window.
#[test]
#[ignore = "creates a Win32 window on a separate, non-input desktop"]
fn isolated_native_frame() {
    let name: Vec<u16> = format!("GravifyFrameTest-{}\0", std::process::id()).encode_utf16().collect();
    let desktop = unsafe {
        CreateDesktopW(
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            DESKTOP_CREATEWINDOW
                | DESKTOP_CREATEMENU
                | DESKTOP_READOBJECTS
                | DESKTOP_WRITEOBJECTS
                | DESKTOP_ENUMERATE
                | DESKTOP_HOOKCONTROL,
            std::ptr::null(),
        )
    };
    assert_ne!(desktop, 0, "{}", std::io::Error::last_os_error());
    let result = std::thread::spawn(move || {
        assert_ne!(unsafe { SetThreadDesktop(desktop) }, 0, "{}", std::io::Error::last_os_error());
        let el = EventLoop::<HostEvent>::with_user_event().with_any_thread(true).build().unwrap();
        check_window(&el);
        let mut options = Options::desktop();
        options.windows_frame = Some(WindowsFrame {
            placement: Some(WindowPlacement {
                left: -6400,
                top: -3500,
                width: 900,
                height: 640,
                maximized: false,
            }),
            activate: false,
            recover_offscreen: false,
        });
        crate::app::run_with_loop(options, Smoke::default(), el).unwrap();
    })
    .join();
    unsafe {
        CloseDesktop(desktop);
    }
    result.unwrap();
}

#[allow(deprecated)]
fn check_window(event_loop: &EventLoop<HostEvent>) {
    let opts = Options::desktop();
    let p = WindowPlacement { left: -6400, top: -3500, width: 900, height: 640, maximized: false };
    let config = WindowsFrame { placement: Some(p), activate: false, recover_offscreen: false };
    let window = event_loop
        .create_window(
            Window::default_attributes().with_active(false).with_visible(false).with_decorations(false),
        )
        .unwrap();
    let frame = Frame::install(&window, config, &opts, event_loop.create_proxy()).unwrap();
    let hwnd = frame.hwnd;
    let dpi = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
    let initial = placement(&window).unwrap();
    assert_eq!(initial, p);
    let scale = dpi * 1.1;
    let mut ctx = Context::new();
    let w = window.inner_size().width as f32 / scale;
    ctx.maximize_rect(rect(w - 90., 0., 45., 64.));
    ctx.caption_area(rect(0., 0., w, 64.));
    ctx.client_area(rect(80., 0., 80., 64.));
    frame.layout(&mut ctx.frame_areas, scale);
    unsafe {
        assert_eq!(IsWindowVisible(hwnd), 0);
        assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_OVERLAPPEDWINDOW, WS_OVERLAPPEDWINDOW);
        assert_ne!(GetSystemMenu(hwnd, 0), 0);
        let mut limits: MINMAXINFO = std::mem::zeroed();
        SendMessageW(hwnd, WM_GETMINMAXINFO, 0, (&mut limits as *mut MINMAXINFO) as isize);
        assert_eq!(
            (limits.ptMinTrackSize.x, limits.ptMinTrackSize.y),
            ((800. * dpi).round() as i32, (600. * dpi).round() as i32)
        );
        let hit = |x: f32, y: f32| {
            let mut pt = POINT { x: (x * scale) as i32, y: (y * scale) as i32 };
            assert_ne!(ClientToScreen(hwnd, &mut pt), 0);
            let lp = (pt.x as u16 as isize) | ((pt.y as u16 as isize) << 16);
            SendMessageW(hwnd, WM_NCHITTEST, 0, lp) as u32
        };
        assert_eq!(hit(w - 112., 20.), HTMINBUTTON);
        assert_eq!(hit(w - 67., 20.), HTMAXBUTTON);
        assert_eq!(hit(w - 22., 20.), HTCLOSE);
        assert_eq!(hit(100., 20.), HTCLIENT);
        assert_eq!(hit(220., 20.), HTCAPTION);
        assert_eq!(hit(1., 1.), HTTOPLEFT);
        let old_focus = GetFocus();
        frame.presented();
        assert_ne!(IsWindowVisible(hwnd), 0);
        assert_eq!(GetFocus(), old_focus);
        assert_ne!(GetForegroundWindow(), hwnd);
        frame.hide();
        assert_eq!(IsWindowVisible(hwnd), 0);
        frame.request_show(false);
        frame.presented();
        assert_ne!(IsWindowVisible(hwnd), 0);
        assert_eq!(GetFocus(), old_focus);
        // The second press of a double click still holds the mouse, and Windows then ignores the command.
        SetCapture(hwnd);
        assert_eq!(GetCapture(), hwnd);
        assert!(frame.command(&HostCommand::Maximize));
        assert_eq!(GetCapture(), 0);
        let mut msg = std::mem::zeroed();
        while PeekMessageW(&mut msg, hwnd, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
        assert_ne!(IsZoomed(hwnd), 0);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        frame.hide();
        frame.fullscreen(true);
        assert!(placement(&window).is_none());
        assert_eq!(hit(1., 1.), HTCLIENT);
        assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_OVERLAPPEDWINDOW, 0);
        frame.fullscreen(false);
        assert_eq!(IsWindowVisible(hwnd), 0);
        assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_OVERLAPPEDWINDOW, WS_OVERLAPPEDWINDOW);
        let restored = placement(&window).unwrap();
        assert_eq!((restored.width, restored.height), (initial.width, initial.height));
        let recovered = geometry::initial(
            &window,
            WindowsFrame { recover_offscreen: true, ..config },
            opts.size,
            opts.min_size,
        )
        .unwrap();
        assert_ne!(MonitorFromRect(&recovered, MONITOR_DEFAULTTONULL), 0);

        // A saved maximized window must not activate on launch either.
        let max_window = event_loop
            .create_window(
                Window::default_attributes().with_active(false).with_visible(false).with_decorations(false),
            )
            .unwrap();
        let saved = WindowPlacement { left: 100, top: 100, maximized: true, ..p };
        let max_frame = Frame::install(
            &max_window,
            WindowsFrame { placement: Some(saved), ..config },
            &opts,
            event_loop.create_proxy(),
        )
        .unwrap();
        max_frame.presented();
        let h = max_frame.hwnd;
        assert_ne!(IsZoomed(h), 0);
        assert_eq!(GetFocus(), old_focus);
        let mut actual = std::mem::zeroed();
        GetClientRect(h, &mut actual);
        let info = geometry::monitor(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)).unwrap();
        let work = geometry::maximized_client(info.rcMonitor);
        assert_eq!((actual.right, actual.bottom), (work.right - work.left, work.bottom - work.top));
        assert_eq!(placement(&max_window), Some(saved));
        ShowWindow(h, SW_SHOWNOACTIVATE);
        assert_eq!(GetFocus(), old_focus);
        assert_eq!(placement(&max_window), Some(WindowPlacement { maximized: false, ..saved }));
        max_frame.hide();
    }
}

#[derive(Default)]
struct Smoke {
    hwnd: HWND,
    phase: usize,
    player: HWND,
    player_frames: usize,
    player_closed: bool,
    saved: Option<WindowPlacement>,
    cover: Option<crate::ImageId>,
    mini_image: Option<crate::ImageId>,
    hiding: bool,
    sleeping: bool,
    restored: usize,
    started: Option<std::time::Instant>,
    menu_open: bool,
    held: usize,
}

impl Smoke {
    /// The button goes up outside of a window that became smaller, so the window has to forget it before. Returns
    /// whether that was seen.
    fn forgets_the_button(&mut self, ctx: &mut Context) -> bool {
        self.held += 1;
        ctx.request_repaint();
        match self.held {
            1 => unsafe {
                let at = (300 << 16) | 300;
                PostMessageW(self.hwnd, WM_MOUSEMOVE, 0, at);
                PostMessageW(self.hwnd, WM_LBUTTONDOWN, 1, at);
            },
            2..50 if !ctx.input.down => self.held = 1,
            2..50 => {
                assert_eq!(unsafe { GetCapture() }, self.hwnd);
                // It is as large as that already, so nothing else happens.
                ctx.window_command(HostCommand::Restore);
                self.held = 50;
            }
            50..60 => {}
            _ => {
                assert!(!ctx.input.down);
                return true;
            }
        }
        false
    }

    fn assert_out_of_sight(&self) {
        if std::env::var_os("GLASS_TEST_MINIMIZE").is_some() {
            assert_ne!(unsafe { IsIconic(self.hwnd) }, 0);
        } else {
            assert_eq!(unsafe { IsWindowVisible(self.hwnd) }, 0);
        }
    }
}

impl crate::App for Smoke {
    fn setup(&mut self, ctx: &mut Context) {
        self.cover = Some(ctx.add_image(1, 1, vec![255; 4]));
        ctx.text.title = "Shared title face".into();
        let wake = ctx.waker().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(30));
            wake.wake();
        });
    }

    fn tray_sleep_delay(&self, _: bool) -> std::time::Duration {
        std::time::Duration::from_millis(250)
    }

    fn release_after_minimize(&self) -> Option<std::time::Duration> {
        std::env::var_os("GLASS_TEST_MINIMIZE").map(|_| std::time::Duration::from_millis(200))
    }

    fn minimized_interval(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(10))
    }

    fn sleep(&mut self, ctx: &mut Context) {
        assert!(self.hiding && !self.sleeping && !self.menu_open);
        self.assert_out_of_sight();
        self.sleeping = true;
        self.cover = None;
        ctx.waker().unwrap().wake();
    }

    fn awake(&mut self, ctx: &mut Context) {
        assert!(self.sleeping);
        self.assert_out_of_sight();
        assert_eq!(ctx.text.title, "Shared title face");
        self.sleeping = false;
        if self.menu_open {
            let wake = ctx.waker().unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(550));
                wake.wake();
            });
        }
        self.cover = Some(ctx.add_image(1, 1, vec![255; 4]));
    }

    fn loading(&self) -> bool {
        // Simulate an outstanding image on the first attempt.
        self.started.is_some() && self.restored < 2
    }

    fn woken(&mut self, ctx: &mut Context) {
        if self.sleeping {
            ctx.prepare_window();
            ctx.prepare_window();
            if std::env::var_os("GLASS_TEST_MENU").is_some() {
                self.menu_open = true;
                ctx.set_tray_menu_open(true);
            } else {
                self.started = Some(std::time::Instant::now());
                ctx.show_window_no_activate();
            }
        } else if self.menu_open {
            self.assert_out_of_sight();
            self.menu_open = false;
            ctx.set_tray_menu_open(false);
            self.started = Some(std::time::Instant::now());
            ctx.show_window_no_activate();
        } else {
            ctx.window_command(HostCommand::Close);
        }
    }

    fn window_created(&mut self, window: &Window) {
        self.hwnd = handle(window).unwrap();
        assert_eq!(unsafe { IsWindowVisible(self.hwnd) }, 0);
    }

    fn mini_window(&self) -> Option<crate::MiniWindow> {
        (!self.player_closed && self.phase >= 4).then(|| crate::MiniWindow {
            size: (320., 240.),
            min_size: (240., 180.),
            max_size: (480., 360.),
            ..Default::default()
        })
    }

    fn mini_created(&mut self, window: &Window) {
        self.player = handle(window).unwrap();
        assert_ne!(self.hwnd, self.player);
        unsafe {
            assert_eq!(IsWindowVisible(self.player), 0);
            let mut limits: MINMAXINFO = std::mem::zeroed();
            SendMessageW(self.player, WM_GETMINMAXINFO, 0, (&mut limits as *mut MINMAXINFO) as isize);
            let dip = |v: f32| (v * GetDpiForWindow(self.player) as f32 / 96.).round() as i32;
            assert_eq!((limits.ptMinTrackSize.x, limits.ptMinTrackSize.y), (dip(240.), dip(180.)));
            assert_eq!((limits.ptMaxTrackSize.x, limits.ptMaxTrackSize.y), (dip(480.), dip(360.)));
        }
    }

    fn update_mini(&mut self, ctx: &mut Context, info: &FrameInfo) {
        self.player_frames += 1;
        assert_eq!(ctx.text.title, "Shared title face");
        assert!((ctx.screen.width() - 320.).abs() <= 1.);
        ctx.caption_area(rect(0., 0., 320., 40.));
        ctx.background().image(rect(0., 40., 160., 160.), 0., self.cover.unwrap(), rect(0., 0., 1., 1.), crate::Color::WHITE);
        unsafe {
            assert_ne!(GetFocus(), self.player);
            assert_ne!(GetForegroundWindow(), self.player);
            if self.player_frames == 1 {
                let id = ctx.add_image(1, 1, vec![255; 4]);
                assert_ne!(id, self.cover.unwrap());
                self.mini_image = Some(id);
                ctx.request_repaint();
            } else {
                assert_ne!(IsWindowVisible(self.player), 0);
                let style = GetWindowLongW(self.player, GWL_EXSTYLE) as u32;
                assert_ne!(style & WS_EX_NOACTIVATE, 0);
                assert_ne!(style & WS_EX_TOPMOST, 0);
                assert_eq!(SendMessageW(self.player, WM_MOUSEACTIVATE, 0, 0), MA_NOACTIVATE as isize);
                if self.player_frames == 2 {
                    // The menu event must reach this window only.
                    SendMessageW(self.player, WM_SYSCOMMAND, SC_KEYMENU as usize, 0);
                }
                if info.open_menu {
                    ctx.window_command(HostCommand::Close);
                }
            }
        }
    }

    fn mini_placement(&mut self, saved: WindowPlacement) {
        self.saved = Some(saved);
    }

    fn mini_closed(&mut self) {
        let saved = self.saved.expect("placement before close");
        assert_eq!((saved.width, saved.height), (320, 240));
        self.player_closed = true;
    }

    fn update(&mut self, ctx: &mut Context, info: &FrameInfo) {
        assert!(!info.open_menu);
        ctx.clear_color = crate::Color::BLACK;
        ctx.maximize_rect(rect(ctx.screen.width() - 90., 0., 45., 64.));
        self.phase += 1;
        assert_ne!(unsafe { GetForegroundWindow() }, self.hwnd);
        assert_ne!(unsafe { GetFocus() }, self.hwnd);
        if self.hiding {
            let Some(start) = self.started else { return };
            assert!(!self.sleeping);
            self.restored += 1;
            if self.restored <= 2 {
                self.assert_out_of_sight();
                ctx.background().image(rect(8., 8., 48., 48.), 0., self.cover.unwrap(), rect(0., 0., 1., 1.), crate::Color::WHITE);
                ctx.request_repaint();
            } else {
                assert_ne!(unsafe { IsWindowVisible(self.hwnd) }, 0);
                assert_eq!(unsafe { IsIconic(self.hwnd) }, 0);
                println!("restored after {:?} including a simulated missing image", start.elapsed());
                ctx.window_command(HostCommand::Close);
            }
            return;
        }
        match self.phase {
            1 => assert_eq!(unsafe { IsWindowVisible(self.hwnd) }, 0),
            2 => {
                assert_ne!(unsafe { IsWindowVisible(self.hwnd) }, 0);
                ctx.hide_window();
                ctx.show_window_no_activate();
            }
            3 => assert_eq!(unsafe { IsWindowVisible(self.hwnd) }, 0),
            _ => {
                assert_ne!(unsafe { IsWindowVisible(self.hwnd) }, 0);
                if self.player_closed {
                    if self.held <= 60 && !self.forgets_the_button(ctx) {
                        return;
                    }
                    let id = ctx.add_image(1, 1, vec![255; 4]);
                    assert_ne!(id, self.mini_image.unwrap());
                    self.hiding = true;
                    if self.release_after_minimize().is_some() {
                        unsafe { ShowWindow(self.hwnd, SW_SHOWMINNOACTIVE); }
                    } else {
                        ctx.hide_window();
                    }
                }
                return;
            }
        }
        ctx.request_repaint();
    }

    fn closed(&mut self) {
        assert!(self.phase >= 5 && self.restored >= 3);
        assert!(self.player_frames >= 3 && self.player_closed);
    }
}
