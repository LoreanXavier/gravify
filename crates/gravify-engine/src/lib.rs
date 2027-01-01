//! Playback behind our own interface. The only crate that may name a `rustify_*` crate.
//!
//! [`queue`] knows the order, [`core`] decides, [`deck`] makes sound, [`engine`] connects them to the rest of the app.
//! [`connect`] shares playback with the other devices.
//! Both decks are compiled in: [`borrowed`] stays the default, and `GRAVIFY_ENGINE=own` starts [`own`].

pub mod borrowed;
pub mod connect;
pub mod core;
pub mod deck;
pub mod engine;
mod formats;
pub mod loader;
pub mod local;
pub mod mix;
#[cfg(windows)]
mod outputs;
pub mod own;
mod own_mix;
pub mod plays;
pub mod queue;
mod said;
pub mod service;
mod session;
mod songs;
mod source;
pub mod together;

pub use crate::core::{Options, Saved, Songs};
pub use deck::Playback;
pub use engine::{Engine, Source};
pub use session::Session;
pub use songs::clear_songs;
pub use source::ApiSource;

use gravify_api::{SessionManager, SpotifyClient};
use gravify_model::{PlaylistItem, Track, Uri};
use gravify_state::settings::Output;
use gravify_state::Event;
use std::path::PathBuf;
use std::sync::Arc;

/// The songs on this PC that the settings allow. Each of these may read folders, so they are asked on threads that have
/// time.
pub trait LocalFiles: Send + Sync {
    fn all(&self) -> Vec<PlaylistItem>;
    /// Where a song with a `spotify:local:` address lies.
    fn find(&self, uri: &Uri) -> Option<PathBuf>;
    /// The songs that are there, each with the address that was asked for. All at once, so that the folders are read
    /// once for those that are not.
    fn about(&self, uris: &[Uri]) -> Vec<(Uri, Track)>;
    /// Those among Liked Songs that can be played, in their order, each with the number of Spotify's songs before it.
    /// This one does not hold up its thread.
    fn saved(&self) -> engine::Answer<Vec<(Uri, usize)>> {
        Box::pin(std::future::ready(None))
    }
    /// A file of somebody else can be heard for a while, or not any more (`None`). Answers what its tags say. Its cover can
    /// be asked for as long as it is there.
    fn lend(&self, _song: &Uri, _file: Option<&std::path::Path>) -> Option<Track> {
        None
    }
}

/// For who has none.
impl LocalFiles for () {
    fn all(&self) -> Vec<PlaylistItem> {
        Vec::new()
    }
    fn find(&self, _: &Uri) -> Option<PathBuf> {
        None
    }
    fn about(&self, _: &[Uri]) -> Vec<(Uri, Track)> {
        Vec::new()
    }
}

/// What the player needs from the app.
pub struct Setup {
    pub session: SessionManager,
    pub client: SpotifyClient,
    pub tokio: tokio::runtime::Handle,
    pub username: Option<String>,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub cache_bytes: u64,
    pub volume: f32,
    /// Where the id of this device is kept. `None` keeps the player away from Connect.
    pub device_dir: Option<PathBuf>,
    /// From the first moment on, so that Connect never hears anything else.
    pub private_session: bool,
    /// Whether friends may see what is heard here.
    pub share_activity: bool,
    pub local_files: Arc<dyn LocalFiles>,
    /// The way to the others in a Jam who use gravify. It is opened only after [`Engine::together`]. `None`: never.
    pub together: Option<together::Open>,
}

#[derive(Debug)]
pub struct SetupError {
    pub text: String,
    /// There is no sound output, or no server for it.
    pub no_output: bool,
}

impl SetupError {
    fn other(e: impl std::fmt::Display) -> Self {
        Self { text: e.to_string(), no_output: false }
    }
}

impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the player could not be started: {}", self.text)
    }
}

impl std::error::Error for SetupError {}

/// Returns true when the environment asks for our own audio engine (`GRAVIFY_ENGINE=own`).
pub fn wants_own_engine() -> bool {
    env_wants_own(std::env::var("GRAVIFY_ENGINE").ok().as_deref())
}

fn env_wants_own(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("own"))
}

