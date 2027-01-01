//! A playlist with songs from the PC of its owner: the file of the first one is here, that of the second one is not.

use gravify_lab::{fake, Lab, Setup, Step::*, Target};
use gravify_model::{PlaylistItemContent, Uri, UriKind};
use gravify_state::player::Playing;
use gravify_state::{
    Action, Answer, Change, Command, Dialog, Effect, Event, Message, PlayingKind, Query, Route, StartAt,
};
use std::sync::Arc;

fn playlist() -> Lab {
    let mut lab = Lab::new(&Setup { page: "/playlist/local-songs".into(), ..Default::default() }).unwrap();
    lab.wait(600);
    lab
}

fn seen(lab: &Lab, name: &str) -> bool {
    lab.outcome().elements.iter().any(|e| e.name == name)
}

/// Marks of a kind, from the top to the bottom.
fn places(lab: &Lab, name: &str) -> Vec<Target> {
    let all = lab.outcome().elements;
    let rect = |r: [f32; 4]| Target::At(r[0] + r[2] / 2., r[1] + r[3] / 2.);
    all.iter().filter(|e| e.name == name).map(|e| rect(e.rect)).collect()
}

fn row(lab: &Lab, n: usize) -> Target {
    places(lab, "tracklist-row").swap_remove(n)
}

/// Where the player was told to start.
fn started(lab: &Lab) -> Vec<StartAt> {
    let start = |e: &Effect| match e {
        Effect::Player(Command::PlayContext { uri, start: Some(start), .. }) if uri.id() == "local-songs" => {
            Some(start.clone())
        }
        _ => None,
    };
    lab.effects().iter().filter_map(start).collect()
}

#[test]
fn the_song_that_is_here_plays_and_the_other_one_says_why_not() {
    let mut lab = playlist();
    let second = row(&lab, 1);
    lab.step(&Hover(second.clone())).unwrap();
    lab.wait(300);
    assert!(!seen(&lab, "row-play-button"));
    let first = row(&lab, 0);
    lab.step(&Hover(first.clone())).unwrap();
    lab.wait(300);
    assert!(seen(&lab, "row-play-button"));
    lab.step(&DoubleClick(first)).unwrap();
    assert_eq!(started(&lab), [StartAt::Uid(format!("{:016x}", 0).into())]);
    lab.step(&DoubleClick(second)).unwrap();
    lab.wait(300);
    assert_eq!(started(&lab).len(), 1);
    assert_eq!(lab.app().toasts.shown().last().map(|t| &t.text), Some(&Message::UnableToPlay));
}

#[test]
fn artist_and_album_are_shown_but_lead_nowhere() {
    let mut lab = playlist();
    for album in &places(&lab, "tracklist-row-album")[..2] {
        lab.step(&Click(album.clone())).unwrap();
        lab.wait(300);
        assert!(matches!(lab.app().page().route, Route::Playlist(_)), "{:?}", lab.app().page().route);
    }
    let album = places(&lab, "tracklist-row-album")[2].clone();
    lab.step(&Click(album)).unwrap();
    assert!(matches!(lab.app().page().route, Route::Album(_)), "the album of a song of the service does");
}

/// The folder is taken away and comes back while the list is on screen.
#[test]
fn rows_change_in_place_when_the_files_do() {
    let mut lab = playlist();
    let playable = |lab: &Lab| {
        let list = lab.app().store.playlists.view(&Uri::playlist("local-songs")).ready().unwrap();
        list.rows.loaded().map(|(_, row)| row.content.as_track().unwrap().playable).collect::<Vec<_>>()
    };
    let before =
        lab.outcome().elements.iter().filter(|e| e.name == "tracklist-row").map(|e| e.rect).collect::<Vec<_>>();
    assert_eq!(playable(&lab), [true, false, true, true]);
    lab.event(Event::LocalFiles(Arc::default()));
    lab.wait(100);
    assert_eq!(playable(&lab), [false, false, true, true]);
    lab.event(Event::LocalFiles(Arc::new(fake::local_files())));
    lab.wait(100);
    assert_eq!(playable(&lab), [true, false, true, true]);
    let after = lab.outcome().elements.iter().filter(|e| e.name == "tracklist-row").map(|e| e.rect).collect::<Vec<_>>();
    assert_eq!(before, after);
}

#[test]
fn the_buttons_of_the_list_play_and_shuffle_it() {
    let mut lab = playlist();
    lab.step(&Click(Target::Name("play-button".into()))).unwrap();
    let whole = |e: &Effect| matches!(e, Effect::Player(Command::PlayContext { uri, .. }) if uri.id() == "local-songs");
    assert!(lab.effects().iter().any(whole), "{:?}", lab.effects());
    lab.step(&Click(Target::Name("shuffle-button".into()))).unwrap();
    let chosen =
        |e: &Effect| matches!(e, Effect::Change(Change::ListShuffle { list, .. }) if list.id() == "local-songs");
    assert!(lab.effects().iter().any(chosen), "{:?}", lab.effects());
}

