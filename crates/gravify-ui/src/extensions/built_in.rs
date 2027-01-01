//! What the extensions that come with the program draw and do. What they are and what they remember is in
//! `gravify_state::builtin`.

use super::manage::line;
use crate::job::{Job, Progress};
use crate::menus::Subject;
use crate::singing::score::is_pause;
use crate::theme::{radius, Text, ACCENT, DARK, GREEN, RAISED, TINTED};
use crate::widgets::{self, Entry, Fill, Size};
use crate::words::{clock, count, percent, put, t};
use crate::{Icon, View};
use gravify_model::{EntityCard, HomePage, PlaylistItem, PlaylistItemContent, Track, Uri, UriKind};
use gravify_state::builtin::{duplicates, BuiltIn, Change, Group, Intent, Rule};
use gravify_state::music::{Item, Sort};
use gravify_state::{
    Action, App, BarButton, Dialog, Failure, Location, Message, PlayingKind, Query, QueueRow, Route, Rows, Setting,
};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

type Found = Arc<[(Arc<str>, Arc<str>)]>;

#[derive(Default)]
pub(super) struct Local {
    /// The playlist that is looked through for duplicates.
    search: Option<(Uri, Job<Found>)>,
    words: Option<String>,
    mixing: Option<(Uri, Job<Arc<[Uri]>>)>,
    /// When the queue was saved. A second click right after the first would make another playlist.
    queue_saved: Option<f64>,
    /// What is looked for on the page.
    find: String,
}

fn change(v: &mut View, change: Change) {
    v.act(Action::Set(Setting::BuiltIn(change)));
}

fn icon(one: BuiltIn) -> Icon {
    match one {
        BuiltIn::KeyTempo => Icon::Music,
        BuiltIn::SkipSongs => Icon::Next,
        BuiltIn::SleepTimer => Icon::SleepTimer,
        BuiltIn::JumpToSong => Icon::Locate,
        BuiltIn::Numbers => Icon::Bars,
        BuiltIn::QueueTime => Icon::Clock,
        BuiltIn::LoopPart => Icon::LoopPart,
        BuiltIn::SongMarks => Icon::Flag,
        BuiltIn::VolumeNumber => Icon::VolumeHigh,
        BuiltIn::StageExtras => Icon::Desktop,
        BuiltIn::SaveQueue => Icon::NewPlaylist,
        BuiltIn::FairShuffle => Icon::Die,
        BuiltIn::FullDate => Icon::Album,
        BuiltIn::CopyInfo => Icon::Copy,
        BuiltIn::MoreOrders => Icon::Sort,
        BuiltIn::CopyLyrics => Icon::Lyrics,
        BuiltIn::SongDetails => Icon::Info,
        BuiltIn::Duplicates => Icon::Trash,
        BuiltIn::DiscoverShortcut => Icon::DiscoverCompass,
        BuiltIn::HidePodcasts => Icon::Podcast,
        BuiltIn::OwnKeys => Icon::Keyboard,
        BuiltIn::VimKeys => Icon::ArrowDown,
    }
}

pub(super) const GAP: f32 = 12.;
const CARD: f32 = 96.;

/// How many columns the page has, and how wide each is.
pub(super) fn grid(w: f32) -> (usize, f32) {
    let columns = ((w + GAP) / (300. + GAP)).floor().clamp(1., 3.);
    (columns as usize, (w + GAP) / columns - GAP)
}

