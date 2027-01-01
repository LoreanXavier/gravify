//! Shuffle of each list, as the account keeps it. Where the addresses and the numbers come from, and what is not
//! confirmed: `docs/spec/list-shuffle.md`.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::spoken::repeated;
use crate::wire::{
    decode_fields, first_bytes, first_string, first_varint, write_bytes_field, write_string_field, write_varint_field,
    WireField,
};
use gravify_model::{
    shuffle::{ARTIST_SONGS, MOST},
    ListShuffle, Uri, UriKind,
};

const SERVICE: &str = "/playback-settings/spotify.playbacksettings.PlaybackSettingsService";
const CHANGED: &str = "playback-settings/content-settings-update";

const SHUFFLE: u64 = 4;
const ENHANCEMENT: u64 = 5;
const RECOMMENDATION: u64 = 1;

const LOCAL_FILES: &str = "spotify:local-files";

fn id_of(list: &Uri) -> Option<String> {
    let list = list.shuffled_as()?;
    Some(match list.kind() {
        UriKind::Artist => format!("{ARTIST_SONGS}{}", list.id()),
        UriKind::Collection if !list.is_liked_songs() => LOCAL_FILES.into(),
        _ => list.to_string(),
    })
}

/// The list whose page looks at this name. An artist has an entry under the own name too, which no page looks at.
fn list_of(id: &str) -> Option<Uri> {
    let uri = if id == LOCAL_FILES { "spotify:collection:local-files" } else { id };
    let list = Uri::from_api(uri)?.shuffled_as()?;
    (id_of(&list)? == id).then_some(list)
}

/// Numbers can come one by one or packed.
fn numbers(fields: &[WireField<'_>], number: u32) -> Result<Vec<u64>, ApiError> {
    let mut out = Vec::new();
    for field in fields.iter().filter(|f| f.number == number) {
        if field.wire_type == 0 {
            out.push(field.varint);
            continue;
        }
        let mut value = (0u64, 0u32);
        for byte in field.bytes {
            if value.1 > 63 {
                return Err(ApiError::Decode("a number that is too long".into()));
            }
            value = (value.0 | u64::from(byte & 0x7f) << value.1, value.1 + 7);
            if byte & 0x80 == 0 {
                out.push(std::mem::take(&mut value).0);
            }
        }
    }
    Ok(out)
}

/// Puts one setting of a list into `to`. Others, such as the speed, are not about shuffle.
fn put(to: &mut ListShuffle, setting: u64, value: &[u8]) -> Result<(), ApiError> {
    let value = decode_fields(value)?;
    match setting {
        SHUFFLE => to.on = Some(first_varint(&value, 2).unwrap_or(0) != 0),
        ENHANCEMENT => to.smart = Some(first_varint(&value, 3) == Some(RECOMMENDATION)),
        _ => {}
    }
    Ok(())
}

fn stored(answer: &[u8]) -> Result<Vec<ListShuffle>, ApiError> {
    let answer = decode_fields(answer)?;
    let mut out = Vec::new();
    for (id, settings) in repeated(&answer, 1).zip(repeated(&answer, 2)) {
        let Some(list) = std::str::from_utf8(id).ok().and_then(list_of) else { continue };
        let settings = decode_fields(settings)?;
        let mut choice = ListShuffle { list, on: None, smart: None };
        let changed = numbers(&settings, 3)?.into_iter().max().unwrap_or(0);
        for (setting, value) in numbers(&settings, 1)?.into_iter().zip(repeated(&settings, 2)) {
            put(&mut choice, setting, value)?;
        }
        if choice.on.is_some() || choice.smart.is_some() {
            out.push((changed, choice));
        }
    }
    out.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
    Ok(out.into_iter().map(|(_, choice)| choice).collect())
}

/// What a message of the server says about shuffle. `None` for every other message.
pub fn pushed(topic: &str, body: &[u8]) -> Option<ListShuffle> {
    topic.strip_prefix(CHANGED).filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
    let message = decode_fields(body).ok()?;
    let mut choice = ListShuffle { list: list_of(&first_string(&message, 2))?, on: None, smart: None };
    for field in repeated(&message, 3) {
        let field = decode_fields(field).ok()?;
        put(&mut choice, first_varint(&field, 1)?, first_bytes(&field, 2).unwrap_or_default()).ok()?;
    }
    (choice.on.is_some() || choice.smart.is_some()).then_some(choice)
}

impl SpotifyClient {
    /// Every choice that the account has, the newest first.
    pub async fn list_shuffles(&self) -> Result<Vec<ListShuffle>, ApiError> {
        let mut body = Vec::new();
        write_varint_field(&mut body, 1, MOST as u64);
        stored(&self.spclient_post_proto(&format!("{SERVICE}/GetAllStoredContentValues"), body).await?)
    }

    pub async fn set_list_shuffle(&self, list: &Uri, on: bool, smart: bool) -> Result<(), ApiError> {
        let id = id_of(list).ok_or_else(|| ApiError::InvalidInput("no list with a choice for shuffle".into()))?;
        let mut body = Vec::new();
        write_string_field(&mut body, 1, &id);
        for (setting, kind, value) in [(SHUFFLE, 2, on), (ENHANCEMENT, 3, smart)] {
            let (mut field, mut inner) = (Vec::new(), Vec::new());
            write_varint_field(&mut inner, kind, value.into());
            write_varint_field(&mut field, 1, setting);
            write_bytes_field(&mut field, 2, &inner);
            write_bytes_field(&mut body, 2, &field);
        }
        self.spclient_post_proto(&format!("{SERVICE}/WriteContentValue"), body).await.map(drop)
    }
}
