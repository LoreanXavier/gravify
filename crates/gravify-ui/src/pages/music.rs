//! Controls shared by the music detail pages.
use crate::job::Job;
use crate::menus::{drag, Subject};
use crate::theme::{Text, DARK};
use crate::view::View;
use crate::widgets::{self, Entry, Open, Shape};
use crate::words::{clock, count, put, t};
use crate::Icon;
use gravify_model::{ImageSet, Uri, UriKind};
use gravify_state::music::{Order as RowOrder, Setting};
use gravify_state::{Action, Change, Command, Failure, Message, Query, Shuffle};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::sync::Arc;

/// The songs under a playlist that could be added to it.
#[derive(Default)]
pub(crate) struct Offered {
    pub songs: Arc<[Uri]>,
    /// The page has one selection for its own list. These rows have another one.
    pub selection: Option<(Uri, crate::selection::Selection)>,
    /// The button of this one was pressed.
    pub taken: Option<Uri>,
}

/// Asks for the rows of a selection that were only passed: whoever drags or removes it means all of them. Comes after
/// the list, so that the rows in view go first. `shown` counts the rows that are shown before a place in `rows`.
pub(super) fn want_selected<T>(
    v: &mut View,
    context: &Uri,
    rows: &gravify_state::Rows<T>,
    query: &Query,
    shown: impl Fn(usize) -> usize,
) {
    let Some((_, selection)) = v.local.selection.as_mut().filter(|(of, _)| of == context) else { return };
    let pages = selected_pages(selection, rows, shown);
    // In the first frame that is an old answer: the click has asked again.
    if selection.waits().is_some() && !v.local.music.menu.fresh && pages.iter().any(|p| rows.has_failed(p.start)) {
        selection.wait_at(None);
        v.act(Action::RowNotice { message: Message::Failed(Failure::Other), undo: None });
    }
    for page in pages {
        v.act(Action::WantRows(query.clone(), page));
    }
}

/// By page, because this runs in every frame and a selection can be as long as the list. No more than can be on their
/// way: the others follow with the answers.
fn selected_pages<T>(
    selection: &crate::selection::Selection,
    rows: &gravify_state::Rows<T>,
    shown: impl Fn(usize) -> usize,
) -> Vec<std::ops::Range<usize>> {
    // Nobody knows yet which rows of an absent page are withheld, so all of them have a place in the list.
    let selected = |page: &std::ops::Range<usize>| {
        let first = shown(page.start);
        selection.any_in(first..first + page.len())
    };
    rows.absent().filter(selected).take(gravify_state::ON_THE_WAY).collect()
}

/// The menu of a selection that waits, see [`crate::selection::Selection::waits`].
#[derive(Default)]
pub(crate) struct WaitingMenu {
    pub since: f64,
    /// It was asked for in this frame.
    pub fresh: bool,
    /// Every selected row before this one was there when somebody looked last.
    pub checked: usize,
}

