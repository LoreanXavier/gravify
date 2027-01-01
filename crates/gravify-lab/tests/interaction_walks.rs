//! Additional interaction-parity walks and regression tests.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::{Episode, PlaylistItemContent, Track, Uri};
use gravify_state::{
    player::{Context, Playing},
    Action, Change, Command, Device, Dialog, Effect, Event, PlayingKind, RightPanel, Route, UserPage,
};
use gravify_ui::WindowRequest;
use std::sync::Arc;

fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), ..Default::default() }).unwrap()
}
fn panel(right: RightPanel) -> Lab {
    Lab::new(&Setup { page: "/album/x".into(), right: Some(right), ..Default::default() }).unwrap()
}
fn click(l: &mut Lab, s: &str) {
    l.step(&Step::Click(name(s))).unwrap();
}
fn hover(l: &mut Lab, s: &str) {
    l.step(&Step::Hover(name(s))).unwrap();
}
fn key(l: &mut Lab, s: &str) {
    l.step(&Step::Key(s.into())).unwrap();
}
fn seen(l: &Lab, s: &str) -> bool {
    l.find(&name(s)).is_ok()
}
fn wait_for(l: &mut Lab, s: &str) {
    let start = std::time::Instant::now();
    while !seen(l, s) {
        assert!(start.elapsed().as_secs() < 20, "{s} did not appear");
        std::thread::sleep(std::time::Duration::from_millis(2));
        l.wait(50);
    }
}
fn scroll_main(l: &mut Lab, notches: f32) {
    hover(l, "main-view");
    l.step(&Step::Wheel(notches)).unwrap();
    l.wait(400);
}

// ---------------------------------------------------------------------------
// Regression tests for small non-visual fixes (L21, Q31, AR4, G3)
// ---------------------------------------------------------------------------

#[test]
fn l21_ctrl_shift_and_middle_click_keep_route_on_library_item() {
    let mut l = page("/album/x");
    l.step(&Step::ModifiedClick("ctrl".into(), name("library-item#4"))).unwrap();
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    l.step(&Step::ModifiedClick("shift".into(), name("library-item#4"))).unwrap();
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    l.step(&Step::MiddleClick(name("library-item#4"))).unwrap();
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    key(&mut l, "Escape");
    click(&mut l, "library-item#4");
    let opened = l.app().page().route.clone();
    assert_ne!(opened, Route::Album("x".into()));
    // L19: clicking the already-open item replaces the history entry instead of pushing a duplicate.
    click(&mut l, "library-item#4");
    assert_eq!(l.app().page().route, opened);
    click(&mut l, "top-bar-back-button");
    assert_eq!(l.app().page().route, Route::Album("x".into()));
}

#[test]
fn q31_clicking_empty_queue_space_clears_selection() {
    let mut l = panel(RightPanel::Queue);
    l.event(Event::Queue(fake::queue(1, 2, 0)));
    click(&mut l, "queue-row#1");
    assert!(seen(&l, "queue-selected"));
    let sidebar = l.outcome().elements.into_iter().find(|e| e.name == "right-sidebar").unwrap().rect;
    l.step(&Step::Click(Target::At(sidebar[0] + sidebar[2] * 0.5, sidebar[1] + sidebar[3] - 40.0))).unwrap();
    assert!(!seen(&l, "queue-selected"));
    click(&mut l, "queue-row#1");
    assert!(seen(&l, "queue-selected"));
    click(&mut l, "main-view");
    assert!(!seen(&l, "queue-selected"));
}

