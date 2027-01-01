//! The table of songs or episodes that playlists, albums, artists, search and Liked Songs share.
//! Behavior: `docs/spec/track-row.md`.

use super::tracks_mix::{self, TRANSITION_HEIGHT};
use super::{link, picture_tinted, Shape};
use crate::hover;
use crate::icons::Icon;
use crate::menus::Subject;
use crate::pages::music::WaitingMenu;
use crate::selection::{Caps, Mods, RowMenu, Selection};
use crate::theme::{radius, space, Text, DARK, ELEVATED, GREEN, OVER_MEDIA, RAISED};
use crate::view::View;
use crate::words::{clock, t, thousands};
use gravify_model::{
    AlbumRef, ArtistRef, Episode, ImageSet, PlaylistItem, PlaylistItemContent, PlaylistItemMix, RgbColor, Track,
    TransitionRecipe, Uri, UriKind,
};
use gravify_state::player::StartAt;
use gravify_state::{Action, Change, Command, Dialog, Failure, Message, Query};
use rust_glass::{input::Key, prelude::*};
use std::sync::Arc;

/// How strong everything in a row is that cannot be played, except for its buttons.
const UNPLAYABLE: f32 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Index,
    Title,
    Artist,
    Bpm,
    Key,
    Waveform,
    Album,
    AddedBy,
    AddedAt,
    Plays,
    Duration,
    /// A button that adds an offered song to the playlist.
    Add,
}

/// One row, borrowed from the store.
#[derive(Clone, Copy)]
pub struct Song<'a> {
    pub uri: &'a Uri,
    /// Tells rows with the same song apart, where the list has such ids.
    pub uid: Option<&'a Arc<str>>,
    pub title: &'a str,
    pub artists: &'a [ArtistRef],
    /// Stands in the place of the artists when there are none.
    pub by: &'a str,
    pub album: Option<&'a AlbumRef>,
    /// Disc and number on the album.
    pub place: (u32, u32),
    pub images: &'a ImageSet,
    pub color: Option<RgbColor>,
    pub added_by: Option<&'a gravify_model::PlaylistMember>,
    pub added_at: Option<&'a str>,
    pub plays: Option<u64>,
    pub duration_ms: u64,
    pub explicit: bool,
    /// The song has a music video.
    pub video: bool,
    pub playable: bool,
    pub show: Option<&'a Uri>,
    pub chapter: bool,
    pub locked: bool,
    pub explicit_disabled: bool,
    pub has_video: bool,
    pub mix: Option<&'a PlaylistItemMix>,
}

impl<'a> Song<'a> {
    /// What is played between this row and the next one. `None` where the list is not mixed.
    pub(crate) fn transition(&self, next: &Song, app: &gravify_state::App) -> Option<TransitionRecipe> {
        fn side<'a>(s: &Song<'a>) -> Option<gravify_model::Side<'a>> {
            Some(gravify_model::Side {
                uri: s.uri,
                uid: s.uid.map_or("", |u| u),
                long_ms: s.duration_ms,
                mix: s.mix.filter(|m| m.decorated)?,
                audio: None,
                tune: Default::default(),
                album: s.album.map(|a| (&a.uri, s.place.0, s.place.1)),
            })
        }
        app.transition(side(self)?, side(next)?)
    }
}

impl<'a> From<&'a Track> for Song<'a> {
    fn from(s: &'a Track) -> Self {
        Self {
            uri: &s.uri,
            uid: None,
            title: &s.name,
            artists: &s.artists,
            by: "",
            album: s.album.as_ref(),
            place: (s.disc_number, s.track_number),
            images: &s.images,
            color: s.color,
            added_by: None,
            added_at: s.added_at.as_deref(),
            plays: s.playcount,
            duration_ms: s.duration_ms,
            explicit: s.explicit,
            video: s.has_video,
            playable: s.playable,
            show: None,
            chapter: false,
            locked: false,
            explicit_disabled: s.explicit_disabled,
            has_video: s.has_video,
            mix: None,
        }
    }
}

impl<'a> From<&'a Episode> for Song<'a> {
    fn from(e: &'a Episode) -> Self {
        Self {
            uri: &e.uri,
            uid: None,
            title: &e.name,
            artists: &[],
            by: &e.show_name,
            album: None,
            place: (0, 0),
            images: &e.images,
            color: e.color,
            added_by: None,
            added_at: None,
            plays: None,
            duration_ms: e.duration_ms,
            explicit: e.explicit,
            video: false,
            playable: e.playable,
            show: e.show_uri.as_ref(),
            chapter: e.is_chapter,
            locked: e.locked,
            explicit_disabled: false,
            has_video: false,
            mix: None,
        }
    }
}

impl<'a> From<&'a PlaylistItem> for Song<'a> {
    fn from(i: &'a PlaylistItem) -> Self {
        let song = match &i.content {
            PlaylistItemContent::Track(s) => Song::from(&**s),
            PlaylistItemContent::Episode(e) => Song::from(&**e),
        };
        Self {
            uid: Some(&i.uid),
            added_by: i.added_by.as_ref(),
            added_at: i.added_at.as_deref(),
            mix: Some(&i.mix),
            ..song
        }
    }
}

pub struct TrackList<'a> {
    /// What plays when a row is started, and what tells one list from another.
    pub context: &'a Uri,
    pub count: usize,
    pub columns: &'a [Column],
    /// Covers next to the titles.
    pub covers: bool,
    pub compact: bool,
    pub header: bool,
    /// Asked for with the visible rows. `None` when everything is there already.
    pub query: Option<Query>,
    pub caps: Caps,
    /// Set for songs that are offered for a playlist. They play one after another and belong to no context.
    pub offer: Option<&'a Arc<[Uri]>>,
}

const HEADER: f32 = 36.0;
/// Plays end 100 px after the start of their column, however wide it is.
const PLAYS: f32 = 100.0;
/// Width kept for a duration. It ends 29 px before the end of its column.
const LENGTH: f32 = 46.0;

/// Where each column starts and how wide it is.
fn places(columns: &[Column], area: Rect, header: bool) -> Vec<(Column, f32, f32)> {
    let width = area.width();
    let album = columns.contains(&Column::Plays);
    let shown: Vec<_> = columns
        .iter()
        .copied()
        .filter(|c| match c {
            Column::Artist | Column::Album | Column::Plays | Column::Bpm | Column::Key => width >= 550.,
            Column::AddedBy | Column::AddedAt | Column::Waveform => width >= 700.,
            _ => true,
        })
        .collect();
    let plays = album && shown.contains(&Column::Plays);
    // The popular songs of an artist stand without titles over their columns and keep a fixed end.
    let flexible_end = plays && header;
    let compact = shown.contains(&Column::Artist);
    let available = width - 32. - 16. * shown.len().saturating_sub(1) as f32;
    let middle = shown
        .iter()
        .filter(|c| matches!(c, Column::Album | Column::AddedBy | Column::AddedAt | Column::Artist))
        .count();
    let index = if shown.contains(&Column::Index) { 16. } else { 0. };
    let fluid = available - index >= (5. + 2. * middle as f32) * 120.;
    let share = |c: Column| match c {
        Column::Index => (16., 0.),
        Column::Duration if flexible_end => (0., 9. / 13.),
        Column::Duration if fluid && !plays => (0., 0.5),
        Column::Duration | Column::Add => (120., 0.),
        Column::Plays if compact => (120., 0.),
        Column::Bpm => (48., 0.25),
        Column::Key => (68., 0.35),
        Column::Waveform => (0., 1.2),
        Column::Title => (0., 2.),
        _ => (0., 1.),
    };
    let (fixed, parts) = shown.iter().map(|&c| share(c)).fold((0., 0.), |s, c| (s.0 + c.0, s.1 + c.1));
    let unit = (available - fixed).max(0.) / f32::max(parts, 1.);
    let mut x = area.min.x + 16.;
    shown
        .into_iter()
        .map(|c| {
            let (fixed, part) = share(c);
            let width = fixed + unit * part;
            let cell = (c, x, width);
            x += width + 16.;
            cell
        })
        .collect()
}

