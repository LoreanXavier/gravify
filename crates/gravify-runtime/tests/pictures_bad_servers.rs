//! Pictures from servers that stall, cut and disappear.

use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_runtime::{PictureConfig, Runtime, RuntimeConfig};
use gravify_state::PictureRequest;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct NoApi;

#[async_trait::async_trait]
impl Transport for NoApi {
    async fn send(&self, _: TransportRequest) -> Result<TransportResponse, ApiError> {
        Err(ApiError::Network("unused".into()))
    }
}

const WORKS: u8 = 0;
const SILENT: u8 = 1;
/// Closes the connection instead of answering.
const CLOSES: u8 = 2;
/// One line for all, on which each half of a picture takes 300 ms.
const THIN: u8 = 3;

/// A port that nobody else gets and that is closed until somebody listens on it.
fn closed_port() -> tokio::net::TcpSocket {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    socket
}

struct Server {
    base: String,
    how: Arc<AtomicU8>,
    /// The path of each request and when it came.
    seen: Arc<Mutex<Vec<(Instant, String)>>>,
    _rt: tokio::runtime::Runtime,
}

impl Server {
    /// What begins with `/cut` ends in the middle the first time, and with `/broken` every time. `/hang` is not answered
    /// the first time and `/never` not at all. `/none` is not there, `/refused` is not given and `/ill` is an error.
    fn start(how: u8) -> Self {
        Self::start_on(how, closed_port())
    }

    fn start_on(how: u8, socket: tokio::net::TcpSocket) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (how, seen) = (Arc::new(AtomicU8::new(how)), Arc::new(Mutex::new(Vec::new())));
        let listener = rt.block_on(async { socket.listen(1024) }).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mut body = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut body).encode_image(&image::RgbImage::new(64, 64)).unwrap();
        let (h, s, line) = (how.clone(), seen.clone(), Arc::new(tokio::sync::Mutex::new(())));
        rt.spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (how, seen, body, line) = (h.clone(), s.clone(), body.clone(), line.clone());
                tokio::spawn(async move {
                    let (read, mut write) = sock.into_split();
                    let mut lines = BufReader::new(read).lines();
                    while let Ok(Some(said)) = lines.next_line().await {
                        let Some(path) = said.strip_prefix("GET ").and_then(|l| l.split(' ').next()) else { continue };
                        let again = {
                            let mut seen = seen.lock().unwrap();
                            seen.push((Instant::now(), path.to_owned()));
                            seen.iter().filter(|(_, p)| p == path).count() > 1
                        };
                        let how = how.load(SeqCst);
                        if how == CLOSES {
                            return;
                        }
                        if how == SILENT || path.starts_with("/never") || (path.starts_with("/hang") && !again) {
                            continue;
                        }
                        let status = match path {
                            "/none" => "404 Not Found",
                            "/refused" => "403 Forbidden",
                            "/ill" => "503 Service Unavailable",
                            _ => "200 OK",
                        };
                        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n", body.len());
                        let _ = write.write_all(head.as_bytes()).await;
                        if path.starts_with("/broken") || (path.starts_with("/cut") && !again) {
                            let _ = write.write_all(&body[..body.len() / 2]).await;
                            return;
                        }
                        for piece in body.chunks(if how == THIN { body.len().div_ceil(2) } else { body.len() }) {
                            if how == THIN {
                                let _mine = line.lock().await;
                                tokio::time::sleep(Duration::from_millis(300)).await;
                            }
                            let _ = write.write_all(piece).await;
                        }
                    }
                });
            }
        });
        Self { base, how, seen, _rt: rt }
    }

    fn req(&self, path: &str) -> PictureRequest {
        PictureRequest { url: format!("{}{path}", self.base).into(), px: (32, 32), high: false }
    }

    fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn asked_for(&self, path: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|(_, p)| p == path).count()
    }
}

fn runtime(dir: &TempDir) -> Runtime {
    runtime_with(dir, |_| ())
}

/// The limits as they are, but for a server that is silent for `silence` ms, and with short pauses.
fn quick(silence: u64) -> impl FnOnce(&mut PictureConfig) {
    move |c| (c.silence, c.retry_pause) = (Duration::from_millis(silence), Duration::from_millis(10))
}

