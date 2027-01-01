//! The interface. It draws from [`gravify_state::App`] and reports what the user did. No network, no disk, no waiting.
//! How the parts fit together: `docs/architecture.md`.

pub mod autoscroll;
mod credits;
pub mod dialogs;
pub mod extensions;
pub mod flight;
pub mod fullscreen;
mod hover;
pub mod icons;
pub mod jam;
mod job;
pub mod key_tempo;
pub mod menus;
pub mod miniplayer;
pub mod motion;
pub mod pages;
pub mod panel;
pub mod pictures;
pub mod selection;
pub mod shell;
pub mod shortcuts;
mod singing;
pub mod theme;
mod touch;
pub mod update_window;
pub mod view;
mod viewer;
mod watch_feed;
pub mod widgets;
pub mod words;

pub use icons::Icon;
pub use rust_glass;
pub use shell::WindowRequest;
pub use view::{Local, Mark, View};

use gravify_model::{ImageSet, PlaylistItemContent};
use gravify_state::app::Phase;
use gravify_state::{Action, Answer, App, Effect, Event, PictureAnswer, PictureRequest, Query, Route};
use pictures::Pictures;
use rust_glass::{vec2, Context};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Interface {
    pub app: App,
    pub pictures: Pictures,
    pub local: Local,
    /// Filled in every frame while it is `Some`.
    pub marks: Option<Vec<Mark>>,
    last_screen: Option<(u32, (i32, i32))>,
    clear_ctx: bool,
}

/// What has to happen after a frame, away from the drawing thread.
#[derive(Debug, Default)]
pub struct Todo {
    pub window: Vec<WindowRequest>,
    pub effects: Vec<Effect>,
    pub pictures: Vec<PictureRequest>,
    /// Small ones that stand in for some of `pictures`, when those are not on the disk.
    pub picture_previews: HashMap<PictureRequest, PictureRequest>,
    /// Close to the view, for when nothing else is waiting.
    pub pictures_ahead: Vec<PictureRequest>,
    /// For the disk only, when nothing else is waiting.
    pub prefetch_urls: Vec<Arc<str>>,
    /// Set when pending pictures scrolled away, naming the pending ones still on screen.
    pub keep_pictures: Option<Vec<PictureRequest>>,
    /// The user did something, so the other window may look different now.
    pub acted: bool,
}

impl Interface {
    pub fn new(app: App) -> Self {
        Self {
            app,
            pictures: Pictures::default(),
            local: Local::default(),
            marks: None,
            last_screen: None,
            clear_ctx: false,
        }
    }

    /// Whether Grave would nod to what our own player plays, seen or not, so that it has to know the beat. Inside is the
    /// tempo of the song, if it is known.
    pub fn nods_to(&self) -> Option<Option<f64>> {
        self.local.groove.wants(&self.app)
    }

    /// The sound comes from this PC, and the light behind our lyrics wants to know how loud it is.
    pub fn listens(&self) -> bool {
        let player = &self.app.player;
        let open = self.local.cinema.active() || self.app.page().route == gravify_state::Route::Lyrics;
        open && !self.app.settings.classic_lyrics
            && player.is_playing.get()
            && !player.is_buffering
            && shell::remote(&self.app).is_none()
    }

    /// Opens a menu as a click would, without one. Gives back what the menu asks for.
    pub fn open_menu(&mut self, at: rust_glass::Vec2, now: f64, about: menus::Subject) -> Vec<Action> {
        let mut view = View {
            app: &self.app,
            local: &mut self.local,
            pictures: &mut self.pictures,
            window: Vec::new(),
            actions: Vec::new(),
            marks: None,
            scroll: Default::default(),
            arriving: 1.0,
            narrow: false,
        };
        view.open_menu_at(at, now, about);
        view.actions
    }

    pub fn frame(&mut self, ctx: &mut Context) -> Todo {
        self.draw_frame(ctx, false)
    }

    /// The second window. Both share the pictures, so their contexts have to share the image ids.
    pub fn miniplayer_frame(&mut self, ctx: &mut Context) -> Todo {
        self.draw_frame(ctx, true)
    }

