//! docs/spec/artist.md
pub(crate) mod about;
pub(super) mod discography;
mod tour;

use super::music::{self, Bar};
use super::{concert, concerts};
use crate::dialogs;
use crate::motion::{fade, transition, Curve, ARRIVE_MS};
use crate::selection::Caps;
use crate::theme::{radius, Text, DARK, VERIFIED};
use crate::view::View;
use crate::widgets::{self, Column, Fill, Header, Shape, Shelf, Size, Song, TopBar, TrackList};
use crate::words::{count, count_short, put, shortened, t};
use crate::Icon;
use gravify_model::{ArtistShelfKind, EntityCard, ImageSet, ReleaseKind, Track, Uri, UriKind};
use gravify_state::music::{ArtistDetails, Setting};
use gravify_state::{
    Action, ArtistPage as Page, Change, Command, Dialog, DiscographyFilter as Filter, Location, Query, RightPanel,
    Route,
};
use rust_glass::prelude::*;

fn location(a: &ArtistDetails, page: Page) -> Location {
    Route::Artist(a.uri.id().into(), page).into()
}

pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri, page: Page) {
    v.mark(ui, "artist-page", ui.available());
    if page == Page::Overview && v.app.page().param("pageUri").and_then(|s| Uri::parse(s).ok()).is_some() {
        let mut path = v.app.page().clone();
        path.route = Route::Artist(uri.id().into(), Page::Discography(Filter::All));
        v.act(Action::Replace(path));
        return;
    }
    if v.app.online && matches!(page, Page::Overview | Page::Saved | Page::SavedReleases) {
        v.act(Action::Want(Query::ArtistSaved(uri.clone())));
    }
    widgets::view(ui, v, Query::Artist(uri.clone()), v.app.store.artists.view(uri), |ui, v, a| match page {
        Page::Overview => overview(ui, v, a),
        Page::Discography(filter) => discography::draw(ui, v, a, filter),
        Page::Concerts => tour::draw(ui, v, a),
        Page::Saved | Page::SavedReleases => saved(ui, v, a, page),
        _ => collection(ui, v, a, page),
    });
}

