//! Release feed and the narrow reading column shared with Recents.
use super::{music, people_header};
use crate::{
    menus::{drag, Subject},
    theme::{radius, Text, DARK, NOTICE, OVER_MEDIA, RAISED, TINTED},
    widgets::{self, Shape, TopBar},
    words::{t, told},
    Icon, View,
};
use gravify_model::{RgbColor, UriKind};
use gravify_state::{
    feeds::{Filter, Release},
    settings::Switch,
    Action, Location, Query, Route, Setting,
};
use rust_glass::prelude::*;

pub(super) fn column(ui: &Ui) -> Rect {
    let width = ui.available_width();
    let inner = (width - 2. * people_header::inset(width)).min(800. - 2. * people_header::inset(width));
    let pos = ui.next_pos();
    rect(pos.x + (width - inner) / 2., pos.y, inner, 0.)
}

pub(super) fn chips(ui: &mut Ui, v: &mut View, col: Rect, recents: bool) {
    let kinds = [Filter::Music, Filter::Podcasts];
    let names = [t("Music"), t(if recents { "Podcasts" } else { "Podcast & Shows" })];
    let active = kinds.iter().position(|kind| *kind == v.local.feed_filter);
    let at = vec2(col.min.x, ui.next_pos().y + 8.);
    let (next, _) = one_filter(ui, v, at, col.max.x, &names, active, |ui, v, i, area| {
        v.mark(ui, names[i], area);
        if recents {
            v.mark(ui, format!("recents-{}", names[i]), area);
        }
    });
    if next != active {
        v.local.feed_filter = next.map_or(Filter::All, |i| kinds[i]);
        v.local.feed_visible = 10;
        v.local.recents_open.clear();
        v.local.scroll_to = Some(0.);
        ui.ctx.request_repaint();
    }
    ui.space(CHIPS);
}

/// Filters of which one can be on. Then it stands alone behind a cross that takes it away. Returns the one that is on
/// from now on, and where they end below.
pub(super) fn one_filter(
    ui: &mut Ui,
    v: &mut View,
    start: Vec2,
    end: f32,
    names: &[&str],
    active: Option<usize>,
    mark: impl Fn(&mut Ui, &mut View, usize, Rect),
) -> (Option<usize>, f32) {
    let (mut at, mut next) = (start, active);
    if active.is_some() {
        let ground = Rect::from_min_size(at, Vec2::splat(32.));
        let shade = if ui.pointer_in(ground) { TINTED.highlight } else { TINTED.base };
        ui.painter().fill(ground, Corner::Circular(16.), shade);
        let clear = widgets::icon_button(
            ui,
            v,
            "clear",
            at + Vec2::splat(16.),
            Icon::Close,
            16.,
            false,
            true,
            t("Clear filters"),
        );
        v.mark(ui, "clear-filter", clear.rect);
        if clear.clicked {
            next = None;
        }
        at.x += 40.;
    }
    for (i, name) in names.iter().enumerate() {
        let on = active == Some(i);
        if active.is_some() && !on {
            continue;
        }
        if at.x > start.x && at.x + v.text(ui, name, Text::Small).size.x + 24. > end {
            at = vec2(start.x, at.y + 40.);
        }
        let r = widgets::chip(ui, v, ("filter", i), at, name, on);
        mark(ui, v, i, r.rect);
        v.mark(ui, "option", r.rect);
        if r.clicked {
            next = (!on).then_some(i);
        }
        at.x = r.rect.max.x + 8.;
    }
    (next, at.y + 32.)
}

/// From the top of the filters to the list, and to their lower edge.
const CHIPS: f32 = 88.;
const CHIPS_END: f32 = 40.;
/// So much higher than the window is the page at least.
const SHORT_PAGE: f32 = 40.;

