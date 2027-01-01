//! Shuffle of each list: the exact requests, the stored choices and the messages about them. Everything is invented.

mod common;

use common::*;
use gravify_api::list_shuffle::pushed;
use gravify_api::{ApiError, HttpMethod};
use gravify_model::{ListShuffle, Uri};

const SERVICE: &str = "/playback-settings/spotify.playbacksettings.PlaybackSettingsService";
const ARTIST: &str = "spotify:list:popular-release-segments-main-roles:artist_";

fn value(field: u64, v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    num(&mut out, field, v);
    out
}

/// One list with its settings: number, value, time of the change.
fn kept(out: &mut (Vec<u8>, Vec<u8>), id: &str, settings: &[(u64, Vec<u8>, u64)], packed: bool) {
    text(&mut out.0, 1, id);
    let mut fields = Vec::new();
    for (number, of) in [(1, 0), (3, 2)] {
        let numbers = settings.iter().map(|s| if of == 0 { s.0 } else { s.2 });
        if packed {
            let mut all = Vec::new();
            numbers.for_each(|n| varint(&mut all, n));
            text(&mut fields, number, all);
        } else {
            numbers.for_each(|n| num(&mut fields, number, n));
        }
    }
    settings.iter().for_each(|s| text(&mut fields, 2, &s.1));
    text(&mut out.1, 2, fields);
}

fn choice(list: Uri, on: Option<bool>, smart: Option<bool>) -> ListShuffle {
    ListShuffle { list, on, smart }
}

fn local_files() -> Uri {
    Uri::parse("spotify:collection:local-files").unwrap()
}

#[tokio::test]
async fn the_choices_of_the_account_are_read_newest_first() {
    let mut out = Default::default();
    kept(&mut out, "spotify:playlist:old", &[(4, value(2, 1), 1_700_000_000_000)], true);
    kept(&mut out, "spotify:album:smart", &[(4, value(2, 1), 5), (5, value(3, 1), 1_700_000_000_009)], true);
    kept(&mut out, "spotify:collection:tracks", &[(5, value(3, 0), 7), (4, value(2, 0), 8)], false);
    kept(&mut out, &format!("{ARTIST}x"), &[(4, Vec::new(), 6)], true);
    // The speed of a show, a choice under a name that no page looks at, and something nobody knows.
    kept(&mut out, "spotify:show:s", &[(3, vec![0x25, 0, 0, 0xc0, 0x3f], 9)], true);
    kept(&mut out, "spotify:artist:x", &[(4, value(2, 1), 9)], true);
    kept(&mut out, "spotify:playlist:old:recommended", &[(4, value(2, 0), 9)], true);
    kept(&mut out, "GLOBAL", &[(4, value(2, 1), 9)], true);
    kept(&mut out, "spotify:local-files", &[(4, value(2, 1), 3)], true);
    kept(&mut out, "spotify:playlist:speed", &[(3, vec![0x25, 0, 0, 0xc0, 0x3f], 9), (99, Vec::new(), 9)], true);
    let (client, script) = script([(200, [out.0, out.1].concat())]);
    assert_eq!(
        client.list_shuffles().await.unwrap(),
        [
            choice(Uri::album("smart"), Some(true), Some(true)),
            choice(Uri::playlist("old"), Some(true), None),
            choice(Uri::liked_songs(), Some(false), Some(false)),
            choice(Uri::artist("x"), Some(false), None),
            choice(local_files(), Some(true), None),
        ]
    );
    let asked = script.asked();
    assert_eq!(
        (asked[0].method, &*asked[0].url),
        (HttpMethod::Post, &*format!("{SPCLIENT}{SERVICE}/GetAllStoredContentValues"))
    );
    assert_eq!(read(asked[0].body.as_ref().unwrap()), [Field::Num(1, 1000)]);
}

#[tokio::test]
async fn nothing_kept_is_an_answer_and_a_broken_or_refused_one_is_not() {
    let (client, _) = script([(200, Vec::new()), (200, vec![0xff]), (403, Vec::new())]);
    assert_eq!(client.list_shuffles().await.unwrap(), []);
    assert!(matches!(client.list_shuffles().await, Err(ApiError::Decode(_))));
    assert!(client.list_shuffles().await.is_err());
}

#[tokio::test]
async fn a_choice_is_written_under_the_name_that_the_official_page_uses() {
    for (list, id) in [
        (Uri::playlist("p"), "spotify:playlist:p".to_owned()),
        (Uri::parse("spotify:user:somebody:playlist:p").unwrap(), "spotify:playlist:p".to_owned()),
        (Uri::album("a"), "spotify:album:a".to_owned()),
        (Uri::liked_songs(), "spotify:collection:tracks".to_owned()),
        (Uri::artist("x"), format!("{ARTIST}x")),
        (local_files(), "spotify:local-files".to_owned()),
    ] {
        let (client, script) = script([(200, Vec::new())]);
        client.set_list_shuffle(&list, true, false).await.unwrap();
        let asked = script.asked();
        assert_eq!(asked[0].url, format!("{SPCLIENT}{SERVICE}/WriteContentValue"));
        let field = |setting, kind, v| {
            let mut out = value(1, setting);
            text(&mut out, 2, value(kind, v));
            Field::Bytes(2, out)
        };
        let body = read(asked[0].body.as_ref().unwrap());
        assert_eq!(body, [Field::Bytes(1, id.into_bytes()), field(4, 2, 1), field(5, 3, 0)]);
    }
    let (client, script) = script([]);
    assert!(client.set_list_shuffle(&Uri::show("s"), true, false).await.is_err());
    assert!(script.asked().is_empty());
}

#[test]
fn a_message_says_what_was_changed_elsewhere() {
    let message = |id: &str, settings: &[(u64, Vec<u8>)]| {
        let mut out = Vec::new();
        text(&mut out, 2, id);
        for (number, v) in settings {
            let mut field = value(1, *number);
            text(&mut field, 2, v);
            num(&mut field, 3, 1_700_000_000_000);
            text(&mut out, 3, field);
        }
        out
    };
    let topic = "playback-settings/content-settings-update";
    let on = message("spotify:playlist:p", &[(4, value(2, 1))]);
    assert_eq!(pushed(topic, &on), Some(choice(Uri::playlist("p"), Some(true), None)));
    assert_eq!(pushed("playback-settings/content-settings-update-more", &on), None);
    assert_eq!(pushed("playback-settings/user-settings-update", &on), None);
    assert_eq!(pushed(topic, &message("spotify:show:s", &[(4, value(2, 1))])), None);
    assert_eq!(pushed(topic, &message("spotify:playlist:p", &[(3, Vec::new())])), None);
    assert_eq!(pushed(topic, &[0xff]), None);
}
