//! Spotify URI parsing, classification, and cheap cloning (`Arc<str>`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// Canonical URI for Liked Songs in Spotify's client model.
pub const LIKED_SONGS_URI: &str = "spotify:collection:tracks";

/// Canonical URI for Your Episodes in Spotify's client model.
pub const YOUR_EPISODES_URI: &str = "spotify:collection:your-episodes";

/// The songs in the folders of the settings. Only this PC knows them.
pub const LOCAL_FILES_URI: &str = "spotify:collection:local-files";

/// Classification of a Spotify URI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UriKind {
    Track,
    Album,
    Artist,
    Playlist,
    Show,
    Episode,
    Audiobook,
    Chapter,
    User,
    Folder,
    Collection,
    Genre,
    Section,
    Author,
    Station,
    List,
    Local,
    #[default]
    Other,
}

impl UriKind {
    /// The round button beside it saves it, and opens the sheet of playlists once it is saved.
    pub fn can_be_curated(self) -> bool {
        matches!(self, Self::Track | Self::Local | Self::Episode)
    }

    /// Belongs into Liked Songs. A song that lies on a PC does too.
    pub fn is_song(self) -> bool {
        matches!(self, Self::Track | Self::Local)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Playlist => "playlist",
            Self::Show => "show",
            Self::Episode => "episode",
            Self::Audiobook => "audiobook",
            Self::Chapter => "chapter",
            Self::User => "user",
            Self::Folder => "folder",
            Self::Collection => "collection",
            Self::Genre => "genre",
            Self::Section => "section",
            Self::Author => "author",
            Self::Station => "station",
            Self::List => "list",
            Self::Local => "local",
            Self::Other => "other",
        }
    }
}

/// Error returned when parsing a malformed Spotify URI or open.spotify.com URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UriError {
    pub input: String,
    pub reason: &'static str,
}

impl fmt::Display for UriError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid Spotify URI ({}): {}", self.reason, self.input)
    }
}

impl std::error::Error for UriError {}

/// A validated, cheaply cloneable Spotify URI (`Arc<str>` + pre-classified [`UriKind`]).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uri {
    raw: Arc<str>,
    kind: UriKind,
}

/// The version of the official client that requests and links name.
pub const DESKTOP_VERSION: &str = "1.3.14.3042";
/// Where something can be reported. The server sends this address with the settings of the account; it is the same for
/// everybody.
const REPORT_PAGE: &str = "https://support.spotify.com/abuse/";

