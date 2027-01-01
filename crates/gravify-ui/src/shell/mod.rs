//! The frame of the window: navigation bar, the three panels, the player bar and what floats above them.
//! Behavior: `docs/spec/global-shell.md`.

pub(crate) mod boundary;
mod library;
mod menu;
mod nav;
pub(crate) mod player;
mod release;
pub(crate) use player::remote;
pub(crate) mod quality;
mod search;
pub(crate) mod slider;
pub(crate) use search::quick_search;

use crate::Icon;
pub use menu::DesktopCommand;
pub(crate) use nav::window_title;
pub use nav::{Update, WindowRequest, WindowState};
pub use release::{Progress, Release};

#[derive(Default)]
pub struct Shell {
    pub window: WindowState,
    /// The host can offer ad feedback without changing the playback stream.
    pub ad_feedback: Option<(gravify_model::Uri, bool)>,
    offline_explained: bool,
    private_explained: bool,
    pub(crate) scroll_home: bool,
    search: search::Search,
    menu: Option<menu::Menu>,
    edit_key: Option<rust_glass::input::Key>,
    before_menu: Option<Id>,
    pub(crate) shortcuts: crate::shortcuts::State,
    quick: Option<search::Search>,
    pub(crate) typing: bool,
    /// This visit of a page leaves the focus on the control that started it.
    pub(crate) keep_focus: bool,
}

impl Shell {
    pub(crate) fn quick_open(&self) -> bool {
        self.quick.is_some()
    }
    pub(crate) fn blocked(&self) -> bool {
        self.quick_open() || self.menu.is_some()
    }
    pub(crate) fn in_search(&self) -> bool {
        self.search.open
    }
    pub(crate) fn open_quick(&mut self, ctx: &mut Context) {
        self.search.open = false;
        self.quick = Some(Default::default());
        ctx.set_focus(None);
        ctx.request_repaint()
    }
    pub(crate) fn focus_search(&mut self) {
        self.search.focus = true;
    }
    pub(crate) fn owns_input(&self) -> bool {
        self.search.open || self.menu.is_some()
    }
}

use crate::theme::{self, enter, radius, Region, DARK, FRAME};
use crate::view::View;
use crate::{pages, panel};
use gravify_state::theme::{Panels, PlayerBar, Sidebar};
use gravify_state::App;
use rust_glass::prelude::*;

pub const NAV: f32 = 64.0;
pub const PLAYER: f32 = 72.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Areas {
    pub nav: Rect,
    pub library: Rect,
    pub main: Rect,
    /// `None` while the right panel is closed.
    pub right: Option<Rect>,
    pub player: Rect,
    /// Around the player and the bar of other devices, when they have a panel of their own.
    pub player_panel: Option<Rect>,
    /// The three panels of the player, where the theme wants them and the window is wide enough.
    pub player_cards: Option<[Rect; 3]>,
}

impl Shell {
    /// Forgets the account. What the host reported about the window stays true.
    pub(crate) fn sign_out(&mut self) {
        let window = WindowState {
            private_session: false,
            unread: false,
            notifications: Default::default(),
            open_menu: false,
            ..std::mem::take(&mut self.window)
        };
        *self = Self { window, ..Self::default() };
    }
}