/// All of them on the Extensions page, or those that say what is looked for.
pub(super) fn cards(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let (columns, wide) = grid(w);
    let y = ui.allocate(vec2(w, 40. + GAP)).min.y;
    let area = rect(x, y, w.min(wide.max(300.)), 40.);
    let mut find = std::mem::take(&mut v.local.extensions.built_in.find);
    let hint = t("Find an extension");
    let r = widgets::field(ui, v, "extension-find", area, &mut find, hint, widgets::Field::FilterWithClear);
    ui.ctx.access_label(r.id, hint);
    v.mark(ui, "extension-find", area);
    let wanted = find.trim().to_lowercase();
    v.local.extensions.built_in.find = find;
    let says = |one: &BuiltIn| {
        let text = [one.name(), one.about()].map(|text| t(text).to_lowercase());
        text.iter().any(|text| text.contains(&wanted))
    };
    let mut none = true;
    for group in Group::ALL {
        let found: Vec<_> = BuiltIn::ALL.iter().copied().filter(|b| b.group() == group && says(b)).collect();
        if found.is_empty() {
            continue;
        }
        none = false;
        let y = ui.allocate(vec2(w, 40.)).min.y;
        line(ui, v, rect(x, y + 8., w, 24.), t(group.name()), Text::BodyBold, DARK.text);
        for row in found.chunks(columns) {
            let texts: Vec<_> = row.iter().map(|&one| words(ui, v, wide, one)).collect();
            let tall = texts.iter().map(|words| words.more + words.about.size.y + 44.).fold(CARD, f32::max);
            let y = ui.allocate(vec2(w, tall + GAP)).min.y;
            for (i, (&one, texts)) in row.iter().zip(&texts).enumerate() {
                card(ui, v, rect(x + i as f32 * (wide + GAP), y, wide, tall), one, texts);
            }
        }
        if found.contains(&BuiltIn::Numbers) && v.app.has(BuiltIn::Numbers) {
            super::numbers::way(ui, v, x, w);
        }
        if found.contains(&BuiltIn::OwnKeys) && v.app.has(BuiltIn::OwnKeys) {
            super::keys::choice(ui, v, x, w);
        }
        if found.contains(&BuiltIn::SkipSongs) && v.app.has(BuiltIn::SkipSongs) {
            rules(ui, v, x, w);
        }
    }
    if none {
        let y = ui.allocate(vec2(w, 40.)).min.y;
        line(
            ui,
            v,
            rect(x, y, w, 24.),
            t("No extension that comes with gravify is about this."),
            Text::Small,
            DARK.subdued,
        );
    }
}

struct Words {
    name: Rc<TextLayout>,
    about: Rc<TextLayout>,
    /// How much higher the name is than one line.
    more: f32,
}

/// Most fit into the usual card. In a language with longer words the card grows.
fn words(ui: &mut Ui, v: &View, wide: f32, one: BuiltIn) -> Words {
    let line = v.text(ui, t(one.name()), Text::SmallBold).size.y;
    let options = if has_options(v, one) { OPTIONS } else { 0. };
    let name = v.wrapped(ui, t(one.name()), Text::SmallBold, wide - 124. - options, 2);
    let about = v.wrapped(ui, t(one.about()), Text::Marginal, wide - 76., 6);
    Words { more: name.size.y - line, name, about }
}

/// The room for the button that opens a panel with options, beside the switch.
const OPTIONS: f32 = 32.;

fn has_options(v: &View, one: BuiltIn) -> bool {
    one == BuiltIn::StageExtras && v.app.has(one)
}

fn card(ui: &mut Ui, v: &mut View, area: Rect, one: BuiltIn, words: &Words) {
    if !area.intersect(ui.clip).is_positive() {
        return;
    }
    let on = v.app.has(one);
    let id = ui.make_id(("built-in", one));
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    ui.painter().fill(area, *radius::CARD, if r.hovered { RAISED.highlight } else { RAISED.base });
    let lit = crate::motion::fade(ui.ctx, id, on, crate::motion::CONTROL_MS, crate::motion::Curve::PRODUCTIVE);
    let tile = rect(area.min.x + 12., area.min.y + 12., 40., 40.);
    ui.painter().fill(tile, *radius::BASE, TINTED.base.lerp(*GREEN, lit));
    ui.painter().icon(tile.center(), 20., icon(one), DARK.text.lerp(ACCENT.text, lit));
    let x = tile.max.x + 12.;
    let y = area.min.y + 21. - (words.name.size.y - words.more) * 0.5;
    ui.painter().text(vec2(x, y), &words.name, DARK.text);
    ui.painter().text(vec2(x, area.min.y + 36. + words.more), &words.about, DARK.subdued);
    let key = ("built-in-switch", one);
    let right = vec2(area.max.x - 12., area.min.y + 21.);
    let clicked = widgets::toggle(ui, v, key, right, on);
    ui.ctx.access_label(ui.make_id(key), t(one.name()));
    v.mark(ui, format!("built-in:{}", one.key()), rect(right.x - 28., right.y - 8., 28., 16.));
    if has_options(v, one) {
        let at = vec2(right.x - 28. - OPTIONS * 0.5 - 4., right.y);
        let r = widgets::icon_button(ui, v, "stage-options-button", at, Icon::Settings, 16., false, true, t("Options"));
        v.mark(ui, "stage-options-button", r.rect);
        v.local.stage.button(&r, r.clicked, super::stage::Place::Page, ui.ctx.time);
        if r.clicked {
            return;
        }
    }
    if clicked || r.clicked {
        change(v, Change::Turn(one, !on));
    }
}

