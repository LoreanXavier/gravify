//! Shuffle of each list, as the account keeps it. Behavior: `docs/spec/list-shuffle.md`.

use crate::{Action, App, Change, Command, Effect, Failure, Message, Query, Shuffle};
use gravify_model::{shuffle::MOST, ListShuffle, Uri, UriKind};
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
struct Choice {
    on: bool,
    smart: bool,
    /// The one with the lowest number was changed longest ago.
    at: i64,
    /// Changed while the choices were asked for. The answer may be from before that.
    newer: bool,
}

impl Choice {
    fn mode(self) -> Shuffle {
        match (self.on, self.smart) {
            (false, _) => Shuffle::Off,
            (true, false) => Shuffle::On,
            (true, true) => Shuffle::Smart,
        }
    }
}

/// A choice that was made here and that the server does not have yet.
#[derive(Clone, Copy)]
struct Edit {
    to: Shuffle,
    /// A request is on its way, perhaps for the press before this one.
    sent: bool,
}

#[derive(Default)]
pub struct Choices {
    known: HashMap<Uri, Choice>,
    edits: HashMap<Uri, Edit>,
    /// The account has said which there are, now or the last time. A list without one is off then.
    complete: bool,
}

impl Choices {
    /// `None` as long as nobody knows.
    fn of(&self, list: &Uri) -> Option<Shuffle> {
        let edit = self.edits.get(list).map(|e| e.to);
        edit.or_else(|| self.known.get(list).map(|c| c.mode())).or(self.complete.then_some(Shuffle::Off))
    }

    /// The choices of the account, the one that was changed last first.
    pub(crate) fn arrived(&mut self, all: Vec<ListShuffle>) {
        self.known.retain(|_, c| std::mem::take(&mut c.newer));
        self.fill(all);
    }

    /// Those that are known already are newer.
    fn fill(&mut self, all: Vec<ListShuffle>) {
        for (i, one) in all.into_iter().take(MOST).enumerate() {
            let (on, smart) = (one.on == Some(true), one.smart == Some(true));
            self.known.entry(one.list).or_insert(Choice { on, smart, at: -(i as i64), newer: false });
        }
        self.complete = true;
        self.make_room();
    }

    pub(crate) fn seed(&mut self, all: Vec<ListShuffle>) {
        if !self.complete {
            self.fill(all);
        }
    }

    fn put(&mut self, one: ListShuffle, asking: bool) {
        let at = self.known.values().map(|c| c.at).max().unwrap_or(0) + 1;
        let c = self.known.entry(one.list).or_default();
        (c.on, c.smart) = (one.on.unwrap_or(c.on), one.smart.unwrap_or(c.smart));
        (c.at, c.newer) = (at, asking);
        self.make_room();
    }

    fn make_room(&mut self) {
        while self.known.len() > MOST {
            let Some(oldest) = self.known.iter().min_by_key(|(_, c)| c.at).map(|(list, _)| list.clone()) else {
                return;
            };
            self.known.remove(&oldest);
        }
    }
}

impl App {
    /// How a list is shuffled: as the player does it while it plays, and as the account has it otherwise. Every button
    /// and every start asks here.
    pub fn shuffle_of(&self, list: &Uri) -> Shuffle {
        if self.plays_list(list) {
            return self.player.shuffle.get();
        }
        self.list_choice(list).unwrap_or_default()
    }

    pub fn plays_list(&self, list: &Uri) -> bool {
        let playing = self.player.context.as_ref().filter(|_| self.player.has_context()).map(|c| &c.uri);
        playing.is_some_and(|p| p == list || p.shuffled_as().is_some_and(|p| Some(p) == list.shuffled_as()))
    }

    /// What a press on the shuffle button of a page chooses. Smart Shuffle is for a playlist that plays.
    pub fn next_shuffle_of(&self, list: &Uri) -> Shuffle {
        match self.shuffle_of(list) {
            Shuffle::Off => Shuffle::On,
            Shuffle::On if list.kind() == UriKind::Playlist && self.plays_list(list) => self.next_shuffle(),
            _ => Shuffle::Off,
        }
    }