impl Areas {
    pub fn of(window: Vec2, app: &App) -> Self {
        let gap = app.panels.gap() as f32;
        let style = &app.theme().0.style;
        let nav = rect(0.0, 0.0, window.x, NAV);
        let tall = player::height(style.player);
        let extra = match player::remote(app).is_some() || app.jam.session.is_some() {
            false => 0.,
            true if style.player == PlayerBar::Columns => player::CONNECT + player::APART,
            true => player::CONNECT,
        };
        let foot = rect(gap, window.y - gap - tall - extra, window.x - 2.0 * gap, tall + extra);
        let player_panel = (style.player != PlayerBar::Full).then_some(foot);
        let player = rect(foot.min.x, foot.min.y, foot.width(), tall);
        let top = nav.max.y;
        let height = (player.min.y - gap - top).max(0.0);
        let library = rect(gap, top, app.panels.left_width() as f32, height);
        let right = app.panels.right_panel.open().map(|_| {
            let width = app.panels.right_width() as f32;
            rect(window.x - gap - width, top, width, height)
        });
        // The strip of the closed panel stands inside the outer gutter, as in Panels::main_width.
        let end = right.map_or(window.x - gap - app.panels.closed_width() as f32, |r| r.min.x - gap);
        // Beside the library over the whole window nothing is left of the main view.
        let start = (library.max.x + gap).min(end);
        let main = rect(start, top, (end - start).max(0.0), height);
        let player_cards = (style.player == PlayerBar::Columns)
            .then(|| player::cards(app, player, library.width(), right.map(|r| r.width()), gap))
            .flatten();
        Self { nav, library, main, right, player, player_panel, player_cards }
    }
}

