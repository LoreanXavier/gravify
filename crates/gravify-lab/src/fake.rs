//! Made up answers for every query, so that each page can be drawn and operated without an account. The same query always
//! gets the same answer. Names come in all lengths and scripts, because that is where layouts break.

mod concerts;

use gravify_model::*;
use gravify_state::pictures::{Frames, Opened};
use gravify_state::player::{Allowed, Context, Playing};
use gravify_state::{Answer, Picture, PictureAnswer, PictureRequest, PlayingKind, Query, Report};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

const TITLES: [&str; 12] = [
    "Northern Lights",
    "Go",
    "A Song With a Name That Is Much Longer Than Any Column It Will Ever Have to Fit Into",
    "Gece Yarısı Şarkısı",
    "夜に駆ける",
    "Paper Boats (feat. The Lanterns) - Remastered 2019",
    "Зимний вечер",
    "أغنية الصباح",
    "Half Past Never",
    "Blue Kite 🪁",
    "Señorita del Mar",
    "Ølstykke Station",
];
const NAMES: [&str; 8] = [
    "The Lanterns",
    "Mira Holt",
    "DJ Sable",
    "Çınar Ağacı",
    "Orchestra of the Quiet Northern Valleys",
    "Ida",
    "青い鳥",
    "Tomás Rey",
];
pub(crate) const LIBRARY: usize = 230;

fn number(seed: impl Hash, below: u64) -> u64 {
    let mut h = DefaultHasher::new();
    seed.hash(&mut h);
    h.finish() % below
}

fn of<'a>(list: &[&'a str], seed: impl Hash) -> &'a str {
    list[number(seed, list.len() as u64) as usize]
}

fn id(seed: impl Hash) -> String {
    format!("{:022}", number(seed, u64::MAX))
}

fn images(seed: &str, wide: bool) -> ImageSet {
    let source =
        |px: u32| Image::new(format!("fake://{seed}/{px}"), Some(if wide { px * 16 / 9 } else { px }), Some(px));
    ImageSet::from_vec([64, 300, 640].map(source).to_vec())
}

fn color(seed: &str) -> Option<RgbColor> {
    let c = |n: u32| 40 + number((seed, n), 140) as u8;
    Some(RgbColor { r: c(0), g: c(1), b: c(2) })
}

/// Concerts of an artist, one a day.
pub fn evenings(count: usize) -> Vec<gravify_state::music::Concert> {
    (0..count)
        .map(|i| gravify_state::music::Concert {
            uri: Uri::from_api(&format!("spotify:concert:{i}")).unwrap(),
            title: format!("Evening {}", i + 1).into(),
            city: if i % 2 == 0 { "North Shore" } else { "Valley" }.into(),
            venue: format!("Room {}", i + 1).into(),
            date: format!("2030-05-{:02}", i + 1).into(),
            time: "20:00".into(),
        })
        .collect()
}

pub(crate) fn artist_facts() -> Vec<gravify_model::ArtistFact> {
    use gravify_model::ArtistFactKind::*;
    [
        (Verified, ""),
        (Releases, "Has released music since 2018, with 52 albums, EPs, singles, or remixes on Spotify globally."),
        (
            EditorialPlaylists,
            "Playlisted by Spotify's editors on Night Drive, Slow Motion, and Low Light in the past year.",
        ),
        (Registered, "This artist has a claimed profile in Spotify for Artists."),
    ]
    .map(|(kind, text)| gravify_model::ArtistFact { kind, text: text.into() })
    .into()
}

fn artist(seed: &str) -> ArtistRef {
    ArtistRef { uri: Uri::artist(&id(("artist", seed))), name: of(&NAMES, seed).into() }
}

pub fn track(uri: Uri, n: usize) -> Track {
    let seed = uri.as_str().to_string();
    let artists: Vec<ArtistRef> =
        (0..1 + number((&seed, "artists"), 3)).map(|i| artist(&format!("{seed}{i}"))).collect();
    Track {
        name: TITLES[n % TITLES.len()].into(),
        artists: artists.into(),
        album: Some(AlbumRef { uri: Uri::album(&id(("album", &seed))), name: of(&TITLES, (&seed, 1)).into() }),
        duration_ms: 95_000 + number(&seed, 300_000),
        images: images(&seed, false),
        color: color(&seed),
        incomplete: false,
        playable: n % 17 != 13,
        explicit_disabled: false,
        explicit: n % 5 == 1,
        has_video: n % 7 == 3,
        is_video: false,
        track_number: n as u32 + 1,
        disc_number: 1,
        playcount: Some(number((&seed, 2), 2_000_000_000)),
        added_at: Some(format!("20{:02}-{:02}-{:02}T10:00:00Z", 12 + n % 14, 1 + n % 12, 1 + n % 28).into()),
        uri,
    }
}

fn tracks(of: &str, offset: usize, count: usize, total: usize) -> Vec<Track> {
    (offset..total.min(offset + count)).map(|i| track(Uri::track(&id((of, i))), i)).collect()
}

fn episode(uri: Uri, n: usize) -> Episode {
    let seed = uri.as_str().to_string();
    let duration_ms = 600_000 + number(&seed, 5_000_000);
    let text = "A long talk about small things, with a guest who brought tea. ".repeat(1 + n % 6);
    Episode {
        name: format!("{}. {}", n + 1, TITLES[n % TITLES.len()]).into(),
        show_uri: Some(Uri::show(&id("show"))),
        show_name: "Quiet Hours".into(),
        publisher: of(&NAMES, &seed).into(),
        description: text.trim_end().into(),
        links: Vec::new(),
        duration_ms,
        release_date: Some(format!("2026-{:02}-{:02}T06:00:00Z", 12 - n % 12, 1 + n % 28).into()),
        images: images(&seed, false),
        color: color(&seed),
        explicit: n % 4 == 2,
        playable: true,
        is_video: n % 6 == 3,
        is_chapter: false,
        locked: false,
        played_ms: if n % 3 == 1 { duration_ms / 3 } else { 0 },
        finished: n % 7 == 5,
        transcript_url: None,
        wide_images: ImageSet::default(),
        shades: None,
        uri,
    }
}

fn card(kind: UriKind, seed: impl Hash) -> EntityCard {
    let n = number(&seed, 1 << 32);
    let uri = match kind {
        UriKind::Track => Uri::track(&id(n)),
        UriKind::Album => Uri::album(&id(n)),
        UriKind::Artist => Uri::artist(&id(n)),
        UriKind::Show => Uri::show(&id(n)),
        UriKind::Audiobook => Uri::audiobook(&id(n)),
        UriKind::Episode => Uri::episode(&id(n)),
        UriKind::User => Uri::user(&format!("user{n}")),
        UriKind::Genre | UriKind::Author => Uri::from_api(&format!("spotify:{}:{n}", kind.as_str())).unwrap(),
        _ => Uri::playlist(&id(n)),
    };
    let person = matches!(kind, UriKind::Artist | UriKind::User);
    EntityCard {
        kind,
        title: if person { of(&NAMES, n) } else { of(&TITLES, n) }.into(),
        subtitle: match kind {
            UriKind::Artist => "Artist".into(),
            UriKind::User => "Profile".into(),
            UriKind::Playlist => of(&NAMES, n).into(),
            _ => format!("{}, {}", of(&NAMES, n), of(&NAMES, n + 1)).into(),
        },
        images: if n.is_multiple_of(11) { ImageSet::default() } else { images(uri.as_str(), false) },
        color: color(uri.as_str()),
        round: person,
        explicit: false,
        duration_ms: None,
        episode: (kind == UriKind::Episode).then(|| Box::new(episode(uri.clone(), n as usize % 12))),
        track: None,
        uri,
        ..Default::default()
    }
}

fn cards(kind: UriKind, seed: &str, offset: usize, count: usize) -> Vec<EntityCard> {
    (offset..offset + count).map(|i| card(kind, (seed, i))).collect()
}

fn page<T>(items: Vec<T>, offset: usize, total: usize) -> Page<T> {
    Page { items, offset: offset as u64, limit: 0, total: Some(total as u64), next: None }
}

fn date(n: u64) -> ReleaseDate {
    let (year, month, day) = (1990 + (n % 36) as u32, 1 + (n % 12) as u8, 1 + (n % 28) as u8);
    let iso = Some(format!("{year}-{month:02}-{day:02}").into());
    ReleaseDate { year: Some(year), month: Some(month), day: Some(day), iso }
}

fn album(seed: impl Hash) -> AlbumSummary {
    const KINDS: [ReleaseKind; 4] =
        [ReleaseKind::Album, ReleaseKind::Single, ReleaseKind::Ep, ReleaseKind::Compilation];
    let n = number(seed, 1 << 32);
    let uri = Uri::album(&id(n));
    AlbumSummary {
        name: of(&TITLES, n).into(),
        artists: vec![artist("one")].into(),
        release_kind: KINDS[n as usize % 4],
        release_date: date(n),
        images: images(uri.as_str(), false),
        color: color(uri.as_str()),
        track_count: Some(1 + n % 20),
        uri,
    }
}

