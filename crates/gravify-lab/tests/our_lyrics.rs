//! Our place for lyrics: how it opens, what it follows, and that it rests. All lyrics here are invented.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::{ImageSet, LyricLine, LyricSyllable, Lyrics, LyricsSyncType, PlaylistItemContent, Uri};
use gravify_state::builtin::{BuiltIn, Change, StageSet};
use gravify_state::{Action, Answer, Device, Effect, Event, Failure, RightPanel, Setting};
use rust_glass::input::{Event as Input, Key};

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
fn shown(l: &Lab, name: &str) -> bool {
    at(l, name).is_some()
}
fn click(l: &mut Lab, target: &str) {
    l.step(&Step::Click(name(target))).unwrap();
}
fn play_at(l: &mut Lab, ms: u64, playing: bool) {
    let mut report = fake::playing();
    (report.position_ms, report.is_playing) = (ms, playing);
    l.event(Event::Player(Box::new(report)));
}
fn song() -> Uri {
    fake::playing().playing.unwrap().item.uri().clone()
}
fn line(start_ms: u64, words: &str) -> LyricLine {
    LyricLine { start_ms, words: words.into(), ..Default::default() }
}
fn synced(lines: Vec<LyricLine>) -> Lyrics {
    let name = Some("Paper Boat Press".into());
    Lyrics { sync_type: LyricsSyncType::LineSynced, lines, provider_display_name: name, ..Default::default() }
}
/// A line every four seconds from the second one on.
fn every_four(words: &[&str]) -> Lyrics {
    synced((0..40).map(|i| line(2000 + i * 4000, words[i as usize % words.len()])).collect())
}
/// Each word lasts as long as it is written, the last one is held.
fn with_words(lines: &[(u64, &str)]) -> Lyrics {
    let sung = |&(start, words): &(u64, &str)| {
        let mut at = start;
        let mut byte = 0;
        let mut syllables = Vec::new();
        for word in words.split_inclusive(' ') {
            let last = byte + word.len() == words.len();
            let time = if last { 1600 } else { 120 + word.chars().count() as u64 * 60 };
            syllables.push(LyricSyllable { start_byte: byte, start_ms: at, end_ms: Some(at + time) });
            (at, byte) = (at + time, byte + word.len());
        }
        LyricLine { end_ms: Some(at), syllables, ..line(start, words) }
    };
    Lyrics { sync_type: LyricsSyncType::SyllableSynced, ..synced(lines.iter().map(sung).collect()) }
}

const BOATS: [&str; 6] = [
    "Paper boats on the harbor wall",
    "Every window keeps a lamp",
    "We wrote our names in chalk and rain",
    "Hold the line until the morning comes",
    "Nobody told the tide to wait",
    "Carry me home, carry me slow, over the bridge where the streetlights go, and leave all the maps in the snow",
];
const ARABIC: [&str; 3] = ["قوارب من ورق على الماء", "كل نافذة تحمل ضوءا صغيرا", "سنعود قبل أن ينتهي الليل"];
const JAPANESE: [&str; 3] =
    ["紙の船が港を出ていく", "窓の灯りをひとつずつ数えながら、僕たちは長い橋を渡って帰る", "朝が来るまでここにいて"];
const KOREAN: [&str; 3] =
    ["종이배가 항구를 떠나네", "창가의 불빛을 하나씩 세어 보며 우리는 긴 다리를 건너 돌아간다", "아침이 올 때까지"];

fn give(l: &mut Lab, lyrics: Lyrics) {
    l.seed_lyrics(song(), Ok(Answer::Lyrics(lyrics)));
}
/// The big surface with these lyrics.
fn open(l: &mut Lab, lyrics: Lyrics, ms: u64, playing: bool) {
    give(l, lyrics);
    play_at(l, ms, playing);
    click(l, "lyrics-button");
    l.wait(900);
}

/// The middle of the sung line, as a part of the height of the place for lines.
fn focus(l: &Lab) -> f32 {
    let line = at(l, "lyrics-active-line").expect("the sung line is in view");
    let room = at(l, "lyrics-page").unwrap();
    (line[1] + line[3] / 2. - room[1]) / room[3]
}

fn apart(l: &Lab, what: &str) {
    let mut lines = all(l, "lyrics-line");
    lines.sort_by(|a, b| a[1].total_cmp(&b[1]));
    for pair in lines.windows(2) {
        assert!(pair[0][1] + pair[0][3] <= pair[1][1] + 0.5, "{what}: {pair:?} overlap");
    }
}