/// Distance from the outside of a framed table to its first song.
pub(crate) fn rows_start(width: f32) -> f32 {
    HEADER + space::content(width) - 6.
}

/// Draws the list into the scrolling page. Only visible rows are laid out. `of` returns `None` for rows that have not
/// arrived.
pub fn track_list<'a>(ui: &mut Ui, v: &mut View, list: &TrackList, of: impl Fn(usize) -> Option<Song<'a>>) {
    draw_list(ui, v, list, &[], false, of)
}

/// Draws a mixed playlist tracklist with 40 px transition rows between adjacent tracks (`29700`).
pub fn track_list_mixed<'a>(ui: &mut Ui, v: &mut View, list: &TrackList, of: impl Fn(usize) -> Option<Song<'a>>) {
    draw_list(ui, v, list, &[], true, of)
}

pub fn track_list_with_discs<'a>(
    ui: &mut Ui,
    v: &mut View,
    list: &TrackList,
    discs: &[usize],
    of: impl Fn(usize) -> Option<Song<'a>>,
) {
    draw_list(ui, v, list, discs, false, of)
}

fn draw_list<'a>(
    ui: &mut Ui,
    v: &mut View,
    list: &TrackList,
    discs: &[usize],
    transitions: bool,
    of: impl Fn(usize) -> Option<Song<'a>>,
) {
    let search = matches!(list.query, Some(Query::Search(..)));
    let width = ui.available_width();
    let side = if search { 1.0 } else { space::content(width) };
    let tall = crate::theme::row(if list.compact { 32.0 } else { 56.0 });
    let gap = if transitions && discs.is_empty() { TRANSITION_HEIGHT } else { 0.0 };
    let stride = tall + gap;
    let head = if search {
        (HEADER + space::content(ui.clip.width()) - 6.).floor()
    } else if list.header {
        rows_start(width)
    } else {
        1.
    };
    let line = if search { 0. } else { 1. };
    let rows_height = (list.count + discs.len()) as f32 * tall + list.count.saturating_sub(1) as f32 * gap;
    let frame = ui.allocate(vec2(width, head + rows_height + line)).shrink2(vec2(side, 0.0));
    v.mark(ui, if list.offer.is_some() { "recommended-list" } else { "track-list" }, frame);
    let all = frame.shrink2(vec2(line, 0.));
    let mut columns = places(list.columns, all, list.header);
    if list.header {
        resize_columns(v, &mut columns);
    }
    let pin = ui.clip.min.y + if search { 0. } else { 64. };
    let pinned = list.header
        && all.min.y < pin
        && all.max.y > pin + HEADER
        && matches!(
            v.app.page().route,
            gravify_state::Route::Search { .. }
                | gravify_state::Route::Playlist(_)
                | gravify_state::Route::LikedSongs
                | gravify_state::Route::Album(_)
                | gravify_state::Route::Prerelease(_)
        );
    if list.header && !pinned {
        header(ui, v, rect(all.min.x, all.min.y + 1., all.width(), HEADER), &columns);
    }

    let top = all.min.y + head;
    for (n, &i) in discs.iter().enumerate() {
        let row = rect(all.min.x, top + (i + n) as f32 * tall, all.width(), tall);
        if row.intersects(&ui.clip) {
            ui.painter().icon(vec2(row.min.x + 24., row.center().y), 16., Icon::Album, DARK.subdued);
            let label = crate::words::put("Disc {0}", &(n + 1).to_string());
            v.write(ui, vec2(row.min.x + 48., row.center().y - 11.), &label, Text::BodyBold, DARK.text);
            v.mark(ui, "album-disc", row);
        }
    }
    let index_at = |y: f32| {
        if gap > 0. {
            return (((y - top) / stride).max(0.) as usize).min(list.count);
        }
        let n = ((y - top) / tall).max(0.) as usize;
        n.saturating_sub(discs.iter().enumerate().filter(|(d, i)| **i + *d < n).count()).min(list.count)
    };
    let visible = index_at(ui.clip.min.y)..(index_at(ui.clip.max.y) + 1).min(list.count);
    v.local.music.row_focused = false;
    if visible.is_empty() || ui.clip.max.y < top {
        return;
    }
    // Velocity-aware scroll look-ahead: prefetch upcoming API pages and covers before rows scroll into view.
    let (before_px, after_px) = v.pictures.scroll_ahead(
        ui.make_id(("track-list-scroll", list.context.as_str())),
        v.scroll.top,
        ui.clip.height(),
        ui.ctx.time,
    );
    let before_rows = (before_px / stride.max(1.)).ceil() as usize;
    let after_rows = (after_px / stride.max(1.)).ceil() as usize;
    if let Some(query) = &list.query {
        // A page of a search has 20 rows, so this is one question more at most, and a third of a second at full speed.
        const ROWS_AHEAD: usize = 20;
        let want_start = visible.start.saturating_sub(before_rows.min(ROWS_AHEAD));
        let want_end = (visible.end + v.local.music.gaps.len() + after_rows.min(ROWS_AHEAD)).min(list.count);
        v.act(Action::WantRows(query.clone(), want_start..want_end));
    }
    if list.covers && !list.compact {
        let cover_size = Vec2::splat(40.0);
        let pre = visible.start.saturating_sub(before_rows)..visible.start;
        let post = visible.end..(visible.end + after_rows).min(list.count);
        for i in post.chain(pre) {
            if let Some(song) = of(i) {
                v.pictures.ahead(ui.ctx, song.images, cover_size);
            }
        }
    }

    if list.context.kind() == UriKind::Playlist {
        v.act(Action::Want(Query::Account));
    }
    let mut selection = v.local.selection.take().filter(|(of, _)| of == list.context).map(|(_, s)| s);
    let selection_now = selection.get_or_insert_with(|| Selection::new(list.count, list.caps));
    v.local.music.drag_refused &= ui.ctx.input.down && !ui.ctx.input.pressed;
    let row_top = |i: usize| {
        if gap > 0. {
            top + i as f32 * stride
        } else {
            top + (i + discs.partition_point(|s| *s <= i)) as f32 * tall
        }
    };
    // Resolve navigation once before painting. A newly focused row must not
    // consume the same key when it is visited later in this frame.
    if (ui.ctx.input.key(Key::Up) || ui.ctx.input.key(Key::Down) || ui.ctx.input.key(Key::Escape))
        && v.local.menu.is_none()
        && v.app.dialog.is_none()
    {
        if let Some(i) = visible.clone().find(|&i| ui.ctx.has_focus(ui.make_id(("row", list.context.as_str(), i)))) {
            if ui.ctx.input.take_key(Key::Escape) {
                selection_now.clear();
            }
            let mods = ui.ctx.input.modifiers;
            if !mods.command && !mods.alt {
                let down = ui.ctx.input.key(Key::Down);
                if down || ui.ctx.input.key(Key::Up) {
                    let next = selection_now.arrow(i, down, mods.shift);
                    let selected = ui.make_id(("row", list.context.as_str(), next));
                    ui.ctx.input.take_key(if down { Key::Down } else { Key::Up });
                    ui.ctx.focus_with_keys(selected);
                    v.local.music.focus = Some(next);
                    let low = if list.header { pin + HEADER } else { ui.clip.min.y };
                    let high = (ui.clip.max.y - tall).max(low);
                    let y = row_top(next);
                    if y < low || y > high {
                        v.local.pull_to = Some((v.app.scroll_top + y - y.clamp(low, high)).max(0.));
                        ui.focusable(selected);
                    }
                }
            }
        }
    }
    if columns.iter().any(|c| matches!(c.0, Column::Bpm | Column::Key)) {
        let songs = visible.clone().filter_map(&of).map(|song| song.uri);
        let missing: Vec<Uri> = songs.filter(|uri| v.app.store.audio.misses(uri)).cloned().collect();
        if !missing.is_empty() {
            v.act(Action::Want(Query::TrackAudio(missing.into())));
        }
    }
    if columns.iter().any(|c| c.0 == Column::Waveform) {
        let songs = visible.clone().filter_map(&of).map(|song| song.uri);
        let missing: Vec<Uri> = songs.filter(|uri| v.app.store.audio.misses_waveform(uri)).cloned().collect();
        if !missing.is_empty() {
            v.act(Action::Want(Query::TrackWaveforms(missing.into())));
        }
    }
    let shown = visible.clone();
    for i in visible {
        let row = rect(all.min.x, row_top(i), all.width(), tall);
        match of(i) {
            Some(song) => {
                let id = ui.make_id(("row", list.context.as_str(), i));
                let input = &ui.ctx.input;
                // A press on a link opens it on click, but still carries the song on drag.
                if input.down
                    && row.contains(input.press_origin)
                    && ui.ctx.dragged_id().is_none()
                    && !v.local.music.drag_refused
                    && input.pointer.is_some_and(|p| (p - input.press_origin).length() > 5.0)
                    && (ui.ctx.is_active(id)
                        || ui.ctx.is_active(ui.make_id(id.with("album").0))
                        || (0..song.artists.len()).any(|n| ui.ctx.is_active(ui.make_id(id.with(("artist", n)).0))))
                {
                    let carried = selection_now.dragged(i);
                    let rows: Vec<Song> = carried.iter().copied().filter_map(&of).collect();
                    // A part would be left behind without a word, and later nobody expects it any more.
                    if rows.len() < carried.len() {
                        v.local.music.drag_refused = true;
                        still_loading(v);
                    } else {
                        let about = Subject {
                            uris: rows.iter().map(|s| s.uri.clone()).collect(),
                            name: song.title.into(),
                            context: list.offer.is_none().then(|| list.context.clone()),
                            uids: rows.iter().filter_map(|s| s.uid.cloned()).collect(),
                            ..Default::default()
                        };
                        ui.ctx.start_drag(id, Box::new(about), input.press_origin - row.min, row.size());
                    }
                }
                let prev_song = i.checked_sub(1).and_then(&of);
                let next_song = (i + 1 < list.count).then(|| of(i + 1)).flatten();
                // The marks on the waveform stand where the player goes over.
                let marked = columns.iter().any(|c| c.0 == Column::Waveform);
                let before = prev_song.as_ref().filter(|_| marked).and_then(|prev| prev.transition(&song, v.app));
                let after = next_song.as_ref().filter(|_| marked).and_then(|next| song.transition(next, v.app));
                let menu =
                    draw_row(ui, v, list, selection_now, i, row, &song, &columns, [before.as_ref(), after.as_ref()]);
                let mut rows = menu.map(|menu| match menu {
                    RowMenu::Single(i) => of(i).into_iter().collect(),
                    RowMenu::Selection => selection_now.rows().filter_map(&of).collect::<Vec<Song>>(),
                });
                let clicked = rows.is_some();
                if clicked
                    && menu == Some(RowMenu::Selection)
                    && rows.as_ref().map(Vec::len) != Some(selection_now.count())
                {
                    // The missing ones are on their way, unless they have failed.
                    v.act(Action::TryAgain);
                    selection_now.wait_at(Some(i));
                    v.local.music.menu = WaitingMenu { since: ui.ctx.time, fresh: true, checked: 0 };
                    rows = None;
                } else if selection_now.waits() == Some(i) {
                    rows = waited_for(ui, v, selection_now, row, &of);
                }
                if let Some(rows) = rows {
                    let about = Subject {
                        uris: rows.iter().map(|s| s.uri.clone()).collect(),
                        name: song.title.into(),
                        artists: song.artists.into(),
                        hidden: v
                            .app
                            .store
                            .playlists
                            .view(list.context)
                            .ready()
                            .filter(|p| p.info.editorial())
                            .map(|_| v.app.music.hidden.contains(&(list.context.clone(), song.uri.clone()))),
                        album: song.album.map(|a| a.uri.clone()),
                        context: list.offer.is_none().then(|| list.context.clone()),
                        uids: rows.iter().filter_map(|s| s.uid.cloned()).collect(),
                        ..Default::default()
                    };
                    v.open_menu(ui, about);
                    if !clicked || ui.ctx.input.modifiers.alt && !ui.ctx.input.secondary_clicked {
                        if let Some(menu) = &mut v.local.menu {
                            menu.at = vec2(row.center().x, row.max.y);
                        }
                    }
                }
                if gap > 0. {
                    if let Some(next) = next_song.as_ref() {
                        let t_rect = rect(all.min.x, row.max.y, all.width(), gap);
                        if t_rect.intersects(&ui.clip) {
                            let both = selection_now.is_selected(i) && selection_now.is_selected(i + 1);
                            tracks_mix::draw_transition_row(ui, v, list, i, t_rect, &song, next, both);
                        }
                    }
                }
            }
            None => placeholder(ui, row, &columns),
        }
    }
    match selection_now.waits() {
        // Scrolled away, also by something that is no input.
        Some(i) if !shown.contains(&i) => selection_now.wait_at(None),
        Some(i) => super::feedback::busy(ui, v, rect(all.min.x, row_top(i), all.width(), tall)),
        None => {}
    }
    if pinned {
        let area = rect(all.min.x, pin, all.width(), HEADER);
        ui.painter().fill(area.expand2(vec2(side, 0.)), 0., DARK.highlight);
        ui.interact(ui.make_id("pinned header"), area, Sense::Hover);
        header(ui, v, area, &columns);
    }
    v.local.selection = selection.map(|s| (list.context.clone(), s));
}

