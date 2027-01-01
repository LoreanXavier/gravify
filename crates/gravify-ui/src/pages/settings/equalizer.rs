use super::*;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn fade(ui: &mut Ui, v: &mut View, area: Rect, width: f32) -> Rect {
    let bar = rect(area.min.x, area.min.y + 10., width, 12.);
    ui.space(28.);
    let value = f64::from(v.app.settings.crossfade_ms) / 1000.;
    let slider = widgets::Slider {
        label: t("Crossfade"),
        // Turned off, the rail does not show the length. The words beside it do.
        value: if ui.enabled { value } else { 0. },
        max: 12.,
        step: 1.,
        enabled: ui.enabled,
        highlight: false,
    };
    let slide = slider.draw(ui, v, ui.make_id("audioCrossfadeMs"), bar);
    if let Some(seconds) = slide.keyboard.or(slide.preview.filter(|_| slide.response.released)) {
        v.act(Action::Set(Setting::CrossfadeMs(seconds.round() as u32 * 1000)));
    }
    let words = put("{0} sec", &slide.preview.unwrap_or(value).round().to_string());
    v.write(ui, vec2(bar.max.x + 8., area.min.y + 6.), &words, Text::Small, DARK.subdued);
    bar
}

pub(super) fn graph(ui: &mut Ui, v: &mut View, area: Rect) -> Rect {
    let s = &v.app.settings;
    let panel = rect(area.min.x, area.min.y + 10., area.width(), 390.);
    let saved = s.custom_presets.contains_key(&s.equalizer_preset);
    let custom = s.equalizer_preset == "custom";
    let wrap = area.width() < 440. && (custom || saved);
    ui.painter().fill(panel, *radius::PANEL, theme::RAISED.base);
    let mut line = rect(panel.min.x + 24., panel.min.y + 24., panel.width() - 48., 32.);
    line.min.x += v.write(ui, line.min + vec2(0., 6.), t("Presets"), Text::Small, DARK.subdued).x + 8.;
    let reset = right_button(ui, v, "reset-equalizer", line, t("Reset"), Action::Set(Setting::Preset("flat".into())));
    line.max.x = reset.min.x - 12.;
    if custom || saved {
        let (label, action) = if custom {
            (t("Save preset"), Action::ShowDialog(Some(Dialog::SavePreset)))
        } else {
            (t("Delete preset"), Action::Set(Setting::DeletePreset))
        };
        let mut slot = line;
        if wrap {
            slot = rect(panel.min.x + 20., panel.max.y - 4., panel.width() - 40., 32.);
        }
        let button = right_button(ui, v, "edit-preset", slot, label, action);
        if !wrap {
            line.max.x = button.min.x - 12.;
        }
    }
    let row = Row { id: "desktop.equalizer.preset", title: "Presets", description: "", control: Control::Equalizer };
    let whole = rect(panel.min.x + 8., line.min.y + 40., panel.width() - 32., 32.);
    if line.width() < controls::select_width(ui, v, &row, whole.width()) {
        // There is room for a second line above the graph. Its words begin below "Presets".
        line = whole;
    }
    let line = controls::select(ui, v, &row, line);
    let width = ((panel.width() - 158.) * 5. / 6.).max(100.);
    let plot = rect(panel.center().x - width / 2., panel.min.y + 111., width, 200.);
    let dx = plot.width() / 5.;
    // The curve is green while the equalizer is off, too.
    let color = if ui.enabled { *theme::EQ_LINE } else { DARK.subdued };
    for (text, y) in [("+12dB", plot.min.y), ("-12dB", plot.max.y)] {
        let text = v.text(ui, text, Text::SmallBold);
        ui.painter().text(vec2(panel.min.x + 29., y - text.size.y / 2.), &text, DARK.subdued);
    }
    let grid = crate::theme::HAIR.alpha(0.1);
    let mut points = [Vec2::ZERO; 6];
    for (i, label) in ["60Hz", "150Hz", "400Hz", "1KHz", "2.4KHz", "15KHz"].into_iter().enumerate() {
        let x = plot.min.x + i as f32 * dx;
        let id = ui.make_id(("equalizer-band", i));
        let hit = rect(x - dx.min(60.) / 2., plot.min.y, dx.min(60.), plot.height());
        ui.focusable(id);
        let r = ui.interact(id, hit, Sense::Drag);
        let mut gain = s.equalizer_bands[i];
        if r.hovered || r.held {
            ui.ctx.cursor = Cursor::ResizeVertical;
        }
        if let Some(p) = r.pointer.filter(|_| r.held || r.released) {
            gain = ((plot.center().y - p.y) * 24. / plot.height()).clamp(-12., 12.);
        } else if r.focused && ui.enabled {
            if ui.ctx.input.take_key(Key::Up) {
                gain += 0.1;
            }
            if ui.ctx.input.take_key(Key::Down) {
                gain -= 0.1;
            }
        }
        if gain != s.equalizer_bands[i] {
            v.act(Action::Set(Setting::Band(i, gain)));
        }
        let ms = if custom || r.held { 0. } else { motion::EQ_TRANSITION_MS };
        let gain = motion::transition(ui.ctx, id, gain.clamp(-12., 12.), ms, motion::Curve::EASE_IN_OUT);
        points[i] = vec2(x, plot.center().y - gain * plot.height() / 24.);
        ui.painter().line(vec2(x, plot.min.y), vec2(x, plot.max.y), 1., grid);
        let text = v.text(ui, t(label), Text::SmallBold);
        let shift = if plot.width() < 280. && i % 2 == 1 { 16. } else { 0. };
        ui.painter().text(vec2(x - text.size.x / 2., plot.max.y + 20. + shift), &text, DARK.subdued);
        if ui.ctx.shows_focus(id) {
            ui.painter().stroke(Rect::from_center_size(points[i], Vec2::splat(16.)), 8., 2., DARK.text);
        }
        v.tip(ui, &r, &put("{0} dB", &crate::words::fraction(&format!("{gain:.1}"))));
        v.mark(ui, format!("equalizer-band-{i}"), hit);
    }
    let (from, to) = (panel.min.x + 79., panel.max.x - 79.);
    ui.painter().line(vec2(from, plot.center().y), vec2(to, plot.center().y), 1., grid);
    if ui.clip.intersects(&plot) {
        spline(ui, &points, plot, color);
    }
    ui.space(panel.height() + 12. + if wrap { 40. } else { 0. });
    line
}

