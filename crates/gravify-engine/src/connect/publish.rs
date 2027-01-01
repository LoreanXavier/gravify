//! What we tell Spotify about ourselves, and how often.

use super::cluster::{Info, FULL};
use super::command::repeat_flags;
use super::net::Refused;
use gravify_model::{PlaylistItemContent, Uri, UriKind};
use gravify_state::player::Allowed;
use gravify_state::{PlayingKind, Queue, QueueRow, QueueSource, Report, Shuffle};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;

pub const VOLUME_STEPS: u32 = 64;
/// How many past songs others are told. All coming ones that our own queue shows are sent.
const PAST: usize = 10;

/// Changes that come together are sent together.
const COLLECT_MS: u64 = 100;
/// The shortest time between two reports.
const GAP_MS: u64 = 1000;
const LONGEST_REST_MS: u64 = 120_000;
/// So many jumps in a song are told at once. After that only one every [`JUMP_MS`], because a part of a song that is
/// repeated jumps every few seconds, for hours.
const JUMPS: u64 = 10;
const JUMP_MS: u64 = 10_000;

/// When the next report may go out.
#[derive(Debug, Default)]
pub struct Pace {
    due: Option<u64>,
    sent: Option<u64>,
    /// Nothing is sent before this. Set after a failure.
    rest_until: u64,
    failed: u32,
    /// When all jumps so far would have been told with [`JUMP_MS`] between them.
    jumps_until: u64,
}

impl Pace {
    pub fn ask(&mut self, now: u64) {
        let after_last = self.sent.map_or(0, |s| s + GAP_MS);
        let at = (now + COLLECT_MS).max(after_last).max(self.rest_until);
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Only the place in the song is another one.
    pub fn ask_for_jump(&mut self, now: u64) {
        let free = (self.jumps_until.max(now) + JUMP_MS).saturating_sub(JUMPS * JUMP_MS);
        if free <= now {
            self.jumps_until = self.jumps_until.max(now) + JUMP_MS;
            return self.ask(now);
        }
        // What is due then tells where it is by then, so the jumps until then need nothing of their own.
        if self.due.is_none() {
            self.jumps_until += JUMP_MS;
            self.due = Some(free.max(self.rest_until));
        }
    }

    /// Without waiting for more changes. A failure still has to be sat out.
    pub fn ask_now(&mut self, now: u64) {
        self.due = Some(now.max(self.rest_until));
    }

    pub fn due(&self) -> Option<u64> {
        self.due
    }

    pub fn take(&mut self, now: u64) -> bool {
        let go = self.due.is_some_and(|due| due <= now);
        if go {
            (self.due, self.sent) = (None, Some(now));
        }
        go
    }

    pub fn forget(&mut self) {
        self.due = None;
    }

    pub fn worked(&mut self) {
        self.failed = 0;
    }

    /// A report did not arrive. It is sent again after a while that grows with every failure.
    pub fn failed(&mut self, why: &Refused, now: u64) {
        let grown = (2000 << self.failed.min(16)).min(LONGEST_REST_MS);
        self.failed += 1;
        let asked = why.retry_after.map_or(0, |d| d.as_millis() as u64);
        let least = if why.wants_rest() { 30_000 } else { 0 };
        self.rest_until = now + grown.max(asked).max(least);
        self.due = Some(self.rest_until);
    }
}

/// The id of this installation, made once.
pub fn device_id(folder: &Path) -> String {
    let file = folder.join("device_id");
    let known = std::fs::read_to_string(&file).unwrap_or_default();
    let known = known.trim();
    if known.len() == 40 && known.bytes().all(|b| b.is_ascii_hexdigit()) {
        return known.to_owned();
    }
    let new = gravify_api::transport::live::generate_device_id();
    let _ = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, &new));
    new
}

pub fn device_name(computer: Option<&str>) -> String {
    match computer.map(str::trim).filter(|c| !c.is_empty()) {
        Some(computer) => format!("gravify ({computer})"),
        None => "gravify".into(),
    }
}

/// How we look before Spotify has told us what it made of it.
pub fn describe(id: &str, name: &str) -> Info {
    Info {
        id: id.into(),
        name: name.into(),
        kind: "COMPUTER".into(),
        can_play: true,
        controllable: true,
        sets_options: true,
        ..Info::default()
    }
}

