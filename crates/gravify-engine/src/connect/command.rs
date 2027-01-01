//! Commands in both directions: what another device asks of us, and our wishes in the words another device takes.

use super::cluster::{field, number, place, Remote, FULL};
use super::message::Payload;
use super::net::Call;
use crate::core::{Handover, Song};
use crate::queue::{From, Item};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use gravify_api::wire::{decode_fields, first_bytes, first_string, first_varint, WireField};
use gravify_api::HttpMethod;
use gravify_model::{Uri, UriKind};
use gravify_state::{Command, Repeat, Shuffle, StartAt};
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    AddAttributed(Item),
    Command(Command),
    Take(Box<Handover>),
    /// Each `None` leaves the option as it is.
    Options {
        shuffle: Option<bool>,
        context: Option<bool>,
        track: Option<bool>,
        speed: Option<f32>,
    },
    /// Skip to a song that is still to come.
    Jump {
        uid: Arc<str>,
        uri: Option<Uri>,
    },
    /// All rows that are to follow, as far as they were known to the sender.
    Coming(Vec<Item>),
    /// The list that plays has changed. Without songs it has to be looked up.
    Renew {
        context: Uri,
        songs: Vec<Song>,
    },
}

pub fn repeat(context: bool, track: bool) -> Repeat {
    match (track, context) {
        (true, _) => Repeat::Track,
        (_, true) => Repeat::Context,
        _ => Repeat::Off,
    }
}

/// How *repeat* is written: "repeat one" sets both flags.
pub fn repeat_flags(repeat: Repeat) -> (bool, bool) {
    (repeat != Repeat::Off, repeat == Repeat::Track)
}

/// The command of a request to `player/command`. `server_ms` is the time by Spotify's clock. `None` for one that is
/// not understood.
pub fn read(command: &Value, server_ms: u64) -> Option<Order> {
    let get = |key: &str| field(command, key);
    let flag = |key: &str| get(key).as_bool();
    let plain = |c| Some(Order::Command(c));
    match get("endpoint").as_str()? {
        "pause" => plain(Command::Pause),
        "resume" => plain(Command::Resume),
        "skip_prev" => plain(Command::Previous),
        "skip_next" => match row(get("track")) {
            Some(r) => Some(Order::Jump { uid: r.uid, uri: Some(r.uri) }),
            None => plain(Command::Next),
        },
        "seek_to" => {
            let at = if get("value").is_null() { get("position") } else { get("value") };
            (!at.is_null()).then(|| Order::Command(Command::SeekTo(number(at))))
        }
        "set_shuffling_context" => Some(options(flag("value")?.into(), None, None)),
        "set_repeating_context" => Some(options(None, flag("value")?.into(), None)),
        "set_repeating_track" => Some(options(None, None, flag("value")?.into())),
        "set_options" => Some(Order::Options {
            shuffle: flag("shuffling_context"),
            context: flag("repeating_context"),
            track: flag("repeating_track"),
            speed: get("playback_speed").as_f64().filter(|s| *s > 0.0).map(|s| s as f32),
        }),
        "add_to_queue" => {
            let item = row(get("track"))?;
            if item.queued_by.is_some() {
                Some(Order::AddAttributed(item))
            } else {
                plain(Command::AddToQueue([item.uri].into()))
            }
        }
        "set_queue" => Some(Order::Coming(get("next_tracks").as_array()?.iter().filter_map(row).collect())),
        "update_context" => {
            let (context, songs) = list(get("context"));
            context.map(|context| Order::Renew { context, songs })
        }
        "play" => play(command).map(|h| Order::Take(Box::new(h))),
        "transfer" => {
            let state = BASE64.decode(get("data").as_str()?).ok()?;
            transfer(&state, get("options"), server_ms).map(|h| Order::Take(Box::new(h)))
        }
        _ => None,
    }
}

/// The commands behind [`Order::Options`], given what is set now.
pub fn set(order: &Order, was: Repeat) -> Vec<Command> {
    let Order::Options { shuffle, context, track, speed } = order else { return Vec::new() };
    let mut out = Vec::new();
    out.extend(shuffle.map(|on| Command::SetShuffle(if on { Shuffle::On } else { Shuffle::Off })));
    if context.is_some() || track.is_some() {
        let before = repeat_flags(was);
        out.push(Command::SetRepeat(repeat(context.unwrap_or(before.0), track.unwrap_or(before.1))));
    }
    out.extend(speed.map(Command::SetSpeed));
    out
}

