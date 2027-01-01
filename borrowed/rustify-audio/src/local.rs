//! Streaming Ogg Vorbis / FLAC decoding using Symphonia, and whatever else it can read for files of the listener.

use crate::growing::{GrowingAudio, GrowingReader};
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::{Error as SymError, SeekErrorKind};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Symphonia panics on some damaged files. One of them must not stop the player.
fn guarded<T>(read: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| Err("damaged audio file".into()))
}

struct AudioBytes(Arc<Vec<u8>>, std::ops::Range<usize>);

impl AsRef<[u8]> for AudioBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0[self.1.clone()]
    }
}

/// Keeps only the current decoded packet. The first is decoded synchronously
/// so the output starts with a known rate, channel count and valid audio.
pub struct StreamDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    start_ts: u64,
    packet_ts: u64,
    time_base: Option<symphonia::core::units::TimeBase>,
    packet: Option<SampleBuffer<f32>>,
    skip: usize,
    pub(crate) rate: u32,
    pub(crate) channels: usize,
    pub(crate) duration_ms: u64,
    /// The download being played, whether the open reader can seek in it, and what was said about its format.
    growing: Option<(Arc<GrowingAudio>, bool, &'static str)>,
    /// What its samples are multiplied by.
    pub(crate) gain: f32,
}

impl StreamDecoder {
    /// Plays louder or quieter than it was made, whatever the volume is.
    pub fn levelled(mut self, gain: f32) -> Self {
        self.gain = if gain.is_finite() { gain.clamp(0., 8.) } else { 1. };
        self
    }

    pub fn cached(file: File) -> Result<Self, String> {
        Self::container(Box::new(file))
    }

