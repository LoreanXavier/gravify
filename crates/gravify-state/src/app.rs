//! The whole state of the app and the one place where it changes. The window hands over what the user did as an [`Action`],
//! the runtime hands over what came from outside as an [`Event`], and both get back what has to be done as [`Effect`]s.

use crate::cache::Failure;
use crate::dialogs::{Cover, CoverError, SleepTimer, TimerOptions};
use crate::history::History;
use crate::music::Item as _;
use crate::panels::{LeftState, Panels, PlayingKind, RightPanel, SavedPanels};
use crate::player::{Command, Player, Repeat, Report, Shuffle, StartAt};
use crate::route::{Location, Route};
use crate::sign_in::{SignIn, SignInProblem};
use crate::store::{Answer, Destination, Query, Store, Text};
use crate::toasts::Toasts;
use gravify_model::{
    AccountSetting, ImageSet, MixAction, PlaylistItem, PlaylistMetadataUpdate, PlaylistMix, PlaylistPosition,
    TransitionRecipe, Uri, UriKind,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Starting,
    SignedOut,
    Ready,
}

/// A change on the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Likes a song, saves an album or playlist, follows an artist, show or person. `false` undoes it.
    Save {
        uris: Arc<[Uri]>,
        to: bool,
    },
    MoveLibrary {
        uri: Uri,
        folder: Option<Uri>,
        at: gravify_model::RootlistPosition,
        pinned: bool,
        was_pinned: bool,
    },
    Pin {
        uri: Uri,
        to: bool,
    },
    AddToPlaylist {
        playlist: Uri,
        name: Text,
        items: Arc<[Uri]>,
        at: PlaylistPosition,
    },
    RemoveFromPlaylist {
        playlist: Uri,
        uids: Arc<[Text]>,
    },
    /// Everything that was chosen in the sheet of a song, sent together.
    Curate {
        item: Uri,
        /// Puts it into Liked Songs or Your Episodes, or takes it out.
        saved: Option<bool>,
        add: Arc<[Destination]>,
        remove: Arc<[Destination]>,
        /// Whether one of the own playlists had it before, and has it afterwards.
        placed: [bool; 2],
    },
    MoveInPlaylist {
        playlist: Uri,
        uids: Arc<[Text]>,
        to: PlaylistPosition,
    },
    CreateMixedPlaylist {
        name: Text,
        folder: Option<Uri>,
    },
    /// Turns playlist mixing on/off (`mix-state`, `mix-auto-toggle-*`, or `mix-opt-out`/`mix-remove-opt-out`).
    SetPlaylistMix {
        playlist: Uri,
        action: MixAction,
        revision: Option<Text>,
    },
    /// Duplicates a non-editable mixed playlist with an optional transition override.
    DuplicateMixedPlaylist {
        playlist: Uri,
        item_uid: Option<Text>,
        recipe: Option<Box<TransitionRecipe>>,
    },
    /// Saves or clears (`recipe: None`) a custom transition for one row (`set-transition`).
    SetTransition {
        playlist: Uri,
        item_uid: Text,
        /// The song in that row.
        song: Uri,
        revision: Option<Text>,
        recipe: Option<Box<TransitionRecipe>>,
        previous: Option<(bool, Box<TransitionRecipe>)>,
    },
    CreatePlaylist {
        name: Text,
        items: Arc<[Uri]>,
        folder: Option<Uri>,
        /// It stays private even if the account makes new playlists public.
        private: bool,
    },
    EditPlaylist {
        playlist: Uri,
        update: PlaylistMetadataUpdate,
    },
    PublishPlaylist {
        playlist: Uri,
        public: bool,
    },
    DeletePlaylist(Uri),
    /// Gives up the own place in a list that somebody else shared.
    LeavePlaylist(Uri),
    CreateFolder {
        name: Text,
        folder: Option<Uri>,
        items: Arc<[Uri]>,
    },
    RenameFolder {
        folder: Uri,
        name: Text,
    },
    DeleteFolder(Uri),
    MoveToFolder {
        items: Arc<[Uri]>,
        folder: Option<Uri>,
    },
    EditProfile {
        user: Uri,
        name: Option<Text>,
        photo: Option<Option<Cover>>,
    },
    /// What the own profile shows to others. A missing value stays as it is.
    ProfilePrivacy {
        follows: Option<bool>,
        playlists: Option<bool>,
    },
    Account(AccountSetting, bool),
    ListShuffle {
        list: Uri,
        to: Shuffle,
    },
    HideActivity {
        user: Uri,
        to: bool,
    },
    Block {
        user: Uri,
        to: bool,
    },
    Hide {
        uri: Uri,
        context: Option<Uri>,
        to: bool,
    },
    Exclude {
        uri: Uri,
        to: bool,
    },
    Played {
        episode: Uri,
        to: bool,
    },
    Cover {
        playlist: Uri,
        handle: Option<u64>,
    },
    RateShow {
        uri: Uri,
        stars: u8,
    },
    Timer(SleepTimer),
    RememberSearch(Uri),
    ForgetSearches(Option<Uri>),
    Concerts(crate::concerts::Change),
}

/// Short messages. The words are in the interface, in the language of the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Extension(String, String),
    Jam(crate::jam::Notice),
    /// Added to a playlist, or to Liked Songs and the like when there is no name.
    AddedTo(Option<Text>),
    /// One place was chosen in the sheet of a song: `true` when it was put there.
    Curated(bool, Text, ImageSet),
    ChangesSaved,
    /// Not all songs of a selection are there, so nothing was done with it.
    SelectionLoading,
    AddedToLiked,
    AddedToEpisodes,
    AddedToLibrary,
    AddedToQueue,
    RemovedFromLiked,
    RemovedFromEpisodes,
    Blocked(bool),
    TimerSet,
    SmartShuffle(bool),
    HiddenTrack(Text),
    HiddenArtist,
    RemovedFromLibrary,
    LinkCopied,
    UriCopied,
    LyricsCopied,
    InfoCopied,
    /// The skip rules went past it.
    Skipped(Text),
    SkippedEnough,
    PlaylistPublic(bool),
    CantPlay,
    /// There is nothing on this computer that a song could be heard on.
    NoOutput,
    /// It is there and does not open.
    OutputSilent,
    /// The part that plays did not start, for another reason.
    NoPlayer,
    /// Spotify wants a rest of so many seconds; whether the song is tried again by itself.
    Rests(u32, bool),
    UnableToPlay,
    HiddenFrom(Text),
    ArtistBanned,
    MixCustomOrder,
    MixAutoReordered,
    MixAutoDisabled,
    MixUnsupportedDevice,
    MixVideoDisabled,
    MixUnmixable,
    MixOffline,
    MixDuplicateFailed,
    /// The playlist is there, but not all of its songs.
    PlaylistUnfinished(Text),
    MixSaveFailed,
    /// Home is still the one of the last time.
    HomeOutdated,
    Concerts(crate::concerts::Notice),
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    InstallExtension,
    ExtensionPermissions(String, u64),
    RemoveExtension(String),
    Jam(crate::jam::Prompt),
    /// Asks before the change is made.
    Confirm(Change),
    /// The same for songs that are cut out. Their links are copied when the answer is yes, so that a no leaves what was
    /// copied before.
    Cut {
        change: Change,
        links: Text,
    },
    ConfirmClearQueue,
    /// The user wants to go elsewhere, and the editor of the themes has changes.
    UnsavedTheme,
    /// Gives a place in a song a name.
    Mark {
        song: Uri,
        at_ms: u64,
        name: Text,
    },
    /// Songs that are in a playlist or in Liked Songs again, by their uid or uri. `None` while they are looked for.
    Duplicates {
        playlist: Uri,
        found: Option<Arc<[(Text, Text)]>>,
    },
    RestrictedDevice,
    ClearStorage(crate::settings::Storage),
    SavePreset,
    EditPlaylist(Uri),
    EditProfile(Uri),
    Artwork(gravify_model::ImageSet, UriKind),
    /// Pictures, numbers and the text about an artist.
    Artist(Uri),
    RateShow(Uri),
    RenameFolder(Uri),
    Credits(Uri),
    /// What the metadata of a song say, with its name.
    SongDetails(Uri, Text),
    Curate(Uri),
    BlockUser {
        user: Uri,
        name: Text,
    },
    Rename {
        folder: Uri,
        name: Text,
    },
    Share(Uri),
    Embed(Uri),
    Concerts(crate::concerts::Window),
    Shortcuts,
    About,
    /// The notices about code and fonts of others.
    Licenses,
    Unavailable,
    Subscription,
    Explicit,
    /// Turning Mix on when a non-custom sort and/or Video filter is active (`71860`).
    MixSortConfirm {
        playlist: Uri,
        disables_video: bool,
        changes_sort: bool,
    },
    /// Trying to edit a transition while connected to an unsupported Connect device (`82736`).
    MixUnsupportedDevice {
        device_name: Text,
    },
    /// Trying to save edits on another person's mixed playlist (`33069`).
    MixDuplicate {
        playlist: Uri,
        item_uid: Option<Text>,
        recipe: Option<Box<TransitionRecipe>>,
    },
    /// Non-editable transition info dialog (`82736`: own = mobile coming soon, other = creator only).
    MixViewerInfo {
        own: bool,
    },
    /// Playing a foreign mixed playlist with custom transitions while Shuffle is on (`6918`).
    MixShuffleConfirm {
        playlist: Uri,
    },
    /// Closing / switching transitions / turning off Mix with unsaved transition edits (`33069`).
    MixUnsavedChanges {
        playlist: Uri,
        turn_off_mix: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Translation(crate::translation::Intent),
    KeyTempo(crate::key_tempo::Intent),
    BuiltIn(crate::builtin::Intent),
    Jam(crate::jam::Intent),
    Go(Location),
    /// The answer to [`Dialog::UnsavedTheme`].
    LeaveTheme {
        save: bool,
    },
    /// Opens the page of an item, if it has one.
    Open(Uri),
    Replace(Location),
    /// Back is -1, forward is 1.
    Travel(isize),
    Scrolled,

    /// The page on screen shows this.
    Want(Query),
    WantRows(Query, Range<usize>),
    TryAgain,
    UpdatesOpen(bool),
    /// The pointer rests on it or presses it, so its page will probably be opened.
    Prepare(Uri),
    MoreUpdates,
    ReadUpdate(usize),
    /// Everything is fetched again when it is shown. What is there stays visible until then.
    Reload,
    Set(crate::Setting),
    SettingsTask(crate::SettingsTask),
    Music(crate::music::Setting),

    TogglePlay,
    PlayEpisode {
        episode: Uri,
        position_ms: u64,
    },
    Seek(u64),
    SeekBy(i64),
    CycleRepeat,
    ToggleRemaining,
    ShuffleMenuShown,
    SetRepeat(Repeat),
    /// For the list that plays.
    SetShuffle(Shuffle),
    /// For the list of a page, whether it plays or not.
    SetListShuffle {
        list: Uri,
        to: Shuffle,
    },
    RemoveSuggestion(Text),
    SetVolume(f32),
    WheelVolume(f32),
    ToggleMute,
    /// Everything that needs no check against the state.
    Player(Command),

    RightButton {
        panel: RightPanel,
        same_subject: bool,
    },
    CloseRight,
    ShowCanvas(bool),
    Device(crate::DeviceRequest),
    Library(crate::library::Choice),
    LibraryFullscreen(bool),
    SetLeft(LeftState),
    DragLeft(i32),
    DragRight(i32),
    DoubleClickLeft,

    Do(Change),
    Curate(Uri),
    EpisodeView(crate::store::EpisodeView),
    ChooseCover,
    LogOut,
    /// Starts the player again when it is not there, and looks which outputs there are.
    LookForPlayer,
    Exit,
    ShowDialog(Option<Dialog>),
    /// The dialog was answered with yes.
    Confirmed,
    /// Title and artists, for people.
    CopyInfo(String),
    Copy {
        text: String,
        is_link: bool,
    },
    CopyLyrics(String),
    OpenUrl(String),
    /// Opens the station that belongs to a song or an artist.
    Radio(Uri),
    /// Requests a collaborator invite token (`POST /playlist-permission/v1/playlist/{id}/permission-grant`).
    InviteCollaborators(Uri),
    SignIn,
    CancelSignIn,
    RowNotice {
        message: Message,
        undo: Option<Change>,
    },
    DismissToast(u64),
    ToastAction(u64),
}

#[derive(Clone, Debug)]
pub enum Event {
    Translation(crate::translation::Update),
    Jam(u64, Result<gravify_model::jam::Reply, Failure>),
    Social(gravify_model::jam::Push),
    Together(crate::jam::Together),
    SignedIn,
    SignedOut,
    /// What became of [`Effect::SignIn`]. Approval arrives as [`Event::SignedIn`].
    SignIn(SignIn),
    Online(bool),
    TimerOptions(Option<TimerOptions>),
    UserTopTracks(bool),
    Updates(crate::feeds::Updates),
    UpdatesFailed,
    /// Whether the account has updates it has not read. The menu asks for none before this has arrived once.
    UpdatesUnread(bool),
    /// What's New has something that was not there before.
    NewReleases,
    SettingsLoaded(Box<crate::Settings>),
    SettingsInfo(Box<crate::settings::Info>),
    /// What came of a theme file or a picture that the user chose.
    Theme(crate::theme::Intent),
    StorageUsage(Result<crate::settings::Usage, Failure>),
    /// The devices that can play sound: id, name, and whether they are plugged in.
    Outputs(Vec<crate::settings::Output>),
    CoverChosen {
        request: u64,
        result: Result<Option<Cover>, CoverError>,
    },
    Answer(Query, Result<Answer, Failure>),
    /// Cached Home or Library data loaded from disk at startup so the first frame shows real content immediately.
    Seed(Query, Answer),
    /// Shuffle of a list was changed in another program.
    ListShuffle(gravify_model::ListShuffle),
    Player(Box<Report>),
    /// The songs in the folders of the settings. Comes after [`Effect::LookForLocalFiles`] and whenever there are others.
    LocalFiles(Arc<gravify_model::LocalSongs>),
    /// Sent only when the order, current source or history changes.
    Queue(crate::Queue),
    /// A replacement list from Connect discovery.
    Devices(Arc<[crate::Device]>),
    /// Extra device capabilities from Connect discovery.
    DeviceFeatures(std::collections::HashMap<crate::store::Text, crate::DeviceFeatures>),
    /// The player could not do something.
    PlayerFailed,
    /// Nothing can be played before the player starts. It says whether the sound output is what is missing.
    PlayerMissing {
        output: bool,
    },
    /// The player had only explicit content to play and that is turned off.
    PlayerRefused,
    /// The output did not open, also after some tries. The song waits on pause.
    PlayerMute,
    /// Spotify wants no more songs to be asked for during the next `seconds`. With `again` the player tries it once more.
    PlayerRests {
        seconds: u32,
        again: bool,
    },
    /// The uri is that of the thing that was created, if any.
    Changed(Change, Result<Option<Uri>, Failure>),
    /// The playlist that answers [`Effect::Radio`].
    Radio(Result<Uri, Failure>),
    /// Answer to [`Effect::InviteCollaborators`].
    CollaboratorInvite {
        playlist: Uri,
        /// What the link needs so that whoever opens it may edit the playlist.
        token: Result<Text, Failure>,
    },
    LibraryChanged,
    PlaylistChanged(Uri),
    /// The computer goes to sleep.
    Suspending,
    /// It is awake again.
    Resumed,
    WindowSize {
        width: i32,
        scale_percent: u32,
        screen: (i32, i32),
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Translation(crate::translation::Request),
    Jam(u64, gravify_model::jam::Request),
    Fetch(Query),
    /// A song that lies on somebody's PC is shown. Answered by [`Event::LocalFiles`], from then on for every change.
    LookForLocalFiles,
    Player(Command),
    Change(Change),
    Copy(String),
    ChooseCover {
        request: u64,
    },
    LogOut,
    LookForPlayer,
    Exit,
    OpenUrl(String),
    Radio(Uri),
    InviteCollaborators(Uri),
    /// The library changed, here or on another device.
    LibraryNews,
    SignIn,
    CancelSignIn,
    /// Sizes and open panels have changed and should be written soon.
    SavePanels,
    SaveSettings,
    SaveKeyTempo,
    SaveNumbers {
        /// Nothing older may be left on the disk either.
        forget: bool,
    },
    FetchUpdates(Option<Arc<str>>),
    ResetUpdates(Arc<str>),
    SeenReleases(Arc<[Arc<str>]>),
    /// Report unread updates and new releases until the account signs out.
    WatchUpdates,
    SettingsTask(crate::SettingsTask),
}

/// Per-pair transition recipes keyed by `(track_a_uri, track_b_uri)`.
pub type PairTransitions = HashMap<(Uri, Uri), TransitionRecipe>;

struct PendingPlaylistEdit {
    pending: u32,
    any_ok: bool,
    name: Text,
    description: Text,
    public: Option<bool>,
    total_count: u64,
    rows: Option<crate::Rows<PlaylistItem>>,
}

/// Changes to the mixing of a playlist that the server has not answered yet. Answers from before them still arrive.
#[derive(Default)]
struct MixEdit {
    pending: u32,
    any_ok: bool,
    had_sort: bool,
    /// How it was mixed before the first of them, and how it is shown.
    mix: Option<(PlaylistMix, PlaylistMix)>,
    /// The same for the transition behind each row.
    transitions: Vec<(Text, Option<TransitionRecipe>, Option<TransitionRecipe>)>,
}

pub struct App {
    pub jam: crate::jam::Jam,
    pub phase: Phase,
    pub sign_in: SignIn,
    logging_out: bool,
    /// There is no sound output, as far as anybody told.
    no_output: bool,
    looking: bool,
    pub online: bool,
    /// No request for leaving a shared playlist is known. Until this is true the menu has no entry for it. Only tests turn it on.
    pub knows_leaving: bool,
    pub history: History,
    pub panels: Panels,
    pub player: Player,
    pub device_controls: crate::DeviceControls,
    pub store: Store,
    pub translation: crate::translation::Translation,
    pub key_tempo: gravify_model::key_tempo::KeyTempoStore,
    pub music: crate::music::Settings,
    pub updates: crate::feeds::Inbox,
    /// There is news nobody has looked at yet.
    pub fresh_releases: bool,
    pub settings: crate::Settings,
    /// A theme that is only tried, and the one in the editor.
    pub look: crate::theme::Live,
    pub settings_info: crate::settings::Info,
    pub toasts: Toasts<Message, Action>,
    pub dialog: Option<Dialog>,
    pub timer: Option<TimerOptions>,
    /// When the running sleep timer ends. `None` without one, and while it waits for the end of the item.
    pub timer_until: Option<f64>,
    pub cover: Option<Result<Cover, CoverError>>,
    pub choosing_cover: bool,
    pub saving_profile: bool,
    /// Playlists whose link is on its way.
    inviting: HashSet<Uri>,
    /// Changes to what the profile shows that are on their way. An answer from before them is old.
    pub(crate) saving_privacy: usize,
    /// The same for the settings of the account.
    saving_account: usize,
    /// Changes of hidden things on their way. Until they are done an answer may be older than what is shown.
    hiding: usize,
    /// Goes up when other songs or artists are hidden than before: see [`App::hidden`].
    pub hidden_changes: u64,
    /// Goes up when a playlist's mix state or transitions change: see [`App::playing_playlist_mix`].
    pub mix_changes: u64,
    /// Goes up when the transition to the song that comes next changes: see [`App::next_transition`].
    pub next_mix_changes: u64,
    pub(crate) next_mix: crate::mix_next::NextMix,
    pub profile_save_failed: bool,
    pub user_top_tracks: bool,
    pub episode_view: crate::store::EpisodeView,
    pending_episode: Option<(Uri, u64, f64)>,
    cover_request: u64,
    pub open_now_playing: bool,
    pub show_canvas: bool,
    /// Where the page on screen is scrolled to. The page writes it, the history reads it.
    pub scroll_top: f32,
    swept_at: f64,
    /// When the last frame was drawn.
    drawn_at: f64,
    playlist_edits: HashMap<Uri, PendingPlaylistEdit>,
    mix_edits: HashMap<Uri, MixEdit>,
    /// Shuffle warnings already shown for `(playlist, referrer)` (`6918`).
    pub mix_shuffle_warned: HashSet<(Uri, &'static str)>,
    /// Unsupported-device Connect notices already shown for `(context, device_id)` (`97471`).
    pub mix_device_warned: HashSet<(Uri, Text)>,
    /// One page is fetched ahead at a time.
    preparing: Option<(Query, f64)>,
    pub(crate) skipping: crate::builtin::Skipping,
    /// The part of the song that is repeated.
    pub looping: Option<crate::builtin::Loop>,
    /// The list that plays in a random order once all of it is loaded.
    pub to_shuffle: Option<Uri>,
    pub listening: crate::builtin::Listening,
    /// Polite background preloads (remaining library pages, top playlists' first page).
    preload: VecDeque<Query>,
    preload_in_flight: Option<(Query, f64)>,
    preload_after: f64,
    preloaded_library: bool,
    /// Artist and album of the song, and from when on. Somebody who skips through a list asks for none of them.
    song_pages: (Vec<Query>, f64),
}

/// Seconds until the songs in the own playlists are looked up: after the first page, after what others did, and after
/// an own change.
const PLACED_AT_START: f64 = 3.0;
const PLACED_AFTER_NEWS: f64 = 3.0;
const PLACED_AFTER_CHANGE: f64 = 0.5;
const PRELOAD_AT_START: f64 = 2.5;
const PRELOAD_SONG_AFTER: f64 = 2.0;
const PRELOAD_BACKOFF_429: f64 = 60.0;
const PRELOAD_LIBRARY_ROWS: usize = 200;
const PRELOAD_TOP_PLAYLISTS: usize = 4;
const SWEEP_EVERY: f64 = 60.0;

impl App {
    pub fn new(window_width: i32, panels: &SavedPanels) -> Self {
        Self {
            jam: Default::default(),
            phase: Phase::Starting,
            sign_in: SignIn::Idle,
            logging_out: false,
            no_output: false,
            looking: false,
            online: true,
            knows_leaving: false,
            history: History::new(Route::Home.into()),
            panels: Panels::new(window_width, panels),
            player: Player::default(),
            device_controls: Default::default(),
            store: Store::default(),
            translation: Default::default(),
            key_tempo: Default::default(),
            music: Default::default(),
            updates: Default::default(),
            fresh_releases: false,
            look: Default::default(),
            settings: crate::Settings {
                panels: panels.clone(),
                compact_library: panels.library.layout == crate::library::Layout::Compact,
                ..Default::default()
            },
            settings_info: Default::default(),
            toasts: Toasts::default(),
            dialog: None,
            timer: None,
            timer_until: None,
            cover: None,
            choosing_cover: false,
            saving_profile: false,
            inviting: HashSet::new(),
            saving_privacy: 0,
            saving_account: 0,
            hiding: 0,
            hidden_changes: 0,
            mix_changes: 0,
            next_mix_changes: 0,
            next_mix: Default::default(),
            profile_save_failed: false,
            user_top_tracks: false,
            episode_view: Default::default(),
            pending_episode: None,
            cover_request: 0,
            open_now_playing: true,
            show_canvas: true,
            scroll_top: 0.0,
            swept_at: 0.0,
            drawn_at: 0.0,
            playlist_edits: HashMap::new(),
            mix_edits: HashMap::new(),
            mix_shuffle_warned: HashSet::new(),
            mix_device_warned: HashSet::new(),
            preparing: None,
            skipping: Default::default(),
            looping: None,
            to_shuffle: None,
            listening: Default::default(),
            preload: VecDeque::new(),
            preload_in_flight: None,
            preload_after: f64::INFINITY,
            preloaded_library: false,
            song_pages: (Vec::new(), f64::INFINITY),
        }
    }

    pub fn can_smart_shuffle(&self) -> bool {
        self.player.allowed.smart_shuffle && self.may_smart_shuffle()
    }

    /// For a list that does not play yet.
    pub(crate) fn may_smart_shuffle(&self) -> bool {
        self.online
            && self.settings.smart_shuffle
            && !self.player.devices.iter().any(|d| !d.local && (d.active || d.connecting))
    }

    pub fn next_shuffle(&self) -> Shuffle {
        match self.player.shuffle.get() {
            Shuffle::Off => Shuffle::On,
            Shuffle::On if self.can_smart_shuffle() => Shuffle::Smart,
            _ => Shuffle::Off,
        }
    }

    pub fn page(&self) -> &Location {
        self.history.current()
    }

    pub fn act(&mut self, action: Action, now: f64) -> Vec<Effect> {
        let mut out = Vec::new();
        let panels = self.panels.save();
        self.apply(action, now, &mut out);
        if self.panels.save() != panels {
            out.push(Effect::SavePanels);
        }
        self.finish(now, out)
    }

