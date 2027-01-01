//! The Themes page: a small picture of every theme, its schemes as dots, and the editor for an own one.

use crate::theme::{radius, Text, DARK, GREEN, RAISED, SHADOW, TEXT_NEGATIVE};
use crate::widgets::solid as color;
use crate::widgets::{self, Fill, Size};
use crate::words::{put, t};
use crate::{motion, Icon, View};
use gravify_state::theme::{built_in, original, Colors, Intent, Notice, Resolved, Scheme, Theme};
use gravify_state::{Action, Setting, SettingsTask};
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;
use std::collections::HashMap;
use std::rc::Rc;

mod editor;
mod fonts;
mod own_picture;
mod thumbnail;

/// A theme and one of its schemes.
type Place = (String, String);

#[derive(Default)]
pub(crate) struct Local {
    /// Working out a scheme costs more than drawing it, so it is done once.
    looks: HashMap<Place, (Colors, Resolved)>,
    /// What the pointer is on, and since when.
    over: Option<Place>,
    since: f64,
    /// The first click on Delete asks for a second one.
    delete: Option<String>,
    editor: editor::Local,
}

const GAP: f32 = 16.;
const PAD: f32 = 10.;
/// Of a dot, from one to the next.
const PITCH: f32 = 22.;

pub(super) fn change(v: &mut View, intent: Intent) {
    v.act(Action::Set(Setting::Theme(intent)));
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    let mut state = std::mem::take(&mut v.local.themes);
    let mut over = None;
    widgets::scroll_page(ui, v, widgets::TopBar::default(), |ui, v| {
        let start = ui.next_pos();
        let available = ui.available_width().min(v.app.panels.main_width() as f32);
        let width = (available - 64.).clamp(1., 1240.);
        let left = start.x + (available - width) * 0.5;
        ui.space(32.);
        if let Some(draft) = v.app.look.draft.as_deref() {
            editor::draw(ui, v, left, width.min(860.), draft, &mut state.editor);
        } else {
            head(ui, v, left, width, &mut state);
            let own: Vec<&Theme> = v.app.settings.appearance.own.iter().collect();
            let (theirs, ours): (Vec<&Theme>, Vec<&Theme>) = built_in().iter().partition(|t| !t.credit.is_empty());
            for (title, themes) in [("Your themes", own), ("gravify", ours), ("After well-known looks", theirs)] {
                if !themes.is_empty() {
                    let at = vec2(left, ui.next_pos().y + 24.);
                    v.write(ui, at, t(title), Text::BodyBold, DARK.text);
                    ui.space(24. + 24. + 12.);
                    grid(ui, v, left, width, &themes, &mut state, &mut over);
                }
            }
        }
        ui.space(32.);
        v.mark(ui, "themes-page", rect(left, start.y, width, ui.next_pos().y - start.y));
    });
    preview(ui, v, &mut state, over);
    v.local.themes = state;
}

/// Shows what the pointer rests on, and goes back when it has left. A pointer that passes changes nothing.
fn preview(ui: &mut Ui, v: &mut View, state: &mut Local, over: Option<Place>) {
    let now = ui.ctx.time;
    if state.over != over {
        (state.over, state.since) = (over, now);
    }
    let look = &v.app.settings.appearance;
    let (id, scheme) = v.app.look.held.as_ref().map_or((&look.theme, &look.scheme), |(id, scheme)| (id, scheme));
    let shown = |(i, s): &&Place| i == id && look.find(i).is_some_and(|t| t.scheme(scheme).name == *s);
    let wanted = state.over.as_ref().filter(|over| !shown(over));
    if v.app.look.preview.as_ref() == wanted || v.app.look.draft.is_some() {
        return;
    }
    let left = if wanted.is_some() { motion::THEME_REST } else { motion::THEME_LEAVE } - (now - state.since);
    if left <= 0. {
        let wanted = wanted.cloned();
        change(v, Intent::Preview(wanted));
    } else {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
}

/// Says on every page that a theme is only looked at, until the user has decided. Returns the height it takes.
pub(crate) fn held_bar(ctx: &mut Context, v: &mut View) -> f32 {
    const HEIGHT: f32 = 56.;
    let id = Id::new("held-theme");
    let shown = motion::fade(ctx, id, v.app.look.held.is_some(), motion::ARRIVE_MS, motion::Curve::ENTER);
    let Some(held) = v.app.look.held.clone() else { return 0. };
    let screen = ctx.screen;
    let layer = ctx.layer(id, Order::Popover);
    let mut ui = Ui::new(ctx, layer, id, screen);
    ui.opacity = shown;
    let widths = ["Keep", "End preview"].map(|label| v.text(&mut ui, t(label), Text::SmallBold).size.x + 32.);
    let buttons = widths[0] + 8. + widths[1] + 2.;
    let name = v.app.settings.appearance.find(&held.0).map_or("", |theme| &theme.name);
    let room = (screen.width() - 32. - 16. - 24. - buttons - 12.).min(320.);
    let text = v.fit(&mut ui, &put("Preview of {0}", name), Text::Small, room);
    let width = 16. + text.size.x + 24. + buttons + 12.;
    let area = rect((screen.center().x - width / 2.).round(), screen.max.y - 108. - HEIGHT, width.ceil(), HEIGHT);
    // What lies below gets no click through it.
    ui.interact(id.with("ground"), area, Sense::Click);
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Label, area) {
        node.label(put("Preview of {0}", name));
    }
    ui.painter().shadow(area.translate(vec2(0., 4.)), *radius::CARD, 16., *SHADOW);
    ui.painter().fill(area, *radius::CARD, RAISED.highlight);
    ui.painter().text(vec2(area.min.x + 16., area.center().y - text.size.y / 2.), &text, DARK.text);
    v.mark(&ui, "held-theme", area);
    let at = vec2(area.max.x - 12. - buttons, area.center().y - 16.);
    let keep = widgets::button(&mut ui, v, "keep", at, t("Keep"), Fill::White, Size::Small);
    v.mark(&ui, "held-theme-keep", keep.rect);
    let end = vec2(at.x + widths[0] + 8., at.y);
    let end = widgets::button(&mut ui, v, "end", end, t("End preview"), Fill::Outline, Size::Small);
    v.mark(&ui, "held-theme-end", end.rect);
    if keep.clicked {
        change(v, Intent::Choose { theme: held.0, scheme: held.1 });
    } else if end.clicked {
        change(v, Intent::Hold(None));
    }
    HEIGHT + 12.
}

