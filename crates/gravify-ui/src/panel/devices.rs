//! Connect destinations: the current device, the others in the order of docs/spec/devices.md, and two links.
use crate::motion::{self, Curve};
use crate::theme::{radius, Text, DARK, GREEN, RAISED};
use crate::view::View;
use crate::widgets::{self, Entry, Open};
use crate::words::t;
use crate::Icon;
use gravify_state::settings::Here;
use gravify_state::{Action, Command, Device};
use gravify_state::{DeviceRequest, DeviceStatus, Dialog, Incarnation};
use rust_glass::prelude::*;
use std::cmp::Reverse;

/// The room beside a row, and the room inside it before the icon.
const SIDE: f32 = 8.;
const INSIDE: f32 = 12.;
const ICON: f32 = 24.;

/// This computer first, then what was used last, then the rest by name. Devices of other networks have their own list.
/// The sound outputs of Windows belong to the settings. The official client has them here only behind a switch that is off.
fn others(devices: &[Device], active: Option<usize>) -> Vec<&Device> {
    let there = devices.iter().enumerate().filter(|(i, d)| Some(*i) != active && !d.name.is_empty());
    let mut all: Vec<_> = there.map(|(_, d)| d).collect();
    all.sort_by_cached_key(|d| (d.other_network, !d.local, Reverse(d.last_transfer_ms), d.name.to_lowercase()));
    all
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    super::header(ui, v, "Connect");
    let app = v.app;
    let devices = &app.player.devices;
    let active = devices.iter().position(|d| d.active).or_else(|| devices.iter().position(|d| d.local));
    let others = others(devices, active);
    let viewport = ui.available();
    ScrollArea::new().id("devices").show(ui, |ui| {
        ui.spacing = 0.0;
        let top = ui.next_pos();
        let jam = v.app.jam.can_start(v.app.online);
        // The words and the button stand side by side only when there is air between them.
        let words = v.text(ui, t("Listen with friends anywhere"), Text::Small).size;
        let button = v.text(ui, t("Start a Jam"), Text::SmallBold).size.x + 54.;
        let narrow = ui.available_width() - 16. < 20. + words.x + 24. + button + 20.;
        let wrapped = v.wrapped(ui, t("Listen with friends anywhere"), Text::Small, ui.available_width() - 56., 3);
        let more = wrapped.size.y - words.y;
        let height = if jam {
            if narrow {
                152.0 + more
            } else {
                120.0
            }
        } else {
            56.0
        };
        let card = ui.allocate(vec2(ui.available_width(), height)).shrink2(vec2(8.0, 0.0));
        ui.painter().fill(card, *radius::PANEL, RAISED.base);
        let a = rect(card.min.x, card.min.y + 8.0, card.width(), 48.0);
        if jam {
            let at = card.min + vec2(20.0, if narrow { 76.0 } else { 82.0 });
            ui.painter().text(at, &wrapped, DARK.subdued);
            let end = if narrow {
                card.min + vec2(74. + v.text(ui, t("Start a Jam"), Text::SmallBold).size.x, 104. + more)
            } else {
                vec2(card.max.x - 20., card.min.y + 76.)
            };
            if super::start_jam(ui, v, end, *crate::theme::OUTLINE) {
                v.act(Action::Jam(gravify_state::jam::Intent::Start(None)));
            }
        }
        let local = Device { local: true, kind: "computer".into(), ..Default::default() };
        current(ui, v, a, active.map_or(&local, |i| &devices[i]));
        v.mark(ui, "device-picker-header", a);
        v.mark(ui, "device-picker-row-sidepanel", a);
        crate::jam::devices(ui, v);
        ui.space(24.0);
        if others.is_empty() && v.app.jam.broadcast.nearby.is_empty() {
            help(ui, v);
        } else {
            let (here, away) = others.split_at(others.partition_point(|d| !d.other_network));
            if here.is_empty() && !away.is_empty() {
                heading(ui, v, "No devices found on this network", "local-network-heading");
            }
            here.iter().for_each(|d| row(ui, v, d));
            if !away.is_empty() {
                ui.space(16.);
                heading(ui, v, "On other networks", "other-networks-heading");
                away.iter().for_each(|d| row(ui, v, d));
            }
        }
        ui.space((viewport.height() - (ui.next_pos().y - top.y) - 128.0).max(16.0));
        for (label, url) in [
            ("Don’t see your device?", "https://support.spotify.com/article/spotify-connect/"),
            (
                "What can I connect to?",
                "https://www.spotify.com/connect?utm_campaign=connect&utm_medium=app&utm_source=desktop",
            ),
        ] {
            let a = ui.allocate(vec2(ui.available_width(), 56.0)).shrink2(vec2(SIDE, 0.0));
            let id = ui.make_id(label);
            ui.focusable(id);
            let r = ui.interact(id, a, Sense::Click);
            ground(ui, &r, a, false);
            let text = v.wrapped(ui, t(label), Text::Body, a.width() - INSIDE - 40., 2);
            let more = text.size.y - v.text(ui, t(label), Text::Body).size.y;
            let at = a.min + vec2(INSIDE, 17.0 - more / 2.);
            ui.painter().text(at, &text, DARK.text);
            if r.hovered {
                widgets::underline(ui, Rect::from_min_size(at, text.size), DARK.text);
            }
            ui.painter().icon(vec2(a.max.x - 20.0, a.center().y), 16.0, Icon::ExternalLink, DARK.subdued);
            v.mark(ui, "list-row-external-link", a);
            v.mark(ui, label, a);
            if r.clicked {
                v.act(Action::OpenUrl(url.into()));
            }
        }
    });
}

