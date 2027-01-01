//! The lines and how they follow the song. All places show the same ones.
use super::score::{beats, rests, Part, Score, SETTLE};
use super::Host;
use crate::extensions::stage;
use crate::motion::{self, Curve};
use crate::pages::lyrics::sought;
use crate::theme::{self, Text};
use crate::view::View;
use crate::widgets::{Entry, Heights, Open};
use crate::words::{put, t};
use crate::Icon;
use gravify_model::{LyricLine, Lyrics, Track, Uri};
use gravify_state::builtin::Align;
use gravify_state::Action;
use rust_glass::context::Cursor;
use rust_glass::paint::{Lit, Sung};
use rust_glass::prelude::*;
use rust_glass::text::{TextAlign, TextLayout};
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_position};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Where the middle of the line that is sung stands.
const FOCUS: f32 = 0.4;
/// How much larger that line is.
const GROW: f32 = 0.04;
/// The second voice, and what stands below a line.
const VOICE: f32 = 0.72;
const BELOW: f32 = 0.56;
/// Between two lines, and around the line of a pause, in em.
const GAP: f32 = 0.62;
const QUIET: f32 = 0.9;
/// The line that says who provided them.
const SOURCE: f32 = 24.;

/// One part of the song on its way to its place, and to its look there.
#[derive(Clone, Copy)]
struct Row {
    lag: Spring,
    /// What was sung of it, and what was not.
    ink: [Spring; 2],
    grow: Spring,
}

#[derive(Default)]
struct Follow {
    song: Option<(Uri, usize, usize, u64)>,
    place: (u32, u32, bool, bool, f32),
    score: Rc<Score>,
    sizes: Heights,
    now: Option<usize>,
    /// Position and time of the last frame, and whether the song was playing.
    last: Option<(u64, f64, bool)>,
    /// The parts near the view.
    rows: Vec<(usize, Row)>,
    /// The last change moved the lines up.
    up: bool,
    /// The user holds the lines until then.
    free_until: f64,
    free: bool,
    arrive: Spring,
    focused: bool,
    guard: f64,
    ignore_press: bool,
}

struct Piece {
    layout: Rc<TextLayout>,
    at: Vec2,
    line: usize,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Sung,
    Below,
}

struct Look<'a> {
    lyrics: &'a Lyrics,
    translations: Option<&'a [Arc<str>]>,
    latin: bool,
    size: f32,
    width: f32,
    align: Align,
}

/// Where something stands that is not as wide as its place.
fn side(align: Align, area: Rect, width: f32) -> f32 {
    match align {
        Align::Left => area.min.x,
        Align::Center => area.center().x - width * 0.5,
        Align::Right => area.max.x - width,
    }
}

impl Look<'_> {
    /// A part as it is laid out in its place, and how high it is without the gap below it.
    fn part(&self, ui: &mut Ui, part: &Part) -> (Vec<Piece>, f32) {
        let Part::Lines(lines) = part else { return (Vec::new(), self.size * QUIET) };
        let mut pieces = Vec::with_capacity(lines.len());
        let mut y = 0.;
        for i in lines.clone() {
            let line = &self.lyrics.lines[i];
            let size = if i == lines.start { self.size } else { self.size * VOICE };
            let mut add = |ui: &mut Ui, text: &str, size: f32, kind: Kind| {
                let mut style = theme::verse(size, kind == Kind::Sung).wrap(self.width);
                style.align = match self.align {
                    Align::Left => TextAlign::Left,
                    Align::Center => TextAlign::Center,
                    Align::Right => TextAlign::Right,
                };
                let layout = ui.layout_text(text, &style);
                let height = layout.size.y;
                pieces.push(Piece { layout, at: vec2(0., y), line: i, kind });
                y += height;
            };
            add(ui, &line.words, size, Kind::Sung);
            let latin = line.transliterated_words.as_deref().filter(|t| self.latin && !t.is_empty());
            let translated = self.translations.and_then(|all| all.get(i)).map(|t| &**t).filter(|t| !t.is_empty());
            for text in [latin, translated].into_iter().flatten() {
                add(ui, text, size * BELOW, Kind::Below);
            }
        }
        (pieces, y)
    }
}

