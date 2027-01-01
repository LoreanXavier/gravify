//! A channel between two gravify in the same Jam. Design, limits and what it protects from: `docs/spec/jam-together.md`.
//!
//! The host opens one with [`Role::Host`], guests with [`Role::Guest`]. Nothing exists before [`Channel::open`], and nothing is
//! left after [`Channel::close`] or after it was dropped. What goes through it is a byte for the kind and a content that
//! only the program understands and has to check.

mod keys;
mod link;
#[cfg(feature = "net")]
pub mod net;
mod noise;
mod record;
mod trust;
mod way;

/// Numbers that are the same in every run, for the tests that try much.
#[cfg(test)]
fn dice(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |below| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize % below
    }
}

pub use keys::Identity;
pub use link::FRAME;
pub use way::{Loopback, Meeting, Memory, MemoryWay, Pipe, Way};

use keys::Keys;
use link::{greet_guest, greet_host, sort, Link, Met, Sort};
use record::Record;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, watch, Notify, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout, Instant};
use trust::{Trust, Verdict};

/// So often the record is written again. Nodes of the DHT forget it after two hours.
const AGAIN: Duration = Duration::from_secs(50 * 60);
const DIAL: Duration = Duration::from_secs(20);
/// Longer than the meeting place itself takes to give up.
const LOOK: Duration = Duration::from_secs(40);
/// Several changes of the network come together.
const CHANGES: Duration = Duration::from_secs(5);
/// Longest rest between two looks for a host.
const LONGEST_REST: Duration = Duration::from_secs(5 * 60);
/// A connection that lasted so long was a good one.
const GOOD: Duration = Duration::from_secs(10);
const HANDSHAKES: usize = 8;
const GUESTS: usize = 64;
/// Connections that name the same member: a PC that comes back before the old connection is known to be dead.
const SAME_MEMBER: usize = 2;

pub type Peer = u64;

pub enum Role {
    Host {
        identity: Identity,
    },
    Guest {
        /// The member that owns the session, as Spotify says.
        host: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Somebody is there who knows the token, names the owner as its member and was the first to do so. That is all that
    /// can be known: see `docs/spec/jam-together.md` §3.
    Host,
    HostGone,
    /// Two claim to be the host. None of them is believed until the channel is opened again.
    TwoHosts,
    /// The other side speaks another version.
    OtherVersion,
    Guest {
        peer: Peer,
        member: String,
    },
    GuestGone(Peer),
    /// From the host: the newest of its kind.
    State {
        kind: u8,
        body: Vec<u8>,
    },
    /// From a guest.
    Wish {
        peer: Peer,
        kind: u8,
        body: Vec<u8>,
    },
    /// From the host: a part of something large.
    Piece {
        kind: u8,
        body: Vec<u8>,
    },
}

struct Inner {
    began: Instant,
    links: Mutex<HashMap<Peer, (String, Arc<Link>)>>,
    states: Mutex<BTreeMap<u8, Arc<[u8]>>>,
    members: Mutex<HashSet<String>>,
    closing: watch::Sender<bool>,
    woke: Notify,
}

impl Inner {
    fn links(&self) -> MutexGuard<'_, HashMap<Peer, (String, Arc<Link>)>> {
        self.links.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn states(&self) -> MutexGuard<'_, BTreeMap<u8, Arc<[u8]>>> {
        self.states.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn members(&self) -> MutexGuard<'_, HashSet<String>> {
        self.members.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn welcome(&self, member: &str) -> bool {
        self.members().contains(member) && self.links().values().filter(|(m, _)| m == member).count() < SAME_MEMBER
    }

    fn woke(&self) {
        self.links().values().for_each(|(_, link)| link.probe());
        self.woke.notify_one();
    }
}

/// An open channel. Ends when it is dropped.
pub struct Channel {
    inner: Arc<Inner>,
    task: Option<JoinHandle<()>>,
}

impl Channel {
    /// `me` is the own member in the session. Has to be called inside tokio.
    pub fn open(
        token: &str,
        me: &str,
        role: Role,
        way: Arc<dyn Way>,
        meeting: Arc<dyn Meeting>,
    ) -> (Self, mpsc::Receiver<Event>) {
        let (events, receiver) = mpsc::channel(64);
        let inner = Arc::new(Inner {
            began: Instant::now(),
            links: Mutex::default(),
            states: Mutex::default(),
            members: Mutex::default(),
            closing: watch::Sender::new(false),
            woke: Notify::new(),
        });
        let end = Ends { inner: inner.clone(), keys: Keys::new(token), me: me.into(), way, meeting, events };
        let task = tokio::spawn(async move {
            let mut closing = end.inner.closing.subscribe();
            let way = end.way.clone();
            match role {
                Role::Host { identity } => end.host(Arc::new(identity), &mut closing).await,
                Role::Guest { host } => end.guest(host, &mut closing).await,
            }
            way.close().await;
        });
        (Self { inner, task: Some(task) }, receiver)
    }

