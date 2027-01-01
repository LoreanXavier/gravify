//! A list that is sorted, searched or has everything selected needs all of its rows. It stays on the screen while newer
//! ones are fetched.
mod slow;

use gravify_state::music::Sort;
use gravify_state::{Action, Change, Event as News, Failure, Query};
use gravify_ui::rust_glass::input::{Event, Key};
use slow::{address, title, uid, Gone, Slow, COPY};

const STAYED: Gone = Gone { longest: 0., all: 0., times: 0 };

/// What the list plays is what the server has, by title, and it begins with the song of the row.
fn shows_what_the_server_has(list: &mut Slow) {
    // The notice of a copy may cover the row, so it plays first.
    let (songs, start) = list.play(3);
    list.key(Key::Char('c'), true);
    assert_eq!(songs[start], address(list.copied()));
    let mut expected = list.server().songs.clone();
    expected.sort_by_key(|s| title(*s));
    let expected: Vec<_> = expected.into_iter().map(address).collect();
    assert!(songs == expected, "{} songs, not {}", songs.len(), expected.len());
}

#[test]
fn a_sorted_list_never_leaves_the_screen_while_it_is_fetched_again() {
    for liked in [true, false] {
        let mut list = Slow::sorted(liked, 1000, 0.1);
        let top = list.top();
        assert!(top >= 2900.);
        assert_eq!(list.watch(65.), STAYED, "liked: {liked}");
        assert_eq!(list.top(), top, "liked: {liked}");
        // Now something did change.
        list.server().songs.remove(500);
        list.server().version += 1;
        assert_eq!(list.watch(33.), STAYED, "liked: {liked}");
        assert!((list.top() - top).abs() <= 56., "it moves by a row at most");
        shows_what_the_server_has(&mut list);
    }
}

#[test]
fn looking_at_an_unchanged_list_of_10_000_costs_a_few_questions() {
    for liked in [true, false] {
        let mut list = Slow::sorted(liked, 10_000, 0.1);
        list.watch(65.);
        let asked = &list.server().asked;
        assert!((1..=3).contains(&asked.len()), "{} questions, liked: {liked}", asked.len());
        assert!(asked.iter().all(|at| *at == 0));
    }
}

#[test]
fn a_song_that_is_liked_joins_the_sorted_list_without_fetching_all_of_it() {
    let mut list = Slow::sorted(true, 2000, 0.1);
    list.act(Action::Do(Change::Save { uris: [address(7)].into(), to: true }));
    assert_eq!(list.watch(2.), STAYED);
    assert!(list.server().asked.len() <= 2, "{:?}", list.server().asked);
    shows_what_the_server_has(&mut list);
}

/// Such an order is made again with every tempo that becomes known, also without a new row.
#[test]
fn a_list_by_tempo_or_key_stays_as_well() {
    for (liked, by) in [(false, Sort::Tempo), (true, Sort::Tempo), (false, Sort::Key), (true, Sort::Key)] {
        let mut list = Slow::open(liked, 250, 0.1);
        for some in (0..250).collect::<Vec<_>>().chunks(100) {
            list.act(Action::Want(Query::TrackAudio(some.iter().map(|s| address(*s)).collect())));
        }
        list.sort(by);
        list.watch(3.);
        list.scroll(1000.);
        let top = list.top();
        list.server().asked.clear();
        assert_eq!(list.watch(65.), STAYED, "{by:?}, liked: {liked}");
        assert_eq!(list.top(), top);
        assert!(list.server().asked.iter().all(|at| *at == 0), "{:?}", list.server().asked);
        if liked {
            list.act(Action::Do(Change::Save { uris: [address(7)].into(), to: true }));
        } else {
            list.server().songs.remove(100);
            list.server().version += 1;
        }
        // Another song becomes known meanwhile.
        list.act(Action::Want(Query::TrackAudio([address(9999)].into())));
        assert_eq!(list.watch(33.), STAYED, "{by:?}, liked: {liked}");
        let songs = list.play(3).0;
        let ranks = list.app().store.audio.ranks(by);
        let ranks: Vec<_> = songs.iter().map(|song| ranks.get(song).expect("its tempo was asked for")).collect();
        assert!(ranks.is_sorted(), "{by:?}, liked: {liked}");
        let mut expected: Vec<_> = list.server().songs.iter().map(|s| address(*s)).collect();
        let mut songs = songs;
        songs.sort();
        expected.sort();
        assert!(songs == expected);
    }
}

