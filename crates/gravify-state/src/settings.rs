//! Shared settings data. Loading, writing, file pickers and device discovery belong to the host.
use crate::{
    library::{Choice, Layout},
    App, Change, Effect, RightPanel, SavedPanels,
};
use gravify_model::{AccountSetting, AccountSettings};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

mod language;
mod rows;
pub use language::Language;
pub use rows::{
    Control, Row, Section, EXPLICIT_LOCKED_TITLE, EXPLICIT_OFF_SENTENCE, SECTIONS, TOGETHER_SENTENCE, TOGETHER_SHORT,
    TOGETHER_TITLE, TOLD_SENTENCE, TOLD_TITLE,
};
pub const SETTINGS_VERSION: u32 = 1;
/// How long songs overlap when nothing else was chosen.
const FADE_MS: u32 = 5000;
/// How much room the songs of the cache may take, in MiB.
pub const CACHE_LIMITS: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];
pub const ZOOM: [u16; 7] = [70, 80, 90, 100, 110, 120, 130];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlacement {
    /// The restored bounds in points, also while the window is maximized.
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for WindowPlacement {
    fn default() -> Self {
        Self { x: None, y: None, width: 1600, height: 900, maximized: false, extra: BTreeMap::new() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioQuality {
    #[default]
    Automatic,
    Low,
    Normal,
    High,
    VeryHigh,
    Lossless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeLevel {
    Quiet,
    #[default]
    Normal,
    Loud,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Autostart {
    #[default]
    Off,
    Normal,
    Minimized,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    AutoDetect,
    None,
    Http,
    Socks4,
    Socks5,
}

/// Which versions this copy gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Stable,
    Nightly,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    pub host: String,
    pub port: Option<u16>,
    pub username: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Plain versioned settings persisted as JSON. Unknown fields survive round-trips via `extra`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub panels: SavedPanels,
    #[serde(skip)]
    pub panel_extras: BTreeMap<String, Value>,
    pub window: WindowPlacement,
    pub volume: f32,
    pub muted: bool,

    // Language & content
    pub language: Option<String>,
    pub allow_explicit: bool,

    // Audio quality & output
    pub streaming_quality: AudioQuality,
    pub force_volume: bool,
    pub auto_adjust_quality: bool,
    pub output_device: Option<String>,
    pub exclusive_mode: bool,

    // Volume controls & equalizer
    pub normalize_volume: bool,
    pub volume_level: VolumeLevel,
    pub mono_audio: bool,
    pub equalizer_enabled: bool,
    pub equalizer_preset: String,
    pub equalizer_bands: [f32; 6],
    pub custom_presets: BTreeMap<String, [f32; 6]>,

    // Library & local files
    pub compact_library: bool,
    /// How the sheet of a song sorts the playlists.
    pub save_order: crate::store::DestinationOrder,
    pub show_local_files: bool,
    pub local_file_sources: Vec<String>,

    // Display & zoom
    pub open_now_playing_on_play: bool,
    /// The closed panel on the right leaves a strip that opens it. Without one the player has a button for that.
    pub closed_panel_strip: bool,
    /// The keys of the buttons that the user has taken out of the player bar, see [`crate::BarButton`]. Those of a newer
    /// version survive an older one.
    pub hidden_bar_buttons: Vec<String>,
    pub track_notifications: bool,
    pub media_keys_overlay: bool,
    pub show_friend_activity: bool,
    pub zoom_percent: u16,
    pub reduce_motion: bool,
    pub canvas: bool,
    pub other_videos: bool,
    pub context_menu_shortcuts: bool,
    pub show_follows: bool,
    pub playlists_on_profile: bool,
    pub all_followers: bool,
    pub fewer_repeats: bool,
    pub appearance: crate::theme::Appearance,
    /// The extensions that come with the program.
    pub built_in: crate::builtin::BuiltIns,
    /// The lyrics look like in the official client.
    pub classic_lyrics: bool,
    /// The progress line is as thick as the song was loud, where the theme draws it so.
    pub loudness_line: bool,
    /// Grave dances beside the song, where the theme has him.
    pub dancing: bool,
    /// Ask LRCLIB for word times. It learns the title, the artist, the album and the length.
    pub lyrics_words: bool,
    /// Show the Latin letters that come with some lyrics.
    pub lyrics_latin: bool,
    pub automatic_updates: bool,
    /// `None` follows the channel this build comes from.
    pub update_channel: Option<UpdateChannel>,
    pub dismissed_following_banner: bool,
    /// Chosen in the window for the place of live events, the oldest first.
    pub recent_places: Vec<gravify_model::concerts::Place>,

    // Social & privacy
    pub private_session: bool,
    /// In seconds since 1970. `None` is until the program closes.
    pub private_session_ends: Option<u64>,
    pub publish_listening_activity: bool,
    pub publish_top_artists: bool,
    pub new_playlists_public: bool,
    /// In a Jam: a connection of our own with the others who use gravify, for the host's key, tempo and local files.
    pub jam_together: bool,
    /// The panel of the Jam has asked for it once.
    pub jam_together_asked: bool,

    // Playback & transitions
    pub autoplay: bool,
    pub crossfade_enabled: bool,
    pub crossfade_ms: u32,
    pub gapless: bool,
    pub automix: bool,
    pub smart_shuffle: bool,

    // Startup, window & compatibility
    pub autostart: Autostart,
    pub close_to_tray: bool,
    pub hardware_acceleration: bool,
    /// `spotify:` links open gravify. Only a new installation begins with it: an update does not take them from the
    /// official client.
    pub open_spotify_links: bool,
    /// `gravify`, `spotify` or the path of an `.ico` or `.png` file.
    pub app_icon: String,

    // Storage & network
    pub cache_dir: Option<String>,
    pub cache_limit_mib: u32,
    pub proxy: ProxySettings,

    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            panels: SavedPanels::default(),
            panel_extras: BTreeMap::new(),
            window: WindowPlacement::default(),
            volume: 1.0,
            muted: false,
            language: None,
            allow_explicit: true,
            streaming_quality: AudioQuality::Automatic,
            force_volume: false,
            auto_adjust_quality: true,
            output_device: None,
            exclusive_mode: false,
            normalize_volume: true,
            volume_level: VolumeLevel::Normal,
            mono_audio: false,
            equalizer_enabled: false,
            equalizer_preset: "flat".to_string(),
            equalizer_bands: [0.0; 6],
            custom_presets: BTreeMap::new(),
            compact_library: false,
            save_order: Default::default(),
            show_local_files: false,
            local_file_sources: Vec::new(),
            open_now_playing_on_play: true,
            closed_panel_strip: true,
            hidden_bar_buttons: Vec::new(),
            track_notifications: false,
            media_keys_overlay: true,
            show_friend_activity: false,
            zoom_percent: 100,
            reduce_motion: false,
            canvas: true,
            other_videos: true,
            context_menu_shortcuts: true,
            show_follows: true,
            playlists_on_profile: true,
            all_followers: true,
            fewer_repeats: true,
            appearance: Default::default(),
            built_in: Default::default(),
            classic_lyrics: false,
            loudness_line: true,
            dancing: true,
            lyrics_words: false,
            lyrics_latin: false,
            automatic_updates: true,
            update_channel: None,
            dismissed_following_banner: false,
            recent_places: Vec::new(),

            private_session: false,
            private_session_ends: None,
            publish_listening_activity: true,
            publish_top_artists: true,
            new_playlists_public: true,
            jam_together: false,
            jam_together_asked: false,
            autoplay: true,
            crossfade_enabled: false,
            crossfade_ms: FADE_MS,
            gapless: true,
            automix: true,
            smart_shuffle: true,
            autostart: Autostart::Off,
            close_to_tray: false,
            hardware_acceleration: true,
            open_spotify_links: false,
            app_icon: "gravify".to_string(),
            cache_dir: None,
            cache_limit_mib: 256,
            proxy: ProxySettings::default(),
            extra: BTreeMap::new(),
        }
    }
}

macro_rules! switches {
    ($($name:ident => $field:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Switch { $($name),+ }
        impl Switch {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];
            pub fn read(self,s:&Settings)->bool {match self { $(Self::$name=>s.$field),+ }}
            fn write(self,s:&mut Settings,to:bool){match self { $(Self::$name=>s.$field=to),+ }}
        }
    }
}

switches! {
    Compact=>compact_library, NowPlaying=>open_now_playing_on_play, Strip=>closed_panel_strip, Calm=>reduce_motion,
    Notifications=>track_notifications, Overlay=>media_keys_overlay,
    Friends=>show_friend_activity, Shortcuts=>context_menu_shortcuts, Exclusive=>exclusive_mode,
    ForceVolume=>force_volume, AutoQuality=>auto_adjust_quality, Normalize=>normalize_volume, Eq=>equalizer_enabled,
    LocalFiles=>show_local_files, Explicit=>allow_explicit, Canvas=>canvas, OtherVideos=>other_videos,
    RecentArtists=>publish_top_artists, Follows=>show_follows, NewPlaylists=>new_playlists_public,
    Playlists=>playlists_on_profile, Private=>private_session, Activity=>publish_listening_activity,
    Autoplay=>autoplay, Mono=>mono_audio, SmartShuffle=>smart_shuffle, Gapless=>gapless, Automix=>automix,
    Crossfade=>crossfade_enabled, Tray=>close_to_tray, Links=>open_spotify_links, Hardware=>hardware_acceleration,
    ClassicLyrics=>classic_lyrics, LoudnessLine=>loudness_line, Dancing=>dancing,
    WordByWord=>lyrics_words, LatinLyrics=>lyrics_latin, Updates=>automatic_updates, DismissBanner=>dismissed_following_banner,
    JamTogether=>jam_together, JamTogetherAsked=>jam_together_asked,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Switch(Switch, bool),
    Language(String),
    Zoom(u16),
    Output(Option<String>),
    Streaming(AudioQuality),
    Level(VolumeLevel),
    Band(usize, f32),
    Preset(String),
    SavePreset(String),
    DeletePreset,
    Source(String, bool),
    Everyone(bool),
    FewerRepeats(bool),
    CrossfadeMs(u32),
    Startup(Autostart),
    CacheDir(String),
    CacheLimit(u32),
    ProxyMode(ProxyMode),
    Host(String),
    Port(Option<u16>),
    Username(String),
    Icon(String),
    SaveOrder(crate::store::DestinationOrder),
    Channel(UpdateChannel),
    /// Remembers a place of live events, or forgets it.
    RecentPlace(gravify_model::concerts::Place, bool),
    Theme(crate::theme::Intent),
    BuiltIn(crate::builtin::Change),
    /// Shows a button of the player bar, or takes it out.
    BarButton(crate::BarButton, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Cache,
}

/// Separate from serializable settings and never included in diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);
impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingsTask {
    Restart,
    PickSource,
    PickStorage,
    PickIcon,
    /// A theme file, or one with the colors of Spicetify.
    PickTheme,
    /// The picture behind the panels.
    PickBackdrop,
    /// Writes a theme into a folder that is asked for.
    SaveTheme {
        name: String,
        text: String,
    },
    UseIcon(String),
    ReadStorage,
    Clear(Storage),
    ProxyPassword(Password),
    LoginMethods,
    NotificationPermissions,
    LookForUpdate,
    /// Puts the end of the log on the clipboard.
    CopyLog,
    /// Ends the program and starts the newer one, or opens the page where it can be found.
    Update,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub cache_mib: u64,
    pub directory: String,
}

/// How this copy becomes a newer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renewal {
    /// It loads the newer version and puts it in its own place.
    Itself,
    /// It says that there is a newer version. The user puts it in place.
    ByHand,
    /// It does not look. Whoever made this copy takes care of it.
    Elsewhere,
}

/// Platform features available in the current environment. Settings for unavailable
/// features are hidden instead of showing dead switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub close_to_tray: bool,
    pub hardware_acceleration: bool,
    pub renewal: Renewal,
    pub custom_icon: bool,
    pub miniplayer: bool,
    /// Moving covers.
    pub canvas: bool,
    /// A device for ourselves alone.
    pub exclusive_output: bool,
}

impl Capabilities {
    pub const WINDOWS: Self = Self {
        close_to_tray: true,
        hardware_acceleration: true,
        renewal: Renewal::Itself,
        custom_icon: true,
        miniplayer: true,
        canvas: true,
        exclusive_output: true,
    };
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            close_to_tray: !cfg!(target_os = "macos"),
            hardware_acceleration: cfg!(windows),
            renewal: Renewal::Itself,
            custom_icon: true,
            miniplayer: cfg!(windows),
            canvas: cfg!(windows),
            exclusive_output: cfg!(windows),
        }
    }
}

