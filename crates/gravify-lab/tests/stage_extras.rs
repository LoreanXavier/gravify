//! The options of "Lyrics and full screen extras": the panel, and what each of them does. That nothing changes while the
//! extension is off or its options are as they were is looked at pixel by pixel. All lyrics here are invented.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::{LyricLine, LyricSyllable, Lyrics, LyricsSyncType, PlaylistItemContent, RgbColor, Uri};
use gravify_state::builtin::{
    Album, Align, Background, BuiltIn, Change, Height, Mode, Next, Seen, Short, Shows, Source, Stage, StageSet as Set,
};
use gravify_state::{Action, Answer, Command, Effect, Event, Query, Repeat, Setting};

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

#[test]
fn karaoke_lights_words_and_synced_whole_lines() {
    let look = |words: bool, mode: Option<Mode>| {
        let mut l = lab(1440, 900);
        if let Some(mode) = mode {
            turn(&mut l, true);
            set(&mut l, Set::Mode(mode));
        }
        player(&mut l, words, false);
        // The note about missing times is gone.
        l.wait(7000);
        lines(&mut l, 1440)
    };
    let (by_word, whole) = (look(true, None), look(false, None));
    // A color that is still on its way may be one step off.
    let alike = |a: &[u8], b: &[u8]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) < 3);
    assert!(!alike(&by_word, &whole));
    assert!(alike(&look(true, Some(Mode::Karaoke)), &by_word), "as gravify does it while it is off");
    assert!(alike(&look(true, Some(Mode::Synced)), &whole));
    assert!(alike(&look(false, Some(Mode::Karaoke)), &whole), "no word gets a time that nobody gave it");
}

#[test]
fn the_mode_is_chosen_on_the_lyrics_and_says_when_it_cannot_be_used() {
    for full in [false, true] {
        let mut l = lab(1440, 900);
        turn(&mut l, true);
        player(&mut l, false, full);
        assert!(!has(&l, "lyrics-note"));
        let page = at(&l, "lyrics-page").unwrap();
        l.step(&Step::Hover(Target::At(page[0] + page[2] * 0.7, page[1] + page[3] * 0.5))).unwrap();
        l.wait(400);
        click(&mut l, "lyrics-mode");
        assert_eq!(l.app().lyrics_mode(), Mode::Karaoke);
        l.wait(400);
        assert!(has(&l, "lyrics-note"), "this song has no word times");
        assert_eq!(l.app().lyrics_mode(), Mode::Karaoke, "the choice stays");
        l.step(&Step::Hover(Target::At(10., 890.))).unwrap();
        l.wait(7000);
        assert!(!has(&l, "lyrics-note"), "it goes after a while");
        give(&mut l, lyrics(true));
        l.wait(400);
        assert!(!has(&l, "lyrics-note"));
        click(&mut l, "cinema-options");
        l.wait(300);
        choose(&mut l, "lyrics-mode:synced");
        assert_eq!(l.app().lyrics_mode(), Mode::Synced);
    }
}

#[test]
fn the_full_screen_shows_the_lyrics_as_it_is_told() {
    let full = |shows: Shows, lyrics_first: bool| {
        let mut l = lab(1440, 900);
        turn(&mut l, true);
        set(&mut l, Set::Lyrics(shows));
        give(&mut l, lyrics(false));
        play_at(&mut l, 10_500, false);
        if lyrics_first {
            click(&mut l, "lyrics-button");
            l.wait(900);
            assert!(has(&l, "lyrics-page"), "the view in the window is not changed: {shows:?}");
            click(&mut l, "cinema-fullscreen");
        } else {
            click(&mut l, "fullscreen-mode-button");
        }
        l.wait(1500);
        assert!(has(&l, "fullscreen-player"));
        l
    };
    for (shows, first, there) in [
        (Shows::AsOpened, false, false),
        (Shows::AsOpened, true, true),
        (Shows::On, false, true),
        (Shows::On, true, true),
        (Shows::Off, false, false),
        (Shows::Off, true, false),
    ] {
        let mut l = full(shows, first);
        assert_eq!(has(&l, "lyrics-page"), there, "{shows:?} {first}");
        // The buttons at the top still change it.
        click(&mut l, if there { "cinema-artwork" } else { "cinema-lyrics" });
        l.wait(1500);
        assert_eq!(has(&l, "lyrics-page"), !there, "{shows:?} {first}");
    }
    let mut l = full(Shows::Off, true);
    click(&mut l, "cinema-fullscreen");
    l.wait(1500);
    assert!(has(&l, "cinema-player") && has(&l, "lyrics-page"), "back in the window it is as before");
}

