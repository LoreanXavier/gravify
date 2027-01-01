use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{PlaylistPosition, Uri};
use gravify_state::{app::Dialog, Change, Command, Effect};

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1280, height: 900, ..Setup::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn click(lab: &mut Lab, s: &str) {
    wait_for(lab, s);
    lab.step(&Step::Click(name(s))).unwrap()
}
fn visible(lab: &Lab, s: &str) -> bool {
    lab.find(&name(s)).is_ok()
}
fn wait_for(lab: &mut Lab, s: &str) {
    // Simulated time alone: a frame of the lab ends when the thread that sorts has answered.
    for _ in 0..100 {
        if visible(lab, s) {
            return;
        }
        lab.wait(50)
    }
    panic!("{s} did not appear")
}
fn wait_for_rows(lab: &mut Lab) {
    wait_for(lab, "track-list")
}
fn key(lab: &mut Lab, s: &str) {
    lab.step(&Step::Key(s.into())).unwrap()
}

#[test]
fn playlist_actions_and_edit_request() {
    let mut lab = page("/playlist/small");
    click(&mut lab, "play-button");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    click(&mut lab, "entityTitle");
    assert_eq!(lab.app().dialog, Some(Dialog::EditPlaylist(Uri::playlist("small"))));
}

#[test]
fn edit_a_playlist_by_row_uid() {
    let mut lab = page("/playlist/small");
    click(&mut lab, "tracklist-row-title");
    lab.step(&Step::Paste(
        "spotify:track:a
spotify:artist:b"
            .into(),
    ))
    .unwrap();
    assert!(lab.effects().iter().any(|e|matches!(e,Effect::Change(Change::AddToPlaylist{items,at:PlaylistPosition::AfterUid(uid),..}) if items.len()==1 && uid.as_ref()=="0000000000000000")));
    lab.step(&Step::Drag(name("tracklist-row-title"), name("tracklist-row-title#3"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e,Effect::Change(Change::MoveInPlaylist{uids,..}) if uids.len()==1)));
    click(&mut lab, "tracklist-row-title#1");
    key(&mut lab, "Delete");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Change(Change::RemoveFromPlaylist{uids,..}) if uids.len()==1)));
}

#[test]
fn rows_that_are_withheld_do_not_appear() {
    use gravify_state::{Answer, Query};
    let uri = Uri::playlist("blocked");
    let query = Query::Playlist(uri.clone(), 0);
    let Answer::Playlist(mut list) = gravify_lab::fake::answer(&query) else { panic!() };
    list.items.truncate(6);
    (list.total_count, list.next_cursor) = (6, None);
    for i in [0, 1, 4] {
        let gone = gravify_model::Episode { uri: Uri::episode("e"), playable: false, ..Default::default() };
        list.items[i].content = gravify_model::PlaylistItemContent::Episode(Box::new(gone));
    }
    let uids: Vec<_> = list.items.iter().map(|i| i.uid.clone()).collect();
    let mut lab = page("/album/x");
    lab.hold_answers(true);
    lab.act(gravify_state::Action::Open(uri));
    lab.event(gravify_state::Event::Answer(query, Ok(Answer::Playlist(list))));
    lab.wait(600);
    let rows = lab.outcome().elements.iter().filter(|e| e.name == "tracklist-row").count();
    assert_eq!(rows, 3);
    lab.hold_answers(false);
    // The second row is the fourth of the server's list.
    lab.step(&Step::DoubleClick(name("tracklist-row-title#1"))).unwrap();
    let started = lab.effects().iter().any(|e| {
        matches!(e, Effect::Player(Command::PlayContext { start: Some(gravify_state::StartAt::Uid(uid)), .. }) if *uid == uids[3])
    });
    assert!(started, "{:?}", lab.effects().last());
}

