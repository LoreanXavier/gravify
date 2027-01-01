//! One walk for each row of docs/interaction-parity.md about playlists, Liked Songs, albums and artists. The rows with
//! a walk of their own in `music.rs` are not repeated here.
use gravify_lab::{fonts_dir, Lab, Setup, Step, Target};
use gravify_model::{PlaylistItemContent, PlaylistPosition, Uri};
use gravify_state::{
    music::Sort, Action, Answer, Change, Command, Effect, Event, Failure, Query, RightPanel, Route, StartAt,
};

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1280, height: 900, ..Setup::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn visible(lab: &Lab, s: &str) -> bool {
    lab.find(&name(s)).is_ok()
}
fn click(lab: &mut Lab, s: &str) {
    lab.step(&Step::Click(name(s))).unwrap_or_else(|e| panic!("{s}: {e}"))
}
fn key(lab: &mut Lab, s: &str) {
    lab.step(&Step::Key(s.into())).unwrap()
}
fn wheel(lab: &mut Lab, notches: f32) {
    lab.step(&Step::Hover(name("main-view"))).unwrap();
    lab.step(&Step::Wheel(notches)).unwrap();
    lab.wait(400)
}
/// Scrolls until it is there.
fn reach(lab: &mut Lab, s: &str) {
    for _ in 0..60 {
        if visible(lab, s) {
            return;
        }
        wheel(lab, 2.)
    }
    panic!("{s} is nowhere on the page")
}
fn plays(lab: &Lab) -> usize {
    let starts = |e: &&Effect| matches!(e, Effect::Player(Command::PlayContext { .. } | Command::PlayItems { .. }));
    lab.effects().iter().filter(starts).count()
}
fn saves(lab: &Lab, uri: &Uri, on: bool) -> bool {
    lab.effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::Save { uris, to }) if uris.first() == Some(uri) && *to == on))
}
/// The message comes with the answer of the server.
fn answered(lab: &mut Lab, uri: &Uri, to: bool) {
    lab.event(Event::Changed(Change::Save { uris: [uri.clone()].into(), to }, Ok(None)));
    assert!(!lab.app().toasts.shown().is_empty());
}
/// Right click and drag of what stands for the page itself.
fn stands_for(lab: &mut Lab, place: Target, uri: &Uri) {
    lab.step(&Step::RightClick(place.clone())).unwrap_or_else(|e| panic!("{place:?}: {e}"));
    assert!(visible(lab, "context-menu"), "{place:?} has no menu");
    key(lab, "Escape");
    lab.step(&Step::Drag(place.clone(), Target::At(640., 700.))).unwrap();
    assert_eq!(lab.last_drag(), Some(uri), "{place:?} is not dragged");
}
fn menu_and_drag(lab: &mut Lab, mark: &str, uri: &Uri) {
    stands_for(lab, name(mark), uri)
}
/// The library shows covers under the same name.
fn cover(lab: &Lab) -> Target {
    let main = lab.outcome().elements.iter().find(|e| e.name == "main-view").unwrap().rect;
    let cover = lab.outcome().elements.iter().find(|e| e.name == "entity-image" && e.rect[0] > main[0]).unwrap().rect;
    Target::At(cover[0] + cover[2] / 2., cover[1] + cover[3] / 2.)
}

#[test]
fn pl2_the_title_of_a_foreign_list_does_nothing() {
    let mut lab = page("/playlist/public");
    click(&mut lab, "entityTitle");
    assert_eq!(lab.app().dialog, None);
    assert_eq!(lab.outcome().page, "/playlist/public");
}

#[test]
fn pl3_cover_and_title_have_the_menu_and_can_be_dragged() {
    let uri = Uri::playlist("public");
    for of_cover in [false, true] {
        let mut lab = page("/playlist/public");
        let place = if of_cover { cover(&lab) } else { name("entityTitle") };
        stands_for(&mut lab, place, &uri);
    }
}

#[test]
fn pl4_the_owner_leads_to_the_profile() {
    let mut lab = page("/playlist/public");
    click(&mut lab, "creator-link");
    lab.wait(500);
    assert!(lab.outcome().page.starts_with("/user/"), "{}", lab.outcome().page);
    assert!(visible(&lab, "user-image"));
}

#[test]
fn pl8_save_a_foreign_list() {
    let mut lab = page("/playlist/public");
    let uri = Uri::playlist("public");
    let on = lab.app().store.saved.get(&uri) == Some(true);
    click(&mut lab, "add-button");
    assert!(saves(&lab, &uri, !on));
    answered(&mut lab, &uri, !on);
}

