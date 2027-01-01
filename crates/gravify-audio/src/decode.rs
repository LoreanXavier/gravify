//! Turns a file into frames: two channels, 32 bit floating point, exactly those that belong to the song.
//!
//! Nothing here waits. When the file runs dry the caller gets [`Step::Dry`] and calls again when there is more.

use crate::mp3::Mp3;
use crate::mp4;
use crate::ogg::Vorbis;
use crate::stream::{Reader, Watch};
use std::io::{ErrorKind, Read};
use std::ops::RangeInclusive;
use std::panic::{catch_unwind, AssertUnwindSafe};
use symphonia::core::audio::{AudioBuffer, AudioBufferRef, SampleBuffer, Signal};
use symphonia::core::codecs::{CodecParameters, Decoder as Codec, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{Limit, MetadataOptions};
use symphonia::core::probe::Hint;
use symphonia::core::units::TimeBase;

/// Bytes that have to be there before a packet is read.
const LOOK: u64 = 96 * 1024;
/// The same for a file that grows. The largest usual packet fits in, together with what is read ahead.
const LOOK_GROWN: u64 = 64 * 1024;
/// Frames decoded before the target of a jump, so that the codec has what it refers to.
const RUN_UP: u64 = 4096;
/// Packets in a row that may be damaged.
pub(crate) const DAMAGED: u32 = 100;

#[derive(Debug)]
pub(crate) enum Fault {
    /// Data is missing for now.
    Dry,
    /// It cannot be told which frames these are.
    Lost,
    Broken(String),
}

impl From<std::io::Error> for Fault {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == ErrorKind::WouldBlock {
            Fault::Dry
        } else {
            Fault::Broken(e.to_string())
        }
    }
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        match e {
            Error::IoError(e) => e.into(),
            e => Fault::Broken(e.to_string()),
        }
    }
}

impl From<&str> for Fault {
    fn from(e: &str) -> Self {
        Fault::Broken(e.into())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Done,
    /// Nothing to go on with yet.
    Dry,
    End,
    Failed(String),
}

/// Appends what was decoded as two channels.
pub(crate) fn stereo(b: &AudioBufferRef<'_>, out: &mut Vec<f32>) {
    if let AudioBufferRef::F32(b) = b {
        return planar(b, out);
    }
    let channels = b.spec().channels.count();
    let mut samples = SampleBuffer::<f32>::new(b.capacity() as u64, *b.spec());
    samples.copy_interleaved_ref(b.clone());
    let samples = samples.samples();
    match channels {
        0 => {}
        1 => out.extend(samples.iter().flat_map(|s| [*s, *s])),
        2 => out.extend_from_slice(samples),
        n => out.extend(samples.chunks_exact(n).flat_map(|f| mix(n, |c| f[c]))),
    }
}

fn planar(b: &AudioBuffer<f32>, out: &mut Vec<f32>) {
    match b.spec().channels.count() {
        0 => {}
        1 => out.extend(b.chan(0).iter().flat_map(|s| [*s, *s])),
        2 => out.extend(b.chan(0).iter().zip(b.chan(1)).flat_map(|(l, r)| [*l, *r])),
        n => out.extend((0..b.frames()).flat_map(|i| mix(n, |c| b.chan(c)[i]))),
    }
}

/// Front left and right, the center on both, then the pairs behind. The bass channel is left out.
fn mix(channels: usize, at: impl Fn(usize) -> f32) -> [f32; 2] {
    const PART: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let (mut l, mut r, mut sum) = (at(0), at(1), 1.0);
    if channels != 4 {
        l += at(2) * PART;
        r += at(2) * PART;
        sum += PART;
    }
    let pairs = match channels {
        4 => 2,
        5 => 3,
        _ => 4,
    };
    for pair in (pairs..channels.saturating_sub(1)).step_by(2) {
        l += at(pair) * PART;
        r += at(pair + 1) * PART;
        sum += PART;
    }
    [l / sum, r / sum]
}

/// Everything except Ogg Vorbis and MP3.
struct Other {
    source: Reader,
    watch: Watch,
    format: Box<dyn FormatReader>,
    codec: Box<dyn Codec>,
    track: u32,
    base: TimeBase,
    rate: u32,
    /// Frames before the song.
    skip: u64,
    total: Option<u64>,
    /// The frame that comes next.
    pos: u64,
    /// Frame reached by `format` (used for sequential seeks on growing streams).
    at: u64,
    ready: Vec<f32>,
    /// A read failed in the middle of something.
    torn: bool,
    /// A jump that is not through, and whether only the packets right before it are missing.
    aim: Option<(u64, bool)>,
    damaged: u32,
}

impl Other {
    fn probe_format(reader: Reader) -> Result<Box<dyn FormatReader>, Fault> {
        let stream = MediaSourceStream::new(Box::new(reader), MediaSourceStreamOptions::default());
        let options = FormatOptions { enable_gapless: true, ..Default::default() };
        let about = MetadataOptions { limit_metadata_bytes: Limit::Default, limit_visual_bytes: Limit::Maximum(0) };
        Ok(symphonia::default::get_probe().format(&Hint::new(), stream, &options, &about)?.format)
    }

