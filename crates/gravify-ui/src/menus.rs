//! Contents and ordering of desktop menus. See docs/spec/context-menus.md.
mod navigation;
#[cfg(test)]
mod tests;
pub(crate) use navigation::Navigation;
pub(crate) mod destinations;

use crate::icons::Icon;
use crate::widgets::{Entry, Open};
use crate::words::{count, put, t};
use crate::View;
use gravify_model::key_tempo::KeyTempoStore;
use gravify_model::{ArtistRef, LibraryItem, Uri, UriKind};
use gravify_state::dialogs::{SleepTimer, TimerOptions};
use gravify_state::music::{editable, owns};
use gravify_state::{key_tempo, Action, App, BarButton, BuiltIn, Change, Command, Dialog, Query};
use rust_glass::prelude::*;
use std::sync::Arc;

/// Optional flags come from the caller's permissions. Unknown permissions never grant write access.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subject {
    pub uris: Arc<[Uri]>,
    pub name: String,
    pub context: Option<Uri>,
    pub uids: Arc<[Arc<str>]>,
    pub artists: Arc<[ArtistRef]>,
    pub album: Option<Uri>,
    pub player: bool,
    pub queue: bool,
    pub autoplay: bool,
    pub suggestion: bool,
    pub library: bool,
    /// The sidebar needs the original type and pin when the drop stays in the library.
    pub library_item: Option<Arc<LibraryItem>>,
    /// The caller knows that it is inside a folder of the library.
    pub in_folder: bool,
    pub pinned: Option<bool>,
    pub owned: bool,
    pub can_delete: bool,
    pub can_remove: bool,
    pub private: Option<bool>,
    pub unviewable: bool,
    pub empty: bool,
    pub has_audiobooks: bool,
    pub hidden: Option<bool>,
    pub excluded: Option<bool>,
    pub blocked: Option<bool>,
    pub played: Option<bool>,
    pub prerelease: bool,
    /// An event that is still to come, on its own page, and its first artist.
    pub event: Option<Option<Uri>>,
}

/// Carries music by the pointer once a held press has moved. Every drop target reads this one payload.
pub fn drag(ui: &mut Ui, r: &Response, what: impl FnOnce() -> Subject) {
    let input = &ui.ctx.input;
    let moved = input.pointer.is_some_and(|p| (p - input.press_origin).length() > 5.0);
    if r.held && moved && ui.ctx.dragged_id().is_none() {
        let grab = input.press_origin - r.rect.min;
        ui.ctx.start_drag(r.id, Box::new(what()), grab, r.rect.size());
    }
}

impl Subject {
    pub fn one(uri: &Uri, name: &str, context: Option<&Uri>) -> Self {
        Self { uris: [uri.clone()].into(), name: name.into(), context: context.cloned(), ..Self::default() }
    }
    pub fn library(item: &LibraryItem) -> Self {
        Self {
            library: true,
            in_folder: item.folder_depth > 0,
            pinned: Some(item.pinned),
            empty: item.count == Some(0),
            ..Self::one(&item.uri, &item.name, None)
        }
    }
    pub fn queued(uri: &Uri, name: &str, uid: Arc<str>) -> Self {
        Self { queue: true, uids: [uid].into(), ..Self::one(uri, name, None) }
    }
}

fn item(label: &'static str, icon: Icon, action: Action) -> Entry {
    Entry::Item { label: t(label).into(), icon: Some(icon), enabled: true, action }
}

/// A row without artwork. Layout V2 gives icons to a fixed set of actions only.
fn plain(label: &'static str, action: Action) -> Entry {
    Entry::Item { label: t(label).into(), icon: None, enabled: true, action }
}

fn available(mut entry: Entry, enabled: bool) -> Entry {
    if let Entry::Item { enabled: e, .. } = &mut entry {
        *e = enabled;
    }
    entry
}

/// For what cannot be done right now, because its state is not known yet or there is nothing to do it with.
fn missing(label: &'static str, icon: Option<Icon>) -> Entry {
    Entry::Item { label: t(label).into(), icon, enabled: false, action: Action::ShowDialog(None) }
}

fn sub(label: &'static str, icon: impl Into<Option<Icon>>, entries: Vec<Entry>) -> Entry {
    Entry::Sub { label: t(label).into(), icon: icon.into(), entries }
}