fn rules(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let y = ui.allocate(vec2(w, 44.)).min.y;
    line(ui, v, rect(x, y + 12., w, 24.), t("Skip songs"), Text::BodyBold, DARK.text);
    let mut at = vec2(x, ui.allocate(vec2(w, 40.)).min.y);
    for &rule in Rule::ALL {
        let wide = v.text(ui, t(rule.name()), Text::Small).size.x + 24.;
        if at.x > x && at.x + wide > x + w {
            at = vec2(x, ui.allocate(vec2(w, 40.)).min.y);
        }
        let on = v.app.settings.built_in.skip.has(rule);
        let r = widgets::chip(ui, v, ("skip-rule", rule), at, t(rule.name()), on);
        v.mark(ui, format!("skip-rule:{rule:?}"), r.rect);
        if r.clicked {
            change(v, Change::Rule(rule, !on));
        }
        at.x += wide + 8.;
    }
    let y = ui.allocate(vec2(w, 72.)).min.y;
    let hint = t("Songs with these words in the title or the artist, separated by commas");
    line(ui, v, rect(x, y + 6., w, 20.), hint, Text::Marginal, DARK.subdued);
    let area = rect(x, y + 28., w.min(480.), 36.);
    let saved = &v.app.settings.built_in.skip.words;
    let mut words = v.local.extensions.built_in.words.take().unwrap_or_else(|| saved.clone());
    let r =
        widgets::field(ui, v, "skip-words", area, &mut words, t("For example: choir, acoustic"), widgets::Field::Text);
    ui.ctx.access_label(r.id, hint);
    v.mark(ui, "skip-words", area);
    // Otherwise a text that is too long would be another one in every frame.
    words = gravify_state::builtin::words(&words);
    if words != *saved {
        change(v, Change::Words(words.clone()));
    }
    if r.focused {
        v.local.extensions.built_in.words = Some(words);
    }
    let skip = &v.app.settings.built_in.skip;
    let chosen = skip.artists.iter().chain(&skip.songs);
    if skip.artists.is_empty() && skip.songs.is_empty() {
        let y = ui.allocate(vec2(w, 28.)).min.y;
        let text = t("Single songs and artists are added from their menu. A song you choose yourself always plays.");
        line(ui, v, rect(x, y, w, 24.), text, Text::Marginal, DARK.subdued);
    }
    let area = ui.allocate(vec2(w, (skip.artists.len() + skip.songs.len()) as f32 * 36.));
    let first = ((ui.clip.min.y - area.min.y) / 36.).max(0.) as usize;
    let last = ((ui.clip.max.y - area.min.y) / 36.).max(0.) as usize;
    for (i, (uri, name)) in chosen.enumerate().take(last + 1).skip(first) {
        let row = rect(x, area.min.y + i as f32 * 36., w.min(480.), 36.);
        ui.painter().icon(
            vec2(row.min.x + 8., row.center().y),
            16.,
            if uri.kind() == UriKind::Artist { Icon::Artist } else { Icon::Music },
            DARK.subdued,
        );
        line(ui, v, rect(row.min.x + 28., row.min.y, row.width() - 130., 36.), name, Text::Small, DARK.text);
        let at = vec2(row.max.x - 96., row.min.y + 2.);
        if widgets::button(ui, v, ("skip-remove", uri), at, t("Remove"), Fill::Plain, Size::Small).clicked {
            change(v, Change::Skip { uri: uri.clone(), name: String::new(), on: false });
        }
    }
}

const BUTTON: f32 = 32.;
const NUMBER: f32 = 36.;

/// What the extensions put into the player, and how wide it is. In a narrow bar the last one goes first.
const IN_PLAYER: [(BuiltIn, f32); 5] = [
    (BuiltIn::JumpToSong, BUTTON),
    (BuiltIn::SleepTimer, BUTTON),
    (BuiltIn::LoopPart, BUTTON),
    (BuiltIn::SongMarks, BUTTON),
    (BuiltIn::VolumeNumber, NUMBER),
];

/// Those that are on, were not taken out of the bar and have room in the player.
#[derive(Clone, Copy)]
pub(crate) struct InPlayer {
    shown: [bool; IN_PLAYER.len()],
    pub width: f32,
    /// Nothing had to go.
    pub all: bool,
}

impl InPlayer {
    pub fn has(&self, one: BuiltIn) -> bool {
        IN_PLAYER.iter().zip(self.shown).any(|(part, shown)| shown && part.0 == one)
    }
}

pub(crate) fn in_player(app: &App, room: f32) -> InPlayer {
    let mut found = InPlayer { shown: [false; IN_PLAYER.len()], width: 0., all: true };
    // The number belongs to the slider.
    let shows = |one| app.shows(BarButton::of(one).unwrap_or(BarButton::Volume));
    for (i, (_, width)) in IN_PLAYER.into_iter().enumerate().filter(|(_, (one, _))| app.has(*one) && shows(*one)) {
        found.all &= found.width + width <= room;
        if !found.all {
            break;
        }
        found.shown[i] = true;
        found.width += width;
    }
    found
}

