//! Desktop Settings V2. All native requests stop at the lab's effect boundary.
use gravify_lab::{as_wide_as_words, fonts_dir, Lab, Setup, Step, Target};
use gravify_state::{
    settings::{AudioQuality, Info, Output, ProxyMode, Storage, Switch, Usage, VolumeLevel, ZOOM},
    Action, Command, Dialog, Effect, Event, Location, Query, RightPanel, Setting, Settings, SettingsTask,
};

use rust_glass::paint::Painted;

fn page() -> Lab {
    Lab::new(&Setup { page: "/preferences".into(), ..Default::default() }).unwrap()
}
fn target(id: &str) -> Target {
    Target::Name(id.into())
}
fn click(l: &mut Lab, id: &str) {
    l.step(&Step::Click(target(id))).unwrap();
}
fn key(l: &mut Lab, key: &str) {
    l.step(&Step::Key(key.into())).unwrap();
}
fn type_in(l: &mut Lab, value: &str) {
    l.step(&Step::Type(value.into())).unwrap();
}
fn visible(l: &Lab, id: &str) -> bool {
    l.find(&target(id)).is_ok()
}
fn has(l: &Lab, id: &str) -> bool {
    l.outcome().elements.iter().any(|e| e.name == id)
}
fn search(l: &mut Lab, query: &str) {
    if has(l, "settings-search") {
        key(l, "Escape");
    }
    click(l, "settings-search-button");
    type_in(l, query);
}
fn asked(l: &Lab, task: SettingsTask) -> bool {
    l.effects().contains(&Effect::SettingsTask(task))
}
fn rect(l: &Lab, id: &str) -> [f32; 4] {
    l.outcome().elements.iter().find(|e| e.name == id).unwrap_or_else(|| panic!("missing {id}")).rect
}

#[test]
fn i1_filter_is_immediate_empty_and_escape_restores_all() {
    let mut l = page();
    search(&mut l, "TrAcK TrAnSiTiOnS");
    assert!(visible(&l, "desktop.settings.gapless"));
    assert!(visible(&l, "desktop.settings.crossfadeTracks"));
    assert!(!has(&l, "Account"));
    type_in(&mut l, "!!");
    assert!(visible(&l, "no-filter-matches"));
    key(&mut l, "Escape");
    assert!(visible(&l, "Account"));
    assert!(has(&l, "gravify"));
}

fn highlight(l: &mut Lab, query: &str, id: &str) {
    let path = format!("/preferences?highlight={query}");
    l.act(Action::Go(Location::parse(&path).unwrap()));
    // The longest smooth scroll takes 1.5 seconds.
    l.wait(1550);
    assert!(!has(l, "settings-search"));
    assert_eq!(rect(l, id), rect(l, "focused-setting"));
    let [_, top, _, height] = rect(l, "main-view");
    let [_, y, _, h] = rect(l, id);
    assert!((y + h * 0.5 - top - height * 0.5).abs() <= 1.0, "{query} y={y} h={h} top={top} height={height}");
}

#[test]
fn i2_highlight_centers_and_focuses_the_requested_control() {
    let mut l = page();
    search(&mut l, "nonsense");
    highlight(&mut l, "crossfade", "desktop.settings.crossfadeTracks");
    highlight(&mut l, "output_device_selection", "desktop.settings.outputDevice");
    highlight(&mut l, "audio_quality_streaming", "desktop.settings.streamingQuality");
    highlight(&mut l, "audio_quality_streaming_remote", "desktop.settings.streamingQuality");
}

#[test]
fn f10_empty_friend_activity_settings_target() {
    let mut l = page();
    highlight(&mut l, "publish_listening_activity", "desktop.settings.shareListeningActivityInChats");
}

#[test]
fn i3_switch_click_and_keyboard_update_immediately() {
    let mut l = page();
    search(&mut l, "compact library");
    click(&mut l, "settings.library.compact-mode");
    assert!(l.app().settings.compact_library);
    assert!(l.effects().contains(&Effect::SaveSettings));
    highlight(&mut l, "crossfade", "desktop.settings.crossfadeTracks");
    key(&mut l, "Space");
    assert!(l.app().settings.crossfade_enabled);
}

#[test]
fn i4_selects_apply_immediately_and_skip_disconnected_outputs() {
    let mut l = page();
    l.event(Event::SettingsInfo(Box::new(Info {
        outputs: [("1", "Connected", true), ("2", "Offline", false)]
            .map(|(id, name, available)| Output { id: id.into(), name: name.into(), available, ..Default::default() })
            .into(),
        ..Default::default()
    })));
    search(&mut l, "audio output");
    click(&mut l, "desktop.settings.outputDevice");
    click(&mut l, "menu-item: Offline");
    assert!(l.app().settings.output_device.is_none());
    if !has(&l, "menu-item: Connected") {
        click(&mut l, "desktop.settings.outputDevice");
    }
    click(&mut l, "menu-item: Connected");
    assert_eq!(l.app().settings.output_device.as_deref(), Some("1"));
    click(&mut l, "desktop.settings.exclusiveMode");
    assert!(visible(&l, "desktop.settings.forceVolume"));
    search(&mut l, "volume level");
    click(&mut l, "desktop.settings.loudnessEnvironment");
    click(&mut l, "menu-item: Quiet");
    assert_eq!(l.app().settings.volume_level, VolumeLevel::Quiet);
}

