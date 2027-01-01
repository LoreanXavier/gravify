//! Colors, sizes and text styles. The numbers come from `docs/spec/tokens.md`, and nothing else in this crate writes a
//! color or a font size by hand.

mod apply;
pub(crate) use apply::{font_found, Found};
pub(crate) mod backdrop;
mod circle;
mod film;
mod slot;

pub(crate) use apply::{Engine, Window};
use gravify_model::RgbColor;
use gravify_state::theme::{contrast, is_dark, mix, readable, Ground};
use rust_glass::prelude::*;
use slot::look;
pub use slot::{enter, Region, Slot};

const fn rgb(hex: u32) -> Color {
    rgba(hex << 8 | 0xff)
}

const fn rgba(hex: u32) -> Color {
    Color {
        r: (hex >> 24 & 0xff) as f32 / 255.0,
        g: (hex >> 16 & 0xff) as f32 / 255.0,
        b: (hex >> 8 & 0xff) as f32 / 255.0,
        a: (hex & 0xff) as f32 / 255.0,
    }
}

/// The surface something stands on, and the colors that go with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub base: Color,
    pub highlight: Color,
    pub press: Color,
    pub text: Color,
    pub subdued: Color,
    pub icon_subdued: Color,
    pub line: Color,
}

const DARK_ORIGINAL: Colors = Colors {
    base: rgb(0x121212),
    highlight: rgb(0x1f1f1f),
    press: rgb(0x000000),
    text: rgb(0xffffff),
    subdued: rgb(0xb3b3b3),
    icon_subdued: rgb(0x7c7c7c),
    line: rgb(0x292929),
};

/// Everything a theme decides, for one [`Region`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    dark: Colors,
    elevated: Colors,
    raised: Colors,
    tinted: Colors,
    accent: Colors,
    outline: Colors,
    light: Colors,
    singles: Singles,
    switch: [Color; 2],
    caption: [Color; 4],
    radii: [f32; 5],
    shape: Shape,
}

/// What changes at once with a theme, unlike the colors and the corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    /// The ground is dark, so ink on it is light.
    pub dark: bool,
    pub original: bool,
    /// Rows of lists are this much higher.
    pub density: f32,
    /// How much of a cover's color a page takes.
    pub tint: f32,
    /// How much of the backdrop is seen through a panel.
    pub clear: f32,
    pub panels: gravify_state::theme::Panels,

    // Line and light.
    /// The line of the song is as thick as the song was loud.
    pub trail: bool,
    /// Handles have the shape of an eye of Grave.
    pub eye: bool,
    /// The ground of a shortcut, and of the open row of the library, has the color of its cover.
    pub shortcut_cover: bool,
    pub open_cover: bool,

    pub grave: Grave,
}

/// Where Grave takes the place of what the official client has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grave {
    pub plays: bool,
    pub nods: bool,
    pub line: bool,
    pub logo: bool,
}

impl Grave {
    const NOWHERE: Self = Self { plays: false, nods: false, line: false, logo: false };

    fn of(style: &gravify_state::theme::Style) -> Self {
        use gravify_state::theme::{MenuButton, OpenMark, PlayShape, PlayingSign};
        Self {
            plays: style.play_shape == PlayShape::Grave,
            nods: style.playing_sign == PlayingSign::Grave,
            line: style.open_mark == OpenMark::Line,
            logo: style.menu_button == MenuButton::Logo,
        }
    }
}

impl Look {
    /// The official client, as measured. The theme "original" is drawn with it, not with values derived from roles.
    pub(crate) const ORIGINAL: Self = Self {
        dark: DARK_ORIGINAL,
        elevated: Colors { base: rgb(0x1f1f1f), highlight: rgb(0x2a2a2a), press: rgb(0x191919), ..DARK_ORIGINAL },
        raised: Colors { base: rgb(0x1f1f1f), highlight: rgb(0x2a2a2a), press: rgb(0x191919), ..DARK_ORIGINAL },
        tinted: Colors {
            base: rgba(0xffffff1a),
            highlight: rgba(0xffffff24),
            press: rgba(0xffffff36),
            ..DARK_ORIGINAL
        },
        accent: Colors {
            base: rgb(0x1ed760),
            highlight: rgb(0x3be477),
            press: rgb(0x1abc54),
            text: rgb(0x000000),
            subdued: rgb(0x000000),
            icon_subdued: rgb(0x000000),
            line: rgb(0x1abc54),
        },
        outline: Colors {
            base: Color::TRANSPARENT,
            highlight: Color::TRANSPARENT,
            press: Color::TRANSPARENT,
            ..DARK_ORIGINAL
        },
        light: Colors {
            base: rgb(0xffffff),
            highlight: rgb(0xf0f0f0),
            press: rgb(0xc7c7c7),
            text: rgb(0x000000),
            subdued: rgb(0x5a5a5a),
            icon_subdued: rgb(0x8a8a8a),
            line: rgb(0xdedede),
        },
        singles: Singles::ORIGINAL,
        switch: [rgb(0x535353), rgb(0xb3b3b3)],
        caption: [rgba(0x00000087), rgba(0xffffff3f), rgba(0xffffff33), rgba(0xffffff0c)],
        radii: [2., 4., 6., 8., 4.],
        shape: Shape {
            dark: true,
            original: true,
            density: 1.,
            tint: 1.,
            clear: 0.,
            panels: gravify_state::theme::Panels::Plain,
            grave: Grave::NOWHERE,
            trail: false,
            eye: false,
            shortcut_cover: false,
            open_cover: false,
        },
    };

    /// The same places with the colors of a theme.
    fn of(g: &Ground, window: RgbColor, style: &gravify_state::theme::Style) -> Self {
        let c = |c: RgbColor| rgb(c.to_u32());
        let end = if g.dark { RgbColor::new(0, 0, 0) } else { RgbColor::new(255, 255, 255) };
        let dark = Colors {
            base: c(g.base),
            highlight: c(g.raised),
            press: c(mix(g.base, end, 0.5)),
            text: c(g.text),
            subdued: c(g.subdued),
            icon_subdued: c(g.faint),
            line: c(g.line),
        };
        let ink = c(g.text);
        let on = c(g.on_accent);
        let quiet = readable(mix(g.base, g.text, 0.35), &[g.text], 4.5);
        let clear = Color::TRANSPARENT;
        let largest = |r: f32| r.min(10.);
        let (card, control) = (style.card_radius, style.control_radius);
        Self {
            dark,
            elevated: Colors { base: c(g.raised), highlight: c(g.hover), press: c(g.press), ..dark },
            raised: dark,
            tinted: Colors { base: ink.alpha(0.1), highlight: ink.alpha(0.14), press: ink.alpha(0.21), ..dark },
            accent: Colors {
                base: c(g.accent),
                highlight: c(g.accent_hover),
                press: c(g.accent_press),
                text: on,
                subdued: on,
                icon_subdued: on,
                line: c(g.accent_press),
            },
            outline: Colors { base: clear, highlight: clear, press: clear, ..dark },
            light: Colors {
                base: ink,
                highlight: c(mix(g.text, g.base, 0.06)),
                press: c(mix(g.text, g.base, 0.22)),
                text: c(g.base),
                subdued: c(quiet),
                icon_subdued: c(mix(g.base, g.text, 0.45)),
                line: c(mix(g.text, g.base, 0.13)),
            },
            singles: Singles::of(g, window),
            switch: [c(g.faint).lerp(c(g.base), 0.35), c(g.faint)],
            caption: [clear, ink.alpha(0.2), ink.alpha(0.14), ink.alpha(0.04)],
            radii: [largest(control * 0.5), control, card, style.panel_radius, style.cover_radius],
            shape: Shape {
                dark: g.dark,
                original: false,
                density: match style.density {
                    gravify_state::theme::Density::Compact => 0.86,
                    gravify_state::theme::Density::Normal => 1.,
                    gravify_state::theme::Density::Roomy => 1.14,
                },
                tint: style.tint,
                clear: if style.backdrop == gravify_state::theme::Backdrop::Plain { 0. } else { style.clear },
                panels: style.panels,
                grave: Grave::of(style),
                trail: style.progress == gravify_state::theme::Progress::Trail,
                eye: style.handle == gravify_state::theme::Handle::Eye,
                shortcut_cover: style.shortcuts == gravify_state::theme::Tone::Cover,
                open_cover: style.open_row == gravify_state::theme::Tone::Cover,
            },
        }
        .settled()
    }

