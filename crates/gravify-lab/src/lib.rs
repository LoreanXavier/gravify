//! Draws and operates the interface without a window, an account or a network: pictures of every page, walks that click
//! elements by name, and lists of where everything is.

pub mod content;
mod covers;
mod ear;
pub mod fake;
pub mod films;
pub mod frames;
pub mod jam;
#[cfg(test)]
mod search_bench;
mod showcase;
pub mod update;

use gravify_state::settings::Capabilities;
use gravify_state::{Action, App, Effect, Event as AppEvent, Location, PictureRequest, RightPanel, SavedPanels};
use gravify_ui::rust_glass::app::{App as Host, FrameInfo};
use gravify_ui::rust_glass::context::{Cursor, HostCommand, Sense};
use gravify_ui::rust_glass::headless::{Card, Headless};
use gravify_ui::rust_glass::input::{Event, Key, Modifiers};
use gravify_ui::rust_glass::{vec2, Context, Id, Rect, Vec2};
use gravify_ui::Interface;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FRAME: f64 = 1.0 / 60.0;

#[derive(Clone, Debug)]
pub struct Setup {
    /// Address of the page, as the official client writes it: `/album/<id>`, `/search/<text>/tracks`, `/user/mira`.
    pub page: String,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub right: Option<RightPanel>,
    pub playing: bool,
    pub fonts: Option<PathBuf>,
    /// What draws, instead of the usual one.
    pub card: Option<Card>,
    /// The songs and drawn covers of the pictures in the README, instead of names that try to break a page.
    pub showcase: bool,
    /// Songs and covers from a folder instead: [`content::Content::read`].
    pub content: Option<std::sync::Arc<content::Content>>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            page: "/".into(),
            width: 1440,
            height: 900,
            scale: 1.0,
            right: None,
            playing: true,
            fonts: fonts_dir(),
            card: None,
            showcase: false,
            content: None,
        }
    }
}

/// One thing the user does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Hover(Target),
    /// Moves there without waiting for what follows.
    Point(Target),
    Click(Target),
    ModifiedClick(String, Target),
    /// Recreate a measured main pane width without changing the desktop.
    Panels(i32, i32),
    DoubleClick(Target),
    RightClick(Target),
    MiddleClick(Target),
    MiddleDown(Target),
    MiddleUp,
    Focus(bool),
    /// Whether other windows hide all of this one.
    Covered(bool),
    /// The click that brings the window to the front.
    ClickIntoWindow(Target),
    Back,
    Forward,
    Repeat(String),
    CtrlWheel(f32),
    Resize(u32, u32),
    /// Press on the first, let go on the second.
    Drag(Target, Target),
    /// Press on the first, move over the second and stay there. `Release` lets go.
    Carry(Target, Target),
    Release,
    /// Notches, positive is down.
    Wheel(f32),
    /// `ctrl+shift+Left`, `Enter`, `a`.
    Key(String),
    Type(String),
    Paste(String),
    /// What an input method has so far. An empty text ends it.
    Compose(String),
    /// Milliseconds.
    Wait(u32),
    /// Writes a picture with this name next to the output.
    Picture(String),
    /// A click that ends with the frame in which the button goes up. The next frame shows what it started.
    Tap(Target),
    /// This many frames and nothing else.
    Frames(u32),
    /// The next frames, one after the other, in a single picture with this name.
    Strip(String, Strip),
    /// Writes every n-th frame from here on into the folder of [`Lab::film`]. 0 stops.
    Film(u32),
    /// `theme/scheme`, as the Themes page would choose it.
    Theme(String),
    /// So many nods in a minute from now on, the first one now: [`Lab::beat`]. 0 is a song without a beat.
    Beat(f64),
    /// The song goes on from this place, in milliseconds.
    Seek(u64),
    /// With the sound of the song, see [`Lab::listen`]: it was heard from the first second to the other one before.
    Listened(f64, f64),
    /// One frame and nothing else, in which a hand does all of this at once. With one for each frame it moves like a hand.
    Input(Hand),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hand {
    /// Where the pointer is, in points.
    pub at: Option<(f32, f32)>,
    pub down: bool,
    pub up: bool,
    /// Notches, positive is down.
    pub wheel: f32,
}

/// Which frames of a movement are shown, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    pub count: u32,
    /// Shows every n-th frame.
    pub every: u32,
    pub columns: u32,
    /// Left, top, width and height in real pixels. Nothing means everything.
    pub crop: Option<[u32; 4]>,
    /// Each side is divided by this.
    pub shrink: u32,
}

impl Default for Strip {
    fn default() -> Self {
        Self { count: 9, every: 2, columns: 3, crop: None, shrink: 2 }
    }
}

/// An element by the name of its [`gravify_ui::Mark`], where `name#3` is the fourth one on screen, or a place in points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    Name(String),
    At(f32, f32),
}

/// Left, top, width and height in points.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Element {
    pub name: String,
    pub rect: [f32; 4],
    /// The part that is not cut off.
    pub visible: [f32; 4],
}

/// Something that can be pressed, with the cursor over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pointed {
    pub name: String,
    /// What is marked with exactly its bounds.
    pub is: Vec<String>,
    pub rect: Rect,
    pub sense: Sense,
    pub cursor: Cursor,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outcome {
    pub page: String,
    pub elements: Vec<Element>,
    /// What the interface asked the outside world for, without the fetching of data.
    pub effects: Vec<String>,
}

/// Changes an answer before the interface gets it.
pub type Bend = Box<dyn FnMut(gravify_state::Answer) -> gravify_state::Answer>;

/// The interface with answers that arrive one frame after they were asked for.
struct Screen {
    bend: Option<Bend>,
    library_size: usize,
    showcase: bool,
    content: Option<std::sync::Arc<content::Content>>,
    covers: std::collections::HashMap<String, image::RgbaImage>,
    miniplayer: Option<String>,
    ui: Interface,
    fullscreen: bool,
    title: String,
    copied: String,
    window: Vec<gravify_ui::WindowRequest>,
    done: Vec<Effect>,
    requests: Vec<gravify_state::Query>,
    drag: Option<gravify_model::Uri>,
    asked: Vec<Effect>,
    /// What the account may do with a Jam, in every answer about its settings.
    jam: gravify_model::jam::Tier,
    /// The network is slow: nothing is answered.
    hold: bool,
    /// Every question fails like this.
    fails: Option<gravify_state::Failure>,
    pictures: Vec<PictureRequest>,
    /// When the first nod was, and the seconds between two.
    beat: Option<(f64, f64)>,
    ear: Option<ear::Ear>,
}

