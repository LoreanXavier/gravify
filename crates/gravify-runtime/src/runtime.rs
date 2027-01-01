//! Owns the background Tokio runtime (2 worker threads), per-host throttling and 429 pause,
//! request cancellation, online detection via failed requests and Windows network notifications,
//! and delivery of [`Event`] and [`PictureAnswer`] values with a wake callback.

use crate::fetch::{self, failure_from_api, failure_of_question, local_time_zone};
use crate::gate::{host_key, parse_retry_after, HostGate};
use crate::local::LocalFiles;
use crate::local_watch::LocalWatch;
use crate::pictures::{PictureConfig, PicturePriority, PictureService, DEFAULT_CACHE_LIMIT_BYTES};
use crate::session::{SessionController, SignInUpdate, Stored};
use crate::settings::{
    chosen_cache_dir, default_settings_path, ProxyPassword, Settings, SettingsStore, DEFAULT_SAVE_DEBOUNCE,
};
use crate::startup_cache::StartupCache;
use crate::{change, feeds};
use async_trait::async_trait;
use gravify_api::session::{SessionConfig, SessionManager, StoredSession};
use gravify_api::transport::{AuthMode, LiveConfig, LiveTransport, Transport, TransportRequest, TransportResponse};
use gravify_api::{ApiError, EndpointConfig, SpotifyClient, DEFAULT_API_PARTNER_BASE, DEFAULT_SPCLIENT_BASE};
use gravify_model::{HomePage, LibraryPage, ListShuffle, ReleaseKind, Uri};
use gravify_state::{
    Answer, Change, Effect, Event, Failure, LibraryView, PictureAnswer, PictureRequest, Query, SavedPanels,
    SettingsTask, Shuffle,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;
use thiserror::Error;
use tokio::runtime::{Builder as TokioBuilder, Runtime as TokioRuntime};
use tokio::sync::{mpsc, Notify};
use tokio::task::{AbortHandle, Id, JoinError, JoinHandle, JoinSet};

pub const DEFAULT_MAX_PARALLEL_PER_HOST: usize = 6;
pub const DEFAULT_OFFLINE_PROBE_DELAY: Duration = Duration::from_secs(3);
pub const DEFAULT_OFFLINE_PROBE_MAX_DELAY: Duration = Duration::from_secs(60);
const WORKER_THREADS: usize = 2;
/// How long the last writes may take when the program closes.
const LAST_WRITES: Duration = Duration::from_secs(3);

/// The times between two questions of the official client.
const UPDATES_EVERY: Duration = Duration::from_secs(3 * 60 * 60);
const NEWS_EVERY: Duration = Duration::from_secs(4 * 60 * 60);

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("failed to start background runtime: {0}")]
    Tokio(#[from] std::io::Error),
    #[error("API error during startup: {0}")]
    Api(#[from] ApiError),
}

/// How the runtime talks to Spotify and manages sessions.
pub enum RuntimeBackend {
    /// Production live HTTP transport backed by `gravify-api`'s [`SessionManager`].
    Live { session: Box<SessionConfig>, live: Box<LiveConfig> },
    /// Injected transport (e.g. `ReplayTransport` or local test transport).
    Custom { transport: Arc<dyn Transport>, session: Option<SessionManager>, initial_signed_in: bool },
}

/// Gives the encoded file behind the handle of a chosen cover. May read from the disk.
pub type CoverSource = Arc<dyn Fn(u64) -> Option<Vec<u8>> + Send + Sync>;

pub struct RuntimeConfig {
    pub backend: RuntimeBackend,
    pub endpoints: EndpointConfig,
    pub settings_path: PathBuf,
    pub settings_debounce: Duration,
    /// What the system speaks, for a new installation. Without it that is English.
    pub language: Option<gravify_state::settings::Language>,
    /// Where translated lyrics, their settings and the languages for them are.
    pub translation_dir: PathBuf,
    /// Where the tempo, the key and the loudness of songs on this PC are kept. `None` finds them anew each time.
    pub heard_dir: Option<PathBuf>,
    pub pictures: PictureConfig,
    /// Without it a chosen cover cannot be uploaded, only removed.
    pub covers: Option<CoverSource>,
    pub max_parallel_per_host: usize,
    pub default_retry_after: Duration,
    pub offline_probe_delay: Duration,
    pub offline_probe_max_delay: Duration,
    pub time_zone: Option<String>,
    pub watch_network: bool,
}

/// Beside the sign-in, which is on this computer and not in a cache that a cleaner may empty.
pub fn default_translation_dir() -> PathBuf {
    gravify_api::default_data_dir().join("translation")
}

pub fn default_heard_dir() -> PathBuf {
    gravify_api::default_data_dir().join("heard")
}

impl RuntimeConfig {
    pub fn live(session: SessionConfig) -> Self {
        Self {
            backend: RuntimeBackend::Live { session: Box::new(session), live: Box::new(LiveConfig::default()) },
            endpoints: EndpointConfig::default(),
            settings_path: default_settings_path(),
            settings_debounce: DEFAULT_SAVE_DEBOUNCE,
            language: None,
            translation_dir: default_translation_dir(),
            heard_dir: Some(default_heard_dir()),
            pictures: PictureConfig::default(),
            covers: None,
            max_parallel_per_host: DEFAULT_MAX_PARALLEL_PER_HOST,
            default_retry_after: Duration::from_secs(1),
            offline_probe_delay: DEFAULT_OFFLINE_PROBE_DELAY,
            offline_probe_max_delay: DEFAULT_OFFLINE_PROBE_MAX_DELAY,
            time_zone: None,
            watch_network: true,
        }
    }

    pub fn custom(transport: Arc<dyn Transport>, initial_signed_in: bool) -> Self {
        Self {
            backend: RuntimeBackend::Custom { transport, session: None, initial_signed_in },
            endpoints: EndpointConfig::default(),
            settings_path: default_settings_path(),
            settings_debounce: DEFAULT_SAVE_DEBOUNCE,
            language: None,
            translation_dir: default_translation_dir(),
            heard_dir: None,
            pictures: PictureConfig::default(),
            covers: None,
            max_parallel_per_host: DEFAULT_MAX_PARALLEL_PER_HOST,
            default_retry_after: Duration::from_secs(1),
            offline_probe_delay: DEFAULT_OFFLINE_PROBE_DELAY,
            offline_probe_max_delay: DEFAULT_OFFLINE_PROBE_MAX_DELAY,
            time_zone: None,
            watch_network: false,
        }
    }
}

/// Notifications pushed from another device (entry point for the future dealer socket).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteChange {
    LibraryChanged,
    PlaylistChanged(Uri),
}

/// Lightweight handle that a future dealer socket can hold to deliver cross-device updates.
#[derive(Clone)]
pub struct RemoteChangeSink {
    tx: std_mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl RemoteChangeSink {
    pub fn notify(&self, change: RemoteChange) {
        let event = match change {
            RemoteChange::LibraryChanged => Event::LibraryChanged,
            RemoteChange::PlaylistChanged(uri) => Event::PlaylistChanged(uri),
        };
        if self.tx.send(event).is_ok() {
            (self.wake)();
        }
    }
}

struct OnlineTracker {
    online: AtomicBool,
    offline_notify: Notify,
    tx: std_mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    pictures: OnceLock<PictureService>,
}

impl OnlineTracker {
    fn new(initial: bool, tx: std_mpsc::Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self { online: AtomicBool::new(initial), offline_notify: Notify::new(), tx, wake, pictures: OnceLock::new() }
    }

