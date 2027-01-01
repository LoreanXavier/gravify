//! Standard 72 point player. See docs/spec/now-playing-bar.md.
use super::{
    dot, grow, hit, ink,
    menu::{self, Kind},
    panel_button, slider, WindowRequest,
};
use crate::extensions::built_in;
use crate::menus::{drag, Subject};
use crate::Icon;
use crate::{
    motion::shell::{QUEUE_HOVER, TRANSPORT},
    theme::{radius, Text, ACCENT, DARK, DISABLED, GREEN, LIGHT},
    widgets::{self, Shape, Song},
    words::{called, clock, put, t},
    View,
};
use gravify_model::{PlaylistItemContent, Uri, UriKind};
use gravify_state::{
    player::Playing, theme::PlayerBar, Action, App, BarButton, BuiltIn, Change, Command, PlayingKind, Query,
    QueueSource, Repeat, RightPanel, Route, Setting, Shuffle,
};
use rust_glass::prelude::*;
use std::{sync::Arc, time::Duration};

pub(super) const CONNECT: f32 = 24.0;

/// Between the panels of the player and the bar of another device below them.
pub(super) const APART: f32 = 4.;

/// Between the cover and the upper and lower edge of the bar.
const AROUND: f32 = 8.;

/// On a ground of its own the bar is lower: the space around it is part of what the eye takes for its height.
pub(super) fn height(bar: PlayerBar) -> f32 {
    match bar {
        PlayerBar::Full => super::PLAYER,
        PlayerBar::Floating | PlayerBar::Rounded | PlayerBar::Columns => 64.,
    }
}

/// Between the ends of the bar and what is in it. With a ground of its own the cover and the text stand under those of
/// the library, and the last sign ends under the cards on the right. Between round ends the cover follows their curve.
fn inset(bar: PlayerBar) -> (f32, f32) {
    match bar {
        PlayerBar::Full => (8., 0.),
        PlayerBar::Floating | PlayerBar::Columns => (16., 8.),
        PlayerBar::Rounded => (AROUND, 12.),
    }
}

/// The three panels of the player: the song below the library, its line below the page, everything else below the panel
/// on the right. A panel above that is closed, or far too narrow or wide, does not decide. `None` where the line would
/// have no room.
///
/// The last one is wider than the panel above when extensions put more into it than that has room for. Without the volume
/// nothing fills it, so it is only as wide as its signs while the panel above is closed. With nothing in it, it has no
/// width and the line goes to the end.
pub(super) fn cards(
    app: &gravify_state::App,
    bar: Rect,
    library: f32,
    right: Option<f32>,
    gap: f32,
) -> Option<[Rect; 3]> {
    let start = if (240. ..=480.).contains(&library) { library } else { SIDE };
    let least = signs(app, CLOSE) + built_in::in_player(app, f32::MAX).width;
    let card = |x, width| rect(x, bar.min.y, width, bar.height());
    let x = bar.min.x + start + gap;
    // Key and tempo would take their room from the volume.
    let more = if app.has(BuiltIn::KeyTempo) && app.shows(BarButton::KeyTempo) { KEY_TEMPO } else { 0. };
    // Of what is spoken there are no lyrics.
    let silent = app.shows(BarButton::Lyrics) && app.player.playing.as_ref().is_some_and(|playing| !sung(playing));
    if least + more - if silent { 32. } else { 0. } <= 0. {
        let middle = bar.max.x - x;
        return (middle >= LEAST).then(|| [card(bar.min.x, start), card(x, middle), card(bar.max.x, 0.)]);
    }
    let least = 16. + least;
    let closed = if app.shows(BarButton::Volume) { SIDE } else { least + more };
    let end = right.filter(|w| (SIDE..=480.).contains(w)).unwrap_or(closed);
    let middle = |end: f32| bar.width() - start - end - 2. * gap;
    let more = if middle(end.max(least + more)) >= LEAST { more } else { 0. };
    let end = end.max(least + more);
    let middle = middle(end);
    (middle >= LEAST).then(|| [card(bar.min.x, start), card(x, middle), card(bar.max.x - end, end)])
}

/// Whether it can have lyrics.
fn sung(playing: &Playing) -> bool {
    playing.item.uri().kind() == UriKind::Track && playing.kind != PlayingKind::Ad
}

/// What is left of `all`, the room for the signs and the volume, without those that the user has taken out or that are
/// not there on this system.
fn signs(app: &App, all: f32) -> f32 {
    use BarButton::*;
    let part = |button, width| if app.offers(button, false) && app.shows(button) { 0. } else { width };
    let view = if app.offers(NowPlaying, false) && app.shows(NowPlaying) { 32. } else { 0. };
    let wide = part(Lyrics, 32.) + part(Queue, 32.) + part(Devices, 32.);
    let window = part(Miniplayer, 26.) + part(FullScreen, 26.);
    all + view - wide - window - part(Volume, all - 3. * 32. - 2. * 26.)
}

/// The width of the outer panels when nothing above them gives one.
const SIDE: f32 = 280.;
/// What the signs and the volume need at least.
const CLOSE: f32 = 224.;
/// The small button for key and tempo, and a little for the volume beside it.
const KEY_TEMPO: f32 = 44.;
/// The least width of the middle one: at all, and with the buttons and the line in one row.
const LEAST: f32 = 340.;
const ONE_ROW: f32 = 560.;

/// The corners of the ground that the bar has in some themes.
pub(super) fn corner(v: &View) -> f32 {
    match v.app.theme().0.style.player {
        PlayerBar::Rounded => height(PlayerBar::Rounded) / 2.,
        _ => *radius::PANEL,
    }
}

