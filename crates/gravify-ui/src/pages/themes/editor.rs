//! The editor of an own theme. It has no picture of its own: the whole window shows every step at once.

use super::{change, color, fonts, own_picture, switch};
use crate::theme::{font_found, from_hsv as whole, hsv as parts, Found, Text, DARK, TEXT_NEGATIVE};
use crate::widgets::{self, Fill, Size, Slider};
use crate::words::{percent, put, t};
use crate::View;
use gravify_model::RgbColor;
use gravify_state::theme::{
    mix, Backdrop, Colors, Density, Font, Handle, Hex, Intent, MenuButton, OpenMark, Panels, PlayShape, PlayerBar,
    PlayingSign, Progress, Sidebar, Theme, Tone,
};
use gravify_state::{Action, SettingsTask};
use rust_glass::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Role {
    Window,
    Panel,
    Text,
    #[default]
    Accent,
    Glow,
}

const ROLES: [(Role, &str); 5] = [
    (Role::Accent, "Accent"),
    (Role::Window, "Background"),
    (Role::Panel, "Panels"),
    (Role::Text, "Text"),
    (Role::Glow, "Gradient"),
];

#[derive(Default)]
pub(crate) struct Local {
    /// The draft these belong to.
    theme: String,
    /// As typed. The theme itself has it without the space at its end.
    name: String,
    role: Role,
    /// Hue, strength and brightness of the color. Gray has no hue and black no strength, so the color alone would lose
    /// them on the way.
    parts: [f32; 3],
    hex: String,
    /// The list of installed fonts, while it is open.
    fonts: Option<fonts::List>,
}

impl Role {
    fn read(self, c: &Colors) -> RgbColor {
        match self {
            Role::Window => c.window.0,
            Role::Panel => c.panel.0,
            Role::Text => c.text.0,
            Role::Accent => c.accent.0,
            Role::Glow => c.glow.map_or(mix(c.window.0, c.accent.0, 0.35), |g| g.0),
        }
    }

    /// Colors that go with this one follow it, so that five are enough for a whole theme.
    fn write(self, c: &mut Colors, new: RgbColor) {
        match self {
            Role::Window => c.window = Hex(new),
            Role::Accent => c.accent = Hex(new),
            Role::Glow => c.glow = Some(Hex(new)),
            Role::Panel => c.panel = Hex(new),
            Role::Text => c.text = Hex(new),
        }
        if matches!(self, Role::Panel | Role::Text) {
            let (panel, text) = (c.panel.0, c.text.0);
            c.raised = Hex(mix(panel, text, 0.07));
            c.hover = Hex(mix(panel, text, 0.13));
            c.subdued = Hex(mix(text, panel, 0.3));
            (c.sidebar, c.sidebar_text, c.player, c.line) = (None, None, None, None);
        }
    }
}

const ROW: f32 = 44.;
const LABEL: f32 = 190.;