fn runtime_with(dir: &TempDir, change: impl FnOnce(&mut PictureConfig)) -> Runtime {
    let mut config = RuntimeConfig::custom(Arc::new(NoApi), false);
    config.settings_path = dir.path().join("settings.json");
    config.translation_dir = dir.path().join("translation");
    config.pictures.cache_dir = dir.path().join("pictures");
    change(&mut config.pictures);
    Runtime::start(config, || {}).unwrap()
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_server_that_says_nothing_does_not_keep_the_pictures_of_another() {
    let (dead, good) = (Server::start(SILENT), Server::start(WORKS));
    let dir = TempDir::new().unwrap();
    let rt = runtime(&dir);
    (0..40).for_each(|i| rt.request_picture(dead.req(&format!("/{i}"))));
    wait_until("the dead server has its requests", || dead.requests() == 12);
    let one = good.req("/one");
    rt.request_picture(one.clone());
    let answer = rt.pictures.recv_timeout(Duration::from_secs(5)).expect("it has a place of its own");
    assert!(answer.request == one && answer.picture.is_some());
}

#[test]
fn a_picture_that_was_cut_comes_the_second_time() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime(&dir);
    (0..6).for_each(|i| rt.request_picture(server.req(&format!("/{}{i}", if i < 3 { "cut" } else { "whole" }))));
    for _ in 0..6 {
        let answer = rt.pictures.recv_timeout(Duration::from_secs(10)).expect("an answer");
        assert!(answer.picture.is_some(), "{} stays empty", answer.request.url);
    }
    assert_eq!(server.requests(), 9);
}

/// How many of the next `n` answers are pictures.
fn pictures(rt: &Runtime, n: usize) -> usize {
    let next = || rt.pictures.recv_timeout(Duration::from_secs(20)).expect("an answer");
    (0..n).filter(|_| next().picture.is_some()).count()
}

#[test]
fn all_pictures_come_when_a_server_answers_again() {
    for how in [SILENT, CLOSES] {
        let server = Server::start(how);
        let dir = TempDir::new().unwrap();
        let rt = runtime_with(&dir, quick(200));
        (0..28).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
        std::thread::sleep(Duration::from_millis(1000));
        let without = server.requests();
        assert!(without <= 22, "at most twelve at once, then one at a time: {without}");
        server.how.store(WORKS, SeqCst);
        assert_eq!(pictures(&rt, 28), 28);
        assert!(server.requests() <= without + 29, "nothing is asked for twice when it is back");
    }
}

/// A second here is about three minutes in the program.
#[test]
fn a_server_that_is_gone_for_long_is_asked_a_few_times() {
    for (how, n) in [SILENT, CLOSES].into_iter().flat_map(|how| [1, 2, 28, 200].map(|n| (how, n))) {
        let server = Server::start(how);
        let dir = TempDir::new().unwrap();
        let rt = runtime_with(&dir, |c| {
            quick(50)(c);
            c.patience = Duration::from_millis(1500);
        });
        let start = Instant::now();
        (0..n).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
        assert_eq!(pictures(&rt, n), 0, "there is an end");
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(1500), "{n} gave up after {took:?}");
        let asked = server.requests();
        // A busy PC notices the end later, and sends one or two more before it does.
        let most = n.min(12) + 12 * took.as_millis().div_ceil(1600) as usize;
        assert!(asked <= most, "{asked} of {most} requests for {n} in {took:?}");
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(server.requests(), asked, "and then it is quiet");
        // The next page asks once every 40 ms at most while its pictures arrive, not for each of them.
        let page = Instant::now();
        (200..228).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
        std::thread::sleep(Duration::from_millis(300));
        let more = server.requests() - asked;
        let most = 2 + page.elapsed().as_millis() as usize / 40;
        assert!(more >= 1 && more <= most, "{more} of {most} more");
    }
}

#[test]
fn a_page_with_one_or_two_pictures_waits_for_its_server_too() {
    for (how, n) in [(SILENT, 1), (SILENT, 2), (CLOSES, 1), (CLOSES, 2)] {
        let server = Server::start(how);
        let dir = TempDir::new().unwrap();
        let rt = runtime_with(&dir, quick(50));
        (0..n).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
        wait_until("it is asked for more often than one lost picture", || server.requests() > n * 4);
        assert!(rt.pictures.try_recv().is_err(), "nobody gives up yet");
        server.how.store(WORKS, SeqCst);
        assert_eq!(pictures(&rt, n), n);
    }
}

#[test]
fn one_picture_that_is_always_cut_is_asked_for_four_times_and_no_more() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, quick(5000));
    rt.request_picture(server.req("/broken"));
    assert_eq!(pictures(&rt, 1), 0);
    assert_eq!(server.requests(), 4);
}

