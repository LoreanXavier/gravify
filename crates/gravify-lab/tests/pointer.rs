//! Everything that can be clicked shows the hand, on every page and panel. docs/spec/windows.md, 3.
use gravify_lab::{Lab, Pointed, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Dialog, RightPanel};
use gravify_ui::rust_glass::context::{Cursor, Sense};
use std::collections::BTreeMap;

/// What keeps the arrow, as in the official client, and where. An empty place is everywhere.
const ARROW: &[(&str, &str)] = &[
    // Rows that a click selects.
    ("tracklist-row", ""),
    ("tracklist-row-title", ""),
    ("queue-row", ""),
    ("columnheader", ""),
    // Names that can only be dragged.
    ("adaptiveEntityTitle", ""),
    ("h1", ""),
    ("topbar-title", ""),
    ("sticky-title", ""),
    ("topbar", "/artist/x/concerts"),
    // The bar of an episode is its name.
    ("action-bar-row", "/episode"),
    // Nothing opens before the album is out.
    ("entity-image", "/prerelease"),
    ("user-image", "/user"),
];

fn keeps_the_arrow(p: &Pointed, at: &str) -> bool {
    let r = p.rect;
    let (thin, long) = (r.width().min(r.height()), r.width().max(r.height()));
    // Scroll bars and their tracks, the buttons of the window and what lies behind a dialog.
    (thin <= 15. && (p.sense != Sense::Click || long >= 10. * thin))
        || (r.min.y == 0. && (r.width(), r.height()) == (45., 64.))
        || (r.width(), r.height()) == (1280., 900.)
        || ARROW
            .iter()
            .any(|(name, place)| (p.name == *name || p.is.iter().any(|n| n == name)) && at.starts_with(place))
}

#[derive(Default)]
struct Walk(BTreeMap<String, Vec<String>>, usize);

impl Walk {
    fn over(&mut self, at: &str, lab: &mut Lab) {
        for p in lab.cursors() {
            self.1 += 1;
            if p.cursor == Cursor::Default && !keeps_the_arrow(&p, at) {
                let r = p.rect;
                let r = [r.min.x, r.min.y, r.width(), r.height()].map(f32::round);
                self.0.entry(format!("{} ({:?})", p.name, p.sense)).or_default().push(format!("{at} {r:?}"));
            }
        }
    }

    fn done(self) {
        let places = self.0.values().map(Vec::len).sum::<usize>();
        let lines = self.0.iter().map(|(what, at)| format!("{what}: {} times, {}\n", at.len(), at[0]));
        assert!(self.0.is_empty(), "{places} of {} have no hand\n{}", self.1, lines.collect::<String>());
    }
}

fn lab(page: &str, right: Option<RightPanel>) -> Lab {
    Lab::new(&Setup { page: page.into(), width: 1280, height: 900, right, ..Default::default() })
        .unwrap_or_else(|e| panic!("{page}: {e}"))
}

/// The upper end of each page, then two screens further down.
fn pages(paths: &[&str]) {
    let mut walk = Walk::default();
    for path in paths {
        let mut l = lab(path, None);
        for screen in 0..3 {
            walk.over(&format!("{path} {screen}"), &mut l);
            l.step(&Step::Hover(Target::Name("main-view".into()))).unwrap();
            l.step(&Step::Wheel(7.)).unwrap();
            l.wait(500);
        }
    }
    walk.done();
}

#[test]
fn pages_to_start_from() {
    pages(&["/", "/search", "/search/recent", "/section/x", "/genre/x", "/content-feed", "/recents"]);
}

#[test]
fn pages_with_results() {
    pages(&[
        "/search/sun",
        "/search/sun/tracks",
        "/search/sun/albums",
        "/search/sun/artists",
        "/search/sun/podcastAndEpisodes",
    ]);
}

#[test]
fn pages_of_music() {
    pages(&[
        "/album/x",
        "/album/double",
        "/prerelease/upcoming",
        "/track/x",
        "/playlist/x",
        "/collection/tracks",
        "/collection/local-files",
    ]);
}

#[test]
fn pages_of_artists() {
    pages(&["/artist/x", "/artist/x/discography", "/artist/x/concerts", "/concerts", "/concert/evening"]);
}

#[test]
fn pages_of_spoken_things() {
    pages(&["/show/demo", "/episode/x", "/author/x", "/author/x/bibliography", "/collection/your-episodes"]);
}

#[test]
fn pages_of_people_and_the_program() {
    pages(&["/user/mira", "/top/tracks", "/top/artists", "/lyrics", "/preferences", "/themes", "/extensions"]);
}

#[test]
fn panels() {
    let mut walk = Walk::default();
    use RightPanel::*;
    for panel in [NowPlaying, FriendActivity, Queue, Devices] {
        let mut l = lab("/collection/tracks", Some(panel));
        for screen in 0..3 {
            walk.over(&format!("{panel:?} {screen}"), &mut l);
            l.step(&Step::Hover(Target::Name("right-sidebar".into()))).unwrap();
            l.step(&Step::Wheel(5.)).unwrap();
            l.wait(500);
        }
    }
    for page in ["/miniplayer", "/miniplayer/lyrics", "/miniplayer/queue"] {
        walk.over(page, &mut lab(page, None));
    }
    walk.done();
}

#[test]
fn windows_over_the_page() {
    let mut walk = Walk::default();
    let (song, list) = (Uri::track("x"), Uri::playlist("x"));
    for dialog in [
        Dialog::Artist(Uri::artist("x")),
        Dialog::Credits(song.clone()),
        Dialog::Share(song.clone()),
        Dialog::Embed(Uri::album("x")),
        Dialog::EditPlaylist(list.clone()),
        Dialog::RateShow(Uri::show("demo")),
        Dialog::Curate(song),
        Dialog::Shortcuts,
        Dialog::About,
        Dialog::ConfirmClearQueue,
        Dialog::UnsavedTheme,
        Dialog::SavePreset,
    ] {
        let mut l = lab("/artist/x", None);
        l.act(Action::ShowDialog(Some(dialog.clone())));
        l.wait(600);
        walk.over(&format!("{dialog:?}"), &mut l);
    }
    for (page, open) in [
        ("/concerts", "events-place"),
        ("/concerts", "Select dates"),
        ("/concerts", "events-genres"),
        ("/playlist/small", "watch-feed-entity-button"),
        ("/home?facet=watch", "watch-card"),
    ] {
        let mut l = lab(page, None);
        l.step(&Step::Click(Target::Name(open.into()))).unwrap();
        l.wait(1000);
        walk.over(open, &mut l);
    }
    let mut l = lab("/playlist/x", None);
    l.step(&Step::Click(Target::Name("more-button".into()))).unwrap();
    l.wait(400);
    walk.over("menu", &mut l);
    walk.done();
}