#[test]
fn lines_stand_on_the_chosen_side_in_full_screen_only() {
    let edges = |align: Align, rtl: bool, full: bool| {
        let mut l = lab(1440, 900);
        turn(&mut l, true);
        set(&mut l, Set::Align(align));
        let mut text = lyrics(false);
        text.is_rtl = rtl;
        give(&mut l, text);
        play_at(&mut l, 10_500, false);
        click(&mut l, "lyrics-button");
        l.wait(900);
        if full {
            click(&mut l, "cinema-fullscreen");
        }
        l.wait(2500);
        // The columns in which the sung line has bright points.
        let (row, width) = (at(&l, "lyrics-active-line").unwrap(), 1440);
        let all = l.pixels();
        let bright = |x: usize| {
            (row[1] as usize..(row[1] + row[3]) as usize)
                .any(|y| all[(y * width + x) * 4..][..3].iter().all(|c| *c > 200))
        };
        let seen: Vec<_> = (row[0] as usize - 8..(row[0] + row[2]) as usize + 8).filter(|x| bright(*x)).collect();
        let left = seen[0] as f32 - row[0];
        (left, row[0] + row[2] - *seen.last().unwrap() as f32)
    };
    for (align, rtl) in [(Align::Left, false), (Align::Left, true), (Align::Center, false), (Align::Right, false)] {
        let (left, right) = edges(align, rtl, true);
        match align {
            Align::Center => assert!((left - right).abs() < 30. && left > 60., "{left} {right}"),
            Align::Left if !rtl => assert!(left < 10. && right > 60., "{left} {right}"),
            _ => assert!(right < 10. && left > 60., "{align:?} {rtl}: {left} {right}"),
        }
    }
    assert!(edges(Align::Right, false, false).0 < 10., "the view in the window stays");
}

#[test]
fn a_tall_full_screen_has_the_lyrics_below_the_cover() {
    for (width, height, below, there) in
        [(900, 1400, true, true), (900, 1400, false, false), (1400, 900, true, false), (800, 1000, true, true)]
    {
        let mut l = lab(width, height);
        turn(&mut l, true);
        set(&mut l, Set::Below(below));
        player(&mut l, false, true);
        let (cover, line) = (at(&l, "lyrics-cover").unwrap(), at(&l, "lyrics-active-line").unwrap());
        assert_eq!(line[1] > cover[1] + cover[3], there, "{width}x{height} {below}: {cover:?} {line:?}");
        assert_eq!(line[0] > cover[0] + cover[2], !there, "{width}x{height} {below}");
        click(&mut l, "cinema-fullscreen");
        l.wait(1500);
        assert!(has(&l, "cinema-player"));
    }
}

/// The mouse moves, or lies still for longer than anything stays for it.
fn mouse(l: &mut Lab, moves: bool) {
    l.step(&Step::Hover(Target::At(700., if moves { 420. } else { 400. }))).unwrap();
    l.wait(if moves { 500 } else { 4500 });
}