#[test]
fn the_cover_flies_there_and_back_and_can_turn_round() {
    let mut l = lab(1440, 900);
    give(&mut l, every_four(&BOATS));
    let bar = at(&l, "cover-art-container").unwrap();
    click(&mut l, "lyrics-button");
    assert!(shown(&l, "main-view"), "the page is there until it is covered");
    let mut seen = vec![at(&l, "cover-flight").expect("the cover is on its way")];
    // Every frame is looked at, the one in which it turns round too.
    let mut fly = |l: &mut Lab, frames: usize, key: Option<Key>| {
        for i in 0..frames {
            l.frame(&key.filter(|_| i == 0).map(Input::Key).into_iter().collect::<Vec<_>>());
            if let Some(cover) = at(l, "cover-flight") {
                let last = seen.last().unwrap();
                let step = (cover[0] - last[0]).abs().max((cover[1] - last[1]).abs()).max((cover[2] - last[2]).abs());
                assert!(step < 90., "a jump of {step}");
                seen.push(cover);
            }
        }
        seen.last().copied().unwrap()
    };
    assert!(shown(&l, "cover-art-away"), "its place in the bar shows the way back");
    let there = fly(&mut l, 4, None);
    assert!(there[2] > bar[2] + 10. && there[1] < bar[1]);
    // Back before it arrived.
    let back = fly(&mut l, 60, Some(Key::Escape));
    assert!((back[2] - bar[2]).abs() < 12., "it lands where it came from: {back:?}");
    assert!(!shown(&l, "cover-flight") && !shown(&l, "cover-art-away") && !shown(&l, "cinema-player"));

    click(&mut l, "lyrics-button");
    l.wait(1200);
    assert!(!shown(&l, "main-view") && !shown(&l, "cover-flight"), "nothing is drawn below or twice");
    let cover = at(&l, "lyrics-cover").unwrap();
    assert!(cover[2] > 200.);
    // Alone in the middle, and beside the lines again.
    click(&mut l, "cinema-artwork");
    l.wait(1200);
    let alone = at(&l, "cinema-cover").unwrap();
    assert!(alone[2] > cover[2] && alone[0] > cover[0] && !shown(&l, "lyrics-line"));
    click(&mut l, "cinema-lyrics");
    l.wait(1200);
    assert_eq!(at(&l, "lyrics-cover"), Some(cover));
    // The place in the bar brings it back.
    click(&mut l, "cover-art-button");
    l.wait(1200);
    assert!(!shown(&l, "cinema-player") && shown(&l, "main-view"));
}

/// The surface and the cover are one movement: the cover never flies over the page below it.
#[test]
fn the_cover_flies_on_the_surface_from_whatever_button() {
    for button in ["lyrics-button", "fullscreen-mode-button"] {
        let mut l = lab(1440, 900);
        give(&mut l, every_four(&BOATS));
        let bar = at(&l, "cover-art-container").unwrap();
        click(&mut l, button);
        let mut ways = [0; 2];
        for (way, frames) in ways.iter_mut().enumerate() {
            if way == 1 {
                l.wait(1200);
                l.frame(&[Input::Key(Key::Escape)]);
                l.frame(&[]);
            }
            while let (Some([x, y, w, h]), Some(ground)) = (at(&l, "cover-flight"), at(&l, "cinema-ground")) {
                *frames += 1;
                // The part in the bar has not left yet.
                let bottom = (y + h).min(bar[1] - 9.);
                assert!(
                    y >= bottom || ground[0] <= x + 1. && ground[1] <= y + 1. && ground[0] + ground[2] >= x + w - 1.,
                    "{button}, frame {frames} of way {way}: {x} {y} {w} on {ground:?}"
                );
                l.frame(&[]);
            }
        }
        assert!(ways.iter().all(|n| *n > 8), "{button}: {ways:?}");
    }
}

#[test]
fn the_cover_is_never_missing_on_its_way() {
    let mut l = lab(1440, 900);
    let mut report = fake::playing();
    let mut item = (*report.playing.clone().unwrap()).clone();
    let PlaylistItemContent::Track(track) = &mut item.item else { panic!() };
    // Real addresses say which ones are sizes of the same picture.
    let source = |(size, px)| {
        let address = format!("https://i.scdn.co/image/ab67616d0000{size}0123456789abcdef01234567");
        gravify_model::Image::new(address, Some(px), Some(px))
    };
    track.images = ImageSet::from_vec([("4851", 64), ("1e02", 300), ("b273", 640)].map(source).to_vec());
    report.playing = Some(std::sync::Arc::new(item));
    l.event(Event::Player(Box::new(report)));
    give(&mut l, every_four(&BOATS));
    l.wait(500);
    let flying = |l: &Lab| {
        let way = at(l, "cover-flight");
        assert!(way.is_none_or(|a| !all(l, "picture-missing").contains(&a)), "the small one stands in");
        way.is_some()
    };
    click(&mut l, "lyrics-button");
    assert!(flying(&l));
    while flying(&l) {
        l.wait(16);
    }
    let there = at(&l, "lyrics-cover").unwrap();
    assert!(!all(&l, "picture-missing").contains(&there), "nor does it flash where it lands");
}