fn banner(ui: &mut Ui, v: &mut View, col: Rect) {
    // White on this blue in every theme.
    let _blue = crate::theme::enter(crate::theme::Region::Media);
    let msg = t("Looking for the latest from creators you follow? Check the Music or Podcast feeds on Home");
    let text = v.wrapped(ui, msg, Text::Small, col.width() - 92., 6);
    let area = rect(col.min.x, col.min.y + 40., col.width(), text.size.y.max(24.) + 24.);
    ui.painter().fill(area, *radius::CARD, NOTICE);
    ui.painter().icon(vec2(area.min.x + 24., area.center().y), 24., Icon::Info, DARK.text);
    let at = vec2(area.min.x + 52., area.center().y - text.size.y / 2.);
    ui.painter().text(at, &text, DARK.text);
    for (label, facet) in [("Music", "music"), ("Podcast", "podcasts")] {
        let Some(i) = msg.find(t(label)) else { continue };
        let (x, y, h) = text.caret(i);
        let width = v.text(ui, t(label), Text::Small).size.x;
        let hit = rect(at.x + x, at.y + y, width, h);
        let id = ui.make_id(label);
        ui.focusable(id);
        let r = ui.interact(id, hit, Sense::Click);
        if !r.hovered {
            ui.painter().fill(rect(hit.min.x, hit.max.y - 3., hit.width(), 1.), 0., DARK.text);
        }
        ui.focus_ring(id, hit, *radius::BASE);
        v.mark(ui, format!("banner-{facet}"), hit);
        if r.clicked {
            v.act(Action::Go(Location::from(Route::Home).with("facet", facet)));
        }
    }
    let close = widgets::icon_button_in(
        ui,
        v,
        "dismiss",
        vec2(area.max.x - 24., area.center().y),
        Icon::Close,
        24.,
        false,
        true,
        t("Dismiss"),
        DARK.text,
    );
    if close.clicked {
        v.act(Action::Set(Setting::Switch(Switch::DismissBanner, true)));
    }
    v.mark(ui, "dismiss-banner", close.rect);
    v.mark(ui, "whats-new-banner", area);
    ui.space(area.height() + 40.);
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    let filter = v.local.feed_filter;
    v.act(Action::Want(Query::Releases(filter)));
    let stored = v.app.store.releases.view(&filter);
    widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
        let (start, view) = (ui.next_pos().y, ui.clip.height());
        let col = column(ui);
        if !v.app.settings.dismissed_following_banner {
            banner(ui, v, col);
        }
        ui.space(48.);
        let title = vec2(col.min.x, ui.next_pos().y);
        v.write(ui, title, t("What's New"), Text::TitleMedium, DARK.text);
        v.mark(ui, "whats-new-title", Rect::from_min_size(title, vec2(col.width(), 43.)));
        let subtitle = v.wrapped(
            ui,
            t("The latest releases from artists, podcasts, and shows you follow."),
            Text::Small,
            col.width(),
            3,
        );
        ui.painter().text(title + vec2(0., 43.), &subtitle, DARK.subdued);
        ui.space(51. + subtitle.size.y);
        if !matches!(stored, gravify_state::View::Failed(_)) {
            chips(ui, v, col, false);
        }
        let box_area = rect(col.min.x, ui.next_pos().y, col.width(), (ui.clip.max.y - ui.next_pos().y).max(260.));
        match stored {
            gravify_state::View::Waiting => {
                let top = ui.next_pos();
                let mut at = vec2(col.min.x, top.y);
                for _ in 0..2 {
                    at.y += placeholder(ui, v, at, Text::TitleSmall, 4., col.width()) + 16.;
                    let line = v.text(ui, "0", Text::Small).size.y;
                    let shade = rect(at.x, at.y, col.width(), 3. * line + 4. * 8.);
                    ui.painter().fill(shade, *radius::PANEL, TINTED.base);
                    for (n, letters) in [20., 50., 25.].into_iter().enumerate() {
                        let at = shade.min + vec2(8., 8. + n as f32 * (line + 8.));
                        placeholder(ui, v, at, Text::Small, letters, shade.width() - 16.);
                    }
                    at.y = shade.max.y + 16.;
                }
                let all = rect(col.min.x, top.y, col.width(), at.y - 16. - top.y);
                v.mark(ui, "whats-new-feed-loading-skeleton", all);
                widgets::slow(ui, v, box_area);
                ui.space(all.height());
            }
            gravify_state::View::Failed(_) => {
                // The words begin halfway down the page and carry no icon.
                let mut y = box_area.min.y.max(ui.clip.center().y);
                for (words, style, color) in [
                    (t("Something went wrong."), Text::TitleSmall, DARK.text),
                    (t("Check your internet connection and try again"), Text::Body, DARK.text),
                ] {
                    let style = style.style(v.narrow).wrap(col.width()).align(TextAlign::Center);
                    let text = ui.layout_text(words, &style);
                    ui.painter().text_centered(rect(col.min.x, y, col.width(), text.size.y), &text, color, 1.);
                    y += text.size.y + 8.;
                }
                let label = t("Try again");
                let half = v.text(ui, label, Text::SmallBold).size.x / 2. + 17.;
                let at = vec2(col.center().x - half, y + 8.);
                let r = widgets::button(ui, v, "retry", at, label, widgets::Fill::Outline, widgets::Size::Small);
                v.mark(ui, label, r.rect);
                if r.clicked {
                    v.act(Action::TryAgain);
                }
                ui.space(r.rect.max.y - box_area.min.y + 32.);
            }
            gravify_state::View::Ready(rows) if rows.is_empty() => {
                let (title, body) = match filter {
                    Filter::All => (
                        "We don't have any updates for you yet",
                        "When there's news, we'll post it here. Follow your favorite artists and podcasts to stay updated on them too.",
                    ),
                    Filter::Music => {
                        ("Nothing new in music", "Follow your favorite artists and we'll keep you updated on them.")
                    }
                    Filter::Podcasts => {
                        ("Nothing new in podcasts", "Follow your favorite podcasts and we'll keep you updated on them.")
                    }
                };
                // It begins right below the filters.
                ui.space(CHIPS_END - CHIPS);
                let top = ui.next_pos().y;
                ui.in_rect("empty", rect(col.min.x, top, col.width(), ui.ctx.screen.height() * 0.4), |ui| {
                    widgets::nothing_yet(ui, v, false, None, [t(title), t(body)], None);
                });
                let area = rect(col.min.x, top, col.width(), ui.ctx.screen.height() * 0.4);
                v.mark(ui, "empty-feed", area);
                ui.space(area.height() + 64.);
            }
            gravify_state::View::Ready(rows) => {
                let earlier = rows.iter().position(|r| !r.recent());
                let count = v.local.feed_visible.min(rows.len());
                for (i, item) in rows.iter().take(count).enumerate() {
                    if earlier == Some(i) || i == 0 && earlier.is_some() {
                        let at = vec2(col.min.x, ui.next_pos().y);
                        let label = t(if earlier == Some(i) { "Earlier" } else { "New" });
                        v.write(ui, at, label, Text::TitleSmall, DARK.text);
                        v.mark(ui, label, Rect::from_min_size(at, vec2(col.width(), 41.)));
                        ui.space(41.);
                    }
                    let width = col.width() + 16.;
                    let lines = measure(ui, v, item, width);
                    let area = rect(col.min.x - 8., ui.next_pos().y, width, lines.height);
                    if area.intersects(&ui.clip) {
                        ui.in_rect(("release", i), area, |ui| release(ui, v, item, area, &lines));
                        v.mark(ui, format!("release-{i}"), area);
                    }
                    ui.space(lines.height);
                }
                if count < rows.len() && ui.next_pos().y <= ui.clip.max.y + 1. {
                    v.local.feed_visible += 10;
                    ui.ctx.request_repaint();
                }
                v.mark(
                    ui,
                    "infinite-scroll-list",
                    rect(col.min.x - 8., box_area.min.y, col.width() + 16., ui.next_pos().y - box_area.min.y),
                );
            }
        }
        // A page with little on it can be scrolled a bit as well.
        let left = start + view + SHORT_PAGE - ui.next_pos().y;
        if left > 0. {
            ui.space(left);
        }
    });
}

