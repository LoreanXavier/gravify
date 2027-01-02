//! Platform-independent helpers shared by the Linux and macOS native hosts (and unit-tested on all platforms).

#![allow(dead_code)]

use gravify_model::jam::Invite;
use gravify_model::{Image, ImageSet, PlaylistItemContent, Uri};
use gravify_runtime::Autostart;
use gravify_state::jam::Intent;
use gravify_state::player::Playing;
use gravify_state::{Action, App, Change, Command, PlayingKind, Query, Repeat, Shuffle};
use image::imageops::FilterType;
use image::RgbaImage;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const PRODUCT: &str = "gravify";
pub const COVER: u32 = 300;
const LONGEST_URI: usize = 4096;
const JUMP_MS: u64 = 1500;
const LARGEST_ICON_FILE: u64 = 32 << 20;
const PREVIEW_SIZE: u32 = 128;

pub const GRAVIFY_PNG: &[u8] = include_bytes!("../../../../assets/icon/gravify.png");
pub const SPOTIFY_ICO: &[u8] = include_bytes!("../../../../assets/icon/spotify/spotify.ico");
pub const TRAY_DARK_ICO: &[u8] = include_bytes!("../../../../assets/icon/tray-dark.ico");

/// Parsed command-line startup flags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    pub uri: Option<Uri>,
    pub minimized: bool,
    pub maximized: bool,
    pub autostart: bool,
    pub updated: bool,
    pub apart: Option<String>,
}

impl Start {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut start = Self::default();
        for arg in args {
            let (name, value) = arg.split_once('=').unwrap_or((&arg, ""));
            match name {
                "--uri" => start.uri = page(value).or(start.uri),
                "--protocol-uri" => start.uri = link(value).or(start.uri),
                "--minimized" => start.minimized = true,
                "--maximized" => start.maximized = true,
                "--autostart" => start.autostart = true,
                "--updated" => start.updated = true,
                "--mu" => start.apart = tag(value).or(start.apart),
                other if other.starts_with("spotify:") => {
                    start.uri = link(other).or(start.uri);
                }
                _ => {}
            }
        }
        start
    }
}

fn tag(value: &str) -> Option<String> {
    let clean = value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (clean && !value.is_empty() && value.len() <= 64).then(|| value.to_string())
}

pub fn page(text: &str) -> Option<Uri> {
    let text = text.trim();
    if text.len() > LONGEST_URI || text.chars().any(char::is_control) {
        return None;
    }
    Uri::parse(text.split(['?', '#']).next()?).ok()
}

pub fn link(text: &str) -> Option<Uri> {
    let rest = text.strip_prefix("spotify:")?;
    // Only `spotify://kind/name` has slashes: an id with one would lead to another address of the service.
    let slashes = rest.starts_with('/');
    let allowed = |c: char| c.is_ascii_alphanumeric() || ":%-_.~?=&#+@".contains(c) || slashes && c == '/';
    page(rest.chars().all(allowed).then_some(text)?)
}

/// What another program hands over while this one runs: a link as above, or the address of a page on the web.
pub fn handed(text: &str) -> Option<Uri> {
    let text = text.trim();
    if text.starts_with("spotify:") {
        link(text)
    } else {
        page(text)
    }
}

/// Runs in the lab never collide with the installed program or with each other.
pub fn apart(start: &Start, lab: Option<&Path>) -> Option<String> {
    let lab = lab.map(|p| {
        let name = p.to_string_lossy().to_lowercase();
        format!("Lab{:08x}", name.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)))
    });
    match (lab, &start.apart) {
        (Some(lab), Some(mu)) => Some(format!("{lab}_{mu}")),
        (lab, mu) => lab.or(mu.clone()),
    }
}

/// What happens after the main window closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum After {
    #[default]
    Nothing,
    Restart,
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    HardwareOff,
    HardwareOn,
    Reset,
}

