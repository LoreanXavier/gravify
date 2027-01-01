//! Domain types for Key & tempo adjustments, musical key math (Standard and Camelot),
//! and bounded per-song persistence. Behavior: `docs/spec/key-and-tempo.md`.

use crate::mixing::{MusicalKey, TrackAudioInfo};
use crate::uri::{Uri, UriKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Maximum pitch shift in semitones in either direction.
pub const MAX_SEMITONES: i8 = 12;
/// Maximum fine tuning in cents in either direction.
pub const MAX_CENTS: i8 = 50;
/// Allowed music tempo multiplier range (50% to 200%).
pub const MIN_TEMPO: f32 = 0.5;
pub const MAX_TEMPO: f32 = 2.0;
/// Maximum number of per-song entries kept in `key-tempo.json`.
pub const KEY_TEMPO_LIMIT: usize = 512;

const MAJOR_NOTES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
const MINOR_NOTES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "G♯", "A", "B♭", "B"];

/// Beats in a minute as the tags of a file have them. `None` for what no song has, such as the 0 that some programs write.
pub fn tempo_of_tag(text: &str) -> Option<f64> {
    let bpm: f64 = text.trim().replace(',', ".").parse().ok()?;
    (30.0..=300.0).contains(&bpm).then_some(bpm)
}

/// A musical key represented by its root pitch class (`0 = C` .. `11 = B`) and mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PitchKey {
    pub root: i8,
    pub minor: bool,
}

impl PitchKey {
    pub const fn new(root: i8, minor: bool) -> Self {
        Self { root: root.rem_euclid(12), minor }
    }

    /// Parses a Camelot wheel position such as `"8A"` (A minor) or `"11B"` (A major).
    pub fn from_camelot(code: &str) -> Option<Self> {
        let code = code.trim();
        let (num_str, minor) = if let Some(s) = code.strip_suffix('A').or_else(|| code.strip_suffix('a')) {
            (s, true)
        } else {
            let s = code.strip_suffix('B').or_else(|| code.strip_suffix('b'))?;
            (s, false)
        };
        let n: i8 = num_str.parse().ok().filter(|n| (1..=12).contains(n))?;
        let anchor = if minor { 9 } else { 0 };
        Some(Self::new(anchor + 7 * (n - 8), minor))
    }

    /// Parses a `MusicalKey` from either its Camelot code or its standard pitch name.
    pub fn from_musical(key: &MusicalKey) -> Option<Self> {
        if let Some(parsed) = Self::from_camelot(&key.camelot) {
            return Some(parsed);
        }
        Self::from_standard(&key.standard_key, key.minor)
    }

    /// Parses a standard pitch name (`"C"`, `"F#"`, `"F♯"`, `"Bb"`, `"B♭"`, `"Am"`, etc.).
    pub fn from_standard(name: &str, minor: bool) -> Option<Self> {
        let raw = name.trim();
        if raw.is_empty() {
            return None;
        }
        let (raw, minor) = if let Some(stripped) = raw.strip_suffix(" minor") {
            (stripped.trim(), true)
        } else if let Some(stripped) = raw.strip_suffix(" major") {
            (stripped.trim(), false)
        } else if let Some(stripped) = raw.strip_suffix('m') {
            (stripped.trim(), true)
        } else {
            (raw, minor)
        };
        let mut chars = raw.chars();
        let letter = chars.next()?.to_ascii_uppercase();
        let base = match letter {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let acc = match chars.as_str() {
            "" => 0,
            "#" | "♯" => 1,
            "b" | "♭" => -1,
            _ => return None,
        };
        Some(Self::new(base + acc, minor))
    }

    /// The key in the tags of a file, in the spellings that programs use: `Am`, `A minor`, `Dbmaj`, `C#`, a place on the
    /// Camelot wheel such as `08A`, or in Open Key such as `1d`. `None` for `o` (off key) and for what makes no sense.
    pub fn of_tag(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            let (number, side) = text.split_at_checked(text.len() - 1)?;
            // Open Key begins at C major and A minor, the wheel of Camelot has these at 8.
            let open = matches!(side, "d" | "m" | "D" | "M");
            let number: i8 = number.trim().parse().ok().filter(|n| (1..=12).contains(n))?;
            let minor = matches!(side, "A" | "a" | "m" | "M");
            let place = if open { (number + 6) % 12 + 1 } else { number };
            return (open || matches!(side, "A" | "a" | "B" | "b"))
                .then(|| Self::from_camelot(&format!("{place}{}", if minor { 'A' } else { 'B' })))?;
        }
        let end =
            text.char_indices().skip(1).find(|(_, c)| !matches!(c, '#' | '♯' | 'b' | '♭')).map_or(text.len(), |c| c.0);
        let (note, mode) = text.split_at(end);
        let mode = mode.trim_matches(|c: char| c.is_whitespace() || c == '-' || c == '_');
        let minor = match mode {
            "" | "M" => false,
            "m" => true,
            _ => match mode.to_lowercase().as_str() {
                "min" | "minor" => true,
                "maj" | "major" => false,
                _ => return None,
            },
        };
        Self::from_standard(note, minor)
    }