fn device_info(me: &Info) -> Value {
    json!({
        "can_play": true,
        "volume": me.volume,
        "name": &*me.name,
        "device_id": &*me.id,
        "device_type": &*me.kind,
        "client_id": gravify_api::SPOTIFY_CLIENT_ID,
        "brand": "gravify",
        "model": "PC desktop",
        "device_software_version": concat!("gravify/", env!("CARGO_PKG_VERSION")),
        "spirc_version": "3.2.6",
        "is_private_session": me.private,
        "capabilities": {
            "can_be_player": true,
            "is_controllable": true,
            "is_observable": true,
            "command_acks": true,
            "gaia_eq_connect_id": true,
            "needs_full_player_state": true,
            "volume_steps": VOLUME_STEPS,
            "supported_types": ["audio/track", "audio/episode"],
            "supports_command_request": true,
            "supports_transfer_command": true,
            "supports_set_options_command": true,
            "supports_playlist_v2": true,
            "supports_gzip_pushes": true
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NewConnection,
    PlayerStateChanged,
    VolumeChanged,
    PrivateSessionChanged,
}

impl Reason {
    fn word(self) -> &'static str {
        match self {
            Self::NewConnection => "NEW_CONNECTION",
            Self::PlayerStateChanged => "PLAYER_STATE_CHANGED",
            Self::VolumeChanged => "VOLUME_CHANGED",
            Self::PrivateSessionChanged => "PRIVATE_SESSION_CHANGED",
        }
    }
}

/// Our player as the engine told it last.
#[derive(Clone, Debug, Default)]
pub struct Ours {
    pub report: Report,
    pub queue: Queue,
    /// When `report` was right, by our clock.
    pub at_ms: u64,
    /// 0-based index of the current item in the context.
    pub context_index: u32,
    /// Monotonic counter of deck track starts, so repeating the same track rotates `playback_id`.
    pub starts: u64,
}

impl Ours {
    /// Whether it is another place in the same song and nothing else.
    pub fn only_jumps_to(&self, other: &Self) -> bool {
        let place = Report { position_ms: self.report.position_ms, ..other.report.clone() };
        self.report == place && self.says_the_same_but_place(other)
    }

    /// Whether others would see no difference.
    pub fn says_the_same(&self, other: &Self) -> bool {
        self.report == other.report && self.at_ms == other.at_ms && self.says_the_same_but_place(other)
    }

    fn says_the_same_but_place(&self, other: &Self) -> bool {
        let rows = |a: &[QueueRow], b: &[QueueRow]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.uid == b.uid && a.source == b.source)
        };
        let (a, b) = (&self.queue, &other.queue);
        self.context_index == other.context_index
            && self.starts == other.starts
            && a.current_source == b.current_source
            && rows(&a.upcoming, &b.upcoming)
            && rows(a.history.as_deref().unwrap_or_default(), b.history.as_deref().unwrap_or_default())
    }
}

pub struct Statement<'a> {
    pub me: &'a Info,
    pub reason: Reason,
    pub message_id: u32,
    /// Set while we are the device that plays.
    pub ours: Option<&'a Ours>,
    /// Spotify's clock minus ours.
    pub clock: i64,
    pub now_ms: u64,
    pub started_ms: Option<u64>,
    /// Who sent the last command, and its number.
    pub last_command: Option<&'a (String, u64)>,
    pub session: &'a str,
    pub playback_id: &'a str,
}

fn server(ms: u64, clock: i64) -> u64 {
    ms.saturating_add_signed(clock)
}

pub fn body(r: &Statement) -> Value {
    let mut v = json!({
        "member_type": "CONNECT_STATE",
        "put_state_reason": r.reason.word(),
        "message_id": r.message_id,
        "is_active": r.ours.is_some(),
        "client_side_timestamp": server(r.now_ms, r.clock).to_string(),
        "device": { "device_info": device_info(r.me) }
    });
    if let Some((from, id)) = r.last_command {
        v["last_command_sent_by_device_id"] = from.as_str().into();
        v["last_command_message_id"] = (*id).into();
    }
    if let Some(ours) = r.ours {
        v["device"]["player_state"] = player_state(ours, r.now_ms, r.clock, r.session, r.playback_id);
        if let Some(started) = r.started_ms {
            v["started_playing_at"] = server(started, r.clock).to_string().into();
            v["has_been_playing_for_ms"] = r.now_ms.saturating_sub(started).to_string().into();
        }
    }
    v
}

