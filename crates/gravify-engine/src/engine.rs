//! Runs the core on a thread of its own, asks the network for it and tells the interface what happened.

use crate::connect::cluster::Remote;
use crate::connect::command::{self, Order};
use crate::connect::dealer::{Dealer, News};
use crate::connect::net::{Net, Refused};
use crate::connect::publish::Ours;
use crate::connect::{Connect, Link, Purpose, Side, Todo};
use crate::core::{Core, Input, Options, Output, Saved, Songs, ROWS};
use crate::deck::Deck;
use crate::plays::{self, Moment, Sender, Tracker};
use crate::queue::{From, Item};
use crate::session::Session;
use crate::together::{self, Act, Together};
use gravify_beat::Heard;
use gravify_model::{PlaylistItemContent, Track, TransitionRecipe, Uri};
use gravify_state::dialogs::{SleepTimer, TimerOptions};
use gravify_state::store::Hidden;
use gravify_state::{Command, DeviceRequest, Event, Queue, QueueRow, QueueSource};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many pages of an album or playlist are queued.
const PAGES: usize = 50;
/// How long closing waits for Spotify to hear that this device is gone.
const GOODBYE: Duration = Duration::from_secs(1);

pub type Answer<T> = Pin<Box<dyn Future<Output = Option<T>> + Send>>;

/// Where songs and their names come from. `None` stands for a request that failed.
pub trait Source: Send + Sync + 'static {
    fn resolve(&self, context: Uri) -> Answer<Songs>;
    fn page(&self, url: Arc<str>) -> Answer<Songs>;
    fn similar(&self, context: Uri, recent: Vec<Uri>) -> Answer<Vec<Uri>>;
    fn smart_shuffle_eligible(&self, _context: Uri) -> Answer<bool> {
        Box::pin(async { None })
    }
    fn suggestions(&self, _context: Uri, _skip: Vec<Uri>) -> Answer<Vec<Track>> {
        Box::pin(async { None })
    }
    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>>;
}

enum Message {
    Input(Box<Input>),
    /// Songs of several contexts, ready to be queued.
    Insert(Vec<Uri>, Option<Arc<str>>),
    Device(DeviceRequest),
    Private(bool),
    Share(bool),
    Jam(Option<Arc<gravify_model::jam::Session>>),
    /// The switch for the channel to the others in the Jam, and what comes through it.
    Together(bool),
    Channel(u64, gravify_together::Event),
    /// The song that goes on was told of by the program before.
    ToldBefore(Uri),
    News(News),
    Answered(Purpose, Result<Vec<u8>, Refused>),
    Look,
    Session(mpsc::Sender<Option<Session>>),
    Save(mpsc::Sender<Option<Saved>>),
    Stop,
}

/// Wakes the engine when the deck has something to say.
#[derive(Clone)]
pub struct Waker(mpsc::Sender<Message>);

impl Waker {
    pub fn wake(&self) {
        let _ = self.0.send(Message::Look);
    }

    #[cfg(test)]
    pub(crate) fn nobody() -> Self {
        Self(mpsc::channel().0)
    }

    pub(crate) fn input(&self, input: Input) {
        let _ = self.0.send(Message::Input(Box::new(input)));
    }

    pub(crate) fn together(&self, channel: u64, event: gravify_together::Event) {
        let _ = self.0.send(Message::Channel(channel, event));
    }
}

pub struct Engine {
    tx: mpsc::Sender<Message>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub(crate) ear: Option<Box<dyn Fn() -> f32 + Send>>,
    pub(crate) beat: Option<Beat>,
}

/// Asks for the beat, with the tempo if it is known, and tells what is heard now. `None`: nobody wants to know.
pub(crate) type Beat = Box<dyn Fn(Option<Option<f64>>) -> Option<Heard> + Send>;

impl Engine {
    /// The highest point of what was heard last, 0 to 1. 0 when this player cannot say. It is measured only while
    /// somebody asks.
    pub fn loudness(&self) -> f32 {
        self.ear.as_ref().map_or(0., |ear| ear())
    }

    /// What is heard, with the beat of it. It is looked for from then on, until this is called with `None` because nobody
    /// would nod to it. Inside is the tempo of the song, if it is known.
    pub fn beat(&self, asks: Option<Option<f64>>) -> Option<Heard> {
        self.beat.as_ref()?(asks)
    }

