//! Answers that are strange and still possible, in every page, while somebody does this and that: names of accents,
//! emoji or nothing, empty and repeated lists, lengths of zero, missing pictures, huge numbers, and windows of every
//! size. Nothing may end the program. The seeds are fixed. `GRAVIFY_STRANGE=200..900` tries those instead, and with
//! `GRAVIFY_STRANGE_DRAW=1` every frame is drawn as well, which takes much longer.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{AccountProfile, PlaylistItemContent};
use gravify_state::settings::Language;
use gravify_state::{Action, Answer, Event, Location, PlayingKind, Report, RightPanel, Setting};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PAGES: [&str; 58] = [
    "/",
    "/home?facet=watch",
    "/home?facet=podcasts-following-chip",
    "/home?facet=explicit-episodes",
    "/search",
    "/search/recent",
    "/search/İstanbul",
    "/search/e\u{301}/tracks",
    "/search/film first",
    "/search/o/artists",
    "/search/o/podcasts",
    "/search/o/users",
    "/section/abc",
    "/genre/abc",
    "/track/abc",
    "/track/solo",
    "/album/abc",
    "/album/double",
    "/album/upcoming",
    "/prerelease/abc",
    "/artist/abc",
    "/artist/pick-release",
    "/artist/abc/discography/all",
    "/artist/abc/related",
    "/artist/abc/concerts",
    "/artist/abc/saved",
    "/artist/abc/saved-releases",
    "/artist/abc/related-videos",
    "/playlist/abc",
    "/playlist/small",
    "/playlist/mixed",
    "/playlist/collab",
    "/playlist/row-audit",
    "/playlist/local-songs",
    "/show/abc",
    "/show/book",
    "/show/coming",
    "/episode/abc",
    "/episode/links",
    "/author/writer",
    "/author/writer/bibliography",
    "/user/mira",
    "/user/other/playlists",
    "/user/other/followers",
    "/collection/tracks",
    "/collection/your-episodes",
    "/collection/local-files",
    "/recents",
    "/lyrics",
    "/content-feed",
    "/concerts",
    "/concert/abc",
    "/top/tracks",
    "/top/artists",
    "/preferences",
    "/themes",
    "/listening-numbers",
    "/nowhere/é",
];

const KEYS: [&str; 24] = [
    "Enter",
    "Space",
    "Escape",
    "Tab",
    "shift+Tab",
    "Up",
    "Down",
    "Left",
    "Right",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Backspace",
    "Delete",
    "ctrl+a",
    "ctrl+c",
    "ctrl+x",
    "ctrl+z",
    "ctrl+f",
    "ctrl+k",
    "ctrl+Left",
    "ctrl+shift+Right",
    "shift+Down",
];

