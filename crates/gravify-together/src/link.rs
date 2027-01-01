//! One connection: who is there, and then sealed frames until one side is gone.
use crate::keys::{signed, Identity};
use crate::noise::{broken, Cipher, Handshake, TAG};
use crate::record::{put, take, NAME};
use crate::way::Pipe;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::time::{sleep_until, timeout, Instant};

pub(crate) const VERSION: u8 = 1;
/// Longest content of a frame, with the byte that says what it is.
pub const FRAME: usize = 16 * 1024;
/// So much of something large may be under way.
pub(crate) const WINDOW: usize = 128 * 1024;
/// So much is taken before the other side hears of it.
const TAKEN_AFTER: usize = WINDOW / 4;
const WISHES: usize = 64;
/// The longest silence of a side that is there.
const SILENCE: Duration = Duration::from_secs(40);
const PING_AFTER: Duration = Duration::from_secs(15);
/// For an answer after sleep.
const PROBE: Duration = Duration::from_secs(6);
const HANDSHAKE: Duration = Duration::from_secs(10);
/// Frames in a second that are no pieces, and how many at once.
const RATE: f64 = 100.;
const BURST: f64 = 400.;
/// Pings at the start, for the clock.
const FIRST_PINGS: u8 = 5;
const FIRST_PINGS_EVERY: Duration = Duration::from_millis(200);

const PING: u8 = 1;
const PONG: u8 = 2;
const TAKEN: u8 = 3;
const GOODBYE: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sort {
    /// For the channel itself, or from a newer version.
    Own,
    State,
    Wish,
    Piece,
}

pub(crate) fn sort(kind: u8) -> Sort {
    match kind {
        0..=15 => Sort::Own,
        16..=127 => Sort::State,
        128..=191 => Sort::Wish,
        192..=255 => Sort::Piece,
    }
}

async fn write_message(pipe: &mut Pipe, message: &[u8]) -> io::Result<()> {
    let mut all = Vec::with_capacity(message.len() + 2);
    put(&mut all, message)?;
    pipe.write.write_all(&all).await?;
    pipe.write.flush().await
}

async fn read_message(pipe: &mut Pipe) -> io::Result<Vec<u8>> {
    let len = pipe.read.read_u16().await?.into();
    if len > 1024 {
        return Err(broken("too long"));
    }
    let mut message = vec![0; len];
    pipe.read.read_exact(&mut message).await?;
    Ok(message)
}

fn handshake(psk: &[u8; 32]) -> Handshake {
    Handshake::new(psk, b"gravify together")
}

fn to_sign(hash: &[u8; 32]) -> Vec<u8> {
    [b"gravify together: I am the host".as_slice(), hash].concat()
}

/// What the other side said about itself, and how to talk to it.
pub(crate) struct Met {
    pub member: String,
    /// Of a host, and its signature was right.
    pub key: [u8; 32],
    pub pipe: Pipe,
    pub send: Cipher,
    pub get: Cipher,
}

/// `Ok(None)`: the other side has another version.
pub(crate) async fn greet_host(mut pipe: Pipe, psk: &[u8; 32], me: &str) -> io::Result<Option<Met>> {
    let work = async {
        let mut h = handshake(psk);
        let mut content = vec![VERSION];
        put(&mut content, me.as_bytes())?;
        let begun = h.begin()?;
        write_message(&mut pipe, &h.finish(begun, content)?).await?;
        let (hash, content) = h.read(&read_message(&mut pipe).await?)?;
        if content.first().is_some_and(|v| *v != VERSION) {
            return Ok(None);
        }
        let short = || broken("short");
        let (key, rest) = content.get(1..).and_then(|c| c.split_first_chunk::<32>()).ok_or_else(short)?;
        let (signature, mut rest) = rest.split_first_chunk::<64>().ok_or_else(short)?;
        if !signed(key, &to_sign(&hash), signature) {
            return Err(broken("wrong signature"));
        }
        let (key, member) = (*key, name(&mut rest)?);
        let (mut send, get) = h.split();
        // Proves that we are here now, and that our first message was not a recorded one.
        let mut here = vec![0];
        send.seal(&[], &mut here)?;
        write_message(&mut pipe, &here).await?;
        Ok(Some(Met { member, key, pipe, send, get }))
    };
    timeout(HANDSHAKE, work).await?
}

