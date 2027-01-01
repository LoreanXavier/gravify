//! The host's side of its local files: what it offers, and sending it. Behaviour: `docs/spec/jam-together.md` §9.
//!
//! A guest names a number from the list and nothing else, and gets that file only as long as its song plays or is the next
//! one. Each channel has its own numbers.

use super::copies::kind;
use super::wire::{self, Ask, Offer};
use crate::LocalFiles;
use gravify_model::{Uri, UriKind};
use gravify_together::{Channel, Peer};
use ring::digest;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

/// A guest can hear the end of a song a little longer than the host: the longest crossfade and a slow line.
const FADES: Duration = Duration::from_secs(15);
/// Wishes of one guest that wait.
const WAITING: usize = 4;
/// Pieces for one wish.
const MOST: u16 = 256;
/// Pieces that are read at once.
const AT_ONCE: u32 = 16;
/// Files whose numbers are still good. The newest list and the one before fit in.
const KEPT: usize = 2 * wire::FILES;

#[derive(Clone)]
struct Given {
    offer: Offer,
    path: PathBuf,
    changed: Option<SystemTime>,
}

/// The songs whose files may be had now.
#[derive(Default)]
struct Open {
    songs: Vec<Uri>,
    /// The first of them plays.
    plays: bool,
    /// The song that played before, and until when it counts.
    fades: Option<(Uri, Instant)>,
}

impl Open {
    fn has(&self, song: &Uri, now: Instant) -> bool {
        self.songs.contains(song) || self.fades.as_ref().is_some_and(|(s, until)| s == song && now < *until)
    }

    fn turn(&mut self, songs: Vec<Uri>, plays: bool, now: Instant) {
        if let Some(over) = self.songs.first().filter(|s| self.plays && !(plays && songs.first() == Some(s))) {
            self.fades = Some((over.clone(), now + FADES));
        }
        if songs.is_empty() {
            self.fades = None;
        }
        (self.songs, self.plays) = (songs, plays);
    }
}

pub struct Gives {
    own: Arc<dyn LocalFiles>,
    open: Mutex<Open>,
    /// The newest last.
    given: Mutex<Vec<Given>>,
    numbers: AtomicU64,
    /// Counts what was wanted. An older look ends when there is a newer one.
    looks: AtomicU64,
    one: Mutex<()>,
}

/// The size, when it was written last, and that it is a song. `None` for what no guest gets.
fn usable(path: &Path) -> Option<(File, u64, Option<SystemTime>)> {
    let mut file = File::open(path).ok()?;
    let about = file.metadata().ok().filter(|m| m.is_file() && (1..=wire::LARGEST).contains(&m.len()))?;
    let mut head = Vec::new();
    (&mut file).take(16).read_to_end(&mut head).ok()?;
    kind(&head)?;
    file.rewind().ok()?;
    Some((file, about.len(), about.modified().ok()))
}

fn read_at(file: &mut File, at: u64, length: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; length];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

impl Gives {
    pub fn new(own: Arc<dyn LocalFiles>) -> Self {
        Self {
            own,
            open: Mutex::default(),
            given: Mutex::default(),
            numbers: AtomicU64::new(0),
            looks: AtomicU64::new(0),
            one: Mutex::default(),
        }
    }

    fn given(&self) -> MutexGuard<'_, Vec<Given>> {
        self.given.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Offers the files of these songs, each as soon as it has been read. All others can be had no longer. `plays`: the
    /// first one plays.
    pub fn offer(self: &Arc<Self>, songs: Vec<Uri>, plays: bool, channel: Weak<Channel>) {
        self.turn(songs.clone(), plays, Instant::now());
        let look = self.looks.fetch_add(1, Ordering::Relaxed) + 1;
        let this = self.clone();
        spawn_blocking(move || {
            let _one = this.one.lock().unwrap_or_else(|e| e.into_inner());
            let mut offers = Vec::new();
            let tell = |offers: &[Offer]| {
                if let Some(channel) = channel.upgrade() {
                    channel.state(wire::HAS, &wire::write_offers(offers));
                }
            };
            for song in songs {
                let Some(offer) = this.read(&song, look) else { continue };
                offers.push(offer);
                if offers.len() == wire::FILES {
                    break;
                }
                tell(&offers);
            }
            if this.looks.load(Ordering::Relaxed) == look {
                tell(&offers);
            }
        });
    }

