//! What goes through the channel, as bytes: `docs/spec/jam-together.md` §7 and §9. What comes in may be the work of an
//! enemy. A message is taken as a whole or not at all, and no number in it reserves memory.

use gravify_model::key_tempo::KeyTempoSetting;
use gravify_model::{local::Address, Uri, UriKind};

/// What the host plays.
pub const PLAYS: u8 = 16;
/// Which files it has for the next songs.
pub const HAS: u8 = 17;
/// A guest wants a part of one.
pub const ASKS: u8 = 128;
pub const PART: u8 = 192;
/// That file cannot be read any more.
pub const LOST: u8 = 193;

/// Bytes of a file in one piece.
pub const PIECE: usize = 16_000;
/// The song that plays and the next ones.
pub const SONGS: usize = 9;
pub const FILES: usize = 3;
/// Bytes of an address.
const LONGEST: usize = 1500;
/// Seconds.
const LONGEST_SONG: u64 = 24 * 60 * 60;
/// A larger file is neither offered nor taken.
pub const LARGEST: u64 = 512 << 20;
const MOST_CROSSFADE: u16 = 12_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plays {
    /// Counts the songs that were started.
    pub start: u32,
    pub audible: bool,
    /// The settings below count, also where they say "as it is".
    pub tuned: bool,
    pub crossfade_ms: u16,
    /// In the song, and the clock of the channel at that place in microseconds.
    pub position_ms: u32,
    pub clock: u64,
    /// For every song that is not in the list.
    pub all: KeyTempoSetting,
    /// The one that plays and those that come next. Empty when nothing plays here.
    pub songs: Vec<(Uri, KeyTempoSetting)>,
}

/// A file of the host.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub number: u32,
    pub size: u64,
    pub sum: [u8; 32],
    pub song: Uri,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub number: u32,
    pub first: u32,
    pub count: u16,
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[b]| b)
    }
    fn short(&mut self) -> Option<u16> {
        self.take().map(u16::from_be_bytes)
    }
    fn number(&mut self) -> Option<u32> {
        self.take().map(u32::from_be_bytes)
    }
    fn long(&mut self) -> Option<u64> {
        self.take().map(u64::from_be_bytes)
    }
    fn setting(&mut self) -> Option<KeyTempoSetting> {
        let [semitones, cents] = self.take::<2>()?.map(|b| b as i8);
        let tempo = f32::from(self.short()?) / 1000.;
        Some(KeyTempoSetting { semitones, cents, tempo, vinyl: self.byte()? & 1 == 1 }.clamped())
    }
    /// The address of something that a Jam can play.
    fn song(&mut self) -> Option<Uri> {
        let length = usize::from(self.short()?);
        let (text, rest) = (self.0.get(..length)?, self.0.get(length..)?);
        self.0 = rest;
        let text = std::str::from_utf8(text).ok().filter(|t| t.len() <= LONGEST && !t.contains(char::is_control))?;
        let song = Uri::from_api(text)?;
        let fits = match song.kind() {
            UriKind::Local => Address::of(&song).is_some_and(|a| a.seconds <= LONGEST_SONG),
            kind => matches!(kind, UriKind::Track | UriKind::Episode | UriKind::Chapter),
        };
        fits.then_some(song)
    }
}

fn put_setting(out: &mut Vec<u8>, s: KeyTempoSetting) {
    let s = s.clamped();
    out.extend([s.semitones as u8, s.cents as u8]);
    out.extend(((s.tempo * 1000.).round() as u16).to_be_bytes());
    out.push(s.vinyl.into());
}

/// Whether the address can be sent at all.
pub fn fits(song: &Uri) -> bool {
    song.as_str().len() <= LONGEST
}

fn put_song(out: &mut Vec<u8>, song: &Uri) {
    out.extend((song.as_str().len() as u16).to_be_bytes());
    out.extend(song.as_str().as_bytes());
}

impl Plays {
    pub fn write(&self) -> Vec<u8> {
        let mut out = self.start.to_be_bytes().to_vec();
        out.push(u8::from(self.audible) | u8::from(self.tuned) << 1);
        out.extend(self.crossfade_ms.to_be_bytes());
        out.extend(self.position_ms.to_be_bytes());
        out.extend(self.clock.to_be_bytes());
        put_setting(&mut out, self.all);
        // One that is too long ends the list: those behind it must not seem to come sooner.
        let songs: Vec<_> = self.songs.iter().take(SONGS).take_while(|(song, _)| fits(song)).collect();
        out.push(songs.len() as u8);
        for (song, setting) in songs {
            put_song(&mut out, song);
            put_setting(&mut out, *setting);
        }
        out
    }

