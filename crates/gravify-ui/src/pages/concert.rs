//! One concert, and the concerts of an artist. See docs/spec/concerts.md and docs/spec/artist.md, "Concerts".
use super::music;
use crate::menus::Subject;
use crate::theme::{
    radius, Text, ACCENT, DARK, ELEVATED, EVENT_TILE, GREEN, LEAD_SHADE, OUTLINE, TICKET_LOGO, TICKET_ROW,
};
use crate::view::View;
use crate::widgets::{self, Shelf, TopBar};
use crate::words::{compact, count, event, event_day, event_line, event_long, event_time, put, t};
use crate::Icon;
use gravify_model::concerts::{Availability, ConcertDetails, Performer, Sale, TicketOffer, When};
use gravify_model::{EntityCard, Image, ImageSet, Uri};
use gravify_state::concerts::{segment, Ask, Change};
use gravify_state::music::{ArtistDetails, Concert};
use gravify_state::{Action, ArtistPage, Location, Query, Route};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::hash::Hash;
use std::rc::Rc;

/// Month above day on a tile, beside the city, the event, its time and the venue.
fn tile(ui: &mut Ui, v: &mut View, area: Rect, c: &Concert) {
    let date = Rect::from_min_size(area.min + Vec2::splat(8.), Vec2::splat(64.));
    told(ui, v, date, area.max.x - 8., Text::BodyBold, c);
}

/// How high [`small`] is.
pub(crate) const SMALL: f32 = 72.;

/// The same beside the song that plays: a smaller tile, and what the pointer rests on is lit around it.
pub(crate) fn small(ui: &mut Ui, v: &mut View, area: Rect, c: &Concert) {
    link(ui, v, c, area.expand2(vec2(8., 4.)));
    let date = Rect::from_min_size(area.min + vec2(0., (SMALL - 56.) / 2.), Vec2::splat(56.));
    told(ui, v, date, area.max.x, Text::Body, c);
}

fn told(ui: &mut Ui, v: &mut View, date: Rect, end: f32, city: Text, c: &Concert) {
    let [month, day, time] = event(&c.date, &c.time);
    ui.painter().fill(date, *radius::BASE, crate::theme::HAIR.alpha(0.1));
    let middle = date.center();
    for (text, style, y) in [(&month, Text::SmallBold, -13.), (&day, Text::TitleSmall, 9.)] {
        let line = v.text(ui, text, style);
        ui.painter().text(vec2(middle.x - line.size.x / 2., middle.y + y - line.size.y / 2.), &line, DARK.text);
    }
    let x = date.max.x + 16.;
    let place = format!("{time} • {}", c.venue);
    for (text, style, color, y) in [
        (&*c.city, city, DARK.text, -22.),
        (&*c.title, Text::Small, DARK.subdued, 3.),
        (&*place, Text::Small, DARK.subdued, 24.),
    ] {
        let line = v.fit(ui, text, style, end - x);
        ui.painter().text(vec2(x, middle.y + y - line.size.y / 2.), &line, color);
    }
}

fn link(ui: &mut Ui, v: &mut View, c: &Concert, area: Rect) {
    let r = ui.interact(ui.make_id(("concert", &c.uri)), area, Sense::Click);
    let lit = crate::hover::fade(ui.ctx, r.id, r.hovered);
    if lit > 0. {
        ui.painter().fill(area, *radius::BASE, crate::theme::HAIR.alpha(0.1 * lit));
    }
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    v.mark(ui, "concert", area);
    v.menu_on(ui, &r, &c.uri, &c.title, None);
    if r.clicked {
        v.act(Action::Open(c.uri.clone()))
    }
}

/// The shelf "On Tour" of an artist.
pub(super) fn grid(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    let window = ui.ctx.screen.width();
    let (columns, most) = if window <= 992. {
        (1, 4)
    } else if window < 1280. {
        (2, 9)
    } else {
        (3, 9)
    };
    let shown = &a.concerts[..a.concerts.len().min(most)];
    let pad = music::side(ui.available_width());
    for row in shown.chunks(columns) {
        let line = ui.allocate(vec2(ui.available_width(), 88.)).shrink2(vec2(pad, 0.));
        if !line.intersects(&ui.clip) {
            continue;
        }
        let width = (line.width() - 8. * (columns - 1) as f32) / columns as f32;
        for (i, c) in row.iter().enumerate() {
            let x = line.min.x + i as f32 * (width + 8.);
            let area = rect(x - 8., line.min.y, width + 8., 80.);
            link(ui, v, c, area);
            tile(ui, v, area, c)
        }
    }
}

