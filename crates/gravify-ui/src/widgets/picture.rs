//! Covers and portraits, and what stands in for them.

use super::grave::Grave;
use crate::icons::Icon;
use crate::motion::{fade, Curve, IMAGE_MS};
use crate::theme::{DARK, EPISODES_GRADIENT, GREEN, HEADER_SHADE, HERO_SHADOW, INPUT, LIKED_GRADIENT, RAISED};
use crate::view::View;
use gravify_model::{ImageSet, RgbColor, Uri, UriKind};
use gravify_state::Canvas;
use rust_glass::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Square(f32),
    /// The picture is the ground of a panel and has its corners, whatever a theme gives to covers. What darkens it for
    /// the words on it has the same ones.
    Ground(f32),
    Round,
}

/// What is drawn where an entity has no picture: a cover of its own, or the icon of its kind on a dark ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blank {
    LikedSongs,
    YourEpisodes,
    Kind(UriKind),
}

impl Blank {
    pub fn of(uri: &Uri, kind: UriKind) -> Self {
        if uri.is_liked_songs() {
            Self::LikedSongs
        } else if uri.is_your_episodes() {
            Self::YourEpisodes
        } else {
            Self::Kind(kind)
        }
    }
}

impl From<UriKind> for Blank {
    fn from(kind: UriKind) -> Self {
        Self::Kind(kind)
    }
}

/// Fades in when it arrives. Until then, and when there is none, `blank` is shown.
pub fn picture(ui: &mut Ui, v: &mut View, area: Rect, images: &ImageSet, blank: impl Into<Blank>, shape: Shape) {
    paint(ui, v, area, images, None, blank.into(), shape, None, false, 1.);
}

/// The same with the main color of the picture, which the server names, instead of a gray box.
pub fn picture_tinted(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    images: &ImageSet,
    color: Option<RgbColor>,
    blank: impl Into<Blank>,
    shape: Shape,
) {
    paint(ui, v, area, images, color, blank.into(), shape, None, false, 1.);
}

/// The picture grows inside of its place, `zoom` times.
pub(crate) fn picture_closer(ui: &mut Ui, v: &mut View, area: Rect, images: &ImageSet, shape: Shape, zoom: f32) {
    paint(ui, v, area, images, None, UriKind::Artist.into(), shape, None, false, zoom);
}

/// The artwork of a card. It casts a shadow, and what stands in for a missing image has a fixed size.
pub(super) fn card_cover(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    images: &ImageSet,
    color: Option<RgbColor>,
    blank: Blank,
    shape: Shape,
) {
    let radius = match shape {
        Shape::Square(r) => crate::theme::cover_radius(r, area),
        Shape::Ground(r) => r,
        Shape::Round => area.width() / 2.,
    };
    ui.painter().shadow(area.translate(vec2(0., 8.)), radius, 24., *HERO_SHADOW);
    paint(ui, v, area, images, color, blank, shape, None, true, 1.);
}