    fn turn(&self, songs: Vec<Uri>, plays: bool, now: Instant) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).turn(songs, plays, now);
    }

    fn allows(&self, number: u32, now: Instant) -> bool {
        let song = self.given().iter().find(|g| g.offer.number == number).map(|g| g.offer.song.clone());
        song.is_some_and(|song| self.open.lock().unwrap_or_else(|e| e.into_inner()).has(&song, now))
    }

    fn read(&self, song: &Uri, look: u64) -> Option<Offer> {
        let wanted = || self.looks.load(Ordering::Relaxed) == look;
        let path = self.own.find(song).filter(|_| wanted() && song.kind() == UriKind::Local && wire::fits(song))?;
        let (mut file, size, changed) = usable(&path)?;
        let mut given = self.given();
        let old = given.iter().position(|g| (&g.path, g.offer.size, g.changed) == (&path, size, changed));
        if let Some(at) = old {
            let mut old = given.remove(at);
            old.offer.song = song.clone();
            given.push(old.clone());
            return Some(old.offer);
        }
        drop(given);
        let (mut sum, mut part, mut read) = (digest::Context::new(&digest::SHA256), vec![0; 1 << 20], 0);
        loop {
            match file.read(&mut part) {
                Ok(0) => break,
                Ok(n) if wanted() => {
                    sum.update(&part[..n]);
                    read += n as u64;
                }
                _ => return None,
            }
        }
        let sum = sum.finish().as_ref().try_into().ok().filter(|_| read == size)?;
        let number = self.numbers.fetch_add(1, Ordering::Relaxed) as u32;
        let offer = Offer { number, size, sum, song: song.clone() };
        let mut given = self.given();
        given.push(Given { offer: offer.clone(), path, changed });
        let old = given.len().saturating_sub(KEPT);
        given.drain(..old);
        Some(offer)
    }

    /// The file for a number, unless it is another one by now or its song is over.
    fn open(&self, number: u32, now: Instant) -> Option<(File, u64)> {
        if !self.allows(number, now) {
            return None;
        }
        let given = self.given().iter().find(|g| g.offer.number == number).cloned()?;
        let (file, size, changed) = usable(&given.path)?;
        ((size, changed) == (given.offer.size, given.changed)).then_some((file, size))
    }

    async fn serve(self: Arc<Self>, channel: Weak<Channel>, peer: Peer, mut asks: mpsc::Receiver<Ask>) {
        let mut open: Option<(u32, File, u64)> = None;
        while let Some(ask) = asks.recv().await {
            if open
                .as_ref()
                .is_none_or(|(number, ..)| *number != ask.number || !self.allows(ask.number, Instant::now()))
            {
                let this = self.clone();
                let found = spawn_blocking(move || this.open(ask.number, Instant::now())).await.ok().flatten();
                open = found.map(|(file, size)| (ask.number, file, size));
            }
            let Some((_, _, size)) = open else {
                let Some(channel) = channel.upgrade() else { return };
                channel.piece(peer, wire::LOST, &ask.number.to_be_bytes()).await;
                continue;
            };
            let pieces = size.div_ceil(wire::PIECE as u64) as u32;
            let end = ask.first.saturating_add(ask.count.min(MOST).into()).min(pieces);
            let mut piece = ask.first;
            while piece < end {
                let Some((number, mut file, size)) = open.take() else { break };
                if !self.allows(number, Instant::now()) {
                    let Some(channel) = channel.upgrade() else { return };
                    channel.piece(peer, wire::LOST, &number.to_be_bytes()).await;
                    break;
                }
                let at = u64::from(piece) * wire::PIECE as u64;
                let length = (u64::from(AT_ONCE.min(end - piece)) * wire::PIECE as u64).min(size - at) as usize;
                let read = spawn_blocking(move || read_at(&mut file, at, length).map(|bytes| (file, bytes))).await;
                let Some(channel) = channel.upgrade() else { return };
                let Ok(Ok((file, bytes))) = read else {
                    channel.piece(peer, wire::LOST, &number.to_be_bytes()).await;
                    break;
                };
                for bytes in bytes.chunks(wire::PIECE) {
                    if !channel.piece(peer, wire::PART, &wire::write_part(number, piece, bytes)).await {
                        return;
                    }
                    piece += 1;
                }
                open = Some((number, file, size));
            }
        }
    }
}

