//! A page grows out of what was clicked and goes back into it. The page that leaves stays on screen as it was painted
//! last, so nothing is drawn twice and there is no empty frame. See `docs/spec/motion.md`.

use crate::motion::{FLIGHT, FLIGHT_DIM, FLIGHT_HERE};
use crate::theme::{radius, HERO_SHADOW};
use crate::view::View;
use gravify_model::Uri;
use gravify_state::{App, Route};
use rust_glass::animation::Spring;
use rust_glass::prelude::*;
use rust_glass::still::{Place, Span, Still};

/// Where a page can come from: a card, a row, a link.
#[derive(Clone, Debug)]
struct Spot {
    route: Option<Route>,
    /// The part of it that can be seen.
    area: Rect,
    cover: Option<Cover>,
    /// The color of a tile, which floods the page.
    color: Option<Color>,
}

#[derive(Clone, Copy, Debug)]
struct Cover {
    area: Rect,
    round: bool,
}

impl Spot {
    fn at(area: Rect) -> Self {
        Self { route: None, area, cover: None, color: None }
    }

    /// The outline a page starts with or ends in.
    fn outline(&self, iris: bool) -> (Rect, f32) {
        match self.cover {
            Some(c) if iris && c.round => (c.area, c.area.width() / 2.),
            _ => (self.area, radius::CARD.min(self.area.height() / 2.)),
        }
    }
}

/// What the main panel showed in the last frame.
#[derive(Default)]
struct Shown {
    all: Span,
    /// The page alone, without what lay below it.
    page: Span,
    cover: Option<(Rect, Span)>,
    outline: (Rect, f32),
}

struct Run {
    back: bool,
    /// The page that leaves.
    still: Still,
    /// The cover of it, for the way across the other panels.
    cover: Option<Still>,
    from: (Rect, f32),
    from_cover: Option<Rect>,
    to: Option<Spot>,
    /// Which page the flight goes to, or on the way back which one it leaves.
    route: Route,
    /// The page before, as a place in the history.
    before: usize,
    near: Vec2,
    part: Spring,
    time: f64,
    frames: u32,
    last_head: Option<Rect>,
}

#[derive(Default)]
pub struct Flight {
    spots: Vec<(Uri, Rect)>,
    tiles: Vec<Spot>,
    covers: Vec<Cover>,
    /// The cover in the header of the page.
    head: Option<(Rect, Span)>,
    shown: Option<Shown>,
    run: Option<Run>,
    /// Where the pages of the history were opened from.
    origins: Vec<(usize, Spot)>,
    position: usize,
    /// When something was clicked or opened with a key last, and where.
    pressed: Option<(f64, Option<Rect>)>,
}

/// How close in time a click and a new page have to be to belong together.
const TOGETHER: f64 = 0.1;

/// From this part of the way on the page that opens hides what is below it.
const SOLID: f32 = 0.12;

impl Flight {
    /// Something that leads to a page was drawn.
    pub(crate) fn spot(&mut self, ui: &Ui, uri: &Uri, area: Rect) {
        let area = area.intersect(ui.clip);
        if area.is_positive() {
            self.spots.push((uri.clone(), area));
        }
    }

    /// A tile in a color of its own was drawn.
    pub(crate) fn tile(&mut self, ui: &Ui, route: Option<Route>, area: Rect, color: Color) {
        let area = area.intersect(ui.clip);
        if area.is_positive() {
            self.tiles.push(Spot { route, color: Some(color), ..Spot::at(area) });
        }
    }

