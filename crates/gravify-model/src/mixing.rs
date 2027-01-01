//! Playlist mixing domain types: transitions, presets, audio analysis (BPM, key, waveform), and lens state.
//! Behavior: `docs/spec/playlist-mixing.md`.

use crate::auto_mix::{Beats, Outline};
use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

/// Musical key metadata for a track (`AUDIO_ATTRIBUTES_V2`, module `40595`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicalKey {
    /// Standard pitch name such as `"A"`, `"F#"`, `"Bb"`.
    pub standard_key: Arc<str>,
    pub minor: bool,
    /// Camelot wheel notation such as `"8A"`, `"11B"`.
    pub camelot: Arc<str>,
    /// Badge background hex color supplied by the server.
    pub color: Arc<str>,
}

impl MusicalKey {
    /// Formats the standard key with musical accidentals (`♯`, `♭`) and trailing `m` for minor keys.
    pub fn format_standard(&self) -> String {
        if self.standard_key.is_empty() {
            return String::new();
        }
        let pitch = self.standard_key.replace('#', "♯").replace('b', "♭");
        if self.minor {
            format!("{pitch}m")
        } else {
            pitch
        }
    }
}

/// Which key notation(s) are shown in the Key tracklist column (`21850`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyNotation {
    pub camelot: bool,
    pub standard: bool,
}

impl Default for KeyNotation {
    fn default() -> Self {
        Self { camelot: true, standard: false }
    }
}

impl KeyNotation {
    /// Toggles Camelot or Standard while guaranteeing at least one notation stays enabled.
    pub fn toggle(&mut self, camelot: bool) {
        if camelot {
            self.camelot = !self.camelot;
            if !self.camelot && !self.standard {
                self.standard = true;
            }
        } else {
            self.standard = !self.standard;
            if !self.camelot && !self.standard {
                self.camelot = true;
            }
        }
    }
}

/// Three-band audio waveform (`THREEBAND_WAVEFORMS`, extension `237`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreeBandWaveform {
    pub sample_rate: i32,
    pub sample_window_ms: i32,
    pub lows: Vec<i32>,
    pub mids: Vec<i32>,
    pub highs: Vec<i32>,
    /// Precomputed band maxima (`>= 1`) so painting never scans all bins per frame.
    #[serde(default)]
    pub max_low: i32,
    #[serde(default)]
    pub max_mid: i32,
    #[serde(default)]
    pub max_high: i32,
    /// Where the song begins, gets going and lets go. Made together with the maxima.
    #[serde(skip)]
    pub outline: Option<Arc<Outline>>,
}

impl ThreeBandWaveform {
    pub fn is_valid(&self) -> bool {
        self.sample_window_ms > 0
            && !self.lows.is_empty()
            && self.lows.len() == self.mids.len()
            && self.mids.len() == self.highs.len()
    }

    /// Computes and caches the per-band maxima and the outline once. Not for the thread that draws.
    pub fn compute_maxima(&mut self) {
        self.max_low = self.lows.iter().copied().max().unwrap_or(1).max(1);
        self.max_mid = self.mids.iter().copied().max().unwrap_or(1).max(1);
        self.max_high = self.highs.iter().copied().max().unwrap_or(1).max(1);
        self.outline = Outline::new(self).map(Arc::new);
    }

    pub fn with_maxima(mut self) -> Self {
        self.compute_maxima();
        self
    }

    /// How loud each of 400 parts of the song is beside its other parts, from 0 to 255: verses are low, choruses high.
    pub fn shape(&self) -> Vec<u8> {
        const PARTS: usize = 400;
        /// So much of the song counts for one place, so that parts are seen and not beats.
        const SMOOTH_MS: usize = 2_500;
        let count = self.lows.len().min(self.mids.len()).min(self.highs.len());
        if !self.is_valid() || count == 0 {
            return Vec::new();
        }
        let square = |v: i32| f64::from(v) * f64::from(v);
        let mut sums = Vec::with_capacity(count + 1);
        sums.push(0.);
        for i in 0..count {
            sums.push(sums[i] + square(self.lows[i]) + square(self.mids[i]) + square(self.highs[i]));
        }
        let half = SMOOTH_MS / self.sample_window_ms as usize / 2;
        let loud: Vec<f64> = (0..PARTS)
            .map(|part| {
                let middle = (2 * part + 1) * count / (2 * PARTS);
                let (from, to) = (middle.saturating_sub(half), (middle + half + 1).min(count));
                ((sums[to] - sums[from]) / (to - from) as f64).max(0.).sqrt()
            })
            .collect();
        let mut sorted = loud.clone();
        sorted.sort_by(f64::total_cmp);
        let high = sorted[PARTS * 97 / 100];
        // A song that is as loud everywhere gets no mountains.
        let low = sorted[PARTS * 5 / 100].min(high * 0.6);
        loud.into_iter().map(|v| ((v - low) / (high - low).max(1e-9) * 255.).round().clamp(0., 255.) as u8).collect()
    }

