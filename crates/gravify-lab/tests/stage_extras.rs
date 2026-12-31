//! The options of "Lyrics and full screen extras": the panel, and what each of them does. That nothing changes while the
//! extension is off or its options are as they were is looked at pixel by pixel. All lyrics here are invented.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::{LyricLine, LyricSyllable, Lyrics, LyricsSyncType, Uri};
use gravify_state::builtin::{BuiltIn, Change, Stage, StageSet as Set};
use gravify_state::{Action, Answer, Command, Effect, Event, Setting};

fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn lab(width: u32, height: u32) -> Lab {
    Lab::new(&Setup { width, height, ..Default::default() }).unwrap()
}
fn all(l: &Lab, name: &str) -> Vec<[f32; 4]> {
    l.outcome().elements.iter().filter(|e| e.name == name && e.visible[3] > 0.).map(|e| e.rect).collect()
}
fn at(l: &Lab, name: &str) -> Option<[f32; 4]> {
    all(l, name).first().copied()
}
fn has(l: &Lab, name: &str) -> bool {
    at(l, name).is_some()
}
fn click(l: &mut Lab, target: &str) {
    l.step(&Step::Click(name(target))).unwrap();
}
fn turn(l: &mut Lab, on: bool) {
    l.built_in(BuiltIn::StageExtras.key(), on).unwrap();
}
fn set(l: &mut Lab, set: Set) {
    l.act(Action::Set(Setting::BuiltIn(Change::Stage(set))));
    l.wait(50);
}
fn stage(l: &Lab) -> &Stage {
    &l.app().settings.built_in.stage
}
fn song() -> Uri {
    fake::playing().playing.unwrap().item.uri().clone()
}
fn play_at(l: &mut Lab, ms: u64, playing: bool) {
    let mut report = fake::playing();
    (report.position_ms, report.is_playing) = (ms, playing);
    l.event(Event::Player(Box::new(report)));
}
/// A line every four seconds from the second one on, with a time for each word or without.
fn lyrics(words: bool) -> Lyrics {
    let line = |i: u64| {
        let (start_ms, text) = (2000 + i * 4000, "Paper boats drift");
        let syllable = |(n, start_byte): (u64, usize)| LyricSyllable {
            start_byte,
            start_ms: start_ms + n * 800,
            end_ms: Some(start_ms + n * 800 + 800),
        };
        let syllables = if words { (0..).zip([0, 6, 12]).map(syllable).collect() } else { Vec::new() };
        LyricLine { start_ms, words: text.into(), syllables, ..Default::default() }
    };
    let sync_type = if words { LyricsSyncType::SyllableSynced } else { LyricsSyncType::LineSynced };
    let name = Some("Paper Boat Press".into());
    Lyrics { sync_type, lines: (0..40).map(line).collect(), provider_display_name: name, ..Default::default() }
}
fn give(l: &mut Lab, lyrics: Lyrics) {
    l.seed_lyrics(song(), Ok(Answer::Lyrics(lyrics)));
}
/// The big player with lyrics, in the whole screen or not.
fn player(l: &mut Lab, words: bool, full: bool) {
    give(l, lyrics(words));
    play_at(l, 10_500, false);
    click(l, "lyrics-button");
    l.wait(900);
    if full {
        click(l, "cinema-fullscreen");
    }
    l.wait(1500);
}
/// Turns the wheel over the panel until this can be clicked.
fn show(l: &mut Lab, what: &str) {
    let inside = |l: &Lab| {
        let panel = at(l, "stage-options").expect("the panel is open");
        at(l, what).is_some_and(|r| r[1] >= panel[1] + 2. && r[1] + r[3] <= panel[1] + panel[3] - 2.)
    };
    for by in [-60., 1.] {
        for _ in 0..60 {
            if inside(l) {
                return;
            }
            let panel = at(l, "stage-options").unwrap();
            l.step(&Step::Hover(Target::At(panel[0] + 8., panel[1] + panel[3] / 2.))).unwrap();
            l.step(&Step::Wheel(by)).unwrap();
            l.wait(300);
        }
    }
    panic!("{what} is not in the panel");
}
fn choose(l: &mut Lab, what: &str) {
    show(l, what);
    click(l, what);
    l.wait(50);
}

