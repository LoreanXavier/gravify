//! Cinema keeps the player bar. The host owns the OS fullscreen request.
use crate::extensions::stage;
use crate::motion::{FLIGHT, FLIGHT_DIM};
use crate::pages::lyrics::{self, Format};
use crate::panel::{playing, song, VideoSource};
use crate::shell::Areas;
use crate::singing::place::{self, Growth, Layout};
use crate::theme::{self, Text, DARK, FRAME};
use crate::view::View;
use crate::widgets::{self, Shape};
use crate::words::{called, t};
use crate::Icon;
use gravify_model::UriKind;
use gravify_state::builtin::{Album, Align, BuiltIn, Height, Seen, Shows};
use gravify_state::{Action, PlayingKind, Query, RightPanel};
use rust_glass::animation::Spring;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::still::{Place, Span, Still};
use rust_glass::Surface;

const COVER_RADIUS: f32 = 16.;

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Artwork,
    Canvas,
    Artist,
    Lyrics,
}

#[derive(Default)]
pub struct Cinema {
    active: bool,
    mode: Mode,
    fullscreen: bool,
    return_inline: bool,
    zoom: bool,
    request: Option<bool>,
    pub(crate) growth: Growth,
    /// It closes before the next frame. This one has no page below it yet.
    leaving: bool,
    /// It goes back from the full screen into the window before the next frame, for the same reason.
    shrinking: bool,
    /// Whether it was open in the last frame.
    was: bool,
    /// The cover it opens from: the one beside the page, or the one in the bar.
    small: Rect,
    /// Its own cover, and what was painted for it.
    cover: Option<(Rect, Span)>,
    rise: Option<Rise>,
    /// What the options say about lyrics, as long as it fills the screen.
    wanted: Option<Shows>,
    /// What it showed before the options changed that, and what they made of it.
    instead: Option<(Mode, Mode)>,
    /// A song was there, or gravify began without its window. From then on it does not open by itself.
    started: bool,
}

/// The way between the small cover and the whole view.
struct Rise {
    /// What was there before.
    still: Still,
    from: Rect,
    now: Rect,
    part: Spring,
    time: f64,
}

impl Rise {
    /// How far it is. `None` when it has arrived.
    fn step(&mut self, ctx: &mut Context, end: Rect) -> Option<f32> {
        let dt = ((ctx.time - self.time) as f32).clamp(0., 1. / 24.);
        self.time = ctx.time;
        self.part.step_within(1., FLIGHT, dt, 0.002);
        self.now = self.from.lerp(&end, self.part.value);
        ctx.request_repaint();
        Some(self.part.value).filter(|p| *p < 1.)
    }
}

/// The view that was closed goes back into the small cover, above everything it had covered.
fn shrink(ctx: &mut Context, v: &mut View, a: Rect) {
    let cinema = &mut v.local.cinema;
    let Some(mut rise) = cinema.rise.take() else { return };
    let Some(part) = rise.step(ctx, cinema.small) else { return };
    let alpha = 1. - crate::flight::ramp(part - 0.35, 0.5);
    let big = cinema.cover.as_ref().map_or(a, |c| c.0);
    // The cover it goes back to waits for it.
    let all = ctx.painted_since(&Default::default());
    ctx.hide_painted(&all, cinema.small.expand(0.5));
    let id = Id::new("cinema leaves");
    let layer = ctx.layer(id, Order::Bar);
    let ui = &mut Ui::new(ctx, layer, id, a);
    ui.painter().fill(a, 0., Color::BLACK.alpha(FLIGHT_DIM * (1. - part)));
    let window = ui.painter().add_mask(rise.now, *theme::radius::BASE * part, false, Default::default());
    let place = Place::onto(big, big.lerp(&cinema.small, part));
    ui.ctx.paint_still(&rise.still, layer, window, place, alpha, None, None);
    let now = rise.now;
    cinema.rise = Some(rise);
    v.mark(ui, "flying-page", now);
}