#[test]
fn the_rows_that_are_selected_stay_the_same_songs() {
    for (liked, sorted) in [(false, true), (true, true), (false, false)] {
        let mut list = Slow::open(liked, 1000, 0.1);
        let mut order: Vec<_> = (0..1000).collect();
        if sorted {
            list.sort(Sort::Title);
            list.watch(3.);
            order.sort_by_key(|s| title(*s));
        }
        list.scroll(700.);
        list.click("tracklist-row", 4);
        list.key(Key::Char('c'), true);
        let chosen = list.copied();
        // One that stands before it goes, wherever the row is counted.
        list.server().songs.retain(|s| *s != order[0]);
        if sorted {
            list.server().songs.retain(|s| *s != 0);
        }
        list.server().version += 1;
        assert_eq!(list.watch(33.), STAYED);
        list.key(Key::Delete, false);
        let expected = if liked { address(chosen).as_str().into() } else { uid(chosen) };
        assert_eq!(list.removed(), [expected], "liked: {liked}, sorted: {sorted}");
    }
}

#[test]
fn everything_stays_selected_while_the_list_is_fetched_again() {
    let mut list = Slow::sorted(false, 1000, 0.1);
    list.key(Key::Char('a'), true);
    list.server().songs.remove(10);
    list.server().songs.insert(700, 5000);
    list.server().version += 1;
    assert_eq!(list.watch(33.), STAYED);
    list.key(Key::Delete, false);
    let mut removed = list.removed();
    removed.sort();
    // The song that somebody else put there meanwhile is not removed with them.
    let expected: Vec<_> = (0..1000).filter(|s| *s != 10).map(uid).collect();
    assert_eq!(removed, expected);
}

#[test]
fn everything_can_be_selected_in_the_own_order_while_newer_rows_are_on_their_way() {
    let mut list = Slow::sorted(false, 1000, 0.3);
    list.sort(Sort::Custom);
    list.watch(1.);
    list.server().songs.remove(500);
    list.server().version += 1;
    // Only what is in view is fetched again.
    assert_eq!(list.watch(33.), STAYED);
    list.server().asked.clear();
    list.key(Key::Char('a'), true);
    assert_eq!(list.watch(3.), STAYED);
    assert!(!list.server().asked.is_empty());
    list.key(Key::Delete, false);
    let expected: Vec<_> = (0..1000).filter(|s| *s != 500).map(uid).collect();
    assert_eq!(list.removed(), expected);
}

/// Everything is to be selected as soon as the rows are here. Whoever does something else until then does not mean that
/// any more.
#[test]
fn what_is_selected_later_wins_over_everything_that_was_to_be_selected() {
    for refused in [false, true] {
        for then in [None, Some(Key::Escape), Some(Key::Down)] {
            let mut list = Slow::sorted(false, 1000, 0.3);
            list.sort(Sort::Custom);
            list.watch(1.);
            list.click("tracklist-row", 5);
            list.server().songs.remove(500);
            list.server().version += 1;
            list.watch(33.);
            let mut left = usize::from(refused);
            list.server().refuses = Box::new(move |at| {
                let no = at == 700 && left > 0;
                left -= usize::from(no);
                no.then_some(Failure::Other)
            });
            list.key(Key::Char('a'), true);
            // Not what was selected before either.
            list.key(Key::Delete, false);
            assert!(!list.removes(), "nothing is selected yet");
            match then {
                Some(key) => list.key(key, false),
                None => list.click("tracklist-row", 7),
            }
            assert_eq!(list.watch(70.), STAYED);
            list.key(Key::Delete, false);
            match then {
                Some(Key::Escape) => assert!(!list.removes()),
                _ => assert_eq!(list.removed().len(), 1, "refused: {refused}, {then:?}"),
            }
        }
    }
}

#[test]
fn a_page_that_never_comes_keeps_no_other_from_coming() {
    let mut list = Slow::sorted(true, 2000, 0.1);
    list.server().refuses = Box::new(|at| (at == 100).then_some(Failure::Other));
    list.server().songs.remove(1000);
    assert_eq!(list.watch(35.), STAYED);
    let asked = list.server().asked.clone();
    assert!((200..2000).step_by(100).all(|at| asked.contains(&at)), "{asked:?}");
    assert!(asked.iter().filter(|at| **at == 100).count() < 5, "{asked:?}");
}