impl Screen {
    // The desktop runs these two producers outside the UI thread.
    fn prepare(&mut self, now: f64) -> (Vec<AppEvent>, Vec<gravify_state::PictureAnswer>) {
        let mut events = Vec::new();
        if self.hold {
            return (events, Vec::new());
        }
        for effect in std::mem::take(&mut self.asked) {
            match effect {
                Effect::Translation(gravify_state::translation::Request::Inspect) => {
                    let target = if self.showcase || self.content.is_some() { "de" } else { "en" };
                    let prefs = gravify_state::translation::Preferences { target: target.into(), ..Default::default() };
                    events.push(AppEvent::Translation(gravify_state::translation::Update::Settings(prefs)));
                }
                Effect::Jam(id, request) => {
                    let answer = jam::answer(&self.ui.app, &request);
                    self.done.push(Effect::Jam(id, request));
                    events.push(AppEvent::Jam(id, Ok(answer)));
                }
                Effect::LookForLocalFiles => {
                    events.push(AppEvent::LocalFiles(std::sync::Arc::new(fake::local_files())));
                }
                Effect::InviteCollaborators(playlist) => {
                    self.done.push(Effect::InviteCollaborators(playlist.clone()));
                    let token = match playlist.id() {
                        "invite-fail" => Err(gravify_state::Failure::Other),
                        _ => Ok("fakeinvitetoken0123456789abcdef".into()),
                    };
                    events.push(AppEvent::CollaboratorInvite { playlist, token });
                }
                Effect::Fetch(query) => {
                    self.requests.push(query.clone());
                    let answer = match &query {
                        gravify_state::Query::Album(u, _)
                        | gravify_state::Query::Artist(u)
                        | gravify_state::Query::Playlist(u, _)
                        | gravify_state::Query::Track(u)
                        | gravify_state::Query::Concerts(gravify_state::concerts::Ask::Concert(u))
                            if u.id() == "missing" =>
                        {
                            Err(gravify_state::Failure::NotFound)
                        }
                        gravify_state::Query::Concerts(gravify_state::concerts::Ask::Feed(filter))
                            if filter.place.as_ref().is_some_and(|(id, _)| &**id == "500") =>
                        {
                            Err(gravify_state::Failure::Other)
                        }
                        _ if self.content.is_some() => {
                            let content = self.content.as_ref().expect("just seen");
                            content.answer(&query).or_else(|e| match &query {
                                // What belongs to the program and not to the catalogue.
                                gravify_state::Query::AccountSettings | gravify_state::Query::ListShuffles => {
                                    Ok(fake::answer(&query))
                                }
                                _ => Err(e),
                            })
                        }
                        _ if self.showcase => Ok(showcase::answer(&query)),
                        _ => Ok(fake::answer_with_library(&query, self.library_size)),
                    };
                    let answer = self.fails.map_or(answer, Err).map(|answer| match answer {
                        gravify_state::Answer::AccountSettings(settings) => {
                            let jam = self.jam;
                            gravify_state::Answer::AccountSettings(gravify_model::AccountSettings { jam, ..settings })
                        }
                        other => other,
                    });
                    let answer = match &mut self.bend {
                        Some(bend) => answer.map(bend),
                        None => answer,
                    };
                    events.push(AppEvent::Answer(query, answer));
                }
                Effect::Player(order) => {
                    use gravify_state::Command;
                    let known = matches!(order, Command::Resume | Command::Pause | Command::SeekTo(_));
                    self.done.push(Effect::Player(order));
                    // Without an answer the player goes back to what it was after a while.
                    if let Some(content) = self.content.as_ref().filter(|_| known) {
                        let mut report = content.playing();
                        report.is_playing = self.ui.app.player.is_playing.get();
                        report.position_ms = self.ui.app.player.position_ms(now);
                        events.push(AppEvent::Player(Box::new(report)));
                    }
                }
                other => self.done.push(other),
            }
        }
        if let Some(content) = &self.content {
            let covers = &mut self.covers;
            return (events, self.pictures.drain(..).map(|r| content.picture(covers, r)).collect());
        }
        (events, self.pictures.drain(..).map(if self.showcase { covers::draw } else { fake::picture }).collect())
    }

    fn draw(&mut self, ctx: &mut Context, events: Vec<AppEvent>, pictures: Vec<gravify_state::PictureAnswer>) {
        for event in events {
            self.asked.extend(self.ui.event(event, ctx.time));
        }
        for picture in pictures {
            self.ui.picture(picture);
        }
        self.ui.local.beat = self.beat.map(|(from, period)| gravify_beat::Heard {
            song: 1,
            place: ctx.time - from,
            speed: 1.,
            plan: gravify_beat::Plan::steady(0., period, 1.),
        });
        if let Some(ear) = &mut self.ear {
            let place = self.ui.app.player.position_ms(ctx.time) as f64 / 1000.;
            self.ui.local.beat = ear.heard(place, ctx.time, self.ui.nods_to());
        }
        let todo = if self.miniplayer.is_some() { self.ui.miniplayer_frame(ctx) } else { self.ui.frame(ctx) };
        for cmd in &ctx.host_commands {
            match cmd {
                HostCommand::SetTitle(title) => self.title.clone_from(title),
                HostCommand::Copy(text) => self.copied.clone_from(text),
                _ => {}
            }
        }
        if let Some(full) = self.ui.local.cinema.take_window_request() {
            self.fullscreen = full;
        }
        if ctx.input.pressed {
            self.drag = None;
        }
        if let Some(payload) = ctx.dragged::<gravify_ui::menus::Subject>() {
            self.drag = payload.uris.first().cloned();
        }
        for request in todo.window {
            if !matches!(request, gravify_ui::WindowRequest::MaximizeRect(_)) || self.window.is_empty() {
                self.window.push(request);
            }
        }
        self.asked.extend(todo.effects);
        self.pictures.extend(todo.pictures);
        self.pictures.extend(todo.pictures_ahead);
        if !self.asked.is_empty() || !self.pictures.is_empty() {
            ctx.request_repaint();
        }
    }
}

impl Host for Screen {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let (events, pictures) = self.prepare(ctx.time);
        self.draw(ctx, events, pictures);
    }
}

pub struct Lab {
    host: Headless,
    screen: Screen,
    size: (u32, u32),
    film: Option<Film>,
}

struct Film {
    folder: PathBuf,
    /// Pixels go to the standard output instead, four bytes each, from this part of the picture: left, top, width, height.
    raw: Option<[u32; 4]>,
    every: u32,
    frames: u32,
    written: u32,
}

impl Lab {
    /// Runs real workers with an isolated profile, without network or desktop integration.
    pub fn extensions(&mut self, root: std::path::PathBuf) {
        self.screen.ui.local.extensions.isolated(root);
    }
    pub fn addons(&self) -> &gravify_addons::Catalog {
        &self.screen.ui.local.extensions.catalog
    }

    /// As if this font file had been installed before the start.
    pub fn install_font(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        self.host.ctx.text.add_installed_font(path)
    }

    pub fn new(setup: &Setup) -> Result<Self, String> {
        Self::with_library(setup, fake::LIBRARY)
    }

    fn with_library(setup: &Setup, library_size: usize) -> Result<Self, String> {
        let mini = matches!(
            setup.page.as_str(),
            "/miniplayer"
                | "/miniplayer/empty"
                | "/miniplayer/remote"
                | "/miniplayer/ad"
                | "/miniplayer/episode"
                | "/miniplayer/video"
                | "/miniplayer/lyrics"
                | "/miniplayer/queue"
                | "/miniplayer/rtl"
        );
        let mode = setup.page.strip_prefix("/jam/").unwrap_or("");
        let page = Location::parse(if mini || !mode.is_empty() { "/" } else { &setup.page })
            .ok_or_else(|| format!("no such page: {}", setup.page))?;
        gravify_ui::rust_glass::crash::watch(std::env::temp_dir().join("gravify-lab-crash.txt"), "Lab");
        let mut host = match setup.card {
            Some(card) => Headless::on(card, setup.width, setup.height, setup.scale, false)?,
            None => Headless::new(setup.width, setup.height, setup.scale)?,
        };
        host.set_full_redraw(true);
        gravify_ui::theme::use_fonts(&mut host.ctx, setup.fonts.as_deref().map(load_fonts).unwrap_or_default());
        let saved = SavedPanels {
            left_default: Some(280),
            right: setup.right.or_else(|| jam::panel(mode)),
            right_width: Some(280),
            ..SavedPanels::default()
        };
        let mut app = App::new((setup.width as f32 / setup.scale) as i32, &saved);
        app.open_now_playing = false;
        // The lab shows the program as it is on Windows, on every system.
        app.settings_info.capabilities = Capabilities::WINDOWS;
        let mut asked = app.handle(AppEvent::SignedIn, 0.0);
        if setup.playing && setup.page != "/miniplayer/empty" {
            let report = if let Some(content) = &setup.content {
                content.playing()
            } else if setup.showcase {
                showcase::playing()
            } else if mini {
                fake::miniplayer(&setup.page)
            } else {
                fake::playing()
            };
            asked.extend(app.handle(AppEvent::Player(Box::new(report)), 0.0));
            let queue = match &setup.content {
                Some(content) => content.queue(),
                None if setup.showcase => showcase::queue(),
                None => fake::queue(0, 55, 499),
            };
            asked.extend(app.handle(AppEvent::Queue(queue), 0.0));
        }
        asked.extend(app.act(Action::Replace(page), 0.0));
        let mut ui = Interface::new(app);
        ui.read_own_pictures(fake::own_picture);
        jam::seed(&mut ui.app, mode);
        let tier = if mode.is_empty() { gravify_model::jam::Tier::Premium } else { ui.app.jam.tier };
        ui.marks = Some(Vec::new());
        if mini {
            ui.local.miniplayer.lyrics = setup.page == "/miniplayer/lyrics";
            ui.local.miniplayer.queue = setup.page == "/miniplayer/queue";
            ui.local.miniplayer.rtl = setup.page == "/miniplayer/rtl";
            if setup.page == "/miniplayer/remote" {
                ui.app.player.devices = [gravify_state::Device {
                    name: "Living room".into(),
                    active: true,
                    kind: "SPEAKER".into(),
                    ..Default::default()
                }]
                .into();
            }
            if let Some(now) = ui.app.player.playing.as_ref().filter(|n| n.kind == gravify_state::PlayingKind::Video) {
                let image = fake::picture(PictureRequest { url: "lab/video".into(), px: (416, 234), high: false })
                    .picture
                    .unwrap();
                let size = gravify_ui::rust_glass::vec2(image.width as f32, image.height as f32);
                let texture = host.ctx.add_image(image.width, image.height, image.rgba);
                ui.local.video.frame =
                    Some((gravify_ui::panel::VideoSource::Item(now.item.uri().clone()), texture, size));
            }
        }
        let screen = Screen {
            bend: None,
            library_size,
            showcase: setup.showcase,
            content: setup.content.clone(),
            covers: Default::default(),
            miniplayer: mini.then(|| setup.page.clone()),
            ui,
            title: "gravify".into(),
            copied: String::new(),
            fullscreen: false,
            window: Vec::new(),
            jam: tier,
            done: Vec::new(),
            requests: Vec::new(),
            hold: false,
            fails: None,
            drag: None,
            asked,
            pictures: Vec::new(),
            beat: None,
            ear: None,
        };
        let mut lab = Self { host, screen, size: (setup.width, setup.height), film: None };
        lab.wait(500);
        lab.screen.done.clear();
        Ok(lab)
    }

