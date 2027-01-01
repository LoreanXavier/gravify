//! Live events. See docs/spec/concerts.md.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::operations::{OperationKind, PersistedOperation};
use crate::parsers::{concert, parse_dynamic_color_theme, parse_entity_card, parse_images, parse_u64_loose};
use gravify_model::concerts::*;
use gravify_model::{EntityCard, Image, ImageSet, Uri, UriKind};
use serde_json::{json, Value};
use std::sync::Arc;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const fn query(name: &'static str, sha256: &'static str) -> PersistedOperation {
    PersistedOperation { name, kind: OperationKind::Query, sha256 }
}

const fn change(name: &'static str, sha256: &'static str) -> PersistedOperation {
    PersistedOperation { name, kind: OperationKind::Mutation, sha256 }
}

const CONCERT: PersistedOperation =
    query("concert", "14ad2df47d26f4e3c5314aeb2c055d949a026b32e02095494d1c76671b74ffc9");
const SAVE: PersistedOperation =
    change("addConcertToLibrary", "c4670bb9503f201cff5a61ee426a0aa93cac0eaa1c1b9b8c66d53e058f270f7c");
const REMOVE: PersistedOperation =
    change("removeConcertFromLibrary", "2b6a3dc45db6b423eb36c628ccb26768f2c03e75ae274e09a1701336d46dd21d");
const NOT_INTERESTED: PersistedOperation =
    change("concertNotInterestedSet", "81c188764fbf5c76d6b10a47c7b3623b46d9d13d69663a3774cfeae89d52e16e");
const INTERESTED: PersistedOperation =
    change("concertNotInterestedUndo", "6e7189ddd2537fa7f9700324986c1f062790746df9183066077952e5ca13494c");

const PLACES: PersistedOperation =
    query("concertLocationDetails", "b13f195349f188fee25480ae889d782852d68663bf07743c654244454750d681");
const GENRES: PersistedOperation =
    query("concertConcepts", "a409c1eb39b6345e7993d424d2408b65a6699bafc2b8a03217033e517cd76b72");
const FEED: PersistedOperation =
    query("concertFeed", "9cae2dbee3f47904c60bab45256260b3ddb9844d5ef25038c17112619d14ce9a");

const HOME: PersistedOperation =
    query("userLocation", "079939378ca79b67c6d047be9152ea940d21f10bbfa2f5d4cf4d8320d87774c2");
const FIND: PersistedOperation =
    query("searchConcertLocations", "43ededefcba8b3f519fd0c2d6c025dfeec9f742cf47d04a3c3711d95b27deda3");
const COUNT: PersistedOperation =
    query("concertCount", "29be9d486e073a49268e13ed9e2d2180187e669fcb7a19b98011aca7ab61b141");
const MOVE: PersistedOperation =
    change("saveLocation", "5502351e9f201ae29014ca55d3b24b755ba261a1a9eb35fb498cb4c7df419353");
const LEAVE: PersistedOperation =
    change("deleteLocation", "2f681a7c30da3bc905c469374aa2983d0d00a1b6ba88e5fdd6a23caa02057971");

const TOUR_PLACE: PersistedOperation =
    query("ArtistConcertsPageLocation", "320698465a352f0d0247ec8ed02471244106d4199820f99de4d0a785561c2b03");
const TOUR: PersistedOperation =
    query("ArtistConcerts", "ef53c43b865496b9890b7167eab1dc614a8949ef9451b3c41184ea888de8bd2b");

/// The answers to these changes do not carry the name of the request. The methods here look at them.
pub(crate) fn checked_here(op: PersistedOperation) -> bool {
    [SAVE, REMOVE, NOT_INTERESTED, INTERESTED, MOVE, LEAVE].contains(&op)
}

/// An artist without concerts, or an account without a place: the official client shows what there is.
pub(crate) fn may_be_missing(op: PersistedOperation) -> bool {
    op == TOUR
}

