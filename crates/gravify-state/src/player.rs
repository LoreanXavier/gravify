//! What is playing, as the interface sees it. Behavior: `docs/spec/now-playing-bar.md` section 4 and 5.6.

use crate::panels::PlayingKind;
use gravify_model::{PlaylistItemContent, Uri};
use std::sync::Arc;

/// How long a change made here is shown before the player has confirmed it.
const TRUST: f64 = 2.0;
/// How long a list that was asked for may take until it plays.
const START: f64 = 30.0;

/// A value the user can change. The change shows at once, and an answer that is older than the change cannot undo it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Eager<T> {
    confirmed: T,
    wanted: Option<(T, f64)>,
}

impl<T: PartialEq + Copy> Eager<T> {
    pub fn new(value: T) -> Self {
        Self { confirmed: value, wanted: None }
    }

    pub fn get(&self) -> T {
        self.wanted.map_or(self.confirmed, |(v, _)| v)
    }

    pub fn want(&mut self, value: T, now: f64) {
        self.wanted = Some((value, now + TRUST));
    }

    /// The player reports `value`.
    pub fn confirm(&mut self, value: T, now: f64) {
        self.confirmed = value;
        if self.wanted.is_some_and(|(v, until)| v == value || now >= until) {
            self.wanted = None;
        }
    }

    pub fn is_confirmed(&self) -> bool {
        self.wanted.is_none()
    }

    pub(crate) fn revert(&mut self) {
        self.wanted = None;
    }

    pub(crate) fn expire(&mut self, now: f64) {
        if self.wanted.is_some_and(|(_, until)| !now.is_finite() || now >= until) {
            self.wanted = None;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shuffle {
    #[default]
    Off,
    On,
    Smart,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    Context,
    Track,
}

/// What may be done with the current item. Everything is refused while nothing is loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    pub resume: bool,
    pub pause: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
    pub shuffle: bool,
    pub smart_shuffle: bool,
    pub repeat_context: bool,
    pub repeat_track: bool,
    pub speed: bool,
    pub queue: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub item: PlaylistItemContent,
    /// Tells two copies of a song in one list apart.
    pub uid: Arc<str>,
    pub kind: PlayingKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub uri: Uri,
    pub name: Arc<str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Clock {
    position_ms: f64,
    at: f64,
}

/// One report of the player.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub playing: Option<Arc<Playing>>,
    pub context: Option<Context>,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub speed: f32,
    /// `None` when the device has a fixed volume.
    pub volume: Option<f32>,
    pub shuffle: Shuffle,
    pub repeat: Repeat,
    pub allowed: Allowed,
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub queue: crate::Queue,
    /// Set when the upcoming list includes more than one kind of item.
    pub mixed_queue: bool,
    pub devices: Arc<[crate::Device]>,
    pub playing: Option<Arc<Playing>>,
    pub context: Option<Context>,
    pub is_playing: Eager<bool>,
    pub is_buffering: bool,
    pub duration_ms: u64,
    pub speed: Eager<f32>,
    pub volume: Eager<Option<f32>>,
    pub shuffle: Eager<Shuffle>,
    pub repeat: Eager<Repeat>,
    pub allowed: Allowed,
    clock: Clock,
    seek: Option<(f64, Clock)>,
    unmute_to: Option<f32>,
    /// See [`Self::starting`]. With the time at which nobody waits for it any more.
    starting: Option<(Uri, f64)>,
}

/// What changed with a report, for the panels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub item: bool,
    pub context: bool,
}

impl Player {
    pub fn report(&mut self, r: Report, now: f64) -> Changes {
        let uri = |p: &Option<Arc<Playing>>| p.as_ref().map(|p| p.item.uri().clone());
        let same_copy = match (&self.playing, &r.playing) {
            (Some(a), Some(b)) => a.uid == b.uid && a.item.uri() == b.item.uri(),
            (None, None) => true,
            _ => false,
        };
        let changes = Changes {
            item: uri(&self.playing) != uri(&r.playing)
                || self.playing.as_ref().map(|i| i.kind) != r.playing.as_ref().map(|i| i.kind),
            context: self.context.as_ref().map(|c| &c.uri) != r.context.as_ref().map(|c| &c.uri),
        };
        let reported = r.position_ms as f64;
        let expected = self.position_ms(now) as f64;
        // A report from before the seek would make the knob jump back.
        self.seek = self.seek.filter(|(until, _)| same_copy && now < *until && (reported - expected).abs() > 1500.0);
        let told = Clock { position_ms: reported, at: now };
        match &mut self.seek {
            // It may be the last one for a while, so it counts as soon as the seek is no longer trusted.
            Some((_, before)) => *before = told,
            None => self.clock = told,
        }
        self.playing = r.playing;
        self.context = r.context;
        self.is_playing.confirm(r.is_playing, now);
        self.is_buffering = r.is_buffering;
        self.duration_ms = r.duration_ms;
        let speed = if r.speed.is_finite() && r.speed > 0.0 { r.speed.clamp(0.1, 10.0) } else { 1.0 };
        self.speed.confirm(speed, now);
        let volume = r.volume.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        if volume.is_none() {
            self.volume = Eager::new(None);
        } else {
            self.volume.confirm(volume, now);
        }
        if changes.context {
            // It was meant for the list before this one.
            self.shuffle.revert();
            self.starting = None;
        }
        self.shuffle.confirm(r.shuffle, now);
        self.repeat.confirm(r.repeat, now);
        self.allowed = r.allowed;
        // A media switch can arrive before the host refreshes the previous item's controls.
        if let Some(item) = &self.playing {
            if item.kind == PlayingKind::Ad {
                self.allowed.next = false;
                self.allowed.previous = false;
                self.allowed.seek = false;
                self.allowed.shuffle = false;
                self.allowed.repeat_context = false;
                self.allowed.repeat_track = false;
            } else if matches!(&item.item, PlaylistItemContent::Track(track) if !track.playable) {
                self.allowed.resume = false;
                self.allowed.seek = false;
            }
        }
        changes
    }