#[test]
fn a_page_that_is_refused_leaves_the_old_rows_and_is_asked_for_again() {
    for failure in [Failure::Other, Failure::Busy(Some(3))] {
        let mut list = Slow::sorted(true, 2000, 0.1);
        let mut left = 3;
        list.server().refuses = Box::new(move |at| {
            let refused = at >= 700 && left > 0;
            left -= usize::from(refused);
            refused.then_some(failure)
        });
        list.server().songs.remove(1000);
        assert_eq!(list.watch(35.), STAYED);
        assert!(!list.sees("retry"));
        // Nobody hammers the server meanwhile.
        assert!(list.server().asked.len() < 30, "{:?}", list.server().asked);
        assert_eq!(list.watch(65.), STAYED);
        shows_what_the_server_has(&mut list);
    }
}

#[test]
fn the_connection_drops_in_the_middle_and_comes_back() {
    let mut list = Slow::sorted(true, 2000, 0.3);
    list.server().songs.remove(1000);
    assert_eq!(list.watch(30.5), STAYED);
    list.server().away = true;
    list.tell(News::Online(false));
    assert_eq!(list.watch(40.), STAYED);
    list.server().away = false;
    list.tell(News::Online(true));
    assert_eq!(list.watch(35.), STAYED);
    shows_what_the_server_has(&mut list);
}

#[test]
fn a_song_is_removed_while_the_list_is_fetched_again() {
    for obeys in [true, false] {
        let mut list = Slow::sorted(false, 2000, 0.3);
        list.server().obeys = obeys;
        // Somebody else takes one, and the first pages without it are here.
        list.server().songs.remove(1000);
        list.server().version += 1;
        assert_eq!(list.watch(30.), STAYED);
        list.click("tracklist-row", 3);
        list.key(Key::Delete, false);
        let gone = list.removed();
        let seen = list.play(0).0;
        let shown = |songs: &[gravify_model::Uri]| (0..2000).any(|s| uid(s) == gone[0] && songs.contains(&address(s)));
        assert!(!shown(&seen), "it goes at once");
        for _ in 0..12 {
            assert_eq!(list.watch(0.5), STAYED);
            let seen = list.play(0).0;
            assert!(!obeys || !shown(&seen), "it does not come back");
        }
        assert_eq!(list.watch(4.), STAYED);
        shows_what_the_server_has(&mut list);
    }
}

/// The focus goes along with a song that is moved, so that the arrow keys go on from there. The white ring around it is
/// for people who use the keys.
#[test]
fn a_song_that_was_dragged_has_no_ring_at_its_new_place() {
    let mut list = Slow::open(false, 40, 0.1);
    let to = list.place("tracklist-row", 3);
    list.press("tracklist-row", 1, &[Event::PointerDown]);
    for y in [10., 40., 120., to.max.y - list.place("tracklist-row", 1).center().y - 4.] {
        let at = list.place("tracklist-row", 1).center();
        list.frame(&[Event::PointerMoved(gravify_ui::rust_glass::prelude::vec2(at.x, at.y + y))]);
    }
    list.frame(&[Event::PointerUp]);
    let moved = |e: &gravify_state::Effect| matches!(e, gravify_state::Effect::Change(Change::MoveInPlaylist { uids, .. }) if *uids[0] == *uid(1));
    assert!(list.done().iter().any(moved));
    // The server does the same.
    let song = list.server().songs.remove(1);
    list.server().songs.insert(3, song);
    list.server().version += 1;
    list.watch(1.);
    let rows = list.place("tracklist-row", 3);
    assert_eq!(list.place("focused-track-row", 0), rows, "the focus went along");
    assert!(!list.sees("track-focus-ring"));
    list.key(Key::Down, false);
    list.watch(0.2);
    assert!(list.sees("track-focus-ring"), "the keys show where they are");
}

