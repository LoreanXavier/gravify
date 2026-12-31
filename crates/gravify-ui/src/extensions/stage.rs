//! The panel with the options of the extras for lyrics and full screen. It opens from the card of the extension and from
//! a button in the big player.

use super::manage::line;
use crate::motion::{self, fade, part_of, Curve, KEY_TEMPO_POPUP_MS};
use crate::theme::{radius, Text, DARK, ELEVATED};
use crate::widgets::{self, Fill, Size};
use crate::words::{fraction, percent, put, t};
use crate::{Icon, View};
use gravify_model::{Lyrics, LyricsSyncType, RgbColor, Track, Uri};
use gravify_state::builtin::{
    shortened, Album, Align, Background, BuiltIn, Change, Height, Mode, Next, Offsets, Seen, Short, Shows,
};
use gravify_state::builtin::{Source, Stage, StageSet as Set};
use gravify_state::{Action, PlayingKind, Repeat, Route, Setting};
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

const SIDES: [(bool, &str, &str); 2] = [(false, "left", "Left"), (true, "right", "Right")];
const HEIGHTS: [(Height, &str, &str); 3] =
    [(Height::Top, "top", "Top"), (Height::Middle, "middle", "Middle"), (Height::Bottom, "bottom", "Bottom")];

const SEEN: [(Seen, &str, &str); 3] = [
    (Seen::Always, "always", "Always"),
    (Seen::Moving, "moving", "When the mouse moves"),
    (Seen::Never, "never", "Never"),
];
const ALBUMS: [(Album, &str, &str); 3] =
    [(Album::Off, "off", "Off"), (Album::Name, "name", "Name"), (Album::Date, "date", "Name and release date")];
const NEXTS: [(Next, &str, &str); 3] =
    [(Next::Smart, "smart", "Near the end"), (Next::Always, "always", "Always"), (Next::Never, "never", "Never")];
const BACKGROUNDS: [(Background, &str, &str); 4] = [
    (Background::Colors, "colors", "Colors of the cover"),
    (Background::Cover, "cover", "Cover"),
    (Background::Artist, "artist", "Picture of the artist"),
    (Background::Solid, "solid", "One color"),
];
/// How long things stay after the mouse has moved, in seconds.
const REST: f64 = 3.;

#[derive(Default)]
pub(crate) struct State {
    open: Option<Open>,
    /// How high everything in it was in the last frame.
    tall: f32,
    /// When the mouse moved last in full screen.
    moved: f64,
    full: bool,
    pub shown: Shown,
    /// The picture behind the song.
    pub room: crate::theme::backdrop::Room,
    /// What is being typed as a color.
    hex: Option<String>,
}

/// How much is there of what the options can hide, from 0 to 1.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Shown {
    pub player: f32,
    pub buttons: f32,
    pub context: f32,
    clock: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self { player: 1., buttons: 1., context: 1., clock: false }
    }
}

/// What was opened, and from where.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Place {
    /// The options, from the card of the extension.
    Page,
    /// The options, from the big player.
    Player,
    /// The sources, from the lyrics.
    Lyrics,
}

#[derive(Clone, Copy)]
struct Open {
    place: Place,
    /// The button it hangs on.
    from: Rect,
    since: f64,
    opener: Option<Id>,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// How much of the shade behind the upper edge is needed.
    pub fn top(&self) -> f32 {
        let s = &self.shown;
        if s.clock {
            1.
        } else {
            s.buttons.max(s.context)
        }
    }

    /// The button was clicked, or drawn at another place.
    pub fn button(&mut self, r: &Response, clicked: bool, place: Place, now: f64) {
        match &mut self.open {
            Some(open) if open.place == place && clicked => self.open = None,
            Some(open) if open.place == place => open.from = r.rect,
            _ if clicked => {
                self.open = Some(Open { place, from: r.rect, since: now, opener: Some(r.id) });
                self.tall = 0.;
            }
            _ => {}
        }
    }
}