#[test]
fn the_card_opens_the_options_and_only_while_it_is_on() {
    let mut l = Lab::new(&Setup { page: "/extensions".into(), ..Default::default() }).unwrap();
    click(&mut l, "extension-find");
    l.step(&Step::Type("full screen extras".into())).unwrap();
    l.wait(50);
    assert!(has(&l, "built-in:stage-extras") && !has(&l, "stage-options-button"));
    click(&mut l, "built-in:stage-extras");
    l.wait(50);
    click(&mut l, "stage-options-button");
    l.wait(300);
    assert!(has(&l, "stage-options") && l.app().has(BuiltIn::StageExtras), "the button is not the switch");
    assert_eq!(stage(&l).size(), 100);
    choose(&mut l, "lyrics-size-more");
    assert_eq!(stage(&l).size(), 110);
    assert!(l.effects().contains(&Effect::SaveSettings));
    for (button, end) in [("lyrics-size-more", 150), ("lyrics-size-less", 70)] {
        for _ in 0..10 {
            choose(&mut l, button);
        }
        assert_eq!(stage(&l).size(), end);
    }
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(50);
    assert!(!has(&l, "stage-options"));
    click(&mut l, "stage-options-button");
    l.wait(300);
    click(&mut l, "stage-options-button");
    l.wait(50);
    assert!(!has(&l, "stage-options"), "a second click closes it");
    click(&mut l, "stage-options-button");
    l.wait(300);
    turn(&mut l, false);
    assert!(!has(&l, "stage-options") && !has(&l, "stage-options-button"));
}

#[test]
fn the_big_player_opens_the_options_and_escape_closes_them_first() {
    for full in [false, true] {
        let mark = if full { "fullscreen-player" } else { "cinema-player" };
        let mut l = lab(1440, 900);
        player(&mut l, false, full);
        assert!(!has(&l, "cinema-options"));
        turn(&mut l, true);
        click(&mut l, "cinema-options");
        l.wait(300);
        let (panel, button) = (at(&l, "stage-options").unwrap(), at(&l, "cinema-options").unwrap());
        assert!(panel[1] >= button[1] + button[3] && panel[1] + panel[3] <= 900., "{panel:?} {button:?}");
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(50);
        assert!(!has(&l, "stage-options") && has(&l, mark), "the player stays");
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(1500);
        assert!(!has(&l, mark));
    }
}

#[test]
fn the_panel_stays_in_small_windows_and_rests() {
    for (width, height) in [(800, 600), (1440, 900), (2560, 1440)] {
        let mut l = lab(width, height);
        player(&mut l, false, false);
        turn(&mut l, true);
        click(&mut l, "cinema-options");
        l.wait(600);
        let p = at(&l, "stage-options").unwrap();
        assert!(p[0] >= 0. && p[1] >= 0. && p[0] + p[2] <= width as f32 && p[1] + p[3] <= height as f32, "{p:?}");
        assert!(l.next_frame().is_none_or(|s| s > 0.4), "nothing is drawn while nothing moves");
    }
}

/// The part of the picture with the lines and their light.
fn lines(l: &mut Lab, width: usize) -> Vec<u8> {
    let page = at(l, "lyrics-page").unwrap();
    let all = l.pixels();
    let (left, top) = ((page[0] + page[2] * 0.4) as usize, page[1] as usize + 110);
    let (right, bottom) = ((page[0] + page[2]) as usize - 20, (page[1] + page[3]) as usize - 80);
    (top..bottom).flat_map(|y| all[(y * width + left) * 4..(y * width + right) * 4].iter().copied()).collect()
}

