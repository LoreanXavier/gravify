use super::{App, AudioQuality, Renewal, Storage, Switch};
use Switch::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Toggle(Switch),
    Login,
    Language,
    Zoom,
    Output,
    Streaming,
    Level,
    Equalizer,
    Sources,
    Import,
    Audience,
    Apps,
    Privacy,
    Shuffle,
    Fade,
    Startup,
    Usage(Storage),
    Location,
    CacheLimit,
    Proxy,
    Icon,
    Themes,
    Extensions,
    BarButtons,
    Patreon,
    Version,
    Channel,
    Log,
    Other,
}
use Control::*;

pub struct Section {
    pub title: &'static str,
    pub rows: &'static [Row],
}
pub struct Row {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub control: Control,
}

pub const EXPLICIT_OFF_SENTENCE: &str =
    "When off, explicit music and podcasts are skipped, and explicit audiobooks (where available) are hidden.";
/// The row of the updates where the program is not replaced by itself.
pub const TOLD_TITLE: &str = "Check for updates automatically";
pub const TOLD_SENTENCE: &str =
    "gravify tells you when there is a newer version. This copy can't replace itself, so you download it and put it in place.";
/// The connection with the others in a Jam, in the settings and where the panel of the Jam asks for it. Everybody has to
/// read here who sees their IP address.
pub const TOGETHER_TITLE: &str = "Share key, tempo and local files in a Jam";
pub const TOGETHER_SENTENCE: &str = "Guests who use gravify hear the songs in the host's key and tempo, and the host's local files too. For this gravify connects them directly with the host. The host and these guests can see each other's IP address, and so can anybody who has the link of the Jam. Servers of the company n0 and computers in the BitTorrent network, which help to connect, see it too. What is sent is encrypted, also when it goes through n0. You can turn this off at any time.";
/// What is said of it at first. The title says what it is for, and who the others are is one click away.
pub const TOGETHER_SHORT: &str = "Others can see your IP address.";
pub const EXPLICIT_LOCKED_TITLE: &str = "Explicit content can't be played on this Family account";

impl Row {
    /// `found` tells whether a text has what is looked for, in English or in the language of the page.
    pub fn matches(&self, found: impl Fn(&'static str) -> bool) -> bool {
        found(self.title)
            // The graph with the presets and the folders belong to the row above them.
            || self.control == Equalizer && found("Equalizer")
            || self.control == Sources && found("Local audio files")
            || found(self.description)
            || self.id.rsplit('.').next().is_some_and(&found)
            || self.control == Toggle(Updates) && (found(TOLD_TITLE) || found(TOLD_SENTENCE))
            || self.control == Toggle(Explicit) && (found(EXPLICIT_OFF_SENTENCE) || found(EXPLICIT_LOCKED_TITLE))
    }
    pub fn target(&self, value: &str) -> bool {
        matches!(
            (self.control, value),
            (Toggle(Crossfade), "crossfade")
                | (Toggle(Activity), "publish_listening_activity")
                | (Output, "output_device_selection")
                | (Streaming, "audio_quality_streaming" | "audio_quality_streaming_remote")
        )
    }
}

impl Control {
    pub fn visible(self, app: &App) -> bool {
        let s = &app.settings;
        let c = app.settings_info.capabilities;
        match self {
            Toggle(Exclusive) => c.exclusive_output && s.output_device.is_some(),
            Toggle(ForceVolume) => c.exclusive_output && s.output_device.is_some() && s.exclusive_mode,
            Toggle(Canvas | OtherVideos) => c.canvas,
            Sources => s.show_local_files,
            Toggle(Tray) => c.close_to_tray,
            Toggle(Hardware) => c.hardware_acceleration,
            Toggle(Updates) | Channel => c.renewal != Renewal::Elsewhere,
            Icon => c.custom_icon,
            _ => true,
        }
    }