/// The options for what fills the screen. `None` in the window, and with the classic lyrics.
pub(crate) fn full<'a>(v: &View<'a>) -> Option<&'a Stage> {
    v.app.stage().filter(|_| v.local.cinema.active() && v.local.cinema.fullscreen())
}

/// Decides before each frame what of the full screen is there. `bar` is where the player stands.
pub(crate) fn watch(ctx: &mut Context, v: &mut View, bar: Rect) {
    let Some(&Stage { player, buttons, context, clock, .. }) = full(v) else {
        (v.local.stage.shown, v.local.stage.full) = (Shown::default(), false);
        v.local.stage.room.clear(ctx);
        return;
    };
    let input = &ctx.input;
    let moves = input.delta != Vec2::ZERO || input.pressed || input.scroll != Vec2::ZERO;
    let moves = moves || input.keys.iter().any(|(key, _)| *key == Key::Tab);
    // Whoever is about to use one of them keeps them, and so does what has been opened from them.
    let over = input.pointer.is_some_and(|p| bar.contains(p) || p.y < 72.);
    let open = v.local.menu.is_some() || v.app.dialog.is_some() || v.local.key_tempo.is_open();
    let stays = over || open || v.local.stage.is_open();
    let state = &mut v.local.stage;
    if moves || stays || !std::mem::replace(&mut state.full, true) {
        state.moved = ctx.time;
    }
    let left = state.moved + REST - ctx.time;
    let id = Id::new("full screen extras");
    let mut part = |what: &str, seen: Seen| {
        let on = seen == Seen::Always || seen == Seen::Moving && left > 0.;
        fade(ctx, id.with(what), on, motion::LYRIC_TRANSLATE_MS, Curve::EASE_OUT)
    };
    let shown = Shown {
        player: part("player", player),
        buttons: part("buttons", buttons),
        context: part("context", context),
        clock,
    };
    v.local.stage.shown = shown;
    if left > 0. && !stays && [player, buttons, context].contains(&Seen::Moving) {
        ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
}

/// What was there before [`fade_in`].
pub(crate) struct Before {
    opacity: f32,
    clip: Rect,
    ghost: bool,
}

/// What is drawn from here on is there by `part`. What is gone cannot be pressed.
pub(crate) fn fade_in(ui: &mut Ui, part: f32) -> Before {
    let ghost = ui.ctx.draw_only(true);
    ui.ctx.draw_only(ghost || part < 0.5);
    let before = Before { opacity: ui.opacity, clip: ui.clip, ghost };
    ui.opacity *= part;
    if part <= 0. {
        ui.clip = Rect::default();
    }
    before
}

impl Before {
    pub fn back(self, ui: &mut Ui) {
        (ui.opacity, ui.clip) = (self.opacity, self.clip);
        ui.ctx.draw_only(self.ghost);
    }
}

pub(crate) fn faded<R>(ui: &mut Ui, part: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
    let before = fade_in(ui, part);
    let result = f(ui);
    before.back(ui);
    result
}

/// The time at the upper left. Returns how much room it takes there.
pub(crate) fn clock(ui: &mut Ui, v: &mut View, at: Vec2) -> f32 {
    if !full(v).is_some_and(|s| s.clock) {
        return 0.;
    }
    let now = v.local.unix_time();
    let words = v.figures(ui, &crate::words::hour(now.saturating_add(v.local.utc_offset)), Text::BodyBold);
    ui.painter().text(at, &words, DARK.text);
    v.mark(ui, "cinema-clock", Rect::from_min_size(at, words.size));
    ui.ctx.request_repaint_after(Duration::from_secs((60 - now.rem_euclid(60)) as u64));
    words.size.x + 20.
}

/// The song after this one. `ground` where a picture can be behind it.
pub(crate) fn next(ui: &mut Ui, v: &mut View, place: Rect, ground: bool) {
    let Some(stage) = full(v) else { return };
    let (when, limit, short) = (stage.next, u64::from(stage.seconds()) * 1000, stage.short.next);
    if when == Next::Never {
        return;
    }
    let player = &v.app.player;
    let row = player.upcoming().first().filter(|_| player.repeat.get() != Repeat::Track);
    let left = player.duration_ms.saturating_sub(player.position_ms(ui.ctx.time));
    let near = when == Next::Always || left <= limit;
    let id = ui.make_id("next song");
    let part = fade(ui.ctx, id, near && row.is_some(), motion::LYRIC_TRANSLATE_MS, Curve::EASE_OUT);
    if !near && player.is_playing.get() {
        let wait = (left - limit) as f64 / 1000. / f64::from(player.speed.get().max(0.01));
        ui.ctx.request_repaint_after(Duration::from_secs_f64(wait));
    }
    let Some(row) = row.filter(|_| part > 0. && place.width() >= 160.) else { return };
    let s = crate::panel::song(&row.item);
    let title = if short { shortened(s.title) } else { s.title.into() };
    let by = s.artists.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ");
    let room = place.width() - 72.;
    let lines = [
        (v.fit(ui, t("Next up"), Text::Marginal, room), Color::white(0.7)),
        (v.fit(ui, &title, Text::SmallBold, room), Color::WHITE),
        (v.fit(ui, if by.is_empty() { s.by } else { &by }, Text::Marginal, room), Color::white(0.7)),
    ];
    let width = lines.iter().map(|(line, _)| line.size.x).fold(0., f32::max) + 72.;
    let area = rect(place.min.x, place.min.y, width, place.height());
    faded(ui, part, |ui| {
        if ground {
            ui.painter().fill(area, Corner::Circular(*radius::CARD), DARK.base.alpha(0.5));
        }
        // Without a ground the cover stands at the edge.
        let cover = rect(area.min.x + if ground { 4. } else { 0. }, area.min.y + 4., 48., 48.);
        widgets::picture(ui, v, cover, s.images, s.uri.kind(), widgets::Shape::Square(*radius::COVER));
        let mut y = area.min.y + (area.height() - lines.iter().map(|(line, _)| line.size.y).sum::<f32>()) * 0.5;
        for (line, ink) in &lines {
            ui.painter().text(vec2(cover.max.x + 12., y), line, *ink);
            y += line.size.y;
        }
        v.mark(ui, "cinema-next", area);
    });
}

fn set(v: &mut View, set: Set) {
    v.act(Action::Set(Setting::BuiltIn(Change::Stage(set))));
}

pub(crate) fn popup(ctx: &mut Context, v: &mut View) {
    let Some(open) = v.local.stage.open else { return };
    let page = open.place == Place::Page;
    let there = v.local.cinema.active() != page && (!page || v.app.page().route == Route::Extensions);
    if !there || !v.app.has(BuiltIn::StageExtras) {
        v.local.stage.open = None;
        return;
    }
    let screen = ctx.screen.shrink(12.);
    // The first frame does not know yet how much there is. Nobody sees it.
    let first_frame = v.local.stage.tall <= 0.;
    let below = open.from.max.y + 8.;
    // Below its button if there is room enough, or as high as it needs.
    let above = open.from.min.y - 8.;
    let sources = open.place == Place::Lyrics;
    let room = if sources { above - screen.min.y } else { screen.max.y - below }.max(screen.height().min(420.));
    let tall = if first_frame { room } else { v.local.stage.tall.min(room) };
    let width = WIDTH.min(screen.width());
    let top = if sources { above - tall } else { below };
    let area = rect(open.from.max.x - width, top, width, tall).clamp_inside(screen);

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
            let (x, w) = (area.min.x + PAD, width - 2. * PAD);
            if sources {
                ui.space(PAD - 12.);
                sources_of_lyrics(ui, v, x, w);
                ui.space(PAD - 8.);
            } else {
                options(ui, v, x, w);
            }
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
    sources_of_lyrics(ui, v, x, w);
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
    let lyrics = playing.and_then(|uri| Some((uri, v.app.store.lyrics.view(uri).ready()?)));
    if let Some(words) = lyrics.and_then(|(uri, l)| differs(v, uri, l)) {
        note(ui, v, x, w, &words);
    }

    heading(ui, v, x, w, t("Full screen"));
    let Some(stage) = v.app.stage() else {
        note(ui, v, x, w, t("These options don't change the classic lyrics."));
        return reset(ui, v, x, w);
    };
    let Stage { lyrics, align, below, cover_right, cover_alone, cover_height, .. } = *stage;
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
    let beside = ("stage-cover-beside", t("Cover beside the lyrics"));
    if let Some(right) = choices(ui, v, x, w, beside, &SIDES, cover_right) {
        set(v, Set::CoverRight(right));
    }
    if let Some(align) = choices(ui, v, x, w, ("stage-cover-alone", t("Cover without lyrics")), &ALIGNS, cover_alone) {
        set(v, Set::CoverAlone(align));
    }
    let height = ("stage-cover-height", t("Height of the cover"));
    if let Some(height) = choices(ui, v, x, w, height, &HEIGHTS, cover_height) {
        set(v, Set::CoverHeight(height));
    }

    heading(ui, v, x, w, t("Around the lyrics"));
    around(ui, v, x, w);
    heading(ui, v, x, w, t("Background"));
    background(ui, v, x, w);
    heading(ui, v, x, w, t("Start"));
    let start = v.app.settings.built_in.stage.start;
    if switch(ui, v, x, w, ("stage-start", t("Open full screen when gravify starts")), start) {
        set(v, Set::Start(!start));
    }
    reset(ui, v, x, w);
}

fn reset(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    ui.space(8.);
    if button(ui, v, x, "stage-reset", t("Reset to defaults")) {
        set(v, Set::Reset);
        v.local.stage.hex = None;
    }
    note(ui, v, x, w, t("The timing of your songs stays."));
    ui.space(PAD - 8.);
}

const COLORS: [u32; 8] = [0x000000, 0x1f1f24, 0x1f2a44, 0x123a3a, 0x1d3b26, 0x4a1f2d, 0x43245c, 0x4a3218];

fn background(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let stage = &v.app.settings.built_in.stage;
    let (background, color, blur, bright) = (stage.background, stage.color.0, stage.blur(), stage.brightness());
    if let Some(one) = choices(ui, v, x, w, ("stage-background", t("Behind the song")), &BACKGROUNDS, background) {
        set(v, Set::Background(one));
    }
    match background {
        Background::Colors => {}
        Background::Solid => {
            let y = ui.next_pos().y + 16.;
            for (i, one) in COLORS.into_iter().enumerate() {
                let one = RgbColor::from_u32(one);
                let ink = crate::theme::c(one);
                let name = format!("#{:06x}", one.to_u32());
                let at = vec2(x + 12. + i as f32 * 34., y);
                let r = widgets::swatch(ui, ("stage-color", i), at, ink, one == color, &name);
                v.mark(ui, format!("stage-color:{}", &name[1..]), r.rect);
                if r.clicked {
                    set(v, Set::Color(one));
                    v.local.stage.hex = None;
                }
            }
            ui.space(ROW);
            typed_color(ui, v, x, w, color);
        }
        Background::Cover | Background::Artist => {
            if background == Background::Artist {
                note(ui, v, x, w, t("Songs without a wide picture of their artist show the colors of the cover."));
            }
            let steps = [
                ("stage-blur", t("Blur"), blur, 0, [t("Less blur"), t("More blur")], Set::Blur as fn(u8) -> Set),
                (
                    "stage-brightness",
                    t("Brightness"),
                    bright,
                    Stage::DARKEST,
                    [t("Darker"), t("Brighter")],
                    Set::Brightness,
                ),
            ];
            for (mark, label, now, least, [less, more], to) in steps {
                let step =
                    Number { mark, label, value: percent(now), less: (now > least, less), more: (now < 100, more) };
                match step.draw(ui, v, x, w) {
                    Some(false) => set(v, to(now - Stage::STEP)),
                    Some(true) => set(v, to(now + Stage::STEP)),
                    None => {}
                }
            }
            note(ui, v, x, w, t("A bright picture is darkened so that the text stays readable."));
        }
    }
}

fn typed_color(ui: &mut Ui, v: &mut View, x: f32, w: f32, color: RgbColor) {
    let row = rect(x, ui.next_pos().y, w, ROW + 4.);
    line(ui, v, Rect { max: vec2(row.max.x - 128., row.max.y), ..row }, t("Color code"), Text::Small, DARK.subdued);
    let area = rect(row.max.x - 120., row.min.y + 4., 120., 36.);
    let shown = format!("#{:06x}", color.to_u32());
    let mut hex = v.local.stage.hex.take().unwrap_or(shown);
    let before = hex.clone();
    let r = widgets::field(ui, v, "stage-hex", area, &mut hex, "#1f2a44", widgets::Field::Text);
    v.mark(ui, "stage-hex", area);
    ui.space(ROW + 8.);
    let typed = hex.trim().trim_start_matches('#');
    let fits = typed.len() == 6 && typed.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some(color) = RgbColor::from_hex(typed).filter(|_| fits && hex != before) {
        set(v, Set::Color(color));
    }
    let words = if fits {
        t("A light color is darkened so that the text stays readable.")
    } else {
        t("Six digits from 0 to f.")
    };
    note(ui, v, x, w, words);
    v.local.stage.hex = ui.ctx.has_focus(r.id).then_some(hex);
}

fn around(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let stage = &v.app.settings.built_in.stage;
    let Stage { player, buttons, context, album, short, clock, next, .. } = *stage;
    let seconds = stage.seconds();
    if let Some(seen) = choices(ui, v, x, w, ("stage-player", t("Player bar")), &SEEN, player) {
        set(v, Set::Player(seen));
    }
    if let Some(seen) = choices(ui, v, x, w, ("stage-buttons", t("Buttons at the top")), &SEEN, buttons) {
        set(v, Set::Buttons(seen));
    }
    if buttons == Seen::Never {
        note(ui, v, x, w, t("Escape always leaves full screen. The Extensions page brings the buttons back."));
    }
    if let Some(seen) = choices(ui, v, x, w, ("stage-context", t("Name at the top left")), &SEEN, context) {
        set(v, Set::Context(seen));
    }
    if let Some(album) = choices(ui, v, x, w, ("stage-album", t("Album below the title")), &ALBUMS, album) {
        set(v, Set::Album(album));
    }
    if album == Album::Date {
        note(ui, v, x, w, t("The date is there if gravify has loaded it already."));
    }
    let shorts = [
        ("stage-short-title", t("Short title"), short.title, Short { title: !short.title, ..short }),
        ("stage-short-album", t("Short album name"), short.album, Short { album: !short.album, ..short }),
        ("stage-short-next", t("Short title of the next song"), short.next, Short { next: !short.next, ..short }),
    ];
    for (mark, label, on, other) in shorts {
        if switch(ui, v, x, w, (mark, label), on) {
            set(v, Set::Short(other));
        }
    }
    note(ui, v, x, w, t("Leaves out additions such as “(feat. …)” and “- Remastered”."));
    if switch(ui, v, x, w, ("stage-clock", t("Clock")), clock) {
        set(v, Set::Clock(!clock));
    }
    if let Some(next) = choices(ui, v, x, w, ("stage-next", t("Next song")), &NEXTS, next) {
        set(v, Set::Next(next));
    }
    if next != Next::Smart {
        return;
    }
    let step = Number {
        mark: "stage-seconds",
        label: t("Before the end"),
        value: put("{0} sec", &seconds.to_string()),
        less: (seconds > Stage::LATEST, t("Show it later")),
        more: (seconds < Stage::SOONEST, t("Show it earlier")),
    };
    match step.draw(ui, v, x, w) {
        Some(false) => set(v, Set::Seconds(seconds - Stage::SECONDS)),
        Some(true) => set(v, Set::Seconds(seconds + Stage::SECONDS)),
        None => {}
    }
}

/// Who can be asked for lyrics, and what each of them learns.
fn sources_of_lyrics(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    heading(ui, v, x, w, t("Source of the lyrics"));
    let chosen = v.app.lyrics_source();
    for source in Source::ALL {
        let (key, learns) = match source {
            Source::Spotify => ("spotify", t("The lyrics that Spotify has. Nobody else is asked.")),
            Source::Lrclib => ("lrclib", t("LRCLIB receives the title, artist, album and length of the song.")),
            Source::LrcRed => {
                ("lrc-red", t("lrc.red receives the code of the recording (ISRC). gravify asks Spotify for it first."))
            }
            Source::Netease => {
                let words = "NetEase Cloud Music in China receives the title and the artist. It often has Chinese translations.";
                ("netease", t(words))
            }
            Source::Genius => ("genius", t("Genius receives the title and the artist. Its lyrics have no times.")),
        };
        let words = v.wrapped(ui, learns, Text::Marginal, w - 28., 4);
        let row = rect(x - 8., ui.next_pos().y, w + 16., words.size.y + 36.);
        ui.space(row.height());
        let id = ui.make_id(("lyrics-source", key));
        ui.focusable(id);
        let hit = ui.interact(id, row, Sense::Click);
        if hit.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            ui.painter().fill(row, Corner::Circular(*radius::CARD), ELEVATED.highlight);
        }
        ui.focus_ring(id, row, *radius::CARD);
        let name = rect(x + 28., row.min.y + 6., w - 28., 22.);
        if source == chosen {
            ui.painter().icon(vec2(x + 8., name.center().y), 16., Icon::Check, DARK.text);
        }
        line(ui, v, name, source.name(), if source == chosen { Text::SmallBold } else { Text::Small }, DARK.text);
        ui.painter().text(vec2(name.min.x, name.max.y), &words, DARK.subdued);
        if let Some(node) = ui.ctx.access_edit(id) {
            node.label(format!("{}. {learns}", source.name()));
            node.toggled(source == chosen);
        }
        v.mark(ui, format!("lyrics-source:{key}"), row);
        if hit.clicked && source != chosen {
            set(v, Set::Source(source));
        }
    }
    ui.space(8.);
    note(
        ui,
        v,
        x,
        w,
        t("They are asked for the song that plays and the next one, and they see your internet address."),
    );
}

