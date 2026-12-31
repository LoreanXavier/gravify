//! The panel with the options of the extras for lyrics and full screen. It opens from the card of the extension and from
//! a button in the big player.

use super::manage::line;
use crate::motion::{part_of, Curve, KEY_TEMPO_POPUP_MS};
use crate::theme::{radius, Text, DARK, ELEVATED};
use crate::widgets::{self, Fill, Size};
use crate::words::{fraction, percent, put, t};
use crate::{Icon, View};
use gravify_model::{LyricsSyncType, Track};
use gravify_state::builtin::{BuiltIn, Change, Offsets, Stage, StageSet as Set};
use gravify_state::{Action, PlayingKind, Route, Setting};
use rust_glass::input::Key;
use rust_glass::prelude::*;

const WIDTH: f32 = 380.;
const PAD: f32 = 16.;
const ROW: f32 = 40.;
/// Between the middles of the two buttons of a number. The number stands there.
const APART: f32 = 108.;

#[derive(Default)]
pub(crate) struct State {
    open: Option<Open>,
    /// How high everything in it was in the last frame.
    tall: f32,
}

#[derive(Clone, Copy)]
struct Open {
    /// It was opened from the big player, not from the page.
    cinema: bool,
    /// The button it hangs on.
    from: Rect,
    since: f64,
    opener: Option<Id>,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The button was clicked, or drawn at another place.
    pub fn button(&mut self, r: &Response, clicked: bool, cinema: bool, now: f64) {
        match &mut self.open {
            Some(open) if open.cinema == cinema && clicked => self.open = None,
            Some(open) if open.cinema == cinema => open.from = r.rect,
            _ if clicked => self.open = Some(Open { cinema, from: r.rect, since: now, opener: Some(r.id) }),
            _ => {}
        }
    }
}

fn set(v: &mut View, set: Set) {
    v.act(Action::Set(Setting::BuiltIn(Change::Stage(set))));
}

pub(crate) fn popup(ctx: &mut Context, v: &mut View) {
    let Some(open) = v.local.stage.open else { return };
    let there = v.local.cinema.active() == open.cinema && (open.cinema || v.app.page().route == Route::Extensions);
    if !there || !v.app.has(BuiltIn::StageExtras) {
        v.local.stage.open = None;
        return;
    }
    let screen = ctx.screen.shrink(12.);
    // The first frame does not know yet how much there is. Nobody sees it.
    let first_frame = v.local.stage.tall <= 0.;
    let below = open.from.max.y + 8.;
    // Below its button if there is room enough, or as high as it needs.
    let room = (screen.max.y - below).max(screen.height().min(420.));
    let tall = if first_frame { room } else { v.local.stage.tall.min(room) };
    let width = WIDTH.min(screen.width());
    let area = rect(open.from.max.x - width, below, width, tall).clamp_inside(screen);

    let first = ctx.focus_mark();
    let escape = ctx.input.take_key(Key::Escape);
    if escape || ctx.pressed_outside(area) && ctx.pressed_outside(open.from) {
        v.local.stage.open = None;
        widgets::popup::give_back(ctx, open.opener, escape);
        ctx.request_repaint();
        return;
    }
    let shown = part_of(ctx, open.since, KEY_TEMPO_POPUP_MS, Curve::ENTER);
    let slide = if ctx.theme.reduce_motion { 0. } else { (shown - 1.) * 6. };
    let area = area.translate(vec2(0., slide));
    let mut ui = widgets::popup::rounded_popover(ctx, Id::new("stage-options"), area, ELEVATED.base, *radius::PANEL);
    ui.opacity *= if first_frame { 0. } else { shown.clamp(0., 1.) };
    ui.painter().stroke(area, Corner::Circular(*radius::PANEL), 1., DARK.line);
    v.mark(&ui, "stage-options", area);
    let mut content = 0.;
    ui.in_rect("options", area.shrink2(vec2(0., 1.)), |ui| {
        ui.spacing = 0.;
        ScrollArea::new().id("stage-options").show(ui, |ui| {
            let top = ui.next_pos().y;
            options(ui, v, area.min.x + PAD, width - 2. * PAD);
            content = ui.next_pos().y - top;
        });
    });
    if (content + 2. - v.local.stage.tall).abs() > 0.5 {
        v.local.stage.tall = content + 2.;
        ctx.request_repaint();
    }
    // Tab goes from the button into the panel.
    if let Some(opener) = open.opener {
        ctx.focus_after(first, opener);
    }
}

/// The song that plays, if its lyrics have times.
fn timed(v: &View) -> Option<Track> {
    let now = v.app.player.playing.as_ref().filter(|p| p.kind == PlayingKind::Audio)?;
    let track = now.item.as_track()?;
    let lyrics = v.app.store.lyrics_of(&track.uri).ready()?;
    (lyrics.sync_type != LyricsSyncType::Unsynced && !lyrics.lines.is_empty()).then(|| track.clone())
}