#[test]
fn ar4_monthly_listeners_is_plain_text_and_artist_header_controls() {
    let mut l = page("/artist/x");
    click(&mut l, "artist-monthly-listeners");
    assert!(!seen(&l, "artist-about"));
    click(&mut l, "entity-header");
    assert!(!seen(&l, "artist-about"));
    l.step(&Step::RightClick(name("adaptiveEntityTitle"))).unwrap();
    assert!(seen(&l, "context-menu"));
    key(&mut l, "Escape");
    // AR2: dragging the artist name drags the artist URI.
    l.step(&Step::Drag(name("adaptiveEntityTitle"), name("main-view"))).unwrap();
    assert_eq!(l.last_drag(), Some(&Uri::artist("x")));
    click(&mut l, "play-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    // Another list plays, so this is the choice of the artist.
    let before = (l.app().player.shuffle.get(), l.app().shuffle_of(&Uri::artist("x")));
    click(&mut l, "shuffle-button");
    assert_eq!(l.app().player.shuffle.get(), before.0);
    assert_ne!(l.app().shuffle_of(&Uri::artist("x")), before.1);
    click(&mut l, "more-button");
    assert!(seen(&l, "context-menu"));
}

// ---------------------------------------------------------------------------
// Playlist owner (PL4) and settled / to-write controls across surfaces
// ---------------------------------------------------------------------------

#[test]
fn pl4_playlist_owner_opens_profile_and_empty_liked_finds_songs() {
    let mut l = page("/playlist/small");
    click(&mut l, "creator-link");
    assert!(matches!(l.app().page().route, Route::User(_, UserPage::Overview)));
    assert!(seen(&l, "user-image"));

    let mut liked = page("/collection/tracks");
    liked.seed_empty_liked();
    let part = liked.outcome().elements.into_iter().find(|e| e.name == "nothing-yet").unwrap().rect;
    assert_eq!(part[3], 360., "two fifths of the window");
    liked.step(&Step::Click(name("Find songs"))).unwrap();
    assert_eq!(liked.app().page().route, Route::Browse);
}

#[test]
fn npv_controls_and_settled_rows_walk() {
    let mut l =
        Lab::new(&Setup { page: "/home".into(), right: Some(RightPanel::NowPlaying), ..Default::default() }).unwrap();
    // V7, V8 (including Hide Canvas when Canvas is on), V10, V11
    l.step(&Step::RightClick(name("npv-context"))).unwrap();
    assert!(seen(&l, "context-menu"));
    key(&mut l, "Escape");
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    l.seed_canvas(uri.clone(), gravify_state::Canvas { url: "fake://loop".into(), ..Default::default() });
    hover(&mut l, "npv-context");
    click(&mut l, "more-button");
    assert!(seen(&l, "context-menu"));
    assert!(seen(&l, "menu-item: Hide Canvas"));
    click(&mut l, "menu-item: Hide Canvas");
    assert!(!l.app().show_canvas);
    let before_route = l.app().page().route.clone();
    click(&mut l, "cover-art-slot");
    assert_eq!(l.app().page().route, before_route);
    assert!(seen(&l, "cover-art-modal"));
    key(&mut l, "Escape");
    l.wait(800);
    l.step(&Step::RightClick(name("cover-art-slot"))).unwrap();
    assert!(seen(&l, "context-menu"));
    key(&mut l, "Escape");
    l.step(&Step::Drag(name("cover-art-slot"), name("control-button-queue"))).unwrap();
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));

    // V23 (+ saves with toast) & V24 (green check opens Curate sheet)
    assert_ne!(l.app().store.saved.get(&uri), Some(true));
    click(&mut l, "npv-save");
    let save = Change::Save { uris: [uri.clone()].into(), to: true };
    assert!(l.effects().contains(&Effect::Change(save.clone())));
    l.event(Event::Changed(save, Ok(None)));
    l.wait(250);
    assert!(seen(&l, "snackbar"));
    click(&mut l, "npv-save");
    assert_eq!(l.app().dialog, Some(Dialog::Curate(uri)));
    key(&mut l, "Escape");
    l.wait(300);

    // V14 (song title -> album)
    click(&mut l, "npv-title");
    assert!(matches!(l.app().page().route, Route::Album(_)));

    // V29 (lyrics line in expanded card seeks)
    l.step(&Step::Hover(name("lyrics-npv-section"))).unwrap();
    l.wait(300);
    click(&mut l, "Show more");
    l.wait(600);
    click(&mut l, "lyrics-line#1");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::SeekTo(_)))));

    // V34 (Credits Show all)
    hover(&mut l, "right-sidebar");
    for _ in 0..10 {
        if seen(&l, "show-credits") {
            break;
        }
        l.step(&Step::Wheel(10.0)).unwrap();
        l.wait(300);
    }
    assert!(seen(&l, "show-credits"), "Credits Show all button must appear when scrolling NPV");
    click(&mut l, "show-credits");
    l.wait(300);
    assert!(matches!(l.app().dialog, Some(Dialog::Credits(_))));
    key(&mut l, "Escape");
    l.wait(300);

    // V41 (remote device card opens Devices panel). Only a video leaves its place to it.
    let mut remote = fake::playing();
    Arc::make_mut(remote.playing.as_mut().unwrap()).kind = PlayingKind::Video;
    l.event(Event::Player(Box::new(remote)));
    l.event(Event::Devices(Arc::from([Device {
        id: "spk".into(),
        name: "Living Room".into(),
        active: true,
        ..Default::default()
    }])));
    hover(&mut l, "right-sidebar");
    l.step(&Step::Wheel(-40.0)).unwrap();
    l.wait(500);
    assert!(seen(&l, "npv-connected"));
    click(&mut l, "npv-select-device");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Devices));

    // V6 (artist context & local files context header), V16 (episode title), V18 (local title plain text)
    l.event(Event::Devices(Arc::from([])));
    l.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true });
    l.wait(350);
    let mut rep = fake::playing();
    rep.context = Some(Context { uri: Uri::artist("a1"), name: "Artist One".into() });
    l.event(Event::Player(Box::new(rep)));
    click(&mut l, "npv-context");
    assert_eq!(l.app().page().route, Route::Artist("a1".into(), Default::default()));

    let mut ep_rep = fake::playing();
    ep_rep.playing = Some(Arc::new(Playing {
        uid: "e".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Episode(Box::new(Episode {
            uri: Uri::episode("demo"),
            name: "Ep".into(),
            show_uri: Some(Uri::show("demo")),
            show_name: "Show".into(),
            playable: true,
            ..Default::default()
        })),
    }));
    l.event(Event::Player(Box::new(ep_rep)));
    click(&mut l, "npv-title");
    assert_eq!(l.app().page().route, Route::Episode("demo".into()));

    let mut loc_rep = fake::playing();
    loc_rep.playing = Some(Arc::new(Playing {
        uid: "loc".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Track(Box::new(Track {
            uri: Uri::parse("spotify:local:Artist:Album:Song:120").unwrap(),
            name: "Local Song".into(),
            duration_ms: 120_000,
            ..Default::default()
        })),
    }));
    l.event(Event::Player(Box::new(loc_rep)));
    // V18: local track title is plain text (does not navigate)
    click(&mut l, "npv-title");
    assert_eq!(l.app().page().route, Route::Episode("demo".into()));
    // V6: Local Files context header opens /collection/local-files
    click(&mut l, "npv-context");
    assert_eq!(l.app().page().route, Route::LocalFiles);
}