/// The buttons between the older ones and the lyrics button, `apart` from each other. Returns where the next one goes.
pub(crate) fn player_buttons(ui: &mut Ui, v: &mut View, x: f32, y: f32, shown: InPlayer, apart: f32) -> f32 {
    super::song::buttons(ui, v, x, y, shown, apart)
}

fn volume_text(v: &View) -> String {
    v.app.player.volume.get().map_or("–".into(), |now| percent((now * 100.).round()))
}

/// The volume behind its slider, `x` with the gap after that. Without room for it the slider says it under the pointer.
pub(crate) fn volume(ui: &mut Ui, v: &mut View, x: f32, y: f32, shown: InPlayer, slider: &Response) -> f32 {
    if !v.app.has(BuiltIn::VolumeNumber) {
        return 0.;
    }
    let volume = volume_text(v);
    if !shown.has(BuiltIn::VolumeNumber) {
        let over = Response { rect: v.tip_anchor(slider.rect), ..*slider };
        widgets::tooltip::offer(ui, &over, &volume, crate::motion::TOOLTIP_DELAY);
        return 0.;
    }
    let text = v.figures(ui, &volume, Text::Marginal);
    // As far from the slider as from the button that follows. Figures sit low in their line.
    let at = vec2(x + 2., y - text.size.y * 0.5 - 1.);
    ui.painter().text(at, &text, DARK.subdued);
    v.mark(ui, "volume-number", rect(at.x, at.y, text.size.x, text.size.y));
    NUMBER
}

/// The list that plays, at the song that plays.
fn playing_place(app: &App) -> Option<Location> {
    let player = &app.player;
    let now = player.playing.as_ref()?;
    let song = now.item.uri();
    let album = match &now.item {
        PlaylistItemContent::Track(track) => track.album.as_ref().map(|a| &a.uri),
        PlaylistItemContent::Episode(_) => None,
    };
    let list = player.context.as_ref().map(|c| &c.uri).filter(|u| Route::of(u).is_some());
    let route = list.or(album).or(Some(song)).and_then(Route::of)?;
    Some(Location::from(route).with("highlight", song.as_str()))
}

pub(crate) fn jump(v: &mut View) {
    if let Some(place) = playing_place(v.app) {
        v.act(Action::Go(place));
    }
}

/// What stands above the queue: how long it plays, and the button that keeps it.
pub(crate) fn queue_top(ui: &mut Ui, v: &mut View, listed_ms: u64, rows: &[QueueRow]) {
    let (time, save) = (v.app.has(BuiltIn::QueueTime), v.app.has(BuiltIn::SaveQueue));
    if !time && !save {
        return;
    }
    let area = ui.allocate(vec2(ui.available_width(), 32.)).shrink2(vec2(16., 0.));
    let mut room = area;
    if save {
        let label = t("Save as playlist");
        let x = area.max.x - 8. - v.text(ui, label, Text::SmallBold).size.x;
        let r = widgets::button(ui, v, "save-queue", vec2(x, area.min.y), label, Fill::Plain, Size::Small);
        v.mark(ui, "save-queue", r.rect);
        room.max.x = x - 12.;
        if r.clicked {
            save_queue(v, ui.ctx.time, rows);
        }
    }
    if time {
        queue_time(ui, v, room, listed_ms);
    }
}

fn save_queue(v: &mut View, now: f64, rows: &[QueueRow]) {
    if v.local.extensions.built_in.queue_saved.is_some_and(|at| now - at < 2.) {
        return;
    }
    let playing = v.app.player.playing.iter().filter(|p| p.kind != PlayingKind::Ad).map(|p| p.item.uri());
    let keeps = |uri: &&Uri| uri.kind().can_be_curated();
    let items: Arc<[Uri]> = playing.chain(rows.iter().map(|r| r.item.uri())).filter(keeps).cloned().collect();
    if items.is_empty() {
        return;
    }
    v.local.extensions.built_in.queue_saved = Some(now);
    let day = i32::try_from(v.local.today()).ok().and_then(|d| time::Date::from_julian_day(2_440_588 + d).ok());
    let name = put("Queue of {0}", &day.map_or(String::new(), |day| crate::words::event_day(&day.to_string())));
    v.act(Action::Do(gravify_state::Change::CreatePlaylist { name: name.into(), items, folder: None, private: true }));
}

