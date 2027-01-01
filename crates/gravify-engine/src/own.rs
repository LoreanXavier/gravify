//! The deck on top of our own `gravify-audio`.
//!
//! What can be played comes from a [`Shelf`]: files on this PC ([`crate::local`]), openly hosted episodes
//! ([`Hosted`]), and songs or Spotify-hosted episodes of the service ([`crate::service::Service`]).

use crate::deck::{Deck, DeckState, Playback};
use crate::own_mix::handover;
use crate::queue::Item;
use gravify_api::{Offer, SpotifyClient};
use gravify_audio::device::{Choice, Selector};
use gravify_audio::ring::Feed;
use gravify_audio::stream::{Later, Notify};
use gravify_audio::{
    Addresses, Cache, Handover, Level, Media, Output, Player, Remote, Request, Sound, Tune, Tunes, Tuning,
};
use gravify_model::key_tempo::{KeyTempoSetting, KeyTempoStore};
use gravify_model::{PlaylistItemContent, TransitionRecipe, Uri, UriKind};
use gravify_state::settings::VolumeLevel;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

/// Outcome of asking a [`Shelf`] to open an item.
pub enum ShelfOpen {
    Found(Media),
    /// This shelf does not carry this item; try the next shelf, optionally forwarding an already-fetched [`Offer`].
    Pass(Option<Offer>),
    Failed(String),
}

/// Has the bytes of some items, and gives them in any order.
pub trait Shelf: Send + Sync + 'static {
    /// Whether it can be opened without a request, because it is on the disk or on its way there.
    fn has(&self, _: &Uri) -> bool {
        false
    }
    /// `None` if this kind of item is never here. `notify` has to be called when missing bytes have arrived.
    fn open(&self, item: &Uri, notify: Notify, hint: Option<&Offer>) -> Option<Later<ShelfOpen>>;
    /// Somebody chose this item and waits for it.
    fn chosen(&self, _: &Uri) {}
    /// The settings were changed. What is open already stays as it is.
    fn apply(&self, _: &Playback) {}
    /// Remaining backoff time requested by the service, if any.
    fn rest(&self) -> Option<Duration> {
        None
    }
    /// Called when a playing item loaded slowly, ran dry, or timed out.
    fn note_slow(&self, _: &str) {}
    /// This item may take its time. The player waits for it, however long that is.
    fn is_slow(&self, _: &Uri) -> bool {
        false
    }
}

/// Tells what the service has for an item.
pub trait Offers: Send + Sync + 'static {
    fn offer(&self, item: &Uri) -> Later<Result<Offer, String>>;
}

impl Offers for SpotifyClient {
    fn offer(&self, item: &Uri) -> Later<Result<Offer, String>> {
        let (client, item) = (self.clone(), item.clone());
        Box::pin(async move {
            let found = client.offers(&[item]).await.map_err(|e| e.to_string())?;
            found.into_iter().next().ok_or_else(|| "the server does not know it".into())
        })
    }
}

/// Episodes with a plain address on the server of their maker.
#[derive(Clone)]
pub struct Hosted {
    pub offers: Arc<dyn Offers>,
    pub http: reqwest::Client,
    pub cache: Option<Cache>,
    pub tuning: Tuning,
}

/// A name for the cache that does not give away the address.
fn name_of(address: &str) -> String {
    let half = |seed: u8| {
        let mut hasher = std::hash::DefaultHasher::new();
        (seed, address).hash(&mut hasher);
        hasher.finish()
    };
    format!("{:016x}{:016x}", half(1), half(2))
}

enum HostedLookup {
    Remote(Remote),
    Pass(Offer),
}

impl Hosted {
    async fn find(self, item: Uri) -> Result<HostedLookup, String> {
        let offer = self.offers.offer(&item).await?;
        // The server only offers what the account may hear in its country, as far as is known.
        let Some(playable) = offer.playable(None) else {
            return Err("no audio files available".into());
        };
        let Some(address) = playable.address.clone() else {
            return Ok(HostedLookup::Pass(playable.clone()));
        };
        let name = name_of(&address);
        let locate = Arc::new(move || -> Later<_> {
            let urls = vec![address.clone()];
            Box::pin(async move { Ok(Addresses { urls, good_for: None }) })
        });
        let Self { http, cache, tuning, .. } = self;
        Ok(HostedLookup::Remote(Remote { name, locate, cipher: None, http, cache, tuning }))
    }
}

