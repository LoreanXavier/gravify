//! Files of a host that were made to bring the program down, through everything here that reads such a file. A program that
//! asks for too much memory ends at once and nothing catches that, so this one counts what is asked for.
//! Behaviour: `docs/spec/jam-together.md` §9.

use gravify_audio::{Decoder, Reader, Step};
use gravify_engine::service::BorrowedGrowing;
use gravify_engine::together::harmless;
use gravify_model::local::address;
use gravify_runtime::LocalFiles;
use rustify_audio::{GrowingAudio, StreamDecoder};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Whoever wants more than this at once has believed a number in a file.
const MOST: usize = 200 << 20;
const TOO_MUCH: i32 = 77;

struct Counting;

static LARGEST: AtomicUsize = AtomicUsize::new(0);

fn wants(size: usize) {
    LARGEST.fetch_max(size, Ordering::Relaxed);
    if size > MOST {
        eprintln!("{size} bytes at once\n{}", std::backtrace::Backtrace::force_capture());
        std::process::exit(TOO_MUCH);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        wants(layout.size());
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        wants(layout.size());
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        wants(size);
        System.realloc(at, layout, size)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        System.dealloc(at, layout)
    }
}

#[global_allocator]
static ALL: Counting = Counting;

fn lets_in(kind: &str, data: &[u8]) -> bool {
    let read = |at: u64, out: &mut [u8]| {
        let from = data.get(at as usize..).unwrap_or_default();
        let n = from.len().min(out.len());
        out[..n].copy_from_slice(&from[..n]);
        Ok(n)
    };
    harmless(kind, data.len() as u64, &read).expect("all of it is there")
}

/// Both players, the reader of names and the one of covers.
fn through_everything(kind: &'static str, data: &[u8]) {
    let audio = GrowingAudio::in_memory();
    audio.push(data).unwrap();
    audio.finish();
    let reader = Reader::growing(Arc::new(BorrowedGrowing(audio.clone())), Arc::new(|| {}));
    let opened = Decoder::open(&reader);
    if let (Err(e), Some(_)) = (&opened, std::env::var_os("HOSTILE_COPY")) {
        println!("{kind}: {e}");
    }
    if let Ok(Some(mut decoder)) = opened {
        let (mut out, mut steps) = (Vec::new(), 0);
        decoder.seek(3000);
        while decoder.next(&mut out) == Step::Done {
            steps += 1;
            assert!(steps < 20_000, "{kind} has no end");
            out.clear();
        }
    }
    let _ = StreamDecoder::arriving(audio, kind);
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("1.copy");
    std::fs::write(&path, data).unwrap();
    let (files, song) = (LocalFiles::default(), address("A", "B", "C", 5));
    if let Some(cover) = files.lend(&song, Some(&path)).and_then(|t| t.images.sources.first().map(|i| i.url.clone())) {
        let _ = files.cover(&cover);
    }
    files.lend(&song, None);
}

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(format!(concat!(env!("CARGO_MANIFEST_DIR"), "/../gravify-audio/tests/data/{}"), name)).unwrap()
}

fn wav() -> Vec<u8> {
    let part = |name: &[u8], body: &[u8]| [name, &(body.len() as u32).to_le_bytes(), body].concat();
    let fmt = part(b"fmt ", &[1, 0, 2, 0, 0x44, 0xac, 0, 0, 0x10, 0xb1, 2, 0, 4, 0, 16, 0]);
    let list = part(b"LIST", &[b"INFO".to_vec(), part(b"INAM", b"Song\0\0"), part(b"IART", b"Me")].concat());
    part(b"RIFF", &[b"WAVE".to_vec(), fmt, list, part(b"data", &[9; 40_000])].concat())
}

fn flac_with(kind: u8, body: &[u8]) -> Vec<u8> {
    let whole = sample("sweep.flac");
    let length = (body.len() as u32).to_be_bytes();
    // Behind the block that describes the sound, which is the first.
    [&whole[..42], &[kind], &length[1..], body, &whole[42..]].concat()
}

fn id3(version: u8, body: &[u8]) -> Vec<u8> {
    let size = [21, 14, 7, 0].map(|by| (body.len() >> by) as u8 & 127);
    [&b"ID3"[..], &[version, 0, 0], &size, body, &sample("sweep.mp3")].concat()
}

/// Puts the sums of the pages right.
fn summed(mut ogg: Vec<u8>) -> Vec<u8> {
    let mut at = 0;
    while ogg.len() > at + 27 && ogg[at..].starts_with(b"OggS") {
        let front = at + 27 + usize::from(ogg[at + 26]);
        let Some(lacing) = ogg.get(at + 27..front) else { break };
        let end = front + lacing.iter().map(|l| usize::from(*l)).sum::<usize>();
        if end > ogg.len() {
            break;
        }
        let sum = gravify_audio::ogg_checksum(&ogg[at..end]);
        ogg[at + 22..at + 26].copy_from_slice(&sum.to_le_bytes());
        at = end;
    }
    ogg
}