/// Stands for a line of words as wide as so many zeros. Returns its height.
fn placeholder(ui: &mut Ui, v: &mut View, at: Vec2, style: Text, letters: f32, most: f32) -> f32 {
    let zero = v.text(ui, "0", style).size;
    let line = rect(at.x, at.y, (zero.x * letters).min(most), zero.y);
    widgets::skeleton(ui, line, *radius::PANEL);
    v.mark(ui, "placeholder", line);
    line.height()
}

/// From this width on the box of the cover is large and the text stands beside it.
const LARGE: f32 = 600.;

/// Height of the text and the buttons of a release, below each other. The first is what stands beside the cover.
struct Rows {
    head: f32,
    height: f32,
}

fn measure(ui: &mut Ui, v: &View, item: &Release, width: f32) -> Rows {
    let large = width >= LARGE;
    let episode = item.card.kind == UriKind::Episode;
    let room = (width - 24. - box_size(item, large).x - if large { 24. } else { 12. }).max(1.);
    let title = v.wrapped(ui, &item.card.title, Text::Body, room, if episode { 2 } else { 1 }).size.y;
    let head = title + 24.;
    let mut body = if episode { 0. } else { 22. };
    if episode {
        let room = if large { room } else { (width - 24.).max(1.) };
        if !item.description.is_empty() {
            body += v.wrapped(ui, &widgets::one_line(&item.description), Text::Small, room, 2).size.y
                + if large { 4. } else { 0. };
        }
    }
    // The numbers of an episode stand in one block with the buttons.
    let footer = if episode { 28. } else { 0. } + if large { 48. } else { 32. };
    let media = box_size(item, large).y + 4.;
    let height =
        if large { (head + 8. + body).max(media) + 16. + footer } else { head.max(media) + 8. + body + 16. + footer };
    Rows { head, height: 2. + 16. + height + 16. }
}

