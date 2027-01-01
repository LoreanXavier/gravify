//! Global search. Typing never changes the route until a result is chosen.
use super::{hit, ink};
use crate::hover;
use crate::pages::search::{beside_kind, film, kind, kind_name};
use crate::Icon;
use crate::{
    menus::Subject,
    motion::shell::SEARCH,
    theme::{radius, Text, DARK, ELEVATED, RAISED, TINTED},
    widgets::{self, Shape},
    words::{put, t},
    View,
};
use gravify_model::{ImageSet, Uri, UriKind};
use gravify_state::{app::Dialog, Action, Change, Command, Query, Route};
use rust_glass::{
    input::Key,
    prelude::*,
    widgets::{
        scroll::{pull_to, restore_scroll_offset, scroll_offset},
        text_edit::select_all,
    },
};
use std::{
    borrow::Cow,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Duration,
};

mod quick;
pub(crate) use quick::quick_search;
#[derive(Default)]
pub(super) struct Search {
    text: String,
    route: Option<Route>,
    input: Option<Id>,
    pub open: bool,
    pub focus: bool,
    popup: Option<Rect>,
    selected: Option<usize>,
    part: Part,
    query: Arc<str>,
    previous: Arc<str>,
    next: f64,
    reset: bool,
    composing: bool,
    /// Which rows were listed last. The highlight does not carry over to other rows.
    listed: u64,
}

/// Height of what comes before and after the rows. Both scroll with them.
const HEAD: f32 = 42.0;
const FOOT: f32 = 56.0;
const ROW: f32 = 64.0;

#[derive(Clone, Copy, Default, PartialEq)]
enum Part {
    Play,
    #[default]
    Title,
    More,
    Save,
    Remove,
}
struct Item<'a> {
    title: &'a str,
    sub: Cow<'a, str>,
    entity: Option<(&'a Uri, &'a ImageSet)>,
    explicit: bool,
    film: bool,
}

impl Item<'_> {
    fn parts(&self, recent: bool, queue: bool) -> [Option<Part>; 4] {
        use UriKind::*;
        let Some((uri, _)) = self.entity else { return [None, Some(Part::Title), None, None] };
        let k = uri.kind();
        let play = matches!(k, Track | Episode | Artist | Album | Show | Audiobook | Playlist | Collection);
        let more = matches!(k, Track | Episode | Album | Playlist | User);
        [
            play.then_some(Part::Play),
            Some(Part::Title),
            (!recent && queue && more).then_some(Part::More),
            if recent { Some(Part::Remove) } else { (!matches!(k, Genre | Collection)).then_some(Part::Save) },
        ]
    }
}

