//! Win32 custom non-client area for a winit window. All calls run on
//! its owning thread. Use the common-controls subclass chain so AccessKit
//! and winit continue receiving window, DPI and accessibility messages.

use super::{Areas, WindowPlacement, WindowsFrame, placement as geometry};
use crate::{FrameInfo, HostCommand, app::HostEvent, input::Event, vec2};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{Dwm::*, Gdi::*},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{MARGINS, SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS},
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
use winit::{
    event_loop::EventLoopProxy,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

fn handle(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

pub(crate) fn show_no_activate(window: &Window) {
    if let Some(hwnd) = handle(window) {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// In seconds, as the user has set it in Windows.
pub(crate) fn double_click_time() -> f64 {
    f64::from(unsafe { GetDoubleClickTime() }) / 1000.
}

fn contrast() -> bool {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut value = HIGHCONTRASTW { cbSize: size, ..unsafe { std::mem::zeroed() } };
    unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&mut value as *mut HIGHCONTRASTW).cast(), 0) != 0
            && value.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

fn appearance(hwnd: HWND, fullscreen: bool) {
    let set = |attr: i32, value: i32| unsafe {
        DwmSetWindowAttribute(hwnd, attr as u32, (&value as *const i32).cast(), size_of::<i32>() as u32);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_CAPTION_COLOR, 0);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, if fullscreen { DWMWCP_DONOTROUND } else { DWMWCP_ROUND });
    let margins =
        MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: i32::from(!fullscreen), cyBottomHeight: 0 };
    unsafe {
        DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

/// The smallest size of a window with this frame, whatever its options say, in points.
pub(crate) fn smallest(asked: (f32, f32)) -> (f32, f32) {
    (asked.0.max(800.), asked.1.max(600.))
}

fn pixels(size: (f32, f32), scale: f32) -> POINT {
    POINT { x: (size.0 * scale).round() as i32, y: (size.1 * scale).round() as i32 }
}

fn screen_point(lp: LPARAM) -> POINT {
    POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 }
}

fn client_point(hwnd: HWND, lp: LPARAM) -> POINT {
    let mut point = screen_point(lp);
    unsafe {
        ScreenToClient(hwnd, &mut point);
    }
    point
}

fn hit_test(areas: &Areas, p: POINT, size: RECT, border: (i32, i32), scale: f32) -> u32 {
    let x = if p.x < border.0 {
        -1
    } else if p.x >= size.right - border.0 {
        1
    } else {
        0
    };
    let y = if p.y < border.1 {
        -1
    } else if p.y >= size.bottom - border.1 {
        1
    } else {
        0
    };
    match (x, y) {
        (-1, -1) => HTTOPLEFT,
        (0, -1) => HTTOP,
        (1, -1) => HTTOPRIGHT,
        (-1, 0) => HTLEFT,
        (1, 0) => HTRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (0, 1) => HTBOTTOM,
        (1, 1) => HTBOTTOMRIGHT,
        _ => {
            let at = vec2(p.x as f32, p.y as f32) / scale;
            if areas.client.iter().any(|r| r.contains(at)) {
                return HTCLIENT;
            }
            if let Some(buttons) = areas.buttons
                && let Some(i) = buttons.iter().position(|r| r.contains(at))
            {
                return [HTMINBUTTON, HTMAXBUTTON, HTCLOSE][i];
            }
            if areas.caption.iter().any(|r| r.contains(at)) { HTCAPTION } else { HTCLIENT }
        }
    }
}

pub(crate) struct Frame {
    hwnd: HWND,
    id: winit::window::WindowId,
    mini: Cell<Option<((f32, f32), bool)>>,
    proxy: EventLoopProxy<HostEvent>,
    min: (f32, f32),
    areas: RefCell<Areas>,
    scale: Cell<f32>,
    dpi: Cell<u32>,
    high_contrast: Cell<bool>,
    hovering: Cell<bool>,
    pressed: Cell<bool>,
    fullscreen: Cell<Option<(WINDOWPLACEMENT, u32)>>,
    pending: Cell<Option<bool>>,
}

impl Frame {
    pub(crate) fn install(
        window: &Window,
        config: WindowsFrame,
        options: &crate::Options,
        proxy: EventLoopProxy<HostEvent>,
    ) -> Result<Rc<Self>, String> {
        let hwnd = handle(window).ok_or("missing Win32 window")?;
        let bounds = geometry::initial(window, config, options.size, options.min_size)
            .ok_or("no available work area")?;
        let frame = Rc::new(Self {
            hwnd,
            id: window.id(),
            mini: Cell::new(None),
            proxy,
            min: options.min_size,
            areas: RefCell::default(),
            scale: Cell::new(window.scale_factor() as f32),
            dpi: Cell::new(unsafe { GetDpiForWindow(hwnd) }.max(1)),
            high_contrast: Cell::new(contrast()),
            hovering: Cell::new(false),
            pressed: Cell::new(false),
            fullscreen: Cell::new(None),
            pending: Cell::new(options.visible.then_some(config.activate)),
        });
        // A subclass owns one strong reference until WM_NCDESTROY, even if
        // the app retains its Arc<Window> past the end of the event loop.
        let ptr = Rc::into_raw(frame.clone());
        unsafe {
            if SetWindowSubclass(hwnd, Some(procedure), 1, ptr as usize) == 0 {
                drop(Rc::from_raw(ptr));
                return Err("failed to install window subclass".into());
            }
            let flags = WTA_OPTIONS { dwFlags: 0x10000, dwMask: 0x10000 };
            SetWindowThemeAttribute(
                hwnd,
                WTA_NONCLIENT,
                (&flags as *const WTA_OPTIONS).cast(),
                size_of::<WTA_OPTIONS>() as u32,
            );
            appearance(hwnd, false);
            // winit keeps these styles on undecorated top-level windows.
            // Preserve its private flags and any styles added by the host.
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            SetWindowLongW(hwnd, GWL_STYLE, (style | WS_OVERLAPPEDWINDOW) as i32);
            if SetWindowPos(
                hwnd,
                0,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if config.placement.is_some_and(|p| p.maximized) {
                // Windows initializes rcNormalPosition lazily. Query it while
                // still restored, before setting WS_MAXIMIZE. The first GPU
                // frame then has the final size and no show call takes focus.
                geometry::normal(hwnd).ok_or("cannot retain normal window bounds")?;
                let display = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let work = geometry::monitor(display).ok_or("missing work area")?.rcWork;
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                SetWindowLongW(hwnd, GWL_STYLE, (style | WS_MAXIMIZE) as i32);
                if SetWindowPos(
                    hwnd,
                    0,
                    work.left,
                    work.top,
                    work.right - work.left,
                    work.bottom - work.top,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
                ) == 0
                {
                    return Err(std::io::Error::last_os_error().to_string());
                }
            }
        }
        Ok(frame)
    }

    pub(crate) fn update(&self, info: &mut FrameInfo) {
        info.high_contrast = self.high_contrast.get();
        info.fullscreen = self.fullscreen.get().is_some();
        info.maximized = !info.fullscreen && unsafe { IsZoomed(self.hwnd) != 0 };
    }

    pub(crate) fn layout(&self, areas: &mut Areas, scale: f32) {
        self.scale.set(scale);
        std::mem::swap(&mut *self.areas.borrow_mut(), areas);
    }

    pub(crate) fn hide(&self) {
        self.pending.set(None);
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub(crate) fn mini_player(&self, max: (f32, f32), activate: bool) {
        self.mini.set(Some((max, activate)));
        unsafe {
            if !activate {
                let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, (style | WS_EX_NOACTIVATE) as i32);
            }
            SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
    }

    pub(crate) fn request_show(&self, activate: bool) {
        self.pending.set(Some(activate && self.mini.get().is_none_or(|(_, active)| active)));
    }

    /// Only called after a successful present, including a retry after surface loss.
    pub(crate) fn presented(&self) {
        let Some(activate) = self.pending.take() else { return };
        let hwnd = self.hwnd;
        unsafe {
            let mode = match (activate, IsIconic(hwnd) != 0, IsZoomed(hwnd) != 0) {
                (true, true, _) => SW_RESTORE,
                (true, ..) => SW_SHOW,
                (false, _, true) => SW_SHOWNA,
                _ => SW_SHOWNOACTIVATE,
            };
            ShowWindow(hwnd, mode);
            if activate {
                SetForegroundWindow(hwnd);
            } else {
                let z = if self.mini.get().is_some() { HWND_TOPMOST } else { HWND_BOTTOM };
                SetWindowPos(hwnd, z, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            }
        }
    }

    pub(crate) fn command(&self, command: &HostCommand) -> bool {
        // Queue system commands so they follow the same path as the native
        // menu. Never send a second click after the shell handled a button.
        let action = match command {
            HostCommand::Minimize => SC_MINIMIZE,
            HostCommand::Maximize if self.fullscreen.get().is_none() => SC_MAXIMIZE,
            HostCommand::Restore if self.fullscreen.get().is_none() => SC_RESTORE,
            HostCommand::Fullscreen(on) => {
                self.fullscreen(*on);
                return true;
            }
            HostCommand::StartDrag | HostCommand::Maximize | HostCommand::Restore
                if self.fullscreen.get().is_some() =>
            {
                return true;
            }
            _ => return false,
        };
        unsafe {
            // Windows does none of these while a window holds the mouse, as after the second press of a double click.
            if GetCapture() == self.hwnd {
                // The button may go up outside of the window that gets smaller, and nobody would say so.
                self.send(Event::PointerCanceled);
                ReleaseCapture();
            }
            PostMessageW(self.hwnd, WM_SYSCOMMAND, action as usize, 0);
        }
        true
    }

    fn fullscreen(&self, enabled: bool) {
        let hwnd = self.hwnd;
        if enabled == self.fullscreen.get().is_some() {
            return;
        }
        unsafe {
            if enabled {
                let Some(saved) = geometry::normal(hwnd) else { return };
                let Some(m) = geometry::monitor(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) else {
                    return;
                };
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                self.fullscreen.set(Some((saved, style)));
                let r = m.rcMonitor;
                SetWindowLongW(hwnd, GWL_STYLE, (style & !(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE)) as i32);
                appearance(hwnd, true);
                SetWindowPos(
                    hwnd,
                    0,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOZORDER,
                );
            } else if let Some((mut saved, style)) = self.fullscreen.take() {
                let visible = IsWindowVisible(hwnd) != 0;
                if !visible {
                    saved.showCmd = SW_HIDE as u32;
                } else if GetActiveWindow() != hwnd {
                    saved.showCmd = SW_SHOWNA as u32;
                }
                SetWindowLongW(
                    hwnd,
                    GWL_STYLE,
                    ((style & !WS_VISIBLE) | if visible { WS_VISIBLE } else { 0 }) as i32,
                );
                appearance(hwnd, false);
                SetWindowPlacement(hwnd, &saved);
                SetWindowPos(
                    hwnd,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
                );
            }
        }
    }

    fn pointer(&self, p: POINT) {
        let point = vec2(p.x as f32, p.y as f32) / self.scale.get();
        self.send(Event::PointerMoved(point));
    }

    fn send(&self, event: Event) {
        let _ = self.proxy.send_event(HostEvent::Caption(self.id, event));
    }
}

pub(super) fn placement(window: &Window) -> Option<WindowPlacement> {
    let hwnd = handle(window)?;
    // Fullscreen removes the caption style. Inspect the HWND rather than
    // requiring a v6 common-controls activation context for GetWindowSubclass.
    if unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_CAPTION == 0 {
        return None;
    }
    geometry::read(hwnd)
}

// SAFETY: installed and removed on the HWND's owning thread. The subclass
// owns a strong Rc. Take another while dispatching as DefSubclassProc and
// other USER calls can re-enter and even destroy the window.
unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        let ptr = data as *const Frame;
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(procedure), id);
            drop(Rc::from_raw(ptr));
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        Rc::increment_strong_count(ptr);
        let frame = Rc::from_raw(ptr);
        let fullscreen = frame.fullscreen.get().is_some();
        let button = matches!(wp as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE);
        match msg {
            WM_NCCALCSIZE => {
                // The first RECT is the proposed window in both forms of this message.
                if !fullscreen && IsZoomed(hwnd) != 0 && lp != 0 {
                    let r = lp as *mut RECT;
                    *r = geometry::maximized_client(*r);
                    if let Some(((w, h), _)) = frame.mini.get() {
                        let scale = frame.dpi.get() as f32 / 96.;
                        (*r).right = (*r).left + ((*r).right-(*r).left)*4/5;
                        (*r).bottom = (*r).top + ((*r).bottom-(*r).top)*4/5;
                        (*r).right = (*r).right.min((*r).left + (w * scale).round() as i32);
                        (*r).bottom = (*r).bottom.min((*r).top + (h * scale).round() as i32);
                    }
                }
                return 0;
            }
            WM_MOUSEACTIVATE if frame.mini.get().is_some_and(|(_, active)| !active) => {
                return MA_NOACTIVATE as _;
            }
            WM_WINDOWPOSCHANGING if !fullscreen && frame.mini.get().is_some() && lp != 0 => {
                // Moving to a smaller display at the same DPI need not produce
                // WM_DPICHANGED. Cap even a move-only request at the destination.
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                let pos = &mut *(lp as *mut WINDOWPOS);
                let mut r = std::mem::zeroed();
                if GetWindowRect(hwnd, &mut r) != 0 && IsIconic(hwnd) == 0 {
                    let (x, y) = if pos.flags & SWP_NOMOVE != 0 { (r.left, r.top) } else { (pos.x, pos.y) };
                    let (w, h) = if pos.flags & SWP_NOSIZE != 0 {
                        (r.right - r.left, r.bottom - r.top)
                    } else {
                        (pos.cx, pos.cy)
                    };
                    let dest = RECT { left: x, top: y, right: x.saturating_add(w), bottom: y.saturating_add(h) };
                    if let Some(info) = geometry::monitor(MonitorFromRect(&dest, MONITOR_DEFAULTTONEAREST)) {
                        let a = info.rcWork;
                        let cap = ((a.right - a.left) * 4 / 5, (a.bottom - a.top) * 4 / 5);
                        if w > cap.0 || h > cap.1 {
                            pos.cx = w.min(cap.0);
                            pos.cy = h.min(cap.1);
                            pos.flags &= !SWP_NOSIZE;
                        }
                    }
                }
                return result;
            }
            WM_GETMINMAXINFO if lp != 0 => {
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                let scale = frame.dpi.get() as f32 / 96.;
                let limits = &mut *(lp as *mut MINMAXINFO);
                if let Some(((w, h), _)) = frame.mini.get() {
                    limits.ptMaxTrackSize = POINT {
                        x: (w * scale).round() as i32,
                        y: (h * scale).round() as i32,
                    };
                    if let Some(info) = geometry::monitor(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) {
                        let work = info.rcWork;
                        limits.ptMaxTrackSize.x = limits.ptMaxTrackSize.x.min((work.right-work.left)*4/5);
                        limits.ptMaxTrackSize.y = limits.ptMaxTrackSize.y.min((work.bottom-work.top)*4/5);
                    }
                    limits.ptMaxSize = limits.ptMaxTrackSize;
                }
                limits.ptMinTrackSize = pixels(frame.min, scale);
                if frame.mini.get().is_some() {
                    limits.ptMinTrackSize.x = limits.ptMinTrackSize.x.min(limits.ptMaxTrackSize.x);
                    limits.ptMinTrackSize.y = limits.ptMinTrackSize.y.min(limits.ptMaxTrackSize.y);
                }
                return result;
            }
            WM_NCHITTEST => {
                if fullscreen {
                    return HTCLIENT as _;
                }
                let p = client_point(hwnd, lp);
                let mut rect = std::mem::zeroed();
                GetClientRect(hwnd, &mut rect);
                let border = if IsZoomed(hwnd) != 0 || frame.pressed.get() {
                    (0, 0)
                } else {
                    let dpi = frame.dpi.get();
                    let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    (
                        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad,
                        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad,
                    )
                };
                return hit_test(&frame.areas.borrow(), p, rect, border, frame.scale.get()) as _;
            }
            WM_DPICHANGED => {
                let old = frame.dpi.replace(wp as u16 as u32) as f32;
                frame.scale.set(frame.scale.get() * (wp as u16 as f32 / old));
                // winit owns the suggested rectangle and ScaleFactorChanged event.
            }
            WM_ERASEBKGND => return 1,
            WM_DWMCOMPOSITIONCHANGED => appearance(hwnd, fullscreen),
            WM_SETTINGCHANGE if wp as u32 == SPI_SETHIGHCONTRAST => {
                frame.high_contrast.set(contrast());
                let _ = frame.proxy.send_event(HostEvent::Wake);
            }
            WM_SYSCOMMAND if wp as u32 & 0xfff0 == SC_KEYMENU && lp == 0 && !fullscreen => {
                let _ = frame.proxy.send_event(HostEvent::AppMenu(frame.id));
                return 0;
            }
            WM_NCMOUSEMOVE if button => {
                if !frame.hovering.replace(true) {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_NONCLIENT | TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                }
                frame.pointer(client_point(hwnd, lp));
                // Continue through Windows so HTMAXBUTTON can open Snap Layouts.
            }
            WM_NCMOUSELEAVE => {
                if frame.hovering.replace(false) && !frame.pressed.get() {
                    frame.send(Event::PointerLeft);
                }
            }
            WM_NCMOUSEMOVE if frame.hovering.replace(false) => frame.send(Event::PointerLeft),
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button => {
                // Let the drawn control decide the action (including disabled
                // buttons and close-to-tray). Never also run the native click.
                frame.pointer(client_point(hwnd, lp));
                frame.pressed.set(true);
                SetCapture(hwnd);
                frame.send(Event::PointerDown);
                return 0;
            }
            // Windows moves the window or opens its menu. The keyboard focus is no longer shown.
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN if !button => frame.send(Event::FrameDown),
            WM_MOUSEMOVE if frame.pressed.get() => {
                frame.pointer(screen_point(lp));
                return 0;
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP if frame.pressed.replace(false) => {
                frame.pointer(if msg == WM_LBUTTONUP { screen_point(lp) } else { client_point(hwnd, lp) });
                if GetCapture() == hwnd {
                    ReleaseCapture();
                }
                frame.send(Event::PointerUp);
                return 0;
            }
            WM_CAPTURECHANGED | WM_CANCELMODE if frame.pressed.replace(false) => {
                frame.send(Event::PointerCanceled);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests;
