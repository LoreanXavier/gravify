//! Two of our own players share playback through Spotify for a few seconds, without sound. Prints steps and times only.
//!
//! One is the real engine, the other only keeps time. Needs `GRAVIFY_LAB_SESSION` (the login) and `GRAVIFY_LAB_ROOT`
//! (where files may be written). Nothing is started while a device plays that is not ours, and before every command
//! it is checked that one of the two is the device that plays.
//!
//! With the argument `private` nothing is played: a device signs on, begins and ends a private session and signs off.

use gravify_api::{
    HttpMethod, LiveConfig, LiveTransport, SessionConfig, SessionManager, SpotifyClient, LAB_MUTEX_NAME,
};
use gravify_engine::connect::cluster::Cluster;
use gravify_engine::connect::dealer::{Dealer, News, Rhythm};
use gravify_engine::connect::net::{Call, LiveNet, Net, Reply};
use gravify_engine::connect::publish::{Reason, Statement};
use gravify_engine::connect::{publish, Connect};
use gravify_engine::deck::{Deck, DeckState};
use gravify_engine::engine::Waker;
use gravify_engine::queue::Item;
use gravify_engine::{ApiSource, Engine, Setup};
use gravify_model::{PlaylistItemContent, Uri};
use gravify_state::{Command, Device, Event, Queue, QueueSource, Repeat, Report, StartAt};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// A public album.
const ALBUM: &str = "2noRn2Aes5aoNVsU6iWThc";

struct Silent {
    state: DeckState,
    since: Instant,
    waker: Waker,
}

impl Silent {
    fn change(&mut self, change: impl FnOnce(&mut DeckState)) {
        if self.state.playing {
            self.state.position_ms += self.since.elapsed().as_millis() as u64;
        }
        self.since = Instant::now();
        change(&mut self.state);
        self.waker.wake();
    }
}

impl Deck for Silent {
    fn load(&mut self, item: &Item, _: Option<&PlaylistItemContent>, at_ms: u64, play: bool) {
        self.change(|s| {
            s.starts += 1;
            (s.uri, s.playing, s.position_ms, s.duration_ms) = (Some(item.uri.clone()), play, at_ms, 200_000);
        });
    }
    fn follow(&mut self, _: Option<(&Item, Option<&PlaylistItemContent>)>) {}
    fn play(&mut self) {
        self.change(|s| s.playing = true);
    }
    fn pause(&mut self) {
        self.change(|s| s.playing = false);
    }
    fn seek(&mut self, ms: u64) {
        self.change(|s| s.position_ms = ms);
    }
    fn set_volume(&mut self, volume: f32) {
        self.change(|s| s.volume = volume);
    }
    fn set_speed(&mut self, speed: f32) {
        self.change(|s| s.speed = speed);
    }
    fn state(&mut self) -> DeckState {
        let ran = if self.state.playing { self.since.elapsed().as_millis() as u64 } else { 0 };
        DeckState { position_ms: self.state.position_ms + ran, ..self.state.clone() }
    }
}

/// Prints what the second player sends and hears, with the two devices as numbers.
struct Told {
    net: Arc<dyn Net>,
    ids: [String; 2],
    began: Instant,
}

impl Net for Told {
    fn dealer(&self) -> Reply<'_, String> {
        self.net.dealer()
    }
    fn token(&self, refused: Option<String>) -> Reply<'_, String> {
        self.net.token(refused)
    }
    fn send(&self, call: Call) -> Reply<'_, Vec<u8>> {
        Box::pin(async move {
            let mut path = call.path.clone();
            for (n, id) in self.ids.iter().enumerate() {
                path = path.replace(id.as_str(), &format!("<{}>", n + 1));
            }
            let body = call.body.clone().unwrap_or_default();
            let p = &body["device"]["player_state"];
            println!(
                "    {:>6} ms > {:?} {path} {} active {} since {} paused {} buffering {} at {}",
                self.began.elapsed().as_millis(),
                call.method,
                body["put_state_reason"],
                body["is_active"],
                body["started_playing_at"].is_string(),
                p["is_paused"],
                p["is_buffering"],
                p["position_as_of_timestamp"],
            );
            let answer = self.net.send(call).await;
            let said = match &answer {
                Ok(body) => match serde_json::from_slice(body).ok().as_ref().and_then(Cluster::read) {
                    Some(c) => {
                        let who = c.active.as_ref().map(|a| self.ids.iter().position(|id| **id == **a).map(|n| n + 1));
                        format!("active {who:?} paused {} at {}", c.player.paused, c.player.position_ms)
                    }
                    None => "ok".into(),
                },
                Err(e) => format!("{e:?}"),
            };
            println!("    {:>6} ms < {said}", self.began.elapsed().as_millis());
            answer
        })
    }
}

