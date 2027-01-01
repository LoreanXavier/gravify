//! Built-in "Key & tempo" extension interface: bar/cinema readout and unified pop-up.
//! Behavior: `docs/spec/key-and-tempo.md`.

use crate::icons::Icon;
use crate::motion::{
    fade, part_of, Curve, KEY_TEMPO_KEY_MS, KEY_TEMPO_POPUP_MS, LISTENS_AFTER, LISTENS_SECONDS, TAP_TEMPO_RESET,
};
use crate::theme::{self, key_tempo as kt, radius, Text, ACCENT, DARK, DISABLED, ELEVATED, GREEN, TINTED};
use crate::widgets;
use crate::words::{note, percent, percents, put, t};
use crate::View;
use gravify_model::key_tempo::{
    shortest_shift, BarReadout, KeyTempoSetting, KeyTempoStore, PitchKey, MAX_CENTS, MAX_SEMITONES, MAX_TEMPO,
    MIN_TEMPO,
};
use gravify_model::{RgbColor, TrackAudioInfo, Uri};
use gravify_state::builtin::BuiltIn;
use gravify_state::key_tempo::Intent;
use gravify_state::{Action, PlayingKind, Query};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::borrow::Cow;
use std::sync::Arc;

const POPUP_WIDTH: f32 = 316.0;
const MAX_TAPS: usize = 8;
/// The room of the piano in the pop-up.
const PIANO: f32 = 92.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    Song,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Bar,
    Cinema,
}

#[derive(Default)]
pub struct State {
    open: Option<(Origin, Rect)>,
    /// When it opened.
    opened: f64,
    /// The readout that opened it, which gets the focus back.
    opener: Option<Id>,
    /// Tracks which song the scope choice was last aligned with.
    scope_uri: Option<Uri>,
    scope: Scope,
    /// Inline BPM/percent editor state.
    editing_bpm: bool,
    bpm_focus: bool,
    bpm_draft: String,
    /// Horizontal drag state on the BPM field: `(start_x, start_tempo, moved_enough)`.
    drag: Option<(f32, f32, bool)>,
    /// Recent tap-tempo timestamps in seconds.
    taps: Vec<f64>,
    /// Last computed tapped BPM (displayed even when the track's recorded BPM is unknown).
    tapped_bpm: Option<f64>,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close(&mut self) {
        self.open = None;
        self.editing_bpm = false;
        self.drag = None;
    }

    fn toggle(&mut self, origin: Origin, anchor: Rect, opener: Id, now: f64) {
        if self.open.is_some_and(|(o, _)| o == origin) {
            self.close();
        } else {
            self.show(origin, anchor, Some(opener), now);
        }
    }

    fn show(&mut self, origin: Origin, anchor: Rect, opener: Option<Id>, now: f64) {
        self.open = Some((origin, anchor));
        (self.opened, self.opener) = (now, opener);
        self.editing_bpm = false;
        self.drag = None;
        self.taps.clear();
        self.tapped_bpm = None;
    }

    /// From the menu of the playing song. The bar says in the next frame where it hangs.
    pub(crate) fn show_in_bar(&mut self, now: f64) {
        if !self.open.is_some_and(|(o, _)| o == Origin::Bar) {
            self.show(Origin::Bar, Rect::default(), None, now);
        }
    }
}

/// A key the way it is written out, such as "A minor".
pub(crate) fn key_name(key: PitchKey) -> String {
    put(if key.minor { "{0} minor" } else { "{0} major" }, &note(key.note_name()))
}

/// What all buttons of the pop-up have in common: the hand, the keyboard, a name and a ring around the one with the focus.
fn button(ui: &mut Ui, mark: &str, area: Rect, enabled: bool, name: &str, corner: f32) -> Response {
    let id = ui.make_id(mark);
    let enabled = enabled && ui.enabled;
    if enabled {
        ui.focusable(id);
    }
    let mut r = ui.interact(id, area, if enabled { Sense::Click } else { Sense::Hover });
    r.hovered &= enabled;
    r.clicked &= enabled;
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if let Some(node) = ui.access(id, Role::Button, area) {
        node.label(name);
        node.disabled = !enabled;
    }
    ui.focus_ring(id, area.shrink(3.5), corner);
    r
}

/// What the host of the Jam has set for the song that plays, when that is not as the song was recorded.
pub(crate) fn of_the_host(v: &View) -> Option<String> {
    v.app.host_key_tempo()?;
    let uri = active_track(v)?;
    let setting = v.app.effective_key_tempo(&uri);
    let readout = readout_of(setting, track_audio(v, &uri).map(|a| a.as_ref()));
    (!setting.is_neutral()).then(|| {
        let key = match (setting.key_moved(), readout.key_moved) {
            (false, _) => None,
            (true, _) if setting.semitones == 0 => Some(setting.format_cents()),
            (true, _) => Some(put("{0} st", &setting.format_semitones())),
        };
        let beats = |text: &str| {
            if text.contains(|c: char| c.is_ascii_digit()) && !text.contains('%') {
                put("{0} BPM", text)
            } else {
                text.into()
            }
        };
        let tempo = setting.tempo_moved().then(|| beats(&readout.tempo_text));
        [key, tempo].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    })
}

/// Returns the currently playing music track URI if Key & tempo is enabled, here or by the host of the Jam, and applies
/// to it.
fn active_track(v: &View) -> Option<Uri> {
    if !v.app.has(BuiltIn::KeyTempo) && v.app.host_key_tempo().is_none() {
        return None;
    }
    let playing = v.app.player.playing.as_ref()?;
    if playing.kind == PlayingKind::Ad {
        return None;
    }
    let uri = playing.item.uri();
    KeyTempoStore::applies_to(uri).then(|| uri.clone())
}

fn track_audio<'a>(v: &'a View<'_>, uri: &Uri) -> Option<&'a Arc<TrackAudioInfo>> {
    v.app.store.audio.get(uri)
}

/// Since when this PC listens to the song, if that takes so long that somebody may wonder. The button does not flicker
/// for a moment when it goes quickly.
fn listens(ctx: &mut Context, v: &View, song: &Uri) -> Option<f64> {
    let since = v.app.store.audio.listens_since(song)?;
    let left = since + LISTENS_AFTER - ctx.time;
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        return None;
    }
    Some(since)
}

/// Width of the compact icon button used when the player bar is too narrow for the full readout pill.
const COMPACT_BUTTON: f32 = 28.0;

/// Width (including trailing gap) that [`bar_pill`] needs in the player bar and whether it uses the
/// compact icon form. Returns `(0.0, false)` when Key & tempo is off, hidden, or cannot fit cleanly.
pub(crate) fn bar_width(ui: &mut Ui, v: &View, avail_full: f32, avail_compact: f32) -> (f32, bool) {
    let Some(uri) = active_track(v) else { return (0.0, false) };
    let setting = v.app.effective_key_tempo(&uri);
    let audio = track_audio(v, &uri).map(|a| a.as_ref());
    let readout = readout_of(setting, audio);
    let full = pill_width(ui, v, &readout) + 8.0;
    if avail_full >= full {
        (full, false)
    } else if avail_compact >= COMPACT_BUTTON {
        (COMPACT_BUTTON, true)
    } else {
        (0.0, false)
    }
}