    pub(crate) fn apply(&mut self, action: Action, now: f64, out: &mut Vec<Effect>) {
        if self.jam.restricts(&action) {
            self.jam_notice(crate::jam::Notice::Restricted, now);
            return;
        }
        if self.asks_about_theme(&action) {
            return;
        }
        match action {
            Action::Translation(intent) => self.translate(intent, out),
            Action::KeyTempo(intent) => self.handle_key_tempo(intent, out),
            Action::BuiltIn(intent) => self.built_in(intent, now, out),
            Action::Jam(intent) => self.jam_action(intent, now, out),
            Action::Player(Command::StartJam) => self.jam_action(crate::jam::Intent::Start(None), now, out),
            Action::Go(to) => self.go(to),
            Action::UpdatesOpen(open) => self.updates.open(open, now, out),
            Action::Prepare(uri) => self.prepare(uri, now, out),
            Action::MoreUpdates => self.updates.more(out),
            Action::ReadUpdate(index) => {
                if let Some(uri) = self.updates.read(index) {
                    self.apply(Action::Open(uri), now, out);
                }
            }
            Action::Set(setting) => self.set_preference(setting, out),
            Action::SettingsTask(task) => {
                if task == crate::SettingsTask::CopyLog {
                    self.toasts.show(Message::InfoCopied, None, now);
                }
                self.settings_task(task, out);
            }
            Action::EpisodeView(view) => self.episode_view = view,
            Action::Open(uri) => {
                if let Some(route) = Route::of(&uri) {
                    // The /show address alone cannot distinguish books from podcasts.
                    if uri.kind() == UriKind::Audiobook {
                        self.apply(Action::Want(Query::Audiobook(uri, 0)), now, out);
                    }
                    self.go(route.into());
                }
            }
            Action::Replace(to) => {
                self.history.replace(to, self.scroll_top);
                self.scroll_top = 0.0;
                self.page_changed();
            }
            Action::Travel(by) => {
                if self.history.go(by, self.scroll_top, now) {
                    self.scroll_top = 0.0;
                    self.page_changed();
                }
            }
            Action::Scrolled => self.history.cancel_restore(),

            Action::Want(query) => {
                if self.may_fetch() && self.store.want(&query, now) {
                    out.push(Effect::Fetch(query.at(0)));
                }
            }
            Action::WantRows(query, visible) => {
                if self.may_fetch() {
                    out.extend(self.store.want_rows(&query, visible, now).into_iter().map(Effect::Fetch));
                }
            }
            Action::Music(setting) => {
                let by_sound = self.music.by.by_sound();
                self.music.apply(setting);
                if by_sound && !self.music.by.by_sound() {
                    self.store.audio.let_go();
                }
            }
            Action::TryAgain => self.store.retry(),
            Action::Reload => self.store.outdate_all(),

            Action::PlayEpisode { episode, position_ms } => {
                if self.may_fetch() {
                    // A seek must never land on the old track while Connect changes items.
                    self.pending_episode = Some((episode.clone(), position_ms, now + 30.0));
                    let mut play = Command::PlayContext { uri: episode, start: None, shuffle: None };
                    self.fill_shuffle(&mut play, now);
                    out.push(Effect::Player(play));
                }
            }
            Action::TogglePlay => {
                let command = self.player.toggle_play(now);
                if command == Some(Command::Resume) {
                    let kind = self.player.playing.as_ref().map_or(PlayingKind::Audio, |p| p.kind);
                    self.panels.with_right(|r| r.play_pressed(kind));
                    if let Some(ctx) = self.player.context.as_ref().map(|c| c.uri.clone()) {
                        self.maybe_warn_mix_shuffle(&ctx, "actionBar", self.player.shuffle.get());
                    }
                }
                out.extend(command.map(Effect::Player));
            }
            Action::Seek(ms) => out.extend(self.player.seek_to(ms, now).map(Effect::Player)),
            Action::SeekBy(ms) => out.extend(self.player.seek_by(ms, now).map(Effect::Player)),
            Action::CycleRepeat => out.extend(self.player.cycle_repeat(now).map(Effect::Player)),
            Action::ToggleRemaining => self.panels.remaining ^= true,
            Action::ShuffleMenuShown => self.panels.shuffle_menu_count = (self.panels.shuffle_menu_count + 1).min(3),
            Action::SetShuffle(Shuffle::Smart) if !self.can_smart_shuffle() => {}
            Action::SetShuffle(to) => {
                let was_smart = self.player.shuffle.get() == Shuffle::Smart;
                if let Some(command) = self.player.set_shuffle(to, now) {
                    out.push(Effect::Player(command));
                    if was_smart != (to == Shuffle::Smart) {
                        self.toasts.show(Message::SmartShuffle(!was_smart), None, now);
                    }
                    self.choose_for_playing(to, now, out);
                }
            }
            Action::SetListShuffle { list, to } => self.set_list_shuffle(list, to, now, out),
            Action::SetRepeat(to) => out.extend(self.player.set_repeat(to, now).map(Effect::Player)),
            Action::RemoveSuggestion(uid) => {
                let player = &self.player;
                if player.queue.current_source == crate::QueueSource::Suggestion
                    && player.playing.as_ref().is_some_and(|p| p.uid == uid)
                    && player.allowed.next
                {
                    self.apply(Action::Player(Command::Next), now, out);
                } else if player.upcoming().iter().any(|r| r.uid == uid && r.source == crate::QueueSource::Suggestion) {
                    self.apply(Action::Player(Command::RemoveFromQueue([uid].into())), now, out);
                }
            }
            Action::SetVolume(to) => out.extend(self.player.set_volume(to, now).map(Effect::Player)),
            Action::WheelVolume(delta) => out.extend(self.player.wheel_volume(delta, now).map(Effect::Player)),
            Action::ToggleMute => out.extend(self.player.toggle_mute(now).map(Effect::Player)),
            Action::Player(Command::SetSpeed(speed)) if self.may_fetch() => {
                out.extend(self.player.set_speed(speed, now).map(Effect::Player));
            }
            Action::Player(Command::SetShuffle(Shuffle::Smart)) if !self.can_smart_shuffle() => {}
            Action::Player(Command::PlayContext { uri, start, shuffle: Some(Shuffle::Smart) })
                if !self.online || !self.settings.smart_shuffle =>
            {
                self.apply(Action::Player(Command::PlayContext { uri, start, shuffle: Some(Shuffle::On) }), now, out);
            }
            Action::Player(mut command) => {
                if self.may_fetch() {
                    self.fill_shuffle(&mut command, now);
                    self.note_choice(&command);
                    if matches!(
                        command,
                        Command::PlayContext { .. }
                            | Command::PlayItems { .. }
                            | Command::PlayQueued(_)
                            | Command::Next
                            | Command::Previous
                    ) {
                        self.pending_episode = None;
                    }
                    // Explicit Next cancels repeat one. Natural completion leaves it alone.
                    if command == Command::Next && self.player.allowed.next && self.player.repeat.get() == Repeat::Track
                    {
                        self.player.repeat.want(Repeat::Off, now);
                    }
                    if let Command::PlayContext { uri, start, shuffle } = &command {
                        let effective = shuffle.unwrap_or_else(|| self.player.shuffle.get());
                        let referrer = if start.is_some() { "tracklistRow" } else { "actionBar" };
                        self.maybe_warn_mix_shuffle(uri, referrer, effective);
                    }
                    if let Command::AddToQueue(uris) = &command {
                        if !uris.is_empty() {
                            self.toasts.show(Message::AddedToQueue, None, now);
                        }
                    }
                    out.push(Effect::Player(command));
                }
            }

            Action::RightButton { panel, same_subject } => self.panels.with_right(|r| r.button(panel, same_subject)),
            Action::ShowCanvas(show) => {
                self.set_preference(crate::Setting::Switch(crate::settings::Switch::Canvas, show), out);
            }
            Action::Device(request) => {
                if self.may_fetch() {
                    self.device_controls.request(request, &self.player.devices);
                }
            }
            Action::CloseRight => self.panels.with_right(|r| r.close()),
            Action::Library(choice) => {
                Arc::make_mut(&mut self.panels.library).choose(choice);
                self.settings.compact_library = self.panels.library.layout == crate::library::Layout::Compact;
            }
            Action::LibraryFullscreen(full) => self.panels.library_fullscreen = full,
            Action::SetLeft(state) => self.panels.set_left_state(state),
            Action::DragLeft(width) => self.panels.drag_left(width),
            Action::DragRight(width) => self.panels.drag_right(width),
            Action::DoubleClickLeft => self.panels.double_click_left(),

            Action::Do(change) => {
                if self.may_fetch() {
                    self.start(change, out);
                }
            }
            Action::Curate(uri) => {
                if self.may_fetch() && uri.kind().can_be_curated() {
                    if self.store.is_curated(&uri) {
                        self.apply(Action::ShowDialog(Some(Dialog::Curate(uri))), now, out);
                    } else {
                        self.start(Change::Save { uris: [uri].into(), to: true }, out);
                    }
                }
            }
            Action::LogOut if self.may_fetch() => {
                self.logging_out = true;
                out.push(Effect::LogOut);
            }
            Action::Exit => out.push(Effect::Exit),
            Action::LookForPlayer if self.may_fetch() => {
                self.looking = true;
                out.push(Effect::LookForPlayer);
            }
            Action::LookForPlayer => {}
            Action::ChooseCover
                if matches!(self.dialog, Some(Dialog::EditPlaylist(_) | Dialog::EditProfile(_)))
                    && !self.choosing_cover =>
            {
                self.cover_request = self.cover_request.wrapping_add(1);
                self.choosing_cover = true;
                out.push(Effect::ChooseCover { request: self.cover_request });
            }
            Action::LogOut | Action::ChooseCover => {}
            Action::ShowDialog(dialog) => {
                if matches!(dialog, Some(Dialog::Curate(_))) {
                    self.toasts.dismiss_actions(|a| matches!(a, Action::ShowDialog(Some(Dialog::Curate(_)))), now);
                }
                self.profile_save_failed = false;
                self.cover = None;
                self.choosing_cover = false;
                self.dialog = dialog;
                self.stay_with_theme();
            }
            Action::LeaveTheme { save } => {
                if self.dialog == Some(Dialog::UnsavedTheme) {
                    self.dialog = None;
                    let to = self.leave_theme(save);
                    out.push(Effect::SaveSettings);
                    if let Some(to) = to {
                        self.apply(to, now, out);
                    }
                }
            }
            Action::Confirmed => match self.dialog.take() {
                Some(Dialog::Confirm(change)) if self.may_fetch() => self.start(change, out),
                Some(Dialog::Cut { change, links }) if self.may_fetch() => {
                    self.apply(Action::Copy { text: links.to_string(), is_link: true }, now, out);
                    self.start(change, out);
                }
                Some(Dialog::BlockUser { user, .. }) if self.may_fetch() && self.online => {
                    self.start(Change::Block { user, to: true }, out)
                }
                Some(Dialog::ClearStorage(storage)) if self.can_clear(storage) => {
                    out.push(Effect::SettingsTask(crate::SettingsTask::Clear(storage)))
                }
                Some(Dialog::Explicit) => self.go(Route::Settings.into()),
                Some(Dialog::ConfirmClearQueue) if self.may_fetch() => out.push(Effect::Player(Command::ClearQueue)),
                Some(Dialog::Duplicates { playlist, found: Some(found) }) if self.may_fetch() && self.online => {
                    let uids: Arc<[Text]> = found.iter().map(|(uid, _)| uid.clone()).collect();
                    if playlist.is_liked_songs() {
                        let uris: Arc<[Uri]> = uids.iter().filter_map(|uid| Uri::parse(uid).ok()).collect();
                        if !uris.is_empty() {
                            self.start(Change::Save { uris, to: false }, out);
                        }
                    } else if !uids.is_empty() {
                        self.start(Change::RemoveFromPlaylist { playlist, uids }, out);
                    }
                }
                Some(Dialog::MixSortConfirm { playlist, .. }) if self.may_fetch() && self.online => {
                    self.music.by = crate::music::Sort::Custom;
                    self.music.descending = false;
                    let revision = self.store.playlists.view(&playlist).ready().and_then(|l| l.info.revision.clone());
                    self.start(
                        Change::SetPlaylistMix { playlist, action: MixAction::OwnerToggle(true), revision },
                        out,
                    );
                }
                Some(Dialog::MixDuplicate { playlist, item_uid, recipe }) if self.may_fetch() && self.online => {
                    self.start(Change::DuplicateMixedPlaylist { playlist, item_uid, recipe }, out);
                }
                Some(Dialog::MixShuffleConfirm { playlist }) => {
                    // The player may not have begun with it yet.
                    self.player.set_shuffle(Shuffle::Off, now);
                    self.apply(Action::Player(Command::SetShuffle(Shuffle::Off)), now, out);
                    self.choose_shuffle(&playlist, Shuffle::Off, out);
                }
                Some(Dialog::MixUnsavedChanges { playlist, turn_off_mix }) => {
                    if self.panels.right_panel.open() == Some(RightPanel::EditTransition) {
                        self.panels.with_right(|r| r.close());
                    }
                    if turn_off_mix && self.may_fetch() && self.online {
                        let revision =
                            self.store.playlists.view(&playlist).ready().and_then(|l| l.info.revision.clone());
                        self.start(
                            Change::SetPlaylistMix { playlist, action: MixAction::OwnerToggle(false), revision },
                            out,
                        );
                    }
                }
                _ => {}
            },
            Action::Copy { text, is_link } => {
                out.push(Effect::Copy(text));
                self.toasts.show(if is_link { Message::LinkCopied } else { Message::UriCopied }, None, now);
            }
            Action::CopyLyrics(text) => {
                out.push(Effect::Copy(text));
                self.toasts.show(Message::LyricsCopied, None, now);
            }
            Action::CopyInfo(text) => {
                out.push(Effect::Copy(text));
                self.toasts.show(Message::InfoCopied, None, now);
            }
            Action::OpenUrl(url) => out.push(Effect::OpenUrl(url)),
            Action::Radio(_) if !self.online => self.toasts.show(Message::Failed(Failure::Offline), None, now),
            Action::Radio(uri) if self.may_fetch() => out.push(Effect::Radio(uri)),
            Action::Radio(_) => {}
            Action::InviteCollaborators(_) if !self.online => {
                self.toasts.show(Message::Failed(Failure::Offline), None, now)
            }
            // Every answer is a new link, and the one before would be lost.
            Action::InviteCollaborators(playlist) if self.may_fetch() && self.inviting.insert(playlist.clone()) => {
                out.push(Effect::InviteCollaborators(playlist))
            }
            Action::InviteCollaborators(_) => {}
            Action::SignIn => {
                if self.phase == Phase::SignedOut && matches!(self.sign_in, SignIn::Idle | SignIn::Failed(_)) {
                    self.sign_in = SignIn::Starting;
                    out.push(Effect::SignIn);
                }
            }
            Action::CancelSignIn => {
                self.sign_in = SignIn::Idle;
                out.push(Effect::CancelSignIn);
            }
            Action::RowNotice { message, undo } => self.toasts.show(message, undo.map(Action::Do), now),
            Action::DismissToast(id) => self.toasts.dismiss(id, now),
            Action::ToastAction(id) => {
                if let Some(action) = self.toasts.take_action(id, now) {
                    self.apply(action, now, out);
                }
            }
        }
    }

    pub fn handle(&mut self, event: Event, now: f64) -> Vec<Effect> {
        let mut out = Vec::new();
        let panels = self.panels.save();
        match event {
            Event::Updates(page) => {
                if self.may_fetch() {
                    self.updates.arrived(page, now);
                }
            }
            Event::UpdatesFailed => self.updates.failed(),
            Event::UpdatesUnread(unread) => {
                if self.may_fetch() {
                    self.updates.told(unread);
                }
            }
            Event::NewReleases => {
                if self.may_fetch() {
                    self.store.releases.outdate_all();
                    self.fresh_releases = self.page().route != Route::WhatsNew;
                }
            }
            Event::SettingsLoaded(settings) => self.restore_settings(*settings),
            Event::SettingsInfo(info) => self.set_settings_info(*info),
            Event::Theme(intent) => return self.act(Action::Set(crate::Setting::Theme(intent)), now),
            Event::StorageUsage(usage) => self.settings_info.usage = Some(usage),
            Event::Outputs(outputs) => {
                let none = !outputs.iter().any(|o| o.available);
                self.settings_info.outputs = outputs;
                let said = std::mem::replace(&mut self.no_output, none);
                if none && (!said || self.looking) {
                    self.toasts.show(Message::NoOutput, Some(Action::LookForPlayer), now);
                }
                self.looking = false;
            }
            Event::PlayerMissing { output } => {
                (self.no_output, self.looking) = (output, false);
                if self.may_fetch() {
                    self.pending_episode = None;
                    self.player.revert_optimistic();
                    let why = if output { Message::NoOutput } else { Message::NoPlayer };
                    self.toasts.show(why, Some(Action::LookForPlayer), now);
                }
            }
            Event::UserTopTracks(enabled) => self.user_top_tracks = enabled,
            Event::Translation(update) => {
                if self.phase == Phase::Ready {
                    self.translation.update(update);
                }
            }
            Event::Jam(id, result) => self.jam_reply(id, result, now, &mut out),
            Event::Social(push) => {
                if self.may_fetch() {
                    self.jam_push(push, now, &mut out)
                }
            }
            Event::Together(together) => self.jam.together = together,
            Event::Radio(Ok(uri)) => self.apply(Action::Open(uri), now, &mut out),
            Event::Radio(Err(failure)) => self.toasts.show(Message::Failed(failure), None, now),
            // Whoever signed out meanwhile did not ask for it.
            Event::CollaboratorInvite { playlist, token } => match token {
                _ if !self.inviting.remove(&playlist) => {}
                Ok(token) => {
                    let url = format!("https://open.spotify.com/playlist/{}?pt={token}", playlist.id());
                    self.apply(Action::Copy { text: url, is_link: true }, now, &mut out);
                }
                Err(failure) => self.toasts.show(Message::Failed(failure), None, now),
            },
            Event::SignedIn => {
                self.phase = Phase::Ready;
                self.sign_in = SignIn::Idle;
                self.store.retry();
                self.store.placed.ask_at(now + PLACED_AT_START);
                self.preload_after = now + PRELOAD_AT_START;
                out.push(Effect::WatchUpdates);
                self.apply(Action::Want(Query::AccountSettings), now, &mut out);
                self.apply(Action::Want(Query::ListShuffles), now, &mut out);
            }
            Event::SignedOut => {
                self.translation.cancel(&mut out);
                // Nothing of the old account may stay visible.
                let mut saved = self.panels.save();
                let mut library = crate::library::SavedLibrary::default();
                if self.settings.compact_library {
                    library.choose(crate::library::Choice::Layout(crate::library::Layout::Compact));
                }
                saved.library = Arc::new(library);
                saved.jam_dismissed = [false, false];
                if matches!(
                    saved.right,
                    Some(
                        RightPanel::EditTransition
                            | RightPanel::AssistedCuration
                            | RightPanel::FriendActivity
                            | RightPanel::Puffin
                    )
                ) {
                    saved.right = None;
                }
                let width = self.panels.window();
                // They belong to this computer. A later change must not write the defaults over them.
                let (mut settings, mut info) =
                    (std::mem::take(&mut self.settings), std::mem::take(&mut self.settings_info));
                let account_settings_changed = settings.clear_account_state();
                let old_settings_panels = std::mem::replace(&mut settings.panels, saved.clone());
                if account_settings_changed {
                    out.push(Effect::SaveSettings);
                }
                if old_settings_panels != saved && saved == panels {
                    out.push(Effect::SavePanels);
                }
                let ended = self.phase == Phase::Ready && !self.logging_out;
                (info.explicit_locked, info.private_session_seconds, info.activity_known) = (false, None, false);
                info.lossless = false;
                let listening = self.listening.at_rest();
                // The songs on this PC are the same for everybody, and the runtime tells of them only once.
                let local = std::mem::take(&mut self.store.local);
                *self = Self {
                    listening,
                    show_canvas: settings.canvas,
                    settings,
                    settings_info: info,
                    translation: crate::translation::Translation {
                        serial: self.translation.serial,
                        ..Default::default()
                    },
                    cover_request: self.cover_request,
                    online: self.online,
                    open_now_playing: self.open_now_playing,
                    ..Self::new(width, &saved)
                };
                self.store.local = local;
                self.phase = Phase::SignedOut;
                if ended {
                    self.sign_in = SignIn::Failed(SignInProblem::Ended);
                }
            }
            Event::SignIn(to) => {
                if self.sign_in == SignIn::Idle {
                    return out;
                }
                if let SignIn::Code { link, .. } = &to {
                    out.push(Effect::OpenUrl(link.to_string()));
                }
                self.sign_in = to;
            }
            Event::TimerOptions(options) => {
                if self.may_fetch() {
                    self.timer = options;
                    if !options.is_some_and(|o| o.active) {
                        self.timer_until = None;
                    }
                }
            }
            Event::CoverChosen { request, result } => {
                if self.choosing_cover && request == self.cover_request {
                    self.choosing_cover = false;
                    match result {
                        Ok(None) => {}
                        Ok(Some(c)) => self.cover = Some(c.validate().map(|_| c)),
                        Err(error) => self.cover = Some(Err(error)),
                    }
                }
            }
            Event::Online(online) => {
                let back = online && !self.online;
                if back {
                    self.store.retry();
                    if self.may_fetch() && !self.jam.device.is_empty() {
                        self.online = true;
                        self.jam_push(gravify_model::jam::Push::Refresh, now, &mut out);
                    }
                }
                self.online = online;
                if back && self.may_fetch() {
                    self.list_shuffles_online(now, &mut out);
                }
            }
            Event::ListShuffle(one) => self.list_shuffle_told(one),
            Event::Seed(query, mut answer) => {
                if self.may_fetch() {
                    if let Answer::Lyrics(l) = &mut answer {
                        crate::translation::name_language(l);
                    }
                    self.store.seed(&query, answer, now);
                }
            }
            Event::Answer(query, answer) => {
                self.preparing.take_if(|(q, _)| *q == query);
                let ahead = self.preload_in_flight.take_if(|(q, _)| *q == query).is_some();
                if let Err(failure @ (Failure::Busy(_) | Failure::Refused)) = answer {
                    self.preload_after = now + PRELOAD_BACKOFF_429.max(crate::cache::rest(failure));
                }
                if self.may_fetch() {
                    let missed = ahead && answer.is_err();
                    if let (Query::Library(view, 0), Ok(Answer::Library(page))) = (&query, &answer) {
                        if !self.preloaded_library
                            && view.filters.is_empty()
                            && view.text.is_empty()
                            && view.folder.is_none()
                        {
                            self.preloaded_library = true;
                            let step = query.page();
                            let cap = (page.total_count as usize).min(PRELOAD_LIBRARY_ROWS);
                            for offset in (step..cap).step_by(step) {
                                self.preload.push_back(Query::Library(view.clone(), offset));
                            }
                            let mut queued_lists = 0usize;
                            for item in &page.items {
                                if queued_lists >= PRELOAD_TOP_PLAYLISTS {
                                    break;
                                }
                                let q = match item.kind {
                                    gravify_model::LibraryItemKind::Playlist => {
                                        Some(Query::Playlist(item.uri.clone(), 0))
                                    }
                                    gravify_model::LibraryItemKind::LikedSongs => Some(Query::LikedSongs(0)),
                                    _ => None,
                                };
                                if let Some(q) = q {
                                    self.preload.push_back(q);
                                    queued_lists += 1;
                                }
                            }
                        }
                    }
                    if let (Query::Playlist(u, 0), Ok(_)) = (&query, &answer) {
                        self.playlist_edits.remove(u);
                    }
                    let mut answer = answer;
                    if let (Query::Lyrics(uri), Ok(Answer::Lyrics(l))) = (&query, &mut answer) {
                        crate::translation::name_language(l);
                        // The same ones can have been there early, and somebody translates them already.
                        let new = self.store.lyrics.view(uri).ready().is_none_or(|old| old != l);
                        if new && self.translation.track.as_ref() == Some(uri) {
                            self.translation.cancel(&mut out);
                        }
                    }
                    if let Ok(Answer::AccountSettings(found)) = &answer {
                        self.jam.tier = found.jam;
                    }
                    if let (Query::Home(_), Ok(Answer::Home(page))) = (&query, &answer) {
                        let mut seen = std::collections::HashSet::new();
                        let items: Vec<_> = page
                            .sections
                            .iter()
                            .filter(|s| &*s.section_type == "HomeFeedBaselineSectionData")
                            .filter_map(|s| s.items.first())
                            .filter(|c| seen.insert(&c.uri))
                            .map(|c| c.uri.clone())
                            .collect();
                        if !items.is_empty() {
                            self.apply(Action::Want(Query::HomePreviews(items.into())), now, &mut out);
                        }
                    }
                    if let (Query::ProfilePrivacy, Ok(Answer::ProfilePrivacy(shown)), 0) =
                        (&query, &answer, self.saving_privacy)
                    {
                        self.settings.show_follows = shown.show_follows;
                        self.settings.playlists_on_profile = shown.show_published_playlists;
                    }
                    if let (Query::AccountSettings, Ok(Answer::AccountSettings(found)), 0) =
                        (&query, &answer, self.saving_account)
                    {
                        self.take_account_settings(found, &mut out);
                    }
                    if let (Query::Releases(_), Ok(Answer::Releases(rows))) = (&query, &answer) {
                        let ids: Vec<_> = rows.iter().filter_map(|row| row.unread_id.clone()).collect();
                        if !ids.is_empty() {
                            out.push(Effect::SeenReleases(ids.into()));
                        }
                    }
                    if query == Query::Taste && self.hiding > 0 {
                        // It may be older than what is shown.
                        self.store.no_taste.outdate_all();
                    }
                    let shuffles = query == Query::ListShuffles && answer.is_ok();
                    self.store.answer(&query, answer, now);
                    if shuffles {
                        self.write_list_shuffles(&mut out);
                    }
                    if let (true, Query::Library(view, _)) = (missed, &query) {
                        // Nobody saw it fail. Whoever scrolls there asks again.
                        self.store.library.get_mut(view).into_iter().for_each(|l| l.rows.retry());
                    }
                    if let Query::Playlist(uri, _) | Query::Mix(uri) = &query {
                        self.show_mix_edit(uri);
                    }
                    if matches!(query, Query::Mix(_) | Query::Playlist(_, _)) {
                        self.mix_changes += 1;
                    }
                    if query == Query::Hidden {
                        self.show_hidden();
                    }
                }
            }
            Event::Player(mut report) => {
                if self.may_fetch() {
                    self.store.local.playing(&mut report.playing);
                    if self
                        .translation
                        .track
                        .as_ref()
                        .is_some_and(|u| report.playing.as_ref().map(|p| p.item.uri()) != Some(u))
                    {
                        self.translation.cancel(&mut out);
                    }
                    let prev_ctx = self.player.context.as_ref().map(|c| c.uri.clone());
                    if self.report(*report, now) {
                        self.follow_rules(now, &mut out);
                    }
                    if self.player.context.as_ref().map(|c| &c.uri) != prev_ctx.as_ref() {
                        self.mix_changes += 1;
                    }
                    self.check_mix_unsupported_device(now);
                    if let Some((uri, ms, until)) = &self.pending_episode {
                        if now >= *until {
                            self.pending_episode = None;
                        } else if self.player.playing.as_ref().is_some_and(|p| p.item.uri() == uri)
                            && self.player.allowed.seek
                            && self.player.duration_ms > 0
                        {
                            out.extend(self.player.seek_to(*ms, now).map(Effect::Player));
                            self.pending_episode = None;
                        }
                    }
                }
            }
            Event::LocalFiles(songs) => self.store.local_files(songs, &mut self.player),
            Event::Queue(mut queue) => {
                if self.may_fetch() {
                    self.store.local.queue(&mut queue);
                    self.player.mixed_queue = queue.upcoming.first().is_some_and(|first| {
                        queue.upcoming.iter().any(|row| row.item.uri().kind() != first.item.uri().kind())
                    });
                    self.player.queue = queue;
                }
            }
            Event::DeviceFeatures(features) => {
                if self.may_fetch() {
                    self.device_controls.features = features;
                }
            }
            Event::Devices(devices) => {
                if self.may_fetch() {
                    if let Some(local) = devices.iter().find(|d| d.local && !d.id.is_empty()) {
                        self.jam.device = local.id.clone();
                    }
                    self.player.devices = devices;
                    self.check_mix_unsupported_device(now);
                }
            }
            Event::PlayerFailed => {
                if self.may_fetch() {
                    self.pending_episode = None;
                    self.player.revert_optimistic();
                    let here = self.player.plays_here();
                    if self.no_output && here {
                        self.toasts.show(Message::NoOutput, Some(Action::LookForPlayer), now);
                    } else {
                        self.toasts.show(Message::CantPlay, None, now);
                    }
                    // Nobody tells when headphones are pulled out or come back, and either changes what to say.
                    out.extend(here.then_some(Effect::LookForPlayer));
                }
            }
            Event::PlayerRests { seconds, again } => {
                if self.may_fetch() {
                    self.pending_episode = None;
                    self.player.revert_optimistic();
                    self.toasts.show(Message::Rests(seconds, again), None, now);
                }
            }
            Event::PlayerMute => {
                if self.may_fetch() {
                    self.pending_episode = None;
                    self.player.revert_optimistic();
                    self.toasts.show(Message::OutputSilent, None, now);
                }
            }
            Event::PlayerRefused => {
                if self.may_fetch() {
                    self.pending_episode = None;
                    self.player.revert_optimistic();
                    self.dialog = Some(Dialog::Explicit);
                }
            }
            Event::Changed(change, result) => {
                if self.may_fetch() {
                    if matches!((&change, &result), (Change::Account(..), Err(_))) {
                        out.push(Effect::SaveSettings);
                    }
                    self.changed(change, result, now, &mut out);
                }
            }
            Event::LibraryChanged => {
                if self.may_fetch() {
                    self.look_again(&Uri::liked_songs());
                    self.store.library.outdate_all();
                    self.store.told_of_library(now);
                    self.store.artist_saved.outdate_all();
                    out.push(Effect::LibraryNews);
                    self.store.collections.outdate_all();
                    self.store.profiles.outdate_all();
                    self.store.saved.outdate();
                    self.store.destinations.outdate_all();
                    self.store.placed.ask_at(now + PLACED_AFTER_NEWS);
                }
            }
            Event::PlaylistChanged(uri) => {
                if self.may_fetch() {
                    self.look_again(&uri);
                    self.store.profiles.outdate_all();
                    self.store.told_of_playlist(&uri, now);
                    self.store.placed.ask_at(now + PLACED_AFTER_NEWS);
                }
            }
            Event::Suspending => {
                if self.player.is_playing.get() && self.player.plays_here() {
                    out.extend(self.player.toggle_play(now).map(Effect::Player));
                }
            }
            Event::Resumed => self.store.retry(),
            Event::WindowSize { width, scale_percent, screen } => self.panels.set_window(width, scale_percent, screen),
        }
        if self.panels.save() != panels {
            out.push(Effect::SavePanels);
        }
        if self.store.local.ask() {
            out.push(Effect::LookForLocalFiles);
        }
        self.finish(now, out)
    }

