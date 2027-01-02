//! Versioned user settings in `%APPDATA%\gravify\settings.json` with unknown-field preservation,
//! atomic replacement, broken-file recovery, and 1-second write coalescing.

use gravify_api::proxy::{self, ProxyKind};
use gravify_state::settings::Password;
pub use gravify_state::settings::{
    AudioQuality, Autostart, Language, ProxyMode, ProxySettings, Settings, VolumeLevel, WindowPlacement,
    SETTINGS_VERSION,
};
use gravify_state::SavedPanels;
use serde::Deserialize;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

pub const DEFAULT_SAVE_DEBOUNCE: Duration = Duration::from_secs(1);

/// When a write that failed is tried again. Each time that fails too doubles it, up to the second one: a folder may be
/// closed for writing for good.
const AGAIN: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(300)];

/// The least and the most that Ctrl+- and Ctrl++ reach.
const MIN_ZOOM: u16 = 69;
const MAX_ZOOM: u16 = 207;

/// What a new installation looks like.
const FIRST_THEME: &str = "gravify";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn default_settings_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(roaming) = std::env::var_os("APPDATA") {
            return PathBuf::from(roaming).join("gravify").join("settings.json");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("gravify")
                .join("settings.json");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("gravify").join("settings.json");
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".config").join("gravify").join("settings.json");
    }
    PathBuf::from("settings.json")
}

#[derive(Clone, Debug)]
pub struct LoadedSettings {
    pub settings: Settings,
    /// Set when the existing file could not be parsed and was moved aside.
    pub broken_backup: Option<PathBuf>,
    /// Nobody was here before.
    pub first: bool,
    /// The file is there, but could be neither read nor moved aside. Nothing may be written over it.
    pub held: bool,
}

/// Disk operations stay in the runtime. The data and defaults belong to state.
pub trait SettingsFile {
    fn load(path: &Path) -> LoadedSettings;
    fn write_atomic(&self, path: &Path) -> std::io::Result<()>;
}

impl SettingsFile for Settings {
    /// Loads settings from `path`. Missing files return defaults; broken files are moved aside and never fail.
    fn load(path: &Path) -> LoadedSettings {
        let bytes = match read_patiently(path) {
            Ok(b) => b,
            Err(e) => {
                // A file that is there but cannot be read now would be overwritten by the first save.
                let there = e.kind() != std::io::ErrorKind::NotFound;
                let broken_backup = there.then(|| set_aside_broken(path)).flatten();
                let mut settings = Settings::default();
                let first = !there && !had_broken(path);
                if first {
                    // Somebody new. Whoever has settings keeps the theme they had, also if they never chose one.
                    settings.appearance.theme = FIRST_THEME.into();
                }
                let held = there && broken_backup.is_none();
                return LoadedSettings { settings, broken_backup, first, held };
            }
        };

        let Some(mut raw) = serde_json::from_slice::<Value>(&bytes).ok().filter(Value::is_object) else {
            let broken_backup = set_aside_broken(path);
            let held = broken_backup.is_none();
            return LoadedSettings { settings: Settings::default(), broken_backup, first: false, held };
        };
        let whole = Settings::deserialize(&raw).ok();
        let damaged = whole.is_none();
        let mut settings = whole.unwrap_or_else(|| mended(&raw));
        // SavedPanels belongs to the state crate and has no extension map.
        let known = serde_json::to_value(&settings.panels).unwrap_or_default();
        if let Some(fields) = raw.get_mut("panels").and_then(Value::as_object_mut) {
            settings.panel_extras =
                std::mem::take(fields).into_iter().filter(|(key, _)| known.get(key).is_none()).collect();
        }
        // With a zoom of 0 % nobody could ever set another one.
        settings.zoom_percent = settings.zoom_percent.clamp(MIN_ZOOM, MAX_ZOOM);
        if settings.version == 0 {
            settings.version = SETTINGS_VERSION;
        }
        let broken_backup = damaged.then(|| set_aside_broken(path)).flatten();
        let held = damaged && broken_backup.is_none();
        if damaged && !held {
            // Without it the next start would find no file, unless something is changed before.
            let _ = settings.write_atomic(path);
        }
        LoadedSettings { settings, broken_backup, first: false, held }
    }

    /// Writes settings atomically to `path`.
    fn write_atomic(&self, path: &Path) -> std::io::Result<()> {
        let mut value = serde_json::to_value(self)?;
        if let Some(panels) = value["panels"].as_object_mut() {
            panels.extend(self.panel_extras.clone());
        }
        let bytes =
            serde_json::to_vec_pretty(&value).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        write_file_atomic(path, &bytes)
    }
}

