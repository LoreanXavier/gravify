use super::*;
use crate::hover;
use crate::menus::Subject;
use gravify_state::Rows;
use rust_glass::widgets::scroll::{glide, glide_target, glide_to};

pub(super) struct Matrix {
    area: Rect,
    /// What scrolls above the first row.
    head: f32,
    layout: Layout,
    rail: bool,
    full: bool,
    columns: usize,
    width: f32,
    height: f32,
    /// The rows after this one are higher by so much: those of a folder that are not out yet.
    fold: Option<(usize, f32)>,
}

impl Matrix {
    fn new(mut area: Rect, head: f32, layout: Layout, rail: bool, full: bool) -> Self {
        area = area.shrink2(vec2(if rail { 4. } else { 8. }, 0.));
        let min = match layout {
            Layout::SmallGrid => 104.,
            Layout::LargeGrid if full => 160.,
            Layout::LargeGrid => 128.,
            _ => area.width(),
        };
        let columns = ((area.width() / min) as usize).max(1);
        let width = area.width() / columns as f32;
        let height = match layout {
            Layout::List => crate::theme::row(64.),
            Layout::Compact => crate::theme::row(32.),
            Layout::SmallGrid => width,
            Layout::LargeGrid => width + 52.,
        };
        Self { area, head, layout, rail, full, columns, width, height, fold: None }
    }

    fn hidden(&self) -> f32 {
        self.fold.map_or(0., |f| f.1)
    }

    fn row(&self, i: usize, top: f32) -> Rect {
        let top = top + self.fold.filter(|f| i > f.0).map_or(0., |f| f.1);
        rect(
            self.area.min.x + (i % self.columns) as f32 * self.width,
            self.area.min.y + self.head + (i / self.columns) as f32 * self.height - top,
            self.width,
            self.height,
        )
    }

    /// Where the list has to stand to show all of a row, `top` if it does.
    fn shown(&self, i: usize, top: f32) -> f32 {
        let row = self.row(i, top);
        top + (row.max.y - self.area.max.y).max(0.) + (row.min.y - self.area.min.y).min(0.)
    }

    fn visible(&self, top: f32, n: usize) -> std::ops::Range<usize> {
        let top = top - self.head;
        let from = (top / self.height).floor() as usize * self.columns;
        let end = ((top + self.area.height()) / self.height).ceil() as usize * self.columns;
        from.min(n)..end.min(n)
    }

    fn content(&self, n: usize) -> f32 {
        self.head + n.div_ceil(self.columns) as f32 * self.height + 8. - self.hidden()
    }

    fn cover(&self, row: Rect, depth: u32) -> Rect {
        match self.layout {
            Layout::Compact => Rect::default(),
            Layout::List => rect(row.min.x + 8. + depth.min(5) as f32 * 16., row.min.y + 8., 48., 48.),
            Layout::SmallGrid => row.shrink(8.),
            Layout::LargeGrid => rect(row.min.x + 12., row.min.y + 12., self.width - 24., self.width - 24.),
        }
    }
}

fn spans(row: Rect) -> [Rect; 3] {
    let x = row.min.x + 8.;
    let w = row.width() - 16.;
    [0., 0.56, 0.78]
        .map(|part| rect(x + w * part, row.min.y, w * if part == 0. { 0.56 } else { 0.22 } - 12., row.height()))
}

pub(super) fn columns(ui: &mut Ui, v: &mut View, a: Rect) {
    let row = rect(a.min.x + 8., a.min.y, a.width() - 16., 36.);
    for (area, name) in spans(row).into_iter().zip(["Title", "Date added", "Played"]) {
        label(ui, v, area, t(name), Text::Small, DARK.subdued);
        v.mark(ui, name, area);
    }
    ui.painter().fill(rect(row.min.x, row.max.y, row.width(), 1.), 0., DARK.line);
}