pub(crate) fn canvas_still(ui: &mut Ui, v: &mut View, area: Rect, song: &super::Song, canvas: Option<&Canvas>) {
    let shape = Shape::Square(*crate::theme::radius::PANEL);
    paint(ui, v, area, song.images, song.color, song.uri.kind().into(), shape, canvas.map(|c| &c.poster), false, 1.);
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    images: &ImageSet,
    color: Option<RgbColor>,
    blank: Blank,
    shape: Shape,
    poster: Option<&ImageSet>,
    card: bool,
    zoom: f32,
) {
    let corner = match shape {
        Shape::Square(r) => Corner::Circular(crate::theme::cover_radius(r, area)),
        Shape::Ground(r) => Corner::Circular(r),
        Shape::Round => Corner::Circular(area.width().min(area.height()) / 2.0),
    };
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    v.local.flight.cover(area, shape == Shape::Round);
    let (url, image) = v.pictures.artwork(ui.ctx, area.size(), images, poster);
    let kind = match blank {
        Blank::Kind(kind) => kind,
        _ if url.as_ref().is_some_and(|url| !url.is_empty()) => UriKind::Collection,
        Blank::LikedSongs => {
            v.mark(ui, "liked-songs-cover", area);
            return liked_cover(ui, area, corner);
        }
        Blank::YourEpisodes => {
            v.mark(ui, "your-episodes-cover", area);
            return episodes_cover(ui, area, corner);
        }
    };
    let id = ui.make_id(("picture", &url));
    let seen = fade(ui.ctx, id, image.is_some(), IMAGE_MS, Curve::EASE_OUT);
    if image.is_none() && url.as_ref().is_some_and(|url| !url.is_empty()) {
        v.mark(ui, "picture-missing", area);
    }
    if seen < 1.0 || image.is_none() {
        let missing_or_failed =
            url.as_ref().is_none_or(|url| url.is_empty() || v.pictures.has_failed(ui.ctx, url, area.size()));
        let fill = match color {
            Some(rgb) if !missing_or_failed => super::solid(rgb).lerp(DARK.base, 0.35),
            _ => {
                if card {
                    *INPUT
                } else {
                    // Solid, like the picture it stands for: what lies below must not be seen through it.
                    DARK.base.alpha(1.).lerp(RAISED.highlight.alpha(1.), RAISED.highlight.a)
                }
            }
        };
        ui.painter().fill(area, corner, fill);
        let icon = match kind {
            UriKind::Artist | UriKind::User if card => Icon::UserNote,
            UriKind::Artist | UriKind::User | UriKind::Author => Icon::User,
            UriKind::Folder => Icon::Folder,
            UriKind::Show | UriKind::Episode => Icon::Podcast,
            UriKind::Audiobook | UriKind::Chapter => Icon::Book,
            UriKind::Album => Icon::Album,
            _ => Icon::Music,
        };
        if missing_or_failed {
            let side = area.width().min(area.height());
            let (size, color) = if card { (64_f32.min(side), DARK.text) } else { (side * 0.4, DARK.icon_subdued) };
            ui.painter().icon(area.center(), size, icon, color);
        }
    }
    if let Some(image) = image {
        let part = rect(0., 0., 1., 1.).scale_from_center(1. / zoom, 1. / zoom);
        ui.painter().image(area, corner, image, part, Color::WHITE.alpha(seen));
    }
}

/// Only the picture, cut to fill `area`. Whoever asks for it draws the ground.
pub(crate) fn picture_plain(ui: &mut Ui, v: &mut View, area: Rect, images: &ImageSet, radius: f32) {
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    let (url, image) = v.pictures.artwork(ui.ctx, area.size(), images, None);
    let seen = fade(ui.ctx, ui.make_id(("plain picture", &url)), image.is_some(), IMAGE_MS, Curve::EASE_OUT);
    if let Some(image) = image {
        ui.painter().image(area, radius, image, rect(0., 0., 1., 1.), Color::WHITE.alpha(seen));
    }
}

/// The picture across the header of an artist or a list. It starts a tenth larger than its box, shrinks while the page
/// scrolls, and the color of the page covers it before the title is out of sight.
pub(crate) fn header_picture(ui: &mut Ui, v: &mut View, area: Rect, images: &ImageSet, cover: Color) {
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    const LARGER: f32 = 1.1;
    let scrolled = v.app.scroll_top / v.scroll.view.max(1.);
    // The official page stops counting at 40 % of its height. The header is gone by then.
    let scale = if ui.ctx.theme.reduce_motion { 1. } else { LARGER - (LARGER - 1.) * (scrolled.min(0.4) / 0.8) };
    let size = area.size() * LARGER;
    let (url, image) = v.pictures.header(ui.ctx, images, size);
    let id = ui.make_id(("header picture", &url));
    let seen = fade(ui.ctx, id, image.is_some(), IMAGE_MS, Curve::EASE_OUT);
    if let Some(image) = image {
        let clip = ui.clip;
        ui.clip = clip.intersect(area);
        let shown = Rect::from_center_size(area.center(), area.size() * scale);
        ui.painter().image(shown, 0., image, rect(0., 0., 1., 1.), Color::WHITE.alpha(seen));
        ui.clip = clip;
    } else if url.is_some() {
        v.mark(ui, "picture-missing", area);
    }
    ui.painter().gradient(area, 0., HEADER_SHADE.alpha(0.), HEADER_SHADE, vec2(0., 1.));
    let gone = (scrolled / 0.2).min(1.);
    if gone > 0. {
        ui.painter().fill(area, 0., cover.lerp(Color::BLACK, 0.6).alpha(gone));
    }
}

