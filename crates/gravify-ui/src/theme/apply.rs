//! Brings the chosen theme on screen: at once, or over a moment when things may move.

use super::backdrop::{Backdrop, Limits, Over, Span};
use super::circle::Circle;
use super::slot::{put, Looks};
use super::Look;
use crate::extensions::Palette;
use crate::motion::{Curve, THEME_MS};
use crate::pictures::Pictures;
use gravify_model::RgbColor;
use gravify_state::theme::{Backdrop as Kind, Colors, Font, PlayerBar, Resolved, Sidebar, Style, ORIGINAL};
use gravify_state::App;
use rust_glass::{Context, Id, Rect};

/// What the looks were made from.
#[derive(Clone, PartialEq)]
struct Made {
    /// The theme and its scheme.
    name: [String; 2],
    colors: Colors,
    style: Style,
    accent: Option<RgbColor>,
    original: bool,
    /// Of the picture behind the panels, when it is one of the user.
    span: Option<Span>,
}

/// Which window is drawn.
#[derive(Clone, Copy, Default)]
pub(crate) struct Window {
    pub mini: bool,
    /// Windows asks for high contrast, which goes before any theme.
    pub plain: bool,
    /// Full screen lies over all of it.
    pub covered: bool,
}

pub(crate) struct Engine {
    made: Option<Made>,
    from: Looks,
    to: Looks,
    began: f64,
    /// Another theme was chosen, and the main window has not begun to show it.
    other: bool,
    circle: Option<Circle>,
    /// The present theme came in a circle, so the main window does not go over into it again when that is through.
    opened: bool,
    limits: Option<Limits>,
    /// How much of the window's color lies over a picture of the user, before and after the change.
    veil: Option<[f32; 2]>,
    /// A picture of the user is behind panels that let less of it through than the theme asks for.
    dimmed: bool,
    pub backdrop: Backdrop,
}

impl Default for Engine {
    fn default() -> Self {
        Self {
            made: None,
            from: [Look::ORIGINAL; 6],
            to: [Look::ORIGINAL; 6],
            began: 0.,
            other: false,
            circle: None,
            opened: false,
            limits: None,
            veil: None,
            dimmed: false,
            backdrop: Backdrop::default(),
        }
    }
}

impl Engine {
    pub fn begin(&mut self, ctx: &mut Context, app: &App, palette: &Palette, window: Window, pictures: &mut Pictures) {
        let Window { mini, plain, covered } = window;
        let (theme, scheme) = app.theme();
        let changed = palette.over(&scheme.colors);
        let original = plain || theme.id == ORIGINAL && changed.is_none();
        let colors = changed.as_ref().unwrap_or(&scheme.colors);
        let accent = app.cover_accent().filter(|_| !plain);
        let span = self.backdrop.span.filter(|_| theme.style.backdrop == Kind::Picture);
        let same = self.made.as_ref().is_some_and(|m| {
            m.original == original
                && m.accent == accent
                && m.span == span
                && m.colors == *colors
                && m.style == theme.style
        });
        if !same {
            let name = [theme.id.clone(), scheme.name.clone()];
            let made = Made { name, colors: colors.clone(), style: theme.style.clone(), accent, original, span };
            let all = made.colors.resolve(made.accent);
            let over = span.map(|span| Over::new(&made.style, all, span));
            let looks = made.looks(&all, over.as_ref());
            self.dimmed = over.as_ref().is_some_and(|over| over.dimmed);
            self.limits = (!original).then(|| Limits::new(&made.style, &all, made.colors.light));
            let still = self.made.is_none() || ctx.theme.reduce_motion || !made.style.animated;
            self.from = match (still, self.opened) {
                (true, _) => looks,
                (_, true) => self.to,
                _ => self.at(ctx.time),
            };
            let before = self.veil_at(ctx.time).filter(|_| !still);
            self.veil = over.map(|over| [before.unwrap_or(over.veil), over.veil]);
            self.to = looks;
            // A theme that is being edited, or a song that brings its own color, changes too often for that.
            self.other =
                !still && !plain && app.look.draft.is_none() && self.made.as_ref().is_some_and(|m| m.name != made.name);
            self.opened = false;
            self.began = ctx.time;
            self.made = Some(made);
        }
        // The miniplayer goes over into another theme as a whole.
        if !mini {
            if std::mem::take(&mut self.other) {
                self.circle = Circle::new(ctx, self.circle.take());
            }
            self.opened |= self.circle.is_some();
            self.circle = self.circle.take().filter(|c| c.goes_on(ctx));
        }
        // The letters of a page in another ink take as long as a whole frame. So they are made as the circle comes to them.
        ctx.text.seen = self.circle.as_ref().filter(|_| !mini).map(|c| c.place(ctx));
        let (named, family) =
            if plain { (Font::Spotify, "") } else { (theme.style.font, theme.style.font_family.as_str()) };
        font(ctx, named, family);
        if ctx.time < self.began + f64::from(THEME_MS) / 1000.
            && (self.from != self.to || self.veil.is_some_and(|[from, to]| from != to))
        {
            ctx.request_repaint();
        }
        self.backdrop.watched = !mini && !covered && ctx.input.focused;
        match &self.limits {
            Some(limits) => self.backdrop.begin(ctx, pictures, app, &theme.style, limits, self.veil_at(ctx.time)),
            None => self.backdrop.clear(),
        }
        if self.circle.is_none() && !self.other {
            self.backdrop.let_go(ctx);
        }
        // The other theme is there at once, inside of the circle.
        let mut now = if mini || !self.opened { self.at(ctx.time) } else { self.to };
        ctx.theme.dark = now[0].shape.dark;
        if theme.style.backdrop == Kind::Playing && !self.backdrop.is_on() {
            // Without a song everything is drawn as on solid panels, to the last pixel.
            now.iter_mut().for_each(|look| {
                look.shape.clear = 0.;
                *look = look.settled();
            });
        }
        put(&now);
    }

