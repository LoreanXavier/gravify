//! What plays after what. Pure: no sound, no network, no clock.
//!
//! Three lists feed the player, in this order: what the user queued, the context, and similar songs once the
//! context is over. Behavior: `docs/spec/queue.md` and `docs/spec/engine.md`.

use gravify_model::{Uri, UriKind};
use gravify_state::{Repeat, Shuffle};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// How many songs back "previous" remembers.
const PAST: usize = 200;
/// How many orders "fewer repeats" chooses from.
const SHUFFLES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum From {
    Queue,
    Context,
    Suggestion,
    Autoplay,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub queued_by: Option<Arc<str>>,
    pub uri: Uri,
    pub uid: Arc<str>,
    pub from: From,
}

/// Small and fast, good enough to shuffle songs.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((u128::from(self.0) * n as u128) >> 64) as usize
    }

    fn shuffle(&mut self, list: &mut [u32]) {
        for i in (1..list.len()).rev() {
            list.swap(i, self.below(i + 1));
        }
    }
}

#[derive(Clone, Debug)]
pub struct Queue {
    context: Option<Uri>,
    /// The songs of the context as it lists them. Songs that were moved here from the queue are added at the end
    /// and `listed` tells them apart.
    items: Vec<Item>,
    listed: usize,
    /// What plays when, as places in `items`.
    order: Vec<u32>,
    /// Where in `order` playback is, or was before a queued song came in between.
    at: Option<usize>,
    /// The first song may be a queued one, then nothing of the context has been played.
    queued: VecDeque<Item>,
    similar: VecDeque<Item>,
    current: Option<Item>,
    past: Vec<Item>,
    shuffle: Shuffle,
    repeat: Repeat,
    fewer_repeats: bool,
    /// Heard lately, the newest last. "Fewer repeats" puts these at the end.
    heard: VecDeque<Uri>,
    dice: Dice,
    next_uid: u64,
    /// Goes up with every change.
    revision: u64,
}

impl Queue {
    pub fn new(seed: u64) -> Self {
        Self {
            context: None,
            items: Vec::new(),
            listed: 0,
            order: Vec::new(),
            at: None,
            queued: VecDeque::new(),
            similar: VecDeque::new(),
            current: None,
            past: Vec::new(),
            shuffle: Shuffle::Off,
            repeat: Repeat::Off,
            fewer_repeats: true,
            heard: VecDeque::new(),
            dice: Dice::new(seed),
            next_uid: 0,
            revision: 0,
        }
    }