fn list<'a>(node: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> {
    node.pointer(path).and_then(Value::as_array).into_iter().flatten()
}

fn text(v: &Value) -> Arc<str> {
    v.as_str().unwrap_or_default().trim().into()
}

/// The clock of the venue is what counts, so the offset only goes into the comparison with now.
fn when(v: &Value) -> Option<When> {
    let iso = v.as_str()?;
    let date = iso.get(..10).filter(|d| d.bytes().filter(u8::is_ascii_digit).count() == 8)?;
    // Without seconds it is no RFC 3339.
    let whole = match iso.get(16..17) {
        Some("Z" | "+" | "-") => format!("{}:00{}", &iso[..16], &iso[16..]),
        _ => iso.to_owned(),
    };
    let unix = OffsetDateTime::parse(&whole, &Rfc3339).ok().map(OffsetDateTime::unix_timestamp);
    Some(When { date: date.into(), time: iso.get(11..16).unwrap_or_default().into(), unix })
}

fn concert_uri(v: &Value) -> Option<Uri> {
    v.as_str().filter(|u| u.starts_with("spotify:concert:")).and_then(Uri::from_api)
}

fn joined(parts: [&Value; 2]) -> Arc<str> {
    let parts: Vec<_> = parts.into_iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).collect();
    parts.join(", ").into()
}

/// A concert in a list. The second line is venue and city, the picture that of the first artist.
fn concert_card(data: &Value) -> Option<EntityCard> {
    let uri = concert_uri(&data["uri"])?;
    let portrait = list(data, "/artists/items")
        .map(|a| parse_images(a.pointer("/data/visuals/avatarImage").unwrap_or(&Value::Null)))
        .find(|images| !images.is_empty());
    let place = &data["location"];
    Some(EntityCard {
        kind: uri.kind(),
        uri,
        title: text(&data["title"]),
        subtitle: joined([&place["name"], &place["city"]]),
        images: portrait.unwrap_or_default(),
        event: Some(Box::new(EventCard::One(when(&data["startDateIsoString"]).unwrap_or_default()))),
        ..Default::default()
    })
}

fn color(v: &Value) -> Option<gravify_model::RgbColor> {
    Some(parse_dynamic_color_theme(v)?.higher_contrast?.background_base?.rgb())
}

fn price(amount: f64, currency: &str) -> Option<Price> {
    let known = amount > 0. && amount < 1e9 && currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase());
    known.then(|| Price { amount, currency: currency.into() })
}

fn offer(v: &Value) -> Option<TicketOffer> {
    let url = v["url"].as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://"))?;
    let amount = v["minPrice"].as_f64().or_else(|| v["minPrice"].as_str()?.parse().ok());
    let logo = v["providerImageUrl"].as_str().filter(|u| u.starts_with("https://"));
    Some(TicketOffer {
        url: url.into(),
        provider: text(&v["providerName"]),
        logo: logo.map(|u| ImageSet::from_vec(vec![Image::new(u, None, None)])).unwrap_or_default(),
        availability: match v["availability"].as_str() {
            Some("AVAILABLE") => Availability::Available,
            Some("FEW_LEFT") => Availability::FewLeft,
            Some("SOLD_OUT") => Availability::SoldOut,
            _ => Availability::Unknown,
        },
        sale: match v["saleType"].as_str() {
            Some("on-sale") => Sale::General,
            Some("presale") => Sale::Presale,
            _ => Sale::Other,
        },
        event_page: v["urlType"] == "EVENT_PAGE",
        starts: when(&v["dates"]["startDateIsoString"]),
        ends: when(&v["dates"]["endDateIsoString"]),
        price: amount.and_then(|a| price(a, v["currency"].as_str()?)),
    })
}

