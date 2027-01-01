//! Made up events. The id says what is special about one: `past`, `cancelled`, `sold`, `long`, `rtl`, `bare`. The feed
//! of the place `404` is empty, that of `500` fails.
use super::*;
use gravify_model::concerts::*;
use gravify_state::concerts::{Ask, Found};

/// A moment, with the seconds as if the venue were in Greenwich.
pub(super) fn when(date: &str, time: &str) -> When {
    let mut parts = date.split('-').map(|n| n.parse::<i64>().unwrap());
    let (year, month, day) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
    // Years start in March, so that the day that comes and goes is the last one.
    let (year, month) = if month < 3 { (year - 1, month + 9) } else { (year, month - 3) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 719_469;
    let minutes = time.split_once(':').map_or(0, |(h, m)| h.parse::<i64>().unwrap() * 60 + m.parse::<i64>().unwrap());
    When { date: date.into(), time: time.into(), unix: Some(days * 86_400 + minutes * 60) }
}

pub(super) fn event(seed: impl Hash, city: &str) -> EntityCard {
    let n = number(&seed, 1 << 32);
    let date = format!("2030-{:02}-{:02}", 1 + n % 12, 1 + n % 28);
    EntityCard {
        uri: Uri::parse(&format!("spotify:concert:{n}")).unwrap(),
        kind: UriKind::Other,
        round: false,
        subtitle: if city.is_empty() { format!("Room {}, Valley", n % 40).into() } else { city.into() },
        event: Some(Box::new(EventCard::One(when(&date, "20:00")))),
        ..card(UriKind::Artist, (n, "event"))
    }
}

fn events(seed: &str, city: &str, count: usize) -> Vec<EntityCard> {
    (0..count).map(|i| event((seed, i), city)).collect()
}

fn group(seed: &str, count: usize) -> EntityCard {
    let concerts: Vec<_> = (0..count)
        .map(|i| {
            let day = when(&format!("2030-04-{:02}", 3 + 2 * i), "20:00");
            EntityCard { event: Some(Box::new(EventCard::One(day))), ..event((seed, i), "") }
        })
        .collect();
    let artist = card(UriKind::Artist, seed);
    let group = EventGroup { artist: artist.clone(), city: "North Shore".into(), concerts };
    let first = group.concerts[0].clone();
    EntityCard { title: artist.title, subtitle: "".into(), event: Some(Box::new(EventCard::Group(group))), ..first }
}

fn venue(seed: usize) -> EntityCard {
    EntityCard {
        uri: Uri::from_api(&format!("spotify:venue:{seed}")).unwrap(),
        kind: UriKind::Other,
        round: false,
        title: format!("Room {seed}").into(),
        subtitle: NAMES[seed % NAMES.len()].into(),
        images: if seed % 3 == 2 { ImageSet::default() } else { images(&format!("venue {seed}"), false) },
        event: Some(Box::new(EventCard::Venue { more: seed.is_multiple_of(2) })),
        ..Default::default()
    }
}

/// Everything there is around the account, or by day once something is chosen.
fn feed(filter: &FeedFilter, page: usize) -> Feed {
    let place = filter.place.as_ref().map_or("", |(id, _)| &**id);
    if place == "404" {
        return Feed::default();
    }
    let section = |key: &str, about: &str, cards| FeedSection { key: key.into(), about: about.into(), cards };
    if filter.days.is_some() || !filter.genres.is_empty() || !matches!(place, "" | "100") {
        // The last day of a page goes on in the next one.
        let day = |i: usize| {
            let date = format!("2030-04-{:02}", 3 + 2 * page + i);
            let of = |c: EntityCard| EntityCard { event: Some(Box::new(EventCard::One(when(&date, "20:00")))), ..c };
            section(&date, "", events(&format!("{date} {page}"), "", 7 - 3 * i).into_iter().map(of).collect())
        };
        let next = (page < 2).then(|| (page + 1).to_string().into());
        return Feed { days: (0..3).map(day).collect(), next, ..Default::default() };
    }
    let mut mixed = events("for you", "", 9);
    mixed.insert(1, group("group", 4));
    mixed[3].title = TITLES[2].repeat(2).into();
    mixed[4].title = "أغنية الصباح في المدينة".into();
    let sections = vec![
        section("Just for you", "Based on what you play", mixed),
        section("popular-events", "", events("popular", "", 12)),
        section("venues", "", (0..8).map(venue).collect()),
        section("recently-viewed", "", events("viewed", "", 3)),
        section("all-events", "", events("all", "", 12)),
    ];
    Feed { sections, ..Default::default() }
}

fn place() -> Place {
    Place { id: "100".into(), name: "North Shore".into(), full: "North Shore, SE".into(), geohash: "u6s".into() }
}

/// Places for whatever was typed, none for a text that starts with `zz`.
fn found(text: &str) -> Vec<Place> {
    let names =
        ["Far Harbour", "Fairbank", "مدينة الشمال", "The Upper Reaches of the Long River Behind the Northern Hills"];
    let place = |(i, name): (usize, &&str)| Place {
        id: (200 + 100 * i).to_string().into(),
        name: (*name).into(),
        full: format!("{name}, NO").into(),
        geohash: "gc7".into(),
    };
    names.iter().enumerate().filter(|_| !text.starts_with("zz")).map(place).collect()
}

/// The artist `quiet` plays nowhere, `nowhere` has no lists at all.
fn tour(artist: &Uri) -> Tour {
    let concert = |city: &str, i: usize| gravify_state::music::Concert {
        uri: Uri::from_api(&format!("spotify:concert:{i}")).unwrap(),
        title: format!("Evening {}", i + 1).into(),
        city: city.into(),
        venue: format!("Room {}", i + 1).into(),
        date: format!("2030-05-{:02}", i + 1).into(),
        time: "20:00".into(),
    };
    let (near, others) = match artist.id() {
        "nowhere" => (None, None),
        "quiet" => (Some(Vec::new()), Some(Vec::new())),
        "far" => (Some(Vec::new()), Some((0..3).map(|i| concert("Valley", i)).collect())),
        _ => {
            let mut near: Vec<_> = (0..2).map(|i| concert("North Shore", i)).collect();
            near[1].title = TITLES[2].repeat(3).into();
            (Some(near), Some((2..14).map(|i| concert(NAMES[i % NAMES.len()], i)).collect()))
        }
    };
    Tour { place: Some(place()), near, others }
}

fn offer(provider: &str, sale: Sale, availability: Availability) -> TicketOffer {
    TicketOffer {
        url: "https://example.invalid/tickets".into(),
        provider: provider.into(),
        logo: images(provider, false),
        sale,
        availability,
        ..Default::default()
    }
}

fn offers(kind: &str) -> Vec<TicketOffer> {
    use Availability::*;
    match kind {
        "bare" => Vec::new(),
        "sold" => vec![offer("Ticket Hall", Sale::General, SoldOut), offer("Gate Nine", Sale::General, SoldOut)],
        "long" => vec![
            TicketOffer { logo: ImageSet::default(), ..offer(&TITLES[2].repeat(2), Sale::General, FewLeft) },
            TicketOffer { event_page: true, ..offer("Gate Nine", Sale::Other, Unknown) },
        ],
        _ => vec![
            TicketOffer {
                price: Some(Price { amount: 25., currency: "EUR".into() }),
                ..offer("Ticket Hall", Sale::General, Available)
            },
            TicketOffer { starts: Some(when("2030-03-01", "10:00")), ..offer("Gate Nine", Sale::General, Available) },
            TicketOffer { ends: Some(when("2030-02-01", "10:00")), ..offer("Early Door", Sale::Presale, Available) },
        ],
    }
}

fn performer(seed: &str, name: &str, cards_of: usize) -> Performer {
    let mut artist = card(UriKind::Artist, seed);
    artist.title = name.into();
    let mut list = cards(UriKind::Playlist, seed, 0, cards_of.min(1));
    list.extend(cards(UriKind::Album, seed, 0, cards_of.saturating_sub(1)));
    Performer { artist, cards: list, concerts: 7, near: events(seed, "Valley", 2) }
}

fn concert(uri: &Uri) -> ConcertDetails {
    let kind = uri.id();
    let (title, room) = match kind {
        "long" => (TITLES[2].repeat(2), "The Old Assembly Rooms Behind the Second Station of the Northern Line"),
        "rtl" => ("أغنية الصباح في المدينة".into(), "قاعة المدينة"),
        _ => ("The Lanterns".into(), "Harbour Hall"),
    };
    let bare = kind == "bare";
    let mut lineup = vec![performer("one", if kind == "long" { NAMES[4] } else { "The Lanterns" }, 9)];
    if !bare {
        lineup.push(performer("two", NAMES[1], 3));
    }
    ConcertDetails {
        uri: uri.clone(),
        title: title.into(),
        when: if kind == "past" { when("2020-04-23", "20:00") } else { when("2030-04-23", "20:00") },
        doors: (!bare).then(|| when("2030-04-23", "19:00")),
        cancelled: kind == "cancelled",
        saved: false,
        saves: (!bare).then_some(1_234),
        age: if bare { "" } else { "16+" }.into(),
        venue: Venue {
            name: room.into(),
            city: "North Shore".into(),
            country: "SE".into(),
            point: Some((59.5, 17.25)),
            area: (!bare).then(place),
            ..Default::default()
        },
        concepts: if bare {
            Vec::new()
        } else {
            concepts().into_iter().take(if kind == "long" { 21 } else { 3 }).collect()
        },
        offers: offers(kind),
        setlist: (kind == "past").then(|| card(UriKind::Playlist, "setlist")),
        lineup,
        similar: if bare { Vec::new() } else { events("similar", "", 8) },
        wide: if bare { ImageSet::default() } else { images("header", true) },
        color: color(uri.as_str()),
        near: "North Shore".into(),
    }
}

pub(super) fn concepts() -> Vec<Concept> {
    const GENRES: [&str; 21] = [
        "Rock",
        "Indie",
        "Pop",
        "Hip-Hop",
        "R&B",
        "Dance / Electronic",
        "Metal",
        "Jazz",
        "Folk & Acoustic",
        "Classical",
        "Latin",
        "Country",
        "Punk",
        "Soul",
        "Blues",
        "Reggae",
        "K-Pop",
        "Afro",
        "Ambient",
        "Funk & Disco",
        "Comedy",
    ];
    let concept = |(i, name): (usize, &str)| Concept {
        uri: Uri::parse(&format!("spotify:concept:{i}")).unwrap(),
        name: name.into(),
        weight: if i == 3 { 0.9 } else { 0. },
    };
    GENRES.into_iter().enumerate().map(concept).collect()
}

pub(super) fn answer(ask: &Ask) -> Found {
    match ask {
        Ask::Concert(uri) => Found::Concert(Box::new(concert(uri))),
        Ask::Places(id) => {
            let other =
                |id: &Arc<str>| Place { id: id.clone(), name: "Far Harbour".into(), geohash: "gc7".into(), ..place() };
            Found::Places(Box::new(Places { home: Some(place()), asked: id.as_ref().map(other) }))
        }
        Ask::Home => Found::Home(Some(place())),
        Ask::Find(text) => Found::List(found(text)),
        Ask::Count(filter) => Found::Count(u64::from(filter.radius.unwrap_or(100)) * 2),
        Ask::Tour(artist) => Found::Tour(Box::new(tour(artist))),
        Ask::Genres(..) => Found::Genres(concepts()),
        Ask::Feed(filter) => Found::Feed(Box::new(feed(filter, 0))),
        Ask::More(filter, page) => Found::Feed(Box::new(feed(filter, page.parse().unwrap()))),
    }
}
