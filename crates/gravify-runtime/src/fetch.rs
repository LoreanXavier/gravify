//! Maps `gravify-state` [`Query`] values to `gravify-api` [`SpotifyClient`] calls and [`Answer`]s.

use crate::change::resolve_username;
use crate::destinations::DestinationCache;
use crate::feeds;
use crate::liked::{For, Liked};
use crate::local::LocalFiles;
use crate::spoken::{self, Finished, Reader, ShowCache};
use gravify_api::genres::Genre;
use gravify_api::traits::Identity;
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::{
    uri::LOCAL_FILES_URI, Album, ArtistSaved, Audiobook, EntityCard, LibraryItem, LibraryItemKind, LibraryPage,
    LibraryQuery, Lyrics, Page, PageCursor, PlaylistItemContent, SearchTab, Show, Uri, UriKind,
};
use gravify_state::feeds::Collection;
use gravify_state::music::Tag;
use gravify_state::player::Context;
use gravify_state::store::{Hidden, ProfileActions};
use gravify_state::{Activity, Answer, Canvas, Change, Failure, LibraryView, NowPlaying, Query};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const SAVED_BATCH: usize = 50;
/// Of so many failed questions it is remembered that they failed. What nobody asks again would stay for ever.
const FAILED_MOST: usize = 256;
const PROFILE_SHELF_LIMIT: u32 = 10;
const RECENT_ARTISTS: u32 = 50;
/// Pressing "Duplicate Mix" again within this time goes on with the copy that was made. Later it means a new one.
pub(crate) const RETRY_LASTS: Duration = Duration::from_secs(120);

/// Saved songs and releases of one artist, filtered from the account's collection.
async fn artist_saved(client: &SpotifyClient, me: &str, liked: &Liked, artist: &Uri) -> Result<ArtistSaved, ApiError> {
    let known = liked.read(client, me, For::Artist).await?;
    let (songs, releases) = known.of(artist);
    let card = |(uri, id): (&Uri, &Identity)| {
        let people: Vec<&str> = id.people.iter().map(|(name, _)| name.as_ref()).filter(|s| !s.is_empty()).collect();
        EntityCard {
            uri: uri.clone(),
            kind: UriKind::Album,
            title: id.name.clone(),
            subtitle: people.join(", ").into(),
            images: id.images.clone(),
            color: id.color,
            ..Default::default()
        }
    };
    Ok(ArtistSaved { tracks: songs.into(), releases: releases.into_iter().map(card).collect() })
}

/// The chips above Liked Songs with the songs that belong to each. Those without a song are left out.
async fn liked_genres(client: &SpotifyClient, me: &str, liked: &Liked) -> Result<Vec<Arc<Tag>>, ApiError> {
    let genres = client.liked_genres().await?;
    if genres.is_empty() {
        return Ok(Vec::new());
    }
    let known = liked.read(client, me, For::LikedSongs).await?;
    let tag = |genre: Genre| {
        let tracks = known.facts().filter(|(_, facts)| facts.words.contains(&genre.word));
        Tag { name: genre.title, tracks: tracks.map(|(uri, _)| uri.clone()).collect() }
    };
    Ok(genres.into_iter().map(tag).filter(|tag| !tag.tracks.is_empty()).map(Arc::new).collect())
}

