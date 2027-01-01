use gravify_lab::{as_wide_as_words, fake, Lab, Setup, Step, Target};
use gravify_state::{Action, Command, Device, Effect, Event, RightPanel, Route};

fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn panel(right: RightPanel) -> Lab {
    Lab::new(&Setup { right: Some(right), page: "/album/x".into(), ..Setup::default() }).unwrap()
}
fn click(lab: &mut Lab, s: &str) {
    lab.step(&Step::Click(name(s))).unwrap();
}
fn key(lab: &mut Lab, s: &str) {
    lab.step(&Step::Key(s.into())).unwrap();
}

#[test]
fn queue_walk() {
    let mut lab = panel(RightPanel::Queue);
    lab.event(Event::Queue(fake::queue(2, 5000, 5100)));
    assert!(lab.outcome().elements.iter().filter(|e| e.name == "queue-row").count() < 16);
    click(&mut lab, "queue-row#1");
    key(&mut lab, "shift+Down");
    key(&mut lab, "Delete");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Player(Command::RemoveFromQueue(items)) if items.len()==2)));
    click(&mut lab, "Clear queue");
    lab.wait(350);
    assert_eq!(lab.app().dialog, Some(gravify_state::Dialog::ConfirmClearQueue));
    click(&mut lab, "Cancel");
    // The shared modal intercepts pointer input until its exit transition finishes.
    lab.wait(350);
    assert!(lab.app().dialog.is_none());
    assert!(!lab.effects().contains(&Effect::Player(Command::ClearQueue)));
    click(&mut lab, "Clear queue");
    lab.wait(350);
    assert_eq!(lab.app().dialog, Some(gravify_state::Dialog::ConfirmClearQueue));
    click(&mut lab, "Clear");
    lab.wait(350);
    assert!(lab.effects().contains(&Effect::Player(Command::ClearQueue)));
    click(&mut lab, "Recently played");
    let count = lab.effects().len();
    lab.step(&Step::DoubleClick(name("queue-row#2"))).unwrap();
    key(&mut lab, "Backspace");
    assert!(matches!(&lab.effects()[count..], [Effect::Player(Command::PlayItems { context: None, .. })]));
    lab.step(&Step::Wheel(30.0)).unwrap();
    lab.wait(400);
    assert!(lab.find(&name("queue-row")).is_ok());
}

#[test]
fn move_insert_and_remove_by_uid() {
    let mut lab = panel(RightPanel::Queue);
    lab.step(&Step::Drag(name("queue-row#1"), name("queue-row#3"))).unwrap();
    assert!(lab.effects().iter().any(
        |e| matches!(e,Effect::Player(Command::MoveInQueue{uid,before:Some(to)}) if &**uid=="row-0" && &**to=="row-3")
    ));
    lab.step(&Step::Drag(name("queue-row"), name("queue-row#1"))).unwrap();
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::InsertIntoQueue { .. }))));
    let mut report = fake::playing();
    report.is_playing = true;
    lab.event(Event::Player(Box::new(report)));
    lab.step(&Step::Drag(name("queue-row"), name("queue-row#1"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::InsertIntoQueue { .. }))));
    lab.step(&Step::RightClick(name("queue-row#2"))).unwrap();
    assert!(lab.find(&Target::Name("menu-item: Remove from queue#1".into())).is_err());
    click(&mut lab, "menu-item: Remove from queue");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Player(Command::RemoveFromQueue(items)) if &*items[0]=="row-1")));
}

#[test]
fn drop_a_track_from_a_playlist() {
    let mut lab =
        Lab::new(&Setup { page: "/playlist/x".into(), right: Some(RightPanel::Queue), ..Default::default() }).unwrap();
    lab.step(&Step::Drag(name("tracklist-row"), name("queue-row"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e,Effect::Player(Command::AddToQueue(items)) if items.len()==1)));
}

#[test]
fn empty_queue_goes_to_browse() {
    let mut lab = Lab::new(&Setup {
        right: Some(RightPanel::Queue),
        playing: false,
        width: 800,
        height: 600,
        ..Default::default()
    })
    .unwrap();
    click(&mut lab, "Find something to play");
    assert_eq!(lab.app().page().route, Route::Browse);
    lab.act(Action::CloseRight);
    assert_eq!(lab.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    lab.wait(350);
    assert!(lab.find(&name("Queue")).is_err());
}

#[test]
fn device_picker_groups_and_guards_transfers() {
    use gravify_state::Device;
    let mut lab = panel(RightPanel::Devices);
    assert!(lab.find(&name("device-picker-troubleshooting-list")).is_ok());
    lab.event(Event::Devices(std::sync::Arc::from([
        Device { local: true, id: "local".into(), ..Default::default() },
        Device { name: "Bedroom".into(), id: "away".into(), other_network: true, ..Default::default() },
        Device { name: "Kitchen".into(), id: "here".into(), restricted: true, ..Default::default() },
    ])));
    assert!(lab.find(&name("other-networks-heading")).is_ok());
    click(&mut lab, "device-picker-row");
    assert!(lab.effects().is_empty());
    assert_eq!(lab.app().dialog, Some(gravify_state::Dialog::RestrictedDevice));
    lab.wait(350);
    click(&mut lab, "Got it");
    lab.wait(350);
    click(&mut lab, "device-picker-row#1");
    assert!(lab.effects().contains(&Effect::Player(Command::TransferTo { device: "away".into(), play: None })));
}

#[test]
fn friend_links_and_playback() {
    let mut lab = panel(RightPanel::FriendActivity);
    click(&mut lab, "buddy-play");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayItems { .. }))));
    click(&mut lab, "buddy-track");
    assert!(matches!(lab.app().page().route, Route::Album(_)), "a song leads to its album");
    click(&mut lab, "buddy-user");
    assert!(matches!(lab.app().page().route, Route::User(..)));
    lab.step(&Step::RightClick(name("buddy-context"))).unwrap();
    assert!(lab.find(&name("context-menu")).is_ok());
}

