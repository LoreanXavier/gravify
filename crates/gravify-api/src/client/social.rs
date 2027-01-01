//! Desktop Social Connect. Routes, casing and update reasons: docs/spec/jam.md §5.
use super::{now_unix_ms, ApiError, SecureRandom, SpotifyClient, SystemRandom, TransportRequest};
use crate::{AuthMode, HttpMethod};
use gravify_model::jam::*;
use serde_json::{json, Value};
use std::sync::Arc;

fn invalid() -> ApiError {
    ApiError::Decode("invalid Jam response".into())
}
fn segment(id: &str) -> Result<&str, ApiError> {
    if safe_segment(id) {
        Ok(id)
    } else {
        Err(ApiError::InvalidInput("invalid Jam identifier".into()))
    }
}
fn uuid() -> Result<String, ApiError> {
    let mut b = [0u8; 16];
    SystemRandom::new().fill(&mut b).map_err(|_| ApiError::InvalidInput("cannot create join attempt".into()))?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode(b);
    Ok(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}
impl SpotifyClient {
    async fn expand_invite(&self, invite: &Invite) -> Result<Token, ApiError> {
        let code = match invite {
            Invite::Direct(token) => return Ok(token.clone()),
            Invite::Short(code) => code,
        };
        let req = TransportRequest::get(format!("https://spotify.link/{}", code.value()))
            .with_auth(AuthMode::None)
            .with_client_token(false);
        let result = self.transport.send(req).await?;
        if !(200..400).contains(&result.status) {
            return Err(invalid());
        }
        let location = result.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.as_str());
        let body = std::str::from_utf8(&result.body).unwrap_or_default();
        let links = body.split(['"', '\'', '<', '>', ' ']).filter(|s| s.starts_with("https://open.spotify.com/"));
        location
            .into_iter()
            .chain(links)
            .find_map(|url| match Invite::parse(url) {
                Some(Invite::Direct(token)) => Some(token),
                _ => None,
            })
            .ok_or_else(invalid)
    }

    pub async fn jam(&self, request: &Request) -> Result<Reply, ApiError> {
        use HttpMethod::*;
        let mut preview = None;
        let (method, path, body) = match request {
            Request::Status(device) => (Get, format!("v2/devices/{}/jam_status", segment(device)?), None),
            Request::Start(device) => {
                (Post, "v3/sessions/new".into(), Some(json!({"activate":true,"local_device_id":segment(device)?})))
            }
            Request::Inspect(invite) => {
                let token = self.expand_invite(invite).await?;
                let path = format!("v2/sessions/info/{}", token.value());
                preview = Some(token);
                (Get, path, None)
            }
            Request::Join { device, token, remote, discovered } => (
                Post,
                "v3/sessions/join".into(),
                Some(json!({
                    "join_token":token.value(),"local_device_id":segment(device)?,"join_attempt_id":uuid()?,
                    "join_type":if *discovered {"discovered_device"} else {"deeplinking"},
                    "playback_control":if *remote {"LISTEN_AND_CONTROL"}else{"CONTROL"},"permission_mode":"FULL"
                })),
            ),
            Request::End(id) => (Delete, format!("v3/sessions/{}", segment(id)?), None),
            Request::Leave(id) => (Post, format!("v3/sessions/{}/leave", segment(id)?), None),
            Request::Remove { session, member } => {
                let suffix = match member {
                    Some(m) => format!("member/{}/kick", segment(m)?),
                    None => "participant/all/kick".into(),
                };
                (Post, format!("v3/sessions/{}/{suffix}", segment(session)?), None)
            }
            Request::QueueOnly(on) => {
                (Put, format!("v2/sessions/current/queue_only_mode/{}", if *on { "enabled" } else { "disabled" }), None)
            }
            Request::Broadcast { device, on } => (
                Post,
                "v2/devices/set_broadcast_status".into(),
                Some(json!({"device_broadcast_status":{
                    "timestamp":now_unix_ms().to_string(),"broadcast_status":if *on {"BROADCAST_ON"} else {"BROADCAST_OFF"},"device_id":segment(device)?
                }})),
            ),
        };
        let base = self.endpoints.spclient_base.trim_end_matches('/');
        let url = format!("{base}/social-connect/{path}");
        let mut req = if let Some(body) = body {
            TransportRequest::post_json(url, &body)?
        } else {
            TransportRequest::get(url).with_header("Content-Type", "application/json").with_coalesce(method == Get)
        };
        req.method = method;
        let response = self.transport.send(req).await?;
        if response.status == 404 {
            match request {
                Request::End(_) | Request::Leave(_) => return Ok(Reply::Done),
                Request::Status(_) => return Ok(Reply::Status(None, Default::default())),
                Request::Inspect(_) => return Ok(Reply::Ended),
                _ => {}
            }
        }
        let value: Value = if response.body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&response.body).unwrap_or_default()
        };
        if matches!(request, Request::Join { .. })
            && (value["error_type"] == "TOO_MANY_PARTICIPANTS" || value["message"] == "SESSION_FULL")
        {
            return Ok(Reply::Full);
        }
        super::ensure_http_ok(&response.status, &response.body)?;
        if matches!(request, Request::End(_) | Request::Leave(_) | Request::Broadcast { .. }) {
            return Ok(Reply::Done);
        }
        if !response.body.is_empty() && value.is_null() && response.body != b"null" {
            return Err(invalid());
        }
        if let Some(token) = preview {
            if value.is_null() {
                return Ok(Reply::Ended);
            }
            return Ok(Reply::Preview(parse_session(&value, true)?, token));
        }
        if let Request::Status(device) = request {
            let s = &value["session"];
            let session = if s.is_null() || s["active"] == false { None } else { Some(parse_session(s, false)?) };
            return Ok(Reply::Status(session, broadcast(&value, device)));
        }
        let s = value.get("session").unwrap_or(&value);
        if !s["user_capabilities"].is_object() {
            return Ok(Reply::Refresh);
        }
        Ok(Reply::Session(parse_session(s, false)?))
    }
}

