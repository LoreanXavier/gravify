//! What the program shows before the server has answered, and to whom. Made-up accounts, folders of their own, no network.

use async_trait::async_trait;
use gravify_api::session::{InMemoryKeyStore, SecretKeyStore, SessionConfig, SessionManager, StoredSession};
use gravify_api::transport::{LiveConfig, LiveTransport, Transport, TransportRequest, TransportResponse};
use gravify_api::{ApiError, EndpointConfig, SecretString};
use gravify_model::Uri;
use gravify_runtime::{Runtime, RuntimeBackend, RuntimeConfig};
use gravify_state::{Answer, Change, Effect, Event, Failure, LibraryView, Query, Shuffle};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PATIENCE: Duration = Duration::from_secs(20);
/// Long enough for what must not come.
const A_WHILE: Duration = Duration::from_millis(400);

/// Answers as the account `who`. Each kind of answer waits until it is let through.
struct Service {
    who: Mutex<String>,
    account: tokio::sync::Semaphore,
    pages: tokio::sync::Semaphore,
    refuses: AtomicBool,
}

impl Service {
    fn new(who: &str) -> Arc<Self> {
        let closed = || tokio::sync::Semaphore::new(0);
        Arc::new(Self {
            who: Mutex::new(who.into()),
            account: closed(),
            pages: closed(),
            refuses: AtomicBool::new(false),
        })
    }

    fn open(who: &str) -> Arc<Self> {
        let service = Self::new(who);
        service.account.add_permits(1000);
        service.pages.add_permits(1000);
        service
    }
}

#[async_trait]
impl Transport for Service {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let operation = request.operation.as_deref().unwrap_or_default();
        let about_me = operation.ends_with("Attributes") || request.url.ends_with("/WriteContentValue");
        let gate = if about_me { &self.account } else { &self.pages };
        gate.acquire().await.unwrap().forget();
        if self.refuses.load(SeqCst) {
            return Err(ApiError::SessionRevoked);
        }
        let who = self.who.lock().unwrap().clone();
        let card = json!({ "uri": "spotify:playlist:one", "content": { "data": {
            "__typename": "Playlist", "uri": "spotify:playlist:one", "name": "One" } } });
        let body = match operation {
            "profileAttributes" => json!({ "data": { "me": { "profile": {
                "uri": format!("spotify:user:{who}"), "username": who, "name": who } } } }),
            "accountAttributes" => json!({ "data": { "me": { "account": { "product": "premium" } } } }),
            "home" => json!({ "data": { "home": { "greeting": { "transformedLabel": "Hello" }, "homeChips": [],
                "sectionContainer": { "sections": { "items": [{ "uri": "spotify:section:s",
                    "data": { "__typename": "HomeGenericSectionData", "title": { "transformedLabel": format!("Made for {who}") } },
                    "sectionItems": { "totalCount": 1, "items": [card] } }] } } } } }),
            "libraryV3" => json!({ "data": { "me": { "libraryV3": { "totalCount": 1, "items": [{ "item": {
                "_uri": "spotify:playlist:one", "data": { "__typename": "Playlist", "uri": "spotify:playlist:one",
                    "name": format!("List of {who}") } } }] } } } }),
            // No list has a choice for shuffle, and one was written down.
            _ if request.url.contains("/playback-settings/") => serde_json::Value::Null,
            _ => json!({ "data": {} }),
        };
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        Ok(TransportResponse { status: 200, content_type: Some("application/json".into()), headers: Vec::new(), body })
    }
}

/// The keyring of the made-up computer. It can be locked.
struct Keys(InMemoryKeyStore, AtomicBool);