/// The bar has no room for the readout. A pop-up of the bar, which the menu of the song opens then, hangs on `anchor`.
pub(crate) fn no_room(v: &mut View, anchor: Rect) {
    if v.local.key_tempo.open.is_some_and(|(o, _)| o == Origin::Bar) {
        let Some(uri) = active_track(v) else { return v.local.key_tempo.close() };
        v.act(Action::Want(Query::TrackAudio(Arc::from([uri]))));
        v.local.key_tempo.open = Some((Origin::Bar, anchor));
    }
}

/// Draws the quiet `"Am · 124"` pill (or compact icon button in a narrow bar) in the player bar.
/// Returns the horizontal width consumed (including spacing), or `0.0` when disabled/hidden.
pub(crate) fn bar_pill(
    ui: &mut Ui,
    v: &mut View,
    right_edge: f32,
    center_y: f32,
    max_width: f32,
    compact: bool,
) -> f32 {
    let Some(uri) = active_track(v) else {
        if v.local.key_tempo.open.is_some_and(|(o, _)| o == Origin::Bar) {
            v.local.key_tempo.close();
        }
        return 0.0;
    };
    v.act(Action::Want(Query::TrackAudio(Arc::from([uri.clone()]))));
    let setting = v.app.effective_key_tempo(&uri);
    let audio = track_audio(v, &uri).cloned();
    let readout = readout_of(setting, audio.as_deref());
    let listens = listens(ui.ctx, v, &uri);
    if compact {
        if COMPACT_BUTTON > max_width + 0.5 {
            return 0.0;
        }
        let area = rect(right_edge - COMPACT_BUTTON, center_y - 14.0, COMPACT_BUTTON, 28.0);
        draw_pill(ui, v, listens, Origin::Bar, "key-tempo-button", area, &readout, setting, audio.as_deref(), true);
        return COMPACT_BUTTON;
    }
    let gap = 8.0;
    let width = pill_width(ui, v, &readout);
    if width + gap > max_width + 0.5 {
        return 0.0;
    }
    let area = rect(right_edge - width - gap, center_y - 12.0, width, 24.0);
    draw_pill(ui, v, listens, Origin::Bar, "key-tempo-button", area, &readout, setting, audio.as_deref(), false);
    width + gap
}

/// Draws the quiet `"Am · 124"` pill in the big player (Cinema / Fullscreen) header.
pub(crate) fn cinema_pill(ui: &mut Ui, v: &mut View, right_edge: f32, center_y: f32, max_width: f32) -> f32 {
    let Some(uri) = active_track(v) else {
        if v.local.key_tempo.open.is_some_and(|(o, _)| o == Origin::Cinema) {
            v.local.key_tempo.close();
        }
        return 0.0;
    };
    v.act(Action::Want(Query::TrackAudio(Arc::from([uri.clone()]))));
    let setting = v.app.effective_key_tempo(&uri);
    let audio = track_audio(v, &uri).cloned();
    let readout = readout_of(setting, audio.as_deref());
    let width = pill_width(ui, v, &readout);
    if width + 8.0 > max_width {
        return 0.0;
    }
    let area = rect(right_edge - width, center_y - 13.0, width, 26.0);
    let listens = listens(ui.ctx, v, &uri);
    draw_pill(
        ui,
        v,
        listens,
        Origin::Cinema,
        "cinema-key-tempo-button",
        area,
        &readout,
        setting,
        audio.as_deref(),
        false,
    );
    width + 8.0
}

fn readout_of(setting: KeyTempoSetting, audio: Option<&TrackAudioInfo>) -> BarReadout {
    let readout = BarReadout::format(setting, audio);
    BarReadout { tempo_text: percents(&readout.tempo_text), ..readout }
}

fn pill_width(ui: &mut Ui, v: &View, readout: &BarReadout) -> f32 {
    let key_style = if readout.key_moved { Text::MarginalBold } else { Text::Marginal };
    let tempo_style = if readout.tempo_moved { Text::MarginalBold } else { Text::Marginal };
    let key_w = v.text(ui, &estimate(&note(&readout.key_text), readout.estimated), key_style).size.x;
    let sep_w = v.text(ui, " · ", Text::Marginal).size.x;
    let tempo_w = v.figures(ui, &readout.tempo_text, tempo_style).size.x;
    (key_w + sep_w + tempo_w + 18.0).max(58.0)
}