/// For how long the songs that are listed still play.
fn queue_time(ui: &mut Ui, v: &mut View, area: Rect, listed_ms: u64) {
    let player = &v.app.player;
    let rest = player.duration_ms.saturating_sub(player.position_ms(ui.ctx.time));
    let minutes = (listed_ms + rest + 30_000) / 60_000;
    let time = match minutes / 60 {
        0 => count("{0} min", "{0} min", minutes),
        hours => format!("{} {}", count("{0} hr", "{0} hr", hours), count("{0} min", "{0} min", minutes % 60)),
    };
    ui.painter().icon(vec2(area.min.x + 8., area.center().y), 14., Icon::Clock, DARK.subdued);
    let mut text = put("{0} of music in the queue", &time);
    if v.text(ui, &text, Text::Small).size.x > area.width() - 24. {
        // Beside the button there is only room for the time. The clock says what it is.
        text = time;
    }
    line(
        ui,
        v,
        rect(area.min.x + 24., area.min.y, area.width() - 24., area.height()),
        &text,
        Text::Small,
        DARK.subdued,
    );
    v.mark(ui, "queue-time", area);
    if player.is_playing.get() {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs(30));
    }
}

fn info(song: &Track) -> String {
    match song.artist_names() {
        names if names.is_empty() => song.name.to_string(),
        names => format!("{} - {names}", song.name),
    }
}

/// Title and artists of what the menu is about. Only what is loaded is asked, and only for an open menu.
fn infos(v: &View, s: &Subject) -> Option<String> {
    if let ([_], false) = (&s.uris[..], s.artists.is_empty()) {
        let names: Vec<&str> = s.artists.iter().map(|a| &*a.name).collect();
        return Some(format!("{} - {}", s.name, names.join(", ")));
    }
    let store = &v.app.store;
    let mut known: HashMap<&Uri, &Track> = HashMap::new();
    let player = &v.app.player;
    let rows = player.queue.upcoming.iter().chain(player.queue.history.iter().flat_map(|h| h.iter()));
    let near = rows.map(|r| &r.item).chain(player.playing.iter().map(|p| &p.item)).filter_map(|item| item.as_track());
    known.extend(near.map(|song| (&song.uri, song)));
    match &v.app.page().route {
        Route::Playlist(id) => {
            if let Some(list) = store.playlists.view(&Uri::playlist(id)).ready() {
                known
                    .extend(list.rows.loaded().filter_map(|(_, i)| i.content.as_track()).map(|song| (&song.uri, song)));
            }
        }
        Route::Album(id) => {
            if let Some(list) = store.albums.view(&Uri::album(id)).ready() {
                known.extend(list.rows.loaded().map(|(_, song)| (&song.uri, song)));
            }
        }
        _ => {}
    }
    let lines: Vec<String> = s.uris.iter().filter_map(|uri| known.get(uri).map(|song| info(song))).collect();
    match (lines.len() == s.uris.len(), &s.uris[..]) {
        (true, _) => Some(lines.join("\n")),
        (false, [_]) if !s.name.is_empty() => Some(s.name.clone()),
        _ => None,
    }
}

pub(super) fn menu(v: &View, s: &Subject, entries: &mut Vec<Entry>) {
    let Some(uri) = s.uris.first() else { return };
    let app = v.app;
    let before = entries.len();
    let item = |label: String, action| Entry::Item { label, icon: None, enabled: true, action };
    let songs = s.uris.iter().all(|u| u.kind() == UriKind::Track);
    // A narrow player has no room for the button.
    if let Some(place) = playing_place(app).filter(|_| s.player && app.has(BuiltIn::JumpToSong)) {
        entries.push(item(t("Go to the playing song").into(), Action::Go(place)));
    }
    if app.has(BuiltIn::CopyInfo) && songs {
        if let Some(text) = infos(v, s) {
            entries.push(item(t("Copy title and artist").into(), Action::CopyInfo(text)));
        }
    }
    if app.has(BuiltIn::CopyLyrics) && s.uris.len() == 1 {
        // Of other songs they are not loaded, and nothing is asked for a menu.
        entries.extend(app.store.lyrics_of(uri).ready().and_then(|lyrics| copy_lyrics(v, lyrics)));
    }
    if app.has(BuiltIn::SongDetails) && s.uris.len() == 1 && matches!(uri.kind(), UriKind::Track | UriKind::Local) {
        let dialog = Dialog::SongDetails(uri.clone(), s.name.as_str().into());
        entries.push(item(t("Song details").into(), Action::ShowDialog(Some(dialog))));
    }
    if app.has(BuiltIn::SkipSongs) && s.uris.len() == 1 && matches!(uri.kind(), UriKind::Track | UriKind::Artist) {
        let skip = &app.settings.built_in.skip;
        let one = |uri: &Uri, name: &str, list: &[(Uri, String)]| {
            let on = list.iter().any(|(u, _)| u == uri);
            let label = put(if on { "Stop skipping {0}" } else { "Always skip {0}" }, name);
            let change = Change::Skip { uri: uri.clone(), name: name.into(), on: !on };
            item(label, Action::Set(Setting::BuiltIn(change)))
        };
        let mut choices = Vec::new();
        if uri.kind() == UriKind::Track {
            choices.push(one(uri, &s.name, &skip.songs));
            choices.extend(s.artists.iter().map(|a| one(&a.uri, &a.name, &skip.artists)));
        } else {
            choices.push(one(uri, &s.name, &skip.artists));
        }
        entries.push(Entry::Sub { label: t("Skip songs").into(), icon: None, entries: choices });
    }
    if app.has(BuiltIn::Duplicates)
        && s.uris.len() == 1
        && (uri.is_liked_songs()
            || uri.kind() == UriKind::Playlist && crate::menus::may(app, uri, gravify_state::music::editable))
    {
        let dialog = Dialog::Duplicates { playlist: uri.clone(), found: None };
        entries.push(item(t("Remove duplicates").into(), Action::ShowDialog(Some(dialog))));
    }
    if before > 0 && entries.len() > before {
        entries.insert(before, Entry::Line);
    }
}

