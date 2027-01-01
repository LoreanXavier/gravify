use super::*;
use crate::shell::{hit, slider};
use crate::theme::{shell::TRACK, DISABLED};
use crate::widgets::eye::{self, Line, Rail};
use std::time::Duration;

#[allow(clippy::too_many_arguments)]
pub(super) fn button(
    ui: &mut Ui,
    v: &mut View,
    center: Vec2,
    id: &'static str,
    icon: Icon,
    label: &str,
    enabled: bool,
    on: bool,
) -> bool {
    let caption = matches!(id, "miniplayer-close" | "miniplayer-settings-button" | "miniplayer-lyrics");
    let play = id == "control-button-playpause";
    let size = if caption { 24.0 } else { 32.0 };
    let area = Rect::from_center_size(center, Vec2::splat(size));
    let r = hit(ui, v, id, area, enabled, label);
    let mut color = if on { *GREEN } else { DARK.text };
    if !enabled {
        color = color.alpha(DISABLED);
    }
    if play && theme::grave().plays {
        let sign = widgets::player_sign(ui.ctx, r.id, icon == Icon::Pause, r.hovered, &v.local.cues);
        widgets::paint_play(&mut ui.painter(), area, 0.5, sign, color, theme::LIGHT.text);
        widgets::focus_play(ui, &r, area);
        return r.clicked;
    }
    if play {
        ui.painter().fill(area, size * 0.5, color);
        color = if on { theme::ACCENT.text } else { theme::LIGHT.text };
    } else if r.hovered && enabled {
        ui.painter().fill(area, size * 0.5, theme::TINTED.highlight);
    }
    ui.painter().icon(center, if caption { 14.0 } else { 16.0 }, icon, color);
    if r.clicked {
        ui.ctx.request_repaint();
    }
    r.clicked
}

/// The sign that saves the song, with the ground of the other buttons under the pointer.
pub(super) fn save(ui: &mut Ui, v: &mut View, center: Vec2, of: (&gravify_model::Uri, bool), label: &str) -> bool {
    let area = Rect::from_center_size(center, Vec2::splat(32.));
    let r = hit(ui, v, "add-button", area, true, label);
    if r.hovered {
        ui.painter().fill(area, 16., theme::TINTED.highlight);
    }
    widgets::save_sign(ui, v, r.id, area, 16., of, DARK.text);
    if r.clicked {
        widgets::sign_pressed(v, r.id, of.0, area);
        ui.ctx.request_repaint();
    }
    r.clicked
}

pub(super) fn transport(ui: &mut Ui, v: &mut View, r: Rect, ad: bool, talk: bool) {
    let p = &v.app.player;
    v.mark(ui, "document-pip-player-controls", r);
    let playing = p.is_playing.get();
    let y = r.min.y + if r.height() > 32.0 { 18.0 } else { 16.0 };
    let gap = if r.width() >= 320.0 {
        12.0
    } else if r.width() < 160.0 {
        2.0
    } else {
        8.0
    };
    let skip = !ad && r.width() >= 100.0;
    let buttons = if skip { 96.0 + 2.0 * gap } else { 32.0 };
    let remaining = r.width() - buttons;
    let volume = if remaining >= 96.0 {
        (remaining - gap).min(112.0)
    } else if remaining >= 32.0 + gap {
        32.0
    } else {
        0.0
    };
    let group = buttons + if volume > 0.0 { gap + volume } else { 0.0 };
    let center = vec2(r.center().x + (buttons - group) * 0.5, y);
    if skip {
        for forward in [false, true] {
            let (id, icon, label, enabled, action) = match (talk, forward) {
                (false, false) => (
                    "control-button-skip-back",
                    Icon::Previous,
                    t("Previous"),
                    p.can_go_back(),
                    Action::Player(Command::Previous),
                ),
                (false, true) => (
                    "control-button-skip-forward",
                    Icon::Next,
                    t("Next"),
                    p.allowed.next,
                    Action::Player(Command::Next),
                ),
                (true, false) => (
                    "control-button-seek-back",
                    Icon::Back15,
                    t("Skip back 15 seconds"),
                    p.allowed.seek,
                    Action::SeekBy(-15000),
                ),
                (true, true) => (
                    "control-button-seek-forward",
                    Icon::Forward15,
                    t("Skip forward 15 seconds"),
                    p.allowed.seek,
                    Action::SeekBy(15000),
                ),
            };
            let at = center + vec2((32.0 + gap) * if forward { 1.0 } else { -1.0 }, 0.0);
            if button(ui, v, at, id, icon, label, enabled, false) {
                v.act(action);
            }
        }
    }
    let (icon, label, enabled) =
        if playing { (Icon::Pause, t("Pause"), p.allowed.pause) } else { (Icon::Play, t("Play"), p.allowed.resume) };
    if button(ui, v, center, "control-button-playpause", icon, label, enabled, false) {
        v.act(Action::TogglePlay);
    }
    let x = center.x + buttons * 0.5 + gap;
    if volume > 32.0 {
        slider::volume(ui, v, rect(x, y - 16.0, volume, 32.0));
    } else if volume > 0.0 {
        let muted = p.volume.get() == Some(0.0);
        let (icon, label) = if muted { (Icon::VolumeOff, t("Unmute")) } else { (Icon::VolumeHigh, t("Mute")) };
        if button(
            ui,
            v,
            vec2(x + 16.0, y),
            "volume-bar-toggle-mute-button",
            icon,
            label,
            p.volume.get().is_some(),
            false,
        ) {
            v.act(Action::ToggleMute);
        }
    }
}

