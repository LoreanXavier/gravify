//! MPRIS2 D-Bus media controls (`org.mpris.MediaPlayer2` and `org.mpris.MediaPlayer2.Player`).

use super::{Ask, Asker};
use crate::platform::common::{self, Now, Press};
use gravify_state::Repeat;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use zbus::names::InterfaceName;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone)]
struct Shared {
    current: Arc<Mutex<(Now, Option<String>)>>,
    ask: Asker,
}

impl Shared {
    fn snapshot(&self) -> (Now, Option<String>) {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

struct Root {
    ask: Asker,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        self.ask.ask(Ask::Show);
    }

    fn quit(&self) {
        self.ask.ask(Ask::Quit);
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &'static str {
        common::PRODUCT
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> &'static str {
        "gravify"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<&'static str> {
        vec!["spotify"]
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

struct Player {
    shared: Shared,
}

fn track_object_path(now: &Now) -> OwnedObjectPath {
    let raw = now.uri().map(|u| {
        let clean: String = u.as_str().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        format!("/org/mpris/MediaPlayer2/Track/{clean}")
    });
    raw.and_then(|s| ObjectPath::try_from(s).ok())
        .map(OwnedObjectPath::from)
        .unwrap_or_else(|| ObjectPath::from_static_str_unchecked("/org/mpris/MediaPlayer2/TrackList/NoTrack").into())
}

fn playback_status(now: &Now) -> &'static str {
    if now.playing.is_none() {
        "Stopped"
    } else if now.is_playing {
        "Playing"
    } else {
        "Paused"
    }
}

fn loop_status(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Off => "None",
        Repeat::Track => "Track",
        Repeat::Context => "Playlist",
    }
}

fn metadata_map(now: &Now, art_url: Option<&str>) -> HashMap<String, OwnedValue> {
    let mut map: HashMap<String, OwnedValue> = HashMap::new();
    let track_id = track_object_path(now);
    if let Ok(v) = OwnedValue::try_from(Value::from(track_id)) {
        map.insert("mpris:trackid".into(), v);
    }
    if now.playing.is_none() {
        return map;
    }
    if now.duration_ms > 0 {
        let len_us = (now.duration_ms as i64).saturating_mul(1000);
        if let Ok(v) = OwnedValue::try_from(Value::from(len_us)) {
            map.insert("mpris:length".into(), v);
        }
    }
    if let Ok(v) = OwnedValue::try_from(Value::from(now.title())) {
        map.insert("xesam:title".into(), v);
    }
    let artist = now.artist();
    if !artist.is_empty() {
        if let Ok(v) = OwnedValue::try_from(Value::from(vec![artist])) {
            map.insert("xesam:artist".into(), v);
        }
    }
    let album = now.album();
    if !album.is_empty() {
        if let Ok(v) = OwnedValue::try_from(Value::from(album)) {
            map.insert("xesam:album".into(), v);
        }
    }
    if let Some(uri) = now.uri() {
        if let Ok(v) = OwnedValue::try_from(Value::from(uri.as_str())) {
            map.insert("xesam:url".into(), v);
        }
    }
    if let Some(art) = art_url {
        if let Ok(v) = OwnedValue::try_from(Value::from(art)) {
            map.insert("mpris:artUrl".into(), v);
        }
    }
    map
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.shared.ask.ask(Ask::Press(Press::Next));
    }

    fn previous(&self) {
        self.shared.ask.ask(Ask::Press(Press::Previous));
    }

    fn pause(&self) {
        self.shared.ask.ask(Ask::Press(Press::Pause));
    }

    fn play_pause(&self) {
        self.shared.ask.ask(Ask::Press(Press::PlayPause));
    }

    fn stop(&self) {
        self.shared.ask.ask(Ask::Press(Press::Stop));
    }

    fn play(&self) {
        self.shared.ask.ask(Ask::Press(Press::Play));
    }

    fn seek(&self, offset_us: i64) {
        let (now, _) = self.shared.snapshot();
        let cur = now.position_ms(Instant::now()) as i64;
        let target = (cur + offset_us / 1000).clamp(0, now.duration_ms as i64) as u64;
        self.shared.ask.ask(Ask::Seek(target));
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position_us: i64) {
        let (now, _) = self.shared.snapshot();
        if track_id == track_object_path(&now).as_ref() && position_us >= 0 {
            self.shared.ask.ask(Ask::Seek((position_us / 1000) as u64));
        }
    }

