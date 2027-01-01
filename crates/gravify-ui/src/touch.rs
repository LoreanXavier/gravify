//! Small answers to what the hand does: a button gives way, a menu unfolds from the pointer. Input counts from the
//! first frame, only what is painted moves. See `docs/spec/motion.md`.

use crate::motion::{Curve, OPEN_FROM, OPEN_MS, PIP_ARRIVE_MS, PRESS, RELEASE, SWAP_MS};
use crate::theme::{HOVER_SCALE, PRESS_SCALE};
use rust_glass::animation::Spring;
use rust_glass::prelude::*;
use rust_glass::still::{Place, Span, Still};
use std::rc::Rc;

/// The size a button should have.
pub(crate) fn size(r: &Response) -> f32 {
    match (r.held, r.hovered) {
        (true, _) => PRESS_SCALE,
        (_, true) => HOVER_SCALE,
        _ => 1.,
    }
}

/// The size of something that is pressed: it gives way at once and springs back when it is let go.
pub(crate) fn give(ctx: &mut Context, id: Id, to: f32) -> f32 {
    let id = id.with("give");
    let kept = ctx.try_get::<(Spring, f64)>(id);
    if kept.is_none() && to == 1. || ctx.theme.reduce_motion {
        return 1.;
    }
    let (mut size, mut at) = kept.unwrap_or((Spring::new(1.), f64::NEG_INFINITY));
    if at != ctx.time {
        at = ctx.time;
        let tuning = if to < size.value { PRESS } else { RELEASE };
        if size.step_within(to, tuning, ctx.dt, 0.001) {
            ctx.request_repaint();
        }
        ctx.set(id, (size, at));
    }
    size.value
}

/// `area` about its middle, times `scale`.
pub(crate) fn about(center: Vec2, scale: f32) -> Place {
    Place { scale, offset: center - center * scale }
}

/// How far something that started at `start` is, from 0 to 1.
fn part(ctx: &mut Context, start: f64, ms: f32) -> f32 {
    let part = ((ctx.time - start) * 1000. / f64::from(ms)).clamp(0., 1.) as f32;
    if part < 1. {
        ctx.request_repaint();
    }
    part
}

#[derive(Clone, Copy, Default)]
struct Opened {
    /// The frame it was drawn in last.
    frame: u64,
    start: f64,
    from: Vec2,
}

/// The layers that unfold in this frame.
type Unfolding = Vec<(usize, Place, f32)>;

/// A menu or another box in a layer of its own was drawn at `area`. In its first frames it unfolds from the point that is
/// nearest to the pointer.
pub(crate) fn opened(ui: &mut Ui, area: Rect) {
    let ctx = &mut *ui.ctx;
    let id = Id::new(("opened", ui.layer));
    let mut o = ctx.get::<Opened>(id);
    if o.frame + 1 < ctx.frame {
        let near = ctx.input.pointer.unwrap_or(area.min);
        o.start = ctx.time - f64::from(ctx.dt);
        // Without room the box ends before it begins, and `clamp` would end the program.
        o.from = vec2(near.x.min(area.max.x).max(area.min.x), near.y.min(area.max.y).max(area.min.y));
    }
    o.frame = ctx.frame;
    ctx.set(id, o);
    let part = if ctx.theme.reduce_motion { 1. } else { part(ctx, o.start, OPEN_MS) };
    if part < 1. {
        let part = Curve::ENTER.at(part);
        let list = Id::new("unfolding");
        let mut all = ctx.get::<Unfolding>(list);
        all.push((ui.layer, about(o.from, OPEN_FROM + (1. - OPEN_FROM) * part), part));
        ctx.set(list, all);
    }
}

/// Call it when everything is painted.
pub(crate) fn settle(ctx: &mut Context) {
    let list = Id::new("unfolding");
    if ctx.try_get::<Unfolding>(list).is_some_and(|l| !l.is_empty()) {
        for (layer, place, alpha) in ctx.get::<Unfolding>(list) {
            ctx.place_layer(layer, place, alpha);
        }
        ctx.set(list, Unfolding::new());
    }
}