#[test]
fn i5_restart_after_proxy_and_storage_changes() {
    let mut l = page();
    search(&mut l, "proxy");
    click(&mut l, "network.proxy.mode");
    click(&mut l, "menu-item: HTTP");
    assert_eq!(l.app().settings.proxy.mode, ProxyMode::Http);
    click(&mut l, "network.proxy.port");
    type_in(&mut l, "8080");
    assert_eq!(l.app().settings.proxy.port, Some(8080));
    click(&mut l, "network.proxy.pass");
    type_in(&mut l, "example-only");
    assert!(l.app().settings_info.password_changed);
    assert!(!serde_json::to_string(&l.app().settings).unwrap().contains("example-only"));
    assert!(!format!("{:?}", l.effects()).contains("example-only"));
    click(&mut l, "restart:network.proxy.mode");
    l.act(Action::Set(Setting::ProxyMode(ProxyMode::Socks4)));
    assert!(!has(&l, "network.proxy.pass"));
    search(&mut l, "storage");
    l.act(Action::Set(Setting::CacheDir("example".into())));
    click(&mut l, "restart:desktop.settings.offline-storage");
    assert_eq!(l.effects().iter().filter(|e| matches!(e, Effect::SettingsTask(SettingsTask::Restart))).count(), 2);
}

#[test]
fn i6_seven_zoom_steps_thumbnails_and_reset() {
    let mut l = page();
    // The official page has the button only while the zoom is not 100 %.
    assert!(!has(&l, "web-player.settings.zoom.reset-button"));
    for pct in ZOOM {
        click(&mut l, &format!("zoom-{pct}"));
        assert_eq!(l.app().settings.zoom_percent, pct);
    }
    for pct in [70, 100, 130] {
        click(&mut l, &format!("zoom-preview-{pct}"));
        assert_eq!(l.app().settings.zoom_percent, pct);
    }
    click(&mut l, "web-player.settings.zoom.reset-button");
    assert_eq!(l.app().settings.zoom_percent, 100);
    assert!(!has(&l, "web-player.settings.zoom.reset-button"));
    l.act(Action::Set(Setting::Zoom(111)));
    assert_eq!(l.app().settings.zoom_percent, 110);
}

#[test]
fn i7_crossfade_only_commits_on_release_and_stays_visible_while_off() {
    let mut l = page();
    search(&mut l, "crossfade");
    let [x, y, w, h] = rect(&l, "audioCrossfadeMs");
    let drag = Step::Drag(target("audioCrossfadeMs"), Target::At(x + w * 0.75, y + h / 2.));
    l.step(&drag).unwrap();
    assert_eq!(l.app().settings.crossfade_ms, 5000, "switched on, it is heard");
    click(&mut l, "desktop.settings.crossfadeTracks");
    let before = l.effects().len();
    l.step(&drag).unwrap();
    assert_eq!(l.app().settings.crossfade_ms, 9000);
    assert_eq!(l.effects()[before..].iter().filter(|e| matches!(e, Effect::SaveSettings)).count(), 1);
}

#[test]
fn i8_volume_level_requires_normalisation() {
    let mut l = page();
    search(&mut l, "volume controls");
    click(&mut l, "desktop.settings.normalize");
    click(&mut l, "desktop.settings.loudnessEnvironment");
    assert!(!has(&l, "menu-item: Loud"));
    l.act(Action::Set(Setting::Level(VolumeLevel::Loud)));
    assert_eq!(l.app().settings.volume_level, VolumeLevel::Normal);
}

#[test]
fn i9_equalizer_drag_preset_save_and_reset() {
    let mut l = page();
    search(&mut l, "equalizer");
    click(&mut l, "desktop.equalizer.preset");
    click(&mut l, "menu-item: Acoustic");
    assert!(l.app().settings.equalizer_enabled);
    let [x, y, w, h] = rect(&l, "equalizer-band-1");
    l.step(&Step::Drag(target("equalizer-band-1"), Target::At(x + w / 2., y + h / 4.))).unwrap();
    assert_eq!(l.app().settings.equalizer_preset, "custom");
    assert_eq!(l.app().settings.equalizer_bands[1], 6.);
    click(&mut l, "edit-preset");
    l.wait(350);
    type_in(&mut l, "Test");
    key(&mut l, "Enter");
    l.wait(350);
    assert_eq!(l.app().settings.custom_presets["Test"][1], 6.);
    click(&mut l, "reset-equalizer");
    assert_eq!(l.app().settings.equalizer_bands, [0.; 6]);
    l.act(Action::Set(Setting::Preset("Test".into())));
    click(&mut l, "edit-preset");
    assert!(l.app().settings.custom_presets.is_empty());
}