#[test]
fn line_seek_and_scroll_away() {
    let mut lab = Lab::new(&Setup { page: "/lyrics".into(), ..Default::default() }).unwrap();
    lab.classic_lyrics();
    assert!(lab.find(&name("lyrics-active-line")).is_ok());
    click(&mut lab, "lyrics-line#1");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::SeekTo(_)))));
    assert!(lab.effects().contains(&Effect::Player(Command::Resume)));
    lab.step(&Step::Hover(name("lyrics-page"))).unwrap();
    lab.step(&Step::Wheel(10.0)).unwrap();
    lab.wait(600);
    click(&mut lab, "Sync");
    lab.wait(600);
    assert!(lab.find(&name("lyrics-active-line")).is_ok());
}

#[test]
fn static_missing_and_failed_lyrics() {
    use gravify_model::{LyricLine, Lyrics};
    use gravify_state::{Answer, Failure};
    let unsynced =
        Lyrics { lines: vec![LyricLine { words: "Paper Boats".into(), ..Default::default() }], ..Default::default() };
    for (answer, mark) in [
        (Ok(Answer::Lyrics(unsynced)), "lyrics-unsynced"),
        (Err(Failure::NotFound), "lyrics-unavailable"),
        (Err(Failure::Offline), "lyrics-error"),
    ] {
        let mut lab = Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap();
        lab.classic_lyrics();
        let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
        lab.seed_lyrics(uri, answer);
        lab.act(Action::Go(Route::Lyrics.into()));
        assert!(lab.find(&name(mark)).is_ok());
        if mark == "lyrics-unsynced" {
            click(&mut lab, "lyrics-line");
            assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
        }
    }
}

#[test]
fn now_playing_expands_lyrics_and_returns_to_the_page() {
    let mut lab = panel(RightPanel::NowPlaying);
    assert!(lab.find(&name("Show more")).is_err() && lab.find(&name("npv-share")).is_err());
    lab.step(&Step::Hover(name("npv-title"))).unwrap();
    lab.wait(400);
    assert!(lab.find(&name("npv-share")).is_ok());
    lab.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
    lab.wait(400);
    click(&mut lab, "Show more");
    click(&mut lab, "Enter full screen");
    assert!(lab.find(&name("fullscreen-player")).is_ok());
    lab.wait(900);
    assert!(lab.find(&name("lyrics-active-line")).is_ok());
    click(&mut lab, "control-button-playpause");
    assert!(lab.effects().contains(&Effect::Player(Command::Resume)));
    key(&mut lab, "Escape");
    assert!(lab.find(&name("npv-title")).is_ok());
    click(&mut lab, "npv-context");
    assert!(matches!(lab.app().page().route, Route::Playlist(_)));
    assert_eq!(lab.app().page().param("uid"), Some("now"));
    click(&mut lab, "npv-expand");
    lab.wait(900);
    click(&mut lab, "cinema-lyrics");
    assert!(lab.find(&name("lyrics-page")).is_ok());
    click(&mut lab, "cinema-close");
    assert!(lab.find(&name("npv-title")).is_ok());
}