impl Keys {
    fn check(&self) -> Result<(), ApiError> {
        if self.1.load(SeqCst) {
            return Err(ApiError::NoSecureStorage("locked".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl SecretKeyStore for Keys {
    fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError> {
        self.check()?;
        self.0.load_key()
    }

    fn load_or_create_key(&self) -> Result<[u8; 32], ApiError> {
        self.check()?;
        self.0.load_or_create_key()
    }

    async fn unlock(&self, _: Duration) -> Result<(), ApiError> {
        self.1.store(false, SeqCst);
        Ok(())
    }
}

/// A computer that the program is started on several times.
struct Computer {
    dir: TempDir,
    /// One for the whole computer, like the name of the lock in the program.
    lock: String,
    keys: Arc<Keys>,
    tokio: tokio::runtime::Runtime,
}

impl Computer {
    fn new() -> Self {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        Self {
            dir: TempDir::new().unwrap(),
            lock: format!("Local\\GravifyFirstPicture{}_{}", std::process::id(), NUMBER.fetch_add(1, SeqCst)),
            keys: Arc::new(Keys(InMemoryKeyStore::random(), AtomicBool::new(false))),
            tokio: tokio::runtime::Runtime::new().unwrap(),
        }
    }

    fn session(&self) -> SessionConfig {
        let mut config = SessionConfig::new(self.dir.path().join("session"), self.lock.clone());
        config.key_store = Some(self.keys.clone());
        config
    }

    /// As the program does it: the answer to the sign-in does not say who it is.
    fn sign_in(&self, tokens: &str) {
        self.tokio.block_on(SessionManager::new(self.session()).save_session(session(tokens))).unwrap();
    }

    fn stored(&self) -> Option<StoredSession> {
        self.tokio.block_on(SessionManager::new(self.session()).load_session()).unwrap()
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("pictures").join("startup.json")
    }

    fn kept(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap_or_default()
    }

    fn config(&self, service: &Arc<Service>) -> RuntimeConfig {
        let mut config = RuntimeConfig::custom(service.clone(), false);
        config.settings_path = self.dir.path().join("settings.json");
        config.translation_dir = self.dir.path().join("translation");
        config.pictures.cache_dir = self.dir.path().join("pictures");
        config.time_zone = Some("UTC".into());
        config.backend = RuntimeBackend::Custom {
            transport: service.clone(),
            session: Some(SessionManager::new(self.session())),
            initial_signed_in: false,
        };
        config
    }

    fn start(&self, service: &Arc<Service>) -> Started {
        Started(Runtime::start(self.config(service), || {}).unwrap())
    }

    /// A whole start: Home, the library and the account are answered, and everything is written.
    fn use_as(&self, who: &str) {
        let started = self.start(&Service::open(who));
        started.0.send(Effect::Fetch(Query::Account));
        started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
        // What comes too early has a test of its own.
        std::thread::sleep(Duration::from_millis(100));
        started.ask();
        for _ in 0..3 {
            started.next(|e| matches!(e, Event::Answer(_, Ok(_))));
        }
        until(|| self.kept().contains(&format!("Made for {who}")) && self.kept().contains(&format!("List of {who}")));
        until(|| self.stored().unwrap().username.as_deref() == Some(who));
    }
}

struct Started(Runtime);

impl Started {
    fn ask(&self) {
        for query in [Query::Account, Query::Home(None), Query::Library(LibraryView::default(), 0)] {
            self.0.send(Effect::Fetch(query));
        }
    }

    fn next(&self, wanted: impl Fn(&Event) -> bool) -> Event {
        let until = Instant::now() + PATIENCE;
        loop {
            let event = self.0.events.recv_timeout(until - Instant::now()).expect("it never came");
            if wanted(&event) {
                return event;
            }
        }
    }

    /// Titles of both pages that come from the disk, however long that takes.
    fn both(&self) -> [String; 2] {
        [(); 2].map(|()| title(&self.next(|e| matches!(e, Event::Seed(..)))).unwrap())
    }

    /// Titles of what was shown from the disk within a while. For what must not come.
    fn shown(&self) -> Vec<String> {
        let until = Instant::now() + A_WHILE;
        let mut found = Vec::new();
        while let Ok(event) = self.0.events.recv_timeout(until.saturating_duration_since(Instant::now())) {
            found.extend(title(&event).filter(|_| matches!(event, Event::Seed(..))));
        }
        found
    }
}

fn session(tokens: &str) -> StoredSession {
    StoredSession {
        access_token: SecretString::new(format!("access of {tokens}")),
        refresh_token: SecretString::new(format!("refresh of {tokens}")),
        expires_at_ms: u64::MAX / 2,
        scope: None,
        username: None,
    }
}

fn title(event: &Event) -> Option<String> {
    match event {
        Event::Seed(_, Answer::Home(home)) | Event::Answer(_, Ok(Answer::Home(home))) => {
            Some(home.sections[0].title.to_string())
        }
        Event::Seed(_, Answer::Library(page)) | Event::Answer(_, Ok(Answer::Library(page))) => {
            Some(page.items[0].name.to_string())
        }
        _ => None,
    }
}

#[track_caller]
fn until(done: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < end, "it never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_saved_home_and_library_are_there_before_any_answer() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    // From now on nobody answers.
    let started = pc.start(&Service::new("alice"));
    assert!(matches!(started.0.events.recv_timeout(PATIENCE), Ok(Event::SignedIn)));
    started.ask();
    assert_eq!(started.both(), ["Made for alice", "List of alice"]);
}

#[test]
fn an_installation_from_before_shows_its_pages_at_the_second_start() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    // The session as it was written until now, beside the file of the last start.
    pc.sign_in("alice");
    let service = Service::new("alice");
    let first = pc.start(&service);
    first.ask();
    assert!(first.shown().is_empty(), "nobody knows yet whose session this is");
    service.account.add_permits(2);
    first.next(|e| matches!(e, Event::Seed(Query::Home(None), _)));
    until(|| pc.stored().unwrap().username.as_deref() == Some("alice"));
    drop(first);
    pc.start(&Service::new("alice")).both();
}

#[test]
fn pages_that_come_before_the_account_are_kept() {
    let pc = Computer::new();
    pc.sign_in("alice");
    let service = Service::new("alice");
    let started = pc.start(&service);
    started.ask();
    service.pages.add_permits(2);
    for _ in 0..2 {
        started.next(|e| title(e).is_some());
    }
    std::thread::sleep(A_WHILE);
    assert!(!pc.file().exists(), "nobody knows yet whose pages these are");
    service.account.add_permits(2);
    started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
    until(|| pc.kept().contains("Made for alice") && pc.kept().contains("List of alice"));
}

/// Closing the window right after Home came must not lose it.
#[test]
fn what_came_last_is_written_before_the_program_ends() {
    let pc = Computer::new();
    pc.sign_in("alice");
    let started = pc.start(&Service::open("alice"));
    started.ask();
    for _ in 0..3 {
        started.next(|e| matches!(e, Event::Answer(_, Ok(_))));
    }
    started.0.shutdown();
    assert!(pc.kept().contains("Made for alice") && pc.kept().contains("List of alice"));
}

#[test]
fn the_session_is_named_once_and_keeps_its_tokens() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    until(|| pc.stored().unwrap().username.is_some());
    let named = pc.stored().unwrap();
    let before = session("alice");
    assert_eq!(named.username.as_deref(), Some("alice"));
    assert!(named.refresh_token == before.refresh_token && named.access_token == before.access_token);
    assert_eq!(named.expires_at_ms, before.expires_at_ms);
    let path = pc.session().session_path();
    let file = std::fs::read(&path).unwrap();
    pc.use_as("alice");
    assert_eq!(std::fs::read(&path).unwrap(), file, "nothing new, nothing written");
}

#[test]
fn after_signing_out_the_next_account_sees_nothing_of_the_last() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    let started = pc.start(&Service::open("alice"));
    started.0.send(Effect::LogOut);
    started.next(|e| matches!(e, Event::SignedOut));
    assert!(!pc.file().exists() && pc.stored().is_none());
    // Bob signs in while the program runs.
    started.0.sign_in_with_session(session("bob"));
    started.next(|e| matches!(e, Event::SignedIn));
    assert!(started.shown().is_empty());
    drop(started);
    assert!(pc.start(&Service::new("bob")).shown().is_empty());
}

#[test]
fn a_session_that_the_server_refuses_takes_the_pages_with_it() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    let service = Service::open("alice");
    service.refuses.store(true, SeqCst);
    let started = pc.start(&service);
    started.ask();
    started.next(|e| matches!(e, Event::SignedOut));
    assert!(!pc.file().exists());
}

/// Somebody copies the session of another account into the folder, or restores an old one.
#[test]
fn a_session_replaced_by_hand_does_not_show_the_pages_of_the_other_account() {
    for named in [false, true] {
        let (alice, bob) = (Computer::new(), Computer::new());
        for (pc, who) in [(&alice, "alice"), (&bob, "bob")] {
            pc.sign_in(who);
            pc.use_as(who);
        }
        let mut other = session("bob");
        other.username = named.then(|| "bob".into());
        alice.tokio.block_on(SessionManager::new(alice.session()).save_session(other)).unwrap();
        let service = Service::new("bob");
        let started = alice.start(&service);
        started.ask();
        assert!(started.shown().is_empty());
        service.account.add_permits(1000);
        service.pages.add_permits(1000);
        let mut titles = Vec::new();
        for _ in 0..3 {
            let event = started.next(|e| matches!(e, Event::Answer(_, Ok(_)) | Event::Seed(..)));
            titles.extend(title(&event));
        }
        titles.sort();
        assert_eq!(titles, ["List of bob", "Made for bob"]);
        until(|| alice.kept().contains("Made for bob") && !alice.kept().contains("alice"));
    }
}

#[test]
fn pages_without_a_session_are_deleted_at_the_start() {
    for broken in [false, true] {
        let pc = Computer::new();
        pc.sign_in("alice");
        pc.use_as("alice");
        let path = pc.session().session_path();
        if broken {
            std::fs::write(&path, "cannot be read").unwrap();
        } else {
            std::fs::remove_file(&path).unwrap();
        }
        let started = pc.start(&Service::open("bob"));
        assert!(matches!(started.0.events.recv_timeout(PATIENCE), Ok(Event::SignedOut)));
        until(|| !pc.file().exists());
        started.0.sign_in_with_session(session("bob"));
        started.next(|e| matches!(e, Event::SignedIn));
        assert!(started.shown().is_empty());
    }
}

/// The program was killed after Bob signed in and before anything of Bob's was written.
#[test]
fn a_crash_between_signing_in_and_the_first_page_shows_nothing_of_the_last_account() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    let of_alice = pc.kept();
    let started = pc.start(&Service::open("alice"));
    started.0.sign_out();
    started.next(|e| matches!(e, Event::SignedOut));
    drop(started);
    pc.sign_in("bob");
    // Even if the file could not be deleted.
    std::fs::write(pc.file(), &of_alice).unwrap();
    let service = Service::new("bob");
    let started = pc.start(&service);
    started.ask();
    assert!(started.shown().is_empty());
    service.account.add_permits(1000);
    started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
    assert!(started.shown().is_empty());
    until(|| !pc.kept().contains("alice"));
}