    /// Returns the cached `(max_low, max_mid, max_high)` as floats (`>= 1.0`).
    pub fn maxima(&self) -> (f32, f32, f32) {
        (self.max_low.max(1) as f32, self.max_mid.max(1) as f32, self.max_high.max(1) as f32)
    }
}

/// Track-level mixing metadata fetched via extended metadata (`AUDIO_ATTRIBUTES_V2` & `THREEBAND_WAVEFORMS`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackAudioInfo {
    pub bpm: Option<f64>,
    pub key: Option<MusicalKey>,
    /// Without a `key`: what it may be. Good enough to look at, not to choose a transition by.
    #[serde(default)]
    pub key_guess: Option<MusicalKey>,
    pub waveform: Option<ThreeBandWaveform>,
    /// Of the waveform. It stays when the waveform itself is let go.
    #[serde(skip)]
    pub outline: Option<Arc<Outline>>,
    /// Read them with [`Self::beats`].
    #[serde(skip)]
    pub beats: OnceLock<[Option<Beats>; 2]>,
}

impl Eq for TrackAudioInfo {}

impl TrackAudioInfo {
    pub fn set_waveform(&mut self, wave: ThreeBandWaveform) {
        self.outline = wave.outline.clone();
        self.waveform = Some(wave);
        self.beats = OnceLock::new();
    }

    pub fn without_waveform(&self) -> Self {
        let Self { bpm, key, key_guess, outline, beats, .. } = self;
        let (key, key_guess) = (key.clone(), key_guess.clone());
        Self { bpm: *bpm, key, key_guess, waveform: None, outline: outline.clone(), beats: beats.clone() }
    }

    /// The key for people to read, and whether it is only an estimate.
    pub fn shown_key(&self) -> Option<(&MusicalKey, bool)> {
        let sure = self.key.as_ref().map(|key| (key, false));
        sure.or_else(|| self.key_guess.as_ref().map(|key| (key, true)))
    }

    pub fn set_bpm(&mut self, bpm: Option<f64>) {
        self.bpm = bpm;
        self.beats = OnceLock::new();
    }

    /// Where the bars are at the beginning and at the end of the song, looked for once. This is the one place that says
    /// so: whoever knows the beats better answers here.
    pub fn beats(&self) -> &[Option<Beats>; 2] {
        self.beats.get_or_init(|| {
            let known = self.outline.as_ref().zip(self.bpm.filter(|b| b.is_finite() && *b > 0.0));
            [false, true].map(|leaving| known.and_then(|(outline, bpm)| outline.beats(bpm, leaving)))
        })
    }

    /// Returns the rounded BPM, scaled by `item_speed` when present and not 1.0 (`35400`, `8378`).
    pub fn display_bpm(&self, item_speed: Option<f64>) -> Option<u32> {
        let bpm = self.bpm.filter(|b| b.is_finite() && *b > 0.0)?;
        let speed = item_speed.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0);
        Some((bpm * speed).round().max(0.0) as u32)
    }
}

/// Transition preset identifiers matching Spotify's `PresetId` enum (`9032`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransitionPreset {
    #[default]
    None,
    SimpleFade,
    EqSwap,
    BassSwap,
    BassSwapFilterIn,
    BassSwapFilterOut,
    BassSwapEcho,
    BassAndMidSwap,
    FilterFadeOut,
    FilterFadeIn,
    FilterFadeInOut,
    SimpleCut,
    ReverbCut,
    RiserCut,
    ReverbRiserCut,
    EchoCut,
    BassSwapAtEnd,
    BassSwapLowPassFilterIn,
    BassSwapLowPassFilterOut,
    LowPassFilterFadeInOut,
    Dissolve,
    Surge,
    Afterglow,
    Unknown,
}

impl TransitionPreset {
    /// Primary presets shown in the Edit Transition panel (`33069`).
    pub const PANEL_PRESETS: [Self; 9] = [
        Self::SimpleFade,
        Self::BassSwap,
        Self::EqSwap,
        Self::BassSwapLowPassFilterIn,
        Self::BassSwapFilterIn,
        Self::SimpleCut,
        Self::Dissolve,
        Self::Surge,
        Self::Afterglow,
    ];

    /// Presets that `gravify-engine` maps to an audible `Blend` (excluding catalog-only presets).
    pub const SUPPORTED_DESKTOP: [Self; 6] = [
        Self::SimpleFade,
        Self::BassSwap,
        Self::EqSwap,
        Self::BassSwapLowPassFilterIn,
        Self::BassSwapFilterIn,
        Self::SimpleCut,
    ];