/// RTL is a window property. A track's title may have a different writing direction.
pub(super) fn progress(ui: &mut Ui, v: &mut View, a: Rect, edge: bool, ad: bool, rtl: bool) {
    let p = &v.app.player;
    let max = p.duration_ms;
    if max == 0 || !a.is_positive() {
        return;
    }
    let enabled = !ad && p.allowed.seek && !edge;
    let id = ui.make_id(("pip-progress", edge));
    if enabled {
        ui.focusable(id);
    }
    let r = ui.interact(id, a, if enabled { Sense::Drag } else { Sense::Hover });
    if enabled && r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    if enabled && r.pressed {
        ui.ctx.set_focus(Some(id));
    }
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Slider, a) {
        node.label = t("Change progress").into();
        node.disabled = !enabled;
    }

    let mut ms = p.position_ms(ui.ctx.time);
    if enabled {
        if let Some(to) = ui.ctx.take_access_number(id) {
            v.act(Action::Seek(to.clamp(0.0, max as f64) as u64));
        } else if r.focused {
            let input = &mut ui.ctx.input;
            if input.take_key(Key::Home) {
                v.act(Action::Seek(0));
            } else if input.take_key(Key::End) {
                v.act(Action::Seek(max));
            } else if input.take_key(if rtl { Key::Right } else { Key::Left }) {
                v.act(Action::SeekBy(-5000));
            } else if input.take_key(if rtl { Key::Left } else { Key::Right }) {
                v.act(Action::SeekBy(5000));
            }
        }
        if (r.held || r.released) && !ui.ctx.input.canceled {
            if let Some(at) = ui.ctx.input.pointer {
                let fraction = ((at.x - a.min.x) / a.width()).clamp(0.0, 1.0);
                ms = (max as f64 * f64::from(if rtl { 1.0 - fraction } else { fraction })).round() as u64;
                if r.released {
                    v.act(Action::Seek(ms));
                }
            }
        }
    }
    if !r.held && p.next_second(ui.ctx.time).is_some() {
        let pixels = f64::from(a.width() * ui.ctx.pixels_per_point);
        let next = (ms as f64 * pixels / max as f64).floor() + 1.0;
        let delta = (next * max as f64 / pixels - ms as f64).clamp(1.0, 60_000.0);
        ui.ctx.request_repaint_after(Duration::from_secs_f64(delta / 1000.0 / f64::from(p.speed.get())));
    }
    if let Some(node) = ui.ctx.access_edit(id) {
        node.numeric = Some(rust_glass::accessibility::Numeric {
            value: ms as f64,
            min: 0.0,
            max: max as f64,
            step: Some(5000.0),
        });
    }
    let rail = if edge {
        rect(a.min.x, a.max.y - 2.0, a.width(), 2.0)
    } else {
        rect(a.min.x, a.center().y - 2.0, a.width(), 4.0)
    };
    let part = (ms as f32 / max as f32).clamp(0.0, 1.0);
    let len = rail.width() * part;
    let start = if rtl { rail.max.x - len } else { rail.min.x };
    let active = enabled && (r.hovered || r.held || ui.ctx.shows_focus(id));
    let ours = Rail { area: a, value: part, line: Line::song(ui, v), active, enabled, right_to_left: rtl };
    // Along the edge of the window there is no room for more than a thin line.
    if edge || !eye::rail(ui, v, ours) {
        ui.painter().fill(rail, 2.0, *TRACK);
        ui.painter().fill(rect(start, rail.min.y, len, rail.height()), 2.0, if active { *GREEN } else { DARK.text });
        if active && !edge {
            let x = if rtl { start } else { start + len };
            ui.painter().fill(rect(x - 6.0, rail.center().y - 6.0, 12.0, 12.0), 6.0, DARK.text);
        }
    }
    v.mark(ui, if edge { "miniplayer-edge-progress" } else { "playback-progressbar" }, if edge { rail } else { a });
}