/// One page with these packets.
fn page(number: u8, packets: &[&[u8]]) -> Vec<u8> {
    let lacing: Vec<u8> =
        packets.iter().flat_map(|p| std::iter::repeat_n(255, p.len() / 255).chain([(p.len() % 255) as u8])).collect();
    let first = if number == 0 { 2 } else { 0 };
    let head = [&b"OggS\0"[..], &[first], &[0; 8], &[7, 0, 0, 0, number, 0, 0, 0, 0, 0, 0, 0], &[lacing.len() as u8]];
    [&head.concat()[..], &lacing, &packets.concat()].concat()
}

/// Ogg Vorbis whose first table has 16 million rows of 30 numbers, said in a few bytes.
fn large_table() -> Vec<u8> {
    let whole = sample("sweep.ogg");
    let first = find(&whole, b"\x01vorbis");
    let mut bits = Vec::new();
    let mut put = |value: u32, n: u32| bits.extend((0..n).map(|i| (value.checked_shr(i).unwrap_or(0) & 1) as u8));
    put(0, 8);
    put(0x56_4342, 24);
    let rows = 0xff_ffff;
    put(30, 16);
    put(rows, 24);
    // All rows have a word of 24 bits. That is the short way to say it.
    put(1, 1);
    put(23, 5);
    put(rows, 24);
    // The numbers are worked out from one.
    put(1, 4);
    put(0, 32);
    put(0, 32);
    put(0, 4);
    put(0, 1);
    put(0, 64);
    let setup: Vec<u8> = bits.chunks(8).map(|b| b.iter().rev().fold(0, |byte, bit| byte << 1 | bit)).collect();
    let setup = [b"\x05vorbis", &setup[..], &[0; 50]].concat();
    let names = [&b"\x03vorbis"[..], &[0; 8], &[1]].concat();
    let sound = [0; 2000];
    let pages = [page(0, &[&whole[first..first + 30]]), page(1, &[&names, &setup]), page(2, &[&sound])].concat();
    summed(pages)
}

fn find(data: &[u8], what: &[u8]) -> usize {
    data.windows(what.len()).position(|w| w == what).unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(what)))
}

fn with(mut data: Vec<u8>, at: usize, bytes: &[u8]) -> Vec<u8> {
    data[at..at + bytes.len()].copy_from_slice(bytes);
    data
}

/// Each is a good song except for one number.
fn bombs() -> Vec<(&'static str, &'static str, Vec<u8>)> {
    let huge = 0xffff_fff0u32;
    let (be, le) = (huge.to_be_bytes(), huge.to_le_bytes());
    let mut all = Vec::new();
    for (what, name) in [("ID3v2.3, a picture", &b"APIC"[..]), ("ID3v2.3, a name", b"TIT2")] {
        all.push((what, "mp3", id3(3, &[name, &be, &[0; 40]].concat())));
    }
    let picture = [&[0, 0, 0, 3][..], &be, &[0; 60]].concat();
    all.push(("FLAC, the kind of a picture", "flac", flac_with(6, &picture)));
    all.push(("FLAC, the program", "flac", flac_with(4, &[&le[..], &[0; 60]].concat())));
    all.push(("FLAC, a comment", "flac", flac_with(4, &[&[0, 0, 0, 0, 1, 0, 0, 0][..], &le, &[0; 60]].concat())));
    let hidden = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &picture);
    let line = format!("METADATA_BLOCK_PICTURE={hidden}");
    let lines = [&[0, 0, 0, 0, 1, 0, 0, 0][..], &(line.len() as u32).to_le_bytes(), line.as_bytes()].concat();
    all.push(("FLAC, a picture inside a comment", "flac", flac_with(4, &lines)));
    let (song, at) = (wav(), find(&wav(), b"INAM") + 4);
    let list = find(&song, b"LIST") + 4;
    let song = with(with(song, at, &0x7fff_ff00u32.to_le_bytes()), list, &0xffff_ff00u32.to_le_bytes());
    all.push(("WAV, a name", "wav", with(song, 4, &le)));
    let ogg = sample("sweep.ogg");
    all.push(("Ogg, a table", "ogg", large_table()));
    let program = find(&ogg, b"\x03vorbis") + 7;
    all.push(("Ogg, the program", "ogg", summed(with(ogg, program, &le))));
    for (name, from) in [(b"stsz", 12), (b"stco", 8), (b"stsc", 8), (b"stts", 8)] {
        let song = sample("sweep.m4a");
        let at = find(&song, name) + from;
        let what = std::str::from_utf8(name).unwrap();
        all.push((what, "m4a", with(song, at, &0x7fff_fff0u32.to_be_bytes())));
    }
    let song = sample("sweep.m4a");
    // Behind the front of the decoder: what is for AAC alone.
    let at = find(&song, b"esds") + 8;
    let at = at + find(&song[at..], &[5, 0x80, 0x80, 0x80]) + 1;
    all.push(("esds", "m4a", with(song, at, &[0xff, 0xff, 0xff, 0x7f])));
    let song = sample("sweep.m4a");
    let at = find(&song, b"hdlr") - 4;
    all.push(("hdlr", "m4a", with(song, at, &12u32.to_be_bytes())));
    all
}