#[test]
fn queue_devices_and_friends_controls_walk() {
    // Queue: Q4, Q12, Q14, Q16, Q18, Q29 (open Queue from closed so Close closes panel)
    let mut l = page("/album/x");
    click(&mut l, "control-button-queue");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Queue));
    click(&mut l, "queue-title#1");
    assert!(seen(&l, "queue-selected"));
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    key(&mut l, "ctrl+a");
    assert!(l.outcome().elements.iter().filter(|e| e.name == "queue-selected").count() > 1);
    key(&mut l, "Escape");
    l.step(&Step::DoubleClick(name("queue-row#1"))).unwrap();
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayQueued(_)))));
    click(&mut l, "queue-artist#1");
    assert!(matches!(l.app().page().route, Route::Artist(..)));
    // Q18: cover play button on now-playing row toggles playback, and on upcoming row plays that row
    hover(&mut l, "queue-row-cover");
    let cover = l.find(&name("queue-row-cover")).unwrap();
    l.step(&Step::Click(Target::At(cover.x, cover.y))).unwrap();
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::Resume | Command::Pause))));
    let before_play_queued = l.effects().iter().filter(|e| matches!(e, Effect::Player(Command::PlayQueued(_)))).count();
    hover(&mut l, "queue-row-cover#1");
    let next_cover = l.find(&name("queue-row-cover#1")).unwrap();
    l.step(&Step::Click(Target::At(next_cover.x, next_cover.y))).unwrap();
    assert_eq!(
        l.effects().iter().filter(|e| matches!(e, Effect::Player(Command::PlayQueued(_)))).count(),
        before_play_queued + 1
    );
    click(&mut l, "close-panel");
    assert!(l.app().panels.right_panel.open().is_none());

    // Devices: D1, D2, D3, D11, D12
    let mut d = page("/album/x");
    click(&mut d, "connect-device-button");
    assert_eq!(d.app().panels.right_panel.open(), Some(RightPanel::Devices));
    assert!(seen(&d, "device-picker-troubleshooting-list"));
    click(&mut d, "list-row-external-link");
    assert!(d.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));
    d.event(Event::Devices(Arc::from([
        Device { local: true, id: "local".into(), name: "Here".into(), active: true, ..Default::default() },
        Device { id: "remote".into(), name: "Speaker".into(), ..Default::default() },
    ])));
    let n = d.effects().len();
    click(&mut d, "device-picker-header");
    assert_eq!(d.effects().len(), n);
    click(&mut d, "device-picker-row");
    assert!(d.effects().contains(&Effect::Player(Command::TransferTo { device: "remote".into(), play: None })));
    assert!(d.app().panels.right_panel.open().is_none());
    d.event(Event::Devices(Arc::from([
        Device { local: true, id: "local".into(), name: "Here".into(), active: false, ..Default::default() },
        Device { id: "remote".into(), name: "Speaker".into(), active: true, ..Default::default() },
    ])));
    d.act(Action::RightButton { panel: RightPanel::Devices, same_subject: true });
    click(&mut d, "device-picker-row");
    assert!(d.effects().contains(&Effect::Player(Command::TransferTo { device: "local".into(), play: None })));
    assert!(d.app().panels.right_panel.open().is_none());

    // Friends: F2, F4, F5, F8, F9 (no silent skips)
    let mut f = panel(RightPanel::FriendActivity);
    f.step(&Step::RightClick(name("buddy-user"))).unwrap();
    assert!(seen(&f, "context-menu"));
    key(&mut f, "Escape");
    f.step(&Step::RightClick(name("buddy-play"))).unwrap();
    assert!(seen(&f, "context-menu"));
    key(&mut f, "Escape");
    click(&mut f, "buddy-artist");
    assert!(matches!(f.app().page().route, Route::Artist(..)));
    let after_artist = f.app().page().route.clone();
    click(&mut f, "buddy-context");
    assert_ne!(f.app().page().route, after_artist);
    // F5: dragging friend's track/artist/context drags the entity
    f.step(&Step::Drag(name("buddy-artist"), name("main-view"))).unwrap();
    assert!(f.last_drag().is_some());
    f.step(&Step::Drag(name("buddy-context"), name("main-view"))).unwrap();
    assert!(f.last_drag().is_some());
    let friends = f.app().store.friends.view(&()).ready().expect("friend activity loaded");
    let first = friends.entries.first().expect("at least one friend entry");
    let mut rep = fake::playing();
    rep.is_playing = true;
    let track = fake::track(first.track.uri.clone(), 0);
    rep.playing = Some(Arc::new(Playing {
        uid: "f".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Track(Box::new(track)),
    }));
    f.event(Event::Player(Box::new(rep)));
    click(&mut f, "buddy-play");
    assert!(f.effects().contains(&Effect::Player(Command::Pause)));
}

#[test]
fn cinema_escape_and_navigation_close_walk() {
    // Y10, N9, P2, Y13, Y2, Y4
    let mut l = panel(RightPanel::NowPlaying);
    l.cinema_lyrics();
    assert!(seen(&l, "cinema-player"));
    key(&mut l, "Escape");
    assert!(!seen(&l, "cinema-player"));

    l.act(Action::Go(Route::Home.into()));
    l.cinema_lyrics();
    click(&mut l, "home-button");
    assert!(!seen(&l, "cinema-player"));

    l.cinema_lyrics();
    click(&mut l, "cover-art-button");
    assert!(!seen(&l, "cinema-player"));

    l.cinema_lyrics();
    click(&mut l, "search-input");
    l.step(&Step::Type("tea".into())).unwrap();
    key(&mut l, "Enter");
    assert!(!seen(&l, "cinema-player"));
    assert_eq!(l.app().page().route.path(), "/search/tea");

    let mut ly = page("/lyrics");
    ly.classic_lyrics();
    ly.step(&Step::RightClick(name("lyrics-line#1"))).unwrap();
    assert!(!seen(&ly, "context-menu"));
    ly.step(&Step::DoubleClick(name("lyrics-line#1"))).unwrap();
    assert!(!seen(&ly, "context-menu"));
    let before_mid = ly.effects().len();
    ly.step(&Step::MiddleClick(name("lyrics-line#1"))).unwrap();
    assert!(!seen(&ly, "context-menu"));
    assert_eq!(ly.effects().len(), before_mid);
}

