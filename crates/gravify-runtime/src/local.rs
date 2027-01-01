//! The audio files in the folders the settings name. Only reads: tags and lengths, and the sound of single songs when
//! somebody asks for their tempo and key.

use crate::by_ear::{self, ByEar};
use gravify_audio::folders::{self, Sign};
use gravify_model::key_tempo::{tempo_of_tag, PitchKey};
use gravify_model::{
    AlbumRef, ArtistRef, ImageSet, LocalSongs, Page, PageCursor, PlaylistItem, PlaylistItemContent, ThreeBandWaveform,
    Track, TrackAudioInfo, Uri,
};
use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::{Duration, Instant, SystemTime};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey as Key, StandardVisualKey, Visual};
use symphonia::core::probe::{Hint, ProbeResult};
use symphonia::core::{formats::FormatOptions, io::MediaSourceStream};

/// The endings the official client looks for.
const KINDS: [&str; 8] = ["mp3", "m4a", "aac", "adts", "wav", "flac", "aif", "aiff"];
/// Listed, but there is nothing here that plays them.
const SILENT: [&str; 2] = ["aif", "aiff"];
/// How the address of a picture inside a file begins. It says nothing about the folders of this PC.
pub const COVER: &str = "local-cover:";

/// A folder that says nothing for so long, as on a network drive that is gone, is not waited for.
const PATIENCE: Duration = Duration::from_secs(3);
/// After so long the songs of one folder are shown before those of another are there.
const SOON: Duration = Duration::from_millis(500);

/// Gives the folders to look into. Asked again for every look.
pub type Folders = Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

struct Found {
    path: PathBuf,
    size: u64,
    changed: Option<SystemTime>,
    track: Track,
    /// As its tags say.
    bpm: Option<f64>,
    key: Option<PitchKey>,
}

/// What a look has found, and the same songs in the same order for whoever has an address.
#[derive(Default)]
struct Files {
    all: Vec<Arc<Found>>,
    songs: Arc<LocalSongs>,
}

impl std::ops::Deref for Files {
    type Target = Vec<Arc<Found>>;

    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

type Listing = Arc<Files>;
type Look = (Instant, Weak<Files>);
type Tell = Box<dyn Fn(Arc<LocalSongs>) + Send + Sync>;

/// The newest that is known.
struct Known {
    files: RwLock<Listing>,
    folders: Arc<folders::Folders<Arc<Found>>>,
    /// One after the other, so that nobody is told of an older look after a newer one.
    shows: Mutex<()>,
    tell: OnceLock<Tell>,
}

impl Default for Known {
    fn default() -> Self {
        let (files, shows, tell) = Default::default();
        Self { files, folders: folders::Folders::new(PATIENCE), shows, tell }
    }
}

impl Known {
    fn files(&self) -> Listing {
        self.files.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn look(self: &Arc<Self>, folders: &[PathBuf], stop: &Arc<AtomicBool>) -> Listing {
        let (old, stopped, began, this) = (self.files(), stop.clone(), Instant::now(), self.clone());
        let search = move |folder: &Path, sign: &Sign| look(folder, &old, &stopped, sign);
        let came = move |_: &[Arc<Found>]| {
            if began.elapsed() > SOON {
                this.show();
            }
        };
        self.folders.look(folders, search, came);
        // One that nobody waits for has not seen everything.
        if stop.load(Ordering::Relaxed) {
            return self.files();
        }
        self.show()
    }

    /// Puts together what is known of the folders.
    fn show(&self) -> Listing {
        let _one = self.shows.lock().unwrap_or_else(|e| e.into_inner());
        let old = self.files();
        let mut all: Vec<_> = self.folders.found().iter().flat_map(|(_, songs)| songs.iter().cloned()).collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        // One of the folders may be inside another.
        all.dedup_by(|a, b| a.path == b.path);
        if all.len() == old.len() && all.iter().zip(old.iter()).all(|(new, old)| Arc::ptr_eq(new, old)) {
            return old;
        }
        let mut songs = LocalSongs::after(&old.songs, all.iter().map(|f| f.track.clone()));
        // The same names, but it may be another recording.
        let before: HashMap<&Path, &Arc<Found>> = old.iter().map(|f| (&*f.path, f)).collect();
        let changed = |f: &&Arc<Found>| before.get(&*f.path).is_some_and(|old| !Arc::ptr_eq(old, f));
        songs.touch(all.iter().filter(changed).map(|f| &f.track));
        let songs = Arc::new(songs);
        let new = Arc::new(Files { all, songs: songs.clone() });
        *self.files.write().unwrap_or_else(|e| e.into_inner()) = new.clone();
        if let Some(tell) = self.tell.get() {
            tell(songs);
        }
        new
    }
}

#[derive(Default)]
pub struct LocalFiles {
    folders: Option<Folders>,
    /// One look at a time. Says whether there was one yet.
    looked: tokio::sync::Mutex<bool>,
    known: Arc<Known>,
    /// The last look for [`Self::search`]: when it began and what it found. Held while one goes on.
    last: Mutex<Option<Look>>,
    ear: ByEar,
    lent: Mutex<Lent>,
}

/// Files of somebody else that can be heard for a while. They are in no list and nothing is kept of them.
#[derive(Default)]
struct Lent {
    count: u64,
    /// With the address of the cover.
    files: Vec<(Uri, String, PathBuf)>,
}

/// Bytes of the cover of such a file.
const LENT_COVER: usize = 4 << 20;

/// JPEG, PNG or WebP.
fn is_picture(data: &[u8]) -> bool {
    let webp = || data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP");
    data.starts_with(b"\xff\xd8\xff") || data.starts_with(b"\x89PNG\r\n\x1a\n") || webp()
}

/// Ends a look nobody waits for any more.
struct Watched(Arc<AtomicBool>);

impl Drop for Watched {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl LocalFiles {
    pub fn new(folders: Folders) -> Self {
        Self { folders: Some(folders), ..Self::default() }
    }