fn heading(ui: &mut Ui, v: &mut View, title: &'static str, mark: &str) {
    let a = ui.allocate(vec2(ui.available_width(), 30.0));
    v.write(ui, a.min + vec2(SIDE + INSIDE, 0.0), t(title), Text::Body, DARK.subdued);
    v.mark(ui, mark, a);
}

/// The ground of a row: the highlight all lists have, darker under a press.
fn ground(ui: &mut Ui, r: &Response, a: Rect, tinted: bool) {
    let pressed = motion::fade(ui.ctx, r.id.with("press"), r.held, motion::CONTROL_MS, Curve::PRODUCTIVE);
    let over = r.hovered || r.held || ui.pointer_in(a);
    crate::hover::row(ui, Id::new("devices"), a, over, *radius::BASE, RAISED.base.lerp(*crate::theme::SHADE, pressed));
    if tinted {
        ui.painter().fill(a, *radius::BASE, crate::theme::HAIR.alpha(0.05));
    }
    if ui.ctx.shows_focus(r.id) {
        ui.painter().stroke(a.shrink(2.), *radius::BASE, 2., DARK.text);
    }
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
}

/// The drawing for a kind of Connect device.
pub(crate) fn icon(kind: &str) -> Icon {
    match kind.to_ascii_lowercase().as_str() {
        "computer" | "chromebook" => Icon::Desktop,
        "smartphone" => Icon::Phone,
        "tablet" => Icon::Tablet,
        "speaker" | "cast_audio" | "audio_dongle" | "homething" => Icon::Speaker,
        "tv" | "stb" | "cast_video" => Icon::Television,
        "avr" => Icon::Receiver,
        "game_console" | "ps4" | "ps5" => Icon::Console,
        "smartwatch" => Icon::Watch,
        "automobile" | "carthing" => Icon::Car,
        _ => Icon::Devices,
    }
}

fn is_cast(kind: &str) -> bool {
    kind.get(..5).is_some_and(|start| start.eq_ignore_ascii_case("cast_"))
}

/// The device that plays, in the card at the top.
fn current(ui: &mut Ui, v: &mut View, a: Rect, d: &Device) {
    let center = vec2(a.min.x + 32., a.center().y);
    ui.painter().icon(center, ICON, icon(&d.kind), *GREEN);
    v.mark(ui, "device-icon", Rect::from_center_size(center, Vec2::splat(ICON)));
    let (title, sub) = match v.app.here() {
        _ if !d.local => (&*d.name, if is_cast(&d.kind) { t("Google Cast") } else { "" }),
        Here::ThisComputer => (t("This computer"), ""),
        Here::WiredConnection => (t("Wired Connection"), ""),
        Here::Named(name) => (name, t("This computer")),
    };
    let x = a.min.x + 56.;
    let width = a.max.x - 20. - x;
    let name = v.fit(ui, title, Text::Body, width);
    // The gap before the second line is there without the line too.
    let y = a.center().y - if sub.is_empty() { 12. } else { 22. };
    ui.painter().text(vec2(x, y), &name, *GREEN);
    v.mark(ui, title, Rect::from_min_size(vec2(x, y), name.size));
    if !sub.is_empty() {
        let line = v.fit(ui, sub, Text::Small, width);
        ui.painter().text(vec2(x, y + name.size.y + 2.), &line, DARK.subdued);
        v.mark(ui, sub, rect(x, y + name.size.y + 2., line.size.x, line.size.y));
    }
}

