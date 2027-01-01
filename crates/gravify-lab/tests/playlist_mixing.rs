use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{MixAction, Uri};
use gravify_state::music::Sort;
use gravify_state::{app::Dialog, Action, Answer, Change, Command, Effect, Event, Query, Setting, Shuffle};

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1280, height: 900, ..Setup::default() }).unwrap()
}

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn visible(lab: &Lab, s: &str) -> bool {
    lab.find(&name(s)).is_ok()
}

fn wait_for(lab: &mut Lab, s: &str) {
    for _ in 0..100 {
        if visible(lab, s) {
            return;
        }
        lab.wait(50);
    }
    panic!("{s} did not appear");
}

fn click(lab: &mut Lab, s: &str) {
    wait_for(lab, s);
    lab.step(&Step::Click(name(s))).unwrap();
}

#[test]
fn owner_mix_button_toggles_and_confirms_sort() {
    let mut lab = page("/playlist/small");
    wait_for(&mut lab, "toolbar-mix");
    assert!(!visible(&lab, "toolbar-mix-active"));

    // Turning on mix from Custom order dispatches OwnerToggle(true) and becomes optimistically active.
    click(&mut lab, "toolbar-mix");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::OwnerToggle(true), .. }))));
    assert!(visible(&lab, "toolbar-mix-active"));

    // Clicking again turns mixing off.
    click(&mut lab, "toolbar-mix");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::OwnerToggle(false), .. }))));
    assert!(!visible(&lab, "toolbar-mix-active"));

    // With a non-custom sort active, clicking Mix opens the confirmation dialog first.
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Title");
    assert_eq!(lab.app().music.by, Sort::Title);

    click(&mut lab, "toolbar-mix");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixSortConfirm { playlist: Uri::playlist("small"), disables_video: false, changes_sort: true })
    );
    click(&mut lab, "Continue");
    assert_eq!(lab.app().music.by, Sort::Custom);
    assert!(visible(&lab, "toolbar-mix-active"));
    let mix_on = lab
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(c @ Change::SetPlaylistMix { action: MixAction::OwnerToggle(true), .. }) => Some(c.clone()),
            _ => None,
        })
        .expect("OwnerToggle(true)");

    // When this playlist is playing with Shuffle ON, server acceptance disables Shuffle.
    lab.event(Event::Player(Box::new(gravify_state::Report {
        context: Some(gravify_state::player::Context { uri: Uri::playlist("small"), name: "".into() }),
        playing: Some(std::sync::Arc::new(gravify_state::player::Playing {
            item: gravify_model::PlaylistItemContent::Track(Box::default()),
            uid: "0".into(),
            kind: gravify_state::PlayingKind::Audio,
        })),
        shuffle: Shuffle::On,
        allowed: gravify_state::player::Allowed { shuffle: true, ..Default::default() },
        ..Default::default()
    })));
    lab.event(Event::Changed(mix_on, Ok(None)));
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::SetShuffle(Shuffle::Off)))));
}

#[test]
fn foreign_mix_button_and_context_menu_toggle() {
    let mut lab = page("/playlist/public");
    wait_for(&mut lab, "mix-button");
    assert!(!visible(&lab, "mix-button-active"));

    // Clicking the action bar Mix button on a foreign playlist sends AutoMix(true).
    click(&mut lab, "mix-button");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::AutoMix(true), .. }))));
    assert!(visible(&lab, "mix-button-active"));

    // Opening the playlist More menu shows "Turn off mix" when mixed.
    click(&mut lab, "more-button");
    wait_for(&mut lab, "menu-item: Turn off mix");
    click(&mut lab, "menu-item: Turn off mix");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::AutoMix(false), .. }))));
    assert!(!visible(&lab, "mix-button-active"));

    // Opening the playlist More menu again shows "Turn on mix" and dispatches AutoMix(true).
    click(&mut lab, "more-button");
    wait_for(&mut lab, "menu-item: Turn on mix");
    click(&mut lab, "menu-item: Turn on mix");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::AutoMix(true), .. }))));

    // Foreign owner-mixed playlist has Opt-out in the playlist More menu (no AutoMix button in action bar).
    let mut opt = page("/playlist/foreign-mixed");
    wait_for(&mut opt, "transition-row");
    assert!(!visible(&opt, "mix-button"));
    click(&mut opt, "more-button");
    wait_for(&mut opt, "menu-item: Turn off mix");
    click(&mut opt, "menu-item: Turn off mix");
    assert!(opt
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::OptOut(true), .. }))));

    // Own playlists do NOT show "Turn on mix" / "Turn off mix" in their More menu (71310 requires !isOwnedBySelf).
    let mut own = page("/playlist/small");
    wait_for(&mut own, "toolbar-mix");
    click(&mut own, "more-button");
    wait_for(&mut own, "menu-item: Add to queue");
    assert!(!visible(&own, "menu-item: Turn on mix"));
    assert!(!visible(&own, "menu-item: Turn off mix"));
}