#[test]
fn the_bar_the_buttons_and_the_name_come_and_go_as_they_are_told() {
    type Part = (&'static str, &'static str, fn(Seen) -> Set);
    let parts: [Part; 3] = [
        ("now-playing-bar", "player-controls", Set::Player),
        ("cinema-options", "cinema-fullscreen", Set::Buttons),
        ("cinema-context", "cinema-context", Set::Context),
    ];
    for lyrics_first in [false, true] {
        let mut l = lab(1440, 900);
        turn(&mut l, true);
        give(&mut l, lyrics(false));
        play_at(&mut l, 10_500, false);
        if lyrics_first {
            click(&mut l, "lyrics-button");
            l.wait(900);
        }
        for (_, _, set_to) in parts {
            set(&mut l, set_to(Seen::Never));
        }
        l.wait(500);
        assert!(has(&l, "now-playing-bar") && (!lyrics_first || has(&l, "cinema-options")), "the window is as before");
        click(&mut l, "fullscreen-mode-button");
        l.wait(1500);
        for (one, other, set_to) in parts {
            mouse(&mut l, true);
            assert!(!has(&l, one) && !has(&l, other), "{one} never");
            set(&mut l, set_to(Seen::Moving));
            mouse(&mut l, true);
            assert!(has(&l, one) && has(&l, other), "{one} with the mouse");
            for (rest, _, _) in parts.iter().filter(|p| p.0 != one) {
                assert!(!has(&l, rest), "{rest} beside {one}");
            }
            mouse(&mut l, false);
            assert!(!has(&l, one) && !has(&l, other), "{one} goes again");
            assert!(l.next_frame().is_none_or(|s| s > 0.4), "nothing is drawn while nothing moves");
            set(&mut l, set_to(Seen::Always));
            l.wait(4500);
            assert!(has(&l, one), "{one} always");
            set(&mut l, set_to(Seen::Never));
            l.wait(500);
        }
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(1500);
        assert!(!has(&l, "fullscreen-player") && has(&l, "now-playing-bar"), "Escape always leaves");
    }
}

#[test]
fn what_is_hidden_cannot_be_pressed_and_what_is_used_stays() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    player(&mut l, false, true);
    let (play, leave) = (at(&l, "play-pause-button"), at(&l, "cinema-fullscreen").unwrap());
    let middle = |r: [f32; 4]| Target::At(r[0] + r[2] / 2., r[1] + r[3] / 2.);
    set(&mut l, Set::Player(Seen::Never));
    set(&mut l, Set::Buttons(Seen::Never));
    l.wait(500);
    l.step(&Step::Click(middle(leave))).unwrap();
    l.wait(500);
    assert!(has(&l, "fullscreen-player"));
    if let Some(play) = play {
        let before = l.app().player.is_playing.get();
        l.step(&Step::Click(middle(play))).unwrap();
        assert_eq!(l.app().player.is_playing.get(), before);
    }
    set(&mut l, Set::Buttons(Seen::Moving));
    l.step(&Step::Hover(middle(leave))).unwrap();
    l.wait(6000);
    assert!(has(&l, "cinema-fullscreen"), "the mouse is on it");
    click(&mut l, "cinema-options");
    l.step(&Step::Hover(Target::At(700., 500.))).unwrap();
    l.wait(6000);
    assert!(has(&l, "stage-options") && has(&l, "cinema-options"), "its panel is open");
}

#[test]
fn a_hidden_bar_leaves_its_room_and_its_names_to_the_song() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    give(&mut l, lyrics(false));
    click(&mut l, "fullscreen-mode-button");
    l.wait(1500);
    assert!(!has(&l, "lyrics-title"), "the bar has it");
    let small = at(&l, "fullscreen-player").unwrap();
    set(&mut l, Set::Player(Seen::Moving));
    l.wait(500);
    assert_eq!(at(&l, "fullscreen-player").unwrap(), small, "nothing jumps when the mouse moves");
    set(&mut l, Set::Player(Seen::Never));
    l.wait(500);
    let (whole, cover) = (at(&l, "fullscreen-player").unwrap(), at(&l, "cinema-cover").unwrap());
    let title = at(&l, "lyrics-title").expect("the title is below the cover");
    assert!(whole[3] > small[3] + 50. && title[1] > cover[1] + cover[3], "{whole:?}");
}

#[test]
fn the_album_and_short_names_stand_below_the_cover_in_full_screen() {
    let label = |l: &Lab, mark: &str| at(l, mark).map(|r| r[2]);
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    set(&mut l, Set::Album(Album::Name));
    player(&mut l, false, false);
    assert!(!has(&l, "lyrics-album"), "not in the window");
    let long = label(&l, "lyrics-title").unwrap();
    click(&mut l, "cinema-fullscreen");
    l.wait(1500);
    let (title, album) = (at(&l, "lyrics-title").unwrap(), at(&l, "lyrics-album").unwrap());
    assert!(album[1] >= title[1] + title[3] + 20., "the artists stand between them: {title:?} {album:?}");
    assert!(!has(&l, "lyrics-album-date"));
    set(&mut l, Set::Short(Short { title: true, ..Short::default() }));
    assert!(label(&l, "lyrics-title").unwrap() < long * 0.6, "(feat. The Lanterns) - Remastered is gone");
    set(&mut l, Set::Album(Album::Date));
    let asked = l.requests().len();
    l.wait(500);
    assert_eq!(l.requests().len(), asked, "nothing is asked for the date");
}