#[test]
fn large_playlist_filter_and_sort_include_the_last_page() {
    let mut lab = page("/playlist/large");
    click(&mut lab, "search-button");
    lab.step(&Step::Type("Northern Lights".into())).unwrap();
    wait_for_rows(&mut lab);
    assert!(lab.app().store.playlists.view(&Uri::playlist("large")).ready().unwrap().rows.is_complete());
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Duration");
    wait_for_rows(&mut lab);
    lab.step(&Step::DoubleClick(name("tracklist-row-title"))).unwrap();
    let playlist = lab.app().store.playlists.view(&Uri::playlist("large")).ready().unwrap();
    // The fixture also uses song names for albums.
    let mut expected: Vec<_> = playlist
        .rows
        .loaded()
        .filter_map(|(_, row)| row.content.as_track())
        .filter(|s| {
            s.name.as_ref() == "Northern Lights"
                || s.album.as_ref().is_some_and(|a| a.name.as_ref() == "Northern Lights")
        })
        .collect();
    expected.sort_by_key(|s| s.duration_ms);
    let queued = lab
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Player(Command::PlayItems { items, .. }) => Some(items),
            _ => None,
        })
        .expect("filtered playback");
    assert!(queued.iter().eq(expected.iter().map(|t| &t.uri)));
    key(&mut lab, "Escape");
    wait_for_rows(&mut lab);
    lab.wait(500);
    assert!(visible(&lab, "selected-track-row"));
    lab.step(&Step::Wheel(-10_000.)).unwrap();
    lab.wait(500);
    scroll(&mut lab, -100.);
    wait_for_rows(&mut lab);
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Compact");
    assert!(lab.app().music.compact);
}

#[test]
fn empty_playlist_offers_search_and_recommendations() {
    let mut lab = page("/playlist/empty");
    assert!(!visible(&lab, "play-button"));
    click(&mut lab, "add-recommendation");
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::AddToPlaylist { at: PlaylistPosition::Bottom, .. }))));
    click(&mut lab, "Search for songs or episodes");
    lab.step(&Step::Type("tea".into())).unwrap();
    assert!(visible(&lab, "recommended-track"));
}

#[test]
fn liked_rows_use_library_mutations_and_support_select_all() {
    let mut lab = page("/collection/tracks");
    assert!(visible(&lab, "shuffle-button"));
    click(&mut lab, "tracklist-row-title");
    key(&mut lab, "ctrl+a");
    lab.wait(200);
    key(&mut lab, "ctrl+c");
    assert!(lab.effects().iter().any(|e| matches!(e,Effect::Copy(text) if text.lines().count()==640)));
    key(&mut lab, "Escape");
    click(&mut lab, "tracklist-row-title#1");
    key(&mut lab, "Delete");
    assert!(lab.effects().iter().any(|e| matches!(e,Effect::Change(Change::Save{uris,to:false}) if uris.len()==1)));
}

#[test]
fn album_opens_cover_and_switches_density() {
    let mut lab = page("/album/double");
    assert!(visible(&lab, "album-disc"));
    click(&mut lab, "cover-art-image");
    assert!(visible(&lab, "cover-art-modal"));
    key(&mut lab, "Escape");
    assert!(!visible(&lab, "cover-art-modal"));
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Compact");
    assert!(lab.app().music.compact_album);
    assert_eq!(lab.outcome().elements.iter().find(|e| e.name == "tracklist-row").unwrap().rect[3], 32.);
}
#[test]
fn album_deep_link_reveals_a_hidden_track() {
    let lab = page("/album/x");
    let target = &lab.app().store.albums.view(&Uri::album("x")).ready().unwrap().rows.get(11).unwrap().uri;
    let jumped = page(&format!("/album/x?highlight={target}"));
    assert!(visible(&jumped, "highlight"));
    assert!(jumped.app().scroll_top > 0.);
}
#[test]
fn prerelease_buttons_follow_release_time() {
    let mut lab = page("/prerelease/upcoming");
    assert!(visible(&lab, "countdown"));
    click(&mut lab, "pre-save-button");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { to: true, .. }))));
    let mut recent = page("/prerelease/recent");
    click(&mut recent, "pre-save-button");
    assert_eq!(recent.outcome().page, "/album/released");
    assert_eq!(page("/prerelease/past").outcome().page, "/album/released");
}