#[derive(Clone, Default)]
struct Swap {
    key: Option<Id>,
    start: f64,
    /// What was painted in the last frame.
    span: Span,
    old: Option<Rc<Still>>,
}

/// Draws something that changes as a whole, such as the song in the bar. The new content comes in from `by` while the old
/// one is still there. Without a `key` nothing was there.
pub(crate) fn swap<R>(ui: &mut Ui, id: Id, key: Id, by: Vec2, f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut s = match ui.ctx.try_get::<Swap>(id) {
        Some(s) => s,
        None => Swap { key: Some(key), start: f64::NEG_INFINITY, ..Default::default() },
    };
    if s.key != Some(key) {
        s.old = s.key.map(|_| Rc::new(ui.ctx.last_still(&s.span, None)));
        s.start = ui.ctx.time - f64::from(ui.ctx.dt);
        s.key = Some(key);
    }
    let part = if ui.ctx.theme.reduce_motion { 1. } else { part(ui.ctx, s.start, SWAP_MS) };
    if part >= 1. {
        s.old = None;
    }
    let part = Curve::ENTER.at(part);
    if let Some(old) = &s.old {
        let place = Place { scale: 1., offset: by * (-0.5 * part) };
        // Gone before the new content is strong enough to be read together with it.
        ui.ctx.paint_still(old, ui.layer, ui.mask, place, (1. - 2. * part).max(0.), None, None);
    }
    let mark = ui.ctx.paint_mark();
    let r = f(ui);
    s.span = ui.ctx.painted_since(&mark);
    if part < 1. {
        ui.ctx.place_painted(&s.span, Place { scale: 1., offset: by * (1. - part) }, part, None);
    }
    ui.ctx.set(id, s);
    r
}

/// Lets the content of a window that opens come in softly, once for each window. `from` is where it is painted first, and
/// `later` how many seconds it waits.
pub(crate) fn arrive<R>(ui: &mut Ui, id: Id, from: Place, later: f64, f: impl FnOnce(&mut Ui) -> R) -> R {
    let start = ui.ctx.try_get(id).unwrap_or(ui.ctx.time - f64::from(ui.ctx.dt));
    ui.ctx.set(id, start);
    let part = if ui.ctx.theme.reduce_motion { 1. } else { part(ui.ctx, start + later, PIP_ARRIVE_MS) };
    if part >= 1. {
        return f(ui);
    }
    let part = Curve::ENTER.at(part);
    let mark = ui.ctx.paint_mark();
    let r = f(ui);
    let span = ui.ctx.painted_since(&mark);
    let place = Place { scale: from.scale + (1. - from.scale) * part, offset: from.offset * (1. - part) };
    ui.ctx.place_painted(&span, place, part, None);
    r
}

