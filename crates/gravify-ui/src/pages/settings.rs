//! The reorganized desktop preferences page.
use crate::{
    motion,
    theme::{self, radius, Text, DARK, GREEN, TINTED},
    widgets::{self, Fill, Size},
    words::{self, put, t},
    Icon, View,
};
use gravify_state::{
    settings::{AudioQuality, Control, Renewal, Row, Switch, SECTIONS},
    Action, Dialog, Route, Setting, SettingsTask,
};
use rust_glass::{context::Cursor, input::Key, prelude::*};
use std::time::Duration;

mod controls;
mod equalizer;
mod flow;
mod previews;
pub(crate) use equalizer::save_preset;
use flow::Bit;

const DELAY: &str = "It may take some time for your experience to update.";

#[derive(Default)]
pub(crate) struct Local {
    filter: String,
    expanded: bool,
    arrived: bool,
    next_poll: Option<f64>,
    password: String,
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    let mut state = std::mem::take(&mut v.local.settings);
    let now = ui.ctx.time;
    let next = state.next_poll.get_or_insert(now + motion::STORAGE_POLL);
    if now >= *next {
        v.act(Action::SettingsTask(SettingsTask::ReadStorage));
        *next = now + motion::STORAGE_POLL;
    }
    ui.ctx.request_repaint_after(Duration::from_secs_f64(*next - now));
    v.act(Action::Want(gravify_state::Query::ProfilePrivacy));
    v.act(Action::Want(gravify_state::Query::AccountSettings));
    let viewport = ui.available();
    let mut center = None;
    widgets::scroll_page(ui, v, widgets::TopBar::default(), |ui, v| {
        let start = ui.next_pos();
        let available = ui.available_width().min(v.app.panels.main_width() as f32);
        let outer = available.min(900.);
        let width = (outer - 64.).max(1.);
        let left = start.x + (available - width) * 0.5;
        ui.space(32.);
        let top = rect(left, ui.next_pos().y, width, 55.);
        v.write(ui, top.min, t("Settings"), Text::TitleMedium, DARK.text);
        search(ui, v, &mut state, top);
        ui.space(55.);
        let query = fold(state.filter.trim());
        let found = |text: &'static str| [text, t(text)].iter().any(|text| fold(text).contains(&query));
        let mut any = false;
        for section in SECTIONS {
            let all = found(section.title);
            let matches = |r: &&Row| r.control.visible(v.app) && (all || r.matches(found));
            let mut rows = section.rows.iter().filter(matches).peekable();
            if rows.peek().is_none() {
                continue;
            }
            heading(ui, v, section.title, left, width, any, &query);
            any = true;
            if section.title == "Video and Canvas" {
                let at = vec2(left, ui.next_pos().y + 4.);
                ui.painter().icon(at + vec2(6., 10.), 12., Icon::Info, DARK.subdued);
                let text = v.wrapped(ui, t(DELAY), Text::Small, width - 16., 3);
                highlighted(ui, &text, at + vec2(16., 0.), t(DELAY), &query, DARK.subdued);
                ui.space(text.size.y + 4.);
            }
            if matches!(section.title, "Audio quality" | "Volume controls") {
                if let Some(device) = v.app.player.devices.iter().find(|d| d.active && !d.local) {
                    let at = vec2(left, ui.next_pos().y);
                    let label = v.fit(ui, &device.name, Text::Small, width);
                    ui.painter().text(at, &label, *GREEN);
                    ui.space(20.);
                }
            }
            for row in rows {
                let target = !state.arrived && v.app.page().param("highlight").is_some_and(|s| row.target(s));
                if target {
                    ui.ctx.focus_with_keys(ui.make_id(row.id));
                }
                // As high as it was in the last frame.
                let (tall, y) = (ui.make_id((row.id, "height")), ui.next_pos().y);
                let a = rect(left - 12., y, width + 24., ui.ctx.get(tall));
                let over = ui.pointer_in(a);
                crate::hover::row(ui, Id::new("settings"), a, over, *radius::BASE, crate::theme::HAIR.alpha(0.05));
                let control = draw_row(ui, v, row, left, width, &query, &mut state);
                let height = ui.next_pos().y - y;
                ui.ctx.set(tall, height);
                if target {
                    center = Some(control.center().y - viewport.center().y + v.app.scroll_top);
                }
                if ui.ctx.shows_focus(ui.make_id(row.id)) {
                    v.mark(ui, "focused-setting", control);
                }
            }
        }
        let translation = super::translation::TITLE;
        if found(translation) {
            heading(ui, v, translation, left, width, any, &query);
            any = true;
            super::translation::settings(ui, v, left, width);
        }
        if !any {
            let message = put("No results found for {0}", &state.filter);
            let text = v.wrapped(ui, &message, Text::BodyBold, width, 4);
            let at = vec2(left + (width - text.size.x) / 2., ui.next_pos().y + 48.);
            ui.painter().text(at, &text, DARK.text);
            v.mark(ui, "no-filter-matches", rect(at.x, at.y, text.size.x, text.size.y));
            ui.space(text.size.y + 48.);
        }
        ui.space(32.);
        v.mark(ui, "settings-page", rect(left - 32., start.y, outer, ui.next_pos().y - start.y));
    });
    if let Some(y) = center {
        let key = ui.make_id(v.app.page().route.scroll_key());
        ui.in_rect(key, viewport, |ui| rust_glass::widgets::scroll::scroll_to(ui, "page", vec2(0., y.max(0.))));
    }
    state.arrived = true;
    v.local.settings = state;
}

