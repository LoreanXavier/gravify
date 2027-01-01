//! What was painted, once more. A page that leaves can stay on screen as it was while another takes its place, and a
//! page can be moved and scaled as a whole after it was painted. Nothing is laid out again for either.

use crate::context::Context;
use crate::geometry::{Rect, Vec2, vec2};
use crate::material::Corner;
use crate::paint::{ImageId, LEANING, LINEAR, LayerList, MaskInst, RADIAL, SOFT_IMAGE, ShapeInst};

const GLYPH: u32 = 1;
const ARC: u32 = 4;
const WAVES: u32 = 8;
/// A clip that cuts nothing.
const EVERYWHERE: [f32; 4] = [-1e6, -1e6, 1e6, 1e6];

/// A move and a scale, in points: `p` goes to `p * scale + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Times this.
    pub scale: f32,
    /// Then moved by this.
    pub offset: Vec2,
}

impl Place {
    /// Changes nothing.
    pub const HERE: Self = Self { scale: 1.0, offset: Vec2::ZERO };

    /// Puts `from` onto `to`. Their shapes should be alike, the width decides.
    pub fn onto(from: Rect, to: Rect) -> Self {
        let scale = to.width() / from.width().max(1e-3);
        Self { scale, offset: to.min - from.min * scale }
    }

    /// Where `r` ends up.
    pub fn rect(self, r: Rect) -> Rect {
        Rect { min: r.min * self.scale + self.offset, max: r.max * self.scale + self.offset }
    }

    fn shape(self, s: &mut ShapeInst, ppp: f32, alpha: f32) {
        let k = self.scale;
        let by = self.offset * ppp;
        s.rect = self.pixels(s.rect, ppp);
        s.clip = self.pixels(s.clip, ppp);
        s.corners = s.corners.map(|r| r * k);
        match s.kind {
            // Two edges of a color, and angles.
            GLYPH if s.radius[1] > 0.0 => s.radius = [s.radius[0] * k + by.x, s.radius[1] * k],
            ARC => {}
            _ => s.radius = s.radius.map(|r| r * k),
        }
        if !matches!(s.kind, LINEAR | RADIAL) {
            s.stroke *= k;
            s.soft *= k;
        }
        s.color[3] *= alpha;
        match s.kind {
            LEANING => s.color2[2] *= k,
            SOFT_IMAGE => (s.color2[0], s.color2[1]) = (s.color2[0] * k, s.color2[1] * k),
            WAVES => {}
            _ => s.color2[3] *= alpha,
        }
    }

    fn mask(self, m: &mut MaskInst, ppp: f32) {
        let k = self.scale;
        m.rect = self.pixels(m.rect, ppp);
        m.radius = m.radius.map(|r| r * k);
        m.feather = m.feather.map(|r| r * k);
        m.corners = m.corners.map(|r| r * k);
        m.soft *= k;
    }

    fn pixels(self, [a, b, c, d]: [f32; 4], ppp: f32) -> [f32; 4] {
        let (k, by) = (self.scale, self.offset * ppp);
        [a * k + by.x, b * k + by.y, c * k + by.x, d * k + by.y]
    }
}

/// What was painted between two moments of a frame, in all layers.
#[derive(Clone, Debug, Default)]
pub struct Span {
    /// The layer, and its elements from and to.
    layers: Vec<(usize, usize, usize)>,
    /// Numbers of the masks, from this one on (without it) to the other.
    masks: (u32, u32),
}

impl Span {
    /// How many shapes it has.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.layers.iter().map(|l| l.2 - l.1).sum()
    }

    fn has(&self, layer: usize, i: usize) -> bool {
        self.layers.iter().any(|&(l, from, to)| l == layer && (from..to).contains(&i))
    }
}

/// A copy of what was painted. It costs no texture, only the list of its shapes.
#[derive(Default)]
pub struct Still {
    /// Shape, texture, and whether it keeps its opacity.
    shapes: Vec<(ShapeInst, ImageId, bool)>,
    masks: Vec<MaskInst>,
    ppp: f32,
    atlas: u32,
    resets: u32,
}