/// Liked Songs has no uids. There is every uri only once.
fn liked(song: &Track) -> PlaylistItem {
    PlaylistItem {
        uid: song.uri.as_str().into(),
        added_at: None,
        added_by: None,
        content: PlaylistItemContent::Track(Box::new(song.clone())),
        mix: Default::default(),
    }
}

/// While the dialog for duplicates is open: loads the rest of the list, then looks on another thread. An old list is read
/// again first, because the other copy of a song may be gone from it by now.
pub(crate) fn look_for_duplicates(ctx: &mut Context, v: &mut View) {
    let Some(Dialog::Duplicates { playlist, found: None }) = &v.app.dialog else {
        v.local.extensions.built_in.search = None;
        return;
    };
    let now = ctx.time;
    type Look = Box<dyn FnOnce() -> Option<Found> + Send>;
    let (query, state): (_, Option<Result<Look, _>>) = if playlist.is_liked_songs() {
        let list = v.app.store.liked.view(&()).ready();
        let state = list.and_then(|list| match list.rows.is_complete() {
            false => Some(Err(list.rows.missing())),
            true if !v.app.store.liked.is_fresh(&(), now) => None,
            true => {
                let rows = list.rows.clone();
                Some(Ok(Box::new(move || {
                    let items: Vec<_> = rows.loaded().map(|(_, song)| liked(song)).collect();
                    Some(duplicates(&items).into())
                }) as Look))
            }
        });
        (Query::LikedSongs(0), state)
    } else {
        let list = v.app.store.playlists.view(playlist).ready();
        let state = list.and_then(|list| match list.rows.is_complete() {
            false => Some(Err(list.rows.missing())),
            true if !v.app.store.playlists.is_fresh(playlist, now) => None,
            true => {
                let rows = list.rows.clone();
                Some(Ok(Box::new(move || Some(duplicates(rows.loaded().map(|(_, item)| item)).into())) as Look))
            }
        });
        (Query::Playlist(playlist.clone(), 0), state)
    };
    let ask = match state {
        None => {
            // The old list counts as there, so nobody wakes the window when it can be read again after a failure.
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            Err(Action::Want(query))
        }
        Some(Err(missing)) => Err(Action::WantRows(query, missing)),
        Some(Ok(look)) => Ok(look),
    };
    let look = match ask {
        Ok(look) => look,
        Err(ask) => {
            // What was found in the list before this one does not count.
            v.local.extensions.built_in.search = None;
            return v.act(ask);
        }
    };
    let search = &mut v.local.extensions.built_in.search;
    if search.as_ref().is_none_or(|(of, _)| of != playlist) {
        *search = Some((playlist.clone(), Job::start(look)));
    }
    let Some((_, job)) = search else { return };
    match job.poll() {
        Progress::Done(found) => {
            let dialog = Dialog::Duplicates { playlist: playlist.clone(), found: Some(found) };
            v.act(Action::ShowDialog(Some(dialog)));
        }
        _ => ctx.request_repaint(),
    }
}

/// The list the page is about.
pub(crate) fn open_list(app: &App) -> Option<Uri> {
    match &app.page().route {
        Route::Playlist(id) => Some(Uri::playlist(id)),
        Route::Album(id) => Some(Uri::album(id)),
        Route::LikedSongs => Some(Uri::liked_songs()),
        _ => None,
    }
}