#[test]
fn a_picture_that_is_always_cut_does_not_hold_up_a_page() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_secs(2));
    rt.request_picture(server.req("/broken"));
    // After 0, 2 and 6 s.
    wait_until("it is asked for again", || server.requests() == 3);
    std::thread::sleep(Duration::from_millis(100));
    let start = Instant::now();
    (0..2).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    assert_eq!(pictures(&rt, 2), 2);
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

#[test]
fn a_picture_that_is_never_answered_does_not_hold_up_a_page() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, quick(4000));
    rt.request_picture(server.req("/never"));
    wait_until("it is asked for again", || server.requests() == 2);
    std::thread::sleep(Duration::from_millis(100));
    let start = Instant::now();
    (0..2).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    assert_eq!(pictures(&rt, 2), 2);
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
}

#[test]
fn a_page_that_is_opened_tries_a_lost_server_early_but_not_all_the_time() {
    let server = Server::start(CLOSES);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_millis(200));
    (0..14).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    // After a pause of 3.2 s. The next try would be 6.4 s later.
    let long = Duration::from_secs(3);
    wait_until("it was tried for some time", || {
        server.seen.lock().unwrap().windows(2).any(|two| two[1].0 - two[0].0 >= long)
    });
    let (start, before) = (Instant::now(), server.requests());
    for page in 0..20 {
        (0..4).for_each(|i| rt.request_picture(server.req(&format!("/{page}/{i}"))));
        std::thread::sleep(Duration::from_millis(50));
    }
    let most = 2 + start.elapsed().as_millis() as usize / 800;
    assert!(server.requests() - before <= most, "{} of {most}", server.requests() - before);
    std::thread::sleep(Duration::from_millis(800));
    server.how.store(WORKS, SeqCst);
    let start = Instant::now();
    rt.request_picture(server.req("/new"));
    assert_eq!(pictures(&rt, 95), 95);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}

#[test]
fn loading_ahead_goes_on_when_a_lost_server_works_again() {
    let server = Server::start(CLOSES);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, quick(5000));
    (0..4).for_each(|i| rt.prefetch_picture_url(server.req(&format!("/{i}")).url));
    wait_until("they are asked for", || (0..4).all(|i| server.asked_for(&format!("/{i}")) == 1));
    std::thread::sleep(Duration::from_millis(100));
    server.how.store(WORKS, SeqCst);
    (4..12).for_each(|i| rt.prefetch_picture_url(server.req(&format!("/{i}")).url));
    // Nothing else asks for them, and nobody says that the connection is back.
    wait_until("the others come to the disk", || (4..12).all(|i| server.asked_for(&format!("/{i}")) == 1));
}

#[test]
fn loading_ahead_from_a_server_that_is_gone_has_an_end() {
    let server = Server::start(CLOSES);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| {
        quick(50)(c);
        c.patience = Duration::from_millis(1500);
    });
    (0..200).for_each(|i| rt.prefetch_picture_url(server.req(&format!("/{i}")).url));
    std::thread::sleep(Duration::from_millis(2500));
    let asked = server.requests();
    assert!((4..=4 + 9).contains(&asked), "{asked} requests");
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(server.requests(), asked);
}

/// What is on the disk already says nothing about the server.
#[test]
fn a_picture_from_the_disk_does_not_end_the_pause_of_a_lost_server() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_secs(1));
    rt.prefetch_picture_url(server.req("/there").url);
    wait_until("it is on the disk", || rt.picture_service().cache().len() == 1);
    server.how.store(CLOSES, SeqCst);
    rt.prefetch_picture_url(server.req("/lost").url);
    wait_until("the server is lost", || server.asked_for("/lost") == 1);
    std::thread::sleep(Duration::from_millis(1500));
    rt.prefetch_picture_url(server.req("/there").url);
    std::thread::sleep(Duration::from_millis(200));
    let before = server.requests();
    (0..14).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    wait_until("it is tried", || server.requests() > before);
    std::thread::sleep(Duration::from_millis(200));
    assert!(server.requests() - before <= 2, "{} at once", server.requests() - before);
}

#[test]
fn a_picture_that_is_always_cut_is_given_up_and_an_answer_without_one_is_final() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, quick(5000));
    let final_ones = ["/none", "/refused", "/ill"];
    final_ones.iter().for_each(|path| rt.request_picture(server.req(path)));
    rt.request_picture(server.req("/broken"));
    assert_eq!(pictures(&rt, 4), 0);
    assert_eq!(final_ones.map(|path| server.asked_for(path)), [1; 3]);
    assert_eq!(server.asked_for("/broken"), 4);
}