#[test]
fn the_clock_stands_beside_the_name() {
    let mut l = lab(1440, 900);
    l.set_clock(1_800_000_000);
    turn(&mut l, true);
    player(&mut l, false, true);
    let before = at(&l, "cinema-context").unwrap();
    assert!(!has(&l, "cinema-clock"));
    set(&mut l, Set::Clock(true));
    let (clock, name) = (at(&l, "cinema-clock").unwrap(), at(&l, "cinema-context").unwrap());
    assert!(clock[0] == before[0] && name[0] >= clock[0] + clock[2] + 8., "{clock:?} {name:?}");
    set(&mut l, Set::Context(Seen::Never));
    l.wait(500);
    assert!(has(&l, "cinema-clock"));
    assert!(l.next_frame().is_some_and(|s| s > 0.4 && s <= 60.), "it moves on with the next minute");
}

#[test]
fn the_next_song_comes_when_it_is_told() {
    let full = |next: Next, lyrics_first: bool, (width, height): (u32, u32)| {
        let mut l = lab(width, height);
        turn(&mut l, true);
        set(&mut l, Set::Next(next));
        set(&mut l, Set::Below(true));
        give(&mut l, lyrics(false));
        l.event(Event::Queue(fake::queue(0, 3, 0)));
        play_at(&mut l, 10_500, true);
        if lyrics_first {
            click(&mut l, "lyrics-button");
            l.wait(900);
        }
        click(&mut l, "fullscreen-mode-button");
        l.wait(1500);
        l
    };
    for size in [(1440, 900), (900, 1400), (800, 600)] {
        for first in [false, true] {
            assert!(!has(&full(Next::Never, first, size), "cinema-next"));
            let mut l = full(Next::Always, first, size);
            let next = at(&l, "cinema-next").unwrap_or_else(|| panic!("{size:?} {first}"));
            for other in
                ["cinema-cover", "lyrics-cover", "lyrics-title", "lyrics-album", "now-playing-bar", "cinema-context"]
            {
                let apart = at(&l, other).is_none_or(|o| {
                    next[0] >= o[0] + o[2]
                        || o[0] >= next[0] + next[2]
                        || next[1] >= o[1] + o[3]
                        || o[1] >= next[1] + next[3]
                });
                assert!(apart, "{size:?} {first}: {other} {next:?} {:?}", at(&l, other));
            }
            l.event(Event::Queue(fake::queue(0, 0, 0)));
            l.wait(500);
            assert!(!has(&l, "cinema-next"), "nothing comes after it");
        }
    }
    let mut l = full(Next::Smart, true, (1440, 900));
    assert!(!has(&l, "cinema-next"));
    let end = l.app().player.duration_ms;
    let seconds = u64::from(stage(&l).seconds()) * 1000;
    play_at(&mut l, end - seconds - 2000, true);
    l.wait(1000);
    assert!(!has(&l, "cinema-next"));
    l.wait(1800);
    assert!(has(&l, "cinema-next"), "{seconds} ms before the end");
    let mut report = fake::playing();
    (report.position_ms, report.is_playing, report.repeat) = (end - 5000, false, Repeat::Track);
    l.event(Event::Player(Box::new(report)));
    l.wait(500);
    assert!(!has(&l, "cinema-next"), "the same song comes again");
}

/// Pictures to look at: `GRAVIFY_PICTURES=folder cargo test --test stage_extras pictures -- --ignored`.
/// Lyrics as this source gives them.
fn from(source: Source, words: bool) -> Lyrics {
    let name = Some(source.name().into());
    Lyrics { provider: name.clone(), provider_display_name: name, ..lyrics(words) }
}
fn over_the_lines(l: &mut Lab) {
    let page = at(l, "lyrics-page").unwrap();
    l.step(&Step::Hover(Target::At(page[0] + page[2] * 0.7, page[1] + page[3] * 0.4))).unwrap();
    l.wait(400);
}

