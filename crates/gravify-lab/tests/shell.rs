use gravify_lab::{fake, Hand, Lab, Setup, Step, Target};
use gravify_model::{Episode, PlaylistItemContent, Uri};
use gravify_state::{
    dialogs::{SleepTimer, TimerOptions},
    player::Playing,
    Change, Command, Device, Effect, Event, PlayingKind, Repeat, RightPanel, Route, Shuffle,
};
use gravify_ui::{
    rust_glass::{rect, vec2},
    shell::DesktopCommand,
    WindowRequest,
};
use std::sync::Arc;

fn name(id: &str) -> Target {
    Target::Name(id.into())
}
fn click(l: &mut Lab, id: &str) {
    l.step(&Step::Click(name(id))).unwrap();
}
fn key(l: &mut Lab, key: &str) {
    l.step(&Step::Key(key.into())).unwrap();
}
fn lab() -> Lab {
    Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap()
}

#[test]
fn navigation_and_window_requests() {
    let mut l = lab();
    assert!(l.window_requests().contains(&WindowRequest::MaximizeRect(rect(1350.0, 0.0, 45.0, 64.0))));
    click(&mut l, "Maximize");
    click(&mut l, "Minimize");
    click(&mut l, "Close");
    for command in [WindowRequest::Maximize, WindowRequest::Minimize, WindowRequest::Close] {
        assert!(l.window_requests().contains(&command));
    }
    assert!(!l.window_requests().contains(&WindowRequest::StartDrag));
    l.step(&Step::Drag(Target::At(300.0, 32.0), Target::At(340.0, 32.0))).unwrap();
    assert!(l.window_requests().contains(&WindowRequest::StartDrag));
    click(&mut l, "home-button");
    assert_eq!(l.app().page().route, Route::Home);
    click(&mut l, "top-bar-back-button");
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    click(&mut l, "top-bar-forward-button");
    click(&mut l, "browse-button");
    click(&mut l, "whats-new-feed-button");
    assert_eq!(l.app().page().route, Route::WhatsNew);
    click(&mut l, "whats-new-feed-button");
    assert_eq!(l.app().page().route, Route::Browse);
    click(&mut l, "friend-activity-button");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::FriendActivity));
    click(&mut l, "user-widget-link");
    click(&mut l, "menu-item: Settings");
    assert_eq!(l.app().page().route, Route::Settings);
    click(&mut l, "application-menu-button");
    click(&mut l, "menu-item: Playback");
    click(&mut l, "menu-item: Next");
    assert!(l.effects().contains(&Effect::Player(Command::Next)));
}

#[test]
fn search_stays_put_until_submission() {
    let mut l = lab();
    click(&mut l, "search-input");
    assert!(l.find(&name("search-dropdown")).is_ok());
    l.step(&Step::Type("lights".into())).unwrap();
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    key(&mut l, "Down");
    key(&mut l, "Escape");
    assert!(l.find(&name("clear-button")).is_ok());
    key(&mut l, "Escape");
    assert!(l.find(&name("clear-button")).is_err());
    key(&mut l, "Escape");
    assert!(l.find(&name("search-dropdown")).is_err());
    click(&mut l, "search-input");
    l.step(&Step::Type("tea".into())).unwrap();
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route.path(), "/search/tea");
    key(&mut l, "ctrl+l");
    l.step(&Step::Type("https://open.spotify.com/album/abc".into())).unwrap();
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route.path(), "/album/abc");
}