#[test]
fn play_next_or_open_queue_and_return() {
    let mut lab = panel(RightPanel::NowPlaying);
    lab.step(&Step::Hover(name("cover-art-slot"))).unwrap();
    lab.step(&Step::Wheel(40.0)).unwrap();
    lab.wait(600);
    lab.step(&Step::DoubleClick(name("queue-row"))).unwrap();
    assert!(lab.effects().contains(&Effect::Player(Command::PlayQueued("row-0".into()))));
    click(&mut lab, "Open queue");
    lab.wait(300);
    assert_eq!(lab.app().panels.right_panel.open(), Some(RightPanel::Queue));
    click(&mut lab, "close-panel");
    assert_eq!(lab.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
}

#[test]
fn measured_panel_geometry_at_three_sizes() {
    for (width, height, side) in [(800, 600, 280), (1440, 900, 420), (1920, 1080, 420)] {
        let mut lab = Lab::new(&Setup {
            width,
            height,
            page: "/album/x".into(),
            right: Some(RightPanel::Queue),
            ..Default::default()
        })
        .unwrap();
        if side == 420 {
            lab.act(Action::DragRight(side));
        }
        let x = (width as i32 - 8 - side) as f32;
        let w = side as f32;
        let bounds = |lab: &Lab, mark: &str| {
            lab.outcome()
                .elements
                .into_iter()
                .find(|e| e.name == mark && e.rect[0] >= x)
                .unwrap_or_else(|| panic!("missing {mark} at {width}"))
                .rect
        };
        assert_eq!(bounds(&lab, "Queue"), [x + 8.0, 72.0, 68.0, 48.0]);
        assert_eq!(bounds(&lab, "queue-row"), [x + 8.0, 178.0, w - 16.0, 64.0]);
        assert_eq!(bounds(&lab, "queue-row-cover"), [x + 16.0, 186.0, 48.0, 48.0]);
        click(&mut lab, "dismiss-jam");
        assert!(lab.find(&name("Start a Jam")).is_err());
        lab.act(Action::RightButton { panel: RightPanel::Devices, same_subject: true });
        assert_eq!(bounds(&lab, "device-picker-header"), [x + 8.0, 136.0, w - 16.0, 48.0]);
        lab.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true });
        lab.wait(350);
        assert_eq!(bounds(&lab, "cover-art-slot"), [x + 16.0, 128.0, w - 32.0, w - 32.0]);
        assert_eq!(bounds(&lab, "lyrics-npv-section"), [x + 16.0, 191.0 + w, w - 32.0, 216.0]);
    }
}

#[test]
fn scaled_canvases_keep_their_hit_targets() {
    for scale in [1.25, 1.5] {
        let mut lab = Lab::new(&Setup {
            width: 1920,
            height: 1080,
            scale,
            page: "/album/x".into(),
            right: Some(RightPanel::Queue),
            ..Default::default()
        })
        .unwrap();
        click(&mut lab, "Recently played");
        lab.step(&Step::DoubleClick(name("queue-row"))).unwrap();
        assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayItems { .. }))));
    }
}

#[test]
fn toggle_extend_and_clear_queue_selection() {
    let mut lab = panel(RightPanel::Queue);
    click(&mut lab, "queue-row#1");
    lab.step(&Step::ModifiedClick("ctrl".into(), name("queue-row#3"))).unwrap();
    key(&mut lab, "Delete");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::RemoveFromQueue(ids)) if ids.len()==2 && &*ids[0]=="row-0" && &*ids[1]=="row-2")));
    click(&mut lab, "queue-row#1");
    lab.step(&Step::ModifiedClick("shift".into(), name("queue-row#3"))).unwrap();
    key(&mut lab, "Escape");
    let n = lab.effects().len();
    key(&mut lab, "Delete");
    assert_eq!(lab.effects().len(), n);
    key(&mut lab, "Enter");
    assert!(lab.effects().contains(&Effect::Player(Command::PlayQueued("row-2".into()))));
    lab.step(&Step::MiddleClick(name("queue-artist"))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Artist(..)));
}