#[test]
fn pl11_more_opens_the_menu_of_the_list() {
    let mut lab = page("/playlist/public");
    lab.step(&Step::RightClick(name("more-button"))).unwrap();
    assert!(!visible(&lab, "context-menu"));
    click(&mut lab, "more-button");
    assert!(visible(&lab, "context-menu"));
}

/// Its tooltip stays away until the pointer has left the button.
#[test]
fn the_button_of_a_closed_menu_shows_no_tooltip() {
    let mut lab = page("/playlist/public");
    lab.step(&Step::Hover(name("more-button"))).unwrap();
    lab.wait(1500);
    assert!(visible(&lab, "hover-or-focus-tooltip"));
    click(&mut lab, "more-button");
    lab.wait(500);
    key(&mut lab, "Escape");
    lab.wait(1500);
    assert!(!visible(&lab, "context-menu"));
    assert!(!visible(&lab, "hover-or-focus-tooltip"));
}

#[test]
fn pl13_escape_clears_and_closes_the_search() {
    let mut lab = page("/playlist/small");
    let all = rows(&mut lab);
    key(&mut lab, "ctrl+f");
    lab.step(&Step::Type("Northern".into())).unwrap();
    assert!(rows(&mut lab) < all);
    key(&mut lab, "Escape");
    lab.wait(500);
    assert_eq!(rows(&mut lab), all);
    assert!(!visible(&lab, "searchbox"));
}

/// Height of the list, which stands for the number of its rows.
fn rows(lab: &mut Lab) -> i32 {
    lab.wait(300);
    lab.outcome().elements.iter().find(|e| e.name == "track-rows").map_or(0, |e| e.rect[3] as i32)
}

#[test]
fn pl14_typing_into_the_search_drops_the_selection() {
    let mut lab = page("/playlist/small");
    click(&mut lab, "tracklist-row-title");
    assert!(visible(&lab, "selected-track-row"));
    key(&mut lab, "ctrl+f");
    lab.step(&Step::Type("a".into())).unwrap();
    lab.wait(300);
    assert!(!visible(&lab, "selected-track-row"));
}

#[test]
fn pl15_clearing_the_search_scrolls_back_to_the_selected_row() {
    let mut lab = page("/playlist/large");
    key(&mut lab, "ctrl+f");
    lab.step(&Step::Type("Northern Lights".into())).unwrap();
    lab.wait(500);
    click(&mut lab, "tracklist-row-title#2");
    // The cross at the end of the field.
    let field = lab.outcome().elements.iter().find(|e| e.name == "searchbox").unwrap().rect;
    lab.step(&Step::Click(Target::At(field[0] + field[2] - 16., field[1] + 16.))).unwrap();
    assert!(!visible(&lab, "searchbox"));
    lab.wait(500);
    assert!(visible(&lab, "selected-track-row"));
}

#[test]
fn pl16_a_view_leaves_the_menu_open_and_an_order_closes_it() {
    let mut lab = page("/playlist/small");
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Compact");
    assert!(lab.app().music.compact);
    assert!(visible(&lab, "menu-item: List"));
    click(&mut lab, "menu-item: List");
    assert!(!lab.app().music.compact);
    click(&mut lab, "menu-item: Title");
    assert_eq!(lab.app().music.by, Sort::Title);
    assert!(!visible(&lab, "context-menu"));
}

#[test]
fn pl21_and_pl23_a_recommended_song_plays_and_its_artist_is_a_link() {
    let mut lab = page("/playlist/empty");
    reach(&mut lab, "recommended-track");
    lab.step(&Step::DoubleClick(name("tracklist-row-title"))).unwrap();
    assert_eq!(plays(&lab), 1);
    click(&mut lab, "recommended-artist");
    assert!(lab.outcome().page.starts_with("/artist/"), "{}", lab.outcome().page);
}

