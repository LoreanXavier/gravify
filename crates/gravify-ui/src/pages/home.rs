//! Behavior: docs/spec/home.md.
use super::discover::{self, Filter};
use crate::motion::{self, fade, transition, Curve};
use crate::theme::{self, radius, Text, DARK, GREEN, RAISED, TINTED};
use crate::widgets::{self, Shape, Shelf, TopBar};
use crate::words::t;
use crate::{Icon, View};
use gravify_model::{EntityCard, HomePage, HomeSection, PlaylistItemContent, Uri, UriKind};
use gravify_state::{
    feeds::{Entry, History, Recent},
    Action, Failure, Location, Query, Route, View as Stored,
};
use rust_glass::prelude::*;
use std::sync::Arc;

mod podcasts;
mod previews;
mod watch;

#[derive(Default)]
pub(crate) struct Local {
    watch: Option<(crate::viewer::Viewer, watch::Open)>,
    preview: previews::Preview,
    rows: Rows,
}

/// Where the rows of the last frame stood, and in which answer of the server they were.
#[derive(Default)]
struct Rows {
    of: Option<(Option<Arc<str>>, usize)>,
    width: f32,
    /// Counted from the top of the page.
    tops: Vec<(Option<Uri>, Arc<str>, f32)>,
}

const EDGE: f32 = 40.;
/// The bar with the filter chips.
const CHIPS: f32 = 64.;
/// Where the first row begins below the bar, and also while the page is on its way.
const FIRST: f32 = CHIPS + 4.;
/// The same on a page without the bar.
const FIRST_ALONE: f32 = 20.;
const SHORTS: &str = "HomeShortsSectionData";
const FEED: &str = "HomeFeedBaselineSectionData";

pub fn draw(ui: &mut Ui, v: &mut View) {
    let facet = v.app.page().param("facet").map(Arc::<str>::from);
    let store = &v.app.store.home;
    if v.app.online {
        v.act(Action::Want(Query::Home(facet.clone())));
    }
    let home = match store.view(&facet) {
        Stored::Waiting if !v.app.online => return widgets::failed(ui, v, &Failure::Offline),
        Stored::Waiting => return loading(ui, v, facet.is_some()),
        Stored::Failed(_) if facet.is_some() => return v.act(Action::Replace(Route::Home.into())),
        Stored::Failed(why) => return widgets::failed(ui, v, &why),
        Stored::Ready(h) => h,
    };
    let of = (facet.clone(), home.sections.as_ptr() as usize);
    let music;
    let home = if v.app.has(gravify_state::BuiltIn::HidePodcasts) && facet.is_none() {
        music = crate::extensions::built_in::music_only(home);
        &music
    } else {
        home
    };
    watch::over(ui, v, home, |ui, v| page(ui, v, home, of));
    if v.local.home.watch.is_some() {
        v.local.home.preview = Default::default();
    }
}

/// Another answer has come. The page stays on the row that somebody looks at, and what was pressed before is not what
/// lies there now.
fn keep_place(ui: &mut Ui, v: &mut View, before: Rows, area: Rect, bar: f32) {
    let rows = &v.local.home.rows;
    let same = |of: &Rows| of.of.as_ref().map(|of| of.0.clone());
    if v.scroll.top <= 0. || before.width != rows.width || same(&before) != same(rows) {
        return;
    }
    let seen = v.scroll.top + bar;
    let first = before.tops.iter().rposition(|row| row.2 <= seen).unwrap_or(0);
    let moved =
        before.tops[first..].iter().take_while(|row| row.2 < seen + area.height()).find_map(|(uri, title, top)| {
            let row = rows.tops.iter().find(|row| row.0 == *uri && (uri.is_some() || row.1 == *title))?;
            Some(row.2 - top)
        });
    if let Some(moved) = moved.filter(|by| by.abs() >= 0.5) {
        v.local.scroll_to = Some((v.scroll.top + moved).max(0.));
        ui.ctx.request_relayout();
    }
}

