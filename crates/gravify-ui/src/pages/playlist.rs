//! Behavior: docs/spec/playlist-page.md and track-row.md.
use super::music::{self, Bar, Facts, Lead};
use crate::dialogs;
use crate::job::{Job, Progress};
use crate::menus::Subject;
use crate::selection::{Caps, Selection};
use crate::theme::{radius, Text, DARK, GREEN};
use crate::view::View;
use crate::widgets::{self, Column, Entry, Fill, Header, Size, Song, TopBar, TrackList};
use crate::words::{count, put, t};
use crate::Icon;
use gravify_model::{Playlist, PlaylistPosition as Position, Track, Uri, UriKind};
use gravify_state::app::Dialog;
use gravify_state::music::{editable, moved, owns, pasted, Filter, Gaps, Item, Order as RowOrder, Setting, Sort};
use gravify_state::{Action, Change, Command, Failure, Message, Query, Rows};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

const LIST: &[Column] = &[Column::Index, Column::Title, Column::Album, Column::AddedAt, Column::Duration];
const COMPACT: &[Column] =
    &[Column::Index, Column::Title, Column::Artist, Column::Album, Column::AddedAt, Column::Duration];
const CAPS: Caps = Caps { multiple: true, select_mode: false };

pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri) {
    v.mark(ui, "playlist-page", ui.available());
    v.act(Action::Want(Query::Account));
    let username = v.app.store.account.view(&()).ready().map_or("", |a| a.username.as_ref());
    let query = Query::Playlist(uri.clone(), 0);
    widgets::view(ui, v, query.clone(), v.app.store.playlists.view(uri), |ui, v, it| {
        let p = &it.info;
        let owner = owns(p, username);
        let edit = editable(p, username);
        let play = ordered_play(v, uri, music::play(v, uri));
        let banner = p.banner();
        let art = if banner && !p.header_image.is_empty() { &p.header_image } else { &p.images };
        let shades = widgets::shades(v, art);
        if v.app.online && !it.rows.is_empty() {
            v.act(Action::Want(Query::Mix(uri.clone())));
        }
        let bar = TopBar {
            title: &p.name,
            play: (!it.rows.is_empty()).then_some(play.clone()),
            color: p.color,
            shades,
            from: if banner { ui.ctx.screen.height() * 0.4 } else { music::top(ui) },
            about: Some(uri),
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let over = match p.public {
                Some(true) => t("Public Playlist"),
                Some(false) => t("Private Playlist"),
                None => t("Playlist"),
            };
            let head = Header {
                images: art,
                kind: UriKind::Playlist,
                color: p.color,
                shades,
                over,
                title: &p.name,
                description: Some(&p.description),
            };
            let start = ui.next_pos();
            let mut facts = Facts {
                list: Vec::new(),
                color: match shades.and_then(|s| s.quiet) {
                    _ if banner => DARK.text,
                    // It is made for the shades as they are, which a theme mixes with its own ground.
                    Some(quiet) if crate::theme::is_original() => widgets::solid(quiet),
                    _ => crate::theme::HAIR.alpha(0.7),
                },
                keep_dot: false,
            };
            if let Some(n) = p.followers.filter(|n| *n > 0) {
                facts.list.push((Lead::Dot, count("{0} save", "{0} saves", n)));
            }
            if !it.rows.is_empty() {
                music::songs(&mut facts.list, it.rows.len() as u64, p.total_duration_ms);
            }
            let named = p.made_for.as_ref().unwrap_or(&p.owner);
            // An attribute names the listener by username alone. The account knows the name to show.
            let account = v.app.store.account.view(&()).ready().filter(|a| a.username == named.username);
            let name: &str = match account {
                Some(a) if named.display_name.is_empty() => &a.display_name,
                _ if named.display_name.is_empty() => &named.username,
                _ => &named.display_name,
            };
            // The portrait belongs to the owner, also in front of the name of the listener.
            let mine = v.app.store.account.view(&()).ready().filter(|a| a.username == p.owner.username);
            let portrait = mine.map_or(&p.owner.images, |a| &a.images);
            let made = (p.made_for.is_some() || p.seed_mix()).then(|| t("Made for"));
            let invite = owner && v.app.online;
            let size = widgets::metadata_size(ui.available_width());
            let mut names = size + 4. + v.text(ui, name, Text::SmallBold).size.x;
            names += if invite { size - 1. } else { 0. };
            names += made.map_or(0., |s| v.text(ui, s, Text::Small).size.x + 4.);
            let wrap = !banner && facts.wrap(ui, v, names, music::beside_cover(ui));
            let cover = widgets::header_rows(ui, v, &head, wrap, banner, |ui, v, start, width| {
                let mut first = start;
                if invite {
                    let place = Rect::from_min_size(vec2(start.x.round(), start.y.round()), Vec2::splat(size));
                    let id = ui.make_id("invite-circle");
                    ui.focusable(id);
                    let r = ui.interact(id, place, Sense::Click);
                    if r.hovered {
                        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
                    }
                    let lit = crate::hover::fade(ui.ctx, id, r.hovered);
                    let back = crate::theme::HAIR.alpha(0.1 + 0.08 * lit);
                    let ink = DARK.subdued.lerp(DARK.text, lit);
                    ui.painter().fill(place, Corner::Circular(size / 2.), back);
                    ui.painter().icon(place.center(), 12., Icon::Plus, ink);
                    if ui.ctx.shows_focus(id) {
                        ui.painter().stroke(place.expand(2.), Corner::Circular(size / 2. + 2.), 2., DARK.text);
                    }
                    let tip = put("Invite collaborators to {0}", &p.name);
                    v.tip(ui, &r, &tip);
                    v.mark(ui, "invite-circle", place);
                    if r.clicked {
                        v.act(Action::InviteCollaborators(uri.clone()));
                    }
                    // The portrait touches the circle.
                    first.x += size - 1.;
                }
                let mut at = music::creator(ui, v, first, portrait, UriKind::User);
                if let Some(made) = made {
                    at.x += v.write(ui, at, made, Text::Small, crate::theme::HAIR.alpha(0.7)).x + 4.;
                }
                let line = if let Some(user) = &named.uri {
                    widgets::link(ui, v, "owner", at, name, Text::SmallBold, DARK.text, width, user)
                } else {
                    v.write(ui, at, name, Text::SmallBold, DARK.text)
                };
                v.mark(ui, "creator-link", Rect::from_min_size(at, line));
                facts.draw(ui, v, vec2(start.x, at.y), at.x + line.x - start.x, width);
            });
            let title = rect(
                cover.max.x,
                start.y,
                (start.x + ui.available_width() - cover.max.x).max(0.),
                (cover.max.y - start.y - 32.).max(0.),
            );
            for (id, place) in [("playlist-image", cover), ("edit-title", title)] {
                if !place.is_positive() {
                    continue;
                }
                if !owner && id == "playlist-image" {
                    let r = music::entity(ui, v, place, id, uri, &p.name, true);
                    dialogs::cover::source(ui, v, &r, &p.images, UriKind::Playlist, *radius::BASE, uri, &p.name);
                } else if !owner {
                    music::label(ui, v, place, id, uri, &p.name, true)
                } else if music::entity(ui, v, place, id, uri, &p.name, true).clicked {
                    v.local.overlay.by_title = id == "edit-title";
                    v.act(Action::ShowDialog(Some(Dialog::EditPlaylist(uri.clone()))));
                    if id == "playlist-image" {
                        v.act(Action::ChooseCover);
                    }
                }
            }
            Bar::new(ui, v).strip(ui, v, |actions, ui, v| {
                if !it.rows.is_empty() {
                    actions.primary(ui, v, play, true);
                    actions.feed(ui, v, feed_picture(p, &it.rows), p.feed_uri.as_ref(), &p.name);
                    actions.shuffle(ui, v, uri, &p.name);
                    if !owner
                        && matches!(super::playlist_mix::foreign_mix(&p.mix), gravify_model::MixAction::AutoMix(_))
                    {
                        super::playlist_mix::action_bar_mix_button(actions, ui, v, p);
                    }
                }
                if !owner {
                    let on = music::saved(v, uri, None);
                    actions.add(ui, v, uri, on)
                }
                if owner && v.app.online {
                    let tip = put("Invite collaborators to {0}", &p.name);
                    if actions.icon(ui, v, "invite-button", Icon::PersonPlus, false, true, &tip).clicked {
                        v.act(Action::InviteCollaborators(uri.clone()));
                    }
                }
                actions.more(ui, v, uri, &p.name);
                if !it.rows.is_empty() {
                    actions.x = controls(ui, v, actions, false);
                }
            });
            if edit {
                let track = |(_, r): (_, &gravify_model::PlaylistItem)| r.content.uri().kind() == UriKind::Track;
                let has_spotify_tracks =
                    !it.rows.is_empty() && it.rows.whole().is_none_or(|rows| rows.loaded().any(track));
                toolbar(ui, v, p, owner, has_spotify_tracks);
            }
            if !it.rows.is_empty() {
                table(ui, v, uri, &it.rows, query, edit.then_some(p));
                smart_shuffle(ui, v, uri);
            } else if !edit {
                music::heading(ui, v, t("It's pretty quiet here"));
            } else if music::keys_free(ui, v) {
                keys(ui, v, uri, Some(p), |_| None);
            }
            if edit {
                curation(ui, v, p, it.rows.is_empty());
                drop_items(ui, v, p);
            }
            ui.space(32.);
        });
    });
}