/// The rows of a list for a thread, or what has to be loaded before.
fn rows_of<T: Clone + Send + Sync + 'static>(
    rows: &Rows<T>,
    query: Query,
    song: fn(&T) -> Option<&Uri>,
) -> Result<Box<dyn FnOnce() -> Vec<Uri> + Send>, Box<Action>> {
    if !rows.is_complete() {
        if rows.any_failed() {
            // Half of a list is not played, and nobody waits for a page that does not come.
            let message = Message::Failed(Failure::Other);
            return Err(Box::new(Action::RowNotice { message, undo: None }));
        }
        return Err(Box::new(Action::WantRows(query, rows.missing())));
    }
    let rows = rows.clone();
    Ok(Box::new(move || rows.loaded().filter_map(|(_, row)| song(row)).cloned().collect()))
}

/// While a list waits for the fair shuffle: loads the rest of it, then mixes it on another thread. Leaving its page
/// gives up.
pub(crate) fn shuffle_list(ctx: &mut Context, v: &mut View) {
    let Some(list) = v.app.to_shuffle.clone() else {
        v.local.extensions.built_in.mixing = None;
        return;
    };
    let stop = |v: &mut View| v.act(Action::BuiltIn(Intent::Shuffle(None)));
    if open_list(v.app).as_ref() != Some(&list) {
        return stop(v);
    }
    if !v.app.has(BuiltIn::FairShuffle) {
        return stop(v);
    }
    let store = &v.app.store;
    let rows = if list.is_liked_songs() {
        match store.liked.view(&()) {
            gravify_state::View::Ready(l) => rows_of(&l.rows, Query::LikedSongs(0), |s| s.playable.then_some(&s.uri)),
            gravify_state::View::Waiting => Err(Box::new(Action::Want(Query::LikedSongs(0)))),
            gravify_state::View::Failed(_) => return stop(v),
        }
    } else if list.kind() == UriKind::Album {
        match store.albums.view(&list) {
            gravify_state::View::Ready(l) => {
                rows_of(&l.rows, Query::Album(list.clone(), 0), |s| s.playable.then_some(&s.uri))
            }
            gravify_state::View::Waiting => Err(Box::new(Action::Want(Query::Album(list.clone(), 0)))),
            gravify_state::View::Failed(_) => return stop(v),
        }
    } else {
        match store.playlists.view(&list) {
            gravify_state::View::Ready(l) => rows_of(&l.rows, Query::Playlist(list.clone(), 0), |row| {
                let playable = match &row.content {
                    PlaylistItemContent::Track(song) => song.playable,
                    PlaylistItemContent::Episode(episode) => episode.playable,
                };
                playable.then(|| row.content.uri())
            }),
            gravify_state::View::Waiting => Err(Box::new(Action::Want(Query::Playlist(list.clone(), 0)))),
            gravify_state::View::Failed(_) => return stop(v),
        }
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(ask) => {
            if matches!(*ask, Action::RowNotice { .. }) {
                stop(v);
            }
            return v.act(*ask);
        }
    };
    let mixing = &mut v.local.extensions.built_in.mixing;
    if mixing.as_ref().is_none_or(|(of, _)| *of != list) {
        let start = move || {
            use std::hash::{BuildHasher, Hasher};
            let mut songs = rows();
            // Another number at every call, from the system.
            let seed = std::hash::RandomState::new().build_hasher().finish();
            gravify_state::builtin::shuffle(&mut songs, seed);
            Some(songs.into())
        };
        *mixing = Some((list.clone(), Job::start(start)));
    }
    let Some((_, job)) = mixing else { return };
    match job.poll() {
        Progress::Done(songs) => v.act(Action::BuiltIn(Intent::Shuffled(list, songs))),
        _ => ctx.request_repaint(),
    }
}

/// The entry that copies a whole song. Lines without a word are the pauses between verses.
pub(crate) fn copy_lyrics(v: &View, lyrics: &gravify_model::Lyrics) -> Option<Entry> {
    let words: Vec<&str> =
        lyrics.lines.iter().map(|line| if is_pause(&line.words) { "" } else { &*line.words }).collect();
    let on = v.app.has(BuiltIn::CopyLyrics) && words.iter().any(|line| !line.is_empty());
    let text = words.join("\n");
    on.then(|| Entry::Item {
        label: t("Copy all lyrics").into(),
        icon: Some(Icon::Copy),
        enabled: true,
        action: Action::CopyLyrics(text.trim().into()),
    })
}