impl Question {
    pub fn hardware(on: bool) -> Self {
        if on {
            Self::HardwareOff
        } else {
            Self::HardwareOn
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::HardwareOff => {
                "Are you sure you want to disable hardware acceleration? This will restart the app."
            }
            Self::HardwareOn => "Are you sure you want to enable hardware acceleration? This will restart the app.",
            Self::Reset => {
                "Are you sure you want to reset app data? This will reset the app to its original state and restart it. \
                 You will be logged out and need to log in again."
            }
        }
    }
}

/// What an address from outside leads to. An invitation to a Jam waits until the account is known.
pub fn opens(uri: &Uri, account: bool) -> Action {
    match Invite::parse(uri.as_str()) {
        Some(_) if !account => Action::Want(Query::Account),
        Some(invite) => Action::Jam(Intent::Open(invite)),
        None => Action::Open(uri.clone()),
    }
}

/// Player state snapshot published to MPRIS / Now Playing / notifications.
#[derive(Clone, Debug)]
pub struct Now {
    pub playing: Option<std::sync::Arc<Playing>>,
    pub is_playing: bool,
    pub here: bool,
    pub can: Can,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub liked: Option<bool>,
    pub duration_ms: u64,
    pub volume: f64,
    position_ms: u64,
    at: Instant,
    speed: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Can {
    pub play: bool,
    pub pause: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
    pub shuffle: bool,
}

impl Now {
    pub fn nothing() -> Self {
        Self {
            playing: None,
            is_playing: false,
            here: true,
            can: Can::default(),
            shuffle: false,
            repeat: Repeat::Off,
            liked: None,
            duration_ms: 0,
            volume: 1.0,
            position_ms: 0,
            at: Instant::now(),
            speed: 0.0,
        }
    }

    pub fn of(app: &App, time: f64) -> Self {
        let p = &app.player;
        let volume = f64::from(p.volume.get().unwrap_or(1.0).clamp(0.0, 1.0));
        let Some(playing) = p.playing.clone() else {
            return Self { here: p.plays_here(), volume, ..Self::nothing() };
        };
        let is_playing = p.is_playing.get();
        let liked = if playing.kind == PlayingKind::Ad { None } else { app.store.saved.get(playing.item.uri()) };
        Self {
            is_playing,
            here: p.plays_here(),
            can: Can {
                play: p.allowed.resume,
                pause: p.allowed.pause,
                previous: p.can_go_back(),
                next: p.allowed.next,
                seek: p.allowed.seek && p.duration_ms > 0,
                shuffle: p.allowed.shuffle,
            },
            shuffle: p.shuffle.get() != Shuffle::Off,
            repeat: p.repeat.get(),
            liked,
            duration_ms: p.duration_ms,
            volume,
            position_ms: p.position_ms(time),
            at: Instant::now(),
            speed: if is_playing && !p.is_buffering { p.speed.get() } else { 0.0 },
            playing: Some(playing),
        }
    }