impl Shelf for Hosted {
    fn open(&self, item: &Uri, notify: Notify, _: Option<&Offer>) -> Option<Later<ShelfOpen>> {
        if item.kind() != UriKind::Episode {
            return None;
        }
        let found = self.clone().find(item.clone());
        Some(Box::pin(async move {
            match found.await {
                Ok(HostedLookup::Remote(remote)) => {
                    ShelfOpen::Found(remote.open(notify, &tokio::runtime::Handle::current()).into())
                }
                Ok(HostedLookup::Pass(offer)) => ShelfOpen::Pass(Some(offer)),
                Err(err) => ShelfOpen::Failed(err),
            }
        }))
    }
}

/// The factor for the samples: 50 dB from one end of the slider to the other. The curve of the official client is
/// unconfirmed; this one is that of the borrowed player, so that nothing gets louder with this one.
fn gain(volume: f32) -> f32 {
    if volume > 0.0 {
        10f32.powf(2.5 * (volume.min(1.0) - 1.0))
    } else {
        0.0
    }
}

fn sound(p: &Playback) -> Sound {
    Sound {
        normalize: p.level.map(|level| match level {
            VolumeLevel::Quiet => Level::Quiet,
            VolumeLevel::Normal => Level::Normal,
            VolumeLevel::Loud => Level::Loud,
        }),
        mono: p.mono,
        equalizer: p.equalizer,
        crossfade: Duration::from_millis(p.crossfade_ms.into()),
        gapless: p.gapless,
    }
}

pub struct OwnDeck {
    player: Player,
    shelves: Arc<[Arc<dyn Shelf>]>,
    selector: Option<Selector>,
    volume: f32,
    /// The volume stays at the top for an amplifier behind the device.
    full: bool,
    /// The last id that was turned into an address of an item.
    uri: Option<Uri>,
    /// How the current song shall go over into the next one of a mixed playlist.
    transition: Option<TransitionRecipe>,
    /// The next song, how it follows, and which of all songs that were started was the current one then.
    next: Option<(Request, Handover, u64)>,
    /// Nobody gives up on a song that loads for long.
    waits: bool,
}

impl OwnDeck {
    /// `output` also gives what a device is chosen with, if there are devices.
    pub fn new(
        shelves: Vec<Arc<dyn Shelf>>,
        tokio: tokio::runtime::Handle,
        volume: f32,
        rate: u32,
        output: impl FnOnce(Feed) -> (Box<dyn Output>, Option<Selector>),
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::try_new(shelves, tokio, volume, rate, |feed| Ok(output(feed)), wake)
    }

    /// Like [`Self::new`], for outputs whose startup can fail.
    pub fn try_new(
        shelves: Vec<Arc<dyn Shelf>>,
        tokio: tokio::runtime::Handle,
        volume: f32,
        rate: u32,
        output: impl FnOnce(Feed) -> std::io::Result<(Box<dyn Output>, Option<Selector>)>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let mut selector = None;
        let output = |feed| -> std::io::Result<Box<dyn Output>> {
            let (output, choose) = output(feed)?;
            selector = choose;
            Ok(output)
        };
        let shelves: Arc<[Arc<dyn Shelf>]> = shelves.into();
        let player = Player::try_start(tokio, rate, gain(volume), output, Arc::new(wake))?;
        let slow_shelves = shelves.clone();
        player.set_slow_hook(Some(Arc::new(move |id| {
            for shelf in slow_shelves.iter() {
                shelf.note_slow(id);
            }
        })));
        Ok(Self {
            player,
            shelves,
            selector,
            volume,
            full: false,
            uri: None,
            transition: None,
            next: None,
            waits: false,
        })
    }

    /// For measurements and tests.
    pub fn player(&self) -> &Player {
        &self.player
    }

    /// Overrides the inactivity timeout while waiting for a playing track to load.
    pub fn set_load_timeout(&self, timeout: Option<Duration>) {
        self.player.set_load_timeout(timeout);
    }

    fn wait_for(&mut self, item: &Uri, more: bool) {
        let waits = self.shelves.iter().any(|shelf| shelf.is_slow(item)) || more && self.waits;
        if std::mem::replace(&mut self.waits, waits) != waits {
            self.player.set_load_timeout((!waits).then_some(gravify_audio::player::DEFAULT_LOAD_TIMEOUT));
        }
    }

