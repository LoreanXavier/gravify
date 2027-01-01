//! docs/spec/album.md
use super::music::{self, Bar, Facts, Lead};
use crate::dialogs;
use crate::job::{Job, Progress};
use crate::selection::Caps;
use crate::theme::{radius, Text, DARK};
use crate::view::View;
use crate::widgets::{self, Column, Entry, Fill, Header, Size, Song, TopBar, TrackList};
use crate::words::{count, put, t};
use crate::Icon;
use gravify_model::{Album, ReleaseDate, Track, Uri, UriKind};
use gravify_state::music::{AlbumPage, Setting};
use gravify_state::{Action, ArtistPage, DiscographyFilter, Listing, Query, Route};
use rust_glass::prelude::*;

pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri, dedicated: bool) {
    v.mark(ui, "album-page", ui.available());
    let query = Query::Album(uri.clone(), 0);
    widgets::view(ui, v, query.clone(), v.app.store.albums.view(uri), |ui, v, it| {
        let a = &it.info;
        let remaining = a.release.map(|at| at - ui.ctx.time);
        if dedicated && remaining.is_some_and(|r| r <= -172800.) {
            if let Some(target) = a.released_album.as_ref().and_then(Route::of) {
                v.act(Action::Replace(target.into()));
                return;
            }
        }
        let preview = dedicated || remaining.is_some_and(|r| r > 0.);
        if dedicated {
            preview_queue(ui, v, it, &query)
        }
        let play = music::play(v, uri);
        let bar = TopBar {
            title: &a.name,
            play: (!dedicated && !it.rows.is_empty()).then_some(play.clone()),
            color: a.color,
            shades: a.shades,
            from: music::top(ui),
            about: (!dedicated).then_some(uri),
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let cover = album_header(ui, v, a, dedicated);
            let r = music::entity(ui, v, cover, "cover-art-image", uri, &a.name, !dedicated);
            if !dedicated {
                dialogs::cover::source(ui, v, &r, &a.images, UriKind::Album, *radius::BASE, uri, &a.name);
            } else {
                ui.arrow(&r);
            }
            if let Some(seconds) = remaining.filter(|r| *r > 0.) {
                music::countdown(ui, v, seconds.ceil() as u64);
            }
            let mut actions = Bar::new(ui, v);
            let on = music::saved(v, uri, a.saved);
            if preview {
                let listen = remaining.is_some_and(|r| r <= 0.) && a.released_album.is_some();
                let label = if listen {
                    t("Listen now")
                } else if on {
                    t("Pre-saved")
                } else {
                    t("Pre-save")
                };
                let place = actions.take(v.text(ui, label, Text::BodyBold).size.x + 64.);
                let r = widgets::button(
                    ui,
                    v,
                    "pre-save",
                    vec2(place.min.x, place.center().y - 24.),
                    label,
                    if on { Fill::Outline } else { Fill::Green },
                    Size::Medium,
                );
                v.mark(ui, "pre-save-button", r.rect);
                if r.clicked {
                    if let Some(target) = a.released_album.as_ref().filter(|_| listen) {
                        v.act(Action::Open(target.clone()))
                    } else {
                        v.act(music::save(uri, !on))
                    }
                }
            } else {
                actions.primary(ui, v, play, !it.rows.is_empty());
                actions.feed(ui, v, &a.feed, a.feed_uri.as_ref(), &a.name);
                actions.shuffle(ui, v, uri, &a.name);
                actions.add(ui, v, uri, on);
            }
            actions.more(ui, v, uri, &a.name);
            let compact = v.app.music.compact_album && !dedicated;
            if preview {
                music::heading(ui, v, t("Tracklist preview"));
            } else {
                let (label, icon) = if compact { (t("Compact"), Icon::Compact) } else { (t("List"), Icon::List) };
                let r = music::picker(ui, v, actions.remaining(), label, icon);
                if r.clicked {
                    music::menu_at_end(ui, v, r.rect, music::views(Setting::CompactAlbum));
                }
            }
            if v.local.music.discs.update(&it.rows) {
                ui.ctx.request_repaint()
            }
            let discs = v.local.music.discs.starts().to_vec();
            music::locate(ui, v, &it.rows, &query, |t| &t.uri, (compact, 0.), &discs);
            tracks(ui, v, it, compact, dedicated, &discs);
            footer(ui, v, a, dedicated);
        });
    });
}

