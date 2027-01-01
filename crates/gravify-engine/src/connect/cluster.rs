//! The state of all devices, as Spotify keeps it, and what the interface sees of it while another device plays.

use crate::core::Handover;
use gravify_model::{AlbumRef, ArtistRef, Episode, Image, ImageSet, PlaylistItemContent, Track, Uri, UriKind};
use gravify_state::player::{Allowed, Context, Playing};
use gravify_state::{
    Device, DeviceFeatures, DeviceStatus, PlayingKind, Queue, QueueRow, QueueSource, Repeat, Report, Shuffle, StartAt,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Full volume on the wire.
pub const FULL: f32 = 65535.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cluster {
    /// When Spotify sent this, by its clock.
    pub sent_ms: u64,
    pub active: Option<Arc<str>>,
    pub devices: Vec<Info>,
    pub player: PlayerState,
}

/// One device as it described itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub kind: Arc<str>,
    pub volume: u32,
    pub fixed_volume: bool,
    pub can_play: bool,
    pub controllable: bool,
    pub sets_options: bool,
    pub offline: bool,
    /// Not one a person would play on: it only listens, or asks not to be shown.
    pub hidden: bool,
    pub address: Arc<str>,
    /// Why nothing can be played on it.
    pub status: Option<DeviceStatus>,
    /// It can be told to forget this account.
    pub logout: bool,
    /// `supports_playlist_mixing`, field 36 of its `Capabilities`.
    pub supports_playlist_mixing: bool,
    /// What it plays is told to nobody.
    pub private: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerState {
    pub timestamp_ms: u64,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub speed: f64,
    pub playing: bool,
    pub paused: bool,
    pub buffering: bool,
    pub shuffle: Shuffle,
    pub repeat: Repeat,
    pub context: Option<Uri>,
    pub context_name: Arc<str>,
    pub track: Option<Song>,
    pub next: Vec<Song>,
    pub prev: Vec<Song>,
    pub queue_revision: String,
    pub allowed: Allowed,
}

/// A row of the player's state. `raw` is kept, because changing the queue means sending all rows back.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub uri: Uri,
    pub uid: Arc<str>,
    pub source: QueueSource,
    /// Separators and pages that are not loaded are no songs, but have to be sent back too.
    pub real: bool,
    pub ad: bool,
    pub raw: Value,
}

/// Looks a field up under its name in the protocol or the one JSON encoders make of it.
pub(super) fn field<'a>(v: &'a Value, name: &str) -> &'a Value {
    static NOTHING: Value = Value::Null;
    v.get(name).or_else(|| v.get(camel(name))).unwrap_or(&NOTHING)
}

fn camel(name: &str) -> String {
    let mut up = false;
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '_' => up = true,
            c if std::mem::take(&mut up) => out.push(c.to_ascii_uppercase()),
            c => out.push(c),
        }
    }
    out
}

/// Large numbers arrive as text.
pub(super) fn number(v: &Value) -> u64 {
    let text = || v.as_str().and_then(|s| s.parse().ok());
    v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).or_else(text).unwrap_or(0)
}

fn text(v: &Value) -> Arc<str> {
    v.as_str().unwrap_or("").into()
}

fn yes(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_str() == Some("true"))
}

impl Cluster {
    /// Reads the answer to a `PUT` or the `cluster` of a push.
    pub fn read(v: &Value) -> Option<Self> {
        let v = v.get("cluster").unwrap_or(v);
        v.as_object()?;
        let devices = match field(v, "devices") {
            Value::Null => field(v, "device"),
            devices => devices,
        };
        let mut devices: Vec<Info> =
            devices.as_object().into_iter().flatten().map(|(id, d)| Info::read(id, d)).collect();
        devices.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        Some(Self {
            sent_ms: number(field(v, "server_timestamp_ms")),
            active: field(v, "active_device_id").as_str().filter(|id| !id.is_empty()).map(Arc::from),
            devices,
            player: PlayerState::read(field(v, "player_state")),
        })
    }

    pub fn device(&self, id: &str) -> Option<&Info> {
        self.devices.iter().find(|d| &*d.id == id)
    }
}

