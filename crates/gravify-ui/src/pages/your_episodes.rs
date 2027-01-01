//! The saved episodes. docs/spec/show-and-episode.md, section 6.
use super::{music, playlist, show, whats_new};
use crate::menus::Subject;
use crate::theme::{self, radius, Text, DARK};
use crate::widgets::{self, Entry, Header, TopBar};
use crate::words::{count, put, t};
use crate::{Icon, View};
use gravify_model::{Episode, ImageSet, PlaylistItem, PlaylistItemContent, Uri, UriKind};
use gravify_state::music::{EpisodeOrder, EpisodeSort, Gaps, Setting};
use gravify_state::{feeds::Collection, Action, Change, Command, Query, Route, Rows};
use rust_glass::prelude::*;
use std::sync::Arc;

/// What can be left out of a list of episodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Only {
    Unplayed,
    Started,
    Video,
}

impl Only {
    pub const ALL: [Self; 3] = [Self::Unplayed, Self::Started, Self::Video];

    pub fn fits(self, v: &View, e: &Episode) -> bool {
        let finished = v.app.store.played.get(&e.uri).unwrap_or(e.finished);
        match self {
            Self::Unplayed => !finished && e.played_ms == 0,
            Self::Started => !finished && e.played_ms > 0,
            Self::Video => e.is_video,
        }
    }
}

#[derive(Default)]
pub(crate) struct Local {
    only: Option<usize>,
    /// What `places` was made from.
    of: Option<Wanted>,
    /// The rows that are shown, as places in the list of the server.
    places: Arc<[usize]>,
}

#[derive(Clone, PartialEq)]
struct Wanted {
    rows: u64,
    podcasts: u64,
    sort: EpisodeSort,
    only: Option<usize>,
    words: String,
}

const ORDERS: [(EpisodeOrder, &str); 4] = [
    (EpisodeOrder::Title, "Title"),
    (EpisodeOrder::Added, "Recently added"),
    (EpisodeOrder::Released, "Release date"),
    (EpisodeOrder::Show, "Creator"),
];

fn episode(item: &PlaylistItem) -> Option<&Episode> {
    match &item.content {
        PlaylistItemContent::Episode(e) => Some(e),
        PlaylistItemContent::Track(_) => None,
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View) {
    let uri = Uri::parse("spotify:collection:your-episodes").expect("the address of a collection");
    let query = Query::Collection(Collection::Episodes, 0);
    let data = v.app.store.collections.view(&Collection::Episodes);
    v.mark(ui, "your-episodes-page", ui.available());
    widgets::view(ui, v, query.clone(), data, |ui, v, list| {
        let (rows, title) = (&list.rows, t("Your Episodes"));
        if v.local.music.gaps.revision != rows.revision() {
            v.local.music.gaps = Gaps::of(rows);
        }
        let known = rows.len() - v.local.music.gaps.len();
        let play = play_all(v, &uri, rows);
        let bar = TopBar {
            title,
            color: Some(theme::COLLECTION),
            shades: None,
            play: (known > 0).then_some(play.clone()),
            from: super::people_header::height(ui),
            about: None,
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            header(ui, v, title, known);
            if rows.is_empty() {
                let words = [t("Add to Your Episodes"), t("Save episodes to this playlist by tapping the plus icon.")];
                let find = Some(t("Find podcasts"));
                if widgets::nothing_yet(ui, v, false, Some(widgets::Mood::Asleep), words, find) {
                    v.act(Action::Go(Route::Browse.into()));
                }
            } else {
                music::Bar::new(ui, v).strip(ui, v, |bar, ui, v| {
                    bar.primary(ui, v, play, true);
                    let sort = v.app.music.episodes;
                    let now = ORDERS.iter().find(|(by, _)| *by == sort.by).map_or("", |(_, name)| t(name));
                    bar.x = playlist::find_and_sort(ui, v, bar, 0., (now, Icon::List), |_| {
                        let arrow = if sort.descending() { Icon::Descending } else { Icon::Ascending };
                        let orders = ORDERS.map(|(by, name)| {
                            music::choice(t(name), (by == sort.by).then_some(arrow), Setting::Episodes(by))
                        });
                        std::iter::once(Entry::Title("Sort by")).chain(orders).collect()
                    });
                });
                let side = music::side(ui.available_width());
                ui.padded(vec2(side, 0.), |ui| {
                    filters(ui, v);
                    list_of(ui, v, &uri, rows, query);
                });
            }
            if let Some(subject) = ui.ctx.take_drop::<Subject>(ui.clip) {
                let uris: Vec<_> = subject.uris.iter().filter(|u| u.kind() == UriKind::Episode).cloned().collect();
                if !uris.is_empty() {
                    v.act(Action::Do(Change::Save { uris: uris.into(), to: true }));
                }
            }
        });
    });
}

fn header(ui: &mut Ui, v: &mut View, title: &str, known: usize) {
    let head = Header {
        title,
        color: Some(theme::COLLECTION),
        shades: None,
        over: t("Playlist"),
        kind: UriKind::Collection,
        images: &ImageSet::default(),
        description: None,
    };
    let cover = widgets::header(ui, v, &head, |ui, v, start, width| {
        let mut at = start;
        if let Some(user) = v.app.store.account.view(&()).ready() {
            at = music::creator(ui, v, at, &user.images, UriKind::User);
            let (name, style) = (&user.display_name, Text::SmallBold);
            let size = widgets::link(ui, v, "creator-link", at, name, style, DARK.text, width, &user.uri);
            v.mark(ui, "creator-link", Rect::from_min_size(at, size));
            at.x += size.x;
        }
        if known > 0 {
            let number = count("{0} episode", "{0} episodes", known as u64);
            let facts =
                music::Facts { list: vec![(music::Lead::Dot, number)], color: theme::HAIR.alpha(0.7), keep_dot: false };
            facts.draw(ui, v, vec2(start.x, at.y), at.x - start.x, width);
        }
    });
    let mark = ui.ctx.paint_mark();
    widgets::episodes_cover(ui, cover, *radius::BASE);
    v.local.flight.head(ui, cover, &mark);
}

