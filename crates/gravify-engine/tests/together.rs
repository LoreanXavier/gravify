//! Two gravify in one made-up Jam, over a network that exists in memory only. Nothing is heard and nothing is asked of
//! Spotify. Behaviour: `docs/spec/jam-together.md` §7.

#[path = "../../gravify-audio/tests/common/mod.rs"]
#[allow(clippy::all)]
mod common;

use gravify_audio::Silent;
use gravify_engine::borrowed::BorrowedDeck;
use gravify_engine::deck::{Deck, DeckState, Playback};
use gravify_engine::engine::{Answer, Source, Waker};
use gravify_engine::local::LocalFiles;
use gravify_engine::own::{OwnDeck, Shelf};
use gravify_engine::queue::Item;
use gravify_engine::{together, Engine, Options, Songs};
use gravify_model::jam::{Member, Session, Token};
use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
use gravify_model::{PlaylistItemContent, Track, TransitionRecipe, Uri};
use gravify_state::jam::{Together, TogetherFile, TogetherLink};
use gravify_state::{Command, Event};
use gravify_together::{Channel, Identity, Memory, MemoryWay, Pipe, Role, Way};
use rustify_core::auth::{TokenAnswer, TokenSource};
use rustify_core::{AudioCache, AuthSession, SpotifyError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SONG_MS: u64 = 60_000;

/// What a deck was told, and how it was when it was looked at last.
#[derive(Default)]
struct Log {
    loads: usize,
    seeks: Vec<u64>,
    tune: Option<(bool, KeyTempoStore)>,
    crossfade_ms: u32,
    state: Option<(Instant, DeckState)>,
    looks: usize,
}

type Seen = Arc<Mutex<Log>>;

struct Watched<D>(D, Seen);

impl<D: Deck> Deck for Watched<D> {
    fn load(&mut self, item: &Item, about: Option<&PlaylistItemContent>, at_ms: u64, play: bool) {
        self.1.lock().unwrap().loads += 1;
        self.0.load(item, about, at_ms, play)
    }
    fn follow(&mut self, next: Option<(&Item, Option<&PlaylistItemContent>)>) {
        self.0.follow(next)
    }
    fn named(&mut self, item: &Item, about: &PlaylistItemContent) {
        self.0.named(item, about)
    }
    fn play(&mut self) {
        self.0.play()
    }
    fn pause(&mut self) {
        self.0.pause()
    }
    fn seek(&mut self, ms: u64) {
        self.1.lock().unwrap().seeks.push(ms);
        self.0.seek(ms)
    }
    fn set_volume(&mut self, volume: f32) {
        self.0.set_volume(volume)
    }
    fn set_speed(&mut self, speed: f32) {
        self.0.set_speed(speed)
    }
    fn apply(&mut self, sound: &Playback) {
        self.1.lock().unwrap().crossfade_ms = sound.crossfade_ms;
        self.0.apply(sound)
    }
    fn set_transition(&mut self, recipe: Option<&TransitionRecipe>) {
        self.0.set_transition(recipe)
    }
    fn set_key_tempo(&mut self, enabled: bool, store: &KeyTempoStore) {
        self.1.lock().unwrap().tune = Some((enabled, store.clone()));
        self.0.set_key_tempo(enabled, store)
    }
    fn state(&mut self) -> DeckState {
        let state = self.0.state();
        let mut log = self.1.lock().unwrap();
        (log.state, log.looks) = (Some((Instant::now(), state.clone())), log.looks + 1);
        drop(log);
        state
    }
}

struct NoTokens;

impl TokenSource for NoTokens {
    fn token(&self) -> TokenAnswer<'_> {
        Box::pin(async { Err(SpotifyError::MissingToken) })
    }
    fn replace(&self, _: String) -> TokenAnswer<'_> {
        Box::pin(async { Err(SpotifyError::MissingToken) })
    }
}

/// The songs of one PC.
struct Folder(std::path::PathBuf);

impl gravify_engine::LocalFiles for Folder {
    fn all(&self) -> Vec<gravify_model::PlaylistItem> {
        Vec::new()
    }
    fn find(&self, uri: &Uri) -> Option<std::path::PathBuf> {
        let title = gravify_model::local::Address::of(uri)?.title;
        Some(self.0.join(format!("{title}.wav"))).filter(|p| p.is_file())
    }
    fn about(&self, _: &[Uri]) -> Vec<(Uri, Track)> {
        Vec::new()
    }
}

struct Names;

impl Source for Names {
    fn resolve(&self, _: Uri) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn page(&self, _: Arc<str>) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn similar(&self, _: Uri, _: Vec<Uri>) -> Answer<Vec<Uri>> {
        Box::pin(async { None })
    }
    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        let name = |uri| {
            let song = gravify_model::local::described(uri, "");
            PlaylistItemContent::Track(Box::new(Track { playable: true, ..song }))
        };
        Box::pin(std::future::ready(Some(uris.into_iter().map(name).collect())))
    }
}

/// A line that may be slow.
struct Lines(MemoryWay, Option<Duration>);

#[async_trait::async_trait]
impl Way for Lines {
    async fn address(&self) -> std::io::Result<Vec<u8>> {
        self.0.address().await
    }
    async fn moved(&self) {
        self.0.moved().await
    }
    async fn accept(&self) -> std::io::Result<Pipe> {
        self.0.accept().await
    }
    async fn dial(&self, address: &[u8]) -> std::io::Result<Pipe> {
        let Pipe { mut read, write } = self.0.dial(address).await?;
        let Some(pause) = self.1 else { return Ok(Pipe { read, write }) };
        let (ours, mut theirs) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let mut part = [0; 4096];
            while let Ok(n @ 1..) = read.read(&mut part).await {
                tokio::time::sleep(pause).await;
                if theirs.write_all(&part[..n]).await.is_err() {
                    break;
                }
            }
        });
        Ok(Pipe { read: Box::new(ours), write })
    }
}