    pub(crate) fn revert_optimistic(&mut self) {
        self.is_playing.revert();
        self.speed.revert();
        self.volume.revert();
        self.shuffle.revert();
        self.repeat.revert();
        self.starting = None;
        if let Some((_, prev)) = self.seek.take() {
            self.clock = prev;
        }
    }

    pub(crate) fn expire(&mut self, now: f64) {
        self.is_playing.expire(now);
        self.speed.expire(now);
        self.volume.expire(now);
        self.shuffle.expire(now);
        self.repeat.expire(now);
        if let Some((until, prev)) = self.seek {
            if !now.is_finite() || now >= until {
                self.seek = None;
                self.clock = prev;
            }
        }
    }

    pub fn has_context(&self) -> bool {
        self.playing.is_some()
    }

    fn is_running(&self) -> bool {
        self.is_playing.get() && !self.is_buffering
    }

    pub fn position_ms(&self, now: f64) -> u64 {
        let mut at = self.clock.position_ms;
        if self.is_running() {
            at += (now - self.clock.at).max(0.0) * 1000.0 * f64::from(self.speed.get());
        }
        at.clamp(0.0, self.duration_ms as f64) as u64
    }

    /// When the shown second changes next, so that the window sleeps until then.
    pub fn next_second(&self, now: f64) -> Option<f64> {
        let speed = f64::from(self.speed.get());
        if !now.is_finite() || !self.is_running() || self.position_ms(now) >= self.duration_ms || speed <= 0.0 {
            return None;
        }
        let left = 1000.0 - (self.clock.position_ms + (now - self.clock.at).max(0.0) * 1000.0 * speed) % 1000.0;
        Some(now + left / 1000.0 / speed)
    }

    fn hold_clock(&mut self, now: f64) {
        self.clock = Clock { position_ms: self.position_ms(now) as f64, at: now };
    }

    /// A new speed applies only to the time after the key was pressed.
    pub(crate) fn set_speed(&mut self, speed: f32, now: f64) -> Option<Command> {
        if !self.allowed.speed || !(0.5..=3.5).contains(&speed) {
            return None;
        }
        self.hold_clock(now);
        self.speed.want(speed, now);
        Some(Command::SetSpeed(speed))
    }