    /// Shows the one-shot `"Mixed playlists sound better in order"` dialog when playing a foreign mixed playlist
    /// with custom transitions while Shuffle is on (`6918`, `73617`, `29700`).
    fn maybe_warn_mix_shuffle(&mut self, uri: &Uri, referrer: &'static str, shuffle: Shuffle) {
        if uri.kind() != UriKind::Playlist || shuffle == Shuffle::Off {
            return;
        }
        let username = self.store.account.view(&()).ready().map_or("", |a| a.username.as_ref());
        let Some(list) = self.store.playlists.view(uri).ready() else {
            return;
        };
        if list.info.mix.is_active()
            && !crate::music::owns(&list.info, username)
            && list.info.mix.has_custom_transitions
            && self.mix_shuffle_warned.insert((uri.clone(), referrer))
        {
            self.dialog = Some(Dialog::MixShuffleConfirm { playlist: uri.clone() });
        }
    }

    /// Shows the one-shot `"Heads up, transitions won't play on this device."` toast when playing a mixed playlist
    /// on a remote Connect device (`97471`).
    fn check_mix_unsupported_device(&mut self, now: f64) {
        let Some(ctx) = self.player.context.as_ref().filter(|c| c.uri.kind() == UriKind::Playlist) else {
            return;
        };
        if !self.store.playlists.view(&ctx.uri).ready().is_some_and(|l| l.info.mix.is_active()) {
            return;
        }
        let Some(remote) = self.player.devices.iter().find(|d| d.active && !d.local && !d.supports_playlist_mixing)
        else {
            return;
        };
        if self.mix_device_warned.insert((ctx.uri.clone(), remote.id.clone())) {
            self.toasts.show(Message::MixUnsupportedDevice, None, now);
        }
    }

    /// The window was drawn. What it shows is kept until it shows something else, however long it is minimized.
    pub fn drew(&mut self, now: f64) {
        self.drawn_at = now;
    }

    /// When the window has to be drawn again although nothing happens. Called once at the end of each frame: what this
    /// frame wanted is what is on the screen. The return of the connection asks for everything at once, without a time.
    pub fn next_change(&mut self, now: f64) -> Option<f64> {
        let missing = self.store.take_due().filter(|_| self.may_fetch() && self.online);
        let clock = self.player.next_second(now);
        let home = self.store.home.saved_due(&None, now).filter(|_| self.home_is_open());
        let toast = self.toasts.next_change(now).into_iter().chain(home);
        let private = self.settings.private_session_left().map(|left| now + left);
        let placed = self.store.placed.due().filter(|_| self.may_fetch());
        let songs = self.store.audio.due().filter(|_| self.may_fetch());
        let all = clock.into_iter().chain(toast).chain(private).chain(placed).chain(songs).chain(self.preload_due());
        all.chain(self.jam.next_notice())
            .chain(self.part_ends(now))
            .chain(self.writes_down())
            .chain(missing)
            .min_by(f64::total_cmp)
    }

    fn home_is_open(&self) -> bool {
        self.may_fetch() && self.online && self.page().route == Route::Home && self.page().param("facet").is_none()
    }

    pub(crate) fn may_fetch(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// Ends a timed Private Session when its deadline passes while no UI frames run (e.g. hidden in tray).
    pub fn expire_private_session(&mut self) -> Vec<Effect> {
        if self.settings.private_session_left().is_some_and(|left| left <= 0.0) {
            self.settings.set_private_session(false, None);
            return vec![Effect::SaveSettings];
        }
        Vec::new()
    }

    fn finish(&mut self, now: f64, mut out: Vec<Effect>) -> Vec<Effect> {
        self.jam_flush(now);
        self.player.expire(now);
        if self.settings.private_session_left().is_some_and(|left| left <= 0.0) {
            self.settings.set_private_session(false, None);
            out.push(Effect::SaveSettings);
        }
        self.leave_song(now, &mut out);
        self.repeat_part(now, &mut out);
        self.count_listening(now, &mut out);
        if self.may_fetch() {
            out.extend(self.store.saved.take_queries().into_iter().map(Effect::Fetch));
            out.extend(self.store.release_kinds.take_queries().into_iter().map(Effect::Fetch));
            self.follow_mix(now, &mut out);
            out.extend(self.store.audio.take_queries(now).into_iter().map(Effect::Fetch));
            out.extend(self.store.placed.take_query(now).map(Effect::Fetch));
            self.step_preload(now, &mut out);
        }
        if self.home_is_open() && self.store.home.take_outdated(&None, now) {
            self.toasts.show(Message::HomeOutdated, None, now);
        }
        self.toasts.tick(now);
        if now - self.swept_at >= SWEEP_EVERY {
            self.swept_at = now;
            self.store.sweep(now, self.drawn_at);
        }
        out
    }

    /// The address of a song is only a way to its album, where the song is marked. The song starts to play there unless
    /// something plays already or another device is in charge. See docs/spec/track.md.
    fn leave_song(&mut self, now: f64, out: &mut Vec<Effect>) {
        let Route::Track(id) = &self.page().route else { return };
        let uri = Uri::track(id);
        let Some(song) = self.store.tracks.view(&uri).ready() else { return };
        let album = song.album.as_ref().map(|a| &a.uri);
        let artist = song.artists.first().filter(|_| song.is_video).map(|a| &a.uri);
        let Some(to) = album.or(artist).cloned() else { return };
        let play = Action::Player(if song.is_video {
            Command::PlayItems { context: None, items: [uri.clone()].into(), start: 0, shuffle: None }
        } else {
            Command::PlayContext { uri: to.clone(), start: Some(StartAt::Item(uri.clone())), shuffle: None }
        });
        let Some(route) = Route::of(&to) else { return };
        self.history.replace(Location::from(route).with("highlight", uri.as_str()), self.scroll_top);
        self.scroll_top = 0.0;
        self.page_changed();
        if !self.player.is_playing.get() && self.player.plays_here() && !self.jam.restricts(&play) {
            self.apply(play, now, out)
        }
    }

    pub(crate) fn go(&mut self, to: Location) {
        if self.history.push(to, self.scroll_top) {
            self.scroll_top = 0.0;
            self.page_changed();
        }
    }

    fn prepare(&mut self, uri: Uri, now: f64, out: &mut Vec<Effect>) {
        // An answer that never comes does not end it for good.
        let busy = self.preparing.as_ref().is_some_and(|(_, since)| now - since < 20.0);
        if busy || !self.may_fetch() || !self.online {
            return;
        }
        let query = match uri.kind() {
            UriKind::Playlist => Query::Playlist(uri, 0),
            UriKind::Album => Query::Album(uri, 0),
            UriKind::Artist => Query::Artist(uri),
            UriKind::Show => Query::Show(uri, 0),
            UriKind::Audiobook => Query::Audiobook(uri, 0),
            UriKind::User => Query::Profile(uri.id().into()),
            UriKind::Section => Query::HomeSection(uri, 0),
            UriKind::Genre => Query::BrowsePage(uri),
            UriKind::Collection if uri == Uri::liked_songs() => Query::LikedSongs(0),
            UriKind::Collection if uri.is_your_episodes() => Query::Collection(crate::feeds::Collection::Episodes, 0),
            _ => return,
        };
        if self.store.prepare(&query, now) {
            self.preparing = Some((query.clone(), now));
            out.push(Effect::Fetch(query));
        }
    }

    /// When the next page is fetched that nobody has asked for yet. One at a time.
    fn preload_due(&self) -> Option<f64> {
        if !self.may_fetch() || !self.online || self.preload_in_flight.is_some() {
            return None;
        }
        let list = if self.preload.is_empty() { f64::INFINITY } else { self.preload_after };
        let song = if self.song_pages.0.is_empty() { f64::INFINITY } else { self.song_pages.1.max(self.preload_after) };
        Some(list.min(song)).filter(|at| at.is_finite())
    }

    fn step_preload(&mut self, now: f64, out: &mut Vec<Effect>) {
        self.preload_in_flight.take_if(|(_, since)| now - *since >= 20.0);
        while self.preload_due().is_some_and(|at| at <= now) {
            let song = if self.song_pages.1 <= now { self.song_pages.0.pop() } else { None };
            let Some(query) = song.or_else(|| self.preload.pop_front()) else { return };
            let query = match &query {
                Query::Library(view, offset) if *offset > 0 => {
                    // One row, because those of a whole page can lie on two. Only one page is sent here.
                    let row = *offset..*offset + 1;
                    let asked = self.store.library.get_mut(view).map(|l| l.rows.ask(row)).unwrap_or_default();
                    asked.into_iter().find(|&o| o > 0).map(|offset| Query::Library(view.clone(), offset))
                }
                _ => self.store.prepare(&query, now).then_some(query),
            };
            if let Some(query) = query {
                self.preload_in_flight = Some((query.clone(), now));
                out.push(Effect::Fetch(query));
            }
        }
    }

    fn page_changed(&mut self) {
        self.episode_view.text = Default::default();
        for ((_, tab), list) in self.store.search.entries_mut() {
            if *tab != gravify_model::SearchTab::Episodes {
                list.rows.trim(2);
            }
        }
        self.panels.library_fullscreen = false;
        self.music.leave_page();
        self.store.audio.let_go();
        self.store.opened();
        self.fresh_releases &= self.page().route != Route::WhatsNew;
        // These belong to the page they were opened on.
        if matches!(self.dialog, Some(Dialog::Credits(_) | Dialog::Artwork(..) | Dialog::Artist(_))) {
            self.dialog = None;
        }
    }

    /// Returns whether another item plays.
    fn report(&mut self, mut report: Report, now: f64) -> bool {
        // The server does not name every list. A page that mentions it may have.
        if let Some(c) = report.context.as_mut().filter(|c| c.name.is_empty()) {
            c.name = match self.player.context.as_ref().filter(|before| before.uri == c.uri) {
                Some(before) => before.name.clone(),
                None => self.store.known(&c.uri).map(|k| k.name).unwrap_or_default(),
            };
        }
        let changes = self.player.report(report, now);
        let has_context = self.player.context.as_ref().is_some_and(|c| {
            let s = c.uri.as_str();
            !s.is_empty() && s != "invalid_context_uri"
        });
        if changes.item {
            self.store.recents.outdate_all();
            let kind = self.player.playing.as_ref().map_or(PlayingKind::Audio, |p| p.kind);
            self.panels.with_right(|r| r.item_changed(kind, has_context));
            let song = match self.player.playing.as_ref().map(|p| &p.item) {
                Some(gravify_model::PlaylistItemContent::Track(song)) if song.uri.kind() == UriKind::Track => {
                    Some(song)
                }
                _ => None,
            };
            let artist = song.and_then(|s| s.artists.first()).map(|a| Query::Artist(a.uri.clone()));
            let album = song.and_then(|s| s.album.as_ref()).map(|a| Query::Album(a.uri.clone(), 0));
            self.song_pages = (album.into_iter().chain(artist).collect(), now + PRELOAD_SONG_AFTER);
        }
        if changes.context {
            let open = self.open_now_playing;
            self.panels.with_right(|r| r.context_changed(has_context, open));
        }
        changes.item
    }

    fn snapshot_playlist(&mut self, playlist: &Uri, capture_rows: bool) {
        let Some(list) = self.store.playlists.get_mut(playlist) else { return };
        let entry = self.playlist_edits.entry(playlist.clone()).or_insert_with(|| PendingPlaylistEdit {
            pending: 0,
            any_ok: false,
            name: list.info.name.clone(),
            description: list.info.description.clone(),
            public: list.info.public,
            total_count: list.info.total_count,
            rows: None,
        });
        if capture_rows && entry.rows.is_none() && list.rows.whole().is_some() {
            entry.rows = Some(list.rows.clone());
        }
        entry.pending = entry.pending.saturating_add(1);
        if capture_rows {
            self.store.playlists.changed_here(playlist);
        }
    }

    fn finish_playlist_edit(&mut self, playlist: &Uri, ok: bool) {
        let Some(entry) = self.playlist_edits.get_mut(playlist) else { return };
        entry.any_ok |= ok;
        entry.pending = entry.pending.saturating_sub(1);
        if entry.pending == 0 {
            let entry = self.playlist_edits.remove(playlist).unwrap();
            if !entry.any_ok {
                if let Some(list) = self.store.playlists.get_mut(playlist) {
                    list.info.name = entry.name;
                    list.info.description = entry.description;
                    list.info.public = entry.public;
                    list.info.total_count = entry.total_count;
                    if let Some(saved_rows) = entry.rows {
                        list.rows.put_back(saved_rows);
                    }
                }
                // The rows may be older than what is known about their mixing.
                self.store.show_mix(playlist);
                self.show_mix_edit(playlist);
            }
        }
    }

    /// An answer from before a change that is on its way must not take back what is shown.
    fn show_mix_edit(&mut self, playlist: &Uri) {
        let Some(edit) = self.mix_edits.get(playlist) else { return };
        self.mix_changes += 1;
        if let Some((_, mix)) = &edit.mix {
            self.store.set_mix(playlist, mix.clone());
        }
        for (row, _, recipe) in &edit.transitions {
            self.store.set_transition(playlist, row, recipe.as_ref());
        }
    }

    /// True when the list was sorted before the change.
    fn finish_mix_edit(&mut self, playlist: &Uri, ok: bool) -> bool {
        let Some(edit) = self.mix_edits.get_mut(playlist) else { return false };
        edit.any_ok |= ok;
        edit.pending = edit.pending.saturating_sub(1);
        let had_sort = edit.had_sort;
        if edit.pending == 0 {
            let edit = self.mix_edits.remove(playlist).unwrap_or_default();
            if !edit.any_ok {
                self.mix_changes += 1;
                if let Some((before, _)) = edit.mix {
                    self.store.set_mix(playlist, before);
                }
                for (row, before, _) in &edit.transitions {
                    self.store.set_transition(playlist, row, before.as_ref());
                }
            }
        }
        had_sort
    }

    /// Shows the result of a change at once and sends it.
    pub(crate) fn start(&mut self, change: Change, out: &mut Vec<Effect>) {
        if matches!(change, Change::LeavePlaylist(_)) && !self.knows_leaving {
            return;
        }
        self.hiding += usize::from(matches!(change, Change::Hide { .. } | Change::Exclude { .. }));
        match &change {
            Change::ProfilePrivacy { .. } => self.saving_privacy += 1,
            Change::Account(..) => self.saving_account += 1,
            Change::EditProfile { user, name, .. } => {
                if self.saving_profile
                    || !self.online
                    || !matches!(&self.dialog, Some(Dialog::EditProfile(u)) if u == user)
                    || !self.store.account.view(&()).ready().is_some_and(|a| a.uri == *user)
                    || name.as_ref().is_some_and(|n| n.trim().is_empty() || n.encode_utf16().count() > 32)
                {
                    return;
                }
                self.profile_save_failed = false;
                self.saving_profile = true;
            }
            Change::Played { episode, to } => {
                self.store.played.set(episode, *to);
                self.store.podcast_revision = self.store.podcast_revision.wrapping_add(1);
            }
            Change::Hide { uri, context: Some(context), to } => self.hide(context, uri, *to),
            Change::Exclude { uri, to } => self.exclude(uri, *to),
            Change::Hide { uri, context: None, to } => {
                if let Some(a) = self.store.artists.get_mut(uri) {
                    a.banned = *to
                }
                if let Some(artist) = unfollowed(&change) {
                    self.store.saved.set(artist, false);
                }
            }
            Change::Save { uris, to } => uris.iter().for_each(|u| self.store.saved.set(u, *to)),
            Change::Curate { item, saved, add, remove, placed } => {
                if let Some(to) = saved {
                    self.store.saved.set(item, *to);
                }
                self.place(item, add, remove, placed[1], true);
            }
            Change::ForgetSearches(target) if self.page().route == Route::RecentSearches => {
                if let Some(items) = self.store.recent_searches.get_mut(&()) {
                    items.retain(|item| target.as_ref().is_some_and(|u| u != &item.uri));
                }
            }
            Change::RemoveFromPlaylist { playlist, uids } => {
                self.snapshot_playlist(playlist, true);
                if let Some(list) = self.store.playlists.get_mut(playlist) {
                    let remove: HashSet<_> = uids.iter().collect();
                    if list.rows.edit(|rows| rows.retain(|r| !remove.contains(&r.uid))) {
                        list.info.total_count = list.rows.len() as u64;
                    }
                }
            }
            Change::AddToPlaylist { playlist, items, .. } => {
                self.store.adding.push((playlist.clone(), items.clone()));
            }
            Change::MoveInPlaylist { playlist, uids, to } => {
                self.snapshot_playlist(playlist, true);
                if let Some(list) = self.store.playlists.get_mut(playlist) {
                    list.rows.edit(|rows| move_rows(rows, uids, to));
                }
            }
            Change::EditPlaylist { playlist, update } => {
                self.snapshot_playlist(playlist, false);
                if let Some(list) = self.store.playlists.get_mut(playlist) {
                    if let Some(name) = &update.name {
                        list.info.name = name.as_str().into();
                    }
                    if update.clear_description {
                        list.info.description = "".into();
                    } else if let Some(text) = &update.description {
                        list.info.description = text.as_str().into();
                    }
                }
            }
            Change::PublishPlaylist { playlist, public } => {
                self.snapshot_playlist(playlist, false);
                if let Some(list) = self.store.playlists.get_mut(playlist) {
                    list.info.public = Some(*public);
                }
            }
            Change::SetPlaylistMix { playlist, action, .. } => {
                // From a menu the page may never have been opened.
                let page = self.store.playlists.view(playlist).ready().map(|l| l.info.mix.clone());
                let old = page.or_else(|| self.store.mixing(playlist).cloned());
                let edit = self.mix_edits.entry(playlist.clone()).or_default();
                edit.pending += 1;
                edit.had_sort = self.music.by != crate::music::Sort::Custom;
                if let Some(old) = old {
                    let mut mix = old.clone();
                    match *action {
                        MixAction::OwnerToggle(to) => {
                            mix.mixed = to;
                            mix.opted_out &= !to;
                        }
                        // Such a list is only called mixed because of this.
                        MixAction::AutoMix(to) => (mix.auto_mix_on, mix.mixed) = (to, mix.mixed && to),
                        MixAction::OptOut(to) => mix.opted_out = to,
                    }
                    edit.mix.get_or_insert_with(|| (old, PlaylistMix::default())).1 = mix;
                }
                self.show_mix_edit(playlist);
                if matches!(*action, MixAction::OwnerToggle(true) | MixAction::AutoMix(true)) {
                    self.music.by = crate::music::Sort::Custom;
                    self.music.descending = false;
                }
            }
            Change::SetTransition { playlist, item_uid, recipe, .. } => {
                let before = self.store.transition(playlist, item_uid);
                let edit = self.mix_edits.entry(playlist.clone()).or_default();
                edit.pending += 1;
                match edit.transitions.iter_mut().find(|(row, ..)| row == item_uid) {
                    Some((.., shown)) => *shown = recipe.as_deref().cloned(),
                    None => edit.transitions.push((item_uid.clone(), before, recipe.as_deref().cloned())),
                }
                self.show_mix_edit(playlist);
            }
            Change::Concerts(change) => self.concert_starts(change),
            _ => {}
        }
        out.push(Effect::Change(change));
    }

    fn remember_pin(&mut self, uri: &Uri, pinned: bool, at: Option<&gravify_model::RootlistPosition>) {
        use gravify_model::RootlistPosition::*;
        let mut order = self.panels.library.pin_order.to_vec();
        // Prefer the largest visible prefix when an initial move comes from a filtered view.
        let prefix = self
            .store
            .library
            .values_mut()
            .map(|list| {
                (0..list.rows.len())
                    .map_while(|i| list.rows.get(i))
                    .take_while(|item| item.pinned)
                    .map(|item| item.uri.clone())
                    .collect::<Vec<_>>()
            })
            .max_by_key(Vec::len)
            .unwrap_or_default();
        for u in prefix {
            if !order.contains(&u) {
                order.push(u);
            }
        }
        order.retain(|u| u != uri);
        if pinned {
            let index = match at {
                Some(BeforeUri(target) | AfterUri(target)) => {
                    let pos = order.iter().position(|u| u == target).unwrap_or_else(|| {
                        order.push(target.clone());
                        order.len() - 1
                    });
                    pos + usize::from(matches!(at, Some(AfterUri(_))))
                }
                Some(Top) => 0,
                _ => order.len(),
            };
            order.insert(index, uri.clone());
        }
        Arc::make_mut(&mut self.panels.library).pin_order = order.into();
    }

    /// What the player has to pass over.
    pub fn hidden(&self) -> crate::store::Hidden {
        let artists = self.store.hidden.view(&()).ready().map(|h| h.artists.clone()).unwrap_or_default();
        crate::store::Hidden { in_context: self.music.hidden.clone(), artists }
    }

    /// How the playlist that plays is mixed, with the transitions that were chosen by hand or by the service and that to
    /// the song that comes next. `None` while that is not known:
    /// the player has asked for itself then, and nothing may take that away from it.
    pub fn playing_playlist_mix(&self) -> Option<(Uri, bool, PairTransitions)> {
        let uri = self.player.context.as_ref().filter(|c| c.uri.kind() == UriKind::Playlist)?.uri.clone();
        let list = self.store.playlists.view(&uri).ready();
        let lens = self.store.mixes.view(&uri).ready();
        let mixed = match (lens, list) {
            (Some(lens), _) => lens.mix.is_active(),
            // The page itself does not say whether the list is mixed. Only a press of the user does before the lens.
            (None, Some(list)) if list.info.mix.is_active() || self.mix_edits.contains_key(&uri) => {
                list.info.mix.is_active()
            }
            _ => return None,
        };
        let mut transitions = HashMap::new();
        if !mixed {
            return Some((uri, false, transitions));
        }
        // The lens has every row of the list, the page only those that were scrolled to.
        for pair in lens.iter().flat_map(|lens| lens.items.windows(2)) {
            if let (Some(a), Some(b)) = (&pair[0].1, &pair[1].1) {
                if let Some(recipe) = pair[0].2.effective_transition(a, b, &pair[1].2) {
                    transitions.insert((a.clone(), b.clone()), recipe.clone());
                }
            }
        }
        let mut before: Option<(usize, &PlaylistItem)> = None;
        for (at, b) in list.iter().flat_map(|list| list.rows.loaded()) {
            let next_to = before.take().filter(|(last, _)| last + 1 == at).map(|(_, a)| a);
            if b.withheld() {
                before = next_to.map(|a| (at, a));
                continue;
            }
            before = Some((at, b));
            let Some(a) = next_to else { continue };
            let (a_uri, b_uri) = (a.content.uri(), b.content.uri());
            if let Some(stored) = a.mix.effective_transition(a_uri, b_uri, &b.mix) {
                transitions.entry((a_uri.clone(), b_uri.clone())).or_insert_with(|| stored.clone());
            }
        }
        transitions.extend(self.next_mix.recipe());
        Some((uri, true, transitions))
    }

    /// Whether something is left out of the taste profile. `None` while that is not known.
    pub fn no_taste(&self, uri: &Uri) -> Option<bool> {
        self.store.no_taste.view(&()).ready().map(|all| all.contains(uri))
    }

    fn exclude(&mut self, uri: &Uri, to: bool) {
        if let Some(all) = self.store.no_taste.get_mut(&()) {
            if to {
                all.insert(uri.clone());
            } else {
                all.remove(uri);
            }
        }
        // An answer that is on its way may be older than this.
        self.store.no_taste.outdate_all();
    }

    fn show_hidden(&mut self) {
        self.hidden_changes += 1;
        if self.hiding > 0 {
            self.store.hidden.outdate_all();
        } else if let Some(hidden) = self.store.hidden.view(&()).ready() {
            self.music.hidden = hidden.in_context.clone();
            self.store.artists.entries_mut().for_each(|(uri, artist)| artist.banned = hidden.artists.contains(uri));
        }
    }

    fn hide(&mut self, context: &Uri, song: &Uri, to: bool) {
        self.hidden_changes += 1;
        let key = (context.clone(), song.clone());
        if to {
            self.music.hidden.insert(key);
        } else {
            self.music.hidden.remove(&key);
        }
    }

    fn changed(&mut self, change: Change, result: Result<Option<Uri>, Failure>, now: f64, out: &mut Vec<Effect>) {
        if let Change::Concerts(change) = change {
            return self.concert_changed(change, result.map(drop), now);
        }
        if let Change::ListShuffle { list, to } = change {
            return self.list_shuffle_written(list, to, result.map(drop), now, out);
        }
        let ok = result.is_ok();
        if matches!(change, Change::Hide { .. } | Change::Exclude { .. }) {
            self.hiding = self.hiding.saturating_sub(1);
        }
        if ok {
            match &change {
                Change::MoveLibrary { uri, at, pinned, .. } => self.remember_pin(uri, *pinned, Some(at)),
                Change::Pin { uri, to } => self.remember_pin(uri, *to, None),
                _ => {}
            }
        }
        let mut message = None;
        let mut go_browse = false;
        // Whether it worked or not: the server knows best what the list looks like now.
        match &change {
            Change::Save { uris, to } => {
                message = self.saved(uris, *to, ok);
                self.store.liked.values_mut().for_each(|l| l.rows.changed_here(now));
            }
            Change::Curate { item, saved, add, remove, placed } => {
                let one = add.len() + remove.len() + usize::from(saved.is_some()) == 1;
                let of_saved = saved.and_then(|to| self.saved(std::slice::from_ref(item), to, ok));
                if !ok {
                    self.place(item, add, remove, placed[0], false);
                }
                add.iter().chain(remove.iter()).for_each(|p| self.store.outdate_playlist(&p.uri));
                self.store.library.outdate_all();
                message = Some(match (add.first(), remove.first(), of_saved) {
                    (Some(to), None, None) if one => Message::Curated(true, to.name.clone(), to.images.clone()),
                    (None, Some(from), None) if one => Message::Curated(false, from.name.clone(), from.images.clone()),
                    (None, None, Some(message)) => message,
                    _ => Message::ChangesSaved,
                });
            }
            Change::Hide { context: Some(context), to: true, .. } if ok => {
                let name = self
                    .store
                    .playlists
                    .view(context)
                    .ready()
                    .map(|p| p.info.name.clone())
                    .or_else(|| self.player.context.as_ref().filter(|c| c.uri == *context).map(|c| c.name.clone()))
                    .unwrap_or_default();
                message = Some(Message::HiddenTrack(name));
            }
            Change::Hide { uri, context: Some(context), to } if !ok => self.hide(context, uri, !to),
            Change::Exclude { uri, to } if !ok => self.exclude(uri, !to),
            Change::Hide { uri, context: None, to } => {
                if let Some(hidden) = self.store.hidden.get_mut(&()).filter(|_| ok && uri.kind() == UriKind::Artist) {
                    self.hidden_changes += 1;
                    if *to {
                        hidden.artists.insert(uri.clone());
                    } else {
                        hidden.artists.remove(uri);
                    }
                }
                if ok && *to {
                    message = Some(Message::HiddenArtist);
                }
                if !ok {
                    if let Some(a) = self.store.artists.get_mut(uri) {
                        a.banned = !to
                    }
                }
                if let Some(artist) = unfollowed(&change) {
                    self.store.saved.settled(artist, false, ok);
                    self.store.library.outdate_all();
                }
            }
            Change::Timer(timer) => {
                if ok {
                    let active = *timer != SleepTimer::Off;
                    if let Some(options) = &mut self.timer {
                        options.active = active;
                    }
                    self.timer_until = match timer {
                        SleepTimer::Minutes(n) => Some(now + f64::from(*n) * 60.0),
                        SleepTimer::EndOfItem | SleepTimer::Off => None,
                    };
                    if active {
                        message = Some(Message::TimerSet);
                    }
                }
            }
            Change::EditProfile { user, name, photo } => {
                self.saving_profile = false;
                if matches!(&self.dialog, Some(Dialog::EditProfile(u)) if u == user) {
                    self.profile_save_failed = !ok;
                    if ok {
                        self.dialog = None;
                        self.cover = None;
                    }
                }
                if ok {
                    if let Some(account) = self.store.account.get_mut(&()).filter(|a| a.uri == *user) {
                        if let Some(name) = name {
                            account.display_name = name.clone();
                        }
                        if let Some(photo) = photo {
                            account.images = photo.as_ref().map(|c| c.preview.clone()).unwrap_or_default();
                        }
                    }
                    self.store.profiles.outdate(&user.id().into());
                }
            }
            Change::ProfilePrivacy { follows, playlists } => {
                self.saving_privacy = self.saving_privacy.saturating_sub(1);
                if !ok {
                    if let Some(to) = follows {
                        self.settings.show_follows = !to;
                    }
                    if let Some(to) = playlists {
                        self.settings.playlists_on_profile = !to;
                    }
                }
                self.store.profile_privacy.outdate(&());
            }
            Change::Account(setting, to) => {
                self.saving_account = self.saving_account.saturating_sub(1);
                if !ok {
                    self.settings.set_account(*setting, !to);
                }
                self.store.account_settings.outdate(&());
            }
            Change::HideActivity { user, to } => {
                if let Some(actions) = self.store.profile_actions.get_mut(&user.id().into()).filter(|_| ok) {
                    actions.activity_hidden = Some(*to);
                }
            }
            Change::Block { user, to } => {
                if let Some(actions) = self.store.profile_actions.get_mut(&user.id().into()).filter(|_| ok) {
                    actions.blocked = Some(*to);
                }
                self.store.profiles.outdate(&user.id().into());
                message = Some(Message::Blocked(*to));
            }
            Change::Cover { playlist, .. } => {
                self.store.outdate_playlist(playlist);
                self.store.library.outdate_all();
            }
            Change::Played { episode, to } => {
                self.store.played.settled(episode, *to, ok);
                self.store.podcast_revision = self.store.podcast_revision.wrapping_add(1);
                self.store.episodes.outdate(episode);
                self.store.show_episodes.outdate_all();
                self.store.book_details.outdate(episode);
                self.store.audiobooks.outdate(episode);
                if episode.kind() == UriKind::Audiobook {
                    let show = Uri::show(episode.id());
                    self.store.book_details.outdate(&show);
                    self.store.audiobooks.outdate(&show);
                } else if episode.kind() == UriKind::Show {
                    let book = Uri::audiobook(episode.id());
                    self.store.book_details.outdate(&book);
                    self.store.audiobooks.outdate(&book);
                }
                if ok && *to {
                    for home in self.store.home.values_mut() {
                        for section in &mut home.sections {
                            if &*section.section_type == "HomeShortsSectionData" {
                                section.items.retain(|item| item.uri != *episode);
                            }
                        }
                    }
                }
            }
            Change::RateShow { uri, .. } => self.store.shows.outdate(uri),
            Change::Hide { uri, context: Some(context), to } => {
                if !ok {
                    let key = (context.clone(), uri.clone());
                    if *to {
                        self.music.hidden.remove(&key);
                    } else {
                        self.music.hidden.insert(key);
                    }
                }
            }
            // An answer may have been asked for before this was done.
            Change::Exclude { .. } => self.store.no_taste.outdate_all(),
            Change::MoveToFolder { .. } => self.store.library.outdate_all(),
            Change::AddToPlaylist { playlist, name, .. } => {
                self.store.outdate_playlist(playlist);
                message = Some(Message::AddedTo(Some(name.clone())));
            }
            Change::RemoveFromPlaylist { playlist, .. } | Change::MoveInPlaylist { playlist, .. } => {
                self.finish_playlist_edit(playlist, ok);
                self.store.outdate_playlist(playlist);
            }
            Change::EditPlaylist { playlist, .. } => {
                self.finish_playlist_edit(playlist, ok);
                self.store.outdate_playlist(playlist);
                self.store.library.outdate_all();
            }
            Change::PublishPlaylist { playlist, public } => {
                self.finish_playlist_edit(playlist, ok);
                self.store.outdate_playlist(playlist);
                message = Some(Message::PlaylistPublic(*public));
            }
            Change::SetPlaylistMix { playlist, action, .. } => {
                let spotify_owned = self
                    .store
                    .playlists
                    .view(playlist)
                    .ready()
                    .is_some_and(|p| p.info.owner.username.as_ref() == "spotify");
                let had_sort = self.finish_mix_edit(playlist, ok);
                self.store.outdate_playlist(playlist);
                if ok {
                    match *action {
                        MixAction::OwnerToggle(true) => {
                            // `71860`: turn shuffle off for this playlist only after `setMixState` succeeds.
                            if self.plays_list(playlist) && self.player.shuffle.get() != Shuffle::Off {
                                out.extend(self.player.set_shuffle(Shuffle::Off, now).map(Effect::Player));
                            }
                            self.choose_shuffle(playlist, Shuffle::Off, out);
                        }
                        MixAction::AutoMix(true) => {
                            message = Some(if had_sort { Message::MixCustomOrder } else { Message::MixAutoReordered });
                        }
                        MixAction::AutoMix(false) if !spotify_owned => {
                            message = Some(Message::MixAutoDisabled);
                        }
                        _ => {}
                    }
                }
            }
            Change::DuplicateMixedPlaylist { .. } => {
                self.store.library.outdate_all();
                if !ok {
                    message = Some(Message::MixDuplicateFailed);
                }
            }
            Change::SetTransition { playlist, .. } => {
                self.finish_mix_edit(playlist, ok);
                self.store.outdate_playlist(playlist);
                if !ok {
                    message = Some(Message::MixSaveFailed);
                }
            }
            Change::MoveLibrary { .. }
            | Change::Pin { .. }
            | Change::CreateFolder { .. }
            | Change::RenameFolder { .. } => self.store.library.outdate_all(),
            Change::CreatePlaylist { name, items, .. } => {
                self.store.library.outdate_all();
                // An empty one opens. One made from songs is only named.
                message = (!items.is_empty()).then(|| Message::AddedTo(Some(name.clone())));
                if matches!(result, Err(Failure::Unfinished)) {
                    message = Some(Message::PlaylistUnfinished(name.clone()));
                }
            }
            Change::CreateMixedPlaylist { .. } => self.store.library.outdate_all(),
            Change::DeletePlaylist(uri) | Change::LeavePlaylist(uri) => {
                self.store.library.outdate_all();
                if ok {
                    self.store.forget_of_library(std::slice::from_ref(uri));
                    self.playlist_edits.remove(uri);
                    self.mix_edits.remove(uri);
                    self.store.playlists.remove(uri);
                    if Route::of(uri).is_some_and(|r| r == self.history.current().route) {
                        self.history.replace(Route::Home.into(), 0.0);
                        self.scroll_top = 0.0;
                        self.page_changed();
                    }
                }
            }
            Change::DeleteFolder(uri) => {
                self.store.library.outdate_all();
                if ok {
                    self.store.forget_of_library(std::slice::from_ref(uri));
                }
                if ok && Route::of(uri).is_some_and(|r| r == self.history.current().route) {
                    self.history.replace(Route::Home.into(), 0.0);
                    self.scroll_top = 0.0;
                    self.page_changed();
                }
            }
            // Handled before.
            Change::Concerts(_) | Change::ListShuffle { .. } => {}
            Change::RememberSearch(_) => self.store.recent_searches.outdate(&()),
            Change::ForgetSearches(target) => {
                let empty_after = match (target, self.store.recent_searches.view(&()).ready()) {
                    (None, _) => true,
                    (Some(u), Some(items)) => items.iter().all(|i| i.uri == *u),
                    (Some(_), None) => false,
                };
                self.store.recent_searches.outdate(&());
                if ok && empty_after && self.history.current().route == Route::RecentSearches {
                    go_browse = true;
                }
            }
        }
        if matches!(
            change,
            Change::AddToPlaylist { .. }
                | Change::RemoveFromPlaylist { .. }
                | Change::Curate { .. }
                | Change::MoveToFolder { .. }
                | Change::MoveLibrary { .. }
                | Change::CreateMixedPlaylist { .. }
                | Change::CreatePlaylist { .. }
                | Change::DeletePlaylist(_)
                | Change::LeavePlaylist(_)
                | Change::EditPlaylist { .. }
                | Change::CreateFolder { .. }
                | Change::DeleteFolder(_)
                | Change::RenameFolder { .. }
        ) {
            self.store.destinations.outdate_all();
            if let Change::AddToPlaylist { playlist, items, .. } = &change {
                if let Some(i) = self.store.adding.iter().position(|(to, songs)| to == playlist && songs == items) {
                    self.store.adding.remove(i);
                }
                if ok {
                    self.store.added.entry(playlist.clone()).or_default().extend(items.iter().cloned());
                }
            }
            if let (Change::AddToPlaylist { items, .. } | Change::CreatePlaylist { items, .. }, true) = (&change, ok) {
                self.store.placed.add(items);
            }
            // Names and folders do not matter to it.
            if !matches!(
                change,
                Change::MoveToFolder { .. }
                    | Change::MoveLibrary { .. }
                    | Change::EditPlaylist { .. }
                    | Change::CreateFolder { .. }
                    | Change::RenameFolder { .. }
            ) {
                self.store.placed.ask_at(now + PLACED_AFTER_CHANGE);
            }
        }
        if go_browse {
            self.go(Route::Browse.into());
        }
        match result {
            Err(Failure::SignedOut) => return,
            Err(failure) => {
                if !matches!(
                    message,
                    Some(Message::MixDuplicateFailed | Message::MixSaveFailed | Message::PlaylistUnfinished(_))
                ) {
                    message = Some(Message::Failed(failure));
                }
            }
            // A new empty playlist opens. One made from songs stays in the background.
            Ok(Some(uri)) => {
                if matches!(&change, Change::CreatePlaylist { items, .. } if items.is_empty())
                    || matches!(&change, Change::CreateMixedPlaylist { .. } | Change::DuplicateMixedPlaylist { .. })
                {
                    if let Some(route) = Route::of(&uri) {
                        self.go(route.into());
                    }
                }
            }
            Ok(None) => {}
        }
        if let Some(message) = message {
            let action = match &change {
                Change::Hide { uri, context, to: true } if ok => {
                    Some(Action::Do(Change::Hide { uri: uri.clone(), context: context.clone(), to: false }))
                }
                Change::Save { uris, to: true }
                    if ok
                        && uris.len() == 1
                        && matches!(message, Message::AddedToLiked | Message::AddedToEpisodes)
                        && self.store.saved.get(&uris[0]) == Some(true)
                        && !matches!(&self.dialog,Some(Dialog::Curate(u)) if *u==uris[0]) =>
                {
                    Some(Action::ShowDialog(Some(Dialog::Curate(uris[0].clone()))))
                }
                _ => None,
            };
            self.toasts.show(message, action, now);
        }
    }
}

impl App {
    /// The list changed on another device, so the duplicates that the user is asked about may be the last ones now.
    fn look_again(&mut self, list: &Uri) {
        if let Some(Dialog::Duplicates { playlist, found }) = &mut self.dialog {
            if playlist == list {
                *found = None;
            }
        }
    }