fn scroll(lab: &mut Lab, notches: f32) {
    lab.step(&Step::Hover(name("main-view"))).unwrap();
    lab.step(&Step::Wheel(notches)).unwrap();
    lab.wait(400)
}

#[test]
fn artist_follow_badges_and_popular() {
    let mut lab = page("/artist/x");
    click(&mut lab, "follow-button");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { to: false, .. }))));
    click(&mut lab, "artist-verified-badge");
    assert!(visible(&lab, "artist-badges"));
    key(&mut lab, "Escape");
    scroll(&mut lab, 3.);
    click(&mut lab, "See more");
    scroll(&mut lab, 3.);
    assert!(visible(&lab, "Show less"));
}

/// Its height is known only after it was drawn once. Nothing else would ask for another frame.
#[test]
fn the_window_of_the_badges_is_as_high_as_what_is_in_it() {
    let mut lab = page("/artist/x");
    lab.reduce_motion(true);
    let button = lab.find(&Target::Name("artist-verified-badge".into())).unwrap();
    lab.step(&Step::Hover(Target::At(button.x, button.y))).unwrap();
    lab.wait(1500);
    let height = |lab: &Lab| lab.outcome().elements.iter().find(|e| e.name == "artist-badges").map(|e| e.rect[3]);
    use gravify_ui::rust_glass::input::Event as Input;
    lab.frame(&[Input::PointerDown]);
    lab.frame(&[Input::PointerUp]);
    for _ in 0..5 {
        if lab.next_frame().is_none_or(|s| s > 0.) {
            break;
        }
        lab.frame(&[]);
    }
    let seen = height(&lab).unwrap();
    lab.wait(500);
    assert_eq!(Some(seen), height(&lab));
    assert!(seen > 216.);
}

#[test]
fn discography_switches_mode_and_replaces_filter() {
    let mut lab = page("/artist/x/discography");
    wait_for(&mut lab, "release-image");
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Grid");
    assert!(lab.app().music.grid);
    wait_for(&mut lab, "card");
    click(&mut lab, "discography-filter");
    click(&mut lab, "menu-item: Albums");
    assert_eq!(lab.outcome().page, "/artist/x/discography/album");
}

#[test]
fn artist_concert_and_saved_routes() {
    let mut lab = page("/artist/quiet/concerts");
    click(&mut lab, "browse-events");
    assert_eq!(lab.outcome().page, "/concerts");
    assert!(visible(&page("/artist/x/saved"), "tracklist-row"));
    assert!(visible(&page("/artist/x/saved-releases"), "card"));
    assert!(visible(&page("/artist/x/related"), "card"));
}

#[test]
fn shift_ctrl_middle_and_right_click_keep_row_identities() {
    let mut lab = page("/playlist/small");
    click(&mut lab, "tracklist-row-title");
    lab.step(&Step::ModifiedClick("shift".into(), name("tracklist-row-title#2"))).unwrap();
    lab.step(&Step::ModifiedClick("ctrl".into(), name("tracklist-row-title#1"))).unwrap();
    lab.step(&Step::MiddleClick(name("tracklist-row-title#3"))).unwrap();
    // The middle click scrolls the page until the next press.
    key(&mut lab, "Escape");
    lab.step(&Step::RightClick(name("tracklist-row-title#2"))).unwrap();
    click(&mut lab, "menu-item: Remove from this playlist");
    click(&mut lab, "Remove");
    assert!(lab.effects().iter().any(|e|matches!(e,Effect::Change(Change::RemoveFromPlaylist{uids,..}) if uids.len()==2 && uids[0].as_ref()=="0000000000000000" && uids[1].as_ref()=="0000000000000002")));
}