pub(super) fn draw(ui: &mut Ui, v: &mut View, left: f32, width: f32, draft: &Theme, state: &mut Local) {
    let mut theme = draft.clone();
    // The app keeps the scheme it was opened with, so the one that is seen is the one that is edited.
    let shown = v.app.theme().1.name.clone();
    let at = theme.schemes.iter().position(|s| s.name == shown).unwrap_or(0);
    if state.theme != theme.id {
        let look = &v.app.settings.appearance;
        let name = match look.find(&look.theme) {
            // Only until somebody gives it a name: a theme from the last time may have one.
            Some(source) if theme.is_unnamed_copy_of(source) => put("My {0}", &source.name),
            _ => theme.name.clone(),
        };
        if name != theme.name {
            change(v, Intent::Called(name.clone()));
        }
        *state = Local { theme: theme.id.clone(), name, ..Local::default() };
    }

    let top = ui.next_pos().y;
    v.write(ui, vec2(left, top), t("Edit theme"), Text::TitleMedium, DARK.text);
    let hint = t("Every change is seen in the whole window at once.");
    let hint = v.wrapped(ui, hint, Text::Small, width, 3);
    ui.painter().text(vec2(left, top + 48.), &hint, DARK.subdued);
    ui.space(48. + hint.size.y + 16.);

    let row = rect(left, ui.next_pos().y, width, 40.);
    let field = rect(left, row.min.y, (width - 250.).clamp(80., 360.), 40.);
    let r = widgets::field(ui, v, "theme-name", field, &mut state.name, t("Name"), widgets::Field::Text);
    ui.ctx.access_label(r.id, t("Name"));
    v.mark(ui, "theme-name", field);
    theme.name.clone_from(&state.name);
    let mut x = field.max.x + 12.;
    for (mark, label, fill) in [
        ("theme-save", "Save", Fill::Green),
        ("theme-discard", "Cancel", Fill::Outline),
        ("theme-draft-export", "Export", Fill::Plain),
    ] {
        let r = widgets::button(ui, v, mark, vec2(x, row.min.y + 4.), t(label), fill, Size::Small);
        v.mark(ui, mark, r.rect);
        x = r.rect.max.x + 8.;
        if !r.clicked {
            continue;
        }
        match mark {
            "theme-save" => {
                change(v, Intent::Draft(Box::new(theme.clone())));
                change(v, Intent::Save);
            }
            "theme-discard" => change(v, Intent::Discard),
            _ => {
                v.act(Action::SettingsTask(SettingsTask::SaveTheme { name: draft.name.clone(), text: draft.export() }))
            }
        }
        if mark != "theme-draft-export" {
            state.theme.clear();
            return;
        }
    }
    ui.space(40.);

    heading(ui, v, left, "Colors");
    colors(ui, v, left, width, &mut theme.schemes[at].colors, state);

    let style = &mut theme.style;
    heading(ui, v, left, "Behind the panels");
    if let Some(new) = choices(ui, v, left, width, "Background", Backdrop::ALL, Backdrop::label, style.backdrop) {
        style.backdrop = new;
        if new == Backdrop::Playing {
            // The light belongs beside the panels, not behind text.
            style.clear = style.clear.min(0.1);
        } else if new != Backdrop::Plain && style.clear < 0.05 {
            style.clear = 0.3;
        }
        if new == Backdrop::Picture && style.picture.is_empty() {
            v.act(Action::SettingsTask(SettingsTask::PickBackdrop));
        }
    }
    if style.backdrop == Backdrop::Picture {
        let row = label(ui, v, left, width, "Picture");
        let name = std::path::Path::new(&style.picture).file_name().unwrap_or_default().to_string_lossy();
        let r = widgets::button(
            ui,
            v,
            "theme-picture",
            vec2(row.min.x, row.min.y + 6.),
            t("Choose"),
            Fill::Outline,
            Size::Small,
        );
        v.mark(ui, "theme-picture", r.rect);
        let name = v.fit(ui, &name, Text::Small, (row.max.x - r.rect.max.x - 12.).max(1.));
        ui.painter().text(vec2(r.rect.max.x + 12., row.center().y - name.size.y * 0.5), &name, DARK.subdued);
        if r.clicked {
            v.act(Action::SettingsTask(SettingsTask::PickBackdrop));
        }
        own_picture::draw(ui, v, left, width, style);
    }
    if style.backdrop != Backdrop::Plain {
        number(ui, v, left, width, "See-through panels", &mut style.clear, 0.9, "%");
    }
    if let Some(light) = v.local.look.light_behind_dark().filter(|_| style.backdrop == Backdrop::Picture) {
        let text = match light {
            true => "A light picture shows best behind a light theme.",
            false => "A dark picture shows best behind a dark theme.",
        };
        note(ui, v, left, width, "theme-picture-note", t(text), DARK.subdued);
    }
    if matches!(style.backdrop, Backdrop::Cover | Backdrop::Picture) {
        number(ui, v, left, width, "Blur", &mut style.blur, 1., "%");
    }
    number(ui, v, left, width, "Cover color on pages", &mut style.tint, 1., "%");

    heading(ui, v, left, "Shape");
    number(ui, v, left, width, "Space between panels", &mut style.gap, 24., "");
    number(ui, v, left, width, "Corners of panels", &mut style.panel_radius, 32., "");
    if number(ui, v, left, width, "Corners of cards", &mut style.card_radius, 24., "") {
        style.control_radius = (style.card_radius * 0.67).round().min(16.);
    }
    number(ui, v, left, width, "Corners of covers", &mut style.cover_radius, 28., "");
    if let Some(new) = choices(ui, v, left, width, "Panels", Panels::ALL, Panels::label, style.panels) {
        style.panels = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Player", PlayerBar::ALL, PlayerBar::label, style.player) {
        style.player = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Library", Sidebar::ALL, Sidebar::label, style.sidebar) {
        style.sidebar = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Rows", Density::ALL, Density::label, style.density) {
        style.density = new;
    }
    font(ui, v, left, width, &mut style.font, &mut style.font_family, &mut state.fonts);
    if let Some(new) = choices(ui, v, left, width, "Play button", PlayShape::ALL, PlayShape::label, style.play_shape) {
        style.play_shape = new;
    }
    if let Some(new) =
        choices(ui, v, left, width, "What plays", PlayingSign::ALL, PlayingSign::label, style.playing_sign)
    {
        style.playing_sign = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Menu button", MenuButton::ALL, MenuButton::label, style.menu_button)
    {
        style.menu_button = new;
    }
    let row = rect(left, ui.next_pos().y, width.min(LABEL.min(width * 0.4) + 42.), ROW);
    if switch(ui, v, "theme-animated", row, t("Change smoothly"), style.animated) {
        style.animated = !style.animated;
    }
    ui.space(ROW);

    heading(ui, v, left, "Line and light");
    if let Some(new) = choices(ui, v, left, width, "Progress line", Progress::ALL, Progress::label, style.progress) {
        style.progress = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Handle", Handle::ALL, Handle::label, style.handle) {
        style.handle = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Shortcuts", Tone::ALL, Tone::label, style.shortcuts) {
        style.shortcuts = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Open page", OpenMark::ALL, OpenMark::label, style.open_mark) {
        style.open_mark = new;
    }
    if let Some(new) = choices(ui, v, left, width, "Color of the open page", Tone::ALL, Tone::label, style.open_row) {
        style.open_row = new;
    }

    if theme.clone().tidy() != *draft {
        change(v, Intent::Draft(Box::new(theme)));
    }
}

fn heading(ui: &mut Ui, v: &mut View, left: f32, text: &'static str) {
    ui.space(24.);
    v.write(ui, vec2(left, ui.next_pos().y), t(text), Text::BodyBold, DARK.text);
    ui.space(32.);
}

/// A row with a label in front. Returns the room behind it.
pub(super) fn label(ui: &mut Ui, v: &mut View, left: f32, width: f32, text: &'static str) -> Rect {
    let row = rect(left, ui.next_pos().y, width, ROW);
    let side = LABEL.min(width * 0.4);
    let text = v.fit(ui, t(text), Text::Small, side - 12.);
    ui.painter().text(vec2(left, row.center().y - text.size.y * 0.5), &text, DARK.subdued);
    ui.space(ROW);
    rect(left + side, row.min.y, width - side, ROW)
}

/// A line below a row, where the controls begin.
pub(super) fn note(ui: &mut Ui, v: &mut View, left: f32, width: f32, mark: &str, text: &str, ink: Color) {
    let side = LABEL.min(width * 0.4);
    let text = v.wrapped(ui, text, Text::Small, width - side, 3);
    let at = vec2(left + side, ui.next_pos().y);
    ui.painter().text(at, &text, ink);
    v.mark(ui, mark, Rect::from_min_size(at, text.size));
    ui.space(text.size.y + 12.);
}

/// Returns whether it changed. A share is shown in percent.
#[allow(clippy::too_many_arguments)]
fn number(
    ui: &mut Ui,
    v: &mut View,
    left: f32,
    width: f32,
    name: &'static str,
    value: &mut f32,
    most: f32,
    unit: &str,
) -> bool {
    let row = label(ui, v, left, width, name);
    let share = unit == "%";
    let step = if share { 0.05 } else { 1. };
    let area = rect(row.min.x, row.center().y - 8., (row.width() - 60.).clamp(1., 320.), 16.);
    let id = ui.make_id(("theme-number", name));
    let slider = Slider {
        label: t(name),
        value: f64::from(*value),
        max: f64::from(most),
        step,
        enabled: true,
        highlight: false,
    };
    let slide = slider.draw(ui, v, id, area);
    v.mark(ui, format!("theme-number:{name}"), area);
    let new = slide.preview.or(slide.keyboard).map(|new| {
        let fine = if share { 0.01 } else { 1. };
        ((new as f32 / fine).round() * fine).clamp(0., most)
    });
    let changed = new.is_some_and(|new| (new - *value).abs() > 1e-4);
    *value = new.unwrap_or(*value);
    let text = if share { percent((*value * 100.).round()) } else { format!("{:.0}", *value) };
    v.write(ui, vec2(area.max.x + 16., row.center().y - 10.), &text, Text::Small, DARK.text);
    changed
}

/// The fonts that gravify names, and behind them any other that is installed.
fn font(
    ui: &mut Ui,
    v: &mut View,
    left: f32,
    width: f32,
    font: &mut Font,
    family: &mut String,
    list: &mut Option<fonts::List>,
) {
    let on = family.is_empty().then_some(*font);
    let (new, mut at, row) = chips(ui, v, left, width, "Font", Font::ALL, Font::label, on);
    if let Some(new) = new {
        (*font, *list) = (new, None);
        family.clear();
    }
    let other = if family.is_empty() { t("Other font") } else { family.as_str() };
    let most = (row.width() - 24.).clamp(1., 240.);
    let mut label = other.to_owned();
    while v.text(ui, &label, Text::Small).size.x > most && label.chars().count() > 2 {
        label.truncate(label.trim_end_matches('…').char_indices().next_back().map_or(0, |(at, _)| at));
        label.push('…');
    }
    let wide = v.text(ui, &label, Text::Small).size.x + 24.;
    if at.x > row.min.x && at.x + wide > row.max.x {
        at = vec2(row.min.x, at.y + 40.);
        ui.space(40.);
    }
    let r = widgets::chip(ui, v, "theme-font-other", at, &label, !family.is_empty());
    v.mark(ui, "theme-font-other", r.rect);
    if r.clicked {
        *list = if list.is_some() { None } else { Some(fonts::List::open(ui.ctx, family)) };
    }
    if let Some(new) = fonts::draw(ui, v, list, r.rect, family) {
        *family = new;
    }
    let note = match font_found(ui.ctx, family) {
        Found::Yes => return,
        Found::Missing => "{0} is not installed on this PC. gravify uses its own font instead.",
        Found::NoLetters => "{0} has no letters. gravify uses its own font instead.",
    };
    let note = v.wrapped(ui, &put(note, family), Text::Marginal, row.width(), 3);
    let at = vec2(row.min.x, ui.next_pos().y);
    ui.painter().text(at, &note, *TEXT_NEGATIVE);
    v.mark(ui, "theme-font-note", Rect::from_min_size(at, note.size));
    ui.space(note.size.y + 8.);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn choices<T: Copy + PartialEq + std::fmt::Debug>(
    ui: &mut Ui,
    v: &mut View,
    left: f32,
    width: f32,
    name: &'static str,
    all: &[T],
    words: fn(T) -> &'static str,
    on: T,
) -> Option<T> {
    chips(ui, v, left, width, name, all, words, Some(on)).0
}

/// Returns what was clicked, where another one would stand, and the room of the row.
#[allow(clippy::too_many_arguments)]
fn chips<T: Copy + PartialEq + std::fmt::Debug>(
    ui: &mut Ui,
    v: &mut View,
    left: f32,
    width: f32,
    name: &'static str,
    all: &[T],
    words: fn(T) -> &'static str,
    on: Option<T>,
) -> (Option<T>, Vec2, Rect) {
    let row = label(ui, v, left, width, name);
    let mut at = vec2(row.min.x, row.min.y + 6.);
    let mut new = None;
    for &one in all {
        let wide = v.text(ui, t(words(one)), Text::Small).size.x + 24.;
        if at.x > row.min.x && at.x + wide > row.max.x {
            at = vec2(row.min.x, at.y + 40.);
            ui.space(40.);
        }
        let mark = format!("theme-choice:{name}:{one:?}");
        let r = widgets::chip(ui, v, &mark, at, t(words(one)), Some(one) == on);
        v.mark(ui, mark, r.rect);
        at.x = r.rect.max.x + 8.;
        if r.clicked && Some(one) != on {
            new = Some(one);
        }
    }
    (new, at, row)
}

fn colors(ui: &mut Ui, v: &mut View, left: f32, width: f32, colors: &mut Colors, state: &mut Local) {
    let row = rect(left, ui.next_pos().y, width, 56.);
    let mut x = left;
    for (role, name) in ROLES {
        let text = v.text(ui, t(name), Text::Marginal);
        let wide = text.size.x.max(24.) + 20.;
        let center = vec2(x + text.size.x.max(24.) * 0.5, row.min.y + 14.);
        let r =
            widgets::swatch(ui, ("theme-role", role), center, color(role.read(colors)), role == state.role, t(name));
        v.mark(ui, format!("theme-role:{role:?}"), r.rect);
        if role == state.role {
            ui.painter().stroke(r.rect.expand(3.), 15., 2., DARK.text);
        }
        let ink = if role == state.role { DARK.text } else { DARK.subdued };
        ui.painter().text(vec2(center.x - text.size.x * 0.5, row.min.y + 34.), &text, ink);
        if r.clicked {
            state.role = role;
            state.hex.clear();
        }
        x += wide;
    }
    ui.space(56. + 8.);

    let role = state.role;
    let now = role.read(colors);
    if whole(state.parts) != now {
        state.parts = parts(now);
    }
    let mut new = state.parts;
    for (i, name) in ["Hue", "Strength", "Brightness"].into_iter().enumerate() {
        // What the slider leads to lies under it.
        let row = rect(left + LABEL.min(width * 0.4), ui.next_pos().y, width, ROW);
        let ramp = rect(row.min.x, row.center().y + 9., (width - LABEL.min(width * 0.4) - 60.).clamp(1., 320.), 3.);
        let stops: Vec<(f32, Color)> = (0..=6)
            .map(|n| {
                let part = n as f32 / 6.;
                let mut at = if i == 0 { [0., 0.8, 0.9] } else { state.parts };
                at[i] = part;
                (part, color(whole(at)))
            })
            .collect();
        ui.painter().linear_gradient(ramp, 1.5, vec2(0., 0.), vec2(1., 0.), &stops);
        number(ui, v, left, width, name, &mut new[i], 1., "%");
    }
    let row = label(ui, v, left, width, "Color code");
    let area = rect(row.min.x, row.min.y + 4., 120., 36.);
    let shown = format!("#{:06x}", now.to_u32());
    let focused = ui.ctx.focused() == Some(ui.make_id("theme-hex"));
    if !focused || state.hex.is_empty() {
        state.hex.clone_from(&shown);
    }
    let before = state.hex.clone();
    widgets::field(ui, v, "theme-hex", area, &mut state.hex, "#1ed760", widgets::Field::Text);
    v.mark(ui, "theme-hex", area);
    let typed = state.hex.trim().trim_start_matches('#').to_owned();
    let fits = typed.len() == 6 && typed.bytes().all(|b| b.is_ascii_hexdigit());
    let note = if fits {
        t("Text and signs that would be hard to see are adjusted by gravify.")
    } else {
        t("Six digits from 0 to f.")
    };
    let note = v.fit(ui, note, Text::Marginal, (row.max.x - area.max.x - 12.).max(1.));
    let ink = if fits { DARK.subdued } else { *TEXT_NEGATIVE };
    ui.painter().text(vec2(area.max.x + 12., area.center().y - note.size.y * 0.5), &note, ink);

    if state.hex != before {
        if let Some(typed) = RgbColor::from_hex(&typed).filter(|_| fits) {
            state.parts = parts(typed);
            role.write(colors, typed);
        }
    } else if new != state.parts {
        state.parts = new;
        state.hex.clear();
        role.write(colors, whole(new));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_survives_its_parts() {
        for n in [0x000000, 0xffffff, 0x1ed760, 0xff0000, 0x00ffff, 0x123456, 0xfedcba, 0x808080] {
            let c = RgbColor::from_u32(n);
            assert_eq!(whole(parts(c)), c, "{n:06x}");
        }
        assert_eq!(whole([1. / 3., 1., 1.]), RgbColor::from_u32(0x00ff00));
    }

    #[test]
    fn colors_that_belong_together_follow() {
        let mut c = gravify_state::theme::original().schemes[0].colors.clone();
        c.sidebar = Some(Hex::new(0xff00ff));
        Role::Panel.write(&mut c, RgbColor::from_u32(0xf4f0e8));
        Role::Text.write(&mut c, RgbColor::from_u32(0x201c18));
        assert_eq!(c.sidebar, None);
        assert!(gravify_state::theme::contrast(c.subdued.0, c.panel.0) >= 4.5);
        assert!(gravify_state::theme::contrast(c.raised.0, c.panel.0) < 1.4);
    }
}