    /// `theme` or `theme/scheme`, as the Themes page would choose it, or the path of a theme file, for its first scheme.
    pub fn theme(&mut self, name: &str) -> Result<(), String> {
        if name.ends_with(".json") {
            let text = std::fs::read_to_string(name).map_err(|e| format!("{name}: {e}"))?;
            let theme =
                gravify_state::theme::Theme { id: "own-1".into(), ..gravify_state::theme::Theme::parse(&text)? };
            self.screen.ui.app.settings.appearance.own = vec![theme];
            return self.theme("own-1");
        }
        let (theme, scheme) = name.split_once('/').unwrap_or((name, ""));
        let found = self.app().settings.appearance.find(theme).ok_or_else(|| format!("no theme {theme}"))?;
        if !scheme.is_empty() && found.schemes.iter().all(|s| s.name != scheme) {
            return Err(format!("{theme} has no scheme {scheme}"));
        }
        let choice = gravify_state::theme::Intent::Choose { theme: theme.into(), scheme: scheme.into() };
        self.act(Action::Set(gravify_state::Setting::Theme(choice)));
        // The picture behind the panels is made on another thread, and then it fades in.
        for _ in 0..3 {
            self.wait(100);
            self.screen.ui.finish_jobs();
        }
        self.wait(1200);
        Ok(())
    }

    /// Turns an extension that comes with the program on or off.
    pub fn built_in(&mut self, key: &str, on: bool) -> Result<(), String> {
        use gravify_state::builtin::{BuiltIn, Change};
        let one = BuiltIn::ALL.iter().find(|b| b.key() == key).ok_or_else(|| format!("no extension {key}"))?;
        self.act(Action::Set(gravify_state::Setting::BuiltIn(Change::Turn(*one, on))));
        self.wait(300);
        Ok(())
    }

    /// The account that is signed in is a free one.
    pub fn free(&mut self) {
        let account = self.screen.ui.app.store.account.get_mut(&()).expect("the account is known");
        account.product = Some("free".into());
        self.wait(50);
    }

    /// Made-up listening numbers of the last weeks, which end on `today`, for the account that is signed in.
    pub fn listened(&mut self, today: i64) {
        let Some(account) = self.app().store.account.view(&()).ready().map(|a| a.uri.clone()) else { return };
        let mut numbers = gravify_state::builtin::Numbers::default();
        for i in 0..160_usize {
            let song = fake::track(gravify_model::Uri::track(&format!("heard{}", i * i % 23)), i * i % 23);
            let day = today - 20 + i as i64 / 8;
            if day <= today && i % 7 != 3 {
                numbers.add(&song, day, 60_000 + (i as u64 * 7_919_000) % 540_000, 1 + (i % 3) as u32);
            }
        }
        let all = gravify_state::builtin::AllNumbers::of(&account, numbers);
        self.screen.ui.app.listening.all = std::sync::Arc::new(all);
        self.wait(50);
    }

    /// The official Create menu has an extra row on accounts with mixing enabled.
    pub fn set_mixed_playlist_creation(&mut self, available: bool) {
        self.screen.ui.local.can_create_mixed_playlist = available;
        self.wait(50);
    }

    /// Replace lyrics that the player bar may already have prefetched.
    pub fn seed_lyrics(
        &mut self,
        uri: gravify_model::Uri,
        answer: Result<gravify_state::Answer, gravify_state::Failure>,
    ) {
        self.await_lyrics(uri.clone());
        self.event(AppEvent::Answer(gravify_state::Query::Lyrics(uri), answer));
    }

    /// The lyrics of this song are on their way, and nothing has come yet.
    pub fn await_lyrics(&mut self, uri: gravify_model::Uri) {
        let store = &mut self.screen.ui.app.store;
        store.lyrics.remove(&uri);
        assert!(store.want(&gravify_state::Query::Lyrics(uri), self.host.ctx.time));
    }

    /// Fixes the time, in seconds since 1970.
    pub fn set_clock(&mut self, unix: i64) {
        self.screen.ui.local.clock = Some(unix);
    }

    /// Gives every picture the page asked about this palette.
    pub fn seed_shades(&mut self, shades: gravify_model::HeaderColors) {
        let asked: Vec<_> =
            self.requests().iter().filter(|q| matches!(q, gravify_state::Query::Shades(_))).cloned().collect();
        for query in asked {
            if let gravify_state::Query::Shades(url) = &query {
                self.screen.ui.app.store.shades.remove(url);
            }
            assert!(self.screen.ui.app.store.want(&query, self.host.ctx.time));
            self.event(AppEvent::Answer(query, Ok(gravify_state::Answer::Shades(Some(shades)))));
        }
    }

    /// Supply an empty or failed feed without changing the default fake response.
    pub fn seed_releases(
        &mut self,
        filter: gravify_state::feeds::Filter,
        answer: Result<Vec<gravify_state::feeds::Release>, gravify_state::Failure>,
    ) {
        let now = self.host.ctx.time;
        self.screen.ui.app.store.releases.remove(&filter);
        let query = gravify_state::Query::Releases(filter);
        assert!(self.screen.ui.app.store.want(&query, now));
        self.event(AppEvent::Answer(query, answer.map(gravify_state::Answer::Releases)));
    }

    /// The history service does not answer.
    pub fn seed_recents_failure(&mut self) {
        let filter = gravify_state::feeds::Filter::All;
        self.screen.ui.app.store.recents.remove(&filter);
        let query = gravify_state::Query::Recents(filter);
        assert!(self.screen.ui.app.store.want(&query, self.host.ctx.time));
        self.event(AppEvent::Answer(query, Err(gravify_state::Failure::Other)));
    }

    /// As if the question what does not count for the taste profile had failed since the start.
    pub fn seed_taste_failure(&mut self, failure: gravify_state::Failure) {
        self.screen.ui.app.store.no_taste.remove(&());
        let query = gravify_state::Query::Taste;
        assert!(self.screen.ui.app.store.want(&query, self.host.ctx.time));
        self.event(AppEvent::Answer(query, Err(failure)));
    }