    /// The covers drawn in this frame, in their order.
    pub(crate) fn covers(&self) -> impl Iterator<Item = Rect> + '_ {
        self.covers.iter().map(|c| c.area)
    }

    pub(crate) fn cover(&mut self, area: Rect, round: bool) {
        self.covers.push(Cover { area, round });
    }

    /// One that is scrolled out of sight was not painted, so it cannot fly.
    pub(crate) fn head(&mut self, ui: &Ui, area: Rect, mark: &Span) {
        if area.intersects(&ui.clip) {
            self.head = Some((area, ui.ctx.painted_since(mark)));
        }
    }

    /// What leads to `route`. The largest cover inside of a spot belongs to it.
    fn spots<'a>(&'a self, route: &'a Route) -> impl Iterator<Item = Spot> + 'a {
        let tiles = self.tiles.iter().filter(move |t| t.route.as_ref() == Some(route)).cloned();
        let spots = self.spots.iter().filter(move |(uri, _)| Route::of(uri).as_ref() == Some(route));
        tiles.chain(spots.map(move |(_, area)| {
            let inside = |c: &&Cover| area.expand(1.).contains(c.area.center()) && c.area.width() <= area.width() + 2.;
            let cover = self.covers.iter().filter(inside).max_by(|a, b| a.area.width().total_cmp(&b.area.width()));
            Spot { route: Some(route.clone()), cover: cover.copied(), ..Spot::at(*area) }
        }))
    }

    fn nearest(&self, route: &Route, to: Vec2) -> Option<Spot> {
        let away = |s: &Spot| {
            let p = to.max(s.area.min).min(s.area.max);
            // Of two that lie on each other the one with a picture is the card.
            (p - to).length() + if s.cover.is_some() { 0. } else { 0.5 }
        };
        self.spots(route).min_by(|a, b| away(a).total_cmp(&away(b)))
    }

    /// The page that was left is still painted.
    pub(crate) fn is_on(&self) -> bool {
        self.run.is_some()
    }

    /// Before each frame. `turned` says that the page is another one than in the last frame.
    pub(crate) fn begin(&mut self, ctx: &mut Context, app: &App, left: Option<&Route>) {
        let now = ctx.time;
        if ctx.input.key(rust_glass::input::Key::Enter) {
            self.pressed = Some((now, ctx.focused().and_then(|id| ctx.area_of(id))));
        } else if ctx.input.released {
            self.pressed = Some((now, ctx.pressed_area()));
        }
        let shown = self.shown.take();
        // Something covers the page, so a flight on it is over. It would go on when the page is back.
        if shown.is_none() {
            self.run = None;
        }
        if let Some(left) = left {
            let before = std::mem::replace(&mut self.position, app.history.position());
            if ctx.theme.reduce_motion {
                self.run = None;
            } else if let Some(shown) = shown {
                let count = 2 * shown.page.len().max(1000);
                let mut run = self.start(ctx, app, left, before, shown);
                if self.run.is_some() {
                    run.still.keep_last(count);
                }
                self.run = Some(run);
            }
        }
        self.spots.clear();
        self.tiles.clear();
        self.covers.clear();
        self.head = None;
    }

    fn start(&mut self, ctx: &Context, app: &App, left: &Route, before: usize, shown: Shown) -> Run {
        let to = &app.page().route;
        let position = self.position;
        let back = position < before;
        let origin = self.origins.iter().find(|o| o.0 == if back { before } else { position }).map(|o| o.1.clone());
        let pressed = self.pressed.take().filter(|p| ctx.time - p.0 < TOGETHER && !back);
        let solid = shown.cover.as_ref().map(|c| &c.1);
        let (outline, cover) = (shown.outline, shown.cover.as_ref().map(|c| c.0));
        let mut run = Run {
            back,
            still: Still::default(),
            cover: None,
            from: outline,
            from_cover: cover,
            to: None,
            route: if back { left } else { to }.clone(),
            before,
            near: origin.as_ref().map_or(outline.0.center(), |o| o.area.center()),
            part: Spring::new(0.),
            // The first frame of a new page already moves. The way back begins with the page as it was.
            time: if back { ctx.time } else { ctx.time - f64::from(ctx.dt) },
            frames: 0,
            last_head: None,
        };
        if back {
            // Turning around on the way: the page below is the one it came from.
            let around = self.run.as_ref().filter(|r| !r.back && r.before == position);
            run.still = ctx.last_still(if around.is_some() { &shown.page } else { &shown.all }, solid);
            // The page may be scrolled so that only a part of its cover can be seen. All of it arrives.
            run.still.uncut();
            run.cover = solid.map(|s| ctx.last_still(s, None));
            if let Some(r) = around {
                run.part.velocity = (-r.part.velocity / r.part.value.max(0.05)).clamp(-20., 20.);
            }
            run.to = origin.filter(|o| o.route.is_none());
            return run;
        }
        run.still = ctx.last_still(&shown.all, None);
        let at = pressed.as_ref().and_then(|p| p.1).map(|area| area.center());
        let pointer = ctx.input.pointer.filter(|_| pressed.is_some()).or(at);
        let spot = self
            .nearest(to, pointer.or(origin.map(|o| o.area.center())).unwrap_or(outline.0.center()))
            .or_else(|| pressed.and_then(|p| p.1).map(Spot::at));
        let spot = spot
            .unwrap_or_else(|| Spot::at(Rect::from_center_size(outline.0.center(), outline.0.size() * FLIGHT_HERE)));
        self.origins.retain(|o| o.0 < position);
        self.origins.push((position, spot.clone()));
        run.from = spot.outline(matches!(to, Route::Artist(..)));
        run.from_cover = spot.cover.map(|c| c.area);
        run.to = Some(spot);
        run
    }
}