/// The corners of the cover. Between round ends it is a circle.
pub(crate) fn cover_corner(v: &View) -> f32 {
    match v.app.theme().0.style.player {
        PlayerBar::Rounded => height(PlayerBar::Rounded) / 2. - AROUND,
        _ => *radius::COVER,
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, bar: Rect, cards: Option<[Rect; 3]>) {
    v.mark(ui, "now-playing-bar", bar);
    if let Some(cards) = cards {
        return in_cards(ui, v, cards);
    }
    let width = (bar.width() * 0.4).min(722.0).min((bar.width() - 360.0).max(140.0));
    let style = v.app.theme().0.style.player;
    let (start, end) = inset(style);
    // The buttons and the line are 57 high in the official bar, and closer to each other in a lower one.
    let (top, line) = if style == PlayerBar::Full { (28., 40.) } else { (26.5, 36.5) };
    let center = rect(bar.center().x - width / 2., bar.center().y - top, width, line + 17.);
    let cover = bar.height() - 2. * AROUND;
    let left = rect(
        bar.min.x + start,
        bar.min.y + AROUND,
        (bar.width() * 0.3 - start).min(center.min.x - bar.min.x - start),
        cover,
    );
    let right = rect(center.max.x, bar.center().y - 16.0, bar.max.x - end - center.max.x, 32.0);
    let talk = v.app.player.playing.as_ref().is_some_and(|i| matches!(i.item, PlaylistItemContent::Episode(_)));
    about(ui, v, left, false);
    v.mark(ui, "player-controls", center);
    let row = rect(center.min.x, center.min.y, width, 32.0);
    Transport::of(v.app, talk).around(row).draw(ui, v, row);
    slider::progress(ui, v, rect(center.min.x, center.min.y + line, width, 17.0), talk);
    extras(ui, v, right, false);
    choose(ui, v, bar);
}

/// Everything stands in the columns of the panels above, and the line takes the room that would be empty otherwise.
fn in_cards(ui: &mut Ui, v: &mut View, cards: [Rect; 3]) {
    let [left, middle, right] = cards;
    let talk = v.app.player.playing.as_ref().is_some_and(|p| matches!(p.item, PlaylistItemContent::Episode(_)));
    let one_row = middle.width() >= ONE_ROW;
    let (start, end) = inset(PlayerBar::Columns);
    let left = rect(left.min.x + start, left.min.y + AROUND, left.width() - start - end, left.height() - 2. * AROUND);
    about(ui, v, left, true);
    v.mark(ui, "player-controls", middle);
    // As far from the edge as the contents of the page.
    let x = middle.min.x + if one_row { 24. } else { 16. };
    let y = middle.center().y;
    if one_row {
        // The first sign has 8 points of room on its left.
        let (row, width) = Transport::of(v.app, talk).from(x - 8.);
        let buttons = rect(x - 8., y - 16., width, 32.);
        row.draw(ui, v, buttons);
        slider::progress(ui, v, rect(buttons.max.x, y - 18., middle.max.x - 8. - buttons.max.x, 36.), talk);
    } else {
        let row = rect(x - 8., middle.min.y + 5.5, middle.max.x - x, 32.);
        Transport::of(v.app, talk).around(row).draw(ui, v, row);
        slider::progress(ui, v, rect(row.min.x, middle.min.y + 42., row.width(), 17.), talk);
    }
    extras(ui, v, rect(right.min.x + 8., right.center().y - 16., (right.width() - 16.).max(0.), 32.), true);
    for card in cards {
        choose(ui, v, card);
    }
}

/// A right click where nothing else answers it offers the buttons of the bar.
fn choose(ui: &Ui, v: &mut View, ground: Rect) {
    let taken = v.local.menu.as_ref().is_some_and(|menu| menu.since == ui.ctx.time);
    if let Some(at) = ui.ctx.input.pointer.filter(|_| !taken && ui.ctx.input.secondary_clicked && ui.pointer_in(ground))
    {
        // Above the bar, so that no button is hidden by the list.
        bar_menu(v, vec2(at.x, ground.min.y - 4.), ui.ctx.time);
    }
}

/// The list of the buttons with a check at those that are shown. It stays open, so that the bar can be seen changing.
pub(crate) fn bar_menu(v: &mut View, at: Vec2, since: f64) {
    let talk = v.app.player.playing.as_ref().is_some_and(|i| matches!(i.item, PlaylistItemContent::Episode(_)));
    let offered = BarButton::ALL.iter().filter(|button| v.app.offers(**button, talk));
    let entries = offered.map(|&button| widgets::Entry::Choice {
        label: t(button.name()).into(),
        icon: None,
        mark: None,
        choose: Action::Set(Setting::BarButton(button, !v.app.shows(button))),
    });
    let entries = std::iter::once(widgets::Entry::Title("Buttons in the player bar")).chain(entries).collect();
    v.local.menu_waits = None;
    v.local.menu = Some(widgets::Open { at, entries, since });
}

/// The song, and what extensions put beside it. In a panel of its own Grave has the end of it, where the library above
/// has its small one, and the sign to save the song stands before him.
fn about(ui: &mut Ui, v: &mut View, mut area: Rect, panel: bool) {
    let place = gravify_ext::ButtonLocation::Player;
    let least = if panel && dances(v) { WITH_DANCER } else { 190. };
    area.max.x -= crate::extensions::buttons(ui, v, place, vec2(area.max.x, area.center().y), area.width() - least);
    metadata(ui, v, area, panel);
}

fn song(item: &PlaylistItemContent) -> Song<'_> {
    match item {
        PlaylistItemContent::Track(t) => Song::from(&**t),
        PlaylistItemContent::Episode(e) => Song::from(&**e),
    }
}

fn metadata(ui: &mut Ui, v: &mut View, area: Rect, panel: bool) {
    let song = v.app.player.playing.as_ref().map(|p| p.item.uri().as_str());
    let (id, key) = (ui.make_id("song"), Id::new(song));
    crate::touch::swap(ui, id, key, vec2(12., 0.), |ui| song_info(ui, v, area, panel));
}