impl Info {
    fn read(id: &str, v: &Value) -> Self {
        let can = field(v, "capabilities");
        let (can_play, offline) = (yes(field(v, "can_play")), yes(field(v, "is_offline")));
        let said = |key: &str| field(v, key).as_str().unwrap_or("").to_lowercase();
        let web = said("brand") == "spotify" && ["web_player", "mobile_web_player"].contains(&&*said("model"));
        let reasons = ["disallow_playback_reasons", "disallow_transfer_reasons"];
        let mut reasons = reasons.iter().flat_map(|key| field(v, key).as_array().into_iter().flatten());
        let known = reasons.find_map(|r| status(r.as_str()?));
        Self {
            id: id.into(),
            name: text(field(v, "name")),
            kind: text(field(v, "device_type")),
            volume: number(field(v, "volume")) as u32,
            fixed_volume: yes(field(can, "disable_volume")) || number(field(can, "volume_steps")) == 0,
            can_play,
            controllable: yes(field(can, "is_controllable")),
            sets_options: yes(field(can, "supports_set_options_command")),
            offline,
            hidden: yes(field(can, "hidden")) || !yes(field(can, "can_be_player")),
            address: text(field(v, "public_ip")),
            status: known.or((!can_play && !offline).then_some(DeviceStatus::Unknown)),
            logout: yes(field(can, "supports_logout")) && !web,
            supports_playlist_mixing: yes(field(can, "supports_playlist_mixing")),
            private: yes(field(v, "is_private_session")),
        }
    }
}

/// The words for which the picker has a text. The others are no reason to lock a device that says it can play.
fn status(word: &str) -> Option<DeviceStatus> {
    use DeviceStatus::*;
    Some(match word {
        "premium_required" => PremiumRequired,
        "not_installed" => NotInstalled,
        "unsupported_uri" => UnsupportedUri,
        "media_disallow" => MediaDisallow,
        "incompatible" => Incompatible,
        "not_authorized" => NotAuthorized,
        "unavailable" => Unavailable,
        "ad_playing" => AdPlaying,
        "narration" => Narration,
        "waking_up" => WakingUp,
        "timed_out_wakeup" => TimedOutWakeup,
        "managed_account_on_disallowed_device" => ManagedAccount,
        "unsupported_version" => UnsupportedVersion,
        _ => return None,
    })
}

/// Reasons that only say what the player is doing right now, and change as soon as it does something else.
const PASSING: [&str; 2] = ["already_paused", "not_paused"];

fn allowed(of: [&Value; 2]) -> Allowed {
    let may = |what: &str| {
        let name = format!("disallow_{what}_reasons");
        !of.iter().any(|r| {
            let reasons = field(r, &name).as_array();
            reasons.into_iter().flatten().any(|r| r.as_str().is_none_or(|r| !PASSING.contains(&r)))
        })
    };
    Allowed {
        resume: may("resuming"),
        pause: may("pausing"),
        previous: may("skipping_prev"),
        next: may("skipping_next"),
        seek: may("seeking"),
        shuffle: may("toggling_shuffle"),
        smart_shuffle: false,
        repeat_context: may("toggling_repeat_context"),
        repeat_track: may("toggling_repeat_track"),
        speed: may("setting_playback_speed"),
        queue: may("set_queue") && may("add_to_queue"),
    }
}