#[allow(clippy::too_many_arguments)]
fn draw_pill(
    ui: &mut Ui,
    v: &mut View,
    listens: Option<f64>,
    origin: Origin,
    mark: &'static str,
    area: Rect,
    readout: &BarReadout,
    setting: KeyTempoSetting,
    audio: Option<&TrackAudioInfo>,
    compact: bool,
) {
    let id = ui.make_id(mark);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let open = v.local.key_tempo.open.is_some_and(|(o, _)| o == origin);
    if open {
        // Keep anchor synced if the bar resizes or label width changes.
        v.local.key_tempo.open = Some((origin, area));
    }
    let moved = readout.any_moved();
    let accent = *GREEN;
    let corner = Corner::Circular(area.height() * 0.5);
    let bg = if moved {
        if r.hovered || open {
            accent.alpha(0.22)
        } else {
            accent.alpha(0.14)
        }
    } else if r.held {
        TINTED.press
    } else if r.hovered || open {
        TINTED.highlight
    } else if compact {
        Color::TRANSPARENT
    } else {
        TINTED.base.alpha(0.06)
    };
    if bg.a > 0.0 {
        ui.painter().fill(area, corner, bg);
    }
    if moved {
        ui.painter().stroke(area, corner, 1.0, accent.alpha(0.45));
    } else if open {
        ui.painter().stroke(area, corner, 1.0, DARK.icon_subdued);
    }

    let rest_ink = if r.hovered || open { DARK.text } else { DARK.subdued };
    if compact {
        let icon_color = if moved { accent } else { rest_ink };
        let mut p = ui.painter();
        p.icon(area.center(), 15.0, crate::Icon::Music, icon_color);
        if moved {
            p.fill(rect(area.center().x - 2.0, area.max.y - 4.0, 4.0, 4.0), 2.0, accent);
        }
    } else if let Some(since) = listens.filter(|_| audio.is_none() && !moved) {
        // Three dots, one after the other.
        for (i, x) in [-8.0, 0.0, 8.0].into_iter().enumerate() {
            let turn = ((ui.ctx.time - since) / LISTENS_SECONDS - i as f64 / 6.0) * std::f64::consts::TAU;
            let bright = if ui.ctx.theme.reduce_motion { 0.7 } else { 0.6 - 0.35 * turn.cos() as f32 };
            let dot = Rect::from_center_size(area.center() + vec2(x, 0.0), Vec2::splat(4.0));
            ui.painter().fill(dot, 2.0, rest_ink.alpha(bright));
        }
        if !ui.ctx.theme.reduce_motion {
            ui.ctx.request_repaint();
        }
        v.mark(ui, "key-tempo-listens", area);
    } else {
        let key_style = if readout.key_moved { Text::MarginalBold } else { Text::Marginal };
        let tempo_style = if readout.tempo_moved { Text::MarginalBold } else { Text::Marginal };
        let key_layout = v.text(ui, &estimate(&note(&readout.key_text), readout.estimated), key_style);
        let sep_layout = v.text(ui, " · ", Text::Marginal);
        let tempo_layout = v.figures(ui, &readout.tempo_text, tempo_style);
        let total_w = key_layout.size.x + sep_layout.size.x + tempo_layout.size.x;
        let mut x = area.center().x - total_w * 0.5;
        let key_color = if readout.key_moved { accent } else { rest_ink };
        let tempo_color = if readout.tempo_moved { accent } else { rest_ink };

        let mut p = ui.painter();
        p.text(vec2(x, area.center().y - key_layout.size.y * 0.5), &key_layout, key_color);
        x += key_layout.size.x;
        p.text(vec2(x, area.center().y - sep_layout.size.y * 0.5), &sep_layout, DARK.icon_subdued);
        x += sep_layout.size.x;
        p.text(vec2(x, area.center().y - tempo_layout.size.y * 0.5), &tempo_layout, tempo_color);
    }

    ui.focus_ring(id, area, area.height() * 0.5);
    v.mark(ui, mark, area);
    v.mark_label(mark, &readout.combined(), Text::Marginal, if moved { accent } else { rest_ink });
    if let Some(node) = ui.access(id, Role::Button, area) {
        node.label(match listens {
            Some(_) => t("Listening to the song for its key and tempo").into(),
            None => put("Key & tempo: {0}", &readout.combined()),
        });
        node.expanded = Some(open);
    }

    let tip = if !v.app.player.plays_here() {
        t("Key & tempo (this computer only)").to_string()
    } else if let Some((k, estimated)) = shown_key(audio) {
        let moved_k = k.transposed(setting.semitones);
        let text = if estimated { "Estimated key: {0}" } else { "Key & tempo · {0}" };
        put(text, &format!("{} ({})", key_name(moved_k), moved_k.camelot()))
    } else if listens.is_some() {
        t("Listening to the song for its key and tempo").to_string()
    } else {
        t("Key & tempo").to_string()
    };
    if !open {
        v.tip(ui, &r, &tip);
    }
    if r.clicked {
        v.local.key_tempo.toggle(origin, area, id, ui.ctx.time);
        // A click leaves the focus nowhere. From here Tab goes into the pop-up.
        ui.ctx.set_focus(Some(id));
        ui.ctx.request_repaint();
    }
}

/// The key of a song, and whether it is only an estimate.
fn shown_key(audio: Option<&TrackAudioInfo>) -> Option<(PitchKey, bool)> {
    let (key, estimated) = audio?.shown_key()?;
    Some((PitchKey::from_musical(key)?, estimated))
}

/// `key` with the sign of an estimate in front, when it is one.
pub(crate) fn estimate(key: &str, estimated: bool) -> Cow<'_, str> {
    if estimated {
        format!("~{key}").into()
    } else {
        key.into()
    }
}