/// A sound output of this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub id: String,
    pub name: String,
    /// `false` when it is known but not plugged in.
    pub available: bool,
    /// The one the system uses for programs that choose none.
    pub usual: bool,
    pub link: Link,
    pub headphones: bool,
}

/// How a sound output is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Unknown,
    BuiltIn,
    Usb,
    Bluetooth,
    Virtual,
    Display,
}

/// What the device picker calls this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Here<'a> {
    ThisComputer,
    WiredConnection,
    /// The name of the output. "This computer" stands below it.
    Named(&'a str),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub outputs: Vec<Output>,
    pub sources: Vec<String>,
    pub usage: Option<Result<Usage, crate::Failure>>,
    pub explicit_locked: bool,
    /// How long a private session of this account lasts.
    pub private_session_seconds: Option<u64>,
    /// The account has said who may see the listening activity.
    pub activity_known: bool,
    /// The account may hear songs without loss, so the list of qualities has it.
    pub lossless: bool,
    pub video_locked: bool,
    pub notification_permission_needed: bool,
    pub custom_icon: gravify_model::ImageSet,
    pub active_proxy: ProxySettings,
    pub active_hardware: Option<bool>,
    pub active_directory: Option<String>,
    pub password_changed: bool,
    pub capabilities: Capabilities,
}

