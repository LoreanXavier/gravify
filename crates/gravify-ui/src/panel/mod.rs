//! The right sidebar. Its width and the destination of Close belong to Panels.
mod devices;
pub(crate) use devices::icon as device_icon;
pub(crate) mod edit_transition;
mod friends;
pub(crate) mod playing;
pub(crate) mod queue;

use crate::theme::{cover_radius, radius, Text, DARK};
use crate::view::View;
use crate::widgets::{self, Song};
use crate::words::t;
use crate::Icon;
use gravify_model::{PlaylistItemContent, Uri};
use gravify_state::{Action, RightPanel};
use rust_glass::prelude::*;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Overlay {
    previous: Option<RightPanel>,
    transition: Option<(RightPanel, bool, f64)>,
}

/// The edge of the closed Now Playing view: 40 px that slide out by 12 under the pointer. `strip` starts at the end of
/// the main view and ends with the window. Without a song it leads nowhere, and only fills its place above the player.
pub(crate) fn peek(ui: &mut Ui, v: &mut View, strip: Rect) {
    use crate::motion::{fade, Curve, PEEK_IN, PEEK_MS};
    use crate::theme::{radius, FRAME};
    const SLIDE: f32 = 12.;
    let gap = v.app.panels.gap() as f32;
    let closed = rect(strip.min.x + gap, strip.min.y, strip.width() - gap, strip.height());
    if v.app.player.playing.is_none() {
        v.mark(ui, "npv-empty", closed);
        // The end of the window cuts it off, as below.
        let panel = rect(closed.min.x, closed.min.y, closed.width() + *radius::PANEL, closed.height());
        return v.ground(ui, panel, *radius::PANEL, 1.);
    }
    let id = Id::new("NPV_PEEK_EXPAND_BUTTON");
    ui.focusable(id);
    let r = ui.interact(id, closed, Sense::Click);
    let on = r.hovered || ui.ctx.shows_focus(id);
    let out = fade(ui.ctx, id.with("slide"), on, PEEK_MS, if on { PEEK_IN } else { Curve::EASE_OUT });
    let edge = closed.min.x - SLIDE * out;
    let main = strip.min.x;
    let clip = ui.clip;
    if out > 0. {
        // The main view ends earlier, with its corners.
        let end = rect(main - 200., strip.min.y, edge - gap - main + 200., strip.height());
        ui.clip = rect(end.max.x - *radius::PANEL, strip.min.y, SLIDE * 2. + *radius::PANEL, strip.height());
        // A picture behind the panels cannot be drawn as a line. There the edge slides over the main view.
        if !v.local.look.backdrop.is_on() {
            ui.painter().stroke(end.expand(12.), Corner::Circular(*radius::PANEL + 12.), 24., *FRAME);
        }
    }
    // The end of the window cuts it off, also when it slides further than its width.
    ui.clip = rect(edge, strip.min.y, strip.max.x - edge, strip.height());
    let panel = rect(edge, strip.min.y, 52. + SLIDE, strip.height());
    v.ground(ui, panel, *radius::PANEL, 1.);
    let center = vec2(edge + 20. + 6. * out, strip.center().y);
    // Measured: this arrow stands 1 px further left in its box than the one of the top bar.
    ui.painter().icon(center - vec2(1., 0.), 16., Icon::ChevronLeft, if on { DARK.text } else { DARK.subdued });
    let button = Rect::from_center_size(center, Vec2::splat(32.));
    ui.focus_ring(id, button, 16.);
    ui.clip = clip;
    v.mark(ui, "npv-peek-icon", button);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    if r.focused {
        v.mark(ui, "npv-peek-focused", button);
    }
    v.mark(ui, "NPV_PEEK_EXPAND_BUTTON", button);
    v.mark(ui, "npv-peek", rect(edge, strip.min.y, strip.max.x - edge, strip.height()));
    if r.focused || ui.pointer_in(button) {
        v.tip(ui, &r, t("Show Now Playing view"));
    }
    if r.clicked {
        v.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true });
        ui.ctx.set_focus(Some(Id::new("right")));
    }
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    use crate::motion::{OVERLAY_ENTER, OVERLAY_EXIT, OVERLAY_IN, OVERLAY_OUT, QUEUE_CURVE, QUEUE_IN};
    ui.spacing = 0.0;
    let open = v.app.panels.right_panel.open();
    let npv = Some(RightPanel::NowPlaying);
    let state = &mut v.local.panel;
    if open != state.previous {
        let from = state.previous;
        state.previous = open;
        state.transition = match (from, open) {
            (Some(RightPanel::NowPlaying), Some(p)) => Some((p, true, ui.ctx.time)),
            (Some(p), Some(RightPanel::NowPlaying)) => Some((p, false, ui.ctx.time)),
            _ => None,
        };
    }
    let mut overlay = None;
    if let Some((p, enter, start)) = state.transition {
        let elapsed = ui.ctx.time - start;
        let queue_in = enter && p == RightPanel::Queue;
        let duration = if queue_in {
            QUEUE_IN
        } else if enter {
            OVERLAY_IN
        } else {
            OVERLAY_OUT
        };
        if elapsed < duration && !ui.ctx.theme.reduce_motion && !v.local.cinema.covers() {
            let slide = if enter {
                OVERLAY_ENTER.at((elapsed / OVERLAY_IN) as f32)
            } else {
                1.0 - OVERLAY_EXIT.at((elapsed / OVERLAY_OUT) as f32)
            };
            let opacity = if queue_in { QUEUE_CURVE.at((elapsed / QUEUE_IN) as f32) } else { slide };
            overlay = Some((p, slide, opacity));
            ui.ctx.request_repaint();
        } else {
            state.transition = None;
        }
    }
    let a = ui.available();
    if (open == npv || overlay.is_some()) && !v.local.cinema.covers() {
        ui.in_rect("now-playing", a, |ui| {
            let song = v.app.player.playing.as_ref().map(|p| p.item.uri().as_str());
            let (id, key) = (ui.make_id("song"), Id::new(song));
            crate::touch::swap(ui, id, key, vec2(16., 0.), |ui| playing::draw(ui, v));
        });
    }
    if let Some((panel, slide, opacity)) = overlay {
        let area = Rect::from_min_size(a.min + vec2(0.0, 200.0 * (1.0 - slide)), a.size());
        ui.in_rect(panel, area, |ui| {
            ui.opacity *= opacity;
            v.ground(ui, area, 0., 1.);
            ui.interact(ui.make_id("panel-shield"), area, Sense::Hover);
            content(ui, v, panel);
        });
    } else if let Some(panel) = open.filter(|p| *p != RightPanel::NowPlaying) {
        ui.in_rect(panel, a, |ui| content(ui, v, panel));
    }
}

