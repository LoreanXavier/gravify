//! Everything fetched from the server that a page can show. Pages say what they show with `Store::want`, the runtime sends
//! the queries that come out of it, and the answers come back through `Store::answer`.

use crate::by_ear::{is_ours, ByEar};
use crate::cache::{pause, rest, Cache, Failure, Keep, View};
use crate::feeds::{Author, Collection, Filter, History, Release};
use crate::rows::Rows;
use gravify_model::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;

pub type Text = Arc<str>;

/// Only writable playlists and their folders. Search is done off the drawing thread.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Destinations {
    pub item: Option<Uri>,
    pub folder: Option<Uri>,
    pub search: Text,
    pub folders_only: bool,
    /// Only with an item.
    pub order: DestinationOrder,
}

/// How the sheet of a song sorts the playlists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DestinationOrder {
    #[default]
    Updated,
    Added,
    Alphabetical,
    Recents,
}

impl DestinationOrder {
    pub fn next(self) -> Self {
        match self {
            Self::Updated => Self::Added,
            Self::Added => Self::Alphabetical,
            Self::Alphabetical => Self::Recents,
            Self::Recents => Self::Updated,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DestinationPage {
    pub total: usize,
    /// Those that hold the item come first, also from inside folders.
    pub rows: Vec<Destination>,
    /// Liked Songs or Your Episodes, for a question with an item. Whether it holds the item is in [`Store::saved`].
    pub own: Option<Destination>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Destination {
    pub uri: Uri,
    pub name: Text,
    pub collaborative: bool,
    /// A folder with folders in it. It is entered first. Any other folder takes the items at once.
    pub nested: bool,
    /// The item is in it already.
    pub holds: bool,
    pub images: ImageSet,
    pub pinned: bool,
    /// How many songs are in a playlist.
    pub songs: Option<u64>,
    /// How many folders and playlists are in a folder.
    pub inside: (usize, usize),
    /// The name of the folder it was found in, when the list shows more than that folder.
    pub from: Option<Text>,
}

/// One request. `usize` is the offset of a page, always a multiple of [`Query::page`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    Account,
    Home(Option<Text>),
    HomeSection(Uri, usize),
    HomePreviews(Arc<[Uri]>),
    Browse,
    BrowsePage(Uri),
    Suggestions(Text),
    RecentSearches,
    SearchAll(Text),
    Search(Text, SearchTab, usize),
    Track(Uri),
    Album(Uri, usize),
    Artist(Uri),
    /// How many songs of an artist are saved, and the saved releases.
    ArtistSaved(Uri),
    /// The saved songs of an artist, for the page that lists them.
    ArtistSavedSongs(Uri, Arc<[Uri]>),
    Discography(Uri, DiscographyKind, usize),
    Shelf(Uri, ArtistShelfKind),
    Playlist(Uri, usize),
    Recommendations(Uri, u32, Arc<[Uri]>, usize),
    LikedSongs(usize),
    /// The chips above Liked Songs. The answer goes into `Store::liked` too.
    LikedGenres,
    /// How long all liked songs together are.
    LikedLength,
    /// Hidden songs and artists.
    Hidden,
    /// What does not count for the taste profile.
    Taste,
    Collection(Collection, usize),
    Releases(Filter),
    Recents(Filter),
    Author(Uri),
    Library(LibraryView, usize),
    Destinations(Destinations, usize),
    Profile(Text),
    RecentArtists(Text),
    ProfileActions(Text),
    /// What the own profile shows to others.
    ProfilePrivacy,
    /// Settings that live with the account.
    AccountSettings,
    /// Shuffle of every list that has a choice for it.
    ListShuffles,
    Followers(Text, usize),
    Following(Text, usize),
    PublicPlaylists(Text, usize),
    TopContent(TimeRange),
    Show(Uri, usize),
    ShowEpisodes(Uri, EpisodeView, usize),
    Audiobook(Uri, usize),
    BookDetails(Uri),
    Episode(Uri),
    EpisodeSections(Uri),
    FriendActivity,
    /// How many people the listening activity is shown to when they are chosen one by one.
    ActivityAudience,
    NowPlaying(Uri),
    Canvas(Uri),
    WatchFeed(Uri, usize),
    Lyrics(Uri),
    Credits(Uri),
    /// Label, ISRC and date of a song. Asked for when somebody opens them, never for a row.
    TrackDetails(Uri),
    /// The palette of the picture at this address, for the header of a page.
    Shades(Text),
    /// The color that stands for the picture at this address, for the header of a profile.
    Tint(Text),
    /// Which of these are in the library, or followed.
    Saved(Arc<[Uri]>),
    /// Which of these albums are singles, EPs or compilations. Pages of the library do not wait for it.
    ReleaseKinds(Arc<[Uri]>),
    /// Every song that is in one of the own playlists.
    Placed,
    /// How a playlist is mixed. The page does not wait for it.
    Mix(Uri),
    /// Tempo and key of these songs (`AUDIO_ATTRIBUTES_V2`, ext 222).
    TrackAudio(Arc<[Uri]>),
    /// Three-band waveforms of these songs (`THREEBAND_WAVEFORMS`, ext 237).
    TrackWaveforms(Arc<[Uri]>),
    /// How loud each part of the song is, for its progress line (the same source as the waveforms).
    Shape(Uri),
    /// What the service says about an artist.
    ArtistFacts(Uri),
    Concerts(crate::concerts::Ask),
}

impl Query {
    /// Rows per request.
    pub fn page(&self) -> usize {
        match self {
            Self::HomeSection(..) | Self::Discography(..) | Self::Search(_, SearchTab::Tracks, _) => 20,
            Self::BrowsePage(u) if u.kind() == UriKind::Section => 20,
            Self::BrowsePage(_) => 10,
            Self::WatchFeed(..) => 25,
            Self::SearchAll(_) => 50,
            Self::Search(..) => 30,
            Self::ShowEpisodes(..)
            | Self::Album(..)
            | Self::Show(..)
            | Self::Audiobook(..)
            | Self::Library(..)
            | Self::Destinations(..) => 50,
            Self::PublicPlaylists(..) => 200,
            _ => 100,
        }
    }

    pub(crate) fn at(&self, offset: usize) -> Self {
        let mut q = self.clone();
        match &mut q {
            Self::HomeSection(_, o)
            | Self::Search(_, _, o)
            | Self::Album(_, o)
            | Self::Discography(_, _, o)
            | Self::Playlist(_, o)
            | Self::Collection(_, o)
            | Self::LikedSongs(o)
            | Self::Library(_, o)
            | Self::Destinations(_, o)
            | Self::Followers(_, o)
            | Self::Following(_, o)
            | Self::PublicPlaylists(_, o)
            | Self::ShowEpisodes(_, _, o)
            | Self::Show(_, o)
            | Self::Audiobook(_, o)
            | Self::WatchFeed(_, o) => *o = offset,
            _ => {}
        }
        q
    }

    fn offset(&self) -> usize {
        match self {
            Self::HomeSection(_, o)
            | Self::Search(_, _, o)
            | Self::Album(_, o)
            | Self::Discography(_, _, o)
            | Self::Playlist(_, o)
            | Self::Collection(_, o)
            | Self::LikedSongs(o)
            | Self::Library(_, o)
            | Self::Destinations(_, o)
            | Self::Followers(_, o)
            | Self::Following(_, o)
            | Self::PublicPlaylists(_, o)
            | Self::ShowEpisodes(_, _, o)
            | Self::Show(_, o)
            | Self::Audiobook(_, o)
            | Self::WatchFeed(_, o) => *o,
            _ => 0,
        }
    }
}

/// How the library is filtered and sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LibraryView {
    pub filters: Vec<LibraryFilter>,
    pub order: LibrarySortOrder,
    pub reversed: bool,
    pub pin_order: Arc<[Uri]>,
    pub text: Text,
    pub folder: Option<Uri>,
    pub expanded: crate::library::Expanded,
    /// With the row of the songs on this PC, which the server does not know.
    pub local: bool,
}

#[derive(Clone, Debug)]
pub enum Answer {
    Account(AccountProfile),
    Home(HomePage),
    HomeSection(HomeSection),
    HomePreviews(Vec<FeedBaselineEntry>),
    Browse(Vec<BrowseCategory>),
    BrowsePage(BrowsePage),
    Suggestions(SearchSuggestions),
    RecentSearches(Vec<RecentSearchItem>),
    Search(Box<SearchResults>),
    Track(Box<Track>),
    Album(Box<Album>),
    AlbumPage(Box<crate::music::AlbumPage>),
    Artist(Box<Artist>),
    ArtistDetails(Box<crate::music::ArtistDetails>),
    ArtistSaved(Box<ArtistSaved>),
    Discography(Page<AlbumSummary>),
    Cards(Vec<EntityCard>),
    Playlist(Box<Playlist>),
    Tracks(Page<Track>),
    Collection(Page<PlaylistItem>),
    Releases(Vec<Release>),
    Recents(History),
    Author(Box<Author>),
    LikedGenres(Vec<Arc<crate::music::Tag>>),
    /// Milliseconds.
    LikedLength(u64),
    Hidden(Box<Hidden>),
    Taste(HashSet<Uri>),
    Library(LibraryPage),
    Destinations(DestinationPage),
    Profile(Box<Profile>),
    ProfileActions(ProfileActions),
    ProfilePrivacy(ProfilePrivacySettings),
    AccountSettings(gravify_model::AccountSettings),
    ListShuffles(Vec<gravify_model::ListShuffle>),
    People(Page<ProfilePerson>),
    Playlists(Page<PlaylistSummary>),
    TopContent(TopContent),
    Show(Box<Show>),
    ShowEpisodes(Page<Episode>),
    Audiobook(Box<Audiobook>),
    BookDetails(Box<BookDetails>),
    Episode(Box<Episode>),
    EpisodeSections(EpisodeSections),
    FriendActivity(Vec<crate::Activity>),
    ActivityAudience(Option<u64>),
    NowPlaying(Box<crate::NowPlaying>),
    Canvas(Option<crate::Canvas>),
    Shape(Option<Arc<[u8]>>),
    ArtistFacts(Vec<gravify_model::ArtistFact>),
    WatchFeed(WatchFeedPage),
    Lyrics(Lyrics),
    Credits(TrackCredits),
    TrackDetails(Box<gravify_model::TrackMetadata>),
    Shades(Option<HeaderColors>),
    Tint(Option<RgbColor>),
    Saved(Vec<(Uri, bool)>),
    ReleaseKinds(HashMap<Uri, ReleaseKind>),
    /// By [`mark`].
    Placed(Arc<HashSet<u64>>),
    Mix(Box<PlaylistLens>),
    TrackAudio(Vec<(Uri, TrackAudioInfo)>),
    TrackWaveforms(Vec<(Uri, gravify_model::ThreeBandWaveform)>),
    Concerts(crate::concerts::Found),
}

/// A page with a long list. The list in `info` itself is empty, its rows are in `rows`.
#[derive(Clone, Debug)]
pub struct Listing<I, T> {
    pub info: I,
    pub rows: Rows<T>,
}

type Listings<K, I, T> = Cache<K, Listing<I, T>>;

struct Part<I, T> {
    info: I,
    total: usize,
    items: Vec<T>,
}

/// How two answers about the same list tell whether it has changed.
struct Proof<I, T> {
    /// Whether both belong to one version. `None` when the server does not say.
    version: fn(&I, &I) -> Option<bool>,
    /// What comes in stands at the top. Then the first page and the number of rows show every change without a version.
    newest_first: bool,
    /// Whether two rows are the same one.
    row: fn(&T, &T) -> bool,
}

enum News {
    /// Anything may be different.
    Any,
    Nothing,
    /// So many rows came in at the top.
    Top(usize),
}

/// A list that seems unchanged is read again all the same when this many seconds have passed.
const READ_AGAIN: f64 = 900.0;

impl<I, T> Proof<I, T> {
    fn news(&self, old: &Listing<I, T>, info: &I, total: usize, first: &[T], now: f64) -> News {
        let rows = &old.rows;
        let version = (self.version)(&old.info, info);
        let sure = version.unwrap_or(self.newest_first);
        if !sure || rows.is_patched() || now - rows.read_at >= READ_AGAIN {
            return News::Any;
        }
        if total == rows.total() && rows.holds(0, first, self.row) {
            return if rows.is_told() { News::Any } else { News::Nothing };
        }
        let new = total.saturating_sub(rows.total());
        let moved = |(i, row): (usize, &T)| rows.get(i).is_some_and(|old| (self.row)(old, row));
        let only_new = version.is_none() && new > 0 && new < first.len() && rows.is_complete();
        match only_new && first[new..].iter().enumerate().all(moved) {
            true => News::Top(new),
            false => News::Any,
        }
    }
}

fn fill_part<K: Eq + std::hash::Hash + Clone, I, T: Clone + PartialEq>(
    cache: &mut Listings<K, I, T>,
    key: &K,
    query: &Query,
    answer: Result<Part<I, T>, Failure>,
    now: f64,
) {
    fill_list(cache, key, query, answer, now, None)
}

/// Like [`fill_part`], for an answer in which the server could not describe something if it `lacks` a part. It is asked for
/// again, but not without end.
fn fill_lacking<K: Eq + std::hash::Hash + Clone, I, T: Clone + PartialEq>(
    cache: &mut Listings<K, I, T>,
    key: &K,
    query: &Query,
    part: Result<Part<I, T>, Failure>,
    now: f64,
    lacks: bool,
) {
    let nothing = part.is_err();
    fill_part(cache, key, query, part, now);
    if lacks && nothing && query.offset() > 0 {
        // Only this page is asked for again. The others are well.
        if let Some(list) = cache.get_mut(key) {
            list.rows.lacks_all(query.offset(), now);
        }
    } else if lacks {
        cache.lacks_a_part(key, now);
    }
}

/// Without a row an answer would be the end of the list.
fn something_left<I, T>(part: Part<I, T>, lacks: bool) -> Result<Part<I, T>, Failure> {
    match lacks && part.items.is_empty() {
        true => Err(Failure::Other),
        false => Ok(part),
    }
}

fn fill_list<K: Eq + std::hash::Hash + Clone, I, T: Clone + PartialEq>(
    cache: &mut Listings<K, I, T>,
    key: &K,
    query: &Query,
    answer: Result<Part<I, T>, Failure>,
    now: f64,
    proof: Option<Proof<I, T>>,
) {
    // Rows of these lists have no position of their own. One the parser cannot use must not take the others with it.
    let gaps = matches!(
        query,
        Query::Search(..)
            | Query::Followers(..)
            | Query::Following(..)
            | Query::PublicPlaylists(..)
            | Query::Discography(..)
            | Query::Library(..)
            | Query::WatchFeed(..)
    );
    let (offset, page) = (query.offset(), query.page());
    if offset > 0 {
        // Pages after the first belong to a list that is there already.
        let mut total_changed = false;
        if let Some(list) = cache.get_mut(key) {
            let before = list.rows.total();
            match answer {
                Ok(p) => {
                    let mut news = false;
                    if let Some(proof) = &proof {
                        if (proof.version)(&list.info, &p.info) == Some(false) {
                            list.rows.mixes(offset);
                        } else if list.rows.is_aged(offset) && !list.rows.holds(offset, &p.items, proof.row) {
                            // The first page did not show it.
                            list.rows.outdate_others(offset);
                            news = true;
                        }
                    }
                    list.rows.arrived(offset, p.total, p.items);
                    list.rows.settled(offset, now);
                    total_changed = news || list.rows.total() != before;
                }
                Err(why) => list.rows.failed(offset, why, now),
            }
        }
        if total_changed {
            cache.outdate(key);
        }
        return;
    }
    let answer = answer.and_then(|p| {
        let expected = page.min(p.total);
        if p.items.len() < expected && (!gaps || p.items.is_empty()) {
            return Err(Failure::Other);
        }
        let mut rows = Rows::new(p.total, page);
        if gaps {
            rows = rows.with_gaps();
        }
        rows.arrived(0, p.total, p.items);
        rows.read_at = now;
        Ok(Listing { info: p.info, rows })
    });
    cache.fill_with(key, answer, now, |mut old, mut new| {
        let total = new.rows.total();
        let first: Vec<T> = new.rows.take_first();
        match proof.map_or(News::Any, |proof| proof.news(&old, &new.info, total, &first, now)) {
            News::Nothing => old.rows.still(first),
            News::Top(count) => {
                old.rows.grew(count, first);
                old.rows.has_changed(now);
            }
            News::Any => {
                // Keep what is on screen and fetch it again piece by piece.
                old.rows.outdate();
                old.rows.arrived(0, total, first);
                old.rows.read_at = now;
                old.rows.has_changed(now);
            }
        }
        Listing { info: new.info, rows: old.rows }
    });
}

const MINUTE: f64 = 60.0;

fn keep(fresh: f64, unused_minutes: f64, most: usize) -> Keep {
    Keep { fresh, unused: unused_minutes * MINUTE, most }
}

/// What the account never wants to hear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hidden {
    /// A context and a song hidden there.
    pub in_context: HashSet<(Uri, Uri)>,
    pub artists: HashSet<Uri>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileActions {
    pub blocked: Option<bool>,
    pub activity_hidden: Option<bool>,
    pub report_url: Option<String>,
}

/// Index the mixed list once on arrival, outside the drawing path.
#[derive(Clone, Debug, Default)]
pub struct Following {
    pub artists: Vec<usize>,
    pub profiles: Vec<usize>,
    pub people: HashSet<Uri>,
    pub next: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EpisodeFilter {
    #[default]
    All,
    Unplayed,
    InProgress,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct EpisodeView {
    pub filter: EpisodeFilter,
    pub oldest: bool,
    pub text: Text,
}

/// Read-along sections and podcast chapters, decoded outside the interface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EpisodeSections {
    pub transcript: Vec<Passage>,
    pub chapters: Vec<Passage>,
    pub creator_provided: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Passage {
    pub start_ms: Option<u64>,
    pub text: Text,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BookDetails {
    pub author_uris: Vec<Uri>,
    pub sample: Option<Episode>,
    pub resume: Option<Uri>,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub finished: bool,
    pub release_date: Option<Text>,
    pub signifier: Option<Text>,
    pub capped: bool,
}

pub struct Store {
    pub account: Cache<(), AccountProfile>,
    pub home: Cache<Option<Text>, HomePage>,
    /// Invalidates the Following list's filtered order when data or episode state changes.
    pub podcast_revision: u64,
    pub home_previews: Cache<Uri, Vec<FeedPreviewItem>>,
    pub home_sections: Listings<Uri, HomeSection, EntityCard>,
    pub browse: Cache<(), Vec<BrowseCategory>>,
    pub browse_pages: Cache<Uri, BrowsePage>,
    pub suggestions: Cache<Text, SearchSuggestions>,
    pub recent_searches: Cache<(), Vec<RecentSearchItem>>,
    pub search_all: Cache<Text, SearchResults>,
    pub search: Listings<(Text, SearchTab), (), SearchTopResult>,
    pub tracks: Cache<Uri, Track>,
    pub albums: Listings<Uri, crate::music::AlbumPage, Track>,
    pub artists: Cache<Uri, crate::music::ArtistDetails>,
    pub artist_saved: Cache<Uri, ArtistSaved>,
    pub artist_saved_songs: Cache<Uri, Vec<Track>>,
    pub discographies: Listings<(Uri, DiscographyKind), (), AlbumSummary>,
    pub shelves: Cache<(Uri, ArtistShelfKind), Vec<EntityCard>>,
    pub playlists: Listings<Uri, Playlist, PlaylistItem>,
    pub(crate) mixes: Cache<Uri, PlaylistLens>,
    pub audio: Audio,
    pub recommendations: Cache<(Uri, u32), Vec<Track>>,
    /// Songs that were added since the start, by playlist. They are not recommended for it any more.
    pub(crate) added: HashMap<Uri, HashSet<Uri>>,
    /// What is on its way into a playlist.
    pub(crate) adding: Vec<(Uri, Arc<[Uri]>)>,
    pub collections: Listings<Collection, (), PlaylistItem>,
    pub releases: Cache<Filter, Vec<Release>>,
    pub recents: Cache<Filter, History>,
    pub authors: Cache<Uri, Author>,
    pub liked: Listings<(), Vec<Arc<crate::music::Tag>>, Track>,
    pub liked_genres: Cache<(), Vec<Arc<crate::music::Tag>>>,
    pub liked_length: Cache<(), u64>,
    pub hidden: Cache<(), Hidden>,
    /// These may play, but do not count for the taste profile.
    pub no_taste: Cache<(), HashSet<Uri>>,
    pub library: Listings<LibraryView, Vec<Text>, LibraryItem>,
    pub profiles: Cache<Text, Profile>,
    pub followers: Listings<Text, (), ProfilePerson>,
    pub following: Listings<Text, Following, ProfilePerson>,
    pub recent_artists: Cache<Text, Vec<ProfilePerson>>,
    pub profile_actions: Cache<Text, ProfileActions>,
    pub profile_privacy: Cache<(), ProfilePrivacySettings>,
    pub account_settings: Cache<(), gravify_model::AccountSettings>,
    /// When they were asked for. What came is in `shuffles`.
    pub(crate) list_shuffles: Cache<(), ()>,
    pub(crate) shuffles: crate::list_shuffle::Choices,
    pub public_playlists: Listings<Text, (), PlaylistSummary>,
    pub top_content: Cache<TimeRange, TopContent>,
    pub played: Saved,
    pub show_episodes: Listings<(Uri, EpisodeView), (), Episode>,
    pub shows: Listings<Uri, Show, Episode>,
    pub book_details: Cache<Uri, BookDetails>,
    pub audiobooks: Listings<Uri, Audiobook, Episode>,
    pub episode_sections: Cache<Uri, EpisodeSections>,
    pub episodes: Cache<Uri, Episode>,
    pub friends: Cache<(), crate::Feed>,
    pub audience: Cache<(), Option<u64>>,
    pub now_playing: Cache<Uri, crate::NowPlaying>,
    pub canvases: Cache<Uri, Option<crate::Canvas>>,
    /// `None` for a song that the service has not measured.
    pub shapes: Cache<Uri, Option<Arc<[u8]>>>,
    pub artist_facts: Cache<Uri, Vec<gravify_model::ArtistFact>>,
    pub watch_feeds: Listings<Uri, (), WatchFeedItem>,
    pub lyrics: Cache<Uri, Lyrics>,
    pub credits: Cache<Uri, TrackCredits>,
    pub track_details: Cache<Uri, gravify_model::TrackMetadata>,
    pub shades: Cache<Text, Option<HeaderColors>>,
    pub tints: Cache<Text, Option<RgbColor>>,
    pub destinations: Listings<Destinations, Option<Destination>, Destination>,
    pub saved: Saved,
    pub(crate) release_kinds: ReleaseKinds,
    library_known: LibraryKnown,
    pub placed: Placed,
    pub concerts: crate::concerts::Concerts,
    pub(crate) local: crate::local::Local,
    /// The same as `Cache::take_due`, for the rows of all lists.
    rows_due: f64,
}

impl Default for Store {
    /// The times are those of the official client where the specs name them. The counts are ours and bound the memory.
    fn default() -> Self {
        Self {
            account: Cache::new(keep(30.0 * MINUTE, 1e6, 1)),
            home: Cache::new(keep(300.0, 30.0, 6)),
            podcast_revision: 0,
            home_previews: Cache::new(keep(300., 30., 256)),
            home_sections: Cache::new(keep(300.0, 30.0, 12)),
            browse: Cache::new(keep(1800.0, 120.0, 1)),
            browse_pages: Cache::new(keep(1800.0, 30.0, 12)),
            suggestions: Cache::new(keep(300.0, 15.0, 24)),
            recent_searches: Cache::new(keep(30.0, 15.0, 1)),
            search_all: Cache::new(keep(900.0, 15.0, 8)),
            search: Cache::new(keep(300.0, 10.0, 8)),
            tracks: Cache::new(keep(300.0, 15.0, 64)),
            albums: Cache::new(keep(60.0, 15.0, 24)),
            artists: Cache::new(keep(300.0, 15.0, 20)),
            artist_saved: Cache::new(keep(300.0, 15.0, 16)),
            artist_saved_songs: Cache::new(keep(300.0, 15.0, 4)),
            discographies: Cache::new(keep(300.0, 15.0, 8)),
            shelves: Cache::new(keep(300.0, 15.0, 8)),
            playlists: Cache::new(keep(30.0, 15.0, 24)),
            mixes: Cache::new(keep(300.0, 15.0, 24)),
            audio: Audio::default(),
            recommendations: Cache::new(keep(300.0, 5.0, 4)),
            added: HashMap::new(),
            adding: Vec::new(),
            collections: Cache::new(keep(30., 5., 2)),
            releases: Cache::new(keep(1800., 60., 3)),
            recents: Cache::new(keep(60., 5., 3)),
            authors: Cache::new(keep(60., 15., 8)),
            liked: Cache::new(keep(30.0, 15.0, 1)),
            // Reading them takes a request for every 200 saved songs or so.
            liked_genres: Cache::new(keep(1800.0, 15.0, 1)),
            liked_length: Cache::new(keep(1800.0, 15.0, 1)),
            hidden: Cache::new(keep(1800.0, 1e6, 1)),
            no_taste: Cache::new(keep(1800.0, 1e6, 1)),
            library: Cache::new(keep(30.0, 120.0, 6)),
            recent_artists: Cache::new(keep(60.0, 30.0, 4)),
            profile_actions: Cache::new(keep(30.0, 10.0, 8)),
            profile_privacy: Cache::new(keep(30.0, 10.0, 1)),
            account_settings: Cache::new(keep(30.0, 10.0, 1)),
            list_shuffles: Cache::new(keep(1800.0, 1e6, 1)),
            shuffles: Default::default(),
            profiles: Cache::new(keep(60.0, 30.0, 12)),
            followers: Cache::new(keep(60.0, 30.0, 4)),
            following: Cache::new(keep(60.0, 30.0, 4)),
            public_playlists: Cache::new(keep(60.0, 30.0, 4)),
            top_content: Cache::new(keep(300.0, 30.0, 3)),
            played: Saved::default(),
            show_episodes: Cache::new(keep(60.0, 5.0, 6)),
            shows: Cache::new(keep(60.0, 15.0, 12)),
            book_details: Cache::new(keep(60.0, 15.0, 8)),
            audiobooks: Cache::new(keep(60.0, 15.0, 12)),
            episode_sections: Cache::new(keep(300.0, 15.0, 8)),
            episodes: Cache::new(keep(60.0, 15.0, 32)),
            friends: Cache::new(keep(86400.0, 60.0, 1)),
            audience: Cache::new(keep(600.0, 60.0, 1)),
            now_playing: Cache::new(keep(300.0, 15.0, 8)),
            canvases: Cache::new(keep(600.0, 15.0, 8)),
            shapes: Cache::new(keep(86400.0, 60.0, 24)),
            artist_facts: Cache::new(keep(3600.0, 60.0, 16)),
            watch_feeds: Cache::new(keep(300.0, 15.0, 8)),
            lyrics: Cache::new(keep(600.0, 30.0, 8)),
            credits: Cache::new(keep(600.0, 30.0, 8)),
            track_details: Cache::new(keep(600.0, 30.0, 8)),
            shades: Cache::new(keep(1800.0, 60.0, 48)),
            tints: Cache::new(keep(1800.0, 60.0, 48)),
            destinations: Cache::new(keep(15.0, 1.0, 8)),
            saved: Saved::default(),
            release_kinds: Default::default(),
            library_known: Default::default(),
            placed: Placed::default(),
            concerts: Default::default(),
            local: Default::default(),
            rows_due: f64::INFINITY,
        }
    }
}

macro_rules! each_cache {
    ($store:expr, $c:ident => $do:expr) => {{
        let s = &mut *$store;
        each_cache!(@ s, $c => $do; account home home_sections home_previews browse browse_pages suggestions recent_searches search_all
            search tracks albums artists artist_saved artist_saved_songs discographies shelves playlists mixes recommendations liked collections releases recents authors liked_genres liked_length hidden no_taste library profiles followers following recent_artists profile_actions profile_privacy account_settings list_shuffles
            public_playlists top_content shows show_episodes audiobooks book_details episodes episode_sections friends audience now_playing canvases shapes artist_facts watch_feeds lyrics credits track_details shades tints destinations);
    }};
    (@ $s:ident, $c:ident => $do:expr; $($name:ident)*) => { $({ let $c = &mut $s.$name; $do; })* };
}

macro_rules! opened {
    ($store:expr; $($name:ident)*) => { $($store.$name.opened(None);)* };
}

/// Seconds until the rows of the library that were given up get another try because a page is opened.
const OPENED_AGAIN: f64 = 300.;

impl Store {
    pub fn was_added(&self, playlist: &Uri, song: &Uri) -> bool {
        self.added.get(playlist).is_some_and(|songs| songs.contains(song))
    }

    /// The server has not answered yet.
    pub fn is_adding(&self, playlist: &Uri, song: &Uri) -> bool {
        self.adding.iter().any(|(to, songs)| to == playlist && songs.contains(song))
    }

    /// The page shows what `query` answers. Returns true when it has to be sent. The offset counts as 0.
    pub fn want(&mut self, query: &Query, now: f64) -> bool {
        match query {
            Query::Account => self.account.want(&(), now),
            Query::Home(f) => self.home.want(f, now),
            Query::HomeSection(u, _) => self.home_sections.want(u, now),
            Query::HomePreviews(items) => {
                let mut needed = false;
                for uri in &**items {
                    needed |= self.home_previews.want(uri, now);
                }
                needed
            }
            Query::Browse => self.browse.want(&(), now),
            Query::BrowsePage(u) => self.browse_pages.want(u, now),
            Query::Suggestions(t) => self.suggestions.want(t, now),
            Query::RecentSearches => self.recent_searches.want(&(), now),
            Query::SearchAll(t) => self.search_all.want(t, now),
            Query::Search(t, tab, _) => self.search.want(&(t.clone(), *tab), now),
            Query::Track(u) => self.tracks.want(u, now),
            Query::Album(u, _) => self.albums.want(u, now),
            Query::Artist(u) => self.artists.want(u, now),
            Query::ArtistSaved(u) => self.artist_saved.want(u, now),
            Query::ArtistSavedSongs(u, _) => self.artist_saved_songs.want(u, now),
            Query::Discography(u, k, _) => self.discographies.want(&(u.clone(), *k), now),
            Query::Shelf(u, k) => self.shelves.want(&(u.clone(), *k), now),
            Query::Playlist(u, _) => self.playlists.want(u, now),
            Query::Recommendations(u, n, ..) => self.recommendations.want(&(u.clone(), *n), now),
            Query::Collection(k, _) => self.collections.want(k, now),
            Query::Releases(k) => self.releases.want(k, now),
            Query::Recents(k) => self.recents.want(k, now),
            Query::Author(u) => self.authors.want(u, now),
            Query::LikedSongs(_) => self.liked.want(&(), now),
            Query::LikedGenres => self.liked_genres.want(&(), now),
            Query::LikedLength => self.liked_length.want(&(), now),
            Query::Hidden => self.hidden.want(&(), now),
            Query::Taste => self.no_taste.want(&(), now),
            Query::Destinations(v, _) => self.destinations.want(v, now),
            Query::Library(v, _) => self.library.want(v, now),
            Query::RecentArtists(n) => self.recent_artists.want(n, now),
            Query::ProfileActions(n) => self.profile_actions.want(n, now),
            Query::ProfilePrivacy => self.profile_privacy.want(&(), now),
            Query::AccountSettings => self.account_settings.want(&(), now),
            Query::ListShuffles => self.list_shuffles.want(&(), now),
            Query::Profile(n) => self.profiles.want(n, now),
            Query::Followers(n, _) => self.followers.want(n, now),
            Query::Following(n, _) => self.following.want(n, now),
            Query::PublicPlaylists(n, _) => self.public_playlists.want(n, now),
            Query::TopContent(r) => self.top_content.want(r, now),
            Query::ShowEpisodes(u, view, _) => self.show_episodes.want(&(u.clone(), view.clone()), now),
            Query::Show(u, _) => self.shows.want(u, now),
            Query::BookDetails(u) => self.book_details.want(u, now),
            Query::Audiobook(u, _) => self.audiobooks.want(u, now),
            Query::EpisodeSections(u) => self.episode_sections.want(u, now),
            Query::Episode(u) => self.episodes.want(u, now),
            Query::FriendActivity => self.friends.want(&(), now),
            Query::ActivityAudience => self.audience.want(&(), now),
            Query::NowPlaying(u) => self.now_playing.want(u, now),
            Query::Canvas(u) => self.canvases.want(u, now),
            Query::Shape(u) => self.shapes.want(u, now),
            Query::ArtistFacts(u) => self.artist_facts.want(u, now),
            Query::WatchFeed(u, _) => self.watch_feeds.want(u, now),
            Query::Lyrics(u) => self.lyrics.want(u, now),
            Query::Credits(u) => self.credits.want(u, now),
            Query::TrackDetails(u) => self.track_details.want(u, now),
            Query::Shades(url) => self.shades.want(url, now),
            Query::Tint(url) => self.tints.want(url, now),
            Query::Saved(uris) => {
                self.saved.want(uris);
                false
            }
            Query::Placed | Query::ReleaseKinds(_) => false,
            Query::Mix(u) => self.mixes.want(u, now),
            Query::TrackAudio(songs) => {
                self.audio.want(songs);
                false
            }
            Query::TrackWaveforms(songs) => {
                self.audio.want_waveforms(songs);
                false
            }
            Query::Concerts(ask) => self.concerts.want(ask, now),
        }
    }

    /// The first page of what the pointer rests on or what is likely to be opened next. Returns true when it has to be sent.
    pub(crate) fn prepare(&mut self, query: &Query, now: f64) -> bool {
        match query {
            Query::Playlist(u, _) => self.playlists.prepare(u, now),
            Query::Album(u, _) => self.albums.prepare(u, now),
            Query::Artist(u) => self.artists.prepare(u, now),
            Query::LikedSongs(_) => self.liked.prepare(&(), now),
            Query::Show(u, _) => self.shows.prepare(u, now),
            Query::Audiobook(u, _) => self.audiobooks.prepare(u, now),
            Query::Profile(n) => self.profiles.prepare(n, now),
            Query::HomeSection(u, _) => self.home_sections.prepare(u, now),
            Query::BrowsePage(u) => self.browse_pages.prepare(u, now),
            Query::Collection(k, _) => self.collections.prepare(k, now),
            Query::NowPlaying(u) => self.now_playing.prepare(u, now),
            Query::Lyrics(u) => self.lyrics.prepare(u, now),
            _ => false,
        }
    }

    /// Seeds cached startup data (Home or default Library) so the first frame paints with real content and covers
    /// while a background refresh updates it from the server.
    pub fn seed(&mut self, query: &Query, answer: Answer, now: f64) {
        match (query, answer) {
            (Query::Home(facet), Answer::Home(page)) => self.home.seed(facet, page, now),
            (Query::Library(view, 0), Answer::Library(mut page)) => {
                self.library_known.seed(&mut page.items);
                let total = page.total_count as usize;
                let page_size = query.page();
                let mut rows = Rows::new(total, page_size).with_gaps();
                self.release_kinds.learn(&page.items);
                rows.arrived(0, total, page.items);
                self.library.seed(view, Listing { info: page.available_filters, rows }, now);
            }
            // Those of Spotify, while the source that was chosen is still asked.
            (Query::Lyrics(uri), Answer::Lyrics(lyrics)) => self.lyrics.seed(uri, lyrics, now),
            (Query::ListShuffles, Answer::ListShuffles(all)) => self.shuffles.seed(all),
            _ => {}
        }
    }

    /// The rows `visible` of a list are on screen. Returns the queries for those that are missing.
    pub fn want_rows(&mut self, query: &Query, visible: Range<usize>, now: f64) -> Vec<Query> {
        let mut send = Vec::new();
        if self.want(query, now) {
            send.push(query.at(0));
        }
        let later = visible.start.max(query.page())..visible.end;
        macro_rules! again {
            ($cache:ident, $key:expr) => {{
                let first = self.$cache.again_at($key, now);
                self.$cache.get_mut($key).map(|l| {
                    let (offsets, due) = l.rows.ask_again(later, now);
                    // The first page is asked for by the list itself. When it is old, a sorted list waits for it.
                    (offsets, if l.rows.lacks(&0) { due.min(first) } else { due })
                })
            }};
        }
        let offsets = match query {
            Query::HomeSection(u, _) => again!(home_sections, u),
            Query::Search(t, tab, _) => again!(search, &(t.clone(), *tab)),
            Query::Album(u, _) => again!(albums, u),
            Query::Discography(u, k, _) => {
                again!(discographies, &(u.clone(), *k))
            }
            Query::Playlist(u, _) => again!(playlists, u),
            Query::Collection(k, _) => again!(collections, k),
            Query::LikedSongs(_) => again!(liked, &()),
            Query::Destinations(v, _) => again!(destinations, v),
            Query::Library(v, _) => again!(library, v),
            Query::Followers(n, _) => again!(followers, n),
            Query::Following(n, _) => again!(following, n),
            Query::PublicPlaylists(n, _) => again!(public_playlists, n),
            Query::ShowEpisodes(u, view, _) => {
                again!(show_episodes, &(u.clone(), view.clone()))
            }
            Query::Show(u, _) => again!(shows, u),
            Query::Audiobook(u, _) => again!(audiobooks, u),
            Query::WatchFeed(u, _) => again!(watch_feeds, u),
            _ => None,
        };
        let (offsets, due) = offsets.unwrap_or((Vec::new(), f64::INFINITY));
        self.rows_due = self.rows_due.min(due);
        send.extend(offsets.into_iter().map(|o| query.at(o)).filter(|q| q.offset() > 0));
        send
    }

    /// When something that was wanted since the last call and failed may be asked for again: a page with nothing to show,
    /// or rows that are missing or old.
    pub(crate) fn take_due(&mut self) -> Option<f64> {
        let mut due = std::mem::replace(&mut self.rows_due, f64::INFINITY).min(self.concerts.take_due());
        each_cache!(self, c => due = due.min(c.take_due()));
        Some(due).filter(|at| at.is_finite())
    }

    /// An answer that does not fit its query counts as a failure.
    pub fn answer(&mut self, query: &Query, mut answer: Result<Answer, Failure>, now: f64) {
        if let Ok(answer) = &mut answer {
            self.local.answer(query, answer);
        }
        if matches!(query, Query::Home(_) | Query::EpisodeSections(_)) {
            self.podcast_revision = self.podcast_revision.wrapping_add(1);
        }
        macro_rules! take {
            ($variant:ident) => {
                match answer {
                    Ok(Answer::$variant(v)) => Ok(v),
                    Ok(_) => Err(Failure::Other),
                    Err(e) => Err(e),
                }
            };
        }
        let paged = |total: Option<u64>, seen: usize| {
            total.map_or(query.offset().saturating_add(seen), |t| usize::try_from(t).unwrap_or(usize::MAX))
        };
        macro_rules! page {
            ($variant:ident, $cache:ident, $key:expr) => {{
                let part =
                    take!($variant).map(|p| Part { info: (), total: paged(p.total, p.items.len()), items: p.items });
                fill_part(&mut self.$cache, $key, query, part, now)
            }};
        }
        // `$complete` fills what the server could not describe from the old value, and tells whether something is missing.
        macro_rules! completed {
            ($cache:ident, $key:expr, $answer:expr, $complete:expr) => {{
                let mut new = $answer;
                let before = self.$cache.view($key).ready();
                let lacks = new.as_mut().is_ok_and(|new| $complete(new, before));
                self.$cache.fill($key, new, now);
                if lacks {
                    self.$cache.lacks_a_part($key, now);
                }
            }};
        }
        match query {
            Query::Account => self.account.fill(&(), take!(Account), now),
            Query::Home(f) => completed!(home, f, take!(Home), complete_home),
            Query::HomePreviews(items) => {
                let mut entries = take!(HomePreviews)
                    .map(|rows| rows.into_iter().map(|row| (row.uri, row.preview_items)).collect::<HashMap<_, _>>());
                for uri in &**items {
                    let result = entries.as_mut().map(|map| map.remove(uri).unwrap_or_default()).map_err(|e| *e);
                    self.home_previews.fill(uri, result, now);
                }
            }
            Query::HomeSection(u, _) => {
                let mut lacks = false;
                let part = take!(HomeSection).and_then(|mut s| {
                    put_missing(&mut s);
                    let mut items = std::mem::take(&mut s.items);
                    lacks = complete_rows(&mut items, self.home_sections.view(u).ready());
                    // The desktop section view ends at the first answer, even when totalCount is larger.
                    let part = Part { total: items.len().min(query.page()), info: s, items };
                    something_left(part, lacks)
                });
                fill_lacking(&mut self.home_sections, u, query, part, now, lacks)
            }
            Query::Browse => completed!(browse, &(), take!(Browse), complete_list),
            Query::BrowsePage(u) => completed!(browse_pages, u, take!(BrowsePage), complete_browse),
            Query::Suggestions(t) => {
                completed!(
                    suggestions,
                    t,
                    take!(Suggestions),
                    |new: &mut SearchSuggestions, old: Option<&SearchSuggestions>| {
                        complete_list(&mut new.entities, old.map(|old| &old.entities))
                    }
                )
            }
            Query::RecentSearches => completed!(recent_searches, &(), take!(RecentSearches), complete_list),
            Query::SearchAll(t) => {
                let mut lacks = false;
                let found = take!(Search).and_then(|mut r| {
                    lacks = complete_search(&mut r, self.search_all.view(t).ready());
                    // Without anything the page would say that nothing was found.
                    let nothing = lacks && r.top_results.is_empty() && r.sections.is_empty();
                    if nothing {
                        Err(Failure::Other)
                    } else {
                        Ok(*r)
                    }
                });
                self.search_all.fill(t, found, now);
                if lacks {
                    self.search_all.lacks_a_part(t, now);
                }
            }
            Query::Search(t, tab, _) => {
                let (key, mut lacks) = ((t.clone(), *tab), false);
                let part = take!(Search).and_then(|r| {
                    let (total, mut items) = tab_rows(*r, *tab);
                    let total = paged(total, items.len());
                    lacks = complete_rows(&mut items, self.search.view(&key).ready());
                    something_left(Part { info: (), total, items }, lacks)
                });
                fill_lacking(&mut self.search, &key, query, part, now, lacks)
            }
            Query::Track(u) => self.tracks.fill(u, take!(Track).map(|t| *t), now),
            Query::Album(u, _) => {
                let page = match answer {
                    Ok(Answer::Album(album)) => Ok(crate::music::AlbumPage { album: *album, ..Default::default() }),
                    Ok(Answer::AlbumPage(page)) => Ok(*page),
                    Ok(_) => Err(Failure::Other),
                    Err(e) => Err(e),
                };
                let before = self.albums.view(u).ready();
                let mut lacks = false;
                let part = page.map(|mut a| {
                    let mut items = std::mem::take(&mut a.album.tracks);
                    let rows = before.map(|list| &list.rows);
                    lacks = complete_songs(&mut items, rows, |s| s.uri.clone(), song_itself, |s, old| *s = old.clone());
                    lacks |= complete_list(&mut a.more, before.map(|list| &list.info.more));
                    a.release = a.release.map(|remaining| now + remaining);
                    Part { total: a.total_tracks as usize, info: a, items }
                });
                fill_lacking(&mut self.albums, u, query, part, now, lacks)
            }
            Query::Artist(u) => {
                let page = match answer {
                    Ok(Answer::Artist(a)) => Ok(crate::music::ArtistDetails {
                        artist: *a,
                        banned: self.hidden.view(&()).ready().is_some_and(|h| h.artists.contains(u)),
                        ..Default::default()
                    }),
                    Ok(Answer::ArtistDetails(a)) => Ok(*a),
                    Ok(_) => Err(Failure::Other),
                    Err(e) => Err(e),
                };
                completed!(artists, u, page, complete_artist)
            }
            Query::ArtistSaved(u) => {
                let saved = take!(ArtistSaved).map(|s| *s);
                let before = self.artist_saved.view(u).ready().map(|s| &s.tracks);
                if saved.as_ref().is_ok_and(|s| before.is_some_and(|b| *b != s.tracks)) {
                    self.artist_saved_songs.outdate(u);
                }
                self.artist_saved.fill(u, saved, now)
            }
            Query::ArtistSavedSongs(u, _) => {
                completed!(artist_saved_songs, u, take!(Tracks).map(|page| page.items), complete_list)
            }
            Query::Discography(u, k, _) => page!(Discography, discographies, &(u.clone(), *k)),
            Query::Shelf(u, k) => completed!(shelves, &(u.clone(), *k), take!(Cards), complete_list),
            Query::Playlist(u, _) => {
                let mut lacks = false;
                let part = take!(Playlist).map(|mut p| {
                    let mut items = std::mem::take(&mut p.items);
                    let before = self.playlists.view(u).ready().map(|list| &list.rows);
                    lacks = complete_songs(
                        &mut items,
                        before,
                        |row| row.uid.clone(),
                        song_of_row,
                        |row, old| {
                            row.content = old.content.clone();
                        },
                    );
                    Part { total: p.total_count as usize, info: *p, items }
                });
                // Every change to a playlist gives it another revision.
                let proof = Proof {
                    version: |a: &Playlist, b| Some(a.revision.as_ref()? == b.revision.as_ref()?),
                    newest_first: false,
                    row: |a: &PlaylistItem, b| {
                        a.uid == b.uid && a.added_at == b.added_at && a.content.uri() == b.content.uri()
                    },
                };
                fill_list(&mut self.playlists, u, query, part, now, Some(proof));
                if lacks {
                    self.playlists.lacks_a_part(u, now);
                }
                self.show_mix(u);
            }
            Query::Recommendations(u, n, ..) => {
                self.recommendations.fill(&(u.clone(), *n), take!(Tracks).map(|p| p.items), now)
            }
            Query::Collection(k, _) => page!(Collection, collections, k),
            Query::Releases(k) => self.releases.fill(k, take!(Releases), now),
            Query::Recents(k) => self.recents.fill(k, take!(Recents), now),
            Query::Author(u) => self.authors.fill(u, take!(Author).map(|a| *a), now),
            Query::LikedSongs(_) => {
                let mut part = take!(Tracks).map(|p| Part {
                    info: self.liked_genres.view(&()).ready().cloned().unwrap_or_default(),
                    total: paged(p.total, p.items.len()),
                    items: p.items,
                });
                let before = self.liked.view(&()).ready().map(|list| &list.rows);
                let lacks = part.as_mut().is_ok_and(|p| {
                    complete_songs(
                        &mut p.items,
                        before,
                        |song| song.uri.clone(),
                        song_itself,
                        |song, old| {
                            *song = Track { added_at: song.added_at.take(), ..old.clone() };
                        },
                    )
                });
                let proof = Proof {
                    version: |_: &Vec<_>, _| None,
                    newest_first: true,
                    row: |a: &Track, b| a.uri == b.uri && a.added_at == b.added_at,
                };
                fill_list(&mut self.liked, &(), query, part, now, Some(proof));
                if lacks {
                    self.liked.lacks_a_part(&(), now);
                }
            }
            Query::LikedGenres => {
                let tags = take!(LikedGenres);
                if let (Ok(tags), Some(liked)) = (&tags, self.liked.get_mut(&())) {
                    liked.info = tags.clone();
                }
                self.liked_genres.fill(&(), tags, now)
            }
            Query::LikedLength => self.liked_length.fill(&(), take!(LikedLength), now),
            Query::Hidden => self.hidden.fill(&(), take!(Hidden).map(|h| *h), now),
            Query::Taste => self.no_taste.fill(&(), take!(Taste), now),
            Query::Destinations(v, _) => {
                let part = take!(Destinations).map(|p| Part { info: p.own, total: p.total, items: p.rows });
                fill_part(&mut self.destinations, v, query, part, now);
            }
            Query::Library(v, _) => {
                let mut part = take!(Library).map(|p| Part {
                    info: p.available_filters,
                    total: p.total_count as usize,
                    items: p.items,
                });
                let mut lacks = false;
                if let Ok(found) = &mut part {
                    lacks = self.library_known.complete(&mut found.items);
                    self.release_kinds.put_on(&mut found.items);
                    if lacks && found.items.iter().all(|i| i.uri.is_local_files()) {
                        // An empty page would be the end of the list.
                        part = Err(Failure::Other);
                    }
                }
                fill_lacking(&mut self.library, v, query, part, now, lacks)
            }
            Query::Profile(n) => self.profiles.fill(n, take!(Profile).map(|p| *p), now),
            Query::Followers(n, _) => page!(People, followers, n),
            Query::RecentArtists(n) => self.recent_artists.fill(n, take!(People).map(|p| p.items), now),
            Query::ProfileActions(n) => self.profile_actions.fill(n, take!(ProfileActions), now),
            Query::ProfilePrivacy => self.profile_privacy.fill(&(), take!(ProfilePrivacy), now),
            Query::AccountSettings => self.account_settings.fill(&(), take!(AccountSettings), now),
            Query::ListShuffles => {
                let all = take!(ListShuffles).map(|all| self.shuffles.arrived(all));
                self.list_shuffles.fill(&(), all, now)
            }
            Query::Following(n, _) => {
                let part = take!(People).map(|p| Part {
                    info: Following::default(),
                    total: paged(p.total, p.items.len()),
                    items: p.items,
                });
                fill_part(&mut self.following, n, query, part, now);
                if let Some(list) = self.following.get_mut(n) {
                    let mut index = Following::default();
                    for (i, p) in list.rows.loaded() {
                        if p.is_artist {
                            index.artists.push(i);
                        } else {
                            index.profiles.push(i);
                            index.people.insert(p.uri.clone());
                        }
                    }
                    index.next = list.rows.next_page();
                    list.info = index;
                }
            }
            Query::PublicPlaylists(n, _) => page!(Playlists, public_playlists, n),
            Query::TopContent(r) => completed!(top_content, r, take!(TopContent), complete_top),
            Query::ShowEpisodes(u, view, _) => page!(ShowEpisodes, show_episodes, &(u.clone(), view.clone())),
            Query::Show(u, _) => {
                let part = take!(Show).map(|mut s| {
                    let items = std::mem::take(&mut s.episodes);
                    Part { total: s.total_episodes as usize, info: *s, items }
                });
                fill_part(&mut self.shows, u, query, part, now)
            }
            Query::BookDetails(u) => self.book_details.fill(u, take!(BookDetails).map(|d| *d), now),
            Query::Audiobook(u, _) => {
                let part = take!(Audiobook).map(|mut b| {
                    let items = std::mem::take(&mut b.chapters);
                    Part { total: b.total_chapters as usize, info: *b, items }
                });
                fill_part(&mut self.audiobooks, u, query, part, now)
            }
            Query::EpisodeSections(u) => self.episode_sections.fill(u, take!(EpisodeSections), now),
            Query::Episode(u) => self.episodes.fill(u, take!(Episode).map(|e| *e), now),
            Query::FriendActivity => {
                let feed = take!(FriendActivity).map(|mut entries| {
                    entries.sort_by_key(|a| (!a.live(0), a.age_ms));
                    crate::Feed { entries, received: now }
                });
                self.friends.fill(&(), feed, now);
            }
            Query::ActivityAudience => self.audience.fill(&(), take!(ActivityAudience), now),
            Query::NowPlaying(u) => self.now_playing.fill(u, take!(NowPlaying).map(|p| *p), now),
            Query::Canvas(u) => self.canvases.fill(u, take!(Canvas), now),
            Query::Shape(u) => self.shapes.fill(u, take!(Shape), now),
            Query::ArtistFacts(u) => self.artist_facts.fill(u, take!(ArtistFacts), now),
            Query::WatchFeed(u, _) => {
                let part = take!(WatchFeed).map(|p| {
                    let total = p.total_count.map(|t| usize::try_from(t).unwrap_or(usize::MAX)).unwrap_or_else(|| {
                        p.next_offset
                            .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
                            .unwrap_or_else(|| query.offset().saturating_add(p.items.len()))
                    });
                    Part { info: (), total, items: p.items }
                });
                fill_part(&mut self.watch_feeds, u, query, part, now)
            }
            Query::Lyrics(u) => self.lyrics.fill(u, take!(Lyrics), now),
            Query::Credits(u) => self.credits.fill(u, take!(Credits), now),
            Query::TrackDetails(u) => self.track_details.fill(u, take!(TrackDetails).map(|found| *found), now),
            Query::Shades(url) => self.shades.fill(url, take!(Shades), now),
            Query::Tint(url) => self.tints.fill(url, take!(Tint), now),
            Query::Saved(uris) => self.saved.answer(uris, take!(Saved)),
            Query::ReleaseKinds(albums) => {
                self.release_kinds.answer(albums, take!(ReleaseKinds));
                for list in self.library.values_mut() {
                    let known = &self.release_kinds.known;
                    let new = |(i, row): (usize, &LibraryItem)| {
                        let kind = known.get(&row.uri).copied().flatten()?;
                        (row.release_kind.is_none() && albums.contains(&row.uri)).then_some((i, kind))
                    };
                    let found: Vec<_> = list.rows.loaded().filter_map(new).collect();
                    for (i, kind) in found {
                        if let Some(row) = list.rows.get_mut(i) {
                            row.release_kind = Some(kind);
                        }
                    }
                }
            }
            Query::Placed => self.placed.answer(take!(Placed), now),
            Query::Mix(u) => {
                self.mixes.fill(u, take!(Mix).map(|m| *m), now);
                self.show_mix(u);
            }
            Query::TrackAudio(songs) => self.audio.answer(songs, take!(TrackAudio), now),
            Query::TrackWaveforms(songs) => self.audio.answer_waveforms(songs, take!(TrackWaveforms), now),
            Query::Concerts(ask) => self.concerts.answer(ask, take!(Concerts), now),
        }
    }

    /// Puts what is known about the mixing of a playlist on its rows. Both can come first.
    pub(crate) fn show_mix(&mut self, playlist: &Uri) {
        let (Some(lens), Some(list)) = (self.mixes.view(playlist).ready(), self.playlists.get_mut(playlist)) else {
            return;
        };
        list.info.mix = lens.mix.clone();
        let rows: HashMap<&str, &PlaylistItemMix> =
            lens.items.iter().filter_map(|(uid, _, mix)| Some((uid.as_deref()?, mix))).collect();
        let plain = PlaylistItemMix::default();
        let of = |row: &PlaylistItem| rows.get(row.uid.as_ref()).copied().unwrap_or(&plain).clone();
        let changed: Vec<_> =
            list.rows.loaded().map(|(i, row)| (i, of(row), &row.mix)).filter(|(_, new, old)| new != *old).collect();
        let changed: Vec<_> = changed.into_iter().map(|(i, new, _)| (i, new)).collect();
        for (index, mix) in changed {
            if let Some(row) = list.rows.get_mut(index) {
                row.mix = mix;
            }
        }
    }

    /// How a playlist is mixed. `None` while nobody knows, also when its page is there already.
    pub fn mixing(&self, playlist: &Uri) -> Option<&PlaylistMix> {
        let page = || self.playlists.view(playlist).ready().map(|list| &list.info.mix);
        let told = |mix: &&PlaylistMix| mix.is_active() || mix.opted_out;
        self.mixes.view(playlist).ready().map(|lens| &lens.mix).or_else(|| page().filter(told))
    }

    /// Shows a playlist as mixed or not before the server has answered.
    pub(crate) fn set_mix(&mut self, playlist: &Uri, mix: PlaylistMix) {
        if let Some(lens) = self.mixes.get_mut(playlist) {
            lens.mix = mix.clone();
        }
        if let Some(list) = self.playlists.get_mut(playlist) {
            list.info.mix = mix;
        }
    }

    /// The address of a row and what is known about its mixing: from the answer about that, or else from the page.
    pub(crate) fn mix_of(&self, playlist: &Uri, uid: &str) -> Option<(&Uri, &PlaylistItemMix)> {
        if let Some(lens) = self.mixes.view(playlist).ready() {
            let (_, uri, mix) = lens.items.iter().find(|row| row.0.as_deref() == Some(uid))?;
            return Some((uri.as_ref()?, mix));
        }
        let list = self.playlists.view(playlist).ready()?;
        list.rows.loaded().find(|(_, row)| row.uid.as_ref() == uid).map(|(_, row)| (row.content.uri(), &row.mix))
    }

    /// What is stored for two songs that follow each other in the list, for a player that knows their rows by other ids.
    pub(crate) fn transition_between(&self, playlist: &Uri, a: &Uri, b: &Uri) -> Option<&TransitionRecipe> {
        if let Some(lens) = self.mixes.view(playlist).ready() {
            return lens.items.windows(2).find_map(|w| {
                (w[0].1.as_ref() == Some(a) && w[1].1.as_ref() == Some(b))
                    .then(|| w[0].2.effective_transition(a, b, &w[1].2))?
            });
        }
        let list = self.playlists.view(playlist).ready()?;
        let rows = || list.rows.loaded();
        rows().zip(rows().skip(1)).find_map(|((i, x), (j, y))| {
            (i + 1 == j && x.content.uri() == a && y.content.uri() == b)
                .then(|| x.mix.effective_transition(a, b, &y.mix))?
        })
    }

    /// The transition that was made for the way out of a row.
    pub(crate) fn transition(&self, playlist: &Uri, uid: &str) -> Option<TransitionRecipe> {
        let list = self.playlists.view(playlist).ready()?;
        let (_, row) = list.rows.loaded().find(|(_, row)| row.uid.as_ref() == uid)?;
        row.mix.transition.clone()
    }

    /// Shows another transition behind a row before the server has answered.
    pub(crate) fn set_transition(&mut self, playlist: &Uri, uid: &str, recipe: Option<&TransitionRecipe>) {
        if let Some(lens) = self.mixes.get_mut(playlist) {
            for (_, _, mix) in lens.items.iter_mut().filter(|(id, ..)| id.as_deref() == Some(uid)) {
                mix.transition = recipe.cloned();
            }
        }
        if let Some(list) = self.playlists.get_mut(playlist) {
            let at = list.rows.loaded().find(|(_, row)| row.uid.as_ref() == uid).map(|(i, _)| i);
            if let Some(row) = at.and_then(|i| list.rows.get_mut(i)) {
                row.mix.transition = recipe.cloned();
            }
        }
    }

    /// The server says that songs were saved or removed, or something else of the library changed.
    pub(crate) fn told_of_library(&mut self, now: f64) {
        self.liked.outdate_all();
        self.liked.values_mut().for_each(|l| l.rows.told(now));
    }

    /// It was taken out of the library here. An answer that cannot describe it does not bring it back.
    pub(crate) fn forget_of_library(&mut self, gone: &[Uri]) {
        gone.iter().for_each(|uri| drop(self.library_known.0.remove(uri)));
    }

    pub(crate) fn told_of_playlist(&mut self, playlist: &Uri, now: f64) {
        self.outdate_playlist(playlist);
        if let Some(list) = self.playlists.get_mut(playlist) {
            list.rows.told(now);
        }
    }

    /// The playlist has changed. What is there stays visible until the new answers are here.
    pub(crate) fn outdate_playlist(&mut self, playlist: &Uri) {
        self.playlists.outdate(playlist);
        self.mixes.outdate(playlist);
    }

    /// Whether the round button beside a song shows a check mark: it is saved, or in one of the own playlists.
    pub fn is_curated(&self, uri: &Uri) -> bool {
        self.is_placed(uri) || self.saved.get(uri) == Some(true)
    }

    /// How many songs the page of Liked Songs has, once it was open. The library of the server counts others, so whoever
    /// knows this number shows it instead.
    pub fn liked_songs(&self) -> Option<u64> {
        self.liked.view(&()).ready().map(|list| list.rows.len() as u64)
    }

    /// How many songs the page of Local Files has, once it was open.
    pub fn local_songs(&self) -> Option<u64> {
        self.collections.view(&crate::feeds::Collection::Local).ready().map(|list| list.rows.len() as u64)
    }

    /// Whether one of the own playlists has it.
    pub fn is_placed(&self, uri: &Uri) -> bool {
        self.placed.songs.contains(&mark(uri))
    }

    /// The open and the remembered lists of places say at once whether `playlist` has `item`.
    pub(crate) fn set_holds(&mut self, item: &Uri, playlist: &Uri, to: bool) {
        for (_, list) in self.destinations.entries_mut().filter(|(view, _)| view.item.as_ref() == Some(item)) {
            let at = list.rows.loaded().find(|(_, place)| place.uri == *playlist).map(|(i, _)| i);
            if let Some(place) = at.and_then(|i| list.rows.get_mut(i)) {
                place.holds = to;
            }
        }
    }

    /// The connection is back, or the user asked to try again.
    pub fn retry(&mut self) {
        each_cache!(self, c => c.retry());
        self.home_sections.values_mut().for_each(|l| l.rows.retry());
        self.search.values_mut().for_each(|l| l.rows.retry());
        self.albums.values_mut().for_each(|l| l.rows.retry());
        self.discographies.values_mut().for_each(|l| l.rows.retry());
        self.playlists.values_mut().for_each(|l| l.rows.retry());
        self.audio.retry();
        self.collections.values_mut().for_each(|l| l.rows.retry());
        self.liked.values_mut().for_each(|l| l.rows.retry());
        self.destinations.values_mut().for_each(|l| l.rows.retry());
        self.library.values_mut().for_each(|l| l.rows.retry());
        self.followers.values_mut().for_each(|l| l.rows.retry());
        self.following.values_mut().for_each(|l| l.rows.retry());
        self.public_playlists.values_mut().for_each(|l| l.rows.retry());
        self.show_episodes.values_mut().for_each(|l| l.rows.retry());
        self.shows.values_mut().for_each(|l| l.rows.retry());
        self.audiobooks.values_mut().for_each(|l| l.rows.retry());
        self.watch_feeds.values_mut().for_each(|l| l.rows.retry());
        self.saved.retry();
        self.release_kinds.retry();
        self.concerts.retry();
    }

    /// A page is opened. What was given up because the server could not describe it gets another try. The library is there
    /// on every page, so it gets one now and then.
    pub(crate) fn opened(&mut self) {
        self.library.opened(Some(OPENED_AGAIN));
        self.library.shown_mut().for_each(|(at, l)| l.rows.opened(at - OPENED_AGAIN));
        self.search.values_mut().for_each(|l| l.rows.opened(f64::INFINITY));
        opened!(self; home home_sections browse browse_pages suggestions recent_searches search_all search albums artists
            artist_saved_songs shelves playlists liked top_content);
        self.saved.retry();
    }

    /// The next time something is shown, it is fetched again.
    pub fn outdate_all(&mut self) {
        each_cache!(self, c => c.outdate_all());
        // The user may not trust what is here, so nothing counts as unchanged.
        self.playlists.values_mut().for_each(|l| l.rows.read_at = f64::NEG_INFINITY);
        self.liked.values_mut().for_each(|l| l.rows.read_at = f64::NEG_INFINITY);
        self.saved.forget();
        self.concerts.outdate_all();
        self.retry();
    }

    /// Frees what no page has shown for a while. Called now and then.
    pub fn sweep(&mut self, now: f64, drawn_at: f64) {
        each_cache!(self, c => c.sweep(now, drawn_at));
        self.concerts.sweep(now, drawn_at);
    }

    pub fn lyrics_of(&self, track: &Uri) -> View<'_, Lyrics> {
        self.lyrics.view(track)
    }
}

/// Something that the server may have and not be able to describe.
trait Described: Clone {
    fn uri(&self) -> &Uri;
    fn is_incomplete(&self) -> bool;
}

macro_rules! described {
    ($($kind:ty)*) => { $(impl Described for $kind {
        fn uri(&self) -> &Uri {
            &self.uri
        }
        fn is_incomplete(&self) -> bool {
            self.incomplete
        }
    })* };
}
described!(EntityCard BrowseCategory RecentSearchItem Track);

impl Described for SearchTopResult {
    fn uri(&self) -> &Uri {
        match self {
            Self::Track(track) => &track.uri,
            Self::Entity(card) => &card.uri,
        }
    }
    fn is_incomplete(&self) -> bool {
        match self {
            Self::Track(track) => track.incomplete,
            Self::Entity(card) => card.incomplete,
        }
    }
}

type Known<'a, T> = HashMap<&'a Uri, &'a T>;

fn known<'a, T: Described + 'a>(rows: impl IntoIterator<Item = &'a T>) -> Known<'a, T> {
    rows.into_iter().filter(|row| !row.is_incomplete()).map(|row| (row.uri(), row)).collect()
}

/// Puts what is `known` in place of what the server could not describe, and drops the rest. When nothing is left the
/// list stays as it was `before`. True when something was dropped.
fn complete<T: Described>(rows: &mut Vec<T>, known: &Known<T>, before: &[T]) -> bool {
    let count = rows.len();
    rows.retain_mut(|row| {
        if row.is_incomplete() {
            let Some(old) = known.get(row.uri()) else { return false };
            *row = (*old).clone();
        }
        true
    });
    let lost = rows.len() < count;
    if lost && rows.is_empty() {
        rows.extend_from_slice(before);
    }
    lost
}

/// Like [`complete`], for a list that is known from its own last answer.
fn complete_list<T: Described>(rows: &mut Vec<T>, before: Option<&Vec<T>>) -> bool {
    let before = before.map(Vec::as_slice).unwrap_or_default();
    rows.iter().any(T::is_incomplete) && complete(rows, &known(before), before)
}

fn complete_rows<I, T: Described>(rows: &mut Vec<T>, before: Option<&Listing<I, T>>) -> bool {
    let before = before.into_iter().flat_map(|list| list.rows.loaded()).map(|(_, row)| row);
    rows.iter().any(T::is_incomplete) && complete(rows, &known(before), &[])
}

/// Gives the cards that are missing their places among the others.
fn put_missing(section: &mut HomeSection) {
    for (at, uri) in std::mem::take(&mut section.missing) {
        let card = EntityCard { uri, incomplete: true, ..Default::default() };
        section.items.insert(at.min(section.items.len()), card);
    }
}

/// Puts the cards that the server could not describe back in their places, as the page before had them. True when one
/// of them is nowhere.
fn complete_home(page: &mut HomePage, before: Option<&HomePage>) -> bool {
    if page.sections.iter().all(|s| s.missing.is_empty()) {
        return false;
    }
    let sections = before.map(|b| b.sections.as_slice()).unwrap_or_default();
    let known = known(sections.iter().flat_map(|s| &s.items));
    let mut lost = false;
    for section in &mut page.sections {
        put_missing(section);
        let same = sections.iter().find(|old| old.uri.is_some() && old.uri == section.uri);
        lost |= complete(&mut section.items, &known, same.map(|old| old.items.as_slice()).unwrap_or_default());
    }
    lost
}

fn complete_browse(page: &mut BrowsePage, before: Option<&BrowsePage>) -> bool {
    let sections = before.map(|b| b.sections.as_slice()).unwrap_or_default();
    let cards = known(sections.iter().flat_map(|s| &s.items));
    let tiles = known(sections.iter().flat_map(|s| &s.subcategories));
    let mut lost = false;
    for section in &mut page.sections {
        let same = sections.iter().find(|old| old.uri.is_some() && old.uri == section.uri);
        lost |= complete(&mut section.items, &cards, same.map(|s| s.items.as_slice()).unwrap_or_default());
        lost |=
            complete(&mut section.subcategories, &tiles, same.map(|s| s.subcategories.as_slice()).unwrap_or_default());
    }
    lost
}

fn complete_search(found: &mut SearchResults, before: Option<&SearchResults>) -> bool {
    fn groups(r: &SearchResults) -> [&Vec<EntityCard>; 9] {
        [
            &r.albums,
            &r.artists,
            &r.playlists,
            &r.profiles,
            &r.podcasts,
            &r.audiobooks,
            &r.episodes,
            &r.authors,
            &r.genres,
        ]
        .map(|page| &page.items)
    }
    fn all(r: &SearchResults) -> impl Iterator<Item = &EntityCard> {
        let shelves = r.sections.iter().flat_map(|s| &s.items);
        r.top_results.iter().chain(shelves).chain(groups(r).into_iter().flatten())
    }
    if !all(found).any(|card| card.incomplete) && !found.tracks.items.iter().any(|song| song.incomplete) {
        return false;
    }
    let cards = known(before.into_iter().flat_map(all));
    // A shelf stands behind so many results, and some of those may go. If all do, the ones from before take their place.
    let stays: Vec<bool> = found.top_results.iter().map(|c| !c.incomplete || cards.contains_key(&c.uri)).collect();
    for section in found.sections.iter_mut().filter(|_| stays.contains(&true)) {
        section.after = stays[..section.after.min(stays.len())].iter().filter(|stays| **stays).count();
    }
    let top = before.map(|b| b.top_results.as_slice()).unwrap_or_default();
    let mut lost = complete(&mut found.top_results, &cards, top);
    found.top_result = found.top_results.first().map(SearchTopResult::from);
    for section in &mut found.sections {
        let shelves = before.map(|b| b.sections.as_slice()).unwrap_or_default();
        let same = |old: &&SearchSection| old.section_type == section.section_type && old.title == section.title;
        let old = shelves.iter().find(same).map(|old| old.items.as_slice()).unwrap_or_default();
        lost |= complete(&mut section.items, &cards, old);
    }
    found.sections.retain(|section| !section.items.is_empty());
    lost |= complete_list(&mut found.tracks.items, before.map(|b| &b.tracks.items));
    let old = before.map(groups);
    let SearchResults { albums, artists, playlists, profiles, podcasts, audiobooks, episodes, authors, genres, .. } =
        found;
    let new = [albums, artists, playlists, profiles, podcasts, audiobooks, episodes, authors, genres];
    for (i, page) in new.into_iter().enumerate() {
        lost |= complete(&mut page.items, &cards, old.map(|old| old[i].as_slice()).unwrap_or_default());
    }
    lost
}

fn complete_top(top: &mut TopContent, before: Option<&TopContent>) -> bool {
    let songs = complete_list(&mut top.tracks.items, before.map(|b| &b.tracks.items));
    complete_list(&mut top.artists.items, before.map(|b| &b.artists.items)) || songs
}

fn complete_artist(artist: &mut crate::music::ArtistDetails, before: Option<&crate::music::ArtistDetails>) -> bool {
    let mut lost = complete_list(&mut artist.artist.top_tracks, before.map(|b| &b.artist.top_tracks));
    macro_rules! cards {
        ($($($list:ident).+),*) => { $(lost |= complete_list(&mut artist.$($list).+, before.map(|b| &b.$($list).+));)* };
    }
    cards!(artist.appears_on, artist.featuring, artist.related_artists, discovered, playlists, videos, other_videos);
    lost
}

fn song_of_row(row: &PlaylistItem) -> Option<&Track> {
    row.content.as_track()
}

fn song_itself(song: &Track) -> Option<&Track> {
    Some(song)
}

/// Songs that the server could not describe stay as they were `before`. True if there was one.
fn complete_songs<T, K: Eq + std::hash::Hash>(
    items: &mut [T],
    before: Option<&Rows<T>>,
    key: impl Fn(&T) -> K,
    song: impl Fn(&T) -> Option<&Track>,
    put: impl Fn(&mut T, &T),
) -> bool {
    let lacks = |row: &T| song(row).is_some_and(|song| song.incomplete);
    if !items.iter().any(lacks) {
        return false;
    }
    let rows = before.into_iter().flat_map(|rows| rows.loaded());
    let known: HashMap<K, &T> = rows.filter(|(_, row)| !lacks(row)).map(|(_, row)| (key(row), row)).collect();
    for row in items.iter_mut().filter(|row| lacks(row)) {
        if let Some(old) = known.get(&key(row)) {
            put(row, old);
        }
    }
    true
}

fn tab_rows(r: SearchResults, tab: SearchTab) -> (Option<u64>, Vec<SearchTopResult>) {
    let page = match tab {
        SearchTab::All => return (None, r.top_result.into_iter().collect()),
        SearchTab::Tracks => {
            let rows = r.tracks.items.into_iter().map(|t| SearchTopResult::Track(Box::new(t)));
            return (r.tracks.total, rows.collect());
        }
        SearchTab::Albums => r.albums,
        SearchTab::Artists => r.artists,
        SearchTab::Playlists => r.playlists,
        SearchTab::Profiles => r.profiles,
        SearchTab::Podcasts => r.podcasts,
        SearchTab::Audiobooks => r.audiobooks,
        SearchTab::Episodes => r.episodes,
        SearchTab::Authors => r.authors,
        SearchTab::Genres => r.genres,
    };
    (page.total, page.items.into_iter().map(|c| SearchTopResult::Entity(Box::new(c))).collect())
}

/// A song as a number, to remember many of them in little space.
pub fn mark(uri: &Uri) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    gravify_model::local::respelled(uri).as_str().hash(&mut hasher);
    hasher.finish()
}

/// Seconds until the playlists are looked through again after that has failed. Twice as long after each failure.
const PLACED_AGAIN: f64 = 60.0;
const PLACED_AGAIN_MOST: f64 = 3600.0;

/// The songs in the own playlists. They are asked for in the background, a moment after something has changed.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    songs: Arc<HashSet<u64>>,
    due: Option<f64>,
    asked: bool,
    /// Failures in a row, and until when nothing is asked because of the last one.
    failures: u32,
    rests: f64,
}

impl Placed {
    pub(crate) fn ask_at(&mut self, at: f64) {
        let at = at.max(self.rests);
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// When the next question is due.
    pub(crate) fn due(&self) -> Option<f64> {
        self.due.filter(|_| !self.asked)
    }

    pub(crate) fn take_query(&mut self, now: f64) -> Option<Query> {
        self.due().filter(|due| *due <= now)?;
        (self.asked, self.due) = (true, None);
        Some(Query::Placed)
    }

    /// Put into a playlist just now. The answer to the next question says the same.
    pub(crate) fn add(&mut self, uris: &[Uri]) {
        Arc::make_mut(&mut self.songs).extend(uris.iter().map(mark));
    }

    pub(crate) fn set(&mut self, uri: &Uri, to: bool) {
        if to {
            self.add(std::slice::from_ref(uri));
        } else if self.songs.contains(&mark(uri)) {
            Arc::make_mut(&mut self.songs).remove(&mark(uri));
        }
    }

    fn answer(&mut self, songs: Result<Arc<HashSet<u64>>, Failure>, now: f64) {
        self.asked = false;
        let failure = match songs {
            Ok(songs) => {
                (self.songs, self.failures, self.rests) = (songs, 0, 0.0);
                return;
            }
            // The next sign-in asks again.
            Err(Failure::SignedOut) => return,
            Err(failure) => failure,
        };
        let wait = (PLACED_AGAIN * 2f64.powi(self.failures.min(10) as i32)).min(PLACED_AGAIN_MOST);
        self.failures += 1;
        self.rests = now + wait.max(rest(failure));
        // What was due before then waits as well.
        self.due = Some(self.rests);
    }
}

/// Whether saved albums are singles, EPs or compilations. The library does not say it, so it is asked for on the side.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReleaseKinds {
    /// `None` when the server does not say, or was asked and has not answered.
    known: HashMap<Uri, Option<ReleaseKind>>,
    wanted: Vec<Uri>,
    /// Not asked for again before the connection comes back.
    failed: Vec<Uri>,
}

/// The rows of the library as the server last described them, for the times when it cannot.
#[derive(Clone, Debug, Default)]
pub struct LibraryKnown(HashMap<Uri, LibraryItem>);

/// More than most libraries have, and a few megabytes at most.
const LIBRARY_KNOWN: usize = 5_000;

impl LibraryKnown {
    fn learn(&mut self, items: &[LibraryItem]) {
        for item in items.iter().filter(|i| !i.incomplete) {
            if self.0.len() < LIBRARY_KNOWN || self.0.contains_key(&item.uri) {
                self.0.insert(item.uri.clone(), item.clone());
            }
        }
    }

    /// The rows of the last start. Those without a name are of no use, and of the others nobody knows more so far.
    fn seed(&mut self, items: &mut Vec<LibraryItem>) {
        self.complete(items);
        for item in items.iter_mut().filter(|i| i.incomplete) {
            item.incomplete = false;
            self.0.entry(item.uri.clone()).or_insert_with(|| item.clone());
        }
    }

    /// Fills the rows the server could not describe with what it said before. True if there was such a row.
    fn complete(&mut self, items: &mut Vec<LibraryItem>) -> bool {
        self.learn(items);
        let mut lacks = false;
        items.retain_mut(|item| {
            if !item.incomplete {
                return true;
            }
            lacks = true;
            if let Some(known) = self.0.get(&item.uri) {
                // Where it is in the list is in the answer all the same, and a name may come from elsewhere.
                *item = LibraryItem {
                    pinned: item.pinned,
                    folder_depth: item.folder_depth,
                    added_at: item.added_at.take().or_else(|| known.added_at.clone()),
                    played_at: item.played_at.take().or_else(|| known.played_at.clone()),
                    name: if item.name.is_empty() { known.name.clone() } else { item.name.clone() },
                    ..known.clone()
                };
            }
            !item.name.is_empty()
        });
        lacks
    }
}

const RELEASE_KINDS_BATCH: usize = 100;

impl ReleaseKinds {
    fn put_on(&mut self, items: &mut [LibraryItem]) {
        for item in items.iter_mut().filter(|i| i.kind == LibraryItemKind::Album && i.release_kind.is_none()) {
            item.release_kind = *self.known.entry(item.uri.clone()).or_insert_with(|| {
                self.wanted.push(item.uri.clone());
                None
            });
        }
    }

    /// From the last start, so that the page of the server does not call an EP an album again.
    fn learn(&mut self, items: &[LibraryItem]) {
        self.known.extend(items.iter().filter_map(|i| Some((i.uri.clone(), Some(i.release_kind?)))));
    }

    pub(crate) fn take_queries(&mut self) -> Vec<Query> {
        let wanted = std::mem::take(&mut self.wanted);
        wanted.chunks(RELEASE_KINDS_BATCH).map(|c| Query::ReleaseKinds(c.into())).collect()
    }

    fn answer(&mut self, asked: &[Uri], answer: Result<HashMap<Uri, ReleaseKind>, Failure>) {
        match answer {
            Ok(found) => self.known.extend(found.into_iter().map(|(uri, kind)| (uri, Some(kind)))),
            Err(_) => self.failed.extend(asked.iter().cloned()),
        }
    }

    fn retry(&mut self) {
        self.wanted.append(&mut self.failed);
    }
}

/// Which items are in the library or followed. Rows ask for theirs, and many are asked for in one request.
#[derive(Clone, Debug, Default)]
pub struct Saved {
    known: HashMap<Uri, (bool, u64)>,
    /// What was known before something changed. It is shown until the new answer is here.
    before: HashMap<Uri, (bool, u64)>,
    /// Set here and not confirmed by the server yet, with the number of changes on their way.
    changing: HashMap<Uri, (bool, u32)>,
    wanted: Vec<Uri>,
    /// In-flight or queued queries and the generation at which they were requested.
    asked: HashMap<Uri, u64>,
    failed: HashMap<Uri, u64>,
    generation: u64,
    seq: u64,
}

const SAVED_BATCH: usize = 50;

/// Tempo, key (`222`) and waveforms (`237`) of songs, asked separately so waveforms are only fetched when needed.
#[derive(Clone, Debug, Default)]
pub struct Audio {
    /// `None` when the server knows nothing about the song's tempo/key.
    known: HashMap<Uri, Option<Arc<TrackAudioInfo>>>,
    /// Songs whose tempo and key were answered, also when there are none.
    answered: HashSet<Uri>,
    asked: HashSet<Uri>,
    wanted: Vec<Uri>,
    /// Tracks whose `237` waveform has been answered (present or absent).
    waveforms_known: HashSet<Uri>,
    waveforms_asked: HashSet<Uri>,
    waveforms_wanted: Vec<Uri>,
    /// Songs whose waveform only the player wanted, the newest last.
    played: VecDeque<Uri>,
    /// Of both questions, tempo and waveform.
    failed: [Failed; 2],
    by_ear: ByEar,
    /// Goes up with answers about tempo and key.
    pub revision: u64,
    /// When it did so last.
    revised: f64,
}

/// Songs whose question failed. They are asked for again after a while, each time later, and in the end only when the
/// connection comes back.
#[derive(Clone, Debug, Default)]
struct Failed {
    songs: Vec<Uri>,
    in_a_row: u32,
    until: Option<f64>,
}

impl Failed {
    fn add(&mut self, songs: &[Uri], failure: Failure, now: f64) {
        self.songs.extend(songs.iter().cloned());
        self.in_a_row += 1;
        let wait = pause(failure, self.in_a_row);
        if wait.is_finite() && self.in_a_row <= AUDIO_TRIES {
            self.until = Some(self.until.map_or(now + wait, |until| until.max(now + wait)));
        }
    }

    fn over(&mut self, now: f64) -> Vec<Uri> {
        self.until.take_if(|until| *until <= now).map(|_| std::mem::take(&mut self.songs)).unwrap_or_default()
    }
}

/// Songs in one question about tempo and key.
pub const AUDIO_BATCH: usize = 100;
const AUDIO_TRIES: u32 = 5;
const AUDIO_MOST: usize = 1000;
/// So many waveforms are kept for the player. Of the others only the outline is.
const PLAYED_MOST: usize = 4;
/// Songs of this PC come one by one. A list is put into another order for some of them together, after so many seconds.
const TOGETHER: f64 = 2.0;
/// So many of them are remembered.
const OURS_MOST: usize = 20_000;

impl Audio {
    pub fn get(&self, song: &Uri) -> Option<&Arc<TrackAudioInfo>> {
        self.known.get(song)?.as_ref()
    }

    /// A number to put songs in order by tempo, or by key: neighbours in it go well together. For a worker, there are a
    /// thousand at most.
    pub fn ranks(&self, by: crate::music::Sort) -> HashMap<Uri, u64> {
        let rank = |info: &TrackAudioInfo| match by {
            crate::music::Sort::Key => {
                let key = gravify_model::key_tempo::PitchKey::from_musical(info.shown_key()?.0)?;
                let place: u64 = key.camelot().trim_end_matches(['A', 'B']).parse().ok()?;
                Some(place * 2 + u64::from(!key.minor))
            }
            _ => info.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.).map(|bpm| (bpm * 100.).round() as u64),
        };
        self.known.iter().filter_map(|(song, info)| Some((song.clone(), rank(info.as_ref()?)?))).collect()
    }

    /// Nobody has asked for this song's tempo/key (`222`) yet.
    pub fn misses(&self, song: &Uri) -> bool {
        matches!(song.kind(), UriKind::Track | UriKind::Local)
            && !self.asked.contains(song)
            && !self.answered.contains(song)
            && !self.failed[0].songs.contains(song)
    }

    /// Nobody has asked for this song's 3-band waveform (`237`) yet.
    pub fn misses_waveform(&self, song: &Uri) -> bool {
        matches!(song.kind(), UriKind::Track | UriKind::Local)
            && !self.waveforms_known.contains(song)
            && !self.waveforms_asked.contains(song)
            && !self.failed[1].songs.contains(song)
            && !self.get(song).is_some_and(|i| i.waveform.is_some())
    }

    pub fn want(&mut self, songs: &[Uri]) {
        for song in songs {
            if self.misses(song) && self.asked.insert(song.clone()) {
                match is_ours(song) {
                    true => self.by_ear.want(Query::TrackAudio([song.clone()].into()), songs.len()),
                    false => self.wanted.push(song.clone()),
                }
            } else if songs.len() == 1 && is_ours(song) {
                self.by_ear.hurry(song);
            }
        }
    }

    /// It was asked for and the answer is not here.
    pub fn is_asked(&self, song: &Uri) -> bool {
        self.asked.contains(song)
    }

    /// Since when this PC listens to a song to find its tempo and key.
    pub fn listens_since(&self, song: &Uri) -> Option<f64> {
        self.by_ear.since(song)
    }

    /// The list that wanted to know about many songs is gone. The rows of the next one ask again.
    pub(crate) fn let_go(&mut self) {
        let left = self.by_ear.let_go();
        // What was heard since the last order was made.
        self.revision += u64::from(!left.is_empty());
        for question in left {
            match question {
                Query::TrackAudio(songs) => self.asked.retain(|song| !songs.contains(song)),
                Query::TrackWaveforms(songs) => self.waveforms_asked.retain(|song| !songs.contains(song)),
                _ => {}
            }
        }
    }

    /// Forgets the songs of this PC behind which there is another file now. `is_other` also hears whether anything is
    /// known about the song.
    pub(crate) fn files_changed(&mut self, is_other: impl Fn(&Uri, bool) -> bool) {
        let ours = self.answered.iter().chain(&self.waveforms_known).filter(|song| is_ours(song));
        let other: Vec<Uri> = ours.filter(|song| is_other(song, self.get(song).is_some())).cloned().collect();
        for song in &other {
            self.known.remove(song);
            self.answered.remove(song);
            self.waveforms_known.remove(song);
        }
        self.revision += u64::from(!other.is_empty());
    }

    pub fn want_waveforms(&mut self, songs: &[Uri]) {
        for song in songs {
            if self.misses_waveform(song) && self.waveforms_asked.insert(song.clone()) {
                match is_ours(song) {
                    true => self.by_ear.want(Query::TrackWaveforms([song.clone()].into()), songs.len()),
                    false => self.waveforms_wanted.push(song.clone()),
                }
            }
        }
    }

    /// What a transition is made of: tempo, key and the outline of the waveform.
    pub(crate) fn want_outlines(&mut self, songs: &[&Uri]) {
        for song in songs.iter().copied() {
            self.want(std::slice::from_ref(song));
            if self.get(song).is_none_or(|i| i.outline.is_none()) && self.misses_waveform(song) {
                self.want_waveforms(std::slice::from_ref(song));
                self.played.push_back(song.clone());
            }
        }
        while self.played.len() > PLAYED_MOST {
            let Some(song) = self.played.pop_front() else { return };
            if let Some(Some(info)) = self.known.get_mut(&song) {
                *info = Arc::new(info.without_waveform());
                self.waveforms_known.remove(&song);
            }
        }
    }

    /// When something that failed is asked for again.
    pub(crate) fn due(&self) -> Option<f64> {
        self.failed.iter().filter_map(|f| f.until).min_by(f64::total_cmp)
    }

    pub fn take_queries(&mut self, now: f64) -> Vec<Query> {
        let [tempo, waveforms] = &mut self.failed;
        let (tempo, waveforms) = (tempo.over(now), waveforms.over(now));
        self.want(&tempo);
        self.want_waveforms(&waveforms);
        let mut out: Vec<Query> =
            std::mem::take(&mut self.wanted).chunks(AUDIO_BATCH).map(|c| Query::TrackAudio(c.into())).collect();
        out.extend(
            std::mem::take(&mut self.waveforms_wanted).chunks(AUDIO_BATCH).map(|c| Query::TrackWaveforms(c.into())),
        );
        out.extend(self.by_ear.take(now));
        out
    }

    fn make_room(&mut self, more: usize) {
        let ours = self.known.keys().filter(|song| is_ours(song)).count();
        let waves = self.waveforms_known.iter().filter(|song| is_ours(song)).count();
        if self.known.len() - ours + waves + more > AUDIO_MOST {
            // The rows on screen ask again. Tempo and key of songs that somebody had to listen to stay, they are small.
            let keep = |song: &Uri| is_ours(song) && ours < OURS_MOST;
            self.known.retain(|song, info| {
                if let Some(info) = info.as_mut().filter(|info| info.waveform.is_some()) {
                    *info = Arc::new(info.without_waveform());
                }
                keep(song)
            });
            self.answered.retain(keep);
            self.waveforms_known.clear();
        }
    }

    fn answer(&mut self, asked: &[Uri], answer: Result<Vec<(Uri, TrackAudioInfo)>, Failure>, now: f64) {
        for song in asked {
            self.asked.remove(song);
        }
        let ours = asked.iter().all(is_ours);
        if ours {
            self.by_ear.answered(&Query::TrackAudio(asked.into()));
        }
        let found = match answer {
            Ok(found) => found,
            // No connection makes that better.
            Err(_) if ours => Vec::new(),
            Err(failure) => return self.failed[0].add(asked, failure, now),
        };
        if !ours {
            self.failed[0].in_a_row = 0;
        }
        if !ours || self.by_ear.is_done() || now - self.revised >= TOGETHER {
            self.revision += 1;
            self.revised = now;
        }
        self.make_room(asked.len());
        for song in asked {
            self.answered.insert(song.clone());
            self.known.entry(song.clone()).or_insert(None);
        }
        for (song, info) in found {
            let mut merged = self.known.get(&song).and_then(|x| x.as_ref()).map(|x| (**x).clone()).unwrap_or_default();
            if info.bpm.is_some() {
                merged.set_bpm(info.bpm);
            }
            if info.key.is_some() || info.key_guess.is_some() {
                (merged.key, merged.key_guess) = (info.key, info.key_guess);
            }
            if let Some(wave) = info.waveform {
                merged.set_waveform(wave);
                self.waveforms_known.insert(song.clone());
            }
            self.known.insert(song, Some(Arc::new(merged)));
        }
    }

    fn answer_waveforms(
        &mut self,
        asked: &[Uri],
        answer: Result<Vec<(Uri, gravify_model::ThreeBandWaveform)>, Failure>,
        now: f64,
    ) {
        for song in asked {
            self.waveforms_asked.remove(song);
        }
        let ours = asked.iter().all(is_ours);
        if ours {
            self.by_ear.answered(&Query::TrackWaveforms(asked.into()));
        }
        let found = match answer {
            Ok(found) => found,
            Err(_) if ours => Vec::new(),
            Err(failure) => return self.failed[1].add(asked, failure, now),
        };
        if !ours {
            self.failed[1].in_a_row = 0;
        }
        self.make_room(asked.len());
        self.waveforms_known.extend(asked.iter().cloned());
        for (song, wf) in found {
            let mut merged = self.known.get(&song).and_then(|x| x.as_ref()).map(|x| (**x).clone()).unwrap_or_default();
            merged.set_waveform(wf);
            self.known.insert(song, Some(Arc::new(merged)));
        }
    }

    fn retry(&mut self) {
        self.failed = Default::default();
        self.known.retain(|_, info| info.is_some());
        let known = &self.known;
        let tempo = |i: &Arc<TrackAudioInfo>| i.bpm.is_some() || i.key.is_some();
        self.answered.retain(|u| known.get(u).and_then(|x| x.as_ref()).is_some_and(tempo));
        self.waveforms_known.retain(|u| known.get(u).and_then(|x| x.as_ref()).is_some_and(|i| i.waveform.is_some()));
    }
}
const SAVED_MOST: usize = 4096;

fn trim_oldest<V>(map: &mut HashMap<Uri, V>, seq_of: impl Fn(&V) -> u64) {
    if map.len() < SAVED_MOST {
        return;
    }
    let drop = (map.len() - SAVED_MOST + SAVED_MOST / 8).min(map.len());
    let mut order: Vec<(u64, Uri)> = map.iter().map(|(k, v)| (seq_of(v), k.clone())).collect();
    if drop < order.len() {
        order.select_nth_unstable_by_key(drop, |(s, _)| *s);
    }
    for (_, k) in order.into_iter().take(drop) {
        map.remove(&k);
    }
}

impl Saved {
    pub fn get(&self, uri: &Uri) -> Option<bool> {
        let known = || self.known.get(uri).or_else(|| self.before.get(uri)).map(|(v, _)| *v);
        self.changing.get(uri).map(|(v, _)| *v).or_else(known)
    }

    pub fn want(&mut self, uris: &[Uri]) {
        for u in uris {
            if !self.known.contains_key(u) && !self.failed.contains_key(u) && !self.asked.contains_key(u) {
                self.asked.insert(u.clone(), self.generation);
                self.wanted.push(u.clone());
            }
        }
    }

    /// The questions that have come together since the last call.
    pub fn take_queries(&mut self) -> Vec<Query> {
        // Songs of a PC are looked up in another place, and one place may answer when the other does not.
        let (local, others): (Vec<Uri>, Vec<Uri>) =
            std::mem::take(&mut self.wanted).into_iter().partition(|u| u.kind() == UriKind::Local);
        [others, local].iter().flat_map(|all| all.chunks(SAVED_BATCH)).map(|c| Query::Saved(c.into())).collect()
    }

    fn insert_known(&mut self, uri: Uri, value: bool) {
        self.seq = self.seq.wrapping_add(1);
        if !self.known.contains_key(&uri) {
            trim_oldest(&mut self.known, |(_, s)| *s);
        }
        self.before.remove(&uri);
        self.known.insert(uri, (value, self.seq));
    }

    fn insert_failed(&mut self, uri: Uri) {
        self.seq = self.seq.wrapping_add(1);
        if !self.failed.contains_key(&uri) {
            trim_oldest(&mut self.failed, |s| *s);
        }
        self.failed.insert(uri, self.seq);
    }

    fn answer(&mut self, asked: &[Uri], answer: Result<Vec<(Uri, bool)>, Failure>) {
        let mut active = HashSet::new();
        for u in asked {
            if self.asked.remove(u) == Some(self.generation) {
                active.insert(u.clone());
            }
        }
        if active.is_empty() {
            return;
        }
        match answer {
            Ok(list) => {
                for (u, v) in list {
                    if active.remove(&u) {
                        self.insert_known(u, v);
                    }
                }
                for missing in active {
                    self.insert_failed(missing);
                }
            }
            Err(_) => {
                for u in active {
                    self.insert_failed(u);
                }
            }
        }
    }

    pub fn set(&mut self, uri: &Uri, to: bool) {
        let n = self.changing.get(uri).map_or(0, |(_, n)| *n);
        self.changing.insert(uri.clone(), (to, n.saturating_add(1)));
    }

    /// The server has answered one change. The last answer decides what stays.
    pub fn settled(&mut self, uri: &Uri, to: bool, ok: bool) {
        let present = if let Some((_, n)) = self.changing.get_mut(uri) {
            *n -= 1;
            if *n == 0 {
                self.changing.remove(uri);
            }
            true
        } else {
            false
        };
        if present && ok {
            self.insert_known(uri.clone(), to);
        }
    }

    /// The library changed on another device. The marks stay until the server has said what is different.
    pub(crate) fn outdate(&mut self) {
        let mut before = std::mem::take(&mut self.before);
        before.extend(self.known.drain());
        trim_oldest(&mut before, |(_, s)| *s);
        self.forget();
        self.before = before;
    }

    /// Nobody can say what is true now.
    pub fn forget(&mut self) {
        self.known.clear();
        self.before.clear();
        self.failed.clear();
        self.generation = self.generation.wrapping_add(1);
        for u in &self.wanted {
            self.asked.insert(u.clone(), self.generation);
        }
    }

    fn retry(&mut self) {
        self.failed.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_home_sections_do_not_create_missing_pages() {
        let mut store = Store::default();
        let uri = Uri::from_api("spotify:section:demo").unwrap();
        let q = Query::HomeSection(uri.clone(), 0);
        assert!(store.want(&q, 0.));
        let section =
            HomeSection { items: vec![EntityCard::default(); 10], total_count: Some(35), ..Default::default() };
        store.answer(&q, Ok(Answer::HomeSection(section)), 0.);
        assert_eq!(store.home_sections.view(&uri).ready().unwrap().rows.len(), 10);
        assert!(store.want_rows(&q, 10..30, 1.).is_empty());
    }

    #[test]
    fn a_library_the_server_cannot_describe_keeps_the_rows_it_had() {
        let row = |id: &str, name: &str| LibraryItem {
            uri: Uri::playlist(id),
            kind: LibraryItemKind::Playlist,
            name: name.into(),
            subtitle: "Mira".into(),
            incomplete: name.is_empty(),
            ..Default::default()
        };
        let page =
            |items: Vec<LibraryItem>| Ok(Answer::Library(LibraryPage { total_count: 3, items, ..Default::default() }));
        let (mut s, all) = (Store::default(), LibraryView::default());
        let only = LibraryView { filters: vec![LibraryFilter::Playlists], ..Default::default() };
        let names = |s: &Store, view: &LibraryView| -> Vec<String> {
            let list = s.library.view(view).ready().unwrap();
            list.rows.loaded().map(|(_, r)| format!("{} {}", r.name, r.subtitle)).collect()
        };
        let q = Query::Library(all.clone(), 0);
        assert!(s.want(&q, 0.));
        s.answer(&q, page(vec![row("a", "Rain"), row("b", "Sun"), row("c", "Fog")]), 0.);
        assert_eq!(s.take_due(), None);

        // Half an answer, in another order. What is there stays, and the new order counts.
        assert!(s.want(&q, 40.));
        let pinned = LibraryItem { pinned: true, ..row("c", "") };
        s.answer(&q, page(vec![pinned, row("a", ""), row("b", "Sun")]), 40.);
        assert_eq!(names(&s, &all), ["Fog Mira", "Rain Mira", "Sun Mira"]);
        assert!(s.library.view(&all).ready().unwrap().rows.get(0).unwrap().pinned);
        // It is asked for again soon, and each time later, also when nobody moves the mouse.
        assert!(!s.want(&q, 41.));
        assert_eq!(s.take_due(), Some(42.));
        assert!(s.want(&q, 42.));
        s.answer(&q, page(vec![row("c", ""), row("a", ""), row("b", "")]), 42.);
        assert_eq!(names(&s, &all).len(), 3);
        assert!(!s.want(&q, 45.) && s.want(&q, 46.));
        s.take_due();
        s.answer(&q, page(vec![row("a", "Rain"), row("b", "Sun"), row("c", "Mist")]), 46.);
        assert!(!s.want(&q, 60.));
        assert_eq!(s.take_due(), None);

        // Another view that was not open before. One row nobody knows has no place.
        let q = Query::Library(only.clone(), 0);
        assert!(s.want(&q, 100.));
        s.answer(&q, page(vec![row("c", ""), row("new", ""), row("a", "")]), 100.);
        assert_eq!(names(&s, &only), ["Mist Mira", "Rain Mira"]);
    }

    /// Rows of a library that begin at `from`. Those without a name are the ones the server cannot describe.
    fn shelf(from: usize, total: u64, names: &[&str]) -> Result<Answer, Failure> {
        let row = |(i, name): (usize, &&str)| LibraryItem {
            uri: Uri::playlist(&(from + i).to_string()),
            kind: LibraryItemKind::Playlist,
            name: (*name).into(),
            incomplete: name.is_empty(),
            ..Default::default()
        };
        let items = names.iter().enumerate().map(row).collect();
        Ok(Answer::Library(LibraryPage { total_count: total, items, ..Default::default() }))
    }

    fn shelf_names(s: &Store) -> Vec<(usize, String)> {
        let list = s.library.view(&Default::default()).ready().unwrap();
        list.rows.loaded().map(|(i, r)| (i, r.name.to_string())).collect()
    }

    #[test]
    fn a_later_page_of_the_library_that_nobody_knows_comes_when_the_server_is_back() {
        let mut s = Store::default();
        let q = Query::Library(Default::default(), 0);
        let whole = |page: &Query| shelf(page.offset(), 120, &["x"; 50][..50.min(120 - page.offset())]);
        assert!(s.want(&q, 0.));
        s.answer(&q, whole(&q), 0.);
        let pages = s.want_rows(&q, 40..120, 0.);
        assert_eq!(pages.iter().map(Query::offset).collect::<Vec<_>>(), [50, 100]);
        s.answer(&pages[1], whole(&pages[1]), 0.);
        s.answer(&pages[0], shelf(50, 120, &[""; 50]), 0.);
        let rows = |s: &Store| s.library.view(&Default::default()).ready().unwrap().rows.len();
        assert_eq!((rows(&s), shelf_names(&s).len()), (120, 70), "nothing behind it goes away");
        let mut now = 0.;
        while shelf_names(&s).len() < 120 && now < 10. {
            let pages = s.want_rows(&q, 40..120, now);
            now = s.take_due().filter(|_| pages.is_empty()).unwrap_or(now + 0.1);
            pages.iter().for_each(|page| s.answer(page, whole(page), now));
        }
        assert_eq!(shelf_names(&s).len(), 120, "after {now} s");
    }

    #[test]
    fn the_library_of_the_last_start_gives_way_to_one_with_a_row_missing() {
        let mut s = Store::default();
        let q = Query::Library(Default::default(), 0);
        // Of the last start, when one of three was gone.
        s.seed(&q, shelf(0, 3, &["Rain", "Sun"]).unwrap(), 0.);
        assert_eq!(shelf_names(&s).len(), 2);
        assert!(s.want(&q, 0.));
        s.answer(&q, shelf(0, 3, &["Rain", "Fog"]), 0.);
        assert_eq!(shelf_names(&s), [(0, "Rain".into()), (1, "Fog".into())]);
    }

    #[test]
    fn a_change_of_the_library_does_not_wait_for_a_server_in_trouble() {
        let mut s = Store::default();
        let q = Query::Library(Default::default(), 0);
        s.want(&q, 0.);
        s.answer(&q, shelf(0, 3, &["Rain", "Sun", "Fog"]), 0.);
        let mut now = 40.;
        for _ in 0..6 {
            assert!(s.want(&q, now));
            s.answer(&q, shelf(0, 3, &["Rain", "", ""]), now);
            s.want(&q, now);
            now = s.take_due().unwrap();
        }
        // Something is deleted while the next answer is on its way, so that one is from before.
        assert!(s.want(&q, now));
        s.library.outdate_all();
        s.answer(&q, shelf(0, 3, &["Rain", "", ""]), now);
        assert!(s.want(&q, now), "asked for at once");
        s.answer(&q, shelf(0, 2, &["", ""]), now);
        assert_eq!(shelf_names(&s).len(), 2);
        assert!(!s.want(&q, now + 63.) && s.want(&q, now + 64.), "and then as rarely as before");
    }

    #[test]
    fn home_keeps_the_cards_that_the_server_cannot_describe() {
        let card = |id: &str| EntityCard { uri: Uri::playlist(id), title: id.into(), ..Default::default() };
        /// Its name, its cards, and those that are missing with their places.
        type Section<'a> = (&'a str, &'a [&'a str], &'a [(usize, &'a str)]);
        let page = |sections: &[Section]| {
            let section = |(uri, cards, missing): &Section| HomeSection {
                uri: Uri::from_api(&format!("spotify:section:{uri}")),
                items: cards.iter().map(|id| card(id)).collect(),
                missing: missing.iter().map(|(at, id)| (*at, Uri::playlist(id))).collect(),
                ..Default::default()
            };
            Ok(Answer::Home(HomePage { sections: sections.iter().map(section).collect(), ..Default::default() }))
        };
        let titles = |s: &Store| -> Vec<String> {
            let sections = &s.home.view(&None).ready().unwrap().sections;
            sections.iter().map(|s| s.items.iter().map(|c| &*c.title).collect::<Vec<_>>().join(" ")).collect()
        };
        let (mut s, q) = (Store::default(), Query::Home(None));
        s.want(&q, 0.);
        s.answer(&q, page(&[("one", &["a", "b", "c"], &[]), ("two", &["d", "e"], &[])]), 0.);
        s.want(&q, 300.);
        s.answer(&q, page(&[("one", &["b"], &[(0, "c"), (2, "a")]), ("two", &["e"], &[(0, "d")])]), 300.);
        assert_eq!(titles(&s), ["c b a", "d e"]);
        assert!(!s.want(&q, 303.), "nothing is lost, so there is no hurry");
        s.want(&q, 600.);
        s.answer(&q, page(&[("one", &["b"], &[(0, "new")]), ("two", &[], &[(0, "x"), (1, "y")])]), 600.);
        assert_eq!(titles(&s), ["b", "d e"]);
        assert!(!s.want(&q, 601.) && s.take_due() == Some(602.) && s.want(&q, 602.));
    }

    #[test]
    fn songs_that_the_server_cannot_describe_stay_in_their_lists() {
        let song = |id: &str, name: &str| Track {
            uri: Uri::track(id),
            name: name.into(),
            incomplete: name == "?",
            playable: name != "?",
            ..Default::default()
        };
        let list = |names: &[&str]| {
            let row = |(i, name): (usize, &&str)| PlaylistItem {
                uid: i.to_string().into(),
                content: PlaylistItemContent::Track(Box::new(song(&i.to_string(), name))),
                added_at: None,
                added_by: None,
                mix: Default::default(),
            };
            let items: Vec<_> = names.iter().enumerate().map(row).collect();
            Ok(Answer::Playlist(Box::new(Playlist {
                total_count: 3,
                items,
                revision: Some("1".into()),
                ..Default::default()
            })))
        };
        let liked = |names: &[&str]| {
            let items = names.iter().enumerate().map(|(i, name)| song(&i.to_string(), name)).collect();
            Ok(Answer::Tracks(Page { items, total: Some(3), ..Default::default() }))
        };
        let names = |s: &Store| -> [Vec<String>; 2] {
            let rows = &s.playlists.view(&Uri::playlist("p")).ready().unwrap().rows;
            let liked = &s.liked.view(&()).ready().unwrap().rows;
            [
                rows.loaded().map(|(_, r)| song_of_row(r).unwrap().name.to_string()).collect(),
                liked.loaded().map(|(_, r)| r.name.to_string()).collect(),
            ]
        };
        let mut s = Store::default();
        let queries = [Query::Playlist(Uri::playlist("p"), 0), Query::LikedSongs(0)];
        // Opened in the middle of the trouble: it comes by itself.
        queries.iter().for_each(|q| assert!(s.want(q, 0.)));
        queries.iter().for_each(|q| s.answer(q, Err(Failure::Other), 0.));
        queries.iter().for_each(|q| assert!(!s.want(q, 1.)));
        assert_eq!(s.take_due(), Some(2.));
        for (now, told, shown) in [
            (2., ["Rain", "?", "Fog"], ["Rain", "?", "Fog"]),
            (4., ["Rain", "Sun", "Fog"], ["Rain", "Sun", "Fog"]),
            (100., ["?", "?", "Mist"], ["Rain", "Sun", "Mist"]),
            // What is gone has no name either, and that counts.
            (104., ["Rain", "", "?"], ["Rain", "", "Mist"]),
        ] {
            queries.iter().for_each(|q| assert!(s.want(q, now), "{q:?} at {now}"));
            s.answer(&queries[0], list(&told), now);
            s.answer(&queries[1], liked(&told), now);
            assert_eq!(names(&s), [shown, shown]);
        }
        s.take_due();
        queries.iter().for_each(|q| assert!(!s.want(q, 105.)));
        assert!(s.take_due().is_some());
    }

    #[test]
    fn what_was_deleted_or_renamed_here_does_not_come_back_from_memory() {
        let mut s = Store::default();
        let q = Query::Library(Default::default(), 0);
        s.want(&q, 0.);
        s.answer(&q, shelf(0, 3, &["Rain", "Sun", "Fog"]), 0.);
        s.forget_of_library(&[Uri::playlist("1")]);
        assert_eq!(shelf_names(&s).len(), 3);
        s.library.outdate_all();
        s.want(&q, 1.);
        // The list may still have the deleted one, and the name of another one came from the account's own list.
        let Ok(Answer::Library(mut page)) = shelf(0, 3, &["", "", ""]) else { panic!() };
        (page.items[2].name, page.items[0].added_at) = ("Mist".into(), Some("2026".into()));
        s.answer(&q, Ok(Answer::Library(page)), 1.);
        assert_eq!(shelf_names(&s), [(0, "Rain".into()), (1, "Mist".into())]);
    }

    #[test]
    fn when_something_was_added_is_not_forgotten_in_trouble() {
        let (mut s, q) = (Store::default(), Query::Library(Default::default(), 0));
        let Ok(Answer::Library(mut page)) = shelf(0, 1, &["Rain"]) else { panic!() };
        (page.items[0].added_at, page.items[0].played_at) = (Some("2025".into()), Some("2026".into()));
        s.want(&q, 0.);
        s.answer(&q, Ok(Answer::Library(page)), 0.);
        s.library.outdate_all();
        s.want(&q, 1.);
        s.answer(&q, shelf(0, 1, &[""]), 1.);
        let list = s.library.view(&Default::default()).ready().unwrap();
        let row = list.rows.get(0).unwrap();
        assert_eq!((row.added_at.as_deref(), row.played_at.as_deref()), (Some("2025"), Some("2026")));
    }

    #[test]
    fn discovery_request_limits() {
        let page = Uri::from_api("spotify:page:demo").unwrap();
        let section = Uri::from_api("spotify:section:demo").unwrap();
        assert_eq!(Query::BrowsePage(page).page(), 10);
        assert_eq!(Query::BrowsePage(section).page(), 20);
        assert_eq!(Query::SearchAll("test".into()).page(), 50);
    }

    fn songs(range: Range<u32>) -> Vec<PlaylistItem> {
        range
            .map(|i| PlaylistItem {
                uid: i.to_string().into(),
                added_at: None,
                added_by: None,
                content: PlaylistItemContent::Track(Box::default()),
                mix: Default::default(),
            })
            .collect()
    }

    #[test]
    fn a_deleted_playlist_leaves_no_empty_row_in_the_library() {
        let mut s = Store::default();
        let query = Query::Library(LibraryView::default(), 0);
        s.want(&query, 0.);
        let items = ["a", "b"].map(|n| LibraryItem { uri: Uri::playlist(n), name: n.into(), ..Default::default() });
        // The server counts four: two of them are gone and have no name.
        let page = LibraryPage { items: items.into(), total_count: 4, ..Default::default() };
        s.answer(&query, Ok(Answer::Library(page)), 0.);
        let list = s.library.view(&LibraryView::default()).ready().unwrap();
        assert_eq!(list.rows.len(), 2);
        assert!((0..2).all(|i| list.rows.get(i).is_some()));
    }

    fn playlist(name: &str, total: u64, items: Vec<PlaylistItem>) -> Result<Answer, Failure> {
        Ok(Answer::Playlist(Box::new(Playlist { name: name.into(), total_count: total, items, ..Default::default() })))
    }

    #[test]
    fn destinations_are_paged_and_membership_is_specific_to_a_song() {
        let mut store = Store::default();
        let first = Destinations { item: Some(Uri::track("one")), ..Default::default() };
        let second = Destinations { item: Some(Uri::track("two")), ..Default::default() };
        let q = Query::Destinations(first.clone(), 0);
        assert_eq!(store.want_rows(&q, 0..5, 0.0), std::slice::from_ref(&q));
        store.answer(
            &q,
            Ok(Answer::Destinations(DestinationPage {
                total: 5000,
                rows: vec![Destination::default(); 50],
                own: None,
            })),
            1.0,
        );
        assert_eq!(store.want_rows(&q, 2000..2005, 1.1), [Query::Destinations(first, 2000)]);
        assert!(store.destinations.view(&second).ready().is_none());
    }

    #[test]
    fn a_long_playlist_loads_what_is_in_view() {
        let mut s = Store::default();
        let u = Uri::playlist("p");
        let q = Query::Playlist(u.clone(), 0);
        assert_eq!(s.want_rows(&q, 0..20, 0.0), std::slice::from_ref(&q));
        assert!(s.want_rows(&q, 0..20, 0.1).is_empty());
        s.answer(&q, playlist("a", 1000, songs(0..100)), 1.0);
        assert!(s.want_rows(&q, 0..20, 1.1).is_empty());
        let far = Query::Playlist(u.clone(), 700);
        assert_eq!(s.want_rows(&q, 730..760, 1.2), std::slice::from_ref(&far));
        s.answer(&far, playlist("a", 1000, songs(700..800)), 1.3);
        let list = s.playlists.view(&u).ready().unwrap();
        assert_eq!(&*list.rows.get(745).unwrap().uid, "745");
        assert!(list.info.items.is_empty() && list.rows.get(400).is_none());
    }

    #[test]
    fn a_refresh_keeps_the_rows_on_screen() {
        let mut s = Store::default();
        let u = Uri::playlist("p");
        let q = Query::Playlist(u.clone(), 0);
        s.want(&q, 0.0);
        s.answer(&q, playlist("old", 200, songs(0..100)), 0.0);
        let second = Query::Playlist(u.clone(), 100);
        s.want_rows(&q, 100..120, 0.0);
        s.answer(&second, playlist("old", 200, songs(100..200)), 0.0);
        assert_eq!(s.want_rows(&q, 100..120, 31.0), std::slice::from_ref(&q));
        s.answer(&q, playlist("new", 200, songs(500..600)), 31.5);
        let list = s.playlists.view(&u).ready().unwrap();
        assert_eq!((&*list.info.name, &*list.rows.get(0).unwrap().uid), ("new", "500"));
        assert_eq!(&*list.rows.get(110).unwrap().uid, "110");
        assert_eq!(s.want_rows(&q, 100..120, 31.6), [second]);
    }

    /// Uids and revision of a made-up playlist of 300 songs, in pages.
    fn version(revision: &'static str, uids: impl Iterator<Item = usize>, at: usize) -> Result<Answer, Failure> {
        let uids: Vec<_> = uids.collect();
        let items = uids.iter().skip(at).take(100).map(|n| PlaylistItem {
            uid: n.to_string().into(),
            content: PlaylistItemContent::Track(Box::default()),
            added_at: None,
            added_by: None,
            mix: Default::default(),
        });
        Ok(Answer::Playlist(Box::new(Playlist {
            items: items.collect(),
            total_count: uids.len() as u64,
            revision: Some(revision.into()),
            ..Playlist::default()
        })))
    }

    /// Such a playlist with all pages loaded at 0 s.
    fn loaded() -> (Store, Uri, Query) {
        let mut s = Store::default();
        let u = Uri::playlist("p");
        let q = Query::Playlist(u.clone(), 0);
        s.want(&q, 0.0);
        s.answer(&q, version("1", 0..300, 0), 0.0);
        for page in s.want_rows(&q, 100..300, 0.0) {
            s.answer(&page, version("1", 0..300, page.offset()), 0.0);
        }
        assert!(s.playlists.view(&u).ready().unwrap().rows.is_complete());
        (s, u, q)
    }

    fn uids(rows: &Rows<PlaylistItem>) -> Vec<usize> {
        rows.loaded().map(|(_, row)| row.uid.parse().unwrap()).collect()
    }

    #[test]
    fn a_playlist_of_the_same_revision_stays_complete_and_its_page_in_view_is_read_again() {
        let (mut s, u, q) = loaded();
        let before = s.playlists.view(&u).ready().unwrap().rows.revision();
        assert!(s.want(&q, 31.0));
        s.answer(&q, version("1", 0..300, 0), 31.0);
        let rows = &s.playlists.view(&u).ready().unwrap().rows;
        assert!(rows.is_complete() && rows.missing().is_empty());
        assert_eq!(rows.revision(), before, "nothing has to be sorted again");
        // In its own order the list notices what it noticed before.
        assert_eq!(s.want_rows(&q, 110..120, 31.1), [q.at(100)]);
        assert!(s.want_rows(&q, 110..120, 31.2).is_empty());
        // The user asks for all of it.
        let (mut asked, _, _) = loaded();
        asked.outdate_all();
        assert!(asked.want(&q, 1.0));
        asked.answer(&q, version("1", 0..300, 0), 1.0);
        assert!(!asked.playlists.view(&u).ready().unwrap().rows.is_complete());
        // Once in a while all of it is read again.
        assert!(s.want(&q, READ_AGAIN + 1.0));
        s.answer(&q, version("1", 0..300, 0), READ_AGAIN + 1.0);
        assert!(!s.playlists.view(&u).ready().unwrap().rows.is_complete());
    }

    #[test]
    fn a_song_that_moves_between_two_pages_is_not_shown_twice() {
        let (mut s, u, q) = loaded();
        // From the first page to the last one.
        let after = || (0..300).filter(|n| *n != 5).chain([5]);
        s.want(&q, 31.0);
        s.answer(&q, version("2", after(), 0), 31.0);
        let old: Vec<_> = (0..300).collect();
        let whole = |s: &Store| uids(s.playlists.view(&u).ready().unwrap().rows.whole().unwrap());
        assert_eq!(whole(&s), old);
        let pages = s.want_rows(&q, 100..300, 31.1);
        assert_eq!(pages, [q.at(100), q.at(200)]);
        s.answer(&pages[1], version("2", after(), 200), 31.2);
        assert_eq!(whole(&s), old, "5 is on the first and on the last page now");
        s.answer(&pages[0], version("2", after(), 100), 31.3);
        assert_eq!(whole(&s), after().collect::<Vec<_>>());
    }

    #[test]
    fn pages_of_two_versions_do_not_replace_the_list() {
        let (mut s, u, q) = loaded();
        let after = || (0..300).filter(|n| *n != 5).chain([5]);
        let last = || (0..300).rev();
        s.want(&q, 31.0);
        s.answer(&q, version("2", after(), 0), 31.0);
        s.answer(&q.at(100), version("2", after(), 100), 31.2);
        s.answer(&q.at(200), version("3", last(), 200), 31.2);
        let whole = |s: &Store| uids(s.playlists.view(&u).ready().unwrap().rows.whole().unwrap());
        assert_eq!(whole(&s), (0..300).collect::<Vec<_>>());
        assert!(s.want(&q, 62.0));
        s.answer(&q, version("2", after(), 0), 62.0);
        assert_eq!(s.want_rows(&q, 100..300, 62.1).len(), 2, "the same revision proves nothing now");
        assert_eq!(whole(&s), (0..300).collect::<Vec<_>>());
        s.playlists.get_mut(&u).unwrap().rows.edit(|all| drop(all.remove(7)));
        assert_eq!(whole(&s), (0..300).filter(|n| *n != 7).collect::<Vec<_>>());
    }

    #[test]
    fn a_change_from_here_is_not_taken_for_what_the_server_has() {
        let (mut s, u, q) = loaded();
        let rows = |s: &mut Store| s.playlists.get_mut(&u).unwrap().rows.clone();
        let before = rows(&mut s);
        assert!(s.playlists.get_mut(&u).unwrap().rows.edit(|all| all.swap(150, 250)));
        s.want(&q, 31.0);
        s.answer(&q, version("1", 0..300, 0), 31.0);
        assert!(!rows(&mut s).is_complete(), "revision and first page are the same, and the list is not");
        // It was refused while a page is on its way.
        assert_eq!(s.want_rows(&q, 100..120, 31.1), [q.at(100)]);
        s.playlists.get_mut(&u).unwrap().rows.put_back(before);
        assert_eq!(uids(rows(&mut s).whole().unwrap()), (0..300).collect::<Vec<_>>());
        s.answer(&q.at(100), version("1", (0..300).rev(), 100), 31.2);
        assert_eq!(uids(&rows(&mut s)), (0..300).collect::<Vec<_>>(), "it was asked for before");
        s.playlists.get_mut(&u).unwrap().rows.outdate();
        assert_eq!(s.want_rows(&q, 100..120, 31.3), [q.at(100)], "and does not block the next question");
    }

    #[test]
    fn rows_from_before_a_refused_change_are_not_taken_for_the_newest_revision() {
        let (mut s, u, q) = loaded();
        let before = s.playlists.get_mut(&u).unwrap().rows.clone();
        assert!(s.playlists.get_mut(&u).unwrap().rows.edit(|all| all.swap(150, 250)));
        // Somebody else takes a song far down and adds another one. The number of rows and the first page stay.
        let after = || (0..299).chain([999]);
        s.want(&q, 31.0);
        s.answer(&q, version("2", after(), 0), 31.0);
        s.playlists.get_mut(&u).unwrap().rows.put_back(before);
        assert!(s.want(&q, 62.0));
        s.answer(&q, version("2", after(), 0), 62.0);
        for page in s.want_rows(&q, 100..300, 62.1) {
            s.answer(&page, version("2", after(), page.offset()), 62.2);
        }
        let list = s.playlists.view(&u).ready().unwrap();
        assert!(list.rows.is_complete());
        assert_eq!(uids(&list.rows), after().collect::<Vec<_>>());
    }

    fn liked(songs: impl Iterator<Item = usize>, at: usize) -> Result<Answer, Failure> {
        let songs: Vec<_> = songs.collect();
        let track = |n: &usize| Track { uri: Uri::track(&n.to_string()), ..Track::default() };
        let items = songs.iter().skip(at).take(100).map(track).collect();
        Ok(Answer::Tracks(Page { items, total: Some(songs.len() as u64), ..Page::default() }))
    }

    #[test]
    fn liked_songs_notice_what_is_new_at_the_top_and_what_a_page_in_view_shows() {
        let mut s = Store::default();
        let q = Query::LikedSongs(0);
        s.want(&q, 0.0);
        for at in [0, 100, 200] {
            s.answer(&q.at(at), liked(0..300, at), 0.0);
        }
        let whole = |s: &Store| -> Vec<usize> {
            let rows = s.liked.view(&()).ready().unwrap().rows.whole().unwrap();
            rows.loaded().map(|(_, t)| t.uri.id().parse().unwrap()).collect()
        };
        let complete = |s: &Store| s.liked.view(&()).ready().unwrap().rows.is_complete();
        // Two more, and nothing else has to be asked for.
        let two = || [901, 900].into_iter().chain(0..300);
        s.want(&q, 31.0);
        s.answer(&q, liked(two(), 0), 31.0);
        assert!(complete(&s));
        assert_eq!(whole(&s), two().collect::<Vec<_>>());
        // One more, and another one is gone: where, the first page does not say.
        let other = || [902].into_iter().chain(two().filter(|n| *n != 150));
        s.want(&q, 62.0);
        s.answer(&q, liked(other(), 0), 62.0);
        assert!(!complete(&s));
        assert_eq!(whole(&s), two().collect::<Vec<_>>());
        for page in s.want_rows(&q, 100..302, 62.1) {
            s.answer(&page, liked(other(), page.offset()), 62.2);
        }
        assert_eq!(whole(&s), other().collect::<Vec<_>>());
        // Only the page in view shows that two songs in the middle changed places.
        let swapped = || {
            other().map(|n| {
                if n == 120 {
                    121
                } else if n == 121 {
                    120
                } else {
                    n
                }
            })
        };
        s.want(&q, 93.0);
        s.answer(&q, liked(other(), 0), 93.0);
        assert!(complete(&s));
        assert_eq!(s.want_rows(&q, 110..130, 93.1), [q.at(100)]);
        s.answer(&q.at(100), liked(swapped(), 100), 93.2);
        assert!(!complete(&s));
        assert!(s.want(&q, 93.3));
        s.answer(&q, liked(swapped(), 0), 93.4);
        for page in s.want_rows(&q, 100..302, 93.5) {
            s.answer(&page, liked(swapped(), page.offset()), 93.6);
        }
        assert!(complete(&s));
        assert_eq!(whole(&s), swapped().collect::<Vec<_>>());
    }

    #[test]
    fn a_failed_page_leaves_the_rest_alone() {
        let mut s = Store::default();
        let u = Uri::playlist("p");
        let q = Query::Playlist(u.clone(), 0);
        s.want(&q, 0.0);
        s.answer(&q, Err(Failure::Offline), 0.0);
        assert!(matches!(s.playlists.view(&u), View::Failed(Failure::Offline)));
        s.retry();
        assert!(s.want(&q, 0.1));
        s.answer(&q, Ok(Answer::Home(HomePage::default())), 0.2);
        assert!(matches!(s.playlists.view(&u), View::Failed(Failure::Other)));
        s.retry();
        s.want(&q, 0.3);
        s.answer(&q, playlist("a", 200, songs(0..100)), 0.4);
        let second = s.want_rows(&q, 150..160, 0.5).remove(0);
        s.answer(&second, Err(Failure::Offline), 0.6);
        assert!(s.want_rows(&q, 150..160, 0.7).is_empty());
        s.retry();
        assert_eq!(s.want_rows(&q, 150..160, 0.8), [second]);
    }

    #[test]
    fn saved_marks_are_asked_for_together_and_a_click_wins() {
        let mut s = Saved::default();
        let u: Vec<Uri> = (0..60).map(|i| Uri::track(&i.to_string())).collect();
        s.want(&u);
        s.want(&u[..3]);
        let q = s.take_queries();
        assert_eq!(q.len(), 2);
        assert!(s.take_queries().is_empty());
        s.set(&u[0], true);
        s.answer(&u[..50], Ok(vec![(u[0].clone(), false), (u[1].clone(), true)]));
        assert_eq!((s.get(&u[0]), s.get(&u[1]), s.get(&u[2])), (Some(true), Some(true), None));
        // Clicked twice: the first answer does not flip the mark.
        s.set(&u[0], false);
        s.settled(&u[0], true, true);
        assert_eq!(s.get(&u[0]), Some(false));
        s.settled(&u[0], false, false);
        assert_eq!(s.get(&u[0]), Some(true), "the server kept the first change");
    }

    #[test]
    fn every_search_tab_has_its_own_rows() {
        let mut s = Store::default();
        let q = Query::Search("x".into(), SearchTab::Artists, 0);
        s.want(&q, 0.0);
        let artists = Page { items: vec![EntityCard::default()], total: Some(1), ..Page::default() };
        s.answer(&q, Ok(Answer::Search(Box::new(SearchResults { artists, ..Default::default() }))), 0.0);
        assert_eq!(s.search.view(&("x".into(), SearchTab::Artists)).ready().unwrap().rows.len(), 1);
        assert!(matches!(s.search.view(&("x".into(), SearchTab::Albums)), View::Waiting));
    }

    #[test]
    fn search_results_survive_an_entry_without_an_identity() {
        for tab in [SearchTab::Albums, SearchTab::Playlists] {
            let mut s = Store::default();
            let q = Query::Search("x".into(), tab, 0);
            s.want(&q, 0.0);
            let page = Page { items: vec![EntityCard::default(); 29], total: Some(500), ..Page::default() };
            let mut found = SearchResults::default();
            *if tab == SearchTab::Albums { &mut found.albums } else { &mut found.playlists } = page;
            s.answer(&q, Ok(Answer::Search(Box::new(found))), 0.0);
            let list = s.search.view(&("x".into(), tab)).ready().expect("29 usable rows are there");
            assert_eq!(list.rows.loaded().count(), 29);
            assert_eq!(s.want_rows(&q, 20..40, 1.0), [Query::Search("x".into(), tab, 30)]);
        }
    }

    #[test]
    fn total_change_on_later_page_refetches_page_zero() {
        let mut s = Store::default();
        let u = Uri::playlist("p");
        let q0 = Query::Playlist(u.clone(), 0);
        assert_eq!(s.want_rows(&q0, 0..20, 0.0), std::slice::from_ref(&q0));
        s.answer(&q0, playlist("a", 200, songs(0..100)), 0.5);
        let q1 = Query::Playlist(u.clone(), 100);
        assert_eq!(s.want_rows(&q0, 100..120, 1.0), std::slice::from_ref(&q1));
        s.answer(&q1, playlist("a", 199, songs(100..199)), 1.5);
        assert_eq!(s.want_rows(&q0, 0..20, 2.0), [q0]);
    }

    #[test]
    fn short_first_page_fails_cleanly_and_retries() {
        let mut s = Store::default();
        let u = Uri::playlist("p");
        let q0 = Query::Playlist(u.clone(), 0);
        assert_eq!(s.want_rows(&q0, 0..20, 0.0), std::slice::from_ref(&q0));
        s.answer(&q0, playlist("a", 50, songs(0..10)), 0.5);
        assert!(matches!(s.playlists.view(&u), View::Failed(Failure::Other)));
        s.retry();
        assert_eq!(s.want_rows(&q0, 0..20, 1.0), [q0]);
    }

    #[test]
    fn saved_omitted_uris_do_not_loop_forever() {
        let mut s = Saved::default();
        let u0 = Uri::track("0");
        let u1 = Uri::track("1");
        s.want(&[u0.clone(), u1.clone()]);
        assert_eq!(s.take_queries().len(), 1);
        s.answer(&[u0.clone(), u1.clone()], Ok(vec![(u0.clone(), true)]));
        assert_eq!((s.get(&u0), s.get(&u1)), (Some(true), None));
        s.want(&[u1]);
        assert!(s.take_queries().is_empty(), "omitted uri must not be re-requested forever");
    }

    #[test]
    fn saved_ignores_unsolicited_and_pre_forget_answers_and_bounds_memory() {
        let mut s = Saved::default();
        let u0 = Uri::track("unsolicited");
        s.answer(std::slice::from_ref(&u0), Ok(vec![(u0.clone(), true)]));
        assert_eq!(s.get(&u0), None);

        let u1 = Uri::track("stale");
        s.want(std::slice::from_ref(&u1));
        assert_eq!(s.take_queries().len(), 1);
        s.forget();
        s.answer(std::slice::from_ref(&u1), Ok(vec![(u1.clone(), true)]));
        assert_eq!(s.get(&u1), None);

        let u2 = Uri::track("orphan");
        s.settled(&u2, true, true);
        assert_eq!(s.get(&u2), None);

        let many: Vec<Uri> = (0..6000).map(|i| Uri::track(&i.to_string())).collect();
        s.want(&many);
        for q in s.take_queries() {
            if let Query::Saved(batch) = q {
                let ans = batch.iter().map(|u| (u.clone(), true)).collect();
                s.answer(&batch, Ok(ans));
            }
        }
        assert!(s.known.len() <= 4096, "known grew to {}", s.known.len());

        let bad: Vec<Uri> = (6000..12000).map(|i| Uri::track(&i.to_string())).collect();
        s.want(&bad);
        for q in s.take_queries() {
            if let Query::Saved(batch) = q {
                s.answer(&batch, Err(Failure::Offline));
            }
        }
        assert!(s.failed.len() <= 4096, "failed grew to {}", s.failed.len());
    }

    #[test]
    fn watch_feed_pages_by_twenty_five_and_tolerates_gaps() {
        let mut s = Store::default();
        let feed = Uri::from_api("spotify:watch-feed:playlist:p1").unwrap();
        let q0 = Query::WatchFeed(feed.clone(), 0);
        assert_eq!(q0.page(), 25);
        assert_eq!(s.want_rows(&q0, 0..5, 0.0), std::slice::from_ref(&q0));
        let page0 = WatchFeedPage {
            items: (0..24).map(|i| WatchFeedItem { uri: Uri::track(&format!("t{i}")), ..Default::default() }).collect(),
            next_offset: Some(25),
            total_count: Some(30),
        };
        s.answer(&q0, Ok(Answer::WatchFeed(page0)), 0.1);
        let rows = &s.watch_feeds.view(&feed).ready().unwrap().rows;
        assert_eq!(rows.total(), 30);
        assert_eq!(rows.len(), 29, "gap on page 0 collapses visible length by 1");
        assert_eq!(s.want_rows(&q0, 24..28, 0.2), [Query::WatchFeed(feed, 25)]);
    }
}