impl Still {
    /// Nothing was painted, or it was glass.
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    /// What does not fade is whole again where the edge of a list had cut it, and lies above the bar that had covered it
    /// there. Its masks still count.
    pub fn uncut(&mut self) {
        self.shapes.iter_mut().filter(|s| s.2).for_each(|s| s.0.clip = EVERYWHERE);
        self.shapes.sort_by_key(|s| s.2);
    }

    /// Forgets all but the uppermost shapes. What was kept while something else was still leaving has that in it too, and
    /// would grow with every interruption.
    pub fn keep_last(&mut self, count: usize) {
        if self.shapes.len() <= count {
            return;
        }
        self.shapes.drain(..self.shapes.len() - count);
        let mut used = vec![false; self.masks.len() + 1];
        self.shapes.iter().for_each(|s| used[s.0.mask as usize] = true);
        // A mask comes after the one around it.
        for i in (0..self.masks.len()).rev().filter(|&i| used[i + 1]).collect::<Vec<_>>() {
            let mut i = i;
            while self.masks[i].parent != 0 && !used[self.masks[i].parent as usize] {
                used[self.masks[i].parent as usize] = true;
                i = self.masks[i].parent as usize - 1;
            }
        }
        used[0] = false;
        let mut number = 0;
        let new: Vec<u32> = used
            .iter()
            .map(|u| {
                if *u {
                    number += 1;
                    number
                } else {
                    0
                }
            })
            .collect();
        let mut i = 0;
        self.masks.retain(|_| {
            i += 1;
            used[i]
        });
        self.masks.iter_mut().for_each(|m| m.parent = new[m.parent as usize]);
        self.shapes.iter_mut().for_each(|s| s.0.mask = new[s.0.mask as usize]);
    }
}

impl Context {
    /// The beginning of a [`Span`].
    pub fn paint_mark(&self) -> Span {
        let layers = self.paint.layers.iter().enumerate().map(|(i, l)| (i, 0, l.len())).collect();
        Span { layers, masks: (0, self.paint.data.masks.len() as u32) }
    }

    /// Everything painted since `mark`.
    pub fn painted_since(&self, mark: &Span) -> Span {
        let start = |i: usize| mark.layers.get(i).map_or(0, |l| l.2);
        let layers = self.paint.layers.iter().enumerate().map(|(i, l)| (i, start(i), l.len()));
        Span {
            layers: layers.filter(|l| l.2 > l.1).collect(),
            masks: (mark.masks.1, self.paint.data.masks.len() as u32),
        }
    }

    /// Moves, scales and fades what was painted in this frame, all but `except`. Areas that react stay where they were
    /// laid out.
    pub fn place_painted(&mut self, span: &Span, place: Place, alpha: f32, except: Option<&Span>) {
        let ppp = self.pixels_per_point;
        let apart = except.map_or((0, 0), |s| s.masks);
        for i in (span.masks.0..span.masks.1).filter(|i| !(apart.0..apart.1).contains(i)) {
            place.mask(&mut self.paint.data.masks[i as usize], ppp);
        }
        for &(layer, from, to) in &span.layers {
            for i in (from..to).filter(|&i| !except.is_some_and(|s| s.has(layer, i))) {
                if let Some(s) = self.paint.layers[layer].get_mut(i) {
                    place.shape(s, ppp, alpha);
                }
            }
        }
    }

    /// The same as [`Still::uncut`] for what was painted in this frame.
    pub fn uncut_painted(&mut self, span: &Span) {
        for &(layer, from, to) in &span.layers {
            for i in from..to {
                if let Some(s) = self.paint.layers[layer].get_mut(i) {
                    s.clip = EVERYWHERE;
                }
            }
        }
    }