/// There is no page to fetch for a book before it is out, only its announcement. Without one the refusal stands.
async fn coming_book(client: &SpotifyClient, uri: &Uri, refused: ApiError) -> Result<Audiobook, ApiError> {
    if !matches!(refused, ApiError::GraphQl { .. } | ApiError::Decode(_) | ApiError::HttpStatus { status: 404, .. }) {
        return Err(refused);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let book = client.coming_book(uri).await.ok().flatten();
    book.filter(|b| b.coming.as_ref().is_some_and(|c| c.release_unix > now)).ok_or(refused)
}

pub fn failure_from_api(err: &ApiError) -> Failure {
    match err {
        ApiError::MissingSession | ApiError::SessionRevoked | ApiError::Unauthorized => Failure::SignedOut,
        ApiError::Offline(_) => Failure::Offline,
        ApiError::Network(_) => Failure::Other,
        ApiError::HttpStatus { status: 404, .. } => Failure::NotFound,
        ApiError::RateLimited { retry_after } => Failure::Busy(retry_after.map(retry_after_secs)),
        ApiError::Forbidden { .. }
        | ApiError::HttpStatus { .. }
        | ApiError::GraphQl { .. }
        | ApiError::ReplayMiss { .. }
        | ApiError::ReplayCorrupt(_)
        | ApiError::SessionLock(_)
        | ApiError::SessionStorage(_)
        | ApiError::NoSecureStorage(_)
        | ApiError::DeviceAuth(_)
        | ApiError::Decode(_)
        | ApiError::InvalidInput(_)
        | ApiError::Io(_) => Failure::Other,
    }
}

/// What a question ended with. Unlike a change it is asked again by itself, and a refusal should not be soon.
pub fn failure_of_question(err: &ApiError) -> Failure {
    match err {
        ApiError::Forbidden { .. } => Failure::Refused,
        _ => failure_from_api(err),
    }
}

fn retry_after_secs(d: Duration) -> u32 {
    if d.is_zero() {
        return 0;
    }
    let secs = d.as_secs().saturating_add(u64::from(d.subsec_nanos() > 0));
    secs.min(u64::from(u32::MAX)) as u32
}

fn cursor(offset: usize, limit: usize) -> PageCursor {
    PageCursor::new(offset as u64, limit as u64)
}

fn library_query(view: &LibraryView, page: PageCursor) -> LibraryQuery {
    LibraryQuery {
        filters: view.filters.clone(),
        order: Some(view.order),
        text_filter: (!view.text.is_empty()).then(|| view.text.to_string()),
        folder_uri: view.folder.clone(),
        flatten: false,
        expanded_folders: view.expanded.to_vec(),
        cursor: page,
    }
}

/// The songs on this PC are a row below the pinned ones. The server counts without it.
fn add_local_files(page: &mut LibraryPage, here: bool) {
    page.total_count += 1;
    if !here {
        return;
    }
    let rows = &page.items;
    let pinned = rows.iter().take_while(|i| i.pinned || i.folder_depth > 0).count();
    // A folder that goes on in the next page is not cut in two.
    let cut = page.next_cursor.is_some() && pinned == rows.len() && rows.last().is_some_and(|i| i.folder_depth > 0);
    let at = if cut { 0 } else { pinned };
    let row = LibraryItem {
        uri: Uri::parse(LOCAL_FILES_URI).expect("the address of a collection"),
        kind: LibraryItemKind::Other,
        name: "Local Files".into(),
        ..LibraryItem::default()
    };
    page.items.insert(at, row);
}

async fn activity(client: &SpotifyClient) -> Result<Answer, ApiError> {
    let rows = client.listening_activity().await?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    Ok(Answer::FriendActivity(
        rows.into_iter()
            .map(|row| Activity {
                user: row.user,
                track: row.track,
                context: row.context.map(|(uri, name)| Context { uri, name }),
                playing: row.playing,
                age_ms: now.saturating_sub(row.timestamp_ms),
            })
            .collect(),
    ))
}

fn contrast(colors: &gravify_model::DynamicColors) -> Option<gravify_state::CoverPalette> {
    let themes = if colors.best_fit.as_deref() == Some("LIGHT") {
        [colors.light, colors.dark]
    } else {
        [colors.dark, colors.light]
    };
    themes.into_iter().flatten().find_map(|theme| {
        let p = theme.higher_contrast?;
        Some(gravify_state::CoverPalette {
            background: p.background_base?.rgb(),
            text: p.text_base?.rgb(),
            subdued: p.text_subdued?.rgb(),
        })
    })
}

async fn now_playing(client: &SpotifyClient, uri: &Uri) -> Result<Answer, ApiError> {
    if uri.kind() != UriKind::Track {
        let author = if uri.kind() == UriKind::Chapter { client.chapter_author(uri).await? } else { None };
        return Ok(Answer::NowPlaying(Box::new(NowPlaying { author, ..Default::default() })));
    }
    let sections = client.npv_track_supplemental_sections(uri).await?;
    let media = client.related_media(uri, &sections.related_video_uris).await?;
    let palette = if let Some(image) = media.cover.largest() {
        // An unavailable optional palette must not discard the already loaded cards.
        client.dynamic_colors(&[image]).await.ok().and_then(|colors| colors.first()?.as_ref().and_then(contrast))
    } else {
        None
    };
    let card = |t: gravify_model::Track| EntityCard {
        kind: t.uri.kind(),
        uri: t.uri.clone(),
        title: t.name.clone(),
        subtitle: t.artist_names().into(),
        images: t.images.clone(),
        track: Some(Box::new(t)),
        ..Default::default()
    };
    let related_videos = media.videos.into_iter().map(card).collect();
    let related_audio = media.audio.into_iter().map(card).collect();
    let merch_links = sections.merch.iter().filter_map(|m| Some((m.uri.clone(), m.url.clone()?))).collect();
    let merch = sections
        .merch
        .into_iter()
        .map(|m| EntityCard {
            kind: m.uri.kind(),
            uri: m.uri,
            title: m.name,
            subtitle: m.price.unwrap_or(m.description),
            images: m.images,
            ..Default::default()
        })
        .collect();
    Ok(Answer::NowPlaying(Box::new(NowPlaying {
        palette,
        alternate: media.alternate,
        related_videos,
        related_audio,
        tour: sections.tour,
        merch,
        merch_links,
        ..Default::default()
    })))
}

pub(crate) type DuplicateKey = (Uri, Option<Arc<str>>, Option<gravify_model::TransitionRecipe>);

/// In-progress duplication kept so retrying after a later failure never creates a second copy.
#[derive(Clone, Debug)]
pub(crate) struct PendingDuplicate {
    pub uri: Uri,
    pub in_rootlist: bool,
    pub made: Instant,
}

/// What answers leave behind for later ones. Belongs to one account, except for the files of this computer.
#[derive(Default)]
pub struct Memory {
    pub destinations: DestinationCache,
    pub shows: ShowCache,
    pub finished: Finished,
    pub liked: Liked,
    pub local: Arc<LocalFiles>,
    /// The account wants its new playlists to be public. Unknown means no.
    pub publish_new: AtomicBool,
    /// Duplicated playlists whose rootlist/mix-state steps have not finished yet.
    pub(crate) pending_duplicates: RwLock<Vec<(DuplicateKey, PendingDuplicate)>>,
    pub(crate) lrclib: crate::lrclib::Lrclib,
    /// Questions that failed the last time. The next try of each sends every request once, see [`Self::failed_before`].
    pub(crate) failed: Mutex<HashSet<Query>>,
}

impl Memory {
    /// The settings were read or changed.
    pub(crate) fn follow_lyrics(&self, settings: &gravify_state::Settings) {
        let (source, first) = settings.asks_for_lyrics();
        self.lrclib.on.store(source == gravify_state::builtin::Source::Lrclib, Relaxed);
        self.lrclib.first.store(first, Relaxed);
    }

    /// Another session begins.
    pub fn clear(&self) {
        self.destinations.clear();
        self.shows.outdate();
        self.finished.clear();
        self.liked.clear();
        self.publish_new.store(false, Relaxed);
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.pending_duplicates.write().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The app asks for what failed by itself, each time after a longer pause. The quick tries of the transport would
    /// make three requests of each of these.
    pub(crate) fn failed_before(&self, query: &Query) -> bool {
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).contains(query)
    }

    pub(crate) fn ended(&self, query: &Query, well: bool) {
        let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if well {
            failed.remove(query);
        } else {
            if failed.len() >= FAILED_MOST {
                failed.clear();
            }
            failed.insert(query.clone());
        }
    }

    /// A copy that was not finished is no answer any more once it is old, deleted, or the list it was made from changes.
    pub(crate) fn forget_duplicates(&self, change: &Change) {
        let changed = match change {
            Change::AddToPlaylist { playlist, .. }
            | Change::RemoveFromPlaylist { playlist, .. }
            | Change::MoveInPlaylist { playlist, .. }
            | Change::EditPlaylist { playlist, .. }
            | Change::SetPlaylistMix { playlist, .. }
            | Change::SetTransition { playlist, .. }
            | Change::DeletePlaylist(playlist)
            | Change::LeavePlaylist(playlist) => Some(playlist.canonical_playlist()),
            _ => None,
        };
        let mut pending = self.pending_duplicates.write().unwrap_or_else(|e| e.into_inner());
        pending.retain(|((source, ..), copy)| {
            copy.made.elapsed() < RETRY_LASTS && changed.as_ref().is_none_or(|uri| uri != source && *uri != copy.uri)
        });
    }
}

/// The lyrics of a song. `early` gets those of Spotify as soon as they are there if another source was chosen, because
/// that one can take seconds to answer.
pub(crate) async fn lyrics(
    client: &SpotifyClient,
    uri: &Uri,
    memory: &Memory,
    early: impl Fn(Lyrics),
) -> Result<Lyrics, ApiError> {
    // The colors come from the cover, so the request names it. Without it they are the usual ones.
    let track = client.decorate(std::slice::from_ref(uri)).await.unwrap_or_default().into_iter().next();
    let track = track.as_ref().and_then(|i| i.as_track()).filter(|t| !t.incomplete);
    let cover = track.and_then(|t| t.images.largest()).unwrap_or_default();
    let known = client.lyrics_with_options(uri, cover, false, Some("all")).await;
    let first = memory.lrclib.first.load(Relaxed);
    if let (true, Ok(known)) = (first, &known) {
        early(known.clone());
    }
    // Without an answer from Spotify nobody knows whether there is something better.
    let missing = matches!(&known, Err(e) if failure_from_api(e) == Failure::NotFound);
    let Some(track) = track.filter(|_| known.is_ok() || missing || first) else { return known };
    match memory.lrclib.better(track, known.as_ref().ok()).await {
        Some(found) => Ok(found),
        None => known,
    }
}

/// Executes one [`Query`] against `client`, fetching `Query::page()` rows per paged request.
pub async fn fetch(
    client: &SpotifyClient,
    query: &Query,
    time_zone: &str,
    account: &RwLock<Option<Arc<str>>>,
    memory: &Memory,
) -> Result<Answer, ApiError> {
    let limit = query.page();
    let reader = Reader { client, account, finished: &memory.finished };
    match query {
        Query::Account => client.account_profile().await.map(Answer::Account),
        Query::Home(facet) => client.home(facet.as_deref(), time_zone).await.map(Answer::Home),
        Query::HomePreviews(items) => client.feed_baseline_lookup(items).await.map(Answer::HomePreviews),
        Query::HomeSection(uri, offset) => {
            client.home_section(uri, time_zone, cursor(*offset, limit)).await.map(Answer::HomeSection)
        }
        Query::Browse => client.browse_categories().await.map(Answer::Browse),
        Query::BrowsePage(uri) => {
            client.browse_page(uri, PageCursor::first(limit as u64)).await.map(Answer::BrowsePage)
        }
        Query::Suggestions(text) => client.search_suggestions(text).await.map(Answer::Suggestions),
        Query::RecentSearches => client.recent_searches(limit as u64).await.map(Answer::RecentSearches),
        Query::SearchAll(text) => client
            .search(text, SearchTab::All, PageCursor::first(limit as u64))
            .await
            .map(|r| Answer::Search(Box::new(r))),
        Query::Search(text, tab, offset) => {
            client.search(text, *tab, cursor(*offset, limit)).await.map(|r| Answer::Search(Box::new(r)))
        }
        Query::Track(uri) => client.track(uri).await.map(|t| Answer::Track(Box::new(t))),
        // An album that is out needs its header once.
        Query::Album(uri, offset) if *offset > 0 && !uri.as_str().starts_with("spotify:prerelease:") => {
            let page = client.album_tracks(uri, cursor(*offset, limit)).await?;
            let total_tracks = page.total.unwrap_or((*offset as u64).saturating_add(page.items.len() as u64));
            Ok(Answer::Album(Box::new(Album {
                uri: uri.clone(),
                tracks: page.items,
                total_tracks,
                next_cursor: page.next,
                ..Default::default()
            })))
        }
        Query::Album(uri, offset) => {
            client.album_page(uri, cursor(*offset, limit)).await.map(|a| Answer::AlbumPage(Box::new(a)))
        }
        Query::Artist(uri) => client.artist_details(uri).await.map(|a| Answer::ArtistDetails(Box::new(a))),
        Query::ArtistSaved(uri) => {
            let me = resolve_username(client, account).await?;
            artist_saved(client, &me, &memory.liked, uri).await.map(|s| Answer::ArtistSaved(Box::new(s)))
        }
        Query::ArtistSavedSongs(_, songs) => {
            let mut items = Vec::with_capacity(songs.len());
            for batch in songs.chunks(SAVED_BATCH) {
                items.extend(client.decorate(batch).await?.into_iter().filter_map(|item| match item {
                    PlaylistItemContent::Track(track) => Some(*track),
                    _ => None,
                }));
            }
            Ok(Answer::Tracks(Page { items, ..Page::default() }))
        }
        Query::ReleaseKinds(albums) => {
            let known = client.identities(albums).await?;
            let kinds = known.into_iter().filter_map(|(uri, id)| Some((uri, id.release_kind?)));
            Ok(Answer::ReleaseKinds(kinds.collect()))
        }
        Query::Discography(uri, kind, offset) => {
            client.artist_discography(uri, *kind, cursor(*offset, limit)).await.map(Answer::Discography)
        }
        Query::Shelf(uri, kind) => client.artist_shelf(uri, *kind).await.map(Answer::Cards),
        Query::Playlist(uri, offset) => {
            // Every page brings the head again. No request for the rows alone is known, see docs/spec/api-requests.md.
            client.playlist(uri, cursor(*offset, limit)).await.map(|p| Answer::Playlist(Box::new(p)))
        }
        Query::Mix(uri) => {
            // A small question first: the list with the lens has every row of the playlist.
            let ask = client.mixing_just_changed(uri) || {
                let (lenses, mixed) = client.playlist_mix_metadata(uri).await?;
                mixed || lenses.iter().any(|l| l == gravify_api::mixing::MIX_LENS)
            };
            let lens = if ask { client.playlist_mix_lens(uri).await? } else { Default::default() };
            Ok(Answer::Mix(Box::new(lens)))
        }
        Query::TrackAudio(songs) => {
            let mut found: Vec<_> = match songs.iter().any(|song| song.kind() != UriKind::Local) {
                true => client.track_audio_attributes(songs).await?.into_iter().collect(),
                false => Vec::new(),
            };
            for song in songs.iter().filter(|song| song.kind() == UriKind::Local) {
                found.extend(memory.local.audio(song).await.map(|audio| (song.clone(), audio)));
            }
            Ok(Answer::TrackAudio(found))
        }
        Query::TrackWaveforms(songs) => {
            let mut found: Vec<_> = match songs.iter().any(|song| song.kind() != UriKind::Local) {
                true => client.track_waveforms(songs).await?.into_iter().collect(),
                false => Vec::new(),
            };
            for song in songs.iter().filter(|song| song.kind() == UriKind::Local) {
                found.extend(memory.local.waveform(song).await.map(|wave| (song.clone(), wave)));
            }
            Ok(Answer::TrackWaveforms(found))
        }
        Query::ArtistFacts(uri) => client.artist_facts(uri).await.map(Answer::ArtistFacts),
        Query::Shape(uri) if uri.kind() == UriKind::Local => {
            Ok(Answer::Shape(memory.local.waveform(uri).await.map(|w| w.shape().into())))
        }
        Query::Shape(uri) => {
            let found = client.track_waveforms(std::slice::from_ref(uri)).await?;
            Ok(Answer::Shape(found.get(uri).map(|w| w.shape().into())))
        }
        Query::Recommendations(uri, _, skip, count) => {
            client.playlist_recommendations(uri, skip, *count).await.map(Answer::Tracks)
        }
        Query::LikedSongs(offset) => {
            let me = resolve_username(client, account).await?;
            memory.liked.local.page(client, &me, *offset, limit).await.map(Answer::Tracks)
        }
        Query::LikedGenres => {
            let me = resolve_username(client, account).await?;
            liked_genres(client, &me, &memory.liked).await.map(Answer::LikedGenres)
        }
        Query::LikedLength => {
            let me = resolve_username(client, account).await?;
            let known = memory.liked.read(client, &me, For::LikedSongs).await?;
            let songs: u64 = known.facts().map(|(_, facts)| facts.duration_ms).sum();
            drop(known);
            Ok(Answer::LikedLength(songs + memory.liked.local.length_ms(client, &me).await))
        }
        Query::Hidden => {
            let me = resolve_username(client, account).await?;
            let in_context = client.hidden_in_contexts(&me).await?.into_iter().collect();
            let artists = client.hidden_artists(&me).await?.into_iter().collect();
            Ok(Answer::Hidden(Box::new(Hidden { in_context, artists })))
        }
        // Only a menu entry depends on it, and the player must not wait for that.
        Query::Taste => {
            let me = resolve_username(client, account).await?;
            Ok(Answer::Taste(client.excluded_from_taste(&me).await?.into_iter().collect()))
        }
        Query::Library(view, offset) => {
            // The row of this PC is in the first page. All rows of the server after that page stand one further down.
            let own = usize::from(view.local);
            let places = if *offset == 0 { cursor(0, limit - own) } else { cursor(offset - own, limit) };
            let query = library_query(view, places);
            let mut page = client.ordered_library(&query, view.reversed, &view.pin_order).await?;
            if page.items.iter().any(|i| i.incomplete && i.uri.kind() == UriKind::Playlist) {
                // Another service knows the playlists too, by name and owner. Without it the rows stay as they are.
                if let Ok(me) = resolve_username(client, account).await {
                    memory.destinations.name(client, &me, &mut page.items).await;
                }
            }
            if view.local {
                add_local_files(&mut page, *offset == 0);
            }
            Ok(Answer::Library(page))
        }
        Query::Destinations(view, offset) => {
            let username = resolve_username(client, account).await?;
            memory.destinations.page(client, &username, view, *offset, limit).await.map(Answer::Destinations)
        }
        Query::RecentArtists(user) => {
            let items = client.recently_played_artists(user, RECENT_ARTISTS).await?;
            Ok(Answer::People(Page {
                total: Some(items.len() as u64),
                limit: items.len() as u64,
                items,
                ..Page::default()
            }))
        }
        Query::ProfileActions(user) => {
            let me = resolve_username(client, account).await?;
            profile_actions(client, &me, user).await.map(Answer::ProfileActions)
        }
        Query::ProfilePrivacy => {
            let me = resolve_username(client, account).await?;
            client.profile_privacy_settings(&me).await.map(Answer::ProfilePrivacy)
        }
        Query::ListShuffles => Ok(Answer::ListShuffles(client.list_shuffles().await?)),
        Query::AccountSettings => {
            let found = client.account_settings().await?;
            memory.publish_new.store(found.new_playlists_public == Some(true), Relaxed);
            Ok(Answer::AccountSettings(found))
        }
        Query::ShowEpisodes(uri, view, offset) => {
            memory.shows.page(reader, uri, view, *offset, limit).await.map(Answer::ShowEpisodes)
        }
        Query::BookDetails(uri) => spoken::book(reader, uri).await.map(|b| Answer::BookDetails(Box::new(b))),
        Query::EpisodeSections(uri) => spoken::sections(client, uri).await.map(Answer::EpisodeSections),
        Query::Releases(filter) => feeds::releases(client, *filter).await.map(Answer::Releases),
        Query::Recents(filter) => feeds::recents(client, *filter).await.map(Answer::Recents),
        Query::Author(uri) => feeds::author(client, uri).await.map(|a| Answer::Author(Box::new(a))),
        Query::Collection(Collection::Episodes, offset) => {
            let uri = Uri::parse(feeds::YOUR_EPISODES).expect("the address of a playlist");
            let mut list = client.playlist(&uri, cursor(*offset, limit)).await?;
            let marked = reader.marked().await;
            let episodes = list.items.iter_mut().filter_map(|item| match &mut item.content {
                PlaylistItemContent::Episode(e) => Some(&mut **e),
                PlaylistItemContent::Track(_) => None,
            });
            spoken::mark(&marked, episodes);
            Ok(Answer::Collection(Page {
                offset: *offset as u64,
                limit: limit as u64,
                total: Some(list.total_count),
                items: list.items,
                next: list.next_cursor,
            }))
        }
        Query::Collection(Collection::Local, offset) => Ok(Answer::Collection(memory.local.page(*offset, limit).await)),
        Query::FriendActivity => activity(client).await,
        Query::ActivityAudience => client.activity_audience().await.map(Answer::ActivityAudience),
        Query::NowPlaying(uri) => now_playing(client, uri).await,
        Query::Canvas(uri) => {
            Ok(Answer::Canvas(client.canvas(uri).await?.map(|media| Canvas { url: media.url, poster: media.poster })))
        }
        Query::WatchFeed(uri, offset) => {
            client.watch_feed_entity(uri, cursor(*offset, limit)).await.map(Answer::WatchFeed)
        }
        Query::Profile(username) => client
            .profile(username, PROFILE_SHELF_LIMIT, PROFILE_SHELF_LIMIT)
            .await
            .map(|p| Answer::Profile(Box::new(p))),
        Query::Followers(username, offset) => {
            client.profile_followers(username, cursor(*offset, limit)).await.map(Answer::People)
        }
        Query::Following(username, offset) => {
            client.profile_following(username, cursor(*offset, limit)).await.map(Answer::People)
        }
        Query::PublicPlaylists(username, offset) => {
            client.profile_public_playlists(username, cursor(*offset, limit)).await.map(Answer::Playlists)
        }
        Query::TopContent(range) => {
            let page = PageCursor::first(limit as u64);
            client.user_top_content(true, page.clone(), true, page, *range).await.map(Answer::TopContent)
        }
        Query::Show(uri, 0) => {
            let mut show = match client.show(uri, PageCursor::first(limit as u64)).await {
                Ok(show) => show,
                Err(e) => {
                    let book = coming_book(client, uri, e).await?;
                    return Ok(Answer::Show(Box::new(Show {
                        uri: book.uri,
                        media_type: "audiobook".into(),
                        ..Default::default()
                    })));
                }
            };
            spoken::mark(&reader.marked().await, &mut show.episodes);
            Ok(Answer::Show(Box::new(show)))
        }
        Query::Show(uri, offset) => {
            // Later pages skip queryShowMetadataV2 because Store keeps the header from offset 0.
            let mut page = client.show_episodes(uri, false, cursor(*offset, limit)).await?;
            spoken::mark(&reader.marked().await, &mut page.items);
            let total_episodes = page.total.unwrap_or((*offset as u64).saturating_add(page.items.len() as u64));
            Ok(Answer::Show(Box::new(Show {
                uri: uri.clone(),
                episodes: page.items,
                total_episodes,
                next_cursor: page.next,
                ..Default::default()
            })))
        }
        Query::Audiobook(uri, 0) => {
            let mut book = match client.audiobook(uri, PageCursor::first(limit as u64)).await {
                Ok(book) => book,
                Err(e) => coming_book(client, uri, e).await?,
            };
            spoken::mark(&reader.marked().await, &mut book.chapters);
            Ok(Answer::Audiobook(Box::new(book)))
        }
        Query::Audiobook(uri, offset) => {
            let mut page = client.show_episodes(uri, true, cursor(*offset, limit)).await?;
            spoken::mark(&reader.marked().await, &mut page.items);
            let total_chapters = page.total.unwrap_or((*offset as u64).saturating_add(page.items.len() as u64));
            Ok(Answer::Audiobook(Box::new(Audiobook {
                uri: uri.clone(),
                chapters: page.items,
                total_chapters,
                next_cursor: page.next,
                ..Default::default()
            })))
        }
        Query::Episode(uri) => {
            let mut episode = client.episode(uri).await?;
            spoken::mark(&reader.marked().await, [&mut episode]);
            Ok(Answer::Episode(Box::new(episode)))
        }
        Query::Lyrics(uri) => lyrics(client, uri, memory, |_| ()).await.map(Answer::Lyrics),
        Query::Credits(uri) => client.track_credits(uri).await.map(Answer::Credits),
        Query::TrackDetails(uri) => client.track_metadata(uri).await.map(|found| Answer::TrackDetails(Box::new(found))),
        Query::Shades(url) => {
            let colors = client.dynamic_colors(&[url]).await?.into_iter().next().flatten();
            Ok(Answer::Shades(colors.and_then(|c| c.dark?.header())))
        }
        Query::Tint(url) => {
            let color = client.extracted_colors(&[url]).await?.into_iter().next().flatten();
            Ok(Answer::Tint(color.and_then(|c| c.raw)))
        }
        Query::Saved(uris) => {
            let (local, others): (Vec<Uri>, Vec<Uri>) = uris.iter().cloned().partition(|u| u.kind() == UriKind::Local);
            let mut saved = fetch_saved(client, &others).await?;
            if !local.is_empty() {
                let me = resolve_username(client, account).await?;
                saved.extend(memory.liked.local.has(client, &me, &local).await?);
            }
            Ok(Answer::Saved(saved))
        }
        Query::Concerts(ask) => crate::concerts::fetch(client, ask).await.map(Answer::Concerts),
        Query::Placed => {
            let me = resolve_username(client, account).await?;
            memory.destinations.placed(client, &me).await.map(|songs| Answer::Placed(Arc::new(songs)))
        }
    }
}

/// What the menu of a profile offers. A choice the server does not answer for is left out of the menu.
async fn profile_actions(client: &SpotifyClient, me: &str, user: &str) -> Result<ProfileActions, ApiError> {
    let person = Uri::user(user);
    if person == Uri::user(me) {
        return Ok(ProfileActions::default());
    }
    let (blocked, hidden, report) = tokio::join!(
        client.is_user_blocked(me, &person),
        client.is_activity_hidden(&person),
        client.profile_report_page(&person)
    );
    if let (Err(e), Err(_), Err(_)) = (&blocked, &hidden, &report) {
        return Err(e.clone());
    }
    Ok(ProfileActions {
        blocked: blocked.ok(),
        activity_hidden: hidden.ok().flatten(),
        report_url: report.ok().flatten(),
    })
}

async fn fetch_saved(client: &SpotifyClient, uris: &[Uri]) -> Result<Vec<(Uri, bool)>, ApiError> {
    if uris.is_empty() {
        return Ok(Vec::new());
    }
    let mut users = Vec::new();
    let mut library = Vec::new();
    for uri in uris {
        if uri.kind() == UriKind::User {
            users.push(uri.clone());
        } else {
            library.push(uri.clone());
        }
    }

    let mut out = Vec::with_capacity(uris.len());
    for chunk in library.chunks(SAVED_BATCH) {
        out.extend(client.are_in_library(chunk).await?);
    }
    for chunk in users.chunks(SAVED_BATCH) {
        out.extend(client.is_following_users(chunk).await?);
    }
    Ok(out)
}

/// Returns the local IANA time zone name from Windows, falling back to `"UTC"`.
pub fn local_time_zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_api::{Transport, TransportRequest, TransportResponse};
    use std::io::{Read, Write};

    /// Knows one song, whose lyrics have times for lines.
    struct OneSong;

    #[async_trait::async_trait]
    impl Transport for OneSong {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            let body = if request.url.contains("/color-lyrics/") {
                serde_json::json!({ "lyrics": { "syncType": "LINE_SYNCED", "lines": [
                    { "startTimeMs": "1000", "words": "Paper boats" }
                ] } })
            } else {
                serde_json::json!({ "data": { "tracks": [{
                    "__typename": "Track", "uri": "spotify:track:t1", "name": "Paper Boats",
                    "artists": { "items": [{ "uri": "spotify:artist:a1", "profile": { "name": "Mira" } }] },
                    "albumOfTrack": { "uri": "spotify:album:b1", "name": "Record" },
                    "duration": { "totalMilliseconds": 60_000 }, "playability": { "playable": true }
                }] } })
            };
            let body = serde_json::to_vec(&body).unwrap();
            let content_type = Some("application/json".into());
            Ok(TransportResponse { status: 200, content_type, headers: Vec::new(), body })
        }
    }

    #[test]
    fn the_lyrics_of_spotify_do_not_wait_for_the_chosen_source() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/get", server.local_addr().unwrap());
        // It answers only after the lyrics of Spotify have been handed over.
        let (shown, wait) = std::sync::mpsc::channel::<()>();
        let slow = std::thread::spawn(move || {
            for first in [true, false] {
                let (mut to, _) = server.accept().unwrap();
                let _ = to.read(&mut [0; 4096]).unwrap();
                if first {
                    wait.recv_timeout(Duration::from_secs(5)).expect("the lyrics of Spotify came too late");
                }
                let body = r#"{"duration":60,"syncedLyrics":"[00:01.00]Paper boats, by others"}"#;
                write!(to, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                    .unwrap();
            }
        });
        let client = SpotifyClient::new(Arc::new(OneSong));
        let memory = Memory::default();
        memory.lrclib.at(address);
        memory.lrclib.on.store(true, Relaxed);
        let run = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        for first in [true, false] {
            memory.lrclib.first.store(first, Relaxed);
            let early = Mutex::new(Vec::new());
            let found = run.block_on(lyrics(&client, &Uri::track("t1"), &memory, |l| {
                early.lock().unwrap().push(l.lines[0].words.to_string());
                let _ = shown.send(());
            }));
            let words = found.unwrap().lines[0].words.to_string();
            let early = early.into_inner().unwrap();
            if first {
                assert_eq!((early, &*words), (vec!["Paper boats".to_owned()], "Paper boats, by others"));
            } else {
                assert_eq!((early.len(), &*words), (0, "Paper boats"), "without the extension all is as before");
            }
        }
        slow.join().unwrap();
    }

    #[test]
    fn a_refused_question_waits_for_minutes() {
        let refused = ApiError::Forbidden { message: "request denied".into() };
        assert_eq!(failure_of_question(&refused), Failure::Refused);
        // A change that is refused has nothing to wait for.
        assert_eq!(failure_from_api(&refused), Failure::Other);
        assert_eq!(failure_of_question(&ApiError::HttpStatus { status: 503, message: String::new() }), Failure::Other);
    }
}
