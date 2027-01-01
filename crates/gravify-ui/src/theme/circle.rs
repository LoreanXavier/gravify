//! Another theme opens as a circle from the pointer. Around it stays what the last frame has painted, so the window is
//! drawn once, in the new theme, and only as far as the circle goes.

use crate::motion::THEME_OPENS;
use rust_glass::prelude::*;
use rust_glass::still::Still;

pub(super) struct Circle {
    before: Still,
    /// What was left of an even older theme is in it too.
    nested: bool,
    from: Vec2,
    began: f64,
    /// The window it was painted in.
    screen: Rect,
    scale: f32,
}

impl Circle {
    /// `last` is one that has not arrived yet.
    pub fn new(ctx: &Context, last: Option<Self>) -> Option<Self> {
        // A third theme takes the place of the second one within its circle. Otherwise they would pile up.
        if last.as_ref().is_some_and(|l| l.nested) {
            return last;
        }
        let before = ctx.last_frame(None);
        let focus = ctx.focused().filter(|id| ctx.shows_focus(*id)).and_then(|id| ctx.area_of(id));
        let from = focus.map(|area| area.center()).or(ctx.input.pointer).unwrap_or(ctx.screen.center());
        (!before.is_empty()).then(|| Self {
            before,
            nested: last.is_some(),
            from: from.max(ctx.screen.min).min(ctx.screen.max),
            // The first frame already shows some of it.
            began: ctx.time - f64::from(ctx.dt.min(1. / 60.)),
            screen: ctx.screen,
            scale: ctx.pixels_per_point,
        })
    }

    /// Whether the window still looks as it did, and the way is not over.
    pub fn goes_on(&self, ctx: &Context) -> bool {
        self.part(ctx) < 1.
            && !ctx.theme.reduce_motion
            && (self.screen, self.scale) == (ctx.screen, ctx.pixels_per_point)
    }

    fn part(&self, ctx: &Context) -> f32 {
        ((ctx.time - self.began) * 1000.) as f32 / THEME_OPENS.0
    }

    /// Its middle and its radius in this frame.
    pub fn place(&self, ctx: &Context) -> (Vec2, f32) {
        let s = self.screen;
        let far = [s.min, s.max, vec2(s.min.x, s.max.y), vec2(s.max.x, s.min.y)];
        let far = far.iter().map(|p| (*p - self.from).length()).fold(0., f32::max) + 1.;
        (self.from, far * THEME_OPENS.1.at(self.part(ctx)))
    }

    /// Hides everything outside of it, after the whole frame was painted.
    pub fn draw(&self, ctx: &mut Context) -> Rect {
        let (middle, radius) = self.place(ctx);
        let circle = Rect::from_center_size(middle, Vec2::splat(2. * radius));
        let layer = ctx.layer(Id::new("theme circle"), Order::Tooltip);
        ctx.paint_around(&self.before, layer, circle);
        ctx.show_within(circle.expand(1.), layer);
        ctx.request_repaint();
        circle
    }
}