const LOGIN_METHODS: &str = "https://www.spotify.com/account/login-methods/";

fn unix_now() -> f64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0.0, |t| t.as_secs_f64())
}

pub fn nearest_zoom(value: u16) -> u16 {
    ((value.clamp(70, 130) + 5) / 10) * 10
}

/// Gains in dB as the official client has them, see `docs/spec/audio.md`.
pub const PRESETS: &[(&str, &str, [f32; 6])] = &[
    ("flat", "Flat", [0.; 6]),
    ("acoustic", "Acoustic", [4.9, 3.95, 2.15, 1.75, 3.5, 2.15]),
    ("bassBooster", "Bass booster", [4.25, 3.5, 1.25, 0., 0., 0.]),
    ("bassReducer", "Bass reducer", [-4.25, -3.5, -1.25, 0., 0., 0.]),
    ("classical", "Classical", [3.75, 3., -1.5, -1.5, 0., 3.75]),
    ("dance", "Dance", [6.55, 4.99, 1.92, 3.65, 5.15, 0.]),
    ("deep", "Deep", [3.55, 1.75, 2.85, 2.5, 1.45, -2.15]),
    ("electronic", "Electronic", [3.8, 1.2, -2.15, 2.25, 0.85, 4.8]),
    ("hiphop", "HipHop", [4.25, 1.5, -1., -1., 1.5, 3.]),
    ("jazz", "Jazz", [3., 1.5, -1.5, -1.5, 0., 3.75]),
    ("latin", "Latin", [3., 0., -1.5, -1.5, -1.5, 4.5]),
    ("loudness", "Loudness", [4., 0., -2., 0., -1., 1.]),
    ("lounge", "Lounge", [-1.5, -0.5, 4., 2.5, 0., 1.]),
    ("piano", "Piano", [2., 0., 3., 1.5, 3.5, 3.5]),
    ("pop", "Pop", [-1., 0., 4., 4., 2., -1.5]),
    ("rnb", "RnB", [6.92, 5.65, -2.19, -1.5, 2.32, 3.75]),
    ("rock", "Rock", [4., 3., -0.5, -1., 0.5, 4.5]),
    ("smallSpeakers", "Small speakers", [4.25, 3.5, 1.25, 0., -1.25, -4.25]),
    ("spokenWord", "Spoken word", [-0.47, 0., 3.46, 4.61, 4.84, 0.]),
    ("trebleBooster", "Treble booster", [0., 0., 0., 1.25, 2.5, 5.5]),
    ("trebleReducer", "Treble reducer", [0., 0., 0., -1.25, -2.5, -5.5]),
    ("vocalBooster", "Vocal booster", [-3., -3., 3.75, 3.75, 3., -1.5]),
];