/// The pages between the two clicks were only passed, so nobody has asked for them yet.
#[test]
fn a_range_over_passed_pages_is_whole_before_it_is_changed_or_dragged() {
    let mut lab = page("/playlist/large");
    click(&mut lab, "tracklist-row-title");
    lab.hold_answers(true);
    for _ in 0..12 {
        lab.step(&Step::Wheel(400.)).unwrap();
    }
    lab.hold_answers(false);
    wait_for(&mut lab, "tracklist-row-title#3");
    lab.hold_answers(true);
    lab.step(&Step::ModifiedClick("shift".into(), name("tracklist-row-title#3"))).unwrap();
    // A part of it would go without a word.
    lab.step(&Step::RightClick(name("tracklist-row-title#3"))).unwrap();
    assert!(!visible(&lab, "context-menu"));
    lab.step(&Step::Drag(name("tracklist-row-title#3"), Target::At(640., 700.))).unwrap();
    assert_eq!(lab.last_drag(), None);
    lab.hold_answers(false);
    lab.wait(2000);
    lab.step(&Step::RightClick(name("tracklist-row-title#3"))).unwrap();
    click(&mut lab, "menu-item: Remove from this playlist");
    click(&mut lab, "Remove");
    let removed = lab.effects().iter().find_map(|e| match e {
        Effect::Change(Change::RemoveFromPlaylist { uids, .. }) => Some(uids.clone()),
        _ => None,
    });
    let removed = removed.expect("nothing was removed");
    let last = u64::from_str_radix(&removed[removed.len() - 1], 16).unwrap() as usize;
    assert!(last > 3_000, "it did not scroll far enough: {last}");
    assert_eq!(removed.len(), last + 1);
}

#[test]
fn paste_without_rows_and_rapid_paste_are_safe() {
    let mut lab = page("/playlist/empty");
    for _ in 0..2 {
        lab.step(&Step::Paste("spotify:track:one".into())).unwrap();
    }
    assert_eq!(
        lab.effects()
            .iter()
            .filter(|e| matches!(e, Effect::Change(Change::AddToPlaylist { at: PlaylistPosition::Bottom, .. })))
            .count(),
        1
    );
}

#[test]
fn artist_about_opens_and_closes() {
    let mut lab = page("/artist/x");
    for _ in 0..14 {
        if visible(&lab, "about-card") {
            break;
        }
        scroll(&mut lab, 4.);
    }
    click(&mut lab, "about-card");
    assert!(visible(&lab, "artist-about"));
    click(&mut lab, "gallery-next");
    click(&mut lab, "Close");
    lab.wait(400);
    assert!(!visible(&lab, "artist-about"));
}

#[test]
fn missing_music_shows_the_error_page() {
    assert!(visible(&page("/album/missing"), "error-page"));
}
#[test]
fn preview_double_click_only_queues_playable_singles() {
    let mut lab = page("/prerelease/upcoming");
    lab.step(&Step::DoubleClick(name("tracklist-row-title#1"))).unwrap();
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
    assert_eq!(lab.app().toasts.shown().last().unwrap().text, gravify_state::Message::UnableToPlay);
    lab.step(&Step::DoubleClick(name("tracklist-row-title"))).unwrap();
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Player(Command::PlayItems{items,start:0,..}) if items.len()==2)));
}

#[test]
fn liked_tags_filter_the_whole_collection() {
    let mut lab = page("/collection/tracks");
    click(&mut lab, "option");
    wait_for_rows(&mut lab);
    let height = lab.outcome().elements.into_iter().find(|e| e.name == "track-rows").unwrap().rect[3];
    assert_eq!(height, 80. * 56.);
}

#[test]
fn scrolled_playlist_pins_column_controls_under_topbar() {
    let mut lab = page("/playlist/public");
    scroll(&mut lab, 6.);
    let marks = lab.outcome().elements;
    let top = marks.iter().find(|e| e.name == "topbar").unwrap().rect;
    let header = marks.iter().find(|e| e.name == "tracklist-header").unwrap().rect;
    assert_eq!(top[1] + top[3], header[1]);
}

#[test]
fn paste_into_global_search_never_changes_the_open_playlist() {
    let mut lab = page("/playlist/small");
    key(&mut lab, "ctrl+l");
    assert!(visible(&lab, "search-dropdown"));
    lab.step(&Step::Paste("spotify:track:one".into())).unwrap();
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::AddToPlaylist { .. }))));
}

