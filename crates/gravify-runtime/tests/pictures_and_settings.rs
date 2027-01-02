//! Tests for pictures (HTTP, file://, data:, JPEG/PNG/WebP, cover crop, size limits, disk LRU limit,
//! killed write recovery, URL deduplication, priority ordering, latency & 500-cover memory benchmarks)
//! and settings (versioning, unknown-field survival, atomic replace, broken file recovery, debounce).

use async_trait::async_trait;
use base64::Engine;
use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_runtime::pictures::{decode_and_scale, DiskCache, PictureConfig};
use gravify_runtime::settings::{AudioQuality, Settings, SettingsFile, SettingsStore};
use gravify_runtime::{Beginning, Runtime, RuntimeConfig};
use gravify_state::settings::Password;
use gravify_state::{Effect, LeftState, PictureRequest, RightPanel, SavedPanels, SettingsTask};
use image::{ImageBuffer, ImageFormat, Rgb, Rgba};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

struct DummyTransport;

#[async_trait]
impl Transport for DummyTransport {
    async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
        Err(ApiError::Network("unused".into()))
    }
}

fn make_jpeg(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(w, h, |x, y| {
        let r = ((x.wrapping_mul(3) + u32::from(seed) * 17) & 0xff) as u8;
        let g = ((y.wrapping_mul(5) + u32::from(seed) * 31) & 0xff) as u8;
        let b = (((x ^ y) + u32::from(seed) * 13) & 0xff) as u8;
        Rgb([r, g, b])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

fn make_png_rgba(w: u32, h: u32) -> Vec<u8> {
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(w, h, |x, y| {
        if x < w / 2 {
            Rgba([240, 40, 40, 255])
        } else if y < h / 2 {
            Rgba([40, 220, 40, 128])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn make_webp(w: u32, h: u32) -> Vec<u8> {
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(w, h, |x, y| Rgba([(x * 4) as u8, (y * 4) as u8, 180, 255]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::WebP).unwrap();
    out.into_inner()
}

struct LocalHttpServer {
    addr: std::net::SocketAddr,
    hits: Arc<Mutex<HashMap<String, usize>>>,
    stop: Arc<Notify>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LocalHttpServer {
    fn start(
        routes: HashMap<String, (u16, String, Vec<u8>)>,
        delay_per_path: HashMap<String, Duration>,
        gate_path: Option<(String, Arc<Notify>, Arc<Notify>)>,
    ) -> Self {
        let hits = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(Notify::new());

        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
        let hits_bg = hits.clone();
        let stop_bg = stop.clone();

        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                addr_tx.send(addr).unwrap();
                let routes = Arc::new(routes);
                let delays = Arc::new(delay_per_path);
                let gate = Arc::new(gate_path);

                loop {
                    tokio::select! {
                        _ = stop_bg.notified() => break,
                        accepted = listener.accept() => {
                            let Ok((mut sock, _)) = accepted else { break };
                            let routes = routes.clone();
                            let delays = delays.clone();
                            let gate = gate.clone();
                            let hits = hits_bg.clone();
                            tokio::spawn(async move {
                                let mut buf = [0u8; 4096];
                                let n = sock.read(&mut buf).await.unwrap_or(0);
                                if n == 0 { return; }
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let path = req
                                    .lines()
                                    .next()
                                    .and_then(|l| l.split_whitespace().nth(1))
                                    .unwrap_or("/")
                                    .to_string();

                                *hits.lock().unwrap().entry(path.clone()).or_insert(0) += 1;

                                if let Some((gpath, entered, release)) = gate.as_ref() {
                                    if *gpath == path {
                                        entered.notify_waiters();
                                        release.notified().await;
                                    }
                                }
                                if let Some(d) = delays.get(&path) {
                                    tokio::time::sleep(*d).await;
                                }

                                let route = path.split('?').next().unwrap_or(&path);
                                let (status, ct, body) = routes.get(route).cloned().unwrap_or_else(|| {
                                    (404, "text/plain".into(), b"not found".to_vec())
                                });
                                let header = format!(
                                    "HTTP/1.1 {status} OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    body.len() + usize::from(path == "/short")
                                );
                                let _ = sock.write_all(header.as_bytes()).await;
                                let _ = sock.write_all(&body).await;
                            });
                        }
                    }
                }
            });
        });

        let addr = addr_rx.recv().unwrap();
        Self { addr, hits, stop, thread: Some(thread) }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    fn hits_for(&self, path: &str) -> usize {
        self.hits.lock().unwrap().get(path).copied().unwrap_or(0)
    }
}

impl Drop for LocalHttpServer {
    fn drop(&mut self) {
        self.stop.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Picture decode, formats, cover crop, size limits, file:// & data: URLs

/// The cover in a file that a stranger gave.
#[test]
fn no_cover_breaks_it_or_takes_long() {
    let mut seed = 0x6a61_6d05_u64;
    let mut dice = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize % below
    };
    let good = [make_jpeg(64, 64, 1), make_png_rgba(64, 64), make_webp(64, 64)];
    let mut decoded = 0;
    for round in 0..3000 {
        let mut data = good[round % 3].clone();
        for _ in 0..1 + dice(4) {
            let at = if dice(2) == 0 { dice(data.len().min(64)) } else { dice(data.len()) };
            data[at] = [0, 255, dice(256) as u8][dice(3)];
        }
        let began = std::time::Instant::now();
        let picture = std::panic::catch_unwind(|| decode_and_scale(&data, (48, 48), 4096, 64 * 1024 * 1024));
        // A panic ends in the thread that decodes, and the picture is missing. That is no reason to fail, a long time is.
        decoded += usize::from(matches!(picture, Ok(Some(_))));
        assert!(began.elapsed() < std::time::Duration::from_secs(5), "{round}");
    }
    assert!(decoded > 100, "{decoded}");
}

#[test]
fn decodes_jpeg_png_webp_cover_crops_respects_limits_and_local_urls() {
    // 1. JPEG, PNG (alpha), WebP decode + cover crop + no upscaling.
    let wide_jpg = make_jpeg(200, 100, 1);
    let pic = decode_and_scale(&wide_jpg, (50, 50), 4096, 64 * 1024 * 1024).unwrap();
    assert_eq!((pic.width, pic.height), (50, 50));
    assert_eq!(pic.rgba.len(), 50 * 50 * 4);
    assert!(pic.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255));

    // Smaller original (32x32) requested at 120x120 is not upscaled.
    let small_png = make_png_rgba(32, 32);
    let pic_small = decode_and_scale(&small_png, (120, 120), 4096, 64 * 1024 * 1024).unwrap();
    assert_eq!((pic_small.width, pic_small.height), (32, 32));
    // Verify transparent pixel stays alpha 0 and opaque stays 255.
    assert_eq!(pic_small.rgba[3], 255);
    assert_eq!(pic_small.rgba[(31 * 32 + 31) * 4 + 3], 0);

    // WebP downscale.
    let webp = make_webp(128, 128);
    let pic_webp = decode_and_scale(&webp, (48, 48), 4096, 64 * 1024 * 1024).unwrap();
    assert_eq!((pic_webp.width, pic_webp.height), (48, 48));

    // Dimension limit rejects oversized images before allocating full buffer.
    assert!(decode_and_scale(&wide_jpg, (50, 50), 150, 64 * 1024 * 1024).is_none());
    // Byte limit rejects images whose decoded RGBA exceeds budget.
    assert!(decode_and_scale(&wide_jpg, (50, 50), 4096, 10_000).is_none());

    // 2. Local file:// and data: URLs through Runtime.
    let dir = TempDir::new().unwrap();
    let local_path = dir.path().join("cover.png");
    fs::write(&local_path, &small_png).unwrap();
    let file_url = url::Url::from_file_path(&local_path).unwrap().to_string();
    let data_url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&small_png));

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    let rt = Runtime::start(cfg, || {}).unwrap();

    rt.request_picture(PictureRequest { url: file_url.clone().into(), px: (24, 24), high: false });
    rt.request_picture(PictureRequest { url: data_url.clone().into(), px: (16, 16), high: false });

    let mut got = HashMap::new();
    for _ in 0..2 {
        let ans = rt.pictures.recv_timeout(Duration::from_secs(3)).unwrap();
        let p = ans.picture.expect("local picture decoded");
        got.insert(ans.request.url.to_string(), (p.width, p.height));
    }
    assert_eq!(got[&file_url], (24, 24));
    assert_eq!(got[&data_url], (16, 16));
}

// ---------------------------------------------------------------------------
// Disk cache LRU limit & killed-write recovery

#[test]
fn disk_cache_enforces_limit_evicting_oldest_use_and_recovers_killed_writes() {
    let dir = TempDir::new().unwrap();
    let cache_dir = dir.path().join("pics");
    fs::create_dir_all(&cache_dir).unwrap();

    // Simulate a killed write leaving a partial .tmp file on disk.
    let orphan_tmp = cache_dir.join(format!("{}.img.1234.1.tmp", DiskCache::key_for_url("partial")));
    fs::write(&orphan_tmp, b"partial-corrupt-bytes").unwrap();

    let cache = DiskCache::open(cache_dir.clone(), 2500);
    assert!(!orphan_tmp.exists(), "leftover .tmp from killed write must be removed on open");

    let k1 = DiskCache::key_for_url("https://img.local/1");
    let k2 = DiskCache::key_for_url("https://img.local/2");
    let k3 = DiskCache::key_for_url("https://img.local/3");

    cache.put(&k1, &vec![1u8; 1000]);
    cache.put(&k2, &vec![2u8; 1000]);
    assert_eq!(cache.total_bytes(), 2000);

    // Use k1 so k2 becomes the oldest used entry.
    assert_eq!(cache.get(&k1).unwrap().len(), 1000);

    // Inserting k3 (1000 bytes -> 3000 > 2500) must evict k2, keeping k1 and k3!
    cache.put(&k3, &vec![3u8; 1000]);
    assert!(cache.total_bytes() <= 2500);
    assert!(cache.get(&k1).is_some(), "recently used k1 should survive");
    assert!(cache.get(&k2).is_none(), "least recently used k2 should be evicted");
    assert!(cache.get(&k3).is_some(), "newly inserted k3 should survive");
}

#[test]
fn clearing_the_pictures_leaves_what_is_not_ours_and_goes_on_working() {
    let dir = TempDir::new().unwrap();
    let cache = DiskCache::open(dir.path().into(), 2500);
    let (a, b) = (DiskCache::key_for_url("a"), DiskCache::key_for_url("b"));
    cache.put(&a, &[1; 1000]);
    cache.put(&b, &[1; 1000]);
    fs::write(dir.path().join("mine.img"), b"x").unwrap();
    fs::remove_file(dir.path().join(format!("{b}.img"))).unwrap();
    cache.clear();
    assert_eq!((cache.len(), cache.total_bytes()), (0, 0));
    assert!(cache.get(&a).is_none());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    cache.put(&a, &[2; 500]);
    assert_eq!(cache.total_bytes(), 500);
}

#[test]
fn a_chosen_cache_folder_is_used_from_the_next_start_on() {
    let dir = TempDir::new().unwrap();
    let chosen = dir.path().join("chosen");
    fs::create_dir_all(&chosen).unwrap();
    fs::write(chosen.join("mine.txt"), b"x").unwrap();
    let start = || {
        let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), false);
        cfg.settings_path = dir.path().join("settings.json");
        cfg.pictures.cache_dir = dir.path().join("usual");
        Runtime::start(cfg, || {}).unwrap()
    };
    let key = DiskCache::key_for_url("a");
    let rt = start();
    rt.update_settings(|s| s.cache_dir = Some(chosen.to_string_lossy().into_owned()));
    rt.picture_service().cache().put(&key, &[1; 10]);
    assert!(rt.cache_dir().is_none(), "not before the restart");
    rt.shutdown();

    let rt = start();
    assert_eq!(rt.cache_dir(), Some(chosen.join("gravify").as_path()));
    assert!(rt.picture_service().cache().is_empty(), "nothing is moved");
    rt.picture_service().cache().put(&key, &[1; 10]);
    assert!(chosen.join("gravify").join("pictures").join(format!("{key}.img")).is_file());
    assert_eq!(fs::read_dir(&chosen).unwrap().count(), 2);
    rt.shutdown();

    fs::rename(&chosen, dir.path().join("unplugged")).unwrap();
    let rt = start();
    assert!(rt.cache_dir().is_none(), "a folder that is gone is not made again");
    assert_eq!(rt.picture_service().cache().len(), 1);
    rt.shutdown();
}

#[test]
fn the_proxy_password_is_kept_but_not_in_the_settings() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), false);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("pictures");
    let rt = Runtime::start(cfg, || {}).unwrap();
    rt.update_settings(|s| s.proxy.host = "proxy.test".into());
    for typed in ["s", "se", "secret-word"] {
        rt.send(Effect::SettingsTask(SettingsTask::ProxyPassword(Password(typed.into()))));
    }
    rt.shutdown();
    let file = dir.path().join("proxy-password.json");
    match gravify_api::proxy::read_password(&file) {
        Some(kept) => assert_eq!(kept.as_str(), "secret-word"),
        // A Linux without a keyring, as in CI, has no safe place. Then nothing is written at all.
        None => assert!(cfg!(target_os = "linux") && !file.exists()),
    }
    let settings = fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains("proxy.test") && !settings.contains("secret-word"));
}

