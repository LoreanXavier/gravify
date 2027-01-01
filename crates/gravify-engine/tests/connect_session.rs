//! Two of our players and an invented Spotify between them: a real WebSocket on this computer, invented songs, no sound.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use gravify_api::plays::{EventAnswer, EventContext, Parts, PlayEvent};
use gravify_api::wire::{write_bytes_field, write_string_field, write_varint_field};
use gravify_api::HttpMethod;
use gravify_engine::connect::dealer::Rhythm;
use gravify_engine::connect::net::{Call, Net, Refused, Reply};
use gravify_engine::connect::{publish, Connect};
use gravify_engine::core::Songs;
use gravify_engine::deck::{Deck, DeckState};
use gravify_engine::engine::{Answer, Waker};
use gravify_engine::plays::{self, Sending, Sent};
use gravify_engine::queue::Item;
use gravify_engine::{Engine, Source};
use gravify_model::{PlaylistItemContent, Track, Uri};
use gravify_state::{
    Command, Device, DeviceFeatures, DeviceRequest, Event, Queue, QueueSource, Repeat, Report, Shuffle, StartAt,
};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc as channel, oneshot};
use tokio_tungstenite::tungstenite::Message as Ws;

const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    /// By connection id. Dropping the sender closes the connection.
    lines: HashMap<String, channel::UnboundedSender<Value>>,
    next_line: u32,
    /// Connection id and description of each device.
    devices: HashMap<String, (String, Value)>,
    active: Option<String>,
    player: Value,
    waiting: HashMap<String, oneshot::Sender<bool>>,
    next_key: u32,
    clock: u64,
    calls: Vec<(HttpMethod, String)>,
    /// How many tokens it refuses before one is good.
    old_tokens: u32,
    /// Optional Retry-After header (seconds) sent on 401 refusals.
    retry_after_401: Option<u64>,
    connects: u32,
    connect_times: Vec<Instant>,
    /// Reports it did not accept.
    refused: u32,
    /// The service that holds a Jam together, if this account is in one.
    room: Option<Room>,
    /// What it was told of that is passed on.
    mirrored: Option<(Value, i64)>,
}

/// What Spotify does for Connect, as far as we use it.
#[derive(Clone)]
struct Server {
    state: Arc<Mutex<State>>,
    port: u16,
}

