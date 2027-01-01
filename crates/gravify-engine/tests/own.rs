//! The whole way of a sound: from a command to the engine through a file on a server or on this PC to the silent output.

#[path = "../../gravify-audio/tests/common/mod.rs"]
#[allow(clippy::all)]
mod common;

use common::{cache, data, quick, Reply, Server, FRAMES};
use gravify_api::Offer;
use gravify_audio::ring::Feed;
use gravify_audio::stream::Later;
use gravify_audio::{Manual, Output, Silent};
use gravify_engine::engine::{Answer, Source};
use gravify_engine::local::LocalFiles;
use gravify_engine::own::{Hosted, Offers, OwnDeck, Shelf};
use gravify_engine::{Engine, Options, Playback, Songs};
use gravify_model::{PlaylistItemContent, Track, Uri};
use gravify_state::{Command, Event, Report};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const LENGTH_MS: u64 = FRAMES as u64 * 1000 / 44100;

struct Nobody;

impl Source for Nobody {
    fn resolve(&self, _: Uri) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn page(&self, _: Arc<str>) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn similar(&self, _: Uri, _: Vec<Uri>) -> Answer<Vec<Uri>> {
        Box::pin(async { None })
    }
    fn names(&self, _: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        Box::pin(async { None })
    }
}

/// Has every song and can describe none of them. Counts how often it is asked.
struct Speechless(Arc<AtomicUsize>);

impl Source for Speechless {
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
        self.0.fetch_add(1, Ordering::SeqCst);
        let blank = |uri| PlaylistItemContent::Track(Box::new(Track { uri, incomplete: true, ..Track::default() }));
        Box::pin(async move { Some(uris.into_iter().map(blank).collect()) })
    }
}

/// Every item has the same sound, but an address of its own. Items named "bad" have none.
struct Maker {
    url: String,
}

impl Offers for Maker {
    fn offer(&self, item: &Uri) -> Later<Result<Offer, String>> {
        let address = (item.id() != "bad").then(|| format!("{}/{}", self.url, item.id()));
        let offer = Offer { uri: item.clone(), address, ..Offer::default() };
        Box::pin(async move { Ok(offer) })
    }
}

struct Stage {
    engine: Engine,
    told: Receiver<Event>,
    last: Mutex<Report>,
    failed: AtomicUsize,
    _dir: tempfile::TempDir,
}

impl Stage {
    fn new(server: &Server) -> Self {
        Self::with(server, Silent::start)
    }

    fn with(server: &Server, output: impl FnOnce(Feed) -> Box<dyn Output>) -> Self {
        Self::asking(server, Arc::new(Nobody), output)
    }

    fn asking(server: &Server, source: Arc<dyn Source>, output: impl FnOnce(Feed) -> Box<dyn Output>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hosted = Hosted {
            offers: Arc::new(Maker { url: server.url.clone() }),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            cache: cache(&dir),
            tuning: quick(),
        };
        let slot = Arc::new(OnceLock::<gravify_engine::engine::Waker>::new());
        let owner = slot.clone();
        let wake = move || {
            if let Some(w) = slot.get() {
                w.wake();
            }
        };
        let tokio = tokio::runtime::Handle::current();
        let output = |feed| (output(feed), None);
        let shelves: Vec<Arc<dyn Shelf>> = vec![Arc::new(LocalFiles::default()), Arc::new(hosted)];
        let deck = OwnDeck::new(shelves, tokio.clone(), 0.5, Silent::RATE, output, wake).unwrap();
        let (tx, told) = channel();
        let deck = move |waker| {
            let _ = owner.set(waker);
            deck
        };
        let tell = move |event| {
            let _ = tx.send(event);
        };
        let engine = Engine::start(source, tokio, deck, None, tell).unwrap();
        Self { engine, told, last: Mutex::default(), failed: AtomicUsize::new(0), _dir: dir }
    }

    fn play(&self, ids: &[&str]) {
        self.play_all(ids.iter().map(|id| Uri::episode(id)).collect());
    }

    fn play_all(&self, items: Arc<[Uri]>) {
        self.engine.command(Command::PlayItems { context: None, items, start: 0, shuffle: None });
    }