#[test]
fn a_song_with_one_wrong_number_is_never_opened() {
    let wrong: Vec<_> = bombs().into_iter().filter(|(_, kind, data)| lets_in(kind, data)).map(|b| b.0).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
    for name in ["sweep.mp3", "vbr.mp3", "tags.mp3", "sweep.flac", "tags.flac", "sweep.ogg", "sweep.m4a", "tags.m4a"] {
        assert!(lets_in(name.split_once('.').unwrap().1, &sample(name)), "{name}");
    }
    assert!(lets_in("ogg", &sample("tags.ogg")) && lets_in("wav", &wav()));
}

/// Shows that the rules are needed: without them most of these end a program. Each has one of its own.
#[test]
fn without_a_look_these_songs_end_the_program() {
    if let Some(which) = std::env::var_os("HOSTILE_COPY") {
        let (_, kind, data) = bombs().swap_remove(which.to_str().unwrap().parse().unwrap());
        return through_everything(kind, &data);
    }
    let me = std::env::current_exe().unwrap();
    let ends = |n: usize| {
        let mut one = std::process::Command::new(&me);
        one.args(["--exact", "without_a_look_these_songs_end_the_program"]).env("HOSTILE_COPY", n.to_string());
        !one.output().unwrap().status.success()
    };
    let all = bombs();
    let ended: Vec<_> = (0..all.len()).filter(|n| ends(*n)).map(|n| all[n].0).collect();
    println!("{} of {}: {ended:?}", ended.len(), all.len());
    for kind in ["ID3", "FLAC", "WAV", "Ogg", "st", "esds"] {
        assert!(ended.iter().any(|e| e.starts_with(kind)), "{kind}: {ended:?}");
    }
}

#[test]
fn what_is_let_in_harms_nobody() {
    let mut next = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |below: usize| {
        next ^= next << 13;
        next ^= next >> 7;
        next ^= next << 17;
        (next >> 11) as usize % below
    };
    let mut songs: Vec<(&'static str, Vec<u8>)> = vec![("wav", wav())];
    for kind in ["mp3", "flac", "ogg", "m4a"] {
        songs.extend(["sweep", "tags"].map(|name| (kind, sample(&format!("{name}.{kind}")))));
    }
    songs.extend([3, 4].map(|v| ("mp3", id3(v, b"TIT2\0\0\0\x05\0\0\0SongTPE1\0\0\0\x03\0\0\0Me"))));
    songs.extend(bombs().into_iter().map(|(_, kind, data)| (kind, data)));
    let (mut opened, mut all) = (0, 0);
    for (kind, song) in &songs {
        for _ in 0..rounds() {
            let mut bent = song.clone();
            for _ in 0..1 + random(3) {
                // What steers a reader is at the front, and in an M4A also at the end.
                let part = bent.len().min(5000);
                let at = if random(3) == 0 { bent.len() - 1 - random(part) } else { random(part) };
                let end = (at + 4).min(bent.len());
                match random(5) {
                    0 => bent[at..end].fill(0xff),
                    1 => bent[at..end].copy_from_slice(&[0x7f, 0xff, 0xff, 0xf0][..end - at]),
                    2 => bent[at..end].copy_from_slice(&[0xf0, 0xff, 0xff, 0x3f][..end - at]),
                    3 => bent[at] ^= 1 << random(8),
                    _ => bent[at] = random(256) as u8,
                }
            }
            if *kind == "ogg" {
                bent = summed(bent);
            }
            all += 1;
            if lets_in(kind, &bent) {
                opened += 1;
                if let Some(path) = std::env::var_os("HOSTILE_KEEPS") {
                    std::fs::write(path, &bent).unwrap();
                }
                through_everything(kind, &bent);
            }
        }
    }
    println!("{opened} of {all} were let in, {} MiB at once", LARGEST.load(Ordering::Relaxed) >> 20);
    assert!(opened > all / 20);
}

/// More for a long search by hand.
fn rounds() -> usize {
    std::env::var("HOSTILE_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(40)
}