/// The same numbers for the same seed.
#[derive(Clone)]
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }

    fn of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())].clone()
    }

    fn words(&mut self) -> String {
        let long = ["W", "é", "e\u{301}", "👨‍👩‍👧‍👦", "ا", "a b ", "\u{200b}"][self.below(7)];
        match self.below(26) {
            0 => String::new(),
            1 => " ".into(),
            2 => "\u{301}".into(),
            3 => "\u{301}e\u{301}\u{323}".into(),
            4 => "👨‍👩‍👧‍👦🏳️‍🌈🇫🇷".into(),
            5 => "أغنية الصباح (Live) 2024 عربي".into(),
            6 => "\u{202e}abc\u{202c} def".into(),
            7 => "\u{2068}ש\u{2069}\u{200f}".into(),
            8 => "a\n\nb\r\nc\n".into(),
            9 => "\n".into(),
            10 => "İSTANBUL ẞ ﬁ Å ǅ".into(),
            11 => "\0\u{7}\u{fffd}".into(),
            12 => "L'été déjà passé, où étions‐nous ?".into(),
            13 => "<a href=\"spotify:artist:é\">é</a> &amp; &#233; <b>".into(),
            14 => "https://exämple.org/é?ü=%C3 www.é.fr 12:34 0:00 99:99:99".into(),
            15 => "#é".into(),
            16 => "#GGGGGG".into(),
            17 => "2026-02-31".into(),
            18 => "2026-1".into(),
            19 => "0000-00-00T99:99:99Z".into(),
            20 => "é026-é1-é1T10:00:00Z".into(),
            21 => "한국어 夜に駆ける ไทยนี้รักสงบ नमस्ते".into(),
            22 => "-1".into(),
            23 => "99999999999999999999".into(),
            24 => long.repeat(40),
            _ => long.repeat(700),
        }
    }

    fn number(&mut self) -> Value {
        self.of(&[
            json!(0),
            json!(1),
            json!(2),
            json!(59),
            json!(999),
            json!(1000),
            json!(59_999),
            json!(1_000_000),
            json!(u32::MAX),
            json!(1u64 << 53),
            json!(u64::MAX),
            json!(-1),
            json!(-1_000_000_000_000i64),
            json!(0.0),
            json!(-0.5),
            json!(1e-30),
            json!(1e30),
        ])
    }

    fn uri(&mut self, old: &str) -> String {
        let id = old.rsplit(':').next().unwrap_or_default();
        match self.below(6) {
            0 => "spotify:track:one".into(),
            1 => "spotify:local:::é:0".into(),
            2 => format!("spotify:album:{id}"),
            3 => format!("spotify:episode:{id}"),
            4 => "spotify:user:é%20".into(),
            _ => "spotify:playlist:one".into(),
        }
    }

    fn change(&mut self, value: &mut Value) {
        *value = match &*value {
            Value::String(old) if old.starts_with("spotify:") => self.uri(old).into(),
            Value::String(_) => self.words().into(),
            Value::Number(_) => self.number(),
            Value::Bool(on) => (!on).into(),
            Value::Null => match self.below(4) {
                0 => self.words().into(),
                1 => self.number(),
                2 => json!([]),
                _ => json!({}),
            },
            Value::Array(all) => match self.below(5) {
                0 => json!([]),
                1 => all.iter().take(1).cloned().collect(),
                2 => all.iter().chain(all).chain(all).cloned().collect(),
                3 => all.iter().rev().cloned().collect(),
                _ => all.iter().take(self.below(all.len() + 1)).cloned().collect(),
            },
            Value::Object(_) => Value::Null,
        };
    }

    /// Changes what has this name, in all places or in some.
    fn walk(&mut self, value: &mut Value, name: &str, all: bool) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    if key == name && (all || self.below(3) == 0) {
                        self.change(value);
                    } else {
                        self.walk(value, name, all);
                    }
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(|row| self.walk(row, name, all)),
            _ => {}
        }
    }

    /// Changes a few fields of `what` wherever they are. What the type does not allow is left alone: it would not have
    /// passed the one who reads the answer.
    fn bend<T: Serialize + DeserializeOwned>(&mut self, what: T) -> T {
        fn names(value: &Value, out: &mut BTreeMap<String, ()>) {
            match value {
                Value::Object(fields) => {
                    for (key, value) in fields {
                        out.insert(key.clone(), ());
                        names(value, out);
                    }
                }
                Value::Array(rows) => rows.iter().take(8).for_each(|row| names(row, out)),
                _ => {}
            }
        }
        let Ok(mut value) = serde_json::to_value(&what) else { return what };
        let mut known = BTreeMap::new();
        names(&value, &mut known);
        let known: Vec<_> = known.into_keys().collect();
        for _ in 0..1 + self.below(5) {
            let mut other = value.clone();
            if known.is_empty() || self.below(40) == 0 {
                self.change(&mut other);
            } else {
                let (name, all) = (self.of(&known), self.below(3) != 0);
                self.walk(&mut other, &name, all);
            }
            if serde_json::from_value::<T>(other.clone()).is_ok() {
                value = other;
            }
        }
        serde_json::from_value(value).unwrap_or(what)
    }

    fn rows<T: Serialize + DeserializeOwned>(&mut self, rows: &mut Vec<T>) {
        *rows = self.bend(std::mem::take(rows));
    }

    fn answer(&mut self, answer: Answer) -> Answer {
        use Answer::*;
        // Most of a page stays as it is, or nothing would be left to press.
        if self.below(4) == 0 {
            return answer;
        }
        match answer {
            Account(x) => {
                let product = self.of(&["free", "premium"]);
                Account(AccountProfile { product: Some(product.into()), ..self.bend(x) })
            }
            Home(x) => Home(self.bend(x)),
            HomeSection(x) => HomeSection(self.bend(x)),
            HomePreviews(x) => HomePreviews(self.bend(x)),
            Browse(x) => Browse(self.bend(x)),
            BrowsePage(x) => BrowsePage(self.bend(x)),
            Suggestions(x) => Suggestions(self.bend(x)),
            RecentSearches(x) => RecentSearches(self.bend(x)),
            Search(x) => Search(self.bend(x)),
            Track(x) => Track(self.bend(x)),
            Album(x) => Album(self.bend(x)),
            AlbumPage(mut x) => {
                x.album = self.bend(x.album);
                x.artist_image = self.bend(x.artist_image);
                self.rows(&mut x.versions);
                self.rows(&mut x.more);
                x.release = self.of(&[x.release, None, Some(0.), Some(1e12), Some(-1e12)]);
                AlbumPage(x)
            }
            Artist(x) => Artist(self.bend(x)),
            ArtistDetails(mut x) => {
                x.artist = self.bend(x.artist);
                x.pick = self.bend(x.pick);
                x.rank = self.bend(x.rank);
                for evening in &mut x.concerts {
                    if self.below(3) == 0 {
                        (evening.date, evening.time) = (self.words().into(), self.words().into());
                    }
                }
                for cards in [&mut x.saved_releases, &mut x.playlists, &mut x.discovered, &mut x.videos] {
                    self.rows(cards);
                }
                self.rows(&mut x.saved_tracks);
                ArtistDetails(x)
            }
            ArtistSaved(mut x) => {
                x.tracks = self.bend(x.tracks);
                self.rows(&mut x.releases);
                ArtistSaved(x)
            }
            Discography(x) => Discography(self.bend(x)),
            Cards(x) => Cards(self.bend(x)),
            Playlist(x) => Playlist(self.bend(x)),
            Tracks(x) => Tracks(self.bend(x)),
            Collection(x) => Collection(self.bend(x)),
            Releases(mut all) => {
                for one in &mut all {
                    if self.below(4) == 0 {
                        one.card = self.bend(std::mem::take(&mut one.card));
                        self.rows(&mut one.details);
                        self.rows(&mut one.creators);
                        one.description = self.words().into();
                    }
                }
                Releases(all)
            }
            Author(mut x) => {
                x.person = self.bend(x.person);
                x.about = self.words().into();
                for book in &mut x.books {
                    book.title = self.words().into();
                    self.rows(&mut book.authors);
                    book.release_date = Some(self.words().into());
                    book.duration_ms = self.bend(book.duration_ms);
                    book.rating = self.of(&[None, Some(0.), Some(-3.), Some(1e9)]);
                }
                Author(x)
            }
            LikedLength(x) => LikedLength(self.bend(x)),
            Library(x) => Library(self.bend(x)),
            Destinations(mut x) => {
                for row in &mut x.rows {
                    row.name = self.words().into();
                    row.songs = self.bend(row.songs);
                }
                x.total = self.of(&[x.total, 0, 1, 1_000_000]);
                Destinations(x)
            }
            Profile(x) => Profile(self.bend(x)),
            ProfilePrivacy(x) => ProfilePrivacy(x),
            People(x) => People(self.bend(x)),
            Playlists(x) => Playlists(self.bend(x)),
            TopContent(x) => TopContent(self.bend(x)),
            Show(x) => Show(self.bend(x)),
            ShowEpisodes(x) => ShowEpisodes(self.bend(x)),
            Audiobook(x) => Audiobook(self.bend(x)),
            BookDetails(mut x) => {
                x.sample = self.bend(x.sample);
                x.duration_ms = self.bend(x.duration_ms);
                x.position_ms = self.bend(x.position_ms);
                x.release_date = self.bend(x.release_date);
                BookDetails(x)
            }
            Episode(x) => Episode(self.bend(x)),
            EpisodeSections(mut x) => {
                for passage in x.transcript.iter_mut().chain(&mut x.chapters) {
                    if self.below(5) == 0 {
                        passage.text = self.words().into();
                        passage.start_ms = self.of(&[None, Some(0), Some(u64::MAX), Some(5)]);
                    }
                }
                EpisodeSections(x)
            }
            FriendActivity(mut all) => {
                for one in &mut all {
                    one.user = self.bend(std::mem::take(&mut one.user));
                    one.track = self.bend(std::mem::take(&mut one.track));
                    one.age_ms = self.bend(one.age_ms);
                }
                FriendActivity(all)
            }
            NowPlaying(mut x) => {
                self.rows(&mut x.related_videos);
                x.audio_quality = Some(self.words().into());
                x.advertiser_subtitle = Some(self.words().into());
                NowPlaying(x)
            }
            Shape(_) => Shape(match self.below(4) {
                0 => None,
                1 => Some([].into()),
                2 => Some([255].into()),
                _ => Some(vec![0; 3].into()),
            }),
            WatchFeed(x) => WatchFeed(self.bend(x)),
            Lyrics(x) => Lyrics(self.bend(x)),
            Credits(x) => Credits(self.bend(x)),
            TrackDetails(x) => TrackDetails(self.bend(x)),
            TrackAudio(mut all) => {
                for (_, audio) in &mut all {
                    *audio = self.bend(std::mem::take(audio));
                }
                TrackAudio(all)
            }
            TrackWaveforms(mut all) => {
                for (_, form) in &mut all {
                    *form = self.bend(std::mem::take(form));
                }
                TrackWaveforms(all)
            }
            Mix(mut x) => {
                x.mix = self.bend(x.mix);
                for (_, _, mix) in &mut x.items {
                    *mix = self.bend(std::mem::take(mix));
                }
                Mix(x)
            }
            other => other,
        }
    }

    fn report(&mut self, old: &Report) -> Report {
        let mut report = old.clone();
        if let Some(playing) = &mut report.playing {
            let playing = Arc::make_mut(playing);
            playing.item = self.bend::<PlaylistItemContent>(playing.item.clone());
            playing.uid = self.words().into();
            playing.kind = self.of(&[PlayingKind::Audio, PlayingKind::Audio, PlayingKind::Video, PlayingKind::Ad]);
        }
        report.duration_ms = self.of(&[old.duration_ms, 0, 1, u64::MAX, 200_000]);
        report.position_ms = self.of(&[old.position_ms, 0, 10, u64::MAX, 10_000_000]);
        report.speed = self.of(&[1., 0., 3.5, -1., 1e-20, 1e20]);
        report.volume = self.of(&[None, Some(0.), Some(1.), Some(7.), Some(-1.)]);
        report.is_playing = self.below(4) != 0;
        report.is_buffering = self.below(4) == 0;
        report
    }
}