/// GeoNames numbers come as text, elsewhere they may be numbers.
fn place(v: &Value) -> Option<Place> {
    let id = v["geonameId"].as_str().map(str::to_owned).or_else(|| Some(v["geonameId"].as_u64()?.to_string()));
    let id = id.filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))?;
    let found =
        Place { id: id.into(), name: text(&v["name"]), full: text(&v["fullName"]), geohash: text(&v["geoHash"]) };
    (!found.label().is_empty()).then_some(found)
}

fn venue(concert: &Value) -> Venue {
    let v = &concert["location"];
    let point = &v["coordinates"];
    let source = &v["attribution"];
    let page = concert.pointer("/venue/data/uri").and_then(Value::as_str);
    Venue {
        uri: page.filter(|u| u.starts_with("spotify:venue:")).and_then(Uri::from_api),
        name: text(&v["name"]),
        city: text(&v["city"]),
        region: text(&v["region"]),
        country: text(&v["country"]),
        point: point["latitude"].as_f64().zip(point["longitude"].as_f64()),
        source: source["targetUrl"]
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .map(|u| (text(&source["title"]), u.into()))
            .filter(|(title, _)| !title.is_empty()),
        area: place(&v["metroAreaLocation"]),
    }
}

fn concept(v: &Value) -> Option<Concept> {
    let data = &v["data"];
    let uri = data["uri"].as_str().filter(|u| u.starts_with("spotify:concept:")).and_then(Uri::from_api)?;
    let name = text(&data["name"]);
    (!name.is_empty()).then(|| Concept { uri, name, weight: v["weight"].as_f64().unwrap_or_default() })
}

fn performer(entry: &Value) -> Option<Performer> {
    let data = &entry["data"];
    if data["__typename"] != "Artist" {
        return None;
    }
    let sets = list(data, "/relatedContent/featuringV2/items").filter(|p| p["data"]["format"] == "artistsets");
    let releases = list(data, "/discography/popularReleasesAlbums/items").filter_map(parse_entity_card);
    Some(Performer {
        artist: artist_card(data)?,
        cards: sets.filter_map(parse_entity_card).chain(releases).collect(),
        concerts: parse_u64_loose(&data["goods"]["concerts"]["totalCount"]).unwrap_or_default(),
        near: list(data, "/localConcerts/items")
            .filter_map(|c| {
                let subtitle = text(&c["data"]["location"]["city"]);
                Some(EntityCard { subtitle, ..concert_card(&c["data"])? })
            })
            .collect(),
    })
}

pub fn parse_concert(answer: &Value) -> Result<ConcertDetails, ApiError> {
    let v = &answer["data"]["concert"];
    let missing = || ApiError::HttpStatus { status: 404, message: "no such concert".into() };
    if v["__typename"] != "ConcertV2" {
        return Err(missing());
    }
    let uri = concert_uri(&v["uri"]).ok_or_else(missing)?;
    let mut concepts: Vec<_> = list(v, "/concepts/items").filter_map(concept).collect();
    concepts.sort_by(|a, b| a.weight.total_cmp(&b.weight));
    let first = list(v, "/artists/items").map(|a| &a["data"]).find(|a| a["__typename"] == "Artist");
    let first = first.unwrap_or(&Value::Null);
    let venue = venue(v);
    let near = text(answer.pointer("/data/me/profile/location/name").unwrap_or(&Value::Null));
    Ok(ConcertDetails {
        uri,
        title: text(&v["title"]),
        when: when(&v["startDateIsoString"]).unwrap_or_default(),
        doors: when(&v["doorsOpenTimeIsoString"]),
        cancelled: v["status"] == "CANCELLED",
        saved: v["saved"] == true,
        saves: parse_u64_loose(&v["roundedSaves"]).filter(|n| *n > 0),
        age: text(&v["ageRestriction"]),
        near: if near.is_empty() { venue.city.clone() } else { near },
        venue,
        concepts,
        offers: list(v, "/offers/items").filter_map(offer).collect(),
        setlist: parse_entity_card(&v["setlistPlaylist"]),
        lineup: list(v, "/artists/items").filter_map(performer).collect(),
        similar: list(v, "/relatedConcerts/items").filter_map(|c| concert_card(&c["data"])).collect(),
        wide: parse_images(&first["headerImage"]["data"]),
        color: color(&first["visualIdentity"]["wideFullBleedImage"]["extractedColorSet"]),
    })
}

