//! Finds texts that people can see and that have no Turkish entry. It reads the sources, so nobody has to remember it.
//! What the other languages lack is only listed: such a text is English until somebody translates it.

use super::{manners, table, turkish, Language};
use std::collections::BTreeSet;
use std::path::Path;

/// The parts of the program that speak to people.
const SOURCES: [&str; 9] = [
    "gravify-ui/src",
    "gravify-state/src",
    "gravify-addons/src/manager.rs",
    "gravify-app/src/main.rs",
    "gravify-app/src/windows/mod.rs",
    "gravify-app/src/platform/common.rs",
    "gravify-model/src/mixing.rs",
    "gravify-model/src/music.rs",
    "gravify-runtime/src/translation",
];

/// The tables themselves, shapes, word lists, and what only a file or a test sees.
const SKIPPED: [&str; 8] =
    ["words.rs", "words", "language.rs", "icons.rs", "grave.rs", "tests.rs", "builtin.rs", "theme"];

/// Names, and words that only the program sees.
const NOT_SHOWN: &[&str] = &[
    // Names of people, programs, files and languages
    "gravify",
    "Spotify",
    "Facebook",
    "Instagram",
    "Wikipedia",
    "Patreon",
    "Linux",
    "English",
    "Deutsch",
    "Italiano",
    "Nederlands",
    "Türkçe",
    "Español",
    "Français",
    "Português",
    "Русский",
    "gravify {}",
    "Windows (64-bit)",
    "Windows (ARM64)",
    "Windows (32-bit)",
    "macOS (Apple silicon)",
    "macOS (Intel)",
    "Grave",
    "My extension",
    // Fonts
    "Spotify Mix UI",
    "Spotify Mix UI Title",
    "Spotify Mix UI Cyrillic",
    "Spotify Mix UI Title Cyrillic",
    "Spotify Mix Mono",
    "Gravify Figtree",
    "Gravify Figtree Title",
    // Keys and units
    "Cmd",
    "{} ({px}px)",
    "{label} +{km}km",
    " • {n} BPM",
    "+12dB",
    // Only for a log, a test or a server
    "Lab{:08x}",
    "the window is kept aside",
    "The file is too large for an icon",
    "The preview could not be written",
    "DeepL-Auth-Key {}",
    // Parts of the interface
    "show events",
    "clear genres",
    "pinned title",
    "share concerts",
    "saved play",
    "browse all",
    "offer button",
    "more events",
    "find more",
    "close find",
    "recommended artist",
    "all results",
    "more lyrics",
    "card play",
    "top bar play",
    "watch feed song",
    "watch feed artist",
    "Ctrl+Alt+Shift+{}",
];