/// The cover of Liked Songs. Spotify has it as a picture of its own that belongs to no account.
pub fn liked_cover(ui: &mut Ui, area: Rect, corner: impl Into<Corner>) {
    let [from, to] = LIKED_GRADIENT;
    ui.painter().gradient(area, corner, from, to, vec2(0.5, 0.5));
    ui.painter().icon(area.center(), area.width() * 0.4, Icon::CoverHeart, Color::WHITE);
}

/// The cover of Your Episodes, which is a picture of its own like that of Liked Songs.
pub fn episodes_cover(ui: &mut Ui, area: Rect, corner: impl Into<Corner>) {
    let [from, to] = EPISODES_GRADIENT;
    ui.painter().gradient(area, corner, from, to, vec2(0., 1.));
    ui.painter().icon(area.center(), area.width() * 0.5, Icon::CoverBookmark, crate::theme::EPISODES_SIGN);
}

/// A local four-cover mosaic. With fewer sources, use one cover at full size.
pub fn mosaic(ui: &mut Ui, v: &mut View, area: Rect, covers: &[ImageSet], radius: f32) {
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    if covers.len() < 4 {
        let empty = ImageSet::default();
        picture(ui, v, area, covers.first().unwrap_or(&empty), UriKind::Playlist, Shape::Square(radius));
        return;
    }
    let saved = ui.mask;
    ui.mask = ui.painter().add_mask(area, Corner::Circular(radius), false, Default::default());
    let half = area.size() * 0.5;
    for (i, images) in covers.iter().take(4).enumerate() {
        let at = area.min + vec2((i % 2) as f32 * half.x, (i / 2) as f32 * half.y);
        picture(ui, v, Rect::from_min_size(at, half), images, UriKind::Album, Shape::Square(0.));
    }
    ui.mask = saved;
}

/// The first image is on top. The caller chooses the overlap and number of visible covers.
pub fn stacked(ui: &mut Ui, v: &mut View, area: Rect, covers: &[ImageSet], kind: UriKind, shape: Shape, overlap: f32) {
    let side = area.height().min(area.width());
    if side <= 0. || !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    let step = (side - overlap).max(1.);
    let count = (((area.width() - side) / step).floor() as usize + 1).min(covers.len());
    for i in (0..count).rev() {
        let tile = rect(area.min.x + i as f32 * step, area.min.y, side, side);
        let radius = match shape {
            Shape::Round => side / 2.,
            Shape::Square(r) | Shape::Ground(r) => r,
        };
        ui.painter().fill(tile.expand(2.), Corner::Circular(radius + 2.), DARK.base);
        picture(ui, v, tile, &covers[i], kind, shape);
    }
}

const BAR_STEPS: u64 = 30;
/// How high the four bars of the playing indicator stand in each step of their round, in 24ths of the picture. Measured
/// from the official client, see "How the bars move" in docs/spec/images-and-motion.md.
#[rustfmt::skip]
const BARS: [[u8; BAR_STEPS as usize]; 4] = [
    [14, 15, 16, 14, 16, 17, 18, 19, 21, 22, 23, 24, 24, 24, 23, 22, 20, 15, 11, 8, 5, 4, 3, 3, 4, 4, 6, 8, 11, 13],
    [24, 23, 22, 20, 17, 13, 10, 6, 4, 3, 3, 4, 4, 5, 7, 9, 12, 14, 15, 16, 16, 16, 16, 17, 18, 20, 21, 22, 23, 24],
    [13, 9, 6, 4, 3, 3, 3, 4, 5, 7, 9, 12, 14, 15, 15, 16, 16, 16, 17, 18, 20, 21, 22, 23, 24, 24, 23, 22, 21, 17],
    [20, 21, 22, 23, 23, 24, 23, 22, 20, 17, 13, 9, 6, 4, 3, 3, 3, 4, 5, 7, 9, 12, 14, 15, 16, 16, 16, 16, 17, 18],
];