#[derive(Default)]
pub(crate) struct Local {
    pub menu: WaitingMenu,
    /// This press was a drag of songs that are not all there. It carries nothing, also when they come.
    pub drag_refused: bool,
    pub filter: String,
    pub episodes: super::your_episodes::Local,
    /// Where the choice of columns is open, and what opened it.
    pub column_menu: Option<(Vec2, Option<Id>)>,
    /// Where the Key notation popup menu is open, and what opened it.
    pub key_menu: Option<(Vec2, Option<Id>)>,
    /// Active waveform hover `(id, started_at)` for the 1000 ms delayed timestamp tooltip.
    pub waveform_hover: Option<(Id, f64)>,
    /// Currently open transition pair `(playlist, row_a_uid, row_b_uid)` in Edit Transition panel.
    pub edit_transition: Option<(Uri, Arc<str>, Arc<str>)>,
    pub column_widths: [f32; 10],
    pub cell: usize,
    /// The row that gets the focus, and whether a key brought it there. Only then it has a ring.
    pub focus_next: Option<(usize, bool)>,
    pub last_hit: Option<(Id, f64)>,
    pub tag: Option<Arc<gravify_state::music::Tag>>,
    pub searching: bool,
    pub finding: bool,
    pub find: String,
    pub refresh: u32,
    pub skip: Arc<[Uri]>,
    pub buffered: Vec<gravify_model::Track>,
    pub offered: Offered,
    pub last_paste: Option<f64>,
    /// Everything is to be selected as soon as it is there.
    pub all: bool,
    /// When a row came for that, and which rows were there then.
    pub all_since: (f64, u64),
    pub count: usize,
    pub order: Option<Arc<RowOrder>>,
    pub gaps: gravify_state::music::Gaps,
    /// The rows that are on screen: a `Held` of the page of a playlist.
    pub held: Option<Arc<dyn std::any::Any + Send + Sync>>,
    pub sorting: Option<Job<(RowOrder, Option<super::playlist::Moves>)>>,
    pub moves: Option<super::playlist::Moves>,
    /// What was on screen before. To free 50,000 songs takes longer than a frame has.
    pub leaving: Option<Box<dyn std::any::Any + Send + Sync>>,
    pub focus: Option<usize>,
    pub jumped: bool,
    /// When it jumped to the song in the address.
    pub jumped_at: f64,
    /// Where the page stood after that. Anywhere else means that somebody has scrolled since.
    pub landed: Option<f32>,
    /// The room between two rows in the last frame.
    pub gap: Option<f32>,
    pub checked: usize,
    pub find_focus: bool,
    /// A row of the track list has the focus.
    pub row_focused: bool,
    pub discs: gravify_state::music::Discs,
    pub expanded: bool,
    pub badges: bool,
    pub bucket: gravify_state::DiscographyFilter,
    pub releases: Option<Arc<gravify_state::music::Releases>>,
    pub loading_releases: Option<Job<gravify_state::music::Releases>>,
}

impl Local {
    pub fn finish_jobs(&mut self) {
        if let Some(job) = &mut self.sorting {
            job.finish();
        }
        if let Some(job) = &mut self.loading_releases {
            job.finish();
        }
    }
}

pub fn side(width: f32) -> f32 {
    crate::theme::space::content(width)
}

/// Height of the header. The bar gets its content where this much is scrolled away.
pub fn top(ui: &Ui) -> f32 {
    widgets::header_size(ui.available_width(), ui.ctx.screen.height()).1
}

pub fn creator(ui: &mut Ui, v: &mut View, at: Vec2, images: &ImageSet, kind: UriKind) -> Vec2 {
    let size = widgets::metadata_size(ui.available_width());
    let place = Rect::from_min_size(vec2(at.x.round(), at.y.round()), Vec2::splat(size));
    widgets::picture(ui, v, place, images, kind, Shape::Round);
    v.mark(ui, "creator-image", place);
    place.min + vec2(size + 4., (size - 20.) / 2.)
}

/// Space on either side of the dot between two facts.
const DOT_GAP: f32 = 4.;

#[derive(Clone, Copy, PartialEq)]
pub enum Lead {
    Dot,
    Comma,
}

/// What stands behind the name in a page header: saves, songs, length. A fact after a dot moves to the next line with
/// the commas behind it when the line is full.
pub struct Facts {
    pub list: Vec<(Lead, String)>,
    pub color: Color,
    /// The dot stays at the end of the first line. Elsewhere it is dropped.
    pub keep_dot: bool,
}

impl Facts {
    /// Whether they need a second line behind `used` pixels of names.
    pub fn wrap(&self, ui: &mut Ui, v: &View, used: f32, room: f32) -> bool {
        self.lay(ui, v, used, room, |_, _, _, _| {})
    }

    pub fn draw(&self, ui: &mut Ui, v: &View, start: Vec2, used: f32, room: f32) {
        let color = self.color;
        self.lay(ui, v, used, room, |ui, v, at, text| {
            let text = v.fit(ui, text, Text::Small, room - at.x);
            ui.painter().text(start + at, &text, color);
        });
    }