    /// Whether a dark picture of the user would be seen better behind a light theme, `false`, or a light one behind a dark
    /// theme, `true`. Nothing where it is seen as well as it can be.
    pub fn light_behind_dark(&self) -> Option<bool> {
        let (theme, picture) = (self.to[0].shape.dark, self.backdrop.is_dark()?);
        (self.dimmed && theme != picture).then_some(theme)
    }

    pub fn is_opening(&self) -> bool {
        self.circle.is_some()
    }

    /// After the last thing of a frame of the main window. Gives back where the circle is.
    pub fn finish(&self, ctx: &mut Context) -> Option<Rect> {
        self.circle.as_ref().map(|c| c.draw(ctx))
    }

    /// The window went to the tray, and the graphics card has been emptied.
    pub fn forget(&mut self) {
        self.circle = None;
        self.backdrop.forget();
    }

    /// How far the change is, from 0 to 1.
    fn part(&self, now: f64) -> f32 {
        let part = ((now - self.began) * 1000. / f64::from(THEME_MS)) as f32;
        if part >= 1. {
            1.
        } else {
            Curve::EASE_OUT.at(part)
        }
    }

    fn veil_at(&self, now: f64) -> Option<f32> {
        self.veil.map(|[from, to]| from + (to - from) * self.part(now))
    }

    fn at(&self, now: f64) -> Looks {
        let part = self.part(now);
        if part >= 1. || self.from == self.to {
            return self.to;
        }
        std::array::from_fn(|i| self.from[i].lerp(&self.to[i], part))
    }
}

impl Made {
    /// In the order of [`super::Region`].
    fn looks(&self, all: &Resolved, over: Option<&Over>) -> Looks {
        let all = over.map_or(all, |over| &over.all);
        let measured = Look::ORIGINAL;
        if self.original {
            let page = self.accent.map_or(measured, |_| measured.accented(&all.page));
            return [page, page, page, page, page, measured];
        }
        let of = |ground| Look::of(ground, all.window.base, &self.style);
        let mut page = of(&all.page);
        // Over pictures only the shapes and the accent are those of the theme.
        let mut media = measured.accented(&all.page);
        media.radii = page.radii;
        media.shape = super::Shape { dark: true, original: false, ..page.shape };
        // Without a panel of its own the library stands on the window, and so does a player without one.
        let open = self.style.sidebar == Sidebar::Open;
        let mut side = of(if open { &all.window } else { &all.side });
        let mut player = of(if self.style.player == PlayerBar::Full { &all.window } else { &all.player });
        if let Some(through) = self.style.player_clear.filter(|_| player.shape.clear > 0.) {
            player.shape.clear = through;
        }
        if let Some(Over { clear, .. }) = over {
            for (look, clear) in [&mut page, &mut side, &mut player].into_iter().zip(clear) {
                look.shape.clear = *clear;
            }
        }
        [page.settled(), side.settled(), of(&all.window), player.settled(), media.settled(), measured]
    }
}