#[test]
fn the_source_is_chosen_on_the_lyrics_and_in_the_panel() {
    for full in [false, true] {
        let mut l = lab(1440, 900);
        player(&mut l, false, full);
        over_the_lines(&mut l);
        assert!(!has(&l, "lyrics-source"), "not while the extension is off");
        turn(&mut l, true);
        over_the_lines(&mut l);
        assert_eq!(l.app().lyrics_source(), Source::Spotify);
        assert!(!has(&l, "lyrics-from") && !has(&l, "lyrics-note"));
        let asked = |l: &Lab| l.requests().iter().filter(|q| **q == Query::Lyrics(song())).count();
        let before = asked(&l);
        click(&mut l, "lyrics-source");
        l.wait(400);
        let (panel, button) = (at(&l, "stage-options").unwrap(), at(&l, "lyrics-source").unwrap());
        assert!(panel[1] >= 0. && panel[1] + panel[3] <= button[1], "it is above its button: {panel:?} {button:?}");
        for source in ["spotify", "lrclib"] {
            assert!(has(&l, &format!("lyrics-source:{source}")), "{source}");
        }
        assert!(!has(&l, "lyrics-size"), "only the sources");
        click(&mut l, "lyrics-source:lrclib");
        l.wait(400);
        assert_eq!(l.app().lyrics_source(), Source::Lrclib);
        assert!(l.effects().contains(&Effect::SaveSettings) && asked(&l) > before, "it is asked at once");
        click(&mut l, "lyrics-source");
        l.wait(300);
        assert!(!has(&l, "stage-options"), "a second click closes it");

        give(&mut l, from(Source::Lrclib, true));
        l.wait(400);
        assert!(has(&l, "lyrics-from") && !has(&l, "lyrics-note"));
        give(&mut l, lyrics(false));
        l.wait(400);
        assert!(has(&l, "lyrics-from") && has(&l, "lyrics-note"), "these are from Spotify, and it says so");
        l.step(&Step::Hover(Target::At(10., 890.))).unwrap();
        l.wait(7000);
        assert!(has(&l, "lyrics-from") && !has(&l, "lyrics-note"), "the name stays");
        click(&mut l, "cinema-options");
        l.wait(400);
        choose(&mut l, "lyrics-source:spotify");
        assert_eq!(l.app().lyrics_source(), Source::Spotify);
        l.wait(400);
        assert!(!has(&l, "lyrics-from"));
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(300);
        over_the_lines(&mut l);
        click(&mut l, "lyrics-source");
        l.wait(300);
        l.step(&Step::Key("Escape".into())).unwrap();
        l.wait(300);
        assert!(!has(&l, "stage-options") && has(&l, "lyrics-page"), "Escape closes only the sources");
    }
}

#[test]
fn the_lyrics_of_spotify_are_there_while_the_chosen_source_is_asked() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    set(&mut l, Set::Source(Source::Lrclib));
    player(&mut l, false, false);
    let query = Query::Lyrics(song());
    for (found, note) in [(from(Source::Lrclib, false), false), (lyrics(false), true)] {
        l.await_lyrics(song());
        l.wait(300);
        assert!(!has(&l, "lyrics-active-line"), "nothing has come yet");
        l.event(Event::Seed(query.clone(), Answer::Lyrics(lyrics(false))));
        l.wait(900);
        assert!(has(&l, "lyrics-active-line") && !has(&l, "lyrics-note"), "nobody knows yet what the source has");
        l.event(Event::Answer(query.clone(), Ok(Answer::Lyrics(found))));
        l.wait(900);
        assert!(has(&l, "lyrics-active-line"));
        assert_eq!(has(&l, "lyrics-note"), note);
    }
}

#[test]
fn who_gave_the_lyrics_goes_with_the_player() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    set(&mut l, Set::Source(Source::Lrclib));
    player(&mut l, false, true);
    give(&mut l, from(Source::Lrclib, false));
    for (seen, moves, there) in [
        (Seen::Always, false, true),
        (Seen::Moving, false, false),
        (Seen::Moving, true, true),
        (Seen::Never, true, false),
        (Seen::Never, false, false),
    ] {
        set(&mut l, Set::Player(seen));
        mouse(&mut l, moves);
        assert_eq!(has(&l, "lyrics-from"), there, "{seen:?} {moves}");
    }
    click(&mut l, "cinema-fullscreen");
    l.wait(1500);
    assert!(has(&l, "lyrics-from"), "in the window the player is always there");
}

