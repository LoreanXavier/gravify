//! macOS native integration: Now Playing & media keys (`MediaPlayer`), menu bar item (`NSStatusItem`),
//! notifications (`UNUserNotificationCenter`), single-instance + AppleEvent `spotify:` links,
//! LaunchAgent login item, and `NSOpenPanel` file dialogs.

mod dialog;
mod instance;
mod launch;
mod media;
mod notify;
mod tray;

pub use crate::platform::common::PRODUCT;
pub use dialog::{Pick, Picker};

use crate::platform::common::{self, After, Icon, Now, Press, Question, Start, COVER};
use gravify_model::{ImageSet, Uri};
use gravify_runtime::{Autostart, DiskCache, Runtime, Settings};
use gravify_state::app::Phase;
use gravify_state::settings::Language;
use gravify_state::{
    Action, App, Effect, PictureAnswer, PictureRequest, Query, Repeat, Setting, SettingsTask, Shuffle,
};
use gravify_ui::rust_glass::context::HostCommand;
use gravify_ui::rust_glass::winit::window::Window;
use gravify_ui::rust_glass::Context;
use instance::{Instance, Paths, UrlHandler};
use objc2::MainThreadMarker;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const AN_ENDING: Duration = Duration::from_secs(15);

pub fn release_pages() {}

pub fn unregister(_exe: &Path) {
    launch::unregister();
}

#[derive(Clone, Debug)]
pub enum Ask {
    Press(Press),
    Seek(u64),
    Shuffle(bool),
    Repeat(Repeat),
    Open(Option<Uri>),
    Show,
    Reload,
    Restart,
    ConfirmReset,
    Reset,
    Quit,
    Set(Setting),
    IconPreview(ImageSet),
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct Wishes {
    controls: bool,
    toasts: bool,
    icon: Icon,
    autostart: Autostart,
    links: bool,
    language: Language,
}

pub struct Program {
    start: Start,
    instance: Mutex<Option<Instance>>,
    lab: Option<PathBuf>,
    after: Arc<Mutex<After>>,
}

impl Program {
    pub fn begin() -> Option<Self> {
        let start = Start::parse(std::env::args().skip(1));
        let lab = std::env::var_os("GRAVIFY_LAB").map(PathBuf::from);
        let apart = common::apart(&start, lab.as_deref());
        let paths = Paths::new(apart.as_deref());
        let patience = if start.updated { AN_ENDING } else { Duration::ZERO };
        let Some(instance) = Instance::claim_soon(&paths, patience) else {
            if !instance::hand_over(&paths, start.uri.as_ref()) {
                gravify_log::trouble!("app", "gravify is running, but does not answer.");
            }
            return None;
        };
        Some(Self { start, instance: Mutex::new(Some(instance)), lab, after: Arc::default() })
    }

    pub fn apart(&self) -> Option<&str> {
        self.start.apart.as_deref()
    }

    pub fn shows_window(&self) -> bool {
        !self.start.minimized
    }

    pub fn takes_focus(&self) -> bool {
        self.lab.is_none()
    }

