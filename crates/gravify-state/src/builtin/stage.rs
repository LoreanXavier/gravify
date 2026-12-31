//! What [`BuiltIn::StageExtras`] remembers about the lyrics and the full screen.

use super::BuiltIn;
use crate::App;
use gravify_model::Uri;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    /// In percent, on top of the size that follows the window.
    size: u8,
    pub offsets: Offsets,
}

/// One option that the user changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    /// In percent of the usual size.
    Size(u8),
    /// How much earlier the lyrics of this song are shown, in milliseconds.
    Offset(Uri, i32),
}

impl Default for Stage {
    fn default() -> Self {
        Self { size: Self::USUAL, offsets: Offsets::default() }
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
        }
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
