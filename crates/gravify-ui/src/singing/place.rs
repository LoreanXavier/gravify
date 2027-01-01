//! The surface: how it grows, where the cover and the lines stand on it, and the light behind them.
use super::Host;
use crate::extensions::stage;
use crate::motion::{self, Curve};
use crate::panel::{playing, song};
use crate::theme::{self, Text, DARK};
use crate::view::View;
use crate::widgets::{self, Byline, Shape};
use crate::words::t;
use gravify_model::RgbColor;
use gravify_state::builtin::{shortened, Album, Background, Height, Next, Short, Stage};
use gravify_state::theme::readable;
use rust_glass::context::Cursor;
use rust_glass::geometry::smoothstep;
use rust_glass::prelude::*;
use std::time::Duration;

/// Room for the buttons at the top of the surface.
const HEAD: f32 = 64.;
/// From here on the cover has a column beside the lines.
const WIDE: Vec2 = vec2(620., 330.);

/// How far the surface has come. Every value is a spring, so it can turn round at any moment.
pub(crate) struct Growth {
    /// Out of what was pressed, 0, over the whole view, 1.
    pub open: Spring,
    /// The cover in the player bar, 0, on the surface, 1.
    pub cover: Spring,
    /// The cover alone, 0, with the lyrics beside it, 1.
    pub beside: Spring,
    /// What was pressed.
    pub from: Option<Rect>,
    /// Where the cover stands in the player bar.
    pub home: Option<Rect>,
}

impl Default for Growth {
    fn default() -> Self {
        // The first step of a spring without a place would jump.
        let [open, cover, beside] = [Spring::new(0.); 3];
        Self { open, cover, beside, from: None, home: None }
    }
}

impl Growth {
    /// One frame towards what is wanted. True while something moves.
    pub fn step(&mut self, open: bool, cover: bool, beside: bool, dt: f32, still: bool) -> bool {
        let fresh = self.open.value == 0. && self.open.velocity == 0.;
        let goals = [open, cover, beside].map(|on| if on { 1. } else { 0. });
        // On a closed surface nobody sees the cover glide.
        if fresh && open {
            self.beside = Spring::new(goals[2]);
        }
        let mut moving = false;
        for (spring, goal) in [&mut self.open, &mut self.cover, &mut self.beside].into_iter().zip(goals) {
            if still {
                *spring = Spring::new(goal);
            }
            moving |= spring.step_within(goal, motion::FLIGHT, dt, 0.0004);
        }
        moving
    }

    /// The part of the view that the surface covers. When the cover flies it is the ground under it from the first moment
    /// on, or the two would be loose movements in one window. Otherwise it grows out of what was pressed.
    pub fn area(&self, whole: Rect) -> Rect {
        let pressed = self.from.unwrap_or(rect(whole.min.x, whole.max.y, whole.width(), 0.));
        // Where the cover stays behind, the way back leads to what was pressed again, without a jump.
        let flies = if self.open.value > 0. { (self.cover.value / self.open.value).clamp(0., 1.) } else { 0. };
        let from = self.home.map_or(pressed, |home| pressed.lerp(&home, flies));
        // What was pressed can be in the player bar. The surface begins at the edge above it.
        let into = |p: Vec2| p.max(whole.min).min(whole.max);
        Rect { min: into(from.min), max: into(from.max) }.lerp(&whole, self.open.value)
    }

    pub fn rests(&self) -> bool {
        let settled = |s: &Spring| s.velocity == 0. && (s.value == 0. || s.value == 1.);
        settled(&self.cover) && settled(&self.beside)
    }
}

pub(crate) struct Layout {
    pub cover: Rect,
    title: Rect,
    lines: Rect,
    /// For the song after this one, where the options want it.
    pub next: Rect,
    wide: bool,
}

/// What the options of the extras change about it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Form {
    /// The lyrics stand below the cover.
    below: bool,
    /// The album has a line too.
    album: bool,
    /// The next song needs a place below the lines.
    next: bool,
    /// The cover is on the other side of the lines.
    right: bool,
    height: Height,
}

const ALBUM: f32 = 26.;
const NEXT: f32 = 56.;

