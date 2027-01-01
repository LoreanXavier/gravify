//! Asks the server a few questions with the lab's session and prints shapes, counts and yes or no. It never prints
//! names, ids, addresses or words of the account.
//!
//! `cargo run -p gravify-api --example live_check -- read`, or `genres`, `feeds`, `saved`, `open`, `settings`,
//! `order`, `like`, `mix`, `wanted`, `write <picture>`, `shuffle`, `shuffle-write`

use gravify_api::operations::*;
use gravify_api::{
    ApiError, LiveConfig, LiveTransport, SessionConfig, SessionManager, SpotifyClient, Transport, TransportRequest,
    TransportResponse, LAB_MUTEX_NAME,
};
use gravify_model::{
    LibraryFilter, LibraryQuery, LibrarySortOrder, PageCursor, Playlist, PlaylistPosition, RootlistPosition, SearchTab,
    Uri, UriKind,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

type Outcome = Result<(), ApiError>;

/// Keeps every answer in the private folder of the lab, so that one request is enough to look at it for longer.
struct Keep {
    inner: Arc<dyn Transport>,
    dir: std::path::PathBuf,
    count: std::sync::atomic::AtomicUsize,
    /// One try for each request, and nothing more after an answer that is not a good one.
    strict: bool,
    stopped: std::sync::atomic::AtomicBool,
}

impl Keep {
    fn new(inner: Arc<dyn Transport>, dir: std::path::PathBuf, strict: bool) -> Arc<Self> {
        std::fs::create_dir_all(&dir).expect("a folder for the answers");
        Arc::new(Self { inner, dir, count: Default::default(), strict, stopped: Default::default() })
    }

    /// What was written has to be taken back in any case.
    fn go_on(&self) {
        self.stopped.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

#[async_trait::async_trait]
impl Transport for Keep {
    async fn send(&self, mut request: TransportRequest) -> Result<TransportResponse, ApiError> {
        use std::sync::atomic::Ordering::Relaxed;
        if self.stopped.load(Relaxed) {
            return Err(ApiError::InvalidInput("an answer before was not a good one".into()));
        }
        request.once |= self.strict;
        let name: String = request.url.split('?').next().unwrap_or("").split("//").last().unwrap_or("").into();
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(80).collect();
        let answer = self.inner.send(request).await;
        let good = |a: &TransportResponse| a.status == 200 && !a.body.windows(12).any(|w| w == b"GenericError");
        if self.strict && !answer.as_ref().is_ok_and(good) {
            println!("STOPPED at {name}: {:?}", answer.as_ref().map(|a| a.status).ok());
            self.stopped.store(true, Relaxed);
        }
        let answer = answer?;
        let n = self.count.fetch_add(1, Relaxed);
        let _ = std::fs::write(self.dir.join(format!("{n:02}-{name}-{}", answer.status)), &answer.body);
        Ok(answer)
    }
}

/// The names of the fields and the kinds of values, never the values.
fn shape(v: &Value, depth: usize) -> String {
    match v {
        Value::Object(o) if depth == 0 => format!("{{{}}}", o.len()),
        Value::Object(o) => {
            let fields = o.iter().map(|(k, v)| match v {
                Value::String(s) if k == "__typename" || k == "state" => format!("{k}={s}"),
                v => format!("{k}:{}", shape(v, depth - 1)),
            });
            format!("{{{}}}", fields.collect::<Vec<_>>().join(", "))
        }
        Value::Array(a) => format!("[{}x {}]", a.len(), a.first().map_or(String::new(), |v| shape(v, depth))),
        Value::String(_) => "text".into(),
        Value::Number(_) => "number".into(),
        Value::Bool(_) => "bool".into(),
        Value::Null => "null".into(),
    }
}

fn say(what: &str, outcome: Result<String, ApiError>) {
    match outcome {
        Ok(text) => println!("{what}: {text}"),
        Err(ApiError::HttpStatus { status, .. }) => println!("{what}: REFUSED {status}"),
        Err(e) => println!("{what}: FAILED {}", format!("{e:?}").split(['(', '{']).next().unwrap_or("")),
    }
}

/// What the other source of names says about rows without one: for each kind of question the status and whether there
/// is a name.
async fn withheld(client: &SpotifyClient, uris: &[&Uri]) -> Result<String, ApiError> {
    use gravify_api::wire::*;
    let mut body = Vec::new();
    write_bytes_field(&mut body, 1, &[]);
    for uri in uris {
        let mut entity = Vec::new();
        write_string_field(&mut entity, 1, uri.as_str());
        for kind in [12, 178] {
            let mut query = Vec::new();
            write_varint_field(&mut query, 1, kind);
            write_bytes_field(&mut entity, 2, &query);
        }
        write_bytes_field(&mut body, 2, &entity);
    }
    let url = format!("{}/extended-metadata/v0/extended-metadata", client.endpoints().spclient_base);
    let answer = client.transport().send(TransportRequest::post_proto(url, body).with_client_token(true)).await?;
    let part = |b: &[u8], n: u32| -> Vec<Vec<u8>> {
        let fields = decode_fields(b).unwrap_or_default();
        fields.iter().filter(|f| f.number == n && f.wire_type == 2).map(|f| f.bytes.to_vec()).collect()
    };
    let mut out = format!("status {}", answer.status);
    for group in part(&answer.body, 2) {
        let kind = first_varint(&decode_fields(&group)?, 2);
        for entry in part(&group, 3) {
            let header = part(&entry, 1).pop().unwrap_or_default();
            let status = first_varint(&decode_fields(&header)?, 1);
            let value = part(&entry, 3).pop().map(|any| part(&any, 2).pop().unwrap_or_default()).unwrap_or_default();
            let sizes: Vec<_> = decode_fields(&value)?.iter().map(|f| (f.number, f.bytes.len())).take(12).collect();
            out.push_str(&format!("\n    kind {kind:?} status {status:?} fields (number, size) {sizes:?}"));
        }
    }
    Ok(out)
}

/// Songs of the account's own playlists: which rows have no name, and whether the saved mark can be read for them.
async fn saved(client: &SpotifyClient, me: &str) -> Outcome {
    let own: Vec<_> = client.rootlist(me).await?.into_iter().filter(|p| p.writable && p.length != Some(0)).collect();
    println!("own playlists: {}, songs: {:?}", own.len(), own.iter().filter_map(|p| p.length).sum::<u64>());
    for list in own.iter().filter(|p| p.length.is_some_and(|n| (40..50).contains(&n))).take(4) {
        let page = client.playlist(&list.uri, PageCursor::first(50)).await?;
        let uris: Vec<Uri> = page.items.iter().map(|r| r.content.uri().clone()).collect();
        let kinds: BTreeSet<_> = uris.iter().map(|u| format!("{:?}", u.kind())).collect();
        let nameless = page.items.iter().filter(|r| r.content.duration_ms() == 0).count();
        println!("rows {}, without a length {nameless}, kinds {kinds:?}", uris.len());
        let gone: Vec<&Uri> =
            page.items.iter().filter(|r| r.content.duration_ms() == 0).map(|r| r.content.uri()).collect();
        if !gone.is_empty() {
            say("  metadata", withheld(client, &gone).await);
        }
        let marks = client.are_in_library(&uris).await;
        say("  marks", marks.map(|m| format!("{} of {} saved", m.iter().filter(|m| m.1).count(), m.len())));
    }
    Ok(())
}

/// The first page of the collection as the server gives it: how many of each kind, and the local songs. Albums and local
/// songs come before the songs of the service.
async fn collection_top(client: &SpotifyClient, me: &str) -> Result<(String, Vec<Uri>), ApiError> {
    use gravify_api::wire::*;
    let mut body = Vec::new();
    write_string_field(&mut body, 1, me);
    write_string_field(&mut body, 2, "collection");
    write_varint_field(&mut body, 4, 300);
    let url = format!("{}/collection/v2/paging", client.endpoints().spclient_base);
    let mut request = TransportRequest::post_proto(url, body);
    let kind = "application/vnd.collection-v2.spotify.proto";
    request.headers = vec![("Content-Type".into(), kind.into()), ("Accept".into(), kind.into())];
    let answer = client.transport().send(request).await?;
    let (mut kinds, mut local) = (std::collections::BTreeMap::<String, usize>::new(), Vec::new());
    for item in decode_fields(&answer.body)?.iter().filter(|f| f.number == 1 && f.wire_type == 2) {
        let Some(uri) = Uri::from_api(&first_string(&decode_fields(item.bytes)?, 1)) else { continue };
        *kinds.entry(format!("{:?}", uri.kind())).or_default() += 1;
        if uri.kind() == UriKind::Local {
            local.push(uri);
        }
    }
    Ok((format!("status {} {kinds:?}", answer.status), local))
}

const MADE_UP: &str = "spotify:local:gravify:test:test:10";

/// What the service does with songs of a PC: a made-up one is saved, looked for in every place, and taken away again.
/// Then it goes into a new playlist, which is deleted at the end.
async fn local(client: &SpotifyClient, keep: &Keep, me: &str) -> Outcome {
    let song = Uri::parse(MADE_UP).unwrap();
    let (kinds, before) = collection_top(client, me).await?;
    println!("collection, first page: {kinds}");
    if before.contains(&song) {
        return Err(ApiError::InvalidInput("the made-up song is there already".into()));
    }
    let one = std::slice::from_ref(&song);
    let saved = client.set_in_collection(me, one, true).await;
    say("saving", saved.clone().map(|()| "accepted".into()));
    if let Err(ApiError::Forbidden { .. } | ApiError::RateLimited { .. } | ApiError::HttpStatus { .. }) = saved {
        // Refused, so there is nothing to take back.
        return saved;
    }
    let seen = look_for(client, me, &song, before).await;
    keep.go_on();
    say("removing", client.set_in_collection(me, one, false).await.map(|()| "accepted".into()));
    let (kinds, after) = collection_top(client, me).await?;
    println!("collection after it: {kinds}, there {}", after.contains(&song));
    seen?;
    let list = client.create_playlist(me, "gravify test", RootlistPosition::Top).await?;
    println!("a playlist: made");
    let filled = fill(client, &list, &song).await;
    keep.go_on();
    say("deleting it", client.delete_playlist(me, &list).await.map(|()| "accepted".into()));
    let left = client.rootlist(me).await?.iter().any(|p| p.uri == list);
    println!("the playlist is still listed: {left}");
    filled
}

async fn look_for(client: &SpotifyClient, me: &str, song: &Uri, before: Vec<Uri>) -> Outcome {
    let (kinds, now) = collection_top(client, me).await?;
    println!(
        "collection with it: {kinds}, there {}, first of the local ones {}",
        now.contains(song),
        now.first() == Some(song)
    );
    let page = client.liked_songs(PageCursor::first(50)).await?;
    let local: Vec<_> =
        page.items.iter().enumerate().filter(|(_, t)| t.uri.kind() == UriKind::Local).map(|(i, _)| i).collect();
    println!("page of Liked Songs: total {:?}, rows {}, local at {local:?}", page.total, page.items.len());
    let query = LibraryQuery {
        filters: vec![LibraryFilter::Playlists],
        order: Some(LibrarySortOrder::Recents),
        cursor: PageCursor::first(20),
        ..Default::default()
    };
    let library = client.library(&query).await?;
    let liked = library.items.iter().find(|i| i.uri.is_liked_songs()).and_then(|i| i.count);
    println!("library: Liked Songs {liked:?}");
    let context = client.resolve_context(&Uri::liked_songs()).await?;
    let local: Vec<_> =
        context.songs.iter().enumerate().filter(|(_, s)| s.0.kind() == UriKind::Local).map(|(i, _)| i).collect();
    println!("played: {} songs, {} more pages, local at {local:?}", context.songs.len(), context.more.len());
    let asked: Vec<Uri> = before.into_iter().chain([song.clone()]).collect();
    let marks = client.are_in_library(&asked).await?;
    println!("marks of the saved ones and of this one: {:?}", shown(&asked, &marks));
    Ok(())
}

async fn fill(client: &SpotifyClient, list: &Uri, song: &Uri) -> Outcome {
    let one = std::slice::from_ref(song);
    let kinds = |p: &Playlist| p.items.iter().map(|r| format!("{:?}", r.content.uri().kind())).collect::<Vec<_>>();
    client.add_to_playlist(list, &[Uri::track("4cOdK2wGLETKBW3PvgPWqT")], PlaylistPosition::Bottom).await?;
    client.add_to_playlist(list, one, PlaylistPosition::Bottom).await?;
    client.add_to_playlist(list, one, PlaylistPosition::Top).await?;
    let rows = client.playlist(list, PageCursor::first(10)).await?;
    println!("song, then local below and above: {:?}", kinds(&rows));
    let last = rows.items.last().ok_or_else(|| ApiError::Decode("no rows".into()))?.uid.clone();
    client.add_to_playlist(list, one, PlaylistPosition::BeforeUid(last)).await?;
    let first = rows.items[0].uid.clone();
    client.remove_from_playlist(list, &[&first]).await?;
    let rows = client.playlist(list, PageCursor::first(10)).await?;
    println!(
        "one more before the last (or at the end, if it could not be moved), the first removed: {:?}",
        kinds(&rows)
    );
    Ok(())
}

fn shown(asked: &[Uri], marks: &[(Uri, bool)]) -> Vec<Option<bool>> {
    asked.iter().map(|u| marks.iter().find(|(m, _)| m == u).map(|(_, saved)| *saved)).collect()
}

async fn read(client: &SpotifyClient, me: &str) -> Outcome {
    let page = |limit| PageCursor { offset: 0, limit, token: None };
    say("own privacy", client.profile_privacy_settings(me).await.map(|_| "read".into()));
    say("artists played lately", client.recently_played_artists(me, 50).await.map(|a| a.len().to_string()));
    // The company's own account, nobody's private one.
    let company = Uri::user("spotify");
    say("is blocking", client.is_user_blocked(me, &company).await.map(|b| b.to_string()));
    say("activity hidden", client.is_activity_hidden(&company).await.map(|s| format!("{s:?}")));
    say("can be reported", client.profile_report_page(&company).await.map(|p| p.is_some().to_string()));

    let news = json!({ "offset": 0, "limit": 50, "onlyUnPlayedItems": false, "includedContentTypes": [],
        "includeEpisodeContentRatingsV2": false });
    say(
        "feed",
        client.graphql(OP_WHATS_NEW, news).await.map(|v| {
            let items =
                v.pointer("/data/whatsNewFeedItems/items").and_then(Value::as_array).cloned().unwrap_or_default();
            let kinds: BTreeSet<_> = items.iter().map(|i| shape(&i["content"], 2)).collect();
            let kinds: BTreeSet<_> = kinds.iter().map(|k| k.chars().take(600).collect::<String>()).collect();
            format!("{}\n  {kinds:#?}", shape(&v, 3))
        }),
    );
    say("feed dot", client.graphql(OP_WHATS_NEW_DOT, json!({})).await.map(|v| shape(&v, 4)));

    let show = Uri::show("1VXcH8QHkjRcTCEd88U3ti");
    let episodes = client.show_episodes(&show, false, page(50)).await;
    say(
        "episodes",
        episodes.as_ref().map_err(Clone::clone).map(|p| {
            let dates: Vec<_> = p.items.iter().map(|e| format!("{:?}", e.release_date)).collect();
            let falling = dates.windows(2).filter(|w| w[0] >= w[1]).count();
            format!("{} of {:?}, {falling} of {} pairs newest first", p.items.len(), p.total, dates.len().max(1) - 1)
        }),
    );
    for uri in episodes.iter().flat_map(|p| &p.items).take(3).map(|e| &e.uri) {
        say("  chapters", client.episode_chapters(uri).await.map(|c| c.len().to_string()));
        let url = client.episode(uri).await.ok().and_then(|e| e.transcript_url);
        println!("  transcript address: {}, with the id: {}", url.is_some(), url.iter().any(|u| u.contains(uri.id())));
        if let Some(url) = url {
            say(
                "  transcript",
                client.transcript(uri, &url).await.map(|t| {
                    format!("{} parts, timed {}", t.parts.len(), t.parts.first().is_some_and(|p| p.start_ms.is_some()))
                }),
            );
        }
    }
    match client.search("Pride and Prejudice", SearchTab::Audiobooks, page(5)).await {
        Ok(found) => {
            println!("audiobooks found: {}", found.audiobooks.items.len());
            if let Some(book) = found.audiobooks.items.first() {
                say(
                    "  facts",
                    client.book_facts(&book.uri).await.map(|f| {
                        format!(
                            "authors {}, with page {}, length {}, date {}, label {}, capped {}",
                            f.authors.len(),
                            f.authors.iter().filter(|a| a.1.is_some()).count(),
                            f.duration_ms > 0,
                            f.published.is_some(),
                            f.signifier.is_some(),
                            f.capped
                        )
                    }),
                );
            }
        }
        Err(e) => say("audiobooks", Err(e)),
    }

    say("own list", client.rootlist(me).await.map(|l| l.len().to_string()));

    Ok(())
}

/// What the pages of the bell, the clock and the authors are made of, each asked for once.
async fn feeds(client: &SpotifyClient) -> Outcome {
    let recents = client.recents().await;
    say(
        "recents",
        recents.as_ref().map_err(Clone::clone).map(|r| {
            let count = |f: &dyn Fn(&gravify_api::recents::RecentEntry) -> bool| r.iter().filter(|e| f(e)).count();
            format!(
                "{} lines, {} open a group, {} are inside one, {} with a kind, {} with a reason, {} with a number",
                r.len(),
                count(&|e| e.opens.is_some()),
                count(&|e| e.inside.is_some()),
                count(&|e| !e.content.is_empty()),
                count(&|e| e.reason.is_some()),
                count(&|e| e.count > 0),
            )
        }),
    );
    let mut things: Vec<Uri> = recents.unwrap_or_default().iter().filter_map(|e| e.thing()).collect();
    things.truncate(100);
    if !things.is_empty() {
        say(
            "their names",
            client.identities(&things).await.map(|found| {
                let kinds: std::collections::BTreeMap<_, _> = things.iter().fold(Default::default(), |mut all, uri| {
                    let one: &mut (usize, usize, usize) = all.entry(uri.kind().as_str()).or_default();
                    one.0 += 1;
                    one.1 += usize::from(found.contains_key(uri));
                    one.2 += usize::from(found.get(uri).is_some_and(|i| !i.images.sources.is_empty()));
                    all
                });
                format!("asked, named, with a picture: {kinds:?}")
            }),
        );
    }
    say("unread", client.has_unread_notifications().await.map(|u| u.to_string()));
    say(
        "updates",
        client.notifications(None).await.map(|p| {
            let count =
                |f: &dyn Fn(&gravify_api::notifications::Notification) -> bool| p.items.iter().filter(|e| f(e)).count();
            format!(
                "{}, {} unread, {} with a time, {} with a cover, {} with people, {} lead somewhere, more {}, newest {}",
                p.items.len(),
                count(&|n| n.unread),
                count(&|n| n.created_ms.is_some()),
                count(&|n| n.cover.is_some()),
                count(&|n| !n.people.is_empty()),
                count(&|n| n.target.is_some()),
                p.next.is_some(),
                p.latest.is_some()
            )
        }),
    );
    let episodes = Uri::playlist("37i9dQZF1FgnTBfUlzkeKt");
    say(
        "saved episodes",
        client
            .playlist(&episodes, PageCursor::first(50))
            .await
            .map(|p| format!("{} of {}", p.items.len(), p.total_count)),
    );
    // A public author, found through a public book.
    let found = client.search("Pride and Prejudice", SearchTab::Audiobooks, PageCursor::first(1)).await?;
    let Some(book) = found.audiobooks.items.first() else { return Ok(()) };
    let author = client.book_facts(&book.uri).await?.authors.into_iter().find_map(|a| a.1);
    if let Some(author) = author {
        say(
            "author",
            client.author(&author, 10).await.map(|a| {
                let books = |f: &dyn Fn(&gravify_api::traits::Book) -> bool| a.books.iter().filter(|b| f(b)).count();
                format!(
                    "text {}, pictures {}, colour {}; {} books: {} with length, {} with a picture, {} with text, {} playable",
                    !a.identity.description.is_empty(),
                    a.identity.images.sources.len(),
                    a.identity.color.is_some(),
                    a.books.len(),
                    books(&|b| b.duration_ms > 0),
                    books(&|b| !b.identity.images.sources.is_empty()),
                    books(&|b| !b.description.is_empty()),
                    books(&|b| b.playable),
                )
            }),
        );
    }
    Ok(())
}

/// The chips above Liked Songs, and whether every one of them has songs.
async fn genres(client: &SpotifyClient, me: &str) -> Outcome {
    let chips = client.liked_genres().await?;
    let named = chips.iter().filter(|c| c.title.to_lowercase() == c.word.to_lowercase()).count();
    println!("chips: {}, titled like their word: {named}", chips.len());
    let total = client.liked_songs(PageCursor { offset: 0, limit: 1, token: None }).await?.total;
    let saved = client.saved_tracks(me).await?;
    println!("saved songs: {} of {total:?}", saved.len());
    let facts = client.track_facts(&saved).await?;
    println!("described: {}", facts.values().filter(|f| !f.words.is_empty()).count());
    let minutes = facts.values().map(|f| f.duration_ms).sum::<u64>() / 60_000;
    println!("without a length: {}", saved.iter().filter(|u| facts.get(u).is_none_or(|f| f.duration_ms == 0)).count());
    println!("together: {} hr {} min", minutes / 60, minutes % 60);
    for chip in chips {
        let wanted = chip.word.to_lowercase();
        let count = |same: &dyn Fn(&str) -> bool| facts.values().filter(|f| f.words.iter().any(|w| same(w))).count();
        println!(
            "  exactly {}, any case {}, inside {}",
            count(&|w| w == &*chip.word),
            count(&|w| w.to_lowercase() == wanted),
            count(&|w| w.to_lowercase().contains(&wanted))
        );
    }
    Ok(())
}

/// What the first run left open.
async fn open(client: &SpotifyClient) -> Outcome {
    match client.graphql(OP_WHATS_NEW_DOT, json!({})).await {
        Err(ApiError::GraphQl { messages, .. }) => println!("feed dot: {}", messages.join("; ")),
        other => say("feed dot", other.map(|v| shape(&v, 4))),
    }
    say(
        "news",
        client.whats_new(Default::default()).await.map(|n| {
            format!(
                "{}, unseen {}, seen {}",
                n.len(),
                n.iter().filter(|n| n.unseen).count(),
                n.iter().filter(|n| n.seen_at_ms.is_some()).count()
            )
        }),
    );
    Ok(())
}

/// Writes, only in two private playlists that are made for this and deleted at the end.
async fn write(client: &SpotifyClient, live: &LiveTransport, me: &str, picture: Vec<u8>) -> Outcome {
    let before = client.rootlist(me).await?.len();
    let mut made = Vec::new();
    let done = write_into(client, live, me, picture, &mut made).await;
    for playlist in &made {
        say("deleted", client.delete_playlist(me, playlist).await.map(|_| "yes".into()));
    }
    let after = client.rootlist(me).await?;
    let left = after.iter().filter(|row| made.contains(&row.uri)).count();
    println!("playlists and folders before {before}, after {}, left over {left}", after.len());
    done
}

async fn write_into(
    client: &SpotifyClient,
    live: &LiveTransport,
    me: &str,
    picture: Vec<u8>,
    made: &mut Vec<Uri>,
) -> Outcome {
    let page = || PageCursor { offset: 0, limit: 10, token: None };
    let song = Uri::track("4uLU6hMCjMI75M1A2tKUQC");
    let list = client.create_playlist(me, "gravify test", RootlistPosition::Top).await?;
    made.push(list.clone());
    client.set_playlist_public(me, &list, false).await?;
    println!("created, private");

    client.add_to_playlist(&list, std::slice::from_ref(&song), PlaylistPosition::Bottom).await?;
    let own = client.rootlist(me).await?.into_iter().find(|row| row.uri == list);
    println!("in the own list: {}, can be written to: {}", own.is_some(), own.is_some_and(|row| row.writable));
    let other = Uri::track("7GhIk7Il098yCjg4BQjzvb");
    say("added at the top", client.add_to_playlist(&list, &[other], PlaylistPosition::Top).await.map(|_| "yes".into()));
    let uids = client.playlist(&list, page()).await?.items.iter().map(|i| i.uid.clone()).collect::<Vec<_>>();
    if let [first, last] = &uids[..] {
        let after = PlaylistPosition::AfterUid(last.clone());
        say("moved", client.move_playlist_items(&list, &[first], after).await.map(|_| "yes".into()));
        let now = client.playlist(&list, page()).await?.items.iter().map(|i| i.uid.clone()).collect::<Vec<_>>();
        println!("  in the new order: {}", now == [last.clone(), first.clone()]);
        say("removed", client.remove_from_playlist(&list, &[first]).await.map(|_| "yes".into()));
        println!("  left: {}", client.playlist(&list, page()).await?.items.len());
    }
    say(
        "suggestions",
        client
            .playlist_recommendations(&list, std::slice::from_ref(&song), 10)
            .await
            .map(|p| p.items.len().to_string()),
    );

    let cover =
        |p: &Playlist| p.images.sources.iter().any(|i| !i.url.contains("mosaic") && !i.url.contains("ab67616d"));
    say("cover set", client.set_playlist_cover(&list, picture).await.map(|_| "yes".into()));
    say("  own cover shown", client.playlist(&list, page()).await.map(|p| cover(&p).to_string()));
    say("cover removed", client.remove_playlist_cover(&list).await.map(|_| "yes".into()));
    say("  own cover shown", client.playlist(&list, page()).await.map(|p| cover(&p).to_string()));

    for to in [true, false] {
        say("song hidden here", client.set_hidden(me, &song, Some(&list), to).await.map(|_| to.to_string()));
        say(
            "  in the set",
            client.hidden_in_contexts(me).await.map(|h| h.contains(&(list.clone(), song.clone())).to_string()),
        );
    }
    for to in [true, false] {
        say(
            "list left out of the taste profile",
            client.set_excluded_from_taste(me, &list, to).await.map(|_| to.to_string()),
        );
    }
    let (mixed, outcome) = client.create_mixed_playlist(me, "gravify test 2", RootlistPosition::Top).await?;
    made.push(mixed.clone());
    client.set_playlist_public(me, &mixed, false).await?;
    say("mixing", outcome.map(|_| "accepted".into()));
    let url = format!("https://spclient.wg.spotify.com/playlist/v2/playlist/{}", mixed.id());
    let plain = live.send(TransportRequest::get(&url).with_header("Accept", "application/json")).await?;
    println!("  as a list: {}", shape(&plain.json()?, 4));
    let lens = TransportRequest::get(&url)
        .with_header("Accept", "application/json")
        .with_header("spotify-apply-lenses", "mix");
    println!("  with the lens: {}", shape(&live.send(lens).await?.json()?, 4));
    Ok(())
}

/// Mixing on a private playlist made for it: what the server accepts and what it answers. Plays nothing.
async fn mix(client: &SpotifyClient, me: &str) -> Outcome {
    let before = client.rootlist(me).await?.len();
    let mut made = Vec::new();
    let done = mix_into(client, me, &mut made).await;
    for playlist in &made {
        say("deleted", client.delete_playlist(me, playlist).await.map(|_| "yes".into()));
    }
    let after = client.rootlist(me).await?;
    let left = after.iter().filter(|row| made.contains(&row.uri)).count();
    println!("playlists and folders before {before}, after {}, left over {left}", after.len());
    done
}

async fn mix_into(client: &SpotifyClient, me: &str, made: &mut Vec<Uri>) -> Outcome {
    let songs =
        ["4uLU6hMCjMI75M1A2tKUQC", "7GhIk7Il098yCjg4BQjzvb", "0VjIjW4GlUZAMYd2vXMi3b", "7qiZfU4dY1lWllzX7mPBI3"]
            .map(Uri::track);
    let audio = client.track_mix_audio(&songs).await;
    say(
        "tempo, key, waveform",
        audio.map(|a| {
            let count = |f: fn(&gravify_model::TrackAudioInfo) -> bool| a.values().filter(|i| f(i)).count();
            let (bpm, key) = (count(|i| i.bpm.is_some()), count(|i| i.key.is_some()));
            format!("{} answers, tempo {bpm}, key {key}, waveform {}", a.len(), count(|i| i.waveform.is_some()))
        }),
    );
    let list = client.create_playlist(me, "gravify test", RootlistPosition::Top).await?;
    made.push(list.clone());
    client.set_playlist_public(me, &list, false).await?;
    client.add_to_playlist(&list, &songs, PlaylistPosition::Bottom).await?;
    println!("created, private, four songs");
    let revision = || async {
        let page = client.playlist(&list, PageCursor { offset: 0, limit: 10, token: None }).await?;
        page.revision.map(|r| r.to_string()).ok_or_else(|| ApiError::Decode("no revision".into()))
    };
    let look = |what: &'static str| {
        let list = list.clone();
        async move {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            let lens = client.playlist_mix_lens(&list).await;
            let text = lens.as_ref().map_err(Clone::clone).map(|l| {
                let with = |f: fn(&gravify_model::PlaylistItemMix) -> bool| l.items.iter().filter(|i| f(&i.2)).count();
                let (decorated, transitions) = (with(|m| m.decorated), with(|m| m.transition.is_some()));
                let (mixed, own) = (l.mix.mixed, l.mix.has_custom_transitions);
                format!("mixed {mixed}, own transitions {own}, decorated {decorated}, transitions {transitions}")
            });
            say(what, text);
            let meta = client.playlist_mix_metadata(&list).await;
            say("  metadata", meta.map(|(lenses, mixed)| format!("lenses {}, mixed {mixed}", lenses.len())));
            lens.ok().and_then(|l| l.items.into_iter().next()?.0)
        }
    };
    let accepted = |r: Result<(), ApiError>| r.map(|_| "accepted".to_owned());
    look("before").await;
    say("mixing on", accepted(client.set_playlist_mix_state(&list, &revision().await?, true).await));
    let row = look("  now").await.ok_or_else(|| ApiError::Decode("no row".into()))?;
    let recipe = gravify_model::TransitionRecipe {
        overlap: Some(gravify_model::TransitionOverlap {
            start_a_ms: 200_000,
            duration_ms: 8_000,
            track_a_uri: songs[0].as_str().into(),
            track_b_uri: songs[1].as_str().into(),
            ..Default::default()
        }),
        is_overlap_override: true,
        ..Default::default()
    };
    for (what, recipe) in [("transition kept", Some(&recipe)), ("transition cleared", None)] {
        let base = revision().await?;
        let done = client.set_playlist_transition(&list, &base, (&row, &songs[0]), recipe, None).await;
        say(what, accepted(done));
        look("  now").await;
    }
    match client.duplicate_mixed_playlist(me, &list, &[]).await {
        Ok(copy) => {
            made.push(copy.clone());
            let page = client.playlist(&copy, PageCursor { offset: 0, limit: 10, token: None }).await?;
            println!("duplicated: {} songs", page.items.len());
        }
        Err(e) => say("duplicated", Err(e)),
    }
    say("mixing off", accepted(client.set_playlist_mix_state(&list, &revision().await?, false).await));
    look("  now").await;
    Ok(())
}

/// Questions the client does not ask yet, once each, so that their answers can be implemented from a recording. The only
/// thing written is a private playlist, deleted at the end. The words are public ones: a city, a band.
async fn wanted(client: &SpotifyClient, live: &LiveTransport, me: &str, kept: &std::path::Path) -> Outcome {
    let ask = |name: &'static str, sha256: &'static str, variables: Value| async move {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let op = PersistedOperation { name, kind: OperationKind::Query, sha256 };
        let answer = client.graphql(op, variables).await;
        if let Ok(v) = &answer {
            let _ = std::fs::write(kept.join(format!("wanted-{name}.json")), v.to_string());
        }
        say(name, answer.as_ref().map_err(Clone::clone).map(|v| shape(v, 7).chars().take(1500).collect()));
        answer.unwrap_or_default()
    };
    ask("userLocation", "079939378ca79b67c6d047be9152ea940d21f10bbfa2f5d4cf4d8320d87774c2", json!({})).await;
    let hash = "320698465a352f0d0247ec8ed02471244106d4199820f99de4d0a785561c2b03";
    ask("ArtistConcertsPageLocation", hash, json!({})).await;
    let hash = "43ededefcba8b3f519fd0c2d6c025dfeec9f742cf47d04a3c3711d95b27deda3";
    let places = ask("searchConcertLocations", hash, json!({ "query": "London" })).await;
    let place = find(&places, "geonameId").cloned().unwrap_or_default();
    let id = place["geonameId"].as_str().map(str::to_owned).unwrap_or_else(|| place["geonameId"].to_string());
    let geo = place.get("geohash").or_else(|| place.get("geoHash")).cloned().unwrap_or_default();
    let hash = "b13f195349f188fee25480ae889d782852d68663bf07743c654244454750d681";
    ask("concertLocationDetails", hash, json!({ "geonameId": id, "isAnonymous": false })).await;
    let hash = "a409c1eb39b6345e7993d424d2408b65a6699bafc2b8a03217033e517cd76b72";
    ask("concertConcepts", hash, json!({ "geohash": geo, "conceptUri": null })).await;
    let where_ = json!({ "geoHash": geo, "geonameId": id, "dateRange": null, "conceptUris": null, "radiusInKm": 100 });
    let mut feed = where_.clone();
    feed["paginationKey"] = Value::Null;
    let hash = "9cae2dbee3f47904c60bab45256260b3ddb9844d5ef25038c17112619d14ce9a";
    let feed = ask("concertFeed", hash, feed).await;
    let hash = "29be9d486e073a49268e13ed9e2d2180187e669fcb7a19b98011aca7ab61b141";
    ask("concertCount", hash, where_).await;
    let text = feed.to_string();
    if let Some(at) = text.find("spotify:concert:") {
        let uri: String = text[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':').collect();
        let hash = "14ad2df47d26f4e3c5314aeb2c055d949a026b32e02095494d1c76671b74ffc9";
        ask("concert", hash, json!({ "uri": uri, "authenticated": true })).await;
    }
    let band = "spotify:artist:4gzpq5DPGxSnKTe4SA8HAU";
    let hash = "ef53c43b865496b9890b7167eab1dc614a8949ef9451b3c41184ea888de8bd2b";
    ask("ArtistConcerts", hash, json!({ "artistUri": band, "geoHash": geo, "includeNearby": true })).await;
    let page = client
        .graphql(
            OP_ARTIST_OVERVIEW,
            json!({ "uri": band, "locale": "", "preReleaseV2": true, "includeMusicVideoPreviews": false }),
        )
        .await
        .unwrap_or_default();
    let entry = page.pointer("/data/artistUnion/watchFeedEntrypoint").cloned().unwrap_or_default();
    println!("entry of the watch feed: {}", shape(&entry, 4));
    if let Some(uri) = entry["entrypointUri"].as_str() {
        let hash = "d1a805f815ee0c20281330317d8c00c8fce9026686a86c38bc700ccaefb9ac5c";
        ask("watchFeedEntity", hash, json!({ "watchFeedUri": uri, "limit": 25, "offset": 0 })).await;
    }

    let list = client.create_playlist(me, "gravify test", RootlistPosition::Top).await?;
    let done = invitation(client, live, me, &list, kept).await;
    say("deleted", client.delete_playlist(me, &list).await.map(|_| "yes".into()));
    let left = client.rootlist(me).await?.iter().filter(|row| row.uri == list).count();
    println!("left over {left}");
    done
}

/// The first object with this field.
fn find<'a>(v: &'a Value, field: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) if o.get(field).is_some_and(|f| !f.is_null()) => Some(v),
        Value::Object(o) => o.values().find_map(|v| find(v, field)),
        Value::Array(a) => a.iter().find_map(|v| find(v, field)),
        _ => None,
    }
}