/// Cannot happen as far as anybody knows. If it does, everything of the wrong account goes away at once.
#[test]
fn when_the_server_names_another_account_everything_shown_goes_away() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    until(|| pc.stored().unwrap().username.is_some());
    let service = Service::new("bob");
    let started = pc.start(&service);
    started.ask();
    started.next(|e| matches!(e, Event::Seed(Query::Library(..), _)));
    // A page of an unclear account must not be kept either.
    service.pages.add_permits(1);
    started.next(|e| matches!(e, Event::Answer(_, Ok(_))));
    service.account.add_permits(1000);
    started.next(|e| matches!(e, Event::SignedOut));
    assert!(!pc.kept().contains("alice"));
    assert!(matches!(started.0.events.recv_timeout(PATIENCE), Ok(Event::SignedIn)));
    assert!(started.shown().is_empty());
    assert_eq!(started.0.username().as_deref(), Some("bob"));
    until(|| pc.stored().unwrap().username.as_deref() == Some("bob"));
    // And it goes on as Bob.
    service.pages.add_permits(1000);
    started.ask();
    until(|| pc.kept().contains("Made for bob") && !pc.kept().contains("alice"));
    drop(started);
    assert_eq!(pc.start(&Service::new("bob")).both(), ["Made for bob", "List of bob"]);
}

