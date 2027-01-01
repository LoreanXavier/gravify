//! The guest's side of the host's local files: copies that are there for this Jam only. Behaviour and limits:
//! `docs/spec/jam-together.md` §9. All that comes in may be the work of an enemy.

use super::vet::harmless;
use super::wire::{self, Ask, Offer, Plays, FILES, PIECE};
use crate::engine::Waker;
use crate::own::{Shelf, ShelfOpen};
use crate::service::BorrowedGrowing;
use crate::{core::Input, LocalFiles};
use gravify_api::Offer as ServiceOffer;
use gravify_audio::stream::{Later, Notify};
use gravify_audio::{Media, Reader};
use gravify_model::{local, AlbumRef, ArtistRef, PlaylistItem, PlaylistItemContent, Track, Uri, UriKind};
use gravify_state::jam::TogetherFile;
use gravify_together::{Channel, Event};
use ring::digest;
use rustify_audio::{GrowingAudio, StreamDecoder};
use rustify_player::Found;
use std::fs::File;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;
use tokio::task::spawn_blocking;

/// Bytes of all copies together.
const ROOM: u64 = 1 << 30;
/// How many there are at most.
const MANY: usize = 32;
/// Nothing is opened before this much is there.
const START: u64 = 256 << 10;
/// And so much behind the place of the host.
const MARGIN: u64 = 128 << 10;
/// A song begins when what is missing would be there in time also if it took so many times longer.
const SPARE: f64 = 1.2;
/// A song that the host does not offer within this time will not come.
const PATIENCE: Duration = Duration::from_secs(10);
/// Nothing came for so long: it is asked for once more.
const STUCK: Duration = Duration::from_secs(10);
/// So often in a row, and then the file is given up. A player that waits in the middle of it is set free.
const TRIES: u8 = 3;
/// The folders of this PC are searched for the songs of a list, and not again before this.
const SEARCHES: Duration = Duration::from_secs(2);
/// Names that are tried for one copy. Something else may lie there, or an old one that Windows holds on to.
const NAMES: usize = 20;
/// What is half there is kept for so long when the host is gone.
const RETURNS: Duration = Duration::from_secs(20);
/// Pieces of one wish.
const LEAST: u16 = 2;
const MOST: u16 = 256;
const TICK: Duration = Duration::from_millis(250);
/// Files that turned out to be useless and are not asked for again.
const BAD: usize = 100;
const LETTERS: usize = 200;

/// What kind of sound it is, by its first bytes and never by what somebody says.
pub fn kind(head: &[u8]) -> Option<&'static str> {
    Some(match head {
        [b'f', b'L', b'a', b'C', ..] => "flac",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [b'I', b'D', b'3', ..] => "mp3",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => "wav",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "m4a",
        // The first frame, of layer 3 or 2.
        [0xff, b, ..] if b & 0xe0 == 0xe0 && matches!(b & 6, 2 | 4) => "mp3",
        _ => return None,
    })
}

/// A name without what turns a line around or hides in it.
fn clean(text: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{61c}' | '\u{feff}')
    };
    text.chars().filter(|c| !odd(*c)).take(LETTERS).collect()
}

struct Copy {
    offer: Offer,
    path: PathBuf,
    audio: Arc<GrowingAudio>,
    kind: Option<&'static str>,
    sum: digest::Context,
    got: u64,
    /// The decoders may see it: [`harmless`]. Said when enough of it is there.
    vetted: bool,
    /// All of it is there and it is what was offered.
    whole: bool,
    track: Option<Track>,
}

struct Asked {
    number: u32,
    left: u16,
    count: u16,
    began: Instant,
    heard: Instant,
}

/// The song the host is in.
struct Host {
    song: Uri,
    place_ms: f64,
    tempo: f64,
    since: Instant,
}

#[derive(Default)]
struct State {
    /// The channel all this is for. `None`: we are nobody's guest.
    channel: Option<u64>,
    offers: Vec<Offer>,
    before: Vec<Offer>,
    plays: Option<Plays>,
    host: Option<Host>,
    gone: Option<Instant>,
    /// The oldest first.
    copies: Vec<Copy>,
    bad: Vec<[u8; 32]>,
    /// Files that the host did not want to send any more. The next list may name them again.
    lost: Vec<[u8; 32]>,
    /// Songs of the lists that lie on this PC too. What is asked for does not depend on it, as the host sees that.
    mine: Vec<Uri>,
    /// The songs that were searched for, when that was, and whether it goes on.
    mine_of: Vec<Uri>,
    searched: Option<Instant>,
    searches: bool,
    asked: Option<Asked>,
    /// Wishes in a row that nobody answered.
    silent: u8,
    batch: u16,
    /// Bytes in a second.
    speed: f64,
    /// The Jam is heard on another device of ours.
    rests: bool,
}