/// What the texts in quotes of a source say, each with the code before it. Comments and tests are left out.
fn quoted(source: &str) -> Vec<(&str, String)> {
    let source = source.split("#[cfg(test)]\nmod tests {").next().unwrap();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = source[at..].chars().next() {
        let rest = &source[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("#[test]") {
            at += rest.find("\n}").unwrap_or(rest.len());
        } else if rest.starts_with("r\"")
            || rest.starts_with("r#") && rest.trim_start_matches(['r', '#']).starts_with('"')
        {
            let start = rest.find('"').unwrap();
            let end = format!("\"{}", "#".repeat(start - 1));
            let long = rest[start + 1..].find(&end).unwrap();
            out.push((&source[..at], rest[start + 1..start + 1 + long].to_owned()));
            at += start + 1 + long + end.len();
        } else if c == '"' {
            let mut text = String::new();
            let mut chars = rest[1..].char_indices();
            let end = loop {
                match chars.next().expect("a text that ends") {
                    (n, '"') => break n,
                    (_, '\\') => match chars.next().unwrap().1 {
                        'n' => text.push('\n'),
                        't' => text.push('\t'),
                        '\n' => {
                            let spaces = chars.as_str().len() - chars.as_str().trim_start().len();
                            (0..spaces).for_each(|_| _ = chars.next());
                        }
                        'u' => {
                            let code: String = chars.by_ref().skip(1).map(|c| c.1).take_while(|c| *c != '}').collect();
                            text.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
                        }
                        other => text.push(other),
                    },
                    (_, c) => text.push(c),
                }
            };
            out.push((&source[..at], text));
            at += end + 2;
        } else if c == '\'' {
            // A letter in quotes, or the name of a lifetime.
            let letter = if rest[1..].starts_with('\\') { rest[2..].find('\'').map(|n| n + 3) } else { None };
            let plain = rest[1..].chars().next().filter(|c| rest[1 + c.len_utf8()..].starts_with('\''));
            at += letter.or(plain.map(|c| c.len_utf8() + 2)).unwrap_or(1);
        } else {
            at += c.len_utf8();
        }
    }
    out
}

/// Several words, one with a capital letter, or a key with a name.
fn reads_like_a_text(text: &str) -> bool {
    let mut words = String::new();
    let mut inside = false;
    for c in text.chars() {
        inside = (inside || c == '{') && c != '}';
        words.push(if inside || c == '}' { ' ' } else { c });
    }
    let word = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
    let one = words.trim().trim_end_matches(['.', '…', '!', '?', ':']);
    let name = one.chars().next().is_some_and(char::is_uppercase)
        && one.len() > 2
        && one.chars().skip(1).all(|c| c.is_lowercase() || c == '’' || c == '\'');
    let code = ["<", "--", "#", "http", "spotify:", "[", "*."].iter().any(|s| text.trim_start().starts_with(s));
    let key = one.rsplit_once('+').is_some_and(|(before, key)| before.is_ascii() && word(key));
    !code && (name || key || text.contains(' ') && words.split_whitespace().any(word))
}

/// Whether the code before a text only names a part, or speaks to whoever wrote the program.
fn names_a_part(before: &str) -> bool {
    let call = &before[before.rfind([';', '{', '}']).map_or(0, |n| n + 1)..];
    let near = call.char_indices().rev().nth(100).map_or(call, |(n, _)| &call[n..]);
    let calls = [
        "mark(",
        "mark_label(",
        "mark_sized(",
        "make_id(",
        ".with(",
        "Id::new(",
        "expect(",
        "panic!(",
        "fade(",
        "id(",
        "in_rect(",
        "child(",
        "assert!(",
        "eprintln!(",
        "note!(",
        "trouble!(",
        "include_str!(",
        "unreachable!(",
        "HSTRING::from(",
    ];
    let last = near.rfind("t(\"").into_iter().chain(calls.iter().filter_map(|c| near.rfind(c))).max();
    last.is_some_and(|n| calls.iter().any(|c| near[n..].starts_with(c))) && !before.ends_with(" t(")
}

fn read(path: &Path, look: &mut impl FnMut(&Path, &str)) {
    let name = path.file_name().unwrap().to_string_lossy();
    if SKIPPED.contains(&&*name) || name.ends_with("_tests.rs") || path.ends_with("gravify-state/src/translation.rs") {
        return;
    }
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            read(&entry.unwrap().path(), look);
        }
    } else {
        look(path, &std::fs::read_to_string(path).unwrap().replace('\r', ""));
    }
}

/// Every text in the sources, with its place and the code before it.
fn texts(mut look: impl FnMut(String, &str, String)) {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for source in SOURCES {
        read(&crates.join(source), &mut |path, text| {
            for (before, words) in quoted(text) {
                let place = format!("{}:{}", path.strip_prefix(crates).unwrap().display(), before.lines().count());
                look(place, before, words);
            }
        });
    }
}

#[test]
fn every_text_that_people_see_has_a_turkish_one() {
    let (mut missing, mut seen) = (Vec::new(), 0);
    let turkish = table(Language::Turkish).unwrap();
    texts(|place, before, words| {
        if reads_like_a_text(&words) && !NOT_SHOWN.contains(&&*words) {
            seen += 1;
            if !turkish.contains_key(words.as_str()) && !names_a_part(before) {
                missing.push(format!("{place}: {words:?}"));
            }
        }
    });
    assert!(seen > 900, "only {seen} texts were found");
    assert!(missing.is_empty(), "{} without a Turkish text: {missing:#?}", missing.len());
}

