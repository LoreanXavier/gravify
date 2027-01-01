//! A file that is decoded while it arrives gives the same frames as the whole file, without reading it again and again.

mod common;

use common::{data, wav, FRAMES};
use gravify_audio::ring::Fed;
use gravify_audio::{Decoder, Growing, Manual, Player, Reader, Request, Step};
use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

type Wake = Weak<dyn Fn() + Send + Sync>;

/// The first bytes of a file, and more of them when the test wants it.
struct Part {
    data: Vec<u8>,
    there: AtomicU64,
    error: Mutex<Option<String>>,
    wakes: Mutex<Vec<Wake>>,
    /// Bytes that were read.
    read: AtomicU64,
}

impl Part {
    fn new(data: Vec<u8>, there: usize) -> Arc<Self> {
        let there = AtomicU64::new(there as u64);
        Arc::new(Self { data, there, error: Mutex::default(), wakes: Mutex::default(), read: AtomicU64::new(0) })
    }

    /// `false` when it was all there already.
    fn more(&self, n: usize) -> bool {
        let before = self.there.load(Ordering::SeqCst);
        self.there.store((before + n as u64).min(self.data.len() as u64), Ordering::SeqCst);
        self.wake();
        before < self.data.len() as u64
    }

    fn fail(&self) {
        *self.error.lock().unwrap() = Some("gone".into());
        self.wake();
    }

    fn wake(&self) {
        let wakes: Vec<_> = self.wakes.lock().unwrap().iter().filter_map(Weak::upgrade).collect();
        wakes.iter().for_each(|w| w());
    }
}

struct Source(Arc<Part>);

impl Growing for Source {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let there = self.available();
        if at >= there {
            return match self.error() {
                Some(e) => Err(io::Error::other(e)),
                None if self.complete_len().is_some() => Ok(0),
                None => Err(io::ErrorKind::WouldBlock.into()),
            };
        }
        let n = buf.len().min((there - at) as usize);
        buf[..n].copy_from_slice(&self.0.data[at as usize..][..n]);
        self.0.read.fetch_add(n as u64, Ordering::SeqCst);
        Ok(n)
    }
    fn available(&self) -> u64 {
        self.0.there.load(Ordering::SeqCst)
    }
    fn complete_len(&self) -> Option<u64> {
        Some(self.available()).filter(|n| *n == self.0.data.len() as u64 && self.error().is_none())
    }
    fn error(&self) -> Option<String> {
        self.0.error.lock().unwrap().clone()
    }
    fn subscribe(&self, wake: Wake) {
        self.0.wakes.lock().unwrap().push(wake);
    }
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    let samples: Vec<i16> = (0..FRAMES * 2).map(|i| (i * 7 % 30_011) as i16).collect();
    let mut files = vec![("sweep.wav", wav(44_100, &samples))];
    let loud: Vec<i32> = samples.iter().map(|s| i32::from(*s) << 8).collect();
    files.push(("24 bits", common::flac(&loud, 24)));
    files.extend(["sweep.ogg", "sweep.flac", "sweep.mp3", "vbr.mp3"].map(|name| (name, data(name))));
    files
}

fn whole(data: &[u8], from: u64) -> Vec<f32> {
    let mut decoder = Decoder::open(&Reader::memory(data.to_vec())).unwrap().unwrap();
    assert_eq!(decoder.seek(from), Step::Done);
    let mut out = Vec::new();
    while decoder.next(&mut out) == Step::Done {}
    out
}

struct Woken {
    decoder: Decoder,
    notes: Arc<AtomicUsize>,
}

fn open(part: &Arc<Part>, mut more: impl FnMut() -> bool) -> Woken {
    let notes = Arc::new(AtomicUsize::new(0));
    let count = notes.clone();
    let notify = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let reader = Reader::growing(Arc::new(Source(part.clone())), notify);
    loop {
        if let Some(decoder) = Decoder::open(&reader).unwrap() {
            return Woken { decoder, notes };
        }
        let before = notes.load(Ordering::SeqCst);
        while notes.load(Ordering::SeqCst) == before {
            assert!(more(), "it was never told to go on");
        }
    }
}

impl Woken {
    /// Decodes to the end. Whenever something is missing, the file grows until the decoder is told to go on.
    fn rest(&mut self, seek: Option<u64>, mut more: impl FnMut() -> bool) -> Vec<f32> {
        let (mut seek, mut out) = (seek, Vec::new());
        loop {
            let before = self.notes.load(Ordering::SeqCst);
            let step = match seek {
                Some(at) => self.decoder.seek(at),
                None => self.decoder.next(&mut out),
            };
            match step {
                Step::Done => seek = None,
                Step::End => return out,
                Step::Dry => {
                    while self.notes.load(Ordering::SeqCst) == before {
                        assert!(more(), "it was never told to go on");
                    }
                }
                Step::Failed(e) => panic!("{e}"),
            }
        }
    }
}

