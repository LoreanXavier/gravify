//! The other sources of lyrics that "Lyrics and full screen extras" can ask instead of LRCLIB: lrc.red, NetEase Cloud
//! Music and Genius. Only the chosen one is asked, and what each of them learns stands in its request below. Lyrics of
//! another song are worse than none, so an answer counts only if it names the same recording.
//! `docs/spec/lyrics.md`, "Our lyrics".

use crate::lrclib::{fits_times, now, read_file, read_lrc, right_to_left, send, web, SAME_LENGTH_MS};
use gravify_model::{LyricLine, LyricSyllable, Lyrics, LyricsAlternative, LyricsSyncType, Track};
use gravify_state::builtin::{shortened, Source};
use icu_normalizer::ComposingNormalizerBorrowed;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Larger answers are no lyrics. The pages of Genius bring a whole site with them.
const LARGEST: usize = 1 << 20;
const LARGEST_PAGE: usize = 4 << 20;
/// More lines than any song has.
const MOST_LINES: usize = 3000;
/// How far a line and its translation may be apart.
const SAME_MOMENT_MS: u64 = 400;

#[derive(Default)]
pub(crate) struct Sources {
    /// Seconds since 1970 until which each wants no more requests.
    rest: [AtomicU64; 3],
    #[cfg(test)]
    address: std::sync::OnceLock<String>,
}

impl Sources {
    /// The lyrics of the chosen source. `isrc` is the code of the recording, which only lrc.red needs. Whatever goes
    /// wrong here is the same as no lyrics.
    pub async fn ask(
        &self,
        source: Source,
        track: &Track,
        isrc: Option<&str>,
        known: Option<&Lyrics>,
    ) -> Option<Lyrics> {
        let found = match source {
            Source::LrcRed => self.lrc_red(track, isrc?).await?,
            Source::Netease => self.netease(track).await?,
            Source::Genius => self.genius(track).await?,
            Source::Spotify | Source::Lrclib => return None,
        };
        // The code of lrc.red names the recording. A search can still find one that is only as long.
        let sure = source == Source::LrcRed || found.sync_type == LyricsSyncType::Unsynced;
        if !found.lines.iter().any(|l| l.words.chars().any(char::is_alphanumeric))
            || !sure && !fits_times(&found.lines, known)
        {
            return None;
        }
        Some(Lyrics {
            is_rtl: right_to_left(&found.lines),
            provider: Some(source.name().into()),
            provider_display_name: Some(source.name().into()),
            colors: known.and_then(|k| k.colors),
            ..found
        })
    }

    fn address(&self, real: &str, path: &str) -> String {
        #[cfg(test)]
        let real = self.address.get().map_or_else(|| panic!("a test must not ask {real}"), |a| a.as_str());
        format!("{real}{path}")
    }

    async fn get(&self, place: usize, request: reqwest::RequestBuilder, largest: usize) -> Option<Vec<u8>> {
        let rest = &self.rest[place];
        if now() < rest.load(Relaxed) {
            return None;
        }
        send(request, rest, largest).await
    }

    /// It receives the code of the recording and nothing else.
    async fn lrc_red(&self, track: &Track, isrc: &str) -> Option<Lyrics> {
        let code = isrc.trim().to_ascii_uppercase();
        if code.len() != 12 || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let address = self.address("https://lrc.red", &format!("/s/{code}.lyricsfile.yaml"));
        let request = web()?.get(address).header("X-Client-ID", concat!("gravify/", env!("CARGO_PKG_VERSION")));
        let answer = String::from_utf8(self.get(0, request, LARGEST).await?).ok()?;
        let file = read_file(&answer)?;
        // The file does not have to say how long the song is, but it must not say something else.
        if file.duration_ms.is_some_and(|ms| ms.abs_diff(track.duration_ms) > SAME_LENGTH_MS) {
            return None;
        }
        Some(timed(file.lines))
    }

