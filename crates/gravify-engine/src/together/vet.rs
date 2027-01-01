//! Whether the decoders may open a file of somebody else: `docs/spec/jam-together.md` §9.
//!
//! They reserve memory by the numbers in a file before they read on. A song of 200 bytes can ask for terabytes that way, and a
//! program that gets no memory ends at once, which nothing can catch. So every such number has to fit into the file
//! before a decoder, or what reads the names, sees it. Whoever wants to know why a rule is here finds the place in the
//! reader of Symphonia 0.5 that it is for.

use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use std::io::{self, ErrorKind};

/// Names, pictures and tables are not larger.
const TAGS: u64 = 16 << 20;
const TABLES: u64 = 32 << 20;
/// One packet of sound.
const PACKET: u32 = 1 << 20;
/// Parts in front of the sound, and boxes in one box.
const PARTS: usize = 4096;
/// Numbers in the tables of an Ogg file, each four bytes in memory.
const BOOKS: u64 = 1 << 22;
/// Whoever looks for the first frame gives up after so much.
const SEARCH: usize = 1 << 20;

/// Sound in an M4A that is not for us.
const SOUNDS: [&[u8]; 16] = [
    b".mp3", b"alac", b"alaw", b"ulaw", b"fLaC", b"Opus", b"lpcm", b"raw ", b"sowt", b"twos", b"in24", b"in32",
    b"fl32", b"fl64", b"wave", b"ac-3",
];

/// Reads a part of the file. [`ErrorKind::WouldBlock`]: that part is still on its way.
pub type Read<'a> = &'a dyn Fn(u64, &mut [u8]) -> io::Result<usize>;

struct Source<'a> {
    read: Read<'a>,
    size: u64,
}

impl Source<'_> {
    fn bytes(&self, at: u64, length: u64) -> io::Result<Vec<u8>> {
        if length > TABLES || at.checked_add(length).is_none_or(|end| end > self.size) {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let (mut out, mut got) = (vec![0; length as usize], 0);
        while got < out.len() {
            match (self.read)(at + got as u64, &mut out[got..])? {
                0 => return Err(ErrorKind::UnexpectedEof.into()),
                n => got += n,
            }
        }
        Ok(out)
    }
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Takes a length and so many bytes behind it.
fn taken<'a>(b: &mut &'a [u8], number: fn(&[u8], usize) -> Option<u32>) -> Option<&'a [u8]> {
    let length = number(b, 0)? as usize;
    let (part, rest) = b[4..].split_at_checked(length)?;
    *b = rest;
    Some(part)
}

/// `None` as long as more of the file is needed to say it. `size` is that of the whole file.
pub fn harmless(kind: &str, size: u64, read: Read) -> Option<bool> {
    let file = Source { read, size };
    let fits = match kind {
        "mp3" => mpeg(&file),
        "flac" => flac(&file),
        "wav" => wav(&file),
        "ogg" => ogg(&file),
        "m4a" => boxes(&file),
        _ => Ok(false),
    };
    match fits {
        // Two of the readers look for Ogg first, wherever it begins.
        Ok(true) if kind != "ogg" => match file.bytes(0, size.min(1027)) {
            Ok(head) => Some(!head.windows(4).any(|w| w == b"OggS")),
            Err(e) => (e.kind() != ErrorKind::WouldBlock).then_some(false),
        },
        Ok(fits) => Some(fits),
        Err(e) if e.kind() == ErrorKind::WouldBlock => None,
        Err(_) => Some(false),
    }
}

