//! Ogg Vorbis: our own reading of the pages, so that the first and last frame are exact and a jump needs few reads.
//! The packets are decoded by Symphonia.

use crate::decode::{stereo, Fault};
use crate::stream::{Reader, Watch};
use crate::window::{Window, READ};
use std::collections::VecDeque;
use symphonia::core::audio::AudioBufferRef;
use symphonia::core::codecs::{CodecParameters, Decoder as _, DecoderOptions, CODEC_TYPE_VORBIS};
use symphonia::core::formats::Packet;
use symphonia::default::codecs::VorbisDecoder;

const HEADER: usize = 27;
/// The largest page there can be.
const PAGE: u64 = 65307;
/// Frames before the target of a jump that are decoded for nothing, as a block needs the one before it.
const RUN_UP: u64 = 8192;

const fn crc_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04c1_1db7 } else { c << 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC: [u32; 256] = crc_table();

/// The checksum of a page. Its own field counts as zero.
pub fn checksum(page: &[u8]) -> u32 {
    let step = |c: u32, b: &u8| (c << 8) ^ CRC[((c >> 24) as u8 ^ b) as usize];
    let c = page[..22].iter().chain(&[0; 4]).fold(0, step);
    page[26..].iter().fold(c, step)
}

struct Page {
    at: u64,
    end: u64,
    continued: bool,
    first: bool,
    last: bool,
    /// Frames of the stream up to the last packet that ends here, if one does.
    granule: Option<u64>,
    serial: u32,
    /// Each packet, and whether it ends on this page.
    packets: Vec<(Vec<u8>, bool)>,
}

struct Pages(Window);

impl Pages {
    /// The next whole page, whatever lies before it.
    fn next(&mut self) -> Result<Option<Page>, Fault> {
        let w = &mut self.0;
        loop {
            if !w.fill(HEADER)? {
                return Ok(None);
            }
            if &w.buf[..4] != b"OggS" {
                let next = w.buf[1..].windows(4).position(|w| w == b"OggS").map(|i| i + 1);
                w.drop_front(next.unwrap_or(w.buf.len() - 3));
                continue;
            }
            let lacing = HEADER + w.buf[26] as usize;
            if !w.fill(lacing)? {
                return Ok(None);
            }
            let size = lacing + w.buf[HEADER..lacing].iter().map(|l| *l as usize).sum::<usize>();
            let whole = w.fill(size)?;
            let sum = u32::from_le_bytes(w.buf[22..26].try_into().unwrap());
            if !whole || checksum(&w.buf[..size]) != sum {
                w.drop_front(4);
                continue;
            }
            let b = &w.buf[..size];
            let granule = u64::from_le_bytes(b[6..14].try_into().unwrap());
            let mut packets = Vec::new();
            let (mut from, mut to) = (lacing, lacing);
            for l in &b[HEADER..lacing] {
                to += *l as usize;
                if *l < 255 {
                    packets.push((b[from..to].to_vec(), true));
                    from = to;
                }
            }
            if to > from {
                packets.push((b[from..to].to_vec(), false));
            }
            let page = Page {
                at: w.base,
                end: w.base + size as u64,
                continued: b[5] & 1 != 0,
                first: b[5] & 2 != 0,
                last: b[5] & 4 != 0,
                granule: (granule != u64::MAX).then_some(granule),
                serial: u32::from_le_bytes(b[14..18].try_into().unwrap()),
                packets,
            };
            w.drop_front(size);
            return Ok(Some(page));
        }
    }

    fn next_of(&mut self, serial: u32) -> Result<Option<Page>, Fault> {
        while let Some(page) = self.next()? {
            if page.serial == serial {
                return Ok(Some(page));
            }
        }
        Ok(None)
    }

    /// Whether nothing but an empty last page follows.
    fn over(&mut self) -> Result<bool, Fault> {
        let w = &mut self.0;
        Ok(!w.fill(HEADER)? || &w.buf[..4] == b"OggS" && w.buf[5] & 4 != 0 && w.buf[26] == 0)
    }
}

/// Puts packets together that go over several pages.
#[derive(Default)]
struct Joiner(Vec<u8>);

impl Joiner {
    fn take(&mut self, page: &mut Page) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut packets: VecDeque<_> = std::mem::take(&mut page.packets).into();
        if !page.continued {
            self.0.clear();
        } else if self.0.is_empty() {
            // Its beginning was not read.
            packets.pop_front();
        }
        for (data, whole) in packets {
            if self.0.is_empty() {
                self.0 = data;
            } else {
                self.0.extend(data);
            }
            if whole {
                out.push(std::mem::take(&mut self.0));
            }
        }
        out
    }
}