fn overview(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    let play = music::play(v, &a.uri);
    let bar = TopBar {
        title: &a.name,
        color: a.color,
        shades: a.shades,
        from: ui.ctx.screen.height() * 0.4,
        about: Some(&a.uri),
        play: Some(play.clone()),
    };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        header(ui, v, a, &a.name);
        let mut actions = Bar::new(ui, v);
        if !a.banned {
            actions.primary(ui, v, play, true)
        }
        actions.feed(ui, v, &a.feed, a.feed_uri.as_ref(), &a.name);
        if a.banned {
            if actions.icon(ui, v, "ban-button", Icon::Ban, true, true, t("Allow to play this artist")).clicked {
                v.act(Action::Do(Change::Hide { uri: a.uri.clone(), context: None, to: false }))
            }
        } else {
            actions.shuffle(ui, v, &a.uri, &a.name);
            let on = music::saved(v, &a.uri, a.saved);
            let label = if on { t("Following") } else { t("Follow") };
            let place = actions.take(v.text(ui, label, Text::SmallBold).size.x + 34.);
            let r = widgets::button(
                ui,
                v,
                "follow",
                vec2(place.min.x + 1., place.center().y - 16.),
                label,
                Fill::Outline,
                Size::Small,
            );
            v.mark(ui, "follow-button", r.rect);
            if r.clicked {
                v.act(music::save(&a.uri, !on))
            }
        }
        actions.more(ui, v, &a.uri, &a.name);
        ui.space(8.);
        first_row(ui, v, a);
        discography::shelf(ui, v, a);
        shelf(ui, v, a, Page::Featuring, &a.featuring);
        shelf(ui, v, a, Page::RelatedVideos, &a.videos);
        shelf(ui, v, a, Page::RelatedOtherVideos, &a.other_videos);
        if !a.concerts.is_empty() {
            music::heading(ui, v, t("On Tour"));
            concert::grid(ui, v, a);
            let place = ui.allocate(vec2(ui.available_width(), 48.));
            let label =
                count("View all upcoming concerts ({0})", "View all upcoming concerts ({0})", a.concerts.len() as u64);
            let r = widgets::button(
                ui,
                v,
                "concerts",
                place.min + vec2(music::side(place.width()), 0.),
                &label,
                Fill::Plain,
                Size::Small,
            );
            v.mark(ui, "concerts-link", r.rect);
            if r.clicked {
                v.act(Action::Go(location(a, Page::Concerts)))
            }
        }
        if !a.merch.is_empty() {
            music::heading(ui, v, t("Merch"));
            for (i, item) in a.merch.iter().take(6).enumerate() {
                let width = ui.available_width();
                let row = ui.allocate(vec2(width, 72.)).shrink2(vec2(music::side(width), 0.));
                if !row.intersects(&ui.clip) {
                    continue;
                }
                let image = Rect::from_min_size(row.min + vec2(0., 4.), Vec2::splat(64.));
                widgets::picture(ui, v, image, &item.images, UriKind::Other, Shape::Square(*radius::BASE));
                let text = v.fit(ui, &item.name, Text::BodyBold, row.width() - 80.);
                ui.painter().text(row.min + vec2(80., 12.), &text, DARK.text);
                if let Some(price) = &item.price {
                    v.write(ui, row.min + vec2(80., 36.), price, Text::Small, DARK.subdued);
                }
                v.mark(ui, "merch-item", row);
                if let Some(url) = item.url.as_deref().filter(|u| u.starts_with("https://")) {
                    let id = ui.make_id(("merch", i));
                    ui.focusable(id);
                    if ui.interact(id, row, Sense::Click).clicked {
                        v.act(Action::OpenUrl(url.to_owned()))
                    }
                }
            }
        }
        about::card(ui, v, a);
        shelf(ui, v, a, Page::DiscoveredOn, &a.discovered);
        shelf(ui, v, a, Page::Playlists, &a.playlists);
        shelf(ui, v, a, Page::Related, &a.related_artists);
        shelf(ui, v, a, Page::AppearsOn, &a.appears_on);
    });
    about::dialogs(ui.ctx, v);
}

fn header(ui: &mut Ui, v: &mut View, a: &ArtistDetails, title: &str) {
    let listeners = a.monthly_listeners;
    let short = if listeners >= 1_000_000 {
        shortened(format!("{:.1}M", listeners as f64 / 1e6))
    } else if listeners >= 1000 {
        shortened(format!("{:.1}K", listeners as f64 / 1e3))
    } else {
        listeners.to_string()
    };
    let line = count_short("{0} monthly listeners", listeners, &short);
    if a.header_image.is_empty() {
        let head = Header {
            images: &a.avatar,
            kind: UriKind::Artist,
            color: a.color,
            shades: a.shades,
            title,
            over: if a.verified { t("Verified Artist") } else { "" },
            description: None,
        };
        let cover = widgets::header(ui, v, &head, |ui, v, at, _| {
            v.write(ui, at, &line, Text::Body, DARK.text);
        });
        let r = music::entity(ui, v, cover, "artist-avatar", &a.uri, &a.name, true);
        dialogs::cover::source(ui, v, &r, &a.avatar, UriKind::Artist, cover.width() / 2., &a.uri, &a.name);
        return;
    }
    let area = ground(ui, v, a);
    let width = area.width();
    // The name stands on the picture, which is dark in every theme.
    let _picture = crate::theme::enter(crate::theme::Region::Media);
    let at = foot(area, width);
    // The badge stands between the name and the listeners. The name makes room for it while the page arrives.
    let below = at.y - if a.verified { 28. } else { 0. };
    let scale = ui.ctx.pixels_per_point;
    let lift = ((at.y - below) * (1. - v.arriving) * scale).round() / scale;
    let place = name(ui, vec2(at.x, below + lift), width, title);
    ui.opacity *= v.arriving;
    let line_size = v.write(ui, at + vec2(0., 5.), &line, Text::Body, DARK.text);
    let numbers = Rect::from_min_size(at + vec2(0., 5.), line_size);
    v.mark(ui, "monthly-listeners", numbers);
    let stat = ui.interact(ui.make_id("listeners"), numbers, Sense::Hover);
    ui.ctx.access_label(stat.id, count("{0} monthly listeners", "{0} monthly listeners", listeners));
    v.mark(ui, "artist-monthly-listeners", stat.rect);
    music::label(ui, v, place, "adaptiveEntityTitle", &a.uri, &a.name, true);
    if a.verified {
        let label = v.text(ui, t("Verified by Spotify"), Text::SmallBold);
        let badge = rect(at.x, below, label.size.x + 32., 24.);
        ui.painter().icon(vec2(at.x + 12., badge.center().y), 24., Icon::Verified, VERIFIED);
        ui.painter().text(badge.min + vec2(32., 2.), &label, DARK.text);
        v.mark(ui, "artist-verified-badge", badge);
        if ui.interact(ui.make_id("verified"), badge, Sense::Click).clicked {
            v.local.music.badges = true
        }
    }
}

