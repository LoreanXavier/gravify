use super::*;
use crate::menus::Subject;
use gravify_model::{PlaylistPosition, RootlistPosition as Position};

pub(super) fn create(folder: Option<Uri>, items: Arc<[Uri]>) -> Change {
    Change::CreatePlaylist { name: t("My Playlist").into(), folder, items, private: false }
}

fn moved(source: &Item, folder: Option<Uri>, at: Position, pinned: bool) -> Action {
    if !source.pinned && !pinned && at == Position::Top {
        return Action::Do(Change::MoveToFolder { items: Arc::from([source.uri.clone()]), folder });
    }
    let change = Change::MoveLibrary { uri: source.uri.clone(), folder, at, pinned, was_pinned: source.pinned };
    if source.pinned && !pinned {
        Action::ShowDialog(Some(Dialog::Confirm(change)))
    } else {
        Action::Do(change)
    }
}

fn movable(item: &Item) -> bool {
    matches!(item.kind, Kind::Playlist | Kind::Folder)
}

fn media(ui: &mut Ui, area: Rect) -> Option<Arc<[Uri]>> {
    let subject = ui.ctx.take_drop::<Subject>(area)?;
    if subject
        .library_item
        .as_ref()
        .is_some_and(|item| !matches!(item.kind, Kind::Playlist | Kind::Album | Kind::Audiobook | Kind::Episode))
    {
        return None;
    }
    (!subject.uris.is_empty()).then_some(subject.uris)
}

fn add(target: &Item, uris: Arc<[Uri]>) -> Option<Change> {
    use UriKind::*;
    let tracks = uris.iter().all(|u| matches!(u.kind(), Track | Local));
    let episodes = uris.iter().all(|u| u.kind() == Episode);
    let songs = uris.iter().all(|u| matches!(u.kind(), Track | Local | Episode | Album));
    match target.kind {
        Kind::Playlist if songs => Some(Change::AddToPlaylist {
            playlist: target.uri.clone(),
            name: target.name.clone(),
            items: uris,
            at: PlaylistPosition::Bottom,
        }),
        Kind::Folder if songs => Some(create(Some(target.uri.clone()), uris)),
        Kind::LikedSongs if tracks => Some(Change::Save { uris, to: true }),
        Kind::YourEpisodes if episodes => Some(Change::Save { uris, to: true }),
        _ => None,
    }
}

impl Sidebar {
    pub(super) fn linger(&mut self, ui: &Ui, id: Id, area: Rect) -> bool {
        if ui.ctx.dragged_id().is_none() || !ui.pointer_in(area) {
            return false;
        }
        match self.hover {
            Some((over, since)) if over == id => {
                if ui.ctx.time - since >= motion::DRAG_HOVER {
                    self.hover = Some((id, f64::INFINITY));
                    return true;
                }
            }
            _ => self.hover = Some((id, ui.ctx.time)),
        }
        false
    }

    pub(super) fn drop_create(&self, ui: &mut Ui, v: &mut View, area: Rect) {
        if let Some(items) = media(ui, area) {
            v.act(Action::Do(create(self.folder(), items)));
        }
    }

    pub(super) fn drop_back(&self, ui: &mut Ui, v: &mut View, area: Rect, folder: &Uri) {
        if let Some(source) =
            ui.ctx.take_drop::<Subject>(area).and_then(|s| s.library_item).filter(|item| movable(item))
        {
            let parent = self.folders.iter().rev().nth(1).map(|f| f.0.clone());
            v.act(moved(&source, parent, Position::BeforeUri(folder.clone()), false));
        }
    }

    pub(super) fn drop_background(&self, ui: &mut Ui, v: &mut View, area: Rect) {
        let Some(subject) = ui.ctx.take_drop::<Subject>(area) else { return };
        if let Some(source) = subject.library_item {
            if movable(&source) {
                v.act(moved(&source, self.folder(), Position::Top, false));
            } else if matches!(source.kind, Kind::Album | Kind::Episode) && !self.folders.is_empty() {
                v.act(Action::Do(create(self.folder(), subject.uris)));
            }
        } else if !subject.uris.is_empty() {
            let items = subject.uris;
            use UriKind::*;
            let all = |f: fn(UriKind) -> bool| items.iter().all(|u| f(u.kind()));
            if self.folders.is_empty() && all(|k| matches!(k, Album | Artist | Playlist | Show | Episode | Audiobook)) {
                v.act(Action::Do(Change::Save { uris: items, to: true }));
            } else if all(|k| matches!(k, Track | Local | Episode | Album)) {
                v.act(Action::Do(create(self.folder(), items)));
            }
        }
    }