/// Uses `watchFeedEntrypoint.thumbnailImage` when present; otherwise falls back to the cover (or first track for mosaics).
fn feed_picture<'a>(p: &'a Playlist, rows: &'a Rows<gravify_model::PlaylistItem>) -> &'a gravify_model::ImageSet {
    if !p.feed.is_empty() {
        return &p.feed;
    }
    let tiles = p.images.largest().is_some_and(|url| url.contains("://mosaic"));
    let first = rows.get(0).and_then(|row| row.content.as_track()).filter(|t| tiles && !t.images.is_empty());
    first.map_or(&p.images, |t| &t.images)
}

/// Pills between the buttons and the songs of a list that can be changed.
fn toolbar(ui: &mut Ui, v: &mut View, p: &Playlist, owner: bool, has_tracks: bool) {
    let side = music::side(ui.available_width());
    let area = ui.allocate(vec2(ui.available_width(), 42.));
    let mut at = vec2((area.min.x + side).round(), area.min.y.round());
    v.mark(ui, "playlist-toolbar", area);
    let clip = ui.clip;
    ui.clip = clip.intersect(area);
    let add = widgets::icon_chip(ui, v, "toolbar-add", at, Icon::Plus, t("Add"), true);
    v.mark(ui, "toolbar-add", add.rect);
    at.x = add.rect.max.x + 8.;
    if add.clicked {
        v.local.music.finding = !v.local.music.finding;
        ui.ctx.request_repaint();
    }
    if has_tracks {
        let mix = super::playlist_mix::toolbar_mix_button(ui, v, p, at);
        at.x = mix.rect.max.x + 8.;
    }
    if owner {
        let details = widgets::icon_chip(ui, v, "toolbar-details", at, Icon::PencilLong, t("Name & details"), true);
        v.mark(ui, "toolbar-details", details.rect);
        if details.clicked {
            v.act(Action::ShowDialog(Some(Dialog::EditPlaylist(p.uri.clone()))));
        }
    }
    ui.clip = clip;
}

fn smart_shuffle(ui: &mut Ui, v: &mut View, uri: &Uri) {
    let player = &v.app.player;
    if player.shuffle.get() != gravify_state::Shuffle::Smart || !player.context.as_ref().is_some_and(|c| &c.uri == uri)
    {
        return;
    }
    let upcoming = player.upcoming().iter().filter(|row| row.source == gravify_state::QueueSource::Suggestion);
    for (index, row) in upcoming.enumerate() {
        if index == 0 {
            ui.space(24.);
            music::heading(ui, v, t("Smart Shuffle"));
        }
        let area = ui.allocate(vec2(ui.available_width(), 64.)).shrink2(vec2(music::side(ui.available_width()), 0.));
        if area.intersects(&ui.clip) {
            ui.in_rect(("suggestion", &row.uid), area, |ui| {
                crate::panel::queue::suggestion(ui, v, area, row, index);
            });
        }
    }
}

