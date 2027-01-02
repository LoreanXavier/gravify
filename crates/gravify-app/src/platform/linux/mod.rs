//! Linux native integration: MPRIS2, StatusNotifierItem tray, Freedesktop notifications,
//! single-instance Unix socket handover, `.desktop` autostart and `spotify:` handler, XDG Portal file dialogs.

mod artwork;
mod desktop;
mod dialog;
mod instance;
mod mpris;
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
use instance::{Instance, Paths};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::mpsc as async_mpsc;

const AN_ENDING: Duration = Duration::from_secs(15);

pub fn release_pages() {
    #[cfg(target_env = "gnu")]
    unsafe {
        // SAFETY: `malloc_trim(0)` is safe to call from any thread on glibc to release free heap pages.
        libc::malloc_trim(0);
    }
}

pub fn unregister(_exe: &Path) {
    desktop::unregister();
}

#[derive(Clone, Debug)]
pub enum Ask {
    Press(Press),
    Seek(u64),
    Shuffle(bool),
    Repeat(Repeat),
    Volume(f32),
    Open(Option<Uri>),
    Show,
    Hide,
    Reload,
    Restart,
    ConfirmReset,
    Reset,
    Quit,
    Set(Setting),
    IconPreview(ImageSet),
    TrayAvailable(bool),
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

enum Tell {
    Now(Box<Now>, bool),
    Cover(Arc<str>, Option<gravify_state::Picture>),
    ToastTimeout,
    Wishes(Wishes),
    Visible(bool),
    Focused(bool),
    Leave,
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
    tell: Option<async_mpsc::UnboundedSender<Tell>>,
    /// Wayland hides a window by destroying it, and one that somebody else still holds stays open.
    window: Weak<Window>,
    title: String,
    quiet: bool,
    quitting: bool,
    tray_available: Arc<AtomicBool>,
    after: Arc<Mutex<After>>,
    pending: Option<Uri>,
    now: Now,
    cover: Option<PictureRequest>,
    wishes: Option<Wishes>,
    last_focused: Option<bool>,
}

impl Native {
    pub fn new(program: &Program, runtime: &Runtime, dir: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let settings = runtime.settings();
        let quiet = program.lab.is_some();
        let (to, asks) = mpsc::channel();
        let ask = Asker { to, wake: Arc::new(wake) };
        let tray_available = Arc::new(AtomicBool::new(false));

        if let Some(inst) = program.instance.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let ipc_ask = ask.clone();
            inst.listen(move |uri| ipc_ask.ask(Ask::Open(uri)));
        }

        let tell = if crate::places::aside(0, 0).is_some() {
            None
        } else {
            let (tx, rx) = async_mpsc::unbounded_channel();
            // An AppImage runs from a folder that is gone when it ends.
            let image = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file());
            let exe = image.unwrap_or_else(|| std::env::current_exe().unwrap_or_default());
            let covers = runtime.picture_service().clone();
            let registers = !quiet && program.start.apart.is_none();
            let init_icon = Icon::from(settings.app_icon.as_str());
            let worker_ask = ask.clone();
            let tray_flag = tray_available.clone();
            runtime.handle().spawn(async move {
                run_dbus_worker(rx, worker_ask, tray_flag, exe, dir, registers, init_icon, covers).await;
            });
            Some(tx)
        };

