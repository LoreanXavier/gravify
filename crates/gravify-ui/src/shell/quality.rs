//! Quality belongs to the device sidebar. Limits are supplied by playback, never inferred from the subscription.
use crate::{
    theme::{radius, Text, DARK, GREEN, RAISED},
    widgets::{self, Fill, Size},
    words::t,
    Icon, View,
};
use gravify_state::{Action, RightPanel, Route};
use rust_glass::{input::Key, prelude::*};

pub(crate) fn draw(ui: &mut Ui, v: &mut View) {
    let p = &v.app.player;
    if !v.app.online || p.playing.is_none() || (v.local.menu.is_none() && ui.ctx.input.take_key(Key::Escape)) {
        v.act(Action::CloseRight);
        return;
    }
    let info = p.playing.as_ref().and_then(|item| v.app.store.now_playing.view(item.item.uri()).ready());
    let device = p.devices.iter().find(|d| d.active);
    let name = device.map(|d| d.name.as_ref()).filter(|s| !s.is_empty()).unwrap_or(t("This computer"));
    v.mark(ui, "audio-quality-panel", ui.available());
    ScrollArea::new().id("quality").show(ui, |ui| {
        ui.spacing = 0.;
        let card = ui.allocate(vec2(ui.available_width(), 72.)).shrink2(vec2(8., 0.));
        let link = super::hit(ui, v, "quality-current-device", card, true, t("Connect to a device"));
        ui.painter().fill(card, *radius::PANEL, if link.hovered { RAISED.highlight } else { RAISED.base });
        let icon = match device.map(|d| d.kind.as_ref()) {
            Some("SPEAKER") => Icon::Speaker,
            Some("SMARTPHONE") => Icon::Phone,
            _ => Icon::Desktop,
        };
        ui.painter().icon(card.min + vec2(28., 36.), 24., icon, *GREEN);
        let label = v.fit(ui, name, Text::BodyBold, card.width() - 88.);
        ui.painter().text(card.min + vec2(56., 14.), &label, *GREEN);
        v.write(ui, card.min + vec2(56., 38.), t("Current device"), Text::Small, DARK.subdued);
        ui.painter().icon(vec2(card.max.x - 20., card.center().y), 16., Icon::ChevronRight, DARK.subdued);
        if link.clicked {
            v.act(Action::RightButton { panel: RightPanel::Devices, same_subject: true })
        }
        ui.space(16.);
        for (label, value, mark) in [
            (
                "Playing quality",
                Some(info.and_then(|i| i.audio_quality.as_deref()).unwrap_or(t("Unknown"))),
                "playing-quality",
            ),
            (
                "Highest track quality available",
                info.and_then(|i| i.track_quality_limit.as_deref()),
                "track-quality-limit",
            ),
            (
                "Highest quality this device can play",
                info.and_then(|i| i.device_quality_limit.as_deref()),
                "device-quality-limit",
            ),
        ] {
            let Some(value) = value else { continue };
            let width = ui.available_width() - 32.;
            let title = v.wrapped(ui, t(label), Text::Small, width, 2);
            let text = v.fit(ui, value, Text::BodyBold, width);
            let row = ui.allocate(vec2(ui.available_width(), title.size.y + text.size.y + 20.));
            let at = row.min + vec2(16., 4.);
            ui.painter().text(at, &title, DARK.subdued);
            ui.painter().text(at + vec2(0., title.size.y + 4.), &text, DARK.text);
            v.mark(ui, mark, row);
        }
        let row = ui.allocate(vec2(ui.available_width(), 56.));
        let r = widgets::button(
            ui,
            v,
            "change-quality",
            row.min + vec2(16., 8.),
            t("Change quality settings"),
            Fill::Outline,
            Size::Small,
        );
        v.mark(ui, "change-quality-settings", r.rect);
        if r.clicked {
            v.act(Action::CloseRight);
            v.act(Action::Go(Route::Settings.into()));
        }
    });
}
