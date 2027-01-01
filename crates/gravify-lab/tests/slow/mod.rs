//! One long list on a server that is far away, refuses questions or cannot be reached. The list, the network and the time
//! are made up, so that what is counted does not depend on how busy the PC is. Used by tests and by examples.
#![allow(dead_code)]

use gravify_lab::fake;
use gravify_model::*;
use gravify_state::music::{Setting, Sort};
use gravify_state::{Action, Answer, App, Change, Command, Effect, Event as News, Failure, Query, Route, SavedPanels};
use gravify_ui::rust_glass::app::{App as Host, FrameInfo};
use gravify_ui::rust_glass::headless::Headless;
use gravify_ui::rust_glass::input::{Event, Key, Modifiers};
use gravify_ui::rust_glass::{vec2, Context, Rect};
use gravify_ui::Interface;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Seconds from one frame to the next.
pub const STEP: f64 = 1. / 20.;

/// Songs with such a number and above were saved after all others.
pub const LATER: usize = 1_000_000;

/// Such a number and above is the same song in the list once more.
pub const COPY: usize = 100_000_000;

pub fn address(song: usize) -> Uri {
    Uri::track(&format!("song{:018}", song % COPY))
}

/// Each song has a title of its own, and the order by title has nothing to do with the order in the list.
pub fn title(song: usize) -> String {
    format!("{:07}", song * 7919 % 9_999_991)
}

fn song(song: usize) -> Track {
    let song = song % COPY;
    let minutes = if song < LATER { 12_000_000 - song } else { 12_000_000 + song - LATER + 1 };
    let (days, minute) = (minutes / 1440, minutes % 1440);
    let day = format!("20{:02}-{:02}-{:02}", days / 336, days / 28 % 12 + 1, days % 28 + 1);
    Track {
        name: title(song).into(),
        added_at: Some(format!("{day}T{:02}:{:02}:00Z", minute / 60, minute % 60).into()),
        playable: true,
        ..fake::track(address(song), song)
    }
}

pub fn uid(song: usize) -> Arc<str> {
    format!("{song:016}").into()
}

/// What the server knows, and the way to it.
pub struct Server {
    pub list: Uri,
    /// The songs of the list in their own order.
    pub songs: Vec<usize>,
    pub version: usize,
    /// How long a question and its answer take together.
    pub trip: f64,
    /// Nothing comes through.
    pub away: bool,
    /// It takes changes, or refuses them.
    pub obeys: bool,
    /// What a question is answered with instead of the page that begins there.
    pub refuses: Box<dyn FnMut(usize) -> Option<Failure>>,
    /// Where the pages began that were asked for.
    pub asked: Vec<usize>,
}

impl Server {
    fn answer(&mut self, query: &Query) -> Result<Answer, Failure> {
        let (at, liked) = match query {
            Query::LikedSongs(at) => (*at, true),
            Query::Playlist(uri, at) if *uri == self.list => (*at, false),
            _ if self.away => return Err(Failure::Offline),
            _ => return Ok(fake::answer(query)),
        };
        self.asked.push(at);
        if self.away {
            return Err(Failure::Offline);
        }
        if let Some(failure) = (self.refuses)(at) {
            return Err(failure);
        }
        let page = self.songs.iter().skip(at).take(query.page());
        if liked {
            let items = page.map(|s| song(*s)).collect();
            let total = Some(self.songs.len() as u64);
            return Ok(Answer::Tracks(Page { items, offset: at as u64, limit: 100, total, next: None }));
        }
        let items = page.map(|s| PlaylistItem {
            uid: uid(*s),
            added_at: song(*s).added_at,
            added_by: None,
            content: PlaylistItemContent::Track(Box::new(song(*s))),
            mix: Default::default(),
        });
        let Answer::Playlist(any) = fake::answer(&Query::Playlist(Uri::playlist("small"), 0)) else { unreachable!() };
        Ok(Answer::Playlist(Box::new(Playlist {
            uri: self.list.clone(),
            items: items.collect(),
            total_count: self.songs.len() as u64,
            revision: Some(self.version.to_string().into()),
            ..*any
        })))
    }

    fn change(&mut self, change: &Change) -> Result<(), Failure> {
        if self.away || !self.obeys {
            return Err(if self.away { Failure::Offline } else { Failure::Other });
        }
        match change {
            Change::Save { uris, to: true } => {
                let next = self.songs.iter().max().map_or(LATER, |last| (last + 1).max(LATER));
                let new = (next..next + uris.len()).rev();
                self.songs.splice(0..0, new);
            }
            Change::Save { uris, to: false } => self.songs.retain(|s| !uris.contains(&address(*s))),
            Change::RemoveFromPlaylist { uids, .. } => self.songs.retain(|s| !uids.contains(&uid(*s))),
            _ => return Ok(()),
        }
        self.version += 1;
        Ok(())
    }

