#![allow(dead_code)]

use gravify_audio::stream::{Addresses, Remote, Tuning};
use gravify_audio::{Cache, Cipher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Frames of every `sweep` file, made with ffmpeg from the formula below.
pub const FRAMES: usize = 784957;
pub const RATE: f64 = 44100.0;

pub fn data(name: &str) -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../gravify-audio/tests/data/").to_owned() + name).unwrap()
}

/// What the files contain. No two moments sound the same.
pub fn sweep(frame: usize) -> [f32; 2] {
    let t = frame as f64 / RATE;
    let wave = |phase: f64| (0.4 * (std::f64::consts::TAU * phase).sin()) as f32;
    [wave(200.0 * t + 90.0 * t * t), wave(3000.0 * t - 60.0 * t * t)]
}

/// The largest mean error over 1000 frames against the sweep that starts at `from`.
pub fn error(got: &[f32], from: usize) -> f32 {
    let far = |(i, f): (usize, &[f32; 2])| {
        let want = sweep(from + i);
        (f[0] - want[0]).abs() + (f[1] - want[1]).abs()
    };
    let all: Vec<f32> = got.as_chunks::<2>().0.iter().enumerate().map(far).collect();
    all.chunks(1000).filter(|c| c.len() > 100).map(|c| c.iter().sum::<f32>() / c.len() as f32).fold(0.0, f32::max)
}

pub fn wav(rate: u32, samples: &[i16]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 2, 0]);
    out.extend(rate.to_le_bytes());
    out.extend((rate * 4).to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

#[derive(Clone, Debug)]
pub struct Asked {
    pub path: String,
    pub from: usize,
    pub to: usize,
}

#[derive(Clone)]
pub enum Reply {
    Range,
    /// All of it, whatever was asked for.
    Whole,
    Status(u16),
    /// The connection breaks after so many bytes.
    Cut(usize),
    Silence,
    /// So many bytes in each 10 ms.
    Slow(usize),
}

pub struct Server {
    pub url: String,
    pub asked: Arc<Mutex<Vec<Asked>>>,
}

impl Server {
    pub async fn start(data: Vec<u8>, reply: impl Fn(usize, &Asked) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (log, reply, data) = (asked.clone(), Arc::new(reply), Arc::new(data));
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (log, reply, data) = (log.clone(), reply.clone(), data.clone());
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        match socket.read_u8().await {
                            Ok(b) => head.push(b),
                            Err(_) => return,
                        }
                    }
                    let head = String::from_utf8(head).unwrap().to_lowercase();
                    let range = head.split("range: bytes=").nth(1).unwrap().split("\r\n").next().unwrap();
                    let (from, to) = range.split_once('-').unwrap();
                    let (from, to) = (from.parse().unwrap(), to.parse::<usize>().unwrap().min(data.len() - 1));
                    let path = head.split(' ').nth(1).unwrap().to_owned();
                    let asked = Asked { path, from, to };
                    let number = {
                        let mut log = log.lock().unwrap();
                        log.push(asked.clone());
                        log.len() - 1
                    };
                    let reply = reply(number, &asked);
                    let end = "\r\nconnection: close\r\n\r\n";
                    let part = &data[from..=to];
                    let partial = format!(
                        "HTTP/1.1 206 OK\r\ncontent-range: bytes {from}-{to}/{}\r\ncontent-length: {}{end}",
                        data.len(),
                        part.len()
                    );
                    let _ = match reply {
                        Reply::Range => socket.write_all(&[partial.as_bytes(), part].concat()).await,
                        Reply::Cut(n) => {
                            socket.write_all(&[partial.as_bytes(), &part[..n.min(part.len())]].concat()).await
                        }
                        Reply::Whole => {
                            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}{end}", data.len());
                            socket.write_all(&[head.as_bytes(), &data].concat()).await
                        }
                        Reply::Status(s) => {
                            socket.write_all(format!("HTTP/1.1 {s} NO\r\ncontent-length: 0{end}").as_bytes()).await
                        }
                        Reply::Silence => {
                            tokio::time::sleep(Duration::from_secs(60)).await;
                            Ok(())
                        }
                        Reply::Slow(n) => {
                            let _ = socket.write_all(partial.as_bytes()).await;
                            for c in part.chunks(n) {
                                if socket.write_all(c).await.is_err() {
                                    return;
                                }
                                tokio::time::sleep(Duration::from_millis(10)).await;
                            }
                            Ok(())
                        }
                    };
                    let _ = socket.shutdown().await;
                });
            }
        });
        Self { url, asked }
    }

    pub fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// A file with the given paths on this server as addresses.
    pub fn remote(&self, paths: &[&str]) -> Remote {
        remote(paths.iter().map(|p| format!("{}/{p}", self.url)).collect())
    }
}

