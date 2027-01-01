//! The second source of lyrics, <https://lrclib.net>. It is asked only when the user switched it on, because it learns
//! what is played. When its record is used: `docs/spec/lyrics.md`, "Our lyrics".

use gravify_model::{LyricLine, LyricSyllable, Lyrics, LyricsSyncType, Track};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, UNIX_EPOCH};
use yaml_rust2::parser::{Event, Parser};

#[cfg(not(test))]
const ADDRESS: &str = "https://lrclib.net/api/get";
/// Larger answers are no lyrics.
const LARGEST: usize = 1 << 20;
/// A record of a longer or shorter recording has other times.
const SAME_LENGTH_MS: u64 = 2000;
/// Two sources mean the same line when they place it no further apart.
const SAME_LINE_MS: u64 = 1500;
/// How long it is left alone when it does not say how long.
const PAUSE: u64 = 60;
/// The same after it has refused to answer. The next song would be refused too.
const REFUSED: u64 = 60 * 60;

#[derive(Default)]
pub(crate) struct Lrclib {
    /// The user wants it.
    pub on: AtomicBool,
    /// It was chosen as the source. Then its lyrics come before those of Spotify when their times are as good.
    pub first: AtomicBool,
    /// Seconds since 1970 until which it wants no more requests.
    rest: AtomicU64,
    #[cfg(test)]
    address: std::sync::OnceLock<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    duration: f64,
    synced_lyrics: Option<String>,
    lyricsfile: Option<String>,
}

fn now() -> u64 {
    UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs())
}

impl Lrclib {
    /// Its lyrics when they say more about the times than `known` does, or as much if it was chosen. Whatever goes wrong
    /// here changes nothing.
    pub async fn better(&self, track: &Track, known: Option<&Lyrics>) -> Option<Lyrics> {
        let first = self.first.load(Relaxed);
        let has_words = !first && known.is_some_and(|l| l.sync_type == LyricsSyncType::SyllableSynced);
        if !self.on.load(Relaxed) || has_words || now() < self.rest.load(Relaxed) {
            return None;
        }
        choose(self.ask(track).await?, track.duration_ms, known, first)
    }

    #[cfg(test)]
    pub fn at(&self, address: String) {
        self.address.set(address).unwrap();
    }

    fn address(&self) -> &str {
        #[cfg(test)]
        return self.address.get().expect("a test must not ask the real service");
        #[cfg(not(test))]
        ADDRESS
    }