/// A song that lies on both PCs.
fn song(title: &str) -> Uri {
    if let Some(log) = std::env::var_os("TOGETHER_LOG") {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| gravify_log::begin(log.into(), "test"));
    }
    gravify_model::local::address("Fern", "Moss", title, SONG_MS / 1000)
}

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (title, hz) in [("One", 300.), ("Two", 400.), ("Three", 500.)] {
        let samples = (0..44_100 * SONG_MS / 1000).flat_map(|i| {
            let s = (std::f64::consts::TAU * hz * i as f64 / 44_100.).sin() * 9000.;
            [s as i16; 2]
        });
        let samples: Vec<i16> = samples.collect();
        std::fs::write(dir.path().join(format!("{title}.wav")), common::wav(44_100, &samples)).unwrap();
    }
    dir
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Borrowed,
    Own,
}

struct Pc {
    engine: Engine,
    seen: Seen,
    told: Arc<Mutex<Together>>,
    waker: Arc<OnceLock<Waker>>,
    cache: tempfile::TempDir,
    /// How often it wanted a way to others.
    opens: Arc<AtomicUsize>,
}

impl Pc {
    fn new(kind: Kind, net: &Memory, songs: &tempfile::TempDir) -> Self {
        Self::behind(kind, net, songs, None)
    }

    /// `pause`: so long after each 4 KiB that come in.
    fn behind(kind: Kind, net: &Memory, songs: &tempfile::TempDir, pause: Option<Duration>) -> Self {
        rustify_audio::set_silent_output(true);
        let cache_dir = tempfile::tempdir().unwrap();
        let tokio = tokio::runtime::Handle::current();
        let (seen, told) = (Seen::default(), Arc::<Mutex<Together>>::default());
        let (log, shown) = (seen.clone(), told.clone());
        let tell = move |event| {
            if let Event::Together(t) = event {
                *shown.lock().unwrap() = t;
            }
        };
        let (net, opens) = (net.clone(), Arc::new(AtomicUsize::new(0)));
        let count = opens.clone();
        let copies = together::Copies::new(cache_dir.path().join("jam"), Arc::new(Folder(songs.path().into())));
        let setup = together::Setup {
            open: Arc::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
                (Arc::new(Lines(net.pc(), pause)), Arc::new(net.clone()))
            }),
            stays: Duration::from_millis(700),
            copies: copies.clone(),
        };
        let slot = Arc::new(OnceLock::<Waker>::new());
        let (owner, source) = (slot.clone(), Arc::new(Names));
        let engine = match kind {
            Kind::Borrowed => {
                let session = AuthSession::from_source(None, Arc::new(NoTokens));
                let cache = AudioCache::new(cache_dir.path(), 1 << 20);
                let files = Arc::new(move |uri: &str| copies.open(&Uri::from_api(uri)?));
                let deck = move |waker: Waker| {
                    let _ = owner.set(waker.clone());
                    let player = rustify_player::Player::spawn(session, cache.clone(), "0".repeat(40), files);
                    let ack = player.clone();
                    player.on_playback_change(move || {
                        ack.acknowledge_playback_change();
                        waker.wake();
                    });
                    Watched(BorrowedDeck::new(player, cache, 0.5, || {}), log)
                };
                Engine::start_together(source, tokio, deck, None, None, Some(setup), tell).unwrap()
            }
            Kind::Own => {
                let wakes = slot.clone();
                let wake = move || {
                    if let Some(waker) = wakes.get() {
                        waker.wake();
                    }
                };
                let shelves: Vec<Arc<dyn Shelf>> =
                    vec![Arc::new(together::CopyShelf(copies)), Arc::new(LocalFiles::default())];
                let output = |feed| (Silent::start(feed), None);
                let deck = OwnDeck::new(shelves, tokio.clone(), 0.5, Silent::RATE, output, wake).unwrap();
                let deck = move |waker| {
                    let _ = owner.set(waker);
                    Watched(deck, log)
                };
                Engine::start_together(source, tokio, deck, None, None, Some(setup), tell).unwrap()
            }
        };
        let pc = Self { engine, seen, told, waker: slot, cache: cache_dir, opens };
        pc.crossfade(songs, 0);
        pc
    }

    fn crossfade(&self, songs: &tempfile::TempDir, crossfade_ms: u32) {
        let local_folders = Some(vec![songs.path().to_string_lossy().into_owned()]);
        let playback = Playback { local_folders, crossfade_ms, level: None, ..Playback::default() };
        self.engine.options(Options { playback, autoplay: false, ..Options::default() });
    }

    fn play(&self, songs: &[Uri]) {
        self.engine.command(Command::PlayItems {
            context: None,
            items: songs.to_vec().into(),
            start: 0,
            shuffle: None,
        });
    }

    /// The player as it is now.
    fn state(&self) -> (Instant, DeckState) {
        let asked = Instant::now();
        self.waker.get().unwrap().wake();
        loop {
            if let Some((at, state)) = self.seen.lock().unwrap().state.clone().filter(|(at, _)| *at > asked) {
                return (at, state);
            }
            assert!(asked.elapsed() < Duration::from_secs(5), "the engine does not answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn tune(&self) -> (bool, KeyTempoStore) {
        self.seen.lock().unwrap().tune.clone().unwrap_or_default()
    }

    fn of(&self, song: &Uri) -> KeyTempoSetting {
        let (on, store) = self.tune();
        if on {
            store.effective(song)
        } else {
            KeyTempoSetting::NEUTRAL
        }
    }

    fn loads(&self) -> usize {
        self.seen.lock().unwrap().loads
    }

    fn copies(&self) -> usize {
        std::fs::read_dir(self.cache.path().join("jam")).map_or(0, |all| all.count())
    }

    fn file(&self) -> Option<TogetherFile> {
        self.told.lock().unwrap().file
    }

    fn link(&self) -> TogetherLink {
        self.told.lock().unwrap().link.clone()
    }
}

/// How many milliseconds of the song the guest is ahead of the host. The middle of five looks.
fn apart(host: &Pc, guest: &Pc) -> f64 {
    let mut all: Vec<f64> = (0..5)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(17));
            let ((at, h), (then, g)) = (host.state(), guest.state());
            assert_eq!(h.uri, g.uri, "another song");
            let since = (then - at).as_secs_f64() * 1000.;
            g.position_ms as f64 - (h.position_ms as f64 + since * f64::from(h.speed))
        })
        .collect();
    all.sort_by(f64::total_cmp);
    all[2]
}