pub(crate) type Arrives = (Arc<GrowingAudio>, &'static str);

enum Look {
    Ready(Arrives),
    Waits,
    /// The host has not offered it so far.
    Unknown,
    Never,
}

impl State {
    fn offer(&self, song: &Uri) -> Option<&Offer> {
        self.offers.iter().chain(&self.before).find(|o| local::same(&o.song, song))
    }

    fn copy(&self, sum: &[u8; 32]) -> Option<&Copy> {
        self.copies.iter().find(|c| c.offer.sum == *sum)
    }

    /// Seconds of the song that the host still has in front of it, and the place where it is.
    fn time(&self, song: &Uri, seconds: f64) -> (f64, f64) {
        match &self.host {
            Some(h) if local::same(&h.song, song) => {
                let at = (h.place_ms / 1000.).clamp(0., seconds);
                ((seconds - at) / h.tempo, at)
            }
            _ => (seconds, 0.),
        }
    }

    fn can_start(&self, copy: &Copy, song: &Uri) -> bool {
        let seconds = local::Address::of(song).map_or(0, |a| a.seconds) as f64;
        // When all of it is there it is checked at this moment.
        let complete = copy.got == copy.offer.size;
        if complete || seconds == 0. || matches!(copy.kind, None | Some("m4a")) {
            return copy.whole;
        }
        let (size, got) = (copy.offer.size as f64, copy.got as f64);
        let (left, at) = self.time(song, seconds);
        let there = got >= (START as f64).max(size * at / seconds + MARGIN as f64).min(size);
        copy.vetted && there && self.speed > 0. && (size - got) / self.speed * SPARE <= left
    }

    fn look(&self, song: &Uri) -> Look {
        let Some(offer) = self.offer(song) else { return Look::Unknown };
        if self.bad.contains(&offer.sum) || self.lost.contains(&offer.sum) {
            return Look::Never;
        }
        let ready = self.copy(&offer.sum).filter(|c| self.can_start(c, song));
        ready.and_then(|c| Some(Look::Ready((c.audio.clone(), c.kind?)))).unwrap_or(Look::Waits)
    }

    /// The offers, those first that are heard first.
    fn wanted(&self) -> Vec<Offer> {
        let songs = self.plays.as_ref().map_or(&[][..], |p| &p.songs);
        let place = |o: &Offer| songs.iter().position(|(s, _)| local::same(s, &o.song)).unwrap_or(usize::MAX);
        let mut all: Vec<Offer> = self.offers.iter().chain(&self.before).cloned().collect();
        all.sort_by_key(place);
        all.retain(|o| !self.bad.contains(&o.sum) && !self.lost.contains(&o.sum));
        all
    }

    fn spoil(&mut self, sum: [u8; 32]) {
        if self.bad.len() == BAD {
            self.bad.remove(0);
        }
        self.bad.push(sum);
    }
}

pub struct Copies {
    own: Arc<dyn LocalFiles>,
    dir: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
    numbers: AtomicU64,
    /// Files that could not be deleted so far.
    left: Mutex<Vec<PathBuf>>,
}

impl Copies {
    /// `dir` belongs to the copies alone. What is left in it from a program that crashed is deleted.
    pub fn new(dir: PathBuf, own: Arc<dyn LocalFiles>) -> Arc<Self> {
        let (state, changed, numbers, left) = Default::default();
        let this = Arc::new(Self { own, dir, state, changed, numbers, left });
        this.sweep();
        this
    }

    /// The songs of this PC alone.
    pub fn own(&self) -> Arc<dyn LocalFiles> {
        self.own.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Deletes every file that has the name of a copy. Another one in the folder is not ours.
    fn sweep(&self) {
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let number = name.to_str().and_then(|n| n.strip_suffix(".copy"));
            if number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    fn drop_copy(&self, copy: Copy) {
        if !copy.whole {
            copy.audio.fail("the file of the host does not come any more");
        }
        self.own.lend(&copy.offer.song, None);
        drop(copy.audio);
        self.delete([copy.path]);
    }

    /// On Windows a file may be held by another program. Then it goes later. Says whether all are gone.
    fn delete(&self, files: impl IntoIterator<Item = PathBuf>) -> bool {
        let mut left = self.left.lock().unwrap_or_else(|e| e.into_inner());
        left.extend(files);
        left.retain(|path| std::fs::remove_file(path).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound));
        left.is_empty()
    }

    /// Everything goes, and nothing is waited for any more.
    pub fn clear(&self) {
        self.turn(None);
    }

    fn turn(&self, channel: Option<u64>) {
        let mut state = self.state();
        let State { rests, searched, searches, .. } = *state;
        let new = State { channel, batch: LEAST, rests, searched, searches, ..State::default() };
        let old = std::mem::replace(&mut *state, new);
        drop(state);
        self.changed.notify_all();
        old.copies.into_iter().for_each(|copy| self.drop_copy(copy));
        self.sweep();
    }

    /// Takes what comes through a channel until it ends. What is no file goes on to `forward`.
    pub(super) async fn follow(
        self: Arc<Self>,
        number: u64,
        mut events: Receiver<Event>,
        channel: Weak<Channel>,
        waker: Waker,
    ) {
        let this = self.clone();
        let _ = spawn_blocking(move || this.turn(Some(number))).await;
        // Songs that nobody knew so far have a name now.
        waker.input(Input::LocalFiles);
        let mut ticks = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    None => break,
                    Some(Event::Piece { kind, body }) => self.piece(kind, &body, &waker),
                    Some(Event::State { kind: wire::HAS, body }) => {
                        self.offered(wire::read_offers(&body));
                    }
                    Some(event) => {
                        self.hear(&event);
                        waker.together(number, event);
                    }
                },
                _ = ticks.tick() => {}
            }
            let Some(channel) = channel.upgrade() else { break };
            let clock = channel.host_time().map(|(clock, _)| clock);
            if let Some(ask) = self.step(clock, Instant::now()) {
                channel.wish(wire::ASKS, &ask.write());
            }
            if let Some(songs) = self.unknown(Instant::now()) {
                let this = self.clone();
                // It reads folders. Nothing here waits for it, as the host could tell how long it takes.
                spawn_blocking(move || this.search(songs));
            }
        }
        let this = self.clone();
        tokio::spawn(async move {
            for wait in [1, 10, 60, 600] {
                let again = this.clone();
                tokio::time::sleep(Duration::from_secs(wait)).await;
                if spawn_blocking(move || again.delete([])).await.unwrap_or(true) {
                    break;
                }
            }
        });
        let this = self.clone();
        let over = move || {
            // A newer channel has begun anew already.
            let ours = this.state().channel == Some(number);
            if ours {
                this.clear();
            }
            ours
        };
        if spawn_blocking(over).await.unwrap_or(false) {
            waker.input(Input::LocalFiles);
        }
    }

    fn hear(&self, event: &Event) {
        let mut state = self.state();
        match event {
            Event::Host => state.gone = None,
            Event::HostGone => {
                state.gone = Some(Instant::now());
                (state.asked, state.plays, state.host) = (None, None, None);
            }
            Event::State { kind: wire::PLAYS, body } => {
                if let Some(plays) = Plays::read(body) {
                    state.plays = Some(plays);
                }
            }
            _ => {}
        }
    }

    /// Songs of the lists that have to be searched for on this PC. One search at a time and not too often, as a host can
    /// send lists without end.
    fn unknown(&self, now: Instant) -> Option<Vec<Uri>> {
        let mut state = self.state();
        let songs: Vec<Uri> = state.offers.iter().chain(&state.before).map(|o| o.song.clone()).collect();
        let rests = state.searches || state.searched.is_some_and(|at| now.saturating_duration_since(at) < SEARCHES);
        if rests || state.mine_of == songs {
            return None;
        }
        state.searches = true;
        Some(songs)
    }

    fn search(&self, songs: Vec<Uri>) {
        let is_mine = |song: &&Uri| self.own.find(song).is_some();
        let mine = std::panic::catch_unwind(AssertUnwindSafe(|| songs.iter().filter(is_mine).cloned().collect()));
        let mut state = self.state();
        (state.mine, state.mine_of) = (mine.unwrap_or_default(), songs);
        (state.searches, state.searched) = (false, Some(Instant::now()));
        drop(state);
        self.changed.notify_all();
    }

    fn offered(&self, offers: Option<Vec<Offer>>) {
        let Some(offers) = offers else { return };
        let mut state = self.state();
        if offers == state.offers {
            return;
        }
        for copy in &mut state.copies {
            if let Some(new) = offers.iter().find(|o| (o.sum, o.size) == (copy.offer.sum, copy.offer.size)) {
                copy.offer.number = new.number;
            }
        }
        state.before = std::mem::replace(&mut state.offers, offers);
        state.before.truncate(FILES);
        let State { offers, before, lost, .. } = &mut *state;
        lost.retain(|sum| before.iter().any(|o| o.sum == *sum) && !offers.iter().any(|o| o.sum == *sum));
        // What the host passes by will never be complete.
        let State { offers, before, .. } = &*state;
        let named: Vec<[u8; 32]> = offers.iter().chain(before).map(|o| o.sum).collect();
        let (gone, kept) = std::mem::take(&mut state.copies)
            .into_iter()
            .partition(|c: &Copy| !c.whole && !named.contains(&c.offer.sum));
        state.copies = kept;
        drop(state);
        self.changed.notify_all();
        Vec::into_iter(gone).for_each(|copy| self.drop_copy(copy));
    }

    /// Looks where the host is, and what to ask for next.
    fn step(&self, clock: Option<u64>, now: Instant) -> Option<Ask> {
        let mut state = self.state();
        let playing = state.plays.as_ref().and_then(|p| Some((p, p.songs.first()?)));
        let host = playing.map(|(plays, (song, setting))| {
            let since = state.host.as_ref().filter(|h| h.song == *song).map_or(now, |h| h.since);
            let place_ms = clock.and_then(|c| super::place(plays, c)).unwrap_or(plays.position_ms.into());
            let tempo = if plays.tuned { setting.tempo.into() } else { 1. };
            Host { song: song.clone(), place_ms, tempo, since }
        });
        state.host = host;
        if state.gone.is_some_and(|at| now - at > RETURNS) {
            state.gone = None;
            (state.offers, state.before) = Default::default();
            let (kept, gone) = std::mem::take(&mut state.copies).into_iter().partition(|c| c.whole);
            state.copies = kept;
            drop(state);
            Vec::into_iter(gone).for_each(|copy| self.drop_copy(copy));
            self.changed.notify_all();
            return None;
        }
        self.changed.notify_all();
        if state.asked.as_ref().is_some_and(|asked| now - asked.heard < STUCK) || state.gone.is_some() || state.rests {
            return None;
        }
        if let Some(asked) = state.asked.take() {
            (state.batch, state.silent) = (LEAST, state.silent + 1);
            let at = state.copies.iter().position(|c| c.offer.number == asked.number);
            if let Some(at) = at.filter(|_| state.silent >= TRIES) {
                gravify_log::note!("together", "the host is there and does not send its file");
                state.silent = 0;
                self.spoil(state, at);
                return None;
            }
        }
        for offer in state.wanted() {
            let known = state.copy(&offer.sum).map(|c| (c.got, c.offer.size));
            let got = match known {
                Some((got, size)) if got == size || size != offer.size => continue,
                Some((got, _)) => got,
                None if self.begin(&mut state, &offer) => 0,
                None => continue,
            };
            let left = (offer.size - got).div_ceil(PIECE as u64);
            let count = u64::from(state.batch).min(left) as u16;
            state.asked = Some(Asked { number: offer.number, left: count, count, began: now, heard: now });
            return Some(Ask { number: offer.number, first: (got / PIECE as u64) as u32, count });
        }
        None
    }

    /// A new, empty copy, if there is room for all of it.
    fn begin(&self, state: &mut State, offer: &Offer) -> bool {
        let named: Vec<[u8; 32]> = state.offers.iter().chain(&state.before).map(|o| o.sum).collect();
        let full =
            |all: &[Copy]| all.len() >= MANY || all.iter().map(|c| c.offer.size).sum::<u64>() + offer.size > ROOM;
        while full(&state.copies) {
            let Some(old) = state.copies.iter().position(|c| !named.contains(&c.offer.sum)) else { return false };
            let old = state.copies.remove(old);
            self.drop_copy(old);
        }
        let new = || {
            let path = self.dir.join(format!("{}.copy", self.numbers.fetch_add(1, Ordering::Relaxed) + 1));
            Ok((File::options().read(true).write(true).create_new(true).open(&path)?, path))
        };
        // Windows says the second of a folder, and of a file that is about to go.
        let taken = |file: &std::io::Result<_>| {
            use std::io::ErrorKind::{AlreadyExists, PermissionDenied};
            matches!(file, Err(e) if matches!(e.kind(), AlreadyExists | PermissionDenied))
        };
        let file = std::fs::create_dir_all(&self.dir)
            .and_then(|()| (0..NAMES).map(|_| new()).find(|file| !taken(file)).unwrap_or_else(new));
        match file {
            Ok((file, path)) => state.copies.push(Copy {
                offer: offer.clone(),
                path,
                audio: GrowingAudio::in_file(file),
                kind: None,
                sum: digest::Context::new(&digest::SHA256),
                got: 0,
                vetted: false,
                whole: false,
                track: None,
            }),
            Err(e) => {
                gravify_log::note!("together", "no place for a copy: {e}");
                state.spoil(offer.sum);
                return false;
            }
        }
        true
    }

    fn piece(self: &Arc<Self>, sort: u8, body: &[u8], waker: &Waker) {
        let mut state = self.state();
        let part = match sort {
            wire::PART => wire::read_part(body).map(|(number, piece, bytes)| (number, Some((piece, bytes)))),
            wire::LOST => wire::read_lost(body).map(|number| (number, None)),
            _ => None,
        };
        let (Some((number, part)), Some(asked)) = (part, &state.asked) else { return };
        let Some(at) = state.copies.iter().position(|c| c.offer.number == number && asked.number == number) else {
            return;
        };
        let Some((piece, bytes)) = part else {
            gravify_log::note!("together", "the host does not send this file any more");
            let copy = state.copies.remove(at);
            state.asked = None;
            state.lost.push(copy.offer.sum);
            drop(state);
            self.drop_copy(copy);
            return self.changed.notify_all();
        };
        let copy = &mut state.copies[at];
        let left = copy.offer.size - copy.got;
        if u64::from(piece) * PIECE as u64 != copy.got || bytes.len() as u64 != left.min(PIECE as u64) {
            return;
        }
        if copy.got == 0 {
            copy.kind = kind(bytes);
        }
        if copy.kind.is_none() || copy.audio.push(bytes).is_err() {
            gravify_log::note!("together", "the file of the host is of no kind that is known, or there is no room");
            return self.spoil(state, at);
        }
        copy.sum.update(bytes);
        copy.got += bytes.len() as u64;
        let complete = copy.got == copy.offer.size;
        if complete && copy.sum.clone().finish().as_ref() != copy.offer.sum {
            gravify_log::note!("together", "the file of the host is not the one it offered");
            return self.spoil(state, at);
        }
        let (sum, kind, copy_vetted) = (copy.offer.sum, copy.kind, copy.vetted);
        let now = Instant::now();
        state.silent = 0;
        let over = state.asked.as_mut().is_some_and(|asked| {
            (asked.left, asked.heard) = (asked.left.saturating_sub(1), now);
            asked.left == 0
        });
        if let Some(asked) = state.asked.take_if(|_| over || complete) {
            let took = (now - asked.began).as_secs_f64().max(1e-4);
            let speed = f64::from(asked.count) * PIECE as f64 / took;
            state.speed = if state.speed == 0. { speed } else { state.speed * 0.6 + speed * 0.4 };
            state.batch = match took {
                t if t < 0.25 => (state.batch * 2).min(MOST),
                t if t > 1. => (state.batch / 2).max(LEAST),
                _ => state.batch,
            };
        }
        // Only these begin before all of them is there.
        let early = over && !copy_vetted && matches!(kind, Some("mp3" | "flac" | "wav"));
        drop(state);
        if early && !complete {
            let this = self.clone();
            spawn_blocking(move || this.vet(sum));
        }
        if complete {
            let (this, waker) = (self.clone(), waker.clone());
            spawn_blocking(move || this.check(sum, &waker));
        }
    }

    /// Throws a copy away for good.
    fn spoil(&self, mut state: MutexGuard<'_, State>, at: usize) {
        let copy = state.copies.remove(at);
        state.asked = None;
        state.spoil(copy.offer.sum);
        drop(state);
        self.drop_copy(copy);
        self.changed.notify_all();
    }

    /// Lets the decoders have it, if enough is there to say that they can.
    fn vet(&self, sum: [u8; 32]) {
        let found = self.state().copy(&sum).and_then(|c| Some((c.audio.clone(), c.kind?, c.offer.size)));
        let Some((audio, kind, size)) = found else { return };
        let fits = harmless(kind, size, &|at, out| audio.try_read_at(at, out));
        let mut state = self.state();
        let Some(at) = state.copies.iter().position(|c| c.offer.sum == sum) else { return };
        match fits {
            Some(true) => state.copies[at].vetted = true,
            Some(false) => {
                gravify_log::note!("together", "the file of the host is no song as others are");
                return self.spoil(state, at);
            }
            None => {}
        }
        drop(state);
        self.changed.notify_all();
    }

    /// All of it is there. Whoever waits for it hears in any case how it ends.
    fn check(&self, sum: [u8; 32], waker: &Waker) {
        let _ = std::panic::catch_unwind(AssertUnwindSafe(|| self.look_through(sum, waker)));
        let state = self.state();
        if let Some(at) = state.copies.iter().position(|c| c.offer.sum == sum && !c.whole) {
            self.spoil(state, at);
        }
    }

    /// Whether it can be played is seen by playing its first sound.
    fn look_through(&self, sum: [u8; 32], waker: &Waker) {
        let audio = self.state().copy(&sum).map(|c| c.audio.clone());
        audio.iter().for_each(|audio| audio.finish());
        self.vet(sum);
        let Some((audio, ending, song, path)) = self
            .state()
            .copy(&sum)
            .filter(|c| c.vetted)
            .and_then(|c| Some((c.audio.clone(), c.kind?, c.offer.song.clone(), c.path.clone())))
        else {
            return;
        };
        let plays = StreamDecoder::arriving(audio, ending);
        // A song that is on this PC too keeps its names. This copy is for nobody then.
        let mine = self.own.find(&song).is_some();
        let track = (plays.is_ok() && !mine).then(|| self.own.lend(&song, Some(&path))).flatten();
        let mut state = self.state();
        let Some(at) = state.copies.iter().position(|c| c.offer.sum == sum) else {
            drop(state);
            self.own.lend(&song, None);
            return;
        };
        if let Err(e) = plays {
            gravify_log::note!("together", "the file of the host cannot be played: {e}");
            return self.spoil(state, at);
        }
        let track = named(&song, track);
        let copy = &mut state.copies[at];
        (copy.whole, copy.track) = (true, Some(track.clone()));
        drop(state);
        self.changed.notify_all();
        if mine {
            return;
        }
        let answer = Some(vec![PlaylistItemContent::Track(Box::new(track))]);
        waker.input(Input::Names { asked: vec![song], answer });
    }

    /// The copy for this song as soon as it can begin. For a thread that may wait, which it can do for minutes.
    pub(crate) fn wait(&self, song: &Uri) -> Option<Arrives> {
        let (began, mut state) = (Instant::now(), self.state());
        let channel = state.channel?;
        loop {
            match state.look(song) {
                Look::Ready(arrives) => return Some(arrives),
                Look::Never => return None,
                Look::Unknown if began.elapsed() >= PATIENCE => return None,
                Look::Unknown | Look::Waits => {}
            }
            state = self.changed.wait_timeout(state, TICK).unwrap_or_else(|e| e.into_inner()).0;
            if state.channel != Some(channel) {
                return None;
            }
        }
    }

    /// For the borrowed player: our own file, or else a copy.
    pub fn open(&self, song: &Uri) -> Option<Found> {
        let own = self.own.find(song).map(Found::Here);
        own.or_else(|| self.wait(song).map(|(audio, ending)| Found::Comes(audio, ending)))
    }

    /// The song can be heard here at once.
    pub(super) fn is_ready(&self, song: &Uri) -> bool {
        let state = self.state();
        state.mine.contains(song) || matches!(state.look(song), Look::Ready(_))
    }

    pub(super) fn rest(&self, rests: bool) {
        self.state().rests = rests;
    }

    /// What the guest waits for when the host plays this song and it cannot be heard here.
    pub(super) fn lacks(&self, song: &Uri) -> Option<TogetherFile> {
        let state = self.state();
        let is_mine = state.mine.contains(song);
        let host = state.host.as_ref().filter(|h| song.kind() == UriKind::Local && !is_mine && h.song == *song)?;
        let offer = match (state.look(song), state.offer(song)) {
            (Look::Ready(_), _) => return None,
            (Look::Waits, Some(offer)) => offer,
            (Look::Unknown, _) if host.since.elapsed() < PATIENCE => return Some(TogetherFile::Comes(0)),
            _ => return Some(TogetherFile::Useless),
        };
        let got = state.copy(&offer.sum).map_or(0, |c| c.got);
        let seconds = local::Address::of(song).map_or(0, |a| a.seconds) as f64;
        let (left, _) = state.time(song, seconds);
        let slow = state.speed > 0. && seconds > 0. && (offer.size - got) as f64 / state.speed > left;
        Some(if slow { TogetherFile::Slow } else { TogetherFile::Comes((got * 100 / offer.size).min(99) as u8) })
    }
}