/// The wide picture at the top. Returns its place.
fn ground(ui: &mut Ui, v: &mut View, a: &ArtistDetails) -> Rect {
    let area = ui.allocate(vec2(ui.available_width(), ui.ctx.screen.height() * 0.4));
    v.mark(ui, "entity-header", area);
    let color = a.color.map_or(DARK.line, widgets::solid);
    let shown = ui.opacity;
    if v.arriving < 1. {
        widgets::backdrop(ui, v, area, DARK.line, None);
        ui.opacity *= v.arriving;
    }
    ui.painter().fill(area, 0., color);
    widgets::header_picture(ui, v, area, &a.header_image, a.shades.map_or(color, |s| widgets::solid(s.bottom)));
    widgets::glow(ui, v, area, color, a.shades);
    ui.opacity = shown;
    area
}

/// Where the line with the listeners starts.
fn foot(area: Rect, width: f32) -> Vec2 {
    let pad = music::side(width);
    vec2((area.min.x + pad).round(), (area.max.y - pad).round() - 32.)
}

/// The big name, with its lower edge at `at`.
fn name(ui: &mut Ui, at: Vec2, width: f32, title: &str) -> Rect {
    let room = width - music::side(width) * 2.;
    let font = crate::theme::artist_title(width);
    let available = (room - 4.).max(1.);
    let mut layout = ui.layout_text(title, &font);
    if layout.size.x > available {
        let cap = font.size;
        let minimum = Text::TitleSmall.size(false);
        let size = (cap * available / layout.size.x).floor().clamp(minimum, cap);
        layout = ui.layout_text(title, &crate::theme::entity_font(size).clamp_lines(available, 2));
    }
    let place = rect(at.x - 2., at.y - layout.size.y - 2., room, layout.size.y + 4.);
    ui.painter().text(place.min + vec2(2., 2.), &layout, DARK.text);
    place
}

/// The header of an artist that is still being loaded. Most have a wide picture, and only the page knows it.
pub(crate) fn announce(ui: &mut Ui, v: &mut View, title: &str) {
    let width = ui.available_width();
    let area = ui.allocate(vec2(width, ui.ctx.screen.height() * 0.4));
    v.mark(ui, "entity-header", area);
    widgets::backdrop(ui, v, area, DARK.line, None);
    name(ui, foot(area, width), width, title);
}

pub(super) fn popular(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    if a.top_tracks.is_empty() {
        return;
    }
    let side = music::side(ui.available_width());
    let heading = ui.allocate(vec2(ui.available_width(), 45.)).shrink2(vec2(side, 0.));
    let label = v.fit(ui, t("Popular"), Text::TitleSmall, heading.width());
    ui.painter().text(heading.min, &label, DARK.text);
    v.mark(ui, "h2", Rect::from_min_size(heading.min, vec2(heading.width(), label.size.y)));
    let context =
        Uri::from_api(&format!("spotify:list:popular-release-segments-main-roles:artist_{}", a.uri.id())).unwrap();
    songs(ui, v, &context, &a.top_tracks[..a.top_tracks.len().min(10)], 5, true);
}