    /// It receives title and artist, then the number of the song that it found.
    async fn netease(&self, track: &Track) -> Option<Lyrics> {
        let words = searched(track)?;
        let search = web()?.get(self.address("https://music.163.com", "/api/search/get")).query(&[
            ("type", "1"),
            ("limit", "20"),
            ("s", &*words),
        ]);
        let answer: Value = serde_json::from_slice(&self.get(1, search, LARGEST).await?).ok()?;
        let songs = answer["result"]["songs"].as_array()?;
        let off = |song: &&Value| song["duration"].as_u64().map_or(u64::MAX, |ms| ms.abs_diff(track.duration_ms));
        let same = |song: &&Value| {
            let artists = song["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str());
            off(song) <= SAME_LENGTH_MS && same_song(track, song["name"].as_str().unwrap_or(""), artists)
        };
        let id = songs.iter().filter(same).min_by_key(off)?["id"].as_u64()?;
        let lyrics = web()?.get(self.address("https://music.163.com", "/api/song/lyric")).query(&[
            ("id", &*id.to_string()),
            ("lv", "-1"),
            ("kv", "-1"),
            ("tv", "-1"),
            ("yv", "-1"),
        ]);
        read_netease(&serde_json::from_slice(&self.get(1, lyrics, LARGEST).await?).ok()?)
    }

    /// It receives title and artist, then the address of the page that it found.
    async fn genius(&self, track: &Track) -> Option<Lyrics> {
        let words = searched(track)?;
        let search = web()?
            .get(self.address("https://genius.com", "/api/search/song"))
            .query(&[("per_page", "20"), ("q", &*words)]);
        let answer: Value = serde_json::from_slice(&self.get(2, search, LARGEST).await?).ok()?;
        let hits = answer["response"]["sections"].as_array()?.iter().filter_map(|s| s["hits"].as_array()).flatten();
        let path = hits.map(|hit| &hit["result"]).find_map(|song| {
            let main = song["primary_artist"]["name"].as_str();
            let artists = song["primary_artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str());
            let same = same_song(track, song["title"].as_str()?, main.into_iter().chain(artists));
            let path = song["path"].as_str().filter(|p| p.starts_with('/') && !p.starts_with("//"))?;
            (same && song["instrumental"].as_bool() != Some(true)).then_some(path)
        })?;
        let page = web()?.get(self.address("https://genius.com", path));
        let page = String::from_utf8(self.get(2, page, LARGEST_PAGE).await?).ok()?;
        let lines = read_page(&page).into_iter().map(|words| LyricLine { words: words.into(), ..Default::default() });
        Some(Lyrics { sync_type: LyricsSyncType::Unsynced, lines: lines.collect(), ..Default::default() })
    }
}

fn timed(mut lines: Vec<LyricLine>) -> Lyrics {
    lines.truncate(MOST_LINES);
    let words = lines.iter().any(|l| !l.syllables.is_empty());
    let sync_type = if words { LyricsSyncType::SyllableSynced } else { LyricsSyncType::LineSynced };
    Lyrics { sync_type, lines, ..Default::default() }
}

/// What a search is asked for.
fn searched(track: &Track) -> Option<String> {
    let artist = track.artists.first().filter(|a| !a.name.is_empty())?;
    (!track.name.is_empty()).then(|| format!("{} {}", shortened(&track.name), artist.name))
}

/// Letters and digits only, so that "Don’t" and "dont" are one.
fn folded(name: &str) -> String {
    let name = ComposingNormalizerBorrowed::new_nfkc().normalize(name);
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The same title, apart from what [`shortened`] leaves out, and an artist in common. "Live" and "Remix" stay in the
/// title: those are other recordings.
fn same_song<'a>(track: &Track, title: &str, mut artists: impl Iterator<Item = &'a str>) -> bool {
    let (ours, theirs) = (folded(&shortened(&track.name)), folded(&shortened(title)));
    !ours.is_empty()
        && ours == theirs
        && artists.any(|name| {
            let name = folded(name);
            !name.is_empty() && track.artists.iter().any(|ours| folded(&ours.name) == name)
        })
}

fn read_netease(answer: &Value) -> Option<Lyrics> {
    let read = |key: &str| answer[key]["lyric"].as_str().unwrap_or("");
    let words = read_yrc(read("yrc"));
    let has_words = words.iter().any(|l| !l.syllables.is_empty());
    let (mut lines, translated) =
        if has_words { (words, read("ytlrc")) } else { (read_lrc(read("lrc")), read("tlyric")) };
    lines.retain(|l| !is_credit(&l.words));
    if lines.is_empty() {
        return None;
    }
    let mut lyrics = timed(lines);
    let translated: Vec<LyricLine> = read_lrc(translated).into_iter().filter(|l| !l.words.is_empty()).collect();
    if !translated.is_empty() {
        let at = |line: &LyricLine| {
            let near = translated.iter().min_by_key(|t| t.start_ms.abs_diff(line.start_ms))?;
            let fits = near.start_ms.abs_diff(line.start_ms) <= SAME_MOMENT_MS && !line.words.trim().is_empty();
            fits.then(|| near.words.clone())
        };
        let lines = lyrics.lines.iter().map(|l| at(l).unwrap_or_default()).collect();
        lyrics.alternatives.push(LyricsAlternative { language: "zh".into(), lines });
    }
    Some(lyrics)
}

/// `[start,length](start,length,0)word (start,length,0)word`, all in milliseconds.
fn read_yrc(text: &str) -> Vec<LyricLine> {
    fn numbers(text: &str) -> Option<Vec<u64>> {
        text.split(',').map(|n| n.trim().parse().ok()).collect()
    }
    /// The next time in round brackets and what is before it. Words can have brackets too.
    fn cue(text: &str) -> Option<(&str, u64, u64, &str)> {
        let mut from = 0;
        while let Some(open) = text[from..].find('(').map(|n| n + from) {
            let end = text[open..].find(')')? + open;
            if let Some([start, length, _]) = numbers(&text[open + 1..end]).as_deref() {
                return Some((&text[..open], *start, *length, &text[end + 1..]));
            }
            from = open + 1;
        }
        None
    }
    let line = |line: &str| -> Option<LyricLine> {
        let (head, mut rest) = line.trim().strip_prefix('[')?.split_once(']')?;
        let [start_ms, length] = numbers(head)?[..] else { return None };
        let (mut words, mut syllables) = (String::new(), Vec::new());
        while let Some((_, start, length, after)) = cue(rest) {
            let word = cue(after).map_or(after, |next| next.0);
            let sung = word.trim_start();
            if !sung.is_empty() {
                let start_byte = words.len() + word.len() - sung.len();
                let end_ms = (length > 0).then(|| start.saturating_add(length));
                syllables.push(LyricSyllable { start_byte, start_ms: start, end_ms });
            }
            words.push_str(word);
            rest = after;
        }
        if !syllables.is_sorted_by_key(|s| s.start_ms) {
            syllables.clear();
        }
        let end_ms = (length > 0).then(|| start_ms.saturating_add(length));
        Some(LyricLine { start_ms, end_ms, words: words.trim_end().into(), syllables, ..Default::default() })
    };
    let mut lines: Vec<_> = text.lines().filter_map(line).collect();
    lines.sort_by_key(|l| l.start_ms);
    lines
}

/// Who wrote and made the song. NetEase puts that between the lines.
fn is_credit(line: &str) -> bool {
    const HAN: [&str; 32] = [
        "词", "詞", "曲", "编", "編", "制作", "製作", "监制", "監製", "混音", "母带", "母帶", "录音", "錄音", "和声",
        "和聲", "吉他", "贝斯", "貝斯", "鼓", "键盘", "弦乐", "出品", "发行", "發行", "企划", "统筹", "演唱", "原唱",
        "版权", "工程", "推广",
    ];
    const WORK: [&str; 18] = [
        "lyrics",
        "lyricist",
        "composer",
        "composed",
        "producer",
        "produced",
        "written",
        "writer",
        "arranger",
        "arranged",
        "arrangement",
        "mixing",
        "mixed",
        "mastering",
        "mastered",
        "recorded",
        "engineer",
        "isrc",
    ];
    const PLAYED: [&str; 12] = [
        "vocal",
        "vocals",
        "guitar",
        "guitars",
        "bass",
        "drums",
        "piano",
        "keyboards",
        "synthesizer",
        "strings",
        "percussion",
        "programming",
    ];
    if line.contains("纯音乐") {
        return true;
    }
    let Some((label, _)) = line.split_once([':', '：']) else { return false };
    let label = label.trim().to_lowercase();
    if label.chars().count() > 24 {
        return false;
    }
    let han = label.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let words: Vec<&str> = label.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let any = |of: &[&str]| words.iter().any(|w| of.contains(w));
    // "Produced by" and "Electric Guitar", but not "Written in the stars".
    let made = any(&WORK) && (words.len() <= 2 || words.last() == Some(&"by"));
    han && HAN.iter().any(|w| label.contains(w))
        || made
        || words.len() <= 4 && any(&PLAYED)
        || matches!(&*label, "op" | "sp")
}

/// The lines in the boxes for lyrics of a page of Genius, without headings such as "[Verse]".
fn read_page(page: &str) -> Vec<String> {
    const EMPTY: [&str; 6] = ["br", "img", "input", "hr", "meta", "link"];
    let mut text = String::new();
    let mut rest = page;
    // How deep the text is in a box, and from which depth on it is something else, such as a button.
    let (mut depth, mut skipped) = (0usize, None::<usize>);
    while let Some(open) = rest.find('<') {
        let (before, tag) = rest.split_at(open);
        if depth > 0 && skipped.is_none() {
            // A line ends only where the page says so, not where its source does.
            text.extend(before.chars().map(|c| if c.is_whitespace() { ' ' } else { c }));
        }
        let Some(end) = tag_end(tag) else { break };
        let (tag, after) = (&tag[1..end], &tag[end + 1..]);
        rest = after;
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase();
        if depth == 0 {
            if name == "div" && tag.contains("data-lyrics-container=\"true\"") {
                (depth, skipped) = (1, None);
                text.push('\n');
            }
            continue;
        }
        if tag.starts_with('/') {
            depth -= 1;
            if skipped.is_some_and(|from| depth < from) {
                skipped = None;
            }
        } else if name == "br" {
            if skipped.is_none() {
                text.push('\n');
            }
        } else if !name.is_empty() && !tag.ends_with('/') && !EMPTY.contains(&&*name) {
            depth += 1;
            let other = tag.contains("data-exclude-from-selection=\"true\"") || matches!(&*name, "script" | "style");
            if skipped.is_none() && other {
                skipped = Some(depth);
            }
        }
    }
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().take(MOST_LINES) {
        let line = unescaped(line).split_whitespace().collect::<Vec<_>>().join(" ");
        let heading = line.starts_with('[') && line.ends_with(']');
        let empty = line.is_empty() || heading;
        if !empty {
            lines.push(line);
        } else if lines.last().is_some_and(|l| !l.is_empty()) {
            lines.push(String::new());
        }
    }
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// Where a tag ends. A `>` in quotes does not end it.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    tag.bytes().position(|b| {
        match quote {
            Some(open) if b == open => quote = None,
            Some(_) => {}
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            None => return b == b'>',
        }
        false
    })
}

