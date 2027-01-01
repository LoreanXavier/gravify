//! The deck on top of the borrowed player. Its own queue is only ever given two songs: the one that plays and the one
//! after it, so that every decision about the order stays in [`crate::queue`].

use crate::deck::{Deck, DeckState, Playback};
use crate::mix::{at_paces, recipe_to_blend};
use crate::queue::Item;
use gravify_model::key_tempo::KeyTempoStore;
use gravify_model::{PlaylistItemContent, TransitionRecipe, Uri, UriKind};
use gravify_state::settings::{AudioQuality, VolumeLevel};
use rustify_audio::Blend;
use rustify_core::catalog::Track;
use rustify_core::{loudness, spclient, AudioCache};
use rustify_player::{Player, PlayerCommand, PlayerState, Tune, Tunes};
use std::collections::HashMap;
use std::sync::Arc;

pub struct BorrowedDeck {
    player: Player,
    seen: Seen,
    sound: Option<Playback>,
    /// The song that plays and the one after it, each with its length.
    songs: [Option<(String, u64)>; 2],
    /// Server transition recipe for `(songs[0], songs[1])` when playing a mixed playlist in order.
    transition: Option<TransitionRecipe>,
    /// The key and tempo of each song.
    tunes: Tunes,
    /// Looks which devices there are.
    devices: Box<dyn Fn() + Send>,
    cache: AudioCache,
    /// What the slider says. The player may be louder, see [`Playback::full_volume`].
    volume: f32,
}

fn quality(q: AudioQuality) -> spclient::AudioQuality {
    use spclient::AudioQuality as Old;
    match q {
        AudioQuality::Automatic => Old::Auto,
        AudioQuality::Low => Old::Low,
        AudioQuality::Normal => Old::Normal,
        AudioQuality::High => Old::High,
        AudioQuality::VeryHigh => Old::VeryHigh,
        AudioQuality::Lossless => Old::Lossless,
    }
}

fn level(l: VolumeLevel) -> loudness::VolumeLevel {
    match l {
        VolumeLevel::Loud => loudness::VolumeLevel::Loud,
        VolumeLevel::Normal => loudness::VolumeLevel::Normal,
        VolumeLevel::Quiet => loudness::VolumeLevel::Quiet,
    }
}

/// How one song goes over into the next. At most half of either, and never into or out of speech: `docs/spec/audio.md`.
/// `length_ms` is time that passes, and at another tempo another part of the song goes by in it.
fn crossfade(length_ms: u32, from: &(String, u64), to: &(String, u64), paces: [f32; 2]) -> Option<Blend> {
    let song = |uri: &str| !uri.starts_with("spotify:episode:");
    let [first, second] = paces.map(f64::from);
    let lasts = |ms: u64, pace: f64| (ms as f64 / pace) as u64;
    let length_ms = u64::from(length_ms).min(lasts(from.1 / 2, first)).min(lasts(to.1 / 2, second));
    let fits = length_ms > 0 && song(&from.0) && song(&to.0);
    let last = ((length_ms as f64 * first).round() as u64).min(from.1);
    fits.then(|| Blend { leave_ms: from.1 - last, length_ms, speed: 1., ..Default::default() })
}

/// Speech has a speed of its own, so nothing here applies to it.
fn tunes(enabled: bool, store: &KeyTempoStore) -> Tunes {
    if !enabled {
        return Arc::new(|_| Tune::NEUTRAL);
    }
    let store = store.clone();
    Arc::new(move |uri| {
        let s = Uri::from_api(uri).map(|uri| store.effective(&uri)).unwrap_or_default();
        Tune { semitones: s.semitones, cents: s.cents, tempo: s.tempo, vinyl: s.vinyl }
    })
}

/// Tells from one look at the player to the next whether a song has ended.
#[derive(Default)]
struct Seen {
    starts: u64,
    ends: u64,
    /// The start that was already seen to end.
    ended: Option<u64>,
    /// It was on when last looked at.
    on: bool,
    /// The start that was the last one when a song was asked for. The player takes the order on its own thread, so
    /// until the next start it still shows how things were before.
    asked: Option<u64>,
}

impl Seen {
    fn asked(&mut self, starts: u64, play: bool) {
        self.on = play;
        self.asked = Some(starts);
    }