    /// As the service tells it about its songs. The colors are ours: neighbours on the wheel, which go well together,
    /// have neighbouring colors.
    pub fn to_musical(self) -> MusicalKey {
        const COLORS: [&str; 12] = [
            "#7fe3c4", "#86e39a", "#a9e07c", "#d3db6e", "#f0cd6b", "#f7b673", "#f79f86", "#f58fa4", "#ee8fc6",
            "#d497e6", "#aea5f0", "#8fc1f2",
        ];
        let camelot = self.camelot();
        let place = camelot.trim_end_matches(['A', 'B']).parse::<usize>().map_or(0, |n| n - 1);
        MusicalKey {
            standard_key: self.note_name().into(),
            minor: self.minor,
            color: COLORS[place].into(),
            camelot: camelot.into(),
        }
    }

    /// Shifts this key by `semitones` while preserving major/minor mode.
    pub const fn transposed(self, semitones: i8) -> Self {
        Self::new(self.root + semitones, self.minor)
    }

    /// Compact standard notation for the player bar (e.g. `"Am"`, `"C♯m"`, `"E♭"`).
    pub fn short_name(self) -> String {
        let note = self.note_name();
        if self.minor {
            format!("{note}m")
        } else {
            note.to_string()
        }
    }

    /// Full standard notation for headers (e.g. `"A minor"`, `"C major"`).
    pub fn long_name(self) -> String {
        let note = self.note_name();
        if self.minor {
            format!("{note} minor")
        } else {
            format!("{note} major")
        }
    }

    pub const fn note_name(self) -> &'static str {
        let idx = self.root.rem_euclid(12) as usize;
        if self.minor {
            MINOR_NOTES[idx]
        } else {
            MAJOR_NOTES[idx]
        }
    }

    /// Position on the Camelot wheel (`"1A"`..`"12B"`).
    pub fn camelot(self) -> String {
        let anchor = if self.minor { 9 } else { 0 };
        let n = ((self.root - anchor) * 7 + 7).rem_euclid(12) + 1;
        format!("{n}{}", if self.minor { 'A' } else { 'B' })
    }
}

/// Shortest signed semitone distance (`-5..=6`) from `from_root` to `to_root`.
pub const fn shortest_shift(from_root: i8, to_root: i8) -> i8 {
    (to_root - from_root + 5).rem_euclid(12) - 5
}

/// Pitch and tempo adjustment for a track or for all tracks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyTempoSetting {
    pub semitones: i8,
    pub cents: i8,
    pub tempo: f32,
    pub vinyl: bool,
}

impl Default for KeyTempoSetting {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

impl KeyTempoSetting {
    pub const NEUTRAL: Self = Self { semitones: 0, cents: 0, tempo: 1.0, vinyl: false };

    pub fn clamped(self) -> Self {
        let tempo = if self.tempo.is_finite() {
            // Quantize to 0.1% so serialized values stay tidy and equality checks are stable.
            ((self.tempo.clamp(MIN_TEMPO, MAX_TEMPO) * 1000.0).round()) / 1000.0
        } else {
            1.0
        };
        Self {
            semitones: self.semitones.clamp(-MAX_SEMITONES, MAX_SEMITONES),
            cents: self.cents.clamp(-MAX_CENTS, MAX_CENTS),
            tempo,
            vinyl: self.vinyl,
        }
    }

    pub fn is_neutral(self) -> bool {
        let s = self.clamped();
        s.semitones == 0 && s.cents == 0 && (s.tempo - 1.0).abs() < 1e-4
    }