/// The menu of a line in the classic view, which has none in the official client.
pub(crate) fn lyric_menu(ui: &Ui, v: &mut View, lyrics: &gravify_model::Lyrics, line: usize) {
    let (Some(at), Some(all)) = (ui.ctx.input.pointer, copy_lyrics(v, lyrics)) else { return };
    let words = lyrics.lines[line].words.to_string();
    let one = Entry::Item {
        label: t("Copy line").into(),
        icon: Some(Icon::Copy),
        enabled: !words.is_empty(),
        action: Action::CopyLyrics(words),
    };
    v.local.menu = Some(widgets::Open { at, entries: vec![one, all], since: ui.ctx.time });
}

/// More orders for the list that is open. Tempo and key are asked for at once and once, so only for as many songs as fit
/// into one question.
pub(crate) fn orders(v: &View) -> Vec<(Sort, &'static str, bool)> {
    if !v.app.has(BuiltIn::MoreOrders) {
        return Vec::new();
    }
    fn count<T: Item>(audio: &gravify_state::store::Audio, rows: &Rows<T>) -> (bool, usize) {
        let plays = rows.loaded().any(|(_, row)| row.plays().is_some());
        // Those of this PC cost the server nothing.
        let known = |song: &Uri| song.kind() == UriKind::Local || !audio.misses(song);
        let known = rows.loaded().filter(|(_, row)| known(row.content().0)).count();
        (plays, rows.len() - known.min(rows.len()))
    }
    let store = &v.app.store;
    let found = match &v.app.page().route {
        Route::Playlist(id) => {
            store.playlists.view(&Uri::playlist(id)).ready().map(|list| count(&store.audio, &list.rows))
        }
        _ => store.liked.view(&()).ready().map(|list| count(&store.audio, &list.rows)),
    };
    let (plays, unknown) = found.unwrap_or_default();
    let few = unknown <= gravify_state::store::AUDIO_BATCH;
    let mut orders = vec![(Sort::Tempo, "Tempo", few), (Sort::Key, "Key", few)];
    if plays {
        orders.insert(0, (Sort::Plays, "Plays", true));
    }
    orders
}

/// Home without anything that is spoken.
pub(crate) fn music_only(home: &HomePage) -> HomePage {
    let talk = |card: &EntityCard| {
        matches!(card.kind, UriKind::Show | UriKind::Episode | UriKind::Audiobook | UriKind::Chapter | UriKind::Author)
            || card.episode.is_some()
    };
    let mut home = home.clone();
    home.chips.retain(|c| !c.id.contains("podcast") && !c.id.contains("audiobook"));
    for section in &mut home.sections {
        section.items.retain(|card| !talk(card));
    }
    home.sections.retain(|s| !s.items.is_empty());
    home
}

/// Returns whether a key was one of these.
pub(crate) fn vim(ctx: &mut Context, v: &mut View) {
    if !v.app.has(BuiltIn::VimKeys) {
        return;
    }
    let half = ctx.screen.height() * 0.4;
    for (key, m) in ctx.input.keys.clone() {
        let Key::Char(c) = key else { continue };
        if m.ctrl || m.alt || m.command || m.system {
            continue;
        }
        let by = match c.to_ascii_lowercase() {
            'j' => 120.,
            'k' => -120.,
            'd' => half,
            'u' => -half,
            'g' if m.shift || c == 'G' => ENDS,
            'g' => -ENDS,
            'h' | 'l' => {
                let step = if c.eq_ignore_ascii_case(&'h') { -1 } else { 1 };
                if ctx.input.take_key(key) && !ctx.input.repeat && v.app.history.can_go(step) {
                    v.act(Action::Travel(step));
                }
                continue;
            }
            _ => continue,
        };
        if ctx.input.take_key(key) {
            *v.local.scroll_by.get_or_insert(0.) += by;
            ctx.request_repaint();
        }
    }
}

/// Further than any page is high.
const ENDS: f32 = 1e8;

/// The time that is left, for the button of the sleep timer.
pub(crate) fn sleep_tip(v: &View, now: f64) -> String {
    match v.app.timer_until {
        Some(until) => format!("{} {}", t("Sleep timer"), clock((until - now).max(0.).ceil() as u64 * 1000)),
        None => t("Sleep timer").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::HomeSection;

    #[test]
    fn home_without_podcasts_keeps_the_music_of_a_mixed_shelf() {
        let card = |uri: Uri| EntityCard { kind: uri.kind(), uri, ..Default::default() };
        let shelf = |items: Vec<EntityCard>| HomeSection { items, ..Default::default() };
        let home = HomePage {
            sections: vec![
                shelf(vec![card(Uri::album("a")), card(Uri::show("s"))]),
                shelf(vec![card(Uri::episode("e")), card(Uri::show("s"))]),
            ],
            ..Default::default()
        };
        let music = music_only(&home);
        assert_eq!(music.sections.len(), 1);
        assert_eq!(music.sections[0].items, [card(Uri::album("a"))]);
    }
}