#[test]
fn restricted_lyrics_do_not_seek_or_start_playback() {
    let mut lab = Lab::new(&Setup { page: "/lyrics".into(), ..Default::default() }).unwrap();
    let mut player = fake::playing();
    player.allowed.seek = false;
    lab.event(Event::Player(Box::new(player)));
    click(&mut lab, "lyrics-line#1");
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

#[test]
fn canvas_expands_hides_and_falls_back_offline() {
    let mut lab = panel(RightPanel::NowPlaying);
    let mut player = fake::playing();
    player.is_playing = true;
    lab.event(Event::Player(Box::new(player)));
    let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
    lab.seed_canvas(uri, gravify_state::Canvas { url: "fake://loop".into(), ..Default::default() });
    let height = |lab: &Lab| lab.outcome().elements.into_iter().find(|e| e.name == "canvas").unwrap().rect[3];
    assert_eq!(height(&lab), 248.0);
    click(&mut lab, "canvas");
    lab.wait(1050);
    // The measured 399.55 CSS pixels snap to 400 physical pixels at 100%.
    assert_eq!(height(&lab), 400.0);
    lab.event(Event::Online(false));
    assert!(lab.find(&name("cover-art-slot")).is_ok());
    lab.event(Event::Online(true));
    lab.step(&Step::RightClick(name("canvas"))).unwrap();
    click(&mut lab, "menu-item: Hide Canvas");
    assert!(!lab.app().show_canvas);
    assert!(lab.find(&name("cover-art-slot")).is_ok());
}

/// The Now Playing view with a Canvas that shows one white frame.
fn canvas(playing: bool) -> Lab {
    let mut lab = panel(RightPanel::NowPlaying);
    let mut player = fake::playing();
    player.is_playing = playing;
    lab.event(Event::Player(Box::new(player)));
    let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
    lab.seed_canvas(uri, gravify_state::Canvas { url: "fake://loop".into(), ..Default::default() });
    lab.seed_canvas_frame("fake://loop", [255; 4]);
    lab.step(&Step::Hover(Target::At(300., 500.))).unwrap();
    lab.wait(1100);
    lab
}

/// A circle stays one in a wide clip, an upright one and one that is narrower than the usual.
#[test]
fn a_canvas_of_any_shape_is_cut_and_not_stretched() {
    let mut lab = canvas(true);
    let [x, y, w, _] = bounds(&lab, "right-sidebar");
    let h = w * 16. / 9.;
    lab.step(&Step::Hover(name("canvas"))).unwrap();
    for (width, height) in [(600_u32, 400_u32), (225, 400), (184, 400)] {
        let circle = |i: u32| {
            let (dx, dy) =
                ((i % width) as f32 + 0.5 - width as f32 / 2., (i / width) as f32 + 0.5 - height as f32 / 2.);
            if dx.hypot(dy) < 40. {
                [255; 4]
            } else {
                [0, 0, 0, 255]
            }
        };
        lab.seed_clip("fake://loop", (width, height), (0..width * height).flat_map(circle).collect());
        lab.wait(700);
        let (cx, cy) = ((x + w / 2.) as usize, (y + h / 2.) as usize);
        let shown = picture(&mut lab);
        let lit = |dx: usize, dy: usize| {
            (0..120).filter(|i| shown(cx - 60 * dx + i * dx, cy - 60 * dy + i * dy)[0] > 110).count() as f32
        };
        let (across, down) = (lit(1, 0), lit(0, 1));
        let radius = 40. * (w / width as f32).max(h / height as f32);
        assert!(
            (across - 2. * radius).abs() <= 2. && (down - 2. * radius).abs() <= 2.,
            "{width}: {across} {down} {radius}"
        );
    }
}

#[test]
fn a_canvas_fills_the_panel_behind_everything_else() {
    let mut lab = canvas(true);
    let panel = bounds(&lab, "right-sidebar");
    let full = [panel[0], panel[1], panel[2], (panel[2] * 16. / 9.).round()];
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.);
    assert!(near(bounds(&lab, "canvas-surface"), full), "{:?}", bounds(&lab, "canvas-surface"));
    // The square in the layout is only room: 16 px at the sides and 64 px above.
    let room = [panel[0] + 16., panel[1] + 64., panel[2] - 32., panel[2] - 32.];
    assert!(near(bounds(&lab, "canvas"), room), "{:?}", bounds(&lab, "canvas"));
    let shade = |lab: &mut Lab, part: f32| {
        let x = panel[0] + 6.;
        i32::from(pixel(lab, x as usize, (panel[1] + full[3] * part) as usize)[0])
    };
    let mixed = |alpha: f32| (255. * (1. - alpha) + 18. * alpha) as i32;
    // At rest 53 % of the ground in the middle, under the pointer nothing. Solid at the lower end in both.
    assert!((shade(&mut lab, 0.5) - mixed(0.53)).abs() <= 3, "{}", shade(&mut lab, 0.5));
    assert!((shade(&mut lab, 0.96) - 18).abs() <= 1);
    lab.step(&Step::Hover(name("canvas"))).unwrap();
    lab.wait(700);
    assert!(shade(&mut lab, 0.5) >= 252, "{}", shade(&mut lab, 0.5));
    assert!((shade(&mut lab, 0.72) - mixed(0.8)).abs() <= 6, "{}", shade(&mut lab, 0.72));
    assert!((shade(&mut lab, 0.96) - 18).abs() <= 1);
    // A click gives it more room in the layout. The video keeps its size, and its shades move down.
    click(&mut lab, "canvas");
    lab.wait(1100);
    assert!(near(bounds(&lab, "canvas-surface"), full));
    assert_eq!(bounds(&lab, "canvas")[3], 400.);
    assert!(shade(&mut lab, 0.72) >= 252, "{}", shade(&mut lab, 0.72));
    // It scrolls with the contents, below the header.
    lab.step(&Step::Wheel(1.)).unwrap();
    lab.wait(500);
    assert!((bounds(&lab, "canvas-surface")[1] - (panel[1] - 100.)).abs() <= 1.);
    assert_eq!(pixel(&mut lab, panel[0] as usize + 140, panel[1] as usize + 6), [18; 3]);
}

#[test]
fn a_canvas_stays_during_a_pause() {
    let mut lab = canvas(true);
    let before = rows(&mut lab);
    let a = bounds(&lab, "canvas-surface");
    let mut player = fake::playing();
    player.is_playing = false;
    lab.event(Event::Player(Box::new(player)));
    lab.wait(400);
    assert!(lab.video().wanted.is_some());
    let after = rows(&mut lab);
    let y = a[1] as usize + 100;
    let line = a[0] as usize..(a[0] + a[2]) as usize;
    assert_eq!(before[y][line.clone()], after[y][line]);
}

