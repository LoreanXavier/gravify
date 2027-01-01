//! Picture fetching, crash-safe LRU disk caching, bounded decoding (JPEG, PNG, WebP),
//! `object-fit: cover` cropping, and high-quality sRGB scaling.
//!
//! Decoded pixel buffers are handed directly to the caller and never retained in memory.

use crate::gate::{host_key, parse_retry_after, HostGate};
use crate::settings::write_cache_file;
use base64::Engine;
use gravify_state::{Picture, PictureAnswer, PictureRequest};
use image::{ImageReader, Limits};
use percent_encoding::percent_decode_str;
use ring::digest::{digest, SHA256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::future::Future;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio::sync::{watch, Notify, Semaphore};
use url::Url;

pub const DEFAULT_CACHE_LIMIT_BYTES: u64 = 256 * 1024 * 1024;
pub const DEFAULT_MAX_DOWNLOAD_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_MAX_IMAGE_DIM: u32 = 4096;
pub const DEFAULT_MAX_DECODED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_LOW_PRIORITY_QUEUED: usize = 256;
const MAX_PREFETCH_QUEUED: usize = 512;
const MAX_PREFETCH_IN_FLIGHT: usize = 4;
/// How often a picture is asked for again after the server said that there are too many requests.
const BUSY_TRIES: u32 = 4;
/// How often a picture is asked for again after its connection failed, was cut or fell silent.
const LOST_TRIES: u32 = 3;
/// The pause of a server that cannot be reached doubles this many times.
const MOST_DOUBLINGS: u32 = 6;
/// And this many times for a picture that somebody has just come to.
const MOST_EARLY_DOUBLINGS: u32 = 2;
/// So many servers may say nothing at the same time without taking the places of the next one.
const SILENT_SERVERS: usize = 3;

pub fn default_picture_cache_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("gravify").join("cache").join("pictures");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Caches").join("gravify").join("pictures");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(xdg).join("gravify").join("pictures");
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".cache").join("gravify").join("pictures");
    }
    PathBuf::from("picture-cache")
}

#[derive(Clone, Debug)]
pub struct PictureConfig {
    pub cache_dir: PathBuf,
    pub max_cache_bytes: u64,
    pub max_download_bytes: usize,
    pub max_image_dim: u32,
    pub max_decoded_bytes: u64,
    /// How many pictures may be read from the disk or taken apart at a time.
    pub workers: usize,
    /// How many may be downloaded at a time from one server. These wait for the network and must not hold up what is on
    /// the disk.
    pub downloads: usize,
    /// So many more for other servers, so that one that says nothing never has all places. When those are taken, too, a
    /// server with fewer than this still gets some.
    pub spare_downloads: usize,
    pub max_concurrent_decodes: usize,
    /// For a clip as a whole. Pictures have no such limit: a slow line that still delivers is not cut off.
    pub request_timeout: Duration,
    /// When nothing at all comes from a server for this long, its downloads are given up and asked for again. It has to
    /// be longer than a thin line needs for the connection and for the first pieces of a dozen covers.
    pub silence: Duration,
    /// Before a lost picture is asked for again, and before a server that cannot be reached is tried again. Doubles
    /// each time. After the connection came back, what hangs on the old one has as long to go on.
    pub retry_pause: Duration,
    /// How long pictures wait for a server that cannot be reached.
    pub patience: Duration,
    /// Makes the connections instead of the usual client.
    pub http: Option<fn() -> reqwest::Client>,
}

impl Default for PictureConfig {
    fn default() -> Self {
        let decodes = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(4, 8));
        Self {
            cache_dir: default_picture_cache_dir(),
            max_cache_bytes: DEFAULT_CACHE_LIMIT_BYTES,
            max_download_bytes: DEFAULT_MAX_DOWNLOAD_BYTES,
            max_image_dim: DEFAULT_MAX_IMAGE_DIM,
            max_decoded_bytes: DEFAULT_MAX_DECODED_BYTES,
            workers: 6,
            downloads: 12,
            spare_downloads: 4,
            max_concurrent_decodes: decodes,
            request_timeout: Duration::from_secs(20),
            silence: Duration::from_secs(10),
            retry_pause: Duration::from_secs(1),
            patience: Duration::from_secs(300),
            http: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PicturePriority {
    Low = 0,
    Normal = 1,
    High = 2,
}

#[derive(Clone, Copy, Debug)]
struct CacheEntry {
    size: u64,
    used_seq: u64,
}

/// Crash-safe LRU disk cache for raw encoded picture bytes.
pub struct DiskCache {
    dir: PathBuf,
    state: Mutex<DiskCacheState>,
}

struct DiskCacheState {
    max_bytes: u64,
    entries: HashMap<String, CacheEntry>,
    total_bytes: u64,
    next_seq: u64,
    /// Used since the start, and marked on the disk as recently used.
    touched: HashSet<String>,
}

fn is_cache_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit())
}

fn is_partial(name: &str) -> bool {
    let Some((key, suffix)) = name.split_once(".img.") else { return false };
    let mut parts = suffix.split('.');
    is_cache_key(key)
        && parts.next().is_some_and(|s| s.parse::<u32>().is_ok())
        && parts.next().is_some_and(|s| s.parse::<u64>().is_ok())
        && parts.next() == Some("tmp")
        && parts.next().is_none()
}

fn read_limited(path: &std::path::Path, limit: u64) -> Option<Vec<u8>> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut data = Vec::with_capacity(usize::try_from(meta.len()).ok()?);
    file.take(limit.saturating_add(1)).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= limit).then_some(data)
}

impl DiskCache {
    pub fn open(dir: PathBuf, max_bytes: u64) -> Self {
        let _ = fs::create_dir_all(&dir);
        let mut found: Vec<(String, u64, SystemTime)> = Vec::new();

        if let Ok(read_dir) = fs::read_dir(&dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if is_partial(name) {
                    // Leftover from a killed write; safe to discard.
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if let Some(key) = name.strip_suffix(".img").filter(|k| is_cache_key(k)) {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                            found.push((key.to_string(), meta.len(), mtime));
                        }
                    }
                }
            }
        }

        found.sort_by_key(|(_, _, mtime)| *mtime);
        let mut entries = HashMap::with_capacity(found.len());
        let mut total_bytes = 0u64;
        let mut next_seq = 1u64;
        for (key, size, _) in found {
            entries.insert(key, CacheEntry { size, used_seq: next_seq });
            total_bytes = total_bytes.saturating_add(size);
            next_seq += 1;
        }

        let cache = Self {
            dir,
            state: Mutex::new(DiskCacheState { max_bytes, entries, total_bytes, next_seq, touched: HashSet::new() }),
        };
        cache.shrink(&mut cache.state.lock().unwrap_or_else(|e| e.into_inner()));
        cache
    }

    pub fn key_for_url(url: &str) -> String {
        hex::encode(digest(&SHA256, url.as_bytes()).as_ref())
    }

    fn path_for(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.img"))
    }

    /// O(1) in-memory presence check (no disk I/O).
    pub fn contains(&self, key: &str) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).entries.contains_key(key)
    }

    pub fn max_bytes(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).max_bytes
    }

    pub fn set_max_bytes(&self, max_bytes: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.max_bytes = max_bytes;
        self.shrink(&mut state);
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let limit = self.max_bytes();
        self.get_limited(key, limit)
    }

    /// The disk is never waited for while others are kept out.
    fn get_limited(&self, key: &str, limit: u64) -> Option<Vec<u8>> {
        let (bytes, touch) = self.get_limited_deferred_touch(key, limit)?;
        if let Some(path) = touch {
            touch_mtime(&path);
        }
        Some(bytes)
    }

    /// Reads cached bytes without synchronously opening the file a second time for mtime update.
    fn get_limited_deferred_touch(&self, key: &str, limit: u64) -> Option<(Vec<u8>, Option<PathBuf>)> {
        let first = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let seq = state.next_seq;
            state.entries.get_mut(key)?.used_seq = seq;
            state.next_seq += 1;
            state.touched.insert(key.to_string())
        };
        let path = self.path_for(key);
        let bytes = read_limited(&path, limit)?;
        Some((bytes, first.then_some(path)))
    }

    pub fn put(&self, key: &str, bytes: &[u8]) {
        let size = bytes.len() as u64;
        if !is_cache_key(key) || size == 0 || size > self.max_bytes() {
            return;
        }
        if write_cache_file(&self.path_for(key), bytes).is_err() {
            return;
        }
        self.enter(key, size);
    }

    /// Counts a file that has been written.
    fn enter(&self, key: &str, size: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Files are only deleted under the lock. This one may be gone since it was written.
        if !self.path_for(key).is_file() {
            return;
        }
        let seq = state.next_seq;
        state.next_seq += 1;
        if let Some(prev) = state.entries.insert(key.to_string(), CacheEntry { size, used_seq: seq }) {
            state.total_bytes = state.total_bytes.saturating_sub(prev.size);
        }
        state.total_bytes = state.total_bytes.saturating_add(size);
        self.evict_excess(&mut state);
    }

    pub fn remove(&self, key: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = state.entries.remove(key) {
            let _ = fs::remove_file(self.path_for(key));
            state.total_bytes = state.total_bytes.saturating_sub(old.size);
        }
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // What cannot be deleted now stays known and is counted.
        state.entries.retain(|key, _| match fs::remove_file(self.path_for(key)) {
            Ok(()) => false,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        });
        state.total_bytes = state.entries.values().map(|e| e.size).sum();
    }

    pub fn total_bytes(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).total_bytes
    }

    pub fn len(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The same as [`Self::evict_excess`] when thousands have to go.
    fn shrink(&self, state: &mut DiskCacheState) {
        if state.total_bytes <= state.max_bytes {
            return;
        }
        let mut oldest: Vec<_> = state.entries.iter().map(|(key, e)| (e.used_seq, key.clone())).collect();
        oldest.sort_unstable();
        for (_, key) in oldest {
            if state.total_bytes <= state.max_bytes {
                break;
            }
            let _ = fs::remove_file(self.path_for(&key));
            if let Some(old) = state.entries.remove(&key) {
                state.total_bytes = state.total_bytes.saturating_sub(old.size);
            }
        }
    }

    fn evict_excess(&self, state: &mut DiskCacheState) {
        while state.total_bytes > state.max_bytes {
            let Some((key, _)) = state.entries.iter().min_by_key(|(_, e)| e.used_seq) else { break };
            let key = key.clone();
            let _ = fs::remove_file(self.path_for(&key));
            if let Some(old) = state.entries.remove(&key) {
                state.total_bytes = state.total_bytes.saturating_sub(old.size);
            }
        }
    }
}