#[test]
fn nav_search_and_history_controls_walk() {
    // N4, N13, N18, N22, N25, N27
    let mut l = page("/");
    click(&mut l, "top-bar-back-button");
    assert_eq!(l.app().page().route, Route::Home);
    click(&mut l, "top-bar-forward-button");
    assert_eq!(l.app().page().route, Route::Home);
    hover(&mut l, "user-widget-link");
    l.wait(250);
    assert!(seen(&l, "hover-or-focus-tooltip"));
    click(&mut l, "user-widget-link");
    assert!(seen(&l, "user-widget-menu"));
    // N27: dragging empty top bar while user menu is open closes menu without starting window drag
    l.step(&Step::Drag(Target::At(300.0, 32.0), Target::At(360.0, 32.0))).unwrap();
    assert!(!seen(&l, "user-widget-menu"));
    assert!(!l.window_requests().contains(&WindowRequest::StartDrag));
    // N25: Escape and pressing outside close the user menu
    click(&mut l, "user-widget-link");
    assert!(seen(&l, "user-widget-menu"));
    click(&mut l, "main-view");
    assert!(!seen(&l, "user-widget-menu"));
    click(&mut l, "user-widget-link");
    key(&mut l, "Escape");
    assert!(!seen(&l, "user-widget-menu"));
    // N22: Log out logs out directly without opening a confirmation dialog
    click(&mut l, "user-widget-link");
    click(&mut l, "menu-item: Log out");
    assert!(l.app().dialog.is_none());
    assert!(l.effects().contains(&Effect::LogOut));

    // N13: What's New offline shows tooltip and does not open
    let mut off = page("/album/x");
    off.event(Event::Online(false));
    hover(&mut off, "whats-new-feed-button");
    off.wait(500);
    assert!(seen(&off, "hover-or-focus-tooltip"));
    click(&mut off, "whats-new-feed-button");
    assert_eq!(off.app().page().route, Route::Album("x".into()));

    // Search: S1, S8, S11, S13, S14, S19, S25, S27, and N27 with search open
    let mut s = page("/album/x");
    click(&mut s, "search-input");
    assert!(seen(&s, "search-dropdown"));
    // N27: dragging empty top bar while search dropdown is open closes it without StartDrag
    s.step(&Step::Drag(Target::At(300.0, 32.0), Target::At(360.0, 32.0))).unwrap();
    assert!(!seen(&s, "search-dropdown"));
    assert!(!s.window_requests().contains(&WindowRequest::StartDrag));
    click(&mut s, "search-input");
    key(&mut s, "Enter");
    assert_eq!(s.app().page().route, Route::Browse);
    click(&mut s, "search-input");
    s.step(&Step::Type("lights".into())).unwrap();
    click(&mut s, "clear-button");
    assert!(!seen(&s, "clear-button"));
    s.step(&Step::Type("lights".into())).unwrap();
    hover(&mut s, "search-dropdown");
    s.step(&Step::Wheel(2.0)).unwrap();
    s.wait(450);
    s.step(&Step::RightClick(name("search-suggestion-title"))).unwrap();
    assert!(seen(&s, "context-menu"));
    key(&mut s, "Escape");
    click(&mut s, "search-input");
    s.step(&Step::Type("lights".into())).unwrap();
    hover(&mut s, "search-dropdown");
    s.step(&Step::Wheel(2.0)).unwrap();
    s.wait(450);
    let before_player = s.effects().iter().filter(|e| matches!(e, Effect::Player(_))).count();
    click(&mut s, "search-suggestion-title#1");
    assert!(matches!(s.app().page().route, Route::Album(_)), "a song leads to its album");
    assert!(s.effects().iter().any(|e| matches!(e, Effect::Change(Change::RememberSearch(_)))));
    // Nothing was playing, so the song starts on its album.
    assert_eq!(s.effects().iter().filter(|e| matches!(e, Effect::Player(_))).count(), before_player + 1);
    click(&mut s, "search-input");
    s.step(&Step::Type("lights".into())).unwrap();
    hover(&mut s, "search-dropdown");
    for _ in 0..8 {
        if seen(&s, "view-all-results") {
            break;
        }
        s.step(&Step::Wheel(10.0)).unwrap();
        s.wait(300);
    }
    assert!(seen(&s, "view-all-results"), "View all results button must appear in search dropdown");
    click(&mut s, "view-all-results");
    assert_eq!(s.app().page().route.path(), "/search/lights");
    click(&mut s, "search-input");
    assert!(seen(&s, "search-dropdown"));
    click(&mut s, "main-view");
    assert!(!seen(&s, "search-dropdown"));

    // H2, H3, H6, C15
    let mut h = page("/playlist/large");
    click(&mut h, "tracklist-row-title");
    assert!(seen(&h, "selected-track-row"));
    scroll_main(&mut h, 6.0);
    let scrolled = h.app().scroll_top;
    assert!(scrolled > 0.0);
    click(&mut h, "home-button");
    assert_eq!(h.app().scroll_top, 0.0);
    h.step(&Step::MiddleClick(name("card"))).unwrap();
    assert_eq!(h.app().page().route, Route::Home);
    key(&mut h, "Escape");
    click(&mut h, "top-bar-back-button");
    h.wait(200);
    assert!((h.app().scroll_top - scrolled).abs() < 2.0);
    assert!(!seen(&h, "selected-track-row"));
    click(&mut h, "top-bar-forward-button");
    h.wait(200);
    assert_eq!(h.app().page().route, Route::Home);
    assert_eq!(h.app().scroll_top, 0.0);
}