    pub fn key_moved(self) -> bool {
        let s = self.clamped();
        s.semitones != 0 || s.cents != 0
    }

    pub fn tempo_moved(self) -> bool {
        let s = self.clamped();
        (s.tempo - 1.0).abs() >= 1e-4
    }

    /// Tempo percentage delta relative to 100% (e.g. `-50..=100`).
    pub fn percent_delta(self) -> i32 {
        (self.clamped().tempo * 100.0).round() as i32 - 100
    }

    /// Formats semitone shift (`"0"`, `"+3"`, `"−2"`).
    pub fn format_semitones(self) -> String {
        match self.clamped().semitones {
            0 => "0".into(),
            n if n < 0 => format!("−{}", -n),
            n => format!("+{n}"),
        }
    }

    /// Formats fine tuning in cents (`"0¢"`, `"+15¢"`, `"−10¢"`).
    pub fn format_cents(self) -> String {
        match self.clamped().cents {
            0 => "0¢".into(),
            n if n < 0 => format!("−{}¢", -n),
            n => format!("+{n}¢"),
        }
    }

    /// Formats tempo delta (`"0%"`, `"+12%"`, `"−15%"`).
    pub fn format_percent(self) -> String {
        match self.percent_delta() {
            0 => "0%".into(),
            n if n < 0 => format!("−{}%", -n),
            n => format!("+{n}%"),
        }
    }

    /// Formats absolute tempo percentage (`"100%"`, `"125%"`).
    pub fn format_speed_percent(self) -> String {
        format!("{}%", (self.clamped().tempo * 100.0).round() as i32)
    }

    /// Whole BPM range reachable for a track with recorded `base_bpm`.
    pub fn bpm_range(base_bpm: f64) -> (f64, f64) {
        let lo = (base_bpm * f64::from(MIN_TEMPO)).ceil();
        let hi = (base_bpm * f64::from(MAX_TEMPO)).floor();
        (lo.max(1.0), hi.max(lo.max(1.0)))
    }

    /// Tempo ratio needed to play a track with `base_bpm` at `target_bpm`.
    pub fn tempo_for_bpm(base_bpm: f64, target_bpm: f64) -> f32 {
        if !base_bpm.is_finite() || base_bpm <= 0.0 || !target_bpm.is_finite() || target_bpm <= 0.0 {
            return 1.0;
        }
        if (target_bpm - base_bpm).abs() < 0.5 && target_bpm.round() == base_bpm.round() {
            return 1.0;
        }
        ((target_bpm / base_bpm) as f32).clamp(MIN_TEMPO, MAX_TEMPO)
    }

    /// Effective rounded BPM for a track with `base_bpm`.
    pub fn shifted_bpm(self, base_bpm: f64) -> u32 {
        (base_bpm * f64::from(self.clamped().tempo)).round().max(1.0) as u32
    }
}

/// One persisted per-song entry with a monotonic sequence for LRU eviction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyTempoEntry {
    #[serde(flatten)]
    pub setting: KeyTempoSetting,
    pub order: u64,
}

/// Global and per-song Key & tempo adjustments, bounded to [`KEY_TEMPO_LIMIT`] per-song entries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyTempoStore {
    pub all: KeyTempoSetting,
    pub songs: BTreeMap<String, KeyTempoEntry>,
}

impl KeyTempoStore {
    /// Whether Key & tempo applies to this URI (only music tracks and local audio files).
    pub fn applies_to(uri: &Uri) -> bool {
        matches!(uri.kind(), UriKind::Track | UriKind::Local)
    }

    /// Effective setting for `uri` (clamped).
    pub fn of(&self, uri: &str) -> KeyTempoSetting {
        self.songs.get(uri).map_or(self.all, |e| e.setting).clamped()
    }

    /// Effective setting for a `Uri`, returning neutral for non-music items (podcasts, chapters, etc.).
    pub fn effective(&self, uri: &Uri) -> KeyTempoSetting {
        if Self::applies_to(uri) {
            self.of(uri.as_str())
        } else {
            KeyTempoSetting::NEUTRAL
        }
    }

    /// True if `uri` has an explicit per-song override distinct from `all`.
    pub fn has_override(&self, uri: &str) -> bool {
        self.songs.contains_key(uri)
    }

