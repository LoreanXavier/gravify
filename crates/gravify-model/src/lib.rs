//! Domain types shared across gravify. Contains no I/O and no third-party engine types.

pub mod auto_mix;
pub mod browse;
pub mod concerts;
pub mod jam;
pub mod key_tempo;
pub mod library;
pub mod local;
pub mod lyrics;
pub mod media;
pub mod mixing;
pub mod music;
pub mod news;
pub mod paging;
pub mod playlist;
pub mod podcast;
pub mod profile;
pub mod search;
pub mod shuffle;
pub mod uri;

pub use auto_mix::{auto_mix, Side};
pub use browse::{
    BrowseCategory, BrowsePage, BrowseSection, EntityCard, FeedBaselineEntry, FeedPreviewItem, HomeChip, HomeHeader,
    HomePage, HomeSection,
};
pub use concerts::{EventCard, When};
pub use library::{LibraryFilter, LibraryItem, LibraryItemKind, LibraryPage, LibraryQuery, LibrarySortOrder};
pub use local::LocalSongs;
pub use lyrics::{LyricLine, LyricSyllable, Lyrics, LyricsAlternative, LyricsColors, LyricsSyncType};
pub use media::{
    picture_address, DynamicColorRgba, DynamicColorSet, DynamicColorTheme, DynamicColors, EntityVisualIdentity,
    ExtractedColor, HeaderColors, Image, ImageSet, RgbColor,
};
pub use mixing::{
    camelot_compatible, EqStyle, FilterFxStyle, FxEffectStyle, KeyNotation, LoopingStyle, MixAction, MusicalKey,
    NotMixableReason, PlaylistItemMix, PlaylistLens, PlaylistMix, ThreeBandWaveform, TrackAudioInfo,
    TransitionCurvePoint, TransitionKind, TransitionOverlap, TransitionPreset, TransitionPresetData, TransitionRecipe,
    VolumeStyle,
};
pub use music::{
    Album, AlbumMerch, AlbumPage, AlbumRef, AlbumSummary, Artist, ArtistCity, ArtistDetails, ArtistDiscographyOverview,
    ArtistExternalLink, ArtistFact, ArtistFactKind, ArtistRef, ArtistSaved, ArtistShelfKind, Concert,
    CreditContributor, CreditGroup, DiscographyKind, DiscographyOrder, MerchItem, OnTour, ReleaseDate, ReleaseKind,
    Track, TrackCredits, TrackMetadata, TrackSupplementalSections, WatchFeedArtist, WatchFeedHashtag, WatchFeedItem,
    WatchFeedPage,
};
pub use news::{NewsContent, NewsItem, NewsKind};
pub use paging::{LoadState, Page, PageCursor};
pub use playlist::{
    Folder, PermissionGrant, PermissionLevel, Playlist, PlaylistItem, PlaylistItemContent, PlaylistMember,
    PlaylistMetadataUpdate, PlaylistPosition, PlaylistSummary, RootlistItem, RootlistPosition,
};
pub use podcast::{Audiobook, ComingBook, Episode, Show, ShowRating, TextLink, TopicTag};
pub use profile::{
    AccountProfile, AccountSetting, AccountSettings, Profile, ProfilePerson, ProfilePrivacySettings, TimeRange,
    TopContent,
};
pub use search::{RecentSearchItem, SearchResults, SearchSection, SearchSuggestions, SearchTab, SearchTopResult};
pub use shuffle::ListShuffle;
pub use uri::{Uri, UriError, UriKind, DESKTOP_VERSION, LIKED_SONGS_URI, YOUR_EPISODES_URI};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn uri_parses_all_supported_kinds_and_urls() {
        let cases = [
            ("spotify:track:4cOdK2wGLETKBW3PvgPWqT", UriKind::Track, "4cOdK2wGLETKBW3PvgPWqT"),
            ("spotify:album:1DFixLWuPkv3KT3TnV35m3", UriKind::Album, "1DFixLWuPkv3KT3TnV35m3"),
            ("spotify:artist:0OdUWJ0sBjDrqHygGUXeCF", UriKind::Artist, "0OdUWJ0sBjDrqHygGUXeCF"),
            ("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M", UriKind::Playlist, "37i9dQZF1DXcBWIGoYBM5M"),
            ("spotify:user:alice:playlist:abc123", UriKind::Playlist, "abc123"),
            ("spotify:user:alice:folder:deadbeef01", UriKind::Folder, "deadbeef01"),
            ("spotify:user:alice", UriKind::User, "alice"),
            ("spotify:user:@:collection", UriKind::Collection, "collection"),
            ("spotify:show:5CfCWKI5pZ28U0uOzXkDHe", UriKind::Show, "5CfCWKI5pZ28U0uOzXkDHe"),
            ("spotify:episode:512ojhOuo1ktJprKbVcKyQ", UriKind::Episode, "512ojhOuo1ktJprKbVcKyQ"),
            ("spotify:audiobook:7iHfbu1YPACw6oZPAFJtqe", UriKind::Audiobook, "7iHfbu1YPACw6oZPAFJtqe"),
            ("spotify:chapter:0D5wENdkdwbqlrHoaJ9g29", UriKind::Chapter, "0D5wENdkdwbqlrHoaJ9g29"),
            ("spotify:genre:0JQ5DAqbMKFEC4WFtoNRpw", UriKind::Genre, "0JQ5DAqbMKFEC4WFtoNRpw"),
            ("spotify:section:0JQ5DAnM3wGh0gz1MXnu3C", UriKind::Section, "0JQ5DAnM3wGh0gz1MXnu3C"),
        ];
        for (input, kind, id) in cases {
            let uri = Uri::parse(input).expect(input);
            assert_eq!(uri.kind(), kind, "kind for {input}");
            assert_eq!(uri.id(), id, "id for {input}");
            assert_eq!(uri.as_str(), input);
        }

        let from_url = Uri::parse("https://open.spotify.com/intl-tr/track/abc123?si=xyz").unwrap();
        assert_eq!(from_url.kind(), UriKind::Track);
        assert_eq!(from_url.as_str(), "spotify:track:abc123");

        let legacy = Uri::parse("spotify:user:alice:playlist:p999").unwrap();
        assert_eq!(legacy.canonical_playlist().as_str(), "spotify:playlist:p999");

        let folder = Uri::folder("alice", "1234abcd");
        assert_eq!(folder.kind(), UriKind::Folder);
        assert_eq!(folder.folder_hash(), Some("1234abcd"));

        assert!(Uri::parse("").is_err());
        assert!(Uri::parse("not-a-uri").is_err());
        assert!(Uri::parse("https://example.com/track/1").is_err());
    }

    #[test]
    fn image_set_picks_smallest_covering_variant() {
        let images = ImageSet::from_vec(vec![
            Image::new("https://img/64", Some(64), Some(64)),
            Image::new("https://img/300", Some(300), Some(300)),
            Image::new("https://img/640", Some(640), Some(640)),
        ]);
        assert_eq!(images.pick(48), Some("https://img/64"));
        assert_eq!(images.pick(200), Some("https://img/300"));
        assert_eq!(images.pick(300), Some("https://img/300"));
        assert_eq!(images.pick(1000), Some("https://img/640"));
        assert_eq!(images.largest(), Some("https://img/640"));
    }

    #[test]
    fn a_picture_named_by_a_uri_has_an_address() {
        let of = |raw: &str| ImageSet::named(raw, Some(640)).sources.first().map(|i| (i.url.to_string(), i.width));
        assert_eq!(of("spotify:image:ab"), Some(("https://i.scdn.co/image/ab".into(), Some(640))));
        assert_eq!(of("spotify:mosaic:aa:bb:cc:dd"), Some(("https://mosaic.scdn.co/300/aabbccdd".into(), Some(300))));
        assert_eq!(of("https://img/1"), Some(("https://img/1".into(), Some(640))));
        assert_eq!(of(""), None);
    }

    #[test]
    fn rgb_color_parses_short_and_long_hex() {
        assert_eq!(RgbColor::from_hex("#1db954"), Some(RgbColor::new(0x1d, 0xb9, 0x54)));
        assert_eq!(RgbColor::from_hex("0f8"), Some(RgbColor::new(0x00, 0xff, 0x88)));
        assert_eq!(RgbColor::from_hex("#123456").unwrap().to_hex(), "#123456");
        assert_eq!(RgbColor::from_hex("xyz"), None);
        assert_eq!(RgbColor::from_hex("#12345"), None);
    }

    #[test]
    fn track_clone_shares_arc_allocations() {
        let track = Track {
            uri: Uri::track("t1"),
            name: Arc::from("Song"),
            artists: Arc::from([ArtistRef { uri: Uri::artist("a1"), name: Arc::from("Artist A") }]),
            ..Default::default()
        };
        let cloned = track.clone();
        assert!(Arc::ptr_eq(track.uri.as_arc(), cloned.uri.as_arc()));
        assert!(Arc::ptr_eq(&track.name, &cloned.name));
        assert!(Arc::ptr_eq(&track.artists, &cloned.artists));
        assert_eq!(track.artist_names(), "Artist A");
    }

    #[test]
    fn load_state_transitions_and_mapping() {
        let s: LoadState<u32> = LoadState::Refreshing(7);
        assert!(s.is_loading());
        assert_eq!(s.data(), Some(&7));
        let mapped = s.map(|v| v * 2);
        assert_eq!(mapped, LoadState::Refreshing(14));

        let err: LoadState<u32> = LoadState::Failed(Arc::from("offline"));
        assert_eq!(err.error(), Some("offline"));
        assert!(!err.is_loading());
    }
}