#[test]
fn recommended_songs_answer_like_the_rows_of_the_list() {
    let mut lab = page("/playlist/small");
    reach(&mut lab, "add-recommendation#1");
    let row = |n: usize| name(&if n == 0 { "recommended-track".into() } else { format!("recommended-track#{n}") });
    assert!(visible(&lab, "recommended-why"));

    // The pointer brings out the button to play, on the cover.
    lab.step(&Step::Hover(name("recommended-why"))).unwrap();
    lab.wait(400);
    assert!(!visible(&lab, "row-play-button"));
    lab.step(&Step::Hover(row(1))).unwrap();
    let play = lab.find(&name("row-play-button")).unwrap();
    assert!((play.y - lab.find(&row(1)).unwrap().y).abs() < 1.);

    // One click selects the row, with Shift the ones in between too.
    lab.step(&Step::Click(row(0))).unwrap();
    assert!(visible(&lab, "selected-track-row") && !visible(&lab, "selected-track-row#1"));
    lab.step(&Step::ModifiedClick("shift".into(), row(2))).unwrap();
    assert!(visible(&lab, "selected-track-row#2") && !visible(&lab, "selected-track-row#3"));
    assert_eq!(plays(&lab), 0);

    // The button plays this song, and the others after it.
    lab.step(&Step::Hover(row(1))).unwrap();
    click(&mut lab, "row-play-button");
    let started = lab.effects().iter().rev().find_map(|e| match e {
        Effect::Player(Command::PlayItems { context, items, start, .. }) => {
            Some((context.clone(), items.len(), *start))
        }
        _ => None,
    });
    assert_eq!(started, Some((None, 5, 1)));

    // The menu of a song has no order to take it out of the playlist.
    lab.step(&Step::RightClick(row(1))).unwrap();
    assert!(visible(&lab, "menu-item: Add to queue") && !visible(&lab, "menu-item: Remove from this playlist"));
    key(&mut lab, "Escape");

    // An added song goes to the end of the playlist and leaves the recommendations.
    let songs = lab.app().store.recommendations.view(&(Uri::playlist("small"), 0)).ready().unwrap().clone();
    click(&mut lab, "add-recommendation");
    let change = lab
        .effects()
        .iter()
        .rev()
        .find_map(|e| match e {
            Effect::Change(c @ Change::AddToPlaylist { items, .. }) if items[..] == [songs[0].uri.clone()] => {
                Some(c.clone())
            }
            _ => None,
        })
        .expect("it is added");
    lab.event(Event::Changed(change, Ok(None)));
    wheel(&mut lab, 20.);
    assert!(visible(&lab, "add-recommendation#3") && !visible(&lab, "add-recommendation#4"));
    click(&mut lab, "tracklist-row-album");
    assert!(lab.outcome().page.starts_with("/album/"), "{}", lab.outcome().page);
}

#[test]
fn a_double_click_adds_a_recommended_song_once() {
    let mut lab = page("/playlist/empty");
    let adds = |lab: &Lab| {
        let of = |e: &Effect| match e {
            Effect::Change(c @ Change::AddToPlaylist { .. }) => Some(c.clone()),
            _ => None,
        };
        lab.effects().iter().filter_map(of).collect::<Vec<_>>()
    };
    reach(&mut lab, "add-recommendation");
    lab.step(&Step::DoubleClick(name("add-recommendation"))).unwrap();
    assert_eq!(adds(&lab).len(), 1);
    // It did not arrive, so the button works again.
    let change = adds(&lab).remove(0);
    lab.event(Event::Changed(change, Err(Failure::Offline)));
    click(&mut lab, "add-recommendation");
    assert_eq!(adds(&lab).len(), 2);
}

#[test]
fn when_most_recommendations_are_added_new_ones_come_once() {
    let tall = Setup { page: "/playlist/empty".into(), width: 1280, height: 1500, ..Setup::default() };
    let mut lab = Lab::new(&tall).unwrap();
    reach(&mut lab, "add-recommendation");
    let playlist = Uri::playlist("empty");
    let asked = |lab: &Lab| {
        let of = |q: &Query| matches!(q, Query::Recommendations(_, n, ..) if *n > 1).then(|| q.clone());
        lab.requests().iter().filter_map(of).collect::<Vec<_>>()
    };
    let query = |n| Query::Recommendations(playlist.clone(), n, [].into(), 20);
    let mut songs = lab.app().store.recommendations.view(&(playlist.clone(), 0)).ready().unwrap().clone();
    let one = songs[0].clone();
    songs = (0..20).map(|n| gravify_model::Track { uri: Uri::track(&format!("offered{n}")), ..one.clone() }).collect();
    let tracks = |songs: &[gravify_model::Track]| {
        let page = gravify_model::Page { items: songs.to_vec(), ..Default::default() };
        Ok(Answer::Tracks(page))
    };
    lab.hold_answers(true);
    reach(&mut lab, "refresh-button");
    click(&mut lab, "refresh-button");
    lab.event(Event::Answer(query(1), tracks(&songs)));
    assert!(visible(&lab, "add-recommendation#9"));
    let add = |lab: &mut Lab, songs: &[gravify_model::Track]| {
        let items = songs.iter().map(|s| s.uri.clone()).collect();
        let at = PlaylistPosition::Bottom;
        let change = Change::AddToPlaylist { playlist: playlist.clone(), name: "P".into(), items, at };
        lab.event(Event::Changed(change, Ok(None)));
    };
    add(&mut lab, &songs[..10]);
    assert!(visible(&lab, "add-recommendation#9"));
    add(&mut lab, &songs[10..11]);
    lab.wait(100);
    // The nine that are left stay until the answer is there.
    assert!(visible(&lab, "add-recommendation#8") && !visible(&lab, "add-recommendation#9"));
    // An answer with songs that are in the playlist already is no reason to ask again and again.
    lab.event(Event::Answer(query(2), tracks(&songs[..11])));
    lab.wait(200);
    assert!(visible(&lab, "add-recommendation#8"));
    lab.hold_answers(false);
    lab.wait(500);
    assert_eq!(asked(&lab).len(), 1, "{:?}", asked(&lab));
}

