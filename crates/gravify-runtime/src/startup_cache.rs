//! Disk persistence for startup Home and default Library snapshots so the app paints real content
//! and starts loading cached covers on frame 1 before live API requests return.
//!
//! Snapshots are tagged with their format and a hash of the account username, so they outlive an update of the program. They are
//! written atomically without fsync, and deleted on sign-out or cache clear.

use crate::settings::write_cache_file;
use gravify_model::{HomePage, LibraryItem, LibraryPage, LibrarySortOrder, ListShuffle, ReleaseKind, Uri};
use gravify_state::LibraryView;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SNAPSHOT_FILE: &str = "startup.json";
const MAX_SNAPSHOT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LIBRARY_ITEMS: usize = 200;
/// Goes up when the same words in the file mean something else. A field that is missing makes the file unreadable by
/// itself, and a new one with a default does no harm: the server's answer replaces the page within seconds.
const FORMAT: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotFile {
    format: u32,
    /// See [`tag`]. Older files have the name itself.
    account: String,
    #[serde(default)]
    home: Option<HomePage>,
    #[serde(default)]
    library_order: LibrarySortOrder,
    #[serde(default)]
    library_reversed: bool,
    #[serde(default)]
    library_pin_order: Vec<Uri>,
    /// The folders whose playlists are among the rows.
    #[serde(default)]
    library_expanded: Vec<Uri>,
    /// The songs on this PC are one of the rows.
    #[serde(default)]
    library_local: bool,
    #[serde(default)]
    library: Option<LibraryPage>,
    /// `None` as long as the account was not asked.
    #[serde(default)]
    shuffles: Option<Vec<ListShuffle>>,
}

#[derive(Clone, Debug, Default)]
pub struct StartupSnapshot {
    pub home: Option<HomePage>,
    pub library: Option<(LibraryView, LibraryPage)>,
    pub shuffles: Option<Vec<ListShuffle>>,
}

/// Reads and writes happen under one lock: they arrive from several threads, an older page must not be written over a
/// newer one, and nothing of an account may be written after it signed out.
pub struct StartupCache {
    path: PathBuf,
    state: Mutex<Option<SnapshotFile>>,
}

impl StartupCache {
    pub fn in_dir(dir: &Path) -> Self {
        Self { path: dir.join(SNAPSHOT_FILE), state: Mutex::new(None) }
    }

    /// `account` has signed in: what is known of it goes to `show`, and from now on its pages are kept.
    pub fn sign_in(&self, account: &str, show: impl FnOnce(StartupSnapshot)) {
        if account.is_empty() {
            return;
        }
        let of = tag(account);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.as_ref().is_some_and(|file| file.account == of) {
            return;
        }
        let file = self.read().filter(|f| f.format == FORMAT && (f.account == of || f.account == account));
        let file = file.map(|f| SnapshotFile { account: of.clone(), ..f }).unwrap_or_else(|| {
            // Of somebody else, or of no use.
            let _ = fs::remove_file(&self.path);
            new_file(of)
        });
        let library = file.library.clone().map(|page| {
            let view = LibraryView {
                order: file.library_order,
                reversed: file.library_reversed,
                pin_order: file.library_pin_order.clone().into(),
                expanded: file.library_expanded.clone().into(),
                local: file.library_local,
                ..Default::default()
            };
            (view, page)
        });
        let known = StartupSnapshot { home: file.home.clone(), library, shuffles: file.shuffles.clone() };
        *state = Some(file);
        show(known);
    }

    fn read(&self) -> Option<SnapshotFile> {
        let meta = fs::metadata(&self.path).ok()?;
        if !meta.is_file() || meta.len() > MAX_SNAPSHOT_BYTES {
            return None;
        }
        serde_json::from_slice(&fs::read(&self.path).ok()?).ok()
    }

    pub fn save_home(&self, account: &str, home: HomePage) {
        self.save(account, |file| {
            file.home = Some(home);
            true
        });
    }