    pub fn toggle_play(&mut self, now: f64) -> Option<Command> {
        let playing = self.is_playing.get();
        let allowed = if playing { self.allowed.pause } else { self.allowed.resume };
        if !self.has_context() || !allowed {
            return None;
        }
        self.hold_clock(now);
        self.is_playing.want(!playing, now);
        Some(if playing { Command::Pause } else { Command::Resume })
    }

    pub fn can_go_back(&self) -> bool {
        self.has_context() && (self.allowed.previous || self.allowed.seek)
    }

    pub fn seek_to(&mut self, ms: u64, now: f64) -> Option<Command> {
        if !self.has_context() || !self.allowed.seek || self.duration_ms == 0 {
            return None;
        }
        let ms = ms.min(self.duration_ms);
        let prev = self.seek.map_or(self.clock, |(_, prev)| prev);
        self.clock = Clock { position_ms: ms as f64, at: now };
        self.seek = Some((now + TRUST, prev));
        Some(Command::SeekTo(ms))
    }

    pub fn seek_by(&mut self, ms: i64, now: f64) -> Option<Command> {
        self.seek_to(self.position_ms(now).saturating_add_signed(ms), now)
    }

    /// Off, playlist, song, off. What is not allowed is left out.
    pub fn next_repeat(&self) -> Option<Repeat> {
        let (context, track) = (self.allowed.repeat_context, self.allowed.repeat_track);
        if !self.has_context() || !(context || track) {
            return None;
        }
        Some(match self.repeat.get() {
            Repeat::Off if context => Repeat::Context,
            Repeat::Off => Repeat::Track,
            Repeat::Context if track => Repeat::Track,
            Repeat::Context | Repeat::Track => Repeat::Off,
        })
    }

    pub fn cycle_repeat(&mut self, now: f64) -> Option<Command> {
        let next = self.next_repeat()?;
        self.repeat.want(next, now);
        Some(Command::SetRepeat(next))
    }

    /// Refused when the player does not allow that kind of repeat.
    pub fn set_repeat(&mut self, to: Repeat, now: f64) -> Option<Command> {
        let (context, track) = (self.allowed.repeat_context, self.allowed.repeat_track);
        let allowed = match to {
            Repeat::Off => context || track,
            Repeat::Context => context,
            Repeat::Track => track,
        };
        if !self.has_context() || !allowed {
            return None;
        }
        self.repeat.want(to, now);
        Some(Command::SetRepeat(to))
    }

    /// False while another device plays.
    pub fn plays_here(&self) -> bool {
        self.devices.iter().find(|d| d.active).is_none_or(|d| d.local)
    }

    /// The list that was asked for and that the player does not report yet.
    pub(crate) fn starting(&self, now: f64) -> Option<&Uri> {
        self.starting.as_ref().filter(|(_, until)| now < *until).map(|(list, _)| list)
    }

    pub(crate) fn starts(&mut self, list: Option<Uri>, now: f64) {
        self.starting = list.map(|list| (list, now + START));
    }

    pub fn set_shuffle(&mut self, to: Shuffle, now: f64) -> Option<Command> {
        if !self.has_context() || !self.allowed.shuffle || (to == Shuffle::Smart && !self.allowed.smart_shuffle) {
            return None;
        }
        self.shuffle.want(to, now);
        Some(Command::SetShuffle(to))
    }

    pub fn set_volume(&mut self, to: f32, now: f64) -> Option<Command> {
        self.volume.get()?;
        if !to.is_finite() {
            return None;
        }
        let to = to.clamp(0.0, 1.0);
        if to > 0.0 {
            self.unmute_to = None;
        }
        self.volume.want(Some(to), now);
        Some(Command::SetVolume(to))
    }

    pub fn toggle_mute(&mut self, now: f64) -> Option<Command> {
        let current = self.volume.get()?;
        if current > 0.0 {
            let command = self.set_volume(0.0, now);
            self.unmute_to = Some(current);
            command
        } else {
            self.set_volume(self.unmute_to.unwrap_or(0.35), now)
        }
    }

    /// The volume to keep for the next start, and whether it is muted.
    pub fn volume_to_keep(&self) -> Option<(f32, bool)> {
        let current = self.volume.get()?;
        Some(self.unmute_to.filter(|_| current == 0.0).map_or((current, false), |before| (before, true)))
    }

