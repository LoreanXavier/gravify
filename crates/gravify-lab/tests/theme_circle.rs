//! Another theme opens as a circle from the place that was clicked. What it covers bit by bit is the last picture.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::theme::Intent;
use gravify_state::{Action, Setting};

const WIDTH: usize = 1440;
const HEIGHT: usize = 900;

fn lab(page: &str) -> Lab {
    // Nothing plays, so that nothing else moves.
    let setup = Setup { page: page.into(), width: 1440, height: 900, playing: false, ..Setup::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.wait(600);
    l
}

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn choose(l: &mut Lab, theme: &str) {
    l.act(Action::Set(Setting::Theme(Intent::Choose { theme: theme.into(), scheme: String::new() })));
}

fn circle(l: &Lab) -> Option<[f32; 4]> {
    l.outcome().elements.iter().find(|e| e.name == "theme-circle").map(|e| e.rect)
}

fn pixel(all: &[u8], x: usize, y: usize) -> [u8; 3] {
    all[(y * WIDTH + x) * 4..][..3].try_into().unwrap()
}

/// The next frames until the circle is through.
fn way(l: &mut Lab) -> Vec<[f32; 4]> {
    let mut all = Vec::new();
    for _ in 0..90 {
        match circle(l) {
            Some(at) => all.push(at),
            None if !all.is_empty() => return all,
            None => {}
        }
        l.frame(&[]);
    }
    panic!("it never ends: {all:?}")
}

#[test]
fn a_click_on_a_theme_opens_it_from_there() {
    opens("theme:paper", 0);
}

/// Its light is made in the background and comes softly, as with every other change of it.
#[test]
fn a_theme_with_a_light_opens_the_same_way() {
    opens("theme:ember", 12);
}

/// In the circle a color may be `off` by that much, around it by nothing.
fn opens(theme: &str, off: u8) {
    let mut l = lab("/themes");
    let before = l.pixels();
    let at = l.find(&mark(theme)).unwrap();
    // Quickly, before the pointer has rested.
    l.step(&Step::Tap(mark(theme))).unwrap();
    l.step(&Step::Frames(8)).unwrap();
    let [x, y, w, h] = circle(&l).expect("no circle");
    assert!((x + w / 2. - at.x).abs() < 1. && (y + h / 2. - at.y).abs() < 1., "it opens around the pointer");
    assert!(w > 20. && w < 1400., "{w}");
    let middle = l.pixels();
    let way = way(&mut l);
    assert!(way.windows(2).all(|w| w[1][2] >= w[0][2]), "{way:?}");
    let longest = way.windows(2).map(|w| w[1][2] - w[0][2]).fold(0., f32::max);
    assert!(longest < 2. * 1700. * 0.2, "{longest} in one frame");
    l.step(&Step::Point(Target::At(3., 3.))).unwrap();
    l.wait(1000);
    let after = l.pixels();
    // The card looks different under the pointer, before it is clicked too.
    let card = l.outcome().elements.into_iter().find(|e| e.name == theme).unwrap().rect;
    let on_card = |x: f32, y: f32| {
        (card[0] - 8. ..card[0] + card[2] + 8.).contains(&x) && (card[1] - 8. ..card[1] + card[3] + 8.).contains(&y)
    };
    let (mut old, mut new) = (0, 0);
    for (px, py) in (0..HEIGHT).step_by(6).flat_map(|y| (0..WIDTH).step_by(6).map(move |x| (x, y))) {
        let (a, b, now) = (pixel(&before, px, py), pixel(&after, px, py), pixel(&middle, px, py));
        let away = (px as f32 - at.x).hypot(py as f32 - at.y) - w / 2.;
        // The scroll bar goes when the pointer has left.
        if a == b || on_card(px as f32, py as f32) || (1380..1396).contains(&px) {
            continue;
        }
        if away > 2. {
            assert_eq!(now, a, "around the circle nothing has changed yet: {px} {py}");
            old += 1;
        } else if away < -2. {
            let same = now.iter().zip(b).all(|(now, b)| now.abs_diff(b) <= off);
            assert!(same, "in the circle everything is there: {px} {py} {now:?} {b:?}");
            new += 1;
        }
    }
    assert!(old > 2000 && new > 200, "{old} {new}");
}

#[test]
fn it_ends_and_leaves_nothing_behind() {
    let mut l = lab("/");
    choose(&mut l, "ember");
    l.wait(1500);
    let rests = l.shapes();
    for theme in ["gravify", "ember"] {
        choose(&mut l, theme);
        let way = way(&mut l);
        assert!((18..=26).contains(&way.len()), "about 400 ms: {}", way.len());
        l.wait(1500);
        assert!(!l.moving() && circle(&l).is_none());
    }
    assert_eq!(l.shapes(), rests);
}

#[test]
fn with_reduced_motion_the_theme_is_there_at_once() {
    let mut l = lab("/");
    l.reduce_motion(true);
    choose(&mut l, "ember");
    assert!(circle(&l).is_none());
    let first = l.pixels();
    l.wait(1500);
    assert!(first == l.pixels());
}

#[test]
fn resting_on_a_theme_opens_it_too_and_leaving_goes_back_the_same_way() {
    let mut l = lab("/themes");
    let before = l.pixels();
    l.step(&Step::Hover(mark("theme:ember"))).unwrap();
    l.wait(320);
    assert!(!way(&mut l).is_empty());
    // It is there already, so the click has nothing left to show.
    l.step(&Step::Tap(mark("theme:ember"))).unwrap();
    for _ in 0..30 {
        l.frame(&[]);
        assert!(circle(&l).is_none());
    }
    choose(&mut l, "original");
    l.step(&Step::Point(Target::At(3., 3.))).unwrap();
    l.wait(1500);
    assert!(before == l.pixels());
}

#[test]
fn the_editor_and_the_accent_of_a_song_open_no_circle() {
    let mut l = lab("/themes");
    l.step(&Step::Click(mark("theme-edit"))).unwrap();
    l.wait(600);
    l.step(&Step::Carry(mark("theme-number:Space between panels"), Target::At(2000., 0.))).unwrap();
    assert_eq!(l.app().theme().0.style.gap, 24.);
    assert!(circle(&l).is_none());
    let mut l = Lab::new(&Setup { page: "/".into(), ..Setup::default() }).unwrap();
    l.wait(600);
    l.act(Action::Set(Setting::Theme(Intent::FromCover(true))));
    for _ in 0..20 {
        assert!(circle(&l).is_none());
        l.frame(&[]);
    }
}

/// The light of the song is a texture of the old theme, and is still to be seen around the circle.
#[test]
fn what_lies_behind_the_panels_stays_around_the_circle() {
    let setup = Setup { page: "/".into(), width: 1440, height: 900, showcase: true, ..Setup::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.theme("haze").unwrap();
    l.wait(1500);
    l.step(&Step::Point(Target::At(1400., 20.))).unwrap();
    l.wait(600);
    let before = l.pixels();
    choose(&mut l, "ember");
    for _ in 0..6 {
        l.frame(&[]);
        let now = l.pixels();
        let [x, y, w, h] = circle(&l).expect("a circle");
        assert!((x + w / 2. - 1400.).abs() < 1. && (y + h / 2. - 20.).abs() < 1.);
        // The gaps between the panels show the texture.
        for at in (300..850).step_by(10) {
            assert_eq!(pixel(&now, 3, at), pixel(&before, 3, at), "at {at} of a circle of {w}");
        }
    }
}

#[test]
fn themes_that_change_faster_than_they_open_do_not_pile_up() {
    let mut l = lab("/");
    let mut most = 0;
    for theme in ["ember", "gravify"] {
        choose(&mut l, theme);
        l.wait(1500);
        most = most.max(l.shapes());
    }
    for theme in ["ember", "gravify", "original"].into_iter().cycle().take(40) {
        choose(&mut l, theme);
        l.frame(&[]);
        assert!(l.shapes() < 4 * most, "{} shapes, at rest there are {most}", l.shapes());
    }
    l.wait(1500);
    assert!(!l.moving() && l.shapes() <= most);
}

/// The ground of the window, of the library and of the page.
fn grounds(l: &mut Lab) -> [[u8; 3]; 3] {
    let all = l.pixels();
    [(3, 500), (30, 780), (1000, 780)].map(|(x, y)| pixel(&all, x, y))
}

/// It takes the place of the second one within its circle, which is almost through. There it has arrived.
#[test]
fn a_third_theme_does_not_go_back_when_the_circle_is_through() {
    let mut l = lab("/");
    choose(&mut l, "ember");
    l.step(&Step::Frames(6)).unwrap();
    choose(&mut l, "nord");
    let wide = |l: &Lab| circle(l).expect("a circle")[2];
    while wide(&l) < 1640. {
        l.frame(&[]);
    }
    choose(&mut l, "paper");
    assert!(wide(&l) > 1640., "it has a circle of its own");
    way(&mut l);
    let ends = grounds(&mut l);
    l.wait(1500);
    assert_eq!(ends, grounds(&mut l));
}

/// In dark ink every letter of the page is drawn anew. In one frame that takes longer than the frame may.
#[test]
fn the_letters_of_a_light_theme_are_made_as_the_circle_comes_to_them() {
    let mut l = lab("/");
    let before = l.glyphs();
    choose(&mut l, "paper");
    let (mut last, mut most) = (before, 0);
    for _ in 0..40 {
        most = most.max(l.glyphs() - last);
        last = l.glyphs();
        l.frame(&[]);
    }
    let all = l.glyphs() - before;
    assert!(circle(&l).is_none() && all > 200, "{all}");
    assert!(most * 3 < all, "{most} of {all} in one frame");
}

/// What was painted for another size does not fit any more, so the new theme is there at once.
#[test]
fn a_window_that_changes_its_size_on_the_way_has_the_new_theme() {
    let mut l = lab("/");
    choose(&mut l, "paper");
    l.step(&Step::Frames(6)).unwrap();
    assert!(circle(&l).is_some());
    // The height only, so that the grounds stay where they are looked for.
    l.resize(WIDTH as u32, 1000);
    l.frame(&[]);
    assert!(circle(&l).is_none());
    let first = grounds(&mut l);
    l.wait(1500);
    assert_eq!(first, grounds(&mut l));
    assert!(!l.moving());
}
