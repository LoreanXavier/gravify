//! Floating surfaces and the single-choice lists used by menus and selectors.
use crate::{
    theme::{radius, Text, DARK, ELEVATED, GREEN, OVER_MEDIA, TINTED},
    Icon, View,
};
use rust_glass::{accessibility::Role, input::Key, prelude::*, widgets::scroll::restore_scroll_offset};

pub fn popover(ctx: &mut Context, id: Id, area: Rect, background: Color) -> Ui<'_> {
    rounded_popover(ctx, id, area, background, *radius::PANEL)
}

pub(crate) fn rounded_popover(ctx: &mut Context, id: Id, area: Rect, background: Color, radius: f32) -> Ui<'_> {
    let layer = ctx.layer(id, Order::Popup);
    let _page = crate::theme::enter(crate::theme::Region::Page);
    let mut ui = Ui::new(ctx, layer, id, area);
    surface(&mut ui, area, background, 24., radius);
    crate::touch::opened(&mut ui, area);
    ui
}

pub(crate) fn surface(ui: &mut Ui, area: Rect, background: Color, softness: f32, radius: f32) {
    let corner = Corner::Circular(radius);
    ui.painter().shadow(area, corner, softness, OVER_MEDIA.base);
    ui.painter().fill(area, corner, background);
    ui.interact(ui.make_id("surface"), area, Sense::Hover);
}

/// The control that opens a menu in this frame. The focus goes back to it when the menu closes.
pub(crate) fn opener(ctx: &Context) -> Option<Id> {
    let focus = ctx.focused().filter(|_| !ctx.input.secondary_clicked);
    focus.or_else(|| ctx.under_pointer())
}

/// Gives the focus back to what opened a menu, with a ring after a key. A press that closed the menu may have given it to
/// something else, which keeps it.
pub(crate) fn give_back(ctx: &mut Context, opener: Option<Id>, by_key: bool) {
    let Some(id) = opener else { return };
    if by_key {
        ctx.focus_with_keys(id);
    } else if ctx.focused().is_none() {
        ctx.set_focus(Some(id));
    }
    ctx.request_repaint();
}

#[derive(Default)]
pub struct Choice<'a> {
    pub label: &'a str,
    /// More words below the label. The row grows with them. When one row has them, all have.
    pub note: Option<&'a str>,
    pub shortcut: Option<&'a str>,
    pub checked: bool,
    pub disabled: bool,
    pub trailing: Option<Icon>,
    pub mark: Option<&'a str>,
}

#[derive(Clone, Copy, Default)]
pub struct ChoiceKeys {
    pub by: isize,
    pub enter: bool,
    pub right: bool,
    /// The pointer chooses nothing: the menu of a row is open, and the row stays lit.
    pub still: bool,
}

#[derive(Default)]
pub struct Choices {
    pub selected: Option<usize>,
    pub reveal: bool,
}