    fn look(&mut self, s: &PlayerState) {
        self.starts = s.playback_generation;
        if self.asked == Some(self.starts) {
            return;
        }
        self.asked = None;
        let on = s.is_on();
        if self.on && !on && !s.paused && self.ended != Some(self.starts) {
            self.ended = Some(self.starts);
            self.ends += 1;
        }
        self.on = on;
    }
}

fn label(by: &str, title: &str) -> String {
    if by.is_empty() {
        title.to_owned()
    } else {
        format!("{by} - {title}")
    }
}

fn track(item: &Item, about: Option<&PlaylistItemContent>) -> Track {
    let (label, duration_ms) = match about {
        Some(PlaylistItemContent::Track(s)) => {
            let artists = s.artists.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ");
            (label(&artists, &s.name), s.duration_ms)
        }
        Some(PlaylistItemContent::Episode(e)) => (label(&e.show_name, &e.name), e.duration_ms),
        None => Default::default(),
    };
    Track { uri: item.uri.as_str().to_owned(), label, duration_ms, playable: true }
}

impl BorrowedDeck {
    pub fn new(player: Player, cache: AudioCache, volume: f32, devices: impl Fn() + Send + 'static) -> Self {
        let (seen, sound, songs, transition) = Default::default();
        player.set_volume(volume);
        let tunes = tunes(false, &KeyTempoStore::default());
        Self { player, seen, sound, songs, transition, tunes, devices: Box::new(devices), cache, volume }
    }

    fn full(&self) -> bool {
        self.sound.as_ref().is_some_and(|s| s.full_volume)
    }

    /// The player blends the pairs of songs it was told about.
    fn blend(&self) {
        let ms = self.sound.as_ref().map_or(0, |s| s.crossfade_ms);
        let blends = match &self.songs {
            [Some(from), Some(to)] => {
                let paces = [from, to].map(|(uri, _)| (self.tunes)(uri).tempo);
                let chosen = match &self.transition {
                    Some(recipe) => {
                        let mapped = recipe_to_blend(recipe, from.1, to.1);
                        if mapped.disable_crossfade {
                            None
                        } else {
                            mapped.blend.map(|b| at_paces(b, paces)).or_else(|| crossfade(ms, from, to, paces))
                        }
                    }
                    None => crossfade(ms, from, to, paces),
                };
                HashMap::from_iter(chosen.map(|b| ((from.0.clone(), to.0.clone()), b)))
            }
            _ => HashMap::new(),
        };
        self.player.send(PlayerCommand::SetMix { context_uri: String::new(), blends });
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    fn read(&mut self, s: &PlayerState) -> DeckState {
        self.seen.look(s);
        DeckState {
            starts: self.seen.starts,
            uri: s.now_playing.as_ref().and_then(|t| Uri::from_api(&t.uri)),
            playing: s.is_on(),
            loading: s.audio_loading,
            position_ms: s.position_ms,
            // The player calls the place where it goes over into the next song the end.
            duration_ms: s.duration_ms.max(s.now_playing.as_ref().map_or(0, |t| t.duration_ms)),
            speed: s.speed(),
            volume: s.volume,
            failures: s.error_serial.wrapping_add(s.notice_serial),
            mutes: s.mute_serial,
            ends: self.seen.ends,
            rest_ms: spclient::license_rest().map_or(0, |d| d.as_millis() as u64),
        }
    }
}

impl Deck for BorrowedDeck {
    fn load(&mut self, item: &Item, about: Option<&PlaylistItemContent>, at_ms: u64, play: bool) {
        let song = track(item, about);
        self.songs = [Some((song.uri.clone(), song.duration_ms)), None];
        self.seen.asked(self.player.snapshot().playback_generation, play);
        self.player.send(PlayerCommand::ClearQueue);
        if play {
            self.player.send(PlayerCommand::PlayContext { uri: String::new(), tracks: vec![song], start: 0 });
            if at_ms > 0 {
                self.player.send(PlayerCommand::SeekMs(at_ms));
            }
        } else {
            self.player.send(PlayerCommand::LoadPaused { track: song, position_ms: at_ms });
        }
    }

    fn follow(&mut self, next: Option<(&Item, Option<&PlaylistItemContent>)>) {
        self.player.send(PlayerCommand::ClearQueue);
        let next = next.map(|(item, about)| track(item, about));
        self.songs[1] = next.as_ref().map(|t| (t.uri.clone(), t.duration_ms));
        self.blend();
        if let Some(song) = next {
            self.player.send(PlayerCommand::PlayNext(song));
        }
    }

