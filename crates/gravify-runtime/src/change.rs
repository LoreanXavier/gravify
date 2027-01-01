//! Maps `gravify-state` [`Change`] mutations to `gravify-api` [`SpotifyClient`] write calls.
//! Writes are never retried automatically.

use crate::fetch::{failure_from_api, Memory};
use crate::runtime::CoverSource;
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::local::same;
use gravify_model::{AccountSetting, PlaylistPosition, RootlistPosition, Uri, UriKind};
use gravify_state::{Change, Failure, Query, Shuffle};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, RwLock};

/// Batch limit used when saving/following or editing lists when docs/spec does not set another.
pub const WRITE_BATCH: usize = 50;

#[derive(Debug)]
pub enum ChangeError {
    Api(ApiError),
    Unsupported(&'static str),
    /// The chosen file is not there any more.
    NoCover,
    /// The playlist was made, but not all songs are in it.
    Unfinished(ApiError),
}

impl ChangeError {
    pub fn to_failure(&self) -> Failure {
        match self {
            Self::Api(err) => failure_from_api(err),
            Self::Unfinished(err) => match failure_from_api(err) {
                Failure::SignedOut => Failure::SignedOut,
                _ => Failure::Unfinished,
            },
            Self::Unsupported(_) | Self::NoCover => Failure::Other,
        }
    }