pub(super) fn ordered_play(v: &View, uri: &Uri, play: (bool, Action)) -> (bool, Action) {
    if let Some(order) = &v.local.music.order {
        if !order.items.is_empty() && !matches!(play.1, Action::TogglePlay) {
            return (
                false,
                Action::Player(Command::PlayItems {
                    context: Some(uri.clone()),
                    items: order.items.clone(),
                    start: 0,
                    shuffle: None,
                }),
            );
        }
    }
    play
}

pub(super) fn controls(ui: &mut Ui, v: &mut View, bar: &Bar, liked: bool) -> f32 {
    let modes = [
        (Sort::Custom, t("Custom order")),
        (Sort::Title, t("Title")),
        (Sort::Artist, t("Artist")),
        (Sort::Album, t("Album")),
        (Sort::Added, if liked { t("Recently added") } else { t("Date added") }),
        (Sort::Duration, t("Duration")),
    ];
    let state = &v.app.music;
    let label = |by| match by {
        Sort::Plays => t("Plays"),
        Sort::Tempo => t("Tempo"),
        Sort::Key => t("Key"),
        _ => modes.iter().find(|(s, _)| *s == by).unwrap().1,
    };
    let current = if liked && state.by == Sort::Custom { Sort::Added } else { state.by };
    let icon = if state.compact { Icon::Compact } else { Icon::List };
    let entries = |v: &View| {
        let mixed = !liked
            && matches!(&v.app.page().route, gravify_state::Route::Playlist(id)
                if v.app.store.playlists.view(&Uri::playlist(id)).ready().is_some_and(|l| l.info.mix.is_active()));
        let descending = v.app.music.descending;
        let mut entries = vec![Entry::Title("Sort by")];
        let orders = modes
            .into_iter()
            .filter(|(s, _)| !liked || *s != Sort::Custom)
            .map(|(s, name)| super::playlist_mix::sort_entry(name, s, current, descending, liked, mixed));
        entries.extend(orders);
        for (by, name, on) in crate::extensions::built_in::orders(v) {
            let mut entry = super::playlist_mix::sort_entry(t(name), by, current, descending, liked, mixed);
            if !on {
                let label = format!("{} ({})", t(name), t("100 songs at most"));
                entry = Entry::Item { label, icon: None, enabled: false, action: Action::ShowDialog(None) };
            }
            entries.push(entry);
        }
        entries.extend(music::views(Setting::Compact));
        entries
    };
    find_and_sort(ui, v, bar, if liked { 0. } else { 8. }, (label(current), icon), entries)
}

/// The field to search in a list, and the button for its order. Returns where they end.
pub(super) fn find_and_sort(
    ui: &mut Ui,
    v: &mut View,
    bar: &Bar,
    gap: f32,
    (label, icon): (&str, Icon),
    entries: impl FnOnce(&View) -> Vec<Entry>,
) -> f32 {
    let room = bar.remaining();
    let search = ui.make_id("search width");
    let field_width = crate::motion::transition(
        ui.ctx,
        search,
        if v.local.music.searching { 188. } else { 32. },
        crate::motion::PLAYLIST_SEARCH,
        crate::motion::Curve::EASE_OUT,
    );
    let left = room.min.x + field_width + gap;
    let picker = music::picker(ui, v, rect(left, room.min.y, (room.max.x - left).max(32.), room.height()), label, icon);
    if picker.clicked {
        let entries = entries(v);
        music::menu_at_end(ui, v, picker.rect, entries);
    }
    let tip = t("Search in playlist");
    let center = vec2(picker.rect.min.x - gap - 16., bar.row.center().y);
    let open = !v.local.shell.owns_input() && ui.ctx.input.modifiers.command && ui.ctx.input.take_key(Key::Char('f'));
    let opened = !v.local.music.searching;
    if opened {
        let r = widgets::icon_button(ui, v, "find", center, Icon::Search, 16., false, true, tip);
        v.mark(ui, "search-button", r.rect);
        v.mark(ui, "expand-button", r.rect);
        if !r.clicked && !open {
            return picker.rect.max.x;
        }
        v.local.music.searching = true;
    }
    let escape = ui.ctx.input.take_key(Key::Escape);
    let place = rect(picker.rect.min.x - gap - field_width, center.y - 16., field_width, 32.);
    v.mark(ui, "searchbox", place);
    let mut text = std::mem::take(&mut v.local.music.filter);
    let before = text.clone();
    let focus = open || opened;
    let r = music::field(ui, v, place, tip, &mut text, focus);
    if escape {
        text.clear();
        ui.ctx.set_focus(None)
    }
    if escape || (!r.focused && !focus && text.is_empty()) {
        v.local.music.searching = false
    }
    if before != text {
        if !text.is_empty() {
            v.local.selection = None;
        }
        // It was meant for the rows that were shown then.
        v.local.music.all = false;
        ui.ctx.request_repaint();
    }
    v.local.music.filter = text;
    picker.rect.max.x
}

/// Rows, and the order they are in.
type Shown<T> = (Arc<Held<T>>, Option<Arc<RowOrder>>);

/// `old` is what is on screen now, if that is another version of the list.
fn sort<T: Item + Clone + Send + Sync + 'static>(
    ui: &mut Ui,
    v: &mut View,
    rows: &Rows<T>,
    filter: Filter,
    old: Option<Shown<T>>,
) -> bool {
    if !filter.active() {
        return true;
    }
    let local = &mut v.local.music;
    if local.order.as_ref().is_some_and(|o| o.revision == rows.revision() && o.filter == filter) {
        return true;
    }
    if let Some(job) = &mut local.sorting {
        match job.poll() {
            Progress::Done((result, moves)) if result.revision == rows.revision() && result.filter == filter => {
                local.sorting = None;
                local.moves = moves;
                // Those that were asked for already are not asked for again.
                let ask = result.unknown.iter().filter(|song| v.app.store.audio.misses(song));
                let (here, there): (Vec<_>, Vec<_>) = ask.partition(|song| song.kind() == UriKind::Local);
                // The server is asked once. This PC listens to its songs one after the other.
                for (songs, most) in [(there, gravify_state::store::AUDIO_BATCH), (here, usize::MAX)] {
                    if (1..=most).contains(&songs.len()) {
                        v.act(Action::Want(Query::TrackAudio(songs.into_iter().cloned().collect())));
                    }
                }
                remap(v, Some(Arc::new(result)), rows.len());
                return true;
            }
            Progress::Busy => {
                ui.ctx.request_repaint();
                return false;
            }
            _ => local.sorting = None,
        }
    }
    let snapshot = rows.clone();
    let ranks = if filter.by.by_sound() { v.app.store.audio.ranks(filter.by) } else { Default::default() };
    local.sorting = Some(Job::start(move || {
        let order = RowOrder::build_by(&snapshot, filter, |song| ranks.get(song).copied())?;
        let moves = old.map(|(held, old)| Moves::new(&held, old, &snapshot, &order));
        Some((order, moves))
    }));
    ui.ctx.request_repaint();
    false
}

