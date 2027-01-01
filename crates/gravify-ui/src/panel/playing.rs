//! Now Playing uses the current report for the first screen. Cards arrive independently.
use super::{queue, song};
use crate::menus::Subject;
use crate::motion::{self, Curve};
use crate::pages::concert;
use crate::pages::lyrics::{self, Format};
use crate::singing;
use crate::theme::{self, radius, Text, DARK, ELEVATED, GREEN, RAISED};
use crate::view::View;
use crate::widgets::{self, Entry, Fill, Shape, Size, Song};
use crate::words::{called, count, put, t};
use crate::Icon;
use gravify_model::{EntityCard, Episode, ImageSet, OnTour, PlaylistItemContent, Track, Uri, UriKind};
use gravify_state::app::Dialog;
use gravify_state::player::Playing;
use gravify_state::{
    Action, ArtistPage, Canvas, Change, Location, NowPlaying, PlayingKind, Query, QueueSource, RightPanel, Route,
};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_metrics};
use std::sync::Arc;

#[derive(Default)]
struct CardState {
    uri: Option<Uri>,
    expanded: bool,
    portrait: bool,
    /// When this song was first drawn, and when its cards came in.
    since: f64,
    cards: Option<f64>,
}

/// The cards come in together once all of them are known, and do not wait longer than this for a slow one.
const CARDS_WAIT: f64 = 1.5;
const CARDS_IN: f64 = 0.3;
const CARDS_RISE: f32 = 24.;

fn track(now: &Playing) -> Option<&Track> {
    match &now.item {
        PlaylistItemContent::Track(track) if track.uri.kind() == UriKind::Track => Some(track),
        _ => None,
    }
}

/// How far the cards below the title are in, from 0 to 1. `None` while they are waited for.
fn cards_in(ui: &mut Ui, v: &View, now: &Playing, state: &mut CardState) -> Option<f32> {
    let time = ui.ctx.time;
    if state.cards.is_none() {
        let uri = now.item.uri();
        let waits = |view: bool| view && v.app.online && uri.kind() != UriKind::Local;
        let lyrics = uri.kind() == UriKind::Track && now.kind == PlayingKind::Audio;
        let missing = waits(matches!(v.app.store.now_playing.view(uri), gravify_state::View::Waiting))
            || waits(lyrics && matches!(v.app.store.lyrics.view(uri), gravify_state::View::Waiting))
            || waits(track(now).is_some_and(|track| {
                let artist = track.artists.first();
                artist.is_some_and(|a| matches!(v.app.store.artists.view(&a.uri), gravify_state::View::Waiting))
                    || matches!(v.app.store.credits.view(uri), gravify_state::View::Waiting)
            }));
        let left = state.since + CARDS_WAIT - time;
        if missing && left > 0. {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            return None;
        }
        // What was known from the start is simply there.
        state.cards = Some(if time > state.since { time } else { f64::NEG_INFINITY });
    }
    let part = (time - state.cards.unwrap_or(f64::NEG_INFINITY)) / CARDS_IN;
    if part >= 1. || ui.ctx.theme.reduce_motion {
        return Some(1.);
    }
    ui.ctx.request_repaint();
    Some(Curve::EASE_OUT.at(part as f32))
}

/// The next song is known before it starts, so that its cards are there at once.
fn prepare_next(v: &mut View) {
    let Some(next) = v.app.player.queue.upcoming.first().map(|row| row.item.uri().clone()) else { return };
    if next.kind() != UriKind::Track || !v.app.player.is_playing.get() {
        return;
    }
    v.act(Action::Want(Query::NowPlaying(next.clone())));
    v.act(Action::Want(Query::Lyrics(next.clone())));
    v.act(Action::Want(Query::Credits(next.clone())));
    if v.app.show_canvas && v.app.settings_info.capabilities.canvas {
        v.act(Action::Want(Query::Canvas(next)));
    }
}

fn right(panel: RightPanel) -> Action {
    Action::RightButton { panel, same_subject: true }
}

/// What stands on a moving picture is white in every theme.
fn on_video(canvas: bool, f: impl FnOnce()) {
    let _on = canvas.then(|| theme::enter(theme::Region::Media));
    f();
}

/// The panel opens by itself for an advertisement. It says what it is and where it plays.
fn advertisement(ui: &mut Ui, v: &mut View) {
    super::header(ui, v, "Advertisement");
    let words = match v.app.player.devices.iter().find(|d| d.active && !d.local) {
        Some(device) => put("Spotify plays it on {0}. The music goes on afterwards.", &device.name),
        None => t("It comes from Spotify. The music goes on afterwards.").to_owned(),
    };
    let text = ui.layout_text(&words, &Text::Small.style(false).line_height(20.).wrap(ui.available_width() - 32.));
    let area = ui.allocate(vec2(ui.available_width(), text.size.y + 16.));
    ui.painter().text(area.min + vec2(16., 8.), &text, DARK.subdued);
    v.mark(ui, "advertisement", area);
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    let Some(now) = &v.app.player.playing else {
        super::header(ui, v, "Now playing");
        let area = ui.available();
        let words = [t("Nothing playing"), t("Choose a song, an album or a playlist, and it appears here.")];
        if widgets::empty(ui, v, area, widgets::Mood::Asleep, words[0], words[1], Some(t("Search"))) {
            v.act(Action::Go(Route::Browse.into()));
        }
        return;
    };
    if now.kind == PlayingKind::Ad {
        return advertisement(ui, v);
    }
    let s = song(&now.item);
    // The pointer is over the panel, or the keyboard moved through it in the last frame.
    let within = ui.make_id("npv-focus-within");
    let area = ui.available();
    let shown = ui.pointer_in(area) || ui.ctx.take::<bool>(within);
    let first = ui.ctx.focus_count();
    let canvas = moving(v, now).is_some();
    let id = ui.make_id("npv-state");
    let mut state: CardState = ui.ctx.take(id);
    if state.uri.as_ref() != Some(s.uri) {
        state = CardState { uri: Some(s.uri.clone()), since: ui.ctx.time, ..Default::default() };
        restore_scroll_offset(ui, "npv", Vec2::ZERO);
    }
    let extra = if s.uri.kind() != UriKind::Local {
        v.act(Action::Want(Query::NowPlaying(s.uri.clone())));
        v.app.store.now_playing.view(s.uri).ready()
    } else {
        None
    };
    if s.uri.kind() == UriKind::Track && now.kind == PlayingKind::Audio {
        v.act(Action::Want(Query::Lyrics(s.uri.clone())));
    }
    if let Some(track) = track(now) {
        v.act(Action::Want(Query::Credits(track.uri.clone())));
        if let Some(first) = track.artists.first() {
            v.act(Action::Want(Query::Artist(first.uri.clone())));
        }
    }
    let cards = cards_in(ui, v, now, &mut state);
    if cards.is_some() {
        prepare_next(v);
    }
    // The contents scroll below the header, and what moves behind them starts at the top of the panel.
    ScrollArea::new().id("npv").insets(BAR, 0.).show(ui, |ui| {
        ui.spacing = 0.0;
        on_video(canvas, || {
            visual(ui, v, now, &s, &mut state);
            pills(ui, v, now, &s, extra, canvas);
            info(ui, v, &s, &now.item, shown, canvas);
        });
        let Some(cards) = cards else { return };
        let opacity = ui.opacity;
        ui.opacity *= cards;
        ui.space((CARDS_RISE * (1. - cards)).round());
        match &now.item {
            PlaylistItemContent::Track(track) if s.uri.kind() == UriKind::Track => {
                if now.kind == PlayingKind::Audio {
                    lyric_card(ui, v, track, &mut state);
                }
                if let Some(extra) = extra {
                    shelf(ui, v, "Related music videos", &extra.related_videos);
                    shelf(ui, v, "Related tracks", &extra.related_audio);
                }
                artist(ui, v, track);
                credits(ui, v, track);
                if let Some(extra) = extra {
                    extra.tour.iter().for_each(|tour| on_tour(ui, v, tour));
                    shelf(ui, v, "Merch", &extra.merch);
                }
            }
            PlaylistItemContent::Episode(e) => episode(ui, v, e, extra),
            _ => {}
        }
        up_next(ui, v);
        ui.opacity = opacity;
    });
    ui.ctx.set(id, state);
    let later = ui.ctx.focus_count();
    let bar = rect(area.min.x, area.min.y, area.width(), BAR);
    ui.interact(ui.make_id("npv-bar"), bar, Sense::Hover);
    let covered = (scroll_metrics(ui, "npv").position.y / 32.).clamp(0., 1.);
    if covered > 0. {
        let clip = ui.clip;
        ui.clip = clip.intersect(rect(area.min.x, bar.max.y, area.width(), area.height()));
        ui.painter().shadow(bar.translate(vec2(0., 6.)), 0., 10., theme::shade(0.6 * covered));
        ui.clip = clip;
        v.ground(ui, bar, 0., covered);
    }
    // Once the panel covers the Canvas, the header stands on the panel color.
    let over_video = canvas && covered < 0.5;
    ui.in_rect("npv-header", bar, |ui| on_video(over_video, || header(ui, v, now, &s, shown, over_video)));
    // Tab reaches the header first.
    ui.ctx.focus_first(first, later);
    let focused = ui.ctx.shows_focus_since(first);
    ui.ctx.set(within, focused);
    if focused && !shown {
        ui.ctx.request_repaint();
    }
}

