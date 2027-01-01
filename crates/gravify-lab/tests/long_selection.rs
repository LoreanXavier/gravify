//! What happens to a selection whose songs are not all there: its menu waits for them, and nothing else acts late.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Change, Effect, Event, Failure, Message, Query, Route};

const ROW: &str = "tracklist-row-title#3";

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn visible(lab: &Lab, s: &str) -> bool {
    lab.find(&name(s)).is_ok()
}

fn until(lab: &mut Lab, what: &str, done: impl Fn(&Lab) -> bool) {
    for _ in 0..200 {
        if done(lab) {
            return;
        }
        lab.wait(50);
    }
    panic!("waited in vain: {what}");
}

/// From the first song to one far below. The pages between them were only passed, and no answer comes for now.
fn long() -> Lab {
    let mut lab =
        Lab::new(&Setup { page: "/playlist/large".into(), width: 1280, height: 900, ..Setup::default() }).unwrap();
    until(&mut lab, "the list", |l| visible(l, "tracklist-row-title"));
    lab.step(&Step::Click(name("tracklist-row-title"))).unwrap();
    lab.hold_answers(true);
    for _ in 0..12 {
        lab.step(&Step::Wheel(400.)).unwrap();
    }
    lab.hold_answers(false);
    until(&mut lab, "the rows below", |l| visible(l, ROW));
    lab.wait(500);
    lab.hold_answers(true);
    lab.step(&Step::ModifiedClick("shift".into(), name(ROW))).unwrap();
    assert!(missing(&lab) > 0);
    lab
}

fn missing(lab: &Lab) -> usize {
    lab.app()
        .store
        .playlists
        .view(&Uri::playlist("large"))
        .ready()
        .unwrap()
        .rows
        .absent()
        .filter(|p| p.start < 3000)
        .count()
}

fn right_click(lab: &mut Lab) {
    lab.step(&Step::RightClick(name(ROW))).unwrap();
}

fn come(lab: &mut Lab) {
    lab.hold_answers(false);
    lab.wait(4000);
}

fn removed(lab: &Lab) -> Option<usize> {
    lab.effects().iter().find_map(|e| match e {
        Effect::Change(Change::RemoveFromPlaylist { uids, .. }) => {
            let last = u64::from_str_radix(&uids[uids.len() - 1], 16).unwrap() as usize;
            assert_eq!(uids.len(), last + 1, "a part of the selection");
            Some(uids.len())
        }
        _ => None,
    })
}

/// More than one song goes only after a question.
fn sure(lab: &mut Lab) {
    assert_eq!(removed(lab), None);
    lab.wait(300);
    lab.step(&Step::Click(name("Remove"))).unwrap();
}

fn told(lab: &Lab, message: &Message) -> usize {
    lab.app().toasts.shown().iter().filter(|t| t.text == *message).count()
}

#[test]
fn the_menu_opens_by_itself_at_its_row() {
    for still in [false, true] {
        let mut lab = long();
        lab.reduce_motion(still);
        right_click(&mut lab);
        assert!(visible(&lab, "selection-loading") && !visible(&lab, "context-menu"));
        // To move the pointer is no reason to forget it.
        lab.step(&Step::Hover(Target::At(300., 850.))).unwrap();
        lab.hold_answers(false);
        until(&mut lab, "the menu", |l| visible(l, "context-menu"));
        assert!(!visible(&lab, "selection-loading"));
        let row = lab.find(&name(ROW)).unwrap().y;
        let menus = lab.outcome().elements;
        let [_, top, _, height] = menus.iter().find(|e| e.name == "context-menu").unwrap().rect;
        assert!((top - row).abs() < 40. || (top + height - row).abs() < 40., "{top}+{height}, the row is at {row}");
        lab.wait(300);
        lab.step(&Step::Click(name("menu-item: Remove from this playlist"))).unwrap();
        sure(&mut lab);
        assert!(removed(&lab).unwrap() > 3000);
    }
}

