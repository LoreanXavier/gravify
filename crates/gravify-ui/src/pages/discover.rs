//! Controls shared by Home, Browse and Search.
use crate::menus::Subject;
use crate::theme::{radius, Text, CHIP_FOCUS, DARK, ELEVATED, LIGHT, TINTED};
use crate::widgets::{self, Shape};
use crate::words::t;
use crate::{Icon, View};
use gravify_model::{EntityCard, UriKind};
use gravify_state::{Action, Change, Command, Location, Query};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{glide, glide_to};
use std::sync::Arc;

pub(super) fn side(width: f32) -> f32 {
    crate::theme::space::content(width)
}

pub(super) struct Filter<'a> {
    pub label: &'a str,
    pub on: bool,
    pub child: bool,
    pub to: Location,
}

pub(super) fn chips(ui: &mut Ui, v: &mut View, area: Rect, filters: &[Filter], replace: bool) {
    let key = ui.make_id("chip scroll");
    let mut offset = ui.ctx.try_get::<f32>(key).unwrap_or_default();
    let clip = ui.clip;
    ui.clip = clip.intersect(area.expand(8.0));
    let mask = ui.mask;
    let mut full_width = 0.;
    let mut selected = None;
    for (i, f) in filters.iter().enumerate() {
        let child = f.child && !ui.ctx.shows_focus(key.with(i));
        let width = v.text(ui, f.label, Text::Small).size.x + if child { 12. } else { 24. };
        if replace && f.on {
            selected = Some((full_width, full_width + width, area.width()));
        }
        full_width += width + 8.;
    }
    // glide rounds its offset to a physical pixel. Compare the arrows against the same endpoint.
    let ppp = ui.ctx.pixels_per_point;
    let max = ((full_width - 8. - area.width()).max(0.) * ppp).round() / ppp;
    // Reveal the selected search filter on entry and resize, then let the user scroll away.
    let last = key.with("selected");
    if let Some((left, right, width)) = selected {
        if ui.ctx.try_get(last) != selected {
            if left < offset + 32. || right > offset + width - 32. {
                offset = ((left + right - width) * 0.5).clamp(0., max);
            }
            ui.ctx.set(last, (left, right, width));
        }
    }
    ui.interact(key, area, Sense::Hover);
    glide(ui, key, area, [true, false], &mut offset, max);
    let mut x = area.min.x - offset;
    let feather = Feather {
        left: if offset > 0. { 120. } else { 0. },
        right: if offset < max { 120. } else { 0. },
        ..Default::default()
    };
    ui.mask = ui.painter().add_mask(area.expand(8.), 0., false, feather);
    let scroller = if replace { area.expand(8.) } else { area.expand2(vec2(8., 10.)) };
    v.mark(ui, "carousel-scroller", scroller);
    let (mut drag, mut delta) = (0., 0.);
    let mut dragged = ui.ctx.try_get::<bool>(key.with("drag")).unwrap_or(false);
    for (i, filter) in filters.iter().enumerate() {
        let text = v.text(ui, filter.label, Text::Small);
        let id = key.with(i);
        let focus = ui.ctx.shows_focus(id);
        let child = filter.child && !focus;
        let width = text.size.x + if child { 12.0 } else { 24.0 };
        let place = rect(x, area.center().y - 16.0, width, 32.0);
        if let Some(node) = ui.access(id, Role::CheckBox, place) {
            if filter.child && i > 0 {
                node.label(format!("{} {}", filters[i - 1].label, filter.label));
            } else {
                node.label(filter.label);
            }
            node.toggled(filter.on);
        }
        ui.focusable(id);
        let r = ui.interact(id, place, Sense::Click);
        if r.pressed {
            dragged = false;
        }
        if r.held && r.pointer.is_some_and(|p| (p.x - ui.ctx.input.press_origin.x).abs() > 4.0) {
            dragged = true;
            drag -= r.delta.x;
        }
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let palette = if filter.on { *LIGHT } else { *TINTED };
        let color = if r.held {
            palette.press
        } else if r.hovered || focus {
            palette.highlight
        } else {
            palette.base
        };
        if child {
            let before = ui.clip;
            ui.clip.min.x = ui.clip.min.x.max(x - 22.0);
            let behind = rect(x - 48.0, place.min.y, width + 48.0, 32.0);
            let fade = ui.painter().add_mask(
                rect(x - 26., behind.min.y, width + 26., 32.),
                0.,
                false,
                Feather { left: 26., ..Default::default() },
            );
            ui.painter().with_mask(fade, |p| p.fill(behind, 16., color));
            ui.clip = before;
        } else {
            ui.painter().fill(place, 16.0, color);
        }
        if focus {
            ui.painter().stroke(place.expand(3.0), 19.0, 2.0, CHIP_FOCUS);
            if x < area.min.x {
                delta = x - area.min.x;
            }
            if place.max.x > area.max.x {
                delta = place.max.x - area.max.x;
            }
        }
        let at = vec2(x + if child { 0.0 } else { 12.0 }, place.center().y - text.size.y / 2.0);
        ui.painter().text(at, &text, palette.text);
        v.mark(ui, "chip", place);
        if v.marks.is_some() {
            if let gravify_state::Route::Search { category, .. } = &filter.to.route {
                v.mark(ui, format!("search-chip-{}", category.map_or("all", |c| c.segment())), place);
            }
        }
        v.mark(ui, filter.label, place);
        if r.clicked && (!dragged || focus) {
            v.act(if replace { Action::Replace(filter.to.clone()) } else { Action::Go(filter.to.clone()) });
        }
        x += width + 8.0;
    }
    ui.ctx.set(key.with("drag"), dragged);
    ui.mask = mask;
    for (right, show) in [(false, offset > 0.0), (true, offset < max)] {
        if !show {
            continue;
        }
        let (cx, icon, name, tip) = if right {
            (area.max.x - 8.0, Icon::ChevronRight, "carousel-next-button", t("Next"))
        } else {
            (area.min.x + 8.0, Icon::ChevronLeft, "carousel-prev-button", t("Previous"))
        };
        let center = vec2(cx, area.center().y);
        let arrow = Rect::from_center_size(center, Vec2::splat(32.0));
        ui.painter().fill(arrow, 16.0, ELEVATED.highlight);
        if widgets::icon_button(ui, v, name, center, icon, 16.0, false, true, tip).clicked {
            delta = (area.width() - 64.0).max(32.0) * if right { 1.0 } else { -1.0 };
        }
        v.mark(ui, name, arrow);
    }
    if delta != 0. {
        glide_to(ui.ctx, key, offset + delta);
    }
    if drag != 0. {
        offset = (offset + drag).clamp(0., max);
        ui.ctx.request_repaint();
    }
    ui.ctx.set(key, offset);
    ui.clip = clip;
}

