//! A note on this computer about a program that ended by itself: which version, where in which module. It says nothing
//! about the person or what they did, and it goes nowhere.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Watch {
    file: PathBuf,
    about: String,
}

static WATCH: OnceLock<Watch> = OnceLock::new();

/// The file starts again when it is larger.
const MOST: u64 = 64 << 10;

/// Writes panics, and on Windows also faults outside of Rust, to `file`. `about` names the program and its version.
/// Only the first call counts.
pub fn watch(file: PathBuf, about: &str) {
    if WATCH.set(Watch { file, about: about.into() }).is_err() {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map_or(String::new(), |l| format!("{}:{}", short(l.file()), l.line()));
        let words = info.payload();
        let words =
            words.downcast_ref::<&str>().copied().or_else(|| words.downcast_ref::<String>().map(|s| s.as_str()));
        let words: String = wordless(&nameless(words.unwrap_or(""), home().as_deref())).chars().take(300).collect();
        note(&format!("panic at {place}: {words}"));
        before(info);
    }));
    #[cfg(windows)]
    windows::watch();
}

/// The path inside its crate: the folders before it name the user who built it.
fn short(path: &str) -> &str {
    let from = path.rfind("src").and_then(|at| path[..at].trim_end_matches(['/', '\\']).rfind(['/', '\\']));
    from.map_or(path, |at| &path[at + 1..])
}

fn home() -> Option<String> {
    std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).ok().filter(|home| home.len() > 3)
}

/// The words of a panic can name a file, and the folders before it name the user. Debug output doubles each backslash.
fn nameless(words: &str, home: Option<&str>) -> String {
    let Some(home) = home else { return words.into() };
    let words = words.replace(&home.replace('\\', r"\\"), "~");
    words.replace(home, "~")
}

/// Takes out of the words of a panic what it was about: a text in quotes can be the name of a song or of somebody, and
/// some versions of Rust quote one that was cut in the wrong place. What went wrong stays. The words become one line.
pub fn wordless(words: &str) -> String {
    let words = words.replace(['\r', '\n'], " ");
    // These quote the text at their end, with everything that is in it.
    let quoted = [" is out of bounds of `", ") of `", " when slicing `"].iter();
    let words = quoted.filter_map(|w| Some(words.find(w)? + w.len())).min().map_or(&*words, |end| &words[..end]);
    let (mut out, mut inside, mut letters) = (String::with_capacity(words.len()), false, words.chars());
    while let Some(c) = letters.next() {
        match c {
            '\\' if inside => drop(letters.next()),
            '"' => {
                out.push_str(if inside { "\"" } else { "\"…" });
                inside = !inside;
            }
            _ if inside => {}
            _ => out.push(c),
        }
    }
    out
}