fn row(ui: &mut Ui, v: &mut View, d: &Device) {
    let id = ui.make_id(("device", &d.id));
    let (kind, title) = (&*d.kind, if d.local { t("This computer") } else { &*d.name });
    let features = v.app.device_controls.features.get(&d.id);
    let status = features.and_then(|f| f.status).or(d.offline.then_some(DeviceStatus::Unavailable));
    let restricted = d.restricted;
    let enabled = !restricted && status.is_none() && !d.id.is_empty();
    let sub = match status {
        _ if restricted => "",
        Some(reason) => reason_text(reason, &kind.to_ascii_lowercase()),
        None if is_cast(kind) => t("Google Cast"),
        None => "",
    };
    let small = (status.is_none() && is_cast(kind) && !restricted).then_some(Icon::Cast);

    let width = ui.available_width() - 2. * SIDE;
    let start = INSIDE + ICON + INSIDE;
    let room = (width - start - INSIDE).max(1.);
    let shift = if small.is_some() { 20. } else { 0. };
    let line = (!sub.is_empty()).then(|| v.wrapped(ui, sub, Text::Small, room - shift, 2));
    // A device without a second line keeps the gap before it.
    let height = 24. + line.as_ref().map_or(0., |l| l.size.y);
    let a = ui.allocate(vec2(ui.available_width(), (height + 16.).max(56.))).shrink2(vec2(SIDE, 0.));
    if !a.intersects(&ui.clip) && ui.ctx.focused() != Some(id) {
        ui.focusable(id);
        return;
    }
    ui.focusable(id);
    let r = ui.interact(id, a, Sense::Click);
    let entries = if d.local { Vec::new() } else { options(d, features, enabled) };
    let menu = id.with("menu");
    let since: Option<f64> = ui.ctx.get(menu);
    let open = since.is_some() && v.local.menu.as_ref().map(|m| m.since) == since;
    ground(ui, &r, a, open);
    let ink = if enabled { DARK.text } else { DARK.subdued };
    let center = vec2(a.min.x + INSIDE + ICON / 2., a.center().y);
    ui.painter().icon(center, ICON, icon(kind), ink);
    v.mark(ui, "device-icon", Rect::from_center_size(center, Vec2::splat(ICON)));
    let more = !entries.is_empty();
    let on = more && (ui.pointer_in(a) || open || ui.ctx.shows_focus(id) || ui.ctx.shows_focus(id.with("more")));
    let name = v.fit(ui, title, Text::Body, if more { room - 32. } else { room });
    let at = vec2(a.min.x + start, a.center().y - height / 2.);
    ui.painter().text(at, &name, ink);
    v.mark(ui, "device-name", Rect::from_min_size(at, name.size));
    if let Some(line) = line {
        let at = at + vec2(0., 24.);
        if let Some(icon) = small {
            ui.painter().icon(at + vec2(8., 10.), 16., icon, DARK.subdued);
        }
        ui.painter().text(at + vec2(shift, 0.), &line, DARK.subdued);
        v.mark(ui, sub, Rect::from_min_size(at + vec2(shift, 0.), line.size));
        ui.ctx.access_label(id, format!("{title}, {sub}"));
    } else {
        ui.ctx.access_label(id, title);
    }
    v.mark(ui, "device-picker-row", a);

    let mut asked = (more && r.secondary_clicked).then(|| r.pointer.unwrap_or(a.center()));
    if more {
        let seen = motion::fade(ui.ctx, id.with("more seen"), on, 300., Curve::EASE_IN_OUT);
        let opacity = ui.opacity;
        ui.opacity *= seen;
        let center = vec2(a.max.x - 20., a.center().y);
        let tip = t("More options");
        let button = widgets::icon_button(ui, v, id.with("more"), center, Icon::More, 16., false, true, tip);
        ui.opacity = opacity;
        if on {
            v.mark(ui, "device-more", button.rect);
        }
        if button.clicked {
            asked = Some(vec2(button.rect.min.x, button.rect.max.y));
        }
    }
    if let Some(at) = asked {
        ui.ctx.set(menu, Some(ui.ctx.time));
        v.local.menu = Some(Open { at, entries, since: ui.ctx.time });
    } else if r.clicked && restricted {
        v.act(Action::ShowDialog(Some(Dialog::RestrictedDevice)));
    } else if r.clicked && enabled {
        v.act(Action::Player(Command::TransferTo { device: d.id.clone(), play: None }));
        v.act(Action::CloseRight);
    }
}