#[test]
fn mixed_playlist_disables_non_custom_sorts_and_offline_mix() {
    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "toolbar-mix-active");

    // Non-custom sort entries in the Sort menu do not change sort while mixed.
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Title");
    assert_eq!(lab.app().music.by, Sort::Custom);

    // Clicking the Title column header does not sort while mixed.
    click(&mut lab, "columnheader#1");
    assert_eq!(lab.app().music.by, Sort::Custom);

    // Going offline disables the Mix button.
    lab.event(Event::Online(false));
    click(&mut lab, "toolbar-mix");
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { .. }))));
}

#[test]
fn foreign_mixed_playlist_play_warns_when_shuffle_is_on() {
    let mut lab = page("/playlist/foreign-mixed");
    wait_for(&mut lab, "transition-row");
    // Its owner has mixed it: leaving that is offered in the menu only.
    assert!(!visible(&lab, "mix-button"));

    // Shuffle is on for this playlist. Play on a foreign mixed playlist with custom transitions asks about that.
    let list = Uri::playlist("foreign-mixed");
    let on = gravify_model::ListShuffle { list: list.clone(), on: Some(true), smart: Some(false) };
    lab.event(Event::ListShuffle(on.clone()));
    lab.event(Event::Player(Box::new(gravify_state::Report {
        playing: Some(std::sync::Arc::new(gravify_state::player::Playing {
            item: gravify_model::PlaylistItemContent::Track(Box::default()),
            uid: "0".into(),
            kind: gravify_state::PlayingKind::Audio,
        })),
        shuffle: Shuffle::On,
        allowed: gravify_state::player::Allowed { shuffle: true, ..Default::default() },
        ..Default::default()
    })));
    assert_eq!(lab.app().player.shuffle.get(), Shuffle::On);

    click(&mut lab, "play-button");
    assert_eq!(lab.app().dialog, Some(Dialog::MixShuffleConfirm { playlist: Uri::playlist("foreign-mixed") }));
    click(&mut lab, "Turn off shuffle");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::SetShuffle(Shuffle::Off)))));

    let off = Change::ListShuffle { list: list.clone(), to: Shuffle::Off };
    assert!(lab.effects().contains(&Effect::Change(off.clone())), "its choice is off from now on");
    lab.event(Event::Changed(off, Ok(None)));

    // One-shot: turning shuffle back on and clicking Play again does not re-open the modal.
    lab.event(Event::Player(Box::new(gravify_state::Report {
        playing: Some(std::sync::Arc::new(gravify_state::player::Playing {
            item: gravify_model::PlaylistItemContent::Track(Box::default()),
            uid: "0".into(),
            kind: gravify_state::PlayingKind::Audio,
        })),
        shuffle: Shuffle::On,
        allowed: gravify_state::player::Allowed { shuffle: true, ..Default::default() },
        ..Default::default()
    })));
    lab.event(Event::ListShuffle(on));
    click(&mut lab, "play-button");
    assert_eq!(lab.app().dialog, None);
}

