//! Live events: what is asked, and what is read from answers with the shape of the recorded ones. All values are made up.
use async_trait::async_trait;
use gravify_api::concerts::{parse_concert, parse_feed, parse_genres, parse_places, NotInterested};
use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::concerts::{Availability, EventCard, FeedFilter, Price, Sale};
use gravify_model::{RgbColor, Uri};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// Answers everything with one body, or with the one under the name of the request, and keeps the questions.
struct Fake {
    reply: Value,
    asked: Mutex<Vec<(String, Value)>>,
}

impl Fake {
    fn new(reply: Value) -> (Arc<Self>, SpotifyClient) {
        let fake = Arc::new(Self { reply, asked: Mutex::default() });
        (fake.clone(), SpotifyClient::new(fake))
    }

    fn asked(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

#[async_trait]
impl Transport for Fake {
    async fn send(&self, r: TransportRequest) -> Result<TransportResponse, ApiError> {
        let name = r.operation.unwrap_or_default();
        let reply = self.reply.get(&name).unwrap_or(&self.reply);
        self.asked.lock().unwrap().push((name, r.variables.unwrap_or_default()));
        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: vec![],
            body: serde_json::to_vec(reply).unwrap(),
        })
    }
}

fn picture(url: &str) -> Value {
    json!({ "sources": [{ "url": url, "width": 640, "height": 640 }] })
}

fn band(id: &str, name: &str) -> Value {
    json!({ "__typename": "ArtistResponseWrapper", "_uri": format!("spotify:artist:{id}"), "data": {
        "__typename": "Artist", "uri": format!("spotify:artist:{id}"), "profile": { "name": name },
        "visuals": { "avatarImage": picture("https://example.invalid/portrait") }
    }})
}

fn event(id: &str, title: &str, start: &str) -> Value {
    json!({ "__typename": "ConcertV2", "uri": format!("spotify:concert:{id}"), "title": title,
        "startDateIsoString": start, "location": { "name": "Hall", "city": "Valley" },
        "artists": { "items": [band("other", "Other Band")] } })
}

fn concert() -> Value {
    let mut singer = band("singer", "Singer");
    let extra = json!({
        "headerImage": { "data": { "__typename": "ImageV2", "sources": [
            { "url": "https://example.invalid/wide", "maxWidth": 2660, "maxHeight": 1140 }] } },
        "visualIdentity": { "wideFullBleedImage": { "extractedColorSet": {
            "higherContrast": { "backgroundBase": { "alpha": 255, "red": 16, "green": 32, "blue": 48 } } } } },
        "goods": { "concerts": { "totalCount": 6 } },
        "localConcerts": { "items": [{ "data": event("near", "Close by", "2030-04-29T19:30Z") }] },
        "discography": { "popularReleasesAlbums": { "items": [
            { "uri": "spotify:album:record", "name": "Record", "coverArt": picture("https://example.invalid/cover"),
              "artists": { "items": [{ "uri": "spotify:artist:singer", "profile": { "name": "Singer" } }] } }] } },
        "relatedContent": { "featuringV2": { "items": [
            { "__typename": "PlaylistResponseWrapper", "data": { "__typename": "Playlist", "format": "artistsets",
              "uri": "spotify:playlist:set", "name": "Set of Singer", "description": "",
              "images": { "items": [picture("https://example.invalid/set")] },
              "ownerV2": { "data": { "__typename": "User", "name": "Someone" } } } },
            { "__typename": "PlaylistResponseWrapper", "data": { "__typename": "Playlist", "format": "editorial",
              "uri": "spotify:playlist:other", "name": "Other", "images": { "items": [] } } }] } }
    });
    singer["data"].as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    json!({ "data": {
        "me": { "profile": { "location": { "name": "North Shore" } } },
        "concert": {
            "__typename": "ConcertV2", "uri": "spotify:concert:evening", "title": "Evening",
            "startDateIsoString": "2030-04-23T20:00+02:00", "doorsOpenTimeIsoString": "2030-04-23T18:30+02:00",
            "status": "UNKNOWN", "saved": true, "roundedSaves": 1200, "ageRestriction": "18+", "festival": false,
            "setlistPlaylist": null, "campaignRoutingCards": [],
            "concepts": { "items": [
                { "data": { "name": "Rock", "uri": "spotify:concept:rock" }, "weight": 0.9 },
                { "data": { "name": "Folk", "uri": "spotify:concept:folk" }, "weight": 0.1 }] },
            "location": { "name": "Hall", "city": "Valley", "region": null, "country": "NO",
                "coordinates": { "latitude": 60.5, "longitude": 5.25 },
                "attribution": { "title": "Some Maps", "targetUrl": "https://example.invalid/map" },
                "metroAreaLocation": { "fullName": "Valley, Norway", "geonameId": "123" } },
            "venue": { "data": { "uri": "spotify:venue:hall" } },
            "offers": { "items": [
                { "accessCode": "", "availability": "AVAILABLE", "currency": "EUR", "firstParty": false,
                  "dates": { "startDateIsoString": "2029-04-23T10:00:00Z", "endDateIsoString": "2030-04-23T18:00:00Z" },
                  "hasPromoCodes": false, "minPrice": "25", "maxPrice": "50", "providerName": "Tickets",
                  "providerImageUrl": "https://example.invalid/logo", "saleType": "on-sale",
                  "url": "https://example.invalid/tickets", "urlType": "TICKET_PAGE" },
                { "availability": "SOLD_OUT", "dates": {}, "providerName": "No address", "saleType": "presale",
                  "url": "file:///C:/", "urlType": "TICKET_PAGE" }] },
            "artists": { "items": [singer, { "__typename": "ArtistResponseWrapper", "data": { "__typename": "NotFound" } }] },
            "relatedConcerts": { "totalCount": 1, "items": [{ "data": event("later", "Later", "2030-05-01T20:00Z") }] }
        }
    }})
}