#[test]
fn narrow_search_and_recent_row_actions() {
    let mut l = Lab::new(&Setup { width: 800, height: 600, ..Default::default() }).unwrap();
    assert_eq!(l.find(&name("search-input")), Ok(vec2(216.0, 32.0)));
    click(&mut l, "search-icon");
    assert_eq!(l.find(&name("search-input")), Ok(vec2(392.5, 32.0)));
    assert!(l.find(&name("friend-activity-button")).is_err());
    key(&mut l, "Down");
    key(&mut l, "shift+Enter");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    key(&mut l, "Right");
    key(&mut l, "Enter");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::ForgetSearches(Some(_))))));
    l.step(&Step::Hover(name("search-dropdown"))).unwrap();
    l.step(&Step::Wheel(20.0)).unwrap();
    l.wait(1500);
    click(&mut l, "clear-recent-searches");
    assert!(l.app().dialog.is_some());
}

#[test]
fn playback_and_seek_commit_once() {
    let mut l = lab();
    l.event(Event::Queue(fake::queue(1, 2, 0)));
    l.step(&Step::Hover(name("control-button-skip-forward"))).unwrap();
    l.wait(250);
    assert!(l.find(&name("next-item-tooltip")).is_ok());
    click(&mut l, "control-button-playpause");
    assert!(l.effects().contains(&Effect::Player(Command::Resume)));
    click(&mut l, "control-button-repeat");
    assert_eq!(l.app().player.repeat.get(), Repeat::Context);
    click(&mut l, "control-button-repeat");
    assert_eq!(l.app().player.repeat.get(), Repeat::Track);
    click(&mut l, "control-button-shuffle");
    click(&mut l, "menu-item: Smart Shuffle");
    assert_eq!(l.app().player.shuffle.get(), Shuffle::Smart);
    l.step(&Step::Drag(name("playback-progressbar"), Target::At(1100.0, 870.0))).unwrap();
    let seeks: Vec<_> = l
        .effects()
        .iter()
        .filter_map(|e| if let Effect::Player(Command::SeekTo(n)) = e { Some(*n) } else { None })
        .collect();
    assert_eq!(seeks, [l.app().player.duration_ms]);
    key(&mut l, "Left");
    assert!(l.effects().contains(&Effect::Player(Command::SeekTo(l.app().player.duration_ms - 5000))));
    click(&mut l, "cover-art-button");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    click(&mut l, "control-button-queue");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Queue));
    click(&mut l, "connect-device-button");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Devices));
}

#[test]
fn volume_and_unavailable_controls() {
    let mut l = lab();
    l.step(&Step::Hover(name("volume-bar"))).unwrap();
    l.step(&Step::Wheel(1.0)).unwrap();
    let vol = l.app().player.volume.get().unwrap();
    assert!((vol - 0.52).abs() < 0.001);
    click(&mut l, "volume-bar-toggle-mute-button");
    assert_eq!(l.app().player.volume.get(), Some(0.0));
    click(&mut l, "volume-bar-toggle-mute-button");
    assert_eq!(l.app().player.volume.get(), Some(vol));
    l.event(Event::Player(Default::default()));
    let n = l.effects().len();
    for id in [
        "control-button-skip-forward",
        "control-button-skip-back",
        "control-button-playpause",
        "volume-bar-toggle-mute-button",
        "playback-progressbar",
    ] {
        click(&mut l, id);
    }
    assert_eq!(l.effects().len(), n);
}

#[test]
fn episode_and_connect() {
    let mut l = lab();
    let mut report = fake::playing();
    report.allowed.speed = true;
    report.playing = Some(Arc::new(Playing {
        uid: "episode".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Episode(Box::new(Episode {
            uri: Uri::episode("story"),
            name: "The long road home".into(),
            show_name: "Night stories".into(),
            show_uri: Some(Uri::show("night")),
            ..Default::default()
        })),
    }));
    l.event(Event::Devices(Arc::from([Device { name: "Kitchen".into(), active: true, ..Default::default() }])));
    l.event(Event::TimerOptions(Some(TimerOptions { duration: true, end: true, ..Default::default() })));
    l.event(Event::Player(Box::new(report)));
    assert_eq!(l.find(&name("control-button-playpause")), Ok(vec2(720.0, 820.0)));
    click(&mut l, "control-button-seek-forward-15");
    assert!(l.effects().contains(&Effect::Player(Command::SeekTo(87000))));
    click(&mut l, "control-button-playback-speed");
    click(&mut l, "menu-item: 1.2x");
    assert!(l.effects().contains(&Effect::Player(Command::SetSpeed(1.2))));
    click(&mut l, "control-button-sleep-timer");
    click(&mut l, "menu-item: 15 min");
    assert!(l.effects().contains(&Effect::Change(Change::Timer(SleepTimer::Minutes(15)))));
    click(&mut l, "connect-bar");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Devices));
    click(&mut l, "context-item-link");
    assert_eq!(l.app().page().route.path(), "/episode/story");
    click(&mut l, "now-playing-artist");
    assert_eq!(l.app().page().route.path(), "/show/night");
}