impl PlayerState {
    pub(super) fn read(v: &Value) -> Self {
        let songs = |key: &str| field(v, key).as_array().into_iter().flatten().filter_map(Song::read).collect();
        let options = field(v, "options");
        let speed = field(v, "playback_speed").as_f64().filter(|s| s.is_finite() && *s > 0.0);
        let modes = field(options, "modes");
        Self {
            timestamp_ms: number(field(v, "timestamp")),
            position_ms: number(field(v, "position_as_of_timestamp")),
            duration_ms: number(field(v, "duration")),
            speed: speed.unwrap_or(1.0),
            playing: yes(field(v, "is_playing")),
            paused: yes(field(v, "is_paused")),
            buffering: yes(field(v, "is_buffering")),
            shuffle: match yes(field(options, "shuffling_context")) {
                true if field(modes, "context_enhancement").as_str() == Some("RECOMMENDATION") => Shuffle::Smart,
                true => Shuffle::On,
                false => Shuffle::Off,
            },
            repeat: match (yes(field(options, "repeating_track")), yes(field(options, "repeating_context"))) {
                (true, _) => Repeat::Track,
                (_, true) => Repeat::Context,
                _ => Repeat::Off,
            },
            context: field(v, "context_uri").as_str().and_then(Uri::from_api),
            context_name: text(field(field(v, "context_metadata"), "context_description")),
            track: Song::read(field(v, "track")).filter(|s| s.real || s.ad),
            next: songs("next_tracks"),
            prev: songs("prev_tracks"),
            queue_revision: match field(v, "queue_revision") {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            },
            allowed: allowed([field(v, "restrictions"), field(v, "context_restrictions")]),
        }
    }
}

impl Song {
    fn read(raw: &Value) -> Option<Self> {
        let address = field(raw, "uri").as_str()?;
        let metadata = field(raw, "metadata");
        let uri = Uri::from_api(address);
        let playable =
            |u: &Uri| matches!(u.kind(), UriKind::Track | UriKind::Episode | UriKind::Chapter | UriKind::Local);
        Some(Self {
            real: uri.as_ref().is_some_and(playable) && !yes(field(metadata, "hidden")),
            ad: yes(field(metadata, "is_advertisement")),
            uri: uri.unwrap_or_default(),
            uid: text(field(raw, "uid")),
            source: match field(raw, "provider").as_str() {
                Some("queue") => QueueSource::User,
                Some("autoplay") => QueueSource::Autoplay,
                _ => QueueSource::Context,
            },
            raw: raw.clone(),
        })
    }

    /// Whether the player named the song itself. Phones and speakers often send bare addresses.
    pub fn is_named(&self) -> bool {
        // Nobody else knows the name of an advertisement.
        self.ad || field(field(&self.raw, "metadata"), "title").as_str().is_some_and(|t| !t.is_empty())
    }

    /// What the player says about its song.
    pub fn content(&self) -> PlaylistItemContent {
        let about = field(&self.raw, "metadata");
        let say = |key: &str| about.get(key).and_then(Value::as_str).filter(|t| !t.is_empty());
        let uri_of = |key: &str| {
            let own = field(&self.raw, key).as_str().filter(|t| !t.is_empty());
            own.or_else(|| say(key)).and_then(Uri::from_api)
        };
        let images = ["image_small_url", "image_url", "image_large_url", "image_xlarge_url"].map(|key| {
            let url = say(key)?;
            let size = match key {
                "image_small_url" => Some(64),
                "image_url" => Some(300),
                _ => Some(640),
            };
            Some(Image::named(url, size, size)).filter(|image| image.url.starts_with("https://"))
        });
        let images = ImageSet::from_vec(images.into_iter().flatten().collect());
        let (uri, name) = (self.uri.clone(), Arc::from(say("title").unwrap_or("")));
        let duration_ms = about.get("duration").map_or(0, number);
        let explicit = say("is_explicit") == Some("true");
        if matches!(uri.kind(), UriKind::Episode | UriKind::Chapter) {
            let show_name = say("album_title").or(say("show_title")).unwrap_or("").into();
            let known =
                Episode { uri, name, duration_ms, explicit, images, show_name, playable: true, ..Episode::default() };
            return PlaylistItemContent::Episode(Box::new(known));
        }
        let mut artists = Vec::new();
        for n in 0..10 {
            let key = |what: &str| if n == 0 { what.to_owned() } else { format!("{what}:{n}") };
            let Some(name) = say(&key("artist_name")) else { break };
            artists.push(ArtistRef { uri: uri_of(&key("artist_uri")).unwrap_or_default(), name: name.into() });
        }
        PlaylistItemContent::Track(Box::new(Track {
            uri,
            name,
            artists: artists.into(),
            album: say("album_title")
                .map(|name| AlbumRef { uri: uri_of("album_uri").unwrap_or_default(), name: name.into() }),
            duration_ms,
            images,
            explicit,
            playable: true,
            ..Track::default()
        }))
    }
}