#[test]
fn corrupted_disk_cache_entry_is_evicted_and_refetched() {
    let dir = TempDir::new().unwrap();
    let jpg = make_jpeg(64, 64, 9);
    let mut routes = HashMap::new();
    routes.insert("/cover.jpg".into(), (200, "image/jpeg".into(), jpg));
    let server = LocalHttpServer::start(routes, HashMap::new(), None);
    let url = server.url("/cover.jpg");

    let cache_dir = dir.path().join("cache");
    fs::create_dir_all(&cache_dir).unwrap();
    let key = DiskCache::key_for_url(&url);
    fs::write(cache_dir.join(format!("{key}.img")), b"not-a-valid-image").unwrap();

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = cache_dir;
    let rt = Runtime::start(cfg, || {}).unwrap();

    rt.request_picture(PictureRequest { url: url.into(), px: (48, 48), high: false });
    let ans = rt.pictures.recv_timeout(Duration::from_secs(3)).unwrap();
    let pic = ans.picture.expect("re-fetched valid image after corrupt cache");
    assert_eq!((pic.width, pic.height), (48, 48));
    assert_eq!(server.hits_for("/cover.jpg"), 1);
}

// ---------------------------------------------------------------------------
// URL deduplication & Priority ordering (keep_only)

#[test]
fn concurrent_requests_for_same_url_download_once() {
    let dir = TempDir::new().unwrap();
    let jpg = make_jpeg(200, 200, 3);
    let mut routes = HashMap::new();
    routes.insert("/dup.jpg".into(), (200, "image/jpeg".into(), jpg));
    let mut delays = HashMap::new();
    delays.insert("/dup.jpg".into(), Duration::from_millis(80));
    let server = LocalHttpServer::start(routes, delays, None);
    let url: Arc<str> = server.url("/dup.jpg").into();

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    let rt = Runtime::start(cfg, || {}).unwrap();

    // Exact same request twice + same URL at a different size -> still ONE HTTP download.
    rt.request_picture(PictureRequest { url: url.clone(), px: (48, 48), high: false });
    rt.request_picture(PictureRequest { url: url.clone(), px: (48, 48), high: false });
    rt.request_picture(PictureRequest { url: url.clone(), px: (120, 120), high: false });

    let mut sizes = Vec::new();
    for _ in 0..2 {
        let ans = rt.pictures.recv_timeout(Duration::from_secs(3)).unwrap();
        let p = ans.picture.unwrap();
        sizes.push((p.width, p.height));
    }
    sizes.sort();
    assert_eq!(sizes, vec![(48, 48), (120, 120)]);
    assert_eq!(server.hits_for("/dup.jpg"), 1, "same URL requested concurrently must download once");
}