/// A virus scanner, a backup or a program that syncs folders can hold the file for a moment.
fn read_patiently(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut left = 10;
    loop {
        match fs::read(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && left > 0 => {
                left -= 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}

/// Everything of a file that can be read, value by value. Each one that cannot keeps its default. In a list only those
/// are missing of which nothing can be used.
fn mended(raw: &Value) -> Settings {
    fn fine(whole: &Value) -> bool {
        Settings::deserialize(whole).is_ok()
    }
    fn put(whole: &mut Value, at: &str, value: &Value) {
        let Some((parent, key)) = at.rsplit_once('/') else { return };
        let Some(fields) = whole.pointer_mut(parent).and_then(Value::as_object_mut) else { return };
        let before = fields.insert(key.to_owned(), value.clone());
        if fine(whole) {
            return;
        }
        // What is inside needs a place to stand in.
        let empty = match value {
            Value::Object(_) if before.is_none() => Some(Value::Object(Default::default())),
            Value::Array(_) => Some(Value::Array(Vec::new())),
            _ => None,
        };
        let stands = empty.is_some_and(|empty| {
            if let Some(place) = whole.pointer_mut(at) {
                *place = empty;
            }
            fine(whole)
        });
        if !stands {
            let Some(fields) = whole.pointer_mut(parent).and_then(Value::as_object_mut) else { return };
            match before {
                Some(before) => fields.insert(key.to_owned(), before),
                None => fields.remove(key),
            };
        } else if let Value::Array(items) = value {
            items.iter().for_each(|item| push(whole, at, item));
        }
        // One wrong value in it does not take the others along.
        for (name, value) in value.as_object().into_iter().flatten().filter(|(name, _)| !name.contains(['/', '~'])) {
            put(whole, &format!("{at}/{name}"), value);
        }
    }
    fn push(whole: &mut Value, at: &str, item: &Value) {
        let Some(items) = whole.pointer_mut(at).and_then(Value::as_array_mut) else { return };
        let place = format!("{at}/{}", items.len());
        items.push(item.clone());
        if fine(whole) {
            return;
        }
        let mut try_with = |new: Value| {
            if let Some(place) = whole.pointer_mut(&place) {
                *place = new;
            }
            fine(whole)
        };
        let fields = item.as_object();
        if fields.is_some() && try_with(Value::Object(Default::default())) {
            for (name, value) in fields.into_iter().flatten().filter(|(name, _)| !name.contains(['/', '~'])) {
                put(whole, &format!("{place}/{name}"), value);
            }
            return;
        }
        // It cannot do without some of its values, but perhaps without the wrong one.
        let without = |name: &String| {
            let mut rest = item.clone();
            rest.as_object_mut().map(|fields| fields.remove(name));
            rest
        };
        if !fields.is_some_and(|fields| fields.keys().any(|name| try_with(without(name)))) {
            whole.pointer_mut(at).and_then(Value::as_array_mut).map(Vec::pop);
        }
    }
    let mut whole = serde_json::to_value(Settings::default()).unwrap_or_default();
    for (name, value) in raw.as_object().into_iter().flatten().filter(|(name, _)| !name.contains(['/', '~'])) {
        put(&mut whole, &format!("/{name}"), value);
    }
    Settings::deserialize(&whole).unwrap_or_default()
}

/// The folder below the chosen one, so that nothing of ours ever lies between the user's own files. A folder that
/// is not there today, for example on a drive that was unplugged, is not used today.
pub(crate) fn chosen_cache_dir(chosen: &str) -> Option<PathBuf> {
    let dir = Path::new(chosen);
    let ours = dir.join("gravify");
    (dir.is_absolute() && dir.is_dir() && fs::create_dir_all(&ours).is_ok()).then_some(ours)
}

/// For somebody who needs the network before there is a runtime: the proxy that the settings in `path` ask for.
pub fn choose_proxy(path: &Path, settings: &ProxySettings) {
    proxy::choose(ProxyPassword::beside(path).with(settings));
}

/// Lies beside the settings, but not in them.
pub(crate) struct ProxyPassword {
    path: PathBuf,
    unsaved: Mutex<Option<Password>>,
    writing: Mutex<()>,
}

impl ProxyPassword {
    pub fn beside(settings: &Path) -> Self {
        Self {
            path: settings.with_file_name("proxy-password.json"),
            unsaved: Mutex::default(),
            writing: Mutex::default(),
        }
    }

    pub fn change(&self, to: Password) {
        *self.unsaved.lock().unwrap_or_else(|e| e.into_inner()) = Some(to);
    }

    /// Each key press changes it. Only the last one has to reach the disk.
    pub fn save(&self) {
        let _one = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let Some(password) = self.unsaved.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        if let Err(e) = proxy::write_password(&self.path, &password.0) {
            gravify_log::trouble!("runtime", "{e}");
        }
    }

    pub fn with(&self, settings: &ProxySettings) -> proxy::Proxy {
        let kind = match settings.mode {
            ProxyMode::AutoDetect => ProxyKind::System,
            ProxyMode::None => ProxyKind::Direct,
            ProxyMode::Http => ProxyKind::Http,
            ProxyMode::Socks4 => ProxyKind::Socks4,
            ProxyMode::Socks5 => ProxyKind::Socks5,
        };
        let password = match kind {
            ProxyKind::Http | ProxyKind::Socks5 => proxy::read_password(&self.path),
            _ => None,
        };
        proxy::Proxy {
            kind,
            host: settings.host.clone(),
            port: settings.port,
            username: settings.username.clone(),
            password: password.map(|p| p.to_string()).unwrap_or_default(),
        }
    }
}

/// Whether settings that could not be read were set aside here before: there is no file now, but nobody is new.
fn had_broken(path: &Path) -> bool {
    let (Some(folder), Some(stem)) = (path.parent(), path.file_name()) else { return false };
    let start = format!("{}.broken-", stem.to_string_lossy());
    fs::read_dir(folder).is_ok_and(|all| all.flatten().any(|e| e.file_name().to_string_lossy().starts_with(&start)))
}

fn set_aside_broken(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let stem = path.file_name()?.to_string_lossy();
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    for attempt in 0..100u32 {
        let name = if attempt == 0 { format!("{stem}.broken-{ts}") } else { format!("{stem}.broken-{ts}-{attempt}") };
        let target = parent.join(name);
        if !target.exists() && fs::rename(path, &target).is_ok() {
            return Some(target);
        }
    }
    None
}

pub(crate) fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_whole(path, bytes, true)
}

/// Never shows a half written file, but does not wait for the disk. For what can be downloaded again.
pub(crate) fn write_cache_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_whole(path, bytes, false)
}

fn write_whole(path: &Path, bytes: &[u8], durable: bool) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{file_name}.{}.{seq}.tmp", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
        if durable {
            f.sync_all()?;
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = atomic_replace(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

pub(crate) fn atomic_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
        let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let ok =
            unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(src, dst)
    }
}

enum WriterCmd {
    Dirty,
    Flush(oneshot::Sender<std::io::Result<()>>),
    Shutdown(oneshot::Sender<std::io::Result<()>>),
}

struct SharedSettings {
    current: RwLock<Settings>,
    dirty: Mutex<bool>,
    /// See [`LoadedSettings::held`].
    held: Mutex<bool>,
}

/// Manages in-memory [`Settings`] and coalesces disk writes over a debounce window (default 1 s).
pub struct SettingsStore {
    path: PathBuf,
    broken_backup: Option<PathBuf>,
    shared: Arc<SharedSettings>,
    tx: mpsc::UnboundedSender<WriterCmd>,
    handle: Handle,
}

/// What a new installation begins with. Whoever has settings keeps what stands in them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Beginning {
    /// What the system speaks. Without it that is English.
    pub language: Option<Language>,
    /// `spotify:` links open gravify. Not for a copy that leaves with its folder, they would lead nowhere then.
    pub links: bool,
}