impl Search {
    pub(super) fn focused_input(&self) -> Option<Id> {
        self.input.filter(|_| self.open)
    }
    fn reset(&mut self) {
        self.selected = None;
        self.part = Part::Title;
        self.reset = true;
    }
    fn clear(&mut self) {
        self.text.clear();
        self.query = Arc::default();
        self.previous = Arc::default();
        self.next = 0.0;
        self.reset();
    }
    fn close(&mut self, ctx: &mut Context) {
        self.open = false;
        self.reset();
        self.popup = None;
        ctx.set_focus(Some(Id::new("main")));
        ctx.request_repaint();
    }
    fn submit(&mut self, ctx: &mut Context, v: &mut View, text: &str) {
        let query = text.trim();
        if gravify_model::jam::Invite::candidate(query) {
            self.clear();
            self.close(ctx);
            let intent = gravify_model::jam::Invite::parse(query)
                .map(gravify_state::jam::Intent::Open)
                .unwrap_or(gravify_state::jam::Intent::Ask(gravify_state::jam::Prompt::Error));
            v.act(Action::Jam(intent));
            return;
        }
        let category = match v.app.page().route {
            Route::Search { category, .. } => category,
            _ => None,
        };
        let route = if query.is_empty() {
            Route::Browse
        } else if let Some(route) = Uri::parse(query).ok().and_then(|u| Route::of(&u)) {
            route
        } else {
            Route::Search { query: query.into(), category }
        };
        self.close(ctx);
        // The field shows the address again, also when that stays the same.
        self.route = None;
        v.local.scroll_to = Some(0.0);
        v.act(Action::Go(route.into()));
    }
    fn want(&mut self, ui: &mut Ui, v: &mut View) {
        if gravify_model::jam::Invite::candidate(self.text.trim()) {
            return;
        }
        if self.text.is_empty() {
            self.query = Arc::default();
            self.previous = Arc::default();
            self.next = 0.0;
            v.act(Action::Want(Query::RecentSearches));
        } else if v.app.online {
            if self.text.as_str() != self.query.as_ref() {
                if ui.ctx.time >= self.next {
                    if v.app.store.suggestions.view(&self.query).ready().is_some() {
                        self.previous = self.query.clone();
                    }
                    self.query = self.text.as_str().into();
                    self.next = ui.ctx.time + SEARCH;
                } else {
                    ui.ctx.request_repaint_after(Duration::from_secs_f64(self.next - ui.ctx.time));
                }
            }
            if !self.query.is_empty() {
                v.act(Action::Want(Query::Suggestions(self.query.clone())));
            }
        }
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, x: f32, width: f32, compact: bool) -> Rect {
    let mut s = std::mem::take(&mut v.local.shell.search);
    let route = &v.app.page().route;
    if s.route.as_ref() != Some(route) {
        s.clear();
        if let Route::Search { query, .. } = route {
            s.text = query.to_string();
        }
        s.route = Some(route.clone());
        s.open = false;
    }
    let input = &mut ui.ctx.input;
    let m = input.modifiers;
    let shortcut = m.command && !m.alt && !m.shift && input.take_key(Key::Char('l'));
    let focus = std::mem::take(&mut s.focus) || shortcut;
    let inside = s.popup.is_some_and(|a| input.pointer.is_some_and(|p| a.contains(p)));
    if s.input.is_some_and(|id| ui.ctx.has_focus(id)) && !s.open {
        s.open = true;
        s.reset();
    }
    let collapsed = compact && s.text.is_empty() && !s.open && !focus;
    let w = if collapsed {
        48.0
    } else if compact {
        (width + 80.0).max(114.0)
    } else {
        width
    };
    let field = rect(x, 8.0, w, 48.0);
    if s.open && !inside && ui.ctx.pressed_outside(field) && v.local.menu.is_none() {
        s.open = false;
        s.reset();
    }
    let over = ui.pointer_in(field);
    v.mark(ui, "search-input", field);
    let lens = rect(x, 8.0, 48.0, 48.0);
    let id = ui.make_id("search-icon");
    if collapsed {
        ui.focusable(id);
    }
    let r = ui.interact(id, lens, Sense::Click);
    v.mark(ui, "search-icon", lens);
    v.tip(ui, &r, t("Search"));
    if collapsed {
        ui.painter().fill(lens, Corner::Circular(24.), if over { RAISED.highlight } else { RAISED.base });
        ui.painter().icon(lens.center(), 24., Icon::Search, if over { DARK.text } else { DARK.subdued });
        s.focus = r.clicked;
        v.local.shell.search = s;
        return field;
    }
    let empty = s.text.is_empty();
    let right = field.max.x;
    let trailing = rect(right - 40.0, 21.0, 24.0, 24.0);
    let clear_button = (!empty)
        .then(|| hit(ui, v, "clear-button", rect(right - 101.0, 19.0, 48.0, 25.0), true, t("Clear search field")));
    let clear = clear_button.as_ref().is_some_and(|r| r.clicked);
    let composing = ui.ctx.input.preedit.is_some();
    let mut key = None;
    if s.open && !composing && v.local.menu.is_none() {
        for k in [Key::Escape, Key::Enter, Key::Up, Key::Down, Key::Left, Key::Right] {
            if matches!(k, Key::Left | Key::Right) && s.selected.is_none() {
                continue;
            }
            if ui.ctx.input.take_key(k) {
                if k != Key::Enter || !s.composing {
                    key = Some(k);
                }
                break;
            }
        }
    }
    if clear {
        s.clear();
    }
    if key == Some(Key::Escape) {
        if s.selected.is_some() {
            s.reset();
        } else if !s.text.is_empty() {
            s.clear();
        } else {
            s.close(ui.ctx);
        }
    }
    let room = (w - if empty { 104.0 } else { 152.0 }).max(0.0);
    let edit = widgets::field(
        ui,
        v,
        "search",
        field,
        &mut s.text,
        t("Search"),
        widgets::Field::Search { expanded: s.open || focus },
    );
    if let Some(button) = clear_button.filter(|_| !clear) {
        ui.painter().icon(button.rect.center(), 24.0, Icon::Close, ink(&button, false, true));
    }
    s.input = Some(edit.id);
    if focus || clear || r.clicked || (s.open && (inside || v.local.menu.is_some() || ui.ctx.input.pressed && over)) {
        ui.ctx.set_focus(Some(edit.id));
        if focus {
            select_all(ui.ctx, edit.id);
        }
        if !s.open || focus {
            s.reset();
        }
        s.open = true;
    } else if edit.focused {
        s.open = true;
    } else if s.open && !ui.ctx.input.pressed {
        s.open = false;
        s.reset();
    }
    if edit.changed {
        s.reset();
    }
    s.composing = composing;
    if s.text.is_empty() && !composing {
        let hint = v.fit(ui, t("What do you want to play?"), Text::Body, room);
        ui.painter().text(vec2(x + 48.0, 32.0 - hint.size.y / 2.0), &hint, DARK.subdued);
        if over && !s.open && room > hint.size.x + 70.0 {
            for (dx, wide, label) in [(116.0, 34.0, "Ctrl"), (78.0, 22.0, "L")] {
                let k = rect(right - dx - 8.0, 21.0, wide, 22.0);
                let text = v.text(ui, t(label), Text::Small);
                ui.painter().stroke(k, 4.0, 1.0, DARK.icon_subdued);
                ui.painter().text_centered(k, &text, DARK.subdued, 1.0);
            }
        }
    }
    ui.painter().fill(rect(right - 53.0, 20.0, 1.0, 24.0), 0.0, DARK.icon_subdued);
    let browse = hit(ui, v, "browse-button", trailing, true, t("Browse"));
    let active = matches!(route, Route::Browse);
    ui.painter().icon(
        trailing.center(),
        24.0,
        if active { Icon::BrowseFilled } else { Icon::Browse },
        if active { DARK.text } else { ink(&browse, false, true) },
    );
    if browse.clicked {
        s.clear();
        s.open = true;
        ui.ctx.set_focus(Some(edit.id));
        v.local.shell.keep_focus = true;
        v.act(Action::Go(Route::Browse.into()));
    }
    if active {
        v.mark(ui, "browse-active", trailing);
    }
    if s.open {
        if !composing {
            s.want(ui, v);
        }
        dropdown(ui.ctx, v, &mut s, field, key, false);
    } else {
        s.popup = None;
    }
    v.local.shell.search = s;
    field
}

/// What it is comes first: the names of a song, its single and its album are often the same.
fn described<'a>(of: UriKind, kind: &'static str, subtitle: &'a str) -> Cow<'a, str> {
    let rest = beside_kind(of, subtitle);
    if rest.is_empty() {
        kind.into()
    } else if kind.is_empty() {
        rest.into()
    } else {
        format!("{kind} • {rest}").into()
    }
}

fn dropdown(ctx: &mut Context, v: &mut View, s: &mut Search, field: Rect, key: Option<Key>, quick: bool) {
    if gravify_model::jam::Invite::candidate(s.text.trim()) {
        s.popup = None;
        if key == Some(Key::Enter) {
            s.submit(ctx, v, &s.text.clone());
        }
        return;
    }
    let recent = s.text.is_empty();
    let store = &v.app.store;
    let history = store.recent_searches.view(&()).ready().map_or(&[][..], Vec::as_slice);
    let answer = store.suggestions.view(&s.query);
    let failed = matches!(answer, gravify_state::View::Failed(_));
    let data = answer.ready().or_else(|| store.suggestions.view(&s.previous).ready());
    let loading = !recent && data.is_none() && !failed && v.app.online;
    let completions = if quick { &[][..] } else { data.map_or(&[][..], |d| d.completions.as_slice()) };
    let count = if recent {
        history.len()
    } else if !v.app.online {
        0
    } else {
        data.map_or(0, |d| completions.len() + d.entities.len())
    };
    let item = |i: usize| -> Option<Item<'_>> {
        if recent {
            let row = history.get(i)?;
            return Some(Item {
                title: &row.title,
                sub: described(row.kind, kind_name(row.kind, row.release), &row.subtitle),
                entity: Some((&row.uri, &row.images)),
                explicit: false,
                film: false,
            });
        }
        let d = data?;
        if let Some(c) = completions.get(i) {
            return Some(Item { title: c, sub: "".into(), entity: None, explicit: false, film: false });
        }
        let row = d.entities.get(i - completions.len())?;
        Some(Item {
            title: &row.title,
            sub: described(row.kind, kind(row), &row.subtitle),
            entity: Some((&row.uri, &row.images)),
            explicit: row.explicit,
            film: film(row),
        })
    };
    let mut listed = DefaultHasher::new();
    (0..count).filter_map(&item).for_each(|i| (i.title, i.entity.map(|e| e.0)).hash(&mut listed));
    let listed = listed.finish();
    if s.listed != listed {
        s.listed = listed;
        s.reset();
    }
    if key == Some(Key::Enter) && s.selected.is_none() {
        let text = s.text.clone();
        s.submit(ctx, v, &text);
        return;
    }
    if recent && count == 0 {
        s.popup = None;
        return;
    }
    let grid = (ctx.screen.height() - field.max.y - if quick { 28. } else { 146. }).clamp(64., 398.);
    let area = rect(field.min.x, field.max.y + 4.0, field.width(), grid);
    s.popup = Some(area);
    let id = Id::new(if quick { "quick-results" } else { "search-dropdown" });
    let ui = &mut widgets::popover(ctx, id, area, ELEVATED.highlight);
    if quick {
        v.mark(ui, "quick-search-results", area);
    } else {
        v.mark(ui, "search-dropdown", area.translate(vec2(0.0, -4.0)));
    }
    if !recent && (failed || !v.app.online) {
        v.mark(ui, "search-suggestions-offline-dropdown", area);
        let title = put("Couldn’t find ‘{0}’", &s.text);
        for (i, label) in [
            title.as_str(),
            if failed && v.app.online {
                t("Something went wrong. Please try again.")
            } else {
                t("Go online and search again.")
            },
        ]
        .into_iter()
        .enumerate()
        {
            let text = v.fit(ui, label, if i == 0 { Text::BodyBold } else { Text::Small }, area.width() - 32.0);
            ui.painter().text_centered(area.translate(vec2(0.0, i as f32 * 26.0 - 13.0)), &text, DARK.text, 1.0);
        }
        return;
    }
    let list = rect(area.min.x + 8.0, area.min.y, area.width() - 16.0, area.height());
    let header = |ui: &mut Ui, v: &View, at: Vec2| {
        let (label, style, color) = if quick {
            (t("↑ ↓  Navigate     ↵  Open     Shift + ↵  Play"), Text::Small, DARK.subdued)
        } else if recent {
            (t("Recent searches"), Text::BodyBold, DARK.text)
        } else {
            (t("↑ ↓  Navigate     ↵  Search"), Text::Small, DARK.subdued)
        };
        v.write(ui, at + vec2(8.0, 16.0), label, style, color);
    };
    if loading {
        header(ui, v, list.min);
        let list = rect(list.min.x, list.min.y + HEAD, list.width(), (list.height() - HEAD).max(0.0));
        v.mark(ui, "search-suggestions-loading-dropdown", list);
        for (i, (title, sub)) in [(28, 17), (25, 14), (21, 15), (20, 10), (19, 14), (24, 13)].into_iter().enumerate() {
            let y = list.min.y + 8.0 + ROW * i as f32;
            for a in [
                rect(list.min.x + 8.0, y, 48.0, 48.0),
                rect(list.min.x + 68.0, y + 6.0, title as f32 * 7.0, 16.0),
                rect(list.min.x + 68.0, y + 30.0, sub as f32 * 6.0, 12.0),
            ] {
                if a.intersects(&list) {
                    widgets::skeleton(ui, a.intersect(list), 4.);
                }
            }
        }
        return;
    }
    let queue = v.app.player.allowed.queue;
    if count > 0 && matches!(key, Some(Key::Up | Key::Down)) {
        let index = if key == Some(Key::Up) {
            s.selected.unwrap_or(0).saturating_sub(1)
        } else {
            s.selected.map_or(0, |i| (i + 1).min(count - 1))
        };
        s.selected = Some(index);
        if !item(index).unwrap().parts(recent, queue).contains(&Some(s.part)) {
            s.part = Part::Title;
        }
    }
    let mut choice = None;
    let mut footer = false;
    if let Some(i) = s.selected {
        let parts = item(i).unwrap().parts(recent, queue);
        if key == Some(Key::Left) {
            s.part = parts.iter().take_while(|p| **p != Some(s.part)).flatten().last().copied().unwrap_or(s.part);
        }
        if key == Some(Key::Right) {
            s.part =
                parts.iter().skip_while(|p| **p != Some(s.part)).skip(1).flatten().next().copied().unwrap_or(s.part);
        }
        if key == Some(Key::Enter) {
            choice = Some((i, if ui.ctx.input.modifiers.shift { Part::Play } else { s.part }));
        }
    }
    ui.in_rect("results", list, |ui| {
        ui.spacing = 0.0;
        if s.reset {
            restore_scroll_offset(ui, "rows", Vec2::ZERO);
            s.reset = false;
        }
        if let Some(i) = s.selected.filter(|_| key.is_some()) {
            let y = HEAD + i as f32 * ROW;
            let top = scroll_offset(ui, "rows").y;
            pull_to(ui, "rows", vec2(0.0, top.min(y).max(y + ROW - list.height())));
        }
        ScrollArea::new().id("rows").show(ui, |ui| {
            let head = ui.allocate(vec2(list.width(), HEAD));
            header(ui, v, head.min);
            // Only the rows on screen are drawn.
            let at = |y: f32| ((y - head.max.y) / ROW).max(0.0);
            let first = (at(ui.clip.min.y).floor() as usize).min(count);
            let last = (at(ui.clip.max.y).ceil() as usize).clamp(first, count);
            ui.space(first as f32 * ROW);
            for i in first..last {
                let row = ui.allocate(vec2(list.width(), ROW));
                let data = item(i).unwrap();
                let active = (s.selected == Some(i)).then_some(s.part);
                ui.in_rect(i, row, |ui| {
                    if let Some(part) = draw_row(ui, v, row, &data, active, &s.text) {
                        choice = Some((i, part));
                    }
                });
            }
            ui.space((count - last) as f32 * ROW);
            let foot = ui.allocate(vec2(list.width(), FOOT));
            footer = foot_button(ui, v, rect(foot.min.x, foot.min.y + 8.0, foot.width(), 40.0), recent, &s.text);
        });
    });
    if footer {
        if recent {
            s.close(ui.ctx);
            v.act(Action::ShowDialog(Some(Dialog::Confirm(Change::ForgetSearches(None)))));
        } else {
            s.submit(ui.ctx, v, &s.text.clone());
        }
    } else if let Some((i, part)) = choice {
        let data = item(i).unwrap();
        if let Some((uri, _)) = data.entity {
            match part {
                Part::Title => {
                    v.act(Action::Do(Change::RememberSearch(uri.clone())));
                    v.act(Action::Open(uri.clone()));
                    s.close(ui.ctx);
                }
                Part::Play if data.parts(recent, queue)[0].is_some() => {
                    let p = &v.app.player;
                    let current = p.playing.as_ref().is_some_and(|a| a.item.uri() == uri)
                        || p.context.as_ref().is_some_and(|c| c.uri == *uri);
                    v.act(if current {
                        Action::TogglePlay
                    } else {
                        Action::Player(Command::PlayContext { uri: uri.clone(), start: None, shuffle: None })
                    });
                    if !recent && uri.kind() != UriKind::Track {
                        v.act(Action::Do(Change::RememberSearch(uri.clone())));
                    }
                }
                Part::Play => {}
                Part::More => v.open_menu(ui, Subject::one(uri, data.title, None)),
                Part::Remove => {
                    v.act(Action::Do(Change::ForgetSearches(Some(uri.clone()))));
                    s.reset();
                }
                Part::Save if matches!(uri.kind(), UriKind::Track | UriKind::Episode) => {
                    if store.is_curated(uri) {
                        s.close(ui.ctx);
                    }
                    v.act(Action::Curate(uri.clone()));
                }
                Part::Save => v.act(Action::Do(Change::Save {
                    uris: Arc::from([uri.clone()]),
                    to: !store.saved.get(uri).unwrap_or(false),
                })),
            }
        } else if part == Part::Title {
            s.submit(ui.ctx, v, data.title);
        }
    }
}