/// Another device that plays.
#[derive(Clone, Debug)]
pub struct Remote {
    pub device: Info,
    pub player: PlayerState,
}

/// The rows a person sees, as places in the player's list with an id each. The second separator marks where a
/// repeated context starts over. A player may send no ids, so some are made up from the address.
pub(super) fn shown(songs: &[Song]) -> Vec<(usize, Arc<str>)> {
    let mut seen = HashSet::new();
    let mut count: HashMap<&Uri, usize> = HashMap::new();
    let mut separators = 0;
    let mut out = Vec::new();
    for (i, song) in songs.iter().enumerate() {
        if matches!(field(&song.raw, "uri").as_str(), Some("spotify:delimiter" | "spotify:meta:delimiter")) {
            separators += 1;
            if separators > 1 {
                break;
            }
        }
        if !song.real || (!song.uid.is_empty() && !seen.insert(song.uid.clone())) {
            continue;
        }
        if song.uid.is_empty() {
            let n = count.entry(&song.uri).or_default();
            *n += 1;
            out.push((i, format!("{}~{n}", song.uri.as_str()).into()));
        } else {
            out.push((i, song.uid.clone()));
        }
    }
    out
}

/// The place of a row in the player's own list.
pub(super) fn place(songs: &[Song], uid: &str) -> Option<usize> {
    shown(songs).into_iter().find(|(_, id)| &**id == uid).map(|(i, _)| i)
}

impl Remote {
    /// The songs the interface shows, for looking up the names that are missing.
    pub fn nameless(&self) -> impl Iterator<Item = &Uri> {
        let rows = |songs| shown(songs).into_iter().map(move |(i, _)| &songs[i]);
        let (next, prev) = (&self.player.next[..], &self.player.prev[..]);
        let near = rows(next).take(50).chain(rows(&prev[prev.len().saturating_sub(50)..]));
        self.player.track.iter().chain(near).filter(|s| !s.is_named()).map(|s| &s.uri)
    }

    /// The same playback after its device has gone: paused where it was, for `me` to go on with.
    pub fn left_to(mut self, me: &Info, server_ms: u64) -> Self {
        let at = self.position_ms(server_ms);
        let p = &mut self.player;
        // A state that runs past its own end was left there by a device that vanished long ago.
        if at < p.duration_ms || p.duration_ms == 0 {
            p.position_ms = at;
        }
        (p.timestamp_ms, p.playing, p.paused, p.buffering) = (0, false, true, false);
        (p.allowed.resume, p.allowed.pause) = (true, true);
        self.device = Info { controllable: true, fixed_volume: false, ..me.clone() };
        self
    }

    /// The same for our own player. The songs are the known rows, in case the context cannot be looked up.
    pub fn handover(&self) -> Option<Handover> {
        let p = &self.player;
        let song = p.track.as_ref().filter(|s| s.real && !s.ad)?;
        let from_queue = song.source == QueueSource::User;
        let row = |s: &Song| (s.uri.clone(), Some(s.uid.clone()).filter(|uid| !uid.is_empty()));
        let of = |songs: &[Song], source| -> Vec<Song> {
            let rows = shown(songs).into_iter().map(|(i, _)| &songs[i]);
            rows.filter(|s| s.source == source && !s.ad).cloned().collect()
        };
        let (before, after) = (of(&p.prev, QueueSource::Context), of(&p.next, QueueSource::Context));
        let place = if from_queue { before.last() } else { Some(song) };
        let start = place.map(row).map(|(uri, uid)| uid.map_or(StartAt::Item(uri), StartAt::Uid));
        let current = (!from_queue).then_some(song);
        Some(Handover {
            context: p.context.clone(),
            songs: before.iter().chain(current).chain(&after).map(row).collect(),
            start,
            item: Some(song.uri.clone()),
            position_ms: p.position_ms,
            play: false,
            shuffle: Some(p.shuffle),
            repeat: Some(p.repeat),
            queued: Some(of(&p.next, QueueSource::User).into_iter().map(|s| s.uri).collect()),
            from_queue,
            anew: false,
        })
    }