#[test]
fn a_concert_is_read_with_everything_the_page_shows() {
    let c = parse_concert(&concert()).unwrap();
    assert_eq!((c.uri.as_str(), &*c.title, c.saved, c.saves), ("spotify:concert:evening", "Evening", true, Some(1200)));
    assert_eq!((&*c.when.date, &*c.when.time, &*c.doors.unwrap().time), ("2030-04-23", "20:00", "18:30"));
    assert_eq!((&*c.venue.full(), &*c.venue.address()), ("Hall, Valley, NO", "Valley, NO"));
    assert_eq!(c.venue.area.unwrap().label(), "Valley, Norway");
    assert_eq!(c.venue.uri, Uri::from_api("spotify:venue:hall"));
    assert_eq!(c.venue.source, Some(("Some Maps".into(), "https://example.invalid/map".into())));
    assert_eq!(c.concepts.iter().map(|g| &*g.name).collect::<Vec<_>>(), ["Folk", "Rock"], "the lowest weight first");
    assert_eq!(c.color, Some(RgbColor::new(16, 32, 48)));
    assert_eq!(c.wide.largest(), Some("https://example.invalid/wide"));
    assert_eq!((&*c.near, &*c.age, c.cancelled, c.setlist), ("North Shore", "18+", false, None));

    assert_eq!(c.offers.len(), 1, "an address that is not of the web is no offer");
    let offer = &c.offers[0];
    assert_eq!((&*offer.provider, &offer.price), ("Tickets", &Some(Price { amount: 25., currency: "EUR".into() })));
    assert_eq!((offer.availability, offer.sale, offer.event_page), (Availability::Available, Sale::General, false));

    assert_eq!(c.lineup.len(), 1, "an artist that is gone has no shelf");
    let singer = &c.lineup[0];
    assert_eq!((singer.artist.uri.clone(), singer.concerts), (Uri::artist("singer"), 6));
    assert_eq!(singer.cards.iter().map(|c| &*c.title).collect::<Vec<_>>(), ["Set of Singer", "Record"]);
    assert_eq!((&*singer.near[0].subtitle, &*singer.near[0].when().unwrap().date), ("Valley", "2030-04-29"));
    assert_eq!((&*c.similar[0].title, c.similar[0].images.is_empty()), ("Later", false));
}

#[test]
fn a_concert_that_is_gone_is_a_failure() {
    assert!(parse_concert(&json!({ "data": { "concert": { "__typename": "NotFound" } } })).is_err());
    assert!(parse_concert(&json!({ "data": { "concert": null } })).is_err());
}