fn remap(v: &mut View, next: Option<Arc<RowOrder>>, len: usize) {
    let old = std::mem::replace(&mut v.local.music.order, next);
    let new = &v.local.music.order;
    let gaps = &v.local.music.gaps;
    let size = new.as_ref().map_or(len - gaps.len(), |o| o.indices.len());
    if let Some((_, sel)) = &mut v.local.selection {
        sel.remap(size, |i| {
            let source = match &old {
                Some(o) => *o.indices.get(i)?,
                None => gaps.source(i),
            };
            match new {
                Some(o) => o.position(source),
                None => gaps.shown(source),
            }
        });
    }
}

/// The rows that are on screen, to find them again in a newer version of the list.
struct Held<T> {
    rows: Rows<T>,
    gaps: Gaps,
}

impl<T: Item> Held<T> {
    fn count(&self, order: Option<&RowOrder>) -> usize {
        order.map_or(self.rows.len() - self.gaps.len(), |o| o.indices.len())
    }

    fn get(&self, order: Option<&RowOrder>, i: usize) -> Option<&T> {
        self.rows.get(order.map_or_else(|| Some(self.gaps.source(i)), |o| o.indices.get(i).copied())?)
    }

    /// Where the rows that are shown at `places` go when `new` is shown instead, with its row at `at` in place `shown(at)`.
    fn moved(
        &self,
        order: Option<&RowOrder>,
        places: &[usize],
        new: &Rows<T>,
        shown: impl Fn(usize) -> Option<usize>,
    ) -> HashMap<usize, usize> {
        let source = |i: usize| order.map_or_else(|| Some(self.gaps.source(i)), |o| o.indices.get(i).copied());
        let to = moved(&self.rows, new, places.iter().filter_map(|i| source(*i)));
        places.iter().filter_map(|i| Some((*i, shown(*to.get(&source(*i)?)?)?))).collect()
    }
}

/// Where each row goes that is on screen now, worked out together with the new order.
pub(crate) struct Moves {
    from: (u64, Option<Arc<RowOrder>>),
    new: (u64, Filter),
    to: Vec<Option<usize>>,
}

impl Moves {
    fn new<T: Item>(old: &Held<T>, order: Option<Arc<RowOrder>>, rows: &Rows<T>, new: &RowOrder) -> Self {
        let n = old.count(order.as_deref());
        let to = old.moved(order.as_deref(), &(0..n).collect::<Vec<_>>(), rows, |at| new.position(at));
        Self {
            from: (old.rows.revision(), order),
            new: (new.revision, new.filter.clone()),
            to: (0..n).map(|i| to.get(&i).copied()).collect(),
        }
    }

    fn fits<T>(&self, old: &Held<T>, order: Option<&Arc<RowOrder>>, new: Option<&Arc<RowOrder>>) -> bool {
        self.from.0 == old.rows.revision()
            && self.from.1.as_ref().map(Arc::as_ptr) == order.map(Arc::as_ptr)
            && new.is_some_and(|new| new.revision == self.new.0 && new.filter == self.new.1)
    }
}

/// How far most of the first `most` rows go, or as many as the first of them if none are more.
fn together(ways: impl Iterator<Item = isize>, most: usize) -> isize {
    let ways: Vec<_> = ways.take(most).collect();
    let count = |way: isize| ways.iter().filter(|w| **w == way).count();
    ways.iter().rev().copied().max_by_key(|way| count(*way)).unwrap_or(0)
}