fn text(v: &Value, key: &str) -> Text {
    v[key].as_str().unwrap_or_default().into()
}
fn yes(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}
fn stamp(v: &Value) -> u64 {
    v["timestamp"].as_u64().or_else(|| v["timestamp"].as_str()?.parse().ok()).unwrap_or(0)
}
fn parse_session(v: &Value, preview: bool) -> Result<Arc<Session>, ApiError> {
    let caps = &v["user_capabilities"];
    if !preview && (!caps.is_object() || stamp(v) == 0) {
        return Err(invalid());
    }
    let id = text(v, "session_id");
    let owner = text(v, "session_owner_id");
    if !safe_segment(&id) || owner.is_empty() {
        return Err(invalid());
    }
    let mut members = Vec::new();
    for m in v["session_members"].as_array().ok_or_else(invalid)? {
        let member = Member {
            id: text(m, "id"),
            username: text(m, "username"),
            name: text(m, "display_name"),
            image: m["image_url"]
                .as_str()
                .or_else(|| m["large_image_url"].as_str())
                .filter(|s| s.starts_with("https://"))
                .map(Into::into),
            current: yes(m, "is_current_user"),
            listener: yes(m, "listen_mode"),
            anonymous: yes(m, "is_anonymous"),
        };
        if member.id.is_empty() {
            return Err(invalid());
        }
        members.push(member);
    }
    members.sort_by_key(|m| m.id != owner);
    Ok(Arc::new(Session {
        id,
        timestamp: stamp(v),
        owner,
        host: yes(v, "is_session_owner"),
        active: yes(v, "active"),
        remote: matches!(
            v["initialSessionType"].as_str().or_else(|| v["initial_session_type"].as_str()),
            Some("REMOTE" | "REMOTE_V2")
        ),
        token: v["join_session_token"].as_str().and_then(Token::new).or_else(|| {
            if let Invite::Direct(token) = Invite::parse(v["join_session_uri"].as_str()?)? {
                Some(token)
            } else {
                None
            }
        }),
        members: members.into(),
        capabilities: Capabilities {
            invite: yes(caps, "invite"),
            remove: yes(caps, "remove_participants"),
            manage: yes(caps, "manage_participant_settings"),
        },
        queue_only: yes(v, "queue_only_mode"),
        paused: yes(v, "is_paused"),
        jam_paused: yes(v, "is_jam_paused"),
        device: v["hostActiveDeviceId"]
            .as_str()
            .or_else(|| v["host_active_device_id"].as_str())
            .unwrap_or_default()
            .into(),
        redirect: v["redirect_commands"].as_bool().or_else(|| v["redirectCommands"].as_bool()),
    }))
}

fn broadcast(v: &Value, device: &str) -> Broadcast {
    let single = v.get("device_broadcast_status").or_else(|| v.get("deviceBroadcastStatus"));
    let many =
        v.get("device_broadcast_statuses").or_else(|| v.get("deviceBroadcastStatuses")).and_then(Value::as_array);
    let mut result = Broadcast::default();
    let mut nearby = vec![];
    let mut newest = 0;
    for s in single.into_iter().chain(many.into_iter().flatten()) {
        let id = text(s, "device_id");
        if !id.is_empty() {
            newest = newest.max(stamp(s));
        }
        if id.as_ref() != device
            && !id.is_empty()
            && s["broadcast_status"] == "BROADCAST_ON"
            && s["visibility"]["persistentSurface"] != false
        {
            if let Some(token) = s["link_token"].as_str().and_then(Token::new) {
                let name = text(s, "device_name");
                if !name.is_empty() {
                    nearby.push(Nearby { device: id, name, token, speaker: s["device_type"] == "SPEAKER" });
                }
            }
            continue;
        }
        if id.as_ref() != device || stamp(s) < result.timestamp {
            continue;
        }
        result.device = id;
        result.timestamp = stamp(s);
        result.enabled = match s["broadcast_status"].as_str() {
            Some("BROADCAST_ON") => Some(true),
            Some("BROADCAST_OFF") => Some(false),
            _ => None,
        };
    }
    result.timestamp = newest;
    result.nearby = nearby.into();
    result
}

/// Unknown topics are unrelated dealer traffic. Missing capabilities invalidate the snapshot.
pub fn push(topic: &str, body: &Value, device: &str) -> Option<Push> {
    let path = topic.strip_prefix("hm://").unwrap_or(topic).strip_prefix("social-connect/")?;
    match path {
        "v2/session_update" => {
            let s = &body["session"];
            let reason = text(body, "reason");
            if matches!(
                reason.as_ref(),
                "YOU_LEFT" | "YOU_WERE_KICKED" | "YOU_WERE_REMOVED_UNSUPPORTED_CONTENT" | "SESSION_DELETED"
            ) {
                let id = text(s, "session_id");
                if id.is_empty() || stamp(s) == 0 {
                    return Some(Push::Refresh);
                }
                return Some(Push::Ended { session: id, timestamp: stamp(s), reason });
            }
            Some(parse_session(s, false).map_or(Push::Refresh, Push::Session))
        }
        "v2/session_messages" if body["userMessage"] == "PERMISSIONS_RESTRICTED_GENERIC" => Some(Push::Restricted),
        "v2/broadcast_status_update" => Some(Push::Broadcast(broadcast(body, device))),
        "v2/approval_state_changed" | "v1/join_request_updates" => Some(Push::Refresh),
        _ => None,
    }
}