#[test]
fn without_motion_it_is_simply_there() {
    let mut l = lab(1440, 900);
    l.reduce_motion(true);
    give(&mut l, every_four(&BOATS));
    click(&mut l, "lyrics-button");
    assert!(shown(&l, "lyrics-cover") && shown(&l, "lyrics-line") && !shown(&l, "cover-flight"));
    assert!(!shown(&l, "main-view"));
    click(&mut l, "lyrics-button");
    assert!(!shown(&l, "cinema-player") && shown(&l, "main-view"));
}

#[test]
fn the_sung_line_has_its_place_in_every_script_and_size() {
    for (w, h) in [(800, 600), (1440, 900), (2560, 1440)] {
        for (script, words) in
            [("latin", &BOATS[..]), ("arabic", &ARABIC[..]), ("japanese", &JAPANESE[..]), ("korean", &KOREAN[..])]
        {
            let mut l = lab(w, h);
            let lyrics = Lyrics { is_rtl: script == "arabic", ..every_four(words) };
            open(&mut l, lyrics, 43_000, false);
            assert!((focus(&l) - 0.4).abs() < 0.02, "{script} {w}x{h}: {}", focus(&l));
            apart(&l, script);
            assert!(all(&l, "lyrics-line").len() >= 4, "{script} {w}x{h}");
            // Around a change nothing overlaps either.
            play_at(&mut l, 45_500, true);
            for _ in 0..60 {
                l.wait(16);
                apart(&l, script);
            }
        }
    }
}

/// Two letters of Arabic overlap where they join. Ink that lets the ground through is brighter there.
#[test]
fn letters_that_join_are_drawn_in_solid_ink() {
    let mut l = lab(1440, 900);
    open(&mut l, Lyrics { is_rtl: true, ..every_four(&ARABIC) }, 42_500, false);
    let texts = l.painted().iter().filter_map(|m| match &m.what {
        rust_glass::paint::Painted::Text(words) if ARABIC.contains(&words.as_ref()) => Some(m.alpha),
        _ => None,
    });
    let texts: Vec<_> = texts.collect();
    assert!(texts.len() >= 4 && texts.iter().all(|a| *a > 0.99), "{texts:?}");
}

#[test]
fn it_follows_every_jump() {
    let mut l = lab(1440, 900);
    open(&mut l, every_four(&BOATS), 100_000, true);
    assert!((focus(&l) - 0.4).abs() < 0.02);
    play_at(&mut l, 30_500, true);
    l.wait(900);
    assert!((focus(&l) - 0.4).abs() < 0.02, "backwards");
    play_at(&mut l, 0, true);
    l.wait(900);
    assert!(!shown(&l, "lyrics-active-line"), "nothing is sung yet");
    assert!(shown(&l, "lyrics-line"), "the beginning is in view");
    // Another song has other lines at once.
    let mut report = fake::playing();
    let mut item = (*report.playing.clone().unwrap()).clone();
    let PlaylistItemContent::Track(track) = &mut item.item else { panic!() };
    track.uri = Uri::track("0000000000000000000009");
    report.playing = Some(std::sync::Arc::new(item));
    (report.position_ms, report.is_playing) = (50_000, true);
    l.event(Event::Player(Box::new(report)));
    l.wait(1000);
    assert!((focus(&l) - 0.4).abs() < 0.02, "the next song");
}