    pub fn from_i32(value: i32) -> Self {
        match value {
            0 => Self::None,
            1 => Self::SimpleFade,
            2 => Self::EqSwap,
            3 => Self::BassSwap,
            4 => Self::BassSwapFilterIn,
            5 => Self::BassSwapFilterOut,
            6 => Self::BassSwapEcho,
            7 => Self::BassAndMidSwap,
            8 => Self::FilterFadeOut,
            9 => Self::FilterFadeIn,
            10 => Self::FilterFadeInOut,
            11 => Self::SimpleCut,
            12 => Self::ReverbCut,
            13 => Self::RiserCut,
            14 => Self::ReverbRiserCut,
            15 => Self::EchoCut,
            16 => Self::BassSwapAtEnd,
            17 => Self::BassSwapLowPassFilterIn,
            18 => Self::BassSwapLowPassFilterOut,
            19 => Self::LowPassFilterFadeInOut,
            20 => Self::Dissolve,
            21 => Self::Surge,
            22 => Self::Afterglow,
            _ => Self::Unknown,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::SimpleFade => 1,
            Self::EqSwap => 2,
            Self::BassSwap => 3,
            Self::BassSwapFilterIn => 4,
            Self::BassSwapFilterOut => 5,
            Self::BassSwapEcho => 6,
            Self::BassAndMidSwap => 7,
            Self::FilterFadeOut => 8,
            Self::FilterFadeIn => 9,
            Self::FilterFadeInOut => 10,
            Self::SimpleCut => 11,
            Self::ReverbCut => 12,
            Self::RiserCut => 13,
            Self::ReverbRiserCut => 14,
            Self::EchoCut => 15,
            Self::BassSwapAtEnd => 16,
            Self::BassSwapLowPassFilterIn => 17,
            Self::BassSwapLowPassFilterOut => 18,
            Self::LowPassFilterFadeInOut => 19,
            Self::Dissolve => 20,
            Self::Surge => 21,
            Self::Afterglow => 22,
            Self::Unknown => -1,
        }
    }

    /// Display name matching module `74141`.
    pub fn label(self) -> &'static str {
        match self {
            Self::BassSwapLowPassFilterIn => "Wave",
            Self::BassSwapFilterIn => "Melt",
            Self::EqSwap => "Blend",
            Self::SimpleFade => "Fade",
            Self::BassSwap => "Rise",
            Self::SimpleCut => "Slam",
            Self::Dissolve => "Dissolve",
            Self::Surge => "Surge",
            Self::Afterglow => "Afterglow",
            Self::None => "No transition",
            Self::BassSwapFilterOut => "Bass Swap Filter Out",
            Self::BassSwapEcho => "Bass Swap Echo",
            Self::BassAndMidSwap => "Bass And Mid Swap",
            Self::FilterFadeOut => "Filter Fade Out",
            Self::FilterFadeIn => "Filter Fade In",
            Self::FilterFadeInOut => "Filter Fade In Out",
            Self::ReverbCut => "Reverb Cut",
            Self::RiserCut => "Riser Cut",
            Self::ReverbRiserCut => "Reverb Riser Cut",
            Self::EchoCut => "Echo Cut",
            Self::BassSwapAtEnd => "Bass Swap At End",
            Self::BassSwapLowPassFilterOut => "Bass Swap Low Pass Filter Out",
            Self::LowPassFilterFadeInOut => "Low Pass Filter Fade In Out",
            Self::Unknown => "Unknown",
        }
    }
}

/// Volume style IDs (`9032`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VolumeStyle {
    #[default]
    None,
    Cut,
    Crossfade,
    SlowInFastOut,
    FastInSlowOut,
    SlowInSlowOut,
    CrossShape,
    FullOverlap,
    Switcheroo,
    SlowInFastOutAtEnd,
    FastInAtStartSlowOut,
    SlowInSemiFastOutAtEnd,
    Unknown,
}

impl VolumeStyle {
    pub const MENU: [Self; 10] = [
        Self::None,
        Self::Crossfade,
        Self::CrossShape,
        Self::FullOverlap,
        Self::Cut,
        Self::SlowInSlowOut,
        Self::FastInAtStartSlowOut,
        Self::SlowInFastOutAtEnd,
        Self::SlowInSemiFastOutAtEnd,
        Self::FastInSlowOut,
    ];

