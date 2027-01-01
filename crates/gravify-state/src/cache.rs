//! Answers of the server, kept for a while. An old answer stays on screen while a new one is fetched.

use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No connection.
    Offline,
    NotFound,
    /// The server asks to slow down. The value is the wait it asked for, in seconds.
    Busy(Option<u32>),
    /// The server does not give the answer to this account or program. The same question gets the same answer.
    Refused,
    SignedOut,
    /// The first part of a change was done and the rest was not.
    Unfinished,
    Other,
}

/// Seconds until something is asked for again that has failed `tries` times in a row: each time longer, and never before
/// the server wants it.
pub(crate) fn pause(failure: Failure, tries: u32) -> f64 {
    match failure {
        Failure::NotFound | Failure::SignedOut => f64::INFINITY,
        _ => rest(failure).max(f64::from(2u32.pow(tries.min(6)))),
    }
}

/// Seconds for which the server wants to be left alone, also by everything that is only fetched in advance.
pub(crate) fn rest(failure: Failure) -> f64 {
    match failure {
        Failure::Busy(wait) => wait.map_or(60., f64::from),
        Failure::Refused => 300.,
        _ => 0.,
    }
}

/// Everything that one frame shows is asked for within this time.
const FRAME: f64 = 1.0;

/// How long an answer counts as fresh, and how long it is kept after its page was last shown. In seconds.
#[derive(Clone, Copy, Debug)]
pub struct Keep {
    pub fresh: f64,
    pub unused: f64,
    pub most: usize,
}

#[derive(Clone, Debug)]
struct Entry<V> {
    value: Option<V>,
    /// `value` is from the last run of the program and no answer has taken its place, which nobody was told.
    saved: bool,
    loaded_at: f64,
    used_at: f64,
    loading: bool,
    dirty: bool,
    error: Option<Failure>,
    tries: u32,
    retry_at: f64,
    /// How often in a row a part of the answer was missing, and when that was last so.
    short: u32,
    short_at: f64,
    /// The missing part was asked for so often that only a new reason helps.
    given_up: bool,
}

/// So often a missing part is asked for again by itself, which takes three minutes.
pub(crate) const PART_TRIES: u32 = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View<'a, V> {
    Waiting,
    Ready(&'a V),
    Failed(Failure),
}

impl<'a, V> View<'a, V> {
    pub fn ready(self) -> Option<&'a V> {
        match self {
            View::Ready(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Cache<K, V> {
    entries: HashMap<K, Entry<V>>,
    keep: Keep,
    /// See [`Self::take_due`].
    due: f64,
}

impl<K: Eq + Hash + Clone, V> Cache<K, V> {
    pub fn new(keep: Keep) -> Self {
        Self { entries: HashMap::new(), keep, due: f64::INFINITY }
    }

    pub fn view(&self, key: &K) -> View<'_, V> {
        match self.entries.get(key) {
            Some(Entry { value: Some(v), .. }) => View::Ready(v),
            Some(Entry { error: Some(e), loading: false, .. }) => View::Failed(*e),
            _ => View::Waiting,
        }
    }

    /// What is there is what the server said a moment ago, and nothing has changed since as far as anybody knows. Also when
    /// it could not describe a part of it: nobody can wait for that.
    pub fn is_fresh(&self, key: &K, now: f64) -> bool {
        self.entries.get(key).filter(|e| e.value.is_some() && !e.loading).is_some_and(|e| {
            let half = e.error.is_none() && e.retry_at > now && (e.given_up || now - e.short_at < self.keep.fresh);
            half || now - e.loaded_at < self.keep.fresh
        })
    }

    /// Something has changed since it was read, and the new answer is not there yet.
    pub fn is_outdated(&self, key: &K) -> bool {
        self.entries.get(key).is_some_and(|e| e.loaded_at == f64::NEG_INFINITY)
    }

    pub(crate) fn is_loading(&self, key: &K) -> bool {
        self.entries.get(key).is_some_and(|e| e.loading)
    }

    pub fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.entries.get_mut(key)?.value.as_mut()
    }

    pub(crate) fn entries_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.entries.iter_mut().filter_map(|(k, e)| Some((k, e.value.as_mut()?)))
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.values().filter_map(|e| e.value.as_ref())
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.entries.values_mut().filter_map(|e| e.value.as_mut())
    }

