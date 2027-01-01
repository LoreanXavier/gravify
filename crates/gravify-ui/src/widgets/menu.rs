//! Common context menu surface and row input. Entries and navigation live in [`crate::menus`].

pub(crate) mod placement;

use crate::theme::{DISABLED, SHADOW, TINTED};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::input::Key;

use crate::icons::Icon;
use crate::theme::{radius, Text, DARK, ELEVATED, GREEN};
use crate::view::View;
use gravify_state::music::Setting;
use gravify_state::Action;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{glide, glide_target, glide_to};

#[derive(Clone, Debug)]
pub enum Entry {
    Extension {
        label: String,
        request: Box<gravify_addons::Request>,
    },
    Item {
        label: String,
        icon: Option<Icon>,
        enabled: bool,
        action: Action,
    },
    Sub {
        label: String,
        icon: Option<Icon>,
        entries: Vec<Entry>,
    },
    /// Opens an address outside the app. Without an address the row is disabled.
    External {
        label: String,
        url: Option<String>,
    },
    Link(gravify_model::Uri),
    /// `nested` offers to take the items out of their folder.
    Destinations {
        items: std::sync::Arc<[gravify_model::Uri]>,
        moving: bool,
        nested: bool,
    },
    Line,
    /// Names the choices below it.
    Title(&'static str),
    /// One of several. `mark` stands at the right edge of the chosen one.
    Choice {
        label: String,
        icon: Option<Icon>,
        mark: Option<Icon>,
        choose: Action,
    },
}

impl Entry {
    pub(crate) fn label(&self) -> Option<&str> {
        match self {
            Self::Extension { label, .. }
            | Self::Item { label, .. }
            | Self::Sub { label, .. }
            | Self::External { label, .. }
            | Self::Choice { label, .. } => Some(label),
            Self::Link(_) | Self::Destinations { .. } | Self::Line | Self::Title(_) => None,
        }
    }
}

/// How a list is shown and what stands in the player can be tried out: the menu stays open. An order closes it.
fn stays(choose: &Action) -> bool {
    matches!(
        choose,
        Action::Music(Setting::Compact(_) | Setting::CompactAlbum(_))
            | Action::Set(gravify_state::Setting::BarButton(..))
    )
}

fn mark(v: &View, choose: &Action, mark: Option<Icon>) -> Option<Icon> {
    let music = &v.app.music;
    match *choose {
        Action::Music(Setting::Compact(on)) => (music.compact == on).then_some(Icon::Check),
        Action::Music(Setting::CompactAlbum(on)) => (music.compact_album == on).then_some(Icon::Check),
        Action::Set(gravify_state::Setting::BarButton(button, _)) => v.app.shows(button).then_some(Icon::Check),
        _ => mark,
    }
}

#[derive(Clone, Debug)]
pub struct Open {
    /// Where the pointer was, or the lower left corner of the button that opened it.
    pub at: Vec2,
    pub entries: Vec<Entry>,
    pub since: f64,
}

pub fn draw_open(ctx: &mut Context, v: &mut View) {
    crate::menus::Navigation::draw(ctx, v);
}

pub(crate) const PAD: f32 = 8.;
pub(crate) const ROW: f32 = 32.;
pub(crate) const LINE: f32 = 17.;
const TITLE: f32 = 33.;

#[derive(Default)]
pub(crate) struct Panel {
    pub selected: Option<usize>,
    keyboard: bool,
    pub scroll: f32,
    crossing: placement::Crossing,
    /// The way into the submenu was given up over another row, which takes over without a movement.
    given_up: bool,
    held: bool,
}

fn enabled(entry: &Entry) -> bool {
    !matches!(
        entry,
        Entry::Item { enabled: false, .. } | Entry::External { url: None, .. } | Entry::Line | Entry::Title(_)
    )
}

fn height(entry: &Entry) -> f32 {
    match entry {
        Entry::Line => LINE,
        Entry::Title(_) => TITLE,
        _ => ROW,
    }
}

pub(crate) fn row_top(entries: &[Entry], index: usize) -> f32 {
    entries[..index].iter().map(height).sum()
}

/// The room of a hint, an arrow and the link sign. A longer hint takes what it needs.
const SLOT: f32 = 16.;
/// Between the label and what stands at the right edge.
const GAP: f32 = 28.;
/// Between a hint and the arrow of the submenu.
const HINT_GAP: f32 = 8.;
/// Between two keys of one hint.
const KEY_GAP: f32 = 4.;
const EDGE: f32 = 12.;

/// Labels line up. One icon moves all of them.
fn label_start(entries: &[Entry]) -> f32 {
    let icon = |e: &Entry| {
        matches!(e, Entry::Extension { .. } | Entry::Item { icon: Some(_), .. } | Entry::Sub { icon: Some(_), .. })
    };
    if entries.iter().any(icon) {
        40.
    } else {
        EDGE
    }
}

/// The keys of a row. Of several artists only the first has some.
pub(crate) fn hint_of(entries: &[Entry], i: usize) -> Option<&'static str> {
    use crate::shortcuts::{menu_hint, ARTIST};
    menu_hint(&entries[i]).filter(|&key| key != ARTIST || !entries[..i].iter().any(|e| menu_hint(e) == Some(key)))
}

