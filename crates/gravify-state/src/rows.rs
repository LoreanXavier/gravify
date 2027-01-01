//! A long list of which only some parts are loaded. A playlist with 10,000 songs has 10,000 rows at once, and asks for the
//! ones that come into view.

use crate::cache::{pause, Failure, PART_TRIES};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

fn revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// So many pages of a list are on their way at once, as many as the runtime sends to one server. More would only stand in
/// front of the page that somebody scrolls to next.
pub const ON_THE_WAY: usize = 6;
/// No list is that long. Every frame looks at all the pages of one, so a count that is nonsense would stop the window.
const MOST_ROWS: usize = 10_000_000;

/// So many seconds after a change of a list the same change may still be told by the server.
const ECHO: f64 = 10.;

type Page<T> = Arc<Vec<Arc<T>>>;

#[derive(Clone, Debug)]
pub struct Rows<T> {
    total: usize,
    page: usize,
    /// Page number to its rows. Pages are full except for the last one. An older list, a list that is on screen and one in
    /// which a row comes in share the rows: to copy 50,000 songs takes longer than a frame has.
    pages: Arc<BTreeMap<usize, Page<T>>>,
    prefix: usize,
    revision: u64,
    asked: BTreeMap<usize, Asked>,
    /// How often a page has failed in a row, and until when it is left alone.
    pauses: BTreeMap<usize, (u32, f64)>,
    /// When a page was last given up because the server could describe no row of it.
    gave_up: f64,
    /// Pages that are still shown but have to be fetched again.
    outdated: BTreeSet<usize>,
    /// Pages that are right as far as anybody knows. Who looks at one of them fetches it again, but the list is complete.
    aged: BTreeSet<usize>,
    /// The list when it was complete the last time, while newer pages are on their way.
    kept: Option<Arc<Self>>,
    /// Not what the server said at one time: it was changed here, or its pages belong to different versions.
    patched: bool,
    /// Somebody has said that the list changed, and nothing that came since shows it.
    told: bool,
    /// When a change was seen or made here. What is told right after that is about the same one.
    changed_at: f64,
    /// Rises when a place may belong to another row than before. Pages of the same version that arrive do not change it.
    version: u64,
    /// When the server last said that something is different. For whoever asks it, see [`Self::still`].
    pub(crate) read_at: f64,
    /// Rows the server counts but that cannot be shown, by page. Only lists whose rows may move up have this.
    gaps: Option<BTreeMap<usize, usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Waiting,
    Stale,
    Failed,
}

impl<T> Rows<T> {
    pub fn new(total: usize, page: usize) -> Self {
        Self {
            total: total.min(MOST_ROWS),
            page: page.max(1),
            pages: Arc::default(),
            prefix: 0,
            revision: revision(),
            asked: BTreeMap::new(),
            pauses: BTreeMap::new(),
            gave_up: f64::NEG_INFINITY,
            outdated: BTreeSet::new(),
            aged: BTreeSet::new(),
            kept: None,
            patched: false,
            told: false,
            changed_at: f64::NEG_INFINITY,
            version: revision(),
            read_at: f64::NEG_INFINITY,
            gaps: None,
        }
    }

    /// For lists without positions of their own, such as search results: a page may have fewer rows than it should, and
    /// the rows after it move up.
    pub fn with_gaps(mut self) -> Self {
        self.gaps = Some(BTreeMap::new());
        self
    }

    pub fn len(&self) -> usize {
        self.total - self.gaps.iter().flat_map(|g| g.values()).sum::<usize>()
    }

