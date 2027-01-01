//! A recording transport with fabricated members and absolutely no fallback to HTTP.
use gravify_api::{
    client::social::push, ApiError, AuthMode, HttpMethod, SpotifyClient, Transport, TransportRequest, TransportResponse,
};
use gravify_model::jam::*;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
#[derive(Default)]
struct Server(Mutex<Vec<TransportRequest>>);
fn session() -> Value {
    json!({"session_id":"party","session_owner_id":"one","active":true,"timestamp":"7","is_session_owner":true,"join_session_token":"demo",
 "session_members":[{"id":"two","display_name":"Guest"},{"id":"one","display_name":"Host","is_current_user":true}],
 "participantVolumeControl":"ENABLED","user_capabilities":{"invite":true,"remove_participants":true,"manage_participant_settings":true}})
}
#[async_trait::async_trait]
impl Transport for Server {
    async fn send(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        let mut headers = vec![];
        let (status, body) = if req.url == "https://spotify.link/code" {
            assert_eq!(req.auth, AuthMode::None);
            assert!(!req.needs_client_token);
            headers.push(("Location".into(), "https://open.spotify.com/socialsession/demo".into()));
            (302, Value::Null)
        } else if req.url.ends_with("jam_status") {
            (200, json!({"session":session()}))
        } else if req.url.ends_with("/gone") || req.url.ends_with("/leave") {
            (404, Value::Null)
        } else if req.url.ends_with("/join") {
            (409, json!({"message":"SESSION_FULL"}))
        } else {
            (200, session())
        };
        self.0.lock().unwrap().push(req);
        Ok(TransportResponse { status, headers, body: serde_json::to_vec(&body).unwrap(), content_type: None })
    }
}
#[tokio::test]
async fn desktop_paths_bodies_and_cleanup() {
    let server = Arc::new(Server::default());
    let client = SpotifyClient::new(server.clone());
    let id = Text::from("unit");
    let result = client.jam(&Request::Start(id.clone())).await.unwrap();
    let Reply::Session(s) = result else { panic!() };
    assert_eq!(s.role(), Role::Host);
    assert_eq!(s.members[0].id, s.owner);
    let Reply::Preview(_, token) =
        client.jam(&Request::Inspect(Invite::parse("https://spotify.link/code").unwrap())).await.unwrap()
    else {
        panic!()
    };
    let join = Request::Join { device: id.clone(), token, remote: false, discovered: true };
    assert_eq!(client.jam(&join).await.unwrap(), Reply::Full);
    for req in [
        Request::QueueOnly(true),
        Request::Remove { session: "party".into(), member: Some("two".into()) },
        Request::Remove { session: "party".into(), member: None },
        Request::Broadcast { device: id.clone(), on: true },
        Request::Status(id),
    ] {
        client.jam(&req).await.unwrap();
    }
    for req in [Request::End("gone".into()), Request::Leave("party".into())] {
        assert_eq!(client.jam(&req).await.unwrap(), Reply::Done);
    }
    assert!(client.jam(&Request::End("../bad".into())).await.is_err());
    let calls = server.0.lock().unwrap();
    assert_eq!(calls.len(), 11);
    for (i, tail) in [
        (0, "v3/sessions/new"),
        (2, "v2/sessions/info/demo"),
        (3, "v3/sessions/join"),
        (4, "v2/sessions/current/queue_only_mode/enabled"),
        (5, "v3/sessions/party/member/two/kick"),
        (6, "v3/sessions/party/participant/all/kick"),
        (7, "v2/devices/set_broadcast_status"),
        (8, "v2/devices/unit/jam_status"),
        (9, "v3/sessions/gone"),
        (10, "v3/sessions/party/leave"),
    ] {
        assert!(calls[i].url.ends_with(&format!("/social-connect/{tail}")));
        assert_eq!(calls[i].coalesce, calls[i].method == HttpMethod::Get);
    }
    assert_eq!(calls[4].method, HttpMethod::Put);
    assert_eq!(calls[9].method, HttpMethod::Delete);
    let body = |i: usize| serde_json::from_slice::<Value>(calls[i].body.as_ref().unwrap()).unwrap();
    assert_eq!(body(0), json!({"activate":true,"local_device_id":"unit"}));
    assert_eq!(body(3)["playback_control"], "CONTROL");
    assert_eq!(body(3)["join_type"], "discovered_device");
    assert_eq!(body(3)["join_attempt_id"].as_str().unwrap().len(), 36);
    assert_eq!(body(7)["device_broadcast_status"]["broadcast_status"], "BROADCAST_ON");
}
#[test]
fn a_remote_only_batch_retains_its_timestamp() {
    let body = json!({"deviceBroadcastStatuses":[
        {"device_id":"speaker", "timestamp":"10", "broadcast_status":"BROADCAST_ON", "device_name":"Kitchen", "device_type":"SPEAKER","link_token":"speakerJam"},
        {"device_id":"other", "timestamp":"11", "broadcast_status":"BROADCAST_OFF"}
    ]});
    let Some(Push::Broadcast(b)) = push("social-connect/v2/broadcast_status_update", &body, "desk") else { panic!() };
    assert_eq!((b.timestamp, b.enabled, b.nearby.len()), (11, None, 1));
    assert!(b.nearby[0].speaker);
}

#[test]
fn dealer_requires_capabilities_but_allows_tombstones() {
    let topic = "hm://social-connect/v2/session_update";
    assert!(matches!(
        push(topic, &json!({"session":session(),"reason":"USER_JOINED"}), "unit"),
        Some(Push::Session(_))
    ));
    let incomplete = json!({"session":{"session_id":"party","timestamp":"10"}});
    assert_eq!(push(topic, &incomplete, "unit"), Some(Push::Refresh));
    let ended = json!({"session":incomplete["session"],"reason":"SESSION_DELETED"});
    assert!(matches!(push(topic, &ended, "unit"), Some(Push::Ended { timestamp: 10, .. })));
    assert_eq!(
        push("social-connect/v2/session_messages", &json!({"userMessage":"PERMISSIONS_RESTRICTED_GENERIC"}), "unit"),
        Some(Push::Restricted)
    );
}

#[test]
fn the_session_says_who_carries_out_a_command() {
    let asks = |redirect: Value, kind: &str, host: bool| {
        let mut s = session();
        (s["redirect_commands"], s["initialSessionType"], s["is_session_owner"]) = (redirect, kind.into(), host.into());
        let push =
            push("hm://social-connect/v2/session_update", &json!({ "session": s, "reason": "NEW_SESSION" }), "u");
        let Some(Push::Session(s)) = push else { panic!("{push:?}") };
        s.redirects()
    };
    assert!(asks(true.into(), "REMOTE", true) && asks(true.into(), "", false));
    assert!(!asks(false.into(), "REMOTE", false));
    assert!(asks(Value::Null, "REMOTE", false), "a guest at home who was not told");
    assert!(!asks(Value::Null, "REMOTE", true) && !asks(Value::Null, "", false));
}
