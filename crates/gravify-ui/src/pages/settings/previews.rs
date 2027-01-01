use super::*;
use gravify_state::settings::{nearest_zoom, ZOOM};
use rust_glass::accessibility::Role;

pub(super) fn icons(ui: &mut Ui, v: &mut View, area: Rect) -> Rect {
    let gap = 12.;
    let w = ((area.width() - gap * 2.) / 3.).min(168.);
    let top = ui.next_pos().y + 8.;
    let current = v.app.settings.app_icon.as_str();
    for (i, (key, label)) in
        [("gravify", "gravify"), ("spotify", "Spotify"), ("custom", "Your own file")].into_iter().enumerate()
    {
        let chosen = key == current || i == 2 && !matches!(current, "gravify" | "spotify");
        let tile = rect(area.min.x + (w + gap) * i as f32, top, w, 120.);
        let id = ui.make_id(("app-icon", key));
        ui.focusable(id);
        if let Some(node) = ui.access(id, Role::RadioButton, tile) {
            node.label(t(label));
            node.toggled(chosen);
        }
        let r = ui.interact(id, tile, Sense::Click);
        if r.clicked {
            v.act(if i == 2 {
                Action::SettingsTask(SettingsTask::PickIcon)
            } else {
                Action::Set(Setting::Icon(key.into()))
            });
        }
        v.mark(ui, format!("app-icon-{key}"), tile);
        if !ui.clip.intersects(&tile) {
            continue;
        }
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        ui.painter().fill(tile, *radius::PANEL, if r.hovered { TINTED.highlight } else { TINTED.base });
        if chosen {
            ui.painter().stroke(tile, *radius::PANEL, 2., *GREEN);
        }
        if ui.ctx.shows_focus(id) {
            ui.painter().stroke(tile.expand(3.), *radius::PANEL, 2., DARK.text);
        }
        let center = tile.center() - vec2(0., 12.);
        let image = Rect::from_center_size(center, Vec2::splat(64.));
        if i < 2 {
            let id = *v.pictures.icon_previews[i].get_or_insert_with(|| {
                let pixels = if i == 0 {
                    include_bytes!(concat!(env!("OUT_DIR"), "/gravify.rgba"))
                } else {
                    include_bytes!(concat!(env!("OUT_DIR"), "/spotify.rgba"))
                };
                ui.ctx.add_image(96, 96, pixels.to_vec())
            });
            ui.painter().image(image, 0., id, rect(0., 0., 1., 1.), Color::WHITE);
        } else if v.app.settings_info.custom_icon.sources.is_empty() {
            ui.painter().icon(center, 36., Icon::FolderPlus, DARK.subdued);
        } else {
            widgets::picture(
                ui,
                v,
                image,
                &v.app.settings_info.custom_icon,
                gravify_model::UriKind::Playlist,
                widgets::Shape::Square(*radius::BASE),
            );
        }
        let label = v.fit(ui, t(label), Text::SmallBold, w - 8.);
        ui.painter().text(vec2(center.x - label.size.x / 2., top + 88.), &label, DARK.text);
        if i == 2 {
            v.tip(ui, &r, t("Choose a PNG or ICO file"));
        }
    }
    let note = t("The Spotify logo is a trademark of Spotify AB.");
    let note = v.wrapped(ui, note, Text::Small, area.width(), 3);
    let at = vec2(area.min.x, top + 128.);
    ui.painter().text(at, &note, DARK.subdued);
    v.mark(ui, "app-icon-owner", Rect::from_min_size(at, note.size));
    ui.space(144. + note.size.y);
    rect(area.min.x, top, 3. * w + gap * 2., 120.)
}

/// Bars and tiles of the three pictures, in their own 59 px high frame: how many beside each other, the first corner, the
/// size, the step to the next one, the number of rows. The first is 74 px wide, the others 76 and 78.
type Tiles = (usize, [f32; 2], [f32; 2], [f32; 2], usize);
const PICTURES: [(f32, [Tiles; 2]); 3] = [
    (74., [(4, [1., 2.], [17.25, 4.], [18.25, 5.], 2), (5, [1., 13.], [13.6, 12.4], [14.6, 13.4], 4)]),
    (76., [(4, [2., 2.], [16.5, 6.], [18.5, 8.], 2), (4, [2., 22.], [16.5, 19.], [18.5, 20.33], 2)]),
    (78., [(2, [3., 3.], [34.48, 4.5], [37.48, 7.5], 4), (3, [3., 37.], [22., 23.], [25., 23.], 1)]),
];

