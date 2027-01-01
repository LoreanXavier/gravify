//! Our loader beside the borrowed one, before the same made-up service: what goes over the wire byte by byte, what lies
//! in the folder afterwards, what can be heard and how loud. See `net` for why Windows runs ours alone.

mod borrowed_backend;
mod net;

use borrowed_backend::BorrowedBackend;
use gravify_audio::Loudness;
use gravify_engine::deck::Playback;
use gravify_engine::own::{Shelf, ShelfOpen};
use gravify_engine::service::{Service, ServiceBackend, ServiceConfig};
use gravify_model::Uri;
use gravify_state::settings::{AudioQuality, Settings};
use net::{file_name, id, uri, Answer, Asked, Login, Net, Song, World, ACCOUNT, DEVICE, TLS};
use rustify_core::AudioCache;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, MutexGuard, OnceCell};

const OGG: &[u8] = include_bytes!("../../gravify-audio/tests/data/sweep.ogg");
const FLAC: &[u8] = include_bytes!("../../gravify-audio/tests/data/sweep.flac");
const ROOM: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Ours,
    Borrowed,
}

fn ways() -> &'static [Way] {
    if TLS {
        &[Way::Ours, Way::Borrowed]
    } else {
        &[Way::Ours]
    }
}

/// The borrowed code keeps tokens, pauses and the quality for the whole process.
async fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::const_new(());
    let guard = ONE.lock().await;
    first_requests().await;
    rested().await;
    guard
}

/// A pause that the license wanted holds for the whole process, so also for the next test.
async fn rested() {
    tokio::time::sleep(rustify_core::spclient::license_rest().unwrap_or_default()).await;
}

/// The client token is fetched once in a process, so that has to be looked at before anything else.
async fn first_requests() -> &'static Vec<Vec<Asked>> {
    static FIRST: OnceCell<Vec<Vec<Asked>>> = OnceCell::const_new();
    FIRST
        .get_or_init(|| async {
            #[cfg(target_os = "linux")]
            net::certificate();
            let mut all = Vec::new();
            for way in ways() {
                let stage = Stage::new(*way, OGG, |_| {});
                stage.warm_up();
                until("the client token", || !stage.net.kinds().is_empty() && stage.net.sending() == 0).await;
                stage.warm_up();
                tokio::time::sleep(Duration::from_millis(100)).await;
                all.push(stage.asked());
            }
            all
        })
        .await
}

