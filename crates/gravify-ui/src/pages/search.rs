//! The desktop list with an enlarged first result. See docs/spec/search.md.
use super::discover::{self, Filter};
use crate::selection::Caps;
use crate::theme::{radius, Text, DARK, OVER_MEDIA, TINTED};
use crate::widgets::{self, Column, Fill, Shape, Size, Song, TopBar, TrackList};
use crate::words::{put, t};
use crate::{Icon, View};
use gravify_model::{
    EntityCard, SearchResults, SearchSection, SearchTab as Tab, SearchTopResult as ResultRow, Uri, UriKind,
};
use gravify_state::{
    Action, Change, Failure, Location, Query, Route, Rows, SearchCategory as Category, View as Stored,
};
use rust_glass::prelude::*;
use std::sync::Arc;

fn location(query: &Arc<str>, category: Option<Category>) -> Location {
    Route::Search { query: query.clone(), category }.into()
}

fn tab(c: Category) -> Tab {
    match c {
        Category::Tracks => Tab::Tracks,
        Category::Artists => Tab::Artists,
        Category::Albums => Tab::Albums,
        Category::Playlists => Tab::Playlists,
        Category::Podcasts | Category::PodcastsAndEpisodes => Tab::Podcasts,
        Category::Episodes => Tab::Episodes,
        Category::Authors => Tab::Authors,
        Category::Audiobooks => Tab::Audiobooks,
        Category::Users => Tab::Profiles,
        Category::Genres => Tab::Genres,
        Category::TopResults => Tab::All,
    }
}

fn filters(query: &Arc<str>, category: Option<Category>, results: &SearchResults) -> Vec<Filter<'static>> {
    let mut chips = vec![Filter { label: t("All"), on: category.is_none(), child: false, to: location(query, None) }];
    for chip in &results.chip_order {
        let (c, label, count) = match &**chip {
            "TRACKS" => (Category::Tracks, t("Songs"), results.tracks.total),
            "ARTISTS" => (Category::Artists, t("Artists"), results.artists.total),
            "ALBUMS" => (Category::Albums, t("Albums"), results.albums.total),
            "PLAYLISTS" => (Category::Playlists, t("Playlists"), results.playlists.total),
            "PODCASTS" | "PODCAST_AND_EPISODES" | "EPISODES" => {
                if chips
                    .iter()
                    .any(|f| matches!(f.to.route, Route::Search { category: Some(Category::PodcastsAndEpisodes), .. }))
                {
                    continue;
                }
                (
                    Category::PodcastsAndEpisodes,
                    t("Podcasts & Shows"),
                    results.podcasts.total.max(results.episodes.total),
                )
            }
            "USERS" => (Category::Users, t("Profiles"), results.profiles.total),
            "AUDIOBOOKS" => (Category::Audiobooks, t("Audiobooks"), results.audiobooks.total),
            "AUTHORS" => (Category::Authors, t("Authors"), results.authors.total),
            "GENRES" => (Category::Genres, t("Genres & Moods"), results.genres.total),
            _ => continue,
        };
        let on = category == Some(c);
        if count != Some(0) || on {
            chips.push(Filter { label, on, child: false, to: location(query, Some(c)) });
        }
    }
    chips
}

pub fn draw(ui: &mut Ui, v: &mut View, query: &Arc<str>, category: Option<Category>) {
    let area = ui.available();
    if !v.app.online {
        return empty(ui, v, area, query, false);
    }
    let category = category.filter(|c| *c != Category::TopResults);
    let show = !matches!(category, Some(Category::Podcasts | Category::Episodes));
    let app = v.app;
    let all = app.store.search_all.view(query);
    if show {
        v.act(Action::Want(Query::SearchAll(query.clone())));
    }
    if category.is_none() {
        match all {
            Stored::Waiting => return widgets::loading(ui, v),
            // Without a network the page has words of its own.
            Stored::Failed(why) if v.app.online && why != Failure::NotFound => return widgets::failed(ui, v, &why),
            _ => {}
        }
    }
    let gutter = discover::side(area.width());
    let centered = gutter + ((area.width() - 1200.) / 2.).max(0.);
    let margin = if matches!(category, None | Some(Category::PodcastsAndEpisodes)) { centered } else { gutter };
    let body = area.shrink2(vec2(margin, 0.));
    let bar = if show { 64. } else { 0. };
    let ready = all.ready();
    widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
        let clip = ui.clip;
        ui.clip.min.y = area.min.y + bar;
        ui.space(bar);
        let bounds = ui.available().shrink2(vec2(margin, 0.));
        let (_, size) = ui.in_rect_sized("results", bounds, |ui| match category {
            None => match ready {
                Some(results)
                    if !results.top_results.is_empty() || results.sections.iter().any(|s| !s.items.is_empty()) =>
                {
                    mixed(ui, v, results)
                }
                _ => empty(ui, v, body, query, false),
            },
            Some(Category::PodcastsAndEpisodes) => combined(ui, v, query, body),
            Some(c) => category_page(ui, v, query, c, body),
        });
        ui.space(size.y + 32.);
        ui.clip = clip;
        if show {
            let row = rect(area.min.x + centered, body.min.y + 16., area.width() - 2. * centered, 32.);
            v.ground(ui, rect(area.min.x, area.min.y, area.width(), bar), 0., 1.);
            if let Some(results) = ready {
                discover::chips(ui, v, row, &filters(query, category, results), true);
            }
        }
    });
}