impl Sidebar {
    /// Moves the list by the wheel and the keys, before anything of it is drawn.
    pub(super) fn scroll(&mut self, ui: &mut Ui, v: &View, area: Rect, head: f32, layout: Layout, n: usize) -> Matrix {
        let full = v.app.panels.library_fullscreen;
        let rail = !full && v.app.panels.left_state() == LeftState::Collapsed;
        let mut m = Matrix::new(area, head, layout, rail, full);
        m.fold = self.fold.map(|f| (f.at, f.count as f32 * m.height * (1. - f.out.value)));
        let max = (m.content(n) - area.height()).max(0.);
        let id = ui.make_id("library-scroll");
        let focused = ui.make_id(("library-item", self.cursor));
        if ui.ctx.has_focus(focused) && self.picker.is_none() && n > 0 && !ui.ctx.input.modifiers.alt {
            let mut next = self.cursor;
            let step = m.columns;
            let page = (area.height() / m.height).floor() as usize * step;
            for (key, _) in ui.ctx.input.keys.clone() {
                if matches!(key, Key::PageUp | Key::PageDown | Key::Home | Key::End) {
                    ui.ctx.input.take_key(key);
                }
                next = match key {
                    Key::Up => next.saturating_sub(step),
                    Key::Down => next + step,
                    Key::Left if step > 1 => next.saturating_sub(1),
                    Key::Right if step > 1 => next + 1,
                    Key::PageUp => next.saturating_sub(page),
                    Key::PageDown => next + page,
                    Key::Home => 0,
                    Key::End => n - 1,
                    _ => next,
                }
                .min(n - 1);
            }
            if next != self.cursor {
                self.cursor = next;
                ui.ctx.focus_with_keys(ui.make_id(("library-item", next)));
                let rest = glide_target(ui.ctx, id);
                glide_to(ui.ctx, id, if next < m.columns { 0. } else { m.shown(next, rest) });
            }
        }
        glide(ui, id, area, [false, true], &mut self.top, max);
        m
    }

    pub(super) fn items(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        area: Rect,
        m: &Matrix,
        rows: Option<&Rows<Item>>,
        query: Query,
    ) {
        let (layout, rail, full) = (m.layout, m.rail, m.full);
        let n = rows.map_or(50, Rows::len);
        let content = m.content(n);
        let range = m.visible(self.top, n);
        // Velocity-aware scroll look-ahead: prefetch upcoming library API pages and covers before rows appear.
        let (before_px, after_px) =
            v.pictures.scroll_ahead(ui.make_id("library-scroll-ahead"), self.top, area.height(), ui.ctx.time);
        let before_rows = (before_px / m.height.max(1.)).ceil() as usize * m.columns;
        let after_rows = (after_px / m.height.max(1.)).ceil() as usize * m.columns;
        if rows.is_some() {
            let want_start = range.start.saturating_sub(before_rows.min(25));
            let want_end = (range.end + after_rows.min(50)).min(n);
            v.act(Action::WantRows(query, want_start..want_end));
        }
        if let Some(rows) = rows.filter(|_| m.layout != Layout::Compact) {
            let sample = m.cover(m.row(0, 0.), 0);
            if sample.is_positive() {
                let pre = range.start.saturating_sub(before_rows)..range.start;
                let post = range.end..(range.end + after_rows).min(n);
                for i in post.chain(pre) {
                    if let Some(item) = rows.get(i) {
                        v.pictures.aside(ui.ctx, &item.images, sample.size());
                    }
                }
            }
        }
        v.mark(
            ui,
            "library-grid",
            rect(m.area.min.x, m.area.min.y + m.head - self.top, m.area.width(), content - m.head - 8.),
        );
        let mut over_row = false;
        let now = if full { v.local.unix_time() / 86400 } else { 0 };
        let clip = ui.clip;
        let end = range.end + (m.hidden() / m.height).ceil() as usize;
        for i in range.start..end.min(n) {
            let row = m.row(i, self.top);
            if let Some((at, _)) = m.fold.filter(|f| i > f.0) {
                let top = m.row(at, self.top).max.y;
                ui.clip = clip.intersect(rect(area.min.x, top, area.width(), area.max.y - top));
                if !row.intersect(ui.clip).is_positive() {
                    continue;
                }
            }
            over_row |= ui.pointer_in(row);
            let Some(item) = rows.and_then(|r| r.get(i)) else {
                let id = ui.make_id(("library-item", i));
                ui.focusable(id);
                if rows.is_some_and(|r| r.has_failed(i)) {
                    let r = ui.interact(id, row, Sense::Click);
                    label(ui, v, row.shrink(8.), t("Try again"), Text::Small, DARK.subdued);
                    if r.clicked {
                        v.act(Action::TryAgain);
                    }
                } else {
                    v.mark(ui, "library-placeholder", row);
                    let cover = m.cover(row, 0);
                    if cover.is_positive() {
                        widgets::skeleton(ui, cover, *radius::BASE);
                    }
                    if !layout.grid() && !rail {
                        let x = if layout == Layout::List { cover.max.x + 12. } else { row.min.x + 8. };
                        widgets::skeleton(ui, rect(x, row.center().y - 6., row.width() * 0.45, 12.), *radius::BASE);
                    }
                }
                continue;
            };
            self.item(ui, v, m, i, item, now);
        }
        ui.clip = clip;
        // The list is still on its way to the row that a key chose.
        let focused = ui.make_id(("library-item", self.cursor));
        if self.cursor < n && !range.contains(&self.cursor) && ui.ctx.has_focus(focused) {
            ui.focusable(focused);
        }
        let mut below = area;
        below.min.y += (m.head - self.top).max(0.);
        if !over_row && ui.pointer_in(below) {
            if ui.ctx.input.secondary_clicked {
                self.background_menu(ui, v, ui.ctx.input.pointer.unwrap_or_default());
            }
            self.drop_background(ui, v, below);
        }
        if content > area.height() {
            let first = range.filter_map(|i| rows?.get(i)).find(|item| !item.pinned);
            self.scrollbar(ui, v, area, content, first);
        }
    }