pub(crate) async fn greet_guest(
    mut pipe: Pipe,
    psk: &[u8; 32],
    me: &str,
    identity: &Identity,
    welcome: impl Fn(&str) -> bool,
) -> io::Result<Met> {
    let work = async {
        let mut h = handshake(psk);
        let (_, content) = h.read(&read_message(&mut pipe).await?)?;
        let (version, mut rest) = content.split_first().ok_or_else(|| broken("short"))?;
        let member = if *version == VERSION { Some(name(&mut rest)?) } else { None };
        if member.as_ref().is_some_and(|m| !welcome(m)) {
            return Err(broken("not in the Jam"));
        }
        let begun = h.begin()?;
        let mut content = vec![VERSION];
        content.extend(identity.key());
        content.extend(identity.sign(&to_sign(&h.hash())));
        put(&mut content, me.as_bytes())?;
        write_message(&mut pipe, &h.finish(begun, content)?).await?;
        let member = member.ok_or_else(|| broken("another version"))?;
        let (mut get, send) = h.split();
        get.open(&[], &mut read_message(&mut pipe).await?)?;
        Ok(Met { member, key: [0; 32], pipe, send, get })
    };
    timeout(HANDSHAKE, work).await?
}

fn name(rest: &mut &[u8]) -> io::Result<String> {
    let name = take(rest).filter(|n| !n.is_empty() && n.len() <= NAME).ok_or_else(|| broken("no name"))?;
    String::from_utf8(name.to_vec()).map_err(|_| broken("no name"))
}

/// Where the clock of the host stands, from the guest's own.
#[derive(Default)]
pub(crate) struct Clock(VecDeque<(u64, i64)>);

impl Clock {
    /// All in µs: sent and received on our clock, answered on the other one.
    fn answered(&mut self, sent: u64, answered: u64, received: u64) {
        let Some(way) = received.checked_sub(sent).filter(|w| *w < 10_000_000) else { return };
        if self.0.len() == 8 {
            self.0.pop_front();
        }
        self.0.push_back((way, answered.wrapping_sub(sent + way / 2) as i64));
    }

    /// Longest time there and back, and the distance, of the answer with the shortest way.
    pub fn best(&self) -> Option<(u64, i64)> {
        self.0.iter().min().copied()
    }
}

#[derive(Default)]
struct Out {
    goodbye: bool,
    ping: bool,
    pong: Option<u64>,
    taken: usize,
    states: BTreeMap<u8, Arc<[u8]>>,
    wishes: VecDeque<Vec<u8>>,
    pieces: VecDeque<Vec<u8>>,
    waiting: usize,
    under_way: usize,
    ended: bool,
}

impl Out {
    fn next(&mut self, now: impl Fn() -> u64) -> Option<Vec<u8>> {
        if self.goodbye {
            return Some(vec![GOODBYE]);
        }
        if let Some(theirs) = self.pong.take() {
            return Some([&[PONG][..], &theirs.to_be_bytes(), &now().to_be_bytes()].concat());
        }
        if std::mem::take(&mut self.ping) {
            return Some([&[PING][..], &now().to_be_bytes()].concat());
        }
        if self.taken >= TAKEN_AFTER {
            let n = std::mem::take(&mut self.taken) as u32;
            return Some([&[TAKEN][..], &n.to_be_bytes()].concat());
        }
        if let Some((kind, body)) = self.states.pop_first() {
            return Some([&[kind][..], &body].concat());
        }
        if let Some(wish) = self.wishes.pop_front() {
            return Some(wish);
        }
        let piece = self.pieces.pop_front_if(|p| self.under_way + p.len() <= WINDOW)?;
        self.under_way += piece.len();
        self.waiting -= piece.len();
        Some(piece)
    }
}

/// The part of a connection that others hold.
pub(crate) struct Link {
    out: Mutex<Out>,
    more: Notify,
    room: Notify,
    deadline: Mutex<Instant>,
    sooner: Notify,
    pub clock: Mutex<Clock>,
    began: Instant,
}