/// The address comes from the account. Without one there is nothing to open.
fn report(url: Option<String>) -> Entry {
    Entry::External { label: t("Report").into(), url }
}

fn radio(label: &'static str, seed: &Uri) -> Entry {
    plain(label, Action::Radio(seed.clone()))
}

/// Takes songs out of a list. A single one goes at once, more than one only after a question, because nothing brings
/// them back.
pub fn removing(change: Change) -> Action {
    match &change {
        Change::RemoveFromPlaylist { uids: songs, .. } if songs.len() > 1 => dialog(Dialog::Confirm(change)),
        Change::Save { uris: songs, to: false } if songs.len() > 1 => dialog(Dialog::Confirm(change)),
        _ => Action::Do(change),
    }
}

fn dialog(d: Dialog) -> Action {
    Action::ShowDialog(Some(d))
}

fn divider(out: &mut Vec<Entry>) {
    if !matches!(out.last(), None | Some(Entry::Line)) {
        out.push(Entry::Line);
    }
}

pub fn link(uri: &Uri) -> String {
    let id: String = uri
        .id()
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let kind = if is_concert(uri) { "concert" } else { uri.kind().as_str() };
    format!("https://open.spotify.com/{kind}/{id}")
}

pub(crate) fn is_concert(uri: &Uri) -> bool {
    uri.as_str().starts_with("spotify:concert:")
}

pub(crate) fn copy_label(kind: UriKind) -> &'static str {
    t(match kind {
        UriKind::Track => "Copy link to Song",
        UriKind::Episode => "Copy link to Episode",
        UriKind::Album => "Copy link to Album",
        UriKind::Artist => "Copy link to artist",
        UriKind::Playlist => "Copy link to playlist",
        UriKind::Show => "Copy link to Podcast",
        UriKind::Audiobook => "Copy link to Audiobook",
        UriKind::Author => "Copy link to author",
        UriKind::User => "Copy link to profile",
        _ => "Copy Link",
    })
}

pub fn copy(uri: &Uri, alt: bool) -> Entry {
    let label = match alt {
        true => "Copy Spotify URI",
        false if is_concert(uri) => t("Copy link to Concert"),
        false => copy_label(uri.kind()),
    };
    plain(label, Action::Copy { text: if alt { uri.as_str().into() } else { link(uri) }, is_link: !alt })
}

fn share(uri: &Uri) -> Entry {
    let mut rows = vec![Entry::Link(uri.clone())];
    let embed = match uri.kind() {
        UriKind::Track => Some("Embed track"),
        UriKind::Album => Some("Embed album"),
        UriKind::Artist => Some("Embed artist"),
        UriKind::Playlist => Some("Embed playlist"),
        UriKind::Show => Some("Embed show"),
        UriKind::Episode => Some("Embed episode"),
        UriKind::Audiobook => Some("Embed audiobook"),
        _ => None,
    };
    if let Some(label) = embed {
        rows.push(plain(label, dialog(Dialog::Embed(uri.clone()))));
    }
    sub("Share", Icon::Share, rows)
}

pub fn sleep_timer(options: TimerOptions, kind: UriKind) -> Vec<Entry> {
    let mut items = Vec::new();
    let timer = |value| Action::Do(Change::Timer(value));
    for m in [5, 10, 15, 30, 45, 60] {
        items.push(Entry::Item {
            label: if m == 60 { t("1 hour").into() } else { count("{0} minute", "{0} minutes", m) },
            icon: None,
            enabled: options.duration,
            action: timer(SleepTimer::Minutes(m as u8)),
        });
    }
    let end = match kind {
        UriKind::Episode => "End of episode",
        UriKind::Chapter => "End of chapter",
        _ => "End of track",
    };
    items.push(Entry::Item {
        label: t(end).into(),
        icon: None,
        enabled: options.end,
        action: timer(SleepTimer::EndOfItem),
    });
    if options.active {
        items.push(Entry::Item {
            label: t("Turn off timer").into(),
            icon: None,
            enabled: options.clear,
            action: timer(SleepTimer::Off),
        });
    }
    items
}

/// Whether the signed-in account passes `may` for a loaded playlist: `music::owns` or `music::editable`.
pub(crate) fn may(app: &App, playlist: &Uri, may: fn(&gravify_model::Playlist, &str) -> bool) -> bool {
    let account = app.store.account.view(&()).ready();
    account.zip(app.store.playlists.view(playlist).ready()).is_some_and(|(a, p)| may(&p.info, &a.username))
}

