//! Carries what happened to the interface and what the interface wants to the runtime and the player.

use crate::places::{aside, Places};
use crate::platform::{self, Native, Pick, Program};
use crate::{cover, fonts, updates::Updates};
use gravify_engine::{Engine, Saved, Session, Setup};
#[cfg(windows)]
use gravify_model::PlaylistItemContent;
use gravify_runtime::{Beginning, Runtime, RuntimeConfig, Settings, SignInUpdate};
use gravify_setup::{updater::Phase, Updater};
#[cfg(windows)]
use gravify_state::PlayingKind;
use gravify_state::{Action, App, Change, Device, Effect, Event, SignIn};
#[cfg(windows)]
use gravify_ui::miniplayer::initial_size;
#[cfg(windows)]
use gravify_ui::rust_glass::app::MiniWindow;
use gravify_ui::rust_glass::app::{App as Window, FrameInfo};
use gravify_ui::rust_glass::context::HostCommand;
#[cfg(windows)]
use gravify_ui::rust_glass::WindowsFrame;
use gravify_ui::rust_glass::{winit, Context, Waker, WindowPlacement};
use gravify_ui::{Interface, Todo};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Duration;

/// The key in the settings under which the last song is kept.
const LAST: &str = "last_played";
/// The key for what a restart for an update goes on with, and the seconds it is worth anything.
const GOING_ON: &str = "after_update";
const STILL_FRESH: u64 = 120;

type Wake = Arc<OnceLock<Waker>>;

/// The songs on this PC. The runtime knows them and the player wants them.
struct Here(gravify_runtime::LocalSongs);

impl gravify_engine::LocalFiles for Here {
    fn all(&self) -> Vec<gravify_model::PlaylistItem> {
        self.0.all()
    }
    fn find(&self, uri: &gravify_model::Uri) -> Option<PathBuf> {
        self.0.find(uri)
    }
    fn about(&self, uris: &[gravify_model::Uri]) -> Vec<(gravify_model::Uri, gravify_model::Track)> {
        self.0.about(uris)
    }
    fn saved(&self) -> gravify_engine::engine::Answer<Vec<(gravify_model::Uri, usize)>> {
        let songs = self.0.clone();
        Box::pin(async move { songs.saved().await })
    }
    fn lend(&self, song: &gravify_model::Uri, file: Option<&std::path::Path>) -> Option<gravify_model::Track> {
        self.0.lend(song, file)
    }
}

pub struct Host {
    pub(crate) ui: Interface,
    canvas: gravify_video::Canvas,
    runtime: Option<Runtime>,
    #[cfg(feature = "memory")]
    sample_graphics: bool,
    engine: Option<Engine>,
    /// Why it is missing, if it is.
    no_output: bool,
    from_engine: mpsc::Receiver<Event>,
    to_us: mpsc::Sender<Event>,
    clipboard: Option<String>,
    /// The log on its way from the disk to the clipboard.
    log_read: (mpsc::Sender<String>, mpsc::Receiver<String>),
    /// The notes about crashes go with it.
    crash: PathBuf,
    invite: Option<gravify_model::jam::Invite>,
    wake: Wake,
    songs: PathBuf,
    /// Where the songs of the cache are. The owner can move it, `songs` stays.
    cached: PathBuf,
    /// Which state of `App::hidden_changes` the player knows.
    told_hidden: u64,
    /// Which state of `App::mix_changes` and of `App::next_mix_changes` the player knows.
    told_mix: (u64, u64),
    /// The Jam the engine knows of.
    told_jam: Option<Arc<gravify_model::jam::Session>>,
    reading_storage: bool,
    /// Where the id of this device is kept: with the settings, which outlive the cache. `None` keeps away from Connect.
    device: Option<PathBuf>,
    settings: Settings,
    updates: Option<Updates>,
    updater: Option<Updater>,
    has_drawn: bool,
    window: Option<Arc<winit::window::Window>>,
    /// The window has just gone. What it used can leave physical memory.
    trim: bool,
    /// The miniplayer is open.
    pub(crate) mini: bool,
    /// Counts what may have changed the miniplayer.
    mini_revision: u64,
    /// Where the miniplayer was when it was closed.
    #[cfg(windows)]
    mini_place: Option<WindowPlacement>,
    pub(crate) native: Native,
    #[cfg(feature = "silent")]
    script: Option<mpsc::Receiver<crate::script::Step>>,
}

/// With `GRAVIFY_LAB_SERVER` every request goes to made-up names, for a run without Spotify. The settings of that run have
/// to name a proxy that answers for them, and a login that is somebody's is never sent there.
#[cfg(feature = "silent")]
fn made_up_server(config: &mut RuntimeConfig) {
    use gravify_runtime::RuntimeBackend::Live;
    if std::env::var_os("GRAVIFY_LAB_SERVER").is_none() || std::env::var_os("GRAVIFY_LAB_SESSION").is_some() {
        return;
    }
    let Live { session, live } = &mut config.backend else { return };
    session.accounts_base = "http://accounts.test".into();
    live.client_token_url = Some("http://clienttoken.test/v1/clienttoken".into());
    config.endpoints.api_partner_base = "http://partner.test".into();
    config.endpoints.spclient_base = "http://spclient.test".into();
    config.endpoints.image_upload_base = "http://upload.test".into();
}