fn person(n: u64) -> ProfilePerson {
    let c = card(if n.is_multiple_of(3) { UriKind::Artist } else { UriKind::User }, n);
    ProfilePerson { uri: c.uri, name: c.title, is_artist: n.is_multiple_of(3), images: c.images }
}

fn member() -> PlaylistMember {
    PlaylistMember {
        username: "mira".into(),
        display_name: "Mira Holt".into(),
        uri: Some(Uri::user("mira")),
        ..Default::default()
    }
}

fn playlist_summary(n: u64) -> PlaylistSummary {
    let c = card(UriKind::Playlist, n);
    PlaylistSummary {
        uri: c.uri,
        name: c.title,
        description: "".into(),
        owner: member(),
        images: c.images,
        color: c.color,
        track_count: Some(n * 7 % 300),
        followers: Some(n * 131),
    }
}

fn library_item(i: usize) -> LibraryItem {
    use LibraryItemKind::*;
    let (kind, card) = match (i, i % 7) {
        (0, _) => {
            let title = "Liked Songs".into();
            (LikedSongs, EntityCard { uri: Uri::liked_songs(), title, ..card(UriKind::Playlist, i) })
        }
        (1, _) => (
            Playlist,
            EntityCard {
                uri: Uri::playlist(&id("context")),
                title: "Songs for the Long Way Home".into(),
                ..card(UriKind::Playlist, i)
            },
        ),
        (2 | 22 | 231, _) => (
            Folder,
            EntityCard {
                uri: Uri::folder("lab", &i.to_string()),
                title: match i {
                    2 => "Weekend",
                    22 => "Archive",
                    _ => "Inside",
                }
                .into(),
                ..Default::default()
            },
        ),
        (8, _) => (
            YourEpisodes,
            EntityCard {
                uri: Uri::parse(YOUR_EPISODES_URI).unwrap(),
                title: "Your Episodes".into(),
                ..Default::default()
            },
        ),
        (210, _) => (Audiobook, card(UriKind::Audiobook, i)),
        (211, _) => {
            (Other, EntityCard { uri: Uri::parse("spotify:author:writer").unwrap(), ..card(UriKind::Artist, i) })
        }
        (212, _) => {
            (Other, EntityCard { uri: Uri::parse("spotify:concert:evening").unwrap(), ..card(UriKind::Artist, i) })
        }
        (230 | 232..=237, _) => (Playlist, card(UriKind::Playlist, i)),
        (_, 3) => (Artist, card(UriKind::Artist, i)),
        (_, 4 | 5) => (Album, card(UriKind::Album, i)),
        (_, 6) => (Show, card(UriKind::Show, i)),
        _ => (Playlist, card(UriKind::Playlist, i)),
    };
    LibraryItem {
        kind,
        subtitle: match kind {
            Playlist if i.is_multiple_of(2) => "Spotify".into(),
            LikedSongs | Playlist => "Mira Holt".into(),
            Artist => "".into(),
            _ => card.subtitle,
        },
        owner: Default::default(),
        incomplete: false,
        uri: card.uri,
        name: card.title,
        images: card.images,
        color: card.color,
        pinned: i < 2,
        folder_depth: 0,
        count: Some(match i {
            // As many as the page of Liked Songs has.
            0 => 640,
            2 => 3,
            22 => 2,
            231 => 1,
            _ => i as u64 * 13 % 400,
        }),
        added_at: Some(format!("2025-{:02}-11T10:00:00Z", 1 + i % 12).into()),
        played_at: (!i.is_multiple_of(3)).then(|| format!("2026-{:02}-11T10:00:00Z", 1 + i % 12).into()),
        year: None,
        release_kind: (kind == Album).then(|| {
            [ReleaseKind::Album, ReleaseKind::Single, ReleaseKind::Ep, ReleaseKind::Compilation][(i / 7 + i % 2) % 4]
        }),
    }
}

fn matches(item: &LibraryItem, filter: &LibraryFilter) -> bool {
    use LibraryItemKind::*;
    match filter {
        LibraryFilter::Playlists => matches!(item.kind, Playlist | LikedSongs | Folder),
        LibraryFilter::Albums => item.kind == Album,
        LibraryFilter::Artists => item.kind == Artist,
        LibraryFilter::Audiobooks => item.kind == Audiobook,
        LibraryFilter::Authors => item.uri.kind() == UriKind::Author,
        LibraryFilter::Events => item.uri.as_str().starts_with("spotify:concert:"),
        LibraryFilter::PodcastsAndShows => item.kind == Show,
        LibraryFilter::BySpotify => item.kind == Playlist && item.subtitle.as_ref() == "Spotify",
        LibraryFilter::ByYou => item.kind == Playlist && item.subtitle.as_ref() != "Spotify",
        _ => false,
    }
}

/// Every fourth playlist is in the folder "Weekend", every fifth has any song.
fn destinations(
    view: &gravify_state::store::Destinations,
    at: usize,
    rows: usize,
    count: usize,
) -> gravify_state::store::DestinationPage {
    use gravify_state::store::{Destination, DestinationOrder, DestinationPage};
    let filter = view.search.to_lowercase();
    let all = (0..count).map(|i| (i, library_item(i))).filter(|(_, item)| item.kind == LibraryItemKind::Playlist);
    let playlists = all.map(|(i, item)| Destination {
        uri: item.uri,
        name: item.name,
        collaborative: i % 7 == 0,
        holds: view.item.is_some() && i % 5 == 0,
        images: item.images,
        pinned: view.item.is_some() && i == 1,
        songs: Some(i as u64 * 3 + 1),
        from: (i % 4 == 0).then(|| "Weekend".into()),
        ..Default::default()
    });
    let playlists: Vec<_> = playlists.collect();
    let inside = playlists.iter().filter(|p| p.from.is_some()).count();
    let mut rows_of: Vec<Destination> = Vec::new();
    if view.folder.is_none() && "weekend".contains(&filter) {
        let (uri, name) = (Uri::folder("mira", "weekend"), "Weekend".into());
        rows_of.push(Destination { uri, name, inside: (0, inside), ..Default::default() });
    }
    if !view.folders_only {
        let here = |p: &Destination| match (&view.folder, filter.is_empty()) {
            (Some(_), _) => p.from.is_some(),
            (None, true) => p.from.is_none() || p.holds,
            (None, false) => view.item.is_some() || p.from.is_none(),
        };
        rows_of.extend(playlists.into_iter().filter(|p| here(p) && p.name.to_lowercase().contains(&filter)));
    }
    if view.folder.is_some() {
        rows_of.iter_mut().for_each(|p| p.from = None);
    }
    if view.order == DestinationOrder::Alphabetical {
        rows_of.sort_by(|a, b| a.name.cmp(&b.name));
    }
    rows_of.sort_by_key(|p| !p.holds);
    let own = view.item.as_ref().map(|item| match item.kind() {
        UriKind::Episode => Destination { uri: Uri::your_episodes(), ..Default::default() },
        _ => Destination { uri: Uri::liked_songs(), pinned: true, songs: Some(640), ..Default::default() },
    });
    DestinationPage { total: rows_of.len(), rows: rows_of.into_iter().skip(at).take(rows).collect(), own }
}

fn library_level(
    count: usize,
    view: &gravify_state::LibraryView,
    folder: Option<&Uri>,
    depth: u32,
    out: &mut Vec<LibraryItem>,
) {
    let range = match folder.map(Uri::id) {
        None => 0..count,
        Some("2") => 230..234,
        Some("231") => 234..235,
        Some("22") => 235..237,
        _ => return,
    };
    let text = view.text.to_lowercase();
    let mut items: Vec<_> = range
        .map(library_item)
        .filter(|i| i.name.to_lowercase().contains(&text) && view.filters.iter().all(|f| matches(i, f)))
        .collect();
    items.sort_by(|a, b| {
        use LibrarySortOrder::*;
        let order = match view.order {
            Recents | Custom => std::cmp::Ordering::Equal,
            RecentlyAdded => b.added_at.cmp(&a.added_at),
            Alphabetical => a.name.cmp(&b.name),
            Creator => a.subtitle.cmp(&b.subtitle),
        };
        b.pinned.cmp(&a.pinned).then(if view.reversed { order.reverse() } else { order })
    });
    if view.reversed && view.order == LibrarySortOrder::Recents {
        let start = items.partition_point(|i| i.pinned);
        items[start..].reverse();
    }
    if view.local && depth == 0 {
        let at = items.partition_point(|i| i.pinned);
        let uri = Uri::parse(gravify_model::uri::LOCAL_FILES_URI).unwrap();
        let row =
            LibraryItem { uri, kind: LibraryItemKind::Other, name: "Local Files".into(), ..LibraryItem::default() };
        items.insert(at, row);
    }
    for mut item in items {
        item.folder_depth = depth;
        let open = item.kind == LibraryItemKind::Folder && view.expanded.contains(&item.uri);
        let uri = item.uri.clone();
        out.push(item);
        if open {
            library_level(count, view, Some(&uri), depth + 1, out);
        }
    }
}