/// What somebody does next.
fn something(dice: &mut Dice, lab: &mut Lab, playing: &Report) {
    let names = lab.names();
    let any = |dice: &mut Dice| match names.len() {
        0 => Target::At(5., 5.),
        n if dice.below(5) > 0 => Target::Name(names[dice.below(n)].clone()),
        _ => Target::At(dice.below(1500) as f32, dice.below(900) as f32),
    };
    let step = match dice.below(27) {
        0..=5 => Step::Click(any(dice)),
        6 => Step::DoubleClick(any(dice)),
        7 | 8 => Step::RightClick(any(dice)),
        9 => Step::Hover(any(dice)),
        10 => Step::Drag(any(dice), any(dice)),
        11 => Step::ModifiedClick(dice.of(&["ctrl", "shift"]).into(), any(dice)),
        12 | 13 => Step::Wheel(dice.of(&[1., 5., -3., 60., -200.])),
        14 | 15 => Step::Key(dice.of(&KEYS).into()),
        16 => Step::Type(dice.words()),
        17 => Step::Paste(dice.words()),
        18 => Step::Compose(dice.words()),
        19 => {
            let (w, h) = (dice.of(&[1, 90, 320, 800, 1440, 3840, 8000]), dice.of(&[1, 60, 200, 600, 900, 2160, 6000]));
            // No card draws more than 16384 pixels side by side.
            if draws() {
                Step::Resize(w.min(3840), h.min(2160))
            } else {
                Step::Resize(w, h)
            }
        }
        20 => Step::CtrlWheel(dice.of(&[1., -1., 12., -12.])),
        21 => dice.of(&[Step::Back, Step::Forward, Step::MiddleUp, Step::Release, Step::Focus(false)]),
        22 => Step::Panels(dice.of(&[0, 72, 280, 3000]), dice.of(&[0, 280, 5000])),
        23 => Step::Wait(dice.of(&[20, 400, 2500])),
        24 => {
            lab.event(Event::Player(Box::new(dice.report(playing))));
            return;
        }
        25 => {
            lab.act(Action::Go(Location::parse(dice.of(&PAGES)).unwrap()));
            Step::Wait(200)
        }
        _ => {
            lab.cinema();
            Step::Wait(300)
        }
    };
    if traces() {
        eprintln!("  {} {step:?}", lab.app().page());
    }
    let began = Instant::now();
    // What is not on screen any more cannot be pressed.
    let _ = lab.step(&step);
    if traces() && began.elapsed().as_secs() > 1 {
        eprintln!("  that took {:?}", began.elapsed());
    }
}