    pub fn end(self, files: &[PathBuf]) {
        let after = *self.after.lock().unwrap_or_else(|e| e.into_inner());
        if after == After::Reset {
            for path in files {
                let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            }
        }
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

pub struct Native {
    ask: Asker,
    asks: mpsc::Receiver<Ask>,
    window: Option<Arc<Window>>,
    title: String,
    exe: PathBuf,
    quiet: bool,
    registers: bool,
    after: Arc<Mutex<After>>,
    pending: Option<Uri>,
    now: Now,
    cover: Option<PictureRequest>,
    covers: gravify_runtime::PictureService,
    wishes: Option<Wishes>,
    controls: Option<media::Controls>,
    status_item: Option<tray::StatusBarItem>,
    _url_handler: Option<UrlHandler>,
    notifier: notify::Notifier,
}

impl Native {
    pub fn new(program: &Program, runtime: &Runtime, _dir: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let settings = runtime.settings();
        let quiet = program.lab.is_some();
        let registers = !quiet && program.start.apart.is_none();
        let (to, asks) = mpsc::channel();
        let ask = Asker { to, wake: Arc::new(wake) };

        if let Some(inst) = program.instance.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let ipc_ask = ask.clone();
            inst.listen(move |uri| ipc_ask.ask(Ask::Open(uri)));
        }

        let init_icon = Icon::from(settings.app_icon.as_str());
        let (status_item, url_handler) = if crate::places::aside(0, 0).is_some() {
            (None, None)
        } else if let Some(mtm) = MainThreadMarker::new() {
            // The connection to the window server comes with it. Without one, an Intel Mac ends the program at the
            // first thing in the menu bar.
            objc2_app_kit::NSApplication::sharedApplication(mtm);
            let item = tray::StatusBarItem::new(mtm, ask.clone(), &init_icon);
            let handler = UrlHandler::register(ask.clone());
            launch::apply_dock_icon(mtm, &init_icon);
            (Some(item), Some(handler))
        } else {
            (None, None)
        };

        let mut native = Self {
            ask,
            asks,
            window: None,
            title: PRODUCT.into(),
            exe: std::env::current_exe().unwrap_or_default(),
            quiet,
            registers,
            after: program.after.clone(),
            pending: program.start.uri.clone(),
            now: Now::nothing(),
            cover: None,
            covers: runtime.picture_service().clone(),
            wishes: None,
            controls: None,
            status_item,
            _url_handler: url_handler,
            notifier: notify::Notifier::new(),
        };
        native.follow(&settings);
        if let icon @ Icon::File(_) = init_icon {
            let ask = native.ask.clone();
            std::thread::spawn(move || {
                if let Ok(preview) = icon.preview() {
                    ask.ask(Ask::IconPreview(preview));
                }
            });
        }
        native
    }

    pub fn picker(&self) -> Picker {
        Picker { quiet: self.quiet }
    }

    pub fn task(&mut self, task: &SettingsTask, runtime: &Runtime) -> bool {
        let (picker, ask) = (self.picker(), self.ask.clone());
        let folder = move |set: fn(String) -> Setting| {
            let path = picker.open(Pick::Folder).and_then(|p| p.into_os_string().into_string().ok());
            if let Some(p) = path {
                ask.ask(Ask::Set(set(p)));
            }
        };
        match task {
            SettingsTask::Restart => self.ask.ask(Ask::Restart),
            SettingsTask::UseIcon(name) => {
                let icon = Icon::from(name.as_str());
                let text = icon.to_string();
                runtime.update_settings(|s| s.app_icon = text.clone());
                self.follow(&runtime.settings());
            }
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
            SettingsTask::NotificationPermissions if !self.quiet => notify::Notifier::open_settings(),
            SettingsTask::NotificationPermissions => {}
            _ => return false,
        }
        true
    }

    pub fn follow(&mut self, settings: &Settings) {
        let next = Wishes {
            controls: settings.media_keys_overlay,
            toasts: settings.track_notifications,
            icon: Icon::from(settings.app_icon.as_str()),
            autostart: settings.autostart,
            links: settings.open_spotify_links,
            language: settings.language(),
        };
        if self.wishes.as_ref() == Some(&next) {
            return;
        }
        let prev = self.wishes.replace(next.clone());

        if prev.as_ref().map(|p| &p.icon) != Some(&next.icon) {
            if let Some(mtm) = MainThreadMarker::new() {
                launch::apply_dock_icon(mtm, &next.icon);
                if let Some(item) = &self.status_item {
                    item.set_icon(mtm, &next.icon);
                }
            }
        }
        if prev.as_ref().is_some_and(|p| p.language != next.language) {
            if let (Some(mtm), Some(item)) = (MainThreadMarker::new(), &self.status_item) {
                item.say_again(mtm);
            }
        }
        if self.registers && prev.as_ref().map(|p| (p.autostart, p.links)) != Some((next.autostart, next.links)) {
            if let Err(e) = launch::set_autostart(next.autostart, &self.exe) {
                gravify_log::trouble!("app", "Login item could not be updated: {e}");
            }
            launch::set_spotify_links(next.links);
        }
        if next.toasts && !self.quiet {
            self.notifier.request_permission(self.ask.clone());
        }
        if next.controls && !self.quiet && self.controls.is_none() {
            self.controls = media::Controls::start(self.ask.clone());
            if let Some(c) = &self.controls {
                c.update(&self.now);
            }
        } else if !next.controls {
            self.controls = None;
        }
    }

    pub fn host_window(&mut self, window: &Arc<Window>) {
        window.set_title(&self.title);
        self.window = Some(window.clone());
    }

    pub fn run(&mut self, ctx: &mut Context, app: &mut App, runtime: &Runtime) -> Vec<Effect> {
        let mut effects = Vec::new();
        while let Ok(ask) = self.asks.try_recv() {
            self.answer(ask, ctx, app, &mut effects);
        }
        if app.phase == Phase::Ready {
            let account = app.store.account.view(&()).ready().is_some();
            if let Some(action) = self.pending.as_ref().map(|uri| common::opens(uri, account)) {
                if !matches!(action, Action::Want(_)) {
                    self.pending = None;
                }
                effects.extend(app.act(action, ctx.time));
            }
        }
        self.publish(ctx.time, app, runtime, &mut effects);
        effects
    }

    fn answer(&mut self, ask: Ask, ctx: &mut Context, app: &mut App, effects: &mut Vec<Effect>) {
        let time = ctx.time;
        match ask {
            Ask::Press(press) => {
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
            Ask::Reload => effects.extend(app.act(Action::Reload, time)),
            Ask::Restart => self.quit(ctx, After::Restart),
            Ask::ConfirmReset => self.reset(),
            Ask::Reset => self.quit(ctx, After::Reset),
            Ask::Quit => self.quit(ctx, After::Nothing),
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
        if !now.follows(&self.now) {
            let cover = now.cover(COVER).map(|url| PictureRequest { url: url.into(), px: (COVER, COVER), high: false });
            let other = !now.same_item(&self.now);
            self.now = now.clone();
            if other {
                if let Some(c) = &mut self.controls {
                    c.clear_cover();
                }
            }
            if let Some(c) = &self.controls {
                c.update(&self.now);
            }
            let title = self.now.window_title();
            if title != self.title {
                if let Some(window) = &self.window {
                    window.set_title(&title);
                }
                self.title = title;
            }
            let toasts_on = self.wishes.as_ref().is_some_and(|w| w.toasts);
            let focused = self.window.as_ref().is_some_and(|w| w.has_focus());
            if !self.quiet && self.notifier.wants(&self.now, toasts_on, focused) {
                self.notifier.show(&self.now);
            }
            if other || cover != self.cover {
                self.cover = cover;
                if let Some(request) = self.cover.clone() {
                    runtime.request_picture(request);
                }
            }
        }
    }

    pub fn wants_miniplayer(&mut self) -> bool {
        false
    }

    /// The cover that the media controls show, if any.
    pub fn cover(&self) -> Option<&PictureRequest> {
        self.cover.as_ref()
    }

    pub fn picture(&self, answer: &PictureAnswer) {
        if self.cover.as_ref() == Some(&answer.request) {
            let key = DiskCache::key_for_url(&answer.request.url);
            if let Some(bytes) = self.covers.cache().get(&key) {
                if let Some(c) = &self.controls {
                    c.set_cover(&bytes);
                    c.update(&self.now);
                }
            }
        }
    }

    fn show(&mut self, ctx: &mut Context) {
        if self.quiet {
            ctx.show_window_no_activate();
        } else {
            ctx.show_window();
        }
    }

    pub fn reload(&self) {
        self.ask.ask(Ask::Reload);
    }

    pub fn toggle_hardware(&self) {}

    pub fn reset(&self) {
        let (ask, quiet) = (self.ask.clone(), self.quiet);
        std::thread::spawn(move || {
            if dialog::confirm(Question::Reset, quiet) {
                ask.ask(Ask::Reset);
            }
        });
    }

    pub fn exit(&self) {
        self.ask.ask(Ask::Quit);
    }

    fn quit(&mut self, ctx: &mut Context, after: After) {
        *self.after.lock().unwrap_or_else(|e| e.into_inner()) = after;
        ctx.window_command(HostCommand::Close);
    }

    pub fn goes_to_tray(&mut self, _ctx: &mut Context, _runtime: &Runtime) -> bool {
        false
    }

    pub fn leave(&mut self) {
        self.controls = None;
        self.status_item = None;
    }

    pub fn finish(&mut self) {}
}