impl Settings {
    /// English for a code that gravify does not have.
    pub fn language(&self) -> Language {
        self.language.as_deref().and_then(Language::of).unwrap_or_default()
    }

    /// Merge a preferences edit without rolling back independent host writes (window,
    /// playback, panels, and the last item stored in the extension map).
    pub fn update_preferences(&mut self, edited: &Self) {
        *self = Self {
            window: std::mem::take(&mut self.window),
            panels: std::mem::take(&mut self.panels),
            panel_extras: std::mem::take(&mut self.panel_extras),
            volume: self.volume,
            muted: self.muted,
            extra: std::mem::take(&mut self.extra),
            ..edited.clone()
        };
    }

    /// Removes state that belongs to the signed-out account while keeping this PC's preferences.
    pub fn clear_account_state(&mut self) -> bool {
        let mut changed = false;
        if self.private_session {
            self.private_session = false;
            changed = true;
        }
        if self.dismissed_following_banner {
            self.dismissed_following_banner = false;
            changed = true;
        }
        changed |= !std::mem::take(&mut self.recent_places).is_empty();
        changed |= self.extra.remove("last_played").is_some();
        changed |= self.extra.remove("recently_played").is_some();
        let mut library = crate::library::SavedLibrary::default();
        if self.compact_library {
            library.choose(Choice::Layout(Layout::Compact));
        }
        if *self.panels.library != library {
            self.panels.library = std::sync::Arc::new(library);
            changed = true;
        }
        if self.panels.jam_dismissed != [false, false] {
            self.panels.jam_dismissed = [false, false];
            changed = true;
        }
        if matches!(
            self.panels.right,
            Some(
                RightPanel::EditTransition
                    | RightPanel::AssistedCuration
                    | RightPanel::FriendActivity
                    | RightPanel::Puffin
            )
        ) {
            self.panels.right = None;
            changed = true;
        }
        changed
    }

