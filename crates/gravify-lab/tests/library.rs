use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{LibraryFilter as Filter, LibrarySortOrder as Sort, Uri};
use gravify_state::settings::Switch;
use gravify_state::{app::Dialog, library::Layout, Action, Change, Command, Effect, LeftState, Route, Setting};
use gravify_ui::rust_glass::paint::Painted;

fn name(label: &str) -> Target {
    Target::Name(label.into())
}
fn click(label: &str) -> Step {
    Step::Click(name(label))
}
fn key(label: &str) -> Step {
    Step::Key(label.into())
}
fn walk(lab: &mut Lab, steps: &[Step]) {
    for step in steps {
        lab.step(step).unwrap_or_else(|why| panic!("{step:?}: {why}"));
    }
}
fn found(lab: &Lab, label: &str) -> bool {
    lab.find(&name(label)).is_ok()
}
fn bounds(lab: &Lab, label: &str) -> [f32; 4] {
    lab.outcome().elements.into_iter().find(|e| e.name == label).unwrap().rect
}

fn local_row(lab: &Lab) -> bool {
    let grid = bounds(lab, "library-grid");
    let inside = |m: &gravify_ui::rust_glass::paint::Mark| m.rect.max.x <= grid[0] + grid[2];
    lab.painted().iter().any(|m| matches!(&m.what, Painted::Text(text) if &**text == "Local Files") && inside(m))
}

#[test]
fn discover_shortcut_preserves_folder_filters_and_back_navigation() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.built_in("discover-shortcut", true).unwrap();
    lab.act(Action::DragLeft(480));
    lab.wait(400);
    walk(&mut lab, &[click("library-item#2"), Step::Wait(600)]);
    assert!(found(&lab, "Rename Folder"));
    assert!(found(&lab, "Playlists") && found(&lab, "Albums"));
    let [_, y, _, h] = bounds(&lab, "Playlists");
    assert!(y + h <= bounds(&lab, "Discover")[1]);
    lab.act(Action::SetLeft(LeftState::Collapsed));
    lab.wait(600);
    let [_, top, _, height] = bounds(&lab, "Discover");
    let [_, create, _, size] = bounds(&lab, "Create");
    let [_, back, _, arrow] = bounds(&lab, "Back");
    assert!(back + arrow <= create);
    assert!(create + size <= top);
    assert!(top + height <= bounds(&lab, "library-item")[1]);
    walk(&mut lab, &[click("Back"), Step::Wait(500)]);
    assert!(!found(&lab, "Back"));
    assert!(bounds(&lab, "Discover")[1] < top);
}

#[test]
fn discover_shortcut_has_the_same_room_above_and_below() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.built_in("discover-shortcut", true).unwrap();
    let bottom = |r: [f32; 4]| r[1] + r[3];
    let (row, filters, search) =
        (bounds(&lab, "Discover"), bounds(&lab, "Playlists"), bounds(&lab, "sort-and-view-picker"));
    assert_eq!(row[1] - bottom(filters), search[1] - bottom(row));
}

/// The colors of a row of the library right of its picture, and how far from the left each is.
fn titles(lab: &mut Lab, label: &str) -> Vec<(usize, [u8; 3])> {
    let [_, y, _, h] = bounds(lab, label);
    let width = Setup::default().width as usize;
    let pixels = lab.pixels();
    let at = |x: usize, y: usize| pixels[(y * width + x) * 4..][..3].try_into().unwrap();
    (76..160).flat_map(|x| (y as usize..(y + h) as usize).map(move |y| (x, y))).map(|(x, y)| (x, at(x, y))).collect()
}

#[test]
fn discover_shortcut_begins_where_the_titles_do() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.built_in("discover-shortcut", true).unwrap();
    lab.wait(600);
    let mut begins =
        |label| titles(&mut lab, label).into_iter().find(|(_, c)| c.iter().all(|&c| c > 180)).expect("a title").0;
    let (label, title) = (begins("Discover"), begins("library-item"));
    assert!(label.abs_diff(title) <= 2, "the label begins at {label}, the titles at {title}");
}

