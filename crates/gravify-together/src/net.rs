//! The way over the internet: iroh for the connection, and the DHT of BitTorrent as the meeting place.
use crate::record::{put, take};
use crate::way::{Meeting, Pipe, Way};
use async_trait::async_trait;
use iroh::endpoint::{presets, Connection, Incoming, QuicTransportConfig, VarInt};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, TransportAddr, Watcher};
use mainline::{async_dht::AsyncDht, Dht, MutableItem, SigningKey};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokio::sync::{mpsc, Mutex as Waiting, Notify, OnceCell, Semaphore};
use tokio::time::timeout;

/// Anybody on the line can read it, so it does not say which program this is.
const ALPN: &[u8] = b"p2p";
/// So long the host waits for a relay before it says where it is without one.
const RELAY: Duration = Duration::from_secs(10);
/// Who passes things on where there is no direct way: the free relays of n0, from the list of iroh 1.7. The only place where they
/// are named. A test says when a newer iroh has others. Without any of them direct connections still work.
const RELAYS: [&str; 4] = [
    "https://use1-1.relay.n0.iroh.link.",
    "https://usw1-1.relay.n0.iroh.link.",
    "https://euc1-1.relay.n0.iroh.link.",
    "https://aps1-1.relay.n0.iroh.link.",
];
/// What the other side may send before somebody reads it. A wish is at most four times as large.
const AHEAD: u32 = 1 << 20;
/// So long the meeting place may think about a question.
const ANSWER: Duration = Duration::from_secs(30);
const ADDRESSES: usize = 12;
const INCOMING: usize = 16;

fn relays() -> RelayMode {
    RelayMode::custom(RELAYS.iter().filter_map(|url| url.parse().ok()))
}

/// One stream is all a channel needs. The usual limits are hundreds, for a stranger too.
fn narrow() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .stream_receive_window(VarInt::from_u32(AHEAD))
        .receive_window(VarInt::from_u32(AHEAD))
        .datagram_receive_buffer_size(None)
        .build()
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// Opens its sockets with the first question, not before.
#[derive(Default)]
pub struct Internet {
    open: OnceCell<Open>,
    opened: Notify,
    said: Mutex<Vec<u8>>,
    last: Mutex<Option<Connection>>,
    only_relay: bool,
    /// For tests. Otherwise [`RELAYS`].
    relays: Option<RelayMode>,
}

struct Open {
    endpoint: Endpoint,
    calls: Waiting<mpsc::Receiver<Pipe>>,
}

impl Internet {
    /// To try how it is where two PCs cannot reach each other directly.
    pub fn only_relay() -> Self {
        Self { only_relay: true, ..Self::default() }
    }

    async fn open(&self) -> io::Result<&Open> {
        let open = || async {
            let builder = Endpoint::builder(presets::Minimal)
                .relay_mode(self.relays.clone().unwrap_or_else(relays))
                .transport_config(narrow())
                .alpns(vec![ALPN.to_vec()]);
            let builder = if self.only_relay { builder.clear_ip_transports() } else { builder };
            let endpoint = builder.bind().await.map_err(other)?;
            let (door, calls) = mpsc::channel(1);
            tokio::spawn(answer(endpoint.clone(), door));
            Ok::<_, io::Error>(Open { endpoint, calls: Waiting::new(calls) })
        };
        let new = self.open.get().is_none();
        let open = self.open.get_or_try_init(open).await?;
        if new {
            self.opened.notify_waiters();
        }
        Ok(open)
    }

    /// Whether the newest connection that was dialed goes straight to the other PC. `None` without one.
    pub fn direct(&self) -> Option<bool> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let paths = last.as_ref()?.paths();
        let direct = paths.iter().find(|p| p.is_selected()).map(|p| p.is_ip());
        direct
    }
}

/// Takes calls until the endpoint is closed. Each has its own task: one that says nothing must not hold up the next.
async fn answer(endpoint: Endpoint, door: mpsc::Sender<Pipe>) {
    let places = Arc::new(Semaphore::new(INCOMING));
    while let Some(call) = endpoint.accept().await {
        let Ok(place) = places.clone().try_acquire_owned() else {
            call.refuse();
            continue;
        };
        let door = door.clone();
        tokio::spawn(async move {
            let pipe = timeout(Duration::from_secs(10), pick_up(call)).await;
            drop(place);
            if let Ok(Ok(pipe)) = pipe {
                let _ = door.send(pipe).await;
            }
        });
    }
}

async fn pick_up(call: Incoming) -> io::Result<Pipe> {
    let (write, read) = call.await.map_err(other)?.accept_bi().await.map_err(other)?;
    Ok(Pipe { read: Box::new(read), write: Box::new(write) })
}