pub fn parse_places(answer: &Value) -> Places {
    Places { home: parse_home(answer), asked: list(answer, "/data/concertLocations/items").find_map(place) }
}

/// The place of the account, if it has one.
pub fn parse_home(answer: &Value) -> Option<Place> {
    answer.pointer("/data/me/profile/location").and_then(place)
}

pub fn parse_found_places(answer: &Value) -> Vec<Place> {
    list(answer, "/data/concertLocations/items").filter_map(place).collect()
}

pub fn parse_count(answer: &Value) -> Result<u64, ApiError> {
    let count = answer.pointer("/data/concerts/concerts/totalCount").and_then(parse_u64_loose);
    count.ok_or_else(|| ApiError::Decode("no number of events".into()))
}

/// All concerts of an artist, without the place of the account, which another answer has.
pub fn parse_tour(answer: &Value) -> Result<Tour, ApiError> {
    if answer.pointer("/data/artistUnion/uri").is_none() {
        return Err(ApiError::HttpStatus { status: 404, message: "no such artist".into() });
    }
    let read = |part: &str| {
        let node = answer.pointer(part).filter(|node| node.get("concerts").is_some())?;
        Some(list(node, "/concerts/items").filter_map(|row| concert(&row["data"])).collect::<Vec<_>>())
    };
    let near = read("/data/nearby");
    let mut others = read("/data/concerts");
    if let (Some(near), Some(others)) = (&near, &mut others) {
        others.retain(|c| !near.iter().any(|n| n.uri == c.uri));
    }
    Ok(Tour { place: None, near, others })
}

pub fn parse_genres(answer: &Value) -> Vec<Concept> {
    list(answer, "/data/concertConcepts/items").filter_map(concept).collect()
}

fn artist_card(data: &Value) -> Option<EntityCard> {
    Some(EntityCard {
        kind: UriKind::Artist,
        uri: data["uri"].as_str().and_then(Uri::from_api).filter(|u| u.kind() == UriKind::Artist)?,
        title: text(&data["profile"]["name"]),
        images: parse_images(&data["visuals"]["avatarImage"]),
        ..Default::default()
    })
}

/// Several concerts of an artist in one card, named like the first of them.
fn group(v: &Value) -> Option<EntityCard> {
    let data = || list(v, "/concerts").map(|c| &c["data"]);
    let concerts: Vec<_> = data().filter_map(concert_card).collect();
    let (first, card) = (data().find(|c| concert_card(c).is_some())?, concerts.first()?.clone());
    let artist = list(first, "/artists/items").find_map(|a| artist_card(&a["data"])).unwrap_or_default();
    let group = EventGroup { artist, city: text(&first["location"]["city"]), concerts };
    Some(EntityCard { subtitle: "".into(), event: Some(Box::new(EventCard::Group(group))), ..card })
}

/// A venue is known by who plays there.
fn venue_card(data: &Value) -> Option<EntityCard> {
    let uri = data["uri"].as_str().filter(|u| u.starts_with("spotify:venue:")).and_then(Uri::from_api)?;
    let artists = &data["marketing"]["imageMetadata"]["artists"];
    let names: Vec<_> = list(artists, "/items")
        .map(|a| &a["data"])
        .filter(|a| a["uri"].is_string())
        .filter_map(|a| a["profile"]["name"].as_str())
        .collect();
    let more = data["marketing"]["imageMetadata"]["hasMoreArtists"] == true;
    let cover = &data["marketing"]["coverImage"];
    Some(EntityCard {
        kind: uri.kind(),
        uri,
        title: text(&data["name"]),
        subtitle: names.join(", ").into(),
        images: match cover.as_str().filter(|u| u.starts_with("https://")) {
            Some(url) => ImageSet::from_vec(vec![Image::new(url, None, None)]),
            None => parse_images(cover),
        },
        event: Some(Box::new(EventCard::Venue { more })),
        ..Default::default()
    })
}

