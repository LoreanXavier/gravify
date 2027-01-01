//! Only invented responses. A missing fixture fails without making an HTTP request.
use gravify_api::{ReplayTransport, SpotifyClient, DEFAULT_SPCLIENT_BASE};
use gravify_model::{LibrarySortOrder, RootlistPosition, Uri};
use gravify_runtime::{change, fetch};
use gravify_state::{Answer, App, Change, Effect, Event, LibraryView, Query};
use serde_json::{json, Value};
use std::{
    fs,
    sync::{Arc, RwLock},
};
use tempfile::TempDir;

fn fixture(entries: Vec<(Value, Value)>) -> (TempDir, SpotifyClient) {
    let dir = TempDir::new().unwrap();
    let bodies = dir.path().join("bodies");
    fs::create_dir(&bodies).unwrap();
    let mut lines = String::new();
    for (i, (mut entry, body)) in entries.into_iter().enumerate() {
        let bytes = serde_json::to_vec(&body).unwrap();
        let hash = hex::encode(ring::digest::digest(&ring::digest::SHA256, &bytes));
        fs::write(bodies.join(&hash), bytes).unwrap();
        entry["seq"] = json!(i + 1);
        entry["source"] = json!("http");
        entry["status"] = json!(200);
        entry["body_file"] = json!(hash);
        lines.push_str(&entry.to_string());
        lines.push('\n');
    }
    fs::write(dir.path().join("manifest.jsonl"), lines).unwrap();
    let replay = ReplayTransport::open(dir.path()).unwrap();
    (dir, SpotifyClient::new(Arc::new(replay)))
}

fn gql(operation: &str, variables: Value) -> Value {
    json!({"method":"POST","url":"https://api-partner.spotify.com/pathfinder/v2/query","operation":operation,"variables":variables})
}

fn page(start: usize, limit: usize, total: usize, expanded: Value) -> (Value, Value) {
    let vars = json!({"filters":null,"order":"Alphabetical","textFilter":null,
        "features":["LIKED_SONGS","YOUR_EPISODES_V2","PRERELEASES","PRERELEASES_V2","EVENTS"],
        "limit":limit,"offset":start,"flatten":false,"expandedFolders":expanded,"folderUri":null,
        "includeFoldersWhenFlattening":true});
    let items = (start..(start + limit).min(total))
        .map(|i| {
            json!({
                "pinned":i<2,"folderDepth":usize::from(!expanded.is_null()&&i==3),
                "item":{"_uri":format!("spotify:playlist:{i}"),"data":{"__typename":"Playlist","name":i.to_string()}}
            })
        })
        .collect::<Vec<_>>();
    (gql("libraryV3", vars), json!({"data":{"me":{"libraryV3":{"totalCount":total,"items":items}}}}))
}

async fn names(client: &SpotifyClient, view: LibraryView, offset: usize) -> Vec<usize> {
    let answer = fetch::fetch(client, &Query::Library(view, offset), "UTC", &Default::default(), &Default::default())
        .await
        .unwrap();
    let Answer::Library(list) = answer else { panic!() };
    list.items.iter().map(|i| i.name.parse().unwrap()).collect()
}

#[tokio::test]
async fn reverse_across_pages_keeps_pins_in_front() {
    let (_dir, client) = fixture(vec![page(0, 50, 73, Value::Null), page(25, 48, 73, Value::Null)]);
    let view = LibraryView {
        order: LibrarySortOrder::Alphabetical,
        reversed: true,
        pin_order: Arc::from([Uri::playlist("1"), Uri::playlist("0")]),
        ..Default::default()
    };
    let mut result = names(&client, view.clone(), 0).await;
    result.extend(names(&client, view, 50).await);
    assert_eq!(result, [1, 0].into_iter().chain((2..73).rev()).collect::<Vec<_>>());
}

/// The server cannot describe this row now, or never again.
fn without(answer: &mut (Value, Value), row: usize, uri: &str, why: &str) {
    answer.1["data"]["me"]["libraryV3"]["items"][row]["item"] = json!({"_uri":uri,"data":{"__typename":why}});
}