fn songs(ui: &mut Ui, v: &mut View, context: &Uri, tracks: &[Track], limit: usize, popular: bool) {
    let expanded = v.local.music.expanded;
    let columns: &[Column] = if popular {
        &[Column::Index, Column::Title, Column::Plays, Column::Duration]
    } else {
        &[Column::Index, Column::Title, Column::Album, Column::AddedAt, Column::Duration]
    };
    let list = TrackList {
        context,
        count: if expanded { tracks.len() } else { tracks.len().min(limit) },
        columns,
        covers: true,
        compact: false,
        header: !popular,
        query: None,
        caps: Caps { multiple: true, select_mode: false },
        offer: None,
    };
    widgets::track_list(ui, v, &list, |i| tracks.get(i).map(Song::from));
    if tracks.len() > limit {
        let area = ui.allocate(vec2(ui.available_width(), 52.));
        let at = area.min + vec2(music::side(area.width()) + 16., 10.);
        let label = if expanded { t("Show less") } else { t("See more") };
        let r = widgets::button(ui, v, ("toggle", context), at, label, Fill::Plain, Size::Small);
        v.mark(ui, label, r.rect);
        if r.clicked {
            v.local.music.expanded = !expanded;
            ui.ctx.request_repaint()
        }
    }
}

/// Between the columns and the rows of the page.
const GAP: f32 = 24.;

/// Popular and the blocks about this artist, next to each other where the page has six columns.
fn first_row(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    let width = ui.available_width();
    let pad = music::side(width);
    let room = width - 2. * pad;
    let columns = ((room + GAP) / (180. + GAP)).floor();
    let blocks = side_blocks(v.app, a);
    // What is liked can come after the page. It fades in, and everything else makes room for it.
    let key = Id::new(("side blocks", &a.uri));
    let liked = fade(ui.ctx, key, blocks.iter().any(|b| b.to.is_some()), ARRIVE_MS, Curve::EASE_OUT);
    let beside = fade(ui.ctx, key.with("any"), !blocks.is_empty(), ARRIVE_MS, Curve::EASE_OUT);
    let ms = if liked.fract() > 0. || beside.fract() > 0. { ARRIVE_MS } else { 0. };
    let line = Line { key, liked, ms: if liked == 0. { ARRIVE_MS } else { ms } };
    if beside == 0. && blocks.is_empty() {
        popular(ui, v, a)
    } else if columns >= 6. {
        let column = (room + GAP) / columns;
        let left = (columns - 3.).min(6.) * column - GAP;
        // The list brings its own margins. Solve for the outer width that leaves `left` between them.
        let outer = (left + 32. - 600. * 16. / 424.) / (1. - 16. / 424.);
        let outer = outer.clamp(left + 32., left + 48.);
        let outer = width + (outer - width) * beside;
        let start = ui.next_pos() + vec2(pad, 0.);
        let bounds = Rect::from_min_size(start - vec2(music::side(outer), 0.), vec2(outer, ui.clip.height()));
        let (_, songs) = ui.in_rect_sized("popular", bounds, |ui| {
            ui.spacing = 0.;
            popular(ui, v, a)
        });
        let height = line.draw(ui, v, &blocks, start + vec2(left + GAP, 0.), 3. * column - GAP);
        // The songs stand beside three rows. Two of them are empty, but their gaps count.
        ui.space(songs.y.max(height + 2. * GAP))
    } else {
        popular(ui, v, a);
        if !a.top_tracks.is_empty() {
            ui.space(GAP)
        }
        let start = ui.next_pos() + vec2(pad, 0.);
        let height = line.draw(ui, v, &blocks, start, room);
        ui.space(height)
    }
    ui.space(40.)
}

