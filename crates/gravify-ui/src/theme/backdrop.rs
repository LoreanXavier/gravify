//! What is behind the panels: a gradient, light in the color of the song, the playing cover or a picture of the user. It becomes one small blurred
//! texture on a thread of its own. The window and each panel draw their part of it, so nothing is blurred in a frame.

use super::film::{Film, Measured, News, Next, Readers, Told, Wish};
use super::slot::region;
use super::Region;
use crate::job::{Job, Progress};
use crate::motion::{Curve, BACKDROP_MS, BACKDROP_STEP};
use crate::pictures::Pictures;
use crate::theme::{c, from_hsv, hsv, DARK};
use gravify_model::{ImageSet, PlaylistItemContent, RgbColor};
use gravify_state::pictures::OpenPicture;
use gravify_state::theme::{
    contrast, is_dark, mix, readable, Backdrop as Kind, Ground, PictureMoves, PictureSize, PlayerBar, Resolved,
    Sidebar, Style,
};
use gravify_state::{App, Picture, PictureRequest};
use rust_glass::prelude::*;
use rust_glass::Painter;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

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
    /// It may move when it can.
    moves: bool,
}

impl Source {
    /// The same picture, only more or less blurred or strong.
    fn is_another_step_of(&self, other: &Source) -> bool {
        // The color of the window is only seen where an own picture is transparent.
        let window = if self.own { self.window } else { other.window };
        !self.song && *self == Source { blur: self.blur, reach: self.reach, window, ..other.clone() }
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
            ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.001)));
        }
        self.now
    }
}

/// A texture, and what has to be known to draw it when it is a picture of the user.
#[derive(Clone, Copy)]
struct Texture {
    image: ImageId,
    own: Option<Own>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Own {
    /// Width by height.
    pub shape: f32,
    /// What the window has beside the left, the right, the upper and the lower edge of it.
    pub edges: [RgbColor; 4],
    /// So much of its width goes over into that color. A picture that is not blurred ends at its edge.
    soft: f32,
}

/// What the editor has to know about the picture of the user.
pub(crate) struct About {
    pub own: Own,
    /// There is more than one frame, so it could move.
    pub moves: bool,
    mean: RgbColor,
    small: Option<Picture>,
    image: Option<ImageId>,
}

#[derive(Default)]
pub(crate) struct Backdrop {
    /// Reads a picture of the user. Without it there is none.
    pub open: Option<OpenPicture>,
    readers: Readers,
    film: Option<Film>,
    /// See [`Self::finish`]: time stands still there while a frame is made.
    untimed: bool,
    /// When the next frame of it is shown. Nothing before its first one is there.
    due: Option<f64>,
    /// The next frame was looked for before it was there.
    late: bool,
    /// Of the last one that moved, which may come back with other settings.
    known: Option<Measured>,
    pub about: Option<About>,
    /// The picture of the user cannot be read.
    pub failed: bool,
    /// Somebody looks at the main window, and something of what is behind its panels is seen.
    pub watched: bool,
    /// From filling the window, 0, to being seen as a whole, 1.
    whole: Slow,
    at: [f32; 2],
    source: Option<Source>,
    waiting: Option<PictureRequest>,
    job: Option<Job<Picture>>,
    /// Of the present texture, when it is a picture of the user.
    pub(super) span: Option<Span>,
    /// What the present texture was made from.
    made: Option<Source>,
    /// The present texture, and the one before it while they change places.
    images: [Option<Texture>; 2],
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
    /// The page lets less of it through than it could.
    pub dimmed: bool,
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
        let (veil, dimmed) = (1. - most(&all.window), most(&all.page) < MOST);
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
        Self { all, clear, veil, dimmed }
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
            Kind::Picture => (!style.picture.is_empty()).then(|| style.picture.as_str().into()),
        };
        (self.veil, self.level) = (over.unwrap_or(limits.veil), Slow::at(1.));
        let own = style.backdrop == Kind::Picture && picture.is_some();
        if own {
            let whole = if style.picture_size == PictureSize::Whole { 1. } else { 0. };
            // Another picture begins as it should be.
            if self.about.is_none() {
                self.whole = Slow::at(whole);
            }
            self.whole.go(ctx, whole);
            self.at = style.picture_at;
        }
        let source = Source {
            blur: if picture.is_some() { (style.blur * 100.).round() as u32 } else { 0 },
            picture,
            window: limits.window,
            glow: limits.glow,
            reach: if own { 100 } else { limits.reach },
            song: false,
            own,
            moves: own && style.picture_moves != PictureMoves::Still && !ctx.theme.reduce_motion,
        };
        self.make(ctx, source);
        self.go_on(ctx, pictures);
        if own {
            self.watch(ctx, if style.picture_moves == PictureMoves::Slow { 2. } else { 1. });
        }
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
                self.make(
                    ctx,
                    Source {
                        picture: None,
                        window: limits.window,
                        glow: shine.color,
                        blur: 0,
                        reach: shine.reach,
                        song: true,
                        own: false,
                        moves: false,
                    },
                );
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