    fn is_online(&self) -> bool {
        self.online.load(Ordering::Acquire)
    }

    fn set_online(&self, value: bool) {
        let prev = self.online.swap(value, Ordering::AcqRel);
        if prev != value {
            if !value {
                self.offline_notify.notify_one();
            } else if let Some(pictures) = self.pictures.get() {
                pictures.back_online();
            }
            if self.tx.send(Event::Online(value)).is_ok() {
                (self.wake)();
            }
        }
    }
}

fn is_spotify_host(host: &str, configured: &[String]) -> bool {
    if configured.iter().any(|h| h == host) {
        return true;
    }
    let name = host.split(':').next().unwrap_or(host);
    name == "spotify.com" || name.ends_with(".spotify.com")
}

tokio::task_local! {
    /// Set while a question is asked that has failed before.
    static ONCE: ();
}

/// Transport decorator enforcing per-host concurrency, 429 host pause + probe, no 403 retries,
/// and online/offline tracking from Spotify host outcomes.
struct GuardedTransport {
    inner: Arc<dyn Transport>,
    gate: HostGate,
    default_retry_after: Duration,
    online: Arc<OnlineTracker>,
    spotify_hosts: Vec<String>,
}

#[async_trait]
impl Transport for GuardedTransport {
    async fn send(&self, mut request: TransportRequest) -> Result<TransportResponse, ApiError> {
        request.once |= ONCE.try_with(|()| ()).is_ok();
        let host = host_key(&request.url);
        let spotify = is_spotify_host(&host, &self.spotify_hosts);
        let mut permit = self.gate.acquire(&host).await;
        let lost = Arc::new(Notify::new());
        request.lost = Some(lost.clone());
        let mut answer = self.inner.send(request);
        let result = tokio::select! {
            biased;
            result = &mut answer => result,
            () = lost.notified() => {
                permit.give_back();
                answer.await
            }
        };

        match result {
            Ok(resp) if resp.status == 429 => {
                let retry_after = resp
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
                    .and_then(|(_, v)| parse_retry_after(v));
                permit.on_rate_limited(retry_after.unwrap_or(self.default_retry_after));
                if spotify {
                    self.online.set_online(true);
                }
                Err(ApiError::RateLimited { retry_after })
            }
            Ok(resp) => {
                // 403 and all other statuses finish immediately without retrying.
                permit.on_complete();
                if spotify {
                    self.online.set_online(true);
                }
                Ok(resp)
            }
            Err(ApiError::RateLimited { retry_after }) => {
                permit.on_rate_limited(retry_after.unwrap_or(self.default_retry_after));
                if spotify {
                    self.online.set_online(true);
                }
                Err(ApiError::RateLimited { retry_after })
            }
            Err(ApiError::Offline(msg)) => {
                permit.on_complete();
                if spotify {
                    self.online.set_online(false);
                }
                Err(ApiError::Offline(msg))
            }
            Err(ApiError::Network(msg)) => {
                permit.on_complete();
                Err(ApiError::Network(msg))
            }
            Err(err) => {
                permit.on_complete();
                if spotify
                    && matches!(
                        err,
                        ApiError::Forbidden { .. }
                            | ApiError::Unauthorized
                            | ApiError::HttpStatus { .. }
                            | ApiError::GraphQl { .. }
                    )
                {
                    self.online.set_online(true);
                }
                Err(err)
            }
        }
    }