fn touch_mtime(path: &std::path::Path) {
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

struct QueuedItem {
    priority: PicturePriority,
    epoch: u64,
    order: u64,
    stage: Stage,
    /// Optional small preview (e.g. 64 px) decoded/downloaded ONLY if the target misses the disk cache.
    preview: Option<PictureRequest>,
    /// Known once it has to be downloaded.
    way: Option<Way>,
}

/// Where a picture is downloaded from, and how that went so far.
#[derive(Clone, Copy)]
struct Way {
    server: usize,
    /// Since when somebody has been waiting for it.
    since: Instant,
    /// How often it was lost while the server was there.
    tries: u32,
    /// After a loss it waits until then.
    pause: Option<Instant>,
}

/// A picture that is not on the disk goes through the queue a second time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Look,
    Download,
}

enum Found {
    Picture(Option<Picture>),
    /// It has to be downloaded.
    Missing,
    /// It may come when it is asked for again.
    Lost,
}

enum DownloadJob {
    Ui(PictureRequest, QueuedItem, Option<Turn>),
    Prefetch(Ahead, Turn),
}

/// One server that pictures come from. How many downloads it gets is decided here, before one of them takes a place.
struct Server {
    name: Box<str>,
    http: reqwest::Client,
    heard: Arc<Heard>,
    active: usize,
    /// The last time a download was answered to the end.
    done: Option<Instant>,
    trouble: Option<Trouble>,
}

/// Nothing came through any more. Until something does, one download at a time tries it, and one more when somebody comes
/// to pictures that were not there at the last try.
struct Trouble {
    since: Instant,
    last: Instant,
    /// What was lost then.
    by: Arc<str>,
    step: u32,
    until: Instant,
    /// Tries that are under way, and when the last one began.
    trying: usize,
    tried: Instant,
}

/// A file for the disk only.
struct Ahead {
    url: Arc<str>,
    server: usize,
    since: Instant,
}

/// What all downloads from a server know of each other. On a slow line one of them may wait long for its turn.
struct Heard {
    start: Instant,
    last_ms: AtomicU64,
    /// The highest number of a download that is complete.
    done: AtomicU64,
    /// There is another connection now. What still comes over this one may go on.
    left: AtomicBool,
    leaving: Notify,
}