    /// Draws only this part of the frame, but all of the layer `but`, which hides the rest. What is copied from the frame
    /// later is whole.
    pub fn show_within(&mut self, area: Rect, but: usize) {
        self.paint.within =
            Some(([area.min.x, area.min.y, area.max.x, area.max.y].map(|v| v * self.pixels_per_point), but));
    }

    /// Moves, scales and fades everything a layer shows in this frame. For a layer that has its masks to itself.
    pub fn place_layer(&mut self, layer: usize, place: Place, alpha: f32) {
        let ppp = self.pixels_per_point;
        let mut masks = Vec::new();
        for i in 0..self.paint.layers[layer].len() {
            let Some(s) = self.paint.layers[layer].get_mut(i) else { continue };
            place.shape(s, ppp, alpha);
            let mut mask = s.mask;
            while mask != 0 && !masks.contains(&mask) {
                masks.push(mask);
                mask = self.paint.data.masks[mask as usize - 1].parent;
            }
        }
        for mask in masks {
            place.mask(&mut self.paint.data.masks[mask as usize - 1], ppp);
        }
    }

    /// Hides what lies wholly inside `area`: a cover that is on its way there.
    pub fn hide_painted(&mut self, span: &Span, area: Rect) {
        let ppp = self.pixels_per_point;
        let inside = |[a, b, c, d]: [f32; 4]| {
            let r = Rect { min: vec2(a, b) * (1.0 / ppp), max: vec2(c, d) * (1.0 / ppp) };
            r.min.x >= area.min.x && r.min.y >= area.min.y && r.max.x <= area.max.x && r.max.y <= area.max.y
        };
        for &(layer, from, to) in &span.layers {
            for i in from..to {
                if let Some(s) = self.paint.layers[layer].get_mut(i).filter(|s| inside(s.rect)) {
                    Place::HERE.shape(s, ppp, 0.0);
                }
            }
        }
    }

    /// Keeps what a span of this frame shows.
    pub fn still(&self, span: &Span, solid: Option<&Span>) -> Still {
        self.copy(&self.paint.layers, &self.paint.data.masks, span, solid)
    }

    /// The whole frame before this one. What `solid` has does not fade.
    pub fn last_frame(&self, solid: Option<&Span>) -> Still {
        let (layers, masks) = &self.paint.last;
        let layers = layers.iter().enumerate().map(|(i, l)| (i, 0, l.len())).filter(|l| l.2 > 0).collect();
        self.last_still(&Span { layers, masks: (0, masks.len() as u32) }, solid)
    }

    /// Keeps what a span of the frame before this one showed.
    pub fn last_still(&self, span: &Span, solid: Option<&Span>) -> Still {
        self.copy(&self.paint.last.0, &self.paint.last.1, span, solid)
    }

    fn copy(&self, layers: &[LayerList], masks: &[MaskInst], span: &Span, solid: Option<&Span>) -> Still {
        let (first, end) = span.masks;
        let inside = |mask: u32| if mask > first && mask <= end { mask - first } else { 0 };
        let mut order = span.layers.clone();
        order.sort_by_key(|&(i, ..)| self.layer_place(i));
        let mut still = Still {
            ppp: self.pixels_per_point,
            atlas: self.text.atlas_size,
            resets: self.text.resets,
            masks: masks.get(first as usize..end as usize).unwrap_or_default().to_vec(),
            shapes: Vec::with_capacity(order.iter().map(|l| l.2 - l.1).sum()),
        };
        still.masks.iter_mut().for_each(|m| m.parent = inside(m.parent));
        for (layer, from, to) in order {
            let Some(list) = layers.get(layer) else { continue };
            for i in from..to.min(list.len()) {
                let Some((s, image)) = list.get(i) else { continue };
                let shape = ShapeInst { mask: inside(s.mask), ..*s };
                still.shapes.push((shape, image, solid.is_some_and(|s| s.has(layer, i))));
            }
        }
        still
    }

