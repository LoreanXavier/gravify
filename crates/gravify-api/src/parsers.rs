//! JSON and protobuf response parsers mapping Spotify payloads into `gravify-model` types.

use crate::described::described;
use crate::error::ApiError;
use crate::wire::{decode_fields, first_string, first_varint};
use gravify_model::*;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

const IMAGE_CDN_PREFIX: &str = "https://i.scdn.co/image/";

fn arc_str(s: &str) -> Arc<str> {
    Arc::from(s)
}

fn opt_arc_str(v: Option<&Value>) -> Option<Arc<str>> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(arc_str)
}

pub fn parse_images(v: &Value) -> ImageSet {
    let arr = if v.is_array() {
        v.as_array()
    } else if let Some(sources) = v.get("sources").and_then(Value::as_array) {
        Some(sources)
    } else if let Some(sources) = v.pointer("/data/sources").and_then(Value::as_array) {
        Some(sources)
    } else if let Some(first) = v.pointer("/items/0/sources").and_then(Value::as_array) {
        Some(first)
    } else if let Some(sources) = v.pointer("/image/data/sources").and_then(Value::as_array) {
        Some(sources)
    } else {
        v.pointer("/image/sources").and_then(Value::as_array)
    };

    let Some(items) = arr else {
        return ImageSet::default();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) else {
            continue;
        };
        let width = item
            .get("width")
            .or_else(|| item.get("maxWidth"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        let height = item
            .get("height")
            .or_else(|| item.get("maxHeight"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        out.push(Image::named(url, width, height));
    }
    ImageSet::from_vec(out)
}

pub fn parse_extracted_color_obj(v: &Value) -> Option<ExtractedColor> {
    let target = v.get("extractedColors").or_else(|| v.get("extractedColorSet")).unwrap_or(v);
    let raw = target.pointer("/colorRaw/hex").and_then(Value::as_str).and_then(RgbColor::from_hex);
    let dark = target.pointer("/colorDark/hex").and_then(Value::as_str).and_then(RgbColor::from_hex);
    let light = target.pointer("/colorLight/hex").and_then(Value::as_str).and_then(RgbColor::from_hex);
    if raw.is_some() || dark.is_some() || light.is_some() {
        return Some(ExtractedColor { raw, dark, light });
    }
    if let Some(hex) = target.get("hex").and_then(Value::as_str).and_then(RgbColor::from_hex) {
        return Some(ExtractedColor { raw: Some(hex), dark: None, light: None });
    }
    None
}

fn find_color(v: &Value) -> Option<RgbColor> {
    if let Some(ec) = parse_extracted_color_obj(v) {
        if let Some(c) = ec.primary() {
            return Some(c);
        }
    }
    match v {
        Value::Object(map) => {
            for k in ["extractedColors", "extractedColorSet", "coverArt", "images", "avatar", "avatarImage", "visuals"]
            {
                if let Some(child) = map.get(k) {
                    if let Some(c) = find_color(child) {
                        return Some(c);
                    }
                }
            }
            if let Some(first) = map.get("items").and_then(Value::as_array).and_then(|a| a.first()) {
                if let Some(c) = find_color(first) {
                    return Some(c);
                }
            }
            None
        }
        _ => None,
    }
}

fn parse_release_date(v: &Value) -> ReleaseDate {
    let date = v.get("date").unwrap_or(v);
    let iso = opt_arc_str(date.get("isoString"));
    let year = date
        .get("year")
        .and_then(Value::as_u64)
        .and_then(|y| u32::try_from(y).ok())
        .or_else(|| iso.as_deref().and_then(|s| s.get(..4)).and_then(|s| s.parse().ok()));
    // The page of an album has only the text, in which also those have a month and a day of which just the year is known.
    let known = match date.get("precision").and_then(Value::as_str) {
        Some("YEAR") => 0,
        Some("MONTH") => 1,
        _ => 2,
    };
    let part = |name: &str, n: usize, most: u8| {
        let told = date.get(name).and_then(Value::as_u64).and_then(|v| u8::try_from(v).ok());
        let text = || iso.as_deref()?.split('T').next()?.split('-').nth(n)?.parse().ok();
        told.or_else(text).filter(|v| n <= known && (1..=most).contains(v))
    };
    let (month, day) = (part("month", 1, 12), part("day", 2, 31));
    ReleaseDate { year, month, day, iso }
}

/// A line about the rights, with the sign of its kind in front. The text can have that sign as well, in several forms.
fn copyright(line: &Value) -> Option<Arc<str>> {
    let text = line.get("text").and_then(Value::as_str)?;
    Some(match line.get("type").and_then(Value::as_str) {
        Some("C") => format!("© {text}").into(),
        Some("P") => format!("℗ {text}").into(),
        Some(other) if !other.is_empty() => format!("({other}) {text}").into(),
        _ => arc_str(text),
    })
}

fn parse_artists_slice(arr: &[Value]) -> Vec<ArtistRef> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let item = item.get("data").unwrap_or(item);
        let name = item.pointer("/profile/name").or_else(|| item.get("name")).and_then(Value::as_str).unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let uri = item.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_default();
        out.push(ArtistRef { uri, name: arc_str(name) });
    }
    out
}

fn parse_artists(v: &Value) -> Arc<[ArtistRef]> {
    if let Some(arr) = v.pointer("/artists/items").and_then(Value::as_array) {
        let parsed = parse_artists_slice(arr);
        if !parsed.is_empty() {
            return Arc::from(parsed);
        }
    }
    let mut combined = Vec::new();
    for key in ["firstArtist", "otherArtists"] {
        if let Some(arr) = v.pointer(&format!("/{key}/items")).and_then(Value::as_array) {
            combined.extend(parse_artists_slice(arr));
        }
    }
    Arc::from(combined)
}

pub(crate) fn parse_u64_loose(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

/// Whether something gets the badge "E". Ratings by age have badges of their own.
fn is_explicit_rating(v: &Value) -> bool {
    let named = |path: &str, name: &str| {
        v.pointer(path).and_then(Value::as_array).is_some_and(|all| all.iter().any(|label| label == name))
    };
    v.pointer("/contentRating/label").is_some_and(|label| label == "EXPLICIT")
        || named("/contentRatingsV2/labels", "EXPLICIT")
        || named("/contentRatingV2/labels", "EXPLICIT")
        || named("/consumptionExperienceTrait/contentRatings", "CONTENT_RATING_EXPLICIT")
}

pub fn parse_track(v: &Value, fallback_uri: Option<&str>) -> Track {
    let uri = v
        .get("uri")
        .or_else(|| v.get("_uri"))
        .and_then(Value::as_str)
        .or(fallback_uri)
        .and_then(Uri::from_api)
        .unwrap_or_default();
    let name = arc_str(v.get("name").and_then(Value::as_str).unwrap_or(""));
    if uri.kind() == UriKind::Local {
        // The service knows no more than the title. Whether the file is here is for others to say.
        return gravify_model::local::described(uri, &name);
    }
    let artists = parse_artists(v);
    let album_val = v.get("albumOfTrack");
    let album = album_val.and_then(|a| {
        let a_uri = a.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
        let a_name = a.get("name").and_then(Value::as_str)?;
        Some(AlbumRef { uri: a_uri, name: arc_str(a_name) })
    });
    let images = album_val
        .and_then(|a| a.get("coverArt"))
        .map(parse_images)
        .filter(|i| !i.is_empty())
        .or_else(|| v.get("coverArt").map(parse_images).filter(|i| !i.is_empty()))
        .unwrap_or_default();
    let color = album_val.and_then(find_color).or_else(|| find_color(v));
    let duration_ms = v
        .pointer("/duration/totalMilliseconds")
        .or_else(|| v.pointer("/trackDuration/totalMilliseconds"))
        .and_then(parse_u64_loose)
        .unwrap_or(0);
    let playable = uri.kind() == UriKind::Track
        && !uri.id().is_empty()
        && v.pointer("/playability/playable").and_then(Value::as_bool).unwrap_or(true);
    let explicit = is_explicit_rating(v);
    let has_video =
        v.pointer("/associationsV3/videoAssociations/totalCount").and_then(Value::as_u64).is_some_and(|n| n > 0);
    let track_number = v.get("trackNumber").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let disc_number = v.get("discNumber").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let playcount = v.get("playcount").and_then(parse_u64_loose);

    Track {
        uri,
        name,
        artists,
        album,
        duration_ms,
        images,
        color,
        playable,
        explicit_disabled: v["explicitDisabled"].as_bool().unwrap_or(false),
        explicit,
        has_video,
        // The search and the page of a song name it differently.
        is_video: [&v["mediaType"], &v["trackMediaType"]].into_iter().any(|kind| kind == "VIDEO"),
        track_number,
        disc_number,
        playcount,
        added_at: None,
        incomplete: false,
    }
}

/// Keep a slot and any known URI even when the service withholds the entity.
fn track_row(wrapper: &Value) -> Track {
    let data = wrapper.get("data").unwrap_or(wrapper);
    let fallback = wrapper.get("_uri").and_then(Value::as_str);
    let mut track = parse_track(data, fallback);
    if data.is_null() || data.get("__typename").and_then(Value::as_str).is_some_and(|kind| kind != "Track") {
        track.playable = false;
    }
    track.incomplete = data["__typename"] == "GenericError";
    track
}

/// The address of something that the service has and cannot describe now. Without one it is the empty address.
fn undescribed(wrapper: &Value) -> Option<Uri> {
    let (outer, entity) = unwrap_entity(wrapper);
    let uri = [&entity["uri"], &outer["_uri"], &outer["uri"], &wrapper["uri"]].into_iter().find_map(Value::as_str);
    (entity["__typename"] == "GenericError").then(|| uri.and_then(Uri::from_api).unwrap_or_default())
}

/// A card for a list that is completed from what was there before, or an incomplete one for what the service cannot
/// describe now. What is gone has none.
fn card_or_place(wrapper: &Value) -> Option<EntityCard> {
    parse_entity_card(wrapper).or_else(|| place(wrapper))
}

fn place(wrapper: &Value) -> Option<EntityCard> {
    undescribed(wrapper).map(|uri| EntityCard { kind: uri.kind(), uri, incomplete: true, ..Default::default() })
}

fn unwrap_entity(wrapper: &Value) -> (&Value, &Value) {
    let w = wrapper.get("content").or_else(|| wrapper.get("item")).unwrap_or(wrapper);
    let mut entity = w.get("data").filter(|d| d.get("__typename").is_some()).unwrap_or(w);
    for _ in 0..2 {
        let tn = entity.get("__typename").and_then(Value::as_str).unwrap_or("");
        if tn.ends_with("ResponseWrapper") {
            if let Some(inner) = entity.get("data").filter(|d| d.get("__typename").is_some()) {
                entity = inner;
                continue;
            }
        }
        break;
    }
    (w, entity)
}

pub fn parse_entity_card(wrapper: &Value) -> Option<EntityCard> {
    let (outer, entity) = unwrap_entity(wrapper);
    let raw_typename = entity.get("__typename").and_then(Value::as_str).unwrap_or("");
    if matches!(raw_typename, "NotFound" | "RestrictedContent" | "BrowseClientFeature" | "GenericError") {
        return None;
    }

    let uri_str = entity
        .get("uri")
        .or_else(|| outer.get("uri"))
        .or_else(|| outer.get("_uri"))
        .or_else(|| wrapper.get("uri"))
        .and_then(Value::as_str)?;
    let uri = Uri::from_api(uri_str)?;

    let typename = if !raw_typename.is_empty() {
        raw_typename
    } else {
        match uri.kind() {
            UriKind::Track => "Track",
            UriKind::Album => "Album",
            UriKind::Artist => "Artist",
            UriKind::Playlist => "Playlist",
            UriKind::Show => "Show",
            UriKind::Audiobook => "Audiobook",
            UriKind::Episode => "Episode",
            UriKind::Chapter => "Chapter",
            UriKind::User => "User",
            UriKind::Author => "Author",
            UriKind::Genre => "Genre",
            _ => return None,
        }
    };

    match typename {
        "Track" => {
            let track = parse_track(entity, Some(uri.as_str()));
            let subtitle = arc_str(&track.artist_names());
            let duration_ms = (track.duration_ms > 0).then_some(track.duration_ms);
            let wide = entity.pointer("/visualIdentity/sixteenByNineCoverImage").filter(|_| track.is_video);
            let wide = wide.map(parse_images).filter(|images| !images.is_empty());
            Some(EntityCard {
                uri: track.uri.clone(),
                kind: UriKind::Track,
                title: track.name.clone(),
                subtitle,
                images: wide.unwrap_or_else(|| track.images.clone()),
                color: track.color,
                round: false,
                explicit: track.explicit,
                duration_ms,
                track: Some(Box::new(track)),
                episode: None,
                ..Default::default()
            })
        }
        "Album" => {
            let artists = parse_artists(entity);
            let subtitle = if artists.is_empty() {
                arc_str("Album")
            } else {
                arc_str(&artists.iter().map(|a| a.name.as_ref()).collect::<Vec<_>>().join(", "))
            };
            let cover = entity.get("coverArt").unwrap_or(&Value::Null);
            let images = parse_images(cover);
            let images = if images.is_empty() {
                entity.pointer("/visualIdentity/squareCoverImage").map(parse_images).unwrap_or_default()
            } else {
                images
            };
            Some(EntityCard {
                uri,
                kind: UriKind::Album,
                title: arc_str(entity.get("name").and_then(Value::as_str).unwrap_or("")),
                subtitle,
                images,
                color: find_color(cover).or_else(|| find_color(entity)),
                round: false,
                explicit: false,
                duration_ms: None,
                track: None,
                episode: None,
                year: entity.pointer("/date/year").and_then(Value::as_u64).and_then(|y| y.try_into().ok()),
                release: entity.get("type").and_then(Value::as_str).map(ReleaseKind::from_api),
                ..Default::default()
            })
        }
        "Artist" => {
            let title =
                entity.pointer("/profile/name").or_else(|| entity.get("name")).and_then(Value::as_str).unwrap_or("");
            let images = entity
                .pointer("/visuals/avatarImage")
                .map(parse_images)
                .filter(|i| !i.is_empty())
                .or_else(|| entity.pointer("/visualIdentity/squareCoverImage").map(parse_images))
                .unwrap_or_default();
            Some(EntityCard {
                uri,
                kind: UriKind::Artist,
                title: arc_str(title),
                subtitle: arc_str("Artist"),
                images,
                color: find_color(entity),
                round: true,
                explicit: false,
                duration_ms: None,
                track: None,
                episode: None,
                ..Default::default()
            })
        }
        "Playlist" => {
            let title = entity.get("name").and_then(Value::as_str).unwrap_or("");
            let owner = entity.pointer("/ownerV2/data/name").and_then(Value::as_str).unwrap_or("Spotify");
            let images = entity
                .get("images")
                .map(parse_images)
                .filter(|i| !i.is_empty())
                .or_else(|| entity.pointer("/visualIdentity/squareCoverImage").map(parse_images))
                .unwrap_or_default();
            Some(EntityCard {
                uri,
                kind: UriKind::Playlist,
                title: arc_str(title),
                subtitle: arc_str(owner),
                images,
                color: find_color(entity),
                round: false,
                explicit: false,
                duration_ms: None,
                track: None,
                episode: None,
                description: arc_str(&strip_html_tags(entity.get("description").and_then(Value::as_str).unwrap_or(""))),
                owner: owner_username(entity),
                ..Default::default()
            })
        }
        "Podcast" | "Show" | "Audiobook" | "Episode" | "Chapter" => {
            let kind = match typename {
                "Audiobook" => UriKind::Audiobook,
                "Episode" => UriKind::Episode,
                "Chapter" => UriKind::Chapter,
                _ => UriKind::Show,
            };
            let title = entity.get("name").and_then(Value::as_str).unwrap_or("");
            let subtitle = entity
                .pointer("/publisher/name")
                .or_else(|| entity.pointer("/podcastV2/data/name"))
                .or_else(|| entity.pointer("/audiobookV2/data/name"))
                .and_then(Value::as_str)
                .unwrap_or(typename);
            let authors: Vec<_> = entity
                .get("authorsV2")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| a["name"].as_str())
                .collect();
            let authors = authors.join(", ");
            let subtitle = if authors.is_empty() { subtitle } else { &authors };
            let cover = entity.get("coverArt").unwrap_or(&Value::Null);
            let images = parse_images(cover);
            let images = if images.is_empty() {
                entity.pointer("/visualIdentity/squareCoverImage").map(parse_images).unwrap_or_default()
            } else {
                images
            };
            let explicit = is_explicit_rating(entity);
            let duration_ms = entity
                .pointer("/duration/totalMilliseconds")
                .or_else(|| entity.pointer("/audiobookDuration/totalMilliseconds"))
                .and_then(parse_u64_loose)
                .filter(|&ms| ms > 0);
            Some(EntityCard {
                uri,
                kind,
                title: arc_str(title),
                subtitle: arc_str(subtitle),
                images,
                color: find_color(cover).or_else(|| find_color(entity)),
                round: false,
                explicit,
                duration_ms,
                track: None,
                episode: parse_episode_node(entity).map(Box::new),
                releases: (kind == UriKind::Audiobook && entity["isPreRelease"] == true)
                    .then(|| ["preReleaseEndDateTime", "publishDate"].map(|day| entity[day]["isoString"].as_str()))
                    .and_then(|days| days.into_iter().flatten().next())
                    .map(arc_str),
                ..Default::default()
            })
        }
        "Entity" => {
            let title = entity
                .pointer("/identityTrait/name")
                .or_else(|| entity.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let subtitle = entity
                .pointer("/identityTrait/contributors/items/0/name")
                .or_else(|| entity.pointer("/identityTrait/type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let images = entity
                .pointer("/visualIdentityTrait/squareCoverImage")
                .or_else(|| entity.pointer("/visualIdentity/squareCoverImage"))
                .map(parse_images)
                .unwrap_or_default();
            let kind = uri.kind();
            Some(EntityCard {
                uri,
                kind,
                title: arc_str(title),
                subtitle: arc_str(subtitle),
                images,
                color: find_color(entity),
                round: kind == UriKind::Artist || kind == UriKind::User,
                explicit: is_explicit_rating(entity),
                duration_ms: None,
                track: None,
                episode: None,
                ..Default::default()
            })
        }
        "User" => {
            let username = entity.get("username").and_then(Value::as_str).unwrap_or("");
            let title = entity
                .get("displayName")
                .or_else(|| entity.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(username);
            let avatar = entity.get("avatar").unwrap_or(&Value::Null);
            Some(EntityCard {
                uri,
                kind: UriKind::User,
                title: arc_str(title),
                subtitle: arc_str(if username.is_empty() { "Profile" } else { username }),
                images: parse_images(avatar),
                color: find_color(avatar),
                round: true,
                explicit: false,
                duration_ms: None,
                track: None,
                episode: None,
                ..Default::default()
            })
        }
        "Author" | "AuthorV2" => {
            let title = entity.get("name").and_then(Value::as_str).unwrap_or("");
            let vis = entity
                .pointer("/visualIdentity/squareCoverImage")
                .or_else(|| entity.get("image"))
                .unwrap_or(&Value::Null);
            Some(EntityCard {
                uri,
                kind: UriKind::Author,
                title: arc_str(title),
                subtitle: arc_str("Author"),
                images: parse_images(vis),
                color: find_color(entity),
                round: true,
                explicit: false,
                duration_ms: None,
                track: None,
                episode: None,
                ..Default::default()
            })
        }
        "Genre" => {
            let title = entity.get("name").and_then(Value::as_str).unwrap_or("");
            let img = entity.get("image").unwrap_or(&Value::Null);
            Some(EntityCard {
                uri,
                kind: UriKind::Genre,
                title: arc_str(title),
                subtitle: arc_str("Genre"),
                images: parse_images(img),
                color: find_color(img),
                round: false,
                explicit: false,
                duration_ms: None,
                track: None,
                episode: None,
                ..Default::default()
            })
        }
        "UnknownType" if uri.is_liked_songs() => Some(EntityCard {
            uri: Uri::liked_songs(),
            kind: UriKind::Collection,
            title: arc_str("Liked Songs"),
            subtitle: arc_str("Collection"),
            images: ImageSet::default(),
            color: None,
            round: false,
            explicit: false,
            duration_ms: None,
            track: None,
            episode: None,
            ..Default::default()
        }),
        _ => None,
    }
}

// A nonempty page establishes a lower bound. An empty page beyond the end does not.
fn page_total(total: Option<u64>, offset: u64, received: usize) -> u64 {
    let observed = if received == 0 { 0 } else { offset.saturating_add(received as u64) };
    total.unwrap_or(0).max(observed)
}

fn next_offset_cursor(offset: u64, limit: u64, received: usize, total: Option<u64>) -> Option<PageCursor> {
    if received == 0 || limit == 0 {
        return None;
    }
    let next_off = offset.checked_add(received as u64)?;
    match total {
        Some(t) if next_off < t => Some(PageCursor::new(next_off, limit)),
        Some(_) => None,
        None if (received as u64) >= limit => Some(PageCursor::new(next_off, limit)),
        None => None,
    }
}

pub fn parse_home(v: &Value) -> HomePage {
    let home = v.pointer("/data/home").unwrap_or(&Value::Null);
    let greeting = home
        .pointer("/greeting/transformedLabel")
        .or_else(|| home.pointer("/greeting/translatedBaseText"))
        .and_then(Value::as_str)
        .unwrap_or("");

    fn chip(ch: &Value) -> Option<HomeChip> {
        let id = opt_arc_str(ch.get("id"))?;
        let label = opt_arc_str(ch.pointer("/label/transformedLabel"))
            .or_else(|| opt_arc_str(ch.pointer("/label/translatedBaseText")))?;
        Some(HomeChip { id, label, children: Vec::new() })
    }
    let chips = home["homeChips"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|ch| {
            let mut parent = chip(ch)?;
            parent.children = ch["subChips"].as_array().into_iter().flatten().filter_map(chip).collect();
            Some(parent)
        })
        .collect();

    let mut sections = Vec::new();
    if let Some(arr) = home.pointer("/sectionContainer/sections/items").and_then(Value::as_array) {
        for sec in arr {
            sections.push(parse_home_section_node(sec, PageCursor::first(10)));
        }
    }

    HomePage { greeting: arc_str(greeting), chips, sections }
}

/// The rows of an answer. In all recorded answers the list that was asked for is there, `[]` when it has no rows, so a
/// missing one is a bad answer. A part of an answer can be an error like the whole.
pub(crate) fn has_rows(v: &Value, places: &[&str]) -> Result<(), ApiError> {
    match places.iter().any(|place| v.pointer(place).is_some_and(Value::is_array)) {
        true => Ok(()),
        false => Err(ApiError::Decode("a list is missing in the answer".into())),
    }
}

/// None of these parts is an error. They may be missing.
pub(crate) fn no_errors(v: &Value, places: &[&str]) -> Result<(), ApiError> {
    let failed = |place: &&str| v.pointer(place).is_some_and(|part| part["__typename"] == "GenericError");
    match places.iter().any(failed) {
        true => Err(ApiError::Decode("a part of the answer is an error".into())),
        false => Ok(()),
    }
}

pub fn parse_home_section(v: &Value, cursor: PageCursor) -> HomeSection {
    let sec =
        v.pointer("/data/homeSections/sections/0").or_else(|| v.pointer("/data/homeSection")).unwrap_or(&Value::Null);
    parse_home_section_node(sec, cursor)
}

fn parse_home_section_node(sec: &Value, cursor: PageCursor) -> HomeSection {
    let uri = sec.get("uri").and_then(Value::as_str).and_then(Uri::from_api);
    let title = sec
        .pointer("/data/title/transformedLabel")
        .or_else(|| sec.pointer("/data/title/translatedBaseText"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let subtitle = opt_arc_str(
        sec.pointer("/data/subtitle/transformedLabel").or_else(|| sec.pointer("/data/subtitle/translatedBaseText")),
    );
    let total_count = sec.pointer("/sectionItems/totalCount").and_then(Value::as_u64);
    let raw_items = sec.pointer("/sectionItems/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let (mut items, mut missing) = (Vec::with_capacity(raw_items.len()), Vec::new());
    let mut add = |raw: &Value| match parse_entity_card(raw) {
        Some(card) => items.push(card),
        None => missing.extend(undescribed(raw).map(|uri| (items.len() + missing.len(), uri))),
    };
    // Shortcut parity is decided before failed entities and dismissed episodes disappear.
    let shortcuts = sec.pointer("/data/__typename").and_then(Value::as_str) == Some("HomeShortsSectionData");
    let take = if shortcuts && raw_items.len() < 8 { raw_items.len() & !1 } else { raw_items.len() };
    for raw in &raw_items[..take] {
        if raw.pointer("/content/data/__typename").and_then(Value::as_str) == Some("List") {
            if let Some(list_items) = raw.pointer("/content/data/items/items").and_then(Value::as_array) {
                for li in list_items {
                    if let Some(ent) = li.get("entity") {
                        add(ent);
                    }
                }
            }
        } else {
            add(raw);
        }
    }
    let next_cursor = next_offset_cursor(cursor.offset, cursor.limit, raw_items.len(), total_count);
    let data = &sec["data"];
    HomeSection {
        section_type: arc_str(data["__typename"].as_str().unwrap_or_default()),
        header: Box::new(HomeHeader {
            name: data
                .pointer("/title/translatedBaseText")
                .and_then(Value::as_str)
                .filter(|text| text.contains("{0}"))
                .zip(
                    data.pointer("/headerEntity/data/name")
                        .or_else(|| data.pointer("/headerEntity/data/profile/name"))
                        .and_then(Value::as_str),
                )
                .map(|(text, name)| (arc_str(name), arc_str(text.replacen("{0}", "", 1).trim()))),
            images: data
                .pointer("/headerEntity/data/coverArt")
                .or_else(|| data.pointer("/headerEntity/data/visuals/avatarImage"))
                .map(parse_images)
                .unwrap_or_default(),
            uri: data
                .pointer("/headerEntity/data/uri")
                .or_else(|| data.pointer("/headerEntity/uri"))
                .and_then(Value::as_str)
                .and_then(Uri::from_api),
            icon: opt_arc_str(data.get("iconName")),
        }),
        description: raw_items
            .first()
            .and_then(|it| opt_arc_str(it.pointer("/content/data/description")))
            .map(|text| arc_str(&strip_html_tags(&text))),
        uri,
        title: arc_str(title),
        subtitle,
        items,
        missing,
        total_count,
        next_cursor,
    }
}

pub fn parse_browse_categories(v: &Value) -> Vec<BrowseCategory> {
    let mut out = Vec::new();
    let sections =
        v.pointer("/data/browseStart/sections/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    for sec in sections {
        if sec.pointer("/data/__typename").and_then(Value::as_str).is_some_and(|kind| kind != "BrowseGridSectionData") {
            continue;
        }
        let items = sec.pointer("/sectionItems/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        for it in items {
            out.extend(parse_browse_category_item(it).or_else(|| undescribed_category(it)));
        }
    }
    out
}

fn parse_browse_category_item(it: &Value) -> Option<BrowseCategory> {
    let content = it.pointer("/content/data")?;
    let (uri_str, data) = if content["__typename"] == "BrowseClientFeature" {
        (content["featureUri"].as_str()?, content)
    } else {
        let uri = it.get("uri").or_else(|| content.get("uri")).and_then(Value::as_str)?;
        (uri, content.pointer("/data/cardRepresentation")?)
    };
    let title = data.pointer("/title/transformedLabel").and_then(Value::as_str)?;
    let color = data.pointer("/backgroundColor/hex").and_then(Value::as_str).and_then(RgbColor::from_hex);
    let images = data.get("artwork").map(parse_images).unwrap_or_default();
    Some(BrowseCategory { uri: Uri::from_api(uri_str)?, title: arc_str(title), color, images, incomplete: false })
}

fn undescribed_category(it: &Value) -> Option<BrowseCategory> {
    undescribed(it).map(|uri| BrowseCategory { uri, incomplete: true, ..Default::default() })
}

pub fn parse_browse_page(v: &Value, uri: &Uri, cursor: PageCursor) -> BrowsePage {
    let browse = v.pointer("/data/browse").unwrap_or(&Value::Null);
    let title = browse
        .pointer("/header/title/transformedLabel")
        .or_else(|| browse.pointer("/header/title/translatedBaseText"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let subtitle = opt_arc_str(browse.pointer("/header/subtitle/transformedLabel"));
    let color = browse.pointer("/header/color/hex").and_then(Value::as_str).and_then(RgbColor::from_hex);
    let raw_sections = browse.pointer("/sections/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let total_sections = browse.pointer("/sections/totalCount").and_then(Value::as_u64);
    let sections = raw_sections.iter().map(|s| parse_browse_section_node(s, PageCursor::first(10))).collect();
    BrowsePage {
        uri: uri.clone(),
        title: arc_str(title),
        subtitle,
        color,
        sections,
        next_cursor: next_offset_cursor(cursor.offset, cursor.limit, raw_sections.len(), total_sections),
    }
}

pub fn parse_browse_section(v: &Value, cursor: PageCursor) -> BrowseSection {
    let sec = v.pointer("/data/browseSection").unwrap_or(&Value::Null);
    parse_browse_section_node(sec, cursor)
}

fn parse_browse_section_node(sec: &Value, cursor: PageCursor) -> BrowseSection {
    let uri = sec.get("uri").and_then(Value::as_str).and_then(Uri::from_api);
    let title = sec
        .pointer("/data/title/transformedLabel")
        .or_else(|| sec.pointer("/data/title/translatedBaseText"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let total_count = sec.pointer("/sectionItems/totalCount").and_then(Value::as_u64);
    let raw_items = sec.pointer("/sectionItems/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let mut items = Vec::new();
    let mut subcategories = Vec::new();
    for it in raw_items {
        // The tile of a page has no kind of its own, and only its address tells it from a card.
        let tile = |c: &BrowseCategory| matches!(c.uri.kind(), UriKind::Genre | UriKind::Section | UriKind::Other);
        if let Some(cat) = parse_browse_category_item(it).or_else(|| undescribed_category(it).filter(tile)) {
            subcategories.push(cat);
        } else {
            items.extend(card_or_place(it));
        }
    }
    BrowseSection {
        uri,
        title: arc_str(title),
        items,
        subcategories,
        total_count,
        next_cursor: next_offset_cursor(cursor.offset, cursor.limit, raw_items.len(), total_count),
    }
}

/// Search names the owner of a playlist and leaves its description out.
fn parse_search_card(entry: &Value) -> Option<EntityCard> {
    card_or_place(entry).map(|card| EntityCard { description: Default::default(), ..card })
}

fn parse_card_page(group: &Value, cursor: PageCursor) -> Page<EntityCard> {
    let raw = group.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let total = group.get("totalCount").and_then(Value::as_u64);
    let items: Vec<EntityCard> = raw.iter().filter_map(parse_search_card).collect();
    let next = next_offset_cursor(cursor.offset, cursor.limit, raw.len(), total);
    Page { items, offset: cursor.offset, limit: cursor.limit, total, next }
}

fn parse_track_search_page(group: &Value, cursor: PageCursor) -> Page<Track> {
    let raw = group.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let total = group.get("totalCount").and_then(Value::as_u64);
    let mut items = Vec::with_capacity(raw.len());
    for entry in raw {
        items.push(track_row(entry.get("item").unwrap_or(entry)));
    }
    let next = next_offset_cursor(cursor.offset, cursor.limit, raw.len(), total);
    Page { items, offset: cursor.offset, limit: cursor.limit, total, next }
}

pub fn parse_search(v: &Value, query: &str, cursor: PageCursor) -> SearchResults {
    let s = v.pointer("/data/searchV2").unwrap_or(&Value::Null);
    let mut top_results = Vec::new();
    let mut sections = Vec::new();

    if let Some(arr) =
        s.pointer("/topResultsV2/itemsV2").or_else(|| s.pointer("/topResults/itemsV2")).and_then(Value::as_array)
    {
        for entry in arr {
            let item = entry.get("item").unwrap_or(entry);
            if item.get("__typename").and_then(Value::as_str) == Some("SearchSectionEntity") {
                if let Some(data) = item.get("data") {
                    let title = data
                        .pointer("/title/transformedLabel")
                        .or_else(|| data.pointer("/title/translatedBaseText"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let section_type = data.get("sectionType").and_then(Value::as_str).unwrap_or("");
                    let attribution_uri = data.get("attributionUri").and_then(Value::as_str).and_then(Uri::from_api);
                    let sec_items = data
                        .get("items")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(parse_search_card).collect())
                        .unwrap_or_default();
                    sections.push(SearchSection {
                        after: top_results.len(),
                        title: arc_str(title),
                        section_type: arc_str(section_type),
                        attribution_uri,
                        items: sec_items,
                    });
                }
            } else if let Some(card) = parse_search_card(entry) {
                top_results.push(card);
            }
        }
    }

    let top_result = top_results.iter().find(|card| !card.incomplete).map(SearchTopResult::from);

    let chip_order = s
        .pointer("/chipOrder/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|it| it.get("typeName").and_then(Value::as_str)).map(arc_str).collect())
        .unwrap_or_default();

    let tracks = s.get("tracksV2").map(|g| parse_track_search_page(g, cursor.clone())).unwrap_or_default();
    let albums = s.get("albumsV2").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let artists = s.get("artists").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let playlists = s.get("playlists").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let profiles = s.get("users").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let podcasts = s.get("podcasts").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let audiobooks = s.get("audiobooks").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let episodes = s.get("episodes").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let authors = s.get("authors").map(|g| parse_card_page(g, cursor.clone())).unwrap_or_default();
    let genres = s.get("genres").map(|g| parse_card_page(g, cursor)).unwrap_or_default();

    SearchResults {
        query: arc_str(query),
        top_result,
        top_results,
        sections,
        chip_order,
        tracks,
        albums,
        artists,
        playlists,
        profiles,
        podcasts,
        audiobooks,
        episodes,
        authors,
        genres,
    }
}

pub fn parse_search_suggestions(v: &Value, query: &str) -> SearchSuggestions {
    let s = v.pointer("/data/searchV2").unwrap_or(&Value::Null);
    let mut completions = Vec::new();
    let mut entities = Vec::new();
    let mut seen_words = HashSet::new();
    let mut seen_uris = HashSet::new();

    let raw = s
        .pointer("/topResultsV2/itemsV2")
        .or_else(|| s.pointer("/topResults/itemsV2"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    for entry in raw {
        let item = entry.get("item").unwrap_or(entry);
        let data = item.get("data").unwrap_or(item);
        let tn = data.get("__typename").and_then(Value::as_str).unwrap_or("");
        if tn.contains("AutoComplete") {
            let word = data
                .get("text")
                .or_else(|| data.get("title"))
                .or_else(|| data.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|w| !w.is_empty());
            if let Some(w) = word {
                if seen_words.insert(w.to_ascii_lowercase()) {
                    completions.push(arc_str(w));
                }
            }
        } else if let Some(card) = card_or_place(entry) {
            if seen_uris.insert(card.uri.clone()) {
                entities.push(card);
            }
        }
    }

    SearchSuggestions { query: arc_str(query), completions, entities }
}

pub fn parse_recent_searches(v: &Value) -> Vec<RecentSearchItem> {
    let raw = v
        .pointer("/data/recentSearches/recentSearchesItems/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    raw.iter()
        .filter_map(|it| {
            let card = card_or_place(it)?;
            Some(RecentSearchItem {
                uri: card.uri,
                kind: card.kind,
                title: card.title,
                subtitle: card.subtitle,
                images: card.images,
                color: card.color,
                duration_ms: card.duration_ms,
                release: card.release,
                incomplete: card.incomplete,
            })
        })
        .collect()
}

pub fn parse_album(v: &Value, cursor: PageCursor) -> Result<Album, ApiError> {
    let a = v
        .pointer("/data/albumUnion")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("getAlbum response missing albumUnion".into()))?;
    let uri = a.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_default();
    let name = arc_str(a.get("name").and_then(Value::as_str).unwrap_or(""));
    let artists = parse_artists(a);
    let release_kind = ReleaseKind::from_api(a.get("type").and_then(Value::as_str).unwrap_or("ALBUM"));
    let release_date = parse_release_date(a);
    let cover = a.get("coverArt").unwrap_or(&Value::Null);
    let images = parse_images(cover);
    let color = find_color(cover).or_else(|| find_color(a));
    let label = opt_arc_str(a.get("label"));
    let copyrights = a
        .pointer("/copyright/items")
        .and_then(Value::as_array)
        .map(|all| all.iter().filter_map(copyright).collect())
        .unwrap_or_default();
    let saved = a.get("saved").and_then(Value::as_bool);

    let tracks_node = a.get("tracksV2").or_else(|| a.get("tracks")).unwrap_or(&Value::Null);
    let total_tracks = tracks_node.get("totalCount").and_then(Value::as_u64);
    let raw_items = tracks_node.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);

    let album_ref = AlbumRef { uri: uri.clone(), name: name.clone() };
    let mut tracks = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        let t_val = item.get("track").unwrap_or(item);
        let mut tr = track_row(t_val);
        if tr.album.is_none() {
            tr.album = Some(album_ref.clone());
        }
        if tr.images.is_empty() {
            tr.images = images.clone();
        }
        if tr.color.is_none() {
            tr.color = color;
        }
        tracks.push(tr);
    }
    let total_duration_ms = tracks.iter().map(|t| t.duration_ms).fold(0u64, u64::saturating_add);
    let next_cursor = next_offset_cursor(cursor.offset, cursor.limit, raw_items.len(), total_tracks);

    Ok(Album {
        uri,
        name,
        artists,
        release_kind,
        release_date,
        images,
        color,
        shades: shades(a, "squareCoverImage"),
        feed: feed(a),
        feed_uri: feed_uri(a),
        tracks,
        total_tracks: page_total(total_tracks, cursor.offset, raw_items.len()),
        total_duration_ms,
        label,
        copyrights,
        saved,
        next_cursor,
    })
}

/// Picture of the button that opens the short clips of an album, artist or playlist.
fn feed(entity: &Value) -> ImageSet {
    entity.pointer("/watchFeedEntrypoint/thumbnailImage").map(parse_images).unwrap_or_default()
}

/// Watch feed URI (`spotify:watch-feed:...`) attached to an album, artist or playlist.
fn feed_uri(entity: &Value) -> Option<Uri> {
    entity.pointer("/watchFeedEntrypoint/entrypointUri").and_then(Value::as_str).and_then(Uri::from_api)
}

pub fn parse_watch_feed_entity(v: &Value, cursor: PageCursor) -> Result<WatchFeedPage, ApiError> {
    let root = v
        .pointer("/data/getWatchFeedForEntity")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("watchFeedEntity missing getWatchFeedForEntity".into()))?;
    let total_count = root.get("totalCount").and_then(parse_u64_loose);
    let next_offset = root.pointer("/pagingInfo/nextOffset").and_then(parse_u64_loose);
    let raw_items = root.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let mut items = Vec::with_capacity(raw_items.len());
    for wrapper in raw_items {
        let data = wrapper.get("data").unwrap_or(wrapper);
        let Some(uri) = data.get("uri").and_then(Value::as_str).and_then(Uri::from_api) else {
            continue;
        };
        let name = arc_str(data.get("name").and_then(Value::as_str).unwrap_or(""));
        let album = data.get("albumOfTrack").unwrap_or(&Value::Null);
        let album_uri = album.get("uri").and_then(Value::as_str).and_then(Uri::from_api);
        let album_name = arc_str(album.get("name").and_then(Value::as_str).unwrap_or(""));
        let album_cover = album.get("coverArt").map(parse_images).unwrap_or_default();
        let color = album.get("coverArt").and_then(find_color).or_else(|| find_color(data));
        let artists = data
            .pointer("/artists/items")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| {
                        let a_uri = a.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
                        let a_name =
                            a.pointer("/profile/name").or_else(|| a.get("name")).and_then(Value::as_str).unwrap_or("");
                        if a_name.is_empty() {
                            return None;
                        }
                        Some(WatchFeedArtist {
                            uri: a_uri,
                            name: arc_str(a_name),
                            avatar: a.pointer("/visuals/avatarImage").map(parse_images).unwrap_or_default(),
                            saved: a.get("saved").and_then(Value::as_bool),
                            monthly_listeners: a.pointer("/stats/monthlyListeners").and_then(parse_u64_loose),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let canvas = data.get("canvas").unwrap_or(&Value::Null);
        let canvas_url = opt_arc_str(canvas.get("url"));
        let canvas_thumbnail = canvas.get("thumbnail").map(parse_images).unwrap_or_default();
        let explicit = is_explicit_rating(data) || canvas["explicit"] == "EXPLICIT";
        let share_url = opt_arc_str(data.pointer("/sharingInfo/shareUrl"));
        let hashtags = data
            .get("discoveryFeedHashtags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|h| {
                        let title = h.get("title").and_then(Value::as_str).filter(|s| !s.is_empty())?;
                        let uri = h.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
                        Some(WatchFeedHashtag { title: arc_str(title), uri })
                    })
                    .collect()
            })
            .unwrap_or_default();
        items.push(WatchFeedItem {
            uri,
            name,
            album_uri,
            album_name,
            album_cover,
            color,
            artists,
            canvas_url,
            canvas_thumbnail,
            explicit,
            share_url,
            hashtags,
        });
    }
    let total_count = total_count.or_else(|| (!items.is_empty()).then(|| cursor.offset + items.len() as u64));
    Ok(WatchFeedPage { items, next_offset, total_count })
}

pub(crate) fn parse_album_summary(rel: &Value, default_artist: Option<&ArtistRef>) -> Option<AlbumSummary> {
    let uri = rel.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
    let name = arc_str(rel.get("name").and_then(Value::as_str).unwrap_or(""));
    let mut artists = parse_artists(rel);
    if artists.is_empty() {
        if let Some(a) = default_artist {
            artists = Arc::from([a.clone()]);
        }
    }
    let release_kind = ReleaseKind::from_api(rel.get("type").and_then(Value::as_str).unwrap_or("ALBUM"));
    let release_date = parse_release_date(rel);
    let cover = rel.get("coverArt").unwrap_or(&Value::Null);
    let images = parse_images(cover);
    let color = find_color(cover).or_else(|| find_color(rel));
    let track_count = rel.pointer("/tracks/totalCount").and_then(Value::as_u64);
    Some(AlbumSummary { uri, name, artists, release_kind, release_date, images, color, track_count })
}

fn flatten_releases(items: Option<&Value>) -> Vec<&Value> {
    let Some(arr) = items.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in arr {
        if let Some(editions) = it.pointer("/releases/items").and_then(Value::as_array) {
            out.extend(editions.iter());
        } else {
            out.push(it);
        }
    }
    out
}

pub fn parse_artist(v: &Value) -> Result<Artist, ApiError> {
    let a = v
        .pointer("/data/artistUnion")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("queryArtistOverview missing artistUnion".into()))?;
    let uri = a.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_default();
    let name = arc_str(a.pointer("/profile/name").and_then(Value::as_str).unwrap_or(""));
    let artist_ref = ArtistRef { uri: uri.clone(), name: name.clone() };
    let verified = a
        .pointer("/onPlatformReputationTrait/verification/isVerified")
        .or_else(|| a.pointer("/profile/verified"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bio_html = a.pointer("/profile/biography/text").and_then(Value::as_str).unwrap_or("");
    let (bio, bio_links) = described(bio_html);
    let bio_own = a.pointer("/profile/biography/type").and_then(Value::as_str) == Some("AUTOBIOGRAPHY");
    let monthly_listeners = a.pointer("/stats/monthlyListeners").and_then(parse_u64_loose).unwrap_or(0);
    let followers = a.pointer("/stats/followers").and_then(parse_u64_loose).unwrap_or(0);
    let avatar = a.pointer("/visuals/avatarImage").map(parse_images).unwrap_or_default();
    let header_image = a
        .pointer("/headerImage/data")
        .map(parse_images)
        .filter(|i| !i.is_empty())
        .or_else(|| a.pointer("/visuals/headerImage").map(parse_images))
        .unwrap_or_default();
    let gallery = a
        .pointer("/visuals/gallery/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(parse_images).collect())
        .unwrap_or_default();
    let color = a
        .pointer("/headerImage/data")
        .and_then(find_color)
        .or_else(|| a.pointer("/visuals/headerImage").and_then(find_color))
        .or_else(|| a.pointer("/visuals/avatarImage").and_then(find_color));

    let external_links = a
        .pointer("/profile/externalLinks/items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|l| {
                    let n = l.get("name").and_then(Value::as_str)?;
                    let u = l.get("url").and_then(Value::as_str)?;
                    Some(ArtistExternalLink { name: arc_str(n), url: arc_str(u) })
                })
                .collect()
        })
        .unwrap_or_default();

    let top_cities = a
        .pointer("/stats/topCities/items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    let city = c.get("city").and_then(Value::as_str)?;
                    let country = c.get("country").and_then(Value::as_str).unwrap_or("");
                    let listeners = c.get("numberOfListeners").and_then(parse_u64_loose).unwrap_or(0);
                    Some(ArtistCity { city: arc_str(city), country: arc_str(country), listeners })
                })
                .collect()
        })
        .unwrap_or_default();

    let top_tracks = a
        .pointer("/discography/topTracks/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(|it| track_row(it.get("track").unwrap_or(it))).collect())
        .unwrap_or_default();

    let latest_release = a.pointer("/discography/latest").and_then(|r| parse_album_summary(r, Some(&artist_ref)));
    let popular_releases = flatten_releases(a.pointer("/discography/popularReleasesAlbums/items"))
        .into_iter()
        .filter_map(|r| parse_album_summary(r, Some(&artist_ref)))
        .collect();
    let albums = flatten_releases(a.pointer("/discography/albums/items"))
        .into_iter()
        .filter_map(|r| parse_album_summary(r, Some(&artist_ref)))
        .collect();
    let singles = flatten_releases(a.pointer("/discography/singles/items"))
        .into_iter()
        .filter_map(|r| parse_album_summary(r, Some(&artist_ref)))
        .collect();
    let compilations = flatten_releases(a.pointer("/discography/compilations/items"))
        .into_iter()
        .filter_map(|r| parse_album_summary(r, Some(&artist_ref)))
        .collect();

    let appears_on =
        flatten_releases(a.pointer("/relatedContent/appearsOn/items")).into_iter().filter_map(card_or_place).collect();
    let featuring = a
        .pointer("/relatedContent/featuringV2/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(card_or_place).collect())
        .unwrap_or_default();
    let related_artists = a
        .pointer("/relatedContent/relatedArtists/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(card_or_place).collect())
        .unwrap_or_default();
    let saved = a.get("saved").and_then(Value::as_bool);

    Ok(Artist {
        uri,
        name,
        verified,
        monthly_listeners,
        followers,
        bio: arc_str(&bio),
        bio_links,
        bio_own,
        avatar,
        header_image,
        gallery,
        color,
        shades: shades(a, "wideFullBleedImage"),
        feed: feed(a),
        feed_uri: feed_uri(a),
        external_links,
        top_cities,
        top_tracks,
        latest_release,
        popular_releases,
        albums,
        singles,
        compilations,
        appears_on,
        featuring,
        related_artists,
        saved,
    })
}

pub(crate) fn discography_field(kind: DiscographyKind) -> &'static str {
    match kind {
        DiscographyKind::All => "all",
        DiscographyKind::Albums => "albums",
        DiscographyKind::Singles => "singles",
        DiscographyKind::Compilations => "compilations",
    }
}

pub fn parse_artist_discography(v: &Value, kind: DiscographyKind, cursor: PageCursor) -> Page<AlbumSummary> {
    let field = discography_field(kind);
    let node = v.pointer(&format!("/data/artistUnion/discography/{field}")).unwrap_or(&Value::Null);
    let total = node.get("totalCount").and_then(Value::as_u64);
    let raw_count = node.get("items").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    let items: Vec<AlbumSummary> =
        flatten_releases(node.get("items")).into_iter().filter_map(|r| parse_album_summary(r, None)).collect();
    Page {
        items,
        offset: cursor.offset,
        limit: cursor.limit,
        total,
        next: next_offset_cursor(cursor.offset, cursor.limit, raw_count, total),
    }
}

pub(crate) fn shelf_items(shelf: ArtistShelfKind) -> &'static str {
    match shelf {
        ArtistShelfKind::AppearsOn => "/data/artistUnion/relatedContent/appearsOn/items",
        ArtistShelfKind::Related => "/data/artistUnion/relatedContent/relatedArtists/items",
        ArtistShelfKind::Featuring => "/data/artistUnion/relatedContent/featuringV2/items",
    }
}

pub fn parse_artist_shelf(v: &Value, shelf: ArtistShelfKind) -> Vec<EntityCard> {
    let pointer = shelf_items(shelf);
    if shelf == ArtistShelfKind::AppearsOn {
        flatten_releases(v.pointer(pointer)).into_iter().filter_map(card_or_place).collect()
    } else {
        v.pointer(pointer)
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(card_or_place).collect())
            .unwrap_or_default()
    }
}

fn owner_username(playlist: &Value) -> Arc<str> {
    arc_str(playlist.pointer("/ownerV2/data/username").and_then(Value::as_str).unwrap_or(""))
}

fn parse_playlist_member(v: &Value) -> Option<PlaylistMember> {
    let data = v.get("data").unwrap_or(v);
    let username = data.get("username").and_then(Value::as_str).unwrap_or("");
    let display_name = data.get("name").or_else(|| data.get("displayName")).and_then(Value::as_str).unwrap_or(username);
    if username.is_empty() && display_name.is_empty() {
        return None;
    }
    let uri = data.get("uri").and_then(Value::as_str).and_then(Uri::from_api);
    let images = data.get("avatar").map(parse_images).unwrap_or_default();
    Some(PlaylistMember { username: arc_str(username), display_name: arc_str(display_name), uri, images })
}

fn page_rows<'a>(page: &'a Value, operation: &str) -> Result<&'a [Value], ApiError> {
    page.get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| ApiError::Decode(format!("{operation} missing items")))
}

pub fn parse_playlist(v: &Value, fallback_uri: &Uri, cursor: PageCursor) -> Result<Playlist, ApiError> {
    let pl = v
        .pointer("/data/playlistV2")
        .filter(|p| p.get("__typename").and_then(Value::as_str) == Some("Playlist"))
        .ok_or_else(|| ApiError::Decode("fetchPlaylist returned no playable Playlist".into()))?;

    let uri = pl.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_else(|| fallback_uri.clone());
    let name = arc_str(pl.get("name").and_then(Value::as_str).unwrap_or(""));
    let description = arc_str(&strip_html_tags(pl.get("description").and_then(Value::as_str).unwrap_or("")));
    let owner = pl.get("ownerV2").and_then(parse_playlist_member).unwrap_or_default();
    let images = pl.get("images").map(parse_images).unwrap_or_default();
    let color = pl.get("images").and_then(find_color).or_else(|| find_color(pl));
    let followers = pl.get("followers").and_then(parse_u64_loose);
    let editorial = owner.username.as_ref() == "spotify"
        || owner.uri.as_ref().is_some_and(|u| u.as_str() == "spotify:user:spotify");
    let public = pl
        .pointer("/permissions/isPrivate")
        .and_then(Value::as_bool)
        .map(|private| !private)
        .or_else(|| (editorial || pl["public"] == true).then_some(true));
    let collaborative = pl.pointer("/members/items").and_then(Value::as_array).is_some_and(|m| m.len() > 1);
    let revision = opt_arc_str(pl.get("revisionId"));

    let collaborators = pl
        .pointer("/members/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|m| m.get("user").and_then(parse_playlist_member)).collect())
        .unwrap_or_default();

    let content = pl.get("content").unwrap_or(&Value::Null);
    let total_count = content.get("totalCount").and_then(Value::as_u64);
    let raw_items = page_rows(content, "fetchPlaylist")?;

    let mut items = Vec::with_capacity(raw_items.len());
    for row in raw_items {
        let uid = arc_str(row.get("uid").and_then(Value::as_str).unwrap_or(""));
        let added_at = opt_arc_str(row.pointer("/addedAt/isoString"));
        let added_by = row.get("addedBy").and_then(parse_playlist_member);
        let wrapper = &row["itemV2"];
        // What is not given out here still says what it is in the newer description of the row.
        let known = row.pointer("/itemV3/data/uri").and_then(Value::as_str).and_then(Uri::from_api);
        let withheld = matches!(wrapper["data"]["__typename"].as_str(), None | Some("RestrictedContent" | "NotFound"));
        let content = if let Some(ep) = parse_episode_node(&wrapper["data"]) {
            PlaylistItemContent::Episode(Box::new(ep))
        } else if let Some(uri) = known.clone().filter(|u| withheld && u.kind() == UriKind::Episode) {
            PlaylistItemContent::Episode(Box::new(Episode { uri, playable: false, ..Episode::default() }))
        } else {
            let mut track = track_row(wrapper);
            if let Some(uri) = known.filter(|_| withheld || track.incomplete) {
                track.uri = uri;
            }
            track.added_at = added_at.clone();
            PlaylistItemContent::Track(Box::new(track))
        };
        let item_mix = row
            .get("attributes")
            .and_then(Value::as_array)
            .map(|arr| {
                crate::mixing::parse_item_mix_attrs(
                    arr.iter().filter_map(|a| Some((a.get("key")?.as_str()?, a.get("value")?.as_str()?))),
                )
            })
            .unwrap_or_default();
        items.push(PlaylistItem { uid, added_at, added_by, content, mix: item_mix });
    }

    let total_duration_ms = items.iter().map(|i| i.content.duration_ms()).fold(0u64, u64::saturating_add);
    let next_cursor = next_offset_cursor(cursor.offset, cursor.limit, raw_items.len(), total_count);

    let header_image = ["header_image_url_desktop", "image_url"]
        .into_iter()
        .find_map(|key| {
            let direct = pl.get(key).or_else(|| pl["formatListData"].get(key)).and_then(Value::as_str);
            direct.or_else(|| attribute(pl, key)).filter(|url| !url.is_empty())
        })
        .map(|url| ImageSet::named(url, None))
        .unwrap_or_default();
    let made_for = attribute(pl, "madeFor.username")
        .filter(|name| !name.is_empty() && attribute(pl, "madeFor.displayed") != Some("0"))
        .map(|name| PlaylistMember { username: name.into(), uri: Some(Uri::user(name)), ..Default::default() });
    let mix = pl
        .get("attributes")
        .and_then(Value::as_array)
        .map(|arr| {
            crate::mixing::parse_playlist_mix_attrs(
                arr.iter().filter_map(|a| Some((a.get("key")?.as_str()?, a.get("value")?.as_str()?))),
            )
        })
        .unwrap_or_default();
    let is_chart = pl.get("format").and_then(Value::as_str).is_some_and(|f| f.eq_ignore_ascii_case("chart"))
        || pl.pointer("/formatListData/type").and_then(Value::as_str).is_some_and(|f| f.eq_ignore_ascii_case("chart"));
    let can_report = pl.get("abuseReportingEnabled").and_then(Value::as_bool).map(|allowed| allowed && !is_chart);
    let can_leave = pl.pointer("/currentUserCapabilities/canCancelMembership").and_then(Value::as_bool);
    Ok(Playlist {
        header_image,
        made_for,
        uri,
        name,
        description,
        owner,
        images,
        color,
        feed: feed(pl),
        feed_uri: feed_uri(pl),
        items,
        collaborators,
        total_count: page_total(total_count, cursor.offset, raw_items.len()),
        total_duration_ms,
        followers,
        public,
        collaborative,
        can_report,
        can_leave,
        revision,
        next_cursor,
        mix,
    })
}

/// One entry of the list `attributes`, which holds what the maker of a list added to it.
fn attribute<'a>(list: &'a Value, key: &str) -> Option<&'a str> {
    list["attributes"].as_array()?.iter().find(|a| a["key"] == key)?["value"].as_str()
}

pub fn parse_liked_songs(v: &Value, cursor: PageCursor) -> Result<Page<Track>, ApiError> {
    let page = v
        .pointer("/data/me/library/tracks")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("fetchLibraryTracks missing tracks page".into()))?;
    let total = page.get("totalCount").and_then(Value::as_u64);
    let raw = page_rows(page, "fetchLibraryTracks")?;
    let mut items = Vec::with_capacity(raw.len());
    for row in raw {
        let mut track = track_row(&row["track"]);
        track.added_at = opt_arc_str(row.pointer("/addedAt/isoString"));
        items.push(track);
    }
    let next = next_offset_cursor(cursor.offset, cursor.limit, raw.len(), total);
    Ok(Page { items, offset: cursor.offset, limit: cursor.limit, total, next })
}

pub fn parse_library_v3(v: &Value, cursor: PageCursor) -> Result<LibraryPage, ApiError> {
    let mut page = library_places(v, cursor)?;
    drop_gone(&mut page.items);
    Ok(page)
}

/// Something that is gone still has its place in the list, but neither a name nor a page.
pub(crate) fn drop_gone(items: &mut Vec<LibraryItem>) {
    use LibraryItemKind::{Folder, LikedSongs, YourEpisodes};
    items.retain(|i| i.incomplete || !i.name.is_empty() || matches!(i.kind, LikedSongs | YourEpisodes | Folder));
}

/// The library with every place that the server counts, also of what is gone.
pub(crate) fn library_places(v: &Value, cursor: PageCursor) -> Result<LibraryPage, ApiError> {
    let lib = v.pointer("/data/me/libraryV3").unwrap_or(&Value::Null);
    let total_count = lib.get("totalCount").and_then(Value::as_u64);
    let available_filters = lib
        .get("availableFilters")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|f| f.get("name").and_then(Value::as_str)).map(arc_str).collect())
        .unwrap_or_default();
    let raw = page_rows(lib, "libraryV3")?;
    let mut items = Vec::with_capacity(raw.len());

    for it in raw {
        let wrapper = it.get("item").unwrap_or(&Value::Null);
        let data = wrapper.get("data").unwrap_or(&Value::Null);
        let typename = data.get("__typename").and_then(Value::as_str).unwrap_or("");
        let uri = wrapper
            .get("_uri")
            .or_else(|| data.get("uri"))
            .and_then(Value::as_str)
            .and_then(Uri::from_api)
            .unwrap_or_default();
        let pinned = it.get("pinned").and_then(Value::as_bool).unwrap_or(false);
        let added_at = opt_arc_str(it.pointer("/addedAt/isoString"));
        let played_at = opt_arc_str(it.pointer("/playedAt/isoString"));

        let folder_depth =
            it.get("folderDepth").and_then(Value::as_u64).and_then(|d| u32::try_from(d).ok()).unwrap_or_default();
        let mut entry =
            LibraryItem { uri: uri.clone(), pinned, folder_depth, added_at, played_at, ..Default::default() };

        match typename {
            "PseudoPlaylist" => {
                entry.kind = if uri.as_str().contains("episode") {
                    LibraryItemKind::YourEpisodes
                } else {
                    LibraryItemKind::LikedSongs
                };
                entry.name = arc_str(data.get("name").and_then(Value::as_str).unwrap_or(""));
                entry.count = data.get("count").and_then(Value::as_u64);
                if let Some(img) = data.get("image") {
                    entry.images = parse_images(img);
                    entry.color = find_color(img);
                }
            }
            "Playlist" => {
                entry.kind = LibraryItemKind::Playlist;
                entry.name = arc_str(data.get("name").and_then(Value::as_str).unwrap_or(""));
                entry.subtitle = arc_str(data.pointer("/ownerV2/data/name").and_then(Value::as_str).unwrap_or(""));
                entry.owner = owner_username(data);
                if let Some(imgs) = data.get("images") {
                    entry.images = parse_images(imgs);
                    entry.color = find_color(imgs);
                }
            }
            "Artist" => {
                entry.kind = LibraryItemKind::Artist;
                entry.name = arc_str(data.pointer("/profile/name").and_then(Value::as_str).unwrap_or(""));
                entry.subtitle = arc_str("Artist");
                if let Some(vis) = data.pointer("/visuals/avatarImage") {
                    entry.images = parse_images(vis);
                    entry.color = find_color(vis);
                }
            }
            "Album" => {
                entry.kind = LibraryItemKind::Album;
                entry.name = arc_str(data.get("name").and_then(Value::as_str).unwrap_or(""));
                let artists = parse_artists(data);
                entry.subtitle = arc_str(&artists.iter().map(|a| a.name.as_ref()).collect::<Vec<_>>().join(", "));
                if let Some(cover) = data.get("coverArt") {
                    entry.images = parse_images(cover);
                    entry.color = find_color(cover);
                }
                entry.year = parse_release_date(data).year;
                entry.release_kind = data
                    .get("type")
                    .or_else(|| data.get("albumType"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ReleaseKind::from_api);
            }
            "Folder" => {
                entry.kind = LibraryItemKind::Folder;
                entry.name = arc_str(data.get("name").and_then(Value::as_str).unwrap_or(""));
                entry.count = data.get("playlistCount").and_then(Value::as_u64);
            }
            other => {
                entry.kind = match other {
                    "Show" | "Podcast" => LibraryItemKind::Show,
                    "Audiobook" => LibraryItemKind::Audiobook,
                    "Episode" => LibraryItemKind::Episode,
                    _ => LibraryItemKind::Other,
                };
                entry.name = arc_str(
                    data.get("name").or_else(|| data.pointer("/profile/name")).and_then(Value::as_str).unwrap_or(""),
                );
                entry.subtitle = arc_str(
                    data.pointer("/publisher/name")
                        .or_else(|| data.pointer("/authorsV2/0/name"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                );
                if let Some(art) = data.get("coverArt").or_else(|| data.get("image")) {
                    entry.images = parse_images(art);
                    entry.color = find_color(art);
                }
            }
        }
        if typename == "GenericError" {
            entry.kind = match uri.kind() {
                UriKind::Playlist => LibraryItemKind::Playlist,
                UriKind::Album => LibraryItemKind::Album,
                UriKind::Artist => LibraryItemKind::Artist,
                UriKind::Show => LibraryItemKind::Show,
                UriKind::Audiobook => LibraryItemKind::Audiobook,
                UriKind::Folder => LibraryItemKind::Folder,
                _ if uri.is_your_episodes() => LibraryItemKind::YourEpisodes,
                UriKind::Collection => LibraryItemKind::LikedSongs,
                _ => LibraryItemKind::Other,
            };
            entry.incomplete = true;
        }
        items.push(entry);
    }

    Ok(LibraryPage {
        items,
        total_count: page_total(total_count, cursor.offset, raw.len()),
        available_filters,
        next_cursor: next_offset_cursor(cursor.offset, cursor.limit, raw.len(), total_count),
    })
}

pub fn parse_account_profile(profile_json: &Value, account_json: Option<&Value>) -> Result<AccountProfile, ApiError> {
    let p = profile_json
        .pointer("/data/me/profile")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("profileAttributes missing profile".into()))?;
    let acc = account_json.and_then(|v| v.pointer("/data/me/account"));
    let uri = p.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_default();
    let username = arc_str(p.get("username").and_then(Value::as_str).unwrap_or(""));
    let display_name = arc_str(p.get("name").and_then(Value::as_str).unwrap_or(""));
    let account_id = opt_arc_str(p.get("accountId"));
    let images = p.get("avatar").map(parse_images).unwrap_or_default();
    let color = p.get("avatarBackgroundColor").and_then(Value::as_u64).map(|c| RgbColor::from_u32(c as u32));
    let product = acc.and_then(|a| opt_arc_str(a.get("product")));
    let country = acc.and_then(|a| opt_arc_str(a.get("country")));
    Ok(AccountProfile { uri, username, display_name, account_id, product, country, images, color })
}

pub fn parse_profile_people_proto(bytes: &[u8]) -> Result<Vec<ProfilePerson>, ApiError> {
    let fields = decode_fields(bytes)?;
    let mut out = Vec::new();
    for f in fields {
        if f.number == 1 && f.wire_type == 2 {
            if let Some(person) = parse_profile_person_msg(f.bytes) {
                out.push(person);
            }
        }
    }
    Ok(out)
}

fn parse_profile_person_msg(bytes: &[u8]) -> Option<ProfilePerson> {
    let fields = decode_fields(bytes).ok()?;
    let uri_raw = first_string(&fields, 1);
    let uri = Uri::from_api(&uri_raw)?;
    let name = first_string(&fields, 2);
    let img_url = first_string(&fields, 3);
    let images = ImageSet::named(&img_url, Some(640));
    Some(ProfilePerson { is_artist: uri.kind() == UriKind::Artist, uri, name: arc_str(&name), images })
}

fn parse_profile_playlist_msg(bytes: &[u8]) -> Option<PlaylistSummary> {
    let fields = decode_fields(bytes).ok()?;
    let uri = Uri::from_api(&first_string(&fields, 1))?;
    let name = first_string(&fields, 2);
    let img_url = first_string(&fields, 3);
    let followers = first_varint(&fields, 4);
    let owner_name = first_string(&fields, 5);
    let owner_uri_str = first_string(&fields, 6);
    let owner_uri = Uri::from_api(&owner_uri_str);
    let owner_username = owner_uri.as_ref().map(|u| u.id().to_string()).unwrap_or_default();
    let images = ImageSet::named(&img_url, Some(640));
    Some(PlaylistSummary {
        uri,
        name: arc_str(&name),
        description: arc_str(""),
        owner: PlaylistMember {
            username: arc_str(&owner_username),
            display_name: arc_str(&owner_name),
            uri: owner_uri,
            ..Default::default()
        },
        images,
        color: None,
        track_count: None,
        followers,
    })
}

pub fn parse_profile_view_proto(bytes: &[u8], fallback_username: &str) -> Result<Profile, ApiError> {
    if bytes.is_empty() {
        // Somebody without a name, a picture and a list would take the place of the profile.
        return Err(ApiError::Decode("empty profile".into()));
    }
    let fields = decode_fields(bytes)?;
    let uri_raw = first_string(&fields, 1);
    let uri = Uri::from_api(&uri_raw).unwrap_or_else(|| Uri::user(fallback_username));
    let username = if uri.kind() == UriKind::User && !uri.id().is_empty() {
        arc_str(uri.id())
    } else {
        arc_str(fallback_username)
    };
    let display_name = arc_str(&first_string(&fields, 2));
    let img_url = first_string(&fields, 3);
    let images = ImageSet::named(&img_url, Some(640));
    let color = first_varint(&fields, 16).filter(|&c| c != 0).map(|c| RgbColor::from_u32((c & 0xFF_FFFF) as u32));

    let mut recent_artists = Vec::new();
    let mut playlists = Vec::new();
    for f in &fields {
        if f.wire_type != 2 {
            continue;
        }
        match f.number {
            7 => {
                if let Some(p) = parse_profile_person_msg(f.bytes) {
                    recent_artists.push(p);
                }
            }
            8 => {
                if let Some(pl) = parse_profile_playlist_msg(f.bytes) {
                    playlists.push(pl);
                }
            }
            _ => {}
        }
    }

    let total_playlists = first_varint(&fields, 9).unwrap_or(playlists.len() as u64).max(playlists.len() as u64);
    let limit = playlists.len() as u64;
    let next = if (playlists.len() as u64) < total_playlists && !playlists.is_empty() {
        Some(PageCursor::new(playlists.len() as u64, limit.max(20)))
    } else {
        None
    };

    Ok(Profile {
        uri,
        username,
        display_name,
        images,
        color,
        followers_count: first_varint(&fields, 4).unwrap_or(0),
        following_count: first_varint(&fields, 5).unwrap_or(0),
        is_following: first_varint(&fields, 6).unwrap_or(0) != 0,
        is_current_user: first_varint(&fields, 10).unwrap_or(0) != 0,
        is_verified: first_varint(&fields, 11).unwrap_or(0) != 0,
        allow_follows: first_varint(&fields, 23).unwrap_or(0) != 0,
        show_follows: first_varint(&fields, 24).unwrap_or(0) != 0,
        pronouns: arc_str(&first_string(&fields, 25)),
        location: arc_str(&first_string(&fields, 26)),
        bio: arc_str(&first_string(&fields, 27)),
        public_playlists: Page { items: playlists, offset: 0, limit, total: Some(total_playlists), next },
        followers: Page::default(),
        following: Page::default(),
        recent_artists,
        top_artists: Page::default(),
        top_tracks: Page::default(),
    })
}

pub fn parse_user_top_content(v: &Value, artists_cursor: PageCursor, tracks_cursor: PageCursor) -> TopContent {
    let profile = v.pointer("/data/me/profile").unwrap_or(&Value::Null);

    let artists = profile
        .get("topArtists")
        .map(|node| {
            let total = node.get("totalCount").and_then(Value::as_u64);
            let raw = node.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let items: Vec<EntityCard> = raw.iter().filter_map(card_or_place).collect();
            let next = next_offset_cursor(artists_cursor.offset, artists_cursor.limit, raw.len(), total);
            Page { items, offset: artists_cursor.offset, limit: artists_cursor.limit, total, next }
        })
        .unwrap_or_default();

    let tracks = profile
        .get("topTracks")
        .map(|node| {
            let total = node.get("totalCount").and_then(Value::as_u64);
            let raw = node.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let items: Vec<Track> = raw.iter().map(track_row).collect();
            let next = next_offset_cursor(tracks_cursor.offset, tracks_cursor.limit, raw.len(), total);
            Page { items, offset: tracks_cursor.offset, limit: tracks_cursor.limit, total, next }
        })
        .unwrap_or_default();

    TopContent { artists, tracks }
}

pub fn parse_episode(v: &Value) -> Result<Episode, ApiError> {
    let data = v
        .pointer("/data/episodeUnionV2")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("getEpisodeOrChapter missing episodeUnionV2".into()))?;
    parse_episode_node(data).ok_or_else(|| ApiError::Decode("episodeUnionV2 has unexpected type".into()))
}

pub fn parse_episode_node(data: &Value) -> Option<Episode> {
    let typename = data.get("__typename").and_then(Value::as_str).unwrap_or("");
    if typename != "Episode" && typename != "Chapter" {
        return None;
    }
    let uri = data.get("uri").or_else(|| data.get("_uri")).and_then(Value::as_str).and_then(Uri::from_api)?;
    let pod = data
        .pointer("/podcastV2/data")
        .filter(|p| !p.is_null())
        .or_else(|| data.pointer("/audiobookV2/data"))
        .unwrap_or(&Value::Null);
    let show_uri = pod.get("uri").and_then(Value::as_str).and_then(Uri::from_api);
    let show_name = arc_str(pod.get("name").and_then(Value::as_str).unwrap_or(""));
    let publisher = arc_str(pod.pointer("/publisher/name").and_then(Value::as_str).unwrap_or(""));
    let cover = data.get("coverArt").unwrap_or(&Value::Null);
    let images = parse_images(cover);
    let color = find_color(cover).or_else(|| find_color(data));
    let (description, links) = long_text(data);
    let is_video = data
        .get("mediaTypes")
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|m| m.as_str() == Some("VIDEO")));
    let transcript_url = data.pointer("/transcripts/items").and_then(Value::as_array).and_then(|arr| {
        arr.iter().filter_map(|t| t.get("readAlongUrlV2").and_then(Value::as_str)).find(|u| !u.is_empty()).map(arc_str)
    });

    Some(Episode {
        uri,
        name: arc_str(data.get("name").and_then(Value::as_str).unwrap_or("")),
        show_uri,
        show_name,
        publisher,
        description,
        links,
        // In a playlist it has another name.
        duration_ms: ["/duration/totalMilliseconds", "/episodeDuration/totalMilliseconds"]
            .iter()
            .find_map(|at| data.pointer(at).and_then(parse_u64_loose))
            .unwrap_or(0),
        release_date: opt_arc_str(data.pointer("/releaseDate/isoString")),
        images,
        color,
        explicit: is_explicit_rating(data),
        playable: data.pointer("/playability/playable").and_then(Value::as_bool).unwrap_or(true),
        is_video,
        is_chapter: typename == "Chapter",
        locked: data["isLocked"].as_bool().unwrap_or(false),
        played_ms: data.pointer("/playedState/playPositionMilliseconds").and_then(parse_u64_loose).unwrap_or(0),
        finished: data.pointer("/playedState/state").and_then(Value::as_str) == Some("COMPLETED"),
        transcript_url,
        wide_images: data
            .pointer("/visualIdentity/sixteenByNineCoverImage")
            .or_else(|| data.pointer("/visualIdentityTrait/sixteenByNineCoverImage"))
            .map(parse_images)
            .unwrap_or_default(),
        shades: shades(data, "squareCoverImage"),
    })
}

/// The description with its lines, from the HTML when there is some.
fn long_text(of: &Value) -> (Arc<str>, Vec<gravify_model::TextLink>) {
    let text = |key: &str| of.get(key).and_then(Value::as_str).filter(|t| !t.trim().is_empty());
    let (text, links) = described(text("htmlDescription").or_else(|| text("description")).unwrap_or_default());
    (arc_str(&text), links)
}

pub fn parse_show_metadata(v: &Value) -> Result<Show, ApiError> {
    let obj = v
        .pointer("/data/podcastUnionV2")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("queryShowMetadataV2 missing podcastUnionV2".into()))?;
    let cover = obj.get("coverArt").unwrap_or(&Value::Null);
    let uri = obj.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_default();
    let name = arc_str(obj.get("name").and_then(Value::as_str).unwrap_or(""));
    let (description, links) = long_text(obj);
    let rating = obj
        .pointer("/rating/averageRating")
        .filter(|r| r.get("showAverage").and_then(Value::as_bool) == Some(true))
        .and_then(|r| {
            Some(ShowRating {
                average: r.get("average")?.as_f64()? as f32,
                total_ratings: r.get("totalRatings").and_then(Value::as_u64).unwrap_or(0),
            })
        });
    let topics = obj
        .pointer("/topics/items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let title = t.get("title").and_then(Value::as_str)?;
                    let u = t.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
                    Some(TopicTag { title: arc_str(title), uri: u })
                })
                .collect()
        })
        .unwrap_or_default();
    let trailer = obj.pointer("/trailerV2/data").and_then(parse_episode_node).map(|mut ep| {
        if ep.show_uri.is_none() {
            ep.show_uri = Some(uri.clone());
        }
        if ep.show_name.is_empty() {
            ep.show_name = name.clone();
        }
        Box::new(ep)
    });

    Ok(Show {
        uri,
        name,
        publisher: arc_str(obj.pointer("/publisher/name").and_then(Value::as_str).unwrap_or("")),
        description,
        links,
        images: parse_images(cover),
        color: find_color(cover).or_else(|| find_color(obj)),
        media_type: arc_str(obj.get("mediaType").and_then(Value::as_str).unwrap_or("")),
        playable: obj.pointer("/playability/playable").and_then(Value::as_bool).unwrap_or(true),
        rating,
        topics,
        trailer,
        episodes: Vec::new(),
        total_episodes: 0,
        next_cursor: None,
    })
}