/// Names and values that the file carries. Empty if it has none.
pub(crate) fn comments(reader: Reader) -> Vec<(String, String)> {
    let mut pages = Pages(Window::new(reader));
    let (mut joiner, mut serial) = (Joiner::default(), None);
    // They are in the second packet of the stream.
    while let Ok(Some(mut page)) = pages.next() {
        if page.packets.first().is_some_and(|p| page.first && p.0.starts_with(b"\x01vorbis")) {
            serial = Some(page.serial);
        }
        if serial != Some(page.serial) {
            continue;
        }
        for packet in joiner.take(&mut page) {
            if let Some(body) = packet.strip_prefix(b"\x03vorbis") {
                return list(body).unwrap_or_default();
            }
            if packet.starts_with(b"\x05vorbis") {
                return Vec::new();
            }
        }
    }
    Vec::new()
}

fn list(mut body: &[u8]) -> Option<Vec<(String, String)>> {
    let number = |body: &mut &[u8]| {
        let (n, rest) = body.split_first_chunk::<4>()?;
        *body = rest;
        Some(u32::from_le_bytes(*n) as usize)
    };
    let maker = number(&mut body)?;
    body = body.get(maker..)?;
    let mut out = Vec::new();
    for _ in 0..number(&mut body)? {
        let length = number(&mut body)?;
        let (text, rest) = body.split_at_checked(length)?;
        body = rest;
        if let Some((key, value)) = String::from_utf8_lossy(text).split_once('=') {
            out.push((key.to_owned(), value.to_owned()));
        }
    }
    Some(out)
}

pub(crate) struct Vorbis {
    pages: Pages,
    serial: u32,
    codec: VorbisDecoder,
    joiner: Joiner,
    pub rate: u32,
    /// The first page with sound.
    data_at: u64,
    /// The count of frames in the file at which the song starts.
    origin: u64,
    total: Option<u64>,
    /// Decoded, but the page that says where it belongs has not come yet.
    hold: Vec<f32>,
    /// What that page says, and whether it is marked as the last one.
    count: Option<(u64, bool)>,
    /// The frame behind the last one that was given away. Unknown after a jump.
    pos: Option<u64>,
    /// Frames ready to be given away, and the place of the first one.
    ready: Option<(u64, Vec<f32>)>,
    ended: bool,
    /// The end of a page in a file that still grows, and the frames up to it. The search goes on from here.
    seen: Option<(u64, u64)>,
}

impl Vorbis {
    pub fn open(reader: Reader) -> Result<Self, Fault> {
        let mut pages = Pages(Window::new(reader));
        let mut joiner = Joiner::default();
        let mut headers: Vec<Vec<u8>> = Vec::new();
        let mut serial = None;
        while headers.len() < 3 {
            let mut page = pages.next()?.ok_or("no Vorbis in this file")?;
            if serial.is_none() {
                // Other streams, or a page of somebody's own, may come first.
                let ours = page.first && page.packets.first().is_some_and(|p| p.0.starts_with(b"\x01vorbis"));
                if !ours {
                    continue;
                }
                serial = Some(page.serial);
            }
            if serial == Some(page.serial) {
                headers.extend(joiner.take(&mut page));
            }
        }
        let ident = &headers[0];
        let rate = ident.get(12..16).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        if rate == 0 || !headers[2].starts_with(b"\x05vorbis") {
            return Err("broken Vorbis headers".into());
        }
        let mut params = CodecParameters::new();
        let extra = [&ident[..], &headers[2][..]].concat();
        params.for_codec(CODEC_TYPE_VORBIS).with_sample_rate(rate).with_extra_data(extra.into());
        let codec = VorbisDecoder::try_new(&params, &DecoderOptions::default())?;
        let mut v = Self {
            data_at: pages.0.base,
            pages,
            serial: serial.unwrap_or_default(),
            codec,
            joiner,
            rate,
            origin: 0,
            total: None,
            hold: Vec::new(),
            count: None,
            pos: None,
            ready: None,
            ended: false,
            seen: None,
        };
        v.begin()?;
        v.total();
        Ok(v)
    }

    pub fn watch(&self) -> Watch {
        self.pages.0.reader.watch()
    }

