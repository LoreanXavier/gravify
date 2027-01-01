//! Settings of the account: the exact requests and what the answers become. Everything here is invented.

mod common;

use common::*;
use gravify_api::{ApiError, HttpMethod};
use gravify_model::jam::Tier;
use gravify_model::AccountSetting::{self, *};

enum Kind<'a> {
    Bool(bool),
    Long(u64),
    Text(&'a str),
}

fn answer(rows: &[(&str, Kind)]) -> (u16, Vec<u8>) {
    let mut out = Vec::new();
    for (key, value) in rows {
        let (mut entry, mut inner) = (Vec::new(), Vec::new());
        match value {
            Kind::Bool(on) => num(&mut inner, 2, (*on).into()),
            Kind::Long(n) => num(&mut inner, 3, *n),
            Kind::Text(s) => text(&mut inner, 4, s),
        }
        text(&mut entry, 1, key);
        text(&mut entry, 2, inner);
        text(&mut out, 1, entry);
    }
    (200, out)
}

#[tokio::test]
async fn the_settings_of_the_account_are_read_like_the_official_client_reads_them() {
    let (client, script) = script([answer(&[
        ("filter-explicit-content", Kind::Text("1")),
        ("lock-filter-explicit-content", Kind::Bool(true)),
        ("autoplay", Kind::Text("0")),
        ("share-listening-activity", Kind::Text("true")),
        ("publish-activity", Kind::Text("0")),
        ("public-toplist", Kind::Long(3)),
        ("publish-playlist", Kind::Text("1")),
        ("incognito_mode_timeout", Kind::Text("21600")),
        ("social-session", Kind::Bool(true)),
        ("social-session-free-tier", Kind::Bool(false)),
        ("audio-quality", Kind::Text("2")),
        ("something-else", Kind::Text("x")),
    ])]);
    let s = client.account_settings().await.unwrap();
    assert!(!s.allow_explicit && s.explicit_locked && !s.autoplay && s.share_activity && s.top_artists);
    assert_eq!((s.all_followers, s.new_playlists_public), (Some(false), Some(true)));
    assert_eq!((s.private_session_seconds, s.jam), (Some(21600), Tier::Premium));
    assert!(s.lossless);
    let asked = script.asked();
    assert_eq!(asked[0].method, HttpMethod::Get);
    assert_eq!(asked[0].url, format!("{SPCLIENT}/nebula/v1/configuration/attributes"));
    assert_eq!(header(&asked[0], "accept"), ["application/x-protobuf"]);
}

#[tokio::test]
async fn what_the_server_does_not_say_has_the_value_of_the_official_client() {
    let (client, _) =
        script([answer(&[("incognito_mode_timeout", Kind::Text("0")), ("public-toplist", Kind::Text("2"))])]);
    let s = client.account_settings().await.unwrap();
    assert!(s.allow_explicit && !s.explicit_locked && s.autoplay && !s.share_activity && !s.top_artists);
    assert_eq!((s.all_followers, s.new_playlists_public, s.private_session_seconds), (None, None, None));
    assert_eq!(s.jam, Tier::None);
    assert!(!s.lossless);

    let (client, _) = script([answer(&[("audio-quality", Kind::Text("1"))])]);
    assert!(!client.account_settings().await.unwrap().lossless, "very high is the best it may have");

    let (client2, _) = script([answer(&[("publish-activity", Kind::Text("true"))])]);
    assert_eq!(client2.account_settings().await.unwrap().all_followers, Some(true));
}

#[tokio::test]
async fn an_empty_or_refused_answer_is_no_settings() {
    let (client, _) = script([(200, vec![]), (403, vec![]), (200, vec![0xff])]);
    assert!(matches!(client.account_settings().await, Err(ApiError::Decode(_))));
    assert!(client.account_settings().await.is_err());
    assert!(client.account_settings().await.is_err());
}

#[tokio::test]
async fn a_setting_is_written_with_its_own_words() {
    type Written = &'static [(&'static str, &'static str)];
    let cases: [(AccountSetting, bool, Written); 8] = [
        (Explicit, true, &[("filter-explicit-content", "0")]),
        (Explicit, false, &[("filter-explicit-content", "1")]),
        (Autoplay, false, &[("autoplay", "0")]),
        (Activity, false, &[("share-listening-activity", "false")]),
        (Audience, false, &[("publish-activity", "0"), ("share-listening-activity", "true")]),
        (Audience, true, &[("publish-activity", "1"), ("share-listening-activity", "true")]),
        (TopArtists, true, &[("public-toplist", "1")]),
        (NewPlaylists, false, &[("publish-playlist", "0")]),
    ];
    for (setting, to, sent) in cases {
        let (client, script) = script(sent.iter().map(|_| (200, vec![])));
        client.set_account_setting(setting, to).await.unwrap();
        let asked = script.asked();
        assert_eq!(asked.len(), sent.len());
        for (request, (key, value)) in asked.iter().zip(sent) {
            assert_eq!(request.method, HttpMethod::Put);
            assert_eq!(request.url, format!("{SPCLIENT}/clientsettings/api/v1/"));
            assert_eq!(header(request, "content-type"), ["application/x-protobuf"]);
            assert!(!request.coalesce);
            let mut new = Vec::new();
            text(&mut new, 4, value);
            assert_eq!(read(request.body.as_ref().unwrap()), [bytes(1, key), Field::Bytes(2, new)]);
        }
    }
}

#[tokio::test]
async fn the_audience_is_not_shared_with_when_it_could_not_be_chosen() {
    let (client, script) = script([(403, vec![])]);
    assert!(client.set_account_setting(Audience, false).await.is_err());
    assert_eq!(script.asked().len(), 1);
}
