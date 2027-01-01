//! The notes about crashes, for the log and for the one who sends it.

use gravify_ui::rust_glass::crash::{notes, wordless};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const HANDED_OUT: usize = 3;

/// The newest notes as they stand below the log. Empty when nothing ever crashed.
pub fn for_the_log(file: &Path) -> String {
    let text = read(file);
    let notes = notes(&text);
    let last = &notes[notes.len().saturating_sub(HANDED_OUT)..];
    let Some(count) = Some(last.len()).filter(|n| *n > 0) else { return String::new() };
    let notes: Vec<_> = last.iter().map(|note| clean(note)).collect();
    format!("\n---------- the last {count} of crash.txt, the newest at the end\n{}\n", notes.join("\n\n"))
}

/// Says in the log what was noted since the last start.
pub fn tell(file: &Path) {
    if let Some(line) = news(file) {
        gravify_log::write_clean("crash", &line);
    }
}

/// What came to `file` since the last call. How much of it was known then stands beside it.
fn news(file: &Path) -> Option<String> {
    let seen = file.with_file_name("crash-seen.txt");
    let all = std::fs::read(file).ok()?;
    let known = std::fs::read_to_string(&seen).ok().and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(0);
    if known == all.len() {
        return None;
    }
    let _ = std::fs::write(&seen, all.len().to_string());
    // A full file starts again.
    let text = String::from_utf8_lossy(all.get(known..).unwrap_or(&all)).into_owned();
    let notes = notes(&text);
    let last = clean(notes.last()?);
    // The words of the first two lines say what and where, the rest is for the whole note.
    let last: Vec<_> = last.lines().take(2).collect();
    Some(format!("notes in crash.txt since the last start: {}, the newest: {}", notes.len(), last.join(": ")))
}

fn read(file: &Path) -> String {
    std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// A note may be from an older version that took out less. Where it happened stays as it is: the log would take a long
/// path inside our code for a key.
fn clean(note: &str) -> String {
    let mut lines = note.lines();
    let mut out = lines.next().map(head).unwrap_or_default();
    let rest: Vec<_> = lines.collect();
    if let Some((place, words)) = rest.first().filter(|l| l.starts_with("panic at ")).and_then(|l| l.split_once(": ")) {
        // Words of several lines belong together.
        let words = std::iter::once(words).chain(rest[1..].iter().copied()).collect::<Vec<_>>().join(" ");
        return format!("{out}\n{place}: {}", gravify_log::clean(&wordless(&words)));
    }
    for line in rest {
        out.push('\n');
        let place = line.trim_start().rsplit(' ').next().unwrap_or_default();
        // The name of a module says whose code it was.
        let known = line.starts_with("fault 0x") || line.trim_start() == place;
        let fault = known && place.contains("+0x") && !place.contains(['/', '\\', '@']);
        out.push_str(&if fault { line.to_owned() } else { gravify_log::clean(&wordless(line)) });
    }
    out
}

/// "gravify 0.9.1, 1767225600, thread main", with a time that can be found in the log.
fn head(line: &str) -> String {
    let mut parts: Vec<_> = line.split(", ").map(str::to_owned).collect();
    if let Some(at) = parts.get_mut(1) {
        if let Some(time) = at.parse().ok().and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s))) {
            *at = gravify_log::stamp(time);
        }
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANIC: &str =
        "gravify 0.9.1, 1767225600, thread main\npanic at gravify-ui/src/widgets/some_long_name_2.rs:12: \
        byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2) of `état\n\nd'âme, 5`\n\n";
    const FAULT: &str = "gravify 0.9.1, 1767225605, thread ?\nfault 0xc0000005 at nvwgf2umx.dll+0x12ab\n  \
        GameOverlayRenderer64.dll+0x1\n  ntdll.dll+0x2\n\n";

    #[test]
    fn the_last_three_notes_stand_below_the_log_and_name_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("crash.txt");
        assert_eq!(for_the_log(&file), "");
        let named = "gravify 0.9.1, 1767225700, thread worker\npanic at a.rs:1: no C:\\Users\\Ada Love\\Song.mp3 \
            of spotify:track:7xLfmCx9jcZNgzlIK7NupN\n\n";
        std::fs::write(&file, ["old 1, 1, thread x\npanic at b.rs:2: gone\n\n", PANIC, FAULT, named].concat()).unwrap();
        let text = for_the_log(&file);
        assert!(text.contains("the last 3 of crash.txt") && !text.contains("old 1"), "{text}");
        assert!(text.contains("gravify 0.9.1, 2026-01-01 00:00:00.000, thread main"), "{text}");
        assert!(text.contains("panic at gravify-ui/src/widgets/some_long_name_2.rs:12: byte index 1"), "{text}");
        assert!(
            text.contains("fault 0xc0000005 at nvwgf2umx.dll+0x12ab\n  GameOverlayRenderer64.dll+0x1\n  ntdll.dll+0x2"),
            "{text}"
        );
        for gone in ["état", "âme", "Ada", "Song", "7xLf"] {
            assert!(!text.contains(gone), "{text}");
        }
    }

    #[test]
    fn a_new_note_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("crash.txt");
        assert_eq!(news(&file), None);
        std::fs::write(&file, PANIC).unwrap();
        let line = news(&file).unwrap();
        assert!(
            line.contains("start: 1,") && line.contains("some_long_name_2.rs:12") && !line.contains("état"),
            "{line}"
        );
        assert_eq!(news(&file), None);
        std::fs::write(&file, [PANIC, FAULT, FAULT].concat()).unwrap();
        let line = news(&file).unwrap();
        assert!(line.contains("start: 2,") && line.ends_with("fault 0xc0000005 at nvwgf2umx.dll+0x12ab"), "{line}");
        // The file was full and began again.
        std::fs::write(&file, FAULT).unwrap();
        assert!(news(&file).unwrap().contains("start: 1,"));
        assert_eq!(news(&file), None);
    }
}