    fn language_code(&self) -> Option<String> {
        self.inner.language_code()
    }
}

async fn probe_online_recovery(
    online: Arc<OnlineTracker>,
    transport: Arc<dyn Transport>,
    probe_url: String,
    initial_delay: Duration,
    max_delay: Duration,
    watch_network: bool,
) {
    let initial = initial_delay.max(Duration::from_millis(10));
    let max_wait = max_delay.max(initial);
    let mut delay = initial;
    // When the probe last found the connection.
    let mut found: Option<tokio::time::Instant> = None;
    loop {
        while online.is_online() {
            let notified = online.offline_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !online.is_online() {
                break;
            }
            notified.await;
        }
        // One address may answer and another not. Then the app would ask for everything again every few seconds.
        if found.is_none_or(|at| at.elapsed() > max_wait * 2) {
            delay = initial;
        }
        while !online.is_online() {
            tokio::time::sleep(delay).await;
            if online.is_online() {
                break;
            }
            if watch_network && !current_network_online() {
                delay = delay.saturating_mul(2).min(max_wait);
                continue;
            }
            let req = TransportRequest::get(probe_url.clone())
                .with_auth(AuthMode::None)
                .with_client_token(false)
                .with_coalesce(false);
            match transport.send(req).await {
                Ok(_)
                | Err(ApiError::HttpStatus { .. })
                | Err(ApiError::Forbidden { .. })
                | Err(ApiError::Unauthorized)
                | Err(ApiError::RateLimited { .. })
                | Err(ApiError::GraphQl { .. }) => {
                    found = Some(tokio::time::Instant::now());
                    delay = delay.saturating_mul(2).min(max_wait);
                    online.set_online(true);
                    break;
                }
                Err(_) => {
                    delay = delay.saturating_mul(2).min(max_wait);
                }
            }
        }
    }
}

struct RuntimeShared {
    client: SpotifyClient,
    session: Option<SessionController>,
    time_zone: Arc<str>,
    cached_username: RwLock<Option<Arc<str>>>,
    memory: fetch::Memory,
    startup_cache: StartupCache,
    covers: Option<CoverSource>,
    event_tx: std_mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl RuntimeShared {
    fn emit(&self, event: Event) {
        if self.event_tx.send(event).is_ok() {
            (self.wake)();
        }
    }
}

impl RuntimeShared {
    fn username(&self) -> Option<Arc<str>> {
        self.cached_username.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Shows Home and the library as they were last time, until the server has answered. Reads from the disk.
fn show_last_time(shared: &RuntimeShared, username: &str) {
    shared.startup_cache.sign_in(username, |known| {
        if let Some(home) = known.home {
            shared.emit(Event::Seed(Query::Home(None), Answer::Home(home)));
        }
        if let Some((view, page)) = known.library {
            shared.emit(Event::Seed(Query::Library(view, 0), Answer::Library(page)));
        }
        if let Some(all) = known.shuffles {
            shared.emit(Event::Seed(Query::ListShuffles, Answer::ListShuffles(all)));
        }
    });
}

/// Pages for the first picture of the next start that have not been given to the disk.
#[derive(Default)]
struct Unsaved {
    home: Option<HomePage>,
    library: Option<(LibraryView, LibraryPage)>,
    kinds: HashMap<Uri, ReleaseKind>,
    /// All that the account has, and what was chosen here since.
    shuffles: Option<Vec<ListShuffle>>,
    chosen: Vec<ListShuffle>,
}

enum Command {
    Jam(u64, gravify_model::jam::Request),
    Radio(gravify_model::Uri),
    InviteCollaborators(gravify_model::Uri),
    Fetch(Query),
    Change(Change),
    Forget(Query),
    Updates(Option<Arc<str>>),
    ReadUpdates(Arc<str>),
    Seen(Arc<[Arc<str>]>),
    Watch,
    Device(Option<String>, Box<dyn FnMut(SignInUpdate) + Send>),
    CancelLogin,
    SignIn(StoredSession),
    SignOut,
    ClearFirstPicture,
    Stop,
}

enum Write {
    Change(Change),
    Jam(u64, gravify_model::jam::Request),
}

struct Pending {
    event: Event,
    waiters: usize,
}

// One owner serializes session changes and delivery. Only the actual I/O runs concurrently.
struct Dispatcher {
    shared: Arc<RuntimeShared>,
    signed_in: bool,
    tasks: JoinSet<Event>,
    pending: HashMap<Id, Pending>,
    /// With the sign-in under which it began.
    queries: HashMap<Query, (AbortHandle, u64)>,
    /// Writes go out one after another. Two of them for the same thing could otherwise arrive in the wrong order.
    writes: VecDeque<Write>,
    writing: Option<Id>,
    /// The sign-in of `writing`.
    write_began: u64,
    login: JoinSet<Result<StoredSession, ApiError>>,
    /// `login` waits for the user to open the keyring. The interface has not been told yet whether anybody is signed in.
    unlocking: bool,
    /// What the bell and the account menu ask for. Nothing waits for it, and it ends with the account.
    aside: JoinSet<()>,
    watch: Option<AbortHandle>,
    /// Which sign-in this is, see [`SessionManager::sign_in_number`].
    sign_in: u64,
    /// Whose session this is, once the server has said so.
    account: Option<Arc<str>>,
    /// Another program has changed the session, and the name that is known is from before.
    swapped: bool,
    unsaved: Unsaved,
    /// What was chosen while all choices are asked for. The answer may be from before that.
    chosen_since: Vec<ListShuffle>,
    /// The last thing that was asked of the file for the first picture.
    disk: Option<JoinHandle<()>>,
}

/// Asks until there is something unread. Then the dot is there, and only reading takes it away.
async fn watch_updates(shared: Arc<RuntimeShared>, mut wait: Duration) {
    loop {
        tokio::time::sleep(wait).await;
        let unread = matches!(shared.client.has_unread_notifications().await, Ok(true));
        // The menu waits for the first answer before it asks for anything, so even an error counts as one.
        if unread || wait.is_zero() {
            shared.emit(Event::UpdatesUnread(unread));
        }
        if unread {
            return;
        }
        wait = UPDATES_EVERY;
    }
}

async fn watch_news(shared: Arc<RuntimeShared>) {
    let mut before = false;
    loop {
        tokio::time::sleep(NEWS_EVERY).await;
        let Ok(now) = shared.client.has_news().await else { continue };
        if now && !before {
            shared.emit(Event::NewReleases);
        }
        before = now;
    }
}

impl Dispatcher {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Command>) {
        loop {
            tokio::select! {
                Some(result) = self.tasks.join_next_with_id(), if !self.tasks.is_empty() => {
                    self.finished(result).await;
                }
                Some(result) = self.login.join_next(), if !self.login.is_empty() => {
                    let unlocking = std::mem::take(&mut self.unlocking);
                    if let Ok(Ok(session)) = result {
                        self.signed_in(session.username).await;
                    } else if unlocking {
                        self.shared.emit(Event::SignedOut);
                    }
                }
                Some(_) = self.aside.join_next(), if !self.aside.is_empty() => {}
                command = rx.recv() => match command {
                    Some(Command::Fetch(q)) => self.fetch(q),
                    Some(Command::Change(c)) => self.change(c),
                    Some(Command::Jam(id,request)) => self.jam(id,request),
                    Some(Command::Radio(uri)) => self.radio(uri),
                    Some(Command::InviteCollaborators(playlist)) => self.invite_collaborators(playlist),
                    Some(Command::Forget(q)) => {
                        if let Some((task, _)) = self.queries.remove(&q) {
                            task.abort();
                            if let Some(p) = self.pending.remove(&task.id()) {
                                self.reply(p.event, p.waiters);
                            }
                        }
                    }
                    Some(Command::Updates(cursor)) => self.updates(cursor),
                    Some(Command::ReadUpdates(latest)) => self.read_updates(latest),
                    Some(Command::Seen(ids)) => {
                        if self.signed_in {
                            let shared = self.shared.clone();
                            self.aside.spawn(async move { drop(shared.client.mark_news_seen(&ids).await) });
                        }
                    }
                    Some(Command::Watch) => {
                        if self.signed_in {
                            self.aside.shutdown().await;
                            self.watch = Some(self.aside.spawn(watch_updates(self.shared.clone(), Duration::ZERO)));
                            self.aside.spawn(watch_news(self.shared.clone()));
                        }
                    }
                    Some(Command::Device(scopes, update)) => {
                        self.login.shutdown().await;
                        if let Some(ctrl) = self.shared.session.clone() {
                            self.login.spawn(async move { ctrl.run_device_sign_in(scopes.as_deref(), update).await });
                        }
                    }
                    Some(Command::CancelLogin) => self.login.shutdown().await,
                    Some(Command::SignIn(session)) => {
                        self.login.shutdown().await;
                        let username = session.username.clone();
                        if let Some(ctrl) = &self.shared.session {
                            if ctrl.sign_in_with_session(session).await.is_err() {
                                continue;
                            }
                        }
                        self.signed_in(username).await;
                    }
                    Some(Command::SignOut) => self.signed_out(true).await,
                    Some(Command::ClearFirstPicture) => {
                        self.unsaved = Default::default();
                        let shared = self.shared.clone();
                        self.on_disk(move || shared.startup_cache.clear());
                    }
                    Some(Command::Stop) | None => break,
                }
            }
        }
        self.login.shutdown().await;
        self.last_writes().await;
        self.cancel_pending(Failure::Other).await;
        if let Some(disk) = self.disk.take() {
            let _ = tokio::time::timeout(LAST_WRITES, disk).await;
        }
    }

    async fn finished(&mut self, result: Result<(Id, Event), JoinError>) {
        let (id, answer) = match result {
            Ok((id, event)) => (id, Some(event)),
            Err(err) => (err.id(), None),
        };
        let Some(pending) = self.pending.remove(&id) else { return };
        let mut began = None;
        match &pending.event {
            Event::Answer(q, _) => began = self.queries.remove(q).map(|(_, sign_in)| sign_in),
            _ if self.writing == Some(id) => (self.writing, began) = (None, Some(self.write_began)),
            _ => {}
        }
        let event = answer.unwrap_or(pending.event);
        let expired = matches!(
            event,
            Event::Answer(_, Err(Failure::SignedOut))
                | Event::Changed(_, Err(Failure::SignedOut))
                | Event::Jam(_, Err(Failure::SignedOut))
        );
        let sign_in = self.sign_in_number();
        let unclear = self.sign_in != sign_in || began.is_some_and(|began| began != sign_in);
        if self.sign_in != sign_in {
            // Another program has changed the session. Until the server says so again, it may be somebody else's.
            (self.sign_in, self.account, self.unsaved) = (sign_in, None, Unsaved::default());
            self.chosen_since.clear();
            self.swapped = true;
        }
        match &event {
            Event::Answer(_, Ok(Answer::Account(account))) => {
                let known = self.shared.username();
                if began != Some(sign_in) {
                    // Asked for before that change. The same name says nothing then, and another one only that what is
                    // on screen is wrong: by now it may be the session of a third account.
                    if known.is_some_and(|n| n != account.username) {
                        self.start_over().await;
                        self.fetch(Query::Account);
                        // Nobody waits for this answer any more, and it is not about who is there now.
                        return self.write_next();
                    }
                } else if !account.username.is_empty() {
                    self.belongs_to(account.username.clone()).await
                } else if self.swapped && known.is_some() {
                    self.start_over().await;
                }
            }
            _ if began != Some(sign_in) => {}
            // For the first picture of the next start.
            Event::Answer(Query::Home(None), Ok(Answer::Home(page))) if page.is_mostly_there() => {
                self.unsaved.home = Some(page.clone())
            }
            Event::Answer(Query::Library(view, 0), Ok(Answer::Library(page)))
                if view.filters.is_empty() && view.text.is_empty() && view.folder.is_none() =>
            {
                self.unsaved.library = Some((view.clone(), page.clone()))
            }
            Event::Answer(_, Ok(Answer::ReleaseKinds(kinds))) => {
                self.unsaved.kinds.extend(kinds.iter().map(|(uri, kind)| (uri.clone(), *kind)))
            }
            Event::Answer(Query::ListShuffles, answer) => {
                let newer = std::mem::take(&mut self.chosen_since);
                if let Ok(Answer::ListShuffles(all)) = answer {
                    (self.unsaved.shuffles, self.unsaved.chosen) = (Some(all.clone()), newer);
                }
            }
            Event::Changed(Change::ListShuffle { list, to }, Ok(_)) => {
                let (on, smart) = (Some(*to != Shuffle::Off), Some(*to == Shuffle::Smart));
                let one = ListShuffle { list: list.clone(), on, smart };
                if self.queries.contains_key(&Query::ListShuffles) {
                    self.chosen_since.push(one.clone());
                }
                self.unsaved.chosen.push(one);
            }
            _ => {}
        }
        self.save_pages();
        self.reply(event, pending.waiters);
        if expired {
            self.signed_out(false).await;
        }
        if unclear && self.account.is_none() && self.signed_in {
            self.fetch(Query::Account);
        }
        self.write_next();
    }

    /// The server said whose session this is. Until then a name is only what the file of the session says, and pages wait.
    async fn belongs_to(&mut self, name: Arc<str>) {
        if self.shared.username().is_some_and(|known| known != name) {
            let sign_in = self.sign_in;
            self.start_over().await;
            if self.sign_in != sign_in {
                // Changed once more in the meantime.
                return self.fetch(Query::Account);
            }
        }
        self.swapped = false;
        *self.shared.cached_username.write().unwrap_or_else(|e| e.into_inner()) = Some(name.clone());
        if self.account.as_ref() == Some(&name) {
            return;
        }
        self.account = Some(name.clone());
        if let Some(ctrl) = &self.shared.session {
            ctrl.name_account(self.sign_in, name.clone());
        }
        let shared = self.shared.clone();
        self.on_disk(move || show_last_time(&shared, &name));
    }

    /// What is on screen, on the disk or on its way may be somebody else's.
    async fn start_over(&mut self) {
        self.signed_out(false).await;
        self.signed_in(None).await;
    }

    fn sign_in_number(&self) -> u64 {
        self.shared.session.as_ref().map_or(0, |ctrl| ctrl.manager().sign_in_number())
    }

    fn save_pages(&mut self) {
        let Some(user) = self.account.clone() else { return };
        let Unsaved { home, library, kinds, shuffles, chosen } = std::mem::take(&mut self.unsaved);
        let same_shuffles = shuffles.is_none() && chosen.is_empty();
        if home.is_none() && library.is_none() && kinds.is_empty() && same_shuffles {
            return;
        }
        let shared = self.shared.clone();
        self.on_disk(move || {
            let cache = &shared.startup_cache;
            if let Some(page) = home {
                cache.save_home(&user, page);
            }
            if let Some((view, page)) = library {
                cache.save_library(&user, &view, page);
            }
            if !kinds.is_empty() {
                cache.save_kinds(&user, &kinds);
            }
            if !same_shuffles {
                cache.save_shuffles(&user, shuffles, chosen);
            }
        });
    }

    /// Reads and writes of the file for the first picture happen one after the other, as they were asked for.
    fn on_disk(&mut self, work: impl FnOnce() + Send + 'static) {
        let before = self.disk.take();
        self.disk = Some(tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let _ = tokio::task::spawn_blocking(work).await;
        }));
    }

