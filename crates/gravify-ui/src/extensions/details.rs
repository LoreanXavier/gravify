//! What is known about a song: one question to the server when the dialog opens, never one for a row. The tempo and key
//! of a song on this PC come from its file.

use super::manage::line;
use crate::theme::{radius, Text, DARK, TINTED};
use crate::words::{clock, put, t, thousands};
use crate::{Icon, View};
use gravify_model::key_tempo::PitchKey;
use gravify_model::{Uri, UriKind};
use gravify_state::{Action, Query, View as State};
use rust_glass::prelude::*;

const TOP: f32 = 92.;
const ROW: f32 = 36.;

/// As high as its rows need. The plays are only known of some songs.
pub(crate) fn size(v: &View, song: &Uri) -> Vec2 {
    let rows = match song.kind() {
        UriKind::Local => 5.,
        _ if plays(v, song).is_some() => 10.,
        _ => 9.,
    };
    vec2(460., TOP + rows * ROW + 16.)
}

fn plays(v: &View, song: &Uri) -> Option<u64> {
    v.app.store.tracks.view(song).ready()?.playcount
}

pub(crate) fn draw(ui: &mut Ui, v: &mut View, area: Rect, song: &Uri, name: &str) {
    v.mark(ui, "song-details", area);
    let local = song.kind() == UriKind::Local;
    if !local {
        v.act(Action::Want(Query::TrackDetails(song.clone())));
    }
    v.act(Action::Want(Query::TrackAudio([song.clone()].into())));
    let x = area.min.x + 24.;
    let w = area.width() - 48.;
    v.write(ui, vec2(x, area.min.y + 24.), t("Song details"), Text::TitleSmall, DARK.text);
    line(ui, v, rect(x, area.min.y + 58., w - 40., 24.), name, Text::Body, DARK.subdued);
    let store = &v.app.store;
    let known = v.app.store.track_details.view(song);
    let details = store.track_details.view(song).ready();
    let audio = store.audio.get(song);
    let waits = match known {
        State::Waiting => "...",
        _ => t("Not known"),
    };
    let sound = if audio.is_none() && (store.audio.misses(song) || store.audio.is_asked(song)) {
        "..."
    } else {
        t("Not known")
    };
    let of = |found: fn(&gravify_model::TrackMetadata) -> Option<String>| (details.and_then(found), waits);
    let bpm = audio.and_then(|a| a.display_bpm(None)).map(|bpm| put("{0} BPM", &bpm.to_string()));
    let shown =
        audio.and_then(|a| a.shown_key()).and_then(|(key, by_ear)| Some((PitchKey::from_musical(key)?, by_ear)));
    let estimated = shown.is_some_and(|(_, estimated)| estimated);
    let key = shown.map(|(key, _)| format!("{}  ·  {}", crate::key_tempo::key_name(key), key.camelot()));
    let key = key.map(|key| crate::key_tempo::estimate(&key, estimated).into_owned());
    let mut rows = if local {
        // Its address says the rest, and nobody else knows more.
        let track = gravify_model::local::described(song.clone(), "");
        let album = track.album.as_ref().map(|a| a.name.to_string());
        vec![
            ("Artist", (Some(track.artist_names()), t("Not known"))),
            ("Album", (album, t("Not known"))),
            ("Duration", (Some(clock(track.duration_ms)), t("Not known"))),
        ]
    } else {
        vec![
            ("Artist", of(|d| Some(d.track.artist_names()))),
            ("Album", of(|d| Some(d.track.album.as_ref()?.name.to_string()))),
            ("Released", of(|d| d.release_date.year.map(|_| crate::pages::release_day(&d.release_date)))),
            ("Label", of(|d| Some(d.label.as_ref()?.to_string()))),
            ("ISRC", of(|d| Some(d.isrc.as_ref()?.to_string()))),
            ("Duration", of(|d| Some(clock(d.track.duration_ms)))),
            ("Popularity", of(|d| Some(put("{0} of 100", &d.popularity?.to_string())))),
        ]
    };
    rows.extend([("Tempo", (bpm, sound)), ("Key", (key, sound))]);
    if let Some(plays) = plays(v, song) {
        rows.insert(7, ("Plays", (Some(thousands(plays)), waits)));
    }
    let top = area.min.y + TOP;
    let room = ((area.max.y - 15. - top) / ROW) as usize;
    for (i, (label, (value, else_))) in rows.iter().take(room).enumerate() {
        let row = rect(x - 8., top + i as f32 * ROW, w + 16., ROW);
        let value = value.as_deref().filter(|value| !value.is_empty());
        let r = ui.interact(ui.make_id(("detail", label)), row, Sense::Click);
        if r.hovered && value.is_some() {
            ui.painter().fill(row, *radius::BASE, TINTED.base);
            ui.painter().icon(vec2(row.max.x - 16., row.center().y), 14., Icon::Copy, DARK.subdued);
        }
        line(ui, v, rect(x, row.min.y, 120., row.height()), t(label), Text::Small, DARK.subdued);
        let place = rect(x + 128., row.min.y, w - 128. - 28., row.height());
        line(ui, v, place, value.unwrap_or(else_), Text::SmallBold, DARK.text);
        v.mark(ui, format!("detail:{label}"), row);
        if let Some(value) = value {
            // Above the sign, where it hides nothing of the row above.
            let sign = Rect::from_center_size(vec2(row.max.x - 16., row.center().y), Vec2::splat(14.));
            let on_sign = !(estimated && *label == "Key") || ui.pointer_in(sign.expand(8.));
            let tip = if on_sign { t("Copy") } else { t("An estimate, may be wrong") };
            v.tip(ui, &Response { rect: sign, ..r }, tip);
            if r.clicked {
                v.act(Action::CopyInfo(value.into()));
            }
        }
    }
}