    pub fn position_ms(&self, at: Instant) -> u64 {
        let passed = at.saturating_duration_since(self.at).as_secs_f64() * 1000.0 * f64::from(self.speed);
        (self.position_ms + passed as u64).min(self.duration_ms)
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn same_item(&self, o: &Self) -> bool {
        match (&self.playing, &o.playing) {
            (Some(a), Some(b)) => {
                std::sync::Arc::ptr_eq(a, b) || (a.uid == b.uid && a.item == b.item && a.kind == b.kind)
            }
            (None, None) => true,
            _ => false,
        }
    }

    pub fn follows(&self, old: &Self) -> bool {
        self.same_item(old)
            && (self.is_playing, self.here, self.can, self.shuffle) == (old.is_playing, old.here, old.can, old.shuffle)
            && (self.repeat, self.liked, self.duration_ms) == (old.repeat, old.liked, old.duration_ms)
            && self.speed == old.speed
            && (self.volume - old.volume).abs() < 0.005
            && self.position_ms.abs_diff(old.position_ms(self.at)) < JUMP_MS
    }

    pub fn title(&self) -> &str {
        match self.playing.as_ref().map(|p| &p.item) {
            Some(PlaylistItemContent::Track(t)) => &t.name,
            Some(PlaylistItemContent::Episode(e)) => &e.name,
            None => "",
        }
    }

    pub fn artist(&self) -> String {
        match self.playing.as_ref().map(|p| &p.item) {
            Some(PlaylistItemContent::Track(t)) => t.artist_names(),
            Some(PlaylistItemContent::Episode(e)) if e.show_name.is_empty() => e.publisher.to_string(),
            Some(PlaylistItemContent::Episode(e)) => e.show_name.to_string(),
            None => String::new(),
        }
    }

    pub fn album(&self) -> &str {
        match self.playing.as_ref().map(|p| &p.item) {
            Some(PlaylistItemContent::Track(t)) => t.album.as_ref().map_or("", |a| &a.name),
            _ => "",
        }
    }

    pub fn cover(&self, px: u32) -> Option<&str> {
        match &self.playing.as_ref()?.item {
            PlaylistItemContent::Track(t) => t.images.pick(px),
            PlaylistItemContent::Episode(e) => e.images.pick(px),
        }
    }

    pub fn window_title(&self) -> String {
        let (artist, title) = (self.artist(), self.title());
        match (artist.as_str(), title) {
            (_, "") => PRODUCT.into(),
            _ if !self.is_playing || self.is_ad() => PRODUCT.into(),
            ("", title) => title.into(),
            (artist, title) => format!("{artist} - {title}"),
        }
    }

    pub fn is_ad(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.kind == PlayingKind::Ad)
    }

    pub fn uri(&self) -> Option<&Uri> {
        Some(self.playing.as_ref()?.item.uri())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    Forward,
    Rewind,
    Like,
}

impl Press {
    pub fn action(self, app: &App) -> Option<Action> {
        const STEP_MS: i64 = 10_000;
        let p = &app.player;
        let playing = p.is_playing.get();
        match self {
            Self::Play => (!playing).then_some(Action::TogglePlay),
            Self::Pause | Self::Stop => playing.then_some(Action::TogglePlay),
            Self::PlayPause => Some(Action::TogglePlay),
            Self::Next => p.allowed.next.then_some(Action::Player(Command::Next)),
            Self::Previous => p.can_go_back().then_some(Action::Player(Command::Previous)),
            Self::Forward => Some(Action::SeekBy(STEP_MS)),
            Self::Rewind => Some(Action::SeekBy(-STEP_MS)),
            Self::Like => {
                let now = Now::of(app, 0.0);
                let (uri, liked) = (now.uri()?.clone(), now.liked?);
                Some(Action::Do(Change::Save { uris: [uri].into(), to: !liked }))
            }
        }
    }
}

/// Built-in or user-chosen app icon.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Icon {
    #[default]
    Gravify,
    Spotify,
    File(PathBuf),
}

impl From<&str> for Icon {
    fn from(text: &str) -> Self {
        match text {
            "" | "gravify" => Self::Gravify,
            "spotify" => Self::Spotify,
            path => Self::File(path.into()),
        }
    }
}

impl fmt::Display for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gravify => f.write_str("gravify"),
            Self::Spotify => f.write_str("spotify"),
            Self::File(path) => write!(f, "{}", path.display()),
        }
    }
}

impl Icon {
    pub fn load_rgba(&self) -> Result<RgbaImage, String> {
        match self {
            Self::Gravify => image::load_from_memory(GRAVIFY_PNG).map(|i| i.to_rgba8()).map_err(|e| e.to_string()),
            Self::Spotify => image::load_from_memory(SPOTIFY_ICO).map(|i| i.to_rgba8()).map_err(|e| e.to_string()),
            Self::File(path) => {
                let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
                if size > LARGEST_ICON_FILE {
                    return Err("The file is too large for an icon".into());
                }
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                image::load_from_memory(&bytes).map(|i| i.to_rgba8()).map_err(|e| e.to_string())
            }
        }
    }