fn unescaped(text: &str) -> String {
    let named: HashMap<&str, char> =
        [("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("nbsp", ' ')].into();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest[1..].find(';').filter(|n| *n <= 8).and_then(|n| {
            let name = &rest[1..=n];
            let code = name.strip_prefix('#').and_then(|code| match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => code.parse().ok(),
            });
            Some((code.and_then(char::from_u32).or_else(|| named.get(name).copied())?, n + 2))
        });
        let (c, length) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::ArtistRef;
    use std::io::{Read, Write};

    fn track(name: &str, artist: &str) -> Track {
        Track {
            uri: gravify_model::Uri::track("secret"),
            name: name.into(),
            artists: vec![ArtistRef { name: artist.into(), ..Default::default() }].into(),
            duration_ms: 60_000,
            ..Default::default()
        }
    }

    /// Answers in this order, and returns what was asked.
    fn ask(
        source: Source,
        track: &Track,
        known: Option<&Lyrics>,
        answers: Vec<(&'static str, String)>,
    ) -> (Option<Lyrics>, Vec<String>, Sources) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let sources = Sources::default();
        sources.address.set(format!("http://{}", server.local_addr().unwrap())).unwrap();
        server.set_nonblocking(true).unwrap();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let over = done.clone();
        let thread = std::thread::spawn(move || {
            let (mut asked, mut answers) = (Vec::new(), answers.into_iter());
            while !over.load(Relaxed) {
                let Ok((mut to, _)) = server.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                };
                to.set_nonblocking(false).unwrap();
                let mut bytes = [0; 4096];
                let length = to.read(&mut bytes).unwrap();
                asked.push(String::from_utf8_lossy(&bytes[..length]).into_owned());
                let (head, body) = answers.next().unwrap_or(("404 Not Found", String::new()));
                write!(to, "HTTP/1.1 {head}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                    .unwrap();
            }
            asked
        });
        let run = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let found = run.block_on(sources.ask(source, track, Some("usabc2400001"), known));
        done.store(true, Relaxed);
        (found, thread.join().unwrap(), sources)
    }

    const FILE: &str = "metadata: { duration_ms: 60500 }\nlines:\n  - text: Paper boats\n    start_ms: 1000\n    \
                        words: [ { text: 'Paper ', start_ms: 1000 }, { text: boats, start_ms: 1500 } ]\n";

    #[test]
    fn lrc_red_learns_only_the_code_of_the_recording() {
        let song = track("Paper Boats", "Mira");
        let (found, asked, _) = ask(Source::LrcRed, &song, None, vec![("200 OK", FILE.into())]);
        let found = found.unwrap();
        assert_eq!((found.sync_type, found.provider.as_deref()), (LyricsSyncType::SyllableSynced, Some("lrc.red")));
        assert!(asked.len() == 1 && asked[0].starts_with("GET /s/USABC2400001.lyricsfile.yaml "), "{asked:?}");
        let all = asked[0].to_lowercase();
        assert!(all.contains("x-client-id: gravify/") && all.contains("user-agent: gravify/"), "{all}");
        for private in ["secret", "paper", "mira", "cookie", "authorization"] {
            assert!(!all.contains(private), "{private}");
        }
        let longer = FILE.replace("60500", "75000");
        assert!(ask(Source::LrcRed, &song, None, vec![("200 OK", longer)]).0.is_none(), "another length");
        let run = tokio::runtime::Builder::new_current_thread().build().unwrap();
        // Without an address a request would panic.
        for code in [None, Some("../../x"), Some("USABC240000/")] {
            assert!(run.block_on(Sources::default().ask(Source::LrcRed, &song, code, None)).is_none());
        }
    }

    fn netease_search() -> String {
        let song = |id: u32, name: &str, artist: &str, ms: u32| {
            format!(r#"{{"id":{id},"name":"{name}","artists":[{{"name":"{artist}"}}],"duration":{ms}}}"#)
        };
        let songs = [
            song(1, "Paper Boats (Live)", "Mira", 60_000),
            song(2, "Paper Boats", "Somebody Else", 60_000),
            song(3, "Paper Boats", "MIRA", 64_000),
            song(4, "Paper Boats", "MIRA", 61_500),
            song(5, "paper boats", "Mira", 60_300),
        ];
        format!(r#"{{"result":{{"songs":[{}]}}}}"#, songs.join(","))
    }

    #[test]
    fn netease_is_asked_for_the_same_recording_and_its_credits_are_left_out() {
        let lyrics = serde_json::json!({
            "lrc": { "lyric": "[00:00.00] 作词 : Mira\n[00:01.00]Paper boats (oh)" },
            "yrc": { "lyric": "{\"t\":0,\"c\":[{\"tx\":\"x\"}]}\n[0,900](0,900,0)作曲 : Mira\n[1000,2000](1000,400,0)Paper (1400,500,0)boats (1900,100,0)(oh)\n[9000,10](9000,10,0)Lyrics by：Mira\n[5000,100](5000,100,0)Drift: away" },
            "ytlrc": { "lyric": "[00:01.10]纸船\n[00:30.00]没有" },
            "tlyric": { "lyric": null },
        });
        let song = track("Paper Boats (feat. Ada)", "Mira");
        let (found, asked, _) =
            ask(Source::Netease, &song, None, vec![("200 OK", netease_search()), ("200 OK", lyrics.to_string())]);
        let found = found.unwrap();
        assert!(asked[0].starts_with("GET /api/search/get?type=1&limit=20&s=Paper+Boats+Mira "), "{asked:?}");
        assert!(asked[1].starts_with("GET /api/song/lyric?id=5&"), "the one that is as long: {asked:?}");
        assert!(!asked.concat().contains("secret"));
        let lines: Vec<_> = found.lines.iter().map(|l| (l.start_ms, &*l.words)).collect();
        assert_eq!(lines, [(1000, "Paper boats (oh)"), (5000, "Drift: away")]);
        let cues: Vec<_> = found.lines[0].syllables.iter().map(|s| (s.start_byte, s.start_ms, s.end_ms)).collect();
        assert_eq!(cues, [(0, 1000, Some(1400)), (6, 1400, Some(1900)), (12, 1900, Some(2000))]);
        assert_eq!(
            found.alternatives,
            [LyricsAlternative { language: "zh".into(), lines: vec!["纸船".into(), "".into()] }]
        );
        // Spotify has the lines elsewhere, so it is another recording after all.
        let line = |start_ms| LyricLine { start_ms, words: "la".into(), ..Default::default() };
        let lines = vec![line(20_000), line(30_000), line(40_000)];
        let known = Lyrics { sync_type: LyricsSyncType::LineSynced, lines, ..Default::default() };
        let answers = vec![("200 OK", netease_search()), ("200 OK", lyrics.to_string())];
        assert!(ask(Source::Netease, &song, Some(&known), answers).0.is_none());
        let (found, asked, _) =
            ask(Source::Netease, &track("Paper Boats", "Ada"), None, vec![("200 OK", netease_search())]);
        assert!(found.is_none() && asked.len() == 1, "nobody has it, so nothing more is asked");
    }

    #[test]
    fn genius_gives_plain_lines_without_headings_and_buttons() {
        let hit = |title: &str, artist: &str, path: &str| serde_json::json!({ "result": { "title": title, "path": path, "primary_artist": { "name": artist } } });
        let hits = [
            hit("Paper Boats", "Genius Translations", "/other"),
            hit("Paper Boats", "Mira", "//elsewhere.example/x"),
            hit("Paper Boats", "Mira", "/Mira-paper-boats-lyrics"),
        ];
        let search = serde_json::json!({ "response": { "sections": [{ "hits": hits }] } }).to_string();
        let page = r#"<html><p>no</p><div data-lyrics-container="true" class="a>b"><div data-exclude-from-selection="true">
            <button>12 Contributors</button><svg><path d="M1"/></svg></div>[Verse 1]<br/>Paper boats &amp; rain<br>
            <a href="/x"><span>it&#x27;s   late</span></a><br/><br/>[Chorus]<br/></div><div>no</div>
            <div data-lyrics-container="true">Drift<i> on</i><br/>&bogus; 5 &lt; 6</div><p>no</p>"#;
        let song = track("Paper Boats - Remastered 2011", "Mira");
        let (found, asked, _) = ask(Source::Genius, &song, None, vec![("200 OK", search), ("200 OK", page.into())]);
        let found = found.unwrap();
        assert!(asked[1].starts_with("GET /Mira-paper-boats-lyrics "), "{asked:?}");
        assert_eq!(found.sync_type, LyricsSyncType::Unsynced);
        let lines: Vec<_> = found.lines.iter().map(|l| &*l.words).collect();
        assert_eq!(lines, ["Paper boats & rain", "it's late", "", "Drift on", "&bogus; 5 < 6"]);
    }

    #[test]
    fn a_source_that_asks_for_a_rest_gets_it_and_the_others_go_on() {
        let song = track("Paper Boats", "Mira");
        let (found, asked, sources) =
            ask(Source::Genius, &song, None, vec![("429 Slow Down\r\nretry-after: 500", "".into())]);
        assert!(found.is_none() && asked.len() == 1);
        let rests: Vec<bool> = sources.rest.iter().map(|r| r.load(Relaxed) > now() + 400).collect();
        assert_eq!(rests, [false, false, true]);
        let run = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        // Nobody answers at that address any more, so a request would take a moment. This one is not sent.
        assert!(run.block_on(sources.ask(Source::Genius, &song, None, None)).is_none());
        for answer in [("200 OK", "<html>"), ("500 Broken", "{}"), ("302 Found\r\nlocation: http://127.0.0.1:9/", "")] {
            let answers = vec![(answer.0, answer.1.to_owned())];
            assert!(ask(Source::Netease, &song, None, answers).0.is_none(), "{answer:?}");
        }
    }

    #[test]
    fn broken_pages_and_files_do_no_harm() {
        for page in [
            "<div data-lyrics-container=\"true\">a",
            "<div data-lyrics-container=\"true\"></div></div></div>",
            "<",
            "<a href=\"<",
        ] {
            assert!(read_page(page).len() <= 1);
        }
        assert_eq!(unescaped("&#0;&#x110000;&;&amp"), "\0&#x110000;&;&amp");
        for text in ["[1,2", "[1,2](", "[1,2](3,4,5", "[a,b](1,2,3)x", "[1,2](é,ü)(1,1,0)é"] {
            read_yrc(text);
        }
    }

    #[test]
    fn only_credits_are_taken_for_credits() {
        for line in [
            "作词 : Mira",
            "编曲：Mira",
            "Lyrics by: Mira",
            "Produced by：Mira",
            "OP: Boat Press",
            "Electric Guitar：Mira",
            "Lead & Backing Vocals: Mira",
            "Mixed and mastered by: Ada",
            "纯音乐，请欣赏",
        ] {
            assert!(is_credit(line), "{line}");
        }
        for line in [
            "Paper boats",
            "And she said: drift",
            "我说: 再见",
            "Remember this: we were here",
            "Written in the stars: us",
            "The guitar in the corner sang: go",
            "12:30",
        ] {
            assert!(!is_credit(line), "{line}");
        }
    }
}