/// A heading with one entry below it: the coming release, what the listener liked, or the pick of the artist.
struct Block<'a> {
    label: &'static str,
    card: EntityCard,
    /// Where a click leads when not to the entry itself.
    to: Option<Location>,
    note: Option<Note<'a>>,
    backdrop: Option<&'a ImageSet>,
    video: bool,
}

/// How many songs of the artist are saved, and the saved releases.
fn saved_for<'a>(app: &'a gravify_state::App, a: &'a ArtistDetails) -> (usize, &'a [EntityCard]) {
    match app.store.artist_saved.view(&a.uri).ready() {
        Some(saved) => (saved.tracks.len(), &saved.releases),
        None => (a.saved_tracks.len(), &a.saved_releases),
    }
}

fn side_blocks<'a>(app: &gravify_state::App, a: &'a ArtistDetails) -> Vec<Block<'a>> {
    let mut blocks = Vec::new();
    if let Some(release) = &a.upcoming {
        let mut card = discography::card(release);
        card.subtitle = t(release.release_kind.label()).into();
        blocks.push(Block { label: t("Release countdown"), card, to: None, note: None, backdrop: None, video: false })
    }
    let (songs, saved_releases) = saved_for(app, a);
    if songs > 0 || !saved_releases.is_empty() {
        let mut parts = Vec::new();
        if songs > 0 {
            parts.push(count("{0} song", "{0} songs", songs as u64))
        }
        if !saved_releases.is_empty() {
            parts.push(count("{0} release", "{0} releases", saved_releases.len() as u64))
        }
        let card = EntityCard {
            title: parts.join(" • ").into(),
            subtitle: put("By {0}", &a.name).into(),
            images: a.avatar.clone(),
            kind: UriKind::Artist,
            uri: a.uri.clone(),
            round: true,
            ..Default::default()
        };
        let to = Some(location(a, Page::Saved));
        blocks.push(Block { label: t("You Liked"), card, to, note: None, backdrop: None, video: false })
    }
    if let Some(pick) = &a.pick {
        let filled = !a.pick_comment.is_empty();
        let text = if filled { a.pick_comment.to_string() } else { put("Posted By {0}", &a.name) };
        let mut card = pick.clone();
        if card.subtitle.is_empty() {
            card.subtitle = kind_of_pick(a, pick).into()
        }
        blocks.push(Block {
            label: t("Artist pick"),
            card,
            to: None,
            note: Some(Note { portrait: &a.avatar, text, filled }),
            backdrop: Some(&a.pick_backdrop).filter(|b| !b.is_empty()),
            video: a.pick_video,
        })
    }
    blocks
}

fn kind_of_pick(a: &ArtistDetails, pick: &EntityCard) -> &'static str {
    match (pick.kind, a.pick_release) {
        (_, Some((kind, true))) => coming(kind),
        (_, Some((kind, false))) => t(kind.label()),
        (UriKind::Track, _) => t("Song"),
        (UriKind::Album, _) => t("Album"),
        (UriKind::Artist, _) => t("Artist"),
        (UriKind::Playlist, _) => t("Playlist"),
        (UriKind::Episode, _) => t("Episode"),
        _ => "",
    }
}

fn coming(kind: ReleaseKind) -> &'static str {
    match kind {
        ReleaseKind::Album => t("Upcoming Album"),
        ReleaseKind::Single => t("Upcoming Single"),
        ReleaseKind::Ep => t("Upcoming EP"),
        ReleaseKind::Compilation => "",
    }
}