/// What the chosen mode comes to. A song without a Canvas, lyrics or a wide picture of its artist shows its cover.
fn shown(v: &View) -> Mode {
    let Some(p) = &v.app.player.playing else { return Mode::Artwork };
    let mode = v.local.cinema.mode;
    // Until the answer about the lyrics is there, their page stays.
    let uri = p.item.uri();
    let lyrics = uri.kind() == UriKind::Track && matches!(v.app.store.lyrics_of(uri), gravify_state::View::Waiting);
    if offers(v, p, mode) || (mode == Mode::Lyrics && lyrics) {
        mode
    } else {
        Mode::Artwork
    }
}

/// It stands on our own colors, not on a picture or on what the official client paints.
pub(crate) fn has_room(v: &View) -> bool {
    !v.app.settings.classic_lyrics
        && matches!(shown(v), Mode::Artwork | Mode::Lyrics)
        && v.app.player.playing.as_ref().is_some_and(|p| p.kind != PlayingKind::Video)
}

fn offers(v: &View, p: &gravify_state::player::Playing, mode: Mode) -> bool {
    match mode {
        Mode::Artwork => true,
        Mode::Lyrics => {
            p.kind == PlayingKind::Audio
                && v.app.store.lyrics_of(p.item.uri()).ready().is_some_and(|l| !l.lines.is_empty())
        }
        Mode::Canvas => playing::moving(v, p).is_some(),
        Mode::Artist => p.item.as_track().and_then(|t| t.artists.first()).is_some_and(|a| {
            v.app.store.artists.view(&a.uri).ready().is_some_and(|a| !a.header_image.sources.is_empty())
        }),
    }
}

impl Cinema {
    pub fn open(&mut self, lyrics: bool, fullscreen: bool) {
        if fullscreen != self.fullscreen {
            self.switch();
        }
        self.mode = if lyrics { Mode::Lyrics } else { Mode::Artwork };
        self.active = true;
    }
    /// The surface grows out of `area`, and goes back into it.
    pub(crate) fn grow_from(&mut self, area: Rect) {
        if self.growth.open.value == 0. {
            self.growth.from = Some(area);
        }
    }
    pub(crate) fn toggle_fullscreen(&mut self) {
        if self.fullscreen && !self.return_inline {
            self.leave();
        } else if self.fullscreen {
            self.shrinking = true;
        } else {
            self.switch();
        }
    }
    /// Closes it from within a frame.
    pub(crate) fn leave(&mut self) {
        self.leaving = self.active;
    }
    pub(crate) fn is_leaving(&self) -> bool {
        self.leaving || self.shrinking
    }
    /// Before each frame. Whatever closes it has to be known here: a page that is covered is not drawn.
    pub(crate) fn begin(&mut self, playing: bool) {
        if std::mem::take(&mut self.shrinking) && self.fullscreen {
            self.switch();
        }
        if std::mem::take(&mut self.leaving) {
            self.close();
        }
        if !playing {
            if self.active {
                self.close();
            }
            self.growth = Growth::default();
            (self.was, self.rise) = (false, None);
        }
    }
    /// gravify began in the tray. Whoever opens the window later wants to see the window.
    pub fn starts_hidden(&mut self) {
        self.started = true;
    }
    /// The first song is there.
    fn start(&mut self, open: bool) {
        if !std::mem::replace(&mut self.started, true) && open && !self.active {
            self.switch();
        }
    }
    fn switch(&mut self) {
        if self.fullscreen {
            self.active = self.return_inline;
        } else {
            self.return_inline = self.active;
            if !self.active {
                self.mode = Mode::Artwork;
            }
            self.active = true;
        }
        self.fullscreen = !self.fullscreen;
        self.request = Some(self.fullscreen);
    }
    pub fn close(&mut self) {
        if self.fullscreen {
            self.request = Some(false);
        }
        self.fullscreen = false;
        // What it shows stays until it is gone.
        self.active = false;
        self.zoom = false;
    }
    /// Shows or hides the lyrics as the options want it when the full screen opens. The buttons still change it. The
    /// view in the window goes on with what it had.
    fn follow(&mut self, wanted: Shows) {
        if !self.active {
            (self.wanted, self.instead) = (None, None);
            return;
        }
        let wanted = self.fullscreen.then_some(wanted);
        if std::mem::replace(&mut self.wanted, wanted) == wanted {
            return;
        }
        if let Some((before, _)) = self.instead.take().filter(|(_, made)| *made == self.mode) {
            self.mode = before;
        }
        let mode = match wanted {
            Some(Shows::On) => Mode::Lyrics,
            Some(Shows::Off) if self.mode == Mode::Lyrics => Mode::Artwork,
            _ => return,
        };
        if mode != self.mode {
            self.instead = Some((std::mem::replace(&mut self.mode, mode), mode));
        }
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn lyrics(&self) -> bool {
        self.active && self.mode == Mode::Lyrics
    }
    /// Nothing of the page can be seen any more.
    pub(crate) fn covers(&self) -> bool {
        self.active && self.growth.open.value >= 1.
    }
    /// The cover has left the player bar.
    pub(crate) fn has_cover(&self) -> bool {
        self.growth.cover.value > 0.
    }
    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }
    /// It is behind everything in the window, up to its edges. The official client leaves a gap around it.
    pub(crate) fn fills(&self) -> bool {
        self.fullscreen && !theme::is_original()
    }
    pub fn take_window_request(&mut self) -> Option<bool> {
        self.request.take()
    }
}

