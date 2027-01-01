//! What Windows offers besides a window: the icon next to the clock, the media controls, the taskbar, notifications,
//! links. The slow part runs on a thread of its own ([`thread`]). [`Native`] is the end of it on the thread that draws:
//! it sends what changed and turns what comes back into actions.

mod args;
/// Lets go of the pages that nobody is using. What is needed again comes back from the standby list by itself.
pub fn release_pages() {
    use ::windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    // SAFETY: the pseudo handle of this process is always valid.
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

#[cfg(test)]
mod desktop;
mod dialog;
mod glyphs;
mod icon;
mod instance;
mod media;
mod now;
mod power;
mod registry;
mod taskbar;
mod thread;
mod toast;
mod tray;
mod window;

pub use dialog::{Pick, Picker};
use icon::Face;
pub use icon::Icon;
pub use now::PRODUCT;

use ::windows::core::HSTRING;
use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use ::windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use ::windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, ShowWindowAsync, IDOK, MB_ICONINFORMATION, MB_OKCANCEL, MB_SETFOREGROUND, SW_SHOWMINNOACTIVE,
};
use args::Start;
use gravify_model::jam::Invite;
use gravify_model::{ImageSet, Uri};
use gravify_runtime::{DiskCache, Runtime, Settings};
use gravify_setup::install::APP_ID;
use gravify_state::app::Phase;
use gravify_state::jam::Intent;
use gravify_state::{
    Action, App, Effect, Event, PictureAnswer, PictureRequest, Query, Repeat, Setting, SettingsTask, Shuffle,
};
use gravify_ui::rust_glass::context::HostCommand;
use gravify_ui::rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use gravify_ui::rust_glass::winit::window::Window;
use gravify_ui::rust_glass::Context;
use gravify_ui::words::{called, t};
use instance::{Instance, Names};
use now::{Keys, Now, Press, Way};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use taskbar::Recent;
use thread::{Setup, Tell, Thread, Wishes, COVER};

/// The key in the settings for the list on the taskbar.
const RECENTS: &str = "recently_played";

/// How long an updated program waits for the old one to end.
const AN_ENDING: Duration = Duration::from_secs(15);

/// What the rest of Windows wants from the program.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Press(Press, Way),
    Seek(u64),
    Shuffle(bool),
    Repeat(Repeat),
    /// A page, or only the window.
    Open(Option<Uri>),
    Show,
    /// The first frame is there, and the window has to go to the taskbar or to fill the screen.
    Begin,
    Hide,
    Miniplayer,
    /// The pointer has come to the icon of the tray, and the window cannot be seen.
    Hover,
    /// The menu of the tray has opened or closed.
    Menu(bool),
    Reload,
    ToggleHardware,
    Restart,
    Reset,
    Quit,
    Suspending,
    Resumed,
    /// The user has removed these from the list on the taskbar.
    Forget(Vec<Uri>),
    /// Chosen in a dialog.
    Set(Setting),
    /// What the icon of the user's own looks like.
    IconPreview(ImageSet),
    /// Whether Windows keeps our notifications back.
    NotificationsBlocked(bool),
}

