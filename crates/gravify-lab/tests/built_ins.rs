//! Each extension that comes with the program does something that is seen at once, and nothing while it is off.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::builtin::{BuiltIn, Change, Order, Rule};
use gravify_state::{
    Action, Command, Dialog, Effect, Event, Failure, Message, Query, RightPanel, Route, Setting, Shuffle,
};

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1440, height: 900, ..Setup::default() }).unwrap()
}

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn has(l: &Lab, name: &str) -> bool {
    l.find(&mark(name)).is_ok()
}

fn click(l: &mut Lab, name: &str) {
    l.step(&Step::Click(mark(name))).unwrap_or_else(|e| panic!("click {name}: {e}"));
    l.wait(50);
}

fn on(l: &mut Lab, one: BuiltIn) {
    l.built_in(one.key(), true).unwrap();
}

#[test]
fn the_page_has_a_switch_for_each_and_the_settings_lead_to_it() {
    let mut l = page("/preferences");
    click(&mut l, "settings-search-button");
    l.step(&Step::Type("extensions".into())).unwrap();
    l.wait(50);
    click(&mut l, "gravify.extensions");
    assert_eq!(l.app().page().route, Route::Extensions);
    for one in BuiltIn::ALL {
        click(&mut l, "extension-find");
        l.step(&Step::Key("Ctrl+A".into())).unwrap();
        l.step(&Step::Type(one.name().into())).unwrap();
        l.wait(50);
        click(&mut l, &format!("built-in:{}", one.key()));
        assert!(l.app().has(*one), "{one:?}");
        assert!(l.effects().contains(&Effect::SaveSettings));
    }
    click(&mut l, "extension-find");
    l.step(&Step::Key("Ctrl+A".into())).unwrap();
    l.step(&Step::Type("beside its SLIDER".into())).unwrap();
    l.wait(50);
    assert!(!has(&l, "built-in:key-tempo"), "only what was looked for");
    click(&mut l, "built-in:volume-number");
    assert!(!l.app().has(BuiltIn::VolumeNumber));
}

fn seeks(l: &Lab) -> Vec<u64> {
    let to = |e: &Effect| if let Effect::Player(Command::SeekTo(ms)) = e { Some(*ms) } else { None };
    l.effects().iter().filter_map(to).collect()
}

#[test]
fn a_part_of_a_song_is_repeated() {
    let mut l = page("/");
    l.step(&Step::RightClick(mark("playback-progressbar"))).unwrap();
    l.wait(200);
    assert!(!has(&l, "loop-part") && l.outcome().elements.iter().all(|e| !e.name.starts_with("menu-item")));
    on(&mut l, BuiltIn::LoopPart);
    let mut report = gravify_lab::fake::playing();
    (report.is_playing, report.position_ms, report.allowed.seek) = (true, 20_000, true);
    l.event(Event::Player(Box::new(report)));
    l.wait(50);
    click(&mut l, "loop-part");
    assert!(has(&l, "loop-from") && !has(&l, "loop-to"));
    l.wait(1_500);
    click(&mut l, "loop-part");
    assert!(has(&l, "loop-from") && has(&l, "loop-to") && has(&l, "loop-line"));
    let part = l.app().looping.clone().unwrap();
    assert!(seeks(&l).ends_with(&[part.from_ms]), "it goes on at the beginning of the part");
    click(&mut l, "loop-part");
    assert!(!has(&l, "loop-from") && l.app().looping.is_none());
    l.step(&Step::RightClick(mark("playback-progressbar"))).unwrap();
    l.wait(200);
    let entry =
        l.outcome().elements.iter().find(|e| e.name.starts_with("menu-item: Repeat up to")).unwrap().name.clone();
    click(&mut l, &entry);
    assert_eq!(l.app().looping.as_ref().unwrap().from_ms, 0);
}