impl Host {
    pub fn new(places: Places, program: &Program, updates: Option<Updates>) -> Result<Self, String> {
        let (songs, shell, extensions) = (places.songs(), places.shell(), places.extensions());
        let (translation, heard, crash) = (places.translation(), places.heard(), places.crash());
        let device = places.settings.parent().filter(|_| places.connects()).map(PathBuf::from);
        // A portable copy may be gone with its stick tomorrow, and the lab is nobody's installation.
        let links = places.cache.is_none();
        let mut config = RuntimeConfig::live(places.session);
        #[cfg(feature = "silent")]
        made_up_server(&mut config);
        config.settings_path = places.settings;
        config.new = Beginning { language: crate::platform::language(), links };
        config.translation_dir = translation;
        config.heard_dir = Some(heard);
        config.covers = Some(Arc::new(cover::take));
        if let Some(cache) = &places.cache {
            config.pictures.cache_dir = cache.join("pictures");
        }
        let wake: Wake = Arc::default();
        let runtime = Runtime::start(config, waker(&wake)).map_err(|e| e.to_string())?;
        let cached = runtime.cache_dir().map_or_else(|| songs.clone(), |dir| dir.join("songs"));
        let mut settings = runtime.settings();
        if settings.end_old_session() {
            runtime.update_settings(|s| {
                s.end_old_session();
            });
        }
        // The proxy is known now. The answer may come before the window is there.
        let updater = updates.as_ref().and_then(|u| u.start(&settings, waker(&wake)));
        let mut app = App::new(settings.window.width, &settings.panels);
        app.restore_settings(settings.clone());
        app.settings_info.capabilities.renewal = Updates::renewal(updates.as_ref());
        gravify_ui::words::speak_elsewhere(settings.language());
        app.restore_key_tempo(runtime.key_tempo());
        app.listening.all = Arc::new(runtime.numbers());
        app.listening.utc_offset = crate::platform::utc_offset();
        let (to_us, from_engine) = mpsc::channel();
        let mut ui = Interface::new(app);
        ui.local.utc_offset = crate::platform::utc_offset();
        ui.read_own_pictures(gravify_runtime::own_picture::open);
        ui.local.extensions.root = Some(extensions);
        if !program.shows_window() {
            ui.local.cinema.starts_hidden();
        }
        let native = Native::new(program, &runtime, shell, waker(&wake));
        Ok(Self {
            ui,
            canvas: gravify_video::Canvas::new(waker(&wake)),
            runtime: Some(runtime),
            #[cfg(feature = "memory")]
            sample_graphics: false,
            engine: None,
            no_output: false,
            from_engine,
            to_us,
            clipboard: None,
            log_read: mpsc::channel(),
            crash,
            invite: std::env::args_os().skip(1).find_map(|arg| gravify_model::jam::Invite::parse(arg.to_str()?)),
            wake,
            songs,
            cached,
            told_hidden: 0,
            told_mix: (0, 0),
            told_jam: None,
            reading_storage: false,
            device,
            settings,
            updates,
            updater,
            has_drawn: false,
            window: None,
            trim: false,
            mini: false,
            mini_revision: 0,
            #[cfg(windows)]
            mini_place: None,
            native,
            #[cfg(feature = "silent")]
            script: None,
        })
    }

    /// Where the window was. `None` at the first start.
    pub fn placement(&self) -> Option<WindowPlacement> {
        let w = &self.settings.window;
        Some(WindowPlacement {
            left: w.x?,
            top: w.y?,
            width: w.width.max(0) as u32,
            height: w.height.max(0) as u32,
            maximized: w.maximized,
        })
    }

    pub(crate) fn settings(&self) -> &Settings {
        &self.settings
    }

    pub(crate) fn screen_size(&self) -> Option<(i32, i32)> {
        self.window.as_deref().and_then(platform::screen_size)
    }

    pub(crate) fn change_settings(&mut self, change: impl Fn(&mut Settings)) {
        change(&mut self.settings);
        change(&mut self.ui.app.settings);
        if let Some(runtime) = &self.runtime {
            runtime.update_settings(change);
            self.native.follow(&runtime.settings());
        }
        self.follow_updates();
    }

    fn follow_updates(&self) {
        if let (Some(updates), Some(updater)) = (&self.updates, &self.updater) {
            updater.follow(updates.channel(&self.settings), self.settings.automatic_updates);
        }
    }

    pub(crate) fn act(&mut self, action: Action, ctx: &mut Context) {
        let effects = self.ui.app.act(action, ctx.time);
        self.carry_out(effects);
        ctx.request_repaint();
    }