pub fn parse_audiobook_metadata(v: &Value) -> Result<Audiobook, ApiError> {
    let obj = v
        .pointer("/data/podcastUnionV2")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("queryShowMetadataV2 missing podcastUnionV2".into()))?;
    let show = parse_show_metadata(v)?;
    let authors = obj
        .get("authors")
        .or_else(|| obj.get("authorsV2"))
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|a| a.get("name").and_then(Value::as_str)).map(arc_str).collect())
        .unwrap_or_default();
    let narrators = obj
        .get("narrators")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|n| n.get("name").and_then(Value::as_str)).map(arc_str).collect())
        .unwrap_or_default();

    Ok(Audiobook {
        uri: show.uri,
        name: show.name,
        authors,
        narrators,
        publisher: show.publisher,
        description: show.description,
        images: show.images,
        color: show.color,
        playable: show.playable,
        rating: show.rating,
        chapters: Vec::new(),
        total_chapters: 0,
        next_cursor: None,
        coming: None,
    })
}

pub fn parse_episode_page(v: &Value, is_audiobook: bool, cursor: PageCursor) -> Result<Page<Episode>, ApiError> {
    let pointer = if is_audiobook { "/data/podcastUnionV2/chaptersV2" } else { "/data/podcastUnionV2/episodesV2" };
    let node = v.pointer(pointer).unwrap_or(&Value::Null);
    let total = node.get("totalCount").and_then(Value::as_u64);
    let raw = page_rows(node, "episode page")?;
    let items: Vec<Episode> =
        raw.iter().map(|it| it.pointer("/entity/data").and_then(parse_episode_node).unwrap_or_default()).collect();
    let next = node
        .pointer("/pagingInfo/nextOffset")
        .and_then(Value::as_u64)
        .filter(|&off| !raw.is_empty() && cursor.limit > 0 && off > cursor.offset && total.is_none_or(|t| off < t))
        .map(|off| PageCursor::new(off, cursor.limit))
        .or_else(|| next_offset_cursor(cursor.offset, cursor.limit, raw.len(), total));
    Ok(Page { items, offset: cursor.offset, limit: cursor.limit, total, next })
}