    pub fn api_error(&self) -> Option<&ApiError> {
        match self {
            Self::Api(err) | Self::Unfinished(err) => Some(err),
            Self::Unsupported(_) | Self::NoCover => None,
        }
    }
}

impl From<ApiError> for ChangeError {
    fn from(err: ApiError) -> Self {
        Self::Api(err)
    }
}

/// A new playlist becomes public when the account wants that. The playlist is there either way, so a refusal is not
/// reported as one of the change.
pub async fn follow_up(
    client: &SpotifyClient,
    change: &Change,
    result: &Result<Option<Uri>, ChangeError>,
    cached_username: &RwLock<Option<Arc<str>>>,
    memory: &Memory,
) {
    match (change, result) {
        (Change::Save { uris, to }, Ok(_)) => memory.liked.change(uris, *to),
        (Change::Save { uris, .. }, Err(_)) if uris.len() > 1 => memory.liked.unsure(),
        (Change::Curate { item, saved: Some(to), .. }, Ok(_)) => memory.liked.change(std::slice::from_ref(item), *to),
        (Change::Played { episode, to }, Ok(_)) => memory.finished.set(episode, *to).await,
        (Change::Account(AccountSetting::NewPlaylists, to), Ok(_)) => memory.publish_new.store(*to, Relaxed),
        (Change::CreateMixedPlaylist { .. }, Ok(Some(uri))) => {
            if memory.publish_new.load(Relaxed) {
                if let Ok(me) = resolve_username(client, cached_username).await {
                    let _ = client.set_playlist_public(&me, uri, true).await;
                }
            }
        }
        (Change::CreatePlaylist { private: false, .. }, Ok(Some(uri))) if memory.publish_new.load(Relaxed) => {
            if let Ok(me) = resolve_username(client, cached_username).await {
                let _ = client.set_playlist_public(&me, uri, true).await;
            }
        }
        _ => {}
    }
}

/// Executes one [`Change`] without retrying on failure.
pub async fn apply(
    client: &SpotifyClient,
    change: &Change,
    cached_username: &RwLock<Option<Arc<str>>>,
    covers: Option<&CoverSource>,
) -> Result<Option<Uri>, ChangeError> {
    apply_with_memory(client, change, cached_username, covers, None).await
}

/// Executes one [`Change`], using `memory` so mixed-playlist state is only recorded after acceptance and
/// a retried duplicate reuses the already created copy instead of making a second one.
pub async fn apply_with_memory(
    client: &SpotifyClient,
    change: &Change,
    cached_username: &RwLock<Option<Arc<str>>>,
    covers: Option<&CoverSource>,
    memory: Option<&Memory>,
) -> Result<Option<Uri>, ChangeError> {
    if let Some(memory) = memory {
        memory.forget_duplicates(change);
    }
    match change {
        Change::Save { uris, to } => {
            apply_save(client, uris, *to, cached_username, memory).await?;
            Ok(None)
        }
        Change::Pin { uri, to } => {
            if *to {
                client.pin_library_item(uri).await?;
            } else {
                client.unpin_library_item(uri).await?;
            }
            Ok(None)
        }
        Change::MoveLibrary { uri, folder, at, pinned, was_pinned } => {
            if *pinned {
                if !was_pinned {
                    client.pin_library_item(uri).await?;
                }
            } else {
                let user = resolve_username(client, cached_username).await?;
                client.move_library_items(&user, std::slice::from_ref(uri), folder.as_ref(), at).await?;
                if *was_pinned {
                    client.unpin_library_item(uri).await?;
                }
            }
            Ok(None)
        }
        Change::MoveToFolder { items, folder } => {
            if !items.is_empty() {
                let user = resolve_username(client, cached_username).await?;
                client.move_library_items(&user, items, folder.as_ref(), &RootlistPosition::Top).await?;
            }
            Ok(None)
        }
        Change::CreateMixedPlaylist { name, folder } => {
            let username = resolve_username(client, cached_username).await?;
            let position = folder.clone().map_or(RootlistPosition::Top, RootlistPosition::AfterUri);
            // The official client opens the playlist too when it could not be made a mixed one,
            // but it counts as mixed only when the server accepted `mix-state`.
            let (uri, _) = client.create_mixed_playlist(&username, name, position).await?;
            Ok(Some(uri))
        }
        Change::SetPlaylistMix { playlist, action, revision } => {
            // From a menu the list may not have been opened yet.
            let revision = match revision {
                Some(known) => Some(known.clone()),
                None => client.playlist(playlist, gravify_model::PageCursor::first(1)).await?.revision,
            };
            client.set_playlist_mix(playlist, revision.as_deref().unwrap_or_default(), *action).await?;
            Ok(None)
        }
        Change::DuplicateMixedPlaylist { playlist, item_uid, recipe } => {
            let username = resolve_username(client, cached_username).await?;
            let key = (playlist.canonical_playlist(), item_uid.clone(), recipe.as_deref().cloned());
            let started = memory.and_then(|m| {
                let list = m.pending_duplicates.read().unwrap_or_else(|e| e.into_inner());
                list.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone())
            });
            let save_pending = |entry: &crate::fetch::PendingDuplicate| {
                if let Some(mem) = memory {
                    let mut list = mem.pending_duplicates.write().unwrap_or_else(|e| e.into_inner());
                    if let Some((_, existing)) = list.iter_mut().find(|(k, _)| *k == key) {
                        *existing = entry.clone();
                    } else {
                        list.push((key.clone(), entry.clone()));
                    }
                }
            };
            // Only the answer to this press names the revision. After a failed one the copy may have another.
            let mut revision = None;
            let mut pending = if let Some(started) = started {
                started
            } else {
                let overrides: Vec<(&str, &gravify_model::TransitionRecipe)> = match (item_uid, recipe) {
                    (Some(uid), Some(r)) => vec![(uid.as_ref(), r.as_ref())],
                    _ => Vec::new(),
                };
                let (uri, at) = client.duplicate_playlist_copy(playlist, &overrides).await?;
                revision = at;
                let created =
                    crate::fetch::PendingDuplicate { uri, in_rootlist: false, made: std::time::Instant::now() };
                save_pending(&created);
                created
            };
            if !pending.in_rootlist {
                client.add_to_rootlist(&username, std::slice::from_ref(&pending.uri), RootlistPosition::Top).await?;
                pending.in_rootlist = true;
                save_pending(&pending);
            }
            let revision = match revision {
                Some(revision) => revision,
                None => client.playlist_revision(&pending.uri).await?,
            };
            client.set_playlist_mix_state(&pending.uri, &revision, true).await?;
            if let Some(mem) = memory {
                mem.pending_duplicates.write().unwrap_or_else(|e| e.into_inner()).retain(|(k, _)| *k != key);
            }
            Ok(Some(pending.uri))
        }
        Change::SetTransition { playlist, item_uid, song, revision, recipe, previous } => {
            let prev = previous.as_ref().map(|(is_user, r)| (*is_user, r.as_ref()));
            client
                .set_playlist_transition(
                    playlist,
                    revision.as_deref().unwrap_or_default(),
                    (item_uid, song),
                    recipe.as_deref(),
                    prev,
                )
                .await?;
            Ok(None)
        }
        Change::AddToPlaylist { playlist, items, at, .. } => {
            add_playlist_items(client, playlist, items, at).await?;
            Ok(None)
        }
        Change::RemoveFromPlaylist { playlist, uids } => {
            for chunk in uids.chunks(WRITE_BATCH) {
                let refs: Vec<&str> = chunk.iter().map(AsRef::as_ref).collect();
                client.remove_from_playlist(playlist, &refs).await?;
            }
            Ok(None)
        }
        Change::Curate { item, saved, add, remove, .. } => {
            let one = std::slice::from_ref(item);
            for place in add.iter() {
                add_playlist_items(client, &place.uri, one, &PlaylistPosition::Bottom).await?;
            }
            for place in remove.iter() {
                // The rows as they are now, not as they were when the sheet was opened.
                let content = client.playlist_all(&place.uri).await?;
                let uids: Vec<&str> =
                    content.items.iter().filter(|r| same(r.content.uri(), item)).map(|r| r.uid.as_ref()).collect();
                for chunk in uids.chunks(WRITE_BATCH) {
                    client.remove_from_playlist(&place.uri, chunk).await?;
                }
            }
            // Last, so that a failure means that this did not happen.
            if let Some(to) = saved {
                apply_save(client, one, *to, cached_username, memory).await?;
            }
            Ok(None)
        }
        Change::MoveInPlaylist { playlist, uids, to } => {
            let refs: Vec<&str> = uids.iter().map(AsRef::as_ref).collect();
            client.move_playlist_items(playlist, &refs, to.clone()).await?;
            Ok(None)
        }
        Change::CreatePlaylist { name, items, folder, .. } => {
            let username = resolve_username(client, cached_username).await?;
            let position = folder.clone().map_or(RootlistPosition::Top, RootlistPosition::AfterUri);
            let uri = client.create_playlist(&username, name, position).await?;
            // Nothing is tried again: the user hears of it, and the playlist is there to go on with.
            let added = add_playlist_items(client, &uri, items, &PlaylistPosition::Bottom).await;
            added.map_err(ChangeError::Unfinished)?;
            Ok(Some(uri))
        }
        Change::EditPlaylist { playlist, update } => {
            client.update_playlist_metadata(playlist, update).await?;
            Ok(None)
        }
        Change::PublishPlaylist { playlist, public } => {
            let username = resolve_username(client, cached_username).await?;
            client.set_playlist_public(&username, playlist, *public).await?;
            Ok(None)
        }
        Change::DeletePlaylist(uri) => {
            let username = resolve_username(client, cached_username).await?;
            client.delete_playlist(&username, uri).await?;
            Ok(None)
        }
        // The official client leaves through its native part. No address for it is known, so none is tried.
        Change::LeavePlaylist(_) => {
            Err(ApiError::InvalidInput("no request for leaving a playlist is known".into()).into())
        }
        Change::CreateFolder { name, folder, items } => {
            let username = resolve_username(client, cached_username).await?;
            let position = folder.clone().map_or(RootlistPosition::Top, RootlistPosition::AfterUri);
            let folder_uri = client.create_folder(&username, name, position).await?;
            if !items.is_empty() {
                let target = RootlistPosition::AfterUri(folder_uri.clone());
                for chunk in items.chunks(WRITE_BATCH).rev() {
                    client.move_in_rootlist(&username, chunk, target.clone()).await?;
                }
            }
            Ok(Some(folder_uri))
        }
        Change::RenameFolder { folder, name } => {
            let username = resolve_username(client, cached_username).await?;
            client.rename_folder(&username, folder, name).await?;
            Ok(None)
        }
        Change::DeleteFolder(folder) => {
            let username = resolve_username(client, cached_username).await?;
            client.delete_folder(&username, folder).await?;
            Ok(None)
        }
        Change::EditProfile { user, name, photo } => {
            let username = resolve_username(client, cached_username).await?;
            if *user != Uri::user(&username) {
                return Err(ApiError::InvalidInput("only the own profile can be changed".into()).into());
            }
            // A lost file is found out before anything is changed.
            let picture = match photo {
                Some(Some(cover)) => Some(Some(chosen_picture(covers, cover.handle).await?)),
                Some(None) => Some(None),
                None => None,
            };
            if let Some(name) = name {
                client.set_profile_name(&username, name.trim()).await?;
            }
            if let Some(picture) = picture {
                client.set_profile_picture(&username, picture).await?;
            }
            Ok(None)
        }
        Change::ProfilePrivacy { follows, playlists } => {
            let username = resolve_username(client, cached_username).await?;
            client.set_profile_privacy(&username, *follows, *playlists).await?;
            Ok(None)
        }
        Change::Account(setting, to) => {
            client.set_account_setting(*setting, *to).await?;
            Ok(None)
        }
        Change::ListShuffle { list, to } => {
            client.set_list_shuffle(list, *to != Shuffle::Off, *to == Shuffle::Smart).await?;
            Ok(None)
        }
        Change::HideActivity { user, to } => {
            client.set_activity_hidden(user, *to).await?;
            Ok(None)
        }
        Change::RateShow { uri, stars } => {
            client.rate_show(uri, *stars).await?;
            Ok(None)
        }
        Change::Block { user, to } => {
            let username = resolve_username(client, cached_username).await?;
            client.set_user_blocked(&username, user, *to).await?;
            Ok(None)
        }
        Change::Hide { uri, context, to } => {
            let username = resolve_username(client, cached_username).await?;
            client.set_hidden(&username, uri, context.as_ref(), *to).await?;
            // An artist that is never played is not followed either.
            if *to && context.is_none() && uri.kind() == UriKind::Artist {
                client.remove_from_library(std::slice::from_ref(uri)).await?;
            }
            Ok(None)
        }
        Change::Exclude { uri, to } => {
            let username = resolve_username(client, cached_username).await?;
            client.set_excluded_from_taste(&username, uri, *to).await?;
            Ok(None)
        }
        Change::Played { episode, to } => {
            let username = resolve_username(client, cached_username).await?;
            client.set_finished(&username, episode, *to).await?;
            Ok(None)
        }
        Change::Cover { playlist, handle: Some(handle) } => {
            client.set_playlist_cover(playlist, chosen_picture(covers, *handle).await?).await?;
            Ok(None)
        }
        Change::Cover { playlist, handle: None } => {
            client.remove_playlist_cover(playlist).await?;
            Ok(None)
        }
        Change::Concerts(change) => {
            crate::concerts::apply(client, change).await?;
            Ok(None)
        }
        // The host sends the timer to the player.
        Change::Timer(_) => Err(ChangeError::Unsupported("sleep_timer")),
        Change::RememberSearch(uri) => {
            client.save_recent_searches(std::slice::from_ref(uri)).await?;
            Ok(None)
        }
        Change::ForgetSearches(Some(uri)) => {
            client.remove_recent_searches(std::slice::from_ref(uri)).await?;
            Ok(None)
        }
        Change::ForgetSearches(None) => {
            client.clear_recent_searches(Query::RecentSearches.page() as u64).await?;
            Ok(None)
        }
    }
}