    pub fn current(&self) -> Option<&Item> {
        self.current.as_ref()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn context(&self) -> Option<&Uri> {
        self.context.as_ref()
    }

    /// The 0-based index of the current song in the context, or 0 when none.
    pub fn context_index(&self) -> u32 {
        self.at.and_then(|at| self.order.get(at).copied()).unwrap_or(0)
    }

    pub fn shuffle(&self) -> Shuffle {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        // Similar songs are not shown behind a context that starts over.
        self.revision += 1;
        self.repeat = repeat;
    }

    pub fn set_fewer_repeats(&mut self, on: bool) {
        self.fewer_repeats = on;
    }

    pub fn history(&self) -> &[Item] {
        &self.past
    }

    pub fn queued(&self) -> impl ExactSizeIterator<Item = &Item> {
        self.queued.iter()
    }

    /// The rest of the context and then the similar songs, without what the user queued. A context that starts over has
    /// nothing behind it.
    pub fn later(&self) -> impl Iterator<Item = &Item> {
        let from = self.at.map_or(0, |at| at + 1).min(self.order.len());
        let similar = self.similar.iter().filter(|_| self.repeat != Repeat::Context);
        self.order[from..].iter().map(|&i| &self.items[i as usize]).chain(similar)
    }

    /// Where the context is, or was left for a queued song.
    pub fn place(&self) -> Option<&Item> {
        self.items.get(*self.order.get(self.at?)? as usize)
    }

    /// Puts the coming songs with these ids next, in this order. The others stay as they are behind them.
    pub fn arrange(&mut self, uids: &[Arc<str>]) {
        if uids.is_empty() {
            return;
        }
        self.revision += 1;
        let coming = self.order.split_off(self.at.map_or(0, |at| at + 1).min(self.order.len()));
        let mut places: HashMap<&str, u32> = coming.iter().map(|&i| (&*self.items[i as usize].uid, i)).collect();
        self.order.extend(uids.iter().filter_map(|uid| places.remove(&**uid)));
        self.order.extend(coming.into_iter().filter(|&i| places.contains_key(&*self.items[i as usize].uid)));
    }

    /// How many songs of the context are left.
    pub fn left(&self) -> usize {
        self.order.len() - self.at.map_or(0, |at| at + 1).min(self.order.len())
    }

    pub fn similar_left(&self) -> usize {
        self.similar.len()
    }

    fn uid(&mut self) -> Arc<str> {
        self.next_uid += 1;
        format!("gravify-{}", self.next_uid).into()
    }

    fn listed_items(&mut self, songs: Vec<(Uri, Option<Arc<str>>)>) -> Vec<Item> {
        let mut out = Vec::with_capacity(songs.len());
        for (uri, uid) in songs {
            let uid = uid.filter(|u| !u.is_empty()).unwrap_or_else(|| self.uid());
            out.push(Item { queued_by: None, uri, uid, from: From::Context });
        }
        out
    }

    /// Plays another context. What the user queued stays. `start` is a place in `songs`; without it playback starts
    /// at the top, or anywhere while shuffled.
    pub fn set_context(&mut self, context: Option<Uri>, songs: Vec<(Uri, Option<Arc<str>>)>, start: Option<usize>) {
        self.revision += 1;
        self.remember();
        self.context = context;
        if self.shuffle == Shuffle::Smart {
            self.shuffle = Shuffle::On;
        }
        self.items = self.listed_items(songs);
        self.listed = self.items.len();
        self.similar.clear();
        let start = start.filter(|&s| s < self.items.len()).map(|s| s as u32);
        self.order = (0..self.items.len() as u32).collect();
        self.at = None;
        if self.shuffle != Shuffle::Off {
            self.mix_order(start);
            self.at = (!self.order.is_empty()).then_some(0);
        } else if !self.order.is_empty() {
            self.at = Some(start.unwrap_or(0) as usize);
        }
        self.current = self.at.map(|at| self.items[self.order[at] as usize].clone());
        self.note_heard();
    }

    /// Puts another list under the song that plays and goes on. It stands at `start` there, or came in `between` and the
    /// list goes on behind `start`.
    pub fn change_context(
        &mut self,
        context: Option<Uri>,
        songs: Vec<(Uri, Option<Arc<str>>)>,
        start: Option<usize>,
        between: bool,
    ) {
        // A list that is still the same one keeps its order, as far as its songs are still there.
        let shuffled = self.shuffle != Shuffle::Off && self.context == context;
        let order: Vec<_> = self.later().filter(|_| shuffled).map(|i| i.uid.clone()).collect();
        // It is not over, so it is not remembered as one that was.
        let now = self.current.take();
        self.set_context(context, songs, start);
        self.arrange(&order);
        if let Some(mut now) = now.filter(|_| between) {
            if now.from != From::Autoplay {
                now.from = From::Queue;
            }
            self.current = Some(now);
            self.note_heard();
            if start.is_none() {
                self.at = None;
            }
        }
    }

    /// Whether the list begins with these songs and is at the one in the place `at`. `whole` when there are no more.
    pub fn is_listed(&self, songs: &[(Uri, Option<Arc<str>>)], at: Option<usize>, whole: bool) -> bool {
        let same = |(item, (uri, uid)): (&Item, &(Uri, Option<Arc<str>>))| {
            item.uri == *uri && uid.as_ref().is_none_or(|uid| uid.is_empty() || item.uid == *uid)
        };
        let here = self.at.and_then(|at| self.order.get(at)).map(|&i| i as usize);
        let fits = if whole { songs.len() == self.listed } else { songs.len() <= self.listed };
        here == at && fits && self.items.iter().zip(songs).all(same)
    }

    /// Where the current song would be in `songs`, which is this list without it: behind the nearest one before it.
    pub fn place_in(&self, songs: &[(Uri, Option<Arc<str>>)]) -> usize {
        let here = self.at.and_then(|at| self.order.get(at)).map_or(0, |&i| (i as usize).min(self.listed));
        let places: HashMap<&str, usize> =
            songs.iter().enumerate().filter_map(|(i, (_, uid))| Some((&**uid.as_ref()?, i))).collect();
        self.items[..here].iter().rev().find_map(|item| places.get(&*item.uid)).map_or(0, |i| i + 1)
    }

    /// Whether a row of the list has this id.
    pub fn lists(&self, uid: &str) -> bool {
        self.items.iter().any(|i| &*i.uid == uid)
    }

    /// The next page of the context that is playing.
    pub fn append(&mut self, songs: Vec<(Uri, Option<Arc<str>>)>) {
        self.revision += 1;
        let more = self.listed_items(songs);
        if self.shuffle == Shuffle::Smart {
            // A later page can reveal that a suggestion already belongs to this playlist.
            let seen: HashSet<_> = more.iter().map(|item| &item.uri).collect();
            let from = self.at.map_or(0, |at| at + 1);
            let mut pos = 0;
            self.order.retain(|&index| {
                pos += 1;
                if pos <= from || (index as usize) < self.listed {
                    return true;
                }
                let item = &self.items[index as usize];
                item.from != From::Suggestion || !seen.contains(&item.uri)
            });
        }
        // Moved songs sit behind the listed ones and shift.
        let shift = more.len() as u32;
        for i in &mut self.order {
            if *i as usize >= self.listed {
                *i += shift;
            }
        }
        let first = self.listed as u32;
        self.items.splice(self.listed..self.listed, more);
        self.listed += shift as usize;
        let mut new: Vec<u32> = (first..first + shift).collect();
        if self.shuffle == Shuffle::Off {
            self.order.extend(new);
            return;
        }
        self.dice.shuffle(&mut new);
        let from = self.at.map_or(0, |at| at + 1).min(self.order.len());
        for i in new {
            let place = from + self.dice.below(self.order.len() - from + 1);
            self.order.insert(place, i);
        }
    }

    pub fn needs_suggestions(&self) -> bool {
        if self.shuffle != Shuffle::Smart || self.current.as_ref().is_none_or(|i| i.from == From::Autoplay) {
            return false;
        }
        let needed = if self.current.as_ref().is_some_and(|item| item.from == From::Suggestion) { 3 } else { 2 };
        if self.left() < needed && (self.listed >= 3 || self.suggestions().next().is_some()) {
            return false;
        }
        !self.later().take(5).any(|item| item.from == From::Suggestion)
    }

    pub fn suggestions(&self) -> impl Iterator<Item = &Uri> {
        self.items[self.listed..].iter().filter(|i| i.from == From::Suggestion).map(|i| &i.uri)
    }

    /// Recommendations belong to this play order only. A manual queue still takes priority.
    pub fn suggest(&mut self, songs: Vec<Uri>) -> usize {
        if self.shuffle != Shuffle::Smart {
            return 0;
        }
        let mut seen: HashSet<_> = self
            .items
            .iter()
            .chain(&self.queued)
            .chain(&self.past)
            .chain(&self.current)
            .map(|i| i.uri.clone())
            .collect();
        let mut fresh = songs.into_iter().filter(|u| u.kind() == UriKind::Track && seen.insert(u.clone()));
        let from = self.at.unwrap_or(0);
        let mut count = 0;
        let mut places = Vec::new();
        for (pos, &index) in self.order.iter().enumerate().skip(from) {
            let row = &self.items[index as usize];
            if row.from == From::Suggestion {
                count = 0;
            } else if row.uri.kind() == UriKind::Track {
                count += 1;
                if count == 3 {
                    let Some(uri) = fresh.next() else { break };
                    places.push((pos + 1, uri));
                    count = 0;
                }
            }
        }
        if places.is_empty() && count > 0 && self.listed < 3 {
            // A short eligible list has room for one suggestion at the end.
            if let Some(uri) = fresh.next() {
                places.push((self.order.len(), uri));
            }
        }
        let added = places.len();
        for (n, (place, uri)) in places.into_iter().enumerate() {
            self.similar.retain(|s| s.uri != uri);
            let uid = self.uid();
            self.order.insert(place + n, self.items.len() as u32);
            self.items.push(Item { queued_by: None, uri, uid, from: From::Suggestion });
        }
        if added > 0 {
            self.revision += 1;
        }
        added
    }

    fn clear_suggestions(&mut self) {
        let mut remap = Vec::with_capacity(self.items.len());
        let mut kept = 0;
        self.items.retain(|item| {
            let keep = item.from != From::Suggestion;
            remap.push(keep.then_some(kept));
            kept += u32::from(keep);
            keep
        });
        // If the current item was injected it finishes, then we resume after its predecessor.
        self.at = self
            .at
            .and_then(|at| self.order[..=at].iter().filter(|&&i| remap[i as usize].is_some()).count().checked_sub(1));
        self.order = self.order.iter().filter_map(|&i| remap[i as usize]).collect();
    }

    pub fn set_similar(&mut self, songs: Vec<Uri>) {
        self.revision += 1;
        let known: HashSet<Uri> = self
            .items
            .iter()
            .chain(&self.past)
            .chain(&self.current)
            .chain(&self.similar)
            .map(|i| i.uri.clone())
            .collect();
        let mut fresh = Vec::new();
        for uri in songs {
            if !known.contains(&uri) && !fresh.contains(&uri) {
                fresh.push(uri);
            }
        }
        for uri in fresh {
            let uid = self.uid();
            self.similar.push_back(Item { queued_by: None, uri, uid, from: From::Autoplay });
        }
    }

    pub fn clear_similar(&mut self) {
        self.revision += 1;
        self.similar.clear();
    }

    pub fn set_shuffle(&mut self, shuffle: Shuffle) {
        self.revision += 1;
        if self.shuffle == Shuffle::Smart && shuffle != Shuffle::Smart {
            self.clear_suggestions();
        }
        let was = std::mem::replace(&mut self.shuffle, shuffle) != Shuffle::Off;
        let now = shuffle != Shuffle::Off;
        if was == now {
            return;
        }
        let here = self.at.and_then(|at| self.order.get(at)).copied();
        if now {
            self.mix_order(here);
            self.at = here.map(|_| 0);
        } else {
            // Songs that were moved in from the queue have no place in the list and play next.
            let from = self.at.map_or(0, |at| at + 1).min(self.order.len());
            let listed = self.listed;
            let moved: Vec<u32> = self.order[from..].iter().copied().filter(|&i| i as usize >= listed).collect();
            self.order = (0..listed as u32).collect();
            self.at = match here {
                Some(i) if (i as usize) < listed => Some(i as usize),
                Some(i) => {
                    self.order.insert(0, i);
                    Some(0)
                }
                None => None,
            };
            let next = self.at.map_or(0, |at| at + 1);
            self.order.splice(next..next, moved);
        }
    }

    /// How the next context is shuffled. The one that is here keeps its order.
    pub fn shuffle_next(&mut self, shuffle: Shuffle) {
        self.shuffle = shuffle;
    }

    /// A new random order of the whole context that starts with `first`.
    fn mix_order(&mut self, first: Option<u32>) {
        let mut rest: Vec<u32> = (0..self.items.len() as u32).filter(|&i| Some(i) != first).collect();
        self.dice.shuffle(&mut rest);
        if self.fewer_repeats && !self.heard.is_empty() {
            let age: HashMap<&Uri, usize> = self.heard.iter().rev().enumerate().map(|(i, u)| (u, i)).collect();
            // Of several random orders the one that brings what was heard lately as late as possible. Every order
            // stays possible, and a context that was heard completely is still shuffled.
            let score = |order: &[u32]| -> f64 {
                let len = order.len().max(1) as f64;
                let one = |(place, &i): (usize, &u32)| {
                    let lately = age.get(&self.items[i as usize].uri).map_or(0.0, |&a| 1.0 / (1.0 + a as f64 / 20.0));
                    lately * place as f64 / len
                };
                order.iter().enumerate().map(one).sum()
            };
            let mut best = score(&rest);
            for _ in 1..SHUFFLES {
                let mut other = rest.clone();
                self.dice.shuffle(&mut other);
                let s = score(&other);
                if s > best {
                    (rest, best) = (other, s);
                }
            }
        }
        self.order = first.into_iter().chain(rest).collect();
    }

    fn remember(&mut self) {
        if let Some(item) = self.current.take() {
            self.past.push(item);
            if self.past.len() > PAST {
                self.past.remove(0);
            }
        }
    }

    fn note_heard(&mut self) {
        if let Some(item) = &self.current {
            self.heard.retain(|u| u != &item.uri);
            self.heard.push_back(item.uri.clone());
            if self.heard.len() > 500 {
                self.heard.pop_front();
            }
        }
    }

    /// What will play when the current song ends by itself.
    pub fn coming(&self) -> Option<Item> {
        if self.repeat == Repeat::Track && self.current.is_some() {
            return self.current.clone();
        }
        self.after()
    }

    /// The song behind the current one, whatever "repeat one" says.
    fn after(&self) -> Option<Item> {
        if let Some(item) = self.queued.front() {
            return Some(item.clone());
        }
        let next = self.at.map_or(0, |at| at + 1);
        if let Some(&i) = self.order.get(next) {
            return Some(self.items[i as usize].clone());
        }
        if self.repeat == Repeat::Context && !self.order.is_empty() {
            return Some(self.items[self.order[0] as usize].clone());
        }
        self.similar.front().cloned()
    }

    /// The current song ended by itself.
    pub fn advance(&mut self) -> Option<Item> {
        self.revision += 1;
        if self.repeat == Repeat::Track && self.current.is_some() {
            return self.current.clone();
        }
        self.step()
    }

    /// The user asked for the next song. This leaves "repeat one", as the wish to hear another song is clear.
    pub fn skip(&mut self) -> Option<Item> {
        self.revision += 1;
        let next = self.after();
        next.as_ref()?;
        if self.repeat == Repeat::Track {
            self.repeat = Repeat::Off;
        }
        self.step()
    }

    fn step(&mut self) -> Option<Item> {
        self.after()?;
        self.remember();
        let next = self.at.map_or(0, |at| at + 1);
        self.current = if let Some(item) = self.queued.pop_front() {
            Some(item)
        } else if next < self.order.len() {
            self.at = Some(next);
            Some(self.items[self.order[next] as usize].clone())
        } else if self.repeat == Repeat::Context && !self.order.is_empty() {
            self.at = Some(0);
            Some(self.items[self.order[0] as usize].clone())
        } else {
            self.similar.pop_front()
        };
        self.note_heard();
        self.current.clone()
    }

    /// The song before in the context. A queued or similar song goes back to where the context was left.
    pub fn back(&mut self) -> Option<Item> {
        self.revision += 1;
        let at = self.at?;
        if let Some(before) = self.similar_before() {
            let now = self.current.replace(before);
            self.similar.extend(now);
            self.similar.rotate_right(1);
            self.repeat = if self.repeat == Repeat::Track { Repeat::Off } else { self.repeat };
            self.note_heard();
            return self.current.clone();
        }
        let on_context = self.on_context();
        let to = match (on_context, at) {
            (false, _) => at,
            (true, 0) if self.repeat == Repeat::Context => self.order.len() - 1,
            (true, 0) => return None,
            (true, _) => at - 1,
        };
        if self.repeat == Repeat::Track {
            self.repeat = Repeat::Off;
        }
        // A similar song is not lost by going back.
        if let Some(item) = self.current.take().filter(|c| c.from == From::Autoplay) {
            self.similar.push_front(item);
        }
        self.at = Some(to);
        self.current = Some(self.items[self.order[to] as usize].clone());
        self.note_heard();
        self.current.clone()
    }

    /// The similar song that played before the current similar one.
    fn similar_before(&mut self) -> Option<Item> {
        let similar = |i: &Item| i.from == From::Autoplay;
        if self.current.as_ref().is_some_and(similar) && self.past.last().is_some_and(similar) {
            return self.past.pop();
        }
        None
    }

    pub fn on_context(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|c| c.from == From::Context || (c.from == From::Suggestion && self.shuffle == Shuffle::Smart))
    }