    fn lay(
        &self,
        ui: &mut Ui,
        v: &View,
        used: f32,
        room: f32,
        mut put: impl FnMut(&mut Ui, &View, Vec2, &str),
    ) -> bool {
        let mut at = vec2(used, 0.);
        let mut wrapped = false;
        for (n, (lead, text)) in self.list.iter().enumerate() {
            let width = |ui: &mut Ui, text: &str| v.text(ui, text, Text::Small).size.x;
            if *lead == Lead::Comma {
                put(ui, v, at, ", ");
                at.x += width(ui, ", ");
            } else if at.x > 0. {
                let dot = width(ui, "•") + 2. * DOT_GAP;
                let mut needed = width(ui, text);
                for (_, more) in self.list[n + 1..].iter().take_while(|(lead, _)| *lead == Lead::Comma) {
                    needed += width(ui, ", ") + width(ui, more);
                }
                // The last pixel of a line belongs to rounding.
                let full = !wrapped && at.x + dot + needed > room + 1.;
                if !full || self.keep_dot {
                    put(ui, v, at + vec2(DOT_GAP, 0.), "•");
                }
                at.x += dot;
                if full {
                    at = vec2(0., Text::Small.style(v.narrow).line_height.unwrap_or(20.));
                    wrapped = true;
                }
            }
            put(ui, v, at, text);
            at.x += width(ui, text);
        }
        wrapped
    }
}

/// Room for the line beside the cover of a header.
pub fn beside_cover(ui: &Ui) -> f32 {
    let width = ui.available_width();
    width - 3. * side(width) - widgets::header_size(width, ui.ctx.screen.height()).0
}

/// The songs and the length of an album or a list.
pub fn songs(list: &mut Vec<(Lead, String)>, songs: u64, duration_ms: u64) {
    list.push((Lead::Dot, count("{0} song", "{0} songs", songs)));
    if duration_ms > 0 {
        list.push((Lead::Comma, super::album::duration(duration_ms)));
    }
}

pub fn play(v: &View, uri: &Uri) -> (bool, Action) {
    if v.app.player.context.as_ref().is_some_and(|c| c.uri == *uri) {
        return (v.app.player.is_playing.get(), Action::TogglePlay);
    }
    (false, Action::Player(Command::PlayContext { uri: uri.clone(), start: None, shuffle: None }))
}

pub fn saved(v: &mut View, uri: &Uri, known: Option<bool>) -> bool {
    if known.is_none() {
        v.act(Action::Want(Query::Saved(Arc::from([uri.clone()]))))
    }
    v.app.store.saved.get(uri).or(known).unwrap_or(false)
}
pub fn save(uri: &Uri, to: bool) -> Action {
    Action::Do(Change::Save { uris: Arc::from([uri.clone()]), to })
}

pub fn menu(ui: &Ui, v: &mut View, r: Rect, entries: Vec<Entry>) {
    v.local.menu = Some(Open { at: vec2(r.min.x, r.max.y + 8.0), entries, since: ui.ctx.time })
}
pub fn choice(label: &str, mark: Option<Icon>, setting: Setting) -> Entry {
    Entry::Choice { label: label.into(), icon: None, mark, choose: Action::Music(setting) }
}
/// The way a list is shown. The menu itself knows which one is on.
pub fn views(setting: fn(bool) -> Setting) -> Vec<Entry> {
    let view = |label: &str, icon, on| Entry::Choice {
        label: label.into(),
        icon: Some(icon),
        mark: None,
        choose: Action::Music(setting(on)),
    };
    vec![Entry::Title("View as"), view(t("Compact"), Icon::Compact, true), view(t("List"), Icon::List, false)]
}
/// The menu of a picker ends where the picker ends.
pub fn menu_at_end(ui: &mut Ui, v: &mut View, r: Rect, entries: Vec<Entry>) {
    let width = widgets::menu::size(ui.ctx, v.narrow, v.app.settings.context_menu_shortcuts, &entries, true).x;
    menu(ui, v, rect(r.max.x - width, r.min.y, width, r.height()), entries)
}

pub fn picker(ui: &mut Ui, v: &mut View, area: Rect, label: &str, icon: Icon) -> Response {
    let text = v.text(ui, label, Text::Small);
    let padding =
        if matches!(v.app.page().route, gravify_state::Route::Artist(_, gravify_state::ArtistPage::Discography(_))) {
            52.
        } else {
            40.
        };
    let width = if area.width() >= text.size.x + padding { text.size.x + padding } else { 32. };
    let place = rect(area.max.x - width, area.center().y - 16., width, 32.);
    let id = ui.make_id("view picker");
    ui.focusable(id);
    let mut r = ui.interact(id, place, Sense::Click);
    r.clicked |= r.focused && ui.ctx.input.take_key(Key::Down);
    let color = if r.hovered { DARK.text } else { crate::theme::HAIR.alpha(0.7) };
    if width > 32.0 {
        ui.painter().text(vec2(place.min.x + 8., place.center().y - text.size.y / 2.), &text, color);
    }
    ui.painter().icon(vec2(place.max.x - 16., place.center().y), 16., icon, color);
    v.mark(ui, "combobox", place);
    r
}

