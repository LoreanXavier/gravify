//! Queue and history share the row renderer but have different playback and removal rules.

use super::{centered, header, song};
use crate::hover;
use crate::menus::{drag, Subject};
use crate::selection::{Caps, Mods, Selection};
use crate::theme::{self, radius, Text, DARK, DISABLED, GREEN, OVER_MEDIA, RAISED, TINTED};
use crate::view::View;
use crate::widgets::{self, Fill, Shape, Size, Song};
use crate::words::{called, t};
use crate::Icon;
use gravify_model::Uri;
use gravify_state::app::Dialog;
use gravify_state::{Action, Command, QueueRow, QueueSource, Route};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_position, scroll_to};
use std::sync::Arc;

const HEIGHT: f32 = 64.0;

#[derive(Default)]
pub(crate) struct Local {
    column: Column,
    history: bool,
    rows: Option<Arc<[QueueRow]>>,
    count: usize,
    selection: Option<Selection>,
    focused: Option<usize>,
    /// How long all rows play, worked out when they change.
    length_ms: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Column {
    Play,
    #[default]
    Title,
    More,
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    let head = header(ui, v, "");
    let mut state = std::mem::take(&mut v.local.queue);
    let mut x = head.min.x + 8.0;
    for (history, label, width) in [(false, t("Queue"), 68.0), (true, t("Recently played"), 127.0_f32)] {
        let words = v.text(ui, label, Text::SmallBold).size.x + 24.;
        let width = if words > width + 2. { words } else { width };
        // The first one stays whole, the second breaks its line before the button that closes.
        let width = if history { width.min(head.max.x - 48. - x) } else { width };
        let a = rect(x, head.min.y + 8.0, width, 48.0);
        let id = ui.make_id(("queue-tab", history));
        ui.focusable(id);
        let r = ui.interact(id, a, Sense::Click);
        if r.clicked && history != state.history {
            state = Local { history, ..Default::default() };
            restore_scroll_offset(ui, "queue-list", Vec2::ZERO);
        }
        let selected = history == state.history;
        let ink = if selected || r.hovered { DARK.text } else { DARK.subdued };
        centered(ui, v, a, label, Text::SmallBold, ink);
        if selected {
            let lines = v.wrapped(ui, label, Text::SmallBold, width, 4).size.y;
            let y = (a.max.y - 8.0).max(a.center().y + lines / 2. + 1.);
            ui.painter().fill(rect(x + 12.0, y, width - 24.0, 2.0), 0.0, *GREEN);
        }
        v.mark(ui, label, a);
        x += width;
    }
    let p = &v.app.player;
    let rows = if state.history { p.queue.history.as_ref() } else { Some(&p.queue.upcoming) };
    if let Some(snapshot) = rows {
        let rows = if state.history { snapshot.as_ref() } else { p.upcoming() };
        if state.count != rows.len() || state.rows.as_ref().is_none_or(|old| !Arc::ptr_eq(old, snapshot)) {
            state.count = rows.len();
            state.selection = Some(Selection::new(rows.len(), Caps { multiple: true, select_mode: false }));
            state.focused = None;
            state.rows = Some(snapshot.clone());
            state.length_ms = rows.iter().map(|r| r.item.duration_ms()).fold(0, u64::saturating_add);
        }
        if rows.is_empty() && (state.history || p.playing.is_none() && v.app.jam.session.is_none()) {
            empty(ui, v, state.history);
        } else {
            list(ui, v, &mut state, rows);
        }
    }
    v.local.queue = state;
}

fn empty(ui: &mut Ui, v: &mut View, history: bool) {
    let area = ui.available();
    let (title, description) = if history {
        (t("See what you've listened to"), t("Your listening history will appear here"))
    } else {
        (t("Add to your queue"), t(r#"Tap "Add to queue" from a track's menu to see it here"#))
    };
    v.mark(ui, "queue-empty", area.shrink(16.));
    let action = (!history).then(|| t("Find something to play"));
    if widgets::empty(ui, v, area, widgets::Mood::Asleep, title, description, action) {
        v.act(Action::Go(Route::Browse.into()));
    }
}

fn list(ui: &mut Ui, v: &mut View, state: &mut Local, rows: &[QueueRow]) {
    let p = &v.app.player;
    let history = state.history;
    let selection = state.selection.as_mut().unwrap();
    let (manual, next) = p.queue.sections();
    let has_now = !history && p.playing.is_some();
    let split = if history { 0 } else { manual.len() };
    let mut reveal = None;
    let mut menu_key = false;
    let view = ui.available();
    let scroll = scroll_position(ui, "queue-list").y;
    let blocked = v.local.menu.is_some() || v.app.dialog.is_some();
    let mut in_rows = false;
    if ui.ctx.input.pressed && !ui.pointer_in(view) && !blocked {
        state.focused = None;
        selection.clear();
    }
    // The keys belong to the list only while it has the focus. A press in the search field takes them away.
    let keys = ui.make_id("queue-keys");
    if state.focused.is_some() {
        ui.focusable(keys);
    }
    if let Some(i) = state.focused.filter(|_| !blocked && ui.ctx.has_focus(keys)) {
        let input = &mut ui.ctx.input;
        if input.take_key(Key::Escape) {
            selection.clear();
        }
        if input.modifiers.command && input.take_key(Key::Char('a')) {
            selection.select_all();
        }
        if !history
            && !input.repeat
            && (input.take_key(Key::Delete) || input.take_key(Key::Backspace))
            && selection.count() > 0
        {
            v.act(Action::Player(Command::RemoveFromQueue(uids(selection, rows))));
            selection.clear();
        }
        if input.take_key(Key::Left) {
            state.column = if state.column == Column::More { Column::Title } else { Column::Play };
        }
        if input.take_key(Key::Right) {
            state.column = if state.column == Column::Play { Column::Title } else { Column::More };
        }
        if input.take_key(Key::Enter) {
            if state.column == Column::More {
                menu_key = true;
            } else {
                play(v, &rows[i], history);
            }
        }
        let down = input.take_key(Key::Down);
        if down || input.take_key(Key::Up) {
            let to = selection.arrow(i, down, input.modifiers.shift);
            state.focused = Some(to);
            reveal = Some(to);
        }
    }
    let mut new_scroll = None;
    let mixed = !history
        && (p.mixed_queue
            || p.playing.as_ref().zip(rows.first()).is_some_and(|(a, b)| a.item.uri().kind() != b.item.uri().kind()));
    widgets::panel_body(ui, "queue-list", |ui| {
        ui.spacing = 0.0;
        if !history {
            crate::jam::header(ui, v);
            crate::extensions::built_in::queue_top(ui, v, state.length_ms, rows);
        }
        if let Some(now) = p.playing.as_ref().filter(|_| has_now) {
            heading(ui, v, t("Now playing"), false, None);
            let a = ui.allocate(vec2(ui.available_width(), HEIGHT)).shrink2(vec2(8.0, 0.0));
            let s = song(&now.item);
            let suggestion = p.queue.current_source == QueueSource::Suggestion;
            let r = row(ui, v, a, &s, Row { current: true, mixed, suggestion, ..Default::default() });
            if r.play {
                v.act(Action::TogglePlay);
            }
            if r.menu {
                let mut subject = Subject::one(s.uri, s.title, None);
                if suggestion && p.allowed.next {
                    subject.suggestion = true;
                    subject.uids = [now.uid.clone()].into();
                }
                v.open_menu(ui, subject);
            }
            if p.is_playing.get() {
                drag(ui, &r.response, || Subject::one(s.uri, s.title, None));
            }
            drop_on(ui, v, a, None, rows);
            super::jam_banner(ui, v, true);
        }
        for (start, end) in [(0, split), (split, rows.len())] {
            if start == end {
                continue;
            }
            if !history {
                let user = start < split;
                if start > 0 {
                    ui.space(8.0);
                }
                let context = p.context.as_ref().filter(|c| {
                    !called(&c.uri, &c.name).is_empty()
                        && !c.uri.as_str().is_empty()
                        && p.queue.current_source != QueueSource::Autoplay
                        && next.first().is_some_and(|r| r.source != QueueSource::Autoplay)
                });
                if user {
                    heading(ui, v, t("Next in queue"), true, None);
                } else if let Some(c) = context {
                    heading(ui, v, t("Next from: "), false, Some(c));
                } else {
                    heading(ui, v, t("Next up"), false, None);
                }
            }
            let a = ui.allocate(vec2(ui.available_width(), (end - start) as f32 * HEIGHT)).shrink2(vec2(8.0, 0.0));
            in_rows |= ui.pointer_in(a);
            let at = |i: usize| rect(a.min.x, a.min.y + (i - start) as f32 * HEIGHT, a.width(), HEIGHT);
            if let Some(i) = reveal.filter(|i| (start..end).contains(i)) {
                let r = at(i);
                new_scroll = Some(scroll + (r.min.y - view.min.y).min(0.0) + (r.max.y - view.max.y).max(0.0));
            }
            let first = start + ((ui.clip.min.y - a.min.y) / HEIGHT) as usize;
            let last = end.min(start + ((ui.clip.max.y - a.min.y) / HEIGHT).ceil() as usize);
            // Preload covers for the next rows in the queue before they scroll into view.
            for row in rows.iter().take((last + 12).min(end)).skip(last) {
                v.pictures.ahead(ui.ctx, song(&row.item).images, Vec2::splat(48.0));
            }
            for i in first..last {
                let a = at(i);
                let s = song(&rows[i].item);
                let r = row(
                    ui,
                    v,
                    a,
                    &s,
                    Row {
                        index: i,
                        suggestion: rows[i].source == QueueSource::Suggestion,
                        history,
                        selected: selection.is_selected(i),
                        join_top: i > start && selection.is_selected(i - 1),
                        join_bottom: i + 1 < end && selection.is_selected(i + 1),
                        mixed,
                        column: state.focused.filter(|j| *j == i).map(|_| state.column),
                        ..Default::default()
                    },
                );
                let m = ui.ctx.input.modifiers;
                let mods = Mods { ctrl: m.command, shift: m.shift };
                if r.response.pressed {
                    state.column = Column::Title;
                    state.focused = Some(i);
                    ui.ctx.focus_with_keys(keys);
                    if !selection.is_selected(i) || mods.shift || mods.ctrl {
                        selection.click(i, mods);
                    }
                } else if r.response.clicked && !mods.shift && !mods.ctrl && !dragging(ui) {
                    selection.click(i, mods);
                }
                drag(ui, &r.response, || {
                    let of: Vec<usize> = if selection.is_selected(i) { selection.rows().collect() } else { vec![i] };
                    Subject {
                        uris: of.iter().map(|&j| rows[j].item.uri().clone()).collect(),
                        name: s.title.into(),
                        uids: of.iter().map(|&j| rows[j].uid.clone()).collect(),
                        queue: !history,
                        ..Default::default()
                    }
                });
                if r.play {
                    play(v, &rows[i], history);
                }
                let keyboard = menu_key && state.focused == Some(i);
                if r.menu || keyboard {
                    selection.context_menu(i, mods);
                    state.focused = Some(i);
                    ui.ctx.focus_with_keys(keys);
                    let ids = uids(selection, rows);
                    let uris = selection.rows().map(|j| rows[j].item.uri().clone()).collect();
                    v.open_menu(
                        ui,
                        Subject {
                            uris,
                            name: s.title.into(),
                            uids: ids,
                            queue: !history,
                            suggestion: !history && rows[i].source == QueueSource::Suggestion,
                            autoplay: selection.rows().any(|j| rows[j].source == QueueSource::Autoplay),
                            artists: s.artists.into(),
                            album: s.album.map(|album| album.uri.clone()),
                            ..Default::default()
                        },
                    );
                    if keyboard {
                        if let Some(menu) = &mut v.local.menu {
                            menu.at = vec2(a.max.x - 24.0, a.max.y);
                        }
                    }
                }
                if !history {
                    drop_on(ui, v, a, Some(i), rows);
                }
            }
        }
    });
    if ui.ctx.input.pressed
        && ui.pointer_in(view)
        && !in_rows
        && !blocked
        && ui.ctx.dragged_id().is_none()
        && ui.ctx.input.pointer.is_none_or(|p| p.x < view.max.x - 16.0)
    {
        state.focused = None;
        selection.clear();
    }
    if let Some(y) = new_scroll {
        scroll_to(ui, "queue-list", vec2(0.0, y));
    }
}

fn uids(selection: &Selection, rows: &[QueueRow]) -> Arc<[Arc<str>]> {
    selection.rows().map(|i| rows[i].uid.clone()).collect()
}

fn play(v: &mut View, row: &QueueRow, history: bool) {
    if !song(&row.item).playable {
        return;
    }
    let command = if history {
        Command::PlayItems { context: None, items: Arc::from([row.item.uri().clone()]), start: 0, shuffle: None }
    } else {
        Command::PlayQueued(row.uid.clone())
    };
    v.act(Action::Player(command));
}

fn dragging(ui: &Ui) -> bool {
    let input = &ui.ctx.input;
    !input.canceled && input.pointer.is_some_and(|p| (p - input.press_origin).length() > 4.0)
}

fn drop_on(ui: &mut Ui, v: &mut View, a: Rect, index: Option<usize>, rows: &[QueueRow]) {
    if !ui.pointer_in(a) {
        return;
    }
    let fits = |u: &Uri| u.is_playable_item() || u.kind() == gravify_model::UriKind::Album;
    let sidebar = ui.ctx.drag_over::<gravify_model::LibraryItem>(a)
        && ui.ctx.dragged::<gravify_model::LibraryItem>().is_some_and(|item| fits(&item.uri));
    let subject = ui.ctx.drag_over::<Subject>(a)
        && ui.ctx.dragged::<Subject>().is_some_and(|s| !s.uris.is_empty() && s.uris.iter().all(fits));
    if !sidebar && !subject {
        return;
    }
    let below = ui.ctx.input.pointer.is_some_and(|p| p.y >= a.center().y);
    let y = if below { a.max.y } else { a.min.y };
    ui.painter().fill(rect(a.min.x, y - 1.0, a.width(), 2.0), 0.0, *GREEN);
    let source = if sidebar {
        ui.ctx.take_drop::<gravify_model::LibraryItem>(a).map(|item| Subject::library(&item))
    } else {
        ui.ctx.take_drop::<Subject>(a)
    };
    let Some(source) = source else { return };
    let before = index.and_then(|i| rows.get(i + usize::from(below))).map(|r| r.uid.clone());
    if !source.queue {
        let items = source.uris;
        let command =
            if index.is_none() { Command::AddToQueue(items) } else { Command::InsertIntoQueue { items, before } };
        v.act(Action::Player(command));
    } else if index.is_some() && !before.as_ref().is_some_and(|b| source.uids.contains(b)) {
        for uid in source.uids.iter() {
            v.act(Action::Player(Command::MoveInQueue { uid: uid.clone(), before: before.clone() }));
        }
    }
}

fn heading(ui: &mut Ui, v: &mut View, label: &str, clear: bool, context: Option<&gravify_state::player::Context>) {
    let a = ui.allocate(vec2(ui.available_width(), 50.0)).shrink2(vec2(16.0, 0.0));
    let at = a.min + vec2(0.0, 21.0);
    let size = v.write(ui, at, label, Text::BodyBold, DARK.text);
    let bounds = Rect::from_min_size(at, vec2(size.x, 22.0));
    v.mark(ui, "queue-section", bounds);
    v.mark(ui, label, bounds);
    if let Some(c) = context {
        widgets::link(
            ui,
            v,
            "queue-context",
            at + vec2(size.x, 0.0),
            called(&c.uri, &c.name),
            Text::BodyBold,
            DARK.text,
            a.width() - size.x,
            &c.uri,
        );
    }
    if clear {
        let label = t("Clear queue");
        let x = a.max.x - 8.0 - v.text(ui, label, Text::SmallBold).size.x;
        let r = widgets::button(ui, v, "clear", vec2(x, at.y - 5.0), label, Fill::Plain, Size::Small);
        v.mark(ui, label, r.rect);
        if r.clicked {
            v.act(Action::ShowDialog(Some(Dialog::ConfirmClearQueue)));
        }
    }
}

#[derive(Default)]
struct Row {
    history: bool,
    column: Option<Column>,
    current: bool,
    suggestion: bool,
    selected: bool,
    join_top: bool,
    join_bottom: bool,
    mixed: bool,
    index: usize,
}

struct Interaction {
    response: Response,
    play: bool,
    menu: bool,
}

fn row(ui: &mut Ui, v: &mut View, a: Rect, s: &Song, flags: Row) -> Interaction {
    let id = ui.make_id(("queue-row", flags.current, flags.index));
    ui.focusable(id);
    let r = ui.interact(id, a, Sense::Click);
    ui.arrow(&r);
    ui.ctx.pass_middle(id);
    let over = ui.pointer_in(a);
    if flags.selected {
        let mut fill = a;
        if flags.join_top {
            fill.min.y -= *radius::CARD;
        }
        if flags.join_bottom {
            fill.max.y += *radius::CARD;
        }
        let clip = ui.clip;
        ui.clip = clip.intersect(a);
        ui.painter().fill(fill, *radius::CARD, TINTED.base);
        ui.clip = clip;
        v.mark(ui, "queue-selected", a);
    }
    let ground = if flags.selected { Color::TRANSPARENT } else { RAISED.base };
    let rows = ui.make_id("queue-rows");
    let lit = hover::row(ui, rows, a, over, *radius::CARD, ground);
    let cover = rect(a.min.x + 8.0, a.min.y + 8.0, 48.0, 48.0);
    widgets::picture_tinted(ui, v, cover, s.images, s.color, s.uri.kind(), Shape::Square(*radius::BASE));
    v.mark(ui, "entity-image", cover);
    v.mark(ui, "queue-row-cover", cover);
    let mut play = r.double_clicked || (r.focused && ui.ctx.input.key(Key::Enter));
    let keyed = flags.column == Some(Column::Play);
    if (lit > 0. || keyed) && s.playable {
        play |= hover::controls(ui, v, if keyed { 1. } else { lit }, over || keyed, |ui, v| {
            ui.painter().fill(cover, crate::theme::cover_radius(*radius::BASE, cover), OVER_MEDIA.base);
            let icon = if flags.current && v.app.player.is_playing.get() { Icon::Pause } else { Icon::Play };
            widgets::bare_sign(ui, id.with("play"), cover.center(), 24.0, icon, OVER_MEDIA.text);
            v.mark(ui, "play-button", cover);
            ui.interact(id.with("play"), cover, Sense::Click).clicked
        });
    }
    let mut menu = r.secondary_clicked;
    let keyed = r.focused || flags.column == Some(Column::More);
    if lit > 0. || keyed {
        let at = vec2(a.max.x - 24.0, a.center().y);
        let more = hover::controls(ui, v, if keyed { 1. } else { lit }, over || keyed, |ui, v| {
            let more =
                widgets::icon_button(ui, v, id.with("more"), at, Icon::More, 16.0, false, true, t("More options"));
            v.mark(ui, "more-button", more.rect);
            more
        });
        if flags.column == Some(Column::More) {
            ui.painter().stroke(more.rect, *radius::BASE, 1.0, DARK.text);
        }
        menu |= more.clicked;
    }
    if flags.current && theme::grave().nods && lit < 1. && !keyed {
        // The place of the dots, which come with the pointer.
        let place = Rect::from_center_size(vec2(a.max.x - 24.0, a.center().y), Vec2::splat(14.));
        let opacity = ui.opacity;
        ui.opacity *= 1. - lit;
        widgets::playing_sign(ui, v, place);
        ui.opacity = opacity;
        v.mark(ui, "queue-playing", place);
    }
    let x = cover.max.x + 12.0;
    let end = a.max.x - 44.0;
    let title = v.clamped(ui, s.title, Text::Body, end - x, 1);
    let ink = if flags.current {
        *GREEN
    } else if !s.playable {
        DARK.text.alpha(DISABLED)
    } else {
        DARK.text
    };
    let title_rect = Rect::from_min_size(vec2(x, a.center().y - title.size.y), title.size);
    ui.painter().text(title_rect.min, &title, ink);
    v.mark(ui, "queue-title", title_rect);
    if r.hovered && ui.pointer_in(title_rect) && v.text(ui, s.title, Text::Body).size.x > end - x {
        crate::widgets::tooltip::offer(ui, &r, s.title, crate::motion::QUEUE_TITLE_DELAY);
    }
    let mut at = vec2(x, a.center().y + 2.0);
    if flags.suggestion {
        let badge = rect(at.x, at.y + 1., 14., 14.);
        ui.painter().icon(badge.center(), 14., Icon::Suggestion, *GREEN);
        v.mark(ui, "enhance-badge", badge);
        if ui.pointer_in(badge) {
            v.tip(ui, &r, t("Smart Shuffle recommendation"));
        }
        at.x += 18.;
    }
    if flags.mixed {
        let label = match s.uri.kind() {
            gravify_model::UriKind::Episode => t("Episode • "),
            gravify_model::UriKind::Chapter => t("Chapter • "),
            _ => t("Song • "),
        };
        at.x += v.write(ui, at, label, Text::Small, DARK.subdued).x;
    }
    let by = (!flags.current && !flags.history)
        .then(|| v.app.player.queue.upcoming.get(flags.index))
        .flatten()
        .and_then(|r| r.queued_by.as_ref());
    if let Some((session, user)) = v.app.jam.session.as_ref().zip(by) {
        let who = session
            .members
            .iter()
            .find(|m| m.username == *user && !m.anonymous)
            .map_or(user.as_ref(), |m| m.name.as_ref());
        let text = v.fit(ui, &crate::words::put("Added by {0}", who), Text::Small, end - at.x);
        ui.painter().text(at, &text, DARK.subdued);
        v.mark(ui, "jam-added-by", Rect::from_min_size(at, text.size));
    } else {
        contributors(ui, v, s, id, at, end, DARK.subdued);
    }
    v.mark(ui, "queue-row", a);
    Interaction { play: play && s.playable, menu, response: r }
}

pub(super) fn contributors(ui: &mut Ui, v: &mut View, s: &Song, id: Id, mut at: Vec2, end: f32, ink: Color) {
    if s.explicit {
        widgets::explicit(ui, at + vec2(0., 2.), 1.);
        at.x += 20.0;
    }
    if s.has_video {
        ui.painter().icon(at + vec2(8., 10.), 16., Icon::MusicVideo, ink);
        at.x += 20.;
        let label = v.text(ui, t("Music video"), Text::Small);
        ui.painter().text(at, &label, ink);
        v.mark(ui, "queue-music-video", Rect::from_min_size(at, label.size));
        at.x += label.size.x;
        at.x += v.write(ui, at, " • ", Text::Small, ink).x;
    }
    if s.artists.is_empty() {
        let text = v.fit(ui, s.by, Text::Small, (end - at.x).max(0.0));
        ui.painter().text(at, &text, ink);
    }
    for (n, artist) in s.artists.iter().enumerate() {
        if end - at.x < 16.0 {
            break;
        }
        if n > 0 {
            at.x += v.write(ui, at, ", ", Text::Small, ink).x;
        }
        let size = widgets::link(ui, v, id.with(n), at, &artist.name, Text::Small, ink, end - at.x, &artist.uri);
        let area = Rect::from_min_size(at, size);
        v.mark(ui, "queue-artist", area);
        if ui.pointer_in(area) {
            if ui.ctx.input.secondary_clicked {
                v.open_menu(ui, Subject::one(&artist.uri, &artist.name, None));
            }
            if ui.ctx.input.middle_clicked {
                v.act(Action::Open(artist.uri.clone()));
            }
        }
        at.x += size.x;
    }
}

/// The playlist view uses queue UIDs, never the saved playlist's edit positions.
pub(crate) fn suggestion(ui: &mut Ui, v: &mut View, a: Rect, item: &QueueRow, index: usize) {
    let s = song(&item.item);
    let r = row(ui, v, a, &s, Row { suggestion: true, index, ..Default::default() });
    if r.play {
        play(v, item, false);
    }
    if r.menu {
        v.open_menu(
            ui,
            Subject {
                queue: true,
                suggestion: true,
                uids: [item.uid.clone()].into(),
                artists: s.artists.into(),
                album: s.album.map(|a| a.uri.clone()),
                ..Subject::one(s.uri, s.title, None)
            },
        );
    }
}

pub(super) fn preview(ui: &mut Ui, v: &mut View, a: Rect, next: &QueueRow) {
    let s = song(&next.item);
    let r = row(ui, v, a, &s, Row { suggestion: next.source == QueueSource::Suggestion, ..Default::default() });
    if r.play {
        play(v, next, false);
    }
    if r.menu {
        let mut subject = Subject::queued(s.uri, s.title, next.uid.clone());
        subject.suggestion = next.source == QueueSource::Suggestion;
        v.open_menu(ui, subject);
    }
}