#[test]
fn a_move_that_is_refused_is_taken_back() {
    use gravify_model::PlaylistPosition::AfterUid;
    let mut list = Slow::sorted(false, 1000, 0.1);
    list.server().obeys = false;
    let playlist = list.server().list.clone();
    list.act(Action::Do(Change::MoveInPlaylist {
        playlist: playlist.clone(),
        uids: [uid(300)].into(),
        to: AfterUid(uid(600)),
    }));
    // An answer from before the refusal comes in between.
    list.act(Action::Reload);
    assert_eq!(list.watch(70.), STAYED);
    let rows = &list.app().store.playlists.view(&playlist).ready().unwrap().rows;
    assert!(rows.loaded().all(|(i, row)| row.uid == uid(i)));
}

#[test]
fn the_search_changes_while_the_list_is_fetched_again() {
    let mut list = Slow::sorted(true, 2000, 0.3);
    list.server().songs.remove(1000);
    list.watch(30.);
    list.scroll(-1.);
    list.key(Key::Char('f'), true);
    list.watch(0.5);
    for text in ["1", "2"] {
        list.frame(&[Event::Text(text.into())]);
        // As before, the new result takes a frame.
        let gone = list.watch(1.);
        assert!(gone.longest <= 2.1 * slow::STEP, "{gone:?}");
    }
    list.watch(5.);
    let mut found: Vec<_> = list.server().songs.clone();
    found.retain(|s| title(*s).contains("12"));
    found.sort_by_key(|s| title(*s));
    let songs = list.play(0).0;
    assert!(!songs.is_empty() && songs.len() < 1000);
    assert!(found.iter().all(|s| songs.contains(&address(*s))));
}

#[test]
fn a_list_that_takes_longer_than_half_a_minute_is_there_in_the_end() {
    let mut list = Slow::open(true, 6000, 3.);
    list.sort(Sort::Title);
    list.watch(75.);
    assert!(list.sees("track-rows"), "it begins again and again: {} questions", list.server().asked.len());
    shows_what_the_server_has(&mut list);
}

#[test]
fn nothing_of_a_list_stays_after_signing_out() {
    let mut list = Slow::sorted(true, 1000, 0.3);
    list.server().songs.remove(500);
    list.watch(30.);
    list.tell(News::SignedOut);
    let gone = list.watch(3.);
    assert_eq!(gone.times, 1);
    assert!(gone.all > 2.9);
}

/// Whoever types into the search field after Ctrl+A does not mean what the search finds, or the list after the search.
#[test]
fn a_search_calls_off_everything_that_was_to_be_selected() {
    for cleared in [false, true] {
        let mut list = Slow::sorted(false, 1000, 0.3);
        list.sort(Sort::Custom);
        list.watch(1.);
        list.jump(0.);
        list.server().songs.remove(500);
        list.server().version += 1;
        list.watch(33.);
        list.key(Key::Char('a'), true);
        list.key(Key::Char('f'), true);
        list.frame(&[Event::Text("1".into())]);
        if cleared {
            list.key(Key::Escape, false);
        }
        list.watch(10.);
        if !cleared {
            // The list has the keys again, and the text stays.
            list.press("action-bar", 0, &[]);
            list.tell(News::Online(true));
            list.key(Key::Tab, false);
            list.key(Key::Tab, false);
        }
        list.key(Key::Delete, false);
        assert!(!list.removes(), "cleared: {cleared}");
    }
}

/// Between two rows that somebody has clicked are some that nobody has seen. In another version of the list their places
/// belong to other songs.
#[test]
fn rows_that_were_never_here_are_not_taken_from_an_older_list() {
    for (gone, kept) in [(vec![2, 3], false), (vec![], true)] {
        let mut list = Slow::open(false, 1000, 0.3);
        list.watch(1.);
        let first = list.top();
        list.click("tracklist-row", 4);
        list.key(Key::Char('c'), true);
        let from = list.copied();
        list.jump(first + 700. * 56.);
        list.watch(1.);
        // Now no page comes for a while, and the rows between stay unknown.
        list.server().refuses = Box::new(|at| (![0, 600, 700].contains(&at)).then_some(Failure::Other));
        list.shift_click("tracklist-row", 4);
        list.server().songs.retain(|s| !gone.contains(s));
        list.server().version += usize::from(!kept);
        list.watch(33.);
        list.server().refuses = Box::new(|_| None);
        list.act(Action::TryAgain);
        list.watch(40.);
        list.key(Key::Delete, false);
        if kept {
            let removed = list.removed();
            assert!(removed.len() > 600);
            assert_eq!(removed[0], uid(from));
        } else {
            assert!(!list.removes(), "{} songs, chosen by their places", list.removed().len());
        }
    }
}