#[test]
fn a_mark_is_named_and_leads_to_its_place() {
    let mut l = page("/");
    assert!(!has(&l, "song-marks"));
    on(&mut l, BuiltIn::SongMarks);
    click(&mut l, "song-marks");
    l.wait(200);
    let entry = l.outcome().elements.iter().find(|e| e.name.starts_with("menu-item: Mark ")).unwrap().name.clone();
    click(&mut l, &entry);
    l.wait(400);
    l.step(&Step::Type("Solo".into())).unwrap();
    click(&mut l, "save-mark");
    l.wait(400);
    let song = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    let marks = l.app().settings.built_in.marks.of(&song).to_vec();
    assert_eq!((marks.len(), &*marks[0].1), (1, "Solo"));
    l.act(Action::Seek(marks[0].0 / 2));
    l.wait(50);
    click(&mut l, &format!("song-mark:{}", marks[0].0));
    assert!(seeks(&l).ends_with(&[marks[0].0]));
    on(&mut l, BuiltIn::KeyTempo);
    l.built_in("song-marks", false).unwrap();
    assert!(!has(&l, &format!("song-mark:{}", marks[0].0)));
}

#[test]
fn the_player_gets_its_buttons_and_the_number() {
    let mut l = page("/");
    for name in ["jump-to-song", "sleep-timer", "volume-number"] {
        assert!(!has(&l, name), "{name}");
    }
    for one in [BuiltIn::JumpToSong, BuiltIn::SleepTimer, BuiltIn::VolumeNumber] {
        on(&mut l, one);
    }
    for name in ["jump-to-song", "sleep-timer", "volume-number", "lyrics-button", "volume-bar"] {
        assert!(has(&l, name), "{name}");
    }
    click(&mut l, "jump-to-song");
    assert_ne!(l.app().page().route, Route::Home);
    let song = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    assert_eq!(l.app().page().param("highlight"), Some(song.as_str()));
}

#[test]
fn the_queue_says_how_long_it_plays() {
    let mut l = page("/");
    l.act(Action::RightButton { panel: RightPanel::Queue, same_subject: true });
    l.wait(400);
    assert!(!has(&l, "queue-time"));
    on(&mut l, BuiltIn::QueueTime);
    assert!(has(&l, "queue-time"));
}

#[test]
fn the_queue_becomes_a_private_playlist_once_per_click() {
    let mut l = page("/");
    l.act(Action::RightButton { panel: RightPanel::Queue, same_subject: true });
    l.wait(400);
    assert!(!has(&l, "save-queue"));
    on(&mut l, BuiltIn::SaveQueue);
    let made = |l: &Lab| {
        let one = |e: &Effect| match e {
            Effect::Change(gravify_state::Change::CreatePlaylist { items, private: true, .. }) => Some(items.clone()),
            _ => None,
        };
        l.effects().iter().filter_map(one).collect::<Vec<_>>()
    };
    assert!(made(&l).is_empty());
    click(&mut l, "save-queue");
    click(&mut l, "save-queue");
    let player = &l.app().player;
    let all = made(&l);
    assert_eq!(all.len(), 1);
    assert_eq!(&all[0][0], player.playing.as_ref().unwrap().item.uri());
    assert_eq!(all[0].len(), 1 + player.upcoming().len());
}

#[test]
fn a_list_plays_in_an_order_of_its_own() {
    for path in ["/playlist/long", "/collection/tracks", "/album/x"] {
        let mut l = page(path);
        l.wait(200);
        assert!(!has(&l, "fair-shuffle"));
        on(&mut l, BuiltIn::FairShuffle);
        click(&mut l, "fair-shuffle");
        let start = std::time::Instant::now();
        while l.app().to_shuffle.is_some() {
            assert!(start.elapsed().as_secs() < 20, "{path}: it never begins");
            std::thread::sleep(std::time::Duration::from_millis(5));
            l.wait(20);
        }
        // The lab notes what a frame asked for in the next one.
        l.wait(50);
        let played: Vec<_> = l.effects().iter().filter(|e| matches!(e, Effect::Player(_))).cloned().collect();
        let [Effect::Player(Command::SetShuffle(Shuffle::Off)), Effect::Player(Command::PlayItems { context, items, start: 0 })] =
            &played[..]
        else {
            panic!("{path}: {played:?}")
        };
        let list = context.clone().unwrap();
        let store = &l.app().store;
        let (all, first): (Vec<Uri>, _) = if path.contains("album") {
            let rows = &store.albums.view(&list).ready().unwrap().rows;
            (rows.loaded().filter(|(_, s)| s.playable).map(|(_, s)| s.uri.clone()).collect(), rows.is_complete())
        } else if list.is_liked_songs() {
            let rows = &store.liked.view(&()).ready().unwrap().rows;
            (rows.loaded().filter(|(_, s)| s.playable).map(|(_, s)| s.uri.clone()).collect(), rows.is_complete())
        } else {
            let rows = &store.playlists.view(&list).ready().unwrap().rows;
            (rows.loaded().map(|(_, r)| r.content.uri().clone()).collect(), rows.is_complete())
        };
        assert!(first, "{path}: the whole list");
        let sorted = |list: &[Uri]| {
            let mut list: Vec<String> = list.iter().map(|u| u.to_string()).collect();
            list.sort();
            list
        };
        assert!(items.len() <= all.len() && items.len() > 3);
        assert!(all.len() < 5 || items[..] != all[..items.len()], "{path}: another order");
        if !path.contains("playlist") {
            assert_eq!(sorted(items), sorted(&all));
        }
    }
}