#[tokio::test]
async fn a_concert_is_asked_for_saved_and_waved_away() {
    let uri = Uri::parse("spotify:concert:evening").unwrap();
    let (fake, client) = Fake::new(concert());
    client.concert(&uri).await.unwrap();
    assert_eq!(fake.asked(), [("concert".into(), json!({ "uri": "spotify:concert:evening", "authenticated": true }))]);

    let (fake, client) = Fake::new(json!({ "data": { "anything": { "__typename": "Whatever" } } }));
    client.save_concert(&uri, true).await.unwrap();
    client.save_concert(&uri, false).await.unwrap();
    let vars = json!({ "concertUri": "spotify:concert:evening" });
    assert_eq!(fake.asked(), [("addConcertToLibrary".into(), vars.clone()), ("removeConcertFromLibrary".into(), vars)]);
    assert!(client.concert_not_interested(NotInterested::Event(&uri), true).await.is_err(), "another kind of answer");

    for refusal in [json!({ "data": null }), json!({ "data": { "x": {} }, "errors": [{ "message": "no" }] })] {
        assert!(Fake::new(refusal).1.save_concert(&uri, true).await.is_err());
    }

    let done = json!({ "data": { "setConcertNotInterested": { "__typename": "SetConcertNotInterested" } } });
    let (fake, client) = Fake::new(done);
    client.concert_not_interested(NotInterested::Event(&uri), true).await.unwrap();
    client.concert_not_interested(NotInterested::Artist(&Uri::artist("singer")), true).await.unwrap();
    assert_eq!(
        fake.asked(),
        [
            ("concertNotInterestedSet".into(), json!({ "concertUri": "spotify:concert:evening", "artistUri": null })),
            ("concertNotInterestedSet".into(), json!({ "concertUri": null, "artistUri": "spotify:artist:singer" })),
        ]
    );
    let undone = json!({ "data": { "undoConcertNotInterested": { "__typename": "UndoConcertNotInterested" } } });
    let (fake, client) = Fake::new(undone);
    client.concert_not_interested(NotInterested::Event(&uri), false).await.unwrap();
    assert_eq!(fake.asked()[0].0, "concertNotInterestedUndo");
}

fn wrapped(event: Value) -> Value {
    json!({ "__typename": "ConcertV2ResponseWrapper", "_uri": event["uri"], "data": event })
}

fn venue(more: bool, cover: Value) -> Value {
    json!({ "__typename": "VenueResponseWrapper", "data": { "__typename": "Venue", "uri": "spotify:venue:hall",
        "name": "Hall", "marketing": { "coverImage": cover, "imageMetadata": { "hasMoreArtists": more,
            "artists": { "items": [band("one", "One"), band("two", "Two"), { "data": { "__typename": "NotFound" } }] } } } } })
}

fn carousel(key: &str, cards: &[Value]) -> Value {
    json!({ "__typename": "ConcertCarousel", "key": key, "ubiIdentifier": "any", "description": "For you", "isBeta": false,
        "uri": "spotify:concert-gallery:any", "concerts": cards })
}

fn feed(sections: &[Value]) -> Value {
    json!({ "data": { "liveEventsFeed": { "__typename": "LiveEventsFeed", "sections": sections } } })
}

#[test]
fn a_feed_has_concerts_groups_and_venues() {
    let group = json!({ "__typename": "ConcertGroup", "concerts": [
        { "data": event("a", "First night", "2030-04-23T20:00Z") },
        { "data": event("b", "Second night", "2030-04-24T20:00Z") }] });
    let cards = [
        wrapped(event("one", "Evening", "2030-04-23T20:00Z")),
        group,
        venue(true, json!("https://example.invalid/hall")),
        json!({ "__typename": "SomethingNew", "data": {} }),
    ];
    let feed = parse_feed(&feed(&[carousel("Just for you", &cards), carousel("Empty", &[])])).unwrap();
    assert_eq!(feed.sections.len(), 1, "a section without cards is left out");
    assert!(feed.days.is_empty() && feed.next.is_none());
    let section = &feed.sections[0];
    assert_eq!((&*section.key, &*section.about, section.cards.len()), ("Just for you", "For you", 3));

    let [one, group, venue] = &section.cards[..] else { panic!() };
    assert_eq!((&*one.title, &*one.subtitle, &*one.when().unwrap().date), ("Evening", "Hall, Valley", "2030-04-23"));
    let Some(EventCard::Group(inside)) = group.event.as_deref() else { panic!("{group:?}") };
    assert_eq!((group.uri.as_str(), &*group.title), ("spotify:concert:a", "First night"));
    assert_eq!((&*inside.artist.title, &*inside.city, inside.concerts.len()), ("Other Band", "Valley", 2));
    assert_eq!((&*venue.title, &*venue.subtitle), ("Hall", "One, Two"));
    assert_eq!(venue.event.as_deref(), Some(&EventCard::Venue { more: true }));
    assert_eq!(venue.images.largest(), Some("https://example.invalid/hall"));
}

#[test]
fn a_venue_can_be_without_a_picture() {
    let feed = parse_feed(&feed(&[carousel("venues", &[venue(false, Value::Null)])])).unwrap();
    assert!(feed.sections[0].cards[0].images.is_empty());
}