fn page(ui: &mut Ui, v: &mut View, home: &HomePage, of: (Option<Arc<str>>, usize)) {
    let facet = of.0.clone();
    let facet = facet.as_deref();
    let following = facet.is_some_and(|f| f.ends_with("-following-chip"));
    if home.sections.is_empty() && !following {
        let area = ui.available().intersect(ui.clip);
        let words = [t("Nothing here yet"), t("Play something, and Spotify will suggest more like it.")];
        if widgets::empty(ui, v, area, widgets::Mood::Asleep, words[0], words[1], Some(t("Find songs"))) {
            v.act(Action::Go(Route::Browse.into()));
        }
        return v.mark(ui, "home-empty", area);
    }
    let area = ui.available();
    let (bar, start) = if home.chips.is_empty() { (0., FIRST_ALONE) } else { (CHIPS, FIRST) };
    widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
        let origin = ui.next_pos();
        let width = ui.available_width();
        let rows = Rows { of: Some(of), width, tops: Vec::with_capacity(home.sections.len()) };
        let before = std::mem::replace(&mut v.local.home.rows, rows);
        let another = before.of.is_some() && before.of != v.local.home.rows.of;
        let input = &ui.ctx.input;
        let still = input.pointer.is_some_and(|p| (p - input.press_origin).length() <= 5.);
        if another && still && (input.down || input.released) && area.contains(input.press_origin) {
            ui.ctx.cancel_press_on(ui.layer);
        }
        let first = home.sections.iter().find(|s| !s.items.is_empty()).filter(|s| &*s.section_type == SHORTS);
        if v.app.online {
            let items = first.map_or(&[][..], |s| s.items.as_slice());
            let layout = Shortcuts::new(origin + vec2(EDGE, start + v.local.home_slot), width - 2. * EDGE, items.len());
            let over = (0..layout.count).find(|&i| {
                ui.pointer_in(layout.place(i)) && ui.ctx.input.pointer.is_some_and(|p| p.y >= area.min.y + bar)
            });
            let color =
                items.get(over.unwrap_or(0)).and_then(|it| it.color).map_or(*theme::HOME_FALLBACK, widgets::solid);
            let id = ui.make_id("home color");
            let mut channel = |n, x| transition(ui.ctx, id.with(n), x, motion::HOME_GRADIENT, Curve::EASE);
            let top = Color::rgb(channel(0, color.r), channel(1, color.g), channel(2, color.b));
            let header = Rect::from_min_size(origin, vec2(width, 256.));
            // The grain lies below the scrim, so it fades out with the color.
            widgets::fall(ui, v, header, top);
            v.mark(ui, "home-gradient", header);
        }
        ui.space(start + v.local.home_slot);
        let clip = ui.clip;
        ui.clip.min.y += bar;
        let podcasts = facet == Some("podcasts-following-chip");
        if following && !podcasts {
            discover::heading(ui, v, t("Latest releases"), EDGE, None);
            if home.sections.first().is_none_or(|s| s.items.is_empty()) {
                let center = area.center();
                let title = v.text(ui, t("You're all caught up"), Text::TitleSmall);
                ui.painter().icon(center - vec2(0., 48.), 48., Icon::CheckCircle, *GREEN);
                ui.painter().text(center - title.size * 0.5, &title, DARK.text);
                let hint = t("There are no more new releases from artists you follow.");
                let detail = v.wrapped(ui, hint, Text::Body, width - 2. * EDGE, 3);
                ui.painter().text(center + vec2(-detail.size.x / 2., title.size.y), &detail, DARK.subdued);
            }
        }
        if podcasts {
            podcasts::draw(ui, v, home);
        } else {
            sections(ui, v, home, origin.y);
            if another {
                keep_place(ui, v, before, area, bar);
            }
        }
        previews::finish(v);
        ui.clip = clip;
        if bar > 0. {
            let id = ui.make_id("sticky");
            let opacity = fade(ui.ctx, id, origin.y < area.min.y, motion::STICKY_CHIPS, Curve::EASE_OUT);
            let y = (origin.y + v.local.home_slot).max(area.min.y);
            let top = Rect::from_min_size(vec2(area.min.x, y), vec2(width, bar));
            v.ground(ui, top, 0., opacity);
            filters(ui, v, top, home, facet);
        }
        v.mark(
            ui,
            if facet.is_some() { "home-subfeed-page" } else { "home-page" },
            Rect { min: origin + vec2(0., bar), max: ui.next_pos() + vec2(width, 0.) },
        );
    });
}

