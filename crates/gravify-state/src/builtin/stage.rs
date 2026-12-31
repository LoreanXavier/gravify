//! What [`BuiltIn::StageExtras`] remembers about the lyrics and the full screen.

use super::BuiltIn;
use crate::theme::Hex;
use crate::{App, Settings};
use gravify_model::{Lyrics, RgbColor, Uri};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    /// In percent, on top of the size that follows the window.
    size: u8,
    pub offsets: Offsets,
    /// Nobody has chosen one yet. [`Stage::begin`] does it when the extension is turned on.
    source: Option<Source>,
    mode: Option<Mode>,
    pub lyrics: Shows,
    pub align: Align,
    /// The lyrics stand below the cover while the full screen is taller than wide.
    pub below: bool,
    /// The cover stands on the right of the lyrics.
    pub cover_right: bool,
    /// Where it stands when there are no lyrics.
    pub cover_alone: Align,
    pub cover_height: Height,
    pub player: Seen,
    pub buttons: Seen,
    /// The name of what is played, at the top left.
    pub context: Seen,
    pub album: Album,
    pub short: Short,
    pub clock: bool,
    pub next: Next,
    /// Before the end, for [`Next::Smart`].
    seconds: u8,
    pub background: Background,
    /// For [`Background::Solid`].
    pub color: Hex,
    /// In percent, for the two pictures.
    blur: u8,
    brightness: u8,
    /// The full screen opens when gravify starts.
    pub start: bool,
}

/// What is behind the song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Background {
    /// The colors of the cover.
    #[default]
    Colors,
    Cover,
    Artist,
    Solid,
}

/// Who is asked for lyrics besides Spotify.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Nobody.
    #[default]
    Spotify,
    Lrclib,
    LrcRed,
    Netease,
    Genius,
}

impl Source {
    pub const ALL: [Self; 5] = [Self::Spotify, Self::Lrclib, Self::LrcRed, Self::Netease, Self::Genius];

    /// Its own name, the same in every language. The lyrics that it gave carry it as their provider.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spotify => "Spotify",
            Self::Lrclib => "LRCLIB",
            Self::LrcRed => "lrc.red",
            Self::Netease => "NetEase",
            Self::Genius => "Genius",
        }
    }

    /// Who gave these lyrics. Spotify names the services that it has them from.
    pub fn of(lyrics: &Lyrics) -> Self {
        let from = |s: &Self| *s != Self::Spotify && lyrics.provider.as_deref() == Some(s.name());
        Self::ALL.into_iter().find(from).unwrap_or_default()
    }
}

/// Where the cover stands between the upper and the lower edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Height {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// When something around the lyrics is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Seen {
    #[default]
    Always,
    /// While the mouse moves, and a little longer.
    Moving,
    Never,
}

/// The line below the title and the artists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Album {
    #[default]
    Off,
    Name,
    /// With the day it came out, if something else has loaded that already.
    Date,
}

/// The song after this one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Next {
    /// In the last seconds.
    Smart,
    Always,
    #[default]
    Never,
}

/// Which names are shown without what they add in brackets, see [`super::shortened`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Short {
    pub title: bool,
    pub album: bool,
    pub next: bool,
}

/// How a line lights up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Synced,
    Karaoke,
}

/// Whether the full screen shows the lyrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shows {
    /// The button that opened it decides.
    #[default]
    AsOpened,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// One option that the user changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    /// In percent of the usual size.
    Size(u8),
    /// How much earlier the lyrics of this song are shown, in milliseconds.
    Offset(Uri, i32),
    Source(Source),
    Mode(Mode),
    Lyrics(Shows),
    Align(Align),
    Below(bool),
    CoverRight(bool),
    CoverAlone(Align),
    CoverHeight(Height),
    Player(Seen),
    Buttons(Seen),
    Context(Seen),
    Album(Album),
    Short(Short),
    Clock(bool),
    Next(Next),
    /// How long before the end the next song is shown.
    Seconds(u8),
    Background(Background),
    Color(RgbColor),
    /// In percent.
    Blur(u8),
    Brightness(u8),
    Start(bool),
    /// Everything as it was at first, except for the offsets of songs.
    Reset,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            size: Self::USUAL,
            offsets: Offsets::default(),
            source: None,
            mode: None,
            lyrics: Shows::default(),
            align: Align::default(),
            below: false,
            cover_right: false,
            cover_alone: Align::Center,
            cover_height: Height::default(),
            player: Seen::default(),
            buttons: Seen::default(),
            context: Seen::default(),
            album: Album::default(),
            short: Short::default(),
            clock: false,
            next: Next::default(),
            seconds: 30,
            background: Background::default(),
            color: Hex::new(0x1f2a44),
            blur: 60,
            brightness: 60,
            start: false,
        }
    }
}