pub(super) fn table<T: Item + Clone + Send + Sync + 'static>(
    ui: &mut Ui,
    v: &mut View,
    uri: &Uri,
    newest: &Rows<T>,
    query: Query,
    edit: Option<&Playlist>,
) where
    for<'a> Song<'a>: From<&'a T>,
{
    if let Some(gone) = v.local.music.leaving.take() {
        std::thread::spawn(move || drop(gone));
    }
    // An order needs all rows. While newer ones are on their way it goes by those from before.
    let local = &v.local.music;
    let arranged = local.tag.is_some() || v.app.music.by != Sort::Custom || !local.filter.trim().is_empty();
    let rows = newest.whole().filter(|_| arranged).unwrap_or(newest);
    let held = local.held.clone().and_then(|held| held.downcast::<Held<T>>().ok());
    // The place of a row says nothing about it in another version of the list.
    let old = held.as_deref().filter(|held| held.rows.revision() != rows.revision());
    let old_order = local.order.clone();
    if v.local.music.gaps.revision != rows.revision() {
        v.local.music.gaps = Gaps::of(rows);
    }
    let gaps = v.local.music.gaps.clone();
    let state = &v.app.music;
    let filter = Filter {
        tag: v.local.music.tag.clone(),
        text: v.local.music.filter.clone(),
        by: state.by,
        descending: state.descending,
        sound: if state.by.by_sound() { v.app.store.audio.revision } else { 0 },
    };
    let keyboard = !v.local.music.searching && music::keys_free(ui, v);
    // Everything is selected as soon as all rows are here. What is selected until then is newer and wins, or the next
    // Delete would empty the playlist.
    let newer = v.local.selection.as_ref().is_some_and(|(of, selection)| of == uri && selection.count() > 0);
    if newer || keyboard && ui.ctx.input.key(Key::Escape) {
        v.local.music.all = false
    }
    if keyboard && ui.ctx.input.modifiers.command && ui.ctx.input.take_key(Key::Char('a')) {
        v.local.music.all = true;
        v.local.music.all_since = (ui.ctx.time, newest.revision());
        v.local.selection = None
    }
    if v.local.music.all && !newest.is_complete() {
        let since = &mut v.local.music.all_since;
        if since.1 != newest.revision() {
            *since = (ui.ctx.time, newest.revision());
        }
        let left = since.0 + crate::motion::MENU_WAITS - ui.ctx.time;
        if left > 0. {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        } else {
            // Later nobody expects it any more.
            v.local.music.all = false;
            v.act(Action::RowNotice { message: Message::Failed(Failure::Other), undo: None });
        }
    }
    // Keep the selected song in sight when leaving search. The source index
    // can be far from its position after the background sort completes.
    let leaving_search =
        filter.text.is_empty() && v.local.music.order.as_ref().is_some_and(|o| !o.filter.text.is_empty());
    let mut chosen = old.and_then(|_| v.local.selection.take());
    if !filter.active() && v.local.music.order.is_some() {
        remap(v, None, rows.len())
    }
    // The old rows stay on screen in this frame.
    let mut behind = false;
    if filter.active() || v.local.music.all {
        let missing = newest.missing();
        if newest.whole().is_some() && !newest.is_complete() {
            v.act(Action::WantRows(query.clone(), missing));
        }
        if newest.whole().is_none() {
            if old.is_some() {
                (v.local.music.order, v.local.selection) = (old_order, chosen);
            }
            let missing = rows.missing();
            v.act(Action::WantRows(query, missing.clone()));
            if rows.has_failed(missing.start) {
                let place = ui.allocate(vec2(ui.available_width(), 48.));
                if widgets::button(ui, v, "retry", place.min, t("Try again"), Fill::White, Size::Small).clicked {
                    v.act(Action::TryAgain)
                }
            } else {
                loading(ui, v);
            }
            return;
        }
        // With another tempo that is known by now, it is still the order somebody has chosen.
        let same = |o: &Arc<RowOrder>| Filter { sound: filter.sound, ..o.filter.clone() } == filter;
        behind = old_order.as_ref().is_some_and(|o| same(o) && (old.is_some() || o.revision == rows.revision()));
        let from = held.clone().filter(|_| old.is_some()).map(|held| (held, old_order.clone()));
        if sort(ui, v, rows, filter, from) {
            behind = false;
        } else if !behind {
            if old.is_some() {
                (v.local.music.order, v.local.selection) = (old_order, chosen);
            }
            loading(ui, v);
            return;
        }
    }
    let tall = crate::theme::row(if v.app.music.compact { 32. } else { 56. });
    let mixed =
        !uri.is_liked_songs() && v.app.store.playlists.view(uri).ready().is_some_and(|l| l.info.mix.is_active());
    if !behind && (old.is_some() || held.is_none()) {
        let new = Held { rows: rows.clone(), gaps: gaps.clone() };
        let order = v.local.music.order.clone();
        let moves = v.local.music.moves.take();
        if let Some(old) = old {
            let moves = moves.as_ref().filter(|m| m.fits(old, old_order.as_ref(), order.as_ref()));
            let moved = |places: &[usize]| -> HashMap<usize, usize> {
                if let Some(moves) = moves {
                    return places.iter().filter_map(|i| Some((*i, (*moves.to.get(*i)?)?))).collect();
                }
                let shown = |at| order.as_ref().map_or_else(|| new.gaps.shown(at), |o| o.position(at));
                old.moved(old_order.as_deref(), places, &new.rows, shown)
            };
            // The rows in view stay where they are, as far as they go the same way. One that somebody moves goes alone.
            let stays = match (&old_order, &order) {
                (Some(old), Some(new)) => Filter { sound: new.filter.sound, ..old.filter.clone() } == new.filter,
                (old, new) => old.is_none() && new.is_none(),
            };
            let stride = tall + if mixed && order.is_none() { widgets::tracks_mix::TRANSITION_HEIGHT } else { 0. };
            let first = ui.next_pos().y + widgets::rows_start(ui.available_width());
            let above = ((ui.clip.min.y - first) / stride).floor();
            let here = |i: usize| old.get(old_order.as_deref(), i);
            let mut near = Vec::new();
            if stays && above >= 1. {
                let end = above as usize + (ui.clip.height() / stride) as usize;
                near.extend((above as usize..end.max(above as usize + 40)).filter(|i| here(*i).is_some()));
            }
            let seen = near.len();
            near.extend(v.local.music.focus);
            let to = moved(&near);
            if let Some(next) = v.local.music.focus.and_then(|i| to.get(&i).copied()).filter(|_| stays) {
                if v.local.music.focus != Some(next) && v.local.music.row_focused {
                    // A row that was dragged with the pointer shows no ring at its new place.
                    v.local.music.focus_next = Some((next, ui.ctx.key_focus().is_some()));
                }
                v.local.music.focus = Some(next);
            }
            let in_view = (ui.clip.height() / stride).ceil() as usize + 1;
            let by = together(near[..seen].iter().filter_map(|i| Some(*to.get(i)? as isize - *i as isize)), in_view);
            if by != 0 {
                let top = v.local.scroll_to.unwrap_or(v.scroll.top);
                v.local.scroll_to = Some((top + by as f32 * stride).max(0.));
                ui.ctx.request_relayout();
            }
            // What was pressed is not what lies there now.
            let input = &ui.ctx.input;
            if (input.down || input.released) && ui.clip.contains(input.press_origin) && ui.ctx.dragged_id().is_none() {
                let at = (input.press_origin.y - first) / stride;
                let pressed = (at >= 0.).then_some(at as usize).filter(|i| *i < old.count(old_order.as_deref()));
                let id = |row: Option<&T>| row.map(|row| row.id().to_owned());
                if pressed.is_some_and(|i| id(here(i)) != id(new.get(order.as_deref(), i))) {
                    ui.ctx.cancel_press_on(ui.layer);
                }
            }
            if let Some((_, selection)) = &mut chosen {
                let n = new.count(order.as_deref());
                let own = old_order.is_none() && order.is_none();
                // What was chosen between two rows and never seen is another song in another version of the list.
                let unseen = |page: std::ops::Range<usize>| {
                    let first = old.gaps.shown_before(page.start);
                    selection.any_in(first..first + page.len())
                };
                if own && old.rows.version() != new.rows.version() && old.rows.absent().any(unseen) {
                    selection.clear();
                    selection.wait_at(None);
                    widgets::still_loading(v);
                }
                match new.rows.differing(&old.rows).filter(|_| own && old.gaps.is_empty() && new.gaps.is_empty()) {
                    Some(pages) => {
                        let places: Vec<_> = pages
                            .into_iter()
                            .flat_map(|page| selection.rows_from(page.start).take_while(move |i| *i < page.end))
                            .collect();
                        let to = moved(&places);
                        let to = places.iter().map(|i| (*i, to.get(i).copied()));
                        selection.shift(n, &to.filter(|(from, to)| *to != Some(*from)).collect::<Vec<_>>());
                    }
                    None => {
                        let to = moved(&selection.rows().collect::<Vec<_>>());
                        selection.remap(n, |i| to.get(&i).copied());
                    }
                }
                v.local.music.count = n;
            }
        }
        v.local.music.held = Some(Arc::new(new));
        if old.is_some() {
            v.local.music.leaving = Some(Box::new((held.clone(), old_order.clone(), moves)));
            ui.ctx.request_repaint();
        }
    }
    if chosen.is_some() {
        v.local.selection = chosen;
    }
    let rows = match old.filter(|_| behind) {
        Some(old) => {
            v.local.music.order = old_order;
            &old.rows
        }
        None => rows,
    };
    let order = v.local.music.order.clone();
    let n = order.as_ref().map_or(rows.len() - gaps.len(), |o| o.indices.len());
    if v.local.music.count != n {
        if let Some((_, selection)) = &mut v.local.selection {
            selection.remap(n, Some)
        }
        v.local.music.count = n;
    }
    let get = |i| {
        rows.get(match &order {
            Some(o) => *o.indices.get(i)?,
            None => gaps.source(i),
        })
        .map(Song::from)
    };
    if v.local.music.all && rows.is_complete() {
        let mut selection = Selection::new(n, CAPS);
        selection.select_all();
        v.local.selection = Some((uri.clone(), selection));
        v.local.music.all = false;
    }
    let transitions = mixed && order.is_none();
    let gap = if transitions { widgets::tracks_mix::TRANSITION_HEIGHT } else { 0. };
    // The rows move apart or together when the mixing changes or becomes known.
    let before = v.local.music.gap.replace(gap).unwrap_or(gap);
    let named = v.app.page().param("index").or(v.app.page().param("highlight")).is_some();
    let jump = &mut v.local.music;
    let stayed = jump.jumped && (*jump.landed.get_or_insert(v.scroll.top) - v.scroll.top).abs() < 1.;
    if before != gap && named && stayed && ui.ctx.time - jump.jumped_at < 3. {
        // The jump to the song in the address was meant for the other places.
        (v.local.music.jumped, v.local.music.checked) = (false, 0);
    }
    let settled = v.local.music.jumped;
    if order.is_none() {
        music::locate(ui, v, rows, &query, |x| x.content().0, (state.compact, gap), &[]);
    }
    // Otherwise the first row in view stays in view.
    if before != gap && settled && order.is_none() {
        let first = ui.next_pos().y + widgets::rows_start(ui.available_width());
        let above = ((ui.clip.min.y - first) / (tall + before)).floor();
        if above >= 1. {
            let to = v.local.scroll_to.unwrap_or(v.scroll.top);
            v.local.scroll_to = Some((to + above * (gap - before)).max(0.));
        }
    }
    let columns = if uri.is_liked_songs() {
        (if state.compact { COMPACT } else { LIST })
            .iter()
            .copied()
            .filter(|c| {
                let by = match c {
                    Column::Album => Sort::Album,
                    Column::Duration => Sort::Duration,
                    Column::AddedAt => Sort::Added,
                    _ => return true,
                };
                !state.hidden_columns.contains(&by)
            })
            .collect()
    } else {
        let collaborative = v.app.store.playlists.view(uri).ready().is_some_and(|l| l.info.collaborative);
        super::playlist_mix::playlist_columns(state, mixed, collaborative)
    };
    let list = TrackList {
        context: uri,
        count: n,
        columns: &columns,
        covers: true,
        compact: state.compact,
        header: true,
        query: order.is_none().then_some(query),
        caps: CAPS,
        offer: None,
    };
    let top = ui.next_pos();
    if transitions {
        widgets::track_list_mixed(ui, v, &list, get);
    } else {
        widgets::track_list(ui, v, &list, get);
    }
    if let Some(query) = &list.query {
        music::want_selected(v, uri, rows, query, |i| gaps.shown_before(i));
    }
    if !uri.is_liked_songs() {
        let pad = music::side(ui.available_width());
        v.mark(
            ui,
            "playlist-tracklist",
            rect(top.x + pad, top.y, ui.available_width() - pad * 2., ui.next_pos().y - top.y),
        );
    }
    let stride = tall + gap;
    let total_h = tall * n as f32 + gap * n.saturating_sub(1) as f32;
    let area = rect(top.x, ui.next_pos().y - total_h, ui.available_width(), total_h);
    if leaving_search {
        if let Some((_, selection)) = v.local.selection.as_ref().filter(|(of, _)| of == uri) {
            if let Some(i) = selection.rows().next() {
                let center = area.min.y + i as f32 * stride + tall * 0.5;
                v.local.scroll_to = Some((v.scroll.top + center - ui.clip.center().y).max(0.));
            }
        }
    }
    v.mark(ui, "track-rows", area);
    if n == 0 {
        if v.local.music.filter.trim().is_empty() {
            // All of its rows are withheld.
            music::heading(ui, v, t("It's pretty quiet here"));
        } else {
            music::heading(ui, v, &put("No results for “{0}”", &v.local.music.filter));
        }
    }
    if let Some(p) = edit {
        if order.is_none()
            && ui.ctx.drag_over::<Subject>(area.intersect(ui.clip))
            && ui.ctx.dragged::<Subject>().is_some_and(|s| !s.uris.is_empty() && s.uris.iter().all(playlist_item))
        {
            let y = ui.ctx.input.pointer.unwrap().y;
            let i = (((y - area.min.y) / stride) as usize).min(n.saturating_sub(1));
            if let Some(uid) = get(i).and_then(|s| s.uid) {
                let line = area.min.y + i as f32 * stride;
                let before = y < line + tall / 2.;
                ui.painter().fill(
                    rect(area.min.x, if before { line } else { line + tall }, area.width(), 2.),
                    0.,
                    *GREEN,
                );
                if let Some(source) = ui.ctx.take_drop::<Subject>(area) {
                    let at = if before { Position::BeforeUid(uid.clone()) } else { Position::AfterUid(uid.clone()) };
                    if source.context.as_ref() == Some(uri) {
                        if !source.uids.is_empty() {
                            v.act(Action::Do(Change::MoveInPlaylist {
                                playlist: uri.clone(),
                                uids: source.uids,
                                to: at,
                            }))
                        }
                    } else {
                        insert(v, p, source.uris, at)
                    }
                    v.local.selection = None;
                }
            }
        }
    }
    if keyboard {
        keys(ui, v, uri, edit, get)
    }
}