    /// Reads the first page with sound and learns from it where the song starts.
    fn begin(&mut self) -> Result<(), Fault> {
        loop {
            let Some(page) = self.pages.next_of(self.serial)? else {
                self.ended = true;
                return Ok(());
            };
            let (granule, last) = (page.granule, page.last);
            self.decode(page);
            let Some(granule) = granule else { continue };
            let mut frames = std::mem::take(&mut self.hold);
            let n = frames.len() as u64 / 2;
            if last || granule < n && self.pages.over()? {
                frames.truncate(granule as usize * 2);
                self.ended = true;
                self.total = Some(granule.min(n));
            } else {
                self.origin = granule.saturating_sub(n);
                // Fewer frames than were decoded: the first ones do not belong to the song.
                frames.drain(..n.saturating_sub(granule) as usize * 2);
            }
            self.pos = Some(frames.len() as u64 / 2);
            self.ready = Some((0, frames));
            return Ok(());
        }
    }

    fn decode(&mut self, mut page: Page) {
        for packet in self.joiner.take(&mut page) {
            let packet = Packet::new_from_boxed_slice(0, 0, 0, packet.into());
            // What cannot be decoded leaves a gap, which the count of the page reveals.
            if let Ok(AudioBufferRef::F32(b)) = self.codec.decode(&packet) {
                stereo(&AudioBufferRef::F32(b), &mut self.hold);
            }
        }
    }

    /// Frames of the song, as soon as the end of the file is there.
    pub fn total(&mut self) -> Option<u64> {
        if self.total.is_none() {
            let len = self.pages.0.reader.len()?;
            if self.pages.0.reader.holds(len.saturating_sub(2 * PAGE), 2 * PAGE) {
                let _ = self.find_total();
            }
        }
        self.total
    }

    fn find_total(&mut self) -> Result<u64, Fault> {
        if let Some(total) = self.total {
            return Ok(total);
        }
        let mut pages = Pages(Window::new(self.pages.0.reader.again()?));
        let len = pages.0.reader.len().ok_or(Fault::Dry)?;
        pages.0.go(len.saturating_sub(2 * PAGE).max(self.data_at))?;
        let mut end = None;
        while let Some(page) = pages.next_of(self.serial)? {
            end = page.granule.or(end);
        }
        let total = end.ok_or("the end of the file is missing")?.saturating_sub(self.origin);
        self.total = Some(total);
        Ok(total)
    }

    /// The next frames and the place of the first one. `None` at the end.
    pub fn next(&mut self) -> Result<Option<(u64, Vec<f32>)>, Fault> {
        if let Some(ready) = self.ready.take() {
            return Ok(Some(ready));
        }
        while !self.ended {
            if self.count.is_none() {
                let Some(page) = self.pages.next_of(self.serial)? else {
                    // Cut off. What was decoded has no count, but it follows what came before.
                    self.ended = true;
                    let rest = std::mem::take(&mut self.hold);
                    return Ok(self.pos.filter(|_| !rest.is_empty()).map(|p| (p, rest)));
                };
                self.count = page.granule.map(|granule| (granule, page.last));
                self.ended = page.last;
                self.decode(page);
            }
            let Some((granule, marked)) = self.count else { continue };
            let end = granule.saturating_sub(self.origin);
            let n = self.hold.len() as u64 / 2;
            // Some files do not mark their last page. It matters where the count is short or has to tell the place.
            let last = marked
                || self.pos.is_none_or(|pos| end < pos + n)
                    && self.total.map_or_else(|| self.pages.over(), |total| Ok(end >= total))?;
            self.ended = last;
            self.count = None;
            let mut frames = std::mem::take(&mut self.hold);
            let start = match self.pos {
                Some(pos) => {
                    if last {
                        frames.truncate(end.saturating_sub(pos) as usize * 2);
                    } else if end > pos + n && end - pos - n < u64::from(self.rate) {
                        // Something could not be decoded. Silence keeps the rest in its place.
                        frames.resize((end - pos) as usize * 2, 0.0);
                    }
                    pos
                }
                // Where the last page starts cannot be told, as it may be cut.
                None if last => return Err(Fault::Lost),
                None => {
                    let early = n.saturating_sub(end);
                    frames.drain(..early as usize * 2);
                    end - (n - early)
                }
            };
            self.pos = Some(if last { start + frames.len() as u64 / 2 } else { end.max(start) });
            if !frames.is_empty() {
                return Ok(Some((start, frames)));
            }
        }
        Ok(None)
    }

    fn restart(&mut self, at: u64) -> Result<(), Fault> {
        self.pages.0.go(at)?;
        self.codec.reset();
        self.joiner.0.clear();
        self.hold.clear();
        self.count = None;
        (self.pos, self.ready, self.ended) = (None, None, false);
        Ok(())
    }

