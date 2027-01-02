//! Asks the real desktop whether it has taken what we gave it. Not part of the usual tests, because it puts an icon, a
//! button and a song on the desktop of whoever runs it for a few seconds:
//!
//! `cargo test -p gravify-app --features silent -- --ignored on_the_desktop`
//!
//! It takes no focus, sends no input, makes no sound, and removes what it has made.

use super::icon::Icon;
use super::now::tests::{app, report};
use super::now::{Now, Press, Way};
use super::taskbar::{self, Recent, Toolbar};
use super::thread::{Setup, Tell, Thread, Wishes, COVER};
use super::{registry, window, Ask, Asker};
use ::windows::core::{w, Interface, HSTRING};
use ::windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use ::windows::Media::MediaPlaybackAutoRepeatMode;
use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use ::windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_RelaunchIconResource;
use ::windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, STGM_READ};
use ::windows::Win32::System::Com::{IPersistFile, COINIT_APARTMENTTHREADED};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::Shell::Common::IObjectArray;
use ::windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use ::windows::Win32::UI::Shell::{
    DestinationList, ICustomDestinationList, IShellLinkW, SetCurrentProcessExplicitAppUserModelID, ShellLink,
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, THBN_CLICKED,
};
use ::windows::Win32::UI::WindowsAndMessaging::*;
use ::windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};
use gravify_model::{ArtistRef, Image, ImageSet, PlaylistItemContent, Uri};
use gravify_runtime::Autostart;
use gravify_state::player::Playing;
use gravify_state::Repeat;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime};

const APP: &str = "LoreanXavier.gravify.DesktopTest";
const CLASS: &str = "GravifyMessages_DesktopTest";
const COVER_URL: &str = "https://invented.example/cover";
const ALBUM: &str = "An invented album for the list";

static BUTTONS: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn plain(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) } {
        BUTTONS.fetch_add(1, Ordering::Relaxed);
    }
    unsafe { DefWindowProcW(window, m, w, l) }
}

fn make_window() -> HWND {
    unsafe {
        let module = GetModuleHandleW(None).unwrap().into();
        let name = w!("GravifyDesktopTest");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(plain),
            hInstance: module,
            lpszClassName: name,
            ..Default::default()
        });
        let style = WS_OVERLAPPEDWINDOW;
        CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_APPWINDOW, name, name, style, 40, 40, 320, 200, None, None, None, None)
            .unwrap()
    }
}

/// Lets the window get its messages until `done` or for a few seconds. Returns what `done` last said.
fn until(mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        if done() {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `join` would keep this thread from its messages, and the answer may be one of them.
macro_rules! wait {
    ($operation:expr) => {{
        let operation = $operation.unwrap();
        until(|| operation.Status().unwrap().0 != 0);
        operation.GetResults()
    }};
}

fn tray_icon_is_there(helper: HWND) -> bool {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: helper,
        uID: 1,
        ..Default::default()
    };
    unsafe { Shell_NotifyIconGetRect(&id) }.is_ok_and(|r: RECT| r.right > r.left)
}

fn lists_are_switched_off() -> bool {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    registry::read_number(key, "Start_TrackDocs") == Some(0)
}

/// Lists on taskbar buttons that were written since `start` and have `text` in them.
fn jump_lists(start: SystemTime, text: &str) -> usize {
    let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let dir = PathBuf::from(std::env::var_os("APPDATA").unwrap()).join(r"Microsoft\Windows\Recent\CustomDestinations");
    let new = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.modified().unwrap() >= start));
    new.filter(|e| std::fs::read(e.path()).is_ok_and(|b| b.windows(text.len()).any(|w| w == text))).count()
}

/// Only the test's own. Of the others not even the title is read.
fn session(manager: &Manager) -> Option<Session> {
    manager.GetSessions().ok()?.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|id| id == APP))
}

fn relaunch_icon(window: HWND) -> String {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).unwrap();
        store.GetValue(&PKEY_AppUserModel_RelaunchIconResource).unwrap().to_string()
    }
}