    pub fn can_go_back(&self) -> bool {
        let on_context = self.on_context();
        self.at.is_some_and(|at| at > 0 || !on_context || self.repeat == Repeat::Context)
    }

    pub fn can_skip(&self) -> bool {
        self.after().is_some()
    }

    /// The context from the top, for when everything has been played.
    pub fn rewind(&mut self) -> Option<Item> {
        self.revision += 1;
        self.remember();
        self.at = (!self.order.is_empty()).then_some(0);
        self.current = self.at.map(|_| self.items[self.order[0] as usize].clone());
        self.current.clone()
    }

    pub fn add_attributed(&mut self, mut item: Item) {
        self.revision += 1;
        item.uid = self.uid();
        item.from = From::Queue;
        self.queued.push_back(item);
    }

    pub fn add(&mut self, uris: &[Uri]) {
        self.revision += 1;
        for uri in uris {
            let uid = self.uid();
            self.queued.push_back(Item { queued_by: None, uri: uri.clone(), uid, from: From::Queue });
        }
    }

    /// Only these songs are queued now. One that was before is still the same row.
    pub fn set_queued(&mut self, uris: &[Uri]) {
        self.revision += 1;
        let mut old: Vec<Item> = self.queued.drain(..).collect();
        for uri in uris {
            match old.iter().position(|i| i.uri == *uri) {
                Some(i) => self.queued.push_back(old.remove(i)),
                None => self.add(std::slice::from_ref(uri)),
            }
        }
    }