fn search(text: &str, at: usize, rows: usize) -> SearchResults {
    if text == "empty" {
        return SearchResults { query: text.into(), ..Default::default() };
    }
    let total = if text == "long" { 10000 } else { 200 };
    let mut top_results = vec![card(UriKind::Artist, text)];
    for song in tracks(text, 0, 4, total) {
        top_results.push(EntityCard {
            uri: song.uri.clone(),
            title: song.name.clone(),
            kind: UriKind::Track,
            images: song.images.clone(),
            subtitle: song.artist_names().into(),
            color: color(song.uri.as_str()),
            explicit: song.explicit,
            track: Some(Box::new(song)),
            ..Default::default()
        });
    }
    for kind in [UriKind::Album, UriKind::Episode, UriKind::Playlist, UriKind::Show, UriKind::User, UriKind::Audiobook]
    {
        top_results.push(card(kind, text));
    }
    // Music videos among the results, of "film first" also as the first of them.
    let film = |card: &mut EntityCard| {
        card.images = images(card.uri.as_str(), true);
        if let Some(song) = card.track.as_mut() {
            song.is_video = true
        }
    };
    let mut clips = cards(UriKind::Episode, "video", 0, 8);
    if text.starts_with("film") {
        clips = top_results[1..5].to_vec();
        clips.iter_mut().for_each(film);
        film(&mut top_results[2]);
        if text == "film first" {
            top_results.swap(0, 2)
        }
    }
    let entities = |kind| page(cards(kind, text, at, rows), at, total);
    SearchResults {
        query: text.into(),
        top_result: Some(SearchTopResult::Entity(Box::new(card(UriKind::Artist, text)))),
        tracks: page(tracks(text, at, rows, total), at, total),
        albums: entities(UriKind::Album),
        artists: entities(UriKind::Artist),
        playlists: entities(UriKind::Playlist),
        profiles: entities(UriKind::User),
        podcasts: entities(UriKind::Show),
        audiobooks: entities(UriKind::Audiobook),
        episodes: entities(UriKind::Episode),
        authors: entities(UriKind::Author),
        genres: entities(UriKind::Genre),
        top_results,
        sections: vec![
            SearchSection {
                after: 1,
                title: "Popular albums".into(),
                section_type: "GENERIC".into(),
                items: cards(UriKind::Album, text, 0, 10),
                ..Default::default()
            },
            SearchSection {
                after: 5,
                title: "Music videos".into(),
                section_type: "VIDEO_CONTENT".into(),
                items: clips,
                ..Default::default()
            },
        ],
        chip_order: [
            "TOP_RESULTS",
            "TRACKS",
            "VIDEOS",
            "ALBUMS",
            "ARTISTS",
            "PLAYLISTS",
            "PODCASTS",
            "EPISODES",
            "USERS",
            "GENRES",
            "AUDIOBOOKS",
            "AUTHORS",
        ]
        .map(Arc::from)
        .to_vec(),
    }
}

fn author_book(n: usize) -> gravify_state::feeds::Book {
    let shown = card(UriKind::Audiobook, ("release", n));
    gravify_state::feeds::Book {
        uri: shown.uri,
        title: TITLES[n % TITLES.len()].into(),
        images: shown.images,
        authors: vec![("Sam Blake".into(), Some(Uri::parse("spotify:author:writer").unwrap()))],
        description: "A journey through the history of the people who lived along the coast.".into(),
        rating: Some(4.68),
        topic: Some(("History".into(), None)),
        release_date: Some("2018-10-18T00:00:00Z".into()),
        duration_ms: 20_100_000,
        locked: n == 1,
        ..Default::default()
    }
}

fn release(kind: UriKind, n: usize) -> gravify_state::feeds::Release {
    let mut media = card(kind, ("release", n));
    media.title = TITLES[n % TITLES.len()].into();
    let creator = if kind == UriKind::Album { Uri::artist(&id(n)) } else { Uri::show(&id(n)) };
    let details: &[&str] =
        if kind == UriKind::Album { &["Album", "2 days ago"] } else { &["Episode", "Yesterday", "34 min 12 sec"] };
    // Every other episode is a video with a picture of its own. The rest have the colors of their cover.
    let wide = kind == UriKind::Episode && n % 6 == 5;
    if let Some(e) = media.episode.as_mut() {
        e.is_video = wide;
    }
    if wide {
        media.images = images(&format!("wide-{n}"), true);
    }
    let shades = media.color.filter(|_| kind == UriKind::Episode && n % 9 != 2);
    gravify_state::feeds::Release {
        wide,
        shades: shades.map(|c| (c, RgbColor::new(c.r / 3, c.g / 3, c.b / 3))),
        card: media,
        creators: vec![(NAMES[n % NAMES.len()].into(), Some(creator))],
        details: details.iter().map(|text| (*text).into()).collect(),
        description: if kind == UriKind::Episode {
            "A journey through the history of the people who lived along the coast.".into()
        } else {
            Default::default()
        },
        playable: true,
        unread_id: (n < 2).then(|| id(n).into()),
        ..Default::default()
    }
}

fn home(facet: Option<&str>) -> HomePage {
    let chip = |id: &str, label: &str| HomeChip { id: id.into(), label: label.into(), children: Vec::new() };
    let chips = vec![
        HomeChip { children: vec![chip("music-following-chip", "Following")], ..chip("music-chip", "Music") },
        HomeChip { children: vec![chip("podcasts-following-chip", "Following")], ..chip("podcasts-chip", "Podcasts") },
        chip("audiobooks-chip", "Audiobooks"),
    ];
    let mut sections = Vec::new();
    let mut add = |section_type: &str, title: &str, kind, n| {
        let i = sections.len();
        sections.push(HomeSection {
            uri: Uri::from_api(&format!("spotify:section:fake{i}")),
            section_type: section_type.into(),
            title: title.into(),
            items: cards(kind, title, 0, n),
            total_count: Some(n as u64),
            description: Some("A long walk by the coast. Songs and stories for a quiet evening.".into()),
            ..Default::default()
        });
    };
    match facet {
        Some("watch") => add("HomeWatchFeedSectionData", "Watch", UriKind::Track, 6),
        Some("preview") => add("HomeFeedBaselineSectionData", "Preview", UriKind::Episode, 1),
        Some("explicit-episodes") => {
            add("HomeGenericSectionData", "Explicit episodes", UriKind::Episode, 3);
            add("HomeFeedBaselineSectionData", "Featured explicit episode", UriKind::Episode, 1);
            // Card 0: explicit episode with release_date.
            sections[0].items[0].explicit = true;
            if let Some(ep) = sections[0].items[0].episode.as_mut() {
                ep.explicit = true;
                ep.release_date = Some("2026-12-20T00:00:00Z".into());
            }
            // Card 1: explicit episode without release_date (e.g. Entity / contentRatingsV2 card).
            sections[0].items[1].explicit = true;
            sections[0].items[1].subtitle = "Night Talk".into();
            sections[0].items[1].episode = None;
            // Card 2: non-explicit episode.
            sections[0].items[2].explicit = false;
            if let Some(ep) = sections[0].items[2].episode.as_mut() {
                ep.explicit = false;
            }
            // Big card: explicit episode.
            sections[1].items[0].explicit = true;
            if let Some(ep) = sections[1].items[0].episode.as_mut() {
                ep.explicit = true;
            }
            return HomePage { chips, sections, ..Default::default() };
        }
        Some("empty-promotion") => {
            add("HomePromotionSectionData", "", UriKind::Album, 0);
            add("HomeShortsSectionData", "", UriKind::Playlist, 8);
        }
        Some("music-following-chip") => add("HomeGenericSectionData", "New releases", UriKind::Album, 10),
        Some("podcasts-following-chip") => add("HomeGenericSectionData", "Latest episodes", UriKind::Episode, 30),
        Some("podcasts-chip") => add("HomeGenericSectionData", "Shows to try", UriKind::Show, 10),
        Some("audiobooks-chip") => add("HomeGenericSectionData", "Audiobooks", UriKind::Audiobook, 10),
        _ => {
            add("HomeShortsSectionData", "", UriKind::Playlist, 8);
            add("HomeGenericSectionData", "Made For Mira", UriKind::Playlist, 10);
            add("HomeRecentlyPlayedSectionData", "Recently played", UriKind::Artist, 10);
        }
    }
    if facet == Some("podcasts-following-chip") {
        for (i, card) in sections[0].items.iter_mut().enumerate() {
            let mut ep = episode(card.uri.clone(), i);
            ep.show_name = if i % 2 == 0 { "Quiet Hours" } else { "City Walks" }.into();
            card.subtitle = ep.show_name.clone();
            card.title = ep.name.clone();
            card.episode = Some(Box::new(ep));
        }
        return HomePage { chips, sections, ..Default::default() };
    }
    for (i, title) in NAMES.iter().enumerate() {
        add(
            "HomeFeedBaselineSectionData",
            title,
            [UriKind::Album, UriKind::Playlist, UriKind::Episode, UriKind::Audiobook][i % 4],
            1,
        );
    }
    if sections[0].section_type.as_ref() == "HomeShortsSectionData" {
        let mut episode = card(UriKind::Episode, "quiet hours");
        if let Some(ep) = episode.episode.as_mut() {
            ep.release_date = time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .ok()
                .map(Into::into);
            ep.finished = false;
            ep.played_ms = 60000;
        }
        sections[0].items[7] = episode.clone();
        sections[1].items[9] = episode;
    }
    HomePage { greeting: "Good evening".into(), chips, sections }
}

