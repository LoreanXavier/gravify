//! The Themes page and what a theme does to the whole window.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::theme::{built_in, Backdrop, Intent, Notice, PlayerBar};
use gravify_state::{Action, Effect, RightPanel, Route, Setting, SettingsTask};

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1440, height: 900, ..Setup::default() }).unwrap()
}

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn click(l: &mut Lab, name: &str) {
    l.step(&Step::Click(mark(name))).unwrap_or_else(|e| panic!("click {name}: {e}"));
    l.wait(50);
}

fn pixel(l: &mut Lab, x: usize, y: usize) -> [u8; 3] {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    let at = (y * frame.width as usize + x) * 4;
    pixels[at..at + 3].try_into().unwrap()
}

fn on(l: &Lab) -> (String, String) {
    let look = &l.app().settings.appearance;
    (look.theme.clone(), look.scheme.clone())
}

fn seen(l: &Lab) -> String {
    l.app().theme().0.id.clone()
}

#[test]
fn a_click_keeps_a_theme_and_the_pointer_only_tries_one() {
    let mut l = page("/themes");
    let before = pixel(&mut l, 720, 3);
    l.step(&Step::Hover(mark("theme:ember"))).unwrap();
    l.wait(100);
    assert_eq!(seen(&l), "original", "a pointer that passes by changes nothing");
    l.wait(400);
    assert_eq!((seen(&l), on(&l).0), ("ember".into(), "original".into()));
    l.wait(400);
    assert_ne!(pixel(&mut l, 720, 3), before);
    l.step(&Step::Hover(Target::At(720., 890.))).unwrap();
    l.wait(700);
    assert_eq!(seen(&l), "original");
    assert_eq!(pixel(&mut l, 720, 3), before, "the way back ends where it began");
    assert!(!l.effects().contains(&Effect::SaveSettings));

    click(&mut l, "theme:ember");
    assert_eq!(on(&l).0, "ember");
    assert!(l.effects().contains(&Effect::SaveSettings));
}

#[test]
fn a_theme_that_is_seen_comes_along_until_it_is_kept_or_ended() {
    let mut l = page("/themes");
    l.step(&Step::Hover(mark("theme:ember"))).unwrap();
    l.wait(500);
    assert!(l.find(&mark("held-theme")).is_err(), "a theme under the pointer needs no bar");
    for to in [Route::Home, Route::Settings, Route::LocalFiles] {
        l.act(Action::Go(to.into()));
        l.wait(500);
        assert_eq!((seen(&l), on(&l).0), ("ember".into(), "original".into()));
        l.find(&mark("held-theme")).unwrap();
    }
    click(&mut l, "held-theme-end");
    l.wait(100);
    assert_eq!(seen(&l), "original");
    assert!(l.find(&mark("held-theme")).is_err() && !l.effects().contains(&Effect::SaveSettings));
}

#[test]
fn the_button_on_a_theme_holds_it_and_the_bar_keeps_it() {
    let mut l = page("/themes");
    click(&mut l, "theme-preview:ember");
    l.step(&Step::Hover(Target::At(720., 890.))).unwrap();
    l.wait(700);
    assert_eq!((seen(&l), on(&l).0), ("ember".into(), "original".into()), "it stays without the pointer");
    // Another one is tried, and then the held one is back.
    l.step(&Step::Hover(mark("theme:gravify"))).unwrap();
    l.wait(500);
    assert_eq!(seen(&l), "gravify");
    l.step(&Step::Hover(Target::At(720., 890.))).unwrap();
    l.wait(700);
    assert_eq!(seen(&l), "ember");
    l.act(Action::Go(Route::Home.into()));
    l.wait(100);
    click(&mut l, "held-theme-keep");
    assert_eq!((seen(&l), on(&l).0), ("ember".into(), "ember".into()));
    assert!(l.find(&mark("held-theme")).is_err() && l.effects().contains(&Effect::SaveSettings));
}