    /// What the user did just before closing still reaches the account.
    async fn last_writes(&mut self) {
        for (_, (query, _)) in self.queries.drain() {
            query.abort();
        }
        let until = tokio::time::Instant::now() + LAST_WRITES;
        while self.writing.is_some() {
            match tokio::time::timeout_at(until, self.tasks.join_next_with_id()).await {
                Ok(Some(result)) => self.finished(result).await,
                _ => return,
            }
        }
    }

    async fn signed_in(&mut self, username: Option<String>) {
        if self.signed_in {
            // Nothing of the first account may stay, and none of its answers may count for the second.
            self.signed_out(false).await;
        }
        let user: Option<Arc<str>> = username.filter(|s| !s.is_empty()).map(Into::into);
        *self.shared.cached_username.write().unwrap_or_else(|e| e.into_inner()) = user.clone();
        self.shared.memory.clear();
        self.shared.client.forget_mixing_changes();
        self.signed_in = true;
        self.swapped = false;
        self.sign_in = self.sign_in_number();
        self.shared.emit(Event::SignedIn);
        if let Some(user) = user {
            let shared = self.shared.clone();
            self.on_disk(move || show_last_time(&shared, &user));
        }
    }

    async fn signed_out(&mut self, explicit: bool) {
        self.login.shutdown().await;
        self.cancel_pending(Failure::SignedOut).await;
        *self.shared.cached_username.write().unwrap_or_else(|e| e.into_inner()) = None;
        self.shared.memory.clear();
        self.shared.client.forget_mixing_changes();
        self.shared.memory.destinations.forget().await;
        (self.account, self.unsaved, self.chosen_since) = Default::default();
        let shared = self.shared.clone();
        self.on_disk(move || shared.startup_cache.sign_out());
        if let Some(disk) = self.disk.take() {
            let _ = disk.await;
        }
        if explicit {
            if let Some(ctrl) = &self.shared.session {
                let _ = ctrl.sign_out().await;
            }
        }
        if self.signed_in {
            self.signed_in = false;
            self.shared.emit(Event::SignedOut);
        }
    }

    fn reply(&self, event: Event, count: usize) {
        for _ in 1..count {
            self.shared.emit(event.clone());
        }
        self.shared.emit(event);
    }