#[test]
fn wanted_pictures_go_before_scrolled_away_ones() {
    let dir = TempDir::new().unwrap();
    let jpg = make_jpeg(64, 64, 5);
    let mut routes = HashMap::new();
    for name in ["/block.jpg", "/a.jpg", "/b.jpg", "/c.jpg", "/d.jpg"] {
        routes.insert(name.into(), (200, "image/jpeg".into(), jpg.clone()));
    }
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let server =
        LocalHttpServer::start(routes, HashMap::new(), Some(("/block.jpg".into(), entered.clone(), release.clone())));

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    // One at a time, so the order is the order of the queue.
    cfg.pictures.workers = 1;
    cfg.pictures.downloads = 1;
    let rt = Runtime::start(cfg, || {}).unwrap();

    let req = |path: &str| PictureRequest { url: server.url(path).into(), px: (32, 32), high: false };
    let r_block = req("/block.jpg");
    let r_a = req("/a.jpg");
    let r_b = req("/b.jpg");
    let r_c = req("/c.jpg");
    let r_d = req("/d.jpg");

    rt.request_picture(r_block.clone());
    // Wait until worker is inside the blocked HTTP handler.
    while server.hits_for("/block.jpg") == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }

    // Queue A, B, C, D while worker is busy, then mark only C and D as still wanted.
    rt.request_picture(r_a.clone());
    rt.request_picture(r_b.clone());
    rt.request_picture(r_c.clone());
    rt.request_picture(r_d.clone());
    rt.keep_only_pictures(&[r_c.clone(), r_d.clone()]);

    // Unblock worker and verify C and D arrive before A and B.
    release.notify_one();

    let mut order = Vec::new();
    for _ in 0..5 {
        let ans = rt.pictures.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(ans.picture.is_some());
        order.push(ans.request);
    }
    assert_eq!(order[0], r_block);
    let pos = |r: &PictureRequest| order.iter().position(|x| x == r).unwrap();
    assert!(pos(&r_c) < pos(&r_a) && pos(&r_c) < pos(&r_b), "wanted C must precede scrolled A/B: {order:?}");
    assert!(pos(&r_d) < pos(&r_a) && pos(&r_d) < pos(&r_b), "wanted D must precede scrolled A/B: {order:?}");
}