pub(super) fn entity(ui: &mut Ui, v: &mut View, id: Id, area: Rect, card: &EntityCard) -> Response {
    ui.focusable(id);
    let mut r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    crate::menus::drag(ui, &r, || subject(card));
    if ui.ctx.dragged_id() == Some(id) {
        r.clicked = false;
    }
    if !card.uri.is_liked_songs() && card.uri.as_str() != gravify_model::YOUR_EPISODES_URI {
        if r.secondary_clicked {
            v.open_menu(ui, subject(card));
        } else {
            v.menu_on(ui, &r, &card.uri, &card.title, None);
        }
    }
    if let Some(node) = ui.access(id, Role::Link, area) {
        node.label(&*card.title);
    }
    r
}

pub(super) fn subject(card: &EntityCard) -> Subject {
    let mut about = Subject::one(&card.uri, &card.title, None);
    if let Some(track) = &card.track {
        about.artists = track.artists.clone();
        about.album = track.album.as_ref().map(|a| a.uri.clone());
    }
    about.played = card.episode.as_ref().map(|e| e.finished);
    about
}

pub(super) fn current(v: &View, card: &EntityCard) -> bool {
    let player = &v.app.player;
    player.context.as_ref().is_some_and(|c| c.uri == card.uri)
        || player.playing.as_ref().is_some_and(|p| p.item.uri() == &card.uri)
}

pub(super) fn playable(card: &EntityCard) -> bool {
    !matches!(card.kind, UriKind::Author | UriKind::User | UriKind::Genre | UriKind::Section)
        && card.track.as_ref().is_none_or(|t| t.playable)
        && card.episode.as_ref().is_none_or(|e| e.playable)
}

