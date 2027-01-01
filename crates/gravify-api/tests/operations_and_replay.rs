//! Replay snapshot hit/miss tests and invented-fixture parsing/operation tests
//! covering every `SpotifyClient` operation.

use async_trait::async_trait;
use gravify_api::client::SpotifyClient;
use gravify_api::transport::{
    ManifestEntry, ReplayTransport, SnapshotSource, Transport, TransportRequest, TransportResponse,
};
use gravify_api::ApiError;
use gravify_model::*;
use ring::digest::{digest, SHA256};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Snapshot fixture builder (all invented data, zero personal account data)

struct SnapshotBuilder {
    dir: TempDir,
    entries: Vec<ManifestEntry>,
    next_seq: u64,
}

impl SnapshotBuilder {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("bodies")).unwrap();
        Self { dir, entries: Vec::new(), next_seq: 1 }
    }

    fn write_body(&self, bytes: &[u8]) -> String {
        let sha = hex::encode(digest(&SHA256, bytes).as_ref());
        fs::write(self.dir.path().join("bodies").join(&sha), bytes).unwrap();
        sha
    }

    fn add_graphql(&mut self, operation: &str, variables: Value, body: &Value) -> &mut Self {
        let raw = serde_json::to_vec(body).unwrap();
        let sha = self.write_body(&raw);
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.push(ManifestEntry {
            seq,
            source: SnapshotSource::Http,
            method: "POST".into(),
            url: "https://api-partner.spotify.com/pathfinder/v2/query".into(),
            operation: Some(operation.into()),
            variables: Some(variables),
            request_body_file: None,
            status: 200,
            content_type: Some("application/json".into()),
            body_file: Some(sha),
        });
        self
    }

    fn add_http_bytes(&mut self, method: &str, url: &str, status: u16, content_type: &str, bytes: &[u8]) -> &mut Self {
        let sha = self.write_body(bytes);
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.push(ManifestEntry {
            seq,
            source: SnapshotSource::Http,
            method: method.into(),
            url: url.into(),
            operation: None,
            variables: None,
            request_body_file: None,
            status,
            content_type: Some(content_type.into()),
            body_file: Some(sha),
        });
        self
    }

    fn add_http_json(&mut self, method: &str, url: &str, body: &Value) -> &mut Self {
        let raw = serde_json::to_vec(body).unwrap();
        self.add_http_bytes(method, url, 200, "application/json", &raw)
    }

    fn add_bridge(&mut self, service_method: &str, content_type: &str, bytes: &[u8]) -> &mut Self {
        let sha = self.write_body(bytes);
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.push(ManifestEntry {
            seq,
            source: SnapshotSource::Bridge,
            method: "POST".into(),
            url: service_method.into(),
            operation: None,
            variables: None,
            request_body_file: None,
            status: 200,
            content_type: Some(content_type.into()),
            body_file: Some(sha),
        });
        self
    }

    fn finish(self) -> (TempDir, ReplayTransport) {
        let mut lines = String::new();
        for e in &self.entries {
            lines.push_str(&serde_json::to_string(e).unwrap());
            lines.push('\n');
        }
        fs::write(self.dir.path().join("manifest.jsonl"), lines).unwrap();
        let replay = ReplayTransport::open(self.dir.path()).unwrap();
        (self.dir, replay)
    }
}

// Minimal protobuf encoder for invented /user-profile-view/v3 fixtures
fn pb_varint(buf: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            buf.push(b);
            break;
        }
        buf.push(b | 0x80);
    }
}
fn pb_num(buf: &mut Vec<u8>, field: u32, v: u64) {
    pb_varint(buf, (field as u64) << 3);
    pb_varint(buf, v);
}
fn pb_bytes(buf: &mut Vec<u8>, field: u32, data: &[u8]) {
    pb_varint(buf, ((field as u64) << 3) | 2);
    pb_varint(buf, data.len() as u64);
    buf.extend_from_slice(data);
}
fn pb_str(buf: &mut Vec<u8>, field: u32, s: &str) {
    pb_bytes(buf, field, s.as_bytes());
}

fn encode_person_msg(uri: &str, name: &str, img: &str) -> Vec<u8> {
    let mut b = Vec::new();
    pb_str(&mut b, 1, uri);
    pb_str(&mut b, 2, name);
    pb_str(&mut b, 3, img);
    b
}

fn encode_people_list_msg(people: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut b = Vec::new();
    for (uri, name, img) in people {
        let item = encode_person_msg(uri, name, img);
        pb_bytes(&mut b, 1, &item);
    }
    b
}

fn encode_profile_playlist_msg(uri: &str, name: &str, img: &str, followers: u64, owner: &str) -> Vec<u8> {
    let mut b = Vec::new();
    pb_str(&mut b, 1, uri);
    pb_str(&mut b, 2, name);
    pb_str(&mut b, 3, img);
    pb_num(&mut b, 4, followers);
    pb_str(&mut b, 5, owner);
    pb_str(&mut b, 6, "spotify:user:demo_user");
    b
}

fn sample_track_json(id: &str, name: &str, duration_ms: u64) -> Value {
    json!({
        "__typename": "Track",
        "uri": format!("spotify:track:{id}"),
        "name": name,
        "artists": { "items": [{ "uri": "spotify:artist:art1", "profile": { "name": "Synth Band" } }] },
        "albumOfTrack": {
            "uri": "spotify:album:alb1",
            "name": "Neon Nights",
            "coverArt": {
                "sources": [{ "url": "https://img.example/alb1.jpg", "width": 300, "height": 300 }],
                "extractedColors": { "colorRaw": { "hex": "#123456" } }
            }
        },
        "duration": { "totalMilliseconds": duration_ms },
        "playability": { "playable": true },
        "contentRating": { "label": "EXPLICIT" },
        "trackNumber": 2,
        "discNumber": 1,
        "playcount": "98765"
    })
}

// ---------------------------------------------------------------------------
// ReplayTransport tests (hits, misses, key normalization, multi-seq, bridge, redaction)

#[tokio::test]
async fn replay_hits_normalized_variables_sorted_query_multi_seq_bridge_and_redacted_misses() {
    let mut sb = SnapshotBuilder::new();
    // GraphQL entry with keys in one order, recorded twice (seq 1 and seq 2).
    sb.add_graphql("getTrack", json!({ "b": 2, "a": { "z": true, "y": "hi" } }), &json!({ "version": 1 }));
    sb.add_graphql("getTrack", json!({ "b": 2, "a": { "z": true, "y": "hi" } }), &json!({ "version": 2 }));
    // HTTP entry with unsorted query params.
    sb.add_http_json(
        "GET",
        "https://spclient.wg.spotify.com/demo/path?beta=2&alpha=1",
        &json!({ "matched": "sorted-query" }),
    );
    // Bridge entry.
    sb.add_bridge("spotify.player.esperanto.proto.ContextPlayer.GetState", "application/x-protobuf", b"proto-state-v1");

    let (_dir, replay) = sb.finish();
    assert_eq!(replay.entries().len(), 4);

    // 1. GraphQL match with differently ordered keys advances seq 1 -> seq 2 -> repeats seq 2.
    let gql_req = TransportRequest::post_json("https://api-partner.spotify.com/pathfinder/v2/query", &json!({}))
        .unwrap()
        .with_operation("getTrack", json!({ "a": { "y": "hi", "z": true }, "b": 2 }));

    assert_eq!(replay.send(gql_req.clone()).await.unwrap().json().unwrap()["version"], 1);
    assert_eq!(replay.send(gql_req.clone()).await.unwrap().json().unwrap()["version"], 2);
    assert_eq!(replay.send(gql_req).await.unwrap().json().unwrap()["version"], 2);

    // 2. HTTP match by method + host + path + sorted query (different param order & host case).
    let http_req = TransportRequest::get("https://SPCLIENT.WG.SPOTIFY.COM/demo/path?alpha=1&beta=2");
    assert_eq!(replay.send(http_req).await.unwrap().json().unwrap()["matched"], "sorted-query");

    // 3. Bridge replay entry (and reset_cursors rewinds multi-seq back to seq 1).
    let bridge = replay.replay_bridge("spotify.player.esperanto.proto.ContextPlayer.GetState").unwrap();
    assert_eq!(bridge.body, b"proto-state-v1");

    replay.reset_cursors();
    let gql_again = TransportRequest::post_json("https://api-partner.spotify.com/pathfinder/v2/query", &json!({}))
        .unwrap()
        .with_operation("getTrack", json!({ "b": 2, "a": { "z": true, "y": "hi" } }));
    assert_eq!(replay.send(gql_again).await.unwrap().json().unwrap()["version"], 1);

    // 4. Missing GraphQL variables -> typed ReplayMiss, never hits network.
    let miss_gql = TransportRequest::post_json("https://api-partner.spotify.com/pathfinder/v2/query", &json!({}))
        .unwrap()
        .with_operation("getTrack", json!({ "uri": "spotify:track:missing", "access_token": "leak_me" }));
    let err = replay.send(miss_gql).await.unwrap_err();
    assert!(matches!(err, ApiError::ReplayMiss { ref operation, .. } if operation.as_deref() == Some("getTrack")));
    assert!(!err.to_string().contains("leak_me"));
    if let ApiError::ReplayMiss { variables: Some(v), .. } = err {
        assert_eq!(v["access_token"], "<redacted>");
    }

    // 5. Missing HTTP URL with embedded token -> typed ReplayMiss with token redacted.
    let miss_http =
        TransportRequest::get("https://spclient.wg.spotify.com/missing?access_token=secret_query_tok&foo=bar");
    let err = replay.send(miss_http).await.unwrap_err();
    assert!(matches!(err, ApiError::ReplayMiss { .. }));
    assert!(!err.to_string().contains("secret_query_tok"), "{err}");
    assert!(!err.to_string().contains("foo=bar"), "query values must stay private");

    // 6. Missing bridge entry -> typed ReplayMiss.
    assert!(matches!(replay.replay_bridge("spotify.missing.Method"), Err(ApiError::ReplayMiss { .. })));

    // Verify corrupt manifest returns ReplayCorrupt.
    let bad = TempDir::new().unwrap();
    fs::write(bad.path().join("manifest.jsonl"), "not-json\n").unwrap();
    assert!(matches!(ReplayTransport::open(Path::new(bad.path())), Err(ApiError::ReplayCorrupt(_))));
}

// ---------------------------------------------------------------------------
// Invented-fixture operation & parser tests