    fn open(reader: Reader, head: &[u8]) -> Result<Self, Fault> {
        let source = reader.again()?;
        let watch = reader.watch();
        let edit = if head.get(4..8) == Some(b"ftyp") { mp4::edit(&mut reader.again()?)? } else { None };
        let probed = Self::probe_format(reader);
        // Some readers of headers swallow errors.
        if watch.ran_dry() {
            return Err(Fault::Dry);
        }
        let format = probed?;
        let known = |p: &CodecParameters| p.codec != CODEC_TYPE_NULL && p.sample_rate.is_some();
        let track = format.tracks().iter().find(|t| known(&t.codec_params)).ok_or("no sound in this file")?;
        let (id, params) = (track.id, track.codec_params.clone());
        let codec = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
        let rate = params.sample_rate.unwrap_or(44100);
        let mut other = Self {
            source,
            watch,
            format,
            codec,
            track: id,
            base: params.time_base.unwrap_or(TimeBase::new(1, rate)),
            rate,
            skip: 0,
            total: None,
            pos: 0,
            at: 0,
            ready: Vec::new(),
            torn: false,
            aim: None,
            damaged: 0,
        };
        // Only the codec knows the real rate.
        other.fill()?;
        let real = other.rate;
        let scaled = |v: u64, scale: u32| (u128::from(v) * u128::from(real) / u128::from(scale.max(1))) as u64;
        other.total = params.n_frames.map(|n| other.frame(n));
        if let Some(edit) = edit {
            other.skip = scaled(edit.skip, edit.scale);
            let rest = other.total.map(|n| n.saturating_sub(other.skip));
            other.total = match (edit.length.map(|l| scaled(l, edit.scale)), rest) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            // Up to now nothing was known of the frames to skip.
            let early = (other.skip as usize * 2).min(other.ready.len());
            other.ready.drain(..early);
        }
        if let Some(total) = other.total {
            other.ready.truncate(total as usize * 2);
        }
        if other.watch.ran_dry() {
            return Err(Fault::Dry);
        }
        Ok(other)
    }

    fn reopen_format(&mut self) -> Result<(), Fault> {
        let reader = self.source.again()?;
        let watch = reader.watch();
        let format = Self::probe_format(reader);
        if watch.ran_dry() {
            return Err(Fault::Dry);
        }
        self.format = format?;
        self.watch = watch;
        self.at = 0;
        Ok(())
    }

    /// Goes on from packet to packet until the one with this frame. It can be called again when data was missing.
    fn scan_to(&mut self, goal: u64) -> Result<(), Fault> {
        loop {
            if !self.watch.grown(LOOK_GROWN) {
                return Err(Fault::Dry);
            }
            let packet = match self.format.next_packet() {
                Ok(packet) if packet.track_id() == self.track => packet,
                Ok(_) => continue,
                Err(Error::ResetRequired) => return Ok(()),
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(()),
                Err(Error::DecodeError(_)) if self.damaged < DAMAGED => {
                    self.damaged += 1;
                    continue;
                }
                Err(e) => {
                    self.torn = true;
                    return Err(e.into());
                }
            };
            let end = self.frame(packet.ts().saturating_add(packet.dur()));
            self.at = end;
            if end > goal {
                self.codec.reset();
                match self.codec.decode(&packet) {
                    Ok(buffer) => {
                        self.damaged = 0;
                        self.rate = buffer.spec().rate;
                        stereo(&buffer, &mut self.ready);
                    }
                    Err(Error::DecodeError(_)) if self.damaged < DAMAGED => {
                        self.damaged += 1;
                        self.ready.resize(self.frame(packet.dur()) as usize * 2, 0.0);
                    }
                    Err(e) => return Err(e.into()),
                }
                let start = self.frame(packet.ts()) as i64 - self.skip as i64;
                let early = (self.pos as i64 - start).max(0) as usize * 2;
                self.ready.drain(..early.min(self.ready.len()));
                if let Some(total) = self.total {
                    self.ready.truncate((total - self.pos) as usize * 2);
                }
                return Ok(());
            }
        }
    }