/// A seed takes some seconds, and on a busy computer without a graphics card many times that.
const LONGEST: Duration = Duration::from_secs(300);

fn traces() -> bool {
    std::env::var_os("GRAVIFY_STRANGE_TRACE").is_some()
}

fn draws() -> bool {
    std::env::var_os("GRAVIFY_STRANGE_DRAW").is_some()
}

fn run(seed: u64) {
    let mut dice = Dice(seed);
    let right =
        dice.of(&[None, Some(RightPanel::NowPlaying), Some(RightPanel::Queue), Some(RightPanel::FriendActivity)]);
    let scale = dice.of(&[1., 1., 1.25, 1.5, 3.]);
    let mut setup = Setup { right, scale, ..Setup::default() };
    if seed % 8 == 3 {
        let what = dice.of(&["", "/empty", "/remote", "/ad", "/episode", "/video", "/lyrics", "/queue", "/rtl"]);
        setup.page = format!("/miniplayer{what}");
        (setup.width, setup.height) = (dice.of(&[240, 300, 500]), dice.of(&[52, 120, 300, 600]));
    }
    let mut lab = Lab::new(&setup).unwrap();
    if !draws() {
        lab.without_pictures();
    }
    let language =
        dice.of(&[Language::French, Language::French, Language::Turkish, Language::Japanese, Language::English]);
    lab.act(Action::Set(Setting::Language(language.code().into())));
    let playing = gravify_lab::fake::playing();
    let mut other = Dice(seed ^ 0xABCD);
    lab.bend_answers(Box::new(move |answer| other.answer(answer)));
    lab.event(Event::Player(Box::new(dice.report(&playing))));
    let mut queue = gravify_lab::fake::queue(0, 12, 30);
    let bent = queue.upcoming.iter().cloned().map(|mut row| {
        row.item = dice.bend(row.item);
        row.uid = dice.of(&[row.uid.clone(), "same".into()]);
        row
    });
    queue.upcoming = bent.collect();
    lab.event(Event::Queue(queue));
    let first = PAGES[seed as usize % PAGES.len()];
    lab.act(Action::Go(Location::parse(first).unwrap()));
    lab.wait(300);
    for _ in 0..30 {
        something(&mut dice, &mut lab, &playing);
    }
}