fn restrictions(a: &Allowed, playing: bool) -> Value {
    let mut v = Map::new();
    let mut refuse = |refused: bool, what: &str, why: &str| {
        if refused {
            v.insert(format!("disallow_{what}_reasons"), json!([why]));
        }
    };
    refuse(!playing, "pausing", "already_paused");
    refuse(playing, "resuming", "not_paused");
    refuse(!a.previous, "skipping_prev", "no_prev_track");
    refuse(!a.next, "skipping_next", "no_next_track");
    refuse(!a.seek, "seeking", "not_supported_by_content_type");
    refuse(!a.shuffle, "toggling_shuffle", "autoplay");
    refuse(!a.repeat_context, "toggling_repeat_context", "autoplay");
    refuse(!a.repeat_track, "toggling_repeat_track", "autoplay");
    refuse(!a.speed, "setting_playback_speed", "not_supported_by_content_type");
    refuse(!a.queue, "set_queue", "not_playing_context");
    refuse(!a.queue, "add_to_queue", "not_playing_context");
    Value::Object(v)
}

fn metadata(item: &PlaylistItemContent, context: Option<&Uri>, queued: bool, kind: PlayingKind) -> Map<String, Value> {
    let mut m = Map::new();
    let mut say = |key: &str, value: &str| {
        if !value.is_empty() {
            m.insert(key.into(), value.into());
        }
    };
    if let Some(context) = context {
        say("context_uri", context.as_str());
    }
    if queued {
        say("is_queued", "true");
    }
    let media_type = if kind == PlayingKind::Video { "video" } else { "audio" };
    say("media.type", media_type);
    say("track_player", media_type);
    let (images, duration) = match item {
        PlaylistItemContent::Track(t) => {
            say("title", &t.name);
            if let Some(album) = &t.album {
                say("album_title", &album.name);
                say("album_uri", album.uri.as_str());
            }
            for (n, artist) in t.artists.iter().take(10).enumerate() {
                let behind = if n == 0 { String::new() } else { format!(":{n}") };
                say(&format!("artist_name{behind}"), &artist.name);
                say(&format!("artist_uri{behind}"), artist.uri.as_str());
            }
            (&t.images, t.duration_ms)
        }
        PlaylistItemContent::Episode(e) => {
            say("title", &e.name);
            say("album_title", &e.show_name);
            (&e.images, e.duration_ms)
        }
    };
    for image in images.sources.iter() {
        let Some(id) = image.url.strip_prefix("https://i.scdn.co/image/") else { continue };
        let key = match image.width.unwrap_or(0) {
            1..=100 => "image_small_url",
            101..=400 => "image_url",
            _ => "image_large_url",
        };
        say(key, &format!("spotify:image:{id}"));
    }
    if duration > 0 {
        say("duration", &duration.to_string());
    }
    m
}

pub(crate) fn provider(source: QueueSource) -> &'static str {
    match source {
        QueueSource::User => "queue",
        // Other devices play a suggestion like a song of the list.
        QueueSource::Context | QueueSource::Suggestion => "context",
        QueueSource::Autoplay => "autoplay",
    }
}

/// Coming rows are sent without names, as the official client does. Whoever shows them looks the names up.
fn row(row: &QueueRow, context: Option<&Uri>) -> Value {
    let mut about = Map::new();
    if let Some(by) = &row.queued_by {
        about.insert("queued_by".into(), by.as_ref().into());
    }
    if let Some(context) = context {
        about.insert("context_uri".into(), context.as_str().into());
    }
    if row.source == QueueSource::User {
        about.insert("is_queued".into(), "true".into());
    }
    json!({ "uri": row.item.uri().as_str(), "uid": &*row.uid, "provider": provider(row.source), "metadata": about })
}