#[test]
fn reference_bounds_for_menu_and_talk_controls() {
    for (width, height, menu_height) in [(800, 600, 485.0), (1440, 900, 560.0), (1920, 1080, 591.0)] {
        let mut l = Lab::new(&Setup { width, height, page: "/album/x".into(), ..Default::default() }).unwrap();
        let mut report = fake::playing();
        report.playing = Some(Arc::new(Playing {
            uid: "podcast".into(),
            kind: PlayingKind::Audio,
            item: PlaylistItemContent::Episode(Box::new(Episode {
                uri: Uri::episode("story"),
                name: "مرحبا بالعالم".repeat(64).into(),
                ..Default::default()
            })),
        }));
        report.allowed.speed = true;
        l.event(Event::Player(Box::new(report)));
        click(&mut l, "user-widget-link");
        let out = l.outcome();
        let bounds = |name: &str| out.elements.iter().find(|e| e.name == name).unwrap().rect;
        assert_eq!(bounds("user-widget-menu"), [width as f32 - 487.0, 64.0, 336.0, menu_height]);
        assert_eq!(bounds("user-widget-avatar")[2], 32.0);
        let play = bounds("control-button-playpause");
        assert!((play[0] - if width == 800 { 377.0 } else { width as f32 * 0.5 - 16.0 }).abs() <= 1.0);
        let (speed, seek, timer, progress, rail_width) = match width {
            800 => (249., 289., 505., 301., 198.),
            1440 => (576., 616., 832., 493., 454.),
            _ => (816., 856., 1072., 657., 606.),
        };
        for (name, x, y, w, h) in [
            ("control-button-playback-speed", speed, height as f32 - 72., 32., 32.),
            ("control-button-seek-back-15", seek, height as f32 - 72., 32., 32.),
            ("control-button-sleep-timer", timer, height as f32 - 72., 52., 32.),
            ("playback-progressbar", progress, height as f32 - 30., rail_width, 12.),
        ] {
            let actual = bounds(name);
            assert!(
                actual.into_iter().zip([x, y, w, h]).all(|(a, b)| (a - b).abs() <= 1.),
                "{width} {name} {actual:?}"
            );
        }
        let volume = bounds("volume-bar");
        assert!((volume[2] - if width == 800 { 104.0 } else { 125.0 }).abs() <= 1.0);
    }
}

fn seen(l: &Lab, id: &str) -> bool {
    l.find(&name(id)).is_ok()
}

fn talk(l: &mut Lab, episode: Episode) {
    let mut report = fake::playing();
    report.playing = Some(Arc::new(Playing {
        uid: "talk".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Episode(Box::new(episode)),
    }));
    l.event(Event::Player(Box::new(report)));
}

#[test]
fn a_menu_opened_by_keyboard_waits_for_the_next_key() {
    let mut l = lab();
    key(&mut l, "Tab");
    assert!(seen(&l, "skip-to-content"));
    key(&mut l, "Tab");
    key(&mut l, "Enter");
    assert!(seen(&l, "menu-item: File"));
    // The first arrow goes to the first row, and Enter then belongs to the menu, not to the button behind it.
    key(&mut l, "Down");
    key(&mut l, "Enter");
    assert!(seen(&l, "menu-item: New Playlist"));
    key(&mut l, "Left");
    assert!(seen(&l, "menu-item: File"));
    key(&mut l, "Escape");
    assert!(!seen(&l, "menu-item: File"));
}

