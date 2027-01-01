//! Songs that lie on this PC. All that a playlist knows about one is its address,
//! `spotify:local:<artist>:<album>:<title>:<seconds>`.

use crate::{AlbumRef, ArtistRef, Track, Uri, UriKind};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

/// Not every program counts the seconds of a file alike.
const APART: u64 = 2;

/// What an address says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Address {
    pub artist: String,
    pub album: String,
    pub title: String,
    /// 0 when it is not known.
    pub seconds: u64,
}

impl Address {
    pub fn of(uri: &Uri) -> Option<Self> {
        let mut parts = uri.as_str().strip_prefix("spotify:local:")?.split(':');
        // Taken apart first: a name may have an escaped colon.
        let mut part = || Some(decode(parts.next()?));
        let (artist, album, title, seconds) = (part()?, part()?, part()?, part()?);
        let whole = parts.next().is_none();
        whole.then(|| Self { artist, album, title, seconds: seconds.parse().unwrap_or(0) })
    }
}

/// Writes a name the way the official client does, so that the same song has the same address. It escapes brackets and
/// apostrophes too.
fn encode(name: &str, out: &mut String) {
    for b in name.bytes() {
        match b {
            b' ' => out.push('+'),
            b'-' | b'_' | b'.' | b'~' => out.push(b.into()),
            _ if b.is_ascii_alphanumeric() => out.push(b.into()),
            _ => out.extend(['%', HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]]),
        }
    }
}

const HEX: [char; 16] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F'];

/// The address of a song on this PC.
pub fn address(artist: &str, album: &str, title: &str, seconds: u64) -> Uri {
    let mut text = String::from("spotify:local:");
    for name in [artist, album, title] {
        encode(name, &mut text);
        text.push(':');
    }
    Uri::parse(&format!("{text}{seconds}")).unwrap_or_default()
}

/// The address in the spelling of the official client. An address that is no local song stays what it is.
pub fn respelled(uri: &Uri) -> Cow<'_, Uri> {
    let Some(rest) = uri.as_str().strip_prefix("spotify:local:") else { return Cow::Borrowed(uri) };
    let mut text = String::from("spotify:local");
    for part in rest.split(':') {
        text.push(':');
        encode(&unescaped(part), &mut text);
    }
    if text == uri.as_str() {
        return Cow::Borrowed(uri);
    }
    Uri::parse(&text).map_or(Cow::Borrowed(uri), Cow::Owned)
}

/// Whether two addresses mean the same song, also when they are spelled differently.
pub fn same(a: &Uri, b: &Uri) -> bool {
    a == b || a.kind() == UriKind::Local && b.kind() == UriKind::Local && respelled(a) == respelled(b)
}

fn decode(part: &str) -> String {
    unescaped(part).trim().into()
}

