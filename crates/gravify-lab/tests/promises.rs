use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::SearchTab;
use gravify_state::{music, Action, Answer, Location};

/// The service counts a thousand and has one page. Somebody scrolls on while the network is slow, or all are needed to
/// put them in order, so several pages are on their way. They all come back empty.
#[test]
fn a_list_that_promises_more_than_there_is_ends_where_it_ends() {
    for (page, by_name) in [
        ("/search/o/tracks", false),
        ("/search/o/artists", false),
        ("/search/o/episodes", false),
        ("/artist/x/discography/all", false),
        ("/artist/x/discography/all", true),
    ] {
        for far in [27., 40.] {
            let mut lab = Lab::new(&Setup::default()).unwrap();
            lab.without_pictures();
            lab.bend_answers(Box::new(|answer| match answer {
                Answer::Search(mut found) => {
                    if found.tracks.offset > 0 {
                        found.tracks.items.clear();
                        found.artists.items.clear();
                        found.episodes.items.clear();
                    }
                    (found.tracks.total, found.artists.total) = (Some(1000), Some(1000));
                    found.episodes.total = Some(1000);
                    Answer::Search(found)
                }
                Answer::Discography(mut releases) => {
                    if releases.offset > 0 {
                        releases.items.clear();
                    }
                    releases.total = Some(1000);
                    Answer::Discography(releases)
                }
                other => other,
            }));
            lab.act(Action::Music(music::Setting::DiscographyByName(by_name)));
            lab.act(Action::Go(Location::parse(page).unwrap()));
            lab.wait(300);
            lab.step(&Step::Hover(Target::At(700., 500.))).unwrap();
            lab.hold_answers(true);
            for _ in 0..4 {
                lab.step(&Step::Wheel(far)).unwrap();
                lab.wait(600);
            }
            lab.hold_answers(false);
            lab.wait(300);
            let store = &lab.app().store;
            let found = |tab| store.search.view(&("o".into(), tab)).ready().map(|l| l.rows.len());
            let releases = store.discographies.values().next().map(|l| l.rows.len());
            let (there, all) = match page.rsplit('/').next() {
                Some("tracks") => (found(SearchTab::Tracks), 20),
                Some("artists") => (found(SearchTab::Artists), 30),
                Some("episodes") => (found(SearchTab::Episodes), 30),
                _ => (releases, 20),
            };
            assert_eq!(there, Some(all), "{page}, {far}");
            // It can be used afterwards as well.
            for way in [-200., 200.] {
                lab.step(&Step::Wheel(way)).unwrap();
                lab.wait(300);
            }
        }
    }
}