/// The names in front of an MP3, and that frames of an MP3 are the first thing behind them that a reader knows.
fn mpeg(file: &Source) -> io::Result<bool> {
    let mut at = 0;
    for _ in 0..4 {
        let head = file.bytes(at, 10)?;
        if !head.starts_with(b"ID3") {
            break;
        }
        let size = head[6..].iter().fold(0, |n, b| n << 7 | u64::from(b & 127));
        if size > TAGS || !names(&head, file.bytes(at + 10, size)?) {
            return Ok(false);
        }
        at += 10 + size;
    }
    let (mut from, mut seen) = (at, 0);
    while seen < SEARCH {
        let length = (file.size - from).min(4096);
        let part = file.bytes(from, length)?;
        for w in part.windows(4) {
            match w {
                [0xff, b, ..] if b & 0xe0 == 0xe0 && matches!(b & 6, 2 | 4) && b & 0x18 != 8 => return Ok(true),
                // The same readers take these for a beginning too.
                [0xff, b, ..] if b & 0xf0 == 0xf0 || b & 0xfe == 0xe6 => return Ok(false),
                b"ftyp" | b"fLaC" | b"OggS" | b"RIFF" | b"FORM" | b"\x1a\x45\xdf\xa3" => return Ok(false),
                [b'I', b'D', b'3', _] => return Ok(false),
                _ => {}
            }
        }
        if length < 4096 {
            break;
        }
        (from, seen) = (from + length - 3, seen + length as usize - 3);
    }
    Ok(false)
}

fn names(head: &[u8], mut tag: Vec<u8>) -> bool {
    let (version, flags) = (head[3], head[5]);
    if flags & 0x80 != 0 && version < 4 {
        // A zero behind each 255 belongs to the writing and not to the text.
        let mut last = 0;
        tag.retain(|b| std::mem::replace(&mut last, *b) != 0xff || *b != 0);
    }
    let mut rest = &tag[..];
    if flags & 0x40 != 0 && version == 3 {
        let Some(length) = be32(rest, 0).filter(|n| matches!(n, 6 | 10)) else { return false };
        let Some(behind) = rest.get(4 + length as usize..) else { return false };
        rest = behind;
    } else if flags & 0x40 != 0 {
        // Nobody writes these, and every reader sees another length in them.
        return false;
    }
    let (word, front) = if version == 2 { (3, 6) } else { (4, 10) };
    while rest.len() >= front && rest[..word].iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        let size = &rest[word..2 * word];
        let bits = if version == 4 { 7 } else { 8 };
        let size = size.iter().fold(0, |n, b| n << bits | usize::from(*b));
        let Some(behind) = rest[front..].get(size..) else { return false };
        rest = behind;
    }
    true
}

fn flac(file: &Source) -> io::Result<bool> {
    let mut at = 4;
    for _ in 0..PARTS {
        let head = file.bytes(at, 4)?;
        let length = u64::from(be32(&head, 0).unwrap_or_default() & 0xff_ffff);
        at += 4 + length;
        if at > file.size {
            return Ok(false);
        }
        let fits = match head[0] & 127 {
            4 => comments(&file.bytes(at - length, length)?),
            6 => picture(&file.bytes(at - length, length)?),
            _ => true,
        };
        if !fits || head[0] & 128 != 0 {
            return Ok(fits);
        }
    }
    Ok(false)
}

fn picture(b: &[u8]) -> bool {
    fn inside(mut b: &[u8]) -> Option<&[u8]> {
        taken(&mut b, be32)?;
        taken(&mut b, be32)?;
        b = b.get(16..)?;
        taken(&mut b, be32)
    }
    b.get(4..).and_then(inside).is_some()
}

fn comments(mut b: &[u8]) -> bool {
    let mut inside = || {
        taken(&mut b, le32)?;
        let count = le32(b, 0)?;
        b = &b[4..];
        for _ in 0..count {
            let line = String::from_utf8_lossy(taken(&mut b, le32)?);
            let Some((name, value)) = line.split_once('=') else { continue };
            // A picture is hidden in the text, with lengths of its own.
            if name.to_lowercase() == "metadata_block_picture" && !hidden(value).is_some_and(|p| picture(&p)) {
                return None;
            }
        }
        Some(())
    };
    inside().is_some()
}

fn hidden(text: &str) -> Option<Vec<u8>> {
    let lax = GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent);
    GeneralPurpose::new(&STANDARD, lax).decode(text.trim_end_matches('=')).ok()
}