        let mut native = Self {
            ask,
            asks,
            tell,
            window: Weak::new(),
            title: PRODUCT.into(),
            quiet,
            quitting: false,
            tray_available,
            after: program.after.clone(),
            pending: program.start.uri.clone(),
            now: Now::nothing(),
            cover: None,
            wishes: None,
            last_focused: None,
        };
        native.follow(&settings);
        if let icon @ Icon::File(_) = Icon::from(settings.app_icon.as_str()) {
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
                self.apply_window_icon(&icon);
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
            _ => return false,
        }
        true
    }

    fn send(&self, msg: Tell) {
        if let Some(tx) = &self.tell {
            let _ = tx.send(msg);
        }
    }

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
            self.apply_window_icon(&wishes.icon);
            self.wishes = Some(wishes.clone());
            self.send(Tell::Wishes(wishes));
        }
    }

    fn apply_window_icon(&self, icon: &Icon) {
        let Some(window) = self.window.upgrade() else { return };
        if let Ok(rgba) = icon.load_rgba() {
            let (w, h) = rgba.dimensions();
            if let Ok(win_icon) = gravify_ui::rust_glass::winit::window::Icon::from_rgba(rgba.into_raw(), w, h) {
                window.set_window_icon(Some(win_icon));
            }
        }
    }

    pub fn host_window(&mut self, window: &Arc<Window>) {
        window.set_title(&self.title);
        self.window = Arc::downgrade(window);
        if let Some(w) = &self.wishes {
            self.apply_window_icon(&w.icon);
        }
        self.send(Tell::Visible(true));
    }

    pub fn run(&mut self, ctx: &mut Context, app: &mut App, runtime: &Runtime) -> Vec<Effect> {
        let mut effects = Vec::new();
        while let Ok(ask) = self.asks.try_recv() {
            self.answer(ask, ctx, app, &mut effects);
        }
        let focused = self.window.upgrade().is_some_and(|window| window.has_focus());
        if self.last_focused != Some(focused) {
            self.last_focused = Some(focused);
            self.send(Tell::Focused(focused));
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
            Ask::Volume(v) => effects.extend(app.act(Action::SetVolume(v), time)),
            Ask::Open(uri) => {
                self.pending = uri.or(self.pending.take());
                self.show(ctx);
            }
            Ask::Show => self.show(ctx),
            Ask::Hide => {
                self.send(Tell::Visible(false));
                ctx.hide_window();
            }
            Ask::Reload => effects.extend(app.act(Action::Reload, time)),
            Ask::Restart => self.quit(ctx, After::Restart),
            Ask::ConfirmReset => self.reset(),
            Ask::Reset => self.quit(ctx, After::Reset),
            Ask::Quit => self.quit(ctx, After::Nothing),
            Ask::Set(setting) => effects.extend(app.act(Action::Set(setting), time)),
            Ask::IconPreview(picture) => app.settings_info.custom_icon = picture,
            Ask::TrayAvailable(available) => app.settings_info.capabilities.close_to_tray = available,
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
            let seeked = !other && now.is_playing == self.now.is_playing;
            self.now = now.clone();
            self.send(Tell::Now(Box::new(now), seeked));
            let title = self.now.window_title();
            if title != self.title {
                if let Some(window) = self.window.upgrade() {
                    window.set_title(&title);
                }
                self.title = title;
            }
            if other || cover != self.cover {
                self.cover = cover;
                if let Some(request) = self.cover.clone() {
                    runtime.request_picture_with_priority(request, gravify_runtime::PicturePriority::High);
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
            self.send(Tell::Cover(answer.request.url.clone(), answer.picture.clone()));
        }
    }

    fn show(&mut self, ctx: &mut Context) {
        self.send(Tell::Visible(true));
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
        self.quitting = true;
        *self.after.lock().unwrap_or_else(|e| e.into_inner()) = after;
        ctx.window_command(HostCommand::Close);
    }

    pub fn goes_to_tray(&mut self, ctx: &mut Context, runtime: &Runtime) -> bool {
        let goes = !self.quitting && self.tray_available.load(Ordering::Relaxed) && runtime.settings().close_to_tray;
        if goes {
            self.send(Tell::Visible(false));
            ctx.hide_window();
        }
        goes
    }

    pub fn leave(&self) {
        self.send(Tell::Leave);
    }

    pub fn finish(&mut self) {
        self.tell = None;
    }
}

// Materialise the original cached bytes, or use the decoded image if disk caching is off.
fn local_art(
    dir: &Path,
    covers: &gravify_runtime::PictureService,
    url: &str,
    decoded: Option<gravify_state::Picture>,
) -> Option<PathBuf> {
    let key = DiskCache::key_for_url(url);
    let bytes = covers.cache().get(&key);
    std::fs::create_dir_all(dir).ok()?;
    let (ext, data) = match bytes {
        Some(b) if b.starts_with(b"\x89PNG") => ("png", b),
        Some(b) if b.starts_with(&[0xff, 0xd8]) => ("jpg", b),
        _ => {
            use image::ImageEncoder;
            let pic = decoded?;
            let mut data = Vec::new();
            image::codecs::png::PngEncoder::new(&mut data)
                .write_image(&pic.rgba, pic.width, pic.height, image::ExtendedColorType::Rgba8)
                .ok()?;
            ("png", data)
        }
    };
    let path = dir.join(format!("cover-{key}.{ext}"));
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, data).and_then(|_| std::fs::rename(&tmp, &path)).is_err() {
        let _ = std::fs::remove_file(tmp);
        return None;
    }
    Some(path)
}