#[test]
fn a_slow_download_does_not_hold_up_what_is_on_the_disk() {
    let dir = TempDir::new().unwrap();
    let jpg = make_jpeg(64, 64, 5);
    let routes = ["/slow.jpg", "/known.jpg"].map(|n| (n.into(), (200, "image/jpeg".into(), jpg.clone()))).into();
    let (entered, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let gate = ("/slow.jpg".into(), entered, release.clone());
    let server = LocalHttpServer::start(routes, HashMap::new(), Some(gate));

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    cfg.pictures.workers = 1;
    let rt = Runtime::start(cfg, || {}).unwrap();
    let req = |path: &str, px| PictureRequest { url: server.url(path).into(), px: (px, px), high: false };
    let next = || rt.pictures.recv_timeout(Duration::from_secs(5)).expect("a picture").request;

    rt.request_picture(req("/known.jpg", 32));
    assert_eq!(next(), req("/known.jpg", 32));
    rt.request_picture(req("/slow.jpg", 32));
    while server.hits_for("/slow.jpg") == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    rt.request_picture(req("/known.jpg", 16));
    assert_eq!(next(), req("/known.jpg", 16));
    release.notify_one();
    assert_eq!(next(), req("/slow.jpg", 32));
    assert_eq!(server.hits_for("/known.jpg"), 1);
}

#[test]
fn two_sizes_of_a_picture_are_downloaded_once_even_one_after_the_other() {
    let dir = TempDir::new().unwrap();
    let routes = [("/slow.jpg".to_string(), (200, "image/jpeg".to_string(), make_jpeg(64, 64, 5)))].into();
    let (entered, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let server = LocalHttpServer::start(routes, HashMap::new(), Some(("/slow.jpg".into(), entered, release.clone())));
    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    cfg.pictures.downloads = 1;
    let rt = Runtime::start(cfg, || {}).unwrap();
    let req = |px| PictureRequest { url: server.url("/slow.jpg").into(), px: (px, px), high: false };
    rt.request_picture(req(32));
    while server.hits_for("/slow.jpg") == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    // It is not on the disk yet, so it waits for the only worker that downloads.
    rt.request_picture(req(16));
    std::thread::sleep(Duration::from_millis(200));
    release.notify_one();
    for _ in 0..2 {
        assert!(rt.pictures.recv_timeout(Duration::from_secs(5)).expect("a picture").picture.is_some());
    }
    assert_eq!(server.hits_for("/slow.jpg"), 1);
}

// ---------------------------------------------------------------------------
// Settings: unknown fields survive, broken file set aside, debounced writes & flush

#[test]
fn settings_unknown_fields_survive_broken_file_set_aside_and_debounced_writes_flush() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");

    // 1. Broken JSON never crashes and is moved aside.
    fs::write(&path, b"{ broken json !!!").unwrap();
    let loaded = Settings::load(&path);
    assert_eq!(loaded.settings.version, 1);
    let backup = loaded.broken_backup.expect("broken settings file must be set aside");
    assert!(backup.exists(), "backup file should exist at {}", backup.display());
    assert!(!path.exists(), "original broken path was moved aside");

    // 2. Unknown fields survive round-trip.
    let raw = r#"{
        "version": 1,
        "volume": 0.42,
        "streaming_quality": "very_high",
        "future_flag": true,
        "future_nested": { "alpha": 7 },
        "panels": { "future_setting": true, "left": "Collapsed", "right": "Queue" }
    }"#;
    fs::write(&path, raw).unwrap();
    let loaded2 = Settings::load(&path);
    assert!(loaded2.broken_backup.is_none());
    assert!((loaded2.settings.volume - 0.42).abs() < 1e-6);
    assert_eq!(loaded2.settings.streaming_quality, AudioQuality::VeryHigh);
    assert_eq!(loaded2.settings.panels.left, LeftState::Collapsed);
    assert_eq!(loaded2.settings.panels.right, Some(RightPanel::Queue));

    // 3. Debounced writes coalesce and flush on shutdown.
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let store = SettingsStore::open(path.clone(), rt.handle().clone(), Duration::from_secs(1), Default::default());
    store.update(|s| s.volume = 0.75);
    store.save_panels(SavedPanels {
        library: Default::default(),
        left: LeftState::Default,
        left_default: Some(320),
        left_expanded: None,
        right: Some(RightPanel::NowPlaying),
        right_width: Some(340),
        ..Default::default()
    });

    // Immediately after update (before 1s debounce), disk still has old value.
    let on_disk_before: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!((on_disk_before["volume"].as_f64().unwrap() - 0.42).abs() < 1e-3);

    // Shutdown flushes immediately without waiting the full second.
    rt.block_on(store.shutdown()).unwrap();
    let on_disk_after: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!((on_disk_after["volume"].as_f64().unwrap() - 0.75).abs() < 1e-3);
    assert_eq!(on_disk_after["future_flag"], Value::Bool(true));
    assert_eq!(on_disk_after["future_nested"]["alpha"], Value::from(7));
    assert_eq!(on_disk_after["panels"]["future_setting"], Value::Bool(true));
    assert_eq!(on_disk_after["panels"]["left_default"], Value::from(320));
}