    /// The styles of [`Self::MENU`] supported by `rustify_audio::VolumeBlend` (`FastInSlowOut` has no engine blend).
    pub const SUPPORTED_MENU: [Self; 9] = [
        Self::None,
        Self::Crossfade,
        Self::CrossShape,
        Self::FullOverlap,
        Self::Cut,
        Self::SlowInSlowOut,
        Self::FastInAtStartSlowOut,
        Self::SlowInFastOutAtEnd,
        Self::SlowInSemiFastOutAtEnd,
    ];

    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::None,
            1 => Self::Cut,
            2 => Self::Crossfade,
            3 => Self::SlowInFastOut,
            4 => Self::FastInSlowOut,
            5 => Self::SlowInSlowOut,
            6 => Self::CrossShape,
            7 => Self::FullOverlap,
            8 => Self::Switcheroo,
            9 => Self::SlowInFastOutAtEnd,
            10 => Self::FastInAtStartSlowOut,
            11 => Self::SlowInSemiFastOutAtEnd,
            _ => Self::Unknown,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Cut => 1,
            Self::Crossfade => 2,
            Self::SlowInFastOut => 3,
            Self::FastInSlowOut => 4,
            Self::SlowInSlowOut => 5,
            Self::CrossShape => 6,
            Self::FullOverlap => 7,
            Self::Switcheroo => 8,
            Self::SlowInFastOutAtEnd => 9,
            Self::FastInAtStartSlowOut => 10,
            Self::SlowInSemiFastOutAtEnd => 11,
            Self::Unknown => -1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Cut => "Center cut",
            Self::Crossfade => "Crossfade",
            Self::SlowInFastOut => "Slow in fast out",
            Self::FastInSlowOut => "Fast in slow out",
            Self::SlowInSlowOut => "Fade in fade out",
            Self::CrossShape => "Smooth crossfade",
            Self::FullOverlap => "Overlap",
            Self::Switcheroo => "Switcheroo",
            Self::SlowInFastOutAtEnd => "Fade in cut out",
            Self::FastInAtStartSlowOut => "Cut in fade out",
            Self::SlowInSemiFastOutAtEnd => "Fade in fast out",
            Self::Unknown => "Unknown",
        }
    }
}

/// EQ style IDs (`9032`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EqStyle {
    #[default]
    None,
    EqSwap,
    BassFadeIn,
    BassCrossfade,
    BassSwap,
    BassAndMidSwap,
    MidSwap,
    HiSwap,
    BassSwapAtEnd,
    BassSwapAtStart,
    BassCuts,
    NoBass,
    StartFadeOut,
    BassFadeOut,
    Unknown,
}

impl EqStyle {
    pub const MENU: [Self; 9] = [
        Self::None,
        Self::BassSwap,
        Self::BassSwapAtStart,
        Self::BassSwapAtEnd,
        Self::EqSwap,
        Self::BassCuts,
        Self::NoBass,
        Self::StartFadeOut,
        Self::BassFadeOut,
    ];

    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::None,
            1 => Self::EqSwap,
            2 => Self::BassFadeIn,
            3 => Self::BassCrossfade,
            4 => Self::BassSwap,
            7 => Self::BassAndMidSwap,
            8 => Self::MidSwap,
            9 => Self::HiSwap,
            10 => Self::BassSwapAtEnd,
            11 => Self::BassSwapAtStart,
            12 => Self::BassCuts,
            13 => Self::NoBass,
            14 => Self::StartFadeOut,
            15 => Self::BassFadeOut,
            _ => Self::Unknown,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::EqSwap => 1,
            Self::BassFadeIn => 2,
            Self::BassCrossfade => 3,
            Self::BassSwap => 4,
            Self::BassAndMidSwap => 7,
            Self::MidSwap => 8,
            Self::HiSwap => 9,
            Self::BassSwapAtEnd => 10,
            Self::BassSwapAtStart => 11,
            Self::BassCuts => 12,
            Self::NoBass => 13,
            Self::StartFadeOut => 14,
            Self::BassFadeOut => 15,
            Self::Unknown => -1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::EqSwap => "3-band fade",
            Self::BassFadeIn => "Bass fade in",
            Self::BassCrossfade => "Bass crossfade",
            Self::BassSwap => "Center bass swap",
            Self::BassAndMidSwap => "Bass and mid swap",
            Self::MidSwap => "Mid swap",
            Self::HiSwap => "Hi swap",
            Self::BassSwapAtEnd => "End bass swap",
            Self::BassSwapAtStart => "Start bass swap",
            Self::BassCuts => "Quick bass cut",
            Self::NoBass => "Long bass cut",
            Self::StartFadeOut => "Start fade out",
            Self::BassFadeOut => "Bass fade out",
            Self::Unknown => "Unknown",
        }
    }
}

/// Filter FX style IDs (`9032`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilterFxStyle {
    #[default]
    None,
    Echo,
    Reverb,
    Riser,
    ReverbRiser,
    FilterIn,
    FilterOut,
    FilterInFilterOut,
    EchoAtEnd,
    LowPassFilterIn,
    LowPassFilterOut,
    LowPassFilterInLowPassFilterOut,
    FilterInLowPassFilterOut,
    LowPassFilterInFilterOut,
    HighPassFilterHalfOut,
    NoiseOutEnd,
    Unknown,
}