    /// The server has answered that something was saved or removed.
    fn saved(&mut self, uris: &[Uri], to: bool, ok: bool) -> Option<Message> {
        uris.iter().for_each(|u| self.store.saved.settled(u, to, ok));
        if !ok && uris.len() > 1 {
            // They go in several requests, and some of those may have worked.
            self.store.saved.forget();
        }
        self.store.library.outdate_all();
        if ok && !to {
            self.store.forget_of_library(uris);
        }
        if uris.iter().any(|u| u.kind().is_song()) {
            self.store.liked.outdate_all();
            self.store.liked_length.outdate_all();
            if to {
                self.store.liked_genres.outdate_all();
            }
            self.store.collections.outdate_all();
        }
        if uris.iter().any(|u| matches!(u.kind(), UriKind::Track | UriKind::Album)) {
            self.store.artist_saved.outdate_all();
        }
        match (uris.first()?.kind(), to) {
            (UriKind::Track | UriKind::Local, true) => Some(Message::AddedToLiked),
            (UriKind::Track | UriKind::Local, false) => Some(Message::RemovedFromLiked),
            (UriKind::Episode, true) => Some(Message::AddedToEpisodes),
            (UriKind::Episode, false) => Some(Message::RemovedFromEpisodes),
            (UriKind::User | UriKind::Artist | UriKind::Author, _) => None,
            (_, true) => Some(Message::AddedToLibrary),
            (_, false) => Some(Message::RemovedFromLibrary),
        }
    }

