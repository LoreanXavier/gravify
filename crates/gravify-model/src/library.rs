//! Library v3 items, filters, sort orders, and query parameters.

use crate::media::{ImageSet, RgbColor};
use crate::music::ReleaseKind;
use crate::paging::PageCursor;
use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryItemKind {
    LikedSongs,
    YourEpisodes,
    Playlist,
    Album,
    Artist,
    Show,
    Audiobook,
    Episode,
    Folder,
    #[default]
    Other,
}

/// Single entry in the account library (`libraryV3`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryItem {
    pub uri: Uri,
    pub kind: LibraryItemKind,
    pub name: Arc<str>,
    pub subtitle: Arc<str>,
    /// The user name of the owner of a playlist, where the service sends it.
    #[serde(default)]
    pub owner: Arc<str>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub pinned: bool,
    #[serde(default)]
    pub folder_depth: u32,
    pub count: Option<u64>,
    pub added_at: Option<Arc<str>>,
    pub played_at: Option<Arc<str>>,
    pub year: Option<u32>,
    /// Album release type (`Album`, `Single`, `EP`, `Compilation`) when known.
    #[serde(default)]
    pub release_kind: Option<ReleaseKind>,
    /// The service named the place and could not say what is there. It has not gone away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
}

/// Filter chips accepted by Spotify's `libraryV3` query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryFilter {
    Playlists,
    Artists,
    Albums,
    PodcastsAndShows,
    Audiobooks,
    Events,
    Authors,
    Downloaded,
    BySpotify,
    ByYou,
}

impl LibraryFilter {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Playlists => "Playlists",
            Self::Artists => "Artists",
            Self::Albums => "Albums",
            Self::PodcastsAndShows => "Podcasts & Shows",
            Self::Audiobooks => "Audiobooks",
            Self::Events => "Events",
            Self::Authors => "Authors",
            Self::Downloaded => "Downloaded",
            Self::BySpotify => "By Spotify",
            Self::ByYou => "By you",
        }
    }
}

/// Sort orders accepted by Spotify's `libraryV3` query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibrarySortOrder {
    #[default]
    Recents,
    RecentlyAdded,
    Alphabetical,
    Creator,
    Custom,
}

impl LibrarySortOrder {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Recents => "Recents",
            Self::RecentlyAdded => "Recently Added",
            Self::Alphabetical => "Alphabetical",
            Self::Creator => "Creator",
            Self::Custom => "Custom Order",
        }
    }
}

/// Parameters for querying `libraryV3`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryQuery {
    pub filters: Vec<LibraryFilter>,
    pub order: Option<LibrarySortOrder>,
    pub text_filter: Option<String>,
    pub folder_uri: Option<Uri>,
    pub flatten: bool,
    pub expanded_folders: Vec<Uri>,
    pub cursor: PageCursor,
}

impl Default for LibraryQuery {
    fn default() -> Self {
        Self {
            filters: Vec::new(),
            order: None,
            text_filter: None,
            folder_uri: None,
            flatten: false,
            expanded_folders: Vec::new(),
            cursor: PageCursor::first(100),
        }
    }
}

/// One page of `libraryV3` items.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPage {
    pub items: Vec<LibraryItem>,
    pub total_count: u64,
    pub available_filters: Vec<Arc<str>>,
    pub next_cursor: Option<PageCursor>,
}
