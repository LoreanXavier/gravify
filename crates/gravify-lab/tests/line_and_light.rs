//! The line of the song, its handle and the light of its cover: what the theme gravify adds, and nobody else sees.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::theme::{Backdrop, Intent};
use gravify_state::{Action, Command, Effect, Event, Setting};

fn lab(theme: &str) -> Lab {
    let mut l = Lab::new(&Setup { width: 1440, height: 900, showcase: true, ..Setup::default() }).unwrap();
    l.theme(theme).unwrap();
    l.wait(1000);
    l
}

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn area(l: &Lab, name: &str) -> [f32; 4] {
    l.outcome().elements.into_iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).rect
}

fn at(pixels: &[u8], x: usize, y: usize) -> [u8; 3] {
    let from = (y * 1440 + x) * 4;
    pixels[from..from + 3].try_into().unwrap()
}

/// How many rows of a column look different from the ground above it.
fn thickness(pixels: &[u8], x: usize, bar: [f32; 4]) -> usize {
    let top = bar[1] as usize - 4;
    let ground = at(pixels, x, top);
    (top..top + bar[3] as usize + 8)
        .filter(|y| at(pixels, x, *y).iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 25))
        .count()
}

#[test]
fn the_original_does_not_know_any_of_it() {
    let (mut with, mut without) = (lab("original"), lab("original"));
    with.shape();
    without.wait(700);
    assert!(with.pixels() == without.pixels());
}

#[test]
fn the_line_has_the_shape_of_the_song() {
    let mut l = lab("gravify/Night");
    l.act(Action::Seek(120_000));
    l.wait(50);
    let even = l.pixels();
    let bar = area(&l, "progress-bar");
    let start = bar[0] as usize;
    let end = (bar[0] + bar[2]) as usize;
    let knob = area(&l, "progress-bar-knob");
    let (left, right) = (start + 12..knob[0] as usize - 6, (knob[0] + knob[2]) as usize + 8..end - 8);
    let both = || left.clone().chain(right.clone());
    assert!(both().all(|x| thickness(&even, x, bar) == 4), "nobody knows yet how loud it is");
    l.shape();
    let line = l.pixels();
    for side in [left.clone(), right.clone()] {
        let heights: Vec<usize> = side.map(|x| thickness(&line, x, bar)).collect();
        assert!(heights.iter().max() >= Some(&9) && heights.iter().min() <= Some(&5), "{heights:?}");
    }
    // Another place in the song changes the color of a part, and nothing else.
    l.act(Action::Seek(20_000));
    l.wait(50);
    let early = l.pixels();
    assert!(left.clone().skip(100).all(|x| thickness(&early, x, bar).abs_diff(thickness(&line, x, bar)) <= 2));
    l.act(Action::Seek(120_000));
    // Not when the user wants an even line.
    l.prefer(|s| s.loudness_line = false);
    let off = l.pixels();
    assert!(both().all(|x| thickness(&off, x, bar) == 4));
    l.prefer(|s| s.loudness_line = true);
    l.wait(700);
    // It does not matter which device plays.
    l.far();
    let far = l.pixels();
    // The bar moved up for the name of the device.
    let bar = area(&l, "progress-bar");
    assert!(both().any(|x| thickness(&far, x, bar) >= 9) && both().any(|x| thickness(&far, x, bar) <= 5));
}

#[test]
fn the_handle_is_as_precise_as_before() {
    for theme in ["original", "gravify/Night"] {
        let mut l = lab(theme);
        l.shape();
        let bar = area(&l, "playback-progressbar");
        let length = l.app().player.duration_ms as f64;
        let before = l.effects().len();
        l.step(&Step::Click(Target::At(bar[0] + bar[2] * 0.25, bar[1] + 1.))).unwrap();
        let to = l.effects()[before..].iter().find_map(|e| match e {
            Effect::Player(Command::SeekTo(ms)) => Some(*ms as f64),
            _ => None,
        });
        assert!((to.expect(theme) - length * 0.25).abs() < 2., "{theme}: {to:?}");
        // The high line of gravify can be taken over its whole height.
        let high = if theme == "original" { 12. } else { 28. };
        assert_eq!((bar[3], area(&l, "progress-bar")[3]), (high, high), "{theme}");
    }
}

#[test]
fn without_a_song_the_window_is_as_it_was() {
    let drawn = |backdrop: Backdrop| {
        let mut l = Lab::new(&Setup { width: 1440, height: 900, playing: false, ..Setup::default() }).unwrap();
        l.theme("gravify/Night").unwrap();
        l.act(Action::Set(Setting::Theme(Intent::Edit)));
        let mut draft = l.app().look.draft.clone().unwrap();
        draft.style.backdrop = backdrop;
        l.act(Action::Set(Setting::Theme(Intent::Draft(draft))));
        l.act(Action::Set(Setting::Theme(Intent::Save)));
        l.act(Action::Go(gravify_state::Route::Home.into()));
        l.wait(2000);
        l.pixels()
    };
    let (lit, plain) = (drawn(Backdrop::Playing), drawn(Backdrop::Plain));
    let other = lit.chunks(4).zip(plain.chunks(4)).enumerate().filter(|(_, (a, b))| a != b);
    let other: Vec<_> = other.map(|(i, (a, b))| (i % 1440, i / 1440, a, b)).collect();
    assert!(other.is_empty(), "{} {:?} {:?}", other.len(), other.first(), other.last());
}