    /// The place in the file, in frames, that belongs to a time stamp.
    fn frame(&self, ts: u64) -> u64 {
        let (n, d) = (u128::from(self.base.numer) * u128::from(self.rate), u128::from(self.base.denom.max(1)));
        ((u128::from(ts) * n + d / 2) / d) as u64
    }

    fn time_stamp(&self, frame: u64) -> u64 {
        let n = u128::from(self.base.numer) * u128::from(self.rate);
        (u128::from(frame) * u128::from(self.base.denom) / n.max(1)) as u64
    }

    /// Decodes until something is ready. `false` at the end.
    fn fill(&mut self) -> Result<bool, Fault> {
        while self.ready.is_empty() {
            if self.total.is_some_and(|t| self.pos >= t) {
                return Ok(false);
            }
            if !self.watch.grown(LOOK_GROWN) {
                return Err(Fault::Dry);
            }
            let packet = match self.format.next_packet() {
                Ok(packet) if packet.track_id() == self.track => packet,
                Ok(_) => continue,
                Err(Error::ResetRequired) => return Ok(false),
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(false),
                Err(Error::DecodeError(_)) if self.damaged < DAMAGED => {
                    self.damaged += 1;
                    continue;
                }
                Err(e) => {
                    self.torn = true;
                    return Err(e.into());
                }
            };
            self.at = self.frame(packet.ts().saturating_add(packet.dur()));
            match self.codec.decode(&packet) {
                Ok(buffer) => {
                    self.damaged = 0;
                    self.rate = buffer.spec().rate;
                    stereo(&buffer, &mut self.ready);
                }
                Err(Error::DecodeError(_)) if self.damaged < DAMAGED => {
                    self.damaged += 1;
                    self.ready.resize(self.frame(packet.dur()) as usize * 2, 0.0);
                }
                Err(e) => {
                    self.torn = true;
                    return Err(e.into());
                }
            }
            // Only what comes after the last frame that was given away and before the end of the song.
            let start = self.frame(packet.ts()) as i64 - self.skip as i64;
            let early = (self.pos as i64 - start).max(0) as usize * 2;
            self.ready.drain(..early.min(self.ready.len()));
            if let Some(total) = self.total {
                self.ready.truncate((total - self.pos) as usize * 2);
            }
        }
        Ok(true)
    }

    fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, Fault> {
        if self.torn || self.aim.is_some() {
            self.seek(self.pos)?;
        }
        if !self.fill()? {
            return Ok(false);
        }
        self.pos += self.ready.len() as u64 / 2;
        out.append(&mut self.ready);
        Ok(true)
    }

    fn seek(&mut self, target: u64) -> Result<(), Fault> {
        if self.torn || self.aim != Some((target, true)) {
            self.ready.clear();
            self.pos = target;
            self.aim = Some((target, false));
            if self.total.is_none_or(|t| target < t) {
                self.go((target + self.skip).saturating_sub(RUN_UP), target)?;
            }
            self.aim = Some((target, true));
        }
        self.fill()?;
        self.aim = None;
        Ok(())
    }

    /// The next packet will be the one with frame `goal`, or a few before it.
    fn go(&mut self, goal: u64, target: u64) -> Result<(), Fault> {
        let ts = self.time_stamp(goal);
        match self.format.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts, track_id: self.track }) {
            Ok(_) => {
                self.at = goal;
                self.codec.reset();
            }
            // Its length is not known yet, so there is no other way than from packet to packet.
            Err(Error::SeekError(_)) if self.source.len().is_none() => {
                if self.torn || self.at > goal {
                    self.reopen_format()?;
                    self.torn = false;
                }
                self.scan_to(goal)?;
            }
            Err(Error::SeekError(_)) if self.total.is_none() => self.total = Some(target),
            Err(e) => {
                self.torn = true;
                return Err(e.into());
            }
        }
        self.torn = false;
        Ok(())
    }
}

enum Kind {
    Vorbis(Box<Vorbis>),
    Mp3(Box<Mp3>),
    Other(Box<Other>),
}

pub struct Decoder {
    kind: Kind,
    watch: Watch,
}