impl Heard {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            last_ms: AtomicU64::new(0),
            done: AtomicU64::new(0),
            left: AtomicBool::new(false),
            leaving: Notify::new(),
        })
    }

    fn leave(&self) {
        self.left.store(true, Ordering::Release);
        self.leaving.notify_waiters();
    }

    fn something(&self) {
        self.last_ms.fetch_max(self.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    fn last(&self) -> Instant {
        self.start + Duration::from_millis(self.last_ms.load(Ordering::Relaxed))
    }

    /// Waits for the next sign of life of one download, which last had one at `last`. `grace` counts in place of
    /// `silence` when there is another connection.
    async fn wait<T>(
        &self,
        number: u64,
        last: &mut Instant,
        (silence, grace): (Duration, Duration),
        next: impl Future<Output = reqwest::Result<T>>,
    ) -> Result<T, Missed> {
        tokio::pin!(next);
        loop {
            let leaving = self.leaving.notified();
            tokio::pin!(leaving);
            leaving.as_mut().enable();
            let left = self.left.load(Ordering::Acquire);
            let silence = if left { silence.min(grace) } else { silence };
            // Others that began later are complete. It is this one that hangs.
            let overtaken = self.done.load(Ordering::Relaxed) > number;
            let alone = overtaken.then(|| *last + silence * 3);
            let all = self.last().max(*last) + silence;
            let end = alone.map_or(all, |alone| alone.min(all));
            let out = tokio::select! {
                biased;
                out = tokio::time::timeout_at(end.into(), &mut next) => out,
                () = leaving, if !left => continue,
            };
            if let Ok(out) = out {
                let out = out.map_err(|_| Missed::Cut)?;
                *last = Instant::now();
                self.something();
                return Ok(out);
            }
            if self.last().max(*last).elapsed() >= silence {
                return Err(Missed::Silent);
            }
            if alone.is_some_and(|end| end <= Instant::now()) {
                return Err(Missed::Cut);
            }
        }
    }
}

/// The place that a download has at its server.
struct Turn {
    server: usize,
    number: u64,
    began: Instant,
    /// It finds out whether the server is back. This is when the try before it began.
    before: Option<Instant>,
    /// The server said something about this picture.
    answered: AtomicBool,
    http: reqwest::Client,
    heard: Arc<Heard>,
}

/// What has to happen after a download, outside of the lock.
#[derive(Default)]
struct After {
    /// Others may go on now, or at another time than they thought.
    wake: bool,
    /// The loss was not that of the server alone.
    counts: bool,
    /// The server fell silent. Its connection may be dead, and one connection can carry all downloads from it.
    reconnect: bool,
}

#[derive(Clone, Copy)]
struct InFlight {
    stage: Stage,
    priority: PicturePriority,
    epoch: u64,
    /// Somebody came back to it since it began.
    came: Option<Instant>,
}

struct QueueState {
    queued: HashMap<PictureRequest, QueuedItem>,
    /// With their priority, so that `keep_only` updates them live, downloads judge rank at the moment a download starts,
    /// and one that is lost goes back to where it belongs by then.
    in_flight: HashMap<PictureRequest, InFlight>,
    servers: Vec<Server>,
    http: reqwest::Client,
    per_server: usize,
    spare: usize,
    retry_pause: Duration,
    patience: Duration,
    keep_epoch: u64,
    wanted: HashSet<PictureRequest>,
    prefetch: VecDeque<Ahead>,
    prefetch_set: HashSet<Arc<str>>,
    prefetch_in_flight: usize,
    /// Downloads of pictures that nobody sees yet. They never take all places, so that one on the screen does not
    /// wait for them.
    unseen_in_flight: usize,
    most_unseen: usize,
    next_order: u64,
}

impl QueueState {
    fn server(&mut self, url: &str) -> usize {
        let name = url.split('/').nth(2).unwrap_or_default();
        self.servers.iter().position(|s| &*s.name == name).unwrap_or_else(|| {
            self.servers.push(Server {
                name: name.into(),
                http: self.http.clone(),
                heard: Heard::new(),
                active: 0,
                done: None,
                trouble: None,
            });
            self.servers.len() - 1
        })
    }

    fn way(&mut self, url: &str) -> Way {
        Way { server: self.server(url), since: Instant::now(), tries: 0, pause: None }
    }

    /// It waits for a better time and holds nothing up.
    fn parked(&self, item: &QueuedItem, now: Instant) -> bool {
        item.way.is_some_and(|w| w.pause.is_some_and(|t| t > now) || self.servers[w.server].trouble.is_some())
    }

    fn has_place(&self, server: usize) -> bool {
        let (here, all) = (self.servers[server].active, self.servers.iter().map(|s| s.active).sum::<usize>());
        here < self.per_server && (all < self.per_server + self.spare || here < self.spare)
    }

    /// The time from which on it may be downloaded. `None` while a try of its server is under way that it has to wait for.
    fn turn_at(&self, req: &PictureRequest, item: &QueuedItem) -> Option<Instant> {
        let way = item.way?;
        let start = way.pause.unwrap_or(way.since);
        let Some(t) = &self.servers[way.server].trouble else { return Some(start) };
        let usual = (t.trying == 0).then_some(t.until);
        // Somebody came to it after the last try. The server may be back, or it was only one file that never comes.
        let new = way.since > t.tried && self.effective_priority(req, item.priority, item.epoch) > PicturePriority::Low;
        let early = new.then(|| t.tried.max(t.last) + self.retry_pause * (1 << t.step.min(MOST_EARLY_DOUBLINGS)));
        usual.into_iter().chain(early).min().map(|at| at.max(start))
    }

    fn may_start(&self, req: &PictureRequest, item: &QueuedItem, now: Instant) -> bool {
        let Some(way) = item.way else { return true };
        self.has_place(way.server) && self.turn_at(req, item).is_some_and(|at| at <= now)
    }

    fn begin(&mut self, server: usize) -> Turn {
        let number = self.next_order;
        self.next_order += 1;
        let began = Instant::now();
        let s = &mut self.servers[server];
        s.active += 1;
        let before = s.trouble.as_mut().map(|t| {
            t.trying += 1;
            std::mem::replace(&mut t.tried, began)
        });
        let answered = AtomicBool::new(false);
        Turn { server, number, began, before, answered, http: s.http.clone(), heard: s.heard.clone() }
    }

    fn end(&mut self, turn: &Turn, url: &Arc<str>, lost: Option<Missed>) -> After {
        let now = Instant::now();
        let s = &mut self.servers[turn.server];
        s.active -= 1;
        let answered = turn.answered.load(Ordering::Relaxed);
        let from_disk = lost.is_none() && !answered;
        if let (Some(t), Some(before)) = (s.trouble.as_mut().filter(|t| t.since <= turn.began), turn.before) {
            t.trying = t.trying.saturating_sub(1);
            if from_disk && t.tried == turn.began {
                t.tried = before;
            }
        }
        if from_disk {
            // Or another download brought it. That one says how the server is.
            return After { wake: turn.before.is_some(), ..Default::default() };
        }
        let Some(lost) = lost else {
            s.done = Some(now);
            return After { wake: s.trouble.take().is_some(), ..Default::default() };
        };
        if !Arc::ptr_eq(&s.heard, &turn.heard) {
            // It hung on the connection of before.
            return After { wake: true, ..Default::default() };
        }
        let others = s.done.is_some_and(|done| done > turn.began);
        let after = After { wake: true, counts: answered || turn.before.is_none() || others, reconnect: false };
        // Those that were under way together count once. A single one that was cut while others came to their end says
        // nothing about the server.
        let counted = s.trouble.as_ref().is_some_and(|t| turn.began <= t.last);
        if counted || (others && !matches!(lost, Missed::Silent)) {
            return after;
        }
        let known = s.trouble.is_some();
        let t = s.trouble.get_or_insert_with(|| Trouble {
            since: now,
            last: now,
            by: url.clone(),
            step: 0,
            until: now,
            trying: 0,
            tried: now,
        });
        // The same file once more from a server that answers says nothing new either.
        if known && !(answered && t.by == *url) {
            t.step = (t.step + 1).min(MOST_DOUBLINGS);
        }
        (t.last, t.by, t.until) = (now, url.clone(), now + self.retry_pause * (1 << t.step));
        After { reconnect: matches!(lost, Missed::Silent), ..after }
    }

    /// When the wait for a server that cannot be reached is over.
    fn wait_ends(&self, server: usize, since: Instant) -> Option<Instant> {
        self.servers[server].trouble.as_ref().map(|t| t.since.max(since) + self.patience)
    }

    /// Takes out what has waited too long for a server that cannot be reached.
    fn give_up(&mut self, now: Instant) -> Vec<PictureRequest> {
        if self.servers.iter().all(|s| s.trouble.is_none()) {
            return Vec::new();
        }
        let over = |server, since| self.wait_ends(server, since).is_some_and(|end| end <= now);
        let too_long = |item: &QueuedItem| item.way.is_some_and(|w| over(w.server, w.since));
        let old: Vec<_> = self.queued.iter().filter(|(_, i)| too_long(i)).map(|(r, _)| r.clone()).collect();
        let ahead: HashSet<_> =
            self.prefetch.iter().filter(|a| over(a.server, a.since)).map(|a| a.url.clone()).collect();
        old.iter().for_each(|r| drop(self.queued.remove(r)));
        self.prefetch.retain(|a| !ahead.contains(&a.url));
        self.prefetch_set.retain(|url| !ahead.contains(url));
        old
    }

    /// The next time at which something may be downloaded or has waited too long. Anything else that lets a download
    /// begin wakes those who wait.
    fn next_chance(&self, now: Instant) -> Option<Instant> {
        let pictures = self.queued.iter().filter_map(|(r, i)| Some((r, i, i.way?))).flat_map(|(req, item, way)| {
            [self.turn_at(req, item).filter(|t| *t > now), self.wait_ends(way.server, way.since)]
        });
        let ahead = self.prefetch.iter().flat_map(|a| {
            let trouble = self.servers[a.server].trouble.as_ref();
            [trouble.map(|t| t.until).filter(|t| *t > now), self.wait_ends(a.server, a.since)]
        });
        pictures.chain(ahead).flatten().min()
    }

    fn effective_priority(&self, req: &PictureRequest, prio: PicturePriority, epoch: u64) -> PicturePriority {
        if epoch < self.keep_epoch {
            if self.wanted.contains(req) {
                PicturePriority::High
            } else {
                PicturePriority::Low
            }
        } else {
            prio
        }
    }

    fn max_look_priority(&self) -> Option<PicturePriority> {
        let queued = self
            .queued
            .iter()
            .filter(|(_, i)| i.stage == Stage::Look)
            .map(|(req, i)| self.effective_priority(req, i.priority, i.epoch))
            .max();
        let in_flight = self
            .in_flight
            .iter()
            .filter(|(_, i)| i.stage == Stage::Look)
            .map(|(req, i)| self.effective_priority(req, i.priority, i.epoch))
            .max();
        queued.max(in_flight)
    }

    fn pick_ui_request(&self, stage: Stage, now: Instant) -> Option<PictureRequest> {
        let ready = self.queued.iter().filter(|(r, i)| i.stage == stage && self.may_start(r, i, now));
        let (req, item) = ready.max_by(|(req_a, a), (req_b, b)| {
            let pa = self.effective_priority(req_a, a.priority, a.epoch);
            let pb = self.effective_priority(req_b, b.priority, b.epoch);
            pa.cmp(&pb).then_with(|| b.order.cmp(&a.order))
        })?;
        if stage == Stage::Download {
            let prio = self.effective_priority(req, item.priority, item.epoch);
            // Do not start a lower-rank download while a higher-rank picture is still checking disk.
            if self.max_look_priority().is_some_and(|look_p| prio < look_p) {
                return None;
            }
            if prio == PicturePriority::Low && self.unseen_in_flight >= self.most_unseen {
                return None;
            }
        }
        Some(req.clone())
    }

    /// The place in the line of the next one for the disk. It tries a server in trouble when nothing else does.
    fn pick_prefetch(&self, now: Instant) -> Option<usize> {
        if self.prefetch.is_empty()
            || self.prefetch_in_flight >= MAX_PREFETCH_IN_FLIGHT
            || self.unseen_in_flight >= self.most_unseen
            || self.max_look_priority().is_some()
            || self.queued.values().any(|i| i.stage == Stage::Download && !self.parked(i, now))
        {
            return None;
        }
        let open = |(at, s): (usize, &Server)| {
            self.has_place(at) && s.trouble.as_ref().is_none_or(|t| t.trying == 0 && t.until <= now)
        };
        let open: Vec<bool> = self.servers.iter().enumerate().map(open).collect();
        self.prefetch.iter().position(|a| open[a.server])
    }

    fn trim_low_priority(&mut self) {
        let low_count = self
            .queued
            .iter()
            .filter(|(r, i)| self.effective_priority(r, i.priority, i.epoch) == PicturePriority::Low)
            .count();
        if low_count > MAX_LOW_PRIORITY_QUEUED {
            let mut lows: Vec<(u64, PictureRequest)> = self
                .queued
                .iter()
                .filter(|(r, i)| self.effective_priority(r, i.priority, i.epoch) == PicturePriority::Low)
                .map(|(r, i)| (i.order, r.clone()))
                .collect();
            lows.sort_by_key(|(order, _)| *order);
            for (_, req) in lows.into_iter().take(low_count - MAX_LOW_PRIORITY_QUEUED) {
                self.queued.remove(&req);
            }
        }
    }
}

// Share the existing allocation between fetch, cache write and decode. Converting a Vec
// into an Arc slice copied the whole encoded file even on disk cache hits.
type UrlWaiter = watch::Receiver<Option<Result<Arc<Vec<u8>>, Missed>>>;

/// Gives the bytes of a picture for its address.
pub(crate) type SongCovers = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

struct PictureInner {
    config: PictureConfig,
    gate: HostGate,
    cache: OnceLock<DiskCache>,
    queue: Mutex<QueueState>,
    in_flight_urls: tokio::sync::Mutex<HashMap<Arc<str>, UrlWaiter>>,
    decode_slots: Arc<Semaphore>,
    /// For those who look on the disk, and for those who download.
    notify: [Notify; 2],
    pending_writes: AtomicUsize,
    writes_done: Notify,
    busy: Mutex<Busy>,
    closed: AtomicBool,
    /// Reads the pictures that lie inside the songs on this PC.
    songs: OnceLock<SongCovers>,
    out_tx: std_mpsc::Sender<PictureAnswer>,
    wake: Arc<dyn Fn() + Send + Sync>,
    #[cfg(test)]
    look_gate: Option<(Arc<str>, Arc<Notify>, Arc<Notify>)>,
}

/// How long the server is left alone after it said that there are too many requests.
#[derive(Default)]
struct Busy {
    last: Option<Instant>,
    step: u32,
}

impl Busy {
    /// Requests that were under way together count once. Each further refusal doubles the time.
    fn refused(&mut self, sent: Instant, asked: Option<Duration>) -> Duration {
        if self.last.is_none_or(|last| sent > last) {
            self.step = (self.step + 1).min(7);
        }
        self.last = Some(Instant::now());
        asked.unwrap_or_default().max(Duration::from_secs(1 << (self.step - 1)))
    }

    fn answered(&mut self, sent: Instant) {
        if self.last.is_some_and(|last| sent > last) {
            *self = Self::default();
        }
    }
}

impl PictureInner {
    fn cache(&self) -> &DiskCache {
        self.cache.get_or_init(|| DiskCache::open(self.config.cache_dir.clone(), self.config.max_cache_bytes))
    }
}

/// Asynchronous picture pipeline with URL deduplication, priority scheduling, and disk LRU cache.
#[derive(Clone)]
pub struct PictureService {
    inner: Arc<PictureInner>,
}

impl PictureService {
    pub fn start(
        config: PictureConfig,
        gate: HostGate,
        handle: &Handle,
        out_tx: std_mpsc::Sender<PictureAnswer>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self::start_inner(
            config,
            gate,
            handle,
            out_tx,
            wake,
            #[cfg(test)]
            None,
        )
    }

    fn start_inner(
        config: PictureConfig,
        gate: HostGate,
        handle: &Handle,
        out_tx: std_mpsc::Sender<PictureAnswer>,
        wake: Arc<dyn Fn() + Send + Sync>,
        #[cfg(test)] look_gate: Option<(Arc<str>, Arc<Notify>, Arc<Notify>)>,
    ) -> Self {
        let http = connections(&config).expect("picture HTTP client");
        let per_server = config.downloads.max(1);
        let workers = [
            (Stage::Look, config.workers.max(1)),
            (Stage::Download, per_server + config.spare_downloads * SILENT_SERVERS),
        ];
        let most_unseen = (config.downloads * 2 / 3).max(1);
        let decode_slots = Arc::new(Semaphore::new(config.max_concurrent_decodes.max(1)));

        let (spare, retry_pause, patience) = (config.spare_downloads, config.retry_pause, config.patience);
        let inner = Arc::new(PictureInner {
            config,
            gate,
            cache: OnceLock::new(),
            queue: Mutex::new(QueueState {
                queued: HashMap::new(),
                in_flight: HashMap::new(),
                servers: Vec::new(),
                http,
                per_server,
                spare,
                retry_pause,
                patience,
                keep_epoch: 0,
                wanted: HashSet::new(),
                prefetch: VecDeque::new(),
                prefetch_set: HashSet::new(),
                prefetch_in_flight: 0,
                unseen_in_flight: 0,
                most_unseen,
                next_order: 1,
            }),
            in_flight_urls: tokio::sync::Mutex::new(HashMap::new()),
            decode_slots,
            notify: [Notify::new(), Notify::new()],
            pending_writes: AtomicUsize::new(0),
            writes_done: Notify::new(),
            busy: Mutex::default(),
            closed: AtomicBool::new(false),
            songs: OnceLock::new(),
            out_tx,
            wake,
            #[cfg(test)]
            look_gate,
        });

        // Warm the disk cache index immediately off the UI thread so the first visible cover never stalls on read_dir.
        let warm = inner.clone();
        handle.spawn_blocking(move || {
            let _ = warm.cache();
        });

        for (stage, count) in workers {
            for _ in 0..count {
                handle.spawn(run_worker(inner.clone(), stage));
            }
        }

        Self { inner }
    }

    /// Synchronous cache inspection for diagnostics, off the drawing thread.
    pub fn cache(&self) -> &DiskCache {
        self.inner.cache()
    }

    pub fn request(&self, req: PictureRequest) {
        self.request_with_priority(req, PicturePriority::Normal);
    }

    pub fn request_with_priority(&self, req: PictureRequest, priority: PicturePriority) {
        self.enqueue(req, priority, None);
    }

    /// Requests `target` and attaches a small `preview` (e.g. 64 px) that is only fetched or decoded
    /// if `target` is missing from the disk cache. Zero extra work on warm cache hits.
    pub fn request_progressive(&self, target: PictureRequest, preview: Option<PictureRequest>) {
        let preview = preview.filter(|p| p.url != target.url);
        self.enqueue(target, PicturePriority::Normal, preview);
    }

    pub(crate) fn take_song_covers_from(&self, songs: SongCovers) {
        let _ = self.inner.songs.set(songs);
    }

    /// Downloads `url` straight into the disk cache at lowest priority when no visible UI picture is waiting.
    /// Never decodes RGBA pixels and never sends a `PictureAnswer` to the UI. Whether it is on the disk already is
    /// looked up by the worker: a file may be deleted under that lock, and this is called while a frame is drawn.
    pub fn prefetch_to_disk(&self, url: Arc<str>) {
        if self.inner.closed.load(Ordering::Relaxed) || !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        let mut q = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.prefetch_set.contains(&url) {
            return;
        }
        if q.prefetch.len() >= MAX_PREFETCH_QUEUED {
            if let Some(old) = q.prefetch.pop_front() {
                q.prefetch_set.remove(&old.url);
            }
        }
        q.prefetch_set.insert(url.clone());
        let server = q.server(&url);
        q.prefetch.push_back(Ahead { url, server, since: Instant::now() });
        drop(q);
        self.inner.notify[Stage::Download as usize].notify_one();
    }

    fn enqueue(&self, req: PictureRequest, priority: PicturePriority, preview: Option<PictureRequest>) {
        if self.inner.closed.load(Ordering::Relaxed) {
            return;
        }
        let mut q = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        let epoch = q.keep_epoch;
        if let Some(&now) = q.in_flight.get(&req) {
            let eff = q.effective_priority(&req, now.priority, now.epoch);
            if priority > eff {
                let came = if eff == PicturePriority::Low { Some(Instant::now()) } else { now.came };
                q.in_flight.insert(req, InFlight { priority, epoch, came, ..now });
            }
            return;
        }
        if let Some((cur_prio, cur_epoch)) = q.queued.get(&req).map(|e| (e.priority, e.epoch)) {
            let eff = q.effective_priority(&req, cur_prio, cur_epoch);
            let existing = q.queued.get_mut(&req).expect("present");
            existing.priority = eff.max(priority);
            existing.epoch = epoch;
            if existing.preview.is_none() && preview.is_some() {
                existing.preview = preview;
            }
            if let Some(way) = existing.way.as_mut().filter(|_| eff == PicturePriority::Low && priority > eff) {
                way.since = Instant::now();
                drop(q);
                self.inner.notify[Stage::Download as usize].notify_waiters();
            }
        } else {
            let order = q.next_order;
            q.next_order += 1;
            q.queued.insert(req, QueuedItem { priority, epoch, order, stage: Stage::Look, preview, way: None });
            drop(q);
            self.inner.notify[Stage::Look as usize].notify_one();
        }
    }

    /// Promotes requests in `wanted` to high priority and demotes all other queued and in-flight-look requests to low priority.
    pub fn keep_only(&self, wanted: &[PictureRequest]) {
        let mut guard = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        let q = &mut *guard;
        q.keep_epoch += 1;
        let epoch = q.keep_epoch;
        q.wanted = wanted.iter().cloned().collect();
        let wanted_ref = &q.wanted;
        let mut came = false;
        for (req, item) in &mut q.queued {
            if let Some(way) = item.way.as_mut().filter(|_| item.priority == PicturePriority::Low) {
                if wanted_ref.contains(req) {
                    way.since = Instant::now();
                    came = true;
                }
            }
            item.priority = if wanted_ref.contains(req) { PicturePriority::High } else { PicturePriority::Low };
            item.epoch = epoch;
        }
        for (req, item) in &mut q.in_flight {
            if item.priority == PicturePriority::Low && wanted_ref.contains(req) {
                item.came = Some(Instant::now());
            }
            item.priority = if wanted_ref.contains(req) { PicturePriority::High } else { PicturePriority::Low };
            item.epoch = epoch;
        }
        q.trim_low_priority();
        let now = Instant::now();
        let wake_download = came || q.pick_ui_request(Stage::Download, now).is_some() || q.pick_prefetch(now).is_some();
        drop(guard);
        if wake_download {
            self.inner.notify[Stage::Download as usize].notify_waiters();
        }
    }

    /// The connection is back: nobody has to wait for the next try, and nothing goes to connections of before. What hangs
    /// on one of those gets back into the line.
    pub fn back_online(&self) {
        let http = connections(&self.inner.config);
        let mut q = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(http) = http {
            q.servers.iter_mut().for_each(|s| s.http = http.clone());
            q.http = http;
        }
        for s in &mut q.servers {
            s.trouble = None;
            std::mem::replace(&mut s.heard, Heard::new()).leave();
        }
        q.queued.values_mut().filter_map(|i| i.way.as_mut()).for_each(|w| w.pause = None);
        drop(q);
        self.inner.notify[Stage::Download as usize].notify_waiters();
    }

    /// Waits briefly for in-flight background cache writes so downloaded images survive shutdown.
    pub async fn flush_writes(&self, timeout: Duration) {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.inner.pending_writes.load(Ordering::Acquire) == 0 {
                return;
            }
            let notified = self.inner.writes_done.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.inner.pending_writes.load(Ordering::Acquire) == 0 {
                return;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return;
            }
        }
    }

    pub fn close(&self) {
        self.inner.closed.store(true, Ordering::Release);
        self.inner.notify.iter().for_each(Notify::notify_waiters);
    }
}