/// The texts for several of something. Only `count` and `count_short` know which of the forms belongs to a number, so
/// such a text goes nowhere else.
fn for_several() -> BTreeSet<String> {
    let (mut several, mut others) = (BTreeSet::new(), Vec::new());
    let mut look = |place: String, before: &str, words: String| {
        let before = before.trim_end();
        // The second text of `count("{0} song", "{0} songs", n)`.
        let first = before.strip_suffix("\",").and_then(|b| b.rsplit_once('"'));
        let second = first.is_some_and(|(b, one)| b.trim_end().ends_with("count(") && one != words);
        if before.ends_with("count_short(") || second {
            several.insert(words);
        } else if !before.ends_with("count(") && first.is_none_or(|(b, _)| !b.trim_end().ends_with("count(")) {
            others.push((place, words));
        }
    };
    texts(&mut look);
    quoted(include_str!("../words.rs")).into_iter().for_each(|(before, words)| look("words.rs".into(), before, words));
    let wrong: Vec<_> = others.iter().filter(|(_, words)| several.contains(words)).collect();
    assert!(wrong.is_empty(), "these need `count`: {wrong:#?}");
    // `told` finds the number in what the history says.
    let history = turkish::WORDS.iter().map(|w| w.0).filter(|text| {
        text.starts_with("in {0} ")
            || text.starts_with("{0} ") && (text.ends_with("s played") || text.ends_with("s added"))
    });
    several.extend(history.map(str::to_owned));
    several
}

/// The lines of a file of translations.
fn rows(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// What is wrong with a file of translations.
fn faults(language: Language, text: &str, several: &BTreeSet<String>) -> Vec<String> {
    let (mut faults, mut seen) = (Vec::new(), BTreeSet::new());
    for row in rows(text) {
        let Some((english, translation)) = row.split_once('\t').filter(|(_, t)| !t.contains('\t') && !t.is_empty())
        else {
            faults.push(format!("{row:?} is not a text, a tab and a translation"));
            continue;
        };
        if !seen.insert(english) {
            faults.push(format!("{english:?} is there twice"));
        }
        let forms: Vec<_> = translation.split('|').collect();
        // One that says it without a form for a number is right too: "Songs played: 3".
        let most = if several.contains(english) { manners::of(language).forms } else { 1 };
        if forms.len() != 1 && forms.len() != most {
            faults.push(format!("{english:?} has {} forms instead of {most}", forms.len()));
        }
        let same = |part: &str| forms.iter().all(|form| form.matches(part).count() == english.matches(part).count());
        if !["{0}", "{1}", "{2}", "\u{2}", "\\n"].into_iter().all(same) {
            faults.push(format!("{english:?} has other gaps, bold parts or lines than {translation:?}"));
        }
        let space = |t: &str| (t.starts_with(' '), t.ends_with(' '));
        if forms.iter().any(|form| space(form) != space(english)) {
            faults.push(format!("{english:?} begins or ends with a space, or {translation:?} does"));
        }
    }
    faults
}

#[test]
fn every_language_has_the_gaps_the_bold_parts_and_the_forms_of_the_english_texts() {
    let several = for_several();
    assert!(several.len() > 25 && several.contains("{0} songs") && !several.contains("{0} song"), "{several:?}");
    let turkish = table(Language::Turkish).unwrap();
    assert_eq!(turkish.len(), turkish::WORDS.len(), "a text is there twice");
    let as_file: Vec<_> = turkish::WORDS.iter().map(|(e, t)| format!("{e}\t{t}").replace('\n', "\\n")).collect();
    assert_eq!(faults(Language::Turkish, &as_file.join("\n"), &several), [""; 0]);

    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/words");
    let (mut wrong, mut files) = (Vec::new(), 0);
    for language in Language::ALL.iter().filter(|l| !matches!(l, Language::English | Language::Turkish)) {
        let file = std::fs::read_to_string(folder.join(format!("{}.tsv", language.code()))).unwrap_or_default();
        files += usize::from(!file.is_empty());
        wrong.extend(
            faults(*language, &file, &several).into_iter().map(|fault| format!("{}.tsv: {fault}", language.code())),
        );
        // What the program unpacks is what the file says.
        let table = table(*language).unwrap();
        for (english, translation) in rows(&file).filter_map(|row| row.split_once('\t')) {
            let (english, translation) = (english.replace("\\n", "\n"), translation.replace("\\n", "\n"));
            if !turkish.contains_key(&*english) {
                println!("{}.tsv has {english:?}, which gravify no longer says", language.code());
                continue;
            }
            assert_eq!(table.get(&*english), Some(&&*translation), "{}", language.code());
        }
        let missing: Vec<_> =
            turkish::WORDS.iter().map(|w| w.0).filter(|english| !table.contains_key(english)).collect();
        if !missing.is_empty() {
            println!("{}.tsv lacks {} texts, they are English: {missing:?}", language.code(), missing.len());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let all = std::fs::read_dir(folder)
        .unwrap()
        .filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|e| e == "tsv"));
    assert_eq!(all.count(), files, "a file has a name that is not the code of a language");
}

/// They come from the state, where no text is marked as one.
#[test]
fn the_buttons_of_the_player_bar_have_a_name_in_every_language() {
    for language in Language::ALL.iter().filter(|l| **l != Language::English) {
        let own = table(*language).unwrap();
        let missing: Vec<_> =
            gravify_state::BarButton::ALL.iter().map(|b| b.name()).filter(|name| !own.contains_key(name)).collect();
        assert!(missing.is_empty(), "{} has no {missing:?}", language.code());
    }
}

/// The menu beside the clock of a Mac is not drawn by gravify, so no picture of the lab shows that a line is English.
#[test]
fn the_menu_of_a_mac_speaks_every_language() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../gravify-app/src/platform/macos/tray.rs");
    let source = std::fs::read_to_string(file).unwrap();
    let texts: Vec<_> = source.split("add_item(\"").skip(1).map(|rest| rest.split('"').next().unwrap()).collect();
    assert!(texts.contains(&"Quit gravify"));
    for language in Language::ALL.iter().filter(|l| **l != Language::English) {
        for text in &texts {
            let own = table(*language).and_then(|t| t.get(text));
            assert!(own.is_some_and(|own| own != text), "{} has no {text:?}", language.code());
        }
    }
}