    fn open_uri(&self, uri: &str) {
        if let Some(parsed) = common::link(uri).or_else(|| common::page(uri)) {
            self.shared.ask.ask(Ask::Open(Some(parsed)));
        }
    }

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        playback_status(&self.shared.snapshot().0)
    }

    #[zbus(property)]
    fn loop_status(&self) -> &'static str {
        loop_status(self.shared.snapshot().0.repeat)
    }

    #[zbus(property)]
    fn set_loop_status(&self, status: &str) -> zbus::fdo::Result<()> {
        let repeat = match status {
            "None" => Repeat::Off,
            "Track" => Repeat::Track,
            "Playlist" => Repeat::Context,
            _ => return Err(zbus::fdo::Error::InvalidArgs(format!("unknown LoopStatus: {status}"))),
        };
        self.shared.ask.ask(Ask::Repeat(repeat));
        Ok(())
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        let speed = f64::from(self.shared.snapshot().0.speed());
        if speed > 0.0 {
            speed
        } else {
            1.0
        }
    }

    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.shared.snapshot().0.shuffle
    }

    #[zbus(property)]
    fn set_shuffle(&self, value: bool) -> zbus::fdo::Result<()> {
        self.shared.ask.ask(Ask::Shuffle(value));
        Ok(())
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let (now, art) = self.shared.snapshot();
        metadata_map(&now, art.as_deref())
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.shared.snapshot().0.volume
    }

    #[zbus(property)]
    fn set_volume(&self, value: f64) -> zbus::fdo::Result<()> {
        if value.is_finite() {
            self.shared.ask.ask(Ask::Volume(value.clamp(0.0, 1.0) as f32));
        }
        Ok(())
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        (self.shared.snapshot().0.position_ms(Instant::now()) as i64).saturating_mul(1000)
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        0.5
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        3.5
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.shared.snapshot().0.can.next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.shared.snapshot().0.can.previous
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.shared.snapshot().0.can.play
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.shared.snapshot().0.can.pause
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.shared.snapshot().0.can.seek
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

pub struct Mpris {
    conn: Connection,
    shared: Shared,
}

impl Mpris {
    pub async fn start(ask: Asker) -> zbus::Result<Self> {
        let shared = Shared { current: Arc::new(Mutex::new((Now::nothing(), None))), ask: ask.clone() };
        let conn = zbus::connection::Builder::session()?
            .serve_at(PATH, Root { ask })?
            .serve_at(PATH, Player { shared: shared.clone() })?
            .build()
            .await?;
        let base_name = "org.mpris.MediaPlayer2.gravify";
        if conn.request_name(base_name).await.is_err() {
            let fallback = format!("{base_name}.instance{}", std::process::id());
            let _ = conn.request_name(fallback.as_str()).await;
        }
        let _ = ROOT_IFACE;
        Ok(Self { conn, shared })
    }

    pub async fn update(&self, now: Now, art_url: Option<String>, seeked: bool) {
        let metadata = metadata_map(&now, art_url.as_deref());
        let pos_us = (now.position_ms(Instant::now()) as i64).saturating_mul(1000);
        {
            *self.shared.current.lock().unwrap_or_else(|e| e.into_inner()) = (now.clone(), art_url);
        }
        let Ok(emitter) = SignalEmitter::new(&self.conn, PATH) else { return };
        let mut changed: HashMap<&str, Value<'_>> = HashMap::new();
        changed.insert("PlaybackStatus", Value::from(playback_status(&now)));
        changed.insert("LoopStatus", Value::from(loop_status(now.repeat)));
        changed.insert("Shuffle", Value::from(now.shuffle));
        changed.insert("Volume", Value::from(now.volume));
        changed.insert("CanGoNext", Value::from(now.can.next));
        changed.insert("CanGoPrevious", Value::from(now.can.previous));
        changed.insert("CanPlay", Value::from(now.can.play));
        changed.insert("CanPause", Value::from(now.can.pause));
        changed.insert("CanSeek", Value::from(now.can.seek));
        let meta_val: HashMap<String, Value<'_>> = metadata.into_iter().map(|(k, v)| (k, Value::from(v))).collect();
        changed.insert("Metadata", Value::from(meta_val));

        let iface = InterfaceName::from_static_str_unchecked(PLAYER_IFACE);
        let _ = zbus::fdo::Properties::properties_changed(&emitter, iface.clone(), changed, Cow::Borrowed(&[])).await;
        if seeked {
            let _ = emitter.emit(iface, "Seeked", &(pos_us,)).await;
        }
    }
}