/// Every key in a slot of its own, and the room for all of them. Nothing if the settings want no keys in menus.
fn hint(
    style: &TextStyle,
    ctx: &mut Context,
    entries: &[Entry],
    i: usize,
    keys: bool,
) -> Option<(Vec<std::rc::Rc<rust_glass::text::TextLayout>>, f32)> {
    let keys: Vec<_> = hint_of(entries, i)
        .filter(|_| keys)?
        .split('+')
        .map(|key| ctx.text.layout(crate::words::t(key), style))
        .collect();
    let room = keys.iter().map(|key| key.size.x.max(SLOT)).sum::<f32>() + KEY_GAP * (keys.len() - 1) as f32;
    Some((keys, room))
}

pub(crate) fn size(ctx: &mut Context, narrow: bool, keys: bool, entries: &[Entry], root: bool) -> Vec2 {
    let style = Text::Small.style(narrow);
    let small = Text::Marginal.style(narrow);
    let start = label_start(entries);
    let mut width = if root { 160. - 2. * PAD } else { 160_f32 };
    let mut height_sum = PAD * 2.;
    for (i, entry) in entries.iter().enumerate() {
        height_sum += height(entry);
        let copy;
        let entry = if let Entry::Link(uri) = entry {
            copy = crate::menus::copy(uri, ctx.input.modifiers.alt);
            &copy
        } else {
            entry
        };
        let (label, mark) = match entry {
            Entry::Extension { label, .. } | Entry::Item { label, .. } => (label, false),
            Entry::Sub { label, .. } | Entry::External { label, .. } => (label, true),
            Entry::Choice { label, icon, .. } => {
                // Room for the mark, whether it is there or not.
                let start = if icon.is_some() { 40. } else { 12. };
                width = width.max(ctx.text.layout(label, &style).size.x.ceil() + start + 56.);
                continue;
            }
            Entry::Line | Entry::Title(_) | Entry::Link(_) | Entry::Destinations { .. } => continue,
        };
        let mut end = if mark { SLOT } else { 0. };
        if let Some((_, room)) = hint(&small, ctx, entries, i, keys) {
            end += room + if mark { HINT_GAP } else { 0. };
        }
        let mut text = ctx.text.layout(label, &style).size.x;
        if end > 0. {
            end += GAP;
        } else {
            text = text.ceil();
        }
        width = width.max((start + text + end + EDGE).round());
    }
    vec2((width + 2. * PAD).min(350.), height_sum)
}

