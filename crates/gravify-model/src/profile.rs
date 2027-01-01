//! User profiles, account summary, and personal top content.

use crate::browse::EntityCard;
use crate::media::{ImageSet, RgbColor};
use crate::music::Track;
use crate::paging::Page;
use crate::playlist::PlaylistSummary;
use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Signed-in account profile and plan attributes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProfile {
    pub uri: Uri,
    pub username: Arc<str>,
    pub display_name: Arc<str>,
    pub account_id: Option<Arc<str>>,
    pub product: Option<Arc<str>>,
    pub country: Option<Arc<str>>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
}

/// Person or artist entry in a profile's followers, following, or recent artists list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePerson {
    pub uri: Uri,
    pub name: Arc<str>,
    pub is_artist: bool,
    pub images: ImageSet,
}

/// Public or own user profile page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub uri: Uri,
    pub username: Arc<str>,
    pub display_name: Arc<str>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub followers_count: u64,
    pub following_count: u64,
    pub is_following: bool,
    pub is_verified: bool,
    pub is_current_user: bool,
    pub allow_follows: bool,
    pub show_follows: bool,
    pub pronouns: Arc<str>,
    pub location: Arc<str>,
    pub bio: Arc<str>,
    pub public_playlists: Page<PlaylistSummary>,
    pub followers: Page<ProfilePerson>,
    pub following: Page<ProfilePerson>,
    pub recent_artists: Vec<ProfilePerson>,
    pub top_artists: Page<EntityCard>,
    pub top_tracks: Page<Track>,
}

/// Time window for `userTopContent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeRange {
    #[default]
    ShortTerm,
    MediumTerm,
    LongTerm,
}

impl TimeRange {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::ShortTerm => "SHORT_TERM",
            Self::MediumTerm => "MEDIUM_TERM",
            Self::LongTerm => "LONG_TERM",
        }
    }
}

/// Result of querying a user's top artists and/or tracks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopContent {
    pub artists: Page<EntityCard>,
    pub tracks: Page<Track>,
}

/// Account privacy settings returned by `POST /profile-privacy/v2/read-settings`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePrivacySettings {
    pub allow_follows: bool,
    pub show_follows: bool,
    pub show_published_playlists: bool,
}

/// Settings that live with the account, as the official client reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountSettings {
    pub allow_explicit: bool,
    /// The manager of the plan has turned explicit content off.
    pub explicit_locked: bool,
    pub autoplay: bool,
    pub share_activity: bool,
    /// Whether all followers see it. `None` when the server does not say.
    pub all_followers: Option<bool>,
    pub top_artists: bool,
    /// `None` when the server does not say.
    pub new_playlists_public: Option<bool>,
    /// How long a private session lasts. `None` is until the program closes.
    pub private_session_seconds: Option<u64>,
    /// Whether the account may start a Jam, or only join one.
    pub jam: crate::jam::Tier,
    /// The account may hear songs without loss.
    pub lossless: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccountSetting {
    Explicit,
    Autoplay,
    Activity,
    /// Whether all followers see the activity.
    Audience,
    TopArtists,
    NewPlaylists,
}