    /// Rows that the server could not describe are written as they were before, or not at all. When there are more than a
    /// few of them the page is not kept.
    pub fn save_library(&self, account: &str, view: &LibraryView, mut page: LibraryPage) {
        if !view.filters.is_empty() || !view.text.is_empty() || view.folder.is_some() {
            return;
        }
        let odd = page.items.iter().filter(|item| item.incomplete).count();
        if odd * 10 > page.items.len() {
            return;
        }
        page.items.truncate(MAX_LIBRARY_ITEMS);
        self.save(account, |file| {
            file.library_order = view.order;
            file.library_reversed = view.reversed;
            file.library_pin_order = view.pin_order.to_vec();
            file.library_expanded = view.expanded.to_vec();
            file.library_local = view.local;
            // The page does not say what kind of release an album is. That was asked for on the side last time.
            let before = file.library.take().map(|page| page.items).unwrap_or_default();
            if odd > 0 {
                let known: HashMap<&Uri, &LibraryItem> = before.iter().map(|item| (&item.uri, item)).collect();
                page.items.retain_mut(|item| {
                    if item.incomplete {
                        let Some(known) = known.get(&item.uri).filter(|known| !known.incomplete) else { return false };
                        *item =
                            LibraryItem { pinned: item.pinned, folder_depth: item.folder_depth, ..(*known).clone() };
                    }
                    true
                });
            }
            let kinds = before.into_iter().filter_map(|item| Some((item.uri, item.release_kind?))).collect();
            put_kinds(&mut page, &kinds);
            file.library = Some(page);
            true
        });
    }

    /// Singles and EPs of the library are called so in the first picture of the next start.
    pub fn save_kinds(&self, account: &str, kinds: &HashMap<Uri, ReleaseKind>) {
        self.save(account, |file| file.library.as_mut().is_some_and(|page| put_kinds(page, kinds)));
    }

    /// All choices that the account has, if they came, and then those that were made here. The newest one is first.
    pub fn save_shuffles(&self, account: &str, all: Option<Vec<ListShuffle>>, chosen: Vec<ListShuffle>) {
        self.save(account, |file| {
            file.shuffles = all.or(file.shuffles.take());
            let Some(known) = &mut file.shuffles else { return false };
            for one in chosen {
                known.retain(|k| k.list != one.list);
                known.insert(0, one);
            }
            known.truncate(gravify_model::shuffle::MOST);
            true
        });
    }

    /// `change` answers whether there is something to write.
    fn save(&self, account: &str, change: impl FnOnce(&mut SnapshotFile) -> bool) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(file) = state.as_mut().filter(|file| file.account == tag(account)) else { return };
        if !change(file) {
            return;
        }
        if let Some(bytes) = fit(file) {
            // Windows does not replace a file that somebody has open, a virus scanner for example.
            for _ in 0..20 {
                match write_cache_file(&self.path, &bytes) {
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    _ => break,
                }
            }
        }
    }

    /// The user empties the cache. What arrives later is kept again.
    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(file) = state.as_mut() {
            *file = new_file(std::mem::take(&mut file.account));
        }
        let _ = fs::remove_file(&self.path);
    }

    pub fn sign_out(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = None;
        let _ = fs::remove_file(&self.path);
    }
}

/// The file as it is written. What is too large to be read at the next start loses its end: the first picture shows the
/// top of Home.
fn fit(file: &mut SnapshotFile) -> Option<Vec<u8>> {
    loop {
        let bytes = serde_json::to_vec(file).ok()?;
        if bytes.len() as u64 <= MAX_SNAPSHOT_BYTES {
            return Some(bytes);
        }
        match &mut file.home {
            Some(home) if home.sections.len() > 1 => home.sections.truncate(home.sections.len() / 2),
            Some(_) => file.home = None,
            None => file.library.take().map(drop)?,
        }
    }
}

/// Answers whether one of them was new.
fn put_kinds(page: &mut LibraryPage, kinds: &HashMap<Uri, ReleaseKind>) -> bool {
    let mut news = false;
    for item in page.items.iter_mut().filter(|item| item.release_kind.is_none()) {
        item.release_kind = kinds.get(&item.uri).copied();
        news |= item.release_kind.is_some();
    }
    news
}