    /// The titles of all songs from A to Z.
    pub fn titles(&self) -> Vec<String> {
        let mut all: Vec<_> = self.songs.iter().map(|s| title(*s)).collect();
        all.sort();
        all
    }
}

struct Screen {
    ui: Interface,
    server: Server,
    /// What is on its way, and when it arrives.
    wire: Vec<(f64, News)>,
    todo: Vec<Effect>,
    done: Vec<Effect>,
}

impl Host for Screen {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let now = ctx.time;
        // A frame may run again before it is shown.
        self.ui.marks = Some(Vec::new());
        let (due, later): (Vec<_>, _) = std::mem::take(&mut self.wire).into_iter().partition(|(at, _)| *at <= now);
        self.wire = later;
        for (_, news) in due {
            let more = self.ui.event(news, now);
            self.todo.extend(more);
        }
        self.todo.extend(self.ui.frame(ctx).effects);
        for effect in std::mem::take(&mut self.todo) {
            let arrives = now + self.server.trip;
            match &effect {
                Effect::Fetch(query) => {
                    let answer = self.server.answer(query);
                    self.wire.push((arrives, News::Answer(query.clone(), answer)));
                }
                Effect::Change(change) => {
                    let result = self.server.change(change).map(|()| None);
                    self.wire.push((arrives, News::Changed(change.clone(), result)));
                }
                _ => {}
            }
            self.done.push(effect);
        }
    }
}

/// How long the rows were gone, in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gone {
    pub longest: f64,
    pub all: f64,
    pub times: usize,
}

/// The page of a list, and the server behind it.
pub struct Slow {
    host: Headless,
    screen: Screen,
    /// The longest frame since this was set to zero, on this PC. Orders are made on another thread and do not count.
    pub slowest: Duration,
}

impl Slow {
    /// Opens Liked Songs, or a playlist of the account.
    pub fn open(liked: bool, songs: usize, trip: f64) -> Self {
        let mut host = Headless::new(1280, 800, 1.).expect("a card");
        // Nobody looks at the pixels.
        host.set_on_demand(true);
        let list = if liked { Uri::liked_songs() } else { Uri::playlist("long") };
        let route = if liked { Route::LikedSongs } else { Route::Playlist("long".into()) };
        let mut app = App::new(1280, &SavedPanels::default());
        let mut todo = app.handle(News::SignedIn, 0.);
        todo.extend(app.handle(News::Player(Box::new(fake::playing())), 0.));
        todo.extend(app.act(Action::Go(route.into()), 0.));
        let server = Server {
            list,
            songs: (0..songs).collect(),
            version: 1,
            trip,
            away: false,
            obeys: true,
            refuses: Box::new(|_| None),
            asked: Vec::new(),
        };
        let ui = Interface::new(app);
        let mut all = Self {
            host,
            screen: Screen { ui, server, wire: Vec::new(), todo, done: Vec::new() },
            slowest: Duration::ZERO,
        };
        all.watch(3. * trip + 1.);
        all
    }

    /// The same by title, from A to Z, with every page loaded and scrolled down a bit.
    pub fn sorted(liked: bool, songs: usize, trip: f64) -> Self {
        let mut all = Self::open(liked, songs, trip);
        all.sort(Sort::Title);
        all.watch((songs as f64 / 400. + 2.) * (trip + STEP) + 1.);
        all.scroll(3000.);
        all.server().asked.clear();
        all
    }

    pub fn server(&mut self) -> &mut Server {
        &mut self.screen.server
    }

    pub fn app(&self) -> &App {
        &self.screen.ui.app
    }

    pub fn done(&self) -> &[Effect] {
        &self.screen.done
    }

    pub fn sort(&mut self, by: Sort) {
        self.act(Action::Music(Setting::Sort(by)));
    }

    pub fn act(&mut self, action: Action) {
        let more = self.screen.ui.app.act(action, self.host.ctx.time);
        self.screen.todo.extend(more);
    }

    pub fn tell(&mut self, news: News) {
        let more = self.screen.ui.event(news, self.host.ctx.time);
        self.screen.todo.extend(more);
    }

    pub fn frame(&mut self, events: &[Event]) {
        self.screen.ui.marks = Some(Vec::new());
        let start = Instant::now();
        self.host.step(&mut self.screen, STEP, events);
        self.slowest = self.slowest.max(start.elapsed());
        self.screen.ui.finish_jobs();
    }

    pub fn sees(&self, name: &str) -> bool {
        self.screen.ui.marks.iter().flatten().any(|m| m.name == name)
    }