#[tokio::test]
async fn operations_home_and_browse() {
    let mut sb = SnapshotBuilder::new();
    let recents_entity = json!({
        "__typename": "Entity",
        "uri": "spotify:playlist:recent1",
        "identityTrait": {
            "name": "Focus Flow",
            "type": "Playlist",
            "contributors": { "items": [{ "name": "Spotify" }] }
        },
        "visualIdentityTrait": {
            "squareCoverImage": {
                "image": {
                    "data": {
                        "__typename": "ImageV2",
                        "sources": [{ "url": "https://img.example/focus.jpg", "maxWidth": 300, "maxHeight": 300 }]
                    }
                }
            }
        }
    });
    sb.add_graphql(
        "home",
        json!({
            "includeHomeChapterVideoCards": false,
            "homeEndUserIntegration": "INTEGRATION_DESKTOP",
            "timeZone": "UTC",
            "sp_t": "",
            "facet": "",
            "sectionItemsLimit": 10,
            "includeEpisodeContentRatingsV2": true
        }),
        &json!({
            "data": {
                "home": {
                    "greeting": { "transformedLabel": "Good evening" },
                    "homeChips": [
                        { "id": "music", "label": { "transformedLabel": "Music" } }
                    ],
                    "sectionContainer": {
                        "sections": {
                            "items": [
                                {
                                    "uri": "spotify:section:sec1",
                                    "data": { "title": { "transformedLabel": "Made For You" } },
                                    "sectionItems": {
                                        "totalCount": 12,
                                        "items": [{
                                            "uri": "spotify:playlist:pl1",
                                            "content": {
                                                "data": {
                                                    "__typename": "Playlist",
                                                    "uri": "spotify:playlist:pl1",
                                                    "name": "Daily Mix 1",
                                                    "ownerV2": { "data": { "name": "Spotify" } },
                                                    "images": { "items": [{ "sources": [{ "url": "https://img.example/pl1.jpg", "width": 300, "height": 300 }] }] }
                                                }
                                            }
                                        }]
                                    }
                                },
                                {
                                    "uri": "spotify:section:recents",
                                    "data": { "__typename": "HomeRecentlyPlayedSectionData", "title": { "transformedLabel": "Recently Played" } },
                                    "sectionItems": {
                                        "totalCount": 1,
                                        "items": [{
                                            "uri": "spotify:list:recents:main",
                                            "content": {
                                                "__typename": "ListResponseWrapper",
                                                "data": {
                                                    "__typename": "List",
                                                    "uri": "spotify:list:recents:main",
                                                    "items": {
                                                        "totalCount": 1,
                                                        "items": [{
                                                            "uid": "r1",
                                                            "entity": {
                                                                "__typename": "EntityResponseWrapper",
                                                                "_uri": "spotify:playlist:recent1",
                                                                "data": recents_entity
                                                            }
                                                        }]
                                                    }
                                                }
                                            }
                                        }]
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "homeSection",
        json!({
            "includeHomeChapterVideoCards": false,
            "uri": "spotify:section:sec1",
            "homeEndUserIntegration": "INTEGRATION_DESKTOP",
            "timeZone": "UTC",
            "sp_t": "",
            "sectionItemsOffset": 0,
            "sectionItemsLimit": 5,
            "includeEpisodeContentRatingsV2": true
        }),
        &json!({
            "data": {
                "homeSections": {
                    "sections": [{
                        "uri": "spotify:section:sec1",
                        "data": { "title": { "transformedLabel": "Made For You" } },
                        "sectionItems": {
                            "totalCount": 12,
                            "items": [{
                                "uri": "spotify:album:alb1",
                                "content": {
                                    "data": {
                                        "__typename": "Album",
                                        "uri": "spotify:album:alb1",
                                        "name": "Midnight Drive",
                                        "artists": { "items": [{ "uri": "spotify:artist:a1", "profile": { "name": "Echo" } }] },
                                        "coverArt": { "sources": [{ "url": "https://img.example/a.jpg", "width": 640, "height": 640 }] }
                                    }
                                }
                            }]
                        }
                    }]
                }
            }
        }),
    );

    sb.add_graphql(
        "browseAll",
        json!({
            "pagePagination": { "offset": 0, "limit": 10 },
            "sectionPagination": { "offset": 0, "limit": 99 },
            "browseEndUserIntegration": "INTEGRATION_DESKTOP"
        }),
        &json!({
            "data": {
                "browseStart": {
                    "sections": {
                        "items": [{
                            "sectionItems": {
                                "items": [{
                                    "uri": "spotify:page:rock",
                                    "content": {
                                        "data": {
                                            "data": {
                                                "cardRepresentation": {
                                                    "title": { "transformedLabel": "Rock" },
                                                    "backgroundColor": { "hex": "#e8115b" },
                                                    "artwork": { "sources": [{ "url": "https://img.example/rock.jpg", "width": 274, "height": 274 }] }
                                                }
                                            }
                                        }
                                    }
                                }]
                            }
                        }]
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "browsePage",
        json!({
            "pagePagination": { "offset": 0, "limit": 10 },
            "sectionPagination": { "offset": 0, "limit": 10 },
            "uri": "spotify:page:rock",
            "browseEndUserIntegration": "INTEGRATION_DESKTOP",
            "includeEpisodeContentRatingsV2": true
        }),
        &json!({
            "data": {
                "browse": {
                    "header": {
                        "title": { "transformedLabel": "Rock" },
                        "color": { "hex": "#e8115b" }
                    },
                    "sections": {
                        "totalCount": 1,
                        "items": [{
                            "uri": "spotify:section:rock-top",
                            "data": { "title": { "transformedLabel": "Top Rock" } },
                            "sectionItems": { "totalCount": 1, "items": [] }
                        }]
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "browseSection",
        json!({
            "pagination": { "offset": 0, "limit": 20 },
            "uri": "spotify:section:rock-top",
            "browseEndUserIntegration": "INTEGRATION_DESKTOP",
            "includeEpisodeContentRatingsV2": true
        }),
        &json!({
            "data": {
                "browseSection": {
                    "uri": "spotify:section:rock-top",
                    "data": { "title": { "transformedLabel": "Top Rock" } },
                    "sectionItems": {
                        "totalCount": 1,
                        "items": [{
                            "uri": "spotify:artist:r1",
                            "content": { "data": { "__typename": "Artist", "uri": "spotify:artist:r1", "profile": { "name": "The Sparks" } } }
                        }]
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "feedBaselineLookup",
        json!({ "uris": ["spotify:album:alb1"] }),
        &json!({
            "data": {
                "lookup": [{
                    "__typename": "AlbumResponseWrapper",
                    "_uri": "spotify:album:alb1",
                    "data": {
                        "__typename": "Album",
                        "previewItems": {
                            "items": [{
                                "__typename": "TrackResponseWrapper",
                                "data": {
                                    "__typename": "Track",
                                    "uri": "spotify:track:prev1",
                                    "name": "Preview Song",
                                    "albumOfTrack": {
                                        "coverArt": {
                                            "sources": [{ "url": "https://img.example/p1.jpg", "width": 300, "height": 300 }],
                                            "extractedColors": { "colorDark": { "hex": "#223344" } }
                                        }
                                    },
                                    "previews": { "audioPreviews": { "items": [{ "url": "https://audio.example/p1.mp3" }] } },
                                    "canvas": { "url": "https://canvas.example/p1.mp4" }
                                }
                            }]
                        }
                    }
                }]
            }
        }),
    );

    sb.add_graphql(
        "lookupChildEntities",
        json!({ "uris": ["spotify:playlist:recent1"] }),
        &json!({
            "data": {
                "lookupEntities": [{
                    "__typename": "Entity",
                    "uri": "spotify:playlist:recent1",
                    "visualIdentityTrait": {
                        "__typename": "VisualIdentityTrait",
                        "squareCoverImage": {
                            "image": {
                                "data": {
                                    "__typename": "ImageV2",
                                    "sources": [{ "url": "https://img.example/child.jpg", "maxWidth": 300, "maxHeight": 300 }]
                                }
                            }
                        }
                    }
                }]
            }
        }),
    );

    let (_dir, replay) = sb.finish();
    // Even if transport has a language_code, home/homeSection must not emit a locale key.
    let client = SpotifyClient::new(Arc::new(replay.with_language_code("en")));

    let home = client.home(None, "UTC").await.unwrap();
    assert_eq!(home.greeting.as_ref(), "Good evening");
    assert_eq!(home.chips.len(), 1);
    assert_eq!(home.sections[0].items[0].title.as_ref(), "Daily Mix 1");
    assert_eq!(home.sections[1].items.len(), 1);
    assert_eq!(home.sections[1].items[0].title.as_ref(), "Focus Flow");
    assert!(!home.sections[1].items[0].images.is_empty());

    let sec =
        client.home_section(&Uri::parse("spotify:section:sec1").unwrap(), "UTC", PageCursor::first(5)).await.unwrap();
    assert_eq!(sec.items[0].title.as_ref(), "Midnight Drive");
    assert_eq!(sec.next_cursor, Some(PageCursor::new(1, 5)));

    let cats = client.browse_categories().await.unwrap();
    assert_eq!(cats.len(), 1);
    assert_eq!(cats[0].title.as_ref(), "Rock");
    assert_eq!(cats[0].color, Some(RgbColor::new(0xe8, 0x11, 0x5b)));

    let page = client.browse_page(&Uri::parse("spotify:page:rock").unwrap(), PageCursor::first(10)).await.unwrap();
    assert_eq!(page.title.as_ref(), "Rock");
    assert_eq!(page.sections.len(), 1);

    let bsec =
        client.browse_section(&Uri::parse("spotify:section:rock-top").unwrap(), PageCursor::first(20)).await.unwrap();
    assert_eq!(bsec.items[0].title.as_ref(), "The Sparks");
    let expanded =
        client.browse_page(&Uri::parse("spotify:section:rock-top").unwrap(), PageCursor::first(20)).await.unwrap();
    assert_eq!(expanded.sections, vec![bsec]);

    let baseline = client.feed_baseline_lookup(&[Uri::album("alb1")]).await.unwrap();
    assert_eq!(baseline.len(), 1);
    assert_eq!(baseline[0].preview_items[0].name.as_ref(), "Preview Song");
    assert_eq!(baseline[0].preview_items[0].audio_preview_url.as_deref(), Some("https://audio.example/p1.mp3"));

    let children = client.lookup_child_entities(&[Uri::playlist("recent1")]).await.unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].uri, Uri::playlist("recent1"));
    assert_eq!(children[0].images.largest(), Some("https://img.example/child.jpg"));
}

#[tokio::test]
async fn operations_search_all_tabs_suggestions_and_recent() {
    let mut sb = SnapshotBuilder::new();
    let tab_vars = |limit: u64, include_pre_releases: bool| {
        json!({
            "searchTerm": "synth",
            "offset": 0,
            "limit": limit,
            "numberOfTopResults": 20,
            "includeAudiobooks": true,
            "includePreReleases": include_pre_releases,
            "includeAlbumPreReleases": false,
            "includeAuthors": true,
            "includeEpisodeContentRatingsV2": true
        })
    };

    sb.add_graphql(
        "searchTopResultsList",
        json!({
            "query": "synth",
            "offset": 0,
            "limit": 50,
            "numberOfTopResults": 50,
            "includeAudiobooks": true,
            "includeArtistHasConcertsField": false,
            "includePreReleases": true,
            "includeAlbumPreReleases": false,
            "includeAuthors": true,
            "includeEpisodeContentRatingsV2": true,
            "isPrefix": null,
            "sectionFilters": ["GENERIC", "VIDEO_CONTENT"]
        }),
        &json!({
            "data": {
                "searchV2": {
                    "chipOrder": { "items": [{ "typeName": "TRACKS" }, { "typeName": "ARTISTS" }] },
                    "topResultsV2": {
                        "itemsV2": [
                            { "item": { "data": sample_track_json("t1", "Neon Pulse", 210_000) } },
                            { "item": { "__typename": "ArtistResponseWrapper", "data": { "__typename": "Artist", "uri": "spotify:artist:ar1", "profile": { "name": "Synth Band" } } } },
                            {
                                "item": {
                                    "__typename": "SearchSectionEntity",
                                    "data": {
                                        "sectionType": "GENERIC",
                                        "title": { "transformedLabel": "Featuring Synth Band" },
                                        "attributionUri": "spotify:artist:ar1",
                                        "items": [
                                            { "__typename": "PlaylistResponseWrapper", "data": { "__typename": "Playlist", "uri": "spotify:playlist:p1", "name": "Synth Mix" } }
                                        ]
                                    }
                                }
                            }
                        ]
                    },
                    "tracksV2": { "totalCount": 25 },
                    "albumsV2": { "totalCount": 4 },
                    "artists": { "totalCount": 3 },
                    "playlists": { "totalCount": 2 },
                    "users": { "totalCount": 1 },
                    "podcasts": { "totalCount": 1 },
                    "audiobooks": { "totalCount": 1 },
                    "episodes": { "totalCount": 1 },
                    "authors": { "totalCount": 1 },
                    "genres": { "totalCount": 1 }
                }
            }
        }),
    );

    for (op, field, lim, pre_rel, item) in [
        (
            "searchTracks",
            "tracksV2",
            20,
            false,
            json!({ "item": { "data": sample_track_json("t2", "Pulse 2", 180_000) } }),
        ),
        (
            "searchAlbums",
            "albumsV2",
            30,
            false,
            json!({ "data": { "__typename": "Album", "uri": "spotify:album:a2", "name": "Alb 2" } }),
        ),
        (
            "searchArtists",
            "artists",
            30,
            false,
            json!({ "data": { "__typename": "Artist", "uri": "spotify:artist:ar2", "profile": { "name": "Art 2" } } }),
        ),
        (
            "searchPlaylists",
            "playlists",
            30,
            false,
            json!({ "data": { "__typename": "Playlist", "uri": "spotify:playlist:p2", "name": "Pl 2" } }),
        ),
        (
            "searchUsers",
            "users",
            30,
            false,
            json!({ "data": { "__typename": "User", "uri": "spotify:user:u2", "username": "u2" } }),
        ),
        (
            "searchPodcasts",
            "podcasts",
            30,
            false,
            json!({ "data": { "__typename": "Podcast", "uri": "spotify:show:s2", "name": "Show 2" } }),
        ),
        (
            "searchAudiobooks",
            "audiobooks",
            30,
            true,
            json!({ "data": { "__typename": "Audiobook", "uri": "spotify:audiobook:b2", "name": "Book 2" } }),
        ),
        (
            "searchAuthors",
            "authors",
            30,
            false,
            json!({ "data": { "__typename": "AuthorV2", "uri": "spotify:author:au2", "name": "Auth 2", "visualIdentity": { "squareCoverImage": { "image": { "data": { "sources": [{ "url": "https://img.example/au2.jpg", "maxWidth": 300, "maxHeight": 300 }] } } } } } }),
        ),
        (
            "searchGenres",
            "genres",
            30,
            false,
            json!({ "data": { "__typename": "Genre", "uri": "spotify:genre:g2", "name": "Genre 2" } }),
        ),
    ] {
        sb.add_graphql(
            op,
            tab_vars(lim, pre_rel),
            &json!({ "data": { "searchV2": { field: { "totalCount": 1, "items": [item] } } } }),
        );
    }

    // searchFullEpisodes has strictly 4 variables.
    sb.add_graphql(
        "searchFullEpisodes",
        json!({
            "searchTerm": "synth",
            "offset": 0,
            "limit": 30,
            "includeEpisodeContentRatingsV2": true
        }),
        &json!({ "data": { "searchV2": { "episodes": { "totalCount": 1, "items": [{ "data": { "__typename": "Episode", "uri": "spotify:episode:e2", "name": "Ep 2" } }] } } } }),
    );

    sb.add_graphql(
        "searchSuggestions",
        json!({
            "query": "syn",
            "offset": 0,
            "limit": 30,
            "numberOfTopResults": 30,
            "includeAuthors": true,
            "includeAlbumPreReleases": false,
            "includeEpisodeContentRatingsV2": true
        }),
        &json!({
            "data": {
                "searchV2": {
                    "topResultsV2": {
                        "itemsV2": [
                            { "item": { "data": { "__typename": "SearchAutoCompleteQuery", "text": "synthwave" } } },
                            { "item": { "data": { "__typename": "Artist", "uri": "spotify:artist:ar1", "profile": { "name": "Synth Band" } } } }
                        ]
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "recentSearches",
        json!({ "limit": 50, "includeAuthors": true, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "recentSearches": {
                    "recentSearchesItems": {
                        "items": [{ "data": { "__typename": "Artist", "uri": "spotify:artist:ar1", "profile": { "name": "Synth Band" } } }]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "saveRecentSearches",
        json!({ "uris": ["spotify:artist:ar1"] }),
        &json!({ "data": { "saveToRecentSearches": { "__typename": "EmptyResponse" } } }),
    );
    sb.add_graphql(
        "removeRecentSearches",
        json!({ "uris": ["spotify:artist:ar1"] }),
        &json!({ "data": { "removeFromRecentSearches": { "__typename": "EmptyResponse" } } }),
    );

    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));

    let all = client.search("synth", SearchTab::All, PageCursor::first(SearchTab::All.default_limit())).await.unwrap();
    assert!(matches!(all.top_result, Some(SearchTopResult::Track(_))));
    assert_eq!(all.top_results.len(), 2);
    assert_eq!(all.sections.len(), 1);
    assert_eq!(all.sections[0].items[0].title.as_ref(), "Synth Mix");
    assert_eq!(all.chip_order.len(), 2);
    assert_eq!(all.tracks.total, Some(25));

    for tab in SearchTab::ALL_TABS.into_iter().skip(1) {
        let res = client.search("synth", tab, PageCursor::first(tab.default_limit())).await.unwrap();
        let non_empty = !res.tracks.is_empty()
            || !res.albums.is_empty()
            || !res.artists.is_empty()
            || !res.playlists.is_empty()
            || !res.profiles.is_empty()
            || !res.podcasts.is_empty()
            || !res.audiobooks.is_empty()
            || !res.episodes.is_empty()
            || !res.authors.is_empty()
            || !res.genres.is_empty();
        assert!(non_empty, "expected non-empty result for tab {tab:?}");
        if tab == SearchTab::Authors {
            assert_eq!(res.authors.items[0].images.largest(), Some("https://img.example/au2.jpg"));
        }
    }

    let sug = client.search_suggestions("syn").await.unwrap();
    assert_eq!(sug.completions.len(), 1);
    assert_eq!(sug.completions[0].as_ref(), "synthwave");
    assert_eq!(sug.entities[0].title.as_ref(), "Synth Band");

    let recent = client.recent_searches(50).await.unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].uri, Uri::artist("ar1"));

    client.save_recent_searches(&[Uri::artist("ar1")]).await.unwrap();
    client.remove_recent_searches(&[Uri::artist("ar1")]).await.unwrap();
}

#[tokio::test]
async fn operations_album_track_artist_discography_and_shelves() {
    let mut sb = SnapshotBuilder::new();

    sb.add_graphql(
        "getTrack",
        json!({ "uri": "spotify:track:t1", "includeVideoAssociationItems": true, "includeMusicVideoPreviews": false }),
        &json!({ "data": { "trackUnion": sample_track_json("t1", "Starlight", 200_000) } }),
    );
    sb.add_graphql(
        "npvV2TrackSupplementalSections",
        json!({ "trackUri": "spotify:track:t1", "enableRelatedVideos": true, "enableAiDisclosure": false }),
        &json!({
            "data": {
                "trackUnion": {
                    "__typename": "Track",
                    "relatedVideos": { "items": [{ "trackOfVideo": { "data": { "__typename": "Track", "uri": "spotify:track:vid1" } } }] },
                    "artists": { "items": [{ "id": "nobody", "goods": { "concerts": { "items": [] } } }, { "id": "art1", "goods": { "concerts": { "totalCount": 7, "items": [{ "data": { "__typename": "ConcertV2", "uri": "spotify:concert:c1", "title": "Synth Live", "location": { "city": "Berlin", "name": "Arena" }, "startDateIsoString": "2026-09-01T20:00:00Z" } }] } } }] },
                    "merch": { "items": [{ "uri": "spotify:merch:m1", "nameV2": "Vinyl LP", "description": "180g", "url": "https://shop.example/lp" }] }
                }
            }
        }),
    );
    let sample_b62 = "4cOdK2wGLETKBW3PvgPWqT";
    let sample_gid = gravify_api::parsers::base62_to_hex_gid(sample_b62).unwrap();
    sb.add_http_json(
        "GET",
        &format!("https://spclient.wg.spotify.com/metadata/4/track/{sample_gid}?market=from_token"),
        &json!({
            "gid": sample_gid,
            "canonical_uri": format!("spotify:track:{sample_b62}"),
            "name": "Starlight",
            "original_title": "Starlight (Original)",
            "duration": 200000,
            "number": 2,
            "disc_number": 1,
            "explicit": true,
            "popularity": 77,
            "has_lyrics": true,
            "media_type": "AUDIO",
            "external_id": [{ "type": "isrc", "id": "USXYZ2600001" }],
            "artist": [{ "gid": "00000000000000000000000000000001", "name": "Synth Band" }],
            "album": {
                "gid": "00000000000000000000000000000002",
                "name": "Neon Nights",
                "label": "Midnight Records",
                "date": { "year": 2025, "month": 6, "day": 15 },
                "cover_group": {
                    "image": [{ "file_id": "ab67616d0000b273000000000000000000000001", "width": 640, "height": 640 }]
                }
            }
        }),
    );
    sb.add_graphql(
        "getAlbum",
        json!({ "uri": "spotify:album:alb1", "locale": "", "offset": 0, "limit": 50 }),
        &json!({
            "data": {
                "albumUnion": {
                    "uri": "spotify:album:alb1",
                    "name": "Neon Nights",
                    "type": "ALBUM",
                    "date": { "year": 2025, "month": 6, "day": 15, "isoString": "2025-06-15T00:00:00Z" },
                    "label": "Midnight Records",
                    "saved": true,
                    "copyright": { "items": [{ "text": "2025 Midnight Records" }] },
                    "artists": { "items": [{ "uri": "spotify:artist:art1", "profile": { "name": "Synth Band" } }] },
                    "coverArt": { "sources": [{ "url": "https://img.example/alb1.jpg", "width": 640, "height": 640 }] },
                    "tracksV2": {
                        "totalCount": 10,
                        "items": [{ "track": sample_track_json("t1", "Starlight", 200_000) }]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryAlbumTracks",
        json!({ "uri": "spotify:album:alb1", "offset": 0, "limit": 300 }),
        &json!({
            "data": {
                "albumUnion": {
                    "__typename": "Album",
                    "tracksV2": {
                        "totalCount": 2,
                        "items": [
                            { "uid": "u1", "track": sample_track_json("t1", "Starlight", 200_000) },
                            { "uid": "u2", "track": sample_track_json("t2", "Daybreak", 185_000) }
                        ]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryAlbumMerch",
        json!({ "uri": "spotify:album:alb1" }),
        &json!({
            "data": {
                "albumUnion": {
                    "name": "Neon Nights",
                    "merch": {
                        "totalCount": 1,
                        "items": [{ "uri": "spotify:merch:m1", "nameV2": "Neon Tee", "description": "Cotton", "url": "https://shop.example/tee" }]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryArtistOverview",
        json!({ "uri": "spotify:artist:art1", "locale": "", "preReleaseV2": true, "includeMusicVideoPreviews": false }),
        &json!({
            "data": {
                "artistUnion": {
                    "uri": "spotify:artist:art1",
                    "saved": true,
                    "profile": {
                        "name": "Synth Band",
                        "verified": true,
                        "biography": { "text": "<p>Electronic &amp; retro.</p>" },
                        "externalLinks": { "items": [{ "name": "WIKIPEDIA", "url": "https://example.org/wiki" }] }
                    },
                    "stats": {
                        "followers": 42000,
                        "monthlyListeners": 120000,
                        "topCities": { "items": [{ "city": "Berlin", "country": "DE", "numberOfListeners": 8000 }] }
                    },
                    "headerImage": {
                        "data": {
                            "__typename": "ImageV2",
                            "sources": [{ "url": "https://img.example/hdr.jpg", "maxWidth": 2660, "maxHeight": 1140 }]
                        }
                    },
                    "visuals": {
                        "avatarImage": { "sources": [{ "url": "https://img.example/ar1.jpg", "width": 640, "height": 640 }] }
                    },
                    "discography": {
                        "topTracks": { "items": [{ "track": sample_track_json("t1", "Starlight", 200_000) }] },
                        "albums": { "items": [{ "releases": { "items": [{ "uri": "spotify:album:alb1", "name": "Neon Nights", "type": "ALBUM", "date": { "year": 2025 } }] } }] }
                    },
                    "relatedContent": {
                        "appearsOn": { "items": [{ "releases": { "items": [{ "uri": "spotify:album:comp1", "name": "Compilation Without Typename" }] } }] },
                        "relatedArtists": { "items": [{ "uri": "spotify:artist:rel1", "profile": { "name": "Related Without Typename" } }] }
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryArtistDiscographyOverview",
        json!({ "uri": "spotify:artist:art1" }),
        &json!({
            "data": {
                "artistUnion": {
                    "__typename": "Artist",
                    "uri": "spotify:artist:art1",
                    "profile": { "name": "Synth Band" },
                    "discography": {
                        "all": { "totalCount": 14 },
                        "albums": { "totalCount": 4 },
                        "singles": { "totalCount": 8 },
                        "compilations": { "totalCount": 2 }
                    }
                }
            }
        }),
    );

    for (op, field) in [
        ("queryArtistDiscographyAll", "all"),
        ("queryArtistDiscographyAlbums", "albums"),
        ("queryArtistDiscographySingles", "singles"),
        ("queryArtistDiscographyCompilations", "compilations"),
    ] {
        sb.add_graphql(
            op,
            json!({ "uri": "spotify:artist:art1", "offset": 0, "limit": 20, "order": "DATE_DESC" }),
            &json!({
                "data": {
                    "artistUnion": {
                        "discography": {
                            field: {
                                "totalCount": 1,
                                "items": [{
                                    "releases": {
                                        "items": [{
                                            "uri": "spotify:album:rel1",
                                            "name": "Release 1",
                                            "type": "SINGLE",
                                            "date": { "year": 2024 },
                                            "tracks": { "totalCount": 2 }
                                        }]
                                    }
                                }]
                            }
                        }
                    }
                }
            }),
        );
    }

    sb.add_graphql(
        "queryArtistAppearsOn",
        json!({ "uri": "spotify:artist:art1" }),
        &json!({ "data": { "artistUnion": { "relatedContent": { "appearsOn": { "items": [{ "releases": { "items": [{ "uri": "spotify:album:comp1", "name": "Compilation" }] } }] } } } } }),
    );
    sb.add_graphql(
        "queryArtistRelated",
        json!({ "uri": "spotify:artist:art1" }),
        &json!({ "data": { "artistUnion": { "relatedContent": { "relatedArtists": { "items": [{ "uri": "spotify:artist:rel", "profile": { "name": "Related Act" } }] } } } } }),
    );
    sb.add_graphql(
        "queryArtistFeaturing",
        json!({ "uri": "spotify:artist:art1" }),
        &json!({ "data": { "artistUnion": { "relatedContent": { "featuringV2": { "items": [{ "data": { "__typename": "Playlist", "uri": "spotify:playlist:thisis", "name": "This Is Synth Band" } }] } } } } }),
    );

    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay.with_language_code("en")));

    let tr = client.track(&Uri::track("t1")).await.unwrap();
    assert_eq!(tr.name.as_ref(), "Starlight");
    assert_eq!(tr.playcount, Some(98765));

    let supp = client.npv_track_supplemental_sections(&Uri::track("t1")).await.unwrap();
    assert_eq!(supp.related_video_uris, vec![Uri::track("vid1")]);
    let tour = supp.tour.unwrap();
    assert_eq!((tour.artist, tour.total), (Uri::artist("art1"), 7));
    assert_eq!(
        (&*tour.concerts[0].city, &*tour.concerts[0].date, &*tour.concerts[0].time),
        ("Berlin", "2026-09-01", "20:00")
    );
    assert_eq!(supp.merch[0].name.as_ref(), "Vinyl LP");

    let meta = client.track_metadata(&Uri::track(sample_b62)).await.unwrap();
    assert_eq!(meta.track.name.as_ref(), "Starlight");
    assert_eq!(meta.track.duration_ms, 200_000);
    assert_eq!(meta.popularity, Some(77));
    assert!(meta.has_lyrics);
    assert_eq!(meta.isrc.as_deref(), Some("USXYZ2600001"));
    assert!(!meta.track.images.is_empty());

    let alb = client.album(&Uri::album("alb1"), PageCursor::first(50)).await.unwrap();
    assert_eq!(alb.name.as_ref(), "Neon Nights");
    assert_eq!(alb.label.as_deref(), Some("Midnight Records"));
    assert_eq!(alb.next_cursor, Some(PageCursor::new(1, 50)));

    let alb_tracks = client.album_tracks(&Uri::album("alb1"), PageCursor::first(300)).await.unwrap();
    assert_eq!(alb_tracks.items.len(), 2);
    assert_eq!(alb_tracks.items[1].name.as_ref(), "Daybreak");

    let merch = client.album_merch(&Uri::album("alb1")).await.unwrap();
    assert_eq!(merch.album_name.as_ref(), "Neon Nights");
    assert_eq!(merch.items[0].name.as_ref(), "Neon Tee");

    let art = client.artist(&Uri::artist("art1")).await.unwrap();
    assert_eq!(art.name.as_ref(), "Synth Band");
    assert!(art.verified);
    assert_eq!(art.bio.as_ref(), "Electronic & retro.");
    assert_eq!(art.top_cities[0].city.as_ref(), "Berlin");
    assert_eq!(art.header_image.largest(), Some("https://img.example/hdr.jpg"));
    assert_eq!(art.appears_on.len(), 1);
    assert_eq!(art.appears_on[0].title.as_ref(), "Compilation Without Typename");
    assert_eq!(art.related_artists.len(), 1);
    assert_eq!(art.related_artists[0].title.as_ref(), "Related Without Typename");

    let disc_ov = client.artist_discography_overview(&Uri::artist("art1")).await.unwrap();
    assert_eq!(disc_ov.all_count, 14);
    assert_eq!(disc_ov.albums_count, 4);
    assert_eq!(disc_ov.singles_count, 8);
    assert_eq!(disc_ov.compilations_count, 2);

    for kind in [DiscographyKind::All, DiscographyKind::Albums, DiscographyKind::Singles, DiscographyKind::Compilations]
    {
        let d = client.artist_discography(&Uri::artist("art1"), kind, PageCursor::first(20)).await.unwrap();
        assert_eq!(d.items[0].release_kind, ReleaseKind::Single);
        assert_eq!(d.items[0].track_count, Some(2));
    }

    assert_eq!(
        client.artist_shelf(&Uri::artist("art1"), ArtistShelfKind::AppearsOn).await.unwrap()[0].title.as_ref(),
        "Compilation"
    );
    assert_eq!(
        client.artist_shelf(&Uri::artist("art1"), ArtistShelfKind::Related).await.unwrap()[0].title.as_ref(),
        "Related Act"
    );
    assert_eq!(
        client.artist_shelf(&Uri::artist("art1"), ArtistShelfKind::Featuring).await.unwrap()[0].title.as_ref(),
        "This Is Synth Band"
    );
}

#[tokio::test]
async fn operations_playlist_paging_liked_songs_and_library_v3() {
    let mut sb = SnapshotBuilder::new();

    // Playlist page 1 (offset 0, limit 1, total 2) and page 2 (offset 1, limit 1, total 2).
    sb.add_graphql(
        "fetchPlaylist",
        json!({ "uri": "spotify:playlist:pl1", "offset": 0, "limit": 1, "enableWatchFeedEntrypoint": true, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "playlistV2": {
                    "__typename": "Playlist",
                    "uri": "spotify:playlist:pl1",
                    "name": "Night Drive",
                    "description": "Late <b>night</b> tunes",
                    "ownerV2": { "data": { "username": "alice", "name": "Alice" } },
                    "content": {
                        "totalCount": 2,
                        "items": [{
                            "uid": "uid_1",
                            "addedAt": { "isoString": "2026-01-01T00:00:00Z" },
                            "itemV2": { "data": sample_track_json("t1", "Track One", 180_000) }
                        }]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "fetchPlaylist",
        json!({ "uri": "spotify:playlist:pl1", "offset": 1, "limit": 1, "enableWatchFeedEntrypoint": true, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "playlistV2": {
                    "__typename": "Playlist",
                    "uri": "spotify:playlist:pl1",
                    "name": "Night Drive",
                    "description": "Late <b>night</b> tunes",
                    "ownerV2": { "data": { "username": "alice", "name": "Alice" } },
                    "content": {
                        "totalCount": 2,
                        "items": [{
                            "uid": "uid_2",
                            "addedAt": { "isoString": "2026-01-02T00:00:00Z" },
                            "itemV2": { "data": sample_track_json("t2", "Track Two", 240_000) }
                        }]
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "fetchLibraryTracks",
        json!({ "offset": 0, "limit": 50 }),
        &json!({
            "data": {
                "me": {
                    "library": {
                        "tracks": {
                            "totalCount": 1,
                            "items": [{
                                "addedAt": { "isoString": "2026-05-01T10:00:00Z" },
                                "track": { "data": sample_track_json("liked1", "Favorite", 195_000) }
                            }]
                        }
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "libraryV3",
        json!({
            "filters": ["Playlists"],
            "order": "Recents",
            "textFilter": "chill",
            "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "PRERELEASES_V2", "EVENTS"],
            "limit": 50,
            "offset": 0,
            "flatten": false,
            "expandedFolders": null,
            "folderUri": null,
            "includeFoldersWhenFlattening": true
        }),
        &json!({
            "data": {
                "me": {
                    "libraryV3": {
                        "totalCount": 2,
                        "availableFilters": [{ "name": "Playlists" }, { "name": "Artists" }],
                        "items": [
                            {
                                "pinned": true,
                                "item": {
                                    "_uri": "spotify:collection:tracks",
                                    "data": { "__typename": "PseudoPlaylist", "name": "Liked Songs", "count": 42 }
                                }
                            },
                            {
                                "pinned": false,
                                "item": {
                                    "_uri": "spotify:user:alice:folder:deadbeef01",
                                    "data": { "__typename": "Folder", "name": "Chill Folder", "playlistCount": 3 }
                                }
                            }
                        ]
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "libraryV3",
        json!({
            "filters": null,
            "order": null,
            "textFilter": null,
            "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "PRERELEASES_V2", "EVENTS"],
            "limit": 20,
            "offset": 0,
            "flatten": false,
            "expandedFolders": null,
            "folderUri": "spotify:user:alice:folder:deadbeef01",
            "includeFoldersWhenFlattening": true
        }),
        &json!({
            "data": {
                "me": {
                    "libraryV3": {
                        "totalCount": 1,
                        "items": [{
                            "pinned": false,
                            "item": {
                                "_uri": "spotify:playlist:pl1",
                                "data": { "__typename": "Playlist", "name": "Night Drive", "ownerV2": { "data": { "name": "Alice" } } }
                            }
                        }]
                    }
                }
            }
        }),
    );

    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));

    let p1 = client.playlist(&Uri::playlist("pl1"), PageCursor::first(1)).await.unwrap();
    assert_eq!(p1.name.as_ref(), "Night Drive");
    assert_eq!(p1.description.as_ref(), "Late night tunes");
    assert_eq!(p1.items[0].uid.as_ref(), "uid_1");
    let next = p1.next_cursor.expect("page 2 cursor");
    let p2 = client.playlist(&Uri::playlist("pl1"), next).await.unwrap();
    assert_eq!(p2.items[0].uid.as_ref(), "uid_2");
    assert!(p2.next_cursor.is_none());

    // playlist_all loops until next_cursor is None.
    let mut sb_all = SnapshotBuilder::new();
    sb_all.add_graphql(
        "fetchPlaylist",
        json!({ "uri": "spotify:playlist:pl_all", "offset": 0, "limit": 500, "enableWatchFeedEntrypoint": true, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "playlistV2": {
                    "__typename": "Playlist",
                    "uri": "spotify:playlist:pl_all",
                    "name": "All Rows",
                    "content": {
                        "totalCount": 2,
                        "items": [{ "uid": "u1", "itemV2": { "data": sample_track_json("t1", "One", 100_000) } }]
                    }
                }
            }
        }),
    );
    sb_all.add_graphql(
        "fetchPlaylist",
        json!({ "uri": "spotify:playlist:pl_all", "offset": 1, "limit": 500, "enableWatchFeedEntrypoint": true, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "playlistV2": {
                    "__typename": "Playlist",
                    "uri": "spotify:playlist:pl_all",
                    "name": "All Rows",
                    "content": {
                        "totalCount": 2,
                        "items": [{ "uid": "u2", "itemV2": { "data": sample_track_json("t2", "Two", 150_000) } }]
                    }
                }
            }
        }),
    );
    let (_d_all, r_all) = sb_all.finish();
    let full = SpotifyClient::new(Arc::new(r_all)).playlist_all(&Uri::playlist("pl_all")).await.unwrap();
    assert_eq!(full.items.len(), 2);
    assert_eq!(full.total_duration_ms, 250_000);

    let liked = client.liked_songs(PageCursor::first(50)).await.unwrap();
    assert_eq!(liked.items[0].name.as_ref(), "Favorite");
    assert_eq!(liked.items[0].added_at.as_deref(), Some("2026-05-01T10:00:00Z"));

    let lib = client
        .library(&LibraryQuery {
            filters: vec![LibraryFilter::Playlists],
            order: Some(LibrarySortOrder::Recents),
            text_filter: Some("chill".into()),
            cursor: PageCursor::first(50),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(lib.total_count, 2);
    assert_eq!(lib.items[0].kind, LibraryItemKind::LikedSongs);
    assert!(lib.items[0].pinned);
    assert_eq!(lib.items[1].kind, LibraryItemKind::Folder);

    let folder = client.folder(&Uri::folder("alice", "deadbeef01"), PageCursor::first(20)).await.unwrap();
    assert_eq!(folder.items[0].name.as_ref(), "Night Drive");
}

/// The names are those that the server lists in `availableSortOrders`. With another one it sends an error and no items.
#[test]
fn the_orders_of_the_library_have_the_names_of_the_server() {
    use LibrarySortOrder::*;
    let names = [Recents, RecentlyAdded, Alphabetical, Creator, Custom].map(LibrarySortOrder::as_api_str);
    assert_eq!(names, ["Recents", "Recently Added", "Alphabetical", "Creator", "Custom Order"]);
}

#[tokio::test]
async fn operations_profile_protobuf_paged_lists_and_top_content() {
    let mut sb = SnapshotBuilder::new();

    sb.add_graphql(
        "profileAttributes",
        json!({}),
        &json!({
            "data": { "me": { "profile": {
                "uri": "spotify:user:demo_user",
                "username": "demo_user",
                "name": "Demo Listener",
                "accountId": "acc-1",
                "avatarBackgroundColor": 3355443
            } } }
        }),
    );
    sb.add_graphql(
        "accountAttributes",
        json!({}),
        &json!({ "data": { "me": { "account": { "product": "premium", "country": "US" } } } }),
    );

    // Invented protobuf profile response.
    let mut prof_pb = Vec::new();
    pb_str(&mut prof_pb, 1, "spotify:user:demo_user");
    pb_str(&mut prof_pb, 2, "Demo Listener");
    pb_str(&mut prof_pb, 3, "spotify:image:ab67757000003b82000000000000000000000001");
    pb_num(&mut prof_pb, 4, 150);
    pb_num(&mut prof_pb, 5, 25);
    pb_num(&mut prof_pb, 6, 1);
    pb_num(&mut prof_pb, 11, 1);
    pb_num(&mut prof_pb, 16, 0x112233);
    pb_str(&mut prof_pb, 25, "they/them");
    pb_str(&mut prof_pb, 26, "Cloud City");
    pb_str(&mut prof_pb, 27, "Synth enthusiast");
    let recent_art = encode_person_msg("spotify:artist:art1", "Synth Band", "");
    pb_bytes(&mut prof_pb, 7, &recent_art);
    for i in 1..=3u64 {
        let pl = encode_profile_playlist_msg(
            &format!("spotify:playlist:pub{i}"),
            &format!("Public {i}"),
            "",
            i * 10,
            "Demo Listener",
        );
        pb_bytes(&mut prof_pb, 8, &pl);
    }
    pb_num(&mut prof_pb, 9, 3);

    sb.add_http_bytes(
        "GET",
        "https://spclient.wg.spotify.com/user-profile-view/v3/profile/demo_user?playlist_limit=12&artist_limit=12&episode_limit=10&market=from_token",
        200,
        "application/x-protobuf",
        &prof_pb,
    );

    let mut playlists_pb = Vec::new();
    for i in 1..=2u64 {
        let pl = encode_profile_playlist_msg(
            &format!("spotify:playlist:pub{i}"),
            &format!("Public {i}"),
            "",
            i * 10,
            "Demo Listener",
        );
        pb_bytes(&mut playlists_pb, 1, &pl);
    }
    pb_num(&mut playlists_pb, 2, 3);
    sb.add_http_bytes(
        "GET",
        "https://spclient.wg.spotify.com/user-profile-view/v3/profile/demo_user/playlists?offset=0&limit=2&market=from_token",
        200,
        "application/x-protobuf",
        &playlists_pb,
    );

    let mut privacy_pb = Vec::new();
    pb_num(&mut privacy_pb, 3, 1);
    pb_num(&mut privacy_pb, 4, 0);
    pb_num(&mut privacy_pb, 5, 1);
    sb.add_http_bytes(
        "POST",
        "https://spclient.wg.spotify.com/profile-privacy/v2/read-settings",
        200,
        "application/x-protobuf",
        &privacy_pb,
    );

    let followers_pb = encode_people_list_msg(&[
        ("spotify:user:f1", "Follower One", ""),
        ("spotify:user:f2", "Follower Two", ""),
        ("spotify:user:f3", "Follower Three", ""),
    ]);
    sb.add_http_bytes(
        "GET",
        "https://spclient.wg.spotify.com/user-profile-view/v3/profile/demo_user/followers?market=from_token",
        200,
        "application/x-protobuf",
        &followers_pb,
    );

    let following_pb = encode_people_list_msg(&[
        ("spotify:artist:a1", "Followed Artist", ""),
        ("spotify:user:u9", "Followed Friend", ""),
    ]);
    sb.add_http_bytes(
        "GET",
        "https://spclient.wg.spotify.com/user-profile-view/v3/profile/demo_user/following?market=from_token",
        200,
        "application/x-protobuf",
        &following_pb,
    );

    // Regression: when includeTopTracks is false, topTracksInput.limit keeps caller's limit (4).
    sb.add_graphql(
        "userTopContent",
        json!({
            "includeTopArtists": true,
            "topArtistsInput": { "offset": 0, "limit": 10, "sortBy": "AFFINITY", "timeRange": "SHORT_TERM" },
            "includeTopTracks": false,
            "topTracksInput": { "offset": 0, "limit": 4, "sortBy": "AFFINITY", "timeRange": "SHORT_TERM" }
        }),
        &json!({
            "data": {
                "me": {
                    "profile": {
                        "topArtists": {
                            "totalCount": 1,
                            "items": [{ "data": { "__typename": "Artist", "uri": "spotify:artist:art1", "profile": { "name": "Synth Band" } } }]
                        }
                    }
                }
            }
        }),
    );

    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));

    let acc = client.account_profile().await.unwrap();
    assert_eq!(acc.username.as_ref(), "demo_user");
    assert_eq!(acc.product.as_deref(), Some("premium"));
    assert_eq!(acc.country.as_deref(), Some("US"));

    let prof = client.profile("demo_user", 12, 12).await.unwrap();
    assert_eq!(prof.display_name.as_ref(), "Demo Listener");
    assert_eq!(prof.followers_count, 150);
    assert!(prof.is_verified);
    assert_eq!(prof.pronouns.as_ref(), "they/them");
    assert_eq!(prof.public_playlists.items.len(), 3);

    let pub_pl = client.profile_public_playlists("demo_user", PageCursor::first(2)).await.unwrap();
    assert_eq!(pub_pl.items.len(), 2);
    assert_eq!(pub_pl.total, Some(3));
    assert_eq!(pub_pl.next, Some(PageCursor::new(2, 2)));

    let privacy = client.profile_privacy_settings("demo_user").await.unwrap();
    assert!(privacy.allow_follows);
    assert!(!privacy.show_follows);
    assert!(privacy.show_published_playlists);

    let followers = client.profile_followers("demo_user", PageCursor::first(2)).await.unwrap();
    assert_eq!(followers.items.len(), 2);
    assert_eq!(followers.next, Some(PageCursor::new(2, 2)));

    let following = client.profile_following("demo_user", PageCursor::first(1)).await.unwrap();
    assert_eq!(following.items.len(), 1);
    assert!(following.items[0].is_artist);
    assert_eq!(following.next, Some(PageCursor::new(1, 1)));

    let top = client
        .user_top_content(true, PageCursor::first(10), false, PageCursor::first(4), TimeRange::ShortTerm)
        .await
        .unwrap();
    assert_eq!(top.artists.items[0].title.as_ref(), "Synth Band");
    assert!(top.tracks.items.is_empty());
}

#[tokio::test]
async fn operations_show_episode_audiobook_lyrics_credits_and_colors() {
    let mut sb = SnapshotBuilder::new();

    sb.add_graphql(
        "queryShowMetadataV2",
        json!({ "uri": "spotify:show:sh1", "includeContentCapabilityTrait": false, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "podcastUnionV2": {
                    "__typename": "Podcast",
                    "uri": "spotify:show:sh1",
                    "name": "Audio Engineering Weekly",
                    "publisher": { "name": "Sound Studio" },
                    "description": "Deep dives.",
                    "mediaType": "AUDIO",
                    "rating": { "averageRating": { "showAverage": true, "average": 4.8, "totalRatings": 320 } },
                    "topics": { "items": [{ "title": "Tech", "uri": "spotify:genre:tech" }] }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryPodcastEpisodes",
        json!({ "uri": "spotify:show:sh1", "offset": 0, "limit": 10, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "podcastUnionV2": {
                    "episodesV2": {
                        "totalCount": 1,
                        "items": [{
                            "entity": {
                                "data": {
                                    "__typename": "Episode",
                                    "uri": "spotify:episode:ep1",
                                    "name": "Episode 1: Compression",
                                    "duration": { "totalMilliseconds": 1_800_000 },
                                    "releaseDate": { "isoString": "2026-02-01T00:00:00Z" },
                                    "playedState": { "playPositionMilliseconds": 45_000, "state": "IN_PROGRESS" }
                                }
                            }
                        }]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "getEpisodeOrChapter",
        json!({ "uri": "spotify:episode:ep1", "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "episodeUnionV2": {
                    "__typename": "Episode",
                    "uri": "spotify:episode:ep1",
                    "name": "Episode 1: Compression",
                    "podcastV2": { "data": { "uri": "spotify:show:sh1", "name": "Audio Engineering Weekly", "publisher": { "name": "Sound Studio" } } },
                    "duration": { "totalMilliseconds": 1_800_000 },
                    "playedState": { "playPositionMilliseconds": 1_800_000, "state": "COMPLETED" }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryShowMetadataV2",
        json!({ "uri": "spotify:audiobook:ab1", "includeContentCapabilityTrait": false, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "podcastUnionV2": {
                    "__typename": "Audiobook",
                    "uri": "spotify:audiobook:ab1",
                    "name": "The Rust Handbook",
                    "publisher": { "name": "Press" },
                    "authors": [{ "name": "A. Author" }],
                    "narrators": [{ "name": "N. Narrator" }]
                }
            }
        }),
    );
    sb.add_graphql(
        "queryBookChapters",
        json!({ "uri": "spotify:audiobook:ab1", "offset": 0, "limit": 10, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "podcastUnionV2": {
                    "chaptersV2": {
                        "totalCount": 1,
                        "items": [{
                            "entity": { "data": { "__typename": "Chapter", "uri": "spotify:chapter:ch1", "name": "Chapter 1", "duration": { "totalMilliseconds": 600_000 } } }
                        }]
                    }
                }
            }
        }),
    );

    sb.add_http_json(
        "GET",
        "https://spclient.wg.spotify.com/color-lyrics/v2/track/t1/image/https%3A%2F%2Fi.scdn.co%2Fimage%2Fab67616d0000b273demo?format=json&vocalRemoval=false&market=from_token",
        &json!({
            "colors": { "background": -9079435, "text": -16777216, "highlightText": -1 },
            "hasVocalRemoval": true,
            "lyrics": {
                "syncType": "LINE_SYNCED",
                "provider": "musixmatch",
                "providerDisplayName": "Musixmatch",
                "language": "en",
                "isRtlLanguage": false,
                "lines": [
                    {
                        "startTimeMs": "1000",
                        "endTimeMs": "3000",
                        "words": "Hello world",
                        "transliteratedWords": "he-lo",
                        "syllables": [
                            { "startTimeMs": "1000", "endTimeMs": "1800", "numChars": 6 },
                            { "startTimeMs": "1900", "endTimeMs": "2800", "numChars": 5 }
                        ]
                    }
                ]
            }
        }),
    );

    sb.add_graphql(
        "queryTrackCreditsGroupedModal",
        json!({ "trackUri": "spotify:track:t1", "contributorsLimit": 100, "contributorsOffset": 0, "enableAiDisclosure": false }),
        &json!({
            "data": {
                "trackUnion": {
                    "creditsTrait": {
                        "contributors": {
                            "items": [
                                { "name": "Alex", "role": "Vocals", "uri": "spotify:artist:alex", "roleGroup": { "name": "Performed By" } },
                                { "name": "Sam", "role": "Producer", "roleGroup": { "name": "Produced By" } }
                            ]
                        },
                        "sources": { "items": [{ "name": "Midnight Records" }] }
                    }
                }
            }
        }),
    );

    sb.add_graphql(
        "fetchExtractedColors",
        json!({ "imageUris": ["https://img.example/1.jpg"] }),
        &json!({
            "data": {
                "extractedColors": [{
                    "colorRaw": { "hex": "#1db954" },
                    "colorDark": { "hex": "#0e5a29" },
                    "colorLight": { "hex": "#6ee89a" }
                }]
            }
        }),
    );
    sb.add_graphql(
        "getDynamicColorsByUris",
        json!({ "imageUris": ["https://img.example/1.jpg"] }),
        &json!({
            "data": {
                "dynamicColors": [{
                    "__typename": "DynamicColors",
                    "bestFit": "DARK",
                    "dark": {
                        "encoreBaseSetTextColor": { "red": 254, "green": 163, "blue": 149, "alpha": 255 },
                        "minContrast": {
                            "backgroundBase": { "red": 30, "green": 20, "blue": 18, "alpha": 255 },
                            "textBase": { "red": 255, "green": 255, "blue": 255, "alpha": 255 }
                        }
                    }
                }]
            }
        }),
    );
    sb.add_graphql(
        "fetchExtractedColorForTrackEntity",
        json!({ "uri": "spotify:track:t1" }),
        &json!({
            "data": {
                "trackUnion": {
                    "albumOfTrack": {
                        "coverArt": {
                            "extractedColors": { "colorRaw": { "hex": "#abcdef" } }
                        }
                    }
                }
            }
        }),
    );

    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));

    let show = client.show(&Uri::show("sh1"), PageCursor::first(10)).await.unwrap();
    assert_eq!(show.name.as_ref(), "Audio Engineering Weekly");
    assert_eq!(show.episodes.len(), 1);
    assert_eq!(show.episodes[0].played_ms, 45_000);

    let ep = client.episode(&Uri::episode("ep1")).await.unwrap();
    assert!(ep.finished);
    assert_eq!(ep.show_name.as_ref(), "Audio Engineering Weekly");

    let book = client.audiobook(&Uri::audiobook("ab1"), PageCursor::first(10)).await.unwrap();
    assert_eq!(book.authors[0].as_ref(), "A. Author");
    assert_eq!(book.narrators[0].as_ref(), "N. Narrator");
    assert!(book.chapters[0].is_chapter);

    let lyr = client.lyrics(&Uri::track("t1"), "https://i.scdn.co/image/ab67616d0000b273demo").await.unwrap();
    assert_eq!(lyr.sync_type, LyricsSyncType::LineSynced);
    assert!(lyr.has_vocal_removal);
    assert_eq!(lyr.colors.unwrap().highlight_text, Some(RgbColor::new(0xff, 0xff, 0xff)));
    assert_eq!(lyr.lines[0].transliterated_words.as_deref(), Some("he-lo"));
    assert_eq!(lyr.lines[0].syllables.len(), 2);
    assert_eq!(lyr.lines[0].syllables[1].start_byte, 6);

    let credits = client.track_credits(&Uri::track("t1")).await.unwrap();
    assert_eq!(credits.groups.len(), 2);
    assert_eq!(credits.sources[0].as_ref(), "Midnight Records");

    let colors = client.extracted_colors(&["https://img.example/1.jpg"]).await.unwrap();
    assert_eq!(colors[0].unwrap().raw, Some(RgbColor::new(0x1d, 0xb9, 0x54)));

    let dyn_colors = client.dynamic_colors(&["https://img.example/1.jpg"]).await.unwrap();
    let dc = dyn_colors[0].as_ref().unwrap();
    assert_eq!(dc.best_fit.as_deref(), Some("DARK"));
    assert_eq!(dc.dark.unwrap().encore_base_set_text_color, Some(DynamicColorRgba::new(254, 163, 149, 255)));

    let ec = client.entity_extracted_color(&Uri::track("t1")).await.unwrap().unwrap();
    assert_eq!(ec.raw, Some(RgbColor::new(0xab, 0xcd, 0xef)));
}

// ---------------------------------------------------------------------------
// Recording transport for verifying mutation requests & payloads

struct RecordingTransport {
    requests: Mutex<Vec<TransportRequest>>,
}

impl RecordingTransport {
    fn new() -> Self {
        Self { requests: Mutex::new(Vec::new()) }
    }

    fn take_ops(&self) -> Vec<(Option<String>, String)> {
        let mut g = self.requests.lock().unwrap();
        g.drain(..).map(|r| (r.operation, r.url)).collect()
    }
}

#[async_trait]
impl Transport for RecordingTransport {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let op = request.operation.clone();
        let url = request.url.clone();
        self.requests.lock().unwrap().push(request);

        let body = match op.as_deref() {
            Some("areEntitiesInLibrary") => json!({ "data": { "lookup": [{ "data": { "saved": true } }] } }),
            Some("isFollowingUsers") => {
                json!({ "data": { "users": [{ "uri": "spotify:user:bob", "following": true }] } })
            }
            Some(op) => json!({ "data": { (op): { "__typename": "EmptyResponse" } } }),
            None if url.ends_with("/playlist/v2/playlist") => {
                json!({ "uri": "spotify:playlist:created99", "revision": "rev1" })
            }
            None if url.contains("/rootlist?format=json") => json!({
                "revision": "rev42",
                "contents": {
                    "items": [
                        { "uri": "spotify:start-group:abcd1234:Work" },
                        { "uri": "spotify:playlist:p1" },
                        { "uri": "spotify:end-group:abcd1234" }
                    ]
                }
            }),
            None => json!({}),
        };

        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

#[tokio::test]
async fn operations_mutations_library_follow_pin_playlist_and_folders() {
    let rec = Arc::new(RecordingTransport::new());
    let client = SpotifyClient::new(rec.clone());

    let saved = client.are_in_library(&[Uri::track("t1")]).await.unwrap();
    assert_eq!(saved, vec![(Uri::track("t1"), true)]);
    client.add_to_library(&[Uri::track("t1")]).await.unwrap();
    client.remove_from_library(&[Uri::track("t1")]).await.unwrap();
    client.pin_library_item(&Uri::playlist("p1")).await.unwrap();
    client.unpin_library_item(&Uri::playlist("p1")).await.unwrap();

    let following = client.is_following_users(&[Uri::user("bob")]).await.unwrap();
    assert_eq!(following, vec![(Uri::user("bob"), true)]);
    client.follow_users(&["spotify:user:bob"]).await.unwrap();
    client.unfollow_users(&["bob"]).await.unwrap();

    client.add_to_playlist(&Uri::playlist("p1"), &[Uri::track("t1")], PlaylistPosition::Top).await.unwrap();
    client.remove_from_playlist(&Uri::playlist("p1"), &["uid_1"]).await.unwrap();
    client
        .move_playlist_items(&Uri::playlist("p1"), &["uid_2"], PlaylistPosition::BeforeUid(Arc::from("uid_1")))
        .await
        .unwrap();

    let created = client.create_playlist("alice", "Road Trip", RootlistPosition::Top).await.unwrap();
    assert_eq!(created, Uri::playlist("created99"));
    client
        .update_playlist_metadata(
            &created,
            &PlaylistMetadataUpdate { name: Some("Road Trip 2".into()), description: None, clear_description: true },
        )
        .await
        .unwrap();
    client.set_playlist_public("alice", &created, false).await.unwrap();
    client.delete_playlist("alice", &created).await.unwrap();

    let folder_uri = client.create_folder("alice", "Work Mix", RootlistPosition::Bottom).await.unwrap();
    assert_eq!(folder_uri.kind(), UriKind::Folder);
    client
        .move_in_rootlist("alice", &[Uri::playlist("p1")], RootlistPosition::AfterUri(folder_uri.clone()))
        .await
        .unwrap();
    client.rename_folder("alice", &folder_uri, "Focus").await.unwrap();
    client.delete_folder("alice", &Uri::folder("alice", "abcd1234")).await.unwrap();

    let ops = rec.take_ops();
    let op_names: Vec<&str> = ops.iter().filter_map(|(o, _)| o.as_deref()).collect();
    for expected in [
        "areEntitiesInLibrary",
        "addToLibrary",
        "removeFromLibrary",
        "pinLibraryItem",
        "unpinLibraryItem",
        "isFollowingUsers",
        "followUsers",
        "unfollowUsers",
        "addToPlaylist",
        "removeFromPlaylist",
        "moveItemsInPlaylist",
    ] {
        assert!(op_names.contains(&expected), "missing op {expected}");
    }
    assert!(ops.iter().any(|(_, u)| u.ends_with("/playlist/v2/playlist")));
    assert!(ops.iter().any(|(_, u)| u.ends_with("/playlist/v2/playlist/created99/changes")));
    assert!(ops.iter().any(|(_, u)| u.ends_with("/playlist/v2/user/alice/rootlist/changes")));

    // Invalid input validation.
    assert!(matches!(
        client.create_playlist("alice", "   ", RootlistPosition::Top).await,
        Err(ApiError::InvalidInput(_))
    ));
    assert!(matches!(client.create_folder("alice", "", RootlistPosition::Top).await, Err(ApiError::InvalidInput(_))));
    assert!(matches!(client.rename_folder("alice", &Uri::playlist("p1"), "New").await, Err(ApiError::InvalidInput(_))));
    assert!(matches!(client.entity_extracted_color(&Uri::user("alice")).await, Err(ApiError::InvalidInput(_))));
}

#[tokio::test]
async fn graphql_errors_are_typed_and_redacted() {
    let mut sb = SnapshotBuilder::new();
    sb.add_graphql(
        "getTrack",
        json!({ "uri": "spotify:track:bad", "includeVideoAssociationItems": true, "includeMusicVideoPreviews": false }),
        &json!({
            "errors": [{
                "message": "rejected Bearer secret_gql_token_12345"
            }]
        }),
    );
    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));
    let err = client.track(&Uri::track("bad")).await.unwrap_err();
    assert!(matches!(err, ApiError::GraphQl { ref operation, .. } if operation == "getTrack"));
    let text = err.to_string();
    assert!(!text.contains("secret_gql_token_12345"), "{text}");
    assert!(text.contains("<redacted>"), "{text}");
}

#[tokio::test]
async fn regressions_duration_preservation_lyrics_spotify_image_uri_and_gid_conversion() {
    // 1. Base62 <-> 32-char hex GID round-trip for /metadata/4/track.
    let b62 = "4cOdK2wGLETKBW3PvgPWqT";
    let hex = gravify_api::parsers::base62_to_hex_gid(b62).unwrap();
    assert_eq!(hex.len(), 32);
    assert_eq!(gravify_api::parsers::hex_gid_to_base62(&hex).as_deref(), Some(b62));

    // 2. Lyrics with spotify:image:<hash> encodes ':' as %3A; recentSearches preserves episode duration.
    let mut sb = SnapshotBuilder::new();
    sb.add_http_json(
        "GET",
        "https://spclient.wg.spotify.com/color-lyrics/v2/track/t9/image/spotify%3Aimage%3Aab67616d0000b273demo?format=json&vocalRemoval=false&market=from_token",
        &json!({
            "lyrics": {
                "syncType": "UNSYNCED",
                "lines": [{ "startTimeMs": "0", "words": "Line one" }]
            }
        }),
    );
    sb.add_graphql(
        "recentSearches",
        json!({ "limit": 50, "includeAuthors": true, "includeEpisodeContentRatingsV2": true }),
        &json!({
            "data": {
                "recentSearches": {
                    "recentSearchesItems": {
                        "items": [{
                            "__typename": "EpisodeResponseWrapper",
                            "data": {
                                "__typename": "Episode",
                                "uri": "spotify:episode:ep99",
                                "name": "Episode With Duration",
                                "duration": { "totalMilliseconds": 900_000 },
                                "coverArt": { "sources": [{ "url": "https://img.example/ep99.jpg", "width": 300, "height": 300 }] }
                            }
                        }]
                    }
                }
            }
        }),
    );
    sb.add_graphql(
        "queryArtistDiscographyAlbums",
        json!({ "uri": "spotify:artist:art1", "offset": 0, "limit": 20, "order": "NAME_ASC" }),
        &json!({
            "data": {
                "artistUnion": {
                    "discography": {
                        "albums": {
                            "totalCount": 1,
                            "items": [{
                                "releases": {
                                    "items": [{
                                        "uri": "spotify:album:a_first",
                                        "name": "Alpha Album",
                                        "type": "ALBUM",
                                        "date": { "year": 2023 }
                                    }]
                                }
                            }]
                        }
                    }
                }
            }
        }),
    );

    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));

    let lyr = client.lyrics(&Uri::track("t9"), "spotify:image:ab67616d0000b273demo").await.unwrap();
    assert_eq!(lyr.sync_type, LyricsSyncType::Unsynced);
    assert_eq!(lyr.lines.len(), 1);

    let recent = client.recent_searches(50).await.unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].duration_ms, Some(900_000));

    let ordered = client
        .artist_discography_ordered(
            &Uri::artist("art1"),
            DiscographyKind::Albums,
            DiscographyOrder::NameAsc,
            PageCursor::first(20),
        )
        .await
        .unwrap();
    assert_eq!(ordered.items[0].name.as_ref(), "Alpha Album");
}

struct FixedJsonTransport {
    body: Value,
}

#[async_trait]
impl Transport for FixedJsonTransport {
    async fn send(&self, _request: TransportRequest) -> Result<TransportResponse, ApiError> {
        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&self.body).unwrap(),
        })
    }
}

fn client_returning(body: Value) -> SpotifyClient {
    SpotifyClient::new(Arc::new(FixedJsonTransport { body }))
}

#[tokio::test]
async fn graphql_errors_with_null_data_fail_for_all_non_desktop_reads_and_writes() {
    let err_payload = json!({
        "data": null,
        "errors": [{ "message": "PersistedQueryNotFound" }]
    });
    let client = client_returning(err_payload);

    // Non-desktop reads must all return ApiError::GraphQl, never empty pages.
    assert!(matches!(
        client.playlist(&Uri::playlist("p1"), PageCursor::first(50)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "fetchPlaylist"
    ));
    assert!(matches!(
        client.liked_songs(PageCursor::first(50)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "fetchLibraryTracks"
    ));
    assert!(matches!(
        client.library(&LibraryQuery::default()).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "libraryV3"
    ));
    assert!(matches!(
        client.folder(&Uri::folder("alice", "abcd1234"), PageCursor::first(50)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "libraryV3"
    ));
    assert!(matches!(
        client.are_in_library(&[Uri::track("t1")]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "areEntitiesInLibrary"
    ));
    assert!(matches!(
        client.account_profile().await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "profileAttributes"
    ));
    assert!(matches!(
        client.show(&Uri::show("s1"), PageCursor::first(10)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "queryShowMetadataV2"
    ));
    assert!(matches!(
        client.audiobook(&Uri::audiobook("b1"), PageCursor::first(10)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "queryShowMetadataV2"
    ));
    assert!(matches!(
        client.show_episodes(&Uri::show("s1"), false, PageCursor::first(10)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "queryPodcastEpisodes"
    ));
    assert!(matches!(
        client.show_episodes(&Uri::audiobook("b1"), true, PageCursor::first(10)).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "queryBookChapters"
    ));
    assert!(matches!(
        client.episode(&Uri::episode("e1")).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "getEpisodeOrChapter"
    ));

    // Non-desktop and desktop writes must all fail, never look like success.
    assert!(matches!(
        client.add_to_library(&[Uri::track("t1")]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "addToLibrary"
    ));
    assert!(matches!(
        client.remove_from_library(&[Uri::track("t1")]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "removeFromLibrary"
    ));
    assert!(matches!(
        client.pin_library_item(&Uri::playlist("p1")).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "pinLibraryItem"
    ));
    assert!(matches!(
        client.unpin_library_item(&Uri::playlist("p1")).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "unpinLibraryItem"
    ));
    assert!(matches!(
        client.add_to_playlist(&Uri::playlist("p1"), &[Uri::track("t1")], PlaylistPosition::Top).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "addToPlaylist"
    ));
    assert!(matches!(
        client.remove_from_playlist(&Uri::playlist("p1"), &["u1"]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "removeFromPlaylist"
    ));
    assert!(matches!(
        client.move_playlist_items(&Uri::playlist("p1"), &["u1"], PlaylistPosition::Bottom).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "moveItemsInPlaylist"
    ));
    assert!(matches!(
        client.follow_users(&["bob"]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "followUsers"
    ));
    assert!(matches!(
        client.unfollow_users(&["bob"]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "unfollowUsers"
    ));
    assert!(matches!(
        client.save_recent_searches(&[Uri::artist("a1")]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "saveRecentSearches"
    ));
    assert!(matches!(
        client.remove_recent_searches(&[Uri::artist("a1")]).await,
        Err(ApiError::GraphQl { ref operation, .. }) if operation == "removeRecentSearches"
    ));
}

#[tokio::test]
async fn graphql_null_data_and_union_errors_never_return_empty_pages_or_fake_write_success() {
    // 1. data: null without an errors array must fail for reads and writes.
    let null_data = client_returning(json!({ "data": null }));
    assert!(null_data.library(&LibraryQuery::default()).await.is_err());
    assert!(null_data.are_in_library(&[Uri::track("t1")]).await.is_err());
    assert!(null_data.add_to_library(&[Uri::track("t1")]).await.is_err());
    assert!(null_data.add_to_playlist(&Uri::playlist("p1"), &[Uri::track("t1")], PlaylistPosition::Top).await.is_err());

    // 2. Null or union-error root nodes must fail reads instead of returning empty pages.
    assert!(client_returning(json!({ "data": { "me": { "libraryV3": null } } }))
        .library(&LibraryQuery::default())
        .await
        .is_err());
    assert!(client_returning(json!({
        "data": { "me": { "libraryV3": { "__typename": "GenericError", "message": "denied" } } }
    }))
    .library(&LibraryQuery::default())
    .await
    .is_err());
    assert!(client_returning(json!({ "data": { "lookup": null } })).are_in_library(&[Uri::track("t1")]).await.is_err());
    assert!(client_returning(json!({ "data": { "users": null } }))
        .is_following_users(&[Uri::user("bob")])
        .await
        .is_err());
    assert!(client_returning(json!({
        "data": { "playlistV2": { "__typename": "Playlist", "uri": "spotify:playlist:p1", "content": null } }
    }))
    .playlist(&Uri::playlist("p1"), PageCursor::first(50))
    .await
    .is_err());
    assert!(client_returning(json!({
        "data": { "me": { "library": { "tracks": { "__typename": "GenericError", "message": "unavailable" } } } }
    }))
    .liked_songs(PageCursor::first(50))
    .await
    .is_err());
    assert!(client_returning(json!({ "data": { "podcastUnionV2": { "__typename": "NotFound" } } }))
        .show_episodes(&Uri::show("s1"), false, PageCursor::first(10))
        .await
        .is_err());
    assert!(client_returning(json!({ "data": { "trackUnion": { "__typename": "NotFound" } } }))
        .track(&Uri::track("t1"))
        .await
        .is_err());
    assert!(client_returning(json!({ "data": { "albumUnion": { "__typename": "NotFound" } } }))
        .album(&Uri::album("a1"), PageCursor::first(50))
        .await
        .is_err());
    assert!(client_returning(json!({ "data": { "artistUnion": { "__typename": "NotFound" } } }))
        .artist(&Uri::artist("ar1"))
        .await
        .is_err());
    assert!(client_returning(json!({ "data": { "artistUnion": null } }))
        .artist_discography(&Uri::artist("ar1"), DiscographyKind::All, PageCursor::first(20))
        .await
        .is_err());
    assert!(client_returning(json!({ "data": { "searchV2": null } }))
        .search("synth", SearchTab::Tracks, PageCursor::first(20))
        .await
        .is_err());
    assert!(client_returning(json!({ "data": { "home": null } })).home(None, "UTC").await.is_err());
    let hollow = json!({ "data": { "home": { "sectionContainer": { "__typename": "GenericError" } } } });
    assert!(client_returning(hollow).home(None, "UTC").await.is_err(), "not an account without a Home");

    // What the server really answers when it has added something.
    let added = json!({ "data": { "addItemsToPlaylist": { "__typename": "AddItemsToPlaylistPayload" } } });
    client_returning(added)
        .add_to_playlist(&Uri::playlist("p1"), &[Uri::track("t1")], PlaylistPosition::Bottom)
        .await
        .unwrap();
    let removed = json!({ "data": { "removeItemsFromPlaylist": { "__typename": "RemoveItemsFromPlaylistPayload" } } });
    client_returning(removed).remove_from_playlist(&Uri::playlist("p1"), &["u1"]).await.unwrap();
    let moved = json!({ "data": { "moveItemsInPlaylist": { "__typename": "MoveItemsInPlaylistPayload" } } });
    client_returning(moved).move_playlist_items(&Uri::playlist("p1"), &["u1"], PlaylistPosition::Bottom).await.unwrap();

    // 3. Mutation union errors or null mutation fields must never look like success.
    let gen_err = client_returning(json!({
        "data": {
            "addItemsToPlaylist": {
                "__typename": "GenericError",
                "message": "denied Bearer leaked_mut_tok_987"
            }
        }
    }));
    let err =
        gen_err.add_to_playlist(&Uri::playlist("p1"), &[Uri::track("t1")], PlaylistPosition::Top).await.unwrap_err();
    assert!(matches!(err, ApiError::GraphQl { ref operation, .. } if operation == "addToPlaylist"));
    assert!(!err.to_string().contains("leaked_mut_tok_987"));

    let null_mut = client_returning(json!({ "data": { "addToLibrary": null } }));
    assert!(null_mut.add_to_library(&[Uri::track("t1")]).await.is_err());

    let custom_err = client_returning(json!({
        "data": {
            "removeFromPlaylist": {
                "__typename": "PlaylistModificationError",
                "message": "not permitted"
            }
        }
    }));
    assert!(custom_err.remove_from_playlist(&Uri::playlist("p1"), &["u1"]).await.is_err());

    let move_err = client_returning(json!({
        "data": {
            "moveItemsInPlaylist": {
                "__typename": "GenericError",
                "message": "bad uid"
            }
        }
    }));
    assert!(move_err.move_playlist_items(&Uri::playlist("p1"), &["u1"], PlaylistPosition::Top).await.is_err());

    let denied = |field: &str| {
        client_returning(json!({
            "data": { (field): { "__typename": "GenericError", "message": "failed" } }
        }))
    };
    assert!(denied("followUsers").follow_users(&["bob"]).await.is_err());
    assert!(denied("unfollowUsers").unfollow_users(&["bob"]).await.is_err());
    assert!(denied("removeFromLibrary").remove_from_library(&[Uri::track("t1")]).await.is_err());
    assert!(denied("pinLibraryItem").pin_library_item(&Uri::playlist("p1")).await.is_err());
    assert!(denied("unpinLibraryItem").unpin_library_item(&Uri::playlist("p1")).await.is_err());
}

#[tokio::test]
async fn graphql_rejects_missing_or_negative_write_acknowledgements() {
    for data in [
        json!({}),
        json!({"addToLibrary": false}),
        json!({"addToLibrary":{"success":false}}),
        json!({"addToLibrary":{"errors":[{"message":"failed"}]}}),
        json!({"addToLibrary":{"__typename":"NotFound"}}),
        json!({"addToLibrary":{"__typename":"PermissionDenied"}}),
        json!({"addToLibrary":{"message":"failed"}}),
        json!({"addToLibrary":[true,false]}),
    ] {
        assert!(client_returning(json!({"data":data})).add_to_library(&[Uri::track("t")]).await.is_err());
    }
    let client = client_returning(json!({"data":{"saveToRecentSearches": null}}));
    assert!(client.save_recent_searches(&[Uri::track("t")]).await.is_err());
}
/// The names in the answers are not those of the requests. Confirmed live on 30 December 2026.
#[tokio::test]
async fn a_like_that_worked_is_not_reported_as_failed() {
    let song = [Uri::track("t")];
    let added = json!({"data":{"addLibraryItems":{"__typename":"AddLibraryItemsResponse"}}});
    client_returning(added).add_to_library(&song).await.unwrap();
    let removed = json!({"data":{"removeLibraryItems":{"__typename":"RemoveLibraryItemsResponse"}}});
    client_returning(removed).remove_from_library(&song).await.unwrap();
}

#[tokio::test]
async fn one_restricted_item_does_not_hide_the_marks_of_the_others() {
    let gone = json!({"__typename":"UnknownTypeWrapper"});
    let saved = |on: bool| json!({"__typename":"TrackResponseWrapper","data":{"__typename":"Track","saved":on}});
    let client = client_returning(json!({"data":{"lookup":[saved(true), gone, saved(false)]}}));
    let uris = [Uri::track("a"), Uri::episode("gone"), Uri::track("b")];
    let marks = client.are_in_library(&uris).await.unwrap();
    assert_eq!(marks, [(Uri::track("a"), true), (Uri::track("b"), false)]);
}

/// An answer whose list is an error is none, so that what is on the screen stays there.
#[tokio::test]
async fn a_list_that_is_an_error_is_no_empty_list() {
    let (first, artist) = (PageCursor::first(10), Uri::artist("a"));
    let (page, section) = (Uri::from_api("spotify:page:p").unwrap(), Uri::from_api("spotify:section:s").unwrap());
    for (hollow, fine) in [(json!({ "__typename": "GenericError" }), false), (json!({ "items": [] }), true)] {
        let of = |data: Value| client_returning(json!({ "data": data }));
        let shelf = json!({ "sectionItems": hollow });
        assert_eq!(of(json!({"browseStart":{"sections":hollow}})).browse_categories().await.is_ok(), fine);
        assert_eq!(of(json!({"browse":{"sections":hollow}})).browse_page(&page, first.clone()).await.is_ok(), fine);
        assert_eq!(of(json!({"browseSection":shelf})).browse_page(&section, first.clone()).await.is_ok(), fine);
        let home = of(json!({"homeSections":{"sections":[shelf]}}));
        assert_eq!(home.home_section(&section, "UTC", first.clone()).await.is_ok(), fine);
        let albums = of(json!({"searchV2":{"albumsV2":hollow}}));
        assert_eq!(albums.search("x", SearchTab::Albums, first.clone()).await.is_ok(), fine);
        let top = if fine { json!({ "itemsV2": [] }) } else { hollow.clone() };
        let all = of(json!({"searchV2":{"topResultsV2":top}}));
        assert_eq!(all.search("x", SearchTab::All, first.clone()).await.is_ok(), fine);
        assert_eq!(all.search_suggestions("x").await.is_ok(), fine);
        let recent = of(json!({"recentSearches":{"recentSearchesItems":hollow}}));
        assert_eq!(recent.recent_searches(10).await.is_ok(), fine);
        let related = json!({"artistUnion":{"__typename":"Artist","uri":"spotify:artist:a","profile":{"name":"A"},
            "discography":{"all":hollow,"topTracks":hollow},"relatedContent":{"relatedArtists":hollow}}});
        let client = of(related);
        assert_eq!(client.artist_shelf(&artist, ArtistShelfKind::Related).await.is_ok(), fine);
        assert_eq!(client.artist_discography(&artist, DiscographyKind::All, first.clone()).await.is_ok(), fine);
        assert_eq!(client.artist_details(&artist).await.is_ok(), fine);
        let top = of(json!({"me":{"profile":{"topArtists":hollow,"topTracks":hollow}}}));
        let top = top.user_top_content(true, first.clone(), true, first.clone(), TimeRange::default()).await;
        assert_eq!(top.is_ok(), fine);
    }
}

#[tokio::test]
async fn one_person_who_cannot_be_described_does_not_hide_the_marks_of_the_others() {
    let bob = json!({"__typename":"User","uri":"spotify:user:bob","following":true});
    let client = client_returning(json!({"data":{"users":[{"__typename":"GenericError"}, bob]}}));
    let marks = client.is_following_users(&[Uri::user("eve"), Uri::user("bob")]).await.unwrap();
    assert_eq!(marks, [(Uri::user("bob"), true)]);
}

#[tokio::test]
async fn graphql_never_invents_membership_for_missing_rows() {
    let client = client_returning(json!({"data":{"lookup":[{"data":{"saved":true}}]}}));
    assert!(client.are_in_library(&[Uri::track("a"), Uri::track("b")]).await.is_err());
    let client = client_returning(json!({"data":{"users":[null]}}));
    assert!(client.is_following_users(&[Uri::user("test")]).await.is_err());
}
#[tokio::test]
async fn diagnostics_hide_server_text_request_variables_and_identifiers() {
    let client = client_returning(json!({"errors":[{"message":"unknown spotify:user:private_fixture"}]}));
    let err = client.track(&Uri::track("t")).await.unwrap_err();
    assert!(!format!("{err:?} {err}").contains("private_fixture"));
    let err = client.entity_extracted_color(&Uri::user("private_fixture")).await.unwrap_err();
    assert!(!format!("{err:?} {err}").contains("private_fixture"));
}

#[tokio::test]
async fn episodes_cannot_repeat_or_skip_over_empty_pages() {
    for items in [json!([]), json!([null, {"entity":{"data":{"__typename":"Episode","uri":"spotify:episode:e"}}}])] {
        let client = client_returning(
            json!({"data":{"podcastUnionV2":{"episodesV2":{"items":items,"totalCount":20,"pagingInfo":{"nextOffset":5}}}}}),
        );
        let page = client.show_episodes(&Uri::show("s"), false, PageCursor::new(5, 10)).await.unwrap();
        assert_eq!(page.items.len(), items.as_array().unwrap().len());
        assert_eq!(page.next, if page.items.is_empty() { None } else { Some(PageCursor::new(7, 10)) });
    }
}

#[tokio::test]
async fn account_errors_propagate_even_when_profile_succeeds() {
    let mut sb = SnapshotBuilder::new();
    sb.add_graphql("profileAttributes", json!({}), &json!({"data":{"me":{"profile":{"username":"fixture"}}}}));
    sb.add_graphql("accountAttributes", json!({}), &json!({"data":null,"errors":[{"message":"failed"}]}));
    let (_dir, replay) = sb.finish();
    assert!(
        matches!(SpotifyClient::new(Arc::new(replay)).account_profile().await,Err(ApiError::GraphQl {operation,..}) if operation=="accountAttributes")
    );
}

#[tokio::test]
async fn unsuccessful_rootlist_write_and_empty_uids_are_errors() {
    let client = client_returning(json!({"error":{"status":400}}));
    assert!(client.remove_from_rootlist("fixture", &[Uri::playlist("p")]).await.is_err());
    let client = client_returning(json!({"data":{"removeFromPlaylist":true}}));
    assert!(client.remove_from_playlist(&Uri::playlist("p"), &[""]).await.is_err());
}

#[tokio::test]
async fn playlist_all_stops_if_a_server_repeats_the_same_rows() {
    let client = client_returning(
        json!({"data":{"playlistV2":{"__typename":"Playlist","content":{"totalCount":12,"items":[{"uid":"repeated","itemV2":{"data":sample_track_json("t","Track",5)}}]}}}}),
    );
    assert!(client.playlist_all(&Uri::playlist("p")).await.is_err());
}
#[tokio::test]
async fn blank_uids_cannot_be_used_for_edits() {
    let client = client_returning(json!({"data":{"moveItemsInPlaylist":true}}));
    let p = Uri::playlist("p");
    assert!(client.move_playlist_items(&p, &[" "], PlaylistPosition::Top).await.is_err());
    assert!(client.move_playlist_items(&p, &["a"], PlaylistPosition::AfterUid("".into())).await.is_err());
}

#[tokio::test]
async fn radio_answers_with_the_playlist_of_the_seed() {
    let mut sb = SnapshotBuilder::new();
    sb.add_http_bytes(
        "GET",
        "https://spclient.wg.spotify.com/inspiredby-mix/v2/seed_to_playlist/spotify:track:seed?response-format=json",
        200,
        "application/json",
        br#"{"total":1,"mediaItems":[{"uri":"spotify:playlist:station"}]}"#,
    );
    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));
    assert_eq!(client.radio(&Uri::track("seed")).await.unwrap(), Uri::playlist("station"));
    assert!(client_returning(json!({ "mediaItems": [] })).radio(&Uri::track("seed")).await.is_err());
}

#[tokio::test]
async fn whole_people_lists_do_not_repeat_at_exact_page_size() {
    let mut sb = SnapshotBuilder::new();
    let people = encode_people_list_msg(&[("spotify:user:fixture", "Fixture", "")]);
    sb.add_http_bytes(
        "GET",
        "https://spclient.wg.spotify.com/user-profile-view/v3/profile/demo_user/followers?market=from_token",
        200,
        "application/x-protobuf",
        &people,
    );
    let (_dir, replay) = sb.finish();
    let client = SpotifyClient::new(Arc::new(replay));
    let first = client.profile_followers("demo_user", PageCursor::first(1)).await.unwrap();
    assert_eq!(first.total, Some(1));
    assert!(first.next.is_none());
    let last = client.profile_followers("demo_user", PageCursor::new(1, 1)).await.unwrap();
    assert!(last.items.is_empty());
    assert!(last.next.is_none());
}

#[tokio::test]
async fn missing_episode_page_does_not_count_as_success() {
    let client = client_returning(json!({"data":{"podcastUnionV2":{"episodesV2":null}}}));
    assert!(client.show_episodes(&Uri::show("s"), false, PageCursor::first(10)).await.is_err());
}

#[tokio::test]
async fn replay_diagnostics_do_not_contain_request_or_response_contents() {
    let (_dir, replay) = SnapshotBuilder::new().finish();
    let request = TransportRequest::get("https://example.invalid/private_fixture")
        .with_header("Authorization", "Bearer private_fixture")
        .with_operation("getTrack", json!({"uri":"spotify:track:private_fixture"}));
    assert!(!format!("{request:?}").contains("private_fixture"));
    let err = replay.send(request).await.unwrap_err();
    assert!(!format!("{err:?} {err}").contains("private_fixture"));
    let response = TransportResponse {
        status: 400,
        content_type: None,
        headers: vec![("Set-Cookie".into(), "private_fixture".into())],
        body: b"private_fixture".to_vec(),
    };
    assert!(!format!("{response:?}").contains("private_fixture"));
}

#[tokio::test]
async fn playlist_all_stops_on_repeated_pages_without_uids() {
    let client = client_returning(
        json!({"data":{"playlistV2":{"__typename":"Playlist","content":{"totalCount":12,"items":[null]}}}}),
    );
    assert!(client.playlist_all(&Uri::playlist("p")).await.is_err());
}

#[tokio::test]
async fn empty_and_refused_write_results_confirm_nothing() {
    // Under which name the result comes back is up to the server; that there is one and that it is no error is not.
    for data in [json!({}), json!({"any":null}), json!({"any":{"success":false}}), json!({"any":{"message":"no"}})] {
        let client = client_returning(json!({"data":data}));
        assert!(client.save_recent_searches(&[Uri::track("t")]).await.is_err());
    }
}

#[tokio::test]
async fn out_of_range_empty_pages_preserve_known_totals() {
    let client = client_returning(
        json!({"data":{"playlistV2":{"__typename":"Playlist","content":{"totalCount":2,"items":[]}}}}),
    );
    let page = client.playlist(&Uri::playlist("p"), PageCursor::new(10, 10)).await.unwrap();
    assert_eq!(page.total_count, 2);
    assert!(page.next_cursor.is_none());
}