pub fn parse_lyrics(v: &Value) -> Result<Lyrics, ApiError> {
    let l = v
        .get("lyrics")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("color-lyrics response missing 'lyrics' object".into()))?;
    let sync_type = LyricsSyncType::from_api(l.get("syncType").and_then(Value::as_str).unwrap_or("UNSYNCED"));
    let mut lines = Vec::new();
    if let Some(arr) = l.get("lines").and_then(Value::as_array) {
        for line in arr {
            let words_str = line.get("words").and_then(Value::as_str).unwrap_or("");
            let start_ms = line.get("startTimeMs").and_then(parse_u64_loose).unwrap_or(0);
            let end_ms = line.get("endTimeMs").and_then(parse_u64_loose).filter(|&e| e > start_ms);
            let syllables = parse_syllables(line, words_str, start_ms, end_ms).unwrap_or_default();
            let transliterated_words = opt_arc_str(line.get("transliteratedWords"));
            lines.push(LyricLine { start_ms, end_ms, words: arc_str(words_str), transliterated_words, syllables });
        }
    }
    let colors = v.get("colors").and_then(|c| {
        let parse_argb = |k: &str| -> Option<RgbColor> {
            let n = c.get(k)?.as_i64()?;
            Some(RgbColor::from_u32((n as i32 as u32) & 0xFF_FFFF))
        };
        let background = parse_argb("background");
        let text = parse_argb("text");
        let highlight_text = parse_argb("highlightText");
        if background.is_some() || text.is_some() || highlight_text.is_some() {
            Some(LyricsColors { background, text, highlight_text })
        } else {
            None
        }
    });
    let has_vocal_removal = v.get("hasVocalRemoval").and_then(Value::as_bool).unwrap_or(false);
    // Alternatives have no timestamps. Dropping a malformed element would shift every subsequent line.
    let alternatives = l
        .get("alternatives")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|alt| {
            let language = alt.get("language")?.as_str()?.trim();
            let translated = alt.get("lines")?.as_array()?;
            if language.is_empty() || translated.len() != lines.len() {
                return None;
            }
            Some(gravify_model::LyricsAlternative {
                language: language.into(),
                lines: translated.iter().map(|s| arc_str(s.as_str().unwrap_or(""))).collect(),
            })
        })
        .collect();
    Ok(Lyrics {
        alternatives,
        sync_type,
        lines,
        provider: opt_arc_str(l.get("provider")),
        provider_display_name: opt_arc_str(l.get("providerDisplayName")),
        language: opt_arc_str(l.get("language")),
        is_rtl: l.get("isRtlLanguage").and_then(Value::as_bool).unwrap_or(false),
        colors,
        has_vocal_removal,
    })
}