#[tokio::test]
async fn a_row_that_is_gone_does_not_break_the_reversed_library() {
    let view = LibraryView {
        order: LibrarySortOrder::Alphabetical,
        reversed: true,
        pin_order: Arc::from([Uri::playlist("1"), Uri::playlist("0")]),
        ..Default::default()
    };
    let mut few = page(0, 50, 9, Value::Null);
    without(&mut few, 1, "spotify:playlist:1", "NotFound");
    without(&mut few, 5, "spotify:playlist:5", "NotFound");
    let (_dir, client) = fixture(vec![few]);
    assert_eq!(names(&client, view.clone(), 0).await, [0, 8, 7, 6, 4, 3, 2]);

    let (mut first, mut last) = (page(0, 50, 73, Value::Null), page(25, 48, 73, Value::Null));
    without(&mut first, 1, "spotify:playlist:1", "NotFound");
    without(&mut first, 30, "spotify:playlist:30", "NotFound");
    without(&mut last, 5, "spotify:playlist:30", "NotFound");
    let (_dir, client) = fixture(vec![first, last]);
    let mut result = names(&client, view.clone(), 0).await;
    result.extend(names(&client, view, 50).await);
    assert_eq!(result, [0].into_iter().chain((2..73).rev().filter(|n| *n != 30)).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_folder_and_liked_songs_keep_their_place_when_the_server_cannot_describe_them() {
    let folder = Uri::folder("lab", "one");
    let mut answer = page(0, 50_000, 6, json!([folder.as_str()]));
    without(&mut answer, 0, "spotify:collection:tracks", "GenericError");
    without(&mut answer, 2, folder.as_str(), "GenericError");
    let (_dir, client) = fixture(vec![answer]);
    let view = LibraryView {
        order: LibrarySortOrder::Alphabetical,
        reversed: true,
        expanded: vec![folder].into(),
        ..Default::default()
    };
    let query = Query::Library(view, 0);
    let answer = fetch::fetch(&client, &query, "UTC", &Default::default(), &Default::default()).await.unwrap();
    let Answer::Library(list) = answer else { panic!() };
    let rows: Vec<_> = list.items.iter().map(|i| (i.kind, i.incomplete, i.folder_depth, &*i.name)).collect();
    use gravify_model::LibraryItemKind::*;
    assert_eq!(
        rows,
        [
            (LikedSongs, true, 0, ""),
            (Playlist, false, 0, "1"),
            (Playlist, false, 0, "5"),
            (Playlist, false, 0, "4"),
            (Folder, true, 0, ""),
            (Playlist, false, 1, "3"),
        ]
    );
}

#[tokio::test]
async fn expansion_survives_reversal() {
    let folder = Uri::folder("lab", "one");
    let (_dir, client) = fixture(vec![page(0, 50_000, 6, json!([folder.as_str()]))]);
    let view = LibraryView {
        order: LibrarySortOrder::Alphabetical,
        reversed: true,
        expanded: vec![folder].into(),
        ..Default::default()
    };
    assert_eq!(names(&client, view, 0).await, [0, 1, 5, 4, 2, 3]);
}

#[tokio::test]
async fn move_into_folder_and_reorder_pins_without_toggling_membership() {
    let root = format!("{DEFAULT_SPCLIENT_BASE}/playlist/v2/user/lab/rootlist");
    let (_dir, client) = fixture(vec![
        (
            json!({"method":"GET","url":format!("{root}?format=json")}),
            json!({"revision":"r","contents":{"items":[{"uri":"spotify:playlist:p"},{"uri":"spotify:start-group:f:Work"},{"uri":"spotify:end-group:f"}]}}),
        ),
        (json!({"method":"POST","url":format!("{root}/changes")}), json!({})),
        (
            gql("pinLibraryItem", json!({"pinnableItemUri":"spotify:playlist:p"})),
            json!({"data":{"pinLibraryItem":true}}),
        ),
    ]);
    let user = RwLock::new(Some(Arc::from("lab")));
    let item = Uri::playlist("p");
    let anchor = Uri::playlist("q");
    change::apply(
        &client,
        &Change::MoveToFolder { items: Arc::from([item.clone()]), folder: Some(Uri::folder("lab", "f")) },
        &user,
        None,
    )
    .await
    .unwrap();
    let mut app = App::new(1440, &Default::default());
    app.handle(Event::SignedIn, 0.);
    for (was_pinned, at) in
        [(false, RootlistPosition::BeforeUri(anchor.clone())), (true, RootlistPosition::AfterUri(anchor.clone()))]
    {
        let op = Change::MoveLibrary { uri: item.clone(), at, folder: None, pinned: true, was_pinned };
        let response = change::apply(&client, &op, &user, None).await.unwrap();
        assert!(app.handle(Event::Changed(op, Ok(response)), 0.).contains(&Effect::SavePanels));
    }
    let saved = serde_json::to_vec(&app.panels.save()).unwrap();
    let mut restored = App::new(1440, &serde_json::from_slice(&saved).unwrap());
    restored.handle(Event::SignedIn, 0.);
    let unpin = Change::Pin { uri: item.clone(), to: false };
    let failed = Event::Changed(unpin.clone(), Err(gravify_state::Failure::Offline));
    assert!(!restored.handle(failed, 0.).contains(&Effect::SavePanels));
    assert_eq!(&*restored.panels.library.pin_order, &[anchor.clone(), item]);
    assert!(restored.handle(Event::Changed(unpin, Ok(None)), 0.).contains(&Effect::SavePanels));
    assert_eq!(&*restored.panels.library.pin_order, &[anchor]);
}

/// The server knows nothing of them. Its later pages begin one row earlier, so that none is lost or there twice.
#[tokio::test]
async fn the_songs_on_this_pc_are_a_row_below_the_pinned_ones() {
    let places = |view: LibraryView, answers| async move {
        let (_dir, client) = fixture(answers);
        let (mut rows, mut total) = (Vec::new(), 0);
        for offset in [0, 50] {
            let query = Query::Library(view.clone(), offset);
            let answer = fetch::fetch(&client, &query, "UTC", &Default::default(), &Default::default()).await.unwrap();
            let Answer::Library(list) = answer else { panic!() };
            rows.extend(list.items.iter().map(|i| i.name.to_string()));
            total = list.total_count;
            if total <= 50 {
                break;
            }
        }
        (rows, total)
    };
    let expected = |total: usize| {
        let mut all: Vec<_> = (0..total).map(|i| i.to_string()).collect();
        all.insert(total.min(2), "Local Files".into());
        (all, total as u64 + 1)
    };
    let view = LibraryView { order: LibrarySortOrder::Alphabetical, local: true, ..Default::default() };
    let answers = vec![page(0, 49, 73, Value::Null), page(49, 50, 73, Value::Null)];
    assert_eq!(places(view.clone(), answers).await, expected(73));
    for few in [0, 1, 9, 49] {
        assert_eq!(places(view.clone(), vec![page(0, 49, few, Value::Null)]).await, expected(few), "{few}");
    }
}

/// Every row is there once, whatever asks for the pages: the order of the pins and the reversed list take other ways.
#[tokio::test]
async fn no_row_is_lost_or_doubled_where_the_pages_meet() {
    for total in [2, 48, 49, 50, 51, 98, 99, 100, 101, 149] {
        for (ordered, reversed) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut answers = vec![page(0, 49, total, Value::Null), page(0, 50, total, Value::Null)];
            for (start, end) in [(0, 49), (49, 99), (99, 149)].map(|(a, b)| (a, b.min(total))).into_iter() {
                answers.push(page(start, 50, total, Value::Null));
                let from = start.max(2);
                if from < end {
                    answers.push(page(if reversed { total - end + 2 } else { from }, end - from, total, Value::Null));
                }
            }
            let (_dir, client) = fixture(answers);
            let pins: &[Uri] = if ordered { &[Uri::playlist("1"), Uri::playlist("0")] } else { &[] };
            let view = LibraryView {
                order: LibrarySortOrder::Alphabetical,
                local: true,
                reversed,
                pin_order: Arc::from(pins),
                ..Default::default()
            };
            let mut rows = Vec::new();
            for offset in (0..total + 1).step_by(50) {
                let query = Query::Library(view.clone(), offset);
                let answer = fetch::fetch(&client, &query, "UTC", &Default::default(), &Default::default()).await;
                let Ok(Answer::Library(list)) = answer else {
                    panic!("{total} {ordered} {reversed} {offset}: {answer:?}")
                };
                assert_eq!(list.total_count, total as u64 + 1);
                rows.extend(list.items.iter().map(|i| i.name.to_string()));
            }
            let mut rest: Vec<_> = (2..total).map(|i| i.to_string()).collect();
            if reversed {
                rest.reverse();
            }
            let first = if ordered { ["1", "0", "Local Files"] } else { ["0", "1", "Local Files"] };
            let all: Vec<_> = first.into_iter().map(String::from).chain(rest).collect();
            assert_eq!(rows, all, "{total} {ordered} {reversed}");
        }
    }
}

/// With nothing but pinned rows, the row of this PC stands below them, also when a folder is open at the end.
#[tokio::test]
async fn the_songs_on_this_pc_are_below_a_pinned_folder_that_is_open() {
    let folder = Uri::folder("lab", "one");
    let mut answer = page(0, 49, 4, json!([folder.as_str()]));
    answer.1["data"]["me"]["libraryV3"]["items"][2]["pinned"] = json!(true);
    let (_dir, client) = fixture(vec![answer]);
    let order = LibrarySortOrder::Alphabetical;
    let view = LibraryView { order, local: true, expanded: vec![folder].into(), ..Default::default() };
    let query = Query::Library(view, 0);
    let answer = fetch::fetch(&client, &query, "UTC", &Default::default(), &Default::default()).await.unwrap();
    let Answer::Library(list) = answer else { panic!() };
    assert_eq!(list.items.iter().map(|i| &*i.name).collect::<Vec<_>>(), ["0", "1", "2", "3", "Local Files"]);
}