pub(super) fn zoom(ui: &mut Ui, v: &mut View, area: Rect) {
    let value = nearest_zoom(v.app.settings.zoom_percent);
    let panel = rect(area.min.x, ui.next_pos().y + 16., area.width(), 209.);
    ui.painter().fill(panel, *radius::PANEL, theme::RAISED.base);
    let start = panel.min.x + 64.;
    let step = (panel.width() - 128.) / 6.;
    for (n, (i, label)) in [(0, "Dense"), (3, "Default"), (6, "Spacious")].into_iter().enumerate() {
        let tile = rect(start + step * i as f32 - 40., panel.min.y + 24., 80., 101.);
        let r = ui.interact(ui.make_id(("zoom-preview", i)), tile, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if r.clicked {
            v.act(Action::Set(Setting::Zoom(ZOOM[i])));
        }
        v.mark(ui, format!("zoom-preview-{}", ZOOM[i]), tile);
        let selected = value == ZOOM[i];
        let lit = r.hovered && !r.held;
        let scale = motion::transition(
            ui.ctx,
            r.id,
            if lit { theme::HOVER_SCALE } else { 1. },
            motion::CONTROL_MS,
            motion::Curve::PRODUCTIVE,
        );
        let frame = Rect::from_center_size(vec2(tile.center().x, tile.min.y + 32.5), vec2(84., 65.) * scale);
        let line = if lit || selected && !r.held { DARK.text } else { DARK.icon_subdued };
        ui.painter().stroke(frame, 2., 1., line);
        let ink = match (selected, lit) {
            (true, true) => *GREEN,
            (true, _) => *theme::EQ_LINE,
            (_, true) => DARK.icon_subdued,
            _ => *theme::INPUT_LINE,
        };
        let (across, tiles) = PICTURES[n];
        let picture = Rect::from_center_size(frame.center(), vec2(across, 59.) * scale);
        let ground = if theme::is_original() { *theme::FRAME } else { DARK.base };
        ui.painter().fill(picture, 2., ground);
        for (columns, first, size, step, rows) in tiles {
            for at in 0..columns * rows {
                let x = first[0] + step[0] * (at % columns) as f32;
                let y = first[1] + step[1] * (at / columns) as f32;
                let size = vec2(size[0], size[1].min(59. - y));
                let corner = if size.y > 6. { 2. } else { 1. };
                let at = picture.min + vec2(x, y) * scale;
                ui.painter().fill(Rect::from_min_size(at, size * scale), corner, ink);
            }
        }
        let text = v.text(ui, t(label), Text::Small);
        ui.painter().text(vec2(tile.center().x - text.size.x / 2., tile.max.y - 20.), &text, DARK.text);
    }
    let y = panel.min.y + 149.;
    for i in 0..6 {
        // It ends where the next step begins: each has 31 px for itself.
        let gap = rect(start + step * i as f32 + 15.5, y, (step - 31.).max(0.), 1.);
        ui.painter().fill(gap, 0., TINTED.base);
    }
    for (i, pct) in ZOOM.into_iter().enumerate() {
        let at = vec2(start + i as f32 * step, y);
        let id = ui.make_id(("zoom", pct));
        let hit = Rect::from_center_size(at, vec2(step.min(32.), 32.));
        let selected = pct == value;
        if selected {
            ui.focusable(id);
        }
        let label = crate::words::percent(pct);
        if let Some(node) = ui.access(id, Role::RadioButton, hit) {
            node.label(&label);
            node.toggled(selected);
        }
        let r = ui.interact(id, hit, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let next = if r.clicked {
            Some(pct)
        } else if r.focused && ui.enabled {
            if ui.ctx.input.take_key(Key::Right) || ui.ctx.input.take_key(Key::Up) {
                Some((pct + 10).min(130))
            } else if ui.ctx.input.take_key(Key::Left) || ui.ctx.input.take_key(Key::Down) {
                Some((pct - 10).max(70))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(next) = next {
            if !r.clicked {
                ui.ctx.focus_with_keys(ui.make_id(("zoom", next)));
            }
            v.act(Action::Set(Setting::Zoom(next)));
        }
        let dot = Rect::from_center_size(at, Vec2::splat(16.));
        if selected {
            ui.painter().fill(dot, 8., *GREEN);
            ui.painter().fill(dot.shrink(4.), 4., theme::ELEVATED.base);
        }
        ui.painter().stroke(dot, 8., 1., if r.hovered { *GREEN } else { DARK.icon_subdued });
        if ui.ctx.shows_focus(id) {
            ui.painter().stroke(dot.expand(4.5), 12.5, 3., DARK.text);
        }
        v.write(ui, vec2(at.x - 15.5, y + 16.), &label, Text::Small, DARK.subdued);
        v.mark(ui, format!("zoom-{pct}"), dot);
    }
    ui.space(16. + panel.height() + 8.);
}