    /// `deck` is built on the engine's thread. `tell` is called there too and must not wait. Without `connect` other
    /// devices neither see this player nor are seen by it.
    pub fn start<D: Deck>(
        source: Arc<dyn Source>,
        tokio: tokio::runtime::Handle,
        deck: impl FnOnce(Waker) -> D + Send + 'static,
        connect: Option<Connect>,
        tell: impl Fn(Event) + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_with_plays(source, tokio, deck, connect, None, tell)
    }

    /// The same, and Spotify is told what was heard.
    pub fn start_with_plays<D: Deck>(
        source: Arc<dyn Source>,
        tokio: tokio::runtime::Handle,
        deck: impl FnOnce(Waker) -> D + Send + 'static,
        connect: Option<Connect>,
        plays: Option<plays::Setup>,
        tell: impl Fn(Event) + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_together(source, tokio, deck, connect, plays, None, tell)
    }

    /// The same, and in a Jam it can talk to the others who use gravify.
    pub fn start_together<D: Deck>(
        source: Arc<dyn Source>,
        tokio: tokio::runtime::Handle,
        deck: impl FnOnce(Waker) -> D + Send + 'static,
        connect: Option<Connect>,
        plays: Option<plays::Setup>,
        together: Option<together::Setup>,
        tell: impl Fn(Event) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let back = tx.clone();
        let thread = std::thread::Builder::new().name("engine".into()).spawn(move || {
            let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let seed = started.as_nanos() as u64;
            let deck = deck(Waker(back.clone()));
            let line = connect.map(|c| {
                let tx = back.clone();
                let news = move |news| drop(tx.send(Message::News(news)));
                let dealer = Dealer::start(&tokio, c.net.clone(), c.rhythm, news);
                Line { link: Link::new(c.me, format!("{seed:032x}")), net: c.net, dealer, shown: None, held: false }
            });
            let plays = plays.map(|p| Plays { tracker: Tracker::new(p.private), sender: Sender::new(p) });
            let together = together.map(|t| Together::new(t, tokio.clone(), Waker(back.clone())));
            let mut run = Run {
                core: Core::new(seed),
                deck,
                source,
                tokio,
                tx: back,
                tell,
                started_ms: started.as_millis() as u64,
                began: Instant::now(),
                looked: Instant::now(),
                revision: None,
                ours: Ours::default(),
                line,
                plays,
                together,
                timer: None,
            };
            run.until_stopped(&rx);
        })?;
        Ok(Self { tx, thread: Some(thread), ear: None, beat: None })
    }

    fn send(&self, input: Input) {
        let _ = self.tx.send(Message::Input(Box::new(input)));
    }

    pub fn command(&self, command: Command) {
        self.send(Input::Command(command));
    }

    /// What the device picker asks for one of the devices, other than playing on it.
    pub fn device(&self, request: DeviceRequest) {
        let _ = self.tx.send(Message::Device(request));
    }

    pub fn options(&self, options: Options) {
        self.send(Input::Options(options));
    }

    /// Explicit songs are passed over while the account has them turned off.
    pub fn allow_explicit(&self, allowed: bool) {
        self.send(Input::Explicit(allowed));
    }

    /// Hidden songs and artists are passed over.
    pub fn hidden(&self, hidden: Hidden) {
        self.send(Input::Hidden(Box::new(hidden)));
    }

    /// There are other songs on this PC than before.
    pub fn local_files_changed(&self) {
        self.send(Input::LocalFiles);
    }

    /// Key & tempo adjustments for local playback.
    pub fn key_tempo(&self, enabled: bool, store: gravify_model::key_tempo::KeyTempoStore) {
        self.send(Input::KeyTempo { enabled, store: Box::new(store) });
    }

    pub fn update_mix(&self, playlist: Uri, mixed: bool, transitions: HashMap<(Uri, Uri), TransitionRecipe>) {
        self.send(Input::UpdateMix { playlist, mixed, transitions });
    }

    /// Another transition for one pair of that playlist, or none.
    pub fn next_transition(&self, playlist: Uri, pair: (Uri, Uri), recipe: Option<TransitionRecipe>) {
        self.send(Input::NextTransition { playlist, pair, recipe: recipe.map(Box::new) });
    }

    /// The other devices of the account are told that this one is in a private session.
    pub fn private_session(&self, on: bool) {
        let _ = self.tx.send(Message::Private(on));
    }