#[test]
fn mixed_playlist_shows_bpm_key_waveform_columns_and_key_notation_menu() {
    // Standard playlists hide BPM, Key, and Waveform columns by default.
    let mut std_pl = page("/playlist/small");
    wait_for(&mut std_pl, "tracklist-row");
    assert!(!visible(&std_pl, "tracklist-row-bpm"));
    assert!(!visible(&std_pl, "tracklist-row-key"));
    assert!(!visible(&std_pl, "tracklist-row-waveform"));

    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "tracklist-row-bpm");
    assert!(visible(&lab, "tracklist-row-key"));
    assert!(!visible(&lab, "tracklist-row-waveform"));

    // With Waveform hidden and Edit Transition closed, only 222 (tempo/key) was fetched — NOT 237 (waveforms).
    let first_song = lab
        .app()
        .store
        .playlists
        .view(&Uri::playlist("mixed"))
        .ready()
        .unwrap()
        .rows
        .get(0)
        .unwrap()
        .content
        .uri()
        .clone();
    let info_before = lab.app().store.audio.get(&first_song).expect("tempo/key fetched for BPM/Key columns");
    assert!(info_before.bpm.is_some());
    assert!(info_before.waveform.is_none(), "waveforms must not be fetched while Waveform column and panel are closed");

    // Enable the Waveform column from the column picker -> now 237 waveforms arrive with precomputed maxima.
    lab.step(&Step::RightClick(name("columnheader#1"))).unwrap();
    wait_for(&mut lab, "menuitemcheckbox#4");
    click(&mut lab, "menuitemcheckbox#4");
    lab.step(&Step::Key("Escape".into())).unwrap();
    wait_for(&mut lab, "tracklist-row-waveform");
    let wf = lab
        .app()
        .store
        .audio
        .get(&first_song)
        .and_then(|a| a.waveform.as_ref())
        .expect("waveform fetched when column opens");
    assert!(wf.max_low > 0 && wf.max_mid > 0 && wf.max_high > 0);

    // Hovering the waveform for > 1 s shows the delayed timestamp tooltip; clicking seeks.
    lab.step(&Step::Hover(name("tracklist-row-waveform"))).unwrap();
    lab.wait(1100);
    assert!(visible(&lab, "waveform-tooltip"));
    click(&mut lab, "tracklist-row-waveform");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::SeekTo(_)))));

    // Key header button opens the persistent Key notation menu.
    lab.step(&Step::Hover(name("columnheader#3"))).unwrap();
    click(&mut lab, "key-notation-button");
    wait_for(&mut lab, "key-notation:Standard key notation");
    click(&mut lab, "key-notation:Standard key notation");
    assert!(visible(&lab, "key-notation:Camelot key"));
    assert!(lab.app().music.key_notation.camelot && lab.app().music.key_notation.standard);

    // Unchecking Camelot leaves Standard on; unchecking Standard automatically restores Camelot.
    click(&mut lab, "key-notation:Camelot key");
    assert!(!lab.app().music.key_notation.camelot && lab.app().music.key_notation.standard);
    click(&mut lab, "key-notation:Standard key notation");
    assert!(lab.app().music.key_notation.camelot && !lab.app().music.key_notation.standard);
}

#[test]
fn mixed_playlist_shows_40px_transition_rows_and_handles_clicks() {
    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "transition-row");

    // Verify 40 px height and resolved transition chip labels.
    let outcome = lab.outcome();
    let t_row = outcome.elements.iter().find(|e| e.name == "transition-row").expect("transition-row");
    assert!((t_row.rect[3] - 40.0).abs() < 0.5, "expected 40 px transition row, got {}", t_row.rect[3]);
    assert!(visible(&lab, "transition-chip:Auto"));
    assert!(visible(&lab, "transition-chip:Rise"));
    assert!(visible(&lab, "transition-chip:Blend"));
    lab.step(&Step::Hover(name("main-view"))).unwrap();
    lab.step(&Step::Wheel(4.)).unwrap();
    lab.wait(400);
    assert!(visible(&lab, "transition-chip:No transition"));
    lab.step(&Step::Wheel(-4.)).unwrap();
    lab.wait(400);

    // Hovering a transition row reveals the play-transition button; clicking plays track A at start_a - 3 s.
    lab.step(&Step::Hover(name("transition-row"))).unwrap();
    click(&mut lab, "transition-play-button");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::SeekTo(77_000)))));

    // Clicking a transition chip opens the Edit Transition right panel.
    click(&mut lab, "transition-chip:Rise");
    assert_eq!(lab.app().panels.right_panel.open(), Some(gravify_state::RightPanel::EditTransition));

    // Connected to a remote Connect device that supports playlist mixing keeps transition editing available.
    lab.event(Event::Devices(std::sync::Arc::from([gravify_state::Device {
        id: "pc2".into(),
        name: "Studio PC".into(),
        kind: "COMPUTER".into(),
        local: false,
        active: true,
        supports_playlist_mixing: true,
        ..Default::default()
    }])));
    click(&mut lab, "transition-chip:Rise");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.app().panels.right_panel.open(), Some(gravify_state::RightPanel::EditTransition));

    // Connected to a remote Connect device without supports_playlist_mixing opens MixUnsupportedDevice modal.
    lab.event(Event::Devices(std::sync::Arc::from([gravify_state::Device {
        id: "spk".into(),
        name: "Living Room".into(),
        kind: "SPEAKER".into(),
        local: false,
        active: true,
        supports_playlist_mixing: false,
        ..Default::default()
    }])));
    click(&mut lab, "transition-chip:Rise");
    assert_eq!(lab.app().dialog, Some(Dialog::MixUnsupportedDevice { device_name: "Living Room".into() }));
    lab.step(&Step::Key("Escape".into())).unwrap();

    // Offline click shows MixOffline toast.
    lab.event(Event::Online(false));
    click(&mut lab, "transition-chip:Rise");
    assert!(lab.app().toasts.shown().iter().any(|t| t.text == gravify_state::Message::MixOffline));
}

