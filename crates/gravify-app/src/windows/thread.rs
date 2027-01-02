//! The thread for everything of Windows that may be slow: Explorer, the media controls, notifications, files. It has a
//! window that is never shown, because Windows sends some messages only to windows.

use super::icon::{self, Face, Icon, Worn};
use super::media::{Controls, TIMELINE};
use super::now::{Now, Press, Way};
use super::power::Awake;
use super::taskbar::{self, Recent, Toolbar};
use super::toast::{self, Toasts};
use super::tray::{self, Choice, Tray};
use super::{confirm, instance, registry, Ask, Asker, Question};
use ::windows::core::{w, HSTRING, PCWSTR};
use ::windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use ::windows::Win32::System::DataExchange::COPYDATASTRUCT;
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification, HPOWERNOTIFY,
};
use ::windows::Win32::UI::Shell::{ShellExecuteW, NINF_KEY, NIN_SELECT};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW, IsIconic,
    IsWindowVisible, KillTimer, PostMessageW, RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW,
    SetTimer, UnregisterClassW, DEVICE_NOTIFY_WINDOW_HANDLE, HSHELL_APPCOMMAND, MSG, PBT_APMRESUMEAUTOMATIC,
    PBT_APMSUSPEND, SW_SHOWNORMAL, WM_APP, WM_CANCELMODE, WM_CONTEXTMENU, WM_COPYDATA, WM_ENDSESSION, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NULL, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use gravify_runtime::{Autostart, DiskCache};
use gravify_state::settings::Language;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const NEWS: u32 = WM_APP + 2;
/// Enter or the space bar on the icon next to the clock.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
/// Tells the position of the song.
const POSITION: usize = 1;
/// The notification does not wait any longer for its picture.
const PICTURE: usize = 2;
const PICTURE_MS: u32 = 1500;
/// The pointer moves often, but the window has to get ready only once.
const HOVER: Duration = Duration::from_secs(1);
/// Windows ends a program that takes more than five seconds to say goodbye.
const GOODBYE: Duration = Duration::from_secs(4);

/// Shown by the media controls for a song without a cover.
const PLACEHOLDER: &[u8] = include_bytes!("../../../../assets/icon/gravify.png");
/// How large the covers for Windows are, in pixels.
pub const COVER: u32 = 300;

/// Finds a picture among those already loaded.
pub type Covers = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send>;

/// What does not change while the program runs.
pub struct Setup {
    /// The AppUserModelID.
    pub app: String,
    pub exe: String,
    pub class: String,
    /// For icons and covers that Windows wants as files.
    pub dir: PathBuf,
    /// Where shortcuts to the program may be.
    pub shortcuts: Vec<PathBuf>,
    /// For tests: takes no focus, asks nothing, and leaves no trace.
    pub quiet: bool,
    /// Whether the graphics card draws in this run.
    pub hardware: bool,
    /// Whether it may change what Windows starts at sign-in and who opens links.
    pub registers: bool,
    /// The encoded picture with this address, if it is there already.
    pub covers: Covers,
}

/// What the settings ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wishes {
    pub controls: bool,
    pub toasts: bool,
    pub icon: Icon,
    pub autostart: Autostart,
    pub links: bool,
    pub language: Language,
}

pub enum Tell {
    /// The program's window, as a number because handles stay on their thread.
    Window(isize),
    Now(Box<Now>),
    /// The cover with this address has arrived, or cannot be had.
    Cover(Arc<str>),
    Wishes(Wishes),
    /// What the icon next to the clock tells.
    Face(Face),
    Recents(Vec<Recent>),
    /// The taskbar has a new button for the window.
    Button,
    /// The window is on a screen with another scale.
    Scale,
    /// The user has come to the window, perhaps from the settings of Windows.
    Focus,
    /// The page of Windows about notifications.
    NotificationSettings,
    /// The program is ending.
    Leave,
    Stop,
}

#[derive(Clone)]
pub struct Teller {
    to: mpsc::Sender<Tell>,
    window: isize,
}

impl Teller {
    #[cfg(test)]
    pub fn to_nobody() -> Self {
        Self { to: mpsc::channel().0, window: 0 }
    }