    /// The page shows `key`. True when a request has to be sent for it.
    pub fn want(&mut self, key: &K, now: f64) -> bool {
        if !self.entries.contains_key(key) {
            self.make_room();
        }
        let e = self.entries.entry(key.clone()).or_insert_with(|| Entry {
            value: None,
            saved: false,
            loaded_at: f64::NEG_INFINITY,
            used_at: now,
            loading: false,
            dirty: false,
            error: None,
            tries: 0,
            retry_at: f64::NEG_INFINITY,
            short: 0,
            short_at: f64::NEG_INFINITY,
            given_up: false,
        });
        e.used_at = now;
        let send = !e.loading && now - e.loaded_at >= self.keep.fresh && now >= e.retry_at;
        if send {
            e.loading = true;
            e.dirty = false;
        } else if !e.loading && (e.value.is_none() || e.short > 0 && e.retry_at > now) {
            self.due = self.due.min(e.retry_at);
        }
        send
    }

    /// When `key` may be asked for again after a failure, also if it still shows what was there before.
    pub(crate) fn again_at(&self, key: &K, now: f64) -> f64 {
        let failed = self.entries.get(key).filter(|e| !e.loading && e.error.is_some() && e.retry_at > now);
        failed.map_or(f64::INFINITY, |e| e.retry_at)
    }

    /// The first time at which something may be asked for again that was wanted since the last call, failed and has
    /// nothing to show. What was not wanted is not on the screen.
    pub(crate) fn take_due(&mut self) -> f64 {
        std::mem::replace(&mut self.due, f64::INFINITY)
    }

    /// It will probably be shown soon. True when it has to be fetched. It has to make room before what was really shown.
    pub fn prepare(&mut self, key: &K, now: f64) -> bool {
        if self.entries.contains_key(key) {
            return false;
        }
        let send = self.want(key, now);
        if let Some(e) = self.entries.get_mut(key) {
            e.used_at = now - self.keep.unused * 0.5;
        }
        send
    }

    /// Seeds a cached startup snapshot so the first frame shows data immediately while the next `want` still
    /// refreshes it from the server. Does nothing if a ready value is already present.
    pub fn seed(&mut self, key: &K, value: V, now: f64) {
        if let Some(e) = self.entries.get_mut(key) {
            if e.value.is_none() {
                e.value = Some(value);
                e.saved = true;
                e.used_at = now;
            }
            return;
        }
        self.make_room();
        self.entries.insert(
            key.clone(),
            Entry {
                value: Some(value),
                saved: true,
                loaded_at: f64::NEG_INFINITY,
                used_at: now,
                loading: false,
                dirty: false,
                error: None,
                tries: 0,
                retry_at: f64::NEG_INFINITY,
                short: 0,
                short_at: f64::NEG_INFINITY,
                given_up: false,
            },
        );
    }

    /// True once when what is shown is from the last run and could not be renewed: it failed twice, or it may not be
    /// tried again soon. A single failure is often gone after two seconds.
    pub(crate) fn take_outdated(&mut self, key: &K, now: f64) -> bool {
        let failed = |e: &&mut Entry<V>| e.saved && e.error.is_some() && !e.loading && e.retry_at - now > 3.;
        self.entries.get_mut(key).filter(failed).map(|e| e.saved = false).is_some()
    }

    /// When something from the last run may be asked for again, until [`Self::take_outdated`] has told about it.
    pub(crate) fn saved_due(&self, key: &K, now: f64) -> Option<f64> {
        let e = self.entries.get(key).filter(|e| e.saved && e.error.is_some() && !e.loading)?;
        Some(e.retry_at).filter(|at| at.is_finite() && *at > now)
    }

    /// Without an entry the page is long gone and the answer is dropped.
    pub fn fill(&mut self, key: &K, answer: Result<V, Failure>, now: f64) {
        self.fill_with(key, answer, now, |_, new| new);
    }