#[test]
fn library_and_player_bar_controls_walk() {
    // L2, L5, L9, L11, L34, L35, M25
    let mut l = page("/playlist/small");
    click(&mut l, "Create");
    click(&mut l, "menu-item: Playlist");
    let create = l
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(c @ Change::CreatePlaylist { .. }) => Some(c.clone()),
            _ => None,
        })
        .expect("Create -> Playlist emits CreatePlaylist");
    l.event(Event::Changed(create, Ok(Some(Uri::playlist("created")))));
    assert_eq!(l.app().page().route, Route::Playlist("created".into()));
    let before_create =
        l.effects().iter().filter(|e| matches!(e, Effect::Change(Change::CreatePlaylist { .. }))).count();
    click(&mut l, "top-bar-back-button");
    l.step(&Step::Drag(name("tracklist-row-title"), name("Create"))).unwrap();
    assert_eq!(
        l.effects().iter().filter(|e| matches!(e, Effect::Change(Change::CreatePlaylist { .. }))).count(),
        before_create + 1
    );
    // L11: clicking chosen primary chip removes both the chip and its sub-chip
    click(&mut l, "Playlists");
    assert_eq!(l.app().panels.library.filters(None).len(), 1);
    click(&mut l, "By you");
    assert_eq!(l.app().panels.library.filters(None).len(), 2);
    click(&mut l, "Playlists");
    assert!(l.app().panels.library.filters(None).is_empty());
    // L2: collapsed expand button tooltip appears to the right of the button
    click(&mut l, "Collapse Your Library");
    hover(&mut l, "Open Your Library");
    l.wait(250);
    let btn = l.find(&name("Open Your Library")).unwrap();
    let tip = l.find(&name("hover-or-focus-tooltip")).unwrap();
    assert!(tip.x > btn.x);
    click(&mut l, "Open Your Library");
    // M25: folder menu has Rename, Delete, Pin/Unpin, Create playlist, Create folder, Move to folder, Add to queue
    l.step(&Step::RightClick(name("library-item#2"))).unwrap();
    for entry in [
        "menu-item: Rename",
        "menu-item: Delete",
        "menu-item: Pin folder",
        "menu-item: Create playlist",
        "menu-item: Create folder",
        "menu-item: Move to folder",
        "menu-item: Play",
    ] {
        assert!(seen(&l, entry), "folder menu missing {entry}");
    }
    key(&mut l, "Escape");
    // L34 & L35: folder title tooltip only appears after 1000 ms, and click opens Rename dialog
    click(&mut l, "library-item#2");
    assert!(seen(&l, "Rename Folder"));
    hover(&mut l, "Rename Folder");
    l.wait(500);
    assert!(!seen(&l, "hover-or-focus-tooltip"));
    l.wait(650);
    assert!(seen(&l, "hover-or-focus-tooltip"));
    click(&mut l, "Rename Folder");
    l.wait(300);
    assert!(matches!(l.app().dialog, Some(Dialog::Rename { .. })));
    key(&mut l, "Escape");
    l.wait(300);

    // Player bar: P3, P4, P7 (with & without album), P17, P18, P39, P47, P48, P54, P58, P59, P64
    let mut p = page("/home");
    hover(&mut p, "cover-art-button");
    p.wait(250);
    assert!(seen(&p, "hover-or-focus-tooltip"));
    p.step(&Step::Drag(name("cover-art-button"), name("control-button-queue"))).unwrap();
    assert!(p.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));
    click(&mut p, "context-item-link");
    assert!(matches!(p.app().page().route, Route::Album(_)));
    // P7: a song without an album has the address /track/:id, which leads nowhere
    let mut no_album = fake::playing();
    if let Some(playing) = no_album.playing.as_mut() {
        if let PlaylistItemContent::Track(t) = &mut Arc::make_mut(playing).item {
            t.uri = Uri::track("solo");
            t.album = None;
        }
    }
    p.event(Event::Player(Box::new(no_album)));
    click(&mut p, "context-item-link");
    assert_eq!(p.app().page().route, Route::Track("solo".into()));
    p.event(Event::Player(Box::new(fake::playing())));
    // P17 & P18: click artist, right-click artist, drag artist
    click(&mut p, "now-playing-artist");
    assert!(matches!(p.app().page().route, Route::Artist(..)));
    p.step(&Step::RightClick(name("now-playing-artist"))).unwrap();
    assert!(seen(&p, "context-menu"));
    key(&mut p, "Escape");
    p.step(&Step::Drag(name("now-playing-artist"), name("main-view"))).unwrap();
    assert!(p.last_drag().is_some_and(|u| u.kind() == gravify_model::UriKind::Artist));
    // P39: seek bar click seeks
    click(&mut p, "playback-progressbar");
    assert!(p.effects().iter().any(|e| matches!(e, Effect::Player(Command::SeekTo(_)))));
    // P48: Queue button opens and closes
    click(&mut p, "control-button-queue");
    assert_eq!(p.app().panels.right_panel.open(), Some(RightPanel::Queue));
    click(&mut p, "control-button-queue");
    assert!(p.app().panels.right_panel.open().is_none());
    // P47: Lyrics button disabled with tooltip when song has no lyrics
    let uri = p.app().player.playing.as_ref().unwrap().item.uri().clone();
    p.seed_lyrics(uri, Err(gravify_state::Failure::NotFound));
    hover(&mut p, "lyrics-button");
    p.wait(500);
    assert!(seen(&p, "hover-or-focus-tooltip"));
    click(&mut p, "lyrics-button");
    assert!(!seen(&p, "cinema-player"));
    // P54: muting from non-zero and unmuting returns to the previous level
    let initial_vol = p.app().player.volume.get().unwrap();
    assert!(initial_vol > 0.0);
    click(&mut p, "volume-bar-toggle-mute-button");
    assert_eq!(p.app().player.volume.get(), Some(0.0));
    click(&mut p, "volume-bar-toggle-mute-button");
    assert!((p.app().player.volume.get().unwrap() - initial_vol).abs() < 0.001);
    // P59: Miniplayer button requests Miniplayer(true)
    click(&mut p, "pip-toggle-button");
    assert!(p.window_requests().contains(&WindowRequest::Miniplayer(true)));
    // P58: device with fixed volume ignores mute click, slider click, and wheel
    let mut fixed = fake::playing();
    fixed.volume = None;
    p.event(Event::Player(Box::new(fixed)));
    let before_vol = p.effects().len();
    click(&mut p, "volume-bar-toggle-mute-button");
    click(&mut p, "volume-slider");
    hover(&mut p, "volume-slider");
    p.step(&Step::Wheel(2.0)).unwrap();
    assert_eq!(p.effects().len(), before_vol);
    // P64: a right click on the empty player bar offers its buttons, a double click does nothing. The names end further
    // left with any font.
    let before_win = p.window_requests().len();
    p.step(&Step::RightClick(Target::At(400.0, 866.0))).unwrap();
    assert!(seen(&p, "menu-item: Full screen"));
    key(&mut p, "Escape");
    p.step(&Step::DoubleClick(Target::At(400.0, 866.0))).unwrap();
    assert_eq!(p.window_requests().len(), before_win);
}

