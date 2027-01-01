//! Desktop overlays. Behavior: docs/spec/dialogs-and-feedback.md.
mod artist;
mod concerts;
mod confirm;
pub(crate) mod cover;
mod details;
mod edit;
mod embed;
mod licenses;
mod save;

pub(crate) use artist::{facts, rank_disk};
pub use licenses::third_party;

use crate::motion::{self, Curve, DIALOG_MS};
use crate::theme::*;
use crate::words::{message, t};
use crate::{widgets, Icon, View};
use gravify_model::{ImageSet, Uri, UriKind};
use gravify_state::{Action, Dialog, Message, Query};
use rust_glass::input::Key;
use rust_glass::prelude::*;

pub(crate) use save::Sheet;

#[derive(Default)]
pub(crate) struct Overlay {
    last: Option<Dialog>,
    restore: Option<Id>,
    editor: edit::Editor,
    preset: String,
    profile: crate::pages::profile::Editor,
    /// The button of a message that opened the sheet.
    pub(crate) anchor: Option<Rect>,
    /// The title was clicked, not the menu: the editor of a playlist opens with its name selected.
    pub(crate) by_title: bool,
    copied_until: f64,
    embed: embed::Embed,
    artist: artist::Window,
    events: concerts::Draft,
    licenses: licenses::Window,
}

impl Overlay {
    /// Only for the lab, see [`crate::Ui::finish_jobs`].
    pub(crate) fn finish_jobs(&mut self) {
        self.licenses.finish();
    }
}

/// Shared by the player and rows. The toast may outlive the row.
pub fn curate(ui: &mut Ui, v: &mut View, uri: &Uri) {
    v.act(Action::Curate(uri.clone()));
    ui.ctx.request_repaint();
}

pub fn add_button(ui: &mut Ui, v: &mut View, id: Id, center: Vec2, uri: &Uri) {
    add_button_sized(ui, v, id, center, uri, 16.0)
}

pub fn add_button_sized(ui: &mut Ui, v: &mut View, id: Id, center: Vec2, uri: &Uri, px: f32) {
    v.act(Action::Want(Query::Saved([uri.clone()].into())));
    let saved = v.app.store.is_curated(uri);
    let label = if saved {
        "Add to playlist"
    } else if uri.kind() == UriKind::Episode {
        "Save to Your Episodes"
    } else {
        "Add to Liked Songs"
    };
    let r = widgets::save_button(ui, v, id, center, px, (uri, saved), true, t(label));
    v.mark(ui, "tracklist-add-button", r.rect);
    if r.clicked {
        curate(ui, v, uri);
    }
}

/// The place a message is about has its cover in front of it.
fn cover(message: &Message) -> Option<(widgets::Blank, ImageSet)> {
    let none = ImageSet::default();
    match message {
        Message::AddedToLiked | Message::RemovedFromLiked => Some((widgets::Blank::LikedSongs, none)),
        Message::AddedToEpisodes | Message::RemovedFromEpisodes => Some((widgets::Blank::YourEpisodes, none)),
        Message::Curated(_, _, images) => Some((UriKind::Playlist.into(), images.clone())),
        _ => None,
    }
}

/// The widest message. A longer text goes on in further lines, all centered.
const TOAST_WIDTH: f32 = 450.;