pub fn heading(ui: &mut Ui, v: &mut View, title: &str) -> Rect {
    let side = side(ui.available_width());
    let area = ui.allocate(vec2(ui.available_width(), 45.)).shrink2(vec2(side, 0.));
    let text = v.fit(ui, title, Text::TitleSmall, area.width());
    ui.painter().text(area.min, &text, DARK.text);
    v.mark(ui, "h2", Rect::from_min_size(area.min, text.size));
    area
}

/// The time until a release, below the header.
pub fn countdown(ui: &mut Ui, v: &mut View, seconds: u64) {
    ui.allocate(vec2(ui.available_width(), 16.));
    let place = heading(ui, v, &clock(seconds * 1000));
    v.mark(ui, "countdown", place);
    ui.ctx.request_repaint_after(crate::motion::COUNTDOWN_TICK);
}

/// Whether keys without a widget of their own belong to the page. Delete typed into another field, the library or
/// the queue must not reach the selected rows.
pub fn keys_free(ui: &Ui, v: &View) -> bool {
    !v.local.shell.owns_input()
        && v.local.menu.is_none()
        && v.app.dialog.is_none()
        && !v.local.music.find_focus
        && (v.local.music.row_focused || ui.ctx.focused().is_none_or(|id| id == Id::new("main")))
}

pub fn field(ui: &mut Ui, v: &mut View, place: Rect, name: &str, text: &mut String, focus: bool) -> Response {
    v.mark(ui, name, place);
    let r = widgets::field(ui, v, name, place, text, name, widgets::Field::FilterWithClear);
    if focus {
        ui.ctx.set_focus(Some(r.id));
        ui.ctx.request_repaint();
    }
    r
}

/// A cover or title that can be dragged but is no button, so a middle press on it scrolls the page.
pub fn label(ui: &mut Ui, v: &mut View, place: Rect, id: &str, uri: &Uri, title: &str, draggable: bool) {
    let r = entity(ui, v, place, id, uri, title, draggable);
    ui.arrow(&r);
    ui.ctx.pass_middle(r.id);
}

pub fn entity(ui: &mut Ui, v: &mut View, place: Rect, id: &str, uri: &Uri, title: &str, draggable: bool) -> Response {
    let r = ui.interact(ui.make_id((id, uri)), place, if draggable { Sense::Drag } else { Sense::Click });
    ui.hand(&r);
    v.mark(ui, id, place);
    v.menu_on(ui, &r, uri, title, None);
    if draggable {
        drag(ui, &r, || Subject::one(uri, title, None));
    }
    r
}

pub struct Bar {
    pub row: Rect,
    pub x: f32,
    gap: f32,
    pub px: f32,
}