fn heading(ui: &mut Ui, v: &mut View, title: &'static str, left: f32, width: f32, line: bool, query: &str) {
    ui.space(24.);
    if line {
        let line = rect(left, ui.next_pos().y, width, 1.);
        ui.painter().fill(line, 0., DARK.line);
        ui.space(25.);
    }
    let header = rect(left, ui.next_pos().y, width, 22.);
    let label = v.text(ui, t(title), Text::BodyBold);
    highlighted(ui, &label, header.min, t(title), query, DARK.text);
    v.mark(ui, title, header);
    if title == "Audio output" {
        let word = v.text(ui, t("Beta"), Text::MarginalBold);
        let badge = rect(header.min.x + label.size.x + 8., header.min.y + 3., word.size.x + 8., 16.);
        ui.painter().fill(badge, *radius::BASE, *GREEN);
        ui.painter().text_centered(badge, &word, theme::ACCENT.text, 1.);
        v.mark(ui, "beta-badge", badge);
    }
    ui.space(22.);
}

fn search(ui: &mut Ui, v: &mut View, state: &mut Local, top: Rect) {
    if state.expanded
        && ui.enabled
        && v.app.dialog.is_none()
        && v.local.menu.is_none()
        && ui.ctx.input.take_key(Key::Escape)
    {
        state.filter.clear();
        state.expanded = false;
        ui.ctx.set_focus(None);
        ui.ctx.request_repaint();
    }
    let at = vec2(top.max.x - 16., top.min.y + 16.);
    let mut fresh = false;
    if !state.expanded {
        let open =
            widgets::icon_button(ui, v, "expand-button", at, Icon::Search, 16., false, true, t("Search settings"));
        v.mark(ui, "expand-button", open.rect);
        v.mark(ui, "settings-search-button", open.rect);
        if !open.clicked {
            return;
        }
        state.expanded = true;
        fresh = true;
    }
    let w = (top.width() - 136.).clamp(80., 240.);
    let area = rect(top.max.x - w, top.min.y, w, 32.);
    let r = widgets::field(
        ui,
        v,
        "settings-search",
        area,
        &mut state.filter,
        t("Search settings"),
        widgets::Field::FilterWithClear,
    );
    v.mark(ui, "settings-search", area);
    if fresh {
        ui.ctx.set_focus(Some(r.id));
    } else if state.filter.is_empty() && !r.focused && !r.hovered {
        state.expanded = false;
    }
}

/// Small letters, one for each letter, so that places can be compared. The four i of Turkish count as one.
fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'I' | 'İ' | 'ı' => 'i',
            c => c.to_lowercase().next().unwrap_or(c),
        })
        .collect()
}

