//! Decides what the deck plays. Commands and answers go in, wishes come out; nothing here waits or does I/O.

use crate::deck::{Deck, DeckState, Playback};
use crate::queue::{From, Item, Queue};
use crate::session::{made_up, Session};
use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
use gravify_model::{PlaylistItemContent, Track, TransitionRecipe, Uri, UriKind};
use gravify_state::dialogs::{SleepTimer, TimerOptions};
use gravify_state::player::{Allowed, Context, Playing};
use gravify_state::settings::Settings;
use gravify_state::store::Hidden;
use gravify_state::{Command, PlayingKind, Repeat, Report, Shuffle, StartAt};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// How many rows of the context and of what follows it others get to see.
pub const ROWS: usize = 80;
/// "Previous" restarts the song when it has played this long.
const RESTART_AFTER_MS: u64 = 3000;
/// How many coming and past songs get their names loaded.
const LOOK_AHEAD: usize = 50;
/// The next page of a context is loaded when so few songs are left.
const PAGE_WHEN_LEFT: usize = 20;
/// Similar songs are looked for when so few songs are left.
const SIMILAR_WHEN_LEFT: usize = 10;
/// And looked for again when so few of them are left.
const MORE_SIMILAR_WHEN_LEFT: usize = 3;
/// How many explicit songs are passed beyond those that are waiting.
const PASSED_AT_MOST: usize = 50;
/// Songs in a row that fail before playback stops.
const FAILURES: u32 = 5;
/// A longer rest than this, in milliseconds, is not waited for: the music would come back when nobody expects it.
const LONGEST_REST: u64 = 300_000;
/// Seconds between two skips that belong together, and how long the last of them waits for another one.
const QUICK_SKIP: f64 = 0.6;
const SKIPS_SETTLE: f64 = 0.3;
/// A correction of the position smaller than this is not worth a report.
const DRIFT_MS: f64 = 250.0;
/// The song that plays goes on undisturbed when another device wants it at a place no further away than this. What it
/// names is where a third player was a moment ago: that one started a little earlier or later than ours, and its word
/// took time to get here.
const NEAR_MS: u64 = 3000;
/// A page that fails so often is left out.
const PAGE_TRIES: u8 = 3;
/// How many pages are searched for the song to start with.
const SEARCHED_PAGES: u8 = 50;
/// How often the last session is asked for before it is given up.
const RESTORE_TRIES: u8 = 6;
/// Seconds to wait after a request that failed. Doubles up to the longest.
const WAIT: f64 = 5.0;
const LONGEST_WAIT: f64 = 300.0;
/// So often a song that could not be described is asked for again. That takes five minutes.
const UNCLEAR_TRIES: u8 = 6;

/// One row of a context: what it is and the id of the row, if the context has ids.
pub type Song = (Uri, Option<Arc<str>>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Songs {
    pub name: Arc<str>,
    pub songs: Vec<Song>,
    /// Addresses of further pages.
    pub more: Vec<Arc<str>>,
    /// True when the resolved playlist context has an active `mix` lens.
    pub mixed: bool,
    /// Per-pair transition recipes from the `mix` lens, keyed by `(track_a_uri, track_b_uri)`.
    pub transitions: HashMap<(Uri, Uri), TransitionRecipe>,
}

/// Pages that a page names come right after it.
fn put_first(mut more: Vec<Arc<str>>, pages: &mut Vec<Arc<str>>) {
    more.retain(|url| !pages.contains(url));
    more.append(pages);
    *pages = more;
}

fn place_of(at: &StartAt, songs: &[Song]) -> Option<usize> {
    match at {
        StartAt::Uid(uid) => songs.iter().position(|(_, u)| u.as_ref() == Some(uid)),
        StartAt::Item(uri) => songs.iter().position(|(u, _)| u == uri),
        StartAt::Index(i) => Some(*i).filter(|i| *i < songs.len()),
    }
}

impl Songs {
    pub(crate) fn add(&mut self, page: Songs) {
        self.songs.extend(page.songs);
        self.mixed |= page.mixed;
        self.transitions.extend(page.transitions);
        put_first(page.more, &mut self.more);
    }
}

/// Where playback was when the app was closed.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub context: Uri,
    pub item: Uri,
    pub uid: Arc<str>,
    pub position_ms: u64,
    pub shuffle: Shuffle,
}

/// Playback as another device had it, or as it asks for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handover {
    pub context: Option<Uri>,
    /// The songs of the context. Empty when they have to be looked up.
    pub songs: Vec<Song>,
    pub start: Option<StartAt>,
    /// The song itself, in case `start` names a row that is gone.
    pub item: Option<Uri>,
    pub position_ms: u64,
    pub play: bool,
    /// `None` leaves these as they are.
    pub shuffle: Option<Shuffle>,
    pub repeat: Option<Repeat>,
    pub queued: Option<Vec<Uri>>,
    /// `item` was queued. `start` is where the context was left for it.
    pub from_queue: bool,
    /// The song starts from its beginning, also when it plays already.
    pub anew: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub autoplay: bool,
    pub fewer_repeats: bool,
    pub playback: Playback,
}

impl Default for Options {
    fn default() -> Self {
        Self::from(&Settings::default())
    }
}

impl std::convert::From<&Settings> for Options {
    fn from(s: &Settings) -> Self {
        Self { autoplay: s.autoplay, fewer_repeats: s.fewer_repeats, playback: s.into() }
    }
}

/// What the host of the Jam sets in front of our own settings, which stay as they are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foreign {
    /// `None`: our own key and tempo count.
    pub tunes: Option<Arc<KeyTempoStore>>,
    pub crossfade_ms: u32,
}

