//! What two gravify in the same Jam tell each other: the host's key and tempo, the exact place in the song, and its local
//! files. Only with the switch on. Behaviour: `docs/spec/jam-together.md` §7 to §9.
//!
//! This part decides and does nothing to the player itself: [`Act`]s come out.

mod copies;
mod gives;
mod steer;
mod vet;
mod wire;

use crate::core::{Core, Foreign};
use crate::deck::DeckState;
use crate::engine::Waker;
pub use copies::{Copies, CopyShelf};
use gives::{Gives, Queues};
use gravify_model::jam::Session;
use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
use gravify_model::{local, Uri, UriKind};
use gravify_state::jam::{Together as Shown, TogetherLink};
use gravify_together::{Channel, Event, Identity, Meeting, Role, Way};
use std::sync::Arc;
use std::time::Duration;
use steer::{Do, Steer};
pub use vet::harmless;
use wire::Plays;

/// Makes a way to other PCs and the place where they meet. Called inside tokio, for each channel once.
pub type Open = Arc<dyn Fn() -> (Arc<dyn Way>, Arc<dyn Meeting>) + Send + Sync>;

/// Seconds between two looks at the place.
const LOOK: f64 = 0.5;
/// So often the host repeats itself.
const AGAIN: f64 = 10.;
/// The place is told again when it is so many milliseconds away from what was said.
const OFF_MS: f64 = 30.;
/// What the host said counts for the place as long as this.
const FRESH: f64 = 30.;
/// The host is further away than that from where it would be: it has jumped.
const JUMPED_MS: f64 = 500.;
/// When the host has been in our next song for so long, we go on too.
const WAITS_MS: f64 = 1500.;
/// The host has played its file for so long and we have another song: nobody told us of it.
const UNTOLD_MS: f64 = 3000.;
/// In front of the end nothing new begins.
const END_MS: f64 = 15_000.;

pub struct Setup {
    pub open: Open,
    /// How long the host's key and tempo stay after the channel broke.
    pub stays: Duration,
    pub copies: Arc<Copies>,
}

impl Setup {
    pub fn new(open: Open, copies: Arc<Copies>) -> Self {
        Self { open, stays: Duration::from_secs(10), copies }
    }
}

/// What has to be done to our player.
#[derive(Debug, PartialEq)]
pub enum Act {
    /// The host's key and tempo, or our own again.
    Tune(Option<Box<Foreign>>),
    /// The song runs at this times its speed. Nobody is told.
    Nudge(f32),
    Seek(u64),
    /// To the next song, which starts at this place.
    GoOn(u64),
    /// This song comes in between, from this place on, and after it once more what played when that is the next one.
    StandIn(Uri, u64, bool),
    Tell(Shown),
}

/// What of a session decides about the channel.
#[derive(Clone, PartialEq)]
struct About {
    session: gravify_model::jam::Text,
    token: gravify_model::jam::Token,
    host: gravify_model::jam::Text,
    me: gravify_model::jam::Text,
    hosts: bool,
}

impl About {
    fn of(s: &Session) -> Option<Self> {
        // In one place there is only one player.
        let (token, me) = (s.token.clone()?, s.members.iter().find(|m| m.current)?);
        let fits = s.active && s.remote && !s.owner.is_empty() && (s.host == (me.id == s.owner));
        fits.then(|| Self { session: s.id.clone(), token, host: s.owner.clone(), me: me.id.clone(), hosts: s.host })
    }
}

struct Line {
    about: About,
    channel: Arc<Channel>,
    side: Side,
}

enum Side {
    Host(Hosting),
    Guest(Box<Visiting>),
}

struct Hosting {
    gives: Arc<Gives>,
    guests: usize,
    last: Option<(Plays, f64)>,
    /// Songs whose files were offered.
    files: Vec<Uri>,
    /// The first of them plays.
    plays: bool,
}

#[derive(Default)]
struct Visiting {
    here: bool,
    gone_at: f64,
    plays: Option<Plays>,
    heard_at: f64,
    /// The host's settings for the songs that it has named, the last ones included.
    store: KeyTempoStore,
    steer: Steer,
    /// The song of our player, and whether it could be heard, when it was looked at last.
    seen: Option<(u64, bool)>,
    looked: f64,
    foreign: Option<Foreign>,
    /// The last start at the host that we were part of. Once is enough: whoever is at the end of a song a little sooner is in
    /// the next one already, and Spotify may want it otherwise.
    joined: Option<u32>,
}

