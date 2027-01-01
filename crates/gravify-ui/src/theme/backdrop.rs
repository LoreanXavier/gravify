//! What is behind the panels: a gradient, light in the color of the song, the playing cover or a picture of the user. It becomes one small blurred
//! texture on a thread of its own. The window and each panel draw their part of it, so nothing is blurred in a frame.

use super::slot::region;
use super::Region;
use crate::job::{Job, Progress};
use crate::motion::{Curve, BACKDROP_MS, BACKDROP_STEP};
use crate::pictures::Pictures;
use crate::theme::{c, from_hsv, hsv, DARK};
use gravify_model::{ImageSet, PlaylistItemContent, RgbColor};
use gravify_state::theme::{
    contrast, is_dark, mix, readable, Backdrop as Kind, Ground, PlayerBar, Resolved, Sidebar, Style,
};
use gravify_state::{App, Picture, PictureRequest};
use rust_glass::prelude::*;
use rust_glass::Painter;
use std::sync::Arc;

/// The texture has the shape of most screens. Of other windows it covers the larger side.
const SHAPE: (u32, u32) = (1920, 1200);

/// What a texture was made from.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    picture: Option<Arc<str>>,
    window: RgbColor,
    glow: RgbColor,
    /// In 1/100, so that a slider does not make a texture for every step it takes.
    blur: u32,
    /// How far colors may go from the window's, in 1/100, before text on them is hard to read.
    reach: u32,
    /// `glow` is the light of a song.
    song: bool,
    /// The picture is one of the user, see [`Over`].
    own: bool,
}

impl Source {
    /// The same picture, only more or less blurred or strong.
    fn is_another_step_of(&self, other: &Source) -> bool {
        !self.song && *self == Source { blur: self.blur, reach: self.reach, ..other.clone() }
    }
}

/// A value that goes to another one in few steps. Each of them draws a large part of the window again, and nobody sees a
/// color that takes most of a second to change move more often.
#[derive(Clone, Copy, Debug, Default)]
struct Slow {
    from: f32,
    to: f32,
    began: f64,
    now: f32,
}

impl Slow {
    fn at(value: f32) -> Self {
        Self { from: value, to: value, began: f64::NEG_INFINITY, now: value }
    }

    fn go(&mut self, ctx: &mut Context, to: f32) -> f32 {
        if self.to != to {
            *self = Self { from: self.now, to, began: ctx.time, now: self.now };
        }
        let steps = ((ctx.time - self.began) / BACKDROP_STEP + 1e-3).floor();
        let part = (steps * BACKDROP_STEP * 1000. / f64::from(BACKDROP_MS)) as f32;
        if ctx.theme.reduce_motion || part >= 1. {
            *self = Self::at(to);
        } else {
            self.now = self.from + (to - self.from) * Curve::EASE.at(part);
            let next = self.began + (steps + 1.) * BACKDROP_STEP - ctx.time;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.001)));
        }
        self.now
    }
}

#[derive(Default)]
pub(crate) struct Backdrop {
    source: Option<Source>,
    waiting: Option<PictureRequest>,
    job: Option<Job<(Picture, Option<Span>)>>,
    /// Of the present texture, when it is a picture of the user.
    pub(super) span: Option<Span>,
    /// What the present texture was made from.
    made: Option<Source>,
    /// The present texture, and the one before it while they change places.
    images: [Option<ImageId>; 2],
    /// Those that nothing draws any more, except what is left of the theme before. See [`Self::let_go`].
    gone: Vec<ImageId>,
    /// Their colors above [`LOW`], where there is only one.
    tops: [Option<RgbColor>; 2],
    seen: Slow,
    /// How much of the window's color lies over the texture where no panel is.
    veil: f32,
    /// Made for the cover of the present song. It is worked out once for a cover.
    shine: Option<(RgbColor, Limits, Shine)>,
    /// How much of the light is there, and how much of it the bar of the player lets through. The light goes away when
    /// nothing plays any more.
    level: Slow,
    player: Slow,
}

/// The light for one cover.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shine {
    color: RgbColor,
    /// As in [`Source`].
    reach: u32,
    player: f32,
}

/// How far a color may go from `ground` towards `end`, when `clear` of it is seen under `inks`.
fn reach(ground: RgbColor, end: RgbColor, clear: f32, inks: &[RgbColor]) -> f32 {
    let fits = |part: f32| {
        let seen = mix(ground, end, part * clear);
        inks.iter().all(|&ink| contrast(ink, seen) >= 4.5)
    };
    (0..=20).rev().map(|n| n as f32 / 20.).find(|&part| fits(part)).unwrap_or(0.)
}

/// The darkest and the lightest color of a picture, without the few pixels that nobody would miss.
pub(super) type Span = [RgbColor; 2];