/// The height of the header, which stays over the contents.
const BAR: f32 = 64.;
/// The darkest shade over a Canvas goes away under the pointer.
const CANVAS_REST_MS: f32 = 600.;

/// The Canvas of a song that plays, also while it is paused or another device plays it.
pub(crate) fn moving<'a>(v: &View<'a>, now: &Playing) -> Option<&'a Canvas> {
    let uri = now.item.uri();
    let on = v.app.settings_info.capabilities.canvas
        && v.app.online
        && v.app.show_canvas
        && now.kind == PlayingKind::Audio
        && uri.kind() == UriKind::Track;
    v.app.store.canvases.view(uri).ready().and_then(Option::as_ref).filter(|_| on)
}

/// The shades over a Canvas, all in the colour of the panel. `open` is how far its frame is expanded, `rest` goes away
/// under the pointer.
fn scrims(ui: &mut Ui, a: Rect, open: f32, rest: f32) {
    let ground = |alpha: f32| DARK.base.alpha(alpha);
    let mix = |from: f32, to: f32| from + (to - from) * open;
    // A pixel larger, so that the round edge of the picture does not shine through theirs.
    let over = a.expand(1.);
    let mut painter = ui.painter();
    let mut shade = |stops: &[(f32, Color)]| {
        painter.linear_gradient(over, *radius::PANEL + 1., Vec2::ZERO, vec2(0., 1.), stops);
    };
    shade(&[(0., ground(0.85)), (0.3, ground(0.))]);
    let clear = mix(0.55, 0.8);
    shade(&[(clear, ground(0.)), (mix(0.72, 0.9325), ground(0.8)), (mix(0.9, 0.99), ground(1.))]);
    if rest > 0. {
        let part = |alpha: f32| ground(alpha * rest);
        shade(&[(0., part(0.63)), (0.3, part(0.53)), (0.7, part(0.53)), (0.95, part(1.))]);
    }
}

fn block(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate(vec2(ui.available_width(), h)).shrink2(vec2(16.0, 0.0))
}

pub(crate) fn menu(ui: &Ui, v: &mut View, s: &Song) {
    v.open_menu(ui, Subject::one(s.uri, s.title, v.app.player.context.as_ref().map(|c| &c.uri)));
    if let Some(menu) = &mut v.local.menu {
        if s.uri.kind() == UriKind::Track {
            let on = v.app.show_canvas;
            menu.entries.push(Entry::Item {
                label: t(if on { "Hide Canvas" } else { "Show Canvas" }).into(),
                icon: None,
                enabled: true,
                action: Action::ShowCanvas(!on),
            });
        }
    }
}

fn header(ui: &mut Ui, v: &mut View, now: &Playing, s: &Song, shown: bool, canvas: bool) {
    let ink = if canvas { DARK.text } else { DARK.subdued };
    let slide = motion::fade(ui.ctx, ui.make_id("npv-header"), shown, 300., Curve::EASE_OUT);
    let a = block(ui, 64.0);
    let y = a.center().y;
    let opacity = ui.opacity;
    ui.opacity *= slide;
    let hide = widgets::icon_button_in(
        ui,
        v,
        "hide",
        vec2(a.min.x + 8. - 16. * (1. - slide), y),
        Icon::PanelClose,
        16.0,
        false,
        shown,
        t("Hide Now Playing view"),
        ink,
    );
    v.mark(ui, "close-panel", hide.rect);
    if hide.clicked {
        v.act(Action::CloseRight);
        let strip = v.app.panels.strip();
        ui.ctx.focus_with_keys(if strip {
            Id::new("NPV_PEEK_EXPAND_BUTTON")
        } else {
            crate::shell::player::view_button()
        });
    }
    let center = vec2(a.max.x - 48.0, y);
    let more = widgets::icon_button_in(ui, v, "more", center, Icon::More, 16.0, false, shown, t("More options"), ink);
    v.mark(ui, "more-button", more.rect);
    if more.clicked {
        menu(ui, v, s);
    }
    let expand = widgets::icon_button_in(
        ui,
        v,
        "expand",
        vec2(a.max.x - 16.0, y),
        Icon::Expand,
        16.0,
        false,
        shown,
        t("Expand Now Playing view"),
        ink,
    );
    ui.opacity = opacity;
    v.mark(ui, "npv-expand", expand.rect);
    if expand.clicked {
        v.local.cinema.grow_from(expand.rect);
        v.local.cinema.open(false, false);
    }
    let p = &v.app.player;
    let c = p.context.as_ref();
    let title;
    let text = match p.queue.current_source {
        QueueSource::User => t("Queue"),
        QueueSource::Autoplay => {
            title = put("Based on {0}", c.map_or("", |c| called(&c.uri, &c.name)));
            &title
        }
        _ if s.uri.kind() == UriKind::Local => t("Local Files"),
        _ => c.map(|c| called(&c.uri, &c.name)).filter(|name| !name.is_empty()).unwrap_or(t("Now playing")),
    };
    let label = v.text(ui, text, Text::BodyBold);
    let left = a.min.x + 28. * slide;
    let room = rect(left, y - 11., a.max.x - 64. * slide - FADE - left, 22.);
    let id = ui.make_id("context");
    ui.focusable(id);
    let r = ui.interact(id, room, Sense::Click);
    run(ui, v, id.with("run"), room, label.size.x, "npv-context-marquee", |ui, _, at| {
        ui.painter().text(at, &label, DARK.text);
        if r.hovered || ui.ctx.shows_focus(id) {
            widgets::underline(ui, Rect::from_min_size(at, label.size), DARK.text);
        }
    });
    v.mark(ui, "npv-context", room);
    v.mark(ui, "npv-context-name", Rect::from_min_size(room.min, vec2(label.size.x, room.height())));
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    ui.ctx.access_label(id, text);
    let open = r.clicked || r.middle_clicked;
    if p.queue.current_source == QueueSource::User {
        if open {
            v.act(right(RightPanel::Queue));
        }
    } else if s.uri.kind() == UriKind::Local {
        if open {
            v.act(Action::Go(Route::LocalFiles.into()));
        }
    } else if let Some(c) = c {
        v.menu_on(ui, &r, &c.uri, called(&c.uri, &c.name), None);
        if open {
            if let Some(route) = Route::of(&c.uri) {
                let mut dest = Location::from(route);
                if !now.uid.is_empty() && c.uri.kind() != UriKind::Artist {
                    dest = dest.with("uid", &now.uid).with("uri", s.uri.as_str());
                }
                v.act(Action::Go(dest));
            }
        }
    }
}