#[derive(Debug)]
pub enum Input {
    Command(Command),
    Restore(Saved),
    /// Goes on where the program before this one has stopped a moment ago.
    Resume(Box<Session>),
    /// Ends with [`Output::Taken`] once it is loaded.
    Take(Box<Handover>),
    /// The same after the other device has gone. It is shown here, but we do not become the device that plays.
    /// The songs are used when the context cannot be looked up.
    Rest(Box<Handover>),
    /// All coming rows, as another device wants them.
    Coming(Vec<Item>),
    /// The list that plays has changed. Its songs are looked up when they were not sent along.
    Renew {
        context: Uri,
        songs: Vec<Song>,
    },
    AddAttributed(Item),
    /// Skip to a coming row, or to the first one with this song.
    Jump {
        uid: Arc<str>,
        uri: Option<Uri>,
    },
    /// Songs of another player whose names are needed too.
    Watch(Vec<Uri>),
    Options(Options),
    /// Whether the account plays explicit content.
    Explicit(bool),
    /// Songs and artists the account never wants to hear.
    Hidden(Box<Hidden>),
    /// There are other songs on this PC than before.
    LocalFiles,
    /// Key & tempo extension toggle and per-song/global adjustments.
    KeyTempo {
        enabled: bool,
        store: Box<KeyTempoStore>,
    },
    /// What counts instead while we are somebody's guest.
    Foreign(Option<Box<Foreign>>),
    /// The song runs at this times its speed, to come nearer to the host. Nobody is told.
    Nudge(f32),
    /// To the next song, at this place of it.
    GoOn(u64),
    /// A song that only the host of the Jam told of comes in between. `then`: what plays now is heard again after it.
    StandIn {
        song: Uri,
        at_ms: u64,
        then: bool,
    },
    /// Live mix state and pair transitions for a playlist (takes effect from the next song without restarting).
    UpdateMix {
        playlist: Uri,
        mixed: bool,
        transitions: HashMap<(Uri, Uri), TransitionRecipe>,
    },
    /// The same for one pair, however long the playlist is.
    NextTransition {
        playlist: Uri,
        pair: (Uri, Uri),
        recipe: Option<Box<TransitionRecipe>>,
    },
    /// Counted from the time that [`Core::tick`] was last told.
    Sleep(SleepTimer),
    Deck(DeckState),
    Context {
        ticket: u64,
        answer: Option<Songs>,
    },
    Page {
        ticket: u64,
        answer: Option<Songs>,
    },
    Eligibility {
        ticket: u64,
        enabled: bool,
    },
    Suggestions {
        ticket: u64,
        answer: Option<Vec<Track>>,
    },
    Similar {
        ticket: u64,
        answer: Option<Vec<Uri>>,
    },
    Names {
        asked: Vec<Uri>,
        answer: Option<Vec<PlaylistItemContent>>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// Answered with [`Input::Context`].
    Resolve {
        ticket: u64,
        uri: Uri,
    },
    /// Answered with [`Input::Page`].
    Page {
        ticket: u64,
        url: Arc<str>,
    },
    Eligibility {
        ticket: u64,
        context: Uri,
    },
    Suggestions {
        ticket: u64,
        context: Uri,
        skip: Vec<Uri>,
    },
    /// Answered with [`Input::Similar`]. The newest of `recent` is last.
    Similar {
        ticket: u64,
        context: Uri,
        recent: Vec<Uri>,
    },
    /// Answered with [`Input::Names`].
    Names(Vec<Uri>),
    /// Playback of another device goes on here now.
    Taken,
    /// A command could not be carried out.
    Failed,
    /// Nothing is left to play but explicit content, which is turned off.
    Refused,
    /// The output does not open, so the song waits on pause.
    Mute,
    /// The service wants a rest before the next song.
    Rests {
        seconds: u32,
        /// It is tried once more by itself.
        again: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sleep {
    /// Seconds on the clock of [`Core::tick`].
    At(f64),
    /// When the current item has ended.
    AtEnd,
}

struct Wanted {
    ticket: u64,
    uri: Uri,
    start: Option<StartAt>,
    /// The song at `start`, if it is known.
    item: Option<Uri>,
    /// The same for a row of the list that plays already. Only to show it.
    shown: Option<Uri>,
    at_ms: u64,
    play: bool,
    /// The pages that came without the song to start with, and the page that is asked for.
    found: Option<(Songs, Arc<str>)>,
    pages_left: u8,
    /// How the list is shuffled from its first song on. `None` leaves it as it is.
    shuffle: Option<Shuffle>,
    /// Rows of the context that come next, by their ids.
    coming: Vec<Arc<str>>,
    /// True when a transferred song came from the manual queue.
    handover: Option<bool>,
    /// Set for what a device left behind: songs to fall back on.
    rest: Option<Vec<Song>>,
    /// The song plays already and goes on. Only its list is looked up.
    stays: bool,
    start_reason: &'static str,
}

impl Wanted {
    fn new(uri: Uri, start: Option<StartAt>, item: Option<Uri>, play: bool) -> Self {
        let start_reason = if start.is_some() { "clickrow" } else { "playbtn" };
        Self {
            ticket: 0,
            uri,
            start,
            item,
            shown: None,
            at_ms: 0,
            play,
            handover: None,
            rest: None,
            stays: false,
            found: None,
            pages_left: SEARCHED_PAGES,
            shuffle: None,
            coming: Vec::new(),
            start_reason,
        }
    }
}

#[derive(Default)]
struct SmartShuffle {
    checking: Option<u64>,
    enabled: bool,
    requested: bool,
    pending: Option<u64>,
    exhausted: bool,
}

pub struct Core {
    smart: SmartShuffle,
    pub queue: Queue,
    options: Options,
    tunes: (bool, KeyTempoStore),
    foreign: Option<Foreign>,
    nudge: f32,
    deck: DeckState,
    names: HashMap<Uri, PlaylistItemContent>,
    names_revision: u64,
    /// Songs that Spotify has no name for.
    gone: HashSet<Uri>,
    /// Songs that Spotify has and could not describe, with how often that was so, and when they are asked for again.
    unclear: HashMap<Uri, u8>,
    unclear_until: Option<f64>,
    asked: HashSet<Uri>,
    watched: Vec<Uri>,
    context_name: Arc<str>,
    context_mixed: bool,
    transitions: HashMap<(Uri, Uri), TransitionRecipe>,
    active_transition: Option<TransitionRecipe>,
    pages: Vec<Arc<str>>,
    /// The page that is asked for.
    page_ticket: Option<(u64, Arc<str>)>,
    page_failures: u8,
    /// After a request failed the next ones wait until this time on the clock of [`Core::tick`].
    retry_at: Option<f64>,
    wait: f64,
    wanted: Option<Wanted>,
    /// The last session until it is loaded, and how often it was asked for.
    unplayed: Option<(Saved, u8)>,
    similar_ticket: Option<u64>,
    /// The song that similar ones were last looked for after, so that an empty answer is not asked for again.
    similar_after: Option<Uri>,
    /// The deck was told to load a song and has not started it yet.
    loading: bool,
    /// Whether it was told to play it at once.
    load_plays: bool,
    allow_explicit: bool,
    hidden: Hidden,
    /// Where in the current song the deck was told to begin.
    load_at: u64,
    /// When the current song is loaded once more, after the service wanted a rest.
    rests_until: Option<f64>,
    /// That was done, and nothing has played since.
    rested: bool,
    /// When the user last went to another song.
    skipped_at: f64,
    /// Skips follow each other quickly, and the current song is loaded once they stop. Every load asks the service
    /// for a key, and it soon wants a rest from somebody who asks for each song on the way.
    load_due: Option<f64>,
    /// The current song, while nobody knows whether it is explicit.
    unnamed: Option<Arc<str>>,
    /// The current song is one to pass over and the deck has not got it.
    loaded_nothing: bool,
    /// The song before was stopped for one that is still looked for.
    hushed: bool,
    refused: bool,
    following: Option<Item>,
    failures: u32,
    waits_for_similar: bool,
    sleep: Option<Sleep>,
    now: f64,
    ticket: u64,
    shown: Option<Arc<Playing>>,
    /// `shown` stands there without a name.
    nameless: bool,
    reported: Option<(Report, f64)>,
    /// What the last order did to the sound, for the log.
    did: Option<&'static str>,
    reason_start: &'static str,
    reason_end: &'static str,
}

impl Core {
    pub fn new(seed: u64) -> Self {
        Self {
            smart: SmartShuffle::default(),
            queue: Queue::new(seed),
            options: Options::default(),
            tunes: Default::default(),
            foreign: None,
            nudge: 1.0,
            deck: DeckState::default(),
            names: HashMap::new(),
            names_revision: 0,
            gone: HashSet::new(),
            unclear: HashMap::new(),
            unclear_until: None,
            asked: HashSet::new(),
            watched: Vec::new(),
            context_name: "".into(),
            context_mixed: false,
            transitions: HashMap::new(),
            active_transition: None,
            pages: Vec::new(),
            page_ticket: None,
            page_failures: 0,
            retry_at: None,
            wait: WAIT,
            wanted: None,
            unplayed: None,
            similar_ticket: None,
            similar_after: None,
            loading: false,
            load_plays: false,
            allow_explicit: true,
            hidden: Hidden::default(),
            load_at: 0,
            rests_until: None,
            rested: false,
            skipped_at: f64::NEG_INFINITY,
            load_due: None,
            unnamed: None,
            loaded_nothing: false,
            hushed: false,
            refused: false,
            following: None,
            failures: 0,
            waits_for_similar: false,
            sleep: None,
            now: 0.0,
            ticket: 0,
            shown: None,
            nameless: false,
            reported: None,
            did: None,
            reason_start: "appload",
            reason_end: "endplay",
        }
    }

    /// What was done to the sound since this was asked last. `None`: nothing.
    pub fn did(&mut self) -> Option<&'static str> {
        self.did.take()
    }

    /// The deck as it was looked at last.
    pub fn deck(&self) -> &DeckState {
        &self.deck
    }

    /// The song that the queue stands at can be heard.
    pub fn is_audible(&self) -> bool {
        let here = || self.deck.uri.as_ref() == self.queue.current().map(|i| &i.uri);
        self.deck.playing && !self.deck.loading && !self.loading && self.load_due.is_none() && here()
    }

    /// Why the song started, and why the one before was left.
    pub fn play_reasons(&self) -> (&'static str, &'static str) {
        (self.reason_start, self.reason_end)
    }

    pub fn handle(&mut self, input: Input, deck: &mut dyn Deck) -> Vec<Output> {
        let mut out = Vec::new();
        match input {
            Input::Command(c) => self.command(c, deck, &mut out),
            Input::Restore(saved) => {
                if self.queue.current().is_none() && self.wanted.is_none() {
                    self.unplayed = Some((saved, 0));
                    self.restore(deck, &mut out);
                }
            }
            Input::Resume(mut session) => {
                if self.queue.current().is_none() && self.wanted.is_none() {
                    // When it cannot go on, the song at least comes back later.
                    self.unplayed = Some((session.song.clone(), 0));
                    let (coming, plays) = (std::mem::take(&mut session.coming), session.playing);
                    self.take_over((*session).into(), !plays, deck, &mut out);
                    if let Some(wish) = &mut self.wanted {
                        (wish.coming, wish.start_reason) = (coming, "appload");
                    }
                }
            }
            Input::Take(h) => self.take_over(*h, false, deck, &mut out),
            Input::Rest(h) => self.take_over(*h, true, deck, &mut out),
            Input::AddAttributed(item) => self.queue.add_attributed(item),
            Input::Coming(rows) => self.queue.set_coming(rows, ROWS),
            Input::Renew { context, songs } => self.renew(context, songs, deck, &mut out),
            Input::Jump { uid, uri } => {
                let known = self.queue.jump(&uid).is_some();
                let same = || self.queue.find(uri.as_ref()?);
                if known || same().is_some_and(|uid| self.queue.jump(&uid).is_some()) {
                    self.reason_end = "endplay";
                    self.reason_start = "clickrow";
                    self.load(0, true, deck);
                } else {
                    out.push(Output::Failed);
                }
            }
            Input::Watch(uris) => self.watched = uris,
            Input::Options(options) => {
                deck.apply(&self.sound(&options.playback));
                let queue = |o: &Options| (o.autoplay, o.fewer_repeats);
                if self.options.playback != options.playback && queue(&self.options) == queue(&options) {
                    let automix_changed = self.options.playback.automix != options.playback.automix;
                    self.options = options;
                    if automix_changed {
                        let coming = self.following.clone();
                        self.sync_transition(coming.as_ref(), deck);
                    }
                    return out;
                }
                self.queue.set_fewer_repeats(options.fewer_repeats);
                if !options.autoplay {
                    self.queue.clear_similar();
                    self.similar_ticket = None;
                    self.waits_for_similar = false;
                }
                self.similar_after = None;
                self.options = options;
            }
            Input::Explicit(allowed) => self.allow_explicit = allowed,
            Input::Hidden(hidden) => self.hidden = *hidden,
            Input::KeyTempo { enabled, store } => {
                self.tunes = (enabled, *store);
                self.tune(deck);
            }
            Input::Foreign(foreign) => {
                let before = self.sound(&self.options.playback);
                self.foreign = foreign.map(|f| *f);
                let sound = self.sound(&self.options.playback);
                if sound != before {
                    deck.apply(&sound);
                }
                self.tune(deck);
            }
            Input::Nudge(by) => {
                self.nudge = by;
                self.tune(deck);
            }
            Input::StandIn { song, at_ms, then } => {
                // What played is heard after it, when that is what comes next in the Jam.
                let again = self.queue.current().filter(|_| then).map(|i| i.uri.clone());
                if let Some(again) = again {
                    let queued: Vec<Uri> = self.queue.queued().map(|i| i.uri.clone()).collect();
                    self.queue.set_queued(&[vec![again], queued].concat());
                }
                self.queue.interject(song, true);
                (self.reason_end, self.reason_start) = ("remote", "remote");
                self.load(at_ms, true, deck);
            }
            Input::GoOn(at_ms) => {
                if self.queue.advance().is_some() {
                    // It was not at its end here.
                    (self.reason_end, self.reason_start) = ("remote", "remote");
                    self.load(at_ms, true, deck);
                }
            }
            Input::UpdateMix { playlist, mixed, transitions } => {
                if self.queue.context() == Some(&playlist) {
                    self.context_mixed = mixed;
                    self.transitions = transitions;
                }
            }
            Input::NextTransition { playlist, pair, recipe } => {
                if self.queue.context() == Some(&playlist) {
                    match recipe {
                        Some(recipe) => self.transitions.insert(pair, *recipe),
                        None => self.transitions.remove(&pair),
                    };
                }
            }
            Input::Sleep(timer) => {
                self.sleep = match timer {
                    SleepTimer::Off => None,
                    SleepTimer::EndOfItem => Some(Sleep::AtEnd),
                    SleepTimer::Minutes(n) => Some(Sleep::At(self.now + f64::from(n) * 60.0)),
                };
            }
            Input::Deck(state) => self.deck_moved(state, deck, &mut out),
            Input::Context { ticket, answer } => {
                let Some(wish) = self.wanted.take_if(|w| w.ticket == ticket) else {
                    return out;
                };
                match answer {
                    Some(songs) => {
                        self.answered();
                        self.play(wish, songs, deck, &mut out);
                    }
                    None => self.play_rest(wish, deck, &mut out),
                }
            }
            Input::Page { ticket, answer } => {
                if let Some(mut wish) = self.wanted.take_if(|w| w.ticket == ticket && w.found.is_some()) {
                    let (mut found, url) = wish.found.take().unwrap_or_default();
                    if let Some(page) = answer {
                        self.answered();
                        found.add(page);
                    } else {
                        found.more.insert(0, url);
                        wish.pages_left = 0;
                    }
                    self.play(wish, found, deck, &mut out);
                } else if let Some((_, url)) = self.page_ticket.take_if(|(t, _)| *t == ticket) {
                    if let Some(page) = answer {
                        self.answered();
                        self.page_failures = 0;
                        put_first(page.more, &mut self.pages);
                        self.queue.append(page.songs);
                    } else {
                        self.page_failures += 1;
                        if self.page_failures < PAGE_TRIES {
                            self.pages.insert(0, url);
                            self.failed();
                        } else {
                            self.page_failures = 0;
                        }
                    }
                }
            }
            Input::Eligibility { ticket, enabled } => {
                if self.smart.checking.take_if(|t| *t == ticket).is_some() {
                    self.smart.enabled = enabled;
                    if enabled && self.smart.requested {
                        self.queue.set_shuffle(Shuffle::Smart);
                    }
                }
            }
            Input::Suggestions { ticket, answer } => {
                if self.smart.pending.take_if(|t| *t == ticket).is_some() {
                    let tracks = answer.unwrap_or_default();
                    let added = self.queue.suggest(tracks.iter().map(|t| t.uri.clone()).collect());
                    self.smart.exhausted = added == 0;
                    if added == 0 && self.queue.suggestions().next().is_none() {
                        self.queue.set_shuffle(Shuffle::On);
                        self.smart.enabled = false;
                    }
                    for track in tracks {
                        self.names
                            .entry(track.uri.clone())
                            .or_insert_with(|| PlaylistItemContent::Track(Box::new(track)));
                    }
                }
            }
            Input::Similar { ticket, answer } => {
                if self.similar_ticket.take_if(|t| *t == ticket).is_some() {
                    self.queue.set_similar(answer.unwrap_or_default());
                    if std::mem::take(&mut self.waits_for_similar) {
                        self.go_on(deck, &mut out);
                    }
                }
            }
            Input::LocalFiles => {
                self.names.retain(|uri, _| uri.kind() != UriKind::Local);
                self.gone.retain(|uri| uri.kind() != UriKind::Local);
            }
            Input::Names { asked, answer } => {
                for uri in &asked {
                    self.asked.remove(uri);
                }
                self.names_revision += 1;
                if let Some(names) = answer {
                    self.answered();
                    let lost = |item: &PlaylistItemContent| item.as_track().is_some_and(|track| track.incomplete);
                    let (lost, names): (Vec<_>, Vec<_>) = names.into_iter().partition(lost);
                    for item in self.queue.current().into_iter().chain(&self.following) {
                        names.iter().filter(|name| *name.uri() == item.uri).for_each(|name| deck.named(item, name));
                    }
                    self.names.extend(names.into_iter().map(|item| (item.uri().clone(), item)));
                    self.unclear.retain(|uri, _| !self.names.contains_key(uri));
                    let asked = self.set_aside(asked, lost);
                    self.gone.extend(asked.into_iter().filter(|uri| !self.names.contains_key(uri)));
                } else {
                    self.failed();
                }
            }
        }
        self.settle(deck, &mut out);
        out
    }

    /// Tells the time in seconds and stops the music when the sleep timer has run out.
    pub fn tick(&mut self, now: f64, deck: &mut dyn Deck) {
        self.now = now;
        if matches!(self.sleep, Some(Sleep::At(at)) if at <= now) {
            self.sleep = None;
            gravify_log::note!("queue", "the sleep timer stops the music");
            self.command(Command::Pause, deck, &mut Vec::new());
        }
        if self.rests_until.is_some_and(|at| at <= now) {
            self.load(self.load_at, true, deck);
            self.rested = true;
        }
        if self.load_due.is_some_and(|at| at <= now) {
            self.load(self.load_at, self.load_plays, deck);
        }
    }

    /// The settings of the sound, with what the host of the Jam has to say about them.
    fn sound(&self, ours: &Playback) -> Playback {
        let crossfade_ms = self.foreign.as_ref().map_or(ours.crossfade_ms, |f| f.crossfade_ms);
        Playback { crossfade_ms, ..ours.clone() }
    }

    fn tune(&self, deck: &mut dyn Deck) {
        let (on, store) = self.tunes_now();
        let song = self.queue.current().filter(|i| self.nudge != 1.0 && KeyTempoStore::applies_to(&i.uri));
        let Some(song) = song else { return deck.set_key_tempo(on, store) };
        let mut store = if on { store.clone() } else { KeyTempoStore::default() };
        store.set_song(song.uri.as_str(), crate::together::nudged(store.of(song.uri.as_str()), self.nudge));
        deck.set_key_tempo(true, &store);
    }

    fn tunes_now(&self) -> (bool, &KeyTempoStore) {
        let theirs = self.foreign.as_ref().and_then(|f| f.tunes.as_deref());
        theirs.map_or((self.tunes.0, &self.tunes.1), |store| (true, store))
    }

    /// The key and tempo that count for a song, without the nudge.
    pub fn tune_of(&self, song: &Uri) -> KeyTempoSetting {
        let (on, store) = self.tunes_now();
        if on {
            store.effective(song)
        } else {
            KeyTempoSetting::NEUTRAL
        }
    }

    /// Our own, whatever the host of a Jam says.
    pub fn own_tunes(&self) -> (bool, &KeyTempoStore) {
        (self.tunes.0, &self.tunes.1)
    }

    pub fn crossfade_ms(&self) -> u32 {
        self.options.playback.crossfade_ms
    }

    pub fn foreign(&self) -> Option<&Foreign> {
        self.foreign.as_ref()
    }

    pub fn nudge(&self) -> f32 {
        self.nudge
    }

    /// The clock of the deck as it is now. A report that follows a command would tell an old position otherwise.
    /// Everything else in `state` waits for [`Input::Deck`].
    pub fn clock(&mut self, state: &DeckState) {
        if !self.loading && (state.starts, &state.uri) == (self.deck.starts, &self.deck.uri) {
            self.deck.position_ms = state.position_ms;
        }
    }

    /// When [`Self::tick`] has something to do.
    pub fn sleeps_at(&self) -> Option<f64> {
        let sleep = match self.sleep {
            Some(Sleep::At(at)) => Some(at),
            _ => None,
        };
        sleep.into_iter().chain(self.rests_until).chain(self.load_due).min_by(f64::total_cmp)
    }

    /// When [`Self::tick`] or a request that failed has to be looked after.
    pub fn wakes_at(&self) -> Option<f64> {
        self.sleeps_at().into_iter().chain(self.retry_at).chain(self.unclear_until).min_by(f64::total_cmp)
    }

    /// Remembers which songs are asked for again after a while. The others come back, also those that were tried enough.
    fn set_aside(&mut self, asked: Vec<Uri>, lost: Vec<PlaylistItemContent>) -> Vec<Uri> {
        let lost: HashSet<&Uri> = lost.iter().map(|item| item.uri()).collect();
        let (lost, mut rest): (Vec<_>, Vec<_>) =
            asked.into_iter().partition(|uri| lost.contains(uri) && !self.names.contains_key(uri));
        for uri in lost {
            let tries = self.unclear.get(&uri).copied().unwrap_or_default();
            if tries >= UNCLEAR_TRIES {
                self.unclear.remove(&uri);
                rest.push(uri);
                continue;
            }
            let at = self.now + (WAIT * f64::from(1u32 << tries)).min(LONGEST_WAIT);
            self.unclear_until = Some(self.unclear_until.map_or(at, |until| until.max(at)));
            self.unclear.insert(uri, tries + 1);
        }
        rest
    }

    /// The connection is back. What had no name may have one now.
    pub fn asks_again(&mut self) {
        self.gone.retain(|uri| uri.kind() == UriKind::Local);
        self.unclear.clear();
        self.unclear_until = None;
    }

    fn answered(&mut self) {
        self.retry_at = None;
        self.wait = WAIT;
    }

    fn failed(&mut self) {
        // Several requests that fail together count once.
        if self.retry_at.is_none() {
            self.retry_at = Some(self.now + self.wait);
            self.wait = (self.wait * 2.0).min(LONGEST_WAIT);
        }
    }

    pub fn timer(&self) -> Option<TimerOptions> {
        let on = self.queue.current().is_some();
        on.then_some(TimerOptions { duration: true, end: true, clear: true, active: self.sleep.is_some() })
    }

    fn command(&mut self, command: Command, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        // A place in the song that was just asked for, and not in the one that still plays.
        if let (Some(wish), Command::SeekTo(ms)) = (self.wanted.as_mut().filter(|w| !w.stays), &command) {
            wish.at_ms = *ms;
            return;
        }
        if let Some(wish) = self.wanted.as_mut().filter(|w| w.rest.is_some()) {
            // The song of our own queue is not the one that is shown.
            match command {
                Command::Resume => return wish.play = true,
                Command::Next | Command::Previous => return,
                _ => {}
            }
        }
        match command {
            Command::PlayContext { uri, start, shuffle } => {
                let item = match &start {
                    Some(StartAt::Item(uri)) => Some(uri.clone()),
                    _ => None,
                };
                let mut wish = Wanted::new(uri, start, item, true);
                wish.shuffle = shuffle;
                self.want(wish, deck, out);
            }
            Command::PlayItems { context, items, start, shuffle } => {
                self.wanted = None;
                let songs = items.iter().map(|uri| (uri.clone(), None)).collect();
                self.leave_context();
                self.unplayed = None;
                self.shuffle_next(shuffle);
                self.queue.set_context(context, songs, Some(start));
                self.check_smart(shuffle == Some(Shuffle::Smart), out);
                self.reason_end = "endplay";
                self.reason_start = "clickrow";
                self.load(0, true, deck);
            }
            Command::Resume => {
                self.did = Some("plays on");
                if let Some(wish) = &mut self.wanted {
                    wish.play = true;
                }
                if self.hushed {
                    // The one that is shown is on its way.
                } else if self.queue.current().is_some() {
                    if self.loaded_nothing {
                        self.load(self.load_at, true, deck);
                    } else {
                        self.load_plays = true;
                        deck.play();
                    }
                } else if self.wanted.is_none() && self.queue.advance().is_some() {
                    self.load(0, true, deck);
                }
            }
            Command::Pause => {
                self.did = Some("pauses");
                self.waits_for_similar = false;
                self.load_plays = false;
                (self.rests_until, self.load_due) = (None, None);
                if let Some(wish) = &mut self.wanted {
                    wish.play = false;
                }
                deck.pause();
            }
            Command::Next => {
                if self.queue.skip().is_some() {
                    self.reason_end = "fwdbtn";
                    self.reason_start = "fwdbtn";
                    self.load_soon(deck);
                }
            }
            Command::Previous => {
                let position_ms = if self.loaded_nothing { self.load_at } else { self.deck.position_ms };
                if position_ms > RESTART_AFTER_MS || self.queue.back().is_none() {
                    self.seek(0, deck);
                } else {
                    while self.queue.current().is_some_and(|i| self.is_filtered(i)) && self.queue.back().is_some() {}
                    self.reason_end = "backbtn";
                    self.reason_start = "backbtn";
                    self.load_soon(deck);
                }
            }
            Command::SeekTo(ms) => self.seek(ms, deck),
            Command::SetVolume(v) => deck.set_volume(v.clamp(0.0, 1.0)),
            Command::SetSpeed(s) => deck.set_speed(s),
            Command::SetShuffle(s) => self.shuffle(s),
            Command::SetRepeat(r) => self.queue.set_repeat(r),
            Command::AddToQueue(uris) => self.queue.add(&uris),
            Command::InsertIntoQueue { items, before } => self.queue.insert(&items, before.as_deref()),
            Command::RemoveFromQueue(uids) => self.queue.remove(&uids),
            Command::MoveInQueue { uid, before } => self.queue.shift(&uid, before.as_deref()),
            Command::ClearQueue => self.queue.clear_queued(),
            Command::PlayQueued(uid) => {
                if self.queue.jump(&uid).is_some() {
                    // A context on its way would play over it.
                    self.wanted.take_if(|w| !w.stays);
                    self.reason_end = "endplay";
                    self.reason_start = "clickrow";
                    self.load(0, true, deck);
                } else {
                    out.push(Output::Failed);
                }
            }
            Command::StartJam | Command::TransferTo { .. } => out.push(Output::Failed),
        }
    }

    fn seek(&mut self, ms: u64, deck: &mut dyn Deck) {
        self.did = Some("jumps");
        if self.loaded_nothing {
            // The deck has no song to move in. It begins there when it gets one.
            self.load_at = ms;
        } else {
            deck.seek(ms);
        }
    }

    fn restore(&mut self, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        let Some((saved, tries)) = &mut self.unplayed else { return };
        *tries += 1;
        let start = Some(StartAt::Uid(saved.uid.clone()));
        let mut wish = Wanted::new(saved.context.clone(), start, Some(saved.item.clone()), false);
        wish.at_ms = saved.position_ms;
        wish.shuffle = Some(saved.shuffle);
        wish.start_reason = "appload";
        self.want(wish, deck, out);
    }

    /// Nobody asked for the last session, so nobody is told when it does not come.
    fn not_loaded(&mut self, wish: &Wanted, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        if std::mem::take(&mut self.hushed) && wish.play {
            if self.loaded_nothing {
                self.load(self.load_at, true, deck);
            } else {
                deck.play();
            }
        }
        if wish.play {
            out.push(Output::Failed);
        } else {
            self.failed();
        }
    }

    /// The song that another device wants, if it is clear before its list is there.
    pub fn aim<'a>(&'a self, h: &'a Handover) -> Option<&'a Uri> {
        let row = |at: &StartAt| h.songs.get(place_of(at, &h.songs)?).map(|(uri, _)| uri);
        let here = || {
            let now = self.queue.current().filter(|_| h.context.as_ref() == self.queue.context())?;
            (h.start == Some(StartAt::Uid(now.uid.clone()))).then_some(&now.uri)
        };
        h.item.as_ref().or_else(|| row(h.start.as_ref().unwrap_or(&StartAt::Index(0)))).or_else(here)
    }

    /// The deck has the song that another device wants, so nothing has to be loaded.
    fn has(&self, h: &Handover, deck: &DeckState) -> bool {
        let Some(now) = self.queue.current() else { return false };
        let free = !self.hushed && !self.loaded_nothing && self.load_due.is_none();
        // At the end of a song the deck is a moment ahead of the queue.
        let there = self.loading || deck.uri.as_ref() == Some(&now.uri) && deck.starts == self.deck.starts;
        let unasked = self.wanted.as_ref().is_none_or(|w| w.stays);
        free && there && unasked && !h.anew && self.aim(h) == Some(&now.uri)
    }

    /// The list and the place in it are the same too, so nothing has to be looked up. Our own order of it stays.
    fn is_at(&self, h: &Handover) -> bool {
        let Some(now) = self.queue.current() else { return false };
        let place = if h.from_queue { self.queue.place() } else { Some(now) };
        let same_row = match (&h.start, place) {
            (Some(StartAt::Item(uri)), Some(row)) => row.uri == *uri,
            // The ids of some lists are made up by each player.
            (Some(StartAt::Uid(uid)), Some(row)) => row.uid == *uid || !self.queue.lists(uid),
            (Some(_), _) => false,
            (None, _) => true,
        };
        let same_list = h.context.is_some() && h.context.as_ref() == self.queue.context() && h.songs.is_empty();
        same_list && same_row && (now.from == From::Queue) == h.from_queue
    }

    /// Does to the song that plays what another device wants of it, and nothing if it is near enough.
    fn keep(&mut self, h: &Handover, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        let state = deck.state();
        let (plays, at) =
            if self.loading { (self.load_plays, self.load_at) } else { (state.playing, state.position_ms) };
        let near = if plays && h.play { NEAR_MS } else { DRIFT_MS as u64 };
        // While it loads the deck may still tell about the song before.
        let length = if self.loading { 0 } else { state.duration_ms };
        // A place behind the end is that of a player that was gone long before.
        let over = length > 0 && h.position_ms >= length;
        let off = h.position_ms as i64 - at as i64;
        // The end of a song that repeats is right before its beginning.
        let repeats = h.repeat.unwrap_or(self.queue.repeat()) == Repeat::Track && length > 0 && !over;
        let far = off.unsigned_abs();
        let far = if repeats { far.min(length.abs_diff(far)) } else { far };
        gravify_log::note!("queue", "that song plays here already, {off} ms away from the place");
        if plays && !h.play {
            self.command(Command::Pause, deck, out);
        }
        if far > near && !over {
            self.seek(h.position_ms, deck);
            self.load_at = h.position_ms;
        }
        if h.play && !plays {
            self.command(Command::Resume, deck, out);
        }
    }

    fn renew(&mut self, context: Uri, songs: Vec<Song>, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        // Suggestions between the songs belong to the list as it was.
        let ours = self.queue.context() == Some(&context) && self.queue.shuffle() != Shuffle::Smart;
        let now = self.queue.current().filter(|_| ours);
        let Some(now) = now.cloned().filter(|_| self.wanted.as_ref().is_none_or(|w| w.stays)) else {
            return out.push(Output::Failed);
        };
        let row = |i: &Item| if made_up(&i.uid) { StartAt::Item(i.uri.clone()) } else { StartAt::Uid(i.uid.clone()) };
        let between = matches!(now.from, From::Queue | From::Autoplay);
        let start = self.queue.place().map(row);
        let wish = Wanted { handover: Some(between), stays: true, ..Wanted::new(context, start, Some(now.uri), true) };
        if songs.is_empty() {
            self.want(wish, deck, out);
        } else {
            self.wanted = None;
            self.play(wish, Songs { songs, ..Songs::default() }, deck, out);
        }
    }

    fn take_over(&mut self, mut h: Handover, rests: bool, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        let stays = !rests && self.has(&h, &deck.state());
        let done = stays && self.is_at(&h);
        if stays {
            self.keep(&h, deck, out);
            h.item = self.queue.current().map(|i| i.uri.clone());
            self.reason_start = "remote";
            // Others call a smart shuffle a shuffle.
            h.shuffle.take_if(|s| *s == Shuffle::On && self.queue.shuffle() == Shuffle::Smart);
            out.push(Output::Taken);
        }
        if let Some(shuffle) = h.shuffle {
            self.queue.set_shuffle(shuffle);
        }
        if let Some(repeat) = h.repeat {
            self.queue.set_repeat(repeat);
        }
        if let Some(queued) = h.queued {
            self.queue.set_queued(&queued);
        }
        if done {
            self.wanted = None;
            return;
        }
        let rest = rests.then(|| if h.context.is_some() { std::mem::take(&mut h.songs) } else { Vec::new() });
        let alone = || h.item.iter().map(|uri| (uri.clone(), None)).collect();
        let songs: Vec<Song> = if h.context.is_none() && h.songs.is_empty() { alone() } else { h.songs };
        let wish = Wanted {
            ticket: 0,
            uri: h.context.clone().unwrap_or_default(),
            start: h.start,
            item: h.item,
            shown: None,
            at_ms: h.position_ms,
            play: h.play,
            handover: Some(h.from_queue),
            rest,
            stays,
            found: None,
            pages_left: SEARCHED_PAGES,
            shuffle: None,
            coming: Vec::new(),
            start_reason: if rests { "appload" } else { "remote" },
        };
        if songs.is_empty() {
            self.want(wish, deck, out);
        } else {
            self.wanted = None;
            self.play(wish, Songs { songs, ..Songs::default() }, deck, out);
        }
    }

    fn want(&mut self, mut wish: Wanted, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        self.ticket += 1;
        wish.ticket = self.ticket;
        // A row that has lost its id is still the same song.
        if let (Some(StartAt::Uid(uid)), Some(item)) = (&wish.start, &wish.item) {
            if uid.is_empty() {
                wish.start = Some(StartAt::Item(item.clone()));
            }
        }
        wish.shown = wish.item.clone();
        if let (Some(StartAt::Uid(uid)), None, Some(_)) =
            (&wish.start, &wish.item, self.queue.context().filter(|now| **now == wish.uri))
        {
            let row = self.queue.later().chain(self.queue.history()).find(|item| item.uid == *uid);
            wish.shown = row.map(|item| item.uri.clone());
        }
        out.push(Output::Resolve { ticket: wish.ticket, uri: wish.uri.clone() });
        if wish.play && !wish.stays {
            // Nobody wants to hear the old song until the new one is found.
            if self.is_playing() || self.loading && self.load_plays {
                self.hushed = true;
                self.did = Some("falls silent until the list is there");
                deck.pause();
            }
            // The song that rests or waits is not what is wanted any more.
            (self.rests_until, self.load_due) = (None, None);
        }
        self.wanted = Some(wish);
    }

    fn leave_context(&mut self) {
        self.smart = SmartShuffle::default();
        self.pages.clear();
        self.page_ticket = None;
        self.page_failures = 0;
        self.similar_ticket = None;
        self.similar_after = None;
        self.waits_for_similar = false;
        self.context_name = "".into();
        self.context_mixed = false;
        self.transitions.clear();
    }

    fn play(&mut self, mut wish: Wanted, mut found: Songs, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        if let Some(now) = self.queue.current().filter(|now| wish.stays && wish.item.as_ref() != Some(&now.uri)) {
            // The song has ended while its list was looked up. A queued one leaves the place in the list as it was.
            wish.item = Some(now.uri.clone());
            wish.handover = Some(now.from == From::Queue);
            if now.from != From::Queue {
                wish.start = wish.item.clone().map(StartAt::Item);
            }
        }
        let mut start = wish.start.as_ref().and_then(|at| place_of(at, &found.songs));
        // A song that is known by itself can start before its page is found.
        let searched = start.is_none() && matches!(wish.start, Some(StartAt::Uid(_) | StartAt::Index(_)));
        if (searched || found.songs.is_empty()) && wish.pages_left > 0 && !found.more.is_empty() {
            let url = found.more.remove(0);
            wish.pages_left -= 1;
            self.ticket += 1;
            wish.ticket = self.ticket;
            out.push(Output::Page { ticket: self.ticket, url: url.clone() });
            wish.found = Some((found, url));
            self.wanted = Some(wish);
            return;
        }
        let between = wish.item.as_ref().filter(|_| wish.handover == Some(true));
        if let (_, Some(uri), None, None) = (&wish.start, &wish.item, between, start) {
            // A row that has lost its id is still the same song.
            start = found.songs.iter().position(|(u, _)| u == uri);
            if start.is_none() {
                // On a later page, or gone from the list by now. It plays first either way, or keeps its place.
                let same_list = wish.stays && self.queue.context() == Some(&wish.uri);
                let now = self.queue.current().filter(|now| same_list && now.uri == *uri);
                let at = now.map_or(0, |_| self.queue.place_in(&found.songs));
                found.songs.insert(at, (uri.clone(), now.map(|now| now.uid.clone())));
                start = Some(at);
            }
        }
        if found.songs.is_empty() || (start.is_none() && matches!(wish.start, Some(StartAt::Uid(_)))) {
            // Another song than the chosen one would be a surprise.
            return self.play_rest(wish, deck, out);
        }
        if wish.stays {
            let listed = self.queue.is_listed(&found.songs, start, found.more.is_empty());
            let here = self.queue.context() == Some(&wish.uri) && listed;
            if here && between.is_some() == !self.queue.on_context() {
                return;
            }
        }
        self.leave_context();
        self.unplayed = None;
        self.context_name = found.name;
        self.context_mixed = found.mixed;
        self.transitions = found.transitions;
        self.pages = found.more;
        let context = Some(wish.uri).filter(|u| *u != Uri::default());
        if wish.stays {
            // Where the song has another id in the new list, Spotify hears of a second play.
            self.reason_end = "remote";
            self.queue.change_context(context, found.songs, start, between.is_some());
            self.watch_name();
            return self.check_smart(false, out);
        }
        self.shuffle_next(wish.shuffle);
        self.queue.set_context(context, found.songs, start);
        if let Some(uri) = between {
            self.queue.interject(uri.clone(), start.is_some());
        }
        self.queue.arrange(&wish.coming);
        self.check_smart(wish.shuffle == Some(Shuffle::Smart), out);
        self.reason_end = if wish.handover.is_some() && wish.rest.is_none() { "remote" } else { "endplay" };
        self.reason_start = wish.start_reason;
        self.load(wish.at_ms, wish.play, deck);
        out.extend(wish.handover.filter(|_| wish.rest.is_none()).map(|_| Output::Taken));
    }

    /// The context did not come. What a device left behind is still known by its songs.
    fn play_rest(&mut self, mut wish: Wanted, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        if wish.stays {
            gravify_log::note!("queue", "the song goes on with the list it had");
            return;
        }
        let songs = wish.rest.as_mut().map(std::mem::take).unwrap_or_default();
        if songs.is_empty() {
            return self.not_loaded(&wish, deck, out);
        }
        (wish.found, wish.pages_left) = (None, 0);
        self.play(wish, Songs { songs, ..Songs::default() }, deck, out);
    }

    /// What another device left behind is on its way.
    pub fn rests(&self) -> bool {
        self.wanted.as_ref().is_some_and(|w| w.rest.is_some())
    }

    pub fn wants(&self) -> bool {
        self.wanted.is_some()
    }

    fn watch_name(&mut self) {
        self.unnamed = self.queue.current().filter(|i| !self.names.contains_key(&i.uri)).map(|i| i.uid.clone());
    }

    /// Only what is known: a name that is still on the way is looked at when it arrives.
    fn is_filtered(&self, item: &Item) -> bool {
        self.is_hidden(item) || self.is_refused(item) || self.is_missing(item)
    }

    /// Its file is not on this PC.
    fn is_missing(&self, item: &Item) -> bool {
        item.uri.kind() == UriKind::Local && self.gone.contains(&item.uri)
    }

    fn is_refused(&self, item: &Item) -> bool {
        !self.allow_explicit
            && match self.names.get(&item.uri) {
                Some(PlaylistItemContent::Track(t)) => t.explicit,
                Some(PlaylistItemContent::Episode(e)) => e.explicit,
                None => false,
            }
    }

    /// A song is hidden in one playlist only: from the queue it still plays.
    fn is_hidden(&self, item: &Item) -> bool {
        let here =
            || self.queue.context().is_some_and(|c| self.hidden.in_context.contains(&(c.clone(), item.uri.clone())));
        let artist = || match self.names.get(&item.uri) {
            Some(PlaylistItemContent::Track(t)) => t.artists.iter().any(|a| self.hidden.artists.contains(&a.uri)),
            _ => false,
        };
        !self.hidden.in_context.is_empty() && item.from == From::Context && here()
            || !self.hidden.artists.is_empty() && artist()
    }

    /// After a skip. The first one is loaded at once.
    fn load_soon(&mut self, deck: &mut dyn Deck) {
        let quick = self.now - self.skipped_at < QUICK_SKIP;
        self.skipped_at = self.now;
        if !quick {
            return self.load(0, true, deck);
        }
        self.waits_for_similar = false;
        (self.rests_until, self.rested) = (None, false);
        (self.load_at, self.load_plays, self.loaded_nothing) = (0, true, true);
        self.load_due = Some(self.now + SKIPS_SETTLE);
        self.did = Some("loads a song soon");
        self.loading = true;
        self.watch_name();
        deck.pause();
    }

    fn load(&mut self, mut at_ms: u64, play: bool, deck: &mut dyn Deck) {
        self.waits_for_similar = false;
        self.hushed = false;
        self.loaded_nothing = false;
        (self.rests_until, self.rested, self.load_due) = (None, false, None);
        // A context that starts over may hold nothing else.
        let mut tries = self.queue.left() + self.queue.queued().len() + self.queue.similar_left() + PASSED_AT_MOST;
        let mut explicit = false;
        let mut passed = 0;
        while let Some(item) = self.queue.current().filter(|item| self.is_filtered(item)) {
            explicit |= self.is_refused(item) && !self.is_hidden(item);
            at_ms = 0;
            tries -= 1;
            passed += 1;
            if tries == 0 || self.queue.skip().is_none() {
                gravify_log::note!(
                    "queue",
                    "nothing is left to play after {passed} that are hidden, explicit or not here"
                );
                (self.loaded_nothing, self.load_at) = (true, 0);
                // The message is about explicit content only.
                self.refused |= play && explicit;
                deck.pause();
                return;
            }
        }
        if passed > 0 {
            gravify_log::note!("queue", "goes past {passed} that are hidden, explicit or not here");
        }
        self.load_plays = play;
        self.load_at = at_ms;
        self.watch_name();
        if let Some(item) = self.queue.current() {
            // What ended or failed since the last look is not this song.
            let before = deck.state();
            (self.deck.ends, self.deck.failures, self.deck.mutes) = (before.ends, before.failures, before.mutes);
            deck.set_context(self.queue.context());
            deck.load(item, self.names.get(&item.uri), at_ms, play);
            self.did = Some("loads a song");
            self.loading = true;
            self.following = None;
        }
    }

    fn deck_moved(&mut self, state: DeckState, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        let before = std::mem::replace(&mut self.deck, state);
        if self.nudge != 1.0 {
            self.deck.speed = (self.deck.speed / self.nudge * 1000.0).round() / 1000.0;
        }
        let rests = self.deck.failures != before.failures && self.deck.rest_ms > 0;
        if rests {
            // No other song would come either.
        } else if self.deck.failures != before.failures {
            self.failures += (self.deck.failures.wrapping_sub(before.failures)) as u32;
        } else if self.deck.playing && self.deck.position_ms > 2000 {
            self.failures = 0;
            self.rested = false;
        }
        if self.failures >= FAILURES {
            gravify_log::note!("queue", "{} songs in a row did not play, so it stops", self.failures);
            self.failures = 0;
            self.loading = false;
            deck.pause();
            out.push(Output::Failed);
            return;
        }
        // While a skip waits, the deck only tells about a song that was left already.
        if self.deck.starts != before.starts && self.load_due.is_none() {
            let now = self.deck.uri.as_ref();
            let current = self.queue.current().map(|i| &i.uri);
            let next = self.following.as_ref().map(|i| &i.uri);
            if self.loading && now == current {
                self.loading = false;
            } else if now == next && now.is_some() {
                // The deck went on by itself.
                self.loading = false;
                self.queue.advance();
                self.following = None;
                self.load_at = 0;
                self.reason_end = "trackdone";
                self.reason_start = "trackdone";
                self.watch_name();
            } else if !self.loading && now.is_some() && current.is_some() && now != current {
                // The queue changed at the very moment the deck went on, to a song that was next until then.
                self.reason_end = "trackdone";
                self.go_on(deck, out);
                return;
            }
        }
        if self.deck.mutes != before.mutes {
            // Any other song would be as quiet as this one.
            gravify_log::note!("queue", "the output does not open, so it waits");
            (self.failures, self.loading, self.load_plays) = (0, false, false);
            out.push(Output::Mute);
            return;
        }
        if rests {
            let again = self.load_plays && !self.rested && self.deck.rest_ms <= LONGEST_REST;
            // A little later than told, so that the clocks need not agree.
            self.rests_until = again.then_some(self.now + self.deck.rest_ms as f64 / 1000.0 + 1.0);
            (self.loading, self.loaded_nothing, self.load_due) = (false, true, None);
            if self.load_plays {
                out.push(Output::Rests { seconds: self.deck.rest_ms.div_ceil(1000) as u32, again });
            }
            return;
        }
        if self.deck.ends != before.ends && !self.loading {
            self.reason_end = if self.deck.failures != before.failures { "trackerror" } else { "trackdone" };
            if self.deck.failures != before.failures && self.failures == 1 {
                out.push(Output::Failed);
            }
            self.go_on(deck, out);
        }
    }

    /// The deck has nothing left to play.
    fn go_on(&mut self, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        let play = self.sleep.take_if(|s| *s == Sleep::AtEnd).is_none();
        if self.queue.advance().is_some() {
            self.reason_start = "trackdone";
            self.load(0, play, deck);
            return;
        }
        self.look_for_similar(out);
        if play && self.similar_ticket.is_some() {
            self.waits_for_similar = true;
        } else if self.queue.rewind().is_some() {
            self.reason_start = "trackdone";
            self.load(0, false, deck);
        }
    }

    fn check_smart(&mut self, requested: bool, out: &mut Vec<Output>) {
        let Some(context) = self.queue.context().filter(|u| u.kind() == UriKind::Playlist) else { return };
        if self.queue.current().is_none() {
            return;
        }
        self.ticket += 1;
        self.smart.checking = Some(self.ticket);
        self.smart.requested = requested;
        out.push(Output::Eligibility { ticket: self.ticket, context: context.clone() });
    }

    fn shuffle(&mut self, mode: Shuffle) {
        if mode == Shuffle::Smart && !self.smart.enabled {
            return;
        }
        self.smart.requested = false;
        if let Some(wish) = &mut self.wanted {
            wish.shuffle = Some(mode);
        }
        if self.queue.shuffle() != mode {
            self.smart.pending = None;
            self.smart.exhausted = false;
            self.queue.set_shuffle(mode);
        }
    }

    /// The list that starts now is shuffled like this. Smart Shuffle begins when the server has allowed it.
    fn shuffle_next(&mut self, mode: Option<Shuffle>) {
        if let Some(mode) = mode {
            self.queue.shuffle_next(if mode == Shuffle::Smart { Shuffle::On } else { mode });
        }
    }

    fn look_for_suggestions(&mut self, out: &mut Vec<Output>) {
        if !self.smart.enabled
            || self.smart.exhausted
            || self.smart.pending.is_some()
            || self.wanted.is_some()
            || !self.queue.needs_suggestions()
        {
            return;
        }
        let Some(context) = self.queue.context() else { return };
        self.ticket += 1;
        self.smart.pending = Some(self.ticket);
        out.push(Output::Suggestions {
            ticket: self.ticket,
            context: context.clone(),
            skip: self.queue.suggestions().cloned().collect(),
        });
    }

    fn look_for_similar(&mut self, out: &mut Vec<Output>) {
        let (Some(context), Some(current)) = (self.queue.context(), self.queue.current()) else {
            return;
        };
        let wanted = self.options.autoplay
            && self.similar_ticket.is_none()
            && self.queue.similar_left() < MORE_SIMILAR_WHEN_LEFT
            && self.queue.repeat() == Repeat::Off
            && self.pages.is_empty()
            && self.page_ticket.is_none()
            && self.queue.left() <= SIMILAR_WHEN_LEFT
            && matches!(current.uri.kind(), UriKind::Track)
            && self.similar_after.as_ref() != Some(&current.uri);
        if !wanted {
            return;
        }
        self.similar_after = Some(current.uri.clone());
        let past = self.queue.history();
        let mut recent: Vec<Uri> = past[past.len().saturating_sub(4)..].iter().map(|i| i.uri.clone()).collect();
        recent.push(current.uri.clone());
        self.ticket += 1;
        self.similar_ticket = Some(self.ticket);
        out.push(Output::Similar { ticket: self.ticket, context: context.clone(), recent });
    }

    /// Everything that follows from the state: what comes next, which pages and names are missing.
    fn settle(&mut self, deck: &mut dyn Deck, out: &mut Vec<Output>) {
        // The name of the song has arrived and says that it must not play.
        if let Some(current) = self.queue.current().filter(|i| self.unnamed.as_ref() == Some(&i.uid)) {
            if self.is_filtered(current) {
                let plays = self.deck.playing || self.rests_until.is_some();
                self.load(0, if self.loading { self.load_plays } else { plays }, deck);
            } else if self.names.contains_key(&current.uri) {
                self.unnamed = None;
            }
        }
        if std::mem::take(&mut self.refused) {
            out.push(Output::Refused);
        }
        let ends_here = self.sleep == Some(Sleep::AtEnd);
        let coming = self.queue.coming().filter(|_| self.queue.current().is_some() && !ends_here);
        // The deck stops in front of it and the queue goes past it.
        let coming = coming.filter(|item| !self.is_filtered(item));
        self.sync_transition(coming.as_ref(), deck);
        // The same song under another id is nothing new to the deck, which has it ready by now.
        if coming.as_ref().map(|i| &i.uri) != self.following.as_ref().map(|i| &i.uri) {
            deck.follow(coming.as_ref().map(|i| (i, self.names.get(&i.uri))));
        }
        self.following = coming;
        self.look_for_suggestions(out);
        self.look_for_similar(out);
        self.unclear_until.take_if(|at| *at <= self.now);
        if self.retry_at.take_if(|at| *at <= self.now).is_none() && self.retry_at.is_some() {
            return;
        }
        if self.queue.left() < PAGE_WHEN_LEFT && self.page_ticket.is_none() && !self.pages.is_empty() {
            self.ticket += 1;
            let url = self.pages.remove(0);
            self.page_ticket = Some((self.ticket, url.clone()));
            out.push(Output::Page { ticket: self.ticket, url });
        }
        let forgotten = self.queue.current().is_none() && self.wanted.is_none();
        if forgotten && self.unplayed.as_ref().is_some_and(|(_, tries)| *tries < RESTORE_TRIES) {
            self.restore(deck, out);
        }
        self.ask_names(out);
    }

    /// Gives the deck the transition between the song that plays and the one that comes next, wherever that comes from,
    /// while a mixed playlist plays and mixing is on. A song that is repeated is not mixed with itself.
    fn sync_transition(&mut self, coming: Option<&Item>, deck: &mut dyn Deck) {
        let mixes = self.context_mixed && self.options.playback.automix && self.queue.repeat() != Repeat::Track;
        let next = self.queue.current().zip(coming).filter(|_| mixes);
        let next = next.and_then(|(a, b)| self.transitions.get(&(a.uri.clone(), b.uri.clone())).cloned());
        if next != self.active_transition {
            deck.set_transition(next.as_ref());
            self.active_transition = next;
        }
    }

    fn ask_names(&mut self, out: &mut Vec<Output>) {
        let near: Vec<&Uri> = self
            .queue
            .current()
            .into_iter()
            .chain(self.queue.queued().take(LOOK_AHEAD))
            .chain(self.queue.later().take(LOOK_AHEAD))
            .chain(self.queue.history().iter().rev().take(LOOK_AHEAD))
            .map(|i| &i.uri)
            .chain(self.wanted.as_ref().and_then(|wish| wish.shown.as_ref()))
            .chain(&self.watched)
            .collect();
        let mut missing: Vec<Uri> = Vec::new();
        for uri in &near {
            let known = self.names.contains_key(*uri) || self.asked.contains(*uri) || missing.contains(uri);
            let waits = self.unclear_until.is_some() && self.unclear.contains_key(*uri);
            if !known && !waits && !self.gone.contains(*uri) {
                missing.push((*uri).clone());
            }
        }
        if self.names.len() > 1000 {
            let near: HashSet<Uri> = near.into_iter().cloned().collect();
            self.names.retain(|uri, _| near.contains(uri));
            self.gone.clear();
            self.unclear.retain(|uri, _| near.contains(uri));
        }
        for part in missing.chunks(LOOK_AHEAD) {
            self.asked.extend(part.iter().cloned());
            out.push(Output::Names(part.to_vec()));
        }
    }

    pub fn saved(&self) -> Option<Saved> {
        let Some(item) = self.queue.current() else {
            // It did not come back this time, for example without a network.
            return self.unplayed.as_ref().map(|(saved, _)| saved.clone());
        };
        Some(Saved {
            context: self.queue.context()?.clone(),
            item: item.uri.clone(),
            uid: item.uid.clone(),
            position_ms: self.deck.position_ms,
            shuffle: self.queue.shuffle(),
        })
    }

    /// Everything that a restart would lose.
    pub fn session(&self) -> Option<Session> {
        let song = self.saved()?;
        let between = self.queue.current().is_some_and(|i| i.from == From::Queue);
        let shuffled = self.queue.shuffle() != Shuffle::Off;
        let coming = self.queue.later().filter(|i| i.from == From::Context && !made_up(&i.uid));
        Some(Session {
            song,
            playing: self.is_playing(),
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
            queued: self.queue.queued().map(|i| i.uri.clone()).collect(),
            came_between: between.then(|| self.queue.place().map(|i| (i.uri.clone(), i.uid.clone()))),
            coming: if shuffled { coming.take(ROWS).map(|i| i.uid.clone()).collect() } else { Vec::new() },
            told: false,
        })
    }

    /// The report for the interface, if it says something new.
    pub fn report(&mut self, now: f64) -> Option<Report> {
        let r = self.build();
        if let Some((last, at)) = &self.reported {
            let speed = if last.is_playing && !last.is_buffering { f64::from(last.speed) } else { 0.0 };
            let expected = last.position_ms as f64 + (now - at) * 1000.0 * speed;
            let same = Report { position_ms: last.position_ms, ..r.clone() };
            if same == *last && (r.position_ms as f64 - expected).abs() < DRIFT_MS {
                return None;
            }
        }
        self.reported = Some((r.clone(), now));
        Some(r)
    }

    fn build(&mut self) -> Report {
        let current = self.queue.current().cloned();
        let waits = match &current {
            None => {
                self.shown = None;
                false
            }
            Some(item)
                if self.shown.as_ref().is_some_and(|p| p.uid == item.uid && p.item.uri() == &item.uri)
                    && !(self.nameless && self.names.contains_key(&item.uri)) =>
            {
                false
            }
            Some(item) => {
                self.nameless = !self.names.contains_key(&item.uri);
                let content = self.names.get(&item.uri).cloned().or_else(|| {
                    let given_up = !self.asked.contains(&item.uri);
                    given_up.then(|| nameless(&item.uri))
                });
                if let Some(content) = content {
                    let kind = match &content {
                        PlaylistItemContent::Episode(e) if e.is_video => PlayingKind::Video,
                        _ => PlayingKind::Audio,
                    };
                    self.shown = Some(Arc::new(Playing { item: content, uid: item.uid.clone(), kind }));
                    false
                } else {
                    true
                }
            }
        };
        let on = current.is_some();
        let speech = current.as_ref().is_some_and(|i| i.uri.kind() == UriKind::Episode);
        let fresh = self.loading || waits;
        let named = self.shown.as_ref().map_or(0, |p| match &p.item {
            PlaylistItemContent::Track(t) => t.duration_ms,
            PlaylistItemContent::Episode(e) => e.duration_ms,
        });
        let from_context = current.as_ref().is_some_and(|i| i.from != From::Autoplay);
        let mut report = Report {
            playing: self.shown.clone(),
            context: self.queue.context().map(|uri| Context { uri: uri.clone(), name: self.context_name.clone() }),
            is_playing: on && self.is_playing(),
            is_buffering: on && (self.deck.loading || self.load_due.is_some() || waits || self.waits_for_similar),
            position_ms: if self.load_due.is_some() {
                self.load_at
            } else if fresh && self.deck.uri != current.as_ref().map(|i| i.uri.clone()) {
                // The deck still tells about the song before.
                if self.loading || self.loaded_nothing {
                    self.load_at
                } else {
                    0
                }
            } else {
                self.deck.position_ms
            },
            duration_ms: if self.deck.duration_ms > 0 && !fresh { self.deck.duration_ms } else { named },
            speed: if self.deck.speed > 0.0 { self.deck.speed } else { 1.0 },
            volume: Some(self.deck.volume),
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
            allowed: Allowed {
                resume: on,
                pause: on,
                previous: on,
                next: self.queue.can_skip(),
                seek: on,
                shuffle: on && from_context,
                smart_shuffle: on && from_context && self.smart.enabled,
                repeat_context: on,
                repeat_track: on,
                speed: speech,
                queue: on,
            },
        };
        if self.hushed {
            report.is_buffering = report.is_playing;
            let coming = self.wanted.as_ref().and_then(|wish| Some((wish, self.names.get(wish.shown.as_ref()?)?)));
            if let Some((wish, item)) = coming {
                let (duration_ms, kind) = match item {
                    PlaylistItemContent::Track(t) => (t.duration_ms, PlayingKind::Audio),
                    PlaylistItemContent::Episode(e) if e.is_video => (e.duration_ms, PlayingKind::Video),
                    PlaylistItemContent::Episode(e) => (e.duration_ms, PlayingKind::Audio),
                };
                report.playing = Some(Arc::new(Playing { item: item.clone(), uid: "".into(), kind }));
                (report.position_ms, report.duration_ms) = (wish.at_ms, duration_ms);
            }
        }
        report
    }

    pub fn is_playing(&self) -> bool {
        self.deck.playing || self.load_due.is_some() || self.hushed && self.wanted.as_ref().is_some_and(|w| w.play)
    }

    /// Changes whenever the rows of the queue may have changed.
    pub fn revision(&self) -> u64 {
        self.queue.revision().wrapping_add(self.names_revision)
    }

    /// The next report is a full one, whatever was said before.
    pub fn forget_report(&mut self) {
        self.reported = None;
    }

    pub fn name(&self, uri: &Uri) -> Option<PlaylistItemContent> {
        self.names.get(uri).cloned()
    }

    /// The name of the current song is on the way.
    pub fn is_unnamed(&self) -> bool {
        self.queue.current().is_some_and(|i| self.is_asked(&i.uri))
    }

    /// Its name is on the way.
    pub fn is_asked(&self, uri: &Uri) -> bool {
        self.asked.contains(uri)
    }

    pub fn name_or_blank(&self, uri: &Uri) -> PlaylistItemContent {
        self.names.get(uri).cloned().unwrap_or_else(|| nameless(uri))
    }
}

/// What is shown for a song whose name cannot be loaded.
fn nameless(uri: &Uri) -> PlaylistItemContent {
    let playable = true;
    if matches!(uri.kind(), UriKind::Episode | UriKind::Chapter) {
        let episode = gravify_model::Episode { uri: uri.clone(), playable, ..Default::default() };
        PlaylistItemContent::Episode(Box::new(episode))
    } else if uri.kind() == UriKind::Local {
        let song = gravify_model::local::described(uri.clone(), "");
        PlaylistItemContent::Track(Box::new(gravify_model::Track { playable, ..song }))
    } else {
        PlaylistItemContent::Track(Box::new(gravify_model::Track { uri: uri.clone(), playable, ..Default::default() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::{ArtistRef, Track};

    /// Plays as the real one does, but only when told to.
    #[derive(Default)]
    struct Fake {
        state: DeckState,
        next: Option<Uri>,
        transition: Option<TransitionRecipe>,
        log: Vec<String>,
        pauses: u32,
        follows: u32,
        settings: Option<Playback>,
        key_tempo: Option<(bool, gravify_model::key_tempo::KeyTempoStore)>,
    }

    impl Deck for Fake {
        fn load(&mut self, item: &Item, _: Option<&PlaylistItemContent>, at_ms: u64, play: bool) {
            self.log.push(format!("load {} {at_ms} {play}", item.uri.id()));
            self.next = None;
            self.state = DeckState {
                starts: self.state.starts + 1,
                uri: Some(item.uri.clone()),
                playing: play,
                position_ms: at_ms,
                duration_ms: 200_000,
                ..self.state.clone()
            };
        }
        fn follow(&mut self, next: Option<(&Item, Option<&PlaylistItemContent>)>) {
            self.next = next.map(|(i, _)| i.uri.clone());
            self.follows += 1;
        }
        fn play(&mut self) {
            self.state.playing = true;
        }
        fn pause(&mut self) {
            self.state.playing = false;
            self.pauses += 1;
        }
        fn seek(&mut self, ms: u64) {
            self.log.push(format!("seek {ms}"));
            self.state.position_ms = ms;
        }
        fn set_volume(&mut self, v: f32) {
            self.state.volume = v;
        }
        fn set_speed(&mut self, s: f32) {
            self.state.speed = s;
        }
        fn apply(&mut self, playback: &Playback) {
            self.settings = Some(playback.clone());
        }
        fn set_transition(&mut self, recipe: Option<&TransitionRecipe>) {
            self.transition = recipe.cloned();
        }
        fn set_key_tempo(&mut self, enabled: bool, store: &gravify_model::key_tempo::KeyTempoStore) {
            self.key_tempo = Some((enabled, store.clone()));
        }
        fn state(&mut self) -> DeckState {
            self.state.clone()
        }
    }

    impl Fake {
        /// The song ends.
        fn end(&mut self) {
            self.state.position_ms = 0;
            if let Some(next) = self.next.take() {
                self.state.starts += 1;
                self.state.uri = Some(next);
            } else {
                self.state.playing = false;
                self.state.ends += 1;
            }
        }
    }

    struct Bench {
        core: Core,
        deck: Fake,
    }

    impl Bench {
        fn new() -> Self {
            Self { core: Core::new(5), deck: Fake::default() }
        }

        /// Handles an input and then what the deck has to say about it.
        fn give(&mut self, input: Input) -> Vec<Output> {
            let mut out = self.core.handle(input, &mut self.deck);
            for _ in 0..3 {
                let state = self.deck.state();
                out.extend(self.core.handle(Input::Deck(state), &mut self.deck));
            }
            out
        }

        /// Somebody who takes his time.
        fn command(&mut self, c: Command) -> Vec<Output> {
            self.core.skipped_at = f64::NEG_INFINITY;
            self.give(Input::Command(c))
        }

        fn end(&mut self) -> Vec<Output> {
            self.deck.end();
            let state = self.deck.state();
            self.give(Input::Deck(state))
        }

        fn now(&self) -> String {
            self.core.queue.current().map_or("-".into(), |i| i.uri.id().into())
        }

        fn play(n: usize, start: Option<StartAt>) -> Self {
            let mut b = Self::new();
            let out = b.command(Command::PlayContext { uri: Uri::playlist("p"), start, shuffle: None });
            let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
            b.give(Input::Context { ticket, answer: Some(songs(0..n)) });
            b
        }
    }

    fn songs(range: std::ops::Range<usize>) -> Songs {
        let songs = range.map(|i| (Uri::track(&format!("s{i}")), Some(format!("u{i}").into()))).collect();
        Songs { name: "List".into(), songs, more: Vec::new(), ..Songs::default() }
    }

    fn named(id: &str) -> PlaylistItemContent {
        PlaylistItemContent::Track(Box::new(Track {
            uri: Uri::track(id),
            name: id.into(),
            duration_ms: 180_000,
            ..Default::default()
        }))
    }

    fn offer(id: &str) -> Track {
        Track { uri: Uri::track(id), name: id.into(), ..Default::default() }
    }

    /// "Play transition" starts a song of a list a few seconds before the transition.
    #[test]
    fn a_seek_behind_a_play_belongs_to_the_song_that_was_asked_for() {
        let mut b = Bench::play(3, None);
        let start = Some(StartAt::Uid("u4".into()));
        let out = b.command(Command::PlayContext { uri: Uri::playlist("mixed"), start, shuffle: None });
        let Output::Resolve { ticket, .. } = out[0] else { panic!() };
        b.deck.log.clear();
        b.command(Command::SeekTo(90_000));
        assert!(b.deck.log.is_empty(), "the song that still plays stays where it is: {:?}", b.deck.log);
        b.give(Input::Context { ticket, answer: Some(songs(0..6)) });
        assert!(b.deck.log.contains(&"load s4 90000 true".to_string()), "{:?}", b.deck.log);
    }

    #[test]
    fn smart_shuffle_context_start_waits_for_permission_and_respects_denial() {
        for enabled in [false, true] {
            let mut b = Bench::new();
            let out = b.command(Command::PlayContext {
                uri: Uri::playlist("p"),
                start: Some(StartAt::Index(0)),
                shuffle: Some(Shuffle::Smart),
            });
            let Output::Resolve { ticket, .. } = out[0] else { panic!() };
            let out = b.give(Input::Context { ticket, answer: Some(songs(0..5)) });
            assert!(!out.iter().any(|o| matches!(o, Output::Suggestions { .. })));
            let checking = b.core.smart.checking.unwrap();
            let out = b.give(Input::Eligibility { ticket: checking, enabled });
            assert_eq!(out.iter().any(|o| matches!(o, Output::Suggestions { .. })), enabled);
            assert_eq!(b.core.queue.shuffle(), if enabled { Shuffle::Smart } else { Shuffle::On });
        }
    }

    #[test]
    fn smart_shuffle_is_gated_and_old_answers_cannot_change_another_context() {
        let mut b = Bench::play(9, None);
        assert!(!b.core.build().allowed.smart_shuffle);
        b.command(Command::SetShuffle(Shuffle::Smart));
        assert_eq!(b.core.queue.shuffle(), Shuffle::Off);
        let ticket = b.core.smart.checking.unwrap();
        b.give(Input::Eligibility { ticket, enabled: true });
        assert!(b.core.build().allowed.smart_shuffle);
        let sent = b.command(Command::SetShuffle(Shuffle::Smart));
        assert!(sent.iter().any(|o| matches!(o,Output::Suggestions{skip,..} if skip.is_empty())));
        let pending = b.core.smart.pending.unwrap();
        b.command(Command::SetShuffle(Shuffle::Off));
        b.give(Input::Suggestions { ticket: pending, answer: Some(vec![offer("old")]) });
        assert!(b.core.queue.suggestions().next().is_none());
        b.command(Command::SetShuffle(Shuffle::Smart));
        let pending = b.core.smart.pending.unwrap();
        b.command(Command::PlayItems {
            context: Some(Uri::album("other")),
            items: [Uri::track("first")].into(),
            start: 0,
            shuffle: None,
        });
        b.give(Input::Eligibility { ticket, enabled: true });
        b.give(Input::Suggestions { ticket: pending, answer: Some(vec![offer("old")]) });
        assert!(!b.core.build().allowed.smart_shuffle);
        assert_eq!(b.core.queue.shuffle(), Shuffle::On);
        assert!(b.core.queue.suggestions().next().is_none());
    }

    #[test]
    fn smart_shuffle_follows_the_deck_and_manual_skips() {
        let mut b = Bench::play(9, None);
        let ticket = b.core.smart.checking.unwrap();
        b.give(Input::Eligibility { ticket, enabled: true });
        b.command(Command::SetShuffle(Shuffle::Smart));
        let ticket = b.core.smart.pending.unwrap();
        let out = b.give(Input::Suggestions { ticket, answer: Some(vec![offer("suggested"), offer("second")]) });
        assert!(!out.iter().any(|o| matches!(o, Output::Suggestions { .. })));
        assert_eq!(b.now(), "s0");
        b.end();
        b.command(Command::Next);
        assert_eq!(b.deck.next, Some(Uri::track("suggested")));
        b.end();
        assert_eq!(b.now(), "suggested");
        assert_eq!(b.core.queue.current().unwrap().from, From::Suggestion);
        b.command(Command::Next);
        assert_ne!(b.now(), "suggested");
    }

    #[test]
    fn smart_shuffle_only_refills_after_the_batch_is_consumed() {
        let mut b = Bench::play(12, None);
        let ticket = b.core.smart.checking.unwrap();
        b.give(Input::Eligibility { ticket, enabled: true });
        b.command(Command::SetShuffle(Shuffle::Smart));
        let ticket = b.core.smart.pending.unwrap();
        b.give(Input::Suggestions { ticket, answer: Some(vec![offer("first")]) });
        b.end();
        b.end();
        assert!(b.core.smart.pending.is_none());
        let out = b.end();
        assert_eq!(b.now(), "first");
        assert!(out.iter().any(|o| matches!(o,Output::Suggestions{skip,..} if skip == &[Uri::track("first")])));
        let ticket = b.core.smart.pending.unwrap();
        b.give(Input::Suggestions { ticket, answer: Some(vec![offer("first"), offer("second")]) });
        assert_eq!(b.core.queue.later().nth(3).unwrap().uri, Uri::track("second"));
    }

    #[test]
    fn smart_shuffle_does_not_retry_a_failed_extender_request() {
        let mut b = Bench::play(9, None);
        let ticket = b.core.smart.checking.unwrap();
        b.give(Input::Eligibility { ticket, enabled: true });
        b.command(Command::SetShuffle(Shuffle::Smart));
        let ticket = b.core.smart.pending.unwrap();
        let out = b.give(Input::Suggestions { ticket, answer: None });
        assert_eq!(b.core.queue.shuffle(), Shuffle::On);
        assert!(!b.core.build().allowed.smart_shuffle);
        assert!(!out.iter().any(|o| matches!(o, Output::Suggestions { .. })));
    }

    #[test]
    fn a_context_is_resolved_and_then_plays_from_the_chosen_row() {
        let b = Bench::play(5, Some(StartAt::Uid("u2".into())));
        assert_eq!(b.now(), "s2");
        assert_eq!(b.deck.log, ["load s2 0 true"]);
        assert_eq!(b.deck.next, Some(Uri::track("s3")), "the deck knows what follows, for a gapless change");
    }

    #[test]
    fn the_deck_going_on_by_itself_moves_the_queue() {
        let mut b = Bench::play(4, None);
        b.end();
        assert_eq!((b.now(), b.deck.next.clone()), ("s1".into(), Some(Uri::track("s2"))));
        assert_eq!(b.deck.log.len(), 1, "nothing is loaded twice");
    }

    #[test]
    fn repeat_one_goes_round_without_loading() {
        let mut b = Bench::play(4, None);
        b.command(Command::SetRepeat(Repeat::Track));
        assert_eq!(b.deck.next, Some(Uri::track("s0")));
        b.end();
        b.end();
        assert_eq!((b.now(), b.deck.log.len()), ("s0".into(), 1));
    }

    #[test]
    fn queueing_a_song_changes_what_the_deck_plays_next() {
        let mut b = Bench::play(4, None);
        b.command(Command::AddToQueue([Uri::track("x")].into()));
        assert_eq!(b.deck.next, Some(Uri::track("x")));
        b.end();
        assert_eq!((b.now(), b.deck.next.clone()), ("x".into(), Some(Uri::track("s1"))));
    }

    /// The interface stayed with the song before, until the one after it.
    #[test]
    fn a_song_queued_while_the_deck_goes_on_is_the_one_that_plays() {
        let mut b = Bench::play(4, None);
        b.deck.end();
        // Nobody has looked at the deck yet.
        b.command(Command::AddToQueue([Uri::track("x")].into()));
        assert_eq!((b.now(), b.deck.state.uri.clone()), ("x".into(), Some(Uri::track("x"))));
        assert_eq!(b.deck.next, Some(Uri::track("s1")));
        b.end();
        assert_eq!(b.now(), "s1");

        // The same with a timer that lets the song end.
        let mut b = Bench::play(4, None);
        b.deck.end();
        b.give(Input::Sleep(SleepTimer::EndOfItem));
        assert_eq!((b.now(), b.deck.state.playing), ("s1".into(), false));
    }

    #[test]
    fn a_list_starts_with_its_own_shuffle() {
        let order = |b: &Bench| b.core.queue.later().map(|i| i.uri.id().to_owned()).collect::<Vec<_>>();
        let names = |range: std::ops::Range<usize>| range.map(|i| format!("s{i}")).collect::<Vec<_>>();
        let start = |b: &mut Bench, list: &str, shuffle| {
            let start = Some(StartAt::Index(0));
            let out = b.command(Command::PlayContext { uri: Uri::playlist(list), start, shuffle });
            let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
            ticket
        };
        let mut b = Bench::play(40, None);
        let ticket = start(&mut b, "shuffled", Some(Shuffle::On));
        assert_eq!(order(&b), names(1..40), "the list before it keeps its order");
        b.give(Input::Context { ticket, answer: Some(songs(0..40)) });
        let mut mixed = order(&b);
        assert_ne!(mixed, names(1..40));
        mixed.sort_by_key(|n| n[1..].parse::<usize>().unwrap());
        assert_eq!((b.now(), mixed), ("s0".into(), names(1..40)), "every song once, and the chosen one first");

        // The next one is not shuffled, and one that says nothing goes on as the one before it.
        for (list, shuffle) in [("plain", Some(Shuffle::Off)), ("unknown", None)] {
            let ticket = start(&mut b, list, shuffle);
            b.give(Input::Context { ticket, answer: Some(songs(0..40)) });
            assert_eq!((b.core.build().shuffle, order(&b)), (Shuffle::Off, names(1..40)), "{list}");
        }

        // A list that was sorted on its page.
        let items: Arc<[Uri]> = (0..40).map(|i| Uri::track(&format!("s{i}"))).collect();
        for shuffle in [Shuffle::On, Shuffle::Off] {
            let (context, items) = (Some(Uri::playlist("sorted")), items.clone());
            b.command(Command::PlayItems { context, items, start: 0, shuffle: Some(shuffle) });
            assert_eq!(order(&b) == names(1..40), shuffle == Shuffle::Off, "{shuffle:?}");
        }

        // A press while the list is on its way counts for it.
        let ticket = start(&mut b, "late", Some(Shuffle::On));
        b.command(Command::SetShuffle(Shuffle::Off));
        b.give(Input::Context { ticket, answer: Some(songs(0..40)) });
        assert_eq!(order(&b), names(1..40));
    }

    #[test]
    fn the_last_list_comes_back_as_it_was_shuffled() {
        let mut b = Bench::play(40, None);
        b.command(Command::SetShuffle(Shuffle::On));
        let saved = b.core.saved().unwrap();
        let mut b = Bench::new();
        let out = b.give(Input::Restore(saved));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        b.give(Input::Context { ticket, answer: Some(songs(0..40)) });
        assert_eq!((b.core.build().shuffle, b.now()), (Shuffle::On, "s0".into()));
    }

    #[test]
    fn an_old_answer_does_not_replace_a_newer_wish() {
        let mut b = Bench::new();
        let first = b.command(Command::PlayContext { uri: Uri::playlist("a"), start: None, shuffle: None });
        let second = b.command(Command::PlayContext { uri: Uri::playlist("b"), start: None, shuffle: None });
        let ticket = |o: &[Output]| match o[0] {
            Output::Resolve { ticket, .. } => ticket,
            _ => panic!(),
        };
        b.give(Input::Context { ticket: ticket(&second), answer: Some(songs(0..2)) });
        b.give(Input::Context { ticket: ticket(&first), answer: Some(songs(5..9)) });
        assert_eq!((b.now(), b.core.queue.context().unwrap().id()), ("s0".into(), "b"));
    }

    #[test]
    fn the_old_song_is_silent_and_the_new_one_is_shown_while_it_is_looked_for() {
        let mut b = Bench::play(3, None);
        let next = |b: &mut Bench, context: &str, start| {
            let out =
                b.command(Command::PlayContext { uri: Uri::playlist(context), start: Some(start), shuffle: None });
            assert!(!b.deck.state.playing, "silent at once");
            let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
            (ticket, out)
        };
        let (_, out) = next(&mut b, "q", StartAt::Item(Uri::track("s9")));
        assert!(out.iter().any(|o| matches!(o, Output::Names(n) if n.contains(&Uri::track("s9")))), "{out:?}");
        know(&mut b, vec![named("s9"), named("s2")]);
        let r = b.core.build();
        assert_eq!(r.playing.unwrap().item.uri(), &Uri::track("s9"));
        assert_eq!((r.is_playing, r.is_buffering, r.position_ms, r.duration_ms), (true, true, 0, 180_000));

        // Another one of the list that plays, by its row. The button for playing does not wake the old one.
        let (ticket, _) = next(&mut b, "p", StartAt::Uid("u2".into()));
        assert_eq!(b.core.build().playing.unwrap().item.uri(), &Uri::track("s2"));
        b.command(Command::Pause);
        assert!(!b.core.build().is_playing && !b.core.build().is_buffering);
        b.command(Command::Resume);
        assert!(!b.deck.state.playing && b.core.build().is_playing);
        b.give(Input::Context { ticket, answer: Some(songs(0..3)) });
        assert!(b.deck.state.playing && b.now() == "s2");
        let r = b.core.build();
        assert_eq!((r.is_playing, r.is_buffering, r.playing.unwrap().uid.as_ref()), (true, false, "u2"));

        // What was paused before does not begin when nothing comes.
        b.command(Command::Pause);
        let (ticket, _) = next(&mut b, "gone", StartAt::Index(0));
        b.give(Input::Context { ticket, answer: None });
        assert!(!b.deck.state.playing && !b.core.build().is_playing);
    }

    #[test]
    fn a_context_that_cannot_be_loaded_leaves_the_music_alone() {
        let mut b = Bench::play(3, None);
        let out = b.command(Command::PlayContext { uri: Uri::playlist("gone"), start: None, shuffle: None });
        let Output::Resolve { ticket, .. } = out[0] else { panic!() };
        assert!(b.give(Input::Context { ticket, answer: None }).contains(&Output::Failed));
        assert_eq!((b.now(), b.deck.state.playing), ("s0".into(), true));
    }

    #[test]
    fn a_song_that_is_not_on_the_first_page_still_plays() {
        let b = Bench::play(3, Some(StartAt::Item(Uri::track("far"))));
        assert_eq!((b.now(), b.deck.next.clone()), ("far".into(), Some(Uri::track("s0"))));
    }

    #[test]
    fn further_pages_come_before_the_end() {
        let mut b = Bench::new();
        let out = b.command(Command::PlayContext { uri: Uri::artist("a"), start: None, shuffle: None });
        let Output::Resolve { ticket, .. } = out[0] else { panic!() };
        let first = Songs { more: vec!["page2".into()], ..songs(0..2) };
        let out = b.give(Input::Context { ticket, answer: Some(first) });
        let pages: Vec<_> = out.iter().filter(|o| matches!(o, Output::Page { .. })).collect();
        let [Output::Page { ticket, url }] = pages[..] else { panic!("{out:?}") };
        assert_eq!(&**url, "page2");
        assert!(!out.iter().any(|o| matches!(o, Output::Similar { .. })), "similar songs wait for the last page");
        b.give(Input::Page { ticket: *ticket, answer: Some(songs(2..4)) });
        assert_eq!(b.core.queue.left(), 3);
    }

    #[test]
    fn similar_songs_go_on_after_the_last_one() {
        let mut b = Bench::play(1, None);
        b.core.similar_after = None;
        let out = b.give(Input::Options(Options::default()));
        let ask = |out: &[Output]| {
            out.iter().find_map(|o| match o {
                Output::Similar { ticket, .. } => Some(*ticket),
                _ => None,
            })
        };
        assert_eq!(ask(&out), None, "one request at a time");
        let ticket = b.core.similar_ticket.unwrap();
        b.end();
        assert!(b.core.waits_for_similar, "the song ended before the answer");
        b.give(Input::Similar { ticket, answer: Some(vec![Uri::track("m"), Uri::track("k")]) });
        assert_eq!((b.now(), b.deck.next.clone()), ("m".into(), Some(Uri::track("k"))));
        assert!(b.deck.state.playing);
    }

    #[test]
    fn without_similar_songs_the_context_waits_at_its_start() {
        let mut b = Bench::play(2, Some(StartAt::Index(1)));
        b.give(Input::Options(Options { autoplay: false, ..Options::default() }));
        b.end();
        assert_eq!(b.deck.log.last().unwrap(), "load s0 0 false");
        assert!(!b.deck.state.playing);
    }

    #[test]
    fn settings_of_the_sound_reach_the_deck_and_nothing_else() {
        let mut b = Bench::play(1, None);
        b.give(Input::Options(Options::default()));
        assert_eq!(b.deck.settings.as_ref().unwrap().level, Some(Default::default()));
        let (log, wait) = (b.deck.log.clone(), Some(Uri::track("s0")));
        b.core.similar_after = wait.clone();
        let mut s = Settings { mono_audio: true, crossfade_ms: 5000, exclusive_mode: true, ..Settings::default() };
        s.force_volume = true;
        b.give(Input::Options((&s).into()));
        let p = b.deck.settings.clone().unwrap();
        assert_eq!((p.mono, p.crossfade_ms), (true, 0), "crossfade is still off");
        assert_eq!((p.exclusive, p.full_volume), (false, false), "only for a device that was chosen");
        assert_eq!(
            (b.deck.log.clone(), b.core.similar_after.clone()),
            (log, wait),
            "the song and the queue are left alone"
        );
        s.output_device = Some("usb".into());
        b.give(Input::Options((&s).into()));
        let p = b.deck.settings.unwrap();
        assert_eq!((p.exclusive, p.full_volume, p.output.as_deref()), (true, true, Some("usb")));
    }

    #[test]
    fn previous_restarts_first_and_then_goes_back() {
        let mut b = Bench::play(3, Some(StartAt::Index(1)));
        b.deck.state.position_ms = 5000;
        b.give(Input::Options(Options::default()));
        b.command(Command::Previous);
        assert_eq!((b.now(), b.deck.log.last().unwrap().as_str()), ("s1".into(), "seek 0"));
        b.command(Command::Previous);
        assert_eq!(b.now(), "s0");
    }

    fn explicit(id: &str) -> PlaylistItemContent {
        let PlaylistItemContent::Track(mut t) = named(id) else { panic!() };
        t.explicit = true;
        PlaylistItemContent::Track(t)
    }

    fn know(b: &mut Bench, names: Vec<PlaylistItemContent>) -> Vec<Output> {
        let asked = names.iter().map(|n| n.uri().clone()).collect();
        b.give(Input::Names { asked, answer: Some(names) })
    }

    #[test]
    fn explicit_songs_are_passed_over_while_they_are_turned_off() {
        let mut b = Bench::play(5, None);
        b.give(Input::Explicit(false));
        know(&mut b, vec![named("s0"), explicit("s1"), explicit("s2"), named("s3"), named("s4")]);
        assert_eq!(b.deck.next, None, "the deck must not go on to it by itself");
        b.end();
        assert_eq!((b.now(), b.deck.log.last().unwrap().as_str()), ("s3".into(), "load s3 0 true"));
        b.command(Command::Previous);
        assert_eq!(b.now(), "s0");
        b.command(Command::Next);
        assert_eq!(b.now(), "s3");
        b.command(Command::Previous);
        b.give(Input::Explicit(true));
        b.command(Command::Next);
        assert_eq!(b.now(), "s1");
    }

    #[test]
    fn hidden_songs_are_passed_over_in_their_playlist() {
        let mut b = Bench::play(4, None);
        let hidden = |list: &str| {
            let in_context = [(Uri::playlist(list), Uri::track("s1"))].into();
            Input::Hidden(Box::new(Hidden { in_context, ..Default::default() }))
        };
        assert_eq!(b.deck.next, Some(Uri::track("s1")));
        b.give(hidden("p"));
        assert_ne!(b.deck.next, Some(Uri::track("s1")), "the deck must not go on to it by itself");
        b.end();
        assert_eq!(b.now(), "s2");
        b.command(Command::AddToQueue([Uri::track("s1")].into()));
        b.command(Command::Next);
        assert_eq!(b.now(), "s1", "chosen for the queue");

        let mut b = Bench::play(4, None);
        b.give(hidden("another"));
        b.end();
        assert_eq!(b.now(), "s1");
    }

    #[test]
    fn songs_of_a_hidden_artist_are_passed_over_and_nothing_else_is_said() {
        let by = |id: &str| {
            let PlaylistItemContent::Track(mut t) = named(id) else { panic!() };
            t.artists = [ArtistRef { uri: Uri::artist("z"), name: "Z".into() }].into();
            PlaylistItemContent::Track(t)
        };
        let hidden = || Input::Hidden(Box::new(Hidden { artists: [Uri::artist("z")].into(), ..Default::default() }));
        let mut b = Bench::play(3, None);
        b.give(hidden());
        know(&mut b, vec![named("s0"), by("s1"), named("s2")]);
        b.end();
        assert_eq!(b.now(), "s2");
        let mut b = Bench::play(2, None);
        b.give(hidden());
        let out = know(&mut b, vec![by("s0"), by("s1")]);
        assert!(!out.contains(&Output::Refused) && !b.deck.state.playing);
        // Also with explicit content turned off, as long as none was met.
        let mut b = Bench::play(2, None);
        b.give(Input::Explicit(false));
        b.give(hidden());
        assert!(!know(&mut b, vec![by("s0"), by("s1")]).contains(&Output::Refused));
    }

    /// The lists show it gray. Next, shuffle and the end of the song before go past it, until its file is there.
    #[test]
    fn a_local_song_without_its_file_is_passed_over() {
        let gone = Uri::parse("spotify:local:Fern::Moss:61").unwrap();
        let mut b = Bench::new();
        let items = [Uri::track("s0"), gone.clone(), Uri::track("s2")].into();
        b.command(Command::PlayItems { context: None, items, start: 0, shuffle: None });
        let asked = vec![Uri::track("s0"), gone.clone(), Uri::track("s2")];
        b.give(Input::Names { asked, answer: Some(vec![named("s0"), named("s2")]) });
        b.end();
        assert_eq!(b.now(), "s2");
        b.command(Command::Previous);
        assert_eq!(b.now(), "s0");
        let out = b.give(Input::LocalFiles);
        assert!(out.contains(&Output::Names(vec![gone.clone()])), "it is looked for again: {out:?}");
        let here = PlaylistItemContent::Track(Box::new(Track { uri: gone.clone(), ..Track::default() }));
        b.give(Input::Names { asked: vec![gone.clone()], answer: Some(vec![here]) });
        b.command(Command::Next);
        assert_eq!(b.core.queue.current().map(|i| &i.uri), Some(&gone));
    }

    /// Every file was taken away. It stops, however the list is played, and does not go around in circles.
    #[test]
    fn a_list_of_local_songs_without_their_files_stops() {
        let songs: Arc<[Uri]> =
            (0..120).map(|n| Uri::parse(&format!("spotify:local:Fern::Moss+{n}:61")).unwrap()).collect();
        for (shuffle, repeat) in
            [(Shuffle::Off, Repeat::Off), (Shuffle::Off, Repeat::Context), (Shuffle::On, Repeat::Context)]
        {
            let mut b = Bench::new();
            b.command(Command::SetShuffle(shuffle));
            b.command(Command::SetRepeat(repeat));
            let asked = |out: Vec<Output>| {
                out.into_iter().filter_map(|o| if let Output::Names(n) = o { Some(n) } else { None })
            };
            let first = b.command(Command::PlayItems { context: None, items: songs.clone(), start: 0, shuffle: None });
            let mut open: Vec<_> = asked(first).collect();
            let mut answers = 0;
            while let Some(uris) = open.pop() {
                answers += 1;
                assert!(answers < 200, "{shuffle:?} {repeat:?}: it asks for ever");
                open.extend(asked(b.give(Input::Names { asked: uris, answer: Some(Vec::new()) })));
            }
            let loads = b.deck.log.len();
            assert!(!b.deck.state().playing && loads < 20, "{shuffle:?} {repeat:?}: {:?}", b.deck.log);
            b.command(Command::Next);
            b.give(Input::Watch(Vec::new()));
            assert!(!b.deck.state().playing && b.deck.log.len() < loads + 5, "{:?}", b.deck.log);
        }
    }

    #[test]
    fn a_song_that_turns_out_to_be_explicit_is_left() {
        let mut b = Bench::play(3, None);
        b.give(Input::Explicit(false));
        know(&mut b, vec![explicit("s0"), named("s1")]);
        assert_eq!(b.deck.log, ["load s0 0 true", "load s1 0 true"]);
        // One that was already playing when they were turned off is not cut.
        b.give(Input::Explicit(true));
        know(&mut b, vec![explicit("s1")]);
        b.give(Input::Explicit(false));
        assert_eq!(b.now(), "s1");
    }

    #[test]
    fn a_paused_session_stays_paused_when_its_song_is_explicit() {
        let mut b = Bench::new();
        b.give(Input::Explicit(false));
        let out = b.give(Input::Restore(saved()));
        let answer = Some(songs(0..5));
        b.give(Input::Context { ticket: start_of(&out), answer });
        let now = b.now();
        know(&mut b, vec![explicit(&now)]);
        assert!(!b.deck.state.playing && b.now() != now);
    }

    #[test]
    fn nothing_but_explicit_songs_is_refused_once() {
        let mut b = Bench::play(2, None);
        b.command(Command::SetRepeat(Repeat::Context));
        b.give(Input::Explicit(false));
        let out = know(&mut b, vec![explicit("s0"), explicit("s1")]);
        assert_eq!(out.iter().filter(|o| **o == Output::Refused).count(), 1);
        assert!(!b.deck.state.playing);
        assert!(b.command(Command::Resume).contains(&Output::Refused), "the old song must not come back");
        assert!(!b.deck.state.playing);
    }

    /// The deck tried and was told to wait.
    fn refuse(b: &mut Bench, rest_ms: u64) -> Vec<Output> {
        b.deck.state.failures += 1;
        b.deck.state.rest_ms = rest_ms;
        // The song does not start, so the deck does not go on to the next one either.
        b.deck.state.playing = false;
        b.deck.state.ends += 1;
        let state = b.deck.state();
        b.give(Input::Deck(state))
    }

    #[test]
    fn a_limit_of_the_service_does_not_run_through_the_songs() {
        let mut b = Bench::play(40, None);
        b.core.tick(100.0, &mut b.deck);
        for _ in 0..FAILURES + 1 {
            assert_eq!(refuse(&mut b, 60_000), [Output::Rests { seconds: 60, again: true }]);
        }
        assert_eq!((b.now(), b.deck.log.len()), ("s0".into(), 1));
        assert_eq!(b.core.sleeps_at(), Some(161.0));
        b.core.tick(160.0, &mut b.deck);
        assert_eq!(b.deck.log.len(), 1);
        b.core.tick(161.0, &mut b.deck);
        assert_eq!(b.deck.log.last().unwrap(), "load s0 0 true");
        // Only one more try, then the user decides.
        assert_eq!(refuse(&mut b, 60_000), [Output::Rests { seconds: 60, again: false }]);
        assert_eq!((b.core.sleeps_at(), b.deck.log.len()), (None, 2));
        b.command(Command::Resume);
        assert_eq!(b.deck.log.len(), 3);
    }

    #[test]
    fn nobody_is_surprised_by_music_after_a_long_rest_or_a_pause() {
        let mut b = Bench::play(5, None);
        assert_eq!(refuse(&mut b, 3_600_000), [Output::Rests { seconds: 3600, again: false }]);
        assert_eq!(b.core.sleeps_at(), None);

        let mut b = Bench::play(5, None);
        refuse(&mut b, 60_000);
        b.command(Command::Pause);
        assert_eq!(b.core.sleeps_at(), None);

        let mut b = Bench::play(5, None);
        refuse(&mut b, 60_000);
        b.command(Command::Next);
        assert_eq!((b.now(), b.core.sleeps_at()), ("s1".into(), None), "the song that was chosen instead");
    }

    #[test]
    fn a_song_that_ends_while_another_is_chosen_says_nothing_about_that_one() {
        for failures in [0, 1] {
            let mut b = Bench::play(5, None);
            // Nobody looked at the deck since.
            b.deck.state.failures += failures;
            b.deck.next = None;
            b.deck.end();
            let out = b.command(Command::Next);
            assert_eq!((b.now(), b.deck.state.uri.clone()), ("s1".into(), Some(Uri::track("s1"))));
            assert!(b.core.is_playing() && !out.contains(&Output::Failed), "{out:?}");
            assert_eq!(b.core.failures, 0);
        }
    }

    #[test]
    fn skips_in_a_row_load_the_first_song_and_the_last() {
        let mut b = Bench::play(30, None);
        b.give(Input::Names { asked: vec![], answer: Some(vec![named("s1"), named("s12")]) });
        b.deck.log.clear();
        for i in 0..12 {
            b.core.tick(10.0 + f64::from(i) * 0.2, &mut b.deck);
            b.give(Input::Command(Command::Next));
        }
        assert_eq!((b.now().as_str(), b.deck.log.as_slice()), ("s12", ["load s1 0 true".to_owned()].as_slice()));
        let shown = b.core.build();
        assert!(shown.is_playing && shown.is_buffering && !b.deck.state.playing, "the old song is silent");
        assert_eq!((shown.position_ms, shown.duration_ms), (0, 180_000));
        let due = b.core.sleeps_at().unwrap();
        b.core.tick(due, &mut b.deck);
        b.give(Input::Deck(b.deck.state.clone()));
        assert_eq!(b.deck.log, ["load s1 0 true", "load s12 0 true"]);
        assert_eq!(b.core.sleeps_at(), None);
        assert!(b.core.build().is_playing && !b.core.build().is_buffering);
    }

    #[test]
    fn a_pause_or_a_jump_between_quick_skips_counts() {
        let skipped = || {
            let mut b = Bench::play(5, None);
            b.core.tick(10.0, &mut b.deck);
            b.give(Input::Command(Command::Next));
            b.give(Input::Command(Command::Next));
            b.deck.log.clear();
            b
        };
        let mut b = skipped();
        b.command(Command::Pause);
        b.core.tick(20.0, &mut b.deck);
        assert!(b.deck.log.is_empty() && !b.core.build().is_playing);
        b.command(Command::Resume);
        assert_eq!(b.deck.log, ["load s2 0 true"]);

        let mut b = skipped();
        b.command(Command::SeekTo(50_000));
        assert_eq!(b.core.build().position_ms, 50_000);
        b.core.tick(20.0, &mut b.deck);
        assert_eq!(b.deck.log, ["load s2 50000 true"]);

        let mut b = skipped();
        b.give(Input::Command(Command::PlayContext { uri: Uri::playlist("q"), start: None, shuffle: None }));
        b.core.tick(20.0, &mut b.deck);
        assert!(b.deck.log.is_empty(), "another list was chosen");

        // Back from the second one: the time of the song before it does not count.
        let mut b = skipped();
        b.deck.state.position_ms = 60_000;
        b.give(Input::Command(Command::Previous));
        assert_eq!(b.now(), "s1");
    }

    #[test]
    fn a_late_start_does_not_undo_a_quick_step_back() {
        let mut b = Bench::play(5, None);
        b.core.tick(10.0, &mut b.deck);
        // The deck takes the order for s1, but has not said so when the user goes back.
        b.core.handle(Input::Command(Command::Next), &mut b.deck);
        b.core.tick(10.2, &mut b.deck);
        b.core.handle(Input::Command(Command::Previous), &mut b.deck);
        assert_eq!(b.now(), "s0");
        b.give(Input::Deck(b.deck.state.clone()));
        assert_eq!(b.now(), "s0", "s1 is what came next, but nobody went on to it");
        b.deck.log.clear();
        let due = b.core.sleeps_at().unwrap();
        b.core.tick(due, &mut b.deck);
        b.give(Input::Deck(b.deck.state.clone()));
        assert_eq!((b.now(), b.deck.log), ("s0".into(), vec!["load s0 0 true".into()]));
    }

    #[test]
    fn orders_during_a_rest_are_kept() {
        let mut b = Bench::play(5, None);
        refuse(&mut b, 60_000);
        b.command(Command::SeekTo(50_000));
        b.core.tick(100.0, &mut b.deck);
        assert_eq!(b.deck.log.last().unwrap(), "load s0 50000 true");

        let mut b = Bench::play(5, None);
        refuse(&mut b, 60_000);
        let songs = b.deck.log.len();
        b.command(Command::PlayContext { uri: Uri::playlist("q"), start: None, shuffle: None });
        b.core.tick(100.0, &mut b.deck);
        assert_eq!((b.core.sleeps_at(), b.deck.log.len()), (None, songs), "the old song must not come back");
    }

    #[test]
    fn a_resting_song_that_turns_out_to_be_explicit_leaves_its_place_to_the_next_one() {
        let mut b = Bench::play(5, None);
        b.give(Input::Explicit(false));
        refuse(&mut b, 60_000);
        know(&mut b, vec![explicit("s0")]);
        assert_eq!(b.deck.log.last().unwrap(), "load s1 0 true");
    }

    #[test]
    fn a_song_that_the_deck_went_on_to_is_the_one_that_waits() {
        let mut b = Bench::play(5, None);
        b.deck.state.starts += 1;
        b.deck.state.uri = Some(Uri::track("s1"));
        refuse(&mut b, 60_000);
        assert_eq!(b.now(), "s1");
        b.core.tick(100.0, &mut b.deck);
        assert_eq!(b.deck.log.last().unwrap(), "load s1 0 true");
    }

    #[test]
    fn songs_that_fail_one_after_another_stop_playback() {
        let mut b = Bench::play(40, None);
        let mut failed = 0;
        for _ in 0..5 {
            b.deck.state.failures += 1;
            b.deck.state.position_ms = 0;
            failed += b.end().iter().filter(|o| **o == Output::Failed).count();
        }
        assert_eq!(failed, 1);
        assert!(!b.deck.state.playing);
    }

    #[test]
    fn a_song_that_has_no_output_is_not_passed_over() {
        let mut b = Bench::play(5, None);
        let mute = |b: &mut Bench| {
            b.deck.state.mutes += 1;
            b.deck.state.playing = false;
            let state = b.deck.state();
            b.give(Input::Deck(state))
        };
        for _ in 0..7 {
            let out = mute(&mut b);
            assert_eq!(
                out.iter().filter(|o| matches!(o, Output::Mute | Output::Failed)).collect::<Vec<_>>(),
                [&Output::Mute]
            );
            assert_eq!((b.now().as_str(), b.core.is_playing()), ("s0", false));
            b.command(Command::Resume);
            assert!(b.deck.state.playing, "play tries it again");
        }
        // The deck had just gone on to the next one.
        b.deck.state.starts += 1;
        b.deck.state.uri = Some(Uri::track("s1"));
        mute(&mut b);
        assert_eq!(b.now(), "s1");
    }

    #[test]
    fn a_report_waits_for_the_name_and_is_not_repeated() {
        let mut b = Bench::play(3, None);
        let r = b.core.report(0.0).unwrap();
        assert!(r.playing.is_none() && r.is_buffering);
        let asked: Vec<Uri> = (0..3).map(|i| Uri::track(&format!("s{i}"))).collect();
        b.give(Input::Names { asked, answer: Some(vec![named("s0"), named("s1")]) });
        let r = b.core.report(1.0).unwrap();
        assert_eq!(r.playing.unwrap().item.uri(), &Uri::track("s0"));
        assert_eq!(&*r.context.unwrap().name, "List");
        b.deck.state.position_ms = 1100;
        b.give(Input::Options(Options::default()));
        assert!(b.core.report(2.05).is_none(), "the clock runs on its own");
        b.deck.state.position_ms = 90_000;
        b.give(Input::Options(Options::default()));
        assert_eq!(b.core.report(2.1).unwrap().position_ms, 90_000);
        b.end();
        assert_eq!(b.core.report(3.0).unwrap().playing.unwrap().item.uri(), &Uri::track("s1"));
    }

    #[test]
    fn names_that_never_come_are_not_asked_for_forever() {
        let mut b = Bench::play(1, None);
        let mut rounds = 0;
        loop {
            let asked: Vec<Uri> = b.core.asked.iter().cloned().collect();
            if asked.is_empty() {
                break;
            }
            rounds += 1;
            assert!(rounds < 10);
            b.give(Input::Names { asked, answer: Some(Vec::new()) });
        }
        assert_eq!(rounds, 1);
        assert!(b.core.report(0.0).unwrap().playing.is_some(), "it is shown without a name then");
    }

    #[test]
    fn the_last_session_comes_back_paused() {
        let mut b = Bench::new();
        let saved = Saved {
            context: Uri::playlist("p"),
            item: Uri::track("s2"),
            uid: "u2".into(),
            position_ms: 42_000,
            shuffle: Shuffle::Off,
        };
        let out = b.give(Input::Restore(saved.clone()));
        let Output::Resolve { ticket, .. } = out[0] else { panic!() };
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert_eq!(b.deck.log, ["load s2 42000 false"]);
        assert_eq!(b.core.saved(), Some(saved));
    }

    #[test]
    fn a_restart_goes_on_with_the_song_and_the_queue() {
        let mut b = Bench::play(6, None);
        b.command(Command::AddToQueue([Uri::track("x"), Uri::track("y")].into()));
        b.command(Command::SetRepeat(Repeat::Context));
        b.command(Command::SetShuffle(Shuffle::On));
        let next = |b: &Bench| b.core.queue.later().map(|i| i.uid.clone()).collect::<Vec<_>>();
        for turn in 0..3 {
            let before = b.core.session().unwrap();
            assert!(before.playing);
            let mut fresh = Bench::new();
            let out = fresh.give(Input::Resume(Box::new(before.clone())));
            let out = fresh.give(Input::Context { ticket: start_of(&out), answer: Some(songs(0..6)) });
            assert!(out.contains(&Output::Taken), "this device plays on");
            assert_eq!(fresh.core.play_reasons().0, "appload");
            assert_eq!((fresh.now(), next(&fresh).get(..2)), (b.now(), next(&b).get(..2)), "turn {turn}");
            let after = fresh.core.session().unwrap();
            assert_eq!((&after.queued, after.repeat, after.shuffle), (&before.queued, Repeat::Context, Shuffle::On));
            // The queued songs come next. They interrupt the context.
            b.command(Command::Next);
        }
    }

    #[test]
    fn a_restart_of_a_paused_song_stays_paused() {
        let mut b = Bench::play(3, None);
        b.command(Command::Pause);
        let session = b.core.session().unwrap();
        let mut fresh = Bench::new();
        let out = fresh.give(Input::Resume(Box::new(session.clone())));
        let out = fresh.give(Input::Context { ticket: start_of(&out), answer: Some(songs(0..3)) });
        assert!(!out.contains(&Output::Taken) && !fresh.deck.state.playing);
        assert_eq!(fresh.now(), b.now());
        // Without a network it is not lost.
        let mut away = Bench::new();
        let out = away.give(Input::Resume(Box::new(session.clone())));
        away.give(Input::Context { ticket: start_of(&out), answer: None });
        assert_eq!(away.core.saved(), Some(session.song));
    }

    #[test]
    fn a_saved_row_that_is_gone_is_still_the_same_song() {
        let mut b = Bench::new();
        let (context, item) = (Uri::playlist("p"), Uri::track("s2"));
        let out = b.give(Input::Restore(Saved {
            context,
            item,
            uid: "old".into(),
            position_ms: 9000,
            shuffle: Shuffle::Off,
        }));
        let Output::Resolve { ticket, .. } = out[0] else { panic!() };
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert_eq!(b.deck.log, ["load s2 9000 false"]);
    }

    fn handover() -> Handover {
        Handover {
            context: Some(Uri::playlist("p")),
            start: Some(StartAt::Uid("u1".into())),
            item: Some(Uri::track("s1")),
            position_ms: 7000,
            play: true,
            repeat: Some(Repeat::Context),
            queued: Some(vec![Uri::track("x")]),
            ..Handover::default()
        }
    }

    #[test]
    fn playback_of_another_device_goes_on_here() {
        let mut b = Bench::play(2, None);
        b.command(Command::AddToQueue([Uri::track("old")].into()));
        let out = b.give(Input::Take(Box::new(handover())));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        assert!(!out.contains(&Output::Taken), "not before there is something to play");
        let out = b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert!(out.contains(&Output::Taken));
        assert_eq!((b.now(), b.deck.log.last().unwrap().as_str()), ("s1".into(), "load s1 7000 true"));
        assert_eq!((b.deck.next.clone(), b.core.queue.queued().len()), (Some(Uri::track("x")), 1));
        assert_eq!(b.core.queue.repeat(), Repeat::Context);
    }

    /// The second of four songs is heard at seven seconds, and this is what the deck was told until then.
    fn heard() -> (Bench, (u64, usize, u32)) {
        let mut b = Bench::play(4, Some(StartAt::Index(1)));
        b.deck.state.position_ms = 7_000;
        let told = told(&b);
        (b, told)
    }

    fn told(b: &Bench) -> (u64, usize, u32) {
        (b.deck.state.starts, b.deck.log.len(), b.deck.pauses)
    }

    /// What a guest of a Jam gets when somebody changes the queue.
    #[test]
    fn a_handover_of_the_song_that_plays_changes_the_queue_and_not_the_sound() {
        let (mut b, before) = heard();
        for queued in [vec!["x"], vec!["y", "x"], vec!["x"], vec![]] {
            let queued: Vec<Uri> = queued.into_iter().map(Uri::track).collect();
            let h = Handover { position_ms: 7_900, queued: Some(queued.clone()), repeat: None, ..handover() };
            let out = b.give(Input::Take(Box::new(h)));
            assert!(out.contains(&Output::Taken) && !b.core.wants(), "{out:?}");
            assert_eq!((b.now(), b.deck.state.playing, told(&b)), ("s1".into(), true, before));
            let next = queued.first().cloned().unwrap_or(Uri::track("s2"));
            assert_eq!((b.deck.next.clone(), b.core.queue.queued().len()), (Some(next), queued.len()));
        }
    }

    #[test]
    fn a_handover_of_the_song_that_plays_looks_its_other_list_up_without_silence() {
        let (mut b, before) = heard();
        let h = Handover { context: Some(Uri::playlist("other")), start: Some(StartAt::Uid("v".into())), ..handover() };
        let out = b.give(Input::Take(Box::new(h)));
        let Some(Output::Resolve { ticket, .. }) = out.iter().find(|o| matches!(o, Output::Resolve { .. })) else {
            panic!("{out:?}")
        };
        assert_eq!((b.now(), b.deck.state.playing, told(&b)), ("s1".into(), true, before), "while it is looked up");
        let rows = [("a", "t"), ("s1", "v"), ("b", "w")];
        let songs = rows.map(|(id, uid)| (Uri::track(id), Some(uid.into()))).into();
        b.give(Input::Context { ticket: *ticket, answer: Some(Songs { songs, ..Songs::default() }) });
        assert_eq!((b.now(), b.deck.state.playing, told(&b)), ("s1".into(), true, before), "and afterwards");
        assert_eq!(
            (b.core.queue.context(), b.deck.next.clone()),
            (Some(&Uri::playlist("other")), Some(Uri::track("x")))
        );
        assert_eq!(b.core.queue.later().map(|i| i.uri.id()).collect::<Vec<_>>(), ["b"]);
        assert!(b.core.queue.history().is_empty(), "the song goes on and is not one that was left");
    }

    /// The ticket of the list that is looked up.
    fn asked(out: &[Output]) -> u64 {
        let ticket = |o: &Output| if let Output::Resolve { ticket, .. } = o { Some(*ticket) } else { None };
        out.iter().find_map(ticket).unwrap_or_else(|| panic!("{out:?}"))
    }

    fn take(b: &mut Bench, h: Handover) -> Vec<Output> {
        b.give(Input::Take(Box::new(Handover { queued: None, ..h })))
    }

    #[test]
    fn a_handover_of_the_song_that_plays_moves_in_it_only_when_it_is_far_away() {
        let (mut b, before) = heard();
        for near in [4_100, 9_900] {
            take(&mut b, Handover { position_ms: near, ..handover() });
            assert_eq!(told(&b), before, "{near}");
        }
        take(&mut b, Handover { position_ms: 60_000, ..handover() });
        assert_eq!((b.deck.state.starts, b.deck.log.last().unwrap().as_str()), (before.0, "seek 60000"));
        assert_eq!(b.core.did(), Some("jumps"));
        // Said without a handover, every jump counts.
        b.command(Command::SeekTo(60_900));
        assert_eq!(b.deck.log.last().unwrap(), "seek 60900");
        assert_eq!((b.now(), b.deck.state.playing, b.deck.pauses), ("s1".into(), true, before.2));
    }

    #[test]
    fn a_handover_of_the_song_that_plays_pauses_it_and_lets_it_go_on() {
        let (mut b, before) = heard();
        take(&mut b, Handover { play: false, ..handover() });
        assert!(!b.deck.state.playing && b.core.did() == Some("pauses"));
        take(&mut b, Handover { play: false, position_ms: 8_000, ..handover() });
        assert_eq!(b.deck.state.position_ms, 8_000, "nobody hears a small jump while it is paused");
        take(&mut b, Handover { position_ms: 8_000, ..handover() });
        assert!(b.deck.state.playing && b.core.did() == Some("plays on"));
        assert_eq!((b.now(), b.deck.state.starts), ("s1".into(), before.0));
    }

    #[test]
    fn another_song_and_one_that_is_to_start_over_are_loaded() {
        let (mut b, before) = heard();
        let ticket = asked(&take(&mut b, Handover { anew: true, position_ms: 0, ..handover() }));
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert_eq!((b.now(), b.deck.state.starts, b.core.did()), ("s1".into(), before.0 + 1, Some("loads a song")));
        let other = Handover { start: Some(StartAt::Uid("u2".into())), item: Some(Uri::track("s2")), ..handover() };
        let ticket = asked(&take(&mut b, other));
        assert!(!b.deck.state.playing, "the old song is not heard until the new one is there");
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert_eq!((b.now(), b.deck.state.starts, b.deck.state.position_ms), ("s2".into(), before.0 + 2, 7_000));
    }

    #[test]
    fn a_song_that_ends_while_its_new_list_is_looked_up_goes_on_to_the_next_one() {
        let (mut b, before) = heard();
        let ticket = asked(&take(&mut b, Handover { context: Some(Uri::playlist("other")), ..handover() }));
        b.end();
        assert_eq!((b.now(), b.deck.state.starts), ("s2".into(), before.0 + 1));
        b.give(Input::Context { ticket, answer: Some(songs(0..6)) });
        assert_eq!((b.now(), b.deck.state.starts), ("s2".into(), before.0 + 1));
        assert_eq!(b.core.queue.context(), Some(&Uri::playlist("other")));
        assert_eq!(b.deck.next, Some(Uri::track("s3")));
    }

    #[test]
    fn a_list_that_cannot_be_looked_up_does_not_end_the_song_that_plays() {
        let (mut b, before) = heard();
        let ticket = asked(&take(&mut b, Handover { context: Some(Uri::playlist("other")), ..handover() }));
        let out = b.give(Input::Context { ticket, answer: None });
        assert!(!out.contains(&Output::Failed) && !b.core.wants(), "{out:?}");
        assert_eq!((b.now(), b.deck.state.playing, told(&b)), ("s1".into(), true, before));
        assert_eq!(b.deck.next, Some(Uri::track("s2")));
    }

    #[test]
    fn a_list_that_has_changed_goes_under_the_song_that_plays() {
        let (mut b, before) = heard();
        let rows = |ids: &[(&str, &str)]| ids.iter().map(|(id, uid)| (Uri::track(id), Some((*uid).into()))).collect();
        let sent = rows(&[("s1", "u1"), ("new", "n"), ("s3", "u3")]);
        b.give(Input::Renew { context: Uri::playlist("p"), songs: sent });
        assert_eq!((b.deck.next.clone(), told(&b)), (Some(Uri::track("new")), before));
        // Without songs it is looked up, and the last one is gone.
        let ticket = asked(&b.give(Input::Renew { context: Uri::playlist("p"), songs: Vec::new() }));
        let songs = rows(&[("s1", "u1"), ("new", "n")]);
        b.give(Input::Context { ticket, answer: Some(Songs { songs, ..Songs::default() }) });
        assert_eq!(b.core.queue.later().map(|i| i.uri.id()).collect::<Vec<_>>(), ["new"]);
        assert_eq!((b.now(), b.deck.state.playing, told(&b)), ("s1".into(), true, before));
        let out = b.give(Input::Renew { context: Uri::playlist("other"), songs: Vec::new() });
        assert!(out.contains(&Output::Failed), "that one does not play here: {out:?}");
    }

    #[test]
    fn a_next_song_that_only_has_another_id_is_not_prepared_again() {
        let (mut b, _) = heard();
        let row = |id: &str, uid: &str, from| Item { queued_by: None, uri: Uri::track(id), uid: uid.into(), from };
        let rows = |n: u32| vec![row("x", &format!("theirs-{n}"), From::Queue), row("s3", "u3", From::Context)];
        b.give(Input::Coming(rows(0)));
        let follows = b.deck.follows;
        b.give(Input::Coming(rows(1)));
        assert_eq!((b.deck.follows, b.deck.next.clone()), (follows, Some(Uri::track("x"))));
        b.give(Input::Coming(rows(2).split_off(1)));
        assert_eq!((b.deck.follows, b.deck.next.clone()), (follows + 1, Some(Uri::track("s3"))));
    }

    #[test]
    fn a_handover_that_crosses_the_end_of_the_song_never_moves_the_next_one() {
        let (mut b, _) = heard();
        b.deck.end();
        assert_eq!(b.deck.state.uri, Some(Uri::track("s2")), "the deck is further than the queue");
        take(&mut b, Handover { position_ms: 190_000, ..handover() });
        assert!(!b.deck.log.iter().any(|l| l.starts_with("seek")), "{:?}", b.deck.log);
    }

    #[test]
    fn while_a_song_loads_the_length_of_the_one_before_says_nothing() {
        let (mut b, _) = heard();
        let items = [Uri::track("long")].into();
        b.core
            .handle(Input::Command(Command::PlayItems { context: None, items, start: 0, shuffle: None }), &mut b.deck);
        let h = Handover { context: None, start: None, item: Some(Uri::track("long")), ..handover() };
        b.core.handle(Input::Take(Box::new(Handover { position_ms: 900_000, ..h })), &mut b.deck);
        assert_eq!(b.deck.log.last().unwrap(), "seek 900000");
    }

    #[test]
    fn a_song_that_repeats_is_near_its_end_when_it_has_just_begun() {
        let (mut b, before) = heard();
        b.command(Command::SetRepeat(Repeat::Track));
        b.deck.state.position_ms = 500;
        let h = || Handover { repeat: Some(Repeat::Track), ..handover() };
        take(&mut b, Handover { position_ms: 199_000, ..h() });
        assert_eq!(told(&b), before);
        take(&mut b, Handover { position_ms: 100_000, ..h() });
        assert_eq!(b.deck.log.last().unwrap(), "seek 100000");
    }

    /// Spotify is told why a song started, and a play that comes back from a phone starts anew for it.
    #[test]
    fn a_song_that_goes_on_here_started_because_of_the_other_device() {
        let (mut b, _) = heard();
        b.command(Command::Pause);
        assert_eq!(b.core.play_reasons().0, "clickrow");
        take(&mut b, Handover { position_ms: 30_000, ..handover() });
        assert!(b.deck.state.playing);
        assert_eq!(b.core.play_reasons().0, "remote");
    }

    #[test]
    fn an_episode_and_a_file_of_this_pc_go_on_undisturbed_too() {
        for uri in ["spotify:episode:e", "spotify:local:A:B:C:180"].map(|uri| Uri::from_api(uri).unwrap()) {
            let mut b = Bench::new();
            b.command(Command::PlayItems { context: None, items: [uri.clone()].into(), start: 0, shuffle: None });
            b.deck.state.position_ms = 7_000;
            let before = told(&b);
            let h = || Handover { context: None, start: Some(StartAt::Item(uri.clone())), ..handover() };
            take(&mut b, Handover { item: Some(uri.clone()), ..h() });
            assert_eq!((told(&b), b.deck.state.playing), (before, true), "{uri:?}");
        }
    }

    fn rows(of: impl IntoIterator<Item = usize>) -> Vec<Song> {
        of.into_iter().map(|i| (Uri::track(&format!("s{i}")), Some(format!("u{i}").into()))).collect()
    }

    #[test]
    fn a_song_that_was_taken_out_of_its_list_is_followed_by_the_one_behind_it() {
        let mut b = Bench::play(6, Some(StartAt::Index(3)));
        let before = told(&b);
        b.give(Input::Renew { context: Uri::playlist("p"), songs: rows([0, 1, 4, 5]) });
        assert_eq!((b.now(), told(&b)), ("s3".into(), before));
        assert_eq!(b.core.queue.current().map(|i| &*i.uid), Some("u3"), "it is still the same play");
        assert_eq!(b.deck.next, Some(Uri::track("s4")), "and not by the first one");
    }

    #[test]
    fn a_shuffled_list_that_has_changed_keeps_its_order() {
        let mut b = Bench::play(30, Some(StartAt::Index(3)));
        b.command(Command::SetShuffle(Shuffle::On));
        let coming = |b: &Bench| b.core.queue.later().map(|i| i.uri.id().to_owned()).collect::<Vec<_>>();
        let was = coming(&b);
        b.give(Input::Renew { context: Uri::playlist("p"), songs: rows(0..31) });
        let is = coming(&b);
        assert_eq!((is.len(), &is[..was.len()], is.last().unwrap().as_str()), (30, &was[..], "s30"));
        assert_eq!(b.deck.next, Some(Uri::track(&was[0])));
    }

    #[test]
    fn smart_shuffle_is_not_ended_by_a_list_that_has_changed() {
        let mut b = Bench::play(9, None);
        let ticket = b.core.smart.checking.unwrap();
        b.give(Input::Eligibility { ticket, enabled: true });
        b.command(Command::SetShuffle(Shuffle::Smart));
        let out = b.give(Input::Renew { context: Uri::playlist("p"), songs: rows(0..8) });
        assert_eq!(b.core.queue.shuffle(), Shuffle::Smart);
        assert!(out.contains(&Output::Failed), "{out:?}");
    }

    #[test]
    fn a_queued_song_is_handed_over_with_the_place_it_interrupted() {
        let mut b = Bench::new();
        let h = Handover { item: Some(Uri::track("q")), from_queue: true, queued: Some(vec![]), ..handover() };
        let out = b.give(Input::Take(Box::new(h)));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert_eq!((b.now(), b.deck.next.clone()), ("q".into(), Some(Uri::track("s2"))));
        assert_eq!(b.deck.log, ["load q 7000 true"]);
    }

    #[test]
    fn songs_that_are_named_need_no_context() {
        let mut b = Bench::new();
        let songs = vec![(Uri::track("a"), None), (Uri::track("b"), None)];
        let h = Handover { context: None, songs, start: Some(StartAt::Index(1)), ..Handover::default() };
        let out = b.give(Input::Take(Box::new(h)));
        assert!(out.contains(&Output::Taken) && b.core.queue.context().is_none());
        assert_eq!(b.deck.log, ["load b 0 false"]);
        let h = Handover { item: Some(Uri::track("only")), ..Handover::default() };
        b.give(Input::Take(Box::new(h)));
        assert_eq!(b.now(), "only");
    }

    #[test]
    fn what_a_gone_device_played_rests_here() {
        let mut b = Bench::play(2, None);
        let out = b.give(Input::Rest(Box::new(Handover { play: false, ..handover() })));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        assert!(b.core.rests());
        // Our own older song must not answer for the one that is shown.
        let before = b.deck.log.len();
        for c in [Command::Next, Command::Previous, Command::SeekTo(9000), Command::Resume] {
            b.command(c);
        }
        assert_eq!(b.deck.log.len(), before);
        let out = b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert!(!out.contains(&Output::Taken) && !b.core.rests());
        assert_eq!(b.deck.log.last().unwrap(), "load s1 9000 true");
    }

    #[test]
    fn a_song_chosen_from_the_queue_is_not_played_over_by_what_rested() {
        let mut b = Bench::new();
        let h = Handover { play: false, queued: Some(vec![Uri::track("x")]), ..handover() };
        let out = b.give(Input::Rest(Box::new(h)));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        let uid = b.core.queue.queued().next().unwrap().uid.clone();
        b.command(Command::PlayQueued(uid));
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        assert_eq!((b.now(), b.deck.log.last().unwrap().as_str()), ("x".into(), "load x 0 true"));
    }

    #[test]
    fn a_song_that_is_being_loaded_is_told_with_its_own_position() {
        let mut b = Bench::new();
        let out = b.give(Input::Rest(Box::new(Handover { play: false, ..handover() })));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        b.give(Input::Context { ticket, answer: Some(songs(0..4)) });
        // A real deck takes its time.
        (b.core.loading, b.core.deck.uri, b.core.deck.position_ms) = (true, None, 0);
        assert_eq!(b.core.build().position_ms, 7000);
    }

    #[test]
    fn what_a_gone_device_played_survives_a_context_that_does_not_come() {
        for answer in [None, Some(Songs::default())] {
            let mut b = Bench::new();
            let known = songs(0..3).songs;
            let out = b.give(Input::Rest(Box::new(Handover { play: false, songs: known, ..handover() })));
            let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
            let out = b.give(Input::Context { ticket, answer });
            assert!(!out.contains(&Output::Failed));
            assert_eq!(b.deck.log, ["load s1 7000 false"]);
        }
    }

    #[test]
    fn a_song_that_only_the_host_told_of_comes_in_between() {
        let local = gravify_model::local::address("A", "B", "C", 60);
        for then in [true, false] {
            let mut b = Bench::play(4, Some(StartAt::Index(1)));
            b.command(Command::AddToQueue([Uri::track("x")].into()));
            let out = b.give(Input::StandIn { song: local.clone(), at_ms: 4000, then });
            // Nothing in it asks for a list, and nobody is told that an order was carried out.
            let harmless = |o: &Output| matches!(o, Output::Names(_));
            assert!(out.iter().all(harmless), "{out:?}");
            assert_eq!(
                (b.deck.log.last().unwrap().contains("4000"), b.core.queue.context()),
                (true, Some(&Uri::playlist("p")))
            );
            let mut order = Vec::new();
            for _ in 0..3 {
                b.end();
                order.push(b.now());
            }
            assert_eq!(order, if then { ["s1", "x", "s2"] } else { ["x", "s2", "s3"] });
        }
    }

    /// The play report must not say that the song was heard to its end.
    #[test]
    fn a_song_left_to_follow_the_host_was_not_at_its_end() {
        let mut b = Bench::play(4, None);
        b.end();
        assert_eq!((b.now(), b.core.play_reasons()), ("s1".into(), ("trackdone", "trackdone")));
        b.give(Input::GoOn(2000));
        assert_eq!((b.now(), b.core.play_reasons()), ("s2".into(), ("remote", "remote")));
    }

    #[test]
    fn a_failed_handover_is_not_taken() {
        let mut b = Bench::play(2, None);
        let out = b.give(Input::Take(Box::new(handover())));
        let Output::Resolve { ticket, .. } = out[0] else { panic!("{out:?}") };
        let out = b.give(Input::Context { ticket, answer: None });
        assert!(out.contains(&Output::Failed) && !out.contains(&Output::Taken));
    }

    #[test]
    fn another_device_can_skip_to_a_row_by_id_or_by_song() {
        let mut b = Bench::play(6, None);
        let jump = |uid: &str, id: &str| Input::Jump { uid: uid.into(), uri: Some(Uri::track(id)) };
        b.give(jump("u2", "s2"));
        assert_eq!(b.now(), "s2");
        b.give(jump("", "s4"));
        assert_eq!(b.now(), "s4");
        assert!(b.give(jump("gone", "gone")).contains(&Output::Failed));
    }

    #[test]
    fn names_for_another_player_are_asked_for_once() {
        let mut b = Bench::new();
        let far = Uri::track("far");
        assert_eq!(b.give(Input::Watch(vec![far.clone()])), [Output::Names(vec![far.clone()])]);
        assert!(b.core.is_asked(&far));
        b.give(Input::Names { asked: vec![far.clone()], answer: Some(vec![named("far")]) });
        assert!(b.core.name(&far).is_some() && !b.core.is_asked(&far));
    }

    #[test]
    fn the_sleep_timer_pauses_when_its_time_has_come() {
        let mut b = Bench::play(4, None);
        b.core.tick(100.0, &mut b.deck);
        b.give(Input::Sleep(SleepTimer::Minutes(5)));
        assert_eq!((b.core.sleeps_at(), b.core.timer().unwrap().active), (Some(400.0), true));
        b.core.tick(399.0, &mut b.deck);
        assert!(b.deck.state.playing);
        b.core.tick(400.0, &mut b.deck);
        assert!(!b.deck.state.playing && !b.core.timer().unwrap().active);
        b.command(Command::Resume);
        b.core.tick(900.0, &mut b.deck);
        assert!(b.deck.state.playing, "it stops the music once");
    }

    #[test]
    fn the_sleep_timer_lets_the_song_end_and_leaves_the_next_one_paused() {
        let mut b = Bench::play(4, None);
        b.give(Input::Sleep(SleepTimer::EndOfItem));
        assert_eq!(b.deck.next, None, "the deck must not go on by itself");
        b.end();
        assert_eq!((b.now(), b.deck.state.playing), ("s1".into(), false));
        assert_eq!((b.core.timer().unwrap().active, b.deck.next.clone()), (false, Some(Uri::track("s2"))));

        b.give(Input::Sleep(SleepTimer::EndOfItem));
        b.give(Input::Sleep(SleepTimer::Off));
        assert_eq!(b.deck.next, Some(Uri::track("s2")), "turned off again");
    }

    #[test]
    fn pausing_while_a_context_loads_keeps_it_paused() {
        let mut b = Bench::new();
        let out = b.command(Command::PlayContext { uri: Uri::album("a"), start: None, shuffle: None });
        let Output::Resolve { ticket, .. } = out[0] else { panic!() };
        b.command(Command::Pause);
        b.give(Input::Context { ticket, answer: Some(songs(0..2)) });
        assert_eq!(b.deck.log, ["load s0 0 false"]);
    }

    fn start_of(out: &[Output]) -> u64 {
        out.iter().find_map(|o| if let Output::Resolve { ticket, .. } = o { Some(*ticket) } else { None }).unwrap()
    }

    fn page_of(out: &[Output]) -> (u64, String) {
        let page =
            |o: &Output| if let Output::Page { ticket, url } = o { Some((*ticket, url.to_string())) } else { None };
        out.iter().find_map(page).unwrap()
    }

    fn saved() -> Saved {
        Saved {
            context: Uri::playlist("p"),
            item: Uri::track("s3"),
            uid: "u3".into(),
            position_ms: 42_000,
            shuffle: Shuffle::Off,
        }
    }

    #[test]
    fn a_chosen_row_is_looked_for_on_the_later_pages() {
        let mut b = Bench::play(3, None);
        let start = Some(StartAt::Uid("u5".into()));
        let out = b.command(Command::PlayContext { uri: Uri::playlist("long"), start, shuffle: Some(Shuffle::On) });
        let first = Songs { more: vec!["two".into(), "three".into()], ..songs(0..2) };
        let out = b.give(Input::Context { ticket: start_of(&out), answer: Some(first) });
        assert_eq!(b.now(), "s0", "nothing changes until the song is found");
        let (ticket, url) = page_of(&out);
        assert_eq!(url, "two");
        // The page names the one behind it, which was already known.
        let page = Songs { more: vec!["three".into()], ..songs(2..4) };
        let (ticket, url) = page_of(&b.give(Input::Page { ticket, answer: Some(page) }));
        assert_eq!(url, "three");
        b.give(Input::Page { ticket, answer: Some(songs(4..7)) });
        assert_eq!((b.now(), b.core.queue.left()), ("s5".into(), 6));
        assert!(b.deck.state.playing);
    }

    #[test]
    fn a_chosen_row_that_is_gone_plays_nothing_else() {
        let mut b = Bench::play(3, None);
        let start = Some(StartAt::Uid("gone".into()));
        let out = b.command(Command::PlayContext { uri: Uri::playlist("q"), start, shuffle: None });
        let out = b.give(Input::Context { ticket: start_of(&out), answer: Some(songs(5..9)) });
        assert!(out.contains(&Output::Failed));
        assert_eq!((b.now(), b.deck.state.playing), ("s0".into(), true));
    }

    #[test]
    fn the_last_song_comes_back_at_its_place_when_its_row_is_gone() {
        let mut b = Bench::new();
        let out = b.give(Input::Restore(saved()));
        let first = Songs { more: vec!["two".into()], ..songs(5..7) };
        let out = b.give(Input::Context { ticket: start_of(&out), answer: Some(first) });
        b.give(Input::Page { ticket: page_of(&out).0, answer: None });
        assert_eq!(b.deck.log, ["load s3 42000 false"]);
    }

    #[test]
    fn a_context_whose_first_page_is_only_named_is_loaded() {
        let mut b = Bench::new();
        let out = b.command(Command::PlayContext { uri: Uri::artist("a"), start: None, shuffle: None });
        let named = Songs { more: vec!["one".into()], ..Songs::default() };
        let out = b.give(Input::Context { ticket: start_of(&out), answer: Some(named) });
        b.give(Input::Page { ticket: page_of(&out).0, answer: Some(songs(0..2)) });
        assert_eq!(b.now(), "s0");
    }

    #[test]
    fn without_a_network_the_last_song_is_kept_and_asked_for_later() {
        let mut b = Bench::new();
        let out = b.give(Input::Restore(saved()));
        let out = b.give(Input::Context { ticket: start_of(&out), answer: None });
        assert!(out.is_empty(), "no message and no second request at once: {out:?}");
        assert_eq!(b.core.saved(), Some(saved()));
        b.core.tick(b.core.wakes_at().unwrap(), &mut b.deck);
        let out = b.give(Input::Deck(DeckState::default()));
        b.give(Input::Context { ticket: start_of(&out), answer: Some(songs(0..5)) });
        assert_eq!(b.deck.log, ["load s3 42000 false"]);
    }

    #[test]
    fn names_that_could_not_be_loaded_are_asked_for_later() {
        let mut b = Bench::play(1, None);
        let asked = vec![Uri::track("s0")];
        let out = b.give(Input::Names { asked: asked.clone(), answer: None });
        assert!(!out.iter().any(|o| matches!(o, Output::Names(_))), "it waits first");
        assert!(b.core.report(0.0).unwrap().playing.is_some());
        b.core.tick(b.core.wakes_at().unwrap(), &mut b.deck);
        let state = b.deck.state();
        assert!(b.give(Input::Deck(state)).contains(&Output::Names(asked.clone())));
        b.give(Input::Names { asked, answer: Some(vec![named("s0")]) });
        let shown = b.core.report(9.0).unwrap().playing.unwrap();
        assert_eq!(&*shown.item.as_track().unwrap().name, "s0");
        assert_eq!(b.core.wakes_at(), None);
    }

    #[test]
    fn a_name_that_spotify_could_not_give_is_asked_for_again_but_not_for_ever() {
        let asked = |out: &[Output]| {
            let names = out.iter().filter_map(|o| if let Output::Names(n) = o { Some(n.clone()) } else { None });
            names.flatten().collect::<Vec<_>>()
        };
        let lost = |id: &str| {
            PlaylistItemContent::Track(Box::new(Track { uri: Uri::track(id), incomplete: true, ..Track::default() }))
        };
        let next = |b: &mut Bench| {
            b.core.tick(b.core.wakes_at().unwrap(), &mut b.deck);
            let state = b.deck.state();
            asked(&b.give(Input::Deck(state)))
        };
        let songs = |ids: &[&str]| ids.iter().map(|id| Uri::track(id)).collect::<Vec<_>>();
        let mut b = Bench::play(3, None);
        let out =
            b.give(Input::Names { asked: songs(&["s0", "s1", "s2"]), answer: Some(vec![named("s0"), lost("s1")]) });
        assert_eq!(asked(&out), [], "it waits first");
        assert!(b.core.name_or_blank(&Uri::track("s1")).as_track().is_some_and(|t| t.playable && !t.incomplete));
        // The third one is gone.
        assert_eq!(next(&mut b), songs(&["s1"]));
        b.give(Input::Names { asked: songs(&["s1"]), answer: Some(vec![named("s1")]) });
        assert_eq!(&*b.core.name_or_blank(&Uri::track("s1")).as_track().unwrap().name, "s1");
        assert_eq!(b.core.wakes_at(), None);
        // A name that is known does not go away.
        b.give(Input::Names { asked: songs(&["s1"]), answer: Some(vec![lost("s1")]) });
        assert_eq!(
            (&*b.core.name_or_blank(&Uri::track("s1")).as_track().unwrap().name, b.core.wakes_at()),
            ("s1", None)
        );

        let mut b = Bench::play(1, None);
        b.give(Input::Names { asked: songs(&["s0"]), answer: Some(vec![lost("s0")]) });
        let mut rounds = 0;
        while b.core.wakes_at().is_some() {
            rounds += 1;
            assert!(rounds < 20, "it asks without end");
            assert_eq!(next(&mut b), songs(&["s0"]));
            b.give(Input::Names { asked: songs(&["s0"]), answer: Some(vec![lost("s0")]) });
        }
        assert_eq!(rounds, usize::from(UNCLEAR_TRIES));
        b.core.asks_again();
        let state = b.deck.state();
        assert_eq!(asked(&b.give(Input::Deck(state))), songs(&["s0"]), "the connection is back");
    }

    #[test]
    fn a_page_that_fails_is_asked_for_again() {
        let mut b = Bench::new();
        let out = b.command(Command::PlayContext { uri: Uri::artist("a"), start: None, shuffle: None });
        let first = Songs { more: vec!["two".into(), "four".into()], ..songs(0..2) };
        let out = b.give(Input::Context { ticket: start_of(&out), answer: Some(first) });
        b.give(Input::Page { ticket: page_of(&out).0, answer: None });
        b.core.tick(b.core.wakes_at().unwrap(), &mut b.deck);
        let state = b.deck.state();
        let (ticket, url) = page_of(&b.give(Input::Deck(state)));
        assert_eq!(url, "two");
        let page = Songs { more: vec!["three".into()], ..songs(2..4) };
        let out = b.give(Input::Page { ticket, answer: Some(page) });
        assert_eq!(page_of(&out).1, "three", "a page that this one names comes before the others");
    }

    #[test]
    fn playing_again_while_a_context_loads_counts() {
        let mut b = Bench::new();
        let out = b.command(Command::PlayContext { uri: Uri::album("a"), start: None, shuffle: None });
        b.command(Command::Pause);
        b.command(Command::Resume);
        b.give(Input::Context { ticket: start_of(&out), answer: Some(songs(0..2)) });
        assert_eq!(b.deck.log, ["load s0 0 true"]);
    }

    #[test]
    fn a_mixed_playlist_gives_the_deck_the_transition_to_whatever_comes_next() {
        use gravify_model::{TransitionOverlap, TransitionPreset, TransitionPresetData};
        let mut b = Bench::new();
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 170_000,
                start_b_ms: 5_000,
                duration_ms: 12_000,
                track_a_uri: Uri::track("s0").as_str().into(),
                track_b_uri: Uri::track("s1").as_str().into(),
                ..Default::default()
            }),
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleFade, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        let mut mixed = songs(0..3);
        mixed.mixed = true;
        mixed.transitions.insert((Uri::track("s0"), Uri::track("s1")), recipe.clone());

        let out = b.command(Command::PlayContext { uri: Uri::playlist("mix"), start: None, shuffle: None });
        b.give(Input::Context { ticket: start_of(&out), answer: Some(mixed) });
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));

        // Shuffled, or with a song out of the queue between them, another one comes next. It gets what is told about it,
        // and not what was meant for the pair.
        let told = |b: &mut Bench, next: &Uri| {
            let mut other = recipe.clone();
            other.overlap.as_mut().unwrap().track_b_uri = next.as_str().into();
            let transitions =
                [(next.clone(), other), (Uri::track("s1"), recipe.clone())].map(|(to, r)| ((Uri::track("s0"), to), r));
            let playlist = Uri::playlist("mix");
            b.give(Input::UpdateMix { playlist, mixed: true, transitions: transitions.into() });
            b.deck.transition.as_ref().and_then(|t| t.overlap.as_ref()).map(|o| o.track_b_uri.to_string())
        };
        b.command(Command::SetShuffle(Shuffle::On));
        let next = b.core.queue.later().next().unwrap().uri.clone();
        assert_eq!(told(&mut b, &next).as_deref(), Some(next.as_str()));
        b.command(Command::SetShuffle(Shuffle::Off));
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));
        let queued = Uri::track("queued");
        b.command(Command::AddToQueue([queued.clone()].into()));
        assert_eq!(b.deck.transition, None);
        assert_eq!(told(&mut b, &queued).as_deref(), Some(queued.as_str()));
        b.command(Command::Next);
        b.command(Command::PlayContext { uri: Uri::playlist("mix"), start: None, shuffle: None });
        let mut again = songs(0..3);
        again.mixed = true;
        again.transitions.insert((Uri::track("s0"), Uri::track("s1")), recipe.clone());
        let ticket = b.core.wanted.as_ref().unwrap().ticket;
        b.give(Input::Context { ticket, answer: Some(again) });
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));

        // One pair is told by itself, and not for another list.
        let one = |list: &str, recipe: Option<&TransitionRecipe>| Input::NextTransition {
            playlist: Uri::playlist(list),
            pair: (Uri::track("s0"), Uri::track("s1")),
            recipe: recipe.cloned().map(Box::new),
        };
        b.give(one("other", None));
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));
        b.give(one("mix", None));
        assert_eq!(b.deck.transition, None);
        b.give(one("mix", Some(&recipe)));
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));

        // Repeated, the song begins again after its end, also in a list that has it twice in a row.
        let itself = [((Uri::track("s0"), Uri::track("s0")), recipe.clone())];
        b.command(Command::SetRepeat(Repeat::Track));
        assert_eq!(b.deck.next, Some(Uri::track("s0")));
        let transitions = itself.into_iter().chain([((Uri::track("s0"), Uri::track("s1")), recipe.clone())]);
        b.give(Input::UpdateMix { playlist: Uri::playlist("mix"), mixed: true, transitions: transitions.collect() });
        assert_eq!(b.deck.transition, None);
        b.command(Command::SetRepeat(Repeat::Off));
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));

        // Turning automix setting OFF clears it immediately.
        let mut opts = Options::default();
        opts.playback.automix = false;
        b.give(Input::Options(opts));
        assert_eq!(b.deck.transition, None);

        // Re-enabling automix restores it; advancing to s1 -> s2 (no recipe) clears it.
        let mut opts = Options::default();
        opts.playback.automix = true;
        b.give(Input::Options(opts));
        assert_eq!(b.deck.transition.as_ref(), Some(&recipe));
        b.command(Command::Next);
        assert_eq!(b.deck.transition, None);
    }

    #[test]
    fn key_tempo_input_reaches_the_deck() {
        use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
        let mut b = Bench::new();
        let mut store = KeyTempoStore::default();
        store.set_song("spotify:track:s0", KeyTempoSetting { semitones: -3, cents: 10, tempo: 0.9, vinyl: false });
        b.give(Input::KeyTempo { enabled: true, store: Box::new(store.clone()) });
        assert_eq!(b.deck.key_tempo, Some((true, store.clone())));
        b.give(Input::KeyTempo { enabled: false, store: Box::new(store.clone()) });
        assert_eq!(b.deck.key_tempo, Some((false, store)));
    }

    #[test]
    fn update_mix_reaches_playing_playlist_from_next_song_without_restart_or_skip() {
        use gravify_model::{TransitionOverlap, TransitionPreset, TransitionPresetData};
        let mut b = Bench::new();
        let playlist = Uri::playlist("live-mix");
        let out = b.command(Command::PlayContext { uri: playlist.clone(), start: None, shuffle: None });
        // Starts unmixed.
        b.give(Input::Context { ticket: start_of(&out), answer: Some(songs(0..3)) });
        assert_eq!(b.deck.transition, None);
        b.deck.log.clear();

        // Mix turned ON + transition saved while s0 is playing: takes effect immediately for s0 -> s1, no reload/skip.
        let fade = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 175_000,
                start_b_ms: 2_000,
                duration_ms: 10_000,
                track_a_uri: Uri::track("s0").as_str().into(),
                track_b_uri: Uri::track("s1").as_str().into(),
                ..Default::default()
            }),
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleFade, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        let mut map = HashMap::new();
        map.insert((Uri::track("s0"), Uri::track("s1")), fade.clone());
        b.give(Input::UpdateMix { playlist: playlist.clone(), mixed: true, transitions: map });
        assert_eq!(b.deck.transition.as_ref(), Some(&fade));
        assert!(b.deck.log.is_empty(), "must not restart or seek playing song: {:?}", b.deck.log);

        // Saving a different transition updates the upcoming blend in place without restarting.
        let rise = TransitionRecipe {
            preset: Some(TransitionPresetData { id: TransitionPreset::BassSwap, ..Default::default() }),
            ..fade.clone()
        };
        let mut map2 = HashMap::new();
        map2.insert((Uri::track("s0"), Uri::track("s1")), rise.clone());
        b.give(Input::UpdateMix { playlist: playlist.clone(), mixed: true, transitions: map2 });
        assert_eq!(b.deck.transition.as_ref(), Some(&rise));
        assert!(b.deck.log.is_empty());

        // Turning Mix OFF clears the transition for the next song without restarting.
        b.give(Input::UpdateMix { playlist: playlist.clone(), mixed: false, transitions: HashMap::new() });
        assert_eq!(b.deck.transition, None);
        assert!(b.deck.log.is_empty());

        // Updates for another playlist are ignored.
        let mut other = HashMap::new();
        other.insert((Uri::track("s0"), Uri::track("s1")), fade);
        b.give(Input::UpdateMix { playlist: Uri::playlist("other"), mixed: true, transitions: other });
        assert_eq!(b.deck.transition, None);
    }
}