/// The first rows of the playlist `local-songs`. The file of the first one is on this PC.
pub const LOCAL_SONGS: [&str; 2] = [
    "spotify:local:Robin+Vale%2C+Ada+Moss:Harbour+Lights:Tide+Table:222",
    "spotify:local:Ivo+Lind:Paper+Boats:Low+Bridge:187",
];

/// What the runtime finds in the folders of the settings.
pub fn local_files() -> gravify_model::LocalSongs {
    let here = gravify_model::local::described(Uri::parse(LOCAL_SONGS[0]).unwrap(), "");
    let images = ImageSet::named("local-cover:harbour", None);
    gravify_model::LocalSongs::new([Track { playable: true, images, duration_ms: 222_070, ..here }])
}

/// A playlist with its mixing, if it has any.
fn playlist(uri: &Uri, at: usize, rows: usize) -> Playlist {
    let total = match uri.id() {
        "empty" => 0,
        "small" | "mixed" | "foreign-mixed" | "collab" => 5,
        "large" => 10_000,
        "local-songs" => 4,
        _ => 1234,
    };
    let is_mixed_fixture = matches!(uri.id(), "mixed" | "foreign-mixed" | "mixed-long");
    let raw_tracks = tracks(uri.as_str(), at, rows, total);
    let item = |(i, mut t): (usize, Track)| {
        let position = at + i;
        let next_uri = raw_tracks.get(i + 1).map(|n| n.uri.as_str().to_owned()).unwrap_or_default();
        let cur_uri = t.uri.as_str().to_owned();
        let content = if uri.id() == "row-audit" && (2..=4).contains(&position) {
            let mut e = episode(Uri::episode("episode"), position);
            e.is_chapter = position == 2;
            e.show_uri = Some(Uri::show(if e.is_chapter { "book" } else { "series" }));
            e.locked = position != 3;
            e.playable = !e.locked;
            PlaylistItemContent::Episode(Box::new(e))
        } else {
            if uri.id() == "row-audit" {
                t.uri = Uri::track(&format!("song{position}"));
                t.playable = !matches!(position, 1 | 5);
                t.explicit_disabled = position == 1;
            }
            if let (Some(address), "local-songs") = (LOCAL_SONGS.get(position), uri.id()) {
                // All that the service sends of such a song.
                t = gravify_model::local::described(Uri::parse(address).unwrap(), "");
            }
            PlaylistItemContent::Track(Box::new(t))
        };
        let mix = if is_mixed_fixture {
            let preset = match position {
                0 => TransitionPreset::SimpleFade,
                1 => TransitionPreset::BassSwap,
                2 => TransitionPreset::EqSwap,
                _ => TransitionPreset::None,
            };
            let bars = if position < 3 { Some(8) } else { None };
            let duration_ms = if position < 3 { 15_000 } else { 0 };
            PlaylistItemMix {
                decorated: true,
                transition: (!next_uri.is_empty()).then(|| TransitionRecipe {
                    overlap: Some(TransitionOverlap {
                        track_a_row_id: format!("{:016x}", position).into(),
                        track_b_row_id: format!("{:016x}", position + 1).into(),
                        start_a_ms: 80_000,
                        start_b_ms: 8_000,
                        duration_ms,
                        duration_bars: bars,
                        is_beatmatched: position < 3,
                        track_a_uri: cur_uri.into(),
                        track_b_uri: next_uri.into(),
                        bpm_a: 120.0 + position as f32 * 2.0,
                        bpm_b: 122.0 + position as f32 * 2.0,
                        item_speed_a: 1.0,
                        item_speed_b: 1.0,
                        ..Default::default()
                    }),
                    preset: Some(TransitionPresetData { id: preset, ..Default::default() }),
                    is_preset_id_override: position > 0,
                    ..Default::default()
                }),
                ..Default::default()
            }
        } else {
            Default::default()
        };
        PlaylistItem {
            uid: format!("{:016x}", at + i).into(),
            added_at: content.as_track().and_then(|t| t.added_at.clone()),
            added_by: Some(member()),
            content,
            mix,
        }
    };
    let mix = if is_mixed_fixture {
        PlaylistMix { mixed: true, has_custom_transitions: true, opted_out: false, ..Default::default() }
    } else {
        Default::default()
    };
    Playlist {
        made_for: None,
        header_image: if uri.id() == "banner" { images("banner", true) } else { Default::default() },
        uri: uri.clone(),
        name: "Songs for the Long Way Home".into(),
        description: "Windows down, volume up. Updated whenever it rains.".into(),
        owner: if matches!(uri.id(), "row-audit" | "banner") {
            PlaylistMember {
                username: "spotify".into(),
                display_name: "Spotify".into(),
                uri: Some(Uri::user("spotify")),
                ..Default::default()
            }
        } else if matches!(uri.id(), "public" | "foreign-mixed") || uri.id().starts_with("shared") {
            PlaylistMember {
                username: "test".into(),
                display_name: "Test".into(),
                uri: Some(Uri::user("test")),
                ..Default::default()
            }
        } else {
            member()
        },
        images: images(uri.as_str(), false),
        color: color(uri.as_str()),
        feed: images(&format!("clips-{}", uri.id()), false),
        feed_uri: Uri::from_api(&format!("spotify:watch-feed:playlist:{}", uri.id())),
        items: raw_tracks.clone().into_iter().enumerate().map(item).collect(),
        collaborators: if uri.id() == "shared-collab" { vec![member()] } else { Vec::new() },
        total_count: total as u64,
        total_duration_ms: total as u64 * 215_000,
        followers: Some(18_402),
        public: Some(uri.id() != "shared-private"),
        collaborative: matches!(uri.id(), "collab" | "shared-collab"),
        can_report: Some(matches!(uri.id(), "public" | "foreign-mixed")),
        can_leave: Some(uri.id().starts_with("shared")),
        revision: Some("1".into()),
        next_cursor: None,
        mix,
    }
}

/// Made up from the address, so that each song keeps its tempo and key (`222`).
fn audio(song: &Uri) -> TrackAudioInfo {
    const KEYS: [(&str, bool, &str, &str); 5] = [
        ("A", true, "8A", "#7ec8e3"),
        ("C", false, "8B", "#f4a261"),
        ("E", true, "9A", "#90be6d"),
        ("G", false, "9B", "#f9c74f"),
        ("F#", true, "11A", "#c77dff"),
    ];
    let n = song.as_str().bytes().fold(0usize, |n, b| (n * 31 + usize::from(b)) % 9973);
    let (key, minor, camelot, color) = KEYS[n % KEYS.len()];
    let key = MusicalKey { standard_key: key.into(), minor, camelot: camelot.into(), color: color.into() };
    // Songs of this PC are listened to, and few of their keys are clear.
    let (key, key_guess) = if song.kind() == UriKind::Local { (None, Some(key)) } else { (Some(key), None) };
    TrackAudioInfo { bpm: Some(100.0 + (n % 40) as f64), key, key_guess, ..Default::default() }
}

/// Made up from the address, so that each song keeps its 3-band waveform (`237`) with cached maxima.
fn waveform(song: &Uri) -> ThreeBandWaveform {
    let n = song.as_str().bytes().fold(0usize, |n, b| (n * 31 + usize::from(b)) % 9973);
    let band = |step: usize, shift: usize| (0..48).map(|k| ((k * step + n * shift) % 256) as i32).collect();
    ThreeBandWaveform {
        sample_rate: 44_100,
        sample_window_ms: 2_000,
        lows: band(7, 11),
        mids: band(13, 5),
        highs: band(17, 3),
        ..Default::default()
    }
    .with_maxima()
}

/// What the account saved of an artist.
fn saved_of(artist: &Uri) -> (Vec<Track>, Vec<EntityCard>) {
    if artist.id() == "late-saved" {
        (tracks("artist late saved", 0, 3, 3), cards(UriKind::Album, "late saved releases", 0, 2))
    } else {
        (tracks("artist saved", 0, 13, 13), cards(UriKind::Album, "saved releases", 0, 12))
    }
}

pub fn answer(query: &Query) -> Answer {
    answer_with_library(query, LIBRARY)
}