    async fn ask(&self, track: &Track) -> Option<Record> {
        let client = gravify_api::proxy::client()
            .user_agent(concat!("gravify/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .ok()?;
        let seconds = (track.duration_ms as f64 / 1000.).round().to_string();
        let query = [
            ("track_name", &*track.name),
            ("artist_name", track.artists.first().map_or("", |a| &a.name)),
            ("album_name", track.album.as_ref().map_or("", |a| &a.name)),
            ("duration", &seconds),
        ];
        let mut answer = client.get(self.address()).query(&query).send().await.ok()?;
        let pause = match answer.status().as_u16() {
            429 | 503 => Some(PAUSE),
            401 | 403 => Some(REFUSED),
            _ => None,
        };
        if let Some(pause) = pause {
            let after = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse().ok());
            self.rest.store(now().saturating_add(after.unwrap_or(pause)), Relaxed);
        }
        if answer.status() != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(part) = answer.chunk().await.ok()? {
            bytes.extend_from_slice(&part);
            if bytes.len() > LARGEST {
                return None;
            }
        }
        serde_json::from_slice(&bytes).ok()
    }
}

/// `first`: it was chosen, so it may say as much as `known`. It never replaces better times with worse ones.
fn choose(record: Record, duration_ms: u64, known: Option<&Lyrics>, first: bool) -> Option<Lyrics> {
    let length = (record.duration * 1000.) as u64;
    if length.abs_diff(duration_ms) > SAME_LENGTH_MS {
        return None;
    }
    let lines = record.lyricsfile.as_deref().and_then(read_file).filter(|l| l.iter().any(|l| !l.syllables.is_empty()));
    let (lines, sync_type) = match lines {
        Some(lines) => (lines, LyricsSyncType::SyllableSynced),
        None => (read_lrc(record.synced_lyrics.as_deref()?), LyricsSyncType::LineSynced),
    };
    let rank = |t: LyricsSyncType| t as u8;
    let least = known.filter(|k| !k.lines.is_empty()).map_or(0, |k| rank(k.sync_type) + u8::from(!first));
    // Times for a few words are worse than times for all of them.
    let worded = |lines: &[LyricLine]| {
        let sung = lines.iter().filter(|l| sung(&l.words));
        sung.clone().filter(|l| !l.syllables.is_empty()).count() as f32 / sung.count().max(1) as f32
    };
    let fewer = known.is_some_and(|k| k.sync_type == sync_type && worded(&lines) < worded(&k.lines));
    if lines.is_empty() || rank(sync_type) < least || fewer {
        return None;
    }
    if let Some(known) = known.filter(|k| k.sync_type != LyricsSyncType::Unsynced) {
        let starts: Vec<u64> = known.lines.iter().filter(|l| sung(&l.words)).map(|l| l.start_ms).collect();
        let near = |at: &&u64| {
            let i = lines.partition_point(|l| l.start_ms < **at);
            lines[i.saturating_sub(1)..(i + 1).min(lines.len())]
                .iter()
                .any(|l| l.start_ms.abs_diff(**at) <= SAME_LINE_MS)
        };
        if starts.iter().filter(near).count() * 2 < starts.len() {
            return None;
        }
    }
    let right_to_left =
        |c: char| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}');
    let rtl = lines.iter().filter(|l| l.words.chars().any(right_to_left)).count() * 2 > lines.len();
    Some(Lyrics {
        sync_type,
        lines,
        provider: Some("LRCLIB".into()),
        provider_display_name: Some("LRCLIB".into()),
        language: known.and_then(|k| k.language.clone()),
        is_rtl: rtl,
        colors: known.and_then(|k| k.colors),
        ..Lyrics::default()
    })
}

fn sung(words: &str) -> bool {
    words.chars().any(char::is_alphanumeric)
}

/// `[01:02.34] words`. A line can have several times.
fn read_lrc(text: &str) -> Vec<LyricLine> {
    fn time(stamp: &str) -> Option<u64> {
        let (minutes, seconds) = stamp.split_once(':')?;
        let seconds: f64 = seconds.parse().ok().filter(|s: &f64| (0. ..60.).contains(s))?;
        Some(u64::from(minutes.parse::<u16>().ok()?) * 60_000 + (seconds * 1000.).round() as u64)
    }
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(at) = time(stamp) else { break };
            times.push(at);
            rest = after.trim_start();
        }
        lines.extend(times.into_iter().map(|start_ms| LyricLine {
            start_ms,
            words: rest.into(),
            ..Default::default()
        }));
    }
    lines.sort_by_key(|l| l.start_ms);
    lines
}

#[derive(Default)]
struct Timed {
    text: String,
    start: Option<u64>,
    end: Option<u64>,
}

impl Timed {
    fn set(&mut self, key: &str, value: String) {
        match key {
            "text" => self.text = value,
            "start_ms" => self.start = value.parse().ok(),
            "end_ms" => self.end = value.parse().ok(),
            _ => {}
        }
    }
}