    pub fn preview(&self) -> Result<ImageSet, String> {
        let rgba = self.load_rgba()?;
        let small = image::imageops::resize(&rgba, PREVIEW_SIZE, PREVIEW_SIZE, FilterType::Lanczos3);
        let url = crate::cover::data_url(small.into()).ok_or("The preview could not be written")?;
        Ok(ImageSet::from_vec(vec![Image::new(url, Some(PREVIEW_SIZE), Some(PREVIEW_SIZE))]))
    }

    pub fn png_bytes(&self, size: u32) -> Result<Vec<u8>, String> {
        let rgba = self.load_rgba()?;
        let resized = image::imageops::resize(&rgba, size, size, FilterType::Lanczos3);
        let mut out = Vec::new();
        resized.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        Ok(out)
    }
}

/// The words of a menu without the letter that Windows underlines: "E&xit", and "終了(&X)" where no letter fits.
#[cfg_attr(windows, allow(dead_code))]
pub fn without_key(text: &str) -> String {
    match text.split_once("(&") {
        Some((before, after)) => before.trim_end().to_owned() + after.split_once(')').map_or("", |(_, rest)| rest),
        None => text.replace('&', ""),
    }
}

/// Converts RGBA pixels into network-byte-order ARGB32 bytes required by StatusNotifierItem `IconPixmap`.
pub fn rgba_to_argb_be(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
    }
    out
}

/// Escapes an executable path for a Freedesktop `.desktop` `Exec=` field.
pub fn desktop_exec_escape(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for ch in path.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Builds the `.desktop` entry for Linux autostart (`$XDG_CONFIG_HOME/autostart/gravify.desktop`).
pub fn desktop_entry_autostart(exe: &str, mode: Autostart) -> Option<String> {
    let flags = match mode {
        Autostart::Off => return None,
        Autostart::Normal => "--autostart",
        Autostart::Minimized => "--autostart --minimized",
    };
    let exec = desktop_exec_escape(exe);
    Some(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=gravify\n\
         Comment=Native Spotify desktop client\n\
         Exec={exec} {flags}\n\
         Icon=gravify\n\
         Terminal=false\n\
         Categories=Audio;Music;Player;AudioVideo;\n\
         StartupWMClass=gravify\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

/// Builds the `.desktop` entry for registering `spotify:` links on Linux (`$XDG_DATA_HOME/applications/gravify.desktop`).
pub fn desktop_entry_handler(exe: &str, icon: &str) -> String {
    let exec = desktop_exec_escape(exe);
    // Without the file the entry does not count, and the links go to another program.
    let try_exec = exe.replace('\\', "\\\\");
    let icon = if icon.is_empty() { "gravify" } else { icon };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=gravify\n\
         Comment=Native Spotify desktop client\n\
         TryExec={try_exec}\n\
         Exec={exec} --protocol-uri=%u\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Audio;Music;Player;AudioVideo;\n\
         MimeType=x-scheme-handler/spotify;\n\
         StartupWMClass=gravify\n"
    )
}

/// The AppImage this program runs from, and not one that only started it: its variables are handed on to every program
/// that it starts.
pub fn own_image(exe: &Path) -> Option<PathBuf> {
    let path = |name| std::env::var_os(name).map(PathBuf::from).filter(|_| cfg!(target_os = "linux"));
    image_of(exe, path("APPIMAGE")?, &path("APPDIR")?)
}

fn image_of(exe: &Path, image: PathBuf, folder: &Path) -> Option<PathBuf> {
    let inside = exe.canonicalize().ok()?.starts_with(folder.canonicalize().ok()?);
    (inside && image.is_file()).then_some(image)
}

/// Who opens `spotify:` links when the setting is switched on or off.
#[derive(Debug, PartialEq)]
pub enum Handler {
    /// gravify, and this one is written down before.
    Ours {
        before: Option<String>,
    },
    Theirs(String),
    /// Nobody asked for another one, or it is another one already.
    Stays,
}

/// `now` opens them at the moment, `before` did when gravify took them.
pub fn handler(on: bool, ours: &str, now: Option<String>, before: Option<String>) -> Handler {
    let is_ours = now.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(ours));
    match (on, before) {
        (true, _) => Handler::Ours { before: now.filter(|_| !is_ours) },
        (false, Some(before)) if is_ours => Handler::Theirs(before),
        (false, _) => Handler::Stays,
    }
}

/// Updates `x-scheme-handler/spotify` inside an XDG `mimeapps.list` file content.
pub fn update_mimeapps_list(existing: &str, enable: bool) -> String {
    const HEADER: &str = "[Default Applications]";
    const KEY: &str = "x-scheme-handler/spotify=";
    const ENTRY: &str = "x-scheme-handler/spotify=gravify.desktop";

    let mut out = Vec::new();
    let mut in_section = false;
    let mut saw_section = false;
    let mut wrote_key = false;

    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section && enable && !wrote_key {
                out.push(ENTRY.to_string());
                wrote_key = true;
            }
            in_section = trimmed == HEADER;
            if in_section {
                saw_section = true;
            }
            out.push(line.to_string());
            continue;
        }
        if in_section && trimmed.starts_with(KEY) {
            if enable {
                if !wrote_key {
                    out.push(ENTRY.to_string());
                    wrote_key = true;
                }
            } else if trimmed != ENTRY {
                out.push(line.to_string());
            }
            continue;
        }
        out.push(line.to_string());
    }

    if in_section && enable && !wrote_key {
        out.push(ENTRY.to_string());
    }
    if enable && !saw_section {
        if !out.is_empty() && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
        }
        out.push(HEADER.to_string());
        out.push(ENTRY.to_string());
    }
    let mut result = out.join("\n");
    if !result.is_empty() {
        result.push('\n');
    }
    result
}