fn open(reader: &Reader) -> Result<Decoder, Fault> {
    let mut head = Vec::new();
    reader.again()?.take(1024).read_to_end(&mut head)?;
    if head.windows(4).any(|w| w == b"OggS") {
        let vorbis = Vorbis::open(reader.again()?)?;
        return Ok(Decoder { watch: vorbis.watch(), kind: Kind::Vorbis(Box::new(vorbis)) });
    }
    if let Some(mp3) = Mp3::open(reader.again()?)? {
        return Ok(Decoder { watch: mp3.watch(), kind: Kind::Mp3(Box::new(mp3)) });
    }
    let reader = reader.again()?;
    let watch = reader.watch();
    Ok(Decoder { kind: Kind::Other(Box::new(Other::open(reader, &head)?)), watch })
}

/// Some readers panic on a file that is damaged, or made to do that. Such a song ends, and the player goes on.
fn guarded<T>(read: impl FnOnce() -> Result<T, Fault>) -> Result<T, Fault> {
    catch_unwind(AssertUnwindSafe(read)).unwrap_or(Err(Fault::Lost))
}

/// Frames in a second that a real file can have. Others would only ask for memory and time.
const RATES: RangeInclusive<u32> = 2000..=768_000;

impl Decoder {
    fn watch(&self) -> &Watch {
        match &self.kind {
            Kind::Other(o) => &o.watch,
            _ => &self.watch,
        }
    }
    /// `None` if the beginning of the file is not there yet. It has to be called again then.
    pub fn open(reader: &Reader) -> Result<Option<Self>, String> {
        let watch = reader.watch();
        if !watch.ahead(LOOK) {
            return Ok(None);
        }
        match guarded(|| open(reader)) {
            Ok(decoder) if !RATES.contains(&decoder.rate()) => Err("no song has such a rate".into()),
            Ok(decoder) => Ok(Some(decoder)),
            Err(Fault::Dry) => Ok(None),
            Err(Fault::Lost) => Err("the file is damaged".into()),
            Err(Fault::Broken(reason)) => Err(watch.error().map_or(reason, |e| e.to_string())),
        }
    }

    /// Whether so many bytes follow in a file that grows. If not, the owner is told when they do.
    pub(crate) fn grown(&self, n: u64) -> bool {
        self.watch().grown(n)
    }

    /// Monotonic count of bytes available or received on the underlying reader.
    pub(crate) fn progress(&self) -> u64 {
        self.watch().progress()
    }

    pub(crate) fn whole(&self) -> bool {
        self.watch().whole()
    }

    pub fn rate(&self) -> u32 {
        match &self.kind {
            Kind::Vorbis(v) => v.rate,
            Kind::Mp3(m) => m.rate,
            Kind::Other(o) => o.rate,
        }
    }

    /// Frames of the whole song, if it can be told yet.
    pub fn total(&mut self) -> Option<u64> {
        match &mut self.kind {
            Kind::Vorbis(v) => v.total(),
            Kind::Mp3(m) => m.total(),
            Kind::Other(o) => o.total,
        }
    }

    fn step(&self, result: Result<bool, Fault>, dry: bool) -> Step {
        match result {
            Err(Fault::Dry) => Step::Dry,
            // Some readers turn a missing piece into an error of their own.
            Err(_) if dry => Step::Dry,
            Ok(true) => Step::Done,
            Ok(false) => Step::End,
            Err(Fault::Lost) => Step::Failed("the file is damaged".into()),
            Err(Fault::Broken(reason)) => Step::Failed(self.watch().error().map_or(reason, |e| e.to_string())),
        }
    }

    /// Appends the next frames, left and right by turns.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Step {
        if !self.watch().ahead(LOOK) {
            return Step::Dry;
        }
        let result = guarded(|| match &mut self.kind {
            Kind::Vorbis(v) => v.next().map(|f| f.map(|(_, mut frames)| out.append(&mut frames)).is_some()),
            Kind::Mp3(m) => m.next(out),
            Kind::Other(o) => o.next(out),
        });
        let dry = self.watch().ran_dry();
        self.step(result, dry)
    }

    /// The next frame will be this one. After [`Step::Dry`] it has to be called again.
    pub fn seek(&mut self, frame: u64) -> Step {
        let result = guarded(|| match &mut self.kind {
            Kind::Vorbis(v) => v.seek(frame),
            Kind::Mp3(m) => m.seek(frame),
            Kind::Other(o) => o.seek(frame),
        });
        let dry = self.watch().ran_dry();
        if dry {
            return Step::Dry;
        }
        self.step(result.map(|_| true), dry)
    }
}