/// The lines of a `lyricsfile`. It is read event by event: people who can send records could also send one that
/// repeats itself or is nested without end.
fn read_file(text: &str) -> Option<Vec<LyricLine>> {
    /// A map with the key whose value comes next, or a list.
    enum Level {
        Map(Option<String>),
        List,
    }
    let mut parser = Parser::new_from_str(text);
    let mut levels: Vec<Level> = Vec::new();
    let mut lines = Vec::new();
    let (mut line, mut word, mut words) = (Timed::default(), Timed::default(), Vec::new());
    loop {
        // The names of the maps around this place: `lines`, or `lines` and `words`.
        let path = |levels: &[Level]| -> Vec<String> {
            levels.iter().filter_map(|l| if let Level::Map(Some(key)) = l { Some(key.clone()) } else { None }).collect()
        };
        match parser.next_token().ok()?.0 {
            Event::StreamEnd | Event::DocumentEnd => break,
            Event::Alias(_) => return None,
            Event::MappingStart(..) | Event::SequenceStart(..) if levels.len() > 8 => return None,
            Event::MappingStart(..) => levels.push(Level::Map(None)),
            Event::SequenceStart(..) => levels.push(Level::List),
            Event::MappingEnd | Event::SequenceEnd => {
                let map = matches!(levels.pop(), Some(Level::Map(_)));
                let path = path(&levels);
                match path.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                    ["lines"] if map => lines.extend(finish(std::mem::take(&mut line), std::mem::take(&mut words))),
                    ["lines", "words"] if map => words.push(std::mem::take(&mut word)),
                    _ => {}
                }
                if let Some(Level::Map(key)) = levels.last_mut() {
                    *key = None;
                }
            }
            Event::Scalar(value, ..) => {
                let around = path(&levels[..levels.len().saturating_sub(1)]);
                if let Some(Level::Map(key)) = levels.last_mut() {
                    match key.take() {
                        None => *key = Some(value),
                        Some(key) => match around.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                            ["lines"] => line.set(&key, value),
                            ["lines", "words"] => word.set(&key, value),
                            _ => {}
                        },
                    }
                }
            }
            _ => {}
        }
    }
    lines.sort_by_key(|l: &LyricLine| l.start_ms);
    Some(lines)
}