pub(crate) fn surface(ui: &mut Ui, v: &mut View, area: Rect, list: Option<Rect>) {
    let corner = Corner::Circular(*radius::PANEL);
    crate::touch::opened(ui, area);
    let mut p = ui.painter();
    p.shadow(area.translate(vec2(0., 16.)), corner, 24., *SHADOW);
    p.shadow(area.translate(vec2(0., 6.)), corner, 8., *crate::theme::MENU_SHADOW);
    p.fill(area, corner, ELEVATED.base);
    ui.interact(ui.make_id("surface"), area, Sense::Hover);
    if let Some(list) = list {
        v.mark(ui, "context-menu", list);
    }
}

impl Panel {
    /// A menu of choices opens on the chosen one.
    pub fn open(entries: &[Entry], v: &View) -> Self {
        let chosen = |e: &Entry| match e {
            // Of these several are checked.
            Entry::Choice { choose: Action::Set(gravify_state::Setting::BarButton(..)), .. } => false,
            Entry::Choice { choose, mark: given, .. } => mark(v, choose, *given).is_some(),
            _ => false,
        };
        Self { selected: entries.iter().position(chosen), ..Default::default() }
    }

    pub fn move_by(&mut self, entries: &[Entry], forward: bool) {
        let n = entries.len();
        let mut i = self.selected.unwrap_or(if forward { n.saturating_sub(1) } else { 0 });
        for _ in 0..n {
            i = if forward { (i + 1) % n } else { (i + n - 1) % n };
            if enabled(&entries[i]) {
                self.keyboard = true;
                self.selected = Some(i);
                break;
            }
        }
    }

