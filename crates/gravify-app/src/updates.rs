//! Newer versions, from the start of the program to its end. What may be put in place decides `gravify-setup`. Here is
//! when it happens: before the window opens, when the user asks for it, or at the next start.

mod window;

use crate::places::Places;
use crate::platform::Program;
use gravify_runtime::{Settings, SettingsFile};
use gravify_setup::feed::Source;
use gravify_setup::folder::{Folder, Ready};
use gravify_setup::swap::{self, Swapped};
use gravify_setup::updater::{replaces_itself, AtStart, Patience, Phase, Setup, Status, Trouble};
use gravify_setup::{install, package, Channel, Kind, Updater, Version, BUILD};
use gravify_state::settings::{Renewal, UpdateChannel};
use gravify_ui::shell::{Progress, Release};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Open this version, whatever is known about newer ones.
const AS_IT_IS: &str = "--no-update";
/// The program before this one starts it and is about to end.
const UPDATED: &str = "--updated";
/// How often and how long the files of the version before are tried: it may still be ending.
const TIDY: (u32, Duration) = (40, Duration::from_millis(250));

#[derive(Clone)]
pub struct Updates {
    /// The file that is replaced.
    exe: PathBuf,
    folder: Folder,
    settings: PathBuf,
    platform: Option<&'static str>,
    current: Version,
    source: Source,
    key: [u8; 32],
    /// The version that the user wants and that is ready.
    wanted: Arc<OnceLock<Version>>,
}

impl Updates {
    /// `None` for builds that nobody has published.
    pub fn find(exe: &Path, kind: &Kind, places: &Places) -> Option<Self> {
        let (source, key) = published(exe)?;
        let image = crate::platform::common::own_image(exe);
        Some(Self {
            platform: package::platform(image.is_some()).filter(|_| *kind != Kind::Setup),
            exe: image.unwrap_or_else(|| exe.to_owned()),
            folder: Folder::new(places.updates()),
            settings: places.settings.clone(),
            current: Version::parse(BUILD)?,
            source,
            key,
            wanted: Arc::default(),
        })
    }

    /// How this copy becomes a newer one. Builds that nobody has published do not look for one.
    pub fn renewal(updates: Option<&Self>) -> Renewal {
        match updates {
            None => Renewal::Elsewhere,
            Some(own) if replaces_itself(&own.exe, own.platform) => Renewal::Itself,
            Some(_) => Renewal::ByHand,
        }
    }

    /// Whether the version before this one waits to see if this one works. It comes back when this one ends.
    pub fn on_trial(&self) -> bool {
        self.folder.state().attempt.is_some_and(|v| v == self.current)
    }

    fn setup(&self, settings: &Settings) -> Setup {
        Setup {
            exe: self.exe.clone(),
            folder: self.folder.clone(),
            current: self.current.clone(),
            platform: self.platform,
            source: self.source.clone(),
            key: self.key,
            channel: self.channel(settings),
            automatic: settings.automatic_updates,
            patience: Patience::default(),
            client: gravify_api::proxy::client,
        }
    }

    pub fn channel(&self, settings: &Settings) -> Channel {
        match settings.update_channel {
            Some(UpdateChannel::Stable) => Channel::Stable,
            Some(UpdateChannel::Nightly) => Channel::Nightly,
            None => Channel::of(&self.current),
        }
    }

    /// Before anything of the program is there. Gives `program` back when this version opens.
    pub fn before(&self, program: Program) -> Option<Program> {
        // Nearly every start ends here, after one small file was read.
        let known = self.folder.state().seen.and_then(|s| s.release).is_some_and(|r| r.version != self.current);
        if !known || std::env::args().any(|a| a == AS_IT_IS) {
            return Some(program);
        }
        let settings = Settings::load(&self.settings).settings;
        let setup = self.setup(&settings);
        match (setup.at_start(), program.shows_window()) {
            (AtStart::Open, _) | (AtStart::Load(_), false) => return Some(program),
            // It starts with the computer and nobody looks.
            (AtStart::Swap(ready), false) => {
                program.end(&[]);
                self.exchange(&ready, &passed_on());
            }
            (AtStart::Swap(ready), true) => window::open(self, &settings, setup, program, Some(ready)),
            (AtStart::Load(_), true) => {
                gravify_runtime::choose_proxy(&self.settings, &settings.proxy);
                window::open(self, &settings, setup, program, None);
            }
        }
        None
    }