fn wav(file: &Source) -> io::Result<bool> {
    let mut at = 12;
    for _ in 0..PARTS {
        let head = file.bytes(at, 8)?;
        let length = u64::from(le32(&head, 4).unwrap_or_default());
        if head.starts_with(b"data") {
            return Ok(true);
        }
        at += 8 + length;
        if length > TAGS || at > file.size {
            return Ok(false);
        }
        if head.starts_with(b"LIST") {
            let list = file.bytes(at - length, length)?;
            let mut rest = list.get(4..).unwrap_or_default();
            while let Some(size) = le32(rest, 4) {
                let Some(behind) = rest[8..].get(size as usize..) else { return Ok(false) };
                rest = behind.get(size as usize & 1..).unwrap_or_default();
            }
        }
        at += length & 1;
    }
    Ok(false)
}

/// One stream of Vorbis from the first byte to the last, without gaps. Otherwise two readers could see two files.
fn ogg(file: &Source) -> io::Result<bool> {
    let (mut at, mut pages, mut serial) = (0, 0u32, None);
    let (mut packet, mut packets, mut open) = (Vec::new(), 0u64, false);
    while at < file.size {
        let head = file.bytes(at, 27)?;
        let lacing = file.bytes(at + 27, head[26].into())?;
        let body: u64 = lacing.iter().map(|l| u64::from(*l)).sum();
        let page = file.bytes(at, 27 + lacing.len() as u64 + body)?;
        let ours = head.starts_with(b"OggS\0") && *serial.get_or_insert(le32(&head, 14)) == le32(&head, 14);
        let next = le32(&head, 18) == Some(pages) && (head[5] & 2 != 0) == (pages == 0) && (head[5] & 1 != 0) == open;
        if !ours || !next || le32(&head, 22) != Some(gravify_audio::ogg_checksum(&page)) {
            return Ok(false);
        }
        let mut from = 27 + lacing.len();
        for l in &lacing {
            packet.extend(&page[from..from + usize::from(*l)]);
            from += usize::from(*l);
            open = *l == 255;
            if packet.len() as u64 > if packets < 3 { TAGS } else { PACKET.into() } {
                return Ok(false);
            }
            if open {
                continue;
            }
            let fits = match packets {
                0 => packet.starts_with(b"\x01vorbis"),
                1 => packet.strip_prefix(b"\x03vorbis").is_some_and(comments),
                2 => packet.starts_with(b"\x05vorbis") && books(&packet),
                // Sound begins with an even byte.
                _ => packet.first().is_none_or(|b| b & 1 == 0),
            };
            if !fits {
                return Ok(false);
            }
            packets += 1;
            packet.clear();
        }
        at += page.len() as u64;
        pages = pages.wrapping_add(1);
    }
    Ok(packets > 2)
}

/// Looks for the mark of a table at every bit, so it does not matter how the rest is read.
fn books(setup: &[u8]) -> bool {
    let mut sum = 0;
    for at in 0..setup.len() {
        let mut part = [0; 16];
        let n = (setup.len() - at).min(16);
        part[..n].copy_from_slice(&setup[at..at + n]);
        let bits = u128::from_le_bytes(part);
        for bit in 0..8 {
            let bits = bits >> bit;
            if bits & 0xff_ffff == 0x56_4342 {
                let (wide, many) = (bits >> 24 & 0xffff, bits >> 40 & 0xff_ffff);
                sum += (wide.max(1) * many) as u64;
            }
        }
    }
    sum <= BOOKS
}

/// The boxes of an M4A. Each lies in the one around it, and each table in its box.
fn boxes(file: &Source) -> io::Result<bool> {
    let (mut at, mut moov) = (0, None);
    for _ in 0..PARTS {
        if at == file.size {
            return Ok(moov == Some(true));
        }
        let head = file.bytes(at, 8)?;
        let (mut length, name) = (u64::from(be32(&head, 0).unwrap_or_default()), &head[4..]);
        if length == 1 && name == b"mdat" {
            length = file.bytes(at + 8, 8)?.iter().fold(0, |n, b| n << 8 | u64::from(*b));
            if length < 16 {
                return Ok(false);
            }
        }
        if length < 8 || at.checked_add(length).is_none_or(|end| end > file.size) {
            return Ok(false);
        }
        match name {
            b"moov" | b"meta" => {
                let inside = file.bytes(at + 8, length - 8)?;
                if moov.is_some() && name == b"moov" || !inner(name, &inside, 0) {
                    return Ok(false);
                }
                moov = moov.or((name == b"moov").then_some(true));
            }
            // Files that come in parts are films from the web.
            b"moof" | b"sidx" => return Ok(false),
            _ => {}
        }
        at += length;
    }
    Ok(false)
}