/// Nothing is done with a part of a selection, and nothing later than somebody asked for it.
pub(crate) fn still_loading(v: &mut View) {
    // What has failed is asked for again.
    v.act(Action::TryAgain);
    v.act(Action::RowNotice { message: Message::SelectionLoading, undo: None });
}

/// The rows of a selection whose menu waits, as soon as all are there.
fn waited_for<'a>(
    ui: &mut Ui,
    v: &mut View,
    selection: &mut Selection,
    row: Rect,
    of: &impl Fn(usize) -> Option<Song<'a>>,
) -> Option<Vec<Song<'a>>> {
    let left = v.local.music.menu.since + crate::motion::MENU_WAITS - ui.ctx.time;
    if v.local.menu.is_some() || v.app.dialog.is_some() || !row.intersects(&ui.clip) {
        selection.wait_at(None);
        return None;
    }
    if left <= 0. {
        selection.wait_at(None);
        v.act(Action::RowNotice { message: Message::Failed(Failure::Other), undo: None });
        return None;
    }
    ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    let waiting = &mut v.local.music.menu;
    waiting.fresh = false;
    // Only from the last gap on, because this runs in every frame.
    if let Some(gap) = selection.rows_from(waiting.checked).find(|i| of(*i).is_none()) {
        waiting.checked = gap;
        return None;
    }
    waiting.checked = 0;
    let rows: Vec<Song> = selection.rows().filter_map(of).collect();
    // Rows can have moved up since the last look.
    if rows.len() < selection.count() {
        return None;
    }
    selection.wait_at(None);
    Some(rows)
}