    /// Queues songs in front of a row, wherever that row is.
    pub fn insert(&mut self, uris: &[Uri], before: Option<&str>) {
        self.revision += 1;
        let new: Vec<Item> = uris
            .iter()
            .map(|uri| Item { queued_by: None, uri: uri.clone(), uid: self.uid(), from: From::Queue })
            .collect();
        self.put(new, before);
    }

    /// Plays one of the rows that are still to come. Everything before it is skipped; rows the user queued stay
    /// unless the row is one of them.
    pub fn jump(&mut self, uid: &str) -> Option<Item> {
        self.revision += 1;
        if let Some(i) = self.queued.iter().position(|q| &*q.uid == uid) {
            self.remember();
            self.queued.drain(..i);
            self.current = self.queued.pop_front();
        } else if let Some(at) = self.find_later(uid) {
            self.remember();
            self.at = Some(at);
            self.current = Some(self.items[self.order[at] as usize].clone());
        } else {
            let i = self.similar.iter().position(|s| &*s.uid == uid)?;
            self.remember();
            self.at = self.order.len().checked_sub(1);
            self.similar.drain(..i);
            self.current = self.similar.pop_front();
        }
        if self.repeat == Repeat::Track {
            self.repeat = Repeat::Off;
        }
        self.note_heard();
        self.current.clone()
    }