/// Whose file it is, without the name in it. The file is not encrypted.
fn tag(account: &str) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, format!("gravify startup {account}").as_bytes());
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn new_file(account: String) -> SnapshotFile {
    SnapshotFile {
        format: FORMAT,
        account,
        home: None,
        library_order: LibrarySortOrder::default(),
        library_reversed: false,
        library_pin_order: Vec::new(),
        library_expanded: Vec::new(),
        library_local: false,
        library: None,
        shuffles: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::HomeSection;

    fn home(title: &str) -> HomePage {
        HomePage { sections: vec![HomeSection { title: title.into(), ..Default::default() }], ..Default::default() }
    }

    fn known(cache: &StartupCache, account: &str) -> StartupSnapshot {
        let mut known = None;
        cache.sign_in(account, |snapshot| known = Some(snapshot));
        known.unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_somebody_reads_just_then_is_written_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let cache = StartupCache::in_dir(dir.path());
        cache.sign_in("alice", |_| ());
        let section = |title: &str| HomeSection { title: title.into(), ..Default::default() };
        let page = |title: &str| HomePage { sections: vec![section(title)], ..Default::default() };
        cache.save_home("alice", page("Old"));
        let reader = fs::File::open(&cache.path).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| cache.save_home("alice", page("New")));
            std::thread::sleep(std::time::Duration::from_millis(40));
            drop(reader);
        });
        assert!(fs::read_to_string(&cache.path).unwrap().contains("New"));
    }

    #[test]
    fn what_was_shown_last_is_known_at_the_next_start_and_only_to_the_same_account() {
        let dir = tempfile::tempdir().unwrap();
        let start = || StartupCache::in_dir(dir.path());
        let order = LibrarySortOrder::Alphabetical;
        let view = LibraryView { order, reversed: true, local: true, ..Default::default() };
        let items = vec![LibraryItem { name: "Mix".into(), ..Default::default() }];
        let page = LibraryPage { items, total_count: 1, ..Default::default() };

        let cache = start();
        assert!(known(&cache, "alice").home.is_none());
        cache.save_home("alice", home("old"));
        cache.save_library("alice", &view, page.clone());
        cache.save_home("alice", home("new"));

        let snapshot = known(&start(), "alice");
        assert_eq!(snapshot.home, Some(home("new")));
        assert_eq!(snapshot.library, Some((view, page)));

        cache.clear();
        assert!(known(&start(), "alice").home.is_none());
        cache.save_home("alice", home("after"));
        assert!(known(&start(), "alice").home.is_some(), "an emptied cache fills again");

        assert!(known(&start(), "bob").home.is_none());
        assert!(!dir.path().join(SNAPSHOT_FILE).exists(), "nothing of the other account stays");
    }

    #[test]
    fn one_row_that_cannot_be_described_does_not_keep_the_library_of_the_last_start_old() {
        let dir = tempfile::tempdir().unwrap();
        let view = LibraryView::default();
        let page = |names: &[&str]| {
            let row = |(i, name): (usize, &&str)| LibraryItem {
                uri: Uri::playlist(&i.to_string()),
                name: (*name).into(),
                incomplete: name.is_empty(),
                ..Default::default()
            };
            let items: Vec<_> = names.iter().enumerate().map(row).collect();
            LibraryPage { total_count: items.len() as u64, items, ..Default::default() }
        };
        let names = || {
            let (_, page) = known(&StartupCache::in_dir(dir.path()), "alice").library.unwrap();
            assert!(page.items.iter().all(|item| !item.incomplete));
            page.items.iter().map(|item| item.name.to_string()).collect::<Vec<_>>().join(" ")
        };
        let cache = StartupCache::in_dir(dir.path());
        known(&cache, "alice");
        cache.save_library("alice", &view, page(&["a", "b", "c", "d", "e", "f", "g", "h", "i", ""]));
        assert_eq!(names(), "a b c d e f g h i", "the last one was never known");
        cache.save_library("alice", &view, page(&["", "B", "C", "D", "E", "F", "G", "H", "I", "J"]));
        assert_eq!(names(), "a B C D E F G H I J");
        // A server in trouble has nothing for the next start.
        cache.save_library("alice", &view, page(&["", "", "x", "x", "x", "x", "x", "x", "x", "x"]));
        assert_eq!(names(), "a B C D E F G H I J");
    }

    #[test]
    fn the_shuffle_of_each_list_is_known_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let start = || StartupCache::in_dir(dir.path());
        let one = |id, on| ListShuffle { list: Uri::playlist(id), on: Some(on), smart: Some(false) };
        let cache = start();
        known(&cache, "alice");
        cache.save_shuffles("alice", None, vec![one("a", true)]);
        assert_eq!(known(&start(), "alice").shuffles, None, "one press does not say what the others are");
        cache.save_shuffles("alice", Some(vec![one("a", false), one("b", true)]), vec![]);
        cache.save_shuffles("alice", None, vec![one("b", false), one("c", true)]);
        cache.save_home("alice", home("new"));
        let kept = known(&start(), "alice").shuffles;
        assert_eq!(kept, Some(vec![one("c", true), one("b", false), one("a", false)]));
        assert_eq!(known(&start(), "bob").shuffles, None);
    }

    #[test]
    fn the_kinds_of_saved_albums_are_known_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let view = LibraryView::default();
        let album = |id| LibraryItem { uri: Uri::album(id), ..Default::default() };
        let page = LibraryPage { items: vec![album("a"), album("b")], total_count: 2, ..Default::default() };
        let kinds = |cache: &StartupCache| {
            let items = known(cache, "alice").library.unwrap().1.items;
            items.iter().map(|item| item.release_kind).collect::<Vec<_>>()
        };
        let cache = StartupCache::in_dir(dir.path());
        known(&cache, "alice");
        cache.save_library("alice", &view, page.clone());
        cache.save_kinds("alice", &[(Uri::album("b"), ReleaseKind::Ep)].into());
        assert_eq!(kinds(&StartupCache::in_dir(dir.path())), [None, Some(ReleaseKind::Ep)]);
        // The next page of the server says nothing about it.
        cache.save_library("alice", &view, page);
        assert_eq!(kinds(&StartupCache::in_dir(dir.path())), [None, Some(ReleaseKind::Ep)]);
    }

    #[test]
    fn a_file_from_before_has_the_name_and_loses_it_with_the_next_page() {
        let dir = tempfile::tempdir().unwrap();
        let file = SnapshotFile { home: Some(home("old")), ..new_file("alice".into()) };
        fs::write(dir.path().join(SNAPSHOT_FILE), serde_json::to_vec(&file).unwrap()).unwrap();
        let cache = StartupCache::in_dir(dir.path());
        assert_eq!(known(&cache, "alice").home, Some(home("old")));
        cache.save_home("alice", home("new"));
        assert!(!fs::read_to_string(dir.path().join(SNAPSHOT_FILE)).unwrap().contains("alice"));
        assert_eq!(known(&StartupCache::in_dir(dir.path()), "alice").home, Some(home("new")));
    }

    #[test]
    fn a_huge_home_is_cut_so_that_the_next_start_can_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = StartupCache::in_dir(dir.path());
        known(&cache, "alice");
        cache.save_library("alice", &LibraryView::default(), LibraryPage::default());
        let mut huge = home(&"x".repeat(1 << 20));
        huge.sections = vec![huge.sections[0].clone(); 40];
        cache.save_home("alice", huge);
        let snapshot = known(&StartupCache::in_dir(dir.path()), "alice");
        assert_eq!(snapshot.home.unwrap().sections.len(), 10);
        assert!(snapshot.library.is_some());
        cache.save_home("alice", home(&"x".repeat(17 << 20)));
        let snapshot = known(&StartupCache::in_dir(dir.path()), "alice");
        assert!(snapshot.home.is_none() && snapshot.library.is_some());
    }

    #[test]
    fn open_folders_belong_to_the_view_that_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let cache = StartupCache::in_dir(dir.path());
        known(&cache, "alice");
        let view = LibraryView { expanded: vec![Uri::folder("alice", "f")].into(), ..Default::default() };
        cache.save_library("alice", &view, LibraryPage::default());
        assert_eq!(known(&StartupCache::in_dir(dir.path()), "alice").library.unwrap().0, view);
    }

    #[test]
    fn a_page_that_is_late_is_not_written_after_the_account_signed_out() {
        let dir = tempfile::tempdir().unwrap();
        let cache = StartupCache::in_dir(dir.path());
        known(&cache, "alice");
        cache.save_home("alice", home("hers"));
        cache.sign_out();
        cache.save_home("alice", home("late"));
        assert!(!dir.path().join(SNAPSHOT_FILE).exists());
        assert!(known(&cache, "bob").home.is_none());
        cache.save_home("alice", home("later still"));
        assert!(!dir.path().join(SNAPSHOT_FILE).exists());
    }

    #[test]
    fn a_damaged_file_or_one_of_another_format_is_no_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SNAPSHOT_FILE);
        let cache = StartupCache::in_dir(dir.path());
        known(&cache, "alice");
        cache.save_home("alice", home("mine"));
        let whole = fs::read_to_string(&path).unwrap();
        assert!(!whole.contains(env!("CARGO_PKG_VERSION")), "an update must not empty the first picture");
        let format = format!("\"format\":{FORMAT}");
        assert!(whole.contains(&format));
        for broken in [whole.replace(&format, "\"format\":0"), whole[..whole.len() / 2].into(), String::new()] {
            fs::write(&path, broken).unwrap();
            let next = StartupCache::in_dir(dir.path());
            assert!(known(&next, "alice").home.is_none());
            next.save_home("alice", home("again"));
            assert!(known(&StartupCache::in_dir(dir.path()), "alice").home.is_some());
        }
    }
}