/// Pieces of all sizes, so that they end in the middle of everything.
fn pieces(part: &Arc<Part>, most: usize) -> impl FnMut() -> bool {
    let (part, mut seed) = (part.clone(), 1usize);
    move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        part.more(1 + (seed >> 8) % most)
    }
}

fn same(name: &str, got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len(), "{name}");
    let first = got.iter().zip(want).position(|(a, b)| (a - b).abs() > 1e-6);
    assert_eq!(first, None, "{name}: the first sample that differs");
}

#[test]
fn a_file_that_arrives_in_pieces_gives_the_same_frames() {
    for (name, data) in files() {
        for most in [700, 50_000] {
            let part = Part::new(data.clone(), 0);
            let mut more = pieces(&part, most);
            let mut it = open(&part, &mut more);
            let got = it.rest(None, &mut more);
            same(name, &got, &whole(&data, 0));
            let read = part.read.load(Ordering::SeqCst);
            // The search for the end of a file that is there now is in it too.
            assert!(read < data.len() as u64 * 2 + 500_000, "{name}: {read} of {} bytes", data.len());
            let notes = it.notes.load(Ordering::SeqCst);
            assert!(notes < data.len() / 20_000 + 5, "{name}: woken {notes} times");
        }
    }
}

#[test]
fn a_jump_ahead_of_the_bytes_lands_on_the_frame_and_reads_once() {
    for (name, data) in files() {
        for at in [600_001, 300_000] {
            let part = Part::new(data.clone(), 0);
            let mut more = pieces(&part, 3000);
            let mut it = open(&part, &mut more);
            for _ in 0..3 {
                it.decoder.next(&mut Vec::new());
            }
            let before = part.read.load(Ordering::SeqCst);
            let got = it.rest(Some(at), &mut more);
            same(name, &got, &whole(&data, at));
            let read = part.read.load(Ordering::SeqCst) - before;
            assert!(read < data.len() as u64 * 3 + 500_000, "{name}: {read} of {} bytes", data.len());
        }
    }
}

#[test]
fn other_jumps_while_one_waits() {
    for (name, data) in files() {
        let part = Part::new(data.clone(), 70_000);
        let mut more = pieces(&part, 3000);
        let mut it = open(&part, &mut more);
        for at in [700_000, 1000, 500_000, 760_000, 0, 650_000] {
            it.decoder.seek(at);
            it.decoder.next(&mut Vec::new());
            more();
        }
        // The last one counts, and it goes back once the bytes are there.
        let got = it.rest(Some(400_000), &mut more);
        same(name, &got, &whole(&data, 400_000));
    }
}

/// The checksum of an Ogg page is made again.
fn seal(page: &mut [u8]) {
    let bit = |c: u32, _| (c << 1) ^ if c >> 31 == 0 { 0 } else { 0x04c1_1db7 };
    page[22..26].fill(0);
    let sum = page.iter().fold(0, |c, b| (0..8).fold(c ^ u32::from(*b) << 24, bit));
    page[22..26].copy_from_slice(&sum.to_le_bytes());
}

/// The last page of the file has 67 frames more than the song. Some files do not mark it, or mark an empty one behind it.
#[test]
fn an_ogg_file_that_does_not_mark_its_last_page_ends_on_the_frame() {
    let marked = data("sweep.ogg");
    let want = whole(&marked, 0);
    let last = marked.windows(4).rposition(|w| w == b"OggS").unwrap();
    let mut bare = marked.clone();
    bare[last + 5] = 0;
    seal(&mut bare[last..]);
    let mut empty = marked[last..last + 27].to_vec();
    (empty[18], empty[26]) = (empty[18] + 1, 0);
    seal(&mut empty);
    for (name, file) in [("no mark", bare.clone()), ("an empty last page", [bare, empty].concat())] {
        same(name, &whole(&file, 0), &want);
        // The last one is in the last page.
        for at in [0, 300_000, 750_000, 780_000] {
            let part = Part::new(file.clone(), 0);
            let mut more = pieces(&part, 3000);
            let mut it = open(&part, &mut more);
            same(name, &it.rest(Some(at), &mut more), &want[at as usize * 2..]);
            same(name, &whole(&file, at), &want[at as usize * 2..]);
        }
    }
}

