//! The line of a song with its shape, thick where the song is loud, and the handle with the shape of Grave's eyes. Both
//! are ours, and a theme asks for them: `docs/themes.md`.

use crate::motion::{self, Curve};
use crate::theme::{self, DARK, DISABLED, GREEN};
use crate::View;
use gravify_model::{Uri, UriKind};
use gravify_state::{Action, PlayingKind, Query};
use rust_glass::prelude::*;
use rust_glass::{Id, Painter};
use std::sync::Arc;

/// What a handle moves along.
pub(crate) enum Line {
    /// The volume, a setting.
    Value,
    /// A song, how loud its parts are, and how far the line has come from an even one to that, 0 to 1.
    Song(Option<(Arc<[u8]>, f32)>),
}

impl Line {
    /// For the song that plays now. It is even until it is known how loud the song is, and for podcasts and ads.
    pub fn song(ui: &mut Ui, v: &mut View) -> Self {
        let known = v.app.settings.loudness_line && theme::trails();
        let song = v.app.player.playing.as_ref().filter(|s| known && s.kind != PlayingKind::Ad).map(|s| s.item.uri());
        let is_song = |u: &Uri| matches!(u.kind(), UriKind::Track | UriKind::Local);
        let song = song.filter(|u| is_song(u));
        let shape = song.cloned().and_then(|song| {
            // The next one is asked for early, so that its line is there when it begins.
            let next = v.app.player.upcoming().first().map(|row| row.item.uri().clone());
            let shape = v.app.store.shapes.view(&song).ready().cloned().flatten();
            for song in next.filter(is_song).into_iter().chain([song]) {
                v.act(Action::Want(Query::Shape(song)));
            }
            shape.filter(|s| !s.is_empty())
        });
        let to = f32::from(u8::from(shape.is_some()));
        let grown = motion::transition(ui.ctx, Id::new("shape of the song"), to, motion::SHAPE, Curve::EASE_OUT);
        Self::Song(shape.map(|shape| (shape, grown)))
    }
}

/// The eye leans as those in the icon do.
const LEAN: f32 = 12.5 * std::f32::consts::PI / 180.;
/// Before it is turned.
const EYE: Vec2 = vec2(5., 16.);
/// Between the eye and the line on both sides of it.
const GAP: f32 = 3.;
/// The line where the song is quietest, where it is loudest, and where nothing is known.
const THIN: f32 = 3.;
const THICK: f32 = 11.;
const EVEN: f32 = 4.;
/// How much thicker the line may get from one pixel to the next.
const SLOPE: f32 = 1.2;

/// A bar that leans like the eyes. `size` is what it has before it is turned.
pub(crate) fn eye(p: &mut Painter, center: Vec2, size: Vec2, color: Color) {
    p.turned(LEAN, |p| p.fill(Rect::from_center_size(center, size), size.x * 0.32, color));
}

/// On a switch that is on by this much.
pub(super) fn on_switch(on: f32) -> Color {
    DARK.text.lerp(*theme::KNOB, on)
}

/// One end of a piece of the line.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Round,
    /// Along the eye.
    Lean,
}

/// Paints a line of changing thickness, one column of pixels after the other. Columns of one height become one shape.
struct Pen<'a, 'b> {
    p: &'a mut Painter<'b>,
    /// Pixels in a point.
    scale: f32,
    /// Where the eye has its center.
    axis: f32,
    color: Color,
}

impl Pen<'_, '_> {
    /// `thick` gives the thickness at a column, counted from `from`.
    fn draw(&mut self, [from, to]: [f32; 2], ends: [End; 2], thick: impl Fn(usize) -> f32) {
        if to <= from {
            return;
        }
        let (scale, axis, lean) = (self.scale, self.axis, LEAN.tan());
        let first = (from * scale).floor() as i32;
        let last = (to * scale).ceil() as i32;
        let mut run: Option<([f32; 2], f32, f32)> = None;
        for column in first..last {
            let x = [column as f32 / scale, (column + 1) as f32 / scale];
            let middle = (x[0] + x[1]) / 2.;
            let mut t = thick((column - first) as usize);
            for (end, away) in ends.into_iter().zip([middle - from, to - middle]) {
                let r = t / 2.;
                if end == End::Round && away < r {
                    t = 2. * (r * r - (r - away.max(0.)).powi(2)).sqrt();
                }
            }
            let t = (t * scale * 4.).round() / (scale * 4.);
            let [top, bottom] = [self.axis - t / 2., self.axis + t / 2.];
            // How much of the column the ends leave at its upper and at its lower corner.
            let wide = x[1] - x[0];
            let left = |y: f32| match ends[0] {
                End::Round => (x[1] - from) / wide,
                End::Lean => (x[1] - from + (y - axis) * lean) / wide,
            };
            let right = |y: f32| match ends[1] {
                End::Round => (to - x[0]) / wide,
                End::Lean => (to - x[0] - (y - axis) * lean) / wide,
            };
            let part = |y: f32| left(y).min(right(y));
            if part(top).min(part(bottom)) >= 1. {
                match &mut run {
                    Some((span, a, b)) if *a == top && *b == bottom => span[1] = x[1],
                    _ => self.flush(run.replace((x, top, bottom))),
                }
                continue;
            }
            self.flush(run.take());
            self.cut(x, [top, bottom], part);
        }
        self.flush(run);
    }