fn empty(ui: &mut Ui, v: &mut View, area: Rect, query: &Arc<str>, filtered: bool) {
    let title =
        if v.app.online { put("No results found for \"{0}\"", query) } else { t("Go online to search again.").into() };
    let label = v.wrapped(ui, &title, Text::TitleSmall, area.width(), 3);
    use crate::theme::feedback::{MOOD_PAGE, MOOD_SMALL};
    // The filters cover the top of the page. Leave space for the small illustration below them.
    let top = area.min.y.max(ui.clip.min.y);
    let y = (area.min.y + area.width() * 0.25).max(top + MOOD_SMALL + 32.).min(top + (area.max.y - top) * 0.5);
    let place = rect(area.center().x - label.size.x / 2., y, label.size.x, label.size.y);
    if let Some(size) = [MOOD_PAGE, MOOD_SMALL].into_iter().find(|size| size + 32. <= y - top) {
        let mood = if v.app.online { widgets::Mood::Aside } else { widgets::Mood::Lost };
        widgets::grave_in(ui, v, vec2(area.center().x, y - 24. - size / 2.), size, mood);
    }
    ui.painter().text(place.min, &label, DARK.text);
    v.mark(ui, "search-empty", place);
    if filtered {
        let width = v.text(ui, t("See all"), Text::BodyBold).size.x + 64.;
        let at = vec2(area.center().x - width / 2., place.max.y + 24.);
        let r = widgets::button(ui, v, "all results", at, t("See all"), Fill::White, Size::Medium);
        v.mark(ui, "See all", r.rect);
        if r.clicked {
            v.act(Action::Replace(location(query, None)));
        }
    } else if v.app.online {
        let hint = v.wrapped(
            ui,
            t("Please make sure your words are spelled correctly, or use fewer or different keywords."),
            Text::Body,
            area.width(),
            3,
        );
        ui.painter().text(vec2(area.center().x - hint.size.x / 2., place.max.y + 12.), &hint, DARK.subdued);
    }
}

fn mixed(ui: &mut Ui, v: &mut View, results: &SearchResults) {
    let mut start = 0;
    for (n, s) in results.sections.iter().enumerate() {
        if s.items.is_empty() {
            continue;
        }
        let end = s.after.clamp(start, results.top_results.len());
        result_group(ui, v, results, start..end);
        carousel(ui, v, n, s);
        start = end;
    }
    result_group(ui, v, results, start..results.top_results.len());
}

#[derive(Default)]
struct Group {
    width: f32,
    query: Arc<str>,
    count: usize,
    heights: widgets::Heights,
}

// A row's wrapped text is only measured when that row enters the viewport.
// Keep independent offsets for the groups separated by server-ordered shelves.
fn result_group(ui: &mut Ui, v: &mut View, results: &SearchResults, mut range: std::ops::Range<usize>) {
    if range.start == 0 && !range.is_empty() {
        result(ui, v, 0, &results.top_results[0], false);
        range.start += 1;
    }
    let count = range.len();
    if count == 0 {
        return;
    }
    let key = ui.make_id(("result group", range.start));
    let width = ui.available_width();
    let mut group: Group = ui.ctx.take(key);
    if width != group.width || count != group.count || !Arc::ptr_eq(&group.query, &results.query) {
        group = Group { width, query: results.query.clone(), count, ..Default::default() };
    }
    let stride = if width >= 952. { 80. } else { 64. };
    // One video gives every row a box as wide as its picture, so that the names stay below each other.
    let films = results.top_results.iter().any(film);
    let origin = ui.next_pos().y;
    let first = group.heights.first(ui.clip.min.y - origin, count, stride);
    ui.space(group.heights.top(first, stride));
    for i in first..count {
        let y = ui.next_pos().y;
        if y >= ui.clip.max.y {
            break;
        }
        let index = range.start + i;
        result(ui, v, index, &results.top_results[index], films);
        group.heights.measure(i, count, stride, ui.next_pos().y - y);
    }
    let end = origin + group.heights.top(count, stride);
    ui.space((end - ui.next_pos().y).max(0.));
    ui.ctx.set(key, group);
}

