//! Spotify Connect: other devices see and control this player, and this player shows and controls them.
//!
//! [`Link`] decides and does no I/O: news and answers go in, [`Todo`]s come out. [`dealer`] listens, [`net`] sends,
//! [`cluster`] reads what others play, [`publish`] says what we play, [`command`] translates commands both ways.
//! The engine owns the link and carries out what it wants. Behavior and sources: `docs/spec/devices.md` section 9.

pub mod cluster;
pub mod command;
pub mod dealer;
pub mod message;
pub mod net;
pub mod publish;

use cluster::{Cluster, Info, PlayerState, Remote};
use command::Order;
use dealer::{News, Rhythm};
use gravify_api::HttpMethod;
use gravify_model::jam::{Push, Session};
use gravify_model::Uri;
use gravify_state::{Command, Device, DeviceFeatures, DeviceRequest, Event};
use message::{Message, Payload, Request};
use net::{Call, Net, Refused};
use publish::{Ours, Pace, Reason, Statement};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// How long the picker shows *connecting* when the other device does not answer.
const CONNECTING_MS: u64 = 15_000;
/// Dragging the slider sends the volume at most this often.
const VOLUME_GAP_MS: u64 = 200;
/// Several changes of the library that arrive together are told once.
const CHANGES_MS: u64 = 400;

/// A Jam that has taken a command passes it on to us within this time. Ours, `unconfirmed`.
const ECHO_MS: u64 = 5_000;
/// So many songs are added to the queue of a Jam one by one. More of them replace the queue.
const ONE_BY_ONE: usize = 20;
/// How long a Jam that has too much to do is left alone when it does not say so itself.
const JAM_REST_MS: u64 = 5_000;

/// Spotify can lose track of a device that plays. It is reminded, but not again and again.
const REMIND_MS: u64 = 60_000;

/// What the engine needs to take part in Connect.
pub struct Connect {
    pub net: Arc<dyn Net>,
    pub me: Info,
    pub rhythm: Rhythm,
}

/// Who plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Nobody,
    Us,
    Them,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// `claims` when it said that we are the device that plays.
    Report {
        claims: bool,
    },
    Look,
    Command,
    /// A command for the Jam.
    Jam,
    Volume,
    Transfer,
    Logout,
}

/// These live for a moment in a short list, so their size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Todo {
    /// Answered with [`Link::answered`].
    Send(Purpose, Call),
    Reply(String, bool),
    /// For our own player. With the key of the request that waits for an answer.
    Order(Option<String>, Order),
    /// Our own player does what the user asked for after all.
    Here(Command),
    /// Another device plays now, ours has to stop.
    Yield,
    /// [`Link::remote`] says something new.
    Remote,
    /// The other device has gone. This is what it played, paused and ready to go on here.
    Left(Box<Remote>),
    /// What the account played last, on a device that had gone before we came.
    Last(Box<Remote>),
    Tell(Event),
}

/// Where a command goes.
#[derive(Debug)]
pub enum Side {
    Here(Command),
    There(Vec<Todo>),
    /// The device that plays cannot do this.
    Nowhere,
}

pub struct Link {
    me: Info,
    session_seed: String,
    session_seq: u64,
    session: String,
    playback_seq: u64,
    playback_id: String,
    connection: Option<Arc<str>>,
    cluster: Cluster,
    remote: Option<Remote>,
    /// Whether Spotify has said who plays.
    met: bool,
    /// Spotify's clock minus ours.
    clock: i64,
    role: Role,
    /// We play, and Spotify has not confirmed it yet. What it says about others until then is old.
    claiming: bool,
    ours: Option<Ours>,
    started: Option<u64>,
    pace: Pace,
    reason: Reason,
    message_id: u32,
    reporting: bool,
    /// Sent as soon as Spotify knows what we play, because it hands that on.
    transfer: Option<Call>,
    /// Commands reach the other device in the order they were given, so one waits for the other.
    commands: VecDeque<(Purpose, Call)>,
    commanding: bool,
    jam: Option<Arc<Session>>,
    /// What the commands for the Jam stand for, the one on its way first. Together with the id of that Jam.
    asked: VecDeque<(Arc<str>, Command)>,
    /// The Jam does not want to be asked before this.
    jam_rests_until: u64,
    /// The Jam was given a command, and should have passed it on to us by then.
    echo_due: Option<u64>,
    /// The Jam does not do what we ask as its host, so our player does it again and the others follow that.
    unheard: bool,
    remind_after: u64,
    last_command: Option<(String, u64)>,
    connecting: Option<(Arc<str>, u64)>,
    last_transfer: HashMap<Arc<str>, u64>,
    volume: Option<f32>,
    volume_due: u64,
    volume_sending: bool,
    changes: Vec<Event>,
    changes_due: u64,
    devices: Arc<[Device]>,
    features: HashMap<Arc<str>, DeviceFeatures>,
}