pub fn quick() -> Tuning {
    Tuning {
        calm: Duration::from_millis(1),
        backoff: Duration::from_millis(5),
        patience: Duration::from_millis(500),
        tries: 6,
    }
}

pub fn remote(urls: Vec<String>) -> Remote {
    Remote {
        name: "song".into(),
        locate: Arc::new(move || {
            let urls = urls.clone();
            Box::pin(async move { Ok(Addresses { urls, good_for: None }) })
        }),
        cipher: None,
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        cache: None,
        tuning: quick(),
    }
}

/// Counts how often the addresses are asked for.
pub fn counted(remote: &mut Remote) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let (inner, counter) = (remote.locate.clone(), count.clone());
    remote.locate = Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        inner()
    });
    count
}

pub fn invented() -> Cipher {
    Cipher { key: *b"an invented key!", start: [0xff; 16] }
}

pub fn encrypt(data: &[u8]) -> Vec<u8> {
    use aes::cipher::{KeyIvInit, StreamCipher};
    let cipher = invented();
    let mut out = data.to_vec();
    ctr::Ctr128BE::<aes::Aes128>::new(&cipher.key.into(), &cipher.start.into()).apply_keystream(&mut out);
    out
}

pub fn cache(dir: &tempfile::TempDir) -> Option<Cache> {
    Some(Cache::new(dir.path(), 1 << 30).unwrap())
}

/// A FLAC file that holds its samples, left and right by turns, as they are.
pub fn flac(samples: &[i32], bits: u32) -> Vec<u8> {
    const BLOCK: usize = 4096;
    let crc = |bytes: &[u8], bits: u32, poly: u32| {
        let top = 1 << (bits - 1);
        bytes.iter().fold(0u32, |c, b| {
            (0..8).fold(c ^ u32::from(*b) << (bits - 8), |c, _| if c & top > 0 { c << 1 ^ poly } else { c << 1 })
                & ((1 << bits) - 1)
        })
    };
    let mut out = b"fLaC\x80\0\0\x22".to_vec();
    out.extend((BLOCK as u16).to_be_bytes().repeat(2));
    out.extend([0; 6]);
    let info = 44_100 << 44 | 1 << 41 | u64::from(bits - 1) << 36 | (samples.len() as u64 / 2);
    out.extend(info.to_be_bytes());
    out.extend([0; 16]);
    for (n, block) in samples.chunks(BLOCK * 2).enumerate() {
        let start = out.len();
        out.extend([0xff, 0xf8, 0x79, if bits == 24 { 0x1c } else { 0x18 }]);
        // The number of the packet, as UTF-8 writes one.
        out.extend(char::from_u32(n as u32).unwrap().to_string().bytes());
        out.extend((block.len() as u16 / 2 - 1).to_be_bytes());
        out.push(crc(&out[start..], 8, 0x07) as u8);
        for side in 0..2 {
            out.push(2);
            let side = block.iter().skip(side).step_by(2);
            out.extend(side.flat_map(|s| s.to_be_bytes()[4 - bits as usize / 8..].to_vec()));
        }
        out.extend((crc(&out[start..], 16, 0x8005) as u16).to_be_bytes());
    }
    out
}
