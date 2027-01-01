//! Several songs that leave a list together cannot be brought back, so gravify asks first. A single one goes at once.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Change, Dialog, Effect};

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn page(at: &str) -> Lab {
    let mut lab = Lab::new(&Setup { page: at.into(), width: 1280, height: 900, ..Setup::default() }).unwrap();
    lab.wait(600);
    lab.step(&Step::Click(name("tracklist-row-title"))).unwrap();
    lab
}

fn key(lab: &mut Lab, s: &str) {
    lab.step(&Step::Key(s.into())).unwrap();
    lab.wait(300);
}

fn click(lab: &mut Lab, s: &str) {
    lab.step(&Step::Click(name(s))).unwrap_or_else(|e| panic!("{s}: {e}"));
    lab.wait(300);
}

/// How many songs each change took away.
fn gone(lab: &Lab) -> Vec<usize> {
    let of = |e: &Effect| match e {
        Effect::Change(Change::RemoveFromPlaylist { uids, .. }) => Some(uids.len()),
        Effect::Change(Change::Save { uris, to: false, .. }) => Some(uris.len()),
        _ => None,
    };
    lab.effects().iter().filter_map(of).collect()
}

fn rows(lab: &Lab) -> usize {
    lab.app().store.playlists.view(&Uri::playlist("small")).ready().unwrap().rows.len()
}

fn selected(lab: &Lab) -> usize {
    lab.outcome().elements.iter().filter(|e| e.name == "selected-track-row").count()
}

fn says(lab: &Lab, words: &str) -> bool {
    let is = |m: &rust_glass::paint::Mark| matches!(&m.what, rust_glass::paint::Painted::Text(t) if &**t == words);
    lab.painted().iter().any(is)
}

#[test]
fn a_whole_playlist_goes_only_after_a_question() {
    for how in ["Delete", "Backspace", "ctrl+x"] {
        let mut lab = page("/playlist/small");
        let all = rows(&lab);
        key(&mut lab, "ctrl+a");
        assert_eq!(selected(&lab), all);
        key(&mut lab, how);
        let asks = matches!(
            lab.app().dialog,
            Some(
                Dialog::Confirm(Change::RemoveFromPlaylist { .. })
                    | Dialog::Cut { change: Change::RemoveFromPlaylist { .. }, .. }
            )
        );
        assert!(asks, "{how}");
        assert!(says(&lab, &format!("Remove {all} songs from this playlist?")));
        assert_eq!((gone(&lab), rows(&lab)), (vec![], all));
        // The key that is still held answers nothing.
        key(&mut lab, how);
        click(&mut lab, "Cancel");
        assert_eq!((gone(&lab), rows(&lab), selected(&lab)), (vec![], all, all), "{how}: the selection stays");
        key(&mut lab, how);
        click(&mut lab, "Remove");
        assert_eq!((gone(&lab), rows(&lab), selected(&lab)), (vec![all], 0, 0), "{how}");
    }
}

#[test]
fn one_song_goes_at_once() {
    for how in ["Delete", "ctrl+x"] {
        let mut lab = page("/playlist/small");
        let all = rows(&lab);
        key(&mut lab, how);
        assert!(lab.app().dialog.is_none());
        assert_eq!((gone(&lab), rows(&lab), selected(&lab)), (vec![1], all - 1, 0), "{how}");
    }
}

#[test]
fn the_menu_asks_too() {
    let mut lab = page("/playlist/small");
    key(&mut lab, "shift+Down");
    lab.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    lab.wait(300);
    click(&mut lab, "menu-item: Remove from this playlist");
    assert!(says(&lab, "Remove 2 songs from this playlist?"));
    assert!(gone(&lab).is_empty());
    click(&mut lab, "Remove");
    assert_eq!(gone(&lab), [2]);
}

#[test]
fn liked_songs_are_not_emptied_without_a_question() {
    let mut lab = page("/collection/tracks");
    key(&mut lab, "shift+Down");
    key(&mut lab, "Delete");
    assert!(says(&lab, "Remove 2 songs from your Liked Songs?"));
    assert!(gone(&lab).is_empty());
    click(&mut lab, "Remove");
    assert_eq!(gone(&lab), [2]);
}

fn copies(lab: &Lab) -> Vec<usize> {
    let of = |e: &Effect| if let Effect::Copy(text) = e { Some(text.lines().count()) } else { None };
    lab.effects().iter().filter_map(of).collect()
}

#[test]
fn what_was_copied_before_stays_when_songs_are_not_cut_out_after_all() {
    for (at, most) in [("/playlist/small", "playlist"), ("/collection/tracks", "liked songs")] {
        let mut lab = page(at);
        key(&mut lab, "shift+Down");
        key(&mut lab, "ctrl+x");
        click(&mut lab, "Cancel");
        assert_eq!((copies(&lab), gone(&lab)), (vec![], vec![]), "{most}");
        key(&mut lab, "ctrl+x");
        click(&mut lab, "Remove");
        assert_eq!((copies(&lab), gone(&lab)), (vec![2], vec![2]), "{most}");
    }
    // One song asks nothing, so both happen at once.
    let mut lab = page("/playlist/small");
    key(&mut lab, "ctrl+x");
    assert_eq!((copies(&lab), gone(&lab)), (vec![1], vec![1]));
}

/// Somebody else adds and removes songs meanwhile. The answer is about the songs that were chosen, wherever they are now.
#[test]
fn a_list_that_changes_behind_the_question_loses_only_the_chosen_songs() {
    let mut lab = page("/playlist/small");
    let list = Uri::playlist("small");
    let uids = |lab: &Lab| -> Vec<_> {
        let list = lab.app().store.playlists.view(&list).ready().unwrap();
        (0..list.rows.len()).map(|i| list.rows.get(i).unwrap().uid.clone()).collect()
    };
    let before = uids(&lab);
    key(&mut lab, "shift+Down");
    key(&mut lab, "Delete");
    // The first of the two goes by itself, and the last song comes to the top.
    let elsewhere = |change| gravify_state::Action::Do(change);
    lab.act(elsewhere(Change::RemoveFromPlaylist { playlist: list.clone(), uids: [before[0].clone()].into() }));
    lab.act(elsewhere(Change::MoveInPlaylist {
        playlist: list.clone(),
        uids: [before[before.len() - 1].clone()].into(),
        to: gravify_model::PlaylistPosition::Top,
    }));
    lab.wait(300);
    click(&mut lab, "Remove");
    let mut left = before[2..].to_vec();
    left.rotate_right(1);
    assert_eq!(uids(&lab), left);
    assert_eq!(selected(&lab), 0, "no other song takes the place of those in the selection");
}

/// Songs of this PC can be liked too.
#[test]
fn songs_of_this_pc_are_counted_as_songs() {
    let mut lab = page("/collection/tracks");
    let song = |n| Uri::parse(&format!("spotify:local:A:B:Song+{n}:200")).unwrap();
    let change = Change::Save { uris: [song(1), song(2), Uri::track("x")].into(), to: false };
    lab.act(gravify_ui::menus::removing(change));
    lab.wait(300);
    assert!(says(&lab, "Remove 3 songs from your Liked Songs?"));
}