fn carousel(ui: &mut Ui, v: &mut View, n: usize, s: &SearchSection) {
    if s.after == 1 {
        ui.space(16.);
    }
    let video = &*s.section_type == "VIDEO_CONTENT";
    // As tall as its tallest card. The official client has 209 for cards with a name of two lines.
    let (w, h) = if video { (240., 200.) } else { (400. / 3., 0.) };
    let id = ui.make_id(("search shelf", n));
    let h = if video { h } else { widgets::row_height(ui, v, id, &s.items, w).floor() };
    if ui.next_pos().y >= ui.clip.max.y || ui.next_pos().y + 56. + h <= ui.clip.min.y {
        ui.space(56. + h);
        return;
    }
    discover::heading(ui, v, &s.title, 0., None);
    let area = ui.allocate(vec2(ui.available_width(), h));
    if !area.intersects(&ui.clip) {
        return;
    }
    v.mark(ui, "carousel-scroller", area);
    let content = s.items.len() as f32 * w + 48.;
    ui.in_rect(("search shelf", n), area, |ui| {
        ScrollArea::horizontal().height(h).bars(false).content_width(content).show(ui, |ui| {
            let at = ui.next_pos();
            let offset = area.min.x - at.x;
            let ends = (offset > 0.5, offset < content - area.width() - 0.5);
            ui.mask = widgets::edge_mask(ui, area, ends, 0.);
            let first = ((ui.clip.min.x - at.x) / w) as usize;
            for (i, item) in s.items.iter().enumerate().skip(first).take((area.width() / w).ceil() as usize + 1) {
                let place = rect(at.x + i as f32 * w, at.y, w, h);
                if video {
                    let at = place.min + Vec2::splat(12.);
                    let art = w - 24.;
                    discover::media(ui, v, Rect::from_min_size(at, vec2(art, art * 9. / 16. + 56.)), item);
                } else {
                    widgets::card(ui, v, place, item);
                }
            }
        });
    });
}

/// What a result is, in one word. Albums say which kind of release they are.
pub(crate) fn kind(card: &EntityCard) -> &'static str {
    if film(card) {
        return t("Music video");
    }
    kind_name(card.kind, card.release)
}

/// What stands after the kind. The service has nothing to say about people and genres, and without a name of its own a
/// card only repeats what it is.
pub(crate) fn beside_kind(kind: UriKind, subtitle: &str) -> &str {
    let alone = matches!(kind, UriKind::Artist | UriKind::Genre | UriKind::User | UriKind::Author);
    let repeats = subtitle == kind_name(kind, None) || kind == UriKind::Show && matches!(subtitle, "Podcast" | "Show");
    if alone || repeats {
        ""
    } else {
        subtitle
    }
}

pub(crate) fn kind_name(kind: UriKind, release: Option<gravify_model::ReleaseKind>) -> &'static str {
    match kind {
        UriKind::Track => t("Song"),
        UriKind::Episode => t("Episode"),
        UriKind::Show => t("Podcast"),
        UriKind::Album => t(release.unwrap_or_default().label()),
        UriKind::Artist => t("Artist"),
        UriKind::User => t("Profile"),
        UriKind::Genre => t("Genre"),
        UriKind::Author => t("Author"),
        UriKind::Audiobook => t("Audiobook"),
        UriKind::Playlist => t("Playlist"),
        _ => "",
    }
}

