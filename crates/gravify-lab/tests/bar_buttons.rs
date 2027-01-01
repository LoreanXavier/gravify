//! The buttons of the player bar that a person takes out, and the strip of the closed panel on the right.
//! `GRAVIFY_LAB_OUT=<folder>` keeps the pictures.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::{Episode, PlaylistItemContent, Uri};
use gravify_state::dialogs::TimerOptions;
use gravify_state::player::Playing;
use gravify_state::settings::Switch;
use gravify_state::{Action, BarButton, BuiltIn, Event, PlayingKind, RightPanel, Setting};
use gravify_ui::WindowRequest;
use std::sync::Arc;

fn name(name: &str) -> Target {
    Target::Name(name.into())
}

fn lab(width: u32, theme: &str, right: Option<RightPanel>) -> Lab {
    let setup =
        Setup { page: "/playlist/showcase".into(), width, height: 900, right, showcase: true, ..Setup::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.theme(theme).unwrap();
    l.wait(600);
    l
}

fn show(l: &mut Lab, button: BarButton, on: bool) {
    l.act(Action::Set(Setting::BarButton(button, on)));
}

fn strip(l: &mut Lab, on: bool) {
    l.act(Action::Set(Setting::Switch(Switch::Strip, on)));
}

fn place(l: &Lab, name: &str) -> Option<[f32; 4]> {
    l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect)
}

fn talk(l: &mut Lab) {
    let mut report = fake::playing();
    report.allowed.speed = true;
    report.playing = Some(Arc::new(Playing {
        uid: "talk".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Episode(Box::new(Episode {
            uri: Uri::episode("story"),
            name: "The long road home".into(),
            show_name: "Night stories".into(),
            ..Default::default()
        })),
    }));
    l.event(Event::Player(Box::new(report)));
}

/// What the lab calls each of them. The sleep timer has two, one of them for what is spoken.
fn marks(button: BarButton) -> &'static [&'static str] {
    match button {
        BarButton::Shuffle => &["control-button-shuffle"],
        BarButton::Speed => &["control-button-playback-speed"],
        BarButton::Back => &["control-button-seek-back-15"],
        BarButton::Previous => &["control-button-skip-back"],
        BarButton::Next => &["control-button-skip-forward"],
        BarButton::Forward => &["control-button-seek-forward-15"],
        BarButton::Repeat => &["control-button-repeat"],
        BarButton::KeyTempo => &["key-tempo-button"],
        BarButton::JumpToSong => &["jump-to-song"],
        BarButton::SleepTimer => &["sleep-timer", "control-button-sleep-timer"],
        BarButton::LoopPart => &["loop-part"],
        BarButton::SongMarks => &["song-marks"],
        BarButton::Lyrics => &["lyrics-button"],
        BarButton::NowPlaying => &["now-playing-view-button"],
        BarButton::Queue => &["control-button-queue"],
        BarButton::Devices => &["connect-device-button"],
        BarButton::Volume => &["volume-bar"],
        BarButton::Miniplayer => &["pip-toggle-button"],
        BarButton::FullScreen => &["fullscreen-mode-button"],
    }
}