#[test]
fn discover_shortcut_is_not_green_while_its_page_is_open() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.built_in("discover-shortcut", true).unwrap();
    walk(&mut lab, &[click("Discover"), Step::Hover(Target::Name("Create".into())), Step::Wait(600)]);
    // Green is for what plays.
    let green = titles(&mut lab, "Discover").iter().filter(|(_, [r, g, _])| *g > 120 && *r < *g / 2).count();
    assert_eq!(green, 0);
}

#[test]
fn discover_shortcut_reclaims_only_an_unused_folder_filter_row() {
    use gravify_state::{Answer, Event, Query};
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.built_in("discover-shortcut", true).unwrap();
    let original = bounds(&lab, "Discover");
    let sidebar_right = original[0] + original[2];
    walk(&mut lab, &[click("library-item#2"), Step::Wait(500)]);
    let query = lab
        .requests()
        .iter()
        .find(|q| matches!(q, Query::Library(view, 0) if view.folder.is_some()))
        .expect("folder request")
        .clone();
    lab.hold_answers(true);
    lab.act(Action::Reload);
    lab.act(Action::Want(query.clone()));
    let Answer::Library(mut page) = gravify_lab::fake::answer(&query) else { unreachable!() };
    // A nonempty list can still contain no supported buttons.
    page.available_filters = vec!["Downloaded".into()];
    lab.event(Event::Answer(query, Ok(Answer::Library(page))));
    lab.wait(500);
    assert!(found(&lab, "Rename Folder"));
    // Home shelves also use "carousel-scroller". Only check the library column.
    let has_library_filters =
        lab.outcome().elements.iter().any(|e| e.name == "carousel-scroller" && e.rect[0] < sidebar_right);
    assert!(!has_library_filters);
    let [_, y, _, h] = bounds(&lab, "Discover");
    assert_eq!(y, original[1] - 48.);
    assert!(y + h <= bounds(&lab, "sort-and-view-picker")[1]);
    lab.hold_answers(false);
    walk(&mut lab, &[click("Back"), Step::Wait(500)]);
    assert_eq!(bounds(&lab, "Discover"), original);
    assert!(found(&lab, "Playlists"));
}

#[test]
fn filters_search_and_rail() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    assert_eq!(bounds(&lab, "entity-image"), [24., 221., 48., 48.]);
    walk(&mut lab, &[click("Playlists"), click("By you")]);
    assert_eq!(lab.app().panels.library.filters(None), [Filter::Playlists, Filter::ByYou]);
    walk(&mut lab, &[click("Clear filters"), click("Collapse Your Library"), Step::Hover(name("library-item"))]);
    assert_eq!(lab.app().panels.left_state(), LeftState::Collapsed);
    assert_eq!(bounds(&lab, "entity-image"), [20., 187., 48., 48.]);
    assert!(found(&lab, "library-tooltip"));
    walk(&mut lab, &[key("alt+shift+3")]);
    assert_eq!(lab.app().panels.library.filters(None), [Filter::Artists]);
    walk(&mut lab, &[key("ctrl+alt+f"), Step::Type("zzzzzz_nomatch".into())]);
    assert!(found(&lab, "library-no-results"));
    walk(&mut lab, &[key("Escape"), key("alt+shift+1"), key("alt+shift+0")]);
    assert!(lab.app().panels.library.filters(None).is_empty());
    assert!(found(&lab, "library-item"));
}

#[test]
fn picker_stays_open_and_fullscreen_restores_the_sidebar() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("sort-and-view-picker"), click("Alphabetical"), click("Alphabetical")]);
    assert_eq!(lab.app().panels.library.sort(None), (Sort::Alphabetical, true));
    for (title, layout) in [
        ("Compact list", Layout::Compact),
        ("Compact grid", Layout::SmallGrid),
        ("Grid", Layout::LargeGrid),
        ("List", Layout::List),
    ] {
        walk(&mut lab, &[click(title)]);
        assert_eq!(lab.app().panels.library.layout, layout);
        assert!(found(&lab, "sort-and-view-menu"));
        if layout == Layout::Compact {
            assert_eq!(bounds(&lab, "library-item")[3], 32.);
        }
    }
    walk(&mut lab, &[key("Escape"), click("Expand Your Library")]);
    assert!(!found(&lab, "main-view"));
    assert!(found(&lab, "Played") && found(&lab, "Date added") && found(&lab, "library-search"));
    walk(&mut lab, &[click("Minimize Your Library")]);
    assert_eq!(lab.app().panels.left_width(), 280);
    assert!(found(&lab, "main-view"));
}