fn options(shuffle: Option<bool>, context: Option<bool>, track: Option<bool>) -> Order {
    Order::Options { shuffle, context, track, speed: None }
}

fn is_song(uri: &Uri) -> bool {
    matches!(uri.kind(), UriKind::Track | UriKind::Episode | UriKind::Chapter | UriKind::Local)
}

fn row(v: &Value) -> Option<Item> {
    let uri = field(v, "uri").as_str().and_then(Uri::from_api).filter(is_song)?;
    let from = match field(v, "provider").as_str() {
        Some("queue") => From::Queue,
        Some("autoplay") => From::Autoplay,
        _ => From::Context,
    };
    let queued_by = field(field(v, "metadata"), "queued_by").as_str().filter(|s| !s.is_empty()).map(Arc::from);
    Some(Item { uri, queued_by, uid: field(v, "uid").as_str().unwrap_or("").into(), from })
}

/// The address of a context and its songs, if they are all there.
fn list(context: &Value) -> (Option<Uri>, Vec<Song>) {
    let pages = || field(context, "pages").as_array().into_iter().flatten();
    // A page with an address is only the beginning of a list that has to be looked up.
    let whole =
        pages().all(|p| ["page_url", "next_page_url"].iter().all(|k| field(p, k).as_str().is_none_or(str::is_empty)));
    let songs = || pages().flat_map(|p| field(p, "tracks").as_array().into_iter().flatten()).filter_map(row);
    let songs: Vec<Song> = match whole {
        true => songs().map(|r| (r.uri, Some(r.uid).filter(|u| !u.is_empty()))).collect(),
        false => Vec::new(),
    };
    (field(context, "uri").as_str().and_then(Uri::from_api), songs)
}

fn play(command: &Value) -> Option<Handover> {
    let options = field(command, "options");
    let (uri, songs) = list(field(command, "context"));
    if songs.is_empty() && uri.is_none() {
        return None;
    }
    let to = field(options, "skip_to");
    let said = |key: &str| field(to, key).as_str().filter(|t| !t.is_empty());
    let item = said("track_uri").and_then(Uri::from_api);
    let index = Some(field(to, "track_index")).filter(|i| !i.is_null()).map(|i| StartAt::Index(number(i) as usize));
    let given = field(options, "player_options_override");
    let flag = |key: &str| field(given, key).as_bool();
    let (context_flag, track_flag) = (flag("repeating_context"), flag("repeating_track"));
    let position_ms = number(field(options, "seek_to"));
    Some(Handover {
        context: uri,
        songs,
        start: said("track_uid").map(|u| StartAt::Uid(u.into())).or(item.clone().map(StartAt::Item)).or(index),
        item,
        position_ms,
        anew: position_ms == 0,
        play: field(options, "initially_paused").as_bool() != Some(true),
        shuffle: flag("shuffling_context").map(|on| if on { Shuffle::On } else { Shuffle::Off }),
        repeat: (context_flag.is_some() || track_flag.is_some())
            .then(|| repeat(context_flag == Some(true), track_flag == Some(true))),
        ..Handover::default()
    })
}