fn head(ui: &mut Ui, v: &mut View, left: f32, width: f32, state: &mut Local) {
    let look = &v.app.settings.appearance;
    let on = look.find(&look.theme).unwrap_or(original());
    let top = ui.next_pos().y;
    v.write(ui, vec2(left, top), t("Themes"), Text::TitleMedium, DARK.text);
    let hint = v.wrapped(
        ui,
        t("Rest on a theme to see the whole window in it. Preview takes it to the other pages. Click to keep it. The dots are its colors."),
        Text::Small,
        width,
        3,
    );
    ui.painter().text(vec2(left, top + 48.), &hint, DARK.subdued);
    ui.space(48. + hint.size.y + 16.);

    let own = on.is_own();
    let sure = state.delete.as_ref() == Some(&on.id);
    let mut buttons = vec![
        ("theme-edit", if own { "Edit" } else { "Make your own" }, Fill::White),
        ("theme-import", "Import", Fill::Outline),
        ("theme-export", "Export", Fill::Outline),
    ];
    if own {
        buttons.push(("theme-delete", if sure { "Delete it for good" } else { "Delete" }, Fill::Plain));
    }
    let mut at = vec2(left, ui.next_pos().y);
    for (mark, label, fill) in buttons {
        let r = widgets::button(ui, v, mark, at, t(label), fill, Size::Small);
        v.mark(ui, mark, r.rect);
        at.x = r.rect.max.x + 8.;
        if r.clicked {
            match mark {
                "theme-edit" => change(v, Intent::Edit),
                "theme-import" => v.act(Action::SettingsTask(SettingsTask::PickTheme)),
                "theme-export" => {
                    v.act(Action::SettingsTask(SettingsTask::SaveTheme { name: on.name.clone(), text: on.export() }));
                }
                _ if sure => change(v, Intent::Delete(on.id.clone())),
                _ => state.delete = Some(on.id.clone()),
            }
        }
    }
    ui.space(32. + 16.);
    let row = rect(left, ui.next_pos().y, width.min(420.), 32.);
    if switch(ui, v, "theme-from-cover", row, t("Accent from the playing cover"), look.from_cover) {
        change(v, Intent::FromCover(!look.from_cover));
    }
    ui.space(32.);
    if let Some(notice) = &v.app.look.notice {
        let (text, ink) = words(notice);
        let text = v.wrapped(ui, &text, Text::Small, width, 8);
        let at = vec2(left, ui.next_pos().y + 12.);
        ui.painter().text(at, &text, ink);
        v.mark(ui, "theme-notice", rect(at.x, at.y, text.size.x, text.size.y));
        ui.space(12. + text.size.y);
    }
}