#[test]
fn pl24_pl25_a15_ar22_the_bar_at_the_top_plays_and_its_title_stands_for_the_page() {
    for (path, uri) in
        [("/playlist/public", Uri::playlist("public")), ("/album/x", Uri::album("x")), ("/artist/x", Uri::artist("x"))]
    {
        let mut lab = page(path);
        wheel(&mut lab, 8.);
        assert_eq!(plays(&lab), 0);
        let bar = lab.outcome().elements.iter().find(|e| e.name == "topbar").unwrap().rect;
        lab.step(&Step::Click(Target::At(bar[0] + 40., bar[1] + 32.))).unwrap();
        assert_eq!(plays(&lab), 1, "{path}");
        menu_and_drag(&mut lab, "topbar-title", &uri);
    }
}

/// Nothing plays, so the button writes down the choice of the list.
fn shuffles(lab: &Lab, list: Uri) -> bool {
    lab.effects().contains(&Effect::Change(Change::ListShuffle { list, to: gravify_state::Shuffle::On }))
}

#[test]
fn pl26_liked_songs_play_shuffle_search_and_sort() {
    let mut lab = page("/collection/tracks");
    click(&mut lab, "play-button");
    assert_eq!(plays(&lab), 1);
    click(&mut lab, "shuffle-button");
    assert!(shuffles(&lab, Uri::liked_songs()));
    click(&mut lab, "combobox");
    assert!(!visible(&lab, "menu-item: Custom order"));
    click(&mut lab, "menu-item: Title");
    assert_eq!(lab.app().music.by, Sort::Title);
    let all = rows(&mut lab);
    click(&mut lab, "search-button");
    lab.step(&Step::Type("Northern".into())).unwrap();
    assert!(rows(&mut lab) < all);
}

#[test]
fn a3_a4_cover_and_title_of_an_album() {
    let uri = Uri::album("x");
    for mark in ["cover-art-image", "album-title"] {
        menu_and_drag(&mut page("/album/x"), mark, &uri);
    }
    let mut lab = page("/album/x");
    click(&mut lab, "album-title");
    assert_eq!((lab.outcome().page.as_str(), lab.app().dialog.is_none()), ("/album/x", true));
    assert!(!visible(&lab, "cover-art-modal"));
}

#[test]
fn a5_a6_a10_artist_play_shuffle_and_more_of_an_album() {
    let mut lab = page("/album/x");
    click(&mut lab, "play-button");
    assert_eq!(plays(&lab), 1);
    click(&mut lab, "shuffle-button");
    assert!(shuffles(&lab, Uri::album("x")));
    click(&mut lab, "more-button");
    assert!(visible(&lab, "context-menu"));
    key(&mut lab, "Escape");
    click(&mut lab, "creator-link");
    assert!(lab.outcome().page.starts_with("/artist/"));
}

#[test]
fn a8_save_an_album_and_take_it_out_again() {
    let mut lab = page("/album/x");
    let uri = Uri::album("x");
    let on = lab.app().store.saved.get(&uri) == Some(true);
    click(&mut lab, "add-button");
    assert!(saves(&lab, &uri, !on));
    answered(&mut lab, &uri, !on);
}

#[test]
fn a11_a_view_leaves_the_menu_of_an_album_open() {
    let mut lab = page("/album/x");
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Compact");
    assert!(lab.app().music.compact_album);
    assert!(visible(&lab, "menu-item: List"));
    key(&mut lab, "Escape");
    assert!(!visible(&lab, "context-menu"));
}

#[test]
fn a13_the_other_editions_open_from_the_keyboard() {
    let mut lab = page("/album/x");
    reach(&mut lab, "more-releases");
    // Backwards, since the long library comes before the page.
    let focused = |lab: &Lab| lab.outcome().elements.iter().any(|e| e.name == "focused-more-releases");
    for _ in 0..60 {
        key(&mut lab, "shift+Tab");
        if focused(&lab) {
            break;
        }
    }
    assert!(focused(&lab));
    key(&mut lab, "Enter");
    assert!(visible(&lab, "context-menu"));
}