    /// `dir` keeps what was heard in the songs.
    pub fn listening(self, dir: Option<PathBuf>) -> Self {
        Self { ear: ByEar::new(dir), ..self }
    }

    /// Who hears of it when there are other songs than before.
    pub fn tell(&self, tell: impl Fn(Arc<LocalSongs>) + Send + Sync + 'static) {
        let _ = self.known.tell.set(Box::new(tell));
    }

    pub fn folders(&self) -> Vec<PathBuf> {
        self.folders.as_ref().map_or(Vec::new(), |f| f())
    }

    /// Looks through the folders. For a thread that may wait.
    pub fn look(&self) -> Arc<LocalSongs> {
        self.known.look(&self.folders(), &Arc::default()).songs.clone()
    }

    /// A file of somebody else is here for a while, or not any more (`None`). Answers what its tags say, and reads it for
    /// that.
    pub fn lend(&self, song: &Uri, file: Option<&Path>) -> Option<Track> {
        let tags = file.map(|path| std::panic::catch_unwind(|| read(path)).ok().flatten().unwrap_or_default());
        let mut lent = self.lent.lock().unwrap_or_else(|e| e.into_inner());
        lent.files.retain(|(known, ..)| known != song);
        let (tags, path) = (tags?, file?);
        lent.count += 1;
        let url = format!("{COVER}lent-{}", lent.count);
        let images = if tags.cover { ImageSet::named(&url, None) } else { ImageSet::default() };
        lent.files.push((song.clone(), url, path.into()));
        let artist = ArtistRef { name: tags.artist.into(), ..ArtistRef::default() };
        let album = AlbumRef { name: tags.album.into(), ..AlbumRef::default() };
        Some(Track {
            name: tags.title.into(),
            artists: vec![artist].into(),
            album: Some(album),
            images,
            ..Track::default()
        })
    }

    /// The picture inside a file, by the address that a look gave it. Reads the file.
    pub fn cover(&self, url: &str) -> Option<Vec<u8>> {
        let lent = self.lent.lock().unwrap_or_else(|e| e.into_inner());
        let path = lent.files.iter().find(|(_, known, _)| known == url).map(|(.., path)| path.clone());
        drop(lent);
        if let Some(path) = path {
            let found = std::panic::catch_unwind(|| cover(&mut probe(&path)?)).ok().flatten();
            return found.filter(|data| data.len() <= LENT_COVER && is_picture(data));
        }
        let files = self.known.files();
        let file = files.iter().find(|f| f.track.images.sources.iter().any(|i| &*i.url == url))?;
        std::panic::catch_unwind(|| cover(&mut probe(&file.path)?)).ok().flatten()
    }

    /// The first page looks at the folders again, the others go on in the same list.
    pub async fn page(&self, offset: usize, limit: usize) -> Page<PlaylistItem> {
        let mut looked = self.looked.lock().await;
        if offset == 0 || !*looked {
            let stop = Arc::new(AtomicBool::new(false));
            let _watched = Watched(stop.clone());
            let (folders, known) = (self.folders.clone(), self.known.clone());
            let task = tokio::task::spawn_blocking(move || {
                known.look(&folders.map_or(Vec::new(), |f| f()), &stop);
            });
            *looked = task.await.is_ok();
        }
        drop(looked);
        let files = self.listing();
        let items: Vec<_> = files.iter().skip(offset).take(limit).map(|f| item(f)).collect();
        let end = offset + items.len();
        Page {
            offset: offset as u64,
            limit: limit as u64,
            total: Some(files.len() as u64),
            next: (end < files.len()).then(|| PageCursor::new(end as u64, limit as u64)),
            items,
        }
    }

    /// Every song, for whoever plays the whole list. Without a look so far this one looks, so it is for a thread that
    /// may wait, as the next two are.
    pub fn all(&self) -> Vec<PlaylistItem> {
        let mut all = Listing::default();
        self.search(|files| {
            all = files.clone();
            !all.is_empty()
        });
        all.iter().map(|f| item(f)).collect()
    }

    /// Where a song is, also when no page has asked for the list yet. Not while its folder is switched off.
    pub fn find(&self, uri: &Uri) -> Option<PathBuf> {
        self.here(uri).map(|f| f.path.clone())
    }

    fn here(&self, uri: &Uri) -> Option<Arc<Found>> {
        let folders = self.folders();
        let there = |f: &Arc<Found>| folders.iter().any(|dir| f.path.starts_with(dir)) && f.path.is_file();
        let mut file = None;
        self.search(|files| {
            file = closest(files, uri).into_iter().find(there);
            file.is_some()
        });
        file
    }

    /// Tempo and key: what the tags say, and for the rest what is heard. `None` when there is no such song.
    pub async fn audio(self: &Arc<Self>, uri: &Uri) -> Option<TrackAudioInfo> {
        let audio =
            |f: &Found| TrackAudioInfo { bpm: f.bpm, key: f.key.map(PitchKey::to_musical), ..Default::default() };
        self.aside(uri, move |files, file, stop| {
            let mut audio = audio(file);
            if audio.bpm.is_none() || audio.key.is_none() {
                let heard = files.hear(file, audio.key.is_none(), stop)?;
                let named = |(root, minor)| PitchKey::new(root as i8, minor).to_musical();
                (audio.bpm, audio.key) = (audio.bpm.or(heard.bpm), audio.key.or(heard.key.map(named)));
                audio.key_guess = heard.key_guess.map(named).filter(|_| audio.key.is_none());
            }
            Some(audio)
        })
        .await
    }