/// The try that is under way when they come back does not count as one after it.
#[test]
fn pictures_that_somebody_comes_back_to_during_a_try_wait_no_long_pause() {
    let servers = [SILENT; 2].map(Server::start);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| {
        (c.silence, c.retry_pause) = (Duration::from_millis(800), Duration::from_millis(150));
    });
    let [kept, asked] = [0, 1].map(|i| servers[i].req("/one"));
    [&kept, &asked].iter().for_each(|req| rt.request_picture((*req).clone()));
    // The pause after this try is 4.8 s, and 0.6 s for what is new.
    wait_until("the sixth try is under way", || servers.iter().all(|s| s.requests() == 6));
    let start = Instant::now();
    rt.keep_only_pictures(&[]);
    // The two ways in which a page asks for its pictures.
    rt.keep_only_pictures(std::slice::from_ref(&kept));
    rt.request_picture(asked);
    servers.iter().for_each(|s| s.how.store(WORKS, SeqCst));
    assert_eq!(pictures(&rt, 2), 2);
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

#[test]
fn a_slow_line_that_delivers_is_not_cut_off() {
    let server = Server::start(THIN);
    let dir = TempDir::new().unwrap();
    // Twelve take turns, so each of them waits 3.6 s for its next piece, while something comes every 300 ms.
    let rt = runtime_with(&dir, quick(3000));
    (0..12).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    assert_eq!(pictures(&rt, 12), 12);
    assert_eq!(server.requests(), 12, "each is asked for once");
}

#[test]
fn one_download_that_hangs_among_others_is_asked_for_again() {
    let server = Server::start(WORKS);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, quick(1000));
    rt.request_picture(server.req("/hang"));
    wait_until("it is asked for", || server.requests() == 1);
    // The server goes on with others all the time, for as long as it takes.
    let (start, mut others) = (Instant::now(), 0);
    while server.asked_for("/hang") < 2 {
        assert!(start.elapsed() < Duration::from_secs(20), "it waits until the others are done");
        rt.request_picture(server.req(&format!("/{others}")));
        others += 1;
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(pictures(&rt, others + 1), others + 1);
    assert_eq!(server.asked_for("/hang"), 2);
}

#[test]
fn what_waits_for_a_lost_server_goes_on_at_once_when_the_connection_is_back() {
    let (server, other) = (Server::start(CLOSES), Server::start(WORKS));
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_secs(60));
    (0..14).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    wait_until("it was tried", || server.requests() > 0);
    std::thread::sleep(Duration::from_millis(200));
    // Those that wait do not hold up what goes to the disk from elsewhere.
    rt.prefetch_picture_url(server.req("/later").url);
    rt.prefetch_picture_url(other.req("/disk").url);
    wait_until("it goes to the disk", || other.requests() == 1);
    server.how.store(WORKS, SeqCst);
    rt.notify_network_change(false);
    rt.notify_network_change(true);
    assert_eq!(pictures(&rt, 14), 14);
}

/// Downloads on a connection that is gone would keep all places for as long as nothing comes.
#[test]
fn what_hangs_on_the_old_connection_goes_on_at_once_when_it_is_back() {
    for n in [1, 2, 14] {
        let server = Server::start(SILENT);
        let dir = TempDir::new().unwrap();
        let rt = runtime_with(&dir, quick(60_000));
        (0..n).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
        // More often than a lost picture is asked for.
        for round in 1..=6 {
            wait_until("they are asked for", || server.requests() == n.min(12) * round);
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(server.requests(), n.min(12) * round, "no more than that at once");
            if round == 6 {
                server.how.store(WORKS, SeqCst);
            }
            rt.notify_network_change(false);
            rt.notify_network_change(true);
        }
        assert_eq!(pictures(&rt, n), n);
    }
}

#[test]
fn what_still_comes_is_not_ended_when_the_connection_is_said_to_be_back() {
    let server = Server::start(THIN);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_secs(3));
    (0..6).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    wait_until("they are asked for", || server.requests() == 6);
    std::thread::sleep(Duration::from_millis(500));
    rt.notify_network_change(false);
    rt.notify_network_change(true);
    assert_eq!(pictures(&rt, 6), 6);
    assert_eq!(server.requests(), 6, "each is asked for once");
}