fn song_info(ui: &mut Ui, v: &mut View, area: Rect, panel: bool) {
    let p = &v.app.player;
    let Some(current) = &p.playing else { return };
    let info = song(&current.item);
    let context = p.context.as_ref().map(|c| &c.uri);
    let episode = match &current.item {
        PlaylistItemContent::Episode(e) => Some(&**e),
        _ => None,
    };
    let local = info.uri.kind() == UriKind::Local;
    let ad = current.kind == PlayingKind::Ad;
    let available = info.playable || p.is_playing.get() || p.allowed.resume;
    let chapter = episode.is_some_and(|e| e.is_chapter || e.uri.kind() == UriKind::Chapter);
    let mode = if ad {
        "ad-type-ad"
    } else if !available {
        "unavailable-item"
    } else if chapter {
        "audiobook-item"
    } else if episode.is_some() {
        "podcast-item"
    } else {
        "track-item"
    };
    v.mark(ui, mode, area);
    let title_text = if ad && info.title.is_empty() { t("Advertisement") } else { info.title };
    if !local && !ad {
        v.act(Action::Want(Query::NowPlaying(info.uri.clone())));
    }
    let details = v.app.store.now_playing.view(info.uri).ready();
    let advertiser = details
        .and_then(|x| x.advertiser_url.as_deref())
        .filter(|url| ad && (url.starts_with("https://") || url.starts_with("http://")));
    let quality = details.and_then(|x| x.audio_quality.as_deref()).filter(|q| !ad && !q.is_empty());
    let hide = !ad && info.playable && can_hide(v, info.uri);
    v.mark(ui, "now-playing-widget-v2", area);
    let cover = rect(area.min.x, area.min.y, area.height(), area.height());
    let r = hit(
        ui,
        v,
        "cover-art-button",
        cover,
        !ad || advertiser.is_some(),
        if ad {
            t("Advertisement")
        } else if v.local.cinema.has_cover() {
            t("Minimize Now Playing view")
        } else {
            t("Now playing view")
        },
    );
    v.local.cinema.growth.home = Some(cover);
    let corner = cover_corner(v);
    if v.local.cinema.has_cover() {
        // It is on the big surface. This is the way back.
        ui.painter().fill(cover, corner, DARK.highlight);
        ui.painter().icon(cover.center(), 16., Icon::ChevronDown, if r.hovered { DARK.text } else { DARK.subdued });
        v.mark(ui, "cover-art-away", cover);
    } else {
        let round = v.app.theme().0.style.player == PlayerBar::Rounded;
        let shape = if round { Shape::Round } else { Shape::Square(corner) };
        widgets::picture(ui, v, cover, info.images, info.uri.kind(), shape);
    }
    v.mark(ui, "cover-art-container", cover);
    if let Some(url) = advertiser.filter(|_| r.clicked) {
        v.act(Action::OpenUrl(url.into()));
    }
    if !ad {
        v.menu_for(ui, &r, || Subject { player: true, ..Subject::one(info.uri, info.title, context) });
        if matches!(info.uri.kind(), UriKind::Track | UriKind::Episode) && !episode.is_some_and(|e| e.is_chapter) {
            drag(ui, &r, || Subject::one(info.uri, info.title, None));
        }
        if r.clicked && ui.ctx.dragged_id().is_none() {
            if v.local.cinema.active() {
                v.local.cinema.leave();
            } else {
                v.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true });
            }
        }
    }
    // On a ground of its own the text begins where the names in the library do.
    let x = cover.max.x + if v.app.theme().0.style.player == PlayerBar::Full { 16. } else { 12. };
    // The sign to hide a song needs its place more than he does.
    let least = if panel { WITH_DANCER + if hide { 32. } else { 0. } } else { 300. };
    let dancer = !ad && area.width() >= least && dances(v);
    // Where the sign to save the song ends at the latest, and what is free before it. A panel is narrow.
    let end = area.max.x
        - match (dancer, panel) {
            (true, true) => DANCER + 9.,
            (true, false) => DANCER + 20.,
            _ => 8.,
        };
    let before = if dancer && panel { 12. } else { 22. };
    let room = (if ad { area.max.x } else { end - 16. - before } - x - if hide { 32. } else { 0. }).max(1.0);
    let promotion =
        !ad && !chapter && episode.is_some() && details.is_some_and(|d| d.promotional_content) && quality.is_none();
    if promotion {
        let label = t("Includes promotional content");
        let text = v.fit(ui, label, Text::Marginal, room);
        let area = rect(x, area.min.y - 1.5, room, 17.);
        ui.painter().text(area.min, &text, DARK.subdued);
        let r = ui.interact(ui.make_id("promotion"), area, Sense::Hover);
        if r.hovered && v.text(ui, label, Text::Marginal).size.x > room {
            v.tip(ui, &r, label);
        }
        v.mark(ui, "promotional-content", area);
    }
    let y = area.center().y
        - if quality.is_some() {
            27.
        } else if promotion {
            10.
        } else {
            18.
        };
    let title = v.text(ui, title_text, Text::Small);
    let a = rect(x, y, title.size.x.min(room), 20.0);
    // The link is as long as its title, also where the title is cut off.
    let link = rect(x, y, title.size.x, 20.);
    let clip = ui.clip;
    ui.clip = clip.intersect(a);
    let r = if local || (ad && advertiser.is_none()) {
        let r = ui.interact(ui.make_id("context-item-link"), link, Sense::Hover);
        v.mark(ui, "context-item-link", link);
        v.tip(ui, &r, info.title);
        r
    } else {
        hit(ui, v, "context-item-link", link, true, info.title)
    };
    ui.clip = clip;
    v.mark_label("context-item-link", info.title, Text::Small, DARK.text);
    let title_dx = marquee(ui, r.id.with(info.uri), a, title.size.x);
    let origin = vec2(x - title_dx, a.center().y - title.size.y / 2.);
    let color = if available || ad { DARK.text } else { DARK.subdued };
    if title.size.x > room {
        v.mark(ui, "player-title-overflow", Rect::from_min_size(origin, title.size));
        widgets::run_out(ui, a, title_dx > 0., |ui| ui.painter().text(origin, &title, color));
    } else {
        ui.painter().text(origin, &title, color);
    }
    if let Some(url) = advertiser.filter(|_| r.clicked) {
        v.act(Action::OpenUrl(url.into()));
    }
    if v.local.cinema.active() {
        v.mark(ui, "cinema-title", a);
    }
    if !ad {
        v.menu_for(ui, &r, || Subject { player: true, ..Subject::one(info.uri, info.title, context) });
        drag(ui, &r, || Subject::one(info.uri, info.title, None));
        if r.hovered && !local {
            ui.painter().fill(rect(x, a.max.y - 2.0, a.width(), 1.0), 0.0, DARK.text);
        }
        if r.clicked && ui.ctx.dragged_id().is_none() {
            let to = crate::panel::playing::destination(&current.item, current.kind);
            v.act(Action::Open(to.clone()));
        }
    }
    let mut at = vec2(x, y + 20.0);
    if ad {
        let subtitle = details
            .and_then(|d| d.advertiser_subtitle.as_deref())
            .or_else(|| info.artists.first().map(|a| a.name.as_ref()))
            .unwrap_or(t("Advertisement"));
        let label = v.fit(ui, subtitle, Text::Marginal, room);
        let row = Rect::from_min_size(at, label.size);
        let r = hit(ui, v, "advertiser-subtitle", row, advertiser.is_some(), subtitle);
        ui.painter().text(at, &label, if r.hovered && advertiser.is_some() { DARK.text } else { DARK.subdued });
        v.mark(ui, "now-playing-widget-v2-byline", row);
        if let Some(url) = advertiser.filter(|_| r.clicked) {
            v.act(Action::OpenUrl(url.into()));
        }
        return;
    }
    if v.app.jam.role() == gravify_model::jam::Role::Listener {
        let word = v.text(ui, t("Live"), Text::MarginalBold);
        let badge = rect(x, at.y, word.size.x + 18., 16.);
        let mut p = ui.painter();
        p.fill(badge, *radius::TINY, ACCENT.base);
        for (i, (top, tall)) in [(3., 6.), (1., 10.), (3., 6.)].into_iter().enumerate() {
            p.fill(rect(badge.min.x + 3. + i as f32 * 4., badge.min.y + 2. + top, 2., tall), 1., ACCENT.text);
        }
        p.text(vec2(badge.min.x + 16., badge.center().y - word.size.y / 2.), &word, ACCENT.text);
        v.mark(ui, "live-badge", badge);
        at.x += badge.width() + 6.;
    }
    if p.queue.current_source == QueueSource::Suggestion {
        let badge = rect(at.x, at.y + 2., 12., 12.);
        ui.painter().icon(badge.center(), 12., Icon::Suggestion, *GREEN);
        let r = ui.interact(ui.make_id("enhance-badge"), badge.expand(2.), Sense::Hover);
        v.mark(ui, "enhance-badge", badge);
        v.tip(ui, &r, t("Smart Shuffle recommendation"));
        at.x += badge.width() + 4.;
    }
    let byline = info
        .artists
        .iter()
        .map(|a| (&*a.name, Some(&a.uri)))
        .chain(episode.map(|e| (&*e.show_name, e.show_uri.as_ref())));
    let by_area = rect(at.x, at.y, (x + room - at.x).max(0.), 17.);
    let comma = v.text(ui, ", ", Text::Marginal);
    let full = byline
        .clone()
        .enumerate()
        .map(|(i, (name, _))| v.text(ui, name, Text::Marginal).size.x + if i > 0 { comma.size.x } else { 0. })
        .sum::<f32>();
    let by_dx = marquee(ui, ui.make_id(("by", info.uri)), by_area, full);
    at.x -= by_dx;
    let cut = full > by_area.width();
    if cut {
        v.mark(ui, "player-byline-overflow", rect(at.x, at.y, full, 17.));
    }
    let line = |ui: &mut Ui| {
        for (i, (name, uri)) in byline.enumerate() {
            if i > 0 {
                at.x += v.write(ui, at, ", ", Text::Marginal, DARK.subdued).x;
            }
            let layout = v.text(ui, name, Text::Marginal);
            let rect = Rect::from_min_size(at, layout.size);
            let mut color = DARK.subdued;
            if let Some(uri) = uri.filter(|_| !ad && !local && rect.intersects(&by_area)) {
                ui.in_rect(i, rect, |ui| {
                    let r = hit(ui, v, "now-playing-artist", rect, true, name);
                    if v.local.cinema.active() {
                        v.mark(ui, "cinema-artist-link", rect);
                    }
                    if r.hovered {
                        color = DARK.text;
                    }
                    drag(ui, &r, || Subject::one(uri, name, None));
                    if r.clicked && ui.ctx.dragged_id().is_none() {
                        v.act(Action::Open(uri.clone()));
                    }
                    v.menu_on(ui, &r, uri, name, None);
                });
            }
            ui.painter().text(at, &layout, color);
            at.x += layout.size.x;
        }
    };
    if cut {
        widgets::run_out(ui, by_area, by_dx > 0., line);
    } else {
        line(ui);
    }
    v.mark(ui, "now-playing-widget-v2-byline", rect(by_area.min.x, at.y, full, 17.));
    at.x = by_area.min.x + full.min(by_area.width());
    if let Some(quality) = quality {
        let signifier = details.and_then(|x| x.playback_signifier.as_deref()).filter(|s| !s.is_empty());
        let combined;
        let quality = if let Some(tag) = signifier {
            combined = format!("{quality} • {tag}");
            &combined
        } else {
            quality
        };
        quality_row(ui, v, quality, rect(x, at.y + 17., room, 17.));
    }
    let uri = episode.filter(|_| chapter).and_then(|e| e.show_uri.as_ref()).unwrap_or(info.uri);
    let saved = v.app.store.is_curated(uri);
    v.act(Action::Want(Query::Saved(Arc::from([uri.clone()]))));
    let a = rect((a.max.x.max(at.x) + if hide { 50. } else { 22. }).min(end - 16.), area.center().y - 16.0, 16.0, 32.0);
    if hide {
        let at = a.translate(vec2(-28., 0.));
        let r = hit(ui, v, "hide-button", at, true, t("Hide song"));
        ui.painter().icon(at.center(), 16., Icon::Close, ink(&r, false, true));
        if r.clicked {
            hide_song(v, uri);
        }
    }
    let r = hit(
        ui,
        v,
        "add-button",
        a,
        available,
        t(if chapter {
            if saved {
                "Remove from Your Library"
            } else {
                "Add to Your Library"
            }
        } else if saved {
            "Add to playlist"
        } else if episode.is_some() {
            "Save to Your Episodes"
        } else {
            "Save to your Liked Songs"
        }),
    );
    let size = 16. * if !available { 1. } else { grow(ui, &r) };
    widgets::save_sign(ui, v, r.id, a, size, (uri, saved), ink(&r, false, available));
    v.mark(ui, "player-add-button", a);
    if dancer {
        // Without a panel nothing holds the end, so he stays with the song.
        let left = if panel { area.max.x - DANCER - 3. } else { a.max.x + 12. };
        dance(ui, v, rect(left, area.center().y - DANCER / 2., DANCER, DANCER));
    }
    if r.clicked {
        widgets::sign_pressed(v, r.id, uri, a);
        if uri.kind().can_be_curated() {
            v.act(Action::Curate(uri.clone()));
        } else {
            v.act(Action::Do(Change::Save { uris: Arc::from([uri.clone()]), to: !saved }));
        }
    }
}

