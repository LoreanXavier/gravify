//! Every page, panel, menu and window in Turkish: nothing on it may be an English text that has a Turkish one. In the
//! other languages with long words or letters of their own, nothing of ours may be cut or lie on something else.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::builtin::{Background, Change as BuiltInChange, StageSet};
use gravify_state::settings::{Language, Renewal};
use gravify_state::{Action, Change, Dialog, RightPanel, Setting};
use gravify_ui::words;
use rust_glass::paint::{Mark, Painted};
use std::collections::BTreeSet;

/// Words that the invented server says, where the real one answers in the language of the account. Then a theme that is
/// called so, and a sentence of the license, which stays as it was written.
const NOT_OURS: &[&str] = &[
    "Music",
    "Podcasts",
    "Audiobooks",
    "Recently played",
    "Acoustic",
    "Electronic",
    "Instrumental",
    "Jazz",
    "Pop",
    "Rock",
    "Text",
    "gravify is not affiliated with or endorsed by Spotify.",
];

/// Filters in rows that scroll sideways. The last one that is seen leaves the row.
const IN_STRIPS: &[&str] = &[
    "Albums",
    "Artists",
    "Authors",
    "Audiobooks",
    "Artist",
    "Profiles",
    "Genres & Moods",
    "Podcasts & Shows",
    "Instrumental",
    "Albümler",
    "Podcast'ler ve Programlar",
    "Yazarlar",
    "Çalma listeleri",
];

fn lab(language: Language, page: &str, right: Option<RightPanel>, (width, height): (u32, u32)) -> Lab {
    let setup = Setup { page: page.into(), right, width, height, ..Setup::default() };
    let mut lab = Lab::new(&setup).unwrap_or_else(|e| panic!("{page}: {e}"));
    lab.act(Action::Set(Setting::Language(language.code().into())));
    if page == "/listening-numbers" {
        lab.built_in("numbers", true).unwrap();
        lab.listened(20_000);
    }
    lab.wait(600);
    lab
}

/// The part of a mark that can be seen, without the empty lines above and below its letters.
fn seen(mark: &Mark) -> rust_glass::Rect {
    let mut r = mark.rect.intersect(mark.clip);
    let blank = mark.rect.height() * 0.2;
    r.min.y = r.min.y.max(mark.rect.min.y + blank);
    r.max.y = r.max.y.min(mark.rect.max.y - blank);
    r
}

/// Words of ours that lie on each other in the same layer. A name in the bar over a page may lie on what fades below it.
fn on_each_other(painted: &[Mark], place: &str, out: &mut BTreeSet<String>) {
    let marks: Vec<_> = painted
        .iter()
        .enumerate()
        .filter(|(_, m)| m.alpha > 0.3)
        .filter_map(|(i, m)| match &m.what {
            Painted::Text(text) if !text.trim().is_empty() => Some((i, m, text.trim())),
            _ => None,
        })
        .collect();
    for (n, &(i, a, first)) in marks.iter().enumerate() {
        for &(j, b, second) in &marks[n + 1..] {
            if a.layer != b.layer || !words::ours(first) || !words::ours(second) {
                continue;
            }
            let both = seen(a).intersect(seen(b));
            // A bar that comes in over the page covers its words.
            let covered = || {
                painted[i..j]
                    .iter()
                    .any(|m| matches!(m.what, Painted::Cover) && m.alpha > 0.9 && m.rect.intersect(both) == both)
            };
            if both.width() > 1. && both.height() > 1. && !covered() {
                out.insert(format!("{place}, on each other: {first} / {second}"));
            }
        }
    }
}