/// What [`swap`] draws is not there in this frame.
pub(crate) fn empty(ctx: &mut Context, id: Id) {
    if ctx.try_get::<Swap>(id).is_none_or(|s| s.key.is_some()) {
        ctx.set(id, Swap::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames<R>(ctx: &mut Context, from: f64, n: usize, mut f: impl FnMut(&mut Ui) -> R) -> Vec<(R, bool)> {
        let screen = rect(0., 0., 200., 200.);
        let one = |i: usize| {
            ctx.begin_frame(screen.size(), 1., from + i as f64 / 60., &[]);
            let layer = ctx.layer(Id::new("test"), Order::Popup);
            let r = f(&mut Ui::new(ctx, layer, Id::new("test"), screen));
            settle(ctx);
            let more = ctx.wants_repaint();
            ctx.end_frame();
            (r, more)
        };
        (0..n).map(one).collect()
    }

    /// Frames until nothing moves any more.
    fn rest<R>(all: &[(R, bool)]) -> usize {
        all.iter().rposition(|f| f.1).map_or(0, |i| i + 1)
    }

    /// Where the window has no room for it a box can end before it begins.
    #[test]
    fn a_box_without_room_opens_as_well() {
        let mut ctx = Context::new();
        for (i, (w, h)) in [(-40., 90.), (40., -90.), (-1., -1.)].into_iter().enumerate() {
            let at = i as f64;
            // It was not there before.
            frames(&mut ctx, at, 3, |_| ());
            frames(&mut ctx, at + 0.5, 2, |ui| opened(ui, rect(150., 150., w, h)));
        }
    }

    #[test]
    fn a_button_gives_way_at_once_and_springs_back() {
        let mut ctx = Context::new();
        let id = Id::new("button");
        assert!(frames(&mut ctx, 0., 3, |ui| give(ui.ctx, id, 1.)).iter().all(|f| *f == (1., false)));
        let down = frames(&mut ctx, 1., 12, |ui| give(ui.ctx, id, PRESS_SCALE));
        assert!(down[0].0 < 1. && down[4].0 < 0.96, "{down:?}");
        let up = frames(&mut ctx, 1.2, 60, |ui| give(ui.ctx, id, 1.));
        assert!(up.iter().any(|f| f.0 > 1.002), "it does not spring: {up:?}");
        assert!(rest(&up) <= 21 && up[59].0 == 1., "{} frames", rest(&up));
        ctx.theme.reduce_motion = true;
        assert_eq!(frames(&mut ctx, 3., 1, |ui| give(ui.ctx, id, PRESS_SCALE))[0], (1., false));
    }

    #[test]
    fn a_menu_is_seen_in_its_first_frame_and_soon_rests() {
        let mut ctx = Context::new();
        let shown = |ui: &mut Ui| {
            let area = rect(50., 50., 100., 100.);
            opened(ui, area);
            ui.painter().fill(area, 0., Color::WHITE);
        };
        let all = frames(&mut ctx, 0., 30, shown);
        assert!(all[0].1 && rest(&all) <= 9, "{}", rest(&all));
        // It rests while it stays, and unfolds again when it is opened again.
        assert!(!frames(&mut ctx, 1., 2, shown).iter().any(|f| f.1));
        frames(&mut ctx, 2., 3, |_| ());
        assert!(frames(&mut ctx, 3., 1, shown)[0].1);
    }

    #[test]
    fn a_window_that_opens_fills_softly_once() {
        let shown = |ui: &mut Ui| {
            arrive(ui, Id::new("cover"), about(vec2(50., 50.), 0.86), 0.05, |ui| {
                ui.painter().fill(rect(0., 0., 100., 100.), 0., Color::WHITE);
                ui.interact(Id::new("button"), rect(0., 0., 100., 100.), Sense::Click).rect
            })
        };
        let mut ctx = Context::new();
        let all = frames(&mut ctx, 0., 40, shown);
        assert!(all.iter().all(|f| f.0 == rect(0., 0., 100., 100.)), "what reacts stays in its place");
        assert!((10..=20).contains(&rest(&all)), "{}", rest(&all));
        assert!(!frames(&mut ctx, 5., 3, shown).iter().any(|f| f.1), "only once");
        let mut ctx = Context::new();
        ctx.theme.reduce_motion = true;
        assert!(!frames(&mut ctx, 0., 3, shown).iter().any(|f| f.1));
    }

    #[test]
    fn the_next_song_comes_in_while_the_last_one_leaves() {
        let mut ctx = Context::new();
        let song = |name: &'static str| {
            move |ui: &mut Ui| {
                swap(ui, Id::new("bar"), Id::new(name), vec2(12., 0.), |ui| {
                    ui.painter().fill(rect(0., 0., 50., 50.), 0., Color::WHITE)
                });
                ui.ctx.painted_since(&Default::default())
            }
        };
        assert!(!frames(&mut ctx, 0., 2, song("one")).iter().any(|f| f.1), "the first song moves");
        let all = frames(&mut ctx, 1., 30, song("two"));
        assert!(rest(&all) <= 16, "{}", rest(&all));
        assert!(all[0].1);
        frames(&mut ctx, 2., 1, |ui| empty(ui.ctx, Id::new("bar")));
        assert!(frames(&mut ctx, 2.1, 1, song("two"))[0].1, "a panel that opens comes in");
    }
}