#[test]
fn a_message_stands_above_the_bar_of_a_theme() {
    for (width, height) in [(800, 600), (1440, 900)] {
        let mut l = Lab::new(&Setup { width, height, page: "/themes".into(), ..Setup::default() }).unwrap();
        l.act(Action::Set(Setting::Theme(Intent::Hold(Some(("ember".into(), String::new()))))));
        l.act(Action::Copy { text: "a".into(), is_link: true });
        l.wait(400);
        let area = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
        let (bar, message) = (area("held-theme"), area("snackbar"));
        assert!(bar[0] >= 8. && bar[0] + bar[2] <= width as f32 - 8., "{width}: {bar:?}");
        assert!(message[1] + message[3] < bar[1], "{width}: {message:?} {bar:?}");
        assert!(bar[1] + bar[3] < area("now-playing-bar")[1]);
    }
}

#[test]
fn a_dot_chooses_a_scheme() {
    let mut l = page("/themes");
    let theme = built_in().iter().find(|t| t.id == "gravify").unwrap();
    let scheme = &theme.schemes[1].name;
    click(&mut l, &format!("scheme:gravify:{scheme}"));
    assert_eq!(on(&l), ("gravify".into(), scheme.clone()));
}

#[test]
fn the_page_is_reached_from_the_profile_menu_and_the_settings() {
    let mut l = page("/");
    click(&mut l, "user-widget-link");
    l.wait(350);
    click(&mut l, "menu-item: Themes");
    assert_eq!(l.app().page().route, Route::Themes);
    let mut l = page("/preferences");
    click(&mut l, "settings-search-button");
    l.step(&Step::Type("themes".into())).unwrap();
    l.wait(50);
    click(&mut l, "gravify.themes");
    assert_eq!(l.app().page().route, Route::Themes);
}

#[test]
fn every_theme_can_be_edited_from_its_card() {
    let mut l = page("/themes");
    // The chosen one, and one that is only looked at.
    for (id, name) in [("original", "My Original"), ("gravify", "My gravify")] {
        click(&mut l, &format!("theme-edit:{id}"));
        assert_eq!(l.app().look.draft.as_ref().unwrap().name, name);
        click(&mut l, "theme-discard");
        assert_eq!((on(&l).0.as_str(), l.app().settings.appearance.own.len()), (id, 0));
    }
    click(&mut l, "theme-edit:gravify");
    click(&mut l, "theme-save");
    click(&mut l, "theme-edit:own-1");
    click(&mut l, "theme-save");
    assert_eq!(l.app().settings.appearance.own.len(), 1, "an own theme is changed and not copied");
}

/// Where the topmost thing with this name is: x, y, width and height.
fn last(l: &Lab, name: &str) -> [f32; 4] {
    let all = l.outcome().elements;
    all.iter().rev().find(|m| m.name == name).unwrap_or_else(|| panic!("no {name}")).rect
}

#[test]
fn leaving_an_unsaved_theme_asks_first() {
    let edited = |change: bool| {
        let mut l = page("/themes");
        click(&mut l, "theme-edit");
        if change {
            l.step(&Step::Drag(mark("theme-number:Space between panels"), Target::At(2000., 0.))).unwrap();
        }
        click(&mut l, "home-button");
        l.wait(400);
        l
    };
    let asks = |l: &Lab| l.app().dialog == Some(gravify_state::Dialog::UnsavedTheme);

    let l = edited(false);
    assert!(!asks(&l) && l.app().page().route == Route::Home && l.app().look.draft.is_none());

    for (button, goes, own) in [("Save", true, 1), ("Don't save", true, 0), ("Cancel", false, 0)] {
        let mut l = edited(true);
        assert!(asks(&l) && l.app().page().route == Route::Themes, "{button}");
        // The editor below has buttons of the same names. Those of the question come last.
        let at = last(&l, button);
        l.step(&Step::Click(Target::At(at[0] + at[2] / 2., at[1] + at[3] / 2.))).unwrap();
        l.wait(400);
        let app = l.app();
        assert_eq!((app.page().route == Route::Home, app.settings.appearance.own.len()), (goes, own), "{button}");
        assert_eq!((app.dialog.is_none(), app.look.draft.is_some()), (true, !goes), "{button}");
    }

    // Escape is a no, and Enter saves.
    let mut l = edited(true);
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(400);
    assert!(!asks(&l) && l.app().look.draft.is_some() && l.app().page().route == Route::Themes);
    click(&mut l, "home-button");
    l.wait(400);
    l.step(&Step::Key("Enter".into())).unwrap();
    l.wait(400);
    assert_eq!((l.app().page().route == Route::Home, l.app().settings.appearance.own.len()), (true, 1));
}

