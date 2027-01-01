use crate::{
    jam::{Intent, Notice},
    Action, App, Effect, Event, Failure, Message,
};
use gravify_model::jam::*;
use std::sync::Arc;
fn app() -> App {
    let mut a = App::new(1100, &Default::default());
    a.handle(Event::SignedIn, 0.);
    a.jam.tier = Tier::Premium;
    a.jam.device = "desktop".into();
    a
}
fn session(time: u64, count: usize) -> Arc<Session> {
    Arc::new(Session {
        id: "room".into(),
        timestamp: time,
        active: true,
        owner: "m0".into(),
        host: true,
        token: Token::new("roomtoken"),
        members: (0..count)
            .map(|i| Member {
                id: format!("m{i}").into(),
                name: format!("Member {i}").into(),
                current: i == 0,
                ..Default::default()
            })
            .collect(),
        capabilities: Capabilities { invite: true, remove: true, manage: true },
        ..Default::default()
    })
}
fn request(out: &[Effect]) -> u64 {
    out.iter().find_map(|e| if let Effect::Jam(n, _) = e { Some(*n) } else { None }).unwrap()
}
#[test]
fn stale_status_and_out_of_order_deletion_never_remove_a_newer_session() {
    let mut a = app();
    let id = request(&a.handle(Event::Social(Push::Connected("desktop".into())), 0.));
    a.handle(Event::Social(Push::Session(session(10, 2))), 1.);
    a.handle(Event::Jam(id, Ok(Reply::Status(None, Default::default()))), 2.);
    let end =
        |timestamp| Event::Social(Push::Ended { session: "room".into(), timestamp, reason: "SESSION_DELETED".into() });
    a.handle(end(9), 3.);
    assert_eq!(a.jam.role(), Role::Host);
    a.handle(end(11), 4.);
    a.handle(Event::Social(Push::Session(session(10, 2))), 5.);
    assert_eq!(a.jam.role(), Role::None);
}
#[test]
fn missing_capabilities_refreshes_once_and_completes_the_original_start() {
    let mut a = app();
    let start = Action::Jam(Intent::Start(None));
    let id = request(&a.act(start.clone(), 1.));
    assert!(a.act(start, 1.).is_empty());
    let reads = a.handle(Event::Jam(id, Ok(Reply::Refresh)), 2.);
    assert!(matches!(reads.as_slice(), [Effect::Jam(_, Request::Status(_))]));
    let out = a.handle(Event::Jam(request(&reads), Ok(Reply::Status(Some(session(10, 1)), Default::default()))), 3.);
    assert!(out.iter().any(|e| matches!(e, Effect::Copy(_))));
    assert!(!a.jam.busy());
}
#[test]
fn a_jam_begins_with_the_shuffle_of_its_list() {
    use crate::{Answer, Command, Query, Shuffle};
    let mut a = app();
    let list = gravify_model::Uri::playlist("p");
    let on = gravify_model::ListShuffle { list: list.clone(), on: Some(true), smart: None };
    a.handle(Event::Answer(Query::ListShuffles, Ok(Answer::ListShuffles(vec![on]))), 0.);
    let play = |shuffle| Command::PlayContext { uri: list.clone(), start: None, shuffle };
    let id = request(&a.act(Action::Jam(Intent::Start(Some(Box::new(play(None))))), 1.));
    let out = a.handle(Event::Jam(id, Ok(Reply::Session(session(10, 1)))), 2.);
    assert!(out.contains(&Effect::Player(play(Some(Shuffle::On)))), "{out:?}");
}
#[test]
fn broadcast_rollback_respects_new_server_state() {
    let mut a = app();
    let event = |timestamp, on| {
        Event::Social(Push::Broadcast(Broadcast {
            device: "desktop".into(),
            timestamp,
            enabled: Some(on),
            ..Default::default()
        }))
    };
    a.handle(event(10, false), 0.);
    let toggle = Action::Jam(Intent::Broadcast(true));
    let id = request(&a.act(toggle.clone(), 1.));
    assert_eq!(a.jam.broadcast.enabled, Some(true));
    a.handle(
        Event::Social(Push::Broadcast(Broadcast {
            timestamp: 11,
            nearby: [Nearby {
                name: "Kitchen".into(),
                device: "k".into(),
                token: Token::new("k").unwrap(),
                speaker: true,
            }]
            .into(),
            ..Default::default()
        })),
        1.5,
    );
    assert_eq!(a.jam.broadcast.enabled, Some(true));
    a.handle(Event::Jam(id, Err(Failure::Offline)), 2.);
    assert_eq!(a.jam.broadcast.nearby.len(), 1);
    assert_eq!(a.jam.broadcast.enabled, Some(false));
    let id = request(&a.act(toggle, 3.));
    a.handle(event(11, true), 3.);
    a.handle(event(9, false), 3.);
    a.handle(Event::Jam(id, Err(Failure::Offline)), 4.);
    assert_eq!(a.jam.broadcast.enabled, Some(true));
}
#[test]
fn new_members_batch_and_permissions_are_required() {
    let mut a = app();
    for i in 1..5 {
        a.handle(Event::Social(Push::Session(session(i, i as usize))), i as f64 / 10.);
    }
    assert!(a.jam.next_notice().is_some());
    a.act(Action::Scrolled, 3.5);
    assert!(a.toasts.shown().iter().any(|t| matches!(&t.text, Message::Jam(Notice::Joined(names)) if names.len()==2)));
    let mut guest = (*session(5, 3)).clone();
    guest.host = false;
    guest.capabilities = Default::default();
    a.handle(Event::Social(Push::Session(guest.into())), 4.);
    for intent in [Intent::QueueOnly(true), Intent::RemoveAll, Intent::Copy] {
        assert!(a.act(Action::Jam(intent), 4.).is_empty());
    }
}