fn feed_card(v: &Value) -> Option<EntityCard> {
    match v["__typename"].as_str()? {
        "ConcertV2ResponseWrapper" => concert_card(&v["data"]),
        "ConcertGroup" => group(v),
        "VenueResponseWrapper" => venue_card(&v["data"]),
        "PlaylistResponseWrapper" => parse_entity_card(v),
        _ => None,
    }
}

fn section(v: &Value) -> Option<FeedSection> {
    let cards: Vec<_> = list(v, "/concerts").filter_map(feed_card).collect();
    (!cards.is_empty()).then(|| FeedSection { key: text(&v["key"]), about: text(&v["description"]), cards })
}

/// The part with the days was read from the module only: no recording has one.
pub fn parse_feed(answer: &Value) -> Result<Feed, ApiError> {
    let feed = &answer["data"]["liveEventsFeed"];
    if !feed["sections"].is_array() {
        return Err(ApiError::Decode("no sections in the feed of events".into()));
    }
    let mut out = Feed::default();
    for v in list(feed, "/sections") {
        match v["__typename"].as_str() {
            Some("ConcertCarousel") => out.sections.extend(section(v)),
            Some("AllEvents") => {
                let days = list(v, "/sections").filter_map(section).collect();
                let next = v["paginationKey"].as_str().filter(|k| !k.is_empty()).map(Into::into);
                out.extend(Feed { days, next, ..Default::default() });
            }
            _ => {}
        }
    }
    Ok(out)
}