    pub fn protect(&mut self, ctx: &mut Context, trigger: Rect, child: Rect) -> bool {
        let Some(p) = ctx.input.pointer else { return false };
        let left = self.crossing.left(p, trigger, child, ctx.time);
        if let Some(left) = left {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        let was = std::mem::replace(&mut self.held, left.is_some());
        self.given_up = was && left.is_none() && !trigger.contains(p) && !child.contains(p);
        left.is_some()
    }

    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, entries: &[Entry], panel: &Layout) -> Pick {
        let area = panel.area;
        let viewport = area.shrink(PAD);
        surface(ui, v, area, Some(if panel.root { area } else { viewport }));
        let start = label_start(entries);
        let small = Text::Marginal.style(v.narrow);
        let max = (panel.height - area.height()).max(0.);
        let mut activate = false;
        let keys = v.app.settings.context_menu_shortcuts;
        let shortcut = if panel.active && keys { crate::shortcuts::menu_index(ui.ctx, entries) } else { None };
        if let Some(index) = shortcut {
            self.selected = Some(index);
            self.keyboard = true;
        }
        let mut right = false;
        if panel.active {
            let input = &mut ui.ctx.input;
            let down = input.take_key(Key::Down);
            if down || input.take_key(Key::Up) {
                self.move_by(entries, down);
            }
            activate = shortcut.is_some() || input.take_key(Key::Enter) || input.take_key(Key::Space);
            right = input.take_key(Key::Right);
        }
        let id = ui.make_id("scroll");
        if let Some(i) = self.selected.filter(|_| self.keyboard) {
            let (y, rest) = (row_top(entries, i), glide_target(ui.ctx, id));
            let to = rest.min(y - 24.).max(y + ROW + 24. - viewport.height()).clamp(0., max);
            if to != rest {
                glide_to(ui.ctx, id, to);
            }
        }
        let before = self.scroll;
        if glide(ui, id, area, [false, true], &mut self.scroll, max) {
            self.keyboard = false;
        }
        // The rows pass below a pointer that stands still.
        let passing = !self.keyboard && self.scroll != before;
        let mut y = viewport.min.y - self.scroll;
        let mut picked = Pick::None;
        let rows = ui.make_id("rows");
        ui.clip = viewport;
        for (i, entry) in entries.iter().enumerate() {
            let row = rect(viewport.min.x, y, viewport.width(), height(entry));
            y = row.max.y;
            if !row.intersects(&viewport) {
                continue;
            }
            let copy;
            let entry = if let Entry::Link(uri) = entry {
                copy = crate::menus::copy(
                    uri,
                    ui.ctx.input.modifiers.alt || (shortcut == Some(i) && ui.ctx.input.modifiers.ctrl),
                );
                &copy
            } else {
                entry
            };
            let mut external = false;
            let mut chosen_mark = None;
            let (label, icon, available, sub) = match entry {
                Entry::Title(text) => {
                    v.write(ui, row.min + Vec2::splat(PAD), crate::words::t(text), Text::MarginalBold, DARK.subdued);
                    continue;
                }
                Entry::Choice { label, icon, mark: given, choose } => {
                    chosen_mark = mark(v, choose, *given);
                    (label, *icon, true, false)
                }
                Entry::Link(_) | Entry::Destinations { .. } => continue,
                Entry::Line => {
                    ui.painter().fill(
                        rect(row.min.x + PAD, row.min.y + PAD, (row.width() - 2. * PAD).max(0.), 1.),
                        0.,
                        TINTED.base,
                    );
                    continue;
                }
                Entry::Extension { label, .. } => (label, Some(Icon::Grid), true, false),
                Entry::Item { label, icon, enabled, .. } => (label, *icon, *enabled, false),
                Entry::Sub { label, icon, .. } => (label, *icon, true, true),
                Entry::External { label, url } => {
                    external = true;
                    (label, None, url.is_some(), false)
                }
            };
            let id = ui.make_id(i);
            let r = ui.interact(id, row, if available { Sense::Click } else { Sense::Hover });
            let hover = available
                && !panel.protected
                && r.hovered
                && (ui.ctx.input.delta != Vec2::ZERO || passing || std::mem::take(&mut self.given_up));
            if hover || r.clicked {
                self.keyboard = false;
                self.selected = Some(i);
                self.crossing = Default::default();
                ui.ctx.request_repaint();
            }
            let chosen = self.selected == Some(i);
            if let Some(node) = ui.access(id, Role::MenuItem, row) {
                node.label(label.as_str());
                node.disabled = !available;
                node.selected =
                    Some(if matches!(entry, Entry::Choice { .. }) { chosen_mark.is_some() } else { chosen });
            }
            let ground = if r.held { ELEVATED.press } else { ELEVATED.highlight };
            crate::hover::row(ui, rows, row, chosen && available, *radius::CARD, ground);
            if chosen && available && self.keyboard && panel.active {
                v.mark(ui, "focused-menu-item", row);
                ui.painter().stroke(row.shrink(1.), Corner::Circular(*radius::CARD), 2., DARK.text);
            }
            if r.hovered {
                ui.ctx.cursor = if available { Cursor::Pointer } else { Cursor::NotAllowed };
            }
            let alpha = if available { 1. } else { DISABLED };
            if let Some(icon) = icon {
                if let Entry::Choice { .. } = entry {
                    let ink = if chosen_mark.is_some() { *GREEN } else { DARK.text };
                    ui.painter().icon(vec2(row.min.x + 20., row.center().y), 16., icon, ink);
                } else {
                    draw_icon(ui, vec2(row.min.x + 20., row.center().y), icon, alpha);
                }
            }
            let start = match entry {
                Entry::Choice { icon, .. } => icon.map_or(EDGE, |_| 40.),
                _ => start,
            };
            let x = row.min.x + start;
            let mut edge = row.max.x - EDGE;
            if sub || external {
                let mark = if sub { Icon::Submenu } else { Icon::ExternalLink };
                ui.painter().icon(vec2(edge - SLOT / 2., row.center().y), SLOT, mark, DARK.subdued.alpha(alpha));
                edge -= SLOT + HINT_GAP;
            }
            if let Some((keys, room)) = hint(&small, ui.ctx, entries, i, keys) {
                let mut x = edge - room;
                for key in keys {
                    let slot = key.size.x.max(SLOT);
                    let at = vec2(x + (slot - key.size.x) / 2., row.center().y - key.size.y / 2.);
                    ui.painter().text(at, &key, DARK.icon_subdued.alpha(alpha));
                    x += slot + KEY_GAP;
                }
                edge -= room + HINT_GAP;
            }
            if let Some(mark) = chosen_mark {
                ui.painter().icon(vec2(row.max.x - 20., row.center().y), 16., mark, *GREEN);
                edge -= 24.;
            }
            let text = v.fit(ui, label, Text::Small, edge - x);
            let ink = if chosen_mark.is_some() { *GREEN } else { DARK.text };
            ui.painter().text(vec2(x, row.center().y - text.size.y / 2.), &text, ink.alpha(alpha));
            if v.marks.is_some() {
                v.mark(ui, format!("menu-item: {label}"), row);
            }
            if !available {
                continue;
            }
            let click = r.clicked || (activate && chosen);
            if sub && (hover || click || (right && chosen)) {
                picked = Pick::Child(i, !hover && !r.clicked);
            } else if click {
                if let Entry::Extension { request, .. } = entry {
                    v.local.extensions.post((**request).clone());
                    picked = Pick::Close;
                } else if let Entry::Item { action, .. } = entry {
                    v.act(action.clone());
                    picked = Pick::Close;
                } else if let Entry::External { url: Some(url), .. } = entry {
                    v.act(Action::OpenUrl(url.clone()));
                    picked = Pick::Close;
                } else if let Entry::Choice { choose, .. } = entry {
                    // The same row takes it out and brings it back.
                    v.act(match choose {
                        Action::Set(gravify_state::Setting::BarButton(button, _)) => {
                            Action::Set(gravify_state::Setting::BarButton(*button, !v.app.shows(*button)))
                        }
                        choose => choose.clone(),
                    });
                    if !stays(choose) {
                        picked = Pick::Close;
                    }
                }
            }
        }
        ui.clip = area;
        if max > 0. {
            let rail = rect(area.min.x, viewport.min.y, area.width(), viewport.height());
            let (bar, by) = super::scrollbar(ui, ui.make_id("bar"), rail, viewport.height() + max, &mut self.scroll);
            if bar.held || by.is_some() {
                self.keyboard = false;
            }
            if let Some(by) = by {
                glide_to(ui.ctx, id, self.scroll + by);
            }
        }
        picked
    }
}