fn inner(name: &[u8], all: &[u8], deep: u8) -> bool {
    let table = |from: usize, each: u64| {
        let count = be32(all, from).map(u64::from);
        count.is_some_and(|n| n * each <= (all.len() - from - 4) as u64)
    };
    let from = match name {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" | b"udta" | b"ilst" | b"wave" => 0,
        b"meta" => 4,
        b"stco" => return table(4, 4),
        b"co64" | b"stts" => return table(4, 8),
        b"stsc" => return table(4, 12),
        b"elst" => return table(4, 12),
        b"stsz" => {
            let sizes = || all.get(12..).unwrap_or_default().as_chunks::<4>().0.iter();
            return match be32(all, 4) {
                Some(0) => table(8, 4) && sizes().all(|s| be32(s, 0) <= Some(PACKET)),
                each => each.is_some_and(|n| n <= PACKET) && all.len() >= 12,
            };
        }
        b"stsd" => {
            return all.len() <= 1 << 16
                && children(all, 8, |name, entry| {
                    // Each describes the sound with a front of fixed size and boxes behind it.
                    let front = match (name, entry.get(8..10)) {
                        (b"mp4a", Some([0, 0])) => 28,
                        (b"mp4a", Some([0, 1])) => 44,
                        (b"mp4a", Some([0, 2])) => 64,
                        (b"mp4a", _) => return false,
                        // Other sound than AAC and MP3 is in other files. What is no sound, such as the names of chapters,
                        // is passed by.
                        _ => return !SOUNDS.contains(&name),
                    };
                    deep < 8 && children(entry, front, |name, inside| inner(name, inside, deep + 1))
                });
        }
        b"esds" => return all.get(4..).is_some_and(|all| parts(all, 0)),
        b"mvex" => return false,
        b"hdlr" => return all.len() >= 24,
        b"data" => return all.len() >= 8,
        b"name" | b"mean" => return all.len() >= 4,
        _ => return true,
    };
    let tags = name == b"ilst";
    deep < 12
        && children(all, from, |name, inside| {
            if tags {
                children(inside, 0, |name, inside| inner(name, inside, deep + 1))
            } else {
                inner(name, inside, deep + 1)
            }
        })
}

/// What an `esds` box says about the decoder: parts inside parts, with lengths of another kind.
fn parts(mut all: &[u8], deep: u8) -> bool {
    // So much at the end is left alone.
    while all.len() > 2 {
        let (tag, mut length, mut at) = (all[0], 0, 1);
        for _ in 0..4 {
            let Some(b) = all.get(at) else { return false };
            (length, at) = (length << 7 | usize::from(b & 127), at + 1);
            if b & 128 == 0 {
                break;
            }
        }
        let Some((inside, rest)) = all[at..].split_at_checked(length) else { return false };
        let front = match (deep, tag, inside.get(2)) {
            // No stream that refers to another one or to an address.
            (0, 3, Some(flags)) if flags & 0xe0 == 0 => 3,
            (0, 3, _) => return false,
            (1, 4, _) => 13,
            _ => inside.len(),
        };
        if !inside.get(front..).is_some_and(|inside| parts(inside, deep + 1)) {
            return false;
        }
        all = rest;
    }
    true
}

fn children(all: &[u8], from: usize, mut fits: impl FnMut(&[u8], &[u8]) -> bool) -> bool {
    let Some(mut rest) = all.get(from..) else { return false };
    while !rest.is_empty() {
        let Some(length) = be32(rest, 0).map(|n| n as usize).filter(|n| (8..=rest.len()).contains(n)) else {
            return false;
        };
        if !fits(&rest[4..8], &rest[8..length]) {
            return false;
        }
        rest = &rest[length..];
    }
    true
}