    /// Shows what the sheet of a song changed, or takes it back.
    fn place(&mut self, item: &Uri, add: &[Destination], remove: &[Destination], placed: bool, done: bool) {
        add.iter().for_each(|p| self.store.set_holds(item, &p.uri, done));
        remove.iter().for_each(|p| self.store.set_holds(item, &p.uri, !done));
        self.store.placed.set(item, placed);
    }
}

fn move_rows(rows: &mut Vec<Arc<PlaylistItem>>, uids: &[Text], to: &PlaylistPosition) {
    let target = match to {
        PlaylistPosition::BeforeUid(u) | PlaylistPosition::AfterUid(u) => Some(u),
        _ => None,
    };
    let Some(mut at) = (match target {
        Some(u) => rows.iter().position(|r| r.uid == *u),
        None => Some(if matches!(to, PlaylistPosition::Top) { 0 } else { rows.len() }),
    }) else {
        return;
    };
    if matches!(to, PlaylistPosition::AfterUid(_)) {
        at += 1;
    }
    let uids: HashSet<_> = uids.iter().collect();
    let before = rows[..at].iter().filter(|r| uids.contains(&r.uid)).count();
    let (moved, mut rest): (Vec<_>, Vec<_>) = std::mem::take(rows).into_iter().partition(|r| uids.contains(&r.uid));
    let at = at - before;
    rest.splice(at..at, moved);
    *rows = rest;
}

/// An artist that is never to be played leaves the library with the same change.
fn unfollowed(change: &Change) -> Option<&Uri> {
    match change {
        Change::Hide { uri, context: None, to: true } if uri.kind() == UriKind::Artist => Some(uri),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_sound_output_it_says_so_and_looks_again_when_asked() {
        let mut a = App::new(1200, &Default::default());
        a.handle(Event::SignedIn, 0.);
        let said = |a: &App| a.toasts.shown().last().map(|t| (t.text.clone(), t.action.clone()));
        let missing = Some((Message::NoOutput, Some(Action::LookForPlayer)));
        a.handle(Event::Outputs(vec![]), 1.);
        assert_eq!(said(&a), missing);
        a.handle(Event::Outputs(vec![]), 20.);
        a.toasts.tick(30.);
        assert_eq!(said(&a), None, "the same news is told once");
        a.handle(Event::PlayerFailed, 31.);
        assert_eq!(said(&a), missing, "a press on play says why nothing is heard");
        a.toasts.tick(60.);
        assert_eq!(a.act(Action::LookForPlayer, 61.), [Effect::LookForPlayer]);
        a.handle(Event::Outputs(vec![]), 62.);
        assert_eq!(said(&a), missing, "an answer to the question");
        a.toasts.tick(90.);
        let output = crate::settings::Output { available: true, ..Default::default() };
        a.handle(Event::Outputs(vec![output]), 91.);
        assert_eq!(a.handle(Event::PlayerFailed, 92.), [Effect::LookForPlayer], "they may be gone since");
        assert_eq!(said(&a), Some((Message::CantPlay, None)));
        a.handle(Event::Outputs(vec![]), 92.1);
        assert_eq!(said(&a), missing, "the headphones were pulled out");
        a.toasts.tick(110.);
        let phone = |local, active| crate::Device { local, active, ..Default::default() };
        a.handle(Event::Devices([phone(true, false), phone(false, true)].into()), 111.);
        assert_eq!(a.handle(Event::PlayerFailed, 112.), []);
        assert_eq!(said(&a), Some((Message::CantPlay, None)), "the phone needs no output of this PC");
        a.toasts.tick(120.);
        a.handle(Event::PlayerMissing { output: false }, 121.);
        assert_eq!(said(&a), Some((Message::NoPlayer, Some(Action::LookForPlayer))));
    }

    #[test]
    fn signing_out_keeps_the_settings_of_this_computer() {
        let mut app = App::new(1440, &SavedPanels::default());
        app.restore_settings(crate::Settings { canvas: false, zoom_percent: 110, ..Default::default() });
        app.handle(Event::SignedIn, 0.);
        app.handle(Event::SignedOut, 1.);
        assert_eq!((app.settings.canvas, app.settings.zoom_percent, app.show_canvas), (false, 110, false));
    }

    #[test]
    fn what_belongs_to_this_pc_survives_the_account() {
        let mut mine = crate::Settings {
            zoom_percent: 120,
            volume: 0.3,
            output_device: Some("speakers".into()),
            exclusive_mode: true,
            equalizer_enabled: true,
            equalizer_bands: [1., 2., 3., 4., 5., 6.],
            compact_library: true,
            local_file_sources: vec!["C:/Music".into()],
            cache_dir: Some("D:/cache".into()),
            app_icon: "spotify".into(),
            close_to_tray: true,
            ..Default::default()
        };
        mine.panels.left_default = Some(300);
        mine.panels.right = Some(RightPanel::Queue);
        mine.panels.right_width = Some(310);
        mine.extra.insert("something_new".into(), 1.into());
        Arc::make_mut(&mut mine.panels.library).choose(crate::library::Choice::Layout(crate::library::Layout::Compact));
        let mut after = mine.clone();
        assert!(!after.clear_account_state(), "there was nothing of an account");
        after.private_session = true;
        after.extra.insert("last_played".into(), 1.into());
        after.extra.insert("recently_played".into(), 1.into());
        after.panels.jam_dismissed = [true, true];
        assert!(after.clear_account_state());
        assert_eq!(after, mine);
    }

    #[test]
    fn signing_out_clears_pins_filters_and_account_state_for_next_account() {
        let mut app = App::new(1440, &SavedPanels::default());
        app.restore_settings(crate::Settings {
            compact_library: true,
            zoom_percent: 120,
            private_session: true,
            dismissed_following_banner: true,
            ..Default::default()
        });
        app.handle(Event::SignedIn, 0.0);
        let pin = Uri::playlist("account1_pin");
        let folder = Uri::folder("account1", "f1");
        app.handle(Event::Changed(Change::Pin { uri: pin.clone(), to: true }, Ok(None)), 0.1);
        app.act(
            Action::Library(crate::library::Choice::Filter(None, vec![gravify_model::LibraryFilter::Playlists])),
            0.2,
        );
        app.act(Action::Library(crate::library::Choice::Expand(folder.clone())), 0.3);
        app.act(Action::Jam(crate::jam::Intent::DismissBanner(true)), 0.4);
        // Save a preference so settings.panels mirrors the old account's panels too.
        app.act(Action::Set(crate::Setting::Zoom(120)), 0.5);

        let effects = app.handle(Event::SignedOut, 1.0);
        assert!(effects.contains(&Effect::SavePanels));
        assert!(effects.contains(&Effect::SaveSettings));
        assert!(app.panels.library.pin_order.is_empty());
        assert!(app.panels.library.filters(None).is_empty());
        assert!(app.panels.library.expanded.is_empty());
        assert_eq!(app.panels.library.layout, crate::library::Layout::Compact);
        assert_eq!(app.panels.jam_dismissed, [false, false]);
        assert!(app.settings.panels.library.pin_order.is_empty());
        assert!(app.settings.panels.library.filters(None).is_empty());
        assert!(app.settings.panels.library.expanded.is_empty());
        assert_eq!(app.settings.panels.jam_dismissed, [false, false]);
        assert!(!app.settings.private_session);
        assert!(!app.settings.dismissed_following_banner);
        assert_eq!(app.settings.zoom_percent, 120);

        app.handle(Event::SignedIn, 2.0);
        assert!(app.panels.library.pin_order.is_empty());
        assert!(app.panels.library.filters(None).is_empty());
        assert!(!app.settings.private_session);
    }
    use gravify_model::{HomePage, Playlist, PlaylistItemContent};

    fn app() -> App {
        let mut a = App::new(1920, &SavedPanels::default());
        a.handle(Event::SignedIn, 0.0);
        // The question for the songs in the playlists has a test of its own.
        a.store.placed = Default::default();
        a
    }

    fn song(i: usize) -> PlaylistItem {
        PlaylistItem {
            uid: i.to_string().into(),
            added_at: None,
            added_by: None,
            content: PlaylistItemContent::Track(Box::default()),
            mix: Default::default(),
        }
    }

    #[test]
    fn smart_shuffle_honors_the_setting_and_ignores_stale_removals() {
        let mut a = app();
        a.player.allowed.smart_shuffle = true;
        assert!(a.can_smart_shuffle());
        a.settings.smart_shuffle = false;
        assert!(!a.can_smart_shuffle());
        assert!(a.act(Action::SetShuffle(Shuffle::Smart), 0.).is_empty());
        assert!(a.act(Action::Player(Command::SetShuffle(Shuffle::Smart)), 0.).is_empty());
        a.settings.smart_shuffle = true;
        a.player.devices = [crate::Device { active: true, ..Default::default() }].into();
        assert!(!a.can_smart_shuffle());
        a.player.devices = [].into();
        a.player.queue.upcoming = [crate::QueueRow {
            queued_by: None,
            item: song(1).content,
            source: crate::QueueSource::Suggestion,
            uid: "row".into(),
        }]
        .into();
        let remove = Action::RemoveSuggestion("row".into());
        assert_eq!(a.act(remove.clone(), 0.), [Effect::Player(Command::RemoveFromQueue(["row".into()].into()))]);
        a.player.queue.upcoming = [].into();
        assert!(a.act(remove, 0.).is_empty());
    }

    fn open_playlist(a: &mut App, songs: usize) -> Uri {
        let uri = Uri::playlist("p");
        let q = Query::Playlist(uri.clone(), 0);
        a.act(Action::Open(uri.clone()), 0.0);
        assert_eq!(a.act(Action::Want(q.clone()), 0.0), [Effect::Fetch(q.clone())]);
        let p = Playlist { total_count: songs as u64, items: (0..songs).map(song).collect(), ..Default::default() };
        a.handle(Event::Answer(q, Ok(Answer::Playlist(Box::new(p)))), 0.0);
        uri
    }

    fn order(a: &App, uri: &Uri) -> String {
        a.store.playlists.view(uri).ready().unwrap().rows.loaded().map(|(_, r)| r.uid.to_string()).collect()
    }

    fn uids(list: &[usize]) -> Arc<[Text]> {
        list.iter().map(|i| Text::from(i.to_string())).collect()
    }

    #[test]
    fn what_the_system_cannot_do_is_not_forgotten_with_new_settings_info() {
        let mut a = App::new(1920, &SavedPanels::default());
        a.settings_info.capabilities.close_to_tray = false;
        a.handle(Event::SettingsInfo(Box::default()), 0.0);
        assert!(!a.settings_info.capabilities.close_to_tray, "the window would be hidden for good");
    }

    #[test]
    fn nothing_is_fetched_before_the_sign_in() {
        let mut a = App::new(1920, &SavedPanels::default());
        assert!(a.act(Action::Want(Query::Home(None)), 0.0).is_empty());
        a.handle(Event::SignedIn, 0.1);
        assert_eq!(a.act(Action::Want(Query::Home(None)), 0.2), [Effect::Fetch(Query::Home(None))]);
        a.handle(Event::Answer(Query::Home(None), Ok(Answer::Home(HomePage::default()))), 0.3);
        assert!(a.act(Action::Want(Query::Home(None)), 0.4).is_empty());
        a.handle(Event::SignedOut, 0.5);
        assert!(a.store.home.view(&None).ready().is_none() && a.phase == Phase::SignedOut);
    }

    #[test]
    fn one_page_at_a_time_is_fetched_ahead_and_opens_without_waiting() {
        let mut a = app();
        let (p, q) = (Uri::playlist("p"), Uri::playlist("q"));
        let query = Query::Playlist(p.clone(), 0);
        assert_eq!(a.act(Action::Prepare(p.clone()), 0.0), [Effect::Fetch(query.clone())]);
        assert!(a.act(Action::Prepare(p.clone()), 0.1).is_empty());
        assert!(a.act(Action::Prepare(q.clone()), 0.2).is_empty(), "the first one is still on its way");
        a.handle(Event::Answer(query.clone(), Ok(Answer::Playlist(Default::default()))), 0.3);
        a.act(Action::Open(p.clone()), 0.4);
        assert!(a.act(Action::Want(query), 0.4).is_empty());
        assert!(a.store.playlists.view(&p).ready().is_some());
        assert_eq!(a.act(Action::Prepare(q), 0.5).len(), 1);
        assert!(a.act(Action::Prepare(Uri::track("t")), 9.0).is_empty());
    }

    #[test]
    fn startup_seed_shows_home_and_library_immediately_while_still_refreshing() {
        let mut a = app();
        let home = HomePage {
            sections: vec![gravify_model::HomeSection { title: "Cached".into(), ..Default::default() }],
            ..Default::default()
        };
        a.handle(Event::Seed(Query::Home(None), Answer::Home(home)), 0.0);
        assert_eq!(a.store.home.view(&None).ready().unwrap().sections[0].title.as_ref(), "Cached");
        // Seeded entry is stale so want() still refreshes in the background without hiding cached data.
        assert_eq!(a.act(Action::Want(Query::Home(None)), 0.1), [Effect::Fetch(Query::Home(None))]);
        assert_eq!(a.store.home.view(&None).ready().unwrap().sections[0].title.as_ref(), "Cached");
    }

    #[test]
    fn a_saved_home_that_cannot_be_renewed_is_tried_again_by_itself_and_then_says_so() {
        let home = || Query::Home(None);
        let seeded = || {
            let mut a = app();
            a.handle(Event::Seed(home(), Answer::Home(HomePage::default())), 0.);
            assert_eq!(a.act(Action::Want(home()), 0.), [Effect::Fetch(home())]);
            a
        };
        let told = |a: &App| a.toasts.shown().iter().any(|t| t.text == Message::HomeOutdated);
        let fail = |a: &mut App, why, now| drop(a.handle(Event::Answer(home(), Err(why)), now));

        let mut a = seeded();
        fail(&mut a, Failure::Other, 1.);
        assert_eq!((told(&a), a.next_change(1.)), (false, Some(3.)), "a window at rest is drawn for it");
        assert_eq!(a.next_change(3.), None, "a window that draws no page is not drawn all the time");
        assert_eq!(a.act(Action::Want(home()), 3.), [Effect::Fetch(home())]);
        fail(&mut a, Failure::Other, 4.);
        assert!(told(&a));

        // Nobody may ask again: there is nothing to wait for.
        for why in [Failure::NotFound, Failure::Busy(Some(60))] {
            let mut a = seeded();
            fail(&mut a, why, 1.);
            assert!(told(&a), "{why:?}");
        }

        // Another page is open.
        let mut a = seeded();
        a.act(Action::Go(Route::Browse.into()), 0.5);
        fail(&mut a, Failure::NotFound, 1.);
        assert_eq!((told(&a), a.next_change(1.)), (false, None));
        a.act(Action::Go(Route::Home.into()), 9.);
        assert!(told(&a));
    }

    #[test]
    fn the_rest_of_the_library_and_the_first_playlists_are_fetched_after_the_start() {
        let mut a = app();
        // Library page 0 triggers background preload of remaining library pages and top playlists after 2.5s.
        let view = crate::LibraryView::default();
        let q0 = Query::Library(view.clone(), 0);
        let pl = Uri::playlist("top1");
        a.act(Action::Want(q0.clone()), 0.2);
        let mut items = vec![gravify_model::LibraryItem {
            uri: pl.clone(),
            kind: gravify_model::LibraryItemKind::Playlist,
            name: "Top 1".into(),
            ..Default::default()
        }];
        for i in 1..50 {
            items.push(gravify_model::LibraryItem {
                uri: Uri::album(&format!("alb{i}")),
                kind: gravify_model::LibraryItemKind::Album,
                name: format!("Album {i}").into(),
                ..Default::default()
            });
        }
        let page = gravify_model::LibraryPage { items, total_count: 100, ..Default::default() };
        a.handle(Event::Answer(q0, Ok(Answer::Library(page))), 0.3);
        // Before 2.5s: no background preload yet.
        assert!(a.act(Action::Scrolled, 1.0).is_empty());
        // After 2.5s: first queued preload (Library offset 50) fires, then top playlist after it answers.
        let pre1 = a.act(Action::Scrolled, 3.0);
        assert!(pre1.contains(&Effect::Fetch(Query::Library(view.clone(), 50))));
        assert!(a.act(Action::Scrolled, 4.0).is_empty(), "one at a time");
        let pre2 = a.handle(
            Event::Answer(
                Query::Library(view, 50),
                Ok(Answer::Library(gravify_model::LibraryPage { total_count: 100, ..Default::default() })),
            ),
            3.1,
        );
        assert!(pre2.contains(&Effect::Fetch(Query::Playlist(pl, 0))));
    }

    /// Rows that cannot be shown move the later ones up, so the rows of one page can lie on two.
    #[test]
    fn every_page_of_the_library_is_fetched_ahead_if_the_first_has_a_gap() {
        let mut a = app();
        let page = |rows: usize| {
            let items = vec![gravify_model::LibraryItem::default(); rows];
            Ok(Answer::Library(gravify_model::LibraryPage { items, total_count: 150, ..Default::default() }))
        };
        let at = |offset| Query::Library(crate::LibraryView::default(), offset);
        a.act(Action::Want(at(0)), 0.2);
        a.handle(Event::Answer(at(0), page(49)), 0.3);
        assert_eq!(a.act(Action::Scrolled, 3.0), [Effect::Fetch(at(50))]);
        assert_eq!(a.handle(Event::Answer(at(50), page(50)), 3.1), [Effect::Fetch(at(100))]);
    }

    #[test]
    fn a_page_of_the_library_that_failed_ahead_is_asked_for_again_when_it_is_seen() {
        let mut a = app();
        let view = crate::LibraryView::default();
        let (first, second) = (Query::Library(view.clone(), 0), Query::Library(view, 50));
        a.act(Action::Want(first.clone()), 0.2);
        let items = vec![gravify_model::LibraryItem::default(); 50];
        let page = gravify_model::LibraryPage { items, total_count: 100, ..Default::default() };
        a.handle(Event::Answer(first.clone(), Ok(Answer::Library(page))), 0.3);
        assert_eq!(a.act(Action::Scrolled, 3.0), [Effect::Fetch(second.clone())]);
        a.handle(Event::Answer(second.clone(), Err(Failure::Busy(None))), 3.1);
        assert_eq!(a.act(Action::WantRows(first, 40..60), 3.2), [Effect::Fetch(second)]);
    }

    fn plays(id: &str) -> Event {
        let track = gravify_model::Track {
            uri: Uri::track(id),
            artists: vec![gravify_model::ArtistRef { uri: Uri::artist(id), name: "A".into() }].into(),
            album: Some(gravify_model::AlbumRef { uri: Uri::album(id), name: "B".into() }),
            ..Default::default()
        };
        Event::Player(Box::new(Report {
            playing: Some(Arc::new(crate::player::Playing {
                item: gravify_model::PlaylistItemContent::Track(Box::new(track)),
                uid: id.into(),
                kind: crate::panels::PlayingKind::Audio,
            })),
            ..Default::default()
        }))
    }

    #[test]
    fn artist_and_album_are_fetched_for_a_song_that_stays_and_not_for_skipped_ones() {
        let mut a = app();
        a.preload_after = 0.;
        let fetched = |effects: Vec<Effect>| -> Vec<Query> {
            effects.into_iter().filter_map(|e| if let Effect::Fetch(q) = e { Some(q) } else { None }).collect()
        };
        for i in 0..30 {
            assert_eq!(fetched(a.handle(plays(&i.to_string()), f64::from(i) * 0.3)), []);
        }
        assert_eq!(a.preload_due(), Some(29. * 0.3 + PRELOAD_SONG_AFTER));
        let (artist, album) = (Query::Artist(Uri::artist("29")), Query::Album(Uri::album("29"), 0));
        assert_eq!(fetched(a.act(Action::Scrolled, 11.)), std::slice::from_ref(&artist));
        assert_eq!(fetched(a.act(Action::Scrolled, 11.1)), []);
        // The server has had enough. Nothing is fetched in advance for a minute, or as long as it says.
        a.handle(Event::Answer(artist, Err(Failure::Busy(Some(90)))), 12.);
        assert_eq!(fetched(a.act(Action::Scrolled, 101.)), []);
        assert_eq!(fetched(a.act(Action::Scrolled, 103.)), [album]);
    }

    #[test]
    fn hover_prepare_supports_show_profile_and_section() {
        let mut a = app();
        let show = Uri::show("s1");
        assert_eq!(a.act(Action::Prepare(show.clone()), 0.0), [Effect::Fetch(Query::Show(show.clone(), 0))]);
        a.handle(Event::Answer(Query::Show(show, 0), Ok(Answer::Show(Default::default()))), 0.1);
        let user = Uri::user("alice");
        assert_eq!(a.act(Action::Prepare(user), 0.2), [Effect::Fetch(Query::Profile("alice".into()))]);
    }

    #[test]
    fn radio_opens_the_playlist_that_was_found() {
        let mut a = app();
        let seed = Uri::track("a");
        assert_eq!(a.act(Action::Radio(seed.clone()), 0.0), [Effect::Radio(seed.clone())]);
        a.handle(Event::Radio(Ok(Uri::playlist("station"))), 0.1);
        assert_eq!(a.page().route, Route::Playlist("station".into()));
        a.handle(Event::Radio(Err(Failure::Other)), 0.2);
        assert_eq!(a.toasts.shown()[0].text, Message::Failed(Failure::Other));
        a.handle(Event::Online(false), 0.3);
        assert!(!a.act(Action::Radio(seed), 0.4).iter().any(|e| matches!(e, Effect::Radio(_))));
    }

    #[test]
    fn an_invitation_is_a_link_that_is_asked_for_once() {
        let mut a = app();
        let pl = Uri::playlist("pl99");
        let invite = Action::InviteCollaborators(pl.clone());
        assert_eq!(a.act(invite.clone(), 0.0), [Effect::InviteCollaborators(pl.clone())]);
        assert!(a.act(invite.clone(), 0.0).is_empty());
        let answer = |token| Event::CollaboratorInvite { playlist: pl.clone(), token };
        let effects = a.handle(answer(Ok("tok42".into())), 0.1);
        assert_eq!(effects, [Effect::Copy("https://open.spotify.com/playlist/pl99?pt=tok42".into())]);
        assert_eq!(a.toasts.shown()[0].text, Message::LinkCopied);

        assert_eq!(a.act(invite.clone(), 0.3), [Effect::InviteCollaborators(pl.clone())]);
        a.handle(answer(Err(Failure::Other)), 0.4);
        assert_eq!(a.toasts.shown().last().unwrap().text, Message::Failed(Failure::Other));

        // The next account must not get the link of the one before.
        a.act(invite, 0.45);
        a.handle(Event::SignedOut, 0.46);
        a.handle(Event::SignedIn, 0.47);
        assert!(!a.handle(answer(Ok("old".into())), 0.48).iter().any(|e| matches!(e, Effect::Copy(_))));

        a.handle(Event::Online(false), 0.5);
        assert!(a.act(Action::InviteCollaborators(pl), 0.6).is_empty());
        assert_eq!(a.toasts.shown().last().unwrap().text, Message::Failed(Failure::Offline));
    }

    #[test]
    fn a_dot_announces_new_releases_until_the_page_is_opened() {
        let mut a = App::new(1920, &SavedPanels::default());
        let fetch = [Query::AccountSettings, Query::ListShuffles].map(Effect::Fetch);
        let first: Vec<_> = [Effect::WatchUpdates].into_iter().chain(fetch).collect();
        assert_eq!(a.handle(Event::SignedIn, 0.0), first);
        let ask = |a: &mut App, now| a.act(Action::Want(Query::Releases(Default::default())), now);
        assert_eq!(ask(&mut a, 1.0).len(), 1);
        a.handle(Event::Answer(Query::Releases(Default::default()), Ok(Answer::Releases(Vec::new()))), 1.0);
        assert!(ask(&mut a, 2.0).is_empty() && !a.fresh_releases);
        a.handle(Event::NewReleases, 3.0);
        assert!(a.fresh_releases);
        a.act(Action::Go(Route::WhatsNew.into()), 4.0);
        assert!(!a.fresh_releases);
        // The old list is asked for again.
        assert_eq!(ask(&mut a, 5.0).len(), 1);
        // News that arrives on the page is on the page.
        a.handle(Event::NewReleases, 6.0);
        assert!(!a.fresh_releases);
    }

    #[test]
    fn the_menu_asks_for_updates_only_after_the_first_word_about_them() {
        let mut a = app();
        assert!(a.act(Action::UpdatesOpen(true), 1.0).is_empty());
        a.act(Action::UpdatesOpen(false), 1.0);
        a.handle(Event::UpdatesUnread(false), 2.0);
        assert!(a.updates.enabled && !a.updates.unread);
        let ask = [Effect::FetchUpdates(None)];
        assert_eq!(a.act(Action::UpdatesOpen(true), 3.0), ask);
        a.handle(Event::Updates(Default::default()), 4.0);
        a.act(Action::UpdatesOpen(false), 5.0);
        assert!(a.act(Action::UpdatesOpen(true), 6.0).is_empty());
        a.act(Action::UpdatesOpen(false), 7.0);
        // What is in the menu is old as soon as there is something new.
        a.handle(Event::UpdatesUnread(true), 8.0);
        assert!(a.updates.unread);
        assert_eq!(a.act(Action::UpdatesOpen(true), 9.0), ask);
    }

    #[test]
    fn other_folders_bring_other_local_files() {
        use crate::feeds::Collection::{Episodes, Local};
        use crate::settings::{Setting, Switch};
        let mut a = app();
        let ask = |a: &mut App, of, now| {
            let asked = a.act(Action::Want(Query::Collection(of, 0)), now).len();
            a.handle(Event::Answer(Query::Collection(of, 0), Ok(Answer::Collection(Default::default()))), now);
            asked
        };
        let set = |a: &mut App, setting, now| drop(a.act(Action::Set(setting), now));
        assert_eq!((ask(&mut a, Local, 0.0), ask(&mut a, Episodes, 0.0)), (1, 1));
        assert_eq!((ask(&mut a, Local, 0.1), ask(&mut a, Episodes, 0.1)), (0, 0));
        set(&mut a, Setting::Switch(Switch::LocalFiles, true), 0.2);
        assert_eq!((ask(&mut a, Local, 0.3), ask(&mut a, Episodes, 0.3)), (1, 0));
        set(&mut a, Setting::Source("Music".into(), true), 0.4);
        assert_eq!((ask(&mut a, Local, 0.5), ask(&mut a, Episodes, 0.5)), (1, 0));
        set(&mut a, Setting::Switch(Switch::Canvas, false), 0.6);
        assert_eq!(ask(&mut a, Local, 0.7), 0);
    }

    #[test]
    fn an_artist_that_is_never_played_is_not_followed_any_more() {
        let artist = Uri::artist("a");
        let saved = Query::Saved([artist.clone()].into());
        let hide = |to| Change::Hide { uri: artist.clone(), context: None, to };
        for (result, follows) in [(Ok(None), false), (Err(Failure::Offline), true)] {
            let mut a = app();
            a.act(Action::Want(saved.clone()), 0.0);
            a.handle(Event::Answer(saved.clone(), Ok(Answer::Saved(vec![(artist.clone(), true)]))), 0.0);
            assert_eq!(a.act(Action::Do(hide(true)), 1.0), [Effect::Change(hide(true))]);
            assert_eq!(a.store.saved.get(&artist), Some(false));
            a.handle(Event::Changed(hide(true), result), 1.2);
            assert_eq!(a.store.saved.get(&artist), Some(follows));
            // Allowing it again does not follow it again.
            a.act(Action::Do(hide(false)), 2.0);
            a.handle(Event::Changed(hide(false), Ok(None)), 2.2);
            assert_eq!(a.store.saved.get(&artist), Some(follows));
        }
    }

    #[test]
    fn what_the_profile_shows_is_saved_with_the_account() {
        use crate::settings::{Setting, Switch};
        let mut a = app();
        let answer = |show| {
            let shown = gravify_model::ProfilePrivacySettings {
                allow_follows: true,
                show_follows: show,
                show_published_playlists: true,
            };
            Event::Answer(Query::ProfilePrivacy, Ok(Answer::ProfilePrivacy(shown)))
        };
        a.handle(answer(false), 0.0);
        assert!(!a.settings.show_follows && a.settings.playlists_on_profile);
        let turn = |a: &mut App, to| a.act(Action::Set(Setting::Switch(Switch::Follows, to)), 1.0);
        let change = Change::ProfilePrivacy { follows: Some(true), playlists: None };
        assert_eq!(turn(&mut a, true), [Effect::SaveSettings, Effect::Change(change.clone())]);
        // An answer that was asked for before the change does not undo it.
        a.handle(answer(false), 1.1);
        assert!(a.settings.show_follows);
        a.handle(Event::Changed(change, Err(Failure::Offline)), 1.2);
        assert!(!a.settings.show_follows);
        assert_eq!(a.toasts.shown()[0].text, Message::Failed(Failure::Offline));
        a.handle(answer(true), 1.3);
        assert!(a.settings.show_follows);
    }

    #[test]
    fn settings_of_the_account_are_read_saved_and_taken_back() {
        use crate::settings::{Setting, Switch};
        let mut a = app();
        let answer = |activity, locked| {
            let found = gravify_model::AccountSettings {
                allow_explicit: false,
                explicit_locked: locked,
                autoplay: false,
                share_activity: activity,
                all_followers: None,
                top_artists: false,
                new_playlists_public: Some(false),
                private_session_seconds: None,
                jam: gravify_model::jam::Tier::Premium,
                lossless: true,
            };
            Event::Answer(Query::AccountSettings, Ok(Answer::AccountSettings(found)))
        };
        assert!(!a.jam.can_start(true));
        assert_eq!(a.handle(answer(false, true), 0.0), [Effect::SaveSettings]);
        assert!(a.jam.can_start(true), "the server says that this account may start one");
        assert!(a.settings_info.lossless);
        let s = &a.settings;
        assert!(!s.allow_explicit && !s.autoplay && !s.publish_listening_activity && !s.new_playlists_public);
        assert!(s.all_followers, "what the server does not say stays");
        // What the computer says about itself does not take the lock away, and a locked setting is not changed.
        a.handle(Event::SettingsInfo(Box::default()), 0.1);
        let turn = |a: &mut App, key, to| a.act(Action::Set(Setting::Switch(key, to)), 1.0);
        assert!(turn(&mut a, Switch::Explicit, true).is_empty());
        assert!(a.handle(answer(false, false), 0.2).is_empty(), "nothing new");
        let change = Change::Account(AccountSetting::Explicit, true);
        assert_eq!(turn(&mut a, Switch::Explicit, true), [Effect::SaveSettings, Effect::Change(change.clone())]);
        a.handle(answer(false, false), 1.1);
        assert!(a.settings.allow_explicit, "asked for before the change");
        assert_eq!(a.handle(Event::Changed(change, Err(Failure::Offline)), 1.2), [Effect::SaveSettings]);
        assert!(!a.settings.allow_explicit);

        a.handle(answer(true, false), 1.3);
        let sent = a.act(Action::Set(Setting::Everyone(false)), 1.4);
        assert_eq!(sent[1..], [Effect::Change(Change::Account(AccountSetting::Audience, false))]);
        assert!(a.act(Action::Set(Setting::Everyone(false)), 1.5).is_empty());
    }

    #[test]
    fn login_methods_are_changed_on_the_account_page() {
        let sent = app().act(Action::SettingsTask(crate::SettingsTask::LoginMethods), 1.0);
        assert_eq!(sent, [Effect::OpenUrl("https://www.spotify.com/account/login-methods/".into())]);
    }

    #[test]
    fn friends_are_told_nothing_before_the_account_allows_it() {
        let found = |share, all| gravify_model::AccountSettings {
            allow_explicit: true,
            explicit_locked: false,
            autoplay: true,
            share_activity: share,
            all_followers: all,
            top_artists: true,
            new_playlists_public: Some(true),
            private_session_seconds: None,
            jam: gravify_model::jam::Tier::Premium,
            lossless: false,
        };
        let answered = |share, all| {
            let mut a = app();
            assert!(!a.shares_activity(), "the settings begin with yes, but nobody has said so");
            let answer = Event::Answer(Query::AccountSettings, Ok(Answer::AccountSettings(found(share, all))));
            let effects = a.handle(answer, 1.0);
            (a.shares_activity(), effects.contains(&Effect::SaveSettings))
        };
        assert_eq!(answered(true, Some(true)), (true, true), "the player hears of it although nothing changed");
        assert!(!answered(false, Some(true)).0 && !answered(true, Some(false)).0 && !answered(true, None).0);
    }

    #[test]
    fn a_private_session_ends_by_itself_or_with_the_program() {
        use crate::settings::{Setting, Switch};
        let turn = |a: &mut App, to| a.act(Action::Set(Setting::Switch(Switch::Private, to)), 5.0);
        let mut a = app();
        // The account does not say how long: it lasts until the program closes and nothing is sent.
        assert_eq!(turn(&mut a, true), [Effect::SaveSettings]);
        assert_eq!(
            (a.settings.private_session, a.settings.private_session_ends, a.next_change(5.0)),
            (true, None, None)
        );
        let mut saved = a.settings.clone();
        a.restore_settings(saved.clone());
        assert!(!a.settings.private_session);
        // The host keeps a copy of its own for the player, and that one ends as well.
        assert!(saved.end_old_session() && !saved.private_session && !saved.end_old_session());

        a.settings_info.private_session_seconds = Some(21600);
        turn(&mut a, true);
        let left = a.next_change(5.0).unwrap() - 5.0;
        assert!((21500.0..=21600.0).contains(&left), "{left}");
        let saved = a.settings.clone();
        a.restore_settings(saved);
        assert!(a.settings.private_session, "it goes on after a restart");
        assert!(!a.settings.clone().end_old_session());
        a.settings.private_session_ends = Some(1);
        assert_eq!(a.handle(Event::Online(true), 6.0), [Effect::SaveSettings]);
        assert_eq!((a.settings.private_session, a.settings.private_session_ends), (false, None));

        // Turning Private Session on before AccountSettings arrives still arms the timeout once it arrives,
        // and expire_private_session turns it off even while hidden in the tray.
        let mut b = app();
        turn(&mut b, true);
        assert_eq!(b.settings.private_session_ends, None);
        let found = gravify_model::AccountSettings {
            allow_explicit: true,
            explicit_locked: false,
            autoplay: true,
            share_activity: true,
            all_followers: Some(true),
            top_artists: true,
            new_playlists_public: Some(true),
            private_session_seconds: Some(21600),
            jam: gravify_model::jam::Tier::Premium,
            lossless: false,
        };
        assert_eq!(
            b.handle(Event::Answer(Query::AccountSettings, Ok(Answer::AccountSettings(found))), 10.0),
            [Effect::SaveSettings]
        );
        assert!(b.settings.private_session_ends.is_some());
        b.settings.private_session_ends = Some(1);
        assert_eq!(b.expire_private_session(), [Effect::SaveSettings]);
        assert_eq!((b.settings.private_session, b.settings.private_session_ends), (false, None));
    }

    #[test]
    fn a_refused_explicit_song_leads_to_the_settings() {
        let mut a = app();
        a.handle(Event::PlayerRefused, 0.0);
        assert_eq!(a.dialog, Some(Dialog::Explicit));
    }

    #[test]
    fn a_song_that_waits_for_the_headphones_is_not_called_broken() {
        let mut a = app();
        assert_eq!(a.handle(Event::PlayerMute, 0.0), []);
        assert_eq!(a.toasts.shown().last().map(|t| &t.text), Some(&Message::OutputSilent));
    }

    #[test]
    fn hidden_songs_and_artists_come_from_the_account_and_old_answers_do_not_undo_a_change() {
        let mut a = app();
        let (list, x, y) = (Uri::playlist("p"), Uri::track("x"), Uri::track("y"));
        let artist = Uri::artist("z");
        let known = |songs: &[&Uri]| {
            let in_context = songs.iter().map(|s| (list.clone(), (*s).clone())).collect();
            let hidden = crate::store::Hidden { in_context, artists: [artist.clone()].into() };
            Event::Answer(Query::Hidden, Ok(Answer::Hidden(Box::new(hidden))))
        };
        let shown = |a: &App, song: &Uri| a.music.hidden.contains(&(list.clone(), song.clone()));
        a.act(Action::Want(Query::Hidden), 0.0);
        a.act(Action::Want(Query::Artist(artist.clone())), 0.0);
        a.handle(known(&[&x]), 0.1);
        a.handle(Event::Answer(Query::Artist(artist.clone()), Ok(Answer::Artist(Box::default()))), 0.2);
        assert!(shown(&a, &x) && a.store.artists.view(&artist).ready().unwrap().banned);

        let hide = |song: &Uri, to| Change::Hide { uri: song.clone(), context: Some(list.clone()), to };
        a.act(Action::Do(hide(&y, true)), 0.3);
        a.act(Action::Do(hide(&x, false)), 0.3);
        assert!(shown(&a, &y) && !shown(&a, &x));
        let to_player = a.hidden();
        assert!(to_player.artists.contains(&artist) && to_player.in_context == [(list.clone(), y.clone())].into());
        assert_eq!(a.hidden_changes, 3);
        a.handle(known(&[&x]), 0.4);
        assert!(shown(&a, &y) && !shown(&a, &x));
        assert_eq!(a.act(Action::Want(Query::Hidden), 0.5), [Effect::Fetch(Query::Hidden)]);
        a.handle(Event::Changed(hide(&y, true), Err(Failure::Offline)), 0.6);
        assert!(!shown(&a, &y));
        a.handle(Event::Changed(hide(&x, false), Err(Failure::Offline)), 0.7);
        assert!(shown(&a, &x));
    }

    #[test]
    fn leaving_the_taste_profile_shows_at_once_and_goes_back_when_it_fails() {
        let mut a = app();
        let list = Uri::playlist("p");
        assert_eq!(a.no_taste(&list), None);
        let nothing = || Event::Answer(Query::Taste, Ok(Answer::Taste(Default::default())));
        a.act(Action::Want(Query::Taste), 0.0);
        a.handle(nothing(), 0.1);
        assert_eq!(a.no_taste(&list), Some(false));
        let out = Change::Exclude { uri: list.clone(), to: true };
        a.act(Action::Do(out.clone()), 0.2);
        assert_eq!(a.no_taste(&list), Some(true));
        // A menu asks again before the change is done. The answer does not know of it yet.
        assert_eq!(a.act(Action::Want(Query::Taste), 0.2), [Effect::Fetch(Query::Taste)]);
        a.handle(nothing(), 0.25);
        assert_eq!(a.no_taste(&list), Some(true));
        a.handle(Event::Changed(out, Err(Failure::Offline)), 0.3);
        assert_eq!(a.no_taste(&list), Some(false));
    }

    #[test]
    fn genres_stay_above_liked_songs_when_the_songs_are_read_again() {
        let mut a = app();
        let songs = |a: &mut App| {
            a.act(Action::Want(Query::LikedSongs(0)), 0.0);
            a.handle(Event::Answer(Query::LikedSongs(0), Ok(Answer::Tracks(gravify_model::Page::default()))), 0.0);
        };
        let shown = |a: &App| a.store.liked.view(&()).ready().unwrap().info.len();
        songs(&mut a);
        assert_eq!(shown(&a), 0);
        let tag = Arc::new(crate::music::Tag { name: "Indie".into(), tracks: [Uri::track("a")].into() });
        assert_eq!(a.act(Action::Want(Query::LikedGenres), 0.1), [Effect::Fetch(Query::LikedGenres)]);
        a.handle(Event::Answer(Query::LikedGenres, Ok(Answer::LikedGenres(vec![tag]))), 0.2);
        assert_eq!(shown(&a), 1);
        songs(&mut a);
        assert_eq!(shown(&a), 1);
        // Only a new song can belong to a genre that is not known yet.
        let mut like = |to| {
            let change = Change::Save { uris: [Uri::track("b")].into(), to };
            a.handle(Event::Changed(change, Ok(None)), 0.3);
            a.act(Action::Want(Query::LikedGenres), 0.4).len()
        };
        assert_eq!((like(false), like(true)), (0, 1));
    }

    /// The other copy may be the one that was just removed on the phone.
    #[test]
    fn duplicates_are_looked_for_again_when_the_list_changes_before_the_answer() {
        let mut a = app();
        let list = Uri::playlist("p");
        for (playlist, news) in
            [(Uri::liked_songs(), Event::LibraryChanged), (list.clone(), Event::PlaylistChanged(list))]
        {
            let found: Option<Arc<[(Text, Text)]>> = Some([("spotify:track:a".into(), "A".into())].into());
            a.act(Action::ShowDialog(Some(Dialog::Duplicates { playlist: playlist.clone(), found })), 0.1);
            a.handle(Event::PlaylistChanged(Uri::playlist("another")), 0.2);
            assert!(matches!(a.dialog, Some(Dialog::Duplicates { found: Some(_), .. })));
            a.handle(news, 0.3);
            assert_eq!(a.dialog, Some(Dialog::Duplicates { playlist, found: None }));
            assert!(a.act(Action::Confirmed, 0.4).is_empty());
        }
    }

    /// Fifty go in one request, so the first ones may be gone when a later request is refused.
    #[test]
    fn nobody_knows_what_is_saved_after_a_part_of_a_removal_failed() {
        let mut a = app();
        let both: Arc<[Uri]> = [Uri::track("a"), Uri::track("b")].into();
        a.act(Action::Want(Query::Saved(both.clone())), 0.0);
        let saved = both.iter().map(|u| (u.clone(), true)).collect();
        a.handle(Event::Answer(Query::Saved(both.clone()), Ok(Answer::Saved(saved))), 0.0);
        let change = Change::Save { uris: both.clone(), to: false };
        a.act(Action::Do(change.clone()), 0.1);
        assert_eq!(a.store.saved.get(&both[0]), Some(false));
        a.handle(Event::Changed(change, Err(Failure::Other)), 0.2);
        assert_eq!(a.store.saved.get(&both[0]), None, "it is asked for again");
    }

    #[test]
    fn signing_out_keeps_the_library_compact() {
        let mut a = app();
        a.restore_settings(crate::Settings { compact_library: true, ..Default::default() });
        let layout = a.panels.library.clone();
        a.handle(Event::SignedOut, 0.1);
        assert!(a.settings.compact_library);
        assert_eq!(a.panels.library, layout);
    }

    #[test]
    fn a_like_shows_at_once_and_goes_back_when_it_fails() {
        let mut a = app();
        let u = Uri::track("a");
        a.act(Action::Want(Query::Saved([u.clone()].into())), 0.0);
        a.handle(Event::Answer(Query::Saved([u.clone()].into()), Ok(Answer::Saved(vec![(u.clone(), false)]))), 0.0);
        let change = Change::Save { uris: [u.clone()].into(), to: true };
        assert_eq!(a.act(Action::Do(change.clone()), 1.0), [Effect::Change(change.clone())]);
        assert_eq!(a.store.saved.get(&u), Some(true));
        a.handle(Event::Changed(change, Err(Failure::Offline)), 1.2);
        assert_eq!(a.store.saved.get(&u), Some(false));
        assert_eq!(a.toasts.shown()[0].text, Message::Failed(Failure::Offline));
    }

    #[test]
    fn the_changes_of_the_sheet_show_at_once_and_go_back_when_they_fail() {
        let mut a = app();
        let item = Uri::track("a");
        let place =
            |id: &str, holds| Destination { uri: Uri::playlist(id), name: id.into(), holds, ..Default::default() };
        let view = crate::store::Destinations { item: Some(item.clone()), ..Default::default() };
        let rows = vec![place("old", true), place("new", false)];
        let page = crate::store::DestinationPage { total: 2, rows, own: None };
        a.act(Action::Want(Query::Destinations(view.clone(), 0)), 0.0);
        a.handle(Event::Answer(Query::Destinations(view.clone(), 0), Ok(Answer::Destinations(page))), 0.0);
        a.store.placed.set(&item, true);
        let holds = |a: &App| {
            let list = a.store.destinations.view(&view).ready().unwrap();
            (list.rows.get(0).unwrap().holds, list.rows.get(1).unwrap().holds, a.store.is_curated(&item))
        };
        let remove = Change::Curate {
            item: item.clone(),
            saved: None,
            add: [].into(),
            remove: [place("old", true)].into(),
            placed: [true, false],
        };
        a.act(Action::Do(remove.clone()), 1.0);
        assert_eq!(holds(&a), (false, false, false));
        a.handle(Event::Changed(remove.clone(), Err(Failure::Offline)), 1.2);
        assert_eq!(holds(&a), (true, false, true));
        a.act(Action::Do(remove.clone()), 2.0);
        a.handle(Event::Changed(remove, Ok(None)), 2.2);
        assert_eq!(a.toasts.shown().last().unwrap().text, Message::Curated(false, "old".into(), Default::default()));
        // With a like it is more than one change, and the like counts as well.
        let both = Change::Curate {
            item: item.clone(),
            saved: Some(true),
            add: [place("new", false)].into(),
            remove: [].into(),
            placed: [false, true],
        };
        a.act(Action::Do(both.clone()), 20.0);
        assert!(holds(&a) == (false, true, true) && a.store.saved.get(&item) == Some(true));
        a.handle(Event::Changed(both, Ok(None)), 20.2);
        let toast = a.toasts.shown().last().unwrap();
        assert!(toast.text == Message::ChangesSaved && toast.action.is_none() && toast.leaves_at == 25.2);
    }

    #[test]
    fn default_curation_has_a_seven_second_change_button() {
        let mut a = app();
        let uri = Uri::episode("one");
        let change = Change::Save { uris: [uri.clone()].into(), to: true };
        a.act(Action::Do(change.clone()), 1.0);
        a.handle(Event::Changed(change, Ok(None)), 1.2);
        let toast = &a.toasts.shown()[0];
        assert_eq!(toast.leaves_at, 8.2);
        assert!(toast.action.is_some());
        let id = toast.id;
        a.act(Action::ToastAction(id), 2.0);
        assert_eq!(a.dialog, Some(Dialog::Curate(uri)));
    }

    #[test]
    fn author_follow_is_silent() {
        let mut a = app();
        let uri = Uri::from_api("spotify:author:one").unwrap();
        a.handle(Event::Changed(Change::Save { uris: [uri].into(), to: true }, Ok(None)), 1.0);
        assert!(a.toasts.shown().is_empty());
    }

    #[test]
    fn removing_an_episode_has_its_own_message() {
        let mut a = app();
        a.handle(Event::Changed(Change::Save { uris: [Uri::episode("one")].into(), to: false }, Ok(None)), 1.0);
        assert_eq!(a.toasts.shown()[0].text, Message::RemovedFromEpisodes);
    }

    #[test]
    fn a_sleep_timer_counts_from_the_moment_the_server_took_it() {
        let mut a = app();
        let mut set = |timer, result| {
            a.handle(Event::Changed(Change::Timer(timer), result), 10.0);
            a.timer_until
        };
        assert_eq!(set(SleepTimer::Minutes(5), Err(Failure::Offline)), None);
        assert_eq!(set(SleepTimer::Minutes(5), Ok(None)), Some(310.0));
        assert_eq!(set(SleepTimer::Off, Err(Failure::Offline)), Some(310.0));
        assert_eq!(set(SleepTimer::EndOfItem, Ok(None)), None);
        assert_eq!(set(SleepTimer::Minutes(15), Ok(None)), Some(910.0));
        a.handle(Event::TimerOptions(Some(TimerOptions { active: true, ..Default::default() })), 20.0);
        assert_eq!(a.timer_until, Some(910.0));
        a.handle(Event::TimerOptions(Some(TimerOptions::default())), 30.0);
        assert_eq!(a.timer_until, None);
    }

    #[test]
    fn opening_an_already_saved_song_closes_the_change_button() {
        let mut a = app();
        let track = Uri::track("song");
        let save = Change::Save { uris: [track.clone()].into(), to: true };
        assert_eq!(a.act(Action::Curate(track.clone()), 1.0), [Effect::Change(save.clone())]);
        a.handle(Event::Changed(save, Ok(None)), 1.5);
        assert!(a.act(Action::Curate(track.clone()), 2.0).is_empty());
        assert_eq!(a.dialog, Some(Dialog::Curate(track)));
        assert_eq!(a.toasts.shown()[0].leaves_at, 2.0);
    }

    #[test]
    fn cover_selection_cannot_leak_into_a_different_editor() {
        let mut a = app();
        a.act(Action::ShowDialog(Some(Dialog::EditPlaylist(Uri::playlist("one")))), 1.0);
        let request = match a.act(Action::ChooseCover, 1.1)[0] {
            Effect::ChooseCover { request } => request,
            _ => panic!("picker was not opened"),
        };
        a.act(Action::ShowDialog(None), 1.2);
        a.act(Action::ShowDialog(Some(Dialog::EditPlaylist(Uri::playlist("two")))), 1.3);
        a.act(Action::ChooseCover, 1.4);
        a.handle(Event::CoverChosen { request, result: Err(CoverError::Format) }, 1.5);
        assert!(a.choosing_cover);
        assert!(a.cover.is_none());
    }

    #[test]
    fn block_is_confirmed_once_and_failure_has_no_success_message() {
        let mut a = app();
        let user = Uri::user("other");
        let change = Change::Block { user: user.clone(), to: true };
        a.act(Action::ShowDialog(Some(Dialog::BlockUser { user, name: "Other".into() })), 0.0);
        assert_eq!(a.act(Action::Confirmed, 0.1), [Effect::Change(change.clone())]);
        assert!(a.act(Action::Confirmed, 0.2).is_empty());
        a.handle(Event::Changed(change, Err(Failure::Offline)), 0.3);
        assert_eq!(a.toasts.shown()[0].text, Message::Failed(Failure::Offline));
    }

    #[test]
    fn feed_metadata_is_batched_and_deduplicated() {
        use gravify_model::{EntityCard, HomePage, HomeSection};
        let mut a = app();
        let request = Query::Home(None);
        a.act(Action::Want(request.clone()), 0.);
        let uri = Uri::album("test");
        let feed = HomeSection {
            section_type: "HomeFeedBaselineSectionData".into(),
            items: vec![EntityCard { uri: uri.clone(), ..Default::default() }],
            ..Default::default()
        };
        let page = HomePage { sections: vec![feed.clone(), feed, HomeSection::default()], ..Default::default() };
        let effects = a.handle(Event::Answer(request, Ok(Answer::Home(page))), 1.);
        let q = Query::HomePreviews([uri.clone()].into());
        assert_eq!(effects, vec![Effect::Fetch(q.clone())]);
        a.handle(Event::Answer(q.clone(), Ok(Answer::HomePreviews(vec![]))), 2.);
        assert!(a.store.home_previews.view(&uri).ready().unwrap().is_empty());
        assert!(a.act(Action::Want(q), 3.).is_empty());
    }

    #[test]
    fn marks_are_asked_for_in_one_request() {
        let mut a = app();
        let u: Vec<Uri> = (0..3).map(|i| Uri::track(&i.to_string())).collect();
        assert_eq!(a.act(Action::Want(Query::Saved(u.clone().into())), 0.0), [Effect::Fetch(Query::Saved(u.into()))]);
    }

    #[test]
    fn rows_move_and_disappear_before_the_server_answers() {
        let mut a = app();
        let p = open_playlist(&mut a, 6);
        let mut go = |list: &[usize], to: PlaylistPosition| {
            a.act(Action::Do(Change::MoveInPlaylist { playlist: p.clone(), uids: uids(list), to }), 1.0);
            order(&a, &p)
        };
        assert_eq!(go(&[0, 2], PlaylistPosition::AfterUid("4".into())), "134025");
        assert_eq!(go(&[5], PlaylistPosition::Top), "513402");
        assert_eq!(go(&[1, 4], PlaylistPosition::BeforeUid("4".into())), "531402");
        assert_eq!(go(&[3], PlaylistPosition::Bottom), "514023");
        assert_eq!(go(&[3], PlaylistPosition::BeforeUid("9".into())), "514023");
        a.act(Action::Do(Change::RemoveFromPlaylist { playlist: p.clone(), uids: uids(&[1, 0]) }), 1.0);
        assert_eq!(order(&a, &p), "5423");
    }

    #[test]
    fn deleting_the_open_playlist_leads_home() {
        let mut a = app();
        let p = open_playlist(&mut a, 1);
        a.act(Action::ShowDialog(Some(Dialog::Confirm(Change::DeletePlaylist(p.clone())))), 0.0);
        assert_eq!(a.act(Action::Confirmed, 0.0), [Effect::Change(Change::DeletePlaylist(p.clone()))]);
        assert!(a.dialog.is_none());
        a.handle(Event::Changed(Change::DeletePlaylist(p), Ok(None)), 0.1);
        assert_eq!(a.page().route, Route::Home);
    }

    #[test]
    fn a_playlist_is_left_only_where_the_request_is_known_and_leads_home() {
        let mut a = app();
        let p = open_playlist(&mut a, 1);
        let leave = Change::LeavePlaylist(p.clone());
        let ask = Action::ShowDialog(Some(Dialog::Confirm(leave.clone())));
        a.act(ask.clone(), 0.0);
        assert!(a.act(Action::Confirmed, 0.0).is_empty(), "nothing is sent as long as nobody knows what to send");
        a.knows_leaving = true;
        a.act(ask, 0.1);
        assert_eq!(a.act(Action::Confirmed, 0.1), [Effect::Change(leave.clone())]);
        a.handle(Event::Changed(leave.clone(), Err(Failure::Other)), 0.2);
        assert_eq!(a.page().route, Route::of(&p).unwrap(), "a refusal changes nothing");
        a.handle(Event::Changed(leave, Ok(None)), 0.3);
        assert_eq!(a.page().route, Route::Home);
    }

    #[test]
    fn a_new_empty_playlist_opens() {
        let mut a = app();
        let change = |items: Vec<Uri>| Change::CreatePlaylist {
            name: "x".into(),
            items: items.into(),
            folder: None,
            private: false,
        };
        a.handle(Event::Changed(change(vec![Uri::track("a")]), Ok(Some(Uri::playlist("n")))), 0.0);
        assert_eq!(a.page().route, Route::Home);
        a.handle(Event::Changed(change(vec![]), Ok(Some(Uri::playlist("n")))), 0.0);
        assert_eq!(a.page().route, Route::Playlist("n".into()));
    }

    #[test]
    fn panels_are_saved_only_when_they_change() {
        let mut a = app();
        let queue = Action::RightButton { panel: RightPanel::Queue, same_subject: true };
        assert_eq!(a.act(queue.clone(), 0.0), [Effect::SavePanels]);
        assert!(a.act(Action::Scrolled, 0.0).is_empty());
        assert_eq!(a.act(queue, 0.0), [Effect::SavePanels]);
    }

    #[test]
    fn songs_in_own_playlists_are_curated_too() {
        let mut a = app();
        let (listed, added) = (Uri::track("listed"), Uri::track("added"));
        a.handle(Event::SignedIn, 10.0);
        assert_eq!(a.next_change(10.0), Some(10.0 + PLACED_AT_START));
        let placed = |out: Vec<Effect>| out.contains(&Effect::Fetch(Query::Placed));
        assert!(!placed(a.handle(Event::PlayerFailed, 11.0)));
        assert!(placed(a.handle(Event::PlayerFailed, 13.0)));
        assert!(!placed(a.handle(Event::LibraryChanged, 20.0)), "one question at a time");
        let songs = Arc::new([crate::store::mark(&listed)].into());
        a.handle(Event::Answer(Query::Placed, Ok(Answer::Placed(songs))), 21.0);
        assert!(a.store.is_curated(&listed) && !a.store.is_curated(&added));
        assert_eq!(a.store.saved.get(&listed), None);
        // The button opens the sheet and does not save the song a second time.
        a.act(Action::Curate(listed.clone()), 21.0);
        assert_eq!(a.dialog, Some(Dialog::Curate(listed)));

        let playlist = Uri::playlist("p");
        let change = Change::AddToPlaylist {
            playlist,
            name: "P".into(),
            items: [added.clone()].into(),
            at: PlaylistPosition::Bottom,
        };
        a.handle(Event::Changed(change, Ok(None)), 22.0);
        assert!(a.store.is_curated(&added), "at once");
        assert!(placed(a.handle(Event::PlayerFailed, 23.0)));
        // A failure keeps what is known and is tried again later.
        a.handle(Event::Answer(Query::Placed, Err(Failure::Offline)), 24.0);
        assert!(a.store.is_curated(&added) && !placed(a.handle(Event::PlayerFailed, 30.0)));
        // News does not shorten the wait.
        assert!(!placed(a.handle(Event::LibraryChanged, 50.0)) && !placed(a.handle(Event::PlayerFailed, 80.0)));
        assert!(placed(a.handle(Event::PlayerFailed, 90.0)));
        a.handle(Event::Answer(Query::Placed, Err(Failure::Busy(Some(300)))), 100.0);
        assert!(!placed(a.handle(Event::LibraryChanged, 390.0)));
        assert!(placed(a.handle(Event::PlayerFailed, 401.0)));
        a.handle(Event::Answer(Query::Placed, Err(Failure::Other)), 410.0);
        assert!(!placed(a.handle(Event::PlayerFailed, 640.0)) && placed(a.handle(Event::PlayerFailed, 651.0)));
        // The name of a playlist says nothing about its songs.
        a.handle(Event::Answer(Query::Placed, Ok(Answer::Placed(Default::default()))), 660.0);
        a.handle(
            Event::Changed(Change::RenameFolder { folder: Uri::playlist("f"), name: "F".into() }, Ok(None)),
            661.0,
        );
        assert!(!placed(a.handle(Event::PlayerFailed, 670.0)));
    }

    #[test]
    fn signed_out_blocks_late_events_from_old_account() {
        let mut a = app();
        let t = Uri::track("secret");
        a.handle(Event::SignedOut, 1.0);

        let playing = Arc::new(crate::player::Playing {
            item: PlaylistItemContent::Track(Box::new(gravify_model::Track {
                uri: t.clone(),
                duration_ms: 180_000,
                ..Default::default()
            })),
            uid: "u".into(),
            kind: PlayingKind::Audio,
        });
        a.handle(Event::Player(Box::new(Report { playing: Some(playing), ..Default::default() })), 1.1);
        a.handle(
            Event::Changed(
                Change::CreatePlaylist { name: "A".into(), items: [].into(), folder: None, private: false },
                Ok(Some(Uri::playlist("secret-p"))),
            ),
            1.2,
        );
        a.handle(Event::Changed(Change::Save { uris: [t.clone()].into(), to: true }, Ok(None)), 1.3);
        a.handle(Event::Answer(Query::Saved([t.clone()].into()), Ok(Answer::Saved(vec![(t.clone(), true)]))), 1.4);
        a.handle(Event::PlayerFailed, 1.5);

        a.handle(Event::SignedIn, 2.0);
        assert!(a.player.playing.is_none());
        assert_eq!(a.page().route, Route::Home);
        assert!(a.toasts.shown().is_empty());
        assert_eq!(a.store.saved.get(&t), None);

        // Even after Account B signs in, unsolicited late answers from Account A must be dropped.
        a.handle(Event::Answer(Query::Saved([t.clone()].into()), Ok(Answer::Saved(vec![(t.clone(), true)]))), 2.1);
        a.handle(Event::Changed(Change::Save { uris: [t.clone()].into(), to: true }, Ok(None)), 2.2);
        assert_eq!(a.store.saved.get(&t), None);
    }

    #[test]
    fn want_with_nonzero_offset_fetches_page_zero_and_does_not_wedge() {
        let mut a = app();
        let u = Uri::playlist("p");
        let effects = a.act(Action::Want(Query::Playlist(u.clone(), 100)), 0.0);
        assert_eq!(effects, [Effect::Fetch(Query::Playlist(u.clone(), 0))]);
        let p = Playlist { total_count: 1, items: vec![song(0)], ..Default::default() };
        a.handle(Event::Answer(Query::Playlist(u.clone(), 0), Ok(Answer::Playlist(Box::new(p)))), 0.1);
        assert!(a.store.playlists.view(&u).ready().is_some());
    }

    #[test]
    fn replace_and_delete_redirect_close_credits_and_evict_deleted_playlist() {
        let mut a = app();
        let p = open_playlist(&mut a, 1);
        a.act(Action::ShowDialog(Some(Dialog::Credits(Uri::track("t")))), 0.0);
        a.act(Action::Replace(Route::Album("x".into()).into()), 0.1);
        assert_eq!(a.dialog, None);

        a.act(Action::Open(p.clone()), 0.2);
        a.act(Action::ShowDialog(Some(Dialog::Credits(Uri::track("t")))), 0.3);
        a.handle(Event::Changed(Change::DeletePlaylist(p.clone()), Ok(None)), 0.4);
        assert_eq!(a.page().route, Route::Home);
        assert_eq!(a.dialog, None);
        assert!(a.store.playlists.view(&p).ready().is_none());
    }

    #[test]
    fn invalid_context_uri_is_not_a_valid_context_for_now_playing() {
        let mut a = app();
        let track = Arc::new(crate::player::Playing {
            item: PlaylistItemContent::Track(Box::new(gravify_model::Track {
                uri: Uri::track("a"),
                duration_ms: 100_000,
                ..Default::default()
            })),
            uid: "1".into(),
            kind: PlayingKind::Audio,
        });
        let invalid = crate::player::Context { uri: Uri::from_api("invalid_context_uri").unwrap(), name: "".into() };
        a.handle(
            Event::Player(Box::new(Report {
                playing: Some(track.clone()),
                context: Some(invalid),
                ..Default::default()
            })),
            0.0,
        );
        assert_eq!(a.panels.right_panel.open(), None);

        // Open NPV, then switch item with empty context URI -> must close NPV.
        a.act(Action::RightButton { panel: RightPanel::NowPlaying, same_subject: true }, 0.1);
        assert_eq!(a.panels.right_panel.open(), Some(RightPanel::NowPlaying));
        let track2 = Arc::new(crate::player::Playing {
            item: PlaylistItemContent::Track(Box::new(gravify_model::Track {
                uri: Uri::track("b"),
                duration_ms: 100_000,
                ..Default::default()
            })),
            uid: "2".into(),
            kind: PlayingKind::Audio,
        });
        let empty = crate::player::Context { uri: Uri::default(), name: "".into() };
        a.handle(
            Event::Player(Box::new(Report { playing: Some(track2), context: Some(empty), ..Default::default() })),
            0.2,
        );
        assert_eq!(a.panels.right_panel.open(), None);
    }

    #[test]
    fn a_list_without_a_name_gets_the_one_that_is_known_and_keeps_it() {
        let mut a = app();
        let items =
            vec![gravify_model::LibraryItem { uri: Uri::playlist("p"), name: "Rain".into(), ..Default::default() }];
        let q = Query::Library(Default::default(), 0);
        a.act(Action::Want(q.clone()), 0.0);
        let page = gravify_model::LibraryPage { items, total_count: 1, ..Default::default() };
        a.handle(Event::Answer(q, Ok(Answer::Library(page))), 0.1);
        let plays = |name: &str| {
            let context = crate::player::Context { uri: Uri::playlist("p"), name: name.into() };
            Event::Player(Box::new(Report { context: Some(context), ..Default::default() }))
        };
        a.handle(plays(""), 0.2);
        assert_eq!(&*a.player.context.as_ref().unwrap().name, "Rain");
        a.handle(plays("Snow"), 0.3);
        a.handle(plays(""), 0.4);
        assert_eq!(&*a.player.context.as_ref().unwrap().name, "Snow");
    }

    #[test]
    fn failed_optimistic_playlist_edits_roll_back_and_remove_updates_total_count() {
        let mut a = app();
        let u = Uri::playlist("p");
        let q = Query::Playlist(u.clone(), 0);
        a.act(Action::Want(q.clone()), 0.0);
        let p = Playlist {
            name: "Original".into(),
            public: Some(true),
            total_count: 3,
            items: (0..3).map(song).collect(),
            ..Default::default()
        };
        a.handle(Event::Answer(q, Ok(Answer::Playlist(Box::new(p)))), 0.0);

        let remove = Change::RemoveFromPlaylist { playlist: u.clone(), uids: uids(&[1]) };
        a.act(Action::Do(remove.clone()), 1.0);
        let list = a.store.playlists.view(&u).ready().unwrap();
        assert_eq!((list.rows.len(), list.info.total_count), (2, 2));
        a.handle(Event::Changed(remove, Err(Failure::Offline)), 1.1);
        let list = a.store.playlists.view(&u).ready().unwrap();
        assert_eq!((list.rows.len(), list.info.total_count), (3, 3));

        let edit = Change::EditPlaylist {
            playlist: u.clone(),
            update: PlaylistMetadataUpdate { name: Some("Edited".into()), ..Default::default() },
        };
        a.act(Action::Do(edit.clone()), 2.0);
        assert_eq!(&*a.store.playlists.view(&u).ready().unwrap().info.name, "Edited");
        a.handle(Event::Changed(edit, Err(Failure::Offline)), 2.1);
        assert_eq!(&*a.store.playlists.view(&u).ready().unwrap().info.name, "Original");

        let pub_change = Change::PublishPlaylist { playlist: u.clone(), public: false };
        a.act(Action::Do(pub_change.clone()), 3.0);
        assert_eq!(a.store.playlists.view(&u).ready().unwrap().info.public, Some(false));
        a.handle(Event::Changed(pub_change, Err(Failure::Offline)), 3.1);
        assert_eq!(a.store.playlists.view(&u).ready().unwrap().info.public, Some(true));
    }

    #[test]
    fn player_failed_and_timeout_revert_optimistic_player_state() {
        let mut a = app();
        let playing = Arc::new(crate::player::Playing {
            item: PlaylistItemContent::Track(Box::new(gravify_model::Track {
                uri: Uri::track("a"),
                duration_ms: 200_000,
                ..Default::default()
            })),
            uid: "1".into(),
            kind: PlayingKind::Audio,
        });
        a.handle(
            Event::Player(Box::new(Report {
                playing: Some(playing),
                is_playing: true,
                position_ms: 10_000,
                duration_ms: 200_000,
                speed: 1.0,
                volume: Some(0.6),
                allowed: crate::player::Allowed {
                    pause: true,
                    resume: true,
                    seek: true,
                    repeat_context: true,
                    ..Default::default()
                },
                ..Default::default()
            })),
            0.0,
        );
        a.act(Action::TogglePlay, 0.0);
        a.act(Action::Seek(150_000), 0.0);
        assert!(!a.player.is_playing.get());
        assert_eq!(a.player.position_ms(0.0), 150_000);
        a.handle(Event::PlayerFailed, 0.1);
        assert!(a.player.is_playing.get());
        assert_eq!(a.player.position_ms(0.1), 10_100);

        a.act(Action::CycleRepeat, 1.0);
        assert_eq!(a.player.repeat.get(), crate::player::Repeat::Context);
        a.act(Action::Scrolled, 4.0);
        assert_eq!(a.player.repeat.get(), crate::player::Repeat::Off);
    }

    #[test]
    fn sleep_pauses_only_what_plays_here() {
        let playing = |a: &mut App| {
            let track = gravify_model::Track { uri: Uri::track("a"), duration_ms: 200_000, ..Default::default() };
            let playing = crate::player::Playing {
                item: PlaylistItemContent::Track(Box::new(track)),
                uid: "1".into(),
                kind: PlayingKind::Audio,
            };
            let allowed = crate::player::Allowed { pause: true, resume: true, ..Default::default() };
            let report = Report { playing: Some(playing.into()), is_playing: true, allowed, ..Default::default() };
            a.handle(Event::Player(Box::new(report)), 0.0);
        };
        let mut a = app();
        assert!(a.handle(Event::Suspending, 0.0).is_empty());
        playing(&mut a);
        assert_eq!(a.handle(Event::Suspending, 1.0), [Effect::Player(Command::Pause)]);
        assert!(a.handle(Event::Resumed, 2.0).is_empty());

        let mut a = app();
        playing(&mut a);
        let phone = crate::Device { active: true, local: false, ..Default::default() };
        a.handle(Event::Devices([phone].into()), 0.5);
        assert!(a.handle(Event::Suspending, 1.0).is_empty());
        assert!(a.player.is_playing.get());
    }

    #[test]
    fn reload_fetches_again_and_keeps_what_is_there() {
        let mut a = app();
        let q = Query::Home(None);
        a.act(Action::Want(q.clone()), 0.0);
        a.handle(Event::Answer(q.clone(), Ok(Answer::Home(HomePage::default()))), 0.0);
        assert!(a.act(Action::Want(q.clone()), 1.0).is_empty());
        a.act(Action::Reload, 1.0);
        assert!(a.store.home.view(&None).ready().is_some());
        assert_eq!(a.act(Action::Want(q.clone()), 1.1), [Effect::Fetch(q)]);
    }

    #[test]
    fn mixed_save_outdates_liked_songs_and_clearing_recent_searches_leaves_page() {
        let mut a = app();
        let q = Query::LikedSongs(0);
        a.act(Action::Want(q.clone()), 0.0);
        a.handle(Event::Answer(q.clone(), Ok(Answer::Tracks(gravify_model::Page::default()))), 0.0);
        assert!(a.act(Action::Want(q.clone()), 1.0).is_empty());

        let mixed = Change::Save { uris: [Uri::episode("e1"), Uri::track("t1")].into(), to: true };
        a.act(Action::Do(mixed.clone()), 1.5);
        a.handle(Event::Changed(mixed, Ok(None)), 1.6);
        assert_eq!(a.act(Action::Want(q.clone()), 1.7), [Effect::Fetch(q)]);

        a.act(Action::Go(Route::RecentSearches.into()), 2.0);
        assert_eq!(a.page().route, Route::RecentSearches);
        a.handle(Event::Changed(Change::ForgetSearches(None), Ok(None)), 2.1);
        assert_eq!(a.page().route, Route::Browse);
    }

    #[test]
    fn a_playlist_shows_at_once_and_its_mixing_comes_later() {
        let mut a = app();
        let uri = Uri::playlist("own1");
        let list = |a: &mut App, now| {
            let rows =
                Playlist { uri: uri.clone(), total_count: 2, items: vec![song(0), song(1)], ..Default::default() };
            a.act(Action::Want(Query::Playlist(uri.clone(), 0)), now);
            a.handle(Event::Answer(Query::Playlist(uri.clone(), 0), Ok(Answer::Playlist(Box::new(rows)))), now);
        };
        let lens = |mixed| {
            let row = gravify_model::PlaylistItemMix { decorated: mixed, ..Default::default() };
            let mix = PlaylistMix { mixed, ..Default::default() };
            let items = vec![(Some(song(1).uid), Some(song(1).content.uri().clone()), row)];
            Ok(Answer::Mix(Box::new(gravify_model::PlaylistLens { mix, items })))
        };
        let shown = |a: &App| {
            let list = a.store.playlists.view(&uri).ready().unwrap();
            (
                list.info.mix.is_active(),
                list.rows.get(1).unwrap().mix.decorated,
                list.rows.get(0).unwrap().mix.decorated,
            )
        };
        list(&mut a, 0.0);
        assert_eq!(shown(&a), (false, false, false));
        assert_eq!(a.act(Action::Want(Query::Mix(uri.clone())), 0.0), [Effect::Fetch(Query::Mix(uri.clone()))]);
        a.handle(Event::Answer(Query::Mix(uri.clone()), lens(true)), 1.0);
        assert_eq!(shown(&a), (true, true, false));
        // The rows come again, and nothing blinks.
        list(&mut a, 40.0);
        assert_eq!(shown(&a), (true, true, false));
        assert!(a.act(Action::Want(Query::Mix(uri.clone())), 40.0).is_empty());

        // An answer from before the press does not take the press back. Afterwards the server is asked again.
        let off =
            Change::SetPlaylistMix { playlist: uri.clone(), action: MixAction::OwnerToggle(false), revision: None };
        a.act(Action::Want(Query::Mix(uri.clone())), 400.0);
        a.act(Action::Do(off.clone()), 400.1);
        a.handle(Event::Answer(Query::Mix(uri.clone()), lens(true)), 400.2);
        list(&mut a, 400.3);
        assert!(!shown(&a).0);
        a.handle(Event::Changed(off, Ok(None)), 401.0);
        assert_eq!(a.act(Action::Want(Query::Mix(uri.clone())), 401.1), [Effect::Fetch(Query::Mix(uri.clone()))]);
        a.handle(Event::Answer(Query::Mix(uri.clone()), lens(false)), 401.5);
        assert_eq!(shown(&a), (false, false, false));
    }

    /// A playlist with two rows, the first of them with a transition of the server.
    fn mixed_list(a: &mut App, uri: &Uri, mix: PlaylistMix, now: f64) {
        let rows = Playlist { uri: uri.clone(), total_count: 2, items: vec![song(0), song(1)], ..Default::default() };
        a.act(Action::Want(Query::Playlist(uri.clone(), 0)), now);
        a.act(Action::Want(Query::Mix(uri.clone())), now);
        a.handle(Event::Answer(Query::Playlist(uri.clone(), 0), Ok(Answer::Playlist(Box::new(rows)))), now);
        a.handle(Event::Answer(Query::Mix(uri.clone()), mix_answer(mix)), now);
    }

    fn mix_answer(mix: PlaylistMix) -> Result<Answer, Failure> {
        let row = gravify_model::PlaylistItemMix { decorated: true, transition: Some(cut(1)), ..Default::default() };
        let items = vec![(Some(song(0).uid), Some(song(0).content.uri().clone()), row)];
        Ok(Answer::Mix(Box::new(gravify_model::PlaylistLens { mix, items })))
    }

    fn cut(start: i32) -> TransitionRecipe {
        let overlap = gravify_model::TransitionOverlap { start_a_ms: start, ..Default::default() };
        TransitionRecipe { overlap: Some(overlap), is_overlap_override: true, ..Default::default() }
    }

    fn shown_transition(a: &App, uri: &Uri) -> Option<TransitionRecipe> {
        a.store.playlists.view(uri).ready().unwrap().rows.get(0).unwrap().mix.transition.clone()
    }

    #[test]
    fn a_saved_transition_stays_on_show_until_the_server_knows_it() {
        let mut a = app();
        let uri = Uri::playlist("own1");
        let mix = PlaylistMix { mixed: true, ..Default::default() };
        mixed_list(&mut a, &uri, mix.clone(), 0.0);
        assert_eq!(shown_transition(&a, &uri), Some(cut(1)));
        let save = Change::SetTransition {
            playlist: uri.clone(),
            item_uid: song(0).uid,
            song: song(0).content.uri().clone(),
            revision: None,
            recipe: Some(Box::new(cut(2))),
            previous: None,
        };
        // Both are on their way when the user saves, and tell about the time before that.
        a.act(Action::Want(Query::Mix(uri.clone())), 400.0);
        a.act(Action::Do(save.clone()), 400.1);
        mixed_list(&mut a, &uri, mix.clone(), 400.2);
        assert_eq!(shown_transition(&a, &uri), Some(cut(2)), "an older answer does not take it back");

        // The server refuses. A list that comes before the answer about its mixing must not show it again.
        a.handle(Event::Changed(save, Err(Failure::Other)), 401.0);
        assert_eq!(shown_transition(&a, &uri), Some(cut(1)));
        let rows = Playlist { uri: uri.clone(), total_count: 2, items: vec![song(0), song(1)], ..Default::default() };
        a.act(Action::Want(Query::Playlist(uri.clone(), 0)), 401.1);
        a.handle(Event::Answer(Query::Playlist(uri.clone(), 0), Ok(Answer::Playlist(Box::new(rows)))), 401.2);
        assert_eq!(shown_transition(&a, &uri), Some(cut(1)));
    }

    #[test]
    fn a_press_on_mix_outlives_both_answers_from_before_it() {
        let mut a = app();
        let uri = Uri::playlist("own1");
        mixed_list(&mut a, &uri, PlaylistMix { mixed: true, ..Default::default() }, 0.0);
        let off =
            Change::SetPlaylistMix { playlist: uri.clone(), action: MixAction::OwnerToggle(false), revision: None };
        a.act(Action::Want(Query::Mix(uri.clone())), 400.0);
        a.act(Action::Do(off.clone()), 400.1);
        // First the list, then its mixing.
        mixed_list(&mut a, &uri, PlaylistMix { mixed: true, ..Default::default() }, 400.2);
        let active = |a: &App| a.store.playlists.view(&uri).ready().unwrap().info.mix.is_active();
        assert!(!active(&a));
        a.handle(Event::Changed(off, Err(Failure::Offline)), 401.0);
        assert!(active(&a), "it was refused");
    }

    #[test]
    fn a_new_name_on_its_way_does_not_hide_what_is_learned_about_the_mixing() {
        let mut a = app();
        let uri = Uri::playlist("own1");
        mixed_list(&mut a, &uri, PlaylistMix::default(), 0.0);
        a.act(Action::Want(Query::Mix(uri.clone())), 400.0);
        let name = PlaylistMetadataUpdate { name: Some("New".into()), ..Default::default() };
        a.act(Action::Do(Change::EditPlaylist { playlist: uri.clone(), update: name }), 400.1);
        a.handle(
            Event::Answer(Query::Mix(uri.clone()), mix_answer(PlaylistMix { mixed: true, ..Default::default() })),
            400.2,
        );
        assert!(a.store.playlists.view(&uri).ready().unwrap().info.mix.is_active());
    }

    /// A list of somebody else that Spotify mixes says "only-auto" about itself for as long as that is on.
    #[test]
    fn automix_that_is_turned_off_is_off_at_once() {
        let mut a = app();
        let uri = Uri::playlist("other1");
        let on = PlaylistMix { mixed: true, only_auto: true, auto_mix_on: true, ..Default::default() };
        mixed_list(&mut a, &uri, on, 0.0);
        let off = Change::SetPlaylistMix { playlist: uri.clone(), action: MixAction::AutoMix(false), revision: None };
        a.act(Action::Do(off), 1.0);
        assert!(!a.store.playlists.view(&uri).ready().unwrap().info.mix.is_active());
    }

    #[test]
    fn tempo_and_key_are_asked_for_once_and_together() {
        let mut a = app();
        let songs: Arc<[Uri]> = [Uri::track("a"), Uri::track("b"), Uri::episode("c")].into();
        let ask = Query::TrackAudio([Uri::track("a"), Uri::track("b")].into());
        assert_eq!(a.act(Action::Want(Query::TrackAudio(songs.clone())), 0.0), [Effect::Fetch(ask.clone())]);
        assert!(a.act(Action::Want(Query::TrackAudio(songs.clone())), 0.1).is_empty());
        let known = gravify_model::TrackAudioInfo { bpm: Some(120.), ..Default::default() };
        a.handle(Event::Answer(ask, Ok(Answer::TrackAudio(vec![(Uri::track("a"), known)]))), 0.2);
        assert_eq!(a.store.audio.get(&Uri::track("a")).unwrap().bpm, Some(120.));
        assert!(a.store.audio.get(&Uri::track("b")).is_none());
        // The server knows nothing about the second one. It is not asked again and again.
        assert!(a.act(Action::Want(Query::TrackAudio(songs.clone())), 60.0).is_empty());

        // Waveforms (237) are asked separately and merge with existing tempo/key (222) without losing either.
        let ask_wf = Query::TrackWaveforms([Uri::track("a"), Uri::track("b")].into());
        assert_eq!(a.act(Action::Want(Query::TrackWaveforms(songs.clone())), 61.0), [Effect::Fetch(ask_wf.clone())]);
        let wf = gravify_model::ThreeBandWaveform {
            sample_rate: 44_100,
            sample_window_ms: 1000,
            lows: vec![10, 80],
            mids: vec![20, 40],
            highs: vec![5, 15],
            ..Default::default()
        }
        .with_maxima();
        a.handle(Event::Answer(ask_wf, Ok(Answer::TrackWaveforms(vec![(Uri::track("a"), wf)]))), 62.0);
        let merged = a.store.audio.get(&Uri::track("a")).unwrap();
        assert_eq!(merged.bpm, Some(120.));
        assert_eq!(merged.waveform.as_ref().unwrap().maxima(), (80.0, 40.0, 15.0));
        assert!(a.act(Action::Want(Query::TrackWaveforms(songs)), 63.0).is_empty());
    }

    #[test]
    fn owner_mix_toggle_is_optimistic_clears_sort_turns_off_shuffle_and_rolls_back_on_failure() {
        let mut a = app();
        let uri = Uri::playlist("own1");
        let q = Query::Playlist(uri.clone(), 0);
        a.act(Action::Want(q.clone()), 0.0);
        a.handle(
            Event::Answer(
                q.clone(),
                Ok(Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    revision: Some("rev1".into()),
                    total_count: 2,
                    items: vec![song(0), song(1)],
                    ..Default::default()
                }))),
            ),
            0.0,
        );
        a.player.playing =
            Some(Arc::new(crate::player::Playing { item: song(0).content, uid: "0".into(), kind: PlayingKind::Audio }));
        a.player.context = Some(crate::player::Context { uri: uri.clone(), name: "".into() });
        a.player.allowed.shuffle = true;
        a.act(Action::SetShuffle(Shuffle::On), 0.1);
        assert_eq!(a.player.shuffle.get(), Shuffle::On);
        a.act(Action::Music(crate::music::Setting::Sort(crate::music::Sort::Title)), 0.2);
        assert_eq!(a.music.by, crate::music::Sort::Title);