/// The two collections show their cover instead of a sign.
fn draw_icon(ui: &mut Ui, at: Vec2, icon: Icon, alpha: f32) {
    let tile = Rect::from_center_size(at, Vec2::splat(SLOT));
    let corner = Corner::Circular(*radius::TINY);
    let ink = match icon {
        Icon::LikedTile => {
            let [from, to] = crate::theme::LIKED_GRADIENT;
            ui.painter().gradient(tile, corner, from.alpha(alpha), to.alpha(alpha), vec2(0.5, 0.5));
            Color::WHITE
        }
        Icon::EpisodesTile => {
            ui.painter().fill(tile, corner, crate::theme::LOCAL_FILES.alpha(alpha));
            crate::theme::EPISODES_SIGN
        }
        _ => DARK.subdued,
    };
    ui.painter().icon(at, SLOT, icon, ink.alpha(alpha));
}

pub(crate) struct Layout {
    pub area: Rect,
    pub height: f32,
    pub active: bool,
    pub root: bool,
    pub protected: bool,
}

pub(crate) enum Pick {
    None,
    Child(usize, bool),
    Close,
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_wrap_past_separators_and_disabled_items() {
        let item = |enabled| Entry::Item { label: String::new(), icon: None, enabled, action: Action::TryAgain };
        let entries = [Entry::Line, item(true), item(false), item(true), Entry::Line];
        let mut state = Panel::default();
        for (forward, expected) in [(true, 1), (true, 3), (true, 1), (false, 3)] {
            state.move_by(&entries, forward);
            assert_eq!(state.selected, Some(expected));
        }
    }
}