#[test]
fn the_question_about_an_unsaved_theme_fits_in_every_language() {
    for &language in gravify_state::settings::Language::ALL {
        let mut l = page("/themes");
        l.act(Action::Set(Setting::Language(language.code().into())));
        click(&mut l, "theme-edit");
        l.step(&Step::Drag(mark("theme-number:Space between panels"), Target::At(2000., 0.))).unwrap();
        click(&mut l, "home-button");
        l.wait(400);
        let dialog = last(&l, "dialog");
        let mut left = dialog[0] + dialog[2];
        for button in ["Save", "Don't save", "Cancel"] {
            let [x, y, w, h] = last(&l, button);
            assert!(x + w <= left && x >= dialog[0] + 16. && y + h <= dialog[1] + dialog[3], "{language:?} {button}");
            left = x;
        }
    }
}

#[test]
fn the_editor_goes_on_where_it_was_when_the_program_ended() {
    let mut l = page("/themes");
    click(&mut l, "theme-edit");
    click(&mut l, "theme-name");
    l.step(&Step::Key("ctrl+a".into())).unwrap();
    l.step(&Step::Type("Tea time".into())).unwrap();
    click(&mut l, "theme-hex");
    l.step(&Step::Key("ctrl+a".into())).unwrap();
    l.step(&Step::Type("#ff8800".into())).unwrap();
    l.wait(50);
    let file = serde_json::to_string(&l.app().settings).unwrap();

    let mut l = page("/");
    // It opens the editor again, also when it usually begins elsewhere.
    l.event(gravify_state::Event::SettingsLoaded(Box::new(serde_json::from_str(&file).unwrap())));
    l.wait(100);
    let (theme, scheme) = l.app().theme();
    assert_eq!((theme.name.as_str(), scheme.colors.accent.0.to_u32()), ("Tea time", 0xff8800));
    l.wait(300);
    assert_eq!(l.app().page().route, Route::Themes);
    assert_eq!(l.app().theme().0.name, "Tea time", "the page gives it no other name");
    click(&mut l, "theme-save");
    let look = &l.app().settings.appearance;
    assert_eq!((look.own.len(), look.own[0].name.as_str(), &look.draft), (1, "Tea time", &None));
}

#[test]
fn the_editor_shows_each_step_and_saves_only_when_asked() {
    let mut l = page("/themes");
    click(&mut l, "theme-edit");
    assert!(l.app().look.draft.is_some());
    l.step(&Step::Drag(mark("theme-number:Space between panels"), Target::At(2000., 0.))).unwrap();
    assert_eq!(l.app().theme().0.style.gap, 24.);
    click(&mut l, "theme-discard");
    assert_eq!((on(&l).0.as_str(), l.app().settings.appearance.own.len()), ("original", 0));

    click(&mut l, "theme-edit");
    click(&mut l, "theme-name");
    l.step(&Step::Key("ctrl+a".into())).unwrap();
    l.step(&Step::Type("Tea time".into())).unwrap();
    click(&mut l, "theme-hex");
    l.step(&Step::Key("ctrl+a".into())).unwrap();
    l.step(&Step::Type("#ff8800".into())).unwrap();
    l.wait(50);
    click(&mut l, "theme-save");
    let (theme, scheme) = l.app().theme();
    assert_eq!((theme.name.as_str(), theme.is_own()), ("Tea time", true));
    assert_eq!(scheme.colors.accent.0.to_u32(), 0xff8800);
    click(&mut l, "theme-delete");
    assert_eq!(l.app().settings.appearance.own.len(), 1, "it asks once more");
    click(&mut l, "theme-delete");
    assert_eq!((on(&l).0.as_str(), l.app().settings.appearance.own.len()), ("original", 0));
}

#[test]
fn files_go_through_the_host() {
    let mut l = page("/themes");
    click(&mut l, "theme-import");
    assert!(l.effects().contains(&Effect::SettingsTask(SettingsTask::PickTheme)));
    let file = Intent::Import { file: "user.css".into(), text: "a {}".into() };
    l.event(gravify_state::Event::Theme(file));
    l.wait(50);
    assert!(matches!(l.app().look.notice, Some(Notice::Failed(_))));
    assert!(l.find(&mark("theme-notice")).is_ok());
    click(&mut l, "theme-export");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::SettingsTask(SettingsTask::SaveTheme { .. }))));
}