    fn draw_frame(&mut self, ctx: &mut Context, mini: bool) -> Todo {
        if std::mem::take(&mut self.clear_ctx) {
            ctx.clear_states();
        }
        ctx.theme.reduce_motion = self.app.settings.reduce_motion;
        let language = self.app.settings.language();
        words::speak(language);
        theme::write_in(ctx, language);
        let now = ctx.time;
        let mut effects = Vec::new();
        let width = (ctx.screen.width().round() as i32).max(gravify_state::panels::MIN_WINDOW);
        let scale_percent = (ctx.pixels_per_point * 100.).round() as u32;
        let screen = self.local.screen;
        if !mini
            && !self.local.cinema.fullscreen()
            && (width != self.app.panels.window() || self.last_screen != Some((scale_percent, screen)))
        {
            self.last_screen = Some((scale_percent, screen));
            effects = self.app.handle(Event::WindowSize { width, scale_percent, screen }, now);
        }
        self.local.signs.begin(mini, now, ctx.theme.reduce_motion);
        self.local.cues.begin(ctx, mini, self.app.player.is_playing.get());
        if !mini {
            self.local.groove.begin(ctx, &self.app, self.local.beat.as_ref());
        }
        // Here, because a widget takes the keys it knows.
        if !mini && acted(&ctx.input) {
            if let Some((_, selection)) = &mut self.local.selection {
                selection.wait_at(None);
            }
        }
        self.pictures.begin(ctx);
        self.pictures.drawing(mini);
        // One supervisor belongs to the main window. A second one would run every script twice.
        let controls = if mini { Vec::new() } else { self.local.extensions.frame(ctx, &mut self.app) };
        let window = theme::Window {
            mini,
            plain: self.local.shell.window.high_contrast,
            covered: self.local.cinema.covers() && self.local.cinema.fullscreen(),
        };
        self.local.look.begin(ctx, &self.app, self.local.extensions.palette(), window, &mut self.pictures);
        self.local.video.wanted = None;
        self.local.video.animate_while_paused = false;
        self.local.feed_preview = None;
        self.local.video.preview_wanted = None;
        self.local.cinema.begin(self.app.player.playing.is_some());
        let mut turned = None;
        if !mini && self.local.page.as_ref() != Some(self.app.page()) {
            if self.local.page.is_some() {
                self.local.cinema.close();
            }
            self.local.watch_feed = None;
            self.local.autoscroll.stop();
            self.local.turn.begin(&self.app);
            turned = self.local.page.take().filter(|from| !pages::same_place(&from.route, &self.app.page().route));
            self.local.page = Some(self.app.page().clone());
            self.local.scroll_to = Some(0.0);
            self.local.pull_to = None;
            self.local.selection = None;
            self.local.music = Default::default();
            // The wide transition panel lies over the page that opens.
            self.local.edit_transition.expanded = false;
            self.local.feed_filter = Default::default();
            self.local.feed_visible = 10;
            self.local.recents_open.clear();
            self.local.home = Default::default();
            self.local.settings = Default::default();
            // A theme that is being looked at comes along, and a bar says so.
            if let Some(seen) = self.app.look.preview.clone() {
                let hold = gravify_state::theme::Intent::Hold(Some(seen));
                effects.extend(self.app.act(Action::Set(gravify_state::Setting::Theme(hold)), now));
                ctx.request_repaint();
            }
        }
        if !mini {
            self.local.flight.begin(ctx, &self.app, turned.as_ref().map(|from| &from.route));
            self.pictures.hold(self.local.flight.is_on() || self.local.look.is_opening());
            autoscroll::begin(ctx, &mut self.local);
        } else {
            // It belongs to one window: the other one has other lists and no focus.
            let Local { autoscroll, mini_autoscroll, .. } = &mut self.local;
            std::mem::swap(autoscroll, mini_autoscroll);
            autoscroll::begin(ctx, &mut self.local);
        }
        let mut view = View {
            app: &self.app,
            local: &mut self.local,
            pictures: &mut self.pictures,
            window: Vec::new(),
            actions: Vec::new(),
            marks: self.marks.take().map(|mut m| {
                m.clear();
                m
            }),
            scroll: Default::default(),
            arriving: 1.0,
            narrow: ctx.screen.width() < 768.0,
        };
        let page_visible = !mini && !view.local.cinema.covers() && !view.app.panels.library_fullscreen;
        let curating = matches!(view.app.dialog, Some(gravify_state::Dialog::Curate(_)));
        // The sheet belongs to one of the two windows. The other one goes on as usual.
        let covered = view.app.dialog.is_some() && mini == (curating && view.local.signs.clicked_in_miniplayer());
        if mini {
            let input = covered.then(|| std::mem::take(&mut ctx.input));
            miniplayer::draw(ctx, &mut view);
            if let Some(input) = input {
                ctx.input = input;
            }
            if view.local.signs.clicked_in_miniplayer() {
                dialogs::sheet(ctx, &mut view);
            }
            widgets::tooltip::draw(ctx, &mut view);
            autoscroll::finish(ctx, &mut view);
            std::mem::swap(&mut view.local.autoscroll, &mut view.local.mini_autoscroll);
        } else {
            shell::window_title(ctx, &view.app.player);
            let signed_out = view.app.phase != Phase::Ready;
            if !signed_out {
                shortcuts::dispatch(ctx, &mut view);
            }
            // Shortcuts, scroll areas and buttons rest while a dialog covers them.
            let input = (covered || view.local.shell.quick_open()).then(|| std::mem::take(&mut ctx.input));
            if signed_out {
                shell::signed_out(ctx, &mut view);
            } else {
                shell::draw(ctx, &mut view);
                fullscreen::draw(ctx, &mut view);
                key_tempo::popup(ctx, &mut view);
                extensions::stage::popup(ctx, &mut view);
            }
            if let Some(input) = input {
                ctx.input = input;
            }
            panel::finish(&mut view);
            extensions::built_in::look_for_duplicates(ctx, &mut view);
            extensions::built_in::shuffle_list(ctx, &mut view);
            let above = if signed_out { 0. } else { pages::themes::held_bar(ctx, &mut view) };
            dialogs::toasts(ctx, &mut view, above);
            dialogs::draw(ctx, &mut view);
            if !view.local.signs.clicked_in_miniplayer() {
                dialogs::sheet(ctx, &mut view);
            }
            shell::quick_search(ctx, &mut view);
            view.local.shell.typing = ctx.ime_area.is_some();
            touch::settle(ctx);
            widgets::tooltip::draw(ctx, &mut view);
            autoscroll::finish(ctx, &mut view);
            if let (Some(rect), Some(marks)) = (view.local.look.finish(ctx), &mut view.marks) {
                marks.push(Mark {
                    name: "theme-circle".into(),
                    rect,
                    visible: rect.intersect(ctx.screen),
                    label: None,
                });
            }
        }
        let View { window, mut actions, marks, scroll, .. } = view;
        if !mini {
            if let Some(uri) = self.local.rest.ask(ctx) {
                if let Some(known) = self.app.store.known(&uri) {
                    if !known.images.is_empty() {
                        let (cover, _) = widgets::header_size(self.app.panels.main_width() as f32, ctx.screen.height());
                        self.pictures.hover(ctx, &known.images, vec2(cover, cover));
                    }
                }
                actions.push(Action::Prepare(uri));
            }
        }
        self.marks = marks;
        if page_visible {
            self.app.scroll_top = scroll.top;
            if let Some(top) = self.app.history.restore_scroll(scroll.content, scroll.view, now) {
                self.local.scroll_to = Some(top);
                ctx.request_repaint();
            }
        }
        let pictures = self.pictures.end(ctx);
        let picture_previews = self.pictures.take_previews();
        let keep_pictures = self.pictures.take_keep();
        let pictures_ahead = self.pictures.take_ahead();
        let prefetch_urls = self.pictures.take_prefetch();
        let mut todo = Todo {
            window,
            pictures,
            picture_previews,
            pictures_ahead,
            prefetch_urls,
            keep_pictures,
            effects,
            acted: false,
        };
        // Each transport command sees the effects of the previous one, including duplicate pause requests.
        for control in controls {
            if let Some(action) = gravify_addons::player_action(control, &self.app.player) {
                todo.effects.extend(self.app.act(action, now));
                ctx.request_repaint();
            }
        }
        let before = self.app.page().route.clone();
        let mut marks = Vec::new();
        for action in actions {
            // Every row asks for its own mark. Together they make one request.
            if let Action::Want(Query::Saved(uris)) = &action {
                marks.extend(uris.iter().cloned());
                continue;
            }
            if matches!(action, Action::KeyTempo(gravify_state::key_tempo::Intent::Show)) {
                self.local.key_tempo.show_in_bar(now);
                ctx.request_repaint();
                continue;
            }
            if matches!(&action, Action::Go(to) if to == self.app.page() && to.param("highlight").is_some()) {
                // It is this page already, scrolled somewhere else.
                (self.local.music.jumped, self.local.music.checked) = (false, 0);
            }
            if matches!(action, Action::ShowDialog(None)) {
                self.local.edit_transition.pending = None;
            }
            if matches!(action, Action::Confirmed)
                && matches!(self.app.dialog, Some(gravify_state::Dialog::MixUnsavedChanges { turn_off_mix: false, .. }))
            {
                if let Some(pending) = self.local.edit_transition.pending.take() {
                    self.local.edit_transition.discard();
                    todo.acted = true;
                    ctx.request_repaint();
                    todo.effects.extend(self.app.act(Action::ShowDialog(None), now));
                    match pending {
                        panel::edit_transition::PendingDiscard::SwitchPair(playlist, uid_a, uid_b) => {
                            self.local.music.edit_transition = Some((playlist, uid_a, uid_b));
                        }
                        panel::edit_transition::PendingDiscard::Action(deferred) => {
                            if matches!(deferred, Action::Go(_) | Action::Open(_) | Action::Travel(_)) {
                                todo.effects.extend(self.app.act(Action::CloseRight, now));
                            }
                            todo.effects.extend(self.app.act(deferred, now));
                        }
                    }
                    continue;
                }
            }
            let editing = self.app.panels.right_panel.open() == Some(gravify_state::RightPanel::EditTransition);
            if self.app.panels.right_panel.keeps(gravify_state::RightPanel::EditTransition)
                && self.local.edit_transition.is_dirty()
                && self.app.dialog.is_none()
            {
                let target_playlist = self.local.edit_transition.target.as_ref().map(|(p, _, _)| p.clone());
                let leaves_draft = target_playlist.as_ref().is_some_and(|playlist| match &action {
                    Action::CloseRight => editing,
                    Action::RightButton { panel, same_subject } if editing => {
                        *panel != gravify_state::RightPanel::EditTransition || *same_subject
                    }
                    Action::Travel(by) => self.app.history.can_go(*by),
                    Action::Go(loc) => loc.route != gravify_state::Route::Playlist(playlist.id().into()),
                    Action::Open(uri) => gravify_state::Route::of(uri)
                        .is_some_and(|r| r != gravify_state::Route::Playlist(playlist.id().into())),
                    _ => false,
                });
                if leaves_draft {
                    if let Some(playlist) = target_playlist {
                        self.local.edit_transition.pending =
                            Some(panel::edit_transition::PendingDiscard::Action(action));
                        todo.acted = true;
                        ctx.request_repaint();
                        todo.effects.extend(self.app.act(
                            Action::ShowDialog(Some(gravify_state::Dialog::MixUnsavedChanges {
                                playlist,
                                turn_off_mix: false,
                            })),
                            now,
                        ));
                        continue;
                    }
                }
            }
            // Asking for data changes nothing on screen.
            if !matches!(action, Action::Want(_) | Action::WantRows(..) | Action::Prepare(_)) {
                todo.acted = true;
                ctx.request_repaint();
            }
            if self.local.cinema.active() && matches!(action, Action::Open(_) | Action::Go(_) | Action::Travel(_)) {
                self.local.cinema.close();
            }
            let signs = widgets::Signs::before_action(&self.app, &action);
            if let Action::Player(command) = &action {
                self.local.cues.act(command, now);
            }
            todo.effects.extend(self.app.act(action, now));
            self.local.cues.saved(&signs, &self.app, now);
            self.local.signs.after(signs, &self.app, now, true);
        }
        if !marks.is_empty() {
            todo.effects.extend(self.app.act(Action::Want(Query::Saved(marks.into())), now));
        }
        if self.local.cinema.is_leaving() {
            ctx.request_repaint();
        }
        let keep = std::mem::take(&mut self.local.shell.keep_focus);
        if !mini && !keep && self.app.page().route != before {
            ctx.set_focus(Some(rust_glass::Id::new("main")));
        }
        for effect in &todo.effects {
            if let Effect::Player(command) = effect {
                self.local.extensions.sync = true;
                self.local.extensions.seek |= matches!(command, gravify_state::Command::SeekTo(_));
            }
        }
        if !mini {
            self.app.drew(now);
        }
        if let Some(at) = self.app.next_change(now) {
            if let Ok(wait) = std::time::Duration::try_from_secs_f64((at - now).max(0.0)) {
                ctx.request_repaint_after(wait);
            }
        }
        todo
    }