    /// Looks in the background from now on. `tell` is called after each change.
    pub fn start(&self, settings: &Settings, tell: impl Fn() + Send + Sync + 'static) -> Option<Updater> {
        let updater = Updater::start(self.setup(settings));
        updater
            .as_ref()
            .map(|u| u.on_change(tell))
            .map_err(|e| gravify_log::trouble!("app", "Updates are not available: {e}"))
            .ok()?;
        updater.ok()
    }

    /// The first answer has come before the window. Another process shows the window of the update, because one process
    /// has only one of them. Returns only when that does not make sense.
    pub fn in_time(&self, settings: &Settings, end: impl FnOnce()) {
        let as_it_is = std::env::args().any(|a| a == AS_IT_IS || a == UPDATED || a == "--minimized");
        if as_it_is || self.setup(settings).at_start() == AtStart::Open {
            return;
        }
        // It waits until this one has ended.
        match start(&self.exe, &passed_on(), Some(UPDATED)) {
            Ok(_) => {
                end();
                std::process::exit(0);
            }
            Err(e) => gravify_log::trouble!("app", "gravify could not start again: {e}"),
        }
    }

    /// The first picture is there.
    pub fn arrived(&self) {
        let (exe, folder) = (self.exe.clone(), self.folder.clone());
        std::thread::spawn(move || {
            let updated = folder.state().attempt.is_some();
            swap::arrived(&folder);
            if updated {
                install::renew_licenses(&exe, &gravify_ui::dialogs::third_party());
                #[cfg(windows)]
                if let Some(target) = gravify_setup::Target::current_user() {
                    target.updated(&exe, BUILD);
                }
            }
            for _ in 0..TIDY.0 {
                if install::tidy(&exe) {
                    break;
                }
                std::thread::sleep(TIDY.1);
            }
        });
    }

    /// [`Self::after`] puts the new version in place.
    pub fn want(&self, version: Version) {
        let _ = self.wanted.set(version);
    }

    /// When nothing of the program runs any more.
    pub fn after(&self) {
        let Some(wanted) = self.wanted.get() else { return };
        // What this start was asked for is long done. Only who it is stays.
        let args: Vec<String> = passed_on().into_iter().filter(|a| a.starts_with("--mu=")).collect();
        match self.waiting(wanted) {
            Some(ready) => self.exchange(&ready, &args),
            None => self.open(&args),
        }
    }

    /// The program that waits, if it is `version` or has become a newer one since.
    fn waiting(&self, version: &Version) -> Option<Ready> {
        self.folder.ready_since(version, &self.exe, &self.key, self.platform?)
    }

    /// Stays until the new version is there, and opens this one again when it does not come.
    fn exchange(&self, ready: &Ready, args: &[String]) {
        let done = swap::swap(&self.exe, ready, &self.folder, swap::PATIENCE, |exe| start(exe, args, Some(UPDATED)));
        if done != Swapped::Done {
            self.open(args);
        }
    }

    fn open(&self, args: &[String]) {
        if let Err(e) = start(&self.exe, args, Some(AS_IT_IS)) {
            gravify_log::trouble!("app", "gravify could not start again: {e}");
        }
    }

    /// What the interface shows.
    pub fn describe(&self, status: &Status) -> Release {
        let (progress, next) = match &status.phase {
            Phase::Current => (Progress::Current, None),
            Phase::Looking => (Progress::Looking, None),
            Phase::Loading { version, percent } => (Progress::Loading(*percent), Some(version)),
            Phase::Ready(version) => (Progress::Ready, Some(version)),
            Phase::Page { version, .. } => (Progress::Page, Some(version)),
            Phase::Trouble(why) => (Progress::Failed(words(*why)), None),
        };
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_secs());
        Release {
            running: BUILD.into(),
            next: next.map(Version::to_string).unwrap_or_default(),
            progress,
            checked: status.checked.map(|at| now.saturating_sub(at) / 60),
        }
    }
}

fn words(why: Trouble) -> &'static str {
    match why {
        Trouble::Offline => "GitHub could not be reached",
        Trouble::TooOften => "GitHub has had too many questions from this network. The next check is in an hour.",
        Trouble::Server => "GitHub gave no useful answer",
        Trouble::Damaged => "The download was damaged and has been deleted",
        Trouble::NoSpace => "There is not enough space for the update",
        Trouble::Locked => "The update could not be written",
        Trouble::DidNotStart => "The newer version did not start, so this one is back",
    }
}

