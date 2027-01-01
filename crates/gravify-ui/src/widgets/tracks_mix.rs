//! Mixing tracklist columns (BPM, Key, Waveform) and the 40 px transition row.
//! Behavior & CSS: `docs/spec/playlist-mixing.md` (§5–§6).

use super::{Song, TrackList};
use crate::icons::Icon;
use crate::theme::{radius, Text, DARK, DISABLED, ELEVATED, GREEN, LIGHT, TINTED};
use crate::view::View;
use crate::words::{clock, note, put, t};
use gravify_model::key_tempo::PitchKey;
use gravify_model::{NotMixableReason, ThreeBandWaveform, TransitionKind, TransitionPreset, TransitionRecipe};
use gravify_state::music::Setting;
use gravify_state::player::StartAt;
use gravify_state::{Action, Command, Dialog, Message, Query, RightPanel};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::sync::Arc;

/// Height of the transition row rendered between two adjacent songs (`29700`, `dwp-tuna.css`).
pub(crate) const TRANSITION_HEIGHT: f32 = 40.0;

// Three-band waveform layer colors from `xpui-snapshot.css` (`80791`).
const WF_LOWS: Color = Color::hex(0x1737b1);
const WF_MIDS: Color = Color::hex(0xc98335);
const WF_HIGHS: Color = Color::hex(0xf0e6d2);
const WF_LOWS_MIDS: Color = Color::hex(0x844b1f);
const WF_LOWS_HIGHS: Color = Color::hex(0xedffff);
const WF_MIDS_HIGHS: Color = Color::hex(0xffedd0);
const WF_ALL: Color = Color::hex(0xf3e6d0);

const WF_AMPLITUDE_RATIO: f32 = 0.8;
const WF_HOVER_DELAY_S: f64 = 1.0;

/// Parses a `#RRGGBB` hex string from `AUDIO_ATTRIBUTES_V2`, falling back to a readable pastel pill color.
pub(crate) fn parse_hex_color(hex: &str) -> Color {
    let trimmed = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if trimmed.len() == 6 {
        if let Ok(rgb) = u32::from_str_radix(trimmed, 16) {
            return Color::hex(rgb);
        }
    }
    Color::hex(0x80d8ff)
}

/// Draws the BPM cell (`58463`, `8378`, `35400`).
pub(crate) fn draw_bpm_cell(ui: &mut Ui, v: &mut View, song: &Song, x: f32, width: f32, words: f32, quiet: Color) {
    let Some(bpm) = v.app.store.audio.get(song.uri).and_then(|a| a.display_bpm(song.mix.map(|m| m.speed()))) else {
        return;
    };
    let text = bpm.to_string();
    let layout = v.figures(ui, &text, Text::Small);
    let at = vec2(x, words - layout.size.y / 2.0);
    let clip = ui.clip;
    ui.clip = clip.intersect(rect(x, words - 14., width, 28.));
    ui.painter().text(at, &layout, quiet);
    ui.clip = clip;
    v.mark(ui, "tracklist-row-bpm", Rect::from_min_size(at, layout.size));
}