    fn named(&mut self, item: &Item, about: &PlaylistItemContent) {
        let Track { uri, duration_ms: ms, .. } = track(item, Some(about));
        let mut new = false;
        for (_, length) in self.songs.iter_mut().flatten().filter(|(song, length)| *song == uri && *length == 0) {
            (*length, new) = (ms, ms > 0);
        }
        if new {
            self.player.send(PlayerCommand::Length { uri, ms });
            self.blend();
        }
    }

    fn play(&mut self) {
        self.player.send(PlayerCommand::SetPaused(false));
    }

    fn pause(&mut self) {
        self.seen.on = false;
        self.player.send(PlayerCommand::SetPaused(true));
    }

    fn seek(&mut self, ms: u64) {
        self.player.seek_ms(ms);
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        if !self.full() {
            self.player.set_volume(volume);
        }
    }

    fn set_speed(&mut self, speed: f32) {
        self.player.send(PlayerCommand::SetPace(speed));
    }

    fn apply(&mut self, sound: &Playback) {
        let before = self.sound.replace(sound.clone());
        let new = |same: fn(&Playback, &Playback) -> bool| before.as_ref().is_none_or(|b| !same(b, sound));
        if new(|a, b| (a.quality, a.auto_quality) == (b.quality, b.auto_quality)) {
            spclient::set_audio_quality(quality(sound.quality));
            // "Automatic" is the best the connection can carry, whatever the switch below it says.
            let adapts = sound.auto_quality || sound.quality == AudioQuality::Automatic;
            self.player.send(PlayerCommand::AdaptQuality(adapts));
        }
        if new(|a, b| a.level == b.level) {
            self.player.send(PlayerCommand::Normalize(sound.level.map(level)));
        }
        if new(|a, b| a.equalizer == b.equalizer) {
            let (enabled, gains) = (sound.equalizer.is_some(), sound.equalizer.unwrap_or_default());
            self.player.send(PlayerCommand::SetEqualizer { enabled, gains });
        }
        if new(|a, b| a.mono == b.mono) {
            self.player.equalizer().set_mono(sound.mono);
        }
        if new(|a, b| (&a.output, a.exclusive) == (&b.output, b.exclusive)) {
            self.player.send(PlayerCommand::SetOutput(sound.output.clone(), sound.exclusive));
        }
        if new(|a, b| a.full_volume == b.full_volume) {
            self.player.set_volume(if sound.full_volume { 1.0 } else { self.volume });
        }
        if new(|a, b| a.gapless == b.gapless) {
            self.player.send(PlayerCommand::SetGapless(sound.gapless));
        }
        if new(|a, b| a.cache_mib == b.cache_mib) {
            let (cache, bytes) = (self.cache.clone(), u64::from(sound.cache_mib) << 20);
            // It looks through the folder, and the engine must not wait for that.
            std::thread::spawn(move || cache.set_limit(bytes));
        }
        if new(|a, b| a.crossfade_ms == b.crossfade_ms) {
            self.blend();
        }
        (self.devices)();
    }

    fn set_transition(&mut self, recipe: Option<&TransitionRecipe>) {
        if self.transition.as_ref() != recipe {
            self.transition = recipe.cloned();
            self.blend();
        }
    }

    fn set_key_tempo(&mut self, enabled: bool, store: &KeyTempoStore) {
        self.tunes = tunes(enabled, store);
        self.player.send(PlayerCommand::SetTunes(self.tunes.clone()));
        self.blend();
    }