impl SettingsStore {
    pub fn open(path: PathBuf, handle: Handle, debounce: Duration, new: Beginning) -> Self {
        let mut loaded = Settings::load(&path);
        if loaded.first {
            loaded.settings.language = new.language.map(|l| l.code().to_owned());
            loaded.settings.open_spotify_links = new.links;
        }
        let shared = Arc::new(SharedSettings {
            current: RwLock::new(loaded.settings),
            dirty: Mutex::new(false),
            held: Mutex::new(loaded.held),
        });
        let (tx, rx) = mpsc::unbounded_channel();
        let writer_path = path.clone();
        let writer_shared = shared.clone();
        handle.spawn(run_writer(writer_path, writer_shared, rx, debounce));
        Self { path, broken_backup: loaded.broken_backup, shared, tx, handle }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn broken_backup(&self) -> Option<&Path> {
        self.broken_backup.as_deref()
    }

    pub fn snapshot(&self) -> Settings {
        self.shared.current.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Always gives the folders of the moment, none while local files are switched off.
    pub fn local_folders(&self) -> crate::local::Folders {
        let shared = self.shared.clone();
        Arc::new(move || {
            let settings = shared.current.read().unwrap_or_else(|e| e.into_inner());
            let folders = settings.local_file_sources.iter().filter(|_| settings.show_local_files);
            folders.map(PathBuf::from).collect()
        })
    }

    /// Updates settings in memory and schedules a coalesced disk write.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) {
        {
            let mut guard = self.shared.current.write().unwrap_or_else(|e| e.into_inner());
            f(&mut guard);
        }
        {
            let mut dirty = self.shared.dirty.lock().unwrap_or_else(|e| e.into_inner());
            *dirty = true;
        }
        let _ = self.tx.send(WriterCmd::Dirty);
    }

    pub fn replace(&self, settings: Settings) {
        self.update(|s| *s = settings);
    }

    pub fn save_panels(&self, panels: SavedPanels) {
        self.update(|s| s.panels = panels);
    }

    /// Flushes any pending changes immediately.
    pub async fn flush(&self) -> std::io::Result<()> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(WriterCmd::Flush(tx)).is_err() {
            return flush_now(&self.path, &self.shared);
        }
        rx.await.unwrap_or_else(|_| flush_now(&self.path, &self.shared))
    }

