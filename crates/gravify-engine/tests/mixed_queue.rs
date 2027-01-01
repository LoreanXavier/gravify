//! What somebody does while one song of a mixed playlist goes over into the next: the engine with our own deck, on the
//! silent clock. What is shown has to be right each time. Everything here is invented.

#[path = "../../gravify-audio/tests/common/mod.rs"]
#[allow(clippy::all)]
mod common;

use gravify_audio::stream::{Later, Notify};
use gravify_audio::{Reader, Silent};
use gravify_engine::engine::{Answer, Waker};
use gravify_engine::own::{OwnDeck, Shelf, ShelfOpen};
use gravify_engine::{Engine, Songs, Source};
use gravify_model::{PlaylistItemContent, TransitionOverlap, TransitionRecipe, Uri};
use gravify_state::{Command, Event, Shuffle};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Each song has 6 s. The next one comes in after 2.5 s, from its first second on, and both are heard for 1.5 s.
const SONG: u64 = 6000;
const LEAVE: u64 = 2500;
const ENTER: u64 = 1000;
const LENGTH: u64 = 1500;

struct Lists;

impl Source for Lists {
    fn resolve(&self, uri: Uri) -> Answer<Songs> {
        let mixed = uri == Uri::playlist("mix");
        let ids: &[&str] = if mixed { &["one", "two", "three"] } else { &["other"] };
        let songs: Vec<_> = ids.iter().map(|id| (Uri::track(id), Some(format!("u-{id}").into()))).collect();
        let pairs = songs.windows(2).map(|w| {
            let (a, b) = (w[0].0.clone(), w[1].0.clone());
            let overlap = TransitionOverlap {
                track_a_uri: a.as_str().into(),
                track_b_uri: b.as_str().into(),
                start_a_ms: LEAVE as i32,
                start_b_ms: ENTER as i32,
                duration_ms: LENGTH as i32,
                ..TransitionOverlap::default()
            };
            ((a, b), TransitionRecipe { overlap: Some(overlap), ..TransitionRecipe::default() })
        });
        let transitions = pairs.collect();
        Box::pin(async move { Some(Songs { songs, mixed, transitions, ..Songs::default() }) })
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

/// Every song is the same quiet file.
struct Quiet(Arc<[u8]>);

impl Quiet {
    fn new() -> Self {
        Self(common::wav(44_100, &vec![0; SONG as usize * 441 / 10 * 2]).into())
    }
}

impl Shelf for Quiet {
    fn open(&self, _: &Uri, _: Notify, _: Option<&gravify_api::Offer>) -> Option<Later<ShelfOpen>> {
        let reader = Reader::memory(self.0.clone());
        Some(Box::pin(async { ShelfOpen::Found(reader.into()) }))
    }
}

/// When it was told, which song, its position and whether it plays.
type Told = (Instant, String, u64, bool);

struct Stage {
    engine: Option<Engine>,
    told: Arc<Mutex<Vec<Told>>>,
}

impl Stage {
    fn new() -> Self {
        let told = Arc::new(Mutex::new(Vec::new()));
        let sink = told.clone();
        let tokio = tokio::runtime::Handle::current();
        let handle = tokio.clone();
        let deck = move |waker: Waker| {
            let output = |feed| (Silent::start(feed), None);
            let wake = move || waker.wake();
            OwnDeck::new(vec![Arc::new(Quiet::new())], handle, 1.0, Silent::RATE, output, wake).unwrap()
        };
        let tell = move |event| {
            if let Event::Player(r) = event {
                let song = r.playing.as_ref().map_or("", |p| &p.uid[..]).trim_start_matches("u-").to_owned();
                sink.lock().unwrap().push((Instant::now(), song, r.position_ms, r.is_playing && !r.is_buffering));
            }
        };
        let engine = Engine::start(Arc::new(Lists), tokio, deck, None, tell).unwrap();
        let s = Self { engine: Some(engine), told };
        s.send(Command::PlayContext { uri: Uri::playlist("mix"), start: None, shuffle: Some(Shuffle::Off) });
        s
    }

    fn send(&self, command: Command) {
        self.engine.as_ref().unwrap().command(command);
    }

    fn last(&self) -> Option<Told> {
        self.told.lock().unwrap().last().cloned()
    }

    /// Waits until this song plays, and tells where it is by now.
    async fn shows(&self, song: &str) -> u64 {
        let began = Instant::now();
        loop {
            if let Some((when, _, position, _)) = self.last().filter(|t| t.1 == song && t.3) {
                return position + when.elapsed().as_millis() as u64;
            }
            assert!(began.elapsed() < Duration::from_secs(12), "{song} is not shown: {:?}", self.last());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Waits until this song plays, and tells where it came in. A busy PC that wakes this test late changes nothing here.
    async fn enters(&self, song: &str) -> u64 {
        self.shows(song).await;
        let told = self.told.lock().unwrap();
        told.iter().rev().skip_while(|t| t.1 != song).take_while(|t| t.1 == song && t.3).last().unwrap().2
    }

    /// Waits until both songs are heard.
    async fn overlap(&self) {
        self.shows("one").await;
        near(self.enters("two").await, ENTER);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    /// The songs that were shown, one after the other.
    fn songs(&self) -> Vec<String> {
        let mut all: Vec<String> =
            self.told.lock().unwrap().iter().filter(|t| t.3 && !t.1.is_empty()).map(|t| t.1.clone()).collect();
        all.dedup();
        all
    }

    async fn end(mut self) {
        let engine = self.engine.take();
        tokio::task::spawn_blocking(move || drop(engine)).await.unwrap();
    }
}

fn near(got: u64, want: u64) {
    assert!(got.abs_diff(want) < 350, "at {got} instead of {want}");
}

#[tokio::test(flavor = "multi_thread")]
async fn next_in_the_middle_starts_the_song_after_the_new_one() {
    let s = Stage::new();
    s.overlap().await;
    s.send(Command::Next);
    near(s.enters("three").await, 0);
    assert_eq!(s.songs(), ["one", "two", "three"]);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn previous_in_the_middle_goes_back_and_the_transition_comes_again() {
    let s = Stage::new();
    s.overlap().await;
    s.send(Command::Previous);
    near(s.enters("one").await, 0);
    near(s.enters("two").await, ENTER);
    near(s.enters("three").await, ENTER);
    assert_eq!(s.songs(), ["one", "two", "one", "two", "three"]);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_list_in_the_middle_starts_at_once_and_ends_alone() {
    let s = Stage::new();
    s.overlap().await;
    s.send(Command::PlayContext { uri: Uri::playlist("plain"), start: None, shuffle: None });
    near(s.enters("other").await, 0);
    let began = Instant::now();
    while s.last().is_some_and(|t| t.3) {
        assert!(began.elapsed() < Duration::from_secs(10), "it never ends");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    near(began.elapsed().as_millis() as u64, SONG);
    assert_eq!(s.songs(), ["one", "two", "other"]);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shuffle_in_the_middle_leaves_the_song_where_it_is() {
    let s = Stage::new();
    s.overlap().await;
    s.send(Command::SetShuffle(Shuffle::On));
    tokio::time::sleep(Duration::from_millis(500)).await;
    near(s.shows("two").await, ENTER + 1000);
    assert_eq!(s.songs(), ["one", "two"]);
    s.end().await;
}

/// The transition belongs to the pair, so a song that is queued before it comes in as usual.
#[tokio::test(flavor = "multi_thread")]
async fn a_queued_song_takes_the_place_of_the_transition() {
    let s = Stage::new();
    s.shows("one").await;
    let began = Instant::now();
    tokio::time::sleep(Duration::from_millis(1000)).await;
    s.send(Command::AddToQueue([Uri::track("queued")].into()));
    while s.songs().len() < 2 {
        assert!(began.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    near(began.elapsed().as_millis() as u64, SONG);
    near(s.last().unwrap().2, 0);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_song_that_is_taken_out_again_gives_the_transition_back() {
    let s = Stage::new();
    s.shows("one").await;
    s.send(Command::AddToQueue([Uri::track("queued")].into()));
    tokio::time::sleep(Duration::from_millis(700)).await;
    s.send(Command::ClearQueue);
    near(s.enters("two").await, ENTER);
    assert_eq!(s.songs(), ["one", "two"]);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_song_of_a_mix_ends_once() {
    let s = Stage::new();
    s.overlap().await;
    near(s.enters("three").await, ENTER);
    let began = Instant::now();
    while s.last().is_some_and(|t| t.3) {
        assert!(began.elapsed() < Duration::from_secs(10), "it never ends");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    near(began.elapsed().as_millis() as u64, SONG - ENTER);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(s.songs(), ["one", "two", "three"]);
    s.end().await;
}