pub(crate) fn answer_with_library(query: &Query, count: usize) -> Answer {
    let rows = query.page();
    match query {
        Query::Account => Answer::Account(AccountProfile {
            uri: Uri::user("mira"),
            username: "mira".into(),
            display_name: "Mira Holt".into(),
            account_id: None,
            product: Some("premium".into()),
            country: Some("SE".into()),
            images: images("mira", false),
            color: color("mira"),
        }),
        Query::Home(facet) => Answer::Home(home(facet.as_deref())),
        Query::HomePreviews(items) => Answer::HomePreviews(
            items
                .iter()
                .map(|uri| FeedBaselineEntry {
                    uri: uri.clone(),
                    preview_items: vec![FeedPreviewItem {
                        uri: if uri.kind() == UriKind::Episode { uri.clone() } else { Uri::track(&id(uri)) },
                        name: "Coast".into(),
                        images: images("preview", false),
                        audio_preview_url: Some("https://example.invalid/preview".into()),
                        canvas_url: Some("https://example.invalid/canvas".into()),
                        ..Default::default()
                    }],
                })
                .collect(),
        ),
        Query::HomeSection(uri, at) => Answer::HomeSection(HomeSection {
            uri: Some(uri.clone()),
            title: "Made For Mira".into(),
            subtitle: None,
            items: {
                let mut items = cards(UriKind::Playlist, uri.as_str(), *at, rows.min(60usize.saturating_sub(*at)));
                // Exercise the extra line on row two in a three-column section.
                if *at == 0 {
                    for (card, title) in items.iter_mut().zip([
                        "Early morning",
                        "Low tide",
                        "Wide open",
                        "At the pier",
                        "After dark",
                        "Music for the long journey home",
                    ]) {
                        card.title = title.into();
                        card.subtitle = "Mira".into();
                    }
                }
                items
            },
            total_count: Some(60),
            ..Default::default()
        }),
        Query::Browse => Answer::Browse(
            (0..40)
                .map(|i| BrowseCategory {
                    uri: Uri::from_api(&format!("spotify:page:fake{i}")).expect("a valid address"),
                    title: of(&TITLES, i).into(),
                    color: color(&i.to_string()),
                    images: images(&i.to_string(), false),
                    ..Default::default()
                })
                .collect(),
        ),
        Query::BrowsePage(uri) => Answer::BrowsePage(BrowsePage {
            uri: uri.clone(),
            title: "Quiet Evenings".into(),
            subtitle: None,
            color: color(uri.as_str()),
            sections: (0..if uri.kind() == UriKind::Section { 1 } else { 4 })
                .map(|i| BrowseSection {
                    uri: Uri::from_api(&format!("spotify:section:browse{i}")),
                    title: of(&TITLES, i).into(),
                    items: cards(UriKind::Playlist, &i.to_string(), 0, rows),
                    subcategories: if i == 2 {
                        (0..8)
                            .map(|n| BrowseCategory {
                                uri: Uri::from_api(&format!("spotify:page:more{n}")).unwrap(),
                                title: TITLES[n].into(),
                                color: color(TITLES[n]),
                                images: images(TITLES[n], false),
                                ..Default::default()
                            })
                            .collect()
                    } else {
                        Vec::new()
                    },
                    total_count: Some(30),
                    next_cursor: None,
                })
                .collect(),
            next_cursor: None,
        }),
        Query::Suggestions(text) => Answer::Suggestions(SearchSuggestions {
            query: text.to_string().into(),
            completions: (0..4).map(|i| format!("{text} {}", of(&TITLES, i).to_lowercase()).into()).collect(),
            entities: [
                UriKind::Artist,
                UriKind::Track,
                UriKind::Episode,
                UriKind::Album,
                UriKind::Playlist,
                UriKind::Show,
            ]
            .map(|k| {
                let mut item = card(k, text);
                if text.len() > 80 {
                    item.title = text.clone();
                }
                if text.starts_with("film") && k == UriKind::Track {
                    item.images = images("film", true);
                    let song = tracks("film", 0, 1, 1).remove(0);
                    item.track = Some(Box::new(Track { is_video: true, ..song }));
                }
                item
            })
            .to_vec(),
        }),
        Query::RecentSearches => Answer::RecentSearches(
            [UriKind::Artist, UriKind::Album, UriKind::Playlist, UriKind::User]
                .into_iter()
                .cycle()
                .take(14)
                .enumerate()
                .map(|(i, kind)| {
                    let c = card(kind, i);
                    RecentSearchItem {
                        uri: c.uri,
                        kind,
                        title: c.title,
                        subtitle: c.subtitle,
                        images: c.images,
                        color: c.color,
                        duration_ms: c.duration_ms,
                        release: c.release,
                        ..Default::default()
                    }
                })
                .collect(),
        ),
        // Spotify answers with the best results and only counts the rest.
        Query::SearchAll(text) => Answer::Search(Box::new(search(text, 0, 0))),
        Query::Search(text, _, at) => Answer::Search(Box::new(search(text, *at, rows))),
        Query::Track(uri) => {
            let mut song = track(uri.clone(), 0);
            song.is_video = uri.id() == "video";
            if matches!(uri.id(), "video" | "solo") {
                song.album = None
            }
            let x = Uri::album("x");
            if tracks(x.as_str(), 0, 14, 14).iter().any(|t| t.uri == *uri) {
                song.album = Some(AlbumRef { uri: x, name: "X".into() })
            }
            Answer::Track(Box::new(song))
        }
        Query::Album(uri, at) => {
            let total = 14;
            let mut songs = tracks(uri.as_str(), *at, rows, total);
            if uri.id() == "upcoming" {
                for (i, song) in songs.iter_mut().enumerate() {
                    song.playable = i == 0 || i == 3
                }
            }
            if uri.id() == "double" {
                for song in songs.iter_mut().skip(7) {
                    song.disc_number = 2;
                    song.track_number -= 7
                }
            }
            let album = Album {
                feed: images(&format!("clips-{}", uri.id()), false),
                feed_uri: Uri::from_api(&format!("spotify:watch-feed:album:{}", uri.id())),
                shades: None,
                uri: uri.clone(),
                name: of(&TITLES, uri.as_str()).into(),
                artists: vec![artist("one")].into(),
                release_kind: ReleaseKind::Album,
                release_date: date(77),
                images: images(uri.as_str(), false),
                color: color(uri.as_str()),
                tracks: songs,
                total_tracks: total as u64,
                total_duration_ms: total as u64 * 231_000,
                label: Some("Quiet Valley Records".into()),
                copyrights: vec!["© 2024 Quiet Valley Records".into(), "℗ 2024 Quiet Valley Records".into()],
                saved: Some(false),
                next_cursor: None,
            };
            let release = match uri.id() {
                "upcoming" => Some(90000.),
                "recent" => Some(-300.),
                "past" => Some(-172801.),
                _ => None,
            };
            Answer::AlbumPage(Box::new(gravify_state::music::AlbumPage {
                album,
                release,
                artist_image: Default::default(),
                released_album: release.map(|_| Uri::album("released")),
                versions: vec![AlbumRef { uri: Uri::album("alternate"), name: "Deluxe edition".into() }],
                more: cards(UriKind::Album, "more albums", 0, 8),
                ..Default::default()
            }))
        }
        Query::Artist(uri) => {
            let bio = "Four friends from a town with one street. They record at night, when the trains have stopped. ";
            let artist = Artist {
                feed: images(&format!("clips-{}", uri.id()), false),
                feed_uri: Uri::from_api(&format!("spotify:watch-feed:artist:{}", uri.id())),
                shades: None,
                uri: uri.clone(),
                name: "The Lanterns".into(),
                verified: true,
                monthly_listeners: 4_381_022,
                followers: 912_004,
                bio: bio.repeat(5).into(),
                bio_links: Vec::new(),
                bio_own: true,
                avatar: images(uri.as_str(), false),
                header_image: images("header", true),
                gallery: (0..if uri.id() == "quiet" { 0 } else { 3 })
                    .map(|i| images(&format!("gallery{i}"), i != 1))
                    .collect(),
                color: color(uri.as_str()),
                external_links: ["FACEBOOK", "INSTAGRAM", "TWITTER", "WIKIPEDIA"]
                    .into_iter()
                    .filter(|_| uri.id() != "quiet")
                    .map(|name| ArtistExternalLink {
                        name: name.into(),
                        url: format!("https://example.org/{name}").into(),
                    })
                    .collect(),
                top_cities: (0..if uri.id() == "quiet" { 0 } else { 5u64 })
                    .map(|i| ArtistCity {
                        city: of(&NAMES, i).into(),
                        country: "SE".into(),
                        listeners: 90_000 - i * 7000,
                    })
                    .collect(),
                top_tracks: tracks(uri.as_str(), 0, 10, 10),
                latest_release: Some(album(1)),
                popular_releases: (0..10).map(album).collect(),
                albums: (10..22).map(album).collect(),
                singles: (22..40).map(album).collect(),
                compilations: (40..43).map(album).collect(),
                appears_on: cards(UriKind::Album, "appears", 0, 10),
                featuring: cards(UriKind::Playlist, "featuring", 0, 10),
                related_artists: cards(UriKind::Artist, "related", 0, 10),
                saved: Some(true),
            };
            let concerts = if uri.id() == "quiet" {
                Vec::new()
            } else {
                evenings(4)
            };
            Answer::ArtistDetails(Box::new(gravify_state::music::ArtistDetails {
                artist,
                concerts,
                location: "North Shore".into(),
                rank: Some(77),
                pick: Some(EntityCard {
                    subtitle: Default::default(),
                    ..card(
                        match uri.id() {
                            "video" => UriKind::Track,
                            "pick-release" => UriKind::Album,
                            _ => UriKind::Playlist,
                        },
                        5,
                    )
                }),
                pick_release: (uri.id() == "pick-release").then_some((ReleaseKind::Ep, false)),
                pick_comment: if uri.id() == "pick-release" { "Out now" } else { "" }.into(),
                pick_backdrop: if uri.id() == "pick-release" { images("backdrop", true) } else { Default::default() },
                pick_video: uri.id() == "video",
                banned: uri.id() == "banned",
                saved_tracks: if uri.id() == "late-saved" { Vec::new() } else { tracks("artist saved", 0, 13, 13) },
                saved_releases: if uri.id() == "late-saved" {
                    Vec::new()
                } else {
                    cards(UriKind::Album, "saved releases", 0, 12)
                },
                playlists: cards(UriKind::Playlist, "artist playlists", 0, 8),
                discovered: cards(UriKind::Playlist, "discovered", 0, 8),
                videos: cards(UriKind::Track, "videos", 0, 4),
                ..Default::default()
            }))
        }
        Query::ArtistSaved(uri) => {
            let (songs, releases) = saved_of(uri);
            let tracks = songs.iter().map(|song| song.uri.clone()).collect();
            Answer::ArtistSaved(Box::new(ArtistSaved { tracks, releases }))
        }
        Query::ArtistSavedSongs(uri, songs) => {
            let mut items = saved_of(uri).0;
            items.retain(|song| songs.contains(&song.uri));
            Answer::Tracks(Page { items, ..Page::default() })
        }
        Query::ReleaseKinds(albums) => Answer::ReleaseKinds(
            albums.iter().filter(|u| number(u.as_str(), 3) == 0).map(|u| (u.clone(), ReleaseKind::Single)).collect(),
        ),
        Query::Discography(uri, _, at) => {
            let items = (*at..45.min(at + rows))
                .map(|i| AlbumSummary { track_count: Some(14), ..album((uri.as_str(), i)) })
                .collect();
            Answer::Discography(page(items, *at, 45))
        }
        Query::Shelf(uri, kind) => Answer::Cards(cards(
            match kind {
                ArtistShelfKind::Related => UriKind::Artist,
                ArtistShelfKind::AppearsOn => UriKind::Album,
                ArtistShelfKind::Featuring => UriKind::Playlist,
            },
            uri.as_str(),
            0,
            20,
        )),
        Query::Playlist(uri, at) => {
            let mut list = playlist(uri, *at, rows);
            // The mixing comes with an answer of its own.
            list.mix = Default::default();
            list.items.iter_mut().for_each(|row| row.mix = Default::default());
            Answer::Playlist(Box::new(list))
        }
        Query::Mix(uri) => {
            let list = playlist(uri, 0, 10_000);
            let items = list.items.into_iter();
            let items = items.map(|row| (Some(row.uid), Some(row.content.uri().clone()), row.mix)).collect();
            Answer::Mix(Box::new(PlaylistLens { mix: list.mix, items }))
        }
        Query::TrackAudio(songs) => Answer::TrackAudio(songs.iter().map(|song| (song.clone(), audio(song))).collect()),
        Query::TrackWaveforms(songs) => {
            Answer::TrackWaveforms(songs.iter().map(|song| (song.clone(), waveform(song))).collect())
        }
        Query::Recommendations(uri, n, ..) => Answer::Tracks(page(tracks(&format!("{uri}/{n}"), 0, 5, 5), 0, 5)),
        Query::Collection(kind,at)=>{
            let total=3000;
            let items=(*at..(*at+rows).min(total)).map(|i|PlaylistItem{
                uid:id((kind,i)).into(),added_at:None,added_by:None,
                content:match kind{
                    gravify_state::feeds::Collection::Episodes=>PlaylistItemContent::Episode(Box::new(episode(Uri::episode(&id(i)),i))),
                    gravify_state::feeds::Collection::Local=>PlaylistItemContent::Track(Box::new(track(Uri::parse(&format!("spotify:local:Demo:Collection:Song{i}:180")).unwrap(),i))),
                },
                mix: Default::default(),
            }).collect();
            Answer::Collection(page(items,*at,total))
        }
        Query::Author(uri)=>Answer::Author(Box::new(gravify_state::feeds::Author{
            person:EntityCard{uri:uri.clone(),kind:UriKind::Author,title:"Sam Blake".into(),images:images("author",false),color:color("author"),round:true,..Default::default()},
            books:(0..7).map(author_book).collect(),
            about:"Sam Blake writes about landscapes and migration. The first book grew from a trip to an island in the North Sea.".into(),
            following:false,
        })),
        Query::Recents(filter)=>{
            use gravify_state::feeds::{Recent,History,Filter};
            let mut entries=Vec::new();
            for day in ["Today","Yesterday","This week"]{
                entries.push(Recent::Date(day.into()));
                for i in 0..11{
                    let kind=match filter{ Filter::Podcasts=>UriKind::Episode,Filter::Music=>UriKind::Album,Filter::All=>[UriKind::Playlist,UriKind::Artist,UriKind::Episode,UriKind::Album][i%4]};
                    let mut entry=gravify_state::feeds::Entry::from(card(kind,(day,i)));
                    if i%3==0 {
                        entry.children=(0..3).map(|n|card(UriKind::Track,(day,i,n)).into()).collect();
                    }
                    if i==3 {
                        // Songs of several albums, which have no page together.
                        entry.unnamed=true;
                        entry.item.title="9 songs played".into();
                        entry.item.images=Default::default();
                        entry.line.clear();
                    }
                    if i==6 {
                        (entry.saved,entry.stacked)=(true,true);
                    }
                    entries.push(Recent::Item(Arc::new(entry)));
                }
            }
            Answer::Recents(History::new(entries))
        }
        Query::Releases(filter)=>{
            use gravify_state::feeds::Filter;
            Answer::Releases((0..50).map(|i|release(match filter{
                Filter::Podcasts=>UriKind::Episode,
                Filter::All if i%3==2=>UriKind::Episode,
                _=>UriKind::Album,
            },i)).collect())
        }
        Query::LikedSongs(at) => {
            Answer::Tracks(page(tracks("liked", *at, rows, 640), *at, 640))
        }
        Query::LikedGenres => Answer::LikedGenres(liked_genres()),
        Query::LikedLength => Answer::LikedLength(640 * 215_000),
        Query::Taste => Answer::Taste(Default::default()),
        Query::Hidden => {
            Answer::Hidden(Box::default())
        }
        Query::Destinations(view, at) => Answer::Destinations(destinations(view, *at, rows, count)),
        Query::Library(view, at) => {
            let mut kept = Vec::new();
            library_level(count, view, view.folder.as_ref(), 0, &mut kept);
            Answer::Library(LibraryPage {
                total_count: kept.len() as u64,
                items: kept.into_iter().skip(*at).take(rows).collect(),
                available_filters: [
                    "Playlists",
                    "Podcasts & Shows",
                    "Albums",
                    "Artists",
                    "Events",
                    "Audiobooks",
                    "Authors",
                    // The server may name it. gravify downloads nothing, so it must not show it.
                    "Downloaded",
                ]
                .map(Arc::from)
                .to_vec(),
                next_cursor: None,
            })
        }
        Query::RecentArtists(_) => Answer::People(page((0..50).map(|n| person(n * 3)).collect(), 0, 50)),
        Query::ProfilePrivacy => Answer::ProfilePrivacy(gravify_model::ProfilePrivacySettings {
            allow_follows: true,
            show_follows: true,
            show_published_playlists: true,
        }),
        Query::ListShuffles => Answer::ListShuffles(Vec::new()),
        Query::AccountSettings => Answer::AccountSettings(gravify_model::AccountSettings {
            allow_explicit: true,
            explicit_locked: false,
            autoplay: true,
            share_activity: true,
            all_followers: Some(true),
            top_artists: true,
            new_playlists_public: Some(true),
            private_session_seconds: Some(21600),
            jam: gravify_model::jam::Tier::Premium,
            lossless: false,
        }),
        Query::ProfileActions(_) => Answer::ProfileActions(gravify_state::store::ProfileActions {
            blocked: Some(false),
            activity_hidden: Some(false),
            report_url: Some("https://example.invalid/report".into()),
        }),
        Query::Profile(name) if &**name == "empty" => Answer::Profile(Box::new(Profile {
            uri: Uri::user(name),
            username: name.clone(),
            display_name: "Empty".into(),
            ..Default::default()
        })),
        Query::Profile(name) => Answer::Profile(Box::new(Profile {
            uri: Uri::user(name),
            username: name.to_string().into(),
            display_name: "Mira Holt".into(),
            images: images(name, false),
            color: color(name),
            followers_count: 1204,
            following_count: 87,
            is_following: false,
            is_verified: false,
            is_current_user: &**name == "mira",
            allow_follows: true,
            show_follows: true,
            pronouns: "".into(),
            location: "".into(),
            bio: "Collects songs about trains.".into(),
            public_playlists: page((0..10).map(playlist_summary).collect(), 0, 31),
            followers: page((0..10).map(person).collect(), 0, 1204),
            following: page((20..30).map(person).collect(), 0, 87),
            recent_artists: (0..10).map(|n| person(n * 3)).collect(),
            top_artists: page(cards(UriKind::Artist, "top", 0, 10), 0, 50),
            top_tracks: page(tracks("top", 0, 4, 4), 0, 50),
        })),
        Query::Followers(_, at) => {
            Answer::People(page((*at..1204.min(at + rows)).map(|n| person(n as u64)).collect(), *at, 1204))
        }
        Query::Following(_, at) => {
            Answer::People(page((*at..87.min(at + rows)).map(|n| person(n as u64 + 9)).collect(), *at, 87))
        }
        Query::PublicPlaylists(_, at) => {
            Answer::Playlists(page((*at..31.min(at + rows)).map(|n| playlist_summary(n as u64)).collect(), *at, 31))
        }
        Query::TopContent(_) => Answer::TopContent(TopContent {
            artists: page(cards(UriKind::Artist, "top", 0, 50), 0, 50),
            tracks: page(tracks("top", 0, 50, 50), 0, 50),
        }),
        Query::ShowEpisodes(uri, view, at) => {
            use gravify_state::store::EpisodeFilter;
            let search = view.text.to_lowercase();
            let mut indices: Vec<_> = (0..180)
                .filter(|i| match view.filter {
                    EpisodeFilter::All => true,
                    EpisodeFilter::Unplayed => i % 7 != 5,
                    EpisodeFilter::InProgress => i % 3 == 1 && i % 7 != 5,
                })
                .filter(|i| {
                    search.is_empty()
                        || format!("{}. {}", i + 1, TITLES[i % TITLES.len()]).to_lowercase().contains(&search)
                })
                .collect();
            if view.oldest {
                indices.reverse();
            }
            let items = indices
                .iter()
                .skip(*at)
                .take(rows)
                .map(|&i| episode(Uri::episode(&id((uri.as_str(), i))), i))
                .collect();
            Answer::ShowEpisodes(page(items, *at, indices.len()))
        }
        Query::Show(uri, _) if matches!(uri.id(), "book" | "gaps" | "locked" | "capped" | "coming") => Answer::Show(Box::new(Show {
            uri: Uri::audiobook(uri.id()),
            media_type: "AUDIOBOOK".into(),
            ..Default::default()
        })),
        Query::Show(uri, at) => Answer::Show(Box::new(Show {
            uri: uri.clone(),
            name: "Quiet Hours".into(),
            publisher: "Mira Holt".into(),
            description: "Two people, one microphone and no plan. ".repeat(12).into(),
            links: Vec::new(),
            images: images(uri.as_str(), false),
            color: color(uri.as_str()),
            media_type: "AUDIO".into(),
            playable: true,
            rating: Some(ShowRating { average: 4.8, total_ratings: 5123 }),
            topics: ["Society & Culture", "Interviews"]
                .map(|t| TopicTag {
                    title: t.into(),
                    uri: Uri::from_api("spotify:genre:fake").expect("a valid address"),
                })
                .to_vec(),
            trailer: Some(Box::new(episode(Uri::episode("preview"), 0))),
            episodes: (*at..180.min(at + rows))
                .map(|i| match uri.id() {
                    // Two of them are not allowed in this country.
                    "withheld" if i == 0 || i == 2 => Default::default(),
                    _ => episode(Uri::episode(&id((uri.as_str(), i))), i),
                })
                .collect(),
            total_episodes: 180,
            next_cursor: None,
        })),
        Query::BookDetails(uri) => Answer::BookDetails(Box::new(gravify_state::store::BookDetails {
            author_uris: vec![Uri::from_api("spotify:author:writer").unwrap()],
            sample: Some(episode(Uri::episode("sample"), 0)),
            resume: Some(Uri::episode(&id((uri.as_str(), 1usize)))),
            duration_ms: 36_000_000,
            position_ms: 3_000_000,
            release_date: Some("Dec 12, 2026".into()),
            signifier: Some("Included in Premium".into()),
            capped: uri.id() == "capped",
            ..Default::default()
        })),
        Query::Audiobook(uri, _) if uri.id() == "coming" => Answer::Audiobook(Box::new(Audiobook {
            uri: uri.clone(),
            name: "The Lighthouse Keeper's Return".into(),
            authors: vec!["Ida Lund".into(), "Tomás Rey".into()],
            description: "The radio is quiet until a letter comes from the other side of the bay. ".repeat(18).into(),
            images: images(uri.as_str(), false),
            color: color(uri.as_str()),
            coming: Some(Box::new(ComingBook {
                release: "2027-10-14T00:00:00Z".into(),
                release_unix: 1_823_472_000,
                duration_ms: 32_000_000,
                explicit: true,
                topics: ["Fiction", "Mystery & Thriller"]
                    .map(|title| TopicTag { title: title.into(), uri: Uri::from_api("spotify:genre:crime").unwrap() })
                    .to_vec(),
                author_uris: vec![Uri::from_api("spotify:author:writer").unwrap()],
            })),
            ..Default::default()
        })),
        Query::Audiobook(uri, at) => Answer::Audiobook(Box::new(Audiobook {
            uri: uri.clone(),
            name: "The Lighthouse Keeper's Radio".into(),
            authors: vec!["Ida Lund".into()],
            narrators: vec!["Tomás Rey".into()],
            publisher: "Quiet Valley".into(),
            description: "A keeper, a radio and a voice that knows her name. ".repeat(24).into(),
            images: images(uri.as_str(), false),
            color: color(uri.as_str()),
            playable: uri.id() != "locked",
            rating: Some(ShowRating { average: 4.6, total_ratings: 812 }),
            chapters: (*at..24.min(at + rows))
                .map(|i| {
                    let mut chapter = episode(Uri::episode(&id((uri.as_str(), i))), i);
                    chapter.is_chapter = true;
                    chapter.show_uri = Some(uri.clone());
                    chapter.release_date = None;
                    chapter.is_video = false;
                    if uri.id() == "gaps" && i % 3 == 1 {
                        return Episode::default();
                    }
                    chapter
                })
                .collect(),
            total_chapters: 24,
            next_cursor: None,
            coming: None,
        })),
        Query::Episode(uri) => {
            let mut e = episode(uri.clone(), 3);
            if uri.id()=="resume" {e.played_ms=234000;}
            if uri.id() == "links" {
                let text = "A guest who brought tea.\nwww.example.com/tea\nTheir shop\n\nThe second paragraph is here.";
                let link = |words: &str, to: &str| {
                    let from = text.find(words).expect("words of the text");
                    TextLink { from, end: from + words.len(), to: to.into() }
                };
                e.links = vec![
                    link("www.example.com/tea", "https://www.example.com/tea"),
                    link("Their shop", "https://open.spotify.com/show/shop"),
                ];
                e.description = text.into();
            } else if uri.id() == "chapter" {
                e.is_chapter = true;
                e.show_uri = Some(Uri::show("book"));
            } else if uri.id() != "plain" {
                e.transcript_url = Some("https://example.invalid/read-along".into());
                e.description =
                    format!("0:00 Introduction. 1:30 The guest arrives. {}", e.description.repeat(3)).into();
            }
            Answer::Episode(Box::new(e))
        }
        Query::EpisodeSections(uri) => {
            use gravify_state::store::{EpisodeSections, Passage};
            let mut data = EpisodeSections::default();
            if uri.id() != "plain" {
                data.transcript = (0..180)
                    .map(|i| Passage {
                        start_ms: Some(i * 3000),
                        text: "A long talk about small things, with a guest who brought tea.".into(),
                    })
                    .collect();
                data.chapters = (0..40)
                    .map(|i| Passage { start_ms: Some(i * 15000), text: format!("Chapter {}", i + 1).into() })
                    .collect();
            }
            Answer::EpisodeSections(data)
        }
        Query::Canvas(_) => Answer::Canvas(None),
        Query::Shape(_) => Answer::Shape(None),
        Query::ArtistFacts(uri) => Answer::ArtistFacts(if uri.id() == "quiet" { Vec::new() } else { artist_facts() }),
        Query::NowPlaying(uri) => Answer::NowPlaying(Box::new(gravify_state::NowPlaying {
            related_videos: cards(UriKind::Track, uri.as_str(), 0, 4),
            ..Default::default()
        })),
        Query::ActivityAudience => Answer::ActivityAudience(Some(12)),
        Query::FriendActivity => Answer::FriendActivity(
            (0..12)
                .map(|i| gravify_state::Activity {
                    user: ProfilePerson {
                        uri: Uri::parse(&format!("spotify:user:{}", id(i))).unwrap(),
                        name: NAMES[i % NAMES.len()].into(),
                        images: images(&id(i), false),
                        ..Default::default()
                    },
                    track: track(Uri::track(&id(i)), i),
                    age_ms: i as u64 * 660_000,
                    ..Default::default()
                })
                .collect(),
        ),
        Query::Lyrics(uri) => Answer::Lyrics(Lyrics {
            alternatives: Vec::new(),
            sync_type: LyricsSyncType::LineSynced,
            lines: (0..40u64)
                .map(|i| LyricLine {
                    start_ms: 4000 + i * 4300,
                    end_ms: None,
                    words: of(&TITLES, (uri.as_str(), i)).into(),
                    transliterated_words: None,
                    syllables: Vec::new(),
                })
                .collect(),
            provider: Some("Musixmatch".into()),
            provider_display_name: Some("Musixmatch".into()),
            language: Some("en".into()),
            is_rtl: false,
            colors: None,
            has_vocal_removal: false,
        }),
        Query::TrackDetails(uri) => {
            let track = track(uri.clone(), 0);
            Answer::TrackDetails(Box::new(gravify_model::TrackMetadata {
                gid: "".into(),
                original_title: None,
                popularity: Some(47),
                has_lyrics: true,
                label: Some("Quiet Valley Records".into()),
                release_date: gravify_model::ReleaseDate {
                    year: Some(2019),
                    month: Some(4),
                    day: Some(12),
                    iso: Some("2019-04-12".into()),
                },
                media_type: None,
                isrc: Some("QZABC1900042".into()),
                track,
            }))
        }
        Query::Credits(uri) => {
            let artists = track(uri.clone(), 0).artists;
            let contributor = |name: &str, role: &str, i: u32| {
                let artist = artists.get(i as usize).filter(|_| name == "Performers");
                CreditContributor {
                    name: artist.map_or_else(|| of(&NAMES, (uri.as_str(), name, i)).into(), |a| a.name.clone()),
                    role: role.into(),
                    uri: artist.map(|a| a.uri.clone()),
                }
            };
            Answer::Credits(TrackCredits {
                groups: [
                    ("Performers", "Main Artist"),
                    ("Writing & Arrangement", "Composer"),
                    ("Production & Engineering", "Producer"),
                ]
                .map(|(name, role)| CreditGroup {
                    name: name.into(),
                    contributors: (0..3).map(|i| contributor(name, role, i)).collect(),
                })
                .to_vec(),
                sources: vec!["Quiet Valley Records".into()],
            })
        }
        Query::Shades(_) => Answer::Shades(None),
        Query::Concerts(ask) => Answer::Concerts(concerts::answer(ask)),
        Query::WatchFeed(uri, at) => {
            let total = 5usize;
            let end = (*at + rows).min(total);
            let items = (*at..end)
                .map(|i| {
                    let t = track(Uri::track(&format!("wf-{}-{i}", uri.id())), i);
                    let album_uri = t.album.as_ref().map(|a| a.uri.clone()).unwrap_or_else(|| Uri::album("harbor"));
                    let album_name =
                        t.album.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| Arc::from("Harbor"));
                    WatchFeedItem {
                        uri: t.uri.clone(),
                        name: t.name.clone(),
                        album_uri: Some(album_uri),
                        album_name,
                        album_cover: t.images.clone(),
                        color: t.color,
                        artists: t
                            .artists
                            .iter()
                            .map(|a| WatchFeedArtist {
                                uri: a.uri.clone(),
                                name: a.name.clone(),
                                avatar: images(a.uri.as_str(), false),
                                saved: Some(i == 0),
                                monthly_listeners: Some(120_000 + i as u64 * 15_000),
                            })
                            .collect(),
                        canvas_url: Some(format!("https://example.invalid/watch-feed/{i}.mp4").into()),
                        canvas_thumbnail: images(&format!("wf-poster-{i}"), false),
                        explicit: i % 2 == 1,
                        share_url: Some(format!("https://open.spotify.com/track/{}", t.uri.id()).into()),
                        hashtags: vec![
                            WatchFeedHashtag {
                                title: "#late-night".into(),
                                uri: Uri::from_api("spotify:genre:late-night").unwrap(),
                            },
                            WatchFeedHashtag {
                                title: "#coast".into(),
                                uri: Uri::from_api("spotify:genre:coast").unwrap(),
                            },
                        ],
                    }
                })
                .collect();
            Answer::WatchFeed(WatchFeedPage {
                items,
                next_offset: (end < total).then_some(end as u64),
                total_count: Some(total as u64),
            })
        }
        Query::Placed => Answer::Placed(Default::default()),
        Query::Tint(url) => Answer::Tint(color(url)),
        Query::Saved(uris) => Answer::Saved(uris.iter().map(|u| (u.clone(), number(u.as_str(), 3) == 0)).collect()),
    }
}