    fn flush(&mut self, run: Option<([f32; 2], f32, f32)>) {
        if let Some(([left, right], top, bottom)) = run {
            self.p.fill(rect(left, top, right - left, bottom - top), 0., self.color);
        }
    }

    /// A column that an end goes through. `part` is a straight line along it, so a gradient draws it as it is.
    fn cut(&mut self, [left, right]: [f32; 2], [top, bottom]: [f32; 2], part: impl Fn(f32) -> f32) {
        let (a, b) = (part(top), part(bottom));
        // Where it is 0 and 1.
        let at = |value: f32| if a == b { top } else { top + (value - a) / (b - a) * (bottom - top) };
        let mut stops = [top, at(0.).clamp(top, bottom), at(1.).clamp(top, bottom), bottom];
        stops.sort_by(f32::total_cmp);
        for y in stops.windows(2).filter(|y| y[1] - y[0] > 0.01) {
            let [from, to] = [y[0], y[1]].map(|y| self.color.fade(part(y).clamp(0., 1.)));
            if from.a.max(to.a) > 0. {
                self.p.gradient(rect(left, y[0], right - left, y[1] - y[0]), 0., from, to, vec2(0., 1.));
            }
        }
    }
}

/// The thickness of each of `columns` parts of the line.
fn heights(shape: &[u8], grown: f32, columns: usize, [thin, thick]: [f32; 2], step: f32) -> Vec<f32> {
    let last = shape.len().saturating_sub(1);
    let mut all: Vec<f32> = (0..columns)
        .map(|column| {
            let at = ((column as f32 + 0.5) / columns as f32 * shape.len() as f32 - 0.5).clamp(0., last as f32);
            let level = |i: usize| f32::from(shape[i.min(last)]) / 255.;
            let part = level(at as usize) + (level(at as usize + 1) - level(at as usize)) * at.fract();
            EVEN + (thin + (thick - thin) * part.powf(1.2) - EVEN) * grown
        })
        .collect();
    for i in 1..all.len() {
        all[i] = all[i].min(all[i - 1] + step);
    }
    for i in (1..all.len()).rev() {
        all[i - 1] = all[i - 1].min(all[i] + step);
    }
    all
}

/// The column of the line that a piece from `left` begins with. Both are put on the pixels before they are compared, as
/// `Pen::draw` does it, so the shape stays where it is while the handle moves.
fn first_column(left: f32, line: f32, scale: f32) -> usize {
    ((left * scale).floor() - (line * scale).floor()).max(0.) as usize
}

/// Where a line of `thick` points around `y` has its edges on the pixels, as its middle.
fn sharp(y: f32, thick: f32, scale: f32) -> (f32, f32) {
    let pixels = (thick * scale).round().max(1.);
    (((y * scale - pixels / 2.).round() + pixels / 2.) / scale, pixels / scale)
}

pub(crate) struct Rail {
    pub area: Rect,
    /// How far along the handle is, 0 to 1.
    pub value: f32,
    pub line: Line,
    /// The pointer or the keyboard is there.
    pub active: bool,
    pub enabled: bool,
    pub right_to_left: bool,
}