fn content(ui: &mut Ui, v: &mut View, panel: RightPanel) {
    match panel {
        RightPanel::Devices => devices::draw(ui, v),
        RightPanel::Puffin => {
            header(ui, v, "Audio quality");
            crate::shell::quality::draw(ui, v);
        }
        RightPanel::FriendActivity => friends::draw(ui, v),
        RightPanel::Queue => queue::draw(ui, v),
        RightPanel::Jam => crate::jam::panel(ui, v),
        RightPanel::EditTransition => edit_transition::draw(ui, v),
        _ => {}
    }
}

pub(crate) fn finish(v: &mut View) {
    if v.app.panels.right_panel.open().is_none() {
        v.local.panel = Default::default();
    }
    if v.app.panels.right_panel.open() != Some(RightPanel::Queue) {
        v.local.queue = Default::default();
    }
    if v.app.panels.right_panel.open() != Some(RightPanel::Jam) {
        v.local.jam = Default::default();
    }
    // After an advertisement the editor is back, with what was not saved yet.
    if !v.app.panels.right_panel.keeps(RightPanel::EditTransition) {
        v.local.edit_transition = Default::default();
        v.local.music.edit_transition = None;
    }
}

pub(crate) fn header(ui: &mut Ui, v: &mut View, title: &'static str) -> Rect {
    let area = ui.allocate(vec2(ui.available_width(), 64.0));
    if !title.is_empty() {
        v.write(ui, area.min + vec2(16.0, 21.0), t(title), Text::BodyBold, DARK.text);
    }
    let center = vec2(area.max.x - 32.0, area.center().y);
    let close = widgets::icon_button(ui, v, "close", center, Icon::Close, 16.0, false, true, t("Close"));
    v.mark(ui, "close-panel", close.rect);
    if close.clicked {
        v.act(Action::CloseRight);
    }
    area
}

pub(crate) fn song(item: &PlaylistItemContent) -> Song<'_> {
    match item {
        PlaylistItemContent::Track(t) => Song::from(&**t),
        PlaylistItemContent::Episode(e) => Song::from(&**e),
    }
}

fn centered(ui: &mut Ui, v: &mut View, area: Rect, text: &str, style: Text, color: Color) {
    let text = v.wrapped(ui, text, style, area.width(), 4);
    ui.painter().text_centered(area, &text, color, 1.0);
}