fn visual(ui: &mut Ui, v: &mut View, now: &Playing, s: &Song, state: &mut CardState) {
    let online = v.app.online;
    let video = online && now.kind == PlayingKind::Video;
    let width = ui.available_width();
    if let Some(device) = crate::shell::remote(v.app).filter(|_| video) {
        return elsewhere(ui, v, device);
    }
    let canvas = moving(v, now);
    let ratio = if video {
        9.0 / 16.0
    } else if canvas.is_some() && state.portrait {
        14.5 / 9.0
    } else {
        1.0
    };
    let id = ui.make_id("canvas");
    let resize = Curve(0.0, 0.0, 0.0, 1.0);
    let ratio = motion::transition(ui.ctx, id, ratio, motion::VISUAL_RESIZE_MS, resize);
    let a = block(ui, (width - 32.0) * ratio);
    if online
        && !video
        && v.app.show_canvas
        && v.app.settings_info.capabilities.canvas
        && s.uri.kind() == UriKind::Track
    {
        v.act(Action::Want(Query::Canvas(s.uri.clone())));
    }
    // The frame is the room in the layout. A Canvas fills the panel behind everything else.
    let place = match canvas {
        Some(_) => rect(a.min.x - 16., a.min.y - BAR, width, width * 16. / 9.),
        None => a,
    };
    let source = if video {
        Some(super::VideoSource::Item(s.uri.clone()))
    } else {
        canvas.filter(|c| !c.url.is_empty()).map(|c| super::VideoSource::Canvas(c.url.clone()))
    };
    if !source.as_ref().is_some_and(|source| v.local.video.covers(ui.ctx, source)) {
        widgets::canvas_still(ui, v, place, s, canvas);
    }
    if let Some(source) = source {
        v.local.video.draw(ui, place, source);
    }
    if canvas.is_some() {
        let open = motion::fade(ui.ctx, id.with("open"), state.portrait, motion::VISUAL_RESIZE_MS, resize);
        let rest = motion::fade(ui.ctx, id.with("rest"), !ui.pointer_in(place), CANVAS_REST_MS, resize);
        scrims(ui, place, open, rest);
        v.mark(ui, "canvas-surface", place);
    }
    v.mark(
        ui,
        if video {
            "video-player-npv"
        } else if canvas.is_some() {
            "canvas"
        } else {
            "cover-art-slot"
        },
        a,
    );
    let r = ui.interact(id, a, Sense::Click);
    if r.secondary_clicked {
        menu(ui, v, s);
    }
    if video {
        if r.clicked {
            v.act(Action::TogglePlay);
        }
        if ui.pointer_in(a) {
            video_controls(ui, v, a);
        }
    } else if canvas.is_some() {
        if r.clicked {
            state.portrait = !state.portrait;
        }
    } else {
        crate::dialogs::cover::source(ui, v, &r, s.images, s.uri.kind(), *radius::PANEL, s.uri, s.title);
    }
    crate::menus::drag(ui, &r, || Subject::one(s.uri, s.title, None));
}

/// What stands in for a video that another device plays.
fn elsewhere(ui: &mut Ui, v: &mut View, device: &gravify_state::Device) {
    let width = ui.available_width();
    let a = ui.allocate(vec2(width, width * 9. / 16.));
    ui.painter().fill(a, *radius::PANEL, Color::BLACK);
    v.mark(ui, if device.connecting { "npv-connecting" } else { "npv-connected" }, a);
    let _black = theme::enter(theme::Region::Media);
    let label = put(if device.connecting { "Connecting to {0}" } else { "Playing on {0}" }, &device.name);
    let text = v.wrapped(ui, &label, Text::Small, a.width() - 32., 2);
    // The line and the button below it are 16 px apart and stand in the middle together.
    let top = (a.center().y - (text.size.y + 48.) / 2.).round();
    ui.painter().text_centered(rect(a.min.x + 16., top, a.width() - 32., text.size.y), &text, DARK.text, 1.0);
    let change = t("Select another device");
    let half = v.text(ui, change, Text::SmallBold).size.x / 2. + 16.;
    let at = vec2((a.center().x - half).round(), top + text.size.y + 16.);
    let r = widgets::button(ui, v, "device", at, change, Fill::Outline, Size::Small);
    v.mark(ui, "npv-select-device", r.rect);
    if r.clicked {
        v.act(right(RightPanel::Devices));
    }
}

pub(crate) fn destination(item: &PlaylistItemContent, kind: PlayingKind) -> &Uri {
    match item {
        PlaylistItemContent::Track(track) if kind == PlayingKind::Video => {
            track.artists.first().map_or(&track.uri, |a| &a.uri)
        }
        PlaylistItemContent::Track(track) => track.album.as_ref().map_or(&track.uri, |a| &a.uri),
        PlaylistItemContent::Episode(e) if e.is_chapter || e.uri.kind() == UriKind::Chapter => {
            e.show_uri.as_ref().unwrap_or(&e.uri)
        }
        PlaylistItemContent::Episode(e) => &e.uri,
    }
}

/// The last pixels of the room of a line, where too much text fades out.
const FADE: f32 = 6.;