fn activate(v: &mut View, card: &EntityCard, hero: bool) {
    if card.kind == UriKind::Track {
        if hero {
            return;
        }
        if let Some(album) = card.track.as_ref().and_then(|track| track.album.as_ref()) {
            let at = Location::from(Route::Album(album.uri.id().into()))
                .with("highlight", card.uri.as_str())
                .with("autoplay_ok", "1");
            v.act(Action::Go(at));
        }
        discover::play(v, card);
    } else {
        v.act(Action::Open(card.uri.clone()));
    }
    v.act(Action::Do(Change::RememberSearch(card.uri.clone())));
}

/// Shown as a video, with a picture of 16:9.
pub(crate) fn film(card: &EntityCard) -> bool {
    card.track.as_ref().is_some_and(|t| t.is_video)
}

fn result(ui: &mut Ui, v: &mut View, i: usize, card: &EntityCard, films: bool) {
    let hero = i == 0;
    // The columns of a row depend on the room inside its padding.
    let inner = ui.available_width() - 24.;
    let wide = inner > 952.;
    let typed = !hero && inner >= 700.;
    let trailing = if wide {
        inner / 4.
    } else if typed {
        250.
    } else {
        56.
    };
    // The first result has its own, earlier step.
    let roomy = ui.available_width() >= 600.;
    let film = film(card);
    let side = if hero && film {
        // Less high than a cover, for the width it takes.
        match ui.available_width() {
            w if w >= 1024. => 88.,
            w if w >= 600. => 64.,
            _ => 48.,
        }
    } else if hero {
        72.
    } else if wide {
        64.
    } else {
        48.
    };
    let pad = if hero { 16. } else { 12. };
    let gap = if hero { 24. } else { 12. };
    let style = if !hero {
        Text::Body
    } else if roomy {
        Text::TitleSmall
    } else {
        Text::TitleExtraSmall
    };
    let reserve = if hero {
        if roomy {
            216.
        } else {
            48.
        }
    } else {
        trailing
    };
    let boxed = if film || films && typed { side * 16. / 9. } else { side };
    let room = (ui.available_width() - 2. * pad - boxed - 2. * gap - reserve).max(1.);
    let room = if typed { inner - side * 16. / 9. - 24. - trailing } else { room };
    let lines = if hero { 2 } else { 3 };
    let title = v.wrapped(ui, &card.title, style, room, lines);
    let extra = card
        .episode
        .as_ref()
        .filter(|e| !hero && !e.description.is_empty())
        .map(|e| v.wrapped(ui, &widgets::one_line(&e.description), Text::Small, room, 2));
    let height = title.size.y + 22. + extra.as_ref().map_or(0., |e| e.size.y + 4.);
    let tall = if hero { 104. } else { (height + 18.).max(side + 16.) };
    let row = ui.allocate(vec2(ui.available_width(), tall));
    if !row.intersects(&ui.clip) {
        return;
    }
    let id = ui.make_id(("search result", i));
    let r = discover::entity(ui, v, id, row, card);
    let over = ui.pointer_in(row) || ui.ctx.shows_focus(id);
    let within = ["save", "more", "play", "follow"].map(|part| ui.make_id(id.with(part)));
    let active = over
        || within.iter().any(|&part| ui.ctx.shows_focus(part))
        || v.local.menu.as_ref().is_some_and(|m| row.contains(m.at));
    if hero || over {
        ui.painter().fill(row, *radius::PANEL, if over { TINTED.highlight } else { TINTED.base });
    }
    let center = row.center().y;
    let boxed = rect(row.min.x + pad, center - side / 2., boxed, side);
    let art = if film { boxed } else { Rect::from_center_size(boxed.center(), Vec2::splat(side)) };
    if art.width() < boxed.width() && !card.round {
        let ground = card.color.map_or(crate::theme::RAISED.base, |c| widgets::solid(c).alpha(0.3));
        ui.painter().fill(boxed, *radius::BASE, ground);
    }
    let shape = if card.round { Shape::Round } else { Shape::Square(*radius::BASE) };
    widgets::picture(ui, v, art, &card.images, widgets::Blank::of(&card.uri, card.kind), shape);
    let at = vec2(boxed.max.x + gap, center - height / 2. + if hero { 0. } else { 1. });
    ui.painter().text(at, &title, DARK.text);
    let mut by = at + vec2(0., title.size.y + 2.);
    if card.explicit {
        widgets::explicit(ui, by + vec2(0., 2.), 1.);
        by.x += 20.;
    }
    let label = kind(card);
    let rest = beside_kind(card.kind, &card.subtitle);
    // A row with a column for the kind does not say it twice.
    let subtitle = match (typed, rest.is_empty()) {
        (true, _) => rest.to_owned(),
        (_, true) => label.to_owned(),
        _ => format!("{label} • {rest}"),
    };
    let line = v.fit(ui, &subtitle, Text::Small, (room - (by.x - at.x)).max(1.));
    ui.painter().text(by, &line, if over { DARK.text } else { DARK.subdued });
    if let Some(description) = extra {
        ui.painter().text(vec2(at.x, by.y + 24.), &description, DARK.subdued);
    }
    let right = vec2(row.max.x - pad, center);
    let playing = discover::current(v, card) && v.app.player.is_playing.get();
    if hero {
        let buttons = ui.available_width() >= 700.;
        if buttons && matches!(card.kind, UriKind::Artist | UriKind::User | UriKind::Show | UriKind::Author) {
            let saved = v.app.store.saved.get(&card.uri);
            if saved.is_none() {
                v.act(Action::Want(Query::Saved([card.uri.clone()].into())));
            }
            let on = saved.unwrap_or(false);
            let label = if on { t("Following") } else { t("Follow") };
            let at = right - vec2(106. + v.text(ui, label, Text::SmallBold).size.x, 16.);
            let follow = widgets::button(ui, v, id.with("follow"), at, label, Fill::Outline, Size::Small);
            if follow.clicked {
                v.act(Action::Do(Change::Save { uris: [card.uri.clone()].into(), to: !on }));
            }
            v.mark(ui, "save-button", follow.rect);
            let opacity = ui.opacity;
            if !active {
                ui.opacity = 0.;
            }
            let more = widgets::icon_button(
                ui,
                v,
                id.with("more"),
                at + vec2(-32., 16.),
                Icon::More,
                16.,
                false,
                true,
                t("More options"),
            );
            ui.opacity = opacity;
            if active {
                v.mark(ui, "discover-more", more.rect);
            }
            if more.clicked {
                v.open_menu(ui, crate::menus::Subject::one(&card.uri, &card.title, None));
            }
        } else if buttons {
            discover::actions_sized(ui, v, id, card, right - vec2(80., 0.), 16., active);
        }
        if discover::playable(card)
            && widgets::play_button(ui, v, id.with("play"), right - vec2(24., 0.), 48., playing).clicked
        {
            remember_play(v, card);
        }
    } else {
        if typed {
            let tag = v.text(ui, label, Text::MarginalBold);
            let place = rect(right.x - trailing, center - 6., tag.size.x + 8., 16.);
            ui.painter().fill(place, *radius::BASE, DARK.text.alpha(0.1));
            ui.painter().text_centered(place.translate(vec2(0., -0.5)), &tag, DARK.subdued, 1.);
            v.mark(ui, "result-type", place);
        }
        if card.kind != UriKind::Genre {
            discover::actions_sized(ui, v, id, card, right - vec2(8., 0.), 16., active);
        }
        if over && discover::playable(card) {
            let button = ui.interact(id.with("play"), art, Sense::Click);
            ui.painter().fill(
                art,
                if card.round { side / 2. } else { crate::theme::cover_radius(*radius::BASE, art) },
                OVER_MEDIA.base,
            );
            let sign = if playing { Icon::Pause } else { Icon::Play };
            widgets::bare_sign(ui, button.id, art.center(), 24., sign, OVER_MEDIA.text);
            v.tip(ui, &button, if playing { t("Pause") } else { t("Play") });
            v.mark(ui, "play-button", art);
            if button.clicked {
                remember_play(v, card);
            }
        }
    }
    if r.clicked {
        activate(v, card, hero);
    }
    // Over the whole row a tooltip hides the row above. It is only worth that when the title is cut.
    if over && ui.layout_text(&card.title, &style.style(v.narrow).wrap(room)).line_end(lines - 1).is_some() {
        v.tip(ui, &r, &card.title);
    } else {
        ui.ctx.access_label(r.id, &*card.title);
    }
    ui.focus_ring(id, row, *radius::PANEL);
    v.mark(ui, "mouse-only-link", row);
    v.mark(ui, "media", art);
    v.mark(ui, "title", Rect::from_min_size(at, title.size));
    v.mark(ui, "subtitle", Rect::from_min_size(by, line.size));
}

