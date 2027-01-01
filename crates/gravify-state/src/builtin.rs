//! Extensions that come with the program. Each is written in Rust, off until the user turns it on, and shows what it
//! does at once. How to add one is described in `docs/extensions.md`.

use crate::app::Message;
use crate::player::StartAt;
use crate::store::Text;
use crate::{Action, App, Command, Effect};
use gravify_model::{PlaylistItem, PlaylistItemContent, Track, Uri};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

mod keys;
mod numbers;
mod shuffle;
mod song;
mod stage;
pub use keys::{Order, OwnKeys};
pub use numbers::{AllNumbers, Heard, Listening, Numbers};
pub use shuffle::shuffle;
pub use song::{Intent as LoopIntent, Loop, Marks, NAME as MARK_NAME};
pub use stage::{
    Album, Align, Background, Height, Mode, Next, Offsets, Seen, Set as StageSet, Short, Shows, Source, Stage,
};

/// What the user does with one of them, apart from its settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Loop(LoopIntent),
    /// Plays this list in a random order. `None` gives up while it is still being loaded.
    Shuffle(Option<Uri>),
    /// Its songs in that order.
    Shuffled(Uri, Arc<[Uri]>),
    /// Those of the account that is signed in.
    ForgetNumbers,
}

/// Where it stands on the Extensions page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Playing,
    Lists,
    Window,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Playing, Self::Lists, Self::Window];

    pub fn name(self) -> &'static str {
        match self {
            Self::Playing => "While music plays",
            Self::Lists => "Lists and songs",
            Self::Window => "Pages and keys",
        }
    }
}