impl Layout {
    pub fn of(a: Rect, form: Form) -> Self {
        let album = if form.album { ALBUM } else { 0. };
        let mut lowest = a.max.y;
        if form.next {
            lowest -= NEXT + 16.;
        }
        let under = |lines: Rect| rect(lines.min.x, a.max.y - NEXT - 8., lines.width(), NEXT);
        let side = (a.width() - 48.).min(a.height() * 0.36);
        if form.below && side >= 160. && a.height() >= 560. {
            let pad = (a.width() * 0.06).clamp(24., 96.);
            // Below the shade under the buttons.
            let cover = rect(a.center().x - side * 0.5, a.min.y + HEAD + 24., side, side);
            let title = rect(cover.min.x, cover.max.y + 20., side, 64. + album);
            let lines = rect(a.min.x + pad, title.max.y, a.width() - 2. * pad, lowest - title.max.y);
            return Self { cover, title, lines, next: under(lines), wide: true };
        }
        if a.width() < WIDE.x || a.height() < WIDE.y {
            let cover = rect(a.min.x + 24., a.min.y + HEAD - 4., 56., 56.);
            let x = cover.max.x + 12.;
            let top = cover.max.y + 4.;
            let lines = rect(a.min.x + 24., top, (a.width() - 48.).max(1.), (lowest - top).max(1.));
            return Self {
                cover,
                title: rect(x, cover.min.y + 5., (a.max.x - 24. - x).max(1.), 46.),
                lines,
                next: under(lines),
                wide: false,
            };
        }
        let pad = (a.width() * 0.045).clamp(24., 96.);
        let column = a.width() * 0.36 - pad;
        let below = 84. + album;
        let side = column.min(a.height() - 2. * HEAD - below).min(a.height() * 0.56).max(1.);
        let middle = a.min.y + ((a.height() - side - below) * 0.5).max(HEAD);
        let top = match form.height {
            Height::Top => middle.min(a.min.y + HEAD + 24.),
            Height::Middle => middle,
            Height::Bottom => middle.max(lowest - 24. - side - below),
        };
        let cover = rect(a.min.x + pad + (column - side) * 0.5, top, side, side);
        let x = a.min.x + a.width() * 0.36 + pad;
        let layout = Self {
            cover,
            title: rect(cover.min.x, cover.max.y + 20., side, below - 20.),
            next: rect(a.min.x + pad, (a.max.y - NEXT - 24.).max(top + side + below), column, NEXT),
            lines: rect(x, a.min.y, (a.max.x - pad - x).min(1240.), a.height()),
            wide: true,
        };
        if !form.right {
            return layout;
        }
        let other = |r: Rect| r.translate(vec2(a.min.x + a.max.x - r.min.x - r.max.x, 0.));
        let Self { cover, title, lines, next, wide } = layout;
        Self { cover: other(cover), title: other(title), lines: other(lines), next: other(next), wide }
    }
}

pub(crate) fn form(v: &View, a: Rect) -> Form {
    stage::full(v).map_or(Form::default(), |s| Form {
        below: s.below && a.height() > a.width(),
        album: s.album != Album::Off,
        next: s.next != Next::Never,
        right: s.cover_right,
        height: s.cover_height,
    })
}

/// The light behind the lines. It stands still unless it hears the song.
#[derive(Default)]
pub(crate) struct Air {
    way: f32,
    level: Spring,
    /// The loudest of the last seconds. The volume of the player must not matter.
    peak: f32,
    /// When it moved last.
    at: f64,
}

impl Air {
    fn breathe(&mut self, loudness: Option<f32>, dt: f32) {
        let heard = loudness.unwrap_or(0.).clamp(0., 1.);
        self.peak = heard.max(self.peak * (1. - dt / motion::BREATH_MEMORY));
        // The quiet half of music is much closer to its peaks than it sounds.
        let to = if self.peak > 0.001 { ((heard / self.peak - 0.4) / 0.6).max(0.).powf(1.5) } else { 0. };
        let tuning = if to > self.level.value { motion::BREATH_IN } else { motion::BREATH_OUT };
        self.level.step(to, tuning, dt);
        if loudness.is_some() {
            self.way += dt * (motion::DRIFT + motion::DRIFT_LOUD * self.level.value.max(0.));
        }
    }
}

fn cover_color(v: &View) -> Color {
    let track = v.app.player.playing.as_ref().and_then(|p| p.item.as_track());
    track.map_or(DARK.base, |t| theme::lyric_colors(v.app, t).0)
}

/// The darkest color of the room.
pub(crate) fn shade(v: &View) -> Color {
    chosen(v).unwrap_or_else(|| theme::room(cover_color(v), 0.)[0])
}