#[test]
fn another_sign_in_while_somebody_is_signed_in_ends_the_first_one() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    let started = pc.start(&Service::new("alice"));
    started.next(|e| matches!(e, Event::Seed(Query::Library(..), _)));
    started.0.send(Effect::Fetch(Query::Home(None)));
    started.0.sign_in_with_session(session("bob"));
    started.next(|e| matches!(e, Event::Answer(Query::Home(None), Err(Failure::SignedOut))));
    started.next(|e| matches!(e, Event::SignedOut));
    started.next(|e| matches!(e, Event::SignedIn));
    assert!(started.shown().is_empty() && !pc.file().exists());
}

#[test]
fn a_locked_session_shows_its_pages_when_it_is_unlocked_and_loses_nothing_before() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    until(|| pc.stored().unwrap().username.is_some());
    let service = Service::new("alice");
    let locked = || {
        pc.keys.1.store(true, SeqCst);
        let mut config = pc.config(&service);
        let live =
            gravify_api::LiveConfig { client_token_url: Some("http://127.0.0.1:9/".into()), ..Default::default() };
        config.backend = RuntimeBackend::Live {
            session: Box::new(SessionConfig { accounts_base: "http://127.0.0.1:9".into(), ..pc.session() }),
            live: Box::new(live),
        };
        let nowhere = || "http://127.0.0.1:9".to_owned();
        config.endpoints =
            EndpointConfig { api_partner_base: nowhere(), spclient_base: nowhere(), image_upload_base: nowhere() };
        Started(Runtime::start(config, || {}).unwrap())
    };
    let started = locked();
    assert!(matches!(started.0.events.recv_timeout(PATIENCE), Ok(Event::SignedIn)));
    started.both();
    assert!(pc.file().exists());
}