pub fn draw(ctx: &mut Context, v: &mut View) {
    let areas = Areas::of(ctx.screen.size(), v.app);
    crate::extensions::stage::watch(ctx, v, areas.player_panel.unwrap_or(areas.player));
    let screen = ctx.screen;
    let gap = v.app.panels.gap() as f32;
    v.local.look.backdrop.window(&mut ctx.background(), screen, *FRAME);
    // In full screen the song is behind all that is left of the window, so that has to be drawn above it.
    let fills = v.local.cinema.fills();
    let order = if fills { Order::Window } else { Order::Content };

    if v.app.dialog.is_none() && v.local.shell.menu.is_none() && !v.local.shell.search.open && v.local.menu.is_none() {
        v.local.extensions.shortcuts(ctx);
    }
    let modifiers = ctx.input.modifiers;
    if let Some(key) = v.local.shell.edit_key.take() {
        let ctrl = key != rust_glass::input::Key::Delete;
        ctx.input.modifiers = rust_glass::input::Modifiers { ctrl, command: ctrl, ..Default::default() };
        ctx.input.push_key(key, ctx.input.modifiers);
    }
    let keys = menu::keys(ctx, v);
    if !v.local.cinema.fullscreen() {
        let _window = enter(Region::Window);
        region(ctx, "nav", areas.nav, |ui| {
            boundary::skip(ui, v);
            nav::draw(ui, v, areas.nav)
        });
    }
    let edit_expanded = v.app.panels.right_panel.open() == Some(gravify_state::RightPanel::EditTransition)
        && v.local.edit_transition.expanded
        && !v.local.cinema.covers();
    if !v.local.cinema.covers() {
        {
            let _side = enter(Region::Side);
            let mut ground = areas.library;
            let style = v.app.theme().0.style.sidebar;
            if style == Sidebar::Edge {
                // Its left corners are outside of the window.
                ground.min.x = -*radius::PANEL;
            }
            surface(
                ctx,
                v,
                Order::Content,
                "library",
                areas.library,
                (style != Sidebar::Open).then_some(ground),
                *radius::PANEL,
                |ui, v| {
                    v.mark(ui, "left-sidebar", areas.library);
                    library::draw(ui, v);
                },
            );
        }
        if !v.app.panels.library_fullscreen && !edit_expanded && areas.main.is_positive() {
            boundary::divider(
                ctx,
                v,
                handle(rect(areas.library.max.x, areas.library.min.y, gap, areas.library.height())),
                true,
            );
            surface(ctx, v, Order::Content, "main", areas.main, Some(areas.main), *radius::PANEL, |ui, v| {
                v.mark(ui, "main-view", areas.main);
                if ui.ctx.has_focus(Id::new("main")) {
                    ui.focusable(Id::new("main"));
                    v.mark(ui, "main-focused", areas.main);
                }
                crate::flight::page(ui, v, areas.main, pages::draw);
            });
        }
    }
    if let Some(mut right) = areas.right {
        if v.local.cinema.fullscreen() {
            right.min.y = gap;
        }
        if edit_expanded && areas.main.is_positive() {
            right = rect(areas.main.min.x, right.min.y, right.max.x - areas.main.min.x, right.height());
        }
        if !v.local.cinema.covers() || v.app.panels.right_panel.open() != Some(gravify_state::RightPanel::NowPlaying) {
            if !edit_expanded {
                boundary::divider(ctx, v, handle(rect(right.min.x - gap, right.min.y, gap, right.height())), false);
            }
            // The queue and the devices fill their column to the corners, unlike the other panels.
            let corner = match v.app.panels.right_panel.open() {
                Some(gravify_state::RightPanel::Queue | gravify_state::RightPanel::Devices) if theme::is_original() => {
                    0.
                }
                _ => *radius::PANEL,
            };
            // Beside the song it is as dark as the player.
            let _right = fills.then(|| enter(Region::Media));
            surface(ctx, v, order, "right", right, Some(right), corner, |ui, v| {
                v.mark(ui, "right-sidebar", right);
                if ui.ctx.has_focus(Id::new("right")) {
                    ui.focusable(Id::new("right"));
                    v.mark(ui, "right-focused", right);
                }
                let id = Id::new("right panel");
                crate::touch::swap(ui, id, id, vec2(24., 0.), |ui| panel::draw(ui, v));
            });
        }
    } else if v.app.panels.strip()
        && !v.local.cinema.covers()
        && (v.app.player.playing.is_some() || areas.player_cards.is_some())
    {
        let strip = rect(areas.main.max.x, areas.main.min.y, screen.max.x - areas.main.max.x, areas.main.height());
        region(ctx, "npv-strip", strip, |ui| panel::peek(ui, v, strip));
    }
    if areas.right.is_none() {
        crate::touch::empty(ctx, Id::new("right panel"));
    }
    {
        // On the colors of a cover text is white, in a light scheme too. The miniplayer does the same.
        let _player = enter(if fills { Region::Media } else { Region::Player });
        let shown = v.local.stage.shown.player;
        region_in(ctx, order, "player", areas.player, |ui| {
            let hidden = crate::extensions::stage::fade_in(ui, shown);
            // In the layer of the player: one of its own could come to lie above it.
            let corner = player::corner(v);
            let one = areas.player_panel.as_ref().map(std::slice::from_ref);
            let grounds = areas.player_cards.as_ref().map(|c| &c[..]).or(one).unwrap_or_default();
            if fills && shown > 0. {
                let plain = crate::fullscreen::has_room(v) && !crate::singing::place::has_picture(v);
                glass(ui, grounds, areas.player, corner, plain);
            } else if !fills {
                grounds.iter().filter(|g| g.is_positive()).for_each(|g| panel_ground(ui, v, *g, corner));
            }
            v.local.tips_over = Some(areas.player_panel.unwrap_or(areas.player).min.y);
            player::draw(ui, v, areas.player, areas.player_cards);
            v.local.tips_over = None;
            hidden.back(ui);
        });
        if shown > 0. {
            player::connect(ctx, v, order, areas.player);
        }
    }
    menu::draw(ctx, v, keys);
    crate::panel::edit_transition::popup(ctx, v);
    let open = menu::updates_open(v);
    if open != v.app.updates.open {
        v.act(gravify_state::Action::UpdatesOpen(open));
    }
    ctx.input.modifiers = modifiers;
}

/// Without an account there is nothing but the way to sign in.
pub fn signed_out(ctx: &mut Context, v: &mut View) {
    let screen = ctx.screen;
    ctx.background().fill(screen, 0.0, *FRAME);
    region(ctx, "login", screen, |ui| pages::sign_in::draw(ui, v, screen));
    let _window = enter(Region::Window);
    let bar = rect(0.0, 0.0, screen.width(), NAV);
    region(ctx, "nav", bar, |ui| nav::signed_out(ui, v, bar));
}