#[test]
fn rows_ask_for_their_marks_in_one_request() {
    let lab = Lab::new(&Setup { page: "/playlist/x".into(), ..Setup::default() }).unwrap();
    let marks: Vec<usize> = lab
        .requests()
        .iter()
        .filter_map(|q| match q {
            gravify_state::Query::Saved(uris) => Some(uris.len()),
            _ => None,
        })
        .collect();
    assert!(marks.len() <= 4 && marks.iter().any(|n| *n >= 5), "{marks:?}");
}

#[test]
fn delete_in_another_part_of_the_window_keeps_the_selected_rows() {
    let removed = |lab: &Lab| {
        lab.effects().iter().filter(|e| matches!(e, Effect::Change(Change::RemoveFromPlaylist { .. }))).count()
    };
    let mut lab = page("/playlist/small");
    click(&mut lab, "tracklist-row-title");
    click(&mut lab, "Search in Your Library");
    lab.step(&Step::Type("ab".into())).unwrap();
    lab.step(&Step::Key("Backspace".into())).unwrap();
    assert_eq!(removed(&lab), 0);
    click(&mut lab, "tracklist-row-title");
    lab.step(&Step::Key("Backspace".into())).unwrap();
    assert_eq!(removed(&lab), 1);
}

#[test]
fn t42_column_picker_stays_open_and_updates_visibility() {
    let mut lab = page("/playlist/public");
    lab.step(&Step::RightClick(name("columnheader#1"))).unwrap();
    assert!(visible(&lab, "menuitemcheckbox"));
    click(&mut lab, "menuitemcheckbox");
    assert!(visible(&lab, "menuitemcheckbox"));
    assert!(lab.app().music.hidden_columns.contains(&gravify_state::music::Sort::Album));
    key(&mut lab, "Escape");
    assert!(!visible(&lab, "menuitemcheckbox"));
}

#[test]
fn measured_music_headers_and_first_row() {
    use gravify_state::RightPanel;
    for (width, height, left, right, header, first) in [
        (800, 600, 72, 280, 186., [105., 376., 382., 56.]),
        (1440, 900, 420, 420, 186., [453., 376., 534., 56.]),
        (1920, 1080, 420, 420, 324., [461., 546., 998., 56.]),
    ] {
        for (path, extra) in [("/playlist/public", 0.), ("/album/x", 0.), ("/collection/tracks", 48.)] {
            let mut lab = Lab::new(&Setup {
                page: path.into(),
                width,
                height,
                right: Some(RightPanel::NowPlaying),
                ..Setup::default()
            })
            .unwrap();
            lab.step(&Step::Panels(left, right)).unwrap();
            lab.wait(450);
            let result = lab.outcome();
            let get = |key: &str| {
                result.elements.iter().find(|e| e.name == key).unwrap_or_else(|| panic!("missing {key} on {path}")).rect
            };
            let mut expected = first;
            expected[1] += extra;
            for (x, y) in get("tracklist-row").into_iter().zip(expected) {
                assert!((x - y).abs() <= 1., "{path} {width} expected {expected:?} got {:?}", get("tracklist-row"));
            }
            assert!((get("entity-header")[3] - header).abs() <= 1.);
            assert!((get("action-bar")[1] - (64. + header)).abs() <= 1.);
        }
    }
}