#[test]
fn an_offset_moves_lines_words_and_pauses_as_if_the_song_were_there() {
    for words in [false, true] {
        let look = |ms: u64, offset: i32, on: bool| {
            let mut l = lab(1440, 900);
            let mut all = lyrics(words);
            all.lines[5].words = "♪".into();
            all.lines[5].syllables.clear();
            give(&mut l, all);
            set(&mut l, Set::Offset(song(), offset));
            turn(&mut l, on);
            play_at(&mut l, ms, false);
            click(&mut l, "lyrics-button");
            l.wait(2500);
            lines(&mut l, 1440)
        };
        // In the second word of a line, at the next line, and within a pause.
        for (ms, offset) in [(10_500, 700), (10_500, -700), (10_500, 4000), (22_500, 1000)] {
            let there = look((ms as i64 + i64::from(offset)) as u64, 0, true);
            assert!(look(ms, offset, true) == there, "{words} {ms} {offset}");
            assert!(look(ms, offset, false) == look(ms, 0, false), "{words} {ms} {offset}: it is off");
        }
        assert!(look(10_500, 4000, true) != look(10_500, 0, true), "the pictures show no lines");
    }
}

#[test]
fn a_click_on_a_line_makes_it_the_sung_one_at_every_offset() {
    for (offset, place) in [(0, 14_000), (1500, 12_500), (-2000, 16_000)] {
        // After a jump the player does not believe a report from another place for a while.
        let mut l = lab(1440, 900);
        player(&mut l, false, false);
        turn(&mut l, true);
        set(&mut l, Set::Offset(song(), offset));
        play_at(&mut l, (10_500 - i64::from(offset)) as u64, false);
        l.wait(1200);
        let now = at(&l, "lyrics-active-line").unwrap();
        let next = all(&l, "lyrics-line").iter().position(|a| a[1] > now[1] + 1.).unwrap();
        click(&mut l, &format!("lyrics-line#{next}"));
        let went = l.effects().iter().rev().find_map(|e| match e {
            Effect::Player(Command::SeekTo(ms)) => Some(*ms),
            _ => None,
        });
        assert_eq!(went, Some(place), "{offset}");
        assert_eq!(l.app().lyrics_ms(&song(), 0.), 14_000);
    }
}

#[test]
fn the_offset_is_chosen_in_the_panel_and_only_for_lyrics_with_times() {
    let mut l = lab(1440, 900);
    player(&mut l, true, false);
    turn(&mut l, true);
    click(&mut l, "cinema-options");
    l.wait(300);
    for _ in 0..5 {
        choose(&mut l, "lyrics-offset-more");
    }
    assert_eq!((l.app().lyrics_offset(&song()), l.app().lyrics_ms(&song(), 0.)), (500, 11_000));
    choose(&mut l, "lyrics-offset-less");
    assert_eq!(l.app().lyrics_offset(&song()), 400);
    choose(&mut l, "lyrics-offset-reset");
    assert_eq!(l.app().lyrics_offset(&song()), 0);
    l.wait(300);
    assert!(!has(&l, "lyrics-offset-reset") && has(&l, "lyrics-offset"));
    let mut plain = lyrics(false);
    plain.sync_type = LyricsSyncType::Unsynced;
    give(&mut l, plain);
    l.wait(300);
    assert!(has(&l, "lyrics-size") && !has(&l, "lyrics-offset"));
}

/// Pictures to look at: `GRAVIFY_PICTURES=folder cargo test --test stage_extras pictures -- --ignored`.
#[test]
#[ignore = "writes pictures"]
fn pictures() {
    let folder = std::path::PathBuf::from(std::env::var("GRAVIFY_PICTURES").expect("a folder"));
    let save = |l: &mut Lab, name: &str| std::fs::write(folder.join(format!("{name}.png")), l.png().unwrap()).unwrap();
    let mut l = lab(1440, 900);
    player(&mut l, true, true);
    turn(&mut l, true);
    set(&mut l, Set::Offset(song(), 300));
    click(&mut l, "cinema-options");
    l.wait(600);
    save(&mut l, "full-screen");
    let mut l = Lab::new(&Setup { page: "/extensions".into(), ..Default::default() }).unwrap();
    turn(&mut l, true);
    click(&mut l, "stage-options-button");
    l.wait(600);
    save(&mut l, "page");
}
