//! The buttons of the player bar that the user can take out. What a player needs is not among them: play and the time line.

use crate::{App, BuiltIn, Settings};

macro_rules! buttons {
    ($($item:ident, $key:literal, $name:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum BarButton { $($item),+ }
        impl BarButton {
            /// From left to right.
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            /// As it is written in the settings. It never changes.
            pub fn key(self) -> &'static str { match self { $(Self::$item => $key),+ } }
            pub fn name(self) -> &'static str { match self { $(Self::$item => $name),+ } }
        }
    };
}

buttons! {
    Shuffle, "shuffle", "Shuffle";
    Speed, "speed", "Change speed";
    Back, "back-15", "Skip back 15 seconds";
    Previous, "previous", "Previous";
    Next, "next", "Next";
    Forward, "forward-15", "Skip forward 15 seconds";
    Repeat, "repeat", "Repeat";
    KeyTempo, "key-tempo", "Key & tempo";
    JumpToSong, "jump-to-song", "Jump to playing song";
    SleepTimer, "sleep-timer", "Sleep timer";
    LoopPart, "loop-part", "Loop a part";
    SongMarks, "song-marks", "Marks in songs";
    Lyrics, "lyrics", "Lyrics";
    NowPlaying, "now-playing", "Now playing view";
    Queue, "queue", "Queue";
    Devices, "devices", "Connect to a device";
    Volume, "volume", "Volume";
    Miniplayer, "miniplayer", "Miniplayer";
    FullScreen, "full-screen", "Full screen";
}

impl BarButton {
    /// The button that an extension brings. Hiding it leaves the extension on.
    pub fn of(one: BuiltIn) -> Option<Self> {
        Some(match one {
            BuiltIn::KeyTempo => Self::KeyTempo,
            BuiltIn::JumpToSong => Self::JumpToSong,
            BuiltIn::SleepTimer => Self::SleepTimer,
            BuiltIn::LoopPart => Self::LoopPart,
            BuiltIn::SongMarks => Self::SongMarks,
            _ => return None,
        })
    }

    /// Returns whether something changed.
    pub(crate) fn show(self, settings: &mut Settings, on: bool) -> bool {
        let hidden = &mut settings.hidden_bar_buttons;
        let before = hidden.len();
        hidden.retain(|key| key != self.key());
        if !on {
            hidden.push(self.key().into());
        }
        hidden.len() != before
    }
}

impl App {
    /// Whether the user wants to see it. What is playing decides on its own.
    pub fn shows(&self, button: BarButton) -> bool {
        !self.settings.hidden_bar_buttons.iter().any(|key| key == button.key())
    }

    /// Whether the bar can have it at all, for music or for what is spoken.
    pub fn offers(&self, button: BarButton, talk: bool) -> bool {
        use BarButton::*;
        match button {
            Shuffle | Repeat => !talk,
            Speed | Back | Forward => talk,
            SleepTimer => talk || self.has(BuiltIn::SleepTimer),
            KeyTempo => self.has(BuiltIn::KeyTempo),
            JumpToSong => self.has(BuiltIn::JumpToSong),
            LoopPart => self.has(BuiltIn::LoopPart),
            SongMarks => self.has(BuiltIn::SongMarks),
            // With the strip there is a way already.
            NowPlaying => !self.settings.closed_panel_strip,
            Miniplayer => self.settings_info.capabilities.miniplayer,
            Previous | Next | Lyrics | Queue | Devices | Volume | FullScreen => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{builtin::Change, settings::Switch, Action, Setting};

    #[test]
    fn a_hidden_button_stays_hidden_and_keys_of_a_newer_version_survive() {
        let mut app = App::new(1440, &Default::default());
        let text = r#"{"hidden_bar_buttons":["from-the-future"]}"#;
        app.restore_settings(serde_json::from_str(text).unwrap());
        assert!(BarButton::ALL.iter().all(|b| app.shows(*b)));
        let set = |app: &mut App, button, on| app.act(Action::Set(Setting::BarButton(button, on)), 0.);
        assert!(!set(&mut app, BarButton::Miniplayer, false).is_empty());
        assert!(set(&mut app, BarButton::Miniplayer, false).is_empty(), "nothing is written twice");
        assert!(!app.shows(BarButton::Miniplayer) && app.shows(BarButton::Devices));
        let text = serde_json::to_string(&app.settings).unwrap();
        let mut again = App::new(1440, &Default::default());
        again.restore_settings(serde_json::from_str(&text).unwrap());
        assert_eq!(again.settings.hidden_bar_buttons, ["from-the-future", "miniplayer"]);
        set(&mut again, BarButton::Miniplayer, true);
        assert_eq!(again.settings.hidden_bar_buttons, ["from-the-future"]);
    }

    #[test]
    fn an_extension_that_is_turned_on_shows_its_button_again() {
        let mut app = App::new(1440, &Default::default());
        app.act(Action::Set(Setting::BarButton(BarButton::LoopPart, false)), 0.);
        app.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::LoopPart, true))), 0.);
        assert!(app.shows(BarButton::LoopPart));
    }

    #[test]
    fn the_button_of_the_now_playing_view_replaces_the_strip() {
        let mut app = App::new(1440, &Default::default());
        let page = app.panels.main_width();
        assert!(!app.offers(BarButton::NowPlaying, false));
        app.act(Action::Set(Setting::Switch(Switch::Strip, false)), 0.);
        assert!(app.offers(BarButton::NowPlaying, false));
        assert_eq!(app.panels.main_width(), page + 40);
        let saved = app.settings.clone();
        let mut again = App::new(1440, &saved.panels);
        again.restore_settings(saved);
        assert_eq!(again.panels.main_width(), page + 40);
    }
}