pub(super) fn play(v: &mut View, card: &EntityCard) {
    if !playable(card) {
        return;
    }
    let uri = card.uri.clone();
    v.act(if current(v, card) {
        Action::TogglePlay
    } else if matches!(card.kind, UriKind::Episode | UriKind::Track | UriKind::Chapter) {
        Action::Player(Command::PlayItems { context: None, items: Arc::from([uri]), start: 0, shuffle: None })
    } else {
        Action::Player(Command::PlayContext { uri, start: None, shuffle: None })
    });
}

/// Save and more.
pub(super) fn actions(ui: &mut Ui, v: &mut View, id: Id, card: &EntityCard, right: Vec2) {
    actions_sized(ui, v, id, card, right - vec2(16., 0.), 20., true);
}

/// The same with the middle of the save button, the size of the signs and, without `rest`, the second one hidden.
pub(super) fn actions_sized(ui: &mut Ui, v: &mut View, id: Id, card: &EntityCard, save: Vec2, px: f32, rest: bool) {
    let at = save;
    let saved = v.app.store.saved.get(&card.uri);
    if saved.is_none() {
        v.act(Action::Want(Query::Saved(Arc::from([card.uri.clone()]))));
    }
    let on = saved.unwrap_or(false);
    let tip = if on { t("Remove from Your Library") } else { t("Save to Your Library") };
    let save = widgets::save_button(ui, v, id.with("save"), at, px, (&card.uri, on), true, tip);
    v.mark(ui, "save-button", save.rect);
    if save.clicked {
        v.act(Action::Do(Change::Save { uris: Arc::from([card.uri.clone()]), to: !on }));
    }
    let opacity = ui.opacity;
    if !rest {
        ui.opacity = 0.;
    }
    let menu = widgets::icon_button(
        ui,
        v,
        id.with("more"),
        at - vec2(40., 0.),
        Icon::More,
        px,
        false,
        true,
        t("More options"),
    );
    ui.opacity = opacity;
    if rest {
        v.mark(ui, "discover-more", menu.rect);
    }
    if menu.clicked {
        v.open_menu(ui, subject(card));
    }
}

pub(super) fn media(ui: &mut Ui, v: &mut View, place: Rect, item: &EntityCard) {
    let id = ui.make_id(("media", &item.uri, place.min.x.to_bits()));
    let r = entity(ui, v, id, place, item);
    if r.clicked {
        v.act(Action::Open(item.uri.clone()));
    }
    let cover = rect(place.min.x, place.min.y, place.width(), place.height() - 56.);
    widgets::picture(
        ui,
        v,
        cover,
        &item.images,
        widgets::Blank::of(&item.uri, item.kind),
        Shape::Square(*radius::CARD),
    );
    let title = v.pretty(ui, &item.title, Text::Body, place.width(), 2);
    ui.painter().text(vec2(place.min.x, cover.max.y + 8.), &title, DARK.text);
    if (r.hovered || r.focused) && playable(item) {
        let playing = current(v, item) && v.app.player.is_playing.get();
        if widgets::play_button(ui, v, id.with("play"), cover.max - Vec2::splat(24.), 40., playing).clicked {
            play(v, item);
        }
    }
    v.mark(ui, "card-image", cover);
}

pub(super) fn heading(ui: &mut Ui, v: &mut View, title: &str, margin: f32, to: Option<Location>) {
    let top = ui.allocate(vec2(ui.available_width(), 48.)).shrink2(vec2(margin, 0.));
    let room = top.width() - if to.is_some() { 80. } else { 0. };
    let label = v.fit(ui, title, Text::TitleSmall, room.max(1.));
    let at = vec2(top.min.x, top.max.y - label.size.y);
    ui.painter().text(at, &label, DARK.text);
    v.mark(ui, "rich-title-row-shelf-header", top);
    if let Some(to) = to {
        let link = t("Show all");
        let text = v.text(ui, link, Text::SmallBold);
        let area = Rect::from_min_size(top.max - text.size - vec2(8., 1.), text.size);
        let id = ui.make_id(("all", &to));
        let all = widgets::show_all(ui, v, id, area, link, &text);
        v.mark(ui, link, area);
        let name = Rect::from_min_size(at, label.size);
        let title = ui.interact(id.with("title"), name, Sense::Click);
        if title.hovered {
            ui.ctx.cursor = Cursor::Pointer;
            widgets::underline(ui, name, DARK.text);
        }
        if all || title.clicked {
            v.act(Action::Go(to));
        }
    }
    ui.space(8.);
}