#[test]
fn i10_storage_requires_confirmation_and_rechecks_availability() {
    let mut l = page();
    search(&mut l, "storage");
    l.wait(1600);
    assert!(asked(&l, SettingsTask::ReadStorage));
    assert!(has(&l, "disabled:desktop.settings.cache"));
    l.event(Event::StorageUsage(Ok(Usage { cache_mib: 64, directory: "example".into() })));
    click(&mut l, "desktop.settings.cache");
    l.wait(350);
    assert_eq!(l.app().dialog, Some(Dialog::ClearStorage(Storage::Cache)));
    assert!(!asked(&l, SettingsTask::Clear(Storage::Cache)));
    click(&mut l, "Clear cache");
    l.wait(350);
    assert!(asked(&l, SettingsTask::Clear(Storage::Cache)));
    click(&mut l, "gravify.cache-limit");
    click(&mut l, "menu-item: 1 GB");
    assert_eq!(l.app().settings.cache_limit_mib, 1024);
}

#[test]
fn i11_folder_pickers_and_source_toggles() {
    let mut l = page();
    search(&mut l, "library preferences");
    click(&mut l, "settings.showLocalFiles");
    click(&mut l, "local-sources");
    assert!(asked(&l, SettingsTask::PickSource));
    l.act(Action::Set(Setting::Source("Music".into(), true)));
    l.event(Event::SettingsInfo(Box::default()));
    click(&mut l, "local-source-0");
    assert!(l.app().settings.local_file_sources.is_empty());
    click(&mut l, "local-source-0");
    assert_eq!(l.app().settings.local_file_sources, ["Music"]);
    search(&mut l, "storage");
    click(&mut l, "desktop.settings.offline-storage");
    assert!(asked(&l, SettingsTask::PickStorage));
}

#[test]
fn the_log_goes_to_the_clipboard_and_the_page_says_so() {
    let mut l = page();
    search(&mut l, "error reports");
    click(&mut l, "gravify.log");
    assert!(asked(&l, SettingsTask::CopyLog));
    assert_eq!(l.app().toasts.shown().last().unwrap().text, gravify_state::Message::InfoCopied);
}

#[test]
fn i12_disabled_reason_on_hover_and_keyboard_focus() {
    let mut l = page();
    l.event(Event::SettingsInfo(Box::new(Info { explicit_locked: true, ..Default::default() })));
    search(&mut l, "allow explicit");
    let id = "desktop.settings.explicitContentFilter";
    l.step(&Step::Hover(target(id))).unwrap();
    l.wait(900);
    assert!(visible(&l, "hover-or-focus-tooltip"));
    l.step(&Step::Hover(Target::At(20., 20.))).unwrap();
    key(&mut l, "Tab");
    l.wait(900);
    assert!(visible(&l, "hover-or-focus-tooltip"));
}

#[test]
fn i13_private_session_temporarily_disables_three_settings() {
    let mut l = page();
    search(&mut l, "visibility");
    click(&mut l, "desktop.settings.privateSession");
    for id in [
        "desktop.settings.shareListeningActivityInChats",
        "desktop.settings.whoCanViewActivity",
        "desktop.settings.publishTopArtists",
    ] {
        assert!(has(&l, &format!("disabled:{id}")));
    }
    l.act(Action::Set(Setting::Switch(Switch::Activity, false)));
    assert!(l.app().settings.publish_listening_activity);
    click(&mut l, "desktop.settings.privateSession");
    assert!(!has(&l, "disabled:desktop.settings.whoCanViewActivity"));
}

#[test]
fn gravify_icon_cards_and_support() {
    let mut l = page();
    search(&mut l, "gravify");
    let whose = "The Spotify logo is a trademark of Spotify AB.";
    assert!(l.painted().iter().any(|m| matches!(&m.what, rust_glass::paint::Painted::Text(t) if &**t == whose)));
    for name in ["spotify", "gravify"] {
        click(&mut l, &format!("app-icon-{name}"));
        assert_eq!(l.app().settings.app_icon, name);
        assert!(asked(&l, SettingsTask::UseIcon(name.into())));
    }
    click(&mut l, "app-icon-custom");
    assert!(asked(&l, SettingsTask::PickIcon));
    l.act(Action::Set(Setting::Icon("sample.png".into())));
    assert!(asked(&l, SettingsTask::UseIcon("sample.png".into())));
    l.step(&Step::Wheel(40.)).unwrap();
    l.wait(1500);
    click(&mut l, "gravify.patreon");
    assert!(l.effects().contains(&Effect::OpenUrl("https://www.patreon.com/loreanxavier".into())));
}