impl Uri {
    /// The page to report it on. Audiobooks are reported as shows.
    pub fn report_page(&self) -> String {
        let uri = if self.kind() == UriKind::Audiobook { Self::show(self.id()) } else { self.clone() };
        let mut page = format!("{REPORT_PAGE}?uri=");
        for b in uri.as_str().bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                page.push(b.into());
            } else {
                page.push_str(&format!("%{b:02X}"));
            }
        }
        page + "&platform=desktop&version=" + DESKTOP_VERSION
    }

    /// Parses either a `spotify:...` URI or an `https://open.spotify.com/...` URL.
    pub fn parse(input: &str) -> Result<Self, UriError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(UriError { input: input.to_string(), reason: "empty string" });
        }
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            return Self::from_web_url(trimmed);
        }
        if !trimmed.starts_with("spotify:") {
            return Err(UriError { input: input.to_string(), reason: "missing 'spotify:' prefix" });
        }
        let rest = &trimmed["spotify:".len()..];
        if rest.starts_with('/') {
            // `spotify://user/name`, as other programs turn a link to the web player into one to the app.
            let path = rest.trim_start_matches('/');
            return Self::from_path(input, path.strip_prefix("open.spotify.com/").unwrap_or(path));
        }
        if rest.is_empty() || !rest.contains(':') {
            return Err(UriError { input: input.to_string(), reason: "missing resource identifier" });
        }
        let kind = classify_uri(trimmed);
        Ok(Self { raw: Arc::from(trimmed), kind })
    }

    /// Wraps a URI string from an API response without failing on unusual Spotify internal URIs.
    /// Returns `None` only if empty.
    pub fn from_api(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        let kind = classify_uri(trimmed);
        Some(Self { raw: Arc::from(trimmed), kind })
    }

    fn from_web_url(url: &str) -> Result<Self, UriError> {
        let without_scheme = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
        let Some((host, path_and_query)) = without_scheme.split_once('/') else {
            return Err(UriError { input: url.to_string(), reason: "missing path in URL" });
        };
        if !host.eq_ignore_ascii_case("open.spotify.com") && !host.eq_ignore_ascii_case("play.spotify.com") {
            return Err(UriError { input: url.to_string(), reason: "unsupported Spotify web host" });
        }
        Self::from_path(url, path_and_query)
    }

    fn from_path(input: &str, path_and_query: &str) -> Result<Self, UriError> {
        let path = path_and_query.split(['?', '#']).next().unwrap_or("");
        let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if parts.first().is_some_and(|s| s.starts_with("intl-")) {
            parts.remove(0);
        }
        match parts.as_slice() {
            ["user", username, "playlist", id] => Self::parse(&format!("spotify:playlist:{id}"))
                .or_else(|_| Self::parse(&format!("spotify:user:{username}:playlist:{id}"))),
            ["user", username] => Self::parse(&format!("spotify:user:{username}")),
            [kind, id] if !id.is_empty() => Self::parse(&format!("spotify:{kind}:{id}")),
            _ => Err(UriError { input: input.to_string(), reason: "unrecognized open.spotify.com path" }),
        }
    }

    pub fn track(id: &str) -> Self {
        Self::new_typed(UriKind::Track, "track", id)
    }

    pub fn prerelease(id: &str) -> Self {
        Self::new_typed(UriKind::Other, "prerelease", id)
    }

    pub fn album(id: &str) -> Self {
        Self::new_typed(UriKind::Album, "album", id)
    }

    pub fn artist(id: &str) -> Self {
        Self::new_typed(UriKind::Artist, "artist", id)
    }

    pub fn playlist(id: &str) -> Self {
        Self::new_typed(UriKind::Playlist, "playlist", id)
    }

    pub fn show(id: &str) -> Self {
        Self::new_typed(UriKind::Show, "show", id)
    }

    pub fn episode(id: &str) -> Self {
        Self::new_typed(UriKind::Episode, "episode", id)
    }

    pub fn audiobook(id: &str) -> Self {
        Self::new_typed(UriKind::Audiobook, "audiobook", id)
    }

    pub fn user(username: &str) -> Self {
        Self::new_typed(UriKind::User, "user", username)
    }

    pub fn folder(username: &str, hash: &str) -> Self {
        Self { raw: Arc::from(format!("spotify:user:{username}:folder:{hash}")), kind: UriKind::Folder }
    }

    pub fn your_episodes() -> Self {
        Self { raw: Arc::from(YOUR_EPISODES_URI), kind: UriKind::Collection }
    }

    pub fn liked_songs() -> Self {
        Self { raw: Arc::from(LIKED_SONGS_URI), kind: UriKind::Collection }
    }

    fn new_typed(kind: UriKind, prefix: &str, id: &str) -> Self {
        let bare = id.strip_prefix(&format!("spotify:{prefix}:")).unwrap_or(id);
        Self { raw: Arc::from(format!("spotify:{prefix}:{bare}")), kind }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    #[inline]
    pub fn as_arc(&self) -> &Arc<str> {
        &self.raw
    }

    #[inline]
    pub fn kind(&self) -> UriKind {
        self.kind
    }

    /// Returns the trailing identifier segment (e.g., `<id>` for `spotify:track:<id>`,
    /// `<id>` for `spotify:user:<u>:playlist:<id>`, or `<hash>` for folders).
    pub fn id(&self) -> &str {
        let s = self.as_str();
        if let Some((_, rest)) = s.rsplit_once(':') {
            rest
        } else {
            s
        }
    }

    /// Normalizes legacy `spotify:user:<user>:playlist:<id>` to `spotify:playlist:<id>`.
    pub fn canonical_playlist(&self) -> Self {
        if self.kind == UriKind::Playlist {
            Self::playlist(self.id())
        } else {
            self.clone()
        }
    }

    /// Returns the folder hash if this URI is a folder (`spotify:user:<user>:folder:<hash>`).
    pub fn folder_hash(&self) -> Option<&str> {
        self.as_str().rsplit_once(":folder:").map(|(_, hash)| hash).filter(|h| !h.is_empty())
    }

    pub fn is_liked_songs(&self) -> bool {
        matches!(self.as_str(), LIKED_SONGS_URI | "spotify:user:@:collection" | "spotify:collection")
            || self.as_str().ends_with(":collection")
    }

    pub fn is_your_episodes(&self) -> bool {
        self.as_str() == YOUR_EPISODES_URI || self.as_str().ends_with(":collection:your-episodes")
    }

    pub fn is_local_files(&self) -> bool {
        self.as_str() == LOCAL_FILES_URI
    }

    pub fn is_playable_item(&self) -> bool {
        matches!(self.kind, UriKind::Track | UriKind::Episode | UriKind::Chapter | UriKind::Local)
    }
}

fn classify_uri(s: &str) -> UriKind {
    let Some(rest) = s.strip_prefix("spotify:") else {
        return UriKind::Other;
    };
    let mut parts = rest.split(':');
    let first = parts.next().unwrap_or("");
    match first {
        "track" => UriKind::Track,
        "album" => UriKind::Album,
        "artist" => UriKind::Artist,
        "playlist" => UriKind::Playlist,
        "show" => UriKind::Show,
        "episode" => UriKind::Episode,
        "audiobook" => UriKind::Audiobook,
        "chapter" => UriKind::Chapter,
        "collection" => UriKind::Collection,
        "genre" => UriKind::Genre,
        "section" => UriKind::Section,
        "author" => UriKind::Author,
        "station" => UriKind::Station,
        "list" => UriKind::List,
        "local" => UriKind::Local,
        "start-group" | "end-group" => UriKind::Folder,
        "user" => {
            let _username = parts.next();
            match parts.next() {
                None => UriKind::User,
                Some("playlist") => UriKind::Playlist,
                Some("folder") => UriKind::Folder,
                Some("collection") => UriKind::Collection,
                _ => UriKind::Other,
            }
        }
        _ => UriKind::Other,
    }
}

impl Default for Uri {
    fn default() -> Self {
        Self { raw: Arc::from(""), kind: UriKind::Other }
    }
}

impl fmt::Debug for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Uri({:?}, {:?})", self.kind, self.as_str())
    }
}

impl fmt::Display for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for Uri {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for Uri {
    type Err = UriError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Uri {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Uri {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        if s.is_empty() {
            return Ok(Self::default());
        }
        Ok(Self { kind: classify_uri(&s), raw: Arc::from(s) })
    }
}