fn connections(config: &PictureConfig) -> reqwest::Result<reqwest::Client> {
    if let Some(make) = config.http {
        return Ok(make());
    }
    gravify_api::proxy::client()
        .redirect(reqwest::redirect::Policy::none())
        // Only for a server that never falls silent and never ends either.
        .timeout(config.silence * 60)
        .tcp_nodelay(true)
        .pool_idle_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(16)
        .http2_adaptive_window(true)
        .build()
}

/// Lets the others know how the download went.
fn follow_up(inner: &Arc<PictureInner>, server: usize, after: After) {
    if after.wake {
        inner.notify[Stage::Download as usize].notify_waiters();
    }
    if after.reconnect {
        let inner = inner.clone();
        tokio::task::spawn_blocking(move || {
            if let Ok(http) = connections(&inner.config) {
                inner.queue.lock().unwrap_or_else(|e| e.into_inner()).servers[server].http = http;
            }
        });
    }
}

async fn run_worker(inner: Arc<PictureInner>, stage: Stage) {
    loop {
        if inner.closed.load(Ordering::Acquire) {
            return;
        }
        let mut unseen = false;
        let (job, given_up) = {
            let mut q = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let given_up = if stage == Stage::Download { q.give_up(now) } else { Vec::new() };
            let job = if let Some(req) = q.pick_ui_request(stage, now) {
                q.queued.remove(&req).map(|item| {
                    unseen = stage == Stage::Download
                        && q.effective_priority(&req, item.priority, item.epoch) == PicturePriority::Low;
                    q.unseen_in_flight += usize::from(unseen);
                    q.in_flight.insert(
                        req.clone(),
                        InFlight { stage, priority: item.priority, epoch: item.epoch, came: None },
                    );
                    let turn = item.way.map(|way| q.begin(way.server));
                    DownloadJob::Ui(req, item, turn)
                })
            } else if let Some(at) = (stage == Stage::Download).then(|| q.pick_prefetch(now)).flatten() {
                q.prefetch.remove(at).map(|ahead| {
                    q.prefetch_set.remove(&ahead.url);
                    q.prefetch_in_flight += 1;
                    q.unseen_in_flight += 1;
                    let turn = q.begin(ahead.server);
                    DownloadJob::Prefetch(ahead, turn)
                })
            } else {
                None
            };
            (job, given_up)
        };
        for request in given_up {
            if inner.out_tx.send(PictureAnswer { request, picture: None }).is_ok() {
                (inner.wake)();
            }
        }

        let Some(job) = job else {
            if inner.closed.load(Ordering::Acquire) {
                return;
            }
            let notified = inner.notify[stage as usize].notified();
            tokio::pin!(notified);
            let next = {
                let q = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                let download = stage == Stage::Download;
                if q.pick_ui_request(stage, now).is_some()
                    || (download && q.pick_prefetch(now).is_some())
                    || inner.closed.load(Ordering::Acquire)
                {
                    continue;
                }
                notified.as_mut().enable();
                download.then(|| q.next_chance(now)).flatten()
            };
            match next {
                Some(at) => tokio::time::timeout_at(at.into(), notified).await.unwrap_or(()),
                None => notified.await,
            }
            continue;
        };

        match job {
            DownloadJob::Prefetch(ahead, turn) => {
                let url = &ahead.url;
                let key = DiskCache::key_for_url(url);
                let cached = inner.cache.get().is_some_and(|c| c.contains(&key));
                let result = if cached { Ok(None) } else { fetch_http_dedup(&inner, url, &key, &turn).await.map(Some) };
                let mut q = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.prefetch_in_flight = q.prefetch_in_flight.saturating_sub(1);
                q.unseen_in_flight = q.unseen_in_flight.saturating_sub(1);
                let lost = result.err().filter(|m| m.is_lost());
                let after = q.end(&turn, url, lost);
                if lost.is_some() && !after.counts && q.prefetch_set.insert(url.clone()) {
                    q.prefetch.push_back(ahead);
                }
                let more = q.pick_prefetch(Instant::now()).is_some();
                drop(q);
                follow_up(&inner, turn.server, after);
                if more {
                    inner.notify[Stage::Download as usize].notify_one();
                }
            }
            DownloadJob::Ui(req, mut item, turn) => {
                let mut lost = None;
                let found = match &turn {
                    None => look(&inner, &req).await,
                    Some(turn) => match fetch(&inner, &req, turn).await {
                        Err(missed) if missed.is_lost() => {
                            lost = Some(missed);
                            Found::Lost
                        }
                        picture => Found::Picture(picture.ok().flatten()),
                    },
                };
                let (picture, wake_download_after_hit) = {
                    let mut q = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                    let after = turn.as_ref().map(|t| (t.server, q.end(t, &req.url, lost)));
                    let counts = after.as_ref().is_some_and(|(_, after)| after.counts);
                    let entry = q.in_flight.remove(&req);
                    q.unseen_in_flight -= usize::from(unseen);
                    let (prio, epoch) = entry.map_or((item.priority, item.epoch), |i| (i.priority, i.epoch));
                    let priority = q.effective_priority(&req, prio, epoch);
                    let epoch = q.keep_epoch;
                    if let Some((server, after)) = after {
                        follow_up(&inner, server, after);
                    }
                    match found {
                        Found::Picture(picture) => {
                            let now = Instant::now();
                            let wake_dl = stage == Stage::Look
                                && (q.pick_ui_request(Stage::Download, now).is_some()
                                    || q.pick_prefetch(now).is_some());
                            (picture, wake_dl)
                        }
                        Found::Lost => match item.way.as_mut().filter(|w| !counts || w.tries < LOST_TRIES) {
                            None => (None, false),
                            Some(way) => {
                                way.since = entry.and_then(|i| i.came).unwrap_or(way.since);
                                way.pause =
                                    counts.then(|| Instant::now() + inner.config.retry_pause * (1 << way.tries));
                                way.tries += u32::from(counts);
                                // Behind the others, so that one that never comes does not keep them from a server
                                // that is back.
                                let order = q.next_order;
                                q.next_order += 1;
                                q.queued.insert(req, QueuedItem { priority, epoch, order, ..item });
                                q.trim_low_priority();
                                continue;
                            }
                        },
                        Found::Missing => {
                            let preview = item.preview.take();
                            let way = Some(q.way(&req.url));
                            q.queued.insert(
                                req,
                                QueuedItem { priority, epoch, stage: Stage::Download, preview: None, way, ..item },
                            );
                            if priority == PicturePriority::Low {
                                q.trim_low_priority();
                            }
                            let mut wake_look = false;
                            if priority != PicturePriority::Low {
                                if let Some(preview_req) = preview {
                                    if !q.in_flight.contains_key(&preview_req) && !q.queued.contains_key(&preview_req) {
                                        let order = q.next_order;
                                        q.next_order += 1;
                                        // Check disk first for the small preview (instant if Library already cached 64px),
                                        // else download at High priority so it lands ahead of the larger image.
                                        q.queued.insert(
                                            preview_req,
                                            QueuedItem {
                                                priority: PicturePriority::High,
                                                epoch,
                                                order,
                                                stage: Stage::Look,
                                                preview: None,
                                                way: None,
                                            },
                                        );
                                        wake_look = true;
                                    }
                                }
                            }
                            drop(q);
                            if wake_look {
                                inner.notify[Stage::Look as usize].notify_one();
                            }
                            inner.notify[Stage::Download as usize].notify_waiters();
                            continue;
                        }
                    }
                };
                if wake_download_after_hit {
                    inner.notify[Stage::Download as usize].notify_waiters();
                }
                if inner.out_tx.send(PictureAnswer { request: req, picture }).is_ok() {
                    (inner.wake)();
                }
            }
        }
    }
}