#[test]
fn the_wheel_holds_the_lines_for_a_while() {
    let mut l = lab(1440, 900);
    open(&mut l, every_four(&BOATS), 42_500, false);
    l.step(&Step::Hover(name("lyrics-line"))).unwrap();
    for _ in 0..6 {
        l.step(&Step::Wheel(3.)).unwrap();
    }
    l.wait(500);
    assert!(!shown(&l, "lyrics-active-line") && shown(&l, "Sync"), "it stays where the wheel left it");
    l.wait(4500);
    assert!((focus(&l) - 0.4).abs() < 0.02, "and comes back by itself");
    l.step(&Step::Wheel(18.)).unwrap();
    l.wait(500);
    click(&mut l, "Sync");
    l.wait(900);
    assert!((focus(&l) - 0.4).abs() < 0.02, "or at once");
    // The buttons above stand over the right edge, where the scroll bar is.
    click(&mut l, "cinema-fullscreen");
    l.wait(900);
    assert!((focus(&l) - 0.4).abs() < 0.02, "a press on a button moves nothing");
    l.step(&Step::Carry(Target::At(1363., 300.), Target::At(1363., 600.))).unwrap();
    l.wait(100);
    assert!(!shown(&l, "lyrics-active-line"), "a hand on the bar does");
    l.wait(4500);
    assert!(!shown(&l, "lyrics-active-line"), "for as long as it is there");
    l.step(&Step::Release).unwrap();
    l.wait(5000);
    assert!((focus(&l) - 0.4).abs() < 0.02);
}

#[test]
fn a_click_goes_to_the_line_and_a_right_click_copies() {
    let mut l = lab(1440, 900);
    let mut lyrics = every_four(&BOATS);
    lyrics.lines[12].words = "♪".into();
    open(&mut l, lyrics, 42_500, false);
    // The line that is sung is the eleventh, number 10. A pause follows the next one.
    let lines = all(&l, "lyrics-line");
    let now = at(&l, "lyrics-active-line").unwrap();
    let below = lines.iter().position(|a| a[1] > now[1]).unwrap();
    l.step(&Step::RightClick(name(&format!("lyrics-line#{below}")))).unwrap();
    click(&mut l, "menu-item: Copy verse");
    let copied = l.effects().iter().find_map(|e| if let Effect::Copy(text) = e { Some(text.clone()) } else { None });
    let copied = copied.expect("something was copied");
    assert_eq!(copied.lines().count(), 12, "the verse ends at the pause: {copied}");
    assert!(copied.ends_with(BOATS[11 % 6]));
    click(&mut l, &format!("lyrics-line#{below}"));
    let effects = format!("{:?}", l.effects());
    assert!(effects.contains("SeekTo(46000)") && effects.contains("Resume"), "{effects}");
}

#[test]
fn a_pause_is_a_line_that_fills() {
    let mut l = lab(1440, 900);
    let mut lyrics = every_four(&BOATS);
    lyrics.lines.retain(|l| !(20_000..36_000).contains(&l.start_ms));
    lyrics.lines.insert(5, line(20_000, "♪"));
    open(&mut l, lyrics, 24_000, true);
    assert!(shown(&l, "lyrics-pause") && (focus(&l) - 0.4).abs() < 0.02);
    assert!(l.next_frame().is_some_and(|t| t <= 0.04));
    play_at(&mut l, 39_000, false);
    l.wait(900);
    assert!(!shown(&l, "lyrics-pause"));
}

#[test]
fn nothing_is_drawn_while_nothing_moves() {
    let mut l = lab(1440, 900);
    open(&mut l, every_four(&BOATS), 42_500, false);
    l.wait(2000);
    assert_eq!(l.next_frame(), None, "paused");
    // Between two lines only the progress of the song moves, on whole steps of its own.
    l.loudness(None);
    play_at(&mut l, 42_500, true);
    l.wait(1200);
    assert!(l.next_frame().is_some_and(|t| t > 0.05), "{:?}", l.next_frame());
    // The light listens, so it is drawn 10 times per second.
    l.loudness(Some(0.8));
    l.wait(100);
    assert!(l.next_frame().is_some_and(|t| t <= 0.1));
    l.loudness(None);
    let devices = [Device { name: "Kitchen".into(), active: true, ..Default::default() }];
    l.event(Event::Devices(devices.into()));
    l.wait(1000);
    assert!(l.next_frame().is_some_and(|t| t > 0.05), "somebody else plays: {:?}", l.next_frame());
}

#[test]
fn words_light_up_only_where_the_source_has_their_times() {
    let mut l = lab(1440, 900);
    let lines = [(2000, "Paper boats on the harbor wall"), (9000, "Every window keeps a lamp"), (20_000, "Hold on")];
    open(&mut l, with_words(&lines), 2300, true);
    assert_eq!(l.next_frame(), Some(0.), "a word is lighting up");
    play_at(&mut l, 14_000, true);
    l.wait(700);
    assert!(l.next_frame().is_some_and(|t| t > 0.02), "the line is over, the pause fills");
    // The same lines without times for words light up at once.
    let mut l = lab(1440, 900);
    open(&mut l, synced(lines.iter().map(|(at, w)| line(*at, w)).collect()), 2300, true);
    assert!(l.next_frame().is_some_and(|t| t > 0.05), "{:?}", l.next_frame());
}

