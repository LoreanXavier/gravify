use super::*;
use crate::widgets::{select_in, settings_value, Choice};
use crate::words::thousands;
use gravify_state::settings::{
    AudioQuality as Quality, Autostart, Password, ProxyMode, UpdateChannel, VolumeLevel, CACHE_LIMITS, PRESETS,
};

pub(super) fn input(
    ui: &mut Ui,
    v: &mut View,
    id: &str,
    area: Rect,
    text: &mut String,
    hint: &'static str,
    password: bool,
) -> Response {
    let r = widgets::field(ui, v, id, area, text, t(hint), widgets::Field::Settings { secret: password });
    v.mark(ui, id, area);
    r
}

pub(super) fn proxy(ui: &mut Ui, v: &mut View, area: Rect, password: &mut String) {
    let proxy = &v.app.settings.proxy;
    if matches!(proxy.mode, ProxyMode::AutoDetect | ProxyMode::None) {
        password.clear();
        return;
    }
    for (id, hint) in [
        ("network.proxy.host", "Host name"),
        ("network.proxy.port", "Port"),
        ("network.proxy.user", "Username"),
        ("network.proxy.pass", "Password"),
    ] {
        if hint == "Password" && proxy.mode == ProxyMode::Socks4 {
            password.clear();
            break;
        }
        let field = rect(area.min.x, ui.next_pos().y + 8., area.width().min(400.), 40.);
        let mut text = match hint {
            "Host name" => proxy.host.clone(),
            "Port" => proxy.port.map(|p| p.to_string()).unwrap_or_default(),
            "Username" => proxy.username.clone(),
            _ => std::mem::take(password),
        };
        let r = input(ui, v, id, field, &mut text, hint, hint == "Password");
        if r.changed {
            let change = match hint {
                "Host name" => Some(Setting::Host(text.clone())),
                "Port" if text.is_empty() => Some(Setting::Port(None)),
                "Port" => text.parse().ok().map(|p| Setting::Port(Some(p))),
                "Username" => Some(Setting::Username(text.clone())),
                _ => {
                    v.act(Action::SettingsTask(SettingsTask::ProxyPassword(Password(text.clone()))));
                    None
                }
            };
            if let Some(change) = change {
                v.act(Action::Set(change));
            }
        }
        if hint == "Password" {
            *password = text;
        }
        ui.space(48.);
    }
}

pub(super) fn sources(ui: &mut Ui, v: &mut View, area: Rect) {
    let active = &v.app.settings.local_file_sources;
    let known = &v.app.settings_info.sources;
    let start = ui.next_pos().y;
    let first = ((ui.clip.min.y - start) / 40.).floor().max(0.) as usize;
    let end = ((ui.clip.max.y - start) / 40.).ceil().max(0.) as usize;
    let n = known.len();
    for (i, path) in known.iter().enumerate().take(end).skip(first) {
        let y = start + i as f32 * 40. + 20.;
        let label = v.fit(ui, path, Text::Small, area.width() - 48.);
        ui.painter().text(vec2(area.min.x, y - label.size.y / 2.), &label, DARK.subdued);
        let on = active.contains(path);
        if widgets::switch(ui, v, ("source", path), vec2(area.max.x, y), on) {
            v.act(Action::Set(Setting::Source(path.clone(), !on)));
        }
        v.mark(ui, format!("local-source-{i}"), rect(area.max.x - 42., y - 12., 42., 24.));
    }
    ui.space(n as f32 * 40.);
}

/// How wide the select of a row wants to be, at most `most`.
pub(super) fn select_width(ui: &mut Ui, v: &mut View, row: &Row, most: f32) -> f32 {
    options(ui, v, row, rect(0., 0., most, 32.), false).width()
}

/// Returns where the select stands.
pub(super) fn select(ui: &mut Ui, v: &mut View, row: &Row, area: Rect) -> Rect {
    options(ui, v, row, area, true)
}

/// A select as wide as its longest option asks for, at the right end of `area`. That of the proxy fills it, and that of
/// the presets starts at its left end.
fn choose<'a>(
    ui: &mut Ui,
    v: &mut View,
    row: &Row,
    (area, draw): (&mut Rect, bool),
    current: usize,
    (count, option): (usize, impl Fn(usize) -> Choice<'a>),
) -> Option<usize> {
    let most = area.width();
    if row.control != Control::Proxy {
        let mut width: f32 = 0.;
        for i in 0..count {
            width = width.max(settings_value(ui, v, option(i).label, None).size.x + 64.);
            if width >= most {
                break;
            }
        }
        let width = width.round().min(most);
        if row.control == Control::Equalizer {
            area.max.x = area.min.x + width;
        } else {
            area.min.x = area.max.x - width;
        }
    }
    if !draw {
        return None;
    }
    let ground = [theme::ELEVATED.base, theme::ELEVATED.highlight];
    select_in(ui, v, row.id, *area, t(row.title), current, (count, option), Some(ground))
}