/// Starts playback using the borrowed deck by default, or our own deck when `GRAVIFY_ENGINE=own`.
pub fn start(setup: Setup, tell: impl Fn(Event) + Send + 'static) -> Result<Engine, SetupError> {
    if wants_own_engine() {
        start_own(setup, tell)
    } else {
        start_borrowed(setup, tell)
    }
}

/// Starts playback through our own audio engine (`OwnDeck`) and our own loader.
pub fn start_own(setup: Setup, tell: impl Fn(Event) + Send + 'static) -> Result<Engine, SetupError> {
    // The license is still asked for with the borrowed client, which needs the same proxy.
    borrowed::use_proxy(&setup.data_dir, gravify_api::proxy::chosen());
    let volume = setup.volume.clamp(0.0, 1.0);
    let (connect, plays) = connection(&setup, volume);
    let device_id =
        connect.as_ref().map(|c| c.me.id.to_string()).unwrap_or_else(|| connect::publish::device_id(&setup.data_dir));
    let requests = gravify_api::SongRequests::new(Arc::new(setup.session.clone()), &device_id, Default::default())
        .map_err(SetupError::other)?;
    let account = setup.username.clone();
    let session = rustify_core::AuthSession::from_source(None, Arc::new(source::Tokens(setup.session)));
    let license = loader::BorrowedLicense::new(&session, &device_id);
    let (dir, limit) = (setup.cache_dir.clone(), setup.cache_bytes);
    let loader = loader::Loader::new(requests, license, dir, limit, account.as_deref());
    loader.warm_up(&setup.tokio);
    let service_shelf = Arc::new(service::Service::new(Arc::new(loader)));
    let hosted = own::Hosted {
        offers: Arc::new(setup.client.clone()),
        http: gravify_api::proxy::client().pool_max_idle_per_host(2).build().map_err(SetupError::other)?,
        // Without a place on the disk it plays from memory.
        cache: gravify_audio::Cache::new(setup.cache_dir.join("files"), setup.cache_bytes).ok(),
        tuning: Default::default(),
    };
    let slot = Arc::new(std::sync::OnceLock::<engine::Waker>::new());
    let owner = slot.clone();
    let wake = move || {
        if let Some(waker) = slot.get() {
            waker.wake();
        }
    };
    // The output has something to tell as well, on a thread of its own.
    let tell = Arc::new(std::sync::Mutex::new(tell));
    let told = tell.clone();
    let tell = move |event| told.lock().unwrap_or_else(|e| e.into_inner())(event);
    let (local_files, together) = sharing(setup.together, setup.local_files, &setup.cache_dir);
    let mut shelves: Vec<Arc<dyn own::Shelf>> =
        vec![Arc::new(local::LocalFiles::default()), Arc::new(hosted), service_shelf];
    if let Some(together) = &together {
        shelves.insert(0, Arc::new(together::CopyShelf(together.copies.clone())));
    }
    let silent = std::cell::Cell::new(false);
    let output = |feed| output(feed, tell.clone()).inspect_err(|_| silent.set(true));
    let rate = gravify_audio::Silent::RATE;
    let deck = own::OwnDeck::try_new(shelves, setup.tokio.clone(), volume, rate, output, wake)
        .map_err(|e| SetupError { no_output: silent.get(), ..SetupError::other(e) })?;
    let meter = deck.player().meter();
    let (beat, stage) = (deck.player().beat(), deck.player().stage());
    let deck = move |waker| {
        let _ = owner.set(waker);
        deck
    };
    let source = source::Everything { api: ApiSource(setup.client), local: local_files };
    let mut engine = Engine::start_together(Arc::new(source), setup.tokio, deck, connect, plays, together, tell)
        .map_err(SetupError::other)?;
    engine.ear = Some(Box::new(meter));
    engine.beat = Some(Box::new(move |asks| match asks {
        Some(hint) => beat(hint),
        None => {
            stage.leave();
            None
        }
    }));
    Ok(engine)
}

/// The songs on this PC, and with the channel also those that somebody in the Jam lends us.
fn sharing(
    open: Option<together::Open>,
    own: Arc<dyn LocalFiles>,
    cache: &std::path::Path,
) -> (Arc<dyn LocalFiles>, Option<together::Setup>) {
    let Some(open) = open else { return (own, None) };
    let setup = together::Setup::new(open, together::Copies::new(cache.join("jam"), own));
    (setup.copies.clone(), Some(setup))
}