#[test]
fn a14_more_by_the_artist_leads_to_the_discography() {
    let mut lab = page("/album/x");
    reach(&mut lab, "see-all-link");
    click(&mut lab, "see-all-link");
    assert!(lab.outcome().page.ends_with("/discography/all"), "{}", lab.outcome().page);
}

#[test]
fn ar1_ar2_ar4_the_banner_and_the_listeners_do_nothing_and_the_name_stands_for_the_artist() {
    let mut lab = page("/artist/x");
    let banner = lab.outcome().elements.iter().find(|e| e.name == "entity-header").unwrap().rect;
    lab.step(&Step::Click(Target::At(banner[0] + banner[2] - 40., banner[1] + 40.))).unwrap();
    click(&mut lab, "artist-monthly-listeners");
    lab.wait(300);
    assert_eq!(lab.outcome().page, "/artist/x");
    assert!(!visible(&lab, "artist-about"));
    menu_and_drag(&mut lab, "adaptiveEntityTitle", &Uri::artist("x"));
}

#[test]
fn ar5_ar7_ar10_play_shuffle_and_more_of_an_artist() {
    let mut lab = page("/artist/x");
    click(&mut lab, "play-button");
    assert_eq!(plays(&lab), 1);
    click(&mut lab, "shuffle-button");
    assert!(shuffles(&lab, Uri::artist("x")));
    click(&mut lab, "more-button");
    assert!(visible(&lab, "context-menu"));
}

#[test]
fn ar9_unblocking_brings_play_and_follow_back() {
    let mut lab = page("/artist/banned");
    assert!(!visible(&lab, "follow-button"));
    click(&mut lab, "ban-button");
    lab.wait(300);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Hide { to: false, .. }))));
}

#[test]
fn ar12_ar13_the_cards_beside_the_popular_songs() {
    let mut lab = page("/artist/x");
    reach(&mut lab, "saved-tracks-link");
    click(&mut lab, "saved-tracks-link");
    assert_eq!(lab.outcome().page, "/artist/x/saved");
    let mut lab = page("/artist/x");
    let pick = lab.app().store.artists.view(&Uri::artist("x")).ready().unwrap().pick.clone().unwrap().uri;
    reach(&mut lab, "artist-pick");
    click(&mut lab, "artist-pick");
    assert_eq!(lab.outcome().page, format!("/playlist/{}", pick.id()));
}

#[test]
fn ar15_the_discography_lines_up_with_the_page() {
    let mut lab = page("/artist/x");
    reach(&mut lab, "Singles and EPs");
    let all = lab.outcome().elements;
    let of = |name: &str| all.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).rect;
    let title =
        all.iter().filter(|e| e.name == "h2").map(|e| e.rect).rfind(|r| r[1] < of("Singles and EPs")[1]).unwrap();
    // The chips start 45 px below the heading, the link ends where the content does.
    assert!((of("Singles and EPs")[1] - title[1] - 45.).abs() < 1., "{title:?}");
    let card = all.iter().filter(|e| e.name == "card-image" && e.rect[1] > title[1]).map(|e| e.rect);
    let left = card.map(|r| r[0]).fold(f32::MAX, f32::min);
    assert!((left - title[0]).abs() < 1., "{left} {title:?}");
}

#[test]
fn show_all_ends_at_the_same_edge_on_every_shelf() {
    for path in ["/artist/x", "/user/mira"] {
        let mut lab = page(path);
        let mut ends = Vec::new();
        for _ in 0..12 {
            let links = lab.outcome().elements.into_iter().filter(|e| e.name == "see-all-link");
            ends.extend(links.map(|e| e.rect[0] + e.rect[2]));
            wheel(&mut lab, 3.);
        }
        // The margins of the shelves differ by less than 2 px.
        assert!(ends.len() > 1 && ends.iter().all(|x| (x - ends[0]).abs() < 2.), "{path}: {ends:?}");
    }
}

#[test]
fn ar15_ar16_the_chips_change_the_shelf_and_show_all_follows() {
    let mut lab = page("/artist/x");
    reach(&mut lab, "Singles and EPs");
    click(&mut lab, "Singles and EPs");
    lab.wait(200);
    click(&mut lab, "see-all-link");
    assert_eq!(lab.outcome().page, "/artist/x/discography/single");
}

#[test]
fn ar18_all_concerts() {
    let mut lab = page("/artist/x");
    reach(&mut lab, "concerts-link");
    click(&mut lab, "concerts-link");
    assert_eq!(lab.outcome().page, "/artist/x/concerts");
}