    /// How loud a song is from place to place.
    pub async fn waveform(self: &Arc<Self>, uri: &Uri) -> Option<ThreeBandWaveform> {
        self.aside(uri, |files, file, stop| by_ear::waveform(&*files.hear(file, false, stop)?)).await
    }

    fn hear(&self, file: &Found, guess: bool, stop: &AtomicBool) -> Option<Arc<gravify_beat::song::Song>> {
        // One that cannot be played, or that would have to be downloaded first.
        let file = file.track.playable.then(|| by_ear::File {
            path: file.path.clone(),
            size: file.size,
            changed: file.changed,
        })?;
        self.ear.hear(&file, guess, stop)
    }

    /// Looks at the file of a song on another thread, until nobody waits for it any more.
    async fn aside<T: Send + 'static>(
        self: &Arc<Self>,
        uri: &Uri,
        work: impl FnOnce(&Self, &Found, &AtomicBool) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let stop = Arc::new(AtomicBool::new(false));
        let _watched = Watched(stop.clone());
        let (files, uri) = (self.clone(), uri.clone());
        by_ear::aside(move || work(&files, &*files.here(&uri)?, &stop)).await.flatten()
    }

    /// Which of these songs can be played, by the last look. Only without one so far it looks.
    pub fn playable(&self, uris: &[Uri]) -> Vec<bool> {
        let folders = self.folders();
        if !folders.is_empty() && self.known.folders.found().is_empty() {
            self.look();
        }
        let files = self.listing();
        let plays = |f: Arc<Found>| f.track.playable && folders.iter().any(|dir| f.path.starts_with(dir));
        uris.iter().map(|uri| closest(&files, uri).into_iter().any(plays)).collect()
    }

    /// What their tags say about songs, each with the address that was asked for. Those that are not there are left out.
    pub fn about(&self, uris: &[Uri]) -> Vec<(Uri, Track)> {
        let mut missing: Vec<&Uri> = uris.iter().collect();
        let mut out = Vec::new();
        self.search(|files| {
            missing.retain(|uri| match closest(files, uri).first() {
                Some(f) => {
                    out.push(((*uri).clone(), f.track.clone()));
                    false
                }
                None => true,
            });
            missing.is_empty()
        });
        out
    }

    fn listing(&self) -> Listing {
        self.known.files()
    }

    /// Shows `enough` the songs that are known, and when it wants more, those of a look that began after this was called.
    /// Who asks at the same time shares that look.
    fn search(&self, mut enough: impl FnMut(&Listing) -> bool) {
        let asked = Instant::now();
        let known = self.listing();
        if enough(&known) {
            return;
        }
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        // Another look may have ended in the meantime. The song may be in it, also when it began too early to say that
        // one is missing.
        let now = self.listing();
        drop(last);
        // Without the lock: it may be a file on a drive that does not answer.
        if !Arc::ptr_eq(&known, &now) && enough(&now) {
            return;
        }
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let shared = last.as_ref().filter(|(began, _)| *began > asked).and_then(|(_, files)| files.upgrade());
        let new = shared.unwrap_or_else(|| {
            let began = Instant::now();
            let new = self.known.look(&self.folders(), &Arc::default());
            *last = Some((began, Arc::downgrade(&new)));
            new
        });
        drop(last);
        if !Arc::ptr_eq(&new, &now) {
            enough(&new);
        }
    }