fn audit() -> Lab {
    Lab::new(&Setup { page: "/playlist/row-audit".into(), width: 1600, height: 1100, ..Setup::default() }).unwrap()
}
fn double(lab: &mut Lab, i: usize) {
    lab.step(&Step::DoubleClick(name(&format!("tracklist-row-title#{i}")))).unwrap();
}
fn row_plays(lab: &Lab) -> usize {
    lab.effects().iter().filter(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))).count()
}
#[test]
fn t3_audiobook_title_opens_book() {
    let mut lab = audit();
    click(&mut lab, "internal-track-link");
    assert_eq!(lab.outcome().page, "/show/book");
}
#[test]
fn t5_episode_byline_opens_show() {
    let mut lab = audit();
    click(&mut lab, "show-link#1");
    assert_eq!(lab.outcome().page, "/show/series");
}
#[test]
fn t11_throttle_double_play_per_row() {
    let mut lab = audit();
    double(&mut lab, 0);
    double(&mut lab, 0);
    assert_eq!(row_plays(&lab), 1);
    lab.wait(350);
    double(&mut lab, 0);
    assert_eq!(row_plays(&lab), 2);
}
#[test]
fn t14_unavailable_row_shows_message() {
    let mut lab = audit();
    double(&mut lab, 5);
    assert!(lab.app().dialog.is_none());
    assert!(lab.app().toasts.shown().iter().any(|toast| toast.text == gravify_state::Message::UnableToPlay));
}
#[test]
fn t15_hidden_row_offers_undo() {
    let mut lab = audit();
    lab.act(gravify_state::Action::Do(Change::Hide {
        uri: Uri::track("song0"),
        context: Some(Uri::playlist("row-audit")),
        to: true,
    }));
    double(&mut lab, 0);
    lab.wait(250);
    click(&mut lab, "Undo");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Hide { to: false, .. }))));
}
#[test]
fn t16_disabled_explicit_content_opens_prompt() {
    let mut lab = audit();
    double(&mut lab, 1);
    assert_eq!(lab.app().dialog, Some(Dialog::Explicit));
}
#[test]
fn t17_locked_episode_and_book_do_not_start_playback() {
    let mut lab = audit();
    double(&mut lab, 4);
    assert_eq!(lab.app().dialog, Some(Dialog::Subscription));
    let mut book = audit();
    book.step(&Step::DoubleClick(name("tracklist-row#2"))).unwrap();
    assert_eq!(book.outcome().page, "/show/book");
    assert_eq!(row_plays(&book), 0);
}
#[test]
fn t23_more_button_opens_the_song_menu() {
    let mut lab = audit();
    lab.step(&Step::Hover(name("tracklist-row-title"))).unwrap();
    click(&mut lab, "row-more-button");
    assert!(visible(&lab, "context-menu"));
}
#[test]
fn t24_hide_in_editorial_playlist_has_seven_second_undo() {
    use gravify_state::Event;
    let mut lab = audit();
    lab.step(&Step::Hover(name("tracklist-row-title"))).unwrap();
    click(&mut lab, "hide-button");
    let change = Change::Hide { uri: Uri::track("song0"), context: Some(Uri::playlist("row-audit")), to: true };
    assert!(lab.effects().contains(&Effect::Change(change.clone())));
    lab.event(Event::Changed(change, Ok(None)));
    lab.wait(300);
    let toast = lab.app().toasts.shown().last().unwrap();
    assert_eq!(toast.leaves_at - toast.shown_at, 7.);
    click(&mut lab, "Undo");
    assert!(lab.app().music.hidden.is_empty());
}
#[test]
fn t27_bars_stop_when_window_loses_focus() {
    use gravify_state::Event;
    let mut lab = audit();
    let list = lab.app().store.playlists.view(&Uri::playlist("row-audit")).ready().unwrap();
    let item = list.rows.get(0).unwrap();
    let mut report = gravify_lab::fake::playing();
    let playing = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
    playing.uid = item.uid.clone();
    playing.item = item.content.clone();
    report.context.as_mut().unwrap().uri = Uri::playlist("row-audit");
    report.is_playing = true;
    lab.event(Event::Player(Box::new(report)));
    assert!(visible(&lab, "equalizer-moving"));
    lab.step(&Step::Focus(false)).unwrap();
    assert!(visible(&lab, "equalizer-still"));
}
#[test]
fn t30_horizontal_arrows_move_cell_focus() {
    let mut lab = audit();
    click(&mut lab, "tracklist-row-title");
    let start = lab.find(&name("focused-track-cell")).unwrap().x;
    key(&mut lab, "Right");
    assert!(lab.find(&name("focused-track-cell")).unwrap().x > start);
    key(&mut lab, "Left");
    assert_eq!(lab.find(&name("focused-track-cell")).unwrap().x, start);
}
#[test]
fn t32_space_on_focused_row_toggles_player() {
    let mut lab = audit();
    click(&mut lab, "tracklist-row-title");
    key(&mut lab, "Space");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::Resume | Command::Pause))));
}
#[test]
fn t40_drag_unselected_row_preserves_prior_selection() {
    let mut lab = audit();
    click(&mut lab, "tracklist-row-title");
    let start = lab.find(&name("selected-track-row")).unwrap();
    lab.step(&Step::Drag(name("tracklist-row-title#1"), name("entity-header"))).unwrap();
    assert_eq!(lab.find(&name("selected-track-row")).unwrap(), start);
}
#[test]
fn t43_column_drag_and_keyboard_preserve_grid_width() {
    let mut lab = audit();
    let x = |lab: &Lab| lab.find(&name("column-resizer")).unwrap().x;
    let before = x(&lab);
    click(&mut lab, "column-resizer");
    key(&mut lab, "Right");
    assert!((x(&lab) - before - 10.).abs() < 1.);
    key(&mut lab, "Left");
    assert!((x(&lab) - before).abs() < 1.);
    let y = lab.find(&name("column-resizer")).unwrap().y;
    lab.step(&Step::Drag(name("column-resizer"), Target::At(before + 20., y))).unwrap();
    assert!((x(&lab) - before - 20.).abs() < 1.);
}
#[test]
fn t44_highlight_selects_and_focuses_the_scrolled_row() {
    let mut lab = page("/playlist/row-audit?highlight=spotify:track:song75");
    lab.wait(600);
    assert!(lab.app().scroll_top > 0.);
    assert_eq!(lab.find(&name("highlight")).unwrap(), lab.find(&name("focused-track-row")).unwrap());
    assert_eq!(lab.find(&name("highlight")).unwrap(), lab.find(&name("selected-track-row")).unwrap());
}