#[derive(Clone)]
pub struct Asker {
    to: mpsc::Sender<Ask>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Asker {
    pub fn ask(&self, ask: Ask) {
        if self.to.send(ask).is_ok() {
            (self.wake)();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    HardwareOff,
    HardwareOn,
    Reset,
}

impl Question {
    fn hardware(on: bool) -> Self {
        if on {
            Self::HardwareOff
        } else {
            Self::HardwareOn
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::HardwareOff => {
                "Are you sure you want to disable hardware acceleration? This will restart the app."
            }
            Self::HardwareOn => "Are you sure you want to enable hardware acceleration? This will restart the app.",
            Self::Reset => {
                "Are you sure you want to reset app data? This will reset the app to its original state and restart it. \
                 You will be logged out and need to log in again."
            }
        }
    }

    fn yes(self) -> Ask {
        match self {
            Self::HardwareOff | Self::HardwareOn => Ask::ToggleHardware,
            Self::Reset => Ask::Reset,
        }
    }
}

/// Asks on a thread of its own, because the box waits for the user.
fn confirm(question: Question, quiet: bool, ask: &Asker) {
    if quiet {
        return ask.ask(question.yes());
    }
    let ask = ask.clone();
    std::thread::spawn(move || {
        let (text, style) = (HSTRING::from(t(question.text())), MB_OKCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND);
        if unsafe { MessageBoxW(None, &text, &HSTRING::from("gravify"), style) } == IDOK {
            ask.ask(question.yes());
        }
    });
}

/// Waits until the user has read it.
#[cfg(not(feature = "silent"))]
pub fn complain(words: &str) {
    use ::windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK};
    let style = MB_OK | MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: both texts live until the box is closed.
    unsafe { MessageBoxW(None, &HSTRING::from(words), &HSTRING::from("gravify"), style) };
}

/// What happens when the program has ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum After {
    #[default]
    Nothing,
    Restart,
    /// Without what it knew.
    Reset,
}

/// This process as the only one of its kind.
pub struct Program {
    start: Start,
    instance: Instance,
    names: Names,
    app: String,
    lab: Option<PathBuf>,
    after: Arc<Mutex<After>>,
}

impl Program {
    /// `None` when another one runs. It has got what this one was started for.
    pub fn begin() -> Option<Self> {
        let start = Start::parse(std::env::args().skip(1));
        let lab = std::env::var_os("GRAVIFY_LAB").map(PathBuf::from);
        let apart = apart(&start, lab.as_deref());
        let names = Names::new(apart.as_deref());
        let patience = if start.updated { AN_ENDING } else { Duration::ZERO };
        let Some(instance) = Instance::claim_soon(&names, patience) else {
            if !instance::hand_over(&names, start.uri.as_ref(), lab.is_none()) {
                gravify_log::trouble!("app", "gravify is running, but does not answer.");
            }
            return None;
        };
        let app = apart.map_or(APP_ID.into(), |a| format!("{APP_ID}.{a}"));
        let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(&app)) };
        Some(Self { start, instance, names, app, lab, after: Arc::default() })
    }

    /// Set for a second client with files of its own.
    pub fn apart(&self) -> Option<&str> {
        self.start.apart.as_deref()
    }

    /// Whether the window shows up by itself once it has something to show.
    pub fn shows_window(&self) -> bool {
        !self.start.minimized
    }

    /// Runs of the lab stay behind what the user is doing.
    pub fn takes_focus(&self) -> bool {
        self.lab.is_none()
    }

    /// Call when nothing runs any more. `files` is what a reset removes.
    pub fn end(self, files: &[PathBuf]) {
        let after = *self.after.lock().unwrap_or_else(|e| e.into_inner());
        if after == After::Reset {
            for path in files {
                let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            }
        }
        // The next one has to find the place empty.
        drop(self.instance);
        if after != After::Nothing {
            let args = self.start.apart.map(|a| format!("--mu={a}"));
            let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(args).spawn());
            if let Err(e) = started {
                gravify_log::trouble!("app", "gravify could not start again: {e}");
            }
        }
    }
}

/// The version of Windows, for the log.
pub fn system() -> String {
    format!("{} {}", std::env::consts::OS, registry::windows_build().unwrap_or_default())
}

/// For the removal of the program: links go back to whoever had them, and Windows forgets the list on the taskbar and the
/// sender of notifications.
pub fn unregister(exe: &Path) {
    if let Err(e) = registry::SPOTIFY_LINKS.set(false, &exe.display().to_string()) {
        gravify_log::trouble!("app", "The links could not be given back: {e}");
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        taskbar::delete_jump_list(APP_ID);
        CoUninitialize();
    }
    toast::forget(APP_ID);
}

/// Ends the running program, for an installer. When it does not answer it is left alone.
pub fn end_running() {
    let lab = std::env::var_os("GRAVIFY_LAB").map(PathBuf::from);
    let names = Names::new(apart(&Start::default(), lab.as_deref()).as_deref());
    if !instance::end(&names, AN_ENDING) {
        gravify_log::trouble!("app", "The running gravify did not end.");
    }
}

/// Runs in the lab never meet the installed program, nor one another when their folders differ.
fn apart(start: &Start, lab: Option<&Path>) -> Option<String> {
    let lab = lab.map(|p| {
        let name = p.to_string_lossy().to_lowercase();
        format!("Lab{:08x}", name.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)))
    });
    match (lab, &start.apart) {
        (Some(lab), Some(mu)) => Some(format!("{lab}_{mu}")),
        (lab, mu) => lab.or(mu.clone()),
    }
}