fn album_header(ui: &mut Ui, v: &mut View, a: &AlbumPage, dedicated: bool) -> Rect {
    let h = Header {
        images: &a.images,
        kind: UriKind::Album,
        color: a.color,
        shades: a.shades,
        over: t(a.release_kind.label()),
        title: &a.name,
        description: None,
    };
    let avatar = widgets::metadata_size(ui.available_width());
    let mut list = Vec::new();
    if let Some(year) = a.release_date.year {
        let full = v.app.has(gravify_state::BuiltIn::FullDate);
        list.push((Lead::Dot, if full { date(&a.release_date) } else { year.to_string() }));
    }
    music::songs(&mut list, a.total_tracks, a.total_duration_ms);
    let facts = Facts { list, color: crate::theme::HAIR.alpha(0.7), keep_dot: true };
    // The title moves up for a second line, so the names are measured before anything is painted.
    let room = music::beside_cover(ui);
    let mut names = avatar + 4.;
    for (i, artist) in a.artists.iter().enumerate() {
        if i > 0 {
            names += v.text(ui, ", ", Text::SmallBold).size.x;
        }
        names += v.text(ui, &artist.name, Text::SmallBold).size.x;
        if names > room {
            break;
        }
    }
    let wrap = facts.wrap(ui, v, names.min(room), room);
    let line_height = Text::Small.style(v.narrow).line_height.unwrap();
    let meta = avatar + if wrap { line_height } else { 0. };
    let (cover, title, by) = widgets::header_parts(ui, v, &h, meta, false, None);
    music::byline(ui, v, by.min, by.width(), &a.artists, &a.artist_image, &facts);
    music::label(ui, v, title, "album-title", &a.uri, &a.name, !dedicated);
    cover
}

fn preview_queue(ui: &mut Ui, v: &mut View, it: &Listing<AlbumPage, Track>, query: &Query) {
    if !it.rows.is_complete() {
        v.act(Action::WantRows(query.clone(), it.rows.missing()));
        return;
    }
    let local = &mut v.local.music;
    if local.order.as_ref().is_some_and(|o| o.revision == it.rows.revision()) {
        return;
    }
    local.order = None;
    if let Some(job) = &mut local.sorting {
        match job.poll() {
            Progress::Done((order, _)) if order.revision == it.rows.revision() => {
                local.order = Some(std::sync::Arc::new(order));
                local.sorting = None;
                return;
            }
            Progress::Busy => {
                ui.ctx.request_repaint();
                return;
            }
            _ => local.sorting = None,
        }
    }
    let rows = it.rows.clone();
    local.sorting = Some(Job::start(move || Some((gravify_state::music::Order::preview(&rows), None))));
    ui.ctx.request_repaint();
}

pub(super) fn tracks(
    ui: &mut Ui,
    v: &mut View,
    it: &Listing<AlbumPage, Track>,
    compact: bool,
    preview: bool,
    discs: &[usize],
) {
    use Column::*;
    let columns: &[Column] = if preview {
        &[Index, Title, Duration]
    } else if compact {
        &[Index, Title, Artist, Plays, Duration]
    } else {
        &[Index, Title, Plays, Duration]
    };
    let uri = &it.info.uri;
    let list = TrackList {
        context: uri,
        count: it.rows.len(),
        columns,
        covers: false,
        compact,
        header: true,
        query: Some(Query::Album(uri.clone(), 0)),
        caps: Caps { multiple: true, select_mode: false },
        offer: None,
    };
    widgets::track_list_with_discs(ui, v, &list, discs, |i| it.rows.get(i).map(Song::from))
}

pub(super) fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{} {}", count("{0} hr", "{0} hr", seconds / 3600), count("{0} min", "{0} min", seconds / 60 % 60))
    } else {
        format!("{} {}", count("{0} min", "{0} min", seconds / 60), count("{0} sec", "{0} sec", seconds % 60))
    }
}

pub(crate) fn date(d: &ReleaseDate) -> String {
    let Some(year) = d.year else { return String::new() };
    let Some(month) = d.month.and_then(|m| usize::from(m).checked_sub(1)).filter(|m| *m < 12) else {
        return year.to_string();
    };
    crate::words::calendar_long(month, d.day.map(|day| day.to_string()).as_deref(), &year.to_string())
}

