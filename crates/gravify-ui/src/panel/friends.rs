//! Listening activity, using the legacy row while Listen Along is off.
use crate::menus::Subject;
use crate::motion::{self, Curve};
use crate::theme::{self, radius, Text, ACTIVITY_BADGE, ACTIVITY_EMPTY, DARK, INPUT, RAISED};
use crate::view::View;
use crate::widgets::{self, Fill, Shape, Size};
use crate::words::{put, t};
use crate::Icon;
use gravify_model::{Uri, UriKind};
use gravify_state::{Action, Activity, Command, Location, Query, Route};
use rust_glass::prelude::*;
use std::sync::Arc;
use std::time::Duration;

/// Names, titles and times. The dot between title and artist is white.
fn quiet() -> Color {
    crate::theme::HAIR.alpha(0.7)
}
/// The list keeps this distance to the header and to the sides, and rows keep `GAP` between them.
const PADDING: f32 = 16.;
const GAP: f32 = 24.;
/// What the highlight of a row reaches beyond it, so that it is as far from the sides as that of the queue.
const ROOM: f32 = 8.;
/// Three lines of 17 px with 2 px below each. The playing sign makes the first line 1 px higher.
fn row_height(live: bool) -> f32 {
    3. * LINE + if live { 1. } else { 0. }
}
const LINE: f32 = 19.;

pub fn draw(ui: &mut Ui, v: &mut View) {
    super::header(ui, v, "Listening activity");
    let stored = v.app.store.friends.view(&());
    widgets::view(ui, v, Query::FriendActivity, stored, |ui, v, feed| {
        ScrollArea::new().id("friends").show(ui, |ui| {
            ui.spacing = 0.0;
            if feed.entries.is_empty() {
                empty(ui, v);
                return;
            }
            super::jam_banner(ui, v, false);
            ui.space(PADDING);
            let elapsed = ((ui.ctx.time - feed.received) * 1000.0) as u64;
            for (i, friend) in feed.entries.iter().take(100).enumerate() {
                if i > 0 {
                    ui.space(GAP);
                }
                let a = ui.allocate(vec2(ui.available_width(), row_height(friend.live(elapsed))));
                // The row has 8 px more room at its end.
                let a = rect(a.min.x + PADDING, a.min.y, a.width() - 2. * PADDING - 8., a.height());
                let ground = rect(a.min.x - ROOM, a.min.y - ROOM, a.width() + 2. * ROOM + 8., a.height() + 2. * ROOM);
                if ground.intersects(&ui.clip) {
                    ui.in_rect(i, ground, |ui| {
                        let over = ui.enabled && ui.pointer_in(ground);
                        crate::hover::row(ui, Id::new("friends"), ground, over, *radius::CARD, RAISED.base);
                        row(ui, v, friend, a, elapsed);
                    });
                }
            }
            ui.space(PADDING);
        });
    });
}

fn empty(ui: &mut Ui, v: &mut View) {
    let w = ui.available_width();
    let start = ui.next_pos();
    ui.space(PADDING + 8.);
    let left = start.x + 2. * PADDING;
    let words = |ui: &mut Ui, v: &View, line: &str| {
        let text = v.wrapped(ui, line, Text::Body, w - 4. * PADDING, 12);
        let a = ui.allocate(vec2(w, text.size.y + 16.));
        ui.painter().text(vec2(left, a.min.y), &text, *ACTIVITY_EMPTY);
    };
    words(ui, v, t("Let friends and followers on Spotify see what you're listening to."));
    for online in [true, true, false] {
        let a = ui.allocate(vec2(w, 64.));
        let person = rect(left, a.min.y, 48., 48.);
        ui.painter().fill(person, 24., *INPUT);
        ui.painter().icon(person.center(), 24., Icon::User, DARK.text);
        v.mark(ui, "buddy-feed-placeholder", person);
        if online {
            let badge = rect(left + 38.4, a.min.y + 2.4, 10., 10.);
            ui.painter().fill(badge, 5., DARK.press);
            ui.painter().fill(badge.shrink(1.), 4., ACTIVITY_BADGE);
        }
        for (i, width) in [80., 62., 62.].into_iter().enumerate() {
            ui.painter().fill(rect(left + 60., a.min.y + 6. + 12. * i as f32, width, 8.), 4., *INPUT);
        }
    }
    words(ui, v, t("Go to Settings > Listening activity and insights, and turn on Listening activity. You can turn this off at any time."));
    let a = ui.allocate(vec2(w, 72.0));
    let x = a.center().x - v.text(ui, t("Settings"), Text::BodyBold).size.x * 0.5 - 32.0;
    let r = widgets::button(ui, v, "settings", vec2(x, a.min.y), t("Settings"), Fill::White, Size::Medium);
    v.mark(ui, "Settings", r.rect);
    if r.clicked {
        v.act(Action::Go(Location::from(Route::Settings).with("highlight", "publish_listening_activity")));
    }
    v.mark(ui, "buddy-feed-empty-state", Rect::from_min_size(start, vec2(w, a.max.y - start.y)));
}