/// What is wrong with the bar as it is now.
fn wrong(l: &Lab, hidden: &[BarButton]) -> Vec<String> {
    let mut wrong = Vec::new();
    let all = l.outcome().elements;
    let find = |name: &str| all.iter().find(|e| e.name == name);
    let bar = find("now-playing-bar").unwrap().rect;
    for name in hidden.iter().flat_map(|b| marks(*b)) {
        if find(name).is_some() {
            wrong.push(format!("{name} is still there"));
        }
    }
    let mut last = [f32::MIN; 2];
    let play = ["control-button-playpause"];
    let (row, end) = BarButton::ALL.split_at(7);
    let row: Vec<_> = row.iter().flat_map(|b| marks(*b)).chain(&play).chain(&["control-button-sleep-timer"]).collect();
    let end: Vec<_> = end.iter().flat_map(|b| marks(*b)).filter(|n| **n != "control-button-sleep-timer").collect();
    for (i, names) in [row, end].into_iter().enumerate() {
        let mut found: Vec<_> = names.into_iter().filter_map(|name| find(name)).collect();
        found.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
        for e in &found {
            let [x, _, w, _] = e.rect;
            if !x.is_finite() || !w.is_finite() || x < last[i] - 0.5 || w < 15.9 {
                wrong.push(format!("{} at {x}, {w} wide, after {}", e.name, last[i]));
            }
            if x < bar[0] - 0.5 || x + w > bar[0] + bar[2] + 0.5 || e.visible[2] < w - 0.5 {
                wrong.push(format!("{} leaves the bar", e.name));
            }
            last[i] = x + w;
        }
        if i == 0 {
            // No gap where one was taken out: the same step everywhere, and 8 more beside the play button.
            let middles: Vec<_> =
                found.iter().map(|e| (e.rect[0] + e.rect[2].min(32.) / 2., e.name == play[0])).collect();
            let steps = middles.windows(2).map(|p| p[1].0 - p[0].0 - if p[0].1 || p[1].1 { 8. } else { 0. });
            let steps: Vec<f32> = steps.collect();
            if steps.iter().any(|s| (s - steps[0]).abs() > 0.6) {
                wrong.push(format!("gaps between the signs of the song: {steps:?}"));
            }
        }
    }
    wrong
}

#[test]
fn a_button_that_was_taken_out_leaves_no_gap_at_any_width() {
    let mut faults = Vec::new();
    std::thread::scope(|scope| {
        let mut runs = Vec::new();
        for theme in ["gravify", "original"] {
            for spoken in [false, true] {
                for extensions in [false, true] {
                    runs.push(scope.spawn(move || sweep(theme, spoken, extensions)));
                }
            }
        }
        runs.into_iter().for_each(|run| faults.extend(run.join().unwrap()));
    });
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults[..faults.len().min(40)].join("\n"));
}

fn sweep(theme: &str, spoken: bool, extensions: bool) -> Vec<String> {
    let mut faults = Vec::new();
    for right in [None, Some(RightPanel::Queue)] {
        let mut l = lab(1440, theme, right);
        if spoken {
            talk(&mut l);
        }
        for one in BuiltIn::ALL.iter().filter(|_| extensions) {
            l.built_in(one.key(), true).unwrap();
        }
        strip(&mut l, false);
        let offered: Vec<_> = BarButton::ALL.iter().copied().filter(|b| l.app().offers(*b, spoken)).collect();
        let mut sets: Vec<Vec<BarButton>> = vec![Vec::new()];
        sets.extend(offered.iter().map(|b| vec![*b]));
        sets.push(vec![BarButton::Miniplayer, BarButton::FullScreen]);
        sets.push(offered.iter().copied().filter(|b| *b != BarButton::Volume).collect());
        sets.push(offered.clone());
        // Around each width where the bar changes its form.
        for width in [800, 1000, 1060, 1180, 1300, 1440, 2000, 2560] {
            l.resize(width, 900);
            for hidden in &sets {
                hidden.iter().for_each(|b| show(&mut l, *b, false));
                l.wait(30);
                let place =
                    format!("{theme} {width} {right:?} spoken {spoken} extensions {extensions} without {hidden:?}");
                faults.extend(wrong(&l, hidden).into_iter().map(|fault| format!("{place}: {fault}")));
                hidden.iter().for_each(|b| show(&mut l, *b, true));
            }
        }
    }
    faults
}