    fn state(&mut self) -> DeckState {
        let s = self.player.snapshot();
        let state = self.read(&s);
        // The player went on to the next song by itself.
        if let Some(now) = s.now_playing.as_ref().filter(|_| self.seen.asked.is_none()) {
            if self.songs[0].as_ref().is_some_and(|(uri, _)| *uri != now.uri) {
                self.songs = [Some((now.uri.clone(), now.duration_ms.max(s.duration_ms))), None];
            }
        }
        state
    }
}

/// Whether the borrowed player can play this at all.
pub fn can_play(uri: &Uri) -> bool {
    matches!(uri.kind(), UriKind::Track | UriKind::Episode | UriKind::Local)
}

/// The settings keep the proxy. A file of the borrowed engine would hold the password a second time, on Linux even
/// as plain text, so one from an earlier version goes.
pub fn use_proxy(data_dir: &std::path::Path, chosen: gravify_api::proxy::Proxy) {
    rustify_core::proxy::choose(proxy(chosen));
    let _ = std::fs::remove_file(data_dir.join("proxy.json"));
}

/// Without a port the borrowed engine connects to nobody, as our own requests do.
fn proxy(chosen: gravify_api::proxy::Proxy) -> rustify_core::proxy::ProxySettings {
    use gravify_api::proxy::ProxyKind;
    use rustify_core::proxy::ProxyMode;
    rustify_core::proxy::ProxySettings {
        mode: match chosen.kind {
            ProxyKind::System => ProxyMode::Auto,
            ProxyKind::Direct => ProxyMode::Off,
            ProxyKind::Http => ProxyMode::Http,
            ProxyKind::Socks4 => ProxyMode::Socks4,
            ProxyKind::Socks5 => ProxyMode::Socks5,
        },
        host: chosen.host,
        port: chosen.port.unwrap_or(0),
        username: chosen.username,
        password: chosen.password,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(starts: u64, on: bool) -> PlayerState {
        let now_playing = (starts > 0).then(Track::default);
        PlayerState { playback_generation: starts, audio_loading: on, now_playing, ..Default::default() }
    }

    #[test]
    fn the_proxy_leaves_no_file() {
        use gravify_api::proxy::{Proxy, ProxyKind};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("proxy.json"), "{}").unwrap();
        let before = rustify_core::proxy::current();
        let (username, password) = ("name".into(), "word".into());
        let chosen = Proxy { kind: ProxyKind::Http, host: "127.0.0.1".into(), port: Some(1), username, password };
        use_proxy(dir.path(), chosen);
        assert_eq!(rustify_core::proxy::current().password, "word");
        assert!(!dir.path().join("proxy.json").exists());
        rustify_core::proxy::choose(before);
    }

    #[test]
    fn the_sound_mixer_of_the_desktop_is_told_what_plays() {
        assert_eq!(label("One, Two", "Song"), "One, Two - Song");
        assert_eq!(label("", "Song"), "Song");
    }

    #[test]
    fn a_crossfade_takes_at_most_half_of_either_song_and_leaves_speech_alone() {
        let song = |id: &str, ms| (format!("spotify:track:{id}"), ms);
        let blend = crossfade(12_000, &song("a", 200_000), &song("b", 180_000), [1.; 2]).unwrap();
        assert_eq!((blend.leave_ms, blend.enter_ms, blend.length_ms, blend.speed), (188_000, 0, 12_000, 1.));
        assert_eq!(crossfade(12_000, &song("a", 200_000), &song("b", 10_000), [1.; 2]).unwrap().length_ms, 5_000);
        assert!(crossfade(0, &song("a", 200_000), &song("b", 180_000), [1.; 2]).is_none());
        assert!(crossfade(5_000, &song("a", 200_000), &song("b", 0), [1.; 2]).is_none(), "a length that is not known");
        assert!(crossfade(5_000, &song("a", 200_000), &("spotify:episode:e".into(), 90_000), [1.; 2]).is_none());
    }

    #[test]
    fn a_crossfade_lasts_as_long_as_chosen_at_any_tempo() {
        let song = |id: &str, ms| (format!("spotify:track:{id}"), ms);
        let fade = |paces| crossfade(12_000, &song("a", 200_000), &song("b", 40_000), paces).unwrap();
        let places = |b: Blend| (b.leave_ms, b.length_ms);
        assert_eq!(places(fade([2., 1.])), (176_000, 12_000), "24 seconds of the song go by in 12");
        assert_eq!(places(fade([0.5, 1.])), (194_000, 12_000));
        assert_eq!(places(fade([1., 2.])), (190_000, 10_000), "half of the second one lasts ten");
    }

    #[test]
    fn each_song_has_its_own_setting_and_speech_none() {
        use gravify_model::key_tempo::KeyTempoSetting;
        let setting = |semitones, cents, tempo, vinyl| KeyTempoSetting { semitones, cents, tempo, vinyl };
        let mut store = KeyTempoStore::default();
        store.set_all(setting(0, 0, 1.2, true), None);
        store.set_song("spotify:track:a", setting(-3, 15, 0.9, false));
        let on = tunes(true, &store);
        assert_eq!(on("spotify:track:a"), Tune { semitones: -3, cents: 15, tempo: 0.9, vinyl: false });
        assert_eq!(on("spotify:track:b"), Tune { semitones: 0, cents: 0, tempo: 1.2, vinyl: true });
        assert_eq!(on("spotify:local:One:Two:Three:100").tempo, 1.2);
        assert_eq!(on("spotify:episode:e"), Tune::NEUTRAL);
        assert_eq!(tunes(false, &store)("spotify:track:a"), Tune::NEUTRAL);
    }

    /// Every setting on its way through the deck, seen at the player. Nobody hears it, and nothing plays.
    #[test]
    fn the_settings_of_the_sound_reach_the_player() {
        use rustify_core::spclient::{audio_quality, chosen_quality};
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path(), 64 << 20);
        let session = rustify_core::AuthSession::from_access_token("none".into(), None);
        let player = Player::spawn_with(session, cache.clone(), "0".repeat(40));
        let mut deck = BorrowedDeck::new(player, cache.clone(), 0.3, || {});
        let until = |deck: &BorrowedDeck, what: &str, done: &dyn Fn(&PlayerState) -> bool| {
            let start = std::time::Instant::now();
            while !done(&deck.player.snapshot()) {
                assert!(start.elapsed() < std::time::Duration::from_secs(10), "{what}");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let sound = Playback { quality: AudioQuality::High, cache_mib: 64, ..Playback::default() };
        deck.apply(&sound);
        until(&deck, "the volume of the slider", &|s| s.volume == 0.3);
        assert_eq!(chosen_quality(), spclient::AudioQuality::High);
        assert_eq!(audio_quality().rank(1), Some(0), "160 kbit/s first");
        assert!(!deck.player.equalizer().is_mono());

        // Each preset of the page, as the page chooses it.
        for (id, _, gains) in gravify_state::settings::PRESETS {
            let mut app = gravify_state::App::new(1200, &Default::default());
            app.act(gravify_state::Action::Set(gravify_state::Setting::Preset((*id).into())), 0.0);
            deck.apply(&Playback { equalizer: Playback::from(&app.settings).equalizer, ..sound.clone() });
            until(&deck, id, &|_| deck.player.equalizer().settings() == (true, *gains));
        }
        deck.apply(&sound);
        until(&deck, "no equalizer", &|_| !deck.player.equalizer().settings().0);

        for (n, name) in ["old", "new"].into_iter().enumerate() {
            cache.put(name, 2, &vec![1; 700 << 10]).unwrap();
            let file = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.path()).find(|p| {
                p.extension().is_some_and(|e| e == "ogg")
                    && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(name))
            });
            let file = std::fs::File::options().append(true).open(file.unwrap()).unwrap();
            file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(n as u64 + 1))
                .unwrap();
        }