    /// What there is to say about newer versions.
    pub(crate) fn release(&self) -> gravify_ui::shell::Release {
        let running = || gravify_ui::shell::Release { running: gravify_setup::BUILD.into(), ..Default::default() };
        let both = self.updates.as_ref().zip(self.updater.as_ref());
        both.map_or_else(running, |(updates, updater)| updates.describe(&updater.status()))
    }

    /// Ends this program for the newer one, or shows where it can be found.
    pub(crate) fn update(&mut self) {
        let (Some(updates), Some(updater)) = (&self.updates, &self.updater) else { return };
        match updater.status().phase {
            Phase::Ready(version) => {
                updates.want(version);
                self.keep_session();
                // Its files are taken over by the next one.
                self.updater = None;
                self.native.exit();
            }
            Phase::Page { url, .. } => open(&url),
            _ => {}
        }
    }

    /// What the listener would miss after a restart. The song, the window and the volume are kept at every end.
    fn keep_session(&self) {
        let Some(runtime) = &self.runtime else { return };
        let session = self.engine.as_ref().and_then(Engine::session).map(|s| s.to_json());
        let going_on = serde_json::json!({
            "at": now_seconds(),
            "page": self.ui.app.page().route.path(),
            "private": self.settings.private_session,
            "session": session,
        });
        runtime.update_settings(|s| drop(s.extra.insert(GOING_ON.into(), going_on.clone())));
    }

    /// Once. Later it would only be a surprise.
    fn take_session(&mut self) -> Option<serde_json::Value> {
        let kept = self.settings.extra.remove(GOING_ON)?;
        if let Some(runtime) = &self.runtime {
            runtime.update_settings(|s| drop(s.extra.remove(GOING_ON)));
        }
        let age = now_seconds().checked_sub(kept["at"].as_u64()?)?;
        (age < STILL_FRESH).then_some(kept)
    }

    pub fn hardware_acceleration(&self) -> bool {
        self.settings.hardware_acceleration
    }

    /// What the tray, the taskbar and the media keys want, and what they show.
    fn native(&mut self, ctx: &mut Context) {
        let Some(runtime) = &self.runtime else { return };
        let effects = self.native.run(ctx, &mut self.ui.app, runtime);
        if self.native.wants_miniplayer() {
            self.mini = true;
            ctx.request_repaint();
        }
        self.carry_out(effects);
    }

    /// Asks our own player for the beat, or tells it that nobody would nod to it.
    fn hear_the_beat(&mut self) {
        self.ui.local.beat = self.engine.as_ref().and_then(|e| e.beat(self.ui.nods_to()));
    }

    /// Everything that arrived since the last look. Says whether there was anything.
    fn take_news(&mut self, now: f64) -> bool {
        let Some(runtime) = &self.runtime else { return false };
        let events: Vec<Event> = runtime.drain_events();
        let mut any = !events.is_empty();
        for picture in runtime.drain_pictures() {
            self.native.picture(&picture);
            self.ui.picture(picture);
            any = true;
        }
        for event in events {
            let mut page = None;
            match event {
                Event::SignedIn => {
                    let kept = self.take_session();
                    if kept.as_ref().is_some_and(|k| k["private"] == true) {
                        self.change_settings(|s| s.private_session = true);
                    }
                    page = kept.as_ref().and_then(|k| gravify_state::Location::parse(k["page"].as_str()?));
                    self.start_player(kept.as_ref().and_then(|k| Session::from_json(&k["session"])));
                }
                Event::Answer(
                    gravify_state::Query::Account,
                    Ok(gravify_state::store::Answer::Account(ref account)),
                ) => {
                    gravify_log::note!("app", "the account is {:?}", account.product.as_deref().unwrap_or("unknown"));
                }
                Event::SignedOut => {
                    gravify_log::note!("app", "signed out");
                    self.engine = None;
                    self.canvas.suspend();
                    self.mini = false;
                    self.ui.miniplayer_closed();
                    // The next account does not see anything of the old one.
                    self.change_settings(|s| {
                        s.clear_account_state();
                    });
                }
                _ => {}
            }
            self.handle(event, now);
            if let Some(page) = page {
                let effects = self.ui.app.act(Action::Replace(page), now);
                self.carry_out(effects);
            }
        }
        while let Ok(event) = self.from_engine.try_recv() {
            self.handle(event, now);
            any = true;
        }
        self.mini_revision += u64::from(any);
        any
    }

    fn handle(&mut self, event: Event, now: f64) {
        if matches!(event, Event::StorageUsage(_)) {
            self.reading_storage = false;
        }
        let account = matches!(event, Event::Answer(gravify_state::Query::Account, Ok(_)));
        if matches!(event, Event::SignedOut) {
            self.clipboard = None;
        }
        if let Some(engine) = self.engine.as_ref().filter(|_| matches!(event, Event::LocalFiles(_))) {
            engine.local_files_changed();
        }
        let effects = self.ui.event(event, now);
        self.carry_out(effects);
        if account {
            if let Some(invite) = self.invite.take() {
                let effects =
                    self.ui.app.act(gravify_state::Action::Jam(gravify_state::jam::Intent::Open(invite)), now);
                self.carry_out(effects);
            }
        }
    }