pub struct Native {
    thread: Option<Thread>,
    ask: Asker,
    asks: mpsc::Receiver<Ask>,
    window: Option<Arc<Window>>,
    /// What the window is called.
    title: String,
    /// See [`Setup::quiet`].
    quiet: bool,
    start_minimized: bool,
    start_maximized: bool,
    has_drawn: bool,
    quitting: bool,
    miniplayer: bool,
    /// What the icon next to the clock was told last.
    face: Face,
    after: Arc<Mutex<After>>,
    /// A page that has to wait until the user is signed in.
    pending: Option<Uri>,
    now: Now,
    /// What was last asked of the network for the media controls.
    cover: Option<PictureRequest>,
    recents: Vec<Recent>,
    keys: Keys,
    controls: Arc<AtomicBool>,
    /// Whether the graphics card draws in this run. The setting may say something else until the next one.
    hardware: bool,
    wishes: Option<Wishes>,
}

impl Native {
    /// `wake` makes the thread that draws call [`Self::run`] soon. `dir` keeps icons and covers for Windows.
    pub fn new(program: &Program, runtime: &Runtime, dir: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let settings = runtime.settings();
        let quiet = program.lab.is_some();
        let (to, asks) = mpsc::channel();
        let ask = Asker { to, wake: Arc::new(wake) };
        let controls = Arc::new(AtomicBool::new(false));
        let covers = runtime.picture_service().clone();
        let setup = Setup {
            app: program.app.clone(),
            exe: std::env::current_exe().unwrap_or_default().display().to_string(),
            class: program.names.class.clone(),
            shortcuts: program.lab.as_ref().map_or_else(icon::shortcut_dirs, |lab| vec![lab.join("shortcuts")]),
            dir,
            quiet,
            hardware: settings.hardware_acceleration,
            registers: !quiet && program.start.apart.is_none(),
            covers: Box::new(move |url| covers.cache().get(&DiskCache::key_for_url(url))),
        };
        // Somebody at this PC would get a second icon, and their media keys would come to us.
        let thread = match crate::places::aside(0, 0) {
            Some(_) => Err("the window is kept aside".into()),
            None => Thread::start(setup, ask.clone(), controls.clone()),
        };
        if let Err(e) = &thread {
            gravify_log::trouble!("app", "Tray, taskbar and media controls are not available: {e}");
        }
        let recents = taskbar::load(settings.extra.get(RECENTS));
        let mut native = Self {
            thread: thread.ok(),
            ask,
            asks,
            window: None,
            title: PRODUCT.into(),
            quiet,
            start_minimized: program.start.minimized,
            start_maximized: program.start.maximized,
            has_drawn: false,
            quitting: false,
            miniplayer: false,
            face: Face::default(),
            after: program.after.clone(),
            pending: program.start.uri.clone(),
            now: Now::nothing(),
            cover: None,
            recents,
            keys: Keys::default(),
            controls,
            hardware: settings.hardware_acceleration,
            wishes: None,
        };
        native.follow(&settings);
        native.tell(Tell::Recents(native.recents.clone()));
        if let icon @ Icon::File(_) = Icon::from(settings.app_icon.as_str()) {
            let ask = native.ask.clone();
            std::thread::spawn(move || icon.preview().map(|p| ask.ask(Ask::IconPreview(p))));
        }
        native
    }

    /// Opens dialogs in front of the window.
    pub fn picker(&self) -> Picker {
        let owner = self.window.as_ref().and_then(|w| handle_of(w)).map_or(0, |h| h.0 as isize);
        Picker { owner, quiet: self.quiet }
    }

    /// Does what the settings page asks of Windows. False when somebody else has to do it.
    pub fn task(&mut self, task: &SettingsTask, runtime: &Runtime) -> bool {
        let (picker, ask) = (self.picker(), self.ask.clone());
        let folder = move |set: fn(String) -> Setting| {
            let path = picker.open(Pick::Folder).and_then(|p| p.into_os_string().into_string().ok());
            path.map(|p| ask.ask(Ask::Set(set(p))))
        };
        match task {
            SettingsTask::Restart => self.ask.ask(Ask::Restart),
            SettingsTask::UseIcon(name) => self.use_icon(&Icon::from(name.as_str()), runtime),
            SettingsTask::PickStorage => drop(std::thread::spawn(move || folder(Setting::CacheDir))),
            SettingsTask::PickSource => drop(std::thread::spawn(move || folder(|p| Setting::Source(p, true)))),
            SettingsTask::PickIcon => {
                let ask = self.ask.clone();
                std::thread::spawn(move || {
                    if let Some((path, preview)) = picker.icon() {
                        ask.ask(Ask::IconPreview(preview));
                        ask.ask(Ask::Set(Setting::Icon(path)));
                    }
                });
            }
            SettingsTask::NotificationPermissions => self.tell(Tell::NotificationSettings),
            _ => return false,
        }
        true
    }