#[test]
fn public_editorial_banner_keeps_the_visibility_label() {
    let lab = page("/playlist/banner");
    assert!(visible(&lab, "entity-pretitle"));
    assert!(!visible(&lab, "playlist-image"));
    let header = lab.outcome().elements.into_iter().find(|m| m.name == "entity-header").unwrap();
    assert_eq!(header.rect[3], 360.);
}

#[test]
fn the_cover_of_liked_songs_runs_to_green_behind_a_heart_that_stands_out() {
    let mut lab = page("/collection/tracks");
    let [x, y, w, h] = lab.outcome().elements.iter().find(|e| e.name == "playlist-image").unwrap().rect;
    let bytes = lab.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let line = reader.next_frame(&mut pixels).unwrap().width as usize * 4;
    let at = |fx: f32, fy: f32| {
        let i = (y + h * fy) as usize * line + (x + w * fx) as usize * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    // Read from a capture of the official client.
    for (f, expected) in [(0.1, [76, 21, 242]), (0.25, [95, 56, 238]), (0.75, [162, 180, 223]), (0.9, [182, 216, 219])]
    {
        let got = at(f, f);
        assert!(got.iter().zip(expected).all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 4), "{f}: {got:?}, not {expected:?}");
    }
    for (fx, fy) in [(0.5, 0.5), (0.36, 0.44), (0.64, 0.44), (0.5, 0.62)] {
        assert_eq!(at(fx, fy), [255; 3], "heart at {fx} {fy}");
    }
    for (fx, fy) in [(0.33, 0.44), (0.67, 0.44), (0.5, 0.66), (0.4, 0.6)] {
        assert_ne!(at(fx, fy), [255; 3], "beside the heart at {fx} {fy}");
    }
}

/// Gray rows stood there first, although the page of the artist had brought these cards.
#[test]
fn a_shelf_shows_the_cards_it_knows_until_all_are_there() {
    let mut lab = page("/artist/x");
    lab.hold_answers(true);
    let related = gravify_state::Route::Artist("x".into(), gravify_state::ArtistPage::Related);
    lab.act(gravify_state::Action::Go(related.into()));
    lab.wait(600);
    assert!(visible(&lab, "card"));
    lab.hold_answers(false);
    lab.wait(600);
    assert!(visible(&lab, "card"));
}