#[test]
fn edit_transition_panel_edits_presets_curves_saves_and_guards_unsaved_changes() {
    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "transition-chip:Rise");
    click(&mut lab, "transition-chip:Rise");
    wait_for(&mut lab, "edit-transition-panel");

    // Pick a new preset -> becomes dirty; closing or turning Mix off prompts Discard changes.
    click(&mut lab, "preset:Melt");
    click(&mut lab, "edit-transition-close");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixUnsavedChanges { playlist: Uri::playlist("mixed"), turn_off_mix: false })
    );
    click(&mut lab, "Keep editing");
    assert_eq!(lab.app().dialog, None);
    lab.wait(250);

    click(&mut lab, "toolbar-mix");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixUnsavedChanges { playlist: Uri::playlist("mixed"), turn_off_mix: true })
    );
    click(&mut lab, "Keep editing");
    lab.wait(250);

    // Undo and Redo toggle dirty state cleanly.
    click(&mut lab, "edit-transition-undo");
    click(&mut lab, "edit-transition-redo");

    // Scroll panel to Customise curves and apply a Sine shape preset.
    lab.step(&Step::Hover(name("edit-transition-panel"))).unwrap();
    lab.step(&Step::Wheel(6.)).unwrap();
    lab.wait(300);
    click(&mut lab, "customise-curves");
    lab.step(&Step::Wheel(4.)).unwrap();
    lab.wait(300);
    click(&mut lab, "curve-shape:Sine");

    // Save dispatches SetTransition; draft stays unsaved until the server accepts it.
    click(&mut lab, "edit-transition-save");
    let saved_change = lab
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(c @ Change::SetTransition { recipe: Some(r), .. })
                if r.preset.as_ref().is_some_and(|p| p.has_curve_overrides && !p.volume_out_curve.is_empty()) =>
            {
                Some(c.clone())
            }
            _ => None,
        })
        .expect("SetTransition effect with custom curve");

    // A failed save keeps the draft dirty and allows retrying Save.
    lab.event(Event::Changed(saved_change, Err(gravify_state::Failure::Other)));
    click(&mut lab, "edit-transition-close");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixUnsavedChanges { playlist: Uri::playlist("mixed"), turn_off_mix: false })
    );
    click(&mut lab, "Keep editing");
    lab.wait(250);

    // Retry Save and confirm success -> now the draft counts as saved and Close closes immediately.
    click(&mut lab, "edit-transition-save");
    let retry_change = lab
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(c @ Change::SetTransition { .. }) => Some(c.clone()),
            _ => None,
        })
        .expect("retry SetTransition effect");
    lab.event(Event::Changed(retry_change, Ok(None)));
    click(&mut lab, "edit-transition-close");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.app().panels.right_panel.open(), None);
}

/// The points of a list come in the order in which the service tells them, also when that makes no sense.
#[test]
fn a_point_between_two_in_the_wrong_order_can_be_dragged() {
    use gravify_model::{TransitionCurvePoint, TransitionPresetData};
    let mut lab = page("/");
    lab.bend_answers(Box::new(|answer| match answer {
        Answer::Mix(mut lens) => {
            for transition in lens.items.iter_mut().filter_map(|(_, _, mix)| mix.transition.as_mut()) {
                let preset = transition.preset.get_or_insert_with(TransitionPresetData::default);
                preset.has_curve_overrides = true;
                preset.volume_out_curve =
                    [0.9, 0.5, 0.1].map(|at| TransitionCurvePoint { position: at, value: at }).into();
            }
            Answer::Mix(lens)
        }
        other => other,
    }));
    lab.act(Action::Go(gravify_state::Location::parse("/playlist/mixed").unwrap()));
    click(&mut lab, "transition-chip:Custom");
    wait_for(&mut lab, "edit-transition-panel");
    lab.step(&Step::Hover(name("edit-transition-panel"))).unwrap();
    lab.step(&Step::Wheel(6.)).unwrap();
    lab.wait(300);
    click(&mut lab, "customise-curves");
    lab.step(&Step::Wheel(4.)).unwrap();
    lab.wait(300);
    let middle = lab.find(&name("curve-canvas")).unwrap();
    lab.step(&Step::Drag(Target::At(middle.x, middle.y), Target::At(middle.x + 30., middle.y - 10.))).unwrap();
    click(&mut lab, "edit-transition-save");
    let moved = lab.effects().iter().find_map(|e| match e {
        Effect::Change(Change::SetTransition { recipe: Some(r), .. }) => {
            Some(r.preset.as_ref()?.volume_out_curve[1].value)
        }
        _ => None,
    });
    assert!(moved.is_some_and(|value| value > 0.5), "the point did not move: {moved:?}");
}