impl Block<'_> {
    /// A pick is as wide as what it says, the others share the line.
    fn width(&self, ui: &mut Ui, v: &mut View, line: f32) -> f32 {
        let Some(note) = &self.note else { return (line - GAP) / 2. };
        if self.backdrop.is_some() {
            return 343.0_f32.min(line);
        }
        let texts = v
            .text(ui, &self.card.title, Text::BodyBold)
            .size
            .x
            .max(v.text(ui, &self.card.subtitle, Text::Small).size.x)
            .max(v.text(ui, &note.text, Text::Small).size.x + note.around());
        let heading = v.text(ui, self.label, Text::TitleSmall).size.x;
        (texts + 104.).max(heading).ceil().min(line)
    }

    fn draw(&self, ui: &mut Ui, v: &mut View, at: Vec2, width: f32) -> f32 {
        let label = v.fit(ui, self.label, Text::TitleSmall, width);
        ui.painter().text(at, &label, DARK.text);
        v.mark(ui, "h2", Rect::from_min_size(at, label.size));
        let height = if self.backdrop.is_some() { 250. } else { 88. };
        let area = Rect::from_min_size(at + vec2(0., 45.), vec2(width, height));
        match (self.backdrop, &self.note) {
            (Some(backdrop), Some(note)) => backdrop_card(ui, v, &self.card, area, backdrop, note, self.video),
            _ => side_card(ui, v, self, area),
        }
        45. + height
    }
}

/// The blocks in a line that wraps.
struct Line {
    key: Id,
    /// How visible the block of liked songs is.
    liked: f32,
    /// How long the others take to make room for it.
    ms: f32,
}

impl Line {
    /// Answers how high they are together.
    fn draw(&self, ui: &mut Ui, v: &mut View, blocks: &[Block], start: Vec2, width: f32) -> f32 {
        let (mut x, mut y, mut height) = (0., 0., 0.0_f32);
        let moved =
            |ui: &mut Ui, what: &str, to: f32| transition(ui.ctx, self.key.with(what), to, self.ms, Curve::EASE_OUT);
        for block in blocks {
            let w = block.width(ui, v, width);
            if x > 0. && x + w > width + 0.5 {
                y += height + GAP;
                (x, height) = (0., 0.);
            }
            let liked = block.to.is_some();
            let old = ui.opacity;
            let at = if liked {
                ui.opacity *= self.liked;
                vec2(x, y)
            } else {
                vec2(moved(ui, &format!("{} x", block.label), x), moved(ui, &format!("{} y", block.label), y))
            };
            height = height.max(block.draw(ui, v, start + at, w));
            ui.opacity = old;
            x += w + GAP;
        }
        moved(ui, "height", y + height)
    }
}

/// The line above a pick: the portrait of the artist and what they wrote.
struct Note<'a> {
    portrait: &'a ImageSet,
    text: String,
    /// On a white pill.
    filled: bool,
}

impl Note<'_> {
    /// What the portrait and the pill add to the width of the text.
    fn around(&self) -> f32 {
        if self.filled {
            42.
        } else {
            32.
        }
    }

    fn draw(&self, ui: &mut Ui, v: &mut View, at: Vec2, width: f32) {
        let edge = if self.filled { 2. } else { 0. };
        let line = v.fit(ui, &self.text, Text::Small, width - self.around());
        let area = Rect::from_min_size(at, vec2(line.size.x + self.around(), 24. + 2. * edge));
        if self.filled {
            ui.painter().fill(area, area.height() / 2., DARK.text);
        }
        let portrait = Rect::from_min_size(at + Vec2::splat(edge), Vec2::splat(24.));
        widgets::picture(ui, v, portrait, self.portrait, UriKind::Artist, Shape::Round);
        let color = if self.filled { crate::theme::LIGHT.text } else { DARK.subdued };
        ui.painter().text(vec2(portrait.max.x + 8., area.center().y - line.size.y / 2.), &line, color);
        v.mark(ui, "artist-pick-note", area);
        let id = ui.make_id("pick note");
        let r = ui.interact(id, area, Sense::Hover);
        widgets::tooltip::offer(ui, &r, &self.text, crate::motion::TOOLTIP_DELAY);
    }
}