#[test]
fn track_rows_music_pages_and_menus_walk() {
    // T2, T4, T20, T28, T29, T35, T41, PL11
    let mut l = page("/playlist/small");
    click(&mut l, "tracklist-row-title");
    assert!(seen(&l, "selected-track-row"));
    assert_eq!(l.app().page().route, Route::Playlist("small".into()));
    key(&mut l, "Down");
    key(&mut l, "shift+Down");
    key(&mut l, "ctrl+x");
    click(&mut l, "Remove");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Copy(_))));
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::RemoveFromPlaylist { .. }))));
    l.wait(400);
    // T41: column header sorts ascending then descending, the rest of the cycle is in music_walks.rs
    click(&mut l, "columnheader#1");
    assert_eq!(l.app().music.by, gravify_state::music::Sort::Title);
    assert!(!l.app().music.descending);
    wait_for(&mut l, "columnheader#1");
    click(&mut l, "columnheader#1");
    assert_eq!(l.app().music.by, gravify_state::music::Sort::Title);
    assert!(l.app().music.descending);
    wait_for(&mut l, "tracklist-row-title#2");
    // T20: right-clicking an unselected row selects that row and opens its menu
    click(&mut l, "tracklist-row-title");
    let row0_y = l.find(&name("selected-track-row")).unwrap().y;
    l.step(&Step::RightClick(name("tracklist-row-title#2"))).unwrap();
    assert!(seen(&l, "context-menu"));
    assert!(l.find(&name("selected-track-row")).unwrap().y > row0_y);
    key(&mut l, "Escape");
    assert!(!seen(&l, "context-menu"));
    // PL11: playlist More button opens playlist menu on click
    click(&mut l, "more-button");
    assert!(seen(&l, "menu-item: Delete"));
    key(&mut l, "Escape");
    // T4: artist and album links on a song row
    let title_rect = l.outcome().elements.into_iter().find(|e| e.name == "tracklist-row-title").unwrap().rect;
    l.step(&Step::Click(Target::At(title_rect[0] + 24.0, title_rect[1] + title_rect[3] + 10.0))).unwrap();
    assert!(matches!(l.app().page().route, Route::Artist(..)));
    click(&mut l, "top-bar-back-button");
    wait_for(&mut l, "tracklist-row-album");
    click(&mut l, "tracklist-row-album");
    assert!(matches!(l.app().page().route, Route::Album(_)));

    // Album: A3, A4, A6, A8, A10, A18
    let mut a = page("/album/x");
    click(&mut a, "entityTitle");
    assert_eq!(a.app().page().route, Route::Album("x".into()));
    a.step(&Step::RightClick(name("entityTitle"))).unwrap();
    assert!(seen(&a, "context-menu"));
    key(&mut a, "Escape");
    a.step(&Step::RightClick(name("cover-art-image"))).unwrap();
    assert!(seen(&a, "context-menu"));
    key(&mut a, "Escape");
    a.step(&Step::Drag(name("cover-art-image"), name("main-view"))).unwrap();
    assert_eq!(a.last_drag(), Some(&Uri::album("x")));
    // A6: Play starts, pauses when playing this album, and Shuffle toggles on/off
    click(&mut a, "play-button");
    assert!(a.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    let mut playing_album = fake::playing();
    playing_album.is_playing = true;
    playing_album.context = Some(Context { uri: Uri::album("x"), name: "Album".into() });
    a.event(Event::Player(Box::new(playing_album)));
    click(&mut a, "play-button");
    assert!(a.effects().contains(&Effect::Player(Command::Pause)));
    let before_shuf = a.app().player.shuffle.get();
    click(&mut a, "shuffle-button");
    assert_ne!(a.app().player.shuffle.get(), before_shuf);
    click(&mut a, "shuffle-button");
    assert_eq!(a.app().player.shuffle.get(), before_shuf);
    // A8: Save saves with toast, clicking again removes
    click(&mut a, "add-button");
    let save_album = Change::Save { uris: [Uri::album("x")].into(), to: true };
    assert!(a.effects().contains(&Effect::Change(save_album.clone())));
    a.event(Event::Changed(save_album, Ok(None)));
    a.wait(250);
    assert!(seen(&a, "snackbar"));
    click(&mut a, "add-button");
    assert!(a.effects().contains(&Effect::Change(Change::Save { uris: [Uri::album("x")].into(), to: false })));
    click(&mut a, "more-button");
    assert!(seen(&a, "context-menu"));
    key(&mut a, "Escape");
    // A18: prerelease cover opens nothing and does not drag
    let mut pre = page("/prerelease/upcoming");
    click(&mut pre, "cover-art-image");
    assert!(!seen(&pre, "cover-art-modal"));
    pre.step(&Step::Drag(name("cover-art-image"), name("main-view"))).unwrap();
    assert!(pre.last_drag().is_none());

    // M15: local file context menu has Add to playlist, Add to Liked Songs, Add to queue, and no artist/album/share
    let mut loc = page("/home");
    let mut rep = fake::playing();
    rep.playing = Some(Arc::new(Playing {
        uid: "l".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Track(Box::new(Track {
            uri: Uri::parse("spotify:local:A:B:C:60").unwrap(),
            name: "Local Track".into(),
            duration_ms: 60_000,
            ..Default::default()
        })),
    }));
    loc.event(Event::Player(Box::new(rep)));
    loc.step(&Step::RightClick(name("context-item-link"))).unwrap();
    assert!(seen(&loc, "menu-item: Add to playlist"));
    assert!(seen(&loc, "menu-item: Add to Liked Songs"));
    assert!(seen(&loc, "menu-item: Add to queue"));
    assert!(!seen(&loc, "menu-item: Share"));
    assert!(!seen(&loc, "menu-item: Go to album"));
    key(&mut loc, "Escape");

    // M28 & W9: own playlist Make private and Delete ask for confirmation; deleting open playlist replaces route with /
    let mut del = page("/playlist/small");
    click(&mut del, "more-button");
    click(&mut del, "menu-item: Make private");
    del.wait(300);
    assert!(matches!(del.app().dialog, Some(Dialog::Confirm(Change::PublishPlaylist { public: false, .. }))));
    key(&mut del, "Escape");
    del.wait(300);
    click(&mut del, "more-button");
    click(&mut del, "menu-item: Delete");
    del.wait(300);
    assert!(matches!(del.app().dialog, Some(Dialog::Confirm(Change::DeletePlaylist(_)))));
    click(&mut del, "Delete");
    del.wait(300);
    let delete = Change::DeletePlaylist(Uri::playlist("small"));
    assert!(del.effects().contains(&Effect::Change(delete.clone())));
    del.event(Event::Changed(delete, Ok(None)));
    assert_eq!(del.app().page().route, Route::Home);
    click(&mut del, "top-bar-back-button");
    assert_eq!(del.app().page().route, Route::Home);

    // K17 & W14: Ctrl+/ opens keyboard shortcuts, Escape closes
    key(&mut del, "ctrl+/");
    del.wait(300);
    assert_eq!(del.app().dialog, Some(Dialog::Shortcuts));
    key(&mut del, "Escape");
    del.wait(300);
    assert!(del.app().dialog.is_none());
}