/// Reads a `TransferState`. The field numbers are those of librespot's `transfer_state.proto`, `playback.proto`,
/// `session.proto`, `queue.proto`, `context.proto` and `context_track.proto` (MIT).
fn transfer(bytes: &[u8], options: &Value, server_ms: u64) -> Option<Handover> {
    let state = decode_fields(bytes).ok()?;
    let part = |of: &[WireField], n: u32| -> Vec<u8> { first_bytes(of, n).unwrap_or_default().to_vec() };
    let (settings, playback, session, queue) = (part(&state, 1), part(&state, 2), part(&state, 3), part(&state, 4));
    let read = |b: &[u8]| -> Option<(Uri, Arc<str>)> { song(&decode_fields(b).ok()?) };
    let settings = decode_fields(&settings).ok()?;
    let playback = decode_fields(&playback).ok()?;
    let session = decode_fields(&session).ok()?;
    let queue = decode_fields(&queue).ok()?;
    let current = first_bytes(&playback, 5).and_then(read);

    let context = part(&session, 2);
    let context = decode_fields(&context).ok()?;
    let uri = Some(first_string(&context, 1)).filter(|u| !u.is_empty());
    let uri = uri.or_else(|| first_string(&context, 2).strip_prefix("context://").map(str::to_owned));
    let uri = uri.as_deref().and_then(Uri::from_api);
    let mut songs: Vec<Song> = Vec::new();
    let mut whole = true;
    for page in context.iter().filter(|f| f.number == 5) {
        let page = decode_fields(page.bytes).ok()?;
        whole &= first_string(&page, 1).is_empty() && first_string(&page, 2).is_empty();
        let rows = page.iter().filter(|f| f.number == 4).filter_map(|f| read(f.bytes));
        songs.extend(rows.map(|(uri, uid)| (uri, Some(uid).filter(|u| !u.is_empty()))));
    }
    // A context with an address is looked up, what was sent of it may be a few songs only.
    if uri.as_ref().is_some_and(|u| u.kind() != UriKind::Other) || !whole {
        songs.clear();
    }
    if uri.is_none() && songs.is_empty() && current.is_none() {
        return None;
    }

    let on = |of: &[WireField], n: u32| first_varint(of, n) == Some(1);
    let paused = on(&playback, 4);
    let wish = |key: &str| field(options, key).as_str().unwrap_or("restore");
    let mut position_ms = first_varint(&playback, 2).unwrap_or(0);
    let since = first_varint(&playback, 1).unwrap_or(0);
    match wish("restore_position") {
        "beginning" => position_ms = 0,
        "last_known" => {}
        _ if !paused && since > 0 => {
            let speed = playback.iter().find(|f| f.number == 3 && f.wire_type == 1);
            let speed = speed.and_then(|f| f.bytes.try_into().ok()).map_or(1.0, f64::from_le_bytes);
            let speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
            position_ms += (server_ms.saturating_sub(since) as f64 * speed) as u64;
        }
        _ => {}
    }
    let from_queue = on(&queue, 2);
    let uid = Some(first_string(&session, 3)).filter(|u| !u.is_empty()).map(Arc::<str>::from);
    let uid = uid.or_else(|| current.as_ref().map(|c| c.1.clone()).filter(|u| !u.is_empty() && !from_queue));
    let item = current.map(|c| c.0);
    let start = match uid {
        Some(uid) => Some(StartAt::Uid(uid)),
        None if from_queue => None,
        None => item.clone().map(StartAt::Item),
    };
    Some(Handover {
        context: uri,
        songs,
        start,
        item,
        position_ms,
        play: match wish("restore_paused") {
            "pause" => false,
            "resume" => true,
            _ => !paused,
        },
        shuffle: Some(if on(&settings, 1) { Shuffle::On } else { Shuffle::Off }),
        repeat: Some(repeat(on(&settings, 2), on(&settings, 3))),
        queued: Some(
            queue.iter().filter(|f| f.number == 1).filter_map(|f| read(f.bytes)).map(|(uri, _)| uri).collect(),
        ),
        from_queue,
        anew: false,
    })
}

fn song(of: &[WireField]) -> Option<(Uri, Arc<str>)> {
    let uri = Some(first_string(of, 1)).filter(|u| !u.is_empty());
    let uri = uri.or_else(|| Some(format!("spotify:track:{}", base62(first_bytes(of, 3)?)?)))?;
    Some((Uri::from_api(&uri).filter(is_song)?, first_string(of, 2).into()))
}

/// Songs are sometimes named by the 16 bytes behind their id.
fn base62(gid: &[u8]) -> Option<String> {
    const DIGITS: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut n = u128::from_be_bytes(gid.try_into().ok()?);
    let mut out = [b'0'; 22];
    for digit in out.iter_mut().rev() {
        *digit = DIGITS[(n % 62) as usize];
        n /= 62;
    }
    String::from_utf8(out.into()).ok()
}

/// The volume another device sets on us, from 0 to 1.
pub fn read_volume(payload: &Payload) -> Option<f32> {
    let volume = match payload {
        Payload::Json(v) => Some(field(v, "volume")).filter(|v| !v.is_null()).map(number)?,
        // `SetVolumeCommand` in librespot's `connect.proto`. Zero is left out on the wire.
        Payload::Bytes(b) => first_varint(&decode_fields(b).ok()?, 1).unwrap_or(0),
    };
    Some((volume as f32 / FULL).min(1.0))
}

pub fn send(me: &str, to: &str, command: Value) -> Call {
    let path = format!("/connect-state/v1/player/command/from/{me}/to/{to}");
    let mut command = command;
    command["logging_params"] = json!({ "device_identifier": me });
    Call { method: HttpMethod::Post, path, body: Some(json!({ "command": command })), connection: None }
}