/// Where `query`, which is folded, stands in `text`: the bytes of begin and end.
fn places(text: &str, query: &str) -> Vec<(usize, usize)> {
    let folded = fold(text);
    let byte = |at: usize| {
        let letters = folded[..at].chars().count();
        text.char_indices().nth(letters).map_or(text.len(), |(i, _)| i)
    };
    folded.match_indices(query).map(|(i, found)| (byte(i), byte(i + found.len()))).collect()
}

fn highlighted(
    ui: &mut Ui,
    layout: &std::rc::Rc<rust_glass::text::TextLayout>,
    at: Vec2,
    text: &str,
    query: &str,
    color: Color,
) {
    if !query.is_empty() {
        for (start, end) in places(text, query) {
            if let Some((x, right)) = layout.span(start, end) {
                let (_, y, h) = layout.caret(start);
                ui.painter().fill(rect(at.x + x, at.y + y, right - x, h), *radius::TINY, GREEN.alpha(0.4));
            }
        }
    }
    ui.painter().text(at, layout, color);
}

/// A row without a control. Its text has a link.
fn privacy(ui: &mut Ui, v: &mut View, row: &Row, left: f32, width: f32, query: &str) -> Rect {
    let bits = [
        Bit::Link(t("View more options"), "https://www.spotify.com/account/privacy/"),
        Bit::Text(t(" on the Account Privacy page on the web.")),
    ];
    let text = flow::lay(ui, v, &bits, width, 20.);
    ui.space(10.);
    let area = rect(left, ui.next_pos().y + 10., width, text.height);
    text.draw(ui, v, area.min, query, 1.);
    ui.space(area.height() + 22.);
    v.mark(ui, row.id, area);
    area
}

/// What stands below the title of a row: words, whether they are a note with a sign before them, the space above.
type Part<'a> = (Vec<Bit<'a>>, bool, f32);

fn parts<'a>(v: &View<'a>, row: &Row, people: &'a str, release: &'a str) -> Vec<Part<'a>> {
    use Control::*;
    let info = &v.app.settings_info;
    let plain = |text: &'a str| (vec![Bit::Text(text)], false, 4.);
    let note = |text: &'static str| (vec![Bit::Text(t(text))], true, 4.);
    match row.control {
        Zoom => {
            let main = if cfg!(target_os = "macos") { "Cmd" } else { t("Ctrl") };
            let shortcut = words::parts("You can also zoom in or out by pressing {0} or {1}.").map(|part| match part {
                words::Part::Words(text) => Bit::Text(text),
                words::Part::Gap(key) => Bit::Keys([main, ["+", "-"][key.min(1)]]),
            });
            vec![([Bit::Text(t(row.description)), Bit::Text(" ")].into_iter().chain(shortcut).collect(), false, 4.)]
        }
        Toggle(Switch::Explicit) => {
            let text = t(row.description);
            let (before, after) = text.split_once("{0}").unwrap_or((text, ""));
            vec![
                (vec![Bit::Text(before), Bit::Badge("E"), Bit::Text(after)], false, 4.),
                (vec![Bit::Text(t(gravify_state::settings::EXPLICIT_OFF_SENTENCE))], false, 0.),
                note(DELAY),
            ]
        }
        Toggle(Switch::NewPlaylists) => vec![
            plain(t(row.description)),
            note("This only applies to playlists you create after changing this setting."),
        ],
        Toggle(Switch::Hardware) => {
            vec![plain(t(row.description)), note("Changes will be applied after restarting the app")]
        }
        Toggle(Switch::Exclusive) => vec![
            plain(t(row.description)),
            note("While on, some content may not play and other apps won’t be able to play audio."),
        ],
        Toggle(Switch::Notifications) if info.notification_permission_needed => vec![
            plain(t(row.description)),
            note("Enable notifications in your system settings to receive desktop notifications when track changes"),
        ],
        Shuffle => {
            let bits = vec![
                Bit::Text(t(row.description)),
                Bit::Text(" "),
                Bit::Link(t("Learn more"), "https://support.spotify.com/article/shuffle-play/"),
            ];
            vec![(bits, false, 4.)]
        }
        Location => {
            let own = v.app.settings.cache_dir.as_deref();
            let read = || info.usage.as_ref()?.as_ref().ok().map(|data| data.directory.as_str());
            vec![(vec![Bit::Path(own.or_else(read).unwrap_or(t("Loading")))], false, 2.)]
        }
        Usage(_) => vec![(vec![Bit::Text(t(row.description))], false, 2.)],
        Audience => vec![plain(people)],
        Version if info.capabilities.renewal == Renewal::Elsewhere => {
            vec![plain(release), note("This copy doesn't look for updates. Get newer versions where you got this one.")]
        }
        Version => vec![plain(release)],
        Toggle(Switch::Updates) if info.capabilities.renewal == Renewal::ByHand => {
            vec![plain(t(gravify_state::settings::TOLD_SENTENCE))]
        }
        Import => vec![plain(t("Import music from other apps"))],
        Proxy | Sources | Streaming => Vec::new(),
        _ if row.description.is_empty() => Vec::new(),
        _ => vec![plain(t(row.description))],
    }
}