/// Draws the Key column header with its hover/focus notation settings button (`69582`, `74806`).
pub(crate) fn draw_key_header(ui: &mut Ui, v: &mut View, area: Rect, cell: Rect, awake: bool) {
    let layout = v.fit(ui, t("Key"), Text::Small, (cell.width() - 28.).max(0.));
    ui.painter().text(vec2(cell.min.x, area.center().y - layout.size.y / 2.0), &layout, DARK.subdued);

    let button_id = ui.make_id("key-notation-button");
    let button_rect = rect(cell.max.x - 28., area.center().y - 12., 24., 24.);
    ui.focusable(button_id);
    let open = v.local.music.key_menu.is_some();
    if awake || open || ui.pointer_in(cell) || ui.ctx.has_focus(button_id) {
        let r = ui.interact(button_id, button_rect, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let color = if open || r.hovered { DARK.text } else { DARK.subdued };
        ui.painter().icon(button_rect.center(), 14., Icon::ArrowDown, color);
        ui.focus_ring(button_id, button_rect, *radius::BASE);
        v.mark(ui, "key-notation-button", button_rect);
        if r.clicked {
            v.local.music.key_menu = if open { None } else { Some((button_rect.center(), Some(button_id))) };
            v.local.music.column_menu = None;
            v.local.menu = None;
        }
    }
}

/// Popup menu for toggling Camelot and Standard key notations (`74806`, `21850`).
/// Keeps the menu open on toggle (`autoClose: false`) and always retains at least one checked option.
pub(crate) fn key_notation_menu(ctx: &mut Context, v: &mut View, at: Vec2, opener: Option<Id>) {
    let id = Id::new("key notation menu");
    let screen = ctx.screen;
    let layer = ctx.layer(id, Order::Popup);
    let mut ui = Ui::new(ctx, layer, id, screen);
    let size = vec2(214., 113.);
    let anchor = at + vec2(0., if at.y + size.y + 8. <= screen.max.y { 8. } else { -8. });
    let area = super::menu::placement::root(anchor, size, screen);
    let outside = ui.interact(id.with("outside"), screen, Sense::Click);
    ui.arrow(&outside);
    super::menu::surface(&mut ui, v, area, Some(area));
    v.write(&mut ui, area.min + vec2(20., 16.), t("Key"), Text::MarginalBold, DARK.subdued);

    let notation = v.app.music.key_notation;
    for (n, (label, camelot, checked)) in
        [(t("Camelot key"), true, notation.camelot), (t("Standard key notation"), false, notation.standard)]
            .into_iter()
            .enumerate()
    {
        let row = rect(area.min.x + 8., area.min.y + 41. + 32. * n as f32, size.x - 16., 32.);
        let r = ui.interact(id.with(n), row, Sense::Click);
        crate::hover::row(&mut ui, id, row, r.hovered, *radius::CARD, ELEVATED.highlight);
        let ink = if checked { *GREEN } else { DARK.text };
        let toggled =
            super::checkbox(&mut ui, v, ("key-notation", n), vec2(row.max.x - 20., row.center().y), Some(checked))
                || r.clicked;
        v.write(&mut ui, row.min + vec2(12., 6.), label, Text::Small, ink);
        v.mark(&ui, format!("key-notation:{label}"), row);
        if toggled {
            v.act(Action::Music(Setting::KeyNotation { camelot }));
        }
    }

    let escape = ui.ctx.input.take_key(Key::Escape);
    if outside.clicked || escape || v.local.menu.is_some() {
        v.local.music.key_menu = None;
        super::popup::give_back(ui.ctx, opener, escape);
        ui.ctx.request_repaint();
    }
}

/// Draws the Key cell (`69582`, `69138`, `xpui-snapshot.css`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_key_cell(
    ui: &mut Ui,
    v: &mut View,
    song: &Song,
    x: f32,
    width: f32,
    middle: f32,
    quiet: Color,
    dim: f32,
    r: &Response,
) {
    let Some((key, estimated)) = v.app.store.audio.get(song.uri).and_then(|a| a.shown_key()) else {
        return;
    };
    let notation = v.app.music.key_notation;
    let standard = note(&key.format_standard()).into_owned();
    let pill_text = if notation.camelot && !key.camelot.is_empty() {
        key.camelot.as_ref()
    } else if notation.standard && !standard.is_empty() {
        standard.as_str()
    } else {
        return;
    };

    let clip = ui.clip;
    ui.clip = clip.intersect(rect(x, middle - 14., width, 28.));

    let badge_text = v.text(ui, &crate::key_tempo::estimate(pill_text, estimated), Text::TinyBold);
    let badge_w = (badge_text.size.x + 12.).max(26.).round();
    let badge = rect(x, (middle - 10.).round(), badge_w, 20.);
    let bg = parse_hex_color(&key.color).alpha(dim);
    ui.painter().fill(badge, Corner::Circular(4.), bg);
    ui.painter().text_centered(badge, &badge_text, Color::hex(0x121212).alpha(dim), 1.0);
    v.mark(ui, "tracklist-row-key", badge);
    let full = PitchKey::from_musical(key).filter(|_| estimated && ui.pointer_in(badge));
    if let Some(full) = full {
        // The row keeps the pointer: a click here still selects it.
        let over = Response { id: ui.make_id(("key", song.uri)), rect: badge, ..*r };
        v.tip(ui, &over, &put("Estimated key: {0}", &crate::key_tempo::key_name(full)));
    }

    if notation.camelot && notation.standard && !standard.is_empty() && !key.camelot.is_empty() {
        let extra = format!("• {standard}");
        let start_x = badge.max.x + 4.;
        let rem = (x + width - start_x).max(0.);
        if rem > 8. {
            let layout = v.fit(ui, &extra, Text::Small, rem);
            ui.painter().text(vec2(start_x, middle - layout.size.y / 2.0), &layout, quiet);
        }
    }

    ui.clip = clip;
}