impl Look {
    fn accented(mut self, g: &gravify_state::theme::Ground) -> Self {
        // The accent of a light page would be too dark over pictures.
        let over = RgbColor::from_u32(0x282828);
        let [h, s, v] = super::hsv(g.accent);
        // Mixed with white it would get dull, so it gets brighter first.
        let brighter = (0..=20).map(|n| super::from_hsv([h, s, v + (1. - v) * n as f32 / 20.]));
        let on = brighter.filter(|_| !g.dark).find(|on| gravify_state::theme::contrast(*on, over) >= 4.5);
        let on = on.unwrap_or_else(|| gravify_state::theme::readable(g.accent, &[over], 4.5));
        let c = super::c;
        let ink = if gravify_state::theme::contrast(on, RgbColor::from_u32(0)) >= 4.5 { 0x000000 } else { 0xffffff };
        let ink = super::rgb(ink);
        self.accent = super::Colors {
            base: c(on),
            highlight: c(gravify_state::theme::mix(on, RgbColor::from_u32(0xffffff), 0.12)),
            press: c(gravify_state::theme::mix(on, RgbColor::from_u32(0), 0.15)),
            text: ink,
            subdued: ink,
            icon_subdued: ink,
            line: c(gravify_state::theme::mix(on, RgbColor::from_u32(0), 0.15)),
        };
        (self.singles.GREEN, self.singles.EQ_LINE, self.singles.ACTIVE) = (c(on), c(on), c(on));
        self
    }
}

/// The families of the platform or of Spotify, as they were before a theme asked for others.
#[derive(Clone)]
struct Usual([String; 5], Option<rust_glass::text::GlyphCoverage>);

/// Whether the family that a theme asks for can be used here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Found {
    #[default]
    Yes,
    Missing,
    /// It is one of signs.
    NoLetters,
}

/// The font that is on screen: what the theme asked for, and what became of it.
#[derive(Clone, Default)]
struct Asked(Font, String, Found);

/// `Yes` for a family that was not asked for yet.
pub(crate) fn font_found(ctx: &mut Context, family: &str) -> Found {
    ctx.try_get::<Asked>(Id::new("theme font")).filter(|a| a.1 == family).map_or(Found::Yes, |a| a.2)
}