#[test]
fn an_emptied_cache_shows_nothing_and_fills_again() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    until(|| pc.stored().unwrap().username.is_some());
    let started = pc.start(&Service::new("alice"));
    started.next(|e| matches!(e, Event::Seed(Query::Library(..), _)));
    started.0.clear_startup_cache();
    until(|| !pc.file().exists());
    drop(started);
    assert!(pc.start(&Service::new("alice")).shown().is_empty());
    pc.use_as("alice");
    pc.start(&Service::new("alice")).both();
}

#[test]
fn a_choice_for_shuffle_is_there_at_the_next_start() {
    let pc = Computer::new();
    pc.sign_in("alice");
    let list = Uri::playlist("shuffled");
    let choose = |started: &Started| {
        started.0.send(Effect::Change(Change::ListShuffle { list: list.clone(), to: Shuffle::On }));
        started.next(|e| matches!(e, Event::Changed(_, Ok(None))));
    };
    for answer_is_late in [false, true] {
        let service = Service::new("alice");
        let started = pc.start(&service);
        service.account.add_permits(1000);
        started.0.send(Effect::Fetch(Query::Account));
        started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
        let ask = || {
            started.0.send(Effect::Fetch(Query::ListShuffles));
            service.pages.add_permits(1);
            started.next(|e| matches!(e, Event::Answer(Query::ListShuffles, Ok(_))));
        };
        ask();
        if answer_is_late {
            // It was asked for before the press, and says nothing about it.
            started.0.send(Effect::Fetch(Query::ListShuffles));
            choose(&started);
            service.pages.add_permits(1);
            started.next(|e| matches!(e, Event::Answer(Query::ListShuffles, Ok(_))));
        } else {
            choose(&started);
        }
        drop(started);
        let started = pc.start(&Service::new("alice"));
        let seed = started.next(|e| matches!(e, Event::Seed(Query::ListShuffles, _)));
        let Event::Seed(_, Answer::ListShuffles(all)) = seed else { unreachable!() };
        assert_eq!(all.first().map(|one| (&one.list, one.on)), Some((&list, Some(true))), "late: {answer_is_late}");
    }
}

/// Another program shares the session, and there Bob signs in while gravify runs as Alice.
#[test]
fn pages_are_not_kept_under_the_old_name_after_another_program_changed_the_session() {
    for bob in [true, false] {
        let who = if bob { "bob" } else { "alice" };
        let pc = Computer::new();
        pc.sign_in("alice");
        pc.use_as("alice");
        let service = Service::open("alice");
        let mut config = pc.config(&service);
        let manager = SessionManager::new(pc.session());
        config.backend = RuntimeBackend::Custom {
            transport: service.clone(),
            session: Some(manager.clone()),
            initial_signed_in: false,
        };
        let started = Started(Runtime::start(config, || {}).unwrap());
        started.0.send(Effect::Fetch(Query::Account));
        started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
        // From now on the server does not say who it is. This one notices the new tokens at its next refresh.
        service.account.forget_permits(usize::MAX >> 4);
        *service.who.lock().unwrap() = who.into();
        pc.sign_in(if bob { "bob" } else { "alice, new tokens" });
        pc.tokio.block_on(manager.load_session()).unwrap();
        let before = pc.kept();
        for _ in 0..2 {
            started.0.send(Effect::Fetch(Query::Home(None)));
            started.next(|e| matches!(e, Event::Answer(Query::Home(None), Ok(_))));
        }
        std::thread::sleep(A_WHILE);
        assert_eq!(pc.kept(), before, "nobody knows whose page this is");
        // It has asked by itself.
        service.account.add_permits(1000);
        started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_)) | Event::SignedOut));
        until(|| started.0.username().as_deref() == Some(who));
        started.0.send(Effect::Fetch(Query::Home(None)));
        until(|| pc.kept().contains(&format!("Made for {who}")) && pc.kept().contains("alice") != bob);
        until(|| pc.stored().unwrap().username.as_deref() == Some(who));
    }
}