/// What is known without the history service: the shelf of Home, or else what was played since the start. `None` while
/// Home is on its way.
pub(super) fn recents(v: &mut View) -> Option<History> {
    if v.app.online {
        v.act(Action::Want(Query::Home(None)));
    }
    let home = v.app.store.home.view(&None);
    let waiting = matches!(home, Stored::Waiting) && v.app.online;
    let shelf = home
        .ready()
        .and_then(|h| h.sections.iter().find(|s| &*s.section_type == "HomeRecentlyPlayedSectionData"))
        .map_or(&[][..], |s| s.items.as_slice());
    let mut entries: Vec<Entry> = shelf.iter().cloned().map(Into::into).collect();
    if entries.is_empty() {
        let played = v.app.player.queue.history.as_deref().unwrap_or_default();
        if played.is_empty() && waiting {
            return None;
        }
        entries.extend(played.iter().map(|played| {
            Entry::from(match &played.item {
                PlaylistItemContent::Track(song) => EntityCard {
                    kind: UriKind::Track,
                    uri: song.uri.clone(),
                    title: song.name.clone(),
                    subtitle: song.artist_names().into(),
                    images: song.images.clone(),
                    track: Some(song.clone()),
                    ..Default::default()
                },
                PlaylistItemContent::Episode(episode) => EntityCard {
                    kind: UriKind::Episode,
                    uri: episode.uri.clone(),
                    title: episode.name.clone(),
                    subtitle: episode.show_name.clone(),
                    images: episode.images.clone(),
                    episode: Some(episode.clone()),
                    ..Default::default()
                },
            })
        }));
    }
    Some(History::new(entries.into_iter().map(|entry| Recent::Item(Arc::new(entry))).collect()))
}

fn filters(ui: &mut Ui, v: &mut View, top: Rect, home: &HomePage, active: Option<&str>) {
    let root = Location::from(Route::Home);
    let mut chips = vec![Filter { label: t("All"), on: active.is_none(), child: false, to: root.clone() }];
    for chip in &home.chips {
        if chip.id.is_empty() || chip.label.is_empty() || &*chip.id == "wrapped-chip" {
            continue;
        }
        let parent = root.clone().with("facet", &chip.id);
        let open = active == Some(&chip.id) || chip.children.iter().any(|c| active == Some(&c.id));
        chips.push(Filter {
            label: &chip.label,
            on: open,
            child: false,
            to: if open { root.clone() } else { parent.clone() },
        });
        if open {
            for c in &chip.children {
                let on = active == Some(&c.id);
                chips.push(Filter {
                    label: &c.label,
                    on,
                    child: true,
                    to: if on { parent.clone() } else { root.clone().with("facet", &c.id) },
                });
            }
        }
    }
    discover::chips(ui, v, rect(top.min.x + EDGE, top.min.y + 20., top.width() - 2. * EDGE, 32.), &chips, false);
}

fn gap(width: f32) -> f32 {
    if width < 1024. {
        32.
    } else {
        40.
    }
}

fn sections(ui: &mut Ui, v: &mut View, home: &HomePage, top: f32) {
    for (i, group) in home.sections.chunk_by(|a, b| &*a.section_type == FEED && &*b.section_type == FEED).enumerate() {
        let s = &group[0];
        let kind = &*s.section_type;
        if group.len() == 1 && s.items.is_empty() {
            continue;
        }
        v.local.home.rows.tops.push((s.uri.clone(), s.title.clone(), ui.next_pos().y - top));
        let all = s
            .header
            .uri
            .as_ref()
            .filter(|u| u.kind() == UriKind::Genre)
            .or(s.uri.as_ref())
            .and_then(Route::of)
            .map(Location::from);
        match kind {
            SHORTS if v.app.online => {
                let layout =
                    Shortcuts::new(ui.next_pos() + vec2(EDGE, 0.), ui.available_width() - 2. * EDGE, s.items.len());
                for (n, item) in s.items.iter().take(layout.count).enumerate() {
                    shortcut(ui, v, layout.place(n), item, n);
                }
                if layout.count > 0 {
                    ui.space(layout.height() + gap(ui.available_width()));
                }
            }
            FEED => feed(ui, v, group, false),
            "HomeSpotlightSectionData" | "HomePromotionSectionData" => feed(ui, v, group, true),
            "HomeMusicVideosSectionData" | "HomeWatchFeedSectionData" => {
                let watch = kind == "HomeWatchFeedSectionData";
                discover::heading(ui, v, &s.title, EDGE, if watch { None } else { all });
                let width = ui.available_width() - 2. * EDGE;
                let w = if watch { 156.0_f32 } else { 256. }.min(width);
                let h = w * if watch { 533. / 300. } else { 9. / 16. } + 56.;
                let area = ui.allocate(vec2(ui.available_width(), h));
                if area.intersects(&ui.clip) {
                    ui.in_rect(i, area.shrink2(vec2(EDGE, 0.)), |ui| {
                        ScrollArea::horizontal()
                            .height(h)
                            .bars(false)
                            .content_width((w + 16.) * s.items.len() as f32)
                            .show(ui, |ui| {
                                let start = ui.next_pos();
                                let first = ((ui.clip.min.x - start.x) / (w + 16.)) as usize;
                                for (n, item) in
                                    s.items.iter().enumerate().skip(first).take((width / (w + 16.)).ceil() as usize + 1)
                                {
                                    let place = rect(start.x + n as f32 * (w + 16.), start.y, w, h);
                                    if watch {
                                        watch::card(ui, v, place, item);
                                    } else {
                                        discover::media(ui, v, place, item);
                                    }
                                }
                            });
                    });
                }
                ui.space(24.);
            }
            "" | "HomeGenericSectionData" | "HomeGridSectionData" | "HomeRecentlyPlayedSectionData" => {
                let all = if kind == "HomeRecentlyPlayedSectionData" { Some(Route::Recents.into()) } else { all };
                let about = s.header.name.as_ref().map(|(name, words)| (&**name, &**words));
                let shelf = Shelf { title: &s.title, about, subtitle: s.subtitle.as_deref(), all, all_label: None };
                widgets::home_shelf(ui, v, i, &shelf, &s.items, EDGE, &s.header.images);
                // The padding of the cards counts as room between shelves.
                ui.space(gap(ui.available_width()) - 16. - theme::space::looser(v.narrow));
            }
            _ => {}
        }
    }
}

