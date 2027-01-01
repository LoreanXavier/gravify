//! State actions for the Key & tempo built-in extension. Behavior: `docs/spec/key-and-tempo.md`.

use crate::builtin::BuiltIn;
use crate::{App, Effect};
use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
use gravify_model::Uri;

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    SetSong {
        uri: Uri,
        setting: KeyTempoSetting,
    },
    /// What all songs without a setting of their own get. The song `current` follows it from now on.
    SetAll {
        setting: KeyTempoSetting,
        current: Option<Uri>,
    },
    ResetSong(Uri),
    /// Opens its small window over the player bar. Only the interface has something to do.
    Show,
}

impl App {
    pub fn restore_key_tempo(&mut self, mut store: KeyTempoStore) {
        store.sanitize();
        self.key_tempo = store;
    }

    /// The key and tempo of the Jam's host. While they count on this PC, our own do not.
    pub fn host_key_tempo(&self) -> Option<&KeyTempoStore> {
        self.jam.together.tune.as_deref().filter(|_| self.player.plays_here())
    }

    /// Effective adjustment for `uri` taking the built-in extension toggle and item kind into account.
    pub fn effective_key_tempo(&self, uri: &Uri) -> KeyTempoSetting {
        if let Some(theirs) = self.host_key_tempo() {
            theirs.effective(uri)
        } else if self.has(BuiltIn::KeyTempo) {
            self.key_tempo.effective(uri)
        } else {
            KeyTempoSetting::NEUTRAL
        }
    }

    pub(crate) fn handle_key_tempo(&mut self, intent: Intent, out: &mut Vec<Effect>) {
        if !self.player.plays_here() || self.host_key_tempo().is_some() {
            return;
        }
        let before = self.key_tempo.clone();
        match intent {
            Intent::SetSong { uri, setting } if KeyTempoStore::applies_to(&uri) => {
                self.key_tempo.set_song(uri.as_str(), setting)
            }
            Intent::ResetSong(uri) if KeyTempoStore::applies_to(&uri) => self.key_tempo.reset_song(uri.as_str()),
            Intent::SetSong { .. } | Intent::ResetSong(_) | Intent::Show => {}
            Intent::SetAll { setting, current } => self.key_tempo.set_all(setting, current.as_ref().map(Uri::as_str)),
        }
        if self.key_tempo != before {
            out.push(Effect::SaveKeyTempo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::Change;
    use crate::{Action, Device, SavedPanels, Setting};

    #[test]
    fn toggle_and_edits_emit_effects_and_respect_local_playback() {
        let mut app = App::new(1440, &SavedPanels::default());
        let song = Uri::track("song1");
        assert!(!app.has(BuiltIn::KeyTempo));
        assert_eq!(app.effective_key_tempo(&song), KeyTempoSetting::NEUTRAL);

        let fx = app.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::KeyTempo, true))), 1.0);
        assert!(app.has(BuiltIn::KeyTempo));
        assert!(fx.contains(&Effect::SaveSettings));

        let moved = KeyTempoSetting { semitones: 3, cents: -10, tempo: 1.15, vinyl: false };
        let fx = app.act(Action::KeyTempo(Intent::SetSong { uri: song.clone(), setting: moved }), 2.0);
        assert!(fx.contains(&Effect::SaveKeyTempo));
        assert_eq!(app.effective_key_tempo(&song), moved);

        // Turning the extension off makes effective tuning neutral without losing saved overrides.
        let fx = app.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::KeyTempo, false))), 3.0);
        assert!(fx.contains(&Effect::SaveSettings));
        assert_eq!(app.effective_key_tempo(&song), KeyTempoSetting::NEUTRAL);
        app.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::KeyTempo, true))), 4.0);
        assert_eq!(app.effective_key_tempo(&song), moved);

        // Remote device active: edits are ignored.
        app.player.devices = [Device { local: false, active: true, ..Default::default() }].into();
        let all = |setting, current| Action::KeyTempo(Intent::SetAll { setting, current });
        let fx = app.act(all(KeyTempoSetting::NEUTRAL, Some(song.clone())), 5.0);
        assert!(!fx.contains(&Effect::SaveKeyTempo));
        assert_eq!(app.effective_key_tempo(&song), moved);

        // Putting all songs back leaves another song its own setting.
        app.player.devices = Default::default();
        app.act(all(moved, None), 6.0);
        let fx = app.act(all(KeyTempoSetting::NEUTRAL, Some(Uri::track("song2"))), 7.0);
        assert!(fx.contains(&Effect::SaveKeyTempo));
        assert_eq!(app.effective_key_tempo(&song), moved);
        assert_eq!(app.effective_key_tempo(&Uri::track("song2")), KeyTempoSetting::NEUTRAL);
    }
    #[test]
    fn the_host_of_a_jam_counts_first_and_changes_nothing_of_ours() {
        let mut app = App::new(1440, &SavedPanels::default());
        let (song, ours) = (Uri::track("a"), KeyTempoSetting { semitones: 3, ..KeyTempoSetting::NEUTRAL });
        app.key_tempo.set_song(song.as_str(), ours);
        let mut theirs = KeyTempoStore::default();
        theirs.set_all(KeyTempoSetting { tempo: 0.9, ..KeyTempoSetting::NEUTRAL }, None);
        let together = crate::jam::Together { tune: Some(theirs.clone().into()), ..Default::default() };
        app.handle(crate::Event::Together(together), 0.0);
        assert_eq!(app.effective_key_tempo(&song), theirs.all, "also without the extension");
        let fx = app.act(Action::KeyTempo(Intent::ResetSong(song.clone())), 1.0);
        assert!(!fx.contains(&Effect::SaveKeyTempo));
        app.handle(crate::Event::Together(Default::default()), 2.0);
        assert_eq!(app.effective_key_tempo(&song), KeyTempoSetting::NEUTRAL);
        assert_eq!(app.key_tempo.of(song.as_str()), ours);
    }
}