#[test]
fn the_cover_stands_where_it_is_told_in_full_screen_only() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    player(&mut l, false, true);
    let usual = at(&l, "lyrics-cover").unwrap();
    click(&mut l, "cinema-options");
    l.wait(400);
    choose(&mut l, "stage-cover-beside:right");
    choose(&mut l, "stage-cover-height:bottom");
    click(&mut l, "cinema-options");
    l.wait(400);
    let (cover, line) = (at(&l, "lyrics-cover").unwrap(), at(&l, "lyrics-active-line").unwrap());
    assert!(cover[0] > 720. && line[0] + line[2] <= cover[0] && cover[1] > usual[1], "{cover:?} {line:?}");
    let title = at(&l, "lyrics-title").unwrap();
    assert!(title[0] >= cover[0] - 1. && title[1] >= cover[1] + cover[3], "the names go with it: {title:?}");
    click(&mut l, "cinema-fullscreen");
    l.wait(1500);
    assert!(at(&l, "lyrics-cover").unwrap()[0] < 300., "in the window it stays on the left");

    let mut l = lab(1440, 900);
    turn(&mut l, true);
    l.event(Event::Queue(fake::queue(0, 3, 0)));
    play_at(&mut l, 10_500, false);
    click(&mut l, "fullscreen-mode-button");
    l.wait(1500);
    let usual = at(&l, "cinema-cover").unwrap();
    assert!((usual[0] + usual[2] / 2. - 720.).abs() < 2.);
    set(&mut l, Set::Next(Next::Always));
    for player in [Seen::Always, Seen::Never] {
        set(&mut l, Set::Player(player));
        for align in [Align::Left, Align::Center, Align::Right] {
            set(&mut l, Set::CoverAlone(align));
            let tops = [Height::Top, Height::Middle, Height::Bottom].map(|height| {
                set(&mut l, Set::CoverHeight(height));
                l.wait(600);
                let place = format!("{player:?} {align:?} {height:?}");
                let (cover, next) = (at(&l, "cinema-cover").unwrap(), at(&l, "cinema-next").expect(&place));
                let middle = cover[0] + cover[2] / 2.;
                let side = if (middle - 720.).abs() < 2. {
                    Align::Center
                } else if middle < 720. {
                    Align::Left
                } else {
                    Align::Right
                };
                assert_eq!(side, align, "{place}");
                let apart =
                    next[0] + next[2] <= cover[0] || cover[0] + cover[2] <= next[0] || next[1] + next[3] <= cover[1];
                assert!(apart, "{place}: {next:?} on {cover:?}");
                let videos = has(&l, "npv-related") && height == Height::Bottom;
                assert!(!videos, "{place}: they are further down");
                cover[1]
            });
            assert!(tops[0] < tops[1] && tops[1] < tops[2], "{player:?} {align:?}: {tops:?}");
        }
    }
}

#[test]
fn a_source_can_be_changed_when_there_are_no_lyrics() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    player(&mut l, false, false);
    l.seed_lyrics(song(), Err(gravify_state::Failure::NotFound));
    l.wait(1000);
    if has(&l, "lyrics-page") {
        over_the_lines(&mut l);
        assert!(has(&l, "lyrics-source") && !has(&l, "lyrics-mode"));
    }
    click(&mut l, "cinema-options");
    l.wait(400);
    choose(&mut l, "lyrics-source:lrclib");
    assert_eq!(l.app().lyrics_source(), Source::Lrclib);
}

#[test]
fn word_by_word_starts_with_lrclib_and_rests_while_the_extension_is_on() {
    let mut l = lab(1440, 900);
    let word_by_word = |on| Action::Set(Setting::Switch(gravify_state::settings::Switch::WordByWord, on));
    l.act(word_by_word(true));
    turn(&mut l, true);
    assert_eq!((l.app().lyrics_source(), l.app().lyrics_mode()), (Source::Lrclib, Mode::Karaoke));
    l.act(word_by_word(false));
    assert!(l.app().settings.lyrics_words, "the extension decides now");
    turn(&mut l, false);
    l.act(word_by_word(false));
    assert!(!l.app().settings.lyrics_words);
    turn(&mut l, true);
    assert_eq!(l.app().lyrics_source(), Source::Lrclib, "what was chosen stays");
}