#[test]
fn folders_playback_navigation_and_menus() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("library-folder-toggle")]);
    assert_eq!(lab.find(&name("entity-image#3")).unwrap().x, 64.);
    walk(&mut lab, &[click("library-item#2"), Step::RightClick(name("Rename Folder"))]);
    assert!(found(&lab, "menu-item: Rename"));
    walk(&mut lab, &[key("Escape"), click("Create"), click("menu-item: Folder")]);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::CreateFolder { folder: Some(_), .. }))));
    walk(&mut lab, &[click("More")]);
    assert!(found(&lab, "menu-item: Rename"));
    walk(&mut lab, &[key("Escape"), click("Back"), click("library-play")]);
    assert_eq!(lab.app().page().route, Route::Home);
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Player(Command::PlayContext{uri,..}) if *uri==Uri::liked_songs())));
    walk(&mut lab, &[click("library-item"), key("Down"), key("Enter")]);
    assert!(matches!(lab.app().page().route, Route::Playlist(_)));
    walk(&mut lab, &[key("shift+Enter")]);
    assert!(lab.effects().contains(&Effect::Player(Command::Resume)));
    walk(&mut lab, &[Step::RightClick(name("library-item#2"))]);
    assert!(found(&lab, "menu-item: Rename"));
    walk(&mut lab, &[key("Escape"), Step::DoubleClick(name("library-item#3"))]);
    assert!(lab.effects().iter().filter(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))).count() >= 2);
    walk(&mut lab, &[key("Delete")]);
    assert!(matches!(lab.app().dialog, Some(Dialog::Confirm(Change::Save { to: false, .. }))));
}

#[test]
fn scrolling_fetches_later_pages_and_drops_require_the_right_target() {
    let mut lab = Lab::new(&Setup { page: "/playlist/x".into(), ..Setup::default() }).unwrap();
    walk(
        &mut lab,
        &[
            Step::Hover(name("library-item")),
            Step::Wheel(50.),
            Step::Wait(600),
            Step::MiddleClick(name("library-item")),
            key("Escape"),
        ],
    );
    assert!(bounds(&lab, "library-grid")[1] < -3000.);
    assert!(found(&lab, "library-item"));
    walk(&mut lab, &[Step::Wheel(-50.), Step::Wait(600), Step::Drag(name("tracklist-row"), name("library-item#1"))]);
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Change(Change::AddToPlaylist{items,..}) if !items.is_empty())));
    walk(&mut lab, &[Step::Drag(name("library-item#1"), name("library-item#2"))]);
    assert!(matches!(
        lab.app().dialog,
        Some(Dialog::Confirm(Change::MoveLibrary { pinned: false, folder: Some(_), .. }))
    ));
}

#[test]
fn physical_scaling_preserves_logical_sizes() {
    for scale in [1.25, 1.5] {
        let lab = Lab::new(&Setup { scale, ..Setup::default() }).unwrap();
        assert_eq!(bounds(&lab, "library-item"), [16., 213., 264., 64.]);
        assert_eq!(bounds(&lab, "entity-image"), [24., 221., 48., 48.]);
    }
}