/// One line of what plays. Too much text fades out behind `area` and moves to and fro under the pointer.
fn run(
    ui: &mut Ui,
    v: &mut View,
    id: Id,
    area: Rect,
    width: f32,
    mark: &str,
    paint: impl FnOnce(&mut Ui, &mut View, Vec2),
) {
    let overflow = width - area.width();
    if overflow <= 0.5 {
        return paint(ui, v, area.min);
    }
    let since = ui.ctx.take::<Option<f64>>(id).unwrap_or(ui.ctx.time);
    let mut dx = 0.;
    if ui.pointer_in(area) && !ui.ctx.theme.reduce_motion {
        ui.ctx.set(id, Some(since));
        let elapsed = ui.ctx.time - since - motion::TITLE_MARQUEE_DELAY;
        if elapsed <= 0. {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(-elapsed));
        } else {
            ui.ctx.request_repaint();
        }
        let offset = (elapsed.max(0.) as f32 * motion::TITLE_MARQUEE_SPEED) % (2. * overflow);
        dx = offset.min(2. * overflow - offset);
    }
    widgets::run_out(ui, area, dx > 0., |ui| paint(ui, v, area.min - vec2(dx, 0.)));
    if dx > 0. {
        v.mark(ui, mark, area.translate(vec2(-dx, 0.)));
    }
}

/// The buttons between the picture and the title.
fn pills(ui: &mut Ui, v: &mut View, now: &Playing, s: &Song, extra: Option<&NowPlaying>, canvas: bool) {
    let video = now.kind == PlayingKind::Video;
    // This computer plays the sound of a music video, so the switch would only begin the song again. Another device may
    // show the picture.
    let alternate = extra.and_then(|e| e.alternate.as_ref()).filter(|_| video || crate::shell::remote(v.app).is_some());
    let chapters = extra.is_some_and(|e| !e.chapters.is_empty());
    if !v.app.online || alternate.is_none() && !chapters {
        return;
    }
    let area = block(ui, 48.0);
    let colors = if canvas { theme::OVER_MEDIA } else { *theme::TINTED };
    let mut at = area.min + vec2(0., 16.);
    if let Some(uri) = alternate {
        let label = t(if video { "Switch to audio" } else { "Switch to video" });
        let icon = if video { Icon::Music } else { Icon::MusicVideo };
        let width = v.text(ui, label, Text::SmallBold).size.x + 56.0;
        if super::action_pill(ui, v, rect(at.x, at.y, width, 32.), label, icon, colors) {
            v.act(Action::Player(gravify_state::Command::PlayItems {
                context: v.app.player.context.as_ref().map(|c| c.uri.clone()),
                items: Arc::from([uri.clone()]),
                start: 0,
                shuffle: None,
            }));
        }
        at.x += width + 8.;
    }
    if chapters {
        let label = t("Chapters");
        let area = rect(at.x, at.y, v.text(ui, label, Text::SmallBold).size.x + 52., 32.);
        if widgets::pill(ui, v, area, label, Icon::List, 4., colors) {
            v.act(Action::Go(Location::from(Route::Episode(s.uri.id().into())).with("episodeTab", "chapters")));
        }
        v.mark(ui, "npv-chapters", area);
    }
}

fn info(ui: &mut Ui, v: &mut View, s: &Song, item: &PlaylistItemContent, shown: bool, canvas: bool) {
    let a = block(ui, 95.0);
    let size = if a.width() >= 320.0 { 24.0 } else { 16.0 };
    let y = a.min.y + 42.0;
    let saved = v.app.store.is_curated(s.uri);
    let uris = Arc::from([s.uri.clone()]);
    let local = s.uri.kind() == UriKind::Local;
    v.act(Action::Want(Query::Saved(Arc::clone(&uris))));
    let ink = if canvas { DARK.text } else { DARK.subdued };
    let save = widgets::save_button_in(
        ui,
        v,
        "save",
        vec2(a.max.x - size * 0.5, y),
        size,
        (s.uri, saved),
        true,
        t(if saved {
            "Add to playlist"
        } else if s.uri.kind() == UriKind::Episode {
            "Save to Your Episodes"
        } else {
            "Save to your Liked Songs"
        }),
        ink,
    );
    v.mark(ui, "npv-save", save.rect);
    if save.clicked {
        v.act(if s.uri.kind().can_be_curated() {
            Action::Curate(s.uri.clone())
        } else {
            Action::Do(Change::Save { uris, to: !saved })
        });
    }
    // The share button keeps its gap of 12 while it is hidden.
    let mut end = a.max.x - size - 12.;
    if crate::shell::player::can_hide(v, s.uri) {
        let center = vec2(end - size * 0.5, y);
        let r =
            widgets::icon_button_in(ui, v, "hide-song", center, Icon::Close, size, false, true, t("Hide song"), ink);
        v.mark(ui, "npv-hide", r.rect);
        if r.clicked {
            crate::shell::player::hide_song(v, s.uri);
        }
        end -= size + 12.;
    }
    if !local {
        let grown = motion::fade(ui.ctx, ui.make_id("npv-share"), shown, 300., Curve::EASE_OUT);
        if grown > 0. {
            let opacity = ui.opacity;
            ui.opacity *= grown;
            let share = widgets::icon_button_in(
                ui,
                v,
                "share",
                vec2(end - 12., y),
                Icon::Share,
                size,
                false,
                shown,
                crate::menus::copy_label(s.uri.kind()),
                ink,
            );
            ui.opacity = opacity;
            v.mark(ui, "npv-share", share.rect);
            if share.clicked {
                v.act(Action::Copy {
                    text: format!("https://open.spotify.com/{}/{}", s.uri.kind().as_str(), s.uri.id()),
                    is_link: true,
                });
            }
        }
        end -= 24. * grown;
    }
    end -= 12.;
    let room = (end - FADE - a.min.x).max(1.);
    let full = v.text(ui, s.title, Text::TitleSmall);
    let place = rect(a.min.x, a.min.y + 16., full.size.x.min(room), full.size.y);
    let id = ui.make_id("npv-title");
    ui.focusable(id);
    let r = ui.interact(id, place, Sense::Click);
    v.mark(ui, "npv-title", place);
    run(ui, v, id.with("run"), place, full.size.x, "npv-marquee", |ui, _, at| {
        ui.painter().text(at, &full, DARK.text);
        if !local && (r.hovered || ui.ctx.shows_focus(id)) {
            let line = (at.y + full.size.y * 0.86).round();
            ui.painter().line(vec2(at.x, line), vec2(at.x + full.size.x, line), 2., DARK.text);
        }
    });
    if r.secondary_clicked {
        menu(ui, v, s);
    }
    if (r.clicked || r.middle_clicked) && !local {
        if let Some(p) = &v.app.player.playing {
            v.act(Action::Open(destination(item, p.kind).clone()));
        }
    }
    crate::menus::drag(ui, &r, || Subject::one(s.uri, s.title, None));
    // White over the moving picture, like everything else there.
    let line = rect(a.min.x, a.min.y + 47., room, 20.);
    let show = match item {
        PlaylistItemContent::Episode(e) => e.show_uri.as_ref().map(|uri| (&*e.show_name, uri)),
        _ => None,
    };
    let names: Vec<_> = show.into_iter().chain(s.artists.iter().map(|a| (&*a.name, &a.uri))).collect();
    if names.is_empty() {
        let text = v.fit(ui, s.by, Text::Small, room);
        ui.painter().text(line.min, &text, ink);
        return;
    }
    let comma = v.text(ui, ", ", Text::Small);
    let width = names.iter().map(|(name, _)| v.text(ui, name, Text::Small).size.x).sum::<f32>()
        + (names.len() - 1) as f32 * comma.size.x;
    run(ui, v, id.with("by"), line, width, "npv-byline-marquee", |ui, v, mut at| {
        for (n, (name, uri)) in names.into_iter().enumerate() {
            if n > 0 {
                ui.painter().text(at, &comma, ink);
                at.x += comma.size.x;
            }
            let size = widgets::link(ui, v, id.with(n), at, name, Text::Small, ink, 1e5, uri);
            v.mark(ui, "npv-artist", Rect::from_min_size(at, size));
            at.x += size.x;
        }
    });
}