impl Stage {
    pub const USUAL: u8 = 100;
    pub const SMALLEST: u8 = 70;
    pub const LARGEST: u8 = 150;
    pub const STEP: u8 = 10;

    /// One of the steps, whatever a file says.
    pub fn size(&self) -> u8 {
        (self.size.clamp(Self::SMALLEST, Self::LARGEST) + Self::STEP / 2) / Self::STEP * Self::STEP
    }

    pub(super) fn set(&mut self, set: Set) {
        match set {
            Set::Size(percent) => {
                self.size = percent;
                self.size = self.size();
            }
            Set::Offset(song, ms) => self.offsets.set(song, ms),
            Set::Source(source) => self.source = Some(source),
            Set::Mode(mode) => self.mode = Some(mode),
            Set::Lyrics(shows) => self.lyrics = shows,
            Set::Align(align) => self.align = align,
            Set::Below(on) => self.below = on,
            Set::CoverRight(on) => self.cover_right = on,
            Set::CoverAlone(align) => self.cover_alone = align,
            Set::CoverHeight(height) => self.cover_height = height,
            Set::Player(seen) => self.player = seen,
            Set::Buttons(seen) => self.buttons = seen,
            Set::Context(seen) => self.context = seen,
            Set::Album(album) => self.album = album,
            Set::Short(short) => self.short = short,
            Set::Clock(on) => self.clock = on,
            Set::Next(next) => self.next = next,
            Set::Seconds(seconds) => {
                self.seconds = seconds;
                self.seconds = self.seconds();
            }
            Set::Background(background) => self.background = background,
            Set::Color(color) => self.color = Hex(color),
            Set::Blur(percent) => {
                self.blur = percent;
                self.blur = self.blur();
            }
            Set::Brightness(percent) => {
                self.brightness = percent;
                self.brightness = self.brightness();
            }
            Set::Start(on) => self.start = on,
            Set::Reset => *self = Self { offsets: std::mem::take(&mut self.offsets), ..Self::default() },
        }
    }

    pub const SOONEST: u8 = 60;
    pub const LATEST: u8 = 10;
    pub const SECONDS: u8 = 5;

    /// How long before the end the next song is shown.
    pub fn seconds(&self) -> u8 {
        self.seconds.clamp(Self::LATEST, Self::SOONEST) / Self::SECONDS * Self::SECONDS
    }

    pub const DARKEST: u8 = 20;

    /// From a sharp picture, 0, to colors without a shape, 100.
    pub fn blur(&self) -> u8 {
        self.blur.min(100) / Self::STEP * Self::STEP
    }

    pub fn brightness(&self) -> u8 {
        self.brightness.clamp(Self::DARKEST, 100) / Self::STEP * Self::STEP
    }

    /// The extension takes the place of "Word by word". It starts with what that was.
    pub(crate) fn begin(&mut self, word_by_word: bool) {
        self.mode.get_or_insert(if word_by_word { Mode::Karaoke } else { Mode::Synced });
        self.source.get_or_insert(if word_by_word { Source::Lrclib } else { Source::Spotify });
    }
}

/// Songs whose lyrics are shown earlier or later than their source says, the one that was changed last at the end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Offsets(Vec<(Uri, i32)>);

impl Offsets {
    pub const STEP: i32 = 100;
    pub const MOST: i32 = 10_000;
    /// The one that was not changed for the longest time makes room for a new one.
    const SONGS: usize = 1_000;

    /// In milliseconds. More than 0 shows the lyrics earlier.
    pub fn of(&self, song: &Uri) -> i32 {
        self.0.iter().find(|(uri, _)| uri == song).map_or(0, |(_, ms)| Self::step(*ms))
    }

    fn step(ms: i32) -> i32 {
        let ms = ms.clamp(-Self::MOST, Self::MOST);
        (ms + Self::STEP / 2 * ms.signum()) / Self::STEP * Self::STEP
    }

    fn set(&mut self, song: Uri, ms: i32) {
        self.0.retain(|(uri, _)| *uri != song);
        let ms = Self::step(ms);
        if ms != 0 {
            self.0.push((song, ms));
            self.0.drain(..self.0.len().saturating_sub(Self::SONGS));
        }
    }
}

impl App {
    /// The options for the full screen. The classic lyrics keep their own look.
    pub fn stage(&self) -> Option<&Stage> {
        let on = self.has(BuiltIn::StageExtras) && !self.settings.classic_lyrics;
        on.then_some(&self.settings.built_in.stage)
    }

    /// Who is asked besides Spotify while the extension is on.
    pub fn lyrics_source(&self) -> Source {
        self.settings.built_in.stage.source.unwrap_or_default()
    }

