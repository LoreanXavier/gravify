//! Shuffle belongs to each list. Behavior: `docs/spec/list-shuffle.md`.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{ListShuffle, PlaylistItemContent, Uri};
use gravify_state::player::{Allowed, Context, Playing};
use gravify_state::{Change, Command, Effect, Event, Failure, Message, PlayingKind, Report, Shuffle};

fn page(path: &str) -> Lab {
    let mut lab = Lab::new(&Setup { page: path.into(), width: 1280, height: 900, ..Setup::default() }).unwrap();
    lab.wait(600);
    lab
}

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn click(lab: &mut Lab, s: &str) {
    lab.step(&Step::Click(name(s))).unwrap();
}

fn kept(list: &Uri, on: bool) -> Event {
    Event::ListShuffle(ListShuffle { list: list.clone(), on: Some(on), smart: Some(false) })
}

/// How often it was written down, and what the last one says.
fn written(lab: &Lab, list: &Uri) -> (usize, Option<Shuffle>) {
    let of = |e: &Effect| match e {
        Effect::Change(Change::ListShuffle { list: l, to }) if l == list => Some(*to),
        _ => None,
    };
    let all: Vec<_> = lab.effects().iter().filter_map(of).collect();
    (all.len(), all.last().copied())
}

fn started(lab: &Lab) -> (Uri, Option<Shuffle>) {
    let of = |e: &Effect| match e {
        Effect::Player(Command::PlayContext { uri, shuffle, .. }) => Some((uri.clone(), *shuffle)),
        Effect::Player(Command::PlayItems { context: Some(uri), shuffle, .. }) => Some((uri.clone(), *shuffle)),
        _ => None,
    };
    lab.effects().iter().rev().find_map(of).expect("nothing started")
}

fn plays(list: &Uri, shuffle: Shuffle) -> Event {
    Event::Player(Box::new(Report {
        context: Some(Context { uri: list.clone(), name: "".into() }),
        playing: Some(std::sync::Arc::new(Playing {
            item: PlaylistItemContent::Track(Box::default()),
            uid: "0".into(),
            kind: PlayingKind::Audio,
        })),
        shuffle,
        allowed: Allowed { shuffle: true, ..Default::default() },
        ..Default::default()
    }))
}

#[test]
fn the_button_of_a_page_works_while_nothing_plays() {
    for (path, list) in [
        ("/playlist/small", Uri::playlist("small")),
        ("/album/x", Uri::album("x")),
        ("/artist/x", Uri::artist("x")),
        ("/collection/tracks", Uri::liked_songs()),
    ] {
        let mut lab = page(path);
        lab.event(Event::Player(Box::default()));
        lab.wait(100);
        assert!(!lab.app().player.has_context() && !lab.app().player.allowed.shuffle);
        click(&mut lab, "shuffle-button");
        assert_eq!(written(&lab, &list), (1, Some(Shuffle::On)), "{path}");
        assert_eq!(lab.app().shuffle_of(&list), Shuffle::On, "{path}: at once");
        assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))), "{path}: the player has nothing to do");
        lab.event(Event::Changed(Change::ListShuffle { list: list.clone(), to: Shuffle::On }, Ok(None)));
        click(&mut lab, "play-button");
        assert_eq!(started(&lab), (list.clone(), Some(Shuffle::On)), "{path}");
        click(&mut lab, "shuffle-button");
        assert_eq!(written(&lab, &list), (2, Some(Shuffle::Off)), "{path}");
    }
}

#[test]
fn the_button_looks_like_the_choice_of_its_own_list() {
    let mut lab = page("/playlist/small");
    let at = lab.outcome().elements.iter().find(|e| e.name == "shuffle-button").unwrap().rect;
    let look = |lab: &mut Lab| {
        lab.step(&Step::Hover(Target::At(5., 5.))).unwrap();
        lab.wait(600);
        let px = lab.pixels();
        let [x, y, w, h] = at.map(|n| n as usize);
        (y..y + h).flat_map(|y| px[(y * 1280 + x) * 4..(y * 1280 + x + w) * 4].to_vec()).collect::<Vec<_>>()
    };
    let off = look(&mut lab);
    // Another list plays and is shuffled.
    lab.event(plays(&Uri::playlist("other"), Shuffle::On));
    assert!(look(&mut lab) == off, "that is not this list");
    lab.event(kept(&Uri::playlist("small"), true));
    assert!(look(&mut lab) != off);
}

#[test]
fn playing_from_a_page_a_row_a_card_the_search_and_the_library_follows_the_choice() {
    type Start = fn(&mut Lab);
    let whole: Start = |lab| click(lab, "play-button");
    let row: Start = |lab| lab.step(&Step::DoubleClick(name("tracklist-row-title#1"))).unwrap();
    let library: Start = |lab| click(lab, "library-play#3");
    let card: Start = |lab| {
        lab.step(&Step::Hover(name("card-title"))).unwrap();
        click(lab, "play-button");
    };
    for (path, start) in [
        ("/playlist/small", whole),
        ("/playlist/small", row),
        ("/album/x", row),
        ("/", card),
        ("/search/north/playlists", card),
        ("/", library),
    ] {
        let mut lab = page(path);
        start(&mut lab);
        let (list, shuffle) = started(&lab);
        assert_eq!(shuffle, Some(Shuffle::Off), "{path} {list}");
        lab.event(kept(&list, true));
        lab.wait(600);
        start(&mut lab);
        assert_eq!(started(&lab), (list, Some(Shuffle::On)), "{path}");
    }
}

#[test]
fn a_refused_choice_goes_back_with_a_message() {
    let mut lab = page("/playlist/small");
    let list = Uri::playlist("small");
    click(&mut lab, "shuffle-button");
    lab.event(Event::Changed(Change::ListShuffle { list: list.clone(), to: Shuffle::On }, Err(Failure::Refused)));
    assert_eq!(lab.app().shuffle_of(&list), Shuffle::Off);
    let said = lab.app().toasts.shown().last().map(|t| t.text.clone());
    assert_eq!(said, Some(Message::Failed(Failure::Refused)));
}

#[test]
fn the_bar_changes_the_list_that_plays_and_no_other() {
    let mut lab = page("/playlist/small");
    let (here, other) = (Uri::playlist("small"), Uri::playlist("other"));
    lab.event(plays(&other, Shuffle::Off));
    lab.act(gravify_state::Action::SetShuffle(Shuffle::On));
    assert!(lab.effects().contains(&Effect::Player(Command::SetShuffle(Shuffle::On))));
    assert_eq!((written(&lab, &other), written(&lab, &here)), ((1, Some(Shuffle::On)), (0, None)));
    assert_eq!(lab.app().shuffle_of(&here), Shuffle::Off);
    // And the button of a page that plays tells the player.
    lab.event(plays(&here, Shuffle::Off));
    lab.wait(100);
    click(&mut lab, "shuffle-button");
    let orders = lab.effects().iter().filter(|e| **e == Effect::Player(Command::SetShuffle(Shuffle::On))).count();
    assert_eq!((orders, written(&lab, &here)), (2, (1, Some(Shuffle::On))));
}