/// [`region`] at another height.
fn region_in<R>(ctx: &mut Context, order: Order, id: &'static str, area: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    region(ctx, id, area, |ui| {
        ui.ctx.layer(Id::new(("region", Id::new(id).0)), order);
        f(ui)
    })
}

/// Where the pointer takes the edge between two panels. Panels that nearly touch still leave some room for it.
fn handle(gap: Rect) -> Rect {
    gap.expand2(vec2((3. - gap.width() / 2.).max(0.), 0.))
}

/// The ground of a panel, with what the theme puts around it.
fn panel_ground(ui: &mut Ui, v: &View, area: Rect, corner: f32) {
    let clip = ui.clip;
    if theme::panels() == Panels::Floating {
        ui.clip = ui.ctx.screen;
        ui.painter().shadow(area.translate(vec2(0., 3.)), corner.max(8.), 18., *theme::SHADOW);
    }
    ui.clip = area;
    v.ground(ui, area, corner, 1.);
    ui.clip = clip;
}

/// What the player stands on over the song in full screen. It lets the colors through as far as text stays readable, and
/// a picture less.
fn glass(ui: &mut Ui, panels: &[Rect], bar: Rect, corner: f32, room: bool) {
    let color = DARK.base.alpha(if room { theme::ON_ROOM } else { theme::ON_PICTURE });
    let clip = std::mem::replace(&mut ui.clip, ui.ctx.screen);
    for panel in panels.iter().filter(|panel| panel.is_positive()) {
        ui.painter().fill(*panel, corner, color);
    }
    if panels.is_empty() {
        // Without a panel it gets darker towards the edge of the window.
        let screen = ui.ctx.screen;
        let above = rect(0., bar.min.y - 40., screen.width(), 40.);
        ui.painter().gradient(above, 0., color.alpha(0.), color, vec2(0., 1.));
        ui.painter().fill(rect(0., bar.min.y, screen.width(), screen.max.y - bar.min.y), 0., color);
    }
    ui.clip = clip;
}

/// One of the round cornered panels. What is drawn in it is cut off at its corners.
#[allow(clippy::too_many_arguments)]
fn surface(
    ctx: &mut Context,
    v: &mut View,
    order: Order,
    id: &'static str,
    area: Rect,
    ground: Option<Rect>,
    corner: f32,
    f: impl FnOnce(&mut Ui, &mut View),
) {
    if !area.is_positive() {
        return;
    }
    region_in(ctx, order, id, area, |ui| {
        if let Some(ground) = ground {
            panel_ground(ui, v, ground, corner);
        }
        let area = ground.unwrap_or(area);
        let corner = Corner::Circular(corner);
        let before = ui.mask;
        ui.mask = ui.painter().add_mask(area, corner, false, Default::default());
        f(ui, v);
        ui.mask = before;
        if theme::panels() == Panels::Outlined && ground.is_some() {
            ui.painter().stroke(area, corner, 1., DARK.line);
        }
    });
}

fn grow(ui: &mut Ui, r: &Response) -> f32 {
    crate::touch::give(ui.ctx, r.id, crate::touch::size(r))
}

pub(crate) fn ink(r: &Response, on: bool, enabled: bool) -> Color {
    if !enabled {
        DARK.subdued.alpha(crate::theme::DISABLED)
    } else if on {
        *crate::theme::shell::ACTIVE
    } else if r.held {
        DARK.text.alpha(crate::theme::PRESSED)
    } else if r.hovered {
        DARK.text
    } else {
        DARK.subdued
    }
}