    fn tell(&self, news: Tell) {
        if let Some(thread) = &self.thread {
            thread.teller.tell(news);
        }
    }

    /// Call when the settings have changed.
    pub fn follow(&mut self, settings: &Settings) {
        let wishes = Wishes {
            controls: settings.media_keys_overlay,
            toasts: settings.track_notifications,
            icon: Icon::from(settings.app_icon.as_str()),
            autostart: settings.autostart,
            links: settings.open_spotify_links,
            language: settings.language(),
        };
        if self.wishes.as_ref() != Some(&wishes) {
            self.wishes = Some(wishes.clone());
            self.tell(Tell::Wishes(wishes));
        }
    }

    /// Changes the icon everywhere at once and remembers it. A file that is no icon leaves gravify's own.
    fn use_icon(&mut self, icon: &Icon, runtime: &Runtime) {
        let name = icon.to_string();
        runtime.update_settings(|s| s.app_icon = name);
        self.follow(&runtime.settings());
    }

    /// The window is there, but not visible yet.
    pub fn host_window(&mut self, window: &Arc<Window>) {
        window.set_title(&self.title);
        self.window = Some(window.clone());
        let (Some(thread), Some(handle)) = (&self.thread, handle_of(window)) else { return };
        window::attach(handle, self.ask.clone(), thread.teller.clone(), self.hardware, self.quiet);
        self.tell(Tell::Window(handle.0 as isize));
    }

    /// Does what Windows asked for, and tells it what is new. Quick when there is nothing of either.
    pub fn run(&mut self, ctx: &mut Context, app: &mut App, runtime: &Runtime) -> Vec<Effect> {
        let mut effects = Vec::new();
        while let Ok(ask) = self.asks.try_recv() {
            self.answer(ask, ctx, app, runtime, &mut effects);
        }
        if app.phase == Phase::Ready {
            let account = app.store.account.view(&()).ready().is_some();
            if let Some(action) = self.pending.as_ref().map(|uri| opens(uri, account)) {
                if !matches!(action, Action::Want(_)) {
                    self.pending = None;
                }
                effects.extend(app.act(action, ctx.time));
            }
        }
        self.publish(ctx.time, app, runtime, &mut effects);
        if !std::mem::replace(&mut self.has_drawn, true) && (self.start_maximized || self.start_minimized) {
            // Comes back after the first frame.
            self.ask.ask(Ask::Begin);
        }
        effects
    }

    fn answer(&mut self, ask: Ask, ctx: &mut Context, app: &mut App, runtime: &Runtime, effects: &mut Vec<Effect>) {
        let time = ctx.time;
        match ask {
            Ask::Press(press, way) => {
                if !self.keys.accept(press, way, self.controls.load(Ordering::Relaxed), Instant::now()) {
                    return;
                }
                if press == Press::Show {
                    self.show(ctx);
                }
                if let Some(action) = press.action(app) {
                    effects.extend(app.act(action, time));
                }
            }
            Ask::Seek(ms) => effects.extend(app.act(Action::Seek(ms), time)),
            Ask::Shuffle(on) => {
                let to = if on { Shuffle::On } else { Shuffle::Off };
                effects.extend(app.act(Action::SetShuffle(to), time));
            }
            Ask::Repeat(to) => effects.extend(app.act(Action::SetRepeat(to), time)),
            Ask::Open(uri) => {
                self.pending = uri.or(self.pending.take());
                self.show(ctx);
            }
            Ask::Show => self.show(ctx),
            Ask::Begin if self.start_minimized => {
                if let Some(window) = self.window.as_ref().and_then(|w| handle_of(w)) {
                    let _ = unsafe { ShowWindowAsync(window, SW_SHOWMINNOACTIVE) };
                }
            }
            // In the lab this would take the focus.
            Ask::Begin if self.quiet => {}
            Ask::Begin => ctx.window_command(HostCommand::Maximize),
            Ask::Hide => ctx.hide_window(),
            Ask::Miniplayer => self.miniplayer = true,
            // The window will probably be asked for next, so the graphics card gets ready.
            Ask::Hover => ctx.prepare_window(),
            Ask::Menu(open) => ctx.set_tray_menu_open(open),
            Ask::Reload => effects.extend(app.act(Action::Reload, time)),
            Ask::ToggleHardware => {
                let to = !self.hardware;
                runtime.update_settings(|s| s.hardware_acceleration = to);
                self.quit(ctx, After::Restart);
            }
            Ask::Restart => self.quit(ctx, After::Restart),
            Ask::Reset => self.quit(ctx, After::Reset),
            Ask::Quit => self.quit(ctx, After::Nothing),
            Ask::Suspending => effects.extend(app.handle(Event::Suspending, time)),
            Ask::Resumed => effects.extend(app.handle(Event::Resumed, time)),
            Ask::Forget(uris) => {
                self.recents.retain(|r| !uris.contains(&r.uri));
                self.save_recents(runtime);
            }
            Ask::Set(setting) => effects.extend(app.act(Action::Set(setting), time)),
            Ask::IconPreview(picture) => app.settings_info.custom_icon = picture,
            Ask::NotificationsBlocked(on) => app.settings_info.notification_permission_needed = on,
        }
    }