#[test]
fn one_damaged_value_does_not_take_the_others_along() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let raw = r#"{
        "version": 1, "volume": "loud", "gapless": false, "streaming_quality": "enormous", "language": "tr",
        "equalizer_bands": [1, 2, 3], "proxy": { "mode": "http", "host": "here", "port": "many" },
        "local_file_sources": ["D:/Songs"], "zoom_percent": 0, "future_flag": true
    }"#;
    fs::write(&path, raw).unwrap();
    let loaded = Settings::load(&path);
    let (s, usual) = (&loaded.settings, Settings::default());
    assert_eq!(
        (s.gapless, s.language.as_deref(), &*s.local_file_sources),
        (false, Some("tr"), &["D:/Songs".to_owned()][..])
    );
    assert_eq!((s.volume, s.streaming_quality, s.equalizer_bands), (usual.volume, usual.streaming_quality, [0.; 6]));
    assert_eq!((&*s.proxy.host, s.proxy.port, s.extra["future_flag"].clone()), ("here", None, Value::Bool(true)));
    assert_eq!(s.zoom_percent, 69, "a window with nothing to see could not be repaired");
    // The damaged file is kept for whoever wants to look, and the next start finds the good one.
    assert_eq!(fs::read_to_string(loaded.broken_backup.unwrap()).unwrap(), raw);
    let again = Settings::load(&path);
    assert!(again.broken_backup.is_none());
    assert_eq!((again.settings.gapless, again.settings.zoom_percent), (false, 69));
}

#[test]
fn one_damaged_theme_does_not_take_the_others_along() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let own = |n: usize| {
        let mut theme = gravify_state::theme::built_in()[0].clone();
        (theme.id, theme.name) = (format!("own-{n}"), format!("Mine {n}"));
        serde_json::to_value(theme).unwrap()
    };
    let (mut odd, mut worse) = (own(2), own(4));
    // A newer version may know more kinds, and a color can be mistyped.
    odd["style"]["backdrop"] = "hologram".into();
    odd["schemes"][0]["glow"] = "greenish".into();
    worse = worse["name"].take();
    let raw = serde_json::json!({
        "version": 1, "appearance": { "theme": "own-3", "scheme": "", "own": [own(1), odd, own(3), worse, own(5)] }
    });
    fs::write(&path, raw.to_string()).unwrap();
    let loaded = Settings::load(&path);
    let look = &loaded.settings.appearance;
    assert_eq!(look.theme, "own-3");
    assert_eq!(look.own.iter().map(|t| &*t.name).collect::<Vec<_>>(), ["Mine 1", "Mine 2", "Mine 3", "Mine 5"]);
    assert_eq!(look.own[1].schemes.len(), look.own[0].schemes.len());
    assert_eq!(look.own[1].schemes[0].colors.accent, look.own[0].schemes[0].colors.accent);
    assert_eq!(look.own[2], look.find("own-3").unwrap().clone());
    assert!(loaded.broken_backup.is_some_and(|b| b.exists()));
    assert_eq!(Settings::load(&path).settings.appearance.own.len(), 4, "the next start finds the good ones");
}

/// A virus scanner or a backup can hold the file for a moment.
#[cfg(windows)]
#[test]
fn settings_that_somebody_else_holds_are_neither_lost_nor_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let raw = r#"{ "version": 1, "volume": 0.25, "appearance": { "theme": "nord" } }"#;
    fs::write(&path, raw).unwrap();
    let hold = || fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();

    // For a moment: the start waits for it.
    let held = hold();
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(held);
    });
    assert_eq!(Settings::load(&path).settings.appearance.theme, "nord");
    letting_go.join().unwrap();

    // For longer: it starts with the usual ones, and what was there is kept beside them.
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let held = hold();
    let store = SettingsStore::open(path.clone(), rt.handle().clone(), Duration::from_millis(50), Default::default());
    store.update(|s| s.volume = 0.75);
    assert!(rt.block_on(store.flush()).is_err());
    drop(held);
    assert_eq!(fs::read_to_string(&path).unwrap(), raw);
    // Nobody changes anything again, and it is written all the same.
    let end = Instant::now() + Duration::from_secs(10);
    while Settings::load(&path).settings.volume != 0.75 {
        assert!(Instant::now() < end, "a failed write was never tried again");
        std::thread::sleep(Duration::from_millis(30));
    }
    let names = fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.path());
    let aside: Vec<_> = names.filter(|p| p.to_string_lossy().contains(".broken-")).collect();
    assert_eq!(aside.len(), 1);
    assert_eq!(fs::read_to_string(&aside[0]).unwrap(), raw);
    rt.block_on(store.shutdown()).unwrap();
}