pub(super) fn bar_height(bar: usize, step: u64) -> f32 {
    f32::from(BARS[bar][(step % BAR_STEPS) as usize]) / 24.
}

/// Whether the song or list that is on has its sign. The bars are gone while it is paused, Grave stays.
pub(crate) fn has_sign(v: &View, current: bool) -> bool {
    current && (v.app.player.is_playing.get() || crate::theme::grave().nods)
}

/// Beside what plays: the bars, or Grave where the theme wants him.
pub(crate) fn playing_sign(ui: &mut Ui, v: &View, area: Rect) {
    if !crate::theme::grave().nods {
        return equalizer(ui, area);
    }
    let (doze, next) = v.local.cues.doze(ui.ctx.time);
    if doze == 0 && v.app.player.is_playing.get() {
        return nod(ui, &v.local.groove, area);
    }
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    let mut look = Grave::Dozes(doze);
    let next = next.map(|at| at - ui.ctx.time);
    if doze == 0 && v.local.cues.drops_off() && !v.local.groove.is_still() {
        // His head comes to rest first.
        look = Grave::Nod(v.local.groove.small(ui.ctx));
    }
    ui.painter().icon(area.center(), crate::theme::NODDING, look, *GREEN);
    if let Some(next) = next {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(next));
    }
}

/// Grave nods beside what plays. A new frame is asked for only when he moves, and only while he can be seen.
pub(super) fn nod(ui: &mut Ui, groove: &super::Groove, area: Rect) {
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    let look = if super::moves::seen(ui.ctx) { Grave::Nod(groove.small(ui.ctx)) } else { Grave::Still };
    ui.painter().icon(area.center(), crate::theme::NODDING, look, *GREEN);
}

/// The four green bars of something that is playing. They stand still in a window without the focus.
/// A new frame is asked for only when a bar changes by a pixel, and only while the bars can be seen.
pub fn equalizer(ui: &mut Ui, area: Rect) {
    if !area.intersects(&ui.clip.intersect(ui.ctx.screen)) {
        return;
    }
    let scale = ui.ctx.pixels_per_point;
    let top = area.height() * scale;
    if !ui.ctx.input.focused || ui.ctx.theme.reduce_motion {
        for (i, h) in [10., 14., 4., 7.].into_iter().enumerate() {
            let (x, h) = (area.width() * i as f32 * 4. / 14., area.height() * h / 14.);
            ui.painter().fill(rect(area.min.x + x, area.max.y - h, area.width() / 7., h), 0., *GREEN);
        }
        return;
    }
    let ms = crate::motion::EQUALIZER_MS;
    let pixels = |step: u64| [0, 1, 2, 3].map(|bar| (bar_height(bar, step) * top).round());
    let now = (ui.ctx.time * 1000.) as u64;
    let step = now / ms;
    let shown = pixels(step);
    for (i, h) in shown.into_iter().enumerate() {
        let x = area.min.x + area.width() * (1. + 6. * i as f32) / 24.;
        let h = h / scale;
        ui.painter().fill(rect(x, area.max.y - h, area.width() / 6., h), 0., *GREEN);
    }
    let next = (step + 1..step + BAR_STEPS).find(|&n| pixels(n) != shown).unwrap_or(step + BAR_STEPS);
    ui.ctx.request_repaint_after(std::time::Duration::from_millis(next * ms - now));
}