impl Link {
    /// `began` is the zero of our clock.
    pub fn new(began: Instant, states: BTreeMap<u8, Arc<[u8]>>) -> Arc<Self> {
        Arc::new(Self {
            out: Mutex::new(Out { states, ..Out::default() }),
            more: Notify::new(),
            room: Notify::new(),
            deadline: Mutex::new(Instant::now() + SILENCE),
            sooner: Notify::new(),
            clock: Mutex::default(),
            began,
        })
    }

    fn out(&self) -> MutexGuard<'_, Out> {
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> u64 {
        self.began.elapsed().as_micros() as u64
    }

    fn tell(&self, change: impl FnOnce(&mut Out)) {
        change(&mut self.out());
        self.more.notify_one();
    }

    pub fn state(&self, kind: u8, body: Arc<[u8]>) {
        self.tell(|o| drop(o.states.insert(kind, body)));
    }

    /// False when too many wait already.
    pub fn wish(&self, kind: u8, body: &[u8]) -> bool {
        let mut fits = false;
        self.tell(|o| {
            fits = o.wishes.len() < WISHES && !o.ended;
            if fits {
                o.wishes.push_back([&[kind][..], body].concat());
            }
        });
        fits
    }

    /// Waits while there is enough to send. False when the other side is gone.
    pub async fn piece(&self, kind: u8, body: &[u8]) -> bool {
        loop {
            let room = self.room.notified();
            tokio::pin!(room);
            room.as_mut().enable();
            {
                let mut out = self.out();
                if out.ended || out.goodbye {
                    return false;
                }
                if out.waiting + body.len() < WINDOW {
                    out.waiting += body.len() + 1;
                    out.pieces.push_back([&[kind][..], body].concat());
                    break;
                }
            }
            room.await;
        }
        self.more.notify_one();
        true
    }

    pub fn goodbye(&self) {
        self.tell(|o| o.goodbye = true);
        self.room.notify_waiters();
    }

    /// The PC slept or has another network: the other side has to answer now.
    pub fn probe(&self) {
        self.tell(|o| o.ping = true);
        *self.deadline.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now() + PROBE;
        self.sooner.notify_one();
    }

    /// Runs the connection until it ends. `get` takes what arrives for the program.
    pub async fn run<F: Future<Output = ()>>(
        &self,
        met: Met,
        asks: bool,
        may: impl Fn(Sort) -> bool,
        get: impl FnMut(u8, Vec<u8>) -> F,
    ) -> io::Result<()> {
        let Met { pipe: Pipe { read, write }, send, get: open, .. } = met;
        let ended = tokio::select! {
            r = self.read(read, open, may, get) => r,
            r = self.write(write, send, if asks { FIRST_PINGS } else { 0 }) => r,
            () = self.silent() => Err(io::ErrorKind::TimedOut.into()),
        };
        self.out().ended = true;
        self.room.notify_waiters();
        ended
    }

    async fn silent(&self) {
        loop {
            let until = *self.deadline.lock().unwrap_or_else(|e| e.into_inner());
            if Instant::now() >= until {
                return;
            }
            tokio::select! {
                () = sleep_until(until) => {}
                () = self.sooner.notified() => {}
            }
        }
    }

    async fn write(
        &self,
        mut pipe: Box<dyn tokio::io::AsyncWrite + Send + Unpin>,
        mut cipher: Cipher,
        mut first_pings: u8,
    ) -> io::Result<()> {
        let mut ping_at = if first_pings > 0 { Instant::now() } else { Instant::now() + PING_AFTER };
        loop {
            let next = self.out().next(|| self.now());
            let Some(mut frame) = next else {
                pipe.flush().await?;
                tokio::select! {
                    () = self.more.notified() => {}
                    () = sleep_until(ping_at) => {
                        self.out().ping = true;
                        first_pings = first_pings.saturating_sub(1);
                        ping_at = Instant::now() + if first_pings > 0 { FIRST_PINGS_EVERY } else { PING_AFTER };
                    }
                }
                continue;
            };
            let (kind, large) = (frame[0], sort(frame[0]) == Sort::Piece);
            cipher.seal(&[], &mut frame)?;
            pipe.write_u16(frame.len() as u16).await?;
            pipe.write_all(&frame).await?;
            if kind == GOODBYE {
                pipe.flush().await?;
                let _ = pipe.shutdown().await;
                return Ok(());
            }
            if first_pings == 0 {
                ping_at = Instant::now() + PING_AFTER;
            }
            if large {
                self.room.notify_waiters();
            }
        }
    }