    /// Whether friends may see what is heard here.
    pub fn share_activity(&self, on: bool) {
        let _ = self.tx.send(Message::Share(on));
    }

    /// The Jam this device is in. Commands may have to go there.
    pub fn jam(&self, session: Option<Arc<gravify_model::jam::Session>>) {
        let _ = self.tx.send(Message::Jam(session));
    }

    /// Whether the host's key, tempo and local files are shared with the others in the Jam.
    pub fn together(&self, on: bool) {
        let _ = self.tx.send(Message::Together(on));
    }

    pub fn sleep_timer(&self, timer: SleepTimer) {
        self.send(Input::Sleep(timer));
    }

    /// Puts back what played in the last session, paused.
    pub fn restore(&self, saved: Saved) {
        self.send(Input::Restore(saved));
    }

    /// Goes on with what the program before this one has played a moment ago.
    pub fn resume(&self, session: Session) {
        if session.told {
            let _ = self.tx.send(Message::ToldBefore(session.song.item.clone()));
        }
        self.send(Input::Resume(Box::new(session)));
    }

    /// What [`Self::resume`] needs. The program has to end after this.
    pub fn session(&self) -> Option<Session> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Message::Session(tx)).ok()?;
        rx.recv_timeout(Duration::from_secs(1)).ok()?
    }

    /// What to restore next time.
    pub fn saved(&self) -> Option<Saved> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Message::Save(tx)).ok()?;
        rx.recv_timeout(Duration::from_secs(1)).ok()?
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Run<D, T> {
    core: Core,
    deck: D,
    source: Arc<dyn Source>,
    tokio: tokio::runtime::Handle,
    tx: mpsc::Sender<Message>,
    tell: T,
    started_ms: u64,
    began: Instant,
    looked: Instant,
    /// The state of the queue that `ours` was made from.
    revision: Option<u64>,
    /// Our own player as it was told last, also while another device is shown.
    ours: Ours,
    line: Option<Line>,
    plays: Option<Plays>,
    together: Option<Together>,
    timer: Option<TimerOptions>,
}

struct Plays {
    tracker: Tracker,
    sender: Sender,
}

/// The connection to the other devices.
struct Line {
    link: Link,
    net: Arc<dyn Net>,
    dealer: Dealer,
    /// The queue of the other device as it was told last. Set while one is shown.
    shown: Option<Queue>,
    /// The other device has gone and its song is still on the way to our player. Until then it stays on show.
    held: bool,
}