    /// Before a command, so that the player does not start with a song that has just been hidden.
    fn tell_hidden(&mut self) {
        let now = self.ui.app.hidden_changes;
        if let Some(engine) = self.engine.as_ref().filter(|_| self.told_hidden != now) {
            engine.hidden(self.ui.app.hidden());
            self.told_hidden = now;
        }
    }

    /// Pushes live mix toggle / saved transition updates to the playing playlist without restarting playback.
    fn tell_mix(&mut self) {
        let app = &self.ui.app;
        let now = (app.mix_changes, app.next_mix_changes);
        if let Some(engine) = self.engine.as_ref().filter(|_| self.told_mix != now) {
            // The whole list only when something about it has changed, and not with every song.
            if self.told_mix.0 != now.0 {
                if let Some((playlist, mixed, transitions)) = app.playing_playlist_mix() {
                    engine.update_mix(playlist, mixed, transitions);
                }
            } else if let Some((playlist, pair, recipe)) = app.next_transition() {
                engine.next_transition(playlist, pair, recipe);
            }
            self.told_mix = now;
        }
    }

    /// In a Jam the engine sends what is asked of the player to everybody.
    fn tell_jam(&mut self) {
        let now = &self.ui.app.jam.session;
        if let Some(engine) = self.engine.as_ref().filter(|_| self.told_jam != *now) {
            engine.jam(now.clone());
            self.told_jam = now.clone();
        }
    }