/// Gives a command to the Jam, which passes it on to everybody in it. Source: `docs/spec/jam.md` section 6.
pub fn send_to_jam(me: &str, session: &str, command: Value) -> Call {
    let path = format!("/social-connect/v2/sessions/{session}/commands/from/{me}");
    Call { method: HttpMethod::Post, path, body: Some(json!({ "command": command })), connection: None }
}

pub fn send_volume(me: &str, to: &str, volume: f32) -> Call {
    let path = format!("/connect-state/v1/connect/volume/from/{me}/to/{to}");
    let volume = (volume.clamp(0.0, 1.0) * FULL).round() as u32;
    Call { method: HttpMethod::Put, path, body: Some(json!({ "volume": volume })), connection: None }
}

/// Moves playback between two devices. `from` and `to` are the same to fetch it from whoever has it.
pub fn send_transfer(from: &str, to: &str, play: Option<bool>) -> Call {
    let paused = match play {
        None => "restore",
        Some(true) => "resume",
        Some(false) => "pause",
    };
    let path = format!("/connect-state/v1/connect/transfer/from/{from}/to/{to}");
    let body = json!({ "transfer_options": { "restore_paused": paused } });
    Call { method: HttpMethod::Post, path, body: Some(body), connection: None }
}

/// Makes a device forget this account.
pub fn send_logout(me: &str, to: &str) -> Call {
    let path = format!("/connect-state/v1/connect/logout/from/{me}/to/{to}");
    Call { method: HttpMethod::Post, path, body: None, connection: None }
}

/// What the other device is told, in this order. Volume and transfers have requests of their own. `None` when it
/// cannot be done.
pub fn words(command: &Command, remote: &Remote) -> Option<Vec<Value>> {
    let one = |v: Value| Some(vec![v]);
    let set = |options: Value| {
        let flags = options.as_object()?;
        if remote.device.sets_options {
            let mut v = options.clone();
            v["endpoint"] = "set_options".into();
            return Some(vec![v]);
        }
        // Older devices take one flag at a time and no speed.
        let of =
            |(k, v): (&String, &Value)| v.is_boolean().then(|| json!({ "endpoint": format!("set_{k}"), "value": v }));
        // *Repeat one* implies *repeat*, so the narrower flag goes first.
        flags.iter().rev().map(of).collect()
    };
    match command {
        Command::Resume => one(json!({ "endpoint": "resume" })),
        Command::Pause => one(json!({ "endpoint": "pause" })),
        Command::Next => one(json!({ "endpoint": "skip_next" })),
        Command::Previous => one(json!({ "endpoint": "skip_prev" })),
        Command::SeekTo(ms) => one(json!({ "endpoint": "seek_to", "value": ms, "position": ms })),
        Command::SetShuffle(s) => set(json!({ "shuffling_context": *s != Shuffle::Off })),
        Command::SetRepeat(r) => {
            let (context, track) = repeat_flags(*r);
            set(json!({ "repeating_context": context, "repeating_track": track }))
        }
        Command::SetSpeed(s) => set(json!({ "playback_speed": s })),
        Command::PlayContext { uri, start, shuffle } => {
            let mut v = json!({
                "endpoint": "play",
                "context": { "uri": uri.as_str(), "url": format!("context://{}", uri.as_str()) },
                "play_origin": { "feature_identifier": "gravify" },
                "options": { "license": "on-demand", "skip_to": {}, "player_options_override": {} }
            });
            match start {
                Some(StartAt::Uid(uid)) => v["options"]["skip_to"]["track_uid"] = (&**uid).into(),
                Some(StartAt::Item(uri)) => v["options"]["skip_to"]["track_uri"] = uri.as_str().into(),
                Some(StartAt::Index(i)) => v["options"]["skip_to"]["track_index"] = (*i).into(),
                None => {}
            }
            if let Some(s) = shuffle {
                v["options"]["player_options_override"]["shuffling_context"] = (*s != Shuffle::Off).into();
            }
            one(v)
        }
        Command::PlayItems { context, items, start, shuffle } => {
            let songs: Vec<Value> = items.iter().map(|u| json!({ "uri": u.as_str() })).collect();
            let mut v = json!({
                "endpoint": "play",
                "context": { "pages": [{ "tracks": songs }] },
                "play_origin": { "feature_identifier": "gravify" },
                "options": { "license": "on-demand", "skip_to": { "track_index": start } }
            });
            if let Some(s) = shuffle {
                v["options"]["player_options_override"] = json!({ "shuffling_context": *s != Shuffle::Off });
            }
            if let Some(uri) = context {
                v["context"]["uri"] = uri.as_str().into();
                v["context"]["url"] = format!("context://{}", uri.as_str()).into();
            }
            one(v)
        }
        Command::PlayQueued(uid) => {
            let song = &remote.player.next[place(&remote.player.next, uid)?];
            one(json!({ "endpoint": "skip_next", "track": song.raw }))
        }
        Command::AddToQueue(items) if items.len() == 1 => {
            one(json!({ "endpoint": "add_to_queue", "track": { "uri": items[0].as_str() } }))
        }
        Command::AddToQueue(_)
        | Command::InsertIntoQueue { .. }
        | Command::RemoveFromQueue(_)
        | Command::MoveInQueue { .. }
        | Command::ClearQueue => one(new_queue(command, remote)?),
        // Volume and transfers go another way, a Jam starts here only.
        Command::StartJam | Command::SetVolume(_) | Command::TransferTo { .. } => None,
    }
}