    pub fn disabled(self, app: &App) -> Option<&'static str> {
        let s = &app.settings;
        let info = &app.settings_info;
        let remote = app.player.devices.iter().any(|d| d.active && !d.local);
        Some(match self {
            Toggle(Activity) if s.private_session => {
                "Turn off Private session to change how you share your listening activity."
            }
            Audience if s.private_session && !s.publish_listening_activity => {
                "Turn off Private session and turn on Listening activity to choose who can view your activity."
            }
            Audience if s.private_session => "Turn off Private session to choose who can view your activity.",
            Toggle(RecentArtists) if s.private_session => {
                "Turn off Private session to show recently played artists on your profile."
            }
            Audience if !s.publish_listening_activity => {
                "Turn on Listening activity to choose who can view your activity."
            }
            Toggle(WordByWord) if app.has(crate::builtin::BuiltIn::StageExtras) => {
                "“Lyrics and full screen extras” chooses the source of the lyrics while it is on."
            }
            Toggle(Explicit) if info.explicit_locked => "Your plan manager has turned off explicit content.",
            Toggle(Canvas | OtherVideos) if info.video_locked => "Your plan manager controls this setting.",
            Level if !s.normalize_volume => "Turn on Volume normalization to change your volume level.",
            Toggle(AutoQuality) if s.streaming_quality == AudioQuality::Automatic && !remote => {
                "Automatic streaming quality always adjusts."
            }
            Fade if !s.crossfade_enabled => "Turn on Crossfade to change the duration.",
            Toggle(AutoQuality | Normalize | Mono | Automix | Autoplay | Eq) | Streaming | Level | Equalizer
                if remote =>
            {
                "This setting is unavailable on the current device."
            }
            Usage(storage) if !app.can_clear(storage) => "Nothing to remove",
            _ => return None,
        })
    }
}

macro_rules! section{
    ($title:literal,$(($id:literal,$name:expr,$body:expr,$control:expr)),+ $(,)?)=>{
        Section{title:$title,rows:&[$(Row{id:$id,title:$name,description:$body,control:$control}),+]}
    }
}