    fn carry_out(&mut self, effects: Vec<Effect>) {
        while let Some(request) = self.ui.app.device_controls.take_request() {
            if let Some(engine) = &self.engine {
                engine.device(request);
            }
        }
        self.tell_hidden();
        self.tell_mix();
        self.tell_jam();
        for effect in effects {
            match effect {
                Effect::Player(command) => match &self.engine {
                    Some(engine) => engine.command(command),
                    None => drop(self.to_us.send(Event::PlayerMissing { output: self.no_output })),
                },
                Effect::SettingsTask(gravify_state::SettingsTask::ReadStorage) => {
                    if let Some(runtime) = self.runtime.as_ref().filter(|_| !self.reading_storage) {
                        self.reading_storage = true;
                        let (dir, tx, wake) = (self.cached.clone(), self.to_us.clone(), waker(&self.wake));
                        let pictures = runtime.picture_service().clone();
                        runtime.handle().spawn_blocking(move || {
                            let usage = storage_usage(&dir, pictures.cache().total_bytes())
                                .map_err(|_| gravify_state::Failure::Other);
                            let _ = tx.send(Event::StorageUsage(usage));
                            wake();
                        });
                    }
                }
                Effect::SettingsTask(gravify_state::SettingsTask::Clear(gravify_state::settings::Storage::Cache)) => {
                    if let Some(runtime) = &self.runtime {
                        let (dir, tx, wake) = (self.cached.clone(), self.to_us.clone(), waker(&self.wake));
                        let pictures = runtime.picture_service().clone();
                        runtime.clear_startup_cache();
                        runtime.handle().spawn_blocking(move || {
                            pictures.cache().clear();
                            let cleared = gravify_engine::clear_songs(&dir);
                            let usage = cleared.and_then(|()| storage_usage(&dir, pictures.cache().total_bytes()));
                            let _ = tx.send(Event::StorageUsage(usage.map_err(|_| gravify_state::Failure::Other)));
                            wake();
                        });
                    }
                }
                Effect::SaveSettings => {
                    let edited = &self.ui.app.settings;
                    let options = gravify_engine::Options::from(edited);
                    let changed = gravify_engine::Options::from(&self.settings) != options;
                    let explicit = self.settings.allow_explicit != edited.allow_explicit;
                    let key_tempo_now = edited.built_in.has(gravify_state::BuiltIn::KeyTempo);
                    let key_tempo_changed =
                        self.settings.built_in.has(gravify_state::BuiltIn::KeyTempo) != key_tempo_now;
                    let cache_limit_changed = self.settings.cache_limit_mib != edited.cache_limit_mib;
                    self.settings.update_preferences(edited);
                    gravify_ui::words::speak_elsewhere(edited.language());
                    if let Some(runtime) = &self.runtime {
                        runtime.update_settings(|s| s.update_preferences(edited));
                        if cache_limit_changed {
                            runtime.set_picture_cache_limit_mib(self.settings.cache_limit_mib);
                        }
                        self.native.follow(&runtime.settings());
                    }
                    self.follow_updates();
                    if let Some(engine) = &self.engine {
                        if changed {
                            note_options(&self.settings, &options);
                            engine.options(options);
                        }
                        if explicit {
                            engine.allow_explicit(edited.allow_explicit);
                        }
                        // Always, because the engine knows best whether this is news.
                        engine.private_session(edited.private_session);
                        engine.share_activity(self.ui.app.shares_activity());
                        engine.together(edited.jam_together);
                        if key_tempo_changed {
                            engine.key_tempo(key_tempo_now, self.ui.app.key_tempo.clone());
                        }
                    }
                }
                Effect::SaveNumbers { forget } => {
                    if let Some(runtime) = &self.runtime {
                        runtime.save_numbers(self.ui.app.listening.all.clone(), forget);
                    }
                }
                Effect::SaveKeyTempo => {
                    let store = self.ui.app.key_tempo.clone();
                    if let Some(runtime) = &self.runtime {
                        runtime.save_key_tempo(store.clone());
                    }
                    if let Some(engine) = &self.engine {
                        engine.key_tempo(self.settings.built_in.has(gravify_state::BuiltIn::KeyTempo), store);
                    }
                }
                Effect::Copy(text) => self.clipboard = Some(text),
                Effect::SavePanels => {
                    let panels = self.ui.app.panels.save();
                    self.settings.compact_library = self.ui.app.settings.compact_library;
                    self.settings.panels = panels.clone();
                    if let Some(runtime) = &self.runtime {
                        runtime.update_settings(|s| {
                            s.compact_library = self.ui.app.settings.compact_library;
                            s.panels = panels;
                        });
                    }
                }
                Effect::Change(Change::Timer(timer)) => {
                    let done = match &self.engine {
                        Some(engine) => {
                            engine.sleep_timer(timer);
                            Ok(None)
                        }
                        None => Err(gravify_state::Failure::Other),
                    };
                    let _ = self.to_us.send(Event::Changed(Change::Timer(timer), done));
                }
                Effect::OpenUrl(url) => open(&url),
                Effect::Exit => self.native.exit(),
                Effect::ChooseCover { request } => {
                    let (picker, tx, wake) = (self.native.picker(), self.to_us.clone(), waker(&self.wake));
                    cover::choose(
                        request,
                        move || picker.open(Pick::Picture),
                        move |event| {
                            let _ = tx.send(event);
                            wake();
                        },
                    );
                }
                Effect::SettingsTask(gravify_state::SettingsTask::CopyLog) => {
                    // It waits for the disk, and a frame must not.
                    let (tx, wake, crash) = (self.log_read.0.clone(), waker(&self.wake), self.crash.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(gravify_log::text(&crate::crashes::for_the_log(&crash)));
                        wake();
                    });
                }
                Effect::SettingsTask(gravify_state::SettingsTask::LookForUpdate) => {
                    if let Some(updater) = &self.updater {
                        updater.look();
                    }
                }
                Effect::SettingsTask(gravify_state::SettingsTask::Update) => self.update(),
                Effect::SettingsTask(task) if crate::themes::is_ours(&task) => {
                    let (picker, tx, wake) = (self.native.picker(), self.to_us.clone(), waker(&self.wake));
                    crate::themes::start(
                        task,
                        move |what| picker.open(what),
                        move |event| {
                            let _ = tx.send(event);
                            wake();
                        },
                    );
                }
                Effect::SettingsTask(task) if self.runtime.as_ref().is_some_and(|r| self.native.task(&task, r)) => {}
                Effect::SignIn => self.sign_in(),
                Effect::LookForPlayer => match &self.engine {
                    // It tells which outputs there are.
                    Some(engine) => engine.options((&self.settings).into()),
                    None => self.start_player(None),
                },
                Effect::CancelSignIn => {
                    if let Some(runtime) = &self.runtime {
                        runtime.cancel_sign_in();
                    }
                }
                other => {
                    if let Some(runtime) = &self.runtime {
                        runtime.send(other);
                    }
                }
            }
        }
    }

    #[cfg(feature = "silent")]
    fn follow_script(&mut self, ctx: &mut Context) {
        use crate::script::{describe, Step};
        while let Some(step) = self.script.as_ref().and_then(|s| s.try_recv().ok()) {
            match step {
                Step::Act(action) => self.act(action, ctx),
                Step::Look => {
                    println!("{}", describe(&self.ui.app, ctx.time));
                    #[cfg(feature = "memory")]
                    {
                        crate::memory::sample("look");
                        let (pixels, pending) = self.ui.pictures.memory_bytes();
                        println!(
                            "memory covers={pixels} pending={pending} canvas={} playing={}",
                            self.canvas.active(),
                            self.ui.app.player.is_playing.get()
                        );
                        self.sample_graphics = true;
                    }
                }
                Step::Hide => ctx.hide_window(),
                Step::Show => ctx.show_window_no_activate(),
                Step::Mini => self.mini ^= true,
                Step::Pretend(ms) => self.handle(Event::Player(Box::new(crate::script::pretend(ms))), ctx.time),
            }
            ctx.request_repaint();
        }
    }

    fn sign_in(&self) {
        let Some(runtime) = &self.runtime else { return };
        let (tx, wake) = (self.to_us.clone(), waker(&self.wake));
        runtime.start_device_sign_in(None, move |update| {
            let to = match update {
                SignInUpdate::Code(c) => SignIn::Code {
                    code: c.user_code.as_str().into(),
                    page: c.verification_uri.as_str().into(),
                    link: c.verification_uri_complete.as_str().into(),
                },
                SignInUpdate::Approved => return,
                SignInUpdate::Failed(why) => SignIn::Failed(why),
            };
            let _ = tx.send(Event::SignIn(to));
            wake();
        });
    }

    /// `going_on` is what played a moment ago, before an update.
    fn start_player(&mut self, going_on: Option<Session>) {
        if self.engine.is_some() {
            return;
        }
        let Some((runtime, session)) = self.runtime.as_ref().and_then(|r| Some((r, r.session_manager()?))) else {
            return;
        };
        let setup = Setup {
            session: session.clone(),
            client: runtime.client().clone(),
            tokio: runtime.handle().clone(),
            // It asks for the name itself when it needs it. With a name from the start it would keep files under it.
            username: None,
            data_dir: self.songs.join("engine"),
            cache_dir: self.cached.clone(),
            cache_bytes: u64::from(self.settings.cache_limit_mib) << 20,
            volume: if self.settings.muted { 0.0 } else { self.settings.volume },
            device_dir: self.device.clone(),
            // What was kept may belong to a session that has ended since. The interface knows.
            private_session: self.ui.app.settings.private_session,
            share_activity: self.ui.app.shares_activity(),
            local_files: Arc::new(Here(runtime.local_files())),
            together: Some(Arc::new(|| {
                (Arc::new(gravify_together::net::Internet::default()), Arc::new(gravify_together::net::Mainline))
            })),
        };
        let (tx, wake) = (self.to_us.clone(), waker(&self.wake));
        let started = gravify_engine::start(setup, move |event| {
            let _ = tx.send(event);
            wake();
        });
        note_options(&self.settings, &(&self.settings).into());
        match started {
            Ok(engine) => {
                if self.settings.muted {
                    self.ui.app.player.muted_from(self.settings.volume);
                }
                engine.options((&self.settings).into());
                engine.allow_explicit(self.settings.allow_explicit);
                engine.key_tempo(
                    self.settings.built_in.has(gravify_state::BuiltIn::KeyTempo),
                    self.ui.app.key_tempo.clone(),
                );
                if let Some(session) = going_on {
                    engine.resume(session);
                } else if let Some(saved) = self.settings.extra.get(LAST).and_then(Saved::from_json) {
                    engine.restore(saved);
                }
                engine.together(self.settings.jam_together);
                engine.hidden(self.ui.app.hidden());
                self.told_hidden = self.ui.app.hidden_changes;
                self.engine = Some(engine);
            }
            Err(e) => {
                gravify_log::trouble!("app", "{e}");
                self.no_output = e.no_output;
                let _ = self.to_us.send(Event::PlayerMissing { output: e.no_output });
            }
        }
    }

    /// Keeps the song, the volume and the place of the window for the next start.
    fn remember(&mut self) {
        let Some(runtime) = &self.runtime else { return };
        // Without a player there is no news about the song.
        let last = self.engine.as_ref().map(|engine| engine.saved().map(|s| s.to_json()));
        let player = &self.ui.app.player;
        let volume = own_volume(player.volume_to_keep(), &player.devices);
        let window = self.window.as_ref().and_then(|w| platform::window_placement(w));
        runtime.update_settings(|s| {
            if let Some(w) = window {
                (s.window.x, s.window.y) = (Some(w.left), Some(w.top));
                (s.window.width, s.window.height) = (w.width as i32, w.height as i32);
                s.window.maximized = w.maximized;
            }
            match last {
                Some(Some(last)) => s.extra.insert(LAST.into(), last),
                Some(None) => s.extra.remove(LAST),
                None => None,
            };
            if let Some((volume, muted)) = volume {
                (s.volume, s.muted) = (volume, muted);
            }
        });
        self.settings = runtime.settings();
    }
}