/// `above` is what they leave free over the player for the bar of a theme.
pub(crate) fn toasts(ctx: &mut Context, v: &mut View, above: f32) {
    let screen = ctx.screen;
    let mut bottom = screen.max.y - 108.0 - above;
    for toast in v.app.toasts.shown().iter().rev() {
        let alpha = toast.opacity(ctx.time);
        if alpha <= 0.0 && !ctx.theme.reduce_motion {
            continue;
        }
        let id = Id::new(("toast", toast.id));
        let layer = ctx.layer(id, Order::Toast);
        let mut ui = Ui::new(ctx, layer, id, screen);
        ui.opacity = if ui.ctx.theme.reduce_motion {
            if ui.ctx.time >= toast.leaves_at {
                continue;
            }
            1.
        } else if ui.ctx.time <= toast.leaves_at {
            Curve::TOAST.at(alpha)
        } else {
            let peak = toast.opacity(toast.leaves_at);
            Curve::TOAST.at(peak) * (1. - Curve::TOAST.at(1. - alpha / peak))
        };
        let label = t(match &toast.action {
            Some(Action::Do(_)) => "Undo",
            Some(Action::Jam(_)) => "Manage",
            Some(Action::LookForPlayer) => "Try again",
            _ => "Change",
        });
        let action = toast.action.as_ref().map(|_| v.text(&mut ui, label, Text::SmallBold));
        let cover = cover(&toast.text);
        let lead = if cover.is_some() { 32. } else { 0. };
        let extra = action.as_ref().map_or(0.0, |a| a.size.x + 8.0) + lead;
        let words = message(&toast.text);
        let room = TOAST_WIDTH.min(screen.width() - 40.) - 24. - extra;
        let mut text = v.text(&mut ui, &words, Text::Body);
        let mut height = 48.;
        if text.size.x > room {
            let line = text.size.y;
            text = ui.layout_text(&words, &Text::Body.style(v.narrow).wrap(room).align(TextAlign::Center));
            height += text.size.y - line;
        }
        let width = text.size.x + 24.0 + extra;
        let area = rect(screen.center().x - width / 2.0, bottom - height, width, height);
        v.mark(&ui, "alert", area);
        let hit = ui.interact(id, area, Sense::Click);
        if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Label, area) {
            n.label(message(&toast.text));
        }
        if hit.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        ui.painter().shadow(area.translate(vec2(0., 4.)), *radius::BASE, 12., *SHADOW);
        ui.painter().fill(area, *radius::BASE, LIGHT.base);
        if let Some((blank, images)) = cover {
            let place = rect(area.min.x + 12., area.center().y - 12., 24., 24.);
            widgets::picture(&mut ui, v, place, &images, blank, widgets::Shape::Square(*radius::TINY));
        }
        ui.painter().text(area.min + vec2(12.0 + lead, (height - text.size.y) / 2.0), &text, LIGHT.text);
        v.mark(&ui, "snackbar", area);
        if hit.clicked {
            v.act(Action::DismissToast(toast.id));
        }
        if let Some(layout) = action {
            let r = rect(area.max.x - 12.0 - layout.size.x, area.center().y - 11.0, layout.size.x, 20.0);
            let key = id.with("action");
            if v.app.dialog.is_none() {
                ui.focusable(key);
            }
            let hit = ui.interact(key, r, Sense::Click);
            if let Some(n) = ui.access(key, rust_glass::accessibility::Role::Button, r) {
                n.label(label);
            }
            let ink = if hit.held { TOAST_ACTION.alpha(PRESSED) } else { *TOAST_ACTION };
            ui.painter().text_centered(r, &layout, ink, 1.0);
            if hit.hovered {
                ui.painter().fill(rect(r.min.x, r.max.y - 2., r.width(), 1.), 0., ink);
            }
            if ui.ctx.shows_focus(key) {
                ui.painter().stroke(r.expand(3.), 4., 2., LIGHT.text);
            }
            if hit.hovered {
                ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            }
            v.mark(&ui, label, r);
            if hit.clicked {
                v.local.signs.leave_miniplayer();
                v.local.overlay.anchor = Some(r);
                v.act(Action::ToastAction(toast.id));
            }
        }
        bottom = area.min.y - 12.0;
    }
}

/// The sheet of a song. It is drawn in the window where the sign was clicked.
pub(crate) fn sheet(ctx: &mut Context, v: &mut View) {
    let mut sheet = std::mem::take(&mut v.local.sheet);
    sheet.draw(ctx, v);
    v.local.sheet = sheet;
}