    async fn read<F: Future<Output = ()>>(
        &self,
        mut pipe: Box<dyn tokio::io::AsyncRead + Send + Unpin>,
        mut cipher: Cipher,
        may: impl Fn(Sort) -> bool,
        mut get: impl FnMut(u8, Vec<u8>) -> F,
    ) -> io::Result<()> {
        let (mut allowed, mut counted) = (BURST, Instant::now());
        loop {
            let len: usize = pipe.read_u16().await?.into();
            if !(TAG + 1..=FRAME + TAG).contains(&len) {
                return Err(broken("length"));
            }
            let mut frame = vec![0; len];
            pipe.read_exact(&mut frame).await?;
            cipher.open(&[], &mut frame)?;
            *self.deadline.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now() + SILENCE;
            let kind = frame[0];
            let sort = sort(kind);
            // How often something is taken is up to what we send: it has to be a good part of that, see below.
            if sort != Sort::Piece && kind != TAKEN {
                let now = Instant::now();
                allowed = (allowed + (now - counted).as_secs_f64() * RATE).min(BURST) - 1.;
                counted = now;
                if allowed < 0. {
                    return Err(broken("too much"));
                }
            }
            let number = |at: usize| frame.get(at..at + 8).map(|b| u64::from_be_bytes(b.try_into().expect("8 bytes")));
            match kind {
                PING => {
                    let theirs = number(1).ok_or_else(|| broken("short"))?;
                    self.tell(|o| o.pong = Some(theirs));
                }
                PONG => {
                    let (Some(sent), Some(answered)) = (number(1), number(9)) else { return Err(broken("short")) };
                    // Our own clock comes back. Anything above it was not sent by us.
                    self.clock.lock().unwrap_or_else(|e| e.into_inner()).answered(sent, answered, self.now());
                }
                TAKEN => {
                    let n = frame.get(1..5).ok_or_else(|| broken("short"))?;
                    let n = u32::from_be_bytes(n.try_into().expect("4 bytes")) as usize;
                    if n < TAKEN_AFTER {
                        return Err(broken("too little to speak of"));
                    }
                    let mut out = self.out();
                    out.under_way = out.under_way.checked_sub(n).ok_or_else(|| broken("more than was sent"))?;
                    drop(out);
                    self.more.notify_one();
                }
                GOODBYE => return Ok(()),
                _ if sort == Sort::Own => {}
                _ if !may(sort) => return Err(broken("not for this side")),
                _ => {
                    let size = frame.len();
                    frame.remove(0);
                    get(kind, frame).await;
                    if sort == Sort::Piece {
                        self.tell(|o| o.taken += size);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_goes_before_a_piece_and_the_newest_counts() {
        let link = Link::new(Instant::now(), BTreeMap::new());
        {
            let mut out = link.out();
            (0..3).for_each(|n| out.pieces.push_back(vec![200, n]));
            out.waiting = 6;
        }
        assert!(link.wish(130, b"w"));
        link.state(20, Arc::from(*b"old"));
        link.state(20, Arc::from(*b"new"));
        link.state(17, Arc::from(*b"x"));
        let all: Vec<_> = std::iter::from_fn(|| link.out().next(|| 0)).collect();
        assert_eq!(
            all,
            [b"\x11x".to_vec(), b"\x14new".to_vec(), b"\x82w".to_vec(), vec![200, 0], vec![200, 1], vec![200, 2]]
        );
    }

    #[test]
    fn pieces_wait_until_others_were_taken() {
        let link = Link::new(Instant::now(), BTreeMap::new());
        link.out().under_way = WINDOW - 1;
        link.out().pieces.push_back(vec![200, 0]);
        link.out().waiting = 2;
        assert_eq!(link.out().next(|| 0), None);
        link.out().under_way = 0;
        assert!(link.out().next(|| 0).is_some());
    }

    #[test]
    fn the_answer_with_the_shortest_way_sets_the_clock() {
        let mut c = Clock::default();
        c.answered(1_000, 51_000 + 40_000, 1_000 + 100_000);
        c.answered(200_000, 250_000 + 1_000, 202_000);
        c.answered(5, 0, 4);
        assert_eq!(c.best(), Some((2_000, 50_000)));
    }

    /// A guest that knows the token and sends what it likes. Says how the host ended, after how long, and what it took.
    async fn against(frames: impl Iterator<Item = Vec<u8>>) -> (io::Result<()>, Duration, usize) {
        let (a, b) = tokio::io::duplex(1 << 20);
        let (identity, psk) = (Identity::new(&[1; 32]), [5; 32]);
        let (host, guest) = tokio::join!(
            greet_guest(Pipe::new(a), &psk, "mira", &identity, |_| true),
            greet_host(Pipe::new(b), &psk, "ben")
        );
        let Met { mut pipe, mut send, .. } = guest.unwrap().unwrap();
        for mut frame in frames {
            send.seal(&[], &mut frame).unwrap();
            pipe.write.write_u16(frame.len() as u16).await.unwrap();
            pipe.write.write_all(&frame).await.unwrap();
        }
        let (began, got) = (Instant::now(), std::cell::Cell::new(0));
        let link = Link::new(began, BTreeMap::new());
        let ended = link
            .run(
                host.unwrap(),
                false,
                |s| s == Sort::Wish,
                |_, _| {
                    got.set(got.get() + 1);
                    async {}
                },
            )
            .await;
        assert!(!link.piece(200, b"x").await && !link.wish(130, b"x"), "nothing waits for who is gone");
        (ended, began.elapsed(), got.get())
    }

    #[tokio::test(start_paused = true)]
    async fn bad_frames_end_the_connection_at_once() {
        for (name, frame) in [
            ("short ping", vec![PING, 1]),
            ("short pong", vec![PONG; 9]),
            ("short taken", vec![TAKEN]),
            ("taken nothing", vec![TAKEN, 0, 0, 0, 0]),
            ("taken what was never sent", vec![TAKEN, 0, 1, 0, 0]),
            ("a state from a guest", vec![16]),
            ("a piece from a guest", vec![192]),
            ("nothing", vec![]),
            ("too long", vec![130; FRAME + 1]),
        ] {
            let (ended, after, got) = against([frame].into_iter()).await;
            assert!(ended.is_err() && after < Duration::from_secs(1) && got == 0, "{name}: {ended:?} {after:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn no_frames_break_it() {
        let mut dice = crate::dice(0x6a61_6d03);
        for round in 0..1500 {
            let frames: Vec<Vec<u8>> = (0..1 + dice(12))
                .map(|_| {
                    let kind = [PING, PONG, TAKEN, 130, 190, 192, 16, dice(256) as u8][dice(8)];
                    let body =
                        (0..[4, 8, 16, dice(40), dice(FRAME)][dice(5)]).map(|_| [0, 255, dice(256) as u8][dice(3)]);
                    [kind].into_iter().chain(body).collect()
                })
                .collect();
            let (ended, after, _) = against(frames.into_iter()).await;
            assert!(ended.is_err() && after < SILENCE + PING_AFTER, "{round}: {after:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_flood_ends_it_and_unknown_kinds_do_not() {
        let (ended, _, got) = against((0..2000).map(|_| vec![130, 1])).await;
        assert!(ended.is_err() && got == BURST as usize, "{got}");
        let (ended, after, got) = against((5..=15).map(|kind| vec![kind, 9]).chain([vec![190, 1]])).await;
        // It lives until the silence is too long.
        assert_eq!((ended.unwrap_err().kind(), got), (io::ErrorKind::TimedOut, 1));
        assert!((SILENCE..SILENCE + PING_AFTER).contains(&after), "{after:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn after_sleep_a_dead_connection_is_noticed_soon() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let (identity, psk) = (Identity::new(&[1; 32]), [5; 32]);
        let (host, _guest) = tokio::join!(
            greet_guest(Pipe::new(a), &psk, "mira", &identity, |_| true),
            greet_host(Pipe::new(b), &psk, "ben")
        );
        let began = Instant::now();
        let link = Link::new(began, BTreeMap::new());
        let (ended, ()) = tokio::join!(link.run(host.unwrap(), false, |_| true, |_, _| async {}), async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            link.probe();
        });
        assert!(ended.is_err());
        assert_eq!(began.elapsed().as_secs(), 9);
    }

    #[tokio::test]
    async fn a_recorded_first_message_opens_nothing() {
        let (identity, psk) = (Identity::new(&[1; 32]), [5; 32]);
        let mut h = handshake(&psk);
        let begun = h.begin().unwrap();
        let first = h.finish(begun, vec![VERSION, 0, 1, b'b']).unwrap();
        let (a, b) = tokio::io::duplex(4096);
        let mut b = Pipe::new(b);
        write_message(&mut b, &first).await.unwrap();
        write_message(&mut b, &[0; 17]).await.unwrap();
        assert!(greet_guest(Pipe::new(a), &psk, "mira", &identity, |_| true).await.is_err());
    }

    #[tokio::test]
    async fn another_version_is_told_apart() {
        let (identity, psk) = (Identity::new(&[1; 32]), [5; 32]);
        let (a, b) = tokio::io::duplex(4096);
        let newer_host = async {
            let mut a = Pipe::new(a);
            let mut h = handshake(&psk);
            h.read(&read_message(&mut a).await.unwrap()).unwrap();
            let begun = h.begin().unwrap();
            write_message(&mut a, &h.finish(begun, vec![VERSION + 1]).unwrap()).await.unwrap();
        };
        assert!(tokio::join!(greet_host(Pipe::new(b), &psk, "ben"), newer_host).0.unwrap().is_none());

        let (a, b) = tokio::io::duplex(4096);
        let newer_guest = async {
            let mut b = Pipe::new(b);
            let mut h = handshake(&psk);
            let begun = h.begin().unwrap();
            write_message(&mut b, &h.finish(begun, vec![VERSION + 1]).unwrap()).await.unwrap();
            h.read(&read_message(&mut b).await.unwrap()).unwrap().1[0]
        };
        let (host, seen) = tokio::join!(greet_guest(Pipe::new(a), &psk, "mira", &identity, |_| true), newer_guest);
        assert!(host.is_err() && seen == VERSION);
    }

    /// With the right token, so that it is opened and read.
    #[tokio::test(start_paused = true)]
    async fn no_greeting_breaks_it() {
        let mut dice = crate::dice(0x6a61_6d07);
        let (identity, psk) = (Identity::new(&[1; 32]), [5; 32]);
        let mut met = 0;
        for round in 0..2000 {
            let mut change = |mut content: Vec<u8>| {
                for _ in 0..dice(4) {
                    let at = dice(content.len());
                    content[at] = [0, 255, 1, dice(256) as u8][dice(4)];
                }
                content.truncate(1 + dice(content.len() * 3));
                content
            };
            let (a, b) = tokio::io::duplex(4096);
            let mut b = Pipe::new(b);
            let member = if round % 2 == 0 {
                let guest = async {
                    let mut h = handshake(&psk);
                    let begun = h.begin().unwrap();
                    let first = h.finish(begun, change(vec![VERSION, 0, 3, b'b', b'e', b'n'])).unwrap();
                    write_message(&mut b, &first).await.unwrap();
                    let Ok(answer) = read_message(&mut b).await else { return };
                    h.read(&answer).unwrap();
                    let mut here = vec![0];
                    h.split().0.seal(&[], &mut here).unwrap();
                    let _ = write_message(&mut b, &here).await;
                };
                tokio::join!(greet_guest(Pipe::new(a), &psk, "mira", &identity, |_| true), guest)
                    .0
                    .ok()
                    .map(|m| m.member)
            } else {
                let host = async {
                    let mut h = handshake(&psk);
                    h.read(&read_message(&mut b).await.unwrap()).unwrap();
                    let begun = h.begin().unwrap();
                    let mut content = [&[VERSION][..], &identity.key()].concat();
                    content.extend(identity.sign(&to_sign(&h.hash())));
                    put(&mut content, b"mira").unwrap();
                    write_message(&mut b, &h.finish(begun, change(content)).unwrap()).await.unwrap();
                    let _ = read_message(&mut b).await;
                };
                tokio::join!(greet_host(Pipe::new(a), &psk, "ben"), host).0.ok().flatten().map(|m| m.member)
            };
            assert!(member.as_ref().is_none_or(|m| (1..=NAME).contains(&m.len())));
            met += usize::from(member.is_some());
        }
        assert!((200..1900).contains(&met), "{met}");
    }
}
