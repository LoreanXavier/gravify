use super::*;
use crate::hover;
use crate::menus::Subject;
use rust_glass::paint::{Feather, Stance};
use rust_glass::widgets::scroll::{glide, glide_to};
use widgets::{popup::give_back, Entry, Open};

fn returned() -> Id {
    Id::new("library-returned")
}

/// Gives the focus back to the button of something that Escape has closed. It gets no ring and no tooltip for it.
pub(super) fn return_focus(ui: &mut Ui, id: Id) {
    ui.ctx.focus_with_keys(id);
    ui.ctx.set(returned(), Some(id));
}

fn was_given_back(ui: &mut Ui, id: Id) -> bool {
    ui.ctx.shows_focus(id) && ui.ctx.get::<Option<Id>>(returned()) == Some(id)
}

fn button(ui: &mut Ui, v: &mut View, name: &str, area: Rect) -> Response {
    let id = ui.make_id(name);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    v.mark(ui, name, area);
    ui.ctx.access_label(id, name);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    if ui.ctx.shows_focus(id) && !was_given_back(ui, id) {
        ui.painter().stroke(area, *radius::BASE, 2., DARK.text);
    }
    r
}

fn hint(ui: &mut Ui, v: &mut View, r: &Response, text: &str, delay: f64) {
    widgets::tooltip::offer_at(ui, r, text, delay, v.app.panels.left_state() == LeftState::Collapsed);
}

fn icon(ui: &mut Ui, v: &mut View, name: &'static str, area: Rect, glyph: Icon) -> Response {
    let r = button(ui, v, name, area);
    let quiet = was_given_back(ui, r.id);
    if r.hovered || quiet {
        ui.painter().fill(
            area,
            Corner::Circular(area.height() / 2.),
            if r.held { TINTED.press } else { RAISED.highlight },
        );
    }
    let size = if glyph == Icon::Library {
        24.
    } else if matches!(glyph, Icon::Expand | Icon::Collapse) {
        14.
    } else {
        16.
    };
    ui.painter().icon(area.center(), size, glyph, if r.hovered || quiet { DARK.text } else { DARK.subdued });
    if !quiet || r.hovered {
        hint(ui, v, &r, t(name), motion::LIBRARY_TIP);
    }
    r
}

// https://open.spotify.com/genre/0JQ5DAtOnAEpjOgUKwXyxj
// Use the same hub route as Charts and New Releases, independent of the Browse language.
const DISCOVER: &str = "0JQ5DAtOnAEpjOgUKwXyxj";

pub(super) fn discover(ui: &mut Ui, v: &mut View, area: Rect, rail: bool) {
    let active = matches!(&v.app.page().route, Route::Genre(id) if id.as_ref() == DISCOVER);
    let title = t("Discover");
    let r = button(ui, v, title, area);
    // Like the rows below it, also while its page is open. Green is for what plays.
    let ground = match (r.held, active) {
        (true, _) => TINTED.press,
        (_, true) if r.hovered => TINTED.press,
        (_, true) => TINTED.base,
        _ => RAISED.base,
    };
    if active || r.hovered {
        ui.painter().fill(area, *radius::CARD, ground);
    }
    if active && theme::grave().line {
        let line = Rect::from_min_size(vec2(area.min.x, area.center().y - OPEN_LINE.y / 2.), OPEN_LINE);
        ui.painter().fill(line, OPEN_LINE.x / 2., DARK.subdued);
    }
    let x = if rail { area.center().x } else { area.min.x + 32. };
    ui.painter().icon(vec2(x, area.center().y), 24., Icon::DiscoverCompass, *GREEN);
    if rail {
        hint(ui, v, &r, title, motion::LIBRARY_TIP);
    } else {
        // In line with the titles beside the covers.
        let text = rect(area.min.x + 68., area.min.y, area.width() - 76., area.height());
        label(ui, v, text, title, Text::BodyBold, DARK.text);
    }
    if r.clicked && !active {
        v.act(Action::Go(Route::Genre(DISCOVER.into()).into()));
    }
}

