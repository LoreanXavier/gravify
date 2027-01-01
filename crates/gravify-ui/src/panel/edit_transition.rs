//! Edit Transition right sidebar panel: presets, beatmatching, bar length, overlap sliders,
//! ingredients (Volume, EQ, Filter, Effects, Looping), custom automation curves, Undo/Redo,
//! Save / Duplicate Mix, and unsaved-changes guard (`docs/spec/playlist-mixing.md` §7).

use crate::icons::Icon;
use crate::theme::{radius, Text, DARK, DISABLED, GREEN, LIGHT, RAISED, TINTED};
use crate::view::View;
use crate::widgets::{self, Fill, Size, Slider};
use crate::words::{clock, count, t};
use gravify_model::{
    EqStyle, FilterFxStyle, FxEffectStyle, LoopingStyle, PlaylistItem, PlaylistItemMix, Side, TransitionCurvePoint,
    TransitionKind, TransitionOverlap, TransitionPreset, TransitionPresetData, TransitionRecipe, Uri, VolumeStyle,
};
use gravify_state::music::{editable, Item};
use gravify_state::player::StartAt;
use gravify_state::{Action, Change, Command, Dialog, Rows};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::sync::Arc;

const MAX_TRANSITION_MS: i32 = 35_000;
const BAR_CHOICES: [Option<i32>; 6] = [None, Some(1), Some(2), Some(4), Some(8), Some(16)];
/// Presets that `gravify-engine` maps to an audible `Blend` (`Dissolve`, `Surge`, `Afterglow` stay hidden).
const PRESET_CHOICES: [Option<TransitionPreset>; 8] = [
    None, // Auto
    Some(TransitionPreset::SimpleFade),
    Some(TransitionPreset::BassSwap),
    Some(TransitionPreset::EqSwap),
    Some(TransitionPreset::BassSwapLowPassFilterIn),
    Some(TransitionPreset::BassSwapFilterIn),
    Some(TransitionPreset::SimpleCut),
    Some(TransitionPreset::None),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurveLane {
    VolumeOut,
    VolumeIn,
    EqOut,
    EqIn,
    FilterOut,
    FilterIn,
}

impl CurveLane {
    const ALL: [Self; 6] = [Self::VolumeOut, Self::VolumeIn, Self::EqOut, Self::EqIn, Self::FilterOut, Self::FilterIn];

    fn curve_field(self) -> u32 {
        match self {
            Self::VolumeOut => 6,
            Self::VolumeIn => 7,
            Self::EqOut => 8,
            Self::EqIn => 9,
            Self::FilterOut => 10,
            Self::FilterIn => 11,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::VolumeOut => "Vol out",
            Self::VolumeIn => "Vol in",
            Self::EqOut => "EQ out",
            Self::EqIn => "EQ in",
            Self::FilterOut => "Filter out",
            Self::FilterIn => "Filter in",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurveShape {
    Sine,
    Triangle,
    RampUp,
    RampDown,
    Square,
}

impl CurveShape {
    const ALL: [Self; 5] = [Self::Sine, Self::Triangle, Self::RampUp, Self::RampDown, Self::Square];

    fn label(self) -> &'static str {
        match self {
            Self::Sine => "Sine",
            Self::Triangle => "Triangle",
            Self::RampUp => "Ramp up",
            Self::RampDown => "Ramp down",
            Self::Square => "Square",
        }
    }

    pub(crate) fn points(self) -> Vec<TransitionCurvePoint> {
        let p = |position: f32, value: f32| TransitionCurvePoint { position, value };
        match self {
            Self::Sine => (0..=6)
                .map(|i| {
                    let x = i as f32 / 6.0;
                    let y = 0.5 - 0.5 * (x * std::f32::consts::PI).cos();
                    p(x, y)
                })
                .collect(),
            Self::Triangle => vec![p(0.0, 0.0), p(0.5, 1.0), p(1.0, 0.0)],
            Self::RampUp => vec![p(0.0, 0.0), p(1.0, 1.0)],
            Self::RampDown => vec![p(0.0, 1.0), p(1.0, 0.0)],
            Self::Square => vec![p(0.0, 1.0), p(0.49, 1.0), p(0.51, 0.0), p(1.0, 0.0)],
        }
    }
}

/// Action deferred while `Dialog::MixUnsavedChanges` asks whether to discard edits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PendingDiscard {
    SwitchPair(Uri, Arc<str>, Arc<str>),
    Action(Action),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IngredientKind {
    Volume,
    Eq,
    Filter,
    Effects,
    Looping,
}

/// Local draft state for the Edit Transition right panel.
#[derive(Default)]
pub(crate) struct Draft {
    /// Currently loaded `(playlist_uri, track_a_uid, track_b_uid)`.
    pub target: Option<(Uri, Arc<str>, Arc<str>)>,
    pub original: TransitionRecipe,
    pub recipe: TransitionRecipe,
    pub undo: Vec<TransitionRecipe>,
    pub redo: Vec<TransitionRecipe>,
    pub customise: bool,
    pub lane: Option<CurveLane>,
    /// Transition save currently in flight `(playlist, item_uid, recipe)`.
    pub saving: Option<(Uri, Arc<str>, TransitionRecipe)>,
    /// Deferred switch/navigation waiting on `Dialog::MixUnsavedChanges`.
    pub pending: Option<PendingDiscard>,
    /// The longest that this pair allows, in milliseconds.
    pub longest: i32,
    /// Expanded full-view mode for the Edit Transition panel (`33069`).
    pub expanded: bool,
    /// Open ingredient picker popup `(kind, anchor, opener_id)`.
    pub ingredient_menu: Option<(IngredientKind, Vec2, Option<Id>)>,
    /// Active curve-point drag session `(lane, point_index, recipe_before_drag)`.
    pub dragging_point: Option<(CurveLane, usize, TransitionRecipe)>,
    /// The place of the pair that was drawn last.
    pair: Option<Pair>,
}

/// Where the two rows of a transition are in a list. Every row may have to be looked at to find them, so this is kept
/// until the list or the choice is another one.
struct Pair {
    revision: u64,
    rows: [Arc<str>; 2],
    /// The rows with the ones that are shown before and after them, or nothing if they are not there one after the other.
    places: Option<(Option<usize>, [usize; 2], Option<usize>)>,
}

impl Pair {
    fn find(rows: &Rows<PlaylistItem>, a: &Arc<str>, b: &Arc<str>) -> Self {
        // The pairs on screen. Withheld rows are left out there too.
        let mut shown = rows.loaded().filter(|(_, row)| !row.withheld());
        let (mut before, mut last, mut places) = (None, shown.next(), None);
        while let (Some((at, first)), Some((next, second))) = (last, shown.next()) {
            if first.uid == *a && second.uid == *b {
                places = Some((before, [at, next], shown.next().map(|(after, _)| after)));
                break;
            }
            (before, last) = (Some(at), Some((next, second)));
        }
        Self { revision: rows.revision(), rows: [a.clone(), b.clone()], places }
    }

    fn is_of(&self, rows: &Rows<PlaylistItem>, a: &Arc<str>, b: &Arc<str>) -> bool {
        self.revision == rows.revision() && self.rows[0] == *a && self.rows[1] == *b
    }
}

/// More points cannot be set by hand.
const MOST_POINTS: usize = 8;

impl Draft {
    /// At most a fifth of the shorter song, as in the official editor (`docs/spec/playlist-mixing.md`, section 7).
    pub fn limit(&mut self, lengths: [u64; 2]) {
        let fifth = lengths[0].min(lengths[1]) / 5;
        self.longest = fifth.min(MAX_TRANSITION_MS as u64) as i32;
    }

    /// How long this many bars take. `None` when that is more than the pair allows.
    fn bars_ms(&self, bars: i32) -> Option<i32> {
        let bpm = self.recipe.overlap.as_ref().map_or(0., |o| o.bpm_a);
        let ms = (f64::from(bars) * 4. * 60_000. / f64::from(bpm)).round();
        (ms.is_finite() && ms <= f64::from(self.longest)).then_some(ms as i32)
    }

    pub fn is_dirty(&self) -> bool {
        self.target.is_some() && self.recipe != self.original
    }

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    pub fn discard(&mut self) {
        self.recipe = self.original.clone();
        self.undo.clear();
        self.redo.clear();
        self.saving = None;
        self.pending = None;
        self.ingredient_menu = None;
        self.dragging_point = None;
    }

    pub fn finish_save(&mut self, playlist: &Uri, item_uid: &str, ok: bool) {
        let matches = self.saving.as_ref().is_some_and(|(p, u, _)| p == playlist && u.as_ref() == item_uid);
        if !matches {
            return;
        }
        let Some((_, _, saved)) = self.saving.take() else { return };
        if ok {
            self.original = saved;
            if self.recipe == self.original {
                self.undo.clear();
                self.redo.clear();
            }
        }
    }

    pub fn load(&mut self, playlist: Uri, uid_a: Arc<str>, uid_b: Arc<str>, initial: TransitionRecipe) {
        self.target = Some((playlist, uid_a, uid_b));
        self.original = initial.clone();
        self.recipe = initial;
        self.undo.clear();
        self.redo.clear();
        self.customise = false;
        self.lane = Some(CurveLane::VolumeOut);
        self.saving = None;
        self.pending = None;
        self.ingredient_menu = None;
        self.dragging_point = None;
    }

    pub fn edit(&mut self, mutate: impl FnOnce(&mut TransitionRecipe)) {
        let before = self.recipe.clone();
        mutate(&mut self.recipe);
        if self.recipe != before {
            self.recipe.ours &= !before.ours;
            self.undo.push(before);
            self.redo.clear();
        }
    }

    /// Takes what gravify chooses. That is no change of somebody's own, also if it was "Auto" before.
    pub fn select_auto(&mut self, auto: TransitionRecipe) {
        let ours = auto.ours;
        self.edit(|r| *r = auto);
        self.recipe.ours = ours;
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            let cur = std::mem::replace(&mut self.recipe, prev);
            self.redo.push(cur);
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            let cur = std::mem::replace(&mut self.recipe, next);
            self.undo.push(cur);
        }
    }

    pub fn select_preset(&mut self, id: TransitionPreset) {
        let usual = self.longest.min(12_000);
        self.edit(|r| {
            r.is_preset_id_override = true;
            let preset_type = r.preset.as_ref().map_or(1, |p| p.preset_type);
            r.preset = Some(TransitionPresetData { id, preset_type, ..Default::default() });
            if id == TransitionPreset::None {
                if let Some(o) = r.overlap.as_mut() {
                    o.duration_ms = 0;
                    o.duration_bars = None;
                }
            } else if let Some(o) = r.overlap.as_mut() {
                if o.duration_ms <= 0 {
                    o.duration_ms = usual;
                }
            }
        });
    }

    pub fn has_known_tempo(&self) -> bool {
        self.recipe
            .overlap
            .as_ref()
            .is_some_and(|o| o.bpm_a.is_finite() && o.bpm_a > 0.0 && o.bpm_b.is_finite() && o.bpm_b > 0.0)
    }

    /// Updates `bpm_a`/`bpm_b` on an Auto pair once track audio arrives, without marking the draft dirty.
    pub fn sync_audio_tempo(&mut self, bpm_a: Option<f64>, bpm_b: Option<f64>) {
        let valid = |v: Option<f64>| v.filter(|x| x.is_finite() && *x > 0.0).map_or(0.0, |x| x as f32);
        let (a, b) = (valid(bpm_a), valid(bpm_b));
        if a <= 0.0 && b <= 0.0 {
            return;
        }
        let apply = |r: &mut TransitionRecipe| {
            if let Some(o) = r.overlap.as_mut() {
                if o.bpm_a <= 0.0 && a > 0.0 {
                    o.bpm_a = a;
                }
                if o.bpm_b <= 0.0 && b > 0.0 {
                    o.bpm_b = b;
                }
            }
        };
        if !self.is_dirty() {
            apply(&mut self.original);
        }
        apply(&mut self.recipe);
        // Otherwise the draft would differ from what was saved, and ask before it closes.
        if let Some((_, _, saved)) = &mut self.saving {
            apply(saved);
        }
    }

    pub fn toggle_beatmatch(&mut self) {
        if !self.has_known_tempo() {
            return;
        }
        self.edit(|r| {
            let o = r.overlap.get_or_insert_with(TransitionOverlap::default);
            o.is_beatmatched = !o.is_beatmatched;
            if !o.is_beatmatched {
                o.duration_bars = None;
                o.speed_b = None;
            } else {
                let ratio = o.bpm_a / o.bpm_b;
                o.speed_b = (0.9..=1.1).contains(&ratio).then_some(ratio);
            }
            r.is_overlap_override = true;
        });
    }

    pub fn set_bars(&mut self, bars: Option<i32>) {
        let length = bars.and_then(|b| self.bars_ms(b));
        if bars.is_some() && (!self.has_known_tempo() || length.is_none()) {
            return;
        }
        self.edit(|r| {
            let o = r.overlap.get_or_insert_with(TransitionOverlap::default);
            o.duration_bars = bars;
            r.is_overlap_override = true;
            if let Some(length) = length {
                o.is_beatmatched = true;
                o.duration_ms = length;
                let ratio = o.bpm_a / o.bpm_b;
                o.speed_b = (0.9..=1.1).contains(&ratio).then_some(ratio);
            } else {
                o.is_beatmatched = false;
                o.speed_b = None;
            }
        });
    }

    pub fn set_curve_shape(&mut self, lane: CurveLane, shape: CurveShape) {
        self.edit(|r| {
            let p = r.preset.get_or_insert_with(TransitionPresetData::default);
            p.has_curve_overrides = true;
            p.clear_raw_curve(lane.curve_field());
            *curve_vec_mut(p, lane) = shape.points();
        });
    }

    /// Does nothing to a curve that has as many points as fit, so that one from the phone stays as it came.
    fn add_point(&mut self, lane: CurveLane, point: TransitionCurvePoint) {
        if self.recipe.preset.as_ref().is_some_and(|p| curve_vec(p, lane).len() >= MOST_POINTS) {
            return;
        }
        self.edit(|r| {
            let p = r.preset.get_or_insert_with(TransitionPresetData::default);
            p.has_curve_overrides = true;
            p.clear_raw_curve(lane.curve_field());
            let points = curve_vec_mut(p, lane);
            points.push(point);
            points.sort_by(|a, b| a.position.total_cmp(&b.position));
        });
    }
}

fn curve_vec_mut(p: &mut TransitionPresetData, lane: CurveLane) -> &mut Vec<TransitionCurvePoint> {
    match lane {
        CurveLane::VolumeOut => &mut p.volume_out_curve,
        CurveLane::VolumeIn => &mut p.volume_in_curve,
        CurveLane::EqOut => &mut p.eq_out_curve,
        CurveLane::EqIn => &mut p.eq_in_curve,
        CurveLane::FilterOut => &mut p.filter_out_curve,
        CurveLane::FilterIn => &mut p.filter_in_curve,
    }
}

fn curve_vec(p: &TransitionPresetData, lane: CurveLane) -> &[TransitionCurvePoint] {
    match lane {
        CurveLane::VolumeOut => &p.volume_out_curve,
        CurveLane::VolumeIn => &p.volume_in_curve,
        CurveLane::EqOut => &p.eq_out_curve,
        CurveLane::EqIn => &p.eq_in_curve,
        CurveLane::FilterOut => &p.filter_out_curve,
        CurveLane::FilterIn => &p.filter_in_curve,
    }
}

/// What a copy of the list stores. No way is known to say that it shall store nothing for a pair, so "Auto" goes along
/// without the curves of ours, which would make it "Custom" there.
fn for_a_copy(mut recipe: TransitionRecipe) -> TransitionRecipe {
    if let Some(preset) = recipe.preset.as_mut().filter(|_| recipe.ours) {
        *preset = TransitionPresetData { id: preset.id, preset_type: preset.preset_type, ..Default::default() };
    }
    recipe
}

/// What is played between two rows, and an empty transition if that is none.
fn played(app: &gravify_state::App, a: &PlaylistItem, b: &PlaylistItem) -> TransitionRecipe {
    let sides = [a, b].map(|i| Side::new(&i.uid, &i.content, &i.mix));
    if let Some(recipe) = app.transition(sides[0], sides[1]) {
        return recipe;
    }
    TransitionRecipe {
        overlap: Some(TransitionOverlap {
            track_a_row_id: a.uid.clone(),
            track_b_row_id: b.uid.clone(),
            start_a_ms: a.content.duration_ms().min(i32::MAX as u64) as i32,
            start_b_ms: 0,
            duration_ms: 0,
            track_a_uri: a.content.uri().as_str().into(),
            track_b_uri: b.content.uri().as_str().into(),
            item_speed_a: a.mix.speed(),
            item_speed_b: b.mix.speed(),
            ..Default::default()
        }),
        preset: Some(TransitionPresetData { id: TransitionPreset::None, ..Default::default() }),
        ..Default::default()
    }
}

fn item_title(item: &PlaylistItem) -> &str {
    match &item.content {
        gravify_model::PlaylistItemContent::Track(t) => &t.name,
        gravify_model::PlaylistItemContent::Episode(e) => &e.name,
    }
}

/// Draws the Edit Transition right sidebar panel (`33069`).
pub fn draw(ui: &mut Ui, v: &mut View) {
    let desired = v.local.music.edit_transition.clone().or_else(|| {
        if let gravify_state::Route::Playlist(id) = &v.app.page().route {
            let uri = Uri::playlist(id);
            let list = v.app.store.playlists.view(&uri).ready()?;
            let a = list.rows.get(0)?;
            let b = list.rows.get(1)?;
            Some((uri, a.uid.clone(), b.uid.clone()))
        } else {
            None
        }
    });

    let Some((playlist_uri, uid_a, uid_b)) = desired else {
        super::header(ui, v, "Edit transition");
        super::centered(ui, v, ui.available(), t("Select a transition to edit."), Text::Small, DARK.subdued);
        return;
    };

    let Some(list) = v.app.store.playlists.view(&playlist_uri).ready() else {
        super::header(ui, v, "Edit transition");
        return;
    };
    let known = v.local.edit_transition.pair.take().filter(|pair| pair.is_of(&list.rows, &uid_a, &uid_b));
    let pair = known.unwrap_or_else(|| Pair::find(&list.rows, &uid_a, &uid_b));
    let places = pair.places;
    v.local.edit_transition.pair = Some(pair);
    let row = |at: usize| list.rows.get(at);
    let found = places.and_then(|(before, [a, b], after)| Some((before, row(a)?, row(b)?, after)));
    let Some((before, item_a, item_b, after)) = found else {
        super::header(ui, v, "Edit transition");
        super::centered(ui, v, ui.available(), t("Select a transition to edit."), Text::Small, DARK.subdued);
        return;
    };
    let prev_pair = before.and_then(row).map(|before| (before.uid.clone(), uid_a.clone()));
    let next_pair = after.and_then(row).map(|after| (uid_b.clone(), after.uid.clone()));

    let key = (playlist_uri.clone(), uid_a.clone(), uid_b.clone());
    let initial = played(v.app, item_a, item_b);
    // Tempo and waveform may come later, and "Auto" is another one then.
    let draft = &v.local.edit_transition;
    let better = initial.ours && draft.original.ours && !draft.is_dirty() && draft.original != initial;
    if draft.target.as_ref() != Some(&key) || better {
        v.local.edit_transition.load(playlist_uri.clone(), uid_a.clone(), uid_b.clone(), initial);
    } else {
        let raw_bpm_a = v.app.store.audio.get(item_a.content.uri()).and_then(|x| x.bpm);
        let raw_bpm_b = v.app.store.audio.get(item_b.content.uri()).and_then(|x| x.bpm);
        v.local.edit_transition.sync_audio_tempo(raw_bpm_a, raw_bpm_b);
    }

    let missing_audio: Vec<_> = [item_a, item_b]
        .map(|row| row.content.uri())
        .into_iter()
        .filter(|uri| v.app.store.audio.misses(uri))
        .cloned()
        .collect();
    if !missing_audio.is_empty() {
        v.act(Action::Want(gravify_state::Query::TrackAudio(missing_audio.into())));
    }
    let missing_wf: Vec<_> = [item_a, item_b]
        .map(|row| row.content.uri())
        .into_iter()
        .filter(|uri| v.app.store.audio.misses_waveform(uri))
        .cloned()
        .collect();
    if !missing_wf.is_empty() {
        v.act(Action::Want(gravify_state::Query::TrackWaveforms(missing_wf.into())));
    }
    let username = v.app.store.account.view(&()).ready().map_or("", |a| a.username.as_ref());
    let can_edit = editable(&list.info, username);
    let revision = list.info.revision.clone();
    let title_a = item_title(item_a).to_owned();
    let title_b = item_title(item_b).to_owned();
    let dur_a = item_a.content.duration_ms().max(1);
    let dur_b = item_b.content.duration_ms().max(1);
    let bpm_a = v.app.store.audio.get(item_a.content.uri()).and_then(|x| x.display_bpm(Some(item_a.mix.speed())));
    let bpm_b = v.app.store.audio.get(item_b.content.uri()).and_then(|x| x.display_bpm(Some(item_b.mix.speed())));

    v.local.edit_transition.limit([dur_a, dur_b]);

    // Header: title, Undo, Redo, Save, Close.
    let head = ui.allocate(vec2(ui.available_width(), 64.0));
    v.mark(ui, "edit-transition-panel", ui.available().union(head));

    let close_center = vec2(head.max.x - 24.0, head.center().y);
    let close =
        widgets::icon_button(ui, v, "edit-transition-close", close_center, Icon::Close, 16.0, false, true, t("Close"));
    v.mark(ui, "edit-transition-close", close.rect);
    if close.clicked {
        if v.local.edit_transition.is_dirty() {
            v.local.edit_transition.pending = Some(PendingDiscard::Action(Action::CloseRight));
            v.act(Action::ShowDialog(Some(Dialog::MixUnsavedChanges {
                playlist: playlist_uri.clone(),
                turn_off_mix: false,
            })));
        } else {
            v.local.edit_transition = Default::default();
            v.local.music.edit_transition = None;
            v.act(Action::CloseRight);
        }
    }

    let is_expanded = v.local.edit_transition.expanded;
    let expand_center = vec2(close.rect.min.x - 18.0, head.center().y);
    let expand = widgets::icon_button(
        ui,
        v,
        "edit-transition-expand",
        expand_center,
        if is_expanded { Icon::Collapse } else { Icon::Expand },
        15.0,
        is_expanded,
        true,
        if is_expanded { t("Exit fullscreen") } else { t("Expand to fullscreen") },
    );
    v.mark(ui, "edit-transition-expand", expand.rect);
    if expand.clicked {
        v.local.edit_transition.expanded = !is_expanded;
        ui.ctx.request_repaint();
    }

    let dirty = v.local.edit_transition.is_dirty();
    let is_saving = v.local.edit_transition.is_saving();
    let save_enabled = dirty && v.app.online && !is_saving;
    let save_label = if is_saving { t("Saving…") } else { t("Save") };
    let save_w = v.text(ui, save_label, Text::SmallBold).size.x + 28.0;
    let save_pos = vec2(expand.rect.min.x - save_w - 6.0, head.center().y - 16.0);
    let save = ui.add_enabled(save_enabled, |ui| {
        widgets::button(ui, v, "edit-transition-save", save_pos, save_label, Fill::White, Size::Small)
    });
    v.mark(ui, "edit-transition-save", save.rect);
    if is_saving {
        v.mark(ui, "edit-transition-saving", save.rect);
    }
    if save.clicked && save_enabled {
        let recipe = v.local.edit_transition.recipe.clone();
        if can_edit {
            let is_auto = recipe.is_auto();
            let prev =
                Some((!v.local.edit_transition.original.is_auto(), Box::new(v.local.edit_transition.original.clone())));
            v.local.edit_transition.saving = Some((playlist_uri.clone(), uid_a.clone(), recipe.clone()));
            v.act(Action::Do(Change::SetTransition {
                playlist: playlist_uri.clone(),
                item_uid: uid_a.clone(),
                song: item_a.content.uri().clone(),
                revision,
                recipe: (!is_auto).then(|| Box::new(recipe)),
                previous: prev,
            }));
        } else {
            v.act(Action::ShowDialog(Some(Dialog::MixDuplicate {
                playlist: playlist_uri.clone(),
                item_uid: Some(uid_a.clone()),
                recipe: Some(Box::new(for_a_copy(recipe))),
            })));
        }
    }

    let can_redo = !v.local.edit_transition.redo.is_empty();
    let can_undo = !v.local.edit_transition.undo.is_empty();
    let redo_c = vec2(save_pos.x - 18.0, head.center().y);
    let redo = widgets::icon_button(
        ui,
        v,
        "edit-transition-redo",
        redo_c,
        Icon::ChevronRight,
        14.0,
        false,
        can_redo,
        t("Redo"),
    );
    v.mark(ui, "edit-transition-redo", redo.rect);
    if redo.clicked && can_redo {
        v.local.edit_transition.redo();
    }
    let undo_c = vec2(redo.rect.min.x - 14.0, head.center().y);
    let undo = widgets::icon_button(
        ui,
        v,
        "edit-transition-undo",
        undo_c,
        Icon::ChevronLeft,
        14.0,
        false,
        can_undo,
        t("Undo"),
    );
    v.mark(ui, "edit-transition-undo", undo.rect);
    // A narrow panel has room for one word beside the buttons.
    let at = head.min + vec2(16.0, 21.0);
    let titles = [t("Edit transition"), t("Transition"), t("Edit")];
    let title = titles.map(|title| v.text(ui, title, Text::BodyBold));
    if let Some(title) = title.into_iter().find(|title| at.x + title.size.x <= undo.rect.min.x) {
        ui.painter().text(at, &title, DARK.text);
        v.mark(ui, "edit-transition-title", Rect::from_min_size(at, title.size));
    }
    if undo.clicked && can_undo {
        v.local.edit_transition.undo();
    }

    ScrollArea::new().id("edit-transition").show(ui, |ui| {
        ui.spacing = 0.0;
        let pad = 16.0;
        let content_w = (ui.available_width() - pad * 2.0).max(160.0);

        // Pair banner + Prev/Next steppers.
        let banner = ui.allocate(vec2(ui.available_width(), 72.0)).shrink2(vec2(pad, 4.0));
        ui.painter().fill(banner, Corner::Circular(*radius::PANEL), RAISED.base);
        let bpm_tag = |b: Option<u32>| b.map_or_else(String::new, |n| format!(" • {n} BPM"));
        let line_a = format!("{title_a}{}", bpm_tag(bpm_a));
        let line_b = format!("{title_b}{}", bpm_tag(bpm_b));
        let text_w = (banner.width() - 72.0).max(40.0);
        let la = v.fit(ui, &line_a, Text::SmallBold, text_w);
        let lb = v.fit(ui, &line_b, Text::Small, text_w);
        ui.painter().text(banner.min + vec2(12.0, 10.0), &la, DARK.text);
        ui.painter().text(banner.min + vec2(12.0, 34.0), &lb, DARK.subdued);

        let prev_r = widgets::icon_button(
            ui,
            v,
            "transition-prev",
            vec2(banner.max.x - 42.0, banner.center().y),
            Icon::ChevronUp,
            14.0,
            false,
            prev_pair.is_some(),
            t("Previous transition"),
        );
        v.mark(ui, "transition-prev", prev_r.rect);
        if prev_r.clicked {
            if let Some((pa, pb)) = prev_pair {
                if v.local.edit_transition.is_dirty() {
                    v.local.edit_transition.pending = Some(PendingDiscard::SwitchPair(playlist_uri.clone(), pa, pb));
                    v.act(Action::ShowDialog(Some(Dialog::MixUnsavedChanges {
                        playlist: playlist_uri.clone(),
                        turn_off_mix: false,
                    })));
                } else {
                    v.local.music.edit_transition = Some((playlist_uri.clone(), pa, pb));
                }
            }
        }
        let next_r = widgets::icon_button(
            ui,
            v,
            "transition-next",
            vec2(banner.max.x - 16.0, banner.center().y),
            Icon::ChevronDown,
            14.0,
            false,
            next_pair.is_some(),
            t("Next transition"),
        );
        v.mark(ui, "transition-next", next_r.rect);
        if next_r.clicked {
            if let Some((na, nb)) = next_pair {
                if v.local.edit_transition.is_dirty() {
                    v.local.edit_transition.pending = Some(PendingDiscard::SwitchPair(playlist_uri.clone(), na, nb));
                    v.act(Action::ShowDialog(Some(Dialog::MixUnsavedChanges {
                        playlist: playlist_uri.clone(),
                        turn_off_mix: false,
                    })));
                } else {
                    v.local.music.edit_transition = Some((playlist_uri.clone(), na, nb));
                }
            }
        }

        // Dual waveforms + Overlap sliders + Preview play button (`33069`).
        ui.space(8.0);
        let wf_box = ui.allocate(vec2(ui.available_width(), 90.0)).shrink2(vec2(pad, 0.0));
        ui.painter().fill(wf_box, Corner::Circular(*radius::PANEL), RAISED.base);
        let ov = v.local.edit_transition.recipe.overlap.clone().unwrap_or_default();
        let dur_ms = ov.duration_ms.max(0) as u64;
        let max_a = dur_a.saturating_sub(dur_ms).clamp(1, i32::MAX as u64);
        let max_b = dur_b.saturating_sub(dur_ms).clamp(1, i32::MAX as u64);
        let bounds = |start: i32, total: u64| -> Option<(f32, f32)> {
            if dur_ms == 0 || total == 0 {
                return None;
            }
            let s = (start.max(0) as f32 / total as f32).clamp(0., 1.);
            let e = ((start.max(0) as u64 + dur_ms).min(total) as f32 / total as f32).clamp(s, 1.);
            (e > s).then_some((s, e))
        };
        let wf_a = v.app.store.audio.get(item_a.content.uri()).and_then(|x| x.waveform.as_ref());
        let wf_b = v.app.store.audio.get(item_b.content.uri()).and_then(|x| x.waveform.as_ref());
        let wf_a_rect = rect(wf_box.min.x + 12.0, wf_box.min.y + 8.0, (wf_box.width() - 24.0).max(16.0), 34.0);
        let wf_b_rect = rect(wf_box.min.x + 12.0, wf_box.min.y + 48.0, (wf_box.width() - 24.0).max(16.0), 34.0);
        widgets::tracks_mix::draw_panel_waveform(ui, wf_a_rect, wf_a, bounds(ov.start_a_ms, dur_a));
        widgets::tracks_mix::draw_panel_waveform(ui, wf_b_rect, wf_b, bounds(ov.start_b_ms, dur_b));
        v.mark(ui, "edit-transition-waveform-a", wf_a_rect);
        v.mark(ui, "edit-transition-waveform-b", wf_b_rect);

        ui.space(8.0);
        let overlap_box = ui.allocate(vec2(ui.available_width(), 138.0)).shrink2(vec2(pad, 0.0));
        ui.painter().fill(overlap_box, Corner::Circular(*radius::PANEL), RAISED.base);
        v.mark(ui, "edit-transition-overlap", overlap_box);

        let a_label = format!("{}  {}", t("Outgoing"), clock(ov.start_a_ms.max(0) as u64));
        v.write(ui, overlap_box.min + vec2(12.0, 10.0), &a_label, Text::Marginal, DARK.subdued);
        let slider_a_rect = rect(overlap_box.min.x + 12.0, overlap_box.min.y + 30.0, overlap_box.width() - 24.0, 16.0);
        let sa = Slider {
            label: "Outgoing track position",
            value: ov.start_a_ms.max(0) as f64,
            max: max_a as f64,
            step: if ov.is_beatmatched { 500.0 } else { 1_000.0 },
            enabled: true,
            highlight: false,
        }
        .draw(ui, v, ui.make_id("outgoing-track-position"), slider_a_rect);
        v.mark(ui, "outgoing-track-position", slider_a_rect);
        if let Some(val) = sa.preview.or(sa.keyboard) {
            let ms = (val.round() as i32).clamp(0, max_a as i32);
            if ms != ov.start_a_ms {
                v.local.edit_transition.edit(|r| {
                    let o = r.overlap.get_or_insert_with(TransitionOverlap::default);
                    o.start_a_ms = ms;
                    r.is_overlap_override = true;
                });
            }
        }

        let b_label = format!("{}  {}", t("Incoming"), clock(ov.start_b_ms.max(0) as u64));
        v.write(ui, overlap_box.min + vec2(12.0, 54.0), &b_label, Text::Marginal, DARK.subdued);
        let slider_b_rect = rect(overlap_box.min.x + 12.0, overlap_box.min.y + 74.0, overlap_box.width() - 24.0, 16.0);
        let sb = Slider {
            label: "Incoming track position",
            value: ov.start_b_ms.max(0) as f64,
            max: max_b as f64,
            step: if ov.is_beatmatched { 500.0 } else { 1_000.0 },
            enabled: true,
            highlight: false,
        }
        .draw(ui, v, ui.make_id("incoming-track-position"), slider_b_rect);
        v.mark(ui, "incoming-track-position", slider_b_rect);
        if let Some(val) = sb.preview.or(sb.keyboard) {
            let ms = (val.round() as i32).clamp(0, max_b as i32);
            if ms != ov.start_b_ms {
                v.local.edit_transition.edit(|r| {
                    let o = r.overlap.get_or_insert_with(TransitionOverlap::default);
                    o.start_b_ms = ms;
                    r.is_overlap_override = true;
                });
            }
        }

        let prev_btn = widgets::icon_chip(
            ui,
            v,
            "edit-transition-preview",
            overlap_box.min + vec2(12.0, 94.0),
            Icon::Play,
            t("Preview"),
            v.app.online,
        );
        v.mark(ui, "edit-transition-preview", prev_btn.rect);
        if prev_btn.clicked {
            let start_ms = (ov.start_a_ms.max(0) as u64).saturating_sub(3_000);
            v.act(Action::Player(Command::PlayContext {
                uri: playlist_uri.clone(),
                start: Some(StartAt::Uid(uid_a.clone())),
                shuffle: None,
            }));
            v.act(Action::Player(Command::SeekTo(start_ms)));
        }

        // Beatmatching toggle row (`min-height: 51px`).
        ui.space(8.0);
        let can_beatmatch = v.local.edit_transition.has_known_tempo();
        let bm_row = ui.allocate(vec2(ui.available_width(), 51.0)).shrink2(vec2(pad, 0.0));
        ui.painter().fill(bm_row, Corner::Circular(*radius::PANEL), RAISED.base);
        let bm_label = if can_beatmatch { t("Beatmatching") } else { t("Beatmatch unavailable") };
        let bm_color = if can_beatmatch { DARK.text } else { DARK.subdued };
        v.write(ui, bm_row.min + vec2(12.0, 15.0), bm_label, Text::SmallBold, bm_color);
        let bm_on = can_beatmatch && v.local.edit_transition.recipe.overlap.as_ref().is_some_and(|o| o.is_beatmatched);
        let toggle_pos = vec2(bm_row.max.x - 12.0, bm_row.center().y);
        v.mark(ui, "beatmatching-toggle", rect(toggle_pos.x - 28.0, toggle_pos.y - 8.0, 28.0, 16.0));
        let toggled =
            ui.add_enabled(can_beatmatch, |ui| widgets::toggle(ui, v, "beatmatching-toggle", toggle_pos, bm_on));
        if toggled && can_beatmatch {
            v.local.edit_transition.toggle_beatmatch();
        }

        // Bar length selector (shown only when tempo is known for both tracks).
        if can_beatmatch {
            ui.space(12.0);
            let hdr = ui.allocate(vec2(ui.available_width(), 22.0));
            v.write(ui, hdr.min + vec2(pad, 0.0), t("Length"), Text::MarginalBold, DARK.subdued);
            let current_bars = v.local.edit_transition.recipe.overlap.as_ref().and_then(|o| o.duration_bars);
            let mut bx = pad;
            let mut row_area = ui.allocate(vec2(ui.available_width(), 34.0));
            // One that is longer than allowed is shown only while it is the one that was chosen, on the phone for example.
            let draft = &v.local.edit_transition;
            let fits = |bars: &Option<i32>| *bars == current_bars || bars.is_none_or(|b| draft.bars_ms(b).is_some());
            let choices: Vec<_> = BAR_CHOICES.into_iter().filter(fits).collect();
            for bars in choices {
                let label = match bars {
                    None => t("None").to_owned(),
                    Some(n) => count("{0} bar", "{0} bars", n.unsigned_abs().into()),
                };
                let w = (v.text(ui, &label, Text::SmallBold).size.x + 20.0).round();
                if bx + w > pad + content_w && bx > pad {
                    bx = pad;
                    row_area = ui.allocate(vec2(ui.available_width(), 34.0));
                }
                let r = rect(row_area.min.x + bx, row_area.min.y + 2.0, w, 28.0);
                let active = current_bars == bars;
                let mark_name = match bars {
                    None => "bars:None".to_owned(),
                    Some(n) => format!("bars:{n}"),
                };
                if draw_choice_pill(ui, v, &mark_name, r, &label, active) {
                    v.local.edit_transition.set_bars(bars);
                }
                bx += w + 6.0;
            }
        }

        // Presets strip.
        ui.space(12.0);
        let phdr = ui.allocate(vec2(ui.available_width(), 22.0));
        v.write(ui, phdr.min + vec2(pad, 0.0), t("Presets"), Text::MarginalBold, DARK.subdued);
        let kind = v.local.edit_transition.recipe.kind();
        let mut px = pad;
        let mut prow = ui.allocate(vec2(ui.available_width(), 36.0));
        for preset in PRESET_CHOICES {
            let label = preset.map_or("Auto", TransitionPreset::label);
            let w = (v.text(ui, t(label), Text::SmallBold).size.x + 22.0).round();
            if px + w > pad + content_w && px > pad {
                px = pad;
                prow = ui.allocate(vec2(ui.available_width(), 36.0));
            }
            let r = rect(prow.min.x + px, prow.min.y + 2.0, w, 30.0);
            let active = match preset {
                None => kind == TransitionKind::Auto,
                Some(p) => kind == TransitionKind::Preset(p),
            };
            let mark_name = format!("preset:{label}");
            if draw_choice_pill(ui, v, &mark_name, r, t(label), active) {
                let stored = PlaylistItemMix { transition: None, ..item_a.mix.clone() };
                let auto = PlaylistItem { mix: stored, ..item_a.clone() };
                match preset {
                    None => {
                        let auto = played(v.app, &auto, item_b);
                        v.local.edit_transition.select_auto(auto);
                    }
                    Some(id) => v.local.edit_transition.select_preset(id),
                }
            }
            px += w + 6.0;
        }

        // Ingredients tiles (`height: 51px`, opening a popup picker menu on click per `33069`).
        ui.space(12.0);
        let ihdr = ui.allocate(vec2(ui.available_width(), 22.0));
        v.write(ui, ihdr.min + vec2(pad, 0.0), t("Ingredients"), Text::MarginalBold, DARK.subdued);

        let cur_preset = v.local.edit_transition.recipe.preset.clone().unwrap_or_default();
        let has_bpm_a =
            v.local.edit_transition.recipe.overlap.as_ref().is_some_and(|o| o.bpm_a.is_finite() && o.bpm_a > 0.0);
        let toggle_menu = |v: &mut View, kind: IngredientKind, r: &Response| {
            let already = v.local.edit_transition.ingredient_menu.as_ref().is_some_and(|(k, ..)| *k == kind);
            v.local.edit_transition.ingredient_menu =
                if already { None } else { Some((kind, vec2(r.rect.min.x, r.rect.max.y + 4.0), Some(r.id))) };
            v.local.menu = None;
        };
        let vol = cur_preset.volume_style_override.unwrap_or(VolumeStyle::None);
        let vol_r = draw_ingredient_tile(ui, v, pad, "ingredient-volume", t("Volume"), t(vol.label()));
        if vol_r.clicked {
            toggle_menu(v, IngredientKind::Volume, &vol_r);
        }
        let eq = cur_preset.eq_style_override.unwrap_or(EqStyle::None);
        let eq_r = draw_ingredient_tile(ui, v, pad, "ingredient-eq", t("EQ"), t(eq.label()));
        if eq_r.clicked {
            toggle_menu(v, IngredientKind::Eq, &eq_r);
        }
        let flt = cur_preset.filter_fx_style_override.unwrap_or(FilterFxStyle::None);
        let flt_r = draw_ingredient_tile(ui, v, pad, "ingredient-filter", t("Filters"), t(flt.label()));
        if flt_r.clicked {
            toggle_menu(v, IngredientKind::Filter, &flt_r);
        }
        let fx = cur_preset.fx_style_override.unwrap_or(FxEffectStyle::None);
        let fx_r = draw_ingredient_tile(ui, v, pad, "ingredient-effects", t("Effects"), t(fx.label()));
        if fx_r.clicked {
            toggle_menu(v, IngredientKind::Effects, &fx_r);
        }
        if has_bpm_a {
            let lp = cur_preset.looping_style_override.unwrap_or(LoopingStyle::None);
            let lp_r = draw_ingredient_tile(ui, v, pad, "ingredient-looping", t("Looping"), t(lp.label()));
            if lp_r.clicked {
                toggle_menu(v, IngredientKind::Looping, &lp_r);
            }
        }

        // Customise curve editor section.
        ui.space(12.0);
        let cust_row = ui.allocate(vec2(ui.available_width(), 34.0));
        let cust_label = t("Customise");
        let cust_w = (v.text(ui, cust_label, Text::SmallBold).size.x + 24.0).round();
        let cust_rect = rect(cust_row.min.x + pad, cust_row.min.y + 2.0, cust_w, 28.0);
        let customise_open = v.local.edit_transition.customise;
        if draw_choice_pill(ui, v, "customise-curves", cust_rect, cust_label, customise_open) {
            v.local.edit_transition.customise = !customise_open;
        }

        if v.local.edit_transition.customise {
            let lane = v.local.edit_transition.lane.unwrap_or(CurveLane::VolumeOut);
            let mut lx = pad;
            let mut lrow = ui.allocate(vec2(ui.available_width(), 32.0));
            for l in CurveLane::ALL {
                let w = (v.text(ui, t(l.label()), Text::Marginal).size.x + 16.0).round();
                if lx + w > pad + content_w && lx > pad {
                    lx = pad;
                    lrow = ui.allocate(vec2(ui.available_width(), 32.0));
                }
                let r = rect(lrow.min.x + lx, lrow.min.y + 2.0, w, 24.0);
                if draw_choice_pill(ui, v, &format!("curve-lane:{}", l.label()), r, t(l.label()), lane == l) {
                    v.local.edit_transition.lane = Some(l);
                }
                lx += w + 6.0;
            }

            // Shape presets (`Sine`, `Triangle`, `Ramp up`, `Ramp down`, `Square`).
            let mut sx = pad;
            let mut srow = ui.allocate(vec2(ui.available_width(), 32.0));
            for shape in CurveShape::ALL {
                let w = (v.text(ui, t(shape.label()), Text::Marginal).size.x + 16.0).round();
                if sx + w > pad + content_w && sx > pad {
                    sx = pad;
                    srow = ui.allocate(vec2(ui.available_width(), 32.0));
                }
                let r = rect(srow.min.x + sx, srow.min.y + 2.0, w, 24.0);
                if draw_choice_pill(ui, v, &format!("curve-shape:{}", shape.label()), r, t(shape.label()), false) {
                    v.local.edit_transition.set_curve_shape(lane, shape);
                }
                sx += w + 6.0;
            }

            // Interactive 2D curve canvas with point dragging, click-to-add, and right-click-to-delete (`33069`).
            let canvas_h = if v.local.edit_transition.expanded { 148.0 } else { 96.0 };
            let canvas = ui.allocate(vec2(ui.available_width(), canvas_h)).shrink2(vec2(pad, 4.0));
            ui.painter().fill(canvas, Corner::Circular(*radius::BASE), RAISED.base);
            let pts: Vec<TransitionCurvePoint> =
                v.local.edit_transition.recipe.preset.as_ref().map(|p| curve_vec(p, lane).to_vec()).unwrap_or_default();
            let to_screen = |pt: TransitionCurvePoint| {
                vec2(
                    canvas.min.x + 8.0 + pt.position.clamp(0., 1.) * (canvas.width() - 16.0).max(1.0),
                    canvas.max.y - 8.0 - pt.value.clamp(0., 1.) * (canvas.height() - 16.0).max(1.0),
                )
            };
            let from_screen = |pos: Vec2| -> (f32, f32) {
                (
                    ((pos.x - (canvas.min.x + 8.0)) / (canvas.width() - 16.0).max(1.0)).clamp(0.0, 1.0),
                    ((canvas.max.y - 8.0 - pos.y) / (canvas.height() - 16.0).max(1.0)).clamp(0.0, 1.0),
                )
            };
            let canvas_r = ui.interact(ui.make_id("curve-canvas"), canvas, Sense::Drag);
            v.mark(ui, "curve-canvas", canvas);
            if canvas_r.hovered || canvas_r.held {
                ui.ctx.cursor = Cursor::Pointer;
            }

            let hit_point = |pos: Vec2| -> Option<usize> {
                pts.iter()
                    .enumerate()
                    .map(|(i, pt)| (i, (to_screen(*pt) - pos).length()))
                    .filter(|(_, dist)| *dist <= 12.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            };

            if canvas_r.pressed {
                if let Some(pos) = ui.ctx.input.pointer {
                    if let Some(idx) = hit_point(pos) {
                        let before = v.local.edit_transition.recipe.clone();
                        v.local.edit_transition.dragging_point = Some((lane, idx, before));
                    }
                }
            }
            if canvas_r.held {
                let from = ui.ctx.input.press_origin;
                if let (Some((drag_lane, idx, before)), Some(pos)) =
                    (v.local.edit_transition.dragging_point.as_mut(), ui.ctx.input.pointer)
                {
                    // A click on a point is no drag. The hand is never quite still.
                    let moved = (pos - from).length() > 3.0 || v.local.edit_transition.recipe != *before;
                    if *drag_lane == lane && moved {
                        let (nx, ny) = from_screen(pos);
                        let p = v.local.edit_transition.recipe.preset.get_or_insert_with(TransitionPresetData::default);
                        p.has_curve_overrides = true;
                        p.clear_raw_curve(lane.curve_field());
                        let vec = curve_vec_mut(p, lane);
                        if *idx < vec.len() {
                            let min_x = if *idx > 0 { vec[*idx - 1].position } else { 0.0 };
                            let max_x = if *idx + 1 < vec.len() { vec[*idx + 1].position } else { 1.0 };
                            // The service may tell points in the wrong order or beyond the ends.
                            vec[*idx] = TransitionCurvePoint { position: nx.min(max_x).max(min_x), value: ny };
                        }
                    }
                }
            } else if let Some((_, _, before)) = v.local.edit_transition.dragging_point.take() {
                if v.local.edit_transition.recipe != before {
                    v.local.edit_transition.undo.push(before);
                    v.local.edit_transition.redo.clear();
                }
            }

            if canvas_r.secondary_clicked {
                if let Some(pos) = ui.ctx.input.pointer {
                    if let Some(idx) = hit_point(pos) {
                        if pts.len() > 2 {
                            v.local.edit_transition.edit(|r| {
                                let p = r.preset.get_or_insert_with(TransitionPresetData::default);
                                p.has_curve_overrides = true;
                                p.clear_raw_curve(lane.curve_field());
                                let vec = curve_vec_mut(p, lane);
                                if idx < vec.len() && vec.len() > 2 {
                                    vec.remove(idx);
                                }
                            });
                        }
                    }
                }
            } else if canvas_r.clicked && v.local.edit_transition.dragging_point.is_none() {
                if let Some(pos) = ui.ctx.input.pointer {
                    if hit_point(pos).is_none() {
                        let (position, value) = from_screen(pos);
                        v.local.edit_transition.add_point(lane, TransitionCurvePoint { position, value });
                    }
                }
            }

            let drawn_pts: Vec<TransitionCurvePoint> =
                v.local.edit_transition.recipe.preset.as_ref().map(|p| curve_vec(p, lane).to_vec()).unwrap_or_default();
            for seg in drawn_pts.windows(2) {
                ui.painter().line(to_screen(seg[0]), to_screen(seg[1]), 2.0, *GREEN);
            }
            for (idx, pt) in drawn_pts.iter().enumerate() {
                let c = to_screen(*pt);
                let handle = Rect::from_center_size(c, Vec2::splat(10.0));
                let active =
                    v.local.edit_transition.dragging_point.as_ref().is_some_and(|(dl, i, _)| *dl == lane && *i == idx);
                ui.painter().fill(handle, Corner::Circular(5.0), if active { *GREEN } else { DARK.text });
                v.mark(ui, format!("curve-point:{idx}"), handle);
            }
        }
        ui.space(24.0);
    });
}

/// Draws the open ingredient picker popup menu on `Order::Popup` (`33069`).
/// The phone has styles that are not offered here. One of them stands on top while it is chosen.
fn with_chosen<T: Copy + PartialEq>(menu: &[T], chosen: Option<T>, none: T) -> (Vec<T>, usize) {
    let chosen = chosen.unwrap_or(none);
    match menu.iter().position(|s| *s == chosen) {
        Some(i) => (menu.to_vec(), i),
        None => (std::iter::once(chosen).chain(menu.iter().copied()).collect(), 0),
    }
}

pub(crate) fn popup(ctx: &mut Context, v: &mut View) {
    let Some((kind, anchor, opener)) = v.local.edit_transition.ingredient_menu else { return };
    if v.app.panels.right_panel.open() != Some(gravify_state::RightPanel::EditTransition) {
        v.local.edit_transition.ingredient_menu = None;
        return;
    }
    let has_bpm_a =
        v.local.edit_transition.recipe.overlap.as_ref().is_some_and(|o| o.bpm_a.is_finite() && o.bpm_a > 0.0);
    let cur = v.local.edit_transition.recipe.preset.clone().unwrap_or_default();

    enum Choice {
        Volume(VolumeStyle),
        Eq(EqStyle),
        Filter(FilterFxStyle),
        Effects(FxEffectStyle),
        Looping(LoopingStyle),
    }
    impl Choice {
        fn label(&self) -> &'static str {
            match self {
                Self::Volume(s) => s.label(),
                Self::Eq(s) => s.label(),
                Self::Filter(s) => s.label(),
                Self::Effects(s) => s.label(),
                Self::Looping(s) => s.label(),
            }
        }
    }

    fn list<T>((styles, at): (Vec<T>, usize), choice: fn(T) -> Choice) -> (Vec<Choice>, usize) {
        (styles.into_iter().map(choice).collect(), at)
    }
    let (items, selected_idx) = match kind {
        IngredientKind::Volume => {
            let styles = with_chosen(&VolumeStyle::SUPPORTED_MENU, cur.volume_style_override, VolumeStyle::None);
            list(styles, Choice::Volume)
        }
        IngredientKind::Eq => list(with_chosen(&EqStyle::MENU, cur.eq_style_override, EqStyle::None), Choice::Eq),
        IngredientKind::Filter => {
            let styles = with_chosen(&FilterFxStyle::MENU, cur.filter_fx_style_override, FilterFxStyle::None);
            list(styles, Choice::Filter)
        }
        IngredientKind::Effects => {
            let menu: &[FxEffectStyle] =
                if has_bpm_a { &FxEffectStyle::MENU } else { &FxEffectStyle::SUPPORTED_NO_BPM };
            list(with_chosen(menu, cur.fx_style_override, FxEffectStyle::None), Choice::Effects)
        }
        IngredientKind::Looping => {
            let styles = with_chosen(&LoopingStyle::MENU, cur.looping_style_override, LoopingStyle::None);
            list(styles, Choice::Looping)
        }
    };

    let id = Id::new("ingredient popup menu");
    let screen = ctx.screen;
    let layer = ctx.layer(id, Order::Popup);
    let mut ui = Ui::new(ctx, layer, id, screen);
    let row_h = 32.0;
    let width = 248.0;
    let height = (items.len() as f32 * row_h + 12.0).min((screen.height() - 32.0).max(80.0));
    let area = widgets::menu::placement::root(anchor, vec2(width, height), screen);
    let outside = ui.interact(id.with("outside"), screen, Sense::Click);
    widgets::menu::surface(&mut ui, v, area, Some(area));

    let mut chosen = None;
    for (n, opt) in items.iter().enumerate() {
        let row = rect(area.min.x + 6.0, area.min.y + 6.0 + n as f32 * row_h, width - 12.0, row_h);
        if row.max.y > area.max.y - 4.0 {
            break;
        }
        let r = ui.interact(id.with(n), row, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
            ui.painter().fill(row, Corner::Circular(*radius::CARD), RAISED.highlight);
        }
        let active = n == selected_idx;
        let label = opt.label();
        let text = v.fit(&mut ui, t(label), Text::Small, (row.width() - 36.0).max(20.0));
        ui.painter().text(
            vec2(row.min.x + 12.0, row.center().y - text.size.y / 2.0),
            &text,
            if active { *GREEN } else { DARK.text },
        );
        if active {
            ui.painter().icon(vec2(row.max.x - 16.0, row.center().y), 14.0, Icon::Check, *GREEN);
        }
        v.mark(&ui, format!("ingredient-option:{label}"), row);
        if r.clicked {
            chosen = Some(n);
        }
    }

    if let Some(n) = chosen {
        match items[n] {
            Choice::Volume(next) => v.local.edit_transition.edit(|r| {
                r.preset.get_or_insert_with(TransitionPresetData::default).volume_style_override = Some(next);
            }),
            Choice::Eq(next) => v.local.edit_transition.edit(|r| {
                r.preset.get_or_insert_with(TransitionPresetData::default).eq_style_override = Some(next);
            }),
            Choice::Filter(next) => v.local.edit_transition.edit(|r| {
                r.preset.get_or_insert_with(TransitionPresetData::default).filter_fx_style_override = Some(next);
            }),
            Choice::Effects(next) => v.local.edit_transition.edit(|r| {
                let p = r.preset.get_or_insert_with(TransitionPresetData::default);
                p.clear_fx_raw();
                p.fx_style_override = Some(next);
            }),
            Choice::Looping(next) => v.local.edit_transition.edit(|r| {
                let p = r.preset.get_or_insert_with(TransitionPresetData::default);
                p.clear_looping_raw();
                p.looping_style_override = Some(next);
            }),
        }
        v.local.edit_transition.ingredient_menu = None;
        ui.ctx.request_repaint();
        return;
    }

    let escape = ui.ctx.input.take_key(rust_glass::input::Key::Escape);
    if outside.clicked || escape || v.local.menu.is_some() {
        v.local.edit_transition.ingredient_menu = None;
        widgets::popup::give_back(ui.ctx, opener, escape);
        ui.ctx.request_repaint();
    }
}

fn draw_choice_pill(ui: &mut Ui, v: &mut View, mark: &str, area: Rect, label: &str, active: bool) -> bool {
    let id = ui.make_id(mark);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let (bg, fg) = if active {
        (LIGHT.base, LIGHT.text)
    } else if r.held {
        (TINTED.press, DARK.text)
    } else if r.hovered {
        (TINTED.highlight, DARK.text)
    } else {
        (TINTED.base, DARK.text)
    };
    let corner = Corner::Circular(area.height() / 2.0);
    ui.painter().fill(area, corner, bg);
    let text = v.text(ui, label, Text::SmallBold);
    ui.painter().text_centered(area, &text, fg, 1.0);
    ui.focus_ring(id, area, area.height() / 2.0);
    v.mark(ui, mark, area);
    r.clicked
}

fn draw_ingredient_tile(ui: &mut Ui, v: &mut View, pad: f32, mark: &str, title: &str, value: &str) -> Response {
    let tile = ui.allocate(vec2(ui.available_width(), 57.0)).shrink2(vec2(pad, 3.0));
    let id = ui.make_id(mark);
    ui.focusable(id);
    let r = ui.interact(id, tile, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let bg = if r.held {
        TINTED.press
    } else if r.hovered {
        RAISED.highlight
    } else {
        RAISED.base
    };
    ui.painter().fill(tile, Corner::Circular(*radius::BASE), bg);
    v.write(ui, tile.min + vec2(12.0, 7.0), title, Text::Marginal, DARK.subdued);
    let val_color = if value == t("None") { DARK.subdued.alpha(DISABLED + 0.3) } else { DARK.text };
    let val = v.fit(ui, value, Text::SmallBold, (tile.width() - 40.0).max(40.0));
    ui.painter().text(tile.min + vec2(12.0, 26.0), &val, val_color);
    ui.painter().icon(vec2(tile.max.x - 18.0, tile.center().y), 14.0, Icon::ChevronRight, DARK.subdued);
    ui.focus_ring(id, tile, *radius::BASE);
    v.mark(ui, mark, tile);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_row(uid: usize, says: bool) -> PlaylistItem {
        let artist = gravify_model::ArtistRef { uri: Uri::artist("one"), name: "Mira".into() };
        let song = gravify_model::Track {
            uri: Uri::track(&format!("{uid:022}")),
            name: if says { "Harbour".into() } else { "".into() },
            artists: [artist].into(),
            duration_ms: u64::from(says),
            ..Default::default()
        };
        let content = gravify_model::PlaylistItemContent::Track(Box::new(song));
        PlaylistItem { uid: uid.to_string().into(), added_at: None, added_by: None, content, mix: Default::default() }
    }

    /// Against the rows on screen written down one after the other, also with rows twice and pages that are missing.
    #[test]
    fn a_pair_is_found_with_its_neighbours() {
        let mut state = 5u64;
        let mut below = |n: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % n
        };
        let (mut found, mut lost) = (0, 0);
        for _ in 0..400 {
            let total = below(40);
            let mut rows = Rows::new(total, 5);
            for page in (0..total).step_by(5).filter(|_| below(4) > 0).collect::<Vec<_>>() {
                let some = (page..total.min(page + 5)).map(|_| a_row(below(12), below(4) > 0)).collect();
                rows.arrived(page, total, some);
            }
            let shown: Vec<_> = rows.loaded().filter(|(_, row)| !row.withheld()).collect();
            for (a, b) in (0..12).flat_map(|a| (0..12).map(move |b| (a, b))) {
                let (a, b): (Arc<str>, Arc<str>) = (a.to_string().into(), b.to_string().into());
                let at = shown.windows(2).position(|w| w[0].1.uid == a && w[1].1.uid == b);
                let place = |i: usize| shown.get(i).map(|(at, _)| *at);
                let expected = at.map(|i| {
                    (i.checked_sub(1).and_then(place), [place(i).unwrap(), place(i + 1).unwrap()], place(i + 2))
                });
                let pair = Pair::find(&rows, &a, &b);
                assert_eq!(pair.places, expected);
                assert!(pair.is_of(&rows, &a, &b));
                *(if at.is_some() { &mut found } else { &mut lost }) += 1;
            }
        }
        assert!(found > 1000 && lost > 1000, "{found} found, {lost} not");
    }

    #[test]
    fn a_pair_is_looked_for_again_in_another_list() {
        let mut rows = Rows::new(4, 2);
        rows.arrived(0, 4, vec![a_row(0, true), a_row(1, true)]);
        let [a, b, c]: [Arc<str>; 3] = ["0", "1", "2"].map(Into::into);
        let pair = Pair::find(&rows, &a, &b);
        assert_eq!(pair.places, Some((None, [0, 1], None)));
        assert!(!pair.is_of(&rows, &b, &c));
        rows.arrived(2, 4, vec![a_row(2, false), a_row(3, true)]);
        assert!(!pair.is_of(&rows, &a, &b), "there is a next row now");
        assert_eq!(Pair::find(&rows, &a, &b).places, Some((None, [0, 1], Some(3))));
        let gone = Pair::find(&rows, &b, &c);
        assert_eq!((gone.places, gone.is_of(&rows, &b, &c)), (None, true), "not there is an answer too");
    }

    #[test]
    fn draft_tracks_dirty_undo_redo_presets_bars_and_curve_shapes() {
        let mut d = Draft::default();
        let initial = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 150_000,
                start_b_ms: 0,
                duration_ms: 15_000,
                duration_bars: Some(8),
                is_beatmatched: true,
                bpm_a: 120.0,
                bpm_b: 120.0,
                ..Default::default()
            }),
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleFade, ..Default::default() }),
            ..Default::default()
        };
        d.limit([200_000, 180_000]);
        d.load(Uri::playlist("p1"), "a".into(), "b".into(), initial.clone());
        assert!(!d.is_dirty());

        // Select Rise preset -> dirty, undo restores clean.
        d.select_preset(TransitionPreset::BassSwap);
        assert!(d.is_dirty());
        assert_eq!(d.recipe.kind(), TransitionKind::Preset(TransitionPreset::BassSwap));
        d.undo();
        assert!(!d.is_dirty());
        d.redo();
        assert!(d.is_dirty());

        // Bar length updates duration_ms from bpm_a (120 BPM => 2000 ms/bar => 4 bars = 8000 ms).
        d.set_bars(Some(4));
        assert_eq!(d.recipe.overlap.as_ref().unwrap().duration_bars, Some(4));
        assert_eq!(d.recipe.overlap.as_ref().unwrap().duration_ms, 8_000);

        // Curve shape populates points and flips has_curve_overrides -> Custom.
        d.set_curve_shape(CurveLane::VolumeOut, CurveShape::Sine);
        assert_eq!(d.recipe.kind(), TransitionKind::Custom);
        assert_eq!(d.recipe.preset.as_ref().unwrap().volume_out_curve.len(), 7);
    }

    #[test]
    fn a_mix_takes_no_more_than_a_fifth_of_the_shorter_song() {
        let overlap = TransitionOverlap { duration_ms: 50_000, bpm_a: 120., bpm_b: 120., ..Default::default() };
        let recipe = TransitionRecipe { overlap: Some(overlap), ..Default::default() };
        let mut d = Draft::default();
        d.limit([240_000, 90_000]);
        d.load(Uri::playlist("p"), "a".into(), "b".into(), recipe);
        assert_eq!(
            d.recipe.overlap.as_ref().unwrap().duration_ms,
            50_000,
            "what the phone chose stays until it is changed"
        );
        // A bar takes 2 s and the shorter song allows 18 s.
        assert_eq!([4, 8, 16].map(|b| d.bars_ms(b)), [Some(8_000), Some(16_000), None]);
        d.set_bars(Some(16));
        assert!(!d.is_dirty());
        d.set_bars(Some(8));
        assert_eq!(d.recipe.overlap.as_ref().unwrap().duration_ms, 16_000);
        d.limit([500_000, 30_000]);
        d.select_preset(TransitionPreset::None);
        d.select_preset(TransitionPreset::SimpleFade);
        assert_eq!(d.recipe.overlap.as_ref().unwrap().duration_ms, 6_000);
        let mut auto = d.recipe.clone();
        auto.ours = true;
        auto.overlap.as_mut().unwrap().duration_ms = 17_000;
        d.select_auto(auto.clone());
        d.limit([500_000, 30_000]);
        assert_eq!(d.recipe, auto, "what gravify chooses is not cut");
        d.limit([500_000, 500_000]);
        assert_eq!(d.longest, MAX_TRANSITION_MS);
    }

    #[test]
    fn a_style_of_the_phone_is_shown_as_itself_and_not_as_none() {
        let menu = VolumeStyle::SUPPORTED_MENU;
        let (styles, at) = with_chosen(&menu, Some(VolumeStyle::Switcheroo), VolumeStyle::None);
        assert_eq!((styles[at], styles.len()), (VolumeStyle::Switcheroo, menu.len() + 1));
        for (chosen, seen) in [(None, VolumeStyle::None), (Some(VolumeStyle::Cut), VolumeStyle::Cut)] {
            let (styles, at) = with_chosen(&menu, chosen, VolumeStyle::None);
            assert_eq!((styles[at], styles.len()), (seen, menu.len()));
        }
    }

    /// A transition from the phone may have bars but no tempo. Editing something else must not take them away.
    #[test]
    fn saving_keeps_what_the_user_did_not_touch_and_leaves_a_clean_draft() {
        let phone = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                duration_ms: 12_000,
                duration_bars: Some(8),
                is_beatmatched: true,
                speed_b: Some(1.02),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (list, mut d) = (Uri::playlist("p1"), Draft::default());
        d.load(list.clone(), "a".into(), "b".into(), phone.clone());
        d.set_curve_shape(CurveLane::VolumeOut, CurveShape::Triangle);
        assert_eq!(d.recipe.overlap, phone.overlap);
        // The tempo arrives while it is being saved.
        d.saving = Some((list.clone(), "a".into(), d.recipe.clone()));
        d.sync_audio_tempo(Some(120.0), Some(122.0));
        d.finish_save(&list, "a", true);
        assert!(!d.is_dirty());
    }

    /// A bent curve from the phone has more points here than can be set by hand. A click beside them must not rewrite it.
    #[test]
    fn a_click_on_a_full_curve_leaves_it_as_it_came() {
        let points: Vec<_> =
            (0..13).map(|i| i as f32 / 12.0).map(|x| TransitionCurvePoint { position: x, value: 1.0 - x }).collect();
        let preset = TransitionPresetData {
            has_curve_overrides: true,
            volume_out_curve: points.clone(),
            raw_curve_lanes: vec![(6, vec![1, 2, 3])],
            ..Default::default()
        };
        let mut d = Draft::default();
        let phone = TransitionRecipe { preset: Some(preset), ..Default::default() };
        d.load(Uri::playlist("p1"), "a".into(), "b".into(), phone);
        d.add_point(CurveLane::VolumeOut, points[3]);
        assert!(!d.is_dirty());
        d.add_point(CurveLane::VolumeIn, points[3]);
        assert_eq!(d.recipe.preset.as_ref().unwrap().volume_in_curve, [points[3]]);
    }

    /// The panel opens with what the player makes of the pair, and shows neither a tempo nor bars that nobody knows.
    #[test]
    fn auto_opens_with_what_is_played_and_makes_nothing_up() {
        let item = |id: &str| PlaylistItem {
            uid: id.into(),
            added_at: None,
            added_by: None,
            content: gravify_model::PlaylistItemContent::Track(Box::new(gravify_model::Track {
                uri: Uri::track(id),
                name: id.into(),
                duration_ms: 180_000,
                ..Default::default()
            })),
            mix: PlaylistItemMix { decorated: true, ..Default::default() },
        };
        let (a, b) = (item("a"), item("b"));
        let app = gravify_state::App::new(1440, &gravify_state::SavedPanels::default());
        let initial = played(&app, &a, &b);
        assert_eq!(initial.kind(), TransitionKind::Auto);
        let row = |i| widgets::Song::from(i);
        assert_eq!(row(&a).transition(&row(&b), &app).as_ref(), Some(&initial), "the row says the same");

        let nothing_made_up = |r: &TransitionRecipe| {
            let o = r.overlap.as_ref().unwrap();
            assert_eq!((o.bpm_a, o.bpm_b, o.is_beatmatched, o.duration_bars), (0.0, 0.0, false, None));
        };
        nothing_made_up(&initial);
        let mut d = Draft::default();
        d.load(Uri::playlist("p1"), "a".into(), "b".into(), initial.clone());
        assert!(!d.has_known_tempo());
        d.toggle_beatmatch();
        d.limit([200_000, 180_000]);
        d.set_bars(Some(8));
        nothing_made_up(&d.recipe);
        assert!(!d.is_dirty());

        // Whoever changes something of it has made it their own, and taking that back makes it "Auto" again.
        d.edit(|r| r.preset.as_mut().unwrap().eq_style_override = Some(EqStyle::EqSwap));
        assert_eq!(d.recipe.kind(), TransitionKind::Custom);
        d.undo();
        assert_eq!(d.recipe, initial);
        d.select_preset(TransitionPreset::SimpleCut);
        assert_eq!(d.recipe.kind(), TransitionKind::Preset(TransitionPreset::SimpleCut));

        // "Auto" stays "Auto" when it is pressed again after the tempo has arrived and made another one of it.
        d.select_auto(initial.clone());
        let mut later = initial.clone();
        later.overlap.as_mut().unwrap().bpm_a = 120.0;
        d.select_auto(later.clone());
        assert_eq!((d.recipe.kind(), &d.recipe), (TransitionKind::Auto, &later));
        d.undo();
        assert_eq!(d.recipe, initial);
    }

    /// Taking back what was made by hand stores nothing in its place, also between two songs of an album, and a copy of
    /// the list says "Auto" there as well. The mark that a recipe is ours is not stored with it.
    #[test]
    fn auto_is_stored_as_auto() {
        let sides = |uri: &'static str| Uri::track(uri);
        let (a, b, mix) = (sides("a"), sides("b"), PlaylistItemMix::default());
        let album = Uri::album("x");
        let auto = |number| {
            let side = |uri, number| Side {
                uri,
                uid: "",
                long_ms: 200_000,
                mix: &mix,
                audio: None,
                tune: Default::default(),
                album: Some((&album, 1, number)),
            };
            gravify_model::auto_mix(&side(&a, 1), &side(&b, number), 0).unwrap()
        };
        let stored = |recipe: TransitionRecipe| TransitionRecipe { ours: false, ..recipe };
        let (mixed, gapless) = (auto(7), auto(2));
        assert!(mixed.is_auto() && gapless.is_auto());
        assert_eq!(gapless.kind(), TransitionKind::Preset(TransitionPreset::None), "the row says that there is none");
        assert_eq!(stored(for_a_copy(mixed.clone())).kind(), TransitionKind::Auto);
        assert_eq!(for_a_copy(mixed.clone()).overlap, mixed.overlap);
        let cut = TransitionRecipe {
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleCut, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        assert!(!cut.is_auto());
        assert_eq!(for_a_copy(cut.clone()), cut, "what somebody chose goes along as it is");
    }

    /// With everything known the player, the row, its marks on the waveform and the panel have the same transition.
    #[test]
    fn the_player_the_row_and_the_panel_agree() {
        use gravify_state::{Answer, Event, Query};
        use std::sync::Arc;
        let list = Uri::playlist("p");
        let mix = PlaylistItemMix { decorated: true, ..Default::default() };
        let item = |id: &str| PlaylistItem {
            uid: format!("u-{id}").into(),
            added_at: None,
            added_by: None,
            content: gravify_model::PlaylistItemContent::Track(Box::new(gravify_model::Track {
                uri: Uri::track(id),
                duration_ms: 200_000,
                ..Default::default()
            })),
            mix: mix.clone(),
        };
        let (a, b) = (item("a"), item("b"));
        let mut app = gravify_state::App::new(1440, &gravify_state::SavedPanels::default());
        let playing = gravify_state::player::Playing {
            item: a.content.clone(),
            uid: a.uid.clone(),
            kind: gravify_state::PlayingKind::Audio,
        };
        let next = gravify_state::QueueRow {
            queued_by: None,
            uid: b.uid.clone(),
            item: b.content.clone(),
            source: gravify_state::QueueSource::Context,
        };
        let lens = gravify_model::PlaylistLens {
            mix: gravify_model::PlaylistMix { mixed: true, ..Default::default() },
            items: [&a, &b].map(|i| (Some(i.uid.clone()), Some(i.content.uri().clone()), mix.clone())).into(),
        };
        let mut events = vec![
            Event::SignedIn,
            Event::Player(Box::new(gravify_state::Report {
                playing: Some(Arc::new(playing)),
                context: Some(gravify_state::player::Context { uri: list.clone(), name: "".into() }),
                is_playing: true,
                duration_ms: 200_000,
                speed: 1.0,
                ..Default::default()
            })),
            Event::Queue(gravify_state::Queue { upcoming: [next].into(), ..Default::default() }),
            Event::Answer(Query::Mix(list), Ok(Answer::Mix(Box::new(lens)))),
        ];
        for (item, bpm) in [(&a, 120.0), (&b, 122.0)] {
            let uri = item.content.uri().clone();
            // Drums from the first to the 190th second.
            let hit = |i: i32| {
                let t = f64::from(i) / 50.0;
                if t < 190.0 {
                    (20.0 + 90.0 * (-(t % (60.0 / bpm)) * 12.0).exp()) as i32
                } else {
                    0
                }
            };
            let lows: Vec<i32> = (0..10_000).map(hit).collect();
            let even = vec![1; lows.len()];
            let wave = gravify_model::ThreeBandWaveform {
                sample_window_ms: 20,
                mids: even.clone(),
                highs: even,
                lows,
                ..Default::default()
            };
            let info = gravify_model::TrackAudioInfo { bpm: Some(bpm), ..Default::default() };
            let songs: Arc<[Uri]> = [uri.clone()].into();
            events.push(Event::Answer(
                Query::TrackAudio(songs.clone()),
                Ok(Answer::TrackAudio(vec![(uri.clone(), info)])),
            ));
            events.push(Event::Answer(
                Query::TrackWaveforms(songs),
                Ok(Answer::TrackWaveforms(vec![(uri, wave.with_maxima())])),
            ));
        }
        for (i, event) in events.into_iter().enumerate() {
            app.handle(event, i as f64 * 0.01);
        }
        let pair = (a.content.uri().clone(), b.content.uri().clone());
        let heard = app.playing_playlist_mix().unwrap().2[&pair].clone();
        let o = heard.overlap.as_ref().unwrap();
        assert!(o.is_beatmatched && o.start_a_ms + o.duration_ms < 191_000, "{o:?}");
        assert_eq!(played(&app, &a, &b), heard, "the panel");
        let shown = widgets::Song::from(&a).transition(&widgets::Song::from(&b), &app);
        assert_eq!(shown.as_ref(), Some(&heard), "the row");
        let marks = widgets::tracks_mix::overlap_bounds(shown.as_ref(), 200_000, false).unwrap();
        let ends = [o.start_a_ms, o.start_a_ms + o.duration_ms].map(|ms| ms as f32 / 200_000.0);
        assert!((marks.0 - ends[0]).abs() < 1e-4 && (marks.1 - ends[1]).abs() < 1e-4, "{marks:?} {ends:?}");
    }
}
