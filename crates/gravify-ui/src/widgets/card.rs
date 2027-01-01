//! Regular cards in a fixed-pitch carousel or a fluid grid. See docs/spec/home.md.

use super::{picture, play_button, Heights, Shape};
use crate::menus::{drag, Subject};
use crate::motion::{fade, Curve, CARD_MS};
use crate::pages::show::long_date;
use crate::theme::{radius, space, Text, ACCENT, DARK, ELEVATED, RAISED, SHADOW, TINTED};
use crate::view::View;
use crate::words::{count, event, event_range, minutes, published, put, t};
use crate::Icon;
use gravify_model::{EntityCard, EventCard, ImageSet, UriKind};
use gravify_state::concerts::Window;
use gravify_state::{Action, Command, Dialog, Location, Query, Route};
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{glide, glide_target, glide_to};
use std::borrow::{Borrow, Cow};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

const PAD: f32 = 12.;
const MAX_CONTENT: f32 = 1955.;

/// Width includes the first and last card's padding.
pub fn columns(width: f32) -> usize {
    ((width / 180.) as usize).max(1)
}

fn pitch(panel: f32) -> f32 {
    let count = if panel < 1024. {
        11.
    } else if panel < 2304. {
        10.
    } else {
        9.
    };
    MAX_CONTENT / count
}

/// What stands below the artwork.
struct Words {
    title: Rc<rust_glass::text::TextLayout>,
    line: Option<Rc<rust_glass::text::TextLayout>>,
    /// Stands behind the line and a dot.
    more: Option<Rc<rust_glass::text::TextLayout>>,
    /// Between the two.
    gap: f32,
    explicit: bool,
    /// The title is as subdued as the line.
    quiet: bool,
}

fn line(item: &EntityCard) -> Cow<'_, str> {
    if let Some(EventCard::Group(group)) = item.event.as_deref() {
        let date = |c: Option<&EntityCard>| c.and_then(EntityCard::when).map(|at| at.date.clone()).unwrap_or_default();
        let range = event_range(&date(group.concerts.first()), &date(group.concerts.last()));
        let all = count("{0} event", "{0} events", group.concerts.len() as u64);
        return format!("{range} • {all}").into();
    }
    match item.kind {
        UriKind::Artist => t("Artist").into(),
        UriKind::User => t("Profile").into(),
        UriKind::Author => t("Author").into(),
        UriKind::Genre => "".into(),
        UriKind::Playlist if !item.description.is_empty() => (&*item.description).into(),
        UriKind::Playlist if !item.subtitle.is_empty() => put("By {0}", &item.subtitle).into(),
        UriKind::Album if !item.subtitle.is_empty() => match item.year {
            Some(year) => format!("{year} • {}", item.subtitle).into(),
            None => (&*item.subtitle).into(),
        },
        UriKind::Audiobook if item.releases.is_some() => {
            let day = put("Releases on {0}", &long_date(item.releases.as_deref().unwrap_or_default()));
            if item.subtitle.is_empty() {
                day.into()
            } else {
                format!("{day} • {}", item.subtitle).into()
            }
        }
        _ => (&*item.subtitle).into(),
    }
}

impl Words {
    fn new(ui: &mut Ui, v: &View, item: &EntityCard, side: f32) -> Self {
        let side = words_room(item.kind, side);
        let title = v.pretty(ui, &item.title, Text::Body, side, 2);
        let explicit =
            item.kind == UriKind::Episode && (item.explicit || item.episode.as_ref().is_some_and(|e| e.explicit));
        if let Some(e) = item.episode.as_ref().filter(|e| item.kind == UriKind::Episode && e.release_date.is_some()) {
            let now = time::OffsetDateTime::from_unix_timestamp(v.local.unix_time());
            let year = now.map_or(0, time::OffsetDateTime::year);
            let date = published(e.release_date.as_deref().unwrap_or_default(), year);
            let room = side - if explicit { BADGE } else { 0. };
            let line = v.fit(ui, &date, Text::Small, room.max(1.));
            let length = minutes(item.duration_ms.unwrap_or(e.duration_ms));
            let more = v.fit(ui, &length, Text::Small, (room - line.size.x - DOT).max(1.));
            return Self { title, line: Some(line), more: Some(more), gap: 6., explicit, quiet: false };
        }
        if let Some(EventCard::Venue { more }) = item.event.as_deref() {
            // It is known by who plays there. The name of the place stands on the page it leads to.
            let who = match (item.subtitle.is_empty(), more) {
                (true, _) => item.title.to_string(),
                (_, true) => put("{0} and more", &item.subtitle),
                _ => item.subtitle.to_string(),
            };
            let title = v.wrapped(ui, &who, Text::Small, side, 2);
            return Self { title, line: None, more: None, gap: 4., explicit: false, quiet: true };
        }
        let text = line(item);
        let room = side - if explicit { BADGE } else { 0. };
        let lines = if item.event.is_some() { 1 } else { 2 };
        let line = (!text.is_empty()).then(|| v.pretty(ui, &text, Text::Small, room.max(1.), lines));
        let gap = if item.kind == UriKind::Episode { 6. } else { 4. };
        Self { title, line, more: None, gap, explicit, quiet: false }
    }