fn menu_item(name: &'static str, icon: Icon, action: Action) -> Entry {
    Entry::Item { label: t(name).into(), icon: Some(icon), enabled: true, action }
}

impl Sidebar {
    pub(super) fn background_menu(&self, ui: &Ui, v: &mut View, at: Vec2) {
        let folder = self.folder();
        let mut entries =
            vec![menu_item("Create playlist", Icon::Music, Action::Do(drag::create(folder.clone(), Arc::from([]))))];
        entries.push(menu_item(
            "Create folder",
            Icon::Folder,
            Action::Do(Change::CreateFolder { name: t("New folder").into(), folder, items: Arc::from([]) }),
        ));
        v.local.menu = Some(Open { at, entries, since: ui.ctx.time });
    }

    /// How far the arrow that leads out of a folder moves the rest of the narrow sidebar down.
    pub(super) fn rail_back(&self) -> f32 {
        if self.folders.is_empty() {
            0.
        } else {
            40.
        }
    }

    fn back_button(&mut self, ui: &mut Ui, v: &mut View, area: Rect, folder: &Uri) {
        let r = icon(ui, v, "Back", area, Icon::ChevronLeft);
        self.drop_back(ui, v, area, folder);
        if r.clicked || self.linger(ui, r.id, area) {
            self.back();
            ui.ctx.request_repaint();
        }
    }