/// About what is behind the lines where the options want something else than the colors of the cover.
fn chosen(v: &View) -> Option<Color> {
    let stage = stage::full(v)?;
    match stage.background {
        Background::Colors => None,
        Background::Solid => Some(theme::c(solid(stage.color.0))),
        _ => picture(v, stage).and_then(|_| v.local.stage.room.color(f32::from(stage.brightness()) / 100.)),
    }
}

/// The color that was chosen, or a darker one that white text can stand on.
fn solid(color: RgbColor) -> RgbColor {
    readable(color, &[RgbColor::new(255, 255, 255)], 4.5)
}

/// The address of the picture that the options want behind the song. The one of the artist is there only if something
/// else has loaded it.
fn picture<'a>(v: &View<'a>, stage: &Stage) -> Option<&'a str> {
    let item = &v.app.player.playing.as_ref()?.item;
    let images = match stage.background {
        Background::Cover => song(item).images,
        Background::Artist => {
            let artist = song(item).artists.first()?;
            &v.app.store.artists.view(&artist.uri).ready()?.header_image
        }
        _ => return None,
    };
    images.pick(if stage.background == Background::Cover { 640 } else { 1920 }).filter(|url| !url.is_empty())
}

pub(crate) fn has_picture(v: &View) -> bool {
    stage::full(v).is_some_and(|s| picture(v, s).is_some())
}

/// A picture or a color of its own behind the song. False when the colors of the cover are seen.
fn other(ui: &mut Ui, v: &mut View, a: Rect) -> bool {
    let stage = stage::full(v);
    if let Some(color) = stage.filter(|s| s.background == Background::Solid).map(|s| theme::c(solid(s.color.0))) {
        ui.painter().fill(a, 0., color);
        v.mark(ui, "lyrics-color", a);
        return true;
    }
    let Some((stage, url)) = stage.and_then(|s| Some((s, picture(v, s)?))) else {
        v.local.stage.room.clear(ui.ctx);
        return false;
    };
    let busy = v.local.look.backdrop.waits();
    let room = &mut v.local.stage.room;
    room.begin(ui.ctx, v.pictures, url, stage.blur().into(), busy);
    let light = f32::from(stage.brightness()) / 100.;
    if room.color(light).is_none() {
        return false;
    }
    ui.painter().fill(a, 0., Color::BLACK);
    room.draw(&mut ui.painter(), a, light);
    v.mark(ui, "lyrics-picture", a);
    true
}

pub(crate) fn background(ui: &mut Ui, v: &mut View, a: Rect) {
    if other(ui, v, a) {
        return;
    }
    let cover = cover_color(v);
    let id = ui.make_id("room");
    let mut channel =
        |i: u8, value: f32| motion::transition(ui.ctx, id.with(i), value, motion::ROOM_MS, Curve::EASE_IN_OUT);
    let cover = Color::rgb(channel(0, cover.r), channel(1, cover.g), channel(2, cover.b));
    let playing = v.app.player.is_playing.get() && !ui.ctx.theme.reduce_motion;
    let loudness = v.local.loudness.filter(|_| playing);
    let air = &mut v.local.air;
    // Its steps are longer than what counts as one frame, but not as long as it was out of sight.
    let dt = (ui.ctx.time - air.at).clamp(0., 2. * motion::BREATH_STEP) as f32;
    air.at = ui.ctx.time;
    air.breathe(loudness, dt);
    let [dark, lights @ ..] = theme::room(cover, air.level.value.clamp(0., 1.));
    let w = air.way;
    let mut p = ui.painter();
    p.fill(a, 0., dark);
    let places = [
        (vec2(0.2 + 0.14 * w.sin(), 0.24 + 0.12 * (w * 0.8).cos()), vec2(0.75, 0.95)),
        (vec2(0.84 + 0.12 * (w * 0.7).cos(), 0.82 + 0.14 * (w * 1.1).sin()), vec2(0.7, 0.85)),
    ];
    for (light, (center, radius)) in lights.into_iter().zip(places) {
        // Each pair is a layer of its own as large as the room, so there are no more than two.
        let stops = [(0., light), (0.5, light.fade(0.38)), (1., light.fade(0.))];
        p.radial_gradient(a, 0., center, radius, &stops);
    }
    v.mark(ui, "lyrics-room", a);
    // Without the focus too: many people keep the lyrics on a second monitor.
    if loudness.is_some() {
        ui.ctx.request_repaint_after(Duration::from_secs_f64(motion::BREATH_STEP));
    }
}

