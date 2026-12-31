//! The panel with the options of the extras for lyrics and full screen. It opens from the card of the extension and from
//! a button in the big player.

use super::manage::line;
use crate::motion::{self, fade, part_of, Curve, KEY_TEMPO_POPUP_MS};
use crate::theme::{radius, Text, DARK, ELEVATED};
use crate::widgets::{self, Fill, Size};
use crate::words::{fraction, percent, put, t};
use crate::{Icon, View};
use gravify_model::{Lyrics, LyricsSyncType, Track, Uri};
use gravify_state::builtin::{Align, BuiltIn, Change, Mode, Offsets, Shows, Stage, StageSet as Set};
use gravify_state::{Action, PlayingKind, Route, Setting};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::time::Duration;

const WIDTH: f32 = 380.;
const PAD: f32 = 16.;
const ROW: f32 = 40.;
/// Between the middles of the two buttons of a number. The number stands there.
const APART: f32 = 108.;
/// How long a new song says that its lyrics are not what was chosen, in seconds.
const NOTED: f64 = 6.;

const MODES: [(Mode, &str, &str); 2] = [(Mode::Synced, "synced", "Synced"), (Mode::Karaoke, "karaoke", "Karaoke")];
const SHOWS: [(Shows, &str, &str); 3] =
    [(Shows::AsOpened, "as-opened", "As opened"), (Shows::On, "on", "On"), (Shows::Off, "off", "Off")];
const ALIGNS: [(Align, &str, &str); 3] =
    [(Align::Left, "left", "Left"), (Align::Center, "center", "Center"), (Align::Right, "right", "Right")];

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
    let mode = v.app.lyrics_mode();
    if let Some(mode) = choices(ui, v, x, w, ("lyrics-mode", t("Mode")), &MODES, mode) {
        set(v, Set::Mode(mode));
    }
    let what = match mode {
        Mode::Synced => t("One whole line at a time."),
        Mode::Karaoke => t("Each word lights up when it is sung, if the lyrics have word times."),
    };
    note(ui, v, x, w, what);
    let playing = v.app.player.playing.as_ref().map(|p| p.item.uri());
    let lyrics = playing.and_then(|uri| v.app.store.lyrics.view(uri).ready());
    if let Some(words) = lyrics.and_then(|l| differs(v, l)) {
        note(ui, v, x, w, words);
    }

    heading(ui, v, x, w, t("Full screen"));
    let Some(stage) = v.app.stage() else {
        note(ui, v, x, w, t("These options don't change the classic lyrics."));
        ui.space(PAD - 8.);
        return;
    };
    let Stage { lyrics, align, below, .. } = *stage;
    if let Some(shows) = choices(ui, v, x, w, ("stage-lyrics", t("Lyrics in full screen")), &SHOWS, lyrics) {
        set(v, Set::Lyrics(shows));
    }
    if let Some(align) = choices(ui, v, x, w, ("stage-align", t("Alignment")), &ALIGNS, align) {
        set(v, Set::Align(align));
    }
    let words = t("Lyrics below the cover when the window is taller than wide");
    if switch(ui, v, x, w, ("stage-below", words), below) {
        set(v, Set::Below(!below));
    }
    ui.space(PAD);
}

/// Why the lyrics do not look the way that was chosen.
fn differs(v: &View, lyrics: &Lyrics) -> Option<&'static str> {
    let timed = lyrics.sync_type != LyricsSyncType::Unsynced;
    let words = lyrics.lines.iter().any(|l| !l.syllables.is_empty());
    (v.app.lyrics_mode() == Mode::Karaoke && timed && !words)
        .then(|| t("This song has no word times, so whole lines light up."))
}