    /// Like `fill`, and lets the old value and the new one be combined.
    pub fn fill_with(&mut self, key: &K, answer: Result<V, Failure>, now: f64, join: impl FnOnce(V, V) -> V) {
        let Some(e) = self.entries.get_mut(key) else { return };
        if !e.loading {
            return;
        }
        (e.loading, e.given_up) = (false, false);
        let dirty = std::mem::take(&mut e.dirty);
        match answer {
            Ok(new) => {
                if dirty && e.value.is_some() {
                    e.loaded_at = f64::NEG_INFINITY;
                } else {
                    e.value = Some(match e.value.take() {
                        Some(old) => join(old, new),
                        None => new,
                    });
                    e.saved = false;
                    e.loaded_at = if dirty { f64::NEG_INFINITY } else { now };
                }
                e.error = None;
                e.tries = 0;
                e.retry_at = f64::NEG_INFINITY;
            }
            Err(failure) => {
                e.error = Some(failure);
                if dirty {
                    e.retry_at = f64::NEG_INFINITY;
                } else {
                    e.tries = e.tries.saturating_add(1);
                    e.retry_at = now + pause(failure, e.tries);
                }
            }
        }
    }

    /// The answer came, but the server could not fill a part of it. It is asked for again: after two seconds, and then
    /// each time later, until it is given up. An old one that is due at once stays so: something has changed since.
    pub(crate) fn lacks_a_part(&mut self, key: &K, now: f64) {
        // Of some answers nothing is left without that part, and they count as failed. After any other failure the server
        // may want more rest than this.
        let due = |e: &&mut Entry<V>| match e.error {
            Some(Failure::Other) => e.retry_at > now,
            Some(_) => false,
            None => e.retry_at <= now && e.loaded_at > f64::NEG_INFINITY,
        };
        let Some(e) = self.entries.get_mut(key).filter(|e| !e.loading).filter(due) else { return };
        if now - e.short_at > 5. * 60. {
            e.short = 0;
        }
        (e.short, e.short_at) = (e.short.saturating_add(1), now);
        e.loaded_at = f64::NEG_INFINITY;
        e.given_up = e.short > PART_TRIES;
        e.retry_at = if e.given_up { f64::INFINITY } else { now + pause(Failure::Other, e.short) };
    }

    /// A page is opened. What was given up gets one more try, or all of them if it was not shown for a while. With `ago`
    /// not so what was given up less than so many seconds before it was shown last.
    pub(crate) fn opened(&mut self, ago: Option<f64>) {
        // The last answer may have come when its page was closed already.
        let old = |e: &&mut Entry<V>| e.given_up && ago.is_none_or(|ago| e.used_at - e.short_at >= ago);
        for e in self.entries.values_mut().filter(old) {
            (e.given_up, e.retry_at, e.short_at) = (false, f64::NEG_INFINITY, e.used_at);
        }
    }

    /// All values, with the time at which each was shown last.
    pub(crate) fn shown_mut(&mut self) -> impl Iterator<Item = (f64, &mut V)> {
        self.entries.values_mut().filter_map(|e| Some((e.used_at, e.value.as_mut()?)))
    }

    /// The next `want` fetches it again. What is there stays visible.
    pub fn outdate(&mut self, key: &K) {
        if let Some(e) = self.entries.get_mut(key) {
            e.loaded_at = f64::NEG_INFINITY;
            e.retry_at = f64::NEG_INFINITY;
            if e.loading {
                e.dirty = true;
            }
        }
    }

    /// It was changed here. An answer that is on its way may be from before that, so it is asked for once more.
    pub(crate) fn changed_here(&mut self, key: &K) {
        if let Some(e) = self.entries.get_mut(key).filter(|e| e.loading) {
            e.dirty = true;
        }
    }

    pub fn outdate_all(&mut self) {
        for e in self.entries.values_mut() {
            e.loaded_at = f64::NEG_INFINITY;
            e.retry_at = f64::NEG_INFINITY;
            if e.loading {
                e.dirty = true;
            }
        }
    }

    /// The connection is back, or the user pressed "Try again".
    pub fn retry(&mut self) {
        for e in self.entries.values_mut() {
            (e.retry_at, e.short, e.given_up) = (f64::NEG_INFINITY, 0, false);
        }
    }

    pub fn remove(&mut self, key: &K) {
        self.entries.remove(key);
    }

