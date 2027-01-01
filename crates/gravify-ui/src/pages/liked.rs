//! docs/spec/liked.md
use super::{
    music::{self, Bar, Facts},
    playlist,
};
use crate::theme::{Text, DARK, LIKED};
use crate::view::View;
use crate::widgets::{self, Header, TopBar};
use crate::words::t;
use crate::Icon;
use gravify_model::{ImageSet, Uri, UriKind};
use gravify_state::builtin::BuiltIn;
use gravify_state::music::Tag;
use gravify_state::{Action, Query, Route};
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{glide, glide_to};
use std::sync::Arc;

pub fn draw(ui: &mut Ui, v: &mut View) {
    let uri = Uri::liked_songs();
    let query = Query::LikedSongs(0);
    v.mark(ui, "playlist-page", ui.available());
    v.act(Action::Want(Query::Account));
    v.act(Action::Want(Query::LikedGenres));
    v.act(Action::Want(Query::LikedLength));
    widgets::view(ui, v, query.clone(), v.app.store.liked.view(&()), |ui, v, list| {
        let title = t("Liked Songs");
        let play = playlist::ordered_play(v, &uri, music::play(v, &uri));
        let bar = TopBar {
            title,
            play: (!list.rows.is_empty()).then_some(play.clone()),
            color: Some(LIKED),
            shades: None,
            from: music::top(ui),
            about: None,
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let head = Header {
                images: &ImageSet::default(),
                kind: UriKind::Collection,
                color: Some(LIKED),
                shades: None,
                over: t("Playlist"),
                title,
                description: None,
            };
            let mut facts = Facts { list: Vec::new(), color: crate::theme::HAIR.alpha(0.7), keep_dot: false };
            let added_up =
                || list.rows.whole().map(|rows| rows.loaded().map(|(_, t)| t.duration_ms).fold(0, u64::saturating_add));
            let length = v.app.store.liked_length.view(&()).ready().copied().or_else(added_up);
            music::songs(&mut facts.list, list.rows.len() as u64, length.unwrap_or(0));
            let name = v.app.store.account.view(&()).ready().map_or("", |a| &a.display_name);
            let names = widgets::metadata_size(ui.available_width()) + 4. + v.text(ui, name, Text::SmallBold).size.x;
            let room = music::beside_cover(ui);
            let wrap = facts.wrap(ui, v, names, room);
            let cover = widgets::header_rows(ui, v, &head, wrap, false, |ui, v, mut at, width| {
                let start = at;
                if let Some(user) = v.app.store.account.view(&()).ready() {
                    at = music::creator(ui, v, at, &user.images, UriKind::User);
                    let size = widgets::link(
                        ui,
                        v,
                        "creator-link",
                        at,
                        &user.display_name,
                        Text::SmallBold,
                        DARK.text,
                        width,
                        &user.uri,
                    );
                    v.mark(ui, "creator-link", Rect::from_min_size(at, size));
                    at.x += size.x;
                }
                facts.draw(ui, v, vec2(start.x, at.y), at.x - start.x, width);
            });
            v.mark(ui, "playlist-image", cover);
            if list.rows.is_empty() {
                let words = [t("Songs you like will appear here"), t("Save songs by tapping the heart icon.")];
                if widgets::nothing_yet(ui, v, false, Some(widgets::Mood::Asleep), words, Some(t("Find songs"))) {
                    v.act(Action::Go(Route::Browse.into()))
                }
            } else {
                Bar::new(ui, v).strip(ui, v, |actions, ui, v| {
                    actions.primary(ui, v, play, true);
                    actions.shuffle(ui, v, &uri, title);
                    // The official client has no menu here.
                    if !crate::theme::is_original() || v.app.has(BuiltIn::Duplicates) {
                        actions.more(ui, v, &uri, title);
                    }
                    actions.x = playlist::controls(ui, v, actions, true);
                });
                if !list.info.is_empty() {
                    let side = music::side(ui.available_width());
                    let place = ui.allocate(vec2(ui.available_width(), 48.)).shrink2(vec2(side - 8., 0.));
                    v.mark(ui, "carousel-scroller", place);
                    tags(ui, v, place, &list.info);
                }
                playlist::table(ui, v, &uri, &list.rows, query, None);
            }
        });
    });
}

/// Width of the fade where more tags follow.
const FADE: f32 = 112.;

fn tags(ui: &mut Ui, v: &mut View, area: Rect, list: &[Arc<Tag>]) {
    let key = ui.make_id("liked tags");
    let offset = ui.ctx.try_get::<f32>(key).unwrap_or(0.);
    let widths: Vec<_> = list.iter().map(|tag| v.text(ui, &tag.name, Text::Small).size.x + 24.).collect();
    let content = widths.iter().map(|w| w + 8.).sum::<f32>() + 8.;
    // glide rounds its offset to a physical pixel. Compare the arrows against the same endpoint.
    let ppp = ui.ctx.pixels_per_point;
    let max = ((content - area.width()).max(0.) * ppp).round() / ppp;
    let mut offset = offset.min(max);
    glide(ui, key, area, [true, false], &mut offset, max);
    let mut delta = 0.;
    let (clip, mask) = (ui.clip, ui.mask);
    ui.clip = clip.intersect(area);
    let feather = Feather {
        left: if offset > 0. { FADE } else { 0. },
        right: if offset < max { FADE } else { 0. },
        ..Default::default()
    };
    ui.mask = ui.painter().add_mask(area, 0., false, feather);
    let mut x = area.min.x + 8. - offset;
    for (i, (tag, width)) in list.iter().zip(&widths).enumerate() {
        let selected = v.local.music.tag.as_ref().is_some_and(|t| t.name == tag.name);
        let r = widgets::chip(ui, v, ("tag", i), vec2(x, area.min.y + 8.), &tag.name, selected);
        v.mark(ui, "option", r.rect);
        if ui.ctx.shows_focus(r.id) {
            delta += (r.rect.min.x - area.min.x - 40.).min(0.) + (r.rect.max.x - area.max.x + 40.).max(0.);
        }
        if r.clicked {
            v.local.music.tag = (!selected).then(|| tag.clone());
            v.local.selection = None;
            v.local.music.all = false;
            ui.ctx.request_repaint();
        }
        x += width + 8.;
    }
    ui.mask = mask;
    for (show, x, by, icon, name, tip) in [
        (offset > 0., area.min.x, -1., Icon::ChevronLeft, "carousel-prev-button", t("Previous")),
        (offset < max, area.max.x - 32., 1., Icon::ChevronRight, "carousel-next-button", t("Next")),
    ] {
        if !show {
            continue;
        }
        let place = rect(x, area.min.y + 8., 32., 32.);
        let id = ui.make_id(name);
        ui.focusable(id);
        let r = ui.interact(id, place, Sense::Click);
        let c = *crate::theme::LIGHT;
        ui.painter().fill(place, 16., if r.held { c.press } else { c.base });
        ui.painter().icon(place.center(), 16., icon, c.text);
        v.tip(ui, &r, tip);
        v.mark(ui, name, place);
        if r.clicked {
            delta += (area.width() - 2. * FADE).max(64.) * by;
        }
    }
    ui.clip = clip;
    if delta != 0. {
        glide_to(ui.ctx, key, offset + delta);
    }
    ui.ctx.set(key, offset);
}