/// A row on the page with all concerts of an artist. The city takes one line, everything else as many as it needs.
pub(super) fn row(ui: &mut Ui, v: &mut View, c: &Concert) {
    let [month, day, time] = event(&c.date, &c.time);
    // The picture between date and city stays empty, like in the official client.
    let start = 132.;
    // City and event get half of the rest. A quarter is for the days of a festival, which nobody fills in here.
    let part = ((ui.available_width() - 2. * (SIDE - 8.) - 8. - start) / 4.).max(1.);
    let city = v.fit(ui, &c.city, Text::Body, 2. * part);
    let title = v.wrapped(ui, &c.title, Text::Small, 2. * part, 99);
    let time = v.wrapped(ui, &time, Text::Body, part, 9);
    let text = city.size.y + title.size.y;
    let height = 16. + text.max(time.size.y).max(48.);
    let area = ui.allocate(vec2(ui.available_width(), height)).shrink2(vec2(SIDE - 8., 0.));
    if !area.intersects(&ui.clip) {
        return;
    }
    link(ui, v, c, area);
    let middle = area.center().y;
    for (text, style, y) in [(&month, Text::Small, -12.), (&day, Text::BodyBold, 11.)] {
        let line = v.text(ui, text, style);
        ui.painter().text(vec2(area.min.x + 32. - line.size.x / 2., middle + y - line.size.y / 2.), &line, DARK.text);
    }
    let x = area.min.x + start;
    let top = middle - text / 2.;
    ui.painter().text(vec2(x, top), &city, DARK.text);
    ui.painter().text(vec2(x, top + city.size.y), &title, DARK.subdued);
    ui.painter().text(vec2(x + 3. * part, middle - time.size.y / 2.), &time, DARK.subdued);
}

pub(super) fn uri(id: &str) -> Option<Uri> {
    Uri::parse(&format!("spotify:concert:{id}")).ok()
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, id: &str) {
    v.mark(ui, "concert-page", ui.available());
    let Some(uri) = uri(id) else {
        return widgets::failed(ui, v, &gravify_state::Failure::NotFound);
    };
    let stored = v.app.store.concerts.events.view(&uri);
    widgets::view(ui, v, Query::Concerts(Ask::Concert(uri.clone())), stored, page);
}

/// Room at the sides of everything below the header.
const SIDE: f32 = 32.;

fn block(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate(vec2(ui.available_width(), height)).shrink2(vec2(SIDE, 0.))
}

fn room(ui: &Ui) -> f32 {
    (ui.available_width() - 2. * SIDE).max(1.)
}

fn page(ui: &mut Ui, v: &mut View, c: &ConcertDetails) {
    let from = if c.wide.is_empty() { music::top(ui) } else { ui.ctx.screen.height() * 0.4 };
    let bar = TopBar { title: &c.title, color: c.color, from, about: Some(&c.uri), ..Default::default() };
    let past = c.when.is_past(v.local.unix_time());
    widgets::scroll_page(ui, v, bar, |ui, v| {
        header(ui, v, c, from);
        let shown = ui.opacity;
        ui.opacity *= v.arriving;
        facts(ui, v, c);
        actions(ui, v, c, past);
        if let Some(list) = &c.setlist {
            setlist(ui, v, list);
        }
        if past {
            ended(ui, v);
        } else {
            offers(ui, v, c);
            small_print(ui, v);
        }
        ui.space(48.);
        for (i, artist) in c.lineup.iter().enumerate() {
            performer(ui, v, c, artist, i == 0);
        }
        venue(ui, v, c);
        similar(ui, v, c);
        ui.space(32.);
        ui.opacity = shown;
    });
}