fn parse_syllables(line: &Value, words: &str, from_ms: u64, until_ms: Option<u64>) -> Option<Vec<LyricSyllable>> {
    let arr = line.get("syllables")?.as_array()?;
    if arr.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut chars = words.chars();
    let mut last_ms = from_ms;
    for (idx, part) in arr.iter().enumerate() {
        let start_ms = parse_u64_loose(part.get("startTimeMs")?)?;
        if start_ms < last_ms || (idx > 0 && start_ms == last_ms) || until_ms.is_some_and(|u| start_ms >= u) {
            return None;
        }
        let end_ms = part.get("endTimeMs").and_then(parse_u64_loose).filter(|&e| e > start_ms);
        let num_chars = usize::try_from(parse_u64_loose(part.get("numChars")?)?).ok()?;
        let start_byte = words.len() - chars.as_str().len();
        chars.nth(num_chars.checked_sub(1)?)?;
        out.push(LyricSyllable { start_byte, start_ms, end_ms });
        last_ms = start_ms;
    }
    chars.as_str().trim().is_empty().then_some(out)
}

pub fn parse_track_credits(v: &Value) -> TrackCredits {
    let trait_val = v.pointer("/data/trackUnion/creditsTrait").unwrap_or(&Value::Null);
    let mut groups: Vec<CreditGroup> = Vec::new();
    let mut indices = std::collections::HashMap::new();
    if let Some(items) = trait_val.pointer("/contributors/items").and_then(Value::as_array) {
        for item in items {
            let Some(name) = item.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            let role = item.get("role").and_then(Value::as_str).unwrap_or("");
            let group_name = item.pointer("/roleGroup/name").and_then(Value::as_str).unwrap_or("Credits");
            let contributor = CreditContributor {
                name: arc_str(name),
                role: arc_str(role),
                uri: item.get("uri").and_then(Value::as_str).and_then(Uri::from_api),
            };
            let index = *indices.entry(group_name).or_insert_with(|| {
                groups.push(CreditGroup { name: arc_str(group_name), contributors: Vec::new() });
                groups.len() - 1
            });
            groups[index].contributors.push(contributor);
        }
    }
    let sources = trait_val
        .pointer("/sources/items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.get("name").and_then(Value::as_str))
                .filter(|s| !s.is_empty())
                .map(arc_str)
                .collect()
        })
        .unwrap_or_default();
    TrackCredits { groups, sources }
}