/// Grave beside the song.
const DANCER: f32 = 44.;
/// What the song and he need at least in a panel: the narrowest one has as much between its ends.
const WITH_DANCER: f32 = 216.;

pub(crate) fn dances(v: &View) -> bool {
    crate::theme::grave().nods && v.app.settings.dancing
}

/// He dances to the song, smiles when it is saved or when somebody clicks him, looks where the songs go, and sleeps
/// while nothing plays.
fn dance(ui: &mut Ui, v: &mut View, area: Rect) {
    use crate::motion::grave::DANCES;
    use widgets::moves;
    let id = ui.make_id("dancer");
    let r = ui.interact(id, area, Sense::Click);
    v.mark(ui, "dancer", area);
    let (now, playing) = (ui.ctx.time, v.app.player.is_playing.get());
    if r.clicked && playing {
        v.local.cues.petted(now);
        ui.ctx.request_repaint();
    }
    let mut pose = moves::dancer_pose(ui.ctx, id, playing, &v.local.cues);
    // That is for a button.
    pose.triangle = 0.;
    let (nap, dozes) = v.local.cues.nap(now);
    if moves::seen(ui.ctx) {
        // While he smiles or looks away he does only that. On pause his head comes to rest while he falls asleep.
        let part = (1. - pose.smile.max(pose.look.abs() / 3.4).clamp(0., 1.)) * (1. - nap);
        if playing || dozes {
            let nod = v.local.groove.pose(ui.ctx, widgets::whole_unit(DANCER));
            for (to, by) in [
                (&mut pose.lean, nod.lean),
                (&mut pose.up, nod.up),
                (&mut pose.squash, nod.squash),
                (&mut pose.look, nod.look),
                (&mut pose.nod, nod.nod),
                (&mut pose.lines, nod.lines),
            ] {
                *to += by * part;
            }
        }
        if dozes {
            moves::again(ui.ctx, DANCES);
        }
    } else if playing && ui.ctx.covered {
        // Nobody tells when the last window in front of him goes away.
        moves::again(ui.ctx, 0.5);
    }
    widgets::whole_grave(&mut ui.painter(), area.center(), DANCER, &pose, nap, *GREEN, DARK.base);
}

#[allow(clippy::too_many_arguments)]
fn button(
    ui: &mut Ui,
    v: &mut View,
    a: Rect,
    name: &'static str,
    icon: Icon,
    label: &str,
    enabled: bool,
    on: bool,
) -> bool {
    let compact = enabled && icon == Icon::Next && !v.app.player.upcoming().is_empty();
    let r = hit(ui, v, name, a, enabled, if compact { "" } else { label });
    if compact {
        next_tip(ui, v, &r);
    }
    let scale = if enabled { grow(ui, &r) } else { 1.0 };
    let color = if on && enabled { *GREEN } else { ink(&r, false, enabled) };
    if name == "control-button-playpause" {
        let bg = if r.held { LIGHT.press } else { LIGHT.base };
        let bg = if enabled { bg } else { bg.alpha(DISABLED) };
        let shown = a.scale_from_center(scale, scale);
        let sign = widgets::player_sign(ui.ctx, r.id, icon == Icon::Pause, r.hovered, &v.local.cues);
        if crate::theme::grave().plays {
            widgets::paint_play(&mut ui.painter(), shown, 0.5, sign, bg, LIGHT.text);
            widgets::focus_play(ui, &r, shown);
        } else {
            ui.painter().fill(shown, Corner::Circular(18.0), bg);
            widgets::paint_sign(&mut ui.painter(), a.center(), 16.0 * scale, sign, LIGHT.text);
        }
    } else {
        let jump = matches!(icon, Icon::Back15 | Icon::Forward15);
        ui.painter().icon(a.center(), (if jump { 24.0 } else { 16.0 }) * scale, icon, color);
        if on {
            dot(ui, a);
        }
    }
    if !r.clicked {
        return false;
    }
    if matches!(icon, Icon::Previous | Icon::Next | Icon::Play | Icon::Pause) {
        let key = r.id.with("accepted");
        if ui.ctx.try_get::<f64>(key).is_some_and(|then| ui.ctx.time - then < TRANSPORT) {
            return false;
        }
        ui.ctx.set(key, ui.ctx.time);
    }
    true
}