impl Run {
    /// How far it is, from 0 to 1.
    fn step(&mut self, ctx: &mut Context) -> f32 {
        let dt = ((ctx.time - self.time) as f32).clamp(0., 1. / 24.);
        self.time = ctx.time;
        self.frames += 1;
        self.part.step_within(1., FLIGHT, dt, 0.002);
        if self.part.value != 1. {
            ctx.request_repaint();
        }
        self.part.value
    }
}

/// A page without a cover keeps its upper edge in the outline and is a little smaller at first.
pub(crate) fn small(panel: Rect, outline: Rect, part: f32) -> Place {
    let start = (outline.width() / panel.width()).clamp(0.6, 1.);
    let scale = if part < 1. { start.max(outline.width() / panel.width()).min(1.) } else { 1. };
    let left = outline.center().x - panel.width() * scale / 2.;
    let x = left.max(outline.max.x - panel.width() * scale).min(outline.min.x);
    Place { scale, offset: vec2(x, outline.min.y) - panel.min * scale }
}

pub(crate) fn ramp(part: f32, end: f32) -> f32 {
    (part / end).clamp(0., 1.)
}

/// Draws the page in the main panel, and while one page takes the place of another also what is left of that one.
pub(crate) fn page(ui: &mut Ui, v: &mut View, panel: Rect, draw: impl FnOnce(&mut Ui, &mut View)) {
    let mut run = v.local.flight.run.take();
    let part = run.as_mut().map_or(1., |r| r.step(ui.ctx));
    let run = run.filter(|_| part != 1.);
    let all = ui.ctx.paint_mark();
    let mut outline = (panel, *radius::PANEL);
    let ground = ui.mask;
    if let Some(run) = run.as_ref().filter(|r| !r.back) {
        outline = between(run.from, outline, part);
        // Its ground is solid from here on, and round corners show a little more.
        let solid = (part >= SOLID).then(|| outline.0.shrink(0.3 * outline.1 + 1.));
        ui.ctx.paint_still(&run.still, ui.layer, ground, Place::HERE, 1., None, solid);
        ui.painter().fill(panel, 0., Color::BLACK.alpha(FLIGHT_DIM * part));
        let alpha = ramp(part, SOLID);
        ui.painter().shadow(outline.0, outline.1, 40., HERO_SHADOW.fade(alpha));
        let color = run.to.as_ref().and_then(|s| s.color);
        under(ui, v, outline, color.map(|c| c.alpha(1. - part)), alpha);
        ui.mask = ui.painter().add_mask(outline.0, outline.1, false, Default::default());
    }
    let mark = ui.ctx.paint_mark();
    draw(ui, v);
    let page = ui.ctx.painted_since(&mark);
    ui.mask = ground;
    let mut head = v.local.flight.head.take();
    let mut run = run;
    if let Some(run) = &mut run {
        if run.back {
            // What a click finds is the page below, so the flight that may follow begins with that one.
            let (area, cover) = back(ui, v, panel, run, part, &page);
            v.mark(ui, "flying-page", area);
            if let Some(cover) = cover {
                v.mark(ui, "flying-cover", cover);
            }
        } else {
            head = ahead(ui, panel, run, (part, outline.0), &page, head);
            v.mark(ui, "flying-page", outline.0);
            if let Some((cover, _)) = &head {
                v.mark(ui, "flying-cover", *cover);
            }
        }
    }
    let all = ui.ctx.painted_since(&all);
    let flight = &mut v.local.flight;
    flight.shown = Some(Shown { all, page, cover: head, outline });
    flight.run = run;
}

/// What lies under a page on its way: the ground of a panel, and what is left of the color of a tile.
fn under(ui: &mut Ui, v: &View, (area, corner): (Rect, f32), tile: Option<Color>, alpha: f32) {
    v.ground(ui, area, corner, alpha);
    if let Some(color) = tile {
        ui.painter().fill(area, corner, color.fade(alpha));
    }
}

fn between(a: (Rect, f32), b: (Rect, f32), part: f32) -> (Rect, f32) {
    (a.0.lerp(&b.0, part), a.1 + (b.1 - a.1) * part)
}