    fn list_choice(&self, list: &Uri) -> Option<Shuffle> {
        let choice = self.store.shuffles.of(&list.shuffled_as()?)?;
        // In the official client Liked Songs can have it too.
        let smart = list.kind() == UriKind::Playlist && self.may_smart_shuffle();
        Some(if choice == Shuffle::Smart && !smart { Shuffle::On } else { choice })
    }

    pub(crate) fn set_list_shuffle(&mut self, list: Uri, to: Shuffle, now: f64, out: &mut Vec<Effect>) {
        if self.plays_list(&list) {
            self.apply(Action::SetShuffle(to), now, out);
        } else {
            if self.player.starting(now).is_some_and(|l| list.shuffled_as().as_ref() == Some(l)) {
                self.apply(Action::Player(Command::SetShuffle(to)), now, out);
            }
            self.choose_shuffle(&list, to, out);
        }
    }

    /// The list that plays is shuffled like this from now on, or the one that takes its place in a moment. In somebody
    /// else's Jam the player is not the own one.
    pub(crate) fn choose_for_playing(&mut self, to: Shuffle, now: f64, out: &mut Vec<Effect>) {
        let playing = self.player.starting(now).or(self.player.context.as_ref().map(|c| &c.uri)).cloned();
        if let Some(list) = playing.filter(|_| !self.jam.is_guest()) {
            self.choose_shuffle(&list, to, out);
        }
    }

    /// Counts at once, and is written down for the account.
    pub(crate) fn choose_shuffle(&mut self, list: &Uri, to: Shuffle, out: &mut Vec<Effect>) {
        let Some(list) = list.shuffled_as().filter(|_| self.may_fetch()) else { return };
        if self.store.shuffles.of(&list) != Some(to) {
            self.store.shuffles.edits.entry(list.clone()).or_insert(Edit { to, sent: false }).to = to;
            self.write_list_shuffle(list, out);
        }
    }

    /// One request for a list at a time.
    fn write_list_shuffle(&mut self, list: Uri, out: &mut Vec<Effect>) {
        let online = self.online;
        let waits = |e: &&mut Edit| online && !e.sent;
        if let Some(edit) = self.store.shuffles.edits.get_mut(&list).filter(waits) {
            edit.sent = true;
            let to = edit.to;
            self.start(Change::ListShuffle { list, to }, out);
        }
    }

    /// Those that wait for a connection: there is one.
    pub(crate) fn write_list_shuffles(&mut self, out: &mut Vec<Effect>) {
        let waiting: Vec<_> = self.store.shuffles.edits.keys().cloned().collect();
        waiting.into_iter().for_each(|list| self.write_list_shuffle(list, out));
    }

    /// The connection is back.
    pub(crate) fn list_shuffles_online(&mut self, now: f64, out: &mut Vec<Effect>) {
        self.write_list_shuffles(out);
        self.store.list_shuffles.outdate(&());
        self.apply(Action::Want(Query::ListShuffles), now, out);
    }

    pub(crate) fn list_shuffle_written(
        &mut self,
        list: Uri,
        to: Shuffle,
        result: Result<(), Failure>,
        now: f64,
        out: &mut Vec<Effect>,
    ) {
        let asking = self.store.list_shuffles.is_loading(&());
        let choices = &mut self.store.shuffles;
        let Some(edit) = choices.edits.get_mut(&list) else { return };
        edit.sent = false;
        let wanted = edit.to;
        match result {
            Ok(()) => {
                if wanted == to {
                    choices.edits.remove(&list);
                }
                let (on, smart) = (Some(to != Shuffle::Off), Some(to == Shuffle::Smart));
                choices.put(ListShuffle { list: list.clone(), on, smart }, asking);
                self.write_list_shuffle(list, out);
            }
            // It waits until there is a connection again.
            Err(Failure::Offline) => {}
            Err(failure) => {
                choices.edits.remove(&list);
                let back = choices.of(&list).unwrap_or_default() != wanted;
                if failure == Failure::Other {
                    // It may have arrived all the same.
                    self.store.list_shuffles.outdate(&());
                }
                if back && failure != Failure::SignedOut {
                    self.toasts.show(Message::Failed(failure), None, now);
                }
            }
        }
    }