fn loading(ui: &mut Ui, v: &mut View) {
    let place = ui.allocate(vec2(ui.available_width(), 96.));
    ui.in_rect("loading rows", place, |ui| widgets::loading(ui, v))
}

fn keys<'a>(ui: &mut Ui, v: &mut View, uri: &Uri, edit: Option<&Playlist>, get: impl Fn(usize) -> Option<Song<'a>>) {
    if ui.ctx.input.key(Key::Up) || ui.ctx.input.key(Key::Down) {
        ui.ctx.request_repaint()
    }
    let input = &ui.ctx.input;
    let sel = v.local.selection.as_mut().filter(|(u, _)| u == uri).map(|(_, s)| s);
    if let Some(p) = edit {
        if let Some(text) = input
            .pasted()
            .filter(|_| v.local.music.last_paste.is_none_or(|t| ui.ctx.time - t >= crate::motion::PASTE_INTERVAL))
        {
            let at = sel
                .as_ref()
                .and_then(|s| s.rows().last())
                .and_then(&get)
                .and_then(|s| s.uid.cloned())
                .map_or(Position::Bottom, Position::AfterUid);
            v.local.music.last_paste = Some(ui.ctx.time);
            insert(v, p, pasted(text), at);
            return;
        }
    }
    let Some(sel) = sel else { return };
    if input.key(Key::Escape) {
        sel.clear();
        return;
    }
    for &(key, m) in &input.keys {
        if matches!(key, Key::Up | Key::Down) {
            let focus = v.local.music.focus.unwrap_or(0);
            let next = sel.arrow(focus, key == Key::Down, m.shift);
            v.local.music.focus = Some(next);
            v.local.music.focus_next = Some((next, true));
            let tall = crate::theme::row(if v.app.music.compact { 32. } else { 56. });
            let y = ui.next_pos().y - (v.local.music.count.saturating_sub(next)) as f32 * tall;
            let low = ui.clip.min.y + 64.;
            let high = ui.clip.max.y - tall;
            if y < low || y > high {
                v.local.pull_to = Some((v.scroll.top + y - y.clamp(low, high.max(low))).max(0.));
            }
        }
    }
    let cut = input.modifiers.command && input.key(Key::Char('x'));
    let copy = cut || (input.modifiers.command && input.key(Key::Char('c')));
    let remove = cut || input.key(Key::Delete) || input.key(Key::Backspace);
    if (!copy && !remove) || sel.count() == 0 {
        return;
    }
    let songs: Vec<_> = sel.rows().filter_map(get).collect();
    if songs.len() != sel.count() {
        if !input.repeat {
            widgets::still_loading(v);
        }
        return;
    }
    // Behind a question they stay selected: it can be answered with no.
    if remove && songs.len() == 1 {
        sel.clear()
    }
    let links = songs.iter().map(|s| format!("https://open.spotify.com/{}/{}", s.uri.kind().as_str(), s.uri.id()));
    let mut links = copy.then(|| links.collect::<Vec<_>>().join("\n"));
    let change = if remove && edit.is_some() {
        let uids = songs.iter().filter_map(|s| s.uid.cloned()).collect();
        Some(Change::RemoveFromPlaylist { playlist: uri.clone(), uids })
    } else if remove && uri.is_liked_songs() {
        Some(Change::Save { uris: songs.iter().map(|s| s.uri.clone()).collect(), to: false })
    } else {
        None
    };
    let remove = change.map(|change| match crate::menus::removing(change) {
        Action::ShowDialog(Some(Dialog::Confirm(change))) if links.is_some() => {
            let links = links.take().unwrap_or_default().into();
            Action::ShowDialog(Some(Dialog::Cut { change, links }))
        }
        at_once => at_once,
    });
    if let Some(text) = links {
        v.act(Action::Copy { text, is_link: true });
    }
    if let Some(remove) = remove {
        v.act(remove);
    }
}