/// Drawing with a theme costs nothing once the change is over: no page asks for frames.
#[test]
fn every_theme_comes_to_rest() {
    let mut l = page("/themes");
    for theme in built_in() {
        l.theme(&theme.id).unwrap();
        assert_eq!(seen(&l), theme.id);
        let (first, second) = (l.png().unwrap(), {
            l.wait(300);
            l.png().unwrap()
        });
        assert_eq!(first, second, "{} still moves", theme.id);
    }
}

/// A light picture behind dark panels once stood still from a fifth of the slider on.
#[test]
fn more_of_an_own_picture_is_seen_with_each_step_of_the_slider() {
    for (theme, much) in [("gravify", 20), ("paper", 60)] {
        let mut l = page("/");
        l.theme(theme).unwrap();
        l.act(Action::Set(Setting::Theme(Intent::Edit)));
        let mut pink = Vec::new();
        for clear in [0.1, 0.3, 0.5, 0.7, 0.9] {
            let mut draft = l.app().look.draft.clone().unwrap();
            (draft.style.backdrop, draft.style.picture) = (Backdrop::Picture, "C:/pastel.png".into());
            (draft.style.clear, draft.style.player_clear) = (clear, None);
            l.act(Action::Set(Setting::Theme(Intent::Draft(draft))));
            l.wait(1500);
            l.wait(1500);
            let [r, g, _] = pixel(&mut l, 853, 613).map(i32::from);
            pink.push(r - g);
        }
        assert!(pink.windows(2).all(|w| w[1] > w[0]) && pink[4] - pink[0] > much, "{theme}: {pink:?}");
    }
}

#[test]
fn a_backdrop_is_seen_through_the_panels_and_a_floating_bar_keeps_its_buttons() {
    let mut l = page("/");
    let theme = built_in().iter().find(|t| t.style.backdrop == Backdrop::Cover).unwrap();
    l.theme(&theme.id).unwrap();
    let clear = pixel(&mut l, 853, 613);
    l.act(Action::Set(Setting::Theme(Intent::Edit)));
    let mut draft = l.app().look.draft.clone().unwrap();
    (draft.style.backdrop, draft.style.player) = (Backdrop::Plain, PlayerBar::Rounded);
    l.act(Action::Set(Setting::Theme(Intent::Draft(draft))));
    l.wait(1000);
    assert_ne!(pixel(&mut l, 853, 613), clear);
    for button in ["control-button-playpause", "queue-button", "volume-bar", "fullscreen-mode-button"] {
        if let Ok(at) = l.find(&mark(button)) {
            assert!(at.y < 900. && at.y > 780., "{button} at {at:?}");
        }
    }
}

/// The bar once lay above its own buttons, but only when the theme was changed while the window was open.
#[test]
fn the_play_button_is_drawn_in_every_theme() {
    let mut l = page("/");
    for theme in built_in() {
        l.theme(&theme.id).unwrap();
        let at = l.find(&mark("control-button-playpause")).unwrap();
        // Inside of the round button, beside its sign, and between it and the next one.
        let (button, bar) =
            (pixel(&mut l, at.x as usize - 11, at.y as usize), pixel(&mut l, at.x as usize - 22, at.y as usize));
        assert_ne!(button, bar, "{}", theme.id);
    }
}

/// Haze gives covers smaller corners than panels. The picture below a clip must not look out behind it.
#[test]
fn a_clip_has_the_corners_of_the_picture_below_it() {
    let mut l = page("/playlist/small");
    l.theme("haze").unwrap();
    click(&mut l, "watch-feed-entity-button");
    l.wait(1500);
    let card = l.outcome().elements.iter().find(|e| e.name == "watch-feed-card").unwrap().rect;
    let (x, y) = (card[0].round() as usize, card[1].round() as usize);
    let (corner, inside) = (pixel(&mut l, x + 4, y + 3), pixel(&mut l, x + 9, y + 9));
    assert!(corner.iter().zip(inside).all(|(a, b)| a.abs_diff(b) < 12), "{corner:?} beside {inside:?}");
}