/// Where the song is and when, both of the moment the report goes out. A report waits up to a second for its turn, and
/// one about the queue comes long after the start of the song. Some who read it, like Discord clients, take the
/// position for the current one, whatever its time says.
fn place(ours: &Ours, now: u64) -> (u64, u64) {
    let r = &ours.report;
    if !r.is_playing {
        return (r.position_ms, ours.at_ms);
    }
    let speed = if r.is_buffering { 0.0 } else { f64::from(r.speed) };
    let position = r.position_ms + (now.saturating_sub(ours.at_ms) as f64 * speed) as u64;
    let end = if r.duration_ms > 0 { r.duration_ms.max(r.position_ms) } else { u64::MAX };
    (position.min(end), now.max(ours.at_ms))
}

pub(super) fn player_state(ours: &Ours, now: u64, clock: i64, session: &str, playback_id: &str) -> Value {
    let (r, q) = (&ours.report, &ours.queue);
    let (position_ms, at_ms) = place(ours, now);
    let context = r
        .context
        .as_ref()
        .map(|c| &c.uri)
        .filter(|u| u.kind() != UriKind::Local)
        .or_else(|| r.playing.as_ref().map(|p| p.item.uri()).filter(|u| u.kind() != UriKind::Local));
    let (repeating_context, repeating_track) = repeat_flags(r.repeat);
    let mut v = json!({
        "timestamp": server(at_ms, clock).to_string(),
        "position_as_of_timestamp": position_ms.to_string(),
        "position": position_ms.to_string(),
        "duration": r.duration_ms.to_string(),
        "playback_speed": if r.is_playing { f64::from(r.speed) } else { 0.0 },
        // Pausing does not end playback: a paused player counts as playing for Connect.
        "is_playing": r.playing.is_some(),
        "is_paused": r.playing.is_some() && !r.is_playing,
        "is_buffering": r.is_buffering,
        "is_system_initiated": false,
        "session_id": session,
        "play_origin": { "feature_identifier": "gravify" },
        "index": {
            "page": 0,
            "track": ours.context_index
        },
        "options": {
            "shuffling_context": r.shuffle != Shuffle::Off,
            "repeating_context": repeating_context,
            "repeating_track": repeating_track
        },
        "restrictions": restrictions(&r.allowed, r.is_playing),
        "next_tracks": q.upcoming.iter().map(|r| row(r, context)).collect::<Vec<_>>(),
        "prev_tracks": q.history.iter().flat_map(|h| h.iter().take(PAST).rev()).map(|r| row(r, context)).collect::<Vec<_>>(),
        "queue_revision": revision(q)
    });
    if let Some(c) = &r.context {
        if c.uri.kind() != UriKind::Local {
            v["context_uri"] = c.uri.as_str().into();
            v["context_url"] = format!("context://{}", c.uri.as_str()).into();
            let mut cm = Map::new();
            cm.insert("uri".into(), c.uri.as_str().into());
            if !c.name.is_empty() {
                cm.insert("context_description".into(), (&*c.name).into());
            }
            v["context_metadata"] = Value::Object(cm);
        }
    } else if let Some(ctx) = context {
        v["context_uri"] = ctx.as_str().into();
        v["context_url"] = format!("context://{}", ctx.as_str()).into();
        v["context_metadata"] = json!({ "uri": ctx.as_str() });
    }
    if let Some(p) = &r.playing {
        let mut track = json!({
            "uri": p.item.uri().as_str(),
            "uid": &*p.uid,
            "provider": provider(q.current_source),
            "metadata": metadata(&p.item, context, q.current_source == QueueSource::User, p.kind)
        });
        if let PlaylistItemContent::Track(t) = &p.item {
            if let Some(album) = &t.album {
                if !album.uri.as_str().is_empty() {
                    track["album_uri"] = album.uri.as_str().into();
                }
            }
            if let Some(artist) = t.artists.first() {
                if !artist.uri.as_str().is_empty() {
                    track["artist_uri"] = artist.uri.as_str().into();
                }
            }
        }
        v["track"] = track;
        v["playback_id"] = playback_id.into();
        v["logical_playback_identifier"] = playback_id.into();
    }
    v
}