/// By the names of the address, whether the file is here or not.
#[test]
fn a_list_with_local_songs_is_put_in_order() {
    let mut lab = playlist();
    lab.step(&Click(Target::Name("columnheader#1".into()))).unwrap();
    lab.wait(600);
    let list = lab.app().store.playlists.view(&Uri::playlist("local-songs")).ready().unwrap();
    let mut names: Vec<_> = list.rows.loaded().map(|(_, row)| row.content.as_track().unwrap().name.clone()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    let at = |name: &str| names.iter().position(|n| &**n == name).unwrap();
    let (here, gone) = (at("Tide Table"), at("Low Bridge"));
    // The one that is here plays from its new place, the other one still does not.
    let (here, gone) = (row(&lab, here), row(&lab, gone));
    lab.step(&DoubleClick(gone)).unwrap();
    lab.wait(400);
    let plays = |e: &&Effect| matches!(e, Effect::Player(Command::PlayContext { .. } | Command::PlayItems { .. }));
    assert_eq!(lab.effects().iter().filter(plays).count(), 0);
    lab.step(&DoubleClick(here)).unwrap();
    assert_eq!(lab.effects().iter().filter(plays).count(), 1, "{:?}", lab.effects());
}

/// By the menu and by dragging, with the address as it is.
#[test]
fn a_local_song_is_added_to_a_playlist() {
    let added = |lab: &Lab| {
        let items = |e: &Effect| match e {
            Effect::Change(Change::AddToPlaylist { items, .. }) => Some(items.iter().map(Uri::to_string).collect()),
            _ => None,
        };
        lab.effects().iter().filter_map(items).collect::<Vec<Vec<String>>>()
    };
    let mut lab = playlist();
    let first = row(&lab, 0);
    lab.step(&RightClick(first.clone())).unwrap();
    lab.step(&Hover(Target::Name("menu-item: Add to playlist".into()))).unwrap();
    lab.wait(100);
    for _ in 0..18 {
        lab.step(&Key("Down".into())).unwrap();
    }
    lab.step(&Key("Enter".into())).unwrap();
    lab.wait(300);
    assert_eq!(added(&lab), [[fake::LOCAL_SONGS[0]]]);
    lab.step(&Drag(first, Target::Name("library-item#1".into()))).unwrap();
    assert_eq!(added(&lab).len(), 2, "{:?}", lab.effects());
    assert_eq!(added(&lab)[1], [fake::LOCAL_SONGS[0]]);
}

fn local(n: usize) -> Uri {
    Uri::parse(fake::LOCAL_SONGS[n]).unwrap()
}

/// The file of this PC plays.
fn play(lab: &mut Lab) {
    let mut report = fake::playing();
    let track = gravify_model::Track { playable: true, ..gravify_model::local::described(local(0), "") };
    report.playing = Some(Arc::new(Playing {
        uid: "local".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Track(Box::new(track)),
    }));
    lab.event(Event::Player(Box::new(report)));
    lab.wait(300);
}

fn know(lab: &mut Lab, uri: &Uri, saved: bool) {
    // Whatever the invented account says, the last answer counts.
    let change = Change::Save { uris: [uri.clone()].into(), to: saved };
    lab.act(Action::Do(change.clone()));
    lab.event(Event::Changed(change, Ok(None)));
    lab.wait(12_000);
    assert_eq!(lab.app().store.is_curated(uri), saved);
}

fn saves(lab: &Lab) -> Vec<(Vec<Uri>, bool)> {
    let save = |e: &Effect| match e {
        Effect::Change(Change::Save { uris, to }) => Some((uris.to_vec(), *to)),
        _ => None,
    };
    lab.effects().iter().filter_map(save).collect()
}

/// In the player, the panel beside it, the big player, the miniplayer and a row of a list.
#[test]
fn the_round_button_works_for_a_local_song_everywhere() {
    let setup = |page: &str| Setup { page: page.into(), ..Default::default() };
    let panel = Setup { right: Some(gravify_state::RightPanel::NowPlaying), ..setup("/") };
    let mini = Setup { width: 400, height: 400, ..setup("/miniplayer") };
    let places = [
        (setup("/"), "player-add-button", false),
        (panel, "npv-save", false),
        (setup("/"), "player-add-button", true),
        (mini, "add-button", false),
        (setup("/playlist/local-songs"), "tracklist-add-button", false),
    ];
    for (setup, button, cinema) in places {
        let at = format!("{} {button} {cinema}", setup.page);
        let mut lab = Lab::new(&setup).unwrap();
        lab.wait(600);
        play(&mut lab);
        if cinema {
            lab.cinema();
            lab.wait(1500);
        }
        know(&mut lab, &local(0), false);
        let press = |lab: &mut Lab| {
            if button.starts_with("tracklist") {
                let row = row(lab, 0);
                lab.step(&Hover(row)).unwrap();
            } else {
                // Some of these only show themselves under the pointer.
                lab.step(&Hover(Target::At(200., 200.))).unwrap();
            }
            lab.wait(200);
            lab.step(&Click(Target::Name(button.into()))).unwrap_or_else(|e| panic!("{at}: {e}"));
        };
        let before = saves(&lab).len();
        press(&mut lab);
        assert_eq!(saves(&lab)[before..], [(vec![local(0)], true)], "{at}");
        lab.event(Event::Changed(Change::Save { uris: [local(0)].into(), to: true }, Ok(None)));
        lab.wait(12_000);
        press(&mut lab);
        assert_eq!(saves(&lab).len(), before + 1, "{at}");
        assert_eq!(lab.app().dialog, Some(Dialog::Curate(local(0))), "{at}");
    }
}

/// Also one whose file is somewhere else, and together with songs of the service.
#[test]
fn the_menu_and_dragging_save_and_remove_local_songs() {
    let mut lab = playlist();
    let menu = |lab: &mut Lab, row: Target, entry: &str| {
        lab.step(&RightClick(row)).unwrap();
        lab.wait(200);
        lab.step(&Click(Target::Name(format!("menu-item: {entry}")))).unwrap_or_else(|e| {
            let all = lab.outcome().elements.into_iter().map(|e| e.name).filter(|n| n.starts_with("menu-item"));
            panic!("{entry}: {e}, but {:?}", all.collect::<Vec<_>>())
        });
        lab.wait(200);
    };
    let (first, second, third) = (row(&lab, 0), row(&lab, 1), row(&lab, 2));
    know(&mut lab, &local(1), false);
    let before = saves(&lab).len();
    menu(&mut lab, second.clone(), "Add to Liked Songs");
    menu(&mut lab, second.clone(), "Remove from Liked Songs");
    assert_eq!(saves(&lab)[before..], [(vec![local(1)], true), (vec![local(1)], false)]);
    lab.step(&Drag(first.clone(), Target::Name("library-item#0".into()))).unwrap();
    assert_eq!(saves(&lab).last().unwrap(), &(vec![local(0)], true), "dropped on Liked Songs");

    know(&mut lab, &local(1), false);
    // Between the title and the album, which would open.
    let beside = |target: &Target| {
        let Target::At(x, y) = target else { unreachable!() };
        Target::At(x - 60., *y)
    };
    lab.step(&Click(beside(&first))).unwrap();
    lab.step(&ModifiedClick("ctrl".into(), beside(&second))).unwrap();
    lab.step(&ModifiedClick("ctrl".into(), beside(&third))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Playlist(_)));
    menu(&mut lab, beside(&third), "Save to your Liked Songs");
    let (uris, to) = saves(&lab).pop().unwrap();
    let kinds: Vec<_> = uris.iter().map(Uri::kind).collect();
    assert_eq!((kinds, to), (vec![UriKind::Local, UriKind::Local, UriKind::Track], true));
    lab.step(&RightClick(beside(&third))).unwrap();
    lab.wait(200);
    assert!(seen(&lab, "menu-item: Add to playlist"));
}