struct Shortcuts {
    at: Vec2,
    count: usize,
    columns: usize,
    height: f32,
    gap: f32,
    width: f32,
}

impl Shortcuts {
    fn new(at: Vec2, width: f32, count: usize) -> Self {
        let count = count.min(8);
        let columns = if width < 700. {
            2
        } else if count.is_multiple_of(4) {
            4
        } else {
            3
        };
        let (height, gap) = if width >= 1599. {
            (80., 12.)
        } else if width >= 1141. {
            (64., 12.)
        } else {
            (48., 8.)
        };
        Self { at, count, columns, height, gap, width: (width + gap) / columns as f32 - gap }
    }
    fn place(&self, i: usize) -> Rect {
        rect(
            self.at.x + (i % self.columns) as f32 * (self.width + self.gap),
            self.at.y + (i / self.columns) as f32 * (self.height + self.gap),
            self.width,
            self.height,
        )
    }
    fn height(&self) -> f32 {
        self.count.div_ceil(self.columns) as f32 * (self.height + self.gap) - self.gap
    }
}

/// Where the title of a shortcut and the bar of a started episode begin. Both together stand 3 px above the middle.
fn shortcut_lines(h: f32, title: f32, progress: bool) -> (f32, f32) {
    if !progress {
        return ((h - title) / 2., h);
    }
    let gap = if h < 64. { 8. } else { 10. };
    let top = (h - title - gap - 4.) / 2. - 3.;
    (top, top + title + gap)
}