/// A sign beside the play button.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Bar(BarButton),
    /// The opinion about an advertisement.
    Feedback(bool),
}

/// The play button and what stands beside it, from the inside to the outside. What was taken out leaves no gap.
struct Transport {
    left: Vec<Sign>,
    right: Vec<Sign>,
    /// Where the middle of the play button is, and the steps between the signs.
    play: f32,
    step: f32,
    /// How wide the sign of the sleep timer is, and whether the time that is left stands behind it.
    timer: f32,
    tells: bool,
    active: bool,
}

impl Transport {
    fn of(app: &App, talk: bool) -> Self {
        use {BarButton::*, Sign::Bar};
        let ad = app.player.playing.as_ref().is_some_and(|item| item.kind == PlayingKind::Ad);
        let (left, right) = match (talk, ad) {
            (true, false) => {
                (vec![Bar(Previous), Bar(Back), Bar(Speed)], vec![Bar(Next), Bar(Forward), Bar(SleepTimer)])
            }
            (false, false) => (vec![Bar(Previous), Bar(Shuffle)], vec![Bar(Next), Bar(Repeat)]),
            (true, true) => {
                (vec![Bar(Back), Sign::Feedback(false), Bar(Speed)], vec![Bar(Forward), Sign::Feedback(true)])
            }
            (false, true) => (vec![Bar(Previous), Sign::Feedback(false)], vec![Bar(Next), Sign::Feedback(true)]),
        };
        let shown = |signs: Vec<Sign>| -> Vec<Sign> {
            signs.into_iter().filter(|sign| !matches!(sign, Bar(button) if !app.shows(*button))).collect()
        };
        let active = app.timer.is_some_and(|timer| timer.active);
        let (left, right) = (shown(left), shown(right));
        Self { left, right, play: 0., step: 40., timer: 52., tells: false, active }
    }

    fn times(&self) -> bool {
        self.right.last() == Some(&Sign::Bar(BarButton::SleepTimer))
    }

    /// With the play button in the middle of `row`.
    fn around(mut self, row: Rect) -> Self {
        let most = self.left.len().max(self.right.len()).max(1) as f32;
        let mut aside = 0.;
        if self.times() {
            self.tells = row.width() >= 400.;
            if !self.tells && self.active {
                self.timer = 32.;
            }
            self.step = ((row.width() - self.timer - 12.) / (2. * most)).clamp(20., 40.);
            aside = (row.width() * 0.5 - self.timer + 8. - self.right.len() as f32 * self.step).clamp(-10., 0.);
        } else {
            self.step = ((row.width() - 48.) / (2. * most)).clamp(if most > 2. { 20. } else { 26. }, 40.);
        }
        self.play = row.center().x + aside;
        self
    }

    /// With the room of the first sign beginning at `x`, and how wide all of it is.
    fn from(mut self, x: f32) -> (Self, f32) {
        let side = |signs: &[Sign]| 24. + signs.len() as f32 * self.step;
        let (left, right) = (side(&self.left), side(&self.right) + if self.times() { self.timer - 32. } else { 0. });
        self.play = x + left;
        (self, left + right)
    }

    /// The sign `i` of a side, counted from the play button.
    fn at(&self, row: Rect, side: f32, i: usize) -> Rect {
        rect(self.play + side * ((i + 1) as f32 * self.step + 8.) - 16., row.min.y, 32., 32.)
    }

    fn draw(&self, ui: &mut Ui, v: &mut View, row: Rect) {
        let p = &v.app.player;
        let (a, playing) = (p.allowed, p.is_playing.get());
        let ad = p.playing.as_ref().is_some_and(|item| item.kind == PlayingKind::Ad);
        v.mark(ui, if ad { "ad-controls" } else { "general-controls" }, row);
        // The focus goes from left to right.
        for (i, sign) in self.left.iter().enumerate().rev() {
            self.sign(ui, v, *sign, self.at(row, -1., i), ad);
        }
        let play = rect(self.play - 16., row.min.y, 32., 32.);
        let (icon, label) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        let enabled = p.has_context() && if playing { a.pause } else { a.resume };
        if button(ui, v, play, "control-button-playpause", icon, t(label), enabled, false) {
            v.act(Action::TogglePlay);
        }
        for (i, sign) in self.right.iter().enumerate() {
            self.sign(ui, v, *sign, self.at(row, 1., i), ad);
        }
    }

    fn sign(&self, ui: &mut Ui, v: &mut View, sign: Sign, at: Rect, ad: bool) {
        let p = &v.app.player;
        let a = p.allowed;
        let pressed = match sign {
            Sign::Feedback(likes) => {
                let uri = p.playing.as_ref().unwrap().item.uri();
                let feedback = v.app.store.now_playing.view(uri).ready().is_some_and(|d| d.ad_feedback);
                let (name, icon, tip) = if likes {
                    ("ad-positive-feedback", Icon::ThumbUp, "Like advertisement")
                } else {
                    ("ad-negative-feedback", Icon::ThumbDown, "Dislike advertisement")
                };
                if button(ui, v, at, name, icon, t(tip), feedback, false) {
                    v.local.shell.ad_feedback = Some((uri.clone(), likes));
                }
                return;
            }
            Sign::Bar(button) => button,
        };
        match pressed {
            BarButton::Speed if a.speed => {
                let speed = p.speed.get();
                let r = hit(ui, v, "control-button-playback-speed", at, true, t("Change speed"));
                let label = v.text(
                    ui,
                    &format!("{}×", crate::words::fraction(&speed.to_string())),
                    if speed.fract() == 0.0 { Text::BodyBold } else { Text::MarginalBold },
                );
                ui.painter().text_centered(r.rect, &label, ink(&r, speed != 1.0, true), 1.0);
                if r.clicked {
                    menu::toggle(ui.ctx, v, Kind::Speed, r.rect);
                }
            }
            BarButton::Back => {
                let (name, tip) = ("control-button-seek-back-15", t("Skip back 15 seconds"));
                if button(ui, v, at, name, Icon::Back15, tip, a.seek && !ad, false) {
                    v.act(Action::SeekBy(-15000));
                }
            }
            BarButton::Forward => {
                let (name, tip) = ("control-button-seek-forward-15", t("Skip forward 15 seconds"));
                if button(ui, v, at, name, Icon::Forward15, tip, a.seek && !ad, false) {
                    v.act(Action::SeekBy(15000));
                }
            }
            BarButton::Previous => {
                if button(ui, v, at, "control-button-skip-back", Icon::Previous, t("Previous"), p.can_go_back(), false)
                {
                    v.act(Action::Player(Command::Previous));
                }
            }
            BarButton::Next => {
                if button(ui, v, at, "control-button-skip-forward", Icon::Next, t("Next"), a.next, false) {
                    v.act(Action::Player(Command::Next));
                }
            }
            BarButton::Shuffle => self.shuffle(ui, v, at),
            BarButton::Repeat => {
                let repeat = p.repeat.get();
                let next = p.next_repeat();
                let label = match next {
                    Some(Repeat::Track) => "Enable repeat one",
                    Some(Repeat::Off) => "Disable repeat",
                    _ => "Enable repeat",
                };
                let icon = if repeat == Repeat::Track { Icon::RepeatOne } else { Icon::Repeat };
                let on = repeat != Repeat::Off;
                if button(ui, v, at, "control-button-repeat", icon, t(label), next.is_some(), on) {
                    v.act(Action::CycleRepeat);
                }
            }
            BarButton::SleepTimer => self.sleep(ui, v, at),
            _ => {}
        }
    }