fn remember_play(v: &mut View, card: &EntityCard) {
    if !discover::current(v, card) {
        v.act(Action::Do(Change::RememberSearch(card.uri.clone())));
    }
    discover::play(v, card);
}

fn category_page(ui: &mut Ui, v: &mut View, query: &Arc<str>, category: Category, area: Rect) {
    let tab = tab(category);
    let request = Query::Search(query.clone(), tab, 0);
    let stored = v.app.store.search.view(&(query.clone(), tab));
    widgets::view(ui, v, request.clone(), stored, |ui, v, list| {
        if list.rows.is_empty() {
            return empty(ui, v, area, query, true);
        }
        match tab {
            Tab::Tracks => {
                let context = Uri::from_api(&format!("spotify:search:{query}")).unwrap();
                let tracks = TrackList {
                    context: &context,
                    count: list.rows.len(),
                    columns: &[Column::Index, Column::Title, Column::Album, Column::Duration],
                    covers: true,
                    compact: false,
                    header: true,
                    query: Some(request.clone()),
                    caps: Caps { multiple: true, select_mode: true },
                    offer: None,
                };
                widgets::track_list(ui, v, &tracks, |i| match list.rows.get(i)? {
                    ResultRow::Track(t) => Some(Song::from(&**t)),
                    _ => None,
                });
                super::music::want_selected(v, &context, &list.rows, &request, |i| i);
            }
            Tab::Episodes => {
                ui.space(16.);
                episodes(ui, v, query, &list.rows, true);
            }
            _ => {
                ui.space(if tab == Tab::Podcasts { 32. } else { 24. });
                grid(ui, v, &list.rows, list.rows.len(), Some(request));
            }
        }
    });
}