    /// Somebody has changed it in another program.
    pub(crate) fn list_shuffle_told(&mut self, one: ListShuffle) {
        let asking = self.store.list_shuffles.is_loading(&());
        if self.may_fetch() {
            self.store.shuffles.put(one, asking);
        }
    }

    /// What starts is shuffled as its list is. Who starts it may say something else.
    pub(crate) fn fill_shuffle(&mut self, command: &mut Command, now: f64) {
        let (list, shuffle) = match command {
            Command::PlayContext { uri, shuffle, .. } => (Some(&*uri), shuffle),
            Command::PlayItems { context, shuffle, .. } => (context.as_ref(), shuffle),
            Command::PlayQueued(_) => return self.player.starts(None, now),
            _ => return,
        };
        let next = list.filter(|l| !self.jam.is_guest() && !self.plays_list(l)).and_then(Uri::shuffled_as);
        self.player.starts(next, now);
        // The host of a Jam has other choices, and another device may know more than is known here.
        if shuffle.is_some() || self.jam.is_guest() {
            return;
        }
        let plays_it = list.filter(|l| self.plays_list(l)).map(|_| self.player.shuffle.get());
        let known = plays_it.or_else(|| self.list_choice(list?));
        *shuffle = known.or(self.player.plays_here().then_some(Shuffle::Off));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Event, Report, StartAt};
    use gravify_model::jam::{Member, Session};
    use std::sync::Arc;

    fn list(name: &str) -> Uri {
        Uri::playlist(name)
    }

    fn kept(name: &str, on: bool, smart: bool) -> ListShuffle {
        ListShuffle { list: list(name), on: Some(on), smart: Some(smart) }
    }

    fn app(known: Option<Vec<ListShuffle>>) -> App {
        let mut a = App::new(1200, &Default::default());
        a.handle(Event::SignedIn, 0.);
        if let Some(all) = known {
            a.handle(Event::Answer(Query::ListShuffles, Ok(Answer::ListShuffles(all))), 0.);
        }
        a
    }

    fn plays(a: &mut App, context: &Uri, shuffle: Shuffle, now: f64) {
        let mut report = playing(context);
        report.shuffle = shuffle;
        a.handle(Event::Player(Box::new(report)), now);
    }

    fn playing(context: &Uri) -> Report {
        use crate::player::{Allowed, Context, Playing};
        let item = gravify_model::Track { uri: Uri::track("t"), playable: true, ..Default::default() };
        Report {
            playing: Some(Arc::new(Playing {
                item: gravify_model::PlaylistItemContent::Track(item.into()),
                uid: "u".into(),
                kind: crate::PlayingKind::Audio,
            })),
            context: Some(Context { uri: context.clone(), name: "".into() }),
            is_playing: true,
            duration_ms: 1000,
            allowed: Allowed { shuffle: true, smart_shuffle: true, ..Default::default() },
            ..Default::default()
        }
    }

    fn press(a: &mut App, name: &str, to: Shuffle) -> Vec<Effect> {
        a.act(Action::SetListShuffle { list: list(name), to }, 1.)
    }

    fn write(name: &str, to: Shuffle) -> Effect {
        Effect::Change(Change::ListShuffle { list: list(name), to })
    }

    fn written(a: &mut App, name: &str, to: Shuffle, result: Result<(), Failure>) -> Vec<Effect> {
        a.handle(Event::Changed(Change::ListShuffle { list: list(name), to }, result.map(|()| None)), 2.)
    }

    fn start(a: &mut App, command: Command) -> Option<Shuffle> {
        let out = a.act(Action::Player(command), 3.);
        out.into_iter().find_map(|e| match e {
            Effect::Player(Command::PlayContext { shuffle, .. } | Command::PlayItems { shuffle, .. }) => Some(shuffle),
            _ => None,
        })?
    }

    fn whole(uri: Uri) -> Command {
        Command::PlayContext { uri, start: None, shuffle: None }
    }