    /// A song that lies on this PC.
    pub fn file(path: &std::path::Path) -> Result<Self, String> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        Self::open(Box::new(File::open(path).map_err(|e| e.to_string())?), ext)
    }

    /// Plays a download from its start while the rest is still arriving.
    /// Blocks until the first packet can be decoded.
    pub fn growing(audio: Arc<GrowingAudio>) -> Result<Self, String> {
        Self::arriving(audio, "")
    }

    /// The same for a file of any kind that [`Self::file`] plays. `ext` says which.
    pub fn arriving(audio: Arc<GrowingAudio>, ext: &'static str) -> Result<Self, String> {
        let source = GrowingReader::new(&audio);
        let seekable = source.is_seekable();
        let mut stream =
            if ext.is_empty() { Self::container(Box::new(source))? } else { Self::open(Box::new(source), ext)? };
        stream.growing = Some((audio, seekable, ext));
        Ok(stream)
    }

    fn container(source: Box<dyn MediaSource>) -> Result<Self, String> {
        let mut source = MediaSourceStream::new(source, Default::default());
        let mut header = [0; 27];
        source.read_exact(&mut header).map_err(|e| e.to_string())?;
        if header.starts_with(b"fLaC") {
            source.rewind().map_err(|e| e.to_string())?;
            return Self::probe(source, "flac");
        }
        // Tests of the whole player make their songs themselves.
        #[cfg(any(test, feature = "lab"))]
        if header.starts_with(b"RIFF") {
            source.rewind().map_err(|e| e.to_string())?;
            return Self::probe(source, "wav");
        }
        // Skip any leading Ogg metadata pages without reading the whole episode.
        let mut offset = 0;
        while header.starts_with(b"OggS") {
            let mut lacing = [0u8; 255];
            let segments = &mut lacing[..header[26] as usize];
            source.read_exact(segments).map_err(|e| e.to_string())?;
            let body = segments.iter().map(|&n| n as u64).sum::<u64>();
            let mut magic = [0; 7];
            if body >= 7 {
                source.read_exact(&mut magic).map_err(|e| e.to_string())?;
                if &magic == b"\x01vorbis" {
                    source
                        .seek(SeekFrom::Start(offset))
                        .map_err(|e| e.to_string())?;
                    return Self::probe(source, "ogg");
                }
            }
            offset += 27 + segments.len() as u64 + body;
            source
                .seek(SeekFrom::Start(offset))
                .map_err(|e| e.to_string())?;
            source.read_exact(&mut header).map_err(|e| e.to_string())?;
        }
        Err("unrecognized cached audio".into())
    }

    pub fn audio(data: Arc<Vec<u8>>) -> Result<Self, String> {
        let (range, ext) = if data.starts_with(b"fLaC") {
            (0..data.len(), "flac")
        } else {
            let (start, end) = crate::ogg::ogg_stream_bounds(&data)?;
            (start..end, "ogg")
        };
        Self::open(Box::new(Cursor::new(AudioBytes(data, range))), ext)
    }

    /// A whole file in memory. `ext` is a format hint such as `wav`, `ogg`, `flac`.
    pub fn bytes(data: Arc<Vec<u8>>, ext: &str) -> Result<Self, String> {
        let all = 0..data.len();
        Self::open(Box::new(Cursor::new(AudioBytes(data, all))), ext)
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// 0 when the file does not say.
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    pub(crate) fn open(source: Box<dyn MediaSource>, ext: &str) -> Result<Self, String> {
        Self::probe(MediaSourceStream::new(source, Default::default()), ext)
    }

    fn probe(mss: MediaSourceStream, ext: &str) -> Result<Self, String> {
        guarded(|| Self::probe_format(mss, ext))
    }

    fn probe_format(mss: MediaSourceStream, ext: &str) -> Result<Self, String> {
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(ext);
        }
        let format_opts = FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &MetadataOptions::default())
            .map_err(|e| format!("probe: {e}"))?;
        let format = probed.format;
        let track = format
            .default_track()
            .ok_or_else(|| "no audio track in file".to_string())?;
        let track_id = track.id;
        let codec_params = track.codec_params.clone();
        let decoder = symphonia::default::get_codecs()
            .make(&codec_params, &DecoderOptions::default())
            .map_err(|e| format!("codec: {e}"))?;
        let mut stream = Self {
            format,
            decoder,
            track: track_id,
            start_ts: codec_params.start_ts,
            packet_ts: 0,
            time_base: codec_params.time_base,
            packet: None,
            skip: 0,
            rate: 0,
            channels: 0,
            duration_ms: 0,
            growing: None,
            gain: 1.,
        };
        if !stream.advance()? {
            return Err("decoded zero audio samples".into());
        }
        // No song has others. They would only ask for memory and time.
        if !(2000..=768_000).contains(&stream.rate) || stream.channels > 32 {
            return Err("invalid or changing audio format".into());
        }
        stream.duration_ms =
            codec_params.n_frames.unwrap_or(0).saturating_mul(1000) / stream.rate as u64;
        Ok(stream)
    }

    pub(crate) fn samples(&self) -> &[f32] {
        self.packet
            .as_ref()
            .map_or(&[], |buf| &buf.samples()[self.skip..])
    }

    /// Goes to `frame`. `false` when the song is over before it.
    pub(crate) fn seek(&mut self, frame: u64) -> Result<bool, String> {
        let began = std::time::Instant::now();
        let mut landed = guarded(|| self.seek_frame(frame));
        let place = self.packet_frame().saturating_add((self.skip / self.channels) as u64);
        // The numbers in the file led to another part of it, however sure they are of themselves.
        let astray = landed == Ok(true) && place > frame + self.rate as u64 / 2;
        if astray {
            landed = guarded(|| self.count_to(frame));
        }
        let ms = |frame: u64| frame.saturating_mul(1000) / self.rate as u64;
        let from = match &self.growing {
            None => "a whole file".into(),
            Some((audio, ..)) => {
                format!("{} KiB, {}", audio.len() >> 10, if audio.is_running() { "arriving" } else { "arrived" })
            }
        };
        let end = match &landed {
            Ok(true) if astray => format!("the file said {} ms, so it was counted from the start", ms(place)),
            Ok(true) => format!("landed at {} ms", ms(place)),
            Ok(false) => "the song is over before it".into(),
            Err(e) => format!("failed: {e}"),
        };
        gravify_log::note!("file", "to {} ms in {from}: {end}, took {} ms", ms(frame), began.elapsed().as_millis());
        landed
    }

    /// Decodes from the start up to `frame` and trusts nothing but the number of samples. Slow, and always right.
    fn count_to(&mut self, frame: u64) -> Result<bool, String> {
        if let Some((audio, _, ext)) = &self.growing {
            let (audio, gain, duration_ms) = (audio.clone(), self.gain, self.duration_ms);
            *self = Self::arriving(audio, ext)?;
            (self.gain, self.duration_ms) = (gain, self.duration_ms.max(duration_ms));
        } else {
            let to = SeekTo::TimeStamp { ts: self.start_ts, track_id: self.track };
            self.format.seek(SeekMode::Accurate, to).map_err(|e| format!("seek: {e}"))?;
            self.decoder.reset();
            if !self.advance()? {
                return Ok(false);
            }
        }
        let mut at = 0;
        loop {
            let count = (self.samples().len() / self.channels) as u64;
            if frame < at + count {
                self.skip = (frame - at) as usize * self.channels;
                return Ok(true);
            }
            at += count;
            if !self.advance()? {
                return Ok(false);
            }
        }
    }

    /// The frame of the song that the packet begins with, as the file has it.
    fn packet_frame(&self) -> u64 {
        let (num, den) = self.frames_per_tick();
        self.packet_ts.saturating_sub(self.start_ts).saturating_mul(num) / den
    }

    fn frames_per_tick(&self) -> (u64, u64) {
        self.time_base.map_or((1, 1), |tb| (tb.numer as u64 * self.rate as u64, tb.denom as u64))
    }

    fn seek_frame(&mut self, frame: u64) -> Result<bool, String> {
        // Let codecs with overlap (Vorbis) rebuild their history before
        // the requested frame. Discard the preroll, including the packet prefix.
        let start = frame.saturating_sub(self.rate as u64 / 10);
        let (num, den) = self.frames_per_tick();
        let ts = self.start_ts + start.saturating_mul(den) / num;
        if let Some((audio, false, ext)) = &self.growing {
            let (rate, channels, duration_ms) = (self.rate, self.channels, self.duration_ms);
            let next = Self::arriving(audio.clone(), ext)?;
            if (next.rate, next.channels) != (rate, channels) {
                return Err("invalid or changing audio format".into());
            }
            *self = next;
            self.duration_ms = self.duration_ms.max(duration_ms);
            if start < self.rate as u64 {
                while !self.skip_to(frame) {
                    if !self.advance()? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
        }
        match self.format.seek(
            SeekMode::Accurate,
            SeekTo::TimeStamp {
                ts,
                track_id: self.track,
            },
        ) {
            Ok(_) => {}
            Err(SymError::SeekError(SeekErrorKind::OutOfRange)) => return Ok(false),
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Ok(false)
            }
            Err(e) => return Err(format!("seek: {e}")),
        }
        self.decoder.reset();
        while self.advance()? {
            if self.skip_to(frame) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn skip_to(&mut self, frame: u64) -> bool {
        let skip = frame.saturating_sub(self.packet_frame());
        let count = (self.samples().len() / self.channels) as u64;
        if skip < count {
            self.skip = skip as usize * self.channels;
        }
        skip < count
    }

    pub(crate) fn advance(&mut self) -> Result<bool, String> {
        guarded(|| self.next_packet())
    }

    fn next_packet(&mut self) -> Result<bool, String> {
        self.skip = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                Err(SymError::ResetRequired) => return Ok(false),
                Err(e) => return Err(format!("packet: {e}")),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let channels = spec.channels.count();
                    if spec.rate == 0
                        || channels == 0
                        || (self.rate != 0 && (spec.rate != self.rate || channels != self.channels))
                    {
                        return Err("invalid or changing audio format".into());
                    }
                    self.rate = spec.rate;
                    self.channels = channels;
                    if decoded.frames() == 0 {
                        continue;
                    }
                    if self
                        .packet
                        .as_ref()
                        .is_none_or(|b| b.capacity() < decoded.frames() * channels)
                    {
                        self.packet = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
                    }
                    let buf = self.packet.as_mut().unwrap();
                    buf.copy_interleaved_ref(decoded);
                    self.packet_ts = packet.ts();
                    return Ok(true);
                }
                Err(SymError::DecodeError(_)) => continue,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                Err(e) => return Err(format!("decode: {e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(32036u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(32000u32.to_le_bytes());
        for sample in 0i16..16000 {
            bytes.extend(sample.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn files_of_the_listener_play_in_the_usual_formats() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/gravify-audio/tests/data");
        for name in ["sweep.flac", "sweep.m4a", "sweep.mp3", "sweep.ogg"] {
            let mut song = StreamDecoder::file(&std::path::Path::new(folder).join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            let sound = rest(&mut song);
            let ms = (sound.len() / song.channels) as u64 * 1000 / u64::from(song.rate);
            assert!(ms > 300 && sound.iter().any(|x| x.abs() > 0.05), "{name}: {ms} ms");
            assert!(song.seek(u64::from(song.rate) / 5).unwrap() && !song.samples().is_empty(), "{name}");
        }
        assert!(StreamDecoder::file(std::path::Path::new("nothing.mp3")).is_err());
    }

    #[test]
    fn peaks_above_full_scale_survive_the_decoder() {
        let mut stream =
            StreamDecoder::open(Box::new(Cursor::new(&include_bytes!("loud.ogg")[..])), "ogg")
                .unwrap();
        let mut peaks = 0;
        loop {
            peaks += stream.samples().iter().filter(|s| s.abs() > 1.01).count();
            if !stream.advance().unwrap() {
                break;
            }
        }
        assert!(peaks > 100, "{peaks} samples above full scale");
    }

    const SWEEP_OGG: &[u8] = include_bytes!("../testdata/sweep.ogg");
    const SWEEP_FLAC: &[u8] = include_bytes!("../testdata/sweep.flac");

    fn rest(stream: &mut StreamDecoder) -> Vec<f32> {
        let mut out = stream.samples().to_vec();
        while stream.advance().unwrap() {
            out.extend_from_slice(stream.samples());
        }
        out
    }

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    fn half_arrived(data: &'static [u8]) -> (Arc<GrowingAudio>, std::sync::mpsc::Sender<()>) {
        let audio = GrowingAudio::in_memory();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (first, second) = data.split_at(data.len() / 2);
        audio.push(first).unwrap();
        let writer = audio.clone();
        std::thread::spawn(move || {
            let _ = wait.recv();
            for part in second.chunks(4096) {
                writer.push(part).unwrap();
            }
            writer.finish();
        });
        (audio, go)
    }

    #[test]
    fn growing_audio_starts_early_and_matches_the_full_file() {
        for data in [SWEEP_OGG, SWEEP_FLAC] {
            let whole = rest(&mut StreamDecoder::audio(Arc::new(data.to_vec())).unwrap());
            let (audio, go) = half_arrived(data);
            let mut stream = StreamDecoder::growing(audio.clone()).unwrap();
            assert!(audio.is_running());
            go.send(()).unwrap();
            let mut got = rest(&mut stream);
            assert!(got.len() >= whole.len() && got.len() - whole.len() < 4096 * 2);
            got.truncate(whole.len());
            assert!(close(&got, &whole));
        }
    }

    #[test]
    fn growing_audio_seeks_during_and_after_the_download() {
        for data in [SWEEP_OGG, SWEEP_FLAC] {
            let mut full = StreamDecoder::audio(Arc::new(data.to_vec())).unwrap();
            let whole = rest(&mut StreamDecoder::audio(Arc::new(data.to_vec())).unwrap());
            let rate = full.rate as u64;
            let (audio, go) = half_arrived(data);
            let mut stream = StreamDecoder::growing(audio.clone()).unwrap();
            let mut check = |stream: &mut StreamDecoder, frame: u64| {
                for s in [&mut full, stream] {
                    assert!(s.seek(frame).unwrap());
                    let at = frame as usize * s.channels;
                    let n = s.samples().len();
                    assert!(n > 0 && close(s.samples(), &whole[at..at + n]), "{frame}");
                }
            };
            for frame in [rate * 2, rate / 2, 0, rate * 3 / 2, 0, 1] {
                check(&mut stream, frame);
                assert!(audio.is_running());
            }
            go.send(()).unwrap();
            check(&mut stream, rate * 5);
            while audio.is_running() {
                std::thread::yield_now();
            }
            for frame in [rate * 4, rate] {
                check(&mut stream, frame);
            }
            assert!(!stream.seek(rate * 600).unwrap());
            assert!(stream.seek(0).unwrap());
        }
    }

    #[test]
    fn a_file_of_the_listener_plays_while_it_arrives() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/gravify-audio/tests/data");
        for (name, ext) in [("sweep.mp3", "mp3"), ("sweep.flac", "flac"), ("sweep.ogg", "ogg")] {
            let path = std::path::Path::new(folder).join(name);
            let whole = rest(&mut StreamDecoder::file(&path).unwrap());
            let data = std::fs::read(&path).unwrap();
            let (first, second) = data.split_at(data.len() * 3 / 4);
            let second = second.to_vec();
            let audio = GrowingAudio::in_memory();
            audio.push(first).unwrap();
            let writer = audio.clone();
            let (go, wait) = std::sync::mpsc::channel::<()>();
            std::thread::spawn(move || {
                // Small files are not begun before they are complete or there are 64 KiB.
                let _ = wait.recv_timeout(std::time::Duration::from_millis(200));
                writer.push(&second).unwrap();
                writer.finish();
            });
            let mut song = StreamDecoder::arriving(audio, ext).unwrap_or_else(|e| panic!("{name}: {e}"));
            let _ = go.send(());
            let frame = u64::from(song.rate) / 5;
            for frame in [frame, frame / 2, frame] {
                assert!(song.seek(frame).unwrap(), "{name}");
                let at = frame as usize * song.channels;
                let n = song.samples().len();
                assert!(n > 0 && close(song.samples(), &whole[at..at + n]), "{name}: another sound at {frame}");
            }
        }
    }

    /// The pages from the fourth on say that they are much later than they are.
    fn astray() -> &'static [u8] {
        let mut data = SWEEP_OGG.to_vec();
        let (mut at, mut page) = (0, 0);
        while at + 27 < data.len() {
            let lacing = data[at + 26] as usize;
            let end = at + 27 + lacing + data[at + 27..at + 27 + lacing].iter().map(|n| *n as usize).sum::<usize>();
            if page > 3 {
                let said = u64::from_le_bytes(data[at + 6..at + 14].try_into().unwrap());
                data[at + 6..at + 14].copy_from_slice(&(said + 50_000_000).to_le_bytes());
                data[at + 22..at + 26].fill(0);
                let sum = data[at..end].iter().fold(0u32, |sum, byte| {
                    let first = sum ^ u32::from(*byte) << 24;
                    (0..8).fold(first, |c, _| if c >> 31 == 1 { c << 1 ^ 0x04c1_1db7 } else { c << 1 })
                });
                data[at + 22..at + 26].copy_from_slice(&sum.to_le_bytes());
            }
            (at, page) = (end, page + 1);
        }
        data.leak()
    }

    /// Without the count, the start of the song is heard after every jump and the shown time goes on from the place asked for.
    #[test]
    fn a_file_with_wrong_times_still_plays_from_the_place_that_was_asked_for() {
        let whole = rest(&mut StreamDecoder::audio(Arc::new(SWEEP_OGG.to_vec())).unwrap());
        let arriving = GrowingAudio::in_memory();
        arriving.push(astray()).unwrap();
        let arrived = GrowingAudio::in_memory();
        arrived.push(astray()).unwrap();
        arrived.finish();
        for mut stream in [
            StreamDecoder::audio(Arc::new(astray().to_vec())).unwrap(),
            StreamDecoder::growing(arriving).unwrap(),
            StreamDecoder::growing(arrived).unwrap(),
        ] {
            let rate = stream.rate as u64;
            for frame in [rate * 2, rate * 4 + 7, rate / 2, 0, rate * 3] {
                assert!(stream.seek(frame).unwrap(), "{frame}");
                let (at, n) = (frame as usize * stream.channels, stream.samples().len());
                // Without the packets in front of the first one a few samples are missing at most.
                let near = (0..=512usize).any(|off| {
                    let off = off * stream.channels;
                    close(stream.samples(), &whole[at + off..at + off + n]) || at >= off && close(stream.samples(), &whole[at - off..at - off + n])
                });
                assert!(n > 0 && near, "{frame}");
            }
        }
    }

    /// The count waits for the rest of a file with wrong times. It has to end when the rest does not come.
    #[test]
    fn a_count_ends_when_the_download_fails() {
        let audio = GrowingAudio::in_memory();
        let data = astray();
        audio.push(&data[..data.len() / 2]).unwrap();
        let mut stream = StreamDecoder::growing(audio.clone()).unwrap();
        let frame = stream.rate as u64 * 9;
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send(stream.seek(frame)));
        assert!(told.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "it did not wait");
        audio.fail("connection lost");
        let end = told.recv_timeout(std::time::Duration::from_secs(20)).expect("it waits for ever");
        assert!(end.unwrap_err().contains("connection lost"));
    }

    #[test]
    fn interrupted_download_is_an_error_not_the_end_of_the_track() {
        let audio = GrowingAudio::in_memory();
        audio.push(&SWEEP_OGG[..SWEEP_OGG.len() / 2]).unwrap();
        let mut stream = StreamDecoder::growing(audio.clone()).unwrap();
        audio.fail("connection lost");
        let err = loop {
            match stream.advance() {
                Ok(true) => {}
                Ok(false) => panic!("reported a normal end"),
                Err(e) => break e,
            }
        };
        assert!(err.contains("connection lost"), "{err}");
    }

    #[test]
    fn packet_seek_and_rewind_after_eof() {
        let mut stream = StreamDecoder::open(Box::new(Cursor::new(wav())), "wav").unwrap();
        assert_eq!(stream.duration_ms, 2000);
        assert!(stream.samples().len() < 16000);
        for frame in [12345, 80, 15999, 0] {
            assert!(stream.seek(frame).unwrap());
            assert_eq!(stream.samples()[0], frame as f32 / 32768.);
            if frame == 15999 {
                assert_eq!(stream.samples().len(), 1);
                assert!(!stream.advance().unwrap());
            }
        }
    }
}