#[test]
fn only_a_new_installation_starts_with_the_theme_of_gravify() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let theme = || Settings::load(&path).settings.appearance.theme;
    assert_eq!(theme(), "gravify");
    assert!(gravify_state::theme::built_in().iter().any(|t| t.id == theme()));
    assert!(!path.exists(), "looking at the settings writes nothing");

    // Everybody who was here before keeps what they had. Older files know nothing of themes.
    for (file, kept) in [
        ("{}", "original"),
        (r#"{ "version": 1, "volume": 0.4 }"#, "original"),
        (r#"{ "version": 1, "appearance": {} }"#, "original"),
        (r#"{ "version": 1, "appearance": { "theme": "original", "scheme": "" } }"#, "original"),
        (r#"{ "version": 1, "appearance": { "theme": "nord", "scheme": "Polar" } }"#, "nord"),
        (r#"{ "version": 1, "volume": "loud", "appearance": { "theme": "nord" } }"#, "nord"),
        ("{ broken", "original"),
    ] {
        fs::write(&path, file).unwrap();
        assert_eq!(theme(), kept, "{file}");
    }

    // The broken one was set aside. The next start finds no file, but it is still the same person.
    assert!(!path.exists());
    assert_eq!(theme(), "original");

    // A new one stays with it once something is saved.
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let theme = || Settings::load(&path).settings.appearance.theme;
    let mut settings = Settings::load(&path).settings;
    settings.volume = 0.3;
    settings.write_atomic(&path).unwrap();
    assert_eq!(theme(), "gravify");
}

#[test]
fn only_a_new_installation_starts_in_the_language_of_the_system() {
    use gravify_state::settings::Language;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    // Who opens links goes the same way: nobody who was here before loses them to an update.
    let open = |system: Option<Language>| {
        let new = Beginning { language: system, links: true };
        let store = SettingsStore::open(path.clone(), rt.handle().clone(), Duration::from_secs(1), new);
        let language = store.snapshot().language();
        assert_eq!(store.snapshot().open_spotify_links, system.is_none());
        rt.block_on(store.shutdown()).unwrap();
        language
    };
    // The system speaks nothing that gravify speaks.
    assert_eq!(open(None), Language::English);
    let _ = fs::remove_file(&path);
    // Somebody who was here before keeps English, also when the file says nothing of a language or cannot be read.
    for file in ["{}", r#"{ "version": 1, "volume": 0.4 }"#, r#"{ "version": 1, "language": null }"#, "{ broken"] {
        fs::write(&path, file).unwrap();
        assert_eq!(open(Some(Language::German)), Language::English, "{file}");
    }
    let _ = fs::remove_file(&path);
    assert_eq!(open(Some(Language::German)), Language::English, "the broken file was set aside, it is the same person");
    fs::write(&path, r#"{ "version": 1, "language": "tr" }"#).unwrap();
    assert_eq!(open(Some(Language::German)), Language::Turkish);

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let new = |language, links| Beginning { language: Some(language), links };
    let store =
        SettingsStore::open(path.clone(), rt.handle().clone(), Duration::from_secs(1), new(Language::German, true));
    assert_eq!(store.snapshot().language(), Language::German);
    assert!(store.snapshot().open_spotify_links);
    // It stays German once anything is saved, whatever the system speaks then.
    store.update(|s| s.volume = 0.3);
    rt.block_on(store.shutdown()).unwrap();
    let store = SettingsStore::open(path, rt.handle().clone(), Duration::from_secs(1), new(Language::French, false));
    assert_eq!(store.snapshot().language(), Language::German);
    assert!(store.snapshot().open_spotify_links);
}

/// Spotify answers in the language of the app: names of days, of sections, of the made-up playlists.
#[test]
fn requests_ask_in_the_language_of_the_settings() {
    #[derive(Default)]
    struct Languages(Mutex<Vec<String>>);
    #[async_trait]
    impl Transport for Languages {
        async fn send(&self, _: TransportRequest) -> Result<TransportResponse, ApiError> {
            Err(ApiError::Network("unused".into()))
        }
        fn set_language(&self, language: &str) {
            self.0.lock().unwrap().push(language.into());
        }
    }
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(Languages::default());
    let mut config = RuntimeConfig::custom(transport.clone(), true);
    config.settings_path = dir.path().join("settings.json");
    config.pictures.cache_dir = dir.path().join("pictures");
    let runtime = Runtime::start(config, || {}).unwrap();
    let last = || transport.0.lock().unwrap().last().cloned();
    assert_eq!(last().as_deref(), Some("en"));
    for language in gravify_state::settings::Language::ALL {
        runtime.update_settings(|s| s.language = Some(language.code().into()));
        assert_eq!(last().as_deref(), Some(language.code()));
    }
}

/// Everything somebody can choose is there again after a restart.
#[test]
fn every_setting_of_the_page_survives_a_restart() {
    use gravify_state::settings::{Autostart, ProxyMode, Switch, VolumeLevel};
    use gravify_state::{Action, App, Setting};
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let mut app = App::new(1200, &SavedPanels::default());
    // These two lock a switch or are locked by one.
    for setting in [Setting::Streaming(AudioQuality::High), Setting::Level(VolumeLevel::Quiet)] {
        app.act(Action::Set(setting), 0.0);
    }
    // A private session locks others, so it comes last.
    let others = Switch::ALL.iter().filter(|s| **s != Switch::Private);
    for &switch in others.chain([&Switch::Private]) {
        let on = switch.read(&app.settings);
        app.act(Action::Set(Setting::Switch(switch, !on)), 0.0);
        assert_eq!(switch.read(&app.settings), !on, "{switch:?}");
    }
    for setting in [
        Setting::Language("tr".into()),
        Setting::Zoom(120),
        Setting::Output(Some("wasapi:x".into())),
        Setting::Preset("rock".into()),
        Setting::Source("D:/Songs".into(), true),
        Setting::CrossfadeMs(7000),
        Setting::Startup(Autostart::Minimized),
        Setting::CacheLimit(2048),
        Setting::ProxyMode(ProxyMode::Socks5),
        Setting::Host("host".into()),
        Setting::Port(Some(1080)),
    ] {
        app.act(Action::Set(setting), 0.0);
    }
    let chosen = &app.settings;
    assert_eq!((chosen.streaming_quality, chosen.volume_level), (AudioQuality::High, VolumeLevel::Quiet));
    assert_eq!((chosen.crossfade_ms, chosen.proxy.port), (7000, Some(1080)));
    app.settings.write_atomic(&path).unwrap();
    let loaded = Settings::load(&path);
    assert!(loaded.broken_backup.is_none());
    assert_eq!(loaded.settings, app.settings);
}

// ---------------------------------------------------------------------------
// Measurements: 640px JPEG -> 48px & 300px latency, and 500-cover memory profile

#[cfg(windows)]
fn process_memory_bytes() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    if ok == 0 {
        return (0, 0);
    }
    (counters.WorkingSetSize as u64, counters.PagefileUsage as u64)
}

#[cfg(not(windows))]
fn process_memory_bytes() -> (u64, u64) {
    (0, 0)
}

#[test]
fn measure_picture_latency_and_500_cover_memory() {
    let dir = TempDir::new().unwrap();
    let jpg_640 = make_jpeg(640, 640, 42);
    let jpg_bytes_len = jpg_640.len();

    let mut routes = HashMap::new();
    routes.insert("/cover640.jpg".into(), (200, "image/jpeg".into(), jpg_640));
    let server = LocalHttpServer::start(routes, HashMap::new(), None);

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    cfg.pictures = PictureConfig { max_cache_bytes: 32 * 1024 * 1024, ..cfg.pictures };
    let rt = Runtime::start(cfg, || {}).unwrap();

    // Warm up Tokio threads & HTTP pool with one throwaway request.
    rt.request_picture(PictureRequest { url: server.url("/cover640.jpg?warmup").into(), px: (48, 48), high: false });
    let _ = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();

    // Measure end-to-end (cold HTTP -> disk cache -> decode -> scale -> pixels) for 640 -> 48 and 640 -> 300.
    let u48 = server.url("/cover640.jpg");
    let t_cold_48 = Instant::now();
    rt.request_picture(PictureRequest { url: u48.clone().into(), px: (48, 48), high: false });
    let a48 = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    let cold_48 = t_cold_48.elapsed();
    assert_eq!(a48.picture.as_ref().map(|p| (p.width, p.height)), Some((48, 48)));

    // Warm disk cache -> 48 px.
    let t_warm_48 = Instant::now();
    rt.request_picture(PictureRequest { url: u48.clone().into(), px: (48, 48), high: false });
    let a48w = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    let warm_48 = t_warm_48.elapsed();
    assert_eq!(a48w.picture.as_ref().map(|p| (p.width, p.height)), Some((48, 48)));

    // A fresh URL for the cold 300 px measurement.
    let u300 = server.url("/cover640.jpg?large");
    let t_cold_300 = Instant::now();
    rt.request_picture(PictureRequest { url: u300.clone().into(), px: (300, 300), high: false });
    let a300 = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    let cold_300 = t_cold_300.elapsed();
    assert_eq!(a300.picture.as_ref().map(|p| (p.width, p.height)), Some((300, 300)));

    let t_warm_300 = Instant::now();
    rt.request_picture(PictureRequest { url: u300.into(), px: (300, 300), high: false });
    let a300w = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    let warm_300 = t_warm_300.elapsed();
    assert_eq!(a300w.picture.as_ref().map(|p| (p.width, p.height)), Some((300, 300)));

    // Measure memory while 500 distinct URLs for a synthetic 640px cover pass through (scaled to 300x300, dropped on receipt).
    let (ws_before, priv_before) = process_memory_bytes();
    let mut ws_peak = ws_before;
    let mut priv_peak = priv_before;

    let t_batch = Instant::now();
    let mut in_flight = 0usize;
    let mut received = 0usize;
    for i in 0..500u32 {
        rt.request_picture(PictureRequest {
            url: server.url(&format!("/cover640.jpg?cover={i}")).into(),
            px: (300, 300),
            high: false,
        });
        in_flight += 1;
        // Drain continuously as a UI loop does (dropping decoded Picture immediately).
        while in_flight >= 16 {
            let ans = rt.pictures.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(ans.picture.is_some());
            drop(ans);
            in_flight -= 1;
            received += 1;
            if received.is_multiple_of(5) {
                let (ws, pv) = process_memory_bytes();
                ws_peak = ws_peak.max(ws);
                priv_peak = priv_peak.max(pv);
            }
        }
    }
    while in_flight > 0 {
        let ans = rt.pictures.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(ans.picture.is_some());
        drop(ans);
        in_flight -= 1;
        received += 1;
    }
    let batch_elapsed = t_batch.elapsed();
    let (ws_after, priv_after) = process_memory_bytes();
    ws_peak = ws_peak.max(ws_after);
    priv_peak = priv_peak.max(priv_after);

    assert_eq!(received, 500);
    println!(
        "BENCH 640px JPEG ({jpg_bytes_len} B): 48px cold={cold_48:?} warm={warm_48:?} | 300px cold={cold_300:?} warm={warm_300:?}"
    );
    println!(
        "BENCH 500 covers (300px) in {batch_elapsed:?}: working_set before={:.2}MiB peak={:.2}MiB after={:.2}MiB | private before={:.2}MiB peak={:.2}MiB after={:.2}MiB",
        ws_before as f64 / (1024.0 * 1024.0),
        ws_peak as f64 / (1024.0 * 1024.0),
        ws_after as f64 / (1024.0 * 1024.0),
        priv_before as f64 / (1024.0 * 1024.0),
        priv_peak as f64 / (1024.0 * 1024.0),
        priv_after as f64 / (1024.0 * 1024.0),
    );
    // 500 x 300x300x4 RGBA would be ~172 MiB if retained; working set growth must stay well below that.
    assert!(
        ws_after.saturating_sub(ws_before) < 64 * 1024 * 1024,
        "memory grew too much across 500 covers: before={ws_before} after={ws_after}"
    );
}

#[test]
fn disk_cache_only_manages_its_own_files() {
    let dir = TempDir::new().unwrap();
    let storage = dir.path().join("cache");
    fs::create_dir_all(&storage).unwrap();
    fs::write(storage.join("unrelated.tmp"), b"keep").unwrap();
    fs::write(storage.join("unrelated.img"), b"keep").unwrap();
    let cache = DiskCache::open(storage.clone(), 1);
    assert!(storage.join("unrelated.tmp").exists());
    assert!(storage.join("unrelated.img").exists());
    cache.put("../outside", b"x");
    assert!(!dir.path().join("outside.img").exists());
}

#[test]
fn truncated_http_body_is_not_cached() {
    let dir = TempDir::new().unwrap();
    let mut routes = HashMap::new();
    routes.insert("/short".into(), (200, "image/jpeg".into(), vec![1, 2, 3]));
    let server = LocalHttpServer::start(routes, HashMap::new(), None);
    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    cfg.pictures.retry_pause = Duration::from_millis(10);
    let rt = Runtime::start(cfg, || {}).unwrap();
    rt.request_picture(PictureRequest { url: server.url("/short").into(), px: (48, 48), high: false });
    assert!(rt.pictures.recv_timeout(Duration::from_secs(3)).unwrap().picture.is_none());
    assert!(rt.picture_service().cache().is_empty());
}

#[cfg(windows)]
#[test]
fn settings_that_cannot_be_read_now_are_not_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, br#"{"volume": 0.25}"#).unwrap();
    // Others may delete and rename it, as a scanner allows, but not read it.
    let held = fs::OpenOptions::new().read(true).share_mode(4).open(&path).unwrap();
    let loaded = Settings::load(&path);
    drop(held);
    let kept = loaded.broken_backup.expect("the file is kept under another name");
    assert_eq!(fs::read(kept).unwrap(), br#"{"volume": 0.25}"#);
}

#[test]
fn a_header_picture_keeps_more_of_its_top() {
    // Every line of the picture has its own shade.
    let source = image::GrayImage::from_fn(100, 200, |_, y| image::Luma([y as u8]));
    let mut bytes = Vec::new();
    source.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let first = |high| gravify_runtime::decode_part(&bytes, (100, 100), high, 512, 1 << 20).unwrap().rgba[0];
    assert_eq!((first(false), first(true)), (50, 15));
}

#[test]
fn progressive_request_skips_preview_on_warm_disk_hit_and_fetches_preview_on_cold_miss() {
    let dir = TempDir::new().unwrap();
    let mut routes = HashMap::new();
    routes.insert("/small.jpg".into(), (200, "image/jpeg".into(), make_jpeg(64, 64, 1)));
    routes.insert("/big.jpg".into(), (200, "image/jpeg".into(), make_jpeg(300, 300, 1)));
    let mut delays = HashMap::new();
    delays.insert("/big.jpg".into(), Duration::from_millis(80));
    let server = LocalHttpServer::start(routes, delays, None);

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    let rt = Runtime::start(cfg, || {}).unwrap();

    let big = PictureRequest { url: server.url("/big.jpg").into(), px: (200, 200), high: false };
    let small = PictureRequest { url: server.url("/small.jpg").into(), px: (64, 64), high: false };

    // Cold miss: preview arrives first, then sharp target.
    rt.request_picture_progressive(big.clone(), Some(small.clone()));
    let first = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = rt.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first.request, small, "64px preview must land ahead of slower 300px target");
    assert_eq!(second.request, big);
    assert_eq!((server.hits_for("/small.jpg"), server.hits_for("/big.jpg")), (1, 1));

    // Wait for background cache writes to land, then restart on same cache dir.
    rt.shutdown();
    let mut cfg2 = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg2.settings_path = dir.path().join("settings.json");
    cfg2.pictures.cache_dir = dir.path().join("cache");
    let rt2 = Runtime::start(cfg2, || {}).unwrap();

    // Warm hit on target: preview must NOT be fetched or decoded at all.
    let small2 = PictureRequest { url: server.url("/small.jpg?unused").into(), px: (64, 64), high: false };
    rt2.request_picture_progressive(big.clone(), Some(small2));
    let got = rt2.pictures.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(got.request, big);
    assert!(rt2.pictures.recv_timeout(Duration::from_millis(100)).is_err(), "no preview emitted on warm target hit");
    assert_eq!(server.hits_for("/small.jpg?unused"), 0);
    assert_eq!(server.hits_for("/big.jpg"), 1);
    rt2.shutdown();
}

#[test]
fn disk_only_prefetch_warms_cache_without_emitting_answers_and_respects_cache_limit_setting() {
    let dir = TempDir::new().unwrap();
    let mut routes = HashMap::new();
    routes.insert("/p1.jpg".into(), (200, "image/jpeg".into(), make_jpeg(128, 128, 2)));
    let server = LocalHttpServer::start(routes, HashMap::new(), None);
    let url: Arc<str> = server.url("/p1.jpg").into();

    let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("cache");
    let rt = Runtime::start(cfg, || {}).unwrap();

    rt.prefetch_picture_url(url.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !rt.picture_service().cache().contains(&DiskCache::key_for_url(&url)) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rt.picture_service().cache().contains(&DiskCache::key_for_url(&url)));
    assert!(rt.pictures.try_recv().is_err(), "disk-only prefetch must never decode or emit PictureAnswer");
    assert_eq!(server.hits_for("/p1.jpg"), 1);

    // Requesting it now hits disk with zero additional HTTP hits.
    rt.request_picture(PictureRequest { url, px: (64, 64), high: false });
    assert!(rt.pictures.recv_timeout(Duration::from_secs(3)).unwrap().picture.is_some());
    assert_eq!(server.hits_for("/p1.jpg"), 1);

    // Changing cache limit dynamically evicts when set below current usage.
    rt.picture_service().cache().set_max_bytes(1);
    assert_eq!(rt.picture_service().cache().len(), 0);

    // The songs have the chosen limit. The settings page promises that pictures take no more than 256 MB beside them.
    for (chosen, pictures) in [(8192, 256), (128, 128)] {
        rt.set_picture_cache_limit_mib(chosen);
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && rt.picture_service().cache().max_bytes() != pictures << 20 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.picture_service().cache().max_bytes(), pictures << 20, "{chosen}");
    }
    rt.shutdown();
}