fn hash(v: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Changes whenever the coming rows do. It is a number in the official client.
fn revision(q: &Queue) -> String {
    hash(&q.upcoming.iter().map(|r| &r.uid).collect::<Vec<&Arc<str>>>()).to_string()
}

pub fn wire_volume(volume: f32) -> u32 {
    (volume.clamp(0.0, 1.0) * FULL).round() as u32
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::cluster::{Cluster, Remote};
    use super::*;
    use gravify_model::{AlbumRef, ArtistRef, Image, ImageSet, Track};
    use gravify_state::player::{Context, Playing};
    use gravify_state::{PlayingKind, Repeat};
    use std::time::Duration;

    pub fn ours(playing: bool) -> Ours {
        let track = |id: &str| {
            PlaylistItemContent::Track(Box::new(Track {
                uri: Uri::track(id),
                name: id.to_uppercase().into(),
                artists: [ArtistRef { uri: Uri::artist("x"), name: "X".into() }].into(),
                album: Some(AlbumRef { uri: Uri::album("l"), name: "L".into() }),
                images: ImageSet::from_vec(vec![Image::new("https://i.scdn.co/image/ab", Some(300), Some(300))]),
                duration_ms: 200_000,
                ..Track::default()
            }))
        };
        let row =
            |id: &str, source| QueueRow { queued_by: None, uid: format!("u-{id}").into(), item: track(id), source };
        let report = Report {
            playing: Some(Arc::new(Playing { item: track("a"), uid: "u-a".into(), kind: PlayingKind::Audio })),
            context: Some(Context { uri: Uri::playlist("p"), name: "Mine".into() }),
            is_playing: playing,
            position_ms: 30_000,
            duration_ms: 200_000,
            speed: 1.0,
            volume: Some(0.5),
            shuffle: Shuffle::On,
            repeat: Repeat::Track,
            allowed: Allowed {
                resume: true,
                pause: true,
                previous: true,
                next: true,
                seek: true,
                shuffle: true,
                repeat_context: true,
                repeat_track: true,
                queue: true,
                ..Allowed::default()
            },
            ..Report::default()
        };
        let queue = Queue {
            current_source: QueueSource::Context,
            upcoming: [row("q", QueueSource::User), row("b", QueueSource::Context), row("m", QueueSource::Autoplay)]
                .into(),
            history: Some([row("h2", QueueSource::Context), row("h1", QueueSource::Context)].into()),
        };
        Ours { report, queue, at_ms: 5_000, context_index: 2, starts: 1 }
    }

    fn sent(ours: Option<&Ours>) -> Value {
        body(&Statement {
            me: &describe("me", "gravify"),
            reason: Reason::PlayerStateChanged,
            message_id: 3,
            ours,
            clock: 1_000_000,
            now_ms: 6_000,
            started_ms: Some(2_000),
            last_command: Some(&("them".into(), 9)),
            session: "s",
            playback_id: "0123456789abcdef0123456789abcdef",
        })
    }

    #[test]
    fn another_gravify_shows_what_we_publish() {
        let mine = ours(true);
        let v = sent(Some(&mine));
        assert_eq!(
            (v["is_active"].as_bool(), v["put_state_reason"].as_str()),
            (Some(true), Some("PLAYER_STATE_CHANGED"))
        );
        assert_eq!(
            (v["last_command_sent_by_device_id"].as_str(), v["last_command_message_id"].as_u64()),
            (Some("them"), Some(9))
        );
        assert_eq!(
            (v["client_side_timestamp"].as_str(), v["has_been_playing_for_ms"].as_str()),
            (Some("1006000"), Some("4000"))
        );
        let cluster = Cluster::read(&json!({
            "active_device_id": "me", "devices": {"me": v["device"]["device_info"]}, "player_state": v["device"]["player_state"]
        })).unwrap();
        // The device itself has no field with this name.
        assert!(v["device"]["device_info"]["supports_playlist_mixing"].is_null());
        let there = Remote { device: cluster.device("me").unwrap().clone(), player: cluster.player };
        let seen = there.report(1_006_000, &|_| None);
        assert_eq!(seen.position_ms, 31_000);
        let want = Report { position_ms: 31_000, volume: seen.volume, ..mine.report.clone() };
        let PlaylistItemContent::Track(t) = &seen.playing.as_ref().unwrap().item else { panic!() };
        assert_eq!((&*t.name, t.album.as_ref().unwrap().uri.id(), t.images.sources.len()), ("A", "l", 1));
        assert_eq!(seen, want);
        let q = there.queue(&|_| None);
        let ids = |rows: &[QueueRow]| rows.iter().map(|r| (r.uid.to_string(), r.source)).collect::<Vec<_>>();
        assert_eq!(ids(&q.upcoming), ids(&mine.queue.upcoming));
        assert_eq!(ids(q.history.as_ref().unwrap()), ids(mine.queue.history.as_ref().unwrap()));
    }

    #[test]
    fn a_late_report_says_where_the_song_is_now() {
        let place = |ours: &Ours| {
            let v = sent(Some(ours));
            let p = &v["device"]["player_state"];
            let number = |key: &str| p[key].as_str().unwrap().parse::<u64>().unwrap();
            assert_eq!(number("position"), number("position_as_of_timestamp"));
            (number("position"), number("timestamp") - 1_000_000)
        };
        assert_eq!(place(&ours(true)), (31_000, 6_000));
        assert_eq!(place(&ours(false)), (30_000, 5_000), "a paused song stands still");
        let mut o = ours(true);
        o.report.is_buffering = true;
        assert_eq!(place(&o), (30_000, 6_000), "a song that loads has not moved");
        o = ours(true);
        o.report.speed = 1.5;
        assert_eq!(place(&o), (31_500, 6_000));
        (o.report.speed, o.report.position_ms) = (1.0, 199_800);
        assert_eq!(place(&o).0, 200_000, "not past the end");
    }

    #[test]
    fn a_paused_player_keeps_its_place_and_an_idle_device_says_nothing() {
        let v = sent(Some(&ours(false)));
        let p = &v["device"]["player_state"];
        assert_eq!(
            (p["is_playing"].as_bool(), p["is_paused"].as_bool(), p["playback_speed"].as_f64()),
            (Some(true), Some(true), Some(0.0))
        );
        assert_eq!(
            p["restrictions"],
            json!({"disallow_pausing_reasons": ["already_paused"], "disallow_setting_playback_speed_reasons": ["not_supported_by_content_type"]})
        );
        let v = sent(None);
        assert!(v["is_active"] == false && v["device"]["player_state"].is_null() && v["started_playing_at"].is_null());
    }

    #[test]
    fn the_queue_revision_follows_the_rows() {
        let mut o = ours(true);
        let before = revision(&o.queue);
        assert!(before.parse::<u64>().is_ok());
        o.queue.upcoming = o.queue.upcoming[1..].into();
        assert_ne!(revision(&o.queue), before);
    }

    #[test]
    fn reports_are_collected_and_keep_their_distance() {
        let mut p = Pace::default();
        assert!(!p.take(0));
        p.ask(1000);
        p.ask(1050);
        assert_eq!(p.due(), Some(1100), "a second change does not push the first one back");
        assert!(!p.take(1099) && p.take(1100) && !p.take(1100));
        p.ask(1200);
        assert_eq!(p.due(), Some(2100));
        p.ask_now(1300);
        assert!(p.take(1300));
    }

    #[test]
    fn failures_are_followed_by_growing_rests() {
        let mut p = Pace::default();
        let plain = Refused::default();
        let mut rests = Vec::new();
        for _ in 0..8 {
            p.failed(&plain, 0);
            rests.push(p.due().unwrap() / 1000);
        }
        assert_eq!(rests, [2, 4, 8, 16, 32, 64, 120, 120]);
        p.ask_now(10);
        assert_eq!(p.due(), Some(120_000), "nothing jumps the rest");
        p.worked();
        let busy = Refused { status: Some(429), retry_after: Some(Duration::from_secs(300)), revoked: false };
        p.failed(&busy, 0);
        assert_eq!(p.due(), Some(300_000));
        p.worked();
        p.failed(&Refused { status: Some(403), retry_after: None, revoked: false }, 0);
        assert_eq!(p.due(), Some(30_000));
    }

    #[test]
    fn the_device_id_is_made_once() {
        let folder = std::env::temp_dir().join(format!("gravify-device-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let id = device_id(&folder);
        assert_eq!((id.len(), device_id(&folder)), (40, id.clone()));
        std::fs::write(folder.join("device_id"), "broken").unwrap();
        assert_ne!(device_id(&folder), id);
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!((device_name(Some("DESK")), device_name(Some(" "))), ("gravify (DESK)".into(), "gravify".into()));
    }
}
