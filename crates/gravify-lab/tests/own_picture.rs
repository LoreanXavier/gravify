//! A picture of the user behind the panels: how it fits, whether it moves, and what the editor offers for it.
use gravify_lab::films::Film;
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::theme::{Backdrop, Intent, PictureMoves, PictureSize, Style};
use gravify_state::{Action, Setting};
use gravify_ui::rust_glass::input::{Event, Key};
use std::path::{Path, PathBuf};

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1440, height: 900, ..Setup::default() }).unwrap()
}

/// The editor in a window that is high enough to see all of it.
fn editor() -> Lab {
    Lab::new(&Setup { page: "/themes".into(), width: 1440, height: 1800, ..Setup::default() }).unwrap()
}

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn style(l: &Lab) -> Style {
    l.app().look.draft.as_ref().unwrap().style.clone()
}

fn change(l: &mut Lab, f: impl FnOnce(&mut Style)) {
    let mut draft = l.app().look.draft.clone().unwrap();
    f(&mut draft.style);
    l.act(Action::Set(Setting::Theme(Intent::Draft(draft))));
}

/// Behind panels through which most of it is seen.
fn behind(l: &mut Lab, theme: &str, file: &Path) {
    l.theme(theme).unwrap();
    l.act(Action::Set(Setting::Theme(Intent::Edit)));
    l.act(Action::Set(Setting::Theme(Intent::Picture(file.to_str().unwrap().into()))));
    change(l, |s| (s.clear, s.player_clear, s.blur) = (0.9, None, 0.));
    l.wait(2000);
}

fn pixel(l: &mut Lab, x: usize, y: usize) -> [i32; 3] {
    let all = l.pixels();
    let at = (y * 1440 + x) * 4;
    [all[at], all[at + 1], all[at + 2]].map(i32::from)
}

fn film(dir: &Path, film: &Film) -> PathBuf {
    let file = dir.join("film.gif");
    film.write(&file).unwrap();
    file
}

const SMALL: Film = Film { size: (160, 90), frames: 8, ms: 100, light: true };
/// Frames in a second that say that it moves. It has ten, but a busy computer leaves some out.
const MOVES: usize = 3;

/// Left half red, right half blue.
fn halves(dir: &Path, size: (u32, u32)) -> PathBuf {
    let file = dir.join("halves.png");
    let half = |x: u32, _| image::Rgb(if x < size.0 / 2 { [250, 190, 190] } else { [190, 190, 250] });
    image::RgbImage::from_fn(size.0, size.1, half).save(&file).unwrap();
    file
}

/// The places of the last column of the gap between library and page that are more red, and more blue.
fn across(l: &mut Lab, y: usize) -> (usize, usize) {
    let all = l.pixels();
    let row = &all[y * 1440 * 4..][..1440 * 4];
    let count = |f: &dyn Fn(i32) -> bool| row.chunks(4).filter(|p| f(i32::from(p[0]) - i32::from(p[2]))).count();
    (count(&|d| d > 15), count(&|d| d < -15))
}

#[test]
fn a_film_is_drawn_as_often_as_it_has_frames_and_rests_when_nobody_looks() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = page("/");
    behind(&mut l, "paper", &film(dir.path(), &SMALL));
    // The player asks for a frame now and then, too.
    let drawn = |l: &mut Lab| l.live(4.).len();
    let usual = {
        change(&mut l, |s| s.picture_moves = PictureMoves::Still);
        l.wait(2000);
        drawn(&mut l)
    };
    change(&mut l, |s| s.picture_moves = PictureMoves::Normal);
    l.wait(2000);
    let moves = drawn(&mut l);
    assert!((MOVES * 4..=42 + usual).contains(&moves), "{moves} beside {usual}");
    change(&mut l, |s| s.picture_moves = PictureMoves::Slow);
    l.wait(2000);
    let slow = drawn(&mut l);
    assert!((MOVES * 2..=22 + usual).contains(&slow), "{slow} beside {usual}");
    change(&mut l, |s| s.picture_moves = PictureMoves::Normal);
    l.wait(2000);

    l.step(&Step::Focus(false)).unwrap();
    l.wait(200);
    let (before, count) = (l.pixels(), drawn(&mut l));
    assert!(count <= usual + 1, "{count} without the focus");
    assert!(l.pixels() == before);
    l.step(&Step::Focus(true)).unwrap();
    assert!(drawn(&mut l) >= MOVES * 4);

    l.prefer(|s| s.reduce_motion = true);
    l.wait(1000);
    let count = drawn(&mut l);
    assert!(count <= usual + 1, "{count} with less motion");
}

#[test]
fn a_film_rests_behind_the_full_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = page("/");
    behind(&mut l, "paper", &film(dir.path(), &SMALL));
    assert!(l.live(3.).len() >= MOVES * 3);
    l.step(&Step::Click(mark("fullscreen-mode-button"))).unwrap();
    l.wait(2000);
    assert!(l.find(&mark("fullscreen-player")).is_ok());
    // What moves there asks for a few frames of its own.
    let drawn = l.live(3.).len();
    assert!(drawn < 20, "{drawn}");
}