/// Count only completed media entries. The engine keeps downloads in a separate
/// directory and also uses this location for files that are not part of its cache.
fn storage_usage(dir: &std::path::Path, picture_bytes: u64) -> std::io::Result<gravify_state::settings::Usage> {
    fn bytes(dir: &std::path::Path) -> std::io::Result<u64> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut sum = 0_u64;
        for entry in entries {
            let entry = entry?;
            if matches!(entry.path().extension().and_then(|e| e.to_str()), Some("ogg" | "fmt"))
                && entry.file_type()?.is_file()
            {
                sum = sum.saturating_add(entry.metadata()?.len());
            }
        }
        Ok(sum)
    }
    Ok(gravify_state::settings::Usage {
        cache_mib: bytes(dir)?.saturating_add(picture_bytes).div_ceil(1 << 20),
        directory: dir.to_string_lossy().into_owned(),
    })
}

/// The slider shows the volume of the device that plays. Only ours is kept for the next start.
fn own_volume<T>(shown: Option<T>, devices: &[Device]) -> Option<T> {
    shown.filter(|_| devices.iter().all(|d| d.local || !d.active))
}

fn now_seconds() -> u64 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_secs())
}

fn waker(wake: &Wake) -> impl Fn() + Send + Sync + 'static {
    let wake = wake.clone();
    move || {
        if let Some(waker) = wake.get() {
            waker.wake();
        }
    }
}