    /// The place in `order` of a row that is still to come.
    fn find_later(&self, uid: &str) -> Option<usize> {
        let from = self.at.map_or(0, |at| at + 1).min(self.order.len());
        self.order[from..].iter().position(|&i| &*self.items[i as usize].uid == uid).map(|p| p + from)
    }

    fn take(&mut self, uid: &str) -> Option<Item> {
        if let Some(i) = self.queued.iter().position(|q| &*q.uid == uid) {
            return self.queued.remove(i);
        }
        if let Some(at) = self.find_later(uid) {
            return Some(self.items[self.order.remove(at) as usize].clone());
        }
        let i = self.similar.iter().position(|s| &*s.uid == uid)?;
        self.similar.remove(i)
    }

    pub fn remove(&mut self, uids: &[Arc<str>]) {
        self.revision += 1;
        for uid in uids {
            self.take(uid);
        }
    }

    /// Moves rows that are still to come in front of another one, or behind everything the user queued.
    pub fn shift(&mut self, uid: &str, before: Option<&str>) {
        self.revision += 1;
        let there = |q: &Self, uid: &str| {
            q.queued.iter().any(|i| &*i.uid == uid)
                || q.find_later(uid).is_some()
                || q.similar.iter().any(|i| &*i.uid == uid)
        };
        if before == Some(uid) || before.is_some_and(|b| !there(self, b)) {
            return;
        }
        if let Some(item) = self.take(uid) {
            self.put(vec![item], before);
        }
    }

    fn put(&mut self, new: Vec<Item>, before: Option<&str>) {
        let queue = |mut item: Item| {
            item.from = From::Queue;
            item
        };
        let Some(before) = before else {
            self.queued.extend(new.into_iter().map(queue));
            return;
        };
        if let Some(i) = self.queued.iter().position(|q| &*q.uid == before) {
            for (n, item) in new.into_iter().enumerate() {
                self.queued.insert(i + n, queue(item));
            }
        } else if let Some(at) = self.find_later(before) {
            for (n, mut item) in new.into_iter().enumerate() {
                if item.from != From::Suggestion {
                    item.from = From::Context;
                }
                self.items.push(item);
                self.order.insert(at + n, self.items.len() as u32 - 1);
            }
        } else if let Some(i) = self.similar.iter().position(|s| &*s.uid == before) {
            for (n, mut item) in new.into_iter().enumerate() {
                item.from = From::Autoplay;
                self.similar.insert(i + n, item);
            }
        } else {
            self.queued.extend(new.into_iter().map(queue));
        }
    }

    /// The current song was a queued one that came in between. The context goes on where it is, or at its top when
    /// `begun` is false.
    pub fn interject(&mut self, uri: Uri, begun: bool) {
        self.revision += 1;
        let uid = self.uid();
        self.current = Some(Item { queued_by: None, uri, uid, from: From::Queue });
        self.note_heard();
        if !begun {
            self.at = None;
        }
    }