/// The panel on the right ends with its last sign, whatever was taken out, and has no hole without the volume.
#[test]
fn the_panels_of_the_player_have_no_empty_room() {
    let ends = |l: &Lab| {
        let area = place(l, "player-extras").unwrap();
        let signs = BarButton::ALL[7..].iter().flat_map(|b| marks(*b)).filter_map(|n| place(l, n));
        let signs: Vec<_> = signs.collect();
        let first = signs.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
        let last = signs.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
        (area, first - area[0], area[0] + area[2] - last, signs)
    };
    let mut l = lab(1440, "gravify", None);
    show(&mut l, BarButton::Miniplayer, false);
    show(&mut l, BarButton::Devices, false);
    l.wait(50);
    let (area, before, after, _) = ends(&l);
    assert!(before <= 1. && after <= 9., "the volume takes the room: {before} and {after}");
    let line = |l: &Lab| place(l, "playback-progressbar").unwrap()[2];
    let was = line(&l);
    show(&mut l, BarButton::Volume, false);
    l.wait(50);
    let (small, before, after, _) = ends(&l);
    assert!(small[2] < area[2] - 100. && before <= 1. && after <= 9., "{small:?}, {before} and {after}");
    assert!((line(&l) - was - (area[2] - small[2])).abs() < 1., "the line gets that room");
    // Below an open panel it keeps the width of that, and the signs share it.
    l.act(Action::RightButton { panel: RightPanel::Queue, same_subject: true });
    l.wait(900);
    let (area, before, after, signs) = ends(&l);
    assert!((before - after).abs() < 2., "{before} and {after} in {area:?}");
    let steps: Vec<_> = signs.windows(2).map(|p| p[1][0] - p[0][0]).collect();
    assert!(steps.iter().all(|s| (s - steps[0]).abs() < 4.), "{steps:?}");
    // With nothing in it there is no panel, and the line goes to its end.
    for button in [BarButton::Lyrics, BarButton::Queue, BarButton::FullScreen] {
        show(&mut l, button, false);
    }
    l.wait(50);
    let (line, side) = (place(&l, "playback-progressbar").unwrap(), place(&l, "right-sidebar").unwrap());
    let duration = place(&l, "playback-duration").unwrap();
    let end = (line[0] + line[2]).max(duration[0] + duration[2]);
    assert!(side[0] + side[2] - end < 40., "{end} in {side:?}");
}

fn menu(l: &Lab) -> Vec<String> {
    let all = l.outcome().elements.into_iter();
    all.filter_map(|e| Some(e.name.strip_prefix("menu-item: ")?.to_owned())).collect()
}

#[test]
fn a_right_click_on_the_bar_takes_a_button_out_and_brings_it_back() {
    for theme in ["gravify", "original"] {
        let mut l = lab(1440, theme, None);
        l.step(&Step::RightClick(name("connect-device-button"))).unwrap();
        l.wait(200);
        let all = menu(&l);
        let expected = ["Shuffle", "Previous", "Next", "Repeat", "Lyrics", "Queue", "Connect to a device", "Volume"];
        assert_eq!(all, [&expected[..], &["Miniplayer", "Full screen"]].concat(), "{theme}");
        let (last, bar) = (place(&l, "menu-item: Full screen").unwrap(), place(&l, "now-playing-bar").unwrap());
        assert!(last[1] + last[3] <= bar[1], "{theme}: the list hides buttons");
        l.step(&Step::Click(name("menu-item: Connect to a device"))).unwrap();
        l.wait(200);
        assert!(place(&l, "connect-device-button").is_none() && !menu(&l).is_empty(), "{theme}: the menu stays");
        l.step(&Step::Click(name("menu-item: Connect to a device"))).unwrap();
        l.wait(200);
        assert!(place(&l, "connect-device-button").is_some(), "{theme}: the same row brings it back");
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(200);
        // The song keeps the menu it had.
        l.step(&Step::RightClick(name("context-item-link"))).unwrap();
        l.wait(200);
        assert!(!menu(&l).iter().any(|e| e == "Miniplayer"), "{theme}: {:?}", menu(&l));
    }
}

/// How much changes on screen with each frame after the view was opened.
fn steps(with_strip: bool, still: bool) -> Vec<usize> {
    let mut l = lab(1440, "gravify", None);
    strip(&mut l, with_strip);
    l.act(Action::Set(Setting::Switch(Switch::Calm, still)));
    l.wait(600);
    l.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true });
    l.step(&Step::Frames(1)).unwrap();
    let mut before = l.pixels();
    let mut all = Vec::new();
    for _ in 0..20 {
        l.step(&Step::Frames(1)).unwrap();
        let now = l.pixels();
        // Without the bar and the library, where Grave dances.
        let bytes = (64..800).flat_map(|y| (y * 1440 + 300) * 4..(y * 1440 + 1440) * 4);
        all.push(bytes.filter(|i| before[*i].abs_diff(now[*i]) > 8).count());
        before = now;
    }
    all
}