    pub fn preset_taken(&self, name: &str) -> bool {
        let key = name.trim().to_lowercase();
        key == "custom"
            || PRESETS.iter().any(|(id, label, _)| id.to_lowercase() == key || label.to_lowercase() == key)
            || self.custom_presets.keys().any(|s| s.to_lowercase() == key)
    }

    /// Like the official client: one that ends by itself goes on after a restart, any other one does not.
    pub(crate) fn set_private_session(&mut self, on: bool, seconds: Option<u64>) {
        self.private_session = on;
        self.private_session_ends = seconds.filter(|_| on).map(|s| unix_now() as u64 + s);
    }

    /// At the start of the program: whether a private session was left on that is over by now.
    pub fn end_old_session(&mut self) -> bool {
        let over = self.private_session && self.private_session_left().is_none_or(|left| left <= 0.0);
        if over {
            self.set_private_session(false, None);
        }
        over
    }

    /// Seconds until the private session ends by itself.
    pub(crate) fn private_session_left(&self) -> Option<f64> {
        self.private_session_ends.filter(|_| self.private_session).map(|at| at as f64 - unix_now())
    }

    pub(crate) fn set_account(&mut self, setting: AccountSetting, to: bool) {
        *match setting {
            AccountSetting::Explicit => &mut self.allow_explicit,
            AccountSetting::Autoplay => &mut self.autoplay,
            AccountSetting::Activity => &mut self.publish_listening_activity,
            AccountSetting::Audience => &mut self.all_followers,
            AccountSetting::TopArtists => &mut self.publish_top_artists,
            AccountSetting::NewPlaylists => &mut self.new_playlists_public,
        } = to;
    }