    /// Who reads the pictures that the user puts behind the panels. Without it there is only a gradient.
    pub fn read_own_pictures(&mut self, open: gravify_state::pictures::OpenPicture) {
        self.local.look.backdrop.open = Some(open);
    }

    /// Waits until the threads that sort lists are through, so the next frame has their result. For the lab: the
    /// application never waits, its pages ask again in the next frame.
    pub fn finish_jobs(&mut self) {
        self.local.music.finish_jobs();
        self.local.look.backdrop.finish();
        self.local.stage.room.finish();
        self.local.overlay.finish_jobs();
    }

    pub fn event(&mut self, event: Event, now: f64) -> Vec<Effect> {
        if matches!(event, Event::Online(true) | Event::SignedIn) {
            self.pictures.retry();
        }
        if matches!(event, Event::SignedOut) {
            let local = std::mem::take(&mut self.local);
            (self.local.shell, self.local.cinema, self.local.screen) = (local.shell, local.cinema, local.screen);
            // Its textures are on the graphics card, and the theme stays.
            self.local.look = local.look;
            self.local.extensions.root = local.extensions.root;
            self.local.shell.sign_out();
            self.local.cinema.close();
            self.last_screen = None;
            self.clear_ctx = true;
        }
        if matches!(event, Event::Player(_) | Event::Queue(_) | Event::PlayerFailed | Event::PlayerRests { .. }) {
            self.local.extensions.sync = true;
        }
        self.prefetch_from_event(&event);
        if let Event::Changed(gravify_state::Change::SetTransition { playlist, item_uid, .. }, result) = &event {
            self.local.edit_transition.finish_save(playlist, item_uid, result.is_ok());
        }
        // The edits are in the copy now, which opens.
        if let Event::Changed(gravify_state::Change::DuplicateMixedPlaylist { playlist, .. }, Ok(_)) = &event {
            if self.local.edit_transition.target.as_ref().is_some_and(|(list, ..)| list == playlist) {
                self.local.edit_transition.discard();
            }
        }
        let refused = match &event {
            Event::Changed(change, Err(_)) => widgets::Signs::before(&self.app, change),
            _ => Vec::new(),
        };
        let effects = self.app.handle(event, now);
        self.local.signs.after(refused, &self.app, now, false);
        effects
    }