    fn lerp(&self, to: &Self, t: f32) -> Self {
        let mix = |a: Colors, b: Colors| Colors {
            base: a.base.lerp(b.base, t),
            highlight: a.highlight.lerp(b.highlight, t),
            press: a.press.lerp(b.press, t),
            text: a.text.lerp(b.text, t),
            subdued: a.subdued.lerp(b.subdued, t),
            icon_subdued: a.icon_subdued.lerp(b.icon_subdued, t),
            line: a.line.lerp(b.line, t),
        };
        let number = |a: f32, b: f32| a + (b - a) * t;
        Self {
            dark: mix(self.dark, to.dark),
            elevated: mix(self.elevated, to.elevated),
            raised: self.raised,
            tinted: mix(self.tinted, to.tinted),
            accent: mix(self.accent, to.accent),
            outline: mix(self.outline, to.outline),
            light: mix(self.light, to.light),
            singles: self.singles.lerp(&to.singles, t),
            switch: std::array::from_fn(|i| self.switch[i].lerp(to.switch[i], t)),
            caption: std::array::from_fn(|i| self.caption[i].lerp(to.caption[i], t)),
            radii: std::array::from_fn(|i| number(self.radii[i], to.radii[i])),
            shape: Shape {
                tint: number(self.shape.tint, to.shape.tint),
                clear: number(self.shape.clear, to.shape.clear),
                ..to.shape
            },
        }
        .settled()
    }

    /// What lies on a panel that lets the background through is as clear as the panel. A grey made for a solid one would
    /// stand out on it like a patch. On a colorful ground it takes a little more than that to be seen.
    fn settled(mut self) -> Self {
        let (ground, ink) = (self.dark.base, self.dark.text);
        let through = self.shape.clear > 0.;
        // White on paper would need all of it, and then nothing comes through.
        const MOST: f32 = 0.45;
        let seen = (self.shape.clear * 3.).min(1.);
        let over = |color: Color, least: f32| {
            let more = color.luma() - ground.luma();
            let end = match (more > 0., ink.luma() > ground.luma()) {
                (up, lighter) if up == lighter => ink,
                (true, _) => Color::WHITE,
                (false, _) => Color::BLACK,
            };
            end.alpha((more / (end.luma() - ground.luma())).clamp(least * seen, MOST))
        };
        self.raised = self.elevated;
        if through {
            let Colors { base, highlight, press, .. } = self.elevated;
            self.raised = Colors {
                base: over(base, 0.08),
                highlight: over(highlight, 0.1),
                press: over(press, 0.05),
                ..self.elevated
            };
        }
        self
    }
}

pub static DARK: Slot<Colors> = Slot(|l| &l.dark);
pub static ELEVATED: Slot<Colors> = Slot(|l| &l.elevated);
/// Cards, fields and lit rows on a panel, [`ELEVATED`] is for what floats above the panels. See [`Look::settled`].
pub static RAISED: Slot<Colors> = Slot(|l| &l.raised);
pub static TINTED: Slot<Colors> = Slot(|l| &l.tinted);
pub static ACCENT: Slot<Colors> = Slot(|l| &l.accent);
/// Only a line around the control.
pub static OUTLINE: Slot<Colors> = Slot(|l| &l.outline);
/// The opposite of the ground: light on dark, dark on light.
pub static LIGHT: Slot<Colors> = Slot(|l| &l.light);
pub const NEGATIVE: Colors = Colors {
    base: rgb(0xe91429),
    highlight: rgb(0xd81326),
    press: rgb(0xa60e1d),
    text: rgb(0xffffff),
    subdued: rgb(0xffffff),
    icon_subdued: rgb(0xffffff),
    line: rgb(0xee3a4c),
};
pub const OVER_MEDIA: Colors = Colors {
    base: rgba(0x0000008a),
    highlight: rgba(0x00000094),
    press: rgba(0x000000ad),
    text: rgb(0xffffff),
    subdued: rgb(0xffffff),
    icon_subdued: rgb(0xffffff),
    line: rgba(0xffffff21),
};
/// A switch of the settings page: off, off under the pointer. On it is [`EQ_LINE`] and [`GREEN`].
pub(crate) static SWITCH: Slot<[Color; 2]> = Slot(|l| &l.switch);