#[test]
fn enter_without_a_highlighted_row_runs_nothing() {
    let mut l = lab();
    click(&mut l, "user-widget-link");
    l.step(&Step::Hover(Target::At(500.0, 500.0))).unwrap();
    key(&mut l, "Enter");
    assert!(!l.window_requests().contains(&WindowRequest::Desktop(DesktopCommand::Account)));
    assert!(seen(&l, "user-widget-menu"));
    key(&mut l, "Tab");
    assert!(!seen(&l, "user-widget-menu"));
}

#[test]
fn a_long_application_menu_is_shown_whole_and_its_button_closes_it() {
    let mut l = lab();
    click(&mut l, "application-menu-button");
    click(&mut l, "menu-item: Edit");
    assert!(seen(&l, "menu-item: Undo") && seen(&l, "menu-item: Preferences..."));
    click(&mut l, "application-menu-button");
    assert!(!seen(&l, "shell-menu"));
}

#[test]
fn the_menu_names_whether_the_graphics_card_draws_now() {
    use gravify_state::settings::{Info, Switch};
    let mut l = lab();
    for (now, setting, says) in [(true, false, "Disable"), (false, true, "Enable")] {
        // The switch in the settings only counts after the next start.
        l.act(gravify_state::Action::Set(gravify_state::Setting::Switch(Switch::Hardware, setting)));
        l.event(Event::SettingsInfo(Box::new(Info { active_hardware: Some(now), ..Info::default() })));
        click(&mut l, "application-menu-button");
        click(&mut l, "menu-item: Help");
        click(&mut l, "menu-item: Troubleshooting");
        assert!(seen(&l, &format!("menu-item: {says} Hardware Acceleration and Restart")), "{says}");
        click(&mut l, "application-menu-button");
    }
}

#[test]
fn the_lens_focuses_the_open_search_field() {
    let mut l = lab();
    click(&mut l, "search-icon");
    assert!(seen(&l, "search-dropdown"));
}

#[test]
fn search_opens_with_ctrl_l_only() {
    let mut l = lab();
    for keys in ["ctrl+alt+l", "ctrl+shift+l"] {
        key(&mut l, keys);
        assert!(!seen(&l, "search-dropdown"), "{keys}");
    }
}

#[test]
fn a_new_list_of_suggestions_clears_the_highlight() {
    let mut l = lab();
    key(&mut l, "ctrl+l");
    // The second letter waits for its turn, so the arrow still sees the list of the first one.
    l.step(&Step::Type("t".into())).unwrap();
    l.step(&Step::Type("e".into())).unwrap();
    key(&mut l, "Down");
    l.wait(300);
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route.path(), "/search/te");
}

#[test]
fn the_search_dropdown_scrolls_as_a_whole() {
    let mut l = lab();
    click(&mut l, "search-input");
    l.step(&Step::Hover(name("search-dropdown"))).unwrap();
    assert!(!seen(&l, "clear-recent-searches"));
    let covers = |l: &Lab| {
        let out = l.outcome();
        out.elements
            .iter()
            .filter(|e| e.name == "search-suggestion-cover" && e.visible[2] > 0.0 && e.visible[3] > 0.0)
            .count()
    };
    assert_eq!(covers(&l), 6);
    l.step(&Step::Wheel(20.0)).unwrap();
    l.wait(1500);
    assert!(seen(&l, "clear-recent-searches"));
}