    fn publish(&mut self, time: f64, app: &mut App, runtime: &Runtime, effects: &mut Vec<Effect>) {
        let now = Now::of(app, time);
        if let (None, Some(uri), Phase::Ready, false) = (now.liked, now.uri(), app.phase, now.is_ad()) {
            effects.extend(app.act(Action::Want(Query::Saved([uri.clone()].into())), time));
        }
        let face = Face::of(now.is_playing, app.online);
        if std::mem::replace(&mut self.face, face) != face {
            self.tell(Tell::Face(face));
        }
        if !now.follows(&self.now) {
            let cover = now.cover(COVER).map(|url| PictureRequest { url: url.into(), px: (COVER, COVER), high: false });
            let other = !now.same_item(&self.now);
            self.now = now.clone();
            self.tell(Tell::Now(Box::new(now)));
            let title = self.now.window_title();
            if title != self.title {
                if let Some(window) = &self.window {
                    window.set_title(&title);
                }
                self.title = title;
            }
            if other || cover != self.cover {
                self.cover = cover;
                if let Some(request) = self.cover.clone() {
                    runtime.request_picture(request);
                }
            }
        }
        self.keep_recents(app, runtime);
    }

    fn keep_recents(&mut self, app: &App, runtime: &Runtime) {
        if app.phase == Phase::SignedOut && !self.recents.is_empty() {
            // They belong to whoever was signed in.
            self.recents.clear();
            self.save_recents(runtime);
            return self.tell(Tell::Recents(Vec::new()));
        }
        let Some(context) = app.player.context.as_ref().filter(|_| self.now.is_playing) else { return };
        if self.recents.first().is_some_and(|r| r.uri == context.uri) || runtime.settings().private_session {
            return;
        }
        if taskbar::remember(
            &mut self.recents,
            Recent { uri: context.uri.clone(), name: called(&context.uri, &context.name).into() },
        ) {
            self.save_recents(runtime);
            self.tell(Tell::Recents(self.recents.clone()));
        }
    }

    fn save_recents(&self, runtime: &Runtime) {
        let list = taskbar::save(&self.recents);
        runtime.update_settings(|s| drop(s.extra.insert(RECENTS.into(), list)));
    }

    /// Says once that the miniplayer was chosen in the tray.
    pub fn wants_miniplayer(&mut self) -> bool {
        std::mem::take(&mut self.miniplayer)
    }

    /// Pictures come to everybody who may want them.
    pub fn picture(&self, answer: &PictureAnswer) {
        if self.cover.as_ref() == Some(&answer.request) {
            self.tell(Tell::Cover(answer.request.url.clone()));
        }
    }

    /// The cover currently needed for Windows media controls, if any.
    pub fn cover(&self) -> Option<&PictureRequest> {
        self.cover.as_ref()
    }

    fn show(&mut self, ctx: &mut Context) {
        if self.quiet {
            ctx.show_window_no_activate();
        } else {
            ctx.show_window();
        }
    }

    /// Everything is fetched again.
    pub fn reload(&self) {
        self.ask.ask(Ask::Reload);
    }

    /// Asks the user, then restarts with the graphics card used or not.
    pub fn toggle_hardware(&self) {
        confirm(Question::hardware(self.hardware), self.quiet, &self.ask);
    }

    /// Asks the user, then restarts without the login, the settings and the caches.
    pub fn reset(&self) {
        confirm(Question::Reset, self.quiet, &self.ask);
    }