pub(crate) fn hit(ui: &mut Ui, v: &mut View, name: &'static str, area: Rect, enabled: bool, tip: &str) -> Response {
    use rust_glass::context::Cursor;
    let id = ui.make_id(name);
    if enabled {
        ui.focusable(id);
    }
    let mut r = ui.interact(id, area, if enabled { Sense::Click } else { Sense::Hover });
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
        node.disabled = !enabled;
    }
    if r.hovered {
        ui.ctx.cursor = if enabled { Cursor::Pointer } else { Cursor::NotAllowed };
    }
    r.clicked &= enabled;
    v.mark(ui, name, area);
    if !tip.is_empty() {
        v.tip(ui, &r, tip);
    }
    if enabled {
        ui.focus_ring(id, area, 4.0);
    }
    r
}

fn panel_button(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    name: &'static str,
    icon: Icon,
    tip: &str,
    panel: gravify_state::RightPanel,
) {
    use gravify_state::RightPanel;
    let right = &v.app.panels.right_panel;
    let on = right.open() == Some(panel);
    let possible = match panel {
        RightPanel::FriendActivity => v.app.online,
        RightPanel::NowPlaying => on || v.app.player.playing.is_some(),
        _ => true,
    };
    let enabled = !right.is_locked() && possible;
    let r = hit(ui, v, name, area, enabled, tip);
    let size = 16.0 * grow(ui, &r);
    ui.painter().icon(area.center(), size, icon, ink(&r, on, enabled));
    if on {
        dot(ui, area);
    }
    if r.clicked {
        v.act(gravify_state::Action::RightButton { panel, same_subject: true });
        if on && panel == gravify_state::RightPanel::FriendActivity {
            ui.ctx.focus_with_keys(r.id);
        } else {
            ui.ctx.set_focus(Some(if on { r.id } else { Id::new("right") }));
        }
    }
}

pub(crate) fn dot(ui: &mut Ui, area: Rect) {
    ui.painter().fill(
        rect(area.center().x - 2.0, area.max.y - 4.0, 4.0, 4.0),
        Corner::Circular(2.0),
        *crate::theme::shell::ACTIVE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_state::{RightPanel, SavedPanels};

    #[test]
    fn paired_pages_keep_forty_pixels_for_the_collapsed_panel() {
        for (width, height, left, expected) in [(800, 600, 320, 416), (1440, 900, 420, 956), (1920, 1080, 420, 1436)] {
            let saved = SavedPanels { left_default: Some(left), ..Default::default() };
            let app = App::new(width, &saved);
            let a = Areas::of(vec2(width as f32, height as f32), &app);
            assert_eq!(a.main.width(), expected as f32);
            assert_eq!(a.main.max.x, width as f32 - 48.);
        }
    }

    #[test]
    fn the_panels_fill_the_window() {
        let saved = SavedPanels { left_default: Some(280), right_width: Some(280), ..Default::default() };
        let mut app = App::new(1440, &saved);
        let closed = Areas::of(vec2(1440.0, 900.0), &app);
        assert_eq!(closed.library, rect(8.0, 64.0, 280.0, 748.0));
        assert_eq!(closed.main, rect(296.0, 64.0, 1096.0, 748.0));
        assert_eq!(closed.main.width() as i32, app.panels.main_width());
        assert_eq!(closed.player, rect(8.0, 820.0, 1424.0, 72.0));
        app.panels.with_right(|r| r.button(RightPanel::Queue, true));
        let open = Areas::of(vec2(1440.0, 900.0), &app);
        assert_eq!(open.right, Some(rect(1152.0, 64.0, 280.0, 748.0)));
        assert_eq!((open.main.max.x, open.main.width() as i32), (1144.0, app.panels.main_width()));
        app.panels.set_strip(false);
        assert_eq!(Areas::of(vec2(1440.0, 900.0), &app), open);
        app.panels.with_right(|r| r.button(RightPanel::Queue, true));
        let whole = Areas::of(vec2(1440.0, 900.0), &app);
        assert_eq!((whole.main.max.x, whole.main.width() as i32), (1432.0, app.panels.main_width()));
    }
}