    /// Who is in the Jam. The host lets nobody else in, and sends away who is not in it any more.
    pub fn members(&self, members: impl IntoIterator<Item = String>) {
        let members: HashSet<String> = members.into_iter().collect();
        self.inner.links().values().filter(|(m, _)| !members.contains(m)).for_each(|(_, link)| link.goodbye());
        *self.inner.members() = members;
    }

    /// Says to all guests, also to those who come later, how something is now. `kind` is one of 16 to 127.
    pub fn state(&self, kind: u8, body: &[u8]) -> bool {
        if sort(kind) != Sort::State || body.len() >= FRAME {
            return false;
        }
        let body: Arc<[u8]> = body.into();
        // The lock of the states is held, so that nobody who comes at this moment gets the old one last.
        let mut states = self.inner.states();
        states.insert(kind, body.clone());
        self.inner.links().values().for_each(|(_, link)| link.state(kind, body.clone()));
        true
    }

    /// Asks the host for something. `kind` is one of 128 to 191. False without a host, or when too much waits.
    pub fn wish(&self, kind: u8, body: &[u8]) -> bool {
        sort(kind) == Sort::Wish
            && body.len() < FRAME
            && self.inner.links().values().next().is_some_and(|(_, link)| link.wish(kind, body))
    }

    /// Sends a guest a part of something large. `kind` is one of 192 to 255. Waits while enough is under way, and says
    /// `false` when the guest is gone.
    pub async fn piece(&self, to: Peer, kind: u8, body: &[u8]) -> bool {
        let link = self.inner.links().get(&to).map(|(_, link)| link.clone());
        let Some(link) = link.filter(|_| sort(kind) == Sort::Piece && body.len() < FRAME) else { return false };
        link.piece(kind, body).await
    }

    /// The PC woke up or has another network.
    pub fn woke(&self) {
        self.inner.woke();
    }

    /// The clock of this channel in µs. What the host writes into a state, guests understand with [`Self::host_time`].
    pub fn time(&self) -> u64 {
        self.inner.began.elapsed().as_micros() as u64
    }

    /// What [`Self::time`] says at the host at this moment, and by how much that can be wrong, in µs.
    pub fn host_time(&self) -> Option<(u64, u64)> {
        let links = self.inner.links();
        let (way, distance) = links.values().next()?.1.clock.lock().unwrap_or_else(|e| e.into_inner()).best()?;
        Some((self.time().checked_add_signed(distance)?, way / 2))
    }

    /// Says goodbye, and waits for nothing.
    pub fn leave(&self) {
        self.inner.closing.send_replace(true);
    }

    /// Says goodbye and waits until nothing is left.
    pub async fn close(mut self) {
        self.leave();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.leave();
    }
}

#[derive(Clone)]
struct Ends {
    inner: Arc<Inner>,
    keys: Keys,
    me: String,
    way: Arc<dyn Way>,
    meeting: Arc<dyn Meeting>,
    events: mpsc::Sender<Event>,
}

/// Each time twice as long, up to the longest.
struct Rest(Duration);

impl Rest {
    const SHORTEST: Duration = Duration::from_secs(2);

    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = (now * 2).min(LONGEST_REST);
        now
    }
}

impl Ends {
    async fn tell(&self, event: Event) {
        let _ = self.events.send(event).await;
    }

    async fn host(self, identity: Arc<Identity>, closing: &mut watch::Receiver<bool>) {
        let mut guests = JoinSet::new();
        let places = Arc::new(Semaphore::new(HANDSHAKES));
        let mut next = 0;
        let publish = self.publish(&identity);
        tokio::pin!(publish);
        loop {
            tokio::select! {
                () = closed(closing) => break,
                () = &mut publish => {}
                Some(_) = guests.join_next() => {}
                call = self.way.accept() => match call {
                    Ok(pipe) => {
                        let Ok(place) = places.clone().try_acquire_owned() else { continue };
                        next += 1;
                        let (ends, identity) = (self.clone(), identity.clone());
                        guests.spawn(async move { ends.welcome(next, pipe, &identity, place).await });
                    }
                    Err(_) => sleep(Duration::from_secs(1)).await,
                },
            }
        }
        self.inner.links().values().for_each(|(_, link)| link.goodbye());
        // Who is in the middle of a handshake is not waited for.
        let _ = timeout(Duration::from_secs(1), async { while guests.join_next().await.is_some() {} }).await;
    }

    async fn publish(&self, identity: &Identity) {
        let mut rest = Rest(Rest::SHORTEST);
        loop {
            let work = async {
                let record =
                    Record { key: identity.key(), member: self.me.clone(), address: self.way.address().await? };
                self.meeting.leave(&self.keys.place, &record.seal(&self.keys.record)?).await
            };
            let after = if work.await.is_ok() {
                rest = Rest(Rest::SHORTEST);
                AGAIN
            } else {
                rest.next()
            };
            tokio::select! {
                () = sleep(after) => {}
                () = self.way.moved() => sleep(CHANGES).await,
                () = self.inner.woke.notified() => self.way.woke().await,
            }
        }
    }