    fn make(&mut self, ctx: &Context, source: Source) {
        if self.source.as_ref() == Some(&source) {
            return;
        }
        (self.film, self.due, self.waiting, self.job, self.failed) = (None, None, None, None, false);
        match source.picture.clone() {
            Some(path) if source.own => {
                let wish = Wish { path, blur: source.blur, window: source.window, moves: source.moves };
                let known = self.known.clone();
                self.film = self.open.map(|open| Film::start(&self.readers, open, wish, known, ctx.waker()));
                if self.film.is_none() {
                    self.fail(&source);
                }
            }
            Some(url) => self.waiting = Some(PictureRequest { url, px: size(source.blur), high: false }),
            None => self.draw_gradient(&source),
        }
        self.source = Some(source);
    }

    fn draw_gradient(&mut self, source: &Source) {
        let source = source.clone();
        self.job = Some(Job::start(move || Some(gradient(&source))));
    }

    /// A picture of the user cannot be read. There is still the gradient.
    fn fail(&mut self, source: &Source) {
        (self.failed, self.span) = (true, None);
        self.forget_about();
        self.draw_gradient(source);
    }

    fn forget_about(&mut self) {
        self.gone.extend(self.about.take().and_then(|about| about.image));
    }

    /// The picture of the user: its first frame, and the next ones when their time has come.
    fn watch(&mut self, ctx: &mut Context, slow: f64) {
        loop {
            let Some(film) = &self.film else { return };
            if let Some(due) = self.due {
                if !self.watched {
                    return;
                }
                if ctx.time < due {
                    return ctx.request_repaint_after(Duration::from_secs_f64(due - ctx.time));
                }
            }
            match film.news() {
                News::Told(Told::First(first)) => {
                    let Some(source) = self.source.clone() else { return };
                    let soft = source.blur as f32 * 0.0014;
                    let own = Own { shape: first.shape, edges: first.edges, soft };
                    self.forget_about();
                    self.about = Some(About {
                        own,
                        moves: first.moves,
                        mean: first.mean,
                        small: Some(first.small),
                        image: None,
                    });
                    self.span = Some(first.span);
                    let Picture { width, height, rgba, .. } = first.picture;
                    let image = if first.moves && source.moves {
                        ctx.upload_rgba(None, width, height, rgba)
                    } else {
                        ctx.add_image(width, height, rgba)
                    };
                    self.show(ctx, Texture { image, own: Some(own) });
                    if first.moves && source.moves {
                        self.due = Some(ctx.time + first.stands.as_secs_f64() * slow);
                    }
                }
                News::Told(Told::Next(next)) => {
                    let Next { picture, stands, took, known } = *next;
                    if let Some(known) = known {
                        self.span = self.source.as_ref().map(|s| known.span(s.blur));
                        self.known = Some(known).filter(|known| known.all);
                    }
                    if let Some(texture) = self.images[0] {
                        ctx.upload_rgba(Some(texture.image), picture.width, picture.height, picture.rgba);
                    }
                    let took = if self.untimed { 0. } else { took.as_secs_f64() * 1.1 };
                    let stands = (stands.as_secs_f64() * slow).max(took);
                    let late = std::mem::take(&mut self.late);
                    self.due = Some(next_due(self.due.filter(|_| !late), ctx.time, stands));
                }
                News::Told(Told::Changed) => {
                    (self.source, self.film) = (None, None);
                    return ctx.request_repaint();
                }
                News::Later => {
                    self.late = true;
                    // Without a window nobody can be woken.
                    if ctx.waker().is_none() {
                        ctx.request_repaint_after(Duration::from_millis(16));
                    }
                    return;
                }
                News::Over => {
                    self.film = None;
                    // Otherwise the last frame stays.
                    if let Some(source) = self.source.clone().filter(|_| self.made != self.source) {
                        self.fail(&source);
                        ctx.request_repaint();
                    }
                }
            }
        }
    }