    pub(super) fn drag_item(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        r: &Response,
        item: &Item,
        i: usize,
        layout: Layout,
    ) -> bool {
        if r.held
            && ui.ctx.dragged_id().is_none()
            && r.pointer.is_some_and(|p| (p - ui.ctx.input.press_origin).length() > 5.)
        {
            let subject = Subject { library_item: Some(Arc::new(item.clone())), ..Subject::library(item) };
            ui.ctx.start_drag(r.id, Box::new(subject), ui.ctx.input.press_origin - r.rect.min, r.rect.size());
        }
        let area = r.rect.intersect(ui.clip);
        let Some(drag) = ui.ctx.dragged_id() else { return false };
        if !ui.pointer_in(area) {
            return true;
        }
        let source = ui.ctx.dragged::<Subject>().and_then(|s| s.library_item);
        if source.as_ref().is_some_and(|s| s.uri == item.uri) {
            return true;
        }
        let pointer = r.pointer.unwrap_or_default();
        let vertical = !layout.grid();
        let fraction = if vertical {
            (pointer.y - r.rect.min.y) / r.rect.height()
        } else {
            (pointer.x - r.rect.min.x) / r.rect.width()
        };
        let custom = self.last.as_ref().is_some_and(|k| k.order == Sort::Custom);
        // The server does not know the songs on this PC, so it cannot pin them.
        let can_reorder = source
            .as_ref()
            .is_some_and(|s| !s.uri.is_local_files() && (item.pinned || custom && movable(s) && movable(item)));
        let edge = can_reorder && !(0.25..=0.75).contains(&fraction);
        let on_folder = item.kind == Kind::Folder && source.as_deref().is_some_and(movable);
        // The narrow sidebar opens first. Two that wait at the same place would begin anew with every frame.
        let narrow = v.app.panels.left_state() == LeftState::Collapsed;
        if !edge && !narrow && self.linger(ui, drag.with(&item.uri), area) {
            if item.kind == Kind::Folder {
                if layout.grid() {
                    self.enter(v, item);
                } else if v.app.panels.library.expanded.binary_search(&item.uri).is_err() {
                    self.toggled = i;
                    v.act(Action::Library(Choice::Expand(item.uri.clone())));
                }
            } else if let Some(route) = super::items::route(item) {
                v.act(Action::Go(route.into()));
            }
        }
        if edge || on_folder {
            let before = fraction < 0.5;
            let at = if !edge {
                Position::Top
            } else if before {
                Position::BeforeUri(item.uri.clone())
            } else {
                Position::AfterUri(item.uri.clone())
            };
            if edge {
                let line = if vertical {
                    rect(area.min.x, if before { area.min.y } else { area.max.y - 2. }, area.width(), 2.)
                } else {
                    rect(if before { area.min.x } else { area.max.x - 2. }, area.min.y, 2., area.height())
                };
                ui.painter().fill(line, 0., *GREEN);
            } else {
                ui.painter().stroke(area, *radius::BASE, 2., *GREEN);
            }
            if let Some(source) = ui.ctx.take_drop::<Subject>(area).and_then(|s| s.library_item) {
                let folder = if edge { self.folder() } else { Some(item.uri.clone()) };
                v.act(moved(&source, folder, at, edge && item.pinned));
            }
        } else {
            if matches!(item.kind, Kind::Playlist | Kind::Folder | Kind::LikedSongs | Kind::YourEpisodes) {
                ui.painter().stroke(area, *radius::BASE, 2., *GREEN);
            }
            if let Some(change) = media(ui, area).and_then(|uris| add(item, uris)) {
                v.act(Action::Do(change));
                self.pulse = Some((item.uri.clone(), ui.ctx.time + motion::DROP_PULSE));
            }
        }
        true
    }
}

#[test]
fn songs_and_episodes_go_to_different_collections() {
    let liked = Item { kind: Kind::LikedSongs, ..Default::default() };
    let episodes = Item { kind: Kind::YourEpisodes, ..Default::default() };
    assert!(add(&liked, Arc::from([Uri::episode("e")])).is_none());
    assert!(matches!(add(&episodes, Arc::from([Uri::episode("e")])), Some(Change::Save { to: true, .. })));
    assert!(matches!(add(&liked, Arc::from([Uri::track("t")])), Some(Change::Save { to: true, .. })));
}