/// The colors of the layers straight on a page. They are made for a dark one: beside dark text the pale ones get darker.
fn layers_on_page(text: Color) -> [Color; 7] {
    [WF_LOWS, WF_MIDS, WF_HIGHS, WF_LOWS_MIDS, WF_LOWS_HIGHS, WF_MIDS_HIGHS, WF_ALL].map(|c| {
        if text.luma() < 0.5 && c.luma() > 0.5 {
            c.lerp(text, 0.55)
        } else {
            c
        }
    })
}

/// Computes normalized 7-layer band heights for one waveform sample (`80791`).
/// Order: `[lows, mids, highs, min(l,m), min(l,h), min(m,h), min(l,m,h)]`.
pub(crate) fn waveform_layers(low: f32, mid: f32, high: f32, max_low: f32, max_mid: f32, max_high: f32) -> [f32; 7] {
    let l = if max_low > 0. { (low / max_low).clamp(0., 1.).powf(0.55) * WF_AMPLITUDE_RATIO } else { 0. };
    let m = if max_mid > 0. { (mid / max_mid).clamp(0., 1.).powf(0.8) * WF_AMPLITUDE_RATIO } else { 0. };
    let h = if max_high > 0. { (high / max_high).clamp(0., 1.).powf(1.8) * WF_AMPLITUDE_RATIO } else { 0. };
    [l, m, h, l.min(m), l.min(h), m.min(h), l.min(m).min(h)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaveformZone {
    Silent,
    Overlap,
    Normal,
}

/// Classifies a normalized position `frac` (`0..=1`) against incoming and outgoing transition overlaps (`11222`, `15250`).
pub(crate) fn classify_zone(frac: f32, incoming: Option<(f32, f32)>, outgoing: Option<(f32, f32)>) -> WaveformZone {
    if let Some((start, _)) = incoming {
        if frac < start {
            return WaveformZone::Silent;
        }
    }
    if let Some((_, end)) = outgoing {
        if frac > end {
            return WaveformZone::Silent;
        }
    }
    if let Some((s, e)) = incoming {
        if frac >= s && frac <= e {
            return WaveformZone::Overlap;
        }
    }
    if let Some((s, e)) = outgoing {
        if frac >= s && frac <= e {
            return WaveformZone::Overlap;
        }
    }
    WaveformZone::Normal
}

pub(crate) fn overlap_bounds(
    recipe: Option<&TransitionRecipe>,
    duration_ms: u64,
    incoming: bool,
) -> Option<(f32, f32)> {
    let o = recipe?.overlap.as_ref()?;
    if duration_ms == 0 || o.duration_ms <= 0 {
        return None;
    }
    let dur = duration_ms as f32;
    let start = if incoming { o.start_b_ms.max(0) as f32 } else { o.start_a_ms.max(0) as f32 };
    let end = (start + o.duration_ms as f32).min(dur);
    let s = (start / dur).clamp(0., 1.);
    let e = (end / dur).clamp(s, 1.);
    (e > s).then_some((s, e))
}

/// Draws a 3-band waveform bar for one track inside the Edit Transition panel (`33069`, `80791`),
/// highlighting the overlap window `(start_frac, end_frac)` if present.
pub(crate) fn draw_panel_waveform(
    ui: &mut Ui,
    area: Rect,
    wf: Option<&ThreeBandWaveform>,
    overlap: Option<(f32, f32)>,
) {
    // The colors of the bands are made for a dark ground.
    let _dark = crate::theme::enter(crate::theme::Region::Media);
    ui.painter().fill(area, Corner::Circular(4.), Color::hex(0x181818));
    if let Some((s, e)) = overlap {
        let ox = area.min.x + s.clamp(0., 1.) * area.width();
        let ow = ((e.clamp(0., 1.) - s.clamp(0., 1.)) * area.width()).max(2.);
        ui.painter().fill(rect(ox, area.min.y, ow, area.height()), Corner::Circular(3.), GREEN.alpha(0.18));
    }
    if let Some(wf) = wf.filter(|w| w.is_valid()) {
        let n = wf.lows.len();
        let (max_low, max_mid, max_high) = wf.maxima();
        let cols = (area.width() / 2.0).floor().clamp(1., n as f32) as usize;
        let col_w = area.width() / cols as f32;
        let layer_colors = [WF_LOWS, WF_MIDS, WF_HIGHS, WF_LOWS_MIDS, WF_LOWS_HIGHS, WF_MIDS_HIGHS, WF_ALL];
        let inner_h = (area.height() - 4.).max(1.);
        for c in 0..cols {
            let idx = (c * n / cols).min(n - 1);
            let frac = (c as f32 + 0.5) / cols as f32;
            let in_overlap = overlap.is_some_and(|(s, e)| frac >= s && frac <= e);
            let alpha = if in_overlap || overlap.is_none() { 1.0 } else { 0.45 };
            let heights = waveform_layers(
                wf.lows[idx].max(0) as f32,
                wf.mids[idx].max(0) as f32,
                wf.highs[idx].max(0) as f32,
                max_low,
                max_mid,
                max_high,
            );
            let bx = area.min.x + c as f32 * col_w;
            let bw = (col_w - 0.5).max(1.0);
            for (h, color) in heights.into_iter().zip(layer_colors) {
                let bar_h = (h * inner_h).round();
                if bar_h >= 1.0 {
                    ui.painter().fill(rect(bx, area.max.y - 2. - bar_h, bw, bar_h), 0., color.alpha(alpha));
                }
            }
        }
    }
    if let Some((s, e)) = overlap {
        let sx = (area.min.x + s.clamp(0., 1.) * area.width()).round();
        let ex = (area.min.x + e.clamp(0., 1.) * area.width()).round();
        ui.painter().fill(rect(sx, area.min.y, 1.5, area.height()), 0., *GREEN);
        ui.painter().fill(rect(ex.min(area.max.x - 1.5), area.min.y, 1.5, area.height()), 0., *GREEN);
    }
}

/// Draws the 3-band 7-layer waveform cell with overlap zones, hover scrubbing, delayed timestamp tooltip,
/// and active playhead (`15250`, `80791`, `11222`, `xpui-snapshot.css`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_waveform_cell(
    ui: &mut Ui,
    v: &mut View,
    list: &TrackList,
    id: Id,
    row: Rect,
    x: f32,
    width: f32,
    song: &Song,
    transitions: [Option<&TransitionRecipe>; 2],
    current: bool,
    playable: bool,
) {
    let cell = rect(x, row.min.y, width, row.height());
    let inner = rect(x, row.min.y + 8., width, (row.height() - 16.).max(1.));
    v.mark(ui, "tracklist-row-waveform", cell);

    let wf: Option<&ThreeBandWaveform> =
        v.app.store.audio.get(song.uri).and_then(|a| a.waveform.as_ref()).filter(|w| w.is_valid());

    let wf_id = id.with("waveform");
    let r = ui.interact(wf_id, cell, Sense::Click);
    if r.hovered && playable {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let incoming = overlap_bounds(transitions[0], song.duration_ms, true);
    let outgoing = overlap_bounds(transitions[1], song.duration_ms, false);

    // Draw overlap backdrops (`top: 8px`, `bottom: 4px`, `4px` radius, `xpui-snapshot.css`).
    let backdrop_color = if r.hovered { TINTED.highlight } else { TINTED.base };
    for bounds in [incoming, outgoing].into_iter().flatten() {
        let bx = x + bounds.0 * width;
        let bw = ((bounds.1 - bounds.0) * width).max(2.);
        let bg_rect = rect(bx, row.min.y + 8., bw, (row.height() - 12.).max(1.));
        ui.painter().fill(bg_rect, Corner::Circular(4.), backdrop_color);
    }

    let hover_frac =
        r.hovered.then(|| ui.ctx.input.pointer.map(|p| ((p.x - x) / width.max(1.)).clamp(0., 1.))).flatten();

    if let Some(wf) = wf {
        let n = wf.lows.len();
        let (max_low, max_mid, max_high) = wf.maxima();

        // Render up to `width / 2` crisp columns so wide tracks never emit excessive quads.
        let cols = (width / 2.0).floor().clamp(1., n as f32) as usize;
        let col_w = width / cols as f32;
        let layer_colors = layers_on_page(DARK.text);
        let base_alpha = if playable { 1.0 } else { DISABLED };

        for c in 0..cols {
            let idx = (c * n / cols).min(n - 1);
            let frac = (c as f32 + 0.5) / cols as f32;
            let zone_alpha = match classify_zone(frac, incoming, outgoing) {
                WaveformZone::Silent => 0.3,
                WaveformZone::Overlap | WaveformZone::Normal => 1.0,
            };
            let hover_alpha = match hover_frac {
                Some(hf) if frac > hf => 0.5,
                _ => 1.0,
            };
            let alpha = base_alpha * zone_alpha * hover_alpha;
            let heights = waveform_layers(
                wf.lows[idx].max(0) as f32,
                wf.mids[idx].max(0) as f32,
                wf.highs[idx].max(0) as f32,
                max_low,
                max_mid,
                max_high,
            );
            let bx = x + c as f32 * col_w;
            let bw = (col_w - 0.5).max(1.0);
            for (h, color) in heights.into_iter().zip(layer_colors) {
                let bar_h = (h * inner.height()).round();
                if bar_h >= 1.0 {
                    ui.painter().fill(rect(bx, inner.max.y - bar_h, bw, bar_h), 0., color.alpha(alpha));
                }
            }
        }
    }

    // Active track playhead (`2px` `#1ed760` line + `8×6px` downward triangle cap at top).
    if current && song.duration_ms > 0 {
        let pos_ms = v.app.player.position_ms(ui.ctx.time);
        let frac = (pos_ms as f32 / song.duration_ms as f32).clamp(0., 1.);
        let px = (x + frac * width).round();
        ui.painter().fill(rect(px - 1., inner.min.y, 2., inner.height()), 0., *GREEN);
        // 8×6 downward triangle cap
        ui.painter().fill(rect(px - 4., inner.min.y - 2., 8., 2.), 0., *GREEN);
        ui.painter().fill(rect(px - 2.5, inner.min.y, 5., 2.), 0., *GREEN);
        ui.painter().fill(rect(px - 1., inner.min.y + 2., 2., 2.), 0., *GREEN);
        v.mark(ui, "waveform-playhead", rect(px - 4., inner.min.y - 2., 8., inner.height() + 2.));
    }

    // Hover cursor line (`1px` `#ffffffb3`) and 1000 ms delayed timestamp tooltip (`#282828`, `#fff`).
    if let Some(hf) = hover_frac {
        let hx = (x + hf * width).round();
        ui.painter().fill(rect(hx, inner.min.y, 1., inner.height()), 0., crate::theme::HAIR.alpha(0xb3 as f32 / 255.));
        let since = match v.local.music.waveform_hover {
            Some((prev, t0)) if prev == wf_id => t0,
            _ => {
                v.local.music.waveform_hover = Some((wf_id, ui.ctx.time));
                ui.ctx.time
            }
        };
        let elapsed = ui.ctx.time - since;
        if elapsed >= WF_HOVER_DELAY_S && song.duration_ms > 0 {
            let hover_ms = (hf as f64 * song.duration_ms as f64).round() as u64;
            let label = clock(hover_ms);
            let layout = v.text(ui, &label, Text::Small);
            let pad = vec2(8., 4.);
            let tip_size = layout.size + pad * 2.;
            let tip_x = (hx - tip_size.x / 2.).clamp(x, (x + width - tip_size.x).max(x));
            let tip = rect(tip_x, row.min.y - tip_size.y - 2., tip_size.x, tip_size.y);
            ui.painter().fill(tip, Corner::Circular(4.), Color::hex(0x282828));
            ui.painter().text(tip.min + pad, &layout, crate::theme::OVER_MEDIA.text);
            v.mark(ui, "waveform-tooltip", tip);
        } else {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64((WF_HOVER_DELAY_S - elapsed).max(0.05)));
        }

        if r.clicked && playable && song.duration_ms > 0 {
            let seek_ms = (hf as f64 * song.duration_ms as f64).round() as u64;
            if current {
                v.act(Action::Seek(seek_ms));
            } else {
                let start = song.uid.map_or(StartAt::Item(song.uri.clone()), |u| StartAt::Uid(u.clone()));
                v.act(Action::Player(Command::PlayContext {
                    uri: list.context.clone(),
                    start: Some(start),
                    shuffle: None,
                }));
                v.act(Action::Player(Command::SeekTo(seek_ms)));
            }
        }
    } else if v.local.music.waveform_hover.is_some_and(|(prev, _)| prev == wf_id) {
        v.local.music.waveform_hover = None;
    }
}

/// Resolves the display label and icon kind for a transition row (`82736`, `79601`, `74141`).
pub(crate) fn transition_display(
    a_mix: &gravify_model::PlaylistItemMix,
    b_mix: &gravify_model::PlaylistItemMix,
    recipe: Option<&TransitionRecipe>,
) -> (&'static str, Option<TransitionKind>) {
    let unmixable = a_mix.not_mixable.is_some() || b_mix.not_mixable.is_some();
    if unmixable {
        return ("No transition", None);
    }
    match recipe {
        None => ("Auto", Some(TransitionKind::Auto)),
        Some(r) => {
            let kind = r.kind();
            (kind.label(), Some(kind))
        }
    }
}

/// Draws the 40 px transition row between adjacent rows `i` and `i + 1` (`82736`, `29700`, `dwp-tuna.css`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_transition_row(
    ui: &mut Ui,
    v: &mut View,
    list: &TrackList,
    i: usize,
    area: Rect,
    a: &Song,
    b: &Song,
    both_selected: bool,
) {
    let (Some(a_mix), Some(b_mix)) = (a.mix, b.mix) else { return };
    if !a_mix.decorated || !b_mix.decorated {
        return;
    }

    v.mark(ui, "transition-row", area);

    // Selected highlight `#ffffff4d` when both adjacent rows are selected (`dwp-tuna.css`).
    if both_selected {
        ui.painter().fill(area, 0., crate::theme::HAIR.alpha(0x4d as f32 / 255.));
    }

    let recipe = a.transition(b, v.app);
    let recipe = recipe.as_ref();
    let (label, kind) =
        if recipe.is_none() { ("No transition", None) } else { transition_display(a_mix, b_mix, recipe) };
    let unmixable_reason = a_mix.not_mixable.or(b_mix.not_mixable);
    let is_none = matches!(kind, None | Some(TransitionKind::Preset(TransitionPreset::None)));
    let remote_device = v.app.player.devices.iter().find(|d| d.active && !d.local && !d.supports_playlist_mixing);

    let row_hovered = ui.pointer_in(area);
    if row_hovered {
        // Whoever points here may start it, and then the player makes the same of it.
        let audio = &v.app.store.audio;
        let [tempo, waves] = [
            [a.uri, b.uri].into_iter().filter(|u| audio.misses(u)).cloned().collect::<Vec<_>>(),
            [a.uri, b.uri].into_iter().filter(|u| audio.misses_waveform(u)).cloned().collect(),
        ];
        if !tempo.is_empty() {
            v.act(Action::Want(Query::TrackAudio(tempo.into())));
        }
        if !waves.is_empty() {
            v.act(Action::Want(Query::TrackWaveforms(waves.into())));
        }
    }
    let uid_a = a.uid.cloned().unwrap_or_else(|| Arc::from(i.to_string()));
    let uid_b = b.uid.cloned().unwrap_or_else(|| Arc::from((i + 1).to_string()));
    let is_open = v.app.panels.right_panel.open() == Some(RightPanel::EditTransition)
        && v.local
            .music
            .edit_transition
            .as_ref()
            .is_some_and(|(p, ua, ub)| p == list.context && *ua == uid_a && *ub == uid_b);

    // Leading Play transition button (`24×24px`, `margin-inline-start: 8px`, `gap: 8px` to chip).
    let play_rect = rect(area.min.x + 8., area.center().y - 12., 24., 24.);
    let can_play_transition =
        !is_none && unmixable_reason.is_none() && v.app.online && remote_device.is_none() && a.playable;
    let play_id = ui.make_id(("transition-play", list.context.as_str(), i));
    if can_play_transition {
        ui.focusable(play_id);
        let play_visible = row_hovered || ui.ctx.has_focus(play_id);
        let pr = ui.interact(play_id, play_rect, Sense::Click);
        if play_visible {
            if pr.hovered {
                ui.ctx.cursor = Cursor::Pointer;
            }
            ui.painter().icon(play_rect.center(), 14., Icon::Play, if pr.hovered { DARK.text } else { DARK.subdued });
            ui.focus_ring(play_id, play_rect, *radius::BASE);
            v.mark(ui, "transition-play-button", play_rect);
            v.tip(ui, &pr, t("Play transition"));
        }
        if pr.clicked {
            let start_ms = recipe
                .and_then(|r| r.overlap.as_ref())
                .map_or(a.duration_ms.saturating_sub(15_000), |o| o.start_a_ms.max(0) as u64)
                .saturating_sub(3_000);
            let start = a.uid.map_or(StartAt::Item(a.uri.clone()), |u| StartAt::Uid(u.clone()));
            v.act(Action::Player(Command::PlayContext {
                uri: list.context.clone(),
                start: Some(start),
                shuffle: None,
            }));
            v.act(Action::Player(Command::SeekTo(start_ms)));
        }
    }

    // Transition chip (`height: 28px`, `border-radius: 8px`, `padding: 0 10px`).
    let chip_x = play_rect.max.x + 8.;
    let chip_id = ui.make_id(("transition-chip", list.context.as_str(), i));
    ui.focusable(chip_id);
    let text_layout = v.text(ui, t(label), Text::Small);
    let has_icon = !is_none;
    let chip_w = (text_layout.size.x + if has_icon { 36. } else { 20. }).round();
    let chip_rect = rect(chip_x, (area.center().y - 14.).round(), chip_w, 28.);

    // Vertical `2px × 6px` connector stubs above and below the chip (`inset-inline-start: 20px`, `dwp-tuna.css`).
    let stub_x = (chip_rect.min.x + 20.).round();
    ui.painter().fill(rect(stub_x, chip_rect.min.y - 6., 2., 6.), 0., TINTED.base);
    ui.painter().fill(rect(stub_x, chip_rect.max.y, 2., 6.), 0., TINTED.base);

    let cr = ui.interact(chip_id, chip_rect, Sense::Click);
    if let Some(node) = ui.access(chip_id, Role::Button, chip_rect) {
        node.label(t(label));
        node.toggled(is_open);
    }
    if cr.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let (bg, fg) = if is_open {
        (LIGHT.base, LIGHT.text)
    } else if cr.held {
        (TINTED.press, if unmixable_reason.is_some() { DARK.subdued } else { DARK.text })
    } else if cr.hovered {
        (TINTED.highlight, if unmixable_reason.is_some() { DARK.subdued } else { DARK.text })
    } else {
        (TINTED.base, if unmixable_reason.is_some() { DARK.subdued } else { DARK.text })
    };
    ui.painter().fill(chip_rect, Corner::Circular(8.), bg);

    let mut text_x = chip_rect.min.x + 10.;
    if has_icon {
        let (icon, icon_color) = if is_open || cr.hovered {
            (Icon::Pencil, fg)
        } else if kind == Some(TransitionKind::Auto) {
            (Icon::Suggestion, *GREEN)
        } else {
            (Icon::Mix, fg)
        };
        ui.painter().icon(vec2(chip_rect.min.x + 16., chip_rect.center().y), 14., icon, icon_color);
        text_x = chip_rect.min.x + 28.;
    }
    ui.painter().text(vec2(text_x, chip_rect.center().y - text_layout.size.y / 2.0), &text_layout, fg);
    ui.focus_ring(chip_id, chip_rect, 8.);
    v.mark(ui, "transition-chip", chip_rect);
    v.mark(ui, format!("transition-chip:{label}"), chip_rect);

    if cr.clicked {
        // Blocked states in exact priority order (`82736`).
        if let Some(reason) = unmixable_reason {
            match reason {
                NotMixableReason::Free => v.act(Action::ShowDialog(Some(Dialog::Subscription))),
                NotMixableReason::EntityKind | NotMixableReason::OptOut | NotMixableReason::Unknown => {
                    v.act(Action::RowNotice { message: Message::MixUnmixable, undo: None })
                }
            }
        } else if !v.app.online {
            v.act(Action::RowNotice { message: Message::MixOffline, undo: None });
        } else if !a.playable || !b.playable {
            // Unplayable adjacent tracks cannot be edited.
        } else if let Some(device) = remote_device {
            v.act(Action::ShowDialog(Some(Dialog::MixUnsupportedDevice { device_name: device.name.clone() })));
        } else if v.app.panels.right_panel.open() == Some(RightPanel::EditTransition)
            && v.local.edit_transition.is_dirty()
            && !is_open
        {
            v.local.edit_transition.pending =
                Some(crate::panel::edit_transition::PendingDiscard::SwitchPair(list.context.clone(), uid_a, uid_b));
            v.act(Action::ShowDialog(Some(Dialog::MixUnsavedChanges {
                playlist: list.context.clone(),
                turn_off_mix: false,
            })));
        } else {
            v.local.music.edit_transition = Some((list.context.clone(), uid_a, uid_b));
            v.act(Action::RightButton { panel: RightPanel::EditTransition, same_subject: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waveform_can_be_seen_on_a_light_page_and_keeps_its_colors_on_a_dark_one() {
        assert_eq!(layers_on_page(Color::WHITE)[2], WF_HIGHS);
        for (n, color) in layers_on_page(Color::hex(0x101412)).into_iter().enumerate() {
            assert!(color.luma() < 0.6, "layer {n} is as pale as the page: {}", color.luma());
        }
    }
    use gravify_model::{PlaylistItemMix, TransitionOverlap, TransitionPresetData};

    #[test]
    fn hex_color_parser_handles_hash_and_invalid_fallback() {
        assert_eq!(parse_hex_color("#1737b1"), Color::hex(0x1737b1));
        assert_eq!(parse_hex_color("f0e6d2"), Color::hex(0xf0e6d2));
        assert_eq!(parse_hex_color("bad"), Color::hex(0x80d8ff));
    }

    #[test]
    fn waveform_layers_apply_exact_power_curves_and_intersections() {
        let layers = waveform_layers(100., 100., 100., 100., 100., 100.);
        for v in layers {
            assert!((v - 0.8).abs() < 1e-5);
        }
        let mid = waveform_layers(50., 50., 50., 100., 100., 100.);
        assert!((mid[0] - 0.5f32.powf(0.55) * 0.8).abs() < 1e-5);
        assert!((mid[1] - 0.5f32.powf(0.8) * 0.8).abs() < 1e-5);
        assert!((mid[2] - 0.5f32.powf(1.8) * 0.8).abs() < 1e-5);
        assert!((mid[6] - mid[2]).abs() < 1e-5);
    }

    #[test]
    fn waveform_zones_mark_silent_overlap_and_normal_regions() {
        let inc = Some((0.05, 0.15));
        let out = Some((0.85, 0.95));
        assert_eq!(classify_zone(0.02, inc, out), WaveformZone::Silent);
        assert_eq!(classify_zone(0.10, inc, out), WaveformZone::Overlap);
        assert_eq!(classify_zone(0.50, inc, out), WaveformZone::Normal);
        assert_eq!(classify_zone(0.90, inc, out), WaveformZone::Overlap);
        assert_eq!(classify_zone(0.98, inc, out), WaveformZone::Silent);
    }

    #[test]
    fn transition_display_resolves_auto_preset_custom_and_unmixable() {
        let ok = PlaylistItemMix { decorated: true, ..Default::default() };
        let bad =
            PlaylistItemMix { decorated: true, not_mixable: Some(NotMixableReason::EntityKind), ..Default::default() };
        assert_eq!(transition_display(&ok, &bad, None), ("No transition", None));
        assert_eq!(transition_display(&ok, &ok, None), ("Auto", Some(TransitionKind::Auto)));

        let fade = TransitionRecipe {
            overlap: Some(TransitionOverlap::default()),
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleFade, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        assert_eq!(
            transition_display(&ok, &ok, Some(&fade)),
            ("Fade", Some(TransitionKind::Preset(TransitionPreset::SimpleFade)))
        );

        let custom = TransitionRecipe {
            overlap: Some(TransitionOverlap::default()),
            preset: Some(TransitionPresetData {
                id: TransitionPreset::SimpleFade,
                has_curve_overrides: true,
                ..Default::default()
            }),
            is_preset_id_override: true,
            ..Default::default()
        };
        assert_eq!(transition_display(&ok, &ok, Some(&custom)), ("Custom", Some(TransitionKind::Custom)));
    }
}