    #[test]
    fn every_list_has_its_own_choice_also_while_nothing_plays() {
        let mut a = app(Some(vec![kept("on", true, false), kept("off", false, false)]));
        assert_eq!(a.shuffle_of(&list("on")), Shuffle::On);
        assert_eq!(a.shuffle_of(&list("off")), Shuffle::Off);
        assert_eq!(press(&mut a, "new", Shuffle::On), [write("new", Shuffle::On)]);
        assert_eq!(a.shuffle_of(&list("new")), Shuffle::On, "at once");
        assert_eq!(a.shuffle_of(&list("off")), Shuffle::Off);
        written(&mut a, "new", Shuffle::On, Ok(()));
        assert_eq!(a.shuffle_of(&list("new")), Shuffle::On);
        assert_eq!(a.shuffle_of(&Uri::parse("spotify:user:me:playlist:new").unwrap()), Shuffle::On);
    }

    #[test]
    fn a_list_starts_with_its_choice_from_everywhere() {
        let mut a = app(Some(vec![kept("on", true, false)]));
        assert_eq!(start(&mut a, whole(list("on"))), Some(Shuffle::On));
        assert_eq!(start(&mut a, whole(list("other"))), Some(Shuffle::Off));
        let row = Command::PlayContext { uri: list("on"), start: Some(StartAt::Index(3)), shuffle: None };
        assert_eq!(start(&mut a, row), Some(Shuffle::On));
        let items: Arc<[Uri]> = [Uri::track("a")].into();
        let sorted = |context| Command::PlayItems { context, items: items.clone(), start: 0, shuffle: None };
        assert_eq!(start(&mut a, sorted(Some(list("on")))), Some(Shuffle::On));
        plays(&mut a, &list("on"), Shuffle::On, 4.);
        assert_eq!(start(&mut a, sorted(None)), Some(Shuffle::Off), "single songs are in order");
        assert_eq!(start(&mut a, whole(Uri::parse("spotify:show:s").unwrap())), Some(Shuffle::Off));
        let asked = Command::PlayContext { uri: list("on"), start: None, shuffle: Some(Shuffle::Off) };
        assert_eq!(start(&mut a, asked), Some(Shuffle::Off), "who says it gets it");
    }