#[test]
fn a_damaged_file_costs_only_the_first_picture() {
    for damage in ["", "{", "[]", "{\"format\":1}", "\u{0}\u{0}\u{0}"] {
        let pc = Computer::new();
        pc.sign_in("alice");
        pc.use_as("alice");
        until(|| pc.stored().unwrap().username.is_some());
        std::fs::write(pc.file(), damage).unwrap();
        assert!(pc.start(&Service::new("alice")).shown().is_empty());
        pc.use_as("alice");
        pc.start(&Service::new("alice")).both();
    }
}

/// gravify runs as Alice and nobody has asked for the account yet. The manager is the one that it uses.
fn running(pc: &Computer, service: &Arc<Service>) -> (Started, SessionManager) {
    let mut config = pc.config(service);
    let manager = SessionManager::new(pc.session());
    config.backend =
        RuntimeBackend::Custom { transport: service.clone(), session: Some(manager.clone()), initial_signed_in: false };
    (Started(Runtime::start(config, || {}).unwrap()), manager)
}

/// The server gives no name for the account that another program has put there.
#[test]
fn an_account_without_a_name_takes_nothing_over_from_the_last_one() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    let service = Service::open("alice");
    let (started, manager) = running(&pc, &service);
    started.0.send(Effect::Fetch(Query::Account));
    started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
    service.who.lock().unwrap().clear();
    pc.sign_in("nobody");
    pc.tokio.block_on(manager.load_session()).unwrap();
    started.0.send(Effect::Fetch(Query::Home(None)));
    started.next(|e| matches!(e, Event::SignedOut));
    started.next(|e| matches!(e, Event::SignedIn));
    assert_eq!(started.0.username(), None, "her name goes with no request of the other account");
    started.ask();
    for _ in 0..3 {
        started.next(|e| matches!(e, Event::Answer(_, Ok(_))));
    }
    std::thread::sleep(A_WHILE);
    assert!(!pc.file().exists(), "pages of nobody are not kept");
    assert_eq!(pc.stored().unwrap().username, None);
    drop(started);
    assert!(pc.start(&Service::new("")).shown().is_empty());
}

/// The answer belongs to the session before, and by now there is a third one.
#[test]
fn a_late_answer_does_not_name_the_session_of_somebody_else() {
    let pc = Computer::new();
    pc.sign_in("alice");
    pc.use_as("alice");
    let service = Service::new("bob");
    let (started, manager) = running(&pc, &service);
    started.0.send(Effect::Fetch(Query::Account));
    started.next(|e| matches!(e, Event::Seed(Query::Library(..), _)));
    pc.sign_in("carol");
    pc.tokio.block_on(manager.load_session()).unwrap();
    service.account.add_permits(2);
    started.next(|e| matches!(e, Event::SignedOut));
    started.next(|e| matches!(e, Event::SignedIn));
    std::thread::sleep(A_WHILE);
    let shown: Vec<_> = started.0.events.try_iter().collect();
    assert!(!shown.iter().any(|e| matches!(e, Event::Answer(Query::Account, Ok(_)))), "{shown:?}");
    assert_eq!(pc.stored().unwrap().username, None, "the name of Bob is in the session of Carol");
    assert_eq!(started.0.username(), None);
    *service.who.lock().unwrap() = "carol".into();
    service.account.add_permits(1000);
    until(|| pc.stored().unwrap().username.as_deref() == Some("carol"));
}