pub(crate) fn open(url: &str) {
    if url.starts_with("https://") {
        gravify_ui::rust_glass::app::open_url(url);
    }
}

impl Window for Host {
    #[cfg(feature = "memory")]
    fn inspect_graphics(&mut self, snapshot: &dyn Fn() -> gravify_ui::rust_glass::app::GraphicsMemory) {
        if std::mem::take(&mut self.sample_graphics) {
            println!("memory {:?}", snapshot());
        }
    }

    fn setup(&mut self, ctx: &mut Context) {
        #[cfg(feature = "memory")]
        crate::memory::sample("setup");
        let paths = fonts::load(self.songs.parent().unwrap_or(&self.songs));
        gravify_ui::theme::use_font_files(ctx, &paths);
        #[cfg(feature = "memory")]
        {
            let mapped = paths.iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum::<u64>();
            println!("memory font_files={mapped}");
            crate::memory::sample("fonts");
        }
        if let Some(waker) = ctx.waker() {
            let _ = self.wake.set(waker);
        }
        #[cfg(feature = "silent")]
        {
            self.script = crate::script::start(waker(&self.wake));
        }
        if let Some(updates) = &self.updates {
            let (updater, runtime) = (&mut self.updater, &mut self.runtime);
            updates.in_time(&self.settings, || {
                *updater = None;
                if let Some(runtime) = runtime.take() {
                    runtime.shutdown();
                }
            });
        }
        // What arrived before there was anybody to wake.
        self.take_news(ctx.time);
    }

    fn woken(&mut self, ctx: &mut Context) {
        self.take_news(ctx.time);
        #[cfg(feature = "silent")]
        self.follow_script(ctx);
        self.native(ctx);
        ctx.request_repaint();
    }

    fn update(&mut self, ctx: &mut Context, info: &FrameInfo) {
        self.take_news(ctx.time);
        if let Ok(log) = self.log_read.1.try_recv() {
            self.clipboard = Some(log);
        }
        if let Some(link) = self.clipboard.take() {
            ctx.copy_text(link);
        }
        self.window_state(info);
        self.ui.local.loudness = self.engine.as_ref().filter(|_| self.ui.listens()).map(|e| e.loudness());
        self.hear_the_beat();
        let todo = self.canvas.frame(ctx, &mut self.ui, self.runtime.as_ref());
        self.mini_revision += u64::from(todo.acted);
        self.finish(todo, ctx);
        if let Some(on) = self.ui.local.cinema.take_window_request() {
            ctx.window_command(HostCommand::Fullscreen(on));
        }
        self.native(ctx);
        if let Some(updates) = self.updates.as_ref().filter(|_| !std::mem::replace(&mut self.has_drawn, true)) {
            updates.arrived();
        }
    }

    #[cfg(windows)]
    fn mini_window(&self) -> Option<MiniWindow> {
        if !self.mini {
            return None;
        }
        let now = self.ui.app.player.playing.as_deref();
        let episode = now.is_some_and(|n| matches!(n.item, PlaylistItemContent::Episode(_)));
        let size = initial_size(episode, now.is_some_and(|n| n.kind == PlayingKind::Video));
        Some(MiniWindow {
            title: "gravify".into(),
            size: (size.x, size.y),
            // What Chromium allows for a picture-in-picture document. The library keeps it below 80 % of the screen.
            min_size: (240.0, 52.0),
            max_size: (4096.0, 4096.0),
            frame: aside(size.x as u32, size.y as u32)
                .unwrap_or(WindowsFrame { placement: self.mini_place, ..MiniWindow::default().frame }),
            revision: self.mini_revision,
        })
    }

    #[cfg(windows)]
    fn update_mini(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let todo = self.ui.miniplayer_frame(ctx);
        let acted = todo.acted || !todo.window.is_empty();
        self.finish(todo, ctx);
        if acted {
            waker(&self.wake)();
        }
    }

    #[cfg(windows)]
    fn mini_placement(&mut self, placement: WindowPlacement) {
        self.mini_place = Some(placement);
    }

    #[cfg(windows)]
    fn mini_closed(&mut self) {
        self.mini = false;
        self.ui.miniplayer_closed();
    }

    fn zoom(&self) -> f32 {
        f32::from(self.settings.zoom_percent) / 100.0
    }

    fn host_window(&mut self, window: Arc<winit::window::Window>) {
        if aside(0, 0).is_some() {
            platform::skip_taskbar(&window);
        }
        self.native.host_window(&window);
        self.window = Some(window);
    }