/// The menu of a device: leaving it, and the way to reach it.
fn options(d: &Device, features: Option<&gravify_state::DeviceFeatures>, enabled: bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    if d.other_network && features.is_some_and(|f| f.supports_logout) {
        entries.push(Entry::Item {
            label: t("Log out of this device").into(),
            icon: None,
            enabled: true,
            action: Action::Device(DeviceRequest::Logout(d.id.clone())),
        });
    }
    if let Some(chosen) = features.and_then(|f| f.preferred).filter(|_| enabled) {
        entries.push(Entry::Title("Choose how to connect"));
        let ways = [
            ("Auto", None, Incarnation::Auto),
            ("Spotify Connect", Some(Icon::Devices), Incarnation::Connect),
            ("Google Cast", Some(Icon::Cast), Incarnation::Cast),
        ];
        entries.extend(ways.map(|(label, icon, way)| Entry::Choice {
            label: t(label).into(),
            icon,
            mark: (chosen == way).then_some(Icon::Check),
            choose: Action::Device(DeviceRequest::Prefer { device: d.id.clone(), incarnation: way }),
        }));
    }
    entries
}

fn help(ui: &mut Ui, v: &mut View) {
    let a = ui.allocate(vec2(ui.available_width(), 22.0));
    v.write(ui, a.min + vec2(20.0, 0.0), t("No other devices found"), Text::BodyBold, DARK.text);
    v.mark(ui, "device-picker-section-heading", a.shrink2(vec2(8.0, 0.0)));
    let start = ui.next_pos();
    ui.space(16.0);
    for (icon, title, detail) in [
        (Icon::Wifi, "Check your WiFi", "Connect the devices you’re using to the same WiFi."),
        (Icon::Devices, "Play from another device", "It will automatically appear here."),
        (Icon::Power, "Restart your speaker", "Or follow setup instructions if it’s a new device."),
    ] {
        let width = ui.available_width() - 76.0;
        let text = ui.layout_text(t(detail), &Text::Small.style(false).line_height(20.0).wrap(width));
        let line = v.text(ui, t(title), Text::Body).size.y;
        let title = v.wrapped(ui, t(title), Text::Body, width, 3);
        let more = title.size.y - line;
        let a = ui.allocate(vec2(ui.available_width(), text.size.y + 40.0 + more));
        ui.painter().icon(vec2(a.min.x + 32., a.center().y), 24.0, icon, DARK.subdued);
        ui.painter().text(a.min + vec2(56.0, 8.0), &title, DARK.text);
        ui.painter().text(a.min + vec2(56.0, 32.0 + more), &text, DARK.subdued);
        v.mark(ui, "device-picker-row-sidepanel", a.shrink2(vec2(8.0, 0.0)));
        ui.space(24.0);
    }
    v.mark(
        ui,
        "device-picker-troubleshooting-list",
        Rect::from_min_size(start, vec2(ui.available_width(), ui.next_pos().y - start.y)),
    );
}

fn reason_text(reason: DeviceStatus, kind: &str) -> &'static str {
    use DeviceStatus::*;
    t(match reason {
        PremiumRequired => "Get Spotify Premium to listen",
        NotInstalled => "Install Spotify to listen",
        UnsupportedUri | MediaDisallow => "Can’t play this track",
        Incompatible => "Update this device and the Spotify app",
        NotAuthorized if matches!(kind, "ps4" | "ps5") => "Allow 'Turn On from Spotify' in Power Save Settings",
        NotAuthorized | Unavailable => "Unavailable",
        AdPlaying => "This ad will end soon",
        Narration => "DJ segment will end soon",
        WakingUp => "Waking up...",
        TimedOutWakeup => "Connect to WiFi and wake device",
        ManagedAccount => "Not available for your account",
        UnsupportedVersion => "No longer works with Spotify",
        Unknown => "Try restarting this device",
    })
}