fn spline(ui: &mut Ui, points: &[Vec2; 6], plot: Rect, color: Color) {
    let slope = |i: usize| (points[(i + 1).min(5)].y - points[i.saturating_sub(1)].y) * 0.5;
    for (i, pair) in points.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        let steps = ((b.x - a.x) / 3.).ceil() as usize;
        let mut prev = a;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let f = 1. - t;
            let y = a.y + (b.y - a.y) * t * t * (3. - 2. * t) + t * f * (f * slope(i) - t * slope(i + 1));
            let next = vec2(a.x + (b.x - a.x) * t, y.clamp(plot.min.y, plot.max.y));
            // Whole pixels, or a stripe shows where two pieces meet.
            let (left, right) = (prev.x.round(), next.x.round());
            let fill = rect(left, prev.y, right - left, plot.max.y - prev.y);
            ui.painter().gradient(fill, 0., color.alpha(0.5), color.alpha(0.), vec2(0., 1.));
            ui.painter().line(prev, next, 4., color);
            prev = next;
        }
    }
    for p in points {
        ui.painter().fill(Rect::from_center_size(*p, Vec2::splat(8.)), 4., DARK.text);
    }
}

pub(crate) fn save_preset(ui: &mut Ui, v: &mut View, area: Rect, fresh: bool, name: &mut String) {
    v.mark(ui, "save-preset-modal", area);
    v.write(ui, area.min + vec2(24., 24.), t("Save preset"), Text::TitleSmall, DARK.text);
    let input = rect(area.min.x + 24., area.min.y + 76., area.width() - 48., 40.);
    // A single-line editor relinquishes focus while processing Enter.
    let enter = ui.ctx.input.key(Key::Enter) && ui.ctx.input.preedit.is_none();
    let focused = ui.ctx.focused();
    let r = controls::input(ui, v, "preset-name", input, name, "Enter preset name", false);
    if fresh {
        ui.ctx.set_focus(Some(r.id));
    }
    if let Some((end, _)) = name.grapheme_indices(true).nth(100) {
        name.truncate(end);
    }
    let n = name.graphemes(true).count();
    if n >= 90 {
        let badge = rect(input.max.x - 64., input.max.y + 6., 64., 20.);
        ui.painter().fill(badge, *radius::BASE, theme::COUNTER);
        v.write(ui, badge.min + vec2(6., 1.), &format!("{n}/100"), Text::MarginalBold, theme::OVER_MEDIA.text);
        v.mark(ui, "preset-count", badge);
    }
    let taken = v.app.settings.preset_taken(name);
    let valid = !name.trim().is_empty() && !taken;
    if taken {
        v.write(
            ui,
            vec2(input.min.x, input.max.y + 6.),
            t("A preset with this name already exists"),
            Text::Small,
            *theme::TEXT_NEGATIVE,
        );
    }
    let save = ui.add_enabled(valid, |ui| {
        widgets::button(ui, v, "save-preset", area.max - vec2(96., 60.), t("Save"), Fill::White, Size::Small)
    });
    v.mark(ui, "save-preset", save.rect);
    if valid && (save.clicked || enter && focused == Some(r.id)) {
        v.act(Action::Set(Setting::SavePreset(name.clone())));
    }
}