#[test]
fn the_file_of_the_first_picture_does_not_say_whose_it_is() {
    let pc = Computer::new();
    pc.sign_in("alice.the.account");
    let service = Service::open("alice.the.account");
    let started = pc.start(&service);
    // Without pages that have the name in a title.
    started.0.send(Effect::Fetch(Query::Account));
    started.next(|e| matches!(e, Event::Answer(Query::Account, Ok(_))));
    *service.who.lock().unwrap() = "you".into();
    started.0.send(Effect::Fetch(Query::Home(None)));
    until(|| pc.kept().contains("Made for you"));
    assert!(!pc.kept().contains("alice"), "{}", pc.kept());
}

/// Answers every request with the same status and counts them.
fn server(status: Arc<Mutex<&'static str>>, asked: Arc<AtomicUsize>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut request, mut part) = (Vec::new(), [0; 4096]);
            let whole = |request: &[u8]| {
                let text = String::from_utf8_lossy(request);
                let (head, body) = text.split_once("\r\n\r\n")?;
                let length = head.to_lowercase().split_once("content-length: ")?.1.lines().next()?.parse().ok()?;
                Some(body.len() >= length)
            };
            while whole(&request) != Some(true) {
                let n = stream.read(&mut part).unwrap();
                assert!(n > 0, "half a request");
                request.extend(&part[..n]);
            }
            asked.fetch_add(1, SeqCst);
            let body = r#"{"data":{"home":{"sectionContainer":{"sections":{"items":[]}}}}}"#;
            let head = format!("Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close", body.len());
            write!(stream, "HTTP/1.1 {}\r\n{head}\r\n\r\n{body}", status.lock().unwrap()).unwrap();
        }
    });
    address
}

/// The first question may be sent three times in a second. Whoever was refused then sends each further one once.
#[test]
fn what_fails_is_not_hammered() {
    let pc = Computer::new();
    pc.sign_in("alice");
    let (status, asked) = (Arc::new(Mutex::new("500 Broken")), Arc::new(AtomicUsize::new(0)));
    let address = server(status.clone(), asked.clone());
    let sessions = SessionManager::new(pc.session());
    let live = LiveConfig { client_token_url: None, max_rate_limit_retries: 0, ..Default::default() };
    let mut config = pc.config(&Service::new("alice"));
    config.endpoints.api_partner_base = address;
    config.backend = RuntimeBackend::Custom {
        transport: Arc::new(LiveTransport::new(live, Some(sessions.clone())).unwrap()),
        session: Some(sessions),
        initial_signed_in: false,
    };
    let started = Started(Runtime::start(config, || {}).unwrap());
    let ask = |query: &Query, says: &'static str| {
        *status.lock().unwrap() = says;
        asked.store(0, SeqCst);
        started.0.send(Effect::Fetch(query.clone()));
        let answer = started.next(|e| matches!(e, Event::Answer(q, _) if q == query));
        let Event::Answer(_, answer) = answer else { unreachable!() };
        (asked.load(SeqCst), answer.err())
    };
    let home = Query::Home(None);
    assert_eq!(ask(&home, "500 Broken"), (3, Some(Failure::Other)));
    for _ in 0..3 {
        assert_eq!(ask(&home, "500 Broken"), (1, Some(Failure::Other)));
    }
    assert_eq!(ask(&home, "200 OK"), (1, None));
    assert_eq!(ask(&home, "503 Busy"), (3, Some(Failure::Other)), "it had been fine again");
    assert_eq!(ask(&home, "200 OK"), (1, None));
    for _ in 0..2 {
        assert_eq!(ask(&home, "403 Forbidden"), (1, Some(Failure::Refused)));
    }
    assert_eq!(ask(&home, "200 OK"), (1, None));
    assert_eq!(ask(&home, "429 Slow down\r\nRetry-After: 1"), (1, Some(Failure::Busy(Some(1)))));
    // Not only Home: the app asks again by itself for everything that is missing on the screen.
    for query in [Query::Library(Default::default(), 0), Query::Artist(gravify_model::Uri::artist("a"))] {
        assert_eq!(ask(&query, "500 Broken").0, 3, "{query:?}");
        assert_eq!(ask(&query, "500 Broken").0, 1, "{query:?}");
        assert_eq!(ask(&query, "429 Slow down\r\nRetry-After: 0").0, 1, "{query:?}");
    }
}
