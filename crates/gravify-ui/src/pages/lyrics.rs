//! Full lyrics and the two modes of the now playing card.
use crate::motion::{self, Curve};
use crate::singing::place;
use crate::theme::{self, Text, DARK};
use crate::view::View;
use crate::widgets::{self, Heights};
use crate::words::{put, t};
use gravify_model::{Lyrics, LyricsSyncType, Track, Uri, UriKind};
use gravify_state::{Action, Failure, Query};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use rust_glass::text::{TextAlign, TextLayout};
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_position, scroll_to};
use rust_glass::Surface;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Format {
    Page,
    Cinema,
    Card,
    Preview,
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    if v.app.settings.classic_lyrics {
        return page(ui, v, Format::Page);
    }
    let _cover = theme::enter(theme::Region::Media);
    // For the scroll bar, which is dark in a light theme.
    ui.surface = Surface::Content { dark: true };
    let area = ui.available();
    place::background(ui, v, area);
    place::stage(ui, v, area, 1., false);
}

pub(crate) fn page(ui: &mut Ui, v: &mut View, format: Format) {
    let area = ui.available();
    page_on(ui, v, format, area);
}

/// Its color goes further than its words, over `whole`.
pub(crate) fn page_on(ui: &mut Ui, v: &mut View, format: Format, whole: Rect) {
    // The ground is a color of the cover.
    let _cover = theme::enter(theme::Region::Media);
    let p = &v.app.player;
    let area = ui.available();
    v.mark(ui, "lyrics-page", area);
    let Some(now) = &p.playing else {
        return say(ui, v, "lyrics-nothing", t("Nothing is playing. Start a song to see its lyrics."));
    };
    let Some(track) = now.item.as_track() else { return message(ui, v, false) };
    if track.uri.kind() != UriKind::Track {
        return message(ui, v, false);
    }
    v.act(Action::Want(Query::NowPlaying(track.uri.clone())));
    let (bg, _, _) = theme::lyric_colors(v.app, track);
    let id = ui.make_id("lyrics-background");
    let channel = |ui: &mut Ui, i: u8, value: f32| {
        motion::transition(ui.ctx, id.with(i), value, motion::LYRIC_COLOR_MS, Curve::EASE_OUT)
    };
    let color = Color::rgb(channel(ui, 0, bg.r), channel(ui, 1, bg.g), channel(ui, 2, bg.b));
    ui.painter().fill(whole, 0.0, color);
    v.act(Action::Want(Query::Lyrics(track.uri.clone())));
    if let Some(next) = p.upcoming().first().filter(|n| n.item.uri().kind() == UriKind::Track) {
        v.act(Action::Want(Query::Lyrics(next.item.uri().clone())));
    }
    match v.app.store.lyrics.view(&track.uri) {
        gravify_state::View::Waiting => {
            widgets::loading(ui, v);
            v.mark(ui, "loadingIcon", area);
        }
        gravify_state::View::Failed(why) => message(ui, v, why != Failure::NotFound),
        gravify_state::View::Ready(lyrics) if lyrics.lines.is_empty() => message(ui, v, false),
        gravify_state::View::Ready(lyrics) if format == Format::Page => super::translation::draw(ui, v, track, lyrics),
        gravify_state::View::Ready(lyrics) => lines(ui, v, track, lyrics, format, None),
    }
}

fn message(ui: &mut Ui, v: &mut View, error: bool) {
    if error {
        say(ui, v, "lyrics-error", t("Couldn't load the lyrics for this song. Try again later."))
    } else {
        say(ui, v, "lyrics-unavailable", t("Looks like we don't have the lyrics for this song."))
    }
}

fn say(ui: &mut Ui, v: &mut View, name: &'static str, text: &str) {
    let a = ui.available();
    let (style, side) = if a.width() >= 1280.0 {
        (Text::HeadlineMedium, 170.0)
    } else if a.width() >= 1024.0 {
        (Text::TitleLarge, 120.0)
    } else {
        (Text::TitleMedium, 70.0)
    };
    let layout =
        ui.layout_text(text, &style.style(false).wrap((a.width() - 2.0 * side).max(1.0)).align(TextAlign::Center));
    ui.painter().text_centered(a, &layout, DARK.text, 1.0);
    v.mark(ui, name, a);
}

/// Reports of the position are off by less than this.
const SOUGHT_MS: f64 = 1000.0;