    /// The second window is gone, and with it the sheet that was open in it.
    pub fn miniplayer_closed(&mut self) {
        self.pictures.miniplayer_closed();
        self.local.mini_autoscroll.stop();
        if self.local.signs.clicked_in_miniplayer() {
            self.local.signs.leave_miniplayer();
            self.local.sheet = Default::default();
            if matches!(self.app.dialog, Some(gravify_state::Dialog::Curate(_))) {
                self.app.dialog = None;
            }
        }
    }

    /// The window went to the tray, and the graphics card has been emptied.
    pub fn forget_pictures(&mut self) {
        self.pictures.forget_all();
        self.local.look.forget();
        self.local.stage.room.forget();
    }

    /// The pictures of Home, the library and of pages that were fetched in advance go to the disk before anybody sees
    /// them. An opened page asks for what is in the view and close to it, and one that was left again for nothing.
    fn prefetch_from_event(&mut self, event: &Event) {
        // Points of the boxes that show them.
        const CARD: f32 = 200.;
        const HEADER: f32 = 232.;
        const LIBRARY: f32 = 48.;
        const ROW: f32 = 40.;
        fn images(item: &PlaylistItemContent) -> &ImageSet {
            match item {
                PlaylistItemContent::Track(t) => &t.images,
                PlaylistItemContent::Episode(e) => &e.images,
            }
        }
        if let Event::Answer(Query::Playlist(uri, _) | Query::Album(uri, _) | Query::Artist(uri), _) = event {
            if Route::of(uri).is_some_and(|route| self.app.history.has(&route)) {
                return;
            }
        }
        let to = &mut self.pictures;
        match event {
            Event::Answer(_, Ok(answer)) | Event::Seed(_, answer) => match answer {
                Answer::Home(page) => {
                    for section in &page.sections {
                        to.prefetch_set(&section.header.images, LIBRARY);
                        section.items.iter().for_each(|card| to.prefetch_set(&card.images, CARD));
                    }
                }
                Answer::Library(page) => page.items.iter().for_each(|item| to.prefetch_set(&item.images, LIBRARY)),
                Answer::Playlist(list) => {
                    to.prefetch_set(&list.images, HEADER);
                    to.prefetch_set(&list.header_image, f32::MAX);
                    list.items.iter().take(24).for_each(|row| to.prefetch_set(images(&row.content), ROW));
                }
                Answer::AlbumPage(page) => to.prefetch_set(&page.images, HEADER),
                Answer::ArtistDetails(artist) => {
                    to.prefetch_set(&artist.avatar, HEADER);
                    to.prefetch_set(&artist.header_image, f32::MAX);
                    artist.top_tracks.iter().take(10).for_each(|song| to.prefetch_set(&song.images, ROW));
                }
                _ => {}
            },
            Event::Queue(queue) => {
                queue.upcoming.iter().take(12).for_each(|row| to.prefetch_set(images(&row.item), LIBRARY));
            }
            _ => {}
        }
    }