/// Whose playlist it is, as far as anybody knows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Whose {
    Own,
    /// The owner has the name of the account. Others can have it too, so nothing can be changed yet.
    OwnByName,
    /// Nobody said it, or somebody with another name has it.
    Unknown,
    Foreign,
}

impl Whose {
    fn of(app: &App, s: &Subject, playlist: &Uri) -> Self {
        if s.owned {
            return Self::Own;
        }
        let Some(me) = app.store.account.view(&()).ready() else { return Self::Unknown };
        let sure = |own| if own { Self::Own } else { Self::Foreign };
        if let Some(page) = app.store.playlists.view(playlist).ready() {
            return sure(owns(&page.info, &me.username));
        }
        let owners = app.store.known(playlist).map(|k| k.owners).unwrap_or_default();
        if let Some((username, _)) = owners.iter().find(|(username, _)| !username.is_empty()) {
            return sure(*username == me.username);
        }
        let mine = |name: &str| !name.is_empty() && name == &*me.display_name;
        if owners.iter().any(|(_, name)| mine(name)) {
            Self::OwnByName
        } else {
            Self::Unknown
        }
    }

    /// The menu has the rows of an own playlist.
    fn looks_own(self) -> bool {
        matches!(self, Self::Own | Self::OwnByName)
    }
}

fn pin(out: &mut Vec<Entry>, s: &Subject, u: &Uri) {
    if let Some(on) = s.pinned {
        // Whole sentences: the ending of the word depends on it in some languages.
        let (pin, unpin) = match u.kind() {
            UriKind::Show => ("Pin show", "Unpin show"),
            UriKind::Playlist => ("Pin playlist", "Unpin playlist"),
            UriKind::Folder => ("Pin folder", "Unpin folder"),
            UriKind::Album => ("Pin album", "Unpin album"),
            UriKind::Artist => ("Pin artist", "Unpin artist"),
            UriKind::Author => ("Pin author", "Unpin author"),
            UriKind::Audiobook => ("Pin audiobook", "Unpin audiobook"),
            _ if is_concert(u) => ("Pin event", "Unpin event"),
            _ => return,
        };
        out.push(Entry::Item {
            label: t(if on { unpin } else { pin }).into(),
            icon: Some(Icon::Pin),
            enabled: true,
            action: Action::Do(Change::Pin { uri: u.clone(), to: !on }),
        });
    }
}

fn taste_entry(on: Option<bool>, u: &Uri) -> Entry {
    match on {
        Some(on) => plain(
            if on { "Include in your taste profile" } else { "Exclude from your taste profile" },
            Action::Do(Change::Exclude { uri: u.clone(), to: !on }),
        ),
        None => missing("Exclude from your taste profile", None),
    }
}

/// The row that turns the mixing of a playlist on or off, and the playlist.
fn mixing_row(entries: &mut [Entry]) -> Option<(Uri, &mut Entry)> {
    entries.iter_mut().find_map(|entry| match entry {
        Entry::Item { action: Action::Do(Change::SetPlaylistMix { playlist, .. }), .. } => {
            Some((playlist.clone(), entry))
        }
        _ => None,
    })
}

/// The row that reports a playlist, if there is one.
fn report_row(entries: &mut [Entry]) -> Option<&mut Entry> {
    entries.iter_mut().find(|entry| matches!(entry, Entry::External { label, .. } if *label == t("Report")))
}

/// The row about the taste profile, while it is not known what to offer there.
fn taste_row(entries: &mut [Entry]) -> Option<&mut Entry> {
    entries.iter_mut().find(|entry| {
        matches!(entry, Entry::Item { label, enabled: false, .. } if *label == t("Exclude from your taste profile"))
    })
}

/// An open menu of which some rows are gray until somebody says more about it. A playlist from the library or a shelf may
/// not have been opened yet.
pub(crate) struct Waits {
    about: Subject,
    since: f64,
    mixing: bool,
    report: bool,
    taste: bool,
    /// It is not certain whose playlist it is.
    whose: Option<Whose>,
}