fn resize_columns(v: &mut View, columns: &mut [(Column, f32, f32)]) {
    let mut shift = 0.;
    for n in 0..columns.len() {
        let requested =
            if n + 1 == columns.len() { 0. } else { v.local.music.column_widths.get(n).copied().unwrap_or(0.) };
        let width = columns[n].2;
        let minimum: f32 = match columns[n].0 {
            Column::Index => 16.,
            Column::Bpm => 48.,
            Column::Key => 64.,
            Column::Duration => 80.,
            _ => 70.,
        };
        let upper = columns.get(n + 1).map_or(0., |c| (c.2 - 80.).max(0.));
        let delta = f32::min(upper, requested.max(shift + minimum.min(width) - width));
        columns[n].1 += shift;
        columns[n].2 += delta - shift;
        shift = delta;
    }
}

fn header(ui: &mut Ui, v: &mut View, area: Rect, columns: &[(Column, f32, f32)]) {
    let is_mixed_playlist = matches!(&v.app.page().route, gravify_state::Route::Playlist(id)
        if v.app.store.playlists.view(&Uri::playlist(id)).ready().is_some_and(|l| l.info.mix.is_active()));
    let sortable = matches!(v.app.page().route, gravify_state::Route::Playlist(_) | gravify_state::Route::LikedSongs);
    let two_lines = columns.iter().all(|c| c.0 != Column::Artist);
    let can_sort_columns = sortable && !is_mixed_playlist;
    let sort_id = |ui: &Ui, column: Column| ui.make_id(("sort column", column as u8));
    // The pointer or the focus in the header brings out the lines between the columns and the arrow behind them.
    let awake = ui.pointer_in(area)
        || (1..columns.len()).any(|n| ui.ctx.has_focus(ui.make_id(("column boundary", n))))
        || (can_sort_columns && columns.iter().any(|c| ui.ctx.has_focus(sort_id(ui, c.0))));
    for (column, x, width) in columns {
        let mut cell = rect(*x, area.min.y, *width, area.height() - 1.);
        if *column == Column::Index {
            cell.min.x += 5.;
        }
        v.mark(ui, "columnheader", cell);
        let mut sorted = None;
        let mut by_artist = false;
        if sortable {
            use gravify_state::music::{Setting, Sort};
            let orders: &'static [Sort] = match column {
                Column::Title if two_lines => &[Sort::Title, Sort::Artist],
                Column::Title => &[Sort::Title],
                Column::Artist => &[Sort::Artist],
                Column::Album => &[Sort::Album],
                Column::AddedAt => &[Sort::Added],
                Column::Duration => &[Sort::Duration],
                _ => &[],
            };
            let music = &v.app.music;
            // The first order of Liked Songs is the newest first, but no arrow says so.
            if can_sort_columns && orders.contains(&music.by) {
                by_artist = *column == Column::Title && music.by == Sort::Artist;
                sorted = Some(if music.descending { Icon::SortDown } else { Icon::SortUp });
            }
            let id = sort_id(ui, *column);
            if can_sort_columns && !orders.is_empty() {
                ui.focusable(id);
            }
            let response = ui.interact(id, cell, Sense::Click);
            ui.arrow(&response);
            if can_sort_columns && response.pressed && !orders.is_empty() {
                ui.ctx.set_focus(Some(id));
            }
            if can_sort_columns && response.focused && ui.ctx.shows_focus(id) {
                ui.painter().stroke(cell.shrink(1.), *radius::BASE, 2., DARK.text);
            }
            if response.secondary_clicked {
                v.local.music.column_menu = ui.ctx.input.pointer.map(|p| (p, Some(id)));
                v.local.menu = None;
            }
            if can_sort_columns && response.clicked && !orders.is_empty() {
                let own = !matches!(v.app.page().route, gravify_state::Route::LikedSongs);
                v.act(Action::Music(Setting::Heading { orders, own }))
            }
        }
        let text = match column {
            Column::Add => continue,
            Column::Index => "#",
            Column::Title if by_artist => t("Artist"),
            Column::Title => t("Title"),
            Column::Artist => t("Artist"),
            Column::Bpm => t("BPM"),
            Column::Key => {
                tracks_mix::draw_key_header(ui, v, area, cell, awake);
                continue;
            }
            Column::Waveform => t("Waveform"),
            Column::Album => t("Album"),
            Column::AddedBy => t("Added by"),
            Column::AddedAt => t("Date added"),
            Column::Plays => {
                let layout = v.fit(ui, t("Plays"), Text::Small, *width);
                let at = vec2(x + PLAYS - layout.size.x, area.center().y - layout.size.y / 2.);
                ui.painter().text(at, &layout, DARK.subdued);
                continue;
            }
            Column::Duration => {
                let at = vec2(x + width - 40.0, area.center().y);
                ui.painter().icon(at, 16.0, Icon::Clock, DARK.subdued);
                if let Some(icon) = sorted {
                    ui.painter().icon(at - vec2(20., 0.), 16., icon, *GREEN);
                }
                continue;
            }
        };
        let layout = v.fit(ui, text, Text::Small, *width - if sorted.is_some() { 24. } else { 0. });
        if let Some(icon) = sorted {
            ui.painter().icon(vec2(cell.min.x + layout.size.x + 16., area.center().y), 16., icon, *GREEN);
        }
        ui.painter().text(vec2(cell.min.x, area.center().y - layout.size.y / 2.0), &layout, DARK.subdued);
    }
    ui.painter().fill(rect(area.min.x, area.max.y - 1.0, area.width(), 1.0), 0.0, crate::theme::HAIR.alpha(0.1));
    v.mark(ui, "tracklist-header", area);
    for n in 1..columns.len().saturating_sub(1) {
        let edge = columns[n].1 + columns[n].2 - 4.;
        let rect = rect(edge - 4., area.min.y, 8., area.height());
        let id = ui.make_id(("column boundary", n));
        ui.focusable(id);
        let r = ui.interact(id, rect, Sense::Drag);
        v.mark(ui, "column-resizer", rect);
        if r.hovered || r.held {
            ui.ctx.cursor = rust_glass::context::Cursor::ResizeHorizontal;
        }
        if r.pressed {
            ui.ctx.set_focus(Some(id));
        }
        let mut delta = if r.held { r.delta.x } else { 0. };
        if r.focused {
            if ui.ctx.input.take_key(Key::Left) {
                delta -= 10.;
            }
            if ui.ctx.input.take_key(Key::Right) {
                delta += 10.;
            }
        }
        if delta != 0. {
            if let Some(slot) = v.local.music.column_widths.get_mut(n) {
                *slot += delta.clamp((70. - columns[n].2).min(0.), (columns[n + 1].2 - 80.).max(0.));
            }
            ui.ctx.request_repaint();
        }
        if awake || r.held {
            ui.painter().fill(rust_glass::rect(edge, area.min.y + 9., 1., 18.), 0., crate::theme::HAIR.alpha(0.3));
        }
    }
    if sortable {
        let toggle = rect(area.max.x - 32., area.min.y + 2., 32., 32.);
        let button = ui.make_id("visible columns");
        ui.focusable(button);
        if awake || ui.ctx.has_focus(button) {
            let r = ui.interact(button, toggle, Sense::Click);
            ui.painter().icon(toggle.center(), 16., Icon::ArrowDown, DARK.subdued);
            v.mark(ui, "column-header-context-menu", toggle);
            ui.focus_ring(button, toggle, *radius::BASE);
            if r.clicked {
                v.local.music.column_menu = Some((toggle.center(), Some(button)));
            }
        }
        if let Some((at, opener)) = v.local.music.column_menu {
            columns_menu(ui.ctx, v, at, opener, is_mixed_playlist)
        }
        if let Some((at, opener)) = v.local.music.key_menu {
            tracks_mix::key_notation_menu(ui.ctx, v, at, opener);
        }
    }
}