    fn until(&self, what: &str, is: impl Fn(&str, &Report) -> bool) -> Report {
        let began = Instant::now();
        let mut last = self.last.lock().unwrap();
        loop {
            let id = last.playing.as_ref().map(|p| p.item.uri().id().to_owned()).unwrap_or_default();
            if is(&id, &last) {
                return last.clone();
            }
            let left = Duration::from_secs(30).checked_sub(began.elapsed());
            match left.and_then(|left| self.told.recv_timeout(left).ok()) {
                Some(Event::Player(report)) => *last = *report,
                Some(Event::PlayerFailed) => {
                    self.failed.fetch_add(1, Ordering::SeqCst);
                }
                Some(_) => {}
                None => panic!("never: {what}, but {id} {last:?}"),
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_generated_song_plays_through_the_silent_output() {
    let server = Server::start(data("sweep.ogg"), |_, _| Reply::Range).await;
    let s = Stage::new(&server);
    s.play(&["a", "b"]);
    let first = s.until("a plays", |id, r| id == "a" && r.is_playing && !r.is_buffering);
    assert_eq!((first.duration_ms.abs_diff(LENGTH_MS) <= 1, first.speed, first.volume), (true, 1.0, Some(0.5)));

    // To the last second, and then on to the next song without a word from the engine.
    s.engine.command(Command::SeekTo(LENGTH_MS - 1000));
    s.until("the jump", |id, r| id == "a" && r.position_ms >= LENGTH_MS - 1000);
    let began = Instant::now();
    let next = s.until("b plays", |id, r| id == "b" && r.is_playing && !r.is_buffering);
    assert!(next.position_ms < 500 && !next.is_buffering, "{next:?}");
    assert!(began.elapsed() > Duration::from_millis(700), "a was heard to its end");

    s.engine.command(Command::Pause);
    let paused = s.until("the pause", |_, r| !r.is_playing);
    std::thread::sleep(Duration::from_millis(200));
    s.engine.command(Command::Resume);
    let on = s.until("it goes on", |_, r| r.is_playing);
    assert!(on.position_ms - paused.position_ms < 150, "{} {}", on.position_ms, paused.position_ms);

    // Nothing comes after b: back to the start, paused.
    s.engine.command(Command::SeekTo(LENGTH_MS - 500));
    let end = s.until("the end", |id, r| id == "a" && !r.is_playing && !r.is_buffering);
    assert_eq!((end.position_ms, s.failed.load(Ordering::SeqCst)), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_of_the_service_fails_and_nothing_is_loaded() {
    let server = Server::start(data("sweep.mp3"), |_, _| Reply::Range).await;
    let s = Stage::new(&server);
    s.play_all([Uri::track("a"), Uri::track("b")].into());
    s.until("both fail", |id, r| id == "a" && !r.is_playing && !r.is_buffering);
    assert_eq!((server.count(), s.failed.load(Ordering::SeqCst)), (0, 1), "it was told once");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_with_nothing_to_load_is_passed_over() {
    let server = Server::start(data("sweep.mp3"), |_, _| Reply::Range).await;
    let s = Stage::new(&server);
    s.play(&["bad", "b"]);
    s.until("b plays", |id, r| id == "b" && r.is_playing && !r.is_buffering);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_plays_faster() {
    let server = Server::start(data("sweep.mp3"), |_, _| Reply::Range).await;
    let mut out = None;
    let s = Stage::with(&server, |feed| {
        let (manual, output) = Manual::start(feed);
        out = Some(manual);
        output
    });
    let out = out.unwrap();
    // Hears this many frames, however long the decoder takes for them.
    let hear = |frames: usize| {
        let (mut left, began) = (frames, Instant::now());
        while left > 0 {
            let n = left.min(500).min(out.waiting());
            out.take(&mut vec![0.0; n * 2]);
            left -= n;
            assert!(began.elapsed() < Duration::from_secs(30), "{left} of {frames} frames did not come");
            // A decoder that never gets ahead of the output has no time for a command.
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    s.play(&["a"]);
    s.until("it plays", |_, r| r.is_playing && !r.is_buffering);
    s.engine.command(Command::SetSpeed(2.0));
    s.until("it is faster", |_, r| r.speed == 2.0);
    // What was made before the change may be heard first. That is no more than the ring holds.
    hear(70_000);
    // The output follows a command a moment later. Nothing is taken from it meanwhile, so nothing is counted.
    let settle = || std::thread::sleep(Duration::from_millis(300));
    s.engine.command(Command::Pause);
    let first = s.until("the first pause", |_, r| !r.is_playing);
    settle();
    s.engine.command(Command::Resume);
    s.until("it goes on", |_, r| r.is_playing);
    settle();
    hear(Silent::RATE as usize * 2);
    s.engine.command(Command::Pause);
    let last = s.until("the second pause", |_, r| !r.is_playing);
    let heard = last.position_ms - first.position_ms;
    assert!((3900..4100).contains(&heard), "{heard} ms in two seconds");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_on_this_pc_plays_when_the_settings_allow_it() {
    let server = Server::start(Vec::new(), |_, _| Reply::Status(404)).await;
    let s = Stage::new(&server);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Sweep.flac"), data("sweep.flac")).unwrap();
    let song: Uri = "spotify:local:::Sweep:17".parse().unwrap();
    s.play_all([song.clone()].into());
    s.until("it fails", |id, r| !id.is_empty() && !r.is_playing && !r.is_buffering);
    // It is looked for once more, to stand there paused. Who plays it meanwhile gets the answer to that.
    std::thread::sleep(Duration::from_millis(300));
    let folders = Some(vec![dir.path().to_string_lossy().into_owned()]);
    let playback = Playback { local_folders: folders, full_volume: true, ..Playback::default() };
    s.engine.options(Options { playback, ..Options::default() });
    s.play_all([song].into());
    let r = s.until("it plays", |_, r| r.is_playing && !r.is_buffering);
    assert_eq!((r.duration_ms.abs_diff(LENGTH_MS) <= 1, server.count()), (true, 0));
    assert_eq!(r.volume, Some(1.0), "as loud as it gets");
    s.engine.command(Command::SetVolume(0.3));
    s.engine.options(Options::default());
    s.until("the volume can be changed again", |_, r| r.volume == Some(0.3));
}

#[tokio::test(flavor = "multi_thread")]
async fn key_and_tempo_changes_a_local_song_speed_and_returns_to_normal_when_disabled() {
    use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
    let server = Server::start(Vec::new(), |_, _| Reply::Status(404)).await;
    let s = Stage::new(&server);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Sweep.flac"), data("sweep.flac")).unwrap();
    let song: Uri = "spotify:local:::Sweep:17".parse().unwrap();
    let folders = Some(vec![dir.path().to_string_lossy().into_owned()]);
    s.engine.options(Options {
        playback: Playback { local_folders: folders, ..Playback::default() },
        ..Options::default()
    });
    s.play_all([song.clone()].into());
    s.until("it plays", |_, r| r.is_playing && !r.is_buffering);

    let mut store = KeyTempoStore::default();
    store.set_song(song.as_str(), KeyTempoSetting { semitones: 3, cents: 0, tempo: 1.5, vinyl: false });
    s.engine.key_tempo(true, store.clone());
    let fast = s.until("tempo updated", |_, r| (r.speed - 1.5).abs() < 0.01);
    assert!((fast.speed - 1.5).abs() < 0.01);

    // Disabling the extension restores 1.0x speed immediately.
    s.engine.key_tempo(false, store);
    let back = s.until("back to 1x", |_, r| (r.speed - 1.0).abs() < 0.01);
    assert!((back.speed - 1.0).abs() < 0.01);
}

/// The time to ask again comes also while nothing plays and nobody does anything.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_did_not_come_is_asked_for_again_while_nothing_plays() {
    let server = Server::start(Vec::new(), |_, _| Reply::Status(404)).await;
    let asked = Arc::new(AtomicUsize::new(0));
    let s = Stage::asking(&server, Arc::new(Speechless(asked.clone())), Silent::start);
    let began = Instant::now();
    // It cannot be loaded, so it stands there paused.
    s.play_all([Uri::track("a")].into());
    s.until("it stands there", |id, r| id == "a" && !r.is_playing && !r.is_buffering);
    while asked.load(Ordering::SeqCst) < 2 {
        assert!(began.elapsed() < Duration::from_secs(12), "asked {} times", asked.load(Ordering::SeqCst));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(began.elapsed() > Duration::from_secs(4), "it waits first");
}