/// Draws the floating Key & tempo pop-up when open.
pub(crate) fn popup(ctx: &mut Context, v: &mut View) {
    let Some((origin, anchor)) = v.local.key_tempo.open else {
        return;
    };
    let Some(uri) = active_track(v) else {
        v.local.key_tempo.close();
        return;
    };
    if origin == Origin::Cinema && !v.local.cinema.active() {
        v.local.key_tempo.close();
        return;
    }

    let host = v.app.host_key_tempo().cloned();
    let local_playback = v.app.player.plays_here() && host.is_none();
    let audio = track_audio(v, &uri).cloned();
    let (base_key, estimated) = shown_key(audio.as_deref()).unzip();
    let estimated = estimated == Some(true);
    let base_bpm = audio.as_ref().and_then(|a| a.bpm).filter(|b| b.is_finite() && *b > 0.0);

    // Align default scope with the current track's stored state when switching songs.
    if v.local.key_tempo.scope_uri.as_ref() != Some(&uri) {
        v.local.key_tempo.scope_uri = Some(uri.clone());
        v.local.key_tempo.scope = if v.app.key_tempo.uses_all(uri.as_str()) { Scope::All } else { Scope::Song };
        v.local.key_tempo.editing_bpm = false;
        v.local.key_tempo.drag = None;
        v.local.key_tempo.taps.clear();
        v.local.key_tempo.tapped_bpm = None;
    }

    let scope = v.local.key_tempo.scope;
    let current = match scope {
        _ if host.is_some() => v.app.effective_key_tempo(&uri),
        Scope::Song => v.app.key_tempo.of(uri.as_str()),
        Scope::All => v.app.key_tempo.all.clamped(),
    };

    let remote_banner_h = if local_playback { 0.0 } else { 48.0 };
    let screen = ctx.screen.shrink(12.0);
    // In a low window the piano makes room. The buttons below it do the same.
    let piano = screen.height() >= 396.0 + remote_banner_h;
    let total_h = 396.0 + remote_banner_h - if piano { 0.0 } else { PIANO };
    let y = match origin {
        // Above the whole bar, not over its play button. The bar is 72 px high.
        Origin::Bar => anchor.center().y - 44.0 - total_h,
        Origin::Cinema => anchor.max.y + 10.0,
    };
    let panel =
        Rect::from_min_size(vec2(anchor.max.x - POPUP_WIDTH, y), vec2(POPUP_WIDTH, total_h)).clamp_inside(screen);

    // Dismiss on Escape (unless typing BPM, which cancels typing first) or click outside.
    let first = ctx.focus_mark();
    if !v.local.key_tempo.editing_bpm && ctx.input.take_key(Key::Escape) {
        v.local.key_tempo.close();
        widgets::popup::give_back(ctx, v.local.key_tempo.opener, true);
        ctx.request_repaint();
        return;
    }
    if v.local.key_tempo.drag.is_none() && ctx.pressed_outside(panel) && ctx.pressed_outside(anchor) {
        v.local.key_tempo.close();
        ctx.request_repaint();
        return;
    }

    let id = Id::new("key-tempo-popup");
    let shown = part_of(ctx, v.local.key_tempo.opened, KEY_TEMPO_POPUP_MS, Curve::ENTER);
    let slide = if ctx.theme.reduce_motion { 0.0 } else { (1.0 - shown) * 6.0 };
    let drawn_panel = panel.translate(vec2(0.0, if origin == Origin::Bar { slide } else { -slide }));

    let mut ui = widgets::popup::rounded_popover(ctx, id, drawn_panel, ELEVATED.base, *radius::PANEL);
    ui.opacity *= shown.clamp(0.0, 1.0);
    ui.painter().stroke(drawn_panel, Corner::Circular(*radius::PANEL), 1.0, DARK.line);
    v.mark(&ui, "key-tempo-popup", drawn_panel);

    let x = drawn_panel.min.x + 16.0;
    let w = drawn_panel.width() - 32.0;
    let mut y = drawn_panel.min.y + 14.0;

    let mut next_setting = current;
    let mut reset_clicked = false;
    let mut switch_scope: Option<Scope> = None;

    // --- 1. Header: key title (standard + Camelot), recorded subtitle, Reset ---
    let moved_key = base_key.map(|k| k.transposed(current.semitones));
    let title = moved_key.map_or_else(|| t("Key & tempo").to_string(), |k| estimate(&key_name(k), estimated).into());
    let title_layout = v.text(&mut ui, &title, Text::BodyBold);
    ui.painter().text(vec2(x, y), &title_layout, DARK.text);

    if let Some(k) = moved_key {
        let code = k.camelot();
        let chip_text = v.text(&mut ui, &code, Text::TinyBold);
        let chip_w = chip_text.size.x + 12.0;
        let chip_rect = rect(x + title_layout.size.x + 8.0, y + 2.0, chip_w, 18.0);
        let chip_bg = if current.semitones == 0 {
            audio
                .as_ref()
                .and_then(|a| a.shown_key())
                .and_then(|(m, _)| RgbColor::from_hex(&m.color))
                .map_or(TINTED.base, |c| {
                    Color::rgb(f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0).alpha(0.28)
                })
        } else {
            GREEN.alpha(0.14)
        };
        ui.painter().fill(chip_rect, Corner::Circular(4.0), chip_bg);
        ui.painter().text_centered(chip_rect, &chip_text, if current.semitones != 0 { *GREEN } else { DARK.text }, 1.0);
        v.mark(&ui, "key-tempo-camelot", chip_rect);
    }

    let can_reset = local_playback && !current.is_neutral();
    let reset_text = v.text(&mut ui, t("Reset"), Text::MarginalBold);
    let reset_w = reset_text.size.x + 18.0;
    let reset_rect = rect(x + w - reset_w, y, reset_w, 24.0);
    let reset_r = small_pill(&mut ui, v, "key-tempo-reset", reset_rect, t("Reset"), false, can_reset);
    if reset_r.clicked && can_reset {
        reset_clicked = true;
    }

    let subtitle = match base_key {
        Some(k) if current.semitones != 0 => {
            put("Recorded in {0}", &format!("{} ({})", estimate(&key_name(k), estimated), k.camelot()))
        }
        Some(_) if estimated => t("An estimate, may be wrong").to_string(),
        Some(_) => t("As recorded").to_string(),
        None if listens(ui.ctx, v, &uri).is_some() => t("Listening to the song").to_string(),
        None => t("Key not known for this song").to_string(),
    };
    let sub_layout = v.fit(&mut ui, &subtitle, Text::Marginal, w - reset_w - 8.0);
    ui.painter().text(vec2(x, y + 22.0), &sub_layout, DARK.subdued);
    y += 46.0;

    // --- 2. Remote device notice ---
    if !local_playback {
        let banner = rect(x, y, w, 40.0);
        ui.painter().fill(banner, Corner::Circular(*radius::CARD), TINTED.base);
        let icon = if host.is_some() { Icon::Jam } else { Icon::Devices };
        ui.painter().icon(vec2(banner.min.x + 16.0, banner.center().y), 14.0, icon, DARK.subdued);
        let words = match &host {
            Some(_) => put("Set by {0} for this Jam", &crate::jam::host_name(v)),
            None => t("Works on this computer only. Switch playback here to adjust.").into(),
        };
        let msg = v.wrapped(&mut ui, &words, Text::Marginal, w - 40.0, 2);
        ui.painter().text(vec2(banner.min.x + 32.0, banner.center().y - msg.size.y * 0.5), &msg, DARK.subdued);
        v.mark(&ui, "key-tempo-remote-notice", banner);
        y += 48.0;
    }

    // --- 3. Interactive controls (disabled when another device plays) ---
    ui.enabled &= local_playback;

    // One-octave piano keyboard
    if piano {
        let area = rect(x, y, w, PIANO - 10.0);
        let base = base_key.map(|k| k.root);
        let active = (base.unwrap_or(0) + current.semitones).rem_euclid(12);
        if let Some(picked) = draw_piano(&mut ui, v, area, base, active, base_key.is_some_and(|k| k.minor)) {
            next_setting.semitones = shortest_shift(base.unwrap_or(0), picked);
        }
        y += PIANO;
    }

    // Semitone stepper + Fine tune cents row
    let semi_rect = rect(x, y, 134.0, 30.0);
    if let Some(delta) = stepper(
        &mut ui,
        v,
        "key-tempo-semi",
        semi_rect,
        &put("{0} st", &current.format_semitones()),
        current.semitones != 0,
        current.semitones > -MAX_SEMITONES,
        current.semitones < MAX_SEMITONES,
        ["Semitone down", "Semitone up"],
    ) {
        next_setting.semitones = (current.semitones + delta).clamp(-MAX_SEMITONES, MAX_SEMITONES);
    }

    let fine_rect = rect(x + w - 134.0, y, 134.0, 30.0);
    let fine_step: i8 = if ui.ctx.input.modifiers.shift { 1 } else { 5 };
    if let Some(delta) = stepper(
        &mut ui,
        v,
        "key-tempo-cents",
        fine_rect,
        &current.format_cents(),
        current.cents != 0,
        current.cents > -MAX_CENTS,
        current.cents < MAX_CENTS,
        ["Fine tune down by 5 cents, with Shift by 1", "Fine tune up by 5 cents, with Shift by 1"],
    ) {
        next_setting.cents = (current.cents + delta * fine_step).clamp(-MAX_CENTS, MAX_CENTS);
    }
    // Clicking the center of the cents readout resets fine tuning to 0¢.
    if current.cents != 0 {
        let mid = fine_rect.shrink2(vec2(30.0, 0.0));
        let r = button(&mut ui, "key-tempo-cents-zero", mid, true, t("Fine tune back to 0"), *radius::CARD);
        v.tip(&mut ui, &r, t("Fine tune back to 0"));
        if r.clicked {
            next_setting.cents = 0;
        }
    }
    y += 42.0;

    // Divider
    ui.painter().fill(rect(x, y, w, 1.0), 0.0, DARK.line);
    y += 12.0;

    // --- 4. Tempo header ---
    let tempo_title = v.text(&mut ui, t("Tempo"), Text::SmallBold);
    ui.painter().text(vec2(x, y), &tempo_title, DARK.text);
    let pct_str = if current.tempo_moved() {
        format!("{} ({})", percents(&current.format_speed_percent()), percents(&current.format_percent()))
    } else {
        percent(100)
    };
    let pct_layout =
        v.figures(&mut ui, &pct_str, if current.tempo_moved() { Text::MarginalBold } else { Text::Marginal });
    ui.painter().text(
        vec2(x + w - pct_layout.size.x, y + 2.0),
        &pct_layout,
        if current.tempo_moved() { *GREEN } else { DARK.subdued },
    );
    y += 26.0;

    // --- 5. Tempo row: [-] [draggable & typeable BPM field] [+] [Tap] ---
    let tap_w = if v.local.key_tempo.tapped_bpm.is_some() && base_bpm.is_none() { 82.0 } else { 58.0 };
    let field_area = rect(x, y, w - tap_w - 8.0, 32.0);
    let tap_rect = rect(x + w - tap_w, y, tap_w, 32.0);

    next_setting.tempo = draw_bpm_control(&mut ui, v, field_area, current.tempo, base_bpm);

    let tap_label = match (base_bpm, v.local.key_tempo.tapped_bpm) {
        (None, Some(bpm)) => put("Tap {0}", &format!("{:.0}", bpm.round())),
        _ => t("Tap").to_string(),
    };
    let tap_enabled = ui.enabled;
    let tap_r = small_pill(&mut ui, v, "key-tempo-tap", tap_rect, &tap_label, false, tap_enabled);
    if tap_r.clicked && ui.enabled {
        let now = ui.ctx.time;
        let taps = &mut v.local.key_tempo.taps;
        if taps.last().is_some_and(|&prev| now - prev > TAP_TEMPO_RESET) {
            taps.clear();
        }
        taps.push(now);
        if taps.len() > MAX_TAPS {
            taps.remove(0);
        }
        if taps.len() >= 2 {
            let span = taps[taps.len() - 1] - taps[0];
            if span > 0.05 {
                let avg = span / (taps.len() - 1) as f64;
                let bpm = (60.0 / avg).clamp(30.0, 300.0);
                v.local.key_tempo.tapped_bpm = Some(bpm);
                if let Some(base) = base_bpm {
                    next_setting.tempo = KeyTempoSetting::tempo_for_bpm(base, bpm);
                }
            }
        }
    }
    y += 40.0;

    // --- 6. Tempo rail (50%..=200% with 100% tick) ---
    let rail_rect = rect(x, y, w, 28.0);
    next_setting.tempo = draw_tempo_rail(&mut ui, v, rail_rect, next_setting.tempo, base_bpm);
    y += 36.0;

    // --- 7. Vinyl toggle ---
    let vinyl_row = rect(x, y, w, 28.0);
    let vinyl_label = v.text(&mut ui, t("Vinyl (pitch follows tempo)"), Text::Marginal);
    let vinyl_color = if ui.enabled { DARK.subdued } else { DARK.subdued.alpha(DISABLED) };
    ui.painter().text(
        vec2(vinyl_row.min.x, vinyl_row.center().y - vinyl_label.size.y * 0.5),
        &vinyl_label,
        vinyl_color,
    );
    v.mark(&ui, "key-tempo-vinyl", rect(vinyl_row.max.x - 28.0, vinyl_row.center().y - 8.0, 28.0, 16.0));
    let at = vec2(vinyl_row.max.x, vinyl_row.center().y);
    let switch = widgets::toggle(&mut ui, v, "key-tempo-vinyl-toggle", at, current.vinyl);
    let switch_id = ui.make_id("key-tempo-vinyl-toggle");
    if let Some(node) = ui.ctx.access_edit(switch_id) {
        node.label(t("Vinyl (pitch follows tempo)"));
    }
    if switch && ui.enabled {
        next_setting.vinyl = !current.vinyl;
    }
    y += 34.0;

    // Divider
    ui.painter().fill(rect(x, y, w, 1.0), 0.0, DARK.line);
    y += 10.0;

    // --- 8. Scope segmented control: "This song" | "All songs" ---
    let seg_rect = rect(x, y, w, 30.0);
    ui.painter().fill(seg_rect, Corner::Circular(*radius::CARD), DARK.base);
    let half = (w - 4.0) * 0.5;
    for (idx, (sc, mark, label)) in
        [(Scope::Song, "key-tempo-scope-song", t("This song")), (Scope::All, "key-tempo-scope-all", t("All songs"))]
            .into_iter()
            .enumerate()
    {
        let btn = rect(seg_rect.min.x + 2.0 + idx as f32 * half, seg_rect.min.y + 2.0, half, seg_rect.height() - 4.0);
        let active = scope == sc;
        let r = button(&mut ui, mark, btn, true, label, *radius::BASE);
        if let Some(node) = ui.ctx.access_edit(r.id) {
            node.selected = Some(active);
        }
        if active {
            ui.painter().fill(btn, Corner::Circular(*radius::BASE), ELEVATED.highlight);
        } else if r.hovered {
            ui.painter().fill(btn, Corner::Circular(*radius::BASE), TINTED.base);
        }
        let style = if active { Text::MarginalBold } else { Text::Marginal };
        let txt = v.text(&mut ui, label, style);
        let color = if !ui.enabled {
            DARK.subdued.alpha(DISABLED)
        } else if active {
            DARK.text
        } else {
            DARK.subdued
        };
        ui.painter().text_centered(btn, &txt, color, 1.0);
        v.mark(&ui, mark, btn);
        if r.clicked && !active {
            switch_scope = Some(sc);
        }
    }
    // Tab goes from the readout into the pop-up.
    if let Some(opener) = v.local.key_tempo.opener {
        ctx.focus_after(first, opener);
    }

    // Apply actions cleanly after drawing.
    if reset_clicked {
        match scope {
            Scope::Song => v.act(Action::KeyTempo(Intent::ResetSong(uri))),
            Scope::All => {
                let setting = KeyTempoSetting::NEUTRAL;
                v.act(Action::KeyTempo(Intent::SetAll { setting, current: Some(uri) }));
            }
        }
        v.local.key_tempo.taps.clear();
        v.local.key_tempo.tapped_bpm = None;
        ctx.request_repaint();
    } else if let Some(new_scope) = switch_scope {
        v.local.key_tempo.scope = new_scope;
        // What is heard now goes to all songs. A song that was put back to normal follows the others instead.
        let all = v.app.key_tempo.all;
        if new_scope == Scope::All {
            let setting = if current.is_neutral() { all } else { current };
            v.act(Action::KeyTempo(Intent::SetAll { setting, current: Some(uri) }));
        }
        ctx.request_repaint();
    } else if next_setting.clamped() != current.clamped() {
        let clamped = next_setting.clamped();
        match scope {
            Scope::Song => v.act(Action::KeyTempo(Intent::SetSong { uri, setting: clamped })),
            Scope::All => v.act(Action::KeyTempo(Intent::SetAll { setting: clamped, current: Some(uri) })),
        }
        ctx.request_repaint();
    }
}