struct Player {
    number: usize,
    began: Instant,
    engine: Engine,
    events: mpsc::Receiver<Event>,
    report: Report,
    queue: Queue,
    devices: Arc<[Device]>,
    failures: u32,
}

impl Player {
    fn new(number: usize, began: Instant, engine: Engine, events: mpsc::Receiver<Event>) -> Self {
        let (report, queue, devices) = Default::default();
        Self { number, began, engine, events, report, queue, devices, failures: 0 }
    }

    fn take_news(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Player(r) => {
                    let state = |r: &Report| (r.playing.as_ref().map(|p| p.uid.clone()), r.is_playing, r.is_buffering);
                    if state(&r) != state(&self.report) {
                        let (_, playing, buffering) = state(&r);
                        let (ms, n, at) = (self.began.elapsed().as_millis(), self.number, r.position_ms);
                        println!("    {ms:>6} ms   {n} shows playing {playing} buffering {buffering} at {at}");
                    }
                    self.report = *r;
                }
                Event::Queue(q) => self.queue = q,
                Event::Devices(d) => self.devices = d,
                Event::PlayerFailed => self.failures += 1,
                _ => {}
            }
        }
    }

    fn active(&self) -> &str {
        self.devices.iter().find(|d| d.active).map_or("", |d| &d.id)
    }

    fn song(&self) -> Option<Uri> {
        self.report.playing.as_ref().map(|p| p.item.uri().clone())
    }

    fn queued(&self) -> usize {
        self.queue.upcoming.iter().filter(|r| r.source == QueueSource::User).count()
    }
}

struct Stage {
    a: Player,
    b: Player,
    ids: [String; 2],
    good: bool,
}