/// Starts the way of the cinema when it opens or closes, and draws what is left of a closed one.
fn rise(ctx: &mut Context, v: &mut View, areas: &Areas, active: bool) {
    if active != std::mem::replace(&mut v.local.cinema.was, active) {
        let c = &mut v.local.cinema;
        let stage = areas.library.union(areas.main);
        let on_the_way = c.rise.take().map(|r| r.now);
        let from = on_the_way.unwrap_or(if active { c.small } else { stage });
        let mut still = ctx.last_frame(c.cover.as_ref().map(|c| &c.1));
        if on_the_way.is_some() {
            still.keep_last(12_000);
        }
        c.rise = (!ctx.theme.reduce_motion && c.small.is_positive()).then(|| Rise {
            still,
            from,
            now: from,
            part: Spring::new(0.),
            time: ctx.time - f64::from(ctx.dt),
        });
    }
    if !active {
        let beside = |c: &Rect| areas.right.is_some_and(|r| r.contains(c.center()) && c.width() > 0.8 * r.width());
        let bar = |c: &Rect| areas.player.contains(c.center());
        let covers = || v.local.flight.covers();
        let small = covers().find(beside).or_else(|| covers().find(bar));
        v.local.cinema.small = small.unwrap_or_default();
        shrink(ctx, v, areas.library.union(areas.main));
    }
}