    fn updates(&mut self, cursor: Option<Arc<str>>) {
        if !self.signed_in {
            return self.shared.emit(Event::UpdatesFailed);
        }
        let shared = self.shared.clone();
        self.aside.spawn(async move {
            let page = shared.client.notifications(cursor.as_deref()).await;
            shared.emit(page.map_or(Event::UpdatesFailed, |page| Event::Updates(feeds::updates(cursor, page))));
        });
    }

    fn read_updates(&mut self, latest: Arc<str>) {
        if !self.signed_in {
            return;
        }
        if let Some(watch) = self.watch.take() {
            watch.abort();
        }
        let shared = self.shared.clone();
        self.watch = Some(self.aside.spawn(async move {
            let _ = shared.client.read_notifications(&latest).await;
            watch_updates(shared, UPDATES_EVERY).await;
        }));
    }

    async fn cancel_pending(&mut self, reason: Failure) {
        self.aside.shutdown().await;
        self.tasks.shutdown().await;
        self.queries.clear();
        for (_, mut pending) in std::mem::take(&mut self.pending) {
            match &mut pending.event {
                Event::Answer(_, result) => *result = Err(reason),
                Event::Changed(_, result) => *result = Err(reason),
                Event::Jam(_, result) => *result = Err(reason),
                _ => unreachable!(),
            }
            self.reply(pending.event, pending.waiters);
        }
        self.writing = None;
        for change in std::mem::take(&mut self.writes) {
            self.shared.emit(match change {
                Write::Change(change) => Event::Changed(change, Err(reason)),
                Write::Jam(id, _) => Event::Jam(id, Err(reason)),
            });
        }
    }

    fn fetch(&mut self, query: Query) {
        if !self.signed_in {
            self.shared.emit(Event::Answer(query, Err(Failure::SignedOut)));
            return;
        }
        if let Some((active, _)) = self.queries.get(&query) {
            self.pending.get_mut(&active.id()).unwrap().waiters += 1;
            return;
        }
        let shared = self.shared.clone();
        let q = query.clone();
        let task = self.tasks.spawn(async move {
            let answer = async {
                if let Query::Lyrics(uri) = &q {
                    let early = |found| shared.emit(Event::Seed(q.clone(), Answer::Lyrics(found)));
                    return fetch::lyrics(&shared.client, uri, &shared.memory, early).await.map(Answer::Lyrics);
                }
                fetch::fetch(&shared.client, &q, &shared.time_zone, &shared.cached_username, &shared.memory).await
            };
            let result = match shared.memory.failed_before(&q) {
                true => ONCE.scope((), answer).await,
                false => answer.await,
            };
            shared.memory.ended(&q, result.is_ok());
            Event::Answer(q, result.map_err(|err| failure_of_question(&err)))
        });
        let event = Event::Answer(query.clone(), Err(Failure::Other));
        self.pending.insert(task.id(), Pending { event, waiters: 1 });
        let sign_in = self.sign_in_number();
        self.queries.insert(query, (task, sign_in));
    }

    fn jam(&mut self, id: u64, request: gravify_model::jam::Request) {
        if !self.signed_in {
            self.shared.emit(Event::Jam(id, Err(Failure::SignedOut)));
            return;
        }
        if matches!(request, gravify_model::jam::Request::Status(_) | gravify_model::jam::Request::Inspect(_)) {
            self.send_jam(id, request);
        } else {
            self.writes.push_back(Write::Jam(id, request));
            self.write_next();
        }
    }
    fn send_jam(&mut self, id: u64, request: gravify_model::jam::Request) -> Id {
        let shared = self.shared.clone();
        let task = self
            .tasks
            .spawn(async move { Event::Jam(id, shared.client.jam(&request).await.map_err(|e| failure_from_api(&e))) });
        self.pending.insert(task.id(), Pending { event: Event::Jam(id, Err(Failure::Other)), waiters: 1 });
        task.id()
    }

    fn radio(&mut self, uri: gravify_model::Uri) {
        if !self.signed_in {
            self.shared.emit(Event::Radio(Err(Failure::SignedOut)));
            return;
        }
        let shared = self.shared.clone();
        let task = self
            .tasks
            .spawn(async move { Event::Radio(shared.client.radio(&uri).await.map_err(|e| failure_from_api(&e))) });
        self.pending.insert(task.id(), Pending { event: Event::Radio(Err(Failure::Other)), waiters: 1 });
    }

    fn invite_collaborators(&mut self, playlist: gravify_model::Uri) {
        if !self.signed_in {
            self.shared.emit(Event::CollaboratorInvite { playlist, token: Err(Failure::SignedOut) });
            return;
        }
        let shared = self.shared.clone();
        let fallback_uri = playlist.clone();
        let task = self.tasks.spawn(async move {
            let token = shared
                .client
                .create_permission_grant(
                    &playlist,
                    gravify_model::PermissionLevel::Contributor,
                    gravify_api::permissions::DEFAULT_PERMISSION_GRANT_TTL_MS,
                )
                .await
                .map(|grant| grant.token)
                .map_err(|e| failure_from_api(&e));
            Event::CollaboratorInvite { playlist, token }
        });
        self.pending.insert(
            task.id(),
            Pending {
                event: Event::CollaboratorInvite { playlist: fallback_uri, token: Err(Failure::Other) },
                waiters: 1,
            },
        );
    }

    fn change(&mut self, change: Change) {
        if !self.signed_in {
            self.shared.emit(Event::Changed(change, Err(Failure::SignedOut)));
            return;
        }
        self.writes.push_back(Write::Change(change));
        self.write_next();
    }

    fn write_next(&mut self) {
        if self.writing.is_some() {
            return;
        }
        self.write_began = self.sign_in_number();
        let change = match self.writes.pop_front() {
            None => return,
            Some(Write::Jam(id, request)) => {
                self.writing = Some(self.send_jam(id, request));
                return;
            }
            Some(Write::Change(change)) => change,
        };
        let shared = self.shared.clone();
        let event = Event::Changed(change.clone(), Err(Failure::Other));
        let task = self.tasks.spawn(async move {
            let result = change::apply_with_memory(
                &shared.client,
                &change,
                &shared.cached_username,
                shared.covers.as_ref(),
                Some(&shared.memory),
            )
            .await;
            // A like changes none of the playlists. The sheet of the song may be asked for right after it.
            if !matches!(change, Change::Save { .. }) {
                shared.memory.destinations.outdate();
            }
            if matches!(change, Change::Played { .. }) {
                shared.memory.shows.outdate();
            }
            change::follow_up(&shared.client, &change, &result, &shared.cached_username, &shared.memory).await;
            Event::Changed(change, result.map_err(|err| err.to_failure()))
        });
        self.writing = Some(task.id());
        self.pending.insert(task.id(), Pending { event, waiters: 1 });
    }
}

/// Background runtime for gravify. Never blocks the caller when submitting effects or picture requests.
pub struct Runtime {
    pub events: std_mpsc::Receiver<Event>,
    pub pictures: std_mpsc::Receiver<PictureAnswer>,
    tokio: Option<TokioRuntime>,
    commands: mpsc::UnboundedSender<Command>,
    dispatcher: JoinHandle<()>,
    probe_task: JoinHandle<()>,
    transport: Arc<dyn Transport>,
    shared: Arc<RuntimeShared>,
    online: Arc<OnlineTracker>,
    picture_service: PictureService,
    settings: SettingsStore,
    key_tempo: crate::key_tempo::KeyTempoFileStore,
    numbers: crate::numbers::NumbersFile,
    net_watcher: Option<NetworkWatcher>,
    password: Arc<ProxyPassword>,
    cache_dir: Option<PathBuf>,
    translation: crate::translation::Service,
    /// Only since somebody has shown a song that lies on a PC.
    local_watch: OnceLock<LocalWatch>,
}

/// See [`LocalFiles::all`], [`LocalFiles::find`] and [`LocalFiles::about`].
#[derive(Clone)]
pub struct LocalSongs(Arc<RuntimeShared>);

impl std::ops::Deref for LocalSongs {
    type Target = LocalFiles;

