//! What the editor offers for a picture of the user: how large it is, where it sits and whether it moves. Each of them is
//! only there when it does something.

use super::color;
use super::editor::{choices, label, note};
use crate::theme::{radius, Text, DARK, TEXT_NEGATIVE};
use crate::words::t;
use crate::View;
use gravify_state::theme::{PictureMoves, PictureSize, Style};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;

/// The most that the small picture has.
const ROOM: Vec2 = vec2(208., 130.);
/// A picture that is longer than this is drawn shorter there.
const SLIM: f32 = 6.;
/// So close to the middle it goes there by itself, and so far it goes with a key.
const MIDDLE: f32 = 0.04;
const STEP: f32 = 0.05;

pub(super) fn draw(ui: &mut Ui, v: &mut View, left: f32, width: f32, style: &mut Style) {
    if v.local.look.backdrop.failed {
        let text = t("This picture can't be opened. gravify reads JPEG, PNG, GIF and WebP files of up to 256 MB.");
        return note(ui, v, left, width, "theme-picture-failed", text, *TEXT_NEGATIVE);
    }
    let Some((own, moves)) = v.local.look.backdrop.about.as_ref().map(|about| (about.own, about.moves)) else { return };
    let screen = ui.ctx.screen.size();
    let window = screen.x / screen.y;
    if (own.shape / window - 1.).abs() > 0.01 {
        let sizes = PictureSize::ALL;
        if let Some(new) = choices(ui, v, left, width, "Picture size", sizes, PictureSize::label, style.picture_size) {
            style.picture_size = new;
        }
        place(ui, v, left, width, style, [own.shape, window], own.edges.map(color));
    }
    if moves {
        let all = PictureMoves::ALL;
        if let Some(new) = choices(ui, v, left, width, "Movement", all, PictureMoves::label, style.picture_moves) {
            style.picture_moves = new;
        }
    }
}

/// The larger one of picture and window, and in it the place of the other one, which can be dragged.
fn place(ui: &mut Ui, v: &mut View, left: f32, width: f32, style: &mut Style, shapes: [f32; 2], edges: [Color; 4]) {
    let whole = style.picture_size == PictureSize::Whole;
    let [picture, window] = shapes;
    // A banner would be a line that nobody can take hold of.
    let picture = picture.clamp(1. / SLIM, SLIM);
    let (outer, inner) = if whole { (window, picture) } else { (picture, window) };
    let within = |room: Vec2, shape: f32| vec2(room.x.min(room.y * shape), room.y.min(room.x / shape));
    let row = label(ui, v, left, width, "Position");
    let size = within(vec2(ROOM.x.min(row.width()), ROOM.y), outer);
    let area = Rect::from_min_size(row.min + vec2(0., 6.), size);
    // Beside the picture, or below it where there is no room for all of it.
    let hint = v.fit(ui, t("Drag to move it."), Text::Marginal, row.width());
    let beside = area.max.x + 12. + hint.size.x <= row.max.x;
    let below = if beside { 0. } else { hint.size.y + 6. };
    ui.space((size.y + below + 12. - row.height()).max(0.));
    let inner = within(size, inner);
    let left_over = size - inner;
    let at =
        |place: [f32; 2]| Rect::from_min_size(area.min + vec2(left_over.x * place[0], left_over.y * place[1]), inner);

    let id = ui.make_id("theme-picture-place");
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Drag);
    if let Some(node) = ui.access(id, Role::Slider, area) {
        node.label = t("Position").into();
    }
    v.mark(ui, "theme-picture-place", area);
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let grabbed = Id::new("theme-picture-grabbed");
    let mut now = style.picture_at;
    if r.pressed {
        ui.ctx.set_focus(Some(id));
    }
    if let Some(pointer) = ui.ctx.input.pointer.filter(|_| r.held && !ui.ctx.input.canceled) {
        if r.pressed {
            let frame = at(now);
            let from = if frame.contains(pointer) { pointer - frame.center() } else { Vec2::ZERO };
            ui.ctx.set(grabbed, from);
        }
        let from = pointer - ui.ctx.try_get::<Vec2>(grabbed).unwrap_or(Vec2::ZERO) - inner / 2. - area.min;
        for (now, (from, room)) in now.iter_mut().zip([(from.x, left_over.x), (from.y, left_over.y)]) {
            if room > 0.5 {
                let to = (from / room).clamp(0., 1.);
                *now = if (to - 0.5).abs() < MIDDLE { 0.5 } else { (to * 100.).round() / 100. };
            }
        }
    }
    if r.focused {
        let keys = [(Key::Left, 0, -STEP), (Key::Right, 0, STEP), (Key::Up, 1, -STEP), (Key::Down, 1, STEP)];
        for (key, axis, step) in keys {
            let room = if axis == 0 { left_over.x } else { left_over.y };
            if room > 0.5 && ui.ctx.input.take_key(key) {
                now[axis] = ((now[axis] + step) * 100.).round().clamp(0., 100.) / 100.;
            }
        }
    }
    style.picture_at = now;

    let frame = at(now);
    let image = v.local.look.backdrop.small(ui.ctx);
    let corner = Corner::Circular(radius::BASE.min(4.));
    let mut p = ui.painter();
    let all = Rect { min: vec2(0., 0.), max: vec2(1., 1.) };
    if whole {
        let across = left_over.x > left_over.y;
        let [before, after] = if across { [edges[0], edges[1]] } else { [edges[2], edges[3]] };
        let to = if across { vec2(1., 0.) } else { vec2(0., 1.) };
        p.linear_gradient(area, corner, vec2(0., 0.), to, &[(0., before), (0.5, before), (0.5, after), (1., after)]);
    }
    if let Some(image) = image {
        p.image(if whole { frame } else { area }, corner, image, all, Color::WHITE);
    }
    if !whole {
        // What is cut off.
        let shade = Color::BLACK.alpha(0.6);
        p.fill(Rect { max: vec2(frame.min.x, area.max.y), ..area }, 0., shade);
        p.fill(Rect { min: vec2(frame.max.x, area.min.y), ..area }, 0., shade);
        p.fill(Rect { min: vec2(frame.min.x, area.min.y), max: vec2(frame.max.x, frame.min.y) }, 0., shade);
        p.fill(Rect { min: vec2(frame.min.x, frame.max.y), max: vec2(frame.max.x, area.max.y) }, 0., shade);
    }
    let strong = r.hovered || r.held;
    p.stroke(frame, 2., 2., Color::WHITE.alpha(if strong { 1. } else { 0.8 }));
    ui.focus_ring(id, area.expand(3.), 5.);
    let at = if beside {
        vec2(area.max.x + 12., area.center().y - hint.size.y * 0.5)
    } else {
        vec2(area.min.x, area.max.y + 6.)
    };
    ui.painter().text(at, &hint, DARK.subdued);
    v.mark(ui, "theme-picture-hint", Rect::from_min_size(at, hint.size));
}