    fn height(&self) -> f32 {
        let below = match (&self.line, self.explicit) {
            (Some(l), true) => self.gap + l.size.y.max(18.),
            (Some(l), false) => self.gap + l.size.y,
            (None, true) => self.gap + 18.,
            (None, false) => 4.,
        };
        8. + self.title.size.y + below
    }

    fn draw(&self, ui: &mut Ui, v: &mut View, at: Vec2) {
        ui.painter().text(at, &self.title, if self.quiet { DARK.subdued } else { DARK.text });
        v.mark(ui, "card-title", Rect::from_min_size(at, self.title.size));
        if self.line.is_none() && !self.explicit {
            return;
        }
        let mut at = at + vec2(0., self.title.size.y + self.gap);
        if self.explicit {
            explicit_badge(ui, v, at + vec2(0., 2.));
            at.x += BADGE;
        }
        let Some(line) = &self.line else { return };
        ui.painter().text(at, line, DARK.subdued);
        v.mark(ui, "card-subtitle", Rect::from_min_size(at, line.size));
        if let Some(more) = &self.more {
            let dot = v.text(ui, "•", Text::Small);
            let x = at.x + line.size.x;
            ui.painter().text(vec2(x + (DOT - dot.size.x) / 2., at.y), &dot, DARK.subdued);
            ui.painter().text(vec2(x + DOT, at.y), more, DARK.subdued);
        }
    }
}

/// Width of the words below a cover `side` wide. Those of a playlist end 12 points earlier.
fn words_room(kind: UriKind, side: f32) -> f32 {
    side - if kind == UriKind::Playlist { 12. } else { 0. }
}

/// Month over day on a dark tile, in the corner of the picture of an event.
fn day_badge(ui: &mut Ui, v: &mut View, at: Vec2, date: &str) {
    let [month, day, _] = event(date, "");
    if day.is_empty() {
        return;
    }
    // The tile is dark in every theme.
    let _tile = crate::theme::enter(crate::theme::Region::Media);
    let tile = Rect::from_min_size(at, Vec2::splat(48.));
    ui.painter().fill(tile, *radius::BASE, crate::theme::EVENT_TILE);
    let (month, day) = (v.text(ui, &month, Text::Small), v.text(ui, &day, Text::BodyBold));
    let mut y = tile.center().y - (month.size.y + day.size.y) / 2.;
    for line in [month, day] {
        ui.painter().text(vec2(tile.center().x - line.size.x / 2., y), &line, DARK.text);
        y += line.size.y;
    }
    v.mark(ui, "event-day", tile);
}

/// The room of the dot between a date and a length.
const DOT: f32 = 16.;

/// The letter E in a box of 16 points, next to a line of small text.
pub(crate) fn explicit_badge(ui: &mut Ui, v: &mut View, at: Vec2) {
    let area = Rect::from_min_size(at, Vec2::splat(16.));
    ui.painter().fill(area, *radius::TINY, TINTED.base);
    let letter = v.text(ui, "E", Text::Tiny);
    ui.painter().text_centered(area, &letter, DARK.text, 1.);
    v.mark(ui, "explicit-badge", area);
}

/// The explicit badge and the room after it.
const BADGE: f32 = 20.;

/// Maximum height of a regular shelf card including two lines of supporting text.
pub fn card_height(width: f32) -> f32 {
    width + 78.
}

pub fn card(ui: &mut Ui, v: &mut View, area: Rect, item: &EntityCard) {
    let id = ui.make_id(("card", item.uri.as_str(), area.min.x.to_bits()));
    draw(ui, v, id, area, item);
}

fn playable(item: &EntityCard) -> bool {
    item.event.is_none()
        && !matches!(item.kind, UriKind::Show | UriKind::User | UriKind::Genre | UriKind::Author | UriKind::Section)
        && item.track.as_ref().is_none_or(|s| s.playable)
        && item.episode.as_ref().is_none_or(|e| e.playable)
}