    pub fn tell(&self, news: Tell) {
        let ends = matches!(news, Tell::Leave | Tell::Stop);
        if self.to.send(news).is_ok() {
            if ends {
                // Closes the menu of the icon. Nothing is heard while it is open, and the icon would stay behind.
                let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_CANCELMODE, WPARAM(0), LPARAM(0)) };
            }
            let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), NEWS, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub struct Thread {
    pub teller: Teller,
    ended: mpsc::Sender<()>,
    stopped: mpsc::Receiver<()>,
}

impl Thread {
    pub fn start(setup: Setup, ask: Asker, controls: Arc<AtomicBool>) -> Result<Self, String> {
        let (to, news) = mpsc::channel();
        let (ready, begun) = mpsc::channel();
        let (ended, end) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let work = move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            match make_window(&setup.class, ask.clone(), end) {
                Ok(me) => {
                    let _ = ready.send(Ok(me.0 as isize));
                    Worker::new(me, setup, ask, controls, news).run();
                }
                Err(e) => drop(ready.send(Err(e.message()))),
            }
            unsafe { CoUninitialize() };
            let _ = stop.send(());
        };
        std::thread::Builder::new().name("windows".into()).spawn(work).map_err(|e| e.to_string())?;
        let window = begun.recv().map_err(|e| e.to_string())??;
        Ok(Self { teller: Teller { to, window }, ended, stopped })
    }

    /// Call when everything is saved. Windows may be waiting for that to shut down.
    pub fn finish(&self) {
        let _ = self.ended.send(());
        self.teller.tell(Tell::Stop);
        let _ = self.stopped.recv_timeout(Duration::from_secs(3));
    }
}

/// What the window of this thread needs to answer a message.
struct Desk {
    ask: Asker,
    ended: mpsc::Receiver<()>,
    /// Messages for [`Worker`]. It cannot get them directly, because a menu that is open runs this window too.
    inbox: RefCell<VecDeque<(u32, usize, isize)>>,
    menu_open: Cell<bool>,
    /// When the pointer on the icon was last passed on.
    hovered: Cell<Option<Instant>>,
    taskbar_created: u32,
    shell_hook: u32,
}

thread_local! {
    static DESK: OnceCell<Desk> = const { OnceCell::new() };
}

fn make_window(class: &str, ask: Asker, ended: mpsc::Receiver<()>) -> ::windows::core::Result<HWND> {
    unsafe {
        let desk = Desk {
            ask,
            ended,
            inbox: RefCell::default(),
            menu_open: Cell::new(false),
            hovered: Cell::new(None),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            shell_hook: RegisterWindowMessageW(w!("SHELLHOOK")),
        };
        DESK.with(|d| drop(d.set(desk)));
        let (name, module) = (HSTRING::from(class), GetModuleHandleW(None)?.into());
        let class = WNDCLASSW {
            lpfnWndProc: Some(message),
            hInstance: module,
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&class);
        // Not one that only gets messages: such a window misses what Windows tells everybody.
        let (style, more) = (WS_POPUP, WS_EX_TOOLWINDOW);
        CreateWindowExW(more, &name, w!("gravify"), style, 0, 0, 0, 0, None, None, Some(module), None)
    }
}

unsafe extern "system" fn message(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let answer = DESK.try_with(|desk| {
        let desk = desk.get()?;
        let waiting = || desk.inbox.borrow().len();
        let before = waiting();
        let answer = answer(desk, m, w, l);
        if waiting() > before {
            // Explorer sends most of its messages without posting them, and `GetMessageW` returns only for a posted one.
            let _ = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) };
        }
        answer
    });
    let answer = answer.ok().flatten();
    answer.map_or_else(|| unsafe { DefWindowProcW(window, m, w, l) }, LRESULT)
}