fn footer(ui: &mut Ui, v: &mut View, a: &AlbumPage, dedicated: bool) {
    ui.space(32.);
    let pad = music::side(ui.available_width());
    let top = ui.next_pos();
    let mut width = ui.available_width() - 2. * pad;
    if !dedicated && !a.versions.is_empty() {
        let label = count("{0} more release", "{0} more releases", a.versions.len() as u64);
        let w = v.text(ui, &label, Text::SmallBold).size.x + 56.;
        let area = rect(top.x + pad + width - w, top.y, w, 40.);
        let id = ui.make_id("versions");
        ui.focusable(id);
        let r = ui.interact(id, area, Sense::Click);
        ui.painter().fill(
            area,
            *crate::theme::radius::BASE,
            if r.hovered { crate::theme::TINTED.base } else { crate::theme::RAISED.highlight },
        );
        v.write(ui, area.min + vec2(16., 10.), &label, Text::SmallBold, DARK.text);
        ui.painter().icon(
            vec2(area.max.x - 24., area.center().y),
            16.,
            if v.local.menu.is_some() { Icon::ChevronUp } else { Icon::ChevronDown },
            DARK.text,
        );
        if ui.ctx.shows_focus(id) {
            ui.painter().stroke(area.expand(3.), *crate::theme::radius::BASE + 3., 2., DARK.text);
            v.mark(ui, "focused-more-releases", area);
        }
        v.mark(ui, "more-releases", area);
        if r.clicked {
            music::menu(
                ui,
                v,
                area,
                a.versions
                    .iter()
                    .map(|a| Entry::Item {
                        label: a.name.to_string(),
                        icon: None,
                        enabled: true,
                        action: Action::Open(a.uri.clone()),
                    })
                    .collect(),
            )
        }
        width -= w + 16.;
    }
    rights(ui, v, a, width, dedicated);
    if !dedicated {
        more(ui, v, a)
    }
    ui.space(48.);
}

/// The day of the release and who holds the rights.
pub(super) fn rights(ui: &mut Ui, v: &mut View, a: &AlbumPage, width: f32, dedicated: bool) {
    let pad = music::side(ui.available_width());
    if !dedicated {
        let place = ui.allocate(vec2(ui.available_width(), 22.));
        v.write(ui, place.min + vec2(pad, 0.), &date(&a.release_date), Text::Small, DARK.subdued);
        v.mark(ui, "release-date", place)
    }
    for line in a.courtesy.iter().chain(a.copyrights.iter()) {
        let text = v.wrapped(ui, &copyright(line), Text::Marginal, width.max(1.), 3);
        let area = ui.allocate(vec2(ui.available_width(), text.size.y));
        ui.painter().text(area.min + vec2(pad, 0.), &text, DARK.subdued);
    }
}

fn copyright(line: &str) -> String {
    let mut rest = line.trim();
    for (prefix, symbol) in [("(C)", "©"), ("(P)", "℗"), ("©", "©"), ("℗", "℗")] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after.trim_start();
            while let Some(after) = ["(C)", "(P)", "©", "℗"].iter().find_map(|s| rest.strip_prefix(s)) {
                rest = after.trim_start()
            }
            return format!("{symbol} {rest}");
        }
    }
    rest.into()
}

fn more(ui: &mut Ui, v: &mut View, a: &AlbumPage) {
    let Album { artists, uri, .. } = &a.album;
    let Some(artist) = artists.first() else { return };
    let n = widgets::columns(ui.available_width());
    let cards: Vec<_> = a.more.iter().take(n + 1).filter(|item| item.uri != *uri).take(n).cloned().collect();
    if cards.is_empty() {
        return;
    }
    ui.space(48.);
    let area = music::heading(ui, v, &put("More by {0}", &artist.name));
    let target = Route::Artist(artist.uri.id().into(), ArtistPage::Discography(DiscographyFilter::All));
    music::more_link(ui, v, area, t("See discography"), target.into());
    widgets::grid(ui, v, cards.len(), |i| cards.get(i));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clean_prefixes_and_respect_release_precision() {
        assert_eq!(copyright("(P) ℗ 2020 Label"), "℗ 2020 Label");
        assert_eq!(copyright("℗ (P) 2024 broke"), "℗ 2024 broke");
        assert_eq!(copyright("© 2024 broke"), "© 2024 broke");
        assert_eq!(copyright("Courtesy"), "Courtesy");
        assert_eq!(date(&ReleaseDate { year: Some(2004), month: Some(6), ..Default::default() }), "June 2004");
    }
}
