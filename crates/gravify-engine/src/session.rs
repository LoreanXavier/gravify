//! Playback as it is when the program ends for a moment, so that the next one goes on with it.

use crate::core::{Handover, Saved};
use gravify_model::Uri;
use gravify_state::{Repeat, Shuffle};
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub song: Saved,
    pub playing: bool,
    pub shuffle: Shuffle,
    pub repeat: Repeat,
    /// What the user has queued.
    pub queued: Vec<Uri>,
    /// The song was a queued one. This is the row where the context was left for it, if any of it had been played.
    pub came_between: Option<Option<(Uri, Arc<str>)>>,
    /// The next rows of a shuffled context, by their ids.
    pub coming: Vec<Arc<str>>,
    /// This stay with the song counts as a play already. The rest of it is not another one.
    pub told: bool,
}

/// Rows without an id of their own get one from the queue, and another one the next time.
pub(crate) fn made_up(uid: &str) -> bool {
    uid.starts_with("gravify-")
}

const SHUFFLES: [(Shuffle, &str); 3] = [(Shuffle::Off, "off"), (Shuffle::On, "on"), (Shuffle::Smart, "smart")];
const REPEATS: [(Repeat, &str); 3] = [(Repeat::Off, "off"), (Repeat::Context, "context"), (Repeat::Track, "track")];

fn name<T: PartialEq>(all: &[(T, &'static str)], of: &T) -> &'static str {
    all.iter().find(|(t, _)| t == of).map_or("", |(_, name)| name)
}

fn named<T: Copy>(all: &[(T, &str)], name: &Value) -> Option<T> {
    all.iter().find(|(_, n)| Some(*n) == name.as_str()).map(|(t, _)| *t)
}

impl Session {
    pub fn to_json(&self) -> Value {
        let between = |b: &Option<(Uri, Arc<str>)>| json!(b.as_ref().map(|(uri, uid)| [uri.as_str(), uid]));
        json!({
            "song": self.song.to_json(),
            "playing": self.playing,
            "shuffle": name(&SHUFFLES, &self.shuffle),
            "repeat": name(&REPEATS, &self.repeat),
            "queued": self.queued.iter().map(Uri::as_str).collect::<Vec<_>>(),
            "queued_song": self.came_between.is_some(),
            "left_at": self.came_between.as_ref().map(between),
            "coming": self.coming.iter().map(|u| &**u).collect::<Vec<_>>(),
            "told": self.told,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let left_at = || {
            let row = v["left_at"].as_array()?;
            Some((Uri::parse(row.first()?.as_str()?).ok()?, row.get(1)?.as_str()?.into()))
        };
        let texts = |key: &str| v[key].as_array().into_iter().flatten().filter_map(Value::as_str);
        Some(Self {
            song: Saved::from_json(&v["song"])?,
            playing: v["playing"].as_bool()?,
            shuffle: named(&SHUFFLES, &v["shuffle"])?,
            repeat: named(&REPEATS, &v["repeat"])?,
            queued: texts("queued").filter_map(|u| Uri::parse(u).ok()).collect(),
            came_between: (v["queued_song"] == true).then(left_at),
            coming: texts("coming").map(Arc::from).collect(),
            told: v["told"] == true,
        })
    }
}

impl Saved {
    pub fn to_json(&self) -> Value {
        json!({
            "context": self.context.as_str(), "item": self.item.as_str(), "uid": &*self.uid,
            "position_ms": self.position_ms, "shuffle": name(&SHUFFLES, &self.shuffle),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            context: Uri::parse(v["context"].as_str()?).ok()?,
            item: Uri::parse(v["item"].as_str()?).ok()?,
            uid: v["uid"].as_str()?.into(),
            position_ms: v["position_ms"].as_u64()?,
            // It was not kept before 0.9.2.
            shuffle: named(&SHUFFLES, &v["shuffle"]).unwrap_or_default(),
        })
    }
}

impl From<Session> for Handover {
    fn from(s: Session) -> Self {
        use gravify_state::StartAt;
        let row = |uri: Uri, uid: Arc<str>| if made_up(&uid) { StartAt::Item(uri) } else { StartAt::Uid(uid) };
        let start = match s.came_between.clone() {
            None => Some(StartAt::Uid(s.song.uid)),
            Some(left_at) => left_at.map(|(uri, uid)| row(uri, uid)),
        };
        Self {
            context: Some(s.song.context),
            songs: Vec::new(),
            start,
            item: Some(s.song.item),
            position_ms: s.song.position_ms,
            play: s.playing,
            shuffle: Some(s.shuffle),
            repeat: Some(s.repeat),
            queued: Some(s.queued),
            from_queue: s.came_between.is_some(),
            anew: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_survives_the_way_through_the_settings() {
        let song = Saved {
            context: Uri::playlist("p"),
            item: Uri::track("q"),
            uid: "u".into(),
            position_ms: 7,
            shuffle: Shuffle::On,
        };
        let whole = Session {
            song,
            playing: true,
            shuffle: Shuffle::On,
            repeat: Repeat::Context,
            queued: vec![Uri::track("x"), Uri::track("y")],
            came_between: Some(Some((Uri::track("s1"), "u1".into()))),
            coming: vec!["u3".into(), "u2".into()],
            told: true,
        };
        for came_between in [whole.came_between.clone(), Some(None), None] {
            let session = Session { came_between, ..whole.clone() };
            assert_eq!(Session::from_json(&session.to_json()), Some(session));
        }
        assert_eq!(Session::from_json(&json!({"song": {}})), None);
        let old = json!({"context": "spotify:playlist:p", "item": "spotify:track:q", "uid": "u", "position_ms": 7});
        assert_eq!(Saved::from_json(&old).map(|s| s.shuffle), Some(Shuffle::Off));
    }
}