    /// Tells the player about the next song, if that is news.
    fn hand_over(&mut self, next: Request) {
        let now = self.player.state();
        let how = match &self.transition {
            Some(recipe) if fits(recipe, now.id.as_deref(), &next.id) => handover(recipe),
            _ => Handover::Usual,
        };
        self.next = Some((next.clone(), how.clone(), now.starts));
        self.player.follow_with(Some(next), how);
    }

    fn request(&self, item: &Item, about: Option<&PlaylistItemContent>) -> Request {
        let (ms, title) = match about {
            Some(PlaylistItemContent::Track(t)) => (t.duration_ms, track_title(&t.name, &t.artists)),
            Some(PlaylistItemContent::Episode(e)) => (e.duration_ms, episode_title(&e.name, &e.show_name)),
            None => (0, None),
        };
        let (shelves, uri) = (self.shelves.clone(), item.uri.clone());
        let open = Arc::new(move |notify: Notify| -> Later<Result<Media, String>> {
            let (shelves, uri) = (shelves.clone(), uri.clone());
            Box::pin(async move {
                // One that has it already comes first, so that nobody asks for it.
                if let Some(near) = shelves.iter().find(|shelf| shelf.has(&uri)) {
                    if let Some(fut) = near.open(&uri, notify.clone(), None) {
                        match fut.await {
                            ShelfOpen::Found(media) => return Ok(media),
                            ShelfOpen::Failed(err) => return Err(err),
                            ShelfOpen::Pass(_) => {}
                        }
                    }
                }
                let mut hint: Option<Offer> = None;
                for shelf in shelves.iter() {
                    if let Some(fut) = shelf.open(&uri, notify.clone(), hint.as_ref()) {
                        match fut.await {
                            ShelfOpen::Found(media) => return Ok(media),
                            ShelfOpen::Pass(offer) => {
                                if offer.is_some() {
                                    hint = offer;
                                }
                            }
                            ShelfOpen::Failed(err) => return Err(err),
                        }
                    }
                }
                Err("this engine cannot play it".into())
            })
        });
        Request {
            id: item.uri.as_str().into(),
            title,
            duration: (ms > 0).then(|| Duration::from_millis(ms)),
            spoken: matches!(item.uri.kind(), UriKind::Episode | UriKind::Chapter),
            costly: matches!(item.uri.kind(), UriKind::Track | UriKind::Episode),
            open,
        }
    }
}

/// The recipe is about these two songs.
fn fits(recipe: &TransitionRecipe, now: Option<&str>, next: &str) -> bool {
    recipe.overlap.as_ref().is_none_or(|o| Some(o.track_a_uri.as_ref()) == now && o.track_b_uri.as_ref() == next)
}

fn track_title(name: &str, artists: &[gravify_model::ArtistRef]) -> Option<Arc<str>> {
    if name.is_empty() {
        return None;
    }
    let by: Vec<&str> = artists.iter().map(|a| a.name.as_ref()).filter(|n| !n.is_empty()).collect();
    if by.is_empty() {
        Some(name.into())
    } else {
        Some(format!("{} — {name}", by.join(", ")).into())
    }
}

fn episode_title(name: &str, show: &str) -> Option<Arc<str>> {
    if name.is_empty() {
        return None;
    }
    if show.is_empty() {
        Some(name.into())
    } else {
        Some(format!("{show} — {name}").into())
    }
}

fn whole_ms(d: Duration) -> u64 {
    (d.as_secs_f64() * 1000.0).round() as u64
}

impl Deck for OwnDeck {
    fn load(&mut self, item: &Item, about: Option<&PlaylistItemContent>, at_ms: u64, play: bool) {
        self.shelves.iter().for_each(|shelf| shelf.chosen(&item.uri));
        self.wait_for(&item.uri, false);
        self.player.load(self.request(item, about), Duration::from_millis(at_ms), play);
    }

    fn follow(&mut self, next: Option<(&Item, Option<&PlaylistItemContent>)>) {
        if let Some((item, _)) = next {
            self.wait_for(&item.uri, true);
        }
        match next.map(|(item, about)| self.request(item, about)) {
            Some(next) => self.hand_over(next),
            None => {
                self.next = None;
                self.player.follow(None);
            }
        }
    }