        // The device plays as loud as it can, and the slider keeps its place for later.
        deck.apply(&Playback { full_volume: true, mono: true, cache_mib: 1, ..sound.clone() });
        until(&deck, "the full volume", &|s| s.volume == 1.0);
        assert!(deck.player.equalizer().is_mono());
        deck.set_volume(0.6);
        until(&deck, "the smaller cache", &|_| cache.open("old").is_none());
        assert!(cache.open("new").is_some());
        assert_eq!(deck.player.snapshot().volume, 1.0);
        deck.apply(&sound);
        until(&deck, "the slider again", &|s| s.volume == 0.6);
        spclient::set_audio_quality(spclient::AudioQuality::Auto);
    }

    #[test]
    fn a_look_before_the_player_took_the_order_is_not_the_end_of_the_song() {
        let mut seen = Seen::default();
        seen.asked(0, true);
        seen.look(&state(0, false));
        seen.look(&state(1, true));
        assert_eq!((seen.starts, seen.ends), (1, 0));
        seen.look(&state(1, false));
        seen.look(&state(1, false));
        assert_eq!(seen.ends, 1);
        // The next one, and it fails before anybody looks.
        seen.asked(1, true);
        seen.look(&state(1, false));
        seen.look(&state(2, false));
        assert_eq!(seen.ends, 2);
    }
}