#[derive(Default)]
struct Follow {
    key: Option<(Uri, u32, u32, usize, bool)>,
    sizes: Heights,
    active: Option<usize>,
    /// Position and time of the last frame, and whether the song was playing.
    last: Option<(u64, f64, bool)>,
    /// How wide a line may be so that its rows are about equally long.
    widths: HashMap<usize, f32>,
    manual_until: f64,
    away: bool,
    focused: bool,
    guard: f64,
    ignore_press: bool,
    recenter: bool,
}

fn in_zone(h: f32, line: f32, y: f32) -> bool {
    let zone = h * (0.8 - 0.3 * ((h - 400.0) / 200.0).clamp(0.0, 1.0));
    let top = line + (h - zone) * 0.5;
    (top..=(top + zone).min(h)).contains(&y)
}

/// The song went on from somewhere else: it was moved, began again, or another device did either.
pub(crate) fn sought(last: Option<(u64, f64, bool)>, (ms, now, playing): (u64, f64, bool), speed: f32) -> bool {
    let Some((from, at, was_playing)) = last else { return false };
    let ran = if playing || was_playing { (now - at).max(0.0) * 1000.0 * f64::from(speed) } else { 0.0 };
    // Between a pause and what was expected lies any time at all, so only what cannot be playing counts.
    let gone = ms as f64 - from as f64;
    gone < -SOUGHT_MS || gone > ran + SOUGHT_MS
}

/// The layout of `text-wrap: balance`: as narrow as it can be without another row.
fn balanced(ui: &mut Ui, text: &str, style: &TextStyle, width: f32, known: Option<f32>) -> (Rc<TextLayout>, f32) {
    if let Some(w) = known {
        return (ui.layout_text(text, &style.wrap(w)), w);
    }
    let whole = ui.layout_text(text, &style.wrap(width));
    let rows = whole.rows().len();
    // Browsers leave long paragraphs alone.
    if !(2..=6).contains(&rows) {
        return (whole, width);
    }
    let (mut narrow, mut wide) = (whole.size.x / rows as f32 * 0.5, width);
    while wide - narrow > 1.0 {
        let middle = (narrow + wide) * 0.5;
        let tried = ui.layout_text(text, &style.wrap(middle));
        if tried.rows().len() > rows || tried.size.x > middle + 0.5 {
            narrow = middle;
        } else {
            wide = middle;
        }
    }
    let wide = wide.ceil().min(width);
    (ui.layout_text(text, &style.wrap(wide)), wide)
}