pub(crate) use widgets::action_pill;

/// The button with the Jam sign, its top right corner at `end`.
fn start_jam(ui: &mut Ui, v: &mut View, end: Vec2, colors: crate::theme::Colors) -> bool {
    let label = t("Start a Jam");
    let width = v.text(ui, label, Text::SmallBold).size.x + 52.;
    // The line around an outlined pill adds a pixel on each side.
    let width = if colors.base == Color::TRANSPARENT { width + 2. } else { width };
    action_pill(ui, v, rect(end.x - width, end.y, width, 32.), label, Icon::Jam, colors)
}

fn jam_banner(ui: &mut Ui, v: &mut View, queue: bool) {
    if !v.app.jam.can_start(v.app.online) || v.app.panels.jam_dismissed[usize::from(!queue)] {
        return;
    }
    // In the queue the list below reaches 8 px further to the right than the card.
    let width = ui.available_width() - if queue { 40. } else { 32. };
    let message = t("Invite others to your Jam, and listen together from anywhere.");
    // The close button of the card has the place of 28.8 px next to 20 px, not the 32 px it asks for.
    let text = v.wrapped(ui, message, Text::Small, width - if queue { 80. } else { 80.8 }, 4);
    let height = text.size.y + 72.;
    let top = if queue { 24. } else { 16. };
    // What follows in the listening activity begins with its own 16 px.
    let below = if queue { 8. } else { 0. };
    let a = ui.allocate(vec2(ui.available_width(), height + top + below));
    let a = rect(a.min.x + 16., a.min.y + top, width, height);
    v.mark(ui, "jam-banner", a);
    ui.painter().fill(a, *crate::theme::radius::PANEL, *crate::theme::JAM_BACKGROUND);
    let at = a.min + Vec2::splat(16.0);
    ui.painter().text(at, &text, DARK.subdued);
    let close = widgets::icon_button(
        ui,
        v,
        "dismiss-jam",
        vec2(a.max.x - if queue { 24. } else { 27. }, at.y + 12.0),
        Icon::Close,
        16.0,
        false,
        true,
        t("Close"),
    );
    v.mark(ui, "dismiss-jam", close.rect);
    if close.clicked {
        v.act(Action::Jam(gravify_state::jam::Intent::DismissBanner(queue)));
    }
    let width = v.text(ui, t("Start a Jam"), Text::SmallBold).size.x + 52.;
    if start_jam(ui, v, vec2(at.x + width, a.max.y - 48.), *crate::theme::ACCENT) {
        v.act(Action::Jam(gravify_state::jam::Intent::Start(None)));
    }
}

/// A playing video is identified by its item, a silent looping Canvas by its URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoSource {
    Item(Uri),
    Canvas(Arc<str>),
}

/// The host owns the texture and only decodes while this view is visible.
#[derive(Default)]
pub struct Video {
    pub wanted: Option<VideoSource>,
    /// A watch feed or hover preview requests continuous Canvas frames even while the main player is paused.
    pub animate_while_paused: bool,
    /// A host can supply a thumbnail independently of the playing frame.
    pub preview_wanted: Option<(Uri, u64)>,
    pub preview: Option<(Uri, u64, ImageId)>,
    /// The host supplies available languages with the current stream.
    pub languages: Arc<[Arc<str>]>,
    pub subtitle: Option<Arc<str>>,
    /// Height of the uncut portrait, in physical pixels.
    pub height_px: u32,
    pub first_frame: Option<f64>,
    /// The frame with its width and height. Most clips are 9:16, but some are wide, and some are narrower than that.
    pub frame: Option<(VideoSource, ImageId, Vec2)>,
}

impl Video {
    pub(crate) fn toggle_subtitles(&mut self) {
        if self.subtitle.take().is_none() {
            self.subtitle = self.languages.first().cloned();
        }
    }

    fn opacity(&self, ctx: &Context) -> f32 {
        let Some(start) = self.first_frame else { return 1. };
        if ctx.theme.reduce_motion {
            return 1.;
        }
        crate::motion::Curve::EASE_OUT.at(((ctx.time - start) * 1000.) as f32 / crate::motion::IMAGE_MS)
    }

    pub(crate) fn covers(&self, ctx: &Context, source: &VideoSource) -> bool {
        self.frame.as_ref().is_some_and(|(current, ..)| current == source) && self.opacity(ctx) >= 1.
    }

    /// Shows the frame of `source` in `a`, and asks for it as long as a part of `a` can be seen.
    pub(crate) fn draw(&mut self, ui: &mut Ui, a: Rect, source: VideoSource) {
        self.cut(ui, a, a.height(), *radius::PANEL, source);
    }