/// The new page comes with its cover, which starts as the cover that was clicked.
fn ahead(
    ui: &mut Ui,
    panel: Rect,
    run: &mut Run,
    (part, outline): (f32, Rect),
    page: &Span,
    head: Option<(Rect, Span)>,
) -> Option<(Rect, Span)> {
    run.last_head = head.as_ref().map(|h| h.0).or(run.last_head);
    let way = run.from_cover.zip(run.last_head).map(|(from, to)| (to, from.lerp(&to, part)));
    let cover = head.as_ref().map(|h| &h.1);
    let place = match way {
        Some((to, now)) => Place::onto(to, now),
        None => small(panel, outline, part),
    };
    ui.ctx.place_painted(page, place, ramp(part, 0.3), cover);
    let (_, cover) = head?;
    let (to, now) = way.unwrap_or((run.last_head?, place.rect(run.last_head?)));
    ui.ctx.uncut_painted(&cover);
    ui.ctx.place_painted(&cover, Place::onto(to, now), 1., None);
    let scrolled = to.min.y < panel.min.y - 1.;
    if way.is_some() && (scrolled || !panel.expand(1.).contains(now.min)) {
        // It comes from another panel and lies above both until it has arrived. On a scrolled page it goes under the bar
        // at the end.
        let still = ui.ctx.still(&cover, None);
        above(ui.ctx, panel, &still, Place::HERE, if scrolled { 1. - ramp(part - 0.7, 0.3) } else { 1. });
    }
    Some((now, cover))
}

/// The page that leaves shrinks into the place it came from.
fn back(ui: &mut Ui, v: &View, panel: Rect, run: &mut Run, part: f32, page: &Span) -> (Rect, Option<Rect>) {
    if run.to.as_ref().is_none_or(|s| s.route.is_some()) {
        let near = run.to.as_ref().map_or(run.near, |s| s.area.center());
        // The page below stands in its place from the second frame on.
        let found = (run.frames > 1).then(|| v.local.flight.nearest(&run.route, near)).flatten();
        if found.is_some() || run.frames > 3 {
            run.to = found.or(run.to.take());
        }
    }
    let to = run.to.as_ref();
    let end = match to {
        Some(spot) => spot.outline(matches!(run.route, Route::Artist(..))),
        None => (Rect::from_center_size(run.from.0.center(), run.from.0.size() * FLIGHT_HERE), run.from.1),
    };
    let outline = between(run.from, end, part);
    let cover =
        run.from_cover.zip(to.and_then(|s| s.cover)).map(|(from, to)| (from, from.lerp(&to.area, part), to.area));
    let place = match cover {
        Some((from, now, _)) => Place::onto(from, now),
        None => {
            let scale = (outline.0.width() / run.from.0.width()).max(1. - 0.4 * part);
            let mid = vec2(run.from.0.center().x, run.from.0.min.y);
            Place { scale, offset: vec2(outline.0.center().x, outline.0.min.y) - mid * scale }
        }
    };
    if let Some((.., to)) = cover.filter(|c| panel.contains(c.2.center())) {
        ui.ctx.hide_painted(page, to.expand(0.5));
    }
    // Only the cover arrives in the card. The rest is gone before it lies on what is beside the card.
    let start = if to.is_some() { 0.35 } else { 0. };
    let alpha = 1. - ramp(part - start, if to.is_some() { 0.5 } else { 1. });
    let mask = ui.mask;
    let layer = ui.ctx.layer(Id::new("flight"), Order::Bar);
    let mut p = ui.ctx.painter(layer, panel);
    p.mask = mask;
    p.fill(panel, 0., Color::BLACK.alpha(FLIGHT_DIM * (1. - part)));
    p.shadow(outline.0, outline.1, 40., HERO_SHADOW.fade(alpha));
    let color = to.and_then(|s| s.color);
    let over = &mut Ui::new(ui.ctx, layer, Id::new("flight"), panel);
    over.mask = mask;
    under(over, v, outline, color.map(|c| c.alpha(part)), alpha);
    let mut p = over.painter();
    let window = p.add_mask(outline.0, outline.1, false, Default::default());
    ui.ctx.paint_still(&run.still, layer, window, place, alpha, None, None);
    if let (Some(still), Some(_)) = (&run.cover, cover.filter(|c| !panel.contains(c.2.center()))) {
        above(ui.ctx, panel, still, place, 1.);
    }
    (outline.0, cover.map(|c| c.1))
}

/// A cover on its way across the panels, but not over what is above all of them.
fn above(ctx: &mut Context, panel: Rect, cover: &Still, place: Place, alpha: f32) {
    let mut clip = ctx.screen;
    clip.min.y = panel.min.y;
    let layer = ctx.layer(Id::new("flight above"), Order::Window);
    ctx.paint_still(cover, layer, 0, place, alpha, Some(clip), None);
}