fn words(notice: &Notice) -> (String, Color) {
    match notice {
        Notice::Failed(why) => (put("This file can't be used. {0}", crate::words::known(why)), *TEXT_NEGATIVE),
        Notice::Full => (t("There is no room for another theme of your own. Delete one first.").into(), *TEXT_NEGATIVE),
        Notice::Exported(file) => {
            (put("Saved as {0}. A picture of your own is not part of the file.", file), DARK.text)
        }
        Notice::Imported(found) => {
            let mut text = crate::words::count("{0} color scheme taken over.", "{0} color schemes taken over.", {
                found.theme.schemes.len() as u64
            });
            if !found.skipped.is_empty() {
                text += " ";
                text += &put("Left out because colors are missing: {0}.", &found.skipped.join(", "));
            }
            if found.spicetify {
                text += " ";
                text +=
                    t("What the theme does in its user.css can't be taken over: fonts, sizes, moved or hidden parts, \
                           animations and pictures. The editor has settings for most of that.");
            }
            (text, DARK.text)
        }
    }
}

/// A line with a switch at its right end. Returns whether it was clicked.
fn switch(ui: &mut Ui, v: &mut View, id: &'static str, row: Rect, label: &str, on: bool) -> bool {
    let text = v.fit(ui, label, Text::Small, row.width() - 60.);
    ui.painter().text(vec2(row.min.x, row.center().y - text.size.y * 0.5), &text, DARK.text);
    let clicked = widgets::switch(ui, v, id, vec2(row.max.x, row.center().y), on);
    ui.ctx.access_label(ui.make_id(id), label);
    v.mark(ui, id, rect(row.max.x - 42., row.center().y - 12., 42., 24.));
    clicked
}

fn grid(
    ui: &mut Ui,
    v: &mut View,
    left: f32,
    width: f32,
    themes: &[&Theme],
    state: &mut Local,
    over: &mut Option<Place>,
) {
    let columns = ((width + GAP) / (220. + GAP)).floor().clamp(1., 5.);
    let w = ((width + GAP) / columns - GAP).floor();
    let picture = ((w - 2. * PAD) * 0.6).round();
    let dots = ((w - 2. * PAD + PITCH - 16.) / PITCH).floor().max(1.) as usize;
    for row in themes.chunks(columns as usize) {
        let most = row.iter().map(|t| if t.schemes.len() > 1 { t.schemes.len().div_ceil(dots) } else { 0 }).max();
        let abouts: Vec<_> = row.iter().map(|theme| about(ui, v, theme, w - 2. * PAD)).collect();
        // Two lines, and one more where a translation is longer.
        let words = abouts.iter().map(|a| a.size.y).fold(34., f32::max) - 34.;
        let height = PAD + picture + 10. + 22. + 32. + words + 18. + 6. + most.unwrap_or(0) as f32 * PITCH + PAD;
        let top = ui.next_pos().y;
        for (i, (theme, about)) in row.iter().zip(&abouts).enumerate() {
            let area = rect(left + i as f32 * (w + GAP), top, w, height);
            if area.intersect(ui.clip).is_positive() {
                card(ui, v, area, picture, dots, theme, about, words, state, over);
            }
        }
        ui.space(height + GAP);
    }
}

fn resolved(state: &mut Local, theme: &Theme, scheme: &Scheme) -> Resolved {
    let place = (theme.id.clone(), scheme.name.clone());
    match state.looks.get(&place) {
        Some((colors, all)) if *colors == scheme.colors => *all,
        _ => {
            let all = scheme.colors.resolve(None);
            state.looks.insert(place, (scheme.colors.clone(), all));
            all
        }
    }
}

fn about(ui: &mut Ui, v: &View, theme: &Theme, width: f32) -> Rc<TextLayout> {
    let words = crate::words::known(&theme.about);
    v.wrapped(ui, words, Text::Marginal, width, if words == theme.about { 2 } else { 3 })
}