fn pack(to: &EndpointAddr) -> io::Result<Vec<u8>> {
    let mut all = to.id.as_bytes().to_vec();
    let relay = to.relay_urls().next().map(ToString::to_string).unwrap_or_default();
    put(&mut all, relay.as_bytes())?;
    for address in to.ip_addrs().filter(|a| usable(a)).take(ADDRESSES) {
        put(&mut all, address.to_string().as_bytes())?;
    }
    Ok(all)
}

/// Relays only from our own list: a record must not send us to a server of somebody else's choice.
fn unpack(all: &[u8]) -> Option<EndpointAddr> {
    let (id, mut rest) = all.split_first_chunk::<32>()?;
    let mut to = EndpointAddr::new(EndpointId::from_bytes(id).ok()?);
    let relay = std::str::from_utf8(take(&mut rest)?).ok()?;
    let known = relays().relay_map().urls::<Vec<_>>();
    if let Some(relay) = known.into_iter().find(|k| k.as_str() == relay) {
        to = to.with_relay_url(relay);
    }
    let addresses = std::iter::from_fn(|| std::str::from_utf8(take(&mut rest)?).ok()?.parse().ok());
    Some(to.with_addrs(addresses.filter(usable).take(ADDRESSES).map(TransportAddr::Ip)))
}

fn usable(a: &SocketAddr) -> bool {
    // 127.0.0.1 can be written as an IPv6 address too.
    let ip = a.ip().to_canonical();
    let broadcast = matches!(ip, IpAddr::V4(v4) if v4.is_broadcast());
    a.port() > 0 && !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || broadcast)
}

#[async_trait]
impl Way for Internet {
    async fn address(&self) -> io::Result<Vec<u8>> {
        let endpoint = &self.open().await?.endpoint;
        let _ = timeout(RELAY, endpoint.online()).await;
        let address = pack(&endpoint.addr())?;
        self.said.lock().unwrap_or_else(|e| e.into_inner()).clone_from(&address);
        Ok(address)
    }

    async fn moved(&self) {
        // Most guests never meet a gravify. They are not to open a socket only to hear this.
        let open = loop {
            let opened = self.opened.notified();
            match self.open.get() {
                Some(open) => break open,
                None => opened.await,
            }
        };
        let mut addresses = open.endpoint.watch_addr();
        let said = self.said.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // A guest has not said anything: for it, each change after this moment counts.
        let said = if said.is_empty() { pack(&addresses.get()).unwrap_or_default() } else { said };
        loop {
            if pack(&addresses.get()).is_ok_and(|now| now != said) {
                return;
            }
            if addresses.updated().await.is_err() {
                return std::future::pending().await;
            }
        }
    }

    async fn accept(&self) -> io::Result<Pipe> {
        let open = self.open().await?;
        let call = open.calls.lock().await.recv().await;
        call.ok_or_else(|| io::ErrorKind::NotConnected.into())
    }

    async fn dial(&self, address: &[u8]) -> io::Result<Pipe> {
        let to = unpack(address).ok_or(io::ErrorKind::InvalidData)?;
        let connection = self.open().await?.endpoint.connect(to, ALPN).await.map_err(other)?;
        let (write, read) = connection.open_bi().await.map_err(other)?;
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(connection);
        Ok(Pipe { read: Box::new(read), write: Box::new(write) })
    }

    async fn woke(&self) {
        if let Some(open) = self.open.get() {
            open.endpoint.network_change().await;
        }
    }

    async fn close(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(open) = self.open.get() {
            open.endpoint.close().await;
        }
    }
}

/// Starts a node for each question and ends it with the answer: a node that stays wakes up 20 times a second.
pub struct Mainline;

async fn node() -> io::Result<AsyncDht> {
    Ok(tokio::task::spawn_blocking(Dht::client).await.map_err(other)??.as_async())
}