#[test]
fn a_film_moves_and_comes_back_to_its_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = page("/");
    behind(&mut l, "paper", &film(dir.path(), &SMALL));
    // The gaps show it, and nothing else there moves.
    let gap = |l: &mut Lab| (80..800).step_by(40).map(|y| pixel(l, 3, y)).collect::<Vec<_>>();
    let mut seen = Vec::new();
    for _ in 0..16 {
        seen.push(gap(&mut l));
        l.wait(100);
    }
    let others = seen.iter().filter(|s| **s != seen[0]).count();
    assert!(others >= 10, "{others} of 16 are others");
    assert_eq!(seen[0], seen[8], "after eight frames it begins again");
}

#[test]
fn a_picture_fills_the_window_or_is_seen_as_a_whole_where_it_was_put() {
    let dir = tempfile::tempdir().unwrap();
    let file = halves(dir.path(), (1600, 400));
    let mut l = page("/");
    behind(&mut l, "paper", &file);
    let (red, blue) = across(&mut l, 4);
    assert!(red > 500 && blue > 500, "{red} and {blue} in the middle");
    change(&mut l, |s| s.picture_at = [0., 0.5]);
    l.wait(100);
    let (red, blue) = across(&mut l, 4);
    assert!(red > 1000 && blue == 0, "{red} and {blue} at its left end");
    // 1440 by 360 now. Above it there is the mean color of its upper edge, and no black.
    change(&mut l, |s| (s.picture_size, s.picture_at) = (PictureSize::Whole, [0.5, 1.]));
    l.wait(1500);
    assert_eq!(across(&mut l, 4), (0, 0));
    let [r, g, b] = pixel(&mut l, 720, 4);
    assert!((r - b).abs() < 8 && g > 150, "{r} {g} {b}");
    let (red, blue) = across(&mut l, 896);
    assert!(red > 500 && blue > 500, "{red} and {blue} below");
}

#[test]
fn the_editor_offers_what_does_something() {
    let dir = tempfile::tempdir().unwrap();
    let there = |l: &Lab, name: &str| l.find(&mark(name)).is_ok();
    let (size, place) = ("theme-choice:Picture size:Fill", "theme-picture-place");
    let moves = "theme-choice:Movement:Normal";
    let mut l = editor();
    behind(&mut l, "paper", &film(dir.path(), &SMALL));
    assert!(there(&l, size) && there(&l, place) && there(&l, moves));
    change(&mut l, |s| s.picture_moves = PictureMoves::Still);
    l.wait(500);
    assert!(there(&l, moves), "the way back");

    let same = halves(dir.path(), (1440, 1800));
    l.act(Action::Set(Setting::Theme(Intent::Picture(same.to_str().unwrap().into()))));
    l.wait(2000);
    assert!(!there(&l, size) && !there(&l, place) && !there(&l, moves));

    for (bytes, name) in [(&b"no picture"[..], "broken.gif"), (b"", "empty.png")] {
        let file = dir.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        l.act(Action::Set(Setting::Theme(Intent::Picture(file.to_str().unwrap().into()))));
        l.wait(2000);
        assert!(there(&l, "theme-picture-failed") && !there(&l, size), "{name}");
    }
    change(&mut l, |s| s.backdrop = Backdrop::Gradient);
    l.wait(1000);
    assert!(!there(&l, "theme-picture-failed"));
}

#[test]
fn the_place_of_a_picture_can_be_dragged_and_moved_with_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = editor();
    behind(&mut l, "paper", &halves(dir.path(), (1600, 400)));
    let at = l.find(&mark("theme-picture-place")).unwrap();
    // The last one begins beside the frame, which comes to the pointer and then stays in the middle.
    for (to, place) in [(-300., 0.), (300., 1.), (2., 0.5)] {
        l.step(&Step::Drag(Target::At(at.x, at.y), Target::At(at.x + to, at.y + 20.))).unwrap();
        l.wait(100);
        assert_eq!(style(&l).picture_at, [place, 0.5], "nothing is left over above and below");
    }
    l.frame(&[Event::Key(Key::Left)]);
    l.wait(100);
    assert_eq!(style(&l).picture_at, [0.45, 0.5]);
}

#[test]
fn a_line_says_when_light_and_dark_do_not_go_together() {
    let dir = tempfile::tempdir().unwrap();
    for (theme, light, note) in
        [("gravify", true, true), ("gravify", false, false), ("paper", true, false), ("paper", false, true)]
    {
        let mut l = editor();
        behind(&mut l, theme, &film(dir.path(), &Film { light, ..SMALL }));
        assert_eq!(l.find(&mark("theme-picture-note")).is_ok(), note, "{theme} {light}");
    }
}