fn box_size(item: &Release, large: bool) -> Vec2 {
    // The box of a video stays wide without a wide picture.
    let video = item.card.episode.as_ref().is_some_and(|e| e.is_video);
    match (large, item.wide || video) {
        (true, _) => vec2(176., 99.),
        (false, true) => vec2(100., 56.25),
        (false, false) => Vec2::splat(56.25),
    }
}

/// The cover in a box of 16:9 with the colors of the cover beside it.
fn artwork(ui: &mut Ui, v: &mut View, item: &Release, area: Rect) {
    ui.painter().shadow(area.translate(vec2(0., 4.)), *radius::BASE, 60., crate::theme::shade(0.5));
    let square = Rect::from_center_size(area.center(), Vec2::splat(area.height()));
    let art = if item.wide { area } else { square };
    // Behind a picture that fills its box the ground would only show as a dark edge in a light theme.
    let ground = art.width() < area.width();
    if ground {
        let gray = (RgbColor::new(0x53, 0x53, 0x53), RgbColor::new(0x12, 0x12, 0x12));
        let (top, bottom) = item.shades.unwrap_or(gray);
        ui.painter().gradient(area, *radius::BASE, widgets::solid(top), widgets::solid(bottom), vec2(0., 1.));
    }
    let saved = ui.mask;
    ui.mask = ui.painter().add_mask(area, *radius::BASE, false, Default::default());
    let shape = Shape::Square(if ground { 0. } else { *radius::BASE });
    if ground {
        ui.painter().shadow(square.translate(vec2(0., 4.)), 0., 28., crate::theme::shade(0.8));
    }
    widgets::picture(ui, v, art, &item.card.images, item.card.kind, shape);
    ui.mask = saved;
    v.mark(ui, "entity-image", art);
}