/// The English texts on screen in another language and the texts of ours that are cut, each with `place`.
fn english(lab: &Lab, place: &str, out: &mut BTreeSet<String>) {
    let language = lab.app().settings.language();
    words::speak(language);
    let in_strips: Vec<_> = IN_STRIPS.iter().flat_map(|text| [*text, words::known(text)]).collect();
    for mark in lab.painted() {
        let Painted::Text(text) = &mark.what else { continue };
        let text = text.trim();
        // "Start" is what German calls "Home", and an English text with another meaning.
        // "Tu" is a day in English and begins a sentence in Spanish.
        let ours = || language != Language::Turkish && (words::ours(text) || text == "Tu");
        if language != Language::English && words::known(text) != text && !NOT_OURS.contains(&text) && !ours() {
            out.insert(format!("{place}: {text}"));
        }
        let outside = mark.rect.max.x > mark.clip.max.x + 1. && mark.rect.min.x < mark.clip.max.x;
        if outside
            && !in_strips.contains(&text)
            && mark.alpha > 0.1
            && mark.rect.intersects(&mark.clip)
            && words::ours(text)
        {
            out.insert(format!("{place}, runs out: {text}"));
        }
        if mark.cut && mark.alpha > 0.1 && words::ours(text) {
            out.insert(format!("{place}, cut: {text}"));
        }
    }
    on_each_other(lab.painted(), place, out);
    words::speak(Language::English);
}

fn down(lab: &mut Lab, place: &str, out: &mut BTreeSet<String>) {
    english(lab, place, out);
    for _ in 0..12 {
        lab.step(&Step::Hover(Target::At(700., 500.))).unwrap();
        lab.step(&Step::Wheel(7.)).unwrap();
        lab.wait(250);
        english(lab, place, out);
    }
}

const PAGES: &[&str] = &[
    "/",
    "/home?facet=watch",
    "/home?facet=music",
    "/search",
    "/search/rain",
    "/search/rain/tracks",
    "/album/x",
    "/album/missing",
    "/playlist/own",
    "/playlist/public",
    "/collection/tracks",
    "/collection/your-episodes",
    "/artist/x",
    "/artist/x/discography/all",
    "/search/rain/artists",
    "/concerts",
    "/concert/x",
    "/show/demo",
    "/show/book",
    "/episode/demo",
    "/track/x",
    "/user/mira",
    "/user/other",
    "/genre/quiet",
    "/content-feed",
    "/recents",
    "/top/tracks",
    "/top/artists",
    "/collection/local-files",
    "/author/x",
    "/section/x",
    "/prerelease/x",
    "/preferences",
    "/themes",
    "/extensions",
    "/listening-numbers",
    "/lyrics",
    "/nonexistent-route",
];

#[test]
fn a_word_on_another_one_is_found() {
    let lab = Lab::new(&Setup { page: "/preferences".into(), ..Setup::default() }).unwrap();
    let mut marks = lab.painted().to_vec();
    let found = |marks: &[Mark]| {
        let mut out = BTreeSet::new();
        on_each_other(marks, "here", &mut out);
        out.into_iter().collect::<Vec<_>>()
    };
    assert!(found(&marks).is_empty());
    let words: Vec<_> = marks
        .iter()
        .enumerate()
        .filter_map(|(i, m)| match &m.what {
            Painted::Text(text) if m.alpha > 0.9 && m.rect.intersect(m.clip) == m.rect && words::ours(text.trim()) => {
                Some((i, m.layer, text.trim().to_owned()))
            }
            _ => None,
        })
        .collect();
    // Two neighbours in one layer.
    let [(first, _, below), (second, _, above)] = words.windows(2).find(|w| w[0].1 == w[1].1).unwrap() else {
        panic!()
    };
    let (first, second) = (*first, *second);
    // The second one moves up until the lower half of the first is under it.
    let up = marks[second].rect.min - marks[first].rect.min - rust_glass::vec2(0., marks[first].rect.height() / 2.);
    marks[second].rect = marks[second].rect.translate(-up);
    marks[second].clip = marks[first].clip;
    assert_eq!(found(&marks), [format!("here, on each other: {below} / {above}")]);
    // A bar that comes between them covers the first.
    let bar = Mark { what: Painted::Cover, rect: marks[first].rect.expand(40.), alpha: 1., ..marks[first].clone() };
    marks.insert(second, bar);
    assert!(found(&marks).is_empty());
}