/// No answer with days was recorded. The names are those the client reads.
#[test]
fn days_of_a_feed_go_on_with_a_key() {
    let day =
        |key: &str, id: &str| json!({ "key": key, "concerts": [wrapped(event(id, "Evening", "2030-04-23T20:00Z"))] });
    let all = |next: &str| {
        json!({ "__typename": "AllEvents", "paginationKey": next,
            "sections": [day("2030-04-23", "a"), day("2030-04-24", "b"), { "key": "2030-04-25", "concerts": [] }] })
    };
    let first = parse_feed(&feed(&[all("next")])).unwrap();
    assert_eq!(first.days.iter().map(|d| &*d.key).collect::<Vec<_>>(), ["2030-04-23", "2030-04-24"]);
    assert_eq!((first.next.as_deref(), first.sections.len()), (Some("next"), 0));
    assert_eq!(parse_feed(&feed(&[all("")])).unwrap().next, None);
}

#[test]
fn a_feed_without_sections_is_a_failure_and_an_empty_one_is_not() {
    assert!(parse_feed(&json!({ "data": { "liveEventsFeed": { "__typename": "GenericError" } } })).is_err());
    assert!(parse_feed(&feed(&[])).unwrap().sections.is_empty());
}

#[test]
fn places_and_genres_are_read() {
    let answer = json!({ "data": {
        "concertLocations": { "items": [{ "geoHash": "u6s", "geonameId": "100", "name": "North Shore" }] },
        "me": { "profile": { "location": { "geoHash": "u4x", "geonameId": "123", "name": "Valley" } } } } });
    let places = parse_places(&answer);
    let (home, asked) = (places.home.unwrap(), places.asked.unwrap());
    assert_eq!((&*home.id, &*home.name, &*home.geohash), ("123", "Valley", "u4x"));
    assert_eq!((&*asked.id, asked.label()), ("100", "North Shore"));
    let nowhere = parse_places(
        &json!({ "data": { "concertLocations": { "items": [] }, "me": { "profile": { "location": null } } } }),
    );
    assert_eq!((nowhere.home, nowhere.asked), (None, None));

    let genres = parse_genres(&json!({ "data": { "concertConcepts": { "items": [
        { "data": { "name": "Rock", "uri": "spotify:concept:rock" }, "weight": 0.5 }, { "data": { "__typename": "NotFound" } }] } } }));
    assert_eq!(genres.iter().map(|g| (&*g.name, g.weight)).collect::<Vec<_>>(), [("Rock", 0.5)]);
}

#[tokio::test]
async fn the_feed_is_asked_for_like_the_official_client_does() {
    let (fake, client) = Fake::new(feed(&[]));
    let place = Some(("100".into(), "u6s".into()));
    client.concert_feed(&FeedFilter { place: place.clone(), ..Default::default() }, None).await.unwrap();
    let all = FeedFilter {
        place,
        days: Some(("2030-04-23".into(), "2030-04-25".into())),
        genres: vec![Uri::from_api("spotify:concept:rock").unwrap()],
        radius: Some(25),
    };
    client.concert_feed(&all, Some("next")).await.unwrap();
    assert_eq!(
        fake.asked(),
        [
            (
                "concertFeed".into(),
                json!({ "geoHash": "u6s", "geonameId": "100", "dateRange": null, "conceptUris": null, "radiusInKm": null,
                    "paginationKey": null })
            ),
            (
                "concertFeed".into(),
                json!({ "geoHash": "u6s", "geonameId": "100", "dateRange": { "from": "2030-04-23", "to": "2030-04-25" },
                    "conceptUris": ["spotify:concept:rock"], "radiusInKm": 25, "paginationKey": "next" })
            ),
        ]
    );
    client.concert_places(None).await.unwrap();
    client.concert_places(Some("100")).await.unwrap();
    client.concert_genres("u6s", None).await.unwrap();
    assert_eq!(
        fake.asked(),
        [
            ("concertLocationDetails".into(), json!({ "geonameId": null, "isAnonymous": false })),
            ("concertLocationDetails".into(), json!({ "geonameId": "100", "isAnonymous": false })),
            ("concertConcepts".into(), json!({ "geohash": "u6s", "conceptUri": null })),
        ]
    );
}