impl Server {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = Self { state: Arc::default(), port };
        let own = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(own.clone().line(stream));
            }
        });
        server
    }

    async fn line(self, stream: tokio::net::TcpStream) {
        use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
        let state = self.state.clone();
        #[allow(clippy::result_large_err)]
        let check = move |request: &Request, response: Response| {
            let mut s = state.lock().unwrap();
            s.connects += 1;
            s.connect_times.push(Instant::now());
            if s.old_tokens > 0 || !request.uri().to_string().contains("access_token=good") {
                s.old_tokens = s.old_tokens.saturating_sub(1);
                let mut refusal = ErrorResponse::new(None);
                *refusal.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::UNAUTHORIZED;
                if let Some(secs) = s.retry_after_401 {
                    refusal.headers_mut().insert("retry-after", secs.to_string().parse().unwrap());
                }
                return Err(refusal);
            }
            Ok(response)
        };
        let Ok(socket) = tokio_tungstenite::accept_hdr_async(stream, check).await else { return };
        let (mut write, mut read) = socket.split();
        let (tx, mut rx) = channel::unbounded_channel();
        let id = {
            let mut s = self.state.lock().unwrap();
            s.next_line += 1;
            let id = format!("line {}", s.next_line);
            s.lines.insert(id.clone(), tx.clone());
            id
        };
        let hello = json!({
            "type": "message", "uri": format!("hm://pusher/v1/connections/{}", id.replace(' ', "%20")),
            "headers": {"Spotify-Connection-Id": id}
        });
        drop(tx.send(hello));
        drop(tx);
        loop {
            tokio::select! {
                out = rx.recv() => {
                    let Some(out) = out else { return };
                    if write.send(Ws::text(out.to_string())).await.is_err() {
                        return;
                    }
                }
                frame = read.next() => {
                    let Some(Ok(frame)) = frame else { return };
                    let Ok(text) = frame.into_text() else { continue };
                    let v: Value = serde_json::from_str(&text).unwrap_or_default();
                    if v["type"] == "ping" {
                        drop(write.send(Ws::text(r#"{"type":"pong"}"#)).await);
                    } else if v["type"] == "reply" {
                        let mut s = self.state.lock().unwrap();
                        if let Some(to) = s.waiting.remove(v["key"].as_str().unwrap()) {
                            let _ = to.send(v["payload"]["success"] == true);
                        }
                    }
                }
            }
        }
    }

    /// Asks a device for something and waits for its reply.
    async fn ask(&self, from: &str, to: &str, command: Value) -> bool {
        let answer = {
            let mut s = self.state.lock().unwrap();
            let Some(line) = s.devices.get(to).and_then(|d| s.lines.get(&d.0)).cloned() else { return false };
            s.next_key += 1;
            let key = format!("key {}", s.next_key);
            let (tx, rx) = oneshot::channel();
            s.waiting.insert(key.clone(), tx);
            let payload = json!({ "message_id": s.next_key, "sent_by_device_id": from, "command": command });
            let packed = BASE64.encode(gzip(payload.to_string().as_bytes()));
            drop(line.send(json!({
                "type": "request", "key": key, "message_ident": "hm://connect-state/v1/player/command",
                "headers": {"Transfer-Encoding": "gzip"}, "payload": {"compressed": packed}
            })));
            rx
        };
        matches!(tokio::time::timeout(PATIENCE, answer).await, Ok(Ok(true)))
    }

    async fn answer(self, call: Call) -> Result<Vec<u8>, Refused> {
        let refused = |status| Err(Refused { status: Some(status), retry_after: None, revoked: false });
        self.state.lock().unwrap().calls.push((call.method, call.path.clone()));
        if let Some(path) = call.path.strip_prefix("/social-connect/v2/sessions/room/commands/from/") {
            let room = self.state.lock().unwrap().room.clone().expect("only from within a Jam");
            return match room.pass_on(path, call.body.unwrap()["command"].clone()) {
                Some(status) => refused(status),
                None => Ok(br#"{"status":"OK"}"#.to_vec()),
            };
        }
        let (path, _) = call.path.split_once('?').unwrap_or((&call.path, ""));
        let parts: Vec<&str> = path.trim_start_matches("/connect-state/v1/").split('/').collect();
        let body = call.body.unwrap_or_default();
        match (call.method, &parts[..]) {
            (HttpMethod::Put, ["devices", id]) => {
                let mut s = self.state.lock().unwrap();
                if body["put_state_reason"] == "BECAME_INACTIVE" {
                    s.refused += 1;
                    return refused(422);
                }
                let line = call.connection.unwrap().to_string();
                if !s.lines.contains_key(&line) {
                    return refused(400);
                }
                s.devices.insert(id.to_string(), (line, body["device"]["device_info"].clone()));
                // Whoever does not say since when it plays does not take over from another device.
                let taken = s.active.as_deref().is_some_and(|a| a != *id);
                if body["is_active"] == true && (!taken || body["started_playing_at"].is_string()) {
                    s.active = Some(id.to_string());
                    s.player = body["device"]["player_state"].clone();
                    s.mirror(id);
                } else if s.active.as_deref() == Some(*id) {
                    s.active = None;
                }
                Ok(s.tell(id))
            }
            (HttpMethod::Get, ["cluster"]) => Ok(self.state.lock().unwrap().cluster().to_string().into_bytes()),
            (HttpMethod::Put, ["devices", id, "inactive"]) => {
                let mut s = self.state.lock().unwrap();
                s.active.take_if(|a| a == id);
                Ok(s.tell(id))
            }
            (HttpMethod::Delete, ["devices", id]) => {
                let mut s = self.state.lock().unwrap();
                s.devices.remove(*id);
                Ok(s.tell(id))
            }
            (HttpMethod::Post, ["player", "command", "from", from, "to", to]) => {
                if self.ask(from, to, body["command"].clone()).await {
                    Ok(b"{}".to_vec())
                } else {
                    refused(502)
                }
            }
            (HttpMethod::Put, ["connect", "volume", "from", _, "to", to]) => {
                let s = self.state.lock().unwrap();
                let Some(line) = s.devices.get(*to).and_then(|d| s.lines.get(&d.0)) else { return refused(404) };
                let mut packed = Vec::new();
                write_varint_field(&mut packed, 1, body["volume"].as_u64().unwrap());
                let uri = "hm://connect-state/v1/connect/volume";
                drop(line.send(json!({ "type": "message", "uri": uri, "payloads": [BASE64.encode(packed)] })));
                Ok(Vec::new())
            }
            (HttpMethod::Post, ["connect", "transfer", "from", from, "to", to]) => {
                let data = transfer_state(&self.state.lock().unwrap().player);
                let command = json!({
                    "endpoint": "transfer", "data": BASE64.encode(data), "options": body["transfer_options"]
                });
                if self.ask(from, to, command).await {
                    Ok(b"{}".to_vec())
                } else {
                    refused(502)
                }
            }
            (HttpMethod::Post, ["connect", "logout", "from", _, "to", to]) => {
                let mut s = self.state.lock().unwrap();
                s.devices.remove(*to);
                s.tell("nobody");
                Ok(Vec::new())
            }
            other => panic!("nobody answers {other:?}"),
        }
    }

    /// Ends all connections without a word.
    fn hang_up(&self) {
        self.state.lock().unwrap().lines.clear();
    }

    fn push(&self, uri: &str) {
        for line in self.state.lock().unwrap().lines.values() {
            drop(line.send(json!({ "type": "message", "uri": uri, "payloads": [] })));
        }
    }

    fn active(&self) -> Option<String> {
        self.state.lock().unwrap().active.clone()
    }
}

impl State {
    fn cluster(&mut self) -> Value {
        // Each answer is newer than the one before, also within a millisecond.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        self.clock = now.max(self.clock + 1);
        let devices: Map<String, Value> = self.devices.iter().map(|(id, d)| (id.clone(), d.1.clone())).collect();
        json!({
            "server_timestamp_ms": self.clock.to_string(), "active_device_id": self.active.as_deref().unwrap_or(""),
            "devices": devices, "player_state": self.player
        })
    }

    /// The answer for `id`. Everybody else gets it as a push.
    fn tell(&mut self, id: &str) -> Vec<u8> {
        let cluster = self.cluster();
        let own = self.devices.get(id).map(|d| d.0.clone());
        for (line, tx) in &self.lines {
            if Some(line) != own.as_ref() {
                let payload = json!({ "cluster": cluster });
                let uri = "hm://connect-state/v1/cluster";
                drop(tx.send(json!({ "type": "message", "uri": uri, "payloads": [payload] })));
            }
        }
        cluster.to_string().into_bytes()
    }
}

/// A made-up Jam in which each person listens to a player and an account of their own. What is known of the real one and
/// what is assumed: `docs/spec/jam.md` section 6.
#[derive(Clone)]
struct Room {
    /// The account and the device of each person. The first one is the host.
    people: Arc<Vec<(Server, &'static str)>>,
    rules: Arc<Mutex<Rules>>,
}

#[derive(Default)]
struct Rules {
    /// Guests may only add songs.
    locked: bool,
    /// Takes commands and does nothing with them.
    deaf: bool,
    /// Has too much to do.
    busy: bool,
    /// Where each command came from, and its name.
    heard: Vec<(String, String)>,
}

impl Room {
    fn of(people: &[(&Server, &'static str)]) -> Self {
        let people: Vec<_> = people.iter().map(|(server, device)| ((*server).clone(), *device)).collect();
        let room = Self { people: Arc::new(people), rules: Arc::default() };
        for (server, _) in room.people.iter() {
            server.state.lock().unwrap().room = Some(room.clone());
        }
        room
    }

    /// Everybody's player gets the command, also that of whoever gave it. Answers with a status when it refuses.
    fn pass_on(&self, from: &str, command: Value) -> Option<u16> {
        let what = command["endpoint"].as_str().unwrap().to_owned();
        let mut rules = self.rules.lock().unwrap();
        rules.heard.push((from.into(), what.clone()));
        if rules.busy {
            return Some(429);
        }
        if rules.locked && from != self.people[0].1 && what != "add_to_queue" {
            return Some(403);
        }
        for (server, device) in self.people.iter().filter(|_| !rules.deaf).cloned() {
            let command = command.clone();
            tokio::spawn(async move { server.ask("social-connect-room", device, command).await });
        }
        None
    }

    fn heard(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.rules.lock().unwrap().heard)
    }

    fn lock(&self, on: bool) {
        self.rules.lock().unwrap().locked = on;
    }
}

impl State {
    /// The players of the guests are brought in line with that of the host whenever it does something.
    fn mirror(&mut self, id: &str) {
        let Some(room) = self.room.clone().filter(|r| r.people[0].1 == id) else { return };
        let p = &self.player;
        let queued = p["next_tracks"].as_array().into_iter().flatten().filter(|r| r["provider"] == "queue");
        let about = json!([p["track"]["uri"], p["is_paused"], queued.map(|r| r["uri"].clone()).collect::<Vec<_>>()]);
        let number = |v: &Value| v.as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let began = number(&p["timestamp"]) - number(&p["position_as_of_timestamp"]);
        let same = self.mirrored.as_ref().is_some_and(|(was, at)| *was == about && (at - began).abs() < 1000);
        if same || p["is_buffering"] == true {
            return;
        }
        self.mirrored = Some((about, began));
        let data = BASE64.encode(transfer_state(p));
        for (server, device) in room.people.iter().skip(1).cloned() {
            let command = json!({ "endpoint": "transfer", "data": data, "options": {} });
            tokio::spawn(async move { server.ask("social-connect-room", device, command).await });
        }
    }
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(bytes).unwrap();
    e.finish().unwrap()
}

/// Spotify packs what a player said about itself for the one that takes over.
fn transfer_state(p: &Value) -> Vec<u8> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let number = |v: &Value| text(v).parse::<u64>().unwrap_or(0);
    let track = |v: &Value| {
        let mut b = Vec::new();
        write_string_field(&mut b, 1, &text(&v["uri"]));
        write_string_field(&mut b, 2, &text(&v["uid"]));
        b
    };
    let (mut options, mut playback, mut session) = (Vec::new(), Vec::new(), Vec::new());
    write_varint_field(&mut options, 1, u64::from(p["options"]["shuffling_context"] == true));
    write_varint_field(&mut options, 2, u64::from(p["options"]["repeating_context"] == true));
    write_varint_field(&mut options, 3, u64::from(p["options"]["repeating_track"] == true));
    write_varint_field(&mut playback, 1, number(&p["timestamp"]));
    write_varint_field(&mut playback, 2, number(&p["position_as_of_timestamp"]));
    write_varint_field(&mut playback, 4, u64::from(p["is_paused"] == true));
    write_bytes_field(&mut playback, 5, &track(&p["track"]));
    let (mut context, mut queue, mut out) = (Vec::new(), Vec::new(), Vec::new());
    write_string_field(&mut context, 1, &text(&p["context_uri"]));
    write_bytes_field(&mut session, 2, &context);
    write_string_field(&mut session, 3, &text(&p["track"]["uid"]));
    for row in p["next_tracks"].as_array().into_iter().flatten().filter(|r| r["provider"] == "queue") {
        write_bytes_field(&mut queue, 1, &track(row));
    }
    for (n, part) in [(1, options), (2, playback), (3, session), (4, queue)] {
        write_bytes_field(&mut out, n, &part);
    }
    out
}

struct Line {
    server: Server,
    tokens: Mutex<u32>,
}

impl Net for Line {
    fn dealer(&self) -> Reply<'_, String> {
        Box::pin(async { Ok(format!("ws://127.0.0.1:{}", self.server.port)) })
    }
    fn token(&self, refused: Option<String>) -> Reply<'_, String> {
        let mut n = self.tokens.lock().unwrap();
        *n += u32::from(refused.is_some());
        let token = format!("good{}", *n);
        Box::pin(async move { Ok(token) })
    }
    fn send(&self, call: Call) -> Reply<'_, Vec<u8>> {
        Box::pin(self.server.clone().answer(call))
    }
}

struct Songbook;

fn track(uri: &Uri) -> PlaylistItemContent {
    let name = uri.id().to_uppercase().into();
    PlaylistItemContent::Track(Box::new(Track { uri: uri.clone(), name, duration_ms: 200_000, ..Track::default() }))
}

impl Source for Songbook {
    fn resolve(&self, context: Uri) -> Answer<Songs> {
        Box::pin(async move {
            // Never at once in the real world.
            tokio::time::sleep(Duration::from_millis(80)).await;
            let songs = (0..30).map(|i| (Uri::track(&format!("s{i}")), Some(format!("u{i}").into()))).collect();
            (context.id() != "gone").then(|| Songs { name: "Mix".into(), songs, more: Vec::new(), ..Songs::default() })
        })
    }
    fn page(&self, _: Arc<str>) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn similar(&self, _: Uri, _: Vec<Uri>) -> Answer<Vec<Uri>> {
        Box::pin(async { None })
    }
    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        Box::pin(async move { Some(uris.iter().map(track).collect()) })
    }
}