/// The notes in `text`, which comes from the file, the newest last. The words of one can have empty lines in them, so
/// only a line like "gravify 0.9.1, 1767225600, thread main" begins another.
pub fn notes(text: &str) -> Vec<&str> {
    let begins = |line: &str| {
        let mut parts = line.splitn(3, ", ").skip(1);
        parts.next().is_some_and(|at| at.parse::<u64>().is_ok())
            && parts.next().is_some_and(|t| t.starts_with("thread "))
    };
    let (mut starts, mut at) = (Vec::new(), 0);
    for line in text.split_inclusive('\n') {
        if begins(line) {
            starts.push(at);
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    starts.iter().zip(ends).map(|(from, to)| text[*from..to].trim()).collect()
}

fn note(what: &str) {
    let Some(watch) = WATCH.get() else { return };
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let thread = std::thread::current().name().unwrap_or("?").to_owned();
    let text = format!("{}, {seconds}, thread {thread}\n{what}\n\n", watch.about);
    let _ = append(&watch.file, &text);
}

fn append(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let full = std::fs::metadata(file).is_ok_and(|m| m.len() > MOST);
    let mut out = std::fs::OpenOptions::new().create(true).write(true).append(!full).truncate(full).open(file)?;
    out.write_all(text.as_bytes())
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::fmt::Write;

    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *const Record,
        address: *const c_void,
    }

    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *const c_void,
    }

    type Filter = unsafe extern "system" fn(*const Pointers) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetUnhandledExceptionFilter(filter: Filter) -> *const c_void;
        fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut isize) -> i32;
        fn GetModuleFileNameW(module: isize, name: *mut u16, size: u32) -> u32;
        fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *const c_void, hash: *mut u32) -> u16;
    }

    pub fn watch() {
        // SAFETY: the filter has the asked form and lives as long as the program.
        unsafe { SetUnhandledExceptionFilter(fault) };
    }

    /// The module that `address` is in, by its file name, and how far in.
    fn place(address: *const c_void) -> String {
        const FROM_ADDRESS: u32 = 4;
        const UNCHANGED_REFCOUNT: u32 = 2;
        let (mut module, mut name) = (0isize, [0u16; 512]);
        // SAFETY: `address` is only compared with the modules, and both buffers belong to this function.
        let found = unsafe { GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, address, &mut module) } != 0;
        if !found {
            return format!("{address:p}");
        }
        // SAFETY: as above, and `module` was just found.
        let length = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
        let name = String::from_utf16_lossy(&name[..length.min(name.len())]);
        let name = name.rsplit(['\\', '/']).next().unwrap_or("?");
        format!("{name}+{:#x}", (address as isize).wrapping_sub(module))
    }

    unsafe extern "system" fn fault(pointers: *const Pointers) -> i32 {
        // SAFETY: Windows passes both structures, and they live until this function returns.
        let (code, address) = unsafe {
            let record = &*(*pointers).record;
            (record.code, record.address)
        };
        let mut text = format!("fault {code:#010x} at {}", place(address));
        let mut frames = [std::ptr::null(); 48];
        // SAFETY: the buffer has room for as many frames as are asked for.
        let count = unsafe { RtlCaptureStackBackTrace(1, 48, frames.as_mut_ptr(), std::ptr::null_mut()) };
        for frame in &frames[..count as usize] {
            let _ = write!(text, "\n  {}", place(*frame));
        }
        super::note(&text);
        eprintln!("{text}");
        // Windows goes on as it would have without this.
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_say_nothing_about_the_one_who_built_it() {
        assert_eq!(short(r"C:\Users\somebody\work\crates\gravify-ui\src\view.rs"), r"gravify-ui\src\view.rs");
        assert_eq!(
            short("/home/somebody/.cargo/registry/src/index-1/png-0.17/src/decoder.rs"),
            "png-0.17/src/decoder.rs"
        );
        assert_eq!(short("src/main.rs"), "src/main.rs");
        assert_eq!(short("main.rs"), "main.rs");
    }

    #[test]
    fn the_words_of_a_panic_do_not_name_the_user() {
        let home = Some(r"C:\Users\somebody");
        assert_eq!(nameless(r"no C:\Users\somebody\a.txt", home), r"no ~\a.txt");
        let quoted = format!("{:?}", r"C:\Users\somebody\a.txt");
        assert_eq!(nameless(&quoted, home), r#""~\\a.txt""#);
        assert_eq!(nameless("no /home/somebody/a", Some("/home/somebody")), "no ~/a");
        assert_eq!(nameless("as it was", None), "as it was");
    }

    #[test]
    fn a_panic_about_a_text_does_not_quote_it() {
        let song = "Éßt \"Zürich\" `Ünal`";
        #[allow(clippy::reversed_empty_ranges)]
        let cuts: [fn(&str) -> &str; 6] =
            [|s| &s[1..], |s| &s[..1], |s| &s[99..], |s| &s[..99], |s| &s[1..99], |s| &s[7..6]];
        for cut in cuts {
            let end = std::panic::catch_unwind(|| cut(song).len()).unwrap_err();
            let words = wordless(end.downcast_ref::<String>().unwrap());
            // One letter at most is named, and that tells nothing.
            assert!(!words.contains("rich") && !words.contains("nal`"), "{words}");
        }
        // As Rust said it before.
        for (said, left) in [
            (
                format!("byte index 1 is not a char boundary; it is inside 'É' (bytes 0..2) of `{song}`"),
                "(bytes 0..2) of `",
            ),
            (format!("byte index 99 is out of bounds of `{song}`[...]"), "99 is out of bounds of `"),
            (format!("begin <= end (7 <= 6) when slicing `{song}`"), "(7 <= 6) when slicing `"),
        ] {
            assert!(wordless(&said).ends_with(left), "{}", wordless(&said));
        }

        assert_eq!(wordless("no entry for \"a \\\"b\\\" c\" here\n\nor there"), "no entry for \"…\" here  or there");
        assert_eq!(wordless("cut in \"the mid"), "cut in \"…");
        let plain = "called `Option::unwrap()` on a `None` value";
        assert_eq!(wordless(plain), plain);
    }

    #[test]
    fn the_notes_of_a_file_are_told_apart() {
        let (one, two) = ("a 1, 5, thread x\nfault\n  b", "a 1, 6, thread x\npanic at c: of `one\n\ntwo, three`");
        assert_eq!(notes(&format!("{one}\n\n{two}\n\n")), [one, two]);
        assert!(notes("half of one that was cut\n").is_empty());
        assert!(notes("").is_empty());
    }

    #[test]
    fn a_full_file_starts_again() {
        let file = std::env::temp_dir().join(format!("glass-note-{}.txt", std::process::id()));
        std::fs::write(&file, vec![b'x'; MOST as usize + 1]).unwrap();
        append(&file, "one\n").unwrap();
        append(&file, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\ntwo\n");
        std::fs::remove_file(&file).unwrap();
    }

    /// Runs in a program of its own: it ends there.
    #[test]
    fn a_crash_leaves_a_note() {
        const FILE: &str = "GLASS_CRASH_NOTE";
        if let Some(file) = std::env::var_os(FILE) {
            #[cfg(windows)]
            {
                #[link(name = "kernel32")]
                unsafe extern "system" {
                    fn SetErrorMode(mode: u32) -> u32;
                }
                // SAFETY: no window of Windows about the fault that follows.
                unsafe { SetErrorMode(0x0002 | 0x0001) };
            }
            watch(file.into(), "Test 1.2.3");
            let _ = std::thread::spawn(|| panic!("said so in {}", home().unwrap_or_default())).join();
            #[cfg(windows)]
            // SAFETY: it is not. That is what this program is for.
            unsafe {
                std::ptr::null_mut::<u8>().wrapping_add(8).write_volatile(1);
            }
            return;
        }
        let file = std::env::temp_dir().join(format!("glass-crash-{}.txt", std::process::id()));
        let program = std::env::current_exe().unwrap();
        let name = "crash::tests::a_crash_leaves_a_note";
        let end = std::process::Command::new(program).args([name, "--exact"]).env(FILE, &file).output().unwrap();
        let note = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(note.starts_with("Test 1.2.3, "), "{note}");
        assert!(note.contains("panic at ") && note.contains("crash.rs:") && note.contains(": said so in ~"), "{note}");
        if cfg!(windows) {
            assert!(!end.status.success());
            assert!(note.contains("fault 0xc0000005 at ") && note.contains(".exe+0x"), "{note}");
        }
        for name in ["USERNAME", "USER"].iter().filter_map(|n| std::env::var(n).ok()).filter(|n| n.len() > 2) {
            assert!(!note.contains(&name), "{note}");
        }
    }
}