/// Colors with one use. Each has the measured value and, for themes, how it follows from the ground it stands on.
macro_rules! singles {
    ($($(#[$doc:meta])* $vis:vis $name:ident = $own:expr, $role:expr;)+) => {
        #[allow(non_snake_case)]
        #[derive(Clone, Copy, Debug, PartialEq)]
        struct Singles { $($name: Color),+ }

        impl Singles {
            const ORIGINAL: Self = Self { $($name: $own),+ };

            fn of(g: &Ground, window: RgbColor) -> Self {
                let role = |f: fn(&Ground, RgbColor) -> Color| f(g, window);
                Self { $($name: role($role)),+ }
            }

            fn lerp(&self, to: &Self, t: f32) -> Self {
                Self { $($name: self.$name.lerp(to.$name, t)),+ }
            }
        }

        $($(#[$doc])* $vis static $name: Slot<Color> = Slot(|l| &l.singles.$name);)+
    };
}

const BLACK: RgbColor = RgbColor::new(0, 0, 0);

pub(crate) fn c(c: RgbColor) -> Color {
    rgb(c.to_u32())
}

/// This far from the ground towards its text.
fn step(g: &Ground, part: f32) -> Color {
    c(mix(g.base, g.text, part))
}

/// Shadows are weaker where the ground is light.
fn shadow(g: &Ground, strength: f32) -> Color {
    Color::BLACK.alpha(if g.dark { strength } else { strength * 0.45 })
}

singles! {
    pub HOME_FALLBACK = rgb(0x535353), |g, _| step(g, 0.28);
    pub SHORTCUT_HOVER = rgba(0xffffff33), |g, _| c(g.text).alpha(0.2);
    pub TILE_SHADOW = rgba(0x00000033), |g, _| shadow(g, 0.2);
    pub EDITOR = rgb(0x282828), |g, _| c(g.raised);
    pub TOAST_ACTION = rgb(0x107434), |g, _| c(readable(g.accent, &[g.text], 4.5));
    pub EMBED = rgb(0x181818), |g, _| c(g.raised);
    pub GROUP_BADGE = rgb(0x282828), |g, _| c(g.hover);
    pub(crate) CREATE_MENU = rgb(0x282828), |g, _| c(g.raised);
    /// The line, the circles and the entry under the pointer.
    pub(crate) CREATE_TINT = rgba(0xffffff1a), |g, _| c(g.text).alpha(0.1);
    /// Around the picture of a person in Your Updates.
    pub(crate) AVATAR_RING = rgb(0x282828), |g, _| c(g.raised);
    pub(crate) AVATAR_RING_HOVER = rgb(0x3e3e3e), |g, _| c(g.hover);
    pub ABOUT = rgb(0x282828), |g, _| c(g.raised);
    pub(crate) FACTS = rgb(0x282828), |g, _| c(g.raised);
    pub(crate) PIP_HEADER = rgb(0x202124), |g, _| c(g.raised);
    pub LOGIN_TOP = rgb(0x242424), |g, _| c(g.raised);
    /// The window behind the panels.
    pub FRAME = rgb(0x000000), |_, window| c(window);
    pub(crate) JAM_BACKGROUND = rgb(0x282828), |g, _| c(g.raised);
    pub EQ_LINE = rgb(0x1db954), |g, _| c(g.accent);
    pub INPUT = rgb(0x333333), |g, _| c(g.hover);
    /// The hint of an empty form field. Chromium takes it from its own style sheet.
    pub PLACEHOLDER = rgb(0x757575), |g, _| c(g.faint);
    pub INPUT_LINE = rgb(0x535353), |g, _| step(g, 0.3);
    /// The words of the empty panel of listening activity.
    pub ACTIVITY_EMPTY = rgb(0xcccccc), |g, _| c(g.subdued);
    pub GREEN = rgb(0x1ed760), |g, _| c(g.accent);
    pub TEXT_NEGATIVE = rgb(0xf3727f), |g, _| c(g.error);
    /// Measured in the playlist list of a context menu. The hover color was not captured.
    pub CLASSIC_REST = rgb(0x636363), |g, _| step(g, 0.36);
    pub CLASSIC_HOVER = rgb(0x7f7f7f), |g, _| step(g, 0.48);
    pub SCROLL_REST = rgba(0xffffff4d), |g, _| c(g.text).alpha(0.3);
    pub SCROLL_HOVER = rgba(0xffffff80), |g, _| c(g.text).alpha(0.5);
    pub SCROLL_HELD = rgba(0xffffffb3), |g, _| c(g.text).alpha(0.7);
    pub MENU_SHADOW = rgba(0x00000033), |g, _| shadow(g, 0.2);
    pub TOOLTIP = rgb(0x282828), |g, _| c(g.hover);
    pub SHADOW = rgba(0x0000004d), |g, _| shadow(g, 0.3);
    pub HERO_SHADOW = rgba(0x00000080), |g, _| shadow(g, 0.5);
    /// Around each of the covers that stand behind one another.
    pub STACK_SHADOW = rgba(0x00000040), |g, _| shadow(g, 0.25);
    /// Below the header of the library while its list is scrolled.
    pub LIBRARY_SHADOW = rgba(0x00000099), |g, _| shadow(g, 0.6);
    /// What a colored header is mixed with towards its lower end.
    pub(crate) SHADE = rgb(0x000000), |g, _| c(mix(g.base, if g.dark { BLACK } else { g.base }, 0.6));
    /// Thin lines and quiet fields.
    pub(crate) HAIR = rgb(0xffffff), |g, _| c(g.text);
    pub(crate) MENU_DIM = rgb(0xcbcbcb), |g, _| c(mix(g.text, g.subdued, 0.5));
    pub(crate) UNPLAYED = rgb(0x404040), |g, _| step(g, 0.2);
    pub(crate) TRACK = rgb(0x4d4d4d), |g, _| step(g, 0.25);
    pub(crate) ACTIVE = rgb(0x1db954), |g, _| c(g.accent);
    /// The window with several concerts of one artist.
    pub(crate) EVENT_GROUP = rgb(0x181818), |g, _| c(g.raised);
    /// The line below the title of a window about events.
    pub(crate) EVENT_LINE = rgba(0x5353534d), |g, _| step(g, 0.3).alpha(0.3);
    pub(crate) TICKET_ROW = rgb(0x282828), |g, _| c(g.raised);
    /// The chosen days of a calendar, the day under the pointer and the names of the days.
    pub(crate) DAY_CHOSEN = rgb(0x009948), |g, _| c(readable(g.accent, &[g.text], 4.5));
    pub(crate) DAY_HOVER = rgb(0x363636), |g, _| c(g.hover);
    pub(crate) DAY_NAME = rgb(0xa7a7a7), |g, _| c(g.subdued);
    /// A change was refused, said where it was asked for.
    pub(crate) WARNING = rgb(0xffa42b), |g, _| c(readable(RgbColor::new(0xff, 0xa4, 0x2b), &[g.base, g.raised], 4.5));
    /// The knob of a switch. On a pale accent a white one would not be seen.
    pub(crate) KNOB = rgb(0xffffff), |g, _| if is_dark(g.on_accent) { c(g.base) } else { Color::WHITE };
}

/// A color of a cover as a ground for text: as it is in the original, and as much of it as the theme wants otherwise.
/// Quiet text on it stays readable.
pub(crate) fn tinted(color: Color) -> Color {
    let Shape { original, tint, .. } = look().shape;
    if original {
        return color;
    }
    let mut part = tint;
    loop {
        let ground = DARK.base.lerp(color, part);
        if part < 0.02 || contrast(byte(ground.lerp(DARK.text, 0.7)), byte(ground)) >= 4.5 {
            return ground;
        }
        part *= 0.8;
    }
}

/// How much of the backdrop is seen through the panels now.
pub(crate) fn clear() -> f32 {
    look().shape.clear
}

pub(crate) fn trails() -> bool {
    look().shape.trail
}

pub(crate) fn eyes() -> bool {
    look().shape.eye
}

/// Hue, strength and brightness, each from 0 to 1.
pub(crate) fn hsv(c: RgbColor) -> [f32; 3] {
    let [r, g, b] = [c.r, c.g, c.b].map(|n| f32::from(n) / 255.);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let d = most - least;
    let hue = if d <= 0. {
        0.
    } else if most == r {
        ((g - b) / d).rem_euclid(6.)
    } else if most == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [hue / 6., if most > 0. { d / most } else { 0. }, most]
}

pub(crate) fn from_hsv([h, s, v]: [f32; 3]) -> RgbColor {
    let part = |n: f32| {
        let k = (n + h * 6.).rem_euclid(6.);
        ((v - v * s * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u8
    };
    RgbColor::new(part(5.), part(3.), part(1.))
}

/// The ground of a shortcut from its left to its right end, in the color of its cover. `None` when the theme does not
/// want that, and while the color is not known.
pub(crate) fn shortcut(cover: Option<RgbColor>) -> Option<[Color; 2]> {
    // Under the pointer its ground gets lighter.
    let shape = look().shape;
    // So little of a dark cover would only be a shadow.
    let tone = |cover| {
        let [h, s, v] = hsv(cover);
        from_hsv(if shape.dark { [h, s, v.max(0.6)] } else { [h, s.min(0.7), v.max(0.75)] })
    };
    shape.shortcut_cover.then_some(cover?).map(|cover| washed(tone(cover), [0.4, 0.22], &[DARK.text], *SHORTCUT_HOVER))
}

/// The same for the row of the library whose page is open. A dark tone of the cover, which is quieter. Under the pointer
/// [`TINTED`]`.highlight` lies on it. On a light ground so quiet a color is too faint to say which row is open, there the
/// row keeps its grey.
pub(crate) fn open_row(cover: Option<RgbColor>) -> Option<[Color; 2]> {
    let shape = look().shape;
    let tone = |cover| {
        let [h, s, v] = hsv(cover);
        from_hsv([h, s, v.clamp(0.3, 0.42)])
    };
    (shape.open_cover && shape.dark)
        .then_some(cover?)
        .map(|cover| washed(tone(cover), [0.6, 0.3], &[DARK.text, DARK.subdued], TINTED.highlight))
}

/// The present ground with these parts of `cover` over it at the left and at the right, or as much of it as leaves text
/// readable, also with `over` on top.
fn washed(cover: RgbColor, parts: [f32; 2], inks: &[Color], over: Color) -> [Color; 2] {
    let (cover, base) = (c(cover), DARK.base);
    let lit = |ground: Color| ground.lerp(over.alpha(1.), over.a);
    let fits = |ground: Color| {
        let has = |ink: Color, on: Color| contrast(byte(ink), byte(on));
        // The usual ground under the pointer is not always enough either.
        inks.iter().all(|&ink| has(ink, ground) >= 4.5 && has(ink, lit(ground)) >= has(ink, lit(base)).min(4.5))
    };
    let less = (0..=20).rev().map(|n| n as f32 / 20.).find(|&less| fits(base.lerp(cover, parts[0] * less)));
    parts.map(|part| cover.alpha(part * less.unwrap_or(0.)))
}

pub(crate) fn is_original() -> bool {
    look().shape.original
}

pub(crate) fn panels() -> gravify_state::theme::Panels {
    look().shape.panels
}

pub(crate) fn grave() -> Grave {
    look().shape.grave
}

fn byte(c: Color) -> RgbColor {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    RgbColor::new(byte(c.r), byte(c.g), byte(c.b))
}

/// Black that is weaker where the ground is light.
pub(crate) fn shade(strength: f32) -> Color {
    Color::BLACK.alpha(if look().shape.dark { strength } else { strength * 0.45 })
}

/// The corners of a cover that has `usual` ones in the original. Small covers never become circles.
pub(crate) fn cover_radius(usual: f32, area: Rect) -> f32 {
    let shape = look().shape;
    if shape.original || usual == 0. {
        return usual;
    }
    radius::COVER.min(area.width().min(area.height()) * 0.24)
}

/// The height of a row of a list that is `usual` in the original.
pub(crate) fn row(usual: f32) -> f32 {
    (usual * look().shape.density).round()
}

/// Behind the day of an event, on its picture and in its header.
pub(crate) const EVENT_TILE: Color = rgba(0x00000099);
/// The header of the page with live events, and the banner that leads there.
pub(crate) const LIVE_EVENTS: gravify_model::RgbColor = gravify_model::RgbColor::new(0x73, 0x58, 0xff);
/// Over the top of the banner that leads to the live events.
pub(crate) const BANNER_SHADE: Color = rgba(0x00000040);
/// Behind the picture of who sells tickets.
pub(crate) const TICKET_LOGO: Color = rgb(0xa7a7a7);
/// The veil over the pictures that carry a name: at the top, in the middle and at the bottom.
pub(crate) const LEAD_SHADE: [Color; 3] = [rgba(0x12121200), rgba(0x12121280), rgba(0x121212b3)];
pub const CHIP_FOCUS: Color = rgb(0x5b90ec);
// The library search field uses the browser's default 10 pt form font.
pub const LIBRARY_INPUT_SIZE: f32 = 40.0 / 3.0;
/// The artwork stage darkens towards the row of related videos.
pub(crate) const ARTWORK_STAGE: [Color; 3] = [rgb(0x505050), rgb(0x3b3b3b), rgb(0x252525)];
pub const BACKDROP: Color = rgba(0x000000b3);
pub const CONFIRM_BACKDROP: Color = rgba(0x00000080);
/// From corner to corner of the cover of Liked Songs.
pub const LIKED_GRADIENT: [Color; 2] = [rgb(0x3f00f5), rgb(0xc3f0d8)];
pub const COLLECTION: gravify_model::RgbColor = gravify_model::RgbColor::new(0, 0x64, 0x50);
/// From top to bottom of the cover of Your Episodes.
pub const EPISODES_GRADIENT: [Color; 2] = [rgb(0x006450), rgb(0x005e4b)];
pub const EPISODES_SIGN: Color = rgb(0x1ed760);
pub const LOCAL_FILES: Color = rgb(0x006450);
pub const ARTIST_RANK: Color = rgb(0x0d72ea);
/// The dot of a new entry in Your Updates.
pub(crate) const UPDATE_DOT: Color = rgb(0x4687d6);
/// The notice above What's New.
pub const NOTICE: Color = rgb(0x0d72ea);
/// Over the picture in the header of an artist or a list, from nothing at its top.
pub const HEADER_SHADE: Color = rgba(0x00000099);
/// The badge of a verified artist.
pub const VERIFIED: Color = rgb(0xc5f0c9);
pub const ARTIST_SHADE: Color = rgba(0x000000b3);
pub const LIKED: gravify_model::RgbColor = gravify_model::RgbColor::new(0x50, 0x38, 0xa0);
pub(crate) const PIP_OVERLAY: [Color; 2] = [rgba(0x12121287), rgb(0x0a0a0a)];
pub(crate) fn pip_background(color: Option<gravify_model::RgbColor>) -> Color {
    color.map_or(DARK.base, |c| rgb(c.to_u32()).lerp(*FRAME, 0.55))
}
pub const CODE_TRACKING: f32 = 0.08;
pub const PHOTO_SHADE: Color = rgba(0x000000b3);
/// Listening activity: the badge of somebody who listens now.
pub const ACTIVITY_BADGE: Color = rgb(0x2e77d0);
pub const NOTICE_ERROR: Color = rgb(0xe22134);
pub const COUNTER: Color = rgb(0x2e77d0);
pub const OFFLINE_BADGE: Color = rgb(0x2e77d0);
pub const ANNOUNCEMENT: Color = rgb(0x1278f2);

pub const DISABLED: f32 = 0.3;
pub const PRESSED: f32 = 0.7;
pub const HOVER_SCALE: f32 = 1.04;
/// How small a button and a cover get under a press.
pub const PRESS_SCALE: f32 = 0.94;
pub const PRESS_COVER: f32 = 0.97;

/// Named text styles. The small variants belong to windows narrower than 768.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Text {
    HeadlineLarge,
    HeadlineMedium,
    TitleLarge,
    TitleMedium,
    TitleSmall,
    TitleExtraSmall,
    Body,
    BodyBold,
    BodyMono,
    Small,
    SmallBold,
    SmallMono,
    Marginal,
    MarginalBold,
    Tiny,
    TinyBold,
}

impl Text {
    /// `narrow` when the window is less than 768 wide.
    pub fn size(self, narrow: bool) -> f32 {
        use Text::*;
        let (wide, small) = match self {
            HeadlineLarge => (96.0, 48.0),
            HeadlineMedium => (64.0, 40.0),
            TitleLarge => (48.0, 32.0),
            TitleMedium => (32.0, 24.0),
            TitleSmall => (24.0, 20.0),
            TitleExtraSmall => (20.0, 18.0),
            Body | BodyBold | BodyMono => (16.0, 16.0),
            Small | SmallBold | SmallMono => (14.0, 13.0),
            Marginal | MarginalBold => (12.0, 11.0),
            Tiny | TinyBold => (10.0, 9.0),
        };
        if narrow {
            small
        } else {
            wide
        }
    }

    pub(crate) fn is_title(self) -> bool {
        use Text::*;
        matches!(self, TitleLarge | TitleMedium | TitleSmall | TitleExtraSmall)
    }

    pub(crate) fn layout(
        self,
        ui: &mut Ui,
        text: &str,
        narrow: bool,
        within: Option<(f32, usize)>,
    ) -> std::rc::Rc<rust_glass::text::TextLayout> {
        let style = self.style(narrow);
        let style = within.map_or(style, |(width, lines)| style.clamp_lines(width, lines));
        let fonts = &mut ui.ctx.text;
        // The compact title is below Glass's automatic display threshold.
        let title = ["Spotify Mix UI Title", "Gravify Figtree Title"].into_iter().find(|name| fonts.title == *name);
        let style = match title.filter(|_| narrow && self == Self::TitleExtraSmall) {
            Some(title) => style.family(title),
            None => style,
        };
        fonts.layout(text, &style)
    }

    pub fn style(self, narrow: bool) -> TextStyle {
        use Text::*;
        // The two faces have different ascent + descent. Chromium rounds the
        // normal line box up to a whole CSS pixel (tokens §2.4).
        let (weight, em) = match self {
            HeadlineLarge => (Weight::Numeric(800), 1.2),
            HeadlineMedium | TitleLarge | TitleMedium | TitleSmall | TitleExtraSmall => (Weight::Bold, 1.2),
            BodyBold | SmallBold | MarginalBold | TinyBold => (Weight::Bold, 1.375),
            Body | Small | BodyMono | SmallMono | Marginal | Tiny => (Weight::Regular, 1.375),
        };
        let size = self.size(narrow);
        let style = TextStyle::new(size).weight(weight).line_height((size * em).ceil());
        if matches!(self, BodyMono | SmallMono) {
            style.mono()
        } else {
            style
        }
    }
}

/// Entity headings retain the heavy face when the size has to step down.
pub fn entity_title(style: Text) -> TextStyle {
    entity_font(style.size(false))
}

/// The sizes a title steps through until it fits on one line. Profiles and genres keep the large ones on a narrow page.
pub fn entity_steps(small: bool) -> &'static [f32] {
    if small {
        &[32., 24.]
    } else {
        &[96., 72., 48., 32.]
    }
}

pub fn entity_font(size: f32) -> TextStyle {
    TextStyle::new(size).numeric_weight(800).line_height((size * 1.2).ceil())
}

pub(crate) fn genre_title() -> TextStyle {
    TextStyle::new(72.).weight(Weight::Black).line_height(87.).letter_spacing(f32::MIN_POSITIVE)
}

pub fn artist_title(width: f32) -> TextStyle {
    let size = if width < 640. { 56. } else { 96. };
    entity_font(size)
}

pub const CHECK_RADIUS: f32 = 3.;

/// Monochrome grain: about 3 % of a light gray, see "Header grain" in docs/spec/tokens.md. The renderer uploads one tile per context.
pub fn grain() -> Vec<u8> {
    const fn tile() -> [u8; 300 * 300 * 4] {
        let mut rgba = [0; 300 * 300 * 4];
        let mut seed = 41_u32;
        let mut i = 0;
        while i < rgba.len() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            // Keep the variation to about one channel level after compositing.
            // Each coarser octave contributes half as much as the preceding one.
            let x = (i / 4) % 300;
            let y = i / 1200;
            let coarse = (((y / 2 * 150 + x / 2) as u32).wrapping_mul(2654435761)) >> 29;
            let broad = (((y / 4 * 75 + x / 4) as u32).wrapping_mul(2246822519)) >> 30;
            let grey = (121 + (seed >> 28) * 4 + coarse + broad) as u8;
            rgba[i] = grey;
            rgba[i + 1] = grey;
            rgba[i + 2] = grey;
            rgba[i + 3] = 8;
            i += 4;
        }
        rgba
    }
    static GRAIN: [u8; 300 * 300 * 4] = tile();
    GRAIN.to_vec()
}

/// Room between things, from the spacing scale.
pub mod space {
    pub const TIGHTER_4: f32 = 4.0;
    pub const TIGHTER_2: f32 = 8.0;
    pub const TIGHTER: f32 = 12.0;
    pub const BASE: f32 = 16.0;

    /// Content padding follows the panel, independently of the window's text scale.
    pub fn content(width: f32) -> f32 {
        16.0 + 8.0 * ((width - 600.0) / 424.0).clamp(0.0, 1.0)
    }

    pub fn looser(narrow: bool) -> f32 {
        if narrow {
            20.0
        } else {
            24.0
        }
    }
}

/// The sheet with the places of a song, see docs/spec/add-to-playlist.md.
pub(crate) mod sheet {
    pub const WIDTH: f32 = 292.0;
    pub const TALLEST: f32 = 490.0;
    /// Below this height the sheet has room for too few rows above or below the sign, and moves beside it.
    pub const LOWEST: f32 = 380.0;
    /// Below this height of the window the title gives way.
    pub const SMALL_WINDOW: f32 = 400.0;
    pub const EDGE: f32 = 10.0;
    pub const SIDE: f32 = 12.0;
    pub const GAP: f32 = 8.0;
    pub const TITLE: f32 = 40.0;
    pub const FIND: f32 = 32.0;
    pub const NEW: f32 = 48.0;
    /// The line below it with its room.
    pub const LINE: f32 = 17.0;
    pub const ROW: f32 = 56.0;
    pub const COVER: f32 = 40.0;
    pub const LABEL: f32 = 38.0;
    pub const FOOT: f32 = 56.0;
    pub const NOTHING: f32 = 310.0;
    pub const SHADE: f32 = 16.0;
    /// Rows that stand for a list that is on its way, about as many as are seen of it.
    pub const LOADING: usize = 7;
    pub const MOST_HELD: usize = 50;
    pub const MOST_LETTERS: usize = 80;
}

/// Beside what plays: the drawing of Grave, a little larger than he is.
pub(crate) const NODDING: f32 = 22.;
/// The line at the left of the row in the library whose page is open.
pub(crate) const OPEN_LINE: Vec2 = rust_glass::vec2(3., 26.);

/// What a page says that has nothing to show, and that it is on its way.
pub(crate) mod feedback {
    /// Grave on a page, in a panel or a dialog, and where there is little room.
    pub const MOOD_PAGE: f32 = 116.0;
    pub const MOOD_PANEL: f32 = 80.0;
    pub const MOOD_SMALL: f32 = 60.0;
    pub const PANEL_WIDEST: f32 = 480.0;
    /// An eye of the loading sign with the room around it, and how far apart the two are.
    pub const EYE: f32 = 32.0;
    pub const EYES_APART: f32 = 31.0;
    /// Grave when the program starts and on the page to sign in.
    pub const START: f32 = 96.0;
    pub const START_SMALL: f32 = 72.0;
}

/// The small window of an update. The distances of the icon are in the units of its drawing, 64 across.
pub mod update {
    use rust_glass::{rect, vec2, Rect, Vec2};
    pub const SIZE: Vec2 = vec2(300.0, 232.0);
    pub const CORNER: f32 = 12.0;
    pub(crate) const ICON: f32 = 112.0;
    pub(crate) const ICON_TOP: f32 = 44.0;
    pub(crate) const TEXT_TOP: f32 = 190.0;
    /// Half the size of the cross.
    pub(crate) const CROSS: f32 = 4.5;
    /// How far below his place Grave starts, and the room between him and the upper line.
    pub(crate) const DEPTH: f32 = 36.0;
    pub(crate) const GAP: f32 = 1.66;
    /// How far the lines move, and how fast, in radians per second.
    pub(crate) const SWAY: f32 = 0.8;
    pub(crate) const SWAY_SPEED: f32 = 4.0;
    /// The window that the icon opens into: the page, the library and the player come out of the head and the lines.
    pub(crate) const WINDOW: Vec2 = vec2(216.0, 136.0);
    pub(crate) const PANELS: [(Rect, Rect); 3] = [
        (rect(12.0, 6.0, 40.0, 35.0), rect(56.0, 6.0, 154.0, 104.0)),
        (rect(14.0, 42.0, 33.0, 5.0), rect(6.0, 6.0, 44.0, 104.0)),
        (rect(15.0, 51.0, 28.0, 4.0), rect(6.0, 116.0, 204.0, 14.0)),
    ];
    /// Inside the player, the last of them.
    pub(crate) const BAR: Rect = rect(6.0, 5.0, 64.0, 4.0);
    /// The button in the title bar, and how much of Grave it shows until the pointer is there.
    pub(crate) const BUTTON: f32 = 32.0;
    pub(crate) const BUTTON_ICON: f32 = 22.0;
    pub(crate) const PEEK: f32 = 0.45;
}

pub mod radius {
    use super::Slot;
    pub static TINY: Slot<f32> = Slot(|l| &l.radii[0]);
    /// Fields, rows and small covers.
    pub static BASE: Slot<f32> = Slot(|l| &l.radii[1]);
    pub static CARD: Slot<f32> = Slot(|l| &l.radii[2]);
    pub static PANEL: Slot<f32> = Slot(|l| &l.radii[3]);
    pub static COVER: Slot<f32> = Slot(|l| &l.radii[4]);
}

// Measured against light and subdued labels in the paired Windows captures.
// Correct only the antialiased edge. A black label on a light button keeps
// its original coverage, as do color glyphs and icons.
fn glyph_coverage(ink: Color) -> Option<&'static [u8; 256]> {
    use std::sync::LazyLock;
    fn curve(exponent: f32) -> [u8; 256] {
        std::array::from_fn(|n| ((n as f32 / 255.).powf(exponent) * 255.).round() as u8)
    }
    static LIGHT_INK: LazyLock<[u8; 256]> = LazyLock::new(|| curve(0.42));
    static SUBDUED: LazyLock<[u8; 256]> = LazyLock::new(|| curve(0.72));
    let lightness = ink.r * 0.299 + ink.g * 0.587 + ink.b * 0.114;
    if lightness >= 0.85 {
        Some(&LIGHT_INK)
    } else if lightness >= 0.5 {
        Some(&SUBDUED)
    } else {
        None
    }
}

/// Registers the font files and uses the Spotify families when they are among them.
pub fn use_fonts(ctx: &mut rust_glass::Context, files: Vec<Vec<u8>>) {
    files.into_iter().for_each(|f| ctx.text.add_font(f));
    choose_fonts(ctx);
}

/// Like [`use_fonts`], without keeping the files in memory. Files that cannot be read are left out.
pub fn use_font_files(ctx: &mut rust_glass::Context, files: &[std::path::PathBuf]) {
    for file in files {
        if let Err(e) = ctx.text.add_font_file(file) {
            eprintln!("a font could not be read: {e}");
        }
    }
    choose_fonts(ctx);
}

/// Figtree, for computers without Spotify's typeface. `tools/fonts.py` makes these files.
static OPEN_FONTS: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/figtree-text-regular.ttf"),
    include_bytes!("../../../assets/fonts/figtree-text-bold.ttf"),
    include_bytes!("../../../assets/fonts/figtree-title-bold.ttf"),
    include_bytes!("../../../assets/fonts/figtree-title-extrabold.ttf"),
];

/// Chinese, Japanese and Korean share characters that each of them draws in its own way.
pub fn write_in(ctx: &mut rust_glass::Context, language: gravify_state::settings::Language) {
    use gravify_state::settings::Language::*;
    let shared = matches!(language, Japanese | Korean | SimplifiedChinese | TraditionalChinese);
    ctx.text.set_locale(if shared { language.code() } else { "en-US" });
}

fn choose_fonts(ctx: &mut rust_glass::Context) {
    if ctx.text.has_family("Spotify Mix Mono") {
        ctx.text.mono = "Spotify Mix Mono".into();
    }
    // It was measured for Spotify's font. Figtree has strokes of the same weight.
    ctx.text.glyph_coverage = Some(glyph_coverage);
    if ctx.text.has_family("Spotify Mix UI") {
        ctx.text.set_families(
            "Spotify Mix UI",
            "Spotify Mix UI Title",
            "Spotify Mix UI Cyrillic",
            "Spotify Mix UI Title Cyrillic",
        );
    } else {
        // Only here: one more font could change which one draws a letter that Spotify's does not have.
        OPEN_FONTS.iter().for_each(|f| ctx.text.add_static_font(f));
        ctx.text.set_families("Gravify Figtree", "Gravify Figtree Title", "", "");
    }
}

/// Use the playing item's cover tint until a full contrast palette arrives.
pub(crate) fn lyric_colors(app: &gravify_state::App, track: &gravify_model::Track) -> (Color, Color, Color) {
    if let Some(p) = app.store.now_playing.view(&track.uri).ready().and_then(|n| n.palette) {
        return (rgb(p.background.to_u32()), rgb(p.text.to_u32()), rgb(p.subdued.to_u32()));
    }
    let cover = track.color;
    let bg = cover.map_or(rgb(0x333333), |c| rgb(c.to_u32()));
    let light = bg.r * 0.299 + bg.g * 0.587 + bg.b * 0.114 > 0.55;
    let active = if light { LIGHT.text } else { DARK.text };
    let inactive = if cover.is_some() { active.lerp(bg, 0.26) } else { *FRAME };
    (bg, active, inactive)
}

/// Line height of our lyrics, in em.
pub(crate) const VERSE_LINE: f32 = 1.2;

pub(crate) fn verse(size: f32, bold: bool) -> TextStyle {
    let weight = if bold { Weight::Bold } else { Weight::Medium };
    TextStyle::new(size).weight(weight).line_height((size * VERSE_LINE).ceil())
}

/// The room behind our lyrics in the colours of a cover: its dark, and two lights. White text is readable on all of it.
pub(crate) fn room(cover: Color, loud: f32) -> [Color; 3] {
    let (hue, saturation, value) = cover.to_hsv();
    let saturation = saturation.min(0.78);
    let light = (0.24 + value * 0.15) * (1. + 0.17 * loud);
    [
        Color::from_hsv(hue, saturation * 0.85, 0.09 + value * 0.05),
        Color::from_hsv(hue, saturation, light),
        Color::from_hsv(hue + 0.07, saturation * 0.9, light * 0.8),
    ]
}

/// How much of a dark ground lies under the player where it stands on the room, and on a picture.
pub(crate) const ON_ROOM: f32 = 0.5;
pub(crate) const ON_PICTURE: f32 = 0.8;

pub(crate) fn lyric_style(width: f32, card: bool) -> TextStyle {
    let kind = if card {
        Text::TitleSmall
    } else if width > 1600.0 {
        Text::HeadlineMedium
    } else if width > 800.0 {
        Text::TitleLarge
    } else {
        Text::TitleMedium
    };
    kind.style(false)
}

/// Puts a theme on for a test that draws without an interface around it. Each test has a thread of its own.
#[cfg(test)]
pub(crate) fn put_on(id: &str) {
    let theme = gravify_state::theme::built_in().iter().find(|t| t.id == id).unwrap();
    let all = theme.schemes[0].colors.resolve(None);
    slot::put(&[Look::of(&all.page, all.window.base, &theme.style); 6]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_state::theme::{built_in, Tone};

    #[test]
    fn text_is_readable_on_the_color_of_every_cover() {
        let theme = built_in().iter().find(|t| t.id == "gravify").unwrap();
        let style = gravify_state::theme::Style { open_row: Tone::Cover, ..theme.style.clone() };
        for scheme in &theme.schemes {
            let all = scheme.colors.resolve(None);
            slot::put(&[Look::of(&all.page, all.window.base, &style); 6]);
            for cover in [0xffffff, 0x000000, 0xffee00, 0x00ffcc, 0x0000ff, 0xff0000, 0x7f7f7f, 0x4a6fc0, 0xd8ad4a] {
                let cover = Some(RgbColor::from_u32(cover));
                let title = &[DARK.text][..];
                let grounds = [
                    (shortcut(cover), *SHORTCUT_HOVER, title),
                    (open_row(cover), TINTED.highlight, &[DARK.text, DARK.subdued][..]),
                ];
                assert!(grounds[0].0.is_some() && grounds[1].0.is_some() == look().shape.dark, "{}", scheme.name);
                for (ends, over, inks) in grounds.into_iter().filter_map(|(ends, over, inks)| Some((ends?, over, inks)))
                {
                    assert!(ends[0].a >= ends[1].a && ends[0].a <= 0.6);
                    for end in ends {
                        let ground = DARK.base.lerp(end.alpha(1.), end.a);
                        let lit = |ground: Color| byte(ground.lerp(over.alpha(1.), over.a));
                        for ink in inks.iter().map(|ink| byte(*ink)) {
                            let (rest, hover) = (contrast(ink, byte(ground)), contrast(ink, lit(ground)));
                            // The usual ground of a row under the pointer gives quiet text 4.3 in Slate.
                            let usual = contrast(ink, lit(DARK.base)).min(4.45) - 0.03;
                            assert!(rest >= 4.45 && hover >= usual, "{}: {rest:.2} {hover:.2}", scheme.name);
                        }
                    }
                }
            }
            assert_eq!((shortcut(None), open_row(None)), (None, None), "as before until the color is known");
        }
        slot::put(&[Look::ORIGINAL; 6]);
        assert_eq!((shortcut(Some(BLACK)), open_row(Some(BLACK))), (None, None));
    }

    /// A card on panels of a dark red was once a patch of grey.
    #[test]
    fn cards_let_as_much_through_as_the_panel_below_them() {
        use gravify_state::theme::{Backdrop, Style};
        for theme in built_in() {
            for scheme in &theme.schemes {
                let all = scheme.colors.resolve(None);
                let of = |backdrop, clear| {
                    Look::of(&all.page, all.window.base, &Style { backdrop, clear, ..theme.style.clone() })
                };
                let (solid, open) = (of(Backdrop::Plain, 0.), of(Backdrop::Gradient, 0.5));
                assert_eq!(solid.raised, solid.elevated);
                let want = [solid.elevated.base, solid.elevated.highlight];
                for (is, want) in [open.raised.base, open.raised.highlight].into_iter().zip(want) {
                    assert!(is.a < 0.5, "{}: {is:?}", scheme.name);
                    // It can still be told from the panel.
                    let on = open.dark.base.lerp(is.alpha(1.), is.a);
                    let apart = |c: Color| (c.luma() - open.dark.base.luma()).abs();
                    assert!(apart(on) > apart(want) * 0.44 - 0.005, "{}: {on:?} {want:?}", scheme.name);
                }
                assert_eq!(open.elevated, solid.elevated, "menus stay solid");
            }
        }
        assert_eq!(Look::ORIGINAL.raised, Look::ORIGINAL.elevated);
    }

    #[test]
    fn text_on_the_player_is_readable_over_the_room_of_every_cover() {
        slot::put(&[Look::ORIGINAL; 6]);
        for cover in [0xffffff, 0x000000, 0xffee00, 0x00ffcc, 0x0000ff, 0xff0000, 0x7f7f7f, 0x4a6fc0, 0xd8ad4a] {
            for light in room(rgb(cover), 1.) {
                let ground = byte(light.lerp(DARK.base, ON_ROOM));
                let has = contrast(byte(DARK.subdued), ground);
                assert!(has >= 4.5, "{cover:06x}: {has:.2}");
            }
        }
        // Pictures can be white.
        assert!(contrast(byte(DARK.subdued), byte(Color::WHITE.lerp(DARK.base, ON_PICTURE))) >= 4.5);
    }

    #[test]
    fn the_eye_of_a_switch_is_seen_when_it_is_on_and_when_it_is_off() {
        let theme = built_in().iter().find(|t| t.id == "gravify").unwrap();
        for scheme in &theme.schemes {
            let all = scheme.colors.resolve(None);
            slot::put(&[Look::of(&all.page, all.window.base, &theme.style); 6]);
            for (eye, back) in [(DARK.text, SWITCH[0]), (DARK.text, DARK.icon_subdued), (*KNOB, *GREEN)] {
                let has = contrast(byte(eye), byte(back));
                assert!(has >= 3., "{}: {has:.2}", scheme.name);
            }
        }
        slot::put(&[Look::ORIGINAL; 6]);
    }

    #[test]
    fn white_is_readable_on_the_light_of_every_cover() {
        let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        for cover in [0xffffff, 0xffee00, 0x00ffcc, 0x000000, 0xff2020, 0x7f7f7f].map(rgb) {
            for c in room(cover, 1.) {
                let shine = 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
                assert!(1.05 / (shine + 0.05) > 4.5, "{cover:?}: {c:?}");
            }
        }
    }

    #[test]
    fn display_type_uses_the_requested_face_weight_and_natural_kerning() {
        for style in [Text::HeadlineLarge.style(false), entity_title(Text::TitleMedium)] {
            assert_eq!(style.weight, Weight::Numeric(800));
            assert_eq!(style.letter_spacing, 0.);
        }
        assert_eq!(Text::HeadlineMedium.style(false).weight, Weight::Bold);
        assert_eq!(entity_steps(false), &[96., 72., 48., 32.]);
        assert_eq!(entity_steps(true), &[32., 24.]);
        assert_eq!(entity_font(72.).line_height, Some(87.));
    }

    #[test]
    fn without_spotifys_typeface_text_stands_on_the_same_lines() {
        let mut ctx = rust_glass::Context::new();
        use_fonts(&mut ctx, Vec::new());
        assert_eq!((&*ctx.text.sans, &*ctx.text.title), ("Gravify Figtree", "Gravify Figtree Title"));
        // Ascent and descent of Spotify's two faces in em.
        let (text, title) = ((1.042, 0.333), (0.954, 0.246));
        for (style, (ascent, descent)) in [
            (Text::Body, text),
            (Text::BodyBold, text),
            (Text::Small, text),
            (Text::Marginal, text),
            (Text::TitleSmall, title),
            (Text::TitleLarge, title),
            (Text::HeadlineLarge, title),
        ] {
            let of = style.style(false);
            let (up, down) = ((ascent * of.size).round(), (descent * of.size).round());
            let high = of.line_height.unwrap();
            let laid = ctx.text.layout("Şarkı Ħ", &of);
            assert_eq!((laid.size.y, laid.baseline()), (high, up + ((high - up - down) / 2.).floor()), "{style:?}");
        }
        // A regular and a bold face for text, a bold and a heavier one for titles.
        let mut wide = |weight, size| ctx.text.layout("Discover Weekly", &TextStyle::new(size).weight(weight)).size.x;
        assert!(wide(Weight::Regular, 16.) < wide(Weight::Bold, 16.));
        assert!(wide(Weight::Bold, 48.) < wide(Weight::Numeric(800), 48.));
    }

    #[test]
    fn foreground_contrast_only_changes_partial_coverage() {
        assert!(glyph_coverage(Color::BLACK).is_none());
        let light = glyph_coverage(DARK.text).unwrap();
        let subdued = glyph_coverage(DARK.subdued).unwrap();
        for table in [light, subdued] {
            assert_eq!((table[0], table[255]), (0, 255));
            assert!(table.windows(2).all(|w| w[0] <= w[1]));
        }
        assert!(light[100] > subdued[100] && subdued[100] > 100);
    }

    #[test]
    fn normal_line_boxes_match_the_reference() {
        use Text::*;
        for (style, desktop, narrow) in [
            (HeadlineLarge, 116., 58.),
            (HeadlineMedium, 77., 48.),
            (TitleLarge, 58., 39.),
            (TitleMedium, 39., 29.),
            (TitleSmall, 29., 24.),
            (TitleExtraSmall, 24., 22.),
            (Body, 22., 22.),
            (BodyBold, 22., 22.),
            (BodyMono, 22., 22.),
            (Small, 20., 18.),
            (SmallBold, 20., 18.),
            (SmallMono, 20., 18.),
            (Marginal, 17., 16.),
            (MarginalBold, 17., 16.),
            (Tiny, 14., 13.),
            (TinyBold, 14., 13.),
        ] {
            assert_eq!(style.style(false).line_height, Some(desktop), "{style:?}");
            assert_eq!(style.style(true).line_height, Some(narrow), "{style:?}");
        }
    }
}

/// The large cover in front of the page: docs/spec/windows.md, 1.
/// The window about an artist.
pub(crate) mod about {
    use super::{rgba, Color};
    pub const WIDTH: f32 = 768.;
    /// Part of the height of the program.
    pub const HIGHEST: f32 = 0.7;
    pub const PADDING: f32 = 40.;
    pub const TEXT_WIDTH: f32 = 509.;
    /// The round buttons over the pictures.
    pub const DISK: f32 = 32.;
    pub const GROUND: Color = rgba(0x000000b3);
    pub const QUIET: Color = rgba(0xffffffb3);
}

pub(crate) mod cover {
    use super::{rgba, Color};
    /// Part of the window that the picture and its button may take.
    pub const ROOM: f32 = 0.8;
    pub const GAP: f32 = 24.;
    pub const BUTTON: f32 = 48.;
    /// Until a file of unknown size is there.
    pub const UNKNOWN: f32 = 640.;
    /// Distance of the eye.
    pub const EYE: f32 = 1000.;
    /// How far it turns, in radians. The client has 5 and 10 degrees.
    pub const LEAN: f32 = 8. * std::f32::consts::PI / 180.;
    pub const LEAN_HELD: f32 = 12. * std::f32::consts::PI / 180.;
    /// A tenth of a pixel at the edge of a large cover.
    pub const LEAN_REST: f32 = 0.0003;
    pub const LIFT: f32 = 0.01;
    pub const LIFT_HELD: f32 = 0.02;
    pub const LIGHT: f32 = 0.3;
    pub const LIGHT_HELD: f32 = 0.5;
    pub const SHADOW: Color = rgba(0x0000004d);
    pub const NEAR_SHADOW: Color = rgba(0x0000001a);
    /// How far the shadow moves for a radian.
    pub const SHADOW_SWAY: f32 = 160.;
    /// The place that the cover left.
    pub const SLOT: Color = rgba(0x00000099);
}

pub mod shell {
    use super::*;
    /// The buttons of the window: at rest, under the pointer, held, and out of use.
    pub(crate) static CAPTION: Slot<[Color; 4]> = Slot(|l| &l.caption);
    pub const CONTRAST: [Color; 4] = [rgb(0x181818), rgb(0x535353), rgb(0x303030), rgb(0x252525)];
    /// The icon at the top left, in the button of the menu.
    pub(crate) const LOGO: f32 = 30.0;
    pub const CLOSE_HOVER: Color = rgb(0xc42b1c);
    pub const CLOSE_PRESS: Color = rgb(0x941320);
    pub(crate) use super::{ACTIVE, MENU_DIM, TRACK, UNPLAYED};
}

/// Colors for the Key & tempo built-in extension piano keyboard.
pub mod key_tempo {
    use super::*;
    pub const WHITE_KEY: Color = rgb(0xe9e7f0);
    pub const WHITE_KEY_HOVER: Color = rgb(0xffffff);
    pub const BLACK_KEY: Color = rgb(0x17161c);
    pub const BLACK_KEY_HOVER: Color = rgb(0x32303b);
    pub const BLACK_KEY_OUTLINE: Color = rgba(0x00000073);
    pub const ORIGIN_DOT_LIGHT: Color = rgb(0x4b4957);
}
