//! The product state: values the server keeps for an account. Some of them are settings.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::spoken::repeated;
use crate::transport::{HttpMethod, TransportRequest};
use crate::wire::{decode_fields, first_bytes, first_string, first_varint, write_bytes_field, write_string_field};
use gravify_model::{jam::Tier, AccountSetting, AccountSettings};
use std::collections::BTreeMap;

const EXPLICIT: &str = "filter-explicit-content";
const EXPLICIT_LOCK: &str = "lock-filter-explicit-content";
const AUTOPLAY: &str = "autoplay";
const ACTIVITY: &str = "share-listening-activity";
const AUDIENCE: &str = "publish-activity";
const TOP_ARTISTS: &str = "public-toplist";
const NEW_PLAYLISTS: &str = "publish-playlist";
/// The best quality: 0 up to high, 1 very high, 2 lossless.
const QUALITY: &str = "audio-quality";
const JAM: &str = "social-session";
const JAM_FREE: &str = "social-session-free-tier";
const PRIVATE_SESSION: &str = "incognito_mode_timeout";

type Values = BTreeMap<String, String>;

fn values(answer: &[u8]) -> Result<Values, ApiError> {
    let mut out = Values::new();
    for entry in repeated(&decode_fields(answer)?, 1) {
        let entry = decode_fields(entry)?;
        let value = decode_fields(first_bytes(&entry, 2).unwrap_or_default())?;
        let value = match (first_varint(&value, 2), first_varint(&value, 3)) {
            (Some(on), _) => on.to_string(),
            (_, Some(number)) => (number as i64).to_string(),
            _ => first_string(&value, 4),
        };
        out.insert(first_string(&entry, 1), value);
    }
    Ok(out)
}

fn settings(values: &Values) -> AccountSettings {
    let get = |key: &str| values.get(key).map(String::as_str);
    let on = |key| get(key).map(|v| matches!(v, "1" | "true"));
    AccountSettings {
        allow_explicit: on(EXPLICIT) != Some(true),
        explicit_locked: on(EXPLICIT_LOCK) == Some(true),
        autoplay: on(AUTOPLAY) != Some(false),
        share_activity: matches!(get(ACTIVITY), Some("1" | "true")),
        all_followers: on(AUDIENCE),
        // Further bits say other things.
        top_artists: get(TOP_ARTISTS).and_then(|v| v.parse::<i64>().ok()).is_some_and(|v| v & 1 != 0),
        new_playlists_public: on(NEW_PLAYLISTS),
        jam: Tier::product_state(get(JAM).unwrap_or_default(), get(JAM_FREE).unwrap_or_default()),
        lossless: get(QUALITY) == Some("2"),
        private_session_seconds: get(PRIVATE_SESSION).and_then(|v| v.parse().ok()).filter(|s| *s > 0),
    }
}

impl SpotifyClient {
    pub async fn account_settings(&self) -> Result<AccountSettings, ApiError> {
        let url =
            format!("{}/nebula/v1/configuration/attributes", self.endpoints().spclient_base.trim_end_matches('/'));
        let request = TransportRequest::get(url)
            .with_header("Accept", "application/x-protobuf")
            .with_header("Cache-Control", "no-cache");
        let values = values(&self.send_write(request).await?)?;
        if values.is_empty() {
            return Err(ApiError::Decode("the product state is empty".into()));
        }
        Ok(settings(&values))
    }

    /// Two values belong to [`AccountSetting::Audience`]. The one that decides comes first.
    pub async fn set_account_setting(&self, setting: AccountSetting, to: bool) -> Result<(), ApiError> {
        let number = |on: bool| if on { "1" } else { "0" };
        match setting {
            AccountSetting::Explicit => self.put_product_state(EXPLICIT, number(!to)).await,
            AccountSetting::Autoplay => self.put_product_state(AUTOPLAY, number(to)).await,
            AccountSetting::Activity => self.put_product_state(ACTIVITY, if to { "true" } else { "false" }).await,
            AccountSetting::Audience => {
                self.put_product_state(AUDIENCE, number(to)).await?;
                self.put_product_state(ACTIVITY, "true").await
            }
            AccountSetting::TopArtists => self.put_product_state(TOP_ARTISTS, number(to)).await,
            AccountSetting::NewPlaylists => self.put_product_state(NEW_PLAYLISTS, number(to)).await,
        }
    }

    async fn put_product_state(&self, key: &str, value: &str) -> Result<(), ApiError> {
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let (mut body, mut new) = (Vec::new(), Vec::new());
        write_string_field(&mut new, 4, value);
        write_string_field(&mut body, 1, key);
        write_bytes_field(&mut body, 2, &new);
        let mut request = TransportRequest::post_proto(format!("{base}/clientsettings/api/v1/"), body);
        request.method = HttpMethod::Put;
        self.send_write(request).await.map(drop)
    }
}
