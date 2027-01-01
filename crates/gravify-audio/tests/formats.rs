//! Every format gives exactly the frames of the song, from the start and after a jump.

mod common;

use common::{data, error, sweep, wav, FRAMES};
use gravify_audio::{Decoder, Reader, Step};

fn open(data: Vec<u8>) -> Decoder {
    Decoder::open(&Reader::memory(data)).unwrap().unwrap()
}

fn rest(d: &mut Decoder) -> Vec<f32> {
    let mut out = Vec::new();
    loop {
        match d.next(&mut out) {
            Step::Done => {}
            Step::End => return out,
            other => panic!("{other:?}"),
        }
    }
}

fn check(name: &str, data: Vec<u8>, close: f32) {
    let mut d = open(data);
    assert_eq!((d.rate(), d.total()), (44100, Some(FRAMES as u64)), "{name}");
    let whole = rest(&mut d);
    assert_eq!(whole.len(), FRAMES * 2, "{name}: neither a frame more nor less");
    // The encoder of the AAC file needs a moment until it sounds right.
    let far = error(&whole[10_000..], 5000);
    assert!(far < 0.03, "{name}: {far}");

    for at in [0, 1, 500_000, 44_100, 7_000, 784_000, FRAMES - 1, 123_456, 600_001] {
        assert_eq!(d.seek(at as u64), Step::Done, "{name}");
        let mut got = Vec::new();
        assert_eq!(d.next(&mut got), Step::Done, "{name}: {at}");
        while got.len() < 20_000 && d.next(&mut got) == Step::Done {}
        assert!(!got.is_empty(), "{name}: {at}");
        // One frame beside the right place it would be 0.1 for most of the song.
        let far = got.iter().zip(&whole[at * 2..]).map(|(a, b)| (a - b).abs()).sum::<f32>() / got.len() as f32;
        assert!(far < close, "{name}: at {at} it differs by {far}");
    }
    for at in [FRAMES as u64, u64::MAX / 4] {
        assert_eq!((d.seek(at), d.next(&mut Vec::new())), (Step::Done, Step::End), "{name}");
    }
    assert_eq!(d.seek(FRAMES as u64 - 10), Step::Done);
    assert_eq!(rest(&mut d).len(), 20, "{name}: it can go back after the end");
}

#[test]
fn vorbis() {
    check("ogg", data("sweep.ogg"), 1e-6);
}

#[test]
fn vorbis_behind_a_page_of_somebody_else() {
    let mut file = b"OggS\0\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x8bspotted".to_vec();
    file.resize(167, 1);
    file.extend(data("sweep.ogg"));
    check("ogg with a header", file, 1e-6);
}

#[test]
fn mp3() {
    check("mp3", data("sweep.mp3"), 1e-6);
}

#[test]
fn mp3_with_a_changing_bit_rate() {
    check("vbr", data("vbr.mp3"), 1e-6);
}

/// AAC may fill in noise, which is different each time.
#[test]
fn aac() {
    check("m4a", data("sweep.m4a"), 0.005);
}

#[test]
fn flac() {
    check("flac", data("sweep.flac"), 1e-6);
}

/// Packets of full size, as loud songs and those with 24 bits have them. The one at the end is as long as it happens to be.
#[test]
fn flac_with_large_packets_goes_everywhere_up_to_its_end() {
    for (bits, last) in [(16, 4096), (16, 2500), (24, 4096), (24, 2500), (24, 10)] {
        let frames = 40 * 4096 + last;
        let whole: Vec<i32> = (0..frames * 2).map(|i| (i as i32).wrapping_mul(7919) % 30_000).collect();
        let mut d = open(common::flac(&whole, bits));
        assert_eq!(d.total(), Some(frames as u64));
        let scale = (1 << (bits - 1)) as f32;
        let (near, far) = ((frames - 30_000..frames).step_by(501), (0..frames).step_by(9_973));
        for at in near.chain(far) {
            assert_eq!(d.seek(at as u64), Step::Done, "{bits} bits, {last} at the end: {at}");
            let mut got = Vec::new();
            assert_eq!(d.next(&mut got), Step::Done, "{bits} bits, {last} at the end: {at}");
            let right = got.iter().zip(&whole[at * 2..]).all(|(a, b)| (a * scale - *b as f32).abs() < 0.5);
            assert!(right, "{bits} bits, {last} at the end: {at}");
        }
    }
}

#[test]
fn wave() {
    let samples: Vec<i16> = (0..FRAMES).flat_map(|i| sweep(i).map(|s| (s * 32767.0) as i16)).collect();
    check("wav", wav(44100, &samples), 1e-6);
}

#[test]
fn what_is_no_sound_fails() {
    for file in [vec![], b"hello".to_vec(), vec![0; 5000], b"OggS".repeat(500), b"ID3\x04\0\0\x7f\x7f\x7f\x7f".to_vec()]
    {
        assert!(Decoder::open(&Reader::memory(file)).is_err());
    }
}

#[test]
fn a_file_that_is_cut_off_ends_early() {
    for name in ["sweep.ogg", "sweep.mp3", "sweep.flac"] {
        let mut file = data(name);
        file.truncate(file.len() / 2);
        let mut d = open(file);
        let mut got = Vec::new();
        let end = loop {
            match d.next(&mut got) {
                Step::Done => {}
                end => break end,
            }
        };
        assert_eq!(end, Step::End, "{name}");
        assert!(got.len() > FRAMES / 2 && got.len() < FRAMES * 2 && error(&got, 0) < 0.03, "{name}: {}", got.len());
    }
}

#[test]
fn damage_in_the_middle_does_not_move_the_rest() {
    let mut file = data("sweep.ogg");
    let half = file.len() / 2;
    file[half..half + 3000].fill(0);
    let mut d = open(file);
    let got = rest(&mut d);
    let tail = 100_000;
    assert!(got.len() <= FRAMES * 2);
    assert!(error(&got[got.len() - tail * 2..], FRAMES - tail) < 0.03);
}

/// A file on the disk is read by several at once: while it plays, its loudness is measured.
#[test]
fn readers_of_one_file_do_not_disturb_each_other() {
    for name in ["sweep.ogg", "sweep.mp3", "sweep.flac", "sweep.m4a"] {
        let file = Reader::file(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/").to_owned() + name).unwrap();
        let mut one = Decoder::open(&file).unwrap().unwrap();
        let mut other = Decoder::open(&file).unwrap().unwrap();
        assert_eq!((one.seek(100_000), other.seek(300_000)), (Step::Done, Step::Done));
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..8 {
            assert_eq!((one.next(&mut a), other.next(&mut b)), (Step::Done, Step::Done), "{name}");
        }
        let (a, b) = (error(&a, 100_000), error(&b, 300_000));
        assert!(a < 0.03 && b < 0.03, "{name}: {a} {b}");
    }
}
