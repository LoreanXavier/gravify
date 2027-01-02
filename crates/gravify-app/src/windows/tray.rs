//! The icon next to the clock and its menu. Behavior: `docs/spec/window-and-native.md` section 3.1.

use super::icon::{Face, Handle, Ico, Icon};
use super::registry;
use ::windows::core::{HSTRING, PCWSTR};
use ::windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use ::windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use ::windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICONDATAW, NOTIFYICON_VERSION,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow, TrackPopupMenu, HMENU,
    MF_POPUP, MF_SEPARATOR, MF_STRING, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};
use gravify_ui::words::t;

/// Comes with every click on the icon.
pub const CLICKED: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Hide,
    Show,
    OpenMiniplayer,
    ToggleHardware,
    Reload,
    Reset,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Do(&'static str, Choice),
    More(&'static str, Vec<Item>),
    Line,
}

/// `&` marks the letter that chooses the item on the keyboard.
pub fn menu(visible: bool, miniplayer: bool, hardware: bool) -> Vec<Item> {
    use Item::{Do, Line, More};
    let mut menu =
        vec![if visible { Do("&Minimize to Tray", Choice::Hide) } else { Do("&Show gravify", Choice::Show) }];
    if miniplayer {
        menu.push(Do("&Open Miniplayer", Choice::OpenMiniplayer));
    }
    let hardware = if hardware {
        "Disable &Hardware Acceleration and Restart"
    } else {
        "Enable &Hardware Acceleration and Restart"
    };
    let troubleshooting = vec![
        Do(hardware, Choice::ToggleHardware),
        Do("&Reload", Choice::Reload),
        Do("Reset &App Data and Restart", Choice::Reset),
    ];
    menu.extend([Line, More("&Troubleshooting", troubleshooting), Line, Do("E&xit", Choice::Quit)]);
    menu
}

fn build(items: &[Item], choices: &mut Vec<Choice>) -> ::windows::core::Result<HMENU> {
    unsafe {
        let menu = CreatePopupMenu()?;
        for item in items {
            match item {
                Item::Do(text, choice) => {
                    choices.push(*choice);
                    AppendMenuW(menu, MF_STRING, choices.len(), &HSTRING::from(t(text)))?;
                }
                Item::More(text, items) => {
                    let sub = build(items, choices)?;
                    AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(t(text)))?;
                }
                Item::Line => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?,
            }
        }
        Ok(menu)
    }
}

/// Waits until the user has chosen or clicked elsewhere. `owner` has to be a window of this thread.
pub fn ask(owner: HWND, items: &[Item], may_take_focus: bool) -> Option<Choice> {
    let mut choices = Vec::new();
    let menu = build(items, &mut choices).ok()?;
    let mut at = POINT::default();
    let chosen = unsafe {
        let _ = GetCursorPos(&mut at);
        if may_take_focus {
            // Otherwise the menu stays open when the user clicks elsewhere.
            let _ = SetForegroundWindow(owner);
        }
        let flags = TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, owner, None);
        // Without a message after it, the next menu would close at once.
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    };
    choices.get(chosen.checked_sub(1)?).copied()
}

pub fn light_taskbar() -> bool {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    registry::read_number(key, "SystemUsesLightTheme") == Some(1)
}

pub struct Tray {
    owner: HWND,
    icon: Option<Handle>,
}

impl Tray {
    pub fn new(owner: HWND) -> Self {
        Self { owner, icon: None }
    }

    pub fn is_there(&self) -> bool {
        self.icon.is_some()
    }

    /// Adds the icon, or changes it when it is there. Only our own has faces.
    pub fn show(&mut self, which: &Icon, ico: &Ico, face: Face) {
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) }.max(16) as u32;
        let ours = Ico::tray(face, light_taskbar());
        let Some(icon) = (if *which == Icon::Gravify { &ours } else { ico }).handle(size) else { return };
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = CLICKED;
        data.hIcon = icon.raw();
        for (to, c) in data.szTip.iter_mut().zip("gravify".encode_utf16()) {
            *to = c;
        }
        unsafe {
            if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() && Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                data.Anonymous.uVersion = NOTIFYICON_VERSION;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
            }
        }
        self.icon = Some(icon);
    }

    pub fn remove(&mut self) {
        if self.icon.take().is_some() {
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.owner, uID: 1, ..Default::default() }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(items: &[Item]) -> Vec<String> {
        let line = |i: &Item| match i {
            Item::Do(text, _) => vec![text.to_string()],
            Item::More(text, more) => {
                [text.to_string()].into_iter().chain(lines(more).into_iter().map(|l| format!("  {l}"))).collect()
            }
            Item::Line => vec!["-".into()],
        };
        items.iter().flat_map(line).collect()
    }

    #[test]
    fn the_menu_is_in_the_official_order() {
        let expected = [
            "&Minimize to Tray",
            "-",
            "&Troubleshooting",
            "  Disable &Hardware Acceleration and Restart",
            "  &Reload",
            "  Reset &App Data and Restart",
            "-",
            "E&xit",
        ];
        assert_eq!(lines(&menu(true, false, true)), expected);
        let hidden = lines(&menu(false, true, false));
        assert_eq!(hidden[..3], ["&Show gravify", "&Open Miniplayer", "-"]);
        assert_eq!(hidden[4], "  Enable &Hardware Acceleration and Restart");
    }

    #[test]
    fn every_item_of_the_native_menu_has_its_choice() {
        let mut choices = Vec::new();
        let menu = build(&menu(false, true, true), &mut choices).unwrap();
        use Choice::*;
        assert_eq!(choices, [Show, OpenMiniplayer, ToggleHardware, Reload, Reset, Quit]);
        unsafe { DestroyMenu(menu).unwrap() };
    }

    /// On a desktop that nobody sees. Each time the menu opens, the keyboard chooses in it, and the end of the
    /// program closes it.
    #[test]
    #[ignore = "opens menus on a separate desktop that is never shown"]
    fn the_menu_opens_as_often_as_it_is_asked_for() {
        use ::windows::core::w;
        use ::windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, SetThreadDesktop};
        use ::windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, KillTimer, SetTimer, WINDOW_EX_STYLE, WM_CANCELMODE, WM_KEYDOWN, WS_POPUP,
        };
        const END: usize = 1;
        unsafe extern "system" fn press(owner: HWND, _: u32, key: usize, _: u32) {
            unsafe {
                let _ = KillTimer(Some(owner), key);
                let (m, key) = if key == END { (WM_CANCELMODE, 0) } else { (WM_KEYDOWN, key) };
                let _ = PostMessageW(Some(owner), m, WPARAM(key), LPARAM(1));
            }
        }
        let chosen = std::thread::spawn(|| unsafe {
            let name = HSTRING::from(format!("gravify-menu-{}", std::process::id()));
            let desktop = CreateDesktopW(&name, PCWSTR::null(), None, Default::default(), 0x1ff, None).unwrap();
            SetThreadDesktop(desktop).unwrap();
            let style = WINDOW_EX_STYLE(0);
            let owner = CreateWindowExW(style, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None);
            let owner = owner.unwrap();
            let chosen = [b'M' as usize, b'X' as usize, END, b'M' as usize, 0x1b].map(|key| {
                SetTimer(Some(owner), key, 100, Some(press));
                ask(owner, &menu(true, false, true), true)
            });
            DestroyWindow(owner).unwrap();
            let _ = CloseDesktop(desktop);
            chosen
        });
        let chosen = chosen.join().unwrap();
        assert_eq!(chosen, [Some(Choice::Hide), Some(Choice::Quit), None, Some(Choice::Hide), None]);
    }
}