/// A theme over a picture that the user chose. What may be seen of it depends on the picture itself: a dark one behind
/// dark panels, or a light one behind light ones, never makes text hard to read.
pub(super) struct Over {
    /// The same theme with text and signs that stand out from the picture.
    pub all: Resolved,
    /// How much of the picture is seen through the page, the library and the player.
    pub clear: [f32; 3],
    pub veil: f32,
}

/// What text needs over the most that is seen of a picture. Subdued text keeps its 4.5 and still differs from the other.
const OVER: f32 = 5.5;

/// The end of "See-through panels".
const MOST: f32 = 0.9;

impl Over {
    pub fn new(style: &Style, mut all: Resolved, span: Span) -> Self {
        let most = |g: &Ground| {
            let end = if g.dark { RgbColor::new(255, 255, 255) } else { RgbColor::new(0, 0, 0) };
            let least = OVER.min(contrast(end, g.base) * 0.95);
            let fits = |part: f32| span.iter().all(|&c| contrast(end, mix(g.base, c, part)) >= least);
            (0..=100).rev().map(|n| n as f32 / 100.).find(|&part| fits(part)).unwrap_or(0.)
        };
        // The slider goes as it says for as long as it can. What is left is spread over the rest of its way, so that
        // each step of it still shows more of the picture.
        let share = |wanted: f32, most: f32| {
            let half = most / 2.;
            if most >= MOST || wanted <= half {
                wanted
            } else {
                half + half * (wanted - half) / (MOST - half)
            }
        };
        let through = style.player_clear.unwrap_or(style.clear);
        let clear = [(all.page, style.clear), (all.side, style.clear), (all.player, through)]
            .map(|(ground, wanted)| share(wanted, most(&ground)));
        let veil = 1. - most(&all.window);
        let shares = [clear[0], clear[1], clear[2], 1. - veil];
        for (g, part) in [&mut all.page, &mut all.side, &mut all.player, &mut all.window].into_iter().zip(shares) {
            let under = [g.base, mix(g.base, span[0], part), mix(g.base, span[1], part)];
            for (ink, least) in [
                (&mut g.text, OVER),
                (&mut g.subdued, 4.5),
                (&mut g.faint, 3.),
                (&mut g.accent, 3.),
                (&mut g.error, 3.),
            ] {
                *ink = readable(*ink, &under, least);
            }
        }
        Self { all, clear, veil }
    }
}

/// What a theme allows behind its panels. It is worked out once for a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Limits {
    window: RgbColor,
    glow: RgbColor,
    reach: u32,
    veil: f32,
    /// Of the page, the library and the player, and how much of the light is seen through them.
    grounds: [(Ground, f32); 3],
    /// The bar of the player has no ground that could keep some of the light away.
    bare: bool,
    /// How strong the scheme wants the light of a song.
    light: f32,
}

impl Limits {
    pub fn new(style: &Style, all: &Resolved, light: Option<f32>) -> Self {
        let end = |dark: bool| if dark { RgbColor::new(255, 255, 255) } else { RgbColor::new(0, 0, 0) };
        let window = &all.window;
        let mut grounds = vec![all.page];
        // The other two are only panels of their own with some styles. Otherwise the veil of the window covers them.
        if style.sidebar != Sidebar::Open {
            grounds.push(all.side);
        }
        if style.player != PlayerBar::Full {
            grounds.push(all.player);
        }
        let least =
            grounds.iter().map(|g| reach(g.base, end(g.dark), style.clear, &[g.text, g.subdued])).fold(1., f32::min);
        let far = mix(window.base, end(window.dark), least);
        let veil = (0..20).map(|n| n as f32 / 20.).find(|&part| {
            let seen = mix(far, window.base, part);
            [window.subdued, window.text].iter().all(|&ink| contrast(ink, seen) >= 4.5)
        });
        let (open, bare) = (style.sidebar == Sidebar::Open, style.player == PlayerBar::Full);
        let through = style.player_clear.unwrap_or(style.clear);
        Self {
            window: window.base,
            glow: all.glow,
            reach: (least * 100.) as u32,
            veil: veil.unwrap_or(1.),
            grounds: [
                (all.page, style.clear),
                if open { (all.window, 1.) } else { (all.side, style.clear) },
                if bare { (all.window, 1.) } else { (all.player, through) },
            ],
            bare,
            light: light.unwrap_or(1.),
        }
    }