    /// Puts other rows in the place of those that are still to come. Whoever sends them has seen only the first
    /// `shown` rows behind the queued ones, so what comes after those stays.
    pub fn set_coming(&mut self, rows: Vec<Item>, shown: usize) {
        self.revision += 1;
        let from = self.at.map_or(0, |at| at + 1).min(self.order.len());
        let seen = (self.order.len() - from).min(shown);
        let seen_similar = if self.repeat == Repeat::Context { 0 } else { (shown - seen).min(self.similar.len()) };
        let order: Vec<u32> = self.order.splice(from..from + seen, []).collect();
        let mut places: HashMap<Arc<str>, u32> =
            order.into_iter().map(|i| (self.items[i as usize].uid.clone(), i)).collect();
        let others = self.queued.drain(..).chain(self.similar.drain(..seen_similar));
        let mut others: HashMap<Arc<str>, Item> = others.map(|i| (i.uid.clone(), i)).collect();
        let (mut next, mut similar) = (Vec::new(), Vec::new());
        for row in rows {
            let place = places.remove(&row.uid);
            if let (Some(i), From::Context) = (place, row.from) {
                next.push(i);
                continue;
            }
            let known = place.map(|i| self.items[i as usize].clone()).or_else(|| others.remove(&row.uid));
            let mut item = known.unwrap_or_else(|| Item { uid: self.uid(), ..row.clone() });
            if row.queued_by.is_some() {
                item.queued_by.clone_from(&row.queued_by);
            }
            item.from = row.from;
            match row.from {
                From::Queue => self.queued.push_back(item),
                From::Autoplay => similar.push(item),
                From::Context | From::Suggestion => {
                    self.items.push(item);
                    next.push(self.items.len() as u32 - 1);
                }
            }
        }
        self.order.splice(from..from, next);
        for item in similar.into_iter().rev() {
            self.similar.push_front(item);
        }
    }

    /// The first coming row with this song.
    pub fn find(&self, uri: &Uri) -> Option<Arc<str>> {
        self.queued.iter().chain(self.later()).find(|i| i.uri == *uri).map(|i| i.uid.clone())
    }