/// XML-escapes text for a macOS LaunchAgent `.plist`.
pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a macOS user LaunchAgent plist (`~/Library/LaunchAgents/com.loreanxavier.gravify.plist`).
pub fn launch_agent_plist(exe: &str, mode: Autostart) -> Option<String> {
    let mut args = vec![exe, "--autostart"];
    match mode {
        Autostart::Off => return None,
        Autostart::Normal => {}
        Autostart::Minimized => args.push("--minimized"),
    }
    let mut items = String::new();
    for arg in args {
        items.push_str("        <string>");
        items.push_str(&xml_escape(arg));
        items.push_str("</string>\n");
    }
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
             <key>Label</key>\n\
             <string>com.loreanxavier.gravify</string>\n\
             <key>ProgramArguments</key>\n\
             <array>\n\
         {items}\
             </array>\n\
             <key>RunAtLoad</key>\n\
             <true/>\n\
         </dict>\n\
         </plist>\n"
    ))
}

/// Decodes a `file://` URI returned by XDG Desktop Portal FileChooser into a local path.
pub fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let bytes = path_part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(OsString::from_vec(out)))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(out).ok().map(PathBuf::from)
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_parses_flags_and_positional_spotify_uri() {
        let s = Start::parse(["--autostart".into(), "--minimized".into(), "spotify:track:abc?si=1".into()]);
        assert!(s.autostart && s.minimized);
        assert_eq!(s.uri, Some(Uri::track("abc")));
        let bad = Start::parse(["https://evil.example/track/1".into(), "--mu=../escape".into()]);
        assert_eq!(bad.uri, None);
        assert_eq!(bad.apart, None);
    }

    #[test]
    fn a_link_has_slashes_only_in_place_of_colons() {
        assert_eq!(link("spotify://user/somebody"), Some(Uri::user("somebody")));
        assert_eq!(link("spotify:playlist:a/../../b"), None);
        assert_eq!(handed("spotify:playlist:a/../../b"), None);
        assert_eq!(handed(" spotify:user:somebody"), Some(Uri::user("somebody")));
        assert_eq!(handed("https://open.spotify.com/user/somebody?si=x"), Some(Uri::user("somebody")));
    }

    #[test]
    fn desktop_entries_and_mimeapps_update_cleanly() {
        assert_eq!(desktop_entry_autostart("/usr/bin/gravify", Autostart::Off), None);
        let min = desktop_entry_autostart("/opt/My $App/gravify", Autostart::Minimized).unwrap();
        assert!(min.contains("Exec=\"/opt/My \\$App/gravify\" --autostart --minimized"));
        let handler = desktop_entry_handler("/usr/bin/gravify", "gravify");
        assert!(handler.contains("MimeType=x-scheme-handler/spotify;"));
        assert!(handler.contains("--protocol-uri=%u"));
        assert!(handler.contains("\nTryExec=/usr/bin/gravify\n"));

        let added = update_mimeapps_list("[Default Applications]\ntext/plain=gedit.desktop\n", true);
        assert!(added.contains("x-scheme-handler/spotify=gravify.desktop"));
        assert!(added.contains("text/plain=gedit.desktop"));
        let removed = update_mimeapps_list(&added, false);
        assert!(!removed.contains("gravify.desktop"));
        assert!(removed.contains("text/plain=gedit.desktop"));
    }

    #[test]
    fn links_go_back_to_the_program_that_had_them() {
        let some = |s: &str| Some(s.to_owned());
        let set = |on, now: Option<&str>, before| handler(on, "gravify", now.map(str::to_owned), before);
        assert_eq!(set(true, Some("spotify"), None), Handler::Ours { before: some("spotify") });
        // gravify itself is nobody to give them back to. What was written down stays.
        assert_eq!(set(true, Some("Gravify"), some("spotify")), Handler::Ours { before: None });
        assert_eq!(set(true, None, None), Handler::Ours { before: None });
        assert_eq!(set(false, Some("gravify"), some("spotify")), Handler::Theirs("spotify".into()));
        assert_eq!(set(false, Some("another"), some("spotify")), Handler::Stays);
        assert_eq!(set(false, Some("gravify"), None), Handler::Stays);
    }

    #[test]
    fn an_image_that_only_started_gravify_is_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let (image, inside, installed) = (file("A.AppImage"), file("mount/usr/bin/gravify"), file("bin/gravify"));
        let mount = dir.path().join("mount");
        assert_eq!(image_of(&inside, image.clone(), &mount), Some(image.clone()));
        assert_eq!(image_of(&installed, image, &mount), None);
        assert_eq!(image_of(&inside, dir.path().join("gone.AppImage"), &mount), None);
    }

    #[test]
    fn launch_agent_plist_escapes_xml_and_respects_mode() {
        assert_eq!(launch_agent_plist("/Applications/gravify.app/Contents/MacOS/gravify", Autostart::Off), None);
        let plist = launch_agent_plist("/Users/a&b/gravify", Autostart::Minimized).unwrap();
        assert!(plist.contains("<string>/Users/a&amp;b/gravify</string>"));
        assert!(plist.contains("<string>--minimized</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
    }

    #[test]
    fn decode_file_uri_handles_percent_encoding() {
        assert_eq!(
            decode_file_uri("file:///home/user/My%20Music/Zo%C3%AB.png"),
            Some(PathBuf::from("/home/user/My Music/Zoë.png"))
        );
        assert_eq!(decode_file_uri("file://localhost/tmp/a.png"), Some(PathBuf::from("/tmp/a.png")));
        assert_eq!(decode_file_uri("https://example.com/a.png"), None);
    }

    #[test]
    fn the_letter_that_windows_underlines_is_no_part_of_a_word() {
        for (text, shown) in
            [("E&xit", "Exit"), ("終了(&X)", "終了"), ("表示 (&S)...", "表示..."), ("Ayarlar", "Ayarlar")]
        {
            assert_eq!(without_key(text), shown);
        }
    }

    #[test]
    fn rgba_to_argb_swaps_channel_order() {
        assert_eq!(rgba_to_argb_be(&[10, 20, 30, 255]), vec![255, 10, 20, 30]);
    }
}