#[test]
fn what_cannot_be_sung_is_said() {
    let unsynced = Lyrics { sync_type: LyricsSyncType::Unsynced, ..every_four(&BOATS) };
    let notes = synced(vec![line(0, "♪"), line(9000, "")]);
    for (answer, mark) in [
        (Ok(Answer::Lyrics(unsynced)), "lyrics-unsynced"),
        (Ok(Answer::Lyrics(notes)), "lyrics-instrumental"),
        (Err(Failure::NotFound), "lyrics-unavailable"),
        (Err(Failure::Offline), "lyrics-error"),
    ] {
        let mut l = Lab::new(&Setup { page: "/lyrics".into(), ..Default::default() }).unwrap();
        l.seed_lyrics(song(), answer);
        play_at(&mut l, 42_500, false);
        l.wait(100);
        assert!(shown(&l, mark), "{mark}");
        assert!(!shown(&l, "lyrics-active-line"), "{mark}");
        // The app asks once after its start which songs are in playlists.
        l.wait(3000);
        assert_eq!(l.next_frame(), None, "{mark}");
    }
}

#[test]
fn the_card_and_the_miniplayer_follow_too() {
    let mut l = Lab::new(&Setup { right: Some(RightPanel::NowPlaying), height: 1200, ..Default::default() }).unwrap();
    give(&mut l, every_four(&BOATS));
    play_at(&mut l, 42_500, false);
    l.wait(500);
    let card = at(&l, "lyrics-npv-section").unwrap();
    let line = at(&l, "lyrics-active-line").expect("the small card shows what is sung");
    assert!(line[1] > card[1] && line[1] + line[3] < card[1] + card[3]);
    let inside = |l: &Lab, card: [f32; 4]| {
        let lines = l.outcome().elements.into_iter().filter(|e| e.name == "lyrics-line");
        lines.map(|e| e.visible).all(|v| v[3] <= 0. || v[1] >= card[1] && v[1] + v[3] <= card[1] + card[3] + 0.5)
    };
    assert!(inside(&l, card), "no line leaves the card");
    l.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
    click(&mut l, "Show more");
    l.wait(600);
    let large = at(&l, "lyrics-npv-section").unwrap();
    assert!(large[3] > card[3] + 100.);
    l.step(&Step::Hover(name("lyrics-active-line"))).unwrap();
    click(&mut l, "Open in cinema mode");
    l.wait(1000);
    assert!(shown(&l, "lyrics-cover") && (focus(&l) - 0.4).abs() < 0.02);

    let mini = Setup { page: "/miniplayer/lyrics".into(), width: 300, height: 300, ..Default::default() };
    let l = Lab::new(&mini).unwrap();
    assert!(shown(&l, "lyrics-active-line"));
}

/// The song is at its first or its last lines, and half of the card was empty.
#[test]
fn the_lines_fill_the_card_from_the_first_to_the_last() {
    let mut l = Lab::new(&Setup { right: Some(RightPanel::NowPlaying), height: 1200, ..Default::default() }).unwrap();
    give(&mut l, every_four(&BOATS));
    let room = |l: &Lab| at(l, "lyrics-npv-section").unwrap();
    for ms in [0, 2_500] {
        play_at(&mut l, ms, false);
        l.wait(500);
        let first = all(&l, "lyrics-line").into_iter().map(|a| a[1]).fold(f32::MAX, f32::min);
        assert!((first - room(&l)[1] - 54.).abs() < 12., "{ms}: {}", first - room(&l)[1]);
    }
    l.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
    click(&mut l, "Show more");
    play_at(&mut l, 2_500, false);
    l.wait(900);
    let first = all(&l, "lyrics-line").into_iter().map(|a| a[1]).fold(f32::MAX, f32::min);
    assert!((first - room(&l)[1] - 54.).abs() < 12., "{}", first - room(&l)[1]);
    for ms in [147_000, 159_000, 165_000] {
        play_at(&mut l, ms, false);
        l.wait(900);
        let (card, last) = (room(&l), at(&l, "lyrics-provider").expect("who provided them"));
        let empty = card[1] + card[3] - last[1] - last[3];
        assert!((empty - 16.).abs() < 2., "{ms}: {empty} are empty below the lines");
        assert!(at(&l, "lyrics-active-line").is_some());
    }
}