/// Draws the line and its handle as the theme wants them. False when it wants them as in the original.
pub(crate) fn rail(ui: &mut Ui, v: &mut View, r: Rail) -> bool {
    let (handle, trails) = (theme::eyes(), theme::trails());
    let song = matches!(r.line, Line::Song(_));
    if !handle && !(song && trails) {
        return false;
    }
    let (area, scale) = (r.area, ui.ctx.pixels_per_point);
    let x = if r.right_to_left { area.max.x - r.value * area.width() } else { area.min.x + r.value * area.width() };
    let shape = match r.line {
        Line::Song(shape) if trails => shape,
        _ => None,
    };
    // A high rail makes the most of a song whose shape is known, and stays the usual line for all others.
    let more = (area.height() - 12.).max(0.);
    let thickest = THICK + more * 0.75;
    let size = EYE + vec2(0., more * shape.as_ref().map_or(0., |s| s.1));
    let slope = SLOPE * thickest / THICK;
    let (axis, usual) = sharp(area.center().y, if shape.is_some() { THIN } else { EVEN }, scale);
    // A line that belongs to a song shows where it is, also when nobody is about to move it.
    let shown = r.enabled && (song || r.active);
    let ink = match (r.enabled, r.active && !(song && trails)) {
        (false, _) => DARK.text.alpha(DISABLED),
        (_, true) => *GREEN,
        _ => DARK.text,
    };
    let (away, end) = match (shown, handle) {
        (true, true) => (size.x / 2. / LEAN.cos() + GAP, End::Lean),
        _ => (0., End::Round),
    };
    let columns = ((area.width() * scale).round() as usize).max(1);
    let heights = shape.map(|(shape, grown)| heights(&shape, grown, columns, [usual, thickest], slope / scale));
    let from = |left: f32| first_column(left, area.min.x, scale);
    let thick = |column: usize| {
        let Some(heights) = &heights else { return usual };
        let at = if r.right_to_left { columns.saturating_sub(1 + column) } else { column };
        heights.get(at).or(heights.last()).copied().unwrap_or(usual)
    };
    let mut painter = ui.painter();
    let mut pen = Pen { p: &mut painter, scale, axis, color: DARK.text.alpha(0.2) };
    let (left, right) = ([area.min.x, x - away], [x + away, area.max.x]);
    let (sides, before, after) = ([End::Round, end], [left, right], [right, left]);
    let mirror = |ends: [End; 2]| if r.right_to_left { [ends[1], ends[0]] } else { ends };
    let [played, rest] = if r.right_to_left { after } else { before };
    // Without a handle the played part lies on the line, as it does in the original.
    let rest = if away > 0. { rest } else { [area.min.x, area.max.x] };
    let rest_ends = if away > 0. { mirror([end, End::Round]) } else { [End::Round; 2] };
    // What is still to come has the same shape, only paler.
    let start = from(rest[0]);
    pen.draw(rest, rest_ends, |column| thick(start + column));
    if r.value > 0. {
        pen.color = ink;
        let start = from(played[0]);
        pen.draw(played, mirror(sides), |column| thick(start + column));
    }
    if shown {
        let color = if song { *GREEN } else { DARK.text };
        let area = Rect::from_center_size(vec2(x, axis), if handle { size } else { Vec2::splat(12.) });
        if handle {
            eye(&mut painter, area.center(), size, color);
        } else if r.active && r.enabled {
            painter.fill(area, 6., DARK.text);
        }
        if handle || r.active {
            v.mark(ui, "progress-bar-knob", area);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_thick_where_the_song_is_loud_and_grows_out_of_an_even_one() {
        let shape: Vec<u8> = (0..400).map(|i| if (100..200).contains(&i) { 255 } else { 0 }).collect();
        let line = heights(&shape, 1., 800, [THIN, THICK], SLOPE);
        assert_eq!((line[60], line[300], line[700]), (THIN, THICK, THIN));
        assert!(line.iter().all(|t| (THIN..=THICK).contains(t)));
        assert!(line.windows(2).all(|w| (w[0] - w[1]).abs() <= SLOPE + 0.001), "no steps");
        assert!(heights(&shape, 0., 800, [THIN, THICK], SLOPE).iter().all(|t| *t == EVEN));
        assert_eq!(heights(&[255], 1., 3, [THIN, THICK], SLOPE), [THICK; 3]);
    }

    #[test]
    fn the_shape_stays_where_it_is_while_the_handle_moves() {
        for scale in [1., 1.25, 1.5, 2.] {
            for line in [832., 832.3, 832.5, 832.9] {
                // The pixel that the first column of the line is drawn at, seen from each place of the handle.
                let origin = |left: f32| (left * scale).floor() as i32 - first_column(left, line, scale) as i32;
                for step in 0..400 {
                    let left = line + step as f32 * 0.1;
                    assert_eq!(origin(left), origin(line), "{scale} {line} {left}");
                }
            }
        }
    }

    #[test]
    fn a_line_lies_on_whole_pixels() {
        for scale in [1., 1.25, 1.5, 2.] {
            for y in [440., 440.4, 441.7] {
                for thick in [THIN, EVEN] {
                    let (middle, thick) = sharp(y, thick, scale);
                    for edge in [middle - thick / 2., middle + thick / 2.] {
                        assert!((edge * scale - (edge * scale).round()).abs() < 0.001, "{scale} {y} {edge}");
                    }
                }
            }
        }
    }
}