    #[test]
    fn the_list_that_plays_follows_the_player_and_the_bar_changes_its_choice() {
        let mut a = app(Some(vec![kept("p", true, false)]));
        plays(&mut a, &list("p"), Shuffle::Off, 1.);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off, "the button says what is heard");
        let out = a.act(Action::SetShuffle(Shuffle::On), 1.);
        assert_eq!(out, [Effect::Player(Command::SetShuffle(Shuffle::On))], "the account says so already");
        let out = press(&mut a, "p", Shuffle::Off);
        assert_eq!(out, [Effect::Player(Command::SetShuffle(Shuffle::Off)), write("p", Shuffle::Off)]);
        // The next one begins before the player has answered.
        plays(&mut a, &list("q"), Shuffle::On, 1.1);
        assert_eq!(a.player.shuffle.get(), Shuffle::On, "that press was for the other list");
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off);
    }

    #[test]
    fn a_refused_choice_goes_back_and_says_so() {
        let mut a = app(Some(vec![]));
        press(&mut a, "p", Shuffle::On);
        written(&mut a, "p", Shuffle::On, Err(Failure::Refused));
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off);
        assert_eq!(a.toasts.shown().last().map(|t| &t.text), Some(&Message::Failed(Failure::Refused)));
    }

    #[test]
    fn one_request_at_a_time_and_the_last_press_wins() {
        let mut a = app(Some(vec![]));
        assert_eq!(press(&mut a, "p", Shuffle::On), [write("p", Shuffle::On)]);
        assert_eq!(press(&mut a, "p", Shuffle::Off), []);
        assert_eq!(press(&mut a, "q", Shuffle::On), [write("q", Shuffle::On)], "other lists do not wait");
        assert_eq!(written(&mut a, "p", Shuffle::On, Ok(())), [write("p", Shuffle::Off)]);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off);
        assert_eq!(written(&mut a, "p", Shuffle::Off, Ok(())), []);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off);
    }

    #[test]
    fn without_a_connection_it_waits() {
        let mut a = app(Some(vec![]));
        a.handle(Event::Online(false), 1.);
        assert_eq!(press(&mut a, "p", Shuffle::On), []);
        assert_eq!(start(&mut a, whole(list("p"))), Some(Shuffle::On), "it counts here");
        let out = a.handle(Event::Online(true), 2.);
        assert_eq!(out.iter().filter(|e| **e == write("p", Shuffle::On)).count(), 1);
        assert!(out.contains(&Effect::Fetch(Query::ListShuffles)), "others may have changed meanwhile");
        written(&mut a, "p", Shuffle::On, Err(Failure::Offline));
        assert_eq!((a.shuffle_of(&list("p")), a.toasts.shown().is_empty()), (Shuffle::On, true));
        // Nobody noticed that the connection was gone, but the server answers again.
        let out = a.handle(Event::Answer(Query::ListShuffles, Ok(Answer::ListShuffles(vec![]))), 3.);
        assert_eq!((out, a.shuffle_of(&list("p"))), (vec![write("p", Shuffle::On)], Shuffle::On));
    }

    #[test]
    fn an_answer_from_before_a_press_does_not_undo_it() {
        let mut a = app(None);
        press(&mut a, "p", Shuffle::On);
        written(&mut a, "p", Shuffle::On, Ok(()));
        a.handle(Event::Answer(Query::ListShuffles, Ok(Answer::ListShuffles(vec![kept("p", false, false)]))), 3.);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::On);
        // The next one is newer.
        a.handle(Event::ListShuffle(kept("p", false, false)), 4.);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off, "changed elsewhere");
    }

    #[test]
    fn what_was_known_the_last_time_counts_until_the_answer() {
        let mut a = app(None);
        assert_eq!(start(&mut a, whole(list("p"))), Some(Shuffle::Off), "nobody knows, so in order");
        a.handle(Event::Seed(Query::ListShuffles, Answer::ListShuffles(vec![kept("p", true, false)])), 0.);
        assert_eq!(start(&mut a, whole(list("p"))), Some(Shuffle::On));
        a.handle(Event::Answer(Query::ListShuffles, Ok(Answer::ListShuffles(vec![]))), 1.);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::Off);
    }

    #[test]
    fn not_more_are_kept_than_the_server_gives() {
        let mut a = app(Some((0..1200).map(|i| kept(&i.to_string(), true, false)).collect()));
        assert_eq!(a.store.shuffles.known.len(), MOST);
        press(&mut a, "new", Shuffle::On);
        written(&mut a, "new", Shuffle::On, Ok(()));
        assert_eq!(a.store.shuffles.known.len(), MOST);
        assert_eq!(a.shuffle_of(&list("new")), Shuffle::On);
        assert_eq!(a.shuffle_of(&list("0")), Shuffle::On);
        assert_eq!(a.shuffle_of(&list("999")), Shuffle::Off, "it was changed longest ago");
    }

    #[test]
    fn another_device_gets_the_choice_or_decides_by_itself() {
        let mut a = app(None);
        let device = crate::Device { active: true, local: false, ..Default::default() };
        a.handle(Event::Devices([device].into()), 0.);
        assert_eq!(start(&mut a, whole(list("p"))), None);
        a.handle(Event::Seed(Query::ListShuffles, Answer::ListShuffles(vec![kept("p", true, true)])), 0.);
        assert_eq!(start(&mut a, whole(list("p"))), Some(Shuffle::On), "Smart Shuffle is only for this PC");
    }

    #[test]
    fn a_guest_of_a_jam_leaves_the_own_choices_alone() {
        let mut a = app(Some(vec![kept("p", true, false)]));
        let me = Member { current: true, ..Default::default() };
        a.jam.session = Some(Session { active: true, members: [me].into(), ..Default::default() }.into());
        plays(&mut a, &list("q"), Shuffle::Off, 1.);
        let out = a.act(Action::SetShuffle(Shuffle::On), 1.);
        assert_eq!(out, [Effect::Player(Command::SetShuffle(Shuffle::On))]);
        assert_eq!(start(&mut a, whole(list("p"))), None, "the host's player goes on as it is");
        assert_eq!(press(&mut a, "p", Shuffle::Off), [write("p", Shuffle::Off)], "the own pages stay free");
    }

    #[test]
    fn smart_shuffle_is_kept_and_offered_only_while_the_playlist_plays() {
        let mut a = app(Some(vec![kept("p", true, true)]));
        a.settings.smart_shuffle = true;
        assert_eq!((a.shuffle_of(&list("p")), a.next_shuffle_of(&list("p"))), (Shuffle::Smart, Shuffle::Off));
        press(&mut a, "q", Shuffle::On);
        assert_eq!(a.next_shuffle_of(&list("q")), Shuffle::Off);
        plays(&mut a, &list("q"), Shuffle::On, 1.);
        assert_eq!(a.next_shuffle_of(&list("q")), Shuffle::Smart);
        plays(&mut a, &Uri::album("a"), Shuffle::On, 1.);
        assert_eq!(a.next_shuffle_of(&Uri::album("a")), Shuffle::Off);
        a.settings.smart_shuffle = false;
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::On);
    }

    #[test]
    fn mixing_an_own_playlist_turns_its_shuffle_off_while_another_one_plays() {
        let mut a = app(Some(vec![kept("p", true, false)]));
        plays(&mut a, &list("q"), Shuffle::On, 1.);
        let action = gravify_model::MixAction::OwnerToggle(true);
        let change = Change::SetPlaylistMix { playlist: list("p"), action, revision: None };
        let out = a.handle(Event::Changed(change, Ok(None)), 2.);
        assert!(out.contains(&write("p", Shuffle::Off)), "{out:?}");
        assert_eq!((a.shuffle_of(&list("p")), a.player.shuffle.get()), (Shuffle::Off, Shuffle::On));
    }

    #[test]
    fn a_press_outlives_the_choices_of_the_last_time_and_an_older_answer() {
        let mut a = app(None);
        press(&mut a, "p", Shuffle::On);
        written(&mut a, "p", Shuffle::On, Ok(()));
        a.handle(Event::Seed(Query::ListShuffles, Answer::ListShuffles(vec![kept("p", false, false)])), 2.5);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::On);
        a.handle(Event::Answer(Query::ListShuffles, Ok(Answer::ListShuffles(vec![kept("p", false, false)]))), 3.);
        assert_eq!(a.shuffle_of(&list("p")), Shuffle::On, "it was asked for before the press");
    }

    /// The account can have it for others too, and the player does it for playlists alone.
    #[test]
    fn what_is_no_playlist_is_shuffled_and_not_smartly() {
        let smart = |list: &Uri| ListShuffle { list: list.clone(), on: Some(true), smart: Some(true) };
        let others = [Uri::liked_songs(), Uri::album("a"), Uri::artist("x")];
        let mut a = app(Some(others.iter().map(smart).collect()));
        a.settings.smart_shuffle = true;
        for list in others {
            assert_eq!(a.shuffle_of(&list), Shuffle::On, "{list}");
            assert_eq!(start(&mut a, whole(list)), Some(Shuffle::On));
        }
    }

    #[test]
    fn a_press_while_the_list_is_on_its_way_counts_for_it() {
        let set = |to| Effect::Player(Command::SetShuffle(to));
        let mut a = app(Some(vec![]));
        start(&mut a, whole(list("p")));
        assert_eq!(press(&mut a, "p", Shuffle::On), [set(Shuffle::On), write("p", Shuffle::On)], "nothing played");
        plays(&mut a, &list("p"), Shuffle::On, 3.5);

        // Another one plays until the next list is there. The bar is about what was just asked for.
        start(&mut a, whole(list("q")));
        assert_eq!(press(&mut a, "q", Shuffle::On), [set(Shuffle::On), write("q", Shuffle::On)]);
        written(&mut a, "q", Shuffle::On, Ok(()));
        assert_eq!(a.act(Action::SetShuffle(Shuffle::Off), 4.), [set(Shuffle::Off), write("q", Shuffle::Off)]);
        assert_eq!(press(&mut a, "r", Shuffle::On), [write("r", Shuffle::On)], "this one was not asked for");
        plays(&mut a, &list("q"), Shuffle::Off, 5.);
        assert_eq!(
            a.act(Action::SetShuffle(Shuffle::On), 6.),
            [set(Shuffle::On)],
            "the last one is still being written"
        );
        written(&mut a, "q", Shuffle::Off, Ok(()));

        // It did not come.
        start(&mut a, whole(list("s")));
        a.handle(Event::PlayerFailed, 7.);
        assert_eq!(press(&mut a, "s", Shuffle::On), [write("s", Shuffle::On)]);
    }
}