#[test]
fn settings_version_defaults_unknown_fields_and_restore() {
    let saved:Settings=serde_json::from_str(r#"{"proxy":{"extra_key":4},"future":true,"equalizer_bands":[18,0,0,0,0,0],"canvas":false,"crossfade_ms":90000}"#).unwrap();
    let mut l = page();
    l.event(Event::SettingsLoaded(Box::new(saved)));
    assert!(!l.app().show_canvas);
    let state = &l.app().settings;
    assert_eq!(state.equalizer_bands[0], 12.);
    assert_eq!(state.crossfade_ms, 12000);
    assert!(state.normalize_volume);
    let json = serde_json::to_value(state).unwrap();
    assert_eq!(json["proxy"]["extra_key"], 4);
    assert_eq!(json["future"], true);
    let mut host = Settings { volume: 0.25, muted: true, ..Default::default() };
    host.panels.left_default = Some(370);
    host.window.width = 1500;
    host.extra.insert("host".into(), serde_json::json!(true));
    host.update_preferences(state);
    assert_eq!((host.volume, host.muted, host.window.width), (0.25, true, 1500));
    assert_eq!(host.panels.left_default, Some(370));
    assert_eq!(host.extra["host"], true);
    assert!(!host.canvas);
}

#[test]
fn settings_layout() {
    let output = std::env::var_os("GRAVIFY_PEOPLE_RENDERS").map(std::path::PathBuf::from);
    for (width, height, scale) in
        [(800, 600, 1.), (1440, 900, 1.), (1920, 1080, 1.), (1440, 900, 1.25), (1440, 900, 1.5)]
    {
        let mut l = Lab::new(&Setup { width, height, scale, ..Default::default() }).unwrap();
        if width == 800 {
            l.act(Action::DragLeft(320));
        } else if scale == 1. {
            l.act(Action::DragLeft(420));
        }
        l.event(Event::SettingsInfo(Box::new(Info { notification_permission_needed: true, ..Default::default() })));
        l.act(Action::Go(Location::parse("/preferences").unwrap()));
        l.wait(300);
        let [x, _, w, _] = rect(&l, "main-view");
        let [left, _, size, _] = rect(&l, "settings-page");
        let available = w.min(l.app().panels.main_width() as f32);
        assert_eq!(size, available.min(900.));
        assert_eq!(left, x + (available - size) / 2.);
        if scale == 1. {
            let (origin, expected, language, preview) = match width {
                800 => (336., 416., 334., 496.),
                1440 => (464., 900., 334., 476.),
                _ => (704., 900., 334., 476.),
            };
            assert_eq!((left, size), (origin, expected));
            assert_eq!(rect(&l, "Account")[1], 175.);
            // The fonts of Linux break some texts into another number of lines, which moves all that follows.
            if cfg!(target_os = "linux") {
                continue;
            }
            let places = [rect(&l, "Display preferences"), rect(&l, "desktop.settings.selectLanguage")].map(|r| r[1]);
            assert_eq!((places, rect(&l, "zoom-preview-70")), ([302., language], [origin + 56., preview, 80., 101.]));
            if width >= 1440 {
                let expected = [
                    ("Audio output", 1114.),
                    ("Volume controls", 1400.),
                    ("Library preferences", 2021.),
                    ("Video and Canvas", 2403.),
                    ("Profile visibility", 2610.),
                    ("Listening controls", 3296.),
                    ("Storage", 4256.),
                    ("Proxy settings", 4515.),
                ];
                assert_eq!(expected.map(|(section, _)| (section, rect(&l, section)[1])), expected);
            }
        }
        if let Some(dir) = &output {
            for query in ["", "gravify", "equalizer", "tr", "ses", "depolama"] {
                if query == "tr" {
                    key(&mut l, "Escape");
                    l.act(Action::Set(Setting::Language("tr".into())));
                    l.wait(100);
                } else if !query.is_empty() {
                    search(&mut l, query);
                }
                let base = format!("settings-{query}-{width}x{height}-{}", scale * 100.);
                std::fs::write(dir.join(format!("{base}.png")), l.png().unwrap()).unwrap();
                std::fs::write(dir.join(format!("{base}.json")), serde_json::to_vec(&l.outcome()).unwrap()).unwrap();
            }
        }
    }
}

fn sized(width: u32, height: u32) -> Lab {
    let mut l = Lab::new(&Setup { width, height, ..Default::default() }).unwrap();
    l.act(Action::DragLeft(if width == 800 { 320 } else { 420 }));
    l.act(Action::Go(Location::parse("/preferences").unwrap()));
    l.wait(300);
    l
}

#[test]
fn controls_have_the_measures_of_the_official_page() {
    let l = sized(1440, 900);
    let near = |id: &str, size: [f32; 2]| {
        let [_, _, w, h] = rect(&l, id);
        assert!((w - size[0]).abs() <= 1.5 && (h - size[1]).abs() <= 0.5, "{id}: {w} x {h}");
    };
    let words = |id: &str, width: f32| {
        let [_, _, w, h] = rect(&l, id);
        assert!(as_wide_as_words(w, width) && (h - 32.).abs() <= 0.5, "{id}: {w} x {h}");
    };
    near("desktop.settings.normalize", [42., 24.]);
    words("desktop.settings.streamingQuality", 133.);
    words("desktop.settings.loudnessEnvironment", 113.);
    near("explicit-badge", [16., 16.]);
    let caps: Vec<_> = l.outcome().elements.iter().filter(|e| e.name == "key-cap").map(|e| e.rect).collect();
    assert_eq!(caps.len(), 4);
    assert!(caps.iter().all(|r| r[3] == 28. && r[2] >= 24.), "{caps:?}");
    assert!(has(&l, "beta-badge"));
}

/// The selects of the whole page: what they show, how wide they are, how much of the row they have.
fn selects(l: &mut Lab) -> std::collections::BTreeMap<String, (f32, f32)> {
    let mut found = std::collections::BTreeMap::new();
    l.step(&Step::Hover(target("main-view"))).unwrap();
    let row = rect(l, "settings-page")[2] - 64.;
    let [_, top, _, height] = rect(l, "main-view");
    for _ in 0..60 {
        for [x, y, w, h] in l.outcome().elements.iter().filter(|e| e.name == "select").map(|e| e.rect) {
            if y < top || y + h > top + height {
                continue;
            }
            let area = rust_glass::prelude::rect(x, y, w, h);
            for m in l.painted().iter().filter(|m| area.contains(m.rect.center())) {
                let Painted::Text(text) = &m.what else { continue };
                let end = m.clip.max.x.min(x + w - 40.);
                assert!(m.rect.max.x <= end + 1.5, "{text} ends at {}, its room at {end}", m.rect.max.x);
                found.insert(text.to_string(), (w, row));
            }
        }
        l.step(&Step::Wheel(3.)).unwrap();
    }
    found
}

/// Unlike the official client, which cuts them in the middle of a letter. `docs/spec/settings.md`, "Select".
#[test]
fn a_select_shows_all_of_its_words_in_a_narrow_window() {
    for (language, first, wide_one) in
        [("en", "Automatic", "Auto-detect settings"), ("tr", "Otomatik", "Ayarları otomatik algıla")]
    {
        let [wide, narrow] = [(1440, 900), (800, 600)].map(|(width, height)| {
            let mut l = sized(width, height);
            l.act(Action::Set(Setting::Language(language.into())));
            selects(&mut l)
        });
        assert!(narrow.len() >= 8 && narrow.contains_key(first), "{narrow:?}");
        assert!(narrow.keys().eq(wide.keys()), "{narrow:?} {wide:?}");
        for (text, (width, row)) in narrow {
            // That of the proxy fills its row. The presets have a line of their own. No other one takes more than half.
            let wanted = match text.as_str() {
                text if text == wide_one => row,
                "Flat" | "Düz" => wide[&text].0,
                _ => wide[&text].0.min(row / 2.),
            };
            assert!((width - wanted).abs() < 0.1, "{text}: {width}, not {wanted}");
        }
    }
    let name = "Headphones (a rather long name of a USB device, the 2nd one)";
    let output = Output { id: "long".into(), name: name.into(), available: true, ..Default::default() };
    let mut l = sized(800, 600);
    l.event(Event::SettingsInfo(Box::new(Info { outputs: vec![output], ..Default::default() })));
    l.act(Action::Set(Setting::Output(Some("long".into()))));
    let found = selects(&mut l);
    let (_, (width, row)) = found.iter().find(|(text, _)| text.starts_with("Headphones")).unwrap();
    assert_eq!(*width, row / 2.);
}

/// What can be read in the window.
fn words(l: &Lab) -> Vec<String> {
    let seen = l.painted().iter().filter(|m| m.alpha > 0.5 && m.clip.contains(m.rect.center()));
    seen.filter_map(|m| if let Painted::Text(text) = &m.what { Some(text.trim().to_owned()) } else { None }).collect()
}

#[test]
fn the_keys_choose_each_of_the_languages_and_the_words_change_at_once() {
    use gravify_state::settings::Language;
    let id = "desktop.settings.selectLanguage";
    let mut l = sized(1000, 640);
    click(&mut l, id);
    for (n, language) in Language::ALL.iter().enumerate() {
        if n > 0 {
            key(&mut l, "Down");
            key(&mut l, "Enter");
            l.wait(300);
        }
        assert_eq!(l.app().settings.language(), *language);
        gravify_ui::words::speak(*language);
        let title = gravify_ui::words::known("Settings").to_owned();
        gravify_ui::words::speak(Language::English);
        let words = words(&l);
        assert!(words.contains(&title), "{language:?}: no {title:?} in {words:?}");
        assert!(words.iter().any(|w| w == language.name()), "{language:?}: {words:?}");
        if n > 0 {
            // The list closed with the choice and kept the focus. This opens it again.
            key(&mut l, "Down");
        }
    }
}

#[test]
fn the_list_of_languages_scrolls_to_the_one_that_is_on() {
    use gravify_state::settings::Language;
    let mut l = sized(1000, 640);
    l.act(Action::Set(Setting::Language("zh-TW".into())));
    l.wait(200);
    click(&mut l, "desktop.settings.selectLanguage");
    l.wait(200);
    let names =
        |l: &Lab| words(l).into_iter().filter(|w| Language::ALL.iter().any(|l| l.name() == w)).collect::<Vec<_>>();
    let last = names(&l);
    // The one in the select and the one in the list.
    assert_eq!(last.iter().filter(|w| *w == "繁體中文").count(), 2, "{last:?}");
    assert!(last.len() < 15 && !last.contains(&"English".to_owned()), "{last:?}");
    for _ in 1..Language::ALL.len() {
        key(&mut l, "Up");
    }
    l.wait(200);
    let first = names(&l);
    assert!(first.contains(&"English".to_owned()) && first.contains(&"Čeština".to_owned()), "{first:?}");
    key(&mut l, "Escape");
    assert_eq!(l.app().settings.language(), Language::TraditionalChinese, "looking chooses nothing");
}

#[test]
fn the_search_finds_rows_by_their_words_in_every_language() {
    use gravify_state::settings::Language;
    for language in Language::ALL {
        let mut l = page();
        l.act(Action::Set(Setting::Language(language.code().into())));
        l.wait(100);
        for (title, id) in
            [("Crossfade", "desktop.settings.crossfadeTracks"), ("Volume normalisation", "desktop.settings.normalize")]
        {
            gravify_ui::words::speak(*language);
            let title = gravify_ui::words::known(title).to_owned();
            gravify_ui::words::speak(Language::English);
            search(&mut l, &title);
            assert!(visible(&l, id), "{language:?}: {title}");
            assert!(!visible(&l, "desktop.settings.selectLanguage"), "{language:?}: {title} finds everything");
        }
    }
}

#[test]
fn a_long_button_breaks_its_words_in_a_narrow_window() {
    let height = |l: &Lab, id: &str| rect(l, id)[3];
    let (wide, narrow) = (sized(1440, 900), sized(800, 600));
    let id = "desktop.settings.offline-storage";
    assert_eq!(height(&wide, id), 32.);
    // Two lines, and with wider letters more of them.
    let high = height(&narrow, id);
    assert!(high == 48. || high > 48. && fonts_dir().is_none(), "{high}");
}

#[test]
fn links_in_the_text_open_the_browser() {
    let mut l = page();
    search(&mut l, "account privacy");
    click(&mut l, "link: View more options");
    assert!(l.effects().contains(&Effect::OpenUrl("https://www.spotify.com/account/privacy/".into())));
    for (words, id, address) in [
        ("import", "import-music", "https://www.spotify.com/import-music"),
        ("connected apps", "connected-apps", "https://www.spotify.com/account/apps/"),
        ("shuffle style", "link: Learn more", "https://support.spotify.com/article/shuffle-play/"),
    ] {
        search(&mut l, words);
        click(&mut l, id);
        assert!(l.effects().contains(&Effect::OpenUrl(address.into())), "{words}");
    }
}

#[test]
fn remote_playback_preserves_local_equalizer_choices() {
    let mut l = page();
    l.act(Action::Set(Setting::Preset("jazz".into())));
    l.event(Event::Devices(
        [gravify_state::Device { name: "Remote".into(), active: true, ..Default::default() }].into(),
    ));
    search(&mut l, "volume controls");
    assert!(has(&l, "disabled:desktop.equalizer.preset"));
    click(&mut l, "settings.equalizer");
    l.act(Action::Set(Setting::Preset("flat".into())));
    assert_eq!(l.app().settings.equalizer_preset, "jazz");
    assert!(l.app().settings.equalizer_enabled);
    l.event(Event::Devices([].into()));
    assert!(!has(&l, "disabled:desktop.equalizer.preset"));
}

#[test]
fn equalizer_rejects_duplicate_names_and_counts_combining_characters() {
    let mut l = page();
    search(&mut l, "equalizer");
    l.act(Action::Set(Setting::Band(0, 2.)));
    click(&mut l, "edit-preset");
    l.wait(350);
    type_in(&mut l, "Flat");
    click(&mut l, "save-preset");
    assert!(l.app().settings.custom_presets.is_empty());
    click(&mut l, "preset-name");
    key(&mut l, "ctrl+a");
    let letter = "e\u{301}";
    type_in(&mut l, &letter.repeat(101));
    assert!(visible(&l, "preset-count"));
    click(&mut l, "save-preset");
    assert!(l.app().settings.custom_presets.contains_key(&letter.repeat(100)));
}

#[test]
fn the_language_changes_every_page_at_once_and_the_service_is_asked_again() {
    let mut l = page();
    let home = Action::Go(Location::parse("/").unwrap());
    // Opens the folder in the library whose menu is looked at.
    click(&mut l, "library-item#2");
    l.act(Action::Go(Location::parse("/preferences").unwrap()));
    click(&mut l, "desktop.settings.selectLanguage");
    // The list is longer than its room.
    while !visible(&l, "menu-item: Türkçe") {
        key(&mut l, "Down");
    }
    click(&mut l, "menu-item: Türkçe");
    assert!(!l.outcome().elements.iter().any(|e| e.name.starts_with("restart:")));
    // Both languages find a row.
    for (words, found) in [("ekolayzer", true), ("Equalizer", true), ("sunucu", false)] {
        search(&mut l, words);
        assert_eq!((has(&l, "settings.equalizer"), has(&l, "network.proxy.mode")), (found, !found), "{words}");
    }
    l.act(home.clone());
    l.step(&Step::RightClick(target("Rename Folder"))).unwrap();
    assert!(visible(&l, "menu-item: Yeniden adlandır") && !has(&l, "menu-item: Rename"));
    key(&mut l, "Escape");
    let before = l.requests().len();
    l.act(Action::Set(Setting::Language("en".into())));
    l.act(Action::Go(Location::parse("/preferences").unwrap()));
    l.act(home);
    l.wait(100);
    assert!(l.requests()[before..].iter().any(|q| matches!(q, Query::Home(..))), "the texts of the service");
    l.step(&Step::RightClick(target("Rename Folder"))).unwrap();
    assert!(visible(&l, "menu-item: Rename"));
}

#[test]
fn keys_in_menus_work_in_both_languages_and_can_be_switched_off() {
    let mut l = Lab::new(&Setup { page: "/album/example".into(), ..Default::default() }).unwrap();
    let queued = |l: &Lab| l.effects().iter().filter(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))).count();
    for (language, on, expected) in [("en", true, 1), ("tr", true, 2), ("tr", false, 2), ("en", true, 3)] {
        l.act(Action::Set(Setting::Language(language.into())));
        l.act(Action::Set(Setting::Switch(Switch::Shortcuts, on)));
        l.step(&Step::RightClick(target("tracklist-row-title"))).unwrap();
        assert!(visible(&l, "context-menu"));
        key(&mut l, "q");
        assert_eq!(queued(&l), expected, "{language} {on}");
        key(&mut l, "Escape");
        l.wait(350);
    }
}