    /// These are not from the source that was chosen, and it has been asked.
    pub fn lyrics_from_elsewhere(&self, song: &Uri, lyrics: &Lyrics) -> bool {
        let source = self.lyrics_source();
        self.has(BuiltIn::StageExtras) && source != Source::of(lyrics) && !self.store.lyrics.is_outdated(song)
    }

    pub fn lyrics_mode(&self) -> Mode {
        self.settings.built_in.stage.mode.unwrap_or(Mode::Synced)
    }

    /// Whether words light up one by one where their times are known. Always while the extension is off.
    pub fn lights_words(&self) -> bool {
        !self.has(BuiltIn::StageExtras) || self.lyrics_mode() == Mode::Karaoke
    }

    /// How much larger than usual our lyrics are. Exactly 1 while the extension is off.
    pub fn lyrics_scale(&self) -> f32 {
        if self.has(BuiltIn::StageExtras) {
            f32::from(self.settings.built_in.stage.size()) / 100.
        } else {
            1.
        }
    }

    /// How much earlier the lyrics of a song are shown, in milliseconds. 0 while the extension is off.
    pub fn lyrics_offset(&self, song: &Uri) -> i32 {
        if self.has(BuiltIn::StageExtras) {
            self.settings.built_in.stage.offsets.of(song)
        } else {
            0
        }
    }

    /// Where the lyrics of the playing song are.
    pub fn lyrics_ms(&self, song: &Uri, now: f64) -> u64 {
        self.within_song(self.player.position_ms(now), i64::from(self.lyrics_offset(song)))
    }

    /// Where the song has to go so that its lyrics are at `ms`.
    pub fn lyrics_place(&self, song: &Uri, ms: u64) -> u64 {
        self.within_song(ms, -i64::from(self.lyrics_offset(song)))
    }

    fn within_song(&self, ms: u64, by: i64) -> u64 {
        if by == 0 {
            return ms;
        }
        ms.saturating_add_signed(by).min(self.player.duration_ms)
    }
}