impl<D: Deck, T: Fn(Event)> Run<D, T> {
    fn until_stopped(&mut self, rx: &mpsc::Receiver<Message>) {
        self.look();
        let now = self.now_ms();
        let todo = self.line.as_mut().map(|l| l.link.tick(now));
        self.carry_out(todo);
        loop {
            // The deck reports what changes. The slow look in between corrects the clock of the interface.
            let mut wait = if self.core.is_playing() { 1.0 } else { 3600.0 };
            if let Some(at) = self.core.wakes_at() {
                wait = (at - self.began.elapsed().as_secs_f64()).clamp(0.0, wait);
            }
            if let Some(at) = self.together.as_ref().and_then(Together::due) {
                wait = (at - self.began.elapsed().as_secs_f64()).clamp(0.0, wait);
            }
            let mut wait = Duration::from_secs_f64(wait);
            if let Some(due) = self.line.as_ref().and_then(|l| l.link.due()) {
                wait = wait.min(Duration::from_millis(due.saturating_sub(self.now_ms())));
            }
            match rx.recv_timeout(wait) {
                Ok(Message::Input(input)) => self.take(*input),
                Ok(Message::Insert(uris, before)) => {
                    let items = uris.into();
                    self.take(Input::Command(Command::InsertIntoQueue { items, before }));
                }
                Ok(Message::News(news)) => {
                    let online = matches!(news, News::Online(_));
                    if online {
                        gravify_log::note!("connect", "the line is there");
                    }
                    let now = self.now_ms();
                    let todo = self.line.as_mut().map(|l| l.link.news(news, now));
                    self.carry_out(todo);
                    if online {
                        if let Some(together) = &self.together {
                            together.woke();
                        }
                        self.flush_plays();
                        self.core.asks_again();
                        self.look();
                    }
                }
                Ok(Message::Answered(purpose, answer)) => {
                    let now = self.now_ms();
                    let todo = self.line.as_mut().map(|l| l.link.answered(purpose, answer, now));
                    self.carry_out(todo);
                }
                Ok(Message::Device(request)) => {
                    let todo = self.line.as_ref().map(|l| l.link.device(&request));
                    self.carry_out(todo);
                }
                Ok(Message::Private(on)) => {
                    let now = self.now_ms();
                    if let Some(line) = &mut self.line {
                        line.link.private_session(on, now);
                    }
                    if let Some(plays) = &mut self.plays {
                        plays.sender.set_private(on);
                        plays.tracker.set_private(on);
                    }
                    self.observe_plays();
                    self.flush_plays();
                }
                Ok(Message::ToldBefore(song)) => {
                    if let Some(plays) = &mut self.plays {
                        plays.tracker.told_before(song);
                    }
                }
                Ok(Message::Share(on)) => {
                    if let Some(plays) = &self.plays {
                        plays.sender.set_share(on);
                    }
                }
                Ok(Message::Jam(session)) => {
                    if let Some(together) = &mut self.together {
                        together.jam(session.clone());
                    }
                    if let Some(line) = &mut self.line {
                        line.link.jam(session);
                    }
                    self.compare();
                }
                Ok(Message::Together(on)) => {
                    if let Some(together) = &mut self.together {
                        together.allow(on);
                    }
                    self.compare();
                }
                Ok(Message::Channel(channel, event)) => {
                    let now = self.began.elapsed().as_secs_f64();
                    if let Some(together) = &mut self.together {
                        together.event(channel, event, now);
                    }
                    self.compare();
                }
                Ok(Message::Look) => self.look(),
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Message::Session(to)) => {
                    self.observe_plays();
                    let told = self.plays.as_mut().is_some_and(|p| p.tracker.hand_on());
                    let _ = to.send(self.core.session().map(|s| Session { told, ..s }));
                }
                Ok(Message::Save(to)) => {
                    let _ = to.send(self.core.saved());
                }
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => {
                    self.deck.pause();
                    self.say_goodbye();
                    return;
                }
            }
            let now = self.now_ms();
            if self.line.as_ref().and_then(|l| l.link.due()).is_some_and(|due| due <= now) {
                let todo = self.line.as_mut().map(|l| l.link.tick(now));
                self.carry_out(todo);
            }
            let now = self.began.elapsed().as_secs_f64();
            if self.together.as_ref().and_then(Together::due).is_some_and(|at| at <= now) {
                self.compare();
            }
            let due = self.core.wakes_at().is_some_and(|at| at <= self.began.elapsed().as_secs_f64());
            if due || (self.core.is_playing() && self.looked.elapsed() >= Duration::from_secs(1)) {
                self.look();
            }
        }
    }

    /// Looks whether the others in the Jam have to hear of our player, or it of them.
    fn compare(&mut self) {
        let Some(together) = self.together.as_mut().filter(|t| !t.is_idle(&self.core)) else { return };
        let elsewhere = self.line.as_ref().is_some_and(|l| l.link.remote().is_some());
        let state = self.deck.state();
        let acts = together.look(self.began.elapsed().as_secs_f64(), &self.core, &state, elsewhere);
        for act in acts {
            match act {
                Act::Tune(foreign) => self.do_here(Input::Foreign(foreign)),
                Act::Nudge(by) => self.do_here(Input::Nudge(by)),
                Act::Seek(ms) => self.do_here(Input::Command(Command::SeekTo(ms))),
                Act::GoOn(ms) => self.do_here(Input::GoOn(ms)),
                Act::StandIn(song, ms, then) => self.do_here(Input::StandIn { song, at_ms: ms, then }),
                Act::Tell(shown) => (self.tell)(Event::Together(shown)),
            }
        }
    }

    /// The user or Spotify does something to our player that the channel has no say in.
    fn moves(&mut self) {
        let now = self.began.elapsed().as_secs_f64();
        if let Some(together) = &mut self.together {
            together.moved(now);
        }
    }

    fn now_ms(&self) -> u64 {
        self.started_ms + self.began.elapsed().as_millis() as u64
    }

    /// Looks whether a song was left that Spotify has to hear about.
    fn observe_plays(&mut self) {
        let Some(plays) = &mut self.plays else { return };
        let mono_ms = self.began.elapsed().as_millis() as u64;
        let link = self.line.as_ref().map(|l| &l.link);
        let (reason_start, reason_end) = self.core.play_reasons();
        let (queue, deck) = (&self.core.queue, self.core.deck());
        let current = queue.current();
        let moment = Moment {
            track: current.map(|i| &i.uri),
            uid: current.map_or("", |i| &i.uid),
            starts: deck.starts,
            ends: deck.ends,
            context: queue.context(),
            context_index: queue.context_index(),
            source: current.map_or(QueueSource::Context, source_of),
            audible: self.core.is_audible(),
            position_ms: deck.position_ms,
            duration_ms: self.ours.report.duration_ms,
            speed: deck.speed,
            shuffle: queue.shuffle(),
            repeat: queue.repeat(),
            reason_start,
            reason_end,
            session_id: link.map_or("", |l| l.session_id()),
            playback_id: link.map(|l| l.playback_id()),
            elsewhere: link.is_some_and(|l| l.remote().is_some()),
            mono_ms,
            wall_ms: std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis() as u64),
        };
        if let Some(play) = plays.tracker.observe(&moment) {
            plays.sender.add(play, std::mem::take(&mut plays.tracker.too_short), mono_ms);
            self.flush_plays();
        }
    }

    fn flush_plays(&self) {
        let Some(sender) = self.plays.as_ref().map(|p| p.sender.clone()) else { return };
        let now = self.began.elapsed().as_millis() as u64;
        self.tokio.spawn(async move { sender.flush(now).await });
    }

    fn look(&mut self) {
        self.looked = Instant::now();
        let state = self.deck.state();
        self.do_here(Input::Deck(state));
        self.compare();
    }

    /// Commands go to the device that plays, everything else is for our own player.
    fn take(&mut self, input: Input) {
        let command = match input {
            Input::Command(Command::InsertIntoQueue { items, before }) if items.iter().any(is_list) => {
                self.unfold(items, before);
                return;
            }
            Input::Command(Command::AddToQueue(items)) if items.iter().any(is_list) => {
                self.unfold(items, None);
                return;
            }
            Input::Command(command) => command,
            other => {
                let tunes = matches!(other, Input::KeyTempo { .. } | Input::Options(_));
                self.do_here(other);
                if tunes {
                    self.compare();
                }
                return;
            }
        };
        if !matches!(command, Command::SetVolume(_)) {
            gravify_log::note!("asked", "{}", crate::said::command(&command));
        }
        let now = self.now_ms();
        let side = match &mut self.line {
            Some(line) => line.link.command(command, now),
            None => Side::Here(command),
        };
        match side {
            Side::Here(command) => {
                self.moves();
                self.do_here(Input::Command(command));
                self.compare();
            }
            Side::There(todo) => self.carry_out(Some(todo)),
            Side::Nowhere => {
                gravify_log::note!("asked", "nothing plays that could do it");
                (self.tell)(Event::PlayerFailed)
            }
        }
    }

    fn do_here(&mut self, input: Input) {
        if !self.handle(input) {
            (self.tell)(Event::PlayerFailed);
        }
    }

    /// Gives our player something to do and tells what came of it. The answer is false when it could not do it.
    fn handle(&mut self, input: Input) -> bool {
        let names = matches!(input, Input::Names { .. } | Input::Watch(_));
        let mut done = true;
        let mut todo = Vec::new();
        self.core.tick(self.began.elapsed().as_secs_f64(), &mut self.deck);
        for output in self.core.handle(input, &mut self.deck) {
            match output {
                Output::Failed => done = false,
                Output::Taken => {
                    let now = self.now_ms();
                    if let Some(line) = &mut self.line {
                        line.link.claim(now, &mut todo);
                    }
                }
                other => self.ask(other),
            }
        }
        let state = self.deck.state();
        self.core.clock(&state);
        if self.tell_ours() {
            let now = self.now_ms();
            todo.extend(self.line.as_mut().map(|l| l.link.publish(self.ours.clone(), now)).into_iter().flatten());
        }
        self.observe_plays();
        self.carry_out(Some(todo));
        // The names of the other device's songs come the same way as ours.
        if names && self.line.as_ref().is_some_and(|l| l.shown.is_some()) {
            self.tell_theirs();
        }
        done
    }

    fn carry_out(&mut self, todo: Option<Vec<Todo>>) {
        for todo in todo.into_iter().flatten() {
            let Some(line) = &mut self.line else { return };
            match todo {
                Todo::Send(purpose, call) => {
                    let (net, tx) = (line.net.clone(), self.tx.clone());
                    self.tokio.spawn(async move {
                        let answer = net.send(call).await;
                        let _ = tx.send(Message::Answered(purpose, answer));
                    });
                }
                Todo::Reply(key, ok) => line.dealer.reply(&key, ok),
                Todo::Order(key, order) => {
                    let ok = line.link.accepts(&order) && self.obey(order);
                    if let (Some(key), Some(line)) = (key, &self.line) {
                        line.dealer.reply(&key, ok);
                    }
                    self.compare();
                }
                Todo::Here(command) => self.do_here(Input::Command(command)),
                Todo::Yield => {
                    gravify_log::note!("connect", "another device plays now");
                    self.handle(Input::Command(Command::Pause));
                }
                Todo::Remote => self.show_player(),
                Todo::Left(remote) => self.go_on(&remote),
                Todo::Last(remote) => {
                    // Our own last session comes first.
                    if let Some(h) = remote.handover().filter(|_| self.core.saved().is_none() && !self.core.wants()) {
                        self.handle(Input::Rest(Box::new(h)));
                    }
                }
                Todo::Tell(event) => (self.tell)(event),
            }
        }
    }

    /// Does what another device asks of our player.
    fn obey(&mut self, mut order: Order) -> bool {
        // A finger on the volume of a phone sends many of these.
        if !matches!(order, Order::Command(Command::SetVolume(_))) {
            gravify_log::note!("connect", "another device asks: {}", crate::said::order(&order));
            self.core.did();
            self.moves();
            if let Order::Take(handover) = &mut order {
                // Spotify counts the place at the normal speed.
                let place = |song: &Uri| self.together.as_ref()?.place(song, self.began.elapsed().as_secs_f64());
                if let Some(ms) = self.core.aim(handover).filter(|_| !handover.anew).and_then(place) {
                    handover.position_ms = ms;
                }
            }
            let ok = self.carry(order);
            let did = self.core.did().unwrap_or("is left alone");
            gravify_log::note!("connect", "the sound {did}{}", if ok { "" } else { ", and it could not be done" });
            return ok;
        }
        self.carry(order)
    }

    fn carry(&mut self, order: Order) -> bool {
        match order {
            Order::Command(Command::Resume) => {
                let ok = self.handle(Input::Command(Command::Resume));
                let now = self.now_ms();
                let mut todo = Vec::new();
                if let Some(line) = self.line.as_mut().filter(|_| self.core.queue.current().is_some()) {
                    line.link.claim(now, &mut todo);
                }
                self.carry_out(Some(todo));
                ok && self.core.queue.current().is_some()
            }
            Order::Command(command) => self.handle(Input::Command(command)),
            Order::Take(handover) => self.handle(Input::Take(handover)),
            Order::AddAttributed(item) => self.handle(Input::AddAttributed(item)),
            Order::Coming(rows) => self.handle(Input::Coming(rows)),
            Order::Renew { context, songs } => self.handle(Input::Renew { context, songs }),
            Order::Jump { uid, uri } => self.handle(Input::Jump { uid, uri }),
            options => {
                let commands = command::set(&options, self.core.queue.repeat());
                commands.into_iter().all(|c| self.handle(Input::Command(c)))
            }
        }
    }

    /// The song of a device that has gone stays, paused, and plays on here when the user wants it.
    fn go_on(&mut self, remote: &Remote) {
        let Some(handover) = remote.handover() else { return self.show_player() };
        let Some(line) = &mut self.line else { return };
        line.held = true;
        let names = |uri: &Uri| self.core.name(uri);
        (self.tell)(Event::Player(Box::new(remote.report(0, &names))));
        // First the song that rests: without one our own player would be shown at once.
        self.handle(Input::Rest(Box::new(handover)));
        self.handle(Input::Watch(Vec::new()));
    }

    /// Another device began to play, changed something, or left the stage to ours.
    fn show_player(&mut self) {
        let Some(line) = &mut self.line else { return };
        line.held = false;
        let Some(remote) = line.link.remote() else {
            line.shown = None;
            self.core.forget_report();
            self.handle(Input::Watch(Vec::new()));
            (self.tell)(Event::Queue(self.ours.queue.clone()));
            return;
        };
        let nameless = remote.nameless().cloned().collect();
        line.shown.get_or_insert_default();
        self.handle(Input::Watch(nameless));
    }

    fn tell_theirs(&mut self) {
        let now = self.now_ms();
        let Some(line) = &mut self.line else { return };
        let Some(remote) = line.link.remote() else { return };
        let song = remote.player.track.as_ref();
        if song.is_some_and(|s| !s.is_named() && self.core.is_asked(&s.uri)) {
            // It is shown together with its name.
            return;
        }
        let names = |uri: &Uri| self.core.name(uri);
        let report = remote.report(line.link.server_ms(now), &names);
        let queue = remote.queue(&names);
        (self.tell)(Event::Player(Box::new(report)));
        if line.shown.as_ref() != Some(&queue) {
            (self.tell)(Event::Queue(queue.clone()));
            line.shown = Some(queue);
        }
    }

    fn say_goodbye(&mut self) {
        let now = self.began.elapsed().as_millis() as u64;
        let last = self.plays.as_mut().map(|plays| {
            if let Some(play) = plays.tracker.leave("endplay", now) {
                plays.sender.add(play, std::mem::take(&mut plays.tracker.too_short), now);
            }
            plays.sender.clone()
        });
        let channel = self.together.as_mut().and_then(Together::end);
        let together = async {
            let mut channel = channel;
            while let Some(shared) = channel.take() {
                match Arc::try_unwrap(shared) {
                    Ok(channel) => channel.close().await,
                    // Somebody still sends, and hears soon that it is over.
                    Err(shared) => {
                        channel = Some(shared);
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
            }
        };
        let calls = self.line.as_mut().map(|l| (l.link.leave(), l.net.clone()));
        // Side by side, so that neither uses up the time of the other.
        let plays = async {
            if let Some(sender) = last {
                sender.flush(now).await;
            }
        };
        let connect = async {
            if let Some((calls, net)) = calls {
                for call in calls {
                    let _ = net.send(call).await;
                }
            }
        };
        let both = async { tokio::time::timeout(GOODBYE, futures_util::future::join3(plays, connect, together)).await };
        let _ = self.tokio.block_on(both);
        if let Some(together) = &self.together {
            together.forget_files();
        }
    }

    /// Tells the interface what is new about our player, unless another device is shown. Answers whether anything is.
    fn tell_ours(&mut self) -> bool {
        if let Some(line) = self.line.as_mut().filter(|l| l.held && !self.core.rests() && !self.core.is_unnamed()) {
            (line.held, line.shown) = (false, None);
            self.core.forget_report();
            self.revision = None;
        }
        let shown = self.line.as_ref().is_none_or(|l| l.link.remote().is_none() && !l.held);
        let report = self.core.report(self.began.elapsed().as_secs_f64());
        let queue = self.new_rows();
        let context_index = self.core.queue.context_index();
        let starts = self.core.deck().starts;
        let meta_changed = self.ours.context_index != context_index || self.ours.starts != starts;
        let new = report.is_some() || queue.is_some() || meta_changed;
        self.ours.context_index = context_index;
        self.ours.starts = starts;
        if let Some(report) = report {
            self.ours.at_ms = self.now_ms();
            if shown {
                (self.tell)(Event::Player(Box::new(report.clone())));
            }
            self.ours.report = report;
        }
        if let Some(queue) = queue {
            if shown {
                (self.tell)(Event::Queue(queue.clone()));
            }
            self.ours.queue = queue;
        }
        // The timer is for our player only.
        let timer = self.core.timer().filter(|_| shown);
        if timer != self.timer {
            self.timer = timer;
            (self.tell)(Event::TimerOptions(timer));
        }
        new
    }
    /// Albums and playlists are queued song by song.
    fn unfold(&self, items: Arc<[Uri]>, before: Option<Arc<str>>) {
        let (source, tx) = (self.source.clone(), self.tx.clone());
        self.tokio.spawn(async move {
            let mut songs = Vec::new();
            for item in items.iter() {
                if is_list(item) {
                    let mut found = source.resolve(item.clone()).await.unwrap_or_default();
                    for _ in 0..PAGES {
                        if found.more.is_empty() {
                            break;
                        }
                        let Some(page) = source.page(found.more.remove(0)).await else { break };
                        found.add(page);
                    }
                    songs.extend(found.songs.into_iter().map(|(uri, _)| uri));
                } else {
                    songs.push(item.clone());
                }
            }
            songs.retain(|uri| !is_list(uri));
            let _ = tx.send(Message::Insert(songs, before));
        });
    }

    fn ask(&self, output: Output) {
        let (source, tx) = (&self.source, self.tx.clone());
        let send = move |input| {
            let _ = tx.send(Message::Input(Box::new(input)));
        };
        match output {
            Output::Resolve { ticket, uri } => {
                let answer = source.resolve(uri);
                self.tokio
                    .spawn(async move { send(Input::Context { ticket, answer: came("the list", answer.await) }) });
            }
            Output::Page { ticket, url } => {
                let answer = source.page(url);
                self.tokio.spawn(async move {
                    send(Input::Page { ticket, answer: came("the rest of the list", answer.await) })
                });
            }
            Output::Eligibility { ticket, context } => {
                let answer = source.smart_shuffle_eligible(context);
                self.tokio
                    .spawn(async move { send(Input::Eligibility { ticket, enabled: answer.await.unwrap_or(false) }) });
            }
            Output::Suggestions { ticket, context, skip } => {
                let answer = source.suggestions(context, skip);
                self.tokio.spawn(async move { send(Input::Suggestions { ticket, answer: answer.await }) });
            }
            Output::Similar { ticket, context, recent } => {
                let answer = source.similar(context, recent);
                self.tokio.spawn(async move { send(Input::Similar { ticket, answer: answer.await }) });
            }
            Output::Names(asked) => {
                let answer = source.names(asked.clone());
                self.tokio.spawn(async move {
                    send(Input::Names { asked, answer: came("the names of songs", answer.await) })
                });
            }
            Output::Refused => (self.tell)(Event::PlayerRefused),
            Output::Mute => (self.tell)(Event::PlayerMute),
            Output::Rests { seconds, again } => {
                gravify_log::note!("queue", "no more songs for {seconds} s, tries again by itself: {again}");
                (self.tell)(Event::PlayerRests { seconds, again });
            }
            Output::Failed | Output::Taken => {}
        }
    }

    /// The queue, if it is not the one that was told last.
    fn new_rows(&mut self) -> Option<Queue> {
        let revision = self.core.revision();
        if self.revision == Some(revision) {
            return None;
        }
        let first = self.revision.replace(revision).is_none();
        let row = |item: &Item| QueueRow {
            queued_by: item.queued_by.clone(),
            uid: item.uid.clone(),
            item: self.core.name_or_blank(&item.uri),
            source: source_of(item),
        };
        let q = &self.core.queue;
        let mut upcoming: Vec<QueueRow> = q.queued().chain(q.later().take(ROWS)).map(row).collect();
        let mut history: Vec<QueueRow> = q.history().iter().rev().take(ROWS).map(row).collect();
        // Rows that did not change keep their memory, so that the interface sees at once that nothing happened.
        let old = &self.ours.queue;
        let same = |old: Option<&Arc<[QueueRow]>>, new: &mut Vec<QueueRow>| match old {
            Some(old) if old[..] == new[..] => old.clone(),
            _ => std::mem::take(new).into(),
        };
        let queue = Queue {
            current_source: q.current().map_or(QueueSource::Context, source_of),
            upcoming: same(Some(&old.upcoming), &mut upcoming),
            history: Some(same(old.history.as_ref(), &mut history)),
        };
        let history = matches!((&old.history, &queue.history), (Some(a), Some(b)) if Arc::ptr_eq(a, b));
        let changed =
            old.current_source != queue.current_source || !Arc::ptr_eq(&old.upcoming, &queue.upcoming) || !history;
        (first || changed).then_some(queue)
    }
}

fn source_of(item: &Item) -> QueueSource {
    match item.from {
        From::Queue => QueueSource::User,
        From::Context => QueueSource::Context,
        From::Suggestion => QueueSource::Suggestion,
        From::Autoplay => QueueSource::Autoplay,
    }
}

pub(crate) fn is_list(uri: &Uri) -> bool {
    use gravify_model::UriKind::*;
    !matches!(uri.kind(), Track | Episode | Chapter | Local)
}

/// Writes down that something did not come. The answer itself says who hears what.
fn came<T>(what: &str, answer: Option<T>) -> Option<T> {
    if answer.is_none() {
        gravify_log::note!("queue", "{what} did not come");
    }
    answer
}