/// What stands on the lyrics themselves: how they light up, and why they do not. It comes with the pointer, like the
/// button for the translation in the other corner.
pub(crate) fn controls(ui: &mut Ui, v: &mut View, track: &Track, lyrics: &Lyrics) {
    if !v.app.has(BuiltIn::StageExtras) || v.app.settings.classic_lyrics {
        return;
    }
    let area = ui.available();
    let now = ui.ctx.time;
    let id = ui.make_id("lyrics-controls");
    let over = ui.ctx.input.pointer.is_some_and(|p| area.contains(p));
    let keys = [id.with("mode")];
    let near = over || v.local.stage.is_open() || keys.iter().any(|k| ui.ctx.shows_focus(*k));
    let shown = fade(ui.ctx, id.with("visibility"), near, motion::LYRIC_TRANSLATE_MS, Curve::EASE_OUT);

    let why = differs(v, lyrics);
    // A new song says it for a while.
    let mut noted: Option<(Uri, f64)> = ui.ctx.take(id);
    match (&noted, why) {
        (_, None) => noted = None,
        (Some((song, _)), Some(_)) if *song == track.uri => {}
        _ => noted = Some((track.uri.clone(), now)),
    }
    let left = noted.as_ref().map_or(0., |(_, since)| since + NOTED - now);
    let says = fade(ui.ctx, id.with("note"), left > 0. || near, motion::LYRIC_TRANSLATE_MS, Curve::EASE_OUT);
    if left > 0. {
        ui.ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
    ui.ctx.set(id, noted);

    let layer = ui.ctx.layer(id, Order::Popup);
    let (clip, opacity, enabled) = (ui.clip.intersect(area), ui.opacity, ui.enabled);
    let mut bar = Ui::new(ui.ctx, layer, id, area);
    (bar.clip, bar.enabled) = (bar.clip.intersect(clip), enabled);
    // The other corner belongs to the translation.
    let mut edge = if lyrics.is_rtl { area.min.x + 32. } else { area.max.x - 32. };
    let mut next = |width: f32| {
        let x = if lyrics.is_rtl { edge } else { edge - width };
        edge = if lyrics.is_rtl { edge + width + 8. } else { x - 8. };
        x
    };
    if lyrics.sync_type != LyricsSyncType::Unsynced {
        bar.opacity = opacity * shown;
        let mode = v.app.lyrics_mode();
        let label = MODES.iter().find(|m| m.0 == mode).map_or("", |m| t(m.2));
        if pill(&mut bar, v, keys[0], "lyrics-mode", &mut next, area.max.y - 64., label, t("Mode")) {
            set(v, Set::Mode(if mode == Mode::Karaoke { Mode::Synced } else { Mode::Karaoke }));
        }
    }
    if let Some(words) = why.filter(|_| says > 0.) {
        bar.opacity = opacity * says;
        let words = v.wrapped(&mut bar, words, Text::Small, (area.width() - 96.).min(420.), 3);
        let size = words.size + vec2(32., 14.);
        let x = if lyrics.is_rtl { area.min.x + 32. } else { area.max.x - 32. - size.x };
        let back = rect(x, area.max.y - 72. - size.y, size.x, size.y);
        bar.painter().fill(back, Corner::Circular(16.), DARK.press.alpha(0.6));
        bar.painter().text(back.min + vec2(16., 7.), &words, DARK.text);
        v.mark(&bar, "lyrics-note", back);
    }
}

#[allow(clippy::too_many_arguments)]
fn pill(
    ui: &mut Ui,
    v: &mut View,
    id: Id,
    mark: &str,
    place: &mut dyn FnMut(f32) -> f32,
    y: f32,
    label: &str,
    tip: &str,
) -> bool {
    let text = v.text(ui, label, Text::SmallBold);
    let width = text.size.x + 32.;
    let r = rect(place(width), y, width, 32.);
    ui.focusable(id);
    let hit = ui.interact(id, r, Sense::Click);
    if hit.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    ui.painter().fill(r, Corner::Circular(16.), DARK.press.alpha(if hit.hovered { 0.5 } else { 0.3 }));
    ui.painter().text_centered(r, &text, DARK.text, 1.);
    ui.focus_ring(id, r, 16.);
    if let Some(node) = ui.ctx.access_edit(id) {
        node.label(format!("{tip}: {label}"));
    }
    v.mark(ui, mark, r);
    v.tip(ui, &hit, tip);
    hit.clicked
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

/// One of several, below their name. Each has a word for tests and one to read.
fn choices<T: Copy + PartialEq>(
    ui: &mut Ui,
    v: &mut View,
    x: f32,
    w: f32,
    (mark, label): (&'static str, &str),
    all: &[(T, &'static str, &'static str)],
    on: T,
) -> Option<T> {
    line(ui, v, rect(x, ui.next_pos().y + 4., w, 24.), label, Text::Small, DARK.subdued);
    ui.space(32.);
    let mut at = vec2(x, ui.next_pos().y);
    let mut new = None;
    for &(one, name, words) in all {
        let wide = v.text(ui, t(words), Text::Small).size.x + 24.;
        if at.x > x && at.x + wide > x + w {
            at = vec2(x, at.y + ROW);
            ui.space(ROW);
        }
        let mark = format!("{mark}:{name}");
        let r = widgets::chip(ui, v, &mark, at, t(words), one == on);
        v.mark(ui, mark, r.rect);
        at.x = r.rect.max.x + 8.;
        if r.clicked && one != on {
            new = Some(one);
        }
    }
    ui.space(ROW);
    new
}

/// True when it was clicked.
fn switch(ui: &mut Ui, v: &mut View, x: f32, w: f32, (mark, label): (&'static str, &str), on: bool) -> bool {
    let words = v.wrapped(ui, label, Text::Small, w - 44., 3);
    let row = rect(x, ui.next_pos().y, w, (words.size.y + 18.).max(ROW));
    ui.space(row.height());
    ui.painter().text(vec2(x, row.center().y - words.size.y * 0.5), &words, DARK.subdued);
    let clicked = widgets::toggle(ui, v, mark, vec2(row.max.x, row.center().y), on);
    let id = ui.make_id(mark);
    if let Some(node) = ui.ctx.access_edit(id) {
        node.label(label.to_owned());
    }
    v.mark(ui, mark, rect(row.max.x - 28., row.center().y - 8., 28., 16.));
    clicked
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