    fn shuffle(&self, ui: &mut Ui, v: &mut View, at: Rect) {
        let p = &v.app.player;
        let shuffle = p.shuffle.get();
        let next = v.app.next_shuffle();
        let icon = if shuffle == Shuffle::Smart { Icon::SmartShuffle } else { Icon::Shuffle };
        let label = shuffle_label(shuffle, next, p.context.as_ref().map(|c| called(&c.uri, &c.name)));
        let enabled = p.has_context() && p.allowed.shuffle;
        if !button(ui, v, at, "control-button-shuffle", icon, &label, enabled, shuffle != Shuffle::Off) {
            return;
        }
        if v.app.can_smart_shuffle() && v.app.panels.shuffle_menu_count < 3 {
            menu::toggle(ui.ctx, v, Kind::Shuffle, at);
            if v.local.shell.menu.is_some() {
                v.act(Action::ShuffleMenuShown);
            }
        } else {
            v.act(Action::SetShuffle(next));
        }
    }

    fn sleep(&self, ui: &mut Ui, v: &mut View, at: Rect) {
        let options = v.app.timer.unwrap_or_default();
        let enabled = options.duration || options.end || (options.active && options.clear);
        let area = rect(at.min.x, at.min.y, self.timer, at.height());
        let mut tip = t("Sleep timer").to_string();
        if let Some(until) = v.app.timer_until {
            let left = (until - ui.ctx.time).max(0.0);
            let time = clock(left.ceil() as u64 * 1000);
            if left > 0.0 {
                ui.ctx.request_repaint_after(Duration::from_secs_f64(1.0 + left - left.ceil()));
            }
            if self.tells {
                v.write(ui, area.max + vec2(0.0, -24.0), &time, Text::Marginal, *GREEN);
            }
            tip.push(' ');
            tip.push_str(&time);
        }
        if button(ui, v, area, "control-button-sleep-timer", Icon::SleepTimer, &tip, enabled, options.active) {
            menu::toggle(ui.ctx, v, Kind::Sleep, area);
        }
    }
}

/// `fills`: the volume takes all the room that is left, so that both ends of the panel are in use. Without the volume the
/// signs share the room.
fn extras(ui: &mut Ui, v: &mut View, area: Rect, fills: bool) {
    v.mark(ui, "player-extras", area);
    let p = &v.app.player;
    let shows = |button| v.app.shows(button);
    let song = p.playing.as_ref().filter(|playing| sung(playing));
    if let Some(item) = song {
        // Also without the button: the menu of the window has to know whether there are any.
        v.act(Action::Want(Query::Lyrics(item.item.uri().clone())));
    }
    let lyrics = song.is_some() && shows(BarButton::Lyrics);
    let view = v.app.offers(BarButton::NowPlaying, false) && shows(BarButton::NowPlaying);
    let (queue, devices) = (shows(BarButton::Queue), shows(BarButton::Devices));
    let pip = p.has_context() && v.app.settings_info.capabilities.miniplayer && shows(BarButton::Miniplayer);
    let (full, rail) = (shows(BarButton::FullScreen), shows(BarButton::Volume));
    let count = |signs: &[bool]| signs.iter().filter(|shown| **shown).count() as f32;
    // Lyrics and the buttons of the sidebar keep 32 px. The trailing window
    // controls contract first, then the volume rail takes the remaining space.
    let shown = built_in::in_player(v.app, area.width() - signs(v.app, if fills { CLOSE } else { 250. }));
    let base_fixed = 32. * count(&[lyrics, view, queue, devices]) + shown.width;
    let trailing = count(&[pip, full]);
    // What the volume keeps when key and tempo come with their values, and when only with their button.
    let (wide, narrow) = if rail { (72. + 8., 52.) } else { (0., 0.) };
    let avail_full = (area.width() - base_fixed - trailing * 26. - wide).max(0.);
    // The values of key and tempo make room before a button has to go.
    // Its small button lets the window controls go down to 22 px, so that 20 px of the volume rail stay.
    let avail_compact = (area.width() - base_fixed - trailing * 22. - narrow).max(0.);
    let pill = shows(BarButton::KeyTempo);
    let (kt, kt_compact) = match pill {
        true => crate::key_tempo::bar_width(ui, v, if shown.all { avail_full } else { 0. }, avail_compact),
        false => (0., false),
    };
    let fixed = base_fixed + kt;
    let gap = if area.width() - kt < 210. || !rail { 0. } else { 8. };
    let room = area.width() - gap - fixed;
    let least = if kt > 0. && kt_compact { 22. } else { 26. };
    let volume = match rail {
        true => (room - trailing * 32.)
            .clamp(104., if fills { f32::MAX } else { 125. })
            .min((room - trailing * least).max(40.)),
        false => 0.,
    };
    let side = ((room - volume) / trailing.max(1.)).clamp(16., 32.);
    let mut x = area.max.x - trailing * side - fixed - volume - gap;
    // Between two signs, and half of that before the first one. Otherwise they stand at the end.
    let all = base_fixed / 32. + trailing + if kt > 0. { 1. } else { 0. };
    let apart = if fills && !rail { ((x - area.min.x) / all.max(1.)).max(0.) } else { 0. };
    x -= apart * (all - 0.5);
    if kt > 0. {
        crate::key_tempo::bar_pill(ui, v, x + kt, area.center().y, kt, kt_compact);
        x += kt + apart;
    } else {
        crate::key_tempo::no_room(v, rect(area.max.x, area.min.y, 0., area.height()));
    }
    let at = |x| rect(x, area.min.y, side, 32.0);
    let panel = |x| rect(x, area.min.y, 32.0, 32.0);
    if shown.has(BuiltIn::JumpToSong) {
        let (tip, enabled) = (t("Go to the playing song"), p.playing.is_some());
        if button(ui, v, panel(x), "jump-to-song", Icon::Locate, tip, enabled, false) {
            built_in::jump(v);
        }
        x += 32. + apart;
    }
    if shown.has(BuiltIn::SleepTimer) {
        let options = v.app.timer.unwrap_or_default();
        let tip = built_in::sleep_tip(v, ui.ctx.time);
        let area = panel(x);
        let enabled = options.duration || options.end || options.active;
        if button(ui, v, area, "sleep-timer", Icon::SleepTimer, &tip, enabled, options.active) {
            menu::toggle(ui.ctx, v, Kind::Sleep, area);
        }
        x += 32. + apart;
    }
    x = built_in::player_buttons(ui, v, x, area.min.y, shown, apart);
    if lyrics {
        let active = lyrics_shown(v);
        let enabled = active || has_lyrics(v);
        let tip = if enabled { "Lyrics" } else { "Looks like we don't have the lyrics for this song." };
        if button(ui, v, panel(x), "lyrics-button", Icon::Lyrics, t(tip), enabled, active) {
            toggle_lyrics(v, panel(x));
        }
        x += 32. + apart;
    }
    if view {
        panel_button(ui, v, panel(x), VIEW, Icon::NowPlaying, t("Now playing view"), RightPanel::NowPlaying);
        x += 32. + apart;
    }
    if queue {
        let area = panel(x);
        panel_button(ui, v, area, "control-button-queue", Icon::Queue, t("Queue"), RightPanel::Queue);
        if p.allowed.queue {
            queue_drop(ui, v, area);
        }
        x += 32. + apart;
    }
    if devices {
        let device = remote(v.app);
        let icon = device.map_or(Icon::Devices, |d| crate::panel::device_icon(&d.kind));
        panel_button(ui, v, panel(x), "connect-device-button", icon, t("Connect to a device"), RightPanel::Devices);
        x += 32. + apart;
    }
    if rail {
        let slide = slider::volume(ui, v, rect(x, area.min.y, volume, 32.0));
        x += volume + gap;
        x += built_in::volume(ui, v, x, area.center().y, shown, &slide);
    }
    if pip {
        let on = v.local.shell.window.miniplayer;
        let tip = t(if on { "Close Miniplayer" } else { "Open Miniplayer" });
        if button(ui, v, at(x), "pip-toggle-button", Icon::MiniPlayer, tip, true, on) {
            v.window.push(WindowRequest::Miniplayer(!on));
        }
        x += side + apart;
    }
    if full {
        let on = v.local.cinema.fullscreen();
        let icon = if on { Icon::ExitFullScreen } else { Icon::FullScreen };
        let tip = t(if on { "Exit full screen" } else { "Enter Full screen" });
        if button(ui, v, at(x), "fullscreen-mode-button", icon, tip, p.has_context(), false) {
            v.local.cinema.grow_from(at(x));
            v.local.cinema.toggle_fullscreen();
        }
    }
}