    /// Muted since the last time. Unmuting goes back to `before`.
    pub fn muted_from(&mut self, before: f32) {
        self.unmute_to = Some(before.clamp(0.0, 1.0));
    }

    /// One wheel event over the volume bar. `delta` is in wheel units, 120 for a notch, positive is up.
    pub fn wheel_volume(&mut self, delta: f32, now: f64) -> Option<Command> {
        let current = self.volume.get()?;
        if !delta.is_finite() {
            return None;
        }
        self.set_volume(current + delta.clamp(-120.0, 120.0) / 1200.0, now)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StartAt {
    Uid(Arc<str>),
    Item(Uri),
    Index(usize),
}

/// What the interface asks of the player. The engine carries it out here or on another device.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    StartJam,
    /// Without `shuffle` the list starts with its own choice, see [`crate::App::shuffle_of`].
    PlayContext {
        uri: Uri,
        start: Option<StartAt>,
        shuffle: Option<Shuffle>,
    },
    /// A list in the order it is shown, for example after sorting or filtering.
    PlayItems {
        context: Option<Uri>,
        items: Arc<[Uri]>,
        start: usize,
        shuffle: Option<Shuffle>,
    },
    Resume,
    Pause,
    Next,
    Previous,
    SeekTo(u64),
    SetVolume(f32),
    SetShuffle(Shuffle),
    SetRepeat(Repeat),
    SetSpeed(f32),
    AddToQueue(Arc<[Uri]>),
    /// Insert playable URIs (expand albums in the adapter) before a queue uid or at the end.
    InsertIntoQueue {
        items: Arc<[Uri]>,
        before: Option<Arc<str>>,
    },
    RemoveFromQueue(Arc<[Arc<str>]>),
    /// Puts a row of the queue in front of another one, or at the end.
    MoveInQueue {
        uid: Arc<str>,
        before: Option<Arc<str>>,
    },
    ClearQueue,
    PlayQueued(Arc<str>),
    TransferTo {
        device: Arc<str>,
        play: Option<bool>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::Track;

    fn song(id: &str) -> Option<Arc<Playing>> {
        let track = Track { uri: Uri::track(id), duration_ms: 200_000, ..Track::default() };
        Some(Arc::new(Playing {
            item: PlaylistItemContent::Track(Box::new(track)),
            uid: id.into(),
            kind: PlayingKind::Audio,
        }))
    }

    fn report() -> Report {
        Report {
            playing: song("a"),
            is_playing: true,
            position_ms: 10_000,
            duration_ms: 200_000,
            speed: 1.0,
            volume: Some(0.6),
            allowed: Allowed {
                resume: true,
                pause: true,
                seek: true,
                repeat_context: true,
                repeat_track: true,
                shuffle: true,
                ..Allowed::default()
            },
            ..Report::default()
        }
    }

    #[test]
    fn stale_song_controls_cannot_seek_or_skip_an_ad() {
        let mut p = player();
        let mut r = report();
        Arc::make_mut(r.playing.as_mut().unwrap()).kind = PlayingKind::Ad;
        r.allowed.next = true;
        assert!(p.report(r, 1.).item);
        assert!(!p.allowed.next && !p.can_go_back());
        assert!(p.seek_to(99_000, 2.).is_none());
        assert_eq!(p.toggle_play(2.), Some(Command::Pause));
        assert!(p.report(report(), 3.).item);
        assert!(p.can_go_back());
    }

    #[test]
    fn speed_only_changes_elapsed_time_after_the_command() {
        let mut p = player();
        assert_eq!(p.set_speed(2., 2.), None);
        p.allowed.speed = true;
        assert_eq!(p.set_speed(2., 2.), Some(Command::SetSpeed(2.)));
        assert_eq!(p.position_ms(2.), 12000);
        assert_eq!(p.position_ms(3.), 14000);
        assert_eq!(p.set_speed(f32::NAN, 3.), None);
        assert_eq!(p.set_speed(3.55, 3.), None);
    }

    /// A wait until the next second is made from it, and a wait of more than all time ends the program.
    #[test]
    fn a_speed_that_nobody_plays_at_is_not_believed() {
        for speed in [f32::MIN_POSITIVE, 1e-20, 1e20, f32::MAX, 0.0, -1.0, f32::NAN, f32::INFINITY] {
            let mut p = Player::default();
            p.report(Report { speed, ..report() }, 0.0);
            let next = p.next_second(0.5).unwrap();
            assert!((0.5..60.0).contains(&next), "{speed}: {next}");
        }
    }

    fn player() -> Player {
        let mut p = Player::default();
        assert_eq!(p.report(report(), 0.0), Changes { item: true, context: false });
        p
    }

    #[test]
    fn the_clock_runs_between_reports_and_stops_at_the_end() {
        let mut p = player();
        assert_eq!(p.position_ms(2.5), 12_500);
        assert!((p.next_second(2.25).unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(p.position_ms(1000.0), 200_000);
        assert_eq!(p.next_second(1000.0), None);
        assert_eq!(p.toggle_play(3.0), Some(Command::Pause));
        assert_eq!(p.position_ms(50.0), 13_000);
        assert_eq!(p.next_second(50.0), None);
    }

    #[test]
    fn an_old_report_does_not_undo_a_click() {
        let mut p = player();
        p.toggle_play(1.0);
        p.report(report(), 1.1);
        assert!(!p.is_playing.get());
        p.report(Report { is_playing: false, ..report() }, 1.3);
        assert!(p.is_playing.is_confirmed());
        // Another device starts it again.
        p.report(report(), 1.4);
        assert!(p.is_playing.get());
        // A click the player never answers is taken back.
        p.toggle_play(5.0);
        p.report(report(), 7.5);
        assert!(p.is_playing.get());
    }

    #[test]
    fn a_seek_holds_until_the_player_has_caught_up() {
        let mut p = player();
        assert_eq!(p.seek_to(150_000, 1.0), Some(Command::SeekTo(150_000)));
        p.report(Report { position_ms: 11_100, ..report() }, 1.1);
        assert_eq!(p.position_ms(1.1), 150_100);
        p.report(Report { position_ms: 150_050, ..report() }, 1.3);
        assert_eq!(p.position_ms(1.3), 150_050);
        assert_eq!(p.seek_by(-999_999, 2.0), Some(Command::SeekTo(0)));
        // The next song is not held at the old place.
        p.report(Report { playing: song("b"), position_ms: 90_000, ..report() }, 2.1);
        assert_eq!(p.position_ms(2.1), 90_000);
    }

    #[test]
    fn repeat_goes_round_and_skips_what_is_not_allowed() {
        let mut p = player();
        let mut seen = Vec::new();
        for _ in 0..3 {
            p.cycle_repeat(0.0);
            seen.push(p.repeat.get());
        }
        assert_eq!(seen, [Repeat::Context, Repeat::Track, Repeat::Off]);
        p.allowed.repeat_context = false;
        assert_eq!(p.next_repeat(), Some(Repeat::Track));
        p.repeat = Eager::new(Repeat::Context);
        assert_eq!(p.next_repeat(), Some(Repeat::Track));
        p.allowed.repeat_track = false;
        assert_eq!(p.next_repeat(), None);
    }

    #[test]
    fn repeat_can_be_set_to_what_is_allowed() {
        let mut p = player();
        assert_eq!(p.set_repeat(Repeat::Track, 0.0), Some(Command::SetRepeat(Repeat::Track)));
        assert_eq!(p.repeat.get(), Repeat::Track);
        p.allowed.repeat_track = false;
        assert_eq!(p.set_repeat(Repeat::Track, 0.0), None);
        assert_eq!(p.set_repeat(Repeat::Off, 0.0), Some(Command::SetRepeat(Repeat::Off)));
        assert_eq!(Player::default().set_repeat(Repeat::Off, 0.0), None);
    }

    #[test]
    fn plays_here_unless_another_device_is_active() {
        let device = |local, active| crate::Device { local, active, ..Default::default() };
        let mut p = player();
        assert!(p.plays_here());
        p.devices = [device(true, false), device(false, true)].into();
        assert!(!p.plays_here());
        p.devices = [device(true, true), device(false, false)].into();
        assert!(p.plays_here());
    }

    #[test]
    fn being_muted_survives_a_restart_with_the_volume_before() {
        let mut p = Player::default();
        assert_eq!(p.volume_to_keep(), None);
        p.report(Report { volume: Some(0.6), ..Default::default() }, 0.0);
        assert_eq!(p.volume_to_keep(), Some((0.6, false)));
        p.toggle_mute(0.0);
        assert_eq!(p.volume_to_keep(), Some((0.6, true)));

        let mut next = Player::default();
        next.muted_from(0.6);
        next.report(Report { volume: Some(0.0), ..Default::default() }, 0.0);
        assert_eq!(next.volume_to_keep(), Some((0.6, true)));
        assert_eq!(next.toggle_mute(9.0), Some(Command::SetVolume(0.6)));
    }

    #[test]
    fn unmute_without_a_previous_level_starts_at_thirty_five_percent() {
        let mut p = player();
        p.report(Report { volume: Some(0.), ..report() }, 1.);
        assert_eq!(p.toggle_mute(2.), Some(Command::SetVolume(0.35)));
    }

    #[test]
    fn volume_moves_by_a_tenth_per_notch_and_mute_remembers() {
        let mut p = player();
        p.wheel_volume(120.0, 0.0);
        assert!((p.volume.get().unwrap() - 0.7).abs() < 1e-6);
        p.wheel_volume(-900.0, 0.0);
        assert!((p.volume.get().unwrap() - 0.6).abs() < 1e-6);
        assert_eq!(p.toggle_mute(0.0), Some(Command::SetVolume(0.0)));
        p.toggle_mute(0.0);
        assert!((p.volume.get().unwrap() - 0.6).abs() < 1e-6);
        p.report(Report { volume: None, ..report() }, 9.0);
        assert_eq!(p.wheel_volume(120.0, 9.0), None);
        assert_eq!(p.toggle_mute(9.0), None);
    }

    #[test]
    fn nothing_works_without_something_to_play() {
        let mut p = Player::default();
        assert_eq!(p.toggle_play(0.0), None);
        assert_eq!(p.seek_to(5, 0.0), None);
        assert_eq!(p.cycle_repeat(0.0), None);
        assert_eq!(p.set_shuffle(Shuffle::On, 0.0), None);
        assert!(!p.can_go_back());
    }

    #[test]
    fn non_finite_volume_speed_and_time_are_rejected() {
        let mut p = player();
        assert_eq!(p.set_volume(f32::NAN, 0.0), None);
        assert_eq!(p.wheel_volume(f32::NAN, 0.0), None);
        assert_eq!(p.volume.get(), Some(0.6));
        p.report(Report { speed: f32::INFINITY, volume: Some(f32::NAN), ..report() }, 1.0);
        assert_eq!(p.speed.get(), 1.0);
        assert_eq!(p.volume.get(), None);
        assert_eq!(p.next_second(f64::NAN), None);
        assert!(p.next_second(1.0).is_some_and(f64::is_finite));
    }

    #[test]
    fn fixed_volume_device_immediately_clears_optimistic_volume() {
        let mut p = player();
        assert_eq!(p.set_volume(0.8, 0.0), Some(Command::SetVolume(0.8)));
        p.report(Report { volume: None, ..report() }, 0.2);
        assert_eq!(p.volume.get(), None);
    }

    #[test]
    fn post_seek_report_at_high_speed_is_accepted() {
        let mut p = player();
        p.report(Report { speed: 2.0, ..report() }, 0.0);
        assert_eq!(p.seek_to(100_000, 1.0), Some(Command::SeekTo(100_000)));
        // 1 second later at 2x speed: player is at 102_000ms (confirmed!).
        p.report(Report { position_ms: 102_000, speed: 2.0, ..report() }, 2.0);
        // Immediately afterwards another device seeks to 50_000ms: must not be dropped as stale.
        p.report(Report { position_ms: 50_000, speed: 2.0, ..report() }, 2.1);
        assert_eq!(p.position_ms(2.1), 50_000);
    }

    /// The player reports only when something changes. A report that is not believed at once may be the only one.
    #[test]
    fn a_report_that_comes_too_soon_after_a_seek_counts_in_the_end() {
        let mut p = Player::default();
        p.report(report(), 0.0);
        p.seek_to(100_000, 1.0);
        p.report(Report { position_ms: 0, ..report() }, 1.5);
        assert!(p.position_ms(1.5) >= 100_000);
        p.expire(3.1);
        assert_eq!(p.position_ms(3.5), 2_000);
    }
}