pub fn parse_extracted_colors_batch(v: &Value) -> Vec<Option<ExtractedColor>> {
    let Some(arr) = v.pointer("/data/extractedColors").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter().map(parse_extracted_color_obj).collect()
}

pub fn parse_entity_extracted_color(v: &Value) -> Option<ExtractedColor> {
    let data = v.get("data")?.as_object()?;
    for val in data.values() {
        if let Some(ec) = find_extracted_color_deep(val) {
            return Some(ec);
        }
    }
    None
}

fn find_extracted_color_deep(v: &Value) -> Option<ExtractedColor> {
    if let Some(ec) = parse_extracted_color_obj(v) {
        return Some(ec);
    }
    match v {
        Value::Object(map) => map.values().find_map(find_extracted_color_deep),
        Value::Array(arr) => arr.iter().find_map(find_extracted_color_deep),
        _ => None,
    }
}

/// The text of a description, without its links and entities.
pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    entities(&out).trim().to_string()
}

/// The characters that stand behind `&amp;`, `&#39;` and `&#x1d59b;`. What is not known stays as it is written.
pub(crate) fn entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // The longest one that is known has eight characters.
        let end = rest.bytes().take(12).position(|b| b == b';');
        let known = end.and_then(|end| Some((entity(&rest[1..end])?, end)));
        match known {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        // Rust would take a sign in front of the number too.
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) if !hex.starts_with('+') => u32::from_str_radix(hex, 16).ok()?,
            None if !number.starts_with('+') => number.parse().ok()?,
            _ => return None,
        };
        let c = match code {
            0x80..=0x9f => WINDOWS.chars().nth(code as usize - 0x80)?,
            _ => char::from_u32(code)?,
        };
        return Some(c).filter(|c| !c.is_control() || *c == '\n');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bull" => '•',
        "trade" => '™',
        _ => {
            let at = LATIN.split_whitespace().position(|known| known == name)?;
            return char::from_u32(0xa0 + at as u32);
        }
    })
}