/// What someone does not want to see events of.
pub enum NotInterested<'a> {
    Event(&'a Uri),
    Artist(&'a Uri),
}

impl SpotifyClient {
    pub async fn concert(&self, uri: &Uri) -> Result<ConcertDetails, ApiError> {
        let answer = self.graphql(CONCERT, json!({ "uri": uri.as_str(), "authenticated": true })).await?;
        parse_concert(&answer)
    }

    /// The place of the account, and that with the GeoNames number `id`.
    pub async fn concert_places(&self, id: Option<&str>) -> Result<Places, ApiError> {
        self.graphql(PLACES, json!({ "geonameId": id, "isAnonymous": false })).await.map(|a| parse_places(&a))
    }

    /// The genres of events around a place. `genre` is the one that is chosen.
    pub async fn concert_genres(&self, geohash: &str, genre: Option<&Uri>) -> Result<Vec<Concept>, ApiError> {
        let vars = json!({ "geohash": geohash, "conceptUri": genre.map(Uri::as_str) });
        self.graphql(GENRES, vars).await.map(|a| parse_genres(&a))
    }

    pub async fn concert_feed(&self, f: &FeedFilter, page: Option<&str>) -> Result<Feed, ApiError> {
        let some = |t: &Arc<str>| (!t.is_empty()).then(|| t.to_string());
        let genres: Vec<_> = f.genres.iter().map(Uri::as_str).collect();
        let vars = json!({
            "geoHash": f.place.as_ref().and_then(|(_, hash)| some(hash)),
            "geonameId": f.place.as_ref().and_then(|(id, _)| some(id)),
            "dateRange": f.days.as_ref().map(|(from, to)| json!({ "from": **from, "to": **to })),
            "conceptUris": (!genres.is_empty()).then_some(genres),
            "radiusInKm": f.radius,
            "paginationKey": page,
        });
        parse_feed(&self.graphql(FEED, vars).await?)
    }

    /// How many events `filter` leaves.
    pub async fn concert_count(&self, f: &FeedFilter) -> Result<u64, ApiError> {
        let genres: Vec<_> = f.genres.iter().map(Uri::as_str).collect();
        let vars = json!({
            "geonameId": f.place.as_ref().map(|(id, _)| &**id),
            "radiusInKm": f.radius,
            "dateRange": f.days.as_ref().map(|(from, to)| json!({ "from": **from, "to": **to })),
            "conceptUris": (!genres.is_empty()).then_some(genres),
        });
        parse_count(&self.graphql(COUNT, vars).await?)
    }

    pub async fn user_place(&self) -> Result<Option<Place>, ApiError> {
        self.graphql(HOME, json!({})).await.map(|a| parse_home(&a))
    }

    pub async fn find_places(&self, text: &str) -> Result<Vec<Place>, ApiError> {
        self.graphql(FIND, json!({ "query": text })).await.map(|a| parse_found_places(&a))
    }

    /// Makes `id` the place of the account, or takes the place away.
    pub async fn save_place(&self, id: Option<&str>) -> Result<(), ApiError> {
        let (answer, name) = match id {
            Some(id) => (self.graphql(MOVE, json!({ "geonameId": id })).await?, "storeUserLocation"),
            None => (self.graphql(LEAVE, json!({})).await?, "deleteUserLocation"),
        };
        if answer["data"][name]["success"] == true {
            Ok(())
        } else {
            Err(ApiError::Decode("the place was not taken".into()))
        }
    }

    /// All concerts of an artist, those near the account apart from the others.
    pub async fn artist_concerts(&self, artist: &Uri) -> Result<Tour, ApiError> {
        let place = parse_home(&self.graphql(TOUR_PLACE, json!({})).await?);
        let geohash = place.as_ref().map(|at| &*at.geohash).filter(|hash| !hash.is_empty());
        let vars = json!({ "artistUri": artist.as_str(), "geoHash": geohash, "includeNearby": true });
        Ok(Tour { place, ..parse_tour(&self.graphql(TOUR, vars).await?)? })
    }

    pub async fn save_concert(&self, uri: &Uri, to: bool) -> Result<(), ApiError> {
        self.graphql(if to { SAVE } else { REMOVE }, json!({ "concertUri": uri.as_str() })).await.map(drop)
    }

    pub async fn concert_not_interested(&self, what: NotInterested<'_>, to: bool) -> Result<(), ApiError> {
        let vars = match what {
            NotInterested::Event(uri) => json!({ "concertUri": uri.as_str(), "artistUri": null }),
            NotInterested::Artist(uri) => json!({ "concertUri": null, "artistUri": uri.as_str() }),
        };
        let (op, field, kind) = if to {
            (NOT_INTERESTED, "setConcertNotInterested", "SetConcertNotInterested")
        } else {
            (INTERESTED, "undoConcertNotInterested", "UndoConcertNotInterested")
        };
        let answer = self.graphql(op, vars).await?;
        if answer["data"][field]["__typename"] == kind {
            return Ok(());
        }
        Err(ApiError::GraphQl { operation: op.name.into(), messages: vec!["refused".into()] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_needs_an_amount_and_a_currency() {
        assert_eq!(price(25., "EUR"), Some(Price { amount: 25., currency: "EUR".into() }));
        assert_eq!(
            (price(0., "EUR"), price(5., ""), price(5., "Euro"), price(f64::NAN, "EUR")),
            (None, None, None, None)
        );
    }

    #[test]
    fn the_hour_is_that_of_the_venue_and_the_offset_only_counts_against_now() {
        let at = when(&json!("2030-04-23T20:00+02:00")).unwrap();
        assert_eq!((&*at.date, &*at.time, at.unix), ("2030-04-23", "20:00", Some(1_903_197_600)));
        assert_eq!(when(&json!("2030-04-23T18:00Z")).unwrap().unix, at.unix);
        assert_eq!(when(&json!("2030-04-23T18:00:00Z")).unwrap().unix, at.unix);
        assert!(at.is_past(1_903_197_601) && !at.is_past(1_903_197_600));
        assert_eq!((when(&json!("soon")), when(&Value::Null)), (None, None));
    }
}