#[test]
fn loading_error_retry_and_empty_are_distinct() {
    use gravify_model::LibraryPage;
    use gravify_state::{Answer, App, Effect, Event, Failure, LibraryView, Query, SavedPanels};
    use gravify_ui::{
        rust_glass::{vec2, Context},
        Interface,
    };
    let mut app = App::new(1440, &SavedPanels { left: LeftState::Collapsed, ..Default::default() });
    app.handle(Event::SignedIn, 0.);
    let mut client = Interface::new(app);
    client.marks = Some(vec![]);
    let mut ctx = Context::new();
    let mut frame = |client: &mut Interface, now| {
        ctx.begin_frame(vec2(1440., 900.), 1., now, &[]);
        let todo = client.frame(&mut ctx);
        ctx.end_frame();
        todo.effects
    };
    let has = |client: &Interface, name: &str| client.marks.as_ref().unwrap().iter().any(|m| m.name == name);
    let q = Query::Library(LibraryView::default(), 0);
    assert!(frame(&mut client, 0.).contains(&Effect::Fetch(q.clone())));
    assert!(has(&client, "library-placeholder"));
    client.event(Event::Answer(q.clone(), Err(Failure::Offline)), 0.1);
    frame(&mut client, 0.2);
    assert_eq!(client.app.panels.left_state(), LeftState::Default);
    frame(&mut client, 0.3);
    assert!(has(&client, "library-error"));
    client.app.act(gravify_state::Action::TryAgain, 0.4);
    assert!(frame(&mut client, 0.5).contains(&Effect::Fetch(q.clone())));
    client.event(Event::Answer(q, Ok(Answer::Library(LibraryPage::default()))), 0.6);
    frame(&mut client, 0.7);
    assert!(has(&client, "library-empty"));
    assert!(!has(&client, "Expand Your Library"));
}

#[test]
fn keyboard_opens_sort_and_moves_between_views() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("sort-and-view-picker"), key("Down"), key("Enter")]);
    assert_eq!(lab.app().panels.library.sort(None), (Sort::RecentlyAdded, false));
    walk(&mut lab, &[key("Down"), key("Down"), key("Down"), key("Enter"), key("Escape")]);
    assert_eq!(lab.app().panels.library.layout, Layout::Compact);
    walk(&mut lab, &[click("library-item"), key("End"), key("Home"), Step::Wait(600)]);
    assert_eq!(bounds(&lab, "library-grid")[1], 213.);
}

#[test]
fn fullscreen_uses_the_space_to_the_left_of_the_open_right_panel() {
    use gravify_state::{library::Choice, Action, Answer, App, Event, LibraryView, Query, RightPanel, SavedPanels};
    use gravify_ui::{
        rust_glass::{vec2, Context},
        Interface,
    };
    for (width, height, right, expected, columns) in
        [(800, 600, 280, 496., 3), (1440, 900, 377, 1039., 6), (1920, 1080, 377, 1519., 9)]
    {
        let mut app = App::new(
            width,
            &SavedPanels { right: Some(RightPanel::Queue), right_width: Some(right), ..Default::default() },
        );
        app.handle(Event::SignedIn, 0.);
        app.act(Action::LibraryFullscreen(true), 0.);
        app.act(Action::Library(Choice::Layout(Layout::LargeGrid)), 0.);
        let q = Query::Library(LibraryView::default(), 0);
        app.act(Action::Want(q.clone()), 0.);
        let Answer::Library(page) = gravify_lab::fake::answer(&q) else { unreachable!() };
        app.handle(Event::Answer(q, Ok(Answer::Library(page))), 0.);
        let mut client = Interface::new(app);
        client.marks = Some(vec![]);
        let mut ctx = Context::new();
        ctx.begin_frame(vec2(width as f32, height as f32), 1., 0., &[]);
        client.frame(&mut ctx);
        ctx.end_frame();
        let marks = client.marks.unwrap();
        let area = marks.iter().find(|m| m.name == "left-sidebar").unwrap().rect;
        assert_eq!(area.width(), expected);
        let row = marks.iter().filter(|m| m.name == "library-item" && m.rect.min.y == 174.).count();
        assert_eq!(row, columns);
        let cover = marks.iter().find(|m| m.name == "entity-image").unwrap().rect;
        assert_eq!(cover.min, vec2(28., 186.));
    }
}