impl Waits {
    pub fn new(app: &App, about: Subject, entries: &mut [Entry], since: f64) -> Option<Self> {
        let [uri] = &about.uris[..] else { return None };
        let mixing = mixing_row(entries).is_some() && app.store.mixing(uri).is_none();
        let unread = uri.kind() == UriKind::Playlist && app.online && app.store.playlists.view(uri).ready().is_none();
        let report = unread && report_row(entries).is_some();
        let whose = (uri.kind() == UriKind::Playlist && app.online && !about.unviewable)
            .then(|| Whose::of(app, &about, uri))
            .filter(|whose| matches!(whose, Whose::OwnByName | Whose::Unknown));
        let taste = app.online && taste_row(entries).is_some();
        (mixing || report || taste || whose.is_some()).then_some(Self { about, since, mixing, report, taste, whose })
    }

    /// Asked in every frame: the store sends nothing twice, and after a failure not before its time.
    pub fn asks(&self) -> impl Iterator<Item = Action> {
        let playlist = &self.about.uris[0];
        let mixing = self.mixing.then(|| Query::Mix(playlist.clone()));
        let page = (self.report || self.whose.is_some()).then(|| Query::Playlist(playlist.clone(), 0));
        let account = self.whose.map(|_| Query::Account);
        let taste = self.taste.then_some(Query::Taste);
        mixing.into_iter().chain(page).chain(account).chain(taste).map(Action::Want)
    }

    /// Only the rows that wait change, and they stay where they are: whoever opened the menu may have changed others.
    /// With the rows of an own playlist in place of those of another one the whole menu is made again. Gives back what it
    /// still waits for, and in that case the rows from before.
    fn over(mut self, v: &View, open: &mut Open) -> (Option<Self>, Option<Vec<Entry>>) {
        let app = v.app;
        if self.since != open.since {
            return (None, None);
        }
        let playlist = &self.about.uris[0];
        if let Some(before) = self.whose {
            let whose = Whose::of(app, &self.about, playlist);
            if matches!(whose, Whose::Own | Whose::Foreign) {
                self.whose = None;
                if whose.looks_own() || before.looks_own() {
                    let mut fresh = entries(app, &self.about);
                    crate::extensions::menu(v, &self.about, &mut fresh);
                    let since = self.since;
                    let waits = Self::new(app, self.about, &mut fresh, since);
                    return (waits, Some(std::mem::replace(&mut open.entries, fresh)));
                }
            }
        }
        let mixing = self.mixing && app.store.mixing(playlist).is_some();
        let report = self.report && app.store.playlists.view(playlist).ready().is_some();
        let taste = self.taste && app.no_taste(playlist).is_some();
        if mixing || report || taste {
            let mut fresh = entries(app, &self.about);
            let rows = &mut open.entries;
            if let (true, Some((_, row)), Some((_, new))) = (mixing, mixing_row(rows), mixing_row(&mut fresh)) {
                *row = new.clone();
            }
            if let (true, Some(row), Some(new)) = (report, report_row(rows), report_row(&mut fresh)) {
                *row = new.clone();
            }
            if let (true, Some(row), Some(on)) = (taste, taste_row(rows), app.no_taste(playlist)) {
                *row = taste_entry(Some(on), playlist);
            }
            self.mixing &= !mixing;
            self.report &= !report;
            self.taste &= !taste;
        }
        let waits = self.mixing || self.report || self.taste || self.whose.is_some();
        (waits.then_some(self), None)
    }
}

/// The menu of an event. It cannot be saved here, only with the button on its page.
fn concert(s: &Subject, u: &Uri) -> Vec<Entry> {
    let mut out = Vec::new();
    pin(&mut out, s, u);
    out.push(share(u));
    if let Some(artist) = &s.event {
        use gravify_state::concerts::Change::Hide;
        let hide = |artist| Action::Do(Change::Concerts(Hide { concert: u.clone(), artist, to: true }));
        out.push(item("Not interested in this event", Icon::MinusCircle, hide(None)));
        if artist.is_some() {
            out.push(item("Not interested in this artist", Icon::Ban, hide(artist.clone())));
        }
    }
    out
}