fn shortcut(ui: &mut Ui, v: &mut View, area: Rect, item: &EntityCard, index: usize) {
    if !area.intersects(&ui.clip) {
        return;
    }
    let id = ui.make_id(("shortcut", index, &item.uri));
    let r = discover::entity(ui, v, id, area, item);
    let h = area.height();
    let small = h < 64.;
    let padding = if small { 8. } else { 16. };
    let play = if small { 32. } else { 48. };
    let center = vec2(area.max.x - 8. - play / 2., area.center().y);
    let current = discover::current(v, item);
    let (playing, sign) = (current && v.app.player.is_playing.get(), widgets::has_sign(v, current));
    let hover = ui.pointer_in(area)
        || ui.ctx.shows_focus(id)
        || ui.ctx.shows_focus(ui.make_id(id.with("play")))
        || v.local.menu.as_ref().is_some_and(|m| area.contains(m.at));
    let shown = fade(ui.ctx, id, hover, motion::SHORTCUT, Curve::EASE);
    let tone = theme::shortcut(v.pictures.color(&item.images).or(item.color));
    match tone {
        Some([left, right]) => {
            ui.painter().gradient(area, *radius::BASE, left, right, vec2(1., 0.));
            ui.painter().fill(area, *radius::BASE, theme::SHORTCUT_HOVER.fade(shown));
        }
        None => ui.painter().fill(area, *radius::BASE, TINTED.base.lerp(*theme::SHORTCUT_HOVER, shown)),
    }
    let art = Rect::from_min_size(area.min, Vec2::splat(h));
    let clip = ui.clip;
    ui.clip = clip.intersect(area);
    if tone.is_some() {
        // Behind the round corners at the left the shadow would show as a square.
        ui.clip.min.x = ui.clip.min.x.max(art.center().x);
    }
    ui.painter().shadow(art.translate(vec2(0., 8.)), *radius::BASE, 24., *theme::HERO_SHADOW);
    ui.clip = clip.intersect(area);
    widgets::picture_tinted(
        ui,
        v,
        art,
        &item.images,
        item.color,
        widgets::Blank::of(&item.uri, item.kind),
        Shape::Square(*radius::BASE),
    );
    let can = discover::playable(item) && item.kind != UriKind::Show;
    let progress = item.episode.as_ref().filter(|e| !e.finished && e.played_ms > 0 && e.duration_ms > 0);
    let fresh = !sign
        && item
            .episode
            .as_ref()
            .is_some_and(|e| widgets::new_episode(e, e.finished, e.played_ms, time::OffsetDateTime::now_utc()));
    let reserve = if can && (hover || sign) { play + 16. } else { padding };
    let room = (area.width() - h - padding - reserve - if fresh { 16. } else { 0. }).max(1.);
    let style = if small { Text::SmallBold } else { Text::BodyBold };
    let title = v.wrapped(ui, &item.title, style, room, if progress.is_some() && h < 80. { 1 } else { 2 });
    let (top, bar) = shortcut_lines(h, title.size.y, progress.is_some());
    let at = vec2(art.max.x + padding, area.min.y + top);
    ui.painter().text(at, &title, DARK.text);
    if let Some(e) = progress {
        let bar = rect(at.x, area.min.y + bar, room, 4.);
        ui.painter().fill(bar, 2., TINTED.base);
        ui.painter().fill(
            rect(bar.min.x, bar.min.y, room * (e.played_ms as f32 / e.duration_ms as f32).min(1.), 4.),
            2.,
            DARK.text,
        );
        v.mark(ui, "progressbar", bar);
    }
    if can && shown > 0. {
        let opacity = ui.opacity;
        ui.opacity *= shown;
        if widgets::play_button(ui, v, id.with("play"), center, play, playing).clicked {
            discover::play(v, item);
        }
        ui.opacity = opacity;
    } else if sign {
        widgets::playing_sign(ui, v, Rect::from_center_size(center, Vec2::splat(14.)));
    }
    if r.clicked || (r.middle_clicked && ui.pointer_in(art)) {
        v.act(Action::Open(item.uri.clone()));
    }
    let mut tip = &*item.title;
    if let Some(episode) = &item.episode {
        if ui.pointer_in(art) && !episode.show_name.is_empty() {
            tip = &episode.show_name;
        }
        if fresh {
            let at = vec2(area.max.x - reserve - 8., area.center().y);
            let dot = Rect::from_center_size(at, Vec2::splat(8.));
            ui.painter().fill(dot, 4., theme::CHIP_FOCUS);
            v.mark(ui, "new-episode", dot);
            if ui.pointer_in(dot.expand(4.)) {
                tip = t("New episode");
            }
        }
    }
    v.tip(ui, &r, tip);
    ui.clip = clip;
    ui.focus_ring(id, area, *radius::BASE);
    v.mark(ui, "shortcut-background", area);
    v.mark(ui, "shortcut-image", art);
}