impl Settings {
    /// Who is asked for lyrics besides Spotify, and whether that one comes first. Without the extension LRCLIB is asked
    /// only for better times.
    pub fn asks_for_lyrics(&self) -> (Source, bool) {
        if self.built_in.has(BuiltIn::StageExtras) {
            let source = self.built_in.stage.source.unwrap_or_default();
            (source, source != Source::Spotify)
        } else {
            (if self.lyrics_words { Source::Lrclib } else { Source::Spotify }, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, turn};
    use super::super::{BuiltIns, Change};
    use super::*;

    fn set(a: &mut App, set: Set) {
        turn(a, Change::Stage(set));
    }

    #[test]
    fn the_size_has_steps_and_ends_and_counts_only_while_it_is_on() {
        let mut a = app();
        set(&mut a, Set::Size(130));
        assert_eq!((a.settings.built_in.stage.size(), a.lyrics_scale()), (130, 1.));
        turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
        assert_eq!(a.lyrics_scale(), 1.3);
        for (asked, size) in [(0, 70), (74, 70), (75, 80), (100, 100), (149, 150), (255, 150)] {
            set(&mut a, Set::Size(asked));
            assert_eq!(a.settings.built_in.stage.size(), size, "{asked}");
        }
    }

    #[test]
    fn settings_of_before_and_of_nobody_have_a_size_that_can_be_used() {
        let read = |text: &str| serde_json::from_str::<BuiltIns>(text).unwrap().stage.size();
        assert_eq!(read(r#"{"on":["stage-extras"]}"#), 100);
        assert_eq!(read(r#"{"stage":{}}"#), 100);
        assert_eq!(read(r#"{"stage":{"size":3}}"#), 70);
        assert_eq!(read(r#"{"stage":{"size":120}}"#), 120);
    }

    #[test]
    fn a_reset_keeps_only_the_offsets_and_starts_with_word_by_word() {
        let mut a = app();
        a.settings.lyrics_words = true;
        turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
        let first = a.settings.built_in.stage.clone();
        let song = Uri::track("0000000000000000000001");
        for one in [
            Set::Size(130),
            Set::Offset(song.clone(), 500),
            Set::Mode(Mode::Synced),
            Set::Source(Source::Genius),
            Set::Lyrics(Shows::Off),
            Set::CoverRight(true),
            Set::CoverAlone(Align::Right),
            Set::CoverHeight(Height::Bottom),
            Set::Player(Seen::Never),
            Set::Background(Background::Solid),
            Set::Color(RgbColor::new(1, 2, 3)),
            Set::Blur(255),
            Set::Brightness(0),
            Set::Start(true),
        ] {
            set(&mut a, one);
        }
        let stage = &a.settings.built_in.stage;
        assert_eq!((stage.blur(), stage.brightness(), stage.start), (100, 20, true));
        let text = serde_json::to_string(&a.settings.built_in).unwrap();
        assert_eq!(serde_json::from_str::<BuiltIns>(&text).unwrap(), a.settings.built_in);
        set(&mut a, Set::Reset);
        assert_eq!(a.lyrics_offset(&song), 500);
        set(&mut a, Set::Offset(song, 0));
        assert_eq!(a.settings.built_in.stage, first);
        assert_eq!((a.lyrics_mode(), a.lyrics_source()), (Mode::Karaoke, Source::Lrclib));
    }

    #[test]
    fn a_source_is_asked_only_while_it_is_chosen_and_the_extension_is_on() {
        use Source::*;
        let mut a = app();
        assert_eq!(a.settings.asks_for_lyrics(), (Spotify, false));
        turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
        assert_eq!(a.settings.asks_for_lyrics(), (Spotify, false), "turning it on asks nobody");
        for source in Source::ALL {
            set(&mut a, Set::Source(source));
            assert_eq!(a.settings.asks_for_lyrics(), (source, source != Spotify));
            let provider = Some(source.name().into());
            assert_eq!(Source::of(&Lyrics { provider, ..Default::default() }), source);
        }
        turn(&mut a, Change::Turn(BuiltIn::StageExtras, false));
        assert_eq!(a.settings.asks_for_lyrics(), (Spotify, false));
        a.settings.lyrics_words = true;
        assert_eq!(a.settings.asks_for_lyrics(), (Lrclib, false), "the setting works as before");
        assert_eq!(Source::of(&Lyrics { provider: Some("musixmatch".into()), ..Default::default() }), Spotify);
    }

    #[test]
    fn the_seconds_before_the_end_have_steps_and_ends() {
        let mut a = app();
        assert_eq!(a.settings.built_in.stage.seconds(), 30);
        for (asked, seconds) in [(0, 10), (12, 10), (35, 35), (255, 60)] {
            set(&mut a, Set::Seconds(asked));
            assert_eq!(a.settings.built_in.stage.seconds(), seconds, "{asked}");
        }
    }

    #[test]
    fn the_mode_starts_with_word_by_word_and_is_kept() {
        for (words, first) in [(false, Mode::Synced), (true, Mode::Karaoke)] {
            let mut a = app();
            a.settings.lyrics_words = words;
            assert!(a.lights_words() && a.stage().is_none(), "it is off");
            turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
            assert_eq!((a.lyrics_mode(), a.lights_words()), (first, words));
            let other = if words { Mode::Synced } else { Mode::Karaoke };
            set(&mut a, Set::Mode(other));
            turn(&mut a, Change::Turn(BuiltIn::StageExtras, false));
            assert!(a.lights_words());
            turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
            assert_eq!(a.lyrics_mode(), other, "the choice is kept");
            assert!(a.stage().is_some());
            a.settings.classic_lyrics = true;
            assert!(a.stage().is_none(), "the classic lyrics keep their look");
        }
    }

    #[test]
    fn an_offset_belongs_to_a_song_and_has_steps_and_ends() {
        let song = |id: usize| Uri::track(&format!("{id:022}"));
        let mut a = app();
        a.player.duration_ms = 200_000;
        set(&mut a, Set::Offset(song(1), 700));
        assert_eq!((a.lyrics_offset(&song(1)), a.lyrics_place(&song(1), 5000)), (0, 5000), "it is off");
        turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
        assert_eq!((a.lyrics_offset(&song(1)), a.lyrics_offset(&song(2))), (700, 0));
        assert_eq!((a.lyrics_ms(&song(1), 0.), a.lyrics_ms(&song(2), 0.)), (700, 0));
        assert_eq!((a.lyrics_place(&song(1), 5000), a.lyrics_place(&song(1), 300)), (4300, 0));
        for (asked, ms) in [(-49, 0), (-50, -100), (149, 100), (99_999, 10_000), (i32::MIN, -10_000)] {
            set(&mut a, Set::Offset(song(1), asked));
            assert_eq!(a.lyrics_offset(&song(1)), ms, "{asked}");
        }
        assert_eq!((a.lyrics_ms(&song(1), 0.), a.lyrics_place(&song(1), 195_000)), (0, 200_000), "within the song");
        for id in 2..1_002 {
            set(&mut a, Set::Offset(song(id), 100));
        }
        let kept = |id| a.lyrics_offset(&song(id)) != 0;
        assert!(!kept(1) && kept(2) && kept(1_001), "the oldest one goes");
        let text = serde_json::to_string(&a.settings.built_in).unwrap();
        assert_eq!(serde_json::from_str::<BuiltIns>(&text).unwrap(), a.settings.built_in);
    }
}