fn options(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    ui.space(PAD);
    let title = rect(x, ui.next_pos().y, w, 24.);
    line(ui, v, title, t("Lyrics and full screen extras"), Text::BodyBold, DARK.text);
    ui.space(24.);

    heading(ui, v, x, w, t("Lyrics"));
    let size = v.app.settings.built_in.stage.size();
    let step = Number {
        mark: "lyrics-size",
        label: t("Size of the lyrics"),
        value: percent(size),
        less: (size > Stage::SMALLEST, t("Smaller lyrics")),
        more: (size < Stage::LARGEST, t("Larger lyrics")),
    };
    match step.draw(ui, v, x, w) {
        Some(false) => set(v, Set::Size(size - Stage::STEP)),
        Some(true) => set(v, Set::Size(size + Stage::STEP)),
        None => {}
    }
    if let Some(track) = timed(v) {
        timing(ui, v, x, w, &track);
    }
    ui.space(PAD);
}

fn timing(ui: &mut Ui, v: &mut View, x: f32, w: f32, track: &Track) {
    let ms = v.app.lyrics_offset(&track.uri);
    let sign = if ms > 0 { "+" } else { "" };
    let seconds = if ms == 0 { "0".into() } else { fraction(&format!("{sign}{:.1}", f64::from(ms) / 1000.)) };
    let step = Number {
        mark: "lyrics-offset",
        label: t("Timing of this song"),
        value: put("{0} sec", &seconds),
        less: (ms > -Offsets::MOST, t("Show the lyrics later")),
        more: (ms < Offsets::MOST, t("Show the lyrics earlier")),
    };
    match step.draw(ui, v, x, w) {
        Some(false) => set(v, Set::Offset(track.uri.clone(), ms - Offsets::STEP)),
        Some(true) => set(v, Set::Offset(track.uri.clone(), ms + Offsets::STEP)),
        None => {}
    }
    note(ui, v, x, w, t("Above 0 the lyrics come earlier. gravify remembers it for this song."));
    if ms != 0 && button(ui, v, x, "lyrics-offset-reset", t("Back to the usual timing")) {
        set(v, Set::Offset(track.uri.clone(), 0));
    }
}

fn heading(ui: &mut Ui, v: &View, x: f32, w: f32, text: &str) {
    ui.space(12.);
    let y = ui.next_pos().y;
    line(ui, v, rect(x, y, w, 24.), text, Text::SmallBold, DARK.text);
    ui.space(26.);
}

fn note(ui: &mut Ui, v: &View, x: f32, w: f32, text: &str) {
    let layout = v.wrapped(ui, text, Text::Marginal, w, 6);
    let y = ui.next_pos().y;
    ui.painter().text(vec2(x, y), &layout, DARK.subdued);
    ui.space(layout.size.y + 8.);
}

fn button(ui: &mut Ui, v: &mut View, x: f32, mark: &'static str, label: &str) -> bool {
    let at = vec2(x, ui.next_pos().y + 2.);
    let r = widgets::button(ui, v, mark, at, label, Fill::Tinted, Size::Small);
    v.mark(ui, mark, r.rect);
    ui.space(ROW);
    r.clicked
}

/// A number between two buttons.
struct Number<'a> {
    mark: &'static str,
    label: &'a str,
    value: String,
    /// Whether it can go there, and what the button says.
    less: (bool, &'a str),
    more: (bool, &'a str),
}

impl Number<'_> {
    /// `true` for more, `false` for less.
    fn draw(self, ui: &mut Ui, v: &mut View, x: f32, w: f32) -> Option<bool> {
        let row = rect(x, ui.next_pos().y, w, ROW);
        ui.space(ROW);
        let y = row.center().y;
        let (less, more) = (vec2(row.max.x - APART - 16., y), vec2(row.max.x - 16., y));
        let label = rect(row.min.x, row.min.y, less.x - 24. - row.min.x, row.height());
        line(ui, v, label, self.label, Text::Small, DARK.subdued);
        let shown = v.figures(ui, &self.value, Text::Small);
        ui.painter().text(vec2((less.x + more.x - shown.size.x) * 0.5, y - shown.size.y * 0.5), &shown, DARK.text);
        v.mark(ui, self.mark, row);
        let mut to = None;
        for (at, icon, (can, tip), up) in [(less, Icon::Minus, self.less, false), (more, Icon::Plus, self.more, true)] {
            let mark = format!("{}-{}", self.mark, if up { "more" } else { "less" });
            let r = widgets::icon_button(ui, v, &mark, at, icon, 16., false, can, tip);
            v.mark(ui, mark, r.rect);
            if r.clicked && can {
                to = Some(up);
            }
        }
        to
    }
}