    pub fn seed_now_playing(&mut self, extra: gravify_state::NowPlaying) {
        let uri = self.app().player.playing.as_ref().unwrap().item.uri().clone();
        self.screen.ui.app.store.now_playing.remove(&uri);
        let q = gravify_state::Query::NowPlaying(uri);
        assert!(self.screen.ui.app.store.want(&q, self.host.ctx.time));
        self.event(AppEvent::Answer(q, Ok(gravify_state::Answer::NowPlaying(Box::new(extra)))));
    }

    pub fn video(&mut self) -> &mut gravify_ui::panel::Video {
        &mut self.screen.ui.local.video
    }

    pub fn seed_empty_activity(&mut self) {
        self.screen.ui.app.store.friends.remove(&());
        let q = gravify_state::Query::FriendActivity;
        assert!(self.screen.ui.app.store.want(&q, self.host.ctx.time));
        self.event(AppEvent::Answer(q, Ok(gravify_state::Answer::FriendActivity(Vec::new()))));
    }

    pub fn seed_empty_liked(&mut self) {
        self.screen.ui.app.store.liked.remove(&());
        let q = gravify_state::Query::LikedSongs(0);
        assert!(self.screen.ui.app.store.want(&q, self.host.ctx.time));
        self.event(AppEvent::Answer(
            q,
            Ok(gravify_state::Answer::Tracks(gravify_model::Page {
                items: Vec::new(),
                offset: 0,
                limit: 0,
                total: Some(0),
                next: None,
            })),
        ));
    }

    pub fn take_device_request(&mut self) -> Option<gravify_state::DeviceRequest> {
        self.screen.ui.app.device_controls.take_request()
    }

    pub fn seed_canvas(&mut self, uri: gravify_model::Uri, canvas: gravify_state::Canvas) {
        let now = self.host.ctx.time;
        self.screen.ui.app.store.canvases.remove(&uri);
        let query = gravify_state::Query::Canvas(uri);
        assert!(self.screen.ui.app.store.want(&query, now));
        self.event(AppEvent::Answer(query, Ok(gravify_state::Answer::Canvas(Some(canvas)))));
    }

    /// Shows a frame of one colour for the clip at `url`, as the decoder of the program does.
    pub fn seed_canvas_frame(&mut self, url: &str, color: [u8; 4]) {
        self.seed_clip(url, (9, 16), color.repeat(9 * 16));
    }

    /// The same with the pixels of a frame of any shape.
    pub fn seed_clip(&mut self, url: &str, (width, height): (u32, u32), rgba: Vec<u8>) {
        let image = self.host.ctx.add_image(width, height, rgba);
        let size = gravify_ui::rust_glass::vec2(width as f32, height as f32);
        self.video().frame = Some((gravify_ui::panel::VideoSource::Canvas(url.into()), image, size));
        self.wait(50);
    }

    /// Reproduce the populated queue and the video switch on a Canvas track.
    pub fn song_panels(&mut self) {
        use gravify_state::{Answer, Canvas, Query};
        let Some(now) = self.app().player.playing.as_ref() else { return };
        let uri = now.item.uri().clone();
        let poster = fake::track(uri.clone(), 5).images;
        self.event(AppEvent::Queue(fake::queue(2, 55, 499)));
        let mut report = fake::playing();
        report.is_playing = true;
        self.event(AppEvent::Player(Box::new(report)));
        self.seed_canvas(uri.clone(), Canvas { url: "fake://loop".into(), poster });
        if self.app().panels.right_panel.open() == Some(RightPanel::NowPlaying) {
            self.seed_lyrics(uri.clone(), Err(gravify_state::Failure::NotFound));
            let mut extra = self.app().store.now_playing.view(&uri).ready().cloned().unwrap_or_default();
            extra.alternate = Some(gravify_model::Uri::track("alternate"));
            self.screen.ui.app.store.now_playing.remove(&uri);
            let query = Query::NowPlaying(uri);
            assert!(self.screen.ui.app.store.want(&query, self.host.ctx.time));
            self.event(AppEvent::Answer(query, Ok(Answer::NowPlaying(Box::new(extra)))));
        }
        self.wait(400);
    }

    /// Devices of every kind and in every state, besides this computer.
    pub fn many_devices(&mut self) {
        use gravify_state::{Device, DeviceFeatures, DeviceStatus, Incarnation};
        let device = |name: &str, kind: &str| Device {
            id: name.into(),
            name: name.into(),
            kind: kind.into(),
            ..Default::default()
        };
        let kinds = ["TABLET", "TV", "AVR", "GAME_CONSOLE", "SMARTWATCH", "AUTOMOBILE", "UNKNOWN", "CAST_AUDIO"];
        let mut all = vec![Device { local: true, active: true, ..device("Desk", "COMPUTER") }];
        all.push(Device { last_transfer_ms: Some(1), ..device("Pocket", "SMARTPHONE") });
        all.push(device("Asleep", "SPEAKER"));
        all.extend(kinds.map(|kind| device(kind, kind)));
        all.push(Device { other_network: true, ..device("Office", "COMPUTER") });
        self.event(AppEvent::Devices(all.into()));
        let ways = DeviceFeatures { preferred: Some(Incarnation::Auto), ..Default::default() };
        let asleep = DeviceFeatures { status: Some(DeviceStatus::NotAuthorized), ..Default::default() };
        self.event(AppEvent::DeviceFeatures(
            [("CAST_AUDIO".into(), ways.clone()), ("Pocket".into(), ways), ("Asleep".into(), asleep)].into(),
        ));
    }

    /// Start the in-place lyrics surface while keeping the selected sidebar.
    pub fn cinema_lyrics(&mut self) {
        self.screen.ui.local.cinema.open(true, false);
        self.wait(900);
    }

    /// Changes settings without the page for them.
    pub fn prefer(&mut self, f: impl FnOnce(&mut gravify_state::settings::Settings)) {
        f(&mut self.screen.ui.app.settings);
        self.wait(50);
    }

    /// Lyrics the way the official client shows them.
    pub fn classic_lyrics(&mut self) {
        self.prefer(|s| s.classic_lyrics = true);
    }

    /// What the player would report as its loudness.
    pub fn loudness(&mut self, level: Option<f32>) {
        self.screen.ui.local.loudness = level;
    }

    /// The song has so many nods in a minute from now on, the first one now. `None`: the player finds no beat.
    pub fn beat(&mut self, nods: Option<f64>) {
        self.screen.beat = nods.map(|n| (self.host.ctx.time, 60. / n));
    }

    /// The sound of the song that plays, one channel of `f32` with 44100 a second. From now on he nods to what the program
    /// finds in it, instead of to [`Lab::beat`]. Nothing is heard.
    pub fn listen(&mut self, sound: Vec<f32>) {
        self.screen.ear = Some(ear::Ear::new(sound));
    }

    /// Whether the player would have to look for the beat.
    pub fn asks_for_the_beat(&self) -> bool {
        self.screen.ui.nods_to().is_some()
    }

    /// The music plays on another device of the account.
    pub fn far(&mut self) {
        let device = gravify_state::Device { name: "Kitchen".into(), active: true, ..Default::default() };
        self.event(AppEvent::Devices([device].into()));
        self.wait(400);
    }

    /// Tells the window how loud the playing song is, with verses and louder choruses.
    pub fn shape(&mut self) {
        let Some(song) = self.app().player.playing.as_ref().map(|s| s.item.uri().clone()) else { return };
        if let Some(content) = &self.screen.content {
            let (parts, now) = (content.shape(&song), self.host.ctx.time);
            let shapes = &mut self.screen.ui.app.store.shapes;
            shapes.remove(&song);
            shapes.want(&song, now);
            shapes.fill(&song, Ok(parts), now);
            return self.wait(700);
        }
        let parts = (0..400).map(|at| {
            let loud = match at / 4 {
                0..5 => at as f32 / 60.,
                5..22 => 0.4,
                22..36 => 0.9,
                36..40 => 0.15,
                40..56 => 0.45,
                56..72 => 0.95,
                72..80 => 0.25,
                80..96 => 1.,
                at => (100 - at) as f32 / 6.,
            };
            let beat = 0.07 * (at as f32 * 0.9).sin() + 0.05 * (at as f32 * 0.31).sin();
            ((loud + beat).clamp(0., 1.) * 255.) as u8
        });
        let (parts, now) = (Some(parts.collect()), self.host.ctx.time);
        let shapes = &mut self.screen.ui.app.store.shapes;
        shapes.remove(&song);
        shapes.want(&song, now);
        shapes.fill(&song, Ok(parts), now);
        self.wait(700);
    }