/// How the song is called here: as its tags say, or else its address. None of it is taken as it came.
fn named(song: &Uri, tags: Option<Track>) -> Track {
    let from = local::described(song.clone(), "");
    let tags = tags.unwrap_or_default();
    let pick = |tag: &str, address: &str| clean(if tag.is_empty() { address } else { tag });
    let artist = |t: &Track| t.artists.first().map(|a| a.name.to_string()).unwrap_or_default();
    let album = |t: &Track| t.album.as_ref().map(|a| a.name.to_string()).unwrap_or_default();
    let (artist, album) = (pick(&artist(&tags), &artist(&from)), pick(&album(&tags), &album(&from)));
    Track {
        name: pick(&tags.name, &from.name).into(),
        artists: [ArtistRef { name: artist.into(), ..ArtistRef::default() }]
            .into_iter()
            .filter(|a| !a.name.is_empty())
            .collect(),
        album: (!album.is_empty()).then(|| AlbumRef { name: album.into(), ..AlbumRef::default() }),
        images: tags.images,
        duration_ms: from.duration_ms,
        playable: true,
        uri: song.clone(),
        ..Track::default()
    }
}

/// Copies are in no list: whoever asks for all songs hears of our own only.
impl LocalFiles for Copies {
    fn all(&self) -> Vec<PlaylistItem> {
        self.own.all()
    }
    fn find(&self, uri: &Uri) -> Option<PathBuf> {
        self.own.find(uri)
    }
    fn about(&self, uris: &[Uri]) -> Vec<(Uri, Track)> {
        let mut found = self.own.about(uris);
        let state = self.state();
        if state.channel.is_some() {
            let rest: Vec<Uri> = uris.iter().filter(|uri| !found.iter().any(|(f, _)| f == *uri)).cloned().collect();
            found.extend(rest.into_iter().filter(|uri| local::Address::of(uri).is_some()).map(|uri| {
                let copy = state.offer(&uri).and_then(|o| state.copy(&o.sum)?.track.clone());
                let track = copy.map_or_else(|| named(&uri, None), |t| Track { uri: uri.clone(), ..t });
                (uri, track)
            }));
        }
        found
    }
    fn saved(&self) -> crate::engine::Answer<Vec<(Uri, usize)>> {
        self.own.saved()
    }
    fn lend(&self, song: &Uri, file: Option<&Path>) -> Option<Track> {
        self.own.lend(song, file)
    }
}