/// A light picture of the user: pink in the middle and nearly white at its edges. Others are read from their file.
pub fn own_picture(path: &str) -> Option<Opened> {
    if path.ends_with("/pastel.png") {
        return Some(Opened { frames: Box::new(Pastel { seen: false }), version: 1 });
    }
    gravify_runtime::own_picture::open(path)
}

struct Pastel {
    seen: bool,
}

impl Frames for Pastel {
    fn next(&mut self) -> Option<std::time::Duration> {
        (!std::mem::replace(&mut self.seen, true)).then_some(std::time::Duration::from_millis(100))
    }

    fn size(&self) -> (u32, u32) {
        (1920, 1200)
    }

    fn picture(&self, within: (u32, u32)) -> Picture {
        let height = within.1.min(within.0 * 10 / 16).max(1);
        let width = height * 16 / 10;
        let at = |i: u32, size: u32| i as f32 / size as f32 * 2.0 - 1.0;
        let pixel = |i: u32| {
            let away = at(i % width, width).hypot(at(i / width, height) * 0.6).min(1.0);
            [255, 145 + (100.0 * away) as u8, 184 + (56.0 * away) as u8, 255]
        };
        Picture::new(width, height, (0..width * height).flat_map(pixel).collect())
    }
}

/// A two color picture that depends only on its address.
pub fn picture(request: PictureRequest) -> PictureAnswer {
    let seed = request.url.rsplit_once('/').map_or(&*request.url, |(name, _)| name);
    let [a, b] = [0u32, 1].map(|n| [0u32, 1, 2].map(|c| 30.0 + number((seed, n, c), 200) as f32));
    let (width, height) = request.px;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let t = (u + v) / 2.0;
            // A ring shows whether the picture is stretched.
            let lift = if (0.28..0.32).contains(&(u - 0.5).hypot(v - 0.5)) { 25.0 } else { 0.0 };
            rgba.extend((0..3).map(|c| (a[c] * (1.0 - t) + b[c] * t + lift) as u8));
            rgba.push(255);
        }
    }
    PictureAnswer { request, picture: Some(Picture::new(width, height, rgba)) }
}