    /// `server_ms` is the time by Spotify's clock. The position follows from the time stamp, nobody is asked for it.
    pub fn position_ms(&self, server_ms: u64) -> u64 {
        let p = &self.player;
        let ran = if p.playing && !p.paused && !p.buffering && p.timestamp_ms > 0 {
            server_ms.saturating_sub(p.timestamp_ms) as f64 * p.speed
        } else {
            0.0
        };
        let at = p.position_ms.saturating_add(ran as u64);
        if p.duration_ms > 0 {
            at.min(p.duration_ms)
        } else {
            at
        }
    }

    pub fn report(&self, server_ms: u64, names: &impl Fn(&Uri) -> Option<PlaylistItemContent>) -> Report {
        let p = &self.player;
        let playing = p.track.as_ref().map(|song| {
            let item = names(&song.uri).unwrap_or_else(|| song.content());
            let video = field(field(&song.raw, "metadata"), "media.type").as_str() == Some("video");
            let kind = match (song.ad, video) {
                (true, _) => PlayingKind::Ad,
                (_, true) => PlayingKind::Video,
                _ => PlayingKind::Audio,
            };
            let uid = if song.uid.is_empty() { song.uri.as_arc().clone() } else { song.uid.clone() };
            Arc::new(Playing { item, uid, kind })
        });
        let known = playing.as_ref().map_or(0, |p| match &p.item {
            PlaylistItemContent::Track(t) => t.duration_ms,
            PlaylistItemContent::Episode(e) => e.duration_ms,
        });
        Report {
            allowed: if playing.is_some() && self.device.controllable { p.allowed } else { Allowed::default() },
            is_playing: playing.is_some() && p.playing && !p.paused,
            playing,
            context: p.context.clone().map(|uri| Context { uri, name: p.context_name.clone() }),
            is_buffering: p.buffering,
            position_ms: self.position_ms(server_ms),
            duration_ms: if p.duration_ms > 0 { p.duration_ms } else { known },
            speed: p.speed as f32,
            volume: (!self.device.fixed_volume).then_some(self.device.volume as f32 / FULL),
            shuffle: p.shuffle,
            repeat: p.repeat,
        }
    }

    pub fn queue(&self, names: &impl Fn(&Uri) -> Option<PlaylistItemContent>) -> Queue {
        let rows = |songs: &[Song]| -> Vec<QueueRow> {
            let row = |(i, uid)| {
                let s: &Song = &songs[i];
                QueueRow {
                    uid,
                    queued_by: field(field(&s.raw, "metadata"), "queued_by")
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(Arc::from),
                    item: names(&s.uri).unwrap_or_else(|| s.content()),
                    source: s.source,
                }
            };
            shown(songs).into_iter().map(row).collect()
        };
        let mut history = rows(&self.player.prev);
        history.reverse();
        Queue {
            current_source: self.player.track.as_ref().map_or(QueueSource::Context, |t| t.source),
            upcoming: rows(&self.player.next).into(),
            history: Some(history.into()),
        }
    }
}

/// The list for the device picker. `connecting` is a device that was asked to take over.
pub fn devices(
    cluster: &Cluster,
    me: &Info,
    connecting: Option<&str>,
    last_transfer: &HashMap<Arc<str>, u64>,
) -> Vec<Device> {
    let ours = cluster.device(&me.id).unwrap_or(me);
    let others = cluster.devices.iter().filter(|d| d.id != me.id && !d.hidden && !d.name.is_empty());
    let active = cluster.active.as_ref().filter(|a| cluster.device(a).is_some()).unwrap_or(&me.id);
    std::iter::once(ours)
        .chain(others)
        .map(|d| Device {
            id: d.id.clone(),
            name: d.name.clone(),
            kind: d.kind.clone(),
            local: d.id == me.id,
            active: d.id == *active,
            connecting: connecting == Some(&*d.id),
            other_network: d.address != ours.address && !d.address.is_empty() && !ours.address.is_empty(),
            // This is for accounts that may not use Connect at all. A single device has a status instead.
            restricted: false,
            offline: d.offline,
            supports_playlist_mixing: d.id == me.id || d.supports_playlist_mixing,
            last_transfer_ms: last_transfer.get(&d.id).copied(),
        })
        .collect()
}