impl Bar {
    pub fn new(ui: &mut Ui, v: &mut View) -> Self {
        let gap = side(ui.available_width());
        let px = if ui.available_width() >= 900. { 32. } else { 24. };
        let area = ui.allocate(vec2(ui.available_width(), px + 24. + 2. * gap));
        let row = area.shrink(gap);
        v.mark(ui, "action-bar", area);
        v.mark(ui, "action-bar-row", row);
        Self { row, x: row.min.x, gap, px }
    }
    pub fn strip(mut self, ui: &mut Ui, v: &mut View, draw: impl FnOnce(&mut Self, &mut Ui, &mut View)) {
        // It scrolls under the edges of the page, not under those of the row.
        let (area, side) = (self.row, vec2(self.gap, 0.));
        ui.in_rect("controls", Rect { min: area.min - side, max: area.max + side }, |ui| {
            use rust_glass::widgets::scroll::{scroll_end, set_scroll_offset};
            const STRIP: &str = "action-strip";
            let before = scroll_end(ui, STRIP);
            ScrollArea::horizontal().id(STRIP).height(area.height()).bars(false).show(ui, |ui| {
                self.row = Rect::from_min_size(ui.next_pos() + side, area.size());
                self.x = self.row.min.x;
                draw(&mut self, ui, v);
                let width = (self.x - self.row.min.x).max(area.width());
                ui.allocate(vec2(width + 2. * self.gap, area.height()));
            });
            // Follow the expanding filter so its clear button stays reachable. Once open, allow manual scrolling.
            let end = scroll_end(ui, STRIP);
            if v.local.music.searching && end.x > before.x {
                set_scroll_offset(ui, STRIP, end);
                ui.ctx.request_repaint();
            }
        });
    }
    pub fn remaining(&self) -> Rect {
        rect(self.x, self.row.min.y, (self.row.max.x - self.x).max(0.), self.row.height())
    }
    pub fn take(&mut self, width: f32) -> Rect {
        // Boxes stand on whole pixels, the gaps between them do not add up to whole ones.
        let r = rect(self.x.round(), self.row.min.y.round(), width, self.row.height());
        self.x += width + self.gap;
        r
    }
    pub fn primary(&mut self, ui: &mut Ui, v: &mut View, play: (bool, Action), enabled: bool) {
        let place = self.take(self.row.height());
        let r = widgets::play_button(ui, v, "play", place.center(), place.width(), play.0);
        v.tip(ui, &r, if play.0 { t("Pause") } else { t("Play") });
        if r.clicked && enabled {
            v.act(play.1)
        }
    }
    /// The picture that opens the short clips of the page. Pages without clips have none.
    pub fn feed(&mut self, ui: &mut Ui, v: &mut View, images: &ImageSet, feed_uri: Option<&Uri>, name: &str) {
        let Some(uri) = feed_uri.filter(|_| !images.is_empty()) else { return };
        let place = Rect::from_center_size(self.take(38.).center(), vec2(38., 48.));
        let id = ui.make_id("watch feed");
        let enabled = v.app.online;
        if enabled {
            ui.focusable(id);
        }
        let r = ui.interact(id, place, if enabled { Sense::Click } else { Sense::Hover });
        let tip = put("Explore {0}", name);
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, place) {
            node.label(&*tip);
        }
        if enabled && r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        let lit = crate::hover::fade(ui.ctx, id, enabled && r.hovered);
        let give = crate::touch::give(ui.ctx, id, if enabled && r.held { crate::theme::PRESS_COVER } else { 1. });
        let shown = place.scale_from_center(give, give);
        let image = shown.shrink(4.);
        let old = ui.opacity;
        ui.opacity *= if enabled { 1. } else { crate::theme::DISABLED };
        ui.painter().stroke(shown, *crate::theme::radius::CARD, 1.5, DARK.subdued.lerp(DARK.text, lit));
        widgets::picture(ui, v, image, images, UriKind::Track, Shape::Square(*crate::theme::radius::BASE));
        if lit > 0. {
            let _dark = crate::theme::enter(crate::theme::Region::Media);
            ui.painter().fill(image, *crate::theme::radius::BASE, DARK.press.alpha(0.5 * lit));
            ui.painter().icon(image.center(), 12., Icon::Play, DARK.text.alpha(lit));
        }
        ui.opacity = old;
        if enabled {
            ui.focus_ring(id, place.expand(2.), 10.);
        }
        v.tip(ui, &r, &tip);
        v.mark(ui, "watch-feed-entity-button", place);
        if enabled && r.clicked {
            crate::watch_feed::open(ui, v, uri, name, images, image);
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn icon(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        id: &str,
        icon: Icon,
        on: bool,
        enabled: bool,
        tip: &str,
    ) -> Response {
        let place = self.take(self.px);
        v.mark(ui, id, place);
        widgets::icon_button(ui, v, id, place.center(), icon, self.px, on, enabled, tip)
    }
    /// For this list, whether it plays or not. Behavior: `docs/spec/list-shuffle.md`.
    pub fn shuffle(&mut self, ui: &mut Ui, v: &mut View, list: &Uri, name: &str) {
        v.act(Action::Want(gravify_state::Query::ListShuffles));
        let now = v.app.shuffle_of(list);
        let icon = if now == Shuffle::Smart { Icon::SmartShuffle } else { Icon::Shuffle };
        let next = v.app.next_shuffle_of(list);
        let enabled = v.app.player.allowed.shuffle || !v.app.plays_list(list);
        let tip = match next {
            Shuffle::Off => put("Disable Shuffle for {0}", name),
            Shuffle::On => put("Enable Shuffle for {0}", name),
            Shuffle::Smart => put("Enable Smart Shuffle for {0}", name),
        };
        if self.icon(ui, v, "shuffle-button", icon, now != Shuffle::Off, enabled, &tip).clicked {
            v.act(Action::SetListShuffle { list: list.clone(), to: next })
        }
        if v.app.has(gravify_state::BuiltIn::FairShuffle) {
            let list = crate::extensions::built_in::open_list(v.app);
            let waits = list.is_some() && v.app.to_shuffle == list;
            let tip = put("Play {0} in a fair random order", name);
            if self.icon(ui, v, "fair-shuffle", Icon::Die, waits, list.is_some(), &tip).clicked {
                v.act(Action::BuiltIn(gravify_state::builtin::Intent::Shuffle(list.filter(|_| !waits))));
            }
        }
    }
    pub fn add(&mut self, ui: &mut Ui, v: &mut View, uri: &Uri, on: bool) {
        let track = uri.kind() == UriKind::Track;
        let tip = t(match (on, track) {
            (true, true) => "Add to playlist",
            (true, false) => "Remove from Your Library",
            (false, true) => "Save to your Liked Songs",
            (false, false) => "Save to Your Library",
        });
        let place = self.take(self.px);
        v.mark(ui, "add-button", place);
        if widgets::save_button(ui, v, "add-button", place.center(), self.px, (uri, on), true, tip).clicked {
            v.act(if track { Action::Curate(uri.clone()) } else { save(uri, !on) })
        }
    }
    pub fn more(&mut self, ui: &mut Ui, v: &mut View, uri: &Uri, name: &str) {
        let r = self.icon(ui, v, "more-button", Icon::More, false, true, &put("More options for {0}", name));
        if r.clicked {
            v.open_menu(ui, Subject::one(uri, name, None))
        }
    }
}

/// `gap` lies between two rows. Scan one page at a time. A deep link may point past the first batch.
pub fn locate<T>(
    ui: &mut Ui,
    v: &mut View,
    rows: &gravify_state::Rows<T>,
    query: &Query,
    uri: impl Fn(&T) -> &Uri,
    (compact, gap): (bool, f32),
    discs: &[usize],
) {
    if v.local.music.jumped {
        return;
    }
    let page = v.app.page();
    let highlight = page.param("highlight").filter(|_| !matches!(page.route, gravify_state::Route::Prerelease(_)));
    let target = if let Some(value) = highlight {
        let start = v.local.music.checked;
        let end = (start + query.page()).min(rows.len());
        let mut found = None;
        for i in start..end {
            let Some(item) = rows.get(i) else {
                v.act(Action::WantRows(query.clone(), i..end));
                return;
            };
            if uri(item).as_str() == value {
                found = Some(i);
                break;
            }
        }
        v.local.music.checked = end;
        if found.is_none() && end < rows.len() {
            ui.ctx.request_repaint();
            return;
        }
        found
    } else {
        page.param("index").and_then(|n| n.parse::<usize>().ok())
    };
    v.local.music.jumped = true;
    v.local.music.jumped_at = ui.ctx.time;
    v.local.music.landed = None;
    if let Some(i) = target.filter(|i| *i < rows.len()).and_then(|i| v.local.music.gaps.shown(i)) {
        if page.param("highlight").is_some() {
            v.local.music.focus_next = Some((i, true));
        }
        let n = i + discs.partition_point(|s| *s <= i);
        let height = crate::theme::row(if compact { 32. } else { 56. });
        let top =
            ui.next_pos().y - ui.clip.min.y + widgets::rows_start(ui.available_width()) + n as f32 * (height + gap);
        let room = ui.clip.height();
        // A row in view stays where it is, a cut one moves to the near edge, any other one to the middle.
        let by = if top >= 0. && top + height <= room {
            0.
        } else if top + height > 0. && top < room {
            if top < 0. {
                top
            } else {
                top + height - room
            }
        } else {
            top + (height - room) / 2.
        };
        v.local.scroll_to = Some((v.scroll.top + by).max(0.));
        ui.ctx.request_repaint()
    }
}

pub fn modal(
    ctx: &mut Context,
    v: &mut View,
    name: &str,
    size: Vec2,
    body: impl FnOnce(&mut Ui, &mut View, Rect),
) -> bool {
    let id = Id::new(name);
    let layer = ctx.layer(id, Order::Modal);
    let screen = ctx.screen;
    ctx.clear_focus_list();
    let place = Rect::from_center_size(screen.center(), size);
    let mut ui = Ui::new(ctx, layer, id, screen);
    ui.painter().fill(screen, 0., crate::theme::OVER_MEDIA.press);
    let back = ui.interact(id.with("backdrop"), screen, Sense::Click);
    ui.arrow(&back);
    ui.interact(id.with("surface"), place, Sense::Hover);
    ui.painter().fill(place, *crate::theme::radius::PANEL, DARK.base);
    v.mark(&ui, name, place);
    body(&mut ui, v, place);
    let close = widgets::icon_button(
        &mut ui,
        v,
        "close",
        vec2(place.max.x - 32., place.min.y + 32.),
        Icon::Close,
        20.,
        false,
        true,
        t("Close"),
    );
    v.mark(&ui, "close-button", close.rect);
    !(close.clicked || back.clicked || ui.ctx.input.take_key(Key::Escape))
}

/// Names of the artists behind their portrait, then the facts. Returns how much room the names took.
pub fn byline(
    ui: &mut Ui,
    v: &mut View,
    at: Vec2,
    width: f32,
    artists: &[gravify_model::ArtistRef],
    images: &ImageSet,
    facts: &Facts,
) {
    let start = creator(ui, v, at, images, UriKind::Artist);
    let end = at.x + width;
    let mut line = widgets::Byline::new(start, end - start.x, Text::SmallBold, DARK.text);
    line.links(ui, v, artists, |i| ("artist", i), Some("creator-link"));
    let used = line.at.x - at.x;
    facts.draw(ui, v, vec2(at.x, start.y), used, width);
}

pub fn more_link(ui: &mut Ui, v: &mut View, area: Rect, label: &str, to: gravify_state::Location) {
    let text = v.text(ui, label, Text::SmallBold);
    let at = vec2(area.max.x - text.size.x, area.min.y + 16. - text.size.y / 2.);
    let id = ui.make_id(("all", &to));
    if widgets::show_all(ui, v, id, Rect::from_min_size(at, text.size), label, &text) {
        v.act(Action::Go(to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::{Caps, Mods, Selection};
    use gravify_model::Track;
    use gravify_state::{music::Gaps, Rows, ON_THE_WAY};

    #[test]
    fn the_pages_of_a_selection_are_found_past_rows_that_are_withheld() {
        let mut rows = Rows::new(195, 10);
        let song = |n: usize| match n % 4 {
            0 => Track::default(),
            _ => Track { name: format!("{n}").into(), duration_ms: 1, ..Track::default() },
        };
        for page in (0..20).filter(|p| p % 3 != 1) {
            rows.arrived(page * 10, 195, (page * 10..195.min(page * 10 + 10)).map(song).collect());
        }
        let gaps = Gaps::of(&rows);
        let count = rows.len() - gaps.len();
        let mut selection = Selection::new(count, Caps { multiple: true, select_mode: false });
        for i in 0..count {
            selection.click(i, Mods::default());
            let place = gaps.source(i);
            let page = place / 10 * 10..195.min(place / 10 * 10 + 10);
            let wanted: Vec<_> = rows.get(place).is_none().then_some(page).into_iter().collect();
            assert_eq!(selected_pages(&selection, &rows, |i| gaps.shown_before(i)), wanted, "row {i}");
        }
        selection.select_all();
        let all = selected_pages(&selection, &rows, |i| gaps.shown_before(i));
        assert_eq!(all.len(), ON_THE_WAY);
        assert_eq!(all[..2], [10..20, 40..50]);
    }
}