#[test]
fn of_the_same_song_twice_only_the_selected_row_goes() {
    let mut list = Slow::open(false, 400, 0.1);
    list.scroll(200.);
    list.server().songs[6] = 3 + COPY;
    list.server().songs[250] = 3 + 2 * COPY;
    list.server().version += 1;
    list.watch(33.);
    let row = (0..8).find(|n| {
        list.click("tracklist-row", *n);
        list.key(Key::Char('c'), true);
        list.copied() == 3 && list.place("tracklist-row", *n).min.y > list.place("track-rows", 0).min.y + 5. * 56.
    });
    assert!(row.is_some());
    // One more of it comes in above, and the first one goes.
    list.server().songs.insert(1, 3 + 3 * COPY);
    list.server().songs.retain(|s| *s != 3);
    list.server().songs.remove(0);
    list.server().version += 1;
    list.watch(33.);
    list.key(Key::Delete, false);
    assert_eq!(list.removed(), [uid(3 + COPY)]);
}

/// Everything that is to be selected waits for a page. Minutes later nobody expects it any more.
#[test]
fn everything_is_not_selected_long_after_somebody_asked_for_it() {
    let mut list = Slow::sorted(false, 1000, 0.3);
    list.sort(Sort::Custom);
    list.watch(1.);
    list.server().songs.remove(500);
    list.server().version += 1;
    list.watch(33.);
    list.server().refuses = Box::new(|at| (at == 700).then_some(Failure::Other));
    list.key(Key::Char('a'), true);
    list.watch(65.);
    list.server().refuses = Box::new(|_| None);
    list.watch(65.);
    list.key(Key::Delete, false);
    assert!(!list.removes());
}

/// Two in a row, the second while the rows after the first are on their way.
#[test]
fn songs_that_are_removed_one_after_the_other_go_at_once_and_are_counted() {
    for sorted in [false, true] {
        let mut list = Slow::sorted(false, 1000, 0.5);
        if !sorted {
            list.sort(Sort::Custom);
            list.watch(1.);
        }
        let playlist = list.server().list.clone();
        for left in [999, 998] {
            list.click("tracklist-row", 3);
            list.key(Key::Delete, false);
            let gone = list.removed();
            list.frame(&[]);
            let shown = &list.app().store.playlists.view(&playlist).ready().unwrap();
            assert_eq!(shown.info.total_count, left, "sorted: {sorted}");
            assert!(shown.rows.loaded().all(|(_, row)| row.uid != gone[0]), "it is still there, sorted: {sorted}");
            // The answer to the change, but not yet the newer rows.
            list.watch(0.6);
        }
        list.watch(5.);
        assert_eq!(list.app().store.playlists.view(&playlist).ready().unwrap().rows.loaded().count(), 998);
    }
}

/// A song that was saved with an old date, as programs do that move a library, does not show at the top.
#[test]
fn news_from_another_device_are_believed_although_the_first_page_is_the_same() {
    for liked in [true, false] {
        let mut list = Slow::sorted(liked, 1000, 0.1);
        list.watch(20.);
        list.server().songs[700] = 5000;
        list.tell(if liked {
            News::LibraryChanged
        } else {
            News::PlaylistChanged(gravify_model::Uri::playlist("long"))
        });
        assert_eq!(list.watch(3.), STAYED);
        shows_what_the_server_has(&mut list);
    }
}

/// What is done here comes back as news.
#[test]
fn the_echo_of_an_own_change_costs_one_question() {
    let mut list = Slow::sorted(true, 2000, 0.1);
    list.act(Action::Do(Change::Save { uris: [address(7)].into(), to: true }));
    list.watch(1.);
    list.tell(News::LibraryChanged);
    list.watch(0.5);
    list.tell(News::LibraryChanged);
    list.watch(2.);
    assert!(list.server().asked.len() <= 4, "{:?}", list.server().asked);
    shows_what_the_server_has(&mut list);
}