    fn deref(&self) -> &LocalFiles {
        &self.0.memory.local
    }
}

impl LocalSongs {
    /// The saved songs that can be played from this PC, each with the number of Spotify's that stand before it in Liked
    /// Songs. It goes on when nobody waits for it any more, and is quicker the next time.
    pub async fn saved(&self) -> Option<Vec<(Uri, usize)>> {
        if self.folders().is_empty() {
            return None;
        }
        let shared = self.0.clone();
        let task = tokio::spawn(async move {
            let me = crate::change::resolve_username(&shared.client, &shared.cached_username).await.ok()?;
            let saved = shared.memory.liked.local.places(&shared.client, &me).await;
            let there = move || {
                let uris: Vec<Uri> = saved.iter().map(|(uri, _)| uri.clone()).collect();
                let plays = shared.memory.local.playable(&uris);
                saved.into_iter().zip(plays).filter(|(_, plays)| *plays).map(|(song, _)| song).collect()
            };
            tokio::task::spawn_blocking(there).await.ok()
        });
        task.await.ok()?
    }
}

/// The limit that is chosen is for the songs. The pictures come on top, with never more than the settings page says.
fn picture_share(mib: u32) -> u64 {
    (u64::from(mib.max(16)) << 20).min(DEFAULT_CACHE_LIMIT_BYTES)
}

impl Runtime {
    pub fn start(mut config: RuntimeConfig, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, RuntimeError> {
        let tokio = TokioBuilder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .thread_name("gravify-rt")
            .enable_all()
            .build()?;

        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (event_tx, events) = std_mpsc::channel();
        let (pic_tx, pictures) = std_mpsc::channel();

        let password = Arc::new(ProxyPassword::beside(&config.settings_path));
        let live = matches!(&config.backend, RuntimeBackend::Live { .. });
        let translation = crate::translation::Service::new(live, config.translation_dir.clone());
        let placed = config.settings_path.with_file_name("playlist-songs.json");
        let numbers = crate::numbers::NumbersFile::new(config.settings_path.with_file_name("listening.json"));
        let kt_path = crate::key_tempo::key_tempo_path_beside(&config.settings_path);
        let handle = tokio.handle().clone();
        let settings = SettingsStore::open(config.settings_path, handle, config.settings_debounce, config.language);
        let key_tempo =
            crate::key_tempo::KeyTempoFileStore::open(kt_path, tokio.handle().clone(), config.settings_debounce);
        let known = settings.snapshot();
        if matches!(config.backend, RuntimeBackend::Live { .. }) {
            // Before any client is built.
            gravify_api::proxy::choose(password.with(&known.proxy));
        }
        let cache_dir = known.cache_dir.as_deref().and_then(chosen_cache_dir);
        if let Some(dir) = &cache_dir {
            config.pictures.cache_dir = dir.join("pictures");
        }
        if config.pictures.max_cache_bytes == DEFAULT_CACHE_LIMIT_BYTES {
            config.pictures.max_cache_bytes = picture_share(known.cache_limit_mib);
        }
        let startup_cache = StartupCache::in_dir(&config.pictures.cache_dir);
        // Pictures come from servers of their own that hand out nothing else.
        let pictures_gate = HostGate::new(config.pictures.downloads);
        let gate = HostGate::new(config.max_parallel_per_host);
        let initial_online = if config.watch_network { current_network_online() } else { true };
        let online = Arc::new(OnlineTracker::new(initial_online, event_tx.clone(), wake.clone()));

        let mut locked = false;
        let (base_transport, session_ctrl, initial_signed_in, initial_username): (
            Arc<dyn Transport>,
            Option<SessionController>,
            bool,
            Option<Arc<str>>,
        ) = match config.backend {
            RuntimeBackend::Live { session, mut live } => {
                // Disable LiveTransport's internal 429 sleep so GuardedTransport pauses the whole host.
                live.max_rate_limit_retries = 0;
                let (ctrl, stored) = tokio.block_on(SessionController::open(*session))?;
                locked = matches!(stored, Stored::Locked);
                let stored = if let Stored::Session(session) = stored { Some(session) } else { None };
                let signed_in = stored.is_some();
                let username = stored.and_then(|s| s.username).filter(|u| !u.is_empty()).map(Arc::<str>::from);
                let transport = LiveTransport::new(*live, Some(ctrl.manager().clone()))?;
                (Arc::new(transport), Some(ctrl), signed_in, username)
            }
            RuntimeBackend::Custom { transport, session, initial_signed_in } => {
                let (ctrl, signed_in, username) = match session {
                    Some(mgr) => {
                        let ctrl = SessionController::from_manager(mgr);
                        let stored = tokio.block_on(ctrl.stored_session())?;
                        let has = stored.is_some() || initial_signed_in;
                        let user = stored.and_then(|s| s.username).filter(|u| !u.is_empty()).map(Arc::<str>::from);
                        (Some(ctrl), has, user)
                    }
                    None => (None, initial_signed_in, None),
                };
                (transport, ctrl, signed_in, username)
            }
        };

        base_transport.set_language(known.language().code());
        let transport = base_transport.clone();

        let spotify_hosts =
            vec![host_key(&config.endpoints.api_partner_base), host_key(&config.endpoints.spclient_base)];
        let probe_url = if config.endpoints.api_partner_base == DEFAULT_API_PARTNER_BASE
            && config.endpoints.spclient_base == DEFAULT_SPCLIENT_BASE
        {
            "https://apresolve.spotify.com/?type=spclient".to_string()
        } else {
            format!("{}/", config.endpoints.api_partner_base.trim_end_matches('/'))
        };

        let guarded = Arc::new(GuardedTransport {
            inner: base_transport.clone(),
            gate: gate.clone(),
            default_retry_after: config.default_retry_after,
            online: online.clone(),
            spotify_hosts,
        });
        let client = SpotifyClient::with_endpoints(guarded, config.endpoints);

        let probe_task = tokio.spawn(probe_online_recovery(
            online.clone(),
            base_transport,
            probe_url,
            config.offline_probe_delay,
            config.offline_probe_max_delay,
            config.watch_network,
        ));

        let time_zone: Arc<str> = config.time_zone.unwrap_or_else(local_time_zone).into();
        let picture_service =
            PictureService::start(config.pictures, pictures_gate, tokio.handle(), pic_tx, wake.clone());
        let _ = online.pictures.set(picture_service.clone());

        let memory = fetch::Memory {
            local: Arc::new(LocalFiles::new(settings.local_folders()).listening(config.heard_dir)),
            ..Default::default()
        };
        memory.follow_lyrics(&known);
        let _ = memory.destinations.file.set(placed);
        let shared = Arc::new(RuntimeShared {
            client,
            session: session_ctrl,
            time_zone,
            cached_username: RwLock::new(initial_username.clone()),
            memory,
            startup_cache,
            covers: config.covers,
            event_tx,
            wake,
        });

        let (tell, wake) = (shared.event_tx.clone(), shared.wake.clone());
        shared.memory.local.tell(move |songs| {
            if tell.send(Event::LocalFiles(songs)).is_ok() {
                wake();
            }
        });
        let covers = LocalSongs(shared.clone());
        picture_service.take_song_covers_from(Box::new(move |url| covers.cover(url)));

        // Deliver initial session and offline status immediately to the interface.
        let mut disk = None;
        if initial_signed_in {
            shared.emit(Event::SignedIn);
            if let Some(user) = initial_username {
                let shared = shared.clone();
                disk = Some(tokio.spawn_blocking(move || show_last_time(&shared, &user)));
            }
        } else if !locked {
            shared.emit(Event::SignedOut);
            // The session may have been deleted by hand.
            let shared = shared.clone();
            disk = Some(tokio.spawn_blocking(move || shared.startup_cache.sign_out()));
        }
        if !initial_online {
            shared.emit(Event::Online(false));
        }

        let net_watcher = if config.watch_network { NetworkWatcher::start(online.clone()) } else { None };

        let sign_in = shared.session.as_ref().map_or(0, |ctrl| ctrl.manager().sign_in_number());
        let mut login = JoinSet::new();
        if let Some(ctrl) = shared.session.clone().filter(|_| locked) {
            login.spawn_on(async move { ctrl.unlock().await }, tokio.handle());
        }
        let (commands, rx) = mpsc::unbounded_channel();
        let dispatcher = tokio.spawn(
            Dispatcher {
                shared: shared.clone(),
                signed_in: initial_signed_in,
                tasks: JoinSet::new(),
                pending: HashMap::new(),
                queries: HashMap::new(),
                writes: VecDeque::new(),
                writing: None,
                write_began: sign_in,
                login,
                unlocking: locked,
                aside: JoinSet::new(),
                watch: None,
                sign_in,
                account: None,
                swapped: false,
                unsaved: Unsaved::default(),
                chosen_since: Vec::new(),
                disk,
            }
            .run(rx),
        );
        Ok(Self {
            events,
            pictures,
            commands,
            dispatcher,
            probe_task,
            transport,
            tokio: Some(tokio),
            shared,
            online,
            picture_service,
            settings,
            key_tempo,
            numbers,
            net_watcher,
            password,
            cache_dir,
            translation,
            local_watch: OnceLock::new(),
        })
    }

    pub fn drain_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn drain_pictures(&self) -> Vec<PictureAnswer> {
        self.pictures.try_iter().collect()
    }

    /// Submits one [`Effect`] without blocking. Shell-only effects (`Player`, `Copy`, `ChooseCover`, `Exit`, `OpenUrl`, `SavePanels`)
    /// are ignored here; call [`Self::save_panels`] when handling `Effect::SavePanels`.
    pub fn send(&self, effect: Effect) {
        match effect {
            Effect::Translation(req) => {
                self.translation.send(req, self.handle(), self.shared.event_tx.clone(), self.shared.wake.clone())
            }
            Effect::Jam(id, request) => {
                let _ = self.commands.send(Command::Jam(id, request));
            }
            Effect::Radio(uri) => {
                let _ = self.commands.send(Command::Radio(uri));
            }
            Effect::InviteCollaborators(playlist) => {
                let _ = self.commands.send(Command::InviteCollaborators(playlist));
            }
            Effect::LookForLocalFiles => {
                let start = || {
                    let shared = self.shared.clone();
                    LocalWatch::start(LocalSongs(self.shared.clone()), move |told| shared.emit(told))
                };
                self.local_watch.get_or_init(start);
            }
            Effect::LibraryNews => self.shared.memory.liked.news(),
            Effect::Fetch(query) => {
                let _ = self.commands.send(Command::Fetch(query));
            }
            Effect::Change(change) => {
                let _ = self.commands.send(Command::Change(change));
            }
            Effect::LogOut => self.sign_out(),
            Effect::FetchUpdates(cursor) => {
                let _ = self.commands.send(Command::Updates(cursor));
            }
            Effect::ResetUpdates(latest) => {
                let _ = self.commands.send(Command::ReadUpdates(latest));
            }
            Effect::SeenReleases(ids) => {
                let _ = self.commands.send(Command::Seen(ids));
            }
            Effect::WatchUpdates => {
                let _ = self.commands.send(Command::Watch);
            }
            Effect::SettingsTask(SettingsTask::ProxyPassword(new)) => {
                self.password.change(new);
                let password = self.password.clone();
                self.handle().spawn_blocking(move || password.save());
            }
            Effect::Player(_)
            | Effect::Copy(_)
            | Effect::OpenUrl(_)
            | Effect::SignIn
            | Effect::CancelSignIn
            | Effect::LookForPlayer
            | Effect::SaveSettings
            | Effect::SaveKeyTempo
            | Effect::SaveNumbers { .. }
            | Effect::SavePanels
            | Effect::ChooseCover { .. }
            | Effect::SettingsTask(_)
            | Effect::Exit => {}
        }
    }

    pub fn send_all(&self, effects: impl IntoIterator<Item = Effect>) {
        for effect in effects {
            self.send(effect);
        }
    }

    /// Cancel the transfer. Each outstanding fetch receives Failure::Other.
    pub fn forget(&self, query: &Query) {
        let _ = self.commands.send(Command::Forget(query.clone()));
    }

    pub fn request_picture(&self, req: PictureRequest) {
        self.picture_service.request(req);
    }

    pub fn request_picture_with_priority(&self, req: PictureRequest, priority: PicturePriority) {
        self.picture_service.request_with_priority(req, priority);
    }

    pub fn request_picture_progressive(&self, target: PictureRequest, preview: Option<PictureRequest>) {
        self.picture_service.request_progressive(target, preview);
    }

    pub fn prefetch_picture_url(&self, url: Arc<str>) {
        self.picture_service.prefetch_to_disk(url);
    }

    pub fn set_picture_cache_limit_mib(&self, mib: u32) {
        let bytes = picture_share(mib);
        let pictures = self.picture_service.clone();
        self.handle().spawn_blocking(move || pictures.cache().set_max_bytes(bytes));
    }

    pub fn clear_startup_cache(&self) {
        let _ = self.commands.send(Command::ClearFirstPicture);
    }

    pub fn keep_only_pictures(&self, wanted: &[PictureRequest]) {
        self.picture_service.keep_only(wanted);
    }

    pub fn picture_service(&self) -> &PictureService {
        &self.picture_service
    }

    pub fn settings(&self) -> Settings {
        self.settings.snapshot()
    }

    pub fn key_tempo(&self) -> gravify_model::key_tempo::KeyTempoStore {
        self.key_tempo.snapshot()
    }

    pub fn save_key_tempo(&self, store: gravify_model::key_tempo::KeyTempoStore) {
        self.key_tempo.replace(store);
    }

    pub fn numbers(&self) -> gravify_state::builtin::AllNumbers {
        self.numbers.read()
    }

    pub fn save_numbers(&self, numbers: Arc<gravify_state::builtin::AllNumbers>, forget: bool) {
        self.numbers.save(numbers, forget, self.handle());
    }

    pub fn key_tempo_store(&self) -> &crate::key_tempo::KeyTempoFileStore {
        &self.key_tempo
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let folders = self.shared.memory.local.folders();
        self.settings.update(|s| {
            f(s);
            self.shared.memory.follow_lyrics(s);
        });
        self.transport.set_language(self.settings.snapshot().language().code());
        if let Some(watch) = self.local_watch.get().filter(|_| folders != self.shared.memory.local.folders()) {
            watch.look();
        }
    }

    pub fn save_panels(&self, panels: SavedPanels) {
        self.settings.save_panels(panels);
    }

    /// The folder the user chose for everything that can be loaded again. `None` leaves it to the host.
    pub fn cache_dir(&self) -> Option<&Path> {
        self.cache_dir.as_deref()
    }

    pub fn settings_store(&self) -> &SettingsStore {
        &self.settings
    }

    pub fn remote_change_sink(&self) -> RemoteChangeSink {
        RemoteChangeSink { tx: self.shared.event_tx.clone(), wake: self.shared.wake.clone() }
    }

    pub fn notify_remote_change(&self, change: RemoteChange) {
        self.remote_change_sink().notify(change);
    }

    pub fn notify_network_change(&self, online: bool) {
        self.online.set_online(online);
    }

    pub fn client(&self) -> &SpotifyClient {
        &self.shared.client
    }

    pub fn handle(&self) -> &tokio::runtime::Handle {
        self.tokio.as_ref().expect("running until shutdown").handle()
    }

    /// The file behind a song of the page "Local Files".
    pub fn local_file(&self, uri: &Uri) -> Option<PathBuf> {
        self.shared.memory.local.path(uri)
    }

    /// The songs on this PC, for the player.
    pub fn local_files(&self) -> LocalSongs {
        LocalSongs(self.shared.clone())
    }

    pub fn username(&self) -> Option<Arc<str>> {
        self.shared.username()
    }

    pub fn time_zone(&self) -> &str {
        &self.shared.time_zone
    }

    /// The engine must clone this manager so token rotation stays serialized with HTTP requests.
    pub fn session_manager(&self) -> Option<&SessionManager> {
        self.shared.session.as_ref().map(SessionController::manager)
    }

    pub fn start_device_sign_in(&self, scopes: Option<String>, on_update: impl FnMut(SignInUpdate) + Send + 'static) {
        let _ = self.commands.send(Command::Device(scopes, Box::new(on_update)));
    }

    pub fn cancel_sign_in(&self) {
        let _ = self.commands.send(Command::CancelLogin);
    }

    pub fn sign_in_with_session(&self, session: StoredSession) {
        let _ = self.commands.send(Command::SignIn(session));
    }

    pub fn sign_out(&self) {
        self.translation.cancel();
        let _ = self.commands.send(Command::SignOut);
    }

    /// Stop accepting work, settle outstanding effects, flush writes and return any unread events.
    pub fn shutdown(mut self) -> Vec<Event> {
        self.shutdown_inner();
        self.drain_events()
    }

    fn shutdown_inner(&mut self) {
        self.translation.cancel();
        let Some(rt) = self.tokio.take() else { return };
        self.net_watcher.take();
        self.probe_task.abort();
        self.picture_service.close();
        let _ = self.commands.send(Command::Stop);
        rt.block_on(async {
            // First of all. When the PC shuts down, the system may not wait for the rest.
            let _ = self.settings.flush().await;
            self.picture_service.flush_writes(Duration::from_millis(300)).await;
            let _ = (&mut self.dispatcher).await;
            let _ = self.settings.shutdown().await;
            let _ = self.key_tempo.shutdown().await;
            if let Some(ctrl) = &self.shared.session {
                let _ = ctrl.flush_pending().await;
            }
        });
        self.password.save();
        self.numbers.write();
        rt.shutdown_timeout(Duration::from_secs(5));
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.shutdown_inner();
    }
}

// ---------------------------------------------------------------------------
// Event-driven Windows network notifications (no polling)

#[cfg(windows)]
fn current_network_online() -> bool {
    use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};

    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_TYPE_TUNNEL: u32 = 131;

    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let rc = unsafe { GetIfTable2(&mut table) };
    if rc != 0 || table.is_null() {
        return true;
    }