    /// What the last frame painted, with its place and opacity.
    pub fn painted(&self) -> &[rust_glass::paint::Mark] {
        self.host.ctx.marks()
    }

    /// Seconds until the next frame is drawn by itself, 0 for the next one. `None` while everything stands still.
    pub fn next_frame(&self) -> Option<f64> {
        let ctx = &self.host.ctx;
        if ctx.wants_repaint() {
            return Some(0.);
        }
        ctx.repaint_deadline().map(|at| at - ctx.time)
    }

    /// Opens the large view of the song, up to its first frame.
    pub fn cinema(&mut self) {
        self.screen.ui.local.cinema.open(false, false);
        self.frame(&[]);
    }

    pub fn act(&mut self, action: Action) {
        self.screen.asked.extend(self.screen.ui.app.act(action, self.host.ctx.time));
        self.wait(50);
    }

    /// Opens the menu of `about` in the upper left part of the window.
    pub fn open_menu(&mut self, about: gravify_ui::menus::Subject) {
        let at = gravify_ui::rust_glass::vec2(200., 100.);
        for action in self.screen.ui.open_menu(at, self.host.ctx.time, about) {
            self.act(action);
        }
        self.wait(50);
    }

    pub fn last_drag(&self) -> Option<&gravify_model::Uri> {
        self.screen.drag.as_ref()
    }

    /// From now on as if the request that leaves a playlist were known. The program does not know it yet.
    pub fn know_leaving(&mut self) {
        self.screen.ui.app.knows_leaving = true;
    }

    /// Another text or picture for an artist who is loaded.
    pub fn set_artist(&mut self, uri: &gravify_model::Uri, artist: gravify_state::music::ArtistDetails) {
        if let Some(known) = self.screen.ui.app.store.artists.get_mut(uri) {
            *known = artist;
        }
    }

    pub fn app(&self) -> &App {
        &self.screen.ui.app
    }

    /// Every question to the server so far.
    pub fn requests(&self) -> &[gravify_state::Query] {
        &self.screen.requests
    }

    /// Everything the steps so far asked for, except data.
    pub fn effects(&self) -> &[Effect] {
        &self.screen.done
    }

    pub fn fullscreen(&self) -> bool {
        self.screen.fullscreen
    }

    pub fn window_title(&self) -> &str {
        &self.screen.title
    }

    /// The last text that a field or a dialog itself put on the clipboard. Nothing reaches the real one.
    pub fn copied(&self) -> &str {
        &self.screen.copied
    }

    /// The page to sign in.
    pub fn sign_out(&mut self) {
        self.act(Action::LogOut);
        self.event(AppEvent::SignedOut);
        self.wait(400);
    }

    /// One is ready and waits for a restart.
    pub fn newer_version(&mut self) {
        use gravify_ui::shell::{Progress, Release};
        let window = self.window_state();
        window.update_available = true;
        window.release = Release {
            running: "0.1.0-nightly.202612300105".into(),
            next: "0.1.0-nightly.202612310105".into(),
            progress: Progress::Ready,
            checked: Some(3),
        };
        self.wait(400);
    }

    pub fn window_state(&mut self) -> &mut gravify_ui::shell::WindowState {
        &mut self.screen.ui.local.shell.window
    }

    /// What the system can do, which decides what the settings and the pages offer.
    pub fn capabilities(&mut self) -> &mut Capabilities {
        &mut self.screen.ui.app.settings_info.capabilities
    }

    pub fn window_requests(&self) -> &[gravify_ui::WindowRequest] {
        &self.screen.window
    }

    /// Inject a synthetic runtime event and let the interface settle.
    pub fn event(&mut self, event: AppEvent) {
        self.receive(event);
        self.wait(50);
    }

    /// The same without a frame, for a test that looks at the first one.
    pub fn receive(&mut self, event: AppEvent) {
        self.screen.asked.extend(self.screen.ui.event(event, self.host.ctx.time));
    }