type Sink = (Box<dyn gravify_audio::Output>, Option<gravify_audio::device::Selector>);

#[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(feature = "silent")))]
fn output(feed: gravify_audio::ring::Feed, tell: impl Fn(Event) + Send + 'static) -> std::io::Result<Sink> {
    let tell = move |found: Vec<gravify_audio::device::Found>| {
        let found = found.into_iter();
        let output = |d: gravify_audio::device::Found| {
            named(Output { id: d.id, name: d.name, available: d.available, usual: d.usual, ..Default::default() })
        };
        tell(Event::Outputs(found.map(output).collect()));
    };
    let (output, selector) =
        gravify_audio::device::start(feed, Default::default(), tell).map_err(|e| std::io::Error::other(e.0))?;
    Ok((output, Some(selector)))
}

#[cfg(any(not(any(windows, target_os = "linux", target_os = "macos")), feature = "silent"))]
fn output(feed: gravify_audio::ring::Feed, _: impl Fn(Event) + Send + 'static) -> std::io::Result<Sink> {
    Ok((gravify_audio::Silent::start(feed), None))
}

/// Looks a second time when there was nothing. While Linux sets up a device its server names none at all, and after a
/// start or a wake-up the devices can come a little later.
fn twice<T>(look: impl Fn() -> Vec<T>, pause: std::time::Duration) -> Vec<T> {
    let found = look();
    if !found.is_empty() {
        return found;
    }
    std::thread::sleep(pause);
    look()
}

/// Adds how the output is connected, where the system says it.
fn named(output: Output) -> Output {
    #[cfg(windows)]
    let (link, headphones) = outputs::link(&output.id);
    #[cfg(not(windows))]
    let (link, headphones) = Default::default();
    Output { link, headphones, ..output }
}

/// How this device shows itself to the others, and how it tells what was heard here.
fn connection(setup: &Setup, volume: f32) -> (Option<connect::Connect>, Option<plays::Setup>) {
    use connect::publish::{describe, device_id, device_name, wire_volume};
    let Some(folder) = &setup.device_dir else { return (None, None) };
    let id = device_id(folder);
    let name = device_name(std::env::var("COMPUTERNAME").ok().as_deref());
    let private = setup.private_session;
    let me = connect::cluster::Info { volume: wire_volume(volume), private, ..describe(&id, &name) };
    let net = connect::net::LiveNet { session: setup.session.clone(), client: setup.client.clone() };
    let connect = connect::Connect { net: Arc::new(net), me, rhythm: Default::default() };
    let plays = plays::Setup {
        sink: Arc::new(setup.client.clone()),
        folder: Some(setup.data_dir.clone()),
        username: setup.username.clone(),
        device_id: id,
        private,
        share: setup.share_activity,
    };
    (Some(connect), Some(plays))
}

