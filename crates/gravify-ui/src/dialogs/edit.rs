use super::*;
use gravify_model::{ImageSet, PlaylistMetadataUpdate};
use gravify_state::{dialogs::CoverError, Change};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Editor {
    original: Option<(String, String)>,
    name: String,
    description: String,
    public: Option<bool>,
    initial_public: Option<bool>,
    field: Option<Id>,
    warned: bool,
    breaks: bool,
    name_cut: bool,
    description_cut: bool,
    folder: bool,
    remove: bool,
    menu: bool,
    confirm: bool,
    previous: Option<u64>,
}

fn limit(text: &mut String, max: usize) -> (usize, bool) {
    let mut cut = false;
    if let Some((at, _)) = text.grapheme_indices(true).nth(max) {
        text.truncate(at);
        cut = true;
    }
    (text.graphemes(true).count(), cut)
}

fn sanitize(text: &mut String) -> bool {
    let before = text.len();
    text.retain(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'));
    text.len() != before
}

impl Editor {
    fn error(&self, v: &View) -> Option<&'static str> {
        if self.folder {
            return self.name.trim().is_empty().then_some("Folder name is required");
        }
        if self.name.is_empty() {
            return Some("Playlist name is required.");
        }
        let lower = self.description.to_lowercase();
        if lower.contains("<b") || lower.contains("<i") {
            return Some("HTML isn't supported in playlist description.");
        }
        if let Some(Err(error)) = v.app.cover.as_ref().filter(|_| !self.remove) {
            return Some(match error {
                CoverError::FileSize => "Image too large. Please select an image below 10MB.",
                CoverError::Small => "Image too small. Images must be at least 300x300.",
                CoverError::Big => "Image too big. Size must be less than 10000 by 10000 pixels.",
                CoverError::Format => "The file you selected isn't supported. Please choose a JPG or PNG file instead.",
                CoverError::Upload => "Failed to upload image. Please try again.",
            });
        }
        None
    }

    pub fn banner(&self, v: &View) -> Option<&'static str> {
        self.original.as_ref()?;
        if self.warned {
            Some("Press save to keep changes you've made.")
        } else if self.breaks {
            Some("Line breaks aren't supported in the description.")
        } else if let Some(error) = self.error(v) {
            Some(error)
        } else if !self.folder && !v.app.online {
            Some("No internet connection found. Changes to description and image will not be saved.")
        } else if self.name_cut {
            Some(if self.folder {
                "Folder name can't be longer than 100 characters."
            } else {
                "Playlist name can't be longer than 100 characters."
            })
        } else if !self.folder && self.description_cut {
            Some("Description can't be longer than 300 characters.")
        } else {
            None
        }
    }

    fn save(&self, v: &mut View, u: &Uri) {
        if self.folder {
            v.act(Action::Do(Change::RenameFolder { folder: u.clone(), name: self.name.trim().into() }));
            return;
        }
        let Some((name, description)) = &self.original else { return };
        let clear_description = v.app.online && self.description.is_empty() && !description.is_empty();
        let update = PlaylistMetadataUpdate {
            name: (name != &self.name).then(|| self.name.clone()),
            description: (v.app.online && !clear_description && description != &self.description)
                .then(|| self.description.clone()),
            clear_description,
        };
        if update != PlaylistMetadataUpdate::default() {
            v.act(Action::Do(Change::EditPlaylist { playlist: u.clone(), update }));
        }
        if let Some(public) = self.public.filter(|p| Some(*p) != self.initial_public) {
            v.act(Action::Do(Change::PublishPlaylist { playlist: u.clone(), public }));
        }
        if v.app.online && (self.remove || self.previous.is_some()) {
            v.act(Action::Do(Change::Cover {
                playlist: u.clone(),
                handle: if self.remove { None } else { self.previous },
            }));
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, area: Rect, d: &Dialog, close: bool, by_title: bool) -> bool {
        let (u, folder_name) = match d {
            Dialog::Rename { folder, name } => (folder, Some(name.to_string())),
            Dialog::RenameFolder(folder) if self.original.is_some() => (folder, Some(String::new())),
            Dialog::RenameFolder(folder) => {
                let name = v
                    .app
                    .store
                    .library
                    .view(&Default::default())
                    .ready()
                    .and_then(|l| l.rows.loaded().find(|(_, item)| item.uri == *folder))
                    .map(|(_, item)| item.name.to_string());
                (folder, Some(name.unwrap_or_default()))
            }
            Dialog::EditPlaylist(u) => (u, None),
            _ => return close,
        };
        self.folder = folder_name.is_some();
        v.mark(ui, "playlist-edit-details-modal", area);
        let heading = if self.folder { "Rename" } else { "Edit details" };
        let mut images = ImageSet::default();
        if let Some(name) = folder_name {
            if self.original.is_none() {
                self.name = name;
            }
        } else {
            v.act(Action::Want(Query::Playlist(u.clone(), 0)));
            match v.app.store.playlists.view(u) {
                gravify_state::View::Ready(list) => {
                    images = list.info.images.clone();
                    if self.original.is_none() {
                        self.name = list.info.name.to_string();
                        self.description = list.info.description.to_string();
                        self.public = list.info.public;
                        self.initial_public = self.public;
                    }
                }
                gravify_state::View::Waiting => {
                    title(ui, v, area, heading);
                    return close;
                }
                gravify_state::View::Failed(_) => {
                    title(ui, v, area, heading);
                    if button(ui, v, area.min + vec2(24.0, 80.0), "Try again", widgets::Fill::White) {
                        v.act(Action::TryAgain);
                    }
                    return close;
                }
            }
        }
        if self.original.is_none() {
            self.original = Some((self.name.clone(), self.description.clone()));
        }
        if let Some(Ok(cover)) = &v.app.cover {
            if self.previous != Some(cover.handle) {
                self.remove = false;
                self.previous = Some(cover.handle);
            }
            images = cover.preview.clone();
        }
        if self.remove {
            images = ImageSet::default();
        }
        if self.confirm {
            title(ui, v, area, heading);
            let content = confirm::private(&self.name);
            let box_area = Rect::from_center_size(area.center(), vec2(420.0, content.height(ui, v)));
            let screen = ui.ctx.screen;
            ui.painter().fill(screen, 0.0, CONFIRM_BACKDROP);
            ui.painter().fill(box_area, *radius::PANEL, LIGHT.base);
            ui.ctx.clear_focus_list();
            let confirm_id = ui.make_id(("confirm", true));
            let cancel_id = ui.make_id(("confirm", false));
            let first = !ui.ctx.has_focus(confirm_id) && !ui.ctx.has_focus(cancel_id);
            if close || (ui.ctx.input.pressed && !ui.pointer_in(box_area)) {
                self.confirm = false;
            } else if let Some(answer) = content.answer(ui, v, box_area, first) {
                self.confirm = false;
                if matches!(answer, confirm::Answer::Yes) {
                    self.save(v, u);
                    return true;
                }
            }
            return false;
        }
        let mut y = area.min.y + 77.0;
        if let Some(banner) = self.banner(v) {
            let r = rect(area.min.x + 24.0, y, area.width() - 48.0, 32.0);
            let info = self.warned || self.breaks || banner.starts_with("HTML") || self.error(v).is_none();
            widgets::form_notice(ui, v, r, banner, !info);
            y += 48.0;
        }
        let cover = rect(area.min.x + 24.0, y, 180.0, 180.0);
        // The shadow lies below everything. The fields let it through, the texts keep their color.
        if !self.folder && !images.is_empty() {
            ui.painter().shadow(cover.translate(vec2(0., 4.)), *radius::BASE, 60., *HERO_SHADOW);
        }
        title(ui, v, area, heading);
        let x = area.min.x + if self.folder { 24.0 } else { 220.0 };
        let width = area.max.x - x - 24.0;
        let enter = self.field.is_some_and(|id| ui.ctx.has_focus(id)) && ui.ctx.input.take_key(Key::Enter);
        let name = field(ui, v, rect(x, y, width, 40.0), &mut self.name, "Add a name", false);
        widgets::field_label(ui, v, name.id, rect(x, y, width, 40.), "Name");
        if self.field.replace(name.id).is_none() && (self.folder || by_title) {
            ui.ctx.set_focus(Some(name.id));
            rust_glass::widgets::text_edit::select_all(ui.ctx, name.id);
        }
        let (count, cut) = limit(&mut self.name, 100);
        if name.changed {
            self.warned = false;
            if self.name_cut != cut || self.description_cut {
                self.name_cut = cut;
                self.description_cut = false;
                ui.ctx.request_repaint();
            }
        }
        if count >= 90 {
            counter(ui, v, vec2(x + width - 7., y + 11.), count, 100);
        }
        if !self.folder {
            let description = field(
                ui,
                v,
                rect(x, y + 56.0, width, 124.0),
                &mut self.description,
                "Add an optional description",
                true,
            );
            if description.changed {
                self.warned = false;
                self.breaks = sanitize(&mut self.description);
            }
            widgets::field_label(ui, v, description.id, rect(x, y + 56., width, 124.), "Description");
            let (count, cut) = limit(&mut self.description, 300);
            if description.changed && (self.description_cut != cut || self.name_cut) {
                self.description_cut = cut;
                self.name_cut = false;
                ui.ctx.request_repaint();
            }
            if count >= 280 {
                counter(ui, v, vec2(x + width - 19., y + 150.), count, 300);
            }
            widgets::picture(ui, v, cover, &images, UriKind::Playlist, widgets::Shape::Square(*radius::BASE));
            let id = ui.make_id("picture");
            ui.focusable(id);
            let hit = ui.interact(id, cover, Sense::Click);
            let over = ui.pointer_in(cover) || ui.ctx.shows_focus(id);
            if over {
                let (ground, ink) =
                    if images.is_empty() { (*EDITOR, DARK.text) } else { (PHOTO_SHADE, OVER_MEDIA.text) };
                ui.painter().fill(cover, *radius::BASE, ground);
                ui.painter().icon(cover.min + vec2(90., 85.), 48.0, Icon::Pencil, ink);
                let text = v.text(ui, t("Choose photo"), Text::Body);
                ui.painter().text(cover.min + vec2(90. - text.size.x / 2., 109.), &text, ink);
            }
            v.mark(ui, "playlist-picture", cover);
            let mut choose = hit.clicked;
            let dots = rect(cover.max.x - 40., cover.min.y + 8., 32., 32.);
            let more = ui.make_id("picture-menu");
            ui.focusable(more);
            if over || self.menu || ui.ctx.shows_focus(more) {
                let r = ui.interact(more, dots, Sense::Click);
                ui.painter().fill(dots, 16., PHOTO_SHADE);
                ui.painter().icon(dots.center(), 16., Icon::More, OVER_MEDIA.text);
                v.mark(ui, "edit-photo", dots);
                if r.clicked {
                    self.menu = !self.menu;
                    choose = false;
                }
            }
            if let Some(public) = self.public {
                let (label, icon) = if public { ("Make private", Icon::Lock) } else { ("Make public", Icon::Globe) };
                let text = t(label);
                let width = v.text(ui, text, Text::SmallBold).size.x + 54.;
                let place = rect(cover.min.x, y + 196., width, 32.);
                if widgets::pill(ui, v, place, text, icon, 8., *OUTLINE) {
                    self.public = Some(!public);
                }
                v.mark(ui, label, place);
            }
            let legal = "By proceeding, you agree to give Spotify access to the image you choose to upload. Please make sure you have the right to upload the image.";
            let legal = v.wrapped(ui, t(legal), Text::MarginalBold, area.width() - 48., 2);
            ui.painter().text(vec2(cover.min.x, y + 244.), &legal, DARK.text);
            if self.menu {
                let menu = rect(dots.min.x, dots.max.y + 4., 180., 88.);
                widgets::popup::surface(ui, menu, ELEVATED.highlight, 16., *radius::BASE);
                for (i, (label, icon)) in
                    [("Change photo", Icon::Pencil), ("Remove photo", Icon::Trash)].into_iter().enumerate()
                {
                    let row = rect(menu.min.x + 4., menu.min.y + 4. + 40. * i as f32, 172., 40.);
                    let id = ui.make_id(label);
                    ui.focusable(id);
                    let r = ui.interact(id, row, Sense::Click);
                    if r.hovered {
                        ui.painter().fill(row, 2., TINTED.base);
                    }
                    ui.painter().icon(vec2(row.min.x + 20., row.center().y), 16., icon, DARK.subdued);
                    v.write(ui, row.min + vec2(40., 10.), t(label), Text::Small, DARK.text);
                    v.mark(ui, label, row);
                    if r.clicked {
                        self.menu = false;
                        choose = i == 0;
                        self.remove |= i == 1;
                    }
                }
                if close || (ui.ctx.input.pressed && !ui.pointer_in(menu) && !ui.pointer_in(dots)) {
                    self.menu = false;
                    return false;
                }
            }
            if choose {
                v.act(Action::ChooseCover);
            }
        }
        let allowed = self.error(v).is_none() && !v.app.choosing_cover;
        let opacity = ui.opacity;
        if !allowed {
            ui.opacity *= DISABLED;
        }
        let (fill, size) = (widgets::Fill::White, widgets::Size::Medium);
        let left = area.max.x - 24.0 - widgets::button_size(ui, v, t("Save"), fill, size).x;
        let position = vec2(left, if self.folder { area.max.y - 72.0 } else { y + 188.0 });
        let r = widgets::button(ui, v, "Save", position, t("Save"), fill, size);
        v.mark(ui, "Save", r.rect);
        let save = r.clicked;
        ui.opacity = opacity;
        if (save || enter) && allowed {
            if self.initial_public == Some(true) && self.public == Some(false) {
                self.confirm = true;
                return false;
            }
            self.save(v, u);
            return true;
        }
        if close && !v.app.choosing_cover {
            let dirty = self.original.as_ref().is_some_and(|(n, d)| n != &self.name || d != &self.description)
                || self.previous.is_some()
                || self.remove
                || self.public != self.initial_public;
            if !self.folder && dirty && !self.warned {
                self.warned = true;
                ui.ctx.request_repaint();
                return false;
            }
            return true;
        }
        false
    }
}