fn draw(ui: &mut Ui, v: &mut View, id: Id, area: Rect, item: &EntityCard) {
    if !area.intersects(&ui.clip) || area.width() <= PAD * 2. {
        return;
    }
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Link, area) {
        node.label(&*item.title);
    }
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    let over = ui.enabled && ui.pointer_in(area);
    if over {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let play = ui.make_id(("card play", id.0));
    let focus = ui.enabled && (ui.ctx.shows_focus(id) || ui.ctx.shows_focus(play));
    if ui.enabled && ui.ctx.shows_focus(play) {
        v.mark(ui, "card-button-focus", area);
    }
    let active = over || focus;
    let round = if item.event.is_some() { *radius::PANEL } else { *radius::CARD };
    let lit = crate::hover::fade(ui.ctx, id, active);
    if lit > 0. {
        ui.painter().fill(area, Corner::Circular(round), RAISED.base.fade(lit));
    }
    if ui.enabled && ui.ctx.shows_focus(id) {
        v.mark(ui, "card-focus", area);
        ui.painter().stroke(area.shrink(1.), Corner::Circular(round), 2., DARK.text);
    }

    let side = area.width() - 2. * PAD;
    let cover = rect(area.min.x + PAD, area.min.y + PAD, side, side);
    let shape = if item.round { Shape::Round } else { Shape::Square(round) };
    let give = crate::touch::give(ui.ctx, id, if r.held { crate::theme::PRESS_COVER } else { 1. });
    let pressed = cover.scale_from_center(give, give);
    // The picture of an event is that of an artist.
    let kind = if item.event.is_some() { UriKind::Artist } else { item.kind };
    if matches!(item.event.as_deref(), Some(EventCard::Venue { .. })) && item.images.is_empty() {
        ui.painter().fill(pressed, round, RAISED.base);
        ui.painter().icon(cover.center(), 48., Icon::Venue, DARK.text);
    } else {
        picture::card_cover(ui, v, pressed, &item.images, item.color, picture::Blank::of(&item.uri, kind), shape);
    }
    if let Some(when) = item.when().filter(|at| !at.date.is_empty()) {
        day_badge(ui, v, pressed.min + Vec2::splat(8.), &when.date);
    }
    v.mark(ui, "card-image", cover);
    let words = Words::new(ui, v, item, side);
    words.draw(ui, v, vec2(cover.min.x, cover.max.y + 8.));
    if (r.hovered || ui.ctx.shows_focus(id)) && v.text(ui, &item.title, Text::Body).size.x > side {
        v.tip(ui, &r, &item.title);
    }

    if playable(item) {
        let player = &v.app.player;
        let current = player.context.as_ref().is_some_and(|c| c.uri == item.uri)
            || player.playing.as_ref().is_some_and(|p| p.item.uri() == &item.uri);
        let playing = current && player.is_playing.get();
        let reveal = ui.enabled && (active || playing);
        let shown = fade(ui.ctx, play.with("lift"), reveal, CARD_MS, Curve::EASE_OUT);
        if shown > 0. {
            let across = 48_f32.min(side);
            let center = cover.max - Vec2::splat(8. + across / 2.) + vec2(0., 8. * (1. - shown));
            let old = ui.opacity;
            ui.opacity *= shown;
            let circle = Rect::from_center_size(center, Vec2::splat(across));
            ui.painter().shadow(circle.translate(vec2(0., 8.)), across / 2., 8., *SHADOW);
            let clicked = if reveal {
                play_button(ui, v, ("card play", id.0), center, across, playing).clicked
            } else {
                // During the exit, keep fading without intercepting clicks or taking focus.
                let sign = super::play_sign(ui.ctx, play, playing, false);
                super::paint_play(&mut ui.painter(), circle, 0.5, sign, ACCENT.base, ACCENT.text);
                false
            };
            ui.opacity = old;
            if clicked {
                let uri = item.uri.clone();
                v.act(if current {
                    Action::TogglePlay
                } else if matches!(item.kind, UriKind::Episode | UriKind::Track | UriKind::Chapter) {
                    Action::Player(Command::PlayItems { context: None, items: [uri].into(), start: 0, shuffle: None })
                } else {
                    Action::Player(Command::PlayContext { uri, start: None, shuffle: None })
                });
            }
        }
    }
    v.mark(ui, "card", area);
    match item.event.as_deref() {
        // Several concerts are chosen from in a window. They are nothing that can be dragged or pinned.
        Some(EventCard::Group(group)) => {
            v.mark(ui, "event-group", area);
            if r.clicked {
                v.act(Action::ShowDialog(Some(Dialog::Concerts(Window::Group(Box::new(group.clone()))))));
            }
            return;
        }
        // There is no page of a venue. Its place is shown on a map, as the page of a concert does.
        Some(EventCard::Venue { .. }) => {
            v.mark(ui, "event-venue", area);
            if r.clicked {
                v.act(Action::OpenUrl(crate::pages::map(&item.title, None)));
            }
            return;
        }
        _ => {}
    }
    if !item.uri.is_liked_songs() && item.uri.as_str() != gravify_model::YOUR_EPISODES_URI {
        v.menu_on(ui, &r, &item.uri, &item.title, None);
    } else {
        v.leads_to(ui, &r, &item.uri);
    }
    drag(ui, &r, || Subject::one(&item.uri, &item.title, None));
    let modified = ui.ctx.input.modifiers.ctrl && matches!(v.app.page().route, gravify_state::Route::Home);
    if r.clicked && !modified && ui.ctx.dragged_id() != Some(id) && !ui.ctx.input.double_clicked {
        if matches!(v.app.page().route, gravify_state::Route::Search { .. }) {
            v.act(Action::Do(gravify_state::Change::RememberSearch(item.uri.clone())));
        }
        v.act(Action::Open(item.uri.clone()));
    }
}