pub struct Together {
    setup: Setup,
    tokio: tokio::runtime::Handle,
    waker: Waker,
    on: bool,
    jam: Option<Arc<Session>>,
    line: Option<Line>,
    /// Counts the channels, so that the last words of an old one are not taken for those of the new one.
    number: u64,
    trouble: Option<TogetherLink>,
    shown: Shown,
}

impl Together {
    pub fn new(setup: Setup, tokio: tokio::runtime::Handle, waker: Waker) -> Self {
        let (on, jam, line, number, trouble, shown) = Default::default();
        Self { setup, tokio, waker, on, jam, line, number, trouble, shown }
    }

    /// The switch.
    pub fn allow(&mut self, on: bool) {
        self.on = on;
        self.settle();
    }

    pub fn jam(&mut self, jam: Option<Arc<Session>>) {
        self.jam = jam;
        self.settle();
    }

    /// Opens and closes the channel, whatever the switch and the Jam ask for.
    fn settle(&mut self) {
        let about = self.jam.as_deref().filter(|_| self.on).and_then(About::of);
        if self.line.as_ref().map(|l| &l.about) != about.as_ref() {
            self.trouble = None;
            if let Some(line) = self.line.take() {
                gravify_log::note!("together", "the channel is closed");
                line.channel.leave();
            }
            if let Some(about) = about {
                self.line = Some(self.open(about));
            }
        }
        if let (Some(line), Some(jam)) = (&self.line, &self.jam) {
            line.channel.members(jam.members.iter().map(|m| m.id.to_string()));
        }
    }

    fn open(&mut self, about: About) -> Line {
        gravify_log::note!("together", "looks for {}", if about.hosts { "guests" } else { "the host" });
        self.number += 1;
        let _inside = self.tokio.enter();
        let (way, meeting) = (self.setup.open)();
        let gives = Arc::new(Gives::new(self.setup.copies.own()));
        let (role, side) = if about.hosts {
            (Role::Host { identity: Identity::random() }, Side::Host(Hosting::new(gives.clone())))
        } else {
            (Role::Guest { host: about.host.to_string() }, Side::Guest(Box::default()))
        };
        let (channel, mut events) = Channel::open(about.token.value(), &about.me, role, way, meeting);
        let (number, waker, channel) = (self.number, self.waker.clone(), Arc::new(channel));
        let shared = Arc::downgrade(&channel);
        if !about.hosts {
            self.tokio.spawn(self.setup.copies.clone().follow(number, events, shared, waker));
            return Line { about, channel, side };
        }
        self.tokio.spawn(async move {
            let mut queues = Queues::default();
            while let Some(event) = events.recv().await {
                match &event {
                    Event::Guest { peer, .. } => queues.add(&gives, shared.clone(), *peer),
                    Event::GuestGone(peer) => queues.remove(*peer),
                    Event::Wish { peer, kind: wire::ASKS, body } => {
                        queues.ask(*peer, body);
                        continue;
                    }
                    _ => {}
                }
                waker.together(number, event);
            }
        });
        Line { about, channel, side }
    }

    /// The PC woke up, or has a network again.
    pub fn woke(&self) {
        if let Some(line) = &self.line {
            line.channel.woke();
        }
    }

    /// The channel, to be closed before the program ends.
    pub fn end(&mut self) -> Option<Arc<Channel>> {
        let line = self.line.take()?;
        line.channel.leave();
        Some(line.channel)
    }

    /// Nothing of the host's files stays here.
    pub fn forget_files(&self) {
        self.setup.copies.clear();
    }

    /// Somebody who is allowed to has moved our player.
    pub fn moved(&mut self, now: f64) {
        if let Some(Side::Guest(guest)) = self.line.as_mut().map(|l| &mut l.side) {
            guest.seen = None;
            guest.looked = now;
        }
    }

    /// Where the host is in this song, if that is known better than Spotify can say it.
    pub fn place(&self, song: &Uri, now: f64) -> Option<u64> {
        let line = self.line.as_ref()?;
        let Side::Guest(guest) = &line.side else { return None };
        let plays = guest.plays(now).filter(|p| p.songs.first().is_some_and(|(s, _)| local::same(s, song)))?;
        Some(place(plays, line.channel.host_time()?.0)? as u64)
    }