/// Starts playback through the borrowed engine (the default).
pub fn start_borrowed(setup: Setup, tell: impl Fn(Event) + Send + 'static) -> Result<Engine, SetupError> {
    #[cfg(feature = "silent")]
    rustify_audio::set_silent_output(true);

    borrowed::use_proxy(&setup.data_dir, gravify_api::proxy::chosen());
    let volume = setup.volume.clamp(0.0, 1.0);
    let (connect, plays) = connection(&setup, volume);
    let device_id =
        connect.as_ref().map(|c| c.me.id.to_string()).unwrap_or_else(|| connect::publish::device_id(&setup.data_dir));
    let (local_files, together) = sharing(setup.together, setup.local_files, &setup.cache_dir);
    let source = Arc::new(source::Everything { api: ApiSource(setup.client), local: local_files.clone() });
    let tokens = Arc::new(source::Tokens(setup.session));
    let session = rustify_core::AuthSession::from_source(setup.username, tokens);
    let cache = rustify_core::AudioCache::new(setup.cache_dir, setup.cache_bytes);
    let tell = Arc::new(std::sync::Mutex::new(tell));
    let told = tell.clone();
    let devices = move || {
        let tell = told.clone();
        // Windows can take its time to answer.
        std::thread::spawn(move || {
            let usual = rustify_audio::Player::usual_output();
            let output = |(id, name)| {
                let usual = usual.as_ref() == Some(&id);
                named(Output { usual, id, name, available: true, ..Default::default() })
            };
            let found = twice(rustify_audio::Player::outputs, std::time::Duration::from_secs(1));
            let found = found.into_iter().map(output).collect();
            tell.lock().unwrap_or_else(|e| e.into_inner())(Event::Outputs(found));
        });
    };
    let heard = Arc::new(std::sync::OnceLock::<rustify_player::Player>::new());
    let (slot, same) = (heard.clone(), heard.clone());
    let copies = together.as_ref().map(|t| t.copies.clone());
    let deck = move |waker: engine::Waker| {
        let files = Arc::new(move |uri: &str| {
            let uri = Uri::from_api(uri)?;
            match &copies {
                Some(copies) => copies.open(&uri),
                None => local_files.find(&uri).map(rustify_player::Found::Here),
            }
        });
        let player = rustify_player::Player::spawn(session, cache.clone(), device_id, files);
        let _ = slot.set(player.clone());
        let ack = player.clone();
        player.on_playback_change(move || {
            ack.acknowledge_playback_change();
            waker.wake();
        });
        borrowed::BorrowedDeck::new(player, cache, volume, devices)
    };
    let tell = move |event| tell.lock().unwrap_or_else(|e| e.into_inner())(event);
    let mut engine =
        Engine::start_together(source, setup.tokio, deck, connect, plays, together, tell).map_err(SetupError::other)?;
    engine.ear = Some(Box::new(move || heard.get().map_or(0., |p| p.equalizer().output_level())));
    engine.beat = Some(Box::new(move |asks| {
        let stage = &same.get()?.equalizer().beat;
        match asks {
            Some(hint) => {
                stage.ask(hint);
                stage.heard()
            }
            None => {
                stage.leave();
                None
            }
        }
    }));
    Ok(engine)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_api::{LiveConfig, LiveTransport, SessionConfig, LAB_MUTEX_NAME};

    #[test]
    fn a_device_that_is_being_set_up_is_no_missing_output() {
        let looks = std::cell::Cell::new(0);
        let look = |there_at: usize| {
            looks.set(0);
            let list = || {
                looks.set(looks.get() + 1);
                vec!["Speakers"; usize::from(looks.get() >= there_at)]
            };
            (twice(list, std::time::Duration::ZERO).len(), looks.get())
        };
        assert_eq!([look(1), look(2), look(3)], [(1, 1), (1, 2), (0, 2)]);
    }

    #[test]
    fn gravify_engine_env_selects_own_only_when_explicitly_set() {
        assert!(!env_wants_own(None));
        assert!(!env_wants_own(Some("")));
        assert!(!env_wants_own(Some("borrowed")));
        assert!(!env_wants_own(Some("1")));
        assert!(env_wants_own(Some("own")));
        assert!(env_wants_own(Some("OWN")));
        assert!(env_wants_own(Some(" own ")));
    }

    #[tokio::test]
    async fn connect_and_the_plays_know_of_a_private_session_before_anything_is_sent() {
        let folder = tempfile::tempdir().unwrap();
        let session = SessionManager::new(SessionConfig::new(folder.path(), LAB_MUTEX_NAME));
        let transport = LiveTransport::new(LiveConfig::default(), None).unwrap();
        for private in [true, false] {
            let setup = Setup {
                session: session.clone(),
                client: SpotifyClient::new(Arc::new(transport.clone())),
                tokio: tokio::runtime::Handle::current(),
                username: None,
                data_dir: folder.path().into(),
                cache_dir: folder.path().into(),
                cache_bytes: 0,
                volume: 1.0,
                device_dir: Some(folder.path().into()),
                private_session: private,
                share_activity: !private,
                local_files: Arc::new(()),
                together: None,
            };
            let (connect, plays) = connection(&setup, 1.0);
            let (connect, plays) = (connect.unwrap(), plays.unwrap());
            assert_eq!((connect.me.private, plays.private, plays.share), (private, private, !private));
        }
    }
}