    /// Somebody pulls at the window. The next frame has the new size.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.host.resize(width, height);
    }

    /// One frame of a 60th of a second.
    pub fn frame(&mut self, events: &[Event]) {
        self.frame_after(FRAME, events);
    }

    /// Lets time pass as in a window of 60 Hz: a frame is drawn when one was asked for, and none before. Returns when
    /// they came, in seconds from now.
    pub fn live(&mut self, seconds: f64) -> Vec<f64> {
        let (mut now, mut all) = (0., Vec::new());
        while let Some(wait) = self.next_frame() {
            // The display is ready only so often, and a window wakes up a moment after the time it asked for.
            let step = (wait.max(0.) / FRAME + 1e-3).ceil() * FRAME;
            if now + step > seconds {
                break;
            }
            now += step;
            self.frame_after(step, &[]);
            all.push(now);
        }
        all
    }

    fn frame_after(&mut self, step: f64, events: &[Event]) {
        self.host.step(&mut self.screen, step, events);
        // Frames advance simulated time. A list that is sorted meanwhile is there in the next one, however busy the
        // PC is.
        self.screen.ui.finish_jobs();
        let Some(film) = self.film.as_mut().filter(|f| f.every > 0) else { return };
        film.frames += 1;
        if film.frames % film.every == 0 {
            if let Some([left, top, width, height]) = film.raw {
                use std::io::Write;
                let (all, row) = (self.host.pixels(), self.size.0 as usize * 4);
                let mut out = std::io::stdout().lock();
                for y in top..top + height {
                    let from = y as usize * row + left as usize * 4;
                    out.write_all(&all[from..from + width as usize * 4]).unwrap();
                }
                return;
            }
            let path = film.folder.join(format!("{:04}.png", film.written));
            film.written += 1;
            std::fs::write(path, self.png().unwrap()).unwrap();
        }
    }

    /// Where [`Step::Film`] writes its frames.
    pub fn film(&mut self, folder: PathBuf) {
        self.film = Some(Film { folder, raw: None, every: 0, frames: 0, written: 0 });
    }

    /// The same as pixels on the standard output, for a program that reads them: left, top, width and height.
    pub fn film_raw(&mut self, part: Option<[u32; 4]>) -> Result<(), String> {
        let part = part.unwrap_or([0, 0, self.size.0, self.size.1]);
        if part[0] + part[2] > self.size.0 || part[1] + part[3] > self.size.1 {
            return Err("the part of the film is outside of the picture".into());
        }
        self.film = Some(Film { folder: PathBuf::new(), raw: Some(part), every: 0, frames: 0, written: 0 });
        Ok(())
    }

    /// How many shapes the last frame was made of.
    pub fn shapes(&self) -> usize {
        self.host.ctx.painted_since(&Default::default()).len()
    }

    /// How many glyphs and icons were drawn so far.
    pub fn glyphs(&self) -> usize {
        self.host.ctx.text.cached_glyphs()
    }

    /// Every area on screen that can be scrolled: its id, its place and whether that goes sideways.
    pub fn scroll_areas(&self) -> Vec<(Id, Rect, bool)> {
        self.host.ctx.scroll_areas().into_iter().map(|(id, area, way)| (id, area, way == 1)).collect()
    }

    /// The offset of such an area and where it comes to rest. Nothing if it does not move like the others.
    pub fn scrolled(&mut self, id: Id) -> Option<(Vec2, Vec2)> {
        gravify_ui::rust_glass::widgets::scroll::motion_of(&mut self.host.ctx, id)
    }

    /// As the switch on the settings page does.
    pub fn reduce_motion(&mut self, on: bool) {
        self.screen.ui.app.settings.reduce_motion = on;
        self.host.ctx.theme.reduce_motion = on;
    }

    /// Something still moves.
    pub fn moving(&self) -> bool {
        self.host.ctx.wants_repaint()
    }

    /// Drops the state of all widgets, as it happens to a page that has not been drawn for some minutes.
    pub fn forget_widgets(&mut self) {
        self.host.ctx.clear_states();
    }

    /// From now on every answer goes through `bend`. What was answered before is forgotten.
    pub fn bend_answers(&mut self, bend: Bend) {
        self.screen.bend = Some(bend);
        self.screen.ui.app.store = Default::default();
    }

    /// Draws no pictures from now on. Everything else happens as before.
    pub fn without_pictures(&mut self) {
        self.host.set_on_demand(true);
    }

    /// The names of everything that is marked and on screen.
    pub fn names(&self) -> Vec<String> {
        let seen = self.screen.ui.marks.iter().flatten().filter(|m| m.visible.is_positive());
        seen.map(|m| m.name.clone()).collect()
    }

    /// While this is on, questions and pictures stay unanswered.
    pub fn hold_answers(&mut self, on: bool) {
        self.screen.hold = on;
    }

    /// From now on every question fails like this, or is answered again.
    pub fn fail_answers(&mut self, how: Option<gravify_state::Failure>) {
        self.screen.fails = how;
    }

    pub fn wait(&mut self, ms: u32) {
        for _ in 0..(f64::from(ms) / 1000.0 / FRAME).ceil() as usize {
            self.frame(&[]);
        }
    }

    pub fn find(&self, target: &Target) -> Result<Vec2, String> {
        let name = match target {
            Target::At(x, y) => return Ok(vec2(*x, *y)),
            Target::Name(name) => name,
        };
        let (name, nth) = match name.rsplit_once('#') {
            Some((n, i)) => (n, i.parse().map_err(|_| format!("bad number in {name}"))?),
            None => (name.as_str(), 0usize),
        };
        let mut seen = self.screen.ui.marks.iter().flatten().filter(|m| m.name == name && m.visible.is_positive());
        seen.nth(nth).map(|m| m.visible.center()).ok_or_else(|| format!("{name}#{nth} is not on screen"))
    }

    /// Rests the pointer on everything in the window that can be pressed. Returns the name of the smallest thing
    /// that is marked there, what it reacts to and the cursor over it.
    pub fn cursors(&mut self) -> Vec<Pointed> {
        let whole = Rect::from_min_size(Vec2::ZERO, vec2(self.size.0 as f32, self.size.1 as f32));
        let mut out: Vec<Pointed> = Vec::new();
        // Hundreds of frames that nobody looks at.
        let before = self.host.set_on_demand(true);
        for (place, sense, order) in self.host.ctx.widgets_in(whole) {
            if sense == Sense::Hover || out.iter().any(|p| p.rect == place) {
                continue;
            }
            // The middle may be covered by something else, such as the play button of a card.
            let inside = [(0.5, 0.5), (0.1, 0.5), (0.9, 0.5), (0.5, 0.1), (0.5, 0.9), (0.03, 0.03)];
            for at in inside.map(|(x, y)| place.min + vec2(place.width() * x, place.height() * y)) {
                self.frame(&[Event::PointerMoved(at)]);
                self.frame(&[]);
                let dot = Rect::from_center_size(at, Vec2::splat(0.01));
                if self.host.ctx.widgets_in(dot).first() != Some(&(place, sense, order)) {
                    continue;
                }
                let same = |m: &&gravify_ui::Mark| {
                    (m.visible.min - place.min).length() + (m.visible.max - place.max).length() < 1.
                };
                let is = self.screen.ui.marks.iter().flatten().filter(same).map(|m| m.name.clone()).collect();
                let around = self.screen.ui.marks.iter().flatten().filter(|m| m.visible.contains(at));
                let name = around.min_by(|a, b| {
                    let size = |m: &gravify_ui::Mark| m.rect.width() * m.rect.height();
                    size(a).total_cmp(&size(b))
                });
                let name = name.map_or_else(String::new, |m| m.name.clone());
                out.push(Pointed { name, is, rect: place, sense, cursor: self.host.ctx.cursor });
                break;
            }
        }
        self.host.set_on_demand(before);
        out
    }

    pub fn cursor(&self) -> Cursor {
        self.host.ctx.cursor
    }

    /// Moves to the target, then sends each event in its own frame.
    fn press(&mut self, target: &Target, events: &[Event]) -> Result<(), String> {
        let at = self.find(target)?;
        self.frame(&[Event::PointerMoved(at)]);
        for event in events {
            self.frame(std::slice::from_ref(event));
        }
        Ok(())
    }

    pub fn step(&mut self, step: &Step) -> Result<(), String> {
        use Event::{MiddleDown, MiddleUp, PointerDown, PointerUp, SecondaryDown};
        match step {
            Step::Hover(t) => self.press(t, &[])?,
            Step::Click(t) => self.press(t, &[PointerDown, PointerUp])?,
            Step::ModifiedClick(keys, t) => {
                let (mods, _) = parse_keys(&format!("{keys}+Enter"))?;
                self.press(
                    t,
                    &[Event::Modifiers(mods), PointerDown, PointerUp, Event::Modifiers(Modifiers::default())],
                )?;
            }
            Step::Panels(left, right) => {
                self.screen.ui.app.panels.drag_left(*left);
                self.screen.ui.app.panels.drag_right(*right);
            }
            Step::DoubleClick(t) => self.press(t, &[PointerDown, PointerUp, PointerDown, PointerUp])?,
            Step::RightClick(t) => self.press(t, &[SecondaryDown])?,
            Step::MiddleClick(t) => self.press(t, &[MiddleDown, MiddleUp])?,
            Step::MiddleDown(t) => self.press(t, &[MiddleDown])?,
            Step::MiddleUp => self.frame(&[MiddleUp]),
            Step::ClickIntoWindow(t) => self.press(t, &[Event::Focus(true), PointerDown, PointerUp])?,
            Step::Focus(focused) => self.frame(&[Event::Focus(*focused)]),
            Step::Covered(covered) => {
                self.host.ctx.covered = *covered;
                self.frame(&[]);
            }
            Step::Drag(from, to) => {
                self.step(&Step::Carry(from.clone(), to.clone()))?;
                self.wait(100);
                self.frame(&[PointerUp]);
            }
            Step::Release => self.frame(&[PointerUp]),
            Step::Carry(from, to) => {
                let (a, b) = (self.find(from)?, self.find(to)?);
                self.frame(&[Event::PointerMoved(a)]);
                self.frame(&[PointerDown]);
                for i in 1..=20 {
                    self.frame(&[Event::PointerMoved(a + (b - a) * (i as f32 / 20.0))]);
                }
            }
            Step::Wheel(notches) => self.frame(&[Event::Scroll(vec2(0.0, -notches * 100.0))]),
            Step::Back => self.frame(&[Event::Back]),
            Step::Forward => self.frame(&[Event::Forward]),
            Step::Resize(w, h) => {
                if *w == 0 || *h == 0 || *w > 8192 || *h > 8192 {
                    return Err("invalid viewport".into());
                }
                self.host.resize(*w, *h);
                self.size = (*w, *h);
            }
            Step::CtrlWheel(n) => {
                let m = Modifiers { ctrl: true, command: true, ..Default::default() };
                self.frame(&[Event::Modifiers(m), Event::Scroll(vec2(0.0, n * 100.0))]);
                self.frame(&[Event::Modifiers(Modifiers::default())]);
            }
            Step::Repeat(keys) => {
                let (modifiers, key) = parse_keys(keys)?;
                self.frame(&[Event::Modifiers(modifiers), Event::Repeat(key)]);
                self.frame(&[Event::Modifiers(Modifiers::default())]);
            }
            // Windows sends SC_KEYMENU on a bare Alt release.
            Step::Key(keys) if keys.eq_ignore_ascii_case("Alt") => {
                self.window_state().open_menu = true;
            }
            Step::Key(keys) => {
                let (modifiers, key) = parse_keys(keys)?;
                self.frame(&[Event::Modifiers(modifiers), Event::Key(key)]);
                self.frame(&[Event::Modifiers(Modifiers::default())]);
            }
            Step::Paste(text) => self.frame(&[Event::Paste(text.clone())]),
            Step::Compose(text) => self.frame(&[Event::Preedit(text.clone(), None)]),
            Step::Type(text) => self.frame(&[Event::Text(text.clone())]),
            Step::Wait(ms) => self.wait(*ms),
            Step::Picture(_) | Step::Strip(..) => {}
            Step::Film(every) => {
                self.film.as_mut().ok_or("no folder for the film")?.every = *every;
                return Ok(());
            }
            Step::Theme(name) => return self.theme(name),
            Step::Beat(nods) => {
                self.beat((*nods > 0.).then_some(*nods));
                return Ok(());
            }
            Step::Seek(ms) => {
                self.act(Action::Seek(*ms));
                return Ok(());
            }
            Step::Listened(from, to) => {
                self.screen.ear.as_mut().ok_or("no sound to listen to")?.listened(*from, *to);
                return Ok(());
            }
            Step::Input(hand) => {
                let mut events = Vec::new();
                events.extend(hand.at.map(|(x, y)| Event::PointerMoved(vec2(x, y))));
                events.extend(hand.down.then_some(PointerDown));
                events.extend(hand.up.then_some(PointerUp));
                events.extend((hand.wheel != 0.).then(|| Event::Scroll(vec2(0., -hand.wheel * 100.))));
                self.frame(&events);
                return Ok(());
            }
            Step::Point(t) => return self.press(t, &[]),
            Step::Tap(t) => return self.press(t, &[PointerDown, PointerUp]),
            Step::Frames(n) => {
                (0..*n).for_each(|_| self.frame(&[]));
                return Ok(());
            }
        }
        // Actions take effect after the frame, answers one frame later.
        self.wait(50);
        Ok(())
    }

    /// The graphics card and the library that drew the picture.
    pub fn drawn_by(&self) -> String {
        self.host.describe()
    }

    /// The picture row by row, four bytes for each pixel.
    pub fn pixels(&mut self) -> Vec<u8> {
        self.host.pixels()
    }

    pub fn png(&mut self) -> Result<Vec<u8>, String> {
        encode(&self.pixels(), self.size.0, self.size.1)
    }

    /// Draws the next frames and puts them side by side.
    pub fn strip(&mut self, of: &Strip) -> Result<Vec<u8>, String> {
        let [left, top, width, height] = of.crop.unwrap_or([0, 0, self.size.0, self.size.1]);
        let shrink = of.shrink.max(1);
        let (width, height) = (width.min(self.size.0 - left) / shrink, height.min(self.size.1 - top) / shrink);
        let columns = of.columns.max(1);
        let (across, down) = (columns * (width + 4), of.count.div_ceil(columns) * (height + 4));
        let mut all = vec![255; (across * down * 4) as usize];
        for n in 0..of.count {
            (0..if n == 0 { 1 } else { of.every.max(1) }).for_each(|_| self.frame(&[]));
            let shot = self.pixels();
            let at = |x: u32, y: u32| ((y * self.size.0 + x) * 4) as usize;
            for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
                let to = (((n / columns * (height + 4) + y) * across + n % columns * (width + 4) + x) * 4) as usize;
                for c in 0..4 {
                    let cells = (0..shrink).flat_map(|dy| (0..shrink).map(move |dx| (dx, dy)));
                    let sum: u32 = cells
                        .map(|(dx, dy)| u32::from(shot[at(left + x * shrink + dx, top + y * shrink + dy) + c]))
                        .sum();
                    all[to + c] = (sum / (shrink * shrink)) as u8;
                }
            }
        }
        encode(&all, across, down)
    }

    /// Where the elements with this name are after each of the next frames.
    pub fn places(&mut self, name: &str, frames: usize) -> Vec<Option<[f32; 4]>> {
        (0..frames)
            .map(|_| {
                self.frame(&[]);
                let mark = self.screen.ui.marks.iter().flatten().find(|m| m.name == name);
                mark.map(|m| [m.rect.min.x, m.rect.min.y, m.rect.width(), m.rect.height()])
            })
            .collect()
    }

    pub fn outcome(&self) -> Outcome {
        let numbers = |r: Rect| [r.min.x, r.min.y, r.width(), r.height()];
        let marks = self.screen.ui.marks.iter().flatten();
        Outcome {
            page: self.screen.miniplayer.clone().unwrap_or_else(|| self.app().page().route.path()),
            elements: marks
                .map(|m| Element { name: m.name.clone(), rect: numbers(m.rect), visible: numbers(m.visible) })
                .collect(),
            effects: self.effects().iter().map(|e| format!("{e:?}")).collect(),
        }
    }
}