#[test]
fn modified_arrows_run_their_global_command_once_even_with_slider_focus() {
    let mut l = lab();
    click(&mut l, "volume-slider");
    let n = l.effects().len();
    for keys in ["ctrl+Right", "shift+Right", "alt+Left", "ctrl+Up"] {
        key(&mut l, keys);
    }
    assert!(matches!(
        &l.effects()[n..],
        [Effect::Player(Command::Next), Effect::Player(Command::SeekTo(77000)), Effect::Player(Command::SetVolume(_))]
    ));
    let before = l.app().player.volume.get().unwrap();
    key(&mut l, "Right");
    assert!((l.app().player.volume.get().unwrap() - before - 0.1).abs() < 0.001);
}

#[test]
fn a_chapter_saves_its_audiobook() {
    let mut l = lab();
    talk(
        &mut l,
        Episode {
            uri: Uri::episode("one"),
            name: "Chapter one".into(),
            is_chapter: true,
            show_uri: Some(Uri::show("book")),
            ..Default::default()
        },
    );
    click(&mut l, "player-add-button");
    let save = |to| Effect::Change(Change::Save { uris: Arc::from([Uri::show("book")]), to });
    assert!(l.effects().contains(&save(true)) || l.effects().contains(&save(false)));
    click(&mut l, "context-item-link");
    assert_eq!(l.app().page().route, Route::Show("book".into()));
}

#[test]
fn closing_the_shuffle_menu_does_not_count_as_showing_it() {
    let mut l = lab();
    let before = l.app().player.shuffle.get();
    for _ in 0..5 {
        click(&mut l, "control-button-shuffle");
    }
    assert_eq!(l.app().player.shuffle.get(), before);
    assert!(seen(&l, "menu-item: Smart Shuffle"));
}

#[test]
fn submitting_the_address_of_the_open_page_empties_the_field() {
    let mut l = lab();
    click(&mut l, "search-input");
    l.step(&Step::Type("https://open.spotify.com/album/x".into())).unwrap();
    assert!(seen(&l, "clear-button"));
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route.path(), "/album/x");
    assert!(!seen(&l, "clear-button"));
}

#[test]
fn next_clears_repeat_one_even_before_the_repeat_reply_arrives() {
    let mut l = lab();
    click(&mut l, "control-button-repeat");
    click(&mut l, "control-button-repeat");
    assert_eq!(l.app().player.repeat.get(), Repeat::Track);
    click(&mut l, "control-button-skip-forward");
    assert_eq!(l.app().player.repeat.get(), Repeat::Off);
    assert_eq!(l.effects().last(), Some(&Effect::Player(Command::Next)));
    // The engine reports the state of the old item once more while skipping.
    let mut stale = fake::playing();
    stale.repeat = Repeat::Track;
    l.event(Event::Player(Box::new(stale)));
    assert_eq!(l.app().player.repeat.get(), Repeat::Off);
    l.event(Event::Player(Box::new(fake::playing())));
    assert!(l.app().player.repeat.is_confirmed());
}

#[test]
fn a_question_mark_in_the_search_field_is_text() {
    let mut l = lab();
    key(&mut l, "ctrl+l");
    key(&mut l, "shift+/");
    assert_eq!(l.app().dialog, None);
    l.step(&Step::Click(Target::At(700.0, 5.0))).unwrap();
    key(&mut l, "shift+/");
    assert_eq!(l.app().dialog, Some(gravify_state::Dialog::Shortcuts));
}

#[test]
fn without_an_account_the_window_can_be_moved_and_closed() {
    let mut l = lab();
    l.event(gravify_state::Event::SignedOut);
    assert!(seen(&l, "login-page"));
    l.step(&Step::Drag(Target::At(600.0, 20.0), Target::At(600.0, 60.0))).unwrap();
    assert!(l.window_requests().contains(&WindowRequest::StartDrag));
    click(&mut l, "Close");
    assert!(l.window_requests().contains(&WindowRequest::Close));
    assert!(!seen(&l, "global-nav-bar"));
}