    pub(super) fn header(&mut self, ui: &mut Ui, v: &mut View, a: Rect, rail: bool, full: bool, empty: bool) {
        let x = a.min.x;
        let y = a.min.y;
        let right = a.max.x - 16.;
        let pill = !rail && create_label(a.width());
        let end = if empty && !full { right } else { right - 43. };
        let create = if rail {
            rect(x + 18.5, y + 64. + self.rail_back(), 35., 35.)
        } else if pill {
            rect(end - 100., y + 16., 100., 36.)
        } else {
            rect(end - 35., y + 16., 35., 35.)
        };
        if (!empty || full) && !rail {
            let name = if full { "Minimize Your Library" } else { "Expand Your Library" };
            if icon(
                ui,
                v,
                name,
                rect(right - 35., y + 16., 35., if pill { 36. } else { 35. }),
                if full { Icon::Collapse } else { Icon::Expand },
            )
            .clicked
            {
                v.act(Action::LibraryFullscreen(!full));
            }
        }
        let r = button(ui, v, "Create", create);
        let over = ui.ctx.dragged_id().is_some() && ui.pointer_in(create);
        ui.painter().fill(
            create,
            Corner::Circular(18.),
            if self.creating.is_some() && !over {
                RAISED.base
            } else if over || r.hovered {
                RAISED.highlight
            } else if r.held {
                RAISED.press
            } else {
                RAISED.base
            },
        );
        let center = if pill { vec2(create.min.x + 24., create.center().y) } else { create.center() };
        // Open, the plus stands on its tip as a cross.
        let turn = motion::fade(
            ui.ctx,
            r.id.with("turn"),
            self.creating.is_some(),
            motion::CREATE_MS,
            motion::Curve::EASE_OUT,
        );
        let (sin, cos) = (turn * std::f32::consts::FRAC_PI_4).sin_cos();
        let ink = DARK.subdued.lerp(DARK.text, if r.hovered { 1. } else { turn });
        for arm in [vec2(cos, sin) * 6.125, vec2(-sin, cos) * 6.125] {
            ui.painter().line(center - arm, center + arm, 1.3125, ink);
        }
        if pill {
            label(ui, v, rect(create.min.x + 40., create.min.y, 60., 36.), t("Create"), Text::SmallBold, DARK.text);
        } else if self.creating.is_none() {
            hint(ui, v, &r, t("Create"), motion::LIBRARY_TIP);
        }
        if r.clicked {
            // Only the keyboard chooses an entry at once.
            let first = if ui.ctx.shows_focus(r.id) { 0 } else { usize::MAX };
            self.creating = if self.creating.is_some() { None } else { Some(first) };
            self.picker = None;
            ui.ctx.set_focus(None);
            ui.ctx.input.take_key(Key::Enter);
        }
        if let Some(cursor) = self.creating {
            self.create_menu(ui, v, (r.id, create), cursor);
        }
        self.drop_create(ui, v, create);
        if rail {
            if icon(ui, v, "Open Your Library", rect(x + 16., y + 16., 40., 40.), Icon::Library).clicked {
                v.act(Action::SetLeft(LeftState::Default));
            }
            if let Some((folder, _)) = self.folders.last().cloned() {
                self.back_button(ui, v, rail_arrow(a), &folder);
            }
            return;
        }
        let mut left = x + 20.;
        if let Some((folder, name)) = self.folders.last().cloned() {
            let back = rect(x + 12., y + 18., 32., 32.);
            self.back_button(ui, v, back, &folder);
            let more = rect(create.min.x - 36., back.min.y, 32., 32.);
            let title = rect(back.max.x, back.min.y, more.min.x - back.max.x, 32.);
            let r = button(ui, v, "Rename Folder", title);
            label(ui, v, title, &name, Text::BodyBold, DARK.text);
            if r.clicked {
                v.act(Action::ShowDialog(Some(Dialog::Rename { folder: folder.clone(), name: name.clone() })));
            }
            hint(ui, v, &r, &name, motion::FOLDER_TIP);
            if r.secondary_clicked || icon(ui, v, "More", more, Icon::More).clicked {
                let item = Item { uri: folder, name, kind: Kind::Folder, ..Default::default() };
                v.open_menu(ui, Subject::library(&item));
            }
        } else {
            if !full {
                let area = rect(left - 8., y + 16., (create.min.x - left).min(132.), 36.);
                let r = button(ui, v, "Collapse Your Library", area);
                let show = ui.pointer_in(a) || self.focused;
                let progress = motion::fade(ui.ctx, r.id, show, motion::LIBRARY_SLIDE_MS, motion::Curve::PRODUCTIVE);
                if progress > 0. {
                    ui.painter().icon(
                        vec2(left - 20. + 24. * progress, area.center().y),
                        16.,
                        Icon::PanelClose,
                        DARK.subdued.alpha(progress),
                    );
                    left += 24. * progress;
                }
                hint(ui, v, &r, t("Collapse Your Library"), motion::LIBRARY_TIP);
                if r.clicked {
                    v.act(Action::SetLeft(LeftState::Collapsed));
                }
            }
            let title = rect(left, y + 23., create.min.x - left - 4., 22.);
            v.mark(ui, "Your Library", title);
            // Next to the arrow a longer name has just enough room.
            let title = rect(title.min.x, title.min.y, title.width() + 4., 22.);
            label(ui, v, title, t("Your Library"), Text::BodyBold, DARK.text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        a: Rect,
        pane: Rect,
        key: &LibraryView,
        filters: Vec<Filter>,
        full: bool,
    ) {
        let y = if full { a.min.y + 70. } else { pane.min.y + 2. - self.top };
        let right = a.max.x - 24.;
        let sort = sort_label(key.order);
        let compact_sort = self.searching && !full && !create_label(a.width());
        let width = if compact_sort { 16. } else { (v.text(ui, sort, Text::Small).size.x + 24.).max(75.) };
        let trigger = rect(right - width, y, width, 32.);
        let always = full && a.width() >= 800.;
        self.always = always;
        let progress = motion::fade(
            ui.ctx,
            ui.make_id("search-width"),
            always || self.searching,
            motion::LIBRARY_SEARCH_MS,
            motion::LIBRARY_SEARCH,
        );
        let field_width = if always { 188. } else { 32. + 156. * progress };
        let start = if full { trigger.min.x - field_width - 16. } else { a.min.x + 16. };
        let chips = rect(
            a.min.x + 8.,
            a.min.y + if full { 61. } else { header_height(a.width()) },
            if full { (start - a.min.x - 16.).min(410.) } else { a.width() - 16. },
            FILTER_ROW,
        );
        if filters.is_empty() {
            self.chips_left = 0.;
            self.chips_max = 0.;
        } else {
            self.chips(ui, v, chips, key, filters);
        }
        let clip = ui.clip;
        if !full {
            ui.clip = clip.intersect(pane);
        }
        let area = rect(start, y, field_width.min(trigger.min.x - start - 8.), 32.);
        let r = button(ui, v, "sort-and-view-picker", trigger);
        let ink = if r.hovered { DARK.text } else { DARK.subdued };
        if !compact_sort {
            label(ui, v, trigger, sort, Text::Small, ink);
        }
        ui.painter().icon(vec2(right - 8., y + 16.), 16., view_icon(v.app.panels.library.layout), ink);
        if self.searching || always {
            let placeholder = key
                .filters
                .first()
                .map_or(t("Search in Your Library").to_owned(), |f| put("Search in {0}", filter_label(*f)));
            let field = widgets::field(ui, v, "filter", area, &mut self.search, &placeholder, widgets::Field::Library);
            self.search_id = Some(field.id);
            v.mark(ui, "library-search", area);
            if self.focus_search {
                ui.ctx.set_focus(Some(field.id));
                self.focus_search = false;
            }
            if field.focused {
                self.searching = true;
            } else if self.search.is_empty()
                && !ui.ctx.has_focus(field.id)
                && (self.typing || ui.ctx.input.pressed && !ui.pointer_in(area))
            {
                self.searching = false;
            }
            self.typing = field.focused;
        } else {
            let search = icon(ui, v, "Search in Your Library", area, Icon::Search);
            v.mark(ui, "expand-button", area);
            if search.clicked {
                self.searching = true;
                self.focus_search = true;
            }
        }
        if self.picker.is_none() && (r.clicked || r.focused && ui.ctx.input.take_key(Key::Down)) {
            ui.ctx.set_focus(None);
            ui.ctx.input.take_key(Key::Enter);
            self.picker = Some(0);
        } else if r.clicked {
            self.picker = None;
        }
        if let Some(cursor) = self.picker {
            self.picker(ui, v, (r.id, trigger), key, cursor);
        }
        ui.clip = clip;
    }

    fn chips(&mut self, ui: &mut Ui, v: &mut View, area: Rect, key: &LibraryView, mut chips: Vec<Filter>) {
        use Filter::*;
        let clip = ui.clip;
        ui.clip = clip.intersect(area);
        v.mark(ui, "carousel-scroller", area);
        let id = ui.make_id("chips");
        let input = &ui.ctx.input;
        let dragged = area.contains(input.press_origin)
            && (input.pointer.unwrap_or_default().x - input.press_origin.x).abs() > 5.;
        if dragged && input.down {
            self.chips_left -= input.delta.x;
        }
        glide(ui, id, area, [true, true], &mut self.chips_left, self.chips_max);
        let mut x = area.min.x + 8. - self.chips_left;
        let y = area.min.y + 8.;
        if !key.filters.is_empty() {
            let clear = rect(x, y, 32., 32.);
            ui.painter().fill(clear, Corner::Circular(16.), TINTED.base);
            let r = icon(ui, v, "Clear filters", clear, Icon::Close);
            if r.clicked || self.linger(ui, r.id, clear) {
                self.filter(v, vec![]);
                if r.focused {
                    ui.ctx.focus_with_keys(ui.make_id(Playlists));
                }
            }
            x += 40.;
            if chips == [Playlists] {
                chips.extend([ByYou, BySpotify]);
            }
        }
        // Behind a clear panel lies a picture, so there the chips themselves fade out and not the ground over them.
        let clear = crate::theme::clear() > 0.;
        let mask = ui.mask;
        if clear {
            let side = |more: bool| if more { 90. } else { 0. };
            let feather = Feather {
                left: side(self.chips_left > 0.),
                right: side(self.chips_left + 1. < self.chips_max),
                ..Default::default()
            };
            ui.mask = ui.painter().add_mask(area, 0., false, feather);
        }
        for (i, f) in chips.into_iter().enumerate() {
            let on = i < key.filters.len();
            let text = filter_label(f);
            let r = widgets::chip(ui, v, f, vec2(x, y), text, on);
            v.mark(ui, text, r.rect);
            x = r.rect.max.x + 8.;
            if (r.clicked && !dragged) || self.linger(ui, r.id, r.rect.intersect(area)) {
                let mut filters = key.filters.clone();
                if on {
                    filters.truncate(i);
                } else {
                    filters.push(f);
                }
                self.filter(v, filters);
            }
        }
        ui.mask = mask;
        let max = (x + self.chips_left - 8. - area.max.x).max(0.);
        self.chips_max = max;
        self.chips_left = self.chips_left.min(max);
        for (show, x, by, icon_name, name) in [
            (self.chips_left > 0., area.min.x, -1., Icon::ChevronLeft, "Previous"),
            (self.chips_left + 1. < max, area.max.x - 32., 1., Icon::ChevronRight, "Next"),
        ] {
            if show {
                // The chips fade out below it.
                let start = if by > 0. { area.max.x - 120. } else { area.min.x };
                let ends = [DARK.base.alpha(0.), DARK.base];
                let [from, to] = if by > 0. { ends } else { [ends[1], ends[0]] };
                if !clear {
                    ui.painter().gradient(rect(start, area.min.y, 120., area.height()), 0., from, to, vec2(1., 0.));
                }
                let a = rect(x, y, 32., 32.);
                ui.painter().fill(a, Corner::Circular(16.), RAISED.base);
                if icon(ui, v, name, a, icon_name).clicked {
                    glide_to(ui.ctx, id, self.chips_left + area.width() * by);
                }
            }
        }
        ui.clip = clip;
    }

    fn picker(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        (opener, trigger): (Id, Rect),
        key: &LibraryView,
        mut cursor: usize,
    ) {
        let mut sorts = vec![Sort::Recents, Sort::RecentlyAdded, Sort::Alphabetical, Sort::Creator];
        if key.filters.first() == Some(&Filter::Playlists) {
            sorts.push(Sort::Custom);
        }
        let h = 139. + 32. * sorts.len() as f32;
        let a = rect(trigger.max.x - 216., trigger.max.y + 8., 216., h).clamp_inside(ui.ctx.screen.shrink(8.));
        let input = &mut ui.ctx.input;
        let escape = input.take_key(Key::Escape);
        if escape
            || ((input.pressed || input.secondary_clicked)
                && input.pointer.is_some_and(|p| !a.contains(p) && !trigger.contains(p)))
        {
            self.picker = None;
            give_back(ui.ctx, Some(opener), escape);
            if escape {
                ui.ctx.set(returned(), Some(opener));
            }
            ui.ctx.request_repaint();
            return;
        }
        if input.take_key(Key::Down) || input.take_key(Key::Right) {
            cursor = (cursor + 1) % (sorts.len() + 4);
        }
        if input.take_key(Key::Up) || input.take_key(Key::Left) {
            cursor = (cursor + sorts.len() + 3) % (sorts.len() + 4);
        }
        let enter = input.take_key(Key::Enter);
        let id = ui.make_id("picker");
        let ui = &mut widgets::popup::rounded_popover(ui.ctx, id, a, ELEVATED.base, *radius::PANEL);
        v.mark(ui, "sort-and-view-menu", a);
        let x = a.min.x + 8.;
        let y = a.min.y + 8.;
        label(ui, v, rect(x + 8., y, 184., 33.), t("Sort by"), Text::MarginalBold, DARK.subdued);
        for (i, sort) in sorts.iter().copied().enumerate() {
            let row = rect(x, y + 33. + 32. * i as f32, 200., 32.);
            let r = button(ui, v, sort_label(sort), row);
            if r.hovered && ui.ctx.input.delta != Vec2::ZERO {
                cursor = i;
            }
            let rows = ui.make_id("sorts");
            hover::row(ui, rows, row, i == cursor, *radius::BASE, ELEVATED.highlight);
            let active = sort == key.order;
            label(
                ui,
                v,
                row.shrink2(vec2(12., 0.)),
                sort_label(sort),
                Text::Small,
                if active { *GREEN } else { DARK.text },
            );
            if active {
                let (sign, name) = match (sort, key.reversed) {
                    (Sort::Custom, _) => (Icon::Check, "order-check"),
                    (_, true) => (Icon::Descending, "order-down"),
                    _ => (Icon::Ascending, "order-up"),
                };
                let center = vec2(row.max.x - 20., row.center().y);
                ui.painter().icon(center, 16., sign, *GREEN);
                v.mark(ui, name, Rect::from_center_size(center, Vec2::splat(16.)));
            }
            if r.clicked || (enter && i == cursor) {
                v.act(Action::Library(Choice::Sort(key.filters.first().copied(), sort)));
            }
        }
        let bottom = a.max.y - 48.;
        ui.painter().fill(rect(x + 8., bottom - 42., 184., 1.), 0., TINTED.base);
        label(ui, v, rect(x + 8., bottom - 33., 184., 33.), t("View as"), Text::MarginalBold, DARK.subdued);
        let views = [
            (Layout::Compact, "Compact list"),
            (Layout::List, "List"),
            (Layout::SmallGrid, "Compact grid"),
            (Layout::LargeGrid, "Grid"),
        ];
        let selected = views.iter().position(|(l, _)| *l == v.app.panels.library.layout).unwrap_or_default();
        let slide =
            motion::transition(ui.ctx, id, selected as f32, motion::LIBRARY_SLIDE_MS, motion::Curve::PRODUCTIVE);
        ui.painter().fill(rect(x + 4. + slide * 48., bottom + 4., 48., 32.), *radius::CARD, TINTED.base);
        for (i, (layout, title)) in views.into_iter().enumerate() {
            let cell = rect(x + 4. + 48. * i as f32, bottom + 4., 48., 32.);
            let r = button(ui, v, title, cell);
            if r.hovered && ui.ctx.input.delta != Vec2::ZERO {
                cursor = sorts.len() + i;
            }
            let focus = cursor == sorts.len() + i;
            ui.painter().icon(
                cell.center(),
                16.,
                view_icon(layout),
                if selected == i {
                    *GREEN
                } else if focus {
                    DARK.text
                } else {
                    DARK.subdued
                },
            );
            v.tip(ui, &r, t(title));
            if r.clicked || enter && focus {
                v.act(Action::Library(Choice::Layout(layout)));
                self.top = 0.;
            }
        }
        self.picker = Some(cursor);
    }
}

/// Where the arrow that leads out of a folder stands in the narrow sidebar.
pub(super) fn rail_arrow(sidebar: Rect) -> Rect {
    rect(sidebar.min.x + 20., sidebar.min.y + 64., 32., 32.)
}

/// Layout and rendering must agree on whether there is a filter row.
/// Keep selected filters even if the current response does not list them.
pub(super) fn visible_filters(key: &LibraryView, available: &[Arc<str>]) -> Vec<Filter> {
    use Filter::*;
    if !key.filters.is_empty() {
        return key.filters.clone();
    }
    [Playlists, PodcastsAndShows, Albums, Artists, Audiobooks, Events]
        .into_iter()
        .filter(|f| {
            available.is_empty()
                || available.iter().any(|a| a.as_ref() == f.as_api_str() || a.as_ref() == filter_label(*f))
        })
        .collect()
}

fn filter_label(f: Filter) -> &'static str {
    t(if f == Filter::PodcastsAndShows { "Podcasts" } else { f.as_api_str() })
}
fn sort_label(s: Sort) -> &'static str {
    t(match s {
        Sort::RecentlyAdded => "Recently added",
        Sort::Custom => "Custom order",
        _ => s.as_api_str(),
    })
}
fn view_icon(layout: Layout) -> Icon {
    match layout {
        Layout::Compact => Icon::Compact,
        Layout::List => Icon::List,
        Layout::SmallGrid => Icon::GridSmall,
        Layout::LargeGrid => Icon::Grid,
    }
}