#[test]
fn a_song_on_another_device_keeps_its_picture() {
    let device = |connecting: bool| gravify_state::Device {
        id: "spk".into(),
        name: "Kitchen".into(),
        active: !connecting,
        connecting,
        ..Default::default()
    };
    for connecting in [false, true] {
        let mut lab = panel(RightPanel::NowPlaying);
        lab.event(Event::Devices([device(connecting)].into()));
        assert!(lab.find(&name("cover-art-slot")).is_ok());
        assert!(lab.find(&name("npv-connected")).is_err() && lab.find(&name("npv-connecting")).is_err());
        let mut lab = canvas(true);
        lab.event(Event::Devices([device(connecting)].into()));
        lab.wait(100);
        assert!(lab.find(&name("canvas-surface")).is_ok() && lab.video().wanted.is_some());
    }
    // A video cannot be shown here, so its place names the device over the whole width of the panel.
    let mut lab = panel(RightPanel::NowPlaying);
    let mut report = fake::playing();
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).kind = gravify_state::PlayingKind::Video;
    lab.event(Event::Player(Box::new(report)));
    lab.event(Event::Devices([device(false)].into()));
    let (panel, card) = (bounds(&lab, "right-sidebar"), bounds(&lab, "npv-connected"));
    assert_eq!((card[0], card[2]), (panel[0], panel[2]));
    assert!((card[3] - panel[2] * 9. / 16.).abs() <= 1.);
}

#[test]
fn the_header_lies_over_the_contents_and_comes_first_for_tab() {
    let mut lab = canvas(true);
    lab.step(&Step::Wheel(0.)).unwrap();
    lab.step(&Step::Hover(name("canvas"))).unwrap();
    lab.step(&Step::Wheel(1.)).unwrap();
    lab.wait(500);
    // The Canvas is below the button now, and does not get the click.
    click(&mut lab, "npv-expand");
    assert!(lab.find(&name("cinema-player")).is_ok());
    let mut lab = canvas(true);
    click(&mut lab, "close-panel");
    assert!(lab.app().panels.right_panel.open().is_none());
    click(&mut lab, "NPV_PEEK_EXPAND_BUTTON");
    key(&mut lab, "Tab");
    key(&mut lab, "Enter");
    assert!(lab.app().panels.right_panel.open().is_none(), "the first button is the one that hides the panel");
}

#[test]
fn queue_horizontal_navigation_opens_the_focused_menu() {
    let mut lab = panel(RightPanel::Queue);
    click(&mut lab, "queue-row#1");
    key(&mut lab, "Right");
    key(&mut lab, "Enter");
    assert!(lab.find(&Target::Name("menu-item: Remove from queue#1".into())).is_err());
    click(&mut lab, "menu-item: Remove from queue");
    assert!(lab.effects().contains(&Effect::Player(Command::RemoveFromQueue(std::sync::Arc::from(["row-0".into()])))));
}

#[test]
fn player_bar_opens_cinema_and_fullscreen_without_navigating() {
    let mut lab = Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap();
    click(&mut lab, "lyrics-button");
    assert!(lab.find(&name("cinema-player")).is_ok());
    lab.wait(900);
    assert!(lab.find(&name("lyrics-active-line")).is_ok());
    assert!(matches!(lab.app().page().route, Route::Album(_)));
    click(&mut lab, "lyrics-button");
    assert!(lab.find(&name("cinema-player")).is_err());
    click(&mut lab, "fullscreen-mode-button");
    assert!(lab.find(&name("fullscreen-player")).is_ok());
    key(&mut lab, "Escape");
    assert!(lab.find(&name("now-playing-bar")).is_ok());
}

#[test]
fn keys_typed_into_the_search_field_leave_the_queue_alone() {
    let mut lab = panel(RightPanel::Queue);
    click(&mut lab, "queue-row#1");
    click(&mut lab, "search-input");
    lab.step(&Step::Type("a".into())).unwrap();
    lab.step(&Step::Key("Backspace".into())).unwrap();
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::RemoveFromQueue(_)))));
}

#[test]
fn autoplay_follows_context_and_disappears_when_repeating() {
    use gravify_state::{QueueSource, Repeat};
    let mut lab = panel(RightPanel::Queue);
    for remaining in [10, 1, 0] {
        let mut queue = fake::queue(0, remaining + 50, 0);
        for row in &mut std::sync::Arc::make_mut(&mut queue.upcoming)[remaining..] {
            row.source = QueueSource::Autoplay;
        }
        lab.event(Event::Queue(queue));
        assert_eq!(lab.app().player.upcoming().len(), remaining + 50);
        assert_eq!(lab.find(&name("Next up")).is_ok(), remaining == 0);
        assert_eq!(lab.find(&name("Next from: ")).is_ok(), remaining > 0);
        assert_eq!(lab.outcome().elements.iter().filter(|e| e.name == "queue-section").count(), 2);
    }
    click(&mut lab, "queue-row#1");
    let mut report = fake::playing();
    report.repeat = Repeat::Context;
    lab.event(Event::Player(Box::new(report)));
    assert!(lab.find(&name("Next up")).is_err());
    assert!(lab.find(&name("queue-row#1")).is_err());
    assert!(lab.app().player.upcoming().is_empty());
    lab.event(Event::Player(Box::new(fake::playing())));
    assert!(lab.find(&name("Next up")).is_ok());
    assert!(lab.find(&name("queue-selected")).is_err());
}

