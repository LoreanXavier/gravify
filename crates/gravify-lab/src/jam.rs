//! A second participant and the HTTP answers for the Jam walks. All names are invented.
use gravify_model::jam::*;
use gravify_state::{App, Event, RightPanel};
use std::sync::Arc;

pub fn session(host: bool, n: usize) -> Session {
    let members = (0..n)
        .map(|i| Member {
            id: format!("m{i}").into(),
            username: format!("listener{i}").into(),
            name: match i {
                0 => "Mira".into(),
                1 => "Lane".into(),
                _ => format!("Listener {i}").into(),
            },
            current: i == usize::from(!host),
            ..Default::default()
        })
        .collect();
    Session {
        id: "party".into(),
        timestamp: 10,
        owner: "m0".into(),
        host,
        active: true,
        remote: true,
        token: Token::new("exampleJam"),
        members,
        capabilities: Capabilities { invite: true, remove: host, manage: host },
        ..Default::default()
    }
}
pub(crate) fn seed(app: &mut App, mode: &str) {
    app.jam.device = "lab".into();
    app.jam.tier = match mode {
        "none" => Tier::None,
        "free" => Tier::Free,
        _ => Tier::Premium,
    };
    if mode == "nearby" {
        app.jam.broadcast = Broadcast {
            timestamp: 1,
            device: "lab".into(),
            enabled: Some(false),
            nearby: Arc::from([Nearby {
                device: "speaker".into(),
                name: "Kitchen".into(),
                token: Token::new("exampleJam").unwrap(),
                speaker: true,
            }]),
        };
    }
    if mode == "offline" {
        app.handle(Event::Online(false), 0.);
    }
    if !matches!(mode, "host" | "guest" | "one" | "many" | "ended" | "queue-only" | "members") {
        return;
    }
    let host = !matches!(mode, "guest" | "queue-only" | "ended");
    let mut s = session(
        host,
        match mode {
            "one" => 1,
            "many" => 32,
            _ => 3,
        },
    );
    if mode == "queue-only" {
        s.queue_only = true;
    }
    app.handle(Event::Social(Push::Session(Arc::new(s))), 0.);
    if let Some(row) = Arc::make_mut(&mut app.player.queue.upcoming).first_mut() {
        row.queued_by = Some("listener1".into());
    }
    if mode == "ended" {
        app.handle(
            Event::Social(Push::Ended { session: "party".into(), timestamp: 11, reason: "SESSION_DELETED".into() }),
            0.,
        );
    }
}
pub(crate) fn panel(mode: &str) -> Option<RightPanel> {
    match mode {
        "" => None,
        "nearby" | "start" | "offline" | "none" => Some(RightPanel::Devices),
        "members" => Some(RightPanel::Jam),
        _ => Some(RightPanel::Queue),
    }
}
pub(crate) fn answer(app: &App, request: &Request) -> Reply {
    let mut current = app.jam.session.as_deref().cloned().unwrap_or_else(|| session(true, 1));
    current.timestamp += 1;
    match request {
        Request::Start(_) => {}
        Request::Status(_) => return Reply::Status(app.jam.session.clone(), app.jam.broadcast.clone()),
        Request::Inspect(invite) => {
            let token = match invite {
                Invite::Direct(t) | Invite::Short(t) => t.clone(),
            };
            if token.value() == "ended" {
                return Reply::Ended;
            }
            return Reply::Preview(Arc::new(session(false, 1)), token);
        }
        Request::Join { token, remote, .. } => {
            if token.value() == "full" {
                return Reply::Full;
            }
            current = session(false, 2);
            current.remote = *remote;
            current.token = Some(token.clone());
        }
        Request::Leave(_) | Request::End(_) | Request::Broadcast { .. } => return Reply::Done,
        Request::QueueOnly(only) => current.queue_only = *only,
        Request::Remove { member, .. } => {
            current.members = current
                .members
                .iter()
                .filter(|m| m.current || member.as_ref().is_some_and(|id| m.id != *id))
                .cloned()
                .collect();
        }
    }
    Reply::Session(Arc::new(current))
}