#[allow(clippy::too_many_arguments)]
fn card(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    picture: f32,
    dots: usize,
    theme: &Theme,
    about: &Rc<TextLayout>,
    more: f32,
    state: &mut Local,
    over: &mut Option<Place>,
) {
    let look = &v.app.settings.appearance;
    let on = look.theme == theme.id;
    // A theme that is on shows its chosen scheme, one under the pointer the scheme it is seen in.
    let seen = v
        .app
        .look
        .preview
        .as_ref()
        .or(v.app.look.held.as_ref())
        .filter(|(id, _)| *id == theme.id)
        .map(|(_, scheme)| scheme.as_str());
    let scheme = theme.scheme(seen.unwrap_or(if on { &look.scheme } else { "" }));
    let choose = |v: &mut View, scheme: &Scheme| {
        change(v, Intent::Choose { theme: theme.id.clone(), scheme: scheme.name.clone() });
    };

    let id = ui.make_id(("theme", &theme.id));
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
        node.label(&theme.name);
        node.selected = Some(on);
    }
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let focused = ui.ctx.shows_focus(id);
    if ui.pointer_in(area) && ui.enabled || focused {
        *over = Some((theme.id.clone(), scheme.name.clone()));
    }
    if r.clicked {
        choose(v, scheme);
    }
    let corner = *radius::CARD;
    let ground = if r.hovered { RAISED.highlight } else { RAISED.base };
    ui.painter().fill(area, corner, ground);
    if on || focused {
        ui.painter().stroke(area, corner, 2., if on { *GREEN } else { DARK.text });
    }
    v.mark(ui, format!("theme:{}", theme.id), area);

    let x = area.min.x + PAD;
    let w = area.width() - 2. * PAD;
    let small = rect(x, area.min.y + PAD, w, picture);
    let all = resolved(state, theme, scheme);
    thumbnail::draw(ui, small, &theme.style, &all, (corner - 2.).max(2.));
    if on {
        let center = vec2(small.max.x - 9., small.max.y + 19.);
        ui.painter().fill(Rect::from_center_size(center, Vec2::splat(18.)), 9., *GREEN);
        ui.painter().icon(center, 11., Icon::Check, crate::theme::ACCENT.text);
    }

    let place = (theme.id.clone(), scheme.name.clone());
    if v.app.look.held.as_ref() != Some(&place) && !(on && scheme.name == theme.scheme(&look.scheme).name) {
        // It is there for the keyboard too, and seen only when it can be used.
        let opacity = ui.opacity;
        let key = ("hold", &theme.id);
        let near = ui.enabled && ui.pointer_in(area) || focused || ui.ctx.shows_focus(ui.make_id(key));
        ui.opacity *= if near { 1. } else { 0. };
        let r = widgets::button(ui, v, key, small.min + Vec2::splat(6.), t("Preview"), Fill::White, Size::Small);
        ui.opacity = opacity;
        v.mark(ui, format!("theme-preview:{}", theme.id), r.rect);
        if r.clicked {
            change(v, Intent::Hold(Some(place)));
        }
    }

    // A ready one becomes a copy of the user's own, see `Intent::Edit`. The chosen theme always shows that it can be
    // changed, the others when they are looked at.
    let key = ("edit", &theme.id);
    let near = on || ui.enabled && ui.pointer_in(area) || focused || ui.ctx.shows_focus(ui.make_id(key));
    let opacity = ui.opacity;
    ui.opacity *= if near { 1. } else { 0. };
    let at = vec2(small.min.x + 6., small.max.y - 6. - 32.);
    let r = widgets::button(ui, v, key, at, t("Edit"), Fill::White, Size::Small);
    ui.opacity = opacity;
    v.mark(ui, format!("theme-edit:{}", theme.id), r.rect);
    if r.clicked {
        if !on || theme.scheme(&look.scheme).name != scheme.name {
            choose(v, scheme);
        }
        change(v, Intent::Edit);
    }

    let mut y = small.max.y + 10.;
    let line = |ui: &mut Ui, v: &View, text: &str, style: Text, ink: Color, y: f32| {
        let text = v.fit(ui, text, style, if on { w - 24. } else { w });
        ui.painter().text(vec2(x, y), &text, ink);
    };
    line(ui, v, &theme.name, Text::SmallBold, DARK.text, y);
    y += 22.;
    ui.painter().text(vec2(x, y), about, DARK.subdued);
    y += 36. + more;
    // With more than one scheme the name says which one is seen. A credit goes before that.
    let below = if theme.credit.is_empty() { &scheme.name } else { &theme.credit };
    line(ui, v, below, Text::Marginal, DARK.icon_subdued, y);
    y += 18. + 2.;
    if theme.schemes.len() < 2 {
        return;
    }
    for (i, one) in theme.schemes.iter().enumerate() {
        let center = vec2(x + 8. + (i % dots) as f32 * PITCH, y + 8. + (i / dots) as f32 * PITCH);
        let around = Rect::from_center_size(center, Vec2::splat(PITCH));
        let id = ui.make_id(("scheme", &theme.id, &one.name));
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, around) {
            node.label(&one.name);
            node.selected = Some(on && one.name == theme.scheme(&look.scheme).name);
        }
        ui.focusable(id);
        let r = ui.interact(id, around, Sense::Click);
        let focused = ui.ctx.shows_focus(id);
        if r.hovered || focused {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            *over = Some((theme.id.clone(), one.name.clone()));
        }
        if r.clicked {
            choose(v, one);
        }
        thumbnail::dot(ui, center, &one.colors);
        if one.name == scheme.name {
            ui.painter().stroke(Rect::from_center_size(center, Vec2::splat(20.)), 10., 1.5, DARK.text);
        }
        if focused {
            ui.painter().stroke(around.expand(1.), 12., 2., DARK.text);
        }
        v.tip(ui, &r, &one.name);
        v.mark(ui, format!("scheme:{}:{}", theme.id, one.name), around);
    }
}