    fn apply(&mut self, setting: Setting) -> bool {
        match setting {
            Setting::Switch(key, to) => {
                if key.read(self) == to {
                    return false;
                }
                key.write(self, to);
            }
            Setting::Language(value) => self.language = Some(value),
            Setting::Zoom(value) => self.zoom_percent = nearest_zoom(value),
            Setting::Output(value) => self.output_device = value,
            Setting::Streaming(value) => self.streaming_quality = value,
            Setting::Level(value) => self.volume_level = value,
            Setting::Everyone(all) if self.all_followers == all => return false,
            Setting::Everyone(all) => self.all_followers = all,
            Setting::FewerRepeats(on) => self.fewer_repeats = on,
            Setting::CrossfadeMs(ms) => self.crossfade_ms = ((ms.clamp(1000, 12000) + 500) / 1000) * 1000,
            Setting::Startup(value) => self.autostart = value,
            Setting::CacheLimit(mib) => self.cache_limit_mib = mib,
            Setting::CacheDir(value) => self.cache_dir = Some(value),
            Setting::ProxyMode(mode) => self.proxy.mode = mode,
            Setting::Host(host) => self.proxy.host = host,
            Setting::Port(port) => self.proxy.port = port,
            Setting::Username(user) => self.proxy.username = user,
            // [`App::set_preference`] has done it.
            Setting::Theme(_) => return false,
            Setting::BuiltIn(change) => {
                // Whoever turns an extension on wants to see it.
                let shown = match &change {
                    crate::builtin::Change::Turn(one, true) => crate::BarButton::of(*one),
                    _ => None,
                };
                let shown = shown.is_some_and(|button| button.show(self, true));
                let changed = self.built_in.change(change);
                if self.built_in.has(crate::builtin::BuiltIn::StageExtras) {
                    self.built_in.stage.begin(self.lyrics_words);
                }
                return changed || shown;
            }
            Setting::BarButton(button, on) => return button.show(self, on),
            Setting::Icon(icon) => self.app_icon = icon,
            Setting::SaveOrder(order) => self.save_order = order,
            Setting::Channel(channel) => self.update_channel = Some(channel),
            Setting::RecentPlace(place, on) => {
                if self.recent_places.iter().any(|known| known.id == place.id) == on {
                    return false;
                }
                if on {
                    self.recent_places.push(place);
                } else {
                    self.recent_places.retain(|known| known.id != place.id);
                }
            }
            Setting::Source(path, on) => {
                if path.is_empty() || self.local_file_sources.contains(&path) == on {
                    return false;
                }
                if on {
                    self.local_file_sources.push(path);
                } else {
                    self.local_file_sources.retain(|s| *s != path);
                }
            }
            Setting::Preset(name) => {
                let Some(bands) = PRESETS
                    .iter()
                    .find(|(id, _, _)| *id == name)
                    .map(|p| p.2)
                    .or_else(|| self.custom_presets.get(&name).copied())
                else {
                    return false;
                };
                self.equalizer_enabled = true;
                self.equalizer_bands = bands;
                self.equalizer_preset = name;
            }
            Setting::Band(i, gain) => {
                let Some(band) = self.equalizer_bands.get_mut(i) else {
                    return false;
                };
                if !gain.is_finite() {
                    return false;
                }
                *band = (gain.clamp(-12., 12.) * 10.).round() / 10.;
                self.equalizer_enabled = true;
                self.equalizer_preset = "custom".into();
            }
            Setting::SavePreset(name) => {
                let name = name.trim();
                if name.is_empty() || self.preset_taken(name) {
                    return false;
                }
                self.custom_presets.insert(name.into(), self.equalizer_bands);
                self.equalizer_preset = name.into();
            }
            Setting::DeletePreset => {
                if self.custom_presets.remove(&self.equalizer_preset).is_none() {
                    return false;
                }
                return self.apply(Setting::Preset("flat".into()));
            }
        }
        true
    }
}

impl App {
    pub fn can_clear(&self, storage: Storage) -> bool {
        let Some(Ok(usage)) = &self.settings_info.usage else {
            return false;
        };
        match storage {
            Storage::Cache => usage.cache_mib > 0,
        }
    }

    pub(crate) fn settings_task(&mut self, task: SettingsTask, out: &mut Vec<Effect>) {
        match task {
            SettingsTask::Clear(storage) => {
                if self.can_clear(storage) {
                    self.dialog = Some(crate::Dialog::ClearStorage(storage));
                }
                return;
            }
            SettingsTask::ProxyPassword(_) => self.settings_info.password_changed = true,
            // The official client signs in on the page as well. The web browser may ask for it.
            SettingsTask::LoginMethods => return out.push(Effect::OpenUrl(LOGIN_METHODS.into())),
            SettingsTask::UseIcon(_) => return,
            _ => {}
        }
        out.push(Effect::SettingsTask(task));
    }