#[test]
fn extra_interaction_parity_walks() {
    // L51: clicking Local Files and Your Episodes in the sidebar opens those collections
    let mut lib = page("/home");
    lib.act(Action::Set(gravify_state::Setting::Switch(gravify_state::settings::Switch::LocalFiles, true)));
    lib.wait(600);
    // Below the two that are pinned. The others stand one further down.
    click(&mut lib, "library-item#2");
    assert_eq!(lib.app().page().route, Route::LocalFiles);
    click(&mut lib, "library-item#9");
    assert_eq!(lib.app().page().route, Route::YourEpisodes);

    // M3: Enter and Space both carry out the active menu entry and close the menu
    let mut m = page("/playlist/small");
    m.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    assert!(seen(&m, "context-menu"));
    for _ in 0..4 {
        key(&mut m, "Down");
    }
    key(&mut m, "Enter");
    assert!(!seen(&m, "context-menu"));
    assert!(m.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));
    let before_q = m.effects().iter().filter(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))).count();
    m.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    assert!(seen(&m, "context-menu"));
    for _ in 0..4 {
        key(&mut m, "Down");
    }
    key(&mut m, "Space");
    assert!(!seen(&m, "context-menu"));
    assert_eq!(
        m.effects().iter().filter(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))).count(),
        before_q + 1
    );

    // M7: pressing outside closes an open context menu, and Escape closes
    m.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    assert!(seen(&m, "context-menu"));
    click(&mut m, "main-view");
    assert!(!seen(&m, "context-menu"));
    m.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    assert!(seen(&m, "context-menu"));
    key(&mut m, "Escape");
    assert!(!seen(&m, "context-menu"));

    // M21: Show page More menu contains Follow/Unfollow and Share
    let mut sh = page("/show/demo");
    click(&mut sh, "more-button");
    assert!(seen(&sh, "menu-item: Follow") || seen(&sh, "menu-item: Unfollow"));
    assert!(seen(&sh, "menu-item: Share"));
    key(&mut sh, "Escape");

    // C4, C14: dragging a Home shortcut card and shelf card carries their URI without navigating
    let mut home = page("/");
    home.step(&Step::Drag(name("shortcut-background"), name("main-view"))).unwrap();
    assert!(home.last_drag().is_some());
    assert_eq!(home.app().page().route, Route::Home);
    home.step(&Step::Drag(name("card-image"), name("main-view"))).unwrap();
    assert!(home.last_drag().is_some());
    assert_eq!(home.app().page().route, Route::Home);

    // X8: dragging a search result row and search album card carries their URI
    let mut sr = page("/search/coast");
    sr.step(&Step::Drag(name("mouse-only-link"), name("main-view"))).unwrap();
    assert!(sr.last_drag().is_some());
    let mut sa = page("/search/coast/albums");
    sa.step(&Step::Drag(name("card-image"), name("main-view"))).unwrap();
    assert!(sa.last_drag().is_some());

    // T40: dragging an unselected row drags only that row and keeps prior selection
    let mut t40 = page("/playlist/small");
    click(&mut t40, "tracklist-row-title");
    let start = t40.find(&name("selected-track-row")).unwrap();
    t40.step(&Step::Drag(name("tracklist-row-title#1"), name("control-button-queue"))).unwrap();
    assert_eq!(t40.find(&name("selected-track-row")).unwrap(), start);
    let queued = t40
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Player(Command::AddToQueue(uris)) => Some(uris.clone()),
            _ => None,
        })
        .expect("dragging unselected row queues it");
    assert_eq!(queued.len(), 1);
    assert_eq!(t40.last_drag(), queued.first());

    // P9 (chapter title in player bar -> book) & P11 (music video title in player bar -> first artist)
    let mut pb = page("/home");
    let mut ch_rep = fake::playing();
    ch_rep.playing = Some(Arc::new(Playing {
        uid: "ch".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Episode(Box::new(Episode {
            uri: Uri::episode("chapter"),
            name: "Chapter 1".into(),
            show_uri: Some(Uri::audiobook("book")),
            show_name: "Book".into(),
            is_chapter: true,
            playable: true,
            ..Default::default()
        })),
    }));
    pb.event(Event::Player(Box::new(ch_rep)));
    click(&mut pb, "context-item-link");
    assert_eq!(pb.app().page().route, Route::Show("book".into()));

    let mut vid_rep = fake::playing();
    let vid_artist = match &vid_rep.playing.as_ref().unwrap().item {
        PlaylistItemContent::Track(t) => t.artists[0].uri.id().to_string(),
        _ => panic!("expected track"),
    };
    Arc::make_mut(vid_rep.playing.as_mut().unwrap()).kind = PlayingKind::Video;
    pb.event(Event::Player(Box::new(vid_rep)));
    click(&mut pb, "context-item-link");
    assert_eq!(pb.app().page().route, Route::Artist(vid_artist.into(), Default::default()));

    // P43 & P44: chapter marks show tooltip on hover, and arrows + Enter seek & resume
    let mut chap = page("/home");
    let mut ep_ch = fake::playing();
    ep_ch.is_playing = false;
    ep_ch.playing = Some(Arc::new(Playing {
        uid: "story".into(),
        kind: PlayingKind::Audio,
        item: PlaylistItemContent::Episode(Box::new(Episode { uri: Uri::episode("story"), ..Default::default() })),
    }));
    chap.event(Event::Player(Box::new(ep_ch)));
    chap.seed_now_playing(gravify_state::NowPlaying {
        chapters: vec![
            gravify_state::Chapter { title: "Intro".into(), start_ms: 0 },
            gravify_state::Chapter { title: "Part two".into(), start_ms: 30_000 },
            gravify_state::Chapter { title: "Part three".into(), start_ms: 60_000 },
        ],
        ..Default::default()
    });
    hover(&mut chap, "chapter-marker#1");
    chap.wait(500);
    assert!(seen(&chap, "chapter-preview"));
    assert!(seen(&chap, "hover-or-focus-tooltip"));
    click(&mut chap, "chapter-marker#1");
    assert!(chap.effects().contains(&Effect::Player(Command::SeekTo(30_000))));
    assert!(chap.effects().contains(&Effect::Player(Command::Resume)));
    // Move focus by keyboard onto the chapter marks, then move right to chapter 3 and press Enter.
    hover(&mut chap, "main-view");
    for _ in 0..30 {
        if seen(&chap, "chapter-preview") {
            break;
        }
        key(&mut chap, "shift+Tab");
    }
    assert!(seen(&chap, "chapter-preview"), "Shift+Tab must reach chapter-marker focus");
    key(&mut chap, "Right");
    key(&mut chap, "Right");
    key(&mut chap, "Enter");
    assert!(chap.effects().contains(&Effect::Player(Command::SeekTo(60_000))));

    // N26: empty top bar drag -> StartDrag, double-click -> Maximize, right-click -> SystemMenu
    let mut nav = page("/home");
    nav.step(&Step::Drag(Target::At(300.0, 32.0), Target::At(350.0, 32.0))).unwrap();
    assert!(nav.window_requests().contains(&WindowRequest::StartDrag));
    nav.step(&Step::DoubleClick(Target::At(300.0, 32.0))).unwrap();
    assert!(nav.window_requests().contains(&WindowRequest::Maximize));
    nav.step(&Step::RightClick(Target::At(300.0, 32.0))).unwrap();
    assert!(nav.window_requests().iter().any(|r| matches!(r, WindowRequest::SystemMenu(_))));

    // S21 & S23: Down/Up arrows navigate search list and stop at ends; Shift+Enter plays, pauses, resumes
    let mut srch = page("/home");
    click(&mut srch, "search-input");
    assert!(seen(&srch, "search-dropdown"));
    key(&mut srch, "Up");
    key(&mut srch, "Down");
    key(&mut srch, "Down");
    key(&mut srch, "Up");
    key(&mut srch, "shift+Enter");
    let started = srch
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Player(Command::PlayContext { uri, .. }) => Some(uri.clone()),
            Effect::Player(Command::PlayItems { items, .. }) => items.first().cloned(),
            _ => None,
        })
        .expect("Shift+Enter starts playback on focused search row");
    let mut playing_s = fake::playing();
    playing_s.is_playing = true;
    playing_s.context = Some(Context { uri: started.clone(), name: "Search".into() });
    if started.kind() == gravify_model::UriKind::Track {
        if let Some(p) = playing_s.playing.as_mut() {
            if let PlaylistItemContent::Track(t) = &mut Arc::make_mut(p).item {
                t.uri = started.clone();
            }
        }
    }
    srch.event(Event::Player(Box::new(playing_s.clone())));
    key(&mut srch, "shift+Enter");
    assert!(srch.effects().contains(&Effect::Player(Command::Pause)));
    playing_s.is_playing = false;
    srch.event(Event::Player(Box::new(playing_s)));
    key(&mut srch, "shift+Enter");
    assert!(srch.effects().contains(&Effect::Player(Command::Resume)));
}