fn foot_button(ui: &mut Ui, v: &mut View, area: Rect, recent: bool, query: &str) -> bool {
    let label =
        if recent { t("Clear recent searches").to_string() } else { put("View all results for ‘{0}’", query) };
    let r = ui.interact(ui.make_id("footer"), area, Sense::Click);
    let text = v.fit(ui, &label, Text::SmallBold, area.width() - 16.0);
    ui.painter().text_centered(area, &text, if r.hovered { DARK.text } else { DARK.subdued }, 1.0);
    v.mark(ui, if recent { "clear-recent-searches" } else { "view-all-results" }, area);
    r.clicked
}

fn draw_row(ui: &mut Ui, v: &mut View, row: Rect, data: &Item, active: Option<Part>, query: &str) -> Option<Part> {
    let r = ui.interact(ui.make_id("title"), row, Sense::Click);
    v.mark(ui, "mouse-only-link", row);
    let over = ui.pointer_in(row) || active.is_some();
    let lit = hover::row(ui, Id::new("suggestions"), row, over, 4.0, TINTED.highlight);
    let cover = rect(row.min.x + 8.0, row.min.y + 8.0, if data.film { 256.0 / 3.0 } else { 48.0 }, 48.0);
    let mut at = vec2(cover.max.x + 12.0, row.min.y + 10.0);
    let mut choice = (r.clicked && ui.ctx.dragged_id().is_none()).then_some(Part::Title);
    let Some((uri, images)) = data.entity else {
        ui.painter().icon(cover.center(), 24.0, Icon::Search, DARK.subdued);
        let (prefix, suffix) = data
            .title
            .split_at_checked(query.len())
            .filter(|(p, _)| p.eq_ignore_ascii_case(query))
            .unwrap_or(("", data.title));
        at.y += 11.0;
        let label = v.fit(ui, prefix, Text::BodyBold, row.width() - 80.0);
        ui.painter().text(at, &label, DARK.text);
        at.x += label.size.x;
        let label = v.fit(ui, suffix, Text::Body, (row.max.x - at.x - 12.0).max(0.0));
        ui.painter().text(at, &label, DARK.subdued);
        return choice;
    };
    crate::menus::drag(ui, &r, || Subject::one(uri, data.title, None));
    if active.is_some() {
        v.mark(ui, "suggestion-marked-entity", row);
    }
    let kind = uri.kind();
    let round = matches!(kind, UriKind::Artist | UriKind::Author | UriKind::User);
    widgets::picture(
        ui,
        v,
        cover,
        images,
        widgets::Blank::of(uri, kind),
        if round { Shape::Round } else { Shape::Square(*radius::BASE) },
    );
    v.mark(ui, "entity-image", cover);
    v.mark(ui, "search-suggestion-cover", cover);
    if r.secondary_clicked {
        choice = Some(Part::More);
    }
    let mut end = row.max.x - 8.0;
    for part in data.parts(query.is_empty(), v.app.player.allowed.queue).into_iter().rev().flatten() {
        let saved = v.app.store.is_curated(uri);
        let follow = matches!(kind, UriKind::Artist | UriKind::Author | UriKind::Show | UriKind::User);
        let (name, icon, label) = match part {
            Part::Title => continue,
            Part::Play => {
                let playing = v.app.player.is_playing.get()
                    && (v.app.player.playing.as_ref().is_some_and(|a| a.item.uri() == uri)
                        || v.app.player.context.as_ref().is_some_and(|c| c.uri == *uri));
                if playing {
                    ("suggestion-play", Icon::Pause, "Pause")
                } else {
                    ("suggestion-play", Icon::Play, "Play")
                }
            }
            Part::More => ("suggestion-more", Icon::More, "More options"),
            Part::Remove => ("remove-item-button", Icon::Close, "Remove"),
            Part::Save => {
                v.act(Action::Want(Query::Saved(Arc::from([uri.clone()]))));
                (
                    "suggestion-save",
                    if saved { Icon::CheckCircle } else { Icon::PlusCircle },
                    match (follow, saved) {
                        (true, true) => "Unfollow",
                        (true, false) => "Follow",
                        (_, true) if matches!(kind, UriKind::Track | UriKind::Episode) => "Add to playlist",
                        (_, true) => "Remove from Your Library",
                        _ => "Add to Your Library",
                    },
                )
            }
        };
        let a = if part == Part::Play {
            cover
        } else {
            end -= 32.0;
            rect(end, row.min.y + 16.0, 32.0, 32.0)
        };
        let b = ui.interact(ui.make_id(name), a, Sense::Click);
        let shown = if part == Part::Save && (saved || v.local.signs.moves(uri)) { 1. } else { lit };
        if shown > 0. {
            let opacity = ui.opacity;
            ui.opacity *= shown;
            if part == Part::Play {
                ui.painter().fill(
                    a,
                    if round { 24.0 } else { crate::theme::cover_radius(4., a) },
                    crate::theme::OVER_MEDIA.base,
                );
            }
            let color = if b.hovered { DARK.text } else { DARK.subdued };
            if part == Part::Save {
                widgets::save_sign(ui, v, b.id, a, 16., (uri, saved), color);
            } else if part == Part::Play {
                widgets::bare_sign(ui, b.id, a.center(), 24.0, icon, crate::theme::OVER_MEDIA.text);
            } else {
                ui.painter().icon(a.center(), 16.0, icon, color);
            }
            if Some(part) == active {
                ui.painter().stroke(a, 4.0, 2.0, DARK.text);
            }
            ui.opacity = opacity;
        }
        v.mark(ui, name, a);
        if part == Part::Save {
            match kind {
                UriKind::Track => v.mark(ui, "suggestion-save-track", a),
                UriKind::Episode => v.mark(ui, "suggestion-save-episode", a),
                UriKind::Artist => v.mark(ui, "suggestion-follow-artist", a),
                _ => {}
            }
        }
        v.tip(ui, &b, t(label));
        if b.clicked {
            if part == Part::Save {
                widgets::sign_pressed(v, b.id, uri, a);
            }
            choice = Some(part);
        }
    }
    let title = v.fit(ui, data.title, Text::Body, (end - at.x).max(0.0));
    ui.painter().text(at, &title, DARK.text);
    let text_area = rect(at.x, at.y, (end - at.x).max(0.), title.size.y);
    v.mark(ui, "search-suggestion-title", text_area);
    if r.hovered && ui.pointer_in(text_area) && v.text(ui, data.title, Text::Body).size.x > text_area.width() {
        widgets::tooltip::offer(ui, &r, data.title, crate::motion::shell::SUGGESTION_TIP);
    }
    at.y += 24.0;
    if data.explicit {
        widgets::explicit(ui, at + vec2(0., 2.), 1.);
        at.x += 20.0;
    }
    let sub = v.fit(ui, &data.sub, Text::Small, (end - at.x).max(0.0));
    ui.painter().text(at, &sub, DARK.subdued);
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::ReleaseKind;

    #[test]
    fn a_suggestion_says_what_it_is() {
        let line = |of, release, by| described(of, kind_name(of, release), by).into_owned();
        assert_eq!(line(UriKind::Album, Some(ReleaseKind::Single), "Mira"), "Single • Mira");
        assert_eq!(line(UriKind::Album, Some(ReleaseKind::Ep), "Mira"), "EP • Mira");
        assert_eq!(line(UriKind::Album, None, "Mira"), "Album • Mira");
        assert_eq!(line(UriKind::Track, None, "Mira"), "Song • Mira");
        assert_eq!(line(UriKind::Artist, None, "Artist"), "Artist");
        assert_eq!(line(UriKind::Playlist, None, ""), "Playlist");
        // What the parser writes when the service names nobody.
        assert_eq!(line(UriKind::Album, None, "Album"), "Album");
        assert_eq!(line(UriKind::Album, Some(ReleaseKind::Single), "Album"), "Single");
        assert_eq!(line(UriKind::Show, None, "Show"), "Podcast");
    }
}