#[test]
fn the_view_opens_as_smoothly_without_the_strip() {
    let moves = steps(false, false);
    assert!(moves.iter().filter(|n| **n > 0).count() > 5, "{moves:?}");
    assert_eq!(moves, steps(true, false));
    assert!(steps(false, true).iter().all(|n| *n == 0), "reduced motion");
}

/// Everything that the bar can lose has another way.
#[test]
fn what_a_hidden_button_opened_is_in_the_menu_of_the_window() {
    let mut l = lab(1440, "gravify", None);
    for button in BarButton::ALL {
        show(&mut l, *button, false);
    }
    l.wait(100);
    let choose = |l: &mut Lab, entry: &str| {
        for at in ["application-menu-button", "menu-item: View", entry] {
            let at = if l.find(&name(at)).is_err() { panic!("no {at}") } else { at };
            l.step(&Step::Click(name(at))).unwrap();
            l.wait(300);
        }
    };
    choose(&mut l, "menu-item: Now playing view");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    choose(&mut l, "menu-item: Miniplayer");
    assert!(l.window_requests().contains(&WindowRequest::Miniplayer(true)));
    choose(&mut l, "menu-item: Full screen");
    assert!(l.fullscreen());
}

/// The lyrics of a song that begins later are asked for too, otherwise the entry would stay grey.
#[test]
fn the_lyrics_open_from_the_menu_of_the_window_while_their_button_is_hidden() {
    let mut l = lab(1440, "gravify", None);
    show(&mut l, BarButton::Lyrics, false);
    let mut report = fake::playing();
    let song = fake::track(Uri::track("thenextsong"), 8);
    Arc::make_mut(report.playing.as_mut().unwrap()).item = PlaylistItemContent::Track(Box::new(song));
    l.event(Event::Player(Box::new(report)));
    l.wait(300);
    for at in ["application-menu-button", "menu-item: View", "menu-item: Lyrics"] {
        l.step(&Step::Click(name(at))).unwrap();
        l.wait(300);
    }
    l.wait(900);
    assert!(place(&l, "lyrics-page").is_some());
}

/// Only Windows has a miniplayer. Elsewhere its button is not there and takes no room.
#[test]
fn a_bar_without_a_miniplayer_keeps_no_room_for_its_button() {
    let mut l = lab(1440, "gravify", None);
    l.capabilities().miniplayer = false;
    let offered: Vec<_> = BarButton::ALL.iter().copied().filter(|b| l.app().offers(*b, false)).collect();
    offered.into_iter().for_each(|button| show(&mut l, button, false));
    l.wait(50);
    let (bar, extras) = (place(&l, "now-playing-bar").unwrap(), place(&l, "player-extras").unwrap());
    assert_eq!((extras[0], extras[2]), (bar[0] + bar[2] + 8., 0.), "an empty panel stands there");
}

/// What is spoken has no lyrics, and so no button for them.
#[test]
fn a_bar_with_only_the_lyrics_has_no_empty_panel_while_somebody_speaks() {
    let mut l = lab(1440, "gravify", None);
    BarButton::ALL.iter().filter(|b| **b != BarButton::Lyrics).for_each(|b| show(&mut l, *b, false));
    l.wait(50);
    assert!(place(&l, "player-extras").unwrap()[2] >= 32. && place(&l, "lyrics-button").is_some());
    talk(&mut l);
    l.wait(50);
    assert_eq!(place(&l, "player-extras").unwrap()[2], 0.);
}