    fn go_on(&mut self, ctx: &mut Context, pictures: &mut Pictures) {
        if let (Some(request), Some(source)) = (&self.waiting, &self.source) {
            if let Some(answer) = pictures.pixels(request) {
                let source = source.clone();
                self.waiting = None;
                // Without a picture there is still the gradient.
                self.job = Some(Job::start(move || {
                    Some(answer.map_or_else(|| gradient(&source), |picture| blurred(picture, &source)))
                }));
            }
        }
        match self.job.as_mut().map(Job::poll) {
            Some(Progress::Done(p)) => {
                (self.job, self.span) = (None, None);
                self.forget_about();
                let image = ctx.add_image(p.width, p.height, p.rgba);
                self.show(ctx, Texture { image, own: None });
            }
            Some(Progress::Busy) => ctx.request_repaint_after(Duration::from_millis(16)),
            Some(Progress::Lost) => self.job = None,
            None => {}
        }
        if self.images[0].is_some() && self.seen.go(ctx, 1.) >= 1. {
            if let Some(old) = self.images[1].take() {
                self.gone.push(old.image);
            }
        }
    }

    /// A new texture takes the place of the present one.
    fn show(&mut self, ctx: &mut Context, new: Texture) {
        let before = std::mem::replace(&mut self.made, self.source.clone());
        let step = self.made.as_ref().zip(before).is_some_and(|(now, before)| now.is_another_step_of(&before));
        // A slider is being moved. A fade for each of its steps would be a flicker.
        if step && self.images[0].is_some_and(|old| old.own.is_some() == new.own.is_some()) {
            self.gone.extend(self.images[0].replace(new).map(|old| old.image));
            return ctx.request_repaint();
        }
        self.gone.extend(self.images[1].take().map(|old| old.image));
        self.images[1] = self.images[0].replace(new);
        self.tops = [self.source.as_ref().filter(|s| s.song).map(|s| s.window), self.tops[0]];
        // The fade of a new texture begins at nothing.
        self.seen = Slow::at(0.);
        self.seen.go(ctx, 1.);
    }

    pub fn clear(&mut self) {
        if self.source.is_none() && self.images[0].is_none() {
            return;
        }
        self.forget_about();
        let mut gone = std::mem::take(&mut self.gone);
        gone.extend(self.images.iter_mut().filter_map(Option::take).map(|old| old.image));
        let (known, readers) = (self.known.take(), self.readers.clone());
        *self = Self { gone, known, readers, open: self.open, ..Self::default() };
    }

    pub fn let_go(&mut self, ctx: &mut Context) {
        self.gone.drain(..).for_each(|image| ctx.remove_image(image));
    }

    /// The window went to the tray, and the graphics card has been emptied.
    pub fn forget(&mut self) {
        let (known, readers) = (self.known.take(), self.readers.clone());
        *self = Self { span: self.span, known, readers, open: self.open, ..Self::default() };
    }

    /// Waits for the texture. Only the lab and the tests may do that.
    pub fn finish(&mut self) {
        if let Some(job) = &mut self.job {
            job.finish();
        }
        self.untimed = true;
        if let Some(film) = &self.film {
            film.finish();
        }
    }