    let online = unsafe {
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
        rows.iter().any(|row| {
            row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                && row.Type != IF_TYPE_TUNNEL
                && row.OperStatus == IfOperStatusUp
                && row.MediaConnectState == MediaConnectStateConnected
        })
    };
    unsafe { FreeMibTable(table.cast()) };
    online
}

#[cfg(not(windows))]
fn current_network_online() -> bool {
    true
}

#[cfg(windows)]
struct NetworkWatcher {
    handle: windows_sys::Win32::Foundation::HANDLE,
    ctx: *mut OnlineTrackerBox,
}

#[cfg(windows)]
struct OnlineTrackerBox {
    tracker: Arc<OnlineTracker>,
}

// SAFETY: `handle` is only cancelled on drop; `ctx` is freed strictly after `CancelMibChangeNotify2` returns.
#[cfg(windows)]
unsafe impl Send for NetworkWatcher {}

#[cfg(windows)]
impl NetworkWatcher {
    fn start(tracker: Arc<OnlineTracker>) -> Option<Self> {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            NotifyIpInterfaceChange, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
        };
        use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

        unsafe extern "system" fn callback(
            caller_context: *const std::ffi::c_void,
            _row: *const MIB_IPINTERFACE_ROW,
            _notification_type: MIB_NOTIFICATION_TYPE,
        ) {
            if caller_context.is_null() {
                return;
            }
            let ctx = &*(caller_context as *const OnlineTrackerBox);
            ctx.tracker.set_online(current_network_online());
        }

        let ctx = Box::into_raw(Box::new(OnlineTrackerBox { tracker }));
        let mut handle = std::ptr::null_mut();
        let rc = unsafe { NotifyIpInterfaceChange(AF_UNSPEC, Some(callback), ctx.cast(), false, &mut handle) };
        if rc != 0 || handle.is_null() {
            unsafe { drop(Box::from_raw(ctx)) };
            return None;
        }
        Some(Self { handle, ctx })
    }
}

#[cfg(windows)]
impl Drop for NetworkWatcher {
    fn drop(&mut self) {
        use windows_sys::Win32::NetworkManagement::IpHelper::CancelMibChangeNotify2;
        if !self.handle.is_null() {
            unsafe {
                CancelMibChangeNotify2(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
        if !self.ctx.is_null() {
            unsafe { drop(Box::from_raw(self.ctx)) };
            self.ctx = std::ptr::null_mut();
        }
    }
}

#[cfg(not(windows))]
struct NetworkWatcher;

#[cfg(not(windows))]
impl NetworkWatcher {
    fn start(_tracker: Arc<OnlineTracker>) -> Option<Self> {
        None
    }
}