fn age(ms: u64) -> String {
    let n = |unit: u64| ms.saturating_add(unit / 2) / unit;
    if n(86_400_000) >= 7 {
        put("{0} w", &n(604_800_000).to_string())
    } else if n(3_600_000) >= 24 {
        put("{0} d", &n(86_400_000).to_string())
    } else if n(60_000) >= 60 {
        put("{0} hr", &n(3_600_000).to_string())
    } else if n(60_000) > 0 {
        put("{0} min", &n(60_000).to_string())
    } else {
        t("now").into()
    }
}

/// A link with the menu of what it leads to. `line` is the top of its line of 17 px.
#[allow(clippy::too_many_arguments)]
fn link(
    ui: &mut Ui,
    v: &mut View,
    mark: &'static str,
    line: Vec2,
    width: f32,
    label: &str,
    style: Text,
    uri: &Uri,
) -> f32 {
    let at = vec2(line.x, line.y + (17. - style.style(v.narrow).line_height.unwrap_or(17.)) / 2.);
    let size = widgets::link(ui, v, mark, at, label, style, quiet(), width.max(0.0), uri);
    let a = Rect::from_min_size(at, size);
    v.mark(ui, mark, a);
    if ui.pointer_in(a) {
        if ui.ctx.input.secondary_clicked {
            v.open_menu(ui, Subject::one(uri, label, None));
        }
        if ui.ctx.input.middle_clicked {
            v.act(Action::Open(uri.clone()));
        }
    }
    size.x
}

/// Title and artist share a line. Where it is too short both give way, in the ratio of their lengths. A short one stays
/// whole beside a long one instead of becoming three dots.
fn share(room: f32, title: f32, artist: f32) -> (f32, f32) {
    let both = title + artist;
    if both <= room {
        return (title, artist);
    }
    let room = room.max(0.);
    let least = |text: f32| text.min(room / 3.);
    let title = (title * room / both).clamp(least(title), room - least(artist));
    (title, room - title)
}

fn context_icon(kind: UriKind) -> Icon {
    match kind {
        UriKind::Album => Icon::Album,
        UriKind::Artist => Icon::Artist,
        UriKind::Track => Icon::Note,
        UriKind::Show | UriKind::Episode => Icon::Podcast,
        _ => Icon::PlaylistContext,
    }
}

/// The whole line leads to the context. Unlike the other links it keeps its color under the pointer.
fn context_link(ui: &mut Ui, v: &mut View, line: Rect, name: &str, uri: &Uri) {
    let id = ui.make_id("buddy-context");
    ui.focusable(id);
    let r = ui.interact(id, line, Sense::Click);
    ui.ctx.access_label(id, name);
    // The icon has a place of 16 px. The last 4 px of it stay empty, so it is drawn 12 px wide.
    let icon = rect(line.min.x, line.min.y + 2., 12., 12.);
    ui.painter().icon(icon.center(), 12., context_icon(uri.kind()), quiet());
    v.mark(ui, "buddy-context-icon", icon);
    let text = v.fit(ui, name, Text::Marginal, line.width() - 16.);
    let at = line.min + vec2(16., (17. - text.size.y) / 2.);
    ui.painter().text(at, &text, quiet());
    let area = Rect::from_min_size(at, text.size);
    v.mark(ui, "buddy-context", area);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        widgets::underline(ui, area, quiet());
    }
    if ui.ctx.shows_focus(id) {
        ui.painter().stroke(line, *crate::theme::radius::BASE, 2., DARK.text);
    }
    if (r.hovered || ui.ctx.shows_focus(id)) && v.text(ui, name, Text::Marginal).size.x > text.size.x {
        v.tip(ui, &r, name);
    }
    v.menu_on(ui, &r, uri, name, None);
    crate::menus::drag(ui, &r, || Subject::one(uri, name, None));
    let middle = ui.pointer_in(line) && ui.ctx.input.middle_clicked;
    if (r.clicked && ui.ctx.dragged_id().is_none()) || middle {
        v.act(Action::Open(uri.clone()));
    }
}