fn lyric_card(ui: &mut Ui, v: &mut View, track: &Track, state: &mut CardState) {
    if matches!(v.app.store.now_playing.view(&track.uri), gravify_state::View::Waiting) && v.app.online {
        // The colour of the card comes with it. Without it the card would change its colour before the eyes.
        return;
    }
    let Some(lines) = v.app.store.lyrics.view(&track.uri).ready().filter(|l| !l.lines.is_empty()) else { return };
    let ours = !v.app.settings.classic_lyrics;
    let height = if !state.expanded {
        if ours {
            singing::Host::closed(v.app.lyrics_scale())
        } else {
            177.
        }
    } else if ours {
        (ui.clip.height() - 32.).clamp(320., 640.)
    } else {
        420.
    };
    let height = if ours {
        let id = ui.make_id("lyric-card-height");
        motion::transition(ui.ctx, id, height, motion::CARD_GROWS_MS, Curve::PRODUCTIVE)
    } else {
        height
    };
    let a = block(ui, height);
    ui.space(16.0);
    if !a.intersects(&ui.clip) {
        return;
    }
    let _cover = theme::enter(theme::Region::Media);
    let (bg, ink, _) = theme::lyric_colors(v.app, track);
    ui.painter().fill(a, *radius::PANEL, bg);
    v.mark(ui, "lyrics-npv-section", a);
    let at = a.min + Vec2::splat(16.0);
    let heading = t(if state.expanded || ours { "Lyrics" } else { "Lyrics preview" });
    v.write(ui, at, heading, Text::BodyBold, ink);
    let button = ui.make_id("more lyrics");
    if state.expanded && (ui.pointer_in(a) || ui.ctx.focused().is_some_and(|id| ui.ctx.shows_focus(id))) {
        for (x, full, icon, label) in
            [(32.0, false, Icon::Expand, "Open in cinema mode"), (68.0, true, Icon::FullScreen, "Enter full screen")]
        {
            let r =
                widgets::icon_button(ui, v, label, vec2(a.max.x - x, at.y + 11.0), icon, 16.0, false, true, t(label));
            v.mark(ui, label, r.rect);
            if r.clicked {
                v.local.cinema.grow_from(a);
                v.local.cinema.open(true, full);
            }
        }
    }
    let format = if state.expanded { Format::Card } else { Format::Preview };
    // The official card keeps room for its button below the lines. Ours has the button over them, as long as it is shown.
    let rest = if state.expanded && !ours { 112. } else { singing::Host::AROUND };
    let body =
        rect(at.x, at.y + 38., a.width() - 32., a.height() - rest - if state.expanded && ours { 16. } else { 0. });
    if ours {
        ui.in_rect("our-lyric-card", body, |ui| {
            singing::lines(ui, v, track, lines, singing::Host::Card { open: state.expanded }, [bg, ink])
        });
    } else {
        ui.in_rect(("lyric-card", format), body, |ui| {
            ui.clip = ui.clip.intersect(body);
            lyrics::lines(ui, v, track, lines, format, None);
        });
    }
    if !state.expanded && !ours {
        // The lines fade out 64 to 16 px above the lower edge.
        let y = a.max.y - 64.;
        ui.painter().gradient(rect(a.min.x, y, a.width(), 48.), 0., bg.alpha(0.), bg, vec2(0., 1.));
        // Between the round corners.
        let side = radius::PANEL.clamp(8., 16.);
        ui.painter().fill(rect(a.min.x + side, y + 48., a.width() - 2. * side, 16.), 0., bg);
    }
    let on = ui.pointer_in(a) || ui.ctx.shows_focus(button);
    let shown = motion::fade(ui.ctx, button.with("shown"), on, 200., Curve::EASE);
    let label = t(if state.expanded { "Show less" } else { "Show more" });
    let x = a.max.x - v.text(ui, label, Text::SmallBold).size.x - 48.0;
    let (opacity, clip) = (ui.opacity, ui.clip);
    ui.opacity *= shown;
    ui.clip = clip.intersect(a);
    let at = vec2(x, a.max.y - 48. + 25.6 * (1. - shown));
    let r = widgets::button(ui, v, "more lyrics", at, label, Fill::White, Size::Small);
    (ui.opacity, ui.clip) = (opacity, clip);
    if shown > 0. {
        v.mark(ui, label, r.rect);
    }
    if r.clicked {
        state.expanded = !state.expanded;
    }
}

fn shelf(ui: &mut Ui, v: &mut View, title: &'static str, items: &[EntityCard]) {
    if items.is_empty() {
        return;
    }
    let a = block(ui, 207.0);
    ui.space(16.0);
    if !a.intersects(&ui.clip) {
        return;
    }
    v.write(ui, a.min, t(title), Text::BodyBold, DARK.text);
    let area = rect(a.min.x - 8.0, a.min.y + 30.0, a.width() + 8.0, 177.0);
    carousel(ui, v, title, area, items, 194.0);
}

