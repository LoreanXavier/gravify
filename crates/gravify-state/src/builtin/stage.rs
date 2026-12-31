//! What [`BuiltIn::StageExtras`] remembers about the lyrics and the full screen.

use super::BuiltIn;
use crate::App;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    /// In percent, on top of the size that follows the window.
    size: u8,
}

impl Default for Stage {
    fn default() -> Self {
        Self { size: Self::USUAL }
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

    pub(super) fn set_size(&mut self, percent: u8) {
        self.size = Self { size: percent }.size();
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
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, turn};
    use super::super::{BuiltIns, Change};
    use super::*;

    #[test]
    fn the_size_has_steps_and_ends_and_counts_only_while_it_is_on() {
        let mut a = app();
        turn(&mut a, Change::LyricsSize(130));
        assert_eq!((a.settings.built_in.stage.size(), a.lyrics_scale()), (130, 1.));
        turn(&mut a, Change::Turn(BuiltIn::StageExtras, true));
        assert_eq!(a.lyrics_scale(), 1.3);
        for (asked, size) in [(0, 70), (74, 70), (75, 80), (100, 100), (149, 150), (255, 150)] {
            turn(&mut a, Change::LyricsSize(asked));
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
}