#[test]
fn a_fair_shuffle_of_a_list_that_does_not_come_says_so_and_plays_nothing() {
    let mut l = page("/playlist/long");
    on(&mut l, BuiltIn::FairShuffle);
    let list = Uri::playlist("long");
    let missing = l.app().store.playlists.view(&list).ready().unwrap().rows.missing().start;
    let rest = Query::Playlist(list.clone(), missing);
    l.hold_answers(true);
    click(&mut l, "fair-shuffle");
    assert_eq!(l.app().to_shuffle.as_ref(), Some(&list));
    l.event(Event::Answer(rest, Err(Failure::Busy(Some(30)))));
    l.wait(100);
    assert_eq!(l.app().to_shuffle, None);
    assert_eq!(l.app().toasts.shown().last().unwrap().text, Message::Failed(Failure::Other));
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Player(_))), "half a list is not played");
    // Nor does it wait on when it is switched off.
    click(&mut l, "fair-shuffle");
    assert_eq!(l.app().to_shuffle.as_ref(), Some(&list), "another click tries again");
    l.built_in("fair-shuffle", false).unwrap();
    assert_eq!(l.app().to_shuffle, None);
}

#[test]
fn details_of_a_song_are_asked_for_once_and_only_when_opened() {
    let mut l = page("/playlist/small");
    on(&mut l, BuiltIn::SongDetails);
    let asked = |l: &Lab| l.requests().iter().filter(|q| matches!(q, gravify_state::Query::TrackDetails(_))).count();
    l.step(&Step::RightClick(Target::At(500., 560.))).unwrap();
    l.wait(200);
    assert_eq!(asked(&l), 0);
    click(&mut l, "menu-item: Song details");
    l.wait(600);
    assert_eq!(asked(&l), 1);
    for line in ["Released", "Label", "ISRC", "Tempo", "Key"] {
        assert!(has(&l, &format!("detail:{line}")), "{line}");
    }
    let of = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
    let (window, last) = (of("song-details"), of("detail:Key"));
    let below = window[1] + window[3] - last[1] - last[3];
    assert!((8. ..=24.).contains(&below), "as high as its rows: {below}");
    click(&mut l, "detail:ISRC");
    assert!(l.effects().contains(&Effect::Copy("QZABC1900042".into())));
}

#[test]
fn a_playlist_is_sorted_by_plays_tempo_and_key() {
    let mut l = page("/playlist/small");
    click(&mut l, "combobox");
    l.wait(200);
    assert!(!has(&l, "menu-item: Tempo") && has(&l, "menu-item: Duration"));
    l.step(&Step::Key("Escape".into())).unwrap();
    on(&mut l, BuiltIn::MoreOrders);
    let asked = |l: &Lab| l.requests().iter().filter(|q| matches!(q, gravify_state::Query::TrackAudio(_))).count();
    let list = Uri::playlist("small");
    for (name, questions) in [("Plays", 0), ("Tempo", 1), ("Key", 1)] {
        click(&mut l, "combobox");
        l.wait(200);
        click(&mut l, &format!("menu-item: {name}"));
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(3));
            l.wait(20);
        }
        assert_eq!(asked(&l), questions, "{name}");
        click(&mut l, "play-button");
        let items = l.effects().iter().rev().find_map(|e| match e {
            Effect::Player(Command::PlayItems { items, .. }) => Some(items.clone()),
            _ => None,
        });
        let items = items.unwrap_or_else(|| panic!("{name}: {:?}", l.effects()));
        let store = &l.app().store;
        let rows = &store.playlists.view(&list).ready().unwrap().rows;
        let ranks = store.audio.ranks(l.app().music.by);
        let of = |uri: &Uri| match name {
            "Plays" => {
                u64::MAX
                    - rows
                        .loaded()
                        .find_map(|(_, r)| r.content.as_track().filter(|t| t.uri == *uri)?.playcount)
                        .unwrap()
            }
            _ => ranks[uri],
        };
        let numbers: Vec<u64> = items.iter().map(of).collect();
        assert!(numbers.len() > 3 && numbers.is_sorted(), "{name}: {numbers:?}");
    }
    // One question holds a hundred songs, and more than one is not asked.
    let mut l = page("/playlist/long");
    on(&mut l, BuiltIn::MoreOrders);
    click(&mut l, "combobox");
    l.wait(200);
    assert!(!has(&l, "menu-item: Tempo") && has(&l, "menu-item: Tempo (100 songs at most)"));
}