#[test]
fn ar20_links_of_the_about_window_open_the_browser() {
    let mut lab = page("/artist/x");
    reach(&mut lab, "about-card");
    click(&mut lab, "about-card");
    lab.step(&Step::Hover(name("artist-about"))).unwrap();
    lab.step(&Step::Wheel(6.)).unwrap();
    lab.wait(400);
    click(&mut lab, "artist-link");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));
}

#[test]
fn ar24_ar25_the_discography_sorts_and_leads_to_albums() {
    let mut lab = page("/artist/x/discography");
    lab.wait(500);
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Name");
    assert!(lab.app().music.by_name);
    assert!(!visible(&lab, "context-menu"));
    lab.wait(500);
    for mark in ["release-name", "release-image"] {
        click(&mut lab, mark);
        assert!(lab.outcome().page.starts_with("/album/"), "{mark}");
        lab.step(&Step::Back).unwrap();
        lab.wait(500);
    }
}

#[test]
fn a_row_shows_what_the_songs_hold() {
    // The walks above rely on songs with badges, so the lab has to have them.
    let lab = page("/playlist/small");
    let list = lab.app().store.playlists.view(&Uri::playlist("small")).ready().unwrap();
    let songs = || {
        list.rows.loaded().filter_map(|(_, row)| match &row.content {
            PlaylistItemContent::Track(t) => Some(t),
            _ => None,
        })
    };
    assert!(songs().any(|t| t.explicit) && songs().any(|t| t.has_video));
}

/// The player reports the second song of the album.
fn now_playing(lab: &mut Lab, uri: &Uri) {
    let song = lab.app().store.albums.view(uri).ready().unwrap().rows.get(1).unwrap().clone();
    let mut report = gravify_lab::fake::playing();
    let was = report.playing.take().unwrap();
    let item = PlaylistItemContent::Track(Box::new(song));
    report.playing =
        Some(std::sync::Arc::new(gravify_state::player::Playing { item, uid: was.uid.clone(), kind: was.kind }));
    report.is_playing = true;
    lab.event(Event::Player(Box::new(report)));
    lab.wait(100)
}
fn pauses(lab: &Lab) -> usize {
    lab.effects().iter().filter(|e| matches!(e, Effect::Player(Command::Pause | Command::Resume))).count()
}

#[test]
fn t10_two_clicks_on_the_row_that_plays_start_it_again() {
    let mut lab = page("/album/x");
    now_playing(&mut lab, &Uri::album("x"));
    let (started, paused) = (plays(&lab), pauses(&lab));
    lab.step(&Step::DoubleClick(name("tracklist-row#1"))).unwrap();
    assert_eq!((plays(&lab), pauses(&lab)), (started + 1, paused));
    // The button in front of the song still pauses it.
    let row = lab.find(&name("tracklist-row#1")).unwrap();
    let left = lab.outcome().elements.iter().filter(|e| e.name == "tracklist-row").nth(1).unwrap().rect[0];
    lab.step(&Step::Click(Target::At(left + 28., row.y))).unwrap();
    assert_eq!((plays(&lab), pauses(&lab)), (started + 1, paused + 1));
}

#[test]
fn t31_enter_does_not_play_the_focused_row() {
    for path in ["/playlist/small", "/album/x", "/collection/tracks"] {
        let mut lab = page(path);
        click(&mut lab, "tracklist-row-title#1");
        key(&mut lab, "Down");
        assert!(visible(&lab, "focused-track-row"));
        let started = plays(&lab);
        key(&mut lab, "Enter");
        assert_eq!((plays(&lab), pauses(&lab)), (started, 0), "{path}");
    }
}

#[test]
fn t41_a_column_title_sorts_up_then_down_then_not_at_all() {
    use Sort::*;
    let title = [(Title, false), (Title, true), (Artist, false), (Artist, true)];
    for (path, column, expected) in [
        ("/playlist/small", 1, [&title[..], &[(Custom, false)]].concat()),
        ("/playlist/small", 3, vec![(Added, false), (Added, true), (Custom, false)]),
        // Liked Songs have no order of their own.
        ("/collection/tracks", 1, [&title[..], &title[..1]].concat()),
        ("/collection/tracks", 2, vec![(Album, false), (Album, true), (Album, false)]),
        ("/playlist/small", 0, vec![(Custom, false)]),
    ] {
        let mut lab = page(path);
        let seen: Vec<_> = (0..expected.len())
            .map(|_| {
                click(&mut lab, &format!("columnheader#{column}"));
                lab.wait(500);
                (lab.app().music.by, lab.app().music.descending)
            })
            .collect();
        assert_eq!(seen, expected, "{path}, column {column}");
    }
}