    /// Lets time pass and looks at every frame.
    pub fn watch(&mut self, seconds: f64) -> Gone {
        let (mut gone, mut now) = (Gone::default(), 0.);
        for _ in 0..(seconds / STEP).ceil() as usize {
            self.frame(&[]);
            if self.sees("track-rows") {
                now = 0.;
                continue;
            }
            gone.times += usize::from(now == 0.);
            now += STEP;
            gone.all += STEP;
            gone.longest = gone.longest.max(now);
        }
        gone
    }

    pub fn scroll(&mut self, by: f32) {
        for _ in 0..(by / 100.) as usize {
            self.frame(&[Event::PointerMoved(vec2(700., 500.)), Event::ScrollPrecise(vec2(0., -100.))]);
        }
        self.watch(1.);
    }

    /// How far down the page is.
    pub fn top(&self) -> f32 {
        self.app().scroll_top
    }

    pub fn press(&mut self, name: &str, nth: usize, events: &[Event]) {
        let marks = self.screen.ui.marks.iter().flatten();
        let mut seen = marks.filter(|m| m.name == name && m.visible.is_positive()).skip(nth);
        let at = seen.next().unwrap_or_else(|| panic!("{name} is not on screen")).visible.center();
        self.frame(&[Event::PointerMoved(at)]);
        for event in events {
            self.frame(std::slice::from_ref(event));
        }
    }

    /// Where the `nth` thing of that name stands on screen.
    pub fn place(&self, name: &str, nth: usize) -> Rect {
        let marks = self.screen.ui.marks.iter().flatten();
        let mut seen = marks.filter(|m| m.name == name && m.visible.is_positive()).skip(nth);
        seen.next().unwrap_or_else(|| panic!("{name} is not on screen")).rect
    }

    pub fn shift_click(&mut self, name: &str, nth: usize) {
        let held = Modifiers { shift: true, ..Default::default() };
        self.press(name, nth, &[Event::Modifiers(held), Event::PointerDown, Event::PointerUp]);
        self.frame(&[Event::Modifiers(Modifiers::default())]);
    }

    pub fn click(&mut self, name: &str, nth: usize) {
        self.press(name, nth, &[Event::PointerDown, Event::PointerUp]);
    }

    pub fn key(&mut self, key: Key, command: bool) {
        let held = Modifiers { ctrl: command, command, ..Default::default() };
        self.frame(&[Event::Modifiers(held), Event::Key(key)]);
        self.frame(&[Event::Modifiers(Modifiers::default())]);
        // Whether more than one song may really go is asked first, see remove_many.rs.
        if matches!(self.app().dialog, Some(gravify_state::Dialog::Confirm(_) | gravify_state::Dialog::Cut { .. })) {
            self.act(Action::Confirmed);
            self.frame(&[]);
        }
    }

    /// Starts the row that is `nth` on screen. Returns the songs that play from then on, and the place of the first one.
    pub fn play(&mut self, nth: usize) -> (Vec<Uri>, usize) {
        let twice = [Event::PointerDown, Event::PointerUp, Event::PointerDown, Event::PointerUp];
        self.press("tracklist-row", nth, &twice);
        let last = self.done().iter().rev().find_map(|e| match e {
            Effect::Player(Command::PlayItems { items, start, .. }) => Some((items.to_vec(), *start)),
            _ => None,
        });
        last.expect("nothing plays")
    }

    /// Whether the last frames asked for a change that takes songs away.
    pub fn removes(&self) -> bool {
        self.done()
            .iter()
            .any(|e| matches!(e, Effect::Change(Change::RemoveFromPlaylist { .. } | Change::Save { to: false, .. })))
    }

    /// Goes to a place of the page at once, as with the bar at its edge.
    pub fn jump(&mut self, to: f32) {
        let at = vec2(700., 500.);
        self.frame(&[Event::PointerMoved(at), Event::ScrollPrecise(vec2(0., self.top() - to))]);
        self.frame(&[]);
        self.frame(&[]);
    }

    /// The song that was copied last.
    pub fn copied(&self) -> usize {
        let last = self.done().iter().rev().find_map(|e| match e {
            Effect::Copy(text) => text.rsplit("song").next()?.parse().ok(),
            _ => None,
        });
        last.expect("nothing was copied")
    }

    /// What the last change removed.
    pub fn removed(&self) -> Vec<Arc<str>> {
        let last = self.done().iter().rev().find_map(|e| match e {
            Effect::Change(Change::RemoveFromPlaylist { uids, .. }) => Some(uids.to_vec()),
            Effect::Change(Change::Save { uris, to: false }) => Some(uris.iter().map(|u| u.as_str().into()).collect()),
            _ => None,
        });
        last.expect("nothing was removed")
    }
}
