//! Windows title bar and global navigation. Coordinates are logical points.
use super::{hit, ink, menu, panel_button, search};
use crate::theme::{shell::*, Text, DARK, ELEVATED, RAISED, TINTED};
use crate::widgets::{picture, Shape};
use crate::words::t;
use crate::Icon;
use crate::View;
use gravify_model::{EntityCard, UriKind};
use gravify_state::{Action, Query, RightPanel, Route};
use rust_glass::{input::Key, prelude::*};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub enum WindowRequest {
    Minimize,
    Maximize,
    Restore,
    Close,
    StartDrag,
    SystemMenu(Vec2),
    MaximizeRect(Rect),
    Desktop(menu::DesktopCommand),
    Miniplayer(bool),
}

#[derive(Clone, Debug, Default)]
pub struct Update {
    pub item: EntityCard,
    /// Relative time from the feed, including the unit.
    pub age: Arc<str>,
    pub unread: bool,
}

#[derive(Default)]
pub struct WindowState {
    pub maximized: bool,
    pub rtl: bool,
    pub high_contrast: bool,
    pub captions_disabled: bool,
    /// True when the OS draws the window title bar (Linux, macOS) so custom Windows caption buttons are omitted.
    pub native_frame: bool,
    /// Room at the left for the round buttons that macOS puts into our bar. The bar is the title bar then.
    pub lead: f32,
    pub miniplayer: bool,
    pub private_session: bool,
    pub offline_available: bool,
    pub offline_mode: bool,
    pub update_available: bool,
    pub release: super::Release,
    pub unread: bool,
    pub notifications: Arc<[Update]>,
    /// The button went down on the bar and has not moved the window yet.
    pub gripped: bool,
    /// Set by the host on SC_KEYMENU.
    pub open_menu: bool,
}