macro_rules! table {
    ($($group:ident $item:ident, $key:literal, $name:literal, $about:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum BuiltIn { $($item),+ }
        impl BuiltIn {
            /// In the order of the Extensions page.
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            /// As it is written in the settings. It never changes.
            pub fn key(self) -> &'static str { match self { $(Self::$item => $key),+ } }
            pub fn name(self) -> &'static str { match self { $(Self::$item => $name),+ } }
            /// One sentence that says where it is seen.
            pub fn about(self) -> &'static str { match self { $(Self::$item => $about),+ } }
            pub fn group(self) -> Group { match self { $(Self::$item => Group::$group),+ } }
        }
    };
}

table! {
    Playing KeyTempo, "key-tempo", "Key & tempo",
        "Change the musical key and playback tempo (50–200%) from the player bar or big player.";
    Playing SkipSongs, "skip-songs", "Skip songs",
        "Goes past live recordings, remixes, single songs or whole artists, by rules you choose.";
    Playing SleepTimer, "sleep-timer", "Sleep timer",
        "A button in the player that stops the music after some minutes or at the end of the song.";
    Playing JumpToSong, "jump-to-song", "Jump to playing song",
        "A button in the player that opens the list that is playing, at the song that is playing.";
    Playing Numbers, "numbers", "Listening numbers",
        "What you play on this PC, counted only here: hours, songs and artists, on a page of their own.";
    Lists QueueTime, "queue-time", "Queue time",
        "Shows at the top of the queue for how long the songs in it still play.";
    Playing LoopPart, "loop-part", "Loop a part",
        "A button in the player that plays a part of the song again and again, from one place to another.";
    Playing SongMarks, "song-marks", "Marks in songs",
        "Named places on the progress line, kept for every song. A click on one goes there.";
    Playing VolumeNumber, "volume-number", "Volume percentage",
        "The volume as a number beside its slider.";
    Playing StageExtras, "stage-extras", "Lyrics and full screen extras",
        "Options for the lyrics and for full screen. Once this is on, the button beside the switch opens them.";
    Lists SaveQueue, "save-queue", "Save the queue",
        "A button at the top of the queue that makes a private playlist of it.";
    Lists FairShuffle, "fair-shuffle", "Fair shuffle",
        "A die beside the shuffle button that plays the open list in a random order, where every song has the same chance.";
    Lists FullDate, "full-date", "Full release date",
        "The day an album came out instead of only the year.";
    Lists CopyInfo, "copy-info", "Copy song info",
        "Copies title and artists from the menu of a song, also of many songs at once.";
    Lists MoreOrders, "more-orders", "More ways to sort",
        "Sorts a playlist and Liked Songs by plays, tempo or key, from the menu with the other orders.";
    Lists CopyLyrics, "copy-lyrics", "Copy lyrics",
        "All lyrics of the song that plays, from its menu or with a right click on a line.";
    Lists SongDetails, "song-details", "Song details",
        "Release date, label, ISRC, tempo and key of a song, from its menu.";
    Lists Duplicates, "duplicates", "Remove duplicates",
        "Finds songs that are in a playlist or in Liked Songs more than once, from the menu of the list.";
    Window DiscoverShortcut, "discover-shortcut", "Discover shortcut",
        "Open Discover from Your Library.";
    Window HidePodcasts, "hide-podcasts", "Hide podcasts on Home",
        "Only music on Home: no shows, episodes or audiobooks.";
    Window OwnKeys, "own-keys", "Your own keys",
        "Keys you choose for play, skip, volume, like and more. They work while gravify is in front.";
    Window VimKeys, "vim-keys", "Vim keys",
        "J and K scroll, D and U by half a page, G and Shift+G to the ends, H and L go back and forward.";
}

macro_rules! rules {
    ($($item:ident, $field:ident, $name:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Rule { $($item),+ }
        impl Rule {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            pub fn name(self) -> &'static str { match self { $(Self::$item => $name),+ } }
        }

        /// Which songs [`BuiltIn::SkipSongs`] goes past.
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Rules {
            $(pub $field: bool,)+
            /// Parts of titles or names, separated by commas.
            pub words: String,
            pub songs: Vec<(Uri, String)>,
            pub artists: Vec<(Uri, String)>,
        }

        impl Rules {
            pub fn has(&self, rule: Rule) -> bool { match rule { $(Rule::$item => self.$field),+ } }
            fn set(&mut self, rule: Rule, on: bool) { match rule { $(Rule::$item => self.$field = on),+ } }
        }
    };
}

rules! {
    Live, live, "Live recordings";
    Remix, remix, "Remixes";
    Speed, speed, "Sped up or slowed";
    Karaoke, karaoke, "Karaoke and instrumentals";
    Explicit, explicit, "Explicit songs";
    Short, short, "Shorter than one minute";
}

/// What is kept of the words for [`Rules::words`].
pub fn words(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(500).collect()
}

/// Longer lists make no sense for something that is chosen song by song.
const MOST: usize = 500;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltIns {
    /// Keys, so that one from a newer version survives an older one.
    on: Vec<String>,
    pub skip: Rules,
    pub marks: Marks,
    pub keys: OwnKeys,
    pub stage: Stage,
}

impl BuiltIns {
    pub fn has(&self, one: BuiltIn) -> bool {
        self.on.iter().any(|key| key == one.key())
    }

    /// Returns whether something changed.
    pub(crate) fn change(&mut self, change: Change) -> bool {
        let before = self.clone();
        match change {
            Change::Turn(one, on) => {
                self.on.retain(|key| key != one.key());
                if on {
                    self.on.push(one.key().into());
                }
            }
            Change::Rule(rule, on) => self.skip.set(rule, on),
            Change::Words(text) => self.skip.words = words(&text),
            Change::Key(order, keys) => self.keys.set(order, keys.as_deref()),
            Change::Stage(set) => self.stage.set(set),
            Change::Mark { song, at_ms, name } => self.marks.set(song, at_ms, name.as_deref()),
            Change::Skip { uri, name, on } => {
                let list = if uri.kind() == gravify_model::UriKind::Artist {
                    &mut self.skip.artists
                } else {
                    &mut self.skip.songs
                };
                list.retain(|(u, _)| *u != uri);
                if on && list.len() < MOST {
                    list.push((uri, name));
                }
            }
        }
        *self != before
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Turn(BuiltIn, bool),
    Rule(Rule, bool),
    Words(String),
    /// A song or an artist.
    Skip {
        uri: Uri,
        name: String,
        on: bool,
    },
    /// What was chosen for it before goes away.
    Key(Order, Option<String>),
    /// An option of [`BuiltIn::StageExtras`].
    Stage(StageSet),
    /// A place in a song. Without a name it goes away, and an empty one only has its time.
    Mark {
        song: Uri,
        at_ms: u64,
        name: Option<String>,
    },
}

/// What a title says about the recording: everything behind " - " and in brackets. "Live and Let Die" says nothing.
fn notes(title: &str) -> impl Iterator<Item = &str> {
    let behind = title.split(" - ").skip(1);
    let inside = title.split(['(', '[']).skip(1).filter_map(|part| part.split([')', ']']).next());
    behind.chain(inside)
}

fn says(note: &str, words: &[&str]) -> bool {
    let words_of = |text: &str| {
        let clean: String = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        format!(" {} ", clean.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let note = words_of(&note.to_lowercase());
    words.iter().any(|word| note.contains(&words_of(word)))
}

/// What a name adds that is not needed to know the song: who else sings, and which edition it is. A live recording or a
/// remix is another song and keeps its note.
const ADDED: &[&str] = &[
    "feat",
    "ft",
    "featuring",
    "remaster",
    "remastered",
    "remastering",
    "radio edit",
    "single version",
    "album version",
    "deluxe",
    "edition",
    "expanded",
    "bonus track",
    "bonus tracks",
    "bonus track version",
    "mono",
    "stereo",
    "explicit",
];

/// A name without "(feat. ...)", "- Remastered 2011" and the like. Only for showing it.
pub fn shortened(name: &str) -> Cow<'_, str> {
    let added = |note: &str| says(note, ADDED) || note.trim_start().to_lowercase().starts_with("with ");
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') { ')' } else { ']' };
        let Some(end) = rest[open..].find(close).map(|i| open + i) else { break };
        let kept = if added(&rest[open + 1..end]) { rest[..open].trim_end() } else { &rest[..=end] };
        out.push_str(kept);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    let mut parts = out.split(" - ");
    let mut short = parts.next().unwrap_or_default().to_owned();
    for part in parts.filter(|part| !says(part, ADDED)) {
        short.push_str(" - ");
        short.push_str(part);
    }
    // "Song feat. Somebody", without brackets.
    let lower = short.to_ascii_lowercase();
    if let Some(at) = [" feat. ", " ft. ", " featuring "].iter().filter_map(|word| lower.find(word)).min() {
        short.truncate(at);
    }
    let short = short.trim();
    if short.is_empty() || short == name {
        name.into()
    } else {
        short.to_owned().into()
    }
}

impl Rules {
    pub fn matches(&self, song: &Track) -> bool {
        let note = |words: &[&str]| notes(&song.name).any(|n| says(n, words));
        self.live && note(&["live", "en vivo", "ao vivo", "unplugged"])
            || self.remix && note(&["remix", "rmx", "rework", "bootleg", "mashup"])
            || self.speed && note(&["sped up", "speed up", "slowed", "nightcore", "slowed down"])
            || self.karaoke && note(&["karaoke", "instrumental", "instrumental version"])
            || self.explicit && song.explicit
            || self.short && (1..60_000).contains(&song.duration_ms)
            || self.songs.iter().any(|(uri, _)| *uri == song.uri)
            || self.artists.iter().any(|(uri, _)| song.artists.iter().any(|a| a.uri == *uri))
            || self.words(song)
    }

    fn words(&self, song: &Track) -> bool {
        if self.words.trim().is_empty() {
            return false;
        }
        let all = format!("{} {}", song.name, song.artist_names()).to_lowercase();
        self.words.to_lowercase().split(',').map(str::trim).any(|w| !w.is_empty() && all.contains(w))
    }
}

/// After so many songs in a row the next one plays whatever the rules say. A list made of nothing else would be run
/// through at once otherwise.
const IN_A_ROW: u8 = 5;

/// What the skip rules remember from one song to the next.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Skipping {
    in_a_row: u8,
    /// The user asked for this very song.
    chosen: bool,
}

impl App {
    pub fn has(&self, one: BuiltIn) -> bool {
        self.settings.built_in.has(one)
    }

    pub(crate) fn built_in(&mut self, intent: Intent, now: f64, out: &mut Vec<Effect>) {
        match intent {
            Intent::Loop(intent) => self.loop_part(intent, now),
            Intent::ForgetNumbers => self.forget_numbers(now, out),
            Intent::Shuffle(list) => {
                self.to_shuffle = list.filter(|_| self.has(BuiltIn::FairShuffle));
                if self.to_shuffle.is_some() {
                    // What did not come the last time is asked for once more.
                    self.store.retry();
                }
            }
            Intent::Shuffled(list, items) => {
                if self.to_shuffle.take().is_some_and(|wanted| wanted == list) && !items.is_empty() {
                    // The player would mix them once more.
                    self.player.set_shuffle(crate::Shuffle::Off, now);
                    self.apply(Action::Player(Command::SetShuffle(crate::Shuffle::Off)), now, out);
                    let play = Command::PlayItems { context: Some(list), items, start: 0 };
                    self.apply(Action::Player(play), now, out);
                }
            }
        }
    }

    /// Called with every order for the player.
    pub(crate) fn note_choice(&mut self, command: &Command) {
        let song = |start: &Option<StartAt>| start.is_some();
        match command {
            Command::PlayContext { start, .. } => self.skipping = Skipping { chosen: song(start), in_a_row: 0 },
            Command::PlayItems { .. } | Command::PlayQueued(_) | Command::Previous => {
                self.skipping = Skipping { chosen: true, in_a_row: 0 };
            }
            _ => {}
        }
    }

    /// A new song has begun.
    pub(crate) fn follow_rules(&mut self, now: f64, out: &mut Vec<Effect>) {
        if !self.has(BuiltIn::SkipSongs) {
            return;
        }
        let chosen = std::mem::take(&mut self.skipping.chosen);
        // On another device somebody else may be listening.
        let ours = self.player.plays_here() && self.player.allowed.next && self.jam.session.is_none();
        let name: Text = match self.player.playing.as_ref().map(|p| (&p.item, p.kind)) {
            Some((PlaylistItemContent::Track(song), crate::PlayingKind::Audio | crate::PlayingKind::Video))
                if ours && !chosen && self.settings.built_in.skip.matches(song) =>
            {
                song.name.clone()
            }
            _ => {
                self.skipping.in_a_row = 0;
                return;
            }
        };
        if self.skipping.in_a_row >= IN_A_ROW {
            self.skipping.in_a_row = 0;
            self.toasts.show(Message::SkippedEnough, None, now);
            return;
        }
        let row = self.skipping.in_a_row + 1;
        self.toasts.show(Message::Skipped(name), None, now);
        self.apply(Action::Player(Command::Next), now, out);
        self.skipping.in_a_row = row;
    }
}

/// Two releases of a recording differ by the silence at their ends.
const SAME_LENGTH_MS: u64 = 2_000;

/// The uids of songs that are in a list again, each first one left out, or the first that can be played. The same
/// recording on another release counts, when title, artists and length agree. A clean version or a video is another one.
pub fn duplicates<'a>(items: impl IntoIterator<Item = &'a PlaylistItem>) -> Vec<(Arc<str>, Text)> {
    let (mut uris, mut songs) = (HashSet::new(), HashMap::<_, Vec<u64>>::new());
    let mut found = Vec::new();
    let mut items: Vec<_> = items.into_iter().enumerate().collect();
    // What cannot be played anymore goes before what can.
    items.sort_by_key(|(_, item)| match &item.content {
        PlaylistItemContent::Track(song) => !song.playable,
        PlaylistItemContent::Episode(episode) => !episode.playable,
    });
    for (at, item) in items {
        let uri = item.content.uri();
        let mut again = !uris.insert(uri);
        let name = match &item.content {
            PlaylistItemContent::Track(song) => {
                if !song.name.is_empty() && !song.artists.is_empty() {
                    let artists: Vec<&str> = song.artists.iter().map(|a| &*a.name).collect();
                    let artists = artists.join("\n").to_lowercase();
                    let kept =
                        songs.entry((song.name.to_lowercase(), artists, song.explicit, song.is_video)).or_default();
                    again |= kept.iter().any(|ms| ms.abs_diff(song.duration_ms) <= SAME_LENGTH_MS);
                    if !again {
                        kept.push(song.duration_ms);
                    }
                }
                &song.name
            }
            PlaylistItemContent::Episode(episode) => &episode.name,
        };
        if again && !item.uid.is_empty() {
            found.push((at, (item.uid.clone(), name.clone())));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, one)| one).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::player::{Playing, Report};
    use crate::{Event, PlayingKind, Setting};
    use gravify_model::ArtistRef;

    pub(super) fn app() -> App {
        let mut app = App::new(1440, &Default::default());
        app.handle(Event::SignedIn, 0.);
        app
    }

    pub(super) fn song(id: &str, name: &str) -> Track {
        let artist = ArtistRef { uri: Uri::artist("a1"), name: "The Band".into() };
        Track {
            uri: Uri::track(id),
            name: name.into(),
            artists: [artist].into(),
            duration_ms: 200_000,
            ..Track::default()
        }
    }

    #[test]
    fn a_name_loses_only_what_it_adds() {
        for (name, short) in [
            ("Paper Boats (feat. The Lanterns) - Remastered 2011", "Paper Boats"),
            ("Paper Boats [Deluxe Edition]", "Paper Boats"),
            ("Paper Boats (with Ida)", "Paper Boats"),
            ("Paper Boats ft. Ida", "Paper Boats"),
            ("Paper Boats (feat. Ida) [Night Remix]", "Paper Boats [Night Remix]"),
            ("Paper Boats - 2009 Remaster - Live", "Paper Boats - Live"),
            ("Paper Boats (Live) - Mono", "Paper Boats (Live)"),
            ("(I Fold) Paper Boats", "(I Fold) Paper Boats"),
            ("Dancing With Ida", "Dancing With Ida"),
            ("Feature Film", "Feature Film"),
            ("Paper (Boats", "Paper (Boats"),
            ("Übermut (feat. Ida)", "Übermut"),
            ("(Remastered)", "(Remastered)"),
            ("", ""),
        ] {
            assert_eq!(shortened(name), short, "{name}");
        }
    }

    #[test]
    fn a_rule_reads_what_a_title_says_about_the_recording() {
        let live = Rules { live: true, ..Rules::default() };
        for title in ["Song - Live at Wembley", "Song (Live)", "Song [live 1999]", "Song - Ao Vivo"] {
            assert!(live.matches(&song("1", title)), "{title}");
        }
        for title in ["Live and Let Die", "Alive", "Song (Olive Mix)", "Live Forever - Remastered"] {
            assert!(!live.matches(&song("1", title)), "{title}");
        }
        let speed = Rules { speed: true, ..Rules::default() };
        assert!(speed.matches(&song("1", "Song - Sped Up Version")) && !speed.matches(&song("1", "Speed Up")));
        let words = Rules { words: " , choir ,BAND".into(), ..Rules::default() };
        assert!(words.matches(&song("1", "Anything")), "names of artists count too");
        assert!(!Rules { words: " , ".into(), ..Rules::default() }.matches(&song("1", "Anything")));
    }

    pub(super) fn turn(app: &mut App, change: Change) {
        app.act(Action::Set(Setting::BuiltIn(change)), 0.);
    }

    pub(super) fn plays(app: &mut App, song: Track, now: f64) -> Vec<Effect> {
        let mut allowed = app.player.allowed;
        (allowed.next, allowed.seek) = (true, true);
        let playing = Playing {
            uid: song.uri.id().into(),
            item: PlaylistItemContent::Track(Box::new(song)),
            kind: PlayingKind::Audio,
        };
        let duration_ms = playing.item.duration_ms();
        let playing = Some(Arc::new(playing));
        let report = Report { playing, allowed, duration_ms, is_playing: true, speed: 1., ..Report::default() };
        app.handle(Event::Player(Box::new(report)), now)
    }

    fn skips(effects: &[Effect]) -> bool {
        effects.contains(&Effect::Player(Command::Next))
    }

    #[test]
    fn songs_are_skipped_only_when_it_is_on_and_never_the_chosen_one() {
        let mut a = app();
        turn(&mut a, Change::Rule(Rule::Live, true));
        assert!(!skips(&plays(&mut a, song("1", "One (Live)"), 1.)));
        turn(&mut a, Change::Turn(BuiltIn::SkipSongs, true));
        assert!(skips(&plays(&mut a, song("2", "Two (Live)"), 2.)));
        assert_eq!(a.toasts.shown()[0].text, Message::Skipped("Two (Live)".into()));
        assert!(!skips(&plays(&mut a, song("3", "Three"), 3.)));
        let start = Some(StartAt::Item(Uri::track("4")));
        a.act(Action::Player(Command::PlayContext { uri: Uri::album("x"), start, shuffle: None }), 4.);
        assert!(!skips(&plays(&mut a, song("4", "Four (Live)"), 5.)));
        assert!(skips(&plays(&mut a, song("5", "Five (Live)"), 6.)));
    }

    #[test]
    fn a_list_of_nothing_else_is_not_run_through() {
        let mut a = app();
        turn(&mut a, Change::Turn(BuiltIn::SkipSongs, true));
        turn(&mut a, Change::Skip { uri: Uri::artist("a1"), name: "The Band".into(), on: true });
        let skipped =
            (0..7).map(|n| skips(&plays(&mut a, song(&n.to_string(), "Song"), f64::from(n)))).collect::<Vec<_>>();
        assert_eq!(skipped, [true, true, true, true, true, false, true]);
        turn(&mut a, Change::Skip { uri: Uri::artist("a1"), name: String::new(), on: false });
        assert!(!skips(&plays(&mut a, song("x", "Song"), 9.)));
    }

    #[test]
    fn duplicates_keep_the_first_and_know_other_releases() {
        let row = |uid: &str, song: Track| PlaylistItem {
            uid: uid.into(),
            added_at: None,
            added_by: None,
            content: PlaylistItemContent::Track(Box::new(song)),
            mix: Default::default(),
        };
        let longer = Track { duration_ms: 200_900, ..song("other-release", "one") };
        let another = Track { duration_ms: 260_000, ..song("extended", "One") };
        let rows = [
            row("a", song("1", "One")),
            row("b", song("2", "Two")),
            row("c", song("1", "One")),
            row("d", longer),
            row("e", another),
        ];
        let found: Vec<_> = duplicates(&rows).into_iter().map(|(uid, _)| uid.to_string()).collect();
        assert_eq!(found, ["c", "d"]);
        let gone = Track { playable: false, ..song("gone", "One") };
        let rows = [row("a", gone), row("b", song("1", "One")), row("c", song("2", "One"))];
        let found: Vec<_> = duplicates(&rows).into_iter().map(|(uid, _)| uid.to_string()).collect();
        assert_eq!(found, ["a", "c"], "the one that plays stays");
    }

    /// They would be gone from the library of the user.
    #[test]
    fn songs_that_only_look_alike_are_no_duplicates() {
        let row = |uid: &str, song: Track| PlaylistItem {
            uid: uid.into(),
            added_at: None,
            added_by: None,
            content: PlaylistItemContent::Track(Box::new(song)),
            mix: Default::default(),
        };
        let rows = [
            row("a", song("1", "One")),
            row("explicit", Track { explicit: true, ..song("2", "One") }),
            row("video", Track { is_video: true, ..song("3", "One") }),
            row("longer", Track { duration_ms: 203_500, ..song("4", "One") }),
        ];
        assert!(duplicates(&rows).is_empty(), "{:?}", duplicates(&rows));
    }

    #[test]
    fn settings_keep_what_a_newer_version_wrote() {
        let mut b: BuiltIns = serde_json::from_str(r#"{"on":["from-the-future","vim-keys"],"more":1}"#).unwrap();
        assert!(b.has(BuiltIn::VimKeys) && b.change(Change::Turn(BuiltIn::VimKeys, false)));
        assert!(!b.change(Change::Turn(BuiltIn::VimKeys, false)));
        assert!(serde_json::to_string(&b).unwrap().contains("from-the-future"));
        let keys: HashSet<_> = BuiltIn::ALL.iter().map(|b| b.key()).collect();
        assert_eq!(keys.len(), BuiltIn::ALL.len());
    }
}
