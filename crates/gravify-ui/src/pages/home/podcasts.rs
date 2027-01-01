//! Podcasts Following, docs/spec/home.md section 6.
use super::*;
use crate::pages::search;
use crate::pages::your_episodes::Only;
use gravify_state::{Command, Repeat, Shuffle};

#[derive(Default)]
struct List {
    text: String,
    by_show: usize,
    filters: [bool; 3],
    revision: Option<u64>,
    order: Vec<(usize, usize)>,
}

impl List {
    fn rebuild(&mut self, v: &View, home: &HomePage) {
        let needle = self.text.trim().to_lowercase();
        self.order.clear();
        let mut seen = std::collections::HashSet::new();
        for (s, section) in home.sections.iter().enumerate() {
            for (i, card) in section.items.iter().enumerate() {
                let Some(e) = &card.episode else { continue };
                if Only::ALL.iter().zip(self.filters).any(|(only, on)| on && !only.fits(v, e))
                    || (!needle.is_empty()
                        && !card.title.to_lowercase().contains(&needle)
                        && !card.subtitle.to_lowercase().contains(&needle))
                    || !seen.insert(&card.uri)
                {
                    continue;
                }
                self.order.push((s, i));
            }
        }
        let episode = |(s, i): (usize, usize)| home.sections[s].items[i].episode.as_ref().unwrap();
        self.order.sort_by(|&a, &b| {
            let (a, b) = (episode(a), episode(b));
            let date = b.release_date.cmp(&a.release_date);
            if self.by_show == 0 {
                date
            } else {
                a.show_name.cmp(&b.show_name).then(date)
            }
        });
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, home: &HomePage) {
    let key = ui.make_id("following podcasts");
    let mut list: List = ui.ctx.take(key);
    let title = v.text(ui, t("Latest episodes"), Text::TitleSmall);
    let width = ui.available_width() - EDGE * 2.;
    let wrap = title.size.x + 188. + 136. + 10. > width;
    let bar = ui.allocate(vec2(ui.available_width(), if wrap { 92. } else { 52. })).shrink2(vec2(EDGE, 0.));
    ui.painter().text(bar.min, &title, DARK.text);
    let y = bar.max.y - 52.;
    let sort = rect(bar.max.x - 136., y, 136., 32.);
    let field = rect((sort.min.x - 198.).max(bar.min.x), y, 188_f32.min(width - 146.).max(1.), 32.);
    let response = widgets::field(
        ui,
        v,
        key.with("filter"),
        field,
        &mut list.text,
        t("Filter in latest episodes"),
        widgets::Field::FilterWithClear,
    );
    v.mark(ui, "following-search", field);
    let mut changed = response.changed;
    if let Some(sort) =
        widgets::select(ui, v, key.with("sort"), sort, t("Sort by"), &[t("Publish date"), t("Show name")], list.by_show)
    {
        list.by_show = sort;
        changed = true;
    }
    v.mark(ui, "following-sort", sort);
    let mut at = ui.next_pos() + vec2(EDGE, 0.);
    for (i, (label, mark)) in [
        (t("Unplayed"), "following-unplayed"),
        (t("In progress"), "following-progress"),
        (t("Video"), "following-video"),
    ]
    .into_iter()
    .enumerate()
    {
        if at.x + v.text(ui, label, Text::Small).size.x + 24. > bar.max.x && at.x > bar.min.x {
            at.x = bar.min.x;
            at.y += 40.;
        }
        let r = widgets::chip(ui, v, key.with(i), at, label, list.filters[i]);
        v.mark(ui, mark, r.rect);
        if r.clicked {
            list.filters[i] = !list.filters[i];
            if i < 2 {
                list.filters[1 - i] = false;
            }
            changed = true;
        }
        at.x = r.rect.max.x + 8.;
    }
    ui.space(at.y - ui.next_pos().y + 48.);
    let revision = v.app.store.podcast_revision;
    if changed || list.revision != Some(revision) {
        list.revision = Some(revision);
        list.rebuild(v, home);
    }
    if list.order.is_empty() {
        let filtered = list.filters.contains(&true) || !list.text.trim().is_empty();
        let no_shows = if filtered {
            false
        } else {
            let shows = gravify_state::LibraryView {
                filters: vec![gravify_model::LibraryFilter::PodcastsAndShows],
                ..Default::default()
            };
            let no_shows = v.app.store.library.view(&shows).ready().is_some_and(|l| {
                l.rows.is_complete()
                    && !l.rows.loaded().any(|(_, item)| item.kind == gravify_model::LibraryItemKind::Show)
            });
            if v.app.online {
                v.act(Action::Want(Query::Library(shows, 0)));
            }
            no_shows
        };
        let (title, hint) = if no_shows {
            (t("You haven't followed any podcasts yet."), t("Follow your favorites to stay up to date."))
        } else if filtered {
            (t("No episodes available"), t("Try adjusting your filters or follow more podcasts."))
        } else {
            (t("You're all caught up"), t("There are no more new releases from creators you follow."))
        };
        let at = ui.next_pos() + vec2(EDGE, 24.);
        v.write(ui, at, title, Text::TitleSmall, DARK.text);
        let hint = v.wrapped(ui, hint, Text::Body, width, 3);
        ui.painter().text(at + vec2(0., 40.), &hint, DARK.subdued);
        ui.space(80. + hint.size.y);
        if filtered || no_shows {
            let button = widgets::button(
                ui,
                v,
                key.with("browse"),
                ui.next_pos() + vec2(EDGE, 0.),
                t("Browse podcasts"),
                widgets::Fill::White,
                widgets::Size::Medium,
            );
            v.mark(ui, "browse-podcasts", button.rect);
            if button.clicked {
                v.act(Action::Go(Route::Genre("0JQ5DArNBzkmxXHCqFLx2J".into()).into()));
            }
            ui.space(64.);
        }
    }
    let card = |(s, i): (usize, usize)| &home.sections[s].items[i];
    let mut started = None;
    let words = list.text.trim();
    ui.padded(vec2(EDGE, 0.), |ui| {
        search::episode_rows(ui, v, list.order.len(), words, |i| list.order.get(i).map(|&at| card(at)), &mut started)
    });
    if let Some(item) = started.map(|i| card(list.order[i])) {
        if discover::current(v, item) {
            v.act(Action::TogglePlay);
        } else {
            let items: Arc<[_]> =
                list.order.iter().copied().map(card).filter(|c| discover::playable(c)).map(|c| c.uri.clone()).collect();
            if let Some(start) = items.iter().position(|u| u == &item.uri) {
                if v.app.player.repeat.get() != Repeat::Off {
                    v.act(Action::Player(Command::SetRepeat(Repeat::Off)));
                }
                v.act(Action::Player(Command::PlayItems { context: None, items, start, shuffle: Some(Shuffle::Off) }));
            }
        }
    }
    ui.ctx.set(key, list);
}