#[test]
fn edit_transition_unsaved_guards_chip_panel_and_leaving_playlist() {
    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "transition-chip:Rise");
    click(&mut lab, "transition-chip:Rise");
    wait_for(&mut lab, "edit-transition-panel");
    click(&mut lab, "preset:Melt");

    // 1. Clicking another transition chip while dirty prompts and switches on Discard.
    click(&mut lab, "transition-chip:Blend");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixUnsavedChanges { playlist: Uri::playlist("mixed"), turn_off_mix: false })
    );
    click(&mut lab, "Discard");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.app().panels.right_panel.open(), Some(gravify_state::RightPanel::EditTransition));

    // Make the new pair dirty, then switch to another right panel (Queue).
    click(&mut lab, "preset:Fade");
    click(&mut lab, "control-button-queue");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixUnsavedChanges { playlist: Uri::playlist("mixed"), turn_off_mix: false })
    );
    click(&mut lab, "Discard");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.app().panels.right_panel.open(), Some(gravify_state::RightPanel::Queue));

    // Re-open Edit Transition, edit, then leave the playlist (Home button).
    click(&mut lab, "transition-chip:Rise");
    wait_for(&mut lab, "edit-transition-panel");
    click(&mut lab, "preset:Melt");
    click(&mut lab, "home-button");
    assert_eq!(
        lab.app().dialog,
        Some(Dialog::MixUnsavedChanges { playlist: Uri::playlist("mixed"), turn_off_mix: false })
    );
    click(&mut lab, "Discard");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.app().page().route, gravify_state::Route::Home);
    assert_eq!(lab.app().panels.right_panel.open(), None);
}

#[test]
fn edit_transition_panel_on_foreign_playlist_opens_duplicate_dialog_on_save() {
    let mut lab = page("/playlist/foreign-mixed");
    wait_for(&mut lab, "transition-chip:Rise");
    click(&mut lab, "transition-chip:Rise");
    wait_for(&mut lab, "edit-transition-panel");

    click(&mut lab, "preset:Melt");
    click(&mut lab, "edit-transition-save");
    assert!(matches!(lab.app().dialog, Some(Dialog::MixDuplicate { .. })));
    click(&mut lab, "Duplicate Mix");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::DuplicateMixedPlaylist { .. }))));
}

/// Between two rows of a mixed list are 40 px. A jump counts them, also when the mixing is known only after it.
#[test]
fn a_jump_to_a_song_lands_on_it_in_a_mixed_list() {
    let mut lab = page("/playlist/mixed-long?index=60");
    wait_for(&mut lab, "transition-row");
    lab.wait(600);
    let outcome = lab.outcome();
    let list = outcome.elements.iter().find(|e| e.name == "track-rows").expect("the rows").rect;
    let place = list[1] + 60. * (56. + 40.);
    assert!((100. ..760.).contains(&place), "song 60 is at {place}");
}