    /// Flushes pending writes and stops the background writer task.
    pub async fn shutdown(&self) -> std::io::Result<()> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(WriterCmd::Shutdown(tx)).is_err() {
            return flush_now(&self.path, &self.shared);
        }
        rx.await.unwrap_or_else(|_| flush_now(&self.path, &self.shared))
    }

    /// Blocking flush suitable for synchronous shutdown / `Drop`.
    pub fn flush_blocking(&self) -> std::io::Result<()> {
        if Handle::try_current().is_ok() {
            return flush_now(&self.path, &self.shared);
        }
        self.handle.block_on(self.flush())
    }
}

fn flush_now(path: &Path, shared: &SharedSettings) -> std::io::Result<()> {
    let should_write = {
        let mut dirty = shared.dirty.lock().unwrap_or_else(|e| e.into_inner());
        let was = *dirty;
        *dirty = false;
        was
    };
    if !should_write {
        return Ok(());
    }
    let snapshot = shared.current.read().unwrap_or_else(|e| e.into_inner()).clone();
    let clear_the_way = || {
        let mut held = shared.held.lock().unwrap_or_else(|e| e.into_inner());
        if *held && path.exists() && set_aside_broken(path).is_none() {
            return Err(std::io::Error::other("the settings of the last time can be neither read nor moved"));
        }
        *held = false;
        Ok(())
    };
    if let Err(err) = clear_the_way().and_then(|()| snapshot.write_atomic(path)) {
        gravify_log::trouble!("runtime", "the settings were not written: {}", err.kind());
        let mut dirty = shared.dirty.lock().unwrap_or_else(|e| e.into_inner());
        *dirty = true;
        return Err(err);
    }
    Ok(())
}

async fn run_writer(
    path: PathBuf,
    shared: Arc<SharedSettings>,
    mut rx: mpsc::UnboundedReceiver<WriterCmd>,
    debounce: Duration,
) {
    let mut deadline = None;
    let mut pause = AGAIN[0];
    let mut next = |written: bool| {
        let wait = pause;
        pause = if written { AGAIN[0] } else { (wait * 2).min(AGAIN[1]) };
        (!written).then(|| tokio::time::Instant::now() + wait)
    };
    loop {
        let cmd = match deadline {
            Some(at) => match tokio::time::timeout_at(at, rx.recv()).await {
                Ok(cmd) => cmd,
                Err(_) => {
                    // Whoever holds the file lets go of it some time.
                    let written = flush_in_background(path.clone(), shared.clone()).await.is_ok();
                    deadline = next(written);
                    continue;
                }
            },
            None => rx.recv().await,
        };
        match cmd {
            Some(WriterCmd::Dirty) => {
                deadline.get_or_insert_with(|| tokio::time::Instant::now() + debounce);
            }
            Some(WriterCmd::Flush(reply)) => {
                let done = flush_in_background(path.clone(), shared.clone()).await;
                deadline = next(done.is_ok());
                let _ = reply.send(done);
            }
            Some(WriterCmd::Shutdown(reply)) => {
                let _ = reply.send(flush_in_background(path, shared).await);
                break;
            }
            None => {
                let _ = flush_in_background(path, shared).await;
                break;
            }
        }
    }
}

async fn flush_in_background(path: PathBuf, shared: Arc<SharedSettings>) -> std::io::Result<()> {
    tokio::task::spawn_blocking(move || flush_now(&path, &shared)).await.map_err(std::io::Error::other)?
}