pub(crate) fn draw(ctx: &mut Context, v: &mut View) {
    let areas = Areas::of(ctx.screen.size(), v.app);
    let ours = !v.app.settings.classic_lyrics;
    let wanted = v.app.stage().map_or(Shows::AsOpened, |s| s.lyrics);
    if v.app.player.playing.is_some() {
        let open = v.app.stage().is_some_and(|s| s.start);
        v.local.cinema.start(open);
    }
    v.local.cinema.follow(wanted);
    let mode = shown(v);
    let active = v.local.cinema.active();
    let flat = has_room(v);
    let still = !ours || ctx.theme.reduce_motion;
    if v.local.cinema.growth.step(active, active && flat, mode == Mode::Lyrics, ctx.dt, still) {
        ctx.request_repaint();
    }
    // Each style has one way to open: ours grows with the lyrics in it, the other one is a picture of itself.
    if ours {
        (v.local.cinema.was, v.local.cinema.rise) = (active, None);
    } else {
        rise(ctx, v, &areas, active);
    }
    if !active && v.local.cinema.growth.open.value <= 0. {
        return;
    }
    let above =
        v.local.menu.is_some() || v.app.dialog.is_some() || v.local.key_tempo.is_open() || v.local.stage.is_open();
    let escape = active && !above && ctx.input.take_key(Key::Escape);
    if escape && !std::mem::take(&mut v.local.cinema.zoom) {
        v.local.cinema.leave();
    }
    let full = v.local.cinema.fullscreen();
    let right = match v.app.panels.right_panel.open() {
        None | Some(RightPanel::NowPlaying) => areas.player_panel.unwrap_or(areas.player).max.x,
        _ => areas.main.max.x,
    };
    let gap = v.app.panels.gap() as f32;
    let top = if full { gap } else { areas.main.min.y };
    // Without the player its room belongs to the song too.
    let end =
        if stage::full(v).is_some_and(|s| s.player == Seen::Never) { ctx.screen.max.y - gap } else { areas.main.max.y };
    let a = rect(gap, top, right - gap, end - top);
    // The song fills the screen up to its edges. What is around it stands on it, see `shell::draw`.
    let whole = if v.local.cinema.fills() { ctx.screen } else { a };
    let id = Id::new("cinema");
    let layer = ctx.layer(id, Order::Bar);
    let ui = &mut Ui::new(ctx, layer, id, a);
    let growth = &v.local.cinema.growth;
    let (open, beside, away) = (growth.open.value, growth.beside.value, !growth.rests());
    let seen = growth.area(whole);
    if open < 1. {
        ui.clip = ui.clip.intersect(seen);
        v.mark(ui, "cinema-ground", seen);
    }
    // In the window it is a panel like the others, which are round in every theme but the official one.
    if open < 1. || !full && !theme::is_original() {
        let corner = Corner::Circular(*theme::radius::PANEL);
        ui.mask = ui.painter().add_mask(seen, corner, false, Default::default());
    }
    // On its way back it is in nobody's way.
    ui.enabled = active;
    let before = ui.ctx.draw_only(!active);
    if active {
        ui.interact(id, seen, Sense::Hover);
    }
    let mut rise = v.local.cinema.rise.take();
    let part = rise.as_mut().and_then(|r| r.step(ui.ctx, whole));
    if let (Some(rise), Some(part)) = (&rise, part) {
        ui.ctx.paint_still(&rise.still, layer, 0, Place::HERE, 1., None, None);
        ui.painter().fill(whole, 0., Color::BLACK.alpha(FLIGHT_DIM * part));
        let round = *theme::radius::BASE * (1. - part);
        ui.mask = ui.painter().add_mask(rise.now, round, false, Default::default());
    }
    v.local.cinema.cover = None;
    let painted = ui.ctx.paint_mark();
    ui.painter().fill(whole, 0., *FRAME);
    // The song and its lyrics stand on colors of the cover.
    let _cover = theme::enter(theme::Region::Media);
    ui.surface = Surface::Content { dark: true };
    let mark = match (active, full) {
        (true, true) => "fullscreen-player",
        (true, false) => "cinema-player",
        _ => "cinema-leaves",
    };
    v.mark(ui, mark, a);
    if flat {
        place::background(ui, v, whole);
        let opacity = ui.opacity;
        if beside < 1. {
            ui.opacity = opacity * (1. - beside);
            artwork(ui, v, a, None, away || beside > 0.);
        }
        ui.opacity = opacity;
        if beside > 0. {
            place::stage(ui, v, a, (beside * open).clamp(0., 1.), away || beside < 1.);
            let cover = Layout::of(a, place::form(v, a)).cover;
            if active && !away && place::pressed(ui, v, "lyrics-cover-button", cover, "Show artwork") {
                v.local.cinema.mode = Mode::Artwork;
            }
        }
        ui.opacity = opacity * open;
    } else if mode == Mode::Lyrics {
        lyrics::page_on(ui, v, Format::Cinema, whole);
    } else {
        artwork(ui, v, a, Some(whole), false);
    }
    if !flat || beside <= 0. {
        // The stage has a place of its own for it.
        let cover = v.local.cinema.cover.as_ref().map(|c| c.0);
        let cover = cover.filter(|c| c.min.y < a.min.y + 128.);
        let free = cover.map_or(a.max.x, |c| c.min.x);
        let mut place = rect(a.min.x + 24., a.min.y + 64., (free - a.min.x - 48.).min(360.), 56.);
        // The options can put the cover there. Then it is beside it.
        if let Some(cover) = cover.filter(|c| place.width() < 200. && c.center().x < a.center().x) {
            let x = cover.max.x + 24.;
            place = rect(x, cover.min.y, (a.max.x - 24. - x).min(360.), 56.);
        }
        stage::next(ui, v, place, true);
    }
    header(ui, v, a, whole, full);
    if let (Some(rise), Some(part)) = (rise, part) {
        let page = ui.ctx.painted_since(&painted);
        let cover = v.local.cinema.cover.as_ref();
        let place = match cover {
            Some((big, _)) => Place::onto(*big, v.local.cinema.small.lerp(big, part)),
            None => crate::flight::small(whole, rise.now, part),
        };
        ui.ctx.place_painted(&page, place, crate::flight::ramp(part, 0.3), cover.map(|c| &c.1));
        if let Some((_, cover)) = cover {
            ui.ctx.place_painted(cover, place, 1., None);
        }
        let cover = place.rect(cover.map_or(a, |c| c.0));
        v.mark(ui, "flying-page", rise.now);
        v.mark(ui, "flying-cover", cover);
        v.local.cinema.rise = Some(rise);
    }
    ui.ctx.draw_only(before);
    let growth = &v.local.cinema.growth;
    if let Some(home) = growth.home.filter(|_| ours && away && growth.cover.value > 0.) {
        let way = growth.cover.value;
        let last = middle(ctx, v, a).lerp(&Layout::of(a, place::form(v, a)).cover, beside);
        let small = crate::shell::player::cover_corner(v);
        let corner = small + (COVER_RADIUS - small) * way * (1. - beside * 0.5);
        place::flight(ctx, v, home.lerp(&last, way), corner, last);
    }
    if v.local.cinema.zoom {
        enlarged(ctx, v);
    }
}