/// What old texts mean by the numbers from 128 to 159, which are no letters in Unicode.
const WINDOWS: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";

/// The names of the characters from U+00A0 to U+00FF, in their order.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 \
    sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring \
    AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash \
    Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc \
    euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute \
    thorn yuml";

// ---------------------------------------------------------------------------
// Base62 <-> 16-byte lowercase hex GID conversion (used by /metadata/4/track)

const SPOTIFY_BASE62: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Converts a 22-char Spotify base62 ID (or an already 32-char hex GID) to a 32-char lowercase hex GID.
pub fn base62_to_hex_gid(id: &str) -> Option<String> {
    let trimmed = id.trim();
    if trimmed.len() == 32 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(trimmed.to_ascii_lowercase());
    }
    if trimmed.len() != 22 {
        return None;
    }
    let mut value = 0u128;
    for b in trimmed.bytes() {
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as u128,
            b'a'..=b'z' => (b - b'a' + 10) as u128,
            b'A'..=b'Z' => (b - b'A' + 36) as u128,
            _ => return None,
        };
        value = value.checked_mul(62)?.checked_add(digit)?;
    }
    Some(format!("{value:032x}"))
}

/// Converts a 32-char hex GID to a 22-char Spotify base62 ID.
pub fn hex_gid_to_base62(hex_gid: &str) -> Option<String> {
    let trimmed = hex_gid.trim();
    if trimmed.len() != 32 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut value = u128::from_str_radix(trimmed, 16).ok()?;
    let mut chars = [b'0'; 22];
    for slot in chars.iter_mut().rev() {
        let rem = (value % 62) as usize;
        value /= 62;
        *slot = SPOTIFY_BASE62[rem];
    }
    if value != 0 {
        return None;
    }
    String::from_utf8(chars.to_vec()).ok()
}

// ---------------------------------------------------------------------------
// Additional parsers for official desktop operations

pub fn parse_profile_playlists_proto(bytes: &[u8], cursor: PageCursor) -> Result<Page<PlaylistSummary>, ApiError> {
    let fields = decode_fields(bytes)?;
    let mut items = Vec::new();
    for f in &fields {
        if f.number == 1 && f.wire_type == 2 {
            items.push(parse_profile_playlist_msg(f.bytes).unwrap_or_default());
        }
    }
    let total = first_varint(&fields, 2);
    let next = next_offset_cursor(cursor.offset, cursor.limit, items.len(), total);
    Ok(Page { items, offset: cursor.offset, limit: cursor.limit, total, next })
}

pub fn parse_profile_privacy_proto(bytes: &[u8]) -> Result<ProfilePrivacySettings, ApiError> {
    let fields = decode_fields(bytes)?;
    Ok(ProfilePrivacySettings {
        allow_follows: first_varint(&fields, 3).unwrap_or(0) != 0,
        show_follows: first_varint(&fields, 4).unwrap_or(0) != 0,
        show_published_playlists: first_varint(&fields, 5).unwrap_or(0) != 0,
    })
}

pub fn parse_album_tracks(v: &Value, cursor: PageCursor) -> Result<Page<Track>, ApiError> {
    let a = v
        .pointer("/data/albumUnion")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("queryAlbumTracks missing albumUnion".into()))?;
    let tracks_node = a.get("tracksV2").or_else(|| a.get("tracks")).unwrap_or(&Value::Null);
    let total = tracks_node.get("totalCount").and_then(Value::as_u64);
    let raw_items = page_rows(tracks_node, "queryAlbumTracks")?;
    let mut items = Vec::with_capacity(raw_items.len());
    for row in raw_items {
        let t_val = row.get("track").unwrap_or(row);
        items.push(track_row(t_val));
    }
    let next = next_offset_cursor(cursor.offset, cursor.limit, raw_items.len(), total);
    Ok(Page { items, offset: cursor.offset, limit: cursor.limit, total, next })
}

fn parse_merch_item(v: &Value) -> Option<MerchItem> {
    let uri = v.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
    let name = v.get("nameV2").or_else(|| v.get("name")).and_then(Value::as_str).unwrap_or("");
    let description = v.get("description").and_then(Value::as_str).unwrap_or("");
    let url = opt_arc_str(v.get("url"));
    let price = opt_arc_str(v.get("price"));
    let images =
        v.get("imageV2").or_else(|| v.get("image")).or_else(|| v.get("images")).map(parse_images).unwrap_or_default();
    Some(MerchItem { uri, name: arc_str(name), description: arc_str(description), url, price, images })
}

pub fn parse_album_merch(v: &Value) -> Result<AlbumMerch, ApiError> {
    let a = v
        .pointer("/data/albumUnion")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("queryAlbumMerch missing albumUnion".into()))?;
    let album_name = arc_str(a.get("name").and_then(Value::as_str).unwrap_or(""));
    let merch = a.get("merch").unwrap_or(&Value::Null);
    let items: Vec<MerchItem> = merch
        .get("items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_merch_item).collect())
        .unwrap_or_default();
    let total_count = merch.get("totalCount").and_then(Value::as_u64).unwrap_or(items.len() as u64);
    Ok(AlbumMerch { album_name, items, total_count })
}

pub fn parse_artist_discography_overview(v: &Value) -> Result<ArtistDiscographyOverview, ApiError> {
    let a = v
        .pointer("/data/artistUnion")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("queryArtistDiscographyOverview missing artistUnion".into()))?;
    let uri = a.get("uri").and_then(Value::as_str).and_then(Uri::from_api).unwrap_or_default();
    let name = arc_str(a.pointer("/profile/name").and_then(Value::as_str).unwrap_or(""));
    let disc = a.get("discography").unwrap_or(&Value::Null);
    let count = |k: &str| disc.pointer(&format!("/{k}/totalCount")).and_then(Value::as_u64).unwrap_or(0);
    Ok(ArtistDiscographyOverview {
        uri,
        name,
        all_count: count("all"),
        albums_count: count("albums"),
        singles_count: count("singles"),
        compilations_count: count("compilations"),
    })
}

pub fn parse_track_supplemental_sections(v: &Value) -> Result<TrackSupplementalSections, ApiError> {
    let tu = v
        .pointer("/data/trackUnion")
        .filter(|x| !x.is_null())
        .ok_or_else(|| ApiError::Decode("npvV2TrackSupplementalSections missing trackUnion".into()))?;

    let related_video_uris: Vec<Uri> = tu
        .pointer("/relatedVideos/items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|it| it.pointer("/trackOfVideo/data/uri").and_then(Value::as_str).and_then(Uri::from_api))
                .collect()
        })
        .unwrap_or_default();

    let tour = tu.pointer("/artists/items").and_then(Value::as_array).into_iter().flatten().find_map(|artist| {
        let goods = &artist["goods"]["concerts"];
        let rows = goods["items"].as_array()?;
        let concerts: Vec<_> = rows.iter().filter_map(|row| music_pages::concert(&row["data"])).collect();
        let id = || Uri::parse(&format!("spotify:artist:{}", artist["id"].as_str()?)).ok();
        let artist = artist["uri"].as_str().and_then(Uri::from_api).or_else(id)?;
        let total = goods["totalCount"].as_u64().unwrap_or(concerts.len() as u64);
        (!concerts.is_empty()).then_some(OnTour { artist, concerts, total })
    });

    let merch: Vec<MerchItem> = tu
        .pointer("/merch/items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_merch_item).collect())
        .unwrap_or_default();

    Ok(TrackSupplementalSections { related_video_uris, tour, merch })
}