/// Where updates come from, and whose they have to be.
fn published(exe: &Path) -> Option<(Source, [u8; 32])> {
    #[cfg(feature = "silent")]
    {
        let _ = exe;
        let key = package::hex::read(&std::env::var("GRAVIFY_UPDATE_KEY").ok()?)?;
        Some((Source::local(&std::env::var("GRAVIFY_UPDATE_FEED").ok()?)?, key))
    }
    #[cfg(not(feature = "silent"))]
    {
        // Cargo keeps `deps` beside what it has built.
        let from_cargo = cfg!(debug_assertions) || exe.with_file_name("deps").is_dir();
        (!from_cargo).then(|| (Source::default(), gravify_setup::PUBLIC_KEY))
    }
}

/// The arguments of this start that the next one needs as well.
fn passed_on() -> Vec<String> {
    std::env::args().skip(1).filter(|a| a != UPDATED && a != AS_IT_IS).collect()
}

fn start(exe: &Path, args: &[String], flag: Option<&str>) -> std::io::Result<Child> {
    Command::new(exe).args(args).args(flag).spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updates(dir: &Path) -> Updates {
        Updates {
            exe: dir.join("gravify.exe"),
            folder: Folder::new(dir.join("update")),
            settings: dir.join("settings.json"),
            platform: Some("windows-x86_64"),
            current: Version::parse("0.2.0").unwrap(),
            source: Source::default(),
            key: [0; 32],
            wanted: Arc::default(),
        }
    }

    #[test]
    fn only_the_version_that_is_tried_ends_without_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let updates = updates(dir.path());
        assert!(!updates.on_trial());
        updates.folder.change(|s| s.attempt = Version::parse("0.3.0")).unwrap();
        assert!(!updates.on_trial());
        updates.folder.change(|s| s.attempt = Version::parse("0.2.0")).unwrap();
        assert!(updates.on_trial());
    }

    #[test]
    fn only_a_copy_with_a_package_and_a_folder_for_it_replaces_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut own = updates(dir.path());
        assert_eq!(Updates::renewal(Some(&own)), Renewal::Itself);
        own.exe = dir.path().join("not there").join("gravify.exe");
        assert_eq!(Updates::renewal(Some(&own)), Renewal::ByHand, "nothing can be written there");
        // macOS and ARM have no package.
        own = Updates { platform: None, ..updates(dir.path()) };
        assert_eq!(Updates::renewal(Some(&own)), Renewal::ByHand);
        assert_eq!(Updates::renewal(None), Renewal::Elsewhere);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "it leaves nothing behind");
    }

    #[test]
    fn a_build_follows_its_own_channel_until_the_user_chooses() {
        let dir = tempfile::tempdir().unwrap();
        let mut own = updates(dir.path());
        let mut settings = Settings::default();
        assert_eq!(own.channel(&settings), Channel::Stable);
        own.current = Version::parse("0.2.0-nightly.202612300100").unwrap();
        assert_eq!(own.channel(&settings), Channel::Nightly);
        settings.update_channel = Some(UpdateChannel::Stable);
        assert_eq!(own.channel(&settings), Channel::Stable);
    }

    #[test]
    fn the_interface_hears_what_there_is() {
        let dir = tempfile::tempdir().unwrap();
        let own = updates(dir.path());
        let version = Version::parse("0.3.0").unwrap();
        let said = |phase| own.describe(&Status { phase, checked: Some(0) });
        assert_eq!(said(Phase::Current).progress, Progress::Current);
        let loading = said(Phase::Loading { version: version.clone(), percent: 40 });
        assert_eq!((loading.progress, &*loading.next), (Progress::Loading(40), "0.3.0"));
        assert_eq!(said(Phase::Page { version, url: String::new() }).progress, Progress::Page);
        assert!(matches!(said(Phase::Trouble(Trouble::NoSpace)).progress, Progress::Failed(_)));
    }

    #[test]
    fn a_build_from_the_sources_does_not_look() {
        #[cfg(not(feature = "silent"))]
        assert!(published(&std::env::current_exe().unwrap()).is_none());
    }
}