/// Keeps time but makes no sound.
struct Silent {
    state: DeckState,
    since: Instant,
    waker: Waker,
    /// What was done to the sound.
    sound: Arc<Mutex<Vec<String>>>,
}

impl Silent {
    fn note(&self, what: String) {
        self.sound.lock().unwrap().push(what);
    }

    fn settle(&mut self) {
        if self.state.playing {
            self.state.position_ms += self.since.elapsed().as_millis() as u64;
        }
        self.since = Instant::now();
    }
}

impl Deck for Silent {
    fn load(&mut self, item: &Item, _: Option<&PlaylistItemContent>, at_ms: u64, play: bool) {
        self.note(format!("load {}", item.uri.id()));
        self.since = Instant::now();
        self.state.starts += 1;
        self.state.uri = Some(item.uri.clone());
        (self.state.playing, self.state.position_ms, self.state.duration_ms) = (play, at_ms, 200_000);
        self.waker.wake();
    }
    fn follow(&mut self, _: Option<(&Item, Option<&PlaylistItemContent>)>) {}
    fn play(&mut self) {
        self.note("play".into());
        self.settle();
        self.state.playing = true;
        self.waker.wake();
    }
    fn pause(&mut self) {
        self.note("pause".into());
        self.settle();
        self.state.playing = false;
        self.waker.wake();
    }
    fn seek(&mut self, ms: u64) {
        self.note(format!("seek {ms}"));
        self.settle();
        self.state.position_ms = ms;
        self.waker.wake();
    }
    fn set_volume(&mut self, volume: f32) {
        self.state.volume = volume;
        self.waker.wake();
    }
    fn set_speed(&mut self, speed: f32) {
        self.state.speed = speed;
        self.waker.wake();
    }
    fn state(&mut self) -> DeckState {
        self.settle();
        self.state.clone()
    }
}

/// One of our players and what its interface was told last.
struct Player {
    engine: Engine,
    events: mpsc::Receiver<Event>,
    report: Report,
    queue: Queue,
    devices: Arc<[Device]>,
    features: HashMap<Arc<str>, DeviceFeatures>,
    failures: u32,
    /// The earliest position told since this was set.
    lowest: u64,
    /// The player bar lost its song.
    emptied: bool,
    changes: Vec<String>,
    social: Vec<gravify_model::jam::Push>,
    sound: Arc<Mutex<Vec<String>>>,
}

impl Player {
    fn start(server: &Server, id: &str, name: &str) -> Self {
        Self::telling(server, id, name, None)
    }

    fn telling(server: &Server, id: &str, name: &str, plays: Option<plays::Setup>) -> Self {
        let rhythm = Rhythm {
            ping: Duration::from_millis(100),
            patience: Duration::from_secs(2),
            first_wait: Duration::from_millis(20),
            longest_wait: Duration::from_millis(200),
        };
        let me = publish::describe(id, name);
        let net = Arc::new(Line { server: server.clone(), tokens: Mutex::new(0) });
        let (tx, events) = mpsc::channel();
        let sound: Arc<Mutex<Vec<String>>> = Arc::default();
        let made = sound.clone();
        let state = DeckState { volume: 1.0, ..DeckState::default() };
        let deck = |waker| Silent { state, since: Instant::now(), waker, sound: made };
        let connect = Some(Connect { net, me, rhythm });
        let tokio = tokio::runtime::Handle::current();
        let tell = move |e| drop(tx.send(e));
        let engine = Engine::start_with_plays(Arc::new(Songbook), tokio, deck, connect, plays, tell).unwrap();
        let (report, queue, devices, features) = Default::default();
        Self {
            engine,
            events,
            report,
            queue,
            devices,
            features,
            failures: 0,
            lowest: 0,
            emptied: false,
            changes: Vec::new(),
            social: Vec::new(),
            sound,
        }
    }