    fn subject(&self, item: &Item) -> Subject {
        Subject { in_folder: item.folder_depth > 0 || self.folder().is_some(), ..Subject::library(item) }
    }

    fn scrollbar(&mut self, ui: &mut Ui, v: &mut View, area: Rect, content: f32, first: Option<&Item>) {
        let (r, by) = widgets::scrollbar(ui, ui.make_id("scrollbar"), area, content, &mut self.top);
        if let Some(by) = by {
            let rows = ui.make_id("library-scroll");
            glide_to(ui.ctx, rows, self.top + by);
        }
        let thumb = r.rect;
        v.mark(ui, "library-scrollbar", thumb);
        if r.held {
            if let Some(group) = first.and_then(|i| dates::group(i, self.last.as_ref()?.order)) {
                let text = v.text(ui, &group, Text::Small);
                let badge = rect(area.max.x - 36. - text.size.x, thumb.center().y - 14., text.size.x + 16., 28.);
                ui.painter().fill(badge, *radius::BASE, *theme::GROUP_BADGE);
                ui.painter().text_centered(badge, &text, DARK.text, 1.);
                v.mark(ui, "library-scroll-group", badge);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn item(&mut self, ui: &mut Ui, v: &mut View, m: &Matrix, i: usize, item: &Item, now: i64) {
        let row = m.row(i, self.top);
        let filter = self.last.as_ref().and_then(|view| view.filters.first().copied());
        let id = ui.make_id(("library-item", i));
        ui.focusable(id);
        let hovered = ui.pointer_in(row);
        // The rows can change places while the button is down, and nobody meant the one that comes.
        if ui.ctx.input.pressed && hovered {
            self.pressed = Some(item.uri.clone());
        } else if ui.ctx.is_active(id) && self.pressed.as_ref() != Some(&item.uri) && ui.ctx.dragged_id().is_none() {
            ui.ctx.cancel_press();
        }
        let r = ui.interact(id, row, Sense::Drag);
        ui.hand(&r);
        ui.ctx.pass_middle(id);
        ui.ctx.access_label(id, name(item));
        v.mark(ui, "library-item", row);
        let current = v.app.player.context.as_ref().is_some_and(|c| c.uri == item.uri);
        let (playing, sign) = (current && v.app.player.is_playing.get(), widgets::has_sign(v, current));
        let route = route(item);
        let selected = route.as_ref() == Some(&v.app.page().route);
        let folder = item.kind == Kind::Folder;
        let toggle = folder && !m.rail && !m.layout.grid();
        let open = v.app.panels.library.expanded.binary_search(&item.uri).is_ok();
        let dragging = ui.ctx.dragged_id().is_some();
        let ground = match (r.held, selected) {
            (true, _) => DARK.press,
            (_, true) => Color::TRANSPARENT,
            _ => RAISED.base,
        };
        let lit = if m.layout.grid() || m.rail {
            let lit = hover::fade(ui.ctx, id, hovered);
            ui.painter().fill(row, Corner::Circular(*radius::CARD), ground.fade(lit));
            lit
        } else {
            let rows = ui.make_id("library-rows");
            hover::row(ui, rows, row, hovered, *radius::CARD, ground)
        };
        if selected && !r.held {
            match theme::open_row(v.pictures.color(&item.images).or(item.color)) {
                Some([left, right]) => {
                    ui.painter().gradient(row, *radius::CARD, left, right, vec2(1., 0.));
                    ui.painter().fill(row, *radius::CARD, TINTED.highlight.fade(lit));
                }
                None => {
                    ui.painter().fill(row, Corner::Circular(*radius::CARD), TINTED.base.lerp(TINTED.press, lit));
                }
            }
        }
        if selected && !m.layout.grid() && theme::grave().line {
            // What plays has its own sign, so open and playing differ without color.
            let line = Rect::from_min_size(vec2(row.min.x, row.center().y - OPEN_LINE.y / 2.), OPEN_LINE);
            ui.painter().fill(line, OPEN_LINE.x / 2., DARK.subdued);
            v.mark(ui, "library-open", line);
        }
        if ui.ctx.shows_focus(id) {
            ui.painter().stroke(row, *radius::CARD, 2., DARK.text);
        }
        let cover = m.cover(row, item.folder_depth);
        let playable = match item.kind {
            Kind::Folder => item.count != Some(0),
            Kind::Other => route == Some(Route::LocalFiles),
            _ => true,
        };
        let mini = m.rail || m.layout == Layout::SmallGrid;
        let mut hit_play = false;
        if cover.is_positive() {
            if m.layout.grid() {
                let round = matches!(item.uri.kind(), UriKind::Artist | UriKind::Author);
                let corner = if round { cover.width() / 2. } else { *radius::BASE };
                ui.painter().shadow(cover.translate(vec2(0., 8.)), corner, 24., *theme::HERO_SHADOW);
            }
            draw_cover(ui, v, cover, item);
            if let Some((uri, until)) = &self.pulse {
                if uri == &item.uri && *until > ui.ctx.time && !ui.ctx.theme.reduce_motion {
                    let alpha = ((*until - ui.ctx.time) / motion::DROP_PULSE * std::f64::consts::PI).sin() as f32;
                    ui.painter().stroke(cover, cover_corner(cover, item), 3., GREEN.alpha(alpha));
                    ui.ctx.request_repaint();
                }
            }
            if playable && !mini {
                let play = if m.layout == Layout::LargeGrid {
                    rect(cover.max.x - 56., cover.max.y - 48., 48., 48.)
                } else {
                    cover
                };
                v.mark(ui, "library-play", play);
                hit_play = ui.pointer_in(play);
                let shown = if playing && m.layout == Layout::LargeGrid { 1. } else { lit };
                if shown > 0. {
                    let opacity = ui.opacity;
                    ui.opacity *= shown;
                    let glyph = if playing { Icon::Pause } else { Icon::Play };
                    if m.layout == Layout::LargeGrid {
                        let sign = widgets::play_sign_at_once(ui.ctx, id.with("play"), playing, hit_play);
                        widgets::paint_play(&mut ui.painter(), play, 0.5, sign, *GREEN, theme::ACCENT.text);
                    } else {
                        ui.painter().fill(cover, cover_corner(cover, item), theme::OVER_MEDIA.base);
                        widgets::bare_sign(ui, id.with("play"), play.center(), 24., glyph, theme::OVER_MEDIA.text);
                    }
                    ui.opacity = opacity;
                }
            }
        }
        let active = if current { *GREEN } else { DARK.text };
        let toggle_area = rect(row.max.x - 40., row.center().y - 16., 32., 32.);
        if mini {
            if hovered && !dragging {
                tooltip(ui, v, row, item, filter, playing);
            }
        } else if m.layout == Layout::LargeGrid {
            let line = rect(cover.min.x, cover.max.y + 8., cover.width(), 22.);
            label(ui, v, line, name(item), Text::Body, active);
            metadata(ui, v, item, filter, rect(line.min.x, line.max.y + 2., line.width(), 20.));
        } else {
            let [first, added, played] = spans(row);
            let right = if m.full {
                first.max.x
            } else if toggle || sign {
                toggle_area.min.x
            } else {
                row.max.x - 8.
            };
            let y = row.center().y;
            if m.layout == Layout::List {
                let x = cover.max.x + 12.;
                label(ui, v, rect(x, y - 22., right - x, 22.), name(item), Text::Body, active);
                metadata(ui, v, item, filter, rect(x, y + 2., right - x, 20.));
            } else {
                let mut x = row.min.x + 8. + 16. * item.folder_depth.min(5) as f32;
                if item.pinned {
                    pin(ui, x, y);
                    x += 20.;
                }
                let title = v.fit(ui, name(item), Text::Body, right - x);
                ui.painter().text(vec2(x, y - title.size.y / 2.), &title, active);
                x += title.size.x;
                let more = match item.kind {
                    _ if shows_kind(item, filter, true) => kind(item),
                    Kind::Album => item.subtitle.as_ref(),
                    _ => "",
                };
                if !more.is_empty() && x + 14. < right {
                    let dot = v.text(ui, "•", Text::Small);
                    ui.painter().text(vec2(x + 7. - dot.size.x / 2., y - 10.), &dot, DARK.subdued);
                    label(ui, v, rect(x + 14., y - 10., right - x - 14., 20.), more, Text::Small, DARK.subdued);
                }
            }
            if m.full {
                for (area, date) in [(added, &item.added_at), (played, &item.played_at)] {
                    label(ui, v, area, &dates::relative(date.as_deref(), now), Text::Small, DARK.subdued);
                }
            }
            if toggle {
                v.mark(ui, "library-folder-toggle", toggle_area);
                ui.painter().icon(
                    toggle_area.center(),
                    18.,
                    if open { Icon::ChevronDown } else { Icon::ChevronRight },
                    DARK.subdued,
                );
            } else if sign {
                widgets::playing_sign(ui, v, Rect::from_center_size(toggle_area.center(), Vec2::splat(14.)));
            }
        }
        if r.pressed || r.focused {
            self.cursor = i;
        }
        if r.pressed {
            ui.ctx.set_focus(Some(id));
        }
        v.leads_to(ui, &r, &item.uri);
        if r.secondary_clicked {
            v.open_menu(ui, self.subject(item));
        }
        let keys = r.focused
            && !ui.ctx.input.repeat
            && self.picker.is_none()
            && self.creating.is_none()
            && v.local.menu.is_none()
            && v.app.dialog.is_none();
        if self.drag_item(ui, v, &r, item, i, m.layout) {
            return;
        }
        let input = &ui.ctx.input;
        if keys && input.modifiers.alt && input.key(Key::Char('j')) {
            v.open_menu(ui, self.subject(item));
            if let Some(menu) = &mut v.local.menu {
                menu.at = vec2(row.center().x, row.max.y);
            }
        }
        if keys && (input.key(Key::Delete) || input.key(Key::Backspace)) {
            let change = match item.kind {
                Kind::Folder => Some(Change::DeleteFolder(item.uri.clone())),
                Kind::Playlist | Kind::Artist | Kind::Album | Kind::Audiobook => {
                    Some(Change::Save { uris: Arc::from([item.uri.clone()]), to: false })
                }
                _ => None,
            };
            if let Some(change) = change {
                v.act(Action::ShowDialog(Some(Dialog::Confirm(change))));
            }
        }
        let enter = keys && input.key(Key::Enter);
        let chevron = toggle && ui.pointer_in(toggle_area);
        if r.clicked && chevron {
            self.toggled = i;
            v.act(Action::Library(Choice::Expand(item.uri.clone())));
        } else if playable
            && ((r.double_clicked && !chevron && !hit_play)
                || (r.clicked && hit_play)
                || (enter && input.modifiers.shift))
        {
            v.act(if current && !r.double_clicked {
                Action::TogglePlay
            } else {
                Action::Player(Command::PlayContext { uri: item.uri.clone(), start: None, shuffle: None })
            });
        } else if (r.clicked && !input.modifiers.command && !input.modifiers.shift) || (enter && !input.modifiers.shift)
        {
            let id = ui.make_id("library-scroll");
            let rest = glide_target(ui.ctx, id);
            glide_to(ui.ctx, id, m.shown(i, rest));
            if folder {
                self.enter(v, item);
            } else if let Some(route) = route {
                if m.full {
                    v.act(Action::LibraryFullscreen(false));
                }
                v.local.shell.keep_focus = true;
                v.act(if selected { Action::Replace(route.into()) } else { Action::Go(route.into()) });
            }
        }
    }
}

pub(super) fn route(item: &Item) -> Option<Route> {
    match item.kind {
        Kind::LikedSongs => Some(Route::LikedSongs),
        Kind::YourEpisodes => Some(Route::YourEpisodes),
        _ if item.uri.is_local_files() => Some(Route::LocalFiles),
        _ if item.uri.kind() == UriKind::Author => Some(Route::Author(item.uri.id().into())),
        _ => Route::of(&item.uri),
    }
}

fn kind(item: &Item) -> &'static str {
    t(match item.kind {
        Kind::LikedSongs | Kind::Playlist | Kind::YourEpisodes => "Playlist",
        Kind::Artist => "Artist",
        Kind::Folder => "Folder",
        Kind::Album => item.release_kind.unwrap_or(gravify_model::ReleaseKind::Album).label(),
        Kind::Show => "Podcast",
        Kind::Audiobook => "Audiobook",
        Kind::Episode => "Episode",
        Kind::Other if item.uri.kind() == UriKind::Author => "Author",
        Kind::Other if item.uri.is_local_files() => "Playlist",
        Kind::Other => "",
    })
}

/// The chosen filter already says the kind of its items, except non-Album releases (Single, EP, Compilation) keep their
/// release type under the Albums filter in non-compact views (`7773`). Folders only count what is in them.
fn shows_kind(item: &Item, filter: Option<Filter>, compact: bool) -> bool {
    match item.kind {
        Kind::Folder => false,
        Kind::LikedSongs | Kind::YourEpisodes | Kind::Playlist => filter != Some(Filter::Playlists),
        Kind::Album => {
            filter != Some(Filter::Albums)
                || (!compact && !matches!(item.release_kind, None | Some(gravify_model::ReleaseKind::Album)))
        }
        Kind::Artist => filter != Some(Filter::Artists),
        Kind::Show => filter != Some(Filter::PodcastsAndShows),
        Kind::Audiobook => filter != Some(Filter::Audiobooks),
        Kind::Other if item.uri.kind() == UriKind::Author => filter != Some(Filter::Authors),
        Kind::Other if item.uri.is_local_files() => filter != Some(Filter::Playlists),
        Kind::Episode | Kind::Other => true,
    }
}

fn name(item: &Item) -> &str {
    crate::words::called(&item.uri, &item.name)
}

fn subtitle(app: &gravify_state::App, item: &Item, filter: Option<Filter>) -> String {
    let songs = match item.kind {
        Kind::LikedSongs => app.store.liked_songs(),
        Kind::Other if item.uri.is_local_files() => app.store.local_songs(),
        _ => None,
    };
    second_line(item, filter, songs.or(item.count))
}

fn second_line(item: &Item, filter: Option<Filter>, songs: Option<u64>) -> String {
    let name = if shows_kind(item, filter, false) { kind(item) } else { "" };
    let details = match item.kind {
        Kind::LikedSongs | Kind::Other if songs.is_some() => count("{0} song", "{0} songs", songs.unwrap_or_default()),
        Kind::YourEpisodes => t("Saved episodes").to_owned(),
        Kind::Folder => count("{0} playlist", "{0} playlists", item.count.unwrap_or_default()),
        Kind::Artist => String::new(),
        _ => item.subtitle.to_string(),
    };
    if details.is_empty() {
        name.to_owned()
    } else if name.is_empty() {
        details
    } else {
        format!("{name} • {details}")
    }
}

fn pin(ui: &mut Ui, x: f32, y: f32) {
    ui.painter().icon(vec2(x + 8., y), 18., Icon::Pin, *GREEN);
}
fn metadata(ui: &mut Ui, v: &View, item: &Item, filter: Option<Filter>, mut line: Rect) {
    if item.pinned {
        pin(ui, line.min.x, line.center().y);
        line.min.x += 20.;
    }
    label(ui, v, line, &subtitle(v.app, item, filter), Text::Small, DARK.subdued);
}

/// The corners of the cover of an item, and of all that lies on it.
fn cover_corner(a: Rect, item: &Item) -> f32 {
    if matches!(item.uri.kind(), UriKind::Artist | UriKind::Author) {
        a.width() / 2.
    } else {
        theme::cover_radius(*radius::BASE, a)
    }
}

fn draw_cover(ui: &mut Ui, v: &mut View, a: Rect, item: &Item) {
    v.mark(ui, "entity-image", a);
    v.local.flight.cover(a, false);
    let corner = Corner::Circular(cover_corner(a, item));
    match item.kind {
        Kind::LikedSongs => {
            widgets::liked_cover(ui, a, corner);
        }
        Kind::YourEpisodes => {
            widgets::episodes_cover(ui, a, corner);
        }
        Kind::Other if route(item) == Some(Route::LocalFiles) => {
            ui.painter().fill(a, corner, theme::LOCAL_FILES);
            ui.painter().icon(a.center(), a.width() * 0.48, Icon::Folder, Color::WHITE);
        }
        _ => {
            let round = matches!(item.uri.kind(), UriKind::Artist | UriKind::Author);
            widgets::picture_tinted(
                ui,
                v,
                a,
                &item.images,
                item.color,
                item.uri.kind(),
                if round { widgets::Shape::Round } else { widgets::Shape::Square(*radius::BASE) },
            );
        }
    }
}

fn tooltip(ui: &mut Ui, v: &mut View, row: Rect, item: &Item, filter: Option<Filter>, playing: bool) {
    let sub = subtitle(v.app, item, filter);
    let width =
        (v.text(ui, name(item), Text::BodyBold).size.x.max(v.text(ui, &sub, Text::Small).size.x) + 44.).min(320.);
    let a = rect(row.max.x + 8., row.center().y - 30., width, 60.).clamp_inside(ui.ctx.screen.shrink(8.));
    let id = ui.make_id("library-tooltip");
    let layer = ui.ctx.layer(id, Order::Tooltip);
    let _page = crate::theme::enter(crate::theme::Region::Page);
    let ui = &mut Ui::new(ui.ctx, layer, id, a);
    ui.painter().fill(a, *radius::BASE, *theme::GROUP_BADGE);
    label(
        ui,
        v,
        rect(a.min.x + 8., a.min.y + 8., width - 32., 22.),
        name(item),
        Text::BodyBold,
        if playing { *GREEN } else { DARK.text },
    );
    if playing {
        ui.painter().icon(a.max - vec2(16., 40.), 16., Icon::VolumeHigh, *GREEN);
    }
    metadata(ui, v, item, filter, rect(a.min.x + 8., a.min.y + 31., width - 16., 20.));
    v.mark(ui, "library-tooltip", a);
}

#[test]
fn only_visible_rows_at_both_ends_of_a_large_library() {
    for layout in [Layout::Compact, Layout::List, Layout::SmallGrid, Layout::LargeGrid] {
        let m = Matrix::new(rect(8., 172., 420., 640.), 42., layout, false, false);
        assert_eq!(m.visible(0., 230), m.visible(0., 50000));
        let end = 50000_usize.div_ceil(m.columns) as f32 * m.height + 42. - 640.;
        assert_eq!(m.visible(end, 50000).end, 50000);
        assert!(m.visible(end, 50000).len() < 30);
    }
}

#[test]
fn metadata_uses_a_single_bullet_and_preserves_rtl_names() {
    let album = Item { kind: Kind::Album, subtitle: "ليلى".into(), ..Default::default() };
    assert_eq!(second_line(&album, None, album.count), "Album • ليلى");
}

/// The library of the server counts other songs than the page of Liked Songs shows.
#[test]
fn liked_songs_have_the_number_of_their_page() {
    use gravify_state::{Action, Answer, App, Event, Query};
    let mut app = App::new(1920, &Default::default());
    app.handle(Event::SignedIn, 0.);
    let liked = Item { kind: Kind::LikedSongs, count: Some(7), ..Default::default() };
    assert_eq!(subtitle(&app, &liked, None), "Playlist • 7 songs");
    app.act(Action::Want(Query::LikedSongs(0)), 1.);
    let page = gravify_model::Page { items: vec![Default::default(); 5], total: Some(5), ..Default::default() };
    app.handle(Event::Answer(Query::LikedSongs(0), Ok(Answer::Tracks(page))), 1.);
    assert_eq!(subtitle(&app, &liked, None), "Playlist • 5 songs");
    let list = Item { kind: Kind::Other, count: Some(7), ..Default::default() };
    assert!(subtitle(&app, &list, None).contains("7 songs"));
}

#[test]
fn a_chosen_filter_says_the_kind_of_its_items() {
    let list = Item { kind: Kind::Playlist, subtitle: "Mira".into(), ..Default::default() };
    assert_eq!(second_line(&list, None, list.count), "Playlist • Mira");
    assert_eq!(second_line(&list, Some(Filter::Playlists), list.count), "Mira");
    let folder = Item { kind: Kind::Folder, count: Some(2), ..Default::default() };
    assert_eq!(second_line(&folder, None, folder.count), "2 playlists");
    let episodes = Item { kind: Kind::YourEpisodes, count: Some(3), ..Default::default() };
    assert_eq!(second_line(&episodes, Some(Filter::Playlists), episodes.count), "Saved episodes");
}

#[test]
fn the_lists_everybody_has_follow_the_language_and_the_others_keep_their_names() {
    use crate::words::speak;
    let called = |uri: &str| {
        name(&Item { uri: gravify_model::Uri::parse(uri).unwrap(), name: "Liked Songs".into(), ..Default::default() })
            .to_owned()
    };
    speak(gravify_state::settings::Language::Turkish);
    let turkish = [
        called(gravify_model::uri::LIKED_SONGS_URI),
        called("spotify:collection:your-episodes"),
        called("spotify:collection:local-files"),
        called("spotify:playlist:0000000000000000000001"),
    ];
    speak(gravify_state::settings::Language::English);
    assert_eq!(turkish, ["Beğenilen Şarkılar", "Bölümlerin", "Yerel Dosyalar", "Liked Songs"]);
}

#[test]
fn library_album_release_types_follow_filter_and_compact_rules() {
    use gravify_model::ReleaseKind;
    let album = Item {
        kind: Kind::Album,
        subtitle: "Mira".into(),
        release_kind: Some(ReleaseKind::Album),
        ..Default::default()
    };
    let single = Item {
        kind: Kind::Album,
        subtitle: "Mira".into(),
        release_kind: Some(ReleaseKind::Single),
        ..Default::default()
    };
    let ep =
        Item { kind: Kind::Album, subtitle: "Mira".into(), release_kind: Some(ReleaseKind::Ep), ..Default::default() };
    let comp = Item {
        kind: Kind::Album,
        subtitle: "Mira".into(),
        release_kind: Some(ReleaseKind::Compilation),
        ..Default::default()
    };
    assert_eq!(second_line(&album, None, album.count), "Album • Mira");
    assert_eq!(second_line(&single, None, single.count), "Single • Mira");
    assert_eq!(second_line(&ep, None, ep.count), "EP • Mira");
    assert_eq!(second_line(&comp, None, comp.count), "Compilation • Mira");

    // Under Albums filter: regular Album hides "Album", while Single/EP/Compilation stay labeled in List/Grid/Tooltip.
    assert_eq!(second_line(&album, Some(Filter::Albums), album.count), "Mira");
    assert_eq!(second_line(&single, Some(Filter::Albums), single.count), "Single • Mira");
    assert_eq!(second_line(&ep, Some(Filter::Albums), ep.count), "EP • Mira");
    assert_eq!(second_line(&comp, Some(Filter::Albums), comp.count), "Compilation • Mira");

    // In Compact mode under Albums filter, all release types hide the type so the artist name shows instead.
    assert!(shows_kind(&single, None, true));
    assert!(!shows_kind(&single, Some(Filter::Albums), true));
    assert!(!shows_kind(&ep, Some(Filter::Albums), true));
    assert!(!shows_kind(&album, Some(Filter::Albums), true));
}