/// Without a time a line has no place in the song. Its words count only if all of them are found in it, in order.
fn finish(line: Timed, words: Vec<Timed>) -> Option<LyricLine> {
    let start_ms = line.start?;
    let mut from = 0;
    let syllables = words.iter().filter(|w| !w.text.trim().is_empty()).map(|w| {
        let word = w.text.trim();
        let start_byte = from + line.text.get(from..)?.find(word)?;
        from = start_byte + word.len();
        let start_ms = w.start?;
        Some(LyricSyllable { start_byte, start_ms, end_ms: w.end.filter(|end| *end > start_ms) })
    });
    let syllables: Vec<_> = syllables.collect::<Option<_>>().unwrap_or_default();
    let ordered = syllables.is_sorted_by_key(|s| s.start_ms);
    Some(LyricLine {
        start_ms,
        end_ms: line.end.filter(|end| *end > start_ms),
        words: line.text.as_str().into(),
        syllables: if ordered { syllables } else { Vec::new() },
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
version: "1"
metadata: { title: Paper Boats, words: [ { text: no } ] }
lines:
  - text: "Paper boats & rain"
    start_ms: 1000
    end_ms: 4000
    words:
      - { text: "Paper ", start_ms: 1000, end_ms: 1400 }
      - { text: "boats ", start_ms: 1400, end_ms: 2000 }
      - { text: "& rain", start_ms: 2100, end_ms: 3900 }
  - text: "it's a line without words"
    start_ms: 9000
  - text: "not where it says"
    start_ms: 12000
    words:
      - { text: "other", start_ms: 12000 }
  - text: "nobody knows when"
"#;

    fn known(sync_type: LyricsSyncType, starts: &[u64]) -> Lyrics {
        let lines = starts.iter().map(|&start_ms| LyricLine { start_ms, words: "la".into(), ..Default::default() });
        Lyrics { sync_type, lines: lines.collect(), language: Some("en".into()), ..Default::default() }
    }
    fn record(duration: f64, lrc: &str, file: &str) -> Record {
        Record { duration, synced_lyrics: Some(lrc.into()), lyricsfile: Some(file.into()) }
    }

    #[test]
    fn words_are_placed_in_their_line() {
        let lines = read_file(FILE).unwrap();
        assert_eq!(lines.iter().map(|l| l.start_ms).collect::<Vec<_>>(), [1000, 9000, 12_000]);
        let cues: Vec<_> = lines[0].syllables.iter().map(|s| (s.start_byte, s.start_ms, s.end_ms)).collect();
        assert_eq!(cues, [(0, 1000, Some(1400)), (6, 1400, Some(2000)), (12, 2100, Some(3900))]);
        assert_eq!((&*lines[1].words, lines[1].syllables.len()), ("it's a line without words", 0));
        assert!(lines[2].syllables.is_empty(), "a word that is not in the line");
    }

    #[test]
    fn a_file_made_to_do_harm_is_refused() {
        assert!(read_file("a: &a [x, x]\nlines: [*a, *a]").is_none());
        assert!(read_file(&format!("lines: {}", "[".repeat(100_000))).is_none());
        assert!(read_file("lines: [ { text: \"x").is_none());
    }

    #[test]
    fn lrc_lines_have_one_time_or_several() {
        let lines = read_lrc("[ti:Paper Boats]\n[00:12.50]second\n[00:01.00][01:02.345] first \n[00:20.00]\nno time");
        let seen: Vec<_> = lines.iter().map(|l| (l.start_ms, &*l.words)).collect();
        assert_eq!(seen, [(1000, "first"), (12_500, "second"), (20_000, ""), (62_345, "first")]);
    }

    #[test]
    fn a_record_is_used_only_when_it_is_the_same_recording_and_says_more() {
        use LyricsSyncType::*;
        let lrc = "[00:01.00]one\n[00:09.00]two\n[00:12.00]three";
        let pick = |r: Record, k: Option<&Lyrics>| choose(r, 60_000, k, false).map(|l| l.sync_type);
        assert_eq!(pick(record(60., lrc, FILE), None), Some(SyllableSynced));
        assert_eq!(pick(record(61.9, lrc, ""), None), Some(LineSynced));
        assert_eq!(pick(record(63., lrc, FILE), None), None, "another recording");
        assert_eq!(pick(record(60., lrc, ""), Some(&known(LineSynced, &[1000, 9000]))), None, "it knows no more");
        assert_eq!(pick(record(60., lrc, ""), Some(&known(Unsynced, &[0, 0]))), Some(LineSynced));
        assert_eq!(pick(record(60., lrc, FILE), Some(&known(LineSynced, &[2400, 8000]))), Some(SyllableSynced));
        assert_eq!(
            pick(record(60., lrc, FILE), Some(&known(LineSynced, &[5000, 30_000, 12_000]))),
            None,
            "other times"
        );
        let found = choose(record(60., lrc, FILE), 60_000, Some(&known(LineSynced, &[1000])), false).unwrap();
        assert_eq!(
            (found.provider.as_deref(), found.language.as_deref(), found.is_rtl),
            (Some("LRCLIB"), Some("en"), false)
        );
    }

    #[test]
    fn the_chosen_source_may_say_as_much_but_never_less() {
        use LyricsSyncType::*;
        let lrc = "[00:01.00]one\n[00:09.00]two\n[00:12.00]three";
        let pick = |r: Record, k: &Lyrics| choose(r, 60_000, Some(k), true).map(|l| l.sync_type);
        assert_eq!(pick(record(60., lrc, ""), &known(LineSynced, &[1000, 9000])), Some(LineSynced));
        assert_eq!(pick(record(60., lrc, FILE), &known(SyllableSynced, &[1000, 9000])), Some(SyllableSynced));
        assert_eq!(pick(record(60., lrc, ""), &known(SyllableSynced, &[1000, 9000])), None, "words became lines");
        assert_eq!(pick(record(60., lrc, ""), &known(LineSynced, &[30_000, 40_000])), None, "other times");
        assert_eq!(pick(record(70., lrc, ""), &known(Unsynced, &[0])), None, "another recording");
    }

    #[test]
    fn a_few_timed_words_do_not_replace_timed_words_everywhere() {
        use LyricsSyncType::*;
        let mut all = known(SyllableSynced, &[1000, 9000, 12_000]);
        let pick = |k: &Lyrics| choose(record(60., "", FILE), 60_000, Some(k), true).map(|l| l.sync_type);
        // The record has words in one of its three lines.
        all.lines[0].syllables = vec![LyricSyllable::default()];
        assert_eq!(pick(&all), Some(SyllableSynced));
        all.lines[1].syllables = vec![LyricSyllable::default()];
        assert_eq!(pick(&all), None);
    }

    /// Answers every request with `head` and counts them.
    fn refusing(head: &'static str) -> (Lrclib, std::sync::Arc<AtomicU64>) {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let source = Lrclib::default();
        source.address.set(format!("http://{}/get", server.local_addr().unwrap())).unwrap();
        source.on.store(true, Relaxed);
        let asked = std::sync::Arc::new(AtomicU64::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for to in server.incoming() {
                let mut to = to.unwrap();
                count.fetch_add(1, Relaxed);
                let _ = to.read(&mut [0; 4096]);
                let _ = write!(to, "HTTP/1.1 {head}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            }
        });
        (source, asked)
    }

    #[test]
    fn a_source_that_refuses_is_not_asked_again_for_every_song() {
        let run = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        for (head, least, asks) in [
            ("403 Forbidden", REFUSED, 1),
            ("401 Unauthorized", REFUSED, 1),
            ("403 Forbidden\r\nretry-after: 7200", 7200, 1),
            ("429 Too Many Requests", PAUSE, 1),
            ("404 Not Found", 0, 3),
        ] {
            let (source, asked) = refusing(head);
            for _ in 0..3 {
                assert!(run.block_on(source.better(&Track::default(), None)).is_none());
            }
            assert_eq!(asked.load(Relaxed), asks, "{head}");
            let rest = source.rest.load(Relaxed).saturating_sub(now());
            assert!(rest <= least && rest + 30 >= least, "{head}: {rest}");
        }
    }

    #[test]
    fn nothing_is_asked_until_it_is_switched_on() {
        let source = Lrclib::default();
        let track = Track::default();
        let run = tokio::runtime::Builder::new_current_thread().build().unwrap();
        // Without a runtime for network a request would panic.
        assert!(run.block_on(source.better(&track, None)).is_none());
        source.on.store(true, Relaxed);
        source.rest.store(now() + 100, Relaxed);
        assert!(run.block_on(source.better(&track, None)).is_none(), "it asked for a rest");
        source.rest.store(0, Relaxed);
        let words = known(LyricsSyncType::SyllableSynced, &[1]);
        assert!(run.block_on(source.better(&track, Some(&words))).is_none(), "there is nothing to gain");
    }

    /// The other end counts what arrives, once with the settings of a first start and once with the switch on.
    #[test]
    fn a_new_installation_sends_nothing_and_the_switch_sends_only_what_it_names() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let source = Lrclib::default();
        source.address.set(format!("http://{}/get", server.local_addr().unwrap())).unwrap();
        let artist = gravify_model::ArtistRef { name: "Mira".into(), ..Default::default() };
        let track = Track {
            uri: gravify_model::Uri::track("secret"),
            name: "Paper Boats".into(),
            artists: vec![artist].into(),
            duration_ms: 60_000,
            ..Default::default()
        };
        let run = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        source.on.store(gravify_state::Settings::default().lyrics_words, Relaxed);
        // Spotify has none for this song, which is when there is most to gain.
        assert!(run.block_on(source.better(&track, None)).is_none());
        server.set_nonblocking(true).unwrap();
        assert!(server.accept().is_err(), "somebody asked");

        server.set_nonblocking(false).unwrap();
        source.on.store(true, Relaxed);
        let answers = std::thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            let mut asked = [0; 4096];
            let length = to.read(&mut asked).unwrap();
            let body = r#"{"duration":60,"syncedLyrics":"[00:01.00]one"}"#;
            write!(to, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&asked[..length]).into_owned()
        });
        assert_eq!(run.block_on(source.better(&track, None)).unwrap().lines.len(), 1);
        let asked = answers.join().unwrap();
        assert!(
            asked.starts_with("GET /get?track_name=Paper+Boats&artist_name=Mira&album_name=&duration=60 "),
            "{asked}"
        );
        assert!(!asked.contains("secret") && !asked.to_lowercase().contains("cookie"), "{asked}");
    }
}