    fn take_news(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Player(r) => {
                    self.emptied |= r.playing.is_none() && self.report.playing.is_some();
                    self.lowest = self.lowest.min(r.position_ms);
                    self.report = *r;
                }
                Event::Queue(q) => self.queue = q,
                Event::Devices(d) => self.devices = d,
                Event::DeviceFeatures(f) => self.features = f,
                Event::PlayerFailed => self.failures += 1,
                Event::LibraryChanged => self.changes.push("library".into()),
                Event::PlaylistChanged(uri) => self.changes.push(uri.id().into()),
                Event::Social(push) => self.social.push(push),
                Event::TimerOptions(_) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    async fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        loop {
            self.take_news();
            if ready(self) {
                return;
            }
            let song = self.song();
            assert!(Instant::now() < end, "{what}: {song} {:?}\n{:?}", self.report, self.devices);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn song(&self) -> String {
        self.report.playing.as_ref().map_or("-".into(), |p| p.item.uri().id().into())
    }

    fn active(&self) -> &str {
        self.devices.iter().find(|d| d.active).map_or("", |d| &d.id)
    }

    fn queued(&self) -> Vec<&str> {
        self.queue.upcoming.iter().filter(|r| r.source == QueueSource::User).map(|r| r.item.uri().id()).collect()
    }

    /// What was done to the sound since this was asked last.
    fn sound(&self) -> Vec<String> {
        std::mem::take(&mut self.sound.lock().unwrap())
    }

    fn play(&self, start: usize) {
        let start = Some(StartAt::Index(start));
        self.engine.command(Command::PlayContext { uri: Uri::playlist("p"), start, shuffle: None });
    }

    fn transfer(&self, device: &str, play: Option<bool>) {
        self.engine.command(Command::TransferTo { device: device.into(), play });
    }
}

/// Why the plays that a player told of ended.
#[derive(Clone, Default)]
struct Told(Arc<Mutex<Vec<&'static str>>>);

impl Told {
    fn setup(&self) -> Option<plays::Setup> {
        let (sink, username) = (Arc::new(self.clone()), Some("somebody".into()));
        Some(plays::Setup { sink, folder: None, username, device_id: "d".into(), private: false, share: true })
    }
}

impl plays::Sink for Told {
    fn events<'a>(&'a self, play: &'a PlayEvent, _: &'a EventContext, _: Parts) -> Sending<'a, EventAnswer> {
        self.0.lock().unwrap().push(play.reason_end);
        Box::pin(async { Sent::Ok(EventAnswer::default()) })
    }
    fn history<'a>(&'a self, _: &'a PlayEvent) -> Sending<'a> {
        Box::pin(async { Sent::Ok(()) })
    }
    fn presence<'a>(&'a self, _: &'a str, _: &'a PlayEvent) -> Sending<'a> {
        Box::pin(async { Sent::Ok(()) })
    }
    fn username(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async { None })
    }
}

/// Half a minute has to be heard, so this one takes its time.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_device_that_plays_tells_of_the_play() {
    let server = Server::start().await;
    let (desk, attic) = (Told::default(), Told::default());
    let mut a = Player::telling(&server, "a", "Desk", desk.setup());
    let mut b = Player::telling(&server, "b", "Attic", attic.setup());
    a.until("both are listed", |p| p.devices.len() == 2).await;
    b.until("both are listed", |p| p.devices.len() == 2).await;
    a.play(3);
    b.until("B shows A", |p| p.song() == "s3" && p.active() == "a").await;
    tokio::time::sleep(Duration::from_secs(32)).await;
    b.transfer("b", Some(true));
    b.until("B plays", |p| p.report.is_playing && p.active() == "b").await;
    a.until("A shows B", |p| p.active() == "b").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(*desk.0.lock().unwrap(), ["remote"]);
    assert!(attic.0.lock().unwrap().is_empty(), "it only showed what the other one played");
}

/// A plays the fourth song and B shows it.
async fn both(server: &Server) -> (Player, Player) {
    let (mut a, mut b) = (Player::start(server, "a", "Desk"), Player::start(server, "b", "Attic"));
    a.until("both are listed", |p| p.devices.len() == 2).await;
    b.until("both are listed", |p| p.devices.len() == 2).await;
    a.play(3);
    b.until("B shows A", |p| p.song() == "s3" && p.report.is_playing && p.active() == "a").await;
    a.until("A plays", |p| p.song() == "s3" && p.report.is_playing && p.active() == "a").await;
    (a, b)
}

#[tokio::test(flavor = "multi_thread")]
async fn jam_notices_and_attribution_reach_both_players() {
    use gravify_model::jam::Push;
    let server = Server::start().await;
    let (mut a, mut b) = both(&server).await;
    assert_eq!(a.social, [Push::Connected("a".into())]);
    assert_eq!(b.social, [Push::Connected("b".into())]);
    for line in server.state.lock().unwrap().lines.values() {
        let payload = json!({"userMessage":"PERMISSIONS_RESTRICTED_GENERIC"});
        drop(line.send(json!({"type":"message","uri":"hm://social-connect/v2/session_messages","payloads":[payload]})));
    }
    let add = json!({"endpoint":"add_to_queue","track":{"uri":"spotify:track:x","metadata":{"queued_by":"guest"}}});
    assert!(server.ask("b", "a", add).await);
    for p in [&mut a, &mut b] {
        p.until("Jam notice and attributed song", |p| p.social.contains(&Push::Restricted) && p.queued() == ["x"])
            .await;
        assert_eq!(p.queue.upcoming[0].queued_by.as_deref(), Some("guest"));
    }
}

/// The ids under which Spotify knows what A plays.
fn playback(server: &Server) -> [Value; 3] {
    let s = server.state.lock().unwrap();
    ["playback_id", "logical_playback_identifier", "session_id"].map(|key| s.player[key].clone())
}