fn row(ui: &mut Ui, v: &mut View, f: &Activity, a: Rect, elapsed: u64) {
    let live = f.live(elapsed);
    let age_ms = f.age_ms.saturating_add(elapsed);
    let avatar = rect(a.min.x, a.min.y + 2., 40.0, 40.0);
    widgets::picture(ui, v, avatar, &f.user.images, UriKind::User, Shape::Round);
    let id = ui.make_id("play");
    ui.focusable(id);
    let r = ui.interact(id, avatar, Sense::Click);
    v.mark(ui, "buddy-play", avatar);
    let current = v.app.player.playing.as_ref().is_some_and(|p| p.item.uri() == &f.track.uri);
    let over = f.track.playable && (r.hovered || ui.ctx.shows_focus(id));
    // It fades in, and is gone at once.
    let ms = if over { 200. } else { 0. };
    let shown = motion::fade(ui.ctx, id.with("over"), over, ms, Curve::LINEAR);
    let pause = current && v.app.player.is_playing.get();
    if over && shown > 0. {
        let opacity = ui.opacity;
        ui.opacity *= shown;
        ui.painter().fill(avatar, 20.0, Color::BLACK.alpha(0.5));
        // The official drawing in its place of 16 px leaves more room around it than ours.
        let (icon, left) = if pause { (Icon::Pause, 0.) } else { (Icon::Play, 0.8) };
        let left = if theme::grave().plays { 0. } else { left };
        widgets::bare_sign(ui, id, avatar.center() - vec2(left, 0.), 13.5, icon, Color::WHITE);
        ui.opacity = opacity;
    }
    // The badge stays bright above the shade.
    if live {
        let badge = rect(avatar.max.x - 8., avatar.min.y + 2., 8., 8.);
        ui.painter().fill(badge.expand(1.), 5., DARK.press);
        ui.painter().fill(badge, 4., ACTIVITY_BADGE);
        v.mark(ui, "buddy-badge", badge);
    }
    if over {
        let artist = f.track.artists.first().map_or("", |a| &a.name);
        let play = format!("{} {artist} {}", t("Play"), f.track.name);
        v.tip(ui, &r, if pause { t("Pause") } else { &play });
    }
    if r.clicked && f.track.playable {
        v.act(if current {
            Action::TogglePlay
        } else {
            Action::Player(Command::PlayItems {
                context: None,
                items: Arc::from([f.track.uri.clone()]),
                start: 0,
                shuffle: None,
            })
        });
    }
    let at = vec2(avatar.max.x + 12., a.min.y);
    let width = a.max.x - at.x;
    let end = if live {
        let icon = rect(a.max.x - 16., at.y, 16., 16.);
        ui.painter().icon(icon.center(), 16., Icon::Bars, quiet());
        v.mark(ui, "buddy-live", icon);
        let r = ui.interact(ui.make_id("now"), icon, Sense::Hover);
        v.tip(ui, &r, t("now"));
        if f.playing.is_none() {
            ui.ctx.request_repaint_after(Duration::from_millis(900_000 - age_ms));
        }
        icon.min.x
    } else {
        let text = v.text(ui, &age(age_ms), Text::Marginal);
        let x = a.max.x - text.size.x;
        ui.painter().text(vec2(x, at.y), &text, quiet());
        v.mark(ui, "buddy-time", Rect::from_min_size(vec2(x, at.y), text.size));
        ui.ctx.request_repaint_after(Duration::from_millis(60_000 - (age_ms.saturating_add(30_000)) % 60_000));
        x
    };
    link(ui, v, "buddy-user", at, end - at.x - 4., &f.user.name, Text::SmallBold, &f.user.uri);

    let mut track = at + vec2(0.0, a.height() - 2. * LINE);
    let title = v.text(ui, &f.track.name, Text::Marginal).size.x;
    if let Some(artist) = f.track.artists.first() {
        let dot = v.text(ui, "\u{a0}•\u{a0}", Text::Marginal);
        let name = v.text(ui, &artist.name, Text::Marginal).size.x;
        let (title, name) = share(width - dot.size.x, title, name);
        // A text as wide as its place must not lose its end to rounding.
        link(ui, v, "buddy-track", track, title + 0.01, &f.track.name, Text::Marginal, &f.track.uri);
        track.x += title;
        ui.painter().text(track, &dot, DARK.text);
        track.x += dot.size.x;
        link(ui, v, "buddy-artist", track, name + 0.01, &artist.name, Text::Marginal, &artist.uri);
    } else {
        link(ui, v, "buddy-track", track, width, &f.track.name, Text::Marginal, &f.track.uri);
    }
    let context =
        f.context.as_ref().map(|c| (&c.name, &c.uri)).or_else(|| f.track.album.as_ref().map(|c| (&c.name, &c.uri)));
    if let Some((name, uri)) = context {
        v.menu_on(ui, &r, uri, name, None);
        context_link(ui, v, rect(at.x, a.max.y - LINE, width, 17.), name, uri);
    }
    v.mark(ui, "buddy-feed-row", a);
}

#[cfg(test)]
mod tests {
    #[test]
    fn title_and_artist_give_way_together() {
        assert_eq!(super::share(200., 80., 100.), (80., 100.));
        assert_eq!(super::share(150., 200., 100.), (100., 50.));
        assert_eq!(super::share(-5., 200., 100.), (0., 0.));
        assert_eq!(super::share(150., 16., 400.), (16., 134.));
        assert_eq!(super::share(150., 400., 16.), (134., 16.));
    }
}