#[test]
fn l4_create_uses_the_available_entries() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("Create")]);
    let entries = lab
        .outcome()
        .elements
        .into_iter()
        .filter_map(|e| e.name.strip_prefix("menu-item: ").map(str::to_owned))
        .collect::<Vec<_>>();
    assert_eq!(entries, ["Playlist", "Folder", "Jam"]);
    // Opened with the pointer, no entry is chosen yet.
    walk(&mut lab, &[key("Down"), key("Down"), key("Enter")]);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::CreateFolder { .. }))));
    lab.set_mixed_playlist_creation(true);
    walk(&mut lab, &[click("Create")]);
    assert_eq!(bounds(&lab, "context-menu")[3], 281.0);
    assert!(found(&lab, "menu-item: Mixed Playlist"));
    let badge = bounds(&lab, "menu-badge: Beta");
    assert_eq!([badge[2], badge[3]], [34., 16.]);
    walk(&mut lab, &[click("menu-item: Mixed Playlist")]);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::CreateMixedPlaylist { .. }))));
}

#[test]
fn l15_escape_only_clears_library_search_with_focus_inside() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[key("ctrl+alt+f"), Step::Type("no_results_1234".into()), click("volume-slider"), key("Escape")]);
    assert!(found(&lab, "library-no-results"));
    walk(&mut lab, &[click("library-search"), key("Escape")]);
    assert!(found(&lab, "library-item"));
    assert!(!found(&lab, "library-no-results"));
}

#[test]
fn l46_drag_an_album_to_the_queue_button_queue_and_playlist() {
    use gravify_model::UriKind;
    let mut lab = Lab::new(&Setup {
        page: "/playlist/small".into(),
        right: Some(gravify_state::RightPanel::Queue),
        ..Setup::default()
    })
    .unwrap();
    let album = |items: &[Uri]| items.len() == 1 && items[0].kind() == UriKind::Album;
    let drag = |to| Step::Drag(name("library-item#4"), name(to));
    for (i, target) in ["control-button-queue", "queue-row"].into_iter().enumerate() {
        walk(&mut lab, &[drag(target)]);
        let added = lab
            .effects()
            .iter()
            .filter(|e| matches!(e, Effect::Player(Command::AddToQueue(items)) if album(items)))
            .count();
        assert_eq!(added, i + 1, "{target}");
    }
    walk(&mut lab, &[drag("tracklist-row")]);
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Change(Change::AddToPlaylist {items,..}) if album(items))));
    let before = lab.effects().len();
    walk(&mut lab, &[Step::Drag(name("library-item#2"), name("tracklist-row"))]);
    assert!(!lab.effects()[before..].iter().any(|e| matches!(e, Effect::Change(Change::AddToPlaylist { .. }))));
}

#[test]
fn l50_liked_songs_has_queue_and_local_files_has_no_menu() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[Step::RightClick(name("library-item"))]);
    assert!(found(&lab, "menu-item: Add to queue"));
    lab.act(Action::Set(Setting::Switch(Switch::LocalFiles, true)));
    walk(&mut lab, &[key("Escape"), Step::Wait(600), Step::RightClick(name("library-item#2"))]);
    assert!(!found(&lab, "context-menu"));
}

#[test]
fn the_songs_on_this_pc_are_a_row_of_the_library_while_the_setting_is_on() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let set = |lab: &mut Lab, on| {
        lab.act(Action::Set(Setting::Switch(Switch::LocalFiles, on)));
        lab.wait(600);
    };
    assert!(!local_row(&lab));
    set(&mut lab, true);
    assert!(local_row(&lab));
    let counted =
        |m: &gravify_ui::rust_glass::paint::Mark| matches!(&m.what, Painted::Text(text) if text.ends_with("1 song"));
    assert!(
        lab.painted().iter().any(counted),
        "nobody has opened the page, but the row knows how many songs there are"
    );
    walk(&mut lab, &[click("library-item#2"), Step::Wait(600)]);
    assert_eq!(lab.app().page().route, Route::LocalFiles);
    assert!(found(&lab, "local-files-page"));
    lab.act(Action::Go(Route::Settings.into()));
    lab.wait(600);

    let filter = |lab: &mut Lab, filters: &[Filter]| {
        lab.act(Action::Library(gravify_state::library::Choice::Filter(None, filters.to_vec())));
        lab.wait(600);
        local_row(lab)
    };
    assert!(filter(&mut lab, &[Filter::Playlists]));
    assert!(!filter(&mut lab, &[Filter::Playlists, Filter::ByYou]));
    assert!(!filter(&mut lab, &[Filter::Albums]));
    assert!(filter(&mut lab, &[]));
    set(&mut lab, false);
    assert!(!local_row(&lab));
}