    /// Finds the end of a page shortly before `goal`. `None` stands for the start.
    fn find(&mut self, goal: u64, total: u64) -> Result<Option<u64>, Fault> {
        let len = self.pages.0.reader.len().ok_or(Fault::Dry)?;
        let (mut low, mut high) = ((self.data_at, 0), (len, total));
        let mut found = None;
        for turn in 0..40 {
            if goal - low.1 <= u64::from(self.rate) || high.0 <= low.0 + READ as u64 {
                break;
            }
            let (bytes, frames) = (high.0 - low.0, (high.1.saturating_sub(low.1)).max(1));
            // Most files are even enough for a good guess. The others are halved.
            let guess = if turn % 6 < 4 {
                let ahead = u128::from(bytes) * u128::from(goal - low.1) / u128::from(frames);
                low.0 + (ahead as u64).saturating_sub(READ as u64).min(bytes)
            } else {
                low.0 + bytes / 2
            };
            self.pages.0.go(guess)?;
            let page = loop {
                match self.pages.next_of(self.serial)? {
                    Some(p) if p.at < high.0 && p.granule.is_none() => {}
                    p => break p.filter(|p| p.at < high.0),
                }
            };
            match page.and_then(|p| Some((p.end, p.granule?.saturating_sub(self.origin)))) {
                Some((end, frames)) if frames <= goal => {
                    low = (end, frames);
                    found = Some(end);
                }
                Some((_, frames)) if guess > low.0 => high = (guess, frames),
                None if guess > low.0 => high = (guess, high.1),
                // The page right behind the lower bound is already too far.
                _ => break,
            }
        }
        Ok(found)
    }

    /// The next call of [`Self::next`] starts with exactly this frame.
    pub fn seek(&mut self, target: u64) -> Result<(), Fault> {
        if self.pages.0.reader.len().is_none() {
            return self.seek_linear(target);
        }
        let total = self.find_total()?;
        if target >= total {
            self.restart(self.data_at)?;
            self.ended = true;
            return Ok(());
        }
        let mut run_up = RUN_UP;
        loop {
            let place = if target > run_up { self.find(target - run_up, total)? } else { None };
            match place {
                Some(at) => self.restart(at)?,
                None => {
                    self.restart(self.data_at)?;
                    self.begin()?;
                }
            }
            loop {
                match self.next() {
                    Ok(Some((start, mut frames))) if start <= target => {
                        if start + frames.len() as u64 / 2 > target {
                            frames.drain(..(target - start) as usize * 2);
                            self.ready = Some((target, frames));
                            return Ok(());
                        }
                    }
                    // Landed too late to tell what comes before the target.
                    Ok(Some(_)) | Err(Fault::Lost) if place.is_some() => break,
                    Ok(_) => return Ok(()),
                    Err(fault) => return Err(fault),
                }
            }
            run_up = run_up * 4 + u64::from(self.rate);
        }
    }

    /// Seeks in a sequentially growing stream whose final length is not known yet.
    fn seek_linear(&mut self, target: u64) -> Result<(), Fault> {
        let mut run_up = RUN_UP;
        loop {
            let goal = target.saturating_sub(run_up);
            let mut place = self.seen.filter(|s| s.1 <= goal).map(|s| s.0);
            if goal > 0 {
                let mut scan = Pages(Window::new(self.pages.0.reader.again()?));
                scan.0.go(place.unwrap_or(self.data_at))?;
                while let Some(page) = scan.next_of(self.serial)? {
                    let Some(granule) = page.granule else { continue };
                    let frames = granule.saturating_sub(self.origin);
                    if frames <= goal {
                        place = Some(page.end);
                        self.seen = Some((page.end, frames));
                    } else {
                        break;
                    }
                }
            }
            match place {
                Some(at) => self.restart(at)?,
                None => {
                    self.restart(self.data_at)?;
                    self.begin()?;
                }
            }
            loop {
                match self.next() {
                    Ok(Some((start, mut frames))) if start <= target => {
                        if start + frames.len() as u64 / 2 > target {
                            frames.drain(..(target - start) as usize * 2);
                            self.ready = Some((target, frames));
                            return Ok(());
                        }
                    }
                    Ok(Some(_)) | Err(Fault::Lost) if place.is_some() => break,
                    Ok(_) => return Ok(()),
                    Err(fault) => return Err(fault),
                }
            }
            run_up = run_up * 4 + u64::from(self.rate);
        }
    }
}
