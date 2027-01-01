//! A page grows out of what was clicked and goes back into it.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_ui::rust_glass::input::Event;
use gravify_ui::rust_glass::vec2;

type Area = [f32; 4];

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn lab(page: &str, scale: f32) -> Lab {
    let size = |v: f32| (v * scale) as u32;
    // Nothing plays, so that nothing but the page moves.
    let setup =
        Setup { page: page.into(), width: size(1440.), height: size(900.), scale, playing: false, ..Setup::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.wait(600);
    l
}

fn area(l: &Lab, mark: &str) -> Option<Area> {
    l.outcome().elements.iter().find(|e| e.name == mark && e.visible[3] > 0.).map(|e| e.rect)
}

/// The cover in the header of the page. The library has covers too.
fn head(l: &Lab) -> Option<Area> {
    l.outcome().elements.iter().find(|e| e.name == "entity-image" && e.rect[0] > 290.).map(|e| e.rect)
}

fn near(a: Area, b: Area, by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// The cover on its way in each frame until it has arrived.
fn way(l: &mut Lab, mark: &str) -> Vec<Area> {
    let mut all = Vec::new();
    for _ in 0..60 {
        l.frame(&[]);
        match area(l, mark) {
            Some(at) => all.push(at),
            None if !all.is_empty() => return all,
            None => {}
        }
    }
    panic!("{mark} never arrives: {all:?}")
}

/// No step is much longer than the one before: nothing jumps.
fn assert_smooth(way: &[Area]) {
    let steps: Vec<f32> =
        way.windows(2).map(|w| (0..4).map(|i| (w[1][i] - w[0][i]).abs()).fold(0., f32::max)).collect();
    let longest = steps.iter().copied().fold(0., f32::max);
    let whole = (0..4).map(|i| (way[0][i] - way[way.len() - 1][i]).abs()).fold(0., f32::max);
    assert!(longest <= whole * 0.25 + 1., "{longest} of {whole} in one frame: {steps:?}");
}

#[test]
fn the_cover_of_a_card_becomes_the_cover_of_its_page_and_comes_back() {
    for scale in [1., 1.25, 1.5] {
        let mut l = lab("/", scale);
        let card = area(&l, "card-image").unwrap();
        l.step(&Step::Tap(name("card-image"))).unwrap();
        l.frame(&[]);
        let first = area(&l, "flying-cover").expect("the first frame of the page has no cover");
        let place = head(&l).unwrap();
        assert!(near(first, card, 12.), "{first:?} does not begin at {card:?}");
        let there = way(&mut l, "flying-cover");
        assert_smooth(&there);
        assert!(there.len() < 32, "{} frames are too long", there.len());
        assert!(near(*there.last().unwrap(), place, 1.5), "{:?} is not {place:?}", there.last());
        assert_eq!(head(&l), Some(place), "the header moved");
        l.wait(600);
        assert!(!l.moving(), "something still moves at rest");

        l.step(&Step::Tap(name("top-bar-back-button"))).unwrap();
        let back = way(&mut l, "flying-cover");
        assert!(near(back[0], place, 12.), "{:?} does not begin at {place:?}", back[0]);
        assert_smooth(&back);
        assert!(near(*back.last().unwrap(), card, 1.5), "{:?} is not {card:?}", back.last());
        assert_eq!(area(&l, "card-image"), Some(card));
        l.wait(600);
        assert!(!l.moving());
    }
}

/// The cover of the page is out of sight, so it cannot fly back into the card. The card must not wait for it empty.
#[test]
fn from_a_scrolled_page_the_card_has_its_cover_all_the_way() {
    let mut l = lab("/", 1.);
    let [x, y, w, h] = area(&l, "card-image").unwrap();
    let look = |l: &mut Lab| {
        let (all, wide) = (l.pixels(), 1440);
        let at = |x: f32, y: f32| all[(y as usize * wide + x as usize) * 4..][..3].to_vec();
        [(0.3, 0.3), (0.5, 0.5), (0.7, 0.7), (0.3, 0.7)].map(|(a, b)| at(x + w * a, y + h * b)).concat()
    };
    let off = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>();
    let rests = look(&mut l);
    l.step(&Step::Tap(name("card-image"))).unwrap();
    l.wait(900);
    l.step(&Step::Point(Target::At(700., 500.))).unwrap();
    l.step(&Step::Wheel(12.)).unwrap();
    l.wait(900);
    assert!(head(&l).is_none_or(|a| a[1] + a[3] <= 64.), "the cover is out of sight: {:?}", head(&l));
    l.step(&Step::Tap(name("top-bar-back-button"))).unwrap();
    let mut way = Vec::new();
    for _ in 0..60 {
        l.frame(&[]);
        if area(&l, "flying-page").is_some() {
            way.push(off(&look(&mut l), &rests));
        }
    }
    println!("{way:?}");
    assert!(way.len() > 8, "{way:?}");
    // The page that leaves lies above it at first, and is gone at the end.
    assert!(way.iter().rev().take(3).all(|d| *d < 60), "an empty card: {way:?}");
}

/// Only the lower part of the cover can be seen. All of it flies, and none of it covers the bar above the page.
#[test]
fn from_a_page_that_is_half_scrolled_away_the_whole_cover_flies() {
    let mut l = lab("/", 1.);
    let card = area(&l, "card-image").unwrap();
    let look = |l: &mut Lab, [x, y, w, h]: Area| {
        let all = l.pixels();
        let at = |x: f32, y: f32| all[(y as usize * 1440 + x as usize) * 4..][..3].to_vec();
        [(0.3, 0.12), (0.7, 0.12), (0.5, 0.3), (0.3, 0.6), (0.7, 0.8)].map(|(a, b)| at(x + w * a, y + h * b)).concat()
    };
    let off = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>();
    let rests = look(&mut l, card);
    l.step(&Step::Tap(name("card-image"))).unwrap();
    l.wait(900);
    l.step(&Step::Point(Target::At(700., 500.))).unwrap();
    for _ in 0..40 {
        l.step(&Step::Wheel(0.25)).unwrap();
        l.wait(300);
        if head(&l).unwrap()[1] < -20. {
            break;
        }
    }
    let half = head(&l).unwrap();
    assert!(half[1] < 0. && half[1] + half[3] > 120., "a part of it is to be seen: {half:?}");
    l.step(&Step::Point(Target::At(700., 700.))).unwrap();
    l.wait(600);
    l.act(gravify_state::Action::Travel(-1));
    let mut way = Vec::new();
    for _ in 0..60 {
        l.frame(&[]);
        let Some(at) = area(&l, "flying-cover") else { continue };
        // As soon as the page around it is wholly below the bar.
        if at[1] > 72. {
            way.push(off(&look(&mut l, at), &rests));
        }
    }
    // It comes out from under the edge of its page at first.
    assert!(way.len() > 15 && way[4..].iter().all(|d| *d < 15), "a part is missing or lies under something: {way:?}");
    // The same way forward again.
    l.wait(900);
    l.act(gravify_state::Action::Travel(1));
    let mut way = Vec::new();
    for _ in 0..60 {
        l.frame(&[]);
        let Some(at) = area(&l, "flying-cover").filter(|at| at[1] > 72.) else { continue };
        way.push(off(&look(&mut l, at), &rests));
    }
    assert!(way.len() > 3 && way.iter().all(|d| *d < 60), "a part is missing on the way there: {way:?}");
}

/// A cover that flies into the library lies above both panels, but not above the bar over them.
#[test]
fn a_cover_that_was_half_scrolled_away_does_not_cross_the_top_bar() {
    let mut l = lab("/", 1.);
    l.step(&Step::Tap(name("library-item#1"))).unwrap();
    l.wait(900);
    l.step(&Step::Point(Target::At(700., 500.))).unwrap();
    for _ in 0..40 {
        l.step(&Step::Wheel(0.25)).unwrap();
        l.wait(300);
        if head(&l).unwrap()[1] < -20. {
            break;
        }
    }
    l.step(&Step::Point(Target::At(700., 700.))).unwrap();
    l.wait(600);
    let [x, _, w, _] = head(&l).unwrap();
    // Below the buttons of the bar, above the panels.
    let line = |l: &mut Lab| {
        let all = l.pixels();
        (x as usize - 200..(x + w) as usize).map(|x| all[(61 * 1440 + x) * 4..][..3].to_vec()).collect::<Vec<_>>()
    };
    let rests = line(&mut l);
    l.act(gravify_state::Action::Travel(-1));
    let mut seen = 0;
    for frame in 0..40 {
        l.frame(&[]);
        seen += usize::from(area(&l, "flying-cover").is_some_and(|a| a[1] < 60.));
        assert_eq!(line(&mut l), rests, "frame {frame}");
    }
    assert!(seen > 0, "the cover began below the bar");
}

#[test]
fn going_back_on_the_way_turns_around_without_a_jump() {
    let mut l = lab("/", 1.);
    let whole = area(&l, "card").unwrap();
    l.step(&Step::Tap(name("card-image"))).unwrap();
    let mut pages = Vec::new();
    for _ in 0..5 {
        l.frame(&[]);
        pages.push(area(&l, "flying-page").unwrap());
    }
    l.frame(&[Event::Back]);
    pages.push(area(&l, "flying-page").unwrap());
    let turned = pages.len();
    pages.extend(way(&mut l, "flying-page"));
    // The frame of the button still goes on, and the next one begins the way back where that stood.
    assert!(near(pages[turned], pages[turned - 1], 90.), "{pages:?}");
    assert!(near(*pages.last().unwrap(), whole, 12.), "{pages:?}");
}

#[test]
fn the_wheel_counts_during_the_flight() {
    let mut l = lab("/", 1.);
    l.step(&Step::Tap(name("card-image"))).unwrap();
    l.step(&Step::Frames(4)).unwrap();
    let before = head(&l).unwrap();
    l.frame(&[Event::Scroll(vec2(0., -100.))]);
    l.frame(&[]);
    assert!(head(&l).unwrap()[1] < before[1]);
    // The scrollbar stays for a moment.
    l.wait(1500);
    assert!(area(&l, "flying-page").is_none() && !l.moving());
}

#[test]
fn a_source_that_is_gone_and_no_source_at_all_end_softly() {
    use gravify_state::{Action, Route};
    let mut l = lab("/", 1.);
    l.act(Action::Go(Route::Settings.into()));
    let page = way(&mut l, "flying-page");
    assert_smooth(&page);
    // The page it came from is another one by now: nothing on it leads to the settings.
    l.act(Action::Travel(-1));
    let page = way(&mut l, "flying-page");
    assert!(page.iter().all(|p| p[2] > 700.), "{page:?}");
    l.wait(600);
    assert!(!l.moving());
}

#[test]
fn with_reduced_motion_the_page_is_there_at_once() {
    let mut l = lab("/", 1.);
    l.reduce_motion(true);
    l.step(&Step::Tap(name("card-image"))).unwrap();
    for _ in 0..4 {
        l.frame(&[]);
        assert!(area(&l, "flying-page").is_none());
        assert!(head(&l).is_some());
    }
}

#[test]
fn a_row_of_the_library_opens_across_the_panels() {
    let mut l = lab("/", 1.);
    let row = l.outcome().elements.iter().filter(|e| e.name == "library-item").nth(1).unwrap().rect;
    l.step(&Step::Tap(name("library-item#1"))).unwrap();
    l.frame(&[]);
    let first = area(&l, "flying-cover").expect("no cover on its way");
    assert!(first[0] < row[0] + row[2], "{first:?} is not in the library");
    assert_smooth(&way(&mut l, "flying-cover"));
}

#[test]
fn pages_that_change_faster_than_they_fly_do_not_pile_up() {
    use gravify_state::{Action, Location};
    let mut l = lab("/", 1.);
    let pages = ["/playlist/public", "/"].map(|p| Location::parse(p).unwrap());
    let mut most = 0;
    for page in &pages {
        l.act(Action::Go(page.clone()));
        l.wait(800);
        most = most.max(l.shapes());
    }
    for page in pages.iter().cycle().take(40) {
        l.act(Action::Go(page.clone()));
        for _ in 0..2 {
            l.frame(&[]);
            assert!(l.shapes() < 5 * most, "{} shapes, a page at rest has {most}", l.shapes());
        }
    }
    // The same on the way back, as with a key that is held.
    for _ in 0..40 {
        l.frame(&[Event::Back]);
        l.frame(&[]);
        assert!(l.shapes() < 5 * most, "{} shapes, a page at rest has {most}", l.shapes());
    }
    l.wait(800);
    assert!(!l.moving() && l.shapes() <= most);
}

#[test]
fn a_flight_that_was_covered_does_not_go_on_later() {
    let setup = Setup { page: "/".into(), width: 1440, height: 900, ..Setup::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.wait(600);
    l.step(&Step::Tap(name("card-image"))).unwrap();
    l.step(&Step::Frames(3)).unwrap();
    assert!(area(&l, "flying-page").is_some());
    // The big view comes at once and lies over the page.
    l.reduce_motion(true);
    l.cinema();
    l.wait(1000);
    assert!(area(&l, "main-view").is_none());
    l.reduce_motion(false);
    l.frame(&[Event::Key(gravify_ui::rust_glass::input::Key::Escape)]);
    for _ in 0..40 {
        l.frame(&[]);
        assert!(area(&l, "flying-page").is_none(), "the flight goes on");
    }
    assert!(area(&l, "main-view").is_some());
}

#[test]
fn no_line_crosses_a_page_on_its_way() {
    let mut l = lab("/", 1.);
    l.step(&Step::Tap(name("card-image"))).unwrap();
    for frame in 0..16 {
        l.frame(&[]);
        let Some(page) = area(&l, "flying-page") else { break };
        let bytes = l.png().unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut out).unwrap();
        // Left of everything that is written on the page.
        let light = |y: usize| -> i32 {
            let at = y * info.line_size + (page[0] as usize + 6) * info.color_type.samples();
            out[at..at + 3].iter().map(|c| i32::from(*c)).sum()
        };
        for y in page[1] as usize + 12..(page[1] + page[3]) as usize - 12 {
            let over = light(y) - light(y - 1).max(light(y + 1));
            assert!(over < 12, "frame {frame}: a line at {y} of {page:?}, brighter by {over}");
        }
    }
}