/// Why the lyrics are not what was chosen.
fn differs(v: &View, song: &Uri, lyrics: &Lyrics) -> Option<String> {
    if v.app.lyrics_from_elsewhere(song, lyrics) {
        let words = "{0} has no matching lyrics for this song. These are from Spotify.";
        return Some(put(words, v.app.lyrics_source().name()));
    }
    let timed = lyrics.sync_type != LyricsSyncType::Unsynced;
    let words = lyrics.lines.iter().any(|l| !l.syllables.is_empty());
    (v.app.lyrics_mode() == Mode::Karaoke && timed && !words)
        .then(|| t("This song has no word times, so whole lines light up.").to_owned())
}

/// What stands on the lyrics themselves: where they come from, how they light up, and why they do not. It comes with
/// the pointer, like the button for the translation in the other corner. Who gave them stays there as long as the player bar,
/// if somebody else than Spotify was chosen.
pub(crate) fn controls(ui: &mut Ui, v: &mut View, track: &Track, lyrics: Option<&Lyrics>) {
    if !v.app.has(BuiltIn::StageExtras) || v.app.settings.classic_lyrics {
        return;
    }
    let area = ui.available();
    let now = ui.ctx.time;
    let id = ui.make_id("lyrics-controls");
    let over = ui.ctx.input.pointer.is_some_and(|p| area.contains(p));
    let keys = [id.with("mode"), id.with("source")];
    let rtl = lyrics.is_some_and(|l| l.is_rtl);
    let near = over || v.local.stage.is_open() || keys.iter().any(|k| ui.ctx.shows_focus(*k));
    let shown = fade(ui.ctx, id.with("visibility"), near, motion::LYRIC_TRANSLATE_MS, Curve::EASE_OUT);

    let why = lyrics.and_then(|l| differs(v, &track.uri, l));
    // A new song says it for a while, and so does another reason.
    let mut noted: Option<(Uri, String, f64)> = ui.ctx.take(id);
    match (&noted, &why) {
        (_, None) => noted = None,
        (Some((song, before, _)), Some(why)) if *song == track.uri && before == why => {}
        (_, Some(why)) => noted = Some((track.uri.clone(), why.clone(), now)),
    }
    let left = noted.as_ref().map_or(0., |(.., since)| since + NOTED - now);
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
    let mut edge = if rtl { area.min.x + 32. } else { area.max.x - 32. };
    let mut next = |width: f32| {
        let x = if rtl { edge } else { edge - width };
        edge = if rtl { edge + width + 8. } else { x - 8. };
        x
    };
    // In a small place the translation has the lower row for itself.
    let y = area.max.y - if area.width() < 480. { 104. } else { 64. };
    bar.opacity = opacity * shown;
    let r = pill(&mut bar, v, keys[1], "lyrics-source", &mut next, y, v.app.lyrics_source().name(), t("Source"));
    v.local.stage.button(&r, r.clicked, Place::Lyrics, now);
    if lyrics.is_some_and(|l| l.sync_type != LyricsSyncType::Unsynced) {
        let mode = v.app.lyrics_mode();
        let label = MODES.iter().find(|m| m.0 == mode).map_or("", |m| t(m.2));
        if pill(&mut bar, v, keys[0], "lyrics-mode", &mut next, y, label, t("Mode")).clicked {
            set(v, Set::Mode(if mode == Mode::Karaoke { Mode::Synced } else { Mode::Karaoke }));
        }
    }
    if let Some(words) = why.filter(|_| says > 0.) {
        bar.opacity = opacity * says;
        let words = v.wrapped(&mut bar, &words, Text::Small, (area.width() - 96.).min(420.), 3);
        let size = words.size + vec2(32., 14.);
        let x = if rtl { area.min.x + 32. } else { area.max.x - 32. - size.x };
        let back = rect(x, y - 8. - size.y, size.x, size.y);
        bar.painter().fill(back, Corner::Circular(16.), DARK.press.alpha(0.6));
        bar.painter().text(back.min + vec2(16., 7.), &words, DARK.text);
        v.mark(&bar, "lyrics-note", back);
    }
    // It comes and goes with the player.
    let there = v.local.stage.shown.player;
    if let Some(lyrics) = lyrics.filter(|_| there > 0. && v.app.lyrics_source() != Source::Spotify) {
        bar.opacity = opacity * there;
        let words = put("Lyrics provided by {0}", Source::of(lyrics).name());
        let words = v.fit(&mut bar, &words, Text::Marginal, area.width() - 64.);
        let x = if rtl { area.min.x + 32. } else { area.max.x - 32. - words.size.x };
        let at = vec2(x, area.max.y - 26.);
        bar.painter().text(at, &words, Color::white(0.7));
        v.mark(&bar, "lyrics-from", Rect::from_min_size(at, words.size));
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
) -> Response {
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
    hit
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