impl FilterFxStyle {
    pub const MENU: [Self; 11] = [
        Self::None,
        Self::LowPassFilterOut,
        Self::LowPassFilterIn,
        Self::LowPassFilterInLowPassFilterOut,
        Self::LowPassFilterInFilterOut,
        Self::FilterOut,
        Self::FilterIn,
        Self::FilterInFilterOut,
        Self::FilterInLowPassFilterOut,
        Self::HighPassFilterHalfOut,
        Self::NoiseOutEnd,
    ];

    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::None,
            1 => Self::Echo,
            2 => Self::Reverb,
            3 => Self::Riser,
            4 => Self::ReverbRiser,
            5 => Self::FilterIn,
            6 => Self::FilterOut,
            7 => Self::FilterInFilterOut,
            8 => Self::EchoAtEnd,
            9 => Self::LowPassFilterIn,
            10 => Self::LowPassFilterOut,
            11 => Self::LowPassFilterInLowPassFilterOut,
            12 => Self::FilterInLowPassFilterOut,
            13 => Self::LowPassFilterInFilterOut,
            14 => Self::HighPassFilterHalfOut,
            15 => Self::NoiseOutEnd,
            _ => Self::Unknown,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Echo => 1,
            Self::Reverb => 2,
            Self::Riser => 3,
            Self::ReverbRiser => 4,
            Self::FilterIn => 5,
            Self::FilterOut => 6,
            Self::FilterInFilterOut => 7,
            Self::EchoAtEnd => 8,
            Self::LowPassFilterIn => 9,
            Self::LowPassFilterOut => 10,
            Self::LowPassFilterInLowPassFilterOut => 11,
            Self::FilterInLowPassFilterOut => 12,
            Self::LowPassFilterInFilterOut => 13,
            Self::HighPassFilterHalfOut => 14,
            Self::NoiseOutEnd => 15,
            Self::Unknown => -1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Echo => "Echo",
            Self::Reverb => "Reverb",
            Self::Riser => "Riser",
            Self::ReverbRiser => "Reverb Riser",
            Self::FilterIn => "High pass filter in",
            Self::FilterOut => "High pass filter out",
            Self::FilterInFilterOut => "High pass filter in high pass filter out",
            Self::EchoAtEnd => "Echo At End",
            Self::LowPassFilterIn => "Low pass filter in",
            Self::LowPassFilterOut => "Low pass filter out",
            Self::LowPassFilterInLowPassFilterOut => "Low pass filter in low pass filter out",
            Self::FilterInLowPassFilterOut => "High pass filter in low pass filter out",
            Self::LowPassFilterInFilterOut => "Low pass filter in high pass filter out",
            Self::HighPassFilterHalfOut => "High-pass filter half out",
            Self::NoiseOutEnd => "Noise out end",
            Self::Unknown => "Unknown",
        }
    }
}

/// Reverb/Echo/Delay effect style IDs (`9032`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FxEffectStyle {
    #[default]
    None,
    ReverbOutCentre,
    ReverbCutEnd,
    ReverbOutEnd,
    EchoHalfCutEnd,
    EchoHalfOutEnd,
    Echo3QCutEnd,
    Echo3QOutEnd,
    DelayHalfCutEnd,
    Delay3QCutEnd,
    Echo1CutEnd,
    Echo1OutEnd,
    Unknown,
}

impl FxEffectStyle {
    pub const MENU: [Self; 12] = [
        Self::None,
        Self::ReverbOutCentre,
        Self::ReverbCutEnd,
        Self::ReverbOutEnd,
        Self::EchoHalfCutEnd,
        Self::EchoHalfOutEnd,
        Self::Echo3QCutEnd,
        Self::Echo3QOutEnd,
        Self::DelayHalfCutEnd,
        Self::Delay3QCutEnd,
        Self::Echo1CutEnd,
        Self::Echo1OutEnd,
    ];

    /// Effects that do not require track BPM (`Reverb*` and `None`).
    pub const SUPPORTED_NO_BPM: [Self; 4] = [Self::None, Self::ReverbOutCentre, Self::ReverbCutEnd, Self::ReverbOutEnd];

    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::None,
            1 => Self::ReverbOutCentre,
            2 => Self::ReverbCutEnd,
            3 => Self::ReverbOutEnd,
            4 => Self::EchoHalfCutEnd,
            5 => Self::EchoHalfOutEnd,
            6 => Self::Echo3QCutEnd,
            7 => Self::Echo3QOutEnd,
            8 => Self::DelayHalfCutEnd,
            9 => Self::Delay3QCutEnd,
            10 => Self::Echo1CutEnd,
            11 => Self::Echo1OutEnd,
            _ => Self::Unknown,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::ReverbOutCentre => 1,
            Self::ReverbCutEnd => 2,
            Self::ReverbOutEnd => 3,
            Self::EchoHalfCutEnd => 4,
            Self::EchoHalfOutEnd => 5,
            Self::Echo3QCutEnd => 6,
            Self::Echo3QOutEnd => 7,
            Self::DelayHalfCutEnd => 8,
            Self::Delay3QCutEnd => 9,
            Self::Echo1CutEnd => 10,
            Self::Echo1OutEnd => 11,
            Self::Unknown => -1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ReverbOutCentre => "Reverb out center",
            Self::ReverbCutEnd => "Reverb cut end",
            Self::ReverbOutEnd => "Reverb out end",
            Self::EchoHalfCutEnd => "Echo ½ cut end",
            Self::EchoHalfOutEnd => "Echo ½ out end",
            Self::Echo3QCutEnd => "Echo ¾ cut end",
            Self::Echo3QOutEnd => "Echo ¾ out end",
            Self::DelayHalfCutEnd => "Delay ½ cut end",
            Self::Delay3QCutEnd => "Delay ¾ cut end",
            Self::Echo1CutEnd => "Echo 1 cut end",
            Self::Echo1OutEnd => "Echo 1 out end",
            Self::Unknown => "Unknown",
        }
    }
}