/// Every change of the queue sends all rows back. Rules as in the official client, module `18163`: a row that is put
/// in front of a queued one is queued too.
fn new_queue(command: &Command, remote: &Remote) -> Option<Value> {
    let songs = &remote.player.next;
    let mut rows: Vec<Value> = songs.iter().map(|s| s.raw.clone()).collect();
    let is_queued = |v: &Value| field(v, "provider").as_str() == Some("queue");
    let behind_queue = |rows: &[Value]| rows.iter().rposition(is_queued).map_or(0, |i| i + 1);
    let new = |uri: &Uri, queued: bool| {
        json!({
            "uri": uri.as_str(), "provider": if queued { "queue" } else { "context" },
            "metadata": { "is_queued": queued.to_string() }
        })
    };
    match command {
        Command::AddToQueue(items) => {
            let at = behind_queue(&rows);
            rows.splice(at..at, items.iter().map(|u| new(u, true)));
        }
        Command::InsertIntoQueue { items, before } => {
            let (at, queued) = match before {
                Some(uid) => {
                    let at = place(songs, uid)?;
                    (at, is_queued(&rows[at]))
                }
                None => (behind_queue(&rows), true),
            };
            rows.splice(at..at, items.iter().map(|u| new(u, queued)));
        }
        Command::RemoveFromQueue(uids) => {
            let mut gone: Vec<usize> = uids.iter().filter_map(|uid| place(songs, uid)).collect();
            gone.sort_unstable();
            gone.dedup();
            for i in gone.into_iter().rev() {
                rows.remove(i);
            }
        }
        Command::MoveInQueue { uid, before } => {
            let from = place(songs, uid)?;
            let target = match before {
                Some(b) => Some(place(songs, b)?),
                None => None,
            };
            if target == Some(from) {
                return None;
            }
            let queued = target.is_none_or(|t| is_queued(&rows[t]));
            let mut moved = rows.remove(from);
            if queued {
                moved["provider"] = "queue".into();
                if !moved["metadata"].is_object() {
                    moved["metadata"] = json!({});
                }
                moved["metadata"]["is_queued"] = "true".into();
            }
            let at = match target {
                Some(t) => t - usize::from(from < t),
                None => behind_queue(&rows),
            };
            rows.insert(at, moved);
        }
        Command::ClearQueue => rows.retain(|r| !is_queued(r)),
        _ => return None,
    }
    let prev: Vec<&Value> = remote.player.prev.iter().map(|s| &s.raw).collect();
    let revision = &remote.player.queue_revision;
    Some(json!({ "endpoint": "set_queue", "next_tracks": rows, "prev_tracks": prev, "queue_revision": revision }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::cluster::tests::playing_on;
    use super::super::cluster::Cluster;
    use super::*;
    use gravify_api::wire::{write_bytes_field, write_string_field, write_tag, write_varint_field};

    fn remote() -> Remote {
        let c = Cluster::read(&playing_on("them")).unwrap();
        Remote { device: c.device("them").unwrap().clone(), player: c.player }
    }

    fn track(uri: &str, uid: &str) -> Vec<u8> {
        let mut b = Vec::new();
        write_string_field(&mut b, 1, uri);
        write_string_field(&mut b, 2, uid);
        b
    }

    fn nested(parts: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut b = Vec::new();
        for (n, part) in parts {
            write_bytes_field(&mut b, *n, part);
        }
        b
    }

    pub fn transfer_state(paused: bool, from_queue: bool) -> Vec<u8> {
        let mut settings = Vec::new();
        write_varint_field(&mut settings, 1, 1);
        write_varint_field(&mut settings, 2, 1);
        let mut playback = Vec::new();
        write_varint_field(&mut playback, 1, 990_000);
        write_varint_field(&mut playback, 2, 20_000);
        write_tag(&mut playback, 3, 1);
        playback.extend(2.0f64.to_le_bytes());
        write_varint_field(&mut playback, 4, u64::from(paused));
        write_bytes_field(&mut playback, 5, &track("spotify:track:a", if from_queue { "q7" } else { "u3" }));
        let context = nested(&[(1, b"spotify:playlist:p".to_vec()), (5, nested(&[(4, track("spotify:track:z", ""))]))]);
        let session = nested(&[(2, context), (3, b"u3".to_vec())]);
        let mut queue = nested(&[(1, track("spotify:track:x", "q8")), (1, track("spotify:track:y", "q9"))]);
        write_varint_field(&mut queue, 2, u64::from(from_queue));
        nested(&[(1, settings), (2, playback), (3, session), (4, queue)])
    }

    fn taken(state: &[u8], options: Value) -> Handover {
        let command = json!({ "endpoint": "transfer", "data": BASE64.encode(state), "options": options });
        match read(&command, 1_000_000) {
            Some(Order::Take(h)) => *h,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn simple_orders_are_read() {
        let order = |v: Value| read(&v, 0);
        let command = |c| Some(Order::Command(c));
        assert_eq!(order(json!({"endpoint": "pause"})), command(Command::Pause));
        assert_eq!(order(json!({"endpoint": "resume"})), command(Command::Resume));
        assert_eq!(order(json!({"endpoint": "skip_prev"})), command(Command::Previous));
        assert_eq!(order(json!({"endpoint": "skip_next"})), command(Command::Next));
        assert_eq!(order(json!({"endpoint": "seek_to", "value": 5, "position": 5})), command(Command::SeekTo(5)));
        assert_eq!(order(json!({"endpoint": "seek_to"})), None);
        let attributed =
            json!({"endpoint":"add_to_queue","track":{"uri":"spotify:track:a","metadata":{"queued_by":"guest"}}});
        assert!(
            matches!(order(attributed),Some(Order::AddAttributed(item)) if item.queued_by.as_deref()==Some("guest"))
        );
        let add = json!({"endpoint": "add_to_queue", "track": {"uri": "spotify:track:a"}});
        assert_eq!(order(add), command(Command::AddToQueue([Uri::track("a")].into())));
        let jump = json!({"endpoint": "skip_next", "track": {"uri": "spotify:track:a", "uid": "u"}});
        assert_eq!(order(jump), Some(Order::Jump { uid: "u".into(), uri: Some(Uri::track("a")) }));
        assert_eq!(
            order(json!({"endpoint": "set_shuffling_context", "value": true})),
            Some(options(Some(true), None, None))
        );
        assert_eq!(
            order(json!({"endpoint": "set_repeating_track", "value": false})),
            Some(options(None, None, Some(false)))
        );
        let several = json!({"endpoint": "set_options", "repeating_context": true, "playback_speed": 1.5});
        let want = Order::Options { shuffle: None, context: Some(true), track: None, speed: Some(1.5) };
        assert_eq!(order(several), Some(want));
        for v in [json!({}), json!({"endpoint": "dance"}), json!({"endpoint": "transfer", "data": "#"}), json!(null)] {
            assert_eq!(order(v), None);
        }
    }

    #[test]
    fn a_queue_from_outside_keeps_only_songs() {
        let v = json!({"endpoint": "set_queue", "next_tracks": [
            {"uri": "spotify:track:q", "uid": "1", "provider": "queue"}, {"uri": "spotify:delimiter"},
            {"uri": "spotify:track:c", "provider": "context"}
        ]});
        let Some(Order::Coming(rows)) = read(&v, 0) else { panic!() };
        let seen: Vec<_> = rows.iter().map(|r| (r.uri.id(), &*r.uid, r.from)).collect();
        assert_eq!(seen, [("q", "1", From::Queue), ("c", "", From::Context)]);
    }

    #[test]
    fn play_names_a_context_or_the_songs() {
        let v = json!({"endpoint": "play", "context": {"uri": "spotify:album:l", "pages": [{"page_url": "hm://x", "tracks": [{"uri": "spotify:track:a"}]}]},
            "options": {"skip_to": {"track_uri": "spotify:track:a"}, "seek_to": 700, "initially_paused": true,
                "player_options_override": {"shuffling_context": false, "repeating_track": true}}});
        let Some(Order::Take(h)) = read(&v, 0) else { panic!() };
        assert_eq!(
            (h.context, h.songs.len(), h.start),
            (Some(Uri::album("l")), 0, Some(StartAt::Item(Uri::track("a"))))
        );
        assert_eq!((h.position_ms, h.play, h.shuffle, h.repeat), (700, false, Some(Shuffle::Off), Some(Repeat::Track)));
        let v = json!({"endpoint": "play", "context": {"pages": [{"tracks": [{"uri": "spotify:track:a", "uid": "1"}, {"uri": "spotify:track:b"}]}]},
            "options": {"skip_to": {"track_index": 1}}});
        let Some(Order::Take(h)) = read(&v, 0) else { panic!() };
        assert_eq!(h.songs, [(Uri::track("a"), Some("1".into())), (Uri::track("b"), None)]);
        assert_eq!((h.context, h.start, h.play, h.repeat), (None, Some(StartAt::Index(1)), true, None));
        assert_eq!(read(&json!({"endpoint": "play", "context": {}}), 0), None);
    }

    #[test]
    fn playback_that_is_handed_over_goes_on_where_it_is_by_now() {
        let h = taken(&transfer_state(false, false), json!({}));
        assert_eq!((h.context.clone(), h.songs.len()), (Some(Uri::playlist("p")), 0));
        assert_eq!((h.start.clone(), h.item.clone()), (Some(StartAt::Uid("u3".into())), Some(Uri::track("a"))));
        assert_eq!((h.position_ms, h.play), (40_000, true), "ten seconds at double speed");
        assert_eq!((h.shuffle, h.repeat), (Some(Shuffle::On), Some(Repeat::Context)));
        assert_eq!(h.queued, Some(vec![Uri::track("x"), Uri::track("y")]));
        let h = taken(&transfer_state(true, false), json!({}));
        assert_eq!((h.position_ms, h.play), (20_000, false));
        assert!(taken(&transfer_state(true, false), json!({"restore_paused": "resume"})).play);
        assert!(!taken(&transfer_state(false, false), json!({"restore_paused": "pause"})).play);
        assert_eq!(taken(&transfer_state(false, false), json!({"restore_position": "last_known"})).position_ms, 20_000);
        assert_eq!(taken(&transfer_state(false, false), json!({"restore_position": "beginning"})).position_ms, 0);
        assert!(taken(&transfer_state(false, true), json!({})).from_queue);
    }

    #[test]
    fn a_song_can_be_named_by_its_bytes() {
        assert_eq!(base62(&[0; 16]).unwrap(), "0".repeat(22));
        assert_eq!(base62(&[0xff; 16]).unwrap(), "7N42dgm5tFLK9N8MT7fHC7");
        assert_eq!(base62(&[1; 3]), None);
    }

    #[test]
    fn volume_comes_as_a_message_or_as_json() {
        let mut b = Vec::new();
        write_varint_field(&mut b, 1, 65535);
        assert_eq!(read_volume(&Payload::Bytes(b)), Some(1.0));
        assert_eq!(read_volume(&Payload::Bytes(Vec::new())), Some(0.0));
        assert_eq!(read_volume(&Payload::Json(json!({"volume": 0}))), Some(0.0));
        assert_eq!(read_volume(&Payload::Json(json!({}))), None);
    }

    #[test]
    fn options_go_together_or_one_by_one() {
        let mut r = remote();
        let track = Command::SetRepeat(Repeat::Track);
        let both = json!({"endpoint": "set_options", "repeating_context": true, "repeating_track": true});
        assert_eq!(words(&track, &r), Some(vec![both]));
        r.device.sets_options = false;
        let one = |k: &str| json!({"endpoint": format!("set_repeating_{k}"), "value": true});
        assert_eq!(words(&track, &r), Some(vec![one("track"), one("context")]));
        assert_eq!(words(&Command::SetSpeed(1.5), &r), None);
    }

    #[test]
    fn flags_that_come_one_by_one_lead_to_the_same_repeat() {
        let all = [Repeat::Off, Repeat::Context, Repeat::Track];
        let mut r = remote();
        r.device.sets_options = false;
        for from in all {
            for to in all {
                let mut now = from;
                for v in words(&Command::SetRepeat(to), &r).unwrap() {
                    let [Command::SetRepeat(next)] = set(&read(&v, 0).unwrap(), now)[..] else { panic!() };
                    now = next;
                }
                assert_eq!(now, to, "from {from:?}");
            }
        }
        let order = Order::Options { shuffle: Some(true), context: None, track: None, speed: Some(1.5) };
        assert_eq!(set(&order, Repeat::Off), [Command::SetShuffle(Shuffle::On), Command::SetSpeed(1.5)]);
    }

    #[test]
    fn playing_and_skipping_are_said_as_the_other_side_reads_them() {
        let r = remote();
        let say = |c: Command| words(&c, &r).unwrap().remove(0);
        let start = Some(StartAt::Uid("u4".into()));
        let v = say(Command::PlayContext { uri: Uri::playlist("p"), start: start.clone(), shuffle: Some(Shuffle::On) });
        let Some(Order::Take(h)) = read(&v, 0) else { panic!() };
        assert_eq!((h.context, h.start, h.shuffle), (Some(Uri::playlist("p")), start, Some(Shuffle::On)));
        let items = [Uri::track("a"), Uri::track("b")].into();
        let v =
            say(Command::PlayItems { context: Some(Uri::album("l")), items, start: 1, shuffle: Some(Shuffle::Off) });
        let Some(Order::Take(h)) = read(&v, 0) else { panic!() };
        assert_eq!((h.songs.len(), h.start, h.shuffle), (2, Some(StartAt::Index(1)), Some(Shuffle::Off)));
        let row = r.queue(&|_| None).upcoming[1].uid.clone();
        assert_eq!(say(Command::PlayQueued(row))["track"], r.player.next[1].raw);
        assert_eq!(words(&Command::PlayQueued("gone".into()), &r), None);
    }

    fn rows_after(command: Command, r: &Remote) -> Vec<String> {
        let v = words(&command, r).unwrap().remove(0);
        assert_eq!((v["endpoint"].as_str(), v["queue_revision"].as_str()), (Some("set_queue"), Some("7")));
        assert_eq!(v["prev_tracks"].as_array().unwrap().len(), 2);
        let row = |v: &Value| {
            let id = v["uri"].as_str().unwrap().rsplit(':').next().unwrap().to_owned();
            if v["provider"] == "queue" {
                id + "+"
            } else {
                id
            }
        };
        v["next_tracks"].as_array().unwrap().iter().map(row).collect()
    }

    #[test]
    fn changing_the_queue_sends_every_row_back() {
        let r = remote();
        let shown = r.queue(&|_| None).upcoming;
        let uid = |i: usize| Some(shown[i].uid.clone());
        let rest = ["b", "delimiter", "b", "r", "again", "delimiter", "a"];
        let with = |first: &[&str]| -> Vec<String> { first.iter().chain(&rest).map(|s| s.to_string()).collect() };
        let two = || [Uri::track("m"), Uri::track("n")].into();
        assert_eq!(rows_after(Command::AddToQueue(two()), &r), with(&["q+", "m+", "n+"]));
        let insert = |before| Command::InsertIntoQueue { items: two(), before };
        assert_eq!(rows_after(insert(uid(0)), &r), with(&["m+", "n+", "q+"]));
        assert_eq!(rows_after(insert(uid(1)), &r), with(&["q+", "m", "n"]));
        assert_eq!(rows_after(Command::ClearQueue, &r), with(&[]));
        let gone = Command::RemoveFromQueue([uid(0).unwrap(), uid(2).unwrap(), "x".into()].into());
        assert_eq!(rows_after(gone, &r), ["b", "delimiter", "r", "again", "delimiter", "a"]);
        let shift = |i: usize, before| Command::MoveInQueue { uid: uid(i).unwrap(), before };
        let moved = ["r+", "q+", "b", "delimiter", "b", "again", "delimiter", "a"];
        assert_eq!(rows_after(shift(3, uid(0)), &r), moved, "in front of a queued row it is queued");
        let moved = ["b", "delimiter", "b", "q+", "r", "again", "delimiter", "a"];
        assert_eq!(rows_after(shift(0, uid(3)), &r), moved);
        assert_eq!(words(&shift(0, uid(0)), &r), None);
    }
}