    pub fn picture(&mut self, answer: PictureAnswer) {
        self.pictures.deliver(answer);
    }
}

/// Somebody has done something in this frame, other than moving the pointer, or has gone to another window.
fn acted(input: &rust_glass::input::Input) -> bool {
    !input.focused
        || input.pressed
        || input.secondary_clicked
        || input.middle_clicked
        || input.back
        || input.forward
        || !input.keys.is_empty()
        || !input.text.is_empty()
        || input.scroll != rust_glass::Vec2::ZERO
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_out_forgets_the_account_but_not_the_window() {
        let mut ui = Interface::new(App::new(1440, &Default::default()));
        let window = &mut ui.local.shell.window;
        (window.maximized, window.high_contrast, window.update_available) = (true, true, true);
        (window.private_session, window.unread) = (true, true);
        ui.event(Event::SignedOut, 0.0);
        let window = &ui.local.shell.window;
        assert!(window.maximized && window.high_contrast && window.update_available);
        assert!(!window.private_session && !window.unread);
    }

    #[test]
    fn the_miniplayer_scrolls_on_while_the_main_window_draws_without_the_focus() {
        use gravify_state::{player::Playing, PlayingKind, Queue, QueueRow, QueueSource};
        use rust_glass::input::Event as Input;
        let mut ui = Interface::new(App::new(1440, &Default::default()));
        ui.app.handle(Event::SignedIn, 0.);
        let song = |i: usize| gravify_model::Track {
            uri: gravify_model::Uri::track(&format!("song{i}")),
            name: "Song".into(),
            ..Default::default()
        };
        let row = |i| QueueRow {
            queued_by: None,
            uid: format!("row-{i}").as_str().into(),
            item: gravify_model::PlaylistItemContent::Track(Box::new(song(i))),
            source: QueueSource::Context,
        };
        ui.app.handle(Event::Queue(Queue { upcoming: (0..60).map(row).collect(), ..Default::default() }), 0.);
        let item = gravify_model::PlaylistItemContent::Track(Box::new(song(99)));
        ui.app.player.playing =
            Some(std::sync::Arc::new(Playing { item, uid: "now".into(), kind: PlayingKind::Audio }));
        ui.local.miniplayer.queue = true;
        ui.marks = Some(Vec::new());
        let (mut main, mut mini) = (Context::new(), Context::new());
        let mut both = |ui: &mut Interface, events: &[Input]| {
            let time = mini.time + 1. / 60.;
            main.begin_frame(vec2(1440., 900.), 1., time, &[Input::Focus(false)]);
            ui.frame(&mut main);
            main.end_frame();
            mini.begin_frame(vec2(300., 520.), 1., time, events);
            ui.miniplayer_frame(&mut mini);
            mini.end_frame();
        };
        let first = |ui: &Interface| {
            let marks = ui.marks.as_ref().unwrap();
            marks.iter().find(|m| m.name == "miniplayer-queue-item").map(|m| (m.rect.min.y * 10.).round())
        };
        both(&mut ui, &[]);
        both(&mut ui, &[Input::PointerMoved(vec2(150., 430.))]);
        let top = first(&ui);
        assert!(top.is_some());
        both(&mut ui, &[Input::MiddleDown]);
        both(&mut ui, &[Input::MiddleUp]);
        both(&mut ui, &[Input::PointerMoved(vec2(150., 510.))]);
        for _ in 0..20 {
            both(&mut ui, &[]);
        }
        assert_ne!(first(&ui), top);
        assert!(!ui.local.autoscroll.is_active() && ui.local.mini_autoscroll.is_active());
        ui.miniplayer_closed();
        assert!(!ui.local.mini_autoscroll.is_active());
    }

    #[test]
    fn only_a_page_that_was_not_opened_yet_is_brought_to_the_disk() {
        let mut ui = Interface::new(App::new(1440, &Default::default()));
        ui.app.handle(Event::SignedIn, 0.);
        let arrive = |ui: &mut Interface, id: &str| {
            let image = gravify_model::Image::new(format!("https://i.test/{id}").as_str(), Some(300), Some(300));
            let list = gravify_model::Playlist { images: ImageSet::from_vec(vec![image]), ..Default::default() };
            let query = Query::Playlist(gravify_model::Uri::playlist(id), 0);
            ui.event(Event::Answer(query, Ok(Answer::Playlist(Box::new(list)))), 0.);
            ui.pictures.take_prefetch().len()
        };
        assert_eq!(arrive(&mut ui, "ahead"), 1);
        for page in ["/playlist/left", "/playlist/open"] {
            ui.app.act(Action::Go(gravify_state::Location::parse(page).unwrap()), 0.);
        }
        assert_eq!((arrive(&mut ui, "left"), arrive(&mut ui, "open")), (0, 0));
    }

    #[test]
    fn window_size_sends_monitor_dimensions_so_monitor_switch_does_not_grow_sidebars() {
        let saved = gravify_state::SavedPanels {
            left_default: Some(300),
            right: Some(gravify_state::RightPanel::Queue),
            right_width: Some(300),
            ..Default::default()
        };
        let mut ui = Interface::new(App::new(1500, &saved));
        let mut ctx = Context::new();
        ui.local.screen = (1920, 1040);
        ctx.begin_frame(rust_glass::vec2(1500.0, 900.0), 1.0, 0.0, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();
        assert_eq!((ui.app.panels.left_width(), ui.app.panels.right_width()), (300, 300));

        // Same monitor, wider window -> sidebars grow.
        ctx.begin_frame(rust_glass::vec2(1540.0, 900.0), 1.0, 0.1, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();
        assert_eq!((ui.app.panels.left_width(), ui.app.panels.right_width()), (320, 320));

        // Different monitor (same DPI), wider window -> sidebars must NOT grow.
        ui.local.screen = (2560, 1400);
        ctx.begin_frame(rust_glass::vec2(1600.0, 900.0), 1.0, 0.2, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();
        assert_eq!((ui.app.panels.left_width(), ui.app.panels.right_width()), (320, 320));
    }

    #[test]
    fn signing_out_clears_widget_state_retained_in_context() {
        let mut ui = Interface::new(App::new(1440, &Default::default()));
        let mut ctx = Context::new();
        let key = rust_glass::Id::new("account1-library-state");
        ctx.begin_frame(rust_glass::vec2(1440.0, 900.0), 1.0, 0.0, &[]);
        ctx.set(key, "account1-folder".to_string());
        ui.frame(&mut ctx);
        ctx.end_frame();
        assert_eq!(ctx.try_get::<String>(key).as_deref(), Some("account1-folder"));

        ui.event(Event::SignedOut, 1.0);
        ctx.begin_frame(rust_glass::vec2(1440.0, 900.0), 1.0, 1.0, &[]);
        ui.frame(&mut ctx);
        ctx.end_frame();
        assert_eq!(ctx.try_get::<String>(key), None, "widget state from old account must be cleared on sign-out");
    }

    #[test]
    fn signing_out_keeps_what_is_behind_the_panels() {
        let mut ui = Interface::new(App::new(1440, &Default::default()));
        let haze = gravify_state::theme::Intent::Choose { theme: "haze".into(), scheme: String::new() };
        ui.event(Event::Theme(haze), 0.0);
        let mut ctx = Context::new();
        for n in 0..3 {
            ctx.begin_frame(rust_glass::vec2(1440.0, 900.0), 1.0, n as f64, &[]);
            ui.frame(&mut ctx);
            ctx.end_frame();
            ui.finish_jobs();
        }
        assert!(ui.local.look.backdrop.is_on());
        // A new one would be made from nothing, and the old texture would stay on the graphics card for good.
        ui.event(Event::SignedOut, 3.0);
        assert!(ui.local.look.backdrop.is_on());
    }
}