#[test]
fn a_broken_file_of_translations_is_noticed() {
    let several = BTreeSet::from(["{0} songs".to_owned()]);
    let found = |text| faults(Language::Russian, text, &several).len();
    assert_eq!(found("# Words\n\nClose\tЗакрыть\n{0} songs\t{0} трек|{0} трека|{0} треков\n"), 0);
    assert_eq!(found("{0} songs\tТреков: {0}"), 0);
    for text in [
        "Close",
        "Close\t",
        "Close\tЗакрыть\tx",
        "Close\tЗакрыть\nClose\tЗакрыть",
        "{0} songs\t{0} трек|{0} треков",
        "{0} songs\t{0} трек|{0} трека|треков",
        "Close\tЗакрыть|Закрой",
        "Close\tЗакрыть ",
    ] {
        assert_eq!(found(text), 1, "{text}");
    }
}

#[test]
fn texts_are_found_and_names_are_not() {
    let source = "fn a<'a>() { v.mark(ui, \"some part\", r); x(t(\"Two \\\"words\\\"\")); // \"not this\"\n '\"'; r#\"a \"b\" c\"# }";
    let found: Vec<_> = quoted(source).into_iter().filter(|(b, _)| !names_a_part(b)).map(|(_, t)| t).collect();
    assert_eq!(found, ["Two \"words\"", "a \"b\" c"]);
    let texts = ["Delete", "Copy line", "{n} bars", "Loading…", "icon", "M1 2H3", "{0}", "queue-list", "X"];
    let seen: Vec<_> = texts.into_iter().filter(|t| reads_like_a_text(t)).collect();
    assert_eq!(seen, ["Delete", "Copy line", "{n} bars", "Loading…"]);
}