    fn window_dropped(&mut self) {
        self.window = None;
        self.canvas.suspend();
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.runtime.as_ref().is_some_and(|r| self.native.goes_to_tray(ctx, r)) {
            return false;
        }
        self.remember();
        true
    }

    fn sleep(&mut self, _: &mut Context) {
        self.canvas.suspend();
        self.ui.forget_pictures();
        self.trim = true;
        if let Some(runtime) = &self.runtime {
            let keep: Vec<_> = self.native.cover().cloned().into_iter().collect();
            runtime.keep_only_pictures(&keep);
        }
    }

    fn minimized_interval(&self) -> Option<Duration> {
        // A playing clip has to stop soon after the window is out of sight.
        Some(if self.canvas.active() { Duration::from_millis(100) } else { Duration::from_secs(5) })
    }

    fn minimized_update(&mut self) {
        self.canvas.suspend();
        // The next song may have another tempo, and he should be on its beat when the window comes back.
        self.hear_the_beat();
        let expired = self.ui.app.expire_private_session();
        if !expired.is_empty() {
            self.carry_out(expired);
        }
        if std::mem::take(&mut self.trim) {
            platform::release_pages();
        }
    }

    fn closed(&mut self) {
        self.canvas.suspend();
        self.native.leave();
        #[cfg(feature = "memory")]
        {
            crate::memory::sample("closing");
            drop(std::mem::take(&mut self.ui.app.store));
            crate::memory::sample("without_store");
        }
        self.engine = None;
        #[cfg(feature = "memory")]
        crate::memory::sample("without_engine");
        if let Some(runtime) = self.runtime.take() {
            if self.ui.app.has(gravify_state::BuiltIn::Numbers) {
                // Without the seconds since they were counted last.
                runtime.save_numbers(self.ui.app.listening.all.clone(), false);
            }
            runtime.shutdown();
        }
        self.native.finish();
    }
}

impl Host {
    /// Carries out what a frame of either window asked for.
    fn finish(&mut self, todo: Todo, ctx: &mut Context) {
        self.window_requests(todo.window, ctx);
        for effect in &todo.effects {
            if let Effect::Copy(text) = effect {
                ctx.copy_text(text.clone());
            }
        }
        let effects = todo.effects.into_iter().filter(|e| !matches!(e, Effect::Copy(_))).collect();
        self.carry_out(effects);
        // Some effects are answered on the spot, and nobody wakes us for those.
        if self.take_news(ctx.time) {
            ctx.request_repaint();
        }
        if let Some(runtime) = &self.runtime {
            let mut previews = todo.picture_previews;
            for picture in todo.pictures {
                let preview = previews.remove(&picture);
                runtime.request_picture_progressive(picture, preview);
            }
            for picture in todo.pictures_ahead {
                runtime.request_picture_with_priority(picture, gravify_runtime::PicturePriority::Low);
            }
            for url in todo.prefetch_urls {
                runtime.prefetch_picture_url(url);
            }
            if let Some(mut keep) = todo.keep_pictures {
                if let Some(cover) = self.native.cover() {
                    keep.push(cover.clone());
                }
                runtime.keep_only_pictures(&keep);
            }
        }
    }
}

/// How songs are played, for the log. The name of the device and the folders are nobody's business.
fn note_options(settings: &Settings, options: &gravify_engine::Options) {
    let p = &options.playback;
    let yes = |on, what| if on { what } else { "" };
    let output = if p.output.is_some() { "a chosen device" } else { "the usual device" };
    let on: Vec<_> = gravify_state::BuiltIn::ALL.iter().filter(|b| settings.built_in.has(**b)).collect();
    gravify_log::note!(
        "app",
        "quality {:?}{}, {output}{}{}, level {:?}{}, crossfade {} ms{}{}, extensions {on:?}",
        p.quality,
        yes(p.auto_quality, " or lower"),
        yes(p.exclusive, " alone"),
        yes(p.mono, " in mono"),
        p.level,
        yes(p.equalizer.is_some(), " with equalizer"),
        p.crossfade_ms,
        yes(p.gapless, ", gapless"),
        yes(p.automix, ", automix"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_of_another_device_is_not_kept() {
        let device = |local, active| Device { local, active, ..Device::default() };
        assert_eq!(own_volume(Some(0.4), &[]), Some(0.4));
        assert_eq!(own_volume(Some(0.4), &[device(true, true), device(false, false)]), Some(0.4));
        assert_eq!(own_volume(Some(0.4), &[device(true, false), device(false, true)]), None);
    }

    #[test]
    fn the_last_song_survives_a_restart() {
        let v =
            serde_json::json!({"context": "spotify:album:a", "item": "spotify:track:t", "uid": "1", "position_ms": 7});
        assert_eq!(Saved::from_json(&v).unwrap().position_ms, 7);
        assert!(Saved::from_json(&serde_json::json!({"context": "nonsense"})).is_none());
    }
}
