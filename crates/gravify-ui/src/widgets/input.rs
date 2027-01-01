//! Plain editors keep rust-glass selection, IME, undo and caret behavior.
use crate::{
    motion,
    theme::{radius, Text, DARK, EDITOR, ELEVATED, INPUT, INPUT_LINE, LIBRARY_INPUT_SIZE, PLACEHOLDER, RAISED, TINTED},
    words::t,
    Icon, View,
};
use rust_glass::{accessibility::Role, prelude::*};
use std::hash::Hash;

#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    Text,
    Multiline,
    /// A field of the settings. Its ground is the same with and without the focus.
    Settings {
        secret: bool,
    },
    Filter,
    FilterWithClear,
    /// The filter of the sidebar, in the form font that was measured there.
    Library,
    Search {
        expanded: bool,
    },
    /// A large field of a form with a magnifier in front, the ground of the window behind it and a line around it.
    Form,
}

pub fn field(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    area: Rect,
    text: &mut String,
    hint: &str,
    kind: Field,
) -> Response {
    let boxed = kind == Field::Form;
    let search = boxed || matches!(kind, Field::Search { .. });
    let clearable = matches!(kind, Field::FilterWithClear | Field::Library);
    let filter = clearable || kind == Field::Filter;
    let over = ui.enabled && ui.pointer_in(area);
    let active = matches!(kind, Field::Search { expanded: true });
    let corner = if search && !boxed { area.height() / 2. } else { *radius::BASE };
    let settings = matches!(kind, Field::Settings { .. });
    let form = matches!(kind, Field::Text | Field::Multiline) || settings;
    let key = ui.make_id((&id, "typing"));
    let typing = ui.ctx.take::<bool>(key);
    let fill = if boxed {
        DARK.base
    } else if form && (typing || settings) {
        *INPUT
    } else if clearable {
        RAISED.highlight
    } else if !search {
        TINTED.base
    } else if active || over {
        ELEVATED.highlight
    } else {
        RAISED.base
    };
    ui.painter().fill(area, Corner::Circular(corner), fill);
    let mut focus = false;
    let input = if search {
        ui.painter().icon(
            area.min + Vec2::splat(24.),
            24.,
            Icon::Search,
            if !boxed && (over || active) { DARK.text } else { DARK.subdued },
        );
        // Reserve the browse action and the clear button. The editor has 14 px padding.
        let tail = if boxed {
            0.
        } else if text.is_empty() {
            42.
        } else {
            90.
        };
        // The editor gives its line another height than the hint, which would put the letters 1 px lower. It centers the
        // line and stands on whole pixels, so a field that ends earlier lifts it.
        let (hint, size) = (v.text(ui, "x", Text::Body), Text::Body.size(v.narrow));
        let typed = ui.layout_text("x", &rust_glass::text::TextStyle::new(size));
        let below = |height: f32, baseline: f32| baseline - height / 2.;
        let up = below((size * 1.28).ceil(), typed.baseline()) - below(hint.size.y, hint.baseline());
        // The hint of a form is drawn by the editor itself.
        let up = if boxed { 0. } else { up };
        rect(area.min.x + 34., area.min.y, (area.width() - 34. - tail).max(28.), area.height() - 2. * up)
    } else if filter {
        ui.painter().icon(vec2(area.min.x + 16., area.center().y), 16., Icon::Search, DARK.subdued);
        let lens = rect(area.min.x, area.min.y, area.width().min(28.), area.height());
        focus = ui.interact(ui.make_id((&id, "lens")), lens, Sense::Click).clicked;
        if clearable {
            rect(area.min.x - 4., area.min.y, (area.width() + 4.).max(96.), area.height())
        } else {
            rect(area.min.x + 20., area.min.y, (area.width() - 20.).max(1.), area.height())
        }
    } else if kind == Field::Multiline {
        rect(area.min.x - 5., area.min.y - 2., area.width() + 10., area.height() - 15.)
    } else {
        rect(area.min.x - 1., area.min.y - 1., area.width() + 2., area.height())
    };
    let style = if search { Text::Body } else { Text::Small };
    let r = ui.in_rect(id, input, |ui| {
        let theme = &mut ui.ctx.theme;
        let old = (theme.body_size, theme.control_height, theme.focus_ring, theme.accent);
        theme.body_size = if kind == Field::Library { LIBRARY_INPUT_SIZE } else { style.size(v.narrow) };
        theme.control_height = input.height();
        theme.focus_ring = false;
        theme.accent = DARK.text;
        let rows = if kind == Field::Multiline { 5 } else { 1 };
        let edit =
            TextEdit::new(text).plain().width(input.width()).hint(if search && !boxed { "" } else { hint }).rows(rows);
        let edit = if form {
            edit.hint_color(*PLACEHOLDER)
        } else if boxed {
            edit.hint_color(DARK.subdued)
        } else {
            edit
        };
        let edit = if kind == (Field::Settings { secret: true }) { edit.password() } else { edit };
        let r = if clearable {
            // Keep our magnifier stationary while the library search expands.
            ui.clip = ui.clip.intersect(area);
            ui.clip.min.x = ui.clip.min.x.max(area.min.x + 28.);
            ui.add(edit.search())
        } else {
            ui.add(edit)
        };
        let theme = &mut ui.ctx.theme;
        (theme.body_size, theme.control_height, theme.focus_ring, theme.accent) = old;
        r
    });
    if focus {
        ui.ctx.set_focus(Some(r.id));
    }
    if filter || search {
        if let Some(node) = ui.ctx.access_edit(r.id) {
            node.role = Role::SearchInput;
            node.label = hint.into();
            node.expanded = (search && !boxed).then_some(active);
        }
    }
    if boxed {
        let (line, color) = match (r.focused, over) {
            (true, _) => (2., DARK.text),
            (_, true) => (1., DARK.text),
            _ => (1., DARK.icon_subdued),
        };
        ui.painter().stroke(area.shrink(line / 2.), Corner::Circular(corner), line, color);
    } else if form {
        ui.ctx.access_label(r.id, hint);
        if r.focused != typing {
            ui.ctx.request_repaint();
        }
        ui.ctx.set(key, r.focused);
        if typing {
            ui.painter().stroke(area, Corner::Circular(corner), 1., *INPUT_LINE);
        }
    } else if ui.enabled && (active || ui.ctx.shows_focus(r.id) || (r.focused && !filter)) {
        ui.painter().stroke(area, Corner::Circular(corner), 2., DARK.text);
    } else if search && over {
        ui.painter().stroke(area, Corner::Circular(corner), 1., TINTED.base);
    }
    r
}

/// The name of a field stands on its upper edge while it is being edited.
pub(crate) fn field_label(ui: &mut Ui, v: &mut View, id: Id, area: Rect, label: &'static str) {
    let on = ui.ctx.has_focus(id);
    let shown = motion::fade(ui.ctx, id.with("label"), on, 200., motion::Curve::EASE);
    if shown > 0. {
        let text = v.text(ui, t(label), Text::MarginalBold);
        let at = vec2(area.min.x + 10., area.min.y - text.size.y / 2.);
        let opacity = ui.opacity;
        ui.opacity *= shown;
        ui.painter().fill(rect(at.x - text.size.x * 0.05, area.min.y - 1., text.size.x * 1.1, 2.), 0., *EDITOR);
        ui.painter().text(at, &text, DARK.subdued);
        ui.opacity = opacity;
        v.mark(ui, "field-label", Rect::from_min_size(at, text.size));
    }
}