#[test]
fn clips_on_home_are_not_fetched_when_other_videos_or_motion_are_off() {
    let clips = |l: &mut Lab| {
        let before = l.requests().len();
        l.step(&Step::Hover(target("watch-card"))).unwrap();
        l.wait(50);
        l.step(&Step::Hover(target("home-button"))).unwrap();
        l.requests()[before..].iter().filter(|q| matches!(q, Query::Canvas(_))).count()
    };
    let watch = || Lab::new(&Setup { page: "/home?facet=watch".into(), ..Default::default() }).unwrap();
    assert!(clips(&mut watch()) > 0);
    for (switch, on) in [(Switch::OtherVideos, false), (Switch::Calm, true)] {
        let mut l = watch();
        l.act(Action::Set(Setting::Switch(switch, on)));
        assert_eq!(clips(&mut l), 0, "{switch:?}");
        l.act(Action::Set(Setting::Switch(switch, !on)));
        assert!(clips(&mut l) > 0, "{switch:?}");
    }
}

/// Linux and macOS cannot play them yet.
#[test]
fn where_covers_cannot_move_no_clip_is_fetched_or_begun() {
    for moves in [true, false] {
        let open = |page: &str| {
            let setup = Setup { page: page.into(), width: 1280, height: 900, playing: false, ..Default::default() };
            let mut l = Lab::new(&setup).unwrap();
            l.capabilities().canvas = moves;
            l
        };
        let mut home = open("/home?facet=watch");
        home.step(&Step::Hover(target("watch-card"))).unwrap();
        home.wait(50);
        assert_eq!(home.requests().iter().any(|q| matches!(q, Query::Canvas(_))), moves);
        let mut feed = open("/playlist/small");
        click(&mut feed, "watch-feed-entity-button");
        feed.wait(900);
        assert!(visible(&feed, "watch-feed-card"));
        assert_eq!(feed.video().wanted.is_some(), moves);
    }
}