pub fn entries(app: &App, s: &Subject) -> Vec<Entry> {
    use UriKind::*;
    let Some(u) = s.uris.first() else { return vec![] };
    if is_concert(u) && s.uris.len() == 1 {
        return concert(s, u);
    }
    let mut out = Vec::new();
    let many = s.uris.len() > 1;
    // The page of an album or artist brings its own answer.
    let known = |u: &Uri| {
        app.store.saved.get(u).or_else(|| match u.kind() {
            Album => app.store.albums.view(u).ready()?.info.saved,
            Artist => app.store.artists.view(u).ready()?.saved,
            _ => Some(s.context.as_ref()?.is_liked_songs()),
        })
    };
    let saved = s.library || s.uris.iter().all(|u| known(u) == Some(true));
    let save = |to| {
        let change = Change::Save { uris: s.uris.clone(), to };
        if !to && s.library {
            dialog(Dialog::Confirm(change))
        } else {
            removing(change)
        }
    };
    let library = || {
        if saved {
            item("Remove from Your Library", Icon::CheckCircle, save(false))
        } else {
            item("Add to Your Library", Icon::PlusCircle, save(true))
        }
    };
    let follow = || {
        if saved {
            item("Unfollow", Icon::CheckCircle, save(false))
        } else {
            item("Follow", Icon::PlusCircle, save(true))
        }
    };
    let queue = || {
        available(item("Add to queue", Icon::AddToQueue, Action::Player(Command::AddToQueue(s.uris.clone()))), !s.empty)
    };
    let folder = |label| {
        sub(label, None, vec![Entry::Destinations { items: s.uris.clone(), moving: true, nested: s.in_folder }])
    };
    let move_to = || folder("Move to folder");
    let add = |empty| {
        let (label, icon) =
            if u.kind() == Playlist { ("Add to other playlist", None) } else { ("Add to playlist", Some(Icon::Plus)) };
        let action = Entry::Destinations { items: s.uris.clone(), moving: false, nested: false };
        if empty {
            missing(label, icon)
        } else {
            sub(label, icon, vec![action])
        }
    };
    // A page never offers to open itself.
    let elsewhere = |to: &Uri| gravify_state::Route::of(to).is_none_or(|r| r != app.page().route);
    let ids = !s.autoplay && s.uids.len() == s.uris.len() && s.uids.iter().all(|id| !id.is_empty());
    let remove = || {
        s.context
            .as_ref()
            .filter(|p| ids && !s.queue && p.kind() == Playlist && (s.can_remove || may(app, p, editable)))
            .map(|p| {
                plain(
                    "Remove from this playlist",
                    removing(Change::RemoveFromPlaylist { playlist: p.clone(), uids: s.uids.clone() }),
                )
            })
    };
    let remove_queue = || {
        if s.suggestion && ids && !many {
            return Some(plain("Remove suggestion", Action::RemoveSuggestion(s.uids[0].clone())));
        }
        (s.queue && ids).then(|| plain("Remove from queue", Action::Player(Command::RemoveFromQueue(s.uids.clone()))))
    };
    let like = || {
        let label = match (u.kind(), saved, many) {
            (Episode, true, _) => "Remove from Your Episodes",
            (Episode, false, _) => "Add to Your Episodes",
            (_, true, true) => "Remove from your Liked Songs",
            (_, false, true) => "Save to your Liked Songs",
            (_, true, false) => "Remove from Liked Songs",
            (_, false, false) => "Add to Liked Songs",
        };
        item(label, if u.kind() == Episode { Icon::EpisodesTile } else { Icon::LikedTile }, save(!saved))
    };
    let jam = || {
        if !app.jam.can_start(app.online) {
            return None;
        }
        let active = app.player.playing.as_ref().is_some_and(|p| p.item.uri() == u)
            || app.player.context.as_ref().is_some_and(|c| c.uri == *u);
        let play = (!active).then(|| {
            let context = s.context.as_ref().filter(|c| c.kind() != Collection);
            Box::new(match context {
                _ if u.kind() != Track => Command::PlayContext { uri: u.clone(), start: None, shuffle: None },
                Some(context) => Command::PlayContext {
                    uri: context.clone(),
                    start: Some(gravify_state::StartAt::Item(u.clone())),
                    shuffle: None,
                },
                None => Command::PlayItems { context: None, items: s.uris.clone(), start: 0, shuffle: None },
            })
        });
        Some(item("Start a Jam", Icon::Jam, Action::Jam(gravify_state::jam::Intent::Start(play))))
    };
    if many && s.library {
        out.push(library());
        if s.uris.iter().all(|i| i.kind() == Playlist) {
            out.push(move_to());
        }
        return out;
    }
    if many {
        out.push(queue());
        out.extend(remove_queue());
        if s.uris.iter().all(|i| i.kind() == u.kind()) || s.uris.iter().all(|i| i.kind().is_song()) {
            out.push(like());
        }
        out.extend(remove());
        out.push(add(s.empty));
        return out;
    }
    match u.kind() {
        Track | Local | Episode | Chapter => {
            let episode = app.store.episodes.view(u).ready().or_else(|| match &app.player.playing.as_ref()?.item {
                gravify_model::PlaylistItemContent::Episode(e) if e.uri == *u => Some(e),
                _ => None,
            });
            let chapter = u.kind() == Chapter
                || s.context.as_ref().is_some_and(|u| u.kind() == Audiobook)
                || episode.is_some_and(|e| e.is_chapter);
            if !chapter {
                out.push(add(s.empty));
                out.extend(remove());
                out.push(like());
            }
            out.push(queue());
            out.extend(remove_queue());
            if s.player && app.has(BuiltIn::KeyTempo) && KeyTempoStore::applies_to(u) {
                out.push(item("Key & tempo", Icon::Music, Action::KeyTempo(key_tempo::Intent::Show)));
            }
            let timer = |kind| {
                let o = app.timer?;
                Some(if o.duration || o.end || (o.active && o.clear) {
                    sub("Sleep timer", Icon::SleepTimer, sleep_timer(o, kind))
                } else {
                    missing("Sleep timer", Some(Icon::SleepTimer))
                })
            };
            if s.player && (chapter || u.kind() == Episode) && !app.shows(BarButton::SleepTimer) {
                out.extend(timer(if chapter { Chapter } else { Episode }));
            }
            if chapter || u.kind() == Local {
                return out;
            }
            if u.kind() == Episode {
                if elsewhere(u) {
                    out.push(plain("See Episode Description", Action::Open(u.clone())));
                }
                let played = s.played.or_else(|| episode.map(|e| e.finished));
                if let Some(played) = played.filter(|_| !s.player && !s.queue) {
                    out.push(plain(
                        if played { "Mark as not started" } else { "Mark as finished" },
                        Action::Do(Change::Played { episode: u.clone(), to: !played }),
                    ));
                }
            } else {
                if let (Some(hidden), Some(context)) = (s.hidden, &s.context) {
                    out.push(item(
                        if hidden {
                            "Unhide"
                        } else {
                            match context.kind() {
                                Playlist => "Hide in this playlist",
                                Album => "Hide in this album",
                                _ => "Hide song",
                            }
                        },
                        Icon::Close,
                        Action::Do(Change::Hide { uri: u.clone(), context: Some(context.clone()), to: !hidden }),
                    ));
                }
                out.push(taste_entry(s.excluded.or_else(|| app.no_taste(u)), u));
                out.extend(jam());
                out.extend(timer(Track));
                divider(&mut out);
                out.push(radio("Go to song radio", u));
                let track = app.store.tracks.view(u).ready().or_else(|| match &app.player.playing.as_ref()?.item {
                    gravify_model::PlaylistItemContent::Track(t) if t.uri == *u => Some(t),
                    _ => None,
                });
                let artists = if s.artists.is_empty() { track.map_or(&[][..], |t| &t.artists[..]) } else { &s.artists };
                match artists {
                    [] => {}
                    [one] => {
                        out.extend(elsewhere(&one.uri).then(|| plain("Go to artist", Action::Open(one.uri.clone()))))
                    }
                    many => out.push(sub(
                        "Go to artist",
                        None,
                        many.iter()
                            .map(|a| Entry::Item {
                                label: a.name.to_string(),
                                icon: None,
                                enabled: true,
                                action: Action::Open(a.uri.clone()),
                            })
                            .collect(),
                    )),
                }
                let album = s.album.as_ref().or_else(|| track?.album.as_ref().map(|a| &a.uri));
                if let Some(album) = album.filter(|a| elsewhere(a)) {
                    let page = gravify_state::Location::from(gravify_state::Route::Album(album.id().into()))
                        .with("highlight", u.as_str());
                    out.push(plain("Go to album", Action::Go(page)));
                }
                out.push(plain("View credits", dialog(Dialog::Credits(u.clone()))));
            }
            divider(&mut out);
            out.push(share(u));
        }
        Album => {
            out.extend([library(), queue()]);
            let info = app.store.albums.view(u).ready().map(|l| &l.info.artists[..]);
            if let Some(artist) = s.artists.first().or_else(|| info?.first()) {
                out.push(radio("Go to artist radio", &artist.uri));
                divider(&mut out);
            }
            pin(&mut out, s, u);
            out.push(add(s.empty));
            divider(&mut out);
            out.push(share(u));
        }
        Playlist => {
            if s.unviewable {
                return if saved { vec![library()] } else { vec![] };
            }
            let whose = Whose::of(app, s, u);
            let owner = whose.looks_own();
            let metadata = app.store.playlists.view(u).ready().map(|l| &l.info);
            let private = s.private.or_else(|| metadata?.public.map(|p| !p));
            let empty = s.empty || metadata.is_some_and(|p| p.total_count == 0);
            if !owner && !s.can_delete {
                out.push(library());
            }
            if !s.has_audiobooks {
                out.push(available(queue(), !empty));
                out.extend(jam().map(|row| available(row, !empty)));
                if !owner {
                    // A list from the library may not have been opened yet. The menu asks then, and this row waits.
                    let known = app.store.mixing(u);
                    let action = crate::pages::playlist_mix::foreign_mix(&known.cloned().unwrap_or_default());
                    let mixed = known.is_some_and(|mix| mix.is_active());
                    let revision = metadata.and_then(|p| p.revision.clone());
                    let label = if mixed { "Turn off mix" } else { "Turn on mix" };
                    out.push(available(
                        item(
                            label,
                            Icon::Mix,
                            Action::Do(Change::SetPlaylistMix { playlist: u.clone(), action, revision }),
                        ),
                        app.online && !empty && known.is_some(),
                    ));
                }
            }
            if let (true, Some(false)) = (owner, private) {
                divider(&mut out);
                let change = Change::PublishPlaylist { playlist: u.clone(), public: false };
                out.push(plain("Remove from profile", Action::Do(change)));
                divider(&mut out);
            }
            let sure = whose != Whose::OwnByName;
            if owner {
                let edit = item("Edit details", Icon::Pencil, dialog(Dialog::EditPlaylist(u.clone())));
                out.push(available(edit, sure));
            } else {
                let can_report = metadata.and_then(|p| p.can_report) == Some(true);
                out.push(report((app.online && can_report).then(|| u.report_page())));
            }
            if owner || s.can_delete {
                let delete = plain("Delete", dialog(Dialog::Confirm(Change::DeletePlaylist(u.clone()))));
                out.push(available(delete, sure || s.can_delete));
            }
            if let (true, Some(private)) = (owner, private) {
                divider(&mut out);
                let change = Change::PublishPlaylist { playlist: u.clone(), public: private };
                out.push(if private {
                    plain("Make public", Action::Do(change))
                } else {
                    plain("Make private", dialog(Dialog::Confirm(change)))
                });
                if !s.has_audiobooks {
                    out.push(available(
                        item("Invite collaborators", Icon::PersonPlus, Action::InviteCollaborators(u.clone())),
                        app.online,
                    ));
                }
            }
            // There only once the request behind it is known.
            if app.knows_leaving && metadata.and_then(|p| p.can_leave) == Some(true) {
                divider(&mut out);
                let row = plain("Leave playlist", dialog(Dialog::Confirm(Change::LeavePlaylist(u.clone()))));
                out.push(available(row, app.online));
            }
            out.push(taste_entry(s.excluded.or_else(|| app.no_taste(u)), u));
            out.push(if saved || owner { move_to() } else { folder("Add to folder") });
            if !s.has_audiobooks {
                out.push(add(empty));
            }
            pin(&mut out, s, u);
            if owner || s.can_delete || private != Some(true) {
                divider(&mut out);
                out.push(share(u));
            }
        }
        Collection if u.is_liked_songs() => {
            out.push(queue());
        }
        Folder => {
            out.push(plain("Rename", dialog(Dialog::Rename { folder: u.clone(), name: s.name.as_str().into() })));
            out.push(plain("Delete", dialog(Dialog::Confirm(Change::DeleteFolder(u.clone())))));
            divider(&mut out);
            pin(&mut out, s, u);
            out.extend(create(app, Some(u.clone())));
            out.push(move_to());
            if !s.empty {
                let current = app.player.context.as_ref().is_some_and(|c| c.uri == *u);
                let playing = current && app.player.is_playing.get();
                let action = if current {
                    Action::TogglePlay
                } else {
                    Action::Player(Command::PlayContext { uri: u.clone(), start: None, shuffle: None })
                };
                out.push(item(
                    if playing { "Pause" } else { "Play" },
                    if playing { Icon::Pause } else { Icon::Play },
                    action,
                ));
            }
        }
        Artist | Author | Show => {
            out.push(follow());
            let banned = s.hidden.or_else(|| Some(app.store.artists.view(u).ready()?.banned));
            if let (Artist, Some(hidden)) = (u.kind(), banned) {
                out.push(plain(
                    if hidden { "Allow to play this artist" } else { "Don't play this artist" },
                    Action::Do(Change::Hide { uri: u.clone(), context: None, to: !hidden }),
                ));
            }
            pin(&mut out, s, u);
            if u.kind() == Artist {
                out.push(radio("Go to artist radio", u));
            }
            if u.kind() != Show {
                out.push(report(app.online.then(|| u.report_page())));
            }
            out.push(share(u));
        }
        Audiobook => {
            if !s.prerelease {
                out.push(add(s.empty));
            }
            out.extend(remove());
            out.push(library());
            let finished = s
                .played
                .or_else(|| app.store.played.get(u))
                .or_else(|| app.store.book_details.view(u).ready().map(|d| d.finished))
                .unwrap_or(false);
            out.push(available(
                plain(
                    if finished { "Mark as not started" } else { "Mark as finished" },
                    Action::Do(Change::Played { episode: u.clone(), to: !finished }),
                ),
                app.online,
            ));
            divider(&mut out);
            if !s.prerelease {
                out.push(available(
                    item("Rate this audiobook", Icon::Star, dialog(Dialog::RateShow(u.clone()))),
                    app.online,
                ));
            }
            pin(&mut out, s, u);
            out.push(share(u));
            out.push(report(app.online.then(|| u.report_page())));
        }
        User => {
            let profile = app.store.profiles.view(&u.id().into()).ready();
            let me = profile.is_some_and(|p| p.is_current_user)
                || app.store.account.view(&()).ready().is_some_and(|a| a.uri == *u);
            if !me {
                if profile.is_none_or(|p| p.allow_follows) {
                    let known = app.store.saved.get(u);
                    let following = known.unwrap_or(s.library || profile.is_some_and(|p| p.is_following));
                    let row = plain(if following { "Unfollow" } else { "Follow" }, save(!following));
                    out.push(available(row, app.online));
                }
                let actions = app.store.profile_actions.view(&u.id().into()).ready();
                if let Some(hidden) = actions.and_then(|a| a.activity_hidden) {
                    let row = plain(
                        if hidden { "Show their activity" } else { "Hide their activity" },
                        Action::Do(Change::HideActivity { user: u.clone(), to: !hidden }),
                    );
                    out.push(available(row, app.online));
                }
                if let Some(blocked) = s.blocked.or_else(|| actions?.blocked) {
                    let row = if blocked {
                        plain("Unblock", Action::Do(Change::Block { user: u.clone(), to: false }))
                    } else {
                        plain("Block", dialog(Dialog::BlockUser { user: u.clone(), name: s.name.as_str().into() }))
                    };
                    out.push(available(row, app.online));
                }
                if let Some(url) = actions.and_then(|a| a.report_url.clone()) {
                    out.push(report(app.online.then_some(url)));
                }
            }
            out.push(Entry::Link(u.clone()));
        }
        _ => {}
    }
    out
}

pub(crate) fn owned_playlists() -> gravify_state::LibraryView {
    gravify_state::LibraryView {
        filters: vec![gravify_model::LibraryFilter::Playlists, gravify_model::LibraryFilter::ByYou],
        ..Default::default()
    }
}

pub fn new_playlist(app: &App, folder: Option<Uri>, items: Arc<[Uri]>) -> Action {
    Action::Do(Change::CreatePlaylist { name: new_name(app), items, folder, private: false })
}

/// The name of a new playlist, until the owner gives it another one.
pub fn new_name(app: &App) -> Arc<str> {
    let n = app.store.library.view(&owned_playlists()).ready().map_or(1, |l| l.rows.len() + 1);
    put("My Playlist #{0}", &n.to_string()).into()
}

pub fn create(app: &App, folder: Option<Uri>) -> Vec<Entry> {
    vec![
        item("Create playlist", Icon::Plus, new_playlist(app, folder.clone(), [].into())),
        item(
            "Create folder",
            Icon::Folder,
            Action::Do(Change::CreateFolder { name: t("New Folder").into(), folder, items: [].into() }),
        ),
    ]
}