    pub fn event(&mut self, number: u64, event: Event, now: f64) {
        let Some(line) = self.line.as_mut().filter(|_| number == self.number) else { return };
        match (&mut line.side, event) {
            (Side::Host(host), Event::Guest { .. }) => {
                host.guests += 1;
                gravify_log::note!("together", "a guest is there, {} now", host.guests);
            }
            (Side::Host(host), Event::GuestGone(_)) => host.guests = host.guests.saturating_sub(1),
            (Side::Guest(guest), Event::Host) => {
                gravify_log::note!("together", "the host is there");
                guest.here = true;
                self.trouble = None;
            }
            (Side::Guest(guest), Event::HostGone) => {
                gravify_log::note!("together", "the host is gone");
                (guest.here, guest.gone_at, guest.plays) = (false, now, None);
            }
            (Side::Guest(_), Event::TwoHosts) => {
                gravify_log::note!("together", "two say that they are the host, so none is believed");
                self.trouble = Some(TogetherLink::TwoHosts);
            }
            (Side::Guest(_), Event::OtherVersion) => self.trouble = Some(TogetherLink::OtherVersion),
            (Side::Guest(guest), Event::State { kind: wire::PLAYS, body }) => {
                if let Some(plays) = Plays::read(&body) {
                    guest.hear(plays, now);
                }
            }
            _ => {}
        }
    }

    /// When [`Self::look`] has something to do. Seconds, as all times here.
    pub fn due(&self) -> Option<f64> {
        let line = self.line.as_ref()?;
        match &line.side {
            Side::Host(host) => host.last.as_ref().filter(|_| host.guests > 0).map(|(plays, at)| {
                // While it can be heard the place is looked at.
                at + if plays.audible { LOOK } else { AGAIN }
            }),
            Side::Guest(guest) if guest.plays.is_some() => Some(guest.looked + LOOK),
            Side::Guest(guest) => guest.foreign.as_ref().map(|_| guest.gone_at + self.setup.stays.as_secs_f64()),
        }
    }

    /// There is no channel, and nothing of one is left in our player.
    pub fn is_idle(&self, core: &Core) -> bool {
        self.line.is_none() && self.shown == Shown::default() && core.foreign().is_none() && core.nudge() == 1.
    }

    /// `elsewhere`: another device of ours plays. `state` is fresh.
    pub fn look(&mut self, now: f64, core: &Core, state: &DeckState, elsewhere: bool) -> Vec<Act> {
        let _inside = self.tokio.enter();
        let mut acts = Vec::new();
        let stays = self.setup.stays.as_secs_f64();
        let mut shown = Shown::default();
        let copies = &self.setup.copies;
        copies.rest(elsewhere);
        if let Some(line) = &mut self.line {
            match &mut line.side {
                Side::Host(host) => {
                    shown.link = TogetherLink::Guests(host.guests);
                    host.say(now, core, state, elsewhere, &line.channel);
                    host.offer(core, elsewhere, &line.channel);
                }
                Side::Guest(guest) => {
                    shown.link = if guest.here { TogetherLink::Host } else { TogetherLink::Looking };
                    guest.follow(now, core, state, stays, (&line.channel, copies), &mut acts);
                    shown.tune = guest.foreign.as_ref().and_then(|f| f.tunes.clone());
                    let theirs = guest.plays(now).filter(|p| p.audible && !elsewhere).and_then(|p| p.songs.first());
                    let here = |song: &Uri| {
                        core.is_audible() && core.queue.current().is_some_and(|ours| local::same(&ours.uri, song))
                    };
                    shown.file = theirs.filter(|(song, _)| !here(song)).and_then(|(song, _)| copies.lacks(song));
                }
            }
        } else if core.foreign().is_some() {
            acts.extend([Act::Nudge(1.), Act::Tune(None)]);
        } else if core.nudge() != 1. {
            acts.push(Act::Nudge(1.));
        }
        if let Some(trouble) = &self.trouble {
            shown.link = trouble.clone();
        }
        if shown != self.shown {
            self.shown = shown.clone();
            acts.push(Act::Tell(shown));
        }
        acts
    }
}

/// Only these have a tempo of their own that the channel knows.
fn steady(song: &Uri) -> bool {
    KeyTempoStore::applies_to(song)
}

/// Where the host is when its clock says `clock`, in milliseconds of the song.
fn place(plays: &Plays, clock: u64) -> Option<f64> {
    let since_ms = (i128::from(clock) - i128::from(plays.clock)) as f64 / 1000.;
    // The clock of the other side is as good as its word. Nothing was said about a time so far away.
    let known = (-5000. ..FRESH * 1000. + 5000.).contains(&since_ms);
    let song = plays.songs.first().filter(|(song, _)| known && steady(song))?;
    let speed = if !plays.audible {
        0.
    } else if plays.tuned {
        f64::from(song.1.tempo)
    } else {
        1.
    };
    Some((f64::from(plays.position_ms) + since_ms * speed).max(0.))
}