#[test]
fn the_keyboard_and_the_menu_of_the_song_replace_the_rest() {
    let hidden = |spoken: bool| {
        let mut l = lab(1440, "gravify", None);
        for one in BuiltIn::ALL {
            l.built_in(one.key(), true).unwrap();
        }
        if spoken {
            talk(&mut l);
        }
        let timer = TimerOptions { duration: true, end: true, ..Default::default() };
        l.event(Event::TimerOptions(Some(timer)));
        BarButton::ALL.iter().for_each(|b| show(&mut l, *b, false));
        l.wait(100);
        l
    };
    let sent = |l: &mut Lab, keys: &str| {
        let before = l.effects().len();
        l.step(&Step::Key(keys.into())).unwrap();
        l.wait(300);
        format!("{:?}", &l.effects()[before..])
    };
    let mut l = hidden(false);
    for (keys, command) in [
        ("Ctrl+S", "SetShuffle"),
        ("Ctrl+R", "SetRepeat"),
        ("Ctrl+Right", "Next"),
        ("Ctrl+Left", "Previous"),
        ("Ctrl+Down", "SetVolume"),
    ] {
        let sent = sent(&mut l, keys);
        assert!(sent.contains(command), "{keys}: {sent}");
    }
    for (keys, panel) in [("Alt+Shift+Q", RightPanel::Queue), ("Alt+Shift+D", RightPanel::Devices)] {
        sent(&mut l, keys);
        assert_eq!(l.app().panels.right_panel.open(), Some(panel), "{keys}");
    }
    l.act(Action::CloseRight);
    l.step(&Step::RightClick(name("context-item-link"))).unwrap();
    l.wait(300);
    for entry in ["Key & tempo", "Sleep timer"] {
        assert!(menu(&l).iter().any(|e| e == entry), "{entry} is not in {:?}", menu(&l));
    }
    l.step(&Step::Click(name("menu-item: Key & tempo"))).unwrap();
    l.wait(300);
    assert!(place(&l, "key-tempo-popup").is_some());
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(300);
    l.step(&Step::RightClick(name("playback-progressbar"))).unwrap();
    l.wait(300);
    for entry in ["Repeat from ", "Mark "] {
        assert!(menu(&l).iter().any(|e| e.starts_with(entry)), "{entry} is not in {:?}", menu(&l));
    }
    let mut l = hidden(true);
    for (keys, command) in [("Shift+Right", "SeekTo"), ("Shift+Left", "SeekTo"), ("Shift+.", "SetSpeed")] {
        let sent = sent(&mut l, keys);
        assert!(sent.contains(command), "{keys}: {sent}");
    }
    l.step(&Step::RightClick(name("context-item-link"))).unwrap();
    l.wait(300);
    assert!(menu(&l).iter().any(|e| e == "Sleep timer"), "{:?}", menu(&l));
}

#[test]
fn without_the_strip_the_page_goes_to_the_edge_and_the_bar_has_a_button() {
    for theme in ["gravify", "original"] {
        let mut l = lab(1440, theme, None);
        let right = |l: &Lab, name: &str| place(l, name).map(|r| r[0] + r[2]);
        let (gap, page) = (l.app().panels.gap() as f32, right(&l, "main-view").unwrap());
        assert!(place(&l, "npv-peek").is_some() && place(&l, "now-playing-view-button").is_none());
        strip(&mut l, false);
        l.wait(100);
        assert!(place(&l, "npv-peek").is_none());
        assert_eq!(right(&l, "main-view"), Some(page + 32. + gap), "{theme}");
        assert_eq!(right(&l, "main-view"), Some(1440. - gap), "{theme}");
        let [lyrics, view, queue] =
            ["lyrics-button", "now-playing-view-button", "control-button-queue"].map(|n| place(&l, n).unwrap()[0]);
        assert_eq!((view - lyrics, queue - view), (32., 32.), "{theme}: next to Lyrics");
        l.step(&Step::Click(name("now-playing-view-button"))).unwrap();
        l.wait(900);
        assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
        let wide = place(&l, "right-sidebar").unwrap()[2];
        // The arrow in the view closes it, and the keyboard goes on at the button that opens it again.
        l.step(&Step::Click(name("close-panel"))).unwrap();
        l.wait(900);
        assert_eq!(l.app().panels.right_panel.open(), None);
        l.step(&Step::Key("Enter".into())).unwrap();
        l.wait(900);
        assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying), "{theme}");
        assert_eq!(place(&l, "right-sidebar").unwrap()[2], wide);
        strip(&mut l, true);
        l.act(Action::CloseRight);
        l.wait(900);
        assert_eq!(right(&l, "main-view"), Some(page), "{theme}");
    }
}