async fn invitation(
    client: &SpotifyClient,
    live: &LiveTransport,
    me: &str,
    list: &Uri,
    kept: &std::path::Path,
) -> Outcome {
    client.set_playlist_public(me, list, false).await?;
    let base = format!("https://spclient.wg.spotify.com/playlist-permission/v1/playlist/{}", list.id());
    let body = json!({ "permission": { "permissionLevel": "CONTRIBUTOR" }, "ttlMs": 604_800_000 });
    let get = |path: &str| TransportRequest::get(format!("{base}/{path}")).with_header("Accept", "application/json");
    let grant = TransportRequest::post_json(format!("{base}/permission-grant"), &body)?;
    for (name, request) in [
        ("permission-base", get("permission/base")),
        ("member-limit", get("permission/member-limit")),
        ("permission-grant", grant.with_header("Accept", "application/json")),
    ] {
        let answer = live.send(request).await?;
        let _ = std::fs::write(kept.join(format!("wanted-{name}.json")), &answer.body);
        println!("{name}: status {}, {}", answer.status, answer.json().map(|v| shape(&v, 4)).unwrap_or_default());
    }
    Ok(())
}

/// The library in the order of the user, the way the sidebar asks for it.
async fn order(client: &SpotifyClient) -> Outcome {
    for (filters, limit) in
        [(vec![LibraryFilter::Playlists], 50), (vec![LibraryFilter::Playlists, LibraryFilter::ByYou], 50)]
    {
        let query = LibraryQuery {
            order: Some(LibrarySortOrder::Custom),
            cursor: PageCursor::first(limit),
            filters: filters.clone(),
            ..Default::default()
        };
        match client.library(&query).await {
            Ok(page) => println!("{} filters: {} of {}", filters.len(), page.items.len(), page.total_count),
            Err(ApiError::GraphQl { messages, .. }) => println!("{} filters: {}", filters.len(), messages.join("; ")),
            Err(e) => say("custom order", Err(e)),
        }
    }
    Ok(())
}