/// Comfy gives covers rounder corners than fields. The shade under the sign to play must not stick out of them.
fn shade_stays_on(path: &str, cover: &str) {
    let mut l = page(path);
    l.theme("comfy").unwrap();
    l.wait(900);
    let all = l.outcome().elements.iter().filter(|e| e.name == cover).map(|e| e.rect).collect::<Vec<_>>();
    let seen = all.into_iter().filter(|r| r[1] + r[3] < 760.).take(6).collect::<Vec<_>>();
    assert!(seen.len() > 2, "{seen:?}");
    for [x, y, w, h] in seen {
        l.step(&Step::Hover(Target::At(x + w / 2., y + h / 2.))).unwrap();
        l.wait(600);
        let (x, y) = (x.round() as usize, y.round() as usize);
        let (corner, row) = (pixel(&mut l, x + 2, y + 2), pixel(&mut l, x - 3, y + 2));
        assert!(corner.iter().zip(row).all(|(a, b)| a.abs_diff(b) < 6), "{x} {y}: {corner:?} on {row:?}");
    }
}

#[test]
fn the_shade_over_a_result_has_the_corners_of_its_cover() {
    shade_stays_on("/search/coast", "media");
}

#[test]
fn the_shade_over_a_cover_in_the_library_has_its_corners() {
    shade_stays_on("/", "library-play");
}

#[test]
fn turkish_theme_copies_start_with_a_localized_name() {
    let mut l = page("/themes");
    l.act(Action::Set(Setting::Language("tr".into())));
    l.theme("gravify/Night").unwrap();
    click(&mut l, "theme-edit");
    assert_eq!(l.app().theme().0.name, "gravify kopyası");
    click(&mut l, "theme-save");
    click(&mut l, "theme-edit");
    assert_eq!(l.app().theme().0.name, "gravify kopyası");
}

/// How far the brightest and the darkest pixel inside `[x, y, width, height]` are apart.
fn span(l: &mut Lab, [x, y, w, h]: [f32; 4]) -> (u8, u8) {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let across = reader.next_frame(&mut pixels).unwrap().width as usize;
    let mut out = (255, 0);
    for y in y as usize..(y + h) as usize {
        for x in x as usize..(x + w) as usize {
            let level = pixels[(y * across + x) * 4..][..3].iter().map(|c| *c as u32).sum::<u32>() / 3;
            out = (out.0.min(level as u8), out.1.max(level as u8));
        }
    }
    out
}

#[test]
fn covers_and_dark_grounds_look_the_same_in_a_light_theme() {
    let area = |l: &Lab, name: &str| l.outcome().elements.iter().find(|e| e.name == name).unwrap().rect;
    for theme in ["gravify/Night", "gravify/Fog"] {
        let mut l = page("/search");
        l.theme(theme).unwrap();
        l.wait(900);
        let [x, y, w, h] = area(&l, "browse-artwork");
        let (dark, light) = span(&mut l, [x + w * 0.4, y + h * 0.4, w * 0.12, h * 0.12]);
        assert!(light > 60, "{theme}: a cover of the grid is black, {dark} to {light}");
        let [x, y, ..] = area(&l, "browse-category");
        assert!(span(&mut l, [x + 16., y + 16., 60., 24.]).1 > 240, "{theme}: the name on a tile is not white");

        let mut l = page("/playlist/mixed");
        l.theme(theme).unwrap();
        l.wait(900);
        let [x, y, w, h] = area(&l, "toolbar-mix-active");
        let (dark, light) = span(&mut l, [x + 8., y + 8., w - 16., h - 16.]);
        assert!(dark < 60 && light > 220, "{theme}: Mix cannot be read, {dark} to {light}");

        let mut l = page("/playlist/own");
        l.theme(theme).unwrap();
        l.act(Action::ShowDialog(Some(gravify_state::Dialog::Embed(gravify_model::Uri::playlist("own")))));
        l.wait(900);
        let [x, y, w, h] = area(&l, "embed-preview");
        // The card is scrolled to its middle in a low window. The words stand right of the cover.
        let (_, light) = span(&mut l, [x + w * 0.55, y + h * 0.25, w * 0.4, h * 0.6]);
        assert!(light > 240, "{theme}: the words on the card are not white, {light}");
        click(&mut l, "embed-dark");
        l.wait(300);
        let (dark, light) = span(&mut l, [x + w * 0.55, y + h * 0.25, w * 0.4, h * 0.6]);
        assert!(dark < 60 && light > 240, "{theme}: the dark card cannot be read, {dark} to {light}");
    }
}