/// The button that opens the Now playing view where the closed panel leaves no strip.
const VIEW: &str = "now-playing-view-button";

pub(crate) fn view_button() -> Id {
    Id::new(("region", Id::new("player").0)).with(VIEW)
}

/// Whether the playing song has lyrics that can be shown.
pub(super) fn has_lyrics(v: &View) -> bool {
    let song = v.app.player.playing.as_ref().filter(|playing| sung(playing));
    let lyrics = song.and_then(|playing| v.app.store.lyrics_of(playing.item.uri()).ready());
    lyrics.is_some_and(|all| !all.lines.is_empty())
}

pub(super) fn lyrics_shown(v: &View) -> bool {
    v.local.cinema.lyrics() || v.app.page().route == Route::Lyrics
}

/// They grow out of `from`.
pub(super) fn toggle_lyrics(v: &mut View, from: Rect) {
    let active = lyrics_shown(v);
    if v.app.page().route == Route::Lyrics {
        v.act(if v.app.history.can_go(-1) { Action::Travel(-1) } else { Action::Go(Route::Home.into()) });
    } else if active && !v.local.cinema.fullscreen() {
        v.local.cinema.leave();
    } else {
        // Full screen stays as it is, only what it shows changes.
        v.local.cinema.grow_from(from);
        v.local.cinema.open(!active, v.local.cinema.fullscreen());
    }
}

fn queue_drop(ui: &mut Ui, v: &mut View, area: Rect) {
    let key = ui.make_id("queue-hover");
    let song = |u: &Uri| matches!(u.kind(), UriKind::Track | UriKind::Local | UriKind::Episode | UriKind::Album);
    let over = ui.ctx.drag_over::<Subject>(area)
        && ui.ctx.dragged::<Subject>().is_some_and(|s| !s.uris.is_empty() && s.uris.iter().all(song));
    let since = ui.ctx.take::<Option<f64>>(key).unwrap_or(ui.ctx.time);
    if !over {
        return;
    }
    if let Some(source) = ui.ctx.take_drop::<Subject>(area) {
        v.act(Action::Player(Command::AddToQueue(source.uris)));
        return;
    }
    ui.ctx.set(key, Some(since));
    let left = since + QUEUE_HOVER - ui.ctx.time;
    if left > 0.0 {
        ui.ctx.request_repaint_after(Duration::from_secs_f64(left));
    } else if v.app.panels.right_panel.open() != Some(RightPanel::Queue) {
        v.act(Action::RightButton { panel: RightPanel::Queue, same_subject: true });
    }
}

pub(super) fn connect(ctx: &mut Context, v: &mut View, order: Order, bar: Rect) {
    let remote = remote(v.app);
    let jam = v.app.jam.session.is_some();
    if remote.is_none() && !jam {
        return;
    }
    let style = v.app.theme().0.style.player;
    let below = if style == PlayerBar::Columns { APART } else { 0. };
    let area = rect(bar.min.x, bar.max.y + below, bar.width(), CONNECT);
    super::region_in(ctx, order, "connect", area, |ui| {
        let connecting = remote.is_some_and(|d| d.connecting);
        let colors = if connecting && !jam { *crate::theme::ELEVATED } else { *ACCENT };
        // On a ground of its own it is the lower end of that, with the same corners.
        let (ground, corner, inset) = match style {
            PlayerBar::Full => (area, 4., 8.),
            PlayerBar::Columns => (area, corner(v).min(CONNECT / 2.), 16.),
            PlayerBar::Floating => (rect(bar.min.x, bar.min.y, bar.width(), area.max.y - bar.min.y), corner(v), 16.),
            PlayerBar::Rounded => (rect(bar.min.x, bar.min.y, bar.width(), area.max.y - bar.min.y), corner(v), 28.),
        };
        let clip = std::mem::replace(&mut ui.clip, area);
        ui.painter().fill(ground, corner, colors.base);
        ui.clip = clip;
        let mut device = area;
        if jam {
            let right = area.max.x
                - remote.map_or(inset, |d| {
                    v.text(ui, &d.name, Text::SmallBold).size.x.min(area.width() * 0.5) + 48. + inset
                });
            // All of the strip leads to the Jam. With another device it ends where the name of that begins.
            let start = if crate::theme::is_original() { right - 180. } else { area.min.x + inset };
            crate::jam::inline(ui, v, Rect { min: vec2(start, area.min.y), max: vec2(right, area.max.y) }, true);
            device.min.x = right + 8.;
            if remote.is_some() {
                ui.painter().fill(rect(right, area.min.y + 4., 1., 16.), 0., colors.text);
            }
        }
        let Some(remote) = remote else { return };
        v.mark(ui, if connecting { "connect-bar-connecting" } else { "connect-bar-connected" }, area);
        let label = if jam {
            remote.name.to_string()
        } else {
            put(if connecting { "Connecting to {0}" } else { "Playing on {0}" }, &remote.name)
        };
        let layout = v.fit(ui, &label, Text::SmallBold, device.width() - inset - if jam { 32. } else { 56. });
        let x = area.max.x - layout.size.x - inset;
        ui.painter().icon(vec2(x - 16.0, area.center().y), 16.0, Icon::Devices, colors.text);
        ui.painter().text(vec2(x, area.center().y - layout.size.y * 0.5), &layout, colors.text);
        if hit(ui, v, "connect-bar", device, true, &label).clicked {
            if v.app.panels.right_panel.open() != Some(RightPanel::Devices) {
                ui.ctx.set_focus(Some(Id::new("right")));
            }
            v.act(Action::RightButton { panel: RightPanel::Devices, same_subject: true });
        }
    });
}

