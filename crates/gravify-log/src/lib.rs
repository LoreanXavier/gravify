//! What the program did, in a file on this computer that its user can send when something is wrong. It goes nowhere by
//! itself. Lines are written on a thread of their own, so a frame or the sound never waits for the disk.
//!
//! Whoever reads the file must not learn who the user is or what they hear. [`clean`] sees to that for every line, so
//! that nobody who adds one has to think of it.

mod clean;
mod time;

pub use clean::clean;
pub use time::stamp;

use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// A file that reaches this length becomes the one before, and a new one begins.
const MOST: u64 = 512 << 10;
/// So much of both is handed out. GitHub takes no longer text, and it is some hours of music.
const HANDED_OUT: usize = 60_000;
const LONGEST_LINE: usize = 400;
/// So many lines can wait. A program that says more in one moment loses some, and the file says how many.
const WAITING: usize = 2000;

enum Message {
    Line(SystemTime, &'static str, String),
    /// One that is clean already.
    Clean(SystemTime, &'static str, String),
    /// Everything before it is on the disk when the answer comes.
    Flush(SyncSender<()>),
}

struct Log {
    file: PathBuf,
    to: SyncSender<Message>,
    lost: AtomicU32,
}

static LOG: OnceLock<Log> = OnceLock::new();

/// Writes a line about `area`: `note!("player", "jump to {} ms", at)`. Nothing happens before [`begin`].
#[macro_export]
macro_rules! note {
    ($area:expr, $($words:tt)+) => { $crate::write($area, format_args!($($words)+)) };
}

/// The same for something that went wrong. It is also said in the console, if there is one.
#[macro_export]
macro_rules! trouble {
    ($area:expr, $($words:tt)+) => {{
        eprintln!($($words)+);
        $crate::write($area, format_args!($($words)+));
    }};
}

/// From now on lines are kept in `file`. `about` names the program and its version. Only the first call counts.
pub fn begin(file: PathBuf, about: &str) {
    let (to, from) = sync_channel(WAITING);
    if LOG.set(Log { file: file.clone(), to, lost: AtomicU32::new(0) }).is_err() {
        return;
    }
    // Without the thread there is no log. The program works as well.
    let _ = std::thread::Builder::new().name("log".into()).spawn(move || keep(&file, &from));
    write("start", format_args!("---------- {about}"));
}

pub fn write(area: &'static str, words: fmt::Arguments) {
    send(|| Message::Line(SystemTime::now(), area, words.to_string()));
}

/// For words that [`clean`] would take for a key, such as the place of a fault. The caller has looked that they name
/// nobody.
pub fn write_clean(area: &'static str, words: &str) {
    send(|| Message::Clean(SystemTime::now(), area, words.to_owned()));
}

fn send(line: impl FnOnce() -> Message) {
    let Some(log) = LOG.get() else { return };
    let line = line();
    if let Err(TrySendError::Full(_)) = log.to.try_send(line) {
        log.lost.fetch_add(1, Ordering::Relaxed);
    }
}

/// Waits a moment until everything that was said is in the file.
pub fn flush() {
    let Some(log) = LOG.get() else { return };
    let (to, done) = sync_channel(1);
    if log.to.try_send(Message::Flush(to)).is_ok() {
        let _ = done.recv_timeout(Duration::from_secs(1));
    }
}

/// The end of the log with `below` under it, for the one who wants to send it.
pub fn text(below: &str) -> String {
    flush();
    let room = HANDED_OUT.saturating_sub(below.len());
    LOG.get().map_or_else(String::new, |log| last_of(&log.file, room)) + below
}

fn last_of(file: &Path, room: usize) -> String {
    // A computer that was switched off in the middle of a line leaves anything behind.
    let read = |path: &Path| std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let all = read(&before(file)) + &read(file);
    let mut from = all.len().saturating_sub(room);
    while !all.is_char_boundary(from) {
        from += 1;
    }
    // Whole lines only.
    let from = if from == 0 { 0 } else { all[from..].find('\n').map_or(from, |at| from + at + 1) };
    all[from..].to_owned()
}

/// All files of a log, for the one who removes it.
pub fn files(log: &Path) -> [PathBuf; 2] {
    [log.to_owned(), before(log)]
}

/// Where the lines before the last [`MOST`] bytes are.
fn before(file: &Path) -> PathBuf {
    let name = file.file_stem().and_then(|n| n.to_str()).unwrap_or("log");
    file.with_file_name(format!("{name}-before.txt"))
}

fn keep(file: &Path, from: &Receiver<Message>) {
    let mut out = open(file);
    // What was said last, and how often it came again since.
    let mut last = (String::new(), 0u32);
    while let Ok(message) = from.recv() {
        let mut text = String::new();
        let mut waits = Vec::new();
        // What came meanwhile goes to the disk in one piece.
        for message in std::iter::once(message).chain(from.try_iter()).take(WAITING) {
            let line = match message {
                Message::Line(at, area, words) => Some((at, area, one_line(&words))),
                Message::Clean(at, area, words) => Some((at, area, words.replace(['\r', '\n'], " "))),
                Message::Flush(to) => {
                    again(&mut text, &mut last.1);
                    waits.push(to);
                    None
                }
            };
            if let Some((at, area, words)) = line {
                let lost = LOG.get().map_or(0, |log| log.lost.swap(0, Ordering::Relaxed));
                if lost > 0 {
                    let _ = writeln!(text, "{} log      {lost} lines are missing here", time::stamp(at));
                }
                let line = format!("{area:<8} {words}");
                if line == last.0 {
                    last.1 += 1;
                    continue;
                }
                again(&mut text, &mut last.1);
                let _ = writeln!(text, "{} {line}", time::stamp(at));
                last.0 = line;
            }
        }
        if let Some((file_now, length)) = &mut out {
            *length += text.len() as u64;
            let _ = file_now.write_all(text.as_bytes());
        }
        if out.as_ref().is_some_and(|(_, length)| *length > MOST) {
            // Windows renames no open file.
            out = None;
            if std::fs::rename(file, before(file)).is_err() {
                // Somebody holds the older one. Without it this one would grow for ever.
                let _ = File::create(file);
            }
        }
        if out.is_none() {
            out = open(file);
        }
        for to in waits {
            let _ = to.send(());
        }
    }
}

/// A line that comes many times in a row is written once, with their number behind it.
fn again(text: &mut String, times: &mut u32) {
    if *times > 0 {
        let _ = writeln!(text, "{} log      the same {times} times more", time::stamp(SystemTime::now()));
    }
    *times = 0;
}

fn open(file: &Path) -> Option<(File, u64)> {
    std::fs::create_dir_all(file.parent()?).ok()?;
    let out = OpenOptions::new().create(true).append(true).open(file).ok()?;
    let length = out.metadata().map_or(0, |m| m.len());
    Some((out, length))
}

fn one_line(words: &str) -> String {
    // Long lists are cut before the work of cleaning them.
    let cut = words.char_indices().nth(LONGEST_LINE * 4).map(|(at, _)| at);
    // Half a key or half a name would no longer be known as one.
    let words = cut.map_or(words, |at| &words[..words[..at].rfind(char::is_whitespace).unwrap_or(0)]);
    let words = clean(words).replace(['\r', '\n'], " ");
    match words.char_indices().nth(LONGEST_LINE) {
        Some((at, _)) => format!("{}…", &words[..at]),
        None => words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_keeps_the_last_runs_and_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("deep").join("log.txt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "of the run before\n").unwrap();
        note!("early", "nobody hears this");
        begin(file.clone(), "gravify 1.2.3");
        note!("player", "jump to {} ms\nin spotify:track:7xLfmCx9jcZNgzlIK7NupN", 22_000);
        let text = text("");
        let lines: Vec<_> = text.lines().collect();
        assert_eq!((lines.len(), lines[0]), (3, "of the run before"), "{text}");
        assert!(lines[1].ends_with("start    ---------- gravify 1.2.3"), "{text}");
        assert!(lines[2].contains(" player   jump to 22000 ms in spotify:track:#") && !text.contains("7xLf"), "{text}");

        for i in 0..20_000 {
            note!("many", "line {i} {}", "word ".repeat(12));
            if i % 1000 == 0 {
                flush();
            }
        }
        flush();
        let length = |f: &Path| std::fs::metadata(f).unwrap().len();
        assert!(length(&file) <= MOST + 200_000 && length(&before(&file)) <= MOST + 200_000);
        let text = super::text("\nbelow\n");
        assert!(text.len() <= HANDED_OUT && text.contains("line 19999 "), "{}", text.len());
        let text = text.strip_suffix("\nbelow\n").unwrap();
        assert!(text.lines().all(|l| l.starts_with("20")), "only whole lines");
    }

    /// What the thread of the log writes when `say` has said everything.
    fn kept(file: &Path, say: impl FnOnce(&dyn Fn(String))) {
        let (to, from) = sync_channel(100_000);
        say(&|words| to.send(Message::Line(SystemTime::now(), "test", words)).unwrap());
        let (flush, _done) = sync_channel(1);
        to.send(Message::Flush(flush)).unwrap();
        drop(to);
        keep(file, &from);
    }

    #[test]
    fn a_line_that_comes_again_and_again_is_written_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.txt");
        kept(&file, |say| {
            (0..5000).for_each(|_| say("the device is gone".into()));
            say("it is back".into());
            (0..3).for_each(|_| say("it plays".into()));
        });
        let text = std::fs::read_to_string(&file).unwrap();
        let said: Vec<_> = text.lines().map(|l| &l[24..]).collect();
        let want = [
            "test     the device is gone",
            "log      the same 4999 times more",
            "test     it is back",
            "test     it plays",
            "log      the same 2 times more",
        ];
        assert_eq!(said, want);
    }

    #[test]
    fn the_file_stays_small_when_the_older_one_cannot_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.txt");
        std::fs::create_dir_all(before(&file).join("held")).unwrap();
        kept(&file, |say| (0..40_000).for_each(|i| say(format!("line {i} {}", "word ".repeat(12)))));
        let length = std::fs::metadata(&file).unwrap().len();
        assert!(length <= MOST + 300_000, "{length}");
    }

    #[test]
    fn a_long_line_is_cut_between_letters() {
        let line = one_line(&"ş ".repeat(5000));
        assert_eq!(line.chars().count(), LONGEST_LINE + 1);
        assert!(line.ends_with('…'));
        // What is taken out in front of it brings the place of the cut into the line.
        let songs = "spotify:track:7xLfmCx9jcZNgzlIK7NupN".repeat(43);
        for blanks in 0..60 {
            let line = one_line(&format!("{songs} {}BQDf3-k2_9aZxYwVuTsRqPoNmLk", " ".repeat(blanks)));
            assert!(!line.contains("BQ"), "{line}");
        }
    }
}