/// Windows takes all that the mouse does while it moves a window, also the second of two clicks.
#[test]
fn a_click_on_the_title_bar_does_not_begin_to_move_the_window() {
    for account in [true, false] {
        let mut l = lab();
        if !account {
            l.event(gravify_state::Event::SignedOut);
        }
        l.step(&Step::Click(Target::At(300., 32.))).unwrap();
        // A hand that is not quite still.
        l.step(&Step::Drag(Target::At(300., 32.), Target::At(302., 33.))).unwrap();
        assert!(!l.window_requests().contains(&WindowRequest::StartDrag));
        l.wait(1000);
        l.step(&Step::DoubleClick(Target::At(300., 32.))).unwrap();
        let asked = l.window_requests();
        assert!(asked.contains(&WindowRequest::Maximize) && !asked.contains(&WindowRequest::StartDrag));
    }
}

/// The window goes along with the pointer, so the next press is at the same place in it.
#[test]
fn a_press_right_after_moving_the_window_a_little_is_no_double_click() {
    let mut l = lab();
    let hand = |x, down, up| Step::Input(Hand { at: Some((x, 32.)), down, up, wheel: 0. });
    for step in [hand(300., true, false), hand(304.5, false, false), hand(304.5, false, true), hand(304.5, true, false)]
    {
        l.step(&step).unwrap();
    }
    assert!(l.window_requests().contains(&WindowRequest::StartDrag));
    assert!(!l.window_requests().contains(&WindowRequest::Maximize));
    l.step(&hand(304.5, false, true)).unwrap();
    l.step(&hand(304.5, true, true)).unwrap();
    assert!(l.window_requests().contains(&WindowRequest::Maximize), "two clicks without a movement still are one");
}

#[test]
fn an_address_without_a_page_says_so() {
    let l = Lab::new(&Setup { page: "/nonexistent-route".into(), ..Default::default() }).unwrap();
    assert!(l.outcome().elements.iter().any(|e| e.name == "error-page"));
}

/// On macOS the round buttons of the window stand in our bar, and the bar moves the window.
#[test]
fn the_buttons_of_macos_have_room_in_the_bar() {
    let lead = 72.;
    for (width, height) in [(800, 600), (1000, 700), (1440, 900)] {
        let mut l = Lab::new(&Setup { page: "/album/x".into(), width, height, ..Default::default() }).unwrap();
        let window = l.window_state();
        (window.native_frame, window.lead) = (true, lead);
        l.wait(50);
        let marks = l.outcome().elements;
        let area = |id: &str| marks.iter().find(|m| m.name == id).unwrap_or_else(|| panic!("{id}")).rect;
        assert!(!marks.iter().any(|m| ["Minimize", "Maximize", "Close"].contains(&m.name.as_str())));
        let row = ["application-menu-button", "top-bar-back-button", "top-bar-forward-button", "home-button"];
        let mut end = lead;
        for id in row {
            let [x, _, w, _] = area(id);
            assert!(x >= end, "{id} at {x} begins before {end}, {width} wide");
            end = x + w;
        }
        // Below the buttons of the bar and above the page nothing can be pressed.
        assert!(!l.window_requests().contains(&WindowRequest::StartDrag));
        l.step(&Step::Click(Target::At(area("home-button")[0] - 4., 32.))).unwrap();
        assert!(l.window_requests().contains(&WindowRequest::StartDrag), "{width} wide");
    }
}

#[test]
fn a_title_bar_of_the_system_is_what_moves_the_window() {
    let mut l = lab();
    l.window_state().native_frame = true;
    l.step(&Step::Click(Target::At(300., 32.))).unwrap();
    assert!(!l.window_requests().contains(&WindowRequest::StartDrag));
}

fn decoded(l: &mut Lab) -> (usize, Vec<u8>) {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    (frame.width as usize, pixels)
}