/// The day on its tile, and the name of the event below it. `foot` is where the name ends.
fn title(ui: &mut Ui, v: &mut View, area: Rect, foot: f32, name: &str) -> f32 {
    let side = music::side(area.width());
    let steps = crate::theme::entity_steps(area.width() < 640.);
    let room = (area.width() - 2. * side - 4.).max(1.);
    let (size, layout) = widgets::entity_title(ui, name, room, (foot - area.min.y - 80.).max(1.), steps);
    let place = Rect::from_min_size(vec2(area.min.x + side, foot - layout.size.y), layout.size);
    ui.painter().text(place.min, &layout, DARK.text);
    v.mark(ui, "entityTitle", place);
    v.mark_sized("entityTitle", name, size, DARK.text);
    place.min.y
}

/// The header of an event that is still being loaded. The picture and the day come with the page.
pub(crate) fn announce(ui: &mut Ui, v: &mut View, name: &str) {
    let area = ui.allocate(vec2(ui.available_width(), ui.ctx.screen.height() * 0.4));
    v.mark(ui, "entity-header", area);
    widgets::backdrop(ui, v, area, DARK.line, None);
    title(ui, v, area, area.max.y - music::side(area.width()), name);
}

fn header(ui: &mut Ui, v: &mut View, c: &ConcertDetails, height: f32) {
    let area = ui.allocate(vec2(ui.available_width(), height));
    v.mark(ui, "entity-header", area);
    let color = c.color.map_or(DARK.line, widgets::solid);
    let arriving = v.arriving;
    let shown = ui.opacity;
    if arriving < 1. {
        widgets::backdrop(ui, v, area, DARK.line, None);
        ui.opacity *= arriving;
    }
    if c.wide.is_empty() {
        widgets::backdrop(ui, v, area, color, None);
    } else {
        ui.painter().fill(area, 0., color);
        widgets::header_picture(ui, v, area, &c.wide, color);
        widgets::glow(ui, v, area, color, None);
    }
    ui.opacity = shown;
    // A picture is dark in every theme.
    let _picture = (!c.wide.is_empty()).then(|| crate::theme::enter(crate::theme::Region::Media));
    let side = music::side(area.width());
    let bottom = area.max.y - side;
    let chips = if c.concepts.is_empty() { 0. } else { 32. + 8. };
    // The name makes room for the genres while the page arrives.
    let scale = ui.ctx.pixels_per_point;
    let foot = ((bottom - chips * arriving) * scale).round() / scale;
    let top = title(ui, v, area, foot, &c.title);
    ui.opacity *= arriving;
    let day = event_day(&c.when.date);
    if !day.is_empty() {
        let _tile = crate::theme::enter(crate::theme::Region::Media);
        let day = v.text(ui, &day, Text::TitleSmall);
        let tile = rect(area.min.x + side, top - 24. - day.size.y, day.size.x + 32., day.size.y);
        ui.painter().fill(tile, *radius::PANEL, EVENT_TILE);
        ui.painter().text(tile.min + vec2(16., 0.), &day, DARK.text);
        v.mark(ui, "event-day", tile);
    }
    if chips > 0. {
        genres(ui, v, c, rect(area.min.x, bottom - 32., area.width(), 32.), side);
    }
    ui.opacity = shown;
}

/// One line that scrolls where it does not fit.
fn genres(ui: &mut Ui, v: &mut View, c: &ConcertDetails, area: Rect, side: f32) {
    ui.in_rect("genres", area, |ui| {
        ScrollArea::horizontal().id("genres").height(area.height()).bars(false).show(ui, |ui| {
            let start = ui.next_pos() + vec2(side, 0.);
            let mut at = start;
            for (i, genre) in c.concepts.iter().enumerate() {
                let r = widgets::chip(ui, v, ("genre", i), at, &genre.name, false);
                v.mark(ui, "event-genre", r.rect);
                if r.clicked {
                    let to = Route::events(None, Some(&segment(genre.uri.id(), &genre.name)));
                    v.act(Action::Go(to.into()));
                }
                at.x += r.rect.width() + 8.;
            }
            ui.allocate(vec2(at.x - start.x - 8. + 2. * side, area.height()));
        });
    });
}

/// Words that lead somewhere, on as many lines as they were laid out for.
fn words(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    layout: &Rc<rust_glass::text::TextLayout>,
    color: Color,
    to: impl FnOnce() -> Action,
) -> Response {
    let area = Rect::from_min_size(at, layout.size);
    let id = ui.make_id(id);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    ui.painter().text(at, layout, color);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
        for line in layout.lines() {
            widgets::underline(ui, line.translate(at), color);
        }
    }
    ui.focus_ring(id, area.expand(2.), *radius::BASE);
    if r.clicked {
        v.act(to());
    }
    r
}