/// Turns `%C3%A7` and `+` back.
fn unescaped(part: &str) -> String {
    let digit = |b: Option<&u8>| b.and_then(|b| char::from(*b).to_digit(16));
    let (bytes, mut out, mut at) = (part.as_bytes(), Vec::with_capacity(part.len()), 0);
    while let Some(b) = bytes.get(at) {
        match (b, digit(bytes.get(at + 1)), digit(bytes.get(at + 2))) {
            (b'%', Some(high), Some(low)) => {
                out.push((high << 4 | low) as u8);
                at += 2;
            }
            (b'+', ..) => out.push(b' '),
            _ => out.push(*b),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The song as its address describes it, for when the file is not here. `name` is for an address without a title.
pub fn described(uri: Uri, name: &str) -> Track {
    let from = Address::of(&uri).unwrap_or_default();
    let title = if from.title.is_empty() { name } else { &from.title };
    let artist = |name: &str| ArtistRef { name: name.into(), ..ArtistRef::default() };
    Track {
        name: title.into(),
        artists: (!from.artist.is_empty()).then(|| artist(&from.artist)).into_iter().collect(),
        album: (!from.album.is_empty()).then(|| AlbumRef { name: from.album.into(), ..AlbumRef::default() }),
        duration_ms: from.seconds.saturating_mul(1000),
        playable: false,
        uri,
        ..Track::default()
    }
}

fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Debug)]
struct Song {
    artist: String,
    album: String,
    seconds: u64,
    track: Track,
}

/// The songs on this PC, to be found by an address.
#[derive(Debug, Default)]
pub struct LocalSongs {
    songs: Vec<Song>,
    /// The places of the songs with a title.
    titles: HashMap<String, Vec<usize>>,
    others: Option<Others>,
    /// Stays the same thing as long as somebody knows it.
    itself: Arc<()>,
}

/// The titles with other songs than in the ones before. All other addresses mean what they meant.
#[derive(Debug)]
struct Others {
    before: Weak<()>,
    titles: HashSet<String>,
}

impl LocalSongs {
    pub fn new(tracks: impl IntoIterator<Item = Track>) -> Self {
        let mut all = Self::default();
        for track in tracks {
            let artist = track.artists.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ");
            let album = track.album.as_ref().map_or(String::new(), |a| plain(&a.name));
            all.titles.entry(plain(&track.name)).or_default().push(all.songs.len());
            all.songs.push(Song { artist: plain(&artist), album, seconds: track.duration_ms / 1000, track });
        }
        all
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// The songs after those of `before`. Whoever knows those can ask [`Self::concern`].
    pub fn after(before: &Self, tracks: impl IntoIterator<Item = Track>) -> Self {
        fn songs<'a>(of: &'a LocalSongs, title: &str) -> impl Iterator<Item = &'a Track> {
            of.titles.get(title).into_iter().flatten().map(|at| &of.songs[*at].track)
        }
        let mut new = Self::new(tracks);
        let titles = new.titles.keys().chain(before.titles.keys());
        let titles = titles.filter(|title| !songs(&new, title).eq(songs(before, title))).cloned().collect();
        new.others = Some(Others { before: Arc::downgrade(&before.itself), titles });
        new
    }

    /// Files with these songs have changed in a way that their tags do not show.
    pub fn touch<'a>(&mut self, songs: impl IntoIterator<Item = &'a Track>) {
        if let Some(others) = &mut self.others {
            others.titles.extend(songs.into_iter().map(|track| plain(&track.name)));
        }
    }

    /// Whether an address may mean another song than among those `before`. Much quicker than [`Self::fill`], so that one
    /// file more or less is nothing to a list with thousands of rows.
    pub fn concern(&self, before: Option<&Self>, uri: &Uri) -> bool {
        let Some(title) = uri.as_str().strip_prefix("spotify:local:").and_then(|rest| rest.split(':').nth(2)) else {
            return false;
        };
        let known = |o: &&Others| before.is_some_and(|b| Weak::ptr_eq(&o.before, &Arc::downgrade(&b.itself)));
        let others = self.others.as_ref().filter(known);
        others.is_none_or(|o| !o.titles.is_empty() && o.titles.contains(&plain(&decode(title))))
    }

    /// The places of the songs an address means. More than one only for copies of the same song; none when it could be
    /// one song as well as another.
    pub fn find(&self, uri: &Uri) -> Vec<usize> {
        if uri.kind() != UriKind::Local || self.songs.is_empty() {
            return Vec::new();
        }
        let Some(address) = Address::of(uri) else { return Vec::new() };
        let wanted = [&address.artist, &address.album].map(|name| plain(name));
        let near = self.titles.get(&plain(&address.title)).into_iter().flatten();
        let mut near: Vec<_> =
            near.filter_map(|at| Some((self.songs[*at].apart(&wanted, address.seconds)?, *at))).collect();
        let Some(best) = near.iter().map(|(apart, _)| *apart).min() else { return Vec::new() };
        near.retain(|(apart, _)| *apart == best);
        let names = |at: usize| (&self.songs[at].artist, &self.songs[at].album, self.songs[at].seconds);
        if near.iter().any(|(_, at)| names(*at) != names(near[0].1)) {
            return Vec::new();
        }
        near.sort_by_key(|(_, at)| Reverse(self.songs[*at].track.playable));
        near.into_iter().map(|(_, at)| at).collect()
    }

    /// Gives a local song what is known about it here, or takes it away again. What its address says stays, so a row
    /// does not get another name with the file. Says whether anything is different now.
    pub fn fill(&self, track: &mut Track) -> bool {
        if track.uri.kind() != UriKind::Local {
            return false;
        }
        let mut new = described(track.uri.clone(), &track.name);
        if let Some(here) = self.find(&track.uri).first().map(|at| &self.songs[*at].track) {
            new.playable = here.playable;
            new.images = here.images.clone();
            if new.artists.is_empty() {
                new.artists = here.artists.clone();
            }
            new.album = new.album.or_else(|| here.album.clone());
            if here.duration_ms > 0 {
                new.duration_ms = here.duration_ms;
            }
            (new.track_number, new.disc_number) = (here.track_number, here.disc_number);
        }
        new.added_at = track.added_at.clone();
        let other = new != *track;
        *track = new;
        other
    }
}