/// Where the songs dragged from the library to the third row of the list go.
fn dropped(lab: &mut Lab) -> PlaylistPosition {
    let before = lab.effects().len();
    lab.step(&Step::Drag(name("library-item#4"), name("tracklist-row#2"))).unwrap();
    let added = lab.effects()[before..].iter().find_map(|e| match e {
        Effect::Change(Change::AddToPlaylist { at, .. }) => Some(at.clone()),
        _ => None,
    });
    added.expect("nothing was added")
}

#[test]
fn pl18_a_sorted_list_takes_songs_only_at_its_end() {
    let mut lab = page("/playlist/small");
    assert_ne!(dropped(&mut lab), PlaylistPosition::Bottom);
    let mut lab = page("/playlist/small");
    click(&mut lab, "combobox");
    click(&mut lab, "menu-item: Title");
    lab.wait(500);
    assert_eq!(lab.app().music.by, Sort::Title);
    assert_eq!(dropped(&mut lab), PlaylistPosition::Bottom);
}

#[test]
fn pl28_the_page_of_liked_songs_takes_no_songs() {
    let saves = |lab: &Lab| lab.effects().iter().filter(|e| matches!(e, Effect::Change(Change::Save { .. }))).count();
    let mut lab = page("/collection/tracks");
    lab.step(&Step::Drag(name("tracklist-row-title#1"), name("entity-header"))).unwrap();
    assert!(lab.last_drag().is_some());
    lab.step(&Step::Drag(name("cover-art-button"), name("track-rows"))).unwrap();
    assert_eq!(saves(&lab), 0);
}

#[test]
fn ar14_a_music_video_as_pick_plays_and_shows() {
    let mut lab = page("/artist/video");
    assert_eq!(lab.app().panels.right_panel.open(), None);
    reach(&mut lab, "artist-pick");
    let started = plays(&lab);
    click(&mut lab, "artist-pick");
    assert_eq!(plays(&lab), started + 1);
    assert_eq!(lab.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    assert_eq!(lab.outcome().page, "/artist/video");
    // Any other pick has a page.
    let mut lab = page("/artist/x");
    reach(&mut lab, "artist-pick");
    click(&mut lab, "artist-pick");
    assert!(lab.outcome().page.starts_with("/playlist/"));
}

#[test]
fn ar17_a_concert_has_a_page() {
    for from in ["/artist/x", "/artist/x/concerts"] {
        let mut lab = page(from);
        reach(&mut lab, "concert");
        click(&mut lab, "concert");
        lab.wait(500);
        assert!(lab.outcome().page.starts_with("/concert/"), "{from}: {}", lab.outcome().page);
        assert!(!lab.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));
        assert!(visible(&lab, "concert-page"));
    }
}

#[test]
fn g1_a_song_address_opens_its_album_and_plays_the_song() {
    let mut lab = page("/album/x");
    let uri = lab.app().store.albums.view(&Uri::album("x")).ready().unwrap().rows.get(9).unwrap().uri.clone();
    assert!(!lab.app().player.is_playing.get());
    lab.act(Action::Go(Route::Browse.into()));
    lab.act(Action::Go(Route::Track(uri.id().into()).into()));
    lab.wait(600);
    assert_eq!(lab.app().page().route, Route::Album("x".into()));
    assert_eq!(lab.app().page().param("highlight"), Some(uri.as_str()));
    let all = lab.outcome().elements;
    let of = |name: &str| all.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).rect;
    let (row, view) = (of("selected-track-row"), of("main-view"));
    assert!(lab.app().scroll_top > 0.);
    assert!(row[1] >= view[1] && row[1] + row[3] <= view[1] + view[3] + 1., "{row:?} is not in {view:?}");
    let play = Command::PlayContext {
        uri: Uri::album("x"),
        start: Some(StartAt::Item(uri)),
        shuffle: Some(gravify_state::Shuffle::Off),
    };
    assert_eq!(lab.effects().iter().filter(|e| **e == Effect::Player(play.clone())).count(), 1);
    // The song took no place in the history.
    lab.act(Action::Travel(-1));
    lab.wait(300);
    assert_eq!(lab.app().page().route, Route::Browse);
    assert_eq!(plays(&lab), 1);
}

#[test]
fn g2_a_song_address_leaves_what_plays_alone() {
    let mut lab = page("/home");
    let mut playing = gravify_lab::fake::playing();
    playing.is_playing = true;
    lab.event(Event::Player(Box::new(playing)));
    lab.act(Action::Go(Route::Track("x".into()).into()));
    lab.wait(300);
    assert!(matches!(lab.app().page().route, Route::Album(_)));
    assert_eq!(plays(&lab), 0);
}