#[derive(Default)]
pub struct Shelf<'a> {
    pub title: &'a str,
    /// The name of the entity the shelf is about, and the words around it. They take the place of the title.
    pub about: Option<(&'a str, &'a str)>,
    pub subtitle: Option<&'a str>,
    /// Where "Show all" leads.
    pub all: Option<Location>,
    /// Other words for "Show all". It stands there without a title too.
    pub all_label: Option<&'static str>,
}

fn heading(ui: &mut Ui, v: &mut View, id: Id, area: Rect, shelf: &Shelf) {
    let mut room = area.width();
    if let Some(all) = &shelf.all {
        let label = shelf.all_label.unwrap_or(t("Show all"));
        let text = v.text(ui, label, Text::SmallBold);
        let end = if shelf.about.is_some() { 8. } else { 0. };
        let place = Rect::from_min_size(area.max - text.size - vec2(end, 2.), text.size);
        let link = super::all_link(ui, v, id.with("all"), place, label, &text);
        if link.rested && all.route == Route::Recents {
            v.act(Action::Want(Query::Recents(v.local.feed_filter)));
        }
        if link.clicked {
            v.act(Action::Go(all.clone()));
        }
        room -= place.width() + 16.;
    }
    let title = v.fit(ui, shelf.about.map_or(shelf.title, |(name, _)| name), Text::TitleSmall, room);
    let at = vec2(area.min.x, area.max.y - title.size.y);
    if let Some(sub) = shelf.about.map(|(_, words)| words).or(shelf.subtitle) {
        let style = if shelf.about.is_some() { Text::Marginal } else { Text::Small };
        let sub = v.fit(ui, sub, style, room);
        let gap = if shelf.about.is_some() { 2. } else { 0. };
        ui.painter().text(at - vec2(0., sub.size.y + gap), &sub, DARK.subdued);
    }
    ui.painter().text(at, &title, DARK.text);
    if let Some(all) = &shelf.all {
        let place = Rect::from_min_size(at, title.size);
        v.mark(ui, "shelf-title", place);
        let r = ui.interact(id.with("title"), place, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
            ui.painter().line(vec2(place.min.x, place.max.y), place.max, 2., DARK.text);
        }
        if r.clicked {
            v.act(Action::Go(all.clone()));
        }
    }
}

fn arrow(ui: &mut Ui, v: &mut View, id: Id, at: Vec2, next: bool) -> bool {
    let area = Rect::from_center_size(at, Vec2::splat(32.));
    let key = id.with(("arrow", next));
    let r = ui.interact(key, area, Sense::Click);
    let (icon, label, mark) = if next {
        (Icon::ChevronRight, t("Next"), "shelf-next")
    } else {
        (Icon::ChevronLeft, t("Previous"), "shelf-previous")
    };
    let back = if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
        ELEVATED.highlight
    } else {
        ELEVATED.base
    };
    ui.painter().shadow(area, 16., 8., *SHADOW);
    ui.painter().fill(area, Corner::Circular(16.), back);
    ui.painter().icon(at, 16., icon, DARK.text);
    v.tip(ui, &r, label);
    v.mark(ui, mark, area);
    r.clicked
}

fn step(ui: &mut Ui, id: Id, index: usize, count: usize, cols: usize) -> Option<usize> {
    if !ui.ctx.shows_focus(id.with(index)) {
        return None;
    }
    let input = &mut ui.ctx.input;
    let next = if input.take_key(Key::Left) {
        index.saturating_sub(1)
    } else if input.take_key(Key::Right) {
        index + 1
    } else if cols > 0 && input.take_key(Key::Up) {
        index.saturating_sub(cols)
    } else if cols > 0 && input.take_key(Key::Down) {
        index + cols
    } else if input.take_key(Key::Home) {
        0
    } else if input.take_key(Key::End) {
        count - 1
    } else {
        return None;
    };
    let next = next.min(count - 1);
    ui.ctx.focus_with_keys(id.with(next));
    Some(next)
}