impl Choices {
    /// Passing None for a row inserts a divider. Only visible options are drawn.
    pub fn draw<'a>(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        area: Rect,
        count: usize,
        keys: ChoiceKeys,
        of: impl Fn(usize) -> Option<Choice<'a>>,
    ) -> Option<(usize, Rect)> {
        let mut picked = None;
        if keys.by != 0 {
            let mut at = self.selected.map_or(if keys.by > 0 { -1 } else { 0 }, |i| i as isize);
            for _ in 0..count {
                at = (at + keys.by.signum()).rem_euclid(count as isize);
                let i = at as usize;
                if of(i).is_some_and(|e| !e.disabled) {
                    self.selected = Some(i);
                    self.reveal = true;
                    break;
                }
            }
        }
        // Entering a popup from outside the window has no previous pointer for a delta. A list that opens under the
        // pointer, or that the keys move, keeps its row.
        let pointer = ui.ctx.input.pointer;
        let last = ui.make_id("choices-pointer");
        let moved = !keys.still && !self.reveal && pointer != ui.ctx.get::<Option<Vec2>>(last) && ui.pointer_in(area);
        ui.ctx.set(last, pointer);
        if moved {
            self.selected = None;
        }
        ui.in_rect("options", area, |ui| {
            ui.spacing = 0.;
            let noted = count > 0 && of(0).is_some_and(|first| first.note.is_some());
            if let (true, Some(row)) = (self.reveal, self.selected) {
                let (middle, all) = if noted {
                    let mut height = |i| match of(i).and_then(|e| e.note) {
                        Some(note) => note_of(ui, v, note, area.width()).size.y + NOTE_ROOM,
                        None => 32.,
                    };
                    let above = (0..row).map(&mut height).sum::<f32>();
                    (above + height(row) * 0.5, above + (row..count).map(&mut height).sum::<f32>())
                } else {
                    ((row as f32 + 0.5) * 32., count as f32 * 32.)
                };
                // Further than the end the list would slide back while somebody already clicks.
                let most = (all - area.height()).max(0.);
                restore_scroll_offset(ui, "choices", vec2(0., (middle - area.height() * 0.5).clamp(0., most)));
            }
            self.reveal = false;
            let mut rows = |ui: &mut Ui, range: std::ops::Range<usize>| {
                for i in range {
                    let entry = of(i);
                    let note = entry.as_ref().and_then(|e| e.note).map(|note| note_of(ui, v, note, area.width()));
                    let height = note.as_ref().map_or(32., |note| note.size.y + NOTE_ROOM);
                    let row = ui.allocate(vec2(area.width(), height));
                    let Some(entry) = entry else {
                        ui.painter().fill(rect(row.min.x, row.center().y, row.width(), 1.), 0., TINTED.base);
                        continue;
                    };
                    let r = ui.interact(ui.make_id(i), row, if entry.disabled { Sense::Hover } else { Sense::Click });
                    if moved && r.hovered && !entry.disabled {
                        self.selected = Some(i);
                    }
                    let selected = self.selected == Some(i);
                    if let Some(node) = ui.access(r.id, Role::MenuItem, row) {
                        node.label(entry.label);
                        node.disabled = entry.disabled;
                        node.selected = Some(selected);
                    }
                    let ground = if r.held { TINTED.press } else { TINTED.base };
                    crate::hover::row(ui, last, row, selected, 4., ground);
                    if selected && ui.ctx.key_focus().is_some() && !r.hovered {
                        ui.painter().stroke(row.shrink(1.), 4., 2., DARK.text);
                    }
                    let color = if entry.disabled {
                        DARK.icon_subdued
                    } else if entry.checked && note.is_none() {
                        *GREEN
                    } else {
                        DARK.text
                    };
                    let mut width = row.width() - 48.;
                    if let Some(hint) = entry.shortcut {
                        let text = v.text(ui, &crate::words::keys(hint), Text::Small);
                        let at = vec2(row.max.x - 12. - text.size.x, row.center().y - text.size.y / 2.);
                        ui.painter().text(at, &text, if entry.disabled { DARK.icon_subdued } else { DARK.subdued });
                        width -= text.size.x;
                        if v.marks.is_some() {
                            v.mark(ui, format!("menu-shortcut: {hint}"), Rect::from_min_size(at, text.size));
                        }
                    }
                    if let Some(note) = &note {
                        let label = v.fit(ui, entry.label, Text::Body, width.max(1.));
                        ui.painter().text(vec2(row.min.x + 12., row.min.y + 19. - label.size.y / 2.), &label, color);
                        let at = vec2(row.min.x + 12., row.min.y + 34.);
                        ui.painter().text(at, note, DARK.subdued);
                        v.mark(ui, "menu-note", Rect::from_min_size(at, note.size));
                    } else {
                        let label = v.fit(ui, entry.label, Text::Small, width.max(1.));
                        ui.painter().text(vec2(row.min.x + 12., row.center().y - label.size.y / 2.), &label, color);
                    }
                    let sub = entry.trailing == Some(Icon::ChevronRight);
                    if let Some(icon) = entry.trailing.or(entry.checked.then_some(Icon::Check)) {
                        let external = icon == Icon::ExternalLink;
                        let ink = if external || note.is_some() { DARK.subdued } else { color };
                        ui.painter().icon(vec2(row.max.x - 20., row.center().y), 16., icon, ink);
                    }
                    if v.marks.is_some() {
                        v.mark(ui, format!("menu-item: {}", entry.label), row);
                    }
                    if let Some(mark) = entry.mark {
                        v.mark(ui, mark, row);
                    }
                    if !entry.disabled
                        && (r.clicked
                            || (selected && (keys.enter || (keys.right && sub)))
                            || (sub && moved && r.hovered))
                    {
                        picked = Some((i, row));
                    }
                }
            };
            let list = ScrollArea::new().id("choices");
            if noted {
                list.show(ui, |ui| rows(ui, 0..count));
            } else {
                list.show_rows(ui, 32., count, rows);
            }
        });
        picked
    }
}

