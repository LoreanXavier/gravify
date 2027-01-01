//! Jam walks. Screen replaces every effect with an invented server response.
use gravify_lab::{jam, Lab, Setup, Step, Target};
use gravify_model::{
    jam::{Invite, Push, Request, Role},
    Uri,
};
use gravify_state::{
    jam::{Intent, Notice, Prompt},
    Action, Command, Dialog, Effect, Event, Message, RightPanel,
};
fn page(mode: &str) -> Lab {
    Lab::new(&Setup { page: format!("/jam/{mode}"), width: 1100, height: 900, ..Setup::default() }).unwrap()
}
fn mark(name: &str) -> Target {
    Target::Name(name.into())
}
fn found(l: &Lab, name: &str) -> bool {
    l.find(&mark(name)).is_ok()
}
fn click(l: &mut Lab, name: &str) {
    l.step(&Step::Click(mark(name))).unwrap();
    l.wait(320);
}
fn key(l: &mut Lab, key: &str) {
    l.step(&Step::Key(key.into())).unwrap();
}
fn open(l: &mut Lab, token: &str) {
    l.act(Action::Jam(Intent::Open(Invite::parse(token).unwrap())));
    l.wait(350);
}
fn started(l: &Lab) {
    assert_eq!(l.app().jam.role(), Role::Host);
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Jam));
    assert!(l.effects().iter().any(|e| matches!(e,Effect::Copy(link) if link.ends_with("/socialsession/exampleJam"))));
    assert!(l.app().toasts.shown().iter().any(|n| n.text == Message::LinkCopied));
    assert!(found(l, "jam-qr-code"));
}
#[test]
fn j1_start_from_playlist_menu() {
    let mut l = page("start");
    l.open_menu(gravify_ui::menus::Subject::one(&Uri::playlist("x"), "", None));
    click(&mut l, "menu-item: Start a Jam");
    started(&l);
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
}
#[test]
fn j2_open_link_then_explicitly_join_or_cancel() {
    let mut l = page("start");
    open(&mut l, "https://open.spotify.com/intl-pl/socialsession/demo?si=0");
    assert_eq!(l.app().page().route.path(), "/");
    assert!(matches!(l.app().dialog, Some(Dialog::Jam(Prompt::Join))));
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Join { .. }))));
    key(&mut l, "Escape");
    l.wait(300);
    assert!(l.app().dialog.is_none());
    click(&mut l, "search-input");
    l.step(&Step::Type("spotify:socialsession:demo".into())).unwrap();
    key(&mut l, "Enter");
    l.wait(400);
    click(&mut l, "jam-modal-confirm-button");
    assert_eq!(l.app().jam.role(), Role::Guest);
}
#[test]
fn j3_invite_card_copy_end_and_leave() {
    for (mode, label) in [("one", Prompt::End), ("guest", Prompt::Leave)] {
        let mut l = page(mode);
        // The queue keeps one line of it.
        assert!(!found(&l, "jam-qr-code"));
        click(&mut l, "jam-avatars");
        assert!(found(&l, "jam-qr-code"));
        click(&mut l, "jam-copy");
        assert!(l.effects().iter().any(|e| matches!(e, Effect::Copy(_))));
        click(&mut l, "jam-end");
        assert_eq!(l.app().dialog, Some(Dialog::Jam(label)));
        click(&mut l, "jam-modal-cancel");
        assert!(l.app().jam.session.is_some());
        click(&mut l, "jam-end");
        click(&mut l, "jam-modal-confirm-button");
        assert_eq!(l.app().jam.role(), Role::None);
    }
}
#[test]
fn j4_host_permissions_and_guest_queue_only() {
    let mut l = page("host");
    click(&mut l, "jam-avatars");
    click(&mut l, "queueOnlyMode");
    let s = l.app().jam.session.as_ref().unwrap();
    assert!(s.queue_only);
    assert!(l.app().toasts.shown().iter().any(|n| matches!(n.text, Message::Jam(Notice::Control { only: true, .. }))));
    let mut guest = page("queue-only");
    click(&mut guest, "jam-avatars");
    assert!(!found(&guest, "queueOnlyMode"));
    guest.act(Action::TogglePlay);
    guest.act(Action::SetVolume(0.8));
    guest.act(Action::Player(Command::AddToQueue([Uri::track("test")].into())));
    assert!(guest.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));
    assert!(!guest.effects().iter().any(|e| matches!(e, Effect::Player(Command::Resume))));
    // Everybody listens at their own volume.
    assert!(guest.effects().iter().any(|e| matches!(e, Effect::Player(Command::SetVolume(v)) if *v == 0.8)));
}
#[test]
fn j5_guest_profile_menu_and_removal() {
    let mut l = page("many");
    click(&mut l, "jam-avatars");
    assert!(found(&l, "jam-member#1"));
    assert!(l.outcome().elements.iter().filter(|e| e.name == "jam-member").count() < 32);
    l.step(&Step::RightClick(mark("jam-member#1"))).unwrap();
    assert!(found(&l, "context-menu"));
    key(&mut l, "Escape");
    click(&mut l, "jam-member#1");
    assert!(l.app().page().route.path().starts_with("/user/"));
    click(&mut l, "jam-remove");
    assert!(matches!(l.app().dialog, Some(Dialog::Jam(Prompt::Remove(_)))));
    click(&mut l, "jam-modal-confirm-button");
    assert_eq!(l.app().jam.session.as_ref().unwrap().members.len(), 31);
    let mut small = page("members");
    small.step(&Step::Hover(mark("jam-member"))).unwrap();
    small.step(&Step::Wheel(3.)).unwrap();
    small.wait(400);
    click(&mut small, "jam-remove-all");
    assert_eq!(small.app().jam.session.as_ref().unwrap().members.len(), 1);
}
#[test]
fn j6_every_way_leads_back_to_the_jam() {
    let mut l = page("host");
    assert!(found(&l, "jam-added-by"));
    for way in ["connect-bar-jam", "jam-button"] {
        click(&mut l, "close-panel");
        assert_ne!(l.app().panels.right_panel.open(), Some(RightPanel::Jam));
        click(&mut l, way);
        assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Jam), "{way}");
        assert!(found(&l, "jam-member"));
    }
    click(&mut l, "close-panel");
    click(&mut l, "Create");
    click(&mut l, "global-create-jam");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Jam));
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Start(_)))));
    // After a start the Jam may be over, and an older version does not know this panel.
    assert_eq!(l.app().panels.save().right, None);
}
#[test]
fn j7_a_pasted_link_asks_at_once_and_a_typed_one_waits() {
    let link = "https://open.spotify.com/socialsession/demo?si=0";
    let new = || {
        let mut l = page("start");
        l.theme("gravify").unwrap();
        l.wait(400);
        click(&mut l, "jam-button");
        click(&mut l, "jam-link");
        l
    };
    let asked = |l: &Lab| matches!(l.app().dialog, Some(Dialog::Jam(Prompt::Join)));
    let mut l = new();
    l.step(&Step::Type(link.into())).unwrap();
    l.wait(350);
    assert!(asked(&l));
    let mut l = new();
    for c in link.chars() {
        l.step(&Step::Type(c.into())).unwrap();
    }
    l.wait(350);
    assert!(!asked(&l));
    click(&mut l, "jam-join");
    l.wait(350);
    assert!(asked(&l));
    let mut l = new();
    l.step(&Step::Type("https://open.spotify.com/track/x".into())).unwrap();
    l.wait(350);
    assert!(l.app().dialog.is_none());
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Inspect(_)))));
}
/// Long words once pushed a button over the edge and another one out of the middle.
#[test]
fn j8_everything_in_the_panel_has_the_same_room_on_both_sides() {
    use gravify_state::settings::{Language, Setting};
    for language in [Language::English, Language::Turkish, Language::German] {
        let mut l = page("members");
        l.act(Action::Set(Setting::Language(language.code().into())));
        l.wait(300);
        let at = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
        let panel = at("right-sidebar");
        for name in ["jam-qr-code", "jam-copy", "jam-end", "jam-remove-all"] {
            let [x, _, w, _] = at(name);
            let (left, right) = (x - panel[0], panel[0] + panel[2] - x - w);
            assert!((left - right).abs() <= 1. && left >= 15., "{language:?} {name}: {left} {right}");
        }
    }
}
#[test]
fn d6_nearby_starts_with_the_speaker() {
    let mut l = page("nearby");
    click(&mut l, "jam-nearby");
    assert!(!l.app().jam.remote);
    click(&mut l, "jam-modal-confirm-button");
    assert!(l
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Jam(_, Request::Join { discovered: true, remote: false, .. }))));
}
#[test]
fn d9_device_start_checks_tier_and_network() {
    for mode in ["none", "offline"] {
        let l = page(mode);
        assert!(!found(&l, "Start a Jam"));
    }
    let mut l = page("start");
    click(&mut l, "Start a Jam");
    started(&l);
}
#[test]
fn d10_broadcast_changes_only_on_user_action() {
    let mut l = page("nearby");
    assert_eq!(l.app().jam.broadcast.enabled, Some(false));
    click(&mut l, "jam.broadcasting");
    assert_eq!(l.app().jam.broadcast.enabled, Some(true));
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Broadcast { on: true, .. }))));
}
#[test]
fn f11_friends_start_and_dismiss() {
    let new = || Lab::new(&Setup { right: Some(RightPanel::FriendActivity), ..Setup::default() }).unwrap();
    let mut l = new();
    click(&mut l, "dismiss-jam");
    assert!(l.app().panels.save().jam_dismissed[1]);
    let mut l = new();
    click(&mut l, "Start a Jam");
    started(&l);
}
#[test]
fn l8_create_jam() {
    let mut l = page("start");
    click(&mut l, "Create");
    click(&mut l, "global-create-jam");
    started(&l);
}
#[test]
fn q26_banner_message_and_persistent_dismissal() {
    let new = || Lab::new(&Setup { right: Some(RightPanel::Queue), ..Setup::default() }).unwrap();
    let mut l = new();
    click(&mut l, "dismiss-jam");
    assert!(l.app().panels.save().jam_dismissed[0]);
    assert!(l.app().toasts.shown().iter().any(|t| t.text == Message::Jam(Notice::Dismissed)));
    let mut l = new();
    click(&mut l, "Start a Jam");
    started(&l);
}
#[test]
fn ended_session_and_disabled_remote_join() {
    let l = page("ended");
    assert_eq!(l.app().dialog, Some(Dialog::Jam(Prompt::Ended)));
    let mut l = page("free");
    open(&mut l, "spotify:socialsession:demo");
    click(&mut l, "jam-modal-confirm-button");
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Join { .. }))));
    click(&mut l, "jam-in-person");
    click(&mut l, "jam-modal-confirm-button");
    assert_eq!(l.app().dialog, Some(Dialog::Jam(Prompt::Joined)));
    let mut newer = jam::session(false, 5);
    newer.timestamp = 20;
    l.event(Event::Social(Push::Session(newer.into())));
    l.event(Event::Social(Push::Session(jam::session(false, 2).into())));
    assert_eq!(l.app().jam.session.as_ref().unwrap().members.len(), 5);
}
#[test]
fn a_guest_is_asked_once_and_can_turn_the_own_connection_off_again() {
    let both = ["together-asks", "together-host-asks"].map(|who| [(who, "yes", true), (who, "no", false)]);
    for (asked, answer, on) in both.concat() {
        let answer = &format!("jam-together-{answer}");
        let mut l = page(asked);
        assert!(!l.app().settings.jam_together, "off at first");
        click(&mut l, "jam-together-more");
        l.step(&Step::Wheel(5.)).unwrap();
        l.wait(400);
        click(&mut l, answer);
        assert_eq!((l.app().settings.jam_together, l.app().settings.jam_together_asked), (on, true));
        assert!(!found(&l, "jam-together-yes") && !found(&l, "jam-together-no"), "not asked again");
        assert!(found(&l, "jam-together-more"), "what was said can still be read");
        click(&mut l, "jam-together-switch");
        assert_eq!(l.app().settings.jam_together, !on);
        assert!(l.effects().iter().any(|e| matches!(e, Effect::SaveSettings)));
    }
    // In one place there is nothing to connect.
    assert!(!found(&page("nearby"), "jam-together"));
}
/// The question stood in the way: whoever opened the panel in a usual window saw nobody who is in the Jam.
#[test]
fn j9_the_question_leaves_the_members_in_sight() {
    use gravify_state::settings::{Language, Setting};
    for language in [Language::English, Language::Turkish, Language::German] {
        for mode in ["together-asks", "together-host-asks"] {
            let mut l = page(mode);
            l.act(Action::Set(Setting::Language(language.code().into())));
            l.wait(300);
            let at = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect);
            let question = at("jam-together").unwrap();
            // The list ends above the button at the foot of the panel.
            let end = at("jam-end").unwrap()[1] - 16.;
            println!("{language:?} {mode}: the question {question:?}, {:?}, end {end}", at("jam-member"));
            let first = at("jam-member").unwrap_or_else(|| panic!("{language:?} {mode}: nobody is in sight"));
            assert!(first[1] + first[3] <= end, "{language:?} {mode}: {first:?} {end}");
        }
    }
}
