//! What a list, the queue and the player say about songs that lie on this PC. The runtime looks through the folders, and
//! only once a list has such a song.

use crate::feeds::{Collection, Entry, History, Recent};
use crate::store::{Answer, Query, Store};
use crate::{Player, Queue, QueueRow};
use gravify_model::{LocalSongs, PlaylistItem, PlaylistItemContent, Track, Uri, UriKind};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Local {
    /// `None` until the folders were looked through. What is shown until then stays as it came.
    songs: Option<Arc<LocalSongs>>,
    wanted: bool,
    asked: bool,
}

impl Local {
    /// Whether the runtime has to be asked now. True once.
    pub fn ask(&mut self) -> bool {
        self.wanted && !std::mem::replace(&mut self.asked, true)
    }

    pub fn count(&self) -> Option<u64> {
        self.songs.as_ref().map(|songs| songs.len() as u64)
    }

    fn track(&mut self, track: &mut Track) -> bool {
        if track.uri.kind() != UriKind::Local {
            return false;
        }
        self.wanted = true;
        self.songs.as_ref().is_some_and(|songs| songs.fill(track))
    }

    fn content(&mut self, item: &mut PlaylistItemContent) -> bool {
        match item {
            PlaylistItemContent::Track(track) => self.track(track),
            PlaylistItemContent::Episode(_) => false,
        }
    }

    /// An entry has its names from the address. Only the cover is in the file.
    fn entry(&mut self, entry: &mut Entry) -> bool {
        let mut other = false;
        if entry.item.uri.kind() == UriKind::Local {
            let mut track = Track { uri: entry.item.uri.clone(), ..Track::default() };
            if self.track(&mut track) && entry.item.images != track.images {
                entry.item.images = track.images;
                other = true;
            }
        }
        entry.children.iter_mut().fold(other, |other, child| self.entry(child) || other)
    }

    fn history(&mut self, history: &mut History) {
        for entry in &mut history.entries {
            if let Recent::Item(entry) = entry {
                if is_or_has_local(entry) {
                    self.entry(Arc::make_mut(entry));
                }
            }
        }
    }

    /// Before the answer is put into its list, so that a row that comes again is the same one.
    pub fn answer(&mut self, query: &Query, answer: &mut Answer) {
        match answer {
            Answer::Playlist(list) => {
                for row in &mut list.items {
                    self.content(&mut row.content);
                }
            }
            Answer::Tracks(page) => {
                for track in &mut page.items {
                    self.track(track);
                }
            }
            Answer::Track(track) => {
                self.track(track);
            }
            Answer::Recents(history) => self.history(history),
            // These come from the files themselves.
            Answer::Collection(_) => self.wanted |= matches!(query, Query::Collection(Collection::Local, _)),
            // Its row for them says how many there are.
            Answer::Library(_) => self.wanted |= matches!(query, Query::Library(view, _) if view.local),
            _ => {}
        }
    }

    pub fn queue(&mut self, queue: &mut Queue) {
        self.rows(&mut queue.upcoming);
        if let Some(history) = &mut queue.history {
            self.rows(history);
        }
    }

    fn rows(&mut self, rows: &mut Arc<[QueueRow]>) {
        if rows.iter().any(|row| row.item.uri().kind() == UriKind::Local) {
            for row in Arc::make_mut(rows) {
                self.content(&mut row.item);
            }
        }
    }

    pub fn playing(&mut self, playing: &mut Option<Arc<crate::player::Playing>>) {
        let Some(playing) = playing.as_mut().filter(|p| p.item.uri().kind() == UriKind::Local) else { return };
        let mut new = (**playing).clone();
        if self.content(&mut new.item) {
            if let PlaylistItemContent::Track(track) = &mut new.item {
                // It is heard, so it can be paused, even if its file was taken away a moment ago.
                track.playable = true;
            }
            *playing = Arc::new(new);
        }
    }
}