/// What a row with a note has besides the lines of the note.
const NOTE_ROOM: f32 = 44.;

fn note_of(ui: &mut Ui, v: &View, note: &str, width: f32) -> std::rc::Rc<rust_glass::text::TextLayout> {
    v.wrapped(ui, note, Text::Small, width - 56., 4)
}

/// A closed select shows the committed label. Opening it previews choices until Enter or click.
pub fn select(
    ui: &mut Ui,
    v: &mut View,
    id: impl std::hash::Hash,
    area: Rect,
    label: &str,
    options: &[&str],
    current: usize,
) -> Option<usize> {
    select_choices(
        ui,
        v,
        id,
        area,
        label,
        current,
        (options.len(), |i| Choice { label: options[i], checked: i == current, ..Default::default() }),
    )
}

/// Selectors with unavailable devices or a long list of languages can supply options on demand.
pub(crate) fn select_choices<'a>(
    ui: &mut Ui,
    v: &mut View,
    id: impl std::hash::Hash,
    area: Rect,
    label: &str,
    current: usize,
    options: (usize, impl Fn(usize) -> Choice<'a>),
) -> Option<usize> {
    select_in(ui, v, id, area, label, current, options, None)
}

fn open_key() -> Id {
    Id::new("select-open")
}

/// While a select shows its list, Escape belongs to the list and not to what is around it.
pub(crate) fn select_is_open(ctx: &mut Context) -> bool {
    ctx.get::<bool>(open_key())
}

/// The words of a select in Settings stand 0.24 px further apart. With an ellipsis when they are wider than `room`.
pub(crate) fn settings_value(
    ui: &mut Ui,
    v: &View,
    value: &str,
    room: Option<f32>,
) -> std::rc::Rc<rust_glass::text::TextLayout> {
    let style = Text::Small.style(v.narrow);
    let apart = 0.24 / style.size;
    let style = style.letter_spacing(apart);
    ui.layout_text(value, &room.map_or(style, |room| style.clamp_lines(room, 1)))
}