/// Looping style IDs (`9032`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LoopingStyle {
    #[default]
    None,
    OneBeat,
    TwoBeat,
    FourBeat,
    EightBeat,
    SixteenBeat,
    HalvingEnd,
    Unknown,
}

impl LoopingStyle {
    pub const MENU: [Self; 7] = [
        Self::None,
        Self::OneBeat,
        Self::TwoBeat,
        Self::FourBeat,
        Self::EightBeat,
        Self::SixteenBeat,
        Self::HalvingEnd,
    ];

    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::None,
            1 => Self::TwoBeat,
            2 => Self::FourBeat,
            3 => Self::EightBeat,
            4 => Self::SixteenBeat,
            5 => Self::HalvingEnd,
            8 => Self::OneBeat,
            _ => Self::Unknown,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::TwoBeat => 1,
            Self::FourBeat => 2,
            Self::EightBeat => 3,
            Self::SixteenBeat => 4,
            Self::HalvingEnd => 5,
            Self::OneBeat => 8,
            Self::Unknown => -1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::OneBeat => "1 beat loop",
            Self::TwoBeat => "2 beat loop",
            Self::FourBeat => "4 beat loop",
            Self::EightBeat => "8 beat loop",
            Self::SixteenBeat => "16 beat loop",
            Self::HalvingEnd => "Loop halving",
            Self::Unknown => "Unknown",
        }
    }
}

/// Overlap geometry between outgoing track A and incoming track B (`47619`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransitionOverlap {
    pub track_a_row_id: Arc<str>,
    pub track_b_row_id: Arc<str>,
    pub start_a_ms: i32,
    pub start_b_ms: i32,
    pub duration_ms: i32,
    pub speed_a: Option<f32>,
    pub speed_b: Option<f32>,
    pub duration_bars: Option<i32>,
    pub is_beatmatched: bool,
    pub track_a_uri: Arc<str>,
    pub track_b_uri: Arc<str>,
    pub bpm_a: f32,
    pub bpm_b: f32,
    pub item_speed_a: f64,
    pub item_speed_b: f64,
    /// Preserved raw protobuf fields we do not interpret (fields 12–15 playable URIs / beats hashes, and future fields).
    #[serde(default)]
    pub raw_extra: Vec<(u32, Vec<u8>)>,
}

impl Eq for TransitionOverlap {}

/// A control point on an automation curve (both axes normalized 0.0..=1.0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransitionCurvePoint {
    pub position: f32,
    pub value: f32,
}

impl Eq for TransitionCurvePoint {}

/// Preset and per-ingredient overrides inside `AutoTransitionRecipe` (`47619`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionPresetData {
    pub id: TransitionPreset,
    pub preset_type: i32,
    pub volume_style_override: Option<VolumeStyle>,
    pub eq_style_override: Option<EqStyle>,
    pub filter_fx_style_override: Option<FilterFxStyle>,
    pub fx_style_override: Option<FxEffectStyle>,
    pub looping_style_override: Option<LoopingStyle>,
    pub has_curve_overrides: bool,
    #[serde(default)]
    pub volume_out_curve: Vec<TransitionCurvePoint>,
    #[serde(default)]
    pub volume_in_curve: Vec<TransitionCurvePoint>,
    #[serde(default)]
    pub eq_out_curve: Vec<TransitionCurvePoint>,
    #[serde(default)]
    pub eq_in_curve: Vec<TransitionCurvePoint>,
    #[serde(default)]
    pub filter_out_curve: Vec<TransitionCurvePoint>,
    #[serde(default)]
    pub filter_in_curve: Vec<TransitionCurvePoint>,
    /// Preserved raw protobuf bytes for curve override fields 6–11 (including extra EQ/filter bands) until that lane is edited.
    #[serde(default)]
    pub raw_curve_lanes: Vec<(u32, Vec<u8>)>,
    /// The curves of equalizer and filter lanes (8 to 11) that have no field here, such as the middle and high band. They
    /// stay when the first one is edited.
    #[serde(default)]
    pub other_bands: Vec<(u32, Vec<u8>)>,
    /// Preserved raw protobuf bytes for unmodeled preset fields (13, 14, 15, 17, and future fields) until replaced, and
    /// for a preset or style (1, 3, 4, 5, 12, 16) with a number we do not know.
    #[serde(default)]
    pub raw_extra: Vec<(u32, Vec<u8>)>,
}

impl TransitionPresetData {
    /// Drops preserved raw wire bytes for one curve field (`6..=11`) when the user edits that lane.
    pub fn clear_raw_curve(&mut self, field: u32) {
        self.raw_curve_lanes.retain(|(n, _)| *n != field);
    }