    pub fn read(body: &[u8]) -> Option<Self> {
        let mut b = In(body);
        let (start, flags) = (b.number()?, b.byte()?);
        let crossfade_ms = b.short()?.min(MOST_CROSSFADE);
        let (position_ms, clock, all) = (b.number()?, b.long()?, b.setting()?);
        let count = usize::from(b.byte()?);
        if count > SONGS {
            return None;
        }
        let songs = (0..count).map(|_| Some((b.song()?, b.setting()?))).collect::<Option<_>>()?;
        let (audible, tuned) = (flags & 1 != 0, flags & 2 != 0);
        Some(Self { start, audible, tuned, crossfade_ms, position_ms, clock, all, songs })
    }
}

pub fn write_offers(offers: &[Offer]) -> Vec<u8> {
    let offers = &offers[..offers.len().min(FILES)];
    let mut out = vec![offers.len() as u8];
    for o in offers {
        out.extend(o.number.to_be_bytes());
        out.extend(o.size.to_be_bytes());
        out.extend(o.sum);
        put_song(&mut out, &o.song);
    }
    out
}

pub fn read_offers(body: &[u8]) -> Option<Vec<Offer>> {
    let mut b = In(body);
    let count = usize::from(b.byte()?);
    if count > FILES {
        return None;
    }
    let offer = |b: &mut In| {
        let (number, size, sum, song) = (b.number()?, b.long()?, b.take()?, b.song()?);
        let fits = size > 0 && size <= LARGEST && song.kind() == UriKind::Local;
        fits.then_some(Offer { number, size, sum, song })
    };
    (0..count).map(|_| offer(&mut b)).collect()
}

impl Ask {
    pub fn write(self) -> Vec<u8> {
        [&self.number.to_be_bytes()[..], &self.first.to_be_bytes(), &self.count.to_be_bytes()].concat()
    }
    pub fn read(body: &[u8]) -> Option<Self> {
        let mut b = In(body);
        Some(Self { number: b.number()?, first: b.number()?, count: b.short()? })
    }
}

pub fn write_part(number: u32, piece: u32, bytes: &[u8]) -> Vec<u8> {
    [&number.to_be_bytes()[..], &piece.to_be_bytes(), bytes].concat()
}

/// Number of the file, number of the piece, and its bytes.
pub fn read_part(body: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut b = In(body);
    let (number, piece) = (b.number()?, b.number()?);
    (!b.0.is_empty() && b.0.len() <= PIECE).then_some((number, piece, b.0))
}