/// The server knows nothing of this row, so it cannot pin it. Nothing else can stand beside it by hand either.
#[test]
fn the_row_of_the_songs_on_this_pc_cannot_be_pinned_by_dragging() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.act(Action::Set(Setting::Switch(Switch::LocalFiles, true)));
    lab.wait(600);
    let edge = |lab: &Lab, i: usize, low: bool| {
        let all = lab.outcome().elements;
        let [x, y, w, h] = all.iter().filter(|e| e.name == "library-item").nth(i).unwrap().rect;
        Target::At(x + w / 2., y + if low { h - 4. } else { 4. })
    };
    let moves = |lab: &Lab| {
        let asks = matches!(lab.app().dialog, Some(Dialog::Confirm(Change::MoveLibrary { .. })));
        asks || lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::MoveLibrary { .. })))
    };
    for (from, to) in [(2, 0), (2, 1), (2, 5), (4, 2)] {
        for low in [false, true] {
            let to = edge(&lab, to, low);
            walk(&mut lab, &[Step::Drag(name(&format!("library-item#{from}")), to)]);
            assert!(!moves(&lab), "{from}");
        }
    }
    // Another row can be pinned so.
    let to = edge(&lab, 0, false);
    walk(&mut lab, &[Step::Drag(name("library-item#4"), to)]);
    assert!(moves(&lab));
}

#[test]
fn the_search_and_the_order_scroll_away_with_the_list() {
    let mut lab = Lab::new(&Setup { page: "/playlist/x".into(), ..Setup::default() }).unwrap();
    let still = [bounds(&lab, "expand-button"), bounds(&lab, "sort-and-view-picker"), bounds(&lab, "library-grid")];
    let header = [bounds(&lab, "Create"), bounds(&lab, "carousel-scroller")];
    walk(&mut lab, &[Step::Hover(name("library-item")), Step::Wheel(0.25), Step::Wait(500)]);
    let by = still[2][1] - bounds(&lab, "library-grid")[1];
    assert!(by > 0. && by < 42., "{by}");
    for (name, old) in ["expand-button", "sort-and-view-picker"].iter().zip(still) {
        assert_eq!(bounds(&lab, name)[1], old[1] - by, "{name}");
    }
    assert_eq!([bounds(&lab, "Create"), bounds(&lab, "carousel-scroller")], header);
    // Back at the first item, the row is there again.
    walk(&mut lab, &[Step::Wheel(20.), Step::Click(name("library-item#2")), key("Home"), Step::Wait(600)]);
    assert_eq!(bounds(&lab, "sort-and-view-picker"), still[1]);
}

#[test]
fn a_folder_and_the_list_around_it_keep_their_own_place() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let start = bounds(&lab, "library-grid")[1];
    walk(&mut lab, &[Step::Hover(name("library-item")), Step::Wheel(0.25), Step::Wait(500)]);
    let top = bounds(&lab, "library-grid")[1];
    assert!(top < start);
    walk(&mut lab, &[click("library-item#2")]);
    assert!(found(&lab, "Rename Folder"));
    assert_eq!(bounds(&lab, "library-grid")[1], start);
    walk(&mut lab, &[click("Back")]);
    assert_eq!(bounds(&lab, "library-grid")[1], top);
}

#[test]
fn an_arrow_leads_out_of_a_folder_in_the_narrow_sidebar() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("Collapse Your Library")]);
    let (plus, first) = (bounds(&lab, "Create"), bounds(&lab, "entity-image"));
    let rows = lab.outcome().elements.iter().filter(|e| e.name == "library-item").count();
    assert!(!found(&lab, "Back"));
    walk(&mut lab, &[click("library-item#2"), Step::Wait(500)]);
    assert_eq!(bounds(&lab, "Back")[1..], [plus[1], 32., 32.], "where the plus was");
    assert_eq!(bounds(&lab, "Create")[1], plus[1] + 40.);
    assert_eq!(bounds(&lab, "entity-image")[1], first[1] + 40.);
    walk(&mut lab, &[click("Back"), Step::Wait(500)]);
    assert!(!found(&lab, "Back"));
    assert_eq!((bounds(&lab, "Create"), bounds(&lab, "entity-image")), (plus, first));
    assert_eq!(lab.outcome().elements.iter().filter(|e| e.name == "library-item").count(), rows);
}