fn encode(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

fn parse_keys(text: &str) -> Result<(Modifiers, Key), String> {
    let mut m = Modifiers::default();
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    for p in parts {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" => (m.ctrl, m.command) = (true, true),
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            other => return Err(format!("unknown modifier {other}")),
        }
    }
    let mut chars = key.chars();
    let key = match (key, chars.next(), chars.next()) {
        (_, Some(c), None) => Key::Char(c.to_ascii_lowercase()),
        ("Enter", ..) => Key::Enter,
        ("Escape", ..) => Key::Escape,
        ("Tab", ..) => Key::Tab,
        ("Space", ..) => Key::Space,
        ("Backspace", ..) => Key::Backspace,
        ("Delete", ..) => Key::Delete,
        ("Left", ..) => Key::Left,
        ("Right", ..) => Key::Right,
        ("Up", ..) => Key::Up,
        ("Down", ..) => Key::Down,
        ("Home", ..) => Key::Home,
        ("End", ..) => Key::End,
        ("PageUp", ..) => Key::PageUp,
        ("PageDown", ..) => Key::PageDown,
        (_, Some('F'), _) => Key::F(key[1..].parse().map_err(|_| format!("unknown key {key}"))?),
        _ => return Err(format!("unknown key {key}")),
    };
    Ok((m, key))
}

/// The fonts of the official client are read from the lab folder. They are never part of the repo.
pub fn fonts_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("GravifyLab/decomp/xpui/fonts");
    dir.is_dir().then_some(dir)
}

/// Whether something as wide as its words is `size` px wide. Without the fonts of the official client, as in CI, the
/// ones of the system decide that, and the words may be a fifth narrower or wider.
pub fn as_wide_as_words(width: f32, size: f32) -> bool {
    (width - size).abs() <= if fonts_dir().is_some() { 1.5 } else { size / 5. }
}