#[test]
fn two_or_three_servers_that_say_nothing_do_not_keep_the_pictures_of_another() {
    for n in [2, 3] {
        let (dead, good) = (vec![SILENT; n].into_iter().map(Server::start).collect::<Vec<_>>(), Server::start(WORKS));
        let dir = TempDir::new().unwrap();
        let rt = runtime_with(&dir, quick(60_000));
        dead.iter().for_each(|d| (0..40).for_each(|i| rt.request_picture(d.req(&format!("/{i}")))));
        let all = || dead.iter().map(Server::requests).sum::<usize>();
        wait_until("they have all places", || all() >= 16 && dead.iter().all(|d| d.requests() >= 4));
        rt.request_picture(good.req("/one"));
        assert_eq!(pictures(&rt, 1), 1);
        assert!(all() <= 24, "{} at once", all());
    }
}

/// Just enough HTTP/2 for a client that knows it gets it. A connection says nothing more once its flag is set.
fn two(mut s: std::net::TcpStream, dead: Arc<AtomicBool>, body: Vec<u8>) -> std::io::Result<()> {
    let frame = |s: &mut std::net::TcpStream, kind: u8, flags: u8, stream: &[u8], body: &[u8]| {
        let mut all = (body.len() as u32).to_be_bytes()[1..].to_vec();
        all.extend([kind, flags]);
        all.extend(stream);
        all.extend(body);
        s.write_all(&all)
    };
    s.read_exact(&mut [0; 24])?;
    frame(&mut s, 4, 0, &[0; 4], &[])?;
    loop {
        let mut head = [0; 9];
        s.read_exact(&mut head)?;
        let mut data = vec![0; u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize];
        s.read_exact(&mut data)?;
        if dead.load(SeqCst) {
            continue;
        }
        match (head[3], head[4] & 1) {
            (4, 0) => frame(&mut s, 4, 1, &[0; 4], &[])?,
            (6, 0) => frame(&mut s, 6, 1, &[0; 4], &data)?,
            (1, _) => {
                // `:status 200`, then the picture.
                frame(&mut s, 1, 4, &head[5..], &[0x88])?;
                frame(&mut s, 0, 1, &head[5..], &body)?;
            }
            _ => {}
        }
    }
}

/// All pictures of a server share one connection with HTTP/2. A second try on it would wait for nothing again.
#[test]
fn a_dead_connection_is_not_used_for_the_second_try() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut body = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut body).encode_image(&image::RgbImage::new(64, 64)).unwrap();
    let (dead, made) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let (first, count) = (dead.clone(), made.clone());
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let dead = if count.fetch_add(1, SeqCst) == 0 { first.clone() } else { Arc::default() };
            let body = body.clone();
            std::thread::spawn(move || two(s, dead, body));
        }
    });
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| {
        quick(1000)(c);
        c.retry_pause = Duration::from_millis(100);
        c.http = Some(|| reqwest::Client::builder().no_proxy().http2_prior_knowledge().build().unwrap());
    });
    let ask = |i: usize| {
        rt.request_picture(PictureRequest { url: format!("{base}/{i}").into(), px: (32, 32), high: false });
    };
    ask(0);
    assert_eq!(pictures(&rt, 1), 1);
    dead.store(true, SeqCst);
    (1..=20).for_each(ask);
    assert_eq!(pictures(&rt, 20), 20);
    assert_eq!(made.load(SeqCst), 2, "one new connection for all");
}

#[test]
fn pictures_come_when_a_port_that_was_closed_opens() {
    let port = closed_port();
    let address = port.local_addr().unwrap();
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_millis(100));
    for i in 0..14 {
        rt.request_picture(PictureRequest { url: format!("http://{address}/{i}").into(), px: (32, 32), high: false });
    }
    // Windows itself tries a closed port for about two seconds.
    assert!(rt.pictures.recv_timeout(Duration::from_millis(2500)).is_err(), "nobody gives up yet");
    let server = Server::start_on(WORKS, port);
    assert_eq!(pictures(&rt, 14), 14);
    assert_eq!(server.requests(), 14);
}

#[test]
fn a_connection_that_comes_and_goes_brings_no_storm() {
    let server = Server::start(CLOSES);
    let dir = TempDir::new().unwrap();
    let rt = runtime_with(&dir, |c| c.retry_pause = Duration::from_secs(60));
    (0..200).for_each(|i| rt.request_picture(server.req(&format!("/{i}"))));
    let mut before = 0;
    for _ in 0..5 {
        wait_until("it is tried", || server.requests() > before);
        std::thread::sleep(Duration::from_millis(200));
        let now = server.requests();
        assert!(now - before <= 12, "{} at once", now - before);
        before = now;
        rt.notify_network_change(false);
        rt.notify_network_change(true);
    }
}