async fn until(what: &str, is: impl Fn() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(began.elapsed() < Duration::from_secs(60), "never: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

enum Made {
    Ours(Arc<gravify_engine::loader::Loader>),
    Borrowed(Arc<BorrowedBackend>),
}

struct Stage {
    net: Net,
    login: Arc<Login>,
    dir: Arc<tempfile::TempDir>,
    made: Made,
    service: Service,
}

/// What became of a song.
#[derive(Clone, Debug, PartialEq)]
struct Heard {
    /// All of it, or the first words of what went wrong.
    end: Result<&'static str, String>,
    loudness: Option<Loudness>,
    album: Option<Loudness>,
    measure: bool,
}

impl Heard {
    fn whole(&self) -> bool {
        self.end == Ok("whole")
    }

    fn why(&self) -> &str {
        self.end.as_ref().unwrap_err()
    }
}

fn playback(quality: AudioQuality) -> Playback {
    Playback { quality, auto_quality: false, ..Playback::from(&Settings::default()) }
}

impl Stage {
    fn new(way: Way, plain: &[u8], set: impl FnOnce(&mut World)) -> Self {
        Self::at(way, Arc::new(tempfile::tempdir().unwrap()), ROOM, plain, set)
    }

    fn at(way: Way, dir: Arc<tempfile::TempDir>, limit: u64, plain: &[u8], set: impl FnOnce(&mut World)) -> Self {
        Self::within(way, dir.path().join("engine").as_path(), dir.clone(), limit, plain, set)
    }

    fn within(
        way: Way,
        folder: &Path,
        dir: Arc<tempfile::TempDir>,
        limit: u64,
        plain: &[u8],
        set: impl FnOnce(&mut World),
    ) -> Self {
        let net = Net::start(plain.to_vec(), TLS, set);
        net::go_through(net.port, None);
        Self::behind(way, net, folder, dir, limit)
    }

    /// Whatever proxy was chosen before is used.
    fn behind(way: Way, net: Net, folder: &Path, dir: Arc<tempfile::TempDir>, limit: u64) -> Self {
        let login = Arc::<Login>::default();
        let made = match way {
            Way::Ours => Made::Ours(net::our_loader(&login, folder, limit, TLS).into()),
            Way::Borrowed => {
                let session = net::borrowed_session(&login);
                let cache = AudioCache::new(folder, limit);
                Made::Borrowed(BorrowedBackend::new(session, cache, DEVICE.into(), Some(ACCOUNT)).into())
            }
        };
        let backend: Arc<dyn ServiceBackend> = match &made {
            Made::Ours(loader) => loader.clone(),
            Made::Borrowed(backend) => backend.clone(),
        };
        // What it kept in memory goes when the quality changes.
        backend.set_quality(AudioQuality::Low);
        let config = ServiceConfig { long_wait: Duration::from_millis(1500), ..ServiceConfig::default() };
        let service = Service::with_config(backend, config);
        let stage = Self { net, login, dir, made, service };
        stage.quality(AudioQuality::VeryHigh);
        stage
    }

    fn warm_up(&self) {
        let tokio = tokio::runtime::Handle::current();
        match &self.made {
            Made::Ours(loader) => loader.warm_up(&tokio),
            Made::Borrowed(backend) => backend.warm_up(&tokio),
        }
    }

    fn quality(&self, quality: AudioQuality) {
        self.service.apply(&playback(quality));
    }

    async fn play(&self, song: &str) -> Heard {
        self.play_uri(&Uri::track(&id(song))).await
    }

    async fn play_uri(&self, uri: &Uri) -> Heard {
        self.service.chosen(uri);
        let failed = |why: &str| {
            let known = ["track is not available for playback", "service asked to wait", "no audio files available"];
            let mut known = known.into_iter().chain(["authorization failed", "network error", "track load timed out"]);
            // The others have a wording of their own.
            let end = Err(known.find(|k| why.starts_with(k)).unwrap_or("another failure").to_owned());
            Heard { end, loudness: None, album: None, measure: false }
        };
        let media = match self.service.open(uri, Arc::new(|| {}), None).unwrap().await {
            ShelfOpen::Found(media) => media,
            ShelfOpen::Failed(why) => return failed(&why),
            ShelfOpen::Pass(_) => return failed("passed on"),
        };
        let (mut reader, mut all, mut part) = (media.reader, Vec::new(), vec![0; 100_000]);
        let end = loop {
            match reader.read(&mut part) {
                Ok(0) if all == self.net.plain => break Ok("whole"),
                Ok(0) => break Ok("something else"),
                Ok(n) => all.extend_from_slice(&part[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => tokio::time::sleep(Duration::from_millis(2)).await,
                Err(_) => {
                    assert!(self.net.plain.starts_with(&all), "wrong bytes before the error");
                    break Err("broke off".into());
                }
            }
        };
        until("the end of the load", || self.service.loading() == 0).await;
        Heard { end, loudness: media.loudness, album: media.album_loudness, measure: media.measure }
    }

    /// Without what differs each time, in an order that does not depend on chance.
    fn asked(&self) -> Vec<Asked> {
        let mut all = self.net.asked();
        for one in all.iter_mut().filter(|a| TLS && a.kind.starts_with("license")) {
            // The time in seconds, the last field.
            let at = one.body.len() - 6;
            assert_eq!(one.body[at], 6 << 3, "not where the time was");
            one.body.truncate(at + 1);
        }
        all.sort_by_key(|a| (a.after.clone(), a.kind.clone()));
        all
    }
}

fn folder(dir: &Path) -> BTreeMap<String, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let Ok(all) = std::fs::read_dir(dir) else { return BTreeMap::new() };
    let read = |entry: std::fs::DirEntry| {
        let (name, bytes) = (entry.file_name().into_string().unwrap(), std::fs::read(entry.path()).unwrap());
        let what = if name.starts_with("format-access") {
            let kept: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let mut granted: Vec<_> = kept["granted"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
            granted.sort();
            // To the nearest minute.
            let left = |pair: &serde_json::Value| (pair[0].as_u64(), (pair[1].as_u64().unwrap() - now + 30) / 60);
            let mut refused: Vec<_> = kept["refused"].as_array().unwrap().iter().map(left).collect();
            refused.sort();
            format!("granted {granted:?} refused {refused:?}, {} fields", kept.as_object().unwrap().len())
        } else if bytes == OGG || bytes == FLAC {
            "the song".into()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        (name, what)
    };
    all.map(|e| read(e.unwrap())).collect()
}

struct Seen {
    asked: Vec<Asked>,
    folder: BTreeMap<String, String>,
    heard: Vec<Heard>,
    /// How often the access token was replaced.
    renewed: u32,
}

impl Seen {
    fn kinds(&self) -> Vec<&str> {
        self.asked.iter().map(|a| a.kind.as_str()).collect()
    }

    fn count(&self, kind: &str) -> usize {
        self.asked.iter().filter(|a| a.kind.starts_with(kind)).count()
    }

    fn files(&self) -> Vec<&str> {
        self.folder.keys().map(|k| k.as_str()).filter(|k| !k.starts_with("format-access")).collect()
    }
}

/// Lets each loader do the same and asserts that nobody could tell them apart. What is asked for has to be the same every
/// time. A busy PC can delay one of two requests that leave together until the other one is answered, so a different
/// order only counts when it is there three times.
async fn both(plain: &[u8], set: impl Fn(&mut World), act: impl AsyncFn(&Stage) -> Vec<Heard>) -> Seen {
    each_way(ways(), plain, set, act).await
}

/// Those that can be compared after an answer with this status. Ours asks a second time where the borrowed one gives up.
fn ways_after(status: u16) -> &'static [Way] {
    if net::passes(status) {
        &[Way::Ours]
    } else {
        ways()
    }
}

async fn each_way(
    ways: &[Way],
    plain: &[u8],
    set: impl Fn(&mut World),
    act: impl AsyncFn(&Stage) -> Vec<Heard>,
) -> Seen {
    let mut tries = 0;
    loop {
        tries += 1;
        let mut all = Vec::new();
        for way in ways {
            rested().await;
            let stage = Stage::new(*way, plain, &set);
            let heard = act(&stage).await;
            // Something that comes too late would be missed otherwise.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let folder = folder(&stage.dir.path().join("engine"));
            all.push(Seen { asked: stage.asked(), folder, heard, renewed: stage.login.replaced() });
        }
        if let [ours, theirs] = &all[..] {
            assert_eq!((&ours.heard, ours.renewed), (&theirs.heard, theirs.renewed));
            same(&ours.asked, &theirs.asked);
            assert_eq!(ours.folder, theirs.folder);
            if let Some((one, other)) = ours.asked.iter().zip(&theirs.asked).find(|(one, other)| one != other) {
                assert!(tries < 3, "another order: ours is\n{one:?}\nand not\n{other:?}");
                println!("another order, try {tries}");
                continue;
            }
        }
        return all.swap_remove(0);
    }
}

/// The same requests to the last byte. Their order is looked at in [`both`] alone.
fn same(ours: &[Asked], theirs: &[Asked]) {
    let sorted = |all: &[Asked]| {
        let mut all: Vec<_> = all.iter().map(|a| Asked { after: vec![], ..a.clone() }).collect();
        all.sort();
        all
    };
    let (ours, theirs) = (sorted(ours), sorted(theirs));
    for (one, other) in ours.iter().zip(&theirs) {
        assert!(one == other, "ours is\n{one:?}\nand not\n{other:?}");
    }
    assert_eq!(ours.len(), theirs.len());
}

fn plain_song(formats: &[u32]) -> Song {
    let level = Some((-9.5, -1.25));
    Song { title: "Made up", isrc: "XX0000000001", ms: 200_000, formats: formats.to_vec(), level, ..Song::default() }
}

/// What one song needs, in the order it is asked for.
fn once(song: &str, format: u32) -> Vec<String> {
    let file = file_name(song, format);
    [format!("files {song}"), format!("release {song}")]
        .into_iter()
        .chain([format!("address {file}"), format!("license {file}"), format!("data one {file}")])
        .collect()
}

fn sorted(mut all: Vec<String>) -> Vec<String> {
    all.sort();
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_request_is_for_the_client_token_and_there_is_one() {
    let _alone = alone().await;
    let all = first_requests().await;
    for asked in all {
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(asked[0].kind, "token");
    }
    if let [ours, theirs] = &all[..] {
        same(ours, theirs);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_asks_for_each_thing_once_and_the_next_time_for_nothing() {
    let _alone = alone().await;
    let song = Song { album: Some((-11.0, 0.5)), ..plain_song(&[0, 1, 2]) };
    let seen = both(OGG, |w| w.song("a", song.clone()), async |s| vec![s.play("a").await, s.play("a").await]).await;
    assert_eq!(sorted(seen.asked.iter().map(|a| a.kind.clone()).collect()), sorted(once("a", 2)));
    let level = |integrated, peak| Some(Loudness { integrated, peak });
    for heard in &seen.heard {
        assert!(heard.whole() && !heard.measure);
        assert_eq!((heard.loudness, heard.album), (level(-9.5, -1.25), level(-11.0, 0.5)));
    }
    let name = id("a");
    let names = [format!("{name}.very_high.fmt"), format!("{name}.very_high.ogg"), "loudness.tsv".into()];
    assert_eq!(seen.files(), names);
    assert_eq!((seen.folder[&names[0]].as_str(), seen.folder[&names[1]].as_str()), ("2", "the song"));
}

/// A format that worked before is downloaded while the license is still asked for.
#[tokio::test(flavor = "multi_thread")]
async fn the_second_song_does_not_wait_for_its_license() {
    let _alone = alone().await;
    let set = |w: &mut World| ["a", "b"].iter().for_each(|s| w.song(s, plain_song(&[2])));
    let seen = both(OGG, set, async |s| vec![s.play("a").await, s.play("b").await]).await;
    assert!(seen.heard.iter().all(Heard::whole));
    let before = |song: &str| {
        let data = seen.asked.iter().find(|a| a.kind == format!("data one {}", file_name(song, 2))).unwrap();
        data.after.contains(&format!("license {}", file_name(song, 2)))
    };
    assert_eq!((before("a"), before("b")), (true, false));
}

/// `first` when every format is there, `few` when only the lossless ones and the largest other one are.
async fn takes_the_same_file((quality, first, few): (AudioQuality, u32, u32)) {
    let _alone = alone().await;
    let sets: [(&[u32], _); 4] =
        [(&[22, 16, 2, 1, 0, 8, 10, 11], Some(first)), (&[16, 22, 2], Some(few)), (&[8, 10], None), (&[], None)];
    for (formats, taken) in sets {
        let act = async |s: &Stage| {
            s.quality(quality);
            vec![s.play("a").await]
        };
        let seen = both(OGG, |w| w.song("a", plain_song(formats)), act).await;
        let usable = taken.is_some();
        assert_eq!(seen.heard[0].whole(), usable, "{quality:?} {formats:?} {:?}", seen.heard);
        for kind in ["license", "address", "data"] {
            assert_eq!(seen.count(kind), usize::from(usable), "{quality:?} {formats:?} {:?}", seen.kinds());
        }
        if let Some(taken) = taken {
            assert_eq!(seen.count(&format!("license {}", file_name("a", taken))), 1, "{quality:?} {:?}", seen.kinds());
        }
    }
}

/// Each in a test of its own, so that they can run at the same time in different processes.
macro_rules! each {
    ($run:ident: $($name:ident $with:expr,)*) => {$(
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            $run($with).await;
        }
    )*};
}

each! { takes_the_same_file:
    automatic_quality_takes_the_same_file (AudioQuality::Automatic, 2, 2),
    low_quality_takes_the_same_file (AudioQuality::Low, 0, 2),
    normal_quality_takes_the_same_file (AudioQuality::Normal, 0, 2),
    high_quality_takes_the_same_file (AudioQuality::High, 1, 2),
    very_high_quality_takes_the_same_file (AudioQuality::VeryHigh, 2, 2),
    lossless_quality_takes_the_same_file (AudioQuality::Lossless, 22, 22),
}

#[tokio::test(flavor = "multi_thread")]
async fn another_release_plays_and_is_kept_under_the_name_of_the_song() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        w.song("a", Song { stand_in: Some("b"), level: Some((-5.0, 0.0)), ..plain_song(&[2]) });
        w.song("b", plain_song(&[2]));
        w.song("c", Song { stand_in: Some("d"), ..plain_song(&[2]) });
        w.song("d", Song { isrc: "XX0000000002", ms: 90_000, title: "Another", ..plain_song(&[2]) });
        w.song("e", Song { stand_in: Some("missing"), ..plain_song(&[2]) });
    };
    let act = async |s: &Stage| {
        let mut heard = Vec::new();
        for song in ["a", "a", "b", "c", "e"] {
            heard.push(s.play(song).await);
        }
        heard
    };
    let seen = both(OGG, set, act).await;
    assert!(seen.heard[..3].iter().all(Heard::whole), "{:?}", seen.heard);
    let license = |song: &str| seen.count(&format!("license {}", file_name(song, 2)));
    assert_eq!((license("a"), license("c"), license("d")), (0, 1, 0), "only the same recording may stand in");
    assert_eq!(seen.heard[0].loudness.unwrap().integrated, -9.5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_is_not_there_or_has_no_files_is_not_asked_for_further() {
    let _alone = alone().await;
    let act = async |s: &Stage| vec![s.play("gone").await, s.play("empty").await];
    let seen = both(OGG, |w| w.song("empty", plain_song(&[])), act).await;
    assert!(seen.heard.iter().all(|h| h.why() == "no audio files available"), "{:?}", seen.heard);
    assert_eq!((seen.count("license"), seen.count("address"), seen.files().len()), (0, 0, 0));
}

/// Each status that each kind of answer can have.
async fn a_refusal(kind: &str) {
    let _alone = alone().await;
    for status in [401, 403, 404, 429, 500, 503] {
        let set = |w: &mut World| {
            w.song("a", plain_song(&[2, 1]));
            w.rule(kind, move |_| Some(if status == 429 { Answer::wait(1) } else { Answer::status(status) }));
        };
        let act = async |s: &Stage| vec![s.play("a").await];
        // A download goes on by itself in both of them.
        let ways = if kind == "data" { ways() } else { ways_after(status) };
        let seen = each_way(ways, OGG, set, act).await;
        let heard = &seen.heard[0];
        assert_eq!(heard.whole(), kind == "release a", "{kind} {status}: {heard:?}");
        if status == 429 && kind != "release a" {
            // These two are only asked for when the license is there and the song has begun.
            let begun = matches!(kind, "address" | "data");
            assert_eq!(heard.end, Err(if begun { "broke off" } else { "service asked to wait" }.into()));
            assert_eq!(seen.count(kind), 1, "{kind}");
        }
    }
}

each! { a_refusal:
    a_refusal_of_the_list_of_files_is_met_the_same_way "files a",
    a_refusal_to_name_the_release_is_met_the_same_way "release a",
    a_refusal_of_the_address_is_met_the_same_way "address",
    a_refusal_of_the_license_is_met_the_same_way "license",
    a_refusal_of_the_file_is_met_the_same_way "data",
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_ran_out_is_replaced_once() {
    let _alone = alone().await;
    for kind in ["files a", "release a", "address", "license"] {
        let set = |w: &mut World| {
            w.song("a", plain_song(&[2]));
            // The borrowed license request tries another access token first.
            let times = if TLS && kind == "license" { 2 } else { 1 };
            w.rule(kind, move |n| (n < times).then(|| Answer::status(401)));
        };
        let seen = both(OGG, set, async |s| {
            let heard = s.play("a").await;
            assert_eq!(s.login.replaced(), u32::from(TLS || kind != "license"), "{kind}");
            vec![heard]
        })
        .await;
        assert!(seen.heard[0].whole(), "{kind}");
        let license = kind == "license";
        let expected = (if TLS && license { 3 } else { 2 }, usize::from(license));
        assert_eq!((seen.count(kind), seen.count("token")), expected, "{kind}");
    }
}

/// The address, the license, what the song is and the client token: one that fails for a reason that passes is asked for
/// once more, and the song plays. A second failure is the last word, and so is any other answer.
#[tokio::test(flavor = "multi_thread")]
async fn what_fails_before_the_file_for_a_reason_that_passes_gets_a_second_try() {
    let _alone = alone().await;
    let cut = || Answer { cut: Some(0), ..Answer::ok(vec![0; 9]) };
    let play = async |kind: &'static str, times, answer: fn() -> Answer| {
        let set = move |w: &mut World| {
            w.song("a", plain_song(&[2]));
            if kind == "token" {
                // Otherwise the one from before is still good. The borrowed request tries another access token first.
                w.rule("license", |n| (n < if TLS { 2 } else { 1 }).then(|| Answer::status(401)));
            }
            w.rule(kind, move |n| (n < times).then(answer));
        };
        let act = async |s: &Stage| vec![s.play("a").await];
        let seen = each_way(&[Way::Ours], OGG, set, act).await;
        (seen.heard[0].whole(), seen.count(kind), seen.count("data"))
    };
    for kind in ["files a", "address", "license", "token"] {
        assert_eq!(play(kind, 1, || Answer::status(503)).await, (true, 2, 1), "{kind}");
        assert_eq!(play(kind, 1, cut).await, (true, 2, 1), "{kind}: the connection broke");
        assert_eq!(play(kind, 9, || Answer::status(503)).await.1, 2, "{kind}: twice");
        if kind != "token" {
            assert_eq!(play(kind, 9, || Answer::status(404)).await.1, 1, "{kind}: it says that there is none");
        }
    }
    // The other tests expect that there is a client token, and the same one in both loaders.
    for way in ways() {
        let stage = Stage::new(*way, OGG, |w| {
            w.song("a", plain_song(&[2]));
            w.rule("license", |n| (n < if TLS { 2 } else { 1 }).then(|| Answer::status(401)));
        });
        assert!(stage.play("a").await.whole());
    }
}

/// 403 for one format, then for all of them, and other releases after that.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_format_leads_to_the_next_one_and_then_to_another_release() {
    let _alone = alone().await;
    let no = || Some(Answer::status(403));
    let one = |w: &mut World| {
        ["a", "b"].iter().for_each(|s| w.song(s, plain_song(&[2, 1])));
        w.rule(&format!("license {}", file_name("a", 2)), move |_| no());
    };
    let seen = both(OGG, one, async |s| vec![s.play("a").await, s.play("b").await]).await;
    assert!(seen.heard.iter().all(Heard::whole));
    assert_eq!(seen.count(&format!("license {}", file_name("b", 2))), 0, "refused, so it goes last");
    let access = seen.folder.iter().find(|(name, _)| name.starts_with("format-access")).unwrap().1;
    assert_eq!(access, "granted [1] refused [(Some(2), 60)], 2 fields");

    let all = |w: &mut World| {
        w.song("a", Song { others: vec!["c", "d", "e"], ..plain_song(&[2, 1]) });
        w.song("c", Song { isrc: "XX0000000002", title: "Another", ms: 90_000, ..plain_song(&[2]) });
        w.song("d", plain_song(&[2]));
        w.song("e", plain_song(&[2]));
        w.rule(&format!("license {}", &file_name("a", 2)[..32]), move |_| no());
        w.rule(&format!("license {}", file_name("d", 2)), move |_| no());
    };
    let seen = both(OGG, all, async |s| vec![s.play("a").await]).await;
    assert!(seen.heard[0].whole(), "{:?} {:?}", seen.heard, seen.kinds());
    assert_eq!(seen.count(&format!("license {}", file_name("c", 2))), 0, "not the same recording");
    assert_eq!(seen.count(&format!("license {}", file_name("e", 2))), 1);
    assert_eq!(seen.files()[1], format!("{}.very_high.ogg", id("a")));

    let none = |w: &mut World| {
        w.song("a", plain_song(&[2, 1]));
        w.rule("license", move |_| no());
    };
    let seen = both(OGG, none, async |s| vec![s.play("a").await]).await;
    assert_eq!(seen.heard[0].why(), "track is not available for playback");
}

/// The file of a format that was allowed before is on its way when the license says no.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_after_the_file_was_begun_costs_as_much_as_today() {
    let _alone = alone().await;
    for status in [401, 403, 429, 500] {
        for formats in [&[2][..], &[2, 1]] {
            let set = |w: &mut World| {
                w.song("a", plain_song(formats));
                w.song("b", Song { others: vec!["c"], ..plain_song(formats) });
                w.song("c", plain_song(&[2]));
                // Of a 401 the borrowed request notices only the second one.
                let times = if status != 401 { 99 } else { 1 + usize::from(TLS) };
                let answer =
                    move |n| (n < times).then(|| if status == 429 { Answer::wait(1) } else { Answer::status(status) });
                w.rule(&format!("license {}", &file_name("b", 2)[..32]), answer);
            };
            let act = async |s: &Stage| vec![s.play("a").await, s.play("b").await];
            let seen = each_way(ways_after(status), OGG, set, act).await;
            let (license, address) =
                (format!("license {}", file_name("b", 2)), format!("address {}", file_name("b", 2)));
            let early = seen.asked.iter().any(|a| a.kind == address && !a.after.contains(&license));
            assert!(early, "{status}: it did not begin early");
            assert!(seen.heard[0].whole());
            assert_eq!(seen.heard[1].whole(), [401, 403].contains(&status), "{status} {:?}", seen.heard);
        }
    }
}

/// Without a client token there is no license, so the song fails and nothing more is asked for.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_token_that_does_not_come_ends_the_song() {
    let _alone = alone().await;
    for status in [401, 403, 404, 429, 500] {
        let set = |w: &mut World| {
            w.song("a", plain_song(&[2, 1]));
            w.rule("license", |_| Some(Answer::status(401)));
            w.rule("token", move |_| Some(if status == 429 { Answer::wait(1) } else { Answer::status(status) }));
        };
        // The first time it has one and has to replace it, the second time there is none.
        let act = async |s: &Stage| vec![s.play("a").await, s.play("a").await];
        let seen = each_way(ways_after(status), OGG, set, act).await;
        assert!(seen.heard.iter().all(|h| !h.whole()), "{status}");
        let next = format!("license {}", file_name("a", 1));
        assert_eq!(seen.count(&next), 0, "{status}: it says nothing about the format");
        assert!(seen.files().iter().all(|f| *f == "loudness.tsv"));
        // The other tests expect that there is one.
        for way in ways() {
            assert!(Stage::new(*way, OGG, |w| w.song("a", plain_song(&[2]))).play("a").await.whole());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_license_rests_nobody_is_asked() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        ["a", "b"].iter().for_each(|s| w.song(s, plain_song(&[2])));
        w.rule(&format!("license {}", file_name("a", 2)), |_| Some(Answer::wait(1)));
    };
    let seen = both(OGG, set, async |s| {
        let first = s.play("a").await;
        let asked = s.net.kinds().len();
        let second = s.play("b").await;
        assert_eq!(s.net.kinds().len(), asked, "asked during the pause");
        let rest = s.service.rest().expect("it rests");
        assert!(rest <= Duration::from_secs(1));
        tokio::time::sleep(rest + Duration::from_millis(20)).await;
        vec![first, second, s.play("b").await]
    })
    .await;
    assert_eq!((seen.heard[0].why(), seen.heard[1].why()), ("service asked to wait", "service asked to wait"));
    assert!(seen.heard[2].whole());
}

/// Two items on their way at once: the first one is told to wait before the second one gets to its license. The borrowed
/// loader asks for that one all the same, so ours is looked at alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_is_on_its_way_keeps_the_pause_of_another_one() {
    let _alone = alone().await;
    for quality in [AudioQuality::VeryHigh, AudioQuality::High] {
        rested().await;
        let stage = Stage::new(Way::Ours, OGG, |w| {
            w.song("a", plain_song(&[2, 1]));
            // Files that nobody can play make a list of 80 KB, which takes more than a second.
            w.song("b", plain_song(&[&[2, 1][..], &[8; 3000]].concat()));
            w.rule("license", |_| Some(Answer::wait(4)));
            w.rule("files b", |_| Some(Answer { pace: Duration::from_millis(300), ..Answer::status(206) }));
        });
        let episode = Uri::parse(&format!("spotify:episode:{}", id("b"))).unwrap();
        let told_to_wait = async {
            until("the pause", || stage.service.rest().is_some()).await;
            assert_eq!(stage.service.loading(), 1, "the other one is on its way");
            // Another quality is no way around it.
            stage.quality(quality);
        };
        let (a, b, ()) = tokio::join!(stage.play("a"), stage.play_uri(&episode), told_to_wait);
        assert_eq!((a.why(), b.why()), ("service asked to wait", "service asked to wait"));
        let kinds = stage.net.kinds();
        assert!(kinds.contains(&"files b".into()), "{kinds:?}");
        assert_eq!(kinds.iter().filter(|k| k.starts_with("license")).count(), 1, "{kinds:?}");
        assert!(!stage.play("b").await.whole() && stage.net.kinds().len() == kinds.len());
    }
}

/// A song that is refused has many other releases. When the service wants a rest, the search for them is over.
#[tokio::test(flavor = "multi_thread")]
async fn the_search_for_another_release_ends_when_the_service_wants_a_rest() {
    let _alone = alone().await;
    let same_title = |isrc| Song { isrc, ..plain_song(&[2]) };
    for (kind, times) in [("about a", 1), ("about c", 2)] {
        let stage = Stage::new(Way::Ours, OGG, |w| {
            w.song("a", Song { others: vec!["c", "d"], ..same_title("XX0000000001") });
            ["c", "d"].iter().for_each(|s| w.song(s, same_title("XX0000000001")));
            w.rule("license", |_| Some(Answer::status(403)));
            w.rule(kind, |_| Some(Answer::wait(1)));
        });
        assert_eq!(stage.play("a").await.why(), "service asked to wait", "{kind}");
        let kinds = stage.net.kinds();
        assert_eq!(kinds.iter().filter(|k| k.starts_with("about a")).count(), times, "{kinds:?}");
        assert!(!kinds.iter().any(|k| *k == "files c" || k.ends_with(" d")), "{kinds:?}");
    }
}

/// Only the license makes all songs wait. After a 429 for anything else the next song is asked for at once, as today.
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_follows_only_when_the_license_wants_one() {
    let _alone = alone().await;
    for kind in ["files", "release", "address", "data", "license"] {
        let set = |w: &mut World| {
            ["a", "b"].iter().for_each(|s| w.song(s, plain_song(&[2])));
            w.rule(kind, |_| Some(Answer::wait(1)));
        };
        let seen = both(OGG, set, async |s| {
            let first = s.play("a").await;
            assert_eq!(s.service.rest().is_some(), kind == "license", "{kind}");
            let asked = s.net.kinds().len();
            let second = s.play("b").await;
            assert_eq!(s.net.kinds().len() == asked, kind == "license", "{kind}");
            vec![first, second]
        })
        .await;
        assert_eq!(seen.heard[0].end, seen.heard[1].end, "{kind}");
    }
}

/// Nobody gives up at once when nothing comes any more. Whoever plays the song may.
#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_falls_silent_is_waited_for_until_somebody_leaves() {
    let _alone = alone().await;
    for (kind, cut) in [("files", None), ("address", None), ("license", None), ("data", None), ("data", Some(200_000))]
    {
        let set = |w: &mut World| {
            w.song("a", plain_song(&[2]));
            w.rule(kind, move |_| Some(Answer { silent: true, cut, ..Answer::status(206) }));
        };
        let seen = both(FLAC, set, async |s| {
            // How long it takes until this is asked depends on how busy the PC is.
            let asked = async {
                until(kind, || s.net.kinds().iter().any(|k| k.starts_with(kind))).await;
                tokio::time::sleep(Duration::from_millis(500)).await;
            };
            tokio::select! {
                end = s.play("a") => panic!("{kind}: {end:?}"),
                () = asked => {}
            }
            until("the end of the load", || s.service.loading() == 0 && s.net.sending() == 0).await;
            let left = || folder(&s.dir.path().join("engine")).keys().all(|k| !k.ends_with("tmp"));
            until("the end of the file", left).await;
            vec![]
        })
        .await;
        assert_eq!(seen.count(kind), 1, "{kind}");
        assert!(seen.files().iter().all(|f| *f == "loudness.tsv"), "{kind}: {:?}", seen.files());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_is_whole_when_its_connection_falls_silent_for_good() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        w.song("a", plain_song(&[2]));
        // Each of the two addresses once.
        w.rule("data", |n| (n == 0).then(|| Answer { silent: true, cut: Some(200_000), ..Answer::status(206) }));
    };
    let seen = both(FLAC, set, async |s| vec![s.play("a").await]).await;
    assert!(seen.heard[0].whole(), "{:?} {:?}", seen.heard, seen.asked);
    assert_eq!((seen.count("license"), seen.count("address"), seen.count("data")), (1, 1, 3));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_breaks_goes_on_where_it_stopped() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        w.song("a", Song { ms: 10_000, ..plain_song(&[2]) });
        w.rule("data one", |_| Some(Answer { cut: Some(200_000), ..Answer::status(206) }));
        w.rule("data two", |n| Some(Answer { cut: (n == 0).then_some(150_000), ..Answer::status(206) }));
    };
    let seen = both(FLAC, set, async |s| vec![s.play("a").await]).await;
    assert!(seen.heard[0].whole(), "{:?} {:?}", seen.heard, seen.asked);
    assert_eq!((seen.count("license"), seen.count("address"), seen.count("data")), (1, 1, 4));

    let ends = |w: &mut World| {
        w.song("a", plain_song(&[2]));
        w.rule("data", |_| Some(Answer { cut: Some(0), ..Answer::status(206) }));
        w.rule("data one", |n| (n == 0).then(|| Answer { cut: Some(300_000), ..Answer::status(206) }));
    };
    let seen = both(FLAC, ends, async |s| vec![s.play("a").await]).await;
    assert_eq!(seen.heard[0].why(), "broke off");
    assert_eq!((seen.count("address"), seen.count("license"), seen.files()), (1, 1, vec!["loudness.tsv"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_that_ran_out_is_followed_by_the_other_one() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        w.song("a", plain_song(&[2]));
        w.rule("data one", |_| Some(Answer::status(403)));
    };
    let seen = both(FLAC, set, async |s| vec![s.play("a").await]).await;
    assert!(seen.heard[0].whole());
    assert_eq!((seen.count("address"), seen.count("data one"), seen.count("data two")), (1, 1, 1));
}

/// The song starts long before it is there, and the next one is asked for in a smaller file.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_connection_plays_at_once_and_asks_for_less() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        ["a", "b"].iter().for_each(|s| w.song(s, plain_song(&[2, 1, 0])));
        w.rule("data", |_| Some(Answer { pace: Duration::from_millis(60), ..Answer::status(206) }));
    };
    let seen = both(FLAC, set, async |s| {
        s.service.apply(&Playback { auto_quality: true, ..playback(AudioQuality::VeryHigh) });
        let uri = Uri::track(&id("a"));
        s.service.chosen(&uri);
        let ShelfOpen::Found(mut media) = s.service.open(&uri, Arc::new(|| {}), None).unwrap().await else {
            panic!("it failed")
        };
        let mut first = [0; 4];
        until("the first bytes", || media.reader.again().unwrap().read(&mut [0; 4]).is_ok()).await;
        assert_eq!((media.reader.read(&mut first).unwrap(), &first), (4, b"fLaC"));
        assert!(s.net.sending() > 0, "it waited for all of it");
        s.service.note_slow(uri.as_str());
        let heard = vec![s.play("a").await, s.play("b").await, s.play("b").await];
        drop(media);
        heard
    })
    .await;
    assert!(seen.heard.iter().all(Heard::whole), "{:?}", seen.heard);
    assert!(seen.files().contains(&format!("{}.high.ogg", id("b")).as_str()), "{:?}", seen.files());
    assert_eq!(seen.count("license"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_nobody_wants_any_more_stops() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        w.song("a", plain_song(&[2]));
        w.rule("data", |_| Some(Answer { pace: Duration::from_millis(60), ..Answer::status(206) }));
    };
    let seen = both(FLAC, set, async |s| {
        let uri = Uri::track(&id("a"));
        s.service.chosen(&uri);
        let ShelfOpen::Found(media) = s.service.open(&uri, Arc::new(|| {}), None).unwrap().await else {
            panic!("it failed")
        };
        until("some of it", || media.reader.again().unwrap().read(&mut [0; 4]).is_ok()).await;
        drop(media);
        let began = Instant::now();
        until("the end of the download", || s.net.sending() == 0).await;
        assert!(began.elapsed() < Duration::from_secs(1), "it went on");
        until("the end of the file", || folder(&s.dir.path().join("engine")).keys().all(|k| !k.ends_with("tmp"))).await;
        vec![]
    })
    .await;
    assert_eq!(seen.files(), ["loudness.tsv"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_is_kept_under_its_whole_name() {
    let _alone = alone().await;
    let episode = Uri::parse(&format!("spotify:episode:{}", id("a"))).unwrap();
    let set = |w: &mut World| w.song("a", Song { level: None, ..plain_song(&[2]) });
    let seen = both(OGG, set, async |s| vec![s.play_uri(&episode).await]).await;
    assert!(seen.heard[0].whole(), "{:?} {:?}", seen.heard, seen.kinds());
    assert_eq!(seen.count("release"), 0);
    assert_eq!(seen.heard[0].loudness.unwrap().integrated, -14.0);
    assert_eq!(seen.files()[1], format!("spotify_episode_{}.very_high.ogg", id("a")));
}

/// A folder that cannot be made: the song plays from memory and is asked for once.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_place_on_the_disk_a_song_plays_from_memory() {
    let _alone = alone().await;
    let mut all = Vec::new();
    for way in ways() {
        let dir = Arc::new(tempfile::tempdir().unwrap());
        let folder = dir.path().join("a file");
        std::fs::write(&folder, "in the way").unwrap();
        let stage = Stage::within(*way, &folder, dir, ROOM, OGG, |w| w.song("a", plain_song(&[2])));
        assert!(stage.play("a").await.whole() && stage.play("a").await.whole());
        assert_eq!(std::fs::read(&folder).unwrap(), b"in the way");
        all.push(stage.asked());
    }
    assert_eq!(all[0].iter().filter(|a| a.kind.starts_with("license")).count(), 1);
    if let [ours, theirs] = &all[..] {
        same(ours, theirs);
    }
}

/// From here on nothing more can be written to the song that arrives, as on a full disk. Holds as long as the result.
#[cfg(target_os = "linux")]
fn fill_the_disk(folder: &Path) -> Vec<std::fs::File> {
    use std::os::fd::AsRawFd;
    let ours = |e: std::fs::DirEntry| {
        let path = std::fs::read_link(e.path()).ok()?;
        let arrives = path.starts_with(folder) && path.extension() == Some("tmp".as_ref());
        let number = e.file_name().to_str()?.parse::<i32>().ok()?;
        arrives.then_some((number, path))
    };
    let open: Vec<_> = std::fs::read_dir("/proc/self/fd").unwrap().filter_map(|e| ours(e.unwrap())).collect();
    assert!(!open.is_empty(), "no song arrives");
    // Whoever has the file open has it open for reading only now.
    let swap = |(number, path): (i32, _)| {
        let read = std::fs::File::open(path).unwrap();
        assert_eq!(unsafe { libc::dup2(read.as_raw_fd(), number) }, number);
        read
    };
    open.into_iter().map(swap).collect()
}

#[cfg(windows)]
fn fill_the_disk(folder: &Path) -> Vec<std::fs::File> {
    let paths = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
    let arrives: Vec<_> = paths.filter(|p| p.extension() == Some("tmp".as_ref())).collect();
    assert!(!arrives.is_empty(), "no song arrives");
    // A lock of somebody else stops writing. Reading too, but that does not matter here.
    let lock = |path| {
        let file = std::fs::File::options().read(true).write(true).open(path).unwrap();
        file.lock().unwrap();
        file
    };
    arrives.into_iter().map(lock).collect()
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn on_a_disk_that_fills_up_a_song_breaks_off_and_leaves_nothing() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        w.song("a", plain_song(&[2]));
        w.rule("data", |_| Some(Answer { pace: Duration::from_millis(30), ..Answer::status(206) }));
    };
    let act = async |s: &Stage| {
        let folder = s.dir.path().join("engine");
        let filled = async {
            let arrives = || {
                let all = std::fs::read_dir(&folder).into_iter().flatten().flatten();
                all.filter_map(|e| std::fs::metadata(e.path()).ok()).any(|m| m.len() > 70_000 && m.len() < 500_000)
            };
            until("some of the song", arrives).await;
            fill_the_disk(&folder)
        };
        let (heard, _filled) = tokio::join!(s.play("a"), filled);
        // Nobody asks for the rest of it, or for the song once more.
        until("the end of the download", || s.net.sending() == 0).await;
        vec![heard]
    };
    let seen = both(FLAC, set, act).await;
    assert_eq!(seen.heard[0].why(), "broke off");
    assert_eq!((seen.files(), seen.count("data"), seen.count("license")), (vec!["loudness.tsv"], 1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_carries_every_request_with_its_name_and_a_broken_one_carries_none() {
    let _alone = alone().await;
    let mut all = Vec::new();
    for way in ways() {
        let dir = Arc::new(tempfile::tempdir().unwrap());
        let net = Net::start(OGG.to_vec(), TLS, |w| w.song("a", plain_song(&[2])));
        net::go_through(net.port, Some(("somebody", "a: word")));
        let stage = Stage::behind(*way, net, dir.path(), dir.clone(), ROOM);
        assert!(stage.play("a").await.whole());
        let mut logins = stage.net.logins();
        // A different number of connections is no difference to the service.
        logins.dedup();
        assert_eq!(logins, [Some("proxy-authorization: Basic c29tZWJvZHk6YTogd29yZA==".into())]);
        all.push(stage.asked());

        net::go_through(0, None);
        let net = Net::start(OGG.to_vec(), TLS, |w| w.song("b", plain_song(&[2])));
        let stage = Stage::behind(*way, net, dir.path(), dir.clone(), ROOM);
        assert_eq!(stage.play("b").await.why(), "network error");
        assert!(stage.play("a").await.whole(), "what is on the disk needs nobody");
        assert!(stage.net.kinds().is_empty());
    }
    if let [ours, theirs] = &all[..] {
        same(ours, theirs);
    }
}

/// What one wrote the other plays without a request, as loud, and in the order of the last use it makes room.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_goes_from_one_loader_to_the_other_and_back() {
    let _alone = alone().await;
    let set = |w: &mut World| {
        for song in ["a", "b", "c", "d"] {
            w.song(song, Song { album: Some((-11.0, 0.5)), ..plain_song(&[2, 1]) });
        }
        w.rule(&format!("license {}", file_name("a", 2)), |_| Some(Answer::status(403)));
    };
    let turns: &[[Way; 3]] = match TLS {
        true => &[[Way::Borrowed, Way::Ours, Way::Borrowed], [Way::Ours, Way::Borrowed, Way::Ours]],
        false => &[[Way::Ours; 3]],
    };
    for ways in turns {
        let dir = Arc::new(tempfile::tempdir().unwrap());
        let folder_of = dir.path().join("engine");
        let first = Stage::at(ways[0], dir.clone(), ROOM, OGG, set);
        let level = first.play("a").await;
        assert!(level.whole() && first.play("b").await.whole());
        drop(first);
        let before = folder(&folder_of);

        // What the format is written in may be broken, and what is not known as well.
        std::fs::write(folder_of.join(format!("{}.very_high.fmt", id("b"))), b"\xff\xfe").unwrap();
        std::fs::write(folder_of.join("somebody else.txt"), "stays").unwrap();
        let next = Stage::at(ways[1], dir.clone(), ROOM, OGG, set);
        assert_eq!(next.play("a").await, level, "{ways:?}");
        assert_eq!(next.play("b").await, level, "{ways:?}");
        assert!(next.net.kinds().is_empty(), "{ways:?} {:?}", next.net.kinds());
        assert!(next.play("c").await.whole());
        // Format 2 was refused to the first one, and the second one knows.
        assert_eq!(next.net.kinds().iter().filter(|k| k.starts_with("license")).count(), 1);
        assert!(next.net.kinds().contains(&format!("license {}", file_name("c", 1))), "{ways:?}");
        drop(next);
        let after = folder(&folder_of);
        for (name, what) in before.iter().filter(|(name, _)| name.contains(&id("a")) || name.contains("format")) {
            assert_eq!(after.get(name), Some(what), "{ways:?} {name}");
        }

        // Room for two songs. "a" was used last, so "b" and "c" go when "d" comes.
        let old = |song: &str, seconds| {
            let path = folder_of.join(format!("{}.very_high.ogg", id(song)));
            let file = std::fs::File::options().append(true).open(path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
        };
        [("a", 900), ("b", 300), ("c", 600)].iter().for_each(|(song, age)| old(song, *age));
        let last = Stage::at(ways[2], dir.clone(), ROOM, OGG, set);
        // The limit of the settings is set by a thread, and in the borrowed loader the last thread wins.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(last.play("a").await.whole());
        let backend: &dyn ServiceBackend = match &last.made {
            Made::Ours(loader) => &**loader,
            Made::Borrowed(backend) => &**backend,
        };
        backend.set_cache_limit(2 * OGG.len() as u64);
        let there = |song: &str| folder_of.join(format!("{}.very_high.ogg", id(song))).exists();
        until("room", || !there("c")).await;
        assert!(there("a") && there("b"), "{ways:?}");
        assert!(last.play("d").await.whole());
        assert!(there("a") && !there("b") && there("d"), "{ways:?}");
        assert_eq!(std::fs::read(folder_of.join("somebody else.txt")).unwrap(), b"stays");
        assert!(!folder_of.join(format!("{}.very_high.fmt", id("b"))).exists());
    }
}

/// Lists that somebody damaged: both read the same out of them and go on.
#[tokio::test(flavor = "multi_thread")]
async fn damaged_lists_are_no_obstacle() {
    let _alone = alone().await;
    let access = format!("format-access-{:016x}.json", {
        ACCOUNT
            .to_lowercase()
            .bytes()
            .fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
    });
    let later = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 1830;
    let name = uri("a");
    let lists = [
        (String::new(), String::new()),
        ("{".into(), "\n\n\tx\n".into()),
        ("[]".into(), format!("{name}\t1\n{name}\tx\ty\n")),
        (r#"{"granted":[1,"x",-3,99],"refused":[[2],[2,"x"],7]}"#.into(), format!("{name}\t-7\t-1\n{name}\t-900\t0")),
        (format!(r#"{{"granted":[2],"refused":[[2,{later}],[1,5]]}}"#), format!("{name}\t-7\t-1\t-8\t0\t9\n")),
        ("null".into(), format!("{name}\t-7\t-1\n{}", "\u{fffd}".repeat(50))),
    ];
    for (formats, levels) in lists {
        let mut all = Vec::new();
        for way in ways() {
            let dir = Arc::new(tempfile::tempdir().unwrap());
            let folder_of = dir.path().join("engine");
            std::fs::create_dir(&folder_of).unwrap();
            std::fs::write(folder_of.join(&access), &formats).unwrap();
            std::fs::write(folder_of.join("loudness.tsv"), &levels).unwrap();
            // Without a level of its own, so that only the list can say it.
            let set = |w: &mut World| w.song("a", Song { level: None, ..plain_song(&[2, 1]) });
            let stage = Stage::at(*way, dir.clone(), ROOM, OGG, set);
            let heard = stage.play("a").await;
            assert!(heard.whole());
            all.push((heard, folder(&folder_of), stage.asked()));
        }
        if let [ours, theirs] = &all[..] {
            assert_eq!((&ours.0, &ours.1), (&theirs.0, &theirs.1), "{formats} {levels:?}");
            same(&ours.2, &theirs.2);
        }
    }
}