/// The bytes of the file the person chose. It is read away from the threads that wait for the network.
async fn chosen_picture(covers: Option<&CoverSource>, handle: u64) -> Result<Vec<u8>, ChangeError> {
    let source = covers.cloned().ok_or(ChangeError::NoCover)?;
    tokio::task::spawn_blocking(move || source(handle)).await.ok().flatten().ok_or(ChangeError::NoCover)
}

async fn apply_save(
    client: &SpotifyClient,
    uris: &[Uri],
    save: bool,
    cached_username: &RwLock<Option<Arc<str>>>,
    memory: Option<&Memory>,
) -> Result<(), ApiError> {
    if uris.is_empty() {
        return Ok(());
    }
    let mut users = Vec::new();
    let mut library = Vec::new();
    let mut local = Vec::new();
    for uri in uris {
        match uri.kind() {
            UriKind::User => users.push(uri.clone()),
            UriKind::Local => local.push(uri.clone()),
            _ => library.push(uri.clone()),
        }
    }

    for chunk in library.chunks(WRITE_BATCH) {
        if save {
            client.add_to_library(chunk).await?;
        } else {
            client.remove_from_library(chunk).await?;
        }
    }
    if !local.is_empty() {
        let me = resolve_username(client, cached_username).await?;
        if let (false, Some(memory)) = (save, memory) {
            local = memory.liked.local.spelled(&local).await;
        }
        for chunk in local.chunks(WRITE_BATCH) {
            client.set_in_collection(&me, chunk, save).await?;
        }
    }
    for chunk in users.chunks(WRITE_BATCH) {
        let names: Vec<&str> = chunk.iter().map(Uri::as_str).collect();
        if save {
            client.follow_users(&names).await?;
        } else {
            client.unfollow_users(&names).await?;
        }
    }
    Ok(())
}