/// As the runtime gives the page: the local songs at their places.
#[test]
fn liked_songs_show_local_songs_and_play_them() {
    let mut lab = Lab::new(&Setup { page: "/collection/tracks".into(), ..Default::default() }).unwrap();
    lab.wait(600);
    let mut items: Vec<_> = (0..3).map(|n| fake::track(Uri::track(&format!("liked{n}")), n)).collect();
    let song = gravify_model::local::described(local(0), "");
    items.insert(1, gravify_model::Track { added_at: Some("2026-12-30T10:00:00Z".into()), ..song });
    lab.hold_answers(true);
    lab.event(Event::LibraryChanged);
    lab.wait(5_000);
    let page = gravify_model::Page { total: Some(items.len() as u64), limit: 100, items, ..Default::default() };
    lab.event(Event::Answer(Query::LikedSongs(0), Ok(Answer::Tracks(page))));
    // Nothing is looked for while the answers are held.
    lab.event(Event::LocalFiles(Arc::new(fake::local_files())));
    lab.wait(600);
    let rows = &lab.app().store.liked.view(&()).ready().unwrap().rows;
    assert_eq!((rows.len(), rows.get(1).unwrap().uri.clone()), (4, local(0)));
    assert_eq!(lab.app().store.liked_songs(), Some(4));
    assert!(rows.get(1).unwrap().playable, "its file is here");
    lab.step(&DoubleClick(row(&lab, 1))).unwrap();
    lab.hold_answers(false);
    lab.wait(100);
    let start = |e: &Effect| match e {
        Effect::Player(Command::PlayContext { uri, start, .. }) if uri.is_liked_songs() => start.clone(),
        _ => None,
    };
    assert_eq!(lab.effects().iter().filter_map(start).collect::<Vec<_>>(), [StartAt::Item(local(0))]);
}