fn is_or_has_local(entry: &Entry) -> bool {
    entry.item.uri.kind() == UriKind::Local || entry.children.iter().any(is_or_has_local)
}

impl Store {
    /// There are other songs on this PC than before. Every row keeps its place.
    pub(crate) fn local_files(&mut self, songs: Arc<LocalSongs>, player: &mut Player) {
        let first = match &self.local.songs {
            Some(old) if Arc::ptr_eq(old, &songs) => return,
            old => old.is_none(),
        };
        let old = self.local.songs.replace(songs.clone());
        let local = &mut self.local;
        let is_other = |uri: &Uri| uri.kind() == UriKind::Local && songs.concern(old.as_deref(), uri);
        // Before the first look the files themselves were asked. Only one that was not found then may be there now.
        let audio = &mut self.audio;
        match first {
            true => audio.files_changed(|song, known| !known && !songs.find(song).is_empty()),
            false => audio.files_changed(|song, _| is_other(song)),
        }
        let shown: Vec<Uri> = self.shapes.entries_mut().map(|(song, _)| song.clone()).filter(is_other).collect();
        shown.iter().for_each(|song| self.shapes.outdate(song));
        let is_row = |row: &PlaylistItem| is_other(row.content.uri());
        let is_track = |track: &Track| is_other(&track.uri);
        for list in self.playlists.values_mut() {
            list.rows.change_rows(is_row, |row| local.content(&mut row.content));
        }
        for list in self.liked.values_mut() {
            list.rows.change_rows(is_track, |track| local.track(track));
        }
        for track in self.tracks.values_mut().chain(self.artist_saved_songs.values_mut().flatten()) {
            local.track(track);
        }
        self.recents.values_mut().for_each(|history| local.history(history));
        local.queue(&mut player.queue);
        local.playing(&mut player.playing);
        // The page that has caused the first look shows what it found.
        if !first {
            self.collections.outdate(&Collection::Local);
        }
        // Thousands of songs take a while to be forgotten, and this is the thread that draws.
        if old.is_some() {
            let _ = std::thread::Builder::new().name("gravify-forget".into()).spawn(move || drop(old));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feeds::Filter;
    use crate::music::Order;
    use crate::player::Playing;
    use crate::{App, Effect, Event, PlayingKind, QueueSource, Report, SavedPanels};
    use gravify_model::{local::described, ImageSet, Page, Playlist};

    const HERE: &str = "spotify:local:Fern:Moss:Green+Year:61";
    const GONE: &str = "spotify:local:Elm:Oak:Blue+Year:70";

    fn uri(text: &str) -> Uri {
        Uri::parse(text).unwrap()
    }

    fn app() -> App {
        let mut app = App::new(1920, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        app
    }

    /// As the runtime tells it when these files are in the folders.
    fn files(addresses: &[&str]) -> Event {
        let song = |address: &&str| Track {
            playable: true,
            images: ImageSet::named("local-cover:1", None),
            duration_ms: described(uri(address), "").duration_ms + 500,
            ..described(uri(address), "")
        };
        Event::LocalFiles(Arc::new(LocalSongs::new(addresses.iter().map(song))))
    }

    fn content(address: &str) -> PlaylistItemContent {
        PlaylistItemContent::Track(Box::new(described(uri(address), "")))
    }

    fn row(address: &str) -> PlaylistItem {
        let content = content(address);
        PlaylistItem { uid: address.into(), added_at: None, added_by: None, content, mix: Default::default() }
    }

    fn list() -> Uri {
        Uri::playlist("p")
    }

    fn arrive(app: &mut App, items: Vec<PlaylistItem>) -> Vec<Effect> {
        let (query, total_count) = (Query::Playlist(list(), 0), items.len() as u64);
        app.act(crate::Action::Want(query.clone()), 1.);
        let page = Playlist { uri: list(), items, total_count, ..Playlist::default() };
        app.handle(Event::Answer(query, Ok(Answer::Playlist(Box::new(page)))), 1.)
    }

    fn shown(app: &App) -> Vec<(bool, u64, bool)> {
        let rows = &app.store.playlists.view(&list()).ready().unwrap().rows;
        let song = |t: &Track| (t.playable, t.duration_ms, !t.images.is_empty());
        rows.loaded().map(|(_, row)| song(row.content.as_track().unwrap())).collect()
    }

    /// The row in a playlist, before the folders were looked through, after that, and when the file is taken away.
    #[test]
    fn a_row_of_a_playlist_comes_alive_and_goes_gray_again() {
        let mut app = app();
        let asks = arrive(&mut app, vec![row(HERE), row(GONE)]);
        assert!(asks.contains(&Effect::LookForLocalFiles), "nobody looks for the files: {asks:?}");
        let places = |app: &App| app.store.playlists.view(&list()).ready().unwrap().rows.version();
        let (gray, alive, before) = ((false, 61_000, false), (true, 61_500, true), places(&app));
        assert_eq!(shown(&app), [gray, (false, 70_000, false)]);
        assert!(!app.handle(files(&[HERE]), 2.).contains(&Effect::LookForLocalFiles), "once is enough");
        assert_eq!(shown(&app), [alive, (false, 70_000, false)]);
        app.handle(files(&[]), 3.);
        assert_eq!(shown(&app), [gray, (false, 70_000, false)]);
        app.handle(files(&[GONE, HERE]), 4.);
        assert_eq!(shown(&app), [alive, (true, 70_500, true)]);
        assert_eq!(places(&app), before, "the list would jump");
        // As the runtime tells it: with what is different since then, also for somebody who has missed one.
        let Event::LocalFiles(both) = files(&[GONE, HERE]) else { unreachable!() };
        app.handle(Event::LocalFiles(both.clone()), 5.);
        let one = Arc::new(LocalSongs::after(&both, [described(uri(GONE), "")]));
        app.handle(Event::LocalFiles(one.clone()), 6.);
        assert_eq!(shown(&app), [gray, (false, 70_000, false)]);
        let Event::LocalFiles(all) = files(&[GONE, HERE]) else { unreachable!() };
        app.handle(Event::LocalFiles(all), 7.);
        assert_eq!(shown(&app), [alive, (true, 70_500, true)]);
        app.handle(Event::LocalFiles(Arc::new(LocalSongs::after(&one, []))), 8.);
        assert_eq!(shown(&app), [gray, (false, 70_000, false)]);
        app.handle(files(&[HERE]), 9.);
        assert_eq!(shown(&app), [alive, (false, 70_000, false)]);
        // What arrives from now on is right at once.
        arrive(&mut app, vec![row(HERE)]);
        assert_eq!(shown(&app)[0], alive);
    }

    /// The round button: saves, then opens the sheet, and goes back when the server refuses.
    #[test]
    fn a_local_song_is_saved_like_any_other() {
        use crate::{Action, Change, Dialog, Failure, Message};
        let (mut app, song) = (app(), uri(HERE));
        let save = Change::Save { uris: [song.clone()].into(), to: true };
        assert_eq!(app.act(Action::Curate(song.clone()), 1.), [Effect::Change(save.clone())]);
        assert!(app.store.is_curated(&song), "it shows at once");
        app.handle(Event::Changed(save.clone(), Err(Failure::Other)), 1.2);
        assert!(!app.store.is_curated(&song));
        assert_eq!(app.toasts.shown().last().unwrap().text, Message::Failed(Failure::Other));

        let liked = Page { items: vec![described(uri(GONE), "")], total: Some(1), ..Page::default() };
        app.act(Action::Want(Query::LikedSongs(0)), 2.);
        app.handle(Event::Answer(Query::LikedSongs(0), Ok(Answer::Tracks(liked))), 2.);
        app.act(Action::Curate(song.clone()), 20.);
        app.handle(Event::Changed(save, Ok(None)), 20.2);
        let toast = app.toasts.shown().last().unwrap();
        let sheet = Action::ShowDialog(Some(Dialog::Curate(song.clone())));
        assert_eq!((&toast.text, &toast.action), (&Message::AddedToLiked, &Some(sheet)));
        let again = app.act(Action::Want(Query::LikedSongs(0)), 21.);
        assert!(again.contains(&Effect::Fetch(Query::LikedSongs(0))), "the list has one song more: {again:?}");
        app.act(Action::Curate(song.clone()), 22.);
        assert_eq!(app.dialog, Some(Dialog::Curate(song.clone())));

        let remove = Change::Save { uris: [song.clone()].into(), to: false };
        app.act(Action::Do(remove.clone()), 23.);
        app.handle(Event::Changed(remove, Ok(None)), 23.2);
        assert_eq!(app.toasts.shown().last().unwrap().text, Message::RemovedFromLiked);
        assert!(!app.store.is_curated(&song));
    }

    /// In an own playlist and not among the liked ones. The playlist may have come from a program that writes the
    /// address in another way.
    #[test]
    fn a_local_song_in_an_own_playlist_has_the_check_mark() {
        let mut app = app();
        app.store.placed.add(&[uri("spotify:local:It's+Fern:Moss:Green+Year:61")]);
        assert!(app.store.is_curated(&uri("spotify:local:It%27s+Fern:Moss:Green+Year:61")));
        assert!(!app.store.is_curated(&uri(GONE)));
    }

    #[test]
    fn local_songs_are_looked_up_apart_from_the_others_and_again_after_news() {
        let (mut app, song, track) = (app(), uri(HERE), Uri::track("a"));
        let want = || crate::Action::Want(Query::Saved([song.clone(), track.clone()].into()));
        let one = |uri: &Uri| Effect::Fetch(Query::Saved([uri.clone()].into()));
        let both = [one(&track), one(&song)];
        assert_eq!(app.act(want(), 1.), both);
        let saved = |uri: &Uri, to| {
            Event::Answer(Query::Saved([uri.clone()].into()), Ok(Answer::Saved(vec![(uri.clone(), to)])))
        };
        app.handle(saved(&song, true), 1.);
        app.handle(saved(&track, true), 1.);
        assert!(app.store.is_curated(&song) && app.act(want(), 2.).is_empty());
        assert!(app.handle(Event::LibraryChanged, 30.).contains(&Effect::LibraryNews));
        assert_eq!(app.act(want(), 31.), both);
        app.handle(saved(&song, false), 31.);
        assert!(!app.store.is_curated(&song));
    }

    /// The row of the library says how many there are, without anybody opening their page.
    #[test]
    fn the_songs_are_counted_as_soon_as_the_library_has_their_row() {
        for local in [false, true] {
            let mut app = app();
            let query = Query::Library(crate::LibraryView { local, ..Default::default() }, 0);
            app.act(crate::Action::Want(query.clone()), 1.);
            let asks = app.handle(Event::Answer(query, Ok(Answer::Library(Default::default()))), 1.);
            assert_eq!(asks.contains(&Effect::LookForLocalFiles), local);
            assert_eq!(app.store.local_songs(), None);
            app.handle(files(&[HERE, GONE]), 2.);
            assert_eq!(app.store.local_songs(), Some(2));
            app.handle(files(&[HERE]), 3.);
            assert_eq!(app.store.local_songs(), Some(1));
            app.handle(Event::SignedOut, 4.);
            assert_eq!(app.store.local_songs(), Some(1), "nobody tells of them again");
        }
    }

    #[test]
    fn a_list_without_such_songs_looks_for_nothing() {
        let mut app = app();
        let track = PlaylistItemContent::Track(Box::new(Track { uri: Uri::track("a"), ..Track::default() }));
        let asks = arrive(&mut app, vec![PlaylistItem { content: track, ..row(HERE) }]);
        assert!(!asks.contains(&Effect::LookForLocalFiles));
        let rows = |app: &App| app.store.playlists.view(&list()).ready().unwrap().rows.revision();
        let before = rows(&app);
        app.handle(files(&[HERE]), 2.);
        assert_eq!(rows(&app), before, "it would be put in order again for nothing");
    }

    #[test]
    fn a_list_in_order_goes_by_what_the_address_says() {
        let mut app = app();
        arrive(&mut app, vec![row(HERE), row(GONE)]);
        let rows = &app.store.playlists.view(&list()).ready().unwrap().rows;
        let find = |text: &str| {
            let filter = crate::music::Filter { text: text.into(), ..Default::default() };
            Order::build(rows, filter).unwrap().items.iter().map(Uri::to_string).collect::<Vec<_>>()
        };
        assert_eq!(find("fern"), [HERE]);
        assert_eq!(find("oak"), [GONE]);
    }

    #[test]
    fn liked_songs_the_queue_recents_and_the_player_know_the_file_too() {
        let mut app = app();
        app.handle(files(&[HERE]), 0.);
        let song = described(uri(HERE), "");
        let liked = Page { items: vec![song.clone()], total: Some(1), ..Page::default() };
        app.act(crate::Action::Want(Query::LikedSongs(0)), 1.);
        app.handle(Event::Answer(Query::LikedSongs(0), Ok(Answer::Tracks(liked))), 1.);
        assert!(app.store.liked.view(&()).ready().unwrap().rows.get(0).unwrap().playable);

        let card = gravify_model::EntityCard { uri: uri(HERE), kind: UriKind::Local, ..Default::default() };
        let group = Entry { children: vec![card.clone().into()], ..Entry::default() };
        let history = History::new(vec![Recent::Item(Arc::new(card.into())), Recent::Item(Arc::new(group))]);
        app.act(crate::Action::Want(Query::Recents(Filter::All)), 1.);
        app.handle(Event::Answer(Query::Recents(Filter::All), Ok(Answer::Recents(history))), 1.);
        let recents = |app: &App| {
            let has = |e: &Entry| !e.item.images.is_empty();
            let entries = &app.store.recents.view(&Filter::All).ready().unwrap().entries;
            let [Recent::Item(one), Recent::Item(group)] = &entries[..] else { panic!("two entries") };
            (has(one), has(&group.children[0]))
        };
        assert_eq!(recents(&app), (true, true));

        let item = content(HERE);
        let queued = QueueRow { queued_by: None, uid: "1".into(), item: item.clone(), source: QueueSource::User };
        let queue = Queue { upcoming: [queued.clone()].into(), history: Some([queued].into()), ..Queue::default() };
        app.handle(Event::Queue(queue), 1.);
        let playing = Playing { item, uid: "2".into(), kind: PlayingKind::Audio };
        let report = Report { playing: Some(Arc::new(playing)), is_playing: true, ..Report::default() };
        app.handle(Event::Player(Box::new(report)), 1.);
        let heard = |app: &App| {
            let song = |item: &PlaylistItemContent| {
                let track = item.as_track().unwrap();
                (track.playable, !track.images.is_empty())
            };
            let queue = &app.player.queue;
            let rows = [&queue.upcoming[0].item, &queue.history.as_ref().unwrap()[0].item];
            [song(rows[0]), song(rows[1]), song(&app.player.playing.as_ref().unwrap().item)]
        };
        assert_eq!(heard(&app), [(true, true); 3]);

        app.handle(files(&[]), 2.);
        assert!(!app.store.liked.view(&()).ready().unwrap().rows.get(0).unwrap().playable);
        assert_eq!(recents(&app), (false, false));
        // What is heard can still be stopped.
        assert_eq!(heard(&app), [(false, false), (false, false), (true, false)]);
    }
}