impl Stage {
    async fn until(&mut self, what: &str, ready: impl Fn(&Player, &Player) -> bool) {
        let began = Instant::now();
        while self.good && began.elapsed() < Duration::from_secs(12) {
            self.a.take_news();
            self.b.take_news();
            if ready(&self.a, &self.b) {
                println!("{what}: ok after {} ms", began.elapsed().as_millis());
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if self.good {
            let say = |p: &Player| {
                let (n, r) = (p.devices.iter().position(|d| d.active), &p.report);
                format!(
                    "active device {n:?}, song {}, playing {}, at {}",
                    r.playing.is_some(),
                    r.is_playing,
                    r.position_ms
                )
            };
            println!("{what}: NOT within 12 s. First: {}. Second: {}.", say(&self.a), say(&self.b));
        }
        self.good = false;
    }

    /// The second player gives a command, but only if one of ours plays.
    fn second(&mut self, command: Command) {
        self.b.take_news();
        if self.good && !self.ids.iter().any(|id| id == self.b.active()) {
            println!("a device that is not ours is active, stopping");
            self.good = false;
        }
        if self.good {
            self.b.engine.command(command);
        }
    }
}

/// The answer of Spotify to our own state tells whether it has understood it.
async fn private_session(net: Arc<LiveNet>, id: &str) {
    let (tx, mut news) = tokio::sync::mpsc::unbounded_channel();
    let began = Instant::now();
    let _dealer = Dealer::start(&tokio::runtime::Handle::current(), net.clone(), Rhythm::default(), move |n| {
        let _ = tx.send(n);
    });
    let hello = tokio::time::timeout(Duration::from_secs(15), news.recv()).await;
    let Ok(Some(News::Online(line))) = hello else { return println!("the dealer did not answer") };
    println!("connected to the dealer after {} ms", began.elapsed().as_millis());
    let mut me = publish::describe(id, "gravify (test 1)");
    let path = format!("/connect-state/v1/devices/{id}");
    let steps =
        [(Reason::NewConnection, false), (Reason::PrivateSessionChanged, true), (Reason::PrivateSessionChanged, false)];
    for (n, (reason, private)) in (1..).zip(steps) {
        me.private = private;
        let now_ms = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis() as u64);
        let body = publish::body(&Statement {
            me: &me,
            reason,
            message_id: n,
            ours: None,
            clock: 0,
            now_ms,
            started_ms: None,
            last_command: None,
            session: "",
            playback_id: "",
        });
        let call =
            Call { method: HttpMethod::Put, path: path.clone(), body: Some(body), connection: Some(line.clone()) };
        let said = match net.send(call).await {
            Ok(body) => serde_json::from_slice(&body).ok().as_ref().and_then(Cluster::read).map(|c| {
                let own = c.devices.iter().find(|d| *d.id == *id).map(|d| d.private);
                format!("we are private: {own:?}")
            }),
            Err(e) => Some(format!("{e:?}")),
        };
        println!("private {private}: {}", said.as_deref().unwrap_or("the answer is no cluster"));
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    // Long enough for one ping and its answer. Without the answer the connection would be given up.
    tokio::time::sleep(Duration::from_secs(42)).await;
    let mut lost = false;
    while let Ok(n) = news.try_recv() {
        lost |= n == News::Offline;
    }
    println!("connection held: {}", !lost);
    let gone = net.send(Call { method: HttpMethod::Delete, path, body: None, connection: Some(line) }).await;
    println!("signed off: {}", gone.is_ok());
}

#[tokio::main]
async fn main() {
    let root = PathBuf::from(std::env::var("GRAVIFY_LAB_ROOT").expect("GRAVIFY_LAB_ROOT")).join("connect");
    let login = PathBuf::from(std::env::var("GRAVIFY_LAB_SESSION").expect("GRAVIFY_LAB_SESSION"));
    std::env::set_var("COMPUTERNAME", "test 1");
    let session = SessionManager::open(SessionConfig::new(login, LAB_MUTEX_NAME)).await.expect("session");
    let transport = LiveTransport::new(LiveConfig::default(), Some(session.clone())).expect("transport");
    let client = SpotifyClient::new(Arc::new(transport));
    let net = Arc::new(LiveNet { session: session.clone(), client: client.clone() });

    let ids = [publish::device_id(&root.join("first")), publish::device_id(&root.join("second"))];
    if std::env::args().nth(1).as_deref() == Some("private") {
        return private_session(net, &ids[0]).await;
    }
    let path = format!("/connect-state/v1/cluster?device_id={}", ids[0]);
    let look = net.send(Call { method: HttpMethod::Get, path, body: None, connection: None }).await;
    let cluster = match look {
        Ok(body) => serde_json::from_slice(&body).ok().as_ref().and_then(Cluster::read),
        Err(e) => return println!("asking who plays: {e:?}"),
    };
    let Some(cluster) = cluster else { return println!("asking who plays: the answer is no cluster") };
    println!("asking who plays: {} devices, one is active: {}", cluster.devices.len(), cluster.active.is_some());
    if cluster.active.is_some() {
        return println!("a device plays that is not ours, nothing is started");
    }

    let began = Instant::now();
    let tokio = tokio::runtime::Handle::current();
    let (tx, events) = mpsc::channel();
    let setup = Setup {
        session,
        client: client.clone(),
        tokio: tokio.clone(),
        username: None,
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        cache_bytes: 64 << 20,
        volume: 0.5,
        device_dir: Some(root.join("first")),
        private_session: false,
        share_activity: false,
        local_files: Arc::new(()),
        together: None,
    };
    let first = gravify_engine::start(setup, move |e| drop(tx.send(e))).expect("engine");
    let a = Player::new(1, began, first, events);
    let (tx, events) = mpsc::channel();
    let me = publish::describe(&ids[1], "gravify (test 2)");
    let deck =
        |waker| Silent { state: DeckState { volume: 0.5, ..DeckState::default() }, since: Instant::now(), waker };
    let net = Arc::new(Told { net, ids: ids.clone(), began });
    let connect = Connect { net, me, rhythm: Rhythm::default() };
    let second = Engine::start(Arc::new(ApiSource(client)), tokio, deck, Some(connect), move |e| drop(tx.send(e)));
    let b = Player::new(2, began, second.expect("engine"), events);

    let [first, second] = ids.clone();
    let mut s = Stage { a, b, ids, good: true };
    let sees = |p: &Player, id: &str| p.devices.iter().any(|d| *d.id == *id);
    s.until("both are registered and see each other", |a, b| sees(a, &second) && sees(b, &first)).await;
    // Somebody may have begun to play since the first look.
    if [&s.a, &s.b].iter().any(|p| p.devices.iter().any(|d| d.active && !d.local)) {
        println!("a device that is not ours is active, stopping");
        s.good = false;
    }
    if s.good {
        let (uri, start) = (Uri::album(ALBUM), Some(StartAt::Index(1)));
        s.a.engine.command(Command::PlayContext { uri, start, shuffle: None });
    }
    s.until("the first plays", |a, _| a.report.is_playing && !a.report.is_buffering && a.report.playing.is_some())
        .await;
    s.until("the second shows it", |a, b| b.active() == first && b.song() == a.song() && b.report.is_playing).await;
    let song = s.a.song();
    s.second(Command::Next);
    s.until("the second skips", |a, b| a.song() != song && b.song() == a.song() && b.report.is_playing).await;
    s.second(Command::AddToQueue([Uri::track("0DiWol3AO6WpXZgp0goxAV")].into()));
    s.until("the second queues a song", |a, b| (a.queued(), b.queued()) == (1, 1)).await;
    s.second(Command::SetRepeat(Repeat::Context));
    s.until("the second sets repeat", |a, b| [a, b].iter().all(|p| p.report.repeat == Repeat::Context)).await;
    s.second(Command::SetVolume(0.3));
    s.until("the second sets the volume", |a, _| a.report.volume.is_some_and(|v| (v - 0.3).abs() < 0.02)).await;
    // While a song loads its position stands still, and the time below would say nothing.
    s.until("the skipped song has loaded", |_, b| !b.report.is_buffering && b.report.position_ms > 0).await;
    let (loaded, was) = (Instant::now(), s.b.report.position_ms);
    s.second(Command::TransferTo { device: second.as_str().into(), play: None });
    s.until("the second takes over", |_, b| b.active() == second && b.report.is_playing).await;
    println!(
        "position after the takeover: {} ms, at least {} expected",
        s.b.report.position_ms,
        was + loaded.elapsed().as_millis() as u64
    );
    s.until("the first shows the second and is silent", |a, _| a.active() == second && a.report.playing.is_some())
        .await;
    println!("what was taken over: same song {}, queued {}", s.a.song() == s.b.song(), s.b.queued());
    s.second(Command::Pause);
    s.until("paused", |a, b| !a.report.is_playing && !b.report.is_playing).await;
    s.second(Command::TransferTo { device: first.as_str().into(), play: Some(false) });
    s.until("handed back, paused", |a, b| a.active() == first && b.active() == first && !a.report.is_playing).await;
    println!("failures told: {} and {}", s.a.failures, s.b.failures);
    drop(s.a);
    let began = Instant::now();
    let gone = loop {
        s.b.take_news();
        if !sees(&s.b, &first) || began.elapsed() > Duration::from_secs(10) {
            break !sees(&s.b, &first);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    println!("the first left the list: {gone} after {} ms", began.elapsed().as_millis());
    s.b.take_news();
    // An active device says goodbye in another way. Only if nobody has begun to play in the meantime.
    if s.good && s.b.devices.iter().any(|d| d.active && d.local) {
        s.b.engine.command(Command::Resume);
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    drop(s.b);
}