impl Song {
    /// How far it is from an address with its title: names that only one of them has, then seconds. `None` when it is
    /// another song.
    fn apart(&self, [artist, album]: &[String; 2], seconds: u64) -> Option<(usize, u64)> {
        let mut missing = 0;
        for (mine, wanted) in [(&self.artist, artist), (&self.album, album)] {
            if mine != wanted {
                if !mine.is_empty() && !wanted.is_empty() {
                    return None;
                }
                missing += 1;
            }
        }
        // The less there is to compare, the better the rest has to fit.
        let apart = self.seconds.abs_diff(seconds);
        let unknown = self.seconds == 0 || seconds == 0;
        match missing {
            2 => (apart == 0 && !unknown).then_some((2, 0)),
            _ if apart <= APART => Some((missing, apart)),
            0 if unknown && !artist.is_empty() => Some((0, APART + 1)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(rest: &str) -> Uri {
        Uri::parse(&format!("spotify:local:{rest}")).unwrap()
    }

    fn song(artist: &str, album: &str, title: &str, seconds: u64) -> Track {
        let name = |name: &str| (!name.is_empty()).then(|| name.into());
        Track {
            name: title.into(),
            artists: name(artist).map(|name| ArtistRef { name, ..Default::default() }).into_iter().collect(),
            album: name(album).map(|name| AlbumRef { name, ..Default::default() }),
            duration_ms: seconds * 1000 + 70,
            ..Track::default()
        }
    }

    #[test]
    fn an_address_is_spelled_as_by_the_official_client() {
        let ours = address("Fern & Co, £$", "It's (Live)", "50% + 1: a-b_c.d", 61);
        assert_eq!(ours, uri("Fern+%26+Co%2C+%C2%A3%24:It%27s+%28Live%29:50%25+%2B+1%3A+a-b_c.d:61"));
        assert_eq!(*respelled(&ours), ours);
        // As it was written before.
        let old = uri("Fern+%26+Co%2C+%C2%A3%24:It's+(Live):50%25+%2B+1%3A+a-b_c.d:61");
        assert_eq!(*respelled(&old), ours);
        assert!(same(&old, &ours) && !same(&ours, &address("Fern", "It's (Live)", "50% + 1: a-b_c.d", 61)));
        assert_eq!(*respelled(&uri(":::0")), uri(":::0"));
        assert_eq!(*respelled(&Uri::track("a")), Uri::track("a"));
    }

    #[test]
    fn an_address_is_taken_apart_before_it_is_decoded() {
        let of = |rest: &str| Address::of(&uri(rest)).map(|a| (a.artist, a.album, a.title, a.seconds));
        let is = |a: &str, b: &str, c: &str, s| Some((a.into(), b.into(), c.into(), s));
        assert_eq!(of("%C2%A3%24%2C+Fern:A%3A+B:50%25+%2B+1:222"), is("£$, Fern", "A: B", "50% + 1", 222));
        assert_eq!(of("%c3%a7a:::100%:x"), None, "five parts");
        assert_eq!(of("%c3%a7a::100%:x"), is("ça", "", "100%", 0));
        assert_eq!(of("a:b:c"), None);
    }

    #[test]
    fn a_song_that_is_not_here_has_the_names_of_its_address() {
        let gone = described(uri("Fern:Moss:Green+Year:61"), "");
        assert_eq!((&*gone.name, &*gone.artists[0].name, gone.duration_ms), ("Green Year", "Fern", 61_000));
        assert_eq!((&*gone.album.unwrap().name, gone.playable), ("Moss", false));
        assert!(gone.artists[0].uri.as_str().is_empty());
        assert_eq!(&*described(uri("::x"), "Named").name, "Named");
    }

    #[test]
    fn what_differs_between_programs_does_not_matter() {
        let songs = LocalSongs::new([song("£$, Ünal", " Green  Year", "Fern & Moss ", 222)]);
        for same in [
            "%C2%A3%24%2C+%C3%9Cnal:Green+Year:Fern+%26+Moss:222",
            "%c2%a3$,%20%c3%bcnal:green%20year:fern%20&%20MOSS:222",
            "%C2%A3%24%2C+%C3%9Cnal+:Green+Year:+Fern+%26+Moss:220",
            "%C2%A3%24%2C+%C3%9Cnal:Green+Year:Fern+%26+Moss:224",
            "%C2%A3%24%2C+%C3%9Cnal::Fern+%26+Moss:221",
            ":Green+Year:Fern+%26+Moss:221",
            "::Fern+%26+Moss:222",
            "%C2%A3%24%2C+%C3%9Cnal:Green+Year:Fern+%26+Moss:0",
        ] {
            assert_eq!(songs.find(&uri(same)), [0], "{same}");
        }
        for other in [
            "%C2%A3%24%2C+%C3%9Cnal:Green+Year:Fern+%26+Moss:225",
            "%C2%A3%24%2C+%C3%9Cnal:Blue+Year:Fern+%26+Moss:222",
            "Unal:Green+Year:Fern+%26+Moss:222",
            "%C2%A3%24%2C+%C3%9Cnal:Green+Year:Fern:222",
            // Only a title, and not even the length is the same.
            "::Fern+%26+Moss:221",
            "::Fern+%26+Moss:0",
        ] {
            assert!(songs.find(&uri(other)).is_empty(), "{other}");
        }
        let damaged = LocalSongs::new([song("", "", "Moss", 0)]);
        assert_eq!((damaged.find(&uri("::moss:2")).len(), damaged.find(&uri("::Moss:9")).len()), (1, 0));
        assert!(songs.find(&Uri::parse("spotify:track:4cOdK2wGLETKBW3PvgPWqT").unwrap()).is_empty());
    }

    #[test]
    fn the_closest_is_taken_and_in_doubt_none() {
        let songs = LocalSongs::new([
            song("Fern", "", "Moss", 100),
            song("Fern", "Live", "Moss", 101),
            song("Fern", "Green", "Moss", 102),
            song("Fern", "Green", "Moss", 104),
            Track { playable: false, ..song("Elm", "Green", "Oak", 50) },
            song("elm", "GREEN", "oak", 50),
        ]);
        assert_eq!(songs.find(&uri("Fern:Green:Moss:102")), [2]);
        assert_eq!(songs.find(&uri("Fern:Live:Moss:100")), [1], "the album counts more than a second");
        assert!(songs.find(&uri("Fern:Green:Moss:103")).is_empty(), "one is as far as the other");
        assert!(songs.find(&uri(":Green:Moss:101")).len() == 1);
        assert_eq!(songs.find(&uri("Fern::Moss:102")), [0], "an album that nobody has fits best");
        assert_eq!(songs.find(&uri("Elm:Green:Oak:50")), [5, 4], "copies, first the one that plays");
    }

    #[test]
    fn only_the_titles_that_are_different_concern_a_list() {
        let all = [song("Fern", "", "Moss", 100), song("Elm", "", "Moss", 90), song("Elm", "", "Green Oak", 50)];
        let before = LocalSongs::new(all.clone());
        let rows = ["Fern::MOSS:100", "Elm::Green+Oak:50", "Elm::Ash:7"].map(uri);
        let concerned = |tracks: &[Track]| {
            let now = LocalSongs::after(&before, tracks.to_vec());
            rows.each_ref().map(|row| now.concern(Some(&before), row))
        };
        assert_eq!(concerned(&all), [false; 3]);
        assert_eq!(concerned(&[all[0].clone(), all[2].clone()]), [true, false, false]);
        let silent = Track { playable: false, ..all[2].clone() };
        assert_eq!(
            concerned(&[all[0].clone(), all[1].clone(), silent, song("Elm", "", "Ash", 7)]),
            [false, true, true]
        );
        assert_eq!(concerned(&[]), [true, true, false]);
        // Who knows others than those before, or none, has to look at every row.
        let now = LocalSongs::after(&before, all.clone());
        assert!(now.concern(None, &rows[0]) && now.concern(Some(&LocalSongs::default()), &rows[0]));
        assert!(LocalSongs::new(all).concern(Some(&before), &rows[0]));
        assert!(!now.concern(None, &Uri::track("a")));
    }

    #[test]
    fn a_song_comes_and_goes() {
        let cover = crate::ImageSet::named("https://example.org/a.png", None);
        let here = Track { images: cover.clone(), ..song("FERN", "Moss", "GREEN", 62) };
        let songs = LocalSongs::new([here]);
        let mut row = Track { added_at: Some("2020".into()), ..described(uri("Fern::Green:61"), "") };
        assert!(songs.fill(&mut row));
        assert_eq!((&*row.name, &*row.artists[0].name, row.duration_ms, row.playable), ("Green", "Fern", 62_070, true));
        assert_eq!(
            (&*row.album.as_ref().unwrap().name, &row.images, row.added_at.as_deref()),
            ("Moss", &cover, Some("2020"))
        );
        assert!(!songs.fill(&mut row), "nothing new");
        assert!(LocalSongs::default().fill(&mut row));
        assert_eq!(
            (row.playable, row.duration_ms, row.album.is_none(), row.images.is_empty()),
            (false, 61_000, true, true)
        );
        let mut other = Track { uri: Uri::parse("spotify:track:4cOdK2wGLETKBW3PvgPWqT").unwrap(), ..Track::default() };
        assert!(!songs.fill(&mut other));
    }
}