pub(crate) fn miniplayer(page: &str) -> Report {
    let mut report = playing();
    let now = Arc::make_mut(report.playing.as_mut().unwrap());
    match page {
        "/miniplayer/video" | "/miniplayer/episode" => {
            let video = page == "/miniplayer/video";
            let episode = episode(Uri::episode(&id("mini")), if video { 3 } else { 2 });
            report.duration_ms = episode.duration_ms;
            now.item = PlaylistItemContent::Episode(Box::new(episode));
            if video {
                now.kind = PlayingKind::Video;
            }
        }
        "/miniplayer/ad" => {
            now.kind = PlayingKind::Ad;
            report.allowed = Allowed { pause: true, resume: true, ..Default::default() };
        }
        _ => {}
    }
    report
}

pub fn playing() -> Report {
    let song = track(Uri::track(&id("playing")), 5);
    Report {
        duration_ms: song.duration_ms,
        playing: Some(Arc::new(Playing {
            item: PlaylistItemContent::Track(Box::new(song)),
            uid: "now".into(),
            kind: PlayingKind::Audio,
        })),
        context: Some(Context { uri: Uri::playlist(&id("context")), name: "Songs for the Long Way Home".into() }),
        is_playing: false,
        position_ms: 72_000,
        speed: 1.0,
        volume: Some(0.62),
        allowed: Allowed {
            resume: true,
            pause: true,
            previous: true,
            next: true,
            seek: true,
            shuffle: true,
            smart_shuffle: true,
            repeat_context: true,
            repeat_track: true,
            speed: false,
            queue: true,
        },
        ..Report::default()
    }
}

pub fn queue(manual: usize, context: usize, history: usize) -> gravify_state::Queue {
    use gravify_state::{Queue, QueueRow, QueueSource};
    let rows = |count: usize, manual: usize| {
        (0..count)
            .map(|i| QueueRow {
                queued_by: None,
                uid: format!("row-{i}").into(),
                item: PlaylistItemContent::Track(Box::new(track(Uri::track(&id(i)), i))),
                source: if i < manual { QueueSource::User } else { QueueSource::Context },
            })
            .collect()
    };
    Queue { upcoming: rows(manual + context, manual), history: Some(rows(history, 0)), ..Default::default() }
}

fn liked_genres() -> Vec<Arc<gravify_state::music::Tag>> {
    ["Acoustic", "Pop", "Soul", "Electronic", "Rock", "Instrumental", "Jazz", "Ambient"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let tracks = (i..640usize).step_by(8).map(|j| Uri::track(&id(("liked", j)))).collect();
            Arc::new(gravify_state::music::Tag { name: label.into(), tracks })
        })
        .collect()
}