    /// The cover says which color the light has, and the theme how bright it is. Where text would be hard to read there
    /// is less of it.
    fn shine(&self, cover: RgbColor) -> Shine {
        let color = lamp(cover, self.grounds[0].0.dark);
        let colors = lights(color, is_dark(self.window));
        let fits = |ground: &Ground, clear: f32, reach: f32, usual: RgbColor| {
            let seen = |light: RgbColor, reach: f32| mix(ground.base, mix(self.window, light, reach), clear);
            [(ground.text, 4.5), (ground.subdued, 4.5), (ground.faint, 3.), (ground.accent, 3.)].iter().all(
                |&(ink, least): &(RgbColor, f32)| {
                    // What is hard to read without the light, too, does not have to get better.
                    let least = least.min(contrast(ink, usual) * 0.97);
                    colors.iter().all(|&light| contrast(ink, seen(light, reach)) >= least)
                },
            )
        };
        let most = |all: f32, fits: &dyn Fn(f32) -> bool| {
            (0..=40).rev().map(|n| all * n as f32 / 40.).find(|&part| fits(part)).unwrap_or(0.)
        };
        // The bar of the player lies in the middle of the light. It gets darker, the others get less light.
        let lit = &self.grounds[..if self.bare { 3 } else { 2 }];
        let reach = most(self.light, &|reach| {
            lit.iter().all(|(g, clear)| fits(g, *clear, reach, mix(g.base, self.window, *clear)))
        });
        let (ground, clear) = &self.grounds[2];
        Shine {
            color,
            reach: (reach * 100.) as u32,
            player: most(*clear, &|clear| fits(ground, clear, reach, ground.base)),
        }
    }
}

impl Backdrop {
    pub(super) fn begin(
        &mut self,
        ctx: &mut Context,
        pictures: &mut Pictures,
        app: &App,
        style: &Style,
        limits: &Limits,
        over: Option<f32>,
    ) {
        let picture = match style.backdrop {
            Kind::Plain => return self.clear(),
            Kind::Playing => return self.follow(ctx, pictures, app, limits),
            Kind::Gradient => None,
            Kind::Cover => match cover(app).and_then(|images| images.pick(300)).filter(|url| !url.is_empty()) {
                Some(url) => Some(Arc::from(url)),
                // Between two songs the last one stays.
                None if self.source.as_ref().is_some_and(|s| s.picture.is_some()) => return self.go_on(ctx, pictures),
                None => None,
            },
            Kind::Picture => (!style.picture.is_empty()).then(|| address(&style.picture).into()),
        };
        (self.veil, self.level) = (over.unwrap_or(limits.veil), Slow::at(1.));
        let own = style.backdrop == Kind::Picture && picture.is_some();
        let source = Source {
            blur: if picture.is_some() { (style.blur * 100.).round() as u32 } else { 0 },
            picture,
            window: limits.window,
            glow: limits.glow,
            reach: if own { 100 } else { limits.reach },
            song: false,
            own,
        };
        self.make(source);
        self.go_on(ctx, pictures);
    }

    /// The light of the playing song.
    fn follow(&mut self, ctx: &mut Context, pictures: &mut Pictures, app: &App, limits: &Limits) {
        let on = limits.light > 0. && app.player.playing.is_some();
        if !on && self.source.is_none() {
            return;
        }
        // Nothing moves in a window that nobody uses.
        let calm = ctx.theme.reduce_motion;
        ctx.theme.reduce_motion |= !ctx.input.focused;
        if on {
            // Until the cover of the next song is there the light stays as it is.
            if let Some(cover) = cover(app).and_then(|images| pictures.color(images)) {
                if self.shine.as_ref().is_none_or(|(of, by, _)| *of != cover || by != limits) {
                    self.shine = Some((cover, *limits, limits.shine(cover)));
                }
            }
            if let Some((.., shine)) = self.shine {
                self.veil = 0.;
                if self.source.is_none() {
                    (self.level, self.player) = (Slow::at(1.), Slow::at(shine.player));
                }
                self.player.go(ctx, shine.player);
                self.make(Source {
                    picture: None,
                    window: limits.window,
                    glow: shine.color,
                    blur: 0,
                    reach: shine.reach,
                    song: true,
                    own: false,
                });
            }
        }
        if self.source.is_some() {
            self.go_on(ctx, pictures);
            self.level.go(ctx, if on { 1. } else { 0. });
        }
        if !on && self.level.now <= 0. {
            self.clear();
        }
        ctx.theme.reduce_motion = calm;
    }

    fn make(&mut self, source: Source) {
        if self.source.as_ref() != Some(&source) {
            self.waiting = source.picture.clone().map(|url| PictureRequest { url, px: size(source.blur), high: false });
            self.job = source.picture.is_none().then(|| {
                let source = source.clone();
                Job::start(move || Some((gradient(&source), None)))
            });
            self.source = Some(source);
        }
    }