fn draw_row(ui: &mut Ui, v: &mut View, row: &Row, left: f32, width: f32, query: &str, state: &mut Local) -> Rect {
    use Control::*;
    let s = &v.app.settings;
    let info = &v.app.settings_info;
    let reason = row.control.disabled(v.app);
    let enabled = reason.is_none();
    let mut column = ((width - 24.) / 3.).max(1.);
    let selects = !matches!(row.control, Privacy | Toggle(_) | Fade | Equalizer | Icon | Zoom | Version | Proxy);
    let mut label_width = (width - 24. - column).max(1.);
    if row.control == Privacy {
        return privacy(ui, v, row, left, label_width, query);
    }
    let mut area = rect(left, ui.next_pos().y, width, 32.);
    // The text of a button, whether it opens the browser, what it does.
    let button = match row.control {
        Toggle(Switch::Notifications) if info.notification_permission_needed => {
            Some(("Notifications settings", true, Action::SettingsTask(SettingsTask::NotificationPermissions)))
        }
        Login => Some(("Edit", true, Action::SettingsTask(SettingsTask::LoginMethods))),
        Import => Some(("Import library", true, Action::OpenUrl("https://www.spotify.com/import-music".into()))),
        Apps => Some(("View", true, Action::OpenUrl("https://www.spotify.com/account/apps/".into()))),
        Usage(storage) => Some(("Clear cache", false, Action::SettingsTask(SettingsTask::Clear(storage)))),
        Location => Some((row.description, false, Action::SettingsTask(SettingsTask::PickStorage))),
        Sources => Some((row.description, false, Action::SettingsTask(SettingsTask::PickSource))),
        BarButtons => Some(("Choose", false, Action::Go(Route::Settings.into()))),
        Themes => Some(("Open", false, Action::Go(Route::Themes.into()))),
        Extensions => Some(("Open", false, Action::Go(Route::Extensions.into()))),
        Log => Some(("Copy log", false, Action::SettingsTask(SettingsTask::CopyLog))),
        Patreon => Some(("Patreon", true, Action::OpenUrl("https://www.patreon.com/loreanxavier".into()))),
        Version if info.capabilities.renewal == Renewal::Elsewhere => None,
        Version => v.local.shell.window.release.offer().map(|(label, task)| (label, false, Action::SettingsTask(task))),
        Zoom if s.zoom_percent != 100 => Some(("Reset", false, Action::Set(Setting::Zoom(100)))),
        _ => None,
    };
    let button_size = match &button {
        Some((label, external, _)) => widgets::wrapping_button_size(ui, v, t(label), *external, column),
        None => Vec2::ZERO,
    };
    if selects && button.is_none() {
        // Its words are never cut for the third that the official client gives it. The label breaks instead.
        column = column.max(controls::select_width(ui, v, row, width / 2.));
        label_width = (width - 24. - column).max(1.);
    }
    if row.control == Zoom {
        label_width = if button.is_some() { width - 24. - button_size.x } else { width };
    }
    let followers = v.app.store.account.view(&());
    let followers = followers.ready().and_then(|me| {
        let profile = v.app.store.profiles.view(&me.username);
        profile.ready().map(|p| p.followers_count)
    });
    let people = match followers {
        Some(n) => crate::words::count("{0} person", "{0} people", n),
        None => t(if s.all_followers { "All followers" } else { "People you choose" }).to_owned(),
    };
    let release = match row.control {
        Version if info.capabilities.renewal == Renewal::Elsewhere => v.local.shell.window.release.running.clone(),
        Version => v.local.shell.window.release.describe(),
        _ => String::new(),
    };
    let stored = matches!(row.control, Usage(_) | Location);
    let row_title = if row.control == Toggle(Switch::Explicit) && info.explicit_locked {
        gravify_state::settings::EXPLICIT_LOCKED_TITLE
    } else if row.control == Toggle(Switch::Updates) && info.capabilities.renewal == Renewal::ByHand {
        gravify_state::settings::TOLD_TITLE
    } else {
        row.title
    };
    let mut slot = rect(left + width - column, 0., column, 32.);
    if row.control == Proxy {
        let title = v.text(ui, t(row_title), Text::Small);
        highlighted(ui, &title, vec2(left, area.min.y + 8.), t(row_title), query, DARK.text);
        slot = rect(left, area.min.y + 36., width.min(400.), 32.);
        ui.space(72.);
    } else if !matches!(row.control, Fade | Equalizer) {
        ui.space(10.);
        let top = ui.next_pos().y;
        let title = v.wrapped(ui, t(row_title), Text::Small, label_width, 6);
        let mut y = title.size.y + if stored { 2. } else { 0. };
        let mut texts = Vec::new();
        for (bits, note, gap) in parts(v, row, &people, &release) {
            y += gap;
            let indent = if note { 16. } else { 0. };
            let text = flow::lay(ui, v, &bits, label_width - indent, if stored { 22. } else { 20. });
            let height = text.height;
            texts.push((text, note, vec2(indent, y)));
            y += height;
        }
        let single = texts.is_empty();
        let control = match row.control {
            Toggle(_) if button.is_none() => 24.,
            _ if button.is_some() => button_size.y,
            Zoom | Icon | Version => 0.,
            _ => 32.,
        };
        let height = control.max(if stored { y - 2. } else { y });
        let center = top + if row.control == Toggle(Switch::Explicit) { 12. } else { height / 2. };
        slot = rect(left + width - column, center - 16., column, 32.);
        let opacity = if enabled || stored { 1. } else { 0.8 };
        let ink = if matches!(row.control, Startup | Toggle(Switch::Tray)) { DARK.subdued } else { DARK.text };
        let down = match (single, stored) {
            (true, _) => (height - title.size.y) / 2.,
            (_, true) => 2.,
            _ => 0.,
        };
        let at = vec2(left, top + down);
        highlighted(ui, &title, at, t(row_title), query, ink.alpha(opacity));
        if let Usage(_) = row.control {
            let size = match &info.usage {
                None => t("Loading").to_owned(),
                Some(Err(_)) => t("Something went wrong").to_owned(),
                Some(Ok(data)) => put("{0} MB", &data.cache_mib.to_string()),
            };
            v.write(ui, at + vec2(title.size.x, 0.), &format!(" {size}"), Text::Small, DARK.subdued);
        }
        if row.control == Toggle(Switch::AutoQuality) {
            let p = at + vec2(title.size.x + 14., title.size.y * 0.5);
            let around = Rect::from_center_size(p, Vec2::splat(20.));
            let tip = ui.interact(ui.make_id(("info", row.id)), around, Sense::Hover);
            ui.painter().icon(p, 12., crate::Icon::Help, DARK.subdued);
            let text = "We adjust your audio quality when your internet bandwidth is slow. Turning this off may cause interruptions to your listening.";
            widgets::tooltip::offer(ui, &tip, t(text), 0.);
        }
        for (text, note, offset) in texts {
            let at = vec2(left, top) + offset;
            if note {
                ui.painter().icon(vec2(left + 6., at.y + 10.), 12., crate::Icon::Info, DARK.subdued.alpha(opacity));
            }
            text.draw(ui, v, at, query, opacity);
        }
        ui.space(height + if row.control == Toggle(Switch::Explicit) { 10. } else { 2. });
    }
    if let Some((label, external, action)) = button {
        let id = if row.control == Zoom { "web-player.settings.zoom.reset-button" } else { row.id };
        let right = vec2(slot.max.x, slot.center().y);
        slot = if row.control == BarButtons {
            let r = widgets::wrapping_button(ui, v, id, right, column, t(label), external);
            if r.clicked {
                crate::shell::player::bar_menu(v, vec2(r.rect.min.x, r.rect.max.y + 4.), ui.ctx.time);
            }
            r.rect
        } else {
            ui.add_enabled(enabled, |ui| wrapping(ui, v, id, right, column, t(label), external, action))
        };
        if row.control == Sources {
            controls::sources(ui, v, area);
        }
    } else {
        ui.add_enabled(enabled, |ui| match row.control {
            Toggle(key) => {
                let on = match key {
                    Switch::RecentArtists | Switch::Activity => key.read(s) && !s.private_session,
                    Switch::AutoQuality => key.read(s) || s.streaming_quality == AudioQuality::Automatic,
                    _ => key.read(s),
                };
                let y = slot.center().y;
                slot = rect(area.max.x - 42., y - 12., 42., 24.);
                if widgets::switch(ui, v, row.id, vec2(area.max.x, y), on) {
                    v.act(Action::Set(Setting::Switch(key, !on)));
                }
                ui.ctx.access_label(ui.make_id(row.id), t(row_title));
            }
            Fade => slot = equalizer::fade(ui, v, area, label_width * 0.6),
            Equalizer => slot = equalizer::graph(ui, v, area),
            Icon => slot = previews::icons(ui, v, area),
            Zoom | Version => slot = Rect::default(),
            _ => {
                slot = controls::select(ui, v, row, slot);
                if row.control == Proxy {
                    controls::proxy(ui, v, area, &mut state.password);
                }
            }
        });
    }
    if row.control == Zoom {
        previews::zoom(ui, v, area);
    }
    v.mark(ui, row.id, slot);
    if let Some(reason) = reason {
        let id = ui.make_id((row.id, "disabled"));
        let slot =
            if row.control == Equalizer { rect(left, area.min.y, width, ui.next_pos().y - area.min.y) } else { slot };
        ui.focusable(id);
        let r = ui.interact(id, slot, Sense::Hover);
        if r.hovered {
            ui.ctx.cursor = Cursor::NotAllowed;
        }
        if ui.ctx.shows_focus(id) {
            ui.painter().stroke(slot.expand(3.), *radius::BASE, 2., DARK.text);
        }
        v.tip(ui, &r, t(reason));
        v.mark(ui, format!("disabled:{}", row.id), slot);
    }
    let restart = match row.control {
        Location => s.cache_dir != info.active_directory,
        Toggle(Switch::Hardware) => s.hardware_acceleration != info.active_hardware.unwrap_or(true),
        Proxy => s.proxy != info.active_proxy || info.password_changed,
        _ => false,
    };
    area.min.y = ui.next_pos().y + 4.;
    if restart {
        right_button(
            ui,
            v,
            &format!("restart:{}", row.id),
            area,
            t("Restart App"),
            Action::SettingsTask(SettingsTask::Restart),
        );
        ui.space(40.);
    }
    slot
}

#[allow(clippy::too_many_arguments)]
fn wrapping(
    ui: &mut Ui,
    v: &mut View,
    id: &str,
    right: Vec2,
    most: f32,
    label: &str,
    external: bool,
    action: Action,
) -> Rect {
    let r = widgets::wrapping_button(ui, v, id, right, most, label, external);
    v.mark(ui, id, r.rect);
    if r.clicked {
        v.act(action);
    }
    r.rect
}

fn right_button(ui: &mut Ui, v: &mut View, id: &str, slot: Rect, label: &str, action: Action) -> Rect {
    wrapping(ui, v, id, vec2(slot.max.x, slot.min.y + 16.), f32::INFINITY, label, false, action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_finds_turkish_words_with_every_i() {
        let text = "İçe aktar: ÇIKIŞ ışık";
        let word = |query: &str| places(text, &fold(query)).iter().map(|&(a, b)| &text[a..b]).collect::<Vec<_>>();
        assert_eq!(word("içe"), ["İçe"]);
        assert_eq!(word("çıkış"), ["ÇIKIŞ"]);
        assert_eq!(word("IŞIK"), ["ışık"]);
        assert!(word("yok").is_empty());
    }
}