#[test]
fn the_light_comes_with_a_song_and_goes_with_the_last_one() {
    let mut l = lab("gravify/Night");
    let (low, high) = ((60, 897), (720, 4));
    let lit = l.pixels();
    let window = at(&lit, high.0, high.1);
    let sum = |c: [u8; 3]| c.iter().map(|c| u32::from(*c)).sum::<u32>();
    assert!(sum(at(&lit, low.0, low.1)) > sum(window) + 60, "{:?}", at(&lit, low.0, low.1));
    l.event(Event::Player(Default::default()));
    l.wait(300);
    let half = sum(at(&l.pixels(), low.0, low.1));
    assert!(half < sum(at(&lit, low.0, low.1)) && half > sum(window), "it goes slowly");
    l.wait(600);
    assert_eq!(at(&l.pixels(), low.0, low.1), window);
    assert!(!l.moving());
}

#[test]
fn a_scheme_for_black_screens_has_no_light() {
    let mut l = lab("gravify/Night, no light");
    let pixels = l.pixels();
    assert_eq!((at(&pixels, 60, 897), at(&pixels, 720, 4)), ([0; 3], [0; 3]));
}

#[test]
fn nothing_of_it_asks_for_frames() {
    let mut l = lab("gravify/Night");
    l.prefer(|s| s.loudness_line = false);
    let mut m = lab("gravify/Night");
    m.prefer(|s| s.loudness_line = true);
    m.shape();
    l.wait(700);
    let (even, loud) = (l.next_frame(), m.next_frame());
    assert_eq!(even, loud, "the line moves only with its handle");
    assert!(loud.is_none_or(|s| s > 0.), "the light stands still while a song plays");
    m.step(&Step::Click(mark("control-button-playpause"))).unwrap();
    m.step(&Step::Hover(Target::At(720., 4.))).unwrap();
    m.wait(3000);
    assert!(!m.moving(), "a paused song draws nothing");
}

#[test]
fn with_less_motion_the_light_is_there_at_once() {
    let mut l = lab("gravify/Night");
    l.reduce_motion(true);
    l.wait(50);
    l.event(Event::Player(Default::default()));
    l.wait(50);
    let pixels = l.pixels();
    assert_eq!(at(&pixels, 60, 897), at(&pixels, 720, 4));
}

#[test]
fn the_shadow_of_a_shortcut_stays_out_of_its_round_corners() {
    let mut l = lab("gravify/Fog");
    let [x, y, _, h] = area(&l, "shortcut-background");
    let pixels = l.pixels();
    let (x, low) = (x as usize, (y + h) as usize - 1);
    let (corner, beside) = (at(&pixels, x, low), at(&pixels, x - 3, low));
    assert!(corner.iter().zip(beside).all(|(a, b)| a.abs_diff(b) <= 3), "{corner:?} {beside:?}");
}

#[test]
fn without_the_focus_the_light_changes_at_once() {
    let mut l = lab("gravify/Night");
    l.step(&Step::Focus(false)).unwrap();
    l.wait(50);
    l.event(Event::Player(Default::default()));
    l.wait(50);
    let pixels = l.pixels();
    assert_eq!(at(&pixels, 60, 897), at(&pixels, 720, 4));
    // The rest of the window is done sooner than the light would be.
    l.wait(200);
    assert!(!l.moving());
}

#[test]
fn the_open_row_takes_the_tone_of_its_cover_and_still_answers_the_pointer() {
    let ground = |theme: &str| {
        let mut l = lab(theme);
        l.step(&Step::Click(mark("library-item#1"))).unwrap();
        l.step(&Step::Hover(Target::At(720., 4.))).unwrap();
        l.wait(1000);
        let row = l.find(&mark("library-item#1")).unwrap();
        let (x, y) = (row.x as usize, row.y as usize - 28);
        let rest = at(&l.pixels(), x, y);
        l.step(&Step::Hover(mark("library-item#1"))).unwrap();
        l.wait(1000);
        (rest, at(&l.pixels(), x, y))
    };
    let blue = |[r, _, b]: [u8; 3]| b.saturating_sub(r);
    let (rest, hover) = ground("gravify/Night");
    assert!(blue(rest) > 10 && blue(hover) > 10, "{rest:?} {hover:?}");
    assert!(hover[1] > rest[1] + 5, "{rest:?} {hover:?}");
    let (rest, _) = ground("original");
    assert!(blue(rest) < 3, "{rest:?}");
    // On a light ground it is the grey of an open row, which can be told from the panel.
    let (rest, _) = ground("gravify/Fog");
    assert!(blue(rest) < 4 && rest[1] < 232, "{rest:?}");
}