    fn go_on(&mut self, ctx: &mut Context, pictures: &mut Pictures) {
        if let (Some(request), Some(source)) = (&self.waiting, &self.source) {
            if let Some(answer) = pictures.pixels(request) {
                let source = source.clone();
                self.waiting = None;
                // Without a picture there is still the gradient.
                self.job = Some(Job::start(move || {
                    let made = answer.map_or_else(|| gradient(&source), |picture| blurred(picture, &source));
                    let span = source.own.then(|| span(&made));
                    Some((made, span))
                }));
            }
        }
        match self.job.as_mut().map(Job::poll) {
            Some(Progress::Done((p, span))) => {
                (self.job, self.span) = (None, span);
                let image = ctx.add_image(p.width, p.height, p.rgba);
                let before = std::mem::replace(&mut self.made, self.source.clone());
                if self.made.as_ref().zip(before).is_some_and(|(now, before)| now.is_another_step_of(&before)) {
                    // A slider is being moved. A fade for each of its steps would be a flicker.
                    self.gone.extend(self.images[0].replace(image));
                    return ctx.request_repaint();
                }
                self.gone.extend(self.images[1].take());
                self.images[1] = self.images[0].replace(image);
                self.tops = [self.source.as_ref().filter(|s| s.song).map(|s| s.window), self.tops[0]];
                // The fade of a new texture begins at nothing.
                self.seen = Slow::at(0.);
            }
            Some(Progress::Busy) => ctx.request_repaint_after(std::time::Duration::from_millis(16)),
            Some(Progress::Lost) => self.job = None,
            None => {}
        }
        if self.images[0].is_some() && self.seen.go(ctx, 1.) >= 1. {
            if let Some(old) = self.images[1].take() {
                self.gone.push(old);
            }
        }
    }

    pub fn clear(&mut self) {
        if self.source.is_none() {
            return;
        }
        let mut gone = std::mem::take(&mut self.gone);
        gone.extend(self.images.iter_mut().filter_map(Option::take));
        *self = Self { gone, ..Self::default() };
    }

    pub fn let_go(&mut self, ctx: &mut Context) {
        self.gone.drain(..).for_each(|image| ctx.remove_image(image));
    }

    /// The window went to the tray, and the graphics card has been emptied.
    pub fn forget(&mut self) {
        *self = Self { span: self.span, ..Self::default() };
    }

    /// Waits for the texture. Only the lab and the tests may do that.
    pub fn finish(&mut self) {
        if let Some(job) = &mut self.job {
            job.finish();
        }
    }

    pub fn is_on(&self) -> bool {
        self.images[0].is_some()
    }

    /// The part of the texture that belongs behind `area` of the window.
    fn part(&self, p: &mut Painter, screen: Rect, area: Rect, corner: Corner, opacity: f32) {
        // Light has no shape that a narrow window could spoil. It is always as wide and as high as the window.
        let song = self.source.as_ref().is_some_and(|s| s.song);
        let shape = if song { screen.width() / screen.height() } else { SHAPE.0 as f32 / SHAPE.1 as f32 };
        let whole = vec2(screen.width().max(screen.height() * shape), screen.height().max(screen.width() / shape));
        let from = screen.center() - whole / 2.;
        let at = |p: Vec2| vec2((p.x - from.x) / whole.x, (p.y - from.y) / whole.y);
        let uv = Rect { min: at(area.min), max: at(area.max) };
        let old = self.images[1].filter(|_| self.seen.now < 1.);
        let clip = p.clip;
        // Above the light there is only the color of the window. It stays while the light changes, so nothing has to be
        // drawn again there.
        let top = self.tops[0].filter(|top| self.seen.now >= 1. || old.is_some() && self.tops[1] == Some(*top));
        if let Some(top) = top {
            // Whole pixels at every scale that is a multiple of 25 %.
            let low = screen.min.y + (screen.height() * LOW / 4.).floor() * 4.;
            p.clip = clip.intersect(Rect { max: vec2(screen.max.x, low), ..screen });
            p.fill(area, corner, c(top).alpha(opacity));
            p.clip = clip.intersect(Rect { min: vec2(screen.min.x, low), ..screen });
        }
        for (image, seen) in [(old, 1.), (self.images[0], self.seen.now)] {
            if let Some(image) = image {
                p.image(area, corner, image, uv, Color::WHITE.alpha(seen * opacity));
            }
        }
        p.clip = clip;
    }

    pub fn window(&self, p: &mut Painter, screen: Rect, color: Color) {
        p.fill(screen, 0., color);
        if self.is_on() {
            self.part(p, screen, screen, Corner::Circular(0.), self.level.now);
            p.fill(screen, 0., color.alpha(self.veil));
        }
    }

    /// A ground of the present region over `area`, which hides whatever was drawn there before.
    pub fn ground(&self, ui: &mut Ui, area: Rect, corner: Corner, clear: f32, opacity: f32) {
        let screen = ui.ctx.screen;
        let mut p = ui.painter();
        let mut clear = clear * self.level.now;
        if self.source.as_ref().is_some_and(|s| s.song) && region() == Region::Player {
            clear = clear.min(self.player.now * self.level.now);
        }
        if !self.is_on() || clear <= 0. {
            return p.fill(area, corner, DARK.base.alpha(opacity));
        }
        if self.seen.now < 1. && self.images[1].is_none() {
            p.fill(area, corner, DARK.base.alpha(opacity));
        }
        self.part(&mut p, screen, area, corner, opacity);
        p.fill(area, corner, DARK.base.alpha((1. - clear) * opacity));
    }
}