#[test]
fn mixing_polish_hides_empty_mix_shows_added_by_waveforms_ingredient_menu_curve_drag_and_full_view() {
    // 1. Empty own playlist hides toolbar-mix completely (63625 / 71860).
    let mut empty = page("/playlist/empty");
    wait_for(&mut empty, "toolbar-add");
    assert!(!visible(&empty, "toolbar-mix"));

    // 2. Collaborative playlist renders the "Added by" column (51234).
    let mut collab = page("/playlist/collab");
    wait_for(&mut collab, "tracklist-row-added-by");

    // 3. Edit Transition panel: dual waveforms, full-view expand/collapse, ingredient popup menu,
    //    curve-point dragging, and "Saving…" state while save is in flight.
    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "transition-chip:Rise");
    let song_1 = lab
        .app()
        .store
        .playlists
        .view(&Uri::playlist("mixed"))
        .ready()
        .unwrap()
        .rows
        .get(1)
        .unwrap()
        .content
        .uri()
        .clone();
    assert!(lab.app().store.audio.get(&song_1).and_then(|a| a.waveform.as_ref()).is_none());
    click(&mut lab, "transition-chip:Rise");
    wait_for(&mut lab, "edit-transition-panel");
    assert!(visible(&lab, "edit-transition-waveform-a"));
    assert!(visible(&lab, "edit-transition-waveform-b"));
    assert!(
        lab.app().store.audio.get(&song_1).and_then(|a| a.waveform.as_ref()).is_some(),
        "opening Edit Transition panel fetches waveforms for the pair"
    );

    // Expand to full view widens the panel; clicking again collapses it back.
    let narrow_w = lab.outcome().elements.iter().find(|e| e.name == "edit-transition-panel").unwrap().rect[2];
    click(&mut lab, "edit-transition-expand");
    let wide_w = lab.outcome().elements.iter().find(|e| e.name == "edit-transition-panel").unwrap().rect[2];
    assert!(wide_w > narrow_w + 200.0, "expected full view wider than sidebar ({narrow_w} -> {wide_w})");
    click(&mut lab, "edit-transition-expand");
    let restored_w = lab.outcome().elements.iter().find(|e| e.name == "edit-transition-panel").unwrap().rect[2];
    assert!((restored_w - narrow_w).abs() < 2.0);

    // Drag the outgoing overlap slider to adjust start_a_ms.
    wait_for(&mut lab, "outgoing-track-position");
    let sr = lab.outcome().elements.iter().find(|e| e.name == "outgoing-track-position").unwrap().rect;
    let sy = sr[1] + sr[3] / 2.0;
    lab.step(&Step::Drag(Target::At(sr[0] + sr[2] * 0.5, sy), Target::At(sr[0] + sr[2] * 0.25, sy))).unwrap();

    // Ingredient tile opens a popup menu instead of cycling, and picking Crossfade updates the draft.
    lab.step(&Step::Hover(name("edit-transition-panel"))).unwrap();
    lab.step(&Step::Wheel(7.)).unwrap();
    lab.wait(300);
    click(&mut lab, "ingredient-volume");
    wait_for(&mut lab, "ingredient-option:Crossfade");
    click(&mut lab, "ingredient-option:Crossfade");
    assert!(!visible(&lab, "ingredient-option:Crossfade"));

    // Curve editor: apply Triangle (3 points), drag the middle point down, and save.
    lab.step(&Step::Hover(name("edit-transition-panel"))).unwrap();
    lab.step(&Step::Wheel(7.)).unwrap();
    lab.wait(300);
    click(&mut lab, "customise-curves");
    lab.step(&Step::Wheel(5.)).unwrap();
    lab.wait(300);
    click(&mut lab, "curve-shape:Triangle");
    wait_for(&mut lab, "curve-point:1");
    let p1 = lab.outcome().elements.iter().find(|e| e.name == "curve-point:1").unwrap().rect;
    let from = [p1[0] + p1[2] / 2.0, p1[1] + p1[3] / 2.0];
    lab.step(&Step::Drag(Target::At(from[0], from[1]), Target::At(from[0], from[1] + 30.0))).unwrap();

    // Clicking Save shows "Saving…" until the server answers, and carries both Crossfade and dragged curve.
    click(&mut lab, "edit-transition-save");
    assert!(visible(&lab, "edit-transition-saving"));
    let saved = lab
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(Change::SetTransition { recipe: Some(r), .. }) => Some(r.clone()),
            _ => None,
        })
        .expect("SetTransition with Crossfade and dragged curve");
    let p = saved.preset.as_ref().unwrap();
    assert_eq!(p.volume_style_override, Some(gravify_model::VolumeStyle::Crossfade));
    assert_eq!(p.volume_out_curve.len(), 3);
    assert!(
        p.volume_out_curve[1].value < 0.85,
        "expected dragged middle point below 0.85, got {}",
        p.volume_out_curve[1].value
    );

    // A click on a point that is not quite in its middle moves nothing, so nothing is left to be saved.
    let change = lab.effects().iter().find_map(|e| match e {
        Effect::Change(c @ Change::SetTransition { .. }) => Some(c.clone()),
        _ => None,
    });
    if let Some(change) = change {
        lab.event(Event::Changed(change, Ok(None)));
    }
    let p1 = lab.outcome().elements.iter().find(|e| e.name == "curve-point:1").unwrap().rect;
    lab.step(&Step::Click(Target::At(p1[0] + p1[2] / 2.0 + 2.0, p1[1] + p1[3] / 2.0 + 1.0))).unwrap();
    click(&mut lab, "edit-transition-close");
    assert_eq!(lab.app().dialog, None);
}

