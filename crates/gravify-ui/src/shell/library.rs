//! Your Library. See docs/spec/library-sidebar.md and the live flags in docs/spec/live-flags.md.
mod controls;
mod dates;
mod drag;
mod items;

use crate::theme::{self, radius, Text, DARK, ELEVATED, GREEN, OPEN_LINE, RAISED, TINTED};
use crate::words::{count, put, t};
use crate::{motion, widgets, Icon, View};
use gravify_model::{
    LibraryFilter as Filter, LibraryItem as Item, LibraryItemKind as Kind, LibrarySortOrder as Sort, Uri, UriKind,
};
use gravify_state::app::{Dialog, Phase};
use gravify_state::library::{Choice, Layout};
use gravify_state::{Action, Change, Command, Failure, LeftState, LibraryView, Query, Route, View as Stored};
use rust_glass::{animation::Spring, input::Key, prelude::*};
use std::sync::Arc;

#[derive(Default)]
struct Sidebar {
    folders: Vec<(Uri, Arc<str>)>,
    search: String,
    searching: bool,
    /// The field has no button to close to.
    always: bool,
    /// The field had the focus in the last frame.
    typing: bool,
    /// The keyboard is on something of the library.
    focused: bool,
    focus_search: bool,
    search_id: Option<Id>,
    picker: Option<usize>,
    creating: Option<usize>,
    chips_left: f32,
    chips_max: f32,
    top: f32,
    /// What the button went down on.
    pressed: Option<Uri>,
    /// Where the other folders were left.
    tops: std::collections::HashMap<Option<Uri>, f32>,
    cursor: usize,
    last: Option<LibraryView>,
    /// The list that is drawn. It stays until the next one can take its place.
    shown: Option<LibraryView>,
    fold: Option<Fold>,
    /// The row of the folder that was opened or closed last.
    toggled: usize,
    /// Whether a folder was entered, and not left.
    deeper: bool,
    hover: Option<(Id, f64)>,
    pulse: Option<(Uri, f64)>,
}

/// The rows of an opened folder on their way out from under it, or back.
#[derive(Clone, Copy)]
struct Fold {
    /// The row of the folder, and how many follow that belong to it.
    at: usize,
    count: usize,
    /// How much of them is out, from 0 to 1.
    out: Spring,
    time: f64,
}

impl Sidebar {
    /// The list to draw when `key` is wanted. Opening a folder keeps the rows there are until those with its content are
    /// here, and closing one keeps its content until it is gone.
    fn unfold(&mut self, ctx: &mut Context, v: &View, key: &LibraryView) -> LibraryView {
        let store = &v.app.store.library;
        let rows = |key: &LibraryView| store.view(key).ready().map(|l| l.rows.len());
        let old = self.shown.take().unwrap_or_else(|| key.clone());
        let same = old != *key && LibraryView { expanded: key.expanded.clone(), ..old.clone() } == *key;
        let more = key.expanded.len() > old.expanded.len();
        let now = match (rows(&old), rows(key)) {
            (Some(before), Some(after)) if same && !ctx.theme.reduce_motion => {
                let count = before.abs_diff(after);
                if self.fold.is_none_or(|f| f.at != self.toggled || f.count != count) {
                    let out = Spring::new(if more { 0. } else { 1. });
                    self.fold = Some(Fold { at: self.toggled, count, out, time: ctx.time });
                }
                if more || before <= after {
                    key.clone()
                } else {
                    old
                }
            }
            (Some(_), None) if same && !matches!(store.view(key), Stored::Failed(_)) => old,
            _ => {
                if old != *key {
                    self.fold = None;
                }
                key.clone()
            }
        };
        let open = now == *key;
        self.shown = Some(now.clone());
        let Some(fold) = &mut self.fold else { return now };
        let dt = if fold.time == ctx.time { 0. } else { ctx.dt };
        fold.time = ctx.time;
        if fold.out.step_within(if open { 1. } else { 0. }, motion::LIBRARY_FOLD, dt, 0.002) {
            ctx.request_repaint();
            return now;
        }
        self.fold = None;
        self.shown = Some(key.clone());
        key.clone()
    }