#[test]
fn g3_a_video_opens_its_artist_and_a_song_without_an_album_nothing() {
    let mut lab = page("/home");
    lab.act(Action::Go(Route::Track("video".into()).into()));
    lab.wait(300);
    assert!(matches!(lab.app().page().route, Route::Artist(..)));
    let one = |e: &Effect| matches!(e, Effect::Player(Command::PlayItems { context: None, items, .. }) if **items == [Uri::track("video")]);
    assert!(lab.effects().iter().any(one));
    let mut lab = page("/track/solo");
    lab.wait(300);
    assert_eq!(lab.app().page().route, Route::Track("solo".into()));
    assert_eq!(plays(&lab), 0);
}

#[test]
fn ar13_the_blocks_of_an_artist_stand_next_to_each_other() {
    let boxes = |width: u32, artist: &str| {
        let setup = Setup { page: format!("/artist/{artist}"), width, height: 1000, ..Setup::default() };
        let mut lab = Lab::new(&setup).unwrap();
        reach(&mut lab, "artist-pick");
        let all = lab.outcome().elements;
        let of = |name: &str| all.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("{name}")).rect;
        let pick = of("artist-pick");
        let below = all.iter().filter(|e| e.name == "h2").map(|e| e.rect[1]).find(|y| *y > pick[1] + pick[3]);
        (of("saved-tracks-link"), pick, below)
    };
    // One line, 24 px apart, the first as wide as half of the line.
    let (liked, pick, _) = boxes(1440, "x");
    if fonts_dir().is_some() || liked[1] == pick[1] {
        assert_eq!(liked[1], pick[1]);
        assert!((pick[0] - liked[0] - liked[2] - 24.).abs() < 1., "{liked:?} {pick:?}");
    } else {
        // The pick is as wide as its words. In wider letters it has no room there and goes below.
        assert!(pick[2] > liked[2] && pick[0] == liked[0] && pick[1] > liked[1] + liked[3], "{liked:?} {pick:?}");
    }
    // A pick with a picture is 343 px wide, which is too much for the narrow place next to the songs.
    let (liked, pick, below) = boxes(1920, "pick-release");
    assert_eq!((pick[2], pick[3]), (343., 250.));
    assert!((pick[0] - liked[0]).abs() < 1.);
    assert!((pick[1] - liked[1] - 88. - 24. - 45.).abs() < 1., "{liked:?} {pick:?}");
    // The songs stand beside three rows. The two empty ones still have their gaps of 24 px.
    let gap = below.unwrap() - pick[1] - pick[3];
    assert!((gap - 48. - 40. - 19.).abs() < 1., "{gap}");
}

#[test]
fn narrow_public_playlist_keeps_the_sort_button_in_reach() {
    let mut lab =
        Lab::new(&Setup { page: "/playlist/public".into(), width: 800, height: 600, ..Setup::default() }).unwrap();
    lab.act(Action::Set(gravify_state::Setting::Language("tr".into())));
    lab.wait(500);
    let marks = lab.outcome().elements;
    let picker = marks.iter().find(|m| m.name == "combobox").unwrap();
    assert_eq!(picker.rect, picker.visible);
    click(&mut lab, "combobox");
    assert!(visible(&lab, "context-menu"));
}

#[test]
fn find_more_ends_at_the_playlist_margin_in_turkish() {
    let mut lab = page("/playlist/small");
    lab.act(Action::Set(gravify_state::Setting::Language("tr".into())));
    lab.wait(500);
    reach(&mut lab, "find-more");
    let marks = lab.outcome().elements;
    let right = |name: &str| {
        let r = marks.iter().find(|m| m.name == name).unwrap().rect;
        r[0] + r[2]
    };
    assert!((right("find-more") - right("action-bar-row")).abs() < 1.);
}

#[test]
fn opening_a_playlist_filter_reveals_the_field_and_its_clear_button() {
    let mut lab =
        Lab::new(&Setup { page: "/playlist/public".into(), width: 800, height: 600, ..Setup::default() }).unwrap();
    lab.theme("gravify/Night").unwrap();
    click(&mut lab, "search-button");
    lab.step(&Step::Type("tea".into())).unwrap();
    lab.wait(600);
    let marks = lab.outcome().elements;
    let field = marks.iter().find(|m| m.name == "searchbox").unwrap();
    assert_eq!(field.visible, field.rect);
    let [x, y, w, h] = field.rect;
    lab.step(&Step::Click(Target::At(x + w - 16., y + h / 2.))).unwrap();
    lab.wait(700);
    assert!(!visible(&lab, "searchbox"));
    let marks = lab.outcome().elements;
    let play = marks.iter().find(|m| m.name == "play-button").unwrap();
    assert_eq!(play.visible, play.rect);
}