/// The wide panel lies over the page. Whoever opens another page must see it.
#[test]
fn another_page_takes_the_wide_transition_panel_back() {
    let width = |lab: &Lab| lab.outcome().elements.iter().find(|e| e.name == "right-sidebar").unwrap().rect[2];
    // By a press, and because the playlist is gone.
    for deleted in [false, true] {
        let mut lab = page("/playlist/mixed");
        click(&mut lab, "transition-chip:Rise");
        wait_for(&mut lab, "edit-transition-panel");
        let narrow = width(&lab);
        click(&mut lab, "edit-transition-expand");
        assert!(width(&lab) > narrow + 200.0);
        if deleted {
            lab.event(Event::Changed(Change::DeletePlaylist(Uri::playlist("mixed")), Ok(None)));
        } else {
            click(&mut lab, "home-button");
        }
        lab.wait(300);
        assert_eq!(lab.app().page().route, gravify_state::Route::Home);
        assert!((width(&lab) - narrow).abs() < 2.0, "deleted: {deleted}");
    }
}

/// The edits went into the copy. Nothing is unsaved any more, so nothing may ask about it, not even while the page of
/// the copy is not there yet.
#[test]
fn a_draft_that_became_a_copy_does_not_ask_to_be_discarded() {
    let mut lab = page("/playlist/foreign-mixed");
    click(&mut lab, "transition-chip:Rise");
    click(&mut lab, "preset:Melt");
    click(&mut lab, "edit-transition-save");
    click(&mut lab, "Duplicate Mix");
    let change = lab.effects().iter().find_map(|e| match e {
        Effect::Change(c @ Change::DuplicateMixedPlaylist { .. }) => Some(c.clone()),
        _ => None,
    });
    lab.event(Event::Changed(change.expect("a copy is asked for"), Ok(Some(Uri::playlist("missing")))));
    lab.wait(300);
    click(&mut lab, "home-button");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.app().page().route, gravify_state::Route::Home);
}

/// How somebody mixed a list, as the server tells it later than the page.
fn mixing_comes(lab: &mut Lab, list: &Uri) {
    let mix = gravify_model::PlaylistMix { mixed: true, ..Default::default() };
    let lens = gravify_model::PlaylistLens { mix, items: Vec::new() };
    lab.event(Event::Answer(Query::Mix(list.clone()), Ok(Answer::Mix(Box::new(lens)))));
    lab.wait(200);
}

/// The rows move apart when the mixing becomes known, so the page jumps to the named song again. Not when the user has
/// gone somewhere else in the meantime.
#[test]
fn the_jump_to_a_named_song_is_not_repeated_after_scrolling() {
    let list = Uri::playlist("row-audit");
    for scrolled in [false, true] {
        let mut lab = page("/playlist/row-audit?highlight=spotify:track:song75");
        lab.wait(400);
        assert!(lab.app().scroll_top > 1000.);
        if scrolled {
            lab.step(&Step::Hover(Target::At(640., 500.))).unwrap();
            lab.step(&Step::Wheel(-200.)).unwrap();
            lab.wait(600);
            assert_eq!(lab.app().scroll_top, 0.);
        }
        // The mixing is asked for once more, and that answer takes its time.
        lab.hold_answers(true);
        let change =
            Change::SetPlaylistMix { playlist: list.clone(), action: MixAction::AutoMix(false), revision: None };
        lab.event(Event::Changed(change, Ok(None)));
        mixing_comes(&mut lab, &list);
        assert!(lab.app().store.mixing(&list).unwrap().is_active());
        assert_eq!(lab.app().scroll_top == 0., scrolled);
        assert_eq!(visible(&lab, "highlight"), !scrolled);
    }
}

/// Before, "Turn on mix" was offered for a list that its owner had mixed already.
#[test]
fn the_menu_of_an_unopened_list_waits_until_its_mixing_is_known() {
    let asked = |lab: &Lab| {
        let mut asked = lab.requests().iter().rev();
        asked.find_map(|q| if let Query::Mix(list) = q { Some(list.clone()) } else { None })
    };
    let (shortcut, list) = (0..8)
        .find_map(|n| {
            let (mut lab, shortcut) = (page("/"), Step::RightClick(name(&format!("shortcut-background#{n}"))));
            lab.step(&shortcut).ok()?;
            lab.wait(100);
            Some((shortcut, asked(&lab)?))
        })
        .expect("a playlist of somebody else among the shortcuts");
    let mut lab = page("/");
    lab.hold_answers(true);
    lab.step(&shortcut).unwrap();
    let changes = |lab: &Lab| {
        let change = |e: &Effect| match e {
            Effect::Change(Change::SetPlaylistMix { action, .. }) => Some(*action),
            _ => None,
        };
        lab.effects().iter().filter_map(change).collect::<Vec<_>>()
    };
    // Nothing happens yet, see the end.
    click(&mut lab, "menu-item: Turn on mix");
    let rows = |lab: &Lab| lab.outcome().elements.iter().filter(|e| e.name.starts_with("menu-item: ")).count();
    let before = rows(&lab);
    mixing_comes(&mut lab, &list);
    assert_eq!(rows(&lab), before, "nothing moves under the pointer");
    click(&mut lab, "menu-item: Turn off mix");
    lab.hold_answers(false);
    lab.wait(100);
    assert_eq!(changes(&lab), [MixAction::OptOut(true)]);
}