#[test]
fn anything_that_somebody_does_meanwhile_forgets_the_menu() {
    let steps = [
        Step::Key("Shift+Up".into()),
        Step::Key("Escape".into()),
        Step::Key("b".into()),
        Step::Click(Target::At(640., 20.)),
        Step::ModifiedClick("ctrl".into(), name("tracklist-row-title#4")),
        Step::Focus(false),
        Step::Wheel(1.),
        Step::Wheel(-30.),
    ];
    for step in steps {
        let mut lab = long();
        right_click(&mut lab);
        assert!(visible(&lab, "selection-loading"));
        lab.step(&step).unwrap();
        lab.wait(50);
        assert!(!visible(&lab, "selection-loading"), "{step:?}");
        come(&mut lab);
        assert!(!visible(&lab, "context-menu"), "{step:?}");
        assert_eq!(removed(&lab), None);
    }
    // A page can also change without a click, such as by a link from outside. Settings has no list of its own.
    for route in [Route::Playlist("small".into()), Route::Settings] {
        let mut lab = long();
        right_click(&mut lab);
        lab.act(Action::Go(route.into()));
        come(&mut lab);
        lab.act(Action::Travel(-1));
        lab.wait(1000);
        assert!(!visible(&lab, "context-menu") && !visible(&lab, "selection-loading"));
    }
}

#[test]
fn a_drag_of_songs_that_are_not_there_says_so_and_never_begins_late() {
    let mut lab = long();
    lab.step(&Step::Carry(name(ROW), Target::At(640., 700.))).unwrap();
    assert_eq!(told(&lab, &Message::SelectionLoading), 1);
    // They come while the button is still held.
    lab.hold_answers(false);
    until(&mut lab, "the songs", |l| missing(l) == 0);
    lab.step(&Step::Hover(Target::At(640., 600.))).unwrap();
    lab.wait(200);
    assert_eq!(lab.last_drag(), None);
    lab.step(&Step::Release).unwrap();
    lab.step(&Step::Carry(name(ROW), Target::At(640., 700.))).unwrap();
    assert!(lab.last_drag().is_some(), "the next one works");
}

#[test]
fn delete_says_that_songs_are_missing_and_never_removes_late() {
    let mut lab = long();
    lab.step(&Step::Key("Delete".into())).unwrap();
    lab.wait(50);
    assert_eq!(told(&lab, &Message::SelectionLoading), 1);
    come(&mut lab);
    assert_eq!((removed(&lab), missing(&lab)), (None, 0));
    lab.step(&Step::Key("Delete".into())).unwrap();
    sure(&mut lab);
    assert!(removed(&lab).unwrap() > 3000);
}

#[test]
fn a_menu_whose_songs_never_come_gives_up() {
    let mut lab = long();
    right_click(&mut lab);
    lab.wait(9000);
    assert!(visible(&lab, "selection-loading"));
    lab.wait(1500);
    assert!(!visible(&lab, "selection-loading"));
    assert_eq!(told(&lab, &Message::Failed(Failure::Other)), 1);
    come(&mut lab);
    assert!(!visible(&lab, "context-menu"));
}

#[test]
fn a_menu_whose_songs_are_refused_gives_up_and_the_next_click_asks_again() {
    let mut lab = long();
    right_click(&mut lab);
    let list = Uri::playlist("large");
    let first = lab.app().store.playlists.view(&list).ready().unwrap().rows.absent().next().unwrap().start;
    let refused = Event::Answer(Query::Playlist(list, first), Err(Failure::Other));
    lab.event(refused.clone());
    assert!(!visible(&lab, "selection-loading"));
    assert_eq!(told(&lab, &Message::Failed(Failure::Other)), 1);
    // An old failure does not end the next one.
    right_click(&mut lab);
    lab.wait(100);
    assert!(visible(&lab, "selection-loading"));
    lab.hold_answers(false);
    until(&mut lab, "the menu", |l| visible(l, "context-menu"));
}
