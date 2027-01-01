//! Live events: one concert, the feed around a place, and the place itself. See docs/spec/concerts.md.

use crate::{EntityCard, ImageSet, RgbColor, Uri};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

type Text = Arc<str>;

/// A moment as it reads at the venue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct When {
    /// `2030-04-23`
    pub date: Text,
    /// `14:00`, or empty.
    pub time: Text,
    /// Seconds since 1970, to compare it with now.
    pub unix: Option<i64>,
}

impl When {
    /// Over, or already on sale. An unknown moment is neither.
    pub fn is_past(&self, now: i64) -> bool {
        self.unix.is_some_and(|at| now > at)
    }
}

/// What a card about live events stands for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventCard {
    One(When),
    /// Several concerts of one artist. The card has the address of the first.
    Group(EventGroup),
    /// Its second line is who plays there. `more` do not fit in it.
    Venue {
        more: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventGroup {
    pub artist: EntityCard,
    pub city: Text,
    /// Their second line is venue and city.
    pub concerts: Vec<EntityCard>,
}

/// A place the feed can be about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    /// GeoNames number.
    pub id: Text,
    pub name: Text,
    /// With region and country, where the answer has it.
    pub full: Text,
    pub geohash: Text,
}

impl Place {
    pub fn label(&self) -> &str {
        if self.full.is_empty() {
            &self.name
        } else {
            &self.full
        }
    }
}

/// A genre events are sorted into.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Concept {
    pub uri: Uri,
    pub name: Text,
    /// How much the account likes it. 0 when it does not say.
    pub weight: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Unknown,
    Available,
    FewLeft,
    SoldOut,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sale {
    #[default]
    Other,
    General,
    Presale,
}

/// An amount of money. How it is written is a matter of the language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Price {
    pub amount: f64,
    /// `EUR`
    pub currency: Text,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TicketOffer {
    pub url: Text,
    pub provider: Text,
    pub logo: ImageSet,
    pub availability: Availability,
    pub sale: Sale,
    /// The address shows the event, it does not sell tickets.
    pub event_page: bool,
    pub starts: Option<When>,
    pub ends: Option<When>,
    /// Of the cheapest one.
    pub price: Option<Price>,
}

/// Where a concert takes place. Fields the answer does not have are empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Venue {
    pub uri: Option<Uri>,
    pub name: Text,
    pub city: Text,
    pub region: Text,
    pub country: Text,
    /// Latitude and longitude.
    pub point: Option<(f64, f64)>,
    /// Who the place comes from: a title and its address.
    pub source: Option<(Text, Text)>,
    pub area: Option<Place>,
}

fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let known = |part: &&str| !part.is_empty() && !part.eq_ignore_ascii_case("unknown");
    parts.into_iter().filter(known).collect::<Vec<_>>().join(", ")
}

impl Venue {
    pub fn address(&self) -> String {
        join([&*self.city, &*self.region, &*self.country])
    }

    pub fn full(&self) -> String {
        join([&*self.name, &*self.city, &*self.region, &*self.country])
    }
}

/// One of the artists of a concert.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Performer {
    pub artist: EntityCard,
    /// Playlists for the concert, then popular releases.
    pub cards: Vec<EntityCard>,
    /// All coming concerts.
    pub concerts: u64,
    /// Those near the account, the next one first. Their second line is the city alone.
    pub near: Vec<EntityCard>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConcertDetails {
    pub uri: Uri,
    pub title: Text,
    pub when: When,
    pub doors: Option<When>,
    pub cancelled: bool,
    pub saved: bool,
    /// How many saved it, rounded by the service.
    pub saves: Option<u64>,
    pub age: Text,
    pub venue: Venue,
    pub concepts: Vec<Concept>,
    pub offers: Vec<TicketOffer>,
    pub setlist: Option<EntityCard>,
    pub lineup: Vec<Performer>,
    pub similar: Vec<EntityCard>,
    /// The wide picture of the first artist.
    pub wide: ImageSet,
    pub color: Option<RgbColor>,
    /// The place of the account.
    pub near: Text,
}

/// All concerts of an artist. A list the answer does not have at all is `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tour {
    /// Where the account is.
    pub place: Option<Place>,
    pub near: Option<Vec<crate::music::Concert>>,
    /// Without those of `near`.
    pub others: Option<Vec<crate::music::Concert>>,
}

/// The place of the account, and the one that was asked about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    pub home: Option<Place>,
    pub asked: Option<Place>,
}

/// What the feed is limited to. Without anything it is about the account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FeedFilter {
    /// GeoNames number and geohash.
    pub place: Option<(Text, Text)>,
    /// First and last day, `2030-04-23`.
    pub days: Option<(Text, Text)>,
    pub genres: Vec<Uri>,
    /// Kilometers.
    pub radius: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedSection {
    /// The title, or a word that stands for one. In [`Feed::days`] a day.
    pub key: Text,
    pub about: Text,
    pub cards: Vec<EntityCard>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub sections: Vec<FeedSection>,
    /// All events that match, by day.
    pub days: Vec<FeedSection>,
    /// Stands for the next page of the days.
    pub next: Option<Text>,
}

impl Feed {
    /// Adds the next page. A day can go on from one page to the next.
    pub fn extend(&mut self, page: Self) {
        for day in page.days {
            match self.days.iter_mut().find(|known| known.key == day.key) {
                Some(known) => known.cards.extend(day.cards),
                None => self.days.push(day),
            }
        }
        self.next = page.next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_goes_on_where_the_last_page_ended() {
        let day = |key: &str, n: usize| FeedSection {
            key: key.into(),
            cards: vec![EntityCard::default(); n],
            ..Default::default()
        };
        let mut feed = Feed { days: vec![day("2030-04-23", 2)], next: Some("more".into()), ..Default::default() };
        feed.extend(Feed { days: vec![day("2030-04-23", 1), day("2030-04-24", 3)], ..Default::default() });
        let days: Vec<_> = feed.days.iter().map(|d| (&*d.key, d.cards.len())).collect();
        assert_eq!((days, feed.next), (vec![("2030-04-23", 3), ("2030-04-24", 3)], None));
    }

    #[test]
    fn an_address_leaves_out_what_is_not_known() {
        let venue = Venue {
            name: "Hall".into(),
            city: "North Shore".into(),
            region: "unknown".into(),
            country: "NO".into(),
            ..Default::default()
        };
        assert_eq!((&*venue.full(), &*venue.address()), ("Hall, North Shore, NO", "North Shore, NO"));
    }
}