/// The picture service reads files by their address.
fn address(path: &str) -> String {
    let mut out = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for byte in path.replace('\\', "/").bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

fn cover(app: &App) -> Option<&ImageSet> {
    match &app.player.playing.as_ref()?.item {
        PlaylistItemContent::Track(track) => Some(&track.images),
        PlaylistItemContent::Episode(episode) => Some(&episode.images),
    }
}

/// A light in the color of a cover: strong enough to be seen beside a dark cover, and never as loud as a bright one.
fn lamp(cover: RgbColor, dark: bool) -> RgbColor {
    let [h, s, _] = hsv(cover);
    // A cover without color gives a weak light. A white one would look like fog.
    let color = (s / 0.35).min(1.);
    from_hsv(if dark {
        [h, (s * 1.1).min(0.68), 0.46 + 0.38 * color]
    } else {
        [h, (s * 0.7).min(0.4), 0.8 + 0.12 * color]
    })
}

/// A blurred picture needs few pixels.
fn size(blur: u32) -> (u32, u32) {
    let less = 1. + blur as f32 * 0.14;
    ((SHAPE.0 as f32 / less) as u32, (SHAPE.1 as f32 / less) as u32)
}

fn blurred(mut p: Picture, source: &Source) -> Picture {
    let (w, h) = (p.width as usize, p.height as usize);
    if p.rgba.len() != w * h * 4 || w == 0 || h == 0 {
        return gradient(source);
    }
    let radius = (w as f32 * source.blur as f32 * 0.0007).round() as usize;
    if radius > 0 {
        // Three boxes in a row look like a Gaussian blur.
        for _ in 0..3 {
            line_blur(&mut p.rgba, (w, 4), (h, w * 4), radius);
            line_blur(&mut p.rgba, (h, w * 4), (w, 4), radius);
        }
    }
    let part = source.reach as f32 / 100.;
    for pixel in p.rgba.as_chunks_mut::<4>().0 {
        let c = mix(source.window, vivid([pixel[0], pixel[1], pixel[2]]), part);
        *pixel = [c.r, c.g, c.b, 255];
    }
    p
}

fn span(p: &Picture) -> Span {
    let pixels = p.rgba.as_chunks::<4>().0;
    let black = RgbColor::new(0, 0, 0);
    let some = pixels.iter().step_by((pixels.len() / 4096).max(1)).map(|c| RgbColor::new(c[0], c[1], c[2]));
    let mut some: Vec<_> = some.map(|c| (contrast(c, black), c)).collect();
    some.sort_by(|a, b| a.0.total_cmp(&b.0));
    let few = some.len() / 100;
    match (some.get(few), some.iter().nth_back(few)) {
        (Some(dark), Some(light)) => [dark.1, light.1],
        _ => [black; 2],
    }
}

/// Blurring mixes the colors of a picture to a grey. This brings some of them back.
fn vivid(rgb: [u8; 3]) -> RgbColor {
    let [r, g, b] = rgb.map(f32::from);
    let grey = 0.3 * r + 0.59 * g + 0.11 * b;
    let more = |c: f32| (grey + (c - grey) * 1.6).round().clamp(0., 255.) as u8;
    RgbColor::new(more(r), more(g), more(b))
}

/// Averages along lines of `count` pixels that are `step` bytes apart. There are `lines` of them, `next` bytes apart.
fn line_blur(rgba: &mut [u8], (count, step): (usize, usize), (lines, next): (usize, usize), radius: usize) {
    let radius = radius.min(count - 1);
    let width = (2 * radius + 1) as u32;
    let mut out = vec![0u8; count];
    for line in 0..lines {
        for channel in 0..3 {
            let at = |i: usize| line * next + i * step + channel;
            // Beyond its ends the line goes on with its last pixel.
            let read = |i: isize| u32::from(rgba[at(i.clamp(0, count as isize - 1) as usize)]);
            let mut sum: u32 = (0..width as isize).map(|i| read(i - radius as isize)).sum();
            for (i, out) in out.iter_mut().enumerate() {
                *out = ((sum + width / 2) / width) as u8;
                sum = sum + read(i as isize + radius as isize + 1) - read(i as isize - radius as isize);
            }
            for (i, value) in out.iter().enumerate() {
                rgba[at(i)] = *value;
            }
        }
    }
}

/// One light at the lower edge. Places and sizes are parts of the window.
struct Glow {
    center: [f32; 2],
    size: [f32; 2],
    strength: f32,
    /// Beside the color of the last one: the step on the color wheel, the saturation and the value.
    color: [f32; 3],
}

/// How far down in the window [`LIGHTS`] begin.
const LOW: f32 = 0.55;

/// The near one is small and bright. It lies over the others.
const LIGHTS: [Glow; 3] = [
    Glow { center: [0.90, 1.067], size: [0.55, 0.352], strength: 0.63, color: [0.07, 1., 0.67] },
    Glow { center: [0.208, 1.067], size: [0.77, 0.51], strength: 0.72, color: [0., 1.1, 0.74] },
    Glow { center: [0.031, 1.], size: [0.25, 0.217], strength: 0.55, color: [0., 1., 1.] },
];

/// The colors of [`LIGHTS`] for one lamp.
fn lights(lamp: RgbColor, dark: bool) -> [RgbColor; 3] {
    let [h, s, v] = hsv(lamp);
    LIGHTS.map(|Glow { color: [turn, more, value], .. }| {
        // On a light ground a darker light would be a shadow.
        from_hsv([(h + turn).fract(), (s * more).min(1.), if dark { v * value } else { v }])
    })
}

/// Light from below, most of it on the left. In the middle of the window there is nothing of it left.
fn song(source: &Source) -> Picture {
    let (width, height) = (SHAPE.0 / 12, SHAPE.1 / 12);
    let colors = lights(source.glow, is_dark(source.window));
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let at = [(x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32];
            let window = [source.window.r, source.window.g, source.window.b].map(f32::from);
            let mut c = window;
            for (Glow { center, size, strength, .. }, light) in LIGHTS.iter().zip(colors) {
                let away = ((at[0] - center[0]) / size[0]).hypot((at[1] - center[1]) / size[1]).min(1.);
                let near = 1. - away;
                let part = strength * near * near * (3. - 2. * near);
                for (c, light) in c.iter_mut().zip([light.r, light.g, light.b]) {
                    *c += (f32::from(light) - *c) * part;
                }
            }
            // All three together stay within the reach.
            let part = source.reach as f32 / 100.;
            rgba.extend([0, 1, 2].map(|i| (window[i] + (c[i] - window[i]) * part).round() as u8));
            rgba.push(255);
        }
    }
    Picture::new(width, height, rgba)
}