#[test]
fn a_file_that_changes_or_goes_away_is_no_trouble() {
    let dir = tempfile::tempdir().unwrap();
    let file = film(dir.path(), &SMALL);
    let mut l = editor();
    behind(&mut l, "paper", &file);
    assert!(l.live(2.).len() >= MOVES * 2);
    // Another film in the same file.
    Film { light: false, frames: 5, ..SMALL }.write(&file).unwrap();
    l.wait(3000);
    assert!(l.find(&mark("theme-picture-note")).is_ok(), "it is dark now");
    std::fs::remove_file(&file).unwrap();
    l.wait(2000);
    let (before, count) = (l.pixels(), l.live(2.).len());
    assert!(count < 8 && l.pixels() == before, "the last frame stays: {count}");
    assert!(l.find(&mark("theme-picture-failed")).is_err());
}

fn area(l: &Lab, name: &str) -> Option<[f32; 4]> {
    l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect)
}

/// Of a picture that is as good as a line there was nothing to take hold of.
#[test]
fn a_banner_can_still_be_dragged_in_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    for (size, whole) in [((4000, 8), false), ((8, 4000), false), ((4000, 8), true)] {
        let mut l = editor();
        behind(&mut l, "paper", &halves(dir.path(), size));
        change(&mut l, |s| s.picture_size = if whole { PictureSize::Whole } else { PictureSize::Fill });
        l.wait(300);
        let [.., width, height] = area(&l, "theme-picture-place").unwrap();
        assert!(width >= 20. && height >= 20., "{size:?}: {width} x {height}");
    }
}

/// In a narrow window the switch stood further to the right than everything else, and the line about dragging was cut off.
#[test]
fn all_controls_of_the_editor_begin_in_one_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut hints = Vec::new();
    for (width, scale, language) in [(800, 1., "de"), (1107, 1.3, "tr"), (1440, 1., "en"), (1000, 0.7, "de")] {
        let setup = Setup { page: "/themes".into(), width, height: (2600. * scale) as u32, scale, ..Setup::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.act(Action::Set(Setting::Language(language.into())));
        behind(&mut l, "gravify", &film(dir.path(), &Film { size: (160, 120), ..SMALL }));
        let names = [
            "theme-picture",
            "theme-choice:Picture size:Fill",
            "theme-picture-place",
            "theme-choice:Movement:Normal",
            "theme-number:See-through panels",
            "theme-picture-note",
            "theme-number:Blur",
        ];
        let all = names.map(|name| area(&l, name).unwrap_or_else(|| panic!("no {name}")));
        let left = all[0][0];
        for (name, [x, _, wide, _]) in names.iter().zip(all) {
            assert!((x - left).abs() < 0.6, "{width} {language}: {name} begins at {x} and not at {left}");
            assert!(x + wide <= width as f32 / scale, "{width} {language}: {name} ends outside");
        }
        for (pair, name) in all.windows(2).zip(names) {
            // Chips may need a second line.
            let end = match name {
                "theme-choice:Picture size:Fill" => area(&l, "theme-choice:Picture size:Whole").unwrap(),
                "theme-choice:Movement:Normal" => area(&l, "theme-choice:Movement:Still").unwrap(),
                "theme-picture-place" => {
                    let hint = area(&l, "theme-picture-hint").unwrap();
                    if hint[1] > pair[0][1] + pair[0][3] {
                        hint
                    } else {
                        pair[0]
                    }
                }
                _ => pair[0],
            };
            let gap = pair[1][1] - end[1] - end[3];
            assert!((8. ..=32.).contains(&gap), "{width} {language}: {gap} below {name}");
        }
        hints.push(area(&l, "theme-picture-hint").unwrap()[2]);
        let switch = area(&l, "theme-animated").unwrap()[0];
        assert!((switch - left).abs() < 0.6, "{width} {language}: the switch is at {switch} and not at {left}");
    }
    assert!((hints[0] - hints[3]).abs() < 3., "the same words in a narrow and in a wide window: {hints:?}");
}

/// Somebody who goes through the themes quickly, with two own ones among them.
#[test]
fn themes_that_change_quickly_leave_the_right_picture_and_nothing_running() {
    let dir = tempfile::tempdir().unwrap();
    let file = film(dir.path(), &SMALL);
    let mut l = page("/");
    behind(&mut l, "paper", &file);
    l.act(Action::Set(Setting::Theme(Intent::Save)));
    let own = l.app().theme().0.id.clone();
    for name in ["nord", &own, "ember", "gravify", &own, "dribbblish", &own, "haze"].into_iter().cycle().take(40) {
        l.theme(name).unwrap();
        l.frame(&[]);
        l.frame(&[]);
    }
    l.theme(&own).unwrap();
    l.wait(2000);
    assert!(l.live(2.).len() >= MOVES * 2, "the film plays");
    l.theme("paper").unwrap();
    l.wait(2500);
    let count = l.live(2.).len();
    assert!(count < 8, "{count} frames without a film");
}