#[test]
fn a_floating_player_keeps_to_the_columns_above_it() {
    for theme in built_in().iter().filter(|t| t.style.player == PlayerBar::Floating) {
        let mut l = page("/");
        l.act(Action::Set(Setting::Theme(Intent::Choose { theme: theme.id.clone(), scheme: String::new() })));
        l.wait(400);
        let area = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
        let (bar, cover) = (area("now-playing-bar"), area("cover-art-container"));
        let around = [cover[0] - bar[0], cover[1] - bar[1], bar[1] + bar[3] - cover[1] - cover[3]];
        assert_eq!(around, [16., 8., 8.], "{}: left, above and below", theme.id);
    }
}

/// The player of gravify: three panels as wide as those above them, and no empty room between their contents.
#[test]
fn the_player_stands_in_the_columns_of_the_panels() {
    let bar = |width: u32, right: Option<RightPanel>, theme: &str| {
        let setup = Setup { width, height: 900, page: "/".into(), right, showcase: true, ..Setup::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.theme(theme).unwrap();
        l.wait(900);
        l
    };
    let find = |l: &Lab, name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect);
    for width in [1440, 2000, 2560] {
        let l = bar(width, Some(RightPanel::Queue), "gravify");
        let area = |name: &str| find(&l, name).unwrap_or_else(|| panic!("{width}: no {name}"));
        let (row, right, page) = (area("library-item"), area("right-sidebar"), area("main-view"));
        let (cover, title, middle) = (area("cover-art-container"), area("context-item-link"), area("player-controls"));
        assert_eq!((cover[0], title[0]), (row[0] + 8., row[0] + 8. + 48. + 12.), "{width}");
        assert_eq!((middle[0], middle[2]), (page[0], page[2]), "{width}");
        let line = area("playback-progressbar");
        assert!(line[2] > page[2] - 420. && line[3] > 20., "{width}: the line takes the room, {line:?} in {page:?}");
        let (first, last) = (area("lyrics-button"), area("fullscreen-mode-button"));
        assert!(first[0] >= right[0] && last[0] + last[2] <= right[0] + right[2], "{width}");
        assert!(first[0] - right[0] <= 16. && right[0] + right[2] - last[0] - last[2] <= 16., "{width}: both ends");
    }
    // Two rows where one is too narrow, and one panel where three are.
    let row = |width, theme| {
        let l = bar(width, None, theme);
        let [play, line] = ["control-button-playpause", "playback-progressbar"].map(|name| find(&l, name).unwrap());
        (line[1] > play[1] + 16., find(&l, "player-controls").unwrap()[3] == 64.)
    };
    assert_eq!(
        [row(1440, "gravify"), row(1000, "gravify"), row(800, "gravify")],
        [(false, true), (true, true), (true, false)]
    );
    assert_eq!(row(1440, "original"), (true, false));
}

/// The place of the closed panel on the right is no hole above the player when nothing plays. The official look has one.
#[test]
fn the_closed_panel_fills_its_place_without_a_song() {
    let edges = |theme: &str, playing: bool| {
        let setup = Setup { width: 1440, height: 900, page: "/".into(), playing, ..Setup::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.theme(theme).unwrap();
        l.wait(400);
        ["npv-empty", "npv-peek"]
            .map(|name| l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect[0]))
    };
    assert_eq!(edges("gravify", false), [Some(1400.), None]);
    assert_eq!(edges("gravify", true), [None, Some(1400.)]);
    assert_eq!(edges("original", false), [None, None]);
}