#[test]
fn manual_rows_are_joined_and_separated_from_context() {
    let mut lab = panel(RightPanel::Queue);
    lab.act(Action::DragRight(420));
    lab.event(Event::Queue(fake::queue(2, 5, 0)));
    let positions: Vec<_> =
        lab.outcome().elements.iter().filter(|e| e.name == "queue-row").map(|e| e.rect[1]).collect();
    assert_eq!(&positions[..4], &[178., 436., 500., 622.]);
    click(&mut lab, "queue-row#1");
    lab.step(&Step::ModifiedClick("ctrl".into(), name("queue-row#2"))).unwrap();
    assert!(lab.find(&name("queue-selected#1")).is_ok());
    key(&mut lab, "Escape");
    assert!(lab.find(&name("queue-selected")).is_err());
}

fn bounds(lab: &Lab, name: &str) -> [f32; 4] {
    lab.outcome().elements.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("missing {name}")).rect
}

#[test]
fn cinema_keeps_the_bar_and_centers_the_cover_dialog() {
    for (width, height, dialog, box_height) in [
        (800, 600, [196., 60., 408., 480.], 39.),
        (1440, 900, [400., 94., 640., 712.], 58.),
        (1920, 1080, [640., 184., 640., 712.], 77.),
    ] {
        let mut lab = Lab::new(&Setup { width, height, page: "/album/x".into(), ..Default::default() }).unwrap();
        lab.classic_lyrics();
        let w = width as f32;
        let h = height as f32;
        click(&mut lab, "lyrics-button");
        assert_eq!(bounds(&lab, "cinema-player"), [8., 64., w - 16., h - 152.]);
        assert_eq!(bounds(&lab, "cinema-artwork"), [w - 322., 80., 32., 32.]);
        click(&mut lab, "cinema-fullscreen");
        assert_eq!(bounds(&lab, "fullscreen-player"), [8., 8., w - 16., h - 96.]);
        assert_eq!(bounds(&lab, "cinema-artwork"), [w - 282., 24., 32., 32.]);
        assert_eq!(bounds(&lab, "now-playing-bar"), [8., h - 80., w - 16., 72.]);
        let line = bounds(&lab, "lyrics-active-line");
        assert_eq!(line[2], (w - 144.).min(1024.));
        // The long synthetic title can wrap. Each text row keeps its CSS line height.
        let rows = (line[3] / box_height).round();
        assert!(rows >= 1. && (line[3] - rows * box_height).abs() < 0.01);
        assert!((line[1] + line[3] * 0.5 - (h * 0.5 - 40.)).abs() <= 1.);
        click(&mut lab, "cinema-artwork");
        click(&mut lab, "cinema-cover");
        assert_eq!(bounds(&lab, "artwork-dialog"), dialog);
        key(&mut lab, "Escape");
        assert!(lab.find(&name("artwork-dialog")).is_err());
        click(&mut lab, "cinema-fullscreen");
        assert!(lab.find(&name("cinema-player")).is_ok());
    }
}

#[test]
fn a_paused_seek_rejoins_the_active_line_during_the_scroll_pause() {
    let mut lab = Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap();
    lab.classic_lyrics();
    lab.cinema_lyrics();
    lab.step(&Step::Hover(name("lyrics-page"))).unwrap();
    lab.step(&Step::Wheel(16.)).unwrap();
    lab.wait(400);
    let sync = bounds(&lab, "Sync");
    assert_eq!(sync[1], 748.);
    assert_eq!(sync[3], 48.);
    let mut report = fake::playing();
    report.position_ms = 30000;
    lab.event(Event::Player(Box::new(report)));
    assert!(lab.find(&name("Sync")).is_err());
    assert!((bounds(&lab, "lyrics-active-line")[1] - 409.).abs() <= 1.);
}

#[test]
fn the_video_switch_is_for_other_devices_and_disappears_offline() {
    let mut lab = panel(RightPanel::NowPlaying);
    lab.act(Action::DragRight(420));
    lab.song_panels();
    // Here only the sound of the video would play, from the beginning.
    assert!(lab.find(&name("Switch to video")).is_err());
    assert_eq!(bounds(&lab, "npv-title")[1], 532.);
    let tv = Device { name: "Living room".into(), active: true, kind: "TV".into(), ..Default::default() };
    lab.event(Event::Devices([tv].into()));
    let button = bounds(&lab, "Switch to video");
    assert_eq!([button[0], button[1], button[3]], [1028., 532., 32.]);
    assert!(as_wide_as_words(button[2], 155.), "{}", button[2]);
    assert_eq!(bounds(&lab, "npv-title")[1], 580.);
    assert_eq!(bounds(&lab, "video-card-image")[..3], [1028., 697., 194.]);
    click(&mut lab, "Switch to video");
    assert!(lab.effects().iter().any(|e| matches!(e,Effect::Player(Command::PlayItems {items,..}) if items[0]==gravify_model::Uri::track("alternate"))));
    lab.event(Event::Online(false));
    assert!(lab.find(&name("Switch to video")).is_err());
    assert_eq!(bounds(&lab, "npv-title")[1], 532.);
}