    /// Drops preserved FX curve overrides (fields 13–14) when the user replaces the FX style.
    pub fn clear_fx_raw(&mut self) {
        self.raw_extra.retain(|(n, _)| *n != 13 && *n != 14);
    }

    /// Drops preserved looping block overrides (field 17) when the user replaces the looping style.
    pub fn clear_looping_raw(&mut self) {
        self.raw_extra.retain(|(n, _)| *n != 17);
    }

    pub fn has_overrides(&self) -> bool {
        self.volume_style_override.is_some()
            || self.eq_style_override.is_some()
            || self.filter_fx_style_override.is_some()
            || self.fx_style_override.is_some()
            || self.looping_style_override.is_some()
            || self.has_curve_overrides
            || !self.volume_out_curve.is_empty()
            || !self.volume_in_curve.is_empty()
            || !self.eq_out_curve.is_empty()
            || !self.eq_in_curve.is_empty()
            || !self.filter_out_curve.is_empty()
            || !self.filter_in_curve.is_empty()
            || !self.raw_curve_lanes.is_empty()
            // An unknown preset (field 1) is a preset and no change to one.
            || self.raw_extra.iter().any(|(n, _)| *n != 1)
    }
}

/// Resolved classification of a transition chip label (`79601`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    Auto,
    Custom,
    Preset(TransitionPreset),
}

impl TransitionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Custom => "Custom",
            Self::Preset(preset) => preset.label(),
        }
    }
}

/// Decoded `automix.auto_transition_recipe` or `automix.backend_auto_transition` (`47619`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionRecipe {
    pub overlap: Option<TransitionOverlap>,
    pub preset: Option<TransitionPresetData>,
    pub is_overlap_override: bool,
    pub is_preset_id_override: bool,
    pub beatmatch_preference: i32,
    /// Preserved raw protobuf bytes for any unknown top-level recipe fields.
    #[serde(default)]
    pub raw_extra: Vec<(u32, Vec<u8>)>,
    /// Made by [`crate::auto_mix`] and changed by nobody since: it is "Auto", however it is made. It is never stored.
    #[serde(skip)]
    pub ours: bool,
}

impl TransitionRecipe {
    /// Nobody has chosen it by hand, also where "Auto" means that there is no transition.
    pub fn is_auto(&self) -> bool {
        self.ours || self.kind() == TransitionKind::Auto
    }

    /// Classifies the recipe into Auto, Custom, or named Preset (`79601`).
    pub fn kind(&self) -> TransitionKind {
        if self.ours && self.preset.as_ref().is_none_or(|p| p.id != TransitionPreset::None) {
            return TransitionKind::Auto;
        }
        let auto_preset = !self.is_preset_id_override;
        let has_overrides = self.preset.as_ref().is_some_and(TransitionPresetData::has_overrides);
        if (auto_preset && (has_overrides || self.is_overlap_override)) || (!auto_preset && has_overrides) {
            TransitionKind::Custom
        } else if auto_preset {
            TransitionKind::Auto
        } else if let Some(preset) = &self.preset {
            TransitionKind::Preset(preset.id)
        } else {
            TransitionKind::Auto
        }
    }

    /// Checks whether this recipe matches the adjacent pair `(a_uri, b_uri)` and item speeds (`82736`, `88100`, `44668`).
    pub fn applies_to(&self, a_uri: &Uri, b_uri: &Uri, speed_a: f64, speed_b: f64) -> bool {
        let Some(overlap) = &self.overlap else { return false };
        if overlap.track_a_uri.as_ref() != a_uri.as_str() || overlap.track_b_uri.as_ref() != b_uri.as_str() {
            return false;
        }
        if !overlap.is_beatmatched {
            return true;
        }
        speed_matches(overlap.item_speed_a, speed_a) && speed_matches(overlap.item_speed_b, speed_b)
    }
}

fn speed_matches(stored: f64, current: f64) -> bool {
    let norm = |s: f64| if s.is_finite() && s > 0.0 { s } else { 1.0 };
    stored == 0.0 || (norm(stored) - norm(current)).abs() <= 0.001
}

/// Reason a playlist row cannot be mixed (`82736`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotMixableReason {
    Free,
    OptOut,
    EntityKind,
    Unknown,
}

impl NotMixableReason {
    pub fn from_attr(value: Option<&str>) -> Self {
        match value {
            Some("free") => Self::Free,
            Some("opt-out") => Self::OptOut,
            Some("entity-kind") => Self::EntityKind,
            _ => Self::Unknown,
        }
    }
}

/// Per-item mixing lens attributes and audio metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistItemMix {
    /// True when the row carries `custom_reporting_attribution == "MixedPlaylist"` or `not-mixable` (`82736`).
    pub decorated: bool,
    pub not_mixable: Option<NotMixableReason>,
    pub item_speed: Option<u32>,
    pub transition: Option<TransitionRecipe>,
    pub backend_auto_transition: Option<TransitionRecipe>,
}