#[test]
fn with_reduced_motion_a_page_is_in_its_place_from_the_first_picture() {
    for calm in [false, true] {
        let mut l = Lab::new(&Setup { page: "/preferences".into(), playing: false, ..Default::default() }).unwrap();
        search(&mut l, "reduce motion");
        if calm {
            click(&mut l, "gravify.reduce-motion");
        }
        assert_eq!(l.app().settings.reduce_motion, calm);
        l.act(Action::Go(Location::parse("/album/example").unwrap()));
        l.wait(50);
        let first = l.png().unwrap();
        l.wait(1000);
        assert_eq!(first == l.png().unwrap(), calm);
    }
}

#[test]
fn the_links_row_and_the_quality_reach_the_settings_and_old_values_are_mended() {
    let mut l = page();
    search(&mut l, "links");
    click(&mut l, "gravify.open-links");
    assert!(l.app().settings.open_spotify_links);
    let adjusts = "disabled:desktop.settings.automatic-downgrade";
    search(&mut l, "audio quality");
    assert!(has(&l, adjusts), "Automatic does it in any case");
    click(&mut l, "desktop.settings.streamingQuality");
    assert!(!has(&l, "menu-item: Low"), "it would sound like Normal");
    click(&mut l, "menu-item: High");
    assert!(!has(&l, adjusts));
    click(&mut l, "desktop.settings.automatic-downgrade");
    assert!(!l.app().settings.auto_adjust_quality);
    assert_eq!(l.app().settings.streaming_quality, AudioQuality::High);
    let old = Settings { streaming_quality: AudioQuality::Low, crossfade_ms: 0, ..Default::default() };
    l.event(Event::SettingsLoaded(Box::new(old)));
    assert_eq!(l.app().settings.streaming_quality, AudioQuality::Normal);
    assert_eq!(l.app().settings.crossfade_ms, 5000);
    l.event(Event::Devices(
        [gravify_state::Device { name: "Remote".into(), active: true, ..Default::default() }].into(),
    ));
    assert!(has(&l, "disabled:desktop.settings.streamingQuality"), "the other device chooses for itself");
}