#[tokio::test]
async fn a_place_is_looked_up_counted_and_saved() {
    let found = json!({ "data": { "concertLocations": { "items": [
        { "geoHash": "u6s", "geonameId": "100", "name": "North Shore", "country": "NO", "fullName": "North Shore, NO" },
        { "geoHash": "u6s", "geonameId": null, "name": "Nowhere", "country": "NO", "fullName": "Nowhere, NO" }] } } });
    let (fake, client) = Fake::new(found);
    let places = client.find_places("nor").await.unwrap();
    assert_eq!(places.iter().map(|p| (&*p.id, p.label())).collect::<Vec<_>>(), [("100", "North Shore, NO")]);
    assert_eq!(fake.asked(), [("searchConcertLocations".into(), json!({ "query": "nor" }))]);

    let home = json!({ "data": { "me": { "profile": { "location": { "geoHash": "u4x", "geonameId": "123", "name": "Valley" } } } } });
    let (fake, client) = Fake::new(home);
    assert_eq!(&*client.user_place().await.unwrap().unwrap().name, "Valley");
    assert_eq!(fake.asked(), [("userLocation".into(), json!({}))]);

    let (fake, client) = Fake::new(json!({ "data": { "concerts": { "concerts": { "totalCount": 42 } } } }));
    let filter = FeedFilter { place: Some(("100".into(), "u6s".into())), radius: Some(25), ..Default::default() };
    assert_eq!(client.concert_count(&filter).await.unwrap(), 42);
    let vars = json!({ "geonameId": "100", "radiusInKm": 25, "dateRange": null, "conceptUris": null });
    assert_eq!(fake.asked(), [("concertCount".into(), vars)]);
    assert!(Fake::new(json!({ "data": {} })).1.concert_count(&filter).await.is_err());

    let (fake, client) = Fake::new(json!({ "data": { "storeUserLocation": { "success": true } } }));
    client.save_place(Some("100")).await.unwrap();
    assert!(client.save_place(None).await.is_err(), "that answers another change");
    assert_eq!(
        fake.asked(),
        [("saveLocation".into(), json!({ "geonameId": "100" })), ("deleteLocation".into(), json!({}))]
    );
    let (_, client) = Fake::new(json!({ "data": { "deleteUserLocation": { "success": true } } }));
    client.save_place(None).await.unwrap();
    let (_, client) = Fake::new(json!({ "data": { "storeUserLocation": { "success": false } } }));
    assert!(client.save_place(Some("100")).await.is_err());
}

#[tokio::test]
async fn the_concerts_of_an_artist_are_near_or_elsewhere() {
    let row = |id: u32, city: &str| {
        json!({ "data": { "uri": format!("spotify:concert:{id}"), "title": format!("Evening {id}"),
            "startDateIsoString": "2030-05-01T20:00+02:00", "location": { "city": city, "name": "Hall" } } })
    };
    let near = json!({ "locationName": "Valley", "concerts": { "items": [row(1, "Valley")] } });
    let all = json!({ "concerts": { "items": [row(1, "Valley"), row(2, "Far"), { "data": {} }] } });
    let answer = json!({ "data": { "artistUnion": { "uri": "spotify:artist:a" }, "nearby": near, "concerts": all,
        "me": { "profile": { "location": { "geoHash": "u4x", "geonameId": "123", "name": "Valley" } } } } });
    let (fake, client) = Fake::new(answer);
    let tour = client.artist_concerts(&Uri::parse("spotify:artist:a").unwrap()).await.unwrap();
    let cities = |list: &Option<Vec<_>>| -> Vec<String> {
        list.as_ref().unwrap().iter().map(|c: &gravify_model::music::Concert| c.city.to_string()).collect()
    };
    assert_eq!((cities(&tour.near), cities(&tour.others)), (vec!["Valley".into()], vec!["Far".to_owned()]));
    assert_eq!(&*tour.near.unwrap()[0].time, "20:00");
    let vars = json!({ "artistUri": "spotify:artist:a", "geoHash": "u4x", "includeNearby": true });
    assert_eq!(fake.asked(), [("ArtistConcertsPageLocation".into(), json!({})), ("ArtistConcerts".into(), vars)]);

    let bare = json!({ "data": { "artistUnion": { "uri": "spotify:artist:a" }, "nearby": null, "concerts": {} } });
    let nowhere = json!({ "data": { "me": { "profile": {} } } });
    let bare = json!({ "ArtistConcerts": bare, "ArtistConcertsPageLocation": nowhere });
    let tour = Fake::new(bare).1.artist_concerts(&Uri::parse("spotify:artist:a").unwrap()).await.unwrap();
    assert!(tour.near.is_none() && tour.others.is_none() && tour.place.is_none());
    let none = Fake::new(json!({ "data": { "artistUnion": {} } })).1;
    assert!(none.artist_concerts(&Uri::parse("spotify:artist:a").unwrap()).await.is_err());
}