#[test]
fn what_is_typed_into_the_search_stands_as_high_as_the_hint() {
    for scale in [1., 1.25, 1.5, 2.] {
        let (width, height) = ((1440. * scale) as u32, (900. * scale) as u32);
        let mut l = Lab::new(&Setup { width, height, scale, ..Setup::default() }).unwrap();
        // The first row with ink in the W, which both begin with.
        let top = |l: &mut Lab| {
            let field = l.outcome().elements.into_iter().find(|e| e.name == "search-input").unwrap().rect;
            let (width, pixels) = decoded(l);
            let at = |x: usize, y: usize| i32::from(pixels[(y * width + x) * 4]);
            let px = |v: f32| (v * scale) as usize;
            let left = px(field[0] + 49.);
            let ground = at(left, px(field[1] + 8.));
            let ink = |y: &usize| (left..left + px(14.)).any(|x| (at(x, *y) - ground).abs() > 60);
            (px(field[1] + 10.)..px(field[1] + 40.)).find(ink).unwrap()
        };
        let hint = top(&mut l);
        click(&mut l, "search-input");
        l.step(&Step::Type("What".into())).unwrap();
        l.wait(300);
        assert_eq!(top(&mut l), hint, "at {scale}");
    }
}

#[test]
fn a_song_that_smart_shuffle_chose_says_so_before_its_artists() {
    for (width, height) in [(1440, 900), (800, 600)] {
        let mut l = Lab::new(&Setup { page: "/album/x".into(), width, height, ..Default::default() }).unwrap();
        let byline =
            |l: &Lab| l.outcome().elements.into_iter().find(|e| e.name == "now-playing-widget-v2-byline").unwrap().rect;
        let before = byline(&l);
        assert!(!seen(&l, "enhance-badge"));
        let mut queue = fake::queue(0, 3, 0);
        queue.current_source = gravify_state::QueueSource::Suggestion;
        l.event(Event::Queue(queue.clone()));
        l.step(&Step::Hover(name("enhance-badge"))).unwrap();
        l.wait(1000);
        assert_eq!(byline(&l)[0], before[0] + 16.);
        assert!(seen(&l, "hover-or-focus-tooltip"));
        queue.current_source = gravify_state::QueueSource::User;
        l.event(Event::Queue(queue));
        assert!(!seen(&l, "enhance-badge"));
    }
}

#[test]
fn the_tooltips_of_the_player_stand_above_its_bar() {
    for (width, theme) in [(1440, "gravify"), (800, "gravify"), (1440, "original"), (800, "original")] {
        let mut l = Lab::new(&Setup { page: "/album/x".into(), width, ..Default::default() }).unwrap();
        l.theme(theme).unwrap();
        let mut queue = fake::queue(1, 3, 0);
        queue.current_source = gravify_state::QueueSource::Suggestion;
        l.event(Event::Queue(queue));
        let of = |l: &Lab, name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect);
        let bar = of(&l, "now-playing-bar").unwrap();
        let mut seen = 0;
        for control in [
            "enhance-badge",
            "control-button-shuffle",
            "control-button-skip-back",
            "control-button-playpause",
            "control-button-skip-forward",
            "control-button-repeat",
            "lyrics-button",
            "control-button-queue",
            "volume-bar-toggle-mute-button",
            "fullscreen-mode-button",
        ] {
            l.step(&Step::Hover(name("main-view"))).unwrap();
            l.wait(400);
            let Some(at) = of(&l, control) else { continue };
            l.step(&Step::Hover(Target::At(at[0] + at[2] / 2., at[1] + at[3] / 2.))).unwrap();
            l.wait(1200);
            let Some(tip) = of(&l, "hover-or-focus-tooltip").or_else(|| of(&l, "next-item-tooltip")) else { continue };
            let gap = bar[1] - (tip[1] + tip[3]);
            assert!((0. ..=16.).contains(&gap), "{control} at {width} in {theme}: {tip:?} {bar:?}");
            seen += 1;
        }
        assert!(seen >= 7, "{seen} at {width} in {theme}");
    }
}