/// The cover with its title, and the lyrics. `lone` when the cover is drawn elsewhere, on its way.
pub(crate) fn stage(ui: &mut Ui, v: &mut View, a: Rect, shown: f32, away: bool) {
    let layout = Layout::of(a, form(v, a));
    let before = ui.opacity;
    v.mark(ui, "lyrics-page", a);
    if let Some(now) = &v.app.player.playing {
        let s = song(&now.item);
        if !away {
            let radius = if layout.wide { *theme::radius::PANEL } else { *theme::radius::BASE };
            widgets::picture(ui, v, layout.cover, s.images, s.uri.kind(), Shape::Square(radius));
            v.mark(ui, "lyrics-cover", layout.cover);
        }
        // It is gone before the cover passes over its place.
        ui.opacity = before * smoothstep(0.4, 1., shown);
        names(ui, v, layout.title, layout.cover.width() > 280., layout.wide);
    }
    stage::next(ui, v, layout.next, false);
    // The lines come in from the side after the cover has made room for them.
    ui.opacity = before * smoothstep(0.35, 1., shown);
    // Without a song there is no cover that needs room.
    let lines = if v.app.player.playing.is_some() { layout.lines } else { a };
    let lines =
        lines.translate(vec2((1. - shown) * if layout.lines.min.x < layout.cover.min.x { -32. } else { 32. }, 0.));
    if ui.opacity > 0.01 {
        let [dark, _, light] = theme::room(cover_color(v), 0.);
        let colors = [chosen(v).unwrap_or_else(|| dark.lerp(light, 0.4)), Color::WHITE];
        ui.in_rect("lyrics", lines, |ui| super::page(ui, v, Host::Stage, colors));
    }
    ui.opacity = before;
}

/// The title, the artists and what the options add to them. A small place has no line for the album.
pub(crate) fn names(ui: &mut Ui, v: &mut View, r: Rect, large: bool, album: bool) {
    let Some(now) = &v.app.player.playing else { return };
    let s = song(&now.item);
    let options = stage::full(v);
    let short = options.map_or(Short::default(), |s| s.short);
    let (style, small) = if large { (Text::TitleSmall, Text::Body) } else { (Text::BodyBold, Text::Small) };
    let to = playing::destination(&now.item, now.kind);
    let title = if short.title { shortened(s.title) } else { s.title.into() };
    let size = widgets::link(ui, v, "lyrics-title", r.min, &title, style, Color::WHITE, r.width(), to);
    v.mark(ui, "lyrics-title", Rect::from_min_size(r.min, size));
    let mut at = vec2(r.min.x, r.min.y + size.y + 2.);
    let ink = Color::white(0.7);
    Byline::new(at, r.width(), small, ink).links(ui, v, s.artists, |i| ("lyrics-artist", i), None);
    let wanted = options.map_or(Album::Off, |s| s.album);
    let Some(of) = s.album.filter(|of| album && wanted != Album::Off && !of.name.is_empty()) else { return };
    at.y += if large { ALBUM } else { 21. };
    let name = if short.album { shortened(&of.name) } else { (&*of.name).into() };
    let size = widgets::link(ui, v, "lyrics-album", at, &name, small, ink, r.width(), &of.uri);
    v.mark(ui, "lyrics-album", Rect::from_min_size(at, size));
    // Nothing is loaded for it.
    let date = v.app.store.albums.view(&of.uri).ready().map(|a| a.info.album.release_date.clone());
    let date = date.or_else(|| v.app.store.track_details.view(s.uri).ready().map(|d| d.release_date.clone()));
    if let Some(date) = date.filter(|d| wanted == Album::Date && d.year.is_some()) {
        let words = v.text(ui, &format!(" • {}", crate::pages::release_day(&date)), small);
        if size.x + words.size.x <= r.width() {
            let at = vec2(at.x + size.x, at.y);
            ui.painter().text(at, &words, ink);
            v.mark(ui, "lyrics-album-date", Rect::from_min_size(at, words.size));
        }
    }
}

/// The cover between two places. The picture for the last one is asked for on the way.
pub(crate) fn flight(ctx: &mut Context, v: &mut View, at: Rect, corner: f32, last: Rect) {
    let Some(now) = &v.app.player.playing else { return };
    let s = song(&now.item);
    let id = Id::new("cover-flight");
    let layer = ctx.layer(id, Order::Popup);
    let screen = ctx.screen;
    let ui = &mut Ui::new(ctx, layer, id, screen);
    v.pictures.artwork(ui.ctx, last.size(), s.images, None);
    widgets::picture(ui, v, at, s.images, s.uri.kind(), Shape::Square(corner));
    v.mark(ui, "cover-flight", at);
}