/// Beside the lines, where nothing but the background is.
fn ground(l: &mut Lab) -> Vec<[u8; 3]> {
    let pixels = l.pixels();
    let at = |x: usize, y: usize| <[u8; 3]>::try_from(&pixels[(y * 1440 + x) * 4..][..3]).unwrap();
    (0..12).map(|i| at(1300 + i * 8, 200 + i * 45)).collect()
}

#[test]
fn the_background_is_the_chosen_one_in_full_screen_only() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    set(&mut l, Set::Background(Background::Solid));
    set(&mut l, Set::Color(RgbColor::new(20, 40, 60)));
    player(&mut l, false, false);
    assert!(!has(&l, "lyrics-color"), "not in the window");
    click(&mut l, "cinema-fullscreen");
    l.wait(1500);
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|i| a[i].abs_diff(b[i]) <= 2);
    let seen = ground(&mut l);
    assert!(seen.iter().all(|c| near(*c, [20, 40, 60])), "{seen:?}");
    set(&mut l, Set::Color(RgbColor::new(255, 255, 255)));
    let seen = ground(&mut l);
    assert!(seen.iter().all(|c| c[0] < 125), "white lines could not be read: {seen:?}");

    set(&mut l, Set::Background(Background::Colors));
    let usual = ground(&mut l);
    set(&mut l, Set::Background(Background::Cover));
    l.wait(2500);
    assert!(has(&l, "lyrics-picture"));
    let cover = ground(&mut l);
    assert_ne!(cover, usual);
    set(&mut l, Set::Brightness(20));
    l.wait(300);
    let sum = |of: &[[u8; 3]]| of.iter().flatten().map(|b| u32::from(*b)).sum::<u32>();
    let dark = ground(&mut l);
    assert!(sum(&dark) * 2 < sum(&cover), "{dark:?} {cover:?}");

    set(&mut l, Set::Background(Background::Artist));
    l.wait(2500);
    assert!(has(&l, "lyrics-picture"), "gravify loads the artist of the song by itself");
    assert_ne!(ground(&mut l), dark);
    let mut report = fake::playing();
    let now = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
    let PlaylistItemContent::Track(track) = &mut now.item else { panic!("a song plays") };
    track.artists = Vec::new().into();
    (report.position_ms, report.is_playing) = (10_500, false);
    l.event(Event::Player(Box::new(report)));
    l.wait(1500);
    assert!(!has(&l, "lyrics-picture") && ground(&mut l) == usual, "a song without a picture of its artist");
    set(&mut l, Set::Background(Background::Colors));
    l.wait(100);
    assert_eq!(ground(&mut l), usual);
}

#[test]
fn a_color_is_picked_or_typed_and_a_reset_brings_everything_back() {
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    let first = stage(&l).clone();
    player(&mut l, false, true);
    set(&mut l, Set::Offset(song(), 300));
    set(&mut l, Set::Size(120));
    click(&mut l, "cinema-options");
    l.wait(600);
    choose(&mut l, "stage-background:solid");
    choose(&mut l, "stage-color:4a1f2d");
    assert_eq!(stage(&l).color.0.to_u32(), 0x4a1f2d);
    choose(&mut l, "stage-hex");
    l.step(&Step::Key("ctrl+a".into())).unwrap();
    l.step(&Step::Type("#10305".into())).unwrap();
    l.wait(50);
    assert_eq!(stage(&l).color.0.to_u32(), 0x4a1f2d, "not a color yet");
    l.step(&Step::Type("0".into())).unwrap();
    l.wait(50);
    assert_eq!(stage(&l).color.0.to_u32(), 0x103050);
    choose(&mut l, "stage-background:cover");
    choose(&mut l, "stage-blur-less");
    choose(&mut l, "stage-brightness-more");
    assert_eq!((stage(&l).blur(), stage(&l).brightness()), (first.blur() - 10, first.brightness() + 10));
    choose(&mut l, "stage-start");
    assert!(stage(&l).start);
    choose(&mut l, "stage-reset");
    assert_eq!(l.app().lyrics_offset(&song()), 300, "what was set for a song stays");
    set(&mut l, Set::Offset(song(), 0));
    assert_eq!(*stage(&l), first);
}