impl Sidebar {
    fn create_menu(&mut self, ui: &mut Ui, v: &mut View, (opener, trigger): (Id, Rect), mut cursor: usize) {
        let entries = [
            ("global-create-playlist", "Playlist", "Create a playlist with songs or episodes", Icon::NewPlaylist),
            ("global-create-mixed-playlist", "Mixed Playlist", "Mix songs with smooth transitions", Icon::Adjust),
            ("global-create-folder", "Folder", "Organize your playlists", Icon::Folder),
            ("global-create-jam", "Jam", "Listen together from anywhere", Icon::Jam),
        ];
        // The entries keep their number, which says what they do.
        let mixed = v.local.can_create_mixed_playlist;
        let jam = v.app.jam.session.is_some() || v.app.jam.can_start(v.app.online);
        let entries: Vec<_> =
            entries.into_iter().enumerate().filter(|(i, _)| (mixed || *i != 1) && (jam || *i != 3)).collect();
        let count = entries.len();
        // An entry whose explanation takes two lines is higher.
        let subtitles: Vec<_> = entries.iter().map(|e| v.wrapped(ui, t(e.1 .2), Text::Small, 262., 2)).collect();
        let high = |index: usize| if subtitles[index].size.y > 24. { 80. } else { 64. };
        let rows: f32 = (0..count).map(high).sum();
        // Beyond the last entry none is chosen.
        cursor = cursor.min(count);
        let area = rect(trigger.min.x, trigger.max.y + 8., 350., 25. + rows).clamp_inside(ui.ctx.screen.shrink(8.));
        let input = &mut ui.ctx.input;
        let escape = input.take_key(Key::Escape);
        if escape
            || (input.pressed || input.secondary_clicked)
                && input.pointer.is_some_and(|p| !area.contains(p) && !trigger.contains(p))
        {
            self.creating = None;
            give_back(ui.ctx, Some(opener), escape);
            ui.ctx.request_repaint();
            return;
        }
        if input.take_key(Key::Up) {
            cursor = if cursor == count { count - 1 } else { (cursor + count - 1) % count };
        }
        if input.take_key(Key::Down) {
            cursor = if cursor == count { 0 } else { (cursor + 1) % count };
        }
        let enter = input.take_key(Key::Enter);
        let id = ui.make_id("create-menu");
        let layer = ui.ctx.layer(id, Order::Popup);
        let _page = crate::theme::enter(crate::theme::Region::Page);
        let ui = &mut Ui::new(ui.ctx, layer, id, area);
        let corner = Corner::Circular(*radius::PANEL);
        ui.painter().shadow(area.translate(vec2(0., 16.)), corner, 24., *theme::SHADOW);
        ui.painter().shadow(area.translate(vec2(0., 6.)), corner, 8., *theme::MENU_SHADOW);
        ui.painter().fill(area, corner, *theme::CREATE_MENU);
        ui.interact(ui.make_id("surface"), area, Sense::Hover);
        v.mark(ui, "context-menu", area);
        let mut y = area.min.y + 4.;
        for (index, (i, (mark, title, _, glyph))) in entries.into_iter().enumerate() {
            if i == 2 {
                ui.painter().fill(rect(area.min.x + 12., y + 8., 326., 1.), 0., *theme::CREATE_TINT);
                y += 17.;
            }
            let row = rect(area.min.x + 4., y, 342., high(index));
            y = row.max.y;
            let r = button(ui, v, mark, row);
            ui.ctx.access_label(r.id, t(title));
            v.mark(ui, format!("menu-item: {title}"), row);
            if r.hovered && ui.ctx.input.delta != Vec2::ZERO {
                cursor = index;
            }
            if index == cursor {
                ui.painter().fill(row, *radius::CARD, if r.held { ELEVATED.press } else { *theme::CREATE_TINT });
            }
            let center = vec2(row.min.x + 32., row.center().y);
            ui.painter().fill(Rect::from_center_size(center, Vec2::splat(48.)), 24., *theme::CREATE_TINT);
            let lit = motion::fade(ui.ctx, r.id.with("lit"), r.hovered, motion::CREATE_MS, motion::Curve::EASE_IN_OUT);
            let stance = Stance {
                around: center,
                stretch: Vec2::splat(1. + 0.05 * lit),
                turn: 5_f32.to_radians() * lit,
                shift: Vec2::ZERO,
            };
            ui.painter().posed(center, 24., stance, glyph, DARK.text.lerp(*GREEN, lit));
            let x = row.min.x + 68.;
            let top = row.min.y + if row.height() > 64. { 8. } else { 10. };
            label(ui, v, rect(x, top, 260., 22.), t(title), Text::BodyBold, DARK.text);
            if i == 1 {
                let tag = rect(x + 111., top + 3., 34., 16.);
                ui.painter().fill(tag, *radius::BASE, *GREEN);
                let text = v.text(ui, t("Beta"), Text::MarginalBold);
                ui.painter().text_centered(tag, &text, theme::ACCENT.text, 1.);
                v.mark(ui, "menu-badge: Beta", tag);
            }
            ui.painter().text(vec2(x, top + 24.), &subtitles[index], DARK.subdued);
            if r.clicked || enter && cursor == index {
                let folder = self.folder();
                v.act(match i {
                    0 => Action::Do(drag::create(folder, Arc::from([]))),
                    1 => Action::Do(Change::CreateMixedPlaylist { name: crate::menus::new_name(v.app), folder }),
                    2 => {
                        Action::Do(Change::CreateFolder { name: t("New Folder").into(), folder, items: Arc::from([]) })
                    }
                    _ if v.app.jam.session.is_some() => Action::Jam(gravify_state::jam::Intent::Show),
                    _ => Action::Jam(gravify_state::jam::Intent::Start(None)),
                });
                self.creating = None;
                return;
            }
        }
        self.creating = Some(cursor);
    }
}

/// The server and gravify write some of them differently.
#[test]
fn every_order_has_a_name_that_is_translated() {
    for sort in [Sort::Recents, Sort::RecentlyAdded, Sort::Alphabetical, Sort::Creator, Sort::Custom] {
        assert!(crate::words::ours(sort_label(sort)), "{}", sort_label(sort));
    }
}

#[test]
fn visible_filters_keep_active_choices_and_match_localised_names() {
    use crate::words::speak;
    use gravify_state::settings::Language;
    let mut key = LibraryView::default();
    let hidden = [Arc::<str>::from(Filter::Downloaded.as_api_str())];
    assert!(visible_filters(&key, &hidden).is_empty());
    assert!(visible_filters(&key, &[]).contains(&Filter::Playlists));
    speak(Language::Danish);
    let shown = visible_filters(&key, &[filter_label(Filter::Playlists).into(), Filter::Albums.as_api_str().into()]);
    speak(Language::English);
    assert_eq!(shown, [Filter::Playlists, Filter::Albums]);
    key.filters.push(Filter::Playlists);
    assert_eq!(visible_filters(&key, &hidden), [Filter::Playlists]);
}