    fn folder(&self) -> Option<Uri> {
        self.folders.last().map(|f| f.0.clone())
    }

    fn enter(&mut self, v: &mut View, item: &Item) {
        let filters = v.app.panels.library.filters(self.folder().as_ref()).to_vec();
        if !v.app.panels.library.has_folder(&item.uri) {
            v.act(Action::Library(Choice::Filter(Some(item.uri.clone()), filters)));
        }
        self.deeper = true;
        self.folders.push((item.uri.clone(), item.name.clone()));
        self.clear_search();
    }

    fn back(&mut self) {
        self.deeper = false;
        self.folders.pop();
        self.clear_search();
    }

    fn clear_search(&mut self) {
        self.search.clear();
        self.searching = false;
        self.focus_search = false;
    }

    fn filter(&mut self, v: &mut View, filters: Vec<Filter>) {
        v.act(Action::Library(Choice::Filter(self.folder(), filters)));
        self.chips_left = 0.;
    }

    fn shortcuts(&mut self, ui: &mut Ui, v: &mut View, rail: bool) {
        if ui.ctx.input.repeat || v.app.dialog.is_some() || v.local.menu.is_some() {
            return;
        }
        let search_focus = self.search_id.is_some_and(|id| ui.ctx.has_focus(id));
        let input = &mut ui.ctx.input;
        let m = input.modifiers;
        let mut open = false;
        if m.alt && m.shift && !m.ctrl {
            let categories = [
                None,
                Some(Filter::Playlists),
                Some(Filter::PodcastsAndShows),
                Some(Filter::Artists),
                Some(Filter::Albums),
                Some(Filter::Audiobooks),
                Some(Filter::Authors),
                Some(Filter::Events),
            ];
            for (i, category) in categories.into_iter().enumerate() {
                if input.take_key(Key::Char((b'0' + i as u8) as char)) {
                    self.folders.clear();
                    self.clear_search();
                    self.filter(v, category.into_iter().collect());
                    open = true;
                }
            }
            if input.take_key(Key::Char('l')) {
                v.act(Action::SetLeft(if rail { LeftState::Default } else { LeftState::Collapsed }));
            }
            for (key, delta) in [(Key::Left, -10), (Key::Right, 10)] {
                if input.take_key(key) {
                    let width = v.app.panels.left_width();
                    v.act(Action::DragLeft(match (width, delta) {
                        (72, 10) => 280,
                        (280, -10) => 72,
                        _ => width + delta,
                    }));
                }
            }
        }
        if m.ctrl && m.alt && input.take_key(Key::Char('f')) {
            self.filter(v, Vec::new());
            self.focus_search = true;
            self.searching = true;
            open = true;
        }
        if rail && open {
            v.act(Action::SetLeft(LeftState::Default))
        }
        if self.picker.is_none()
            && self.creating.is_none()
            && self.searching
            && search_focus
            && input.take_key(Key::Escape)
        {
            // The first one clears the text, the next one closes the field.
            if self.always {
                self.search.clear();
            } else if self.search.is_empty() {
                self.searching = false;
                self.typing = false;
                controls::return_focus(ui, ui.make_id("Search in Your Library"));
            } else {
                self.search.clear();
            }
            ui.ctx.request_repaint();
        }
    }
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    let id = ui.make_id("library");
    let mut sidebar: Sidebar = ui.ctx.take(id);
    let area = ui.available();
    let panels = &v.app.panels;
    let full = panels.library_fullscreen;
    let rail = !full && panels.left_state() == LeftState::Collapsed;
    let saved = &panels.library;
    if v.app.phase == Phase::SignedOut {
        empty(ui, v, area, None, "", None);
        return;
    }
    let focus_mark = ui.ctx.focus_mark();
    sidebar.shortcuts(ui, v, rail);
    let layout = if rail { Layout::List } else { saved.layout };
    let folder = sidebar.folder();
    let filters = saved.filters(folder.as_ref()).to_vec();
    let (order, reversed) = saved.sort(filters.first().copied());
    let local = v.app.settings.show_local_files
        && folder.is_none()
        && matches!(filters[..], [] | [Filter::Playlists])
        && t("Local Files").to_lowercase().contains(&sidebar.search.trim().to_lowercase());
    let key = LibraryView {
        local,
        filters,
        order,
        reversed,
        pin_order: saved.pin_order.clone(),
        text: sidebar.search.as_str().into(),
        folder,
        expanded: if rail || layout.grid() { Default::default() } else { saved.expanded.clone() },
    };
    if sidebar.last.as_ref() != Some(&key) {
        // Every folder keeps its own place.
        let old = sidebar.last.as_ref().map(|view| view.folder.clone()).unwrap_or_default();
        let top = std::mem::take(&mut sidebar.top);
        if old != key.folder {
            sidebar.tops.insert(old, top);
            sidebar.top = sidebar.tops.get(&key.folder).copied().unwrap_or_default();
        }
        sidebar.cursor = 0;
        sidebar.last = Some(key.clone());
    }
    if !matches!(v.app.store.library.view(&key), Stored::Ready(list) if !list.rows.is_empty()) {
        v.act(Action::Want(Query::Library(key.clone(), 0)));
    }
    let shown = sidebar.unfold(ui.ctx, v, &key);
    let stored = v.app.store.library.view(&shown);
    let query = Query::Library(shown, 0);
    let available = match &stored {
        Stored::Ready(l) => l.info.as_slice(),
        _ => &[],
    };
    let empty_root = matches!(&stored, Stored::Ready(l) if l.rows.is_empty())
        && key.filters.is_empty()
        && key.text.is_empty()
        && key.folder.is_none();
    let filters = if rail || empty_root { Vec::new() } else { controls::visible_filters(&key, available) };
    // Measured before a click on "Back", like the list that is drawn below.
    let rail_top = 115. + sidebar.rail_back();
    sidebar.header(ui, v, area, rail, full, empty_root);
    if rail {
        sidebar.picker = None;
        // What is held over the arrow is meant for the arrow.
        let arrow = !sidebar.folders.is_empty() && ui.pointer_in(controls::rail_arrow(area));
        if !arrow && sidebar.linger(ui, id, area) {
            v.act(Action::SetLeft(LeftState::Default));
        }
    }
    let mut body = area;
    body.min.y += if rail {
        rail_top
    } else if empty_root {
        60.
    } else if full {
        110.
    } else {
        header_height(area.width()) + FILTER_ROW + TOOLBAR
    };
    if full && !layout.grid() && !empty_root {
        items::columns(ui, v, body);
        body.min.y += 40.;
    }
    // Beside a page the search and the order scroll away with the list. The full library keeps them in its header.
    let head = if rail || full || empty_root { 0. } else { TOOLBAR };
    // Start below the native header, including folder navigation and any visible filter chips.
    // Reserve space before scrolling so the shortcut cannot cover a library item.
    if !full && v.app.has(gravify_state::builtin::BuiltIn::DiscoverShortcut) {
        if !rail && key.folder.is_some() && filters.is_empty() {
            body.min.y -= FILTER_ROW;
        }
        let y = body.min.y - head;
        if area.max.y - y >= 108. {
            controls::discover(ui, v, rect(area.min.x + 8., y, area.width() - 16., 44.), rail);
            // The search below starts 2 px lower than its row, so that is 8 px as above.
            body.min.y += if head > 0. { 50. } else { 48. };
        }
    }
    let mut pane = body;
    pane.min.y -= head;
    let length = match &stored {
        Stored::Failed(_) => 0,
        Stored::Ready(l) => l.rows.len(),
        _ => 50,
    };
    let shown = (length > 0).then(|| sidebar.scroll(ui, v, pane, head, layout, length));
    if shown.is_none() {
        sidebar.top = 0.;
    }
    if !rail && !empty_root {
        sidebar.toolbar(ui, v, area, pane, &key, filters, full);
    }
    let clip = ui.clip;
    ui.clip = clip.intersect(pane);
    let (swap, by) = (ui.make_id("folder"), if sidebar.deeper { 24. } else { -24. });
    crate::touch::swap(ui, swap, Id::new(&key.folder), vec2(by, 0.), |ui| match stored {
        Stored::Failed(why) => {
            if rail {
                v.act(Action::SetLeft(LeftState::Default));
            }
            if why == Failure::NotFound && key.folder.is_some() {
                sidebar.folders.clear();
                sidebar.clear_search();
                ui.ctx.request_repaint();
            } else {
                empty(ui, v, body, Some(why), "", key.folder.clone());
            }
        }
        Stored::Ready(l) if l.rows.is_empty() => {
            if !key.text.is_empty() && rail {
                sidebar.clear_search();
                ui.ctx.request_repaint();
            } else if key.text.is_empty() && !key.filters.is_empty() {
                sidebar.filter(v, key.filters[..key.filters.len() - 1].to_vec());
            } else if !rail {
                empty(ui, v, body, None, &key.text, key.folder.clone());
            }
        }
        data => {
            if let Some(m) = shown {
                sidebar.items(ui, v, pane, &m, data.ready().map(|l| &l.rows), query);
            }
        }
    });
    if sidebar.top > 0. && !rail && (!full || layout.grid()) {
        let header = rect(area.min.x, area.min.y, area.width(), pane.min.y - area.min.y);
        ui.painter().shadow(header.translate(vec2(0., 6.)), 0., 10., *theme::LIBRARY_SHADOW);
    }
    if !ui.ctx.input.down {
        sidebar.hover = None;
    }
    ui.clip = clip;
    // The text field shows its focus also when it was clicked.
    let focused = ui.ctx.shows_focus_since(focus_mark) || sidebar.search_id.is_some_and(|id| ui.ctx.has_focus(id));
    if std::mem::replace(&mut sidebar.focused, focused) != focused {
        ui.ctx.request_repaint();
    }
    // TextEdit consumes Escape itself, so the field is handled before drawing.
    // Other library controls participate in the same focus group.
    if !sidebar.search.is_empty()
        && ui.ctx.input.key(Key::Escape)
        && sidebar.picker.is_none()
        && sidebar.creating.is_none()
        && v.app.dialog.is_none()
        && v.local.menu.is_none()
        && ui.ctx.focus_after(focus_mark, id)
    {
        ui.ctx.input.take_key(Key::Escape);
        sidebar.search.clear();
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id, sidebar);
}

