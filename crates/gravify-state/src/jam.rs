//! Lifecycle of the front stream's Jam. The server owns membership and permissions.
use crate::{Action, App, Command, Dialog, Effect, Failure, Message, RightPanel, Route};
use gravify_model::jam::*;
use gravify_model::key_tempo::KeyTempoStore;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Start(Option<Box<Command>>),
    Open(Invite),
    Nearby(Nearby),
    Mode(bool),
    Confirm,
    Ask(Prompt),
    RemoveAll,
    /// Opens the panel of the Jam.
    Show,
    Copy,
    QueueOnly(bool),
    Broadcast(bool),
    DismissBanner(bool),
    Refresh,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    Join,
    Joined,
    End,
    Leave,
    Remove(Text),
    Ended,
    Full,
    Error,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Dismissed,
    Restricted,
    Left,
    Ended(Text),
    Joined(Vec<Text>),
    Departed(Vec<Text>),
    Control { host: bool, only: bool },
    Error,
}
/// How this gravify is connected with the others in the Jam: `docs/spec/jam-together.md`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Together {
    pub link: TogetherLink,
    /// The host's key and tempo, while they count here.
    pub tune: Option<Arc<KeyTempoStore>>,
    /// The host plays a file of its PC.
    pub file: Option<TogetherFile>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TogetherFile {
    /// It starts when enough of it is here. In percent.
    Comes(u8),
    /// It would not be here before the song is over.
    Slow,
    /// It is too large, or no song that can be played here.
    Useless,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum TogetherLink {
    #[default]
    Off,
    /// The host is looked for.
    Looking,
    Host,
    /// We are the host, and so many are there.
    Guests(usize),
    OtherVersion,
    /// Two say that they are the host.
    TwoHosts,
}

#[derive(Default)]
pub struct Jam {
    /// The server says so with the settings of the account. Without an answer no Jam is offered.
    pub tier: Tier,
    pub session: Option<Arc<Session>>,
    pub device: Text,
    pub broadcast: Broadcast,
    pub preview: Option<Arc<Session>>,
    pub nearby: Option<Nearby>,
    pub remote: bool,
    pub together: Together,
    token: Option<Token>,
    play: Option<Box<Command>>,
    pending: Option<Request>,
    serial: u64,
    sent_at: u64,
    recover: Option<Request>,
    timestamp: u64,
    refresh: bool,
    rollback: Option<Broadcast>,
    joined: Batch,
    left: Batch,
}
#[derive(Default)]
struct Batch {
    after: f64,
    names: Vec<Text>,
}
impl Batch {
    fn add(&mut self, mut names: Vec<Text>, now: f64) -> Option<Vec<Text>> {
        self.names.append(&mut names);
        if self.names.is_empty() || now < self.after {
            return None;
        }
        self.after = now + 3.;
        Some(std::mem::take(&mut self.names))
    }
}
impl Jam {
    pub fn busy(&self) -> bool {
        self.recover.is_some() || self.pending.is_some() && !matches!(self.pending, Some(Request::Status(_)))
    }
    pub fn role(&self) -> Role {
        self.session.as_ref().map_or(Role::None, |s| s.role())
    }
    /// Somebody else is the host, so the player is not the own one.
    pub(crate) fn is_guest(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.host)
    }
    pub fn can_start(&self, online: bool) -> bool {
        online && self.session.is_none() && self.tier == Tier::Premium && !self.busy()
    }
    pub fn next_notice(&self) -> Option<f64> {
        [&self.joined, &self.left].into_iter().filter(|b| !b.names.is_empty()).map(|b| b.after).min_by(f64::total_cmp)
    }
    pub(crate) fn restricts(&self, a: &Action) -> bool {
        let Some(s) = &self.session else { return false };
        if s.host {
            return false;
        }
        match a {
            // Everybody listens at their own volume, whatever the host allows.
            Action::Player(Command::SetVolume(_)) => false,
            Action::Player(Command::AddToQueue(_) | Command::InsertIntoQueue { .. }) => s.role() == Role::Listener,
            Action::TogglePlay
            | Action::Seek(_)
            | Action::SeekBy(_)
            | Action::CycleRepeat
            | Action::SetShuffle(_)
            | Action::Player(_) => s.queue_only || s.role() == Role::Listener,
            _ => false,
        }
    }
    fn send(&mut self, req: Request, out: &mut Vec<Effect>) {
        if self.pending.is_some() && matches!(req, Request::Status(_)) {
            self.refresh = true;
            return;
        }
        if self.busy() && !matches!(req, Request::Status(_)) {
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        self.sent_at = self.timestamp;
        self.pending = Some(req.clone());
        out.push(Effect::Jam(self.serial, req));
    }
    fn status(&mut self, out: &mut Vec<Effect>) {
        if !self.device.is_empty() {
            self.send(Request::Status(self.device.clone()), out);
        }
    }
}

impl App {
    pub(crate) fn jam_notice(&mut self, n: Notice, now: f64) {
        let manage = matches!(n, Notice::Joined(_)).then_some(Action::Jam(Intent::Show));
        self.toasts.show(Message::Jam(n), manage, now);
    }
    pub(crate) fn jam_flush(&mut self, now: f64) {
        if let Some(names) = self.jam.joined.add(vec![], now) {
            self.jam_notice(Notice::Joined(names), now);
        }
        if let Some(names) = self.jam.left.add(vec![], now) {
            self.jam_notice(Notice::Departed(names), now);
        }
    }
    fn jam_show(&mut self) {
        self.panels.with_right(|r| r.button(RightPanel::Jam, false));
    }
    fn jam_prompt(&mut self, p: Prompt) {
        self.dialog = Some(Dialog::Jam(p));
    }
    fn copy_invite(&mut self, now: f64, out: &mut Vec<Effect>) {
        if let Some(token) = self.jam.session.as_ref().filter(|s| s.capabilities.invite).and_then(|s| s.token.as_ref())
        {
            self.apply(Action::Copy { text: token.link(), is_link: true }, now, out);
        }
    }
    pub(crate) fn jam_action(&mut self, intent: Intent, now: f64, out: &mut Vec<Effect>) {
        use Intent::*;
        match intent {
            DismissBanner(queue) => {
                self.panels.jam_dismissed[usize::from(!queue)] = true;
                if queue {
                    self.jam_notice(Notice::Dismissed, now);
                }
                return;
            }
            Show => {
                self.jam_show();
                return;
            }
            Copy => {
                self.copy_invite(now, out);
                return;
            }
            Mode(remote) => {
                if !self.jam.busy() {
                    self.jam.remote = remote;
                }
                return;
            }
            Ask(p) => {
                self.jam_prompt(p);
                return;
            }
            Refresh => {
                if self.online {
                    self.jam.status(out);
                }
                return;
            }
            _ => {}
        }
        if self.jam.busy() {
            return;
        }
        if matches!(intent, Open(_)) {
            self.apply(Action::Replace(Route::Home.into()), now, out);
        }
        if !self.online || self.phase != crate::app::Phase::Ready || self.jam.tier == Tier::None {
            self.jam_prompt(Prompt::Error);
            return;
        }
        let device = self.jam.device.clone();
        let s = self.jam.session.as_deref();
        let req = match intent {
            Start(play) if self.jam.can_start(self.online) => {
                if device.is_empty() {
                    self.jam_prompt(Prompt::Error);
                    return;
                }
                self.jam.play = play;
                Request::Start(device)
            }
            Open(link) => {
                if matches!(&link,gravify_model::jam::Invite::Direct(t) if s.and_then(|s|s.token.as_ref())==Some(t)) {
                    return;
                }
                self.jam.nearby = None;
                self.jam.remote = true;
                Request::Inspect(link)
            }
            Nearby(n) => {
                self.jam.remote = false;
                self.jam.nearby = Some(n.clone());
                Request::Inspect(gravify_model::jam::Invite::Direct(n.token))
            }
            Confirm => match self.dialog.clone() {
                Some(Dialog::Jam(Prompt::Join)) => {
                    let Some(token) = self.jam.token.clone() else { return };
                    if self.jam.remote && self.jam.tier != Tier::Premium {
                        out.push(Effect::OpenUrl("https://www.spotify.com/premium/?ref=jam".into()));
                        return;
                    }
                    if device.is_empty() {
                        self.jam_prompt(Prompt::Error);
                        return;
                    }
                    Request::Join { token, device, remote: self.jam.remote, discovered: self.jam.nearby.is_some() }
                }
                Some(Dialog::Jam(Prompt::End)) if s.is_some_and(|s| s.host) => Request::End(s.unwrap().id.clone()),
                Some(Dialog::Jam(Prompt::Leave)) if s.is_some_and(|s| !s.host) => Request::Leave(s.unwrap().id.clone()),
                Some(Dialog::Jam(Prompt::Remove(id))) => {
                    let Some(s) = s.filter(|s| {
                        s.capabilities.remove && s.owner != id && s.members.iter().any(|m| m.id == id && !m.current)
                    }) else {
                        return;
                    };
                    Request::Remove { session: s.id.clone(), member: Some(id) }
                }
                _ => return,
            },
            RemoveAll if s.is_some_and(|s| s.capabilities.remove && s.members.len() > 1) => {
                Request::Remove { session: s.unwrap().id.clone(), member: None }
            }
            QueueOnly(only) if s.is_some_and(|s| s.capabilities.manage) => Request::QueueOnly(only),
            Broadcast(on) if self.jam.broadcast.enabled.is_some() => {
                self.jam.rollback = Some(self.jam.broadcast.clone());
                self.jam.broadcast.enabled = Some(on);
                Request::Broadcast { device, on }
            }
            _ => return,
        };
        self.jam.send(req, out)
    }
    fn jam_snapshot(&mut self, new: Arc<Session>, now: f64) {
        if new.timestamp <= self.jam.timestamp {
            return;
        }
        self.jam.timestamp = new.timestamp;
        if !new.active {
            self.jam_end(false, now);
            return;
        }
        if let Some(old) = self.jam.session.clone().filter(|s| s.id == new.id) {
            if old.queue_only != new.queue_only {
                self.jam_notice(Notice::Control { host: new.host, only: new.queue_only }, now);
            }
            let diff = |a: &Session, b: &Session| {
                a.members
                    .iter()
                    .filter(|m| !m.current && !b.members.iter().any(|n| n.id == m.id))
                    .map(|m| if m.anonymous { "".into() } else { m.name.clone() })
                    .collect::<Vec<Text>>()
            };
            if matches!(new.role(), Role::Host | Role::Guest) {
                if let Some(names) = self.jam.joined.add(diff(&new, &old), now) {
                    self.jam_notice(Notice::Joined(names), now);
                }
            }
            if new.host {
                if let Some(names) = self.jam.left.add(diff(&old, &new), now) {
                    self.jam_notice(Notice::Departed(names), now);
                }
            }
        } else {
            self.jam.joined = Batch::default();
            self.jam.left = Batch::default();
        }
        self.jam.session = Some(new);
    }
    fn jam_end(&mut self, ended: bool, now: f64) {
        let Some(old) = self.jam.session.take() else { return };
        self.jam.left = Batch::default();
        self.jam.joined = Batch::default();
        self.jam.pending = None;
        self.jam.recover = None;
        self.jam.refresh = false;
        self.jam.play = None;
        self.jam.token = None;
        self.jam.preview = None;
        if matches!(self.dialog, Some(Dialog::Jam(_))) {
            self.dialog = None;
        }
        if !old.host {
            self.player.queue = Default::default();
            if ended {
                if let Some(host) = old.owner() {
                    self.jam_notice(Notice::Ended(host.name.clone()), now);
                }
                self.jam_prompt(Prompt::Ended);
            } else if old.remote {
                self.jam_notice(Notice::Left, now);
            }
        }
    }
    pub(crate) fn jam_push(&mut self, push: Push, now: f64, out: &mut Vec<Effect>) {
        match push {
            Push::Connected(device) => {
                self.jam.device = device;
                if self.online {
                    self.jam.status(out);
                }
            }
            Push::Session(s) => self.jam_snapshot(s, now),
            Push::Ended { session, timestamp, reason } => {
                if self.jam.session.as_ref().is_some_and(|s| s.id == session) && timestamp > self.jam.timestamp {
                    self.jam.timestamp = timestamp;
                    self.jam_end(reason.as_ref() == "SESSION_DELETED", now);
                }
            }
            Push::Restricted => self.jam_notice(Notice::Restricted, now),
            Push::Broadcast(b) => {
                if b.timestamp < self.jam.broadcast.timestamp {
                    return;
                }
                if b.device.is_empty() && b.timestamp > 0 {
                    // Nearby devices can arrive separately from our own toggle.
                    for snapshot in std::iter::once(&mut self.jam.broadcast).chain(self.jam.rollback.iter_mut()) {
                        snapshot.timestamp = b.timestamp;
                        snapshot.nearby = b.nearby.clone();
                    }
                } else if !b.device.is_empty() && b.device == self.jam.device {
                    self.jam.broadcast = b;
                    self.jam.rollback = None;
                }
            }
            Push::Refresh => {
                if self.online {
                    self.jam.status(out);
                }
            }
        }
    }

    pub(crate) fn jam_reply(&mut self, id: u64, result: Result<Reply, Failure>, now: f64, out: &mut Vec<Effect>) {
        if id != self.jam.serial {
            return;
        }
        let Some(req) = self.jam.pending.take() else {
            return;
        };
        // A partial response triggers one status read, never a second mutation.
        if matches!(req, Request::Status(_)) {
            if let Some(original) = self.jam.recover.take() {
                let result = match result {
                    Ok(Reply::Status(Some(s), b)) => {
                        self.jam_push(Push::Broadcast(b), now, out);
                        Ok(Reply::Session(s))
                    }
                    _ => Err(Failure::Other),
                };
                self.jam.pending = Some(original);
                return self.jam_reply(id, result, now, out);
            }
        }
        let start = matches!(req, Request::Start(_));
        let join = matches!(req, Request::Join { .. });
        match result {
            Ok(Reply::Preview(s, t)) => {
                if !s.active {
                    self.jam_prompt(Prompt::Ended)
                } else if !s.host
                    && s.owner().is_some()
                    && self.jam.session.as_ref().and_then(|s| s.token.as_ref()) != Some(&t)
                {
                    self.jam.preview = Some(s);
                    self.jam.token = Some(t);
                    self.jam_prompt(Prompt::Join);
                }
            }
            Ok(Reply::Session(s)) => {
                let expected = s.id.clone();
                self.jam_snapshot(s, now);
                if !self.jam.session.as_ref().is_some_and(|active| active.id == expected) {
                    self.jam.play = None;
                    return;
                }
                if start {
                    self.copy_invite(now, out);
                    if let Some(play) = self.jam.play.take() {
                        self.apply(Action::Player(*play), now, out);
                    }
                }
                if start || join {
                    self.jam_show();
                }
                if join && self.jam.tier == Tier::Free {
                    self.jam_prompt(Prompt::Joined);
                } else if matches!(self.dialog, Some(Dialog::Jam(_))) {
                    self.dialog = None;
                }
            }
            Ok(Reply::Done) => {
                if matches!(req, Request::End(_) | Request::Leave(_)) {
                    self.jam_end(false, now);
                }
                self.jam.rollback = None;
            }
            Ok(Reply::Status(s, b)) => {
                if let Some(s) = s {
                    self.jam_snapshot(s, now);
                } else if self.jam.timestamp == self.jam.sent_at {
                    self.jam_end(false, now);
                }
                self.jam_push(Push::Broadcast(b), now, out);
            }
            Ok(Reply::Refresh) => {
                if self.online && !self.jam.device.is_empty() {
                    self.jam.recover = Some(req);
                    self.jam.refresh = true;
                } else {
                    self.jam_prompt(Prompt::Error);
                }
            }
            Ok(Reply::Full) => self.jam_prompt(Prompt::Full),
            Ok(Reply::Ended) => self.jam_prompt(Prompt::Ended),
            Err(_) => {
                self.jam.play = None;
                if let Some(old) = self.jam.rollback.take() {
                    self.jam.broadcast = old;
                    self.jam_notice(Notice::Error, now);
                } else if !matches!(req, Request::Status(_)) {
                    self.jam_prompt(Prompt::Error);
                }
            }
        }
        if std::mem::take(&mut self.jam.refresh) && self.online {
            self.jam.status(out);
        }
    }
}