async fn add_playlist_items(
    client: &SpotifyClient,
    playlist: &Uri,
    items: &[Uri],
    at: &PlaylistPosition,
) -> Result<(), ApiError> {
    if items.is_empty() {
        return Ok(());
    }
    // Inserting at the top or right after an anchor reverses chunk order unless sent back-to-front.
    let reverse = matches!(at, PlaylistPosition::Top | PlaylistPosition::AfterUid(_));
    if reverse {
        for chunk in items.chunks(WRITE_BATCH).rev() {
            client.add_to_playlist(playlist, chunk, at.clone()).await?;
        }
    } else {
        for chunk in items.chunks(WRITE_BATCH) {
            client.add_to_playlist(playlist, chunk, at.clone()).await?;
        }
    }
    Ok(())
}

/// The username of the account, asked for once.
pub(crate) async fn resolve_username(
    client: &SpotifyClient,
    cached_username: &RwLock<Option<Arc<str>>>,
) -> Result<Arc<str>, ApiError> {
    if let Some(name) = cached_username.read().unwrap_or_else(|e| e.into_inner()).clone() {
        if !name.is_empty() {
            return Ok(name);
        }
    }
    let account = client.account_profile().await?;
    if account.username.is_empty() {
        return Err(ApiError::Decode("account profile missing username".into()));
    }
    *cached_username.write().unwrap_or_else(|e| e.into_inner()) = Some(account.username.clone());
    Ok(account.username)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_api::{Transport, TransportRequest, TransportResponse};
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct Scripted {
        replies: Mutex<VecDeque<TransportResponse>>,
        seen: Mutex<Vec<TransportRequest>>,
    }

    impl Scripted {
        fn new(replies: Vec<TransportResponse>) -> Arc<Self> {
            Arc::new(Self { replies: Mutex::new(replies.into()), seen: Mutex::new(Vec::new()) })
        }
    }

    #[async_trait::async_trait]
    impl Transport for Scripted {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            self.seen.lock().unwrap().push(request);
            let reply = self.replies.lock().unwrap().pop_front().unwrap_or(TransportResponse {
                status: 500,
                headers: vec![],
                body: vec![],
                content_type: None,
            });
            Ok(reply)
        }
    }

    fn json_reply(status: u16, body: &str) -> TransportResponse {
        TransportResponse {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
            content_type: Some("application/json".into()),
        }
    }

    #[tokio::test]
    async fn create_mixed_playlist_counts_as_mixed_only_after_server_accepts() {
        let transport = Scripted::new(vec![
            json_reply(200, r#"{"uri":"spotify:playlist:new1","revision":"rev-new1"}"#),
            json_reply(200, "{}"), // add to rootlist
            json_reply(500, "{}"), // mix-state refused
        ]);
        let client = SpotifyClient::new(transport);
        let user = RwLock::new(Some(Arc::from("alice")));
        let memory = Memory::default();
        let op = Change::CreateMixedPlaylist { name: "Mix #1".into(), folder: None };

        let uri = apply_with_memory(&client, &op, &user, None, Some(&memory)).await.unwrap().unwrap();
        assert_eq!(uri, Uri::playlist("new1"));
        assert!(!client.mixing_just_changed(&uri), "refused mix-state must not mark playlist as mixed");
    }

    #[tokio::test]
    async fn duplicate_mixed_playlist_retry_reuses_copy_without_second_duplicate_post() {
        let transport = Scripted::new(vec![
            // First attempt: /duplicate succeeds (no revision), add_to_rootlist ok, revision fetched, mix-state FAILS.
            json_reply(200, r#"{"playlist_uri":"spotify:playlist:dup999"}"#),
            json_reply(200, "{}"),
            json_reply(200, r#"{"revision":"rev-999"}"#),
            json_reply(500, "{}"),
            // Retry attempt: neither /duplicate nor the rootlist again. The copy may have another revision by now.
            json_reply(200, r#"{"revision":"rev-1000"}"#),
            json_reply(200, "{}"),
        ]);
        let client = SpotifyClient::new(transport.clone());
        let user = RwLock::new(Some(Arc::from("alice")));
        let memory = Memory::default();
        let op = Change::DuplicateMixedPlaylist { playlist: Uri::playlist("src"), item_uid: None, recipe: None };

        let first = apply_with_memory(&client, &op, &user, None, Some(&memory)).await;
        assert!(first.is_err());
        assert!(!client.mixing_just_changed(&Uri::playlist("dup999")));

        let retry = apply_with_memory(&client, &op, &user, None, Some(&memory)).await.unwrap();
        assert_eq!(retry, Some(Uri::playlist("dup999")));
        assert!(client.mixing_just_changed(&Uri::playlist("dup999")));

        let seen = transport.seen.lock().unwrap();
        assert_eq!(seen.iter().filter(|r| r.url.contains("/mix-list-lens/api/v0/duplicate")).count(), 1);
        assert_eq!(seen.len(), 6);
        assert!(seen[5].url.ends_with("/playlist/v2/playlist/dup999/signals"));
        let sent = String::from_utf8_lossy(seen[5].body.as_deref().unwrap()).into_owned();
        assert!(sent.contains("rev-1000"), "{sent}");
    }

    /// The unfinished copy answers a second press, not a wish the user has later.
    #[tokio::test]
    async fn an_unfinished_copy_is_not_taken_for_a_later_request() {
        let refused = |copy: &str| {
            [
                json_reply(200, &format!(r#"{{"playlist_uri":"spotify:playlist:{copy}","revision":"r"}}"#)),
                json_reply(200, "{}"),
                json_reply(500, "{}"),
            ]
        };
        let transport = Scripted::new(["first", "second", "third", "fourth"].into_iter().flat_map(refused).collect());
        let client = SpotifyClient::new(transport.clone());
        let (user, memory) = (RwLock::new(Some(Arc::from("alice"))), Memory::default());
        let source = Uri::playlist("src");
        let op = Change::DuplicateMixedPlaylist { playlist: source.clone(), item_uid: None, recipe: None };
        let run = |change: Change| {
            let (client, user, memory) = (&client, &user, &memory);
            async move { apply_with_memory(client, &change, user, None, Some(memory)).await }
        };
        let copies = || {
            let seen = transport.seen.lock().unwrap();
            seen.iter().filter(|r| r.url.contains("/duplicate")).count()
        };
        assert!(run(op.clone()).await.is_err());
        assert_eq!(copies(), 1);
        // The copy is deleted.
        memory.forget_duplicates(&Change::DeletePlaylist(Uri::playlist("first")));
        assert!(run(op.clone()).await.is_err());
        assert_eq!(copies(), 2);
        // The list has changed since.
        run(Change::RemoveFromPlaylist { playlist: source.clone(), uids: [].into() }).await.unwrap();
        assert!(run(op.clone()).await.is_err());
        assert_eq!(copies(), 3);
        // Some time has passed.
        memory.pending_duplicates.write().unwrap()[0].1.made -= crate::fetch::RETRY_LASTS;
        assert!(run(op).await.is_err());
        assert_eq!(copies(), 4);
    }

    /// Songs of a PC go to the collection, the others the way they always did. Nothing asks the web part about them.
    #[tokio::test]
    async fn a_mixed_selection_is_saved_each_song_in_its_own_way() {
        let done = json_reply(200, r#"{"data":{"addToLibrary":{"__typename":"EmptyResponse"}}}"#);
        let transport = Scripted::new(vec![done, json_reply(200, ""), json_reply(200, "")]);
        let client = SpotifyClient::new(transport.clone());
        let (user, memory) = (RwLock::new(Some(Arc::from("alice"))), Memory::default());
        let local = gravify_model::local::address("Fern", "", "It's Late", 61);
        let run = |uris: &[Uri], to| {
            let (change, client, user, memory) = (Change::Save { uris: uris.into(), to }, &client, &user, &memory);
            async move {
                let result = apply_with_memory(client, &change, user, None, Some(memory)).await;
                follow_up(client, &change, &result, user, memory).await;
                result
            }
        };
        run(&[local.clone(), Uri::track("a")], true).await.unwrap();
        // As another program has written it. What is taken away is what stands in the collection.
        run(&[Uri::parse("spotify:local:Fern::It's+Late:61").unwrap()], false).await.unwrap();
        let seen = transport.seen.lock().unwrap();
        let text = |i: usize| String::from_utf8_lossy(seen[i].body.as_deref().unwrap_or_default()).into_owned();
        assert_eq!(seen.len(), 3);
        let sent = seen[0].variables.as_ref().unwrap().to_string();
        assert!(sent.contains("spotify:track:a") && !sent.contains("local"), "{sent}");
        for i in [1, 2] {
            assert!(seen[i].url.ends_with("/collection/v2/write"), "{}", seen[i].url);
            assert!(text(i).contains(local.as_str()) && !text(i).contains("track"), "{}", text(i));
        }
    }

    /// The server refuses it: the change fails and nothing is remembered.
    #[tokio::test]
    async fn a_refused_local_song_is_reported() {
        let transport = Scripted::new(vec![json_reply(403, "")]);
        let client = SpotifyClient::new(transport.clone());
        let (user, memory) = (RwLock::new(Some(Arc::from("alice"))), Memory::default());
        let uris = [gravify_model::local::address("Fern", "", "Late", 61)];
        let change = Change::Save { uris: uris.clone().into(), to: true };
        let result = apply_with_memory(&client, &change, &user, None, Some(&memory)).await;
        assert!(result.is_err());
        follow_up(&client, &change, &result, &user, &memory).await;
        assert_eq!(transport.seen.lock().unwrap().len(), 1, "it is not tried again");
        assert_eq!(memory.liked.local.edited(), Default::default());
    }
}