fn answer(desk: &Desk, m: u32, w: WPARAM, l: LPARAM) -> Option<isize> {
    let later = || desk.inbox.borrow_mut().push_back((m, w.0, l.0));
    match m {
        WM_COPYDATA => {
            let data = l.0 as *const COPYDATASTRUCT;
            if unsafe { instance::asks_to_end(data) } {
                desk.ask.ask(Ask::Quit);
                return Some(1);
            }
            let uri = unsafe { instance::received(data) }?;
            desk.ask.ask(Ask::Open(uri));
            Some(1)
        }
        WM_QUERYENDSESSION => Some(1),
        WM_ENDSESSION if w.0 != 0 => {
            desk.ask.ask(Ask::Quit);
            // The process ends as soon as this returns.
            let _ = desk.ended.recv_timeout(GOODBYE);
            Some(0)
        }
        WM_POWERBROADCAST => {
            match w.0 as u32 {
                PBT_APMSUSPEND => desk.ask.ask(Ask::Suspending),
                PBT_APMRESUMEAUTOMATIC => desk.ask.ask(Ask::Resumed),
                _ => {}
            }
            Some(1)
        }
        tray::CLICKED => {
            let counts = match touched(l.0 as u32) {
                Some(Touch::Near) => desk.hovered.get().is_none_or(|at| at.elapsed() >= HOVER),
                // Windows may say it in two ways, and the menu comes once.
                Some(Touch::Menu) => {
                    let waits = |&(m, _, l): &_| m == tray::CLICKED && touched(l as u32) == Some(Touch::Menu);
                    !desk.inbox.borrow().iter().any(waits)
                }
                touch => touch.is_some(),
            };
            if counts && !desk.menu_open.get() {
                desk.hovered.set(Some(Instant::now()));
                later();
            }
            Some(0)
        }
        WM_TIMER | WM_SETTINGCHANGE => {
            later();
            None
        }
        m if m == desk.taskbar_created => {
            later();
            None
        }
        m if m == desk.shell_hook && w.0 as u32 & 0x7FFF == HSHELL_APPCOMMAND => {
            if let Some(press) = Press::from_command((l.0 >> 16) as u32 & 0x0FFF, false) {
                desk.ask.ask(Ask::Press(press, Way::Hook));
            }
            Some(1)
        }
        _ => None,
    }
}

/// What is done to the icon next to the clock. Spotify wants two clicks for the window. Here one is enough, and the second
/// of two finds it open.
#[derive(Debug, PartialEq, Eq)]
enum Touch {
    Near,
    Click,
    Menu,
}

fn touched(m: u32) -> Option<Touch> {
    match m {
        WM_MOUSEMOVE => Some(Touch::Near),
        WM_LBUTTONUP | NIN_KEYSELECT => Some(Touch::Click),
        WM_RBUTTONUP | WM_CONTEXTMENU => Some(Touch::Menu),
        _ => None,
    }
}

struct Worker {
    me: HWND,
    setup: Setup,
    ask: Asker,
    news: mpsc::Receiver<Tell>,
    window: Option<HWND>,
    wishes: Option<Wishes>,
    now: Now,
    /// The address of the cover that is there for the song.
    cover: Option<Arc<str>>,
    /// The file of the last cover that a notification showed.
    cover_file: Option<PathBuf>,
    toast_waits: bool,
    recents: Vec<Recent>,
    worn: Option<Worn>,
    tray: Tray,
    face: Face,
    toolbar: Toolbar,
    controls: Option<Controls>,
    /// Tells the drawing thread whether there are media controls.
    controls_on: Arc<AtomicBool>,
    toasts: Toasts,
    /// What was last said about it.
    toasts_blocked: Option<bool>,
    awake: Awake,
    sleep_news: Option<HPOWERNOTIFY>,
}

impl Worker {
    fn new(me: HWND, setup: Setup, ask: Asker, controls_on: Arc<AtomicBool>, news: mpsc::Receiver<Tell>) -> Self {
        // Computers with a modern standby tell it only to those who ask.
        let sleep_news = unsafe {
            let _ = RegisterShellHookWindow(me);
            RegisterSuspendResumeNotification(HANDLE(me.0), DEVICE_NOTIFY_WINDOW_HANDLE).ok()
        };
        Self {
            me,
            toasts: Toasts::new(&setup.app, setup.quiet),
            setup,
            ask,
            news,
            window: None,
            wishes: None,
            now: Now::nothing(),
            cover: None,
            cover_file: None,
            toast_waits: false,
            recents: Vec::new(),
            worn: None,
            tray: Tray::new(me),
            face: Face::default(),
            toolbar: Toolbar::new(),
            controls: None,
            controls_on,
            toasts_blocked: None,
            awake: Awake::default(),
            sleep_news,
        }
    }

