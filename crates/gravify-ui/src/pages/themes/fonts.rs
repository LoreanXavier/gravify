//! The list of the fonts that are installed on this computer, in the editor of a theme.

use crate::theme::{Text, DARK, ELEVATED};
use crate::widgets::{self, Choice, ChoiceKeys, Choices};
use crate::words::t;
use crate::View;
use rust_glass::input::Key;
use rust_glass::prelude::*;

const WIDTH: f32 = 320.;
const FIELD: f32 = 40.;
const PAD: f32 = 8.;
/// Ten rows, and the half of one more says that the list goes on.
const ROWS: f32 = 10.5 * 32.;

/// The open list.
pub(super) struct List {
    /// What the program knew at its start. No file is read for it.
    all: Vec<String>,
    /// The places in `all` of those that have what is looked for.
    found: Vec<usize>,
    query: String,
    choices: Choices,
    /// The frame it was drawn in last. On another page it is gone.
    frame: u64,
}

impl List {
    pub fn open(ctx: &Context, now: &str) -> Self {
        let all = ctx.text.installed_families();
        let selected = all.iter().position(|name| name == now);
        let found = (0..all.len()).collect();
        let choices = Choices { selected, reveal: selected.is_some() };
        Self { all, found, query: String::new(), choices, frame: ctx.frame }
    }

    fn find(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.found = (0..self.all.len()).filter(|i| self.all[*i].to_lowercase().contains(&query)).collect();
        self.choices = Choices { selected: (!self.found.is_empty() && !query.is_empty()).then_some(0), reveal: true };
    }
}

/// Draws the list at `button`. It stays open after a choice, so that one font after the other can be tried.
pub(super) fn draw(ui: &mut Ui, v: &mut View, list: &mut Option<List>, button: Rect, now: &str) -> Option<String> {
    let state = list.as_mut()?;
    let screen = ui.ctx.screen.shrink(12.);
    let fresh = state.frame == ui.ctx.frame;
    let height = (FIELD + 3. * PAD + ROWS).min(screen.height());
    let below = button.max.y + 4. + height <= screen.max.y;
    let y = if below { button.max.y + 4. } else { button.min.y - 4. - height };
    let area = rect(button.min.x, y, WIDTH.min(screen.width()), height).clamp_inside(screen);
    let outside = !fresh && ui.ctx.pressed_outside(area) && ui.ctx.pressed_outside(button);
    if outside || ui.ctx.frame > state.frame + 1 || ui.ctx.input.take_key(Key::Escape) {
        *list = None;
        ui.ctx.request_repaint();
        return None;
    }
    state.frame = ui.ctx.frame;
    let input = &mut ui.ctx.input;
    let keys = ChoiceKeys {
        by: isize::from(input.take_key(Key::Down)) - isize::from(input.take_key(Key::Up)),
        enter: input.take_key(Key::Enter),
        ..Default::default()
    };
    let mut popup = widgets::popover(ui.ctx, Id::new("theme-fonts"), area, ELEVATED.base);
    let ui = &mut popup;
    v.mark(ui, "theme-fonts", area);
    let field = rect(area.min.x + PAD, area.min.y + PAD, area.width() - 2. * PAD, FIELD);
    let before = state.query.clone();
    let hint = t("Find a font");
    let r = widgets::field(ui, v, "theme-font-find", field, &mut state.query, hint, widgets::Field::FilterWithClear);
    ui.ctx.access_label(r.id, hint);
    v.mark(ui, "theme-font-find", field);
    if fresh {
        ui.ctx.set_focus(Some(r.id));
    }
    if state.query != before {
        state.find();
    }
    let rows = rect(field.min.x, field.max.y + PAD, field.width(), area.max.y - PAD - field.max.y - PAD);
    if state.found.is_empty() {
        let text = v.wrapped(ui, t("No installed font has this name."), Text::Small, rows.width() - 24., 3);
        ui.painter().text(rows.min + vec2(12., 8.), &text, DARK.subdued);
        v.mark(ui, "theme-font-none", rows);
        return None;
    }
    let List { all, found, choices, .. } = state;
    let option = |i: usize| {
        let name = &all[found[i]];
        Some(Choice { label: name, checked: name == now, ..Default::default() })
    };
    choices.draw(ui, v, rows, found.len(), keys, option).map(|(i, _)| all[found[i]].clone())
}