/// How bright a part is: what was sung of it, and the rest.
fn ink(at: usize, now: Option<usize>, synced: bool, free: bool) -> [f32; 2] {
    let Some(now) = now else { return [if synced { 0.55 } else { 0.9 }; 2] };
    if at == now {
        return [1., 0.42];
    }
    let far = at.abs_diff(now) as f32 - 1.;
    let dim = if at > now { (0.52 - far * 0.06).max(0.28) } else { (0.34 - far * 0.05).max(0.2) };
    [if free { 0.62 } else { dim }; 2]
}

/// The clusters of a held syllable rise one after the other and come down together.
fn rise(since: f32, time: f32, along: f32) -> f32 {
    let up = ((since / time - along * 0.6) / 0.4).clamp(0., 1.);
    let down = ((since - time) / SETTLE as f32).clamp(0., 1.);
    Curve::EASE_OUT.at(up) * (1. - Curve::EASE_IN_OUT.at(down))
}

/// `grown` is how large it is, and the point that stays where it is.
fn sung(ui: &mut Ui, at: Vec2, piece: &Piece, line: &LyricLine, ms: u64, colors: [Color; 2], grown: (f32, Vec2)) {
    struct Lights {
        bytes: Range<usize>,
        lit: Lit,
        held: Option<(f32, f32, f32)>,
    }
    let layout = &piece.layout;
    let soft = layout.size.y / layout.rows().len().max(1) as f32 * 0.18;
    let still = ui.ctx.theme.reduce_motion;
    let lights: Vec<Lights> = beats(line, ms)
        .map(|b| {
            let bytes = b.bytes.0..b.bytes.1;
            let ends = layout.span(bytes.start, bytes.end).filter(|_| b.part > 0. && b.part < 1.);
            let lit = ends.map_or(Lit::Part(b.part.floor()), |(left, right)| {
                // Which way this word runs is seen in where its first letter stands.
                let first = layout.span(bytes.start, bytes.start + 1).map_or(left, |s| (s.0 + s.1) * 0.5);
                let back = first > (left + right) * 0.5;
                let (from, to) = if back { (right + soft, left - soft) } else { (left - soft, right + soft) };
                Lit::Edge { at: from + (to - from) * b.part, soft: if back { -soft } else { soft } }
            });
            let held = b.held.filter(|_| !still).map(|(since, time)| (since, time, bytes.len().max(1) as f32));
            Lights { bytes, lit, held }
        })
        .collect();
    ui.painter().text_sung(at, layout, colors, grown.0, grown.1, |byte| {
        let i = lights.partition_point(|l| l.bytes.start <= byte);
        let Some(l) = i.checked_sub(1).map(|i| &lights[i]) else { return Sung::default() };
        let lift =
            l.held.map_or(0., |(since, time, bytes)| 0.07 * rise(since, time, (byte - l.bytes.start) as f32 / bytes));
        Sung { lit: l.lit, lift, ..Sung::default() }
    });
}