/// Everything that needs no network.
async fn look(inner: &Arc<PictureInner>, req: &PictureRequest) -> Found {
    #[cfg(test)]
    if let Some((ref target_url, ref entered, ref release)) = inner.look_gate {
        if req.url == *target_url {
            entered.notify_one();
            release.notified().await;
        }
    }
    if req.px.0 == 0 || req.px.1 == 0 || req.px.0.max(req.px.1) > inner.config.max_image_dim {
        return Found::Picture(None);
    }
    let url = req.url.as_ref();
    let limit = inner.config.max_download_bytes;
    let bytes = if url.starts_with("data:") {
        let raw = req.url.clone();
        tokio::task::spawn_blocking(move || decode_data_url(&raw, limit)).await.ok().flatten()
    } else if url.starts_with("file:") {
        load_file_url(url, limit).await
    } else if url.starts_with(crate::local::COVER) {
        let (inner, url) = (inner.clone(), req.url.clone());
        let read = move || inner.songs.get()?(&url).filter(|bytes| bytes.len() as u64 <= limit as u64);
        tokio::task::spawn_blocking(read).await.ok().flatten()
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let key = DiskCache::key_for_url(url);
        let worker = inner.clone();
        let lookup = key.clone();
        let hit =
            tokio::task::spawn_blocking(move || worker.cache().get_limited_deferred_touch(&lookup, limit as u64)).await;
        let Ok(Some((bytes, touch))) = hit else { return Found::Missing };
        if let Some(path) = touch {
            tokio::task::spawn_blocking(move || touch_mtime(&path));
        }
        let decoded = decode_with_slots(inner, Arc::new(bytes), req).await;
        if decoded.is_none() {
            // A broken file is thrown away and downloaded once more.
            let worker = inner.clone();
            let _ = tokio::task::spawn_blocking(move || worker.cache().remove(&key)).await;
            return Found::Missing;
        }
        return Found::Picture(decoded);
    } else {
        None
    };
    match bytes {
        Some(bytes) => Found::Picture(decode_with_slots(inner, Arc::new(bytes), req).await),
        None => Found::Picture(None),
    }
}

async fn fetch(inner: &Arc<PictureInner>, req: &PictureRequest, turn: &Turn) -> Result<Option<Picture>, Missed> {
    let bytes = fetch_http_dedup(inner, &req.url, &DiskCache::key_for_url(&req.url), turn).await?;
    Ok(decode_with_slots(inner, bytes, req).await)
}

async fn decode_with_slots(inner: &Arc<PictureInner>, bytes: Arc<Vec<u8>>, req: &PictureRequest) -> Option<Picture> {
    let _permit = inner.decode_slots.acquire().await.ok()?;
    let max_dim = inner.config.max_image_dim;
    let max_bytes = inner.config.max_decoded_bytes;
    let (px, high) = (req.px, req.high);
    tokio::task::spawn_blocking(move || decode_part(&bytes, px, high, max_dim, max_bytes)).await.ok()?
}