thread_local! {
    static SAID: RefCell<String> = const { RefCell::new(String::new()) };
}

#[test]
fn nothing_strange_ends_the_program() {
    let seeds = std::env::var("GRAVIFY_STRANGE").ok();
    let (from, to) = seeds.as_deref().and_then(|s| s.split_once("..")).unwrap_or(("0", "112"));
    let next = Mutex::new(from.parse::<u64>().unwrap()..to.parse().unwrap());
    let found: Mutex<BTreeMap<String, Vec<u64>>> = Mutex::default();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let words = info.payload_as_str().unwrap_or("?").chars().take(160).collect::<String>();
        let trace = std::env::var_os("GRAVIFY_STRANGE_TRACE").map(|_| std::backtrace::Backtrace::force_capture());
        SAID.set(format!("{at}: {words}{}", trace.map_or_else(String::new, |t| format!("\n{t}"))));
    }));
    let under_way: Mutex<BTreeMap<u64, Instant>> = Mutex::default();
    let working = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 4).clamp(1, 4);
    std::thread::scope(|all| {
        for _ in 0..workers {
            let work = || loop {
                let Some(seed) = next.lock().unwrap().next() else {
                    working.fetch_sub(1, Ordering::Relaxed);
                    return;
                };
                let began = Instant::now();
                under_way.lock().unwrap().insert(seed, began);
                let ended = catch_unwind(AssertUnwindSafe(|| run(seed))).is_err();
                under_way.lock().unwrap().remove(&seed);
                if traces() {
                    eprintln!("seed {seed}: {:?}", began.elapsed());
                }
                if ended {
                    found.lock().unwrap().entry(SAID.take()).or_default().push(seed);
                }
            };
            working.fetch_add(1, Ordering::Relaxed);
            std::thread::Builder::new().stack_size(8 << 20).spawn_scoped(all, work).unwrap();
        }
        // A window that stops is as bad as one that is gone, and would hold up everybody who waits for this test.
        while working.load(Ordering::Relaxed) > 0 {
            std::thread::sleep(Duration::from_millis(50));
            let now = under_way.lock().unwrap();
            if let Some((seed, _)) = now.iter().find(|(_, began)| began.elapsed() > LONGEST) {
                // Past the capture of the test, which is lost with the process.
                let _ = writeln!(std::io::stderr(), "seed {seed} does not end. GRAVIFY_STRANGE_TRACE=1 tells more.");
                std::process::exit(1);
            }
        }
    });
    std::panic::set_hook(before);
    let found = found.into_inner().unwrap();
    let text: Vec<_> = found.iter().map(|(what, seeds)| format!("{what}\n  seeds {seeds:?}")).collect();
    assert!(found.is_empty(), "{} faults\n{}", found.len(), text.join("\n"));
}