pub(crate) fn carousel(ui: &mut Ui, v: &mut View, title: &'static str, area: Rect, items: &[EntityCard], w: f32) {
    ui.in_rect(title, area, |ui| {
        let stride = w + 16.0;
        ScrollArea::horizontal().id("related").show(ui, |ui| {
            let all = ui.allocate(vec2(stride * items.len() as f32, area.height()));
            let first = ((ui.clip.min.x - all.min.x) / stride) as usize;
            for (i, item) in items.iter().enumerate().skip(first).take((area.width() / stride).ceil() as usize + 1) {
                let at = all.min + vec2(i as f32 * stride + 8.0, 8.0);
                let img = rect(at.x, at.y, w, w * 9.0 / 16.0);
                widgets::picture(ui, v, img, &item.images, item.kind, Shape::Square(*radius::BASE));
                let label = v.clamped(ui, &item.title, Text::Body, w - 28., 1);
                ui.painter().text(vec2(at.x, img.max.y + 8.0), &label, DARK.text);
                let by = v.fit(ui, &item.subtitle, Text::Small, w - 28.);
                ui.painter().text(vec2(at.x, img.max.y + 32.0), &by, DARK.subdued);
                let id = ui.make_id(i);
                let card = rect(at.x, at.y, w, area.height() - 8.);
                ui.focusable(id);
                let r = ui.interact(id, card, Sense::Click);
                ui.focus_ring(id, card, *radius::CARD);
                v.mark(ui, "npv-related", card);
                v.mark(ui, "video-card-image", img);
                let mut play = false;
                if ui.pointer_in(card) || ui.ctx.shows_focus(id) {
                    let center = vec2(at.x + w - 8., img.max.y + 30.);
                    let tip = t("More options");
                    let more = widgets::icon_button(ui, v, ("more", i), center, Icon::More, 16., false, true, tip);
                    v.mark(ui, "npv-related-more", more.rect);
                    if more.clicked {
                        play = true;
                        v.open_menu(ui, Subject::one(&item.uri, &item.title, None));
                    }
                }
                if item.uri.is_playable_item()
                    && item.track.as_ref().is_none_or(|t| t.playable)
                    && (ui.pointer_in(card)
                        || ui.ctx.shows_focus(id)
                        || ui.ctx.shows_focus(ui.make_id(("related-play", i))))
                {
                    let current = v.app.player.playing.as_ref().is_some_and(|p| p.item.uri() == &item.uri);
                    let b = widgets::play_button(
                        ui,
                        v,
                        ("related-play", i),
                        img.max - Vec2::splat(28.),
                        40.,
                        current && v.app.player.is_playing.get(),
                    );
                    v.mark(ui, "npv-related-play", b.rect);
                    play |= b.clicked;
                    if b.clicked {
                        v.act(if current {
                            Action::TogglePlay
                        } else {
                            Action::Player(gravify_state::Command::PlayItems {
                                context: None,
                                items: [item.uri.clone()].into(),
                                start: 0,
                                shuffle: None,
                            })
                        });
                    }
                }
                if r.clicked && !play {
                    let product = v
                        .app
                        .player
                        .playing
                        .as_ref()
                        .and_then(|now| v.app.store.now_playing.view(now.item.uri()).ready())
                        .and_then(|details| details.merch_links.get(&item.uri))
                        .filter(|url| url.starts_with("https://"));
                    if let Some(url) = product {
                        v.act(Action::OpenUrl(url.to_string()));
                    } else {
                        v.act(Action::Open(item.uri.clone()));
                    }
                }
                v.menu_on(ui, &r, &item.uri, &item.title, None);
            }
        });
    });
}

fn card(ui: &mut Ui, v: &mut View, title: &'static str, h: f32) -> Rect {
    card_at(ui, v, title, h, 16.)
}

/// A card with its title `y` below the upper edge. Returns the room inside of the padding.
fn card_at(ui: &mut Ui, v: &mut View, title: &'static str, h: f32, y: f32) -> Rect {
    let a = block(ui, h);
    ui.space(16.0);
    ui.painter().fill(a, *radius::PANEL, RAISED.base);
    v.write(ui, a.min + vec2(16., y), t(title), Text::BodyBold, DARK.text);
    v.mark(ui, title, a);
    a.shrink(16.0)
}