/// A pick with a picture of its own behind it.
fn backdrop_card(ui: &mut Ui, v: &mut View, c: &EntityCard, area: Rect, backdrop: &ImageSet, note: &Note, video: bool) {
    let opened = music::entity(ui, v, area, "artist-pick", &c.uri, &c.title, true).clicked;
    widgets::picture(ui, v, area, backdrop, c.kind, Shape::Ground(*radius::PANEL));
    ui.painter().gradient(area, *radius::PANEL, DARK.base.alpha(0.), DARK.base, vec2(0., 1.));
    note.draw(ui, v, area.min + Vec2::splat(15.), area.width() - 30.);
    let cover = rect(area.min.x + 16., area.max.y - 92., 76., 76.);
    widgets::picture(ui, v, cover, &c.images, c.kind, Shape::Square(*radius::BASE));
    let at = vec2(cover.max.x + 20., cover.min.y + 17.);
    title_and_kind(ui, v, c, at, area.max.x - at.x - 16., 22.);
    if opened {
        open_pick(v, c, video)
    }
}

/// A music video plays on the spot and shows in the Now Playing view. Anything else has a page.
fn open_pick(v: &mut View, c: &EntityCard, video: bool) {
    if !video {
        return v.act(Action::Open(c.uri.clone()));
    }
    if v.app.panels.right_panel.open() != Some(RightPanel::NowPlaying) {
        v.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true })
    }
    let current = v.app.player.playing.as_ref().is_some_and(|p| *p.item.uri() == c.uri);
    v.act(if current {
        Action::TogglePlay
    } else {
        Action::Player(Command::PlayItems { context: None, items: [c.uri.clone()].into(), start: 0, shuffle: None })
    })
}

fn title_and_kind(ui: &mut Ui, v: &mut View, c: &EntityCard, at: Vec2, width: f32, apart: f32) {
    for (text, style, color, y) in
        [(&c.title, Text::BodyBold, DARK.text, 0.), (&c.subtitle, Text::Small, DARK.subdued, apart)]
    {
        let line = v.fit(ui, text, style, width);
        ui.painter().text(at + vec2(0., y), &line, color);
    }
}

fn side_card(ui: &mut Ui, v: &mut View, block: &Block, row: Rect) {
    let c = &block.card;
    let cover = Rect::from_min_size(row.min, Vec2::splat(88.));
    widgets::picture(
        ui,
        v,
        cover,
        &c.images,
        c.kind,
        if c.round { Shape::Round } else { Shape::Square(*radius::BASE) },
    );
    if block.to.is_some() {
        v.mark(ui, "saved-tracks-avatar", cover);
        let badge = cover.max - Vec2::splat(12.);
        ui.painter().fill(Rect::from_center_size(badge, Vec2::splat(24.)), 12., DARK.base);
        ui.painter().icon(badge, 16., Icon::HeartFilled, *crate::theme::GREEN)
    }
    let mut at = row.min + vec2(104., 21.);
    if let Some(note) = &block.note {
        note.draw(ui, v, vec2(at.x, row.min.y), row.width() - 104.);
        at.y = row.min.y + if note.filled { 36. } else { 32. };
    }
    title_and_kind(ui, v, c, at, row.width() - 104., 26.);
    let id = match (&block.to, &block.note) {
        (Some(_), _) => "saved-tracks-link",
        (None, Some(_)) => "artist-pick",
        (None, None) => "upcoming-release",
    };
    if music::entity(ui, v, row, id, &c.uri, &c.title, true).clicked {
        match &block.to {
            Some(to) => v.act(Action::Go(to.clone())),
            None => open_pick(v, c, block.video),
        }
    }
}

fn title(a: &ArtistDetails, page: Page) -> String {
    match page {
        Page::Related => t("Fans also like").into(),
        Page::Featuring => put("Featuring {0}", &a.name),
        Page::AppearsOn => t("Appears on").into(),
        Page::DiscoveredOn => t("Discovered on").into(),
        Page::Playlists => t("Artist Playlists").into(),
        Page::RelatedVideos => t("Music Videos").into(),
        Page::RelatedOtherVideos => put("Watch more from {0}", &a.name),
        Page::Saved => put("Liked Songs by {0}", &a.name),
        Page::SavedReleases => put("Liked releases by {0}", &a.name),
        Page::Concerts => put("{0} Tour Dates", &a.name),
        _ => a.name.to_string(),
    }
}
fn shelf(ui: &mut Ui, v: &mut View, a: &ArtistDetails, page: Page, items: &[EntityCard]) {
    let title = title(a, page);
    widgets::shelf(ui, v, page, &Shelf { title: &title, all: Some(location(a, page)), ..Default::default() }, items)
}

