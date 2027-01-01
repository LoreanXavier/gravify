//! Whoever knows the token can speak to us. None of it may panic, fill the memory or stay connected without end.
use gravify_together::*;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::{sleep, timeout};

/// The same in every run.
fn noise(n: usize) -> Vec<u8> {
    let mut seed = 0x6a61_6d06_u64 + n as u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u8
    };
    (0..n).map(|_| next()).collect()
}

#[tokio::test(start_paused = true)]
async fn rubbish_before_the_handshake_is_hung_up_on() {
    let net = Memory::default();
    let way = Arc::new(net.pc());
    let address = way.address().await.unwrap();
    let role = Role::Host { identity: Identity::new(&[1; 32]) };
    let (h, mut events) = Channel::open("token", "mira", role, way, Arc::new(net.clone()));
    h.members(["ben".to_string()]);
    let dialer = net.pc();
    for n in [0, 1, 2, 50, 1000, 70_000] {
        let mut pipe = dialer.dial(&address).await.unwrap();
        let _ = pipe.write.write_all(&noise(n)).await;
        let _ = pipe.write.shutdown().await;
        let mut rest = vec![];
        let _ = timeout(Duration::from_secs(15), pipe.read.read_to_end(&mut rest)).await.expect("hung up");
        assert!(rest.is_empty());
    }
    // Who says nothing holds a place for ten seconds only.
    let silent: Vec<_> = futures(&dialer, &address, 20).await;
    sleep(Duration::from_secs(11)).await;
    let guest = Role::Guest { host: "mira".into() };
    let (_g, mut at_guest) = Channel::open("token", "ben", guest, Arc::new(net.pc()), Arc::new(net.clone()));
    assert!(matches!(timeout(Duration::from_secs(10), at_guest.recv()).await, Ok(Some(Event::Host))));
    assert!(matches!(events.recv().await, Some(Event::Guest { .. })));
    drop(silent);
}

async fn futures(dialer: &MemoryWay, address: &[u8], n: usize) -> Vec<Pipe> {
    let mut all = vec![];
    for _ in 0..n {
        all.push(dialer.dial(address).await.unwrap());
    }
    all
}

#[tokio::test(start_paused = true)]
async fn rubbish_in_the_meeting_place_is_nothing() {
    struct Bad(usize);
    #[async_trait::async_trait]
    impl Meeting for Bad {
        async fn leave(&self, _: &[u8; 32], _: &[u8]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Other.into())
        }
        async fn look(&self, _: &[u8; 32]) -> std::io::Result<Option<Vec<u8>>> {
            Ok(Some(noise(self.0)))
        }
    }
    let net = Memory::default();
    for n in [0, 11, 796, 1000, 100_000] {
        let role = Role::Guest { host: "mira".into() };
        let (g, mut events) = Channel::open("token", "ben", role, Arc::new(net.pc()), Arc::new(Bad(n)));
        assert!(timeout(Duration::from_secs(600), events.recv()).await.is_err());
        g.close().await;
    }
}
