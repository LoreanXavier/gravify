//! Non-blocking boundary between the shell and the extension supervisor, and the extensions that come with the program.
pub(crate) mod built_in;
pub(crate) mod details;
pub(crate) mod keys;
mod manage;
pub(crate) mod numbers;
mod page;
mod palette;
pub(crate) mod song;
pub(crate) mod stage;
use crate::{
    menus::Subject,
    widgets::{self, Entry},
    Icon, View,
};
use gravify_addons::{Bridge, Catalog, Now, Request, Update};
pub use gravify_ext::wait_for_stores;
use gravify_ext::{ButtonLocation, MenuCondition, MenuContext, MenuTarget, PlaybackCommand};
use gravify_model::UriKind;
use gravify_state::{App, Dialog, Message};
pub(crate) use manage::{dialog, installed};
pub(crate) use page::page;
pub(crate) use palette::Palette;
use rust_glass::{input::Key, prelude::*};
use std::{
    path::PathBuf,
    sync::{mpsc::TryRecvError, Arc},
};

#[derive(Default)]
pub struct Extensions {
    /// Where installed extensions are listed. None run without it, so a headless render never starts one.
    pub root: Option<PathBuf>,
    bridge: Option<Bridge>,
    pub catalog: Arc<Catalog>,
    pub(crate) sync: bool,
    pub(crate) seek: bool,
    stopped: bool,
    error: Option<&'static str>,
    answered: Option<u64>,
    path: String,
    palette: palette::Palette,
    built_in: built_in::Local,
    numbers: numbers::Local,
    keys: keys::Local,
    /// The page lists those that do not come with the program.
    own: bool,
}

impl Extensions {
    pub fn isolated(&mut self, root: PathBuf) {
        self.start(root, false, || {});
    }
    fn start(&mut self, root: PathBuf, desktop: bool, wake: impl Fn() + Send + 'static) {
        self.bridge = Bridge::start(root, desktop, wake).ok();
        self.stopped = self.bridge.is_none();
        self.sync = true;
    }
    pub fn post(&mut self, r: Request) -> bool {
        let sent = self.bridge.as_ref().is_some_and(|b| b.send(r));
        self.error = (!sent).then_some("Couldn't reach the extension service. Try again.");
        sent
    }
    pub(crate) fn frame(&mut self, ctx: &mut Context, app: &mut App) -> Vec<PlaybackCommand> {
        let mut actions = Vec::new();
        if app.phase != gravify_state::app::Phase::Ready {
            return actions;
        }
        if self.bridge.is_none() && !self.stopped {
            if let (Some(waker), Some(root)) = (ctx.waker(), self.root.clone()) {
                self.start(root, true, move || waker.wake());
            }
        }
        let Some(bridge) = &self.bridge else { return actions };
        // Nobody reads the player while no script runs. The flag stays set for the first one that does.
        if self.sync
            && self.catalog.installed.values().any(|a| a.running)
            && bridge.send(Request::Player(Now::snapshot(&app.player, ctx.time, self.seek)))
        {
            self.sync = false;
            self.seek = false;
        }
        for _ in 0..32 {
            match bridge.read() {
                Ok(Update::Catalog(c)) => {
                    self.palette = palette::Palette::from_catalog(&c);
                    self.catalog = c;
                }
                Ok(Update::Toast(name, toast)) => app.toasts.notify_for(
                    Message::Extension(name, toast.message),
                    ctx.time,
                    std::time::Duration::from_millis(toast.duration_ms.into()),
                ),
                Ok(Update::Control(command)) => actions.push(command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stopped = true;
                    self.catalog = Arc::default();
                    self.palette = Default::default();
                    self.bridge = None;
                    break;
                }
            }
        }
        if let Some(Dialog::ExtensionPermissions(id, ticket)) = &app.dialog {
            if self.catalog.installed.get(id).and_then(|a| a.pending) != Some(*ticket) {
                app.dialog = None;
            }
        }
        if app.dialog.is_none() {
            if let Some((id, ticket)) = self
                .catalog
                .installed
                .iter()
                .find_map(|(id, a)| a.pending.filter(|&t| Some(t) != self.answered).map(|t| (id, t)))
            {
                app.dialog = Some(Dialog::ExtensionPermissions(id.clone(), ticket));
                ctx.request_repaint();
            }
        }
        actions
    }