    /// Where a song of the last look is.
    pub fn path(&self, uri: &Uri) -> Option<PathBuf> {
        let files = self.listing();
        files.iter().find(|f| f.track.uri == *uri).map(|f| f.path.clone())
    }
}

/// The files an address means, the best first. See [`LocalSongs::find`].
fn closest(files: &Listing, uri: &Uri) -> Vec<Arc<Found>> {
    files.songs.find(uri).into_iter().map(|at| files[at].clone()).collect()
}

fn item(file: &Found) -> PlaylistItem {
    // Other devices are told the ids of the rows, and they need not know the folders of this one.
    let mut place = std::hash::DefaultHasher::new();
    file.path.hash(&mut place);
    PlaylistItem {
        // Two copies of a song have the same address, but not the same place.
        uid: format!("{:016x}", place.finish()).into(),
        added_at: None,
        added_by: None,
        content: PlaylistItemContent::Track(Box::new(file.track.clone())),
        mix: Default::default(),
    }
}

pub fn is_song(path: &Path) -> bool {
    KINDS.contains(&&*ending(path))
}

fn ending(path: &Path) -> String {
    path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

/// Opening such a file would download it.
#[cfg(windows)]
fn is_elsewhere(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    meta.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(not(windows))]
fn is_elsewhere(_: &Metadata) -> bool {
    false
}

/// The songs of a folder and of those in it. `None` when nobody waits for them any more.
fn look(folder: &Path, old: &[Arc<Found>], stop: &AtomicBool, sign: &Sign) -> Option<Vec<Arc<Found>>> {
    let old = old.iter().filter(|f| f.path.starts_with(folder));
    let old: HashMap<&Path, &Arc<Found>> = old.map(|f| (&*f.path, f)).collect();
    let mut out: Vec<Arc<Found>> = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(folder) = open.pop() {
        // A folder that is gone or closed to us has no songs.
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            sign.alive();
            // Links are not followed, so the way cannot lead in circles.
            let (path, Ok(kind)) = (entry.path(), entry.file_type()) else {
                continue;
            };
            if kind.is_dir() {
                open.push(path);
                continue;
            }
            if !kind.is_file() || !is_song(&path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let (size, changed) = (meta.len(), meta.modified().ok());
            match old.get(&*path).filter(|f| f.size == size && f.changed == changed) {
                Some(known) => out.push((*known).clone()),
                None => {
                    let (mut track, bpm, key) = describe(&path, !is_elsewhere(&meta));
                    if !track.images.is_empty() {
                        // Another name for every state of the file: a picture that is shown is not read again.
                        let mut state = std::hash::DefaultHasher::new();
                        (&path, size, changed).hash(&mut state);
                        track.images = ImageSet::named(&format!("{COVER}{:016x}", state.finish()), None);
                    }
                    out.push(Arc::new(Found { path, size, changed, track, bpm, key }));
                }
            }
        }
    }
    Some(out)
}

#[derive(Default)]
struct Tags {
    title: String,
    artist: String,
    album: String,
    number: u32,
    disc: u32,
    ms: u64,
    cover: bool,
    bpm: Option<f64>,
    key: Option<PitchKey>,
}

impl Tags {
    fn take(&mut self, from: &MetadataRevision) {
        self.cover |= best(from.visuals()).is_some();
        for tag in from.tags() {
            let value = tag.value.to_string();
            let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\0');
            // "TXXX:INITIALKEY", "com.apple.iTunes:initialkey"
            match tag.key.rsplit(':').next().unwrap_or_default().to_ascii_lowercase().as_str() {
                "tbpm" | "bpm" | "tmpo" => self.bpm = self.bpm.or(tempo_of_tag(value)),
                "tkey" | "initialkey" | "initial key" | "initial_key" | "key" => {
                    self.key = self.key.or(PitchKey::of_tag(value))
                }
                _ if tag.std_key == Some(Key::Bpm) => self.bpm = self.bpm.or(tempo_of_tag(value)),
                _ => {}
            }
            // "3/12" is the third of twelve.
            let number = value.split('/').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
            let text = match tag.std_key {
                Some(Key::TrackTitle) => &mut self.title,
                Some(Key::Artist) => &mut self.artist,
                Some(Key::Album) => &mut self.album,
                Some(Key::TrackNumber) => {
                    self.number = number;
                    continue;
                }
                Some(Key::DiscNumber) => {
                    self.disc = number;
                    continue;
                }
                _ => continue,
            };
            if text.is_empty() {
                *text = value.into();
            }
        }
    }
}

fn probe(path: &Path) -> Option<ProbeResult> {
    let stream = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(&ending(path));
    let probe = symphonia::default::get_probe();
    probe.format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default()).ok()
}

/// What the format says and what stands before the sound, such as ID3.
fn each_tags(found: &mut ProbeResult, mut take: impl FnMut(&MetadataRevision)) {
    if let Some(meta) = found.format.metadata().skip_to_latest() {
        take(meta);
    }
    if let Some(meta) = found.metadata.get().as_mut().and_then(|m| m.skip_to_latest()) {
        take(meta);
    }
}

/// The front of the cover, or else the first picture.
fn best(all: &[Visual]) -> Option<&Visual> {
    let front = all.iter().find(|v| v.usage == Some(StandardVisualKey::FrontCover));
    front.or(all.first()).filter(|v| !v.data.is_empty())
}

fn cover(found: &mut ProbeResult) -> Option<Vec<u8>> {
    let mut data = None;
    each_tags(found, |meta| data = data.take().or_else(|| best(meta.visuals()).map(|v| v.data.to_vec())));
    data
}

fn read(path: &Path) -> Option<Tags> {
    let mut found = probe(path)?;
    let mut tags = Tags::default();
    each_tags(&mut found, |meta| tags.take(meta));
    let sound = &found.format.default_track()?.codec_params;
    tags.ms = match (sound.time_base, sound.n_frames, sound.sample_rate) {
        (Some(base), Some(frames), _) => {
            let time = base.calc_time(frames);
            time.seconds * 1000 + (time.frac * 1000.) as u64
        }
        (None, Some(frames), Some(rate)) if rate > 0 => frames * 1000 / u64::from(rate),
        _ => 0,
    };
    Some(tags)
}

fn describe(path: &Path, here: bool) -> (Track, Option<f64>, Option<PitchKey>) {
    // A damaged file must not take the others with it.
    let tags = here.then(|| std::panic::catch_unwind(|| read(path)).ok().flatten()).flatten();
    let readable = tags.is_some();
    let mut tags = tags.unwrap_or_default();
    if tags.title.is_empty() {
        tags.title = path.file_stem().unwrap_or_default().to_string_lossy().into();
    }
    let artist = |name: &str| ArtistRef { name: name.into(), ..ArtistRef::default() };
    let (bpm, key) = (tags.bpm, tags.key);
    let track = Track {
        uri: gravify_model::local::address(&tags.artist, &tags.album, &tags.title, tags.ms / 1000),
        playable: readable && !SILENT.contains(&&*ending(path)),
        artists: (!tags.artist.is_empty()).then(|| artist(&tags.artist)).into_iter().collect(),
        album: (!tags.album.is_empty()).then(|| AlbumRef { name: tags.album.as_str().into(), ..AlbumRef::default() }),
        name: tags.title.into(),
        images: if tags.cover { ImageSet::named(COVER, None) } else { ImageSet::default() },
        duration_ms: tags.ms,
        track_number: tags.number,
        disc_number: tags.disc,
        ..Track::default()
    };
    (track, bpm, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Barrier;
    use std::time::Duration;

    /// Silence with a list of tags before it.
    fn wav(seconds: u32, tags: &[(&str, &str)]) -> Vec<u8> {
        let rate = 8000u32;
        let mut info = b"INFO".to_vec();
        for (key, value) in tags {
            let mut value = value.as_bytes().to_vec();
            value.push(0);
            info.extend(key.as_bytes());
            info.extend((value.len() as u32).to_le_bytes());
            value.resize(value.len().next_multiple_of(2), 0);
            info.extend(value);
        }
        let mut body = b"WAVEfmt ".to_vec();
        body.extend(16u32.to_le_bytes());
        body.extend([1u16, 1].map(u16::to_le_bytes).concat());
        body.extend([rate, rate * 2].map(u32::to_le_bytes).concat());
        body.extend([2u16, 16].map(u16::to_le_bytes).concat());
        body.extend(b"LIST");
        body.extend((info.len() as u32).to_le_bytes());
        body.extend(info);
        body.extend(b"data");
        body.extend((rate * 2 * seconds).to_le_bytes());
        body.resize(body.len() + (rate * 2 * seconds) as usize, 0);
        let mut out = b"RIFF".to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    /// Two seconds of silence as MPEG frames, with text frames of ID3 before them.
    fn mp3(tags: &[(&str, &str)]) -> Vec<u8> {
        let mut frames = Vec::new();
        for (key, value) in tags {
            // "TXXX:INITIALKEY" has its name inside.
            let (id, name) = key.split_once(':').map_or((*key, None), |(id, name)| (id, Some(name)));
            let text = name.map_or(value.to_string(), |name| format!("{name}\0{value}"));
            frames.extend(id.as_bytes());
            frames.extend((text.len() as u32 + 1).to_be_bytes());
            frames.extend([0, 0, 0]);
            frames.extend(text.as_bytes());
        }
        let long = frames.len() as u32;
        let mut out = b"ID3\x03\0\0".to_vec();
        out.extend([long >> 21, long >> 14, long >> 7, long].map(|b| (b & 127) as u8));
        out.extend(frames);
        for _ in 0..77 {
            out.extend(b"\xff\xfb\x90\x00");
            out.resize(out.len() + 413, 0);
        }
        out
    }

    #[test]
    fn a_lent_file_has_a_name_and_a_cover_and_is_in_no_list() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("1.copy");
        let cover = |data: &[u8]| {
            let mut frame = b"\0image/png\0\x03\0".to_vec();
            frame.extend(data);
            let text = [b"TIT2\0\0\0\x05\0\0\0Fern".to_vec(), b"APIC".to_vec()].concat();
            let all = [&text[..], &(frame.len() as u32).to_be_bytes(), &[0, 0], &frame].concat();
            let long = all.len() as u32;
            let size = [long >> 21, long >> 14, long >> 7, long].map(|b| (b & 127) as u8);
            [b"ID3\x03\0\0".to_vec(), size.to_vec(), all, mp3(&[])[10..].to_vec()].concat()
        };
        let local = LocalFiles::default();
        let song = gravify_model::local::address("A", "B", "C", 2);
        let png = b"\x89PNG\r\n\x1a\nmade up";
        fs::write(&path, cover(png)).unwrap();
        let track = local.lend(&song, Some(&path)).unwrap();
        let url = track.images.sources[0].url.to_string();
        assert_eq!((&*track.name, local.cover(&url).as_deref()), ("Fern", Some(&png[..])));
        assert!(local.all().is_empty() && local.find(&song).is_none());
        // What is no picture stays where it is, whatever the tag calls it.
        fs::write(&path, cover(b"MZ no picture")).unwrap();
        assert_eq!(local.cover(&url), None);
        assert!(local.lend(&song, None).is_none());
        fs::write(&path, cover(png)).unwrap();
        assert_eq!(local.cover(&url), None, "it was given back");
    }

    #[tokio::test]
    async fn tags_go_before_what_is_heard() {
        let home = tempfile::tempdir().unwrap();
        let write = |name: &str, tags: &[(&str, &str)]| {
            let mut all = vec![("TIT2", name)];
            all.extend(tags);
            fs::write(home.path().join(format!("{name}.mp3")), mp3(&all)).unwrap();
        };
        write("both", &[("TBPM", "174"), ("TKEY", "Ebm")]);
        write("txxx", &[("TXXX:BPM", "92.5"), ("TXXX:INITIALKEY", "1d")]);
        write("senseless", &[("TBPM", "0"), ("TKEY", "o")]);
        write("half", &[("TBPM", "120")]);
        write("none", &[]);
        let folder = home.path().to_path_buf();
        let kept = tempfile::tempdir().unwrap();
        let local = LocalFiles::new(Arc::new(move || vec![folder.clone()])).listening(Some(kept.path().join("heard")));
        let local = Arc::new(local);
        let all = songs(local.page(0, 10).await);
        for (name, bpm, key) in [
            ("both", Some(174.0), Some("2A")),
            ("txxx", Some(92.5), Some("8B")),
            ("senseless", None, None),
            ("half", Some(120.0), None),
            ("none", None, None),
        ] {
            let song = all.iter().find(|t| &*t.name == name).expect(name);
            assert!(song.playable, "{name}");
            let audio = local.audio(&song.uri).await.expect(name);
            assert_eq!((audio.bpm, audio.key.as_ref().map(|k| &*k.camelot)), (bpm, key), "{name}");
        }
        // Three of them were listened to, and only those.
        assert_eq!(fs::read_dir(kept.path().join("heard")).unwrap().count(), 3);
        // Silence has no line, and a song that is not here has nothing.
        assert_eq!(local.waveform(&all[0].uri).await, None);
        assert_eq!(local.audio(&Uri::parse("spotify:local:x:y:z:9").unwrap()).await, None);
    }

    #[tokio::test]
    async fn a_file_with_another_tempo_in_its_tags_is_another_song() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("a.mp3");
        fs::write(&path, mp3(&[("TIT2", "Fern"), ("TBPM", "99"), ("TKEY", "Am")])).unwrap();
        let folder = home.path().to_path_buf();
        let local = Arc::new(LocalFiles::new(Arc::new(move || vec![folder.clone()])));
        let song = songs(local.page(0, 10).await).remove(0).uri;
        assert_eq!(local.audio(&song).await.unwrap().bpm, Some(99.0));
        let before = local.known.files.read().unwrap().songs.clone();
        fs::write(&path, mp3(&[("TIT2", "Fern"), ("TBPM", "101.5"), ("TKEY", "Am")])).unwrap();
        local.page(0, 10).await;
        assert_eq!(local.audio(&song).await.unwrap().bpm, Some(101.5));
        // Whoever has the old value hears of it, although the song has the same name and length.
        assert!(local.known.files.read().unwrap().songs.concern(Some(&before), &song));
    }

    fn songs(page: Page<PlaylistItem>) -> Vec<Track> {
        let song = |i: PlaylistItem| match i.content {
            PlaylistItemContent::Track(t) => *t,
            PlaylistItemContent::Episode(_) => panic!("not a song"),
        };
        page.items.into_iter().map(song).collect()
    }

    #[tokio::test]
    async fn songs_are_found_in_every_folder_below() {
        let home = tempfile::tempdir().unwrap();
        let deep = home.path().join("one").join("two");
        fs::create_dir_all(&deep).unwrap();
        let tags = [("INAM", "Fern & Moss"), ("IART", "Ünal"), ("IPRD", "Green Year")];
        fs::write(deep.join("b.WAV"), wav(3, &tags)).unwrap();
        fs::write(home.path().join("Untitled 4.wav"), wav(1, &[])).unwrap();
        fs::write(home.path().join("broken.mp3"), b"this is no music").unwrap();
        fs::write(home.path().join("notes.txt"), b"nor this").unwrap();
        // The second folder is inside the first.
        let folders = vec![home.path().to_path_buf(), deep.clone(), home.path().join("gone")];
        let local = LocalFiles::new(Arc::new(move || folders.clone()));

        let page = local.page(0, 2).await;
        assert_eq!((page.items.len(), page.total, page.next.as_ref().map(|n| n.offset)), (2, Some(3), Some(2)));
        let mut all = songs(page);
        let last = local.page(2, 2).await;
        assert_eq!((last.items.len(), last.next.is_none()), (1, true));
        all.extend(songs(last));
        let seen: Vec<_> = all.iter().map(|t| (&*t.name, t.uri.as_str(), t.duration_ms, t.playable)).collect();
        assert_eq!(
            seen,
            [
                ("Untitled 4", "spotify:local:::Untitled+4:1", 1000, true),
                ("broken", "spotify:local:::broken:0", 0, false),
                ("Fern & Moss", "spotify:local:%C3%9Cnal:Green+Year:Fern+%26+Moss:3", 3000, true),
            ]
        );
        assert_eq!(&*all[2].artists[0].name, "Ünal");
        assert_eq!(local.path(&all[2].uri), Some(deep.join("b.WAV")));
    }

    #[tokio::test]
    async fn another_look_sees_what_changed() {
        let home = tempfile::tempdir().unwrap();
        let (a, b) = (home.path().join("a.wav"), home.path().join("b.wav"));
        fs::write(&a, wav(1, &[])).unwrap();
        let folder = home.path().to_path_buf();
        let local = LocalFiles::new(Arc::new(move || vec![folder.clone()]));
        assert_eq!(local.page(0, 100).await.total, Some(1));
        let before = local.listing()[0].clone();
        fs::write(&b, wav(2, &[])).unwrap();
        // Going on in the list does not look again, and a new look keeps what it knows.
        assert_eq!(local.page(1, 100).await.total, Some(1));
        assert_eq!(local.page(0, 100).await.total, Some(2));
        assert!(Arc::ptr_eq(&before, &local.listing()[0]));
        fs::remove_file(&a).unwrap();
        fs::write(&b, wav(4, &[])).unwrap();
        let lengths: Vec<_> = songs(local.page(0, 100).await).iter().map(|t| t.duration_ms).collect();
        assert_eq!(lengths, [4000]);
    }

    fn uri(name: &str, seconds: u64) -> Uri {
        Uri::parse(&format!("spotify:local:::{name}:{seconds}")).unwrap()
    }

    /// Other programs escape other characters and write the names a bit differently.
    #[test]
    fn a_song_is_found_however_its_address_is_written() {
        let home = tempfile::tempdir().unwrap();
        let tags = [("INAM", "Fern & Moss"), ("IART", "Ünal, £$ Elm"), ("IPRD", "Green Year")];
        fs::write(home.path().join("a.wav"), wav(3, &tags)).unwrap();
        let folder = home.path().to_path_buf();
        let local = LocalFiles::new(Arc::new(move || vec![folder.clone()]));
        for same in [
            "%C3%9Cnal%2C+%C2%A3%24+Elm:Green+Year:Fern+%26+Moss:3",
            "%c3%bcnal,%20%c2%a3$%20elm:green%20year:fern%20&%20moss:3",
            "%C3%9Cnal%2C+%C2%A3%24+Elm:Green+Year+:+Fern+%26+Moss:5",
            "%C3%9Cnal%2C+%C2%A3%24+Elm::Fern+%26+Moss:3",
        ] {
            let uri = Uri::parse(&format!("spotify:local:{same}")).unwrap();
            assert_eq!(local.find(&uri), Some(home.path().join("a.wav")), "{same}");
            assert_eq!(local.about(std::slice::from_ref(&uri)).len(), 1, "{same}");
        }
    }

    #[test]
    fn names_that_are_missing_share_a_look() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("Here.wav"), wav(1, &[])).unwrap();
        let (looks, folder) = (Arc::new(AtomicUsize::new(0)), home.path().to_path_buf());
        let count = looks.clone();
        let local = LocalFiles::new(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            vec![folder.clone()]
        }));
        let mut wanted: Vec<Uri> = (0..50).map(|i| uri(&format!("Gone+{i}"), 200)).collect();
        wanted.insert(20, uri("Here", 1));
        let found = local.about(&wanted);
        assert_eq!(found.iter().map(|(uri, t)| (uri, &*t.name)).collect::<Vec<_>>(), [(&wanted[20], "Here")]);
        assert_eq!(looks.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn who_asks_at_the_same_time_shares_the_next_look() {
        let home = tempfile::tempdir().unwrap();
        let (looks, folder) = (Arc::new(AtomicUsize::new(0)), home.path().to_path_buf());
        let count = looks.clone();
        let local = LocalFiles::new(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(200));
            vec![folder.clone()]
        }));
        let start = Barrier::new(8);
        std::thread::scope(|s| {
            for i in 0..8 {
                let (local, start) = (&local, &start);
                s.spawn(move || {
                    start.wait();
                    assert!(local.about(&[uri(&format!("Gone+{i}"), 1)]).is_empty());
                });
            }
        });
        // One began before the others had asked. A third is for a thread that this PC started late.
        let looks = looks.load(Ordering::Relaxed);
        assert!((1..=3).contains(&looks), "{looks}");
    }

    #[test]
    fn what_was_missing_is_found_once_it_is_there() {
        let home = tempfile::tempdir().unwrap();
        let (first, deep) = (home.path().join("Song.wav"), home.path().join("deep"));
        let folder = home.path().to_path_buf();
        let local = LocalFiles::new(Arc::new(move || vec![folder.clone()]));
        let song = uri("Song", 1);
        assert_eq!((local.find(&song), local.about(std::slice::from_ref(&song)).len()), (None, 0));
        // Added, moved, renamed, taken away.
        fs::write(&first, wav(1, &[("INAM", "Song")])).unwrap();
        assert_eq!(local.find(&song).as_ref(), Some(&first));
        fs::create_dir(&deep).unwrap();
        fs::rename(&first, deep.join("Song.wav")).unwrap();
        assert_eq!(local.find(&song), Some(deep.join("Song.wav")));
        fs::rename(deep.join("Song.wav"), deep.join("Other.wav")).unwrap();
        assert_eq!(local.find(&song), Some(deep.join("Other.wav")));
        fs::remove_file(deep.join("Other.wav")).unwrap();
        assert_eq!(local.find(&song), None);
        fs::write(&first, wav(1, &[])).unwrap();
        assert_eq!(local.about(std::slice::from_ref(&song)).len(), 1, "a name that was missing a moment ago");
    }

    /// Somebody else looks through the old folder while it is exchanged for another one.
    #[test]
    fn a_look_that_began_before_is_not_enough() {
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = new.path().join("Song.wav");
        fs::write(&path, wav(1, &[])).unwrap();
        let folder = Arc::new(Mutex::new(old.path().to_path_buf()));
        let (began, begins) = std::sync::mpsc::channel();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let (now, began, goes) = (folder.clone(), Mutex::new(Some(began)), Mutex::new(goes));
        let local = LocalFiles::new(Arc::new(move || {
            let folders = vec![now.lock().unwrap().clone()];
            // Only the first look is held up.
            let first = began.lock().unwrap().take();
            if let Some(began) = first {
                began.send(()).unwrap();
                goes.lock().unwrap().recv().unwrap();
            }
            folders
        }));
        std::thread::scope(|s| {
            let other = s.spawn(|| local.about(&[uri("Gone", 1)]));
            begins.recv().unwrap();
            *folder.lock().unwrap() = new.path().to_path_buf();
            let song = s.spawn(|| local.find(&uri("Song", 1)));
            // Long enough that it has asked and waits.
            std::thread::sleep(Duration::from_millis(100));
            go.send(()).unwrap();
            assert_eq!(song.join().unwrap(), Some(path));
            assert!(other.join().unwrap().is_empty());
        });
    }

    /// The window asks where a song is, and a page goes on in its list, while a slow disk is looked through.
    #[tokio::test]
    async fn a_look_holds_up_nobody_who_does_not_need_it() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("Song.wav"), wav(1, &[])).unwrap();
        let (began, begins) = std::sync::mpsc::channel();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let (folder, slow, goes) = (home.path().to_path_buf(), Arc::new(AtomicBool::new(false)), Mutex::new(goes));
        let held = slow.clone();
        let local = Arc::new(LocalFiles::new(Arc::new(move || {
            if held.load(Ordering::Relaxed) {
                began.send(()).unwrap();
                goes.lock().unwrap().recv().unwrap();
            }
            vec![folder.clone()]
        })));
        assert_eq!(local.page(0, 1).await.total, Some(1));
        slow.store(true, Ordering::Relaxed);
        let asks = local.clone();
        let look = std::thread::spawn(move || asks.about(&[uri("Gone", 1)]).len());
        begins.recv().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let asks = local.clone();
        std::thread::spawn(move || tell.send(asks.path(&uri("Song", 1)).is_some()));
        let there = told.recv_timeout(Duration::from_secs(10));
        let page = tokio::time::timeout(Duration::from_secs(10), local.page(1, 1)).await;
        go.send(()).unwrap();
        assert_eq!((there, page.map(|p| p.total)), (Ok(true), Ok(Some(1))));
        assert_eq!(look.join().unwrap(), 0);
    }

    #[test]
    fn asking_for_many_finds_what_asking_for_each_does() {
        let home = tempfile::tempdir().unwrap();
        for i in 0..12 {
            let tags = [("INAM", format!("Song {}", i % 5)), ("IART", format!("Band {}", i % 2))];
            let tags = tags.each_ref().map(|(key, value)| (*key, value.as_str()));
            fs::write(home.path().join(format!("{i}.wav")), wav(i / 4 * 2, &tags)).unwrap();
        }
        let folder = home.path().to_path_buf();
        let local = LocalFiles::new(Arc::new(move || vec![folder.clone()]));
        let mut wanted = Vec::new();
        for (band, title, seconds) in (0..3).flat_map(|b| (0..6).flat_map(move |t| (0..9).map(move |s| (b, t, s)))) {
            let song = if seconds % 2 == 0 { "Song" } else { "sONG" };
            let address = format!("spotify:local:Band+{band}::{song}+{title}:{seconds}");
            wanted.push(Uri::parse(&address).unwrap());
        }
        wanted.push(Uri::parse("spotify:track:a").unwrap());
        let mut found = local.about(&wanted);
        let files = local.listing();
        let each = |uri: &Uri| Some((uri.clone(), closest(&files, uri).first()?.track.clone()));
        let mut one_by_one: Vec<_> = wanted.iter().filter_map(each).collect();
        assert!(!found.is_empty() && found.len() < wanted.len());
        let name = |(uri, track): &(Uri, Track)| (uri.to_string(), track.uri.to_string());
        found.sort_by_key(name);
        one_by_one.sort_by_key(name);
        assert_eq!(found, one_by_one);
        for (uri, track) in found {
            assert_eq!(local.about(std::slice::from_ref(&uri)), [(uri, track)]);
        }
    }

    /// As a network drive that is gone: whoever asks for the folder waits for a long time.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_folder_that_does_not_answer_holds_up_no_other() {
        let (dead, live) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(dead.path().join("Away.wav"), wav(1, &[])).unwrap();
        fs::write(live.path().join("Here.wav"), wav(1, &[])).unwrap();
        let folders = vec![dead.path().to_path_buf(), live.path().to_path_buf()];
        let (gone, all) = (folders[..1].to_vec(), folders.clone());
        let local = Arc::new(LocalFiles::new(Arc::new(move || folders.clone())));
        let (answer, waits) = std::sync::mpsc::channel::<()>();
        let waits = Mutex::new(waits);
        let search = move |_: &Path, _: &Sign| {
            let _ = waits.lock().unwrap().recv();
            None
        };
        let known = local.known.folders.clone();
        tokio::task::spawn_blocking(move || known.look(&gone, search, |_| {})).await.unwrap();
        let began = Instant::now();
        let names = |page| songs(page).into_iter().map(|t| t.name.to_string()).collect::<Vec<_>>();
        assert_eq!(names(local.page(0, 9).await), ["Here"]);
        assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        // It is there again.
        answer.send(()).unwrap();
        let others = local.clone();
        tokio::task::spawn_blocking(move || while others.known.look(&all, &Arc::default()).len() < 2 {}).await.unwrap();
        assert_eq!(local.page(0, 9).await.total, Some(2));
    }

    #[test]
    fn what_can_be_played_is_known_from_the_last_look() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("Song.wav"), wav(1, &[])).unwrap();
        fs::write(home.path().join("Damaged.mp3"), "no music").unwrap();
        let folders = Arc::new(Mutex::new(vec![home.path().to_path_buf()]));
        let now = folders.clone();
        let local = LocalFiles::new(Arc::new(move || now.lock().unwrap().clone()));
        let asked = [uri("Song", 1), uri("Damaged", 0), uri("Gone", 1)];
        assert_eq!(local.playable(&asked), [true, false, false]);
        fs::write(home.path().join("Gone.wav"), wav(1, &[])).unwrap();
        assert_eq!(local.playable(&asked), [true, false, false], "it does not look each time");
        folders.lock().unwrap().clear();
        assert_eq!(local.playable(&asked), [false; 3], "local files are switched off");
    }

    #[test]
    fn a_look_nobody_waits_for_ends() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("a.wav"), wav(1, &[])).unwrap();
        let local = LocalFiles::new(Arc::new(move || vec![home.path().to_path_buf()]));
        assert!(local.known.look(&local.folders(), &Arc::new(AtomicBool::new(true))).is_empty());
        assert_eq!(local.look().len(), 1);
    }

    /// Only reads. Says how many songs there are and whether this one is, never which.
    /// `GRAVIFY_LOCAL_FOLDER=... GRAVIFY_LOCAL_URI=spotify:local:... cargo test -p gravify-runtime real_folder -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a folder with music and an address"]
    fn a_song_of_a_real_folder_is_found() {
        let of = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let (folder, song) = (PathBuf::from(of("GRAVIFY_LOCAL_FOLDER")), Uri::parse(&of("GRAVIFY_LOCAL_URI")).unwrap());
        let local = LocalFiles::new(Arc::new(move || vec![folder.clone()]));
        let found = (local.find(&song).is_some(), local.about(std::slice::from_ref(&song)).len());
        println!("songs: {}, this one: {found:?}", local.all().len());
        assert_eq!(found, (true, 1));
    }
}