    fn run(mut self) {
        let mut m = MSG::default();
        while unsafe { GetMessageW(&mut m, None, 0, 0) }.0 > 0 {
            unsafe { DispatchMessageW(&m) };
            // Something may come in while the last is still being done, so both are looked at until nothing is left.
            loop {
                if let Some((m, w, l)) = DESK.with(|d| d.get()?.inbox.borrow_mut().pop_front()) {
                    self.heard(m, w, l);
                } else if let Ok(news) = self.news.try_recv() {
                    if matches!(news, Tell::Stop) {
                        return self.stop();
                    }
                    self.told(news);
                } else {
                    break;
                }
            }
        }
    }

    fn heard(&mut self, m: u32, w: usize, l: isize) {
        match m {
            tray::CLICKED => match touched(l as u32) {
                Some(Touch::Click) => self.ask.ask(Ask::Show),
                Some(Touch::Near) => {
                    let unseen = |w: HWND| unsafe { !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() };
                    if self.window.is_some_and(unseen) {
                        self.ask.ask(Ask::Hover);
                    }
                }
                Some(Touch::Menu) => self.open_menu(),
                None => {}
            },
            WM_TIMER if w == POSITION => {
                if let Some(c) = &mut self.controls {
                    c.tick();
                }
            }
            WM_TIMER => self.show_toast(),
            // The taskbar has changed its color, its size, or is a new one.
            _ => self.show_tray(),
        }
    }

    fn open_menu(&mut self) {
        let hardware = self.setup.hardware;
        let visible = self.window.is_some_and(|w| unsafe { IsWindowVisible(w) }.as_bool());
        let open = |on| DESK.with(|d| d.get().map(|d| d.menu_open.set(on)));
        open(true);
        self.ask.ask(Ask::Menu(true));
        let miniplayer = self.now.uri().is_some();
        let choice = tray::ask(self.me, &tray::menu(visible, miniplayer, hardware), !self.setup.quiet);
        self.ask.ask(Ask::Menu(false));
        open(false);
        match choice {
            Some(Choice::Hide) => self.ask.ask(Ask::Hide),
            Some(Choice::Show) => self.ask.ask(Ask::Show),
            Some(Choice::ToggleHardware) => confirm(Question::hardware(hardware), self.setup.quiet, &self.ask),
            Some(Choice::Reload) => self.ask.ask(Ask::Reload),
            Some(Choice::Reset) => confirm(Question::Reset, self.setup.quiet, &self.ask),
            Some(Choice::Quit) => self.ask.ask(Ask::Quit),
            Some(Choice::OpenMiniplayer) => self.ask.ask(Ask::Miniplayer),
            None => {}
        }
    }