impl Hosting {
    fn new(gives: Arc<Gives>) -> Self {
        Self { gives, guests: 0, last: None, files: Vec::new(), plays: false }
    }

    fn say(&mut self, now: f64, core: &Core, state: &DeckState, elsewhere: bool, channel: &Channel) {
        let (tuned, store) = core.own_tunes();
        let clock = channel.time();
        let queue = &core.queue;
        let songs = queue.current().into_iter().chain(queue.queued()).chain(queue.later());
        let songs = songs.filter(|_| !elsewhere).take(wire::SONGS).map(|i| (i.uri.clone(), store.effective(&i.uri)));
        let plays = Plays {
            start: state.starts as u32,
            audible: !elsewhere && core.is_audible(),
            tuned: tuned && !elsewhere,
            crossfade_ms: core.crossfade_ms().min(u32::from(u16::MAX)) as u16,
            position_ms: state.position_ms.min(u64::from(u32::MAX)) as u32,
            clock,
            all: store.all,
            songs: songs.collect(),
        };
        if let Some((last, at)) = &self.last {
            let same = Plays { position_ms: last.position_ms, clock: last.clock, ..plays.clone() } == *last;
            let near = place(last, clock).is_none_or(|was| (was - f64::from(plays.position_ms)).abs() < OFF_MS);
            if same && near && now - at < AGAIN {
                return;
            }
        }
        channel.state(wire::PLAYS, &plays.write());
        self.last = Some((plays, now));
    }
}

impl Hosting {
    /// Tells the guests which local files they can have.
    fn offer(&mut self, core: &Core, elsewhere: bool, channel: &Arc<Channel>) {
        let queue = &core.queue;
        // Without a guest no file is read, and who comes next finds no old list.
        let songs = [queue.current().cloned(), queue.coming()].into_iter().flatten();
        let local = songs.filter(|i| self.guests > 0 && !elsewhere && i.uri.kind() == UriKind::Local);
        let mut files: Vec<Uri> = local.map(|i| i.uri).collect();
        files.dedup();
        let plays = files.first().is_some_and(|f| queue.current().is_some_and(|c| c.uri == *f));
        if (&files, plays) != (&self.files, self.plays) {
            (self.files, self.plays) = (files.clone(), plays);
            self.gives.offer(files, plays, Arc::downgrade(channel));
        }
    }
}

impl Visiting {
    fn plays(&self, now: f64) -> Option<&Plays> {
        self.plays.as_ref().filter(|_| now - self.heard_at <= FRESH)
    }

    fn hear(&mut self, plays: Plays, now: f64) {
        if let Some(before) = self.plays.as_ref().filter(|b| b.start == plays.start && b.audible && plays.audible) {
            let was = place(before, plays.clock);
            if was.is_some_and(|was| (was - f64::from(plays.position_ms)).abs() > JUMPED_MS) {
                // It is followed at once.
                self.steer.hurry();
            }
        }
        if plays.all != self.store.all {
            self.store.set_all(plays.all, None);
        }
        for (song, setting) in plays.songs.iter().filter(|(song, _)| steady(song)) {
            // The same song may be spelled in two ways.
            for song in [song, &*local::respelled(song)] {
                if self.store.of(song.as_str()) != *setting {
                    self.store.set_song(song.as_str(), *setting);
                }
            }
        }
        (self.plays, self.heard_at) = (Some(plays), now);
    }

    fn follow(
        &mut self,
        now: f64,
        core: &Core,
        state: &DeckState,
        stays: f64,
        with: (&Channel, &Copies),
        acts: &mut Vec<Act>,
    ) {
        let heard = self.plays.as_ref().map(|plays| Foreign {
            tunes: plays.tuned.then(|| match &self.foreign {
                Some(Foreign { tunes: Some(old), .. }) if **old == self.store => old.clone(),
                _ => Arc::new(self.store.clone()),
            }),
            crossfade_ms: plays.crossfade_ms.into(),
        });
        let foreign = heard.or_else(|| self.foreign.take_if(|_| now - self.gone_at < stays));
        if foreign.as_ref() != core.foreign() {
            acts.push(Act::Tune(foreign.clone().map(Box::new)));
        }
        self.foreign = foreign;
        let seen = Some((state.starts, core.is_audible()));
        if self.seen != seen {
            self.seen = seen;
            self.steer.disturbed(now);
        }
        if now - self.looked >= LOOK || self.steer.hurries() {
            self.looked = now;
            self.compare(now, core, state, with, acts);
        }
        if self.steer.speed() != core.nudge() {
            acts.push(Act::Nudge(self.steer.speed()));
        }
    }