async fn fetch_http_dedup(
    inner: &Arc<PictureInner>,
    url: &Arc<str>,
    cache_key: &str,
    turn: &Turn,
) -> Result<Arc<Vec<u8>>, Missed> {
    let mut existing = None;
    let leader_tx = {
        let mut map = inner.in_flight_urls.lock().await;
        if let Some(rx) = map.get(url) {
            existing = Some(rx.clone());
            None
        } else {
            let (tx, rx) = watch::channel(None);
            map.insert(url.clone(), rx);
            Some(tx)
        }
    };

    if let Some(mut rx) = existing {
        loop {
            if let Some(outcome) = rx.borrow().clone() {
                return outcome;
            }
            if rx.changed().await.is_err() {
                return Err(Missed::Failed);
            }
        }
    }

    let tx = leader_tx.expect("leader sender");
    // Another size of it may have brought the file while this one waited for its turn.
    // O(1) in-memory check avoids a redundant spawn_blocking disk read on cold misses.
    let limit = inner.config.max_download_bytes;
    if inner.cache.get().is_some_and(|c| c.contains(cache_key)) {
        let (worker, key) = (inner.clone(), cache_key.to_string());
        let stored =
            tokio::task::spawn_blocking(move || worker.cache().get_limited_deferred_touch(&key, limit as u64)).await;
        if let Some((bytes, touch)) = stored.ok().flatten() {
            if let Some(path) = touch {
                tokio::task::spawn_blocking(move || touch_mtime(&path));
            }
            let bytes = Arc::new(bytes);
            let _ = tx.send(Some(Ok(bytes.clone())));
            inner.in_flight_urls.lock().await.remove(url);
            return Ok(bytes);
        }
    }
    // The gate lets nothing through until the time that the server asked for is over.
    let mut tries = 0;
    let result = loop {
        match download(inner, &turn.http, url, limit, Some(turn)).await {
            Err(Missed::Busy) if tries < BUSY_TRIES && !inner.closed.load(Ordering::Acquire) => tries += 1,
            other => break other.map(Arc::new),
        }
    };
    let _ = tx.send(Some(result.clone()));
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(missed) => {
            inner.in_flight_urls.lock().await.remove(url);
            return Err(missed);
        }
    };
    // It is shown without waiting for the disk. Until the file is there, others get it from here.
    let (worker, url, key, to_store) = (inner.clone(), url.clone(), cache_key.to_string(), bytes.clone());
    inner.pending_writes.fetch_add(1, Ordering::AcqRel);
    tokio::spawn(async move {
        let cache = worker.clone();
        let _ = tokio::task::spawn_blocking(move || cache.cache().put(&key, &to_store)).await;
        worker.in_flight_urls.lock().await.remove(&url);
        if worker.pending_writes.fetch_sub(1, Ordering::AcqRel) == 1 {
            worker.writes_done.notify_waiters();
        }
    });
    Ok(bytes)
}

#[derive(Clone, Copy, Debug)]
enum Missed {
    /// Too many requests.
    Busy,
    /// The server answered, and there is no picture.
    Failed,
    /// No connection, or it ended in the middle.
    Cut,
    /// Nothing came from the server any more.
    Silent,
}

impl Missed {
    fn is_lost(self) -> bool {
        matches!(self, Self::Cut | Self::Silent)
    }
}

/// With a turn it is given up when the server falls silent.
async fn download(
    inner: &PictureInner,
    http: &reqwest::Client,
    url: &str,
    limit: usize,
    turn: Option<&Turn>,
) -> Result<Vec<u8>, Missed> {
    let host = host_key(url);
    let permit = inner.gate.acquire(&host).await;
    if turn.is_some_and(|t| t.heard.left.load(Ordering::Acquire)) {
        return Err(Missed::Cut);
    }
    let sent = Instant::now();
    let mut last = sent;
    let silence = (inner.config.silence, inner.config.retry_pause);
    let send = http.get(url).send();
    let answer = match turn {
        Some(t) => t.heard.wait(t.number, &mut last, silence, send).await,
        None => send.await.map_err(|_| Missed::Cut),
    };
    let mut resp = match answer {
        Ok(resp) => resp,
        Err(missed) => {
            permit.on_complete();
            return Err(missed);
        }
    };

    if let Some(t) = turn {
        t.answered.store(true, Ordering::Relaxed);
    }
    if resp.status().as_u16() == 429 {
        let asked = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(parse_retry_after);
        let wait = inner.busy.lock().unwrap_or_else(|e| e.into_inner()).refused(sent, asked);
        permit.on_rate_limited(wait);
        return Err(Missed::Busy);
    }
    inner.busy.lock().unwrap_or_else(|e| e.into_inner()).answered(sent);
    if !resp.status().is_success() || resp.content_length().is_some_and(|len| len > limit as u64) {
        permit.on_complete();
        return Err(Missed::Failed);
    }

    let mut buf = Vec::with_capacity(resp.content_length().unwrap_or(0) as usize);
    loop {
        let next = resp.chunk();
        let next = match turn {
            Some(t) => t.heard.wait(t.number, &mut last, silence, next).await?,
            None => next.await.map_err(|_| Missed::Cut)?,
        };
        let Some(chunk) = next else { break };
        if buf.len().saturating_add(chunk.len()) > limit {
            permit.on_complete();
            return Err(Missed::Failed);
        }
        buf.extend_from_slice(&chunk);
    }
    permit.on_complete();
    if let Some(t) = turn {
        t.heard.done.fetch_max(t.number, Ordering::Relaxed);
    }
    Ok(buf)
}

pub const MAX_CLIP_BYTES: usize = 20 * 1024 * 1024;

impl PictureService {
    /// Canvas never uses the authenticated API transport or a caller's default headers.
    pub async fn canvas_clip(&self, url: &str) -> Option<Vec<u8>> {
        let parsed = Url::parse(url).ok()?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.host_str().is_none()
            || self.inner.closed.load(Ordering::Acquire)
        {
            return None;
        }
        let key = DiskCache::key_for_url(url);
        let inner = self.inner.clone();
        let lookup = key.clone();
        let hit = tokio::task::spawn_blocking(move || {
            let bytes = inner.cache().get_limited(&lookup, MAX_CLIP_BYTES as u64)?;
            if !crate::mp4::clear_clip(&bytes) {
                inner.cache().remove(&lookup);
                return Some(None);
            }
            Some(Some(bytes))
        })
        .await
        .ok()?;
        if let Some(clip) = hit {
            return clip;
        }
        let http = gravify_api::proxy::client()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(self.inner.config.request_timeout)
            .build()
            .ok()?;
        let bytes = download(&self.inner, &http, url, MAX_CLIP_BYTES, None).await.ok()?;
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            if !crate::mp4::clear_clip(&bytes) {
                return None;
            }
            inner.cache().put(&key, &bytes);
            Some(bytes)
        })
        .await
        .ok()?
    }
}

async fn load_file_url(raw: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let path = parse_file_url(raw)?;
    tokio::task::spawn_blocking(move || read_limited(&path, max_bytes as u64)).await.ok()?
}

fn parse_file_url(raw: &str) -> Option<PathBuf> {
    let parsed = Url::parse(raw).ok()?;
    if parsed.scheme() != "file" || parsed.host_str().is_some() {
        return None;
    }
    let path = parsed.to_file_path().ok()?;
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return None;
    }
    Some(path)
}

pub fn decode_data_url(raw: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let rest = raw.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let is_base64 = meta.split(';').any(|part| part.trim().eq_ignore_ascii_case("base64"));
    if payload.len() > max_bytes.saturating_mul(4).saturating_add(4) {
        return None;
    }
    let bytes = if is_base64 {
        let cleaned: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        if cleaned.len() / 4 * 3 > max_bytes.saturating_add(3) {
            return None;
        }
        base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()).ok()?
    } else {
        let decoded = percent_decode_str(payload).collect::<Vec<u8>>();
        if decoded.len() > max_bytes {
            return None;
        }
        decoded
    };
    (bytes.len() <= max_bytes).then_some(bytes)
}

/// Decodes JPEG/PNG/WebP within strict dimension and allocation limits, center-crops to match
/// `px` (`object-fit: cover`), and downscales in premultiplied sRGB (matching Chromium/Skia).
pub fn decode_and_scale(bytes: &[u8], px: (u32, u32), max_dim: u32, max_decoded_bytes: u64) -> Option<Picture> {
    decode_part(bytes, px, false, max_dim, max_decoded_bytes)
}