        let change = Change::SetPlaylistMix {
            playlist: uri.clone(),
            action: MixAction::OwnerToggle(true),
            revision: Some("rev1".into()),
        };
        let fx = a.act(Action::Do(change.clone()), 0.3);
        assert!(fx.contains(&Effect::Change(change.clone())));
        assert!(
            !fx.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))),
            "shuffle must wait for server acceptance (71860)"
        );
        assert_eq!(a.music.by, crate::music::Sort::Custom);
        assert!(a.store.playlists.view(&uri).ready().unwrap().info.mix.is_active());

        // Failure rolls back optimistic mix state, leaves shuffle ON, and shows an error toast.
        let err_fx = a.handle(Event::Changed(change.clone(), Err(Failure::Other)), 0.4);
        assert!(!err_fx.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));
        assert_eq!(a.player.shuffle.get(), Shuffle::On);
        assert!(!a.store.playlists.view(&uri).ready().unwrap().info.mix.is_active());
        assert!(a.toasts.shown().iter().any(|t| matches!(t.text, Message::Failed(Failure::Other))));

        // Server acceptance turns shuffle OFF when this playlist is the playing context.
        a.act(Action::Do(change.clone()), 0.5);
        let ok_fx = a.handle(Event::Changed(change, Ok(None)), 0.6);
        assert!(ok_fx.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));
        assert_eq!(a.player.shuffle.get(), Shuffle::Off);
    }

    #[test]
    fn mix_on_does_not_disable_shuffle_for_another_playing_playlist_or_automix() {
        let mut a = app();
        let edited = Uri::playlist("edited");
        let playing = Uri::playlist("playing");
        for uri in [&edited, &playing] {
            let q = Query::Playlist(uri.clone(), 0);
            a.act(Action::Want(q.clone()), 0.0);
            a.handle(
                Event::Answer(
                    q,
                    Ok(Answer::Playlist(Box::new(Playlist {
                        uri: uri.clone(),
                        total_count: 1,
                        items: vec![song(0)],
                        ..Default::default()
                    }))),
                ),
                0.0,
            );
        }
        a.player.playing =
            Some(Arc::new(crate::player::Playing { item: song(0).content, uid: "0".into(), kind: PlayingKind::Audio }));
        a.player.context = Some(crate::player::Context { uri: playing.clone(), name: "".into() });
        a.player.allowed.shuffle = true;
        a.act(Action::SetShuffle(Shuffle::On), 0.1);
        assert_eq!(a.player.shuffle.get(), Shuffle::On);

        // OwnerToggle(true) on a non-playing playlist must not touch the playing playlist's shuffle.
        let other =
            Change::SetPlaylistMix { playlist: edited.clone(), action: MixAction::OwnerToggle(true), revision: None };
        let fx1 = a.act(Action::Do(other.clone()), 0.2);
        let fx2 = a.handle(Event::Changed(other, Ok(None)), 0.3);
        assert!(!fx1.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));
        assert!(!fx2.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));
        assert_eq!(a.player.shuffle.get(), Shuffle::On);

        // AutoMix(true) even on the currently playing playlist must not disable shuffle (68984).
        let auto =
            Change::SetPlaylistMix { playlist: playing.clone(), action: MixAction::AutoMix(true), revision: None };
        let fx3 = a.act(Action::Do(auto.clone()), 0.4);
        let fx4 = a.handle(Event::Changed(auto, Ok(None)), 0.5);
        assert!(!fx3.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));
        assert!(!fx4.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));
        assert_eq!(a.player.shuffle.get(), Shuffle::On);
    }

    #[test]
    fn mix_sort_confirm_and_foreign_automix_and_duplicate_dialogs_work() {
        let mut a = app();
        let uri = Uri::playlist("mix-dlg");
        let q = Query::Playlist(uri.clone(), 0);
        a.act(Action::Want(q.clone()), 0.0);
        a.handle(
            Event::Answer(
                q.clone(),
                Ok(Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    revision: Some("r1".into()),
                    total_count: 1,
                    items: vec![song(0)],
                    ..Default::default()
                }))),
            ),
            0.0,
        );

        // Sort confirm dialog clears sort and dispatches OwnerToggle(true).
        a.act(Action::Music(crate::music::Setting::Sort(crate::music::Sort::Album)), 0.1);
        a.act(
            Action::ShowDialog(Some(Dialog::MixSortConfirm {
                playlist: uri.clone(),
                disables_video: false,
                changes_sort: true,
            })),
            0.2,
        );
        let fx = a.act(Action::Confirmed, 0.3);
        assert_eq!(a.music.by, crate::music::Sort::Custom);
        assert!(fx
            .iter()
            .any(|e| matches!(e, Effect::Change(Change::SetPlaylistMix { action: MixAction::OwnerToggle(true), .. }))));

        // Foreign AutoMix shows reorder snackbar on enable and disabled snackbar on disable.
        let other = Uri::playlist("other1");
        let q2 = Query::Playlist(other.clone(), 0);
        a.act(Action::Want(q2.clone()), 0.4);
        a.handle(
            Event::Answer(q2, Ok(Answer::Playlist(Box::new(Playlist { uri: other.clone(), ..Default::default() })))),
            0.4,
        );
        let on = Change::SetPlaylistMix { playlist: other.clone(), action: MixAction::AutoMix(true), revision: None };
        a.act(Action::Do(on.clone()), 0.5);
        a.handle(Event::Changed(on, Ok(None)), 0.6);
        assert!(a.toasts.shown().iter().any(|t| t.text == Message::MixAutoReordered));

        let off = Change::SetPlaylistMix { playlist: other.clone(), action: MixAction::AutoMix(false), revision: None };
        a.act(Action::Do(off.clone()), 0.7);
        a.handle(Event::Changed(off, Ok(None)), 0.8);
        assert!(a.toasts.shown().iter().any(|t| t.text == Message::MixAutoDisabled));

        // Duplicate dialog confirms -> starts DuplicateMixedPlaylist -> opens new playlist.
        a.act(
            Action::ShowDialog(Some(Dialog::MixDuplicate { playlist: other.clone(), item_uid: None, recipe: None })),
            1.0,
        );
        let fx = a.act(Action::Confirmed, 1.1);
        let dup_change = Change::DuplicateMixedPlaylist { playlist: other, item_uid: None, recipe: None };
        assert_eq!(fx, [Effect::Change(dup_change.clone())]);
        a.handle(Event::Changed(dup_change, Ok(Some(Uri::playlist("dup99")))), 1.2);
        assert_eq!(a.page().route, Route::Playlist("dup99".into()));
    }

    #[test]
    fn mix_shuffle_warning_and_unsupported_device_toast_are_one_shot() {
        let mut a = app();
        let uri = Uri::playlist("foreign-mix");
        let q = Query::Playlist(uri.clone(), 0);
        a.act(Action::Want(q.clone()), 0.0);
        a.handle(
            Event::Answer(
                q,
                Ok(Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    owner: gravify_model::PlaylistMember { username: "someone_else".into(), ..Default::default() },
                    mix: gravify_model::PlaylistMix { mixed: true, has_custom_transitions: true, ..Default::default() },
                    ..Default::default()
                }))),
            ),
            0.0,
        );
        a.player.playing =
            Some(Arc::new(crate::player::Playing { item: song(0).content, uid: "0".into(), kind: PlayingKind::Audio }));
        a.player.context = Some(crate::player::Context { uri: uri.clone(), name: "".into() });
        a.player.allowed.shuffle = true;
        a.act(Action::SetShuffle(Shuffle::On), 0.1);

        // First play from actionBar triggers MixShuffleConfirm.
        a.act(Action::Player(Command::PlayContext { uri: uri.clone(), start: None, shuffle: None }), 0.2);
        assert_eq!(a.dialog, Some(Dialog::MixShuffleConfirm { playlist: uri.clone() }));
        a.act(Action::ShowDialog(None), 0.3);

        // Repeating from actionBar does not show again.
        a.act(Action::Player(Command::PlayContext { uri: uri.clone(), start: None, shuffle: None }), 0.4);
        assert_eq!(a.dialog, None);

        // Confirming MixShuffleConfirm turns Shuffle off.
        a.act(
            Action::Player(Command::PlayContext {
                uri: uri.clone(),
                start: Some(crate::player::StartAt::Index(0)),
                shuffle: None,
            }),
            0.5,
        );
        assert_eq!(a.dialog, Some(Dialog::MixShuffleConfirm { playlist: uri.clone() }));
        let fx = a.act(Action::Confirmed, 0.6);
        assert!(fx.contains(&Effect::Player(Command::SetShuffle(Shuffle::Off))));

        // Playing a mixed playlist on a remote Connect device that supports playlist mixing does NOT warn.
        a.handle(
            Event::Devices(Arc::from([crate::Device {
                id: "desktop-2".into(),
                name: "Studio PC".into(),
                kind: "COMPUTER".into(),
                local: false,
                active: true,
                supports_playlist_mixing: true,
                ..Default::default()
            }])),
            0.65,
        );
        a.handle(
            Event::Player(Box::new(crate::Report {
                context: Some(crate::player::Context { uri: uri.clone(), name: "".into() }),
                is_playing: true,
                ..Default::default()
            })),
            0.68,
        );
        assert_eq!(a.toasts.shown().iter().filter(|t| t.text == Message::MixUnsupportedDevice).count(), 0);

        // Playing a mixed playlist on a remote Connect device without supports_playlist_mixing shows a one-shot toast.
        a.handle(
            Event::Devices(Arc::from([crate::Device {
                id: "speaker-1".into(),
                name: "Kitchen Speaker".into(),
                kind: "SPEAKER".into(),
                local: false,
                active: true,
                supports_playlist_mixing: false,
                ..Default::default()
            }])),
            0.7,
        );
        a.handle(
            Event::Player(Box::new(crate::Report {
                context: Some(crate::player::Context { uri: uri.clone(), name: "".into() }),
                is_playing: true,
                ..Default::default()
            })),
            0.8,
        );
        assert_eq!(a.toasts.shown().iter().filter(|t| t.text == Message::MixUnsupportedDevice).count(), 1);
        // Subsequent player updates for the same (playlist, device) do not duplicate the toast.
        a.handle(
            Event::Player(Box::new(crate::Report {
                context: Some(crate::player::Context { uri, name: "".into() }),
                is_playing: true,
                ..Default::default()
            })),
            0.9,
        );
        assert_eq!(a.toasts.shown().iter().filter(|t| t.text == Message::MixUnsupportedDevice).count(), 1);
    }

    /// The player has read the whole list by itself. What the page knows must not take transitions away from it.
    #[test]
    fn a_page_that_knows_less_leaves_the_running_mix_alone() {
        use gravify_model::{PlaylistItemMix, PlaylistLens, TransitionOverlap};
        let mut a = app();
        let uri = Uri::playlist("long-mix");
        let songs: Vec<_> = (0..102).map(|n| Uri::track(&format!("t{n}"))).collect();
        let row = |n: usize| {
            let mut row = song(n);
            let PlaylistItemContent::Track(t) = &mut row.content else { unreachable!() };
            (t.uri, t.name, t.duration_ms) = (songs[n].clone(), "A".into(), 200_000);
            row
        };
        let context = Some(crate::player::Context { uri: uri.clone(), name: "".into() });
        let playing = crate::Report { context, is_playing: true, ..Default::default() };
        a.handle(Event::Player(Box::new(playing)), 0.0);
        let page = Query::Playlist(uri.clone(), 0);
        a.act(Action::Want(page.clone()), 0.1);
        let items = (0..100).map(row).collect();
        let rows = Playlist { uri: uri.clone(), total_count: 102, items, ..Default::default() };
        a.handle(Event::Answer(page, Ok(Answer::Playlist(Box::new(rows)))), 0.2);
        assert!(a.store.playlists.view(&uri).ready().is_some());
        assert_eq!(a.playing_playlist_mix(), None, "the page says nothing about mixing");

        let saved = |n: usize| TransitionRecipe {
            overlap: Some(TransitionOverlap {
                duration_ms: 9_000,
                track_a_uri: songs[n].as_str().into(),
                track_b_uri: songs[n + 1].as_str().into(),
                item_speed_a: 1.0,
                item_speed_b: 1.0,
                ..Default::default()
            }),
            is_overlap_override: true,
            ..Default::default()
        };
        let items = (0..102)
            .map(|n| {
                let transition = (n == 100).then(|| saved(n));
                (
                    Some(song(n).uid),
                    Some(songs[n].clone()),
                    PlaylistItemMix { decorated: true, transition, ..Default::default() },
                )
            })
            .collect();
        let lens = PlaylistLens { mix: PlaylistMix { mixed: true, ..Default::default() }, items };
        a.act(Action::Want(Query::Mix(uri.clone())), 0.3);
        a.handle(Event::Answer(Query::Mix(uri.clone()), Ok(Answer::Mix(Box::new(lens)))), 0.4);
        let (_, mixed, map) = a.playing_playlist_mix().unwrap();
        assert!(mixed);
        assert_eq!(map.get(&(songs[100].clone(), songs[101].clone())), Some(&saved(100)), "a row nobody scrolled to");
        // Of the pairs that nobody has set only the one that comes next is worked out: see `mix_next`.
        assert_eq!(map.len(), 1);
    }

    /// A song whose waveform is known but whose tempo is not was asked for again in every frame.
    #[test]
    fn a_song_without_a_tempo_is_not_asked_for_again_and_again() {
        let mut a = app();
        let songs: Arc<[Uri]> = [Uri::track("a")].into();
        let (tempo, waves) = (Query::TrackAudio(songs.clone()), Query::TrackWaveforms(songs));
        a.act(Action::Want(tempo.clone()), 0.0);
        a.act(Action::Want(waves.clone()), 0.0);
        a.handle(Event::Answer(tempo.clone(), Ok(Answer::TrackAudio(vec![]))), 1.0);
        let wave = gravify_model::ThreeBandWaveform { lows: vec![1], ..Default::default() };
        a.handle(Event::Answer(waves.clone(), Ok(Answer::TrackWaveforms(vec![(Uri::track("a"), wave)]))), 1.0);
        assert!(!a.store.audio.misses(&Uri::track("a")));
        assert!(a.act(Action::Want(tempo.clone()), 2.0).is_empty());
        // The connection is back: what failed may be asked for once more, what is there is not.
        a.store.retry();
        assert_eq!(a.act(Action::Want(tempo.clone()), 3.0), [Effect::Fetch(tempo)]);
        assert!(a.act(Action::Want(waves), 3.0).is_empty());
    }

    /// The menu of a list that was not opened offers the way back after a press, not the same thing again.
    #[test]
    fn the_mixing_of_an_unopened_list_changes_at_once_and_comes_back_after_a_failure() {
        let mut a = app();
        let list = Uri::playlist("closed");
        a.act(Action::Want(Query::Mix(list.clone())), 0.0);
        let mix = PlaylistMix { mixed: true, ..Default::default() };
        let lens = gravify_model::PlaylistLens { mix, items: vec![] };
        a.handle(Event::Answer(Query::Mix(list.clone()), Ok(Answer::Mix(Box::new(lens)))), 0.1);
        let leave = Change::SetPlaylistMix { playlist: list.clone(), action: MixAction::OptOut(true), revision: None };
        a.act(Action::Do(leave.clone()), 0.2);
        assert!(!a.store.mixing(&list).unwrap().is_active());
        a.handle(Event::Changed(leave, Err(Failure::Other)), 0.3);
        assert!(a.store.mixing(&list).unwrap().is_active());
    }

    /// One failed request left the columns empty until the connection was lost and found again.
    #[test]
    fn a_failed_question_for_tempo_or_waveform_is_asked_again_later() {
        let songs: Arc<[Uri]> = [Uri::track("a")].into();
        for ask in [Query::TrackAudio(songs.clone()), Query::TrackWaveforms(songs)] {
            let mut a = app();
            assert_eq!(a.act(Action::Want(ask.clone()), 0.0), [Effect::Fetch(ask.clone())]);
            let mut now = 1.0;
            for wait in [2.0, 4.0, 8.0, 16.0, 32.0] {
                assert!(a.handle(Event::Answer(ask.clone(), Err(Failure::Other)), now).is_empty());
                assert!(a.act(Action::Want(ask.clone()), now + wait - 0.1).is_empty(), "not at once");
                assert_eq!(a.next_change(now), Some(now + wait));
                now += wait;
                // Without anybody asking, because nothing may be drawn in the meantime.
                assert_eq!(a.act(Action::Want(Query::Account), now).last(), Some(&Effect::Fetch(ask.clone())));
            }
            a.handle(Event::Answer(ask.clone(), Err(Failure::Other)), now);
            assert!(a.act(Action::Want(ask.clone()), now + 1e4).is_empty(), "no loop against a server that refuses");
            a.store.retry();
            assert_eq!(a.act(Action::Want(ask.clone()), now + 1e4), [Effect::Fetch(ask)]);
        }
    }

    #[test]
    fn playing_playlist_mix_reflects_live_toggle_and_saved_transition() {
        use gravify_model::{TransitionOverlap, TransitionPreset, TransitionPresetData};
        let mut a = app();
        let uri = Uri::playlist("playing-mix");
        let q = Query::Playlist(uri.clone(), 0);
        let mut s0 = song(0);
        let mut s1 = song(1);
        if let PlaylistItemContent::Track(t) = &mut s0.content {
            t.uri = Uri::track("t0");
            t.name = "A".into();
            t.duration_ms = 200_000;
        }
        if let PlaylistItemContent::Track(t) = &mut s1.content {
            t.uri = Uri::track("t1");
            t.name = "B".into();
            t.duration_ms = 200_000;
        }
        a.act(Action::Want(q.clone()), 0.0);
        a.handle(
            Event::Answer(
                q,
                Ok(Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    total_count: 2,
                    items: vec![s0, s1],
                    ..Default::default()
                }))),
            ),
            0.0,
        );
        a.handle(
            Event::Player(Box::new(crate::Report {
                context: Some(crate::player::Context { uri: uri.clone(), name: "".into() }),
                is_playing: true,
                ..Default::default()
            })),
            0.1,
        );
        assert_eq!(a.playing_playlist_mix(), None, "nobody has said yet whether it is mixed");

        let rev_before = a.mix_changes;
        a.act(
            Action::Do(Change::SetPlaylistMix {
                playlist: uri.clone(),
                action: MixAction::OwnerToggle(true),
                revision: None,
            }),
            0.2,
        );
        assert!(a.mix_changes > rev_before);
        assert_eq!(a.playing_playlist_mix().map(|(_, m, _)| m), Some(true));

        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 170_000,
                start_b_ms: 4_000,
                duration_ms: 12_000,
                track_a_uri: Uri::track("t0").as_str().into(),
                track_b_uri: Uri::track("t1").as_str().into(),
                ..Default::default()
            }),
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleFade, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        let rev_before = a.mix_changes;
        a.act(
            Action::Do(Change::SetTransition {
                playlist: uri.clone(),
                item_uid: "0".into(),
                song: Uri::track("t0"),
                revision: None,
                recipe: Some(Box::new(recipe.clone())),
                previous: None,
            }),
            0.3,
        );
        assert!(a.mix_changes > rev_before);
        let (_, mixed, map) = a.playing_playlist_mix().unwrap();
        assert!(mixed);
        assert_eq!(map.get(&(Uri::track("t0"), Uri::track("t1"))), Some(&recipe));

        // Turning mix off notifies the playing playlist without needing a reload.
        let rev_before = a.mix_changes;
        a.act(
            Action::Do(Change::SetPlaylistMix {
                playlist: uri.clone(),
                action: MixAction::OwnerToggle(false),
                revision: None,
            }),
            0.4,
        );
        assert!(a.mix_changes > rev_before);
        let (_, mixed, map) = a.playing_playlist_mix().unwrap();
        assert!(!mixed);
        assert!(map.is_empty());
    }

    #[test]
    fn marking_an_audiobook_finished_is_optimistic_and_rolls_back_on_error() {
        let mut a = App::new(1440, &SavedPanels::default());
        a.handle(Event::SignedIn, 0.0);
        let book = Uri::audiobook("book1");
        let details_query = Query::BookDetails(book.clone());
        a.act(Action::Want(details_query.clone()), 0.1);
        a.handle(Event::Answer(details_query.clone(), Ok(Answer::BookDetails(Box::default()))), 0.1);

        let mark = Change::Played { episode: book.clone(), to: true };
        let fx = a.act(Action::Do(mark.clone()), 0.2);
        assert!(fx.contains(&Effect::Change(mark.clone())));
        assert_eq!(a.store.played.get(&book), Some(true));

        // Refusal undoes the optimistic state and shows the failure toast.
        a.handle(Event::Changed(mark.clone(), Err(Failure::Other)), 0.3);
        assert_eq!(a.store.played.get(&book), None);
        assert!(a.toasts.shown().iter().any(|t| t.text == Message::Failed(Failure::Other)));

        // Success settles played state and outdates cached book details so fresh server state loads.
        a.act(Action::Do(mark.clone()), 0.4);
        a.handle(Event::Changed(mark, Ok(None)), 0.5);
        assert_eq!(a.store.played.get(&book), Some(true));
        let refetch = a.act(Action::Want(details_query.clone()), 0.6);
        assert!(refetch.contains(&Effect::Fetch(details_query)));
    }

    #[test]
    fn saving_track_or_album_outdates_artist_saved_cache() {
        let mut a = App::new(1440, &SavedPanels::default());
        a.handle(Event::SignedIn, 0.0);
        let artist = Uri::artist("art1");
        let query = Query::ArtistSaved(artist);
        assert!(a.act(Action::Want(query.clone()), 0.1).contains(&Effect::Fetch(query.clone())));
        a.handle(
            Event::Answer(
                query.clone(),
                Ok(Answer::ArtistSaved(Box::new(gravify_model::ArtistSaved {
                    tracks: [Uri::track("t1")].into(),
                    releases: Vec::new(),
                }))),
            ),
            0.2,
        );
        assert!(a.act(Action::Want(query.clone()), 0.3).is_empty());

        // The page that lists the songs asks for them again when there are others.
        let songs = Query::ArtistSavedSongs(Uri::artist("art1"), [Uri::track("t1")].into());
        assert_eq!(a.act(Action::Want(songs.clone()), 0.3), [Effect::Fetch(songs.clone())]);
        let page = gravify_model::Page { items: vec![gravify_model::Track::default()], ..Default::default() };
        a.handle(Event::Answer(songs.clone(), Ok(Answer::Tracks(page))), 0.3);
        assert!(a.act(Action::Want(songs.clone()), 0.35).is_empty());

        let save = Change::Save { uris: Arc::from([Uri::album("alb1")]), to: true };
        a.act(Action::Do(save.clone()), 0.4);
        a.handle(Event::Changed(save, Ok(None)), 0.5);
        assert!(a.act(Action::Want(query.clone()), 0.6).contains(&Effect::Fetch(query.clone())));
        a.handle(Event::Answer(query.clone(), Ok(Answer::ArtistSaved(Default::default()))), 0.7);
        assert_eq!(a.act(Action::Want(songs.clone()), 0.8), [Effect::Fetch(songs)]);

        // What another device saves counts too.
        assert!(a.handle(Event::LibraryChanged, 1.0).contains(&Effect::LibraryNews));
        assert!(a.act(Action::Want(query.clone()), 1.1).contains(&Effect::Fetch(query)));
    }

    /// Songs go by and their events arrive while nothing is drawn.
    #[test]
    fn a_window_that_was_minimized_for_long_comes_back_with_what_it_showed() {
        let mut a = app();
        let list = Uri::playlist("p1");
        let page = Query::Playlist(list.clone(), 0);
        let (library, other) = (Query::Library(Default::default(), 0), Query::Lyrics(Uri::track("old")));
        let answers = [
            (&other, Answer::Lyrics(Default::default())),
            (&library, Answer::Library(Default::default())),
            (&page, Answer::Playlist(Default::default())),
        ];
        for (n, (query, answer)) in answers.into_iter().enumerate() {
            let now = n as f64;
            a.act(Action::Want(query.clone()), now);
            a.handle(Event::Answer(query.clone(), Ok(answer)), now);
        }
        let shows = |a: &App| {
            (
                a.store.library.view(&Default::default()).ready().is_some(),
                a.store.playlists.view(&list).ready().is_some(),
                a.store.lyrics.view(&Uri::track("old")).ready().is_some(),
            )
        };
        a.act(Action::Want(library), 10.);
        a.act(Action::Want(page), 10.);
        a.drew(10.);
        assert_eq!(shows(&a), (true, true, true));
        for minutes in 1..600 {
            a.handle(Event::Online(true), 10. + 60. * f64::from(minutes));
        }
        assert_eq!(shows(&a), (true, true, false));
        // The window is back and shows something else.
        a.drew(36_100.);
        a.handle(Event::Online(true), 36_200.);
        assert_eq!(shows(&a), (false, false, false));
    }

    #[test]
    fn the_kinds_of_saved_albums_come_after_the_library() {
        use gravify_model::{LibraryItem, LibraryItemKind, LibraryPage, ReleaseKind};
        let mut a = app();
        let query = Query::Library(Default::default(), 0);
        let page = || LibraryPage {
            items: ["one", "two"]
                .map(|id| LibraryItem { uri: Uri::album(id), kind: LibraryItemKind::Album, ..Default::default() })
                .into(),
            total_count: 2,
            ..Default::default()
        };
        a.act(Action::Want(query.clone()), 0.0);
        let effects = a.handle(Event::Answer(query.clone(), Ok(Answer::Library(page()))), 0.1);
        let ask = Query::ReleaseKinds([Uri::album("one"), Uri::album("two")].into());
        assert!(effects.contains(&Effect::Fetch(ask.clone())));
        let kinds = |a: &App| {
            let list = a.store.library.view(&Default::default()).ready().unwrap();
            list.rows.loaded().map(|(_, item)| item.release_kind).collect::<Vec<_>>()
        };
        assert_eq!(kinds(&a), [None, None]);
        a.handle(Event::Answer(ask, Ok(Answer::ReleaseKinds([(Uri::album("one"), ReleaseKind::Ep)].into()))), 0.2);
        assert_eq!(kinds(&a), [Some(ReleaseKind::Ep), None]);

        // They are known from then on, and nobody asks again.
        a.handle(Event::LibraryChanged, 1.0);
        a.act(Action::Want(query.clone()), 1.1);
        let effects = a.handle(Event::Answer(query, Ok(Answer::Library(page()))), 1.2);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Fetch(Query::ReleaseKinds(_)))));
        assert_eq!(kinds(&a), [Some(ReleaseKind::Ep), None]);
    }

    #[test]
    fn a_library_in_trouble_shows_nothing_that_was_deleted_here_or_belongs_to_another_account() {
        use gravify_model::{LibraryItem, LibraryItemKind, LibraryPage};
        let mut a = app();
        let query = Query::Library(Default::default(), 0);
        let page = |names: &[&str]| {
            let row = |(i, name): (usize, &&str)| LibraryItem {
                uri: Uri::playlist(&i.to_string()),
                kind: LibraryItemKind::Playlist,
                name: (*name).into(),
                incomplete: name.is_empty(),
                ..Default::default()
            };
            let items: Vec<_> = names.iter().enumerate().map(row).collect();
            Ok(Answer::Library(LibraryPage { total_count: items.len() as u64, items, ..Default::default() }))
        };
        let names = |a: &App| {
            let list = a.store.library.view(&Default::default()).ready();
            list.map(|l| l.rows.loaded().map(|(_, item)| item.name.to_string()).collect::<Vec<_>>())
        };
        a.act(Action::Want(query.clone()), 0.);
        a.handle(Event::Answer(query.clone(), page(&["Rain", "Sun", "Fog"])), 0.);
        for (change, left) in [
            (Change::DeletePlaylist(Uri::playlist("1")), ["Rain", "Fog"].as_slice()),
            (Change::Save { uris: [Uri::playlist("2")].into(), to: false }, ["Rain"].as_slice()),
        ] {
            a.handle(Event::Changed(change, Ok(None)), 1.);
            a.act(Action::Want(query.clone()), 1.);
            // The server is behind and still has it.
            a.handle(Event::Answer(query.clone(), page(&["", "", ""])), 1.);
            assert_eq!(names(&a).unwrap(), left);
        }
        a.handle(Event::SignedOut, 2.);
        a.handle(Event::SignedIn, 3.);
        a.act(Action::Want(query.clone()), 3.);
        a.handle(Event::Answer(query, page(&["", "", ""])), 3.);
        assert_eq!(names(&a), None);
    }

    #[test]
    fn an_ep_from_the_last_start_does_not_turn_into_an_album_for_a_moment() {
        use gravify_model::{LibraryItem, LibraryItemKind, LibraryPage, ReleaseKind};
        let mut a = app();
        let query = Query::Library(Default::default(), 0);
        let page = |release_kind| {
            let kind = LibraryItemKind::Album;
            let items = vec![LibraryItem { uri: Uri::album("one"), kind, release_kind, ..Default::default() }];
            LibraryPage { items, total_count: 1, ..Default::default() }
        };
        a.handle(Event::Seed(query.clone(), Answer::Library(page(Some(ReleaseKind::Ep)))), 0.0);
        a.act(Action::Want(query.clone()), 0.1);
        a.handle(Event::Answer(query, Ok(Answer::Library(page(None)))), 0.2);
        let list = a.store.library.view(&Default::default()).ready().unwrap();
        assert_eq!(list.rows.get(0).unwrap().release_kind, Some(ReleaseKind::Ep));
    }
}