#[async_trait]
impl Meeting for Mainline {
    async fn leave(&self, place: &[u8; 32], record: &[u8]) -> io::Result<()> {
        // A later record replaces an earlier one, also that of another PC.
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.as_millis() as i64);
        let item = MutableItem::new(SigningKey::from_bytes(place), record, now, None);
        timeout(ANSWER, node().await?.put_mutable(item, None)).await?.map(drop).map_err(other)
    }

    async fn look(&self, place: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
        let key = SigningKey::from_bytes(place).verifying_key().to_bytes();
        let item = timeout(ANSWER, node().await?.get_mutable_most_recent(&key, None)).await?;
        Ok(item.map(|item| item.value().to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_survives_and_a_bad_one_leads_nowhere() {
        let id = iroh::SecretKey::from_bytes(&[5; 32]).public();
        let relay = relays().relay_map().urls::<Vec<_>>().remove(0);
        let good: SocketAddr = "192.0.2.7:4000".parse().unwrap();
        let bad = ["127.0.0.1:80", "0.0.0.0:1", "224.0.0.1:5", "192.0.2.7:0", "[::1]:9", "[::ffff:127.0.0.1]:80"];
        let mut to = EndpointAddr::new(id).with_relay_url(relay.clone()).with_ip_addr(good);
        let packed = pack(&to).unwrap();
        assert_eq!(unpack(&packed), Some(to.clone()));
        bad.iter().for_each(|b| to = to.clone().with_ip_addr(b.parse().unwrap()));
        assert_eq!(pack(&to).unwrap(), packed);

        let mut all = id.as_bytes().to_vec();
        put(&mut all, b"https://relay.example.org/").unwrap();
        bad.iter().for_each(|b| put(&mut all, b.as_bytes()).unwrap());
        assert_eq!(unpack(&all), Some(EndpointAddr::new(id)));
        assert_eq!(unpack(&packed[..33]), None);

        let many = (0..40u16).fold(EndpointAddr::new(id), |to, n| {
            to.with_ip_addr(format!("[2001:db8:1111:2222:3333:4444:5555:{n:x}]:65000").parse().unwrap())
        });
        // With a name of full length and a relay it still fits into the record.
        assert!(pack(&many.with_relay_url(relay)).unwrap().len() <= crate::record::ROOM);
    }

    #[test]
    fn no_packed_address_breaks_it() {
        let mut dice = crate::dice(0x6a61_6d02);
        let id = iroh::SecretKey::from_bytes(&[5; 32]).public();
        let to = (1..=ADDRESSES as u8)
            .fold(EndpointAddr::new(id), |to, n| to.with_ip_addr(SocketAddr::from(([192, 0, 2, n], 4000))));
        let good = pack(&to).unwrap();
        for _ in 0..20_000 {
            let mut all = good.clone();
            for _ in 0..1 + dice(6) {
                let at = 32 + dice(all.len() - 32);
                all[at] = if dice(2) == 0 { b"0123456789.:[]"[dice(14)] } else { dice(256) as u8 };
            }
            all.truncate(32 + dice(all.len()));
            let Some(to) = unpack(&all) else { continue };
            assert!(
                to.relay_urls().next().is_none() && to.ip_addrs().all(usable) && to.ip_addrs().count() <= ADDRESSES
            );
        }
    }

    #[test]
    fn the_relays_are_those_of_this_iroh() {
        let urls = |mode: RelayMode| mode.relay_map().urls::<std::collections::BTreeSet<_>>();
        assert_eq!(urls(relays()), urls(RelayMode::Default));
    }

    /// A relay, and whoever looks at the line, can read this.
    #[test]
    fn the_first_packet_does_not_name_the_program() {
        let said = String::from_utf8_lossy(ALPN).to_lowercase();
        assert!(!said.contains("gravify") && !said.contains("together"), "{said}");
    }

    /// Before its first word a stranger can send one stream and no more.
    #[tokio::test]
    #[ignore = "needs a network card"]
    async fn a_stranger_cannot_fill_the_memory_before_it_is_known() {
        let gone = RelayMode::custom(["https://127.0.0.1:1/".parse().unwrap()]);
        let host = Internet { relays: Some(gone), ..Internet::default() };
        let to = unpack(&host.address().await.unwrap()).unwrap();
        let stranger = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).bind().await.unwrap();
        let line = stranger.connect(to, ALPN).await.unwrap();
        let (mut one, _read) = line.open_bi().await.unwrap();
        let soon = Duration::from_secs(1);
        let mut sent = 0;
        while let Ok(Ok(n)) = timeout(soon, one.write(&[7; 65536])).await {
            sent += n;
            assert!(sent < 3 << 20, "nobody reads it, and it goes on");
        }
        assert!(sent > 0);
        assert!(timeout(soon, line.open_bi()).await.is_err(), "a second stream");
        assert!(timeout(soon, line.open_uni()).await.is_err(), "a stream in one direction");
        assert_eq!(line.max_datagram_size(), None);
    }

    /// Only inside this PC, but over its network card, which not every machine has.
    #[tokio::test]
    #[ignore = "needs a network card"]
    async fn without_a_relay_the_direct_way_still_works() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let gone = || RelayMode::custom(["https://127.0.0.1:1/".parse().unwrap()]);
        let new = || Internet { relays: Some(gone()), ..Internet::default() };
        let (host, guest) = (new(), new());
        let address = host.address().await.unwrap();
        let call = async {
            let mut pipe = guest.dial(&address).await.unwrap();
            pipe.write.write_all(b"hello").await.unwrap();
            pipe
        };
        let (_pipe, mut came) = tokio::join!(call, async { host.accept().await.unwrap() });
        let mut said = [0; 5];
        came.read.read_exact(&mut said).await.unwrap();
        assert_eq!((&said, guest.direct()), (b"hello", Some(true)));
    }
}