pub fn load_fonts(dir: &Path) -> Vec<Vec<u8>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).collect();
    files.retain(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("SpotifyMix") && name.ends_with(".woff2")
    });
    files.sort();
    files.iter().filter_map(|p| wuff::decompress_woff2(&std::fs::read(p).ok()?).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_draws_the_same_twice() {
        for page in ["/", "/playlist/x", "/album/x", "/artist/x", "/search/tea", "/user/mira", "/preferences"] {
            let setup = Setup { page: page.into(), width: 900, height: 600, ..Setup::default() };
            let [mut a, mut b] = [0, 1].map(|_| Lab::new(&setup).unwrap());
            assert_eq!(a.outcome(), b.outcome(), "{page}");
            assert!(a.png().unwrap() == b.png().unwrap(), "{page} differs");
        }
    }

    #[test]
    fn a_pause_and_a_place_in_the_song_stay_with_content() {
        let folder = tempfile::tempdir().unwrap();
        content::tests::write(folder.path());
        let content = Some(std::sync::Arc::new(content::Content::read(folder.path()).unwrap()));
        let mut lab = Lab::new(&Setup { content, ..Default::default() }).unwrap();
        lab.act(Action::Seek(50_000));
        lab.act(Action::TogglePlay);
        lab.wait(6000);
        assert!(!lab.app().player.is_playing.get());
        assert!((50_000..50_200).contains(&lab.app().player.position_ms(lab.host.ctx.time)));
    }

    #[test]
    fn elements_are_found_by_name_and_steps_are_read_from_json() {
        let mut lab = Lab::new(&Setup::default()).unwrap();
        assert_eq!(lab.find(&Target::Name("now-playing-bar".into())), Ok(vec2(720.0, 856.0)));
        assert!(lab.step(&Step::Click(Target::Name("nothing".into()))).is_err());
        let text = r#"[{"click":"main-view"},{"wheel":3},{"key":"ctrl+shift+Left"},{"hover":[5,6]},{"key":"F5"},{"beat":125}]"#;
        for step in serde_json::from_str::<Vec<Step>>(text).unwrap() {
            lab.step(&step).unwrap();
        }
    }

    #[test]
    fn an_input_is_one_frame_and_a_click_is_seen_in_the_next() {
        let mut lab = Lab::new(&Setup { page: "/album/x".into(), ..Setup::default() }).unwrap();
        let at = lab.find(&named("home-button")).unwrap();
        let text = format!(
            r#"[{{"input":{{"at":[{0},{1}]}}}},{{"input":{{"at":[{0},{1}],"down":true}}}},{{"input":{{"up":true}}}}]"#,
            at.x, at.y
        );
        let began = lab.host.ctx.time;
        for (i, step) in serde_json::from_str::<Vec<Step>>(&text).unwrap().iter().enumerate() {
            assert_ne!(lab.app().page().route, gravify_state::Route::Home, "before step {i}");
            lab.step(step).unwrap();
        }
        assert_eq!(lab.app().page().route, gravify_state::Route::Home);
        assert!((lab.host.ctx.time - began - 3. / 60.).abs() < 1e-6);
        assert!(lab.step(&Step::Listened(0., 1.)).is_err(), "there is no sound");
    }

    fn named(name: &str) -> Target {
        Target::Name(name.into())
    }

    #[test]
    fn a_volume_drag_that_waits_asks_for_the_frame_that_sends_it() {
        let mut lab = Lab::new(&Setup::default()).unwrap();
        let at = lab.find(&named("volume-slider")).unwrap();
        lab.frame(&[Event::PointerMoved(at)]);
        lab.frame(&[Event::PointerDown]);
        lab.wait(500);
        lab.frame(&[Event::PointerMoved(at + vec2(8.0, 0.0))]);
        lab.frame(&[Event::PointerMoved(at + vec2(16.0, 0.0))]);
        let early = lab.app().player.volume.get().unwrap();
        // A fast screen that draws only when it is asked to.
        while lab.host.ctx.wants_repaint()
            || lab.host.ctx.repaint_deadline().is_some_and(|t| t - lab.host.ctx.time < 0.03)
        {
            lab.host.step(&mut lab.screen, 0.004, &[]);
        }
        assert!(lab.app().player.volume.get().unwrap() > early);
    }

    #[test]
    fn the_title_of_a_local_file_is_plain_text() {
        use gravify_model::{PlaylistItemContent, Uri};
        let mut lab = Lab::new(&Setup::default()).unwrap();
        let mut report = fake::playing();
        let mut playing = gravify_state::player::Playing::clone(report.playing.as_ref().unwrap());
        if let PlaylistItemContent::Track(track) = &mut playing.item {
            track.uri = Uri::parse("spotify:local:a:b:c:100").unwrap();
        }
        report.playing = Some(std::sync::Arc::new(playing));
        lab.event(AppEvent::Player(Box::new(report)));
        lab.step(&Step::Hover(named("context-item-link"))).unwrap();
        assert_eq!(lab.host.ctx.cursor, gravify_ui::rust_glass::context::Cursor::Default);
    }

    #[test]
    fn opening_an_update_closes_the_profile_menu() {
        let mut lab = Lab::new(&Setup::default()).unwrap();
        let AppEvent::Answer(_, Ok(gravify_state::Answer::RecentSearches(cards))) = AppEvent::Answer(
            gravify_state::Query::RecentSearches,
            Ok(fake::answer(&gravify_state::Query::RecentSearches)),
        ) else {
            unreachable!()
        };
        let card = |i: usize| gravify_ui::shell::Update {
            item: gravify_model::EntityCard {
                uri: cards[i].uri.clone(),
                title: cards[i].title.clone(),
                kind: cards[i].kind,
                ..Default::default()
            },
            ..Default::default()
        };
        lab.screen.ui.local.shell.window.notifications = [card(1), card(2)].into();
        lab.step(&Step::Click(named("user-widget-link"))).unwrap();
        lab.step(&Step::Click(named("user-update"))).unwrap();
        assert_ne!(lab.app().page().route, gravify_state::Route::Home);
        assert!(lab.find(&named("user-widget-menu")).is_err());
    }

    #[test]
    fn a_profile_without_a_name_still_has_a_face() {
        let mut lab = Lab::new(&Setup::default()).unwrap();
        let account = gravify_state::Answer::Account(gravify_model::AccountProfile {
            uri: gravify_model::Uri::user("mira"),
            ..Default::default()
        });
        for event in [AppEvent::SignedOut, AppEvent::SignedIn] {
            lab.screen.ui.event(event, lab.host.ctx.time);
        }
        lab.frame(&[]);
        lab.event(AppEvent::Answer(gravify_state::Query::Account, Ok(account)));
        let at = lab.find(&named("user-widget-avatar")).unwrap();
        let pixels = lab.host.pixels();
        let red = |x: usize, y: usize| pixels[(y * lab.size.0 as usize + x) * 4];
        let edge = red(at.x as usize, at.y as usize - 18);
        let face = (0..24).flat_map(|y| (0..24).map(move |x| (x, y)));
        let face: Vec<u8> = face.map(|(x, y)| red(at.x as usize - 12 + x, at.y as usize - 12 + y)).collect();
        assert!(face.iter().any(|&p| p.abs_diff(edge) > 40));
    }

    #[test]
    fn arrows_skip_chapter_marks_that_are_not_drawn() {
        use gravify_model::{Episode, PlaylistItemContent, Uri};
        use gravify_state::{player::Playing, Answer, Chapter, Command, NowPlaying, PlayingKind, Query};
        let mut lab = Lab::new(&Setup::default()).unwrap();
        let uri = Uri::episode("story");
        let mut report = fake::playing();
        let d = report.duration_ms;
        report.playing = Some(std::sync::Arc::new(Playing {
            uid: "talk".into(),
            kind: PlayingKind::Audio,
            item: PlaylistItemContent::Episode(Box::new(Episode { uri: uri.clone(), ..Default::default() })),
        }));
        lab.screen.ui.event(AppEvent::Player(Box::new(report)), lab.host.ctx.time);
        lab.frame(&[]);
        let last = d / 2 + d / 200;
        let chapters = [0, d / 2, last].map(|start_ms| Chapter { title: "Part".into(), start_ms }).to_vec();
        let extra = NowPlaying { chapters, ..Default::default() };
        lab.event(AppEvent::Answer(Query::NowPlaying(uri), Ok(Answer::NowPlaying(Box::new(extra)))));
        assert!(lab.find(&named("chapter-marker#1")).is_ok() && lab.find(&named("chapter-marker#2")).is_err());
        lab.step(&Step::Click(Target::At(600.0, 876.0))).unwrap();
        for key in ["Tab", "Right", "Enter"] {
            lab.step(&Step::Key(key.into())).unwrap();
        }
        assert!(lab.effects().contains(&Effect::Player(Command::SeekTo(last))));
    }

    #[test]
    fn the_connect_bar_moves_the_focus_to_the_devices() {
        let mut lab = Lab::new(&Setup::default()).unwrap();
        let device = gravify_state::Device { name: "Kitchen".into(), active: true, ..Default::default() };
        lab.event(AppEvent::Devices([device].into()));
        lab.step(&Step::Click(named("connect-bar"))).unwrap();
        assert_eq!(lab.app().panels.right_panel.open(), Some(RightPanel::Devices));
        assert!(lab.host.ctx.has_focus(gravify_ui::rust_glass::Id::new("right")));
    }

    #[test]
    fn lyrics_and_full_screen_are_kept_apart() {
        let mut lab = Lab::new(&Setup::default()).unwrap();
        lab.screen.ui.local.cinema.open(true, false);
        lab.wait(600);
        lab.step(&Step::Click(named("fullscreen-mode-button"))).unwrap();
        let cinema = &lab.screen.ui.local.cinema;
        assert!(cinema.fullscreen() && cinema.lyrics());
        lab.step(&Step::Click(named("cinema-artwork"))).unwrap();
        let cinema = &lab.screen.ui.local.cinema;
        assert!(cinema.fullscreen() && !cinema.lyrics());
    }
}