/// A press on the cover, or on the place it left in the player bar.
pub(crate) fn pressed(ui: &mut Ui, v: &mut View, id: &'static str, area: Rect, tip: &'static str) -> bool {
    let id = ui.make_id(id);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    ui.focus_ring(id, area, *theme::radius::PANEL);
    v.tip(ui, &r, t(tip));
    r.clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_room_in_every_window() {
        for (w, h) in
            [(784., 440.), (1424., 748.), (2544., 1288.), (2544., 1432.), (620., 330.), (500., 400.), (300., 200.)]
        {
            let a = rect(8., 64., w, h);
            let l = Layout::of(a, Form::default());
            let inside = |r: Rect| r.min.x >= a.min.x && r.max.x <= a.max.x && r.max.y <= a.max.y && r.is_positive();
            assert!(inside(l.cover) && inside(l.lines), "{w}x{h}");
            assert!(l.cover.min.y >= a.min.y + HEAD - 4., "{w}x{h}: below the buttons");
            assert!(l.title.width() >= 100., "{w}x{h}");
            let apart = if l.wide { l.lines.min.x > l.cover.max.x } else { l.lines.min.y > l.cover.max.y };
            assert!(apart, "{w}x{h}");
        }
    }

    #[test]
    fn lyrics_below_the_cover_have_room_in_every_tall_window() {
        for (w, h) in [(1080., 1900.), (1000., 1010.), (700., 900.), (400., 800.), (300., 330.)] {
            let a = rect(8., 8., w, h);
            let l = Layout::of(a, Form { below: true, ..Form::default() });
            assert!(l.cover.min.y >= a.min.y + HEAD - 4. && l.title.min.y >= l.cover.min.y, "{w}x{h}");
            assert!(l.lines.min.y >= l.cover.max.y && l.lines.max.y <= a.max.y, "{w}x{h}");
            assert!(l.lines.min.x >= a.min.x && l.lines.max.x <= a.max.x, "{w}x{h}");
            assert!(l.lines.height() > h * 0.35, "{w}x{h}: {:?}", l.lines);
        }
    }

    #[test]
    fn white_text_can_be_read_on_every_color() {
        use gravify_state::theme::contrast;
        for n in [0xffffff, 0xffff00, 0x00ff00, 0x1ed760, 0x808080, 0xff0000, 0x000000, 0x1f2a44] {
            let seen = solid(RgbColor::from_u32(n));
            assert!(contrast(RgbColor::new(255, 255, 255), seen) >= 4.5, "{n:06x}: {seen:?}");
        }
        assert_eq!(solid(RgbColor::from_u32(0x1f2a44)).to_u32(), 0x1f2a44, "a dark one stays as it is");
    }

    #[test]
    fn the_album_and_the_next_song_stand_on_nothing_else() {
        for (w, h) in
            [(784., 440.), (784., 512.), (1424., 748.), (2544., 1432.), (620., 460.), (500., 400.), (900., 1400.)]
        {
            for below in [false, true] {
                let a = rect(8., 8., w, h);
                let l = Layout::of(a, Form { below, album: true, next: true, ..Form::default() });
                let place = format!("{w}x{h} {below}");
                assert!(l.next.max.y <= a.max.y && l.next.min.y >= l.title.max.y.min(l.lines.max.y), "{place}");
                assert!(!l.next.intersects(&l.cover), "{place}");
                assert!(l.lines.min.x > l.next.max.x || l.lines.max.y <= l.next.min.y, "{place}");
                assert!(l.title.min.y >= l.cover.min.y && l.lines.height() > 60., "{place}");
            }
        }
    }

    #[test]
    fn the_cover_has_room_wherever_it_stands() {
        for (w, h) in [(784., 440.), (784., 512.), (1424., 748.), (1424., 884.), (2544., 1432.), (640., 460.)] {
            let a = rect(8., 8., w, h);
            for (album, next) in [(false, false), (true, false), (false, true), (true, true)] {
                let of = |right, height| Layout::of(a, Form { album, next, right, height, below: false });
                let tops = [Height::Top, Height::Middle, Height::Bottom].map(|height| {
                    let (l, r) = (of(false, height), of(true, height));
                    let place = format!("{w}x{h} {album} {next} {height:?}");
                    for one in [&l, &r] {
                        assert!(one.cover.min.y >= a.min.y + HEAD - 0.1, "{place}: below the buttons");
                        assert!(one.title.max.y <= a.max.y + 0.1, "{place}: {:?}", one.title);
                        assert!(one.cover.min.x >= a.min.x && one.cover.max.x <= a.max.x, "{place}");
                        assert!(one.lines.min.x >= a.min.x && one.lines.max.x <= a.max.x, "{place}");
                        assert!(!one.lines.intersects(&one.cover) && !one.lines.intersects(&one.title), "{place}");
                        if next {
                            assert!(one.next.min.y >= one.title.max.y - 0.1 && one.next.max.y <= a.max.y, "{place}");
                        }
                    }
                    assert!(l.lines.min.x > l.cover.max.x && r.lines.max.x < r.cover.min.x, "{place}");
                    assert!((l.lines.width() - r.lines.width()).abs() < 0.1 && l.cover.min.y == r.cover.min.y);
                    l.cover.min.y
                });
                assert!(tops[0] <= tops[1] && tops[1] <= tops[2], "{w}x{h}: {tops:?}");
            }
        }
    }

    #[test]
    fn the_light_hears_the_music_and_not_the_volume() {
        let run = |volume: f32| {
            let mut air = Air::default();
            air.breathe(None, 0.);
            let mut levels = Vec::new();
            for loud in [0.5, 1.0, 0.45] {
                for _ in 0..240 {
                    air.breathe(Some(loud * volume), 1. / 60.);
                }
                levels.push(air.level.value);
            }
            (levels, air.way)
        };
        let ((full, way), (low, _)) = (run(1.), run(0.05));
        assert!(full[1] > 0.95 && full[2] < 0.2, "{full:?}");
        assert!(full.iter().zip(&low).all(|(a, b)| (a - b).abs() < 0.01), "{low:?}");
        let mut air = Air::default();
        air.breathe(None, 1.);
        assert!(way > 0. && air.way == 0., "without sound it stands still");
    }

    #[test]
    fn the_way_back_begins_where_it_is() {
        let whole = rect(0., 0., 1000., 600.);
        let mut g = Growth { from: Some(rect(900., 640., 32., 32.)), ..Default::default() };
        assert_eq!(g.area(whole).height(), 0.);
        for _ in 0..12 {
            assert!(g.step(true, true, true, 1. / 60., false));
        }
        let (there, speed) = (g.open.value, g.open.velocity);
        assert!(there > 0.1 && there < 0.95 && speed > 0.);
        assert!(g.step(false, false, true, 1. / 240., false));
        assert!((g.open.value - there).abs() < 0.03, "no jump");
        for _ in 0..240 {
            g.step(false, false, true, 1. / 60., false);
        }
        assert_eq!((g.open.value, g.cover.value, g.rests()), (0., 0., true));
        assert!(!g.step(true, true, true, 1. / 60., true), "simply there");
        assert_eq!((g.open.value, g.area(whole)), (1., whole));
    }

    #[test]
    fn the_surface_is_the_ground_under_the_cover_all_the_way() {
        let whole = rect(8., 64., 1424., 748.);
        let (home, button) = (rect(16., 826., 56., 56.), rect(1300., 838., 32., 32.));
        let cover = rect(80., 180., 420., 420.);
        let mut g = Growth { from: Some(button), home: Some(home), ..Default::default() };
        let mut frames = 0;
        for open in [true, false] {
            for _ in 0..90 {
                g.step(open, open, true, 1. / 60., false);
                let (area, at) = (g.area(whole), home.lerp(&cover, g.cover.value));
                if !(0.001..0.999).contains(&g.open.value) {
                    continue;
                }
                frames += 1;
                // What of the cover has left the bar.
                let seen = at.intersect(whole);
                let inside = area.expand(0.5).intersect(seen) == seen || !seen.is_positive();
                assert!(inside, "{open} at {:.2}: {at:?} beside {area:?}", g.open.value);
                assert!(area.min.x <= at.min.x + 0.5 && area.max.x < 1500. * g.open.value + 80., "{area:?}");
            }
        }
        assert!(frames > 30, "{frames}");
        // Without a cover that flies it is what was pressed.
        for _ in 0..3 {
            g.step(true, false, true, 1. / 60., false);
        }
        assert!(g.area(whole).min.x > 900., "{:?}", g.area(whole));
    }
}