    /// Ends the program, also when closing the window would only send it to the tray.
    pub fn exit(&self) {
        self.ask.ask(Ask::Quit);
    }

    fn quit(&mut self, ctx: &mut Context, after: After) {
        // Without this line the end of the log cannot tell a wish from a crash.
        gravify_log::note!("app", "asked to end, and then: {after:?}");
        self.quitting = true;
        *self.after.lock().unwrap_or_else(|e| e.into_inner()) = after;
        ctx.window_command(HostCommand::Close);
    }

    /// The window is asked to close, and only goes to the tray.
    pub fn goes_to_tray(&mut self, ctx: &mut Context, runtime: &Runtime) -> bool {
        let goes = hides(self.quitting, self.thread.is_some(), &runtime.settings());
        if goes {
            gravify_log::note!("app", "the window goes to the tray");
            ctx.hide_window();
        }
        goes
    }

    /// The window is gone. Everything else of the program should go at once too, before the slow goodbyes.
    pub fn leave(&self) {
        self.tell(Tell::Leave);
    }

    /// Everything is saved.
    pub fn finish(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

/// Whether the close button only hides the window. Without the tray there would be no way back.
fn hides(quitting: bool, tray: bool, settings: &Settings) -> bool {
    settings.close_to_tray && tray && !quitting
}

/// What an address from outside leads to. An invitation to a Jam has to wait until the account is known.
fn opens(uri: &Uri, account: bool) -> Action {
    match Invite::parse(uri.as_str()) {
        Some(_) if !account => Action::Want(Query::Account),
        Some(invite) => Action::Jam(Intent::Open(invite)),
        None => Action::Open(uri.clone()),
    }
}

/// Available area of the monitor showing `window`, in logical pixels (`screen.availWidth` / `availHeight`).
pub fn screen_size(window: &Window) -> Option<(i32, i32)> {
    use ::windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let hwnd = handle_of(window)?;
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { !GetMonitorInfoW(monitor, &mut info).as_bool() } {
        return None;
    }
    let scale = window.scale_factor().max(0.5);
    let width = ((info.rcWork.right - info.rcWork.left) as f64 / scale).round() as i32;
    let height = ((info.rcWork.bottom - info.rcWork.top) as f64 / scale).round() as i32;
    Some((width.max(0), height.max(0)))
}

fn handle_of(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as _)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_runs_keep_to_themselves() {
        let plain = Start::default();
        let mu = Start { apart: Some("two".into()), ..Start::default() };
        assert_eq!(apart(&plain, None), None);
        assert_eq!(apart(&mu, None).as_deref(), Some("two"));
        let lab = apart(&plain, Some(Path::new(r"C:\Lab\a"))).unwrap();
        assert_eq!(Some(&lab), apart(&plain, Some(Path::new(r"c:\lab\A"))).as_ref());
        assert_ne!(Some(&lab), apart(&plain, Some(Path::new(r"C:\Lab\b"))).as_ref());
        assert_eq!(apart(&mu, Some(Path::new(r"C:\Lab\a"))), Some(format!("{lab}_two")));
    }

    #[test]
    fn an_invitation_to_a_jam_is_a_link_too() {
        let start = Start::parse(["--protocol-uri=spotify:socialsession:abc".into()]);
        let uri = start.uri.unwrap();
        assert_eq!(opens(&uri, false), Action::Want(Query::Account));
        let invite = Invite::parse("spotify:socialsession:abc").unwrap();
        assert_eq!(opens(&uri, true), Action::Jam(Intent::Open(invite)));
        assert_eq!(opens(&Uri::album("a"), false), Action::Open(Uri::album("a")));
    }

    #[test]
    fn the_close_button_hides_the_window_only_when_that_is_wanted_and_there_is_a_way_back() {
        let wanted = |close_to_tray| Settings { close_to_tray, ..Settings::default() };
        assert!(hides(false, true, &wanted(true)));
        assert!(!hides(false, true, &wanted(false)));
        assert!(!hides(false, false, &wanted(true)), "no icon to come back with");
        assert!(!hides(true, true, &wanted(true)), "Quit and Restart end it");
    }

    #[test]
    fn a_question_says_what_yes_does() {
        assert_eq!(Question::hardware(true), Question::HardwareOff);
        assert!(Question::hardware(true).text().contains("disable"));
        assert!(Question::hardware(false).text().contains("enable"));
        assert_eq!((Question::HardwareOn.yes(), Question::Reset.yes()), (Ask::ToggleHardware, Ask::Reset));
    }
}