/// The same once the guest is near. A PC that stands still for a moment puts it behind, and then it comes closer by 10 ms in
/// a second. Says what was measured first.
fn near(host: &Pc, guest: &Pc) -> (f64, f64) {
    let (began, first) = (Instant::now(), apart(host, guest));
    let mut off = first;
    while off.abs() >= 80. && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(500));
        off = apart(host, guest);
    }
    (first, off)
}

#[track_caller]
fn until(what: &str, seconds: u64, done: impl Fn() -> bool) -> Duration {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(seconds), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
    began.elapsed()
}

fn jam(host: bool) -> Arc<Session> {
    let member = |id: &str, current| Member { id: id.into(), current, ..Member::default() };
    Arc::new(Session {
        id: "room".into(),
        active: true,
        remote: true,
        owner: "h".into(),
        host,
        token: Token::new("made-up"),
        members: [member("h", host), member("g", !host)].into(),
        ..Session::default()
    })
}

fn setting(semitones: i8, tempo: f32) -> KeyTempoSetting {
    KeyTempoSetting { semitones, tempo, ..KeyTempoSetting::NEUTRAL }
}

fn store(all: KeyTempoSetting, songs: &[(Uri, KeyTempoSetting)]) -> KeyTempoStore {
    let mut store = KeyTempoStore::default();
    store.set_all(all, None);
    songs.iter().for_each(|(song, s)| store.set_song(song.as_str(), *s));
    store
}

/// Both in the Jam, with the switch on, and connected.
fn pair(kinds: [Kind; 2], net: &Memory, songs: &tempfile::TempDir) -> [Pc; 2] {
    let [host, guest] = kinds.map(|kind| Pc::new(kind, net, songs));
    for (pc, is_host) in [(&host, true), (&guest, false)] {
        pc.engine.jam(Some(jam(is_host)));
        pc.engine.together(true);
    }
    until("they meet", 20, || host.link() == TogetherLink::Guests(1) && guest.link() == TogetherLink::Host);
    [host, guest]
}