/// The number in a [`LOST`].
pub fn read_lost(body: &[u8]) -> Option<u32> {
    In(body).number()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::local::address;

    fn plays() -> Plays {
        let setting = |semitones, tempo| KeyTempoSetting { semitones, cents: -15, tempo, vinyl: semitones > 0 };
        Plays {
            start: 7,
            audible: true,
            tuned: true,
            crossfade_ms: 5000,
            position_ms: 61_234,
            clock: 9_876_543_210,
            all: setting(3, 1.25),
            songs: vec![(Uri::track("a"), setting(-2, 0.92)), (address("Çağrı", "", "Ses: 1", 200), setting(0, 1.))],
        }
    }

    fn offer() -> Offer {
        Offer { number: 3, size: 4_000_000, sum: [9; 32], song: address("A", "B", "C", 200) }
    }

    #[test]
    fn what_is_written_can_be_read() {
        let p = plays();
        assert_eq!(Plays::read(&p.write()), Some(p.clone()));
        // A later version may say more.
        assert_eq!(Plays::read(&[p.write(), vec![1, 2, 3]].concat()), Some(p.clone()));
        assert_eq!(read_offers(&write_offers(&[offer()])), Some(vec![offer()]));
        let ask = Ask { number: 3, first: 70_000, count: 256 };
        assert_eq!(Ask::read(&ask.write()), Some(ask));
        assert_eq!(read_part(&write_part(3, 9, b"abc")), Some((3, 9, &b"abc"[..])));
        assert_eq!(read_lost(&3u32.to_be_bytes()), Some(3));
    }

    #[test]
    fn everything_fits_into_a_frame() {
        let long = address(&"x".repeat(LONGEST - 20), "", "", 1);
        let p = Plays { songs: vec![(long.clone(), KeyTempoSetting::NEUTRAL); 20], ..plays() };
        assert!(fits(&long) && p.write().len() < gravify_together::FRAME);
        assert_eq!(Plays::read(&p.write()).unwrap().songs.len(), SONGS);
        let offers = vec![Offer { song: long, ..offer() }; 20];
        assert!(write_offers(&offers).len() < gravify_together::FRAME);
        assert!(write_part(1, 1, &[0; PIECE]).len() < gravify_together::FRAME);
        let long = address(&"x".repeat(LONGEST), "", "", 1);
        let songs = vec![(Uri::track("a"), KeyTempoSetting::NEUTRAL), (long, KeyTempoSetting::NEUTRAL)];
        assert_eq!(Plays::read(&Plays { songs, ..plays() }.write()).unwrap().songs.len(), 1);
    }

    #[test]
    fn nonsense_is_not_taken_and_values_stay_in_their_bounds() {
        for body in [plays().write(), write_offers(&[offer()])] {
            for end in 0..body.len() {
                assert!(Plays::read(&body[..end]).is_none() || end > 27);
                assert_eq!(read_offers(&body[..end]).filter(|o| !o.is_empty()), None);
            }
        }
        // Every byte once as everything it can be: nothing panics, and no value is out of bounds.
        let body = plays().write();
        for at in 0..body.len() {
            for b in 0..=255 {
                let mut body = body.clone();
                body[at] = b;
                let Some(p) = Plays::read(&body) else { continue };
                for s in p.songs.iter().map(|(_, s)| *s).chain([p.all]) {
                    assert_eq!(s, s.clamped());
                }
                assert!(p.crossfade_ms <= MOST_CROSSFADE && p.songs.len() <= SONGS);
            }
        }
        let with = |song: &str| {
            let mut out = plays().write();
            out.truncate(24);
            out.push(1);
            out.extend((song.len() as u16).to_be_bytes());
            out.extend(song.as_bytes());
            put_setting(&mut out, KeyTempoSetting::NEUTRAL);
            Plays::read(&out)
        };
        assert!(with("spotify:track:a").is_some());
        for bad in [
            "",
            "spotify:playlist:a",
            "C:\\Windows\\x.exe",
            "file:///x",
            "spotify:local:a\n:b:c:1",
            "spotify:local:a",
            "spotify:local:a:b:c:86401",
            "spotify:local:a:b:c:18446744073709551615",
        ] {
            assert_eq!(with(bad), None, "{bad}");
        }
        for (size, song) in [(0, offer().song), (LARGEST + 1, offer().song), (5, Uri::track("a"))] {
            assert_eq!(read_offers(&write_offers(&[Offer { size, song, ..offer() }])), None);
        }
        assert_eq!(read_part(&write_part(1, 1, &[])), None);
        assert_eq!(read_part(&write_part(1, 1, &vec![0; PIECE + 1])), None);
    }

    #[test]
    fn no_message_breaks_it() {
        let mut seed = 0x6a61_6d04_u64;
        let mut dice = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % below
        };
        let good = [plays().write(), write_offers(&[offer(), offer()]), write_part(1, 1, &[7; 40])];
        for _ in 0..60_000 {
            let mut body = good[dice(3)].clone();
            for _ in 0..1 + dice(6) {
                let at = dice(body.len());
                body[at] = [0, 255, 127, 128, dice(256) as u8][dice(5)];
            }
            body.truncate(1 + dice(body.len() * 2));
            if let Some(p) = Plays::read(&body) {
                assert!(p.songs.len() <= SONGS && p.songs.iter().all(|(song, s)| fits(song) && *s == s.clamped()));
                assert!(p.crossfade_ms <= MOST_CROSSFADE && p.all == p.all.clamped());
            }
            for o in read_offers(&body).unwrap_or_default() {
                assert!((1..=LARGEST).contains(&o.size) && fits(&o.song));
            }
            if let Some((.., bytes)) = read_part(&body) {
                assert!((1..=PIECE).contains(&bytes.len()));
            }
            let _ = (Ask::read(&body), read_lost(&body));
        }
    }
}
