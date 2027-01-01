//! The part that makes sound. It plays one song and knows the one after it, nothing more.

use crate::queue::Item;
use gravify_model::{PlaylistItemContent, TransitionRecipe, Uri};
use gravify_state::settings::{AudioQuality, Settings, VolumeLevel};

/// What the settings say about the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    pub quality: AudioQuality,
    /// A lower quality may be used when the connection is slow.
    pub auto_quality: bool,
    /// `None` for the default device of Windows.
    pub output: Option<String>,
    pub exclusive: bool,
    /// The volume stays at the top.
    pub full_volume: bool,
    /// How loud all songs shall be. `None` leaves them as they are.
    pub level: Option<VolumeLevel>,
    pub mono: bool,
    pub equalizer: Option<[f32; 6]>,
    pub crossfade_ms: u32,
    pub gapless: bool,
    pub automix: bool,
    /// `None` when local files are switched off.
    pub local_folders: Option<Vec<String>>,
    /// How much room songs may take on the disk.
    pub cache_mib: u32,
}

impl From<&Settings> for Playback {
    fn from(s: &Settings) -> Self {
        // The page hides these two unless what they belong to is chosen.
        let exclusive = s.output_device.is_some() && s.exclusive_mode;
        Self {
            quality: s.streaming_quality,
            auto_quality: s.auto_adjust_quality,
            output: s.output_device.clone(),
            exclusive,
            full_volume: exclusive && s.force_volume,
            level: s.normalize_volume.then_some(s.volume_level),
            mono: s.mono_audio,
            equalizer: s.equalizer_enabled.then_some(s.equalizer_bands),
            crossfade_ms: if s.crossfade_enabled { s.crossfade_ms } else { 0 },
            gapless: s.gapless,
            automix: s.automix,
            local_folders: s.show_local_files.then(|| s.local_file_sources.clone()),
            cache_mib: s.cache_limit_mib,
        }
    }
}

impl Default for Playback {
    fn default() -> Self {
        Self::from(&Settings::default())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeckState {
    /// Counts the songs that were started, also when one song starts twice.
    pub starts: u64,
    pub uri: Option<Uri>,
    /// It sounds, or will as soon as it is loaded.
    pub playing: bool,
    pub loading: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub speed: f32,
    pub volume: f32,
    /// Counts songs that could not be played.
    pub failures: u64,
    /// Counts how often a song had to wait because no output could be opened for it.
    pub mutes: u64,
    /// Counts how often playback ran out of songs.
    pub ends: u64,
    /// How long the service wants no more songs to be asked for. 0 when it has not said anything.
    pub rest_ms: u64,
}

pub trait Deck {
    fn load(&mut self, item: &Item, about: Option<&PlaylistItemContent>, at_ms: u64, play: bool);
    /// What goes on without a gap when the current song ends.
    fn follow(&mut self, next: Option<(&Item, Option<&PlaylistItemContent>)>);
    /// The name and length of a song that was handed over without them have arrived.
    fn named(&mut self, _: &Item, _: &PlaylistItemContent) {}
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, ms: u64);
    fn set_volume(&mut self, volume: f32);
    fn set_speed(&mut self, speed: f32);
    /// The settings, at the start and whenever they change. A deck does with them what it can.
    fn apply(&mut self, _: &Playback) {}
    /// Optional server transition recipe for the currently queued `(current, next)` pair.
    /// Decks that do not support per-pair mixing ignore it and use global crossfade only.
    fn set_transition(&mut self, _: Option<&TransitionRecipe>) {}
    /// Current playback context URI (e.g. album vs playlist), used for album loudness normalization.
    fn set_context(&mut self, _: Option<&Uri>) {}
    /// Key & tempo adjustments (enabled flag and per-song/global store).
    fn set_key_tempo(&mut self, _enabled: bool, _store: &gravify_model::key_tempo::KeyTempoStore) {}
    fn state(&mut self) -> DeckState;
}