fn field(ui: &mut Ui, v: &mut View, r: Rect, text: &mut String, hint: &'static str, multi: bool) -> Response {
    let kind = if multi { widgets::Field::Multiline } else { widgets::Field::Text };
    let response = widgets::field(ui, v, hint, r, text, t(hint), kind);
    v.mark(ui, hint, r);
    response
}

fn counter(ui: &mut Ui, v: &View, end: Vec2, count: usize, limit: usize) {
    let area = rect(end.x - 73., end.y, 73., 22.);
    ui.painter().fill(area, 2., COUNTER);
    let text = v.text(ui, &format!("{count}/{limit}"), Text::Body);
    ui.painter().text_centered(area, &text, OVER_MEDIA.text, 1.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_graphemes_and_strips_controls() {
        let mut text = "👩🏽‍🚀".repeat(101);
        assert_eq!(limit(&mut text, 100), (100, true));
        assert_eq!(text, "👩🏽‍🚀".repeat(100));
        assert_eq!(limit(&mut text, 100), (100, false));
        let mut text = "a\r\nb\t\u{2028}c".to_owned();
        assert!(sanitize(&mut text));
        assert_eq!(text, "abc");
    }

    #[test]
    fn long_playlist_name_and_description_report_limit_notice() {
        use crate::Interface;
        use gravify_model::{Playlist, Uri};
        use gravify_state::{Action, Answer, App, Dialog, Event, Query};
        use rust_glass::{input::Event as Input, vec2, Context};

        let uri = Uri::playlist("p1");
        let mut app = App::new(1280, &Default::default());
        app.handle(Event::SignedIn, 0.0);
        app.act(Action::Want(Query::Playlist(uri.clone(), 0)), 0.0);
        app.handle(
            Event::Answer(
                Query::Playlist(uri.clone(), 0),
                Ok(Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    name: "Old".into(),
                    description: "".into(),
                    ..Default::default()
                }))),
            ),
            0.0,
        );
        app.dialog = Some(Dialog::EditPlaylist(uri));
        let mut ui = Interface::new(app);
        ui.marks = Some(Vec::new());
        let mut ctx = Context::new();

        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, 0.0, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();

        // Opened from the menu, no field has the focus.
        let name = ui.marks.as_ref().unwrap().iter().find(|m| m.name == "Add a name").unwrap().rect.center();
        ctx.begin_frame(
            vec2(1280.0, 900.0),
            1.0,
            0.3,
            &[Input::PointerMoved(name), Input::PointerDown, Input::PointerUp],
        );
        ui.frame(&mut ctx);
        ctx.end_frame();

        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, 0.4, &[Input::Text("n".repeat(105))]);
        ui.frame(&mut ctx);
        ctx.end_frame();

        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, 0.5, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();

        let marks = ui.marks.as_ref().unwrap();
        assert!(
            marks.iter().any(|m| m.name == "Playlist name can't be longer than 100 characters."),
            "expected name limit notice, got marks: {:?}",
            marks.iter().map(|m| &m.name).collect::<Vec<_>>()
        );

        let desc_rect = marks.iter().find(|m| m.name == "Add an optional description").unwrap().rect;
        let click = desc_rect.center();
        ctx.begin_frame(
            vec2(1280.0, 900.0),
            1.0,
            0.6,
            &[Input::PointerMoved(click), Input::PointerDown, Input::PointerUp],
        );
        ui.frame(&mut ctx);
        ctx.end_frame();

        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, 0.7, &[Input::Text("d".repeat(305))]);
        ui.frame(&mut ctx);
        ctx.end_frame();

        ctx.begin_frame(vec2(1280.0, 900.0), 1.0, 0.8, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();

        let marks = ui.marks.as_ref().unwrap();
        assert!(
            marks.iter().any(|m| m.name == "Description can't be longer than 300 characters."),
            "expected description limit notice, got marks: {:?}",
            marks.iter().map(|m| &m.name).collect::<Vec<_>>()
        );
    }
}