/// What the account keeps about shuffle: how many lists of each kind, and how many of them are on.
async fn shuffle(client: &SpotifyClient) -> Result<Vec<gravify_model::ListShuffle>, ApiError> {
    let all = client.list_shuffles().await?;
    let mut kinds = std::collections::BTreeMap::<_, [usize; 4]>::new();
    for choice in &all {
        let count = kinds.entry(choice.list.kind().as_str()).or_default();
        count[0] += 1;
        count[1] += usize::from(choice.on == Some(true));
        count[2] += usize::from(choice.on == Some(false));
        count[3] += usize::from(choice.smart == Some(true));
    }
    println!("choices: {}; kind: [all, on, off, smart] {kinds:?}", all.len());
    Ok(all)
}

/// Eight requests: a playlist is made, hidden, shuffled, looked up, turned off again and deleted.
async fn shuffle_write(client: &SpotifyClient, keep: &Keep) -> Outcome {
    let about = client.graphql(OP_PROFILE_ATTRIBUTES, json!({})).await?;
    let me = about.pointer("/data/me/profile/username").and_then(Value::as_str).unwrap_or_default();
    if me.is_empty() {
        return Err(ApiError::Decode("no name of the account".into()));
    }
    let list = client.create_playlist(me, "gravify test", RootlistPosition::Top).await?;
    println!("a playlist: made");
    let tried = async {
        client.set_playlist_public(me, &list, false).await?;
        client.set_list_shuffle(&list, true, false).await?;
        let kept = shuffle(client).await?.into_iter().find(|c| c.list == list);
        println!("its choice: {:?}", kept.map(|c| (c.on, c.smart)));
        client.set_list_shuffle(&list, false, false).await
    };
    let tried = tried.await;
    keep.go_on();
    say("deleting it", client.delete_playlist(me, &list).await.map(|()| "accepted".into()));
    tried
}