    async fn welcome(&self, peer: Peer, pipe: Pipe, identity: &Identity, place: tokio::sync::OwnedSemaphorePermit) {
        let met = greet_guest(pipe, &self.keys.channel, &self.me, identity, |m| self.inner.welcome(m)).await;
        drop(place);
        let Ok(met) = met else { return };
        let member = met.member.clone();
        let link = {
            let states = self.inner.states();
            let mut links = self.inner.links();
            // Several handshakes with the same name can have been under way at once.
            let same = links.values().filter(|(m, _)| *m == member).count();
            if links.len() >= GUESTS || same >= SAME_MEMBER || *self.inner.closing.borrow() {
                return;
            }
            let link = Link::new(self.inner.began, states.clone());
            links.insert(peer, (member.clone(), link.clone()));
            link
        };
        self.tell(Event::Guest { peer, member }).await;
        let _ =
            link.run(met, false, |s| s == Sort::Wish, |kind, body| self.tell(Event::Wish { peer, kind, body })).await;
        self.inner.links().remove(&peer);
        self.tell(Event::GuestGone(peer)).await;
    }

    async fn guest(self, host: String, closing: &mut watch::Receiver<bool>) {
        let search = async {
            tokio::select! {
                () = self.search(&host) => {}
                () = async { loop {
                    self.way.moved().await;
                    sleep(CHANGES).await;
                    self.inner.woke();
                } } => {}
            }
            // Two hosts: nothing more to do until the channel is closed.
            std::future::pending::<()>().await
        };
        tokio::pin!(search);
        tokio::select! {
            () = closed(closing) => {}
            () = &mut search => {}
        }
        let links: Vec<_> = self.inner.links().values().map(|(_, link)| link.clone()).collect();
        if !links.is_empty() {
            links.iter().for_each(|link| link.goodbye());
            // The connection runs inside the search, and ends with the goodbye.
            let gone = async {
                while !self.inner.links().is_empty() {
                    sleep(Duration::from_millis(5)).await
                }
            };
            let _ = timeout(Duration::from_secs(1), async {
                tokio::select! { () = gone => {}, () = search => {} }
            })
            .await;
        }
    }

    /// Looks for the host and stays with it, until two claim to be it.
    async fn search(&self, host: &str) {
        let (mut trust, mut rest, mut told) = (Trust::default(), Rest(Rest::SHORTEST), false);
        let mut last: Option<Record> = None;
        loop {
            let mut met = false;
            for again in [true, false] {
                let record = if again { last.clone() } else { self.look().await.filter(|r| r.member == host) };
                // What just failed is not tried a second time.
                let Some(record) = record.filter(|r| again || last.as_ref() != Some(r)) else { continue };
                let began = Instant::now();
                match self.visit(&record, host, &mut trust, &mut told).await {
                    Visit::Was => {
                        met = began.elapsed() >= GOOD;
                        last = Some(record);
                        break;
                    }
                    Visit::Not => {}
                    Visit::Nobody => {
                        self.tell(Event::TwoHosts).await;
                        return;
                    }
                }
            }
            if met {
                rest = Rest(Rest::SHORTEST);
                continue;
            }
            tokio::select! {
                () = sleep(rest.next()) => {}
                () = self.inner.woke.notified() => {
                    self.way.woke().await;
                    rest = Rest(Rest::SHORTEST);
                }
            }
        }
    }

    async fn look(&self) -> Option<Record> {
        let sealed = timeout(LOOK, self.meeting.look(&self.keys.place)).await.ok()?.ok()??;
        Record::open(&self.keys.record, &sealed)
    }

    async fn visit(&self, to: &Record, host: &str, trust: &mut Trust, told: &mut bool) -> Visit {
        let met = async {
            let pipe = timeout(DIAL, self.way.dial(&to.address)).await??;
            greet_host(pipe, &self.keys.channel, &self.me).await
        };
        let met: io::Result<Option<Met>> = met.await;
        let met = match met {
            Ok(Some(met)) if met.member == host => met,
            Ok(None) if !std::mem::replace(told, true) => {
                self.tell(Event::OtherVersion).await;
                return Visit::Not;
            }
            _ => return Visit::Not,
        };
        match trust.answered(met.key) {
            Verdict::Believe => {}
            Verdict::Wait => return Visit::Not,
            Verdict::Nobody => return Visit::Nobody,
        }
        let link = Link::new(self.inner.began, BTreeMap::new());
        self.inner.links().insert(0, (host.into(), link.clone()));
        self.tell(Event::Host).await;
        let _ = link
            .run(
                met,
                true,
                |s| matches!(s, Sort::State | Sort::Piece),
                |kind, body| {
                    self.tell(if sort(kind) == Sort::State {
                        Event::State { kind, body }
                    } else {
                        Event::Piece { kind, body }
                    })
                },
            )
            .await;
        self.inner.links().clear();
        trust.lost();
        self.tell(Event::HostGone).await;
        Visit::Was
    }
}

async fn closed(closing: &mut watch::Receiver<bool>) {
    let _ = closing.wait_for(|c| *c).await;
}

enum Visit {
    Was,
    Not,
    Nobody,
}