fn feed(ui: &mut Ui, v: &mut View, group: &[HomeSection], hero: bool) {
    let width = ui.available_width() - 2. * EDGE;
    let columns = if hero { 1 } else { ((width + 24.) / 400.).floor().max(1.) as usize };
    let w = (width + 24.) / columns as f32 - 24.;
    let h = if hero { 300. } else { (w * 742. / 570.).clamp(400., 742.) };
    let origin = ui.next_pos() + vec2(EDGE, 0.);
    let count = if hero { usize::from(!group[0].items.is_empty()) } else { group.len() };
    let first = ((ui.clip.min.y - origin.y) / (h + 24.)) as usize * columns;
    let last = (((ui.clip.max.y - origin.y) / (h + 24.)) as usize + 1) * columns;
    // Preload feed card covers one viewport ahead.
    let ahead_last = (((ui.clip.max.y + ui.clip.height() - origin.y) / (h + 24.)) as usize + 1) * columns;
    for s in group.iter().take(ahead_last.min(count)).skip(last.min(count)) {
        if let Some(card) = s.items.first() {
            let side = if h >= 400. { (h - 308.).min(w - 40.).min(300.) } else { (w - 40.).min(88.) };
            v.pictures.ahead(ui.ctx, &card.images, Vec2::splat(side.max(1.)));
        }
    }
    for (i, s) in group.iter().enumerate().take(last.min(count)).skip(first) {
        let area = rect(origin.x + (i % columns) as f32 * (w + 24.), origin.y + (i / columns) as f32 * (h + 24.), w, h);
        if !area.intersects(&ui.clip) {
            continue;
        }
        let key = ui.make_id(("spotlight", &s.uri));
        let mut index = if hero {
            ui.ctx.try_get::<usize>(key).unwrap_or_default().min(s.items.len().saturating_sub(1))
        } else {
            0
        };
        let Some(card) = s.items.get(index) else { continue };
        big_card(ui, v, area, s, card);
        if hero && s.items.len() > 1 {
            for (n, icon, tip, enabled) in [
                (0, Icon::ChevronLeft, t("Previous"), index > 0),
                (1, Icon::ChevronRight, t("Next"), index + 1 < s.items.len()),
            ] {
                let at = vec2(area.max.x - 64. + 32. * n as f32, area.min.y + 24.);
                if widgets::icon_button(ui, v, key.with(n), at, icon, 16., false, enabled, tip).clicked {
                    index = if n == 0 { index - 1 } else { index + 1 };
                    ui.ctx.set(key, index);
                }
            }
        }
    }
    ui.space(count.div_ceil(columns) as f32 * (h + 24.));
}

fn big_card(ui: &mut Ui, v: &mut View, area: Rect, section: &HomeSection, card: &EntityCard) {
    let id = ui.make_id(("feed", &card.uri));
    let r = discover::entity(ui, v, id, area, card);
    let color = card.color.map_or(RAISED.highlight, widgets::solid);
    ui.painter().gradient(area, *radius::PANEL, theme::tinted(color), DARK.highlight, vec2(0., 1.));
    let inner = area.shrink(20.);
    let icon = match section.header.icon.as_deref() {
        Some("ALBUM") => Icon::Album,
        Some("PODCAST") => Icon::Podcast,
        _ => Icon::Music,
    };
    ui.painter().icon(inner.min + vec2(8., 10.), 16., icon, DARK.text);
    let label = v.fit(ui, &section.title, Text::SmallBold, inner.width() - 40.);
    ui.painter().text(inner.min + vec2(24., 0.), &label, DARK.text);
    let tall = area.height() >= 400.;
    let side = if tall { (area.height() - 308.).min(inner.width()).min(300.) } else { inner.width().min(88.) };
    let art = Rect::from_center_size(vec2(inner.center().x, inner.min.y + 32. + side / 2.), Vec2::splat(side));
    widgets::picture_tinted(
        ui,
        v,
        art,
        &card.images,
        card.color,
        widgets::Blank::of(&card.uri, card.kind),
        Shape::Square(*radius::CARD),
    );
    if tall {
        previews::control(ui, v, card, art, inner, id);
    }
    let mut y = art.max.y + 12.;
    let size = if area.width() >= 430. {
        Text::TitleMedium
    } else if area.width() > 340. {
        Text::TitleSmall
    } else {
        Text::TitleExtraSmall
    };
    let title = v.wrapped(ui, &card.title, size, inner.width(), if tall { 2 } else { 1 });
    ui.painter().text(vec2(inner.min.x, y), &title, DARK.text);
    y += title.size.y + 4.;
    let explicit =
        card.kind == UriKind::Episode && (card.explicit || card.episode.as_ref().is_some_and(|e| e.explicit));
    let mut x = inner.min.x;
    let mut room = inner.width();
    if explicit {
        widgets::explicit_badge(ui, v, vec2(x, y + 2.));
        x += 20.;
        room = (room - 20.).max(1.);
    }
    let line = v.fit(ui, &card.subtitle, Text::Small, room);
    ui.painter().text(vec2(x, y), &line, DARK.subdued);
    if tall {
        if let Some(description) = section.description.as_deref().filter(|d| !d.is_empty()) {
            let key = id.with("expanded");
            let expanded = ui.ctx.try_get::<bool>(key).unwrap_or(false);
            let text = v.pretty(ui, description, Text::Small, inner.width(), if expanded { 4 } else { 1 });
            let at = vec2(inner.min.x, inner.max.y - 92. - text.size.y);
            if expanded {
                ui.painter().fill(Rect { min: at - vec2(4., 4.), max: inner.max }, *radius::BASE, RAISED.base);
            }
            ui.painter().text(at, &text, DARK.text);
            let button = widgets::button(
                ui,
                v,
                key,
                vec2(inner.min.x, inner.max.y - 92.),
                if expanded { t("Show less") } else { t("Show more") },
                widgets::Fill::Plain,
                widgets::Size::Small,
            );
            if button.clicked {
                ui.ctx.set(key, !expanded);
            }
            v.mark(ui, "big-card-expand", button.rect);
        }
    }
    let play = inner.max - Vec2::splat(24.);
    discover::actions(ui, v, id, card, play - vec2(36., 0.));
    if discover::playable(card)
        && widgets::play_button(
            ui,
            v,
            id.with("play"),
            play,
            48.,
            discover::current(v, card) && v.app.player.is_playing.get(),
        )
        .clicked
    {
        discover::play(v, card);
    }
    if r.clicked {
        v.act(Action::Open(card.uri.clone()));
    }
    v.mark(ui, "big-card", area);
}

