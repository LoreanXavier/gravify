//! What a channel needs from the network. The internet is in `net.rs`, the ways of the tests are here.
use async_trait::async_trait;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex as Waiting};

/// Bytes in order in both directions. That is all a channel asks for: it seals and divides them itself.
pub struct Pipe {
    pub read: Box<dyn AsyncRead + Send + Unpin>,
    pub write: Box<dyn AsyncWrite + Send + Unpin>,
}

impl Pipe {
    pub fn new(both: impl AsyncRead + AsyncWrite + Send + 'static) -> Self {
        let (read, write) = tokio::io::split(both);
        Self { read: Box::new(read), write: Box::new(write) }
    }
}

/// How two PCs reach each other.
#[async_trait]
pub trait Way: Send + Sync + 'static {
    /// Where others reach this PC, for [`Way::dial`] on theirs. At most 667 bytes.
    async fn address(&self) -> io::Result<Vec<u8>>;
    /// Returns when the address is another one.
    async fn moved(&self);
    async fn accept(&self) -> io::Result<Pipe>;
    async fn dial(&self, address: &[u8]) -> io::Result<Pipe>;
    /// The PC slept, or is in another network.
    async fn woke(&self) {}
    async fn close(&self) {}
}

/// Where the host leaves its record for the guests. `place` is secret: only who knows the token has it.
#[async_trait]
pub trait Meeting: Send + Sync + 'static {
    async fn leave(&self, place: &[u8; 32], record: &[u8]) -> io::Result<()>;
    async fn look(&self, place: &[u8; 32]) -> io::Result<Option<Vec<u8>>>;
}

/// A network and a meeting place inside one process.
#[derive(Clone, Default)]
pub struct Memory(Arc<Mutex<Board>>);

#[derive(Default)]
struct Board {
    records: HashMap<[u8; 32], Vec<u8>>,
    doors: HashMap<u32, mpsc::Sender<Pipe>>,
    next: u32,
    looks: usize,
}

impl Memory {
    /// A PC in this network.
    pub fn pc(&self) -> MemoryWay {
        let (door, calls) = mpsc::channel(8);
        let mut board = self.0.lock().unwrap();
        board.next += 1;
        let number = board.next;
        board.doors.insert(number, door);
        MemoryWay {
            net: self.clone(),
            number: Mutex::new(number),
            calls: Waiting::new(calls),
            moved: Default::default(),
        }
    }

    /// How often somebody asked the meeting place.
    pub fn looks(&self) -> usize {
        self.0.lock().unwrap().looks
    }

    pub fn records(&self) -> Vec<([u8; 32], Vec<u8>)> {
        self.0.lock().unwrap().records.iter().map(|(k, v)| (*k, v.clone())).collect()
    }
}

#[async_trait]
impl Meeting for Memory {
    async fn leave(&self, place: &[u8; 32], record: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().records.insert(*place, record.to_vec());
        Ok(())
    }

    async fn look(&self, place: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
        let mut board = self.0.lock().unwrap();
        board.looks += 1;
        Ok(board.records.get(place).cloned())
    }
}

pub struct MemoryWay {
    net: Memory,
    number: Mutex<u32>,
    calls: Waiting<mpsc::Receiver<Pipe>>,
    moved: tokio::sync::Notify,
}

impl MemoryWay {
    /// Another network: the old address leads nowhere.
    pub fn move_away(&self) {
        let mut board = self.net.0.lock().unwrap();
        let mut number = self.number.lock().unwrap();
        board.next += 1;
        let door = board.doors.remove(&number).expect("every PC has a door");
        *number = board.next;
        board.doors.insert(*number, door);
        self.moved.notify_one();
    }
}

impl Drop for MemoryWay {
    fn drop(&mut self) {
        self.net.0.lock().unwrap().doors.remove(&self.number.lock().unwrap());
    }
}

#[async_trait]
impl Way for MemoryWay {
    async fn address(&self) -> io::Result<Vec<u8>> {
        Ok(self.number.lock().unwrap().to_be_bytes().to_vec())
    }

    async fn moved(&self) {
        self.moved.notified().await;
    }

    async fn accept(&self) -> io::Result<Pipe> {
        self.calls.lock().await.recv().await.ok_or_else(|| io::ErrorKind::NotConnected.into())
    }

    async fn dial(&self, address: &[u8]) -> io::Result<Pipe> {
        let number = address.try_into().map(u32::from_be_bytes).map_err(|_| io::ErrorKind::InvalidInput)?;
        let door = self.net.0.lock().unwrap().doors.get(&number).cloned().ok_or(io::ErrorKind::ConnectionRefused)?;
        let (here, there) = tokio::io::duplex(64 * 1024);
        door.send(Pipe::new(there)).await.map_err(|_| io::ErrorKind::ConnectionRefused)?;
        Ok(Pipe::new(here))
    }
}

/// TCP that never leaves this PC.
pub struct Loopback(TcpListener);

impl Loopback {
    pub async fn new() -> io::Result<Self> {
        Ok(Self(TcpListener::bind("127.0.0.1:0").await?))
    }
}

#[async_trait]
impl Way for Loopback {
    async fn address(&self) -> io::Result<Vec<u8>> {
        Ok(self.0.local_addr()?.to_string().into_bytes())
    }

    async fn moved(&self) {
        std::future::pending().await
    }

    async fn accept(&self) -> io::Result<Pipe> {
        Ok(Pipe::new(self.0.accept().await?.0))
    }

    async fn dial(&self, address: &[u8]) -> io::Result<Pipe> {
        let address: Option<SocketAddr> = std::str::from_utf8(address).ok().and_then(|a| a.parse().ok());
        let address = address.filter(|a| a.ip().is_loopback()).ok_or(io::ErrorKind::InvalidInput)?;
        Ok(Pipe::new(TcpStream::connect(address).await?))
    }
}