pub(crate) fn window_title(ctx: &mut Context, player: &gravify_state::Player) {
    use gravify_model::PlaylistItemContent;
    use gravify_state::player::Playing;

    let key = Id::new("now-playing-window-title");
    let previous: Option<Arc<Playing>> = ctx.get(key);
    let current = player.playing.as_ref().filter(|_| player.is_playing.get());
    if previous.as_ref().zip(current).is_some_and(|(a, b)| Arc::ptr_eq(a, b)) || previous.as_ref() == current {
        return;
    }
    ctx.set(key, current.cloned());
    let title = current
        .map(|item| {
            let (artist, title) = match &item.item {
                PlaylistItemContent::Track(song) => (song.artist_names(), song.name.as_ref()),
                PlaylistItemContent::Episode(episode) => (episode.show_name.to_string(), episode.name.as_ref()),
            };
            if artist.is_empty() || title.is_empty() {
                title.to_string()
            } else {
                format!("{artist} - {title}")
            }
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| t("gravify").into());
    ctx.host_commands.push(rust_glass::context::HostCommand::SetTitle(title));
}

fn maximize(v: &View) -> WindowRequest {
    if v.local.shell.window.maximized {
        WindowRequest::Restore
    } else {
        WindowRequest::Maximize
    }
}

/// Where the bar moves the window, unless something else is there. Nowhere under a title bar of the system.
fn grip(v: &View, w: f32, h: f32) -> Rect {
    let window = &v.local.shell.window;
    match (window.native_frame, window.lead > 0.) {
        (false, _) => rect(0., 0., w - 135., h),
        (true, true) => rect(window.lead, 0., w - window.lead, h),
        (true, false) => Rect::default(),
    }
}

fn caption(ui: &mut Ui, v: &mut View, w: f32) {
    let high = v.local.shell.window.high_contrast;
    let enabled = !v.local.shell.window.captions_disabled;
    for (i, (name, request)) in [
        ("Minimize", WindowRequest::Minimize),
        (if v.local.shell.window.maximized { "Restore" } else { "Maximize" }, maximize(v)),
        ("Close", WindowRequest::Close),
    ]
    .into_iter()
    .enumerate()
    {
        let area = rect(w - 135.0 + i as f32 * 45.0, 0.0, 45.0, 64.0);
        if i == 1 {
            v.window.push(WindowRequest::MaximizeRect(area));
        }
        let r = ui.interact(ui.make_id(("caption", i)), area, if enabled { Sense::Click } else { Sense::Hover });
        ui.arrow(&r);
        v.mark(ui, name, area);
        if let Some(node) = ui.access(r.id, rust_glass::accessibility::Role::Button, area) {
            node.label = t(name).into();
            node.disabled = !enabled;
        }
        let colors = if high { CONTRAST } else { *CAPTION };
        let back = match (enabled, i, r.hovered, r.held) {
            (false, ..) => colors[3],
            (_, 2, true, true) => CLOSE_PRESS,
            (_, 2, true, _) => CLOSE_HOVER,
            (_, _, true, true) => colors[2],
            (_, _, true, _) => colors[1],
            _ if !high && v.app.phase != gravify_state::app::Phase::Ready => Color::TRANSPARENT,
            _ => colors[0],
        };
        let mut p = ui.painter();
        p.fill(area, 0.0, back);
        let c = vec2(area.center().x.floor(), area.center().y.floor());
        let square = Rect::from_center_size(c, Vec2::splat(10.0));
        let color = if enabled { DARK.text } else { *MENU_DIM };
        match request {
            WindowRequest::Minimize => p.fill(rect(c.x - 5.0, c.y, 10.0, 1.0), 0.0, color),
            WindowRequest::Maximize => p.stroke(square, 0.0, 1.0, color),
            WindowRequest::Restore => {
                p.stroke(rect(c.x - 5.0, c.y - 3.0, 8.0, 8.0), 0.0, 1.0, color);
                for (a, b) in [
                    ((-2.5, -2.5), (-2.5, -4.5)),
                    ((-2.5, -4.5), (4.5, -4.5)),
                    ((4.5, -4.5), (4.5, 2.5)),
                    ((4.5, 2.5), (2.5, 2.5)),
                ] {
                    p.line(c + vec2(a.0, a.1), c + vec2(b.0, b.1), 1.0, color);
                }
            }
            _ => {
                p.line(square.min, square.max, 1.0, color);
                p.line(c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0), 1.0, color);
            }
        }
        if enabled && r.clicked {
            v.window.push(request);
        }
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, area: Rect) {
    v.mark(ui, "global-nav-bar", area);
    let w = area.width();
    let native_frame = v.local.shell.window.native_frame;
    let blocked = v.local.shell.menu.is_some() || v.local.shell.search.open;
    let lead = v.local.shell.window.lead;
    let mut drag = ui.pointer_in(grip(v, w, 60.)) && !blocked;
    // With the logo the button is wider. What follows it moves on a little, so that there is air between them.
    let logo = crate::theme::grave().logo;
    let shift = if logo { 6.0 } else { 0.0 };
    let dots = if logo { rect(lead + 10.0, 12.0, 66.0, 40.0) } else { rect(lead + 16.0, 16.0, 32.0, 32.0) };
    if v.local.shell.menu.is_none() && (v.local.shell.window.open_menu || ui.pointer_in(dots) && ui.ctx.input.pressed) {
        v.local.shell.before_menu = v.local.shell.search.focused_input().or_else(|| ui.ctx.focused());
    }
    let r = hit(ui, v, "application-menu-button", dots, true, t("Menu"));
    drag &= !ui.pointer_in(dots);
    if v.local.shell.window.high_contrast {
        ui.painter().fill(dots, 0.0, DARK.base);
    }
    let sign = if r.hovered { DARK.text } else { *MENU_DIM };
    if logo {
        let lit = crate::hover::fade(ui.ctx, r.id, r.hovered);
        ui.painter().fill(dots, Corner::Circular(20.), TINTED.base.fade(lit));
        crate::widgets::logo(ui, v, vec2(dots.min.x + 20., 32.), LOGO);
        ui.painter().icon(vec2(dots.max.x - 15., 32.), 20., Icon::More, sign);
    } else {
        ui.painter().icon(dots.center(), 32.0, Icon::More, sign);
    }
    if std::mem::take(&mut v.local.shell.window.open_menu) || r.clicked {
        if v.local.shell.search.open {
            v.local.shell.search.open = false;
            ui.ctx.set_focus(None);
        }
        menu::toggle(ui.ctx, v, menu::Kind::Application, dots);
    }
    for (by, x, icon, name, tip) in [
        (-1, 72.0, Icon::ChevronLeft, "top-bar-back-button", "Go back"),
        (1, 104.0, Icon::ChevronRight, "top-bar-forward-button", "Go forward"),
    ] {
        let a = rect(lead + shift + x, 8.0, 24.0, 48.0);
        drag &= !ui.pointer_in(a);
        let enabled = v.app.history.can_go(by);
        let r = hit(ui, v, name, a, enabled, t(tip));
        ui.painter().icon(a.center(), 24.0, icon, ink(&r, false, enabled));
        if r.clicked {
            v.act(Action::Travel(by));
        }
    }
    let avatar = rect(w - if native_frame { 64.0 } else { 199.0 }, 8.0, 48.0, 48.0);
    let jam = crate::jam::top_width(ui, v);
    let end = avatar.min.x - 80. - if jam > 0. { jam + 8. } else { 0. };
    let extra = crate::extensions::buttons(ui, v, gravify_ext::ButtonLocation::Navigation, vec2(end, 32.), w - 840.);
    // The button for a new version takes its place from the search field only while that stays in the middle.
    let spare = end - extra - (w + (w * 0.5).clamp(350.0, 546.0)) * 0.5;
    let extra = extra + super::release::button(ui, v, vec2(end - extra, 32.), spare);
    let right = end - extra;
    drag &= !ui.pointer_in(rect(right, 16., extra, 32.));
    let private = v.app.settings.private_session || v.local.shell.window.private_session;
    let badges = if v.app.online { 0. } else { 48. } + if private { 40. } else { 0. };
    let room = right - lead - shift - 144.0 - badges;
    let group = (w * 0.5).clamp(350.0, 546.0);
    let centered = (w + group) * 0.5 <= right;
    let x = if centered { (w - group) * 0.5 + 8.0 } else { lead + shift + 136.0 };
    let home = rect(x, 8.0, 48.0, 48.0);
    drag &= !ui.pointer_in(home);
    let here = v.app.page().route == Route::Home;
    let r = hit(ui, v, "home-button", home, true, t("Home"));
    let scale = super::grow(ui, &r);
    ui.painter().fill(home.scale_from_center(scale, scale), Corner::Circular(25.0), RAISED.base);
    ui.painter().icon(
        home.center(),
        24.0 * scale,
        if here { Icon::HomeFilled } else { Icon::Home },
        if here { DARK.text } else { ink(&r, false, true) },
    );
    if here {
        v.mark(ui, "home-filled", home);
    }
    if r.clicked {
        v.local.cinema.leave();
        if here {
            v.local.shell.scroll_home = true;
        } else {
            v.act(Action::Go(Route::Home.into()));
        }
    }
    let compact = room <= 400.0;
    let expanded =
        search::draw(ui, v, x + 56.0, if centered { group - 72.0 } else { (room - 56.0).min(474.0) }, compact);
    drag &= !ui.pointer_in(expanded) && !v.local.shell.search.open;
    let mut status_right = right;
    if !v.app.online && expanded.max.x <= status_right - 48. {
        let status = rect(status_right - 48., 16., 32., 32.);
        status_right -= 48.;
        drag &= !ui.pointer_in(status);
        let description = t("Make sure you're online. Spotify works best with an internet connection.");
        let r = hit(ui, v, "offline-status-indicator", status, true, t("You're offline"));
        let open = &mut v.local.shell.offline_explained;
        if r.clicked {
            *open = !*open;
            if *open {
                v.local.shell.private_explained = false;
            }
        }
        let escape = *open && ui.ctx.input.take_key(Key::Escape);
        if escape || *open && ui.ctx.pressed_outside(status) {
            *open = false;
            crate::widgets::popup::give_back(ui.ctx, Some(r.id), escape);
        }
        if *open {
            let screen = ui.ctx.screen;
            let id = r.id.with("offline");
            let layer = ui.ctx.layer(id, Order::Popup);
            let _page = crate::theme::enter(crate::theme::Region::Page);
            let popup = &mut Ui::new(ui.ctx, layer, id, screen);
            let heading = v.text(popup, t("You're offline"), Text::SmallBold);
            let text = v.wrapped(popup, description, Text::Small, 270., 4);
            let area = Rect::from_min_size(
                vec2(status.center().x - text.size.x / 2. - 12., status.max.y + 8.),
                text.size + vec2(24., 28. + heading.size.y),
            )
            .clamp_inside(screen.shrink(4.));
            popup.painter().fill(area, 8., *crate::theme::TOOLTIP);
            popup.painter().text(area.min + Vec2::splat(12.), &heading, DARK.text);
            popup.painter().text(area.min + vec2(12., 16. + heading.size.y), &text, DARK.text);
            if let Some(n) = popup.access(id, rust_glass::accessibility::Role::Label, area) {
                n.label(description);
            }
            popup.interact(id, area, Sense::Hover);
            v.mark(popup, "offline-popover", area);
        }
        ui.ctx.access_label(r.id, t("You're offline"));
        let c = status.center();
        let mut p = ui.painter();
        p.fill(status, 16., crate::theme::OFFLINE_BADGE);
        for x in [-3.5, 3.5] {
            p.stroke(Rect::from_center_size(c + vec2(x, 0.), vec2(8., 8.)), 4., 1.5, Color::WHITE);
        }
        p.line(c - vec2(3., 0.), c + vec2(3., 0.), 1.5, Color::WHITE);
        p.line(c + vec2(-4., 7.), c + vec2(4., -7.), 4., crate::theme::OFFLINE_BADGE);
        p.line(c + vec2(-4., 7.), c + vec2(4., -7.), 1.5, Color::WHITE);
    } else {
        v.local.shell.offline_explained = false;
    }
    if private && expanded.max.x <= status_right - 40. {
        let status = rect(status_right - 40., 16., 32., 32.);
        drag &= !ui.pointer_in(status);
        let label = t("Private session");
        let r = hit(ui, v, "private-session-indicator", status, true, label);
        let mut open = v.local.shell.private_explained;
        if r.clicked {
            open = !open;
            if open {
                v.local.shell.offline_explained = false;
            }
        }
        if open {
            let screen = ui.ctx.screen;
            let id = r.id.with("private");
            let layer = ui.ctx.layer(id, Order::Popup);
            let popup = &mut Ui::new(ui.ctx, layer, id, screen);
            let heading = v.text(popup, label, Text::SmallBold);
            let body = t("Listening activity is hidden.");
            let text = v.wrapped(popup, body, Text::Small, 220., 3);
            let turn_off = v.text(popup, t("Turn off"), Text::SmallBold);
            let btn_w = turn_off.size.x + 24.;
            let width = text.size.x.max(heading.size.x).max(btn_w);
            let area = Rect::from_min_size(
                vec2(status.center().x - width / 2. - 12., status.max.y + 8.),
                vec2(width + 24., heading.size.y + text.size.y + 64.),
            )
            .clamp_inside(screen.shrink(4.));
            let escape = popup.ctx.input.take_key(Key::Escape);
            let outside = popup.ctx.pressed_outside(status) && popup.ctx.pressed_outside(area);
            if escape || outside {
                open = false;
                crate::widgets::popup::give_back(popup.ctx, Some(r.id), escape);
            } else {
                popup.painter().fill(area, 8., *crate::theme::TOOLTIP);
                popup.interact(id, area, Sense::Hover);
                v.mark(popup, "private-session-popover", area);
                popup.painter().text(area.min + Vec2::splat(12.), &heading, DARK.text);
                popup.painter().text(area.min + vec2(12., 16. + heading.size.y), &text, DARK.subdued);
                let btn = Rect::from_min_size(vec2(area.min.x + 12., area.max.y - 38.), vec2(btn_w, 28.));
                let br = popup.interact(id.with("off"), btn, Sense::Click);
                let bg = if br.held {
                    ELEVATED.press
                } else if br.hovered {
                    ELEVATED.highlight
                } else {
                    ELEVATED.base
                };
                popup.painter().fill(btn, 14., bg);
                popup.painter().text_centered(btn, &turn_off, DARK.text, 1.0);
                if let Some(n) = popup.access(br.id, rust_glass::accessibility::Role::Button, btn) {
                    n.label(t("Turn off"));
                }
                v.mark(popup, "private-session-turn-off", btn);
                if br.clicked {
                    open = false;
                    v.act(Action::Set(gravify_state::Setting::Switch(gravify_state::settings::Switch::Private, false)));
                }
            }
        }
        v.local.shell.private_explained = open;
        ui.ctx.access_label(r.id, label);
        ui.painter().fill(status, 16., crate::theme::OFFLINE_BADGE);
        ui.painter().icon(status.center(), 16.0, Icon::Lock, Color::WHITE);
    } else {
        v.local.shell.private_explained = false;
    }
    let available = |label| if v.app.online { t(label) } else { t("Not available while you're offline.") };
    if expanded.max.x <= right {
        if jam > 0. {
            let place = rect(end, 16., jam, 32.);
            drag &= !ui.pointer_in(place);
            crate::jam::top(ui, v, place);
        }
        let right = avatar.min.x - 80.;
        let feed = rect(right, 16.0, 32.0, 32.0);
        let friends = rect(right + 40.0, 16.0, 32.0, 32.0);
        drag &= !ui.pointer_in(feed) && !ui.pointer_in(friends);
        let active = v.app.page().route == Route::WhatsNew;
        let r = hit(ui, v, "whats-new-feed-button", feed, v.app.online, available("What's New"));
        ui.painter().icon(
            feed.center(),
            16.0,
            if active { Icon::BellFilled } else { Icon::Bell },
            if active && v.app.online { DARK.text } else { ink(&r, false, v.app.online) },
        );
        if (v.local.shell.window.unread || v.app.fresh_releases) && !active {
            let dot = rect(right + 19.0, 19.0, 8.0, 8.0);
            ui.painter().fill(dot, 4.0, crate::theme::ANNOUNCEMENT);
            v.mark(ui, "notification-dot", dot);
        }
        if r.clicked {
            v.local.shell.window.unread = false;
            v.act(if !active {
                Action::Go(Route::WhatsNew.into())
            } else if v.app.history.can_go(-1) {
                Action::Travel(-1)
            } else {
                Action::Go(Route::Home.into())
            });
        }
        panel_button(
            ui,
            v,
            friends,
            "friend-activity-button",
            if v.app.panels.right_panel.open() == Some(RightPanel::FriendActivity) {
                Icon::FriendsFilled
            } else {
                Icon::Friends
            },
            available("Listening activity"),
            RightPanel::FriendActivity,
        );
    }
    drag &= !ui.pointer_in(avatar);
    v.act(Action::Want(Query::Account));
    v.act(Action::Want(Query::Hidden));
    if !matches!(v.app.store.no_taste.view(&()), gravify_state::View::Failed(_)) {
        // After a failure the menus ask again.
        v.act(Action::Want(Query::Taste));
    }
    let user = v.app.store.account.view(&()).ready();
    let r = hit(ui, v, "user-widget-link", avatar, true, user.map_or(t("Profile"), |a| &a.display_name));
    ui.painter().fill(avatar, Corner::Circular(24.0), RAISED.base);
    let face = avatar.shrink(8.0);
    v.mark(ui, "user-widget-avatar", face);
    if let Some(user) = user {
        if user.images.pick(32).is_some() {
            picture(ui, v, face, &user.images, UriKind::User, Shape::Round);
        } else {
            let c = user.display_name.chars().next().or(user.username.chars().next()).unwrap_or('?');
            let initial = v.text(ui, &c.to_uppercase().to_string(), Text::BodyBold);
            let bg = user.color.map_or(DARK.subdued, crate::widgets::solid);
            ui.painter().fill(face, face.width() / 2.0, bg);
            ui.painter().text_centered(face, &initial, DARK.press, 1.0);
        }
    } else {
        ui.painter().icon(face.center(), 24.0, Icon::User, DARK.subdued);
    }
    let unread = if v.app.updates.enabled {
        v.app.updates.unread
    } else {
        v.local.shell.window.notifications.iter().any(|item| item.unread)
    };
    if unread {
        let dot = rect(avatar.max.x - 12., avatar.min.y + 4., 8., 8.);
        ui.painter().fill(dot, 4., crate::theme::ANNOUNCEMENT);
        v.mark(ui, "updates-unread", dot);
    }
    if r.clicked {
        menu::toggle(ui.ctx, v, menu::Kind::User, avatar);
    }
    if !native_frame {
        caption(ui, v, w);
    }
    if !native_frame || lead > 0. {
        window(ui, v, drag);
    }
}

/// Without an account the window can still be moved and closed.
pub(super) fn signed_out(ui: &mut Ui, v: &mut View, area: Rect) {
    let grip = grip(v, area.width(), area.height());
    if !v.local.shell.window.native_frame {
        caption(ui, v, area.width());
    } else if !grip.is_positive() {
        return;
    }
    let drag = ui.pointer_in(grip);
    window(ui, v, drag);
}

/// How far the mouse goes before the window does. Windows has 4 pixels.
const STEP: f32 = 4.;

/// What Windows does with a title bar. `drag` says that the pointer is where nothing else is.
fn window(ui: &mut Ui, v: &mut View, drag: bool) {
    let input = &ui.ctx.input;
    if input.modifiers.alt && input.key(Key::Space) {
        v.window.push(WindowRequest::SystemMenu(vec2(0.0, 64.0)));
    } else if drag && input.secondary_clicked {
        v.window.push(WindowRequest::SystemMenu(input.pointer.unwrap_or_default()));
    } else if drag && input.pressed && input.double_clicked {
        v.window.push(maximize(v));
    } else if drag && input.pressed {
        v.local.shell.window.gripped = true;
    }
    // While Windows moves a window it takes what the mouse does, and the second click of two would not come here. So it
    // begins with the first step. macOS wants to know of the press itself.
    let input = &ui.ctx.input;
    let way = input.pointer.map_or(0., |p| (p - input.press_origin).length());
    let starts = v.local.shell.window.native_frame || input.down && way >= STEP;
    if v.local.shell.window.gripped && (starts || !input.down) {
        v.local.shell.window.gripped = false;
        if starts {
            if !v.local.shell.window.native_frame {
                // The window goes along, so the next press is at the same place in it.
                ui.ctx.input.forget_press();
            }
            v.window.push(WindowRequest::StartDrag);
        }
    }
}
