//! Two or more channels in one process: over memory with a clock that jumps, and over TCP inside this PC.
use gravify_together::*;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::Receiver;
use tokio::time::{advance, sleep, timeout, Instant};

const TOKEN: &str = "madeUpToken";

fn host_role(secret: u8) -> Role {
    Role::Host { identity: Identity::new(&[secret; 32]) }
}

fn guest_role() -> Role {
    Role::Guest { host: "mira".into() }
}

fn host(net: &Memory, secret: u8) -> (Channel, Receiver<Event>, Arc<MemoryWay>) {
    let way = Arc::new(net.pc());
    let (channel, events) = Channel::open(TOKEN, "mira", host_role(secret), way.clone(), Arc::new(net.clone()));
    channel.members(["ben".to_string(), "ada".to_string()]);
    (channel, events, way)
}

fn guest(net: &Memory, me: &str) -> (Channel, Receiver<Event>) {
    Channel::open(TOKEN, me, guest_role(), Arc::new(net.pc()), Arc::new(net.clone()))
}

async fn next(events: &mut Receiver<Event>) -> Event {
    timeout(Duration::from_secs(900), events.recv()).await.expect("an event").expect("an open channel")
}

async fn quiet(events: &mut Receiver<Event>, secs: u64) {
    assert_eq!(timeout(Duration::from_secs(secs), events.recv()).await.ok(), None);
}

#[tokio::test(start_paused = true)]
async fn a_guest_hears_the_host_and_asks_it() {
    let net = Memory::default();
    let (h, mut at_host, _) = host(&net, 1);
    assert!(h.state(16, b"old"));
    assert!(h.state(16, b"key -2"));
    let (g, mut at_guest) = guest(&net, "ben");
    assert_eq!(next(&mut at_guest).await, Event::Host);
    assert_eq!(next(&mut at_guest).await, Event::State { kind: 16, body: b"key -2".to_vec() });
    let Event::Guest { peer, member } = next(&mut at_host).await else { panic!() };
    assert_eq!(member, "ben");
    assert!(g.wish(128, b"piece 4"));
    assert_eq!(next(&mut at_host).await, Event::Wish { peer, kind: 128, body: b"piece 4".to_vec() });
    assert!(h.piece(peer, 192, b"bytes").await);
    assert_eq!(next(&mut at_guest).await, Event::Piece { kind: 192, body: b"bytes".to_vec() });
    // Kinds have a direction and a size.
    assert!(!h.state(128, b"") && !h.state(15, b"") && !h.state(16, &[0; FRAME]) && !g.wish(16, b""));
    assert!(!h.piece(peer, 16, b"").await && !h.piece(peer + 1, 192, b"").await);
    h.close().await;
    assert_eq!(next(&mut at_guest).await, Event::HostGone);
    g.close().await;
}

#[tokio::test(start_paused = true)]
async fn nothing_in_the_meeting_place_gives_the_token_or_a_name_away() {
    let net = Memory::default();
    let (_h, _e, _) = host(&net, 1);
    sleep(Duration::from_secs(1)).await;
    let [(place, record)] = &net.records()[..] else { panic!() };
    for secret in [TOKEN.as_bytes(), b"mira"] {
        assert!(
            !record.windows(secret.len()).any(|w| w == secret) && !place.windows(secret.len()).any(|w| w == secret)
        );
    }
    assert!(record.len() < 900);
}