/// Light from below on the left, and a little from above on the right.
fn gradient(source: &Source) -> Picture {
    if source.song {
        return song(source);
    }
    let (width, height) = (SHAPE.0 / 12, SHAPE.1 / 12);
    let part = source.reach as f32 / 100.;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let light = |cu: f32, cv: f32, size: f32| {
                let d = ((u - cu).hypot((v - cv) * 0.7) / size).min(1.);
                (1. - d * d).powi(2)
            };
            let shine = (light(0.1, 1.15, 1.05) + 0.6 * light(1.05, -0.1, 0.75)).min(1.);
            let c = mix(source.window, source.glow, shine * part);
            rgba.extend([c.r, c.g, c.b, 255]);
        }
    }
    Picture::new(width, height, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_color_moves_sixty_times_a_second_and_arrives() {
        let mut ctx = Context::new();
        let mut slow = Slow::at(0.);
        let (mut steps, mut last) = (0, 0.);
        for i in 0..240 {
            ctx.begin_frame(vec2(800., 600.), 1., f64::from(i) / 240., &[]);
            let now = slow.go(&mut ctx, 1.);
            assert!(now >= last && now - last < 0.06, "{last} to {now}");
            assert!(!ctx.wants_repaint() && ctx.repaint_deadline().is_some() == (now < 1.), "{i}");
            (steps, last) = (steps + i32::from(now != last), now);
        }
        assert!(last == 1. && (38..=43).contains(&steps), "{steps}");
        ctx.theme.reduce_motion = true;
        assert_eq!(slow.go(&mut ctx, 0.), 0.);
    }

    use gravify_state::theme::built_in;

    fn source(theme: &str, scheme: usize) -> (Source, Resolved, f32) {
        let theme = built_in().iter().find(|t| t.id == theme).unwrap();
        let all = theme.schemes[scheme].colors.resolve(None);
        let mut backdrop = Backdrop::default();
        let (mut ctx, mut pictures) = (Context::new(), Pictures::default());
        ctx.begin_frame(vec2(800., 600.), 1., 0., &[]);
        let limits = Limits::new(&theme.style, &all, None);
        backdrop.begin(&mut ctx, &mut pictures, &App::new(1440, &Default::default()), &theme.style, &limits, None);
        (backdrop.source.clone().unwrap(), all, theme.style.clear)
    }

    #[test]
    fn no_picture_behind_a_panel_makes_text_hard_to_read() {
        for (theme, scheme) in [("haze", 0), ("haze", 1), ("starry-night", 2), ("ember", 0)] {
            let (source, all, clear) = source(theme, scheme);
            for color in [0, 255, 128] {
                let p = Picture::new(40, 25, vec![color; 40 * 25 * 4]);
                let out = blurred(p, &source);
                let seen = RgbColor::new(out.rgba[0], out.rgba[1], out.rgba[2]);
                for ground in [all.page, all.side] {
                    let on = mix(ground.base, seen, clear);
                    let has = contrast(ground.subdued, on);
                    assert!(has >= 4.4, "{theme}: {has:.2} on {color}");
                }
            }
        }
    }

    const COVERS: [u32; 10] =
        [0xffffff, 0x000000, 0xffee00, 0x00ffcc, 0x0000ff, 0xff0000, 0xffc0e0, 0x101820, 0x7f7f7f, 0x4a6fc0];

    #[test]
    fn text_stays_readable_in_the_light_of_every_cover() {
        for theme in ["gravify", "ember", "paper", "starry-night"] {
            let theme = built_in().iter().find(|t| t.id == theme).unwrap();
            // As the theme is, and with all that could make it hard: open panels and no ground below the player.
            let mut hard = theme.style.clone();
            (hard.clear, hard.player_clear, hard.sidebar, hard.player) = (0.9, None, Sidebar::Open, PlayerBar::Full);
            for style in [&theme.style, &hard] {
                for scheme in &theme.schemes {
                    let all = scheme.colors.resolve(None);
                    let limits = Limits::new(style, &all, None);
                    for cover in COVERS.map(RgbColor::from_u32) {
                        let shine = limits.shine(cover);
                        let source = Source {
                            picture: None,
                            window: limits.window,
                            glow: shine.color,
                            blur: 0,
                            reach: shine.reach,
                            song: true,
                            own: false,
                        };
                        let light = gradient(&source);
                        let clear =
                            [limits.grounds[0].1, limits.grounds[1].1, if limits.bare { 1. } else { shine.player }];
                        for (pixel, ((ground, _), clear)) in light
                            .rgba
                            .chunks(4)
                            .step_by(7)
                            .flat_map(|p| limits.grounds.iter().zip(clear).map(move |g| (p, g)))
                        {
                            let on = mix(ground.base, RgbColor::new(pixel[0], pixel[1], pixel[2]), clear);
                            let without = mix(ground.base, limits.window, clear);
                            let inks =
                                [(ground.text, 4.4), (ground.subdued, 4.4), (ground.accent, 2.9), (ground.faint, 2.9)];
                            for (ink, least) in inks {
                                let least = if theme.id == "gravify" && style == &theme.style {
                                    least
                                } else {
                                    f32::min(least, contrast(ink, without) * 0.95)
                                };
                                let has = contrast(ink, on);
                                assert!(has >= least, "{} {}: {has:.2} with {cover:?}", theme.id, scheme.name);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_light_ends_before_the_middle_of_the_window() {
        let theme = built_in().iter().find(|t| t.id == "gravify").unwrap();
        let limits = Limits::new(&theme.style, &theme.schemes[0].colors.resolve(None), None);
        let shine = limits.shine(RgbColor::from_u32(0x4a6fc0));
        assert!(shine.reach > 90, "a blue cover may be seen: {shine:?}");
        let window = limits.window;
        let p = gradient(&Source {
            picture: None,
            window,
            glow: shine.color,
            blur: 0,
            reach: shine.reach,
            song: true,
            own: false,
        });
        let row = |y: u32| (0..p.width).map(move |x| ((y * p.width + x) * 4) as usize).map(|i| &p.rgba[i..i + 3]);
        // A smooth texture takes something from the next row, so that one is dark too.
        let above = (p.height as f32 * LOW) as u32 + 1;
        assert!((0..above).flat_map(row).all(|c| c == [window.r, window.g, window.b]));
        let last: Vec<u32> = row(p.height - 1).map(|c| c.iter().map(|c| u32::from(*c)).sum()).collect();
        let dark = u32::from(window.r) + u32::from(window.g) + u32::from(window.b);
        let [left, right] = [&last[..40], &last[120..]].map(|part| part.iter().sum::<u32>() - 40 * dark);
        assert!(left * 2 > right * 3, "most of it is on the left: {left} and {right}");
    }

    /// A pastel picture such as people take, and the ends of what there can be.
    fn pictures() -> [Picture; 4] {
        let of = |f: &dyn Fn(f32) -> [u8; 3]| {
            let pixel = |i: u32| {
                let [r, g, b] = f(((i % 92) as f32 / 46. - 1.).hypot(((i / 92) as f32 / 26. - 1.) * 0.6).min(1.));
                [r, g, b, 255]
            };
            Picture::new(92, 52, (0..92 * 52).flat_map(pixel).collect())
        };
        let way = |from: u8, to: u8, part: f32| (f32::from(from) + (f32::from(to) - f32::from(from)) * part) as u8;
        [
            of(&|away| [255, way(145, 245, away), way(184, 240, away)]),
            of(&|_| [255; 3]),
            of(&|_| [0; 3]),
            of(&|away| [way(0, 255, away); 3]),
        ]
    }

    #[test]
    fn more_of_an_own_picture_is_seen_with_every_step_and_text_stays_readable() {
        for theme in built_in() {
            for scheme in &theme.schemes {
                let all = scheme.colors.resolve(None);
                for (n, picture) in pictures().iter().enumerate() {
                    let span = span(picture);
                    let mut last = [0.; 3];
                    for step in 1..=9 {
                        let mut style = theme.style.clone();
                        (style.clear, style.player_clear) = (step as f32 / 10., None);
                        let Over { all: over, clear, veil } = Over::new(&style, all, span);
                        let at = format!("{} {}, picture {n}, {step}0 %: {clear:?}", theme.id, scheme.name);
                        assert!(clear[0] > last[0] + 0.01, "{at} after {last:?}");
                        assert!(clear.iter().zip(last).all(|(now, last)| *now > last), "{at} after {last:?}");
                        last = clear;
                        let grounds = [(over.page, clear[0]), (over.side, clear[1]), (over.player, clear[2])];
                        for (g, part) in grounds.into_iter().chain([(over.window, 1. - veil)]) {
                            for seen in span.map(|c| mix(g.base, c, part)) {
                                let has = [(g.text, 4.5), (g.subdued, 4.5), (g.accent, 3.), (g.faint, 3.)];
                                let bad = has.iter().find(|(ink, least)| contrast(*ink, seen) < least * 0.97);
                                assert!(bad.is_none(), "{at}: {bad:?} on {seen:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// Moving "See-through panels" does not touch an own picture, and a step of "Blur" takes its place at once.
    #[test]
    fn a_slider_makes_no_fade_for_each_of_its_steps() {
        let mut ctx = Context::new();
        let (mut backdrop, mut pictures) = (Backdrop::default(), Pictures::default());
        let app = App::new(1440, &Default::default());
        let mut theme = built_in().iter().find(|t| t.id == "haze").unwrap().clone();
        theme.style.backdrop = Kind::Gradient;
        let all = theme.schemes[0].colors.resolve(None);
        let mut time = 0.;
        let mut frame = |backdrop: &mut Backdrop, style: &Style, later: f64| {
            time += later;
            ctx.begin_frame(vec2(800., 600.), 1., time, &[]);
            backdrop.begin(&mut ctx, &mut pictures, &app, style, &Limits::new(style, &all, None), None);
            backdrop.finish();
            backdrop.begin(&mut ctx, &mut pictures, &app, style, &Limits::new(style, &all, None), None);
        };
        frame(&mut backdrop, &theme.style, 0.);
        frame(&mut backdrop, &theme.style, 2.);
        assert!(backdrop.seen.now >= 1.);
        let mut others = 0;
        for step in 3..=9 {
            theme.style.clear = step as f32 / 10.;
            let before = backdrop.source.clone();
            frame(&mut backdrop, &theme.style, 0.02);
            others += usize::from(backdrop.source != before);
            assert!(backdrop.seen.now >= 1. && backdrop.images[1].is_none(), "it fades in again at {step}0 %");
        }
        assert!(others > 2, "{others}");

        (theme.style.backdrop, theme.style.picture) = (Kind::Picture, "C:/a.png".into());
        frame(&mut backdrop, &theme.style, 0.02);
        let source = backdrop.source.clone();
        theme.style.clear = 0.1;
        frame(&mut backdrop, &theme.style, 0.02);
        assert_eq!(backdrop.source, source);
    }

    #[test]
    fn a_light_picture_behind_light_panels_is_seen_as_far_as_the_slider_says() {
        let paper = built_in().iter().find(|t| t.id == "paper").unwrap();
        let mut style = paper.style.clone();
        (style.clear, style.player_clear) = (0.9, None);
        let over = Over::new(&style, paper.schemes[0].colors.resolve(None), span(&pictures()[0]));
        assert_eq!(over.clear, [0.9; 3]);
    }

    #[test]
    fn a_path_becomes_an_address() {
        assert_eq!(address("C:\\My Pictures\\Zoë.png"), "file:///C:/My%20Pictures/Zo%C3%AB.png");
        assert_eq!(address("/home/me/a#b.jpg"), "file:///home/me/a%23b.jpg");
    }

    #[test]
    fn blurring_keeps_the_size_and_smooths_an_edge() {
        let mut rgba = Vec::new();
        for _ in 0..25 {
            for x in 0..40 {
                rgba.extend([if x < 20 { 0 } else { 255 }; 4]);
            }
        }
        let mut s = source("haze", 0).0;
        (s.reach, s.blur) = (100, 100);
        let out = blurred(Picture::new(40, 25, rgba), &s);
        assert_eq!((out.width, out.height, out.rgba.len()), (40, 25, 4000));
        let line: Vec<u8> = (0..40).map(|x| out.rgba[12 * 160 + x * 4]).collect();
        assert!(line.windows(2).all(|w| w[0] <= w[1]));
        assert!(line[0] < 10 && line[39] > 245 && (90..170).contains(&line[20]), "{line:?}");
    }
}