/// Another device or a Jam has a strip of its own below the three panels, inside of the window.
#[test]
fn the_strip_of_another_device_stands_below_the_panels_of_the_player() {
    let mut l = page("/");
    l.theme("gravify").unwrap();
    let there = gravify_state::Device { id: "a".into(), name: "Kitchen".into(), active: true, ..Default::default() };
    l.event(gravify_state::Event::Devices([there].into()));
    l.wait(400);
    let area = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
    let (bar, strip) = (area("now-playing-bar"), area("connect-bar-connected"));
    assert_eq!((strip[1], strip[3]), (bar[1] + bar[3] + 4., 24.));
    assert_eq!(strip[1] + strip[3] + 8., 900.);
}

fn place(l: &Lab, name: &str) -> Option<[f32; 4]> {
    l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect)
}

fn family(l: &mut Lab, name: &str) {
    let mut draft = l.app().look.draft.clone().unwrap();
    draft.style.font_family = name.into();
    l.act(Action::Set(Setting::Theme(Intent::Draft(draft))));
    l.wait(600);
}

/// As high as all of it, so that nothing has to be scrolled.
fn editor() -> Lab {
    let mut l = Lab::new(&Setup { page: "/themes".into(), width: 1440, height: 2800, ..Setup::default() }).unwrap();
    l.act(Action::Set(Setting::Theme(Intent::Edit)));
    l.wait(600);
    l
}

#[test]
fn an_installed_font_is_found_by_its_name_and_drawn_at_once() {
    let mut l = editor();
    let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/figtree-title-bold.ttf");
    l.install_font(&font).unwrap();
    click(&mut l, "theme-font-other");
    assert!(place(&l, "theme-fonts").is_some());
    l.step(&Step::Type("no such font anywhere".into())).unwrap();
    assert!(place(&l, "theme-font-none").is_some());
    l.step(&Step::Key("Ctrl+A".into())).unwrap();
    l.step(&Step::Type("figtree TITLE".into())).unwrap();
    l.step(&Step::Key("Enter".into())).unwrap();
    l.wait(300);
    assert_eq!(l.app().theme().0.style.font_family, "Gravify Figtree Title");
    assert!(place(&l, "theme-fonts").is_some(), "another one can be tried");
    assert!(place(&l, "theme-font-note").is_none());
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(50);
    assert!(place(&l, "theme-fonts").is_none());
    // One of ours puts it away again.
    click(&mut l, "theme-choice:Font:System");
    assert_eq!(l.app().theme().0.style.font_family, "");
}

#[test]
fn a_font_that_is_not_here_is_named_and_kept() {
    let mut l = editor();
    family(&mut l, "Nobody Has This Serif");
    assert!(place(&l, "theme-font-note").is_some());
    l.act(Action::Set(Setting::Theme(Intent::Save)));
    let own = &l.app().settings.appearance.own[0];
    assert!(own.export().contains("Nobody Has This Serif"), "the other computer may have it");
}

#[test]
fn a_font_that_is_not_here_changes_nothing_on_screen() {
    let draw = |name: &str| {
        let mut l = page("/");
        l.act(Action::Set(Setting::Theme(Intent::Edit)));
        family(&mut l, name);
        l.pixels()
    };
    assert!(draw("") == draw("Nobody Has This Serif"));
}

/// Wingdings and its like have a sign at the place of each letter. Nobody could read the window, nor find the way back.
/// Whoever gets a theme from somebody else did not even choose it.
#[cfg(windows)]
#[test]
fn a_font_of_signs_is_not_used_for_text() {
    let draw = |name: &str| {
        let mut l = page("/");
        l.act(Action::Set(Setting::Theme(Intent::Edit)));
        family(&mut l, name);
        l.pixels()
    };
    let usual = draw("");
    for name in ["Wingdings", "Webdings", "Symbol"] {
        assert!(draw(name) == usual, "{name}");
        let mut l = editor();
        family(&mut l, name);
        assert!(place(&l, "theme-font-note").is_some(), "{name}");
    }
}

#[test]
fn after_an_installed_font_the_usual_one_looks_as_before() {
    let mut l = page("/");
    let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/figtree-text-bold.ttf");
    l.install_font(&font).unwrap();
    l.act(Action::Set(Setting::Theme(Intent::Edit)));
    family(&mut l, "");
    let usual = l.pixels();
    family(&mut l, "Gravify Figtree");
    assert!(l.pixels() != usual);
    family(&mut l, "");
    assert!(l.pixels() == usual);
}