/// Below a line of two rows nothing was left of the next one.
#[test]
fn a_closed_card_shows_the_next_line_too() {
    let mut l = Lab::new(&Setup { right: Some(RightPanel::NowPlaying), height: 1200, ..Default::default() }).unwrap();
    give(&mut l, every_four(&BOATS));
    for i in 1..7 {
        play_at(&mut l, 2500 + i * 4000, false);
        l.wait(900);
        let card = at(&l, "lyrics-npv-section").unwrap();
        let sung = at(&l, "lyrics-active-line").unwrap();
        assert!((sung[1] - card[1] - 54.).abs() < 2., "{i}: the sung line is the first");
        let next = all(&l, "lyrics-line").into_iter().find(|a| a[1] > sung[1] + 1.).expect("the next line");
        let rows = (sung[3] / 26.).round();
        assert!(rows > 3. || next[1] + 20. < card[1] + card[3] - 24., "{i}: it is lost in the fade");
    }
    play_at(&mut l, 160_000, false);
    l.wait(900);
    let (card, sung) = (at(&l, "lyrics-npv-section").unwrap(), at(&l, "lyrics-active-line").unwrap());
    let empty = card[1] + card[3] - sung[1] - sung[3];
    assert!((empty - 16.).abs() < 3., "{empty} are empty below the last line");
}

#[test]
fn the_look_of_the_official_client_is_one_switch_away() {
    let mut l = lab(1440, 900);
    l.classic_lyrics();
    click(&mut l, "lyrics-button");
    assert!(shown(&l, "cinema-player") && shown(&l, "lyrics-line"));
    assert!(!shown(&l, "lyrics-room") && !shown(&l, "cover-art-away") && !shown(&l, "cover-flight"));
    let app = l.app();
    assert!(!app.settings.lyrics_words, "nobody else learns what is played unless the user wants it");
}

/// Writes what the place looks like to `%LOCALAPPDATA%\GravifyLab\native\own-lyrics`.
#[test]
#[ignore = "writes pictures"]
fn pictures() {
    let dir = std::path::Path::new(&std::env::var("LOCALAPPDATA").unwrap()).join("GravifyLab/native/own-lyrics");
    std::fs::create_dir_all(&dir).unwrap();
    let save = |l: &mut Lab, name: &str| std::fs::write(dir.join(format!("{name}.png")), l.png().unwrap()).unwrap();
    for (w, h) in [(800, 600), (1440, 900), (2560, 1440)] {
        let mut l = lab(w, h);
        open(&mut l, every_four(&BOATS), 42_500, false);
        save(&mut l, &format!("stage-{w}"));
    }
    let mut l = lab(1440, 900);
    give(&mut l, every_four(&BOATS));
    play_at(&mut l, 42_500, false);
    click(&mut l, "lyrics-button");
    for i in 0..5 {
        save(&mut l, &format!("way-{i}"));
        l.wait(66);
    }
    for (script, words) in [("arabic", ARABIC), ("japanese", JAPANESE), ("korean", KOREAN)] {
        let mut l = lab(1440, 900);
        open(&mut l, Lyrics { is_rtl: script == "arabic", ..every_four(&words) }, 42_500, false);
        save(&mut l, script);
    }
    // Narrow: beside the library in the smallest window, and beside the queue.
    let mut l = Lab::new(&Setup { page: "/lyrics".into(), width: 800, height: 600, ..Default::default() }).unwrap();
    give(&mut l, every_four(&BOATS));
    play_at(&mut l, 42_500, false);
    l.wait(900);
    save(&mut l, "narrow-page");
    let queue = Setup { right: Some(RightPanel::Queue), width: 900, height: 600, ..Default::default() };
    let mut l = Lab::new(&queue).unwrap();
    open(&mut l, every_four(&BOATS), 42_500, false);
    save(&mut l, "narrow-stage");
    let mut l = lab(1440, 900);
    let lines = with_words(&[(2000, ARABIC[0]), (6000, ARABIC[1]), (12_000, ARABIC[2])]);
    open(&mut l, Lyrics { is_rtl: true, ..lines }, 6900, false);
    save(&mut l, "arabic-words");
    let mut l = lab(1440, 900);
    let lines = [
        (2000, "Paper boats on the harbor wall"),
        (6000, "Every window keeps a lamp"),
        (9000, "Hold the line until morning"),
        (22_000, "Nobody told the tide"),
    ];
    open(&mut l, with_words(&lines), 6900, false);
    save(&mut l, "words");
    play_at(&mut l, 11_200, false);
    l.wait(900);
    save(&mut l, "words-held");
    play_at(&mut l, 18_000, false);
    l.wait(900);
    save(&mut l, "pause");
    click(&mut l, "cinema-fullscreen");
    l.wait(900);
    save(&mut l, "fullscreen");
    click(&mut l, "cinema-artwork");
    l.wait(150);
    save(&mut l, "glide");
    l.wait(900);
    save(&mut l, "artwork");
    let mut l = Lab::new(&Setup { right: Some(RightPanel::NowPlaying), height: 1200, ..Default::default() }).unwrap();
    give(&mut l, every_four(&BOATS));
    play_at(&mut l, 42_500, false);
    l.wait(500);
    save(&mut l, "card");
    let times = [0, 2_500, 22_500, 26_500, 163_000];
    for ms in times {
        play_at(&mut l, ms, false);
        l.wait(900);
        save(&mut l, &format!("card-closed-{ms}"));
    }
    l.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
    click(&mut l, "Show more");
    l.step(&Step::Hover(name("npv-title"))).unwrap();
    for ms in times {
        play_at(&mut l, ms, false);
        l.wait(900);
        save(&mut l, &format!("card-open-{ms}"));
    }
    let mini = Setup { page: "/miniplayer/lyrics".into(), width: 300, height: 300, ..Default::default() };
    save(&mut Lab::new(&mini).unwrap(), "mini");
}