fn small_pill(
    ui: &mut Ui,
    v: &mut View,
    mark: &'static str,
    area: Rect,
    label: &str,
    active: bool,
    enabled: bool,
) -> Response {
    let r = button(ui, mark, area, enabled, label, *radius::CARD);
    let bg = if !enabled {
        TINTED.base.alpha(0.05)
    } else if active {
        GREEN.alpha(0.14)
    } else if r.held {
        TINTED.press
    } else if r.hovered {
        TINTED.highlight
    } else {
        TINTED.base
    };
    let corner = Corner::Circular(*radius::CARD);
    ui.painter().fill(area, corner, bg);
    let txt = v.text(ui, label, Text::MarginalBold);
    let color = if !enabled {
        DARK.subdued.alpha(DISABLED)
    } else if active {
        *GREEN
    } else {
        DARK.text
    };
    ui.painter().text_centered(area, &txt, color, 1.0);
    v.mark(ui, mark, area);
    r
}

#[allow(clippy::too_many_arguments)]
fn stepper(
    ui: &mut Ui,
    v: &mut View,
    mark: &'static str,
    area: Rect,
    shown: &str,
    moved: bool,
    can_dec: bool,
    can_inc: bool,
    tips: [&'static str; 2],
) -> Option<i8> {
    let side = area.height();
    ui.painter().fill(area, Corner::Circular(*radius::CARD), DARK.base);
    let mut picked = None;
    for (idx, (x_off, icon, delta, can)) in
        [(0.0, Icon::Minus, -1i8, can_dec), (area.width() - side, Icon::Plus, 1i8, can_inc)].into_iter().enumerate()
    {
        let btn = rect(area.min.x + x_off, area.min.y, side, side);
        let enabled = ui.enabled && can;
        let btn_mark = if idx == 0 { format!("{mark}-dec") } else { format!("{mark}-inc") };
        let r = button(ui, &btn_mark, btn, can, t(tips[idx]), *radius::CARD);
        if r.hovered {
            ui.painter().fill(btn, Corner::Circular(*radius::CARD), TINTED.base);
        }
        let ink = if !enabled {
            DARK.subdued.alpha(DISABLED)
        } else if r.hovered {
            DARK.text
        } else {
            DARK.subdued
        };
        ui.painter().icon(btn.center(), 12.0, icon, ink);
        v.mark(ui, btn_mark, btn);
        if enabled {
            v.tip(ui, &r, t(tips[idx]));
        }
        if r.clicked && enabled {
            picked = Some(delta);
        }
    }
    let val = v.figures(ui, shown, if moved { Text::SmallBold } else { Text::Small });
    let val_color = if !ui.enabled {
        DARK.subdued.alpha(DISABLED)
    } else if moved {
        *GREEN
    } else {
        DARK.subdued
    };
    ui.painter().text_centered(area.shrink2(vec2(side, 0.0)), &val, val_color, 1.0);
    v.mark(ui, mark, area);
    picked
}

/// One-octave piano keyboard (C..=B). Returns the clicked pitch class (`0..=11`).
fn draw_piano(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    base_root: Option<i8>,
    active_root: i8,
    minor: bool,
) -> Option<i8> {
    const WHITES: [(i8, &str); 7] = [(0, "C"), (2, "D"), (4, "E"), (5, "F"), (7, "G"), (9, "A"), (11, "B")];
    const BLACKS: [(i8, f32); 5] = [(1, 0.96), (3, 2.04), (6, 3.94), (8, 5.0), (10, 6.06)];

    let ui_enabled = ui.enabled;
    let w = area.width() / 7.0;
    let mut picked = None;
    let mut keys = Vec::with_capacity(12);

    // Hit-test black keys first (on top) or compute all hits cleanly so black keys intercept clicks.
    let black_rects: Vec<(i8, Rect)> = BLACKS
        .iter()
        .map(|&(root, at)| (root, rect(area.min.x + at * w - w * 0.31, area.min.y, w * 0.62, area.height() * 0.58)))
        .collect();

    let pointer_on_black = ui.ctx.input.pointer.is_some_and(|pt| black_rects.iter().any(|(_, r)| r.contains(pt)));

    // Tab goes from C up to B, whatever is drawn first.
    for root in 0..12i8 {
        let id = ui.make_id(("piano-key", root));
        ui.focusable(id);
    }
    for (n, &(root, label)) in WHITES.iter().enumerate() {
        let b = rect(area.min.x + n as f32 * w + 1.0, area.min.y, w - 2.0, area.height());
        let id = ui.make_id(("piano-key", root));
        let r = ui.interact(id, b, if ui.enabled && !pointer_on_black { Sense::Click } else { Sense::Hover });
        let hovered = ui.enabled && r.hovered && !pointer_on_black;
        if hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if ui.enabled && r.clicked && !pointer_on_black {
            picked = Some(root);
        }
        let on = fade(ui.ctx, id.with("on"), root == active_root, KEY_TEMPO_KEY_MS, Curve::PRODUCTIVE);
        keys.push((id, root, b, false, hovered, on, Some(label)));
        v.mark(ui, format!("key-tempo-piano-{root}"), b);
        if let Some(node) = ui.access(id, Role::Button, b) {
            node.label(key_name(PitchKey::new(root, minor)));
            node.selected = Some(root == active_root);
            node.disabled = !ui_enabled;
        }
    }

    for &(root, b) in &black_rects {
        let id = ui.make_id(("piano-key", root));
        let r = ui.interact(id, b, if ui.enabled { Sense::Click } else { Sense::Hover });
        let hovered = ui.enabled && r.hovered;
        if hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if ui.enabled && r.clicked {
            picked = Some(root);
        }
        let on = fade(ui.ctx, id.with("on"), root == active_root, KEY_TEMPO_KEY_MS, Curve::PRODUCTIVE);
        keys.push((id, root, b, true, hovered, on, None));
        v.mark(ui, format!("key-tempo-piano-{root}"), b);
        if let Some(node) = ui.access(id, Role::Button, b) {
            node.label(key_name(PitchKey::new(root, minor)));
            node.selected = Some(root == active_root);
            node.disabled = !ui_enabled;
        }
    }

    let dim = if ui.enabled { 1.0 } else { DISABLED };
    for (id, root, b, dark, hovered, on, label) in keys {
        let rest = if dark { kt::BLACK_KEY } else { kt::WHITE_KEY };
        let lit = if dark { kt::BLACK_KEY_HOVER } else { kt::WHITE_KEY_HOVER };
        let fill = if hovered { lit } else { rest }.lerp(ACCENT.base, on);
        let mut p = ui.painter();
        p.opacity *= dim;
        if dark {
            let rim = Rect { min: b.min - vec2(1.5, 0.0), max: b.max + vec2(1.5, 1.5) };
            p.fill(rim, Corner::Circular(4.5), kt::BLACK_KEY_OUTLINE);
        }
        let corner = Corner::Circular(if dark { 3.5 } else { 5.0 });
        p.fill(b, corner, fill);
        if !dark {
            // Without a line the white keys are lost on a light ground.
            p.stroke(b, corner, 1.0, DARK.line);
        }
        let mark = (if dark { kt::WHITE_KEY } else { kt::ORIGIN_DOT_LIGHT }).lerp(ACCENT.text, on);
        if ui.ctx.theme.focus_ring && ui.ctx.shows_focus(id) {
            // The ring comes last, inside its key, in the ink of the key: the ring of the others is lost on white.
            ui.painter().stroke(b.shrink(1.5), corner, 2.5, mark);
        }

        if let Some(txt) = label {
            let layout = v.text(ui, &note(txt), Text::TinyBold);
            let mut p = ui.painter();
            p.opacity *= dim;
            p.text(vec2(b.center().x - layout.size.x * 0.5, b.max.y - layout.size.y - 4.0), &layout, mark);
        }
        if base_root == Some(root) {
            let dot_y = if dark { b.max.y - 8.0 } else { b.max.y - 20.0 };
            let dot = Rect::from_center_size(vec2(b.center().x, dot_y), Vec2::splat(5.0));
            let mut p = ui.painter();
            p.opacity *= dim;
            p.fill(dot, Corner::Circular(2.5), mark);
        }
    }
    picked
}

/// Draggable and typeable BPM (or %) field flanked by `-` and `+` stepper buttons.
fn draw_bpm_control(ui: &mut Ui, v: &mut View, area: Rect, tempo: f32, base_bpm: Option<f64>) -> f32 {
    let mut out_tempo = tempo;
    let side = area.height();
    ui.painter().fill(area, Corner::Circular(*radius::CARD), DARK.base);

    let step_tempo = |t: f32, dir: f64| -> f32 {
        match base_bpm {
            Some(base) => {
                let cur_bpm = (base * f64::from(t)).round();
                KeyTempoSetting::tempo_for_bpm(base, (cur_bpm + dir).max(1.0))
            }
            None => ((t * 100.0).round() + dir as f32).clamp(MIN_TEMPO * 100.0, MAX_TEMPO * 100.0) / 100.0,
        }
    };

    // Left `-` and right `+` buttons
    for (idx, (x_off, icon, dir, can)) in [
        (0.0, Icon::Minus, -1.0, tempo > MIN_TEMPO + 1e-4),
        (area.width() - side, Icon::Plus, 1.0, tempo < MAX_TEMPO - 1e-4),
    ]
    .into_iter()
    .enumerate()
    {
        let btn = rect(area.min.x + x_off, area.min.y, side, side);
        let enabled = ui.enabled && can;
        let (mark, name) =
            if idx == 0 { ("key-tempo-bpm-dec", t("Slower")) } else { ("key-tempo-bpm-inc", t("Faster")) };
        let r = button(ui, mark, btn, can, name, *radius::CARD);
        v.tip(ui, &r, name);
        if r.hovered {
            ui.painter().fill(btn, Corner::Circular(*radius::CARD), TINTED.base);
        }
        let ink = if !enabled {
            DARK.subdued.alpha(DISABLED)
        } else if r.hovered {
            DARK.text
        } else {
            DARK.subdued
        };
        ui.painter().icon(btn.center(), 12.0, icon, ink);
        v.mark(ui, mark, btn);
        if r.clicked && enabled {
            out_tempo = step_tempo(tempo, dir);
            v.local.key_tempo.editing_bpm = false;
        }
    }

    let center_rect = area.shrink2(vec2(side + 2.0, 2.0));
    v.mark(ui, "key-tempo-bpm-field", center_rect);

    let scrub = ui.make_id("key-tempo-bpm-scrub");
    if v.local.key_tempo.editing_bpm && ui.enabled {
        let enter = ui.ctx.input.take_key(Key::Enter);
        let esc = ui.ctx.input.take_key(Key::Escape);
        let mut draft = std::mem::take(&mut v.local.key_tempo.bpm_draft);
        let hint = if base_bpm.is_some() { t("BPM") } else { "%" };
        let r = widgets::field(ui, v, "key-tempo-bpm-input", center_rect, &mut draft, hint, widgets::Field::Text);
        if std::mem::take(&mut v.local.key_tempo.bpm_focus) {
            ui.ctx.set_focus(Some(r.id));
        }
        let lost = !r.focused && ui.ctx.input.pressed && ui.ctx.pressed_outside(center_rect);
        if esc {
            ui.ctx.focus_with_keys(scrub);
            v.local.key_tempo.editing_bpm = false;
            ui.ctx.request_repaint();
        } else if enter || lost {
            if let Ok(parsed) = draft.trim().trim_matches('%').trim().parse::<f64>() {
                if parsed.is_finite() && parsed > 0.0 {
                    out_tempo = match base_bpm {
                        Some(base) => KeyTempoSetting::tempo_for_bpm(base, parsed),
                        None => (parsed as f32 / 100.0).clamp(MIN_TEMPO, MAX_TEMPO),
                    };
                }
            }
            ui.ctx.focus_with_keys(scrub);
            v.local.key_tempo.editing_bpm = false;
            ui.ctx.request_repaint();
        } else {
            v.local.key_tempo.bpm_draft = draft;
        }
        return out_tempo;
    }

    let id = scrub;
    if ui.enabled {
        ui.focusable(id);
    }
    let r = ui.interact(id, center_rect, if ui.enabled { Sense::Drag } else { Sense::Hover });
    let ui_enabled = ui.enabled;
    if let Some(node) = ui.access(id, Role::Button, center_rect) {
        node.label(t("Type the tempo"));
        node.disabled = !ui_enabled;
    }
    ui.focus_ring(id, center_rect.shrink(2.5), *radius::BASE);
    if r.hovered && ui.enabled {
        ui.ctx.cursor = Cursor::ResizeHorizontal;
        ui.painter().fill(center_rect, Corner::Circular(*radius::BASE), TINTED.base);
    }

    // Handle drag scrubbing vs click-to-type.
    if ui.enabled {
        if r.held {
            if let Some(pt) = ui.ctx.input.pointer {
                let (start_x, start_t, moved) = *v.local.key_tempo.drag.get_or_insert((pt.x, tempo, false));
                let dx = pt.x - start_x;
                if moved || dx.abs() >= 3.0 {
                    v.local.key_tempo.drag = Some((start_x, start_t, true));
                    let units = (dx / 3.0).round() as f64;
                    out_tempo = match base_bpm {
                        Some(base) => {
                            let start_bpm = (base * f64::from(start_t)).round();
                            KeyTempoSetting::tempo_for_bpm(base, (start_bpm + units).max(1.0))
                        }
                        None => {
                            let start_pct = (f64::from(start_t) * 100.0).round();
                            ((start_pct + units) as f32 / 100.0).clamp(MIN_TEMPO, MAX_TEMPO)
                        }
                    };
                }
            }
        } else if let Some((_, _, moved)) = v.local.key_tempo.drag.take() {
            if !moved && r.hovered {
                v.local.key_tempo.editing_bpm = true;
                v.local.key_tempo.bpm_focus = true;
                v.local.key_tempo.bpm_draft = match base_bpm {
                    Some(base) => format!("{}", (base * f64::from(tempo)).round() as u32),
                    None => format!("{}", (tempo * 100.0).round() as u32),
                };
                ui.ctx.request_repaint();
            }
        } else if r.clicked || r.focused && ui.ctx.input.take_key(Key::Enter) {
            v.local.key_tempo.editing_bpm = true;
            v.local.key_tempo.bpm_focus = true;
            v.local.key_tempo.bpm_draft = match base_bpm {
                Some(base) => format!("{}", (base * f64::from(tempo)).round() as u32),
                None => format!("{}", (tempo * 100.0).round() as u32),
            };
            ui.ctx.request_repaint();
        }
    }

    let moved = (out_tempo - 1.0).abs() >= 1e-4;
    let display = match base_bpm {
        Some(base) => put("{0} BPM", &((base * f64::from(out_tempo)).round() as u32).to_string()),
        None => percent((out_tempo * 100.0).round() as u32),
    };
    let text = v.figures(ui, &display, if moved { Text::SmallBold } else { Text::Small });
    let color = if !ui.enabled {
        DARK.subdued.alpha(DISABLED)
    } else if moved {
        *GREEN
    } else {
        DARK.text
    };
    ui.painter().text_centered(center_rect, &text, color, 1.0);
    if ui.enabled && v.local.key_tempo.drag.is_none() {
        v.tip(ui, &r, t("Drag horizontally or click to type"));
    }
    out_tempo
}

/// Interactive horizontal rail for tempo 50%..=200% with tick marks for min / 100% / max.
fn draw_tempo_rail(ui: &mut Ui, v: &mut View, area: Rect, tempo: f32, base_bpm: Option<f64>) -> f32 {
    let mut out = tempo;
    let track = rect(area.min.x, area.min.y + 5.0, area.width(), 4.0);
    let hit_area = rect(area.min.x, area.min.y, area.width(), 16.0);
    let id = ui.make_id("key-tempo-rail");
    ui.focusable(id);
    let r = ui.interact(id, hit_area, if ui.enabled { Sense::Drag } else { Sense::Hover });
    if (r.hovered || r.held) && ui.enabled {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let to_frac = |t: f32| ((t - MIN_TEMPO) / (MAX_TEMPO - MIN_TEMPO)).clamp(0.0, 1.0);
    let from_frac = |f: f32| (MIN_TEMPO + f.clamp(0.0, 1.0) * (MAX_TEMPO - MIN_TEMPO)).clamp(MIN_TEMPO, MAX_TEMPO);

    if ui.enabled && (r.held || r.clicked) {
        if let Some(pt) = ui.ctx.input.pointer {
            let frac = ((pt.x - track.min.x) / track.width().max(1.0)).clamp(0.0, 1.0);
            let raw = from_frac(frac);
            // Snap gently to 100% when close to the neutral tick.
            out = if (raw - 1.0).abs() < 0.02 {
                1.0
            } else if let Some(base) = base_bpm {
                KeyTempoSetting::tempo_for_bpm(base, (base * f64::from(raw)).round())
            } else {
                (raw * 100.0).round() / 100.0
            };
        }
    }

    if ui.enabled && r.focused {
        // One BPM, or one percent as long as nobody knows it.
        let step = base_bpm.map_or(0.01, |base| 1.0 / base);
        let keys = &mut ui.ctx.input;
        let by = |n: f64| {
            let to = f64::from(tempo) + n * step;
            let to = base_bpm.map_or(to, |base| f64::from(KeyTempoSetting::tempo_for_bpm(base, (to * base).round())));
            (to as f32).clamp(MIN_TEMPO, MAX_TEMPO)
        };
        out = if keys.take_key(Key::Left) || keys.take_key(Key::Down) {
            by(-1.0)
        } else if keys.take_key(Key::Right) || keys.take_key(Key::Up) {
            by(1.0)
        } else if keys.take_key(Key::Home) {
            MIN_TEMPO
        } else if keys.take_key(Key::End) {
            MAX_TEMPO
        } else {
            out
        };
    }
    if let Some(to) = ui.ctx.take_access_number(id).filter(|_| ui.enabled) {
        out = (to as f32 / 100.0).clamp(MIN_TEMPO, MAX_TEMPO);
    }
    let ui_enabled = ui.enabled;
    if let Some(node) = ui.access(id, Role::Slider, hit_area) {
        node.label(t("Tempo"));
        node.disabled = !ui_enabled;
        node.numeric = Some(rust_glass::accessibility::Numeric {
            value: f64::from(out * 100.0),
            min: f64::from(MIN_TEMPO * 100.0),
            max: f64::from(MAX_TEMPO * 100.0),
            step: Some(1.0),
        });
    }
    ui.focus_ring(id, hit_area.shrink2(vec2(-2.0, 2.0)), 6.0);

    let dim = if ui.enabled { 1.0 } else { DISABLED };
    let neutral_x = track.min.x + track.width() * to_frac(1.0);
    let thumb_x = track.min.x + track.width() * to_frac(out);

    let mut p = ui.painter();
    p.opacity *= dim;
    p.fill(track, Corner::Circular(2.0), *theme::shell::TRACK);
    // Highlight segment between neutral (100%) and current tempo.
    let seg_min = neutral_x.min(thumb_x);
    let seg_max = neutral_x.max(thumb_x);
    if seg_max - seg_min > 0.5 {
        p.fill(rect(seg_min, track.min.y, seg_max - seg_min, track.height()), Corner::Circular(2.0), *GREEN);
    }
    // Neutral tick mark at 100%
    p.fill(rect(neutral_x - 1.0, track.min.y - 2.0, 2.0, 8.0), Corner::Circular(1.0), DARK.icon_subdued);
    // Thumb knob
    let knob_r = if r.hovered || r.held { 6.0 } else { 5.0 };
    let knob = Rect::from_center_size(vec2(thumb_x, track.center().y), Vec2::splat(knob_r * 2.0));
    p.fill(knob, Corner::Circular(knob_r), if (out - 1.0).abs() >= 1e-4 { *GREEN } else { DARK.text });

    // Tick labels beneath the rail: low, recorded, high
    let labels_y = area.min.y + 15.0;
    let (lo_s, mid_s, hi_s) = match base_bpm {
        Some(base) => {
            let (lo, hi) = KeyTempoSetting::bpm_range(base);
            let mid = base.round();
            (format!("{lo:.0}"), format!("{mid:.0}"), format!("{hi:.0}"))
        }
        None => (percent(50), percent(100), percent(200)),
    };
    let lo_l = v.figures(ui, &lo_s, Text::Tiny);
    let mid_l = v.figures(ui, &mid_s, Text::Tiny);
    let hi_l = v.figures(ui, &hi_s, Text::Tiny);
    let mut p = ui.painter();
    p.opacity *= dim;
    p.text(vec2(track.min.x, labels_y), &lo_l, DARK.icon_subdued);
    p.text(vec2(neutral_x - mid_l.size.x * 0.5, labels_y), &mid_l, DARK.subdued);
    p.text(vec2(track.max.x - hi_l.size.x, labels_y), &hi_l, DARK.icon_subdued);

    v.mark(ui, "key-tempo-rail", hit_area);
    out
}