pub fn draw(ctx: &mut Context, v: &mut View) {
    // The large cover has a menu, as the cover on the page has.
    let artwork = matches!(v.app.dialog, Some(Dialog::Artwork(..)));
    let menu = artwork && v.local.menu.is_some();
    let wanted = v.app.dialog.clone().filter(|d| !matches!(d, Dialog::Curate(_)));
    if v.app.dialog.is_none() || artwork {
        widgets::draw_menus(ctx, v);
    } else {
        v.local.menu = None;
    }
    let help = crate::shortcuts::toggle_help(ctx);
    let mut state = std::mem::take(&mut v.local.overlay);
    let open = wanted.is_some();
    let fresh = open && wanted != state.last;
    let id = Id::new("modal");
    let alpha = motion::fade(ctx, id, open, DIALOG_MS, Curve::LINEAR);
    let progress = motion::fade(ctx, id.with("move"), open, DIALOG_MS, Curve::EASE_OUT);
    let gone = if matches!(state.last, Some(Dialog::Artwork(..))) { v.local.cover.landed() } else { alpha <= 0. };
    if !open && (gone || v.app.phase != gravify_state::app::Phase::Ready) {
        if state.last.is_some() {
            ctx.set_focus(state.restore);
        }
        let by_title = state.by_title && state.last.is_none();
        v.local.overlay = Overlay { anchor: state.anchor, by_title, ..Default::default() };
        return;
    }
    if fresh {
        let restore = if state.last.is_some() { state.restore } else { ctx.key_focus() };
        state = Overlay { last: wanted, restore, anchor: state.anchor, by_title: state.by_title, ..Default::default() };
        ctx.set_focus(None);
    }
    let Some(dialog) = state.last.clone() else { return };
    if let Dialog::Artwork(images, kind) = &dialog {
        if cover::draw(ctx, v, images, *kind, open, fresh) && !menu {
            v.act(Action::ShowDialog(None));
        }
        v.local.overlay = state;
        return;
    }
    // No theme, and no extension with one, may disguise this question.
    let _in = matches!(dialog, Dialog::ExtensionPermissions(..)).then(|| enter(Region::Original));
    let light = confirm::content(v, &dialog);
    let screen = ctx.screen;
    let layer = ctx.layer(id, Order::Modal);
    if open {
        ctx.clear_focus_list();
    }
    let mut ui = Ui::new(ctx, layer, id, screen);
    ui.opacity = alpha;
    ui.inert = !open;
    // A fading backdrop must not swallow a new click outside the closing dialog.
    if open {
        let back = ui.interact(id.with("backdrop"), screen, Sense::Click);
        ui.arrow(&back);
    }
    ui.painter().fill(screen, 0.0, if light.is_some() { CONFIRM_BACKDROP } else { BACKDROP });
    let size = match &dialog {
        Dialog::SavePreset => vec2(372., 220.),
        Dialog::EditProfile(_) => state.profile.size(&mut ui, v, screen),
        Dialog::ExtensionPermissions(..) => vec2(496., 420.),
        Dialog::InstallExtension | Dialog::RemoveExtension(_) => vec2(480., 260.),
        Dialog::Jam(gravify_state::jam::Prompt::Join) => vec2(490., 440.),
        Dialog::Jam(_) => vec2(460., 240.),
        Dialog::UnsavedTheme => {
            let light = light.as_ref().unwrap();
            vec2(light.width(&mut ui, v), light.height(&mut ui, v))
        }
        Dialog::RestrictedDevice => vec2(544.0, light.as_ref().unwrap().height(&mut ui, v)),
        Dialog::EditPlaylist(_) => vec2(524.0, if state.editor.banner(v).is_some() { 432.0 } else { 384.0 }),
        Dialog::RenameFolder(_) | Dialog::Rename { .. } => vec2(420.0, 244.0),
        Dialog::Artist(_) => state.artist.size(screen),
        Dialog::Shortcuts => vec2(500.0, screen.height() * 0.8),
        Dialog::Credits(_) => vec2(440.0, 542.0),
        Dialog::SongDetails(song, _) => crate::extensions::details::size(v, song),
        Dialog::Share(_) => vec2(460.0, 200.0),
        Dialog::Concerts(window) => state.events.size(&mut ui, v, window, screen, fresh),
        Dialog::About => vec2(460., if v.local.shell.window.update_available { 352. } else { 280. }),
        Dialog::Licenses => licenses::SIZE,
        _ => vec2(420.0, light.as_ref().map_or(200.0, |c| c.height(&mut ui, v))),
    };
    let size = vec2(size.x.min(screen.width() - 24.0), size.y.min(screen.height() - 24.0));
    let area = if let Dialog::Embed(uri) = &dialog {
        state.embed.place(&mut ui, v, uri, 1.0 - progress)
    } else {
        Rect::from_center_size(screen.center() - vec2(0.0, (1.0 - progress) * size.y * 0.25), size)
    };
    let below = if matches!(dialog, Dialog::Embed(_)) { state.embed.code(&mut ui, v, area) } else { None };
    widgets::popup::surface(
        &mut ui,
        area,
        if light.is_some() {
            LIGHT.base
        } else {
            match dialog {
                Dialog::EditPlaylist(_) | Dialog::EditProfile(_) => *EDITOR,
                Dialog::Credits(_) | Dialog::Artist(_) => DARK.base,
                Dialog::Shortcuts => ELEVATED.base,
                Dialog::Embed(_) => *EMBED,
                Dialog::Concerts(ref window) => state.events.surface(window).0,
                Dialog::About | Dialog::Licenses => *ABOUT,
                _ => ELEVATED.highlight,
            }
        },
        48.,
        match &dialog {
            Dialog::Concerts(window) => state.events.surface(window).1,
            Dialog::Shortcuts => *radius::BASE,
            _ => *radius::PANEL,
        },
    );
    v.mark(&ui, "dialog", area);
    if dialog == Dialog::ConfirmClearQueue {
        v.mark(&ui, "clear-queue-dialog", area);
    }
    let outside = ui.ctx.pressable_at_pointer() != Some(Order::Toast)
        && ui.ctx.input.pressed
        && ui.ctx.input.pointer.is_some_and(|p| !area.contains(p) && !below.is_some_and(|b| b.contains(p)));
    let listed = !fresh && widgets::popup::select_is_open(ui.ctx);
    let escape = open && !listed && ui.ctx.input.take_key(Key::Escape);
    let mut close = outside || escape || (help && dialog == Dialog::Shortcuts);
    let before = v.actions.len();
    if let Some(content) = light {
        content.draw(&mut ui, v, area, fresh);
    } else if let Dialog::Jam(p) = &dialog {
        crate::jam::prompt(&mut ui, v, area, p);
    } else if let Dialog::Artist(uri) = &dialog {
        close |= state.artist.draw(&mut ui, v, area, uri, fresh);
    } else if let Dialog::Concerts(window) = &dialog {
        close |= state.events.draw(&mut ui, v, area, window, fresh);
    } else {
        if matches!(dialog, Dialog::Embed(_)) {
            let ground = Rect::from_center_size(vec2(area.max.x - 40., area.min.y + 45.), Vec2::splat(32.));
            ui.painter().fill(ground, 16., TINTED.base);
        }
        let r = widgets::icon_button(
            &mut ui,
            v,
            "close-dialog",
            match dialog {
                Dialog::Shortcuts => vec2(area.max.x - 33.5, area.min.y + 33.),
                Dialog::Credits(_) => vec2(area.max.x - 40.0, area.min.y + 40.0),
                Dialog::Embed(_) => vec2(area.max.x - 40.0, area.min.y + 45.0),
                Dialog::EditPlaylist(_) | Dialog::EditProfile(_) => vec2(area.max.x - 32.0, area.min.y + 37.0),
                _ => vec2(area.max.x - 32.0, area.min.y + 36.0),
            },
            if dialog == Dialog::Shortcuts { Icon::CloseThin } else { Icon::Close },
            if dialog == Dialog::Shortcuts { 24. } else { 16. },
            false,
            true,
            t("Close"),
        );
        v.mark(&ui, "Close", r.rect);
        if fresh {
            ui.ctx.set_focus(Some(r.id));
        }
        close |= r.clicked;
        match &dialog {
            Dialog::RateShow(uri) => {
                title(&mut ui, v, area, "Rate show");
                for n in 1..=5 {
                    let at = area.center() + vec2((n as f32 - 3.0) * 56.0, 16.0);
                    let star = widgets::button(
                        &mut ui,
                        v,
                        n,
                        at - vec2(23.0, 16.0),
                        "★",
                        widgets::Fill::Tinted,
                        widgets::Size::Small,
                    );
                    v.mark(&ui, format!("rating-{n}"), star.rect);
                    if star.clicked {
                        v.act(Action::Do(gravify_state::Change::RateShow { uri: uri.clone(), stars: n }));
                        close = true;
                    }
                }
            }
            Dialog::Licenses => state.licenses.draw(&mut ui, v, area),
            Dialog::SavePreset => crate::pages::settings::save_preset(&mut ui, v, area, fresh, &mut state.preset),
            Dialog::SongDetails(song, name) => crate::extensions::details::draw(&mut ui, v, area, song, name),
            Dialog::Mark { .. } => {
                crate::extensions::song::name_mark(&mut ui, v, area, fresh, &dialog, &mut state.preset);
            }
            Dialog::EditProfile(_) => close |= state.profile.draw(&mut ui, v, area, fresh),
            Dialog::EditPlaylist(_) | Dialog::RenameFolder(_) | Dialog::Rename { .. } => {
                close = state.editor.draw(&mut ui, v, area, &dialog, close, state.by_title);
            }
            Dialog::ExtensionPermissions(..) | Dialog::InstallExtension | Dialog::RemoveExtension(_) => {
                close = crate::extensions::dialog(&mut ui, v, area, &dialog, close, fresh);
            }
            _ => details::draw(&mut ui, v, area, &dialog, &mut state),
        }
    }
    if !open {
        v.actions.truncate(before);
    } else if close {
        v.act(Action::ShowDialog(None));
    }
    v.local.overlay = state;
}

fn title(ui: &mut Ui, v: &View, area: Rect, label: &'static str) {
    v.write(ui, area.min + Vec2::splat(24.0), t(label), Text::TitleSmall, DARK.text);
}

/// The keys that move a list, for the scroll area `name` of the height `page`.
fn scroll_keys(ui: &mut Ui, name: &'static str, page: f32) {
    use rust_glass::widgets::scroll::{pull_to, scroll_end, scroll_offset};
    for key in [Key::Up, Key::Down, Key::PageUp, Key::PageDown, Key::Home, Key::End] {
        if !ui.ctx.input.take_key(key) {
            continue;
        }
        let y = scroll_offset(ui, name).y;
        let to = match key {
            Key::Up => y - 48.,
            Key::Down => y + 48.,
            Key::PageUp => y - page,
            Key::PageDown => y + page,
            Key::Home => 0.,
            _ => scroll_end(ui, name).y,
        };
        pull_to(ui, name, vec2(0., to));
    }
}

fn button(ui: &mut Ui, v: &mut View, at: Vec2, label: &'static str, fill: widgets::Fill) -> bool {
    let r = widgets::button(ui, v, label, at, t(label), fill, widgets::Size::Small);
    v.mark(ui, label, r.rect);
    r.clicked
}