#[test]
fn full_screen_opens_by_itself_with_the_first_song_only_when_it_is_told() {
    for (on, start) in [(true, true), (true, false), (false, true)] {
        let mut l = Lab::new(&Setup { playing: false, ..Default::default() }).unwrap();
        turn(&mut l, true);
        set(&mut l, Set::Start(start));
        turn(&mut l, on);
        l.wait(300);
        assert!(!has(&l, "fullscreen-player"), "there is nothing to show");
        play_at(&mut l, 0, false);
        l.wait(1500);
        assert_eq!(has(&l, "fullscreen-player"), on && start, "{on} {start}");
        if on && start {
            l.step(&Step::Key("Escape".into())).unwrap();
            l.wait(1500);
            play_at(&mut l, 1000, false);
            l.wait(1500);
            assert!(!has(&l, "fullscreen-player"), "once is enough");
        }
    }
}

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
    let mut l = lab(900, 1400);
    turn(&mut l, true);
    for one in [Set::Below(true), Set::Align(Align::Center), Set::Mode(Mode::Karaoke)] {
        set(&mut l, one);
    }
    player(&mut l, false, true);
    l.step(&Step::Hover(Target::At(450., 1000.))).unwrap();
    l.wait(400);
    save(&mut l, "tall");
    for (name, lyrics_first, (width, height)) in
        [("bare", true, (1440, 900)), ("bare-cover", false, (1440, 900)), ("bare-tall", true, (900, 1400))]
    {
        let mut l = lab(width, height);
        turn(&mut l, true);
        for one in [
            Set::Below(true),
            Set::Player(Seen::Never),
            Set::Buttons(Seen::Never),
            Set::Album(Album::Date),
            Set::Short(Short { title: true, album: true, next: true }),
            Set::Clock(true),
            Set::Next(Next::Always),
        ] {
            set(&mut l, one);
        }
        give(&mut l, lyrics(true));
        l.event(Event::Queue(fake::queue(0, 3, 0)));
        play_at(&mut l, 10_500, false);
        if lyrics_first {
            click(&mut l, "lyrics-button");
            l.wait(900);
        }
        click(&mut l, "fullscreen-mode-button");
        l.step(&Step::Hover(Target::At(2., 300.))).unwrap();
        l.wait(2500);
        save(&mut l, name);
    }
    let mut l = lab(1440, 900);
    turn(&mut l, true);
    let track = fake::playing().playing.unwrap().item.as_track().cloned().unwrap();
    l.act(Action::Want(Query::Artist(track.artists[0].uri.clone())));
    player(&mut l, true, true);
    for (name, one) in [("ground-cover", Background::Cover), ("ground-artist", Background::Artist)] {
        set(&mut l, Set::Background(one));
        l.wait(2500);
        save(&mut l, name);
    }
    set(&mut l, Set::CoverRight(true));
    set(&mut l, Set::CoverHeight(Height::Bottom));
    l.wait(300);
    save(&mut l, "cover-right");
    set(&mut l, Set::Lyrics(Shows::Off));
    set(&mut l, Set::CoverAlone(Align::Left));
    l.wait(1500);
    save(&mut l, "cover-left");
    set(&mut l, Set::Lyrics(Shows::On));
    set(&mut l, Set::CoverRight(false));
    set(&mut l, Set::CoverHeight(Height::Middle));
    l.wait(1500);
    set(&mut l, Set::Source(Source::Lrclib));
    give(&mut l, lyrics(false));
    over_the_lines(&mut l);
    save(&mut l, "source-note");
    click(&mut l, "lyrics-source");
    l.wait(600);
    save(&mut l, "source");
    l.step(&Step::Key("Escape".into())).unwrap();
    set(&mut l, Set::Background(Background::Solid));
    click(&mut l, "cinema-options");
    l.wait(600);
    show(&mut l, "stage-reset");
    show(&mut l, "stage-background:solid");
    save(&mut l, "ground-solid");
}