    /// It has asked for the pixels of a picture.
    pub fn waits(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn is_on(&self) -> bool {
        self.images[0].is_some()
    }

    /// The picture as it is in its file, for the editor.
    pub fn small(&mut self, ctx: &mut Context) -> Option<ImageId> {
        let about = self.about.as_mut()?;
        if let Some(Picture { width, height, rgba, .. }) = about.small.take() {
            about.image = Some(ctx.add_image(width, height, rgba));
        }
        about.image
    }

    /// Whether the picture of the user is a dark one.
    pub fn is_dark(&self) -> Option<bool> {
        self.about.as_ref().map(|about| is_dark(about.mean))
    }

    /// Where the whole of an own picture would be.
    fn place(&self, shape: f32, screen: Rect) -> Rect {
        let (wide, high) = (screen.width(), screen.height());
        let (fills, fits) = (high.max(wide / shape), high.min(wide / shape));
        let high = fills + (fits - fills) * self.whole.now;
        let size = vec2(high * shape, high);
        let left = screen.size() - size;
        Rect::from_min_size(screen.min + vec2(left.x * self.at[0], left.y * self.at[1]), size)
    }

    /// What an own picture leaves over of the window has the color of its edge.
    fn beside(p: &mut Painter, (own, whole): (Own, Rect), screen: Rect, (area, corner): (Rect, Corner), alpha: f32) {
        let (clip, soft) = (p.clip, own.soft * whole.width());
        for (side, color) in own.edges.map(c).into_iter().enumerate() {
            let across = side < 2;
            let along = |v: Vec2| if across { v.x } else { v.y };
            let (edge, end) = if side % 2 == 0 { (whole.min, screen.min) } else { (whole.max, screen.max) };
            let (edge, end) = (along(edge), along(end));
            if along(whole.size()) > along(screen.size()) || (edge - end).abs() < 0.5 {
                continue;
            }
            let band = |a: f32, b: f32| {
                let (a, b) = (a.min(b), a.max(b));
                let (s, l) = (screen.min, screen.max);
                let (min, max) = if across { (vec2(a, s.y), vec2(b, l.y)) } else { (vec2(s.x, a), vec2(l.x, b)) };
                clip.intersect(Rect { min, max })
            };
            p.clip = band(end, edge);
            p.fill(area, corner, color.alpha(alpha));
            if soft > 0. {
                let inner = edge + soft * (edge - end).signum();
                let at = |v: f32| {
                    let part = (v - along(area.min)) / along(area.size()).max(1.);
                    if across {
                        vec2(part, 0.)
                    } else {
                        vec2(0., part)
                    }
                };
                p.clip = band(edge, inner);
                p.linear_gradient(
                    area,
                    corner,
                    at(edge),
                    at(inner),
                    &[(0., color.alpha(alpha)), (1., color.alpha(0.))],
                );
            }
        }
        p.clip = clip;
    }

    /// The part of the texture that belongs behind `area` of the window.
    fn part(&self, p: &mut Painter, screen: Rect, area: Rect, corner: Corner, opacity: f32) {
        // Light has no shape that a narrow window could spoil. It is always as wide and as high as the window.
        let song = self.source.as_ref().is_some_and(|s| s.song);
        let shape = if song { screen.width() / screen.height() } else { SHAPE.0 as f32 / SHAPE.1 as f32 };
        let whole = vec2(screen.width().max(screen.height() * shape), screen.height().max(screen.width() / shape));
        let usual = Rect::from_center_size(screen.center(), whole);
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
        for (texture, seen) in [(old, 1.), (self.images[0], self.seen.now)] {
            let Some(Texture { image, own }) = texture else { continue };
            let whole = own.map_or(usual, |own| self.place(own.shape, screen));
            let at = |p: Vec2| vec2((p.x - whole.min.x) / whole.width(), (p.y - whole.min.y) / whole.height());
            let uv = Rect { min: at(area.min), max: at(area.max) };
            p.image(area, corner, image, uv, Color::WHITE.alpha(seen * opacity));
            if let Some(own) = own {
                Self::beside(p, (own, whole), screen, (area, corner), seen * opacity);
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

/// The picture behind the song in full screen, where the options of the extras want one. It is made like the one behind
/// the window, and as dark as white text needs it.
#[derive(Default)]
pub(crate) struct Room {
    source: Option<(Arc<str>, u32)>,
    waiting: Option<PictureRequest>,
    job: Option<Job<(Picture, f32, RgbColor)>>,
    /// The present one and the one before it, with how bright they may be.
    images: [Option<(ImageId, f32)>; 2],
    /// The color of the present one, taken together.
    mean: Option<RgbColor>,
    seen: Slow,
}

impl Room {
    /// `blur` is in percent. The last picture stays until the next one is there.
    pub fn begin(&mut self, ctx: &mut Context, pictures: &mut Pictures, url: &str, blur: u32, busy: bool) {
        if self.source.as_ref().is_none_or(|(now, by)| **now != *url || *by != blur) {
            let url: Arc<str> = url.into();
            self.waiting = Some(PictureRequest { url: url.clone(), px: size(blur), high: false });
            (self.source, self.job) = (Some((url, blur)), None);
        }
        // Only one picture at a time comes as pixels.
        if let Some(answer) = self.waiting.as_ref().filter(|_| !busy).and_then(|request| pictures.pixels(request)) {
            self.waiting = None;
            self.job = answer.map(|picture| Job::start(move || darkened(picture, blur)));
        }
        if self.waiting.is_some() && busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        match self.job.as_mut().map(Job::poll) {
            Some(Progress::Done((p, bright, mean))) => {
                self.job = None;
                if let Some((old, _)) = self.images[1].take() {
                    ctx.remove_image(old);
                }
                self.images[1] = self.images[0].replace((ctx.add_image(p.width, p.height, p.rgba), bright));
                (self.mean, self.seen) = (Some(mean), Slow::at(0.));
            }
            Some(Progress::Busy) => ctx.request_repaint_after(std::time::Duration::from_millis(16)),
            Some(Progress::Lost) => self.job = None,
            None => {}
        }
        if self.images[0].is_some() && self.seen.go(ctx, 1.) >= 1. {
            if let Some((old, _)) = self.images[1].take() {
                ctx.remove_image(old);
            }
        }
    }

    /// Covers `area`. `brightness` is a part of 1, and there is less of it where text would be hard to read.
    pub fn draw(&self, p: &mut Painter, area: Rect, brightness: f32) {
        let shape = SHAPE.0 as f32 / SHAPE.1 as f32;
        let whole = vec2(area.width().max(area.height() * shape), area.height().max(area.width() / shape));
        let (w, h) = (area.width() / whole.x * 0.5, area.height() / whole.y * 0.5);
        let uv = rect(0.5 - w, 0.5 - h, 2. * w, 2. * h);
        let old = self.images[1].filter(|_| self.seen.now < 1.);
        for (image, seen) in [(old, 1.), (self.images[0], self.seen.now)] {
            if let Some((image, most)) = image {
                let light = brightness.min(most);
                p.image(area, 0., image, uv, Color::rgb(light, light, light).alpha(seen));
            }
        }
    }

    /// About the color behind the text.
    pub fn color(&self, brightness: f32) -> Option<Color> {
        let most = self.images[0]?.1.min(brightness);
        self.mean.map(|mean| c(mix(RgbColor::new(0, 0, 0), mean, most)))
    }

    pub fn clear(&mut self, ctx: &mut Context) {
        if self.source.is_some() {
            for (image, _) in self.images.iter_mut().filter_map(Option::take) {
                ctx.remove_image(image);
            }
            *self = Self::default();
        }
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn finish(&mut self) {
        if let Some(job) = &mut self.job {
            job.finish();
        }
    }
}

/// Blurs a picture, and finds how much of its light white text can stand on, and its mean color. `None` for a broken one.
fn darkened(mut p: Picture, more: u32) -> Option<(Picture, f32, RgbColor)> {
    let (w, h) = (p.width as usize, p.height as usize);
    if p.rgba.len() != w * h * 4 || w == 0 || h == 0 {
        return None;
    }
    blur(&mut p, more);
    let (mut brightest, mut top, mut sum) = (RgbColor::new(0, 0, 0), 0, [0u64; 3]);
    for pixel in p.rgba.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]];
        let light = 21 * u32::from(r) + 72 * u32::from(g) + 7 * u32::from(b);
        if light > top {
            (top, brightest) = (light, RgbColor::new(r, g, b));
        }
        for (sum, one) in sum.iter_mut().zip([r, g, b]) {
            *sum += u64::from(one);
        }
    }
    let mean = sum.map(|sum| (sum / (w * h) as u64) as u8);
    let black = RgbColor::new(0, 0, 0);
    let fits = |part: &f32| contrast(RgbColor::new(255, 255, 255), mix(black, brightest, *part)) >= 4.5;
    let most = (0..=40).rev().map(|n| n as f32 / 40.).find(fits).unwrap_or(0.);
    Some((p, most, RgbColor::new(mean[0], mean[1], mean[2])))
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
pub(super) fn size(blur: u32) -> (u32, u32) {
    let less = 1. + blur as f32 * 0.14;
    ((SHAPE.0 as f32 / less) as u32, (SHAPE.1 as f32 / less) as u32)
}

fn blurred(mut p: Picture, source: &Source) -> Picture {
    if p.rgba.len() != p.width as usize * p.height as usize * 4 || p.rgba.is_empty() {
        return gradient(source);
    }
    blur(&mut p, source.blur);
    let part = source.reach as f32 / 100.;
    for pixel in p.rgba.as_chunks_mut::<4>().0 {
        let c = mix(source.window, vivid([pixel[0], pixel[1], pixel[2]]), part);
        *pixel = [c.r, c.g, c.b, 255];
    }
    p
}

pub(super) fn blur(p: &mut Picture, more: u32) {
    let w = p.width as usize;
    if more == 0 {
        return;
    }
    // At least a little, or a frame with few pixels shows them.
    let radius = ((w as f32 * more as f32 * 0.0007).round() as usize).max(1);
    let mut other = vec![0; p.rgba.len()];
    // Three boxes in a row look like a Gaussian blur.
    for _ in 0..3 {
        average(&p.rgba, &mut other, w * 4, radius);
        for (from, to) in other.chunks_exact(w * 4).zip(p.rgba.chunks_exact_mut(w * 4)) {
            average(from, to, 4, radius);
        }
    }
}

/// How bright a color is, from 0 to 1. It is the luminance that the contrast is made from.
pub(super) fn bright(rgb: [u8; 3]) -> f32 {
    static LIGHT: LazyLock<[[f32; 256]; 3]> = LazyLock::new(|| {
        [0.2126, 0.7152, 0.0722].map(|part| {
            std::array::from_fn(|v| {
                let v = v as f32 / 255.;
                part * if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            })
        })
    });
    LIGHT.iter().zip(rgb).map(|(light, v)| light[usize::from(v)]).sum()
}

pub(super) fn span(p: &Picture) -> Span {
    let pixels = p.rgba.as_chunks::<4>().0;
    let some = pixels.iter().step_by((pixels.len() / 4096).max(1)).map(|c| [c[0], c[1], c[2]]);
    let mut some: Vec<_> = some.map(|c| (bright(c), c)).collect();
    let few = some.len() / 100;
    let Some(last) = some.len().checked_sub(few + 1) else { return [RgbColor::new(0, 0, 0); 2] };
    [few, last].map(|at| {
        let [r, g, b] = some.select_nth_unstable_by(at, |a, b| a.0.total_cmp(&b.0)).1 .1;
        RgbColor::new(r, g, b)
    })
}

/// Blurring mixes the colors of a picture to a grey. This brings some of them back.
pub(super) fn vivid(rgb: [u8; 3]) -> RgbColor {
    // In whole numbers, because a picture that moves does this for each of its pixels many times a second.
    let [r, g, b] = rgb.map(i32::from);
    let grey = 77 * r + 151 * g + 28 * b;
    let more = |c: i32| ((c * 1638 * 256 - grey * 614 + (1 << 17)) >> 18).clamp(0, 255) as u8;
    RgbColor::new(more(r), more(g), more(b))
}

/// When the next frame is looked for. After a rest, and when this one was late, that counts from now: a computer that
/// cannot follow shows a slower film, and does not draw the window for nothing each time.
fn next_due(due: Option<f64>, now: f64, stands: f64) -> f64 {
    due.filter(|due| now - due <= stands).unwrap_or(now) + stands
}

/// Each of the lines of `size` bytes in `from` becomes the average of those up to `radius` before and after it.
fn average(from: &[u8], to: &mut [u8], size: usize, radius: usize) {
    let count = from.len() / size;
    let radius = radius.min(count - 1) as isize;
    // Before the first line and after the last one it goes on with that.
    let line = |i: isize| &from[i.clamp(0, count as isize - 1) as usize * size..][..size];
    let width = 2 * radius as u32 + 1;
    let mut sums = vec![width / 2; size];
    for i in -radius..=radius {
        sums.iter_mut().zip(line(i)).for_each(|(sum, v)| *sum += u32::from(*v));
    }
    let part = 1. / width as f32;
    for (i, out) in (0..).zip(to.chunks_exact_mut(size)) {
        let ends = line(i + radius + 1).iter().zip(line(i - radius));
        for ((out, sum), (more, less)) in out.iter_mut().zip(&mut sums).zip(ends) {
            *out = (*sum as f32 * part) as u8;
            *sum = *sum + u32::from(*more) - u32::from(*less);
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
    fn white_text_can_be_read_on_every_picture_behind_the_song() {
        let white = RgbColor::new(255, 255, 255);
        let picture = |f: fn(usize) -> [u8; 3]| Picture {
            width: 32,
            height: 32,
            rgba: (0..32 * 32).flat_map(|i| [f(i)[0], f(i)[1], f(i)[2], 0]).collect(),
            color: None,
        };
        for (f, dimmed) in [
            ((|_| [255; 3]) as fn(usize) -> [u8; 3], true),
            (|_| [20, 30, 40], false),
            (|i| if i == 500 { [255, 255, 0] } else { [0; 3] }, true),
        ] {
            let (p, most, mean) = darkened(picture(f), 0).unwrap();
            assert_eq!(most < 1., dimmed, "{mean:?}");
            for pixel in p.rgba.as_chunks::<4>().0 {
                let seen = mix(RgbColor::new(0, 0, 0), RgbColor::new(pixel[0], pixel[1], pixel[2]), most);
                assert!(contrast(white, seen) >= 4.5 && pixel[3] == 255, "{pixel:?}");
            }
        }
        assert!(darkened(Picture { rgba: vec![0; 7], ..picture(|_| [0; 3]) }, 50).is_none(), "a broken one");
    }

    #[test]
    fn the_least_blur_is_one_in_a_small_frame_too() {
        let mut p = Picture::new(640, 1, [[0, 0, 0, 255].repeat(320), [200, 200, 200, 255].repeat(320)].concat());
        blur(&mut p, 1);
        let edge: Vec<u8> = p.rgba.chunks(4).skip(317).take(6).map(|p| p[0]).collect();
        assert!(edge.is_sorted() && edge[2] > 50 && edge[3] < 150, "{edge:?}");
    }

    #[test]
    fn a_film_that_cannot_follow_gets_slower_and_is_not_looked_for_twice() {
        assert_eq!(next_due(Some(1.), 1.01, 0.04), 1.04, "a little late is made up for");
        assert_eq!(next_due(Some(1.), 9., 0.04), 9.04, "after a rest");
        assert_eq!(next_due(None, 2., 0.05), 2.05, "it was late");
    }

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
                            moves: false,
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
            moves: false,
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
                        let Over { all: over, clear, veil, .. } = Over::new(&style, all, span);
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