/// V2 on Windows, in desktop order. Conditional controls stay with their parent.
pub const SECTIONS:&[Section]=&[
    section!("Account",
        ("login-methods","Login methods","Manage how you log in to Spotify.",Login)),
    section!("Display preferences",
        ("desktop.settings.selectLanguage","App language","",Language),
        ("zoom","Zoom level","Adjust the size of text and elements.",Zoom),
        ("gravify.reduce-motion","Reduce motion","Pages, menus and covers change without moving, and clips do not play.",Toggle(Calm)),
        ("settings.library.compact-mode","Compact library","Use a compact library layout.",Toggle(Compact)),
        ("settings.npv","Now playing view","Show the now playing view when you click play.",Toggle(NowPlaying)),
        ("settings.trackNotifications","Notification on song change","Show a desktop notification when the track changes.",Toggle(Notifications)),
        ("settings.systemMediaControlsEnabled","Media overlay","Show what's playing in a desktop overlay when using your keyboard's media controls.",Toggle(Overlay)),
        ("settings.showFriendActivity","See what your friends are playing","",Toggle(Friends)),
        ("settings.context-menu-shortcuts","Enable keyboard shortcuts in context menus","",Toggle(Shortcuts))),
    section!("Audio output",
        ("desktop.settings.outputDevice","Device","",Output),
        ("desktop.settings.exclusiveMode","Enable exclusive mode","Give gravify exclusive access to your audio device for bit-perfect playback.",Toggle(Exclusive)),
        ("desktop.settings.forceVolume","Set gravify to maximum volume","Keeps the gravify volume at maximum to control the volume on an external device.",Toggle(ForceVolume))),
    section!("Audio quality",
        ("desktop.settings.streamingQuality","Streaming quality","Quality changes on next track",Streaming),
        ("desktop.settings.automatic-downgrade","Auto-adjust quality","Recommended setting: On",Toggle(AutoQuality))),
    section!("Volume controls",
        ("desktop.settings.normalize","Volume normalisation","Set the same volume level across everything you play.",Toggle(Normalize)),
        ("desktop.settings.loudnessEnvironment","Volume level","Choose a volume level to suit your environment. Loud may reduce audio quality.",Level),
        ("settings.equalizer","Equalizer","",Toggle(Eq)),
        ("desktop.equalizer.preset","Presets","",Equalizer)),
    section!("Library preferences",
        ("settings.showLocalFiles","Local audio files","Show local audio files in library.",Toggle(LocalFiles)),
        ("local-sources","Show songs from","Add a source",Sources),
        ("import-music","Import","",Import)),
    section!("Content preferences",
        ("desktop.settings.explicitContentFilter","Allow explicit content","Explicit content (labeled with the {0} tag) is playable.",Toggle(Explicit))),
    section!("Video and Canvas",
        ("settings.videos-and-canvas.canvas","Canvas","Short, looping visuals when tracks are playing.",Toggle(Canvas)),
        ("settings.videos-and-canvas.all-other-videos","Other videos","Clips that play on Home when you point at a card or watch the feed.",Toggle(OtherVideos))),
    section!("Profile visibility",
        ("desktop.settings.publishTopArtists","Recently played artists","Let others see artists you’ve recently listened to on your profile.",Toggle(RecentArtists)),
        ("desktop.settings.showFollows","Followers and following","Let others see who follows you and who you follow on your profile.",Toggle(Follows)),
        ("desktop.settings.newPlaylistsPublic","Default playlist visibility","New playlists you create will be visible on your profile by default.",Toggle(NewPlaylists)),
        ("desktop.settings.playlistsOnProfile","Playlists","Let others see the playlists you’ve added to your profile.",Toggle(Playlists)),
        ("account-privacy","Account privacy","",Privacy)),
    section!("Listening visibility",
        ("desktop.settings.privateSession","Private session","Temporarily hides your listening activity everywhere, and ends after 6 hours.",Toggle(Private)),
        ("desktop.settings.shareListeningActivityInChats","Listening activity","People on Spotify can see the music you’re playing, stats on how your tastes compare and ask to Jam.",Toggle(Activity)),
        ("desktop.settings.whoCanViewActivity","Who can view your activity","",Audience),
        ("connected-apps","Connected apps","Manage third-party apps with access to your listening data.",Apps)),
    section!("Listening controls",
        ("global.settings.autoplayInfo","Autoplay","Similar content will play when what you're listening to ends.",Toggle(Autoplay)),
        ("desktop.settings.monoDownmixer","Mono audio","Left and right speakers play the same audio.",Toggle(Mono)),
        ("shuffle-mode-dropdown","Shuffle","Pick your preferred Shuffle style.",Shuffle),
        ("desktop.settings.smartShuffle","Include Smart Shuffle in play modes","Turning this off will remove the Smart Shuffle option. You’ll still be able to use other play modes, such as “Play in order” or “Shuffle”.",Toggle(SmartShuffle))),
    section!("Track transitions",
        ("desktop.settings.gapless","Gapless playback","Removes any gaps or pauses that may occur in between tracks.",Toggle(Gapless)),
        ("desktop.settings.automixInfo","Automix","Allow seamless transitions between songs on certain playlists.",Toggle(Automix)),
        ("desktop.settings.crossfadeTracks","Crossfade","Adjust the length of fading and overlap in between tracks.",Toggle(Crossfade)),
        ("audioCrossfadeMs","Crossfade duration","",Fade)),
    section!("Startup and window behaviour",
        ("desktop.settings.autostart","Open gravify automatically after you log into the computer","",Startup),
        ("desktop.settings.closeShouldMinimize","Close button should minimize the gravify window","",Toggle(Tray)),
        ("gravify.open-links","Open spotify: links with gravify","Links on web pages and in other apps open here.",Toggle(Links))),
    section!("Compatibility",
        ("desktop.settings.enableHardwareAcceleration","Hardware acceleration","Use your computer’s graphics processor for smoother visuals. If you experience display issues, try turning this off.",Toggle(Hardware))),
    section!("Storage",
        ("desktop.settings.cache","Cache:","Temporary files that gravify stores for a faster experience on slow networks.",Usage(Storage::Cache)),
        ("desktop.settings.offline-storage","Cache location","Change location",Location),
        ("gravify.cache-limit","Cache size","Songs may take this much, pictures up to 256 MB more. What was not used for the longest time goes first.",CacheLimit)),
    section!("Proxy settings",
        ("network.proxy.mode","Proxy type","Host Port Username Password",Proxy)),
    section!("gravify",
        ("gravify.icon","App icon","gravify, Spotify or your own file",Icon),
        ("gravify.themes","Themes","Colors, shapes and backgrounds, with a picture of each",Themes),
        ("gravify.extensions","Extensions","Skip rules, keyboard shortcuts, the time left in the queue and more",Extensions),
        ("gravify.bar-buttons","Buttons in the player bar","A right click on the bar opens the same list.",BarButtons),
        ("gravify.closed-panel-strip","Strip at the right edge","It opens the Now playing view. Without it, the player bar has a button for that.",Toggle(Strip)),
        ("gravify.lyrics-classic","Classic lyrics","Show lyrics the way the official client does",Toggle(ClassicLyrics)),
        ("gravify.loudness-line","Progress line shows how loud the song is","Loud parts are thicker, in themes that have it, such as gravify",Toggle(LoudnessLine)),
        ("gravify.dancing","Large Grave in the player","He nods to the music beside the song, in themes that have him, such as gravify. The small one in lists stays.",Toggle(Dancing)),
        ("gravify.lyrics-words","Word by word","Ask LRCLIB for lyrics with word times. It receives the title, artist, album and length of your songs.",Toggle(WordByWord)),
        ("gravify.lyrics-latin","Lyrics in Latin letters","Shown below the line, where Spotify has them",Toggle(LatinLyrics)),
        ("gravify.jam-together",TOGETHER_TITLE,TOGETHER_SENTENCE,Toggle(JamTogether)),
        ("gravify.version","Version","Check for updates",Version),
        ("gravify.channel","Update channel","Nightly gets every change first and can have more faults.",Channel),
        ("gravify.updates","Update automatically","Checks at every start and once per hour.",Toggle(Updates)),
        ("gravify.log","Log for error reports","What gravify did and what went wrong, without names, songs or sign-in data. Paste it where you report the fault.",Log),
        ("gravify.patreon","Support gravify","",Patreon)),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Capabilities;

    #[test]
    fn rows_about_this_program_call_it_gravify() {
        let of_the_service =
            ["login-methods", "desktop.settings.shareListeningActivityInChats", "gravify.icon", "gravify.lyrics-latin"];
        let rows = SECTIONS.iter().flat_map(|s| s.rows);
        let named: Vec<_> =
            rows.filter(|r| r.title.contains("Spotify") || r.description.contains("Spotify")).map(|r| r.id).collect();
        assert_eq!(named, of_the_service);
    }

    #[test]
    fn unavailable_platform_capabilities_hide_their_settings() {
        let mut app = App::new(1200, &Default::default());
        (app.settings.output_device, app.settings.exclusive_mode) = (Some("usb".into()), true);
        let rows = [Tray, Hardware, Updates, Exclusive, ForceVolume, Canvas, OtherVideos].map(Toggle);
        app.settings_info.capabilities = Capabilities {
            close_to_tray: false,
            hardware_acceleration: false,
            renewal: Renewal::Elsewhere,
            custom_icon: false,
            miniplayer: false,
            canvas: false,
            exclusive_output: false,
        };
        assert!(rows.iter().chain([&Icon]).all(|row| !row.visible(&app)));
        app.settings_info.capabilities = Capabilities::WINDOWS;
        assert!(rows.iter().chain([&Icon]).all(|row| row.visible(&app)));
    }

    #[test]
    fn explicit_content_row_matches_both_sentences_and_locked_title() {
        let row = SECTIONS
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|r| r.control == Control::Toggle(Switch::Explicit))
            .expect("explicit content row");
        for query in ["allow explicit", "playable", "podcasts are skipped", "audiobooks", "family account"] {
            assert!(
                row.matches(|text| text.to_lowercase().contains(query)),
                "expected explicit row to match {query:?}"
            );
        }
    }
}