    /// The same on a cover, with the corners of that.
    pub(crate) fn draw_on_cover(&mut self, ui: &mut Ui, a: Rect, source: VideoSource) {
        self.cut(ui, a, a.height(), cover_radius(*radius::PANEL, a), source);
    }

    /// Fills the cover `a` with the middle of a portrait frame that is as wide as `a`.
    pub(crate) fn draw_portrait(&mut self, ui: &mut Ui, a: Rect, source: VideoSource) {
        self.cut(ui, a, a.height().max(a.width() * 16. / 9.), cover_radius(*radius::PANEL, a), source);
    }

    fn cut(&mut self, ui: &mut Ui, a: Rect, height: f32, corner: f32, source: VideoSource) {
        if a.intersect(ui.clip).is_positive() {
            self.height_px = (height * ui.ctx.pixels_per_point).ceil() as u32;
            self.wanted = Some(source.clone());
        }
        if let Some((_, image, size)) = self.frame.as_ref().filter(|(current, ..)| *current == source) {
            let tint = Color::WHITE.alpha(self.opacity(ui.ctx));
            ui.painter().image(a, corner, *image, middle(a.size(), *size), tint);
        }
    }
}

/// The part of a frame of `size` that fills `room` without being stretched: its middle, cut at two sides.
fn middle(room: Vec2, size: Vec2) -> Rect {
    let scale = (room.x / size.x).max(room.y / size.y);
    Rect::from_center_size(Vec2::splat(0.5), vec2(room.x / (size.x * scale), room.y / (size.y * scale)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_of_another_shape_is_cut_and_not_stretched() {
        let panel = vec2(270., 480.);
        let near = |a: Rect, b: Rect| (a.min - b.min).length() < 1e-4 && (a.max - b.max).length() < 1e-4;
        assert!(near(middle(panel, vec2(720., 1280.)), rect(0., 0., 1., 1.)));
        for (room, size) in [
            (panel, vec2(1620., 1080.)),
            (panel, vec2(590., 1280.)),
            (Vec2::splat(200.), vec2(720., 1280.)),
            (Vec2::splat(200.), vec2(1620., 1080.)),
        ] {
            let part = middle(room, size);
            assert!(
                near(part.intersect(rect(0., 0., 1., 1.)), part) && (part.center() - Vec2::splat(0.5)).length() < 1e-4
            );
            assert!((part.width() - 1.).abs() < 1e-4 || (part.height() - 1.).abs() < 1e-4, "no more than needed");
            let (x, y) = (room.x / (part.width() * size.x), room.y / (part.height() * size.y));
            assert!((x / y - 1.).abs() < 1e-4, "{size:?} in {room:?} is stretched: {x} {y}");
        }
    }

    #[test]
    fn a_video_is_wanted_while_a_part_of_it_can_be_seen() {
        let mut ctx = Context::new();
        ctx.pixels_per_point = 2.;
        let a = rect(0., 0., 280., 498.);
        let mut ui = Ui::new(&mut ctx, 0, Id::new("panel"), a);
        let mut video = Video::default();
        let source = VideoSource::Canvas("clip".into());
        ui.clip = rect(0., 498., 280., 100.);
        video.draw(&mut ui, a, source.clone());
        assert!(video.wanted.is_none());
        ui.clip = rect(0., 490., 280., 100.);
        video.draw(&mut ui, a, source.clone());
        assert_eq!(video.wanted.as_ref(), Some(&source));
        assert_eq!(video.height_px, 996);
    }

    #[test]
    fn canvas_fades_over_the_matching_cover_unless_motion_is_reduced() {
        let mut ctx = Context::new();
        let source = VideoSource::Canvas("clip".into());
        let image = ctx.add_image(1, 1, vec![255; 4]);
        let video =
            Video { first_frame: Some(0.), frame: Some((source.clone(), image, vec2(9., 16.))), ..Default::default() };
        ctx.theme.reduce_motion = false;
        ctx.time = 0.;
        assert_eq!(video.opacity(&ctx), 0.);
        ctx.time = 0.125;
        assert!((0.5..1.).contains(&video.opacity(&ctx)));
        ctx.time = 0.25;
        assert!(video.covers(&ctx, &source));
        assert!(!video.covers(&ctx, &VideoSource::Canvas("another".into())));
        ctx.time = 0.;
        ctx.theme.reduce_motion = true;
        assert!(video.covers(&ctx, &source));
    }
}