    pub fn clear_queued(&mut self) {
        self.revision += 1;
        self.queued.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs(n: usize) -> Vec<(Uri, Option<Arc<str>>)> {
        (0..n).map(|i| (Uri::track(&format!("s{i}")), Some(format!("u{i}").into()))).collect()
    }

    fn playing(n: usize, start: usize) -> Queue {
        let mut q = Queue::new(7);
        q.set_context(Some(Uri::playlist("p")), songs(n), Some(start));
        q
    }

    fn id(item: Option<Item>) -> String {
        item.map_or("-".into(), |i| i.uri.id().to_string())
    }

    fn later(q: &Queue) -> Vec<String> {
        q.later().map(|i| i.uri.id().to_string()).collect()
    }

    #[test]
    fn smart_shuffle_interleaves_fresh_tracks_without_replacing_a_manual_queue() {
        let mut q = playing(9, 0);
        q.add(&[Uri::track("manual")]);
        q.set_shuffle(Shuffle::Smart);
        let order = later(&q);
        assert_eq!(q.suggest(["manual", "s1", "a", "a", "b", "c"].map(Uri::track).into()), 3);
        let rows = later(&q);
        assert_eq!([rows[2].as_str(), rows[6].as_str(), rows[10].as_str()], ["a", "b", "c"]);
        assert_eq!(id(q.skip()), "manual");
        q.set_shuffle(Shuffle::On);
        assert_eq!(later(&q), order);
        q.set_shuffle(Shuffle::Off);
        assert_eq!(later(&q), ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"]);
    }

    #[test]
    fn smart_shuffle_turning_off_during_a_suggestion_keeps_the_audio_and_drops_the_rest() {
        let mut q = playing(9, 0);
        q.set_shuffle(Shuffle::Smart);
        q.suggest(vec![Uri::track("a"), Uri::track("b")]);
        let order = later(&q);
        q.advance();
        q.skip();
        assert_eq!(id(q.advance()), "a");
        assert_eq!(id(q.back()), order[1]);
        assert_eq!(id(q.skip()), "a");
        q.set_shuffle(Shuffle::On);
        assert_eq!(id(q.current().cloned()), "a");
        assert_eq!(id(q.skip()), order[3]);
        assert!(q.later().all(|i| i.from != From::Suggestion));
    }

    #[test]
    fn smart_shuffle_later_pages_and_removal_do_not_duplicate_suggestions() {
        let mut q = playing(7, 0);
        q.set_shuffle(Shuffle::Smart);
        q.suggest(vec![Uri::track("a"), Uri::track("b")]);
        let uid = q.later().find(|i| i.uri == Uri::track("a")).unwrap().uid.clone();
        q.remove(&[uid]);
        q.append(vec![(Uri::track("b"), None)]);
        assert_eq!(later(&q).iter().filter(|s| *s == "b").count(), 1);
        assert!(q.later().all(|i| i.from == From::Context));
        q.set_shuffle(Shuffle::Off);
        assert_eq!(q.left(), 7);
    }

    #[test]
    fn smart_shuffle_keeps_repeat_and_autoplay_separate_on_short_lists() {
        let mut q = playing(2, 0);
        q.set_shuffle(Shuffle::Smart);
        assert!(q.needs_suggestions());
        q.set_similar(vec![Uri::track("a"), Uri::track("after")]);
        assert_eq!(q.suggest(vec![Uri::track("a")]), 1);
        assert_eq!(later(&q), ["s1", "a", "after"]);
        q.set_repeat(Repeat::Context);
        assert_eq!(later(&q), ["s1", "a"]);
        q.skip();
        assert_eq!(id(q.advance()), "a");
        assert!(!q.needs_suggestions());
        assert_eq!(id(q.coming()), "s0");
        q.set_repeat(Repeat::Off);
        assert_eq!(id(q.advance()), "after");
        assert_eq!(q.current().unwrap().from, From::Autoplay);
        assert!(q.advance().is_none());
    }

    #[test]
    fn a_context_plays_in_order_and_ends() {
        let mut q = playing(3, 1);
        assert_eq!(id(q.current().cloned()), "s1");
        assert_eq!(id(q.coming()), "s2");
        assert_eq!(id(q.advance()), "s2");
        assert_eq!((id(q.coming()), id(q.advance())), ("-".into(), "-".into()));
        assert_eq!(id(q.current().cloned()), "s2", "the last song stays when nothing follows");
    }

    #[test]
    fn queued_songs_come_first_and_the_context_goes_on_after_them() {
        let mut q = playing(3, 0);
        q.add(&[Uri::track("x"), Uri::track("y")]);
        assert_eq!([id(q.advance()), id(q.advance()), id(q.advance())], ["x", "y", "s1"]);
    }

    #[test]
    fn queued_songs_survive_another_context() {
        let mut q = playing(3, 0);
        q.add(&[Uri::track("x")]);
        q.set_context(Some(Uri::album("a")), songs(2), None);
        assert_eq!([id(q.advance()), id(q.advance())], ["x", "s1"]);
    }

    #[test]
    fn repeat_one_repeats_until_the_user_skips() {
        let mut q = playing(3, 0);
        q.set_repeat(Repeat::Track);
        assert_eq!([id(q.coming()), id(q.advance())], ["s0", "s0"]);
        assert_eq!(id(q.skip()), "s1");
        assert_eq!(q.repeat(), Repeat::Off);
    }

    #[test]
    fn repeat_context_starts_over_in_both_directions() {
        let mut q = playing(2, 1);
        q.set_repeat(Repeat::Context);
        assert_eq!([id(q.coming()), id(q.advance())], ["s0", "s0"]);
        assert_eq!(id(q.back()), "s1");
    }

    #[test]
    fn back_leaves_a_queued_song_for_the_context() {
        let mut q = playing(3, 1);
        q.add(&[Uri::track("x")]);
        q.advance();
        assert!(q.can_go_back());
        assert_eq!([id(q.back()), id(q.back()), id(q.back())], ["s1", "s0", "-"]);
        assert_eq!(id(q.current().cloned()), "s0");
    }

    #[test]
    fn shuffle_keeps_the_current_song_and_every_other_one() {
        let mut q = playing(50, 20);
        q.set_shuffle(Shuffle::On);
        assert_eq!(id(q.current().cloned()), "s20");
        let mut all = later(&q);
        assert_eq!(all.len(), 49);
        assert_ne!(all, (0..50).filter(|i| *i != 20).map(|i| format!("s{i}")).collect::<Vec<_>>());
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 49);
        q.advance();
        let now: usize = id(q.current().cloned())[1..].parse().unwrap();
        q.set_shuffle(Shuffle::Off);
        assert_eq!(later(&q).first().cloned(), (now < 49).then(|| format!("s{}", now + 1)));
    }

    #[test]
    fn a_shuffled_context_starts_with_the_chosen_song() {
        let mut q = Queue::new(3);
        q.set_shuffle(Shuffle::On);
        q.set_context(None, songs(30), Some(12));
        assert_eq!(id(q.current().cloned()), "s12");
        let mut firsts = HashSet::new();
        for _ in 0..20 {
            q.set_context(None, songs(30), None);
            firsts.insert(id(q.current().cloned()));
        }
        assert!(firsts.len() > 3, "without a chosen song it starts anywhere: {firsts:?}");
    }

    #[test]
    fn fewer_repeats_brings_what_was_heard_later() {
        let place = |fewer: bool| {
            let mut sum = 0;
            for seed in 1..60 {
                let mut q = Queue::new(seed * 7919);
                q.set_fewer_repeats(fewer);
                q.set_context(None, songs(40), Some(0));
                for _ in 0..9 {
                    q.advance();
                }
                q.set_shuffle(Shuffle::On);
                q.set_context(None, songs(40), Some(39));
                sum += later(&q).iter().position(|s| s == "s5").unwrap();
            }
            sum
        };
        assert!(place(true) > place(false) * 11 / 10, "{} against {}", place(true), place(false));
    }

    #[test]
    fn pages_are_added_behind_or_mixed_in() {
        let mut q = playing(2, 0);
        q.append(vec![(Uri::track("n"), None)]);
        assert_eq!(later(&q), ["s1", "n"]);
        q.set_shuffle(Shuffle::On);
        q.append(songs(30).split_off(20));
        assert_eq!(later(&q).len(), 12);
        assert_eq!(id(q.current().cloned()), "s0");
    }

    #[test]
    fn a_page_after_a_moved_song_does_not_mix_up_the_rows() {
        let mut q = playing(3, 0);
        q.insert(&[Uri::track("x")], Some("u2"));
        assert_eq!(later(&q), ["s1", "x", "s2"]);
        q.append(vec![(Uri::track("n"), None)]);
        assert_eq!(later(&q), ["s1", "x", "s2", "n"]);
        q.set_shuffle(Shuffle::On);
        q.set_shuffle(Shuffle::Off);
        assert_eq!(later(&q), ["x", "s1", "s2", "n"]);
    }

    #[test]
    fn rows_move_within_and_between_the_lists() {
        let mut q = playing(5, 0);
        q.add(&[Uri::track("x"), Uri::track("y")]);
        let uid = |q: &Queue, i: usize| q.queued().nth(i).unwrap().uid.clone();
        let (x, y) = (uid(&q, 0), uid(&q, 1));
        q.shift(&y, Some(&x));
        assert_eq!(q.queued().map(|i| i.uri.id()).collect::<Vec<_>>(), ["y", "x"]);
        q.shift("u4", Some("u1"));
        assert_eq!(later(&q), ["s4", "s1", "s2", "s3"]);
        q.shift("u2", Some(&x));
        assert_eq!(q.queued().map(|i| i.uri.id()).collect::<Vec<_>>(), ["y", "s2", "x"]);
        assert!(q.queued().all(|i| i.from == From::Queue));
        q.shift(&y, Some("u3"));
        assert_eq!(later(&q), ["s4", "s1", "y", "s3"]);
        q.shift("u3", Some("gone"));
        assert_eq!(later(&q), ["s4", "s1", "y", "s3"], "an unknown target changes nothing");
        q.remove(&[x, "u1".into()]);
        assert_eq!((q.queued().len(), later(&q)), (1, vec!["s4".into(), "y".into(), "s3".into()]));
    }

    #[test]
    fn a_row_can_be_played_out_of_turn() {
        let mut q = playing(5, 0);
        q.add(&[Uri::track("x"), Uri::track("y"), Uri::track("z")]);
        let y = q.queued().nth(1).unwrap().uid.clone();
        assert_eq!(id(q.jump(&y)), "y");
        assert_eq!(id(q.jump("u3")), "s3");
        assert_eq!(id(q.coming()), "z", "queued songs stay when a row of the context is played");
        assert_eq!(id(q.jump("nothing")), "-");
        assert_eq!(id(q.current().cloned()), "s3");
    }

    #[test]
    fn similar_songs_follow_the_context_once() {
        let mut q = playing(2, 1);
        q.set_similar(vec![Uri::track("s0"), Uri::track("m"), Uri::track("m"), Uri::track("k")]);
        assert_eq!(later(&q), ["m", "k"]);
        assert_eq!(id(q.advance()), "m");
        assert_eq!(q.current().unwrap().from, From::Autoplay);
        assert_eq!(id(q.back()), "s1");
        assert_eq!(id(q.advance()), "m", "going back does not lose it");
        assert_eq!([id(q.advance()), id(q.back()), id(q.back())], ["k", "m", "s1"]);
        assert_eq!(later(&q), ["m", "k"]);
        q.set_repeat(Repeat::Context);
        assert!(later(&q).is_empty(), "a context that starts over has nothing behind it");
        q.set_repeat(Repeat::Off);
        assert_eq!(later(&q), ["m", "k"]);
    }

    #[test]
    fn rows_from_another_device_replace_those_it_has_seen() {
        let mut q = playing(9, 0);
        q.add(&[Uri::track("x"), Uri::track("y")]);
        let y = q.queued().nth(1).unwrap().clone();
        let row = |uid: &str, id: &str, from| Item { queued_by: None, uri: Uri::track(id), uid: uid.into(), from };
        let rows = vec![
            y.clone(),
            row("u3", "s3", From::Queue),
            row("", "new", From::Queue),
            row("u4", "s4", From::Context),
            row("u1", "s1", From::Context),
            row("", "other", From::Context),
        ];
        q.set_coming(rows, 4);
        assert_eq!(q.queued().map(|i| i.uri.id()).collect::<Vec<_>>(), ["y", "s3", "new"]);
        assert_eq!(later(&q), ["s4", "s1", "other", "s5", "s6", "s7", "s8"], "rows it has not seen stay");
        assert!(q.queued().next() == Some(&y) && q.queued().all(|i| !i.uid.is_empty() && i.from == From::Queue));
        q.set_similar(vec![Uri::track("m"), Uri::track("k")]);
        let m = q.later().nth(7).unwrap().clone();
        q.set_coming(vec![row("u5", "s5", From::Context), m], 80);
        assert_eq!((q.queued().len(), later(&q)), (0, vec!["s5".to_string(), "m".into()]));
        assert_eq!(q.find(&Uri::track("m")), q.later().nth(1).map(|i| i.uid.clone()));
    }

    #[test]
    fn a_queued_song_can_come_from_another_device_with_its_context() {
        let mut q = playing(3, 1);
        q.interject(Uri::track("x"), true);
        assert_eq!((id(q.current().cloned()), later(&q)), ("x".into(), vec!["s2".to_string()]));
        assert_eq!(id(q.back()), "s1");
        q.interject(Uri::track("x"), false);
        assert_eq!(later(&q), ["s0", "s1", "s2"]);
    }

    #[test]
    fn an_empty_context_plays_nothing() {
        let mut q = Queue::new(1);
        q.set_context(None, Vec::new(), None);
        assert!(q.current().is_none() && q.coming().is_none() && q.back().is_none() && q.rewind().is_none());
        q.set_shuffle(Shuffle::On);
        q.set_shuffle(Shuffle::Off);
        q.add(&[Uri::track("x")]);
        assert_eq!(id(q.advance()), "x");
    }
}