/// The page, or the surface over all of it. Without both there is a black hole.
fn whole(l: &Lab, what: &str) {
    let seen = |name: &str| {
        let mut all = l.outcome().elements.into_iter();
        all.any(|e| e.name == name && (0..4).all(|i| (e.visible[i] - e.rect[i]).abs() < 0.5) && e.rect[3] > 0.)
    };
    let full = seen("fullscreen-player");
    assert!(shown(l, "main-view") || full || seen("cinema-player"), "{what}: nothing where the page is");
    assert!(shown(l, "global-nav-bar") || full, "{what}: nothing at the top");
}

#[test]
fn no_frame_has_a_hole_when_the_surface_closes() {
    for classic in [false, true] {
        for way in ["lyrics-button", "cover-art-button", "home-button", "Escape", "end", "full", "full Escape"] {
            let mut l = lab(1440, 900);
            if classic {
                l.classic_lyrics();
            }
            let what = format!("{way}, classic {classic}");
            open(&mut l, every_four(&BOATS), 20_000, true);
            assert!(!shown(&l, "main-view"), "{what}: it is not open");
            if way.starts_with("full") {
                click(&mut l, "fullscreen-mode-button");
                l.wait(600);
                assert!(shown(&l, "fullscreen-player"), "{what}: it does not fill the screen");
            }
            match way {
                "Escape" | "full Escape" => l.frame(&[Input::Key(Key::Escape)]),
                "end" => {
                    l.receive(Event::Player(Box::default()));
                    l.frame(&[]);
                }
                "full" => l.step(&Step::Tap(name("fullscreen-mode-button"))).unwrap(),
                _ => l.step(&Step::Tap(name(way))).unwrap(),
            }
            for frame in 0..60 {
                whole(&l, &format!("{what}, frame {frame}"));
                l.frame(&[]);
            }
            assert!(way != "end" || !shown(&l, "cinema-player") && !shown(&l, "cover-art-away"), "{what}");
        }
    }
}

/// The words stood right of the middle, beside the room for a cover that was not there.
#[test]
fn without_a_song_the_message_stands_in_the_middle() {
    for (width, height) in [(1440, 900), (800, 600)] {
        let mut l = Lab::new(&Setup { width, height, page: "/lyrics".into(), ..Default::default() }).unwrap();
        l.event(Event::Player(Box::default()));
        l.wait(1000);
        assert!(!shown(&l, "lyrics-cover"));
        assert_eq!(at(&l, "lyrics-nothing"), at(&l, "lyrics-page"), "{width}x{height}");
    }
}

fn sized(l: &mut Lab, percent: u8, on: bool) {
    l.act(Action::Set(Setting::BuiltIn(Change::Stage(StageSet::Size(percent)))));
    l.built_in(BuiltIn::StageExtras.key(), on).unwrap();
}
const PLACES: [&str; 5] = ["stage", "full screen", "closed card", "open card", "miniplayer"];
/// A place with lyrics, at the third line of [`every_four`].
fn place(which: &str, percent: u8, on: bool) -> Lab {
    let mut l = match which {
        "miniplayer" => {
            let mini = Setup { page: "/miniplayer/lyrics".into(), width: 300, height: 300, ..Default::default() };
            Lab::new(&mini).unwrap()
        }
        "closed card" | "open card" => {
            Lab::new(&Setup { right: Some(RightPanel::NowPlaying), height: 1200, ..Default::default() }).unwrap()
        }
        _ => lab(1440, 900),
    };
    sized(&mut l, percent, on);
    // One row at every size, so that its height says how large the letters are.
    give(&mut l, every_four(&["Oh"]));
    play_at(&mut l, 10_500, false);
    match which {
        "stage" => click(&mut l, "lyrics-button"),
        "full screen" => {
            click(&mut l, "lyrics-button");
            l.wait(900);
            click(&mut l, "cinema-fullscreen");
            // Away from the lyrics, whose controls come with the pointer.
            l.step(&Step::Hover(Target::At(420., 895.))).unwrap();
        }
        "open card" => {
            l.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
            click(&mut l, "Show more");
        }
        _ => {}
    }
    l.wait(1500);
    l
}