fn grid(ui: &mut Ui, v: &mut View, rows: &Rows<ResultRow>, count: usize, request: Option<Query>) {
    // A tab starts at the margin of the page. A single row of cards lets their padding stand out of it.
    let side = if request.is_some() { 0. } else { -12. };
    let visible = widgets::grid_with(ui, v, count, side, 0., |i| entity(rows, i));
    if let Some(query) = request.filter(|_| !visible.is_empty()) {
        v.act(Action::WantRows(query, visible));
    }
}

fn entity(rows: &Rows<ResultRow>, i: usize) -> Option<&EntityCard> {
    match rows.get(i)? {
        ResultRow::Entity(item) => Some(item),
        _ => None,
    }
}

fn combined(ui: &mut Ui, v: &mut View, query: &Arc<str>, area: Rect) {
    let mut any = false;
    for tab in [Tab::Podcasts, Tab::Episodes] {
        v.act(Action::Want(Query::Search(query.clone(), tab, 0)));
        let list = match v.app.store.search.view(&(query.clone(), tab)) {
            Stored::Ready(list) => list,
            Stored::Waiting => return widgets::loading(ui, v),
            Stored::Failed(why) => return widgets::failed(ui, v, &why),
        };
        if list.rows.is_empty() {
            continue;
        }
        any = true;
        ui.space(32.);
        let shows = tab == Tab::Podcasts;
        let title = if shows { t("Podcasts & Shows") } else { t("Episodes") };
        let target = if shows { Category::Podcasts } else { Category::Episodes };
        let link = (list.rows.len() > 30 || shows).then(|| location(query, Some(target)));
        discover::heading(ui, v, title, 0., link);
        if shows {
            let n = widgets::columns(ui.available_width() + 24.);
            grid(ui, v, &list.rows, list.rows.len().min(n), None);
        } else {
            ui.space(7.);
            episodes(ui, v, query, &list.rows, false);
        }
    }
    if !any {
        empty(ui, v, area, query, true);
    }
}

fn row(card: &EntityCard) -> widgets::EpisodeRow<'_> {
    widgets::EpisodeRow {
        uri: &card.uri,
        title: &card.title,
        show: &card.subtitle,
        images: &card.images,
        episode: card.episode.as_deref(),
        duration_ms: card.duration_ms.or_else(|| card.episode.as_ref().map(|e| e.duration_ms)).unwrap_or_default(),
        query: "",
        active: false,
        playing: false,
        playable: discover::playable(card),
    }
}

/// The episodes of a search. The page that shows nothing else marks the words of the search.
fn episodes(ui: &mut Ui, v: &mut View, query: &Arc<str>, rows: &Rows<ResultRow>, paged: bool) {
    let count = if paged { rows.len() } else { rows.len().min(30) };
    let mut started = None;
    let seen = episode_rows(ui, v, count, if paged { query } else { "" }, |i| entity(rows, i), &mut started);
    if paged {
        v.act(Action::WantRows(Query::Search(query.clone(), Tab::Episodes, 0), seen));
    }
    if let Some(card) = started.and_then(|i| entity(rows, i)) {
        remember_play(v, card);
    }
}