fn shortcut_icon(at: &Path) -> String {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        link.cast::<IPersistFile>().unwrap().Load(&HSTRING::from(at), STGM_READ).unwrap();
        let (mut path, mut index) = ([0u16; 1024], 0);
        link.GetIconLocation(&mut path, &mut index).unwrap();
        String::from_utf16_lossy(&path[..path.iter().position(|c| *c == 0).unwrap()])
    }
}

fn song(id: &str) -> Now {
    let mut report = report(id);
    let Some(PlaylistItemContent::Track(mut track)) = report.playing.as_ref().map(|p| p.item.clone()) else { panic!() };
    track.artists = [ArtistRef { uri: Uri::artist("a"), name: "Nobody".into() }].into();
    track.images = ImageSet::from_vec(vec![Image::new(COVER_URL, Some(COVER), Some(COVER))]);
    let playing = report.playing.as_deref().unwrap().clone();
    report.playing = Some(Arc::new(Playing { item: PlaylistItemContent::Track(track), ..playing }));
    report.allowed.shuffle = true;
    Now::of(&app(report), 0.0)
}

#[test]
#[ignore = "shows itself on the desktop"]
fn on_the_desktop() {
    let start = SystemTime::now();
    let in_front = unsafe { GetForegroundWindow() };
    let dir = std::env::temp_dir().join(format!("gravify-desktop-{}", std::process::id()));
    let shortcuts = dir.join("shortcuts");
    std::fs::create_dir_all(&shortcuts).unwrap();
    let exe = std::env::current_exe().unwrap();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP)).unwrap();
    }
    let shortcut = shortcuts.join("gravify.lnk");
    gravify_setup::shortcut::write(&shortcut, &exe, APP).unwrap();

    let (to, asked) = mpsc::channel();
    let ask = Asker { to, wake: Arc::new(|| {}) };
    let controls = Arc::new(AtomicBool::new(false));
    let setup = Setup {
        app: APP.into(),
        exe: exe.display().to_string(),
        class: CLASS.into(),
        dir: dir.clone(),
        shortcuts: vec![shortcuts],
        quiet: true,
        hardware: true,
        registers: false,
        covers: Box::new(|url| {
            (url == COVER_URL).then(|| include_bytes!("../../../../assets/icon/gravify.png").to_vec())
        }),
    };
    let thread = Thread::start(setup, ask.clone(), controls.clone()).unwrap();
    let tell = |news| thread.teller.tell(news);
    let wishes = |icon| {
        let (autostart, links) = (Autostart::Off, false);
        Tell::Wishes(Wishes { controls: true, toasts: true, icon, autostart, links, language: Default::default() })
    };
    let main = make_window();
    window::attach(main, ask, thread.teller.clone(), true, true);
    tell(wishes(Icon::Gravify));
    tell(Tell::Window(main.0 as isize));
    let _ = unsafe { ShowWindow(main, SW_SHOWNOACTIVATE) };
    let mut toolbar = Toolbar::new();

    // The taskbar.
    assert!(until(|| BUTTONS.load(Ordering::Relaxed) > 0), "no button on the taskbar");
    toolbar.added(main, &song("a"));
    assert!(toolbar.is_there(), "the taskbar refused the buttons");
    for id in 1..=4 {
        unsafe { SendMessageW(main, WM_COMMAND, Some(WPARAM((THBN_CLICKED << 16 | id) as usize)), None) };
    }
    let mut asks: Vec<Ask> = Vec::new();
    until(|| {
        asks.extend(asked.try_iter());
        asks.len() >= 4
    });
    assert_eq!(
        asks,
        [Press::Like, Press::Previous, Press::PlayPause, Press::Next].map(|p| Ask::Press(p, Way::Controls))
    );

    // The list on its button.
    let recent = |uri, name: &str| Recent { uri, name: name.into() };
    tell(Tell::Recents(vec![recent(Uri::album("b"), "Another one"), recent(Uri::album("a"), ALBUM)]));
    if lists_are_switched_off() {
        println!("The user wants no lists of recent things in Windows, so there is none");
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(jump_lists(start, ALBUM), 0);
    } else {
        assert!(until(|| jump_lists(start, ALBUM) == 1), "no list");
        assert_eq!(jump_lists(start, "--uri=spotify:album:a"), 1);
    }
    // The same entries as tasks, which nobody switches off, in a list of their own.
    unsafe {
        let other = format!("{APP}.Tasks");
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER).unwrap();
        list.SetAppID(&HSTRING::from(&other)).unwrap();
        let _: IObjectArray = list.BeginList(&mut 0).unwrap();
        let tasks = "Entries as tasks";
        let entry = recent(Uri::album("t"), tasks);
        list.AddUserTasks(&taskbar::entries(&exe.display().to_string(), &exe, &[&entry]).unwrap()).unwrap();
        list.CommitList().unwrap();
        assert_eq!((jump_lists(start, tasks), jump_lists(start, "--uri=spotify:album:t")), (1, 1));
        taskbar::delete_jump_list(&other);
        assert_eq!(jump_lists(start, tasks), 0);
    }

    // The menu of the window.
    unsafe {
        let menu = GetSystemMenu(main, false);
        SendMessageW(main, WM_INITMENU, Some(WPARAM(menu.0 as usize)), None);
        assert_ne!(GetMenuState(menu, 0x0100, MF_BYCOMMAND) & MF_CHECKED.0, 0);
    }

    // The icon, everywhere at once.
    let helper = unsafe { FindWindowW(&HSTRING::from(CLASS), None) }.unwrap();
    let worn = |which: u32| unsafe { SendMessageW(main, WM_GETICON, Some(WPARAM(which as usize)), None) }.0;
    assert!(until(|| tray_icon_is_there(helper)), "no icon next to the clock");
    assert!(until(|| worn(ICON_SMALL) != 0 && worn(ICON_BIG) != 0 && relaunch_icon(main).contains(".ico")));
    let before = (worn(ICON_SMALL), worn(ICON_BIG), relaunch_icon(main), shortcut_icon(&shortcut));
    assert_eq!(format!("{},0", before.3), before.2);
    tell(wishes(Icon::Spotify));
    let changed = until(|| {
        worn(ICON_SMALL) != before.0
            && worn(ICON_BIG) != before.1
            && relaunch_icon(main) != before.2
            && shortcut_icon(&shortcut) != before.3
    });
    assert!(changed, "the icon has not changed everywhere");
    assert_eq!(format!("{},0", shortcut_icon(&shortcut)), relaunch_icon(main));
    assert!(Path::new(&shortcut_icon(&shortcut)).exists() && tray_icon_is_there(helper));

    // A new taskbar has no icon of ours.
    unsafe {
        let data =
            NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: helper, uID: 1, ..Default::default() };
        assert!(Shell_NotifyIconW(NIM_DELETE, &data).as_bool());
        assert!(!tray_icon_is_there(helper));
        // Only to our own window, and sent as Explorer does. Everybody would get it from there.
        SendNotifyMessageW(helper, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0)).unwrap();
    }
    assert!(until(|| tray_icon_is_there(helper)), "the icon has not come back");

    // The song.
    let manager = wait!(Manager::RequestAsync()).unwrap();
    assert!(session(&manager).is_none(), "a session without a song");
    let now = song("a");
    tell(Tell::Now(Box::new(now.clone())));
    tell(Tell::Cover(COVER_URL.into()));
    let mut found = None;
    until(|| {
        found = session(&manager)
            .filter(|s| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|p| p == Status::Playing));
        found.is_some()
    });
    let session = found.expect("Windows does not know of the song");
    assert!(controls.load(Ordering::Relaxed));
    let mut told = None;
    until(|| {
        told = wait!(session.TryGetMediaPropertiesAsync()).ok();
        told.as_ref().is_some_and(|p| p.Thumbnail().is_ok())
    });
    let told = told.unwrap();
    assert_eq!(told.Title().unwrap(), "Song a");
    assert_eq!(told.Artist().unwrap(), "Nobody");
    let size = wait!(told.Thumbnail().expect("no cover").OpenReadAsync()).unwrap().Size().unwrap();
    assert!(size > 0);
    let line = session.GetTimelineProperties().unwrap();
    assert_eq!(line.EndTime().unwrap().Duration, 200_000 * 10_000);
    let position = line.Position().unwrap().Duration / 10_000;
    assert!((10_000..20_000).contains(&position), "{position}");
    let can = session.GetPlaybackInfo().unwrap().Controls().unwrap();
    assert!(can.IsNextEnabled().unwrap() && can.IsPreviousEnabled().unwrap() && can.IsPauseEnabled().unwrap());

    // What is pressed there comes back. The session is the test's own.
    let _ = asked.try_iter().count();
    assert!(wait!(session.TrySkipNextAsync()).unwrap());
    assert!(wait!(session.TryPauseAsync()).unwrap());
    assert!(wait!(session.TryChangePlaybackPositionAsync(60_000 * 10_000)).unwrap());
    assert!(wait!(session.TryChangeShuffleActiveAsync(true)).unwrap());
    assert!(wait!(session.TryChangeAutoRepeatModeAsync(MediaPlaybackAutoRepeatMode::Track)).unwrap());
    let expected = [
        Ask::Press(Press::Next, Way::Controls),
        Ask::Press(Press::Pause, Way::Controls),
        Ask::Seek(60_000),
        Ask::Shuffle(true),
        Ask::Repeat(Repeat::Track),
    ];
    let mut asks: Vec<Ask> = Vec::new();
    until(|| {
        asks.extend(asked.try_iter());
        expected.iter().all(|e| asks.contains(e))
    });
    assert_eq!(asks.len(), expected.len(), "{asks:?}");
    assert!(expected.iter().all(|e| asks.contains(e)), "{asks:?}");

    // The notification, which goes straight to the notification center in a quiet run.
    let toasts = || {
        let list = ToastNotificationManager::History()?.GetHistoryWithId(&HSTRING::from(APP))?;
        let texts = list.into_iter().map(|t| Ok(t.Content()?.GetXml()?.to_string()));
        texts.collect::<::windows::core::Result<Vec<_>>>()
    };
    let allowed = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP)).unwrap().Setting();
    if allowed.is_ok_and(|s| s != NotificationSetting::Enabled) {
        println!("The user wants no notifications in Windows, so there is none");
    } else {
        assert!(until(|| toasts().is_ok_and(|t| t.len() == 1)), "{:?}", toasts());
        let toast = toasts().unwrap().remove(0);
        assert!(toast.contains("Song a") && toast.contains("Skip") && toast.contains(r#"silent="true""#), "{toast}");
        // The next song takes its place.
        tell(Tell::Now(Box::new(song("b"))));
        tell(Tell::Cover(COVER_URL.into()));
        assert!(until(|| toasts().is_ok_and(|t| t.len() == 1 && t[0].contains("Song b"))), "{:?}", toasts());
    }

    // Nothing stays.
    assert_ne!(unsafe { GetForegroundWindow() }, main);
    println!("The window in front is the same as before: {}", unsafe { GetForegroundWindow() } == in_front);
    let began = Instant::now();
    tell(Tell::Leave);
    thread.finish();
    println!("The thread ended in {:?}", began.elapsed());
    assert!(!tray_icon_is_there(helper));
    assert!(unsafe { FindWindowW(&HSTRING::from(CLASS), None) }.is_err());
    assert!(until(|| self::session(&manager).is_none()), "the session has stayed");
    assert_eq!(jump_lists(start, ALBUM), 0);
    assert_eq!(registry::read(&format!(r"Software\Classes\AppUserModelId\{APP}"), "DisplayName"), None);
    assert!(toasts().is_err() || toasts().unwrap().is_empty());
    unsafe { DestroyWindow(main) }.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