fn font(ctx: &mut Context, font: Font, family: &str) {
    let id = Id::new("theme font");
    let before = ctx.try_get::<Asked>(id).unwrap_or_default();
    if before.0 == font && before.1 == family {
        return;
    }
    let found = if family.is_empty() {
        Found::Yes
    } else if !ctx.text.has_family(family) {
        Found::Missing
    } else if !ctx.text.family_has(family, "AEIRST") || ctx.text.draws_signs(family) {
        Found::NoLetters
    } else {
        Found::Yes
    };
    ctx.set(id, Asked(font, family.into(), found));
    let usual = ctx.try_get::<Usual>(id).unwrap_or_else(|| {
        let t = &ctx.text;
        Usual([&t.sans, &t.title, &t.sans_cyrillic, &t.title_cyrillic, &t.mono].map(|s| s.clone()), t.glyph_coverage)
    });
    ctx.set(id, usual.clone());
    if !family.is_empty() && found == Found::Yes {
        ctx.text.set_chosen_family(family, &usual.0[0], &usual.0[2]);
        ctx.text.glyph_coverage = None;
        return;
    }
    let names: &[&str] = match font {
        Font::Spotify => &[],
        Font::System => &[
            "SF Pro Text",
            ".SF NS",
            "Segoe UI Variable",
            "Segoe UI",
            "Cantarell",
            "Adwaita Sans",
            "Ubuntu",
            "Noto Sans",
            "DejaVu Sans",
        ],
        Font::Mono => &["SF Mono", "Cascadia Mono", "Consolas", "JetBrains Mono", "Menlo", "DejaVu Sans Mono"],
        Font::Serif => &["New York", "Georgia", "Sitka Text", "Noto Serif", "DejaVu Serif", "Times New Roman"],
    };
    match names.iter().find(|name| ctx.text.has_family(name)) {
        Some(name) => {
            ctx.text.set_family(name, false);
            // It was measured for the font of Spotify.
            ctx.text.glyph_coverage = None;
        }
        None => {
            let Usual([sans, title, sans_cyrillic, title_cyrillic, _], coverage) = &usual;
            ctx.text.set_families(sans, title, sans_cyrillic, title_cyrillic);
            ctx.text.glyph_coverage = *coverage;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{enter, radius, Region, DARK, FRAME, GREEN};
    use super::*;
    use gravify_state::theme::Intent;
    use gravify_state::{Action, Setting};
    use rust_glass::vec2;

    fn within<R>(region: Region, f: impl Fn() -> R) -> R {
        let _in = enter(region);
        f()
    }

    fn frame(engine: &mut Engine, app: &App, at: f64) -> bool {
        let mut ctx = Context::new();
        ctx.begin_frame(vec2(800., 600.), 1., at, &[]);
        engine.begin(&mut ctx, app, &Palette::default(), Window::default(), &mut Pictures::default());
        ctx.theme.dark
    }

    fn choose(app: &mut App, theme: &str, scheme: &str) {
        let choice = Intent::Choose { theme: theme.into(), scheme: scheme.into() };
        app.act(Action::Set(Setting::Theme(choice)), 0.);
    }

    #[test]
    fn the_original_is_drawn_with_the_measured_values() {
        let mut engine = Engine::default();
        frame(&mut engine, &App::new(1440, &Default::default()), 0.);
        assert_eq!(engine.to, [Look::ORIGINAL; 6]);
        assert_eq!((DARK.base, *GREEN, *radius::PANEL), (super::super::rgb(0x121212), super::super::rgb(0x1ed760), 8.));
    }

    #[test]
    fn a_theme_comes_over_a_moment_and_covers_every_region() {
        let mut app = App::new(1440, &Default::default());
        let mut engine = Engine::default();
        assert!(frame(&mut engine, &app, 0.));
        choose(&mut app, "dribbblish", "White");
        frame(&mut engine, &app, 1.);
        let start = DARK.base;
        frame(&mut engine, &app, 1. + f64::from(THEME_MS) / 2000.);
        let middle = DARK.base;
        assert!(!frame(&mut engine, &app, 2.), "a light theme makes the fields of the toolkit light too");
        let end = DARK.base;
        assert!(start.r < middle.r && middle.r < end.r);
        assert_eq!(end, super::super::rgb(0xfff9f4));
        // The library has the color of the window, and pictures keep white text.
        assert_eq!(within(Region::Side, || DARK.base), super::super::rgb(0xffa789));
        assert_eq!(within(Region::Window, || *FRAME), super::super::rgb(0xffa789));
        assert_eq!(within(Region::Media, || DARK.text), super::super::rgb(0xffffff));
        assert_eq!(within(Region::Original, || DARK.base), super::super::rgb(0x121212));
        assert_eq!(DARK.base, end);
    }

    #[test]
    fn a_theme_without_motion_is_there_at_once() {
        let mut app = App::new(1440, &Default::default());
        let mut engine = Engine::default();
        frame(&mut engine, &app, 0.);
        choose(&mut app, "text", "Rigel");
        frame(&mut engine, &app, 1.);
        assert_eq!((DARK.base, *radius::PANEL), (super::super::rgb(0x002635), 0.));
    }

    #[test]
    fn the_accent_of_a_light_page_stays_strong_over_pictures() {
        let mut app = App::new(1440, &Default::default());
        let mut engine = Engine::default();
        let (mut seen, mut strong) = (0, 0);
        for theme in gravify_state::theme::built_in() {
            for scheme in theme.schemes.iter().filter(|s| !s.colors.resolve(None).page.dark) {
                choose(&mut app, &theme.id, &scheme.name);
                frame(&mut engine, &app, seen as f64 * 20.);
                frame(&mut engine, &app, seen as f64 * 20. + 10.);
                let on = within(Region::Media, || *GREEN);
                let [r, g, b] = [on.r, on.g, on.b].map(|v| (v * 255.).round() as u8);
                let on = RgbColor { r, g, b };
                let over = gravify_state::theme::contrast(on, RgbColor::from_u32(0x282828));
                let [hue, was, _] = super::super::hsv(scheme.colors.accent.0);
                let (is, most) = (super::super::hsv(on)[1], super::super::from_hsv([hue, was, 1.]));
                assert!(over >= 4.4, "{} {}: {over:.2} to 1", theme.id, scheme.name);
                // Some are too dark at their brightest and need white.
                let enough = gravify_state::theme::contrast(most, RgbColor::from_u32(0x282828)) >= 4.5;
                assert!(!enough || is >= was - 0.02, "{} {}: {was:.2} became {is:.2}", theme.id, scheme.name);
                (seen, strong) = (seen + 1, strong + usize::from(enough));
            }
        }
        assert!(strong > 0);
    }

    /// Signs need 3 to 1 against what is behind them.
    #[test]
    fn grave_can_be_seen_in_every_scheme() {
        use super::super::{Color, ACCENT, LIGHT, TINTED};
        let light = |c: Color| {
            let one = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * one(c.r) + 0.7152 * one(c.g) + 0.0722 * one(c.b)
        };
        let over = |c: Color, below: Color| below.lerp(c.alpha(1.), c.a);
        let ratio = |sign: Color, ground: Color| {
            let (a, b) = (light(over(sign, ground)), light(ground));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let mut app = App::new(1440, &Default::default());
        let mut engine = Engine::default();
        frame(&mut engine, &app, 0.);
        let mut at = 0.;
        for theme in gravify_state::theme::built_in() {
            for scheme in &theme.schemes {
                choose(&mut app, &theme.id, &scheme.name);
                for _ in 0..2 {
                    at += 10.;
                    frame(&mut engine, &app, at);
                }
                let page = DARK.base;
                let [row, library] = within(Region::Side, || [over(TINTED.base, DARK.base), DARK.base]);
                let (line, nods) = within(Region::Side, || (DARK.subdued, *GREEN));
                for (what, sign, ground) in [
                    ("the eyes on a play button", ACCENT.text, ACCENT.base),
                    ("the eyes in the player", LIGHT.text, LIGHT.base),
                    ("a face on a page", *GREEN, page),
                    ("the face without a connection", DARK.icon_subdued, page),
                    ("the eyes while something loads", DARK.text, page),
                    ("beside a shortcut", *GREEN, over(TINTED.base, page)),
                    ("beside a list in the library", nods, library),
                    ("beside the open list", nods, row),
                    ("the line at the open list", line, row),
                    ("the menu", ACCENT.text, *GREEN),
                ] {
                    let ratio = ratio(sign, ground);
                    assert!(ratio >= 3., "{} {}: {what} has {ratio:.2} to 1", theme.id, scheme.name);
                }
            }
        }
    }

    /// A film begins before all of its colors are known.
    #[test]
    fn other_colors_in_a_film_change_panels_veil_and_text_over_a_moment() {
        let mut app = App::new(1440, &Default::default());
        app.act(Action::Set(Setting::Theme(Intent::Edit)), 0.);
        app.act(Action::Set(Setting::Theme(Intent::Picture("film.gif".into()))), 0.);
        let mut draft = app.look.draft.clone().unwrap();
        draft.style.clear = 0.9;
        app.act(Action::Set(Setting::Theme(Intent::Draft(draft))), 0.);
        let mut engine = Engine::default();
        frame(&mut engine, &app, 0.);
        // Nobody reads the file here, so there is a gradient first.
        engine.backdrop.finish();
        frame(&mut engine, &app, 0.5);
        engine.backdrop.span = Some([RgbColor::from_u32(0x101010), RgbColor::from_u32(0x202020)]);
        frame(&mut engine, &app, 1.);
        frame(&mut engine, &app, 2.);
        let mut last = (engine.veil_at(2.).unwrap(), engine.at(2.)[0].shape.clear);
        let begun = last;
        engine.backdrop.span = Some([RgbColor::from_u32(0), RgbColor::from_u32(0xffffff)]);
        for n in 0..=30 {
            let at = 3. + f64::from(n) / 60.;
            frame(&mut engine, &app, at);
            let seen = (engine.veil_at(at).unwrap(), engine.at(at)[0].shape.clear);
            assert!(seen.0 >= last.0 && seen.0 - last.0 < 0.2, "the veil goes from {} to {}", last.0, seen.0);
            assert!(seen.1 <= last.1 && last.1 - seen.1 < 0.2, "the panels go from {} to {}", last.1, seen.1);
            last = seen;
        }
        assert!(last.0 - begun.0 > 0.4 && begun.1 - last.1 > 0.4, "{begun:?} {last:?}");
    }
}