/// What each guest still waits for.
#[derive(Default)]
pub struct Queues(HashMap<Peer, mpsc::Sender<Ask>>);

impl Queues {
    pub fn add(&mut self, gives: &Arc<Gives>, channel: Weak<Channel>, peer: Peer) {
        let (asks, asked) = mpsc::channel(WAITING);
        tokio::spawn(gives.clone().serve(channel, peer, asked));
        self.0.insert(peer, asks);
    }

    pub fn remove(&mut self, peer: Peer) {
        self.0.remove(&peer);
    }

    /// More than fits is dropped. Who asks again gets it.
    pub fn ask(&self, peer: Peer, body: &[u8]) {
        if let (Some(asks), Some(ask)) = (self.0.get(&peer), Ask::read(body)) {
            let _ = asks.try_send(ask);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::{PlaylistItem, Track};

    struct One(PathBuf);

    impl LocalFiles for One {
        fn all(&self) -> Vec<PlaylistItem> {
            Vec::new()
        }
        fn find(&self, _: &Uri) -> Option<PathBuf> {
            Some(self.0.clone())
        }
        fn about(&self, _: &[Uri]) -> Vec<(Uri, Track)> {
            Vec::new()
        }
    }

    #[test]
    fn only_songs_are_given_and_only_as_they_were_offered() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("a.mp3");
        let gives = Gives::new(Arc::new(One(path.clone())));
        let song = gravify_model::local::address("A", "B", "C", 5);
        for not in [&b"MZ this is no song"[..], b""] {
            std::fs::write(&path, not).unwrap();
            assert_eq!(gives.read(&song, 0), None);
        }
        std::fs::write(&path, b"ID3 a song").unwrap();
        let offer = gives.read(&song, 0).unwrap();
        assert_eq!((offer.number, offer.size), (0, 10));
        assert_eq!(gives.read(&song, 0), Some(offer.clone()), "it keeps its number");
        let now = Instant::now();
        assert!(gives.open(0, now).is_none(), "its song neither plays nor is the next one");
        gives.turn(vec![song.clone()], true, now);
        assert!(gives.open(0, now).is_some() && gives.open(1, now).is_none());
        std::fs::write(&path, b"ID3 another song").unwrap();
        assert!(gives.open(0, now).is_none(), "it is another file now");
        assert_eq!(gives.read(&song, 0).unwrap().number, 1);
        // The end of a song can be heard a little longer by a guest.
        gives.turn(vec![gravify_model::local::address("", "", "next", 5)], true, now);
        assert!(gives.allows(1, now) && !gives.allows(1, now + FADES));
        gives.turn(vec![], false, now);
        assert!(!gives.allows(1, now), "nothing of the host plays here any more");
        gives.turn(vec![song.clone()], false, now);
        assert!(gives.allows(1, now));
        gives.turn(vec![gravify_model::local::address("", "", "other", 5)], false, now);
        assert!(!gives.allows(1, now), "it was the next song and never played");
        assert_eq!(gives.read(&Uri::track("a"), 0), None);
        assert_eq!(gives.read(&song, 5), None, "a newer look has begun");
    }
}