fn release(ui: &mut Ui, v: &mut View, item: &Release, area: Rect, lines: &Rows) {
    let card = &item.card;
    let episode = card.kind == UriKind::Episode;
    let id = ui.make_id("release");
    ui.focusable(id);
    let row = ui.interact(id, area, Sense::Drag);
    ui.hand(&row);
    drag(ui, &row, || Subject::one(&card.uri, &card.title, None));
    ui.focus_ring(id, area, *radius::BASE);
    let body = Rect { min: area.min + vec2(0., 2.), max: area.max };
    let over = ui.pointer_in(area) || ui.ctx.shows_focus(id);
    if over {
        ui.painter().fill(body, *radius::CARD, RAISED.base);
    }
    // It also stays around the row under the pointer.
    widgets::row_line(ui, area);
    let large = area.width() >= LARGE;
    let media = Rect::from_min_size(area.min + vec2(12., 18.), box_size(item, large));
    artwork(ui, v, item, media);

    let (mut playing, mut play) = music::play(v, &card.uri);
    if episode && v.app.player.playing.as_ref().is_some_and(|p| p.item.uri() == &card.uri) {
        playing = v.app.player.is_playing.get();
        play = Action::TogglePlay;
    }
    // A click anywhere on a wide picture plays. The sign shows under the pointer, as on the rows of episodes.
    let on_picture = item.wide && item.playable && ui.pointer_in(media) && !ui.ctx.shows_focus(id);
    if on_picture {
        ui.painter().fill(media, crate::theme::cover_radius(*radius::BASE, media), OVER_MEDIA.base);
        let (icon, tip) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        let sign = widgets::art_play(ui, v, "art-play", media.center(), icon, 32., true, t(tip));
        v.mark(ui, "release-art-play", sign.rect);
        if sign.clicked || row.clicked {
            v.act(play.clone());
        }
    }
    let end = area.max.x - 12.;
    let x = media.max.x + if large { 24. } else { 12. };
    let head = vec2(x, media.min.y + if large { 0. } else { ((media.height() + 4. - lines.head) / 2.).max(0.) });
    let title = v.wrapped(ui, &card.title, Text::Body, (end - x).max(1.), if episode { 2 } else { 1 });
    widgets::linked_text(ui, v, "title", head, &card.title, Text::Body, DARK.text, &title, &card.uri);
    v.mark(ui, "release-title", Rect::from_min_size(head, title.size));
    let mut at = head + vec2(0., title.size.y + 4.);
    for (i, (name, to)) in item.creators.iter().enumerate() {
        if i > 0 {
            at.x += v.write(ui, at, ", ", Text::Small, DARK.subdued).x;
        }
        let room = (end - at.x).max(0.);
        let size = match to {
            Some(to) => widgets::link(ui, v, ("creator", i), at, name, Text::Small, DARK.text, room, to),
            None => {
                let text = v.fit(ui, name, Text::Small, room.max(1.));
                ui.painter().text(at, &text, DARK.text);
                text.size
            }
        };
        v.mark(ui, "release-creator", Rect::from_min_size(at, size));
        at.x += size.x;
    }

    let mut at = if large {
        vec2(x, head.y + lines.head + 8.)
    } else {
        vec2(media.min.x, media.min.y + lines.head.max(media.height() + 4.) + 8.)
    };
    let y = area.max.y - 16. - if large { 24. } else { 16. };
    if episode {
        let text = v.wrapped(ui, &widgets::one_line(&item.description), Text::Small, (end - at.x).max(1.), 2);
        ui.painter().text(at, &text, DARK.subdued);
        at.y = y - if large { 24. } else { 16. } - 28.;
    }
    let mut x = at.x;
    if episode && card.explicit {
        widgets::explicit_badge(ui, v, vec2(x, at.y + 2.));
        x += 24.;
    }
    for (i, detail) in item.details.iter().enumerate() {
        let style = if episode || i > 0 { Text::Small } else { Text::Body };
        if i > 0 {
            x += 8.;
            x += v.write(ui, vec2(x, at.y), "·", if episode { Text::Small } else { Text::Body }, DARK.text).x + 8.;
        }
        let text = v.fit(ui, &told(detail), style, (end - x).max(1.));
        ui.painter().text(vec2(x, at.y + if !episode && i > 0 { 2. } else { 0. }), &text, DARK.text);
        x += text.size.x;
    }

    let px = if large { 24. } else { 16. };
    let mut pos = vec2(at.x + px / 2., y);
    let saved = music::saved(v, &card.uri, None);
    let tip = if saved { "Remove from Your Library" } else { "Save to Your Library" };
    let add = widgets::save_button(ui, v, "save", pos, px, (&card.uri, saved), v.app.online, t(tip));
    if add.clicked {
        v.act(music::save(&card.uri, !saved));
    }
    v.mark(ui, "add-button", add.rect);
    pos.x += px + 32.;
    if over && people_header::more_sized(ui, v, pos, &card.title, px) || row.secondary_clicked {
        v.open_menu(ui, Subject::one(&card.uri, &card.title, None));
    }
    let r = ui.add_enabled(item.playable, |ui| widgets::white_play(ui, v, "play", vec2(end - 16., y), 32., playing));
    if r.clicked {
        v.act(play);
    }
    if (row.clicked && !on_picture || row.middle_clicked) && ui.ctx.dragged_id() != Some(id) {
        v.act(Action::Open(card.uri.clone()));
    }
}