#[test]
fn what_is_held_over_the_arrow_of_the_narrow_sidebar_leads_out_of_the_folder() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("Collapse Your Library"), click("library-item#2"), Step::Wait(500)]);
    walk(&mut lab, &[Step::Carry(name("library-item"), name("Back")), Step::Wait(600)]);
    assert!(!found(&lab, "Back"));
    assert_eq!(lab.app().panels.left_state(), LeftState::Collapsed, "the arrow is meant, not the sidebar");
}

#[test]
fn what_is_held_over_a_row_of_the_narrow_sidebar_opens_the_sidebar() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("Collapse Your Library"), Step::Wait(500)]);
    let route = lab.app().page().clone();
    walk(&mut lab, &[Step::Carry(name("library-item#4"), name("library-item#6")), Step::Wait(400)]);
    assert_eq!(lab.app().panels.left_state(), LeftState::Default);
    assert_eq!(lab.app().page(), &route, "there is time to find the row in the wide one");
}

#[test]
fn escape_clears_the_search_and_then_gives_the_focus_to_its_button() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let title = bounds(&lab, "Your Library")[0];
    walk(&mut lab, &[key("ctrl+alt+f"), Step::Type("no_results_1234".into()), key("Escape"), Step::Wait(1000)]);
    assert!(found(&lab, "library-search"));
    assert!(found(&lab, "library-item"));
    // The keyboard is in the library, so its title makes room for the button that collapses it.
    assert_eq!(bounds(&lab, "Your Library")[0], title + 24.);
    walk(&mut lab, &[key("Escape"), Step::Wait(1000)]);
    assert!(!found(&lab, "library-search"));
    assert!(!found(&lab, "hover-or-focus-tooltip"));
    assert_eq!(bounds(&lab, "Your Library")[0], title + 24.);
    walk(&mut lab, &[key("Enter")]);
    assert!(found(&lab, "library-search"));
    walk(&mut lab, &[key("Escape"), click("main-view"), Step::Wait(1000)]);
    assert_eq!(bounds(&lab, "Your Library")[0], title);
}

#[test]
fn escape_gives_the_focus_back_to_the_order() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("sort-and-view-picker"), key("Escape")]);
    assert!(!found(&lab, "sort-and-view-menu"));
    walk(&mut lab, &[key("Down")]);
    assert!(found(&lab, "sort-and-view-menu"));
}

#[test]
fn the_arrow_of_the_order_points_up_until_it_is_reversed() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("sort-and-view-picker")]);
    let (menu, sign) = (bounds(&lab, "sort-and-view-menu"), bounds(&lab, "order-up"));
    assert_eq!(sign[0] + sign[2] + 20., menu[0] + menu[2]);
    walk(&mut lab, &[click("Recents")]);
    assert!(found(&lab, "order-down"));
    assert!(!found(&lab, "order-up"));
}

#[test]
fn a_folder_slides_open_and_shut_and_never_shows_placeholders() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let height = |lab: &Lab| bounds(lab, "library-grid")[3];
    let toggle = |lab: &mut Lab, frames: usize| -> Vec<f32> {
        lab.step(&Step::Tap(name("library-folder-toggle"))).unwrap();
        let one = |_| {
            lab.step(&Step::Frames(1)).unwrap();
            assert!(!found(lab, "library-placeholder"));
            height(lab)
        };
        (0..frames).map(one).collect()
    };
    let shut = height(&lab);
    let opening = toggle(&mut lab, 40);
    let open = opening[39];
    assert!(open >= shut + 64., "nothing opened");
    assert!(opening[2] < shut + 0.7 * (open - shut), "it jumps: {opening:?}");
    assert!(opening.windows(2).all(|w| w[1] >= w[0]), "{opening:?}");
    // It turns around on the way.
    let half = toggle(&mut lab, 4)[3];
    assert!(half < open && half > shut, "{half}");
    assert_eq!(toggle(&mut lab, 40)[39], open);
    let closing = toggle(&mut lab, 40);
    assert!(closing[2] > shut + 0.3 * (open - shut), "it jumps: {closing:?}");
    assert_eq!(closing[39], shut);
    assert!(!lab.moving());
}