/// A phone changes what follows, and so does the one who listens. It is the host of a Jam who gets this.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_queue_does_not_touch_the_song_that_plays() {
    let server = Server::start().await;
    let (mut a, _b) = both(&server).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (ids, before) = (playback(&server), a.report.position_ms);
    a.sound();
    a.lowest = u64::MAX;
    let song = |id: &str, from: &str| json!({ "uri": format!("spotify:track:{id}"), "uid": id, "provider": from });
    assert!(server.ask("phone", "a", json!({ "endpoint": "add_to_queue", "track": song("x", "queue") })).await);
    a.until("one is queued", |p| p.queued() == ["x"]).await;
    let rows = json!([song("y", "queue"), song("x", "queue"), song("s4", "context")]);
    assert!(server.ask("phone", "a", json!({ "endpoint": "set_queue", "next_tracks": rows })).await);
    a.until("two are queued", |p| p.queued() == ["y", "x"]).await;
    assert!(server.ask("phone", "a", json!({ "endpoint": "set_queue", "next_tracks": [song("s4", "context")] })).await);
    a.until("none is queued", |p| p.queued().is_empty()).await;
    a.engine.command(Command::AddToQueue([Uri::track("z")].into()));
    a.until("our own is queued", |p| p.queued() == ["z"]).await;
    let context = json!({ "uri": "spotify:playlist:p" });
    assert!(server.ask("phone", "a", json!({ "endpoint": "update_context", "context": context })).await);
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    a.take_news();
    assert_eq!((a.sound(), a.song(), a.failures), (Vec::new(), "s3".into(), 0));
    assert!(a.lowest >= before && a.report.is_playing, "{} is before {before}", a.lowest);
    assert_eq!(playback(&server), ids, "for Spotify it is still the same play");
}

/// The song waits here while another device goes on with it, and comes back.
#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_comes_back_goes_on_where_the_other_device_was() {
    let server = Server::start().await;
    let (mut a, mut b) = both(&server).await;
    a.engine.command(Command::TransferTo { device: "b".into(), play: None });
    for p in [&mut a, &mut b] {
        p.until("B has the song", |p| p.active() == "b" && p.song() == "s3" && p.report.is_playing).await;
    }
    b.engine.command(Command::SeekTo(90_000));
    a.until("A shows it", |p| p.report.position_ms >= 90_000).await;
    a.sound();
    b.engine.command(Command::TransferTo { device: "a".into(), play: None });
    a.until("A has it again", |p| p.sound.lock().unwrap().iter().any(|s| s == "play")).await;
    let sound = a.sound();
    assert!(sound[0].starts_with("seek 9") && sound[1..] == ["play"], "{sound:?}");
    b.until("B shows A", |p| p.report.is_playing && p.report.position_ms >= 90_000).await;
    // Somebody starts the same song over, on purpose.
    let context = json!({ "uri": "spotify:playlist:p" });
    let over = json!({ "endpoint": "play", "context": context, "options": { "skip_to": { "track_uid": "u3" } } });
    assert!(server.ask("phone", "a", over).await);
    a.until("it starts over", |p| p.report.is_playing && p.report.position_ms < 5_000).await;
    assert!(a.sound().contains(&"load s3".to_owned()));
    assert_eq!((a.failures, b.failures), (0, 0));
}

/// Two people in two accounts, each with a player of ours. The host plays the fourth song and the guest has joined.
async fn jam(redirects: bool) -> (Server, Server, Room, Player, Player) {
    let (home, away) = (Server::start().await, Server::start().await);
    let (mut host, mut guest) = (Player::start(&home, "h", "Host"), Player::start(&away, "g", "Guest"));
    // A player lists itself before the service knows it, and a Jam can only reach those that the service knows.
    host.until("known", |_| home.state.lock().unwrap().devices.contains_key("h")).await;
    guest.until("known", |_| away.state.lock().unwrap().devices.contains_key("g")).await;
    let room = Room::of(&[(&home, "h"), (&away, "g")]);
    host.engine.jam(Some(session(true, redirects, false)));
    guest.engine.jam(Some(session(false, true, false)));
    guest.engine.command(Command::SetVolume(0.5));
    // The host begins, whichever way.
    let start = Some(StartAt::Index(3));
    host.engine.command(Command::PlayContext { uri: Uri::playlist("p"), start, shuffle: None });
    for p in [&mut host, &mut guest] {
        p.until("the Jam begins", |p| p.song() == "s3" && p.report.is_playing).await;
    }
    (home, away, room, host, guest)
}

fn session(host: bool, redirect: bool, queue_only: bool) -> Arc<gravify_model::jam::Session> {
    let (id, redirect) = ("room".into(), Some(redirect));
    Arc::new(gravify_model::jam::Session {
        id,
        active: true,
        host,
        remote: true,
        queue_only,
        redirect,
        ..Default::default()
    })
}

async fn all(players: [&mut Player; 2], what: &str, ready: impl Fn(&Player) -> bool) {
    for p in players {
        p.until(what, &ready).await;
    }
}