    /// It is still used, however old it is. False if it is not there.
    pub fn touch(&mut self, key: &K, now: f64) -> bool {
        self.entries.get_mut(key).filter(|e| e.value.is_some()).map(|e| e.used_at = now).is_some()
    }

    /// Drops what has not been shown for a while. What the last frame showed, at `drawn_at`, is still on the screen,
    /// or comes back with the window: nothing is drawn while that is minimized or stands still.
    pub fn sweep(&mut self, now: f64, drawn_at: f64) {
        let unused = self.keep.unused;
        let shown = drawn_at - FRAME..=drawn_at;
        self.entries.retain(|_, e| e.loading || now - e.used_at < unused || shown.contains(&e.used_at));
    }

    fn make_room(&mut self) {
        while self.entries.len() >= self.keep.most.max(1) {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| !e.loading)
                .min_by(|a, b| a.1.used_at.total_cmp(&b.1.used_at))
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => self.entries.remove(&k),
                None => break,
            };
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(most: usize) -> Cache<u32, &'static str> {
        Cache::new(Keep { fresh: 10.0, unused: 100.0, most })
    }

    #[test]
    fn asks_once_and_again_when_old_while_showing_the_old_answer() {
        let mut c = cache(9);
        assert!(c.want(&1, 0.0));
        assert!(!c.want(&1, 0.1));
        assert_eq!(c.view(&1), View::Waiting);
        c.fill(&1, Ok("a"), 1.0);
        assert!(!c.want(&1, 10.9));
        assert!(c.want(&1, 11.0));
        assert_eq!(c.view(&1), View::Ready(&"a"));
        c.fill(&1, Err(Failure::Offline), 11.5);
        assert_eq!(c.view(&1), View::Ready(&"a"), "an error does not take the page away");
        c.outdate(&1);
        assert!(c.want(&1, 11.6));
    }

    #[test]
    fn what_was_only_prepared_leaves_before_what_was_shown() {
        let mut c = cache(2);
        assert!(c.want(&1, 0.0));
        c.fill(&1, Ok("shown"), 0.0);
        assert!(!c.prepare(&1, 0.5), "it is there");
        assert!(c.prepare(&2, 1.0) && !c.prepare(&2, 1.1));
        c.fill(&2, Ok("maybe"), 1.2);
        assert!(!c.want(&2, 1.3), "the page opens without a request");
        assert!(c.prepare(&3, 1.4));
        assert!(c.view(&1).ready().is_none(), "2 was shown last");
        c.fill(&3, Ok("maybe"), 1.5);
        assert!(c.prepare(&4, 1.6));
        assert!(c.view(&2).ready().is_some() && c.view(&3).ready().is_none());
    }

    #[test]
    fn waits_longer_after_every_failure() {
        let mut c = cache(9);
        let mut now = 0.0;
        for wait in [2.0, 4.0, 8.0] {
            assert!(c.want(&1, now));
            c.fill(&1, Err(Failure::Other), now);
            assert_eq!(c.view(&1), View::Failed(Failure::Other));
            assert!(!c.want(&1, now + wait - 0.1));
            now += wait;
        }
        assert!(c.want(&1, now));
        c.fill(&1, Err(Failure::Busy(Some(30))), now);
        assert!(!c.want(&1, now + 29.0));
        assert!(c.want(&1, now + 30.0));
        c.fill(&1, Err(Failure::NotFound), now);
        assert!(!c.want(&1, 1e9));
        c.retry();
        assert!(c.want(&1, 1e9));
    }

    #[test]
    fn a_refusal_is_not_followed_by_a_quick_question() {
        for (failure, rest) in [
            (Failure::Busy(None), 60.),
            (Failure::Refused, 300.),
            (Failure::Busy(Some(0)), 2.),
            (Failure::Busy(Some(90)), 90.),
        ] {
            let mut c = cache(9);
            assert!(c.want(&1, 0.));
            c.fill(&1, Err(failure), 0.);
            assert!(!c.want(&1, rest - 0.1), "{failure:?}");
            assert!(c.want(&1, rest), "{failure:?}");
        }
    }

    #[test]
    fn drops_what_was_not_shown_for_the_longest_time() {
        let mut c = cache(2);
        for (k, now) in [(1, 0.0), (2, 1.0)] {
            c.want(&k, now);
            c.fill(&k, Ok("x"), now);
        }
        c.want(&1, 2.0);
        c.want(&3, 3.0);
        assert_eq!((c.view(&1).ready().is_some(), c.view(&2).ready().is_some()), (true, false));
        c.fill(&2, Ok("late"), 4.0);
        assert_eq!(c.len(), 2, "an answer for a page that is gone is not kept");
        c.fill(&3, Ok("x"), 4.0);
        c.sweep(102.5, 50.0);
        assert_eq!((c.view(&1).ready().is_some(), c.view(&3).ready().is_some()), (false, true));
    }

    #[test]
    fn outdate_during_in_flight_load_forces_refetch_and_clears_backoff() {
        let mut c = cache(9);
        assert!(c.want(&1, 0.0));
        c.outdate(&1);
        c.fill(&1, Ok("stale"), 1.0);
        assert!(c.want(&1, 1.1), "in-flight invalidation must trigger a fresh request");

        assert!(c.want(&2, 0.0));
        c.fill(&2, Ok("v1"), 0.0);
        assert!(c.want(&2, 11.0));
        *c.get_mut(&2).unwrap() = "edited";
        c.outdate(&2);
        c.fill(&2, Ok("v1"), 11.5);
        assert_eq!(c.view(&2), View::Ready(&"edited"));
        assert!(c.want(&2, 11.6));

        assert!(c.want(&3, 0.0));
        c.fill(&3, Err(Failure::NotFound), 0.0);
        c.outdate_all();
        assert!(c.want(&3, 1.0), "outdate_all must clear retry_at");
    }

    #[test]
    fn duplicate_and_late_answers_are_ignored_when_not_loading() {
        let mut c = cache(9);
        assert!(c.want(&1, 0.0));
        c.fill(&1, Ok("fresh"), 1.0);
        c.fill(&1, Ok("stale"), 1.1);
        c.fill(&1, Err(Failure::NotFound), 1.2);
        assert_eq!(c.view(&1), View::Ready(&"fresh"));
        assert!(c.want(&1, 11.0), "duplicate error must not block future refreshes");
    }

    /// Asks as a window would that draws only when it has to, and never gets the whole answer. Returns how often.
    fn asks(c: &mut Cache<u32, &'static str>, now: &mut f64) -> usize {
        for count in 0..100 {
            if !c.want(&1, *now) {
                return count;
            }
            c.fill(&1, Ok("half"), *now);
            c.lacks_a_part(&1, *now);
            c.want(&1, *now);
            *now = Some(c.take_due()).filter(|at| at.is_finite()).unwrap_or(*now + 1000.);
        }
        panic!("it asks without end");
    }

    #[test]
    fn what_can_never_be_described_is_given_up() {
        let (mut c, mut now) = (cache(9), 0.);
        assert_eq!(asks(&mut c, &mut now), 8);
        assert_eq!(c.view(&1), View::Ready(&"half"));
        assert!(c.is_fresh(&1, now), "there will be no better one");
        assert!(!c.want(&1, 1e6), "an hour in front of it changes nothing");
        // The page is opened anew: once more, and that is it.
        now = 1e6;
        c.opened(None);
        assert_eq!(asks(&mut c, &mut now), 1);
        // Something is always on the screen and other pages are opened beside it.
        now += 10.;
        assert!(!c.want(&1, now));
        c.opened(Some(5000.));
        assert_eq!(asks(&mut c, &mut now), 0);
        // The connection was gone. That may have been the reason.
        c.retry();
        assert_eq!(asks(&mut c, &mut now), 8);
        // It was well for a while.
        c.outdate(&1);
        assert!(c.want(&1, now));
        c.fill(&1, Ok("whole"), now);
        now += 1000.;
        assert_eq!(asks(&mut c, &mut now), 8);
    }

    #[test]
    fn a_page_that_is_gone_is_not_asked_for_again_because_another_one_opens() {
        let mut c = cache(9);
        c.want(&1, 0.);
        c.fill(&1, Err(Failure::NotFound), 0.);
        c.opened(None);
        assert!(!c.want(&1, 1.));
    }
}