/// The same with the part of [`PictureRequest::high`].
pub fn decode_part(bytes: &[u8], px: (u32, u32), high: bool, max_dim: u32, max_decoded_bytes: u64) -> Option<Picture> {
    if px.0 == 0 || px.1 == 0 || px.0 > max_dim || px.1 > max_dim {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format()?;
    if !matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP) {
        return None;
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(max_decoded_bytes);
    reader.limits(limits);

    let (src_w, src_h) = reader.into_dimensions().ok()?;
    if src_w == 0 || src_h == 0 || src_w > max_dim || src_h > max_dim {
        return None;
    }
    if u64::from(src_w) * u64::from(src_h) * 4 > max_decoded_bytes {
        return None;
    }

    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(max_decoded_bytes);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;

    let (crop_x, mut crop_y, crop_w, crop_h) = cover_crop(src_w, src_h, px.0, px.1);
    if high {
        crop_y = ((src_h - crop_h) as f32 * 0.15).round() as u32;
    }
    let (dst_w, dst_h) = if crop_w <= px.0 && crop_h <= px.1 {
        (crop_w, crop_h)
    } else {
        (px.0.min(crop_w).max(1), px.1.min(crop_h).max(1))
    };

    if !decoded.color().has_alpha() {
        let rgb = decoded.into_rgb8();
        let rgba = resize_rgb_to_rgba(rgb.as_raw(), src_w, crop_x, crop_y, crop_w, crop_h, dst_w, dst_h);
        Some(Picture::new(dst_w, dst_h, rgba))
    } else {
        let src = decoded.into_rgba8();
        let rgba = resize_rgba_premul(src.as_raw(), src_w, crop_x, crop_y, crop_w, crop_h, dst_w, dst_h);
        Some(Picture::new(dst_w, dst_h, rgba))
    }
}

/// The whole picture, made smaller until it fits into `within`. It is RGB or RGBA with eight bits.
pub(crate) fn resize(image: &image::DynamicImage, within: (u32, u32)) -> Picture {
    let (w, h) = (image.width(), image.height());
    match image {
        image::DynamicImage::ImageRgb8(rgb) => {
            let (to_w, to_h) = fitting((w, h), within);
            Picture::new(to_w, to_h, resize_rgb_to_rgba(rgb.as_raw(), w, 0, 0, w, h, to_w, to_h))
        }
        image::DynamicImage::ImageRgba8(rgba) => resize_rgba(rgba.as_raw(), (w, h), within),
        other => resize_rgba(other.to_rgba8().as_raw(), (w, h), within),
    }
}

/// The same for the pixels of one.
pub(crate) fn resize_rgba(rgba: &[u8], (w, h): (u32, u32), within: (u32, u32)) -> Picture {
    let (to_w, to_h) = fitting((w, h), within);
    Picture::new(to_w, to_h, resize_rgba_premul(rgba, w, 0, 0, w, h, to_w, to_h))
}

fn fitting((w, h): (u32, u32), within: (u32, u32)) -> (u32, u32) {
    let part = (f64::from(within.0) / f64::from(w)).min(f64::from(within.1) / f64::from(h)).min(1.);
    let less = |side: u32| ((f64::from(side) * part).round() as u32).max(1);
    (less(w), less(h))
}

/// Computes centered `object-fit: cover` crop rectangle inside `(src_w, src_h)` for aspect `(req_w, req_h)`.
pub fn cover_crop(src_w: u32, src_h: u32, req_w: u32, req_h: u32) -> (u32, u32, u32, u32) {
    let lhs = u64::from(src_w) * u64::from(req_h);
    let rhs = u64::from(req_w) * u64::from(src_h);
    if lhs > rhs {
        let crop_w =
            ((f64::from(src_h) * f64::from(req_w)) / f64::from(req_h)).round().clamp(1.0, f64::from(src_w)) as u32;
        ((src_w - crop_w) / 2, 0, crop_w, src_h)
    } else if lhs < rhs {
        let crop_h =
            ((f64::from(src_w) * f64::from(req_h)) / f64::from(req_w)).round().clamp(1.0, f64::from(src_h)) as u32;
        (0, (src_h - crop_h) / 2, src_w, crop_h)
    } else {
        (0, 0, src_w, src_h)
    }
}

struct AxisWeights {
    starts: Vec<usize>,
    lens: Vec<usize>,
    weights: Vec<f32>,
}

/// Builds normalized 1D separable filter weights. Uses area averaging for steep downscales (>= 4x)
/// and widened Lanczos3 for moderate downscales, keeping thumbnails sharp without ringing.
fn build_weights(src_len: u32, dst_len: u32) -> AxisWeights {
    let scale = f64::from(src_len) / f64::from(dst_len);
    let use_area = scale >= 4.0;
    let radius = if use_area { 0.5 * scale } else { 3.0 * scale.max(1.0) };

    let mut starts = Vec::with_capacity(dst_len as usize);
    let mut lens = Vec::with_capacity(dst_len as usize);
    let mut weights = Vec::with_capacity(dst_len as usize * ((radius.ceil() as usize) * 2 + 2));

    for dst in 0..dst_len {
        let center = (f64::from(dst) + 0.5) * scale - 0.5;
        let left = (center - radius).floor().max(0.0) as usize;
        let right = (center + radius).ceil().min(f64::from(src_len - 1)) as usize;
        starts.push(left);
        let begin = weights.len();
        let mut sum = 0.0f64;

        if use_area {
            let box_l = f64::from(dst) * scale;
            let box_r = f64::from(dst + 1) * scale;
            for s in left..=right {
                let overlap = (box_r.min(s as f64 + 1.0) - box_l.max(s as f64)).max(0.0);
                weights.push(overlap as f32);
                sum += overlap;
            }
        } else {
            let inv_scale = 1.0 / scale.max(1.0);
            for s in left..=right {
                let x = (s as f64 - center) * inv_scale;
                let w = lanczos3(x);
                weights.push(w as f32);
                sum += w;
            }
        }

        if sum > 0.0 {
            let inv = (1.0 / sum) as f32;
            for w in &mut weights[begin..] {
                *w *= inv;
            }
        }
        lens.push(weights.len() - begin);
    }

    AxisWeights { starts, lens, weights }
}

#[inline]
fn lanczos3(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-12 {
        return 1.0;
    }
    if ax >= 3.0 {
        return 0.0;
    }
    let pi_x = std::f64::consts::PI * ax;
    let pi_x_3 = pi_x / 3.0;
    (pi_x.sin() / pi_x) * (pi_x_3.sin() / pi_x_3)
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

// Both filters visit source rows in order. Keep only the widest vertical
// footprint and compute each horizontal pass once, including at clipped edges.
fn filter_rows(
    wy: &AxisWeights,
    width: usize,
    channels: usize,
    mut horizontal: impl FnMut(usize, &mut [f32]),
    mut finish: impl FnMut(&[f32], &mut [u8]),
) -> Vec<u8> {
    let rows = wy.lens.iter().copied().max().unwrap_or(0);
    let stride = width * channels;
    let mut ring = vec![0.0; stride * rows];
    let mut acc = vec![0.0; stride];
    let mut out = vec![0; wy.starts.len() * width * 4];
    let mut next = 0;
    let mut weights = wy.weights.as_slice();
    for ((&start, &len), dst) in wy.starts.iter().zip(&wy.lens).zip(out.chunks_exact_mut(width * 4)) {
        acc.fill(0.0);
        let (window, rest) = weights.split_at(len);
        weights = rest;
        for (y, &w) in (start..).zip(window) {
            let offset = (y % rows) * stride;
            let row = &mut ring[offset..offset + stride];
            if y >= next {
                horizontal(y, row);
                next = y + 1;
            }
            for (sum, &v) in acc.iter_mut().zip(row.iter()) {
                *sum += v * w;
            }
        }
        finish(&acc, dst);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn resize_rgb_to_rgba(
    src: &[u8],
    src_stride_px: u32,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let stride = src_stride_px as usize * 3;
    if crop_w == dst_w && crop_h == dst_h {
        let mut out = Vec::with_capacity((dst_w * dst_h * 4) as usize);
        for y in 0..dst_h as usize {
            let row_start = (crop_y as usize + y) * stride + crop_x as usize * 3;
            let row = &src[row_start..row_start + dst_w as usize * 3];
            for px in row.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        return out;
    }

    let wx = build_weights(crop_w, dst_w);
    let wy = build_weights(crop_h, dst_h);

    // Resamples directly in sRGB to match Chromium/Skia's compositor rasterization.
    filter_rows(
        &wy,
        dst_w as usize,
        3,
        |y, tmp_row| {
            let src_row = &src[(crop_y as usize + y) * stride + crop_x as usize * 3..];
            let mut w_off = 0usize;
            for x in 0..dst_w as usize {
                let start = wx.starts[x];
                let len = wx.lens[x];
                let ws = &wx.weights[w_off..w_off + len];
                w_off += len;
                let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
                let mut idx = start * 3;
                for &w in ws {
                    r += f32::from(src_row[idx]) * w;
                    g += f32::from(src_row[idx + 1]) * w;
                    b += f32::from(src_row[idx + 2]) * w;
                    idx += 3;
                }
                let o = x * 3;
                tmp_row[o] = r;
                tmp_row[o + 1] = g;
                tmp_row[o + 2] = b;
            }
        },
        |row_acc, out_row| {
            for (rgb, dst) in row_acc.as_chunks::<3>().0.iter().zip(out_row.as_chunks_mut::<4>().0.iter_mut()) {
                dst[0] = clamp_u8(rgb[0]);
                dst[1] = clamp_u8(rgb[1]);
                dst[2] = clamp_u8(rgb[2]);
                dst[3] = 255;
            }
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn resize_rgba_premul(
    src: &[u8],
    src_stride_px: u32,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let stride = src_stride_px as usize * 4;
    if crop_w == dst_w && crop_h == dst_h {
        let mut out = Vec::with_capacity((dst_w * dst_h * 4) as usize);
        for y in 0..dst_h as usize {
            let row_start = (crop_y as usize + y) * stride + crop_x as usize * 4;
            out.extend_from_slice(&src[row_start..row_start + dst_w as usize * 4]);
        }
        return out;
    }

    let wx = build_weights(crop_w, dst_w);
    let wy = build_weights(crop_h, dst_h);

    // Premultiply alpha in sRGB before filtering so transparent edges do not bleed halos.
    filter_rows(
        &wy,
        dst_w as usize,
        4,
        |y, tmp_row| {
            let src_row = &src[(crop_y as usize + y) * stride + crop_x as usize * 4..];
            let mut w_off = 0usize;
            for x in 0..dst_w as usize {
                let start = wx.starts[x];
                let len = wx.lens[x];
                let ws = &wx.weights[w_off..w_off + len];
                w_off += len;
                let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                let mut idx = start * 4;
                for &w in ws {
                    let af = f32::from(src_row[idx + 3]) * (1.0 / 255.0);
                    let aw = af * w;
                    r += f32::from(src_row[idx]) * aw;
                    g += f32::from(src_row[idx + 1]) * aw;
                    b += f32::from(src_row[idx + 2]) * aw;
                    a += f32::from(src_row[idx + 3]) * w;
                    idx += 4;
                }
                let o = x * 4;
                tmp_row[o] = r;
                tmp_row[o + 1] = g;
                tmp_row[o + 2] = b;
                tmp_row[o + 3] = a;
            }
        },
        |row_acc, out_row| {
            for (px, dst) in row_acc.as_chunks::<4>().0.iter().zip(out_row.as_chunks_mut::<4>().0.iter_mut()) {
                let alpha = px[3].clamp(0.0, 255.0);
                if alpha > 0.5 {
                    let inv = 255.0 / alpha;
                    dst[0] = clamp_u8(px[0] * inv);
                    dst[1] = clamp_u8(px[1] * inv);
                    dst[2] = clamp_u8(px[2] * inv);
                    dst[3] = clamp_u8(alpha);
                } else {
                    dst.fill(0);
                }
            }
        },
    )
}

#[test]
fn resizing_keeps_only_the_active_rows_and_preserves_filter_order() {
    for (src, dst) in [(640, 300), (640, 48), (97, 96), (4096, 1), (31, 8)] {
        let wy = build_weights(src, dst);
        let mut count = 0;
        let mut offset = 0;
        let mut line = 0;
        let pixel = |i: usize| (i % 251) as f32;
        filter_rows(
            &wy,
            1,
            3,
            |i, row| {
                assert_eq!(i, count);
                count += 1;
                row.fill(pixel(i));
            },
            |row, _| {
                let start = wy.starts[line];
                let end = offset + wy.lens[line];
                let expected = (start..).zip(&wy.weights[offset..end]).fold(0., |s, (i, w)| s + pixel(i) * w);
                assert_eq!(row, &[expected; 3]);
                offset = end;
                line += 1;
            },
        );
        assert_eq!(count, src as usize);
        assert_eq!(line, dst as usize);
        if dst == 300 {
            assert!(wy.lens.iter().copied().max().unwrap() <= 15);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn a_file_deleted_before_it_was_counted_is_not_counted() {
        let dir = std::env::temp_dir().join(format!("gravify-pictures-{}", std::process::id()));
        let cache = DiskCache::open(dir.clone(), 1000);
        let (gone, there) = (DiskCache::key_for_url("gone"), DiskCache::key_for_url("there"));
        cache.enter(&gone, 9);
        cache.put(&there, &[1; 7]);
        assert_eq!((cache.len(), cache.total_bytes()), (1, 7));
        let _ = fs::remove_dir_all(dir);
    }

    fn tiny_jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_fn(16, 16, |x, y| image::Rgb([(x * 8) as u8, (y * 8) as u8, 128]));
        let mut out = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80);
        enc.encode_image(&img).unwrap();
        out
    }

    fn start_gated_server(
        rt: &tokio::runtime::Runtime,
        block_entered: Arc<Notify>,
        block_release: Arc<Notify>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let body = Arc::new(tiny_jpeg());
        let order = Arc::new(Mutex::new(Vec::<String>::new()));
        let order_bg = order.clone();
        let addr = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let body = body.clone();
                    let order = order_bg.clone();
                    let entered = block_entered.clone();
                    let release = block_release.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = stream.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path =
                                req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
                            order.lock().unwrap().push(path.clone());
                            if path == "/busy.jpg" && order.lock().unwrap().iter().filter(|p| **p == path).count() < 3 {
                                let busy = "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\n\r\n";
                                let _ = stream.write_all(busy.as_bytes()).await;
                                continue;
                            }
                            if path.starts_with("/block") {
                                entered.notify_one();
                                release.notified().await;
                            }
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                                body.len()
                            );
                            if stream.write_all(header.as_bytes()).await.is_err()
                                || stream.write_all(&body).await.is_err()
                            {
                                break;
                            }
                        }
                    });
                }
            });
            addr
        });
        (format!("http://{addr}"), order)
    }

    fn service(
        rt: &tokio::runtime::Runtime,
        dir: &std::path::Path,
    ) -> (PictureService, std_mpsc::Receiver<PictureAnswer>) {
        let (tx, rx) = std_mpsc::channel();
        let config = PictureConfig { cache_dir: dir.join("cache"), downloads: 3, ..Default::default() };
        let gate = HostGate::new(config.downloads);
        (PictureService::start_inner(config, gate, rt.handle(), tx, Arc::new(|| {}), None), rx)
    }

    #[test]
    fn a_picture_on_the_screen_does_not_wait_for_those_that_nobody_sees_yet() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let (base, order) = start_gated_server(&rt, Default::default(), Default::default());
        let (svc, rx) = service(&rt, dir.path());
        let req = |path: &str| PictureRequest { url: format!("{base}{path}").into(), px: (32, 32), high: false };
        for i in 0..6 {
            svc.request_with_priority(req(&format!("/block{i}.jpg")), PicturePriority::Low);
            svc.prefetch_to_disk(format!("{base}/block-disk{i}.jpg").into());
        }
        // None of them is answered.
        let until = Instant::now() + Duration::from_secs(5);
        while order.lock().unwrap().len() < 2 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        svc.request(req("/seen.jpg"));
        let first = rx.recv_timeout(Duration::from_secs(5)).expect("it has a place of its own");
        assert!(first.request == req("/seen.jpg") && first.picture.is_some());
        svc.close();
    }

    #[test]
    fn a_picture_that_the_server_was_too_busy_for_still_comes() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let (base, order) = start_gated_server(&rt, Default::default(), Default::default());
        let (svc, rx) = service(&rt, dir.path());
        let start = Instant::now();
        svc.request(PictureRequest { url: format!("{base}/busy.jpg").into(), px: (32, 32), high: false });
        let answer = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(answer.picture.is_some(), "one refusal must not leave the box empty");
        assert_eq!(order.lock().unwrap().len(), 3);
        assert!(start.elapsed() >= Duration::from_secs(3), "it waits one second, then two");
        svc.close();
    }

    #[test]
    fn a_refusal_counts_once_for_all_that_were_under_way_and_doubles_from_then_on() {
        let secs = Duration::from_secs;
        let mut busy = Busy::default();
        let sent = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!([(); 12].map(|_| busy.refused(sent, None)), [secs(1); 12]);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(busy.refused(Instant::now(), None), secs(2));
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(busy.refused(Instant::now(), Some(secs(30))), secs(30));
        busy.answered(sent);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(busy.refused(Instant::now(), None), secs(8), "an old answer does not end it");
        std::thread::sleep(Duration::from_millis(2));
        busy.answered(Instant::now());
        assert_eq!(busy.refused(Instant::now(), None), secs(1));
    }

    /// Forces A to be mid-disk-lookup while `keep_only(&[C])` runs, then releases A into `Stage::Download`
    /// while C is still waiting for its disk lookup. Download must still pick C before A.
    #[test]
    fn demoted_during_disk_lookup_waits_for_wanted_picture_before_downloading() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let block_entered = Arc::new(Notify::new());
        let block_release = Arc::new(Notify::new());
        let look_entered = Arc::new(Notify::new());
        let look_release = Arc::new(Notify::new());
        let (base, http_order) = start_gated_server(&rt, block_entered.clone(), block_release.clone());

        let (tx, rx) = std_mpsc::channel();
        let cache_dir = dir.path().join("cache");
        let cfg = PictureConfig { cache_dir, workers: 1, downloads: 1, ..Default::default() };

        let req = |path: &str| PictureRequest { url: format!("{base}{path}").into(), px: (32, 32), high: false };
        let r_block = req("/block.jpg");
        let r_a = req("/a.jpg");
        let r_c = req("/c.jpg");

        let svc = PictureService::start_inner(
            cfg,
            HostGate::new(6),
            rt.handle(),
            tx,
            Arc::new(|| {}),
            Some((r_a.url.clone(), look_entered.clone(), look_release.clone())),
        );

        svc.request(r_block.clone());
        rt.block_on(block_entered.notified());

        // Hold A inside Stage::Look while queueing C and calling keep_only(&[C]).
        svc.request(r_a.clone());
        rt.block_on(look_entered.notified());
        svc.request(r_c.clone());
        svc.keep_only(std::slice::from_ref(&r_c));

        // Let A finish its disk miss and enter Stage::Download before C even starts Stage::Look,
        // then immediately free the download worker.
        look_release.notify_one();
        block_release.notify_one();

        let mut received = Vec::new();
        for _ in 0..3 {
            let ans = rx.recv_timeout(Duration::from_secs(5)).expect("picture answer");
            assert!(ans.picture.is_some());
            received.push(ans.request);
        }
        svc.close();

        assert_eq!(*http_order.lock().unwrap(), vec!["/block.jpg", "/c.jpg", "/a.jpg"]);
        assert_eq!(received[0], r_block);
    }

    /// Forces A to be demoted by `keep_only(&[])` while inside `Stage::Look`; once A enters `Stage::Download`,
    /// a newer Normal-priority request C must still download ahead of demoted A.
    #[test]
    fn demoted_during_disk_lookup_loses_to_newer_normal_request() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let block_entered = Arc::new(Notify::new());
        let block_release = Arc::new(Notify::new());
        let look_entered = Arc::new(Notify::new());
        let look_release = Arc::new(Notify::new());
        let (base, http_order) = start_gated_server(&rt, block_entered.clone(), block_release.clone());

        let (tx, rx) = std_mpsc::channel();
        let cache_dir = dir.path().join("cache");
        let cfg = PictureConfig { cache_dir, workers: 2, downloads: 1, ..Default::default() };

        let req = |path: &str| PictureRequest { url: format!("{base}{path}").into(), px: (32, 32), high: false };
        let r_block = req("/block.jpg");
        let r_a = req("/a.jpg");
        let r_c = req("/c.jpg");

        let svc = PictureService::start_inner(
            cfg,
            HostGate::new(6),
            rt.handle(),
            tx,
            Arc::new(|| {}),
            Some((r_a.url.clone(), look_entered.clone(), look_release.clone())),
        );

        svc.request(r_block.clone());
        rt.block_on(block_entered.notified());

        svc.request(r_a.clone());
        rt.block_on(look_entered.notified());
        // Demote A while it is in-flight in Stage::Look, then let it land in Stage::Download.
        svc.keep_only(&[]);
        look_release.notify_one();
        // Queue a fresh Normal-priority C after A was demoted, wait until both A and C are in Stage::Download.
        svc.request(r_c.clone());
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let ready = {
                let q = svc.inner.queue.lock().unwrap();
                q.queued.get(&r_a).is_some_and(|i| i.stage == Stage::Download)
                    && q.queued.get(&r_c).is_some_and(|i| i.stage == Stage::Download)
            };
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        block_release.notify_one();

        for _ in 0..3 {
            let ans = rx.recv_timeout(Duration::from_secs(5)).expect("picture answer");
            assert!(ans.picture.is_some());
        }
        svc.close();

        assert_eq!(*http_order.lock().unwrap(), vec!["/block.jpg", "/c.jpg", "/a.jpg"]);
    }
}