/// A place on a map in the browser.
pub(crate) fn map(full: &str, point: Option<(f64, f64)>) -> String {
    let mut place = String::new();
    for b in full.bytes() {
        match b {
            b' ' => place.push('+'),
            _ if b.is_ascii_alphanumeric() || b"*-._".contains(&b) => place.push(b as char),
            _ => place += &format!("%{b:02X}"),
        }
    }
    let mut url = format!("https://maps.google.com/?q={place}");
    if let Some((latitude, longitude)) = point {
        url += &format!("&ll={latitude}%2C{longitude}");
    }
    url
}

/// Where, when and how many saved it.
fn facts(ui: &mut Ui, v: &mut View, c: &ConcertDetails) {
    ui.space(32.);
    let full = c.venue.full();
    if !full.is_empty() {
        let text = v.wrapped(ui, &full, Text::TitleSmall, room(ui), 4);
        let at = block(ui, text.size.y).min;
        let r = words(ui, v, "place", at, &text, DARK.text, || Action::OpenUrl(map(&full, c.venue.point)));
        ui.ctx.access_label(r.id, full);
        v.mark(ui, "event-place", r.rect);
    }
    if let Some((title, url)) = c.venue.source.as_ref().filter(|_| c.venue.uri.is_none() && c.venue.point.is_some()) {
        let text = v.fit(ui, title, Text::Small, room(ui));
        let at = block(ui, text.size.y).min;
        words(ui, v, "source", at, &text, DARK.subdued, || Action::OpenUrl(url.to_string()));
    }
    let saves = c.saves.map(|n| {
        let step = 10_u64.pow((n.max(1).ilog10()).saturating_sub(1));
        let n = n / step * step;
        put(if n == 1 { "{0}+ save" } else { "{0}+ saves" }, &compact(n))
    });
    let when = event_line(&c.when.date, &c.when.time);
    for (mark, line) in [("event-time", Some(when)), ("event-saves", saves)] {
        let Some(line) = line else { continue };
        let text = v.fit(ui, &line, Text::Small, room(ui));
        let at = block(ui, text.size.y).min;
        ui.painter().text(at, &text, DARK.subdued);
        v.mark(ui, mark, Rect::from_min_size(at, text.size));
    }
}

fn actions(ui: &mut Ui, v: &mut View, c: &ConcertDetails, past: bool) {
    let row = block(ui, 108.);
    let y = row.center().y;
    let mut x = row.min.x;
    if !past {
        let saved = v.app.saved_concert(&c.uri);
        let label = t("Save");
        let width = v.text(ui, label, Text::SmallBold).size.x + 58.;
        let area = rect(x, y - 16., width, 32.);
        let (icon, colors) = if saved { (Icon::Check, *ACCENT) } else { (Icon::Plus, *OUTLINE) };
        if !saved {
            ui.painter().stroke(area, 16., 1., DARK.text);
        }
        let r = widgets::pill_response(ui, v, area, label, icon, 8., colors);
        let tip = t("Want to save an event for later? Tap here.");
        widgets::tooltip::offer(ui, &r, tip, crate::motion::TOOLTIP_DELAY);
        v.mark(ui, if saved { "event-saved" } else { "event-save" }, area);
        if r.clicked {
            let change = Change::Save { concert: c.uri.clone(), to: !saved };
            v.act(Action::Do(gravify_state::Change::Concerts(change)));
        }
        x += width + 24.;
    }
    let share = Rect::from_center_size(vec2(x + 12., y), Vec2::splat(24.));
    let copy = crate::menus::copy(&c.uri, false);
    if let widgets::Entry::Item { label, action, .. } = copy {
        let r = widgets::icon_button(ui, v, "share", share.center(), Icon::Share, 24., false, true, &label);
        v.mark(ui, "event-share", share);
        if r.clicked {
            v.act(action);
        }
    }
    let more = Rect::from_center_size(vec2(share.max.x + 24. + 16., y), Vec2::splat(32.));
    let tip = put("More options for {0}", &c.title);
    let r = widgets::icon_button(ui, v, "more-button", more.center(), Icon::More, 32., false, true, &tip);
    v.mark(ui, "more-button", more);
    if r.clicked {
        let artist = c.lineup.first().map(|p| p.artist.uri.clone());
        v.open_menu(ui, Subject { event: (!past).then_some(artist), ..Subject::one(&c.uri, &c.title, None) });
    }
}