/// The copies for our own player. Songs that lie on this PC are for the shelf behind this one.
pub struct CopyShelf(pub Arc<Copies>);

impl Shelf for CopyShelf {
    fn open(&self, item: &Uri, notify: Notify, _: Option<&ServiceOffer>) -> Option<Later<ShelfOpen>> {
        if item.kind() != UriKind::Local || self.0.state().channel.is_none() {
            return None;
        }
        let (copies, song) = (self.0.clone(), item.clone());
        Some(Box::pin(async move {
            let find = move || copies.own.find(&song).is_none().then(|| copies.wait(&song)).flatten();
            match spawn_blocking(find).await {
                Ok(Some((audio, _))) => {
                    let measure = audio.complete_len().is_some();
                    let reader = Reader::growing(Arc::new(BorrowedGrowing(audio)), notify);
                    ShelfOpen::Found(Media { measure, ..reader.into() })
                }
                Ok(None) => ShelfOpen::Pass(None),
                Err(e) => ShelfOpen::Failed(e.to_string()),
            }
        }))
    }

    fn is_slow(&self, item: &Uri) -> bool {
        item.kind() == UriKind::Local && self.0.state().channel.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::key_tempo::KeyTempoSetting;
    use gravify_model::local::address;

    fn sum(data: &[u8]) -> [u8; 32] {
        digest::digest(&digest::SHA256, data).as_ref().try_into().unwrap()
    }

    fn song(title: &str) -> Uri {
        address("Fern", "Moss", title, 60)
    }

    fn offer(number: u32, title: &str, data: &[u8]) -> Offer {
        Offer { number, size: data.len() as u64, sum: sum(data), song: song(title) }
    }

    /// A minute of sound that changes.
    fn wav() -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        out.extend([16, 0, 0, 0, 1, 0, 1, 0]);
        out.extend(8000u32.to_le_bytes());
        out.extend(16_000u32.to_le_bytes());
        out.extend([2, 0, 16, 0]);
        out.extend(b"data");
        out.extend(960_000u32.to_le_bytes());
        out.extend((0..480_000u32).flat_map(|i| ((i * 37 % 9000) as i16).to_le_bytes()));
        let size = out.len() as u32 - 8;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    }