/// The line that fills until somebody sings again.
fn quiet(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    size: f32,
    (align, rtl): (Align, bool),
    [on, off]: [Color; 2],
    part: Option<f32>,
) {
    let thick = (size * 0.09).max(2.);
    let width = (size * 4.2).min(area.width());
    let left = side(align, area, width);
    let line = rect(left, area.center().y - thick * 0.5, width, thick);
    ui.painter().fill(line, thick * 0.5, off.fade(0.5));
    if let Some(part) = part {
        let w = (width * part).max(thick);
        let x = if rtl { line.max.x - w } else { left };
        ui.painter().fill(rect(x, line.min.y, w, thick), thick * 0.5, on.fade(0.9));
        v.mark(ui, "lyrics-pause", line);
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    v: &mut View,
    track: &Track,
    lyrics: &Lyrics,
    host: Host,
    [ground, color]: [Color; 2],
    translations: Option<&[Arc<str>]>,
) {
    let area = ui.available();
    if !area.is_positive() {
        return;
    }
    let (time, dt) = (ui.ctx.time, ui.ctx.dt);
    let still = ui.ctx.theme.reduce_motion;
    let player = &v.app.player;
    let ms = v.app.lyrics_ms(&track.uri, time);
    let speed = player.speed.get().max(0.01);
    let id = ui.make_id("our-lines");
    let mut state: Follow = ui.ctx.take(id);

    let song = (track.uri.clone(), lyrics.lines.as_ptr() as usize, lyrics.lines.len(), track.duration_ms);
    let latin = v.app.settings.lyrics_latin;
    let size = host.size(area.size(), v.app.lyrics_scale());
    let place = (area.width().to_bits(), area.height().to_bits(), translations.is_some(), latin, size);
    let fresh = state.song.as_ref() != Some(&song);
    if fresh {
        // The first song is there at once, the next one comes in.
        let arrive = Spring::new(if state.song.is_some() && !still { 0. } else { 1. });
        let score = Rc::new(Score::new(lyrics, track.duration_ms));
        state = Follow { song: Some(song), score, arrive, focused: ui.ctx.input.focused, ..Follow::default() };
    }
    if state.place != place {
        (state.place, state.sizes) = (place, Heights::default());
    }
    let score = state.score.clone();
    let count = score.moments.len();
    // Arabic and Hebrew begin on the right unless another place was chosen.
    let chosen = stage::full(v).filter(|_| host == Host::Stage);
    let align = match chosen.map_or(Align::Left, |s| s.align) {
        Align::Left if lyrics.is_rtl => Align::Right,
        align => align,
    };
    let by_word = v.app.lights_words();
    let look = Look { align, lyrics, translations, latin, size, width: area.width() / (1. + GROW) };
    let stride = size * (theme::VERSE_LINE + GAP);
    // A card is small. The first line starts at its top and the last one ends at its bottom, without an empty half.
    let card = matches!(host, Host::Card { .. });
    let lead = match (score.synced, card) {
        (false, _) => size * 1.6,
        (true, true) => 0.,
        (true, false) => area.height() * FOCUS,
    };
    let source = lyrics.provider_display_name.as_ref().or(lyrics.provider.as_ref());
    let source = source.filter(|_| host != Host::Card { open: false });
    let foot = if source.is_some() { size * 0.4 + SOURCE } else { 0. };

    if !state.focused && ui.ctx.input.focused {
        state.guard = time + motion::LYRIC_FOCUS_GUARD;
    }
    state.focused = ui.ctx.input.focused;
    if ui.ctx.input.pressed {
        state.ignore_press = time < state.guard;
    }

    let now = score.at(ms);
    let frame = (ms, time, player.is_playing.get());
    let jumped = sought(state.last.replace(frame), frame, player.speed.get());
    let before = state.now;
    let changed = before != now;
    let was_free = state.free;
    let scrolls = host.scrolls();
    let turned = ui.pointer_in(area) && ui.ctx.input.scroll.y != 0.;
    if scrolls && score.synced && (turned || state.free && ui.ctx.input.down) {
        (state.free, state.free_until) = (true, time + motion::LYRIC_FREE);
    }
    if state.free && (time >= state.free_until || jumped) {
        state.free = false;
    }

    // What the lines between the edge of the view and the one that is sung measure decides where they stand.
    let measure = |ui: &mut Ui, sizes: &mut Heights, range: Range<usize>| {
        for i in range {
            let height = look.part(ui, &score.moments[i].part).1;
            sizes.measure(i, count, stride, height + size * GAP);
        }
    };
    let goal = |sizes: &Heights, now: Option<usize>| {
        let Some(i) = now else { return 0. };
        let top = sizes.top(i, stride);
        let height = sizes.top(i + 1, stride) - top - size * GAP;
        let middle = top + height * 0.5;
        if !card {
            return middle.max(0.);
        }
        let content = sizes.top(count, stride);
        if scrolls {
            (middle - area.height() * FOCUS).min(content + foot - area.height()).max(0.)
        } else {
            // The sung line is the first one, so that the next is seen below it before the card fades out.
            top.min(content - size * GAP - (area.height() - Host::CLOSED_END)).max(0.)
        }
    };
    if score.synced && count > 0 {
        let reach = (area.height() / stride) as usize + 2;
        for i in [before.filter(|_| changed), now].into_iter().flatten() {
            measure(ui, &mut state.sizes, i.saturating_sub(reach)..(i + reach).min(count));
        }
    }
    let old = if was_free && scrolls { scroll_position(ui, "our-lyrics").y } else { goal(&state.sizes, before) };
    let offset = if state.free { scroll_position(ui, "our-lyrics").y } else { goal(&state.sizes, now) };
    let h = area.height();
    if !state.free && !fresh && !still && (changed || was_free) {
        // The place changes at once and every line runs after it. Far ways are cut short.
        let far = h.max(0.) * 0.7;
        let delta = (offset - old).clamp(-far, far);
        state.up = delta >= 0.;
        let near = |rows: &[(usize, Row)], i: usize| {
            rows.iter().min_by_key(|(n, _)| n.abs_diff(i)).map_or(0., |(_, row)| row.lag.value)
        };
        let first = state.sizes.first(offset - lead - delta.max(0.) - stride, count, stride);
        let last = state.sizes.first(offset - lead + h - delta.min(0.) + stride, count, stride);
        let rows = (first..(last + 1).min(count)).map(|i| -> (usize, Row) {
            let known = state.rows.iter().find(|(n, _)| *n == i).map(|(_, row)| *row);
            let mut row = known.unwrap_or_else(|| {
                let [on, off] = ink(i, before, score.synced, was_free);
                let lag = Spring::new(near(&state.rows, i));
                Row { lag, ink: [Spring::new(on), Spring::new(off)], grow: Spring::new(0.) }
            });
            row.lag.value += delta;
            (i, row)
        });
        let rows = rows.collect();
        state.rows = rows;
    }
    state.now = now;

    let mut moving = state.arrive.step(1., motion::VERSE_ARRIVES, dt);
    for (i, row) in &mut state.rows {
        let behind = now.map_or(0, |n| if state.up { i.saturating_sub(n) } else { n.saturating_sub(*i) });
        let tuning =
            Tuning::new(motion::VERSE.response + motion::VERSE_LATER * behind.min(8) as f32, motion::VERSE.damping);
        moving |= row.lag.step_within(0., tuning, dt, 0.1);
    }
    // The furthest that a line stands from its place.
    let stray = state.rows.iter().map(|(_, r)| r.lag.value).fold((0f32, 0f32), |(a, b), v| (a.min(v), b.max(v)));

    let content = state.sizes.top(count, stride);
    let mut chosen = None;
    let mut play = false;
    let mut menu = None;
    let mut rows = std::mem::take(&mut state.rows);
    let (rtl, arrive) = (lyrics.is_rtl, state.arrive.value);
    // The letters of Arabic overlap where they join, which shows in a color that lets the ground through.
    let tone = |b: f32| if rtl { ground.lerp(color, b).alpha(arrive) } else { color.alpha(b * arrive) };
    let mut paint = |ui: &mut Ui, v: &mut View, origin: f32, state: &mut Follow| {
        let start = origin + lead;
        let view = ui.clip.intersect(area);
        let first = state.sizes.first(view.min.y - start - stray.1, count, stride);
        let end = view.max.y - start - stray.0;
        rows.retain(|(i, _)| *i >= first);
        let mut i = first;
        let mut y = state.sizes.top(first, stride);
        while i < count && y < end {
            let moment = &score.moments[i];
            let (pieces, height) = look.part(ui, &moment.part);
            let is_now = now == Some(i);
            let target = ink(i, now, score.synced, state.free);
            let at = match rows.iter().position(|(n, _)| *n == i) {
                Some(at) => at,
                None => {
                    let ink = target.map(Spring::new);
                    rows.push((i, Row { lag: Spring::new(0.), ink, grow: Spring::new(is_now as u8 as f32) }));
                    rows.len() - 1
                }
            };
            let row = &mut rows[at].1;
            let words = |line: usize| by_word && !lyrics.lines[line].syllables.is_empty();
            for (spring, to) in row.ink.iter_mut().zip(target) {
                if still {
                    *spring = Spring::new(to);
                }
                moving |= spring.step(to, motion::VERSE_LIGHT, dt);
            }
            let grown = if is_now { 1. } else { 0. };
            if still {
                row.grow = Spring::new(grown);
            }
            moving |= row.grow.step(grown, motion::VERSE, dt);
            let lag = row.lag.value + (1. - arrive) * size;
            let a = rect(area.min.x, start + y + lag, area.width(), height);
            let mut bright = row.ink.map(|s| s.value);
            let mut hovered = false;
            if let Part::Lines(lines) = &moment.part {
                let line = &lyrics.lines[lines.start];
                let key = id.with(i);
                let can = score.synced && v.app.player.allowed.seek;
                if can {
                    ui.focusable(key);
                }
                let r = ui.interact(key, a, if can { Sense::Click } else { Sense::Hover });
                hovered = r.hovered && can;
                if hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if can && r.clicked && !(state.ignore_press && ui.ctx.input.released) {
                    chosen = Some(line.start_ms);
                    play = !v.app.player.is_playing.get();
                }
                if r.secondary_clicked && !line.words.is_empty() {
                    menu = Some(i);
                }
                ui.focus_ring(key, a.expand(4.), 8.);
            }
            let over = motion::fade(ui.ctx, id.with(("over", i)), hovered, motion::LYRIC_HOVER_MS, Curve::EASE_OUT);
            for b in &mut bright {
                *b += (0.85 - *b).max(0.) * over;
            }
            let scale = 1. + GROW * row.grow.value;
            let about = vec2(side(align, area, 0.), a.center().y);
            for piece in &pieces {
                let line = &lyrics.lines[piece.line];
                let left = side(align, area, look.width);
                let at = vec2(left, a.min.y) + piece.at;
                if piece.kind == Kind::Below {
                    ui.painter().text_scaled(at, &piece.layout, tone(bright[0] * 0.75), scale, about);
                    v.mark(ui, "lyrics-translation-line", Rect::from_min_size(at, piece.layout.size));
                } else if is_now && words(piece.line) {
                    sung(ui, at, piece, line, ms, [tone(bright[1]), tone(bright[0])], (scale, about));
                } else {
                    ui.painter().text_scaled(at, &piece.layout, tone(bright[0]), scale, about);
                }
            }
            if moment.part == Part::Pause {
                let whole = (moment.until - moment.from).max(1) as f32;
                let part = is_now.then(|| (ms.saturating_sub(moment.from) as f32 / whole).min(1.));
                quiet(ui, v, a, size, (align, rtl), bright.map(tone), part);
            } else {
                v.mark(ui, "lyrics-line", a);
            }
            if is_now {
                v.mark(ui, "lyrics-active-line", a);
            }
            state.sizes.measure(i, count, stride, height + size * GAP);
            y += height + size * GAP;
            i += 1;
        }
        rows.retain(|(n, _)| *n < i);
        rows.sort_unstable_by_key(|(n, _)| *n);
        if !score.synced {
            let words = t("These lyrics aren't synced to the song yet.");
            let words = v.fit(ui, words, Text::Small, area.width());
            let at = vec2(side(align, area, words.size.x), origin + size * 0.3);
            ui.painter().text(at, &words, color.alpha(0.7));
            v.mark(ui, "lyrics-unsynced", rect(area.min.x, origin, area.width(), size));
        }
        if let Some(name) = source {
            let a = rect(area.min.x, start + state.sizes.top(count, stride) + size * 0.4, area.width(), SOURCE);
            if a.intersects(&view) {
                let words = v.fit(ui, &put("Lyrics provided by {0}", name), Text::Small, a.width());
                let x = side(align, a, words.size.x);
                ui.painter().text(vec2(x, a.min.y), &words, color.alpha(0.6));
                v.mark(ui, "lyrics-provider", a);
            }
        }
    };
    if scrolls {
        let follows = !state.free && score.synced;
        if fresh || follows && (scroll_position(ui, "our-lyrics").y - offset).abs() > 0.01 {
            restore_scroll_offset(ui, "our-lyrics", vec2(0., offset));
        }
        ui.spacing = 0.;
        let [top, bottom] = host.fades(area.height());
        ScrollArea::new().id("our-lyrics").bars(host == Host::Stage).fade(top, bottom).show(ui, |ui| {
            let origin = ui.next_pos().y;
            paint(ui, v, origin, &mut state);
            let below = match (score.synced, card) {
                (false, _) => size * 3.,
                (true, true) => foot,
                (true, false) => h * (1. - FOCUS),
            };
            ui.allocate(vec2(area.width(), lead + content + below));
        });
        // Only a hand on the scroll bar moves them elsewhere.
        if follows && ui.ctx.input.down && (scroll_position(ui, "our-lyrics").y - offset).abs() > 0.5 {
            (state.free, state.free_until) = (true, time + motion::LYRIC_FREE);
        }
    } else {
        let clip = ui.clip;
        // The line before leaves through a short fade below the title.
        let above = Host::CLOSED_TOP;
        ui.clip = clip.intersect(rect(area.min.x, area.min.y - above, area.width(), h + above));
        paint(ui, v, area.min.y - offset, &mut state);
        ui.painter().gradient(
            rect(area.min.x, area.min.y - above, area.width(), above),
            0.,
            ground,
            ground.alpha(0.),
            vec2(0., 1.),
        );
        // As long as there is more below. The last line stands clear.
        let more = ((content - size * GAP - offset - h + Host::CLOSED_END) / Host::CLOSED_FADE).clamp(0., 1.);
        let fade = rect(area.min.x, area.max.y - 8. - Host::CLOSED_FADE, area.width(), Host::CLOSED_FADE);
        ui.painter().gradient(fade, 0., ground.alpha(0.), ground.alpha(more), vec2(0., 1.));
        ui.painter().fill(rect(area.min.x, fade.max.y, area.width(), 8.), 0., ground.alpha(more));
        ui.clip = clip;
    }
    state.rows = rows;

    if let Some(i) = now.filter(|_| state.free) {
        let y = lead + state.sizes.top(i, stride) - scroll_position(ui, "our-lyrics").y;
        if y + size <= 0. || y >= h {
            let label = t("Sync");
            let w = v.text(ui, label, Text::BodyBold).size.x + 88.;
            let a = rect(area.center().x - w * 0.5, area.max.y - 72., w, 48.);
            if crate::panel::action_pill(ui, v, a, label, Icon::Sync, *theme::LIGHT) {
                state.free_until = 0.;
                ui.ctx.request_repaint();
            }
        }
        ui.ctx.request_repaint_after(Duration::from_secs_f64((state.free_until - time).max(0.)));
    }
    if let Some(ms) = chosen {
        v.act(Action::Seek(v.app.lyrics_place(&track.uri, ms)));
        if play {
            v.act(Action::TogglePlay);
        }
        state.free_until = 0.;
    }
    if let Some(i) = menu {
        let words = |lines: Range<usize>| {
            let lines = lyrics.lines[lines].iter().map(|l| &*l.words);
            lines.filter(|w| !super::score::is_pause(w)).collect::<Vec<_>>().join("\n")
        };
        let Part::Lines(lines) = score.moments[i].part.clone() else { return };
        let entry = |label, text| Entry::Item {
            label: t(label).into(),
            icon: Some(Icon::Copy),
            enabled: true,
            action: Action::CopyLyrics(text),
        };
        let mut entries = vec![entry("Copy line", words(lines)), entry("Copy verse", words(score.verse(i)))];
        entries.extend(crate::extensions::built_in::copy_lyrics(v, lyrics));
        let at = ui.ctx.input.pointer.unwrap_or_default();
        v.local.menu = Some(Open { at, entries, since: time });
    }

    if moving {
        ui.ctx.request_repaint();
    } else if score.synced && player.is_playing.get() && !player.is_buffering && ms < player.duration_ms {
        let next = score.moments.get(now.map_or(0, |i| i + 1)).map(|m| m.from.saturating_sub(ms).max(1));
        let within = now.map(|i| &score.moments[i].part).and_then(|part| match part {
            Part::Pause => Some(if still { 250 } else { 33 }),
            Part::Lines(_) if !by_word => None,
            Part::Lines(lines) => lyrics.lines[lines.clone()].iter().filter_map(|l| rests(l, ms)).min(),
        });
        match next.into_iter().chain(within).min() {
            Some(0) => ui.ctx.request_repaint(),
            Some(wait) => {
                let wait = wait as f64 / 1000. / f64::from(speed);
                ui.ctx.request_repaint_after(Duration::from_secs_f64(wait.min(60.)));
            }
            None => {}
        }
    }
    ui.ctx.set(id, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_word_rises_letter_by_letter_and_settles() {
        assert_eq!(rise(0., 1000., 0.), 0.);
        assert!(rise(300., 1000., 0.) > rise(300., 1000., 0.5), "the first letters go first");
        assert_eq!((rise(1000., 1000., 0.), rise(1000., 1000., 1.)), (1., 1.));
        assert_eq!(rise(1000. + SETTLE as f32, 1000., 0.3), 0.);
    }

    #[test]
    fn lines_get_fainter_with_the_distance() {
        let on = |at| ink(at, Some(5), true, false)[0];
        assert!(on(5) == 1. && on(6) > on(7) && on(4) > on(3) && on(6) > on(4));
        assert!(on(40) >= 0.28 && on(0) >= 0.2, "none disappears");
        assert_eq!(
            ink(7, Some(5), true, true),
            ink(1, Some(5), true, true),
            "all the same while they are looked through"
        );
    }
}