    /// True if the active scope for `uri` is "All songs" (no per-song override and global is non-neutral).
    pub fn uses_all(&self, uri: &str) -> bool {
        !self.all.is_neutral() && !self.songs.contains_key(uri)
    }

    fn next_order(&self) -> u64 {
        self.songs.values().map(|e| e.order).max().unwrap_or(0).saturating_add(1)
    }

    /// Sets the adjustment for one song. A song that is played as it is, like all others, needs no entry. One that
    /// happens to have the setting of all songs keeps its own, for when that one changes.
    pub fn set_song(&mut self, uri: &str, setting: KeyTempoSetting) {
        let setting = setting.clamped();
        if setting.is_neutral() && self.all.is_neutral() {
            self.songs.remove(uri);
            return;
        }
        let order = self.next_order();
        self.songs.insert(uri.to_owned(), KeyTempoEntry { setting, order });
        self.enforce_limit();
    }

    /// Sets the default of all songs without one of their own. The song `current_uri` follows it from now on.
    pub fn set_all(&mut self, setting: KeyTempoSetting, current_uri: Option<&str>) {
        self.all = setting.clamped();
        if let Some(uri) = current_uri {
            self.songs.remove(uri);
        }
    }

    /// Resets one song back to neutral (adds a neutral override if `all` is non-neutral, or removes the override).
    pub fn reset_song(&mut self, uri: &str) {
        self.set_song(uri, KeyTempoSetting::NEUTRAL);
    }

    /// Brings what was read from a file into the bounds.
    pub fn sanitize(&mut self) {
        self.all = self.all.clamped();
        for entry in self.songs.values_mut() {
            entry.setting = entry.setting.clamped();
        }
        let neutral = self.all.is_neutral();
        self.songs.retain(|uri, entry| !uri.is_empty() && !(neutral && entry.setting.is_neutral()));
        self.enforce_limit();
        // A number at the end of its range would leave no room for a newer one.
        if self.songs.values().any(|e| e.order > u64::MAX / 2) {
            let mut all: Vec<_> = self.songs.iter_mut().collect();
            all.sort_by(|a, b| (a.1.order, a.0).cmp(&(b.1.order, b.0)));
            all.into_iter().zip(1..).for_each(|((_, entry), n)| entry.order = n);
        }
    }

    fn enforce_limit(&mut self) {
        let Some(over) = self.songs.len().checked_sub(KEY_TEMPO_LIMIT).filter(|n| *n > 0) else { return };
        let mut oldest: Vec<_> = self.songs.iter().map(|(uri, e)| (e.order, uri.clone())).collect();
        oldest.sort();
        for (_, uri) in &oldest[..over] {
            self.songs.remove(uri);
        }
    }
}

/// Formatted readout shown in the player bar and big player (e.g. `"Am · 124"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarReadout {
    pub key_text: String,
    pub tempo_text: String,
    /// The key is only an estimate.
    pub estimated: bool,
    pub key_moved: bool,
    pub tempo_moved: bool,
}

impl BarReadout {
    pub fn format(setting: KeyTempoSetting, audio: Option<&TrackAudioInfo>) -> Self {
        let setting = setting.clamped();
        let shown = audio.and_then(TrackAudioInfo::shown_key);
        let base_key = shown.and_then(|(key, _)| PitchKey::from_musical(key));
        let base_bpm = audio.and_then(|a| a.bpm).filter(|b| b.is_finite() && *b > 0.0);

        let key_text = match base_key {
            Some(k) => k.transposed(setting.semitones).short_name(),
            None if setting.semitones != 0 => setting.format_semitones(),
            None if setting.cents != 0 => setting.format_cents(),
            None => "—".into(),
        };
        let tempo_text = match base_bpm {
            Some(bpm) => setting.shifted_bpm(bpm).to_string(),
            None if setting.tempo_moved() => setting.format_speed_percent(),
            None => "—".into(),
        };
        Self {
            key_text,
            tempo_text,
            estimated: base_key.is_some() && shown.is_some_and(|(_, estimated)| estimated),
            key_moved: setting.key_moved() || (setting.vinyl && setting.tempo_moved()),
            tempo_moved: setting.tempo_moved(),
        }
    }

    pub fn any_moved(&self) -> bool {
        self.key_moved || self.tempo_moved
    }