fn collection(ui: &mut Ui, v: &mut View, a: &ArtistDetails, page: Page) {
    let name = title(a, page);
    let draw = |ui: &mut Ui, v: &mut View, items: &[EntityCard]| {
        let bar = TopBar { title: &name, from: 80., ..Default::default() };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            ui.space(64.);
            music::heading(ui, v, &name);
            discography::grid(ui, v, items.len(), |i| items[i].clone());
        });
    };
    let (kind, first) = match page {
        Page::Featuring => (ArtistShelfKind::Featuring, &a.featuring),
        Page::Related => (ArtistShelfKind::Related, &a.related_artists),
        Page::AppearsOn => (ArtistShelfKind::AppearsOn, &a.appears_on),
        Page::DiscoveredOn => return draw(ui, v, &a.discovered),
        Page::Playlists => return draw(ui, v, &a.playlists),
        Page::RelatedVideos => return draw(ui, v, &a.videos),
        Page::RelatedOtherVideos => return draw(ui, v, &a.other_videos),
        _ => return,
    };
    let (query, stored) = (Query::Shelf(a.uri.clone(), kind), v.app.store.shelves.view(&(a.uri.clone(), kind)));
    if matches!(stored, gravify_state::View::Waiting) && !first.is_empty() {
        // The page of the artist brought the first of them.
        v.act(Action::Want(query));
        return draw(ui, v, first);
    }
    widgets::view(ui, v, query, stored, |ui, v, items| draw(ui, v, items));
}

fn saved(ui: &mut Ui, v: &mut View, a: &ArtistDetails, page: Page) {
    let app = v.app;
    let (count, saved_releases) = saved_for(app, a);
    let show = page == Page::Saved && count > 0;
    let title = title(a, if show { page } else { Page::SavedReleases });
    let context = Uri::from_api(&format!("spotify:list:liked-songs-artist:{}", a.uri.id())).unwrap();
    let play = music::play(v, &context);
    let bar = TopBar { title: &title, play: show.then_some(play.clone()), from: 100., ..Default::default() };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        ui.space(64.);
        music::heading(ui, v, &title);
        if show {
            let place = ui.allocate(vec2(ui.available_width(), 64.));
            if widgets::play_button(
                ui,
                v,
                "saved play",
                place.min + vec2(music::side(place.width()) + 24., 24.),
                48.,
                play.0,
            )
            .clicked
            {
                v.act(play.1)
            }
            let limit = if saved_releases.is_empty() { usize::MAX } else { 10 };
            match app.store.artist_saved.view(&a.uri).ready() {
                None => songs(ui, v, &context, &a.saved_tracks, limit, false),
                Some(saved) => {
                    let query = Query::ArtistSavedSongs(a.uri.clone(), saved.tracks.clone());
                    let stored = app.store.artist_saved_songs.view(&a.uri);
                    if matches!(stored, gravify_state::View::Ready(_)) {
                        widgets::view(ui, v, query, stored, |ui, v, all| songs(ui, v, &context, all, limit, false))
                    } else {
                        // The rows keep the room they will need.
                        let room = vec2(ui.available_width(), count.min(limit) as f32 * crate::theme::row(56.) + 36.);
                        let area = ui.allocate(room);
                        ui.in_rect("waits", area, |ui| widgets::view(ui, v, query, stored, |_, _, _| {}))
                    }
                }
            }
        }
        if show && !saved_releases.is_empty() {
            let area = music::heading(ui, v, t("Liked releases"));
            music::more_link(ui, v, area, t("See all"), location(a, Page::SavedReleases))
        }
        let n = if page == Page::Saved { saved_releases.len().min(10) } else { saved_releases.len() };
        discography::grid(ui, v, n, |i| saved_releases[i].clone());
    })
}