#[test]
fn cinema_context_reveals_the_destination_and_lyrics_toggle_keeps_fullscreen() {
    let mut lab = Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap();
    click(&mut lab, "fullscreen-mode-button");
    lab.wait(900);
    click(&mut lab, "lyrics-button");
    lab.wait(900);
    assert!(lab.find(&name("fullscreen-player")).is_ok());
    assert!(lab.find(&name("lyrics-active-line")).is_ok());
    click(&mut lab, "lyrics-button");
    lab.wait(900);
    assert!(lab.find(&name("cinema-cover")).is_ok());
    click(&mut lab, "cinema-context");
    assert!(lab.find(&name("fullscreen-player")).is_err());
    assert!(lab.find(&name("main-view")).is_ok());
    assert!(matches!(lab.app().page().route, Route::Playlist(_)));
}

fn pixel(lab: &mut Lab, x: usize, y: usize) -> [u8; 3] {
    picture(lab)(x, y)
}

/// What the window shows now, for more than one look at it.
fn picture(lab: &mut Lab) -> impl Fn(usize, usize) -> [u8; 3] + use<> {
    let bytes = lab.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut out = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut out).unwrap();
    move |x, y| {
        let at = y * info.line_size + x * info.color_type.samples();
        [out[at], out[at + 1], out[at + 2]]
    }
}

#[test]
fn whats_new_has_a_blue_notice_and_a_white_bell() {
    let setup = Setup { page: "/content-feed".into(), width: 1440, height: 900, ..Default::default() };
    let mut lab = Lab::new(&setup).unwrap();
    let a = bounds(&lab, "whats-new-banner");
    assert_eq!((a[1], a[3]), (104., 48.));
    assert_eq!(pixel(&mut lab, a[0] as usize + 4, a[1] as usize + 24), [0x0d, 0x72, 0xea]);
    let bell = bounds(&lab, "whats-new-feed-button");
    assert_eq!(pixel(&mut lab, (bell[0] + bell[2] / 2.) as usize, (bell[1] + bell[3] / 2.) as usize), [255; 3]);
}

#[test]
fn cinema_has_square_corners() {
    let mut lab = Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap();
    click(&mut lab, "fullscreen-mode-button");
    lab.wait(900);
    let a = bounds(&lab, "fullscreen-player");
    assert_ne!(pixel(&mut lab, a[0] as usize, a[1] as usize), [0; 3]);
}

#[test]
fn only_the_queue_and_the_devices_fill_their_corners() {
    for (right, round) in [
        (RightPanel::Queue, false),
        (RightPanel::Devices, false),
        (RightPanel::NowPlaying, true),
        (RightPanel::FriendActivity, true),
    ] {
        let mut lab = panel(right);
        let a = bounds(&lab, "right-sidebar");
        let corner = pixel(&mut lab, a[0] as usize, a[1] as usize);
        assert_eq!(corner == [0; 3], round, "{right:?}: {corner:?}");
    }
}

#[test]
fn songs_with_a_music_video_say_so_in_the_queue() {
    let mut lab = panel(RightPanel::Queue);
    lab.event(Event::Queue(fake::queue(0, 9, 0)));
    let queue = &lab.app().player.queue.upcoming;
    let video = |r: &gravify_state::QueueRow| match &r.item {
        gravify_model::PlaylistItemContent::Track(t) => t.has_video,
        _ => false,
    };
    let rows = lab.outcome().elements.iter().filter(|e| e.name == "queue-row").count() - 1;
    let expected = queue.iter().take(rows).filter(|r| video(r)).count();
    assert!(expected > 0);
    assert_eq!(lab.outcome().elements.iter().filter(|e| e.name == "queue-music-video").count(), expected);
}

#[test]
fn credits_name_each_person_once() {
    let mut lab = panel(RightPanel::NowPlaying);
    lab.song_panels();
    lab.step(&Step::Hover(name("npv-title"))).unwrap();
    lab.step(&Step::Wheel(40.)).unwrap();
    lab.wait(600);
    let rows: Vec<_> = lab.outcome().elements.iter().filter(|e| e.name == "npv-credit").map(|e| e.rect).collect();
    assert!(rows.len() <= 3 && rows.windows(2).all(|w| w[1][1] - w[0][1] == 60.), "{rows:?}");
}

/// The picture as rows of RGB.
fn rows(lab: &mut Lab) -> Vec<Vec<[u8; 3]>> {
    let png = lab.png().unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data).unwrap();
    data.chunks_exact(info.width as usize * 4)
        .map(|r| r.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2]]).collect())
        .collect()
}