#[test]
fn a_jump_behind_the_end_is_the_end() {
    for (name, data) in files() {
        let part = Part::new(data.clone(), 70_000);
        let mut more = pieces(&part, 30_000);
        let mut it = open(&part, &mut more);
        assert_eq!(it.rest(Some(FRAMES as u64 + 50_000), &mut more).len(), 0, "{name}");
        let got = it.rest(Some(400_000), &mut more);
        same(name, &got, &whole(&data, 400_000));
    }
}

struct Stage {
    player: Player,
    out: Manual,
}

fn play(part: &Arc<Part>) -> Stage {
    let mut out = None;
    let output = |feed| {
        let (manual, output) = Manual::start(feed);
        out = Some(manual);
        output
    };
    let player = Player::start(tokio::runtime::Handle::current(), 44_100, 1.0, output, Arc::new(|| {})).unwrap();
    let part = part.clone();
    let open = Arc::new(move |notify| -> gravify_audio::stream::Later<_> {
        let reader = Reader::growing(Arc::new(Source(part.clone())), notify);
        Box::pin(async move { Ok(reader.into()) })
    });
    let duration = Some(Duration::from_secs_f64(FRAMES as f64 / 44_100.0));
    let request = Request { id: "a".into(), title: None, duration, spoken: false, costly: false, open };
    player.load(request, Duration::ZERO, true);
    Stage { player, out: out.unwrap() }
}

/// Four fifths of what is needed arrive. A few long waits are better than a hole in every second.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_connection_gives_few_long_waits() {
    for name in ["sweep.flac", "sweep.mp3"] {
        let data = data(name);
        let (rate, len) = (data.len() as f64 / FRAMES as f64 * 0.8, data.len());
        let part = Part::new(data, 0);
        let s = play(&part);
        let (mut holes, mut sound, mut heard, mut arrived) = (0, false, 0, 0.0);
        while s.player.state().ends == 0 {
            arrived += rate * 441.0;
            let there = part.there.load(Ordering::SeqCst) as usize;
            part.more((arrived as usize).min(len) - there.min(arrived as usize));
            s.player.sync();
            let fed = s.out.take(&mut [0.0; 882]);
            holes += usize::from(sound && fed == Fed::Empty && s.player.state().ends == 0);
            sound = fed == Fed::Sound;
            heard += usize::from(sound);
            assert!(arrived < len as f64 * 20.0, "{name}: {:?}", s.player.state());
        }
        assert!(holes <= 3, "{name}: {holes} holes");
        assert!(heard > FRAMES / 441 - 20, "{name}: all of it is heard, {heard}");
        assert_eq!(s.player.state().failures, 0, "{name}");
    }
}

/// Every command is taken at once, whatever the bytes do.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_waits_for_bytes_that_never_come() {
    for (name, data) in files() {
        let part = Part::new(data, 70_000);
        let s = play(&part);
        let mut worst = Duration::ZERO;
        for at in [16, 3, 12, 0, 17, 9] {
            let began = Instant::now();
            s.player.seek(Duration::from_secs(at));
            s.player.pause();
            s.player.play();
            s.player.state();
            s.out.take(&mut [0.0; 882]);
            worst = worst.max(began.elapsed());
            // The decoding thread is not stuck either.
            s.player.sync();
            assert!(began.elapsed() < Duration::from_secs(2), "{name}");
        }
        assert!(worst < Duration::from_millis(100), "{name}: {worst:?}");
        let began = Instant::now();
        drop(s);
        assert!(began.elapsed() < Duration::from_secs(1), "{name}: it stops at once");
        while Arc::strong_count(&part) > 1 {
            assert!(began.elapsed() < Duration::from_secs(5), "{name}: somebody still reads it");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_ends_early_is_no_end_of_the_song() {
    for (name, data) in files() {
        let there = if name == "sweep.ogg" { 75_000 } else { 100_000 };
        let part = Part::new(data, there);
        let s = play(&part);
        let began = Instant::now();
        while s.player.state().position < Duration::from_millis(100) {
            s.out.take(&mut [0.0; 100]);
            s.player.sync();
            assert!(began.elapsed() < Duration::from_secs(10), "{name}: {:?}", s.player.state());
        }
        part.fail();
        while s.player.state().ends == 0 {
            s.out.take(&mut [0.0; 882]);
            s.player.sync();
            assert!(began.elapsed() < Duration::from_secs(10), "{name}: {:?}", s.player.state());
        }
        let state = s.player.state();
        assert_eq!((state.failures, state.error.as_deref()), (1, Some("gone")), "{name}");
    }
}