#[tokio::test(start_paused = true)]
async fn another_token_another_owner_and_strangers_stay_outside() {
    let net = Memory::default();
    let (_h, mut at_host, _) = host(&net, 1);
    let to = |token: &str, me: &str, role| Channel::open(token, me, role, Arc::new(net.pc()), Arc::new(net.clone()));
    let (_a, mut a) = to("anotherToken", "ben", guest_role());
    let (_b, mut b) = to(TOKEN, "ben", Role::Guest { host: "noah".into() });
    let (_c, mut c) = to(TOKEN, "not in the Jam", guest_role());
    tokio::join!(quiet(&mut a, 300), quiet(&mut b, 300), quiet(&mut c, 300));
    assert!(at_host.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn who_leaves_the_jam_is_sent_away() {
    let net = Memory::default();
    let (h, _e, _) = host(&net, 1);
    let (_g, mut ben) = guest(&net, "ben");
    let (_g2, mut ada) = guest(&net, "ada");
    next(&mut ben).await;
    next(&mut ada).await;
    h.members(["ada".to_string()]);
    assert_eq!(next(&mut ben).await, Event::HostGone);
    quiet(&mut ben, 400).await;
    quiet(&mut ada, 1).await;
}

#[tokio::test(start_paused = true)]
async fn a_guest_follows_the_host_into_another_network() {
    let net = Memory::default();
    let (h, mut at_host, way) = host(&net, 1);
    let (_g, mut events) = guest(&net, "ben");
    next(&mut events).await;
    next(&mut at_host).await;
    way.move_away();
    sleep(Duration::from_secs(3)).await;
    // The old connection is dead: nobody says goodbye.
    h.members([]);
    h.members(["ben".to_string()]);
    assert_eq!(next(&mut events).await, Event::HostGone);
    let lost = Instant::now();
    assert_eq!(next(&mut events).await, Event::Host);
    assert!(lost.elapsed() < Duration::from_secs(10), "{:?}", lost.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_host_that_starts_again_is_the_same_one() {
    let net = Memory::default();
    let (h, _e, _) = host(&net, 1);
    let (_g, mut events) = guest(&net, "ben");
    next(&mut events).await;
    drop(h);
    assert_eq!(next(&mut events).await, Event::HostGone);
    let (_h, _e, _) = host(&net, 1);
    let began = Instant::now();
    assert_eq!(next(&mut events).await, Event::Host);
    assert!(began.elapsed() < Duration::from_secs(10));
}

#[tokio::test(start_paused = true)]
async fn another_host_counts_only_when_the_first_is_gone_for_a_minute() {
    let net = Memory::default();
    let (h, _e, _) = host(&net, 1);
    let (_g, mut events) = guest(&net, "ben");
    next(&mut events).await;
    // While the first is connected, nobody else is even looked at.
    let (_h2, _e2, _) = host(&net, 2);
    quiet(&mut events, 120).await;
    h.close().await;
    assert_eq!(next(&mut events).await, Event::HostGone);
    let gone = Instant::now();
    assert_eq!(next(&mut events).await, Event::Host);
    assert!((60..90).contains(&gone.elapsed().as_secs()), "{:?}", gone.elapsed());
}

#[tokio::test(start_paused = true)]
async fn of_two_hosts_at_once_none_is_believed() {
    let net = Memory::default();
    let (h, mut at_host, _) = host(&net, 1);
    let (g, mut events) = guest(&net, "ben");
    next(&mut events).await;
    next(&mut at_host).await;
    let (h2, _e2, _) = host(&net, 2);
    sleep(Duration::from_secs(20)).await;
    // A short break, in which the guest meets the other one, and then the first is back.
    h.members([]);
    assert_eq!(next(&mut events).await, Event::HostGone);
    sleep(Duration::from_secs(5)).await;
    h.members(["ben".to_string()]);
    assert_eq!(next(&mut events).await, Event::TwoHosts);
    let looks = net.looks();
    quiet(&mut events, 1000).await;
    assert_eq!(net.looks(), looks);
    drop((h, h2));
    g.close().await;
}

#[tokio::test(start_paused = true)]
async fn without_a_host_the_guest_asks_less_and_less_and_at_once_after_sleep() {
    let net = Memory::default();
    let (g, mut events) = guest(&net, "ben");
    quiet(&mut events, 3600).await;
    let looks = net.looks();
    assert!((10..25).contains(&looks), "{looks}");
    let (_h, _e, _) = host(&net, 1);
    advance(Duration::from_millis(10)).await;
    g.woke();
    let began = Instant::now();
    next(&mut events).await;
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_silent_connection_lives_and_a_dead_one_is_noticed() {
    let net = Memory::default();
    let (_h, mut at_host, _) = host(&net, 1);
    let (g, mut events) = guest(&net, "ben");
    next(&mut events).await;
    next(&mut at_host).await;
    tokio::join!(quiet(&mut events, 3600), quiet(&mut at_host, 3600));
    let (_, wrong) = g.host_time().unwrap();
    assert!(wrong < 1000, "{wrong}");
}

#[tokio::test]
async fn it_works_over_tcp_inside_this_pc() {
    let net = Memory::default();
    let way = Arc::new(Loopback::new().await.unwrap());
    let (h, mut at_host) = Channel::open(TOKEN, "mira", host_role(1), way, Arc::new(net.clone()));
    h.members(["ben".to_string()]);
    sleep(Duration::from_millis(100)).await;
    let way = Arc::new(Loopback::new().await.unwrap());
    let (g, mut events) = Channel::open(TOKEN, "ben", guest_role(), way, Arc::new(net.clone()));
    assert_eq!(next(&mut events).await, Event::Host);
    let Event::Guest { peer, .. } = next(&mut at_host).await else { panic!() };
    // 20 MB, and in the middle a state that does not wait behind them.
    let total = 20_000_000 / 16_000;
    let (sent, got) = tokio::join!(
        async {
            for n in 0..total {
                if n == total / 2 {
                    h.state(16, b"now");
                }
                assert!(h.piece(peer, 192, &[n as u8; 16_000]).await);
            }
            Instant::now()
        },
        async {
            let (mut pieces, mut state_at) = (0, None);
            while pieces < total {
                match next(&mut events).await {
                    Event::Piece { body, .. } => {
                        assert_eq!(body, [pieces as u8; 16_000]);
                        pieces += 1;
                    }
                    Event::State { .. } => state_at = Some(pieces),
                    other => panic!("{other:?}"),
                }
            }
            state_at
        }
    );
    let _ = sent;
    assert!(got.unwrap() <= total / 2 + 1, "{got:?}");
    sleep(Duration::from_secs(1)).await;
    let (at_host, wrong) = g.host_time().unwrap();
    assert!(at_host.abs_diff(h.time()) < 20_000 + wrong, "{at_host} {} {wrong}", h.time());
    g.close().await;
    h.close().await;
}

#[tokio::test(start_paused = true)]
async fn a_fast_line_is_no_flood() {
    let net = Memory::default();
    let (h, mut at_host, _) = host(&net, 1);
    let (_g, mut events) = guest(&net, "ben");
    next(&mut events).await;
    let Event::Guest { peer, .. } = next(&mut at_host).await else { panic!() };
    // The clock stands still: all of it comes in the same moment.
    let (sent, ()) = tokio::join!(
        async {
            for _ in 0..3000 {
                if !h.piece(peer, 192, &[1; 10_000]).await {
                    return false;
                }
            }
            true
        },
        async {
            for _ in 0..3000 {
                assert!(matches!(next(&mut events).await, Event::Piece { .. }));
            }
        }
    );
    assert!(sent);
}

#[tokio::test(start_paused = true)]
async fn one_member_gets_two_places_however_many_come_at_once() {
    let net = Memory::default();
    let (_h, mut at_host, _) = host(&net, 1);
    sleep(Duration::from_secs(1)).await;
    let all: Vec<_> = (0..6).map(|_| guest(&net, "ben")).collect();
    sleep(Duration::from_secs(1)).await;
    let came = std::iter::from_fn(|| at_host.try_recv().ok()).filter(|e| matches!(e, Event::Guest { .. })).count();
    assert_eq!(came, 2);
    drop(all);
}

/// Each time it is asked the network is another one.
struct Restless(MemoryWay);

#[async_trait::async_trait]
impl Way for Restless {
    async fn address(&self) -> std::io::Result<Vec<u8>> {
        self.0.address().await
    }
    async fn moved(&self) {
        sleep(Duration::from_millis(10)).await;
    }
    async fn accept(&self) -> std::io::Result<Pipe> {
        self.0.accept().await
    }
    async fn dial(&self, address: &[u8]) -> std::io::Result<Pipe> {
        self.0.dial(address).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_network_that_changes_all_the_time_makes_no_guest_ask_all_the_time() {
    let net = Memory::default();
    let way = Arc::new(Restless(net.pc()));
    let (_g, _events) = Channel::open(TOKEN, "ben", guest_role(), way, Arc::new(net.clone()));
    sleep(Duration::from_secs(60)).await;
    assert!((2..=30).contains(&net.looks()), "{} looks in a minute", net.looks());
}

/// Says nothing to the first question.
struct Deaf(Memory, std::sync::atomic::AtomicBool);

#[async_trait::async_trait]
impl Meeting for Deaf {
    async fn leave(&self, place: &[u8; 32], record: &[u8]) -> std::io::Result<()> {
        self.0.leave(place, record).await
    }
    async fn look(&self, place: &[u8; 32]) -> std::io::Result<Option<Vec<u8>>> {
        if !self.1.swap(true, std::sync::atomic::Ordering::Relaxed) {
            std::future::pending::<()>().await;
        }
        self.0.look(place).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_meeting_place_that_does_not_answer_is_asked_again() {
    let net = Memory::default();
    let (_h, _e, _) = host(&net, 1);
    let deaf = Arc::new(Deaf(net.clone(), false.into()));
    let (_g, mut events) = Channel::open(TOKEN, "ben", guest_role(), Arc::new(net.pc()), deaf);
    assert_eq!(next(&mut events).await, Event::Host);
}