#[test]
fn an_advertisement_gives_the_editor_back_with_what_was_not_saved() {
    let mut lab = page("/playlist/mixed");
    wait_for(&mut lab, "transition-chip:Rise");
    click(&mut lab, "transition-chip:Rise");
    wait_for(&mut lab, "edit-transition-panel");
    click(&mut lab, "preset:Melt");
    let song = std::sync::Arc::new(gravify_lab::fake::playing());
    let plays = |lab: &mut Lab, kind, uri: &str| {
        let mut report = (*song).clone();
        let playing = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
        playing.kind = kind;
        if let gravify_model::PlaylistItemContent::Track(track) = &mut playing.item {
            track.uri = Uri::track(uri);
        }
        lab.event(gravify_state::Event::Player(Box::new(report)));
        lab.wait(600);
    };
    plays(&mut lab, gravify_state::PlayingKind::Ad, "ad");
    assert_eq!(lab.app().panels.right_panel.open(), Some(gravify_state::RightPanel::NowPlaying));
    // Leaving the playlist asks now too.
    click(&mut lab, "home-button");
    assert!(matches!(lab.app().dialog, Some(Dialog::MixUnsavedChanges { .. })));
    lab.step(&Step::Key("Escape".into())).unwrap();
    plays(&mut lab, gravify_state::PlayingKind::Audio, "after");
    wait_for(&mut lab, "edit-transition-panel");
    click(&mut lab, "edit-transition-save");
    let saved = lab.effects().iter().find_map(|e| match e {
        Effect::Change(Change::SetTransition { recipe, .. }) => recipe.as_ref()?.preset.as_ref().map(|p| p.id),
        _ => None,
    });
    assert!(saved.is_some(), "the draft was lost");
}

/// Release date was always gray, and so were the columns of a mix in a list that cannot be mixed.
#[test]
fn the_menu_of_the_columns_offers_only_what_can_be_chosen() {
    for (path, rows) in [("/playlist/own", 6), ("/collection/tracks", 3)] {
        let mut lab = page(path);
        wait_for(&mut lab, "columnheader#1");
        lab.step(&Step::RightClick(name("columnheader#1"))).unwrap();
        lab.wait(200);
        let places: Vec<_> =
            lab.outcome().elements.into_iter().filter(|e| e.name == "menuitemcheckbox").map(|e| e.rect).collect();
        assert_eq!(places.len(), rows, "{path}");
        let shown = |lab: &Lab| {
            let s = &lab.app().music;
            let columns = (s.hidden_columns.clone(), s.shown_standard_mix_columns.clone());
            (columns, s.hidden_mixed_columns.clone(), s.show_mixed_waveform)
        };
        for i in 0..rows {
            let before = shown(&lab);
            click(&mut lab, &format!("menuitemcheckbox#{i}"));
            assert!(shown(&lab) != before, "{path}: row {i} does nothing");
        }
    }
}

#[test]
fn the_title_of_the_editor_leaves_room_for_its_buttons() {
    for language in ["en", "tr"] {
        let mut lab = Lab::new(&Setup { page: "/playlist/mixed".into(), width: 1100, ..Setup::default() }).unwrap();
        lab.act(Action::Set(Setting::Language(language.into())));
        click(&mut lab, "transition-chip:Rise");
        wait_for(&mut lab, "edit-transition-title");
        let rect = |s: &str| lab.outcome().elements.into_iter().find(|e| e.name == s).unwrap().rect;
        let (title, undo) = (rect("edit-transition-title"), rect("edit-transition-undo"));
        assert!(title[0] + title[2] <= undo[0], "{language}: {title:?} {undo:?}");
        let (ground, preview) = (rect("edit-transition-overlap"), rect("edit-transition-preview"));
        assert!(ground[1] + ground[3] - preview[1] - preview[3] >= 8., "{language}: {ground:?} {preview:?}");
    }
}