fn setlist(ui: &mut Ui, v: &mut View, list: &EntityCard) {
    ui.space(24.);
    let heading = v.text(ui, t("Setlist"), Text::TitleSmall);
    let at = block(ui, heading.size.y).min;
    ui.painter().text(at, &heading, DARK.text);
    ui.space(16.);
    let width = room(ui).min(200.);
    let place = block(ui, widgets::card_height(width));
    widgets::card(ui, v, rect(place.min.x, place.min.y, width, place.height()), list);
}

/// What an offer says about itself: the words above its provider, with their colors.
fn state(c: &ConcertDetails, o: &TicketOffer, now: i64) -> Vec<(String, Text, Color)> {
    let bold = |text: &'static str, color| (t(text).to_owned(), Text::SmallBold, color);
    let soon = o.starts.as_ref().filter(|at| at.unix.is_some() && !at.is_past(now));
    let mut lines = Vec::new();
    if c.cancelled {
        lines.push(bold("Cancelled", DARK.subdued));
    } else if o.availability == Availability::SoldOut {
        lines.push(bold("Sold out", DARK.subdued));
    } else if o.availability == Availability::FewLeft {
        lines.push(bold("Few left", *GREEN));
    } else if !o.event_page {
        match (o.sale, soon) {
            (Sale::General, Some(at)) => {
                lines.push(bold("On sale soon", DARK.text));
                lines.push((event_long(&at.date, &at.time), Text::SmallBold, *GREEN));
            }
            (Sale::General, None) => lines.push(bold("On sale", *GREEN)),
            (Sale::Presale, _) => lines.push(bold("Presale", *GREEN)),
            (Sale::Other, _) => {}
        }
    }
    if let Some(price) = &o.price {
        lines.push((put("from {0}", &crate::words::price(price)), Text::SmallBold, *GREEN));
    }
    if !o.provider.is_empty() {
        lines.push((o.provider.to_string(), Text::Body, DARK.subdued));
    }
    lines
}

fn button_label(c: &ConcertDetails, o: &TicketOffer, now: i64) -> &'static str {
    let presale_over = o.sale == Sale::Presale && o.ends.as_ref().is_some_and(|at: &When| at.is_past(now));
    if o.event_page || c.cancelled || o.availability == Availability::SoldOut || presale_over {
        t("View event")
    } else if &*o.provider == "Spotify" {
        t("Buy tickets")
    } else {
        t("Find tickets")
    }
}

fn offers(ui: &mut Ui, v: &mut View, c: &ConcertDetails) {
    if c.offers.is_empty() {
        return;
    }
    let tickets = c.offers.iter().any(|o| !o.event_page);
    let left = c.offers.iter().any(|o| o.availability != Availability::SoldOut);
    if tickets && left && !c.cancelled {
        let heading = v.wrapped(ui, t("Tickets available on"), Text::TitleSmall, room(ui), 2);
        let at = block(ui, heading.size.y).min;
        ui.painter().text(at, &heading, DARK.text);
    }
    ui.space(24.);
    let now = v.local.unix_time();
    let (all, start) = (room(ui), ui.next_pos() + vec2(SIDE, 0.));
    let mut at = Vec2::ZERO;
    for (i, o) in c.offers.iter().enumerate() {
        let lines = state(c, o, now);
        let label = button_label(c, o, now);
        let button = widgets::wrapping_button_size(ui, v, label, true, f32::MAX);
        let around = 80. + 16. + 16. + button.x + 16.;
        let widest = lines.iter().map(|(text, style, _)| v.text(ui, text, *style).size.x).fold(0., f32::max);
        let width = (widest.ceil() + around).max(420.).min(all);
        if at.x > 0. && at.x + width > all + 0.5 {
            at = vec2(0., at.y + 96.);
        }
        offer(ui, v, i, rect(start.x + at.x, start.y + at.y, width, 80.), o, &lines, (label, button, width - around));
        at.x += width + 16.;
    }
    ui.space(at.y + 80.);
}