fn filters(ui: &mut Ui, v: &mut View) {
    let names = [t("Unplayed"), t("In Progress"), t("Video")];
    let marks = ["episodes-unplayed", "episodes-progress", "episodes-video"];
    let (at, end, active) = (ui.next_pos(), ui.next_pos().x + ui.available_width(), v.local.music.episodes.only);
    let (next, bottom) =
        whats_new::one_filter(ui, v, at, end, &names, active, |ui, v, i, area| v.mark(ui, marks[i], area));
    if next != active {
        v.local.music.episodes.only = next;
        ui.ctx.request_repaint();
    }
    ui.space(bottom - at.y + 16.);
}

/// Whether the rows are not simply those of the server, one after the other.
fn arranged(v: &View) -> bool {
    let local = &v.local.music;
    local.episodes.only.is_some() || !local.filter.trim().is_empty() || v.app.music.episodes != EpisodeSort::default()
}

fn play_all(v: &View, uri: &Uri, rows: &Rows<PlaylistItem>) -> (bool, Action) {
    let play = music::play(v, uri);
    if !arranged(v) || matches!(play.1, Action::TogglePlay) || v.local.music.episodes.places.is_empty() {
        return play;
    }
    (false, play_from(v, uri, rows, 0))
}

/// Plays the rows as they are shown, from the one at `start` on.
fn play_from(v: &View, uri: &Uri, rows: &Rows<PlaylistItem>, start: usize) -> Action {
    let shown = v.local.music.episodes.places.iter().enumerate();
    let shown = shown.filter_map(|(i, place)| Some((i, rows.get(*place).and_then(episode)?)));
    let playable: Vec<_> = shown.filter(|(_, e)| e.playable).collect();
    let start = playable.iter().position(|(i, _)| *i >= start).unwrap_or(0);
    let items = playable.into_iter().map(|(_, e)| e.uri.clone()).collect();
    Action::Player(Command::PlayItems { context: Some(uri.clone()), items, start, shuffle: None })
}

fn nothing(ui: &mut Ui, v: &mut View, why: &str) {
    let area = ui.allocate(vec2(ui.available_width(), 72.));
    let size = v.write(ui, area.min, why, Text::Body, DARK.subdued);
    v.mark(ui, "no-episodes", Rect::from_min_size(area.min, size));
}

fn list_of(ui: &mut Ui, v: &mut View, uri: &Uri, rows: &Rows<PlaylistItem>, query: Query) {
    let words = v.local.music.filter.trim().to_owned();
    if !arranged(v) {
        let gaps = v.local.music.gaps.clone();
        let known = rows.len() - gaps.len();
        let get = |i| rows.get(gaps.source(i)).and_then(episode);
        let seen = show::episode_rows(ui, v, uri, known, "", get, |v, _, e| v.act(show::play(v, e, Some(uri))));
        v.act(Action::WantRows(query, gaps.source(seen.start)..gaps.source(seen.end).min(rows.len())));
        if known == 0 {
            // All of them are withheld.
            nothing(ui, v, t("No episodes available"));
        }
        return;
    }
    if !rows.is_complete() {
        let missing = rows.missing();
        v.act(Action::WantRows(query, missing.clone()));
        if rows.has_failed(missing.start) {
            let place = ui.allocate(vec2(ui.available_width(), 48.));
            let again = t("Try again");
            if widgets::button(ui, v, "retry", place.min, again, widgets::Fill::White, widgets::Size::Small).clicked {
                v.act(Action::TryAgain);
            }
        } else {
            let place = ui.allocate(vec2(ui.available_width(), 96.));
            ui.in_rect("loading rows", place, |ui| widgets::loading(ui, v));
        }
        return;
    }
    let wanted = Wanted {
        rows: rows.revision(),
        podcasts: v.app.store.podcast_revision,
        sort: v.app.music.episodes,
        only: v.local.music.episodes.only,
        words: words.to_lowercase(),
    };
    if v.local.music.episodes.of.as_ref() != Some(&wanted) {
        let only = wanted.only.map(|i| Only::ALL[i]);
        let fits = |e: &Episode| {
            let holds = |text: &str| wanted.words.is_empty() || text.to_lowercase().contains(&wanted.words);
            !show::withheld(e) && only.is_none_or(|only| only.fits(v, e)) && (holds(&e.name) || holds(&e.show_name))
        };
        let shown = rows.loaded().filter_map(|(i, item)| Some((i, episode(item)?))).filter(|(_, e)| fits(e));
        v.local.music.episodes.places = wanted.sort.places(shown).into();
        v.local.music.episodes.of = Some(wanted);
    }
    let places = v.local.music.episodes.places.clone();
    if places.is_empty() {
        match words.is_empty() {
            true => nothing(ui, v, t("No episodes available")),
            false => nothing(ui, v, &put("No results for “{0}”", &words)),
        }
    }
    let get = |i: usize| rows.get(*places.get(i)?).and_then(episode);
    show::episode_rows(ui, v, uri, places.len(), &words, get, |v, i, e| {
        v.act(if show::active(v, e) { Action::TogglePlay } else { play_from(v, uri, rows, i) });
    });
}