    /// Paints it into `layer`, inside of `mask`. With a `clip` that one counts instead of those the elements had.
    /// What lies wholly inside of `behind` is left out, because something solid comes above it.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_still(
        &mut self,
        still: &Still,
        layer: usize,
        mask: u32,
        place: Place,
        alpha: f32,
        clip: Option<Rect>,
        behind: Option<Rect>,
    ) {
        let ppp = self.pixels_per_point;
        if still.ppp != ppp {
            return;
        }
        let base = self.paint.data.masks.len() as u32;
        self.paint.data.masks.extend(still.masks.iter().map(|m| {
            let mut m = *m;
            place.mask(&mut m, ppp);
            m.parent = if m.parent == 0 { mask } else { m.parent + base };
            m
        }));
        // The glyphs keep their pixels when their texture grows, and lose them when it starts over.
        let grown = still.atlas as f32 / self.text.atlas_size as f32;
        let lost = still.resets != self.text.resets;
        let pixels = |c: Rect| [c.min.x, c.min.y, c.max.x, c.max.y].map(|v| v * ppp);
        let (clip, behind) = (clip.map(pixels), behind.map(pixels));
        let covered = |s: &ShapeInst| {
            let [a, b, c, d] = s.rect;
            let [e, f, g, h] = s.clip;
            behind.is_some_and(|r| {
                s.soft == 0.0 && a.max(e) >= r[0] && b.max(f) >= r[1] && c.min(g) <= r[2] && d.min(h) <= r[3]
            })
        };
        let list = &mut self.paint.layers[layer];
        for (s, image, solid) in &still.shapes {
            let mut s = *s;
            if s.kind == GLYPH {
                if lost {
                    continue;
                }
                s.uv = s.uv.map(|v| v * grown);
            }
            place.shape(&mut s, ppp, if *solid { 1.0 } else { alpha });
            s.clip = clip.unwrap_or(s.clip);
            if covered(&s) {
                continue;
            }
            s.mask = if s.mask == 0 { mask } else { s.mask + base };
            list.add(s, *image);
        }
    }

    /// Paints it as it was, everywhere but in the circle that fills `hole`.
    pub fn paint_around(&mut self, still: &Still, layer: usize, hole: Rect) {
        let ppp = self.pixels_per_point;
        if still.ppp != ppp {
            return;
        }
        let round = Corner::Circular(hole.width() / 2.0);
        let mask = self.painter(layer, hole).add_mask(hole, round, true, Default::default());
        // To ask for the circle in each pixel of the window takes the graphics card longer than all the rest. So only what
        // is near its edge has the masks with it.
        let base = [self.paint.data.masks.len() as u32, (self.paint.data.masks.len() + still.masks.len()) as u32];
        for (base, around) in base.into_iter().zip([0, mask]) {
            let moved = |m: &MaskInst| MaskInst { parent: if m.parent == 0 { around } else { m.parent + base }, ..*m };
            self.paint.data.masks.extend(still.masks.iter().map(moved));
        }
        let masked = |mask_of: u32, near: bool| match (mask_of, near) {
            (0, near) => mask * u32::from(near),
            (m, near) => m + base[usize::from(near)],
        };
        let grown = still.atlas as f32 / self.text.atlas_size as f32;
        let lost = still.resets != self.text.resets;
        let (mid, radius) = (hole.center() * ppp, hole.width() / 2.0 * ppp);
        // The square around it, and the one in it, where nothing is to be seen.
        let far = (radius + 1.0).ceil();
        let square = |half: f32| [mid.x - half, mid.y - half, mid.x + half, mid.y + half];
        let outer = square(far).map(f32::round);
        let inner = square((radius * std::f32::consts::FRAC_1_SQRT_2 - 2.0).max(0.0)).map(f32::round);
        let list = &mut self.paint.layers[layer];
        for (s, image, _) in &still.shapes {
            let mut s = *s;
            if s.kind == GLYPH {
                if lost {
                    continue;
                }
                s.uv = s.uv.map(|v| v * grown);
            }
            let of = s.mask;
            let whole = s.turn != 0.0 || s.kind == LEANING;
            let e = s.soft * 2.5 + s.stroke + 1.0;
            let seen = if whole {
                s.clip
            } else {
                let [a, b, c, d] = s.rect;
                overlap([a.min(c) - e, b.min(d) - e, a.max(c) + e, b.max(d) + e], s.clip)
            };
            if empty(seen) {
                continue;
            }
            let near = overlap(seen, outer);
            if empty(near) && !whole {
                s.mask = masked(of, false);
                list.add(s, *image);
            } else if whole || (seen[2] - seen[0]) * (seen[3] - seen[1]) < SMALL {
                if whole || around(seen, inner).next().is_some() {
                    s.mask = masked(of, true);
                    list.add(s, *image);
                }
            } else {
                let far = around(seen, outer).map(|part| (part, false));
                for (clip, near) in far.chain(around(near, inner).map(|part| (part, true))) {
                    list.add(ShapeInst { clip, mask: masked(of, near), ..s }, *image);
                }
            }
        }
    }
}