/// How high the names below a cover that is alone are. The bar at the bottom says what plays, unless it is hidden.
fn names_below(v: &View) -> Option<f32> {
    let stage = stage::full(v).filter(|s| s.player != Seen::Always)?;
    Some(if stage.album == Album::Off { 64. } else { 90. })
}

/// Where the cover stands when it is alone.
fn middle(ctx: &Context, v: &View, a: Rect) -> Rect {
    let height = ctx.screen.height();
    let size = (height * 0.58).min(a.width() - 48.).max(1.);
    let usual = Rect::from_center_size(vec2(a.center().x, a.min.y + height * 0.5 - 18.), Vec2::splat(size));
    let Some(stage) = stage::full(v) else { return usual };
    let pad = (a.width() * 0.06).clamp(24., 96.);
    let x = match stage.cover_alone {
        Align::Left => a.min.x + pad,
        Align::Center => usual.min.x,
        Align::Right => a.max.x - pad - size,
    };
    let y = match stage.cover_height {
        Height::Top => usual.min.y.min(a.min.y + 88.),
        Height::Middle => usual.min.y,
        Height::Bottom => usual.min.y.max(a.max.y - 32. - names_below(v).map_or(0., |names| names + 20.) - size),
    };
    rect(x, y, size, size)
}

fn header(ui: &mut Ui, v: &mut View, a: Rect, whole: Rect, full: bool) {
    let Some(p) = &v.app.player.playing else { return };
    let s = song(&p.item);
    let y = a.min.y + 32.0;
    let end = a.max.x - if full { 32.0 } else { 72.0 };
    let video = p.kind == PlayingKind::Video;
    let selected = shown(v);
    let photo = video || selected == Mode::Artist;
    let lyrics = selected == Mode::Lyrics;
    if lyrics || photo {
        // Our room has no black in it.
        let shade = if lyrics && !theme::is_original() && has_room(v) { place::shade(v) } else { *FRAME };
        let before = ui.opacity;
        ui.opacity *= v.local.stage.top();
        for (start, end, from, to) in
            [(0., 24., 0.85, 0.7), (24., 64., 0.7, 0.28), (64., 96., 0.28, 0.06), (96., 120., 0.06, 0.)]
        {
            let r = rect(whole.min.x, whole.min.y + start, whole.width(), end - start);
            ui.painter().gradient(r, 0.0, shade.alpha(from), shade.alpha(to), vec2(0., 1.));
        }
        ui.opacity = before;
    }
    let shown = v.local.stage.shown;
    let clock = stage::clock(ui, v, a.min + vec2(24., 23.));
    let modes = p.kind == PlayingKind::Audio && p.item.uri().kind() == UriKind::Track;
    // One more button for the options of the extras, in front of the others.
    let options = v.app.has(BuiltIn::StageExtras);
    let kt_right = end - 252.0 - if options { 40. } else { 0. };
    let kt_w = stage::faded(ui, shown.buttons, |ui| {
        crate::key_tempo::cinema_pill(ui, v, kt_right, y, (kt_right - a.min.x - 120.0).max(0.0))
    });
    let left = if kt_w > 0.0 { kt_right - kt_w } else { kt_right + 26. };
    if let Some(c) = v.app.player.context.as_ref().filter(|_| left > a.min.x + 84.0 + clock) {
        let at = a.min + vec2(24. + clock, 23.);
        let (name, width) = (called(&c.uri, &c.name), left - at.x - 32.);
        stage::faded(ui, shown.context, |ui| {
            let size = widgets::link(ui, v, "cinema-context", at, name, Text::BodyBold, DARK.text, width, &c.uri);
            v.mark(ui, "cinema-context", Rect::from_min_size(at, size));
        });
    }
    let quiet = if lyrics || photo {
        DARK.text
    } else {
        p.item.as_track().map_or(DARK.subdued, |t| theme::lyric_colors(v.app, t).2)
    };
    let choices = [
        (Mode::Artwork, "cinema-artwork", [Icon::Album, Icon::AlbumFilled], "Show artwork"),
        (Mode::Canvas, "cinema-canvas", [Icon::Canvas, Icon::CanvasFilled], "Show Canvas"),
        (Mode::Artist, "cinema-artist", [Icon::ArtistImage, Icon::ArtistImageFilled], "Show artist image"),
        (Mode::Lyrics, "cinema-lyrics", [Icon::Lyrics, Icon::LyricsFilled], "Show lyrics"),
    ]
    .map(|(m, mark, icons, label)| (m, mark, icons, label, offers(v, p, m)));
    if modes {
        v.act(Action::Want(Query::Canvas(p.item.uri().clone())));
        if let Some(artist) = s.artists.first() {
            v.act(Action::Want(Query::Artist(artist.uri.clone())));
        }
    }
    let hidden = stage::fade_in(ui, shown.buttons);
    let mut button = |mark: &str, offset: f32, icon: Icon, label: &'static str, on: bool, enabled: bool| {
        let center = vec2(end + offset, y);
        let area = Rect::from_center_size(center, Vec2::splat(32.0));
        let id = ui.make_id(mark);
        if enabled {
            ui.focusable(id);
        }
        let r = ui.interact(id, area, Sense::Click);
        if r.hovered && enabled {
            ui.ctx.cursor = Cursor::Pointer;
            ui.painter().fill(area, 16.0, theme::TINTED.base);
        }
        let ink = if on || (r.hovered && enabled) { DARK.text } else { quiet };
        ui.painter().icon(center, 16., icon, if enabled { ink } else { ink.alpha(theme::DISABLED) });
        if on {
            let dot = Rect::from_center_size(vec2(center.x, center.y + 12.), Vec2::splat(4.));
            ui.painter().fill(dot, 2., DARK.text);
            v.mark(ui, "cinema-chosen", area);
        }
        ui.focus_ring(id, area, 16.);
        v.tip(ui, &r, t(label));
        v.mark(ui, mark, area);
        (r.clicked && enabled, r)
    };
    let mut mode = None;
    for (n, (m, mark, [icon, filled], label, enabled)) in choices.into_iter().enumerate().filter(|_| modes) {
        let on = m == selected;
        if button(mark, -226.0 + n as f32 * 40., if on { filled } else { icon }, label, on, enabled || on).0 {
            mode = Some(m);
        }
    }
    let more = button("more-button", -40., Icon::More, "More options", false, true).0;
    let toggle = button(
        "cinema-fullscreen",
        0.,
        if full { Icon::ExitFullScreen } else { Icon::FullScreen },
        if full { "Exit full screen" } else { "Enter Full screen" },
        false,
        true,
    )
    .0;
    let close = !full && button("cinema-close", 40., Icon::Collapse, "Minimize Now Playing view", false, true).0;
    let options = options.then(|| {
        let at = if modes { -266. } else { -80. };
        button("cinema-options", at, Icon::Settings, "Options", false, true)
    });
    if modes {
        let line = rect(end - 74., y - 12., 2., 24.);
        ui.painter().fill(line, 1., crate::theme::HAIR.alpha(if photo { 0.3 } else { 0.1 }));
        v.mark(ui, "cinema-divider", line);
    }
    hidden.back(ui);
    if more {
        playing::menu(ui, v, &s);
    }
    if let Some((clicked, r)) = options {
        v.local.stage.button(&r, clicked, crate::extensions::stage::Place::Player, ui.ctx.time);
    }
    if let Some(m) = mode {
        v.local.cinema.mode = m;
    }
    if toggle {
        v.local.cinema.toggle_fullscreen();
    }
    if close {
        v.local.cinema.leave();
    }
}