#[test]
fn the_size_of_the_lyrics_counts_in_every_place() {
    for which in PLACES {
        let height = |percent| at(&place(which, percent, true), "lyrics-active-line").expect(which)[3];
        let usual = height(100);
        for percent in [70, 150] {
            let (now, wanted) = (height(percent), usual * f32::from(percent) / 100.);
            assert!((now - wanted).abs() <= 2., "{which} at {percent}: {now} instead of {wanted}");
        }
    }
}

#[test]
fn while_the_extras_are_off_or_at_the_usual_size_every_place_looks_as_before() {
    for which in PLACES {
        // Only the button with the options is new. It stands where nothing was.
        let button = at(&place(which, 100, true), "cinema-options").unwrap_or_default().map(|x| x as usize);
        let look = |percent, on| {
            let mut l = place(which, percent, on);
            let (width, mut all) = (l.app().panels.window() as usize, l.pixels());
            for y in button[1]..button[1] + button[3] {
                all[(y * width + button[0]) * 4..(y * width + button[0] + button[2]) * 4].fill(0);
            }
            all
        };
        let before = look(100, false);
        assert!(before == look(150, false), "{which}: a size that was chosen before it was switched off");
        assert!(before == look(100, true), "{which}: the usual size");
        assert!(before != look(150, true), "{which}: the pictures show no lyrics");
    }
}

#[test]
fn the_classic_lyrics_keep_their_size() {
    let look = |on| {
        let mut l = lab(1440, 900);
        l.classic_lyrics();
        sized(&mut l, 150, on);
        open(&mut l, every_four(&BOATS), 42_500, false);
        all(&l, "lyrics-line")
    };
    assert!(!look(false).is_empty());
    assert_eq!(look(true), look(false));
}

/// Larger lines have more rows, and the next one would be below the edge.
#[test]
fn a_closed_card_shows_the_next_line_at_every_size() {
    let mut l = Lab::new(&Setup { right: Some(RightPanel::NowPlaying), height: 1200, ..Default::default() }).unwrap();
    give(&mut l, every_four(&BOATS));
    let mut seen = Vec::new();
    for percent in [100, 70, 80, 90, 110, 120, 130, 140, 150] {
        sized(&mut l, percent, true);
        // The last text is longer than the card at the usual size already.
        for i in 0..5 {
            play_at(&mut l, 26_500 + i * 4000, false);
            l.wait(900);
            let card = at(&l, "lyrics-npv-section").unwrap();
            let sung = at(&l, "lyrics-active-line").unwrap();
            let next = all(&l, "lyrics-line").into_iter().find(|a| a[1] > sung[1] + 1.).map_or(f32::MAX, |a| a[1]);
            let room = card[1] + card[3] - 24. - next;
            seen.push((percent, i, card[3], sung[3], room));
        }
    }
    assert!(seen.iter().all(|(.., room)| *room > 20.), "{seen:#?}");
}

/// A line ends and the next one comes while the window is smaller than anything can stand in.
#[test]
fn the_lines_go_on_in_a_window_without_room() {
    let sizes = [(800, 600), (240, 52), (240, 90), (240, 130), (240, 160), (300, 200), (400, 64), (120, 20), (1, 1)];
    for page in ["/", "/miniplayer/lyrics"] {
        for (width, height) in sizes {
            let mut l = Lab::new(&Setup { page: page.into(), ..Default::default() }).unwrap();
            give(&mut l, every_four(&BOATS));
            play_at(&mut l, 3000, true);
            if page == "/" {
                click(&mut l, "lyrics-button");
            }
            l.wait(900);
            l.step(&Step::Resize(width, height)).unwrap();
            l.wait(200);
            for ms in [5900, 30_000, 9_900] {
                play_at(&mut l, ms, true);
                l.wait(400);
            }
        }
    }
}