#[test]
fn a_list_opens_where_it_stays() {
    let quality = "desktop.settings.streamingQuality";
    let mut l = page();
    search(&mut l, "audio quality");
    click(&mut l, quality);
    click(&mut l, "menu-item: Very high");
    click(&mut l, quality);
    let early = rect(&l, "menu-item: Very high")[1] - rect(&l, quality)[1];
    l.wait(600);
    let late = rect(&l, "menu-item: Very high")[1] - rect(&l, quality)[1];
    assert!((late - early).abs() <= 10., "{early} and then {late}");
}

#[test]
fn lossless_is_offered_to_accounts_that_may_have_it() {
    let account = |lossless| {
        let found = gravify_model::AccountSettings {
            allow_explicit: true,
            explicit_locked: false,
            autoplay: true,
            share_activity: true,
            all_followers: Some(true),
            top_artists: true,
            new_playlists_public: Some(true),
            private_session_seconds: None,
            jam: gravify_model::jam::Tier::None,
            lossless,
        };
        Event::Answer(Query::AccountSettings, Ok(gravify_state::Answer::AccountSettings(found)))
    };
    let quality = "desktop.settings.streamingQuality";
    let mut l = page();
    search(&mut l, "audio quality");
    click(&mut l, quality);
    assert!(has(&l, "menu-item: Very high") && !has(&l, "menu-item: Lossless"));
    click(&mut l, "menu-item: Very high");
    l.event(account(true));
    click(&mut l, quality);
    click(&mut l, "menu-item: Lossless");
    assert_eq!(l.app().settings.streaming_quality, AudioQuality::Lossless);
    // The choice stays visible when the right to it is gone.
    l.event(account(false));
    click(&mut l, quality);
    assert!(has(&l, "menu-item: Lossless"));
}