fn home_step(ui: &mut Ui, id: Id, i: usize, count: usize, item: &EntityCard) -> Option<usize> {
    let row = id.with(i);
    let button = ui.make_id(("card play", row.0));
    if ui.ctx.shows_focus(button) {
        if ui.ctx.input.take_key(Key::Left) {
            ui.ctx.focus_with_keys(row);
        }
        return None;
    }
    if !ui.ctx.shows_focus(row) {
        return None;
    }
    let input = &mut ui.ctx.input;
    let next = if input.take_key(Key::Down) {
        (i + 1).min(count - 1)
    } else if input.take_key(Key::Up) {
        i.saturating_sub(1)
    } else if input.take_key(Key::Home) {
        0
    } else if input.take_key(Key::End) {
        count - 1
    } else {
        if input.take_key(Key::Right) && playable(item) {
            ui.ctx.focus_with_keys(button);
        }
        return None;
    };
    ui.ctx.focus_with_keys(id.with(next));
    Some(next)
}

/// Carousel. Keep focus and scroll position tied to the item, not its animated x coordinate.
pub fn shelf(ui: &mut Ui, v: &mut View, id: impl Hash, shelf: &Shelf, items: &[EntityCard]) {
    carousel(ui, v, id, shelf, items, space::looser(v.narrow), Extra::None)
}

/// Something as wide as two cards in front of them: draws it into the place it gets.
type Lead<'a> = &'a mut dyn FnMut(&mut Ui, &mut View, Rect);

/// A shelf that begins with something larger, `side` away from the edges.
pub(crate) fn led_shelf(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    shelf: &Shelf,
    items: &[EntityCard],
    side: f32,
    lead: Lead,
) {
    carousel(ui, v, id, shelf, items, side, Extra::Lead(lead))
}