#[tokio::main]
async fn main() {
    let dir = std::path::Path::new(&std::env::var("LOCALAPPDATA").unwrap()).join("GravifyLab/session-root/rustify");
    let session = SessionManager::open(SessionConfig::new(dir, LAB_MUTEX_NAME)).await.expect("no session");
    let live = LiveTransport::new(LiveConfig::default(), Some(session)).expect("no transport");
    let live = Arc::new(live);
    let what = std::env::args().nth(1).unwrap_or_default();
    let strict = matches!(&*what, "local" | "shuffle" | "shuffle-write");
    let folder = if strict { "GravifyLab/live-check-local" } else { "GravifyLab/live-check" };
    let kept = std::path::Path::new(&std::env::var("LOCALAPPDATA").unwrap()).join(folder);
    let keep = Keep::new(live.clone(), kept.clone(), strict);
    let client = SpotifyClient::new(keep.clone());
    if what.starts_with("shuffle") {
        let done =
            if what == "shuffle" { shuffle(&client).await.map(drop) } else { shuffle_write(&client, &keep).await };
        return say("end", done.map(|_| "done".into()));
    }
    let me = client.account_profile().await.expect("no account").username;
    let done = match std::env::args().nth(1).as_deref() {
        Some("read") => read(&client, &me).await,
        Some("genres") => genres(&client, &me).await,
        Some("feeds") => feeds(&client).await,
        Some("saved") => saved(&client, &me).await,
        Some("local") => local(&client, &keep, &me).await,
        Some("open") => open(&client).await,
        Some("settings") => client.account_settings().await.map(|s| println!("may have lossless: {}", s.lossless)),
        Some("order") => order(&client).await,
        Some("mix") => mix(&client, &me).await,
        Some("wanted") => wanted(&client, &live, &me, &kept).await,
        Some("write") => {
            let picture = std::fs::read(std::env::args().nth(2).expect("a picture")).expect("a picture");
            write(&client, &live, &me, picture).await
        }
        _ => panic!("read, genres, feeds, saved, local, open, settings, order, mix, wanted or write"),
    };
    say("end", done.map(|_| "done".into()));
}
