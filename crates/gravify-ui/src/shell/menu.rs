//! Application menu, profile and player choices. Host-only commands leave in Todo.
use super::{player, WindowRequest};
use crate::Icon;
use crate::{
    theme::{radius, Text, DARK, ELEVATED, TINTED},
    widgets::{
        self,
        menu::placement::Crossing,
        popup::{give_back, opener},
    },
    words::{put, t, told},
    View,
};
use gravify_state::{app::Phase, dialogs::SleepTimer, Action, Change, Command, Repeat, RightPanel, Route, Shuffle};
use rust_glass::{input::Key, prelude::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopCommand {
    NewPlaylist,
    NewFolder,
    PrivateSession,
    Offline,
    LogOut,
    Exit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    Filter,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    Help,
    Community,
    Account,
    Licenses,
    ReportIssue,
    HardwareAcceleration,
    Reload,
    ResetApp,
    About,
    Update,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Application,
    File,
    Edit,
    View,
    Playback,
    Help,
    Troubleshooting,
    User,
    Speed,
    Sleep,
    Shuffle,
}

pub(super) struct Menu {
    kind: Kind,
    anchor: Rect,
    /// The highlighted row. A menu opened with the mouse starts without one.
    selected: Option<usize>,
    reveal: bool,
    /// What had the focus, to give it back when Tab closes the menu.
    behind: Option<Id>,
    /// The button that opened it, which gets the focus back.
    opener: Option<Id>,
    parent: Option<Box<Menu>>,
    /// The pointer on its way from `anchor` into this menu.
    crossing: Crossing,
}

impl Menu {
    fn root(&self) -> &Menu {
        self.parent.as_ref().map_or(self, |p| p.root())
    }
}

/// The only stop of Tab while a menu is open. Reaching it closes the menu.
const TAB: &str = "shell-menu-tab";

/// The keys of this frame that belong to the open menu.
#[derive(Default)]
pub(super) struct Keys {
    back: bool,
    close: bool,
    tab: bool,
    by: isize,
    enter: bool,
    right: bool,
}

/// Takes the keys before anything else is drawn. The button that opened the menu still has the focus and would act on
/// them, and a menu that opens in this frame must not see the key that opened it.
pub(super) fn keys(ctx: &mut Context, v: &View) -> Keys {
    let tab = ctx.has_focus(Id::new(TAB));
    let input = &mut ctx.input;
    if v.local.shell.menu.is_none() || input.modifiers.alt {
        return Keys::default();
    }
    if v.local.shell.search.open {
        return Keys { close: true, ..Keys::default() };
    }
    Keys {
        back: input.take_key(Key::Escape) | input.take_key(Key::Left),
        close: false,
        tab,
        by: isize::from(input.take_key(Key::Down)) - isize::from(input.take_key(Key::Up)),
        enter: input.take_key(Key::Enter) | input.take_key(Key::Space),
        right: input.take_key(Key::Right),
    }
}

pub(super) fn toggle(ctx: &Context, v: &mut View, kind: Kind, anchor: Rect) {
    if v.local.shell.menu.take().is_some_and(|m| m.root().kind == kind) {
        return;
    }
    let selected = match kind {
        Kind::Speed => Some((v.app.player.speed.get() * 10.0).round().clamp(5.0, 35.0) as usize - 5),
        Kind::Shuffle => Some(usize::from(v.app.player.shuffle.get() == Shuffle::Smart)),
        _ => None,
    };
    // The application menu is a native one in the desktop client and leaves the focus where it was.
    let opener = if kind == Kind::Application { None } else { opener(ctx) };
    v.local.shell.menu = Some(Menu {
        kind,
        anchor,
        selected,
        reveal: true,
        behind: None,
        opener,
        parent: None,
        crossing: Crossing::default(),
    });
}

enum Task {
    Host(DesktopCommand),
    Act(Action),
    Sub(Kind),
    Show(Surface),
    Search,
    Line,
}
/// What has a button in the player bar, which can be hidden, and no key.
#[derive(Clone, Copy)]
enum Surface {
    Lyrics,
    Miniplayer,
    FullScreen,
}
struct Row {
    label: String,
    task: Task,
    checked: bool,
    enabled: bool,
}
impl Row {
    fn new(label: &'static str, task: Task) -> Self {
        Self { label: t(label).into(), task, checked: false, enabled: true }
    }
    fn check(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }
    fn allow(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
}
fn rows(v: &View, k: Kind) -> Vec<Row> {
    use DesktopCommand::*;
    use Task::*;
    let host = |label, c| Row::new(label, Host(c));
    let sub = |label, c| Row::new(label, Sub(c));
    let act = |label, c| Row::new(label, Act(c));
    let line = || Row::new("", Line).allow(false);
    let settings = |label| act(label, Action::Go(Route::Settings.into()));
    let p = &v.app.player;
    let w = &v.local.shell.window;
    let ready = v.app.phase == Phase::Ready;
    let mut list = Vec::new();
    match k {
        Kind::Application => {
            list.extend([sub("File", Kind::File), sub("Edit", Kind::Edit), sub("View", Kind::View)]);
            if ready {
                list.push(sub("Playback", Kind::Playback));
            }
            list.push(sub("Help", Kind::Help));
        }
        Kind::File => {
            if ready {
                list.extend([
                    host("New Playlist", NewPlaylist),
                    host("New Playlist Folder", NewFolder),
                    line(),
                    host("Private Session", PrivateSession).check(v.app.settings.private_session || w.private_session),
                ]);
                if w.offline_available {
                    list.push(host("Offline Mode", Offline).check(w.offline_mode));
                }
                list.extend([line(), host("Log Out", LogOut), line()]);
            }
            list.push(host("Exit", Exit));
        }
        Kind::Edit => {
            list.extend([
                host("Undo", Undo),
                host("Redo", Redo),
                line(),
                host("Cut", Cut),
                host("Copy", Copy),
                host("Paste", Paste),
                host("Delete", Delete),
            ]);
            if ready {
                list.extend([
                    line(),
                    host("Select All", SelectAll),
                    line(),
                    Row::new("Search", Search),
                    host("Filter", Filter).allow(matches!(v.app.page().route, Route::Playlist(_) | Route::LikedSongs)),
                    line(),
                    settings("Preferences..."),
                ]);
            }
        }
        Kind::View => {
            if ready {
                let show = |label, what| Row::new(label, Show(what));
                let lyrics = player::lyrics_shown(v);
                let view = RightPanel::NowPlaying;
                let open = v.app.panels.right_panel.open() == Some(view);
                list.extend([
                    show("Lyrics", Surface::Lyrics).check(lyrics).allow(lyrics || player::has_lyrics(v)),
                    act("Now playing view", Action::RightButton { panel: view, same_subject: true })
                        .check(open)
                        .allow((open || p.playing.is_some()) && !v.app.panels.right_panel.is_locked()),
                ]);
                if v.app.settings_info.capabilities.miniplayer {
                    list.push(show("Miniplayer", Surface::Miniplayer).check(w.miniplayer).allow(p.has_context()));
                }
                let full = v.local.cinema.fullscreen();
                list.extend([
                    show("Full screen", Surface::FullScreen).check(full).allow(full || p.has_context()),
                    line(),
                ]);
            }
            list.extend([host("Zoom In", ZoomIn), host("Zoom Out", ZoomOut), host("Reset Zoom", ResetZoom)]);
        }
        Kind::Playback => {
            let a = p.allowed;
            let playing = p.is_playing.get();
            let vol = p.volume.get();
            let seek =
                if p.playing.as_ref().is_some_and(|p| matches!(p.item, gravify_model::PlaylistItemContent::Episode(_)))
                {
                    15000
                } else {
                    5000
                };
            list.extend([
                act(if playing { "Pause" } else { "Play" }, Action::TogglePlay)
                    .allow(p.has_context() && if playing { a.pause } else { a.resume }),
                line(),
                act("Next", Action::Player(Command::Next)).allow(a.next),
                act("Previous", Action::Player(Command::Previous)).allow(p.can_go_back()),
                act("Seek Forward", Action::SeekBy(seek)).allow(a.seek),
                act("Seek Backward", Action::SeekBy(-seek)).allow(a.seek),
                line(),
                act(
                    "Shuffle",
                    Action::SetShuffle(if p.shuffle.get() == Shuffle::Off { Shuffle::On } else { Shuffle::Off }),
                )
                .check(p.shuffle.get() != Shuffle::Off)
                .allow(a.shuffle),
                act("Repeat", Action::CycleRepeat)
                    .check(p.repeat.get() != Repeat::Off)
                    .allow(p.next_repeat().is_some()),
                line(),
                act("Volume Up", Action::WheelVolume(120.0)).allow(vol.is_some()),
                act("Volume Down", Action::WheelVolume(-120.0)).allow(vol.is_some()),
            ]);
        }
        Kind::Help => {
            list.extend([host("Spotify Help", Help), host("Spotify Community", Community)]);
            if ready {
                list.extend([host("Your Account", Account), line(), host("Third-party Software", Licenses)]);
            }
            list.extend([line(), sub("Troubleshooting", Kind::Troubleshooting), line(), host("About gravify", About)]);
        }
        Kind::Troubleshooting => {
            if ready {
                list.extend([host("Report Issue...", ReportIssue), line()]);
            }
            if v.app.settings_info.capabilities.hardware_acceleration {
                list.push(host(
                    if v.app.settings_info.active_hardware.unwrap_or(true) {
                        "Disable Hardware Acceleration and Restart"
                    } else {
                        "Enable Hardware Acceleration and Restart"
                    },
                    HardwareAcceleration,
                ));
            }
            list.extend([host("Reload", Reload), host("Reset App Data and Restart", ResetApp)]);
        }
        Kind::User => {
            list.push(host("Account", Account));
            if let Some(a) = v.app.store.account.view(&()).ready() {
                list.push(act("Profile", Action::Open(a.uri.clone())));
            }
            list.extend([
                act("Recents", Action::Go(Route::Recents.into())),
                host("Support", Help),
                host("Private session", PrivateSession).check(v.app.settings.private_session || w.private_session),
                settings("Settings"),
                act("Themes", Action::Go(Route::Themes.into())),
                act("Extensions", Action::Go(Route::Extensions.into())),
            ]);
            if v.app.has(gravify_state::BuiltIn::Numbers) {
                list.push(act("Listening numbers", Action::Go(Route::Numbers.into())));
            }
            if w.update_available {
                list.push(host(v.local.shell.window.release.label(), Update));
            }
            list.push(host("Log out", LogOut));
        }
        Kind::Speed => {
            for n in 5..=35 {
                let speed = n as f32 / 10.0;
                let mut row =
                    act("", Action::Player(Command::SetSpeed(speed))).check((p.speed.get() - speed).abs() < 0.001);
                row.label = put("{0}x", &crate::words::fraction(&speed.to_string()));
                list.push(row);
            }
        }
        Kind::Sleep => {
            let options = v.app.timer.unwrap_or_default();
            let timer = |label, value| act(label, Action::Do(Change::Timer(value)));
            for n in [5, 10, 15, 30, 45, 60] {
                let mut row = timer("", SleepTimer::Minutes(n)).allow(options.duration);
                row.label = put("{0} min", &n.to_string());
                list.push(row);
            }
            let chapter = p.playing.as_ref().is_some_and(|s| matches!(&s.item,gravify_model::PlaylistItemContent::Episode(e) if e.is_chapter || e.uri.kind()==gravify_model::UriKind::Chapter));
            let song = p.playing.as_ref().is_some_and(|s| s.item.uri().kind() == gravify_model::UriKind::Track);
            let end = match (chapter, song) {
                (true, _) => "End of chapter",
                (_, true) => "End of song",
                _ => "End of episode",
            };
            list.push(timer(end, SleepTimer::EndOfItem).allow(options.end));
            if options.active {
                list.push(timer("Turn off timer", SleepTimer::Off).allow(options.clear));
            }
        }
        Kind::Shuffle => {
            for (label, mode) in [("Shuffle", Shuffle::On), ("Smart Shuffle", Shuffle::Smart)] {
                if mode == Shuffle::Smart && !v.app.can_smart_shuffle() {
                    continue;
                }
                let on = p.shuffle.get() == mode;
                list.push(act(label, Action::SetShuffle(if on { Shuffle::Off } else { mode })).check(on));
            }
        }
    }
    list
}

fn bounds(m: &Menu, screen: Rect, n: usize) -> Rect {
    let a = m.anchor;
    let w = match m.kind {
        Kind::User => 336.0,
        Kind::Playback | Kind::File => 280.,
        Kind::Speed => 144.0,
        Kind::Troubleshooting => 344.0,
        _ => 240.0,
    };
    let rows = n as f32 * 32.0;
    let height = match m.kind {
        Kind::User => (rows + 47.0 + (screen.height() * 0.25).min(256.0)).min(screen.height() - 72.0),
        Kind::Speed => (rows + 16.0).min(336.0),
        _ => (rows + 16.0).min(screen.height() - 8.0),
    };
    let (x, y) = match m.kind {
        Kind::Application => (a.min.x, a.max.y),
        Kind::User => (a.max.x - w, 64.0),
        Kind::Speed | Kind::Sleep | Kind::Shuffle => (a.min.x, a.min.y - height - 8.0),
        _ => (if a.max.x + w > screen.max.x { a.min.x - w } else { a.max.x }, a.min.y - 8.0),
    };
    rect(x, y, w, height).clamp_inside(screen.shrink(4.0))
}

/// Returns whether one of the updates was opened.
fn feed(ui: &mut Ui, v: &mut View, area: Rect) -> bool {
    ui.painter().fill(rect(area.min.x + 8.0, area.min.y + 8.0, area.width() - 16.0, 1.0), 0.0, TINTED.base);
    let items = v.local.shell.window.notifications.clone();
    let area = rect(area.min.x, area.min.y + 63.0, area.width(), (area.height() - 63.0).max(0.0));
    if !area.is_positive() {
        return false;
    }
    if v.app.updates.enabled {
        if let Some(opened) = crate::pages::notifications::draw(ui, v, area) {
            return opened;
        }
    }
    crate::pages::notifications::head(ui, v, area.min - vec2(0., crate::pages::notifications::HEAD));
    if items.is_empty() || v.app.updates.enabled {
        v.mark(ui, "updates-empty", area);
        let title = v.text(ui, t("You're all caught up"), Text::SmallBold);
        let text = v.wrapped(
            ui,
            t("Watch this space for news on your followers, playlists, events and more."),
            Text::Small,
            area.width() - 32.0,
            3,
        );
        ui.painter().text_centered(area.translate(vec2(0.0, -text.size.y * 0.5 - 4.0)), &title, DARK.text, 1.0);
        ui.painter().text_centered(area.translate(vec2(0.0, title.size.y * 0.5 + 4.0)), &text, DARK.subdued, 1.0);
        return false;
    }
    let mut opened = None;
    ui.in_rect("notifications", area, |ui| {
        ui.spacing = 0.0;
        ScrollArea::new().id("feed").show_rows(ui, 64.0, items.len(), |ui, range| {
            for i in range {
                let row = ui.allocate(vec2(area.width(), 64.0));
                let update = &items[i];
                let item = &update.item;
                let id = ui.make_id(i);
                ui.focusable(id);
                let r = ui.interact(id, row, Sense::Click);
                v.mark(ui, "user-update", row);
                ui.focus_ring(id, row, *radius::BASE);
                if r.hovered {
                    ui.painter().fill(row, 4.0, TINTED.base);
                }
                widgets::picture(
                    ui,
                    v,
                    rect(row.min.x + 12.0, row.min.y + 8.0, 48.0, 48.0),
                    &item.images,
                    item.kind,
                    widgets::Shape::Square(*radius::BASE),
                );
                let mut end = row.max.x - 12.;
                if update.unread {
                    let dot = rect(end - 8., row.center().y - 4., 8., 8.);
                    ui.painter().fill(dot, 4., crate::theme::ANNOUNCEMENT);
                    v.mark(ui, "user-update-unread", dot);
                    end -= 16.;
                }
                let age = if update.age.is_empty() {
                    String::new()
                } else {
                    put(" • {0}", &told(&update.age).replace(char::is_whitespace, ""))
                };
                let age = v.fit(ui, &age, Text::Small, 72.);
                let text = v.fit(ui, &item.title, Text::Small, (end - row.min.x - 72. - age.size.x).max(1.));
                let at = vec2(row.min.x + 72., row.center().y - text.size.y / 2.);
                ui.painter().text(at, &text, DARK.text);
                if !update.age.is_empty() {
                    let at = at + vec2(text.size.x, 0.);
                    ui.painter().text(at, &age, DARK.subdued);
                    v.mark(ui, "user-update-time", Rect::from_min_size(at, age.size));
                }
                if r.clicked {
                    v.act(Action::Open(item.uri.clone()));
                    opened = Some(i);
                }
            }
        });
    });
    drop(items);
    if let Some(i) = opened {
        std::sync::Arc::make_mut(&mut v.local.shell.window.notifications)[i].unread = false;
    }
    opened.is_some()
}

fn hint(task: &Task) -> Option<&'static str> {
    use DesktopCommand::*;
    use Task::*;
    Some(match task {
        Host(NewPlaylist) => "Ctrl+N",
        Host(NewFolder) => "Ctrl+Shift+N",
        Host(LogOut) => "Ctrl+Shift+W",
        Host(Exit) => "Ctrl+Shift+Q",
        Host(Undo) => "Ctrl+Z",
        Host(Redo) => "Ctrl+Y",
        Host(Cut) => "Ctrl+X",
        Host(Copy) => "Ctrl+C",
        Host(Paste) => "Ctrl+V",
        Host(Delete) => "Delete",
        Host(SelectAll) => "Ctrl+A",
        Search => "Ctrl+L",
        Host(Filter) => "Ctrl+F",
        Act(Action::Go(l)) if l.route == Route::Settings => "Ctrl+P",
        Host(ZoomIn) => "Ctrl++",
        Host(ZoomOut) => "Ctrl+-",
        Host(ResetZoom) => "Ctrl+0",
        Act(Action::TogglePlay) => "Space",
        Act(Action::Player(Command::Next)) => "Ctrl+Right",
        Act(Action::Player(Command::Previous)) => "Ctrl+Left",
        Act(Action::SeekBy(ms)) => {
            if *ms > 0 {
                "Shift+Right"
            } else {
                "Shift+Left"
            }
        }
        Act(Action::SetShuffle(_)) => "Ctrl+S",
        Act(Action::CycleRepeat) => "Ctrl+R",
        Act(Action::RightButton { panel: RightPanel::NowPlaying, .. }) => "Alt+Shift+R",
        Act(Action::WheelVolume(by)) => {
            if *by > 0. {
                "Ctrl+Up"
            } else {
                "Ctrl+Down"
            }
        }
        Host(Help) => "F1",
        _ => return None,
    })
}

fn list(
    ctx: &mut Context,
    v: &mut View,
    m: &mut Menu,
    entries: &[Row],
    area: Rect,
    keys: widgets::ChoiceKeys,
) -> Option<(usize, Rect)> {
    let id = Id::new(("shell-menu", m.kind));
    let ui = &mut widgets::popover(ctx, id, area, ELEVATED.base);
    let profile = m.kind == Kind::User;
    v.mark(ui, if profile { "user-widget-menu" } else { "shell-menu" }, area);
    let inner = area.shrink(8.0);
    let h = (entries.len() as f32 * 32.0).min(inner.height());
    let mut choices = widgets::Choices { selected: m.selected, reveal: m.reveal };
    let clicked = choices.draw(ui, v, rect(inner.min.x, inner.min.y, inner.width(), h), entries.len(), keys, |i| {
        let entry = &entries[i];
        let trailing = match entry.task {
            Task::Line => return None,
            Task::Sub(_) => Some(Icon::ChevronRight),
            Task::Host(DesktopCommand::Account | DesktopCommand::Help) if profile => Some(Icon::ExternalLink),
            _ => None,
        };
        Some(widgets::Choice {
            label: &entry.label,
            note: None,
            shortcut: if m.root().kind == Kind::Application { hint(&entry.task) } else { None },
            checked: entry.checked,
            disabled: !entry.enabled,
            trailing,
            mark: (profile && matches!(entry.task, Task::Host(DesktopCommand::LogOut)))
                .then_some("user-widget-dropdown-logout"),
        })
    });
    m.selected = choices.selected;
    m.reveal = choices.reveal;
    clicked
}

fn ancestors(ctx: &mut Context, v: &mut View, m: &mut Menu) {
    if let Some(parent) = m.parent.as_mut() {
        ancestors(ctx, v, parent);
        let entries = rows(v, parent.kind);
        let area = bounds(parent, ctx.screen, entries.len());
        list(ctx, v, parent, &entries, area, widgets::ChoiceKeys { still: true, ..Default::default() });
    }
}

/// Another row than the one whose menu is open, if the pointer has gone there: how many menus that closes, which row it
/// is and where.
fn other_row(ctx: &mut Context, v: &View, m: &mut Menu) -> Option<(usize, usize, Rect)> {
    let p = ctx.input.pointer?;
    let mut levels = 0;
    let mut open = m;
    // A pointer that only lies there takes nothing from the keyboard.
    let mut moves = ctx.input.delta.length() > 0. || ctx.input.pressed;
    loop {
        let area = bounds(open, ctx.screen, rows(v, open.kind).len());
        let left = open.crossing.left(p, open.anchor, area, ctx.time).filter(|_| !ctx.input.pressed);
        if let Some(left) = left {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        moves |= open.crossing.begun();
        // A menu lies over the edge of the one before it.
        if area.contains(p) {
            return None;
        }
        let anchor = open.anchor;
        open = open.parent.as_deref_mut()?;
        levels += 1;
        let entries = rows(v, open.kind);
        let inner = bounds(open, ctx.screen, entries.len()).shrink(8.);
        if anchor.contains(p) || left.is_some() {
            return None;
        }
        if inner.contains(p) {
            let i = ((p.y - inner.min.y) / 32.) as usize;
            let row = rect(inner.min.x, inner.min.y + i as f32 * 32., inner.width(), 32.);
            return entries.get(i).filter(|e| moves && !matches!(e.task, Task::Line)).map(|_| (levels, i, row));
        }
    }
}

pub(super) fn updates_open(v: &View) -> bool {
    v.local.shell.menu.as_ref().is_some_and(|menu| menu.kind == Kind::User)
}

pub(super) fn draw(ctx: &mut Context, v: &mut View, keys: Keys) {
    let Some(mut m) = v.local.shell.menu.take() else { return };
    if keys.close || keys.tab {
        if keys.tab {
            ctx.set_focus(m.behind.or(m.root().opener));
        }
        ctx.request_repaint();
        return;
    }
    if keys.back {
        if m.parent.is_none() {
            give_back(ctx, m.opener, true);
        }
        v.local.shell.menu = m.parent.map(|p| *p);
        ctx.request_repaint();
        return;
    }
    let other = other_row(ctx, v, &mut m);
    if let Some((levels, i, _)) = other {
        for _ in 0..levels {
            m = *m.parent.take().unwrap();
        }
        m.selected = rows(v, m.kind)[i].enabled.then_some(i);
    }
    let entries = rows(v, m.kind);
    // Its menu opens although the pointer may stand still by now.
    let other = other.map(|(_, i, row)| (i, row)).filter(|(i, _)| matches!(entries[*i].task, Task::Sub(_)));
    let area = bounds(&m, ctx.screen, entries.len());
    if ctx.pressed_outside(area) && ctx.pressed_outside(m.root().anchor) && ctx.pressed_outside(m.anchor) {
        give_back(ctx, m.root().opener, false);
        return;
    }
    ancestors(ctx, v, &mut m);
    let keys = widgets::ChoiceKeys { by: keys.by, enter: keys.enter, right: keys.right, still: false };
    let clicked = list(ctx, v, &mut m, &entries, area, keys);
    if m.kind == Kind::User {
        let inner = area.shrink(8.);
        let h = (entries.len() as f32 * 32.).min(inner.height());
        let id = Id::new(("shell-menu", m.kind));
        let layer = ctx.layer(id, Order::Popup);
        let ui = &mut Ui::new(ctx, layer, id, area);
        if feed(ui, v, rect(inner.min.x, inner.min.y + h, inner.width(), inner.height() - h)) {
            return;
        }
    }
    if let Some((i, row)) = clicked.or(other) {
        if !matches!(entries[i].task, Task::Sub(_) | Task::Search) {
            give_back(ctx, m.root().opener, false);
        }
        match &entries[i].task {
            Task::Act(a) => v.act(a.clone()),
            Task::Host(DesktopCommand::LogOut) => v.act(Action::LogOut),
            Task::Host(DesktopCommand::Exit) => v.act(Action::Exit),
            Task::Host(DesktopCommand::About) => v.act(Action::ShowDialog(Some(gravify_state::Dialog::About))),
            Task::Host(DesktopCommand::Licenses) => v.act(Action::ShowDialog(Some(gravify_state::Dialog::Licenses))),
            Task::Host(c) if m.kind == Kind::Edit => {
                use DesktopCommand::*;
                let focus = v.local.shell.before_menu.take();
                ctx.set_focus(if *c == Filter { None } else { focus });
                v.local.shell.edit_key = match *c {
                    Undo => Some(Key::Char('z')),
                    Redo => Some(Key::Char('y')),
                    Cut => Some(Key::Char('x')),
                    Copy => Some(Key::Char('c')),
                    SelectAll => Some(Key::Char('a')),
                    Delete => Some(Key::Delete),
                    Filter => Some(Key::Char('f')),
                    Paste => {
                        if focus.is_some() {
                            ctx.window_command(rust_glass::context::HostCommand::Paste);
                        }
                        None
                    }
                    _ => None,
                };
            }
            Task::Host(c) => v.window.push(WindowRequest::Desktop(*c)),
            Task::Show(Surface::Lyrics) => player::toggle_lyrics(v, row),
            Task::Show(Surface::Miniplayer) => {
                v.window.push(WindowRequest::Miniplayer(!v.local.shell.window.miniplayer));
            }
            Task::Show(Surface::FullScreen) => {
                v.local.cinema.grow_from(row);
                v.local.cinema.toggle_fullscreen();
            }
            Task::Search => {
                v.local.shell.search.focus = true;
                v.act(Action::Go(Route::Browse.into()));
            }
            Task::Sub(kind) => {
                m.selected = Some(i);
                let first = (keys.enter || keys.right).then(|| rows(v, *kind).iter().position(|e| e.enabled)).flatten();
                v.local.shell.menu = Some(Menu {
                    kind: *kind,
                    anchor: row,
                    selected: first,
                    reveal: true,
                    behind: m.behind,
                    opener: None,
                    parent: Some(Box::new(m)),
                    crossing: Crossing::default(),
                })
            }
            Task::Line => {}
        }
        ctx.request_repaint();
    } else {
        m.behind = ctx.key_focus();
        ctx.clear_focus_list();
        ctx.focusable(Id::new(TAB));
        v.local.shell.menu = Some(m);
    }
}