#[test]
fn all_lyrics_are_copied_from_the_song_and_from_a_line() {
    let copied = |l: &Lab| {
        let text = |e: &Effect| if let Effect::Copy(text) = e { Some(text.clone()) } else { None };
        l.effects().iter().find_map(text).expect("something was copied")
    };
    for classic in [true, false] {
        let mut l = page("/lyrics");
        if classic {
            l.classic_lyrics();
        }
        l.wait(400);
        l.step(&Step::RightClick(mark("lyrics-line#2"))).unwrap();
        l.wait(200);
        assert!(!has(&l, "menu-item: Copy all lyrics"));
        assert_eq!(has(&l, "menu-item: Copy line"), !classic, "the classic view has no menu, like the official client");
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(300);
        on(&mut l, BuiltIn::CopyLyrics);
        l.wait(50);
        l.step(&Step::RightClick(mark("lyrics-line#2"))).unwrap();
        l.wait(200);
        click(&mut l, "menu-item: Copy all lyrics");
        let song = l.app().player.playing.as_ref().unwrap().item.uri().clone();
        let lines = l.app().store.lyrics_of(&song).ready().unwrap().lines.len();
        let all = copied(&l);
        assert!(all.lines().count() > 3 && all.lines().count() <= lines, "{all}");
        assert!(!all.contains('♪'));
    }
}

#[test]
fn info_of_a_song_is_copied_as_people_write_it() {
    let mut l = page("/playlist/small");
    let song = Step::RightClick(Target::At(500., 560.));
    l.step(&song).unwrap();
    l.wait(200);
    assert!(has(&l, "menu-item: View credits"));
    assert!(!has(&l, "menu-item: Copy title and artist"));
    l.step(&Step::Key("Escape".into())).unwrap();
    on(&mut l, BuiltIn::CopyInfo);
    l.wait(200);
    l.step(&song).unwrap();
    l.wait(200);
    click(&mut l, "menu-item: Copy title and artist");
    assert!(l.effects().contains(&Effect::Copy("Northern Lights - 青い鳥".into())));
}

#[test]
fn a_rule_skips_the_song_that_begins() {
    let mut l = page("/");
    on(&mut l, BuiltIn::SkipSongs);
    l.act(Action::Set(Setting::BuiltIn(Change::Rule(Rule::Live, true))));
    let mut report = gravify_lab::fake::playing();
    let mut now = (**report.playing.as_ref().unwrap()).clone();
    let gravify_model::PlaylistItemContent::Track(song) = &mut now.item else { panic!() };
    (song.uri, song.name) = (Uri::track("live"), "Song - Live in the lab".into());
    (report.playing, report.allowed.next) = (Some(now.into()), true);
    l.event(Event::Player(Box::new(report)));
    l.wait(50);
    assert!(l.effects().contains(&Effect::Player(Command::Next)));
}

#[test]
fn duplicates_are_shown_before_anything_is_removed() {
    let mut l = page("/playlist/mine");
    on(&mut l, BuiltIn::Duplicates);
    let playlist = Uri::playlist("mine");
    l.act(Action::ShowDialog(Some(Dialog::Duplicates { playlist: playlist.clone(), found: None })));
    let start = std::time::Instant::now();
    while matches!(l.app().dialog, Some(Dialog::Duplicates { found: None, .. })) {
        assert!(start.elapsed().as_secs() < 20, "the search does not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
        l.wait(20);
    }
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Change(_))));
    let Some(Dialog::Duplicates { found: Some(_), .. }) = &l.app().dialog else { panic!("{:?}", l.app().dialog) };
    let found = [("u1".into(), "Twice".into()), ("u2".into(), "Again".into())].into();
    l.act(Action::ShowDialog(Some(Dialog::Duplicates { playlist: playlist.clone(), found: Some(found) })));
    l.wait(400);
    click(&mut l, "Remove");
    let gone = gravify_state::Change::RemoveFromPlaylist { playlist, uids: ["u1".into(), "u2".into()].into() };
    assert!(l.effects().contains(&Effect::Change(gone)));
}