fn loading(ui: &mut Ui, v: &mut View, subfeed: bool) {
    let area = ui.available();
    let grid = Shortcuts::new(area.min + vec2(EDGE, FIRST), area.width() - 2. * EDGE, 8);
    for i in 0..8 {
        widgets::skeleton(ui, grid.place(i), *radius::BASE);
    }
    v.mark(ui, "home-first-row", grid.place(0));
    let start = grid.at + vec2(0., grid.height() + 56.);
    let w = (area.width() - 2. * EDGE) / widgets::columns(area.width() - 2. * EDGE) as f32;
    for i in 0..if subfeed { 50 } else { 6 } {
        let y = start.y + i as f32 * (w + 72.);
        if y > area.max.y {
            break;
        }
        widgets::skeleton(ui, rect(start.x, y, w, 24.), *radius::BASE);
        for n in 0..6 {
            let x = start.x + n as f32 * w;
            if x + w > area.max.x {
                break;
            }
            widgets::skeleton(ui, rect(x, y + 40., w - 16., w - 16.), *radius::CARD);
        }
    }
    v.mark(ui, if subfeed { "home-subfeed-page" } else { "home-page-skeleton" }, area);
    widgets::slow(ui, v, area.intersect(ui.clip));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_bar_of_a_started_episode_pushes_the_title_up_as_measured() {
        assert_eq!(super::shortcut_lines(48., 20., true), (5., 33.));
        assert_eq!(super::shortcut_lines(64., 22., true), (11., 43.));
        assert_eq!(super::shortcut_lines(48., 20., false).0, 14.);
    }

    #[test]
    fn episode_badge_excludes_finished_and_week_old_releases() {
        let now = time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(7);
        let mut ep = gravify_model::Episode {
            release_date: Some("1970-01-01T00:00:00Z".into()),
            played_ms: 300_000,
            ..Default::default()
        };
        let fresh = |ep: &gravify_model::Episode, now| widgets::new_episode(ep, ep.finished, ep.played_ms, now);
        assert!(!fresh(&ep, now));
        let recent = now - time::Duration::seconds(1);
        assert!(fresh(&ep, recent));
        ep.finished = true;
        assert!(!fresh(&ep, recent));
        ep.finished = false;
        ep.played_ms += 1;
        assert!(!fresh(&ep, recent));
    }

    #[test]
    fn shortcut_breakpoints_apply_to_the_inner_width() {
        for (width, n, columns, h) in
            [(699., 8, 2, 48.), (700., 7, 3, 48.), (700., 8, 4, 48.), (1141., 8, 4, 64.), (1599., 12, 4, 80.)]
        {
            let grid = Shortcuts::new(Vec2::ZERO, width, n);
            assert_eq!((grid.columns, grid.height, grid.count), (columns, h, n.min(8)));
            assert_eq!(grid.place(columns - 1).max.x, width);
        }
    }
}