#[test]
fn compact_library_and_friend_activity_change_the_window_at_once() {
    let mut l = page();
    let high = rect(&l, "library-item")[3];
    search(&mut l, "compact library");
    click(&mut l, "settings.library.compact-mode");
    l.wait(500);
    assert!(rect(&l, "library-item")[3] < high);
    let panel = |l: &Lab| l.app().panels.right_panel.open();
    search(&mut l, "friends");
    let was = l.app().settings.show_friend_activity;
    for on in [!was, was, !was] {
        click(&mut l, "settings.showFriendActivity");
        assert_eq!(panel(&l) == Some(RightPanel::FriendActivity), on);
    }
}

/// At 800 points "Import library" has no room for one line. The client squeezes its sign then, from 12 to 8 px in a
/// button of 109, and begins the words at the left edge of the button.
#[test]
fn a_button_without_the_room_for_its_words_squeezes_its_sign_with_them() {
    let look = |width| {
        let setup = Setup { page: "/preferences".into(), width, height: 600, ..Default::default() };
        let mut l = Lab::new(&setup).unwrap();
        search(&mut l, "import");
        let [left, top, w, h] = rect(&l, "import-music");
        let area = rust_glass::prelude::Rect::from_min_size(
            rust_glass::prelude::vec2(left, top),
            rust_glass::prelude::vec2(w, h),
        );
        let inside = || l.painted().iter().filter(|m| m.alpha > 0. && area.contains(m.rect.center()));
        let words = inside().find(|m| matches!(m.what, Painted::Text(_))).unwrap().rect;
        let sign = inside().find(|m| matches!(m.what, Painted::Icon(_))).unwrap().rect;
        (words.min.x - left, sign.width(), left + w - sign.max.x)
    };
    let (words, sign, right) = look(800);
    assert!(
        (words - 16.).abs() < 0.6 && (8. ..10.).contains(&sign) && (right - 16.).abs() < 0.1,
        "{words} {sign} {right}"
    );
    let (words, sign, right) = look(1440);
    assert!((words - 16.).abs() < 0.6 && sign == 12. && (right - 16.).abs() < 0.1, "{words} {sign} {right}");
}

#[test]
fn the_audience_menu_says_how_many_people_and_what_each_choice_means() {
    for (width, height) in [(1440, 900), (800, 600)] {
        for language in ["en", "tr"] {
            let mut l = Lab::new(&Setup { page: "/preferences".into(), width, height, ..Setup::default() }).unwrap();
            l.act(Action::Set(Setting::Language(language.into())));
            search(&mut l, if language == "en" { "Who can view" } else { "kimler görebilir" });
            click(&mut l, "select");
            l.wait(300);
            let all = l.outcome().elements;
            let of = |start: &str| all.iter().filter(|e| e.name.starts_with(start)).cloned().collect::<Vec<_>>();
            let (rows, notes) = (of("menu-item: "), of("menu-note"));
            assert_eq!((rows.len(), notes.len()), (2, 2), "{width} {language}");
            assert!(rows[1].name.ends_with("(12)"), "{}", rows[1].name);
            for (row, note) in rows.iter().zip(&notes) {
                assert_eq!(row.rect, row.visible, "cut off");
                let end = |r: [f32; 4]| (r[0] + r[2], r[1] + r[3]);
                assert!(end(note.rect).0 <= end(row.rect).0 - 40. && end(note.rect).1 <= end(row.rect).1 - 8.);
                assert!(end(row.rect).0 <= width as f32 - 12.);
            }
            assert_eq!(rows[0].rect[1] + rows[0].rect[3], rows[1].rect[1]);
            l.step(&Step::Click(target(&rows[1].name))).unwrap();
            assert!(!l.app().settings.all_followers);
        }
    }
}
