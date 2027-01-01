//! The songs on this PC, in the table of the library with its keyboard controls.
use super::{music, playlist};
use crate::{
    theme::{self, radius, Text, DARK},
    widgets::{self, Header, TopBar},
    words::{count, t},
    Icon, View,
};
use gravify_model::{ImageSet, Uri, UriKind};
use gravify_state::{feeds::Collection, Action, Query, Route};
use rust_glass::prelude::*;

pub fn draw(ui: &mut Ui, v: &mut View) {
    let title = t("Local Files");
    let uri = Uri::parse(gravify_model::uri::LOCAL_FILES_URI).expect("the address of a collection");
    let query = Query::Collection(Collection::Local, 0);
    let data = v.app.store.collections.view(&Collection::Local);
    v.mark(ui, "local-files-page", ui.available());
    widgets::view(ui, v, query.clone(), data, |ui, v, list| {
        let play = music::play(v, &uri);
        let color = Some(theme::COLLECTION);
        let bar = TopBar {
            title,
            color,
            shades: None,
            play: (!list.rows.is_empty()).then_some(play.clone()),
            from: super::people_header::height(ui),
            about: None,
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let head = Header {
                title,
                color,
                shades: None,
                over: t("Playlist"),
                kind: UriKind::Collection,
                images: &ImageSet::default(),
                description: None,
            };
            let cover = widgets::header(ui, v, &head, |ui, v, at, _| {
                let label = count("{0} song", "{0} songs", list.rows.len() as u64);
                v.write(ui, at, &label, Text::Small, DARK.text);
            });
            let mark = ui.ctx.paint_mark();
            ui.painter().fill(cover, *radius::BASE, theme::LOCAL_FILES);
            ui.painter().icon(cover.center(), cover.width() * 0.42, Icon::Folder, theme::OVER_MEDIA.text);
            v.local.flight.head(ui, cover, &mark);
            if list.rows.is_empty() {
                let words = [t("Listen to local files"), t("Add a source or turn off local files in Settings.")];
                let settings = Some(t("Go to Settings"));
                if widgets::nothing_yet(ui, v, true, Some(widgets::Mood::Asleep), words, settings) {
                    v.act(Action::Go(Route::Settings.into()));
                }
            } else {
                music::Bar::new(ui, v).strip(ui, v, |bar, ui, v| {
                    bar.primary(ui, v, play, true);
                    bar.shuffle(ui, v, &uri, title);
                    bar.x = playlist::controls(ui, v, bar, true);
                });
                playlist::table(ui, v, &uri, &list.rows, query, None);
            }
        });
    });
}