async fn everybody_follows(redirects: bool) {
    let (home, away, room, mut host, mut guest) = jam(redirects).await;
    let on = |song: &'static str| move |p: &Player| p.song() == song && p.report.is_playing;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    drop((room.heard(), guest.sound(), host.sound()));

    // A song that somebody adds is there for both, and nobody hears a gap.
    guest.engine.command(Command::AddToQueue([Uri::track("x"), Uri::track("y")].into()));
    all([&mut host, &mut guest], "both have the queue", |p| p.queued() == ["x", "y"]).await;
    host.engine.command(Command::AddToQueue([Uri::track("z")].into()));
    all([&mut host, &mut guest], "the host adds one", |p| p.queued() == ["x", "y", "z"]).await;
    let last = guest.queue.upcoming[2].uid.clone();
    guest.engine.command(Command::RemoveFromQueue([last].into()));
    all([&mut host, &mut guest], "the guest takes it out", |p| p.queued() == ["x", "y"]).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!((guest.sound(), host.sound()), (Vec::new(), Vec::new()));

    // The guest changes what plays, the host follows, and the other way round.
    guest.engine.command(Command::Next);
    all([&mut host, &mut guest], "the guest skips", on("x")).await;
    host.engine.command(Command::Next);
    all([&mut host, &mut guest], "the host skips", on("y")).await;
    guest.engine.command(Command::Pause);
    all([&mut host, &mut guest], "the guest pauses", |p| !p.report.is_playing).await;
    // The service knows only what the host's player has reported, at most once a second.
    host.until("that is reported", |_| home.state.lock().unwrap().player["is_paused"] == true).await;
    host.engine.command(Command::Resume);
    all([&mut host, &mut guest], "the host goes on", on("y")).await;
    guest.engine.command(Command::SeekTo(90_000));
    all([&mut host, &mut guest], "the guest jumps", |p| p.report.position_ms >= 90_000).await;
    guest.play(9);
    all([&mut host, &mut guest], "the guest chooses", on("s9")).await;
    host.play(1);
    all([&mut host, &mut guest], "the host chooses", on("s1")).await;

    // The line of the guest breaks.
    away.hang_up();
    tokio::time::sleep(Duration::from_millis(50)).await;
    guest.until("the guest is back", |_| away.state.lock().unwrap().lines.len() == 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    host.engine.command(Command::Next);
    all([&mut host, &mut guest], "the host skips again", on("s2")).await;
    guest.engine.command(Command::Next);
    all([&mut host, &mut guest], "the guest skips again", on("s3")).await;
    assert_eq!((host.failures, guest.failures), (0, 0));

    // The host does not want to be changed any more. The guest does not know it yet, and then it does.
    room.lock(true);
    for (n, told) in [(1, false), (2, true)] {
        if told {
            guest.engine.jam(Some(session(false, true, true)));
        }
        guest.engine.command(Command::Next);
        guest.until("refused", |p| p.failures == n).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        all([&mut host, &mut guest], "nobody has moved", on("s3")).await;
    }
    guest.engine.command(Command::AddToQueue([Uri::track("w")].into()));
    all([&mut host, &mut guest], "songs may still be added", |p| p.queued() == ["w"]).await;
    host.engine.command(Command::Next);
    all([&mut host, &mut guest], "the host leads", on("w")).await;
    room.lock(false);
    guest.engine.jam(Some(session(false, true, false)));
    guest.engine.command(Command::Next);
    all([&mut host, &mut guest], "and the guest may again", on("s4")).await;
    guest.engine.command(Command::Previous);
    all([&mut host, &mut guest], "and back", |p| p.song() != "s4").await;
    assert_eq!(host.song(), guest.song());

    // Only the host's commands that are for the Jam went there.
    assert_eq!(room.heard().iter().any(|(from, _)| from == "h"), redirects);
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_in_a_jam_follows_the_others() {
    everybody_follows(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_in_a_jam_follows_the_others_when_the_host_asks_the_jam_too() {
    everybody_follows(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_in_a_jam_has_a_volume_of_their_own() {
    let (home, away, room, mut host, mut guest) = jam(true).await;
    let volume = |p: &Player| p.report.volume.map(|v| (v * 100.0).round());
    guest.until("their own from the start", |p| volume(p) == Some(50.0)).await;
    room.heard();
    room.lock(true);
    guest.engine.jam(Some(session(false, true, true)));
    guest.engine.command(Command::SetVolume(0.0));
    guest.until("the guest is silent", |p| volume(p) == Some(0.0)).await;
    host.engine.command(Command::SetVolume(0.25));
    host.until("the host is quieter", |p| volume(p) == Some(25.0)).await;
    host.engine.command(Command::Next);
    all([&mut host, &mut guest], "the next song", |p| p.song() == "s4").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    host.take_news();
    guest.take_news();
    assert_eq!((volume(&host), volume(&guest), guest.failures), (Some(25.0), Some(0.0), 0));
    assert_eq!(room.heard(), [("h".to_owned(), "skip_next".to_owned())], "no volume was sent");
    for server in [&home, &away] {
        assert!(!server.state.lock().unwrap().calls.iter().any(|(_, path)| path.contains("volume")));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jam_with_too_much_to_do_is_left_alone_and_the_host_still_leads() {
    let (_home, _away, room, mut host, mut guest) = jam(true).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    room.heard();
    room.rules.lock().unwrap().busy = true;
    guest.engine.command(Command::AddToQueue([Uri::track("x"), Uri::track("y")].into()));
    guest.until("refused", |p| p.failures == 1).await;
    guest.engine.command(Command::Next);
    guest.until("refused at once", |p| p.failures == 2).await;
    assert_eq!(room.heard(), [("g".to_owned(), "add_to_queue".to_owned())], "asked once and then no more");
    host.engine.command(Command::Next);
    all([&mut host, &mut guest], "the click of the host is not lost", |p| p.song() == "s4").await;
    assert_eq!((host.failures, room.heard().len()), (0, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jam_that_does_not_answer_leaves_the_guest_in_place_and_the_host_in_charge() {
    let (_home, _away, room, mut host, mut guest) = jam(true).await;
    // What the start has set off is over.
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    room.rules.lock().unwrap().deaf = true;
    let refresh = |p: &Player| p.social.contains(&gravify_model::jam::Push::Refresh);
    guest.engine.command(Command::Next);
    host.engine.command(Command::Next);
    tokio::time::sleep(Duration::from_secs(4)).await;
    all([&mut host, &mut guest], "both look whether the Jam is still there", refresh).await;
    assert_eq!((host.song(), guest.song()), ("s3".into(), "s3".into()));
    host.engine.command(Command::Next);
    all([&mut host, &mut guest], "the host does it alone and the guest follows", |p| p.song() == "s4").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_session_of_two_players() {
    let server = Server::start().await;
    let (mut a, mut b) = both(&server).await;
    assert_eq!(&*b.report.context.as_ref().unwrap().name, "Mix");
    b.until("coming songs have names", |p| {
        matches!(p.queue.upcoming.first().map(|r| &r.item), Some(PlaylistItemContent::Track(t)) if &*t.name == "S4")
    })
    .await;

    // B controls A.
    b.engine.command(Command::Pause);
    a.until("A pauses", |p| !p.report.is_playing).await;
    b.until("B sees the pause", |p| !p.report.is_playing).await;
    b.engine.command(Command::Resume);
    b.engine.command(Command::Next);
    b.until("the next song", |p| p.song() == "s4" && p.report.is_playing).await;
    b.engine.command(Command::SeekTo(90_000));
    a.until("A seeks", |p| p.report.position_ms >= 90_000).await;
    b.until("B sees it", |p| p.report.position_ms >= 90_000).await;
    b.engine.command(Command::SetVolume(0.25));
    a.until("A is quieter", |p| p.report.volume.is_some_and(|v| (v - 0.25).abs() < 0.01)).await;
    b.until("B sees that too", |p| p.report.volume.is_some_and(|v| (v - 0.25).abs() < 0.01)).await;
    b.engine.command(Command::SetRepeat(Repeat::Track));
    b.engine.command(Command::SetShuffle(Shuffle::On));
    a.until("options", |p| p.report.repeat == Repeat::Track && p.report.shuffle == Shuffle::On).await;
    b.engine.command(Command::SetShuffle(Shuffle::Off));
    b.engine.command(Command::SetRepeat(Repeat::Off));
    b.until("options back", |p| p.report.repeat == Repeat::Off && p.report.shuffle == Shuffle::Off).await;

    // The queue of A, changed from B.
    b.engine.command(Command::AddToQueue([Uri::track("x")].into()));
    b.until("one is queued", |p| p.queued() == ["x"]).await;
    b.engine.command(Command::AddToQueue([Uri::track("y"), Uri::track("z")].into()));
    b.until("three are queued", |p| p.queued() == ["x", "y", "z"]).await;
    let uid = |p: &Player, i: usize| p.queue.upcoming[i].uid.clone();
    b.engine.command(Command::MoveInQueue { uid: uid(&b, 2), before: Some(uid(&b, 0)) });
    b.until("moved", |p| p.queued() == ["z", "x", "y"]).await;
    b.engine.command(Command::RemoveFromQueue([uid(&b, 1)].into()));
    b.until("removed", |p| p.queued() == ["z", "y"]).await;
    a.until("A has the same", |p| p.queued() == ["z", "y"]).await;
    assert_eq!(a.queue.upcoming.len(), 2 + 25, "the context is still there");

    // B takes over and A falls silent.
    b.transfer("b", None);
    b.until("B plays on", |p| p.active() == "b" && p.report.is_playing && p.song() == "s4").await;
    assert!(b.report.position_ms >= 90_000 && b.queued() == ["z", "y"]);
    a.until("A shows B", |p| p.active() == "b" && p.report.is_playing && p.queued() == ["z", "y"]).await;
    a.engine.command(Command::Next);
    b.until("A controls B", |p| p.song() == "z").await;

    // And gives it back.
    b.transfer("a", Some(false));
    a.until("A has it back", |p| p.active() == "a" && p.song() == "z" && !p.report.is_playing).await;
    b.until("B follows", |p| p.active() == "a" && !p.report.is_playing).await;
    assert_eq!((a.failures, b.failures), (0, 0));

    // A leaves.
    drop(a);
    b.until("only B is left", |p| p.devices.len() == 1 && p.active() == "b").await;
    let calls = server.state.lock().unwrap().calls.clone();
    let of = |method, path: &str| calls.iter().any(|c| *c == (method, path.to_owned()));
    assert!(of(HttpMethod::Put, "/connect-state/v1/devices/a/inactive?notify=true"));
    assert!(of(HttpMethod::Delete, "/connect-state/v1/devices/a"));
    assert_eq!(server.state.lock().unwrap().refused, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_song_stays_when_its_device_goes_and_plays_on_here() {
    let server = Server::start().await;
    let (a, mut b) = both(&server).await;
    a.engine.command(Command::SeekTo(60_000));
    a.engine.command(Command::AddToQueue([Uri::track("x")].into()));
    b.until("B shows A", |p| p.song() == "s3" && p.report.position_ms >= 60_000 && p.queued() == ["x"]).await;
    b.lowest = u64::MAX;
    drop(a);
    b.until("only B is left", |p| p.devices.len() == 1 && !p.report.is_playing).await;
    // Longer than it takes to look the context up: nothing may empty the bar in between or afterwards.
    let end = Instant::now() + Duration::from_millis(600);
    while Instant::now() < end {
        b.take_news();
        assert_eq!((b.song().as_str(), b.report.is_playing), ("s3", false));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!((60_000..70_000).contains(&b.report.position_ms), "{}", b.report.position_ms);
    assert!(b.lowest >= 60_000 && !b.emptied, "{} {}", b.lowest, b.emptied);
    assert!(b.report.allowed.resume && b.queued() == ["x"]);
    assert_eq!(server.active(), None, "a song that rests does not make us the player");
    b.engine.command(Command::Resume);
    b.until("B plays on", |p| p.report.is_playing && p.song() == "s3" && p.report.position_ms >= 60_000).await;
    b.until("Spotify knows", |_| server.active().as_deref() == Some("b")).await;
    b.engine.command(Command::Next);
    b.until("the queue came along", |p| p.song() == "x").await;
    b.engine.command(Command::Next);
    b.until("and the context", |p| p.song() == "s4").await;
    assert_eq!(b.failures, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_played_last_elsewhere_is_there_at_the_start() {
    let server = Server::start().await;
    let (a, b) = both(&server).await;
    drop((a, b));
    let mut c = Player::start(&server, "c", "C");
    c.until("the last song", |p| p.song() == "s3").await;
    assert!(!c.report.is_playing && server.active().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_between_two_looks_at_the_deck_does_not_turn_time_back() {
    let server = Server::start().await;
    let (mut a, mut b) = both(&server).await;
    // The deck is looked at once a second.
    tokio::time::sleep(Duration::from_millis(700)).await;
    a.take_news();
    a.lowest = u64::MAX;
    a.engine.command(Command::SetRepeat(Repeat::Context));
    a.until("repeat", |p| p.report.repeat == Repeat::Context).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    a.take_news();
    assert!(a.lowest >= 700, "{}", a.lowest);
    b.until("B sees it", |p| p.report.repeat == Repeat::Context).await;
    b.transfer("b", None);
    b.until("B plays on", |p| p.active() == "b" && p.report.is_playing).await;
    assert!(b.report.position_ms >= 700, "{}", b.report.position_ms);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_in_another_network_is_signed_out() {
    let server = Server::start().await;
    let mut a = Player::start(&server, "a", "Desk");
    a.until("listed", |p| server.state.lock().unwrap().devices.len() == 1 && !p.devices.is_empty()).await;
    {
        let mut s = server.state.lock().unwrap();
        s.devices.get_mut("a").unwrap().1["public_ip"] = json!("192.0.2.1");
        let can = json!({"can_be_player": true, "supports_logout": true});
        let far = json!({"name": "Attic", "can_play": true, "public_ip": "198.51.100.7", "capabilities": can});
        s.devices.insert("far".into(), ("gone".into(), far));
        s.tell("nobody");
    }
    a.until("A knows that it can be", |p| p.features.get("far").is_some_and(|f| f.supports_logout)).await;
    a.until("it is listed", |p| p.devices.len() == 2).await;
    a.engine.device(DeviceRequest::Logout("far".into()));
    a.until("it left", |p| p.devices.len() == 1 && p.features.is_empty()).await;
    assert_eq!(a.failures, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_comes_back_and_playback_goes_on() {
    let server = Server::start().await;
    server.state.lock().unwrap().old_tokens = 1;
    let (mut a, mut b) = both(&server).await;
    server.hang_up();
    b.until("B is back", |_| server.state.lock().unwrap().lines.len() == 2).await;
    a.engine.command(Command::Next);
    b.until("B sees what happened since", |p| p.song() == "s4" && p.active() == "a").await;
    assert!(a.report.is_playing && server.active().as_deref() == Some("a"));
    b.engine.command(Command::Pause);
    a.until("commands arrive again", |p| p.song() == "s4" && !p.report.is_playing).await;
    // Pings were answered in between.
    let connects = server.state.lock().unwrap().connects;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(server.state.lock().unwrap().connects, connects, "a quiet connection stays open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_does_nothing_sends_nothing() {
    let server = Server::start().await;
    let (_a, _b) = both(&server).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let before = server.state.lock().unwrap().calls.len();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let calls = server.state.lock().unwrap().calls.clone();
    assert_eq!(calls.len(), before, "{:?}", &calls[before..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_command_is_told_and_the_other_player_goes_on() {
    let server = Server::start().await;
    let (mut a, mut b) = both(&server).await;
    b.engine.command(Command::TransferTo { device: "nobody".into(), play: None });
    b.until("told", |p| p.failures == 1).await;
    let uri = Uri::playlist("gone");
    b.engine.command(Command::PlayContext { uri, start: None, shuffle: None });
    a.until("A could not play it", |p| p.failures == 1).await;
    assert!(a.report.is_playing && a.song() == "s3");
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_of_the_library_reach_the_interface() {
    let server = Server::start().await;
    let mut a = Player::start(&server, "a", "Desk");
    a.until("listed", |p| server.state.lock().unwrap().devices.len() == 1 && !p.devices.is_empty()).await;
    for uri in
        ["hm://collection/collection/someone/json", "hm://playlist/v2/playlist/p1", "hm://playlist/v2/playlist/p1"]
    {
        server.push(uri);
    }
    a.until("both told", |p| p.changes.len() >= 2).await;
    assert_eq!(a.changes, ["library", "p1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_401_refreshes_once_per_token_and_retries_with_retry_after() {
    let server = Server::start().await;
    {
        let mut s = server.state.lock().unwrap();
        s.old_tokens = 2;
        s.retry_after_401 = Some(1);
    }
    let line = Arc::new(Line { server: server.clone(), tokens: Mutex::new(0) });
    let (tx, rx) = mpsc::channel();
    let rhythm = Rhythm {
        ping: Duration::from_secs(30),
        patience: Duration::from_secs(5),
        first_wait: Duration::from_millis(20),
        longest_wait: Duration::from_millis(100),
    };
    let _dealer = gravify_engine::connect::dealer::Dealer::start(
        &tokio::runtime::Handle::current(),
        line.clone(),
        rhythm,
        move |news| {
            let _ = tx.send(news);
        },
    );
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut online = false;
    while Instant::now() < deadline {
        if let Ok(gravify_engine::connect::dealer::News::Online(_)) = rx.recv_timeout(Duration::from_millis(50)) {
            online = true;
            break;
        }
    }
    assert!(online, "dealer stopped after repeated 401 instead of retrying");
    let s = server.state.lock().unwrap();
    assert_eq!(s.connects, 3, "expected 2 refused + 1 accepted connect");
    assert_eq!(*line.tokens.lock().unwrap(), 2, "must refresh once per refused token");
    assert!(
        s.connect_times[1].duration_since(s.connect_times[0]) >= Duration::from_millis(900),
        "must honor Retry-After on 401"
    );
    assert!(
        s.connect_times[2].duration_since(s.connect_times[1]) >= Duration::from_millis(900),
        "must honor Retry-After on second 401"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn same_refused_token_is_refreshed_only_once_and_revoked_session_stops() {
    struct StaticTokenNet {
        port: u16,
        refreshes: Mutex<u32>,
        revoke: std::sync::atomic::AtomicBool,
    }
    impl Net for StaticTokenNet {
        fn dealer(&self) -> Reply<'_, String> {
            Box::pin(async { Ok(format!("ws://127.0.0.1:{}", self.port)) })
        }
        fn token(&self, refused: Option<String>) -> Reply<'_, String> {
            if refused.is_some() {
                *self.refreshes.lock().unwrap() += 1;
                if self.revoke.load(std::sync::atomic::Ordering::SeqCst) {
                    return Box::pin(async { Err(Refused { status: Some(401), retry_after: None, revoked: true }) });
                }
            }
            Box::pin(async { Ok("same".to_string()) })
        }
        fn send(&self, _call: Call) -> Reply<'_, Vec<u8>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    let server = Server::start().await;
    server.state.lock().unwrap().old_tokens = 10;
    let net = Arc::new(StaticTokenNet {
        port: server.port,
        refreshes: Mutex::new(0),
        revoke: std::sync::atomic::AtomicBool::new(false),
    });
    let rhythm = Rhythm {
        ping: Duration::from_secs(30),
        patience: Duration::from_secs(5),
        first_wait: Duration::from_millis(20),
        longest_wait: Duration::from_millis(40),
    };
    let dealer =
        gravify_engine::connect::dealer::Dealer::start(&tokio::runtime::Handle::current(), net.clone(), rhythm, |_| {});
    // A busy PC may need long for the first connection.
    for _ in 0..200 {
        if server.state.lock().unwrap().connects >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(dealer);
    assert!(server.state.lock().unwrap().connects >= 3, "must keep retrying with backoff");
    assert_eq!(*net.refreshes.lock().unwrap(), 1, "must not refresh the same refused token more than once");

    // Revoked session stops immediately without further retries. Use a fresh server so
    // an in-flight connection from the aborted first dealer cannot race with the count.
    let revoked_server = Server::start().await;
    revoked_server.state.lock().unwrap().old_tokens = 10;
    let revoked_net = Arc::new(StaticTokenNet {
        port: revoked_server.port,
        refreshes: Mutex::new(0),
        revoke: std::sync::atomic::AtomicBool::new(true),
    });
    let dealer = gravify_engine::connect::dealer::Dealer::start(
        &tokio::runtime::Handle::current(),
        revoked_net.clone(),
        rhythm,
        |_| {},
    );
    for _ in 0..200 {
        if *revoked_net.refreshes.lock().unwrap() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Time in which it would come back several times.
    tokio::time::sleep(Duration::from_millis(400)).await;
    drop(dealer);
    assert_eq!(revoked_server.state.lock().unwrap().connects, 1, "revoked session must stop after refresh fails");
    assert_eq!(*revoked_net.refreshes.lock().unwrap(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_that_got_no_answer_is_tried_again() {
    struct Unlucky {
        port: u16,
        asked: Mutex<u32>,
    }
    impl Net for Unlucky {
        fn dealer(&self) -> Reply<'_, String> {
            Box::pin(async { Ok(format!("ws://127.0.0.1:{}", self.port)) })
        }
        fn token(&self, refused: Option<String>) -> Reply<'_, String> {
            let mut asked = self.asked.lock().unwrap();
            *asked += u32::from(refused.is_some());
            let answer = match *asked {
                0 => Ok("old".to_owned()),
                1 if refused.is_some() => Err(Refused::default()),
                1 => Ok("old".to_owned()),
                _ => Ok("good".to_owned()),
            };
            Box::pin(async { answer })
        }
        fn send(&self, _: Call) -> Reply<'_, Vec<u8>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }
    let server = Server::start().await;
    let net = Arc::new(Unlucky { port: server.port, asked: Mutex::new(0) });
    let rhythm = Rhythm {
        ping: Duration::from_secs(30),
        patience: Duration::from_secs(5),
        first_wait: Duration::from_millis(20),
        longest_wait: Duration::from_millis(40),
    };
    let (tx, rx) = mpsc::channel();
    let _dealer = gravify_engine::connect::dealer::Dealer::start(
        &tokio::runtime::Handle::current(),
        net.clone(),
        rhythm,
        move |news| drop(tx.send(news)),
    );
    let online = tokio::task::spawn_blocking(move || rx.recv_timeout(PATIENCE)).await.unwrap();
    assert!(matches!(online, Ok(gravify_engine::connect::dealer::News::Online(_))));
    assert_eq!(*net.asked.lock().unwrap(), 2);
}