/// Its page has no menu in the official client, so nobody could get there.
#[test]
fn liked_songs_has_a_menu_that_finds_duplicates() {
    let mut l = page("/collection/tracks");
    on(&mut l, BuiltIn::Duplicates);
    l.wait(200);
    click(&mut l, "more-button");
    l.wait(200);
    click(&mut l, "menu-item: Remove duplicates");
    let start = std::time::Instant::now();
    while matches!(l.app().dialog, Some(Dialog::Duplicates { found: None, .. })) {
        assert!(start.elapsed().as_secs() < 20, "the search does not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
        l.wait(20);
    }
    let Some(Dialog::Duplicates { playlist, found: Some(_) }) = l.app().dialog.clone() else { panic!() };
    assert!(playlist.is_liked_songs());
    let found = [("spotify:track:twice".into(), "Twice".into())].into();
    l.act(Action::ShowDialog(Some(Dialog::Duplicates { playlist, found: Some(found) })));
    l.wait(400);
    click(&mut l, "Remove");
    let gone = gravify_state::Change::Save { uris: [Uri::track("twice")].into(), to: false };
    assert!(l.effects().contains(&Effect::Change(gone)));
}

/// Something may have been removed on another device since the page was open, and then the last one would go.
#[test]
fn duplicates_are_not_looked_for_in_an_old_list() {
    let mut l = page("/collection/tracks");
    on(&mut l, BuiltIn::Duplicates);
    let look = |l: &mut Lab| {
        l.act(Action::ShowDialog(Some(Dialog::Duplicates { playlist: Uri::liked_songs(), found: None })));
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            l.wait(20);
        }
        matches!(l.app().dialog, Some(Dialog::Duplicates { found: Some(_), .. }))
    };
    assert!(look(&mut l));
    l.act(Action::ShowDialog(None));
    l.act(Action::Go(Route::Settings.into()));
    l.wait(200);
    l.event(Event::LibraryChanged);
    let before = l.requests().len();
    l.hold_answers(true);
    assert!(!look(&mut l), "the old list was good enough");
    l.hold_answers(false);
    assert!(look(&mut l), "it is looked for in the new one");
    assert!(l.requests()[before..].contains(&gravify_state::Query::LikedSongs(0)));
}

/// The number stands in the middle of its slider, and between it and the button that follows.
#[test]
fn the_volume_in_percent_is_in_line_with_its_slider() {
    for theme in ["original", "gravify/Night"] {
        let mut l = Lab::new(&Setup { width: 1440, height: 900, showcase: true, ..Setup::default() }).unwrap();
        l.theme(theme).unwrap();
        on(&mut l, BuiltIn::VolumeNumber);
        l.act(Action::SetVolume(1.));
        l.wait(1000);
        let area = |name: &str| l.outcome().elements.iter().find(|e| e.name == name).unwrap().rect;
        let (number, rail, next) = (area("volume-number"), area("volume-slider"), area("pip-toggle-button"));
        let pixels = l.pixels();
        let rows = |[x, y, w, h]: [f32; 4]| {
            let at = |x: usize, y: usize| i32::from(pixels[(y * 1440 + x) * 4 + 1]);
            let ground = at(x as usize + w as usize + 2, y as usize);
            let lit = |y: &usize| (x as usize..(x + w) as usize).any(|x| (at(x, *y) - ground).abs() > 60);
            let all: Vec<usize> = (y as usize..(y + h) as usize).filter(lit).collect();
            (all[0] + all[all.len() - 1]) as f32 / 2.
        };
        let (text, line) = (rows(number), rows(rail));
        assert!((text - line).abs() <= 0.5, "{theme}: {text} {line}");
        let (before, after) = (number[0] - rail[0] - rail[2], next[0] + 8. - number[0] - number[2]);
        assert!((before - after).abs() <= 3., "{theme}: {before} {after}");
    }
}