#[allow(clippy::too_many_arguments)]
async fn run_dbus_worker(
    mut rx: async_mpsc::UnboundedReceiver<Tell>,
    ask: Asker,
    tray_flag: Arc<AtomicBool>,
    exe: PathBuf,
    dir: PathBuf,
    registers: bool,
    init_icon: Icon,
    covers: gravify_runtime::PictureService,
) {
    let tray = tray::Tray::start(ask.clone(), &init_icon).await.ok();
    let available = tray.as_ref().is_some_and(tray::Tray::available);
    tray_flag.store(available, Ordering::Relaxed);
    ask.ask(Ask::TrayAvailable(available));

    let mut notifier = notify::Notifier::start(ask.clone()).await.ok();
    let mut mpris: Option<mpris::Mpris> = None;
    let mut wishes: Option<Wishes> = None;
    let mut now = Now::nothing();
    let mut toast = artwork::Toast::default();
    let mut recent = artwork::Recent::default();
    let mut cover_file: Option<PathBuf> = None;
    let mut waiting_for_cover = false;
    let mut icon_file: Option<PathBuf> = None;
    let mut focused = false;

    loop {
        let message = match toast.deadline {
            Some(end) => tokio::time::timeout_at(end.into(), rx.recv()).await.unwrap_or(Some(Tell::ToastTimeout)),
            None => rx.recv().await,
        };
        let Some(msg) = message else { break };
        let mut fresh = false;
        match msg {
            Tell::Wishes(next) => {
                let prev = wishes.replace(next.clone());
                if prev.as_ref().map(|p| p.language) != Some(next.language) {
                    if let Some(t) = &tray {
                        t.say_again().await;
                    }
                }
                if prev.as_ref().map(|p| &p.icon) != Some(&next.icon) {
                    if let Some(t) = &tray {
                        t.set_icon(&next.icon).await;
                    }
                    if let Ok(png) = next.icon.png_bytes(256) {
                        let path = dir.join("icon.png");
                        if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&path, png).is_ok() {
                            if registers {
                                desktop::update_icon(&exe, &path);
                            }
                            icon_file = Some(path);
                        }
                    }
                }
                if registers && prev.as_ref().map(|p| (p.autostart, p.links)) != Some((next.autostart, next.links)) {
                    if let Err(e) = desktop::set_autostart(next.autostart, &exe) {
                        gravify_log::trouble!("app", "Autostart desktop file could not be updated: {e}");
                    }
                    if let Err(e) = desktop::set_spotify_links(next.links, &exe, icon_file.as_deref()) {
                        gravify_log::trouble!("app", "Spotify link handler could not be updated: {e}");
                    }
                }
                if next.controls && mpris.is_none() {
                    mpris = mpris::Mpris::start(ask.clone()).await.ok();
                    if let Some(m) = &mpris {
                        let art = artwork::media_uri(cover_file.as_deref(), now.cover(COVER));
                        m.update(now.clone(), art, false).await;
                    }
                } else if !next.controls {
                    mpris = None;
                }
            }
            Tell::Now(next, seeked) => {
                let changed = next.cover(COVER) != now.cover(COVER);
                // Match the request in Native::publish, including consecutive tracks on the same album.
                let requested = changed || !next.same_item(&now);
                now = *next;
                if changed {
                    cover_file = now
                        .cover(COVER)
                        .and_then(|url| recent.get(url).or_else(|| local_art(&dir, &covers, url, None)));
                    if let (Some(url), Some(path)) = (now.cover(COVER), &cover_file) {
                        recent.remember(url, path);
                    }
                }
                if requested {
                    waiting_for_cover = now.cover(COVER).is_some() && cover_file.is_none();
                }
                if let Some(m) = &mpris {
                    let art = artwork::media_uri(cover_file.as_deref(), now.cover(COVER));
                    m.update(now.clone(), art, seeked).await;
                }
                if let Some(n) = &mut notifier {
                    fresh = n.wants(&now, wishes.as_ref().is_some_and(|w| w.toasts), focused);
                }
            }
            Tell::Cover(url, picture) => {
                if cover_file.is_none() && now.cover(COVER) == Some(url.as_ref()) {
                    // A failed answer also ends the wait. A stale answer must not release the next track.
                    waiting_for_cover = false;
                    cover_file = local_art(&dir, &covers, &url, picture);
                    if let Some(path) = &cover_file {
                        recent.remember(&url, path);
                    }
                    if let (Some(m), Some(path)) = (&mpris, &cover_file) {
                        m.update(now.clone(), Some(artwork::file_uri(path)), false).await;
                    }
                }
            }
            Tell::ToastTimeout => {}
            Tell::Visible(v) => {
                if let Some(t) = &tray {
                    t.set_visible(v).await;
                }
            }
            Tell::Focused(f) => focused = f,
            Tell::Leave => {
                if let Some(n) = &notifier {
                    n.clear().await;
                }
                break;
            }
        }
        let status = if focused || now.is_ad() || now.title().is_empty() || !wishes.as_ref().is_some_and(|w| w.toasts) {
            artwork::Status::Suppressed
        } else if !now.is_playing {
            artwork::Status::Paused
        } else if waiting_for_cover {
            artwork::Status::Waiting
        } else {
            artwork::Status::Ready
        };
        if toast.update(fresh, status, std::time::Instant::now()) {
            if let Some(n) = &notifier {
                n.show(&now, cover_file.as_deref()).await;
            }
        }
    }
}