/// In pixels of the screen. To cut a smaller shape into parts takes longer than to draw it.
const SMALL: f32 = 100.0 * 100.0;

fn overlap(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

fn empty(a: [f32; 4]) -> bool {
    a[0] >= a[2] || a[1] >= a[3]
}

/// What of `all` lies above, left, right and below of `hole`.
fn around(all: [f32; 4], hole: [f32; 4]) -> impl Iterator<Item = [f32; 4]> {
    let [a, b, c, d] = all;
    let [e, f, g, h] = hole;
    [[a, b, c, d.min(f)], [a, b.max(f), c.min(e), d.min(h)], [a.max(g), b.max(f), c, d.min(h)], [a, b.max(h), c, d]]
        .into_iter()
        .filter(|part| !empty(*part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::context::{Id, Order};
    use crate::geometry::rect;

    fn frame(ctx: &mut Context, at: f64, f: impl FnOnce(&mut Context, usize)) {
        ctx.begin_frame(vec2(400., 300.), 2.0, at, &[]);
        let layer = ctx.layer(Id::new("page"), Order::Content);
        f(ctx, layer);
        ctx.end_frame();
    }

    #[test]
    fn the_last_frame_is_painted_again_inside_another_mask() {
        let mut ctx = Context::new();
        let area = rect(0., 0., 400., 300.);
        let mut span = Span::default();
        frame(&mut ctx, 0., |ctx, layer| {
            let panel = ctx.painter(layer, area).add_mask(area, 8., false, Default::default());
            let mark = ctx.paint_mark();
            let mut p = ctx.painter(layer, area);
            p.mask = panel;
            let inner = p.add_mask(rect(10., 10., 50., 50.), 0., false, Default::default());
            p.fill(rect(20., 20., 10., 10.), Corner::Circular(2.), Color::WHITE);
            p.with_mask(inner, |p| p.fill(rect(30., 20., 10., 10.), 0., Color::WHITE));
            span = ctx.painted_since(&mark);
        });
        frame(&mut ctx, 0.1, |ctx, layer| {
            let still = ctx.last_still(&span, None);
            assert_eq!((still.shapes.len(), still.masks.len()), (2, 1));
            let reveal = ctx.painter(layer, area).add_mask(rect(0., 0., 100., 100.), 0., false, Default::default());
            let half = Place { scale: 0.5, offset: vec2(10., 0.) };
            ctx.paint_still(&still, layer, reveal, half, 0.5, None, None);
            let list = &ctx.paint.layers[layer];
            let one = *list.get(0).unwrap().0;
            // In pixels: 20 points at a scale of two, halved, and ten points to the right.
            assert_eq!(one.rect, [40., 20., 50., 30.]);
            assert_eq!((one.radius, one.color[3], one.mask), ([2., 2.], 0.5, reveal));
            assert_eq!(list.get(1).unwrap().0.mask, reveal + 1);
            assert_eq!(ctx.paint.data.masks[reveal as usize].parent, reveal);
        });
    }

    #[test]
    fn what_is_kept_can_be_cut_down_and_what_is_covered_is_not_painted() {
        let mut ctx = Context::new();
        let area = rect(0., 0., 400., 300.);
        frame(&mut ctx, 0., |ctx, layer| {
            let mut p = ctx.painter(layer, area);
            let lost = p.add_mask(area, 1., false, Default::default());
            p.with_mask(lost, |p| p.fill(rect(0., 0., 10., 10.), 0., Color::WHITE));
            let outer = p.add_mask(area, 2., false, Default::default());
            p.mask = outer;
            let inner = p.add_mask(area, 3., false, Default::default());
            p.with_mask(inner, |p| p.fill(rect(20., 20., 10., 10.), 0., Color::WHITE));
            p.fill(rect(200., 200., 10., 10.), 0., Color::WHITE);
        });
        frame(&mut ctx, 0.1, |ctx, layer| {
            let mut still = ctx.last_frame(None);
            still.keep_last(2);
            assert_eq!((still.shapes.len(), still.masks.len()), (2, 2));
            let mask = |i: usize| still.shapes[i].0.mask;
            assert_eq!((mask(0), mask(1), still.masks[1].parent, still.masks[0].parent), (2, 1, 1, 0));
            ctx.paint_still(&still, layer, 0, Place::HERE, 1., None, Some(rect(10., 10., 50., 50.)));
            assert_eq!(ctx.paint.layers[layer].len(), 1);
        });
    }

    #[test]
    fn around_a_circle_only_what_is_near_it_is_masked() {
        let mut ctx = Context::new();
        let area = rect(0., 0., 400., 300.);
        frame(&mut ctx, 0., |ctx, layer| {
            let mut p = ctx.painter(layer, area);
            p.fill(area, 0., Color::WHITE);
            p.fill(rect(0., 0., 50., 300.), 0., Color::WHITE);
            // Wholly in it, partly in it, and one with a mask of its own beside it.
            p.fill(rect(190., 140., 20., 20.), 0., Color::WHITE);
            p.fill(rect(245., 140., 10., 10.), 0., Color::WHITE);
            let own = p.add_mask(area, 3., false, Default::default());
            p.with_mask(own, |p| p.fill(rect(380., 0., 10., 10.), 0., Color::WHITE));
        });
        frame(&mut ctx, 0.1, |ctx, layer| {
            let still = ctx.last_frame(None);
            ctx.paint_around(&still, layer, rect(150., 100., 100., 100.));
            let list = &ctx.paint.layers[layer];
            let all: Vec<_> = (0..list.len()).map(|i| *list.get(i).unwrap().0).collect();
            let masks: Vec<_> = all.iter().map(|s| s.mask).collect();
            assert_eq!(masks, [0, 0, 0, 0, 1, 1, 1, 1, 0, 1, 2]);
            // Together the parts are the window without the square in the circle, and none lies on another.
            let size = |c: [f32; 4]| (c[2] - c[0]) * (c[3] - c[1]);
            let half = (100. * std::f32::consts::FRAC_1_SQRT_2 - 2.).round();
            assert_eq!(all[..8].iter().map(|s| size(s.clip)).sum::<f32>(), 800. * 600. - 4. * half * half);
        });
    }

    #[test]
    fn a_part_of_a_frame_is_drawn_and_all_of_it_is_kept() {
        let mut ctx = Context::new();
        let area = rect(0., 0., 400., 300.);
        frame(&mut ctx, 0., |ctx, layer| {
            let mut p = ctx.painter(layer, area);
            p.fill(rect(0., 0., 10., 10.), 0., Color::WHITE);
            p.fill(rect(100., 0., 50., 50.), 0., Color::WHITE);
            p.clip = rect(200., 0., 50., 50.);
            p.fill(area, 0., Color::WHITE);
            let above = ctx.layer(Id::new("above"), Order::Tooltip);
            ctx.painter(above, area).fill(area, 0., Color::WHITE);
            ctx.show_within(rect(90., 0., 30., 30.), above);
        });
        let clips: Vec<_> = ctx.paint.data.shapes.iter().map(|s| s.clip).collect();
        assert_eq!((clips.len(), clips[0][2..].to_vec()), (3, vec![240., 60.]), "what does not lie in it is left out");
        assert_eq!(clips[2], [0., 0., 800., 600.]);
        frame(&mut ctx, 0.1, |ctx, _| assert_eq!(ctx.last_frame(None).shapes.len(), 4));
        assert_eq!(ctx.paint.data.shapes.len(), 0, "it is for one frame");
        // Nothing is painted there any more, so there is nothing to keep room for.
        frame(&mut ctx, 0.2, |_, _| {});
        frame(&mut ctx, 0.3, |_, _| {});
        assert!(ctx.paint.layers.iter().all(|l| l.shapes.capacity() == 0));
    }

    #[test]
    fn what_a_list_has_cut_off_can_be_whole_again() {
        let mut ctx = Context::new();
        let (mut page, mut cover) = (Span::default(), Span::default());
        frame(&mut ctx, 0., |ctx, layer| {
            let mark = ctx.paint_mark();
            ctx.painter(layer, rect(0., 50., 400., 250.)).fill(rect(0., 20., 10., 60.), 0., Color::WHITE);
            let inner = ctx.paint_mark();
            ctx.painter(layer, rect(0., 50., 400., 250.)).fill(rect(20., 20., 60., 60.), 0., Color::WHITE);
            cover = ctx.painted_since(&inner);
            ctx.painter(layer, rect(0., 50., 400., 250.)).fill(rect(0., 50., 400., 20.), 0., Color::BLACK);
            page = ctx.painted_since(&mark);
            let mut still = ctx.still(&page, Some(&cover));
            still.uncut();
            let clips: Vec<_> = still.shapes.iter().map(|s| s.0.clip).collect();
            assert_eq!((clips[0][1], clips[1][1], clips[2]), (100., 100., EVERYWHERE), "it is the uppermost");
            ctx.uncut_painted(&cover);
            assert_eq!(ctx.paint.layers[layer].get(0).unwrap().0.clip[1], 100.);
            assert_eq!(ctx.paint.layers[layer].get(1).unwrap().0.clip, EVERYWHERE);
        });
    }

    #[test]
    fn a_painted_page_moves_as_a_whole_and_its_cover_stays_solid() {
        let mut ctx = Context::new();
        let area = rect(0., 0., 400., 300.);
        frame(&mut ctx, 0., |ctx, layer| {
            ctx.painter(layer, area).fill(rect(0., 0., 10., 10.), 0., Color::WHITE);
            let mark = ctx.paint_mark();
            ctx.painter(layer, area).fill(rect(10., 0., 10., 10.), 0., Color::WHITE);
            let cover = ctx.paint_mark();
            ctx.painter(layer, area).fill(rect(100., 40., 200., 200.), 0., Color::WHITE);
            let cover = ctx.painted_since(&cover);
            let page = ctx.painted_since(&mark);
            let to = rect(20., 20., 50., 50.);
            let place = Place::onto(rect(100., 40., 200., 200.), to);
            ctx.place_painted(&page, place, 0.25, Some(&cover));
            ctx.place_painted(&cover, place, 1., None);
            let list = &ctx.paint.layers[layer];
            assert_eq!(list.get(0).unwrap().0.rect, [0., 0., 20., 20.]);
            assert_eq!(list.get(1).unwrap().0.color[3], 0.25);
            let s = list.get(2).unwrap().0;
            assert_eq!((s.rect, s.color[3]), ([40., 40., 140., 140.], 1.));
        });
    }
}