/// What sets a shelf apart from the usual one.
enum Extra<'a> {
    None,
    /// A picture beside the title, on Home.
    Art(&'a ImageSet),
    Lead(Lead<'a>),
}

/// Height of the first card of a line-up, and the room above it.
const LEAD: (f32, f32) = (272., 12.);

pub(crate) fn home_shelf(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    shelf: &Shelf,
    items: &[EntityCard],
    side: f32,
    art: &ImageSet,
) {
    carousel(ui, v, id, shelf, items, side, Extra::Art(art))
}

/// As tall as the tallest card. Kept, because it is needed also when the shelf is out of view.
pub(crate) fn row_height(ui: &mut Ui, v: &View, id: Id, items: &[EntityCard], wide: f32) -> f32 {
    let id = id.with("height");
    let letters = items.iter().map(|item| item.title.len()).sum();
    let row = Row { of: items.as_ptr() as usize, count: items.len(), letters, wide, narrow: v.narrow, height: 0. };
    let kept: Row = ui.ctx.get(id);
    if (Row { height: 0., ..kept }) == row {
        return kept.height;
    }
    let side = wide - 2. * PAD;
    let words = items.iter().map(|item| Words::new(ui, v, item, side).height()).fold(0., f32::max);
    ui.ctx.set(id, Row { height: wide + words, ..row });
    wide + words
}

/// The cards a row was measured with.
#[derive(Clone, Copy, Default, PartialEq)]
struct Row {
    of: usize,
    count: usize,
    letters: usize,
    wide: f32,
    narrow: bool,
    height: f32,
}

/// How far the edges of a carousel fade where it goes on.
const FADE: f32 = 120.;

/// Lets a carousel fade out to the opacity `rest` at the `ends`, left and right, behind which it goes on.
pub(crate) fn edge_mask(ui: &mut Ui, area: Rect, ends: (bool, bool), rest: f32) -> u32 {
    // The clip cuts off the part of the ramp below `rest`.
    let beyond = FADE * rest / (1. - rest);
    let side = |on: bool| if on { FADE + beyond } else { 0. };
    let mut faded = area.expand2(vec2(0., area.height()));
    faded.min.x -= if ends.0 { beyond } else { PAD };
    faded.max.x += if ends.1 { beyond } else { PAD };
    let feather = rust_glass::paint::Feather { left: side(ends.0), right: side(ends.1), ..Default::default() };
    ui.painter().add_mask(faded, 0., false, feather)
}

fn carousel(ui: &mut Ui, v: &mut View, id: impl Hash, shelf: &Shelf, items: &[EntityCard], side: f32, extra: Extra) {
    let (art, mut lead) = match extra {
        Extra::None => (None, None),
        Extra::Art(art) => (Some(art), None),
        Extra::Lead(lead) => (None, Some(lead)),
    };
    let before = if lead.is_some() { 2 } else { 0 };
    if items.is_empty() && before == 0 {
        return;
    }
    let id = ui.make_id(("shelf", id));
    let width = ui.available_width();
    let panel = ui.clip.width().max(width);
    let wide = pitch(panel);
    let head = if shelf.title.is_empty() && shelf.all_label.is_none() { 0. } else { 56. };
    let mut tall = row_height(ui, v, id, items, wide);
    if before > 0 {
        tall = tall.max(LEAD.0 + LEAD.1);
    }
    let area = ui.allocate(vec2(width, head + tall));
    ui.space(space::looser(v.narrow));
    if !area.intersects(&ui.clip) {
        // Velocity-aware look-ahead in the page scroll direction so upcoming shelves are sharp before entering view.
        let (before, after) =
            v.pictures.scroll_ahead(Id::new("page-scroll"), v.scroll.top, ui.clip.height(), ui.ctx.time);
        let band =
            Rect { min: vec2(ui.clip.min.x, ui.clip.min.y - before), max: vec2(ui.clip.max.x, ui.clip.max.y + after) };
        if area.intersects(&band) {
            let side = Vec2::splat(wide - 2. * PAD);
            for item in items.iter().take((width / wide).ceil() as usize + 2) {
                v.pictures.ahead(ui.ctx, &item.images, side);
            }
        }
        return;
    }
    v.mark(ui, "shelf", area);
    if head > 0. {
        let mut title = rect(area.min.x + side, area.min.y, width - side * 2., head - 8.);
        if let Some(art) = art.filter(|images| !images.sources.is_empty()) {
            let cover = Rect::from_min_size(title.min, Vec2::splat(48.));
            picture(ui, v, cover, art, UriKind::Episode, Shape::Square(*radius::BASE));
            v.mark(ui, "shelf-header-image", cover);
            title.min.x += 60.;
        }
        heading(ui, v, id, title, shelf);
    }
    let row = rect(area.min.x, area.min.y + head, width, area.height() - head);
    v.mark(ui, "carousel-scroller", row);
    let viewport = width - 2. * (side - PAD);
    let page = (viewport / wide).floor().max(1.);
    let end = ((items.len() + before) as f32 * wide - viewport).max(0.);
    let mut offset = ui.ctx.get::<f32>(id);
    glide(ui, id, row, [true, false], &mut offset, end);
    ui.ctx.set(id, offset);
    let rest = glide_target(ui.ctx, id);
    let mut target = rest;
    let start = row.min.x + side - PAD - offset;
    let start = start + before as f32 * wide;
    let first = ((row.min.x - start) / wide).floor().max(0.) as usize;
    let last = (((row.max.x - start) / wide).ceil().max(0.) as usize).min(items.len());
    let (clip, mask) = (ui.clip, ui.mask);
    ui.clip = clip.intersect(row);
    if art.is_some() {
        ui.mask = edge_mask(ui, row, (offset > 0.5, offset < end - 0.5), 0.3);
    }
    if let Some(lead) = &mut lead {
        // It has no room of its own around it, so its edges stand where those of the pictures do.
        let place = rect(start - 2. * wide + PAD, row.min.y + LEAD.1, 2. * (wide - PAD), row.height() - LEAD.1);
        lead(ui, v, place);
    }
    let mut pending = ui.ctx.get::<Option<usize>>(id);
    for (i, item) in items.iter().enumerate().take(last).skip(first) {
        let place = rect(start + i as f32 * wide, row.min.y, wide, row.height());
        draw(ui, v, id.with(i), place, item);
        let next =
            if art.is_some() { home_step(ui, id, i, items.len(), item) } else { step(ui, id, i, items.len(), 0) };
        if let Some(next) = next {
            pending = Some(next);
            let left = (next + before) as f32 * wide;
            target = target.min(left).max(left + wide - viewport.max(wide));
        }
    }
    // Horizontal carousel look-ahead so clicking Next or scrolling sideways shows instant covers.
    let card_side = Vec2::splat(wide - 2. * PAD);
    for item in items.iter().skip(last).take(6) {
        v.pictures.aside(ui.ctx, &item.images, card_side);
    }
    for item in items.iter().take(first).rev().take(2) {
        v.pictures.aside(ui.ctx, &item.images, card_side);
    }
    if let Some(next) = pending {
        if next < items.len() && ui.ctx.shows_focus(id.with(next)) && !(first..last).contains(&next) {
            ui.focusable(id.with(next));
        } else {
            pending = None;
        }
    }
    ui.ctx.set(id, pending);
    ui.clip = clip;
    ui.mask = mask;
    if end > 0. && ui.pointer_in(row) {
        let y = row.min.y + wide / 2.;
        if offset > 0. && arrow(ui, v, id, vec2(row.min.x + 20., y), false) {
            target -= page * wide;
        }
        if offset < end && arrow(ui, v, id, vec2(row.max.x - 20., y), true) {
            target += page * wide;
        }
    }
    let target = target.clamp(0., end);
    if target != rest {
        glide_to(ui.ctx, id, target);
    }
}

/// A row is as tall as its tallest card. Unknown rows count as cards with one line for each text until they reach the
/// viewport.
#[derive(Default)]
struct Grid {
    key: (usize, u32, bool),
    heights: Heights,
    /// The cards each row was measured with.
    cards: HashMap<usize, u64>,
}

impl Grid {
    /// Notes the height of a row. Other cards in a known row mean another list, of which nothing is known. `cards` is
    /// `None` while some of them are on their way.
    fn measure(&mut self, row: usize, cards: Option<u64>, rows: usize, stride: f32, height: f32) -> bool {
        let before = cards.and_then(|cards| self.cards.insert(row, cards));
        let other = before.is_some() && before != cards;
        if other {
            self.heights = Heights::default();
            self.cards = cards.map(|cards| (row, cards)).into_iter().collect();
        }
        self.heights.measure(row, rows, stride, height);
        other
    }
}

/// The grids drawn last. A page comes back to the place it was left at, so the heights above that place have to
/// outlive the state of the widgets, which goes after some minutes.
#[derive(Default)]
pub(crate) struct Grids(Vec<(Id, Grid)>);

impl Grids {
    const KEPT: usize = 64;

    fn take(&mut self, id: Id, key: (usize, u32, bool)) -> Grid {
        let known = self.0.iter().position(|(at, _)| *at == id).map(|i| self.0.remove(i).1);
        known.filter(|grid| grid.key == key).unwrap_or(Grid { key, ..Grid::default() })
    }

    fn keep(&mut self, id: Id, grid: Grid) {
        if self.0.len() >= Self::KEPT {
            self.0.remove(0);
        }
        self.0.push((id, grid));
    }
}

/// Like [`grid_with`], for the finite grids: a page of a shelf, and shelves without a carousel.
pub fn grid<T: Borrow<EntityCard>>(ui: &mut Ui, v: &mut View, count: usize, of: impl Fn(usize) -> Option<T>) {
    let side = space::content(ui.available_width()) - PAD;
    grid_with(ui, v, count, side, 24., of);
}

/// Cards in rows, `side` away from the edges, with `gap` between the rows. Returns which of them were in view.
pub fn grid_with<T: Borrow<EntityCard>>(
    ui: &mut Ui,
    v: &mut View,
    count: usize,
    side: f32,
    gap: f32,
    of: impl Fn(usize) -> Option<T>,
) -> std::ops::Range<usize> {
    if count == 0 {
        return 0..0;
    }
    let width = ui.available_width();
    let cols = columns(width - side * 2.);
    let wide = (width - side * 2.) / cols as f32;
    let height = wide + 54. + gap;
    let rows = count.div_ceil(cols);
    let id = ui.next_id();
    let key = (count, width.to_bits(), v.narrow);
    let mut sizes = v.local.grids.take(id, key);
    let origin = ui.next_pos();
    let viewport = ui.clip.intersect(ui.ctx.screen);
    let first = sizes.heights.first(viewport.min.y - origin.y, rows, height);
    let mut row = first;
    let mut pending = ui.ctx.get::<Option<usize>>(id);
    let mut items = Vec::new();
    while row < rows {
        let y = origin.y + sizes.heights.top(row, height);
        if y >= viewport.max.y {
            break;
        }
        items.clear();
        for i in row * cols..((row + 1) * cols).min(count) {
            if let Some(item) = of(i) {
                items.push((i, item));
            }
        }
        let words = items.iter().map(|(_, item)| Words::new(ui, v, item.borrow(), wide - 2. * PAD).height());
        let tall = if items.is_empty() { height - gap } else { wide + words.fold(0., f32::max) };
        if !items.is_empty() {
            let mut cards = std::hash::DefaultHasher::new();
            items.iter().for_each(|(_, item)| item.borrow().uri.hash(&mut cards));
            let whole = items.len() == cols.min(count - row * cols);
            if sizes.measure(row, whole.then(|| cards.finish()), rows, height, tall + gap) {
                ui.ctx.request_repaint();
            }
        }
        for (i, item) in &items {
            let (i, item) = (*i, item.borrow());
            let place = rect(origin.x + side + (i % cols) as f32 * wide, y, wide, tall);
            draw(ui, v, id.with(i), place, item);
            if v.marks.is_some() && matches!(v.app.page().route, gravify_state::Route::Search { .. }) {
                v.mark(ui, format!("search-category-card-{i}"), place);
            }
            if let Some(next) = step(ui, id, i, count, cols) {
                pending = Some(next);
            }
        }
        row += 1;
    }
    let visible = first..row;
    // Velocity-aware look-ahead for cards in grid rows just above and below the viewport.
    let (before_px, after_px) = v.pictures.scroll_ahead(id, v.scroll.top, viewport.height(), ui.ctx.time);
    let ahead_before = (before_px / height.max(1.)).ceil() as usize;
    let ahead_after = (after_px / height.max(1.)).ceil() as usize;
    let card_side = Vec2::splat((wide - 2. * PAD).max(1.));
    let pre_start = first.saturating_sub(ahead_before) * cols;
    let pre_end = (first * cols).min(count);
    for i in pre_start..pre_end {
        if let Some(item) = of(i) {
            v.pictures.ahead(ui.ctx, &item.borrow().images, card_side);
        }
    }
    let post_start = (row * cols).min(count);
    let post_end = ((row + ahead_after).min(rows) * cols).min(count);
    for i in post_start..post_end {
        if let Some(item) = of(i) {
            v.pictures.ahead(ui.ctx, &item.borrow().images, card_side);
        }
    }
    let area = ui.allocate(vec2(width, sizes.heights.top(rows, height) - gap));
    v.mark(ui, "grid-container", area.shrink2(vec2(side, 0.)));
    // Give the scroll area an offscreen focus target without fetching that row.
    if let Some(next) = pending {
        let row = next / cols;
        if next < count && ui.ctx.shows_focus(id.with(next)) && !visible.contains(&row) {
            ui.focusable(id.with(next));
            let target = rect(area.min.x, area.min.y + sizes.heights.top(row, height), width, height);
            ui.interact(id.with(next), target, Sense::Hover);
        } else {
            pending = None;
        }
    }
    ui.ctx.set(id, pending);
    v.local.grids.keep(id, sizes);
    (first * cols).min(count)..(row * cols).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_below_a_title_says_what_the_kind_calls_for() {
        let card = |kind| EntityCard { kind, subtitle: "Mira".into(), ..Default::default() };
        assert_eq!(line(&card(UriKind::Playlist)), "By Mira");
        assert_eq!(
            line(&EntityCard { description: "Songs for rain".into(), ..card(UriKind::Playlist) }),
            "Songs for rain"
        );
        assert_eq!(line(&card(UriKind::Album)), "Mira");
        assert_eq!(line(&EntityCard { year: Some(1959), ..card(UriKind::Album) }), "1959 • Mira");
        let book = EntityCard { releases: Some("2027-10-14T00:00:00Z".into()), ..card(UriKind::Audiobook) };
        assert_eq!(line(&book), "Releases on October 14, 2027 • Mira");
        assert_eq!(line(&card(UriKind::Audiobook)), "Mira");
        assert_eq!(line(&card(UriKind::User)), "Profile", "a username is not shown");
        assert_eq!(line(&card(UriKind::Genre)), "");
    }

    #[test]
    fn the_words_of_playlists_end_before_the_edge_of_the_cover() {
        assert_eq!((words_room(UriKind::Playlist, 174.), words_room(UriKind::Album, 174.)), (162., 174.));
    }

    #[test]
    fn section_cover_widths_and_home_pitches() {
        for (width, cover, carousel) in [(416., 180., 178.), (568., 163., 178.), (1048., 181., 196.)] {
            let grid = width - 2. * (space::content(width) - PAD);
            assert_eq!((grid / columns(grid) as f32 - 2. * PAD).round(), cover);
            assert_eq!(pitch(width).round(), carousel);
        }
    }

    #[test]
    fn measured_rows_stay_while_width_and_cards_are_the_same() {
        let (id, key) = (Id::new("grid"), (100, 800f32.to_bits(), false));
        let mut kept = Grids::default();
        let mut grid = kept.take(id, key);
        assert!(!grid.measure(3, Some(7), 20, 250., 272.));
        kept.keep(id, grid);
        let mut grid = kept.take(id, key);
        assert_eq!(grid.heights.top(20, 250.), 5022.);
        assert!(!grid.measure(3, Some(7), 20, 250., 272.), "the same cards");
        assert!(!grid.measure(3, None, 20, 250., 272.), "some of them were dropped from memory");
        assert!(grid.measure(3, Some(8), 20, 250., 250.), "other cards");
        assert_eq!(grid.heights.top(20, 250.), 5000.);
        grid.measure(3, Some(8), 20, 250., 300.);
        kept.keep(id, grid);
        assert_eq!(kept.take(id, (100, 900f32.to_bits(), false)).heights.top(20, 250.), 5000., "another width");
        for i in 0..200 {
            kept.keep(Id::new(i), Grid::default());
        }
        assert_eq!(kept.0.len(), Grids::KEPT);
    }

    #[test]
    fn wrapped_rows_preserve_virtual_offsets_and_can_shrink_again() {
        let mut heights = super::super::Heights::default();
        assert_eq!(heights.first(5000., 10000, 250.), 20);
        heights.measure(1, 10000, 250., 272.);
        assert_eq!(heights.first(5000., 10000, 250.), 19);
        assert_eq!(heights.top(10000, 250.), 2500022.);
        heights.measure(1, 10000, 250., 250.);
        assert_eq!(heights.top(10000, 250.), 2500000.);
    }
}
