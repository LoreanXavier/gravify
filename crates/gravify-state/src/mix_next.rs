//! The transition to the song that really comes next in a mixed playlist, whether its page is open or not, in order,
//! shuffled or out of the queue. What the service or the owner of the list says about a pair goes before our own choice.

use crate::{App, Effect, Query, QueueSource};
use gravify_model::key_tempo::KeyTempoSetting;
use gravify_model::*;
use std::sync::Arc;

/// So long before a transition the player has opened the next song. A change after that would be heard.
const SETTLED_MS: u64 = 10_000;
/// What the player needs to get a transition ready that starts at once.
const READY_MS: u64 = 3_000;

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    list: Uri,
    songs: [(Uri, Arc<str>, u64); 2],
}

/// Whether the list has recipes and how often they changed, what is known of both songs and how they are played.
type Basis = (bool, u64, [Option<Arc<TrackAudioInfo>>; 2], [KeyTempoSetting; 2]);

#[derive(Clone, Debug, Default)]
pub(crate) struct NextMix {
    pair: Option<Pair>,
    /// What the answer was made of.
    from: Option<Basis>,
    recipe: Option<TransitionRecipe>,
    /// When it was looked at last, and where the song was then.
    seen: (f64, u64),
}

impl NextMix {
    pub(crate) fn recipe(&self) -> Option<((Uri, Uri), TransitionRecipe)> {
        let [a, b] = &self.pair.as_ref()?.songs;
        Some(((a.0.clone(), b.0.clone()), self.recipe.clone()?))
    }
}

impl App {
    /// What is played between two songs of a mixed playlist. The row shows it and the editor opens with it.
    pub fn transition(&self, a: Side, b: Side) -> Option<TransitionRecipe> {
        self.transition_after(a, b, 0)
    }

    fn transition_after(&self, a: Side, b: Side, from_ms: u64) -> Option<TransitionRecipe> {
        if let Some(stored) = a.mix.effective_transition(a.uri, b.uri, b.mix) {
            return Some(stored.clone());
        }
        let audio = |s: &Side| self.store.audio.get(s.uri).map(Arc::as_ref);
        let (tune_a, tune_b) = (self.effective_key_tempo(a.uri), self.effective_key_tempo(b.uri));
        let (a, b) = (Side { audio: audio(&a), tune: tune_a, ..a }, Side { audio: audio(&b), tune: tune_b, ..b });
        auto_mix(&a, &b, from_ms)
    }

    /// The song that plays, the one that comes next in a mixed playlist, and how the one goes over into the other.
    pub fn next_transition(&self) -> Option<(Uri, (Uri, Uri), Option<TransitionRecipe>)> {
        let Pair { list, songs: [a, b] } = self.next_mix.pair.as_ref()?;
        self.store.mixing(list).filter(|m| m.is_active())?;
        Some((list.clone(), (a.0.clone(), b.0.clone()), self.next_mix.recipe.clone()))
    }