/// The select of a row with its options, or only its place when it is not to be drawn yet.
fn options(ui: &mut Ui, v: &mut View, row: &Row, mut area: Rect, draw: bool) -> Rect {
    let s = &v.app.settings;
    macro_rules! list {
        ($items:expr,$value:expr,$change:expr) => {{
            let items = $items;
            let current = items.iter().position(|(key, _)| *key == $value).unwrap_or_default();
            let option = |i: usize| Choice { label: t(items[i].1), checked: i == current, ..Default::default() };
            choose(ui, v, row, (&mut area, draw), current, (items.len(), option)).map(|i| ($change)(items[i].0))
        }};
    }
    use Control::*;
    let setting = match row.control {
        Language => {
            let all = gravify_state::settings::Language::ALL;
            let current = all.iter().position(|l| *l == s.language()).unwrap_or_default();
            // Each one calls itself by its own name, also for somebody who cannot read the others.
            let option = |i: usize| Choice { label: all[i].name(), checked: i == current, ..Default::default() };
            choose(ui, v, row, (&mut area, draw), current, (all.len(), option))
                .map(|i| Setting::Language(all[i].code().into()))
        }
        Streaming => {
            // Not "Low": gravify plays no format below the one of "Normal".
            const QUALITIES: &[(Quality, &str)] = &[
                (Quality::Automatic, "Automatic"),
                (Quality::Normal, "Normal"),
                (Quality::High, "High"),
                (Quality::VeryHigh, "Very high"),
                (Quality::Lossless, "Lossless"),
            ];
            // Without the right to it the service sends the files of "Very high". Whoever chose it before still sees it.
            let lossless = v.app.settings_info.lossless || s.streaming_quality == Quality::Lossless;
            list!(&QUALITIES[..QUALITIES.len() - usize::from(!lossless)], s.streaming_quality, Setting::Streaming)
        }
        Output => {
            let outputs = &v.app.settings_info.outputs;
            let current = outputs.iter().position(|o| Some(&o.id) == s.output_device.as_ref()).map_or(0, |i| i + 1);
            choose(
                ui,
                v,
                row,
                (&mut area, draw),
                current,
                (outputs.len() + 1, |i: usize| {
                    let (label, disabled) = if i == 0 {
                        (t("System default"), false)
                    } else {
                        (outputs[i - 1].name.as_str(), !outputs[i - 1].available)
                    };
                    Choice { label, disabled, checked: i == current, ..Default::default() }
                }),
            )
            .map(|i| Setting::Output(i.checked_sub(1).map(|j| outputs[j].id.clone())))
        }
        Equalizer => {
            let saved = &s.custom_presets;
            let custom = PRESETS.len() + saved.len();
            let current = PRESETS
                .iter()
                .position(|p| p.0 == s.equalizer_preset)
                .or_else(|| saved.keys().position(|key| key == &s.equalizer_preset).map(|i| i + PRESETS.len()))
                .unwrap_or(custom);
            let count = custom + usize::from(current == custom);
            choose(
                ui,
                v,
                row,
                (&mut area, draw),
                current,
                (count, |i: usize| {
                    let label = if let Some(preset) = PRESETS.get(i) {
                        t(preset.1)
                    } else {
                        saved.keys().nth(i - PRESETS.len()).map_or(t("Custom"), String::as_str)
                    };
                    Choice { label, checked: i == current, disabled: i == custom, ..Default::default() }
                }),
            )
            .and_then(|i| {
                let key = if let Some(preset) = PRESETS.get(i) {
                    preset.0.to_owned()
                } else {
                    saved.keys().nth(i - PRESETS.len())?.clone()
                };
                Some(Setting::Preset(key))
            })
        }
        CacheLimit => {
            let sizes = CACHE_LIMITS.map(crate::words::size);
            let current = CACHE_LIMITS.iter().position(|mib| *mib == s.cache_limit_mib).unwrap_or_default();
            let option = |i: usize| Choice { label: &sizes[i], checked: i == current, ..Default::default() };
            choose(ui, v, row, (&mut area, draw), current, (sizes.len(), option))
                .map(|i| Setting::CacheLimit(CACHE_LIMITS[i]))
        }
        Level => list!(
            [(VolumeLevel::Quiet, "Quiet"), (VolumeLevel::Normal, "Normal"), (VolumeLevel::Loud, "Loud")],
            s.volume_level,
            Setting::Level
        ),
        Audience => {
            v.act(Action::Want(gravify_state::Query::ActivityAudience));
            let number = v.app.store.audience.view(&()).ready().copied().flatten();
            let chosen = match number {
                Some(n) => put("People you choose ({0})", &thousands(n)),
                None => t("People you choose").to_owned(),
            };
            let current = usize::from(!s.all_followers);
            let option = |i: usize| Choice {
                label: [t("All followers"), &chosen][i],
                note: Some(t([
                    "Anyone who follows you can see your activity",
                    "Use the mobile app to change who can see your activity and compare tastes",
                ][i])),
                checked: i == current,
                ..Default::default()
            };
            choose(ui, v, row, (&mut area, draw), current, (2, option)).map(|i| Setting::Everyone(i == 0))
        }
        Shuffle => list!([(true, "Fewer repeats"), (false, "Standard")], s.fewer_repeats, Setting::FewerRepeats),
        Startup => list!(
            [(Autostart::Minimized, "Minimized"), (Autostart::Normal, "Yes"), (Autostart::Off, "No")],
            s.autostart,
            Setting::Startup
        ),
        Channel => list!(
            [(UpdateChannel::Stable, "Stable"), (UpdateChannel::Nightly, "Nightly")],
            s.update_channel.unwrap_or(v.local.shell.window.release.channel()),
            Setting::Channel
        ),
        Proxy => list!(
            [
                (ProxyMode::AutoDetect, "Auto-detect settings"),
                (ProxyMode::None, "No proxy"),
                (ProxyMode::Http, "HTTP"),
                (ProxyMode::Socks4, "SOCKS4"),
                (ProxyMode::Socks5, "SOCKS5")
            ],
            s.proxy.mode,
            Setting::ProxyMode
        ),
        _ => None,
    };
    if let Some(setting) = setting {
        v.act(Action::Set(setting));
    }
    area
}