#[test]
fn vim_keys_scroll_and_go_back_but_not_while_typing() {
    let mut l = page("/playlist/long");
    l.step(&Step::Key("j".into())).unwrap();
    l.wait(600);
    assert_eq!(l.app().scroll_top, 0., "off");
    on(&mut l, BuiltIn::VimKeys);
    l.step(&Step::Key("d".into())).unwrap();
    l.wait(800);
    let half = l.app().scroll_top;
    assert!(half > 200., "{half}");
    l.step(&Step::Key("g".into())).unwrap();
    l.wait(1600);
    assert_eq!(l.app().scroll_top, 0.);
    l.act(Action::Go(Route::Settings.into()));
    l.wait(100);
    click(&mut l, "settings-search-button");
    l.step(&Step::Key("h".into())).unwrap();
    l.wait(100);
    assert_eq!(l.app().page().route, Route::Settings, "typing in a field");
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(50);
    l.step(&Step::Key("h".into())).unwrap();
    l.wait(100);
    assert_ne!(l.app().page().route, Route::Settings);
}

#[test]
fn key_tempo_appears_only_when_turned_on() {
    let mut l = page("/");
    assert!(!has(&l, "key-tempo-button"));
    on(&mut l, BuiltIn::KeyTempo);
    assert!(has(&l, "key-tempo-button"));
    click(&mut l, "key-tempo-button");
    assert!(has(&l, "key-tempo-popup"));
    l.built_in("key-tempo", false).unwrap();
    assert!(!has(&l, "key-tempo-button") && !has(&l, "key-tempo-popup"));
}

#[test]
fn a_long_text_for_the_skip_rules_is_cut_and_the_page_rests() {
    let mut l = page("/extensions");
    on(&mut l, BuiltIn::SkipSongs);
    l.wait(100);
    for _ in 0..20 {
        if has(&l, "skip-words") {
            break;
        }
        l.step(&Step::Wheel(3.)).unwrap();
        l.wait(400);
    }
    click(&mut l, "skip-words");
    l.step(&Step::Paste("choir, ".repeat(100))).unwrap();
    l.wait(1500);
    assert_eq!(l.app().settings.built_in.skip.words.chars().count(), 500);
    assert!(!l.moving(), "the page is drawn again and again");
}

#[test]
fn what_is_heard_here_is_counted_shown_and_forgotten() {
    let mut l = page("/extensions");
    assert!(!has(&l, "open-numbers"));
    on(&mut l, BuiltIn::Numbers);
    l.wait(50);
    let report = |l: &mut Lab, id: &str| {
        let mut report = gravify_lab::fake::playing();
        let mut playing = (**report.playing.as_ref().unwrap()).clone();
        if let gravify_model::PlaylistItemContent::Track(song) = &mut playing.item {
            (song.uri, song.name) = (Uri::track(id), format!("Song {id}").into());
        }
        (report.is_playing, report.playing) = (true, Some(playing.into()));
        l.event(Event::Player(Box::new(report)));
    };
    report(&mut l, "one");
    l.wait(31_000);
    report(&mut l, "two");
    l.wait(5_000);
    report(&mut l, "one");
    l.wait(50);
    l.step(&Step::Hover(mark("extensions"))).unwrap();
    l.step(&Step::Wheel(20.)).unwrap();
    l.wait(400);
    click(&mut l, "open-numbers");
    l.wait(600);
    let numbers = l.app().numbers().unwrap();
    assert_eq!((numbers.plays, numbers.songs.len()), (1, 2), "the second only began");
    assert!((35_000..40_000).contains(&numbers.ms));
    assert!(has(&l, "numbers-Songs:0") && !has(&l, "numbers-Songs:1") && has(&l, "numbers-Artists:0"));
    let bar = l.outcome().elements.iter().find(|e| e.name == "numbers-day:13").unwrap().rect;
    assert!(bar[3] > 90., "today is the highest: {bar:?}");
    l.step(&Step::RightClick(mark("numbers-Songs:0"))).unwrap();
    l.wait(200);
    assert!(l.outcome().elements.iter().any(|e| e.name.starts_with("menu-item")));
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(300);
    l.step(&Step::Hover(mark("numbers-Songs:0"))).unwrap();
    l.step(&Step::Wheel(20.)).unwrap();
    l.wait(400);
    click(&mut l, "forget-numbers");
    assert!(l.app().numbers().is_some(), "one click only asks");
    click(&mut l, "forget-numbers");
    assert!(l.app().numbers().is_none() && l.effects().contains(&Effect::SaveNumbers { forget: true }));
}