fn derived_hex32(seed: &str, kind: u64, seq: u64) -> String {
    use std::hash::{Hash, Hasher};
    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    (seed, kind, seq, 0u8).hash(&mut h1);
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    (seed, kind, seq, 1u8).hash(&mut h2);
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

impl Link {
    /// `session` is any text that differs from start to start.
    pub fn new(me: Info, session: String) -> Self {
        let playback_id = derived_hex32(&session, 1, 0);
        Self {
            me,
            session_seed: session.clone(),
            session_seq: 0,
            session,
            playback_seq: 0,
            playback_id,
            connection: None,
            cluster: Cluster::default(),
            remote: None,
            met: false,
            clock: 0,
            role: Role::Nobody,
            claiming: false,
            ours: None,
            started: None,
            pace: Pace::default(),
            reason: Reason::NewConnection,
            message_id: 0,
            reporting: false,
            transfer: None,
            commands: VecDeque::new(),
            commanding: false,
            jam: None,
            asked: VecDeque::new(),
            jam_rests_until: 0,
            echo_due: None,
            unheard: false,
            remind_after: 0,
            last_command: None,
            connecting: None,
            last_transfer: HashMap::new(),
            volume: None,
            volume_due: 0,
            volume_sending: false,
            changes: Vec::new(),
            changes_due: 0,
            devices: [].into(),
            features: HashMap::new(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session
    }

    pub fn playback_id(&self) -> &str {
        &self.playback_id
    }

    fn rotate_session(&mut self) {
        self.session_seq += 1;
        self.session = derived_hex32(&self.session_seed, 0, self.session_seq);
    }

    fn rotate_playback(&mut self) {
        self.playback_seq += 1;
        self.playback_id = derived_hex32(&self.session_seed, 1, self.playback_seq);
    }

    /// The other device while one plays.
    pub fn remote(&self) -> Option<&Remote> {
        self.remote.as_ref()
    }

    /// The time by Spotify's clock.
    pub fn server_ms(&self, now: u64) -> u64 {
        now.saturating_add_signed(self.clock)
    }

    /// When [`Link::tick`] has something to do next.
    pub fn due(&self) -> Option<u64> {
        let report = self.pace.due().filter(|_| self.connection.is_some() && !self.reporting);
        let volume = self.volume.filter(|_| !self.volume_sending).map(|_| self.volume_due);
        let changes = (!self.changes.is_empty()).then_some(self.changes_due);
        let connecting = self.connecting.as_ref().map(|c| c.1);
        [report, volume, changes, connecting, self.echo_due].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: u64) -> Vec<Todo> {
        let mut out = Vec::new();
        if self.connection.is_some() && !self.reporting && self.pace.due().is_some_and(|due| due <= now) {
            if self.role == Role::Us && !self.has_song() {
                // The name is on its way, and brings another report with it.
                self.pace.forget();
            } else {
                self.pace.take(now);
                self.report(now, &mut out);
            }
        }
        if !self.volume_sending && self.volume_due <= now {
            if let (Some(volume), Some(remote)) = (self.volume.take(), &self.remote) {
                self.volume_sending = true;
                self.volume_due = now + VOLUME_GAP_MS;
                out.push(Todo::Send(Purpose::Volume, command::send_volume(&self.me.id, &remote.device.id, volume)));
            }
        }
        if !self.changes.is_empty() && self.changes_due <= now {
            out.extend(self.changes.drain(..).map(Todo::Tell));
        }
        if self.connecting.as_ref().is_some_and(|c| c.1 <= now) {
            self.connecting = None;
        }
        if self.echo_due.take_if(|due| *due <= now).is_some() {
            gravify_log::note!("connect", "the Jam did not pass on what we sent");
            self.not_heard();
            // What was shown in advance has not happened.
            out.extend([Todo::Remote, Todo::Tell(Event::Social(Push::Refresh))]);
        }
        self.tell_devices(&mut out);
        out
    }

    fn tell_devices(&mut self, out: &mut Vec<Todo>) {
        // Before the list, so that a device never appears without what is known of it.
        let features = cluster::features(&self.cluster, &self.me);
        if features != self.features {
            self.features = features.clone();
            out.push(Todo::Tell(Event::DeviceFeatures(features)));
        }
        let connecting = self.connecting.as_ref().map(|c| &*c.0);
        let list = cluster::devices(&self.cluster, &self.me, connecting, &self.last_transfer);
        if list[..] != self.devices[..] {
            self.devices = list.into();
            out.push(Todo::Tell(Event::Devices(self.devices.clone())));
        }
    }

    fn ask(&mut self, reason: Reason, now: u64) {
        // A new connection or a private session switch keeps its reason over state/volume updates.
        let keep = self.pace.due().is_some()
            && matches!(self.reason, Reason::NewConnection | Reason::PrivateSessionChanged)
            && reason != Reason::NewConnection;
        if !keep {
            self.reason = reason;
        }
        self.pace.ask(now);
    }

    fn has_song(&self) -> bool {
        self.ours.as_ref().is_some_and(|o| o.report.playing.is_some())
    }

    fn plays(&self) -> bool {
        self.ours.as_ref().is_some_and(|o| o.report.is_playing)
    }

    fn report(&mut self, now: u64, out: &mut Vec<Todo>) {
        let claims = self.role == Role::Us;
        self.message_id += 1;
        let statement = Statement {
            me: &self.me,
            reason: self.reason,
            message_id: self.message_id,
            ours: self.ours.as_ref().filter(|_| claims),
            clock: self.clock,
            now_ms: now,
            started_ms: self.started,
            last_command: self.last_command.as_ref(),
            session: &self.session,
            playback_id: &self.playback_id,
        };
        let call = Call {
            method: HttpMethod::Put,
            path: format!("/connect-state/v1/devices/{}", self.me.id),
            body: Some(publish::body(&statement)),
            connection: self.connection.clone(),
        };
        self.reporting = true;
        out.push(Todo::Send(Purpose::Report { claims }, call));
    }

    /// What our own player does now. Called after every change, not to pass the time.
    pub fn publish(&mut self, ours: Ours, now: u64) -> Vec<Todo> {
        let mut out = Vec::new();
        let volume = publish::wire_volume(ours.report.volume.unwrap_or(1.0));
        let louder = std::mem::replace(&mut self.me.volume, volume) != volume;
        // While another device plays, ours may take a moment to fall silent. That is no wish to play.
        if ours.report.is_playing && self.role == Role::Nobody {
            self.claim(now, &mut out);
        }
        // The names of coming songs are not sent, so their arrival is no news.
        let known = self.ours.as_ref().is_some_and(|o| o.says_the_same(&ours));
        let jumps = !known && self.ours.as_ref().is_some_and(|o| o.only_jumps_to(&ours));
        self.renew_ids(&ours);
        self.ours = Some(ours);
        if known {
            return out;
        }
        if self.role == Role::Us && jumps {
            if self.pace.due().is_none() {
                self.reason = Reason::PlayerStateChanged;
            }
            self.pace.ask_for_jump(now);
        } else if self.role == Role::Us {
            self.ask(Reason::PlayerStateChanged, now);
        } else if louder {
            self.ask(Reason::VolumeChanged, now);
        }
        out
    }

    /// Every start of a song has an id of its own, and every context a session.
    fn renew_ids(&mut self, ours: &Ours) {
        let prev = self.ours.as_ref();
        let prev_track = prev.and_then(|o| o.report.playing.as_ref()).map(|p| (p.uid.clone(), p.item.uri().clone()));
        let next_track = ours.report.playing.as_ref().map(|p| (p.uid.clone(), p.item.uri().clone()));
        let prev_ctx = prev.and_then(|o| o.report.context.as_ref()).map(|c| c.uri.clone());
        let next_ctx = ours.report.context.as_ref().map(|c| c.uri.clone());
        let prev_starts = prev.map_or(0, |o| o.starts);
        let had_song = prev.is_some_and(|o| o.report.playing.is_some());
        let new_track =
            next_track.is_some() && (prev_track != next_track || (ours.starts > 0 && prev_starts != ours.starts));
        let new_context = prev_ctx != next_ctx && next_ctx.is_some();
        if new_context && had_song {
            self.rotate_session();
        }
        if new_track {
            self.rotate_playback();
        }
    }

    pub fn private_session(&mut self, on: bool, now: u64) {
        if std::mem::replace(&mut self.me.private, on) != on {
            // Leaving a private session mid-song rotates playback_id so observers treat it as a fresh public play.
            if !on && self.role == Role::Us && self.has_song() {
                self.rotate_playback();
            }
            self.ask(Reason::PrivateSessionChanged, now);
        }
    }

    /// We are the device that plays from now on, even while the first song still loads.
    pub fn claim(&mut self, now: u64, out: &mut Vec<Todo>) {
        if self.role != Role::Us {
            // Said also when it is paused: without this Spotify leaves playback where it was.
            self.rotate_session();
            self.rotate_playback();
            (self.role, self.claiming, self.started) = (Role::Us, true, Some(now));
            self.ask(Reason::PlayerStateChanged, now);
            if self.remote.take().is_some() {
                out.push(Todo::Remote);
            }
        }
    }

    pub fn news(&mut self, news: News, now: u64) -> Vec<Todo> {
        let mut out = Vec::new();
        match news {
            News::Online(id) => {
                out.push(Todo::Tell(Event::Social(gravify_model::jam::Push::Connected(self.me.id.clone()))));
                self.connection = Some(id);
                self.reporting = false;
                // What was lost may have been lost with the line.
                self.unheard = false;
                self.reason = Reason::NewConnection;
                if self.role == Role::Us && !self.plays() {
                    // Somebody else may have started in the meantime.
                    self.pace.forget();
                    let path = format!("/connect-state/v1/cluster?device_id={}", self.me.id);
                    let call = Call { method: HttpMethod::Get, path, body: None, connection: self.connection.clone() };
                    out.push(Todo::Send(Purpose::Look, call));
                } else {
                    self.pace.ask_now(now);
                    out.extend(self.tick(now));
                }
            }
            News::Offline => {
                self.connection = None;
                self.reporting = false;
            }
            News::Message(m) => self.message(m, now, &mut out),
            News::Request(r) => self.request(r, &mut out, now),
        }
        self.tell_devices(&mut out);
        out
    }

    fn request(&mut self, r: Request, out: &mut Vec<Todo>, now: u64) {
        let order = match &r.payload {
            Some(Payload::Json(v)) if r.ident.ends_with("connect-state/v1/player/command") => {
                self.echo_due = None;
                let from = cluster::field(v, "sent_by_device_id").as_str().unwrap_or("").to_owned();
                self.last_command = Some((from, cluster::number(cluster::field(v, "message_id"))));
                // A transfer does not say that the song is still loading. Its position stands still until then.
                let player = &self.cluster.player;
                let clock = if player.buffering { player.timestamp_ms } else { self.server_ms(now) };
                let asked = cluster::field(v, "command");
                let order = command::read(asked, clock);
                let name: String = cluster::field(asked, "endpoint").as_str().unwrap_or("nothing").into();
                let known = if order.is_some() { "" } else { ", which is not understood" };
                gravify_log::note!("connect", "the command {}{known}", crate::said::word(&name));
                order
            }
            _ => None,
        };
        match order {
            Some(order) => out.push(Todo::Order(Some(r.key), order)),
            // A ping only asks whether we are there.
            None => out.push(Todo::Reply(r.key, r.ident.ends_with("connect-state/v1/ping"))),
        }
    }

    fn message(&mut self, m: Message, now: u64, out: &mut Vec<Todo>) {
        let topic = m.uri.strip_prefix("hm://").unwrap_or(&m.uri);
        if topic.starts_with("social-connect/") {
            let value = match m.payload {
                Some(Payload::Json(value)) => Some(value),
                Some(Payload::Bytes(bytes)) => serde_json::from_slice(&bytes).ok(),
                None => Some(serde_json::Value::Null),
            };
            let word = |v: &serde_json::Value| {
                ["userMessage", "reason"].iter().find_map(|key| Some(cluster::field(v, key).as_str()?.to_owned()))
            };
            if let Some(word) = value.as_ref().and_then(word) {
                gravify_log::note!("connect", "the Jam says {}", crate::said::word(&word));
            }
            let event = value.and_then(|value| gravify_api::client::social::push(topic, &value, &self.me.id));
            if let Some(event) = event {
                out.push(Todo::Tell(Event::Social(event)));
            }
            return;
        }
        if !m.uri.starts_with("hm://") {
            return;
        }
        match (topic, m.payload) {
            ("connect-state/v1/cluster", Some(Payload::Json(v))) => {
                if let Some(cluster) = Cluster::read(&v) {
                    self.look(cluster, now, out);
                }
            }
            ("connect-state/v1/connect/volume", Some(payload)) => {
                let volume = command::read_volume(&payload);
                out.extend(volume.map(|v| Todo::Order(None, Order::Command(Command::SetVolume(v)))));
            }
            (topic, Some(Payload::Bytes(bytes))) if topic.starts_with("playback-settings/") => {
                let told = gravify_api::list_shuffle::pushed(topic, &bytes);
                out.extend(told.map(|one| Todo::Tell(Event::ListShuffle(one))));
            }
            (topic, _) => {
                let Some(change) = changed(topic) else { return };
                if self.changes.is_empty() {
                    self.changes_due = now + CHANGES_MS;
                }
                let same = |e: &Event| match (e, &change) {
                    (Event::LibraryChanged, Event::LibraryChanged) => true,
                    (Event::PlaylistChanged(a), Event::PlaylistChanged(b)) => a == b,
                    _ => false,
                };
                if !self.changes.iter().any(same) {
                    self.changes.push(change);
                }
            }
        }
    }

    pub fn answered(&mut self, purpose: Purpose, answer: Result<Vec<u8>, Refused>, now: u64) -> Vec<Todo> {
        let mut out = Vec::new();
        match (purpose, answer) {
            (Purpose::Report { claims }, Ok(body)) => {
                self.reporting = false;
                self.pace.worked();
                if claims {
                    self.claiming = false;
                }
                if self.pace.due().is_none() {
                    self.reason = Reason::PlayerStateChanged;
                }
                self.read(&body, now, &mut out);
                if claims {
                    out.extend(self.transfer.take().map(|call| Todo::Send(Purpose::Transfer, call)));
                }
            }
            (Purpose::Report { .. }, Err(why)) => {
                self.reporting = false;
                self.pace.failed(&why, now);
                if self.transfer.take().is_some() {
                    self.transfer_failed(&mut out);
                }
            }
            (Purpose::Look, answer) => {
                match answer {
                    Ok(body) => self.read(&body, now, &mut out),
                    // Better to give the role up than to take it from somebody who plays.
                    Err(_) => self.role = Role::Nobody,
                }
                self.reason = Reason::NewConnection;
                self.pace.ask_now(now);
            }
            (Purpose::Volume, answer) => {
                self.volume_sending = false;
                out.extend(answer.is_err().then_some(Todo::Tell(Event::PlayerFailed)));
            }
            (Purpose::Command, answer) => {
                self.commanding = false;
                out.extend(answer.is_err().then_some(Todo::Tell(Event::PlayerFailed)));
                self.send_command(&mut out);
            }
            (Purpose::Jam, answer) => {
                self.commanding = false;
                self.jam_answered(answer, now, &mut out);
                self.send_command(&mut out);
            }
            (Purpose::Transfer, Err(_)) => self.transfer_failed(&mut out),
            // The list shows what came of it.
            (Purpose::Transfer, Ok(_)) | (Purpose::Logout, _) => {}
        }
        self.tell_devices(&mut out);
        out
    }

    fn transfer_failed(&mut self, out: &mut Vec<Todo>) {
        self.connecting = None;
        out.push(Todo::Tell(Event::PlayerFailed));
    }

    fn read(&mut self, body: &[u8], now: u64, out: &mut Vec<Todo>) {
        if let Some(cluster) = serde_json::from_slice(body).ok().as_ref().and_then(Cluster::read) {
            self.look(cluster, now, out);
        }
    }

    /// Everything that follows from who plays by Spotify's account.
    fn look(&mut self, cluster: Cluster, now: u64, out: &mut Vec<Todo>) {
        if cluster.sent_ms > 0 {
            if cluster.sent_ms < self.cluster.sent_ms {
                return;
            }
            self.clock = cluster.sent_ms as i64 - now as i64;
        }
        self.cluster = cluster;
        let active = self.cluster.active.as_ref();
        let them = active.filter(|id| **id != self.me.id).and_then(|id| self.cluster.device(id)).cloned();
        if self.connecting.as_ref().is_some_and(|c| Some(&c.0) == active) {
            self.connecting = None;
        }
        if self.role == Role::Us && self.claiming {
            return;
        }
        if let Some(device) = them {
            self.met = true;
            if self.role != Role::Them {
                // Also when nothing plays here yet: a song may be on its way, or wait until Spotify gives it out.
                out.push(Todo::Yield);
            }
            if self.role == Role::Us {
                self.started = None;
                // Spotify knows it already, and refuses to be told.
                self.pace.forget();
                self.reason = Reason::PlayerStateChanged;
            }
            self.role = Role::Them;
            let player = self.cluster.player.clone();
            let same = self.remote.as_ref().is_some_and(|r| r.device == device && r.player == player);
            self.remote = Some(Remote { device, player });
            if !same {
                out.push(Todo::Remote);
            }
            return;
        }
        let ours = active.is_some_and(|id| *id == self.me.id);
        let first = !std::mem::replace(&mut self.met, true);
        let song = |p: &PlayerState| p.track.as_ref().is_some_and(|s| s.real && !s.ad);
        // Spotify may have forgotten the song together with the device.
        let last = Some(&self.cluster.player).filter(|p| song(p)).cloned();
        if let Some(mut remote) = self.remote.take() {
            remote.player = last.unwrap_or(remote.player);
            if ours || !song(&remote.player) {
                out.push(Todo::Remote);
            } else {
                out.push(Todo::Left(Box::new(remote.left_to(&self.me, self.server_ms(now)))));
            }
        } else if let Some(player) = last.filter(|_| first && self.role == Role::Nobody) {
            let remote = Remote { device: self.me.clone(), player };
            out.push(Todo::Last(Box::new(remote.left_to(&self.me, self.server_ms(now)))));
        }
        self.role = match self.role {
            Role::Us if ours => Role::Us,
            Role::Us if self.plays() => {
                if now >= self.remind_after {
                    self.remind_after = now + REMIND_MS;
                    self.ask(Reason::PlayerStateChanged, now);
                }
                Role::Us
            }
            _ => Role::Nobody,
        };
    }

    /// Whether our player may do what another device asks. While somebody else plays it may only take over.
    pub fn accepts(&self, order: &Order) -> bool {
        let quiet = matches!(order, Order::Take(_) | Order::Command(Command::Resume | Command::SetVolume(_)));
        self.role != Role::Them || quiet
    }

    fn send_command(&mut self, out: &mut Vec<Todo>) {
        if !self.commanding {
            if let Some((purpose, mut call)) = self.commands.pop_front() {
                self.commanding = true;
                if purpose == Purpose::Jam {
                    // The line may be another one by now.
                    call.connection = self.connection.clone();
                }
                out.push(Todo::Send(purpose, call));
            }
        }
    }

    /// Decides who carries out a command of the user.
    pub fn command(&mut self, command: Command, now: u64) -> Side {
        if let Command::TransferTo { device, play } = &command {
            return self.transfer_to(device.clone(), *play, now);
        }
        let Some(remote) = &self.remote else { return self.ask_jam(command, now) };
        if !remote.device.controllable {
            return Side::Nowhere;
        }
        if let Command::SetVolume(volume) = command {
            if remote.device.fixed_volume {
                return Side::Nowhere;
            }
            self.volume = Some(volume);
            return Side::There(self.tick(now));
        }
        let Some(words) = command::words(&command, remote) else { return Side::Nowhere };
        let calls = words.into_iter().map(|w| (Purpose::Command, command::send(&self.me.id, &remote.device.id, w)));
        self.commands.extend(calls);
        let mut out = Vec::new();
        self.send_command(&mut out);
        Side::There(out)
    }

    /// The Jam we are in, whenever something is new about it.
    pub fn jam(&mut self, jam: Option<Arc<Session>>) {
        let jam = jam.filter(|j| j.active);
        let about = |j: &Session| (j.id.clone(), j.host, j.remote, j.redirect, j.queue_only);
        let (was, is) = (self.jam.as_deref().map(about), jam.as_deref().map(about));
        if was.as_ref().map(|w| &w.0) != is.as_ref().map(|i| &i.0) {
            self.drop_asked();
            (self.echo_due, self.unheard, self.jam_rests_until) = (None, false, 0);
        }
        if let Some(j) = jam.as_deref().filter(|_| was != is) {
            gravify_log::note!(
                "connect",
                "in a Jam as {}, {}, redirect {:?}: commands go to {}{}",
                if j.host { "host" } else { "guest" },
                if j.remote { "each at home" } else { "in one place" },
                j.redirect,
                if j.redirects() { "the Jam" } else { "our player" },
                if j.queue_only { ", guests may only add songs" } else { "" }
            );
        } else if was.is_some() && is.is_none() {
            gravify_log::note!("connect", "in no Jam any more");
        }
        self.jam = jam;
    }

    /// Our player would play. In a Jam the service decides that instead and tells everybody, us too, so that nobody
    /// drifts away from the others. Everybody has a volume of their own.
    fn ask_jam(&mut self, command: Command, now: u64) -> Side {
        let own = matches!(command, Command::SetVolume(_) | Command::StartJam);
        let Some(jam) = self.jam.clone().filter(|_| !own) else { return Side::Here(command) };
        let adds = matches!(command, Command::AddToQueue(_) | Command::InsertIntoQueue { .. });
        if jam.is_locked() && !adds {
            gravify_log::note!("connect", "the host of the Jam does not allow that");
            return Side::Nowhere;
        }
        if !jam.redirects() || self.unheard {
            return Side::Here(command);
        }
        if self.connection.is_none() {
            // Nothing comes back without the line. The others find the host where it is then, a guest would be lost,
            // but everybody can make their own music stop.
            let here = jam.host || matches!(command, Command::Pause | Command::Resume);
            return if here { Side::Here(command) } else { Side::Nowhere };
        }
        if now < self.jam_rests_until {
            return if jam.host { Side::Here(command) } else { Side::Nowhere };
        }
        // The queue we know may be older than that of the Jam, so it is only replaced when it has to be.
        let commands: Vec<Command> = match command {
            Command::AddToQueue(items) | Command::InsertIntoQueue { items, before: None }
                if items.len() <= ONE_BY_ONE =>
            {
                items.iter().map(|uri| Command::AddToQueue([uri.clone()].into())).collect()
            }
            command => vec![command],
        };
        if commands.is_empty() {
            return Side::There(Vec::new());
        }
        let us = self.us(now);
        for command in commands {
            // Each is one word: `us` takes several options at a time.
            let Some(word) = command::words(&command, &us).and_then(|w| w.into_iter().next()) else {
                return Side::Nowhere;
            };
            let what = cluster::field(&word, "endpoint").as_str().unwrap_or("");
            gravify_log::note!("connect", "sent to the Jam: {}", crate::said::word(what));
            self.commands.push_back((Purpose::Jam, command::send_to_jam(&self.me.id, &jam.id, word)));
            self.asked.push_back((jam.id.clone(), command));
        }
        self.echo_due = Some(now + ECHO_MS);
        let mut out = Vec::new();
        self.send_command(&mut out);
        Side::There(out)
    }

    /// Our own player the way others see it, for commands that name its rows.
    fn us(&self, now: u64) -> Remote {
        let ours = self.ours.clone().unwrap_or_default();
        let state = publish::player_state(&ours, now, self.clock, &self.session, &self.playback_id);
        Remote { device: Info { sets_options: true, ..self.me.clone() }, player: PlayerState::read(&state) }
    }

    fn jam_answered(&mut self, answer: Result<Vec<u8>, Refused>, now: u64, out: &mut Vec<Todo>) {
        let Some((of, command)) = self.asked.pop_front() else { return };
        if self.jam.as_ref().is_none_or(|j| j.id != of) {
            return;
        }
        let body = |body: &[u8]| serde_json::from_slice::<serde_json::Value>(body).unwrap_or_default();
        let lost = match answer.as_deref().map(body) {
            Ok(said) => {
                let status = cluster::field(&said, "status").as_str().unwrap_or("nothing");
                gravify_log::note!("connect", "the Jam has it and says {}", crate::said::word(status));
                status == "DEVICE_NOT_FOUND"
            }
            Err(why) => {
                gravify_log::note!("connect", "the Jam did not take it, status {:?}", why.status);
                let gone = matches!(why.status, Some(404 | 410));
                if gone {
                    out.push(Todo::Tell(Event::Social(Push::Refresh)));
                }
                if why.status == Some(429) {
                    self.jam_rests_until = now + why.retry_after.map_or(JAM_REST_MS, |d| d.as_millis() as u64);
                }
                if !self.is_host() && (gone || why.wants_rest()) {
                    // It would refuse the others as well.
                    self.drop_asked();
                }
                // Without an answer, or when the service failed, it may have been passed on all the same.
                if self.is_host() && why.status.is_none_or(|s| s >= 500) {
                    self.echo_due = None;
                    self.not_heard();
                    return out.push(Todo::Tell(Event::PlayerFailed));
                }
                true
            }
        };
        if !lost {
            return;
        }
        self.echo_due = None;
        // Another device of the host may play by now, and ours has to stay silent then.
        if self.is_host() && self.remote.is_none() {
            let rest = self.asked.drain(..).map(|(_, command)| command);
            out.extend(std::iter::once(command).chain(rest).map(Todo::Here));
            self.not_heard();
        } else {
            self.not_heard();
            out.push(Todo::Tell(Event::PlayerFailed));
        }
    }

    fn is_host(&self) -> bool {
        self.jam.as_ref().is_some_and(|j| j.host)
    }

    /// Forgets what waits for its turn with the Jam. One that is on its way is still answered.
    fn drop_asked(&mut self) {
        let waiting = self.commands.iter().filter(|(purpose, _)| *purpose == Purpose::Jam).count();
        self.asked.truncate(self.asked.len() - waiting.min(self.asked.len()));
        self.commands.retain(|(purpose, _)| *purpose != Purpose::Jam);
    }

    /// The others follow the player of the host, so that one may go on by itself. A guest who did would be alone.
    fn not_heard(&mut self) {
        if self.is_host() {
            gravify_log::note!("connect", "our player is asked itself from now on, as the host");
            self.unheard = true;
            self.drop_asked();
        }
    }

    fn transfer_to(&mut self, device: Arc<str>, play: Option<bool>, now: u64) -> Side {
        let here = device == self.me.id;
        if here && self.role != Role::Them {
            return match play {
                Some(true) => Side::Here(Command::Resume),
                _ => Side::There(Vec::new()),
            };
        }
        if !here && self.cluster.device(&device).is_none_or(|d| !d.can_play) {
            return Side::Nowhere;
        }
        let mut out = Vec::new();
        let call = command::send_transfer(&self.me.id, &device, play);
        self.last_transfer.insert(device.clone(), now);
        self.connecting = Some((device, now + CONNECTING_MS));
        if self.role != Role::Them && self.has_song() {
            // Spotify hands on what it knows of us, so it has to know the latest.
            self.claim(now, &mut out);
            self.pace.ask_now(now);
            self.transfer = Some(call);
            out.extend(self.tick(now));
        } else {
            out.push(Todo::Send(Purpose::Transfer, call));
            self.tell_devices(&mut out);
        }
        Side::There(out)
    }

    /// What the picker asks for a device. The list may have changed since it was drawn.
    pub fn device(&self, request: &DeviceRequest) -> Vec<Todo> {
        match request {
            DeviceRequest::Logout(id) => {
                let ready = self.devices.iter().any(|d| d.id == *id && !d.local && d.other_network)
                    && self.features.get(id).is_some_and(|f| f.supports_logout);
                let call = || Todo::Send(Purpose::Logout, command::send_logout(&self.me.id, id));
                ready.then(call).into_iter().collect()
            }
            // We do not discover devices on the local network, so protocol choice is never offered.
            DeviceRequest::Prefer { .. } => Vec::new(),
        }
    }

    /// What to send when the app closes.
    pub fn leave(&mut self) -> Vec<Call> {
        let Some(connection) = self.connection.take() else { return Vec::new() };
        let path = format!("/connect-state/v1/devices/{}", self.me.id);
        let call = |method, path| Call { method, path, body: None, connection: Some(connection.clone()) };
        let mut out = Vec::new();
        if self.role == Role::Us {
            out.push(call(HttpMethod::Put, format!("{path}/inactive?notify=true")));
        }
        out.push(call(HttpMethod::Delete, path));
        out
    }
}

/// What a message about the library or a playlist means for the interface.
fn changed(topic: &str) -> Option<Event> {
    if topic.starts_with("collection/") {
        return Some(Event::LibraryChanged);
    }
    let mut parts = topic.strip_prefix("playlist/")?.split(['/', '?']);
    while let Some(part) = parts.next() {
        match part {
            "rootlist" => return Some(Event::LibraryChanged),
            "playlist" => {
                let id = parts.next().filter(|id| !id.is_empty())?;
                return Some(Event::PlaylistChanged(Uri::playlist(id)));
            }
            // A person can be called anything.
            "user" => drop(parts.next()),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::cluster::tests::{device, playing_on};
    use super::*;
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    use gravify_state::{Repeat, Shuffle, StartAt};
    use serde_json::{json, Value};
    use std::time::Duration;

    #[test]
    fn social_messages_use_the_current_device_and_decode_json_and_bytes() {
        use gravify_model::jam::Push;
        let mut l = link();
        assert!(online(&mut l, 0)
            .iter()
            .any(|t| matches!(t,Todo::Tell(Event::Social(Push::Connected(id))) if id.as_ref()=="me")));
        let value = json!({"userMessage":"PERMISSIONS_RESTRICTED_GENERIC"});
        for payload in [Payload::Bytes(value.to_string().into_bytes()), Payload::Json(value)] {
            let events = l.news(
                News::Message(Message {
                    uri: "hm://social-connect/v2/session_messages".into(),
                    payload: Some(payload),
                }),
                1,
            );
            assert!(events.iter().any(|t| matches!(t, Todo::Tell(Event::Social(Push::Restricted)))));
        }
    }

    fn link() -> Link {
        Link::new(publish::describe("me", "gravify"), "s".into())
    }

    fn online(l: &mut Link, now: u64) -> Vec<Todo> {
        l.news(News::Online("c1".into()), now)
    }

    #[test]
    fn a_part_that_is_repeated_for_an_hour_does_not_send_a_report_each_time() {
        let mut l = link();
        body(&online(&mut l, 0));
        answer(&mut l, false, &cluster("", 1_000_000), 50);
        let mut ours = publish::tests::ours(true);
        l.publish(ours.clone(), 1_000);
        body(&l.tick(1_100));
        answer(&mut l, true, &cluster("me", 1_001_200), 1_200);
        let (mut sent, mut soon, mut now) = (0, 0, 10_000);
        while now < 10_000 + 3_600_000 {
            // Two seconds, again and again.
            ours.at_ms = now;
            l.publish(ours.clone(), now);
            for at in [now + 100, now + 1_100] {
                if l.due().is_some_and(|due| due <= at) && !l.tick(at).is_empty() {
                    answer(&mut l, true, &cluster("me", 1_000_000 + at), at + 50);
                    sent += 1;
                    soon += u32::from(at < 25_000);
                }
            }
            now += 2_000;
        }
        assert_eq!(soon, 8, "a few jumps are told at once");
        assert!((300..=375).contains(&sent), "{sent} in an hour");
        // Something that is more than a jump goes out at once.
        ours.report.is_playing = false;
        l.publish(ours, now);
        assert!(l.due().unwrap() <= now + 1_000);
    }

    #[test]
    fn a_private_session_is_known_from_the_first_word_on_and_changes_during_a_song() {
        let me = Info { private: true, ..publish::describe("me", "gravify") };
        let mut l = Link::new(me, "s".into());
        let first = body(&online(&mut l, 0));
        assert_eq!((&first["put_state_reason"], &first["device"]["device_info"]["is_private_session"]), {
            (&json!("NEW_CONNECTION"), &json!(true))
        });
        answer(&mut l, false, &cluster("", 1_000_000), 50);

        l.publish(publish::tests::ours(true), 1_000);
        let song = body(&l.tick(1_100));
        answer(&mut l, true, &cluster("me", 1_001_200), 1_200);
        l.private_session(false, 3_000);
        // Something else happens before it was said.
        let mut later = publish::tests::ours(true);
        later.at_ms += 3_000;
        l.publish(later, 3_020);
        let open = body(&l.tick(3_100));
        assert_eq!(open["put_state_reason"], "PRIVATE_SESSION_CHANGED");
        assert_eq!(open["device"]["device_info"]["is_private_session"], false);
        let id = |v: &Value| v["device"]["player_state"]["playback_id"].as_str().unwrap().to_owned();
        assert_ne!(id(&open), id(&song), "what follows is a play of its own");
        assert_eq!(id(&open), l.playback_id());
        let started = |v: &Value| v["started_playing_at"].as_str().unwrap().parse::<u64>().unwrap();
        assert!(started(&open).abs_diff(started(&song)) < 100, "only the clock was corrected");
    }

    #[test]
    fn a_repeated_song_gets_a_new_playback_id_and_a_new_context_a_new_session() {
        let mut l = link();
        let mut ours = publish::tests::ours(true);
        l.publish(ours.clone(), 0);
        let ids = |l: &Link| (l.session_id().to_owned(), l.playback_id().to_owned());
        let first = ids(&l);
        l.publish(ours.clone(), 10);
        assert_eq!(ids(&l), first);
        ours.starts += 1;
        l.publish(ours.clone(), 20);
        let again = ids(&l);
        assert!(again.0 == first.0 && again.1 != first.1);
        ours.report.context.as_mut().unwrap().uri = Uri::album("another");
        l.publish(ours, 30);
        assert_ne!(ids(&l).0, first.0);
    }

    /// A cluster in which `active` plays, sent at `sent` by Spotify's clock.
    fn cluster(active: &str, sent: u64) -> Value {
        let mut v = playing_on("them");
        v["devices"]["me"] = device("gravify");
        v["active_device_id"] = json!(active);
        v["server_timestamp_ms"] = json!(sent.to_string());
        v
    }

    fn push(l: &mut Link, v: Value, now: u64) -> Vec<Todo> {
        let payload = Some(Payload::Json(json!({ "cluster": v })));
        l.news(News::Message(Message { uri: "hm://connect-state/v1/cluster".into(), payload }), now)
    }

    fn answer(l: &mut Link, claims: bool, v: &Value, now: u64) -> Vec<Todo> {
        l.answered(Purpose::Report { claims }, Ok(v.to_string().into_bytes()), now)
    }

    fn sent(todos: &[Todo]) -> Vec<(Purpose, &Call)> {
        todos.iter().filter_map(|t| if let Todo::Send(p, c) = t { Some((*p, c)) } else { None }).collect()
    }

    fn body(todos: &[Todo]) -> Value {
        sent(todos)[0].1.body.clone().unwrap()
    }

    fn has_yield(todos: &[Todo]) -> bool {
        todos.iter().any(|t| matches!(t, Todo::Yield))
    }

    fn play(l: &mut Link, playing: bool, now: u64) -> Vec<Todo> {
        l.publish(Ours { at_ms: now, ..publish::tests::ours(playing) }, now)
    }

    /// Registered and nobody plays.
    fn ready() -> Link {
        let mut l = link();
        online(&mut l, 0);
        answer(&mut l, false, &cluster("", 1_000_000), 100);
        l
    }

    /// Registered and "them" plays.
    fn listening() -> Link {
        let mut l = ready();
        push(&mut l, cluster("them", 1_001_000), 1000);
        l
    }

    /// We play and Spotify knows it.
    fn active() -> Link {
        let mut l = ready();
        play(&mut l, true, 2000);
        assert!(!l.tick(2100).is_empty());
        answer(&mut l, true, &cluster("me", 1_002_200), 2200);
        l
    }

    #[test]
    fn a_connection_begins_with_an_introduction() {
        let mut l = link();
        assert!(l.tick(0).iter().all(|t| matches!(t, Todo::Tell(Event::Devices(d)) if d.len() == 1 && d[0].local)));
        let out = online(&mut l, 5);
        let [(Purpose::Report { claims: false }, call)] = sent(&out)[..] else { panic!("{out:?}") };
        assert_eq!((call.method, call.path.as_str()), (HttpMethod::Put, "/connect-state/v1/devices/me"));
        assert_eq!(call.connection.as_deref(), Some("c1"));
        let v = body(&out);
        assert_eq!((v["put_state_reason"].as_str(), v["is_active"].as_bool()), (Some("NEW_CONNECTION"), Some(false)));
        let out = answer(&mut l, false, &cluster("", 1_000_000), 100);
        assert!(out.iter().any(|t| matches!(t, Todo::Tell(Event::Devices(d)) if d.len() == 2 && d[0].active)));
        assert_eq!(l.server_ms(150), 1_000_050);
    }

    #[test]
    fn commands_go_to_whoever_plays() {
        let mut l = ready();
        assert!(matches!(l.command(Command::Next, 0), Side::Here(Command::Next)), "nobody plays, so we do");
        let mut l = listening();
        assert_eq!(&*l.remote().unwrap().device.name, "Kitchen");
        let commands = [
            Command::Resume,
            Command::Pause,
            Command::Next,
            Command::Previous,
            Command::SeekTo(1),
            Command::SetShuffle(Shuffle::On),
            Command::SetRepeat(Repeat::Off),
            Command::SetSpeed(1.5),
            Command::PlayContext { uri: Uri::album("a"), start: Some(StartAt::Index(1)), shuffle: None },
            Command::PlayItems { context: None, items: [Uri::track("a")].into(), start: 0, shuffle: None },
            Command::AddToQueue([Uri::track("a")].into()),
            Command::InsertIntoQueue { items: [Uri::track("a")].into(), before: None },
            Command::RemoveFromQueue(["q0".into()].into()),
            Command::MoveInQueue { uid: "r0".into(), before: Some("q0".into()) },
            Command::ClearQueue,
            Command::PlayQueued("r0".into()),
        ];
        for command in commands {
            let Side::There(out) = l.command(command.clone(), 2000) else { panic!("{command:?} stayed here") };
            let [(Purpose::Command, call)] = sent(&out)[..] else { panic!("{out:?}") };
            assert_eq!(call.path, "/connect-state/v1/player/command/from/me/to/them");
            assert!(l.answered(Purpose::Command, Ok(Vec::new()), 2000).is_empty());
        }
        let mut l = active();
        assert!(matches!(l.command(Command::Pause, 3000), Side::Here(Command::Pause)));
        assert!(matches!(l.command(Command::SetVolume(0.1), 3000), Side::Here(_)));
    }

    #[test]
    fn commands_arrive_in_the_order_they_were_given() {
        let mut l = listening();
        let mut give = |c| match l.command(c, 2000) {
            Side::There(out) => sent(&out).len(),
            _ => panic!(),
        };
        assert_eq!([give(Command::Pause), give(Command::Next), give(Command::Resume)], [1, 0, 0]);
        let next = body(&l.answered(Purpose::Command, Ok(Vec::new()), 2100));
        assert_eq!(next["command"]["endpoint"], "skip_next");
        let out = l.answered(Purpose::Command, Err(Refused::default()), 2200);
        assert!(matches!(out[0], Todo::Tell(Event::PlayerFailed)));
        assert_eq!(body(&out)["command"]["endpoint"], "resume", "a failure does not hold up the rest");
        assert!(l.answered(Purpose::Command, Ok(Vec::new()), 2300).is_empty());
    }

    fn in_jam(host: bool, redirect: Option<bool>) -> Link {
        let mut l = active();
        let jam = Session { id: "room".into(), active: true, remote: true, host, redirect, ..Session::default() };
        l.jam(Some(jam.into()));
        l
    }

    #[test]
    fn a_guest_asks_the_jam_and_not_our_player() {
        let mut l = in_jam(false, None);
        let rows = l.us(3000).player.next.len();
        assert!(rows > 0);
        let uid = l.ours.as_ref().unwrap().queue.upcoming[0].uid.clone();
        let commands = [
            (Command::Next, "skip_next"),
            (Command::Pause, "pause"),
            (Command::SeekTo(5), "seek_to"),
            (Command::SetShuffle(Shuffle::On), "set_options"),
            (Command::PlayQueued(uid.clone()), "skip_next"),
            (Command::RemoveFromQueue([uid].into()), "set_queue"),
            (Command::PlayContext { uri: Uri::album("a"), start: None, shuffle: None }, "play"),
        ];
        for (command, word) in commands {
            let Side::There(out) = l.command(command, 3000) else { panic!("{word} is not for our player") };
            let (purpose, call) = sent(&out)[0];
            assert_eq!((purpose, call.method), (Purpose::Jam, HttpMethod::Post));
            assert_eq!(call.path, "/social-connect/v2/sessions/room/commands/from/me");
            assert_eq!(body(&out)["command"]["endpoint"], word);
            l.answered(Purpose::Jam, Ok(b"{}".to_vec()), 3100);
        }
        // Several songs follow each other, and each is a command of its own.
        let Side::There(out) = l.command(Command::AddToQueue([Uri::track("a"), Uri::track("b")].into()), 3200) else {
            panic!()
        };
        assert_eq!(body(&out)["command"]["track"]["uri"], "spotify:track:a");
        let out = l.answered(Purpose::Jam, Ok(Vec::new()), 3300);
        assert_eq!(body(&out)["command"]["track"]["uri"], "spotify:track:b");
        for own in [Command::SetVolume(0.5), Command::StartJam] {
            assert!(matches!(l.command(own, 3400), Side::Here(_)));
        }
        l.jam(None);
        assert!(matches!(l.command(Command::Next, 3500), Side::Here(_)));
        assert!(matches!(in_jam(true, None).command(Command::Next, 3000), Side::Here(_)), "the others follow the host");
    }

    #[test]
    fn a_jam_that_refuses_a_command_moves_nobody() {
        for (answer, asks_again) in [
            (Err(Refused { status: Some(404), ..Refused::default() }), true),
            (Err(Refused { status: Some(403), ..Refused::default() }), false),
            (Ok(br#"{"status":"DEVICE_NOT_FOUND"}"#.to_vec()), false),
        ] {
            for host in [false, true] {
                let mut l = in_jam(host, Some(true));
                assert!(matches!(l.command(Command::Next, 3000), Side::There(_)));
                let out = l.answered(Purpose::Jam, answer.clone(), 3100);
                assert_eq!(failures(&out), usize::from(!host), "our player does it for the host");
                let refreshes = out.iter().any(|t| matches!(t, Todo::Tell(Event::Social(Push::Refresh))));
                assert_eq!(refreshes, asks_again);
                assert!(l.tick(20_000).iter().all(|t| !matches!(t, Todo::Remote)), "that is not waited for");
                let here = matches!(l.command(Command::Next, 20_000), Side::Here(_));
                assert_eq!(here, host, "only the host may go on alone");
            }
        }
    }

    fn refused(status: u16) -> Result<Vec<u8>, Refused> {
        Err(Refused { status: Some(status), ..Refused::default() })
    }

    fn failures(todos: &[Todo]) -> usize {
        todos.iter().filter(|t| matches!(t, Todo::Tell(Event::PlayerFailed))).count()
    }

    #[test]
    fn a_jam_that_refuses_is_not_asked_for_the_rest() {
        let three = || Command::AddToQueue([Uri::track("a"), Uri::track("b"), Uri::track("c")].into());
        for status in [403, 404, 410, 429] {
            let mut l = in_jam(false, Some(true));
            assert!(matches!(l.command(three(), 3000), Side::There(_)));
            let out = l.answered(Purpose::Jam, refused(status), 3100);
            assert!(sent(&out).is_empty(), "{status}: {out:?}");
            assert_eq!(failures(&out), 1);
        }
        let mut l = in_jam(false, Some(true));
        l.command(three(), 3000);
        let busy = Refused { status: Some(429), retry_after: Some(Duration::from_secs(20)), revoked: false };
        l.answered(Purpose::Jam, Err(busy), 3100);
        assert!(matches!(l.command(Command::Next, 13_000), Side::Nowhere), "it asked to be left alone");
        assert!(matches!(l.command(Command::Next, 23_200), Side::There(out) if sent(&out).len() == 1));
    }

    #[test]
    fn an_answer_from_a_jam_that_was_left_means_nothing() {
        let mut l = in_jam(false, Some(true));
        l.command(Command::Next, 3000);
        l.jam(None);
        let out = l.answered(Purpose::Jam, refused(404), 3100);
        assert!(out.is_empty(), "{out:?}");
        let mut l = in_jam(true, Some(true));
        l.command(Command::Next, 3000);
        let other =
            Session { id: "other".into(), active: true, host: true, redirect: Some(true), ..Session::default() };
        l.jam(Some(other.into()));
        assert!(matches!(l.command(Command::Pause, 3050), Side::There(out) if out.is_empty()), "one at a time");
        let out = l.answered(Purpose::Jam, refused(404), 3100);
        assert_eq!((sent(&out).len(), failures(&out)), (1, 0), "{out:?}");
        assert!(sent(&out)[0].1.path.contains("/other/"));
    }

    #[test]
    fn without_the_line_a_guest_can_still_pause_and_the_host_goes_on_alone() {
        let mut guest = in_jam(false, Some(true));
        let mut host = in_jam(true, Some(true));
        host.command(Command::Next, 2900);
        host.answered(Purpose::Jam, Err(Refused::default()), 2950);
        for l in [&mut guest, &mut host] {
            l.news(News::Offline, 3000);
        }
        for command in [Command::Pause, Command::Resume] {
            assert!(matches!(guest.command(command, 3100), Side::Here(_)));
        }
        assert!(matches!(guest.command(Command::Next, 3200), Side::Nowhere), "that would take us away from the others");
        assert!(matches!(host.command(Command::Next, 3200), Side::Here(_)));
        for l in [&mut guest, &mut host] {
            l.news(News::Online("c2".into()), 4000);
            let Side::There(out) = l.command(Command::Next, 4100) else { panic!("the line is back") };
            assert_eq!(sent(&out)[0].1.connection.as_deref(), Some("c2"));
        }
    }

    #[test]
    fn what_the_jam_refuses_its_host_is_done_by_our_player() {
        for answer in [refused(403), refused(404), refused(429), Ok(br#"{"status":"DEVICE_NOT_FOUND"}"#.to_vec())] {
            let mut l = in_jam(true, Some(true));
            l.command(Command::Next, 3000);
            l.command(Command::SeekTo(5), 3010);
            let out = l.answered(Purpose::Jam, answer, 3100);
            let text = format!("{out:?}");
            let places = ["Here(Next)", "Here(SeekTo(5))"].map(|what| text.find(what));
            assert!(places[0].is_some() && places[0] < places[1], "the click is not lost: {text}");
            assert_eq!((failures(&out), sent(&out).len()), (0, 0));
        }
        // Another device of the host has taken over in the meantime.
        let mut l = in_jam(true, Some(true));
        l.command(Command::Next, 3000);
        push(&mut l, cluster("them", 1_003_000), 3050);
        assert!(l.remote().is_some());
        let out = l.answered(Purpose::Jam, refused(403), 3100);
        assert!(failures(&out) == 1 && !format!("{out:?}").contains("Here("), "{out:?}");
        // It may have arrived all the same, and twice would be one song too many.
        for answer in [Err(Refused::default()), refused(500), refused(504)] {
            let mut l = in_jam(true, Some(true));
            l.command(Command::Next, 3000);
            let out = l.answered(Purpose::Jam, answer, 3100);
            assert!(failures(&out) == 1 && !format!("{out:?}").contains("Here("), "{out:?}");
            assert!(matches!(l.command(Command::Next, 3200), Side::Here(_)));
        }
    }

    /// The songs of an album or a playlist come this way once they are known.
    #[test]
    fn an_album_is_added_to_the_queue_of_a_jam_song_by_song() {
        for queue_only in [false, true] {
            let mut l = in_jam(false, Some(true));
            let jam = Session { queue_only, ..(**l.jam.as_ref().unwrap()).clone() };
            l.jam(Some(jam.into()));
            let items = [Uri::track("a"), Uri::track("b")].into();
            let Side::There(out) = l.command(Command::InsertIntoQueue { items, before: None }, 3000) else { panic!() };
            assert_eq!(body(&out)["command"]["endpoint"], "add_to_queue");
            let out = l.answered(Purpose::Jam, Ok(Vec::new()), 3100);
            assert_eq!(body(&out)["command"]["track"]["uri"], "spotify:track:b");
        }
    }

    #[test]
    fn our_player_stays_silent_while_another_one_plays() {
        let mut l = active();
        push(&mut l, cluster("them", 1_003_000), 3000);
        assert!(!play(&mut l, true, 3010).iter().any(|t| matches!(t, Todo::Remote)));
        assert!(l.remote().is_some(), "the last sound before the pause is not a wish to play");
        assert!(!l.accepts(&Order::Command(Command::Next)) && l.accepts(&Order::Command(Command::Resume)));
        assert!(active().accepts(&Order::Command(Command::Next)));
    }

    #[test]
    fn a_song_that_waits_here_gives_way_to_another_device() {
        let mut l = ready();
        play(&mut l, false, 2500);
        assert!(has_yield(&push(&mut l, cluster("them", 1_003_000), 3000)));
        assert!(!has_yield(&push(&mut l, cluster("them", 1_004_000), 4000)), "once is enough");
    }

    #[test]
    fn spotify_is_reminded_now_and_then() {
        let mut l = active();
        let mut asked = 0;
        for i in 1..=100 {
            let now = 3000 + i * 1000;
            push(&mut l, cluster("", 1_000_000 + now), now);
            if !sent(&l.tick(now + 500)).is_empty() {
                asked += 1;
                answer(&mut l, true, &cluster("", 1_000_600 + now), now + 600);
            }
        }
        assert_eq!(asked, 2);
    }

    #[test]
    fn a_device_that_takes_no_commands_gets_none() {
        let mut l = ready();
        let mut v = cluster("them", 1_001_000);
        v["devices"]["them"]["capabilities"]["is_controllable"] = json!(false);
        push(&mut l, v, 1000);
        assert!(matches!(l.command(Command::Pause, 1100), Side::Nowhere));
        let mut v = cluster("them", 1_002_000);
        v["devices"]["them"]["capabilities"]["disable_volume"] = json!(true);
        push(&mut l, v, 2000);
        assert!(matches!(l.command(Command::SetVolume(0.5), 2100), Side::Nowhere));
        assert!(matches!(l.command(Command::Pause, 2100), Side::There(_)));
    }

    #[test]
    fn the_volume_slider_sends_the_last_value_at_a_steady_rate() {
        let mut l = listening();
        let Side::There(out) = l.command(Command::SetVolume(1.0), 5000) else { panic!() };
        let [(Purpose::Volume, call)] = sent(&out)[..] else { panic!("{out:?}") };
        assert_eq!(call.path, "/connect-state/v1/connect/volume/from/me/to/them");
        assert_eq!(body(&out), json!({"volume": 65535}));
        for i in 0..10u8 {
            let Side::There(out) = l.command(Command::SetVolume(f32::from(i) / 10.0), 5010) else { panic!() };
            assert!(sent(&out).is_empty());
        }
        l.answered(Purpose::Volume, Ok(Vec::new()), 5050);
        assert_eq!(l.due(), Some(5200));
        let out = l.tick(5200);
        assert_eq!(body(&out), json!({"volume": publish::wire_volume(0.9)}));
        assert!(sent(&l.tick(9000)).is_empty());
    }

    #[test]
    fn a_private_session_is_told_once() {
        let mut l = ready();
        l.private_session(false, 2000);
        assert!(sent(&l.tick(2500)).is_empty());
        l.private_session(true, 3000);
        let v = body(&l.tick(3100));
        assert_eq!(v["put_state_reason"], "PRIVATE_SESSION_CHANGED");
        assert_eq!((&v["is_active"], &v["device"]["device_info"]["is_private_session"]), (&json!(false), &json!(true)));
        // Told before there is a connection, it is part of the introduction.
        let mut l = link();
        l.private_session(true, 0);
        let v = body(&online(&mut l, 0));
        assert_eq!(
            (&v["put_state_reason"], &v["device"]["device_info"]["is_private_session"]),
            (&json!("NEW_CONNECTION"), &json!(true))
        );
    }

    #[test]
    fn playing_here_is_claimed_and_old_news_does_not_stop_it() {
        let mut l = ready();
        play(&mut l, true, 2000);
        assert_eq!(l.due(), Some(2100));
        let out = l.tick(2100);
        let v = body(&out);
        assert_eq!(
            (v["is_active"].as_bool(), v["put_state_reason"].as_str()),
            (Some(true), Some("PLAYER_STATE_CHANGED"))
        );
        assert!(!has_yield(&push(&mut l, cluster("them", 1_002_050), 2150)), "sent before Spotify had read our claim");
        assert!(l.remote().is_none());
        answer(&mut l, true, &cluster("me", 1_002_200), 2200);
        assert!(!has_yield(&push(&mut l, cluster("them", 1_002_100), 2300)), "it was overtaken by the answer");
        let out = push(&mut l, cluster("them", 1_009_000), 9000);
        assert!(has_yield(&out) && out.iter().any(|t| matches!(t, Todo::Remote)));
        assert!(l.remote().is_some());
        play(&mut l, false, 9010);
        assert!(sent(&l.tick(20_000)).is_empty(), "Spotify named the other one, so it knows");
    }

    #[test]
    fn a_pause_keeps_the_role_and_nothing_is_sent_without_a_change() {
        let mut l = active();
        play(&mut l, false, 6000);
        let v = body(&l.tick(l.due().unwrap()));
        assert_eq!((v["is_active"].as_bool(), &v["device"]["player_state"]["is_paused"]), (Some(true), &json!(true)));
        answer(&mut l, true, &cluster("me", 1_006_500), 6500);
        assert_eq!(l.due(), None);
    }

    #[test]
    fn one_report_at_a_time_and_the_newest_state_after_a_failure() {
        let mut l = ready();
        play(&mut l, true, 2000);
        l.tick(2100);
        play(&mut l, false, 2200);
        assert_eq!((l.due(), sent(&l.tick(9000)).len()), (None, 0), "the first one is still on its way");
        l.answered(Purpose::Report { claims: true }, Err(Refused::default()), 9000);
        assert_eq!(l.due(), Some(11_000));
        let v = body(&l.tick(11_000));
        assert_eq!((&v["device"]["player_state"]["is_paused"], v["message_id"].as_u64()), (&json!(true), Some(3)));
    }

    #[test]
    fn a_lost_connection_is_introduced_again() {
        let mut l = active();
        l.news(News::Offline, 3000);
        play(&mut l, true, 3100);
        assert_eq!(l.due(), None, "nothing can be sent without a connection");
        let v = body(&l.news(News::Online("c2".into()), 4000));
        assert_eq!((v["put_state_reason"].as_str(), v["is_active"].as_bool()), (Some("NEW_CONNECTION"), Some(true)));
    }

    #[test]
    fn a_paused_player_asks_who_plays_before_it_says_that_it_does() {
        for (now_active, still) in [("them", false), ("me", true)] {
            let mut l = active();
            play(&mut l, false, 2500);
            l.news(News::Offline, 3000);
            let out = l.news(News::Online("c2".into()), 90_000);
            assert!(matches!(sent(&out)[..], [(Purpose::Look, _)]), "{out:?}");
            let there = cluster(now_active, 1_090_000).to_string().into_bytes();
            l.answered(Purpose::Look, Ok(there), 90_100);
            let v = body(&l.tick(90_100));
            assert_eq!(v["is_active"].as_bool(), Some(still), "{now_active}");
        }
    }

    #[test]
    fn playback_is_handed_to_another_device_once_ours_is_known() {
        let mut l = ready();
        play(&mut l, false, 2000);
        let to = |d: &str| Command::TransferTo { device: d.into(), play: None };
        assert!(matches!(l.command(to("unknown"), 2000), Side::Nowhere));
        let Side::There(out) = l.command(to("them"), 2000) else { panic!() };
        assert!(matches!(sent(&out)[..], [(Purpose::Report { claims: true }, _)]), "{out:?}");
        let is_connecting = |t: &Todo| matches!(t, Todo::Tell(Event::Devices(d)) if d.iter().any(|d| d.connecting));
        assert!(out.iter().any(is_connecting));
        let out = answer(&mut l, true, &cluster("me", 1_002_200), 2200);
        let [(Purpose::Transfer, call)] = sent(&out)[..] else { panic!("{out:?}") };
        assert_eq!(call.path, "/connect-state/v1/connect/transfer/from/me/to/them");
        let out = push(&mut l, cluster("them", 1_003_000), 3000);
        assert!(has_yield(&out));
        let list = l.devices.iter().find(|d| &*d.id == "them").unwrap();
        assert!(list.active && !list.connecting && list.last_transfer_ms == Some(2000));
    }

    #[test]
    fn playback_is_fetched_from_another_device() {
        let mut l = listening();
        let Side::There(out) = l.command(Command::TransferTo { device: "me".into(), play: Some(true) }, 2000) else {
            panic!()
        };
        let [(Purpose::Transfer, call)] = sent(&out)[..] else { panic!("{out:?}") };
        assert_eq!(call.path, "/connect-state/v1/connect/transfer/from/me/to/me");
        assert_eq!(body(&out)["transfer_options"]["restore_paused"], "resume");
        // Nothing comes of it.
        assert_eq!(l.due(), Some(2000 + CONNECTING_MS));
        l.tick(2000 + CONNECTING_MS);
        assert!(l.devices.iter().all(|d| !d.connecting));
        let out = l.answered(Purpose::Transfer, Err(Refused::default()), 20_000);
        assert!(matches!(out[..], [Todo::Tell(Event::PlayerFailed)]));
        let mut l = active();
        assert!(matches!(
            l.command(Command::TransferTo { device: "me".into(), play: Some(true) }, 0),
            Side::Here(Command::Resume)
        ));
    }

    #[test]
    fn the_picker_learns_about_a_device_before_it_is_listed_and_may_sign_it_out() {
        let mut l = ready();
        let mut v = cluster("", 1_001_000);
        v["devices"]["far"] = device("Attic");
        v["devices"]["far"]["public_ip"] = json!("198.51.100.7");
        v["devices"]["far"]["capabilities"]["supports_logout"] = json!(true);
        v["devices"]["near"] = device("Desk");
        v["devices"]["near"]["capabilities"]["supports_logout"] = json!(true);
        let out = push(&mut l, v.clone(), 1000);
        let [Todo::Tell(Event::DeviceFeatures(f)), Todo::Tell(Event::Devices(_))] = &out[..] else { panic!("{out:?}") };
        assert!(f["far"].supports_logout && f.len() == 2);
        let logout = |l: &Link, id: &str| {
            let out = l.device(&DeviceRequest::Logout(id.into()));
            sent(&out).iter().map(|(p, c)| (*p, c.method, c.path.clone())).collect::<Vec<_>>()
        };
        let path = "/connect-state/v1/connect/logout/from/me/to/far".to_owned();
        assert_eq!(logout(&l, "far"), [(Purpose::Logout, HttpMethod::Post, path)]);
        for id in ["near", "them", "me", "gone"] {
            assert_eq!(logout(&l, id), [], "{id}");
        }
        assert!(l.answered(Purpose::Logout, Err(Refused::default()), 1100).is_empty());
        v["devices"].as_object_mut().unwrap().remove("far");
        v["server_timestamp_ms"] = json!("1002000");
        push(&mut l, v, 2000);
        assert_eq!(logout(&l, "far"), [], "it is gone by now");
    }

    #[test]
    fn requests_become_orders_and_unknown_ones_are_refused() {
        let mut l = listening();
        let mut ask = |ident: &str, v: Value| {
            let request = Request { key: "k".into(), ident: ident.into(), payload: Some(Payload::Json(v)) };
            l.news(News::Request(request), 1500).remove(0)
        };
        let ident = "hm://connect-state/v1/player/command";
        let command = json!({"message_id": 9, "sent_by_device_id": "them", "command": {"endpoint": "pause"}});
        let Todo::Order(Some(key), Order::Command(Command::Pause)) = ask(ident, command) else { panic!() };
        assert_eq!(key, "k");
        assert!(matches!(ask(ident, json!({"command": {"endpoint": "dance"}})), Todo::Reply(_, false)));
        assert!(matches!(ask("hm://connect-state/v1/ping", json!({})), Todo::Reply(_, true)));
        assert!(matches!(ask("hm://other", json!({})), Todo::Reply(_, false)));
    }

    #[test]
    fn a_song_that_was_still_loading_is_taken_over_where_it_stood() {
        for (loading, at) in [(true, 20_000), (false, 40_000)] {
            let mut l = ready();
            let mut v = cluster("them", 1_000_000);
            v["player_state"]["is_buffering"] = json!(loading);
            v["player_state"]["timestamp"] = json!("990000");
            push(&mut l, v, 100);
            let state = BASE64.encode(command::tests::transfer_state(false, false));
            let payload = json!({ "command": { "endpoint": "transfer", "data": state } });
            let ident = "hm://connect-state/v1/player/command".into();
            let out =
                l.news(News::Request(Request { key: "k".into(), ident, payload: Some(Payload::Json(payload)) }), 100);
            let taken = out.iter().find_map(|t| match t {
                Todo::Order(_, Order::Take(h)) => Some(h.position_ms),
                _ => None,
            });
            assert_eq!(taken, Some(at), "loading: {loading}");
        }
    }

    #[test]
    fn taking_over_says_so_before_the_first_song_has_loaded() {
        let mut l = listening();
        let mut out = Vec::new();
        l.claim(5000, &mut out);
        assert!(matches!(out[..], [Todo::Remote]) && l.remote().is_none());
        assert!(!has_yield(&push(&mut l, cluster("them", 1_005_050), 5050)));
        assert!(sent(&l.tick(5100)).is_empty(), "there is no song to name yet");
        play(&mut l, false, 5400);
        let v = body(&l.tick(l.due().unwrap()));
        assert_eq!((v["is_active"].as_bool(), v["started_playing_at"].as_str()), (Some(true), Some("1005000")));
    }

    #[test]
    fn changes_of_the_library_are_told_once() {
        let mut l = ready();
        let mut say = |uri: &str| l.news(News::Message(Message { uri: uri.into(), payload: None }), 3000);
        for uri in [
            "hm://collection/collection/someone/json",
            "hm://collection/artist/someone",
            "hm://playlist/v2/playlist/p1",
            "hm://playlist/v2/playlist/p1",
            "hm://playlist/v2/user/playlist/rootlist",
            "hm://playlist/user/someone/playlist/p2",
            "hm://something/else",
            "nonsense",
        ] {
            assert!(say(uri).is_empty());
        }
        assert_eq!(l.due(), Some(3000 + CHANGES_MS));
        let told: Vec<String> = l.tick(3000 + CHANGES_MS).iter().map(|t| format!("{t:?}")).collect();
        assert_eq!(told.len(), 3, "{told:?}");
        assert!(told[0].contains("LibraryChanged") && told[1].contains("p1") && told[2].contains("p2"));
        assert_eq!(l.due(), None);
    }

    #[test]
    fn shuffle_of_a_list_that_was_changed_elsewhere_is_told_at_once() {
        let mut l = ready();
        let topic = "hm://playback-settings/content-settings-update";
        // The name of the playlist, and setting 4, shuffle, with a yes.
        let mut body = vec![0x12, 18];
        body.extend(b"spotify:playlist:p");
        body.extend([0x1a, 6, 0x08, 4, 0x12, 2, 0x10, 1]);
        let mut say = |payload| l.news(News::Message(Message { uri: topic.into(), payload }), 3000);
        let told = say(Some(Payload::Bytes(body)));
        let [Todo::Tell(Event::ListShuffle(one))] = &told[..] else { panic!("{told:?}") };
        assert_eq!((&one.list, one.on, one.smart), (&Uri::playlist("p"), Some(true), None));
        assert!(say(Some(Payload::Bytes(vec![0xff]))).is_empty() && say(None).is_empty());
    }

    #[test]
    fn leaving_frees_the_device() {
        assert!(link().leave().is_empty());
        let paths = |l: &mut Link| l.leave().into_iter().map(|c| (c.method, c.path)).collect::<Vec<_>>();
        let device = "/connect-state/v1/devices/me";
        assert_eq!(paths(&mut ready()), [(HttpMethod::Delete, device.into())]);
        let both = [(HttpMethod::Put, format!("{device}/inactive?notify=true")), (HttpMethod::Delete, device.into())];
        assert_eq!(paths(&mut active()), both);
    }

    #[test]
    fn being_told_to_wait_is_obeyed() {
        let mut l = ready();
        play(&mut l, true, 2000);
        l.tick(2100);
        let busy = Refused { status: Some(429), retry_after: Some(Duration::from_secs(90)), revoked: false };
        l.answered(Purpose::Report { claims: true }, Err(busy), 2200);
        play(&mut l, false, 3000);
        assert_eq!(l.due(), Some(92_200));
    }
}