/// Rows of episodes from any page of cards. `started` is the one whose play button was clicked.
pub(super) fn episode_rows<'a>(
    ui: &mut Ui,
    v: &mut View,
    count: usize,
    query: &str,
    of: impl Fn(usize) -> Option<&'a EntityCard>,
    started: &mut Option<usize>,
) -> std::ops::Range<usize> {
    let width = ui.available_width().min(732.);
    let progress = |ui: &Ui, v: &View, i: usize| Some(of(i).is_some_and(|c| widgets::has_progress(ui, v, &row(c))));
    widgets::episode_list(ui, v, count, width, progress, |ui, v, i, area| {
        let Some(card) = of(i) else { return };
        let id = ui.make_id(("episode", &card.uri));
        let r = discover::entity(ui, v, id, area, card);
        let active = discover::current(v, card);
        let playing = active && v.app.player.is_playing.get();
        let touch =
            widgets::episode_row(ui, v, id, area, i > 0, &widgets::EpisodeRow { query, active, playing, ..row(card) });
        if touch.play {
            *started = Some(i);
        }
        if touch.menu {
            v.open_menu(ui, discover::subject(card));
        }
        if r.clicked {
            if matches!(v.app.page().route, Route::Search { .. }) {
                activate(v, card, false);
            } else {
                v.act(Action::Open(card.uri.clone()));
            }
        }
    })
}

/// Explicit in-app history view. The address /search/recent itself is a text query.
pub fn recent(ui: &mut Ui, v: &mut View) {
    widgets::view(ui, v, Query::RecentSearches, v.app.store.recent_searches.view(&()), |ui, v, items| {
        if items.is_empty() {
            return v.act(Action::Replace(Route::Browse.into()));
        }
        widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
            let side = discover::side(ui.available_width());
            ui.space(32.);
            let top = ui.next_pos();
            discover::heading(ui, v, t("Recent searches"), side, None);
            let label = t("Clear recent searches");
            let w = v.text(ui, label, Text::SmallBold).size.x;
            let at = top + vec2(ui.available_width() - side - w, 6.);
            let clear = widgets::button(ui, v, "clear", at, label, Fill::Plain, Size::Small);
            v.mark(ui, label, clear.rect);
            if clear.clicked {
                v.act(Action::Do(Change::ForgetSearches(None)));
                v.act(Action::Replace(Route::Browse.into()));
            }
            let n = widgets::columns(ui.available_width() - 2. * side);
            let w = (ui.available_width() - 2. * side) / n as f32;
            let h = widgets::card_height(w);
            let area = ui.allocate(vec2(ui.available_width(), items.len().div_ceil(n) as f32 * h));
            let first = ((ui.clip.min.y - area.min.y) / h) as usize * n;
            let last = (((ui.clip.max.y - area.min.y) / h) as usize + 1) * n;
            for (i, item) in items.iter().enumerate().take(last).skip(first) {
                let place = rect(area.min.x + side + (i % n) as f32 * w, area.min.y + (i / n) as f32 * h, w, h);
                let card = EntityCard {
                    uri: item.uri.clone(),
                    kind: item.kind,
                    title: item.title.clone(),
                    subtitle: item.subtitle.clone(),
                    images: item.images.clone(),
                    round: matches!(item.kind, UriKind::Artist | UriKind::User | UriKind::Author),
                    ..Default::default()
                };
                widgets::card(ui, v, place, &card);
                let center = vec2(place.max.x - 22., place.min.y + 22.);
                let remove = Rect::from_center_size(center, Vec2::splat(28.));
                let id = ui.make_id(("remove", i));
                ui.focusable(id);
                let r = ui.interact(id, remove, Sense::Click);
                ui.painter().fill(remove, 14., OVER_MEDIA.base);
                ui.painter().icon(center, 16., Icon::Close, crate::theme::OVER_MEDIA.text);
                v.tip(ui, &r, t("Remove"));
                v.mark(ui, "Remove", remove);
                if r.clicked {
                    v.act(Action::Do(Change::ForgetSearches(Some(item.uri.clone()))));
                    if items.len() == 1 {
                        v.act(Action::Replace(Route::Browse.into()));
                    }
                }
            }
        });
    });
}