    /// What the server counts.
    pub(crate) fn total(&self) -> usize {
        self.total
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The page of a row and its place there.
    fn locate(&self, index: usize) -> (usize, usize) {
        let mut at = index;
        for (p, missing) in self.gaps.iter().flatten() {
            if at < p * self.page + self.page.saturating_sub(*missing) {
                break;
            }
            at += missing;
        }
        (at / self.page, at % self.page)
    }

    /// The first row of a page. For one behind the last that has any, the end.
    fn start(&self, page: usize) -> usize {
        // A gap that reaches to the end is longer than its page.
        let missing = |(p, n): (&usize, &usize)| *n.min(&((page - p) * self.page));
        page * self.page - self.gaps.iter().flat_map(|g| g.range(..page)).map(missing).sum::<usize>()
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        let (page, at) = self.locate(index);
        self.pages.get(&page)?.get(at).map(|row| &**row)
    }

    /// The first row of the first page that is not there yet.
    pub fn next_page(&self) -> Option<usize> {
        let index = (0..self.total.div_ceil(self.page)).find(|p| !self.pages.contains_key(p)).map(|p| self.start(p))?;
        (index < self.len()).then_some(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T>
    where
        T: Clone,
    {
        self.revision = revision();
        let (page, at) = self.locate(index);
        Arc::make_mut(Arc::make_mut(&mut self.pages).get_mut(&page)?).get_mut(at).map(Arc::make_mut)
    }

    /// Changes single rows that stay the rows they are. Nothing moves, but the list may have to be put in order again.
    /// `change` says whether anything is different.
    pub(crate) fn change_rows(&mut self, concerns: impl Fn(&T) -> bool, mut change: impl FnMut(&mut T) -> bool)
    where
        T: Clone,
    {
        self.change_each(&concerns, &mut change);
        if let Some(kept) = &mut self.kept {
            if kept.loaded().any(|(_, row)| concerns(row)) {
                Arc::make_mut(kept).change_each(&concerns, &mut change);
            }
        }
    }

    fn change_each(&mut self, concerns: &impl Fn(&T) -> bool, change: &mut impl FnMut(&mut T) -> bool)
    where
        T: Clone,
    {
        let at = |(p, rows): (&usize, &Page<T>)| rows.iter().any(|row| concerns(row)).then_some(*p);
        let pages: Vec<usize> = self.pages.iter().filter_map(at).collect();
        for p in pages {
            let mut rows = (*self.pages[&p]).clone();
            let mut other = false;
            for row in rows.iter_mut().filter(|row| concerns(row)) {
                let mut new = (**row).clone();
                if change(&mut new) {
                    *row = Arc::new(new);
                    other = true;
                }
            }
            if other {
                Arc::make_mut(&mut self.pages).insert(p, Arc::new(rows));
                self.revision = revision();
            }
        }
    }

    pub fn loaded(&self) -> impl Iterator<Item = (usize, &T)> {
        self.pages.iter().flat_map(|(p, rows)| {
            let start = self.start(*p);
            rows.iter().enumerate().map(move |(i, r)| (start + i, &**r))
        })
    }

    pub fn is_complete(&self) -> bool {
        self.prefix == self.total
    }

    /// All rows as they were at one time: these, or those from before while newer ones are on their way.
    pub fn whole(&self) -> Option<&Self> {
        self.kept.as_deref().or_else(|| self.is_complete().then_some(self))
    }

    fn keep(&mut self) {
        if self.kept.is_none() && self.is_complete() && self.total > 0 {
            let mut kept = Self::new(self.total, self.page);
            (kept.pages, kept.prefix, kept.gaps) = (self.pages.clone(), self.prefix, self.gaps.clone());
            // Whoever has put it in order does not have to do that again.
            kept.revision = self.revision;
            self.kept = Some(Arc::new(kept));
        }
    }

    /// From the first gap on, also after a refresh, until as many pages are missing as may be on their way. A list through
    /// which somebody has pulled has gaps everywhere, and what lies between them needs no place.
    pub fn missing(&self) -> Range<usize> {
        let first = self.prefix / self.page;
        let start = self.len().min(self.start(first) + self.prefix % self.page);
        let last = (first..self.total.div_ceil(self.page)).filter(|p| self.lacks(p)).take(ON_THE_WAY).last();
        start..last.map_or(start, |p| self.len().min(self.start(p + 1)))
    }

    /// The rows of each page that is not there at all.
    pub fn absent(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        (0..self.total.div_ceil(self.page))
            .filter(|p| !self.pages.contains_key(p))
            .map(|p| self.start(p)..self.len().min(self.start(p + 1)))
            .filter(|rows| !rows.is_empty())
    }

    /// The page is not there, or was before the list changed.
    pub(crate) fn lacks(&self, page: &usize) -> bool {
        !self.pages.contains_key(page) || self.outdated.contains(page)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// As long as this is the same, a row that is not loaded yet keeps its place.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The rows of the pages that are not the same ones as in `other`, also of those that only one of them has.
    pub fn differing<'a>(&'a self, other: &'a Self) -> Option<Vec<Range<usize>>> {
        if self.page != other.page || self.gaps.iter().chain(&other.gaps).any(|g| !g.is_empty()) {
            return None;
        }
        let pages = self.total.max(other.total).div_ceil(self.page);
        let same = |p: &usize| match (self.pages.get(p), other.pages.get(p)) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        Some((0..pages).filter(|p| !same(p)).map(|p| p * self.page..(p + 1) * self.page).collect())
    }

    /// The list may have changed on the server. Rows stay visible until their page is fetched again.
    pub fn outdate(&mut self) {
        self.keep();
        self.prefix = 0;
        self.revision = revision();
        self.version = self.revision;
        self.outdated = self.pages.keys().copied().collect();
        self.aged.clear();
        self.patched = false;
        self.forget_asked();
    }

    /// A page did not come at the first try. It is asked for again after a while and may still come, but as late as the
    /// server likes, and what somebody clicked must not begin by itself then.
    pub fn any_failed(&self) -> bool {
        self.pauses.values().any(|(_, until)| *until > f64::NEG_INFINITY)
            || self.asked.values().any(|a| *a == Asked::Failed)
    }

    /// Offsets of the pages that `visible` needs and nobody has asked for yet. They count as asked for from now on.
    pub fn ask(&mut self, visible: Range<usize>) -> Vec<usize> {
        let end = visible.end.min(self.len());
        if visible.start >= end {
            return Vec::new();
        }
        // The others are asked for in the frame after the next answer, if they are still in view then.
        let on_the_way = self.asked.values().filter(|a| **a != Asked::Failed).count();
        let wanted: Vec<usize> = (self.locate(visible.start).0..=self.locate(end - 1).0)
            .filter(|p| (self.lacks(p) || self.aged.contains(p)) && !self.asked.contains_key(p))
            .take(ON_THE_WAY.saturating_sub(on_the_way))
            .collect();
        for p in &wanted {
            self.asked.insert(*p, Asked::Waiting);
        }
        wanted.into_iter().map(|p| p * self.page).collect()
    }

    /// Like `ask`, and also gives those that have failed when their pause is over, and the time when the next one may be
    /// asked for again.
    pub fn ask_again(&mut self, visible: Range<usize>, now: f64) -> (Vec<usize>, f64) {
        let mut due = f64::INFINITY;
        let end = visible.end.min(self.len());
        if !self.pauses.is_empty() && visible.start < end {
            for (p, (_, until)) in self.pauses.range(self.locate(visible.start).0..=self.locate(end - 1).0) {
                if self.asked.get(p) != Some(&Asked::Failed) {
                    continue;
                }
                if *until <= now {
                    self.asked.remove(p);
                } else {
                    due = due.min(*until);
                }
            }
        }
        (self.ask(visible), due)
    }

    /// The answer for `offset`. A new total means the list changed on the server, so the other pages count as outdated.
    pub fn arrived(&mut self, offset: usize, total: usize, rows: Vec<T>)
    where
        T: Clone,
    {
        let (p, total) = (offset / self.page, total.min(MOST_ROWS));
        if self.asked.get(&p) == Some(&Asked::Stale) {
            self.asked.remove(&p);
            return;
        }
        self.revision = revision();
        if total != self.total {
            self.keep();
            self.total = total;
            self.prefix = 0;
            let pages = total.div_ceil(self.page);
            Arc::make_mut(&mut self.pages).retain(|p, _| *p < pages);
            self.asked.retain(|p, _| *p < pages);
            self.pauses.retain(|p, _| *p < pages);
            if let Some(mut last) = Arc::make_mut(&mut self.pages).last_entry() {
                let end = total - *last.key() * self.page;
                Arc::make_mut(last.get_mut()).truncate(end);
            }
            if let Some(gaps) = &mut self.gaps {
                gaps.retain(|p, missing| {
                    if *p >= pages {
                        return false;
                    }
                    // What is there counts, also where the page became shorter.
                    let room = self.page.min(total - *p * self.page);
                    let (long, rows) = (*missing >= room, self.pages.get(p).map_or(0, |rows| rows.len()));
                    *missing = (*missing).min(room.saturating_sub(rows));
                    *missing > 0 && (!long || rows > 0)
                });
            }
            self.outdate();
        }
        self.asked.remove(&p);
        // An earlier page was empty, so the list ends there. This one was on its way already, and what it lacks is counted.
        let ended = self.gaps.as_ref().and_then(|gaps| gaps.range(..p).next_back());
        if ended.is_some_and(|(q, missing)| q * self.page + missing > p * self.page) {
            return;
        }
        let expected = self.page.min(total.saturating_sub(p * self.page));
        if let Some(gaps) = self.gaps.as_mut().filter(|_| offset.is_multiple_of(self.page)) {
            gaps.remove(&p);
            if rows.is_empty() && expected > 0 {
                // Nothing usable is left. Asking for the rest of the count one page at a time would find nothing.
                gaps.retain(|q, _| *q < p);
                gaps.insert(p, total - p * self.page);
                self.outdated.retain(|q| *q < p);
                Arc::make_mut(&mut self.pages).retain(|q, _| *q < p);
            } else if rows.len() < expected {
                gaps.insert(p, expected - rows.len());
            }
        }
        if offset.is_multiple_of(self.page) && (rows.len() >= expected || self.gaps.is_some()) {
            let mut rows = rows;
            rows.truncate(expected);
            self.outdated.remove(&p);
            self.aged.remove(&p);
            if !rows.is_empty() {
                Arc::make_mut(&mut self.pages).insert(p, page_of(rows));
                while self.prefix < self.total {
                    let next = self.prefix / self.page;
                    if self.outdated.contains(&next) || !self.pages.contains_key(&next) {
                        break;
                    }
                    self.prefix = self.total.min(self.prefix.saturating_add(self.page));
                }
            }
            let end = self.gaps.iter().flatten().next_back().filter(|(q, n)| *q * self.page + *n == total);
            if end.is_some_and(|(q, _)| self.prefix >= *q * self.page) {
                self.prefix = total;
            }
        } else {
            // A short answer in the middle would shift every row after it.
            self.asked.insert(p, Asked::Failed);
        }
        if self.is_complete() && !self.patched {
            self.kept = None;
        }
    }

    /// Keep the first pages when leaving a paged search, including its original total.
    pub(crate) fn trim(&mut self, pages: usize) {
        if self.pages.last_key_value().is_some_and(|(&p, _)| p >= pages) {
            drop(Arc::make_mut(&mut self.pages).split_off(&pages));
            self.prefix = self.prefix.min(pages * self.page);
            self.revision = revision();
            self.kept = None;
        }
        if let Some(gaps) = &mut self.gaps {
            drop(gaps.split_off(&pages));
        }
        drop(self.outdated.split_off(&pages));
        self.asked.retain(|p, state| *p < pages || *state != Asked::Failed);
        for (_, state) in self.asked.range_mut(pages..) {
            *state = Asked::Stale;
        }
    }

    pub(crate) fn take_first(&mut self) -> Vec<T>
    where
        T: Clone,
    {
        let first = Arc::make_mut(&mut self.pages).remove(&0).map(Arc::unwrap_or_clone).unwrap_or_default();
        first.into_iter().map(Arc::unwrap_or_clone).collect()
    }

    /// The page is left alone for a while, each time longer. That it was outdated on its way does not matter: the server
    /// has failed all the same, and a list is read again so often that the pauses would never grow.
    pub fn failed(&mut self, offset: usize, why: Failure, now: f64) {
        let p = offset / self.page;
        let Some(state) = self.asked.get_mut(&p) else { return };
        *state = Asked::Failed;
        let (tries, until) = self.pauses.entry(p).or_default();
        *tries = tries.saturating_add(1);
        *until = now + pause(why, *tries);
    }

    /// Called after `failed` when the server did answer and could describe no row of the page. That has an end.
    pub(crate) fn lacks_all(&mut self, offset: usize, now: f64) {
        if let Some((_, until)) = self.pauses.get_mut(&(offset / self.page)).filter(|(tries, _)| *tries > PART_TRIES) {
            *until = f64::INFINITY;
            self.gave_up = now;
        }
    }

    /// The list is opened anew. Pages that were given up after many tries, the last of them not after `before`, get
    /// another one.
    pub(crate) fn opened(&mut self, before: f64) {
        if self.gave_up > before {
            return;
        }
        for (p, (tries, until)) in &mut self.pauses {
            if *until == f64::INFINITY && *tries > PART_TRIES {
                *until = f64::NEG_INFINITY;
                self.asked.remove(p);
            }
        }
    }

    /// Like `has_failed`, and also while the page is asked for once more by itself.
    pub fn keeps_failing(&self, index: usize) -> bool {
        let pause = self.pauses.get(&self.locate(index).0);
        self.has_failed(index) || pause.is_some_and(|(_, until)| until.is_finite())
    }

    /// Called after `arrived`. A page that was too short counts as failed, any other is well again.
    pub(crate) fn settled(&mut self, offset: usize, now: f64) {
        let p = offset / self.page;
        if self.asked.get(&p) == Some(&Asked::Failed) {
            self.failed(offset, Failure::Other, now);
        } else {
            self.pauses.remove(&p);
        }
    }

    pub fn retry(&mut self) {
        // The count stays: whoever fails again after this waits as long as before.
        self.pauses.values_mut().for_each(|(_, until)| *until = f64::NEG_INFINITY);
        self.asked.retain(|_, a| *a != Asked::Failed);
    }

    pub fn has_failed(&self, index: usize) -> bool {
        self.asked.get(&self.locate(index).0) == Some(&Asked::Failed)
    }

    /// Where the old rows are still shown, nobody presses "Try again", so a page that was given up gets another chance when
    /// the list is read again. One that only pauses comes back by itself.
    fn retry_given_up(&mut self) {
        if self.kept.is_none() {
            return;
        }
        for (p, (_, until)) in &mut self.pauses {
            if *until == f64::INFINITY {
                *until = f64::NEG_INFINITY;
                self.asked.remove(p);
            }
        }
    }

    /// What is on its way does not count any more.
    fn forget_asked(&mut self) {
        self.retry_given_up();
        for state in self.asked.values_mut() {
            if *state == Asked::Waiting {
                *state = Asked::Stale;
            }
        }
    }

    /// Like [`Self::outdate`], but the answer for `offset` is here already.
    pub(crate) fn outdate_others(&mut self, offset: usize) {
        self.outdate();
        self.asked.remove(&(offset / self.page));
    }

    /// The server still has the same list, with `first` as its first page. What was fetched stays, and what is still to
    /// come goes on.
    pub(crate) fn still(&mut self, first: Vec<T>)
    where
        T: Clone + PartialEq,
    {
        if self.outdated.contains(&0) {
            self.arrived(0, self.total, first);
        } else if self.pages.get(&0).is_some_and(|old| !old.iter().map(|row| &**row).eq(&first)) {
            Arc::make_mut(&mut self.pages).insert(0, page_of(first));
            self.revision = revision();
        }
        self.aged = self.pages.keys().filter(|p| !self.outdated.contains(p)).copied().collect();
        self.retry_given_up();
    }

    /// The first `new` rows of `first` came in at the top, and the rest is as it was. Only for a complete list.
    pub(crate) fn grew(&mut self, new: usize, first: Vec<T>)
    where
        T: Clone + PartialEq,
    {
        self.rebuild(|rows| drop(rows.splice(0..0, first[..new].iter().cloned().map(Arc::new))));
        self.patched = false;
        self.still(first);
    }

    /// Whether the page at `offset` holds just these rows. `same` says when two rows are one.
    pub(crate) fn holds(&self, offset: usize, rows: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
        let page = self.pages.get(&(offset / self.page));
        page.is_some_and(|old| old.len() == rows.len() && old.iter().zip(rows).all(|(a, b)| same(a, b)))
    }

    pub(crate) fn is_aged(&self, offset: usize) -> bool {
        self.aged.contains(&(offset / self.page))
    }

    pub(crate) fn is_patched(&self) -> bool {
        self.patched
    }

    /// Somebody says that the list has changed. A change from here comes back like that too, and more than once.
    pub(crate) fn told(&mut self, now: f64) {
        self.told |= now - self.changed_at >= ECHO;
    }

    pub(crate) fn is_told(&self) -> bool {
        self.told
    }

    pub(crate) fn changed_here(&mut self, now: f64) {
        self.changed_at = now;
    }

    /// The change is known.
    pub(crate) fn has_changed(&mut self, now: f64) {
        (self.told, self.changed_at) = (false, now);
    }

    /// The answer for `offset` that comes now is from another version of the list than the rows that are here.
    pub(crate) fn mixes(&mut self, offset: usize) {
        if self.asked.get(&(offset / self.page)) != Some(&Asked::Stale) {
            self.patched = true;
            self.version = revision();
        }
    }

    /// Changes the list as one piece, for example to remove or move rows. Only possible when everything is loaded, or was
    /// before newer rows were asked for. These may be from before the change, so they are asked for again.
    pub fn edit(&mut self, change: impl FnOnce(&mut Vec<Arc<T>>)) -> bool
    where
        T: Clone,
    {
        if let Some(kept) = self.kept.take() {
            let mut whole = Arc::unwrap_or_clone(kept);
            whole.rebuild(change);
            // Also where the newer rows are shown already, the change is seen at once.
            (self.pages, self.total, self.gaps) = (whole.pages.clone(), whole.total, whole.gaps.clone());
            self.kept = Some(Arc::new(whole));
            self.outdate();
            return true;
        }
        if !self.is_complete() {
            return false;
        }
        self.rebuild(change);
        self.patched = true;
        true
    }

    /// Takes back every change since `before` was put aside. The server may have said something newer meanwhile, so these
    /// rows prove nothing.
    pub(crate) fn put_back(&mut self, before: Self) {
        self.forget_asked();
        let asked = std::mem::take(&mut self.asked);
        *self = Self { asked, patched: true, version: revision(), ..before };
        self.retry();
    }

    fn rebuild(&mut self, change: impl FnOnce(&mut Vec<Arc<T>>))
    where
        T: Clone,
    {
        let mut all: Vec<Arc<T>> = Arc::unwrap_or_clone(std::mem::take(&mut self.pages))
            .into_values()
            .flat_map(Arc::unwrap_or_clone)
            .collect();
        self.retry();
        self.forget_asked();
        self.aged.clear();
        if let Some(gaps) = &mut self.gaps {
            gaps.clear();
        }
        change(&mut all);
        self.total = all.len();
        self.prefix = self.total;
        self.revision = revision();
        self.version = self.revision;
        let mut rest = all.into_iter();
        for p in 0.. {
            let rows: Vec<Arc<T>> = rest.by_ref().take(self.page).collect();
            if rows.is_empty() {
                break;
            }
            Arc::make_mut(&mut self.pages).insert(p, Arc::new(rows));
        }
    }
}

fn page_of<T>(rows: Vec<T>) -> Page<T> {
    Arc::new(rows.into_iter().map(Arc::new).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trimmed_list_keeps_no_older_copy() {
        let mut rows = Rows::new(80, 20);
        for at in [0, 20, 40, 60] {
            rows.ask(at..at + 20);
            rows.arrived(at, 80, (at..at + 20).collect());
        }
        rows.outdate();
        assert!(rows.whole().is_some());
        rows.trim(2);
        assert!(rows.whole().is_none());
    }

    #[test]
    fn trimmed_pages_can_be_requested_again() {
        let mut rows = Rows::new(80, 20);
        for start in [0, 20, 40] {
            rows.arrived(start, 80, (start..start + 20).collect());
        }
        assert_eq!(rows.ask(60..80), [60]);
        rows.trim(2);
        rows.arrived(60, 80, (60..80).collect());
        assert_eq!(rows.loaded().count(), 40);
        assert_eq!(rows.ask(40..80), [40, 60]);
    }

    #[test]
    fn a_list_with_gaps_everywhere_is_completed_with_all_places() {
        let page = |p: usize| (p as u32 * 10..p as u32 * 10 + 10).collect::<Vec<_>>();
        let mut r: Rows<u32> = Rows::new(400, 10);
        for p in (0..40).step_by(2) {
            r.arrived(p * 10, 400, page(p));
        }
        let mut line = r.ask(r.missing());
        assert_eq!(line, [10, 30, 50, 70, 90, 110]);
        assert!(r.ask(300..400).is_empty());
        while !line.is_empty() {
            let offset = line.remove(0);
            r.arrived(offset, 400, page(offset / 10));
            line.extend(r.ask(r.missing()));
            assert!(line.len() == 6 || r.missing().end == 400, "a place stays empty: {line:?}");
        }
        assert!(r.is_complete() && r.missing().is_empty());
    }

    #[test]
    fn rows_after_an_unusable_one_move_up() {
        let mut r: Rows<u32> = Rows::new(100, 30).with_gaps();
        r.arrived(0, 100, (0..29).collect());
        assert_eq!((r.len(), r.get(28), r.get(29)), (99, Some(&28), None));
        assert_eq!((r.next_page(), r.missing()), (Some(29), 29..99));
        assert_eq!(r.ask(20..40), [30]);
        r.arrived(30, 100, (30..60).collect());
        assert_eq!((r.get(29), r.get(58), r.get(59)), (Some(&30), Some(&59), None));
        assert!(r.loaded().map(|(i, _)| i).eq(0..59));
        assert_eq!(r.ask(59..99), [60, 90]);
        // The server counts more than it has.
        r.arrived(60, 100, vec![60]);
        r.arrived(90, 100, vec![]);
        assert_eq!((r.len(), r.get(59), r.get(60)), (60, Some(&60), None));
        assert!(r.is_complete() && r.ask(0..100).is_empty() && r.next_page().is_none());
        r.outdate();
        assert_eq!(r.ask(0..5), [0]);
        r.arrived(0, 100, (0..30).collect());
        assert_eq!((r.len(), r.get(29), r.get(30)), (61, Some(&29), Some(&30)));
    }

    /// Several pages are on the way when the first empty one shows that the service counted too much.
    #[test]
    fn empty_pages_one_after_the_other_take_nothing_away_twice() {
        let mut r: Rows<u32> = Rows::new(100, 30).with_gaps();
        r.arrived(0, 100, (0..30).collect());
        assert_eq!(r.ask(30..100), [30, 60, 90]);
        r.arrived(30, 100, vec![]);
        r.arrived(60, 100, vec![]);
        assert_eq!(r.len(), 30);
        r.arrived(90, 100, (90..95).collect());
        assert_eq!((r.len(), r.loaded().count(), r.get(29), r.get(30)), (30, 30, Some(&29), None));
        assert!(r.is_complete() && r.ask(0..100).is_empty() && r.next_page().is_none());
    }

    #[test]
    fn a_count_that_is_nonsense_is_not_believed() {
        let mut r: Rows<u32> = Rows::new(usize::MAX, 50);
        r.arrived(0, usize::MAX, (0..50).collect());
        assert_eq!((r.len(), r.absent().count(), r.total()), (MOST_ROWS, MOST_ROWS / 50 - 1, MOST_ROWS));
        r.arrived(50, usize::MAX, (50..100).collect());
        assert_eq!((r.len(), r.get(99)), (MOST_ROWS, Some(&99)));
    }

    /// Answers in any order, with pages that are short or empty and a count that changes.
    #[test]
    fn a_list_with_gaps_never_has_less_than_nothing() {
        let mut state = 11u64;
        let mut below = |n: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % n
        };
        for round in 0..3000 {
            let page = 1 + below(6);
            let mut total = below(60);
            let mut r: Rows<usize> = Rows::new(total, page).with_gaps();
            for _ in 0..30 {
                match below(12) {
                    0 => total = below(60),
                    1 => r.outdate(),
                    2 => r.trim(1 + below(4)),
                    _ => {
                        r.ask(0..total);
                        let p = below(total.div_ceil(page).max(1));
                        let full = page.min(total.saturating_sub(p * page));
                        let rows = [full, full, 0, below(full + 1)][below(4)];
                        r.arrived(p * page, total, (0..rows).map(|i| p * page + i).collect());
                    }
                }
                let len = r.len();
                assert!(len <= r.total(), "round {round}: {len} of {}", r.total());
                let loaded: Vec<_> = r.loaded().map(|(i, row)| (i, *row)).collect();
                assert!(loaded.windows(2).all(|w| w[0].0 < w[1].0), "round {round}");
                assert!(loaded.iter().all(|(i, row)| *i < len && r.get(*i) == Some(row)), "round {round}: {loaded:?}");
                assert!(r.absent().all(|rows| rows.end <= len && loaded.iter().all(|(i, _)| !rows.contains(i))));
                assert!(r.next_page().is_none_or(|i| i < len) && r.missing().end <= len.max(r.missing().start));
            }
        }
    }

    #[test]
    fn asks_once_for_what_is_in_view() {
        let mut r: Rows<u32> = Rows::new(250, 100);
        assert_eq!(r.ask(0..30), [0]);
        assert_eq!(r.ask(20..130), [100]);
        r.arrived(100, 250, (100..200).collect());
        assert_eq!((r.get(99), r.get(150)), (None, Some(&150)));
        assert_eq!(r.ask(190..400), [200]);
        r.arrived(200, 250, (200..250).collect());
        assert_eq!(r.get(249), Some(&249));
        assert_eq!(r.get(250), None);
        assert!(!r.is_complete());
        r.arrived(0, 250, (0..100).collect());
        assert!(r.is_complete());
        assert!(r.ask(0..250).is_empty() && r.ask(300..310).is_empty());
    }

    #[test]
    fn a_failure_waits_for_a_retry() {
        let mut r: Rows<u32> = Rows::new(10, 100);
        assert_eq!(r.ask(0..10), [0]);
        r.failed(0, Failure::Other, 0.);
        assert!(r.has_failed(3) && r.ask(0..10).is_empty());
        r.retry();
        assert_eq!(r.ask(0..10), [0]);
        r.arrived(0, 10, vec![1, 2]);
        assert!(r.has_failed(0), "a short page must not shift the rows");
    }

    #[test]
    fn a_refresh_does_not_end_the_pauses_and_an_answer_does() {
        let mut r: Rows<u32> = Rows::new(200, 100);
        r.arrived(0, 200, vec![1; 100]);
        // It fails, and it fails again while the list is read anew.
        assert_eq!(r.ask_again(100..120, 0.), (vec![100], f64::INFINITY));
        r.failed(100, Failure::Other, 0.);
        assert_eq!(r.ask_again(100..120, 1.9), (vec![], 2.));
        assert_eq!(r.ask_again(100..120, 2.).0, [100]);
        r.outdate();
        r.failed(100, Failure::Busy(Some(1)), 2.);
        assert_eq!(r.ask_again(100..120, 3.), (vec![], 6.));
        // The answer to an older question is not used, but the server is well again: the next failure is a first one.
        assert_eq!(r.ask_again(100..120, 6.).0, [100]);
        r.outdate();
        r.arrived(100, 200, vec![9; 100]);
        r.settled(100, 6.);
        assert_eq!(r.ask_again(100..120, 6.).0, [100]);
        r.failed(100, Failure::Other, 6.);
        assert_eq!(r.ask_again(100..120, 7.), (vec![], 8.));
    }

    #[test]
    fn a_list_that_is_shown_while_it_is_read_again_keeps_the_pauses() {
        let mut r: Rows<u32> = Rows::new(200, 100);
        r.arrived(0, 200, vec![1; 100]);
        r.arrived(100, 200, vec![1; 100]);
        r.outdate();
        for (why, waits) in [(Failure::Other, true), (Failure::Refused, true), (Failure::NotFound, false)] {
            assert_eq!(r.ask_again(100..120, 1000.).0, [100]);
            r.failed(100, why, 1000.);
            assert!(r.whole().is_some());
            let mut other = r.clone();
            other.outdate();
            r.still(vec![1; 100]);
            for r in [&mut r, &mut other] {
                assert_eq!(r.ask_again(100..120, 1001.).0.is_empty(), waits, "{why:?}");
            }
            r.retry();
        }
    }

    #[test]
    fn a_page_that_is_tried_again_has_still_failed_until_somebody_presses_try_again() {
        let mut r: Rows<u32> = Rows::new(200, 100);
        assert_eq!(r.ask(100..120), [100]);
        r.failed(100, Failure::Busy(Some(30)), 0.);
        assert_eq!(r.ask_again(100..120, 30.).0, [100]);
        assert!(r.any_failed(), "what was clicked would begin by itself half a minute later");
        r.retry();
        assert!(!r.any_failed());
        // The next pause is still longer than the one before.
        r.failed(100, Failure::Other, 30.);
        assert_eq!(r.ask_again(100..120, 31.), (vec![], 34.));
        // The list got shorter, and the page is gone.
        r.arrived(0, 100, vec![1; 100]);
        assert!(!r.any_failed());
    }

    #[test]
    fn a_changed_list_is_fetched_again_and_stays_visible() {
        let mut r: Rows<u32> = Rows::new(200, 100);
        r.arrived(0, 200, vec![1; 100]);
        r.arrived(100, 200, vec![1; 100]);
        r.arrived(100, 150, vec![2; 50]);
        assert_eq!((r.len(), r.get(0), r.get(149), r.get(150)), (150, Some(&1), Some(&2), None));
        assert!(!r.is_complete());
        assert_eq!(r.ask(0..150), [0]);
        r.arrived(0, 150, vec![3; 100]);
        assert!(r.is_complete());
        // It grows: the page that was the last one has to be fetched too.
        r.arrived(0, 160, vec![4; 100]);
        assert_eq!(r.get(155), None);
        assert_eq!(r.ask(0..160), [100]);
        r.arrived(100, 40, vec![]);
        assert_eq!((r.len(), r.loaded().count()), (40, 40));
    }

    #[test]
    fn rows_move_across_pages() {
        let mut r: Rows<u32> = Rows::new(5, 2);
        assert!(!r.edit(|_| {}));
        r.arrived(0, 5, vec![0, 1]);
        r.arrived(2, 5, vec![2, 3]);
        r.arrived(4, 5, vec![4]);
        assert!(r.edit(|v| {
            let x = v.remove(0);
            v.push(x);
        }));
        assert_eq!(r.loaded().map(|(_, v)| *v).collect::<Vec<_>>(), [1, 2, 3, 4, 0]);
        r.edit(Vec::clear);
        assert!(r.is_empty() && r.is_complete());
    }

    #[test]
    fn stale_in_flight_page_after_outdate_cannot_corrupt_rows_or_total() {
        let mut r: Rows<u32> = Rows::new(200, 100);
        r.arrived(0, 200, vec![1; 100]);
        assert_eq!(r.ask(100..120), [100]);
        r.outdate();
        r.arrived(0, 150, vec![2; 100]);
        // Pre-outdate page 1 arrives late with the old total and rows.
        r.arrived(100, 200, vec![9; 100]);
        assert_eq!(r.len(), 150);
        assert_eq!(r.get(100), None);
        assert_eq!(r.ask(100..150), [100]);
    }

    #[test]
    fn late_failure_does_not_mark_loaded_page_failed() {
        let mut r: Rows<u32> = Rows::new(50, 100);
        r.arrived(0, 50, vec![1; 50]);
        r.failed(0, Failure::Other, 0.);
        assert!(!r.has_failed(0));
    }
}