    /// Looks how far our player is from the host.
    fn compare(
        &mut self,
        now: f64,
        core: &Core,
        state: &DeckState,
        (channel, copies): (&Channel, &Copies),
        acts: &mut Vec<Act>,
    ) {
        // A song that is still on its way here is passed by like one that plays.
        let waits = state.loading && core.queue.current().is_some_and(|i| i.uri.kind() == UriKind::Local);
        let apart = || {
            let plays = self.plays(now).filter(|p| p.audible && (waits || core.is_audible()))?;
            let (clock, error) = channel.host_time()?;
            let (ours, theirs) = (&core.queue.current()?.uri, &plays.songs.first()?.0);
            Some((ours, theirs, place(plays, clock)?, error as f64 / 1000.))
        };
        let Some((ours, theirs, place, error)) = apart() else { return self.steer.rest() };
        let (here, whole) = (state.position_ms as f64, state.duration_ms as f64);
        let setting = core.tune_of(ours);
        let left = (whole - here) / f64::from(setting.tempo);
        let next = core.queue.coming();
        let is_next = next.as_ref().is_some_and(|next| local::same(&next.uri, theirs));
        if !local::same(ours, theirs) {
            let plays = self.plays.as_ref().filter(|p| self.joined != Some(p.start));
            if is_next && place >= WAITS_MS && (waits || left > WAITS_MS) {
                gravify_log::note!("together", "the host is in the next song, so we go on");
                acts.push(Act::GoOn(place as u64));
            } else if let Some(plays) = plays.filter(|_| !is_next && place >= UNTOLD_MS && copies.is_ready(theirs)) {
                gravify_log::note!("together", "the host plays a file that Spotify does not tell of");
                let then = plays.songs.get(1).is_some_and(|(song, _)| local::same(song, ours));
                acts.push(Act::StandIn(theirs.clone(), place as u64, then));
                self.joined = Some(plays.start);
            }
            return self.steer.rest();
        }
        self.joined = self.plays.as_ref().map(|p| p.start);
        if waits {
            return self.steer.rest();
        }
        // The same song twice in a row: one is at its end and the other has begun again. And nobody is behind the end.
        if is_next && (here - place).abs() > whole / 2. || whole > 0. && place > whole - 1000. {
            return self.steer.rest();
        }
        if left < END_MS && self.steer.speed() == 1. && (here - place).abs() < JUMPED_MS {
            return;
        }
        let stretches = !setting.is_neutral() && !setting.vinyl;
        match self.steer.look(now, here - place, error, stretches) {
            Do::Jump(ahead) => {
                gravify_log::note!("together", "jumps to the host, {:.0} ms away", here - place);
                acts.push(Act::Seek((place + ahead) as u64));
            }
            Do::Speed(_) | Do::Nothing => {}
        }
    }
}

/// The setting that lets a song run a little faster or slower. With a changed sound the key stays. A song that is played as
/// it is, is only turned faster like a record: that costs nothing, and nobody hears a twentieth of a semitone.
pub(crate) fn nudged(s: KeyTempoSetting, by: f32) -> KeyTempoSetting {
    KeyTempoSetting { tempo: s.tempo * by, vinyl: s.vinyl || s.is_neutral(), ..s }.clamped()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_that_names_songs_without_end_fills_no_memory() {
        let setting = KeyTempoSetting { semitones: 2, ..KeyTempoSetting::NEUTRAL };
        let mut guest = Visiting::default();
        for start in 0..2000u32 {
            let songs = (0..wire::SONGS).map(|i| (Uri::track(&format!("{start}x{i}")), setting)).collect();
            let plays = Plays {
                start,
                audible: true,
                tuned: true,
                crossfade_ms: 0,
                position_ms: 0,
                clock: 0,
                all: KeyTempoSetting::NEUTRAL,
                songs,
            };
            guest.hear(Plays::read(&plays.write()).unwrap(), f64::from(start));
        }
        let kept = (0..2000).flat_map(|s| (0..wire::SONGS).map(move |i| format!("spotify:track:{s}x{i}")));
        let kept = kept.filter(|song| guest.store.has_override(song)).count();
        assert_eq!(kept, gravify_model::key_tempo::KEY_TEMPO_LIMIT);
        assert_eq!(guest.store.of("spotify:track:1999x0"), setting, "the newest ones count");
    }
}