/// How much lower the right end of the lower edge of the sign of an entry is than its left end, in pixels.
fn slope(lab: &mut Lab, entry: &str) -> i32 {
    let [x, y, _, height] = bounds(lab, entry);
    let (left, top) = ((x + 32. - 16.) as usize, (y + height / 2. - 16.) as usize);
    let (wide, all) = (1440, lab.pixels());
    let lit = |x: usize, y: usize| all[((top + y) * wide + left + x) * 4 + 1] > 130;
    let lowest: Vec<_> = (0..32).filter_map(|x| (0..32).rev().find(|y| lit(x, *y)).map(|y| y as i32)).collect();
    let ends = lowest.len() / 4;
    lowest[lowest.len() - ends] - lowest[ends - 1]
}

#[test]
fn the_signs_of_the_create_menu_turn_under_the_pointer() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    walk(&mut lab, &[click("Create")]);
    assert_eq!(slope(&mut lab, "menu-item: Folder"), 0, "it stands straight");
    walk(&mut lab, &[Step::Hover(name("menu-item: Folder")), Step::Wait(400)]);
    assert!(slope(&mut lab, "menu-item: Folder") > 0, "turned clockwise");
    walk(&mut lab, &[Step::Hover(name("menu-item: Jam")), Step::Wait(400)]);
    assert_eq!(slope(&mut lab, "menu-item: Folder"), 0, "and back");
}

#[test]
fn a_long_explanation_in_the_create_menu_stays_in_its_entry() {
    for (width, height) in [(1440, 900), (800, 600)] {
        for language in ["en", "tr"] {
            let mut lab = Lab::new(&Setup { width, height, ..Setup::default() }).unwrap();
            lab.act(Action::Set(Setting::Language(language.into())));
            lab.wait(100);
            walk(&mut lab, &[click("Create"), Step::Wait(400)]);
            let [x, y, w, h] = bounds(&lab, "context-menu");
            let elements = lab.outcome().elements;
            let rows: Vec<_> = elements.iter().filter(|e| e.name.starts_with("menu-item: ")).map(|e| e.rect).collect();
            let last = rows.last().unwrap();
            assert_eq!(last[1] + last[3] + 4., y + h, "{width} {language}: no hole below");
            let painted = lab.painted();
            let own = painted.iter().find(|m| matches!(&m.what, Painted::Text(t) if &**t == "Jam")).unwrap().layer;
            let words = painted.iter().filter(|m| m.layer == own && matches!(m.what, Painted::Text(_)));
            let mut seen = 0;
            for m in words.filter(|m| m.rect.min.x > x && m.rect.max.x < x + w) {
                let inside = |r: &[f32; 4]| m.rect.min.y >= r[1] && m.rect.max.y <= r[1] + r[3];
                assert!(rows.iter().any(inside), "{width} {language}: {:?} {:?}", m.what, m.rect);
                seen += 1;
            }
            assert_eq!(seen, 2 * rows.len());
        }
    }
}

#[test]
fn turkish_library_translates_the_creator_and_playlist_filters() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.act(Action::Set(Setting::Language("tr".into())));
    lab.act(Action::DragLeft(480));
    walk(&mut lab, &[Step::Wait(400), click("Çalma listeleri"), Step::Wait(400), click("sort-and-view-picker")]);
    for label in ["Oluşturan", "Senin", "Spotify'ın"] {
        assert!(found(&lab, label), "{label}");
    }
    walk(&mut lab, &[click("Oluşturan"), key("Escape"), click("Senin")]);
    assert_eq!(lab.app().panels.library.filters(None), [Filter::Playlists, Filter::ByYou]);
}