fn columns_menu(ctx: &mut Context, v: &mut View, at: Vec2, opener: Option<Id>, mixed_playlist: bool) {
    use gravify_state::music::{MixColumn, Setting, Sort};
    enum ColKind {
        Std(Sort),
        Mix(MixColumn),
    }
    let id = Id::new("music columns");
    let screen = ctx.screen;
    let layer = ctx.layer(id, Order::Popup);
    let mut ui = Ui::new(ctx, layer, id, screen);
    // Only what can be chosen here. A list outside the playlists cannot be mixed, and rows with little height have no
    // waveform. "Release date" of the official client is left out, because songs come without one.
    let is_playlist = matches!(v.app.page().route, gravify_state::Route::Playlist(_));
    let entries: Vec<_> = [
        ("Album", ColKind::Std(Sort::Album)),
        ("Date added", ColKind::Std(Sort::Added)),
        ("BPM", ColKind::Mix(MixColumn::Bpm)),
        ("Key", ColKind::Mix(MixColumn::Key)),
        ("Waveform", ColKind::Mix(MixColumn::Waveform)),
        ("Duration", ColKind::Std(Sort::Duration)),
    ]
    .into_iter()
    .filter(|(_, kind)| match kind {
        ColKind::Std(_) => true,
        ColKind::Mix(MixColumn::Waveform) => is_playlist && !v.app.music.compact,
        ColKind::Mix(_) => is_playlist,
    })
    .collect();
    let size = vec2(166., 49. + 32. * entries.len() as f32);
    let anchor = at + vec2(0., if at.y + size.y + 8. <= screen.max.y { 8. } else { -8. });
    let area = super::menu::placement::root(anchor, size, screen);
    let outside = ui.interact(id.with("outside"), screen, Sense::Click);
    ui.arrow(&outside);
    super::menu::surface(&mut ui, v, area, Some(area));
    v.write(&mut ui, area.min + vec2(20., 16.), t("Columns"), Text::MarginalBold, DARK.subdued);
    for (n, (label, kind)) in entries.into_iter().enumerate() {
        let row = rect(area.min.x + 8., area.min.y + 41. + 32. * n as f32, 150., 32.);
        v.mark(&ui, "menuitemcheckbox", row);
        let (on, setting) = match kind {
            ColKind::Std(col) => (!v.app.music.hidden_columns.contains(&col), Setting::Column(col)),
            ColKind::Mix(col) => (
                v.app.music.mix_column_visible(col, mixed_playlist),
                Setting::MixColumn { column: col, mixed_playlist },
            ),
        };
        let r = ui.interact(id.with(n), row, Sense::Click);
        hover::row(&mut ui, id, row, r.hovered, *radius::CARD, ELEVATED.highlight);
        let ink = if on { *GREEN } else { DARK.text };
        if super::checkbox(&mut ui, v, ("column", n), vec2(row.max.x - 20., row.center().y), Some(on)) || r.clicked {
            v.act(Action::Music(setting));
        }
        v.write(&mut ui, row.min + vec2(12., 6.), t(label), Text::Small, ink);
    }
    let escape = ui.ctx.input.take_key(rust_glass::input::Key::Escape);
    if outside.clicked || escape || v.local.menu.is_some() {
        v.local.music.column_menu = None;
        super::popup::give_back(ui.ctx, opener, escape);
        ui.ctx.request_repaint()
    }
}