    fn guest() -> (tempfile::TempDir, Arc<Copies>) {
        let home = tempfile::tempdir().unwrap();
        let copies = Copies::new(home.path().join("jam"), Arc::new(()));
        copies.turn(Some(1));
        (home, copies)
    }

    fn files(copies: &Copies) -> usize {
        std::fs::read_dir(&copies.dir).map_or(0, |all| all.count())
    }

    /// Answers every wish for this file, and says how many there were.
    fn bring(copies: &Arc<Copies>, number: u32, data: &[u8]) -> usize {
        let mut wishes = 0;
        while let Some(ask) = copies.step(None, Instant::now()).filter(|ask| ask.number == number) {
            wishes += 1;
            for piece in ask.first..ask.first + u32::from(ask.count) {
                let at = piece as usize * PIECE;
                let Some(bytes) = data.get(at..(at + PIECE).min(data.len())) else { break };
                copies.piece(wire::PART, &wire::write_part(number, piece, bytes), &Waker::nobody());
            }
        }
        wishes
    }

    #[tokio::test]
    async fn a_file_of_the_host_becomes_a_copy_that_goes_with_the_jam() {
        let (_home, copies) = guest();
        let data = wav();
        assert!(copies.about(&[song("A")])[0].1.playable, "it has a name before it is there");
        copies.offered(Some(vec![offer(7, "A", &data)]));
        let wishes = bring(&copies, 7, &data);
        assert!(wishes > 1 && wishes < 9, "the wishes grow: {wishes}");
        let waiting = copies.clone();
        let (audio, kind) = spawn_blocking(move || waiting.wait(&song("A"))).await.unwrap().expect("it can be heard");
        assert_eq!((audio.to_vec().unwrap() == data, kind), (true, "wav"));
        assert_eq!((files(&copies), copies.all().len()), (1, 0), "and is in no list");
        copies.clear();
        assert_eq!(files(&copies), 0);
        assert!(copies.about(&[song("A")]).is_empty() && copies.wait(&song("A")).is_none());
    }