fn artist(ui: &mut Ui, v: &mut View, track: &Track) {
    let Some(first) = track.artists.first() else { return };
    let uri = &first.uri;
    v.act(Action::Want(Query::Artist(uri.clone())));
    let Some(a) = v.app.store.artists.view(uri).ready().filter(|a| !a.bio.is_empty()) else { return };
    let landscape = |i: &&ImageSet| i.sources.first().is_some_and(|i| i.width.unwrap_or(1) >= i.height.unwrap_or(1));
    let header = Some(&a.header_image).filter(|i| !i.sources.is_empty());
    let wide = a.gallery.iter().find(landscape).or(header);
    let width = ui.available_width() - 32.;
    let bio = v.wrapped(ui, &crate::pages::artist::about::opening(&a.bio), Text::Small, width - 32., 3);
    let top = if wide.is_some() {
        (width / 1.5).round()
    } else if a.avatar.sources.is_empty() {
        226.
    } else {
        134.
    };
    let listeners = (a.monthly_listeners > 0).then(|| {
        let label = count("{0} monthly listener", "{0} monthly listeners", a.monthly_listeners);
        v.wrapped(ui, &label, Text::Body, width - 32., 2)
    });
    // Leave room for either label so the Follow button stays put when clicked.
    let extra = listeners.as_ref().map_or(0., |text| {
        let button =
            v.text(ui, t("Following"), Text::SmallBold).size.x.max(v.text(ui, t("Follow"), Text::SmallBold).size.x)
                + 34.;
        if text.size.x + 8. + button > width - 32. {
            text.size.y + 4.
        } else {
            0.
        }
    });
    let area = block(ui, top + 114. + extra + bio.size.y);
    ui.space(16.);
    v.mark(ui, "About the artist", area);
    if !area.intersects(&ui.clip) {
        return;
    }
    ui.painter().fill(area, *radius::PANEL, RAISED.base);
    let r = ui.interact(ui.make_id("artist-card"), area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let head = rect(area.min.x, area.min.y, area.width(), top);
    if let Some(images) = wide {
        let still = !r.hovered || ui.ctx.theme.reduce_motion;
        let zoom = motion::transition(ui.ctx, r.id, if still { 1. } else { 1.03 }, motion::ABOUT_ZOOM, Curve::LINEAR);
        widgets::picture_closer(ui, v, head, images, Shape::Ground(*radius::PANEL), zoom);
        let half = rect(head.min.x, head.min.y, head.width(), head.height() / 2.);
        let shade = Color::BLACK.alpha(0.5);
        ui.painter().gradient(half, *radius::PANEL, shade, shade.alpha(0.), vec2(0., 1.));
    } else {
        let side = if a.avatar.sources.is_empty() { 172. } else { 80. };
        let at = area.min + vec2(16., 54.);
        widgets::picture(ui, v, rect(at.x, at.y, side, side), &a.avatar, UriKind::Artist, Shape::Round);
    }
    let title = area.min + Vec2::splat(16.);
    let ink = if wide.is_some() { theme::OVER_MEDIA.text } else { DARK.text };
    let title = Rect::from_min_size(title, v.write(ui, title, t("About the artist"), Text::BodyBold, ink));
    if r.hovered && ui.pointer_in(title) {
        widgets::underline(ui, title, ink);
    }
    let at = vec2(area.min.x + 16., head.max.y + 16.);
    let name = widgets::link(ui, v, "artist-name", at, &a.name, Text::BodyBold, DARK.text, area.width() - 56., uri);
    let on_name = ui.pointer_in(Rect::from_min_size(at, name));
    if a.verified {
        ui.painter().icon(at + vec2(name.x + 12., 11.), 16., Icon::Verified, theme::ANNOUNCEMENT);
    }
    let row = at.y + 46.;
    if let Some(text) = listeners {
        let y = if extra > 0. { row - 16. } else { row - text.size.y / 2. };
        ui.painter().text(vec2(at.x, y), &text, DARK.subdued);
    }
    let on_follow = follow(ui, v, "follow", vec2(area.max.x - 16., row + extra), uri);
    ui.painter().text(vec2(at.x, at.y + 74. + extra), &bio, DARK.subdued);
    if r.clicked && !on_name && !on_follow {
        v.act(Action::ShowDialog(Some(Dialog::Artist(uri.clone()))));
    }
    v.menu_on(ui, &r, uri, &a.name, None);
}

/// The Follow button with the middle of its right edge at `end`. Tells whether the pointer is on it.
pub(crate) fn follow(ui: &mut Ui, v: &mut View, id: impl std::hash::Hash, end: Vec2, uri: &Uri) -> bool {
    let uris = Arc::from([uri.clone()]);
    v.act(Action::Want(Query::Saved(Arc::clone(&uris))));
    let followed = v.app.store.saved.get(uri).unwrap_or(false);
    let label = t(if followed { "Following" } else { "Follow" });
    let x = end.x - v.text(ui, label, Text::SmallBold).size.x - 34.0;
    let r = widgets::button(ui, v, id, vec2(x, end.y - 16.), label, Fill::Outline, Size::Small);
    v.mark(ui, "npv-follow", r.rect);
    if r.clicked {
        v.act(Action::Do(Change::Save { uris, to: !followed }));
    }
    ui.pointer_in(r.rect)
}

fn credits(ui: &mut Ui, v: &mut View, track: &Track) {
    v.act(Action::Want(Query::Credits(track.uri.clone())));
    let Some(c) = v.app.store.credits.view(&track.uri).ready() else { return };
    let mut people = crate::credits::people(c, &track.artists);
    people.truncate(3);
    if people.is_empty() {
        return;
    }
    let a = card(ui, v, "Credits", 66.0 + people.len() as f32 * 60.0);
    if !a.intersects(&ui.clip) {
        return;
    }
    if corner(ui, v, "all-credits", a, "show-credits", t("Show all")) {
        v.act(Action::ShowDialog(Some(Dialog::Credits(track.uri.clone()))));
    }
    for (i, person) in people.iter().enumerate() {
        let row = rect(a.min.x, a.min.y + 34.0 + i as f32 * 60.0, a.width(), 60.);
        crate::credits::row(ui, v, ("credit", i), row, person, "npv-credit");
    }
}

/// The next concerts, each with its day on a tile. They have no pictures.
fn on_tour(ui: &mut Ui, v: &mut View, tour: &OnTour) {
    let count = tour.concerts.len();
    let a = card(ui, v, "On tour", 66. + count as f32 * concert::SMALL + (count - 1) as f32 * 8.);
    if !a.intersects(&ui.clip) {
        return;
    }
    if tour.total > count as u64 && corner(ui, v, "all-concerts", a, "npv-all-concerts", t("Show all")) {
        v.act(Action::Go(Route::Artist(tour.artist.id().into(), ArtistPage::Concerts).into()));
    }
    for (i, c) in tour.concerts.iter().enumerate() {
        let y = a.min.y + 38. + i as f32 * (concert::SMALL + 8.);
        concert::small(ui, v, rect(a.min.x, y, a.width(), concert::SMALL), c);
    }
}

/// The plain button at the end of the heading of a card.
fn corner(ui: &mut Ui, v: &mut View, id: &str, card: Rect, mark: &str, label: &str) -> bool {
    let x = card.max.x - v.text(ui, label, Text::SmallBold).size.x;
    let r = widgets::button(ui, v, id, vec2(x, card.min.y - 5.), label, Fill::Plain, Size::Small);
    v.mark(ui, mark, r.rect);
    r.clicked
}

fn episode(ui: &mut Ui, v: &mut View, e: &Episode, extra: Option<&NowPlaying>) {
    if e.is_chapter {
        if let Some(author) = extra.and_then(|x| x.author.as_ref()) {
            let a = card(ui, v, "About the author", 136.0);
            widgets::picture(
                ui,
                v,
                rect(a.min.x, a.min.y + 36.0, 64.0, 64.0),
                &author.images,
                UriKind::User,
                Shape::Round,
            );
            widgets::link(
                ui,
                v,
                "author",
                a.min + vec2(76.0, 52.0),
                &author.title,
                Text::BodyBold,
                DARK.text,
                a.width() - 76.0,
                &author.uri,
            );
        }
        return;
    }
    if let Some(chapters) = extra.map(|x| &x.chapters).filter(|ch| !ch.is_empty()) {
        chapter_card(ui, v, e, chapters);
    }
    let width = ui.available_width() - 64.;
    let title = v.clamped(ui, &e.name, Text::Body, width - 28., 2);
    let text = v.wrapped(ui, &widgets::one_line(&e.description), Text::Small, width, 3);
    let a = card(ui, v, "About the episode", 114. + title.size.y + text.size.y);
    if a.intersects(&ui.clip) {
        let at = a.min + vec2(0., 38.);
        let place = Rect::from_min_size(at, title.size);
        let id = ui.make_id("episode-title");
        ui.focusable(id);
        let r = ui.interact(id, place, Sense::Click);
        ui.painter().text(at, &title, DARK.text);
        v.mark(ui, "npv-episode-title", place);
        v.menu_on(ui, &r, &e.uri, &e.name, None);
        let y = at.y + title.size.y + 8.;
        if let Some(date) = &e.release_date {
            v.write(ui, vec2(at.x, y), &crate::pages::show::release_date(date), Text::Small, DARK.subdued);
        }
        plus(ui, v, "save-episode", vec2(a.max.x - 8., at.y + (title.size.y + 28.) / 2.), &e.uri);
        let body = rect(at.x, y + 36., width, text.size.y);
        let d = ui.interact(ui.make_id("episode-description"), body, Sense::Click);
        ui.painter().text(body.min, &text, DARK.subdued);
        if r.clicked || d.clicked {
            v.act(Action::Open(e.uri.clone()));
        }
        v.menu_on(ui, &d, &e.uri, &e.name, None);
    }
    let Some(uri) = &e.show_uri else { return };
    v.act(Action::Want(Query::Show(uri.clone(), 0)));
    let Some(show) = v.app.store.shows.view(uri).ready() else { return };
    let show = &show.info;
    let text = v.wrapped(ui, &widgets::one_line(&show.description), Text::Small, width, 3);
    let a = card(ui, v, "About the podcast", 155. + text.size.y);
    if !a.intersects(&ui.clip) {
        return;
    }
    let body = rect(a.min.x, a.min.y + 38., width, text.size.y);
    let r = ui.interact(ui.make_id("show-description"), body, Sense::Click);
    ui.painter().text(body.min, &text, DARK.subdued);
    let cover = rect(a.min.x, body.max.y + 29., 48., 48.);
    widgets::picture(ui, v, cover, &show.images, UriKind::Show, Shape::Square(*radius::BASE));
    let c = ui.interact(ui.make_id("show-cover"), cover, Sense::Click);
    if r.clicked || c.clicked {
        v.act(Action::Open(uri.clone()));
    }
    v.menu_on(ui, &r, uri, &show.name, None);
    let room = width - 60. - 101.;
    widgets::link(ui, v, "show", cover.min + vec2(60., 2.), &show.name, Text::Body, DARK.text, room, uri);
    let by = v.fit(ui, &show.publisher, Text::Small, room);
    ui.painter().text(cover.min + vec2(60., 26.), &by, DARK.subdued);
    follow(ui, v, "follow-show", vec2(a.max.x, cover.center().y), uri);
}

/// Saves an episode.
fn plus(ui: &mut Ui, v: &mut View, id: impl std::hash::Hash, center: Vec2, uri: &Uri) {
    v.act(Action::Want(Query::Saved([uri.clone()].into())));
    let saved = v.app.store.is_curated(uri);
    let tip = t(if saved { "Add to playlist" } else { "Save to Your Episodes" });
    let r = widgets::save_button(ui, v, id, center, 16., (uri, saved), true, tip);
    v.mark(ui, "npv-save-episode", r.rect);
    if r.clicked {
        v.act(Action::Curate(uri.clone()));
    }
}

/// The first four chapters. When there are more, the last one fades out.
fn chapter_card(ui: &mut Ui, v: &mut View, e: &Episode, chapters: &[gravify_state::Chapter]) {
    let room = ui.available_width() - 64. - 136.;
    let now = v.app.player.position_ms(ui.ctx.time);
    let current = chapters.iter().rposition(|c| c.start_ms <= now);
    let titles: Vec<_> = chapters.iter().take(4).map(|c| v.clamped(ui, &c.title, Text::Body, room, 2)).collect();
    let rows = titles.iter().map(|t| t.size.y + 38.).sum::<f32>();
    let a = card(ui, v, "Chapters", 66. + rows);
    if !a.intersects(&ui.clip) {
        return;
    }
    let more = chapters.len() > titles.len();
    if more {
        let label = put("Show all ({0})", &chapters.len().to_string());
        if corner(ui, v, "all-chapters", a, "npv-all-chapters", &label) {
            v.act(Action::Go(Location::from(Route::Episode(e.uri.id().into())).with("episodeTab", "chapters")));
        }
    }
    let mut y = a.min.y + 34.;
    for (i, title) in titles.iter().enumerate() {
        let row = rect(a.min.x, y, a.width(), title.size.y + 38.);
        y = row.max.y;
        let id = ui.make_id(("chapter", i));
        ui.focusable(id);
        let r = ui.interact(id, row, Sense::Click);
        v.mark(ui, "npv-chapter", row);
        if r.hovered {
            ui.painter().fill(row.expand2(vec2(8., 0.)), *radius::CARD, theme::TINTED.highlight);
        }
        let cover = rect(row.min.x, row.center().y - 18., 64., 36.);
        widgets::picture(ui, v, cover, &e.images, UriKind::Episode, Shape::Square(*radius::BASE));
        let ink = if current == Some(i) { *GREEN } else { DARK.text };
        ui.painter().text(row.min + vec2(76., 8.), title, ink);
        let from = chapters[i].start_ms;
        let to = chapters.get(i + 1).map_or(e.duration_ms, |c| c.start_ms);
        let length = length(to.saturating_sub(from));
        v.write(ui, row.min + vec2(76., title.size.y + 10.), &length, Text::Small, DARK.subdued);
        if r.clicked && v.app.player.allowed.seek {
            v.act(Action::Seek(from));
            if !v.app.player.is_playing.get() && v.app.player.allowed.resume {
                v.act(Action::TogglePlay);
            }
        }
    }
    if more {
        let back = ELEVATED.base;
        let end = rect(a.min.x - 8., a.max.y - 24., a.width() + 16., 24.);
        ui.painter().gradient(end, 0., back.alpha(0.), back, vec2(0., 1.));
    }
}

fn length(ms: u64) -> String {
    let (minutes, seconds) = (ms / 60_000, ms / 1000 % 60);
    if minutes == 0 {
        put("{0} sec", &seconds.to_string())
    } else {
        format!("{} {}", put("{0} min", &minutes.to_string()), put("{0} sec", &seconds.to_string()))
    }
}

fn up_next(ui: &mut Ui, v: &mut View) {
    if let Some(next) = v.app.player.upcoming().first() {
        let words = v.text(ui, t("Next in queue"), Text::BodyBold).size.x;
        let button = v.text(ui, t("Open queue"), Text::SmallBold).size.x;
        // Where they don't fit next to each other the button goes below.
        let more = if ui.available_width() - 64. < words + 8. + button { 28. } else { 0. };
        let a = card_at(ui, v, "Next in queue", 136.0 + more, 21.);
        if !a.intersects(&ui.clip) {
            return;
        }
        // The button is taller than the title and pushes it down.
        let at = if more > 0. { a.min + vec2(0., more) } else { vec2(a.max.x - button, a.min.y) };
        let r = widgets::button(ui, v, "queue", at, t("Open queue"), Fill::Plain, Size::Small);
        v.mark(ui, "Open queue", r.rect);
        if r.clicked {
            v.act(right(RightPanel::Queue));
        }
        queue::preview(ui, v, rect(a.min.x - 8.0, a.min.y + 40.0 + more, a.width() + 16.0, 64.0), next);
    } else {
        let a = card(ui, v, "Your queue is empty", 112.0);
        let r = widgets::button(
            ui,
            v,
            "search",
            a.min + vec2(0.0, 38.0),
            t("Search for something new"),
            Fill::Outline,
            Size::Small,
        );
        if r.clicked {
            v.act(Action::Go(Route::Browse.into()));
        }
    }
}

fn video_controls(ui: &mut Ui, v: &mut View, a: Rect) {
    let p = &v.app.player;
    let bar = rect(a.min.x + 8.0, a.max.y - 12.0, a.width() - 16.0, 4.0);
    let hit = bar.expand(4.0);
    ui.painter().fill(bar, *radius::TINY, DARK.subdued);
    let r = ui.interact(ui.make_id("video-position"), hit, Sense::Drag);
    if p.duration_ms > 0 {
        let width = bar.width() * p.position_ms(ui.ctx.time) as f32 / p.duration_ms as f32;
        ui.painter().fill(rect(bar.min.x, bar.min.y, width, bar.height()), *radius::TINY, DARK.text);
        if r.released && !ui.ctx.input.canceled {
            if let Some(pointer) = r.pointer {
                let f = ((pointer.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
                v.act(Action::Seek((f * p.duration_ms as f32) as u64));
            }
        }
    }
    v.mark(ui, "playback-progressbar", hit);
    let full = widgets::icon_button(
        ui,
        v,
        "video-full",
        vec2(a.max.x - 32.0, a.min.y + 32.0),
        Icon::FullScreen,
        16.0,
        false,
        true,
        t("Enter full screen"),
    );
    if full.clicked {
        v.local.cinema.grow_from(a);
        v.local.cinema.open(false, true);
    }
}