fn pages(language: Language) {
    let mut out = BTreeSet::new();
    for page in PAGES {
        if gravify_state::Location::parse(page).is_none() {
            panic!("no such page: {page}");
        }
        down(&mut lab(language, page, None, (1440, 900)), page, &mut out);
    }
    assert!(out.is_empty(), "{out:#?}");
}

/// A button or a heading that ends in dots says too little. Titles and names of the service may.
fn small_window(language: Language, width: u32, height: u32) {
    let mut out = BTreeSet::new();
    for page in PAGES {
        let setup = Setup { page: (*page).into(), width, height, ..Setup::default() };
        let mut lab = Lab::new(&setup).unwrap();
        // Its wider gaps leave less room for a page than the original look.
        lab.theme("gravify/Night").unwrap();
        lab.act(Action::Set(Setting::Language(language.code().into())));
        lab.wait(600);
        down(&mut lab, page, &mut out);
    }
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn a_small_window_cuts_no_time_of_the_listening_numbers() {
    for language in ["tr", "en"] {
        let setup = Setup { page: "/listening-numbers".into(), width: 800, height: 600, ..Setup::default() };
        let mut lab = Lab::new(&setup).unwrap();
        lab.theme("gravify/Night").unwrap();
        lab.act(Action::Set(Setting::Language(language.into())));
        lab.wait(300);
        lab.listened(20_000);
        lab.wait(300);
        let outcome = lab.outcome();
        let tiles: Vec<_> = outcome.elements.iter().filter(|e| e.name.starts_with("numbers:")).collect();
        assert_eq!(tiles.len(), 3);
        for mark in lab.painted().iter().filter(|m| m.cut) {
            let [x, y] = [mark.rect.center().x, mark.rect.center().y];
            let inside = tiles
                .iter()
                .any(|t| t.rect[0] <= x && x <= t.rect[0] + t.rect[2] && t.rect[1] <= y && y <= t.rect[1] + t.rect[3]);
            assert!(!inside, "{language}: {:?}", mark.what);
        }
    }
}

#[test]
fn a_small_window_cuts_no_turkish_words() {
    small_window(Language::Turkish, 800, 600);
}

#[test]
fn a_small_window_cuts_no_english_words() {
    small_window(Language::English, 800, 600);
}

fn panels(language: Language) {
    let mut out = BTreeSet::new();
    for right in [RightPanel::NowPlaying, RightPanel::Queue, RightPanel::Devices, RightPanel::FriendActivity] {
        let mut lab = lab(language, "/album/x", Some(right), (1440, 900));
        english(&lab, &format!("{right:?}"), &mut out);
        for _ in 0..8 {
            lab.step(&Step::Hover(Target::At(1300., 500.))).unwrap();
            lab.step(&Step::Wheel(6.)).unwrap();
            lab.wait(250);
            english(&lab, &format!("{right:?}"), &mut out);
        }
    }
    for page in ["", "/empty", "/remote", "/episode", "/video", "/lyrics", "/queue"] {
        let mut lab = lab(language, &format!("/miniplayer{page}"), None, (360, 900));
        lab.step(&Step::Hover(Target::At(100., 60.))).unwrap();
        lab.wait(250);
        english(&lab, page, &mut out);
        lab.step(&Step::Key("?".into())).unwrap();
        lab.wait(250);
        english(&lab, "settings of the miniplayer", &mut out);
    }
    stage_options(language, &mut out);
    assert!(out.is_empty(), "{out:#?}");
}

/// The panel with the options of the extras, over the big player.
fn stage_options(language: Language, out: &mut BTreeSet<String>) {
    let mut lab = lab(language, "/album/x", None, (1440, 900));
    lab.built_in("stage-extras", true).unwrap();
    lab.cinema_lyrics();
    lab.step(&Step::Click(Target::Name("cinema-options".into()))).unwrap();
    lab.wait(400);
    let panel = lab.outcome().elements.iter().find(|e| e.name == "stage-options").expect("the panel is open").rect;
    for turned in 0..18 {
        // Each background has rows of its own.
        let background = [Background::Solid, Background::Cover, Background::Artist][turned % 3];
        lab.act(Action::Set(Setting::BuiltIn(BuiltInChange::Stage(StageSet::Background(background)))));
        lab.wait(50);
        english(&lab, "options of the extras", out);
        lab.step(&Step::Hover(Target::At(panel[0] + 6., panel[1] + panel[3] / 2.))).unwrap();
        lab.step(&Step::Wheel(2.)).unwrap();
        lab.wait(250);
    }
}

fn dialogs(language: Language) {
    let mut out = BTreeSet::new();
    let list = || Uri::playlist("x");
    let mut lab = lab(language, "/playlist/own", None, (1440, 900));
    lab.window_state().update_available = true;
    for dialog in [
        Dialog::About,
        Dialog::Licenses,
        Dialog::Shortcuts,
        Dialog::InstallExtension,
        Dialog::Confirm(Change::DeletePlaylist(list())),
        Dialog::Confirm(Change::LeavePlaylist(list())),
        Dialog::Confirm(Change::DeleteFolder(Uri::from_api("spotify:user:x:folder:1").unwrap())),
        Dialog::Confirm(Change::RemoveFromPlaylist { playlist: list(), uids: ["1".into(), "2".into()].into() }),
        Dialog::Confirm(Change::Save { uris: [Uri::track("x"), Uri::track("y")].into(), to: false }),
        Dialog::ConfirmClearQueue,
        Dialog::UnsavedTheme,
        Dialog::RestrictedDevice,
        Dialog::SavePreset,
        Dialog::EditPlaylist(list()),
        Dialog::RenameFolder(list()),
        Dialog::Artist(Uri::artist("x")),
        Dialog::RateShow(Uri::show("demo")),
        Dialog::Credits(Uri::track("x")),
        Dialog::Share(list()),
        Dialog::Embed(list()),
        Dialog::Unavailable,
        Dialog::Subscription,
        Dialog::Explicit,
        Dialog::MixViewerInfo { own: true },
        Dialog::MixViewerInfo { own: false },
    ] {
        let place = format!("{dialog:?}");
        lab.act(Action::ShowDialog(Some(dialog)));
        lab.wait(500);
        english(&lab, &place, &mut out);
        lab.act(Action::ShowDialog(None));
        lab.wait(350);
    }
    assert!(out.is_empty(), "{out:#?}");
}

fn menus(language: Language) {
    let mut out = BTreeSet::new();
    let mut lab = lab(language, "/playlist/own", None, (1440, 900));
    for (page, at) in [
        ("/playlist/own", "tracklist-row-title"),
        ("/playlist/own", "tracklist-row-album"),
        ("/playlist/own", "more-button"),
        ("/album/x", "more-button"),
        ("/artist/x", "more-button"),
        ("/show/demo", "more-button"),
    ] {
        lab.act(Action::Go(gravify_state::Location::parse(page).unwrap()));
        lab.wait(600);
        let click = if at == "more-button" { Step::Click } else { Step::RightClick };
        lab.step(&click(Target::Name(at.into()))).unwrap();
        lab.wait(250);
        assert!(lab.find(&Target::Name("context-menu".into())).is_ok(), "{page} {at}");
        english(&lab, &format!("menu of {page} {at}"), &mut out);
        lab.step(&Step::Key("Escape".into())).unwrap();
        lab.wait(250);
    }
    for n in 1..9 {
        lab.step(&Step::RightClick(Target::Name(format!("library-item#{n}")))).unwrap();
        lab.wait(250);
        // These are words of other languages too.
        for mark in lab.painted().iter().filter(|_| language == Language::Turkish) {
            let Painted::Text(text) = &mark.what else { continue };
            for kind in ["playlist", "folder", "album", "artist", "show", "audiobook", "author", "event"] {
                if text.starts_with(&format!("{kind} ")) || text.contains(&format!(" {kind} ")) {
                    out.insert(format!("menu of library item {n}: {text}"));
                }
            }
        }
        english(&lab, &format!("menu of library item {n}"), &mut out);
        lab.step(&Step::Key("Escape".into())).unwrap();
        lab.wait(250);
    }
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn pages_are_in_turkish() {
    pages(Language::Turkish);
}

#[test]
fn panels_and_the_miniplayer_are_in_turkish() {
    panels(Language::Turkish);
}

#[test]
fn dialogs_are_in_turkish() {
    dialogs(Language::Turkish);
}

#[test]
fn menus_are_in_turkish() {
    menus(Language::Turkish);
}

/// German has the longest words, Japanese breaks its lines without spaces.
#[test]
fn a_small_window_cuts_no_german_words() {
    small_window(Language::German, 1000, 640);
}

#[test]
fn a_small_window_cuts_no_japanese_words() {
    small_window(Language::Japanese, 1000, 640);
}

/// The lines next to a sign, two buttons in a row and the cards of themes and extensions were too short for these.
#[test]
fn panels_and_cards_grow_with_longer_words() {
    let mut out = BTreeSet::new();
    for (language, right) in [
        (Language::French, RightPanel::Devices),
        (Language::French, RightPanel::Queue),
        (Language::French, RightPanel::NowPlaying),
        (Language::Romanian, RightPanel::NowPlaying),
    ] {
        let mut lab = lab(language, "/album/x", Some(right), (1000, 640));
        english(&lab, &format!("{right:?}"), &mut out);
        for _ in 0..6 {
            lab.step(&Step::Hover(Target::At(850., 400.))).unwrap();
            lab.step(&Step::Wheel(4.)).unwrap();
            lab.wait(250);
            english(&lab, &format!("{right:?}"), &mut out);
        }
    }
    for (language, page) in [(Language::German, "/extensions"), (Language::Russian, "/themes")] {
        down(&mut lab(language, page, None, (1440, 900)), page, &mut out);
    }
    assert!(out.is_empty(), "{out:#?}");
    let lab = lab(Language::German, "/album/x", Some(RightPanel::Queue), (1000, 640));
    let tab = lab.painted().iter().find(|m| matches!(&m.what, Painted::Text(text) if &**text == "Zuletzt gehört"));
    let close = lab.find(&Target::Name("close-panel".into())).unwrap();
    assert!(tab.expect("the second tab").rect.max.x <= close.x - 10., "it touches the button that closes");
}

/// The line with the keys in it ran out of its window in French, Russian and others.
#[test]
fn the_keyboard_shortcuts_stay_in_their_window() {
    let mut lab = lab(Language::English, "/", None, (1000, 640));
    lab.act(Action::ShowDialog(Some(Dialog::Shortcuts)));
    let mut out = Vec::new();
    for &language in Language::ALL {
        lab.act(Action::Set(Setting::Language(language.code().into())));
        lab.wait(500);
        let list = lab.outcome().elements.iter().find(|e| e.name == "shortcut-list").expect("the list").rect;
        let (left, right) = (list[0], list[0] + list[2]);
        words::speak(language);
        let title = words::known("Keyboard Shortcuts");
        let text = |m: &Mark| if let Painted::Text(text) = &m.what { Some(text.to_string()) } else { None };
        let layer = lab.painted().iter().find(|m| text(m).as_deref() == Some(title)).expect("the title").layer;
        for mark in lab.painted().iter().filter(|m| m.layer == layer && m.rect.max.y <= list[1]) {
            if let Some(text) = text(mark).filter(|_| mark.rect.min.x < left + 20. || mark.rect.max.x > right - 16.) {
                out.push(format!("{language:?}: {text}"));
            }
        }
    }
    words::speak(Language::English);
    assert!(out.is_empty(), "{out:#?}");
}

/// Everything in one language, for whoever changes a file of translations or the layout:
/// `GRAVIFY_LANGUAGE=ru cargo test -p gravify-lab --test languages -- --ignored`
#[test]
#[ignore = "looks at the language in GRAVIFY_LANGUAGE"]
fn everything_in_one_language() {
    let code = std::env::var("GRAVIFY_LANGUAGE").expect("GRAVIFY_LANGUAGE is the code of a language");
    let language = Language::of(&code).expect("a language that gravify speaks");
    let looks: [fn(Language); 5] = [|l| small_window(l, 1000, 640), pages, panels, dialogs, menus];
    let all = looks.map(|look| std::thread::spawn(move || look(language)));
    let failed = all.into_iter().filter_map(|one| one.join().err()).count();
    assert_eq!(failed, 0, "see above");
}

/// With the fonts of the official client and with those that gravify brings along. What neither has comes from Windows.
#[cfg(windows)]
#[test]
fn every_letter_has_a_font_and_shared_characters_that_of_their_language() {
    use rust_glass::text::{TextStyle, Weight};
    let mut fonts = vec![Vec::new()];
    fonts.extend(gravify_lab::fonts_dir().map(|dir| gravify_lab::load_fonts(&dir)));
    for files in fonts {
        let own = !files.is_empty();
        let mut ctx = rust_glass::Context::new();
        gravify_ui::theme::use_fonts(&mut ctx, files);
        for &language in Language::ALL {
            words::speak(language);
            gravify_ui::theme::write_in(&mut ctx, language);
            let letters: BTreeSet<char> =
                words::everything().flat_map(str::chars).filter(|c| !c.is_control()).collect();
            // Each in a text of its own, as names and numbers are.
            for style in [TextStyle::new(14.), TextStyle::new(32.).weight(Weight::Bold)] {
                let mut used = std::collections::BTreeMap::<String, String>::new();
                for &c in &letters {
                    let text = c.to_string();
                    let layout = ctx.text.layout(&text, &style);
                    for face in ctx.text.faces(&layout) {
                        assert!(!face.missing, "{language:?}: no font has {c:?} (U+{:04X})", c as u32);
                        used.entry(face.family).or_default().push(c);
                    }
                }
                let han = |c: char| matches!(c, '\u{4e00}'..='\u{9fff}');
                let shared: Vec<_> =
                    used.iter().filter(|(_, l)| l.chars().any(han)).map(|(family, _)| &**family).collect();
                let wanted: &[&str] = match language {
                    Language::Japanese => &["Yu Gothic UI"],
                    Language::SimplifiedChinese => &["Microsoft YaHei UI"],
                    Language::TraditionalChinese => &["Microsoft JhengHei UI"],
                    _ => &[],
                };
                assert_eq!(shared, wanted, "{language:?}");
                let few = |l: &String| if l.chars().count() > 40 { "…".to_owned() } else { l.clone() };
                let used: Vec<_> =
                    used.iter().map(|(family, l)| format!("{family}: {} {}", l.chars().count(), few(l))).collect();
                println!("{own} {} {}: {}", language.code(), style.size, used.join(", "));
            }
        }
    }
    words::speak(Language::English);
}

/// A letter that the font of the interface lacks brings its whole word along, and the marks of Chinese and Japanese look
/// like the letters beside them.
#[cfg(windows)]
fn two_fonts_in_a_word(files: Vec<Vec<u8>>) {
    use rust_glass::text::{TextStyle, Weight};
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Kind {
        Latin,
        Cyrillic,
        Eastern,
        Hangul,
    }
    let kind = |c: char| match c {
        '\u{400}'..='\u{52f}' => Some(Kind::Cyrillic),
        '\u{3000}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}' => Some(Kind::Eastern),
        '\u{ac00}'..='\u{d7a3}' => Some(Kind::Hangul),
        // Signs such as an arrow have a font of their own.
        c if c.is_alphabetic() || ('\u{300}'..'\u{370}').contains(&c) => Some(Kind::Latin),
        _ => None,
    };
    let mut wrong = BTreeSet::new();
    let mut ctx = rust_glass::Context::new();
    gravify_ui::theme::use_fonts(&mut ctx, files);
    for &language in Language::ALL {
        words::speak(language);
        gravify_ui::theme::write_in(&mut ctx, language);
        // Names of artists and songs have letters of every language.
        let names = [
            "Sơn Tùng M-TP",
            "Đen Vâu",
            "Mỹ Tâm",
            "Dvořák",
            "Łąki Łan",
            "Ḥusayn",
            "Beyoncé",
            "Mỹ Tâm và Sơn Tùng",
            "Dvor\u{30c}a\u{301}k",
            "Thoa\u{323}t",
            "My\u{303} Ta\u{302}m",
        ];
        for text in words::everything().chain(names).filter(|t| !t.is_ascii()) {
            for style in [TextStyle::new(14.), TextStyle::new(32.).weight(Weight::Bold)] {
                let layout = ctx.text.layout(text, &style);
                let faces = ctx.text.faces(&layout);
                let mut from = 0;
                for word in text.split_inclusive(|c: char| c.is_whitespace() || c == '|') {
                    let range = from..from + word.len();
                    from += word.len();
                    let mut used = BTreeSet::new();
                    for face in faces.iter().filter(|f| range.contains(&f.start)) {
                        let kind = text[face.start..].chars().next().and_then(kind);
                        used.extend(kind.map(|kind| (kind, face.family.clone())));
                    }
                    let kinds: BTreeSet<_> = used.iter().map(|u| u.0).collect();
                    if used.len() > kinds.len() {
                        wrong.insert(format!("{} {}: {word:?} {used:?}", language.code(), style.size));
                    }
                }
            }
        }
    }
    words::speak(Language::English);
    assert!(wrong.is_empty(), "{} words:\n{}", wrong.len(), wrong.into_iter().collect::<Vec<_>>().join("\n"));
}

#[cfg(windows)]
#[test]
fn a_word_is_written_in_one_font() {
    two_fonts_in_a_word(Vec::new());
}

#[cfg(windows)]
#[test]
fn a_word_is_written_in_one_font_with_those_of_the_service_too() {
    if let Some(dir) = gravify_lab::fonts_dir() {
        two_fonts_in_a_word(gravify_lab::load_fonts(&dir));
    }
}

/// macOS, ARM and copies in a folder that cannot be written load no update by themselves.
#[test]
fn the_settings_promise_no_update_that_this_copy_cannot_make() {
    for (renewal, title, hint) in [
        (Renewal::Itself, "Update automatically", None),
        (Renewal::ByHand, "Check for updates automatically", Some("This copy can't replace itself")),
        (Renewal::Elsewhere, "Version", Some("This copy doesn't look for updates")),
    ] {
        let mut lab = Lab::new(&Setup { page: "/preferences".into(), height: 6000, ..Setup::default() }).unwrap();
        lab.capabilities().renewal = renewal;
        lab.wait(400);
        let texts: Vec<_> = (lab.painted().iter())
            .filter_map(|m| if let Painted::Text(text) = &m.what { Some(text.to_string()) } else { None })
            .collect();
        let has = |words: &str| texts.iter().any(|t| t.contains(words));
        assert!(has(title), "{renewal:?}");
        assert_eq!(has("Update automatically"), renewal == Renewal::Itself, "{renewal:?}");
        assert_eq!(has("Update channel"), renewal != Renewal::Elsewhere, "{renewal:?}");
        assert_eq!(has("Check now"), renewal != Renewal::Elsewhere, "{renewal:?}");
        assert!(hint.is_none_or(has), "{renewal:?}: {texts:#?}");
    }
}