fn insert(v: &mut View, p: &Playlist, items: Arc<[Uri]>, at: Position) {
    if !items.is_empty() {
        v.act(Action::Do(Change::AddToPlaylist { playlist: p.uri.clone(), name: p.name.clone(), items, at }))
    }
}

fn playlist_item(uri: &Uri) -> bool {
    matches!(uri.kind(), UriKind::Track | UriKind::Local | UriKind::Episode | UriKind::Album | UriKind::Chapter)
}

fn drop_items(ui: &mut Ui, v: &mut View, p: &Playlist) {
    if let Some(source) = ui.ctx.take_drop::<Subject>(ui.clip) {
        if source.context.as_ref() != Some(&p.uri) {
            let items = source.uris.iter().filter(|u| playlist_item(u)).cloned().collect();
            insert(v, p, items, Position::Bottom)
        }
    }
}

fn curation(ui: &mut Ui, v: &mut View, p: &Playlist, empty: bool) {
    let pad = music::side(ui.available_width());
    let area = ui.allocate(vec2(ui.available_width(), 56.)).shrink2(vec2(pad, 0.));
    v.local.music.find_focus = false;
    if !empty && !v.local.music.finding {
        let label = t("Find more");
        let width = v.text(ui, label, Text::SmallBold).size.x;
        let r = widgets::button(
            ui,
            v,
            "find more",
            vec2(area.max.x - width, area.min.y + 12.),
            label,
            Fill::Plain,
            Size::Small,
        );
        v.mark(ui, "find-more", r.rect);
        if r.clicked {
            v.local.music.finding = true
        }
    } else {
        let title = v.fit(ui, t("Let's find something for your playlist"), Text::TitleSmall, area.width() - 48.);
        ui.painter().text(area.min + vec2(0., 12.), &title, DARK.text);
        if !empty
            && widgets::icon_button(
                ui,
                v,
                "close find",
                vec2(area.max.x - 16., area.center().y),
                Icon::Close,
                24.,
                false,
                true,
                t("Close"),
            )
            .clicked
        {
            v.local.music.finding = false;
        }
        let field = ui.allocate(vec2(ui.available_width(), 48.)).shrink2(vec2(pad, 0.));
        let mut text = std::mem::take(&mut v.local.music.find);
        v.local.music.find_focus = music::field(
            ui,
            v,
            rect(field.min.x, field.min.y, field.width().min(420.), 40.),
            t("Search for songs or episodes"),
            &mut text,
            false,
        )
        .focused;
        v.local.music.find = text;
        if !v.local.music.find.trim().is_empty() {
            let key: Arc<str> = v.local.music.find.trim().into();
            v.act(Action::Want(Query::SearchAll(key.clone())));
            if let Some(results) = v.app.store.search_all.view(&key).ready() {
                // The songs are among the best results. Of the list of songs this answer has only the count.
                let songs: Vec<_> = results.top_results.iter().filter_map(|card| card.track.as_deref()).collect();
                suggestions(ui, v, p, &songs)
            }
            return;
        }
    }
    if !empty && ui.next_pos().y > ui.clip.max.y {
        return;
    }
    ui.space(24.);
    music::heading(ui, v, t("Recommended"));
    let why = if empty { t("Based on your listening") } else { t("Based on what's in this playlist") };
    let line = ui.allocate(vec2(ui.available_width(), 40.)).shrink2(vec2(pad, 0.));
    v.write(ui, line.min, why, Text::Small, DARK.subdued);
    v.mark(ui, "recommended-why", line);
    let key = (p.uri.clone(), v.local.music.refresh);
    v.act(Action::Want(Query::Recommendations(
        key.0.clone(),
        key.1,
        v.local.music.skip.clone(),
        20 - v.local.music.buffered.len(),
    )));
    let answer = v.app.store.recommendations.view(&key).ready();
    // The songs that are left stay in place until the new ones are there.
    if answer.is_some() || !v.local.music.buffered.is_empty() {
        let tracks = answer.map_or(&[][..], |tracks| &tracks[..]);
        let all = || v.local.music.buffered.iter().chain(tracks.iter()).take(20);
        // An added song goes from here once it is in the playlist.
        let mut left: Vec<_> = all().filter(|s| !v.app.store.was_added(&p.uri, &s.uri)).cloned().collect();
        // Not again when the answer brought nothing new: the next one could be the same.
        let news = tracks.iter().any(|s| !v.app.store.was_added(&p.uri, &s.uri));
        let short = left.len() < 10 && all().count() >= 10 && news;
        suggestions(ui, v, p, &left.iter().collect::<Vec<_>>());
        let area = ui.allocate(vec2(ui.available_width(), 48.));
        let wide = widgets::button_size(ui, v, t("Refresh"), Fill::Plain, Size::Small);
        // Below the buttons of the rows.
        let right = area.max.x - pad - 17.;
        let r =
            widgets::button(ui, v, "refresh", vec2(right - wide.x, area.min.y), t("Refresh"), Fill::Plain, Size::Small);
        v.mark(ui, "refresh-button", r.rect);
        if answer.is_some() && (r.clicked || short) {
            let local = &mut v.local.music;
            // Keep a bounded history in the same order the extender returned the tracks.
            let drop = (local.skip.len() + tracks.len()).saturating_sub(200);
            local.skip = local.skip.iter().chain(tracks.iter().map(|t| &t.uri)).skip(drop).cloned().collect();
            if r.clicked {
                left.drain(..left.len().min(10));
            }
            local.buffered = left;
            local.refresh = local.refresh.wrapping_add(1);
        }
    }
}
/// Rows like those of the playlist, with a button to add the song. They have a selection and an order of their own.
fn suggestions(ui: &mut Ui, v: &mut View, p: &Playlist, tracks: &[&Track]) {
    let tracks = &tracks[..tracks.len().min(10)];
    let name = p.uri.as_str().replacen("spotify:", "spotify:internal:recs:", 1);
    let Some(context) = Uri::from_api(&name).filter(|_| !tracks.is_empty()) else { return };
    if !v.local.music.offered.songs.iter().eq(tracks.iter().map(|t| &t.uri)) {
        let songs = tracks.iter().map(|t| t.uri.clone()).collect();
        v.local.music.offered = music::Offered { songs, ..Default::default() };
    }
    let songs = v.local.music.offered.songs.clone();
    let list = TrackList {
        context: &context,
        count: tracks.len(),
        columns: &[Column::Title, Column::Album, Column::AddedAt, Column::Add],
        covers: true,
        compact: false,
        header: false,
        query: None,
        caps: CAPS,
        offer: Some(&songs),
    };
    let (own, row_focused) = (v.local.selection.take(), v.local.music.row_focused);
    v.local.selection = v.local.music.offered.selection.take();
    widgets::track_list(ui, v, &list, |i| tracks.get(i).map(|t| widgets::Song { added_at: None, ..(*t).into() }));
    v.local.music.offered.selection = std::mem::replace(&mut v.local.selection, own);
    v.local.music.row_focused |= row_focused;
    // A double click must not add it twice.
    if let Some(uri) = v.local.music.offered.taken.take().filter(|uri| !v.app.store.is_adding(&p.uri, uri)) {
        insert(v, p, Arc::from([uri]), Position::Bottom)
    }
}