    pub fn here(&self) -> Here<'_> {
        let there = || self.settings_info.outputs.iter().filter(|o| o.available);
        let chosen = there().find(|o| Some(&o.id) == self.settings.output_device.as_ref());
        let Some(o) = chosen.or_else(|| there().find(|o| o.usual)) else {
            return Here::ThisComputer;
        };
        match (o.link, o.headphones) {
            (Link::Bluetooth, _) => Here::Named(&o.name),
            (Link::Usb, _) | (Link::BuiltIn | Link::Unknown, true) => Here::WiredConnection,
            (_, true) => Here::Named(&o.name),
            _ => Here::ThisComputer,
        }
    }

    /// Whether the clips of Home and of the feed move. Otherwise their picture stands still and nothing is loaded.
    pub fn plays_clips(&self) -> bool {
        self.settings.other_videos && self.settings_info.capabilities.canvas
    }

    pub(crate) fn set_settings_info(&mut self, mut info: Info) {
        let mut known = std::collections::HashSet::new();
        info.sources.extend(self.settings.local_file_sources.iter().cloned());
        info.sources.retain(|s| known.insert(s.clone()));
        // The account said so.
        info.explicit_locked |= self.settings_info.explicit_locked;
        info.private_session_seconds = self.settings_info.private_session_seconds;
        info.activity_known = self.settings_info.activity_known;
        info.lossless = self.settings_info.lossless;
        // The window finds these out, not whoever sends the rest.
        info.capabilities = self.settings_info.capabilities;
        self.settings_info = info;
    }

    pub(crate) fn take_account_settings(&mut self, found: &AccountSettings, out: &mut Vec<Effect>) {
        self.settings_info.explicit_locked = found.explicit_locked;
        self.settings_info.private_session_seconds = found.private_session_seconds;
        self.settings_info.lossless = found.lossless;
        let values = [
            (AccountSetting::Explicit, Some(found.allow_explicit)),
            (AccountSetting::Autoplay, Some(found.autoplay)),
            (AccountSetting::Activity, Some(found.share_activity)),
            (AccountSetting::Audience, found.all_followers),
            (AccountSetting::TopArtists, Some(found.top_artists)),
            (AccountSetting::NewPlaylists, found.new_playlists_public),
        ];
        let before = self.settings.clone();
        for (setting, value) in values {
            if let Some(value) = value {
                self.settings.set_account(setting, value);
            }
        }
        if self.settings.private_session && self.settings.private_session_ends.is_none() {
            if let Some(seconds) = found.private_session_seconds {
                self.settings.set_private_session(true, Some(seconds));
            }
        }
        // The first time also without a change: the engine waits for it.
        let known = found.all_followers.is_some();
        if std::mem::replace(&mut self.settings_info.activity_known, known) != known || self.settings != before {
            out.push(Effect::SaveSettings);
        }
    }

    /// Whether friends may be told what is heard here. Not before the account has said so.
    pub fn shares_activity(&self) -> bool {
        self.settings_info.activity_known && self.settings.publish_listening_activity && self.settings.all_followers
    }

    pub fn restore_settings(&mut self, mut settings: Settings) {
        self.settings_info.sources = settings.local_file_sources.clone();
        self.settings_info.active_directory = settings.cache_dir.clone();
        self.settings_info.active_proxy = settings.proxy.clone();
        self.settings_info.active_hardware = Some(settings.hardware_acceleration);
        self.settings_info.password_changed = false;
        settings.equalizer_bands =
            settings.equalizer_bands.map(|g| if g.is_finite() { g.clamp(-12., 12.) } else { 0. });
        settings.crossfade_ms = match settings.crossfade_ms {
            // Older versions began at 0 s, where nothing overlaps.
            0 => FADE_MS,
            ms => ms.min(12000),
        };
        // The list had "Low" once, which was the same as "Normal".
        if settings.streaming_quality == AudioQuality::Low {
            settings.streaming_quality = AudioQuality::Normal;
        }
        settings.appearance.tidy();
        if settings.appearance.draft.is_some() {
            // The program ended in the editor, so it goes on there.
            self.look.draft.clone_from(&settings.appearance.draft);
            self.go(crate::Route::Themes.into());
        }
        settings.end_old_session();
        self.open_now_playing = settings.open_now_playing_on_play;
        self.show_canvas = settings.canvas;
        if settings.compact_library {
            std::sync::Arc::make_mut(&mut self.panels.library).choose(Choice::Layout(Layout::Compact));
        }
        self.panels.set_strip(settings.closed_panel_strip);
        self.settings = settings;
        self.use_theme();
    }

    pub(crate) fn set_preference(&mut self, setting: Setting, out: &mut Vec<Effect>) {
        use Setting::Switch as Toggle;
        let setting = match setting {
            Setting::Theme(intent) => {
                if self.change_theme(intent) {
                    out.push(Effect::SaveSettings);
                }
                return;
            }
            setting => setting,
        };
        let key = match &setting {
            Toggle(flag, _) => Control::Toggle(*flag),
            Setting::Level(_) => Control::Level,
            Setting::Everyone(_) => Control::Audience,
            Setting::Band(..) | Setting::Preset(_) | Setting::SavePreset(_) | Setting::DeletePreset => {
                Control::Equalizer
            }
            Setting::CrossfadeMs(_) => Control::Fade,
            Setting::Streaming(_) => Control::Streaming,
            _ => Control::Other,
        };
        if key.disabled(self).is_some() {
            return;
        }
        if let Setting::Source(path, true) = &setting {
            if !path.is_empty() && !self.settings_info.sources.contains(path) {
                self.settings_info.sources.push(path.clone());
            }
        }
        let folders = matches!(setting, Setting::Source(..) | Toggle(Switch::LocalFiles, _));
        let icon = matches!(setting, Setting::Icon(_));
        let language = matches!(setting, Setting::Language(_));
        let save = matches!(setting, Setting::SavePreset(_));
        let asked = self.settings.asks_for_lyrics();
        if !self.settings.apply(setting) {
            return;
        }
        if self.settings.asks_for_lyrics() != asked {
            // The next answer may come from the other source.
            self.store.lyrics.outdate_all();
        }
        if folders {
            self.store.collections.outdate(&crate::feeds::Collection::Local);
        }
        if language {
            // The service sends some of the words.
            self.store.outdate_all();
        }
        if matches!(key, Control::Toggle(Switch::Private)) {
            let seconds = self.settings_info.private_session_seconds;
            self.settings.set_private_session(self.settings.private_session, seconds);
        }
        let s = &self.settings;
        match key {
            Control::Toggle(Switch::Compact) => {
                let layout = if s.compact_library { Layout::Compact } else { Layout::List };
                std::sync::Arc::make_mut(&mut self.panels.library).choose(Choice::Layout(layout));
            }
            Control::Toggle(Switch::NowPlaying) => self.open_now_playing = s.open_now_playing_on_play,
            Control::Toggle(Switch::Strip) => self.panels.set_strip(s.closed_panel_strip),
            Control::Toggle(Switch::Canvas) => self.show_canvas = s.canvas,
            Control::Toggle(Switch::Friends) => {
                self.panels.with_right(|r| {
                    if s.show_friend_activity && r.open() != Some(RightPanel::FriendActivity) {
                        r.button(RightPanel::FriendActivity, false);
                    } else if !s.show_friend_activity && r.open() == Some(RightPanel::FriendActivity) {
                        r.close();
                    }
                });
            }
            _ => {}
        }
        if save {
            self.dialog = None;
        }
        if icon {
            out.push(Effect::SettingsTask(SettingsTask::UseIcon(s.app_icon.clone())));
        }
        self.settings.panels = self.panels.save();
        out.push(Effect::SaveSettings);
        // These belong to the account, not to this computer.
        let s = &self.settings;
        let change = match key {
            Control::Toggle(Switch::Follows) => {
                Change::ProfilePrivacy { follows: Some(s.show_follows), playlists: None }
            }
            Control::Toggle(Switch::Playlists) => {
                Change::ProfilePrivacy { follows: None, playlists: Some(s.playlists_on_profile) }
            }
            Control::Toggle(Switch::Explicit) => Change::Account(AccountSetting::Explicit, s.allow_explicit),
            Control::Toggle(Switch::Autoplay) => Change::Account(AccountSetting::Autoplay, s.autoplay),
            Control::Toggle(Switch::Activity) => {
                Change::Account(AccountSetting::Activity, s.publish_listening_activity)
            }
            Control::Audience => Change::Account(AccountSetting::Audience, s.all_followers),
            Control::Toggle(Switch::RecentArtists) => {
                Change::Account(AccountSetting::TopArtists, s.publish_top_artists)
            }
            Control::Toggle(Switch::NewPlaylists) => {
                Change::Account(AccountSetting::NewPlaylists, s.new_playlists_public)
            }
            _ => return,
        };
        if self.may_fetch() {
            self.start(change, out);
        }
    }
}
