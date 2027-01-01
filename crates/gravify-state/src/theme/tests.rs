use super::color::Ground;
use super::*;
use crate::{Action, App, Effect, Setting};

fn grounds(r: &Resolved) -> [(&'static str, Ground); 4] {
    [("page", r.page), ("side", r.side), ("window", r.window), ("player", r.player)]
}

/// Every pair that is drawn on top of each other.
fn check(at: &str, r: &Resolved) {
    for (place, g) in grounds(r) {
        for (name, ink, on, least) in [
            ("text", g.text, g.base, 4.5),
            ("text on raised", g.text, g.raised, 4.5),
            ("text on hover", g.text, g.hover, 4.5),
            ("subdued", g.subdued, g.base, 4.5),
            ("subdued on raised", g.subdued, g.raised, 4.5),
            ("subdued on hover", g.subdued, g.hover, 4.5),
            ("faint", g.faint, g.base, 3.0),
            ("accent", g.accent, g.base, 4.5),
            ("accent on raised", g.accent, g.raised, 4.5),
            ("on accent", g.on_accent, g.accent, 4.5),
            ("on accent hover", g.on_accent, g.accent_hover, 4.5),
            ("error", g.error, g.base, 4.5),
        ] {
            let has = contrast(ink, on);
            assert!(has >= least, "{at}, {place}: {name} has {has:.2}");
        }
        assert!(contrast(g.raised, g.hover) > 1.01, "{at}, {place}: nothing happens under the pointer");
    }
}

#[test]
fn every_file_is_a_theme_and_none_hides_text() {
    assert_eq!(built_in().len(), FILES.len());
    for ((file, text), theme) in FILES.iter().zip(built_in()) {
        assert_eq!(Theme::parse(text).map(|t| t.id), Ok((*file).to_owned()));
        assert!(!theme.about.is_empty() && !theme.is_own());
        let ours = ["original", "gravify", "ember", "paper", "haze"].contains(file);
        assert!(ours || !theme.credit.is_empty() && !theme.license.is_empty() && theme.source.starts_with("https://"));
        for scheme in &theme.schemes {
            let twins = theme.schemes.iter().filter(|s| s.name == scheme.name).count();
            assert_eq!(twins, 1, "{file} has {} twice", scheme.name);
            for accent in [None, Some(0x101010), Some(0xffffff), Some(0x808080), Some(0x3355ff)] {
                check(
                    &format!("{file} {} {accent:x?}", scheme.name),
                    &scheme.colors.resolve(accent.map(RgbColor::from_u32)),
                );
            }
        }
    }
}

#[test]
fn no_combination_of_colors_makes_text_unreadable() {
    let some = [0x000000, 0xffffff, 0x777777, 0x24b558, 0xffa789, 0x101030, 0xf0f0a0].map(Hex::new);
    for window in some {
        for panel in some {
            for text in some {
                let colors = Colors {
                    window,
                    panel,
                    raised: text,
                    hover: window,
                    text,
                    subdued: panel,
                    accent: window,
                    sidebar: Some(text),
                    sidebar_text: Some(text),
                    player: Some(window),
                    line: None,
                    error: Some(panel),
                    glow: None,
                    light: None,
                };
                check(&format!("{window:?} {panel:?} {text:?}"), &colors.resolve(None));
            }
        }
    }
}

fn set(app: &mut App, intent: Intent) -> Vec<Effect> {
    app.act(Action::Set(Setting::Theme(intent)), 0.)
}

fn app() -> App {
    App::new(1440, &Default::default())
}

#[test]
fn a_preview_is_seen_but_not_kept() {
    let mut a = app();
    assert_eq!(a.theme().0.id, ORIGINAL);
    assert_eq!(a.panels.gap(), 8);
    let page = a.panels.main_width();
    assert!(set(&mut a, Intent::Preview(Some(("comfy".into(), "Sakura".into())))).is_empty());
    assert_eq!((a.theme().0.id.as_str(), a.theme().1.name.as_str()), ("comfy", "Sakura"));
    assert_eq!(a.panels.gap(), 4);
    assert_eq!(a.panels.main_width(), page + 16);
    assert!(set(&mut a, Intent::Preview(None)).is_empty());
    assert_eq!((a.theme().0.id.as_str(), a.panels.main_width()), (ORIGINAL, page));
    let choose = Intent::Choose { theme: "nord".into(), scheme: "Snow Storm".into() };
    assert_eq!(set(&mut a, choose.clone()), [Effect::SaveSettings]);
    assert!(set(&mut a, choose).is_empty());

    let held = ("comfy".to_string(), "Sakura".to_string());
    assert!(set(&mut a, Intent::Hold(Some(held))).is_empty());
    set(&mut a, Intent::Preview(Some(("ember".into(), String::new()))));
    assert_eq!(a.theme().0.id, "ember");
    set(&mut a, Intent::Preview(None));
    assert_eq!((a.theme().0.id.as_str(), a.panels.gap()), ("comfy", 4), "back to the one that is held");
    assert!(set(&mut a, Intent::Hold(None)).is_empty());
    assert_eq!(a.theme().1.name, "Snow Storm");

    let text = serde_json::to_string(&a.settings).unwrap();
    let mut b = app();
    b.restore_settings(serde_json::from_str(&text).unwrap());
    assert_eq!(b.theme().1.name, "Snow Storm");
}

#[test]
fn the_editor_changes_a_copy() {
    let mut a = app();
    set(&mut a, Intent::Choose { theme: "dribbblish".into(), scheme: "Dark".into() });
    set(&mut a, Intent::Edit);
    let mut draft = a.look.draft.clone().unwrap();
    assert_eq!((draft.name.as_str(), draft.schemes.len()), ("My Dribbblish", 1));
    assert!(draft.credit.contains("khanhas"));
    draft.style.panel_radius = 900.;
    draft.style.gap = f32::NAN;
    draft.schemes[0].colors.accent = Hex::new(0x3366ff);
    assert_eq!(set(&mut a, Intent::Draft(draft)), [Effect::SaveSettings]);
    assert!(a.settings.appearance.own.is_empty(), "the list has it only after Save");
    assert_eq!(a.theme().0.style.panel_radius, 32.);
    assert_eq!(a.panels.gap(), 8);
    assert_eq!(set(&mut a, Intent::Save), [Effect::SaveSettings]);
    assert_eq!((a.settings.appearance.theme.as_str(), a.theme().1.colors.accent), ("own-1", Hex::new(0x3366ff)));
    // Editing it again changes this one instead of adding another.
    set(&mut a, Intent::Edit);
    set(&mut a, Intent::Save);
    assert_eq!(a.settings.appearance.own.len(), 1);
    assert_eq!(set(&mut a, Intent::Delete("own-1".into())), [Effect::SaveSettings]);
    assert_eq!(a.theme().0.id, ORIGINAL);
}

/// Somebody made a theme, saw it in the whole window, closed the program without Save, and it was gone.
#[test]
fn a_theme_that_is_being_made_is_still_there_at_the_next_start() {
    let again = |a: &App| {
        let mut b = app();
        b.restore_settings(serde_json::from_str(&serde_json::to_string(&a.settings).unwrap()).unwrap());
        b
    };
    let mut a = app();
    set(&mut a, Intent::Choose { theme: "dribbblish".into(), scheme: "Dark".into() });
    set(&mut a, Intent::Edit);
    let mut draft = a.look.draft.clone().unwrap();
    draft.name = "Tea time".into();
    draft.style.gap = 20.;
    draft.schemes[0].colors.accent = Hex::new(0x3366ff);
    set(&mut a, Intent::Draft(draft));
    set(&mut a, Intent::Picture("C:/a.gif".into()));

    let mut b = again(&a);
    assert_eq!(b.look.draft, a.look.draft);
    assert_eq!((b.theme().0.name.as_str(), b.theme().1.colors.accent), ("Tea time", Hex::new(0x3366ff)));
    assert_eq!((b.theme().0.style.picture.as_str(), b.panels.gap()), ("C:/a.gif", 20));
    // Save and Cancel do there what they would have done before.
    let mut c = again(&b);
    assert_eq!(set(&mut c, Intent::Discard), [Effect::SaveSettings]);
    assert_eq!((c.theme().0.id.as_str(), c.look.draft.is_none()), ("dribbblish", true));
    assert_eq!(again(&c).theme().0.id, "dribbblish");
    assert_eq!(set(&mut b, Intent::Save), [Effect::SaveSettings]);
    let b = again(&b);
    assert_eq!((b.theme().0.name.as_str(), b.settings.appearance.own.len()), ("Tea time", 1));
    assert!(b.look.draft.is_none() && b.settings.appearance.draft.is_none());
}

#[test]
fn leaving_the_editor_asks_only_when_something_would_be_lost() {
    use crate::{Dialog, Route};
    let editor = |change: bool| {
        let mut a = app();
        a.act(Action::Go(Route::Themes.into()), 0.);
        set(&mut a, Intent::Edit);
        // The name in the language of the user is no change of theirs.
        set(&mut a, Intent::Called("Original kopyas".into()));
        if change {
            let mut draft = a.look.draft.clone().unwrap();
            draft.style.gap = 20.;
            set(&mut a, Intent::Draft(draft));
        }
        a
    };
    let browse = || Action::Go(Route::Browse.into());
    let asks = |a: &App| a.dialog == Some(Dialog::UnsavedTheme);

    let mut a = editor(false);
    assert!(a.settings.appearance.draft.is_none(), "nothing to keep for the next start");
    a.act(browse(), 1.);
    assert!(!asks(&a) && a.look.draft.is_none() && a.page().route == Route::Browse);

    // What was changed and changed back is no change.
    let mut a = editor(true);
    let mut draft = a.look.draft.clone().unwrap();
    draft.style.gap = original().style.gap;
    set(&mut a, Intent::Draft(draft));
    a.act(browse(), 1.);
    assert!(!asks(&a) && a.page().route == Route::Browse);

    // Every way out asks: a page, something to open, back. A way to nowhere does not.
    for way in [browse(), Action::Open(gravify_model::Uri::album("x")), Action::Travel(-1)] {
        let mut a = editor(true);
        a.act(Action::Travel(1), 1.);
        a.act(Action::Go(Route::Themes.into()), 1.);
        assert!(!asks(&a));
        a.act(way.clone(), 1.);
        assert!(asks(&a) && a.look.draft.is_some() && a.page().route == Route::Themes, "{way:?}");

        // Stay, and go on with it.
        a.act(Action::ShowDialog(None), 2.);
        assert!(a.look.draft.is_some() && a.page().route == Route::Themes);
        a.act(Action::LeaveTheme { save: true }, 2.);
        assert!(a.look.draft.is_some(), "nobody asked");

        let mut b = editor(true);
        b.act(way.clone(), 3.);
        let out = b.act(Action::LeaveTheme { save: true }, 3.);
        assert!(out.contains(&Effect::SaveSettings));
        assert_eq!((b.settings.appearance.own.len(), b.theme().0.style.gap), (1, 20.));
        assert!(b.dialog.is_none() && b.look.draft.is_none() && b.page().route != Route::Themes, "{way:?}");

        a.act(way.clone(), 3.);
        let out = a.act(Action::LeaveTheme { save: false }, 3.);
        assert!(out.contains(&Effect::SaveSettings));
        assert!(a.settings.appearance.own.is_empty() && a.settings.appearance.draft.is_none());
        assert_eq!(a.theme().0.id, ORIGINAL);
        assert!(a.dialog.is_none() && a.look.draft.is_none() && a.page().route != Route::Themes, "{way:?}");
    }

    // The program ended in the editor: the next start goes on there and asks as well.
    let a = editor(true);
    let mut b = app();
    b.restore_settings(serde_json::from_str(&serde_json::to_string(&a.settings).unwrap()).unwrap());
    assert_eq!(b.page().route, Route::Themes);
    b.act(browse(), 1.);
    assert!(asks(&b));
}

#[test]
fn a_file_changed_by_hand_cannot_break_anything() {
    let mut a = app();
    let mut settings = crate::Settings::default();
    settings.appearance.theme = "gone".into();
    settings.appearance.own =
        vec![Theme { id: "own-1".into(), ..Theme::default() }, Theme { id: "nord".into(), ..built_in()[0].clone() }];
    settings.appearance.draft = Some(Box::new(Theme { id: "own-2".into(), ..Theme::default() }));
    a.restore_settings(settings);
    assert_eq!(a.theme().0.id, ORIGINAL);
    assert!(a.settings.appearance.own.is_empty() && a.look.draft.is_none());
}

#[test]
fn an_export_can_be_read_again_and_says_nothing_about_this_computer() {
    let mut theme = built_in()[4].clone();
    theme.style.backdrop = Backdrop::Picture;
    theme.style.picture = "C:/Users/somebody/beach.png".into();
    let text = theme.export();
    assert!(!text.contains("somebody") && !text.contains("picture\":"));
    let back = import("haze.json", &text).unwrap().theme;
    assert_eq!((back.schemes, back.style.backdrop), (theme.schemes, Backdrop::Plain));
}

#[test]
fn nothing_that_was_chosen_for_an_own_picture_leaves_or_comes_in() {
    let mut theme = built_in()[4].clone();
    let before = theme.export();
    assert!(!before.contains("picture_"), "as in every version before");
    let style = &mut theme.style;
    (style.picture, style.picture_at) = ("C:/Users/somebody/beach.gif".into(), [0.2, 1.]);
    (style.picture_size, style.picture_moves) = (PictureSize::Whole, PictureMoves::Slow);
    // The theme has a gradient again, and keeps it.
    assert_eq!(theme.export(), before);
    let text = serde_json::to_string(&theme).unwrap();
    assert!(text.contains("picture_at"));
    assert_eq!(import("haze.json", &text).unwrap().theme.style, built_in()[4].style);
}

#[test]
fn themes_of_older_and_newer_versions_are_read() {
    let mut theme = built_in()[4].clone();
    (theme.style.backdrop, theme.style.picture) = (Backdrop::Picture, "C:/a.png".into());
    let old = serde_json::to_string(&theme).unwrap();
    assert!(!old.contains("picture_"), "as 0.9.1 wrote it");
    let style = Theme::parse(&old).unwrap().style;
    assert_eq!((style.picture.as_str(), style.backdrop), ("C:/a.png", Backdrop::Picture));
    assert_eq!((style.picture_size, style.picture_at), (PictureSize::Fill, [0.5; 2]));
    assert_eq!(style.picture_moves, PictureMoves::Normal);
    // What this version does not know yet is left out. 0.9.1 reads the settings of an own picture the same way.
    let new = old.replace("\"blur\"", "\"picture_turns\":\"left\",\"picture_at\":[-3,1e9],\"blur\"");
    assert_eq!(Theme::parse(&new).unwrap().style, Style { picture_at: [0., 1.], ..style });
}

#[test]
fn an_installed_font_goes_along_by_its_name_only() {
    let mut theme = built_in()[4].clone();
    assert!(!theme.export().contains("font_family"), "as in every version before");
    theme.style.font_family = "Nobody Has This Serif".into();
    let back = import("serif.json", &theme.export()).unwrap().theme;
    assert_eq!((back.style.font_family.as_str(), back.style.font), ("Nobody Has This Serif", theme.style.font));
    theme.style.font_family = "x".repeat(5000);
    assert_eq!(import("long.json", &theme.export()).unwrap().theme.style.font_family.len(), 64);
}

#[test]
fn a_theme_of_somebody_else_names_no_picture() {
    let mut theme = built_in()[4].clone();
    (theme.style.backdrop, theme.style.picture) = (Backdrop::Picture, "\\\\server\\share\\x.png".into());
    let text = serde_json::to_string(&theme).unwrap();
    assert!(text.contains("server"));
    let style = import("haze.json", &text).unwrap().theme.style;
    assert_eq!((style.picture.as_str(), style.backdrop), ("", Backdrop::Plain));
}

#[test]
fn another_own_theme_never_costs_an_older_one() {
    let mut a = app();
    let import = || Intent::Import { file: "Look/color.ini".into(), text: SPICETIFY.into() };
    for _ in 0..MOST {
        set(&mut a, import());
    }
    let own = a.settings.appearance.own.clone();
    assert_eq!(own.len(), MOST);
    assert!(set(&mut a, import()).is_empty());
    assert_eq!((&a.settings.appearance.own, &a.look.notice), (&own, &Some(Notice::Full)));
    // Before the work on a copy begins, not when it is to be kept.
    set(&mut a, Intent::Choose { theme: "nord".into(), scheme: String::new() });
    set(&mut a, Intent::Edit);
    assert!(a.look.draft.is_none() && a.look.notice == Some(Notice::Full));
    set(&mut a, Intent::Choose { theme: "own-1".into(), scheme: String::new() });
    set(&mut a, Intent::Edit);
    assert!(a.look.draft.is_some());
}

const SPICETIFY: &str = "\u{feff}; made for a test
[Base]
main = 101010
sidebar = 202020 ; with a comment
text = #ffffff
subtext = 200,200,200
button = 1db954
border-inactive = 333

[Leer]
text = ffffff

# another comment
[Tag]
main=ffffff
text=000000
button-active=ff0000
highlight=000000
";

#[test]
fn color_files_of_spicetify_bring_all_their_schemes() {
    let found = import("Themes/Some Look/color.ini", SPICETIFY).unwrap();
    assert!(found.spicetify);
    assert_eq!(found.skipped, ["Leer"]);
    let theme = found.theme;
    assert_eq!(theme.name, "Some Look");
    assert_eq!(theme.schemes.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Base", "Tag"]);
    let base = &theme.schemes[0].colors;
    assert_eq!(
        (base.window, base.subdued, base.line),
        (Hex::new(0x202020), Hex::new(0xc8c8c8), Some(Hex::new(0x333333)))
    );
    for scheme in &theme.schemes {
        check(&scheme.name, &scheme.colors.resolve(None));
    }
}

#[test]
fn other_files_are_refused_with_a_reason() {
    assert!(import("user.css", "a { color: red }").unwrap_err().contains("color.ini"));
    assert!(import("notes.txt", "nothing here").is_err());
    assert!(import("x.json", "{\"version\": 99, \"schemes\": []}").unwrap_err().contains("newer"));
    assert!(import("x.json", "{}").is_err());
    assert!(import("x.ini", &"x".repeat(300 << 10)).unwrap_err().contains("large"));

    let mut a = app();
    set(&mut a, Intent::Import { file: "user.css".into(), text: String::new() });
    assert!(matches!(a.look.notice, Some(Notice::Failed(_))));
    assert_eq!(a.theme().0.id, ORIGINAL);
    set(&mut a, Intent::Import { file: "Look/color.ini".into(), text: SPICETIFY.into() });
    assert_eq!((a.theme().0.id.as_str(), a.theme().0.name.as_str()), ("own-1", "Look"));
}