#[test]
fn nothing_shades_the_lower_edge_of_the_panel() {
    let mut lab = panel(RightPanel::NowPlaying);
    let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
    lab.seed_now_playing(Default::default());
    assert_eq!(uri, *lab.app().player.playing.as_ref().unwrap().item.uri());
    lab.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
    lab.wait(300);
    click(&mut lab, "Show more");
    lab.wait(300);
    let section = |lab: &Lab| lab.outcome().elements.into_iter().find(|e| e.name == "lyrics-npv-section").unwrap();
    let card = section(&lab);
    let end = (card.visible[1] + card.visible[3]) as usize;
    assert!(card.rect[1] + card.rect[3] > end as f32, "the edge of the panel cuts the card");
    // Next to the text the card has one colour down to the edge.
    let x = card.rect[0] as usize + 5;
    let rows = rows(&mut lab);
    let column: Vec<_> = rows[end - 40..end - 1].iter().map(|r| r[x]).collect();
    assert!(column.iter().all(|c| *c == column[0]), "{column:?}");
}

#[test]
fn the_more_button_of_the_big_view_has_three_dots_at_every_scale() {
    for scale in [1., 1.1, 1.25, 1.5, 1.75, 2.] {
        let (width, height) = ((1200. * scale) as u32, (800. * scale) as u32);
        let setup = Setup { page: "/album/x".into(), width, height, scale, ..Default::default() };
        let mut lab = Lab::new(&setup).unwrap();
        click(&mut lab, "lyrics-button");
        lab.wait(400);
        lab.step(&Step::Hover(Target::At(600., 400.))).unwrap();
        lab.wait(400);
        let button = lab.outcome().elements.into_iter().rfind(|e| e.name == "more-button").unwrap().rect;
        let row = ((button[1] + button[3] / 2.) * scale) as usize;
        let from = ((button[0] + button[2] / 2. - 10.) * scale) as usize;
        let to = ((button[0] + button[2] / 2. + 10.) * scale) as usize;
        let line: Vec<i32> =
            rows(&mut lab)[row][from..to].iter().map(|c| c.iter().map(|v| i32::from(*v)).sum()).collect();
        let (low, high) = (*line.iter().min().unwrap(), *line.iter().max().unwrap());
        let on: Vec<bool> = line.iter().map(|v| *v > (low + high) / 2).collect();
        let dots = usize::from(on[0]) + on.windows(2).filter(|w| !w[0] && w[1]).count();
        assert_eq!(dots, 3, "scale {scale}: {line:?}");
    }
}

#[test]
fn the_cards_of_a_new_song_come_in_together_and_in_their_own_colour() {
    let mut lab = panel(RightPanel::NowPlaying);
    let uri = gravify_model::Uri::track("fresh");
    let mut report = fake::playing();
    let song = fake::track(uri.clone(), 3);
    let artist = song.artists[0].uri.clone();
    report.playing = Some(std::sync::Arc::new(gravify_state::player::Playing {
        item: gravify_model::PlaylistItemContent::Track(Box::new(song)),
        uid: "fresh".into(),
        kind: gravify_state::PlayingKind::Audio,
    }));
    lab.hold_answers(true);
    lab.event(gravify_state::Event::Player(Box::new(report)));
    lab.wait(16);
    let has = |lab: &Lab, n: &str| lab.outcome().elements.iter().any(|e| e.name == n);
    assert!(has(&lab, "npv-title") && !has(&lab, "lyrics-npv-section") && !has(&lab, "npv-credit"));
    // The lines are there first. The card still waits for its colour.
    lab.seed_lyrics(uri.clone(), Ok(fake::answer(&gravify_state::Query::Lyrics(uri.clone()))));
    lab.wait(200);
    assert!(!has(&lab, "lyrics-npv-section"));
    lab.seed_now_playing(gravify_state::NowPlaying::default());
    lab.wait(16);
    assert!(!has(&lab, "lyrics-npv-section"), "the cards about the people are not known yet");
    for query in [gravify_state::Query::Artist(artist), gravify_state::Query::Credits(uri)] {
        lab.event(gravify_state::Event::Answer(query.clone(), Ok(fake::answer(&query))));
    }
    lab.wait(16);
    let early = bounds(&lab, "lyrics-npv-section");
    lab.wait(400);
    let late = bounds(&lab, "lyrics-npv-section");
    assert!(early[1] > late[1], "the cards rise into place: {early:?} {late:?}");
}

#[test]
fn a_friend_is_lit_like_every_other_row() {
    let mut lab = panel(RightPanel::FriendActivity);
    let row = bounds(&lab, "buddy-feed-row");
    // In the room that the highlight has around the row, away from the tip of the name.
    let below = row[1] + row[3] + 4.;
    let spots = [(row[0] - 4., below), (row[0] + row[2] + 4., below)].map(|p| (p.0 as usize, p.1 as usize));
    let seen = |lab: &mut Lab| spots.map(|(x, y)| pixel(lab, x, y));
    let before = seen(&mut lab);
    lab.step(&Step::Hover(name("buddy-feed-row"))).unwrap();
    lab.wait(300);
    let lit = seen(&mut lab);
    assert!(lit[0] == lit[1] && lit[0] != before[0], "{before:?} {lit:?}");
    lab.step(&Step::Hover(name("main-view"))).unwrap();
    lab.wait(500);
    assert_eq!(seen(&mut lab), before);
}