#[test]
fn leaving_a_shared_playlist_asks_first_and_sends_one_change() {
    let mut own = page("/playlist/small");
    click(&mut own, "more-button");
    assert!(!seen(&own, "menu-item: Leave playlist"), "nobody leaves their own list");
    let said = |l: &Lab, what: &str| {
        let text = |m: &rust_glass::paint::Mark| match &m.what {
            rust_glass::paint::Painted::Text(s) => s.to_string(),
            _ => String::new(),
        };
        l.painted().iter().map(text).collect::<Vec<_>>().join(" ").contains(what)
    };
    for (id, why, width) in [
        ("shared-private", "no longer have access to it", 1440),
        ("shared-collab", "be able to add songs to it", 800),
        ("shared", "If this playlist is made private", 800),
    ] {
        let mut l =
            Lab::new(&Setup { page: format!("/playlist/{id}"), width, height: 600, ..Default::default() }).unwrap();
        click(&mut l, "more-button");
        assert!(!seen(&l, "menu-item: Leave playlist"), "nothing can be sent yet");
        key(&mut l, "Escape");
        l.know_leaving();
        let leave = Effect::Change(Change::LeavePlaylist(Uri::playlist(id)));
        let sent = |l: &Lab| l.effects().iter().filter(|e| **e == leave).count();
        for answer in ["Not now", "Leave playlist"] {
            click(&mut l, "more-button");
            click(&mut l, "menu-item: Leave playlist");
            l.wait(300);
            assert!(said(&l, why), "{id}");
            assert_eq!(sent(&l), 0);
            click(&mut l, answer);
            l.wait(300);
            assert!(l.app().dialog.is_none());
        }
        assert_eq!(sent(&l), 1, "{id}");
        assert_eq!(l.app().page().route, Route::Playlist(id.into()));
        l.event(Event::Changed(Change::LeavePlaylist(Uri::playlist(id)), Ok(None)));
        assert_eq!(l.app().page().route, Route::Home);
    }
}