const PAIRS: [[Kind; 2]; 3] = [[Kind::Borrowed, Kind::Borrowed], [Kind::Own, Kind::Own], [Kind::Borrowed, Kind::Own]];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_guest_hears_the_hosts_key_and_tempo_at_the_same_place() {
    let songs = folder();
    std::thread::scope(|scope| {
        for kinds in PAIRS {
            let (songs, tokio) = (&songs, tokio::runtime::Handle::current());
            scope.spawn(move || {
                let _inside = tokio.enter();
                let net = Memory::default();
                let [host, guest] = pair(kinds, &net, songs);
                let (one, two) = (song("One"), song("Two"));
                // The guest has settings too. They are not what is heard, and not lost.
                let own = store(setting(5, 1.5), &[(one.clone(), setting(1, 1.1))]);
                guest.engine.key_tempo(false, own.clone());
                let theirs = store(setting(0, 1.), &[(one.clone(), setting(-2, 0.92)), (two.clone(), setting(3, 1.2))]);
                host.engine.key_tempo(true, theirs.clone());
                for pc in [&host, &guest] {
                    pc.play(&[one.clone(), two.clone(), song("Three")]);
                }
                until("both play", 10, || [&host, &guest].iter().all(|pc| pc.state().1.position_ms > 300));
                until("the host's values", 5, || guest.of(&one).semitones == -2);
                assert_eq!(guest.of(&two), setting(3, 1.2), "the next one has its own before it begins");
                // A whole second away: one jump.
                guest.engine.command(Command::SeekTo(guest.state().1.position_ms + 1000));
                std::thread::sleep(Duration::from_secs(7));
                let (first, off) = near(&host, &guest);
                println!("{kinds:?}: {first:.0}, {off:.0} ms after a jump");
                assert!(off.abs() < 80., "{kinds:?}: {off}");

                // Another tempo in the middle of the song.
                let loads = guest.loads();
                let other = store(setting(0, 1.), &[(one.clone(), setting(4, 1.3)), (two.clone(), setting(3, 1.2))]);
                host.engine.key_tempo(true, other);
                let took = until("another tempo", 5, || guest.of(&one).semitones == 4);
                std::thread::sleep(Duration::from_secs(3));
                let (first, off) = near(&host, &guest);
                println!("{kinds:?}: {first:.0}, {off:.0} ms after another tempo, which took {took:?}");
                assert!(off.abs() < 80. && guest.loads() == loads, "{kinds:?}: {off}");
                let speed = guest.state().1.speed;
                assert!((speed - 1.3).abs() < 0.02, "{kinds:?}: {speed}");

                // The host jumps, and then goes on to the next song by itself.
                // A guest whose own sound stops for a moment just then waits before it follows, so a busy PC has three tries.
                let follows = |to: u64| {
                    host.engine.command(Command::SeekTo(to));
                    let place = |pc: &Pc| pc.state().1.position_ms;
                    until("the host jumps", 5, || place(&host).abs_diff(to) < 2000);
                    // Beside the host, who plays on meanwhile. Near `to` nobody is any more after two seconds.
                    let took = until("the guest follows", 5, || place(&guest).abs_diff(place(&host)) < 2000);
                    println!("{kinds:?}: followed a jump after {took:?}");
                    took < Duration::from_secs(1)
                };
                let again = || {
                    std::thread::sleep(Duration::from_secs(3));
                    follows(SONG_MS / 4) | {
                        std::thread::sleep(Duration::from_secs(3));
                        follows(SONG_MS - 12_000)
                    }
                };
                assert!(follows(SONG_MS - 12_000) || again(), "{kinds:?}");
                until("the next song", 20, || [&host, &guest].iter().all(|pc| pc.state().1.uri.as_ref() == Some(&two)));
                std::thread::sleep(Duration::from_secs(5));
                let (first, off) = near(&host, &guest);
                println!("{kinds:?}: {first:.0}, {off:.0} ms in the next song");
                assert!(off.abs() < 80. && guest.loads() == loads, "{kinds:?}: {off}");
                assert!((guest.state().1.speed - 1.2).abs() < 0.02);

                // The host turns it off: the guest's own again, at once and without the song starting anew.
                host.engine.key_tempo(false, theirs);
                // One that is a little behind goes on by up to 1 % faster until it is beside the host.
                let took = until("the guest's own", 5, || {
                    let now = guest.of(&two);
                    now.semitones == 0 && (now.tempo - 1.).abs() < 0.011
                });
                println!("{kinds:?}: its own after {took:?}, at {}", guest.of(&two).tempo);
                guest.engine.key_tempo(true, own.clone());
                until("they can be used again", 5, || guest.state().1.speed > 1.48);
                assert_eq!(guest.loads(), loads);
            });
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_of_the_guest_come_back_however_it_ends() {
    let songs = folder();
    for end in ["the host's program", "the switch", "the Jam", "the switch of the host"] {
        let net = Memory::default();
        let [host, guest] = pair([Kind::Own; 2], &net, &songs);
        let own = store(setting(5, 1.5), &[]);
        guest.crossfade(&songs, 2000);
        guest.engine.key_tempo(true, own.clone());
        host.crossfade(&songs, 7000);
        host.engine.key_tempo(true, store(setting(-3, 0.8), &[]));
        let one = song("One");
        host.play(&[one.clone(), song("Two")]);
        guest.play(&[one.clone(), song("Two")]);
        until("the host's values", 10, || guest.of(&one) == setting(-3, 0.8));
        assert_eq!(guest.seen.lock().unwrap().crossfade_ms, 7000);
        assert!(guest.told.lock().unwrap().tune.is_some(), "the interface knows of it");
        // What the guest changes meanwhile counts later.
        let own = store(setting(6, 1.5), &[]);
        guest.engine.key_tempo(true, own.clone());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(guest.of(&one), setting(-3, 0.8));
        let loads = guest.loads();
        let host = match end {
            "the host's program" => {
                drop(host);
                None
            }
            "the switch" => {
                guest.engine.together(false);
                Some(host)
            }
            "the Jam" => {
                guest.engine.jam(None);
                Some(host)
            }
            _ => {
                host.engine.together(false);
                Some(host)
            }
        };
        until(end, 5, || guest.tune() == (true, own.clone()));
        until("nothing is shown", 2, || guest.told.lock().unwrap().tune.is_none());
        let crossfade_ms = guest.seen.lock().unwrap().crossfade_ms;
        assert_eq!((crossfade_ms, guest.loads()), (2000, loads), "{end}");
        drop(host);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_the_switch_nobody_is_asked_for_anything() {
    let (songs, net) = (folder(), Memory::default());
    let [host, guest] = [true, false].map(|is_host| {
        let pc = Pc::new(Kind::Own, &net, &songs);
        pc.engine.jam(Some(jam(is_host)));
        pc
    });
    host.engine.key_tempo(true, store(setting(-3, 0.8), &[]));
    for pc in [&host, &guest] {
        pc.play(&[song("One")]);
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!((net.looks(), net.records().len()), (0, 0));
    assert_eq!([&host, &guest].map(|pc| (pc.opens.load(Ordering::Relaxed), pc.copies())), [(0, 0); 2]);
    assert!(!guest.cache.path().join("jam").exists(), "not even a folder");
    // News of the Jam do not reach the player.
    let looks = || guest.seen.lock().unwrap().looks;
    let before = looks();
    for _ in 0..100 {
        guest.engine.jam(Some(jam(false)));
        guest.engine.together(false);
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(looks() - before < 20, "{} looks", looks() - before);
    assert_eq!((host.link(), guest.link(), guest.tune().0), (TogetherLink::Off, TogetherLink::Off, false));
    // And with it only in a Jam where each is at home, with its secret.
    guest.engine.jam(None);
    guest.engine.together(true);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(guest.opens.load(Ordering::Relaxed), 0, "the switch alone does nothing");
    for broken in [
        Session { remote: false, ..(*jam(false)).clone() },
        Session { token: None, ..(*jam(false)).clone() },
        Session { active: false, ..(*jam(false)).clone() },
        Session { members: [].into(), ..(*jam(false)).clone() },
    ] {
        guest.engine.jam(Some(broken.into()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!((guest.link(), guest.opens.load(Ordering::Relaxed)), (TogetherLink::Off, 0));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_difference_goes_away_unheard_and_untold() {
    let songs = folder();
    std::thread::scope(|scope| {
        for (kinds, tempo) in [([Kind::Borrowed; 2], 1.1), ([Kind::Own; 2], 1.1), ([Kind::Own; 2], 1.)] {
            let (songs, tokio) = (&songs, tokio::runtime::Handle::current());
            scope.spawn(move || {
                let _inside = tokio.enter();
                let [host, guest] = pair(kinds, &Memory::default(), songs);
                host.engine.key_tempo(true, store(setting(0, tempo), &[]));
                for pc in [&host, &guest] {
                    pc.play(&[song("One"), song("Two")]);
                }
                std::thread::sleep(Duration::from_secs(10));
                let before = apart(&host, &guest);
                // On a busy PC the difference can come out larger than it was made. Then a jump is right, and it begins anew.
                let unheard = (0..3).any(|round| {
                    if round > 0 {
                        host.engine.command(Command::SeekTo(10_000));
                        std::thread::sleep(Duration::from_secs(10));
                    }
                    // More than is left alone, and less than what is a jump even at the beginning.
                    let (mut shift, mut seeks) = (70., 0);
                    for _ in 0..6 {
                        let (at, off) = (guest.state().1.position_ms as f64, apart(&host, &guest));
                        guest.engine.command(Command::SeekTo((at + 100. - off + shift) as u64));
                        std::thread::sleep(Duration::from_millis(600));
                        seeks = guest.seen.lock().unwrap().seeks.len();
                        let off = apart(&host, &guest);
                        if (55. ..85.).contains(&off) {
                            break;
                        }
                        shift += 70. - off;
                    }
                    let (mut faster, mut last) = (false, 0.);
                    for _ in 0..20 {
                        std::thread::sleep(Duration::from_secs(1));
                        last = apart(&host, &guest);
                        faster |= (guest.of(&song("One")).tempo - tempo).abs() > 0.001;
                    }
                    let jumps = guest.seen.lock().unwrap().seeks.len() - seeks;
                    println!("{kinds:?} at {tempo}: {before:.0} ms before, {last:.0} ms at the end, {jumps} jumps");
                    assert!(last.abs() < 75., "{kinds:?} at {tempo}: {last}");
                    faster && jumps == 0
                });
                assert!(unheard, "{kinds:?} at {tempo}");
            });
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guest_that_is_behind_goes_on_with_the_host() {
    let songs = folder();
    for kind in [Kind::Borrowed, Kind::Own] {
        let [host, guest] = pair([kind; 2], &Memory::default(), &songs);
        for pc in [&host, &guest] {
            pc.play(&[song("One"), song("Two"), song("Three")]);
        }
        until("both play", 10, || [&host, &guest].iter().all(|pc| pc.state().1.position_ms > 300));
        // A mix or a skip that Spotify has not told the guest of.
        host.engine.command(Command::Next);
        let took = until("the guest is there too", 8, || guest.state().1.uri == Some(song("Two")));
        std::thread::sleep(Duration::from_secs(4));
        let off = apart(&host, &guest);
        println!("{kind:?}: in the next song after {took:?}, {off:.0} ms apart");
        assert!(off.abs() < 80., "{kind:?}: {off}");
        // A pause of the host stops nobody: that is Spotify's word.
        host.engine.command(Command::Pause);
        std::thread::sleep(Duration::from_secs(2));
        assert!(guest.state().1.playing);
        let seeks = guest.seen.lock().unwrap().seeks.len();
        host.engine.command(Command::Resume);
        std::thread::sleep(Duration::from_secs(5));
        let off = apart(&host, &guest);
        println!("{kind:?}: {off:.0} ms after a pause");
        assert!(off.abs() < 80. && guest.seen.lock().unwrap().seeks.len() > seeks, "{kind:?}: {off}");
    }
}

/// A program that says it is the host, with messages made by hand from the tables in `docs/spec/jam-together.md`.
struct Stranger {
    channel: Arc<Channel>,
    events: tokio::sync::mpsc::Receiver<gravify_together::Event>,
}

impl Stranger {
    fn new(net: &Memory) -> Self {
        let role = Role::Host { identity: Identity::random() };
        let (channel, events) = Channel::open("made-up", "h", role, Arc::new(net.pc()), Arc::new(net.clone()));
        channel.members(["h", "g"].map(String::from));
        Self { channel: Arc::new(channel), events }
    }

    fn says(&self, start: u32, songs: &[Uri]) {
        let setting = [0, 0, 3, 232, 0];
        let clock = self.channel.time();
        let mut out = [&start.to_be_bytes()[..], &[1], &[0, 0], &0u32.to_be_bytes(), &clock.to_be_bytes()].concat();
        out.extend(setting);
        out.push(songs.len() as u8);
        for song in songs {
            out.extend((song.as_str().len() as u16).to_be_bytes());
            out.extend(song.as_str().as_bytes());
            out.extend(setting);
        }
        assert!(self.channel.state(16, &out));
    }

    fn offers(&self, number: u32, song: &Uri, data: &[u8]) {
        let sum = ring::digest::digest(&ring::digest::SHA256, data);
        let mut out = [&[1][..], &number.to_be_bytes(), &(data.len() as u64).to_be_bytes(), sum.as_ref()].concat();
        out.extend((song.as_str().len() as u16).to_be_bytes());
        out.extend(song.as_str().as_bytes());
        assert!(self.channel.state(17, &out));
    }

    /// Sends what is asked for up to this byte, and then nothing any more.
    fn sends(mut self, number: u32, data: Vec<u8>, end: usize) -> Arc<Channel> {
        let channel = self.channel.clone();
        let weak = Arc::downgrade(&channel);
        tokio::spawn(async move {
            drop(self.channel);
            while let Some(event) = self.events.recv().await {
                let gravify_together::Event::Wish { peer, kind: 128, body } = event else { continue };
                let first = u32::from_be_bytes(body[4..8].try_into().unwrap());
                let count = u16::from_be_bytes(body[8..10].try_into().unwrap());
                for piece in first..first + u32::from(count) {
                    let at = piece as usize * 16_000;
                    let Some(channel) = weak.upgrade().filter(|_| at < end) else { break };
                    let part = [&number.to_be_bytes(), &piece.to_be_bytes(), &data[at..(at + 16_000).min(data.len())]];
                    channel.piece(peer, 192, &part.concat()).await;
                }
            }
        });
        channel
    }
}

/// The guest is over the end of a song sooner. What the host still plays is not a song that nobody told it of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_is_in_the_next_song_sooner_does_not_go_back() {
    let songs = folder();
    for kind in [Kind::Borrowed, Kind::Own] {
        let net = Memory::default();
        let guest = Pc::new(kind, &net, &songs);
        let host = Stranger::new(&net);
        let all = [song("One"), song("Two"), song("Three")];
        host.says(1, &all);
        host.offers(7, &all[0], &std::fs::read(songs.path().join("One.wav")).unwrap());
        guest.engine.jam(Some(jam(false)));
        guest.engine.together(true);
        until("they meet", 20, || guest.link() == TogetherLink::Host);
        guest.play(&all);
        until("it plays", 10, || guest.state().1.position_ms > 2000);
        let loads = guest.loads();
        // The host stays in the first one, and is far enough in it.
        guest.engine.command(Command::Next);
        std::thread::sleep(Duration::from_secs(4));
        assert_eq!((guest.state().1.uri, guest.loads()), (Some(song("Two")), loads + 1), "{kind:?}");
        // Another start of it is another matter.
        host.says(2, &all);
        until("the guest follows", 8, || guest.state().1.uri == Some(song("One")));
    }
}

/// The player waits in the middle of a file that does not come, and everything else has to work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_host_that_stops_sending_does_not_hold_the_guest() {
    let songs = folder();
    let other = without(&songs, "One");
    let data = std::fs::read(songs.path().join("One.wav")).unwrap();
    std::thread::scope(|scope| {
        for kind in [Kind::Borrowed, Kind::Own] {
            let (other, data, tokio) = (&other, &data, tokio::runtime::Handle::current());
            scope.spawn(move || {
                let _inside = tokio.enter();
                let net = Memory::default();
                let guest = Pc::new(kind, &net, other);
                let host = Stranger::new(&net);
                let all = [song("One"), song("Two"), song("Three")];
                host.says(1, &all);
                host.offers(7, &all[0], data);
                let host = host.sends(7, data.clone(), data.len() / 2);
                guest.engine.jam(Some(jam(false)));
                guest.engine.together(true);
                until("they meet", 20, || guest.link() == TogetherLink::Host);
                let plays = |title: &str| {
                    let now = guest.state().1;
                    now.uri == Some(song(title)) && now.playing && !now.loading && now.position_ms > 200
                };
                guest.play(&all);
                until("it begins before it is complete", 10, || plays("One"));
                // To a place that has not come. Nobody corrects that: the host is silent about it.
                guest.engine.command(Command::SeekTo(50_000));
                std::thread::sleep(Duration::from_secs(1));
                let took = until("back again", 4, || {
                    guest.engine.command(Command::SeekTo(3000));
                    std::thread::sleep(Duration::from_millis(300));
                    guest.state().1.position_ms < 20_000
                });
                guest.engine.command(Command::SeekTo(50_000));
                std::thread::sleep(Duration::from_secs(1));
                guest.engine.command(Command::Next);
                let next = until("the next song", 4, || plays("Two"));
                println!("{kind:?}: back after {took:?}, the next song after {next:?}");
                guest.play(&all);
                until("once more", 5, || plays("One"));
                guest.engine.command(Command::SeekTo(50_000));
                std::thread::sleep(Duration::from_secs(1));
                guest.engine.jam(None);
                until("the copy is gone", 4, || guest.copies() == 0);
                guest.play(&[song("Two")]);
                until("its own songs", 5, || plays("Two"));
                drop(host);
            });
        }
    });
}

/// The folder of somebody who does not have the host's song.
fn without(songs: &tempfile::TempDir, title: &str) -> tempfile::TempDir {
    let other = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(songs.path()).unwrap().flatten() {
        if !entry.file_name().to_string_lossy().starts_with(title) {
            std::fs::copy(entry.path(), other.path().join(entry.file_name())).unwrap();
        }
    }
    other
}

fn meet(host: &Pc, guest: &Pc) {
    for (pc, is_host) in [(host, true), (guest, false)] {
        pc.engine.jam(Some(jam(is_host)));
        pc.engine.together(true);
    }
    until("they meet", 20, || host.link() == TogetherLink::Guests(1) && guest.link() == TogetherLink::Host);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_song_that_only_the_host_has_is_heard_by_both() {
    let songs = folder();
    let other = without(&songs, "Two");
    std::thread::scope(|scope| {
        for kinds in PAIRS {
            let (songs, other, tokio) = (&songs, &other, tokio::runtime::Handle::current());
            scope.spawn(move || {
                let _inside = tokio.enter();
                let net = Memory::default();
                let (host, guest) = (Pc::new(kinds[0], &net, songs), Pc::new(kinds[1], &net, other));
                meet(&host, &guest);
                let all = [song("One"), song("Two"), song("Three")];
                // Spotify told the guest of it too.
                host.play(&all);
                guest.play(&all);
                let took = until("it is fetched ahead", 10, || guest.copies() == 1);
                until("both play", 10, || [&host, &guest].iter().all(|pc| pc.state().1.position_ms > 300));
                let loads = guest.loads();
                host.engine.command(Command::SeekTo(SONG_MS - 5000));
                until("the host's song", 15, || [&host, &guest].iter().all(|pc| pc.state().1.uri == Some(song("Two"))));
                std::thread::sleep(Duration::from_secs(4));
                let off = apart(&host, &guest);
                println!("{kinds:?}: begun to fetch after {took:?}, {off:.0} ms apart in it");
                assert!(off.abs() < 80., "{kinds:?}: {off}");
                assert_eq!(guest.loads(), loads, "{kinds:?}: it went over by itself");
                assert_eq!((guest.file(), host.copies()), (None, 0));
                // To and fro in it, and on.
                host.engine.command(Command::SeekTo(40_000));
                until("the guest follows", 4, || guest.state().1.position_ms > 39_000);
                host.engine.command(Command::SeekTo(SONG_MS - 4000));
                until("the next song", 15, || [&host, &guest].iter().all(|pc| pc.state().1.uri == Some(song("Three"))));
                // The Jam is over, and so is the copy.
                guest.engine.jam(None);
                until("nothing is left", 5, || guest.copies() == 0);
                assert!(songs.path().join("Two.wav").is_file());
            });
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_song_that_spotify_does_not_tell_of_comes_in_between() {
    let songs = folder();
    let other = without(&songs, "One");
    std::thread::scope(|scope| {
        for kind in [Kind::Borrowed, Kind::Own] {
            let (songs, other, tokio) = (&songs, &other, tokio::runtime::Handle::current());
            scope.spawn(move || {
                let _inside = tokio.enter();
                let net = Memory::default();
                let (host, guest) = (Pc::new(kind, &net, songs), Pc::new(kind, &net, other));
                meet(&host, &guest);
                host.play(&[song("One"), song("Two"), song("Three")]);
                guest.play(&[song("Two"), song("Three")]);
                let took = until("the guest hears it too", 10, || guest.state().1.uri == Some(song("One")));
                std::thread::sleep(Duration::from_secs(4));
                let off = apart(&host, &guest);
                println!("{kind:?}: after {took:?}, {off:.0} ms apart");
                assert!(off.abs() < 80., "{kind:?}: {off}");
                // Spotify insists. It is not pulled to and fro.
                guest.play(&[song("Two"), song("Three")]);
                std::thread::sleep(Duration::from_secs(5));
                assert_eq!(guest.state().1.uri, Some(song("Two")));
                // The same song once more at the host is another start of it.
                host.play(&[song("One"), song("Two"), song("Three")]);
                until("the guest hears it again", 10, || guest.state().1.uri == Some(song("One")));
                host.engine.command(Command::SeekTo(SONG_MS - 5000));
                until("then the next of the Jam", 15, || {
                    [&host, &guest].iter().all(|pc| pc.state().1.uri == Some(song("Two")))
                });
                std::thread::sleep(Duration::from_secs(3));
                assert!(apart(&host, &guest).abs() < 80.);
            });
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_slow_line_the_guest_starts_late_or_waits_for_the_next_song() {
    let songs = folder();
    let other = without(&songs, "One");
    std::thread::scope(|scope| {
        // A minute is 10.6 MB. Windows sleeps in steps of up to 16 ms, so these are the speeds at most. Elsewhere 2 ms are
        // 2 ms, and the file was there before anybody saw that it was waited for.
        let short = if cfg!(windows) { 2 } else { 10 };
        for (kind, pause, comes) in [
            (Kind::Borrowed, short, true),
            (Kind::Own, short, true),
            (Kind::Borrowed, 60, false),
            (Kind::Own, 60, false),
        ] {
            let (songs, other, tokio) = (&songs, &other, tokio::runtime::Handle::current());
            scope.spawn(move || {
                let _inside = tokio.enter();
                let net = Memory::default();
                let host = Pc::new(kind, &net, songs);
                let guest = Pc::behind(kind, &net, other, Some(Duration::from_millis(pause)));
                meet(&host, &guest);
                let all = [song("One"), song("Two")];
                host.play(&all);
                guest.play(&all);
                let said = |file: fn(&TogetherFile) -> bool| guest.file().as_ref().is_some_and(file);
                if comes {
                    until("the guest is told what it waits for", 10, || said(|f| matches!(f, TogetherFile::Comes(_))));
                    let sounds = || Some(guest.state().1).filter(|s| s.playing && !s.loading && s.position_ms > 300);
                    let took = until("it begins", 50, || sounds().is_some());
                    until("nothing is waited for", 3, || guest.file().is_none());
                    std::thread::sleep(Duration::from_secs(4));
                    let off = apart(&host, &guest);
                    println!("{kind:?}: begins after {took:?}, {off:.0} ms apart");
                    assert!(off.abs() < 80., "{kind:?}: {off}");
                } else {
                    until("the guest is told", 20, || said(|f| *f == TogetherFile::Slow));
                }
                host.engine.command(Command::SeekTo(SONG_MS - 3000));
                until("the next song", 15, || {
                    [&host, &guest].iter().all(|pc| pc.state().1.uri == Some(song("Two")) && !pc.state().1.loading)
                });
                // The file of this song comes at the same time, also to a guest that has it: the host is not to know. So the
                // place is right a little later than with a free line. What comes takes up to 76 ms and what goes none, so the
                // guest takes the host's clock for 38 ms off, and lets 45 ms and that much again be: `jam-together.md` §7.
                let most = if comes { 80. } else { 45. + 2. * 38. + 20. };
                until("the same place", 12, || apart(&host, &guest).abs() < most);
                assert_eq!(guest.file(), None, "{kind:?}");
            });
        }
    });
}

/// A program that says it is a guest and asks for what it likes.
struct Curious {
    channel: Channel,
    events: tokio::sync::mpsc::Receiver<gravify_together::Event>,
}

impl Curious {
    fn new(net: &Memory, token: &str) -> Self {
        let role = Role::Guest { host: "h".into() };
        let (channel, events) = Channel::open(token, "g", role, Arc::new(net.pc()), Arc::new(net.clone()));
        Self { channel, events }
    }

    /// The numbers in the next list of files that has one.
    async fn offered(&mut self, files: usize) -> Vec<u32> {
        loop {
            let event = tokio::time::timeout(Duration::from_secs(20), self.events.recv()).await;
            let gravify_together::Event::State { kind: 17, body } = event.expect("a list").unwrap() else { continue };
            let (mut at, mut all) = (1, Vec::new());
            for _ in 0..body[0] {
                all.push(u32::from_be_bytes(body[at..at + 4].try_into().unwrap()));
                at += 44;
                at += 2 + usize::from(u16::from_be_bytes(body[at..at + 2].try_into().unwrap()));
            }
            if all.len() == files {
                return all;
            }
        }
    }

    /// Whether bytes of this file come.
    async fn gets(&mut self, number: u32) -> bool {
        let wish = [&number.to_be_bytes()[..], &0u32.to_be_bytes(), &2u16.to_be_bytes()].concat();
        assert!(self.channel.wish(128, &wish));
        loop {
            let event = tokio::time::timeout(Duration::from_secs(5), self.events.recv()).await;
            match event.expect("an answer").unwrap() {
                gravify_together::Event::Piece { kind, body } if body[..4] == number.to_be_bytes() => {
                    return kind == 192;
                }
                _ => {}
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_host_gives_what_plays_and_what_is_next_in_this_jam_and_nothing_else() {
    let (songs, net) = (folder(), Memory::default());
    let host = Pc::new(Kind::Own, &net, &songs);
    host.engine.jam(Some(jam(true)));
    host.engine.together(true);
    host.play(&[song("One"), song("Two"), song("Three")]);
    let mut guest = Curious::new(&net, "made-up");
    let first = guest.offered(2).await;
    assert!(guest.gets(first[0]).await && guest.gets(first[1]).await);
    assert!(!guest.gets(99).await, "a number of nobody");
    host.engine.command(Command::Next);
    host.engine.command(Command::Next);
    // A list grows file by file, so a short one may still be the beginning of the one before.
    let last = loop {
        let list = guest.offered(1).await;
        if !first.contains(&list[0]) {
            break list[0];
        }
    };
    assert!(guest.gets(last).await);
    assert!(!guest.gets(first[0]).await, "that song is over");
    drop(guest);

    // Another Jam, in which the host has played nothing of its own.
    host.engine.jam(Some(Session { id: "other".into(), token: Token::new("other"), ..(*jam(true)).clone() }.into()));
    host.play(&[Uri::track("a")]);
    let mut guest = Curious::new(&net, "other");
    while !matches!(guest.events.recv().await, Some(gravify_together::Event::Host)) {}
    for number in 0..4 {
        assert!(!guest.gets(number).await, "{number} is from another Jam");
    }
}

/// The numbers of the files that a guest asks a made-up host for, in that order. `own`: the songs on its PC.
async fn asked_for(own: &[&str]) -> Vec<u32> {
    let (songs, net) = (folder(), Memory::default());
    for title in ["One", "Two", "Three"].iter().filter(|t| !own.contains(t)) {
        std::fs::remove_file(songs.path().join(format!("{title}.wav"))).unwrap();
    }
    let all = folder();
    let guest = Pc::new(Kind::Own, &net, &songs);
    let mut host = Stranger::new(&net);
    guest.engine.jam(Some(jam(false)));
    guest.engine.together(true);
    while !matches!(host.events.recv().await, Some(gravify_together::Event::Guest { .. })) {}
    host.says(1, &[song("One"), song("Two")]);
    let mut asked = Vec::new();
    for (number, title) in [(1, "One"), (2, "Two")] {
        let data = std::fs::read(all.path().join(format!("{title}.wav"))).unwrap();
        host.offers(number, &song(title), &data);
        let wish = async {
            loop {
                if let Some(gravify_together::Event::Wish { peer, body, .. }) = host.events.recv().await {
                    break (peer, body);
                }
            }
        };
        let Ok((peer, body)) = tokio::time::timeout(Duration::from_secs(4), wish).await else { continue };
        asked.push(u32::from_be_bytes(body[..4].try_into().unwrap()));
        // It is not to be had after all, so that the next one is asked for.
        host.channel.piece(peer, 193, &body[..4]).await;
    }
    asked
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_host_does_not_learn_which_songs_are_on_the_pc_of_a_guest() {
    let (none, one, both) = tokio::join!(asked_for(&[]), asked_for(&["One"]), asked_for(&["One", "Two"]));
    assert_eq!(none, [1, 2]);
    assert_eq!((&one, &both), (&none, &none));
}