    pub fn combined(&self) -> String {
        format!("{}{} · {}", if self.estimated { "~" } else { "" }, self.key_text, self.tempo_text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_tempos_in_the_tags_of_a_file() {
        let key = |text: &str| PitchKey::of_tag(text).map(|key| key.camelot());
        for text in ["Am", "A minor", "Amin", "A min", "a minor", "8A", "08A", "8a", "1m", "01m", " Am "] {
            assert_eq!(key(text).as_deref(), Some("8A"), "{text}");
        }
        for text in ["C", "Cmaj", "C major", "CM", "8B", "1d", "C-major"] {
            assert_eq!(key(text).as_deref(), Some("8B"), "{text}");
        }
        for (text, camelot) in [
            ("C#m", "12A"),
            ("C♯ minor", "12A"),
            ("Dbmaj", "3B"),
            ("Db", "3B"),
            ("Bb", "6B"),
            ("Bbm", "3A"),
            ("B", "1B"),
            ("Bm", "10A"),
            ("bm", "10A"),
            ("Ebm", "2A"),
            ("6d", "1B"),
            ("6m", "1A"),
            ("12m", "7A"),
            ("12d", "7B"),
            ("5m", "12A"),
        ] {
            assert_eq!(key(text).as_deref(), Some(camelot), "{text}");
        }
        for text in
            ["", "o", "O", "0A", "13B", "8", "8C", "H", "Am7b5", "All", "1", "ü", "8ü", "-1A", "unknown", "Energy 7"]
        {
            assert_eq!(key(text), None, "{text}");
        }
        for (text, bpm) in [("128", 128.0), ("127.98", 127.98), (" 92,5 ", 92.5), ("30", 30.0)] {
            assert_eq!(tempo_of_tag(text), Some(bpm));
        }
        for text in ["", "0", "0.00", "-120", "1000", "NaN", "inf", "fast", "120 BPM?"] {
            assert_eq!(tempo_of_tag(text), None, "{text}");
        }
    }

    #[test]
    fn every_key_becomes_one_of_the_service_and_back() {
        for root in 0..12 {
            for minor in [false, true] {
                let key = PitchKey::new(root, minor);
                let theirs = key.to_musical();
                assert_eq!(PitchKey::from_musical(&theirs), Some(key));
                assert_eq!(&*theirs.camelot, key.camelot());
            }
        }
    }

    #[test]
    fn camelot_and_standard_keys_round_trip_all_24_keys() {
        for (code, short, long) in [
            ("8A", "Am", "A minor"),
            ("8B", "C", "C major"),
            ("11A", "F♯m", "F♯ minor"),
            ("5A", "Cm", "C minor"),
            ("1B", "B", "B major"),
            ("12B", "E", "E major"),
            ("4B", "A♭", "A♭ major"),
            ("1A", "G♯m", "G♯ minor"),
        ] {
            let k = PitchKey::from_camelot(code).expect(code);
            assert_eq!(k.short_name(), short);
            assert_eq!(k.long_name(), long);
            assert_eq!(k.camelot(), code);
            let from_std = PitchKey::from_standard(short, false).expect(short);
            assert_eq!(from_std, k);
        }
        for n in 1..=12 {
            for suffix in ['A', 'B'] {
                let code = format!("{n}{suffix}");
                let k = PitchKey::from_camelot(&code).unwrap();
                assert_eq!(k.camelot(), code);
                assert_eq!(k.transposed(12), k);
                assert_eq!(k.transposed(5).transposed(-5), k);
            }
        }
        for bad in ["", "0A", "13B", "8C", "8", "A"] {
            assert_eq!(PitchKey::from_camelot(bad), None, "{bad}");
        }
    }

    #[test]
    fn shortest_shift_picks_nearest_semitone_path() {
        assert_eq!(shortest_shift(9, 0), 3);
        assert_eq!(shortest_shift(0, 9), -3);
        assert_eq!(shortest_shift(0, 6), 6);
        assert_eq!(shortest_shift(6, 0), 6);
        assert_eq!(shortest_shift(4, 4), 0);
    }

    #[test]
    fn store_handles_per_song_all_songs_and_evicts_oldest_beyond_limit() {
        let mut store = KeyTempoStore::default();
        let a = "spotify:track:a";
        let b = "spotify:track:b";
        let c = "spotify:track:c";

        store.set_song(a, KeyTempoSetting { semitones: 3, ..Default::default() });
        assert_eq!(store.of(a).semitones, 3);
        assert_eq!(store.of(b).semitones, 0);

        store.set_all(KeyTempoSetting { semitones: -2, tempo: 1.1, ..Default::default() }, Some(a));
        assert_eq!(store.of(a).semitones, -2);
        assert_eq!(store.of(c).semitones, -2);
        assert!(!store.has_override(a));

        store.reset_song(b);
        assert_eq!(store.of(b), KeyTempoSetting::NEUTRAL);
        assert!(store.has_override(b));

        // Fill beyond KEY_TEMPO_LIMIT and verify LRU eviction keeps the newest entries.
        let mut bounded = KeyTempoStore::default();
        for i in 0..(KEY_TEMPO_LIMIT + 25) {
            bounded.set_song(&format!("spotify:track:{i:04}"), KeyTempoSetting { semitones: 1, ..Default::default() });
        }
        assert_eq!(bounded.songs.len(), KEY_TEMPO_LIMIT);
        assert!(!bounded.has_override("spotify:track:0000"));
        assert!(!bounded.has_override("spotify:track:0024"));
        assert!(bounded.has_override("spotify:track:0025"));
        assert!(bounded.has_override(&format!("spotify:track:{:04}", KEY_TEMPO_LIMIT + 24)));
    }

    #[test]
    fn a_setting_for_all_songs_that_passes_by_leaves_the_songs_their_own() {
        let two = KeyTempoSetting { semitones: 2, ..Default::default() };
        let (a, b) = ("spotify:track:a", "spotify:track:b");
        let mut store = KeyTempoStore::default();
        store.set_song(a, two);
        // Somebody goes up to three semitones for all songs, step by step, and back.
        for semitones in [1, 2, 3, 0] {
            store.set_all(KeyTempoSetting { semitones, ..Default::default() }, Some(b));
            store.sanitize();
        }
        assert_eq!((store.of(a), store.of(b)), (two, KeyTempoSetting::NEUTRAL));
        // The other way round: this song goes past the setting of all.
        store.set_all(two, None);
        store.set_song(b, two);
        store.set_all(KeyTempoSetting::NEUTRAL, None);
        assert_eq!(store.of(b), two);
        store.reset_song(b);
        assert!(!store.has_override(b), "nothing is kept for a song that is played as it is");
    }

    #[test]
    fn the_newest_song_stays_whatever_numbers_a_file_has() {
        let one = KeyTempoSetting { semitones: 1, ..Default::default() };
        let mut store = KeyTempoStore::default();
        for n in 0..KEY_TEMPO_LIMIT {
            let order = u64::MAX - (n as u64 % 3);
            store.songs.insert(format!("spotify:track:{n:04}"), KeyTempoEntry { setting: one, order });
        }
        store.sanitize();
        store.set_song("spotify:track:AAAA", one);
        store.set_song("spotify:track:0000", one);
        store.set_song("spotify:track:BBBB", one);
        assert!(store.has_override("spotify:track:AAAA") && store.has_override("spotify:track:0000"));
        assert_eq!(store.songs.len(), KEY_TEMPO_LIMIT);
    }

    #[test]
    fn readout_formats_known_and_unknown_audio_without_inventing_values() {
        let audio = TrackAudioInfo {
            bpm: Some(124.0),
            key: Some(MusicalKey { standard_key: "A".into(), minor: true, camelot: "8A".into(), color: "".into() }),
            ..Default::default()
        };
        let r = BarReadout::format(KeyTempoSetting::NEUTRAL, Some(&audio));
        assert_eq!(r.combined(), "Am · 124");
        assert!(!r.any_moved());
        let by_ear = TrackAudioInfo { key: None, key_guess: audio.key.clone(), ..audio.clone() };
        let guess = BarReadout::format(KeyTempoSetting::NEUTRAL, Some(&by_ear.without_waveform()));
        assert_eq!((guess.combined().as_str(), guess.estimated), ("~Am · 124", true));

        let moved =
            BarReadout::format(KeyTempoSetting { semitones: 2, cents: 0, tempo: 1.1, vinyl: false }, Some(&audio));
        assert_eq!(moved.combined(), "Bm · 136");
        assert!(moved.key_moved && moved.tempo_moved);

        let unknown = BarReadout::format(KeyTempoSetting::NEUTRAL, None);
        assert_eq!(unknown.combined(), "— · —");
        assert!(!unknown.any_moved());
    }
}