/// Whether the playing song came from Spotify's own choice and can be hidden from it.
pub(crate) fn can_hide(v: &View, uri: &Uri) -> bool {
    let p = &v.app.player;
    v.app.jam.session.is_none()
        && v.app.online
        && uri.kind() == UriKind::Track
        && p.context.is_some()
        && (p.queue.current_source == gravify_state::QueueSource::Autoplay
            || v.app.store.now_playing.view(uri).ready().is_some_and(|x| x.can_hide))
}

pub(crate) fn hide_song(v: &mut View, uri: &Uri) {
    let context = v.app.player.context.as_ref().map(|c| c.uri.clone());
    v.act(Action::Do(Change::Hide { uri: uri.clone(), context, to: true }));
    if v.app.player.allowed.next {
        v.act(Action::Player(Command::Next));
    }
}

pub(crate) fn remote(app: &gravify_state::App) -> Option<&gravify_state::Device> {
    let devices = &app.player.devices;
    devices
        .iter()
        .find(|d| !d.local && d.connecting && !d.name.is_empty())
        .or_else(|| devices.iter().find(|d| !d.local && d.active && !d.name.is_empty()))
}

/// What a press on the shuffle button does. Without a context there is nothing to name and nothing to press.
fn shuffle_label(now: Shuffle, next: Shuffle, context: Option<&str>) -> String {
    let Some(name) = context else { return t("Enable shuffle").into() };
    let (named, plain) = match (next, now) {
        (Shuffle::Smart, _) => ("Enable Smart Shuffle for {0}", "Enable Smart Shuffle"),
        (Shuffle::On, _) => ("Enable Shuffle for {0}", "Enable Shuffle"),
        (Shuffle::Off, Shuffle::Smart) => ("Disable Smart Shuffle for {0}", "Disable Smart Shuffle"),
        (Shuffle::Off, _) => ("Disable Shuffle for {0}", "Disable Shuffle"),
    };
    if name.is_empty() {
        t(plain).into()
    } else {
        put(named, name)
    }
}

fn next_tip(ui: &mut Ui, v: &mut View, r: &Response) {
    ui.ctx.access_label(r.id, t("Next"));
    let id = r.id.with("next-item");
    let start = ui.ctx.take::<Option<f64>>(id).unwrap_or(ui.ctx.time);
    if !(r.hovered || ui.ctx.shows_focus(r.id)) || ui.ctx.input.down || r.clicked {
        return;
    }
    ui.ctx.set(id, Some(start));
    let wait = start + crate::motion::shell::TIP - ui.ctx.time;
    if wait > 0.0 {
        ui.ctx.request_repaint_after(Duration::from_secs_f64(wait));
        return;
    }
    let Some(item) = v.app.player.upcoming().first() else { return };
    let info = song(&item.item);
    let by = info.artists.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ");
    let by = if by.is_empty() { info.by } else { &by };
    let by = if by.is_empty() { String::new() } else { format!(" • {by}") };
    // Title and names share the room in halves. What one of them leaves goes to the other.
    const ROOM: f32 = 298.;
    let (a, b) = (v.text(ui, info.title, Text::Body).size.x, v.text(ui, &by, Text::Body).size.x);
    let title = v.fit(ui, info.title, Text::Body, ROOM - b.min(ROOM / 2.));
    let by = v.fit(ui, &by, Text::Body, ROOM - a.min(ROOM / 2.));
    let start = if info.images.is_empty() { 8. } else { 44. };
    let size = vec2(start + title.size.x + by.size.x + 8., 40.);
    let area = widgets::tooltip::place(v.tip_anchor(r.rect), size, ui.ctx.screen, ui.ctx.pixels_per_point);
    let layer = ui.ctx.layer(id, Order::Tooltip);
    let _page = crate::theme::enter(crate::theme::Region::Page);
    let tip = &mut Ui::new(ui.ctx, layer, id, area);
    widgets::tooltip::surface(tip, area);
    if !info.images.is_empty() {
        let cover = rect(area.min.x + 8.0, area.min.y + 8.0, 24.0, 24.0);
        widgets::picture(tip, v, cover, info.images, info.uri.kind(), Shape::Square(*radius::BASE));
    }
    let at = vec2(area.min.x + start, area.center().y - title.size.y / 2.);
    tip.painter().text(at, &title, DARK.text);
    tip.painter().text(at + vec2(title.size.x, 0.), &by, DARK.subdued);
    v.mark(tip, "next-item-tooltip", area);
}

fn marquee(ui: &mut Ui, id: Id, area: Rect, width: f32) -> f32 {
    let overflow = width - area.width();
    let start = ui.ctx.take::<Option<f64>>(id);
    if overflow <= 0. || !ui.pointer_in(area) || ui.ctx.theme.reduce_motion {
        return 0.;
    }
    let start = start.unwrap_or(ui.ctx.time);
    ui.ctx.set(id, Some(start));
    let distance = ((ui.ctx.time - start) * crate::motion::shell::MARQUEE_SPEED) as f32;
    let offset = overflow - ((distance % (2. * overflow)) - overflow).abs();
    ui.ctx.request_repaint();
    offset
}

#[cfg(test)]
#[test]
fn the_shuffle_button_names_what_plays() {
    use Shuffle::*;
    let say = |now, next, name| shuffle_label(now, next, name);
    assert_eq!(say(Off, On, Some("Evening")), "Enable Shuffle for Evening");
    assert_eq!(say(On, Smart, Some("Evening")), "Enable Smart Shuffle for Evening");
    assert_eq!(say(On, Off, Some("Evening")), "Disable Shuffle for Evening");
    assert_eq!(say(Smart, Off, Some("Evening")), "Disable Smart Shuffle for Evening");
    assert_eq!(say(Off, On, Some("")), "Enable Shuffle");
    assert_eq!(say(Off, On, None), "Enable shuffle");
}

fn quality_row(ui: &mut Ui, v: &mut View, quality: &str, area: Rect) {
    let label = v.fit(ui, quality, Text::Marginal, area.width());
    let area = rect(area.min.x, area.min.y, label.size.x, area.height());
    ui.painter().text(area.min, &label, *GREEN);
    if !v.app.online {
        v.mark(ui, "context-item-info-quality", area);
        return;
    }
    let r = hit(ui, v, "context-item-info-quality", area, true, t("Audio quality"));
    if r.clicked && v.app.panels.right_panel.open() != Some(RightPanel::Puffin) {
        v.act(Action::RightButton { panel: RightPanel::Puffin, same_subject: true });
        ui.ctx.set_focus(Some(Id::new("right")));
    }
}