    #[tokio::test]
    async fn what_is_not_what_was_offered_is_thrown_away_and_not_asked_for_again() {
        let (_home, copies) = guest();
        let good = wav();
        let mut other = good.clone();
        other[500_000] ^= 1;
        let program = [b"MZ".to_vec(), vec![0; 300_000]].concat();
        for (number, offered, sent) in [(1, &good, &other), (2, &program, &program)] {
            copies.offered(Some(vec![offer(number, "A", offered)]));
            bring(&copies, number, sent);
            assert_eq!(files(&copies), 0, "{number}");
            assert!(copies.wait(&song("A")).is_none(), "{number}");
            // Also under another number and another name.
            copies.offered(Some(vec![offer(number + 10, "B", offered)]));
            assert_eq!(copies.step(None, Instant::now()), None, "{number}");
        }
        // Sound that only begins like one.
        let broken = [b"fLaC".to_vec(), vec![7; 200_000]].concat();
        copies.offered(Some(vec![offer(3, "A", &broken)]));
        bring(&copies, 3, &broken);
        let waiting = copies.clone();
        assert!(spawn_blocking(move || waiting.wait(&song("A"))).await.unwrap().is_none());
        // It is deleted a moment after that is known.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(files(&copies), 0);
    }

    #[tokio::test]
    async fn only_the_pieces_that_were_asked_for_are_written() {
        let (_home, copies) = guest();
        let data = wav();
        let got = || copies.state().copies.first().map(|c| c.got);
        let part = |number, piece, bytes: &[u8]| {
            copies.piece(wire::PART, &wire::write_part(number, piece, bytes), &Waker::nobody())
        };
        part(1, 0, &data[..PIECE]);
        assert_eq!(got(), None, "nothing was asked for");
        copies.offered(Some(vec![offer(1, "A", &data)]));
        assert_eq!(copies.step(None, Instant::now()), Some(Ask { number: 1, first: 0, count: LEAST }));
        assert_eq!(copies.step(None, Instant::now()), None, "one wish at a time");
        for (number, piece, bytes) in [(2, 0, &data[..PIECE]), (1, 1, &data[..PIECE]), (1, 0, &data[..50])] {
            part(number, piece, bytes);
            assert_eq!(got(), Some(0));
        }
        part(1, 0, &data[..PIECE]);
        part(1, 0, &data[..PIECE]);
        assert_eq!(got(), Some(PIECE as u64));
        part(1, 1, &data[PIECE..2 * PIECE]);
        // More than was asked for.
        part(1, 2, &data[2 * PIECE..3 * PIECE]);
        assert_eq!(got(), Some(2 * PIECE as u64));
        // Nothing comes: it is asked for again from where it is.
        let ask = copies.step(None, Instant::now()).unwrap();
        assert_eq!((ask.first, copies.step(None, Instant::now())), (2, None));
        let again = copies.step(None, Instant::now() + STUCK).unwrap();
        assert_eq!((again.first, again.count), (2, LEAST));
        copies.piece(wire::LOST, &1u32.to_be_bytes(), &Waker::nobody());
        assert_eq!((got(), files(&copies)), (None, 0));
    }