    /// Looks whether something about the next transition has changed, and asks for what is missing about its two songs.
    pub(crate) fn follow_mix(&mut self, now: f64, out: &mut Vec<Effect>) {
        let list = self.player.context.as_ref().map(|c| &c.uri).filter(|u| u.kind() == UriKind::Playlist);
        let next = self.player.queue.upcoming.first().filter(|r| r.source != QueueSource::Autoplay);
        let here = self.player.plays_here() && self.settings.automix;
        let (Some(list), Some(a), Some(b), true) = (list, self.player.playing.clone(), next.cloned(), here) else {
            self.next_mix = NextMix::default();
            return;
        };
        let list = list.clone();
        let songs = [
            (a.item.uri().clone(), a.uid.clone(), a.item.duration_ms()),
            (b.item.uri().clone(), b.uid.clone(), b.item.duration_ms()),
        ];
        let pair = Some(Pair { list: list.clone(), songs });
        let same = self.next_mix.pair == pair;
        let there = self.store.mixes.touch(&list, now);
        if !same && !there && self.store.want(&Query::Mix(list.clone()), now) {
            out.push(Effect::Fetch(Query::Mix(list.clone())));
        }
        let at = self.player.position_ms(now);
        let (then, was) = self.next_mix.seen;
        // Nobody plays more than twice as fast.
        let jumped = at.saturating_add(1_000) < was || at as f64 > was as f64 + (now - then) * 2_200.0 + 1_500.0;
        self.next_mix.seen = (now, at);
        let uris = [a.item.uri(), b.item.uri()];
        let mixed = self.store.mixing(&list).is_some_and(|m| m.is_active());
        if mixed {
            self.store.audio.want_outlines(&uris);
        }
        let known = uris.map(|u| self.store.audio.get(u).cloned());
        let from = Some((mixed, self.mix_changes, known, uris.map(|u| self.effective_key_tempo(u))));
        if same && !jumped && self.next_mix.from == from {
            return;
        }
        let before = self.next_mix.recipe.take().filter(|_| same && !jumped);
        let settled = |r: &TransitionRecipe| {
            r.ours && r.overlap.as_ref().is_some_and(|o| at.saturating_add(SETTLED_MS) >= o.start_a_ms.max(0) as u64)
        };
        let recipe = if mixed {
            // The list may name a song by another address than the player.
            let (x, y) = (self.store.mix_of(&list, &a.uid), self.store.mix_of(&list, &b.uid));
            let stored = match (x, y) {
                (Some((x, mix)), Some((y, next))) => mix.effective_transition(x, y, next),
                _ => self.store.transition_between(&list, uris[0], uris[1]),
            };
            let addressed = |mut recipe: TransitionRecipe| {
                if let Some(o) = &mut recipe.overlap {
                    (o.track_a_uri, o.track_b_uri) = (uris[0].as_str().into(), uris[1].as_str().into());
                }
                recipe
            };
            stored.cloned().map(addressed).or_else(|| {
                let plain = PlaylistItemMix::default();
                let (mix_a, mix_b) = (x.map_or(&plain, |x| x.1), y.map_or(&plain, |y| y.1));
                let from_ms = if at > READY_MS { at.saturating_add(READY_MS) } else { 0 };
                let new = self.transition_after(
                    Side::new(&a.uid, &a.item, mix_a),
                    Side::new(&b.uid, &b.item, mix_b),
                    from_ms,
                )?;
                Some(before.clone().filter(settled).unwrap_or(new))
            })
        } else {
            None
        };
        if recipe != before || !same || jumped {
            self.next_mix_changes += 1;
        }
        self.next_mix = NextMix { pair, from, recipe, seen: (now, at) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::Change;
    use crate::{
        player, Action, Answer, BuiltIn, Event, Failure, PlayingKind, Queue, QueueRow, Report, SavedPanels, Setting,
    };

    const LONG: u64 = 200_000;

    fn list() -> Uri {
        Uri::playlist("mix")
    }

    fn track(id: &str) -> PlaylistItemContent {
        let track = Track { uri: Uri::track(id), name: id.into(), duration_ms: LONG, ..Default::default() };
        PlaylistItemContent::Track(Box::new(track))
    }

    fn lens(rows: Vec<(&str, &str, PlaylistItemMix)>) -> PlaylistLens {
        let items = rows.into_iter().map(|(uid, id, mix)| (Some(uid.into()), Some(Uri::track(id)), mix)).collect();
        PlaylistLens { mix: PlaylistMix { mixed: true, ..Default::default() }, items }
    }

    fn row(uid: &str, id: &str, source: QueueSource) -> QueueRow {
        QueueRow { queued_by: None, uid: uid.into(), item: track(id), source }
    }

    /// Ten seconds of drums at a tempo, over and over, and silence from 190 s on.
    fn audio(id: &str, bpm: f64) -> [Event; 2] {
        let uri = Uri::track(id);
        let beat = 60.0 / bpm;
        let at = |i: i32| f64::from(i) / 50.0;
        let hit = |i: i32| if at(i) < 190.0 { (20.0 + 90.0 * (-(at(i) % beat) * 12.0).exp()) as i32 } else { 0 };
        let lows: Vec<i32> = (0..10_000).map(hit).collect();
        let wave = ThreeBandWaveform {
            sample_window_ms: 20,
            mids: vec![1; lows.len()],
            highs: vec![1; lows.len()],
            lows,
            ..Default::default()
        };
        let key = Some(MusicalKey { camelot: "8A".into(), ..Default::default() });
        let info = TrackAudioInfo { bpm: Some(bpm), key, ..Default::default() };
        [
            Event::Answer(Query::TrackAudio([uri.clone()].into()), Ok(Answer::TrackAudio(vec![(uri.clone(), info)]))),
            Event::Answer(
                Query::TrackWaveforms([uri.clone()].into()),
                Ok(Answer::TrackWaveforms(vec![(uri, wave.with_maxima())])),
            ),
        ]
    }

    struct Stage {
        app: App,
        now: f64,
    }

    impl Stage {
        /// The first song of the list plays. Its page was never opened.
        fn new() -> (Self, Vec<Effect>) {
            let mut app = App::new(1440, &SavedPanels::default());
            app.handle(Event::SignedIn, 0.0);
            let mut s = Self { app, now: 0.0 };
            let mut asked = s.plays("a", 0);
            asked.extend(s.next(row("u-b", "b", QueueSource::Context)));
            (s, asked)
        }

        fn mixed() -> Self {
            let mut s = Self::new().0;
            s.answer(lens(vec![("u-a", "a", Default::default()), ("u-b", "b", Default::default())]));
            s
        }

        fn give(&mut self, event: Event) -> Vec<Effect> {
            self.now += 0.01;
            self.app.handle(event, self.now)
        }

        fn answer(&mut self, lens: PlaylistLens) -> Vec<Effect> {
            self.give(Event::Answer(Query::Mix(list()), Ok(Answer::Mix(Box::new(lens)))))
        }

        /// The page of the list, without the answer that is about its mixing only.
        fn answer_page(&mut self, mixes: [PlaylistItemMix; 2]) {
            let rows = ["a", "b"].into_iter().zip(mixes).map(|(id, mix)| PlaylistItem {
                uid: format!("u-{id}").into(),
                added_at: None,
                added_by: None,
                content: track(id),
                mix: PlaylistItemMix { decorated: true, ..mix },
            });
            let mix = PlaylistMix { mixed: true, ..Default::default() };
            let page = Playlist { uri: list(), total_count: 2, items: rows.collect(), mix, ..Default::default() };
            self.app.act(Action::Want(Query::Playlist(list(), 0)), self.now);
            self.give(Event::Answer(Query::Playlist(list(), 0), Ok(Answer::Playlist(Box::new(page)))));
        }

        fn plays(&mut self, id: &str, position_ms: u64) -> Vec<Effect> {
            let playing = player::Playing { item: track(id), uid: format!("u-{id}").into(), kind: PlayingKind::Audio };
            self.give(Event::Player(Box::new(Report {
                playing: Some(Arc::new(playing)),
                context: Some(player::Context { uri: list(), name: "".into() }),
                is_playing: true,
                duration_ms: LONG,
                position_ms,
                speed: 1.0,
                ..Default::default()
            })))
        }

        fn next(&mut self, row: QueueRow) -> Vec<Effect> {
            self.give(Event::Queue(Queue { upcoming: [row].into(), ..Default::default() }))
        }

        /// Everything about both songs arrives.
        fn known(&mut self, a: (&str, f64), b: (&str, f64)) {
            for event in audio(a.0, a.1).into_iter().chain(audio(b.0, b.1)) {
                self.give(event);
            }
        }

        fn between(&self, a: &str, b: &str) -> Option<TransitionRecipe> {
            self.app.playing_playlist_mix()?.2.get(&(Uri::track(a), Uri::track(b))).cloned()
        }
    }

    fn fetched(effects: &[Effect]) -> Vec<Query> {
        let asked = effects.iter().filter_map(|e| if let Effect::Fetch(q) = e { Some(q.clone()) } else { None });
        asked.filter(|q| matches!(q, Query::Mix(_) | Query::TrackAudio(_) | Query::TrackWaveforms(_))).collect()
    }

    fn overlap(recipe: Option<TransitionRecipe>) -> TransitionOverlap {
        recipe.and_then(|r| r.overlap).expect("a transition")
    }

    #[test]
    fn a_list_whose_page_is_closed_is_mixed_and_everything_is_asked_for_once() {
        let (mut s, asked) = Stage::new();
        let asks = |q: &Query| fetched(&asked).iter().filter(|x| *x == q).count();
        assert_eq!(asks(&Query::Mix(list())), 1, "{asked:?}");
        assert!(s.app.playing_playlist_mix().is_none());
        let both: Arc<[Uri]> = [Uri::track("a"), Uri::track("b")].into();
        let told = s.app.next_mix_changes;
        let asked = s.answer(lens(vec![("u-a", "a", Default::default()), ("u-b", "b", Default::default())]));
        assert_eq!(fetched(&asked), [Query::TrackAudio(both.clone()), Query::TrackWaveforms(both)]);
        assert!(s.app.next_mix_changes > told);
        // Nothing is known about the songs yet, and they are mixed all the same.
        assert!(!overlap(s.between("a", "b")).is_beatmatched);

        let told = s.app.next_mix_changes;
        s.known(("a", 120.0), ("b", 121.0));
        assert!(s.app.next_mix_changes > told, "the player has to hear of it");
        let o = overlap(s.between("a", "b"));
        assert!(o.is_beatmatched && o.duration_ms > 15_000, "{o:?}");

        let told = s.app.next_mix_changes;
        for n in 1..50 {
            assert_eq!(fetched(&s.plays("a", n * 1_000)), [], "asked again");
            s.now += 1.0;
        }
        assert_eq!(s.app.next_mix_changes, told, "nothing has changed");
    }

    #[test]
    fn a_shuffled_or_queued_song_is_mixed_as_well_and_one_after_the_end_of_the_list_is_not() {
        let mut s = Stage::mixed();
        s.next(row("u-x", "x", QueueSource::Context));
        s.known(("a", 120.0), ("x", 119.0));
        assert!(overlap(s.between("a", "x")).is_beatmatched);
        assert!(s.between("a", "b").is_none());
        s.next(row("q-1", "q", QueueSource::User));
        assert!(s.between("a", "q").is_some());
        // It is skipped, and the queue goes back to the list.
        s.plays("q", 0);
        s.next(row("u-b", "b", QueueSource::Context));
        assert!(s.between("q", "b").is_some());
        s.next(row("r-1", "r", QueueSource::Autoplay));
        assert!(s.between("q", "r").is_none());
    }

    #[test]
    fn what_was_set_by_hand_or_by_the_service_stays() {
        let set = |id: &str, hand: bool| {
            let overlap = TransitionOverlap {
                start_a_ms: 198_000,
                duration_ms: 1_000,
                track_a_uri: Uri::track(id).as_str().into(),
                track_b_uri: Uri::track("b").as_str().into(),
                ..Default::default()
            };
            let recipe = TransitionRecipe { overlap: Some(overlap), is_overlap_override: hand, ..Default::default() };
            let (hand, service) = if hand { (Some(recipe), None) } else { (None, Some(recipe)) };
            PlaylistItemMix { transition: hand, backend_auto_transition: service, ..Default::default() }
        };
        for hand in [true, false] {
            let mut s = Stage::new().0;
            s.answer(lens(vec![("u-a", "a", set("a", hand)), ("u-b", "b", Default::default())]));
            s.known(("a", 120.0), ("b", 121.0));
            assert_eq!(overlap(s.between("a", "b")).start_a_ms, 198_000);
            // The list has the song under another address than the player.
            let mut s = Stage::new().0;
            s.answer(lens(vec![("u-a", "old", set("old", hand)), ("u-b", "b", Default::default())]));
            let o = overlap(s.between("a", "b"));
            assert_eq!(o.start_a_ms, 198_000);
            // Our own player looks whether it is about its two songs.
            assert_eq!((&*o.track_a_uri, &*o.track_b_uri), (Uri::track("a").as_str(), Uri::track("b").as_str()));
        }
        // The player has the song under an id that the list does not know, as after a restart, or out of the queue.
        for hand in [true, false] {
            let mut s = Stage::new().0;
            s.answer(lens(vec![("other-a", "a", set("a", hand)), ("other-b", "b", Default::default())]));
            s.known(("a", 120.0), ("b", 121.0));
            assert_eq!(overlap(s.between("a", "b")).start_a_ms, 198_000);
        }
        // Only the page is there, and what it says about mixing.
        for hand in [true, false] {
            let mut s = Stage::new().0;
            s.answer_page([set("a", hand), Default::default()]);
            s.known(("a", 120.0), ("b", 121.0));
            assert_eq!(overlap(s.between("a", "b")).start_a_ms, 198_000);
        }
        let not = PlaylistItemMix { not_mixable: Some(NotMixableReason::OptOut), ..Default::default() };
        let mut s = Stage::new().0;
        s.answer_page([not.clone(), Default::default()]);
        assert!(s.between("a", "b").is_none());
        let mut s = Stage::new().0;
        s.answer(lens(vec![("u-a", "a", not), ("u-b", "b", Default::default())]));
        assert!(s.between("a", "b").is_none());
    }

    #[test]
    fn what_comes_too_late_changes_nothing_that_the_player_has_prepared() {
        let mut s = Stage::mixed();
        let first = overlap(s.between("a", "b"));
        s.now += 180.0;
        s.plays("a", first.start_a_ms as u64 - 5_000);
        s.known(("a", 120.0), ("b", 121.0));
        assert_eq!(overlap(s.between("a", "b")), first);

        // Nor does a page that somebody opens meanwhile, not even right before the transition begins.
        for before in [5_000, 2_000, 500] {
            let mut s = Stage::mixed();
            s.known(("a", 120.0), ("b", 121.0));
            let kept = overlap(s.between("a", "b"));
            let at = kept.start_a_ms as u64 - before;
            s.now += at as f64 / 1000.0;
            s.plays("a", at);
            let other = Uri::playlist("other");
            s.app.act(Action::Want(Query::Mix(other.clone())), s.now);
            s.give(Event::Answer(Query::Mix(other), Ok(Answer::Mix(Box::default()))));
            assert_eq!(overlap(s.between("a", "b")), kept, "{before} ms before it");
        }

        // Early enough it is made anew, and never at a place that is over.
        let mut s = Stage::mixed();
        s.now += 165.0;
        s.plays("a", 165_000);
        s.known(("a", 120.0), ("b", 121.0));
        let o = overlap(s.between("a", "b"));
        assert!(o.is_beatmatched && o.start_a_ms >= 168_000, "{o:?}");
    }

    #[test]
    fn a_jump_towards_the_end_gets_what_still_fits() {
        let mut s = Stage::mixed();
        s.known(("a", 120.0), ("b", 121.0));
        let whole = overlap(s.between("a", "b"));
        s.plays("a", 180_000);
        let o = overlap(s.between("a", "b"));
        assert!(o.start_a_ms >= 183_000 && o.start_a_ms > whole.start_a_ms, "{o:?}");
        s.plays("a", 20_000);
        assert_eq!(overlap(s.between("a", "b")), whole);
    }

    #[test]
    fn another_tempo_of_the_listener_changes_the_transition() {
        let mut s = Stage::mixed();
        s.known(("a", 120.0), ("b", 140.0));
        assert!(!overlap(s.between("a", "b")).is_beatmatched);
        let told = s.app.next_mix_changes;
        s.app.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::KeyTempo, true))), s.now);
        let setting = KeyTempoSetting { tempo: 0.86, ..KeyTempoSetting::NEUTRAL };
        let intent = crate::key_tempo::Intent::SetSong { uri: Uri::track("b"), setting };
        s.app.act(Action::KeyTempo(intent), s.now);
        assert!(s.app.next_mix_changes > told);
        assert!(overlap(s.between("a", "b")).is_beatmatched);
    }

    #[test]
    fn a_question_that_failed_is_not_asked_for_with_every_report() {
        let (mut s, _) = Stage::new();
        s.give(Event::Answer(Query::Mix(list()), Err(Failure::Other)));
        for n in 1..100 {
            assert_eq!(fetched(&s.plays("a", n * 100)), []);
        }
    }

    /// The question for the list is 15 minutes old at the end of a long song, or of a pause.
    #[test]
    fn a_list_that_plays_is_not_forgotten() {
        let mut s = Stage::mixed();
        s.known(("a", 120.0), ("b", 121.0));
        let first = overlap(s.between("a", "b"));
        for _ in 0..40 {
            s.now += 60.0;
            s.plays("a", 1_000);
        }
        assert_eq!(s.between("a", "b").and_then(|r| r.overlap), Some(first));
    }

    #[test]
    fn nothing_is_asked_for_while_mixing_is_turned_off() {
        let mut app = App::new(1440, &SavedPanels::default());
        app.settings.automix = false;
        app.handle(Event::SignedIn, 0.0);
        let mut s = Stage { app, now: 0.0 };
        let mut asked = s.plays("a", 0);
        asked.extend(s.next(row("u-b", "b", QueueSource::Context)));
        asked.extend(s.answer(lens(vec![("u-a", "a", Default::default()), ("u-b", "b", Default::default())])));
        assert_eq!(fetched(&asked), []);
        s.app.settings.automix = true;
        assert_eq!(fetched(&s.plays("a", 10)), [Query::Mix(list())]);
    }

    /// One question for the list and two for each song that comes next, however long the list is.
    #[test]
    fn a_list_of_5000_songs_asks_no_more_than_a_short_one() {
        let ids: Vec<(String, String)> = (0..5_000).map(|n| (format!("u-s{n}"), format!("s{n}"))).collect();
        let (mut s, _) = Stage::new();
        s.plays("s0", 0);
        s.next(row("u-s1", "s1", QueueSource::Context));
        let rows = ids.iter().map(|(uid, id)| (uid.as_str(), id.as_str(), PlaylistItemMix::default())).collect();
        let mut asked = fetched(&s.answer(lens(rows)));
        assert_eq!(asked.len(), 2, "{asked:?}");
        let whole = s.app.mix_changes;
        for n in 1..60 {
            let (now, then) = (format!("s{n}"), format!("s{}", n + 1));
            asked.extend(fetched(&s.plays(&now, 0)));
            asked.extend(fetched(&s.next(row(&format!("u-{then}"), &then, QueueSource::Context))));
            s.known((&now, 120.0), (&then, 121.0));
            let (_, pair, recipe) = s.app.next_transition().unwrap();
            assert_eq!((pair.0.id(), pair.1.id()), (now.as_str(), then.as_str()));
            assert!(overlap(recipe).is_beatmatched);
        }
        assert_eq!(asked.len(), 2 * 60);
        assert_eq!(s.app.mix_changes, whole, "the player is not told all of the list with every song");
    }

    #[test]
    fn a_long_list_leaves_no_heap_of_waveforms() {
        let mut s = Stage::mixed();
        for n in 0..12 {
            let (a, b) = (format!("s{n}"), format!("s{}", n + 1));
            s.plays(&a, 0);
            s.next(row(&format!("u-{b}"), &b, QueueSource::Context));
            s.known((&a, 120.0), (&b, 120.0));
        }
        let infos: Vec<_> = (0..=12).filter_map(|n| s.app.store.audio.get(&Uri::track(&format!("s{n}")))).collect();
        assert_eq!(infos.len(), 13);
        assert!(infos.iter().all(|i| i.outline.is_some()));
        assert!(infos.iter().filter(|i| i.waveform.is_some()).count() <= 4);
        assert!(s.app.store.audio.misses_waveform(&Uri::track("s0")), "the column asks for it when it is shown");
    }
}