fn offer(
    ui: &mut Ui,
    v: &mut View,
    index: usize,
    row: Rect,
    o: &TicketOffer,
    lines: &[(String, Text, Color)],
    (label, button, words): (&str, Vec2, f32),
) {
    if !row.intersects(&ui.clip) {
        return;
    }
    let id = ui.make_id(("offer", index));
    ui.focusable(id);
    let r = ui.interact(id, row, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    ui.ctx.access_label(id, format!("{label}, {}", o.provider));
    let lit = crate::hover::fade(ui.ctx, id, r.hovered);
    ui.painter().fill(row, *radius::BASE, TICKET_ROW.lerp(crate::theme::HAIR.alpha(1.), 0.06 * lit));
    let logo = Rect::from_min_size(row.min, Vec2::splat(80.));
    // Only the outer corners are round.
    let clip = ui.clip;
    ui.clip = clip.intersect(logo);
    let over = rect(logo.min.x, logo.min.y, 80. + *radius::BASE, 80.);
    ui.painter().fill(over, *radius::BASE, TICKET_LOGO);
    if o.logo.is_empty() {
        ui.painter().icon(logo.center(), 24., Icon::Ticket, Color::BLACK);
    } else {
        widgets::picture_plain(ui, v, logo, &o.logo, *radius::BASE);
    }
    ui.clip = clip;
    // The lines stand closer than their styles have it.
    let height = |style: Text| (style.size(v.narrow) * 1.2).ceil();
    let mut y = row.center().y - lines.iter().map(|(_, style, _)| height(*style)).sum::<f32>() / 2.;
    for (text, style, color) in lines {
        let text = v.fit(ui, text, *style, words.max(1.));
        let line = height(*style);
        ui.painter().text(vec2(logo.max.x + 16., y + (line - text.size.y) / 2.), &text, *color);
        y += line;
    }
    let right = vec2(row.max.x - 16., row.center().y);
    let pressed = widgets::wrapping_button_in(ui, v, ("offer button", index), right, button.x, label, true, *ACCENT);
    v.mark(ui, "event-offer", row);
    v.mark(ui, label, pressed.rect);
    ui.focus_ring(id, row, *radius::BASE);
    if r.clicked || pressed.clicked {
        v.act(Action::OpenUrl(o.url.to_string()));
    }
}

fn ended(ui: &mut Ui, v: &mut View) {
    ui.space(44.);
    let heading = v.text(ui, t("Event ended"), Text::TitleSmall);
    let at = block(ui, heading.size.y).min;
    ui.painter().text(at, &heading, DARK.text);
    v.mark(ui, "event-ended", Rect::from_min_size(at, heading.size));
    ui.space(8.);
    let more = t("Check out more upcoming events for more recommendations");
    let text = v.wrapped(ui, more, Text::Body, room(ui), 3);
    let at = block(ui, text.size.y).min;
    let r = words(ui, v, "more events", at, &text, DARK.text, || Action::Go(Route::Concerts.into()));
    v.mark(ui, "event-more", r.rect);
}

fn small_print(ui: &mut Ui, v: &mut View) {
    ui.space(40.);
    for line in [
        t("Spotify earns commissions from ticket sales on our platform."),
        t("All times are local to the venue timezone."),
    ] {
        let text = v.wrapped(ui, line, Text::Marginal, room(ui), 3);
        let at = block(ui, text.size.y).min;
        ui.painter().text(at, &text, DARK.subdued);
    }
}

/// A picture with a name on it. The picture is `images`, darker towards the name.
fn named_picture(ui: &mut Ui, v: &mut View, area: Rect, images: &ImageSet) {
    ui.painter().fill(area, *radius::PANEL, ELEVATED.base);
    widgets::picture_plain(ui, v, area, images, *radius::PANEL);
    let [top, middle, bottom] = LEAD_SHADE;
    let clip = ui.clip;
    let half = area.height() / 2.;
    // Each half is the visible part of a gradient over the whole picture.
    let beyond = |from: Color, to: Color| Color { a: 2. * to.a - from.a, ..to };
    for (y, from, to) in [(0., top, beyond(top, middle)), (half, beyond(bottom, middle), bottom)] {
        ui.clip = clip.intersect(rect(area.min.x, area.min.y + y, area.width(), half));
        ui.painter().gradient(area, *radius::PANEL, from, to, vec2(0., 1.));
    }
    ui.clip = clip;
}

fn performer(ui: &mut Ui, v: &mut View, c: &ConcertDetails, p: &Performer, first: bool) {
    let artist = |page| Location::from(Route::Artist(p.artist.uri.id().into(), page));
    let shelf = Shelf {
        title: if first { t("Lineup") } else { "" },
        all: Some(artist(ArtistPage::Overview)),
        all_label: Some(t("See all")),
        ..Default::default()
    };
    let mut lead = |ui: &mut Ui, v: &mut View, area: Rect| {
        if !area.intersects(&ui.clip) {
            return;
        }
        let r = music::entity(ui, v, area, "event-artist", &p.artist.uri, &p.artist.title, false);
        ui.focusable(r.id);
        let give = crate::touch::give(ui.ctx, r.id, if r.held { crate::theme::PRESS_COVER } else { 1. });
        named_picture(ui, v, area.scale_from_center(give, give), &p.artist.images);
        let _picture = crate::theme::enter(crate::theme::Region::Media);
        let name = v.wrapped(ui, &p.artist.title, Text::TitleMedium, area.width() - 32., 2);
        ui.painter().text(vec2(area.min.x + 16., area.max.y - 16. - name.size.y), &name, DARK.text);
        ui.focus_ring(r.id, area, *radius::PANEL);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if r.clicked {
            v.act(Action::Open(p.artist.uri.clone()));
        }
    };
    widgets::led_shelf(ui, v, ("lineup", &p.artist.uri), &shelf, &p.cards, SIDE, &mut lead);
    // The shelf leaves more room below it than there is here.
    ui.space(8. - crate::theme::space::looser(v.narrow));
    let next = p.near.iter().find(|near| near.uri != c.uri).filter(|_| !c.near.is_empty());
    if let Some(next) = next {
        let when = event_day(next.when().map_or("", |at| &at.date));
        let when = if next.subtitle.is_empty() { when } else { format!("{when}, {}", next.subtitle) };
        let label = put("Next concert near {0}:", &c.near);
        detail(ui, v, ("next", &p.artist.uri), &label, &when, || Action::Open(next.uri.clone()));
    }
    let all = count("View all upcoming concerts ({0})", "View all upcoming concerts ({0})", p.concerts);
    detail(ui, v, ("tour", &p.artist.uri), t("On tour:"), &all, || Action::Go(artist(ArtistPage::Concerts)));
    ui.space(24.);
}

/// A label and what it leads to, on one line where there is room.
fn detail(ui: &mut Ui, v: &mut View, id: impl Hash, label: &str, link: &str, to: impl FnOnce() -> Action) {
    let all = room(ui);
    let label = v.fit(ui, label, Text::Body, all);
    let full = v.text(ui, link, Text::Body);
    let beside = label.size.x + 4. + full.size.x <= all;
    let text = if beside { full } else { v.fit(ui, link, Text::Body, all) };
    let area = block(ui, if beside { label.size.y } else { label.size.y + text.size.y });
    ui.painter().text(area.min, &label, DARK.text);
    let at = area.min + if beside { vec2(label.size.x + 4., 0.) } else { vec2(0., label.size.y) };
    let r = words(ui, v, id, at, &text, DARK.subdued, to);
    v.mark(ui, "event-link", r.rect);
}

/// An icon and one or two lines beside it.
fn fact(ui: &mut Ui, v: &mut View, icon: Icon, title: &str, more: &str) {
    let width = (room(ui).min(600.) - 40.).max(1.);
    let title = v.wrapped(ui, title, Text::BodyBold, width, 3);
    let more = (!more.is_empty()).then(|| v.wrapped(ui, more, Text::Body, width, 3));
    let height = title.size.y + more.as_ref().map_or(0., |m| m.size.y);
    let area = block(ui, height.max(24.));
    ui.painter().icon(vec2(area.min.x + 12., area.center().y), 24., icon, DARK.text);
    let at = vec2(area.min.x + 40., area.center().y - height / 2.);
    ui.painter().text(at, &title, DARK.text);
    if let Some(more) = more {
        ui.painter().text(at + vec2(0., title.size.y), &more, DARK.subdued);
    }
}

fn venue(ui: &mut Ui, v: &mut View, c: &ConcertDetails) {
    ui.space(32.);
    let heading = v.text(ui, t("Venue"), Text::TitleSmall);
    let at = block(ui, heading.size.y).min;
    ui.painter().text(at, &heading, DARK.text);
    ui.space(24.);
    let top = ui.next_pos();
    fact(ui, v, Icon::MapPin, &c.venue.name, &c.venue.address());
    v.mark(ui, "venue-info", rect(top.x + SIDE, top.y, room(ui).min(600.), ui.next_pos().y - top.y));
    let hour =
        |when: &When| Some(event_time(&when.date, &when.time)).map(|[_, hour]| hour).filter(|hour| !hour.is_empty());
    let doors = c.doors.as_ref().and_then(hour).map(|at| put("Doors at {0}", &at));
    let show = hour(&c.when).map(|at| put("Show at {0}", &at));
    let times: Vec<_> = doors.into_iter().chain(show).collect();
    if !times.is_empty() || !c.age.trim().is_empty() {
        ui.space(16.);
        fact(ui, v, Icon::Info, &times.join(" • "), c.age.trim());
    }
    if let Some(area) = &c.venue.area {
        ui.space(16.);
        let label = put("See more events in {0}", area.label());
        let text = v.wrapped(ui, &label, Text::Body, (room(ui).min(600.) - 40.).max(1.), 3);
        let row = block(ui, text.size.y.max(24.));
        ui.painter().icon(vec2(row.min.x + 12., row.center().y), 24., Icon::Ticket, DARK.text);
        let at = vec2(row.min.x + 40., row.center().y - text.size.y / 2.);
        let to = || Action::Go(Route::events(Some(&segment(&area.id, area.label())), None).into());
        let r = words(ui, v, "area", at, &text, DARK.subdued, to);
        v.mark(ui, "event-area", r.rect);
    }
}

/// The picture behind "Browse more concerts". Spotify has it at an address of its own.
const HUB: &str = "https://concerts.spotifycdn.com/ConcertHubCard.png";

fn similar(ui: &mut Ui, v: &mut View, c: &ConcertDetails) {
    if c.similar.is_empty() {
        return;
    }
    ui.space(40.);
    let area = block(ui, 45.);
    let label = v.fit(ui, t("Similar events"), Text::TitleSmall, area.width() - 80.);
    ui.painter().text(area.min, &label, DARK.text);
    music::more_link(ui, v, area, t("See all"), Route::Concerts.into());
    ui.space(8.);
    let row = block(ui, 280.);
    v.mark(ui, "event-similar", row);
    if !row.intersects(&ui.clip) {
        return;
    }
    let gap = 24.;
    let columns = widgets::columns(row.width() + gap);
    let wide = (row.width() - gap * (columns - 1) as f32) / columns as f32;
    let cell = |i: usize| rect(row.min.x + i as f32 * (wide + gap), row.min.y, wide, 280.);
    let hub = Rect { max: cell(0).max - vec2(0., 8.), ..cell(0) };
    let id = ui.make_id("browse more");
    ui.focusable(id);
    let r = ui.interact(id, hub, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let give = crate::touch::give(ui.ctx, id, if r.held { crate::theme::PRESS_COVER } else { 1. });
    named_picture(ui, v, hub.scale_from_center(give, give), &ImageSet::from_vec(vec![Image::new(HUB, None, None)]));
    let label = v.wrapped(ui, t("Browse more concerts"), Text::TitleSmall, wide - 16., 3);
    let white = {
        let _picture = crate::theme::enter(crate::theme::Region::Media);
        DARK.text
    };
    ui.painter().text(vec2(hub.min.x + 8., hub.max.y - 8. - label.size.y), &label, white);
    ui.ctx.access_label(id, t("Browse more concerts"));
    ui.focus_ring(id, hub, *radius::PANEL);
    v.mark(ui, "event-browse", hub);
    if r.clicked {
        v.act(Action::Go(Route::Concerts.into()));
    }
    for (i, card) in c.similar.iter().take(columns - 1).enumerate() {
        widgets::card(ui, v, cell(i + 1), card);
    }
}