impl PlaylistItemMix {
    /// Speed multiplier as `f64` (`item_speed` stored as milli-speed, 1000 = 1.0×).
    pub fn speed(&self) -> f64 {
        self.item_speed.filter(|&s| s > 0).map_or(1.0, |s| f64::from(s) / 1000.0)
    }

    pub fn set_speed(&mut self, speed: Option<f64>) {
        self.item_speed = speed
            .filter(|s| s.is_finite() && *s > 0.0 && (*s - 1.0).abs() > 0.001)
            .map(|s| (s * 1000.0).round() as u32);
    }

    /// The active recipe for transitioning from this item to `next`, if valid (`82736`, `18163`).
    pub fn effective_transition<'a>(&'a self, a_uri: &Uri, b_uri: &Uri, next: &Self) -> Option<&'a TransitionRecipe> {
        let (sa, sb) = (self.speed(), next.speed());
        self.transition
            .as_ref()
            .filter(|r| r.applies_to(a_uri, b_uri, sa, sb))
            .or_else(|| self.backend_auto_transition.as_ref().filter(|r| r.applies_to(a_uri, b_uri, sa, sb)))
    }
}

/// Playlist-level mixing state and capabilities (`64495`, `77547`, `51234`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistMix {
    /// True when `formatListData.attributes["mix"] == "true"` or `"mix-type" == "only-auto"`.
    pub mixed: bool,
    pub only_auto: bool,
    pub has_custom_transitions: bool,
    /// True on non-owner playlists when `availableSignals` contains `"mix-auto-toggle-off"`.
    pub auto_mix_on: bool,
    pub opted_out: bool,
}

/// What the server adds to a playlist when it is asked for the mixing lens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistLens {
    pub mix: PlaylistMix,
    /// Every row in the order of the playlist: its id in the list, its address and what is known about its mixing.
    pub items: Vec<(Option<Arc<str>>, Option<Uri>, PlaylistItemMix)>,
}

impl PlaylistMix {
    /// Whether the playlist is currently in mixed mode for display and playback.
    pub fn is_active(&self) -> bool {
        (self.mixed || self.auto_mix_on) && !self.opted_out
    }
}

/// Signal-level mix toggle action (`18163`, `67686`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MixAction {
    /// Owner turns Mix on or off (`mix-state`).
    OwnerToggle(bool),
    /// Listener turns AutoMix on or off on another person's playlist (`mix-auto-toggle-on` / `mix-auto-toggle-off`).
    AutoMix(bool),
    /// Listener opts out or opts back in on another person's mixed playlist (`mix-opt-out` / `mix-remove-opt-out`).
    OptOut(bool),
}

/// Whether two keys of the Camelot wheel (`8A`, `11B`) go together: they have at least six of their seven notes in
/// common, which are the same place and the ones beside it, major or minor.
pub fn camelot_compatible(a: &str, b: &str) -> bool {
    let place = |s: &str| {
        let number = s.trim().strip_suffix(['A', 'B', 'a', 'b'])?.parse::<u8>().ok()?;
        (1..=12).contains(&number).then_some(number)
    };
    place(a).zip(place(b)).is_some_and(|(a, b)| matches!(a.abs_diff(b), 0 | 1 | 11))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three minutes in steps of 20 ms, as loud as `at` says for each part between 0 and 1.
    fn song(at: impl Fn(f32) -> i32) -> ThreeBandWaveform {
        let lows: Vec<i32> = (0..9000).map(|i| at(i as f32 / 9000.)).collect();
        ThreeBandWaveform { sample_window_ms: 20, mids: lows.clone(), highs: lows.clone(), lows, ..Default::default() }
    }

    #[test]
    fn the_shape_shows_the_loud_parts_of_a_song_beside_its_quiet_ones() {
        let shape = song(|at| if (0.25..0.5).contains(&at) { 100 } else { 40 }).shape();
        assert_eq!(shape.len(), 400);
        assert_eq!((shape[40], shape[150], shape[300]), (0, 255, 0));
        // A master that is loud everywhere still has its quieter parts, but no more than it has.
        let loud = song(|at| if at < 0.5 { 100 } else { 90 }).shape();
        assert_eq!((loud[100], loud[300]), (255, 191));
        // Beats are not seen: ten times a second loud and quiet is one level.
        let beats = song(|at| if (at * 9000.) as i32 % 5 == 0 { 120 } else { 30 }).shape();
        assert!(beats[10..390].iter().all(|v| *v > 200), "{beats:?}");
    }

    #[test]
    fn a_waveform_without_values_has_no_shape() {
        assert!(ThreeBandWaveform::default().shape().is_empty());
        assert!(ThreeBandWaveform { sample_window_ms: 0, ..song(|_| 1) }.shape().is_empty());
        assert!(song(|_| 0).shape().iter().all(|v| *v == 0), "silence is thin");
    }
}