    fn told(&mut self, news: Tell) {
        match news {
            Tell::Window(window) => {
                self.window = Some(HWND(window as _));
                self.put_on_icon();
                self.set_up_controls();
            }
            Tell::Now(now) => self.play(*now),
            Tell::Cover(url) => {
                if self.now.cover(COVER) == Some(&*url) {
                    self.cover = Some(url);
                    self.show_cover();
                    if self.toast_waits {
                        self.show_toast();
                    }
                }
            }
            Tell::Wishes(wishes) => self.follow(wishes),
            Tell::Face(face) => {
                let other = std::mem::replace(&mut self.face, face) != face;
                let ours = self.wishes.as_ref().is_some_and(|w| w.icon == Icon::Gravify);
                // One that was taken away stays away.
                if other && ours && self.tray.is_there() {
                    self.show_tray();
                }
            }
            Tell::Recents(recents) => {
                self.recents = recents;
                self.write_jump_list();
            }
            Tell::Button => {
                if let Some(window) = self.window {
                    self.toolbar.added(window, &self.now);
                }
            }
            Tell::Scale => {
                if let (Some(window), Some(worn)) = (self.window, &mut self.worn) {
                    worn.put_on(window);
                    self.toolbar.update(window, &self.now);
                }
            }
            Tell::Focus => self.look_at_permission(),
            Tell::NotificationSettings if self.setup.quiet => {}
            Tell::NotificationSettings => unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    w!("ms-settings:notifications"),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            },
            Tell::Leave => {
                self.tray.remove();
                self.toasts.clear();
                self.controls = None;
                self.controls_on.store(false, Ordering::Relaxed);
                self.awake.set(false);
            }
            Tell::Stop => {}
        }
    }

    fn follow(&mut self, wishes: Wishes) {
        let old = self.wishes.replace(wishes.clone());
        if old.as_ref().map(|o| &o.icon) != Some(&wishes.icon) {
            self.use_icon(&wishes.icon);
        }
        if self.setup.registers
            && old.as_ref().map(|o| (o.autostart, o.links)) != Some((wishes.autostart, wishes.links))
        {
            let exe = &self.setup.exe;
            let run = registry::set_autostart(registry::RUN, "gravify", wishes.autostart, exe);
            let links = registry::SPOTIFY_LINKS.set(wishes.links, exe);
            for e in [run, links].into_iter().filter_map(Result::err) {
                gravify_log::trouble!("app", "The registry could not be changed: {e}");
            }
        }
        if wishes.toasts {
            if let Some(worn) = &self.worn {
                self.toasts.introduce(&worn.file);
            }
        }
        self.look_at_permission();
        self.set_up_controls();
        // The menus ask for their words when they open. These lie at Windows.
        if old.is_some_and(|o| o.language != wishes.language) {
            self.write_jump_list();
            if let Some(window) = self.window {
                self.toolbar.say_again(window, &self.now);
            }
        }
    }

    fn look_at_permission(&mut self) {
        let blocked = toast::blocked(&self.setup.app);
        if self.toasts_blocked.replace(blocked) != Some(blocked) {
            self.ask.ask(Ask::NotificationsBlocked(blocked));
        }
    }

    fn use_icon(&mut self, icon: &Icon) {
        let ico = icon.load().or_else(|e| {
            gravify_log::trouble!("app", "The icon {icon} cannot be used: {e}");
            Icon::Gravify.load()
        });
        let Ok(ico) = ico else { return };
        match &mut self.worn {
            Some(worn) => worn.change(ico, &self.setup.dir),
            None => self.worn = Some(Worn::new(ico, &self.setup.dir)),
        }
        self.show_tray();
        self.put_on_icon();
        if let Some(worn) = &self.worn {
            icon::update_shortcuts(&self.setup.shortcuts, &self.setup.exe, &worn.file);
        }
        self.write_jump_list();
    }

    fn show_tray(&mut self) {
        if let (Some(worn), Some(wishes)) = (&self.worn, &self.wishes) {
            self.tray.show(&wishes.icon, &worn.ico, self.face);
        }
    }

    fn put_on_icon(&mut self) {
        if let (Some(window), Some(worn)) = (self.window, &mut self.worn) {
            worn.put_on(window);
            let _ = icon::identify(window, &self.setup.app, &self.setup.exe, &worn.file);
        }
    }

    fn write_jump_list(&self) {
        let Some(worn) = &self.worn else { return };
        if self.recents.is_empty() {
            return taskbar::delete_jump_list(&self.setup.app);
        }
        let written = taskbar::write_jump_list(&self.setup.app, &self.setup.exe, &worn.file, &self.recents);
        if let Some(gone) = written.ok().filter(|g| !g.is_empty()) {
            self.ask.ask(Ask::Forget(gone));
        }
    }

    fn set_up_controls(&mut self) {
        let on = self.wishes.as_ref().is_some_and(|w| w.controls);
        match (on, self.window) {
            (true, Some(window)) if self.controls.is_none() => {
                self.controls = Controls::new(window, &self.setup.app, &self.ask).ok();
                if let Some(c) = &mut self.controls {
                    let _ = c.show(&self.now);
                }
                self.show_cover();
            }
            (false, _) => self.controls = None,
            _ => {}
        }
        self.controls_on.store(self.controls.is_some(), Ordering::Relaxed);
        self.set_timer();
    }

    fn set_timer(&self) {
        unsafe {
            if self.controls.is_some() && self.now.is_playing {
                SetTimer(Some(self.me), POSITION, TIMELINE.as_millis() as u32, None);
            } else {
                let _ = KillTimer(Some(self.me), POSITION);
            }
        }
    }

    fn play(&mut self, now: Now) {
        let old = std::mem::replace(&mut self.now, now);
        let other = !self.now.same_item(&old);
        if let Some(c) = &mut self.controls {
            let _ = c.show(&self.now);
        }
        if other {
            self.cover = None;
            if self.now.cover(COVER).is_none() {
                self.show_cover();
            }
        }
        if let Some(window) = self.window {
            self.toolbar.update(window, &self.now);
        }
        // Whether the official client also does this for another device is `unconfirmed`.
        self.awake.set(self.now.is_playing && self.now.here);
        if other || self.now.is_playing != old.is_playing {
            self.set_timer();
        }
        if self.wants_toast() {
            if self.cover.is_some() || self.now.cover(COVER).is_none() {
                self.show_toast();
            } else if !self.toast_waits {
                self.toast_waits = true;
                unsafe { SetTimer(Some(self.me), PICTURE, PICTURE_MS, None) };
            }
        }
    }

    fn cover_bytes(&self) -> Option<Vec<u8>> {
        (self.setup.covers)(self.cover.as_ref()?)
    }

    fn show_cover(&self) {
        if let Some(c) = &self.controls {
            let picture = self.cover_bytes();
            let _ = c.show_cover(picture.as_deref().unwrap_or(PLACEHOLDER));
        }
    }

    fn wants_toast(&self) -> bool {
        let focused = self.window.is_some_and(|w| unsafe { GetForegroundWindow() } == w);
        self.toasts.wants(&self.now, self.wishes.as_ref().is_some_and(|w| w.toasts), focused)
    }

    fn show_toast(&mut self) {
        let _ = unsafe { KillTimer(Some(self.me), PICTURE) };
        self.toast_waits = false;
        if !self.wants_toast() {
            return;
        }
        let picture = self.write_cover();
        if let Err(e) = self.toasts.show(&self.now, picture.as_deref(), &self.ask) {
            gravify_log::trouble!("app", "The notification could not be shown: {}", e.message());
        }
    }

    /// Notifications want their picture as a file.
    fn write_cover(&mut self) -> Option<PathBuf> {
        let bytes = self.cover_bytes()?;
        let end = if bytes.starts_with(b"\x89PNG") { "png" } else { "jpg" };
        let key = DiskCache::key_for_url(self.cover.as_ref()?);
        let path = self.setup.dir.join(format!("cover-{key}.{end}"));
        if self.cover_file.as_ref() != Some(&path) {
            std::fs::create_dir_all(&self.setup.dir).ok()?;
            std::fs::write(&path, bytes).ok()?;
            if let Some(old) = self.cover_file.replace(path.clone()) {
                let _ = std::fs::remove_file(old);
            }
        }
        Some(path)
    }

    fn stop(mut self) {
        self.told(Tell::Leave);
        if let Some(window) = self.window {
            icon::forget(window);
        }
        if let Some(cover) = self.cover_file.take() {
            let _ = std::fs::remove_file(cover);
        }
        if self.setup.quiet {
            self.toasts.leave();
            taskbar::delete_jump_list(&self.setup.app);
        }
        unsafe {
            if let Some(news) = self.sleep_news.take() {
                let _ = UnregisterSuspendResumeNotification(news);
            }
            let _ = DestroyWindow(self.me);
            if let Ok(module) = GetModuleHandleW(None) {
                let _ = UnregisterClassW(&HSTRING::from(&self.setup.class), Some(module.into()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOOK: u32 = WM_APP + 100;

    fn desk() -> (Desk, mpsc::Receiver<Ask>) {
        let (to, asks) = mpsc::channel();
        let desk = Desk {
            ask: Asker { to, wake: Arc::new(|| {}) },
            ended: mpsc::channel().1,
            inbox: RefCell::default(),
            menu_open: Cell::new(false),
            hovered: Cell::new(None),
            taskbar_created: HOOK + 1,
            shell_hook: HOOK,
        };
        (desk, asks)
    }

    #[test]
    fn one_click_on_the_icon_shows_the_window_and_the_right_button_opens_the_menu_once() {
        use ::windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_RBUTTONDOWN};
        let (desk, _asks) = desk();
        let touch = |m: u32| {
            answer(&desk, tray::CLICKED, WPARAM(1), LPARAM(m as isize));
            desk.inbox.borrow_mut().pop_front().and_then(|(_, _, l)| touched(l as u32))
        };
        assert_eq!([WM_LBUTTONDOWN, WM_LBUTTONDBLCLK, WM_RBUTTONDOWN].map(touch), [None, None, None]);
        assert_eq!(
            [WM_LBUTTONUP, NIN_KEYSELECT, WM_RBUTTONUP].map(touch),
            [Some(Touch::Click), Some(Touch::Click), Some(Touch::Menu)]
        );
        for m in [WM_RBUTTONUP, WM_CONTEXTMENU] {
            answer(&desk, tray::CLICKED, WPARAM(1), LPARAM(m as isize));
        }
        assert_eq!(desk.inbox.borrow().len(), 1);
    }

    /// Explorer does not post its messages. Such a one is answered inside of `GetMessageW`, which goes on waiting.
    #[test]
    fn a_click_that_explorer_sends_is_heard_at_once() {
        use ::windows::Win32::UI::WindowsAndMessaging::SendNotifyMessageW;
        let (to, asks) = mpsc::channel();
        let setup = Setup {
            app: "Gravify.Test.Click".into(),
            exe: String::new(),
            class: "GravifyTestClick".into(),
            dir: PathBuf::new(),
            shortcuts: Vec::new(),
            quiet: true,
            hardware: true,
            registers: false,
            covers: Box::new(|_| None),
        };
        let thread = Thread::start(setup, Asker { to, wake: Arc::new(|| {}) }, Arc::default()).unwrap();
        let helper = HWND(thread.teller.window as _);
        for _ in 0..3 {
            // Long enough for the thread to wait for messages again.
            std::thread::sleep(Duration::from_millis(100));
            unsafe { SendNotifyMessageW(helper, tray::CLICKED, WPARAM(1), LPARAM(WM_LBUTTONUP as isize)) }.unwrap();
            assert_eq!(asks.recv_timeout(Duration::from_secs(2)), Ok(Ask::Show));
        }
        thread.finish();
        assert!(asks.try_iter().all(|ask| ask != Ask::Show), "heard twice");
    }

    #[test]
    fn a_link_from_a_second_start_reaches_the_one_that_runs() {
        let (desk, asks) = desk();
        let hand_over = |text: &str| {
            let data = instance::handed_over(text);
            let answer = answer(&desk, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize));
            (answer, asks.try_iter().collect::<Vec<_>>())
        };
        use gravify_model::Uri;
        assert_eq!(hand_over("spotify:album:a"), (Some(1), vec![Ask::Open(Some(Uri::album("a")))]));
        assert_eq!(hand_over(""), (Some(1), vec![Ask::Open(None)]), "started without a link, it only shows itself");
        assert_eq!(hand_over("calc.exe"), (None, vec![]));
    }

    #[test]
    fn a_media_key_for_everybody_is_heard_without_the_focus() {
        let (desk, asks) = desk();
        let key = |code: isize| {
            answer(&desk, HOOK, WPARAM(HSHELL_APPCOMMAND as usize), LPARAM(code << 16));
            asks.try_iter().collect::<Vec<_>>()
        };
        assert_eq!(key(14), [Ask::Press(Press::PlayPause, Way::Hook)]);
        assert_eq!(key(11), [Ask::Press(Press::Next, Way::Hook)]);
        assert_eq!(key(1), [], "back belongs to the window in front");
    }

    #[test]
    fn the_pointer_on_the_icon_is_passed_on_once_and_clicks_always() {
        let (desk, _asks) = desk();
        let tray = |m: u32| {
            answer(&desk, tray::CLICKED, WPARAM(1), LPARAM(m as isize));
            std::mem::take(&mut *desk.inbox.borrow_mut()).len()
        };
        assert_eq!([tray(WM_MOUSEMOVE), tray(WM_MOUSEMOVE), tray(WM_RBUTTONUP), tray(WM_LBUTTONUP)], [1, 0, 1, 1]);
        desk.hovered.set(Instant::now().checked_sub(HOVER));
        assert_eq!(tray(WM_MOUSEMOVE), 1, "it came back later");
        desk.hovered.set(None);
        desk.menu_open.set(true);
        assert_eq!([tray(WM_MOUSEMOVE), tray(WM_RBUTTONUP)], [0, 0], "the menu is open already");
    }
}