// The 16 px header insets don't count toward the Create pill's 300 px breakpoint.
fn create_label(width: f32) -> bool {
    width - 32. >= 300.
}

const FILTER_ROW: f32 = 48.;

/// Height of the row with the search and the order above the items.
const TOOLBAR: f32 = 42.;

fn header_height(width: f32) -> f32 {
    if create_label(width) {
        60.
    } else {
        59.
    }
}

fn label(ui: &mut Ui, v: &View, area: Rect, text: &str, style: Text, ink: Color) {
    if area.width() <= 0. || text.is_empty() {
        return;
    }
    let line = v.fit(ui, text, style, area.width());
    ui.painter().text(vec2(area.min.x, area.center().y - line.size.y / 2.), &line, ink);
}

fn empty(ui: &mut Ui, v: &mut View, area: Rect, error: Option<Failure>, query: &str, folder: Option<Uri>) {
    let (name, title, button) = if let Some(why) = error {
        (
            "library-error",
            t(if why == Failure::Offline { "You're offline" } else { "Something went wrong" }).into(),
            Some(("Try again", Action::TryAgain)),
        )
    } else if !query.is_empty() {
        ("library-no-results", put("Couldn't find “{0}”", query), None)
    } else {
        (
            "library-empty",
            t("Create your first playlist").into(),
            Some(("Create playlist", Action::Do(drag::create(folder, Arc::from([]))))),
        )
    };
    v.mark(ui, name, area);
    let text = v.fit(ui, &title, Text::BodyBold, area.width() - 32.);
    ui.painter().text_centered(rect(area.min.x, area.min.y + 24., area.width(), 32.), &text, DARK.text, 1.);
    if let Some((name, action)) = button {
        let at = area.min + vec2(24., 72.);
        let r = widgets::button(ui, v, name, at, t(name), widgets::Fill::White, widgets::Size::Small);
        v.mark(ui, name, r.rect);
        if r.clicked {
            v.act(action);
        }
    }
}