/// `quiet` is the ground of a select whose text and arrow are subdued, alone and under the pointer. When the two differ,
/// it is one of the settings page and lights up.
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_in<'a>(
    ui: &mut Ui,
    v: &mut View,
    id: impl std::hash::Hash,
    area: Rect,
    label: &str,
    current: usize,
    (count, option): (usize, impl Fn(usize) -> Choice<'a>),
    quiet: Option<[Color; 2]>,
) -> Option<usize> {
    let id = ui.make_id(id);
    let mut open: Option<Choices> = ui.ctx.take(id);
    let enabled = ui.enabled && !ui.inert && count > 0;
    if enabled {
        ui.focusable(id);
    }
    let mut keys = ChoiceKeys::default();
    let mut dismiss = false;
    if open.is_some() {
        ui.ctx.set(open_key(), false);
        let input = &mut ui.ctx.input;
        keys.by = isize::from(input.take_key(Key::Down)) - isize::from(input.take_key(Key::Up));
        keys.enter = input.take_key(Key::Enter) || input.take_key(Key::Space);
        dismiss = input.take_key(Key::Escape) || (!input.pressed && !ui.ctx.has_focus(id));
    }
    let r = ui.interact(id, area, if enabled { Sense::Click } else { Sense::Hover });
    let arrow_open =
        enabled && open.is_none() && r.focused && (ui.ctx.input.take_key(Key::Down) || ui.ctx.input.take_key(Key::Up));
    if enabled && (r.clicked || arrow_open) {
        if open.is_some() {
            dismiss = true;
        } else {
            ui.ctx.set_focus(Some(id));
            open = Some(Choices { selected: Some(current.min(count - 1)), reveal: true });
        }
    }
    let value = if current < count { option(current).label } else { "" };
    if let Some(node) = ui.access(id, Role::ComboBox, area) {
        node.label(label).value(value);
        node.disabled = !enabled;
        node.expanded = Some(open.is_some());
    }
    let lights = quiet.is_some_and(|[rest, lit]| rest != lit);
    let color = match quiet {
        _ if !enabled && lights => *crate::theme::INPUT_LINE,
        _ if !enabled => DARK.icon_subdued,
        _ if r.hovered && lights => DARK.text,
        Some(_) => DARK.subdued,
        None => DARK.text,
    };
    let back = if let Some([rest, lit]) = quiet {
        if enabled && r.hovered {
            lit
        } else {
            rest
        }
    } else if !enabled {
        TINTED.base
    } else if r.held {
        TINTED.press
    } else if r.hovered {
        TINTED.highlight
    } else {
        TINTED.base
    };
    ui.painter().fill(area, *radius::BASE, back);
    let (left, right) = if quiet.is_some() { (16., 20.) } else { (12., 16.) };
    let title = if lights {
        settings_value(ui, v, value, Some((area.width() - 63.).max(1.)))
    } else {
        v.fit(ui, value, Text::Small, area.width() - 44.)
    };
    ui.painter().text(vec2(area.min.x + left, area.center().y - title.size.y / 2.), &title, color);
    let sign = vec2(area.max.x - right, area.center().y);
    if quiet.is_some() {
        for x in [-3.5, 3.5] {
            ui.painter().line(sign + vec2(x, -1.75), sign + vec2(0., 1.75), 1.75, color);
        }
    } else {
        ui.painter().icon(sign, 12., Icon::ChevronDown, color);
    }
    if enabled {
        ui.focus_ring(id, area, *radius::BASE);
    }
    v.mark(ui, "select", area);
    let mut choices = open?;
    let screen = ui.ctx.screen.shrink(12.);
    let mut size = vec2(area.width().max(160.), (count as f32 * 32. + 16.).min(336.)).min(screen.size());
    // Rows with a note need room for their words. The list grows to the left then, away from the edge of the page.
    let mut left = area.min.x;
    if option(0).note.is_some() {
        size.x = area.width().max(328.).min(screen.width());
        let notes = (0..count).filter_map(|i| option(i).note);
        let tall: f32 = notes.map(|note| note_of(ui, v, note, size.x - 16.).size.y + NOTE_ROOM).sum();
        size.y = (tall + 16.).min(screen.height());
        left = area.max.x - size.x;
    }
    let y = if area.max.y + 4. + size.y <= screen.max.y { area.max.y + 4. } else { area.min.y - size.y - 4. };
    let panel = Rect::from_min_size(vec2(left, y), size).clamp_inside(screen);
    if ui.ctx.input.pressed && ui.ctx.input.pointer.is_some_and(|p| panel.contains(p)) {
        ui.ctx.set_focus(Some(id));
    }
    if !enabled || dismiss || (ui.ctx.pressed_outside(area) && ui.ctx.pressed_outside(panel)) {
        ui.ctx.request_repaint();
        return None;
    }
    let mut popup = popover(ui.ctx, id.with("list"), panel, ELEVATED.base);
    let result = choices.draw(&mut popup, v, panel.shrink(8.), count, keys, |i| Some(option(i)));
    if let Some((i, _)) = result {
        ui.ctx.set_focus(Some(id));
        ui.ctx.request_repaint();
        Some(i)
    } else {
        ui.ctx.set(id, Some(choices));
        ui.ctx.set(open_key(), true);
        None
    }
}