/// Also in the own order: somebody adds songs at the top, and the row under the pointer is the same one.
#[test]
fn the_own_order_stays_where_it_is_when_songs_come_or_go_above() {
    for (liked, new) in [(true, 2), (false, 2), (false, 0)] {
        let mut list = Slow::sorted(liked, 1000, 0.3);
        list.sort(Sort::Custom);
        list.watch(1.);
        list.jump(300. * 56.);
        list.watch(2.);
        let seen = |list: &mut Slow| {
            list.click("tracklist-row", 4);
            list.key(Key::Char('c'), true);
            (list.copied(), list.place("tracklist-row", 4).min.y.round())
        };
        let before = seen(&mut list);
        if new > 0 {
            list.server().songs.splice(0..0, [2_000_001, 2_000_000]);
        } else {
            list.server().songs.drain(0..3);
        }
        list.server().version += 1;
        for _ in 0..70 {
            list.watch(0.5);
            assert_eq!(seen(&mut list), before, "liked: {liked}, new: {new}");
        }
    }
}

/// The server refuses it while newer rows are on their way.
#[test]
fn songs_whose_removal_is_refused_come_back() {
    for sorted in [false, true] {
        let mut list = Slow::sorted(false, 1000, 0.5);
        if !sorted {
            list.sort(Sort::Custom);
            list.watch(1.);
        }
        list.server().obeys = false;
        list.server().songs.remove(900);
        list.server().version += 1;
        list.watch(30.);
        list.click("tracklist-row", 3);
        list.key(Key::Delete, false);
        assert_eq!(list.removed().len(), 1);
        // Nothing of it counts as the newest version: all pages are fetched, also the one in which only a place changed.
        assert_eq!(list.watch(40.), STAYED);
        if !sorted {
            list.sort(Sort::Title);
            list.watch(3.);
        }
        let playlist = list.server().list.clone();
        assert_eq!(list.app().store.playlists.view(&playlist).ready().unwrap().info.total_count, 999);
        shows_what_the_server_has(&mut list);
    }
}

/// Somebody moves a row that is in view. The others stay, and the page does not follow it.
#[test]
fn the_page_does_not_follow_a_row_that_is_moved() {
    use gravify_model::PlaylistPosition::Top;
    let mut list = Slow::sorted(false, 1000, 0.1);
    list.sort(Sort::Custom);
    list.watch(1.);
    list.jump(300. * 56.);
    list.watch(1.);
    let top = list.top();
    let song = |list: &mut Slow, nth| {
        list.click("tracklist-row", nth);
        list.key(Key::Char('c'), true);
        list.copied()
    };
    let fifth = song(&mut list, 5);
    // The first ones in view, some of them behind the header.
    let moved = (fifth - 6..fifth - 2).map(uid).collect();
    let playlist = list.server().list.clone();
    list.server().obeys = false;
    list.act(Action::Do(Change::MoveInPlaylist { playlist, uids: moved, to: Top }));
    list.frame(&[]);
    assert!((list.top() - top).abs() <= 4. * 56., "{} -> {}", top, list.top());
    assert_eq!(song(&mut list, 5), fifth);
}

/// The answer comes while the button is down.
#[test]
fn a_press_that_began_on_another_row_selects_nothing() {
    use gravify_ui::rust_glass::input::Event::{PointerDown, PointerUp};
    for far in [0., 300. * 56.] {
        let mut list = Slow::sorted(true, 1000, 0.1);
        list.sort(Sort::Custom);
        list.watch(1.);
        list.jump(far + 300.);
        list.watch(26.);
        let mut next = 2_000_000;
        list.server().songs.insert(0, next);
        let mut met = false;
        while !met {
            // One press after the other, until the answer comes in the middle of one.
            let rows = list.app().store.liked.view(&()).ready().unwrap().rows.version();
            list.press("tracklist-row", 2, &[PointerDown]);
            let pressed = list.app().store.liked.view(&()).ready().unwrap().rows.version();
            list.frame(&[]);
            let now = list.app().store.liked.view(&()).ready().unwrap().rows.version();
            list.frame(&[PointerUp]);
            met = rows == pressed && pressed != now;
            if met {
                list.key(Key::Delete, false);
                assert!(!list.removes(), "{far}");
            }
            list.key(Key::Escape, false);
            let after = list.app().store.liked.view(&()).ready().unwrap().rows.version();
            if !met && rows != after {
                // It came at another moment. The next one may meet a press.
                next += 1;
                list.server().songs.insert(0, next);
                list.watch(26.1);
            }
        }
    }
}