#[test]
fn a_key_is_chosen_does_its_work_and_never_takes_one_that_everybody_has() {
    let press = |l: &mut Lab, key: &str| {
        l.step(&Step::Key(key.into())).unwrap();
        l.wait(50);
    };
    let nexts = |l: &Lab| l.effects().iter().filter(|e| **e == Effect::Player(Command::Next)).count();
    let mut l = page("/extensions");
    on(&mut l, BuiltIn::OwnKeys);
    on(&mut l, BuiltIn::VimKeys);
    click(&mut l, "extension-find");
    l.step(&Step::Type("own keys".into())).unwrap();
    l.wait(50);
    press(&mut l, "Escape");
    press(&mut l, "j");
    assert_eq!(nexts(&l), 0);
    let keys = |l: &Lab| l.app().settings.built_in.keys.clone();
    click(&mut l, "own-key:Next");
    press(&mut l, "Ctrl+S");
    assert_eq!(keys(&l).of(Order::Next), None, "that is shuffle");
    assert_eq!(l.app().player.shuffle.get(), Shuffle::Off, "and it was not meant");
    for copies in ["Ctrl+C", "Ctrl+X", "Ctrl+V", "Ctrl+A"] {
        click(&mut l, "own-key:Next");
        press(&mut l, copies);
        assert_eq!(keys(&l).of(Order::Next), None, "{copies} is for songs in a list");
    }
    click(&mut l, "own-key:Next");
    press(&mut l, "j");
    assert_eq!(keys(&l).of(Order::Next), Some("J"));
    assert!(l.effects().contains(&Effect::SaveSettings) && nexts(&l) == 0);
    l.act(Action::Go(Route::Home.into()));
    l.wait(100);
    press(&mut l, "j");
    assert_eq!((nexts(&l), l.app().scroll_top), (1, 0.), "before the keys of vim");
    press(&mut l, "Shift+J");
    assert_eq!(nexts(&l), 1);
    l.act(Action::Go(Route::Extensions.into()));
    l.wait(100);
    click(&mut l, "extension-find");
    press(&mut l, "j");
    assert_eq!(nexts(&l), 1, "a letter while typing");
    press(&mut l, "Escape");
    l.built_in("own-keys", false).unwrap();
    press(&mut l, "j");
    assert_eq!(nexts(&l), 1, "off");
}

#[test]
fn the_keys_stand_below_the_cards() {
    for width in [1100, 1440] {
        let mut l = Lab::new(&Setup { page: "/extensions".into(), width, height: 900, ..Setup::default() }).unwrap();
        on(&mut l, BuiltIn::OwnKeys);
        click(&mut l, "extension-find");
        l.step(&Step::Type("keys".into())).unwrap();
        l.wait(300);
        let right = |name: &str| {
            let rect = l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
            rect[0] + rect[2]
        };
        let mut cards = [right("built-in:own-keys"), right("built-in:vim-keys")];
        cards.sort_by(f32::total_cmp);
        let keys = [right(&format!("own-key:{:?}", Order::ALL[0])), right(&format!("own-key:{:?}", Order::ALL[6]))];
        let (cards, keys) = (cards[1] - cards[0], keys[1] - keys[0]);
        assert!(cards > 100. && (cards - keys).abs() < 1., "{width}: {cards} {keys}");
    }
}

#[test]
fn the_size_of_the_lyrics_is_chosen_below_the_cards() {
    let mut l = page("/extensions");
    click(&mut l, "extension-find");
    l.step(&Step::Type("full screen extras".into())).unwrap();
    l.wait(50);
    assert!(has(&l, "built-in:stage-extras") && !has(&l, "lyrics-size"));
    click(&mut l, "built-in:stage-extras");
    let size = |l: &Lab| l.app().settings.built_in.stage.size();
    assert_eq!(size(&l), 100);
    click(&mut l, "lyrics-size-more");
    assert_eq!(size(&l), 110);
    assert!(l.effects().contains(&Effect::SaveSettings));
    for (button, end) in [("lyrics-size-more", 150), ("lyrics-size-less", 70)] {
        for _ in 0..10 {
            click(&mut l, button);
        }
        assert_eq!(size(&l), end);
    }
    click(&mut l, "built-in:stage-extras");
    assert!(!has(&l, "lyrics-size"));
}
