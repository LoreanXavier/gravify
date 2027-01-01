//! The default player hears the same samples whether the connection of a song lives or dies. The server is made up and on
//! 127.0.0.1, and nothing opens a device.

use rustify_audio::{Converter, GrowingAudio, StreamDecoder, Way};
use rustify_core::spclient::Chunk;
use rustify_core::{ApiClient, SpClient};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

const RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Silent,
    Cut,
    /// It lives and goes on after a second.
    Pauses,
}

/// How the first connection ends, after how many bytes, and whether the next answer starts from the beginning.
#[derive(Clone, Copy, Debug)]
struct Death {
    how: How,
    after: usize,
    whole: bool,
}

fn serve(body: Arc<Vec<u8>>, death: Option<Death>) -> String {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/song", door.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        for (n, mut stream) in door.incoming().flatten().enumerate() {
            let lines = BufReader::new(&stream).lines().map_while(Result::ok).take_while(|line| !line.is_empty());
            let range =
                lines.filter_map(|line| line.to_lowercase().strip_prefix("range: bytes=").map(str::to_owned)).last();
            let from: usize = range.and_then(|r| r.split('-').next()?.parse().ok()).unwrap_or(0);
            let whole = n > 0 && death.is_some_and(|d| d.whole);
            let from = if whole { 0 } else { from };
            let (status, len) = (if whole { "200 x" } else { "206 x" }, body.len());
            let range =
                if whole { String::new() } else { format!("content-range: bytes {from}-{}/{len}\r\n", len - 1) };
            let head =
                format!("HTTP/1.1 {status}\r\n{range}content-length: {}\r\nconnection: close\r\n\r\n", len - from);
            let first = death.filter(|_| n == 0);
            let end = first.map_or(len, |d| d.after);
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body[from..end]));
            if first.is_some_and(|d| d.how == How::Pauses) {
                std::thread::sleep(Duration::from_secs(1));
                let _ = stream.write_all(&body[end..]);
            }
            if first.is_some_and(|d| d.how == How::Silent) {
                kept.push(stream);
            }
        }
    });
    url
}

/// What is heard from the start, and from a place in the middle after a jump that is made before the bytes are there.
async fn heard(body: &Arc<Vec<u8>>, death: Option<Death>, jump: Option<u64>) -> Vec<f32> {
    let url = serve(body.clone(), death);
    let audio = GrowingAudio::in_memory();
    let (to, mut from) = tokio::sync::mpsc::channel(32);
    let filled = audio.clone();
    let fill = tokio::spawn(async move {
        while let Some(Chunk::Data(part)) = from.recv().await {
            filled.push(&part).unwrap();
        }
        filled.finish();
    });
    let sound = tokio::task::spawn_blocking(move || {
        let song = StreamDecoder::growing(audio).unwrap();
        let mut converter = Converter::new(song, Way::PLAIN, RATE, 2);
        let mut out = Vec::new();
        if let Some(frame) = jump {
            converter.render(4_000, &mut out);
            out.clear();
            converter.seek(frame, Way::PLAIN);
        }
        while !converter.render(9_600, &mut out) {}
        out
    });
    SpClient::new(ApiClient::new("made up")).download_from(&[&url], to).await.unwrap();
    fill.await.unwrap();
    sound.await.unwrap()
}

/// After a jump in an Ogg file whose end is not there yet, up to a block that belongs behind the song is heard too, because
/// only the end says where the song ends. That happens on every connection and depends on what has come until then. It also
/// changes the last samples before it a little, where the rates are converted.
fn same(one: &[f32], other: &[f32]) -> bool {
    let all = one.len().min(other.len());
    let sure = if one.len() == other.len() { all } else { all.saturating_sub(512) };
    let close = one[sure..all].iter().zip(&other[sure..all]).all(|(a, b)| (a - b).abs() < 0.01);
    one[..sure] == other[..sure] && close && one.len().abs_diff(other.len()) < 4096
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_sounds_the_same_when_its_connection_dies() {
    for body in [
        &include_bytes!("../../gravify-audio/tests/data/sweep.flac")[..],
        include_bytes!("../../gravify-audio/tests/data/sweep.ogg"),
    ] {
        let body = Arc::new(body.to_vec());
        let len = body.len();
        // In the last third, so that nothing of it is there when the connection dies.
        for jump in [None, Some(u64::from(RATE) * 12)] {
            let undisturbed = heard(&body, None, jump).await;
            assert!(undisturbed.len() > RATE as usize && undisturbed.iter().any(|x| x.abs() > 0.01));
            let mut runs = Vec::new();
            for after in [len / 3, len / 2 + 1, len - 1] {
                let body = body.clone();
                runs.push(tokio::spawn(async move {
                    let run = async |how, whole| heard(&body, Some(Death { how, after, whole }), jump).await;
                    let ends = [(How::Silent, false), (How::Cut, false), (How::Silent, true), (How::Cut, true)];
                    let [a, b, c, d] = ends.map(|(how, whole)| run(how, whole));
                    let (paused, a, b, c, d) = tokio::join!(run(How::Pauses, false), a, b, c, d);
                    (after, paused, ends.into_iter().zip([a, b, c, d]).collect::<Vec<_>>())
                }));
            }
            for run in runs {
                let (after, paused, all) = run.await.unwrap();
                assert!(same(&paused, &undisturbed), "after {after}, jump {jump:?}: a pause is heard");
                for (end, got) in all {
                    assert!(
                        same(&got, &undisturbed),
                        "{end:?} after {after}, jump {jump:?}: {} samples, {} undisturbed",
                        got.len(),
                        undisturbed.len()
                    );
                }
            }
        }
    }
}