/// `whole` is what it has to fill, unless our background is behind it. `away` while the cover is drawn elsewhere, on its
/// way.
fn artwork(ui: &mut Ui, v: &mut View, a: Rect, whole: Option<Rect>, away: bool) {
    let Some(p) = &v.app.player.playing else { return };
    let s = song(&p.item);
    let track = p.item.as_track();
    if let Some(whole) = whole {
        let bg = track.map_or(DARK.base, |t| theme::lyric_colors(v.app, t).0);
        ui.painter().fill(whole, 0., bg);
    }
    if s.uri.kind() == UriKind::Track {
        v.act(Action::Want(Query::NowPlaying(s.uri.clone())));
    }
    let mode = shown(v);
    if mode == Mode::Artist && p.kind == PlayingKind::Audio {
        let artist = s.artists.first().and_then(|a| v.app.store.artists.view(&a.uri).ready());
        if let Some(artist) = artist {
            widgets::picture(ui, v, whole.unwrap_or(a), &artist.header_image, UriKind::Artist, Shape::Square(0.));
            v.mark(ui, "cinema-artist-image", a);
            return;
        }
    }
    let video = v.app.online && p.kind == PlayingKind::Video;
    let canvas = playing::moving(v, p).filter(|_| mode == Mode::Canvas);
    if video || canvas.is_some() {
        let ratio = if video { 16.0 / 9.0 } else { 9.0 / 16.0 };
        let width = a.width().min(a.height() * ratio);
        let frame = Rect::from_center_size(a.center(), vec2(width, width / ratio));
        let source = canvas.map_or_else(|| VideoSource::Item(s.uri.clone()), |c| VideoSource::Canvas(c.url.clone()));
        if !v.local.video.covers(ui.ctx, &source) {
            widgets::canvas_still(ui, v, frame, &s, canvas);
        }
        v.local.video.draw(ui, frame, source);
        v.mark(ui, if video { "cinema-video" } else { "canvas" }, frame);
        if video && ui.interact(ui.make_id("video"), frame, Sense::Click).clicked {
            v.act(Action::TogglePlay);
        }
        return;
    }
    if let Some(w) = whole {
        let [top, middle, bottom] = theme::ARTWORK_STAGE;
        let fade = w.height().min(112.0);
        let y = w.max.y - fade;
        ui.painter().gradient(rect(w.min.x, w.min.y, w.width(), y - w.min.y), 0.0, top, middle, vec2(0.0, 1.0));
        ui.painter().gradient(rect(w.min.x, y, w.width(), fade), 0.0, middle, bottom, vec2(0.0, 1.0));
    }
    let height = ui.ctx.screen.height();
    let related = v.app.store.now_playing.view(s.uri).ready().map(|n| n.related_videos.as_slice()).unwrap_or_default();
    ScrollArea::new().id("cinema-artwork-scroll").show(ui, |ui| {
        let top = ui.next_pos().y;
        let cover = middle(ui.ctx, v, a).translate(vec2(0., top - a.min.y));
        if !away {
            let mark = ui.ctx.paint_mark();
            widgets::picture(ui, v, cover, s.images, s.uri.kind(), Shape::Square(COVER_RADIUS));
            v.local.cinema.cover = Some((cover, ui.ctx.painted_since(&mark)));
            v.mark(ui, "cinema-cover", cover);
        }
        let names = names_below(v).filter(|_| whole.is_none());
        let names = names.map(|height| rect(cover.min.x, cover.max.y + 20., cover.width(), height));
        if let Some(names) = names {
            place::names(ui, v, names, cover.width() > 280., true);
        }
        let id = ui.make_id("cover");
        ui.focusable(id);
        let r = ui.interact(id, cover, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if r.clicked {
            v.local.cinema.zoom = true;
        }
        let mut bottom = names.map_or(cover.max.y, |n| n.max.y) + 16.;
        if !related.is_empty() {
            let x = (a.center().x - 580.).max(a.min.x + 40.);
            let y = (top + height - 168.).max(names.map_or(0., |n| n.max.y + 12.));
            let lowered = stage::full(v).is_some_and(|s| s.cover_height == Height::Bottom);
            // A part of the title at the edge would look like a mistake.
            let y = if lowered { y.max(top + a.height() + 8.) } else { y };
            let title = "Related music videos";
            v.write(ui, vec2(x, y), t(title), Text::TitleSmall, DARK.text);
            let area = rect(x - 6., y + 45., a.max.x - x + 6., 223.);
            playing::carousel(ui, v, title, area, related, 276.);
            bottom = area.max.y;
        }
        ui.allocate(vec2(a.width(), bottom - top));
    });
}

fn enlarged(ctx: &mut Context, v: &mut View) {
    let Some(p) = &v.app.player.playing else { return };
    let s = song(&p.item);
    let screen = ctx.screen;
    let id = Id::new("enlarged-artwork");
    let layer = ctx.layer(id, Order::Modal);
    ctx.clear_focus_list();
    let ui = &mut Ui::new(ctx, layer, id, screen);
    let backdrop = ui.interact(id, screen, Sense::Click);
    ui.arrow(&backdrop);
    ui.painter().fill(screen, 0., theme::BACKDROP);
    let size = (screen.height() * 0.8 - 72.).min(640.).min(screen.width() - 32.).max(1.);
    let dialog = Rect::from_center_size(screen.center(), vec2(size, size + 72.));
    let image = Rect::from_min_size(dialog.min, Vec2::splat(size));
    ui.interact(id.with("image"), image, Sense::Hover);
    widgets::picture(ui, v, image, s.images, s.uri.kind(), Shape::Square(0.));
    v.mark(ui, "artwork-dialog", dialog);
    let close = Rect::from_center_size(vec2(dialog.center().x, dialog.max.y - 24.), vec2(105., 48.));
    let id = id.with("close");
    ui.focusable(id);
    let r = ui.interact(id, close, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let text = v.text(ui, t("Close"), Text::BodyBold);
    ui.painter().text_centered(close, &text, DARK.text, 1.);
    ui.focus_ring(id, close, 24.);
    v.mark(ui, "close-artwork", close);
    if r.clicked || backdrop.clicked {
        v.local.cinema.zoom = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_by_itself_once_and_not_from_the_tray() {
        for (open, hidden) in [(true, false), (false, false), (true, true)] {
            let mut cinema = Cinema::default();
            if hidden {
                cinema.starts_hidden();
            }
            cinema.start(open);
            assert_eq!(cinema.active(), open && !hidden, "{open} {hidden}");
            cinema.start(true);
            assert_eq!(cinema.active(), open && !hidden, "only with the first song");
        }
    }
}