    #[test]
    fn a_host_that_falls_silent_does_not_hold_the_player_for_ever() {
        let (_home, copies) = guest();
        let data = wav();
        copies.offered(Some(vec![offer(1, "A", &data)]));
        let mut now = Instant::now();
        copies.step(None, now);
        copies.piece(wire::PART, &wire::write_part(1, 0, &data[..PIECE]), &Waker::nobody());
        let audio = copies.state().copies[0].audio.clone();
        for _ in 1..TRIES {
            now += STUCK * 2;
            assert!(copies.step(None, now).is_some() && audio.is_running());
        }
        now += STUCK * 2;
        assert_eq!(copies.step(None, now), None);
        assert!(audio.error().is_some(), "who waits for the rest is told");
        assert_eq!((files(&copies), copies.wait(&song("A")).is_none()), (0, true));
        assert_eq!(copies.step(None, now), None, "and it is not asked for again");
    }

    /// Whoever opens what a host sent gets a song or an error, in both players, and neither hangs nor falls.
    #[test]
    fn made_up_and_damaged_files_end_as_songs_that_cannot_be_played() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../gravify-audio/tests/data/sweep.");
        let mut next = 0x2545_f491_4f6c_dd1du64;
        let mut random = move || {
            next ^= next << 13;
            next ^= next >> 7;
            next ^= next << 17;
            next
        };
        let mut all = Vec::new();
        for ending in ["mp3", "flac", "ogg", "m4a", "wav"] {
            let whole = if ending == "wav" {
                wav()[..60_000].to_vec()
            } else {
                std::fs::read(format!("{folder}{ending}")).unwrap()
            };
            for head in [16, 64, 1024, 5000] {
                let noise = (0..100_000).map(|_| random() as u8);
                all.push((ending, whole[..head.min(whole.len())].iter().copied().chain(noise).collect::<Vec<u8>>()));
            }
            for _ in 0..40 {
                let mut bent = whole.clone();
                for _ in 0..1 + random() % 8 {
                    // Most of what steers a reader is at the front.
                    let end = if random() % 3 == 0 { bent.len() } else { bent.len().min(600) };
                    bent[random() as usize % end] = random() as u8;
                }
                all.push((ending, bent));
            }
        }
        let mut played = [0, 0];
        for (ending, data) in &all {
            let audio = GrowingAudio::in_memory();
            audio.push(data).unwrap();
            audio.finish();
            let reader = Reader::growing(Arc::new(BorrowedGrowing(audio.clone())), Arc::new(|| {}));
            if let Ok(Some(mut decoder)) = gravify_audio::Decoder::open(&reader) {
                let (mut steps, mut out) = (0, Vec::new());
                decoder.seek(20_000);
                while decoder.next(&mut out) == gravify_audio::Step::Done && steps < 20_000 {
                    steps += 1;
                    assert!(out.len() < 50_000_000, "{ending}");
                    out.clear();
                }
                assert!(steps < 20_000, "{ending} has no end");
                played[0] += 1;
            }
            played[1] += usize::from(StreamDecoder::arriving(audio, ending).is_ok());
        }
        println!("of {} damaged files our player opened {} and the borrowed one {}", all.len(), played[0], played[1]);
    }

    #[test]
    fn a_host_cannot_fill_the_disk() {
        let (_home, copies) = guest();
        let big = |number: u32| Offer { number, size: wire::LARGEST, sum: [number as u8; 32], song: song("A") };
        copies.offered(Some(vec![big(1), big(2), big(3)]));
        let begun = |copies: &Copies| {
            let mut state = copies.state();
            let wanted = state.wanted();
            wanted.iter().filter(|o| state.copy(&o.sum).is_some() || copies.begin(&mut state, o)).count()
        };
        assert_eq!((begun(&copies), files(&copies)), (2, 2));
        // New lists without end: what nobody names any more makes room.
        for i in 4..40 {
            copies.offered(Some(vec![big(i), big(i + 1), big(i + 2)]));
            begun(&copies);
            assert!(files(&copies) <= 2 && copies.state().copies.len() <= 2);
        }
        for i in 40..200 {
            copies.offered(Some(vec![Offer { size: 10, ..big(i) }]));
            begun(&copies);
            copies.state().copies.iter_mut().for_each(|c| c.whole = true);
        }
        assert_eq!(files(&copies), MANY, "small ones without end");
        for i in 0..1000u32 {
            copies.state().spoil([i as u8; 32]);
        }
        assert_eq!(copies.state().bad.len(), BAD);
    }

    #[test]
    fn a_song_begins_when_the_rest_will_be_there_in_time() {
        let (_home, copies) = guest();
        let whole = Offer { number: 1, size: 6_000_000, sum: [1; 32], song: song("A") };
        copies.offered(Some(vec![whole.clone()]));
        copies.step(None, Instant::now());
        let host = |place_ms, tempo| Host { song: song("A"), place_ms, tempo, since: Instant::now() };
        let starts = |kind, got, speed, place_ms, tempo| {
            let mut state = copies.state();
            (state.speed, state.host) = (speed, Some(host(place_ms, tempo)));
            (state.copies[0].got, state.copies[0].kind, state.copies[0].vetted) = (got, Some(kind), true);
            state.can_start(&state.copies[0], &song("A"))
        };
        // A minute in 6 MB is 100 KB in a second.
        assert!(starts("mp3", 300_000, 130_000., 0., 1.));
        assert!(!starts("mp3", 200_000, 130_000., 0., 1.), "too little to begin with");
        assert!(!starts("mp3", 300_000, 110_000., 0., 1.), "no time to spare");
        assert!(!starts("mp3", 300_000, 130_000., 0., 1.5), "the host is faster");
        assert!(!starts("mp3", 1_000_000, 900_000., 20_000., 1.), "the host is further");
        assert!(starts("mp3", 2_200_000, 900_000., 20_000., 1.));
        assert!(!starts("m4a", 5_900_000, 900_000., 0., 1.), "its index is at the end");
        // What the guest reads meanwhile.
        let lacks = |got, speed, place_ms| {
            let mut state = copies.state();
            (state.speed, state.host) = (speed, Some(host(place_ms, 1.)));
            state.copies[0].got = got;
            drop(state);
            copies.lacks(&song("A"))
        };
        assert_eq!(lacks(600_000, 50_000., 0.), Some(TogetherFile::Slow));
        assert_eq!(lacks(3_000_000, 90_000., 20_000.), Some(TogetherFile::Comes(50)));
        copies.state().spoil([1; 32]);
        assert_eq!(lacks(0, 0., 0.), Some(TogetherFile::Useless));
    }

    #[test]
    fn the_song_that_plays_comes_first() {
        let (_home, copies) = guest();
        let two = [offer(1, "A", b"RIFF1"), offer(2, "B", b"RIFF2")];
        copies.offered(Some(two.to_vec()));
        let plays = |first: &str, then: &str| {
            let songs = [first, then].map(|s| (song(s), KeyTempoSetting::NEUTRAL)).to_vec();
            let body = Plays { songs, ..Plays::default() }.write();
            copies.hear(&Event::State { kind: wire::PLAYS, body });
            copies.state().wanted()[0].number
        };
        assert_eq!((plays("A", "B"), plays("B", "A")), (1, 2));
    }

    #[test]
    fn a_crash_leaves_nothing_and_other_files_stay() {
        let home = tempfile::tempdir().unwrap();
        for name in ["3.copy", "12.copy", "x.copy", "3.mp3", ".copy"] {
            std::fs::write(home.path().join(name), b"x").unwrap();
        }
        let copies = Copies::new(home.path().into(), Arc::new(()));
        assert_eq!(files(&copies), 3);
        assert!(!home.path().join("3.copy").exists() && home.path().join("3.mp3").exists());
    }

    #[test]
    fn the_first_bytes_say_what_it_is() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../gravify-audio/tests/data/sweep.");
        for ending in ["mp3", "flac", "ogg", "m4a"] {
            assert_eq!(kind(&std::fs::read(format!("{folder}{ending}")).unwrap()), Some(ending));
        }
        assert_eq!(kind(&wav()), Some("wav"));
        for other in [
            &b"MZ\x90\0\x03\0\0\0\x04\0\0\0"[..],
            b"<html>",
            b"PK\x03\x04",
            b"#!/bin/sh",
            b"RIFF\0\0\0\0AVI ",
            b"\xff",
            b"",
        ] {
            assert_eq!(kind(other), None, "{other:?}");
        }
    }

    #[test]
    fn names_are_cleaned() {
        let odd = address("a\u{202e}b", "", &format!("x\u{200b}\ny{}", "z".repeat(900)), 5);
        let track = named(&odd, None);
        assert_eq!((&*track.artists[0].name, track.name.chars().count()), ("ab", LETTERS));
        assert!(track.name.starts_with("xyz") && track.album.is_none());
        let tags = Track { name: "\u{2066}Tag".into(), ..Track::default() };
        assert_eq!(&*named(&odd, Some(tags)).name, "Tag");
    }

    #[test]
    fn a_file_that_the_host_took_back_can_be_offered_again() {
        let (_home, copies) = guest();
        let data = wav();
        copies.offered(Some(vec![offer(1, "A", &data)]));
        assert!(copies.step(None, Instant::now()).is_some());
        copies.piece(wire::LOST, &1u32.to_be_bytes(), &Waker::nobody());
        assert_eq!((copies.step(None, Instant::now()), files(&copies)), (None, 0), "not before it is offered again");
        copies.offered(Some(vec![offer(2, "B", b"RIFF")]));
        assert_eq!(copies.step(None, Instant::now()).map(|ask| ask.number), Some(2), "not as a song of the last list");
        copies.piece(wire::LOST, &2u32.to_be_bytes(), &Waker::nobody());
        copies.offered(Some(vec![offer(3, "A", &data)]));
        assert_eq!(copies.step(None, Instant::now()).map(|ask| ask.number), Some(3));
    }

    #[test]
    fn something_in_the_place_of_a_copy_costs_no_song() {
        let (_home, copies) = guest();
        std::fs::create_dir_all(&copies.dir).unwrap();
        for name in ["1.copy", "2.copy"] {
            std::fs::create_dir(copies.dir.join(name)).unwrap();
        }
        copies.offered(Some(vec![offer(1, "A", &wav())]));
        assert!(copies.step(None, Instant::now()).is_some());
    }

    /// Another program, such as one that looks for viruses, has the file open and lets nobody delete it.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_copy_that_is_held_is_deleted_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_home, copies) = guest();
        let data = wav();
        copies.offered(Some(vec![offer(1, "A", &data)]));
        bring(&copies, 1, &data);
        let path = copies.state().copies[0].path.clone();
        let held = File::options().read(true).share_mode(3).open(path).unwrap();
        // The channel is gone at once, and the Jam with it.
        let (_events, none) = tokio::sync::mpsc::channel(1);
        copies.clone().follow(2, none, Weak::new(), Waker::nobody()).await;
        assert_eq!(files(&copies), 1, "it is held");
        drop(held);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(files(&copies), 0);
    }

    /// The players would take it, but one of them looks for an Ogg file first.
    #[tokio::test]
    async fn what_is_not_as_others_are_reaches_no_decoder() {
        let (_home, copies) = guest();
        let whole = concat!(env!("CARGO_MANIFEST_DIR"), "/../gravify-audio/tests/data/sweep.flac");
        let whole = std::fs::read(whole).unwrap();
        for (number, inside, plays) in [(1, b"none", true), (2, b"OggS", false)] {
            let song = song(&number.to_string());
            let data = [&whole[..42], &[1, 0, 0, 4], inside, &whole[42..]].concat();
            copies.offered(Some(vec![Offer { song: song.clone(), ..offer(number, "", &data) }]));
            bring(&copies, number, &data);
            let waiting = copies.clone();
            assert_eq!(spawn_blocking(move || waiting.wait(&song).is_some()).await.unwrap(), plays);
        }
    }

    #[test]
    fn lists_without_end_do_not_search_the_folders_without_end() {
        let (_home, copies) = guest();
        let now = Instant::now();
        let mut searches = 0;
        for n in 0..1000 {
            copies.offered(Some(vec![offer(n, &format!("song {n}"), b"RIFF")]));
            if let Some(songs) = copies.unknown(now + Duration::from_millis(n.into())) {
                assert!(copies.unknown(now).is_none(), "one at a time");
                copies.search(songs);
                searches += 1;
            }
        }
        assert_eq!(searches, 1);
    }
}