fn placeholder(ui: &mut Ui, row: Rect, columns: &[(Column, f32, f32)]) {
    for (column, x, width) in columns {
        if matches!(column, Column::Title | Column::Album) {
            let bar = rect(*x, row.center().y - 6.0, width * 0.5, 12.0);
            ui.painter().fill(bar, Corner::Circular(*radius::TINY), RAISED.base);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    ui: &mut Ui,
    v: &mut View,
    list: &TrackList,
    selection: &mut Selection,
    i: usize,
    row: Rect,
    song: &Song,
    columns: &[(Column, f32, f32)],
    transitions: [Option<&TransitionRecipe>; 2],
) -> Option<RowMenu> {
    let id = ui.make_id(("row", list.context.as_str(), i));
    ui.focusable(id);
    if let Some((_, by_key)) = v.local.music.focus_next.filter(|(next, _)| *next == i) {
        v.local.music.focus_next = None;
        v.local.music.focus = Some(i);
        if v.app.page().param("highlight") == Some(song.uri.as_str()) && !selection.is_selected(i) {
            selection.click(i, Mods { ctrl: false, shift: false });
            // The address brought the focus here, not a key. Only the arrow keys show the ring.
            ui.ctx.set_focus(Some(id));
        } else if by_key {
            ui.ctx.focus_with_keys(id);
        } else {
            ui.ctx.set_focus(Some(id));
        }
    }
    let r = ui.interact(id, row, Sense::Drag);
    ui.ctx.pass_middle(id);
    if r.pressed {
        ui.ctx.set_focus(Some(id));
        v.local.music.cell =
            columns.iter().position(|(_, x, w)| r.pointer.is_some_and(|p| p.x >= *x && p.x <= *x + *w)).unwrap_or(0);
    }
    let focused = ui.ctx.has_focus(id);
    if focused {
        v.local.music.focus = Some(i);
    }
    v.local.music.row_focused |= focused;
    let highlight = !matches!(v.app.page().route, gravify_state::Route::Prerelease(_))
        && v.app.page().param("highlight") == Some(song.uri.as_str());
    if highlight {
        v.mark(ui, "highlight", row)
    }
    let over = ui.pointer_in(row);
    let selected = selection.is_selected(i);
    if selected {
        v.mark(ui, "selected-track-row", row);
    }
    let ground = if selected { Color::TRANSPARENT } else { crate::theme::HAIR.alpha(0.1) };
    let rows = ui.make_id("track-rows");
    let lit = hover::row(ui, rows, row, over, *radius::BASE, ground);
    if selected {
        // Selected neighbors join without corners between them.
        let joined = |other: Option<usize>| selected && other.is_some_and(|i| selection.is_selected(i));
        let round = |square: bool| if square { 0. } else { *radius::BASE };
        let (above, below) = (round(joined(i.checked_sub(1))), round(joined(Some(i + 1))));
        ui.painter().fill(row, Corner::Radii([above, above, below, below]), crate::theme::HAIR.alpha(0.3));
    }

    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::ListItem, row) {
        node.label(song.title);
        node.selected = Some(selected);
    }
    if focused && v.local.menu.is_none() && v.app.dialog.is_none() {
        v.mark(ui, "focused-track-row", row);
        let mut index = v.local.music.cell.min(columns.len().saturating_sub(1));
        if !ui.ctx.input.modifiers.alt && !ui.ctx.input.modifiers.command {
            let right = ui.ctx.input.take_key(Key::Right);
            if right || ui.ctx.input.take_key(Key::Left) {
                index = if right { (index + 1).min(columns.len().saturating_sub(1)) } else { index.saturating_sub(1) };
                ui.ctx.focus_with_keys(id);
            }
        }
        v.local.music.cell = index;
        if let Some(&(_, x, w)) = columns.get(index) {
            let area = rect(x, row.min.y, w, row.height());
            v.mark(ui, "focused-track-cell", area);
            if ui.ctx.shows_focus(id) {
                v.mark(ui, "track-focus-ring", area);
                ui.painter().stroke(area.shrink(1.), *radius::BASE, 2., DARK.text);
            }
        }
        if ui.ctx.input.take_key(Key::Space) {
            v.act(Action::TogglePlay);
        }
    }
    let player = &v.app.player;
    let current = player.playing.as_ref().is_some_and(|p| match song.uid {
        Some(uid) => p.uid == *uid && player.context.as_ref().is_some_and(|c| c.uri == *list.context),
        None => p.item.uri() == song.uri,
    });
    let playing = current && player.is_playing.get();
    let hidden = v.app.music.hidden.contains(&(list.context.clone(), song.uri.clone()));
    let banned = song.artists.iter().find(|a| v.app.store.artists.view(&a.uri).ready().is_some_and(|a| a.banned));
    let playable = song.playable && !song.locked && !hidden && banned.is_none() && !song.explicit_disabled;
    let dim = if playable { 1.0 } else { UNPLAYABLE };
    let quiet = DARK.subdued.lerp(DARK.text, if selected { 1. } else { lit }).alpha(dim);
    let preview = matches!(v.app.page().route, gravify_state::Route::Prerelease(_));
    let ordered = v.local.music.order.as_ref().and_then(|o| {
        let start = if preview { o.position(i)? } else { i };
        Some((o.items.clone(), start))
    });
    // Only the button in front of the song pauses it. Two clicks on its row start it again.
    let play = |again: bool| {
        if current && !again {
            return Action::TogglePlay;
        }
        if matches!(list.query, Some(Query::Search(..))) {
            return Action::Player(Command::PlayItems {
                context: None,
                items: [song.uri.clone()].into(),
                start: 0,
                shuffle: None,
            });
        }
        if let Some(songs) = list.offer {
            return Action::Player(Command::PlayItems { context: None, items: songs.clone(), start: i, shuffle: None });
        }
        if let Some((items, start)) = &ordered {
            return Action::Player(Command::PlayItems {
                context: Some(list.context.clone()),
                items: items.clone(),
                start: *start,
                shuffle: None,
            });
        }
        let start = song.uid.map_or(StartAt::Item(song.uri.clone()), |u| StartAt::Uid(u.clone()));
        Action::Player(Command::PlayContext { uri: list.context.clone(), start: Some(start), shuffle: None })
    };
    let app = v.app;
    let trigger = |again: bool| {
        if song.locked {
            if let Some(book) = song.show.filter(|_| song.chapter) {
                return Action::Open(book.clone());
            }
            return Action::ShowDialog(Some(Dialog::Subscription));
        }
        if playable {
            return play(again);
        }
        if let Some(artist) = banned {
            return Action::RowNotice {
                message: Message::ArtistBanned,
                undo: Some(Change::Hide { uri: artist.uri.clone(), context: None, to: false }),
            };
        }
        if hidden {
            let name = app.store.playlists.view(list.context).ready().map(|p| p.info.name.clone()).unwrap_or_default();
            return Action::RowNotice {
                message: Message::HiddenFrom(name),
                undo: Some(Change::Hide { uri: song.uri.clone(), context: Some(list.context.clone()), to: false }),
            };
        }
        // The server may also just call an explicit song not playable while the account has them turned off.
        let off = song.explicit_disabled || !song.playable && !app.settings.allow_explicit;
        if song.explicit && off {
            return Action::ShowDialog(Some(Dialog::Explicit));
        }
        Action::RowNotice { message: Message::UnableToPlay, undo: None }
    };
    let middle = row.center().y;
    // The focus shows the controls as the pointer does.
    let keyed = if focused { 1. } else { lit };
    // Everything but the number stands a pixel lower in compact rows. The number stands a pixel higher in tall ones.
    let (words, number) = if list.compact { (middle + 1., middle) } else { (middle, middle - 1.) };
    let mut more = false;
    // Own lists and Liked Songs keep the check mark of saved songs for the row under the pointer.
    let own = list.context.is_liked_songs()
        || v.app.store.playlists.view(list.context).ready().is_some_and(|p| {
            v.app.store.account.view(&()).ready().is_some_and(|a| gravify_state::music::owns(&p.info, &a.username))
        });
    for &(column, x, width) in columns {
        let line = |ui: &mut Ui, v: &View, text: &str| {
            let layout = v.fit(ui, text, Text::Small, width);
            ui.painter().text(vec2(x, words - layout.size.y / 2.0), &layout, quiet);
        };
        match column {
            Column::Index if (over || focused) && (playable || song.locked) => {
                let area = Rect::from_center_size(vec2(x + 8.0, middle), Vec2::splat(24.0));
                let button = ui.interact(id.with("play"), area, Sense::Click);
                let icon = if playing { Icon::RowPause } else { Icon::RowPlay };
                super::bare_sign(ui, button.id, area.center(), 16., icon, DARK.text.fade(keyed));
                v.mark(ui, "row-play-button", area);
                if button.clicked {
                    v.act(trigger(false));
                }
            }
            // While paused the number comes back, in green, unless Grave stands there.
            Column::Index if super::has_sign(v, current) => {
                let area = rect(x + 1., middle - 7., 14., 14.);
                super::playing_sign(ui, v, area);
                let grave = crate::theme::grave().nods;
                let moves = playing && if grave { super::moves::seen(ui.ctx) } else { ui.ctx.input.focused };
                v.mark(ui, if moves { "equalizer-moving" } else { "equalizer-still" }, area);
            }
            Column::Index => {
                // Long numbers move towards the cover and get smaller, so that they stay on the ground of their row.
                let (style, end) = match i + 1 {
                    ..=99 => (Text::Body, 13.),
                    100..=999 => (Text::Body, 18.),
                    1000..=9999 => (Text::Small, 23.),
                    _ => (Text::Marginal, 25.),
                };
                let layout = v.figures(ui, &(i + 1).to_string(), style);
                let ink = if current { *GREEN } else { if selected { DARK.text } else { DARK.subdued }.alpha(dim) };
                // The sign to play goes and the number comes back.
                let [digits, sign] = if playable || song.locked { hover::swapped(lit) } else { [1., 0.] };
                let ink = ink.fade(digits);
                if sign > 0. {
                    let at = vec2(x + 8., middle);
                    super::bare_sign(ui, id.with("play"), at, 16., Icon::RowPlay, DARK.text.fade(sign));
                }
                ui.painter().text(vec2(x + end - layout.size.x, number - layout.size.y / 2.0), &layout, ink);
            }
            Column::Title => {
                title(ui, v, list, id, song, rect(x + 1., row.min.y, width - 1., row.height()), current, quiet, dim);
                if list.offer.is_some() && playable && (over || keyed > 0.) {
                    let cover = rect(x + 1., middle - 20., 40., 40.);
                    let clicked = hover::controls(ui, v, keyed, over || focused, |ui, v| {
                        ui.painter().fill(cover, crate::theme::cover_radius(*radius::BASE, cover), OVER_MEDIA.base);
                        let icon = if playing { Icon::RowPause } else { Icon::RowPlay };
                        super::bare_sign(ui, id.with("play"), cover.center(), 16., icon, OVER_MEDIA.text);
                        v.mark(ui, "row-play-button", cover);
                        ui.interact(id.with("play"), cover, Sense::Click).clicked
                    });
                    if clicked {
                        v.act(trigger(false));
                    }
                }
            }
            Column::Add => {
                use super::{Fill, Size};
                let wide = super::button_size(ui, v, t("Add"), Fill::Outline, Size::Small);
                let at = vec2(x + width - wide.x, middle - wide.y / 2.);
                let add = super::button(ui, v, id.with("add").0, at, t("Add"), Fill::Outline, Size::Small);
                v.mark(ui, "add-recommendation", add.rect);
                if add.clicked {
                    v.local.music.offered.taken = Some(song.uri.clone());
                }
            }
            Column::Artist => {
                super::Byline::new(vec2(x, words - 10.), width - 16., Text::Small, quiet).links(
                    ui,
                    v,
                    song.artists,
                    |n| id.with(("compact artist", n)).0,
                    None,
                );
            }
            Column::Bpm => tracks_mix::draw_bpm_cell(ui, v, song, x, width, words, quiet),
            Column::Key => tracks_mix::draw_key_cell(ui, v, song, x, width, middle, quiet, dim, &r),
            Column::Waveform => {
                tracks_mix::draw_waveform_cell(ui, v, list, id, row, x, width, song, transitions, current, playable);
            }
            Column::Album => {
                if let Some(album) = song.album {
                    let at = vec2(x, words - 10.0);
                    let size = link(ui, v, id.with("album").0, at, &album.name, Text::Small, quiet, width, &album.uri);
                    v.mark(ui, "tracklist-row-album", Rect::from_min_size(at, size));
                }
            }
            Column::AddedBy => {
                if let Some(member) = song.added_by {
                    let label = if member.display_name.is_empty() {
                        member.username.as_ref()
                    } else {
                        member.display_name.as_ref()
                    };
                    if !label.is_empty() {
                        let at = vec2(x, words - 10.0);
                        let size = if let Some(uri) = &member.uri {
                            link(ui, v, id.with("added-by").0, at, label, Text::Small, quiet, width, uri)
                        } else {
                            let layout = v.fit(ui, label, Text::Small, width);
                            ui.painter().text(vec2(x, words - layout.size.y / 2.0), &layout, quiet);
                            layout.size
                        };
                        v.mark(ui, "tracklist-row-added-by", Rect::from_min_size(at, size));
                    }
                }
            }
            Column::AddedAt => {
                let now = v.local.unix_time();
                line(ui, v, &song.added_at.map(|at| crate::words::added(at, now)).unwrap_or_default())
            }
            Column::Plays => {
                let layout = v.figures(ui, &song.plays.map(thousands).unwrap_or_default(), Text::Small);
                ui.painter().text(vec2(x + PLAYS + 1. - layout.size.x, words - layout.size.y / 2.), &layout, quiet);
            }
            Column::Duration => {
                let length_end = x + width - 29.;
                let curate = length_end - LENGTH - 20.;
                let shown = over || ui.ctx.has_focus(id);
                let marks = if shown { None } else { v.marks.take() };
                let opacity = ui.opacity;
                ui.opacity *= keyed;
                if shown || lit > 0. {
                    let place = Rect::from_center_size(vec2(x + width - 9., middle), Vec2::splat(32.));
                    let hit = ui.interact(id.with("more"), place, Sense::Click);
                    ui.painter().icon(place.center(), 16., Icon::More, DARK.text);
                    v.mark(ui, "row-more-button", place);
                    more = hit.clicked;
                    if more {
                        // The dots are part of the row, which keeps the keys of the list after the menu.
                        ui.ctx.set_focus(Some(id));
                    }
                    let allow_hide = hidden
                        || list.context.kind() == UriKind::Station
                        || v.app.store.playlists.view(list.context).ready().is_some_and(|p| p.info.editorial());
                    if allow_hide && song.uri.kind() == UriKind::Track {
                        let hide = Rect::from_center_size(vec2(curate - 28., middle), Vec2::splat(24.));
                        let hit = ui.interact(id.with("hide"), hide, Sense::Click);
                        ui.painter().icon(
                            hide.center(),
                            16.,
                            if hidden { Icon::MinusCircle } else { Icon::Close },
                            if hidden { *crate::theme::TEXT_NEGATIVE } else { DARK.subdued },
                        );
                        v.mark(ui, "hide-button", hide);
                        if hit.clicked {
                            v.act(Action::Do(Change::Hide {
                                uri: song.uri.clone(),
                                context: Some(list.context.clone()),
                                to: !hidden,
                            }));
                        }
                    }
                }
                let kept = selected || (!own && v.app.store.is_curated(song.uri)) || v.local.signs.moves(song.uri);
                if kept {
                    ui.opacity = opacity;
                }
                if over || kept || lit > 0. {
                    crate::dialogs::add_button(ui, v, id.with("curate"), vec2(curate, middle), song.uri);
                } else {
                    v.act(Action::Want(Query::Saved([song.uri.clone()].into())));
                }
                ui.opacity = opacity;
                v.marks = v.marks.take().or(marks);
                let layout = v.figures(ui, &clock(song.duration_ms), Text::Small);
                let at = vec2(length_end - layout.size.x, words - layout.size.y / 2.0);
                // Unlike the other words of the row, the length keeps its color in a selected row.
                ui.painter().text(at, &layout, DARK.subdued.alpha(dim));
            }
        }
    }
    v.mark(ui, if list.offer.is_some() { "recommended-track" } else { "tracklist-row" }, row);

    let held = ui.ctx.input.modifiers;
    let mods = Mods { shift: held.shift, ctrl: held.command };
    if r.double_clicked && !mods.shift && !mods.ctrl {
        let now = ui.ctx.time;
        if v.local.music.last_hit.is_none_or(|(last, at)| last != id || now - at >= crate::motion::DOUBLE_HIT) {
            v.local.music.last_hit = Some((id, now));
            v.act(trigger(true));
        }
    } else if r.clicked && ui.ctx.dragged_id().is_none() {
        selection.click(i, mods);
    }
    if more
        || r.secondary_clicked
        || (r.focused && held.alt && ui.ctx.input.take_key(rust_glass::input::Key::Char('j')))
    {
        return Some(selection.context_menu(i, mods));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn title(
    ui: &mut Ui,
    v: &mut View,
    list: &TrackList,
    id: Id,
    song: &Song,
    area: Rect,
    current: bool,
    quiet: Color,
    dim: f32,
) {
    let mut x = area.min.x;
    if list.covers && !list.compact {
        let cover = rect(x, area.center().y - 20.0, 40.0, 40.0);
        let shown = ui.opacity;
        ui.opacity *= dim;
        picture_tinted(ui, v, cover, song.images, song.color, UriKind::Track, Shape::Square(*radius::BASE));
        ui.opacity = shown;
        x += 52.0;
    }
    let badges = song.badges();
    // The badges end with the column in compact rows. Tall rows keep a margin.
    let room = area.max.x
        - x
        - if !list.compact {
            9.
        } else if badges > 0. {
            4. + badges
        } else {
            0.
        };
    let name = v.fit(ui, song.title, Text::Body, room);
    let ink = if current { *GREEN } else { DARK.text.alpha(dim) };
    let y = area.center().y - if list.compact { name.size.y / 2.0 - 1. } else { name.size.y - 1.0 };
    let title = Rect::from_min_size(vec2(x, y), name.size);
    v.mark(ui, "tracklist-row-title", title);
    if let Some(book) = song.show.filter(|_| song.chapter) {
        link(ui, v, id.with("book").0, title.min, song.title, Text::Body, ink, room, book);
        v.mark(ui, "internal-track-link", title);
    } else {
        ui.painter().text(title.min, &name, ink);
    }
    if list.compact {
        draw_badges(ui, v, song, vec2(title.max.x + 8., area.center().y - 7.), dim);
        return;
    }
    let mut at = vec2(x, area.center().y + 1.0);
    draw_badges(ui, v, song, at + vec2(0., 2.), dim);
    at.x += badges;
    let width = area.max.x - 9. - at.x;
    if song.artists.is_empty() {
        if let Some(show) = song.show {
            let size = link(ui, v, id.with("show").0, at, song.by, Text::Small, quiet, width, show);
            v.mark(ui, "show-link", Rect::from_min_size(at, size));
        } else {
            let by = v.fit(ui, song.by, Text::Small, width.max(0.));
            ui.painter().text(at, &by, quiet);
        }
    } else {
        super::Byline::new(at, width, Text::Small, quiet).links(
            ui,
            v,
            song.artists,
            |n| id.with(("artist", n)).0,
            list.offer.map(|_| "recommended-artist"),
        );
    }
}

impl Song<'_> {
    /// Width of the badges in front of the artists.
    fn badges(&self) -> f32 {
        20. * (u8::from(self.explicit) + u8::from(self.video)) as f32
    }
}

fn draw_badges(ui: &mut Ui, v: &mut View, song: &Song, at: Vec2, dim: f32) {
    let mut badge = Rect::from_min_size(at, Vec2::splat(16.));
    if song.explicit {
        super::explicit(ui, badge.min, dim);
        v.mark(ui, "explicit-badge", badge);
        badge = badge.translate(vec2(20., 0.));
    }
    if song.video {
        ui.painter().icon(badge.center(), 16., Icon::VideoBadge, DARK.subdued.alpha(dim));
        v.mark(ui, "video-badge", badge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wide_playlist_gives_duration_a_fractional_column() {
        use Column::*;
        let row = rect(461., 0., 1386., 36.);
        let grid = places(&[Index, Title, Album, AddedAt, Duration], row, true);
        assert!((grid[4].2 - 142.).abs() < 1.);
        assert!((grid[1].2 - 566.).abs() < 1.);
        let grid = places(&[Index, Title, Plays, Duration], row, true);
        assert!((grid[1].2 - 698.).abs() < 1.);
    }
    #[test]
    fn measured_music_grid() {
        use Column::*;
        for (panel, left, top) in [(416., 153., 46.), (568., 501., 46.), (1048., 509., 54.)] {
            let side = space::content(panel);
            let area = rect(if panel == 416. { 88. } else { 436. } + side + 1., 0., panel - 2. * side - 2., 36.);
            let grid = places(&[Index, Title, Album, AddedAt, Duration], area, true);
            assert_eq!(grid[1].1, left);
            assert_eq!(grid.len(), if panel < 600. { 3 } else { 5 });
            assert_eq!(rows_start(panel), top);
            let album = places(&[Index, Title, Plays, Duration], area, true);
            assert_eq!(album.len(), if panel < 600. { 3 } else { 4 });
            if panel > 1000. {
                assert!((grid[2].1 - 908.).abs() <= 1.);
                assert!((grid[3].1 - 1116.).abs() <= 1.);
                assert!((album[2].1 - 1013.).abs() <= 1.);
            }
        }
    }
}