    pub(crate) fn palette(&self) -> &Palette {
        &self.palette
    }

    pub(crate) fn shortcuts(&mut self, ctx: &mut Context) {
        if ctx.key_focus().is_some() {
            return;
        }
        for (key, m) in &ctx.input.keys {
            let Key::Char(c) = key else { continue };
            if !(m.ctrl && m.alt && m.shift && !m.system && c.is_ascii_alphabetic()) {
                continue;
            }
            let chord = format!("Ctrl+Alt+Shift+{}", c.to_ascii_uppercase());
            for (id, a) in &self.catalog.installed {
                if !a.running {
                    continue;
                }
                if let Some(cmd) =
                    a.commands.iter().find(|cmd| cmd.shortcut.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(&chord)))
                {
                    self.post(Request::Command(id.clone(), cmd.id.clone()));
                    return;
                }
            }
        }
    }
}

pub(crate) fn buttons(ui: &mut Ui, v: &mut View, location: ButtonLocation, end: Vec2, space: f32) -> f32 {
    let catalog = v.local.extensions.catalog.clone();
    let mut used = 0.;
    for (id, a) in &catalog.installed {
        if !a.running {
            continue;
        }
        for cmd in a.commands.iter().filter(|c| c.button == Some(location)) {
            if used + 36. > space || used >= 108. {
                return used;
            }
            let center = end - vec2(used + 18., 0.);
            let tip = format!("{} · {}", a.name, cmd.title);
            let key = ui.make_id(("extension", id, &cmd.id));
            let hit = widgets::icon_button(ui, v, key, center, Icon::Grid, 16., false, true, &tip);
            v.mark(ui, format!("extension-button:{id}:{}", cmd.id), hit.rect);
            if hit.clicked {
                v.local.extensions.post(Request::Command(id.clone(), cmd.id.clone()));
            }
            used += 36.;
        }
    }
    used
}

pub(crate) fn menu(v: &View, s: &Subject, entries: &mut Vec<Entry>) {
    built_in::menu(v, s, entries);
    let Some(uri) = s.uris.first() else { return };
    let target = if s.player {
        MenuTarget::Player
    } else {
        match uri.kind() {
            UriKind::Track => MenuTarget::Track,
            UriKind::Playlist => MenuTarget::Playlist,
            UriKind::Album => MenuTarget::Album,
            UriKind::Artist => MenuTarget::Artist,
            _ => return,
        }
    };
    let mut first = true;
    for (id, a) in &v.local.extensions.catalog.installed {
        if !a.running {
            continue;
        }
        let read = a.permissions.iter().any(|p| p == "playback.read");
        for item in a.menus.iter().filter(|m| m.target == target) {
            use MenuCondition::*;
            let show = match item.when {
                None => true,
                Some(Single) => s.uris.len() == 1,
                Some(Multiple) => s.uris.len() > 1,
                Some(Saved | Unsaved) => {
                    (!s.player || read) && v.app.store.saved.get(uri) == Some(item.when == Some(Saved))
                }
                Some(Playing | Paused) => read && v.app.player.is_playing.get() == (item.when == Some(Playing)),
            };
            if !show {
                continue;
            }
            if first && !entries.is_empty() {
                entries.push(Entry::Line);
            }
            first = false;
            let expose = !s.player || read;
            let context = MenuContext {
                target,
                uri: expose.then(|| uri.as_str().into()),
                id: expose.then(|| uri.id().into()),
                name: expose.then(|| s.name.clone()),
            };
            entries.push(Entry::Extension {
                label: format!("{} · {}", a.name, item.label),
                request: Box::new(Request::Menu(id.clone(), item.id.clone(), context)),
            });
        }
    }
}