/// What the picker offers and explains for each of the other devices. The choice between Connect and Cast needs a
/// device that was also found in the local network, and we do not search there.
pub fn features(cluster: &Cluster, me: &Info) -> HashMap<Arc<str>, DeviceFeatures> {
    let others = cluster.devices.iter().filter(|d| d.id != me.id && (d.status.is_some() || d.logout));
    others
        .map(|d| (d.id.clone(), DeviceFeatures { status: d.status, supports_logout: d.logout, preferred: None }))
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    pub fn device(name: &str) -> Value {
        json!({
            "can_play": true, "volume": 32768, "name": name, "device_type": "SPEAKER", "public_ip": "192.0.2.1",
            "capabilities": {
                "can_be_player": true, "is_controllable": true, "volume_steps": 64, "supports_set_options_command": true
            }
        })
    }

    pub fn playing_on(id: &str) -> Value {
        let mut v = json!({
            "active_device_id": id,
            "server_timestamp_ms": "1000000",
            "devices": {},
            "player_state": {
                "timestamp": "998000", "context_uri": "spotify:playlist:p", "position_as_of_timestamp": "30000",
                "context_metadata": {"context_description": "Mine"},
                "duration": "200000", "is_playing": true, "is_paused": false, "playback_speed": 1.5,
                "options": {"shuffling_context": true, "repeating_context": true, "repeating_track": false},
                "restrictions": {"disallow_resuming_reasons": ["not_paused"], "disallow_seeking_reasons": ["ad"]},
                "queue_revision": "7",
                "track": {
                    "uri": "spotify:track:a", "uid": "u0", "provider": "context", "artist_uri": "spotify:artist:x",
                    "metadata": {
                        "title": "A", "artist_name": "X", "artist_name:1": "Y", "album_title": "L",
                        "duration": "200000", "image_url": "spotify:image:ab"
                    }
                },
                "prev_tracks": [{"uri": "spotify:track:p1", "uid": "h1"}, {"uri": "spotify:track:p2", "uid": "h2"}],
                "next_tracks": [
                    {"uri": "spotify:track:q", "uid": "q0", "provider": "queue"},
                    {"uri": "spotify:track:b", "uid": "", "provider": "context", "metadata": {"title": "B"}},
                    {"uri": "spotify:delimiter", "uid": "delimiter0", "provider": "context"},
                    {"uri": "spotify:track:b", "provider": "context"},
                    {"uri": "spotify:track:r", "uid": "r0", "provider": "autoplay"},
                    {"uri": "spotify:track:again", "uid": "q0", "provider": "autoplay"},
                    {"uri": "spotify:delimiter", "uid": "delimiter1", "provider": "context"},
                    {"uri": "spotify:track:a", "uid": "u9", "provider": "context"}
                ]
            }
        });
        v["devices"][id] = device("Kitchen");
        v
    }

    fn name(item: &PlaylistItemContent) -> &str {
        match item {
            PlaylistItemContent::Track(t) => &t.name,
            PlaylistItemContent::Episode(e) => &e.name,
        }
    }

    fn remote() -> Remote {
        let c = Cluster::read(&playing_on("them")).unwrap();
        Remote { device: c.device("them").unwrap().clone(), player: c.player }
    }

    #[test]
    fn the_player_bar_shows_the_other_device() {
        let r = remote().report(1_000_000, &|_| None);
        assert!(r.is_playing && !r.is_buffering);
        assert_eq!((r.position_ms, r.duration_ms, r.speed), (33_000, 200_000, 1.5));
        assert_eq!((r.shuffle, r.repeat), (Shuffle::On, Repeat::Context));
        assert!((r.volume.unwrap() - 0.5).abs() < 1e-3);
        assert_eq!(r.context, Some(Context { uri: Uri::playlist("p"), name: "Mine".into() }));
        assert!(r.allowed.resume, "a reason that ends with the next pause does not take the button away");
        assert!(!r.allowed.seek && r.allowed.next);
        let PlaylistItemContent::Track(t) = &r.playing.unwrap().item.clone() else { panic!() };
        assert_eq!((&*t.name, t.artist_names().as_str(), t.duration_ms), ("A", "X, Y", 200_000));
        assert_eq!(t.artists[0].uri, Uri::artist("x"));
        assert_eq!(&*t.images.sources[0].url, "https://i.scdn.co/image/ab");
    }

    #[test]
    fn the_position_comes_from_the_time_stamp() {
        let mut r = remote();
        assert_eq!(r.position_ms(1_004_000), 39_000);
        assert_eq!(r.position_ms(1_000), 30_000, "a clock that is behind does not turn time back");
        assert_eq!(r.position_ms(9_000_000), 200_000);
        r.player.paused = true;
        assert_eq!(r.position_ms(1_004_000), 30_000);
        assert!(!r.report(0, &|_| None).is_playing);
    }

    #[test]
    fn the_queue_leaves_out_what_is_no_song_and_gives_each_row_its_own_id() {
        let r = remote();
        let named = |u: &Uri| {
            (u == &Uri::track("r")).then(|| {
                PlaylistItemContent::Track(Box::new(Track { uri: u.clone(), name: "R".into(), ..Track::default() }))
            })
        };
        let q = r.queue(&named);
        let seen: Vec<_> = q.upcoming.iter().map(|r| (r.item.uri().id(), name(&r.item), r.source)).collect();
        use QueueSource::*;
        assert_eq!(seen, [("q", "", User), ("b", "B", Context), ("b", "", Context), ("r", "R", Autoplay)]);
        let ids: HashSet<_> = q.upcoming.iter().map(|r| r.uid.clone()).collect();
        assert_eq!(ids.len(), 4);
        assert_eq!(place(&r.player.next, &q.upcoming[2].uid), Some(3));
        let history: Vec<_> = q.history.as_ref().unwrap().iter().map(|r| r.item.uri().id().to_owned()).collect();
        assert_eq!(history, ["p2", "p1"], "the newest is first");
        assert_eq!(r.nameless().filter(|u| u.id() == "a").count(), 0);
        assert!(r.nameless().any(|u| u.id() == "q"));
    }

    #[test]
    fn devices_are_listed_with_ours_first() {
        let mut v = playing_on("them");
        v["devices"]["me"] = device("gravify");
        v["devices"]["far"] = json!({
            "can_play": false, "name": "Attic", "device_type": "TV", "public_ip": "198.51.100.7", "is_offline": true,
            "capabilities": {"can_be_player": true}
        });
        v["devices"]["watcher"] = json!({"name": "Web", "capabilities": {"can_be_player": false}});
        v["devices"]["blank"] = json!({"capabilities": {"can_be_player": true}});
        let c = Cluster::read(&v).unwrap();
        let me = Info { id: "me".into(), name: "gravify".into(), ..Info::default() };
        let list = devices(&c, &me, Some("far"), &HashMap::from([("them".into(), 5)]));
        assert_eq!(list.iter().map(|d| &*d.name).collect::<Vec<_>>(), ["gravify", "Attic", "Kitchen"]);
        assert!(list[0].local && !list[0].active);
        assert!(list[1].connecting && list[1].other_network && !list[1].restricted && list[1].offline);
        assert!(list[2].active && !list[2].other_network && list[2].last_transfer_ms == Some(5));
        v["active_device_id"] = json!("");
        let alone = devices(&Cluster::read(&v).unwrap(), &me, None, &HashMap::new());
        assert!(alone[0].active, "without a device that plays it is this computer");
        let empty = devices(&Cluster::default(), &me, None, &HashMap::new());
        assert_eq!((empty.len(), empty[0].local, empty[0].active), (1, true, true));
    }

    #[test]
    fn a_device_says_why_it_cannot_play_and_whether_it_can_be_signed_out() {
        let me = Info { id: "me".into(), ..Info::default() };
        let of = |change: Value| {
            let mut v = playing_on("them");
            let device = v["devices"]["them"].as_object_mut().unwrap();
            device.extend(change.as_object().unwrap().clone());
            features(&Cluster::read(&v).unwrap(), &me).remove("them")
        };
        let status = |change| of(change).and_then(|f| f.status);
        assert_eq!(of(json!({})), None);
        assert_eq!(status(json!({"can_play": false})), Some(DeviceStatus::Unknown));
        assert_eq!(status(json!({"can_play": false, "is_offline": true})), None, "the list says that it is offline");
        let why = json!({"can_play": false, "disallow_playback_reasons": ["something_new", "premium_required"]});
        assert_eq!(status(why), Some(DeviceStatus::PremiumRequired));
        assert_eq!(status(json!({"disallow_transfer_reasons": ["ad_playing"]})), Some(DeviceStatus::AdPlaying));
        assert_eq!(status(json!({"disallow_playback_reasons": ["sleeping"]})), None, "it can be woken");
        let can = json!({"can_be_player": true, "supports_logout": true});
        assert!(of(json!({"capabilities": can})).unwrap().supports_logout);
        assert_eq!(of(json!({"capabilities": can, "brand": "spotify", "model": "web_player"})), None);
        assert_eq!(features(&Cluster::read(&playing_on("me")).unwrap(), &me), HashMap::new());
    }

    #[test]
    fn an_advertisement_is_shown_as_one_and_not_looked_up() {
        let mut v = playing_on("them");
        let about = json!({"title": "Buy", "is_advertisement": "true", "media.type": "video"});
        v["player_state"]["track"] = json!({"uri": "spotify:ad:x", "metadata": about});
        let next = v["player_state"]["next_tracks"].as_array_mut().unwrap();
        next.insert(0, json!({"uri": "spotify:ad:y", "uid": "ad", "metadata": {"is_advertisement": "true"}}));
        let c = Cluster::read(&v).unwrap();
        let r = Remote { device: c.device("them").unwrap().clone(), player: c.player };
        let playing = r.report(0, &|_| None).playing.unwrap();
        assert_eq!((playing.kind, name(&playing.item)), (PlayingKind::Ad, "Buy"));
        assert!(r.nameless().all(|u| !u.as_str().contains(":ad:")));
        assert_eq!(r.queue(&|_| None).upcoming[0].item.uri().id(), "q", "a coming one is not in the queue");
    }

    #[test]
    fn a_device_with_fixed_volume_has_no_slider_and_a_locked_one_no_buttons() {
        let mut v = playing_on("them");
        v["devices"]["them"]["capabilities"] = json!({"can_be_player": true, "volume_steps": 0});
        let c = Cluster::read(&v).unwrap();
        let r = Remote { device: c.device("them").unwrap().clone(), player: c.player }.report(0, &|_| None);
        assert_eq!((r.volume, r.allowed), (None, Allowed::default()));
    }

    #[test]
    fn both_spellings_of_the_fields_are_read_and_nonsense_is_not() {
        let c =
            Cluster::read(&json!({"cluster": {"activeDeviceId": "d", "playerState": {"isPlaying": true}}})).unwrap();
        assert_eq!((c.active.as_deref(), c.player.playing), (Some("d"), true));
        assert_eq!(Cluster::read(&json!([1])), None);
        assert_eq!(Cluster::read(&json!({})).unwrap().player.track, None);
    }

    #[test]
    fn remote_device_playlist_mixing_support_is_read_from_its_capabilities() {
        let mut v = playing_on("mix_pc");
        let mut mix_pc = device("Studio PC");
        mix_pc["capabilities"]["supports_playlist_mixing"] = json!(true);
        let mut speaker = device("Old Speaker");
        speaker["capabilities"]["supports_playlist_mixing"] = json!(false);
        v["devices"] = json!({"me": device("Here"), "mix_pc": mix_pc, "speaker": speaker});
        let cluster = Cluster::read(&v).unwrap();
        let me = Info { id: "me".into(), name: "Here".into(), ..Default::default() };
        let list = devices(&cluster, &me, None, &HashMap::new());
        let find = |id: &str| list.iter().find(|d| d.id.as_ref() == id).unwrap();
        assert!(find("me").supports_playlist_mixing);
        assert!(find("mix_pc").supports_playlist_mixing);
        assert!(!find("speaker").supports_playlist_mixing);
    }
}