pub(crate) fn lines(
    ui: &mut Ui,
    v: &mut View,
    track: &Track,
    lyrics: &Lyrics,
    format: Format,
    translations: Option<&[Arc<str>]>,
) {
    let area = ui.available();
    let card = matches!(format, Format::Card | Format::Preview);
    let preview = format == Format::Preview;
    let synced = !preview && lyrics.sync_type != LyricsSyncType::Unsynced;
    let width = if card { area.width() } else { (area.width() - 128.0).clamp(1.0, 1024.0) };
    let mut style = theme::lyric_style(area.width(), card).wrap(width);
    if lyrics.is_rtl {
        style.align = TextAlign::Right;
    }
    let normal = style.line_height.unwrap_or(style.size);
    let stride = normal + style.size * 0.6;
    let top = if preview {
        0.0
    } else if !synced {
        122.0
    } else if card {
        area.height() / 2.0 - normal / 2.0
    } else {
        64.0 + if format == Format::Cinema { area.height() * 0.25 } else { 0.0 }
    };
    let (_, highlight, quiet) = theme::lyric_colors(v.app, track);
    if preview {
        let mut at = area.min;
        for line in lyrics.lines.iter().take(5) {
            if at.y >= area.max.y {
                break;
            }
            let (layout, wide) = balanced(ui, &line.words, &style, width, None);
            let left = if lyrics.is_rtl { width - wide } else { 0. };
            ui.painter().text(at + vec2(left, 0.), &layout, quiet);
            v.mark(ui, "lyrics-line", Rect::from_min_size(at, vec2(width, layout.size.y)));
            at.y += layout.size.y + style.size * 0.6;
        }
        return;
    }
    let player = &v.app.player;
    let time = ui.ctx.time;
    let ms = v.app.lyrics_ms(&track.uri, time);
    let count = lyrics.lines.len();
    let active = if synced { lyrics.lines.partition_point(|line| line.start_ms <= ms).checked_sub(1) } else { None };
    if synced && player.is_playing.get() && !player.is_buffering && ms < player.duration_ms {
        if let Some(next) = lyrics.lines.get(active.map_or(0, |i| i + 1)) {
            let wait = next.start_ms.saturating_sub(ms) as f64 / 1000.0 / f64::from(player.speed.get().max(0.01));
            ui.ctx.request_repaint_after(Duration::from_secs_f64(wait.min(60.0)));
        }
    }
    let id = ui.make_id(("follow", format));
    let mut state: Follow = ui.ctx.take(id);
    let key = (track.uri.clone(), area.width().to_bits(), area.height().to_bits(), count, translations.is_some());
    let fresh = state.key.as_ref() != Some(&key);
    if fresh {
        state = Follow { key: Some(key), focused: ui.ctx.input.focused, ..Default::default() };
        restore_scroll_offset(ui, "lyrics", Vec2::ZERO);
    }
    if !state.focused && ui.ctx.input.focused {
        state.guard = time + motion::LYRIC_FOCUS_GUARD;
    }
    state.focused = ui.ctx.input.focused;
    if ui.ctx.input.pressed {
        state.ignore_press = !card && time < state.guard;
    }
    let before = scroll_position(ui, "lyrics").y;
    let manual = !card
        && ui.pointer_in(area)
        && (ui.ctx.input.scroll.y != 0.0
            || (ui.ctx.input.down && ui.ctx.input.pointer.is_some_and(|p| p.x > area.max.x - 14.0)));
    if manual {
        state.manual_until = time + motion::LYRIC_SCROLL_PAUSE;
        state.away = true;
    }
    let changed = state.active != active;
    let frame = (ms, time, player.is_playing.get());
    let sought = sought(state.last.replace(frame), frame, player.speed.get());
    let jump = sought || state.active.zip(active).is_some_and(|(a, b)| a.abs_diff(b) > 4);
    let gap = |i: usize| {
        let instrumental = lyrics.lines.get(i + 1).is_some_and(|l| l.words.is_empty());
        style.size * if instrumental { 1.4 } else { 0.6 }
    };
    if let Some(i) = active {
        // A seek must land in one frame, including when the destination wraps.
        // Only the lines that could fit above the center can affect that frame.
        if fresh || jump {
            let above = (area.height() * 0.5 / stride).ceil() as usize;
            for j in i.saturating_sub(above)..=i {
                let (layout, wide) = balanced(ui, &lyrics.lines[j].words, &style, width, state.widths.get(&j).copied());
                state.widths.insert(j, wide);
                let mut height = layout.size.y.max(normal) + gap(j);
                if let Some(translated) = translations.and_then(|all| all.get(j)).filter(|s| !s.is_empty()) {
                    height += ui
                        .layout_text(translated, &TextStyle::new(style.size * 0.6).wrap(width).align(style.align))
                        .size
                        .y;
                }
                state.sizes.measure(j, count, stride, height);
            }
        }
        let y = top + state.sizes.top(i, stride);
        let height = (state.sizes.top(i + 1, stride) - state.sizes.top(i, stride) - gap(i)).max(normal);
        let zone = in_zone(area.height(), height, y - before);
        if (changed || fresh || sought || state.recenter)
            && (card || fresh || jump || (time >= state.manual_until && (!state.away || zone)))
        {
            let offset = vec2(0.0, y + (height - area.height()) * 0.5);
            if jump || fresh || !zone {
                restore_scroll_offset(ui, "lyrics", offset);
            } else {
                scroll_to(ui, "lyrics", offset);
            }
            state.away = false;
        }
    } else if synced && sought && before > 0.0 {
        // Nothing is sung yet, so the song begins at the top again.
        restore_scroll_offset(ui, "lyrics", Vec2::ZERO);
        state.away = false;
    }
    state.recenter = false;
    state.active = active;
    ui.spacing = 0.0;
    let mut sync = None;
    ScrollArea::new().id("lyrics").bars(!card).show(ui, |ui| {
        let origin = ui.next_pos();
        let x = area.center().x - width * 0.5;
        let start = origin.y + top;
        if !synced && !preview {
            let banner = t("These lyrics aren't synced to the song yet.");
            v.write(ui, vec2(x, origin.y + 82.0), banner, Text::Small, quiet);
            v.mark(ui, "lyrics-unsynced", rect(x, origin.y + 62.0, width, 60.0));
        }
        let first = state.sizes.first(ui.clip.min.y - start, count, stride);
        let mut y = start + state.sizes.top(first, stride);
        for i in first..count {
            if y >= ui.clip.max.y {
                break;
            }
            let line = &lyrics.lines[i];
            let (layout, wide) = balanced(ui, &line.words, &style, width, state.widths.get(&i).copied());
            state.widths.insert(i, wide);
            let h = layout.size.y.max(normal);
            let a = rect(x, y, width, h);
            let at = vec2(if lyrics.is_rtl { a.max.x - wide } else { x }, y);
            let mut ink = if active == Some(i) {
                highlight
            } else if active.is_some_and(|n| n > i) {
                quiet.alpha(0.5)
            } else {
                quiet
            };
            if synced && player.allowed.seek && !line.words.is_empty() {
                let key = id.with(i);
                ui.focusable(key);
                let r = ui.interact(key, a, Sense::Click);
                let fade = motion::fade(ui.ctx, key, r.hovered, motion::LYRIC_HOVER_MS, Curve::EASE_OUT);
                ink = ink.lerp(highlight, fade);
                if r.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                    // Every row has its own, right under the letters.
                    let thick = (style.size / 16.0).max(1.0);
                    for row in layout.rows() {
                        let under = at.y + row.min.y + layout.baseline() + style.size * 0.12;
                        let line = rect(at.x + row.min.x, under, row.width(), thick);
                        ui.painter().fill(line, 0.0, ink);
                        v.mark(ui, "lyrics-underline", line);
                    }
                }
                if r.clicked && (!state.ignore_press || !ui.ctx.input.released) {
                    v.act(Action::Seek(v.app.lyrics_place(&track.uri, line.start_ms)));
                    if !player.is_playing.get() {
                        v.act(Action::TogglePlay);
                    }
                    sync = Some(i);
                }
            }
            ui.painter().text(at, &layout, ink);
            v.mark(ui, "lyrics-line", a);
            if ui.ctx.input.secondary_clicked && ui.pointer_in(a) {
                crate::extensions::built_in::lyric_menu(ui, v, lyrics, i);
            }
            if active == Some(i) {
                v.mark(ui, "lyrics-active-line", a);
            }
            let mut height = h;
            if let Some(translated) = translations.and_then(|all| all.get(i)).filter(|s| !s.is_empty()) {
                let sub = ui.layout_text(translated, &TextStyle::new(style.size * 0.6).wrap(width).align(style.align));
                ui.painter().text(vec2(x, y + h), &sub, ink.alpha(0.7));
                v.mark(ui, "lyrics-translation-line", rect(x, y + h, width, sub.size.y));
                height += sub.size.y;
            }
            height += gap(i);
            if state.sizes.measure(i, count, stride, height) && active.is_some_and(|n| i <= n) && !state.away {
                state.recenter = true;
                ui.ctx.request_repaint();
            }
            y += height;
        }
        let bottom = top + state.sizes.top(count, stride);
        if synced {
            if let Some(provider) = lyrics.provider_display_name.as_ref().or(lyrics.provider.as_ref()) {
                let a = rect(x, origin.y + bottom + 20.0, width, 24.0);
                if a.intersects(&ui.clip) {
                    v.write(ui, a.min, &put("Lyrics provided by {0}", provider), Text::Small, quiet);
                    v.mark(ui, "lyrics-provider", a);
                }
            }
        }
        ui.allocate(vec2(area.width(), bottom + area.height() * 0.5 + 64.0));
    });
    let offset = scroll_position(ui, "lyrics").y;
    if let Some(i) = active.filter(|_| !card && state.away) {
        let y = top + state.sizes.top(i, stride) - offset;
        if y + normal <= 0.0 || y >= area.height() {
            let w = v.text(ui, t("Sync"), Text::BodyBold).size.x + 88.0;
            let a = rect(area.center().x - w * 0.5, area.max.y - 64.0, w, 48.0);
            if crate::panel::action_pill(ui, v, a, t("Sync"), crate::Icon::Sync, *theme::LIGHT) {
                sync = Some(i);
            }
        }
    }
    if let Some(i) = sync {
        state.manual_until = 0.0;
        state.away = false;
        state.active = Some(i);
        let start = state.sizes.top(i, stride);
        let end = state.sizes.top(i + 1, stride) - gap(i);
        scroll_to(ui, "lyrics", vec2(0.0, top + (start + end - area.height()) * 0.5));
    }
    ui.ctx.set(id, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_during_a_long_pause_is_seen() {
        let paused = Some((100_000, 5.0, false));
        assert!(sought(paused, (110_000, 17.0, false), 1.0));
        assert!(!sought(paused, (100_000, 17.0, false), 1.0));
        // It began to play again at some time in between.
        assert!(!sought(paused, (110_000, 17.0, true), 1.0));
        assert!(sought(Some((100_000, 5.0, true)), (90_000, 5.1, true), 1.0));
    }

    #[test]
    fn short_viewports_use_a_wider_follow_zone() {
        assert!(in_zone(400.0, 40.0, 100.0));
        assert!(!in_zone(600.0, 40.0, 100.0));
        assert!(in_zone(600.0, 40.0, 300.0));
    }
}