fn parse_dynamic_rgba(v: &Value) -> Option<DynamicColorRgba> {
    let r = u8::try_from(v.get("red")?.as_u64()?).ok()?;
    let g = u8::try_from(v.get("green")?.as_u64()?).ok()?;
    let b = u8::try_from(v.get("blue")?.as_u64()?).ok()?;
    let a = v.get("alpha").and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok()).unwrap_or(255);
    Some(DynamicColorRgba::new(r, g, b, a))
}

fn parse_dynamic_color_set(v: &Value) -> Option<DynamicColorSet> {
    let set = DynamicColorSet {
        background_base: v.get("backgroundBase").and_then(parse_dynamic_rgba),
        background_tinted_base: v.get("backgroundTintedBase").and_then(parse_dynamic_rgba),
        text_base: v.get("textBase").and_then(parse_dynamic_rgba),
        text_bright_accent: v.get("textBrightAccent").and_then(parse_dynamic_rgba),
        text_subdued: v.get("textSubdued").and_then(parse_dynamic_rgba),
    };
    if set.background_base.is_some()
        || set.background_tinted_base.is_some()
        || set.text_base.is_some()
        || set.text_bright_accent.is_some()
        || set.text_subdued.is_some()
    {
        Some(set)
    } else {
        None
    }
}

pub(crate) fn parse_dynamic_color_theme(v: &Value) -> Option<DynamicColorTheme> {
    let theme = DynamicColorTheme {
        encore_base_set_text_color: v.get("encoreBaseSetTextColor").and_then(parse_dynamic_rgba),
        min_contrast: v.get("minContrast").and_then(parse_dynamic_color_set),
        high_contrast: v.get("highContrast").and_then(parse_dynamic_color_set),
        higher_contrast: v.get("higherContrast").and_then(parse_dynamic_color_set),
    };
    if theme.encore_base_set_text_color.is_some()
        || theme.min_contrast.is_some()
        || theme.high_contrast.is_some()
        || theme.higher_contrast.is_some()
    {
        Some(theme)
    } else {
        None
    }
}

/// Album and artist answers bring the palette of their header image with them.
fn shades(entity: &Value, image: &str) -> Option<HeaderColors> {
    parse_dynamic_color_theme(&entity["visualIdentity"][image]["extractedColorSet"])?.header()
}

pub fn parse_dynamic_colors_batch(v: &Value) -> Vec<Option<DynamicColors>> {
    let Some(arr) = v.pointer("/data/dynamicColors").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .map(|entry| {
            let tn = entry.get("__typename").and_then(Value::as_str);
            if matches!(tn, Some("GenericError") | Some("NotFound")) || entry.is_null() {
                return None;
            }
            let best_fit = opt_arc_str(entry.get("bestFit"));
            let dark = entry.get("dark").and_then(parse_dynamic_color_theme);
            let light = entry.get("light").and_then(parse_dynamic_color_theme);
            if best_fit.is_none() && dark.is_none() && light.is_none() {
                return None;
            }
            Some(DynamicColors { best_fit, dark, light })
        })
        .collect()
}

pub fn parse_feed_baseline_lookup(v: &Value) -> Vec<FeedBaselineEntry> {
    let Some(arr) = v.pointer("/data/lookup").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(uri_str) = entry.get("_uri").or_else(|| entry.pointer("/data/uri")).and_then(Value::as_str) else {
            continue;
        };
        let Some(uri) = Uri::from_api(uri_str) else {
            continue;
        };
        let preview_items = entry
            .pointer("/data/previewItems/items")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|row| {
                        let d = row.get("data").unwrap_or(row);
                        let p_uri = d.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
                        let name = arc_str(d.get("name").and_then(Value::as_str).unwrap_or(""));
                        let cover =
                            d.pointer("/albumOfTrack/coverArt").or_else(|| d.get("coverArt")).unwrap_or(&Value::Null);
                        let images = parse_images(cover);
                        let color = find_color(cover).or_else(|| find_color(d));
                        let audio_preview_url = opt_arc_str(d.pointer("/previews/audioPreviews/items/0/url"));
                        let canvas_url = opt_arc_str(d.pointer("/canvas/url"));
                        Some(FeedPreviewItem { uri: p_uri, name, images, color, audio_preview_url, canvas_url })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(FeedBaselineEntry { uri, preview_items });
    }
    out
}

pub fn parse_lookup_child_entities(v: &Value) -> Vec<EntityVisualIdentity> {
    let Some(arr) = v.pointer("/data/lookupEntities").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|entry| {
            let uri = entry.get("uri").and_then(Value::as_str).and_then(Uri::from_api)?;
            let images = entry.pointer("/visualIdentityTrait/squareCoverImage").map(parse_images).unwrap_or_default();
            Some(EntityVisualIdentity { uri, images })
        })
        .collect()
}

pub fn parse_track_metadata_v4(v: &Value) -> Result<TrackMetadata, ApiError> {
    let gid = v.get("gid").and_then(Value::as_str).unwrap_or("");
    let canonical_uri = v
        .get("canonical_uri")
        .and_then(Value::as_str)
        .and_then(Uri::from_api)
        .or_else(|| hex_gid_to_base62(gid).map(|id| Uri::track(&id)))
        .ok_or_else(|| ApiError::Decode("metadata/4/track missing canonical_uri and gid".into()))?;
    let name = arc_str(v.get("name").and_then(Value::as_str).unwrap_or(""));
    let artists: Vec<ArtistRef> = v
        .get("artist")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    let a_name = a.get("name").and_then(Value::as_str)?;
                    let a_uri = a
                        .get("gid")
                        .and_then(Value::as_str)
                        .and_then(hex_gid_to_base62)
                        .map(|id| Uri::artist(&id))
                        .unwrap_or_default();
                    Some(ArtistRef { uri: a_uri, name: arc_str(a_name) })
                })
                .collect()
        })
        .unwrap_or_default();

    let album_val = v.get("album");
    let album = album_val.and_then(|a| {
        let a_name = a.get("name").and_then(Value::as_str)?;
        let a_uri = a
            .get("gid")
            .and_then(Value::as_str)
            .and_then(hex_gid_to_base62)
            .map(|id| Uri::album(&id))
            .unwrap_or_default();
        Some(AlbumRef { uri: a_uri, name: arc_str(a_name) })
    });
    let images = album_val
        .and_then(|a| a.pointer("/cover_group/image"))
        .and_then(Value::as_array)
        .map(|arr| {
            let vec = arr
                .iter()
                .filter_map(|img| {
                    let file_id = img.get("file_id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
                    let w = img.get("width").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
                    let h = img.get("height").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
                    Some(Image::new(format!("{IMAGE_CDN_PREFIX}{file_id}"), w, h))
                })
                .collect();
            ImageSet::from_vec(vec)
        })
        .unwrap_or_default();

    let duration_ms = v.get("duration").and_then(parse_u64_loose).unwrap_or(0);
    let track_number = v.get("number").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let disc_number = v.get("disc_number").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let explicit = v.get("explicit").and_then(Value::as_bool).unwrap_or(false);
    let popularity = v.get("popularity").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    let has_lyrics = v.get("has_lyrics").and_then(Value::as_bool).unwrap_or(false);
    let original_title = opt_arc_str(v.get("original_title"));
    let label = album_val.and_then(|a| opt_arc_str(a.get("label")));
    let release_date = album_val.and_then(|a| a.get("date")).map(parse_release_date).unwrap_or_default();
    let media_type = opt_arc_str(v.get("media_type"));
    let isrc = v.get("external_id").and_then(Value::as_array).and_then(|arr| {
        arr.iter()
            .find(|e| e.get("type").and_then(Value::as_str) == Some("isrc"))
            .and_then(|e| opt_arc_str(e.get("id")))
    });

    let track = Track {
        uri: canonical_uri,
        name,
        artists: Arc::from(artists),
        album,
        duration_ms,
        images,
        color: None,
        playable: true,
        explicit_disabled: false,
        explicit,
        has_video: false,
        is_video: false,
        track_number,
        disc_number,
        playcount: None,
        added_at: None,
        incomplete: false,
    };

    Ok(TrackMetadata {
        track,
        gid: arc_str(gid),
        original_title,
        popularity,
        has_lyrics,
        label,
        release_date,
        media_type,
        isrc,
    })
}

mod music_pages;
pub use music_pages::*;

#[cfg(test)]
mod discover_tests {
    use super::*;
    use serde_json::json;

    /// As the page of an album is answered: the date only as a text, and the kind of a right beside it.
    #[test]
    fn an_album_has_its_whole_date_and_the_signs_of_its_rights() {
        let album = |date: Value| {
            let page = json!({ "data": { "albumUnion": {
                "uri": "spotify:album:a", "name": "A", "date": date,
                "copyright": { "items": [
                    { "type": "C", "text": "2024 broke" }, { "type": "P", "text": "2024 broke" },
                    { "type": "X", "text": "other" }, { "text": "untyped" }
                ] }
            } } });
            album_page(&page, PageCursor::default(), 0).unwrap().album
        };
        let day = |date: Value| {
            let d = album(date).release_date;
            (d.year, d.month, d.day)
        };
        let iso = "2024-04-04T00:00:00Z";
        assert_eq!(day(json!({ "isoString": iso, "precision": "DAY" })), (Some(2024), Some(4), Some(4)));
        assert_eq!(day(json!({ "isoString": iso })), (Some(2024), Some(4), Some(4)));
        assert_eq!(day(json!({ "isoString": iso, "precision": "MONTH" })), (Some(2024), Some(4), None));
        assert_eq!(day(json!({ "isoString": "1970-01-01T00:00:00Z", "precision": "YEAR" })), (Some(1970), None, None));
        assert_eq!(day(json!({ "isoString": "2024" })), (Some(2024), None, None));
        assert_eq!(
            day(json!({ "year": 2024, "month": 4, "day": 4, "precision": "DAY" })),
            (Some(2024), Some(4), Some(4))
        );
        assert_eq!(
            *album(json!({})).copyrights,
            ["© 2024 broke", "℗ 2024 broke", "(X) other", "untyped"].map(Into::into)
        );
    }

    #[test]
    fn characters_that_are_written_as_numbers_become_letters_again() {
        assert_eq!(strip_html_tags("&#x1d59b;&#x1d58e;&#120215; 404 &#39;&amp;lt;&#39;"), "𝖛𝖎𝖗 404 '&lt;'");
        assert_eq!(
            strip_html_tags("Tom &amp; Jerry &ndash; R&B; AT&T &unknown; &#xffffffff; &"),
            "Tom & Jerry – R&B; AT&T &unknown; &#xffffffff; &"
        );
        assert_eq!(strip_html_tags("<a href=\"x\">caf&eacute; &yuml;</a> &#0;"), "café ÿ &#0;");
    }

    #[test]
    fn numbers_that_stand_for_no_letter_stay_as_they_are_written() {
        for odd in
            ["&#+65;", "&#x+41;", "&#xd800;", "&#1114112;", "&#99999999999999999999;", "&#;", "&#x;", "&;", "&#129;"]
        {
            assert_eq!(strip_html_tags(odd), odd);
        }
        // Old texts have the numbers of Windows. A browser shows them so.
        assert_eq!(strip_html_tags("&#147;It&#146;s&#148; &#150; &#x80;"), "“It’s” – €");
        let long = "&".repeat(200_000);
        assert_eq!(strip_html_tags(&long), long);
    }