    /// For the pair that is known already, or for one that is told right after.
    fn set_transition(&mut self, recipe: Option<&TransitionRecipe>) {
        if self.transition.as_ref() == recipe {
            return;
        }
        self.transition = recipe.cloned();
        let now = self.player.state();
        let Some((next, how, _)) = self.next.take_if(|n| n.2 == now.starts) else { return };
        let same = match recipe {
            Some(recipe) => !fits(recipe, now.id.as_deref(), &next.id),
            None => how == Handover::Usual,
        };
        if same {
            self.next = Some((next, how, now.starts));
        } else {
            self.hand_over(next);
        }
    }

    fn play(&mut self) {
        self.player.play();
    }

    fn pause(&mut self) {
        self.player.pause();
    }

    fn seek(&mut self, ms: u64) {
        self.player.seek(Duration::from_millis(ms));
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if !self.full {
            self.player.set_volume(gain(self.volume));
        }
    }

    fn set_speed(&mut self, speed: f32) {
        self.player.set_speed(speed);
    }

    fn apply(&mut self, playback: &Playback) {
        self.shelves.iter().for_each(|shelf| shelf.apply(playback));
        self.player.set_sound(sound(playback));
        if let Some(selector) = &self.selector {
            selector.choose(Choice { id: playback.output.clone(), exclusive: playback.exclusive });
        }
        if self.full != playback.full_volume {
            self.full = playback.full_volume;
            self.player.set_volume(if self.full { 1.0 } else { gain(self.volume) });
        }
    }

    fn set_context(&mut self, context: Option<&Uri>) {
        self.player.set_album_normalization(context.is_some_and(|u| u.kind() == UriKind::Album));
    }

    fn set_key_tempo(&mut self, enabled: bool, store: &KeyTempoStore) {
        let to_tune =
            |s: KeyTempoSetting| Tune { semitones: s.semitones, cents: s.cents, tempo: s.tempo, vinyl: s.vinyl };
        let tunes = if enabled {
            Tunes {
                default: to_tune(store.all),
                songs: store.songs.iter().map(|(k, v)| (Arc::<str>::from(k.as_str()), to_tune(v.setting))).collect(),
            }
        } else {
            Tunes::default()
        };
        self.player.set_tunes(tunes);
    }

    fn state(&mut self) -> DeckState {
        let s = self.player.state();
        if self.uri.as_ref().map(Uri::as_str) != s.id.as_deref() {
            self.uri = s.id.as_deref().and_then(Uri::from_api);
        }
        DeckState {
            starts: s.starts,
            uri: self.uri.clone(),
            playing: s.playing,
            loading: s.loading,
            position_ms: whole_ms(s.position),
            duration_ms: whole_ms(s.duration),
            speed: s.speed,
            volume: if self.full { 1.0 } else { self.volume },
            failures: s.failures,
            // Its output waits by itself.
            mutes: 0,
            rest_ms: self.shelves.iter().filter_map(|shelf| shelf.rest()).max().map_or(0, |d| d.as_millis() as u64),
            ends: s.ends,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_reaches_both_ends() {
        assert_eq!((gain(0.0), gain(1.0), gain(7.0)), (0.0, 1.0, 1.0));
        assert!(gain(0.5) > gain(0.4));
        assert!((gain(0.6) - 0.1).abs() < 1e-6, "20 dB down, as with the borrowed player");
    }

    #[test]
    fn the_name_in_the_cache_says_nothing() {
        let name = name_of("https://example.com/secret");
        assert_eq!((name.len(), name.contains("secret")), (32, false));
        assert_ne!(name, name_of("https://example.com/other"));
    }

    #[test]
    fn mixer_titles_combine_artist_or_show_with_item_name() {
        let artists = [
            gravify_model::ArtistRef { uri: Uri::default(), name: "A".into() },
            gravify_model::ArtistRef { uri: Uri::default(), name: "B".into() },
        ];
        assert_eq!(track_title("Song", &artists).as_deref(), Some("A, B — Song"));
        assert_eq!(track_title("Song", &[]).as_deref(), Some("Song"));
        assert_eq!(track_title("", &artists), None);
        assert_eq!(episode_title("Ep 1", "Show").as_deref(), Some("Show — Ep 1"));
        assert_eq!(episode_title("Ep 1", "").as_deref(), Some("Ep 1"));
        assert_eq!(episode_title("", "Show"), None);
    }
}