    #[test]
    fn browse_uses_the_feature_destination_and_ignores_non_grid_sections() {
        let item = json!({"uri":"spotify:xlink:demo","content":{"data":{
            "__typename":"BrowseClientFeature","featureUri":"spotify:concerts",
            "title":{"transformedLabel":"Live"},"backgroundColor":{"hex":"#aabbcc"}
        }}});
        let response = json!({"data":{"browseStart":{"sections":{"items":[
            {"data":{"__typename":"BrowseGenericSectionData"},"sectionItems":{"items":[item]}},
            {"data":{"__typename":"BrowseGridSectionData"},"sectionItems":{"items":[item]}}
        ]}}}});
        let tiles = parse_browse_categories(&response);
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].uri.as_str(), "spotify:concerts");
    }

    #[test]
    fn search_shelves_stay_between_their_neighboring_rows() {
        let artist = json!({"item":{"data":{"__typename":"Artist","uri":"spotify:artist:a"}}});
        let shelf = json!({"item":{"__typename":"SearchSectionEntity","data":{"sectionType":"GENERIC","items":[]}}});
        let response = json!({"data":{"searchV2":{"topResultsV2":{"itemsV2":[artist,shelf,shelf,artist,shelf]}}}});
        let results = parse_search(&response, "test", PageCursor::first(50));
        assert_eq!(results.top_results.len(), 2);
        assert_eq!(results.sections.iter().map(|s| s.after).collect::<Vec<_>>(), [1, 1, 2]);
    }

    #[test]
    fn shortcuts_drop_the_odd_tail_before_filtering_unavailable_items() {
        let item = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:test","name":"List"}}});
        let section = json!({"data":{"__typename":"HomeShortsSectionData",
          "headerEntity":{"data":{"coverArt":{"sources":[{"url":"https://example.com/a","width":48,"height":48}]}}}},
          "sectionItems":{"items":[item,{},item]}});
        let parsed = parse_home_section_node(&section, PageCursor::first(10));
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.header.images.sources.len(), 1);
    }

    #[test]
    fn a_shelf_about_an_entity_separates_its_name_from_the_words() {
        let section = json!({"data":{"__typename":"HomeGenericSectionData",
            "title":{"transformedLabel":"More like Sea","translatedBaseText":"More like {0}"},
            "headerEntity":{"data":{"name":"Sea"}}},"sectionItems":{"items":[]}});
        let parsed = parse_home_section_node(&section, PageCursor::first(10));
        assert_eq!(&*parsed.title, "More like Sea");
        let (name, words) = parsed.header.name.unwrap();
        assert_eq!((&*name, &*words), ("Sea", "More like"));
    }

    #[test]
    fn home_retains_nested_facets_and_feed_metadata() {
        let response = json!({"data":{"home":{
            "homeChips":[{"id":"books","label":{"transformedLabel":"Books"},
                "subChips":[{"id":"new","label":{"translatedBaseText":"New"}},{}]}],
            "sectionContainer":{"sections":{"items":[{
                "data":{"__typename":"HomeFeedBaselineSectionData","iconName":"ALBUM",
                    "headerEntity":{"data":{"uri":"spotify:genre:quiet"}}},
                "sectionItems":{"items":[{"content":{"data":{"__typename":"Playlist",
                    "uri":"spotify:playlist:demo","name":"Sea","description":"Listen"}}}]}
            }]}}
        }}});
        let home = parse_home(&response);
        assert_eq!(home.chips[0].children.len(), 1);
        assert_eq!(&*home.chips[0].children[0].id, "new");
        let section = &home.sections[0];
        assert_eq!(&*section.section_type, "HomeFeedBaselineSectionData");
        assert_eq!(section.header.uri.as_ref().unwrap().id(), "quiet");
        assert_eq!(section.header.icon.as_deref(), Some("ALBUM"));
        assert_eq!(section.description.as_deref(), Some("Listen"));
        assert_eq!(&*section.items[0].title, "Sea");
    }

    #[test]
    fn a_playlist_can_be_reported_where_the_server_allows_it_and_it_is_no_chart() {
        let read = |more: Value| {
            let mut list = json!({ "__typename": "Playlist", "uri": "spotify:playlist:other", "name": "Other",
                "content": { "totalCount": 0, "items": [] } });
            list.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let answer = json!({ "data": { "playlistV2": list } });
            parse_playlist(&answer, &Uri::playlist("other"), PageCursor::first(10)).unwrap().can_report
        };
        // Recorded for own playlists only: reporting is on there, and the capability is false.
        let capability = json!({ "canAbuseReport": false });
        let on = json!({ "currentUserCapabilities": capability, "abuseReportingEnabled": true });
        assert_eq!(read(on.clone()), Some(true));
        assert_eq!(read(json!({ "abuseReportingEnabled": false })), Some(false));
        assert_eq!(read(json!({ "abuseReportingEnabled": true, "format": "chart" })), Some(false));
        assert_eq!(read(json!({ "currentUserCapabilities": { "canAbuseReport": true } })), None);
    }

    #[test]
    fn a_music_video_in_the_search_is_one_and_brings_its_wide_picture() {
        let picture = |url: &str| json!({ "sources": [{ "url": url, "width": 640, "height": 640 }] });
        let song = |kind: &str| {
            json!({ "__typename": "Track", "uri": "spotify:track:v", "name": "V", "trackMediaType": kind,
                "albumOfTrack": { "uri": "spotify:album:a", "name": "A", "coverArt": picture("https://i/cover") },
                "visualIdentity": { "sixteenByNineCoverImage": { "image": { "data": {
                    "sources": [{ "url": "https://i/wide", "maxWidth": 640, "maxHeight": 360 }] } } } } })
        };
        let row = |kind: &str| json!({ "item": { "data": song(kind) } });
        let shelf = json!({ "item": { "__typename": "SearchSectionEntity", "data": { "title": {},
            "sectionType": "VIDEO_CONTENT", "items": [{ "data": song("VIDEO") }] } } });
        let answer =
            json!({ "data": { "searchV2": { "topResultsV2": { "itemsV2": [row("VIDEO"), row("AUDIO"), shelf] } } } });
        let found = parse_search(&answer, "v", PageCursor::first(10));
        let looks = |card: &EntityCard| {
            (card.track.as_ref().unwrap().is_video, card.images.largest().unwrap_or_default().to_string())
        };
        assert_eq!(looks(&found.top_results[0]), (true, "https://i/wide".into()));
        assert_eq!(
            looks(&found.top_results[1]),
            (false, "https://i/cover".into()),
            "a song with a video is still a song"
        );
        assert_eq!(looks(&found.sections[0].items[0]), (true, "https://i/wide".into()));
    }

    #[test]
    fn a_shared_playlist_can_be_left_where_the_server_says_so() {
        let read = |capabilities: Value| {
            let answer = json!({ "data": { "playlistV2": { "__typename": "Playlist", "uri": "spotify:playlist:other",
                "name": "Other", "content": { "totalCount": 0, "items": [] },
                "currentUserCapabilities": capabilities } } });
            parse_playlist(&answer, &Uri::playlist("other"), PageCursor::first(10)).unwrap().can_leave
        };
        assert_eq!(read(json!({ "canCancelMembership": true })), Some(true));
        assert_eq!(read(json!({ "canCancelMembership": false })), Some(false));
        assert_eq!(read(json!({})), None);
    }

    #[test]
    fn what_the_library_could_not_describe_keeps_its_row_and_what_is_gone_does_not() {
        let v = json!({"data":{"me":{"libraryV3":{"totalCount":4,"items":[
            {"item":{"_uri":"spotify:playlist:p1","data":{"__typename":"Playlist","name":"Rain"}}},
            {"pinned":true,"item":{"_uri":"spotify:playlist:p2","data":{"__typename":"GenericError"}}},
            {"item":{"_uri":"spotify:playlist:p3","data":{"__typename":"NotFound"}}},
            {"item":{"_uri":"spotify:album:a1","data":{"__typename":"GenericError"}}}
        ]}}}});
        let page = parse_library_v3(&v, PageCursor::first(50)).unwrap();
        let rows: Vec<_> = page.items.iter().map(|i| (i.uri.as_str(), i.kind, i.incomplete, i.pinned)).collect();
        assert_eq!(
            rows,
            [
                ("spotify:playlist:p1", LibraryItemKind::Playlist, false, false),
                ("spotify:playlist:p2", LibraryItemKind::Playlist, true, true),
                ("spotify:album:a1", LibraryItemKind::Album, true, false),
            ]
        );
    }

    #[test]
    fn what_could_not_be_described_is_told_from_what_is_gone() {
        let odd = |uri: &str, why: &str| json!({"content":{"_uri":uri,"data":{"__typename":why}}});
        let card = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:a","name":"Rain"}}});
        let items = json!([
            odd("spotify:playlist:x", "GenericError"),
            card,
            odd("spotify:playlist:y", "NotFound"),
            odd("spotify:playlist:z", "GenericError")
        ]);
        let home = |items| {
            let section = json!({"data":{"__typename":"S"},"sectionItems":{"totalCount":4,"items":items}});
            parse_home(&json!({"data":{"home":{"sectionContainer":{"sections":{"items":[section]}}}}}))
        };
        let page = home(items);
        assert_eq!(page.sections[0].items.len(), 1);
        assert_eq!(page.sections[0].missing, [(0, Uri::playlist("x")), (2, Uri::playlist("z"))]);
        assert!(!page.is_mostly_there() && home(json!([card])).is_mostly_there());

        let row = |uid: &str, why: &str| json!({"uid":uid,"itemV2":{"_uri":format!("spotify:track:{uid}"),"data":{"__typename":why}}});
        let list = json!({"data":{"playlistV2":{"__typename":"Playlist","content":{"totalCount":2,
            "items":[row("a", "GenericError"), row("b", "NotFound")]}}}});
        let list = parse_playlist(&list, &Uri::playlist("p"), PageCursor::first(100)).unwrap();
        let rows: Vec<_> = list.items.iter().map(|i| i.content.as_track().unwrap()).collect();
        assert!(rows[0].incomplete && !rows[1].incomplete && !rows[0].playable);
        assert_eq!(rows[0].uri, Uri::track("a"));
    }

    #[test]
    fn every_list_of_cards_has_a_place_for_what_could_not_be_described() {
        let first = PageCursor::first(10);
        let card =
            |id: &str| json!({"data":{"__typename":"Playlist","uri":format!("spotify:playlist:{id}"),"name":id}});
        let odd = |uri: &str, why: &str| json!({"_uri":uri,"data":{"__typename":why}});
        let rows =
            || json!([odd("spotify:playlist:x", "GenericError"), card("a"), odd("spotify:playlist:y", "NotFound")]);
        let wrap = |key: &str| -> Value { rows().as_array().unwrap().iter().map(|row| json!({ key: row })).collect() };
        let expected = [(Uri::playlist("x"), true), (Uri::playlist("a"), false)];
        let told = |cards: &[EntityCard]| cards.iter().map(|c| (c.uri.clone(), c.incomplete)).collect::<Vec<_>>();

        let found = json!({"data":{"searchV2":{"topResultsV2":{"itemsV2":wrap("item")},"playlists":{"items":rows()}}}});
        let results = parse_search(&found, "x", first.clone());
        assert_eq!(told(&results.top_results), expected);
        assert_eq!(told(&results.playlists.items), expected);
        let Some(SearchTopResult::Entity(top)) = results.top_result else { panic!() };
        assert_eq!(top.uri, Uri::playlist("a"), "the best result is one that can be shown");
        assert_eq!(told(&parse_search_suggestions(&found, "x").entities), expected);

        let recent = json!({"data":{"recentSearches":{"recentSearchesItems":{"items":rows()}}}});
        let recent = parse_recent_searches(&recent).into_iter().map(|i| (i.uri, i.incomplete)).collect::<Vec<_>>();
        assert_eq!(recent, expected);

        let mut items = wrap("content");
        let tile = json!({"uri":"spotify:page:t","content":{"__typename":"BrowseSectionContainerWrapper",
            "data":{"__typename":"GenericError"}}});
        items.as_array_mut().unwrap().push(tile);
        let section = json!({"data":{"__typename":"BrowseGridSectionData"},"sectionItems":{"items":items}});
        let page =
            json!({"data":{"browse":{"sections":{"items":[section]}},"browseStart":{"sections":{"items":[section]}}}});
        let read = &parse_browse_page(&page, &Uri::default(), first.clone()).sections[0];
        assert_eq!(told(&read.items), expected);
        assert!(read.subcategories[0].incomplete && read.subcategories[0].uri.as_str() == "spotify:page:t");
        assert!(parse_browse_categories(&page).iter().any(|c| c.incomplete && c.uri.as_str() == "spotify:page:t"));

        let artist = json!({"data":{"artistUnion":{"__typename":"Artist","uri":"spotify:artist:a","profile":{"name":"A",
            "playlistsV2":{"items":rows()}},"relatedContent":{"relatedArtists":{"items":rows()}},
            "discography":{"topTracks":{"items":[{"track":{"__typename":"GenericError","uri":"spotify:track:t"}}]}}}}});
        let read = music_pages::artist_details(&artist, 0).unwrap();
        assert_eq!(told(&read.artist.related_artists), expected);
        assert_eq!(told(&read.playlists), expected);
        assert!(read.artist.top_tracks[0].incomplete);
        assert_eq!(told(&parse_artist_shelf(&artist, ArtistShelfKind::Related)), expected);

        let tracks =
            json!({"totalCount":1,"items":[{"uid":"1","track":{"__typename":"GenericError","uri":"spotify:track:t"}}]});
        let album = json!({"data":{"albumUnion":{"uri":"spotify:album:a","name":"A","tracksV2":tracks}}});
        assert!(parse_album(&album, first.clone()).unwrap().tracks[0].incomplete);
        assert!(parse_album_tracks(&album, first.clone()).unwrap().items[0].incomplete);

        let top = json!({"data":{"me":{"profile":{"topArtists":{"items":rows()}}}}});
        assert_eq!(told(&parse_user_top_content(&top, first.clone(), first).artists.items), expected);
        assert!(parse_profile_view_proto(&[], "alice").is_err(), "nobody has an empty profile");
    }

    #[test]
    fn parse_library_v3_reads_album_release_kind() {
        let v = json!({"data":{"me":{"libraryV3":{"totalCount":3,"items":[
            {"item":{"_uri":"spotify:album:a1","data":{"__typename":"Album","name":"One","type":"SINGLE"}}},
            {"item":{"_uri":"spotify:album:a2","data":{"__typename":"Album","name":"Two","albumType":"EP"}}},
            {"item":{"_uri":"spotify:album:a3","data":{"__typename":"Album","name":"Three"}}}
        ]}}}});
        let page = parse_library_v3(&v, PageCursor::first(50)).unwrap();
        assert_eq!(page.items[0].release_kind, Some(ReleaseKind::Single));
        assert_eq!(page.items[1].release_kind, Some(ReleaseKind::Ep));
        assert_eq!(page.items[2].release_kind, None);
    }

    #[test]
    fn the_e_stands_for_explicit_and_for_no_other_rating() {
        let read = |kind: &str, more: Value| {
            let mut data = json!({ "__typename": kind, "uri": "spotify:episode:ep1", "name": "Late Night",
                "identityTrait": { "name": "Late Night" }, "podcastV2": { "data": { "name": "City Show" } } });
            data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let card = parse_entity_card(&json!({ "content": { "data": data } })).unwrap();
            if let Some(episode) = &card.episode {
                assert_eq!(episode.explicit, card.explicit);
            }
            card.explicit
        };
        assert!(read("Episode", json!({ "contentRating": { "label": "EXPLICIT" } })));
        assert!(read("Episode", json!({ "contentRatingsV2": { "labels": ["EXPLICIT"] } })));
        // The names in a trait have a prefix.
        let trait_of = |name: &str| json!({ "consumptionExperienceTrait": { "contentRatings": [name] } });
        assert!(read("Entity", trait_of("CONTENT_RATING_EXPLICIT")));
        assert!(!read("Entity", trait_of("CONTENT_RATING_NOT_FOR_CHILDREN")));
        // Ages have badges of their own.
        for label in ["NOT_FOR_CHILDREN", "NINETEEN_PLUS", "SPOTIFY_18_PLUS"] {
            assert!(!read("Episode", json!({ "contentRatingsV2": { "labels": [label] } })), "{label}");
        }
        assert!(!read(
            "Episode",
            json!({ "contentRating": { "label": "NONE" }, "contentRatingsV2": { "labels": [] } })
        ));
    }

    #[test]
    fn parse_watch_feed_entity_and_entrypoints() {
        let pl = json!({"data":{"playlistV2":{
            "__typename":"Playlist","uri":"spotify:playlist:pl1","name":"Rain",
            "watchFeedEntrypoint":{
                "entrypointUri":"spotify:watch-feed:playlist:pl1",
                "thumbnailImage":{"data":{"sources":[{"url":"https://example.invalid/thumb.jpg","width":300,"height":400}]}}
            },
            "content":{"totalCount":0,"items":[]}
        }}});
        let parsed_pl = parse_playlist(&pl, &Uri::playlist("pl1"), PageCursor::first(10)).unwrap();
        assert_eq!(parsed_pl.feed_uri, Uri::from_api("spotify:watch-feed:playlist:pl1"));
        assert!(!parsed_pl.feed.is_empty());

        let feed_json = json!({"data":{"getWatchFeedForEntity":{
            "totalCount":2,
            "pagingInfo":{"nextOffset":25},
            "items":[{
                "__typename":"TrackResponseWrapper",
                "data":{
                    "__typename":"Track",
                    "uri":"spotify:track:tr1",
                    "name":"Coastline",
                    "albumOfTrack":{
                        "uri":"spotify:album:al1",
                        "name":"Harbor",
                        "coverArt":{
                            "extractedColors":{"colorDark":{"hex":"#123456"}},
                            "sources":[{"url":"https://example.invalid/cov.jpg","width":640,"height":640}]
                        }
                    },
                    "artists":{"items":[{
                        "uri":"spotify:artist:ar1",
                        "profile":{"name":"The Lanterns"},
                        "saved":true,
                        "stats":{"monthlyListeners":12345}
                    }]},
                    "canvas":{
                        "url":"https://example.invalid/loop.mp4",
                        "thumbnail":{"sources":[{"url":"https://example.invalid/poster.jpg"}]},
                        "explicit":"EXPLICIT"
                    },
                    "contentRating":{"label":"NONE"},
                    "discoveryFeedHashtags":[{"title":"#ambient","uri":"spotify:genre:ambient"}],
                    "sharingInfo":{"shareUrl":"https://open.spotify.com/track/tr1"}
                }
            }]
        }}});
        let page = parse_watch_feed_entity(&feed_json, PageCursor::first(25)).unwrap();
        assert_eq!(page.total_count, Some(2));
        assert_eq!(page.next_offset, Some(25));
        assert_eq!(page.items.len(), 1);
        let item = &page.items[0];
        assert_eq!(item.uri, Uri::track("tr1"));
        assert_eq!(item.name.as_ref(), "Coastline");
        assert_eq!(item.album_uri, Some(Uri::album("al1")));
        assert_eq!(item.artists.len(), 1);
        assert_eq!(item.artists[0].name.as_ref(), "The Lanterns");
        assert_eq!(item.canvas_url.as_deref(), Some("https://example.invalid/loop.mp4"));
        assert!(item.explicit);
        assert_eq!(item.hashtags.len(), 1);
        assert_eq!(item.share_url.as_deref(), Some("https://open.spotify.com/track/tr1"));
    }
}
