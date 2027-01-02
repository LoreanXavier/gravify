# Window, Native Host Interfaces, Mini Player, Offline, and Login Specification

Clean-room specification of desktop window behavior, native Windows host shell integration, Esperanto host bridges, Document PiP mini player, update notices, offline/crash pages, and the desktop login app in the official Windows desktop client, derived from the `xpui` and `login` web bundles and pristine Windows host binaries (`Spotify.exe`, `Spotify.dll`, `SpotifyLauncher.exe`, `locales/en.mo`) version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. Window Frame, Geometry, Caption Controls, Persistence, and DPI

Evidence: `65122`, `71891`, `26358`, `30712`, `83884`, `58870`, `global-shell.md`; `Spotify.dll` `MANIFEST` ID `1`, `RT_GROUP_ICON` `126`, `PNG` `134`–`163`, RVAs `0x130C440`, `0x130E0B0`, `0x130E5D4`, `0x130E7F0`, `0x130F13C`, `0x130F6E8`, `0x130FC0C`, `0x1310548`, `0x1313E1C`, `0x13140C4`, `0x13143A0`, `0x13147E8`, `0x1315128`, `0x1316348`, `0x131A9AC`, `0x140E2B8`, `0x140E624`, `0x1AEB390`–`0x1AEB3C0`, `0x1B16B24`–`0x1B16B34`.

### 1.1 Window Size Limits and Defaults
- **Default initial window size** (when no saved placement exists): **`1600 × 900` DIP**, centered on the primary display's work area.
- **Minimum window size**: **`800 × 600` DIP** in normal mode, increasing to **`800 × 642` DIP** (`+42 DIP`) when the developer preference `app.show-chrome-toolbar` is enabled.
- **`WM_GETMINMAXINFO` handling**: Minimum dimensions are enforced through the CEF Views window delegate; the subclassed window procedure additionally checks a pending-placement flag on `WM_GETMINMAXINFO` to restore the saved normal bounds via `SetWindowPlacement` when transitioning out of maximized or minimized states.
- **Responsive web breakpoints**: Within the client viewport, XPUI switches to compact layout at `<= 849px` and wide layout at `>= 1024px` (see [global-shell.md](./global-shell.md)).

### 1.2 Custom Frame, `WM_NCHITTEST`, and Windows 11 Snap Layouts
- **Frame setup**: On window creation, the host adds `WS_CAPTION | WS_SYSMENU` to `GWL_STYLE`, calls `UxTheme.dll!SetWindowThemeAttribute` with `WTA_NONCLIENT` (`dwFlags = 0x10000`, `dwMask = 0x10000`), sets both small and large window icons from `RT_GROUP_ICON` `126`, installs a window subclass procedure on the main window and child browser view, and registers shell hooks and session notifications.
- **Title bar drag region**: The top navigation bar acts as the custom title bar (see [global-shell.md](./global-shell.md)). Interactive controls set `-webkit-app-region: no-drag`; opening the user menu dropdown calls `setIsGlobalNavDraggable(false)` until it closes.
- **`WM_NCHITTEST` hit areas**:
  - Delegates first to the Chromium/CEF superclass window procedure (which resolves draggable caption vs. client content and resize borders).
  - If the hit falls on a resize border and no caption button is currently pressed, the border hit result is preserved.
  - Otherwise, if the pointer falls inside one of the three custom caption button bounds, `WM_NCHITTEST` returns **`HTMINBUTTON` (8)** for Minimize, **`HTMAXBUTTON` (9)** for Maximize/Restore, and **`HTCLOSE` (20)** for Close.
- **Windows 11 Snap Layouts**: Returning `HTMAXBUTTON` for the custom Maximize/Restore button enables the native Windows 11 Snap Layouts flyout on hover. The window procedure also forwards non-client pointer messages (`WM_NCPOINTERUPDATE`, `WM_NCPOINTERDOWN`, `WM_NCPOINTERUP`) to `DefWindowProcW` while tracking mouse enter/leave/down/up in both non-client and client areas to update custom button visual states.
- **DWM attributes (corners, border, dark mode)**: Neither `Spotify.dll` nor `Spotify.exe` imports `dwmapi.dll` or invokes `DwmSetWindowAttribute` or `DwmExtendFrameIntoClientArea`. Window corner rounding, border styling, and DWM title-bar theme attributes rely on Windows defaults and Chromium/CEF (`libcef.dll`); any DWM calls made internally by `libcef.dll` are `unconfirmed`.

### 1.3 Native Caption Buttons (`Minimize`, `Maximize`/`Restore`, `Close`)
- **Rendering mechanism**: Drawn as native CEF Views button widgets rather than HTML elements or Win32 standard caption buttons.
- **Dimensions**: Each button is **`45 DIP` wide** by the current **title bar height** (initialized to `64 DIP` and updated via `DesktopUpdateUi.updateTitlebarHeight`). The glyph PNG is **`45 × 30` DIP** centered in the button, loaded from 5 scale-factor resource variants (`1.0x`, `1.25x`, `1.5x`, `2.0x`, `4.0x`):
  - Minimize: `PNG` `134`–`138` (`45×30`, `56×37`, `68×45`, `90×60`, `180×120` px)
  - Maximize: `PNG` `139`–`143`
  - Restore: `PNG` `144`–`148`
  - Close: `PNG` `149`–`153`
- **Background colors by state (`ARGB`)**: Selected based on Windows High Contrast mode (`SystemParametersInfoW(SPI_GETHIGHCONTRAST)`), and refreshed dynamically when `WM_SETTINGCHANGE` arrives with `SPI_SETHIGHCONTRAST`:

| Button | Mode | Normal | Hovered | Pressed | Disabled |
| --- | --- | --- | --- | --- | --- |
| Minimize / Maximize / Restore | Standard | `#87000000` (53% black) | `#3FFFFFFF` (25% white) | `#33FFFFFF` (20% white) | `#0CFFFFFF` (5% white) |
| Close | Standard | `#87000000` (53% black) | `#FFC42B1C` | `#FF941320` | `#0CFFFFFF` (5% white) |
| Minimize / Maximize / Restore | High Contrast | `#FF181818` | `#FF535353` | `#FF303030` | `#FF252525` |
| Close | High Contrast | `#FF181818` | `#FFC42B1C` | `#FF941320` | `#FF252525` |

- **Container backgrounds & top-left `...` application menu button**:
  - Caption button container background: transparent (`#00000000`) in standard mode; solid `#FF181818` in High Contrast mode.
  - Top-left `...` application menu button: rendered with `32 × 32` DIP PNG variants (`1.0x`–`4.0x`) using white icons (`PNG` `154`–`158`) and dimmed `#CBCBCB` icons (`PNG` `159`–`163`), also refreshed on High Contrast changes; its own container background uses **`#FF121212`** in High Contrast mode (`0x1319f98`), distinct from the `#FF181818` caption button strip.

### 1.4 Window State Persistence and Missing-Monitor Recovery
- **Storage location**: Windows Registry key **`HKCU\Software\Spotify\Window Position`**, stored as five `REG_DWORD` values:
  - `Left`, `Top`, `Width`, `Height` (in DIPs)
  - `Show State` (`1` = `SW_SHOWNORMAL`, `3` = `SW_SHOWMAXIMIZED`)
- **When saved**: On `WM_DESTROY`. Saving is skipped if the window is currently in fullscreen mode. When normal, saves `CefWindow::GetBoundsInScreen` DIPs; when maximized or minimized, converts `WINDOWPLACEMENT.rcNormalPosition` from screen pixels to DIPs before writing. No monitor identifier or device name is persisted.
- **Restore and missing-monitor handling**:
  - If no saved position exists, opens at `1600 × 900` DIP centered on the primary display's work area.
  - If a saved rectangle exists, resolves the display matching those bounds (`CefDisplay::GetDisplayMatchingBounds`, falling back to the primary display) and checks whether the saved `(Left, Top)` origin lies inside that display's `work_area`.
  - If `(Left, Top)` is outside the available work area (for example, when a secondary monitor was disconnected or rearranged), the host fetches the primary display's `work_area`, clamps width and height to fit within that work area if larger, and centers the window on the primary display.

### 1.5 DPI Awareness and Scaling Changes
- **Manifest declaration**: `Spotify.dll` embeds `dpiAware: True/PM` and `dpiAwareness: PerMonitorV2, PerMonitor` alongside Common Controls `6.0.0.0`.
- **Dynamic DPI transitions**: The Spotify window subclass does not directly intercept `WM_DPICHANGED`; per-monitor DPI scaling and DIP coordinate conversion are delegated to CEF Views (`CefWindow` / `CefDisplay`), while caption and menu button icons resolve from the 5 scale-factor PNG sets. Visual behavior during live drag across monitors with different DPI scales is `running client: unconfirmed`.

### 1.6 Esperanto Window, Chrome, Zoom, and Lifecycle Bridges
- **Chrome updates** (`spotify.desktop.update_ui_esperanto.proto.DesktopUpdateUi`):
  - `updateTitlebarHeight`: notifies the native frame of the rendered title bar height.
  - `setButtonsVisibility`: shows or hides native window chrome buttons (for example, during fullscreen or overlay modes).
  - `updateMenuState`: updates dynamic native menu field states (`MENU_FIELD_FILTER`, `MENU_FIELD_SCTA_INFO`).
- **Window state** (`spotify.desktop.window_state_esperanto.proto.DesktopWindowState`):
  - Methods: `subscribeWindowState` (stream), `getWindowState`, `setWindowState`, `focusWindow`, `closeWindow`.
  - States: `WINDOW_STATE_NORMAL`, `WINDOW_STATE_MAXIMIZED`, `WINDOW_STATE_MINIMIZED`, `WINDOW_STATE_HIDDEN`.
- **Zoom** (`spotify.desktop.zoom_esperanto.proto.DesktopZoom`):
  - Methods: `getZoomLevel`, `setZoomLevel`, `zoomIn`, `zoomOut` (range `70%`–`130%` per [settings.md](./settings.md), persisted in `app.browser.zoom-level`).
- **Lifecycle & Watchdog**:
  - `spotify.desktop.lifecycle_esperanto.proto.DesktopLifecycle`: `notifyViewLoaded` (signals renderer ready), `restart`, `shutdown`.
  - `spotify.desktop.watchdog_esperanto.proto.DesktopWatchdog`: Renderer subscribes with its URL, receives a subscription `id` (cancelling the subscription if `id === 0`), and sends `ping({ id })` every **`60,000 ms` (60 s)**.

---

## 2. Application Menu (`"..."`), System Menu, and Desktop Commands

Evidence: `81730`, `55177`, `71891`, `keyboard-shortcuts.md`; `Spotify.dll` RVAs `0x13155D8`, `0x13158A0`, `0x1315918`, `0x13169D8`, `0x1319A68`, `0x1319C3C`, `0x1319E64`, `0x1319FE4`, `0x131A7A8`, `0x131A7EB`, `locales/en.mo` (header `1.2.92.0.g0d749c41`).

### 2.1 `"..."` Application Menu Hierarchy
- **Triggers**: Clicking the top-left `...` button, or pressing `Alt` (`WM_SYSCOMMAND` with `SC_KEYMENU` when not in fullscreen).
- **Complete hierarchy in exact order** (mnemonics marked with `&` come from `Spotify.dll` English fallback literals and matching `locales/en.mo` entries — note that `locales/en.mo` omits the `&` on `"Spotify Help"`, `"Spotify Community"`, and `"About Spotify"`, and omits all `&Develop` labels entirely; accelerators are registered natively on the CEF menu model):

#### 1. `&File`
1. `New Playlist` — `Ctrl+N` — hidden when logged out.
2. `New Playlist Folder` — `Ctrl+Shift+N` — hidden when logged out.
3. *Separator* — hidden when logged out.
4. `Private Session` — checkbox item (checked when Private Session is active); hidden when logged out.
5. `Offline Mode` — checkbox item (checked when Offline Mode is active); visible only when logged in and offline mode is permitted for the account.
6. *Separator* — hidden when logged out.
7. `&Log Out` — `Ctrl+Shift+W` — hidden when logged out.
8. *Separator* — hidden when logged out.
9. `E&xit` — `Ctrl+Shift+Q` (a separate close-window `Alt+F4` accelerator is also registered in the File accelerator table) — always visible and enabled.

#### 2. `&Edit`
1. `&Undo` — `Ctrl+Z`
2. `&Redo` — `Ctrl+Y`
3. *Separator*
4. `Cu&t` — `Ctrl+X`
5. `&Copy` — `Ctrl+C` *(a secondary `Ctrl+Shift+C` accelerator for advanced/alternative link copy is bound in the Edit accelerator table)*
6. `&Paste` — `Ctrl+V`
7. `&Delete` — `Delete`
8. *Separator* — hidden when logged out.
9. `Select &All` — `Ctrl+A` — hidden when logged out.
10. *Separator* — hidden when logged out.
11. `Search` — `Ctrl+L` — hidden when logged out.
12. `Filter` — `Ctrl+F` — hidden when logged out; enabled only when XPUI sets `MENU_FIELD_FILTER` active for the current page.
13. *Separator* — hidden when logged out.
14. `P&references...` — `Ctrl+P` — hidden when logged out.

#### 3. `&View`
1. `Zoom &In` — `Ctrl++`
2. `Zoom &Out` — `Ctrl+-`
3. `&Reset Zoom` — `Ctrl+0`

#### 4. `&Playback` *(entire submenu hidden when logged out)*
1. `&Play` / `&Pause` — `Space` — label switches dynamically between `"&Play"` (paused/stopped) and `"&Pause"` (playing); enabled per playback capability state.
2. *Separator*
3. `&Next` — `Ctrl+Right` — enabled when skip-next is allowed.
4. `P&revious` — `Ctrl+Left` — enabled when skip-previous is allowed.
5. `Seek Forward` — `Shift+Right` — enabled when seeking forward is allowed.
6. `Seek Backward` — `Shift+Left` — enabled when seeking backward is allowed.
7. *Separator*
8. `&Shuffle` — `Ctrl+S` — checkbox item (checked when shuffle is on); enabled when toggling shuffle is allowed.
9. `&Repeat` — `Ctrl+R` — checkbox item (checked when repeat is on); enabled when toggling repeat is allowed.
10. *Separator*
11. `Volume &Up` — `Ctrl+Up` — enabled when volume control is allowed.
12. `Volume &Down` — `Ctrl+Down` — enabled when volume control is allowed.

#### 5. `&Develop` *(entire submenu visible only when `app.enable-developer-mode` / internal developer mode is enabled)*
1. `&Developer Tools` — `Ctrl+Shift+I`
2. `&Chrome Tools` — `Ctrl+Shift+T`
3. `&Bridge Message Visualizer` — `Ctrl+Shift+B`
4. *Separator*
5. `Show &Utilities` — `Ctrl+Shift+U`
6. `Show Debug Window` — `Ctrl+Shift+D` *(hidden when logged out)*
7. *Separator*
8. `&RTL` — checkbox item (checked when RTL emulation is enabled)
9. *Separator*
10. `Save Bridge Logs` — `Ctrl+Shift+V` *(the Develop accelerator table also binds `Ctrl+Shift+R` for Reload)*

#### 6. `&Help`
1. `Spotify &Help` — `F1`
2. `Spotify &Community`
3. `Your &Account` — hidden when logged out.
4. *Separator*
5. `Licensing Information` — dynamically shown/hidden by host state.
6. `SCTA Information` — dynamically shown/hidden via XPUI `MENU_FIELD_SCTA_INFO`.
7. `Third-party Software` — hidden when logged out.
8. *Separator*
9. `&Troubleshooting` submenu:
   1. `Report &Issue...` — hidden when logged out.
   2. *Separator*
   3. `Disable &Hardware Acceleration and Restart` (when `ui.hardware_acceleration` is enabled) or `Enable &Hardware Acceleration and Restart` (when disabled) — displays a native `MessageBoxW` (`MB_OKCANCEL | MB_ICONINFORMATION`) confirmation with the localized text `"Are you sure you want to disable hardware acceleration?..."` or `"Are you sure you want to enable hardware acceleration?..."` before toggling and restarting.
   4. `&Reload` — `Ctrl+Shift+R`
   5. `Reset &App Data and Restart` — displays a native `MessageBoxW` confirmation (`"Are you sure you want to reset app data? This will reset the app to its original state and restart it. You will be logged out and need to log in again."`) before resetting and restarting.
   6. `Show &Logs in Explorer` — conditionally visible.
10. *Separator*
11. `&About Spotify`

### 2.2 Win32 Window System Menu (`Alt+Space`)
- On window creation, the host inserts a custom `"Hardware Acceleration"` checkable item (followed by a separator) into the standard Win32 system menu (`GetSystemMenu`) just below the last built-in separator.
- On `WM_INITMENU`, its checked state (`MFS_CHECKED`) is synchronized with `ui.hardware_acceleration`. Selecting it triggers the same hardware-acceleration toggle-and-restart confirmation flow as the Help/Tray menu.

### 2.3 Desktop Commands Routed to XPUI
- Actions routed from native menus and accelerators into XPUI arrive over `spotify.desktop.commands_esperanto.proto.DesktopCommands.subscribeCommand`:
  - **Account / Session**: `DESKTOP_COMMAND_LOGOUT`.
  - **Navigation**: `DESKTOP_COMMAND_BROWSE_BACKWARD`, `DESKTOP_COMMAND_BROWSE_FORWARD`, `DESKTOP_COMMAND_SHOW_PREFERENCES`, `DESKTOP_COMMAND_SHOW_SEARCH`, `DESKTOP_COMMAND_SHOW_ACCOUNT`.
  - **Library Creation**: `DESKTOP_COMMAND_CREATE_NEW_PLAYLIST`, `DESKTOP_COMMAND_CREATE_NEW_FOLDER`.
  - **Edit & Selection**: `DESKTOP_COMMAND_CUT`, `DESKTOP_COMMAND_COPY`, `DESKTOP_COMMAND_COPY_ADVANCED`, `DESKTOP_COMMAND_PASTE`, `DESKTOP_COMMAND_DELETE`, `DESKTOP_COMMAND_SELECT_ALL`, `DESKTOP_COMMAND_SELECT_NONE`, `DESKTOP_COMMAND_FILTER`.
  - **View & Display**: `DESKTOP_COMMAND_ENTER_FULLSCREEN`, `DESKTOP_COMMAND_LEAVE_FULLSCREEN`, `DESKTOP_COMMAND_ENTER_CINEMA_MODE`, `DESKTOP_COMMAND_LEAVE_CINEMA_MODE`, `DESKTOP_COMMAND_SHOW_MINI_PLAYER`, `DESKTOP_COMMAND_HIDE_MINI_PLAYER`, `DESKTOP_COMMAND_SET_SCROLLER_STYLE_ALWAYS_VISIBLE`, `DESKTOP_COMMAND_SET_SCROLLER_STYLE_OVERLAY`.
  - **Help & Diagnostics**: `DESKTOP_COMMAND_SHOW_ABOUT`, `DESKTOP_COMMAND_SHOW_COMMUNITY`, `DESKTOP_COMMAND_SHOW_HELP`, `DESKTOP_COMMAND_SHOW_LICENSES`, `DESKTOP_COMMAND_SHOW_LICENSING_INFORMATION`, `DESKTOP_COMMAND_SHOW_SCTA_INFORMATION`, `DESKTOP_COMMAND_SHOW_REPORT_ISSUE`, `DESKTOP_COMMAND_SHOW_DEBUG_WINDOW`.
  - **Developer Emulation**: `DESKTOP_COMMAND_SET_PLATFORM_EMULATION_{AUTO,MACOS,WINDOWS,LINUX}`, `DESKTOP_COMMAND_SET_RTL_EMULATION_{AUTO,ON,OFF}`.
- External deep links and URI navigation arrive over `spotify.desktop.navigation_esperanto.proto.DesktopNavigation` (`subscribeNavigation`, `subscribeDeepLink`).

---

## 3. System Tray, Taskbar Integration, Media Keys, and SMTC

Evidence: `58870`, `18163`, `43395`, `59493`; `Spotify.dll` `RT_GROUP_ICON` `126`, `PNG` `127`–`133`, RVAs `0xD678C`, `0x10C994`, `0x10CE94`, `0x10D184`, `0x10D6A0`, `0x10E1A4`, `0x1990A0`, `0x130E984`, `0x130EA0C`, `0x130EC03`, `0x130ED97`, `0x130EF1D`, `0x1310D50`, `0x1311DA4`, `0x1312308`, `0x1312348`, `0x1312460`, `0x13125C0`, `0x1312850`, `0x1312BE0`, `0x1312C54`, `0x1312CF8`, `0x1313044`, `0x13130AC`, `0x1313288`, `0x1313364`, `0x13134A8`, `0x1313AD8`, `0x1411850`, `0x1417330`, `0x14178C0`, `0x1417950`, `0x1417A58`, `0x1417D00`, `0x1417DD0`, `0x141895C`, `0x14189B8`, `0x1418A30`, `0x1418EA4`, `0x1897318`, `0x1897350`, `0x26164C8`, `locales/en.mo`.

### 3.1 System Tray Icon, Clicks, Menu, and Close-to-Tray
- **Icon choice**: Loads the single application icon (`RT_GROUP_ICON` `126`, green Spotify glyph) via `Shell_NotifyIconW` (`NIM_ADD`, `NOTIFYICON_VERSION` `3`, `uFlags = 0xF`, callback message `0xE000`). There are **no** alternate icons for Windows light/dark theme or playing/paused playback state.
- **Tooltip text**: Fixed string `"Spotify"` (`NOTIFYICONDATAW.szTip`). It does not include track title, artist, or playback status.
- **Mouse interactions**:
  - **Single left-click**: Ignored (no handler for `WM_LBUTTONDOWN` or `WM_LBUTTONUP`).
  - **Double left-click** (`WM_LBUTTONDBLCLK`): Dispatches Show Spotify, restoring and focusing the main window.
  - **Right-click release** (`WM_RBUTTONUP`): Calls `SetForegroundWindow`, creates a native Win32 popup menu, and tracks it at the cursor (`TrackPopupMenu` with `TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD`).
  - **Mouse move** (`WM_MOUSEMOVE`): Refreshes icon visibility state and clears any `NIF_INFO` flag.
- **Complete tray right-click menu in exact order** (every item is always enabled):
  1. `"&Minimize to Tray"` when the main window is visible; otherwise `"&Show Spotify"`.
  2. `"&Open Miniplayer"` — included conditionally when miniplayer availability in app state is enabled.
  3. *Separator*
  4. `"&Troubleshooting"` submenu:
     - `"Disable &Hardware Acceleration and Restart"` (if `ui.hardware_acceleration` is on) or `"Enable &Hardware Acceleration and Restart"` (if off).
     - `"&Reload"`
     - `"Reset &App Data and Restart"`
  5. *Separator*
  6. `"E&xit"`
  - *Note*: The tray menu contains no playback controls (Play/Pause, Previous, Next).
- **Close-to-tray behavior and notice**:
  - Controlled by preference **`ui.minimize_to_tray`** (Settings label `"Close button should minimize the Spotify window"`). When enabled, `WM_CLOSE` routes to the Minimize to Tray command instead of exiting.
  - Although the tray update helper can set `NIF_INFO` with a `10,000 ms` timeout, `Spotify.dll` never populates `NOTIFYICONDATAW.szInfo` or `szInfoTitle` (both remain zero-initialized) and `locales/en.mo` has no close-to-tray notice string. No balloon or toast notice is displayed when minimizing to tray (`running client: unconfirmed`).

### 3.2 Taskbar Thumbnail Toolbar, Overlay, Progress, Jump List, and AppUserModelID
- **Thumbnail toolbar buttons (`ITaskbarList3`)**:
  - Initialized upon receiving the registered `"TaskbarButtonCreated"` window message (`CoCreateInstance` for `CLSID_TaskbarList` / `ITaskbarList3`, followed by `HrInit`, `ThumbBarSetImageList`, and `ThumbBarAddButtons`).
  - **Icon strip**: Loaded from a 13-icon white monochrome horizontal PNG strip in `Spotify.dll` selected by `GetSystemMetrics(SM_CXSMICON)`: `PNG 127` (`208×16`, 16px), `PNG 128` (`260×20`, 20px), `PNG 129` (`325×25`, 25px), `PNG 130` (`416×32`, 32px), or `PNG 131` (`832×64`, 64px).
  - **4 buttons in LTR order** (in RTL layouts, button positions are mirrored to `Previous` / `Play-Pause` / `Next` / `Like`, and the Previous/Next tooltips and directional icons swap accordingly):

| LTR Slot | RTL Slot | Control | Tooltips (`locales/en.mo`) | States & Strip Icon Indices |
| --- | --- | --- | --- | --- |
| 0 | 3 | Save / Liked Songs | `"Add to Liked Songs"` (unliked) / `"Remove from Liked Songs"` (liked) | Enabled when current item is likeable (unliked: index `10`; liked: index `11` LTR / `12` RTL); **hidden** (`THBF_HIDDEN`) when item cannot be liked or nothing is loaded |
| 1 | 0 | Previous | `"Previous"` (LTR) / `"Next"` (RTL) | Enabled (`THBF_ENABLED`, index `1`) or disabled (`THBF_DISABLED`, index `0`) |
| 2 | 1 | Play / Pause | `"Play"` (paused/stopped) / `"Pause"` (playing) | Enabled (`THBF_ENABLED`: Pause index `3`, Play index `5` LTR / `9` RTL) or disabled (`THBF_DISABLED`: index `4` LTR / `8` RTL) |
| 3 | 2 | Next | `"Next"` (LTR) / `"Previous"` (RTL) | Enabled (`THBF_ENABLED`, index `7`) or disabled (`THBF_DISABLED`, index `6`) |

  - Button clicks arrive via `WM_COMMAND` with `HIWORD(wParam) == THBN_CLICKED (0x1800)` and dispatch directly to the native command handler.
- **Thumbnail / live preview**: Neither `DwmSetIconicThumbnail` nor `DwmSetIconicLivePreviewBitmap` is imported or called by `Spotify.dll` or `Spotify.exe`; Windows renders the default DWM live window preview.
- **Overlay icon**: `Spotify.dll` implements an `ITaskbarList3::SetOverlayIcon` helper that draws a numeric badge in white Arial on a solid `#4688D7` circle sized to `SM_CXSMICON × SM_CYSMICON` (`1`–`99` as digits, `>= 100` as `"..."`, cleared with `NULL` at `0`). Whether any current XPUI feature invokes this badge counter at runtime is `unconfirmed`.
- **Taskbar progress**: `Spotify.dll` implements `ITaskbarList3::SetProgressState` (mapping internal states `0`–`4` to `TBPF_NOPROGRESS`, `TBPF_INDETERMINATE`, `TBPF_NORMAL`, `TBPF_ERROR`, `TBPF_PAUSED`) and `ITaskbarList3::SetProgressValue` (scaling a `0.0`–`1.0` float to `0`–`1000`). Whether playback or downloads currently drive taskbar progress at runtime is `unconfirmed`.
- **Jump list**: Uses WinRT `Windows.UI.StartScreen.JumpList` and `JumpListItem` to populate a **`"Recently Played"`** group where each item carries its display title and launches Spotify with argument **`--uri=<spotify_uri>`**. No hardcoded static task entries were found in the jump-list writer (`unconfirmed` whether MSIX packaging adds static tasks).
- **AppUserModelID and package identity**:
  - `Spotify.dll` and `Spotify.exe` do not call `SetCurrentProcessExplicitAppUserModelID`.
  - For Microsoft Store / MSIX identity lookup, `Spotify.dll` dynamically resolves `kernel32.dll!PackageFamilyNameFromId` with package name `"SpotifyAB.SpotifyMusic"` and publisher `"CN=453637B3-4E12-4CDF-B0D3-2A3C863BF6EF"` (package family `"SpotifyAB.SpotifyMusic_zpdnekdrzrea0"`).
  - For Win32 desktop toast notifications, `NotificationsManagerImplWin32` uses App IDs **`"Spotify.desktop.client"`** (main client) and **`"Spotify.desktop.launcher"`** (launcher).

### 3.3 Media Keys and Windows SMTC
- **Web Media Session layer (`navigator.mediaSession`)**:
  - XPUI binds `metadata` and action handlers for:
    - `play` -> `playerApi.resume({ featureIdentifier: "media-keys" })`
    - `pause` -> `playerApi.pause({ featureIdentifier: "media-keys" })`
    - `previoustrack` -> `playerApi.skipToPrevious()` (suppressed on touch/mobile configurations for episodes/audiobooks)
    - `nexttrack` -> `playerApi.skipToNext()`
    - `seekbackward` / `seekforward` (for podcast episodes and audiobook chapters) -> `seekBackward(ms)` / `seekForward(ms)` using `details.seekOffset * 1000`, defaulting to **`10,000 ms` (10 s)** when omitted.
    - `enterpictureinpicture` when PiP is supported.
  - The `play`, `pause`, `previoustrack`, and `nexttrack` handlers are suppressed while a blocking XPUI modal dialog is open (`seekbackward` and `seekforward` do not check that modal flag).
- **Native Windows SMTC (`MediaTransportControls::Impl`)**:
  - **Registration**: Controlled by preference **`ui.system_media_controls_enabled`**. When enabled, initializes on a dedicated multithreaded WinRT thread (`RO_INIT_MULTITHREADED`) and binds to the main window `HWND` via `ISystemMediaTransportControlsInterop::GetForWindow`. Disabling the preference tears down the SMTC bridge.
  - **Registered events & supported buttons**:
    - `ButtonPressed`: Handles **7** buttons — `Play`, `Pause`, `Stop`, `FastForward`, `Rewind`, `Next`, `Previous` (`Record`, `ChannelUp`, and `ChannelDown` are not dispatched).
    - `PlaybackPositionChangeRequested`: Converts the requested WinRT `TimeSpan` (100-ns ticks ÷ 10,000) to milliseconds and seeks.
    - `ShuffleEnabledChangeRequested`: Updates player shuffle state.
    - `AutoRepeatModeChangeRequested`: Maps `None` / `Track` / `List` to player repeat mode.
  - **Published state & metadata**: On every playback state update, updates `PlaybackStatus` (`Playing` / `Paused`), button enabled flags (`IsPlayEnabled`, `IsPauseEnabled`, `IsNextEnabled`, `IsPreviousEnabled`, `IsStopEnabled`, `IsFastForwardEnabled`, `IsRewindEnabled`, `IsChannelUpEnabled`, `IsChannelDownEnabled`), `ShuffleEnabled`, `AutoRepeatMode`, `SystemMediaTransportControlsTimelineProperties` (`StartTime = 0`, `MinSeekTime = 0`, `EndTime = duration`, `MaxSeekTime = duration`, `Position = current_position`), `MusicProperties` (`Title`, `Artist`, `AlbumTitle`, `AlbumArtist`), and cover artwork via `InMemoryRandomAccessStream` / `RandomAccessStreamReference` (falling back to embedded `PNG` `132` / `133` placeholder assets).
  - **Without focus / in tray**: Because SMTC is bound to the persistent main window `HWND`, hardware media keys and the Windows Media Transport Flyout continue controlling playback when the window lacks focus or is hidden in the system tray.
  - **While another Connect device plays**: Playback state updates continue pushing `PlaybackStatus`, transport button capabilities, metadata, and timeline to SMTC even when playback is remote (`isLocal == false`). Exact Windows shell flyout behavior during remote Connect playback is `running client: unconfirmed`.
- **Native `WM_APPCOMMAND` and Shell Hook (`HSHELL_APPCOMMAND`)**:
  - On window creation, the host calls `RegisterShellHookWindow(hwnd)` and listens for registered message `"SHELLHOOK"` with `wParam == HSHELL_APPCOMMAND (12)` (global / unfocused / tray) alongside `WM_APPCOMMAND` (focused).
  - **SMTC deduplication**: When `HSHELL_APPCOMMAND` arrives while SMTC is active, the shell-hook event is ignored so media keys do not fire twice. When SMTC is disabled or unavailable, `HSHELL_APPCOMMAND` (not focused `WM_APPCOMMAND`) applies a **`50 ms`** (`50,000,000 ns`) same-command debounce window (updating the recorded timestamp and command even when dropping a duplicate).
  - **Handled `APPCOMMAND_*` codes**:
    - Global (`HSHELL_APPCOMMAND` when SMTC disabled) and focused (`WM_APPCOMMAND`): `APPCOMMAND_MEDIA_NEXTTRACK (11)`, `APPCOMMAND_MEDIA_PREVIOUSTRACK (12)`, `APPCOMMAND_MEDIA_STOP (13)`, `APPCOMMAND_MEDIA_PLAY_PAUSE (14)`, `APPCOMMAND_LAUNCH_MEDIA_SELECT (16)` (restores and focuses the Spotify window), `APPCOMMAND_MEDIA_PLAY (46)`, `APPCOMMAND_MEDIA_PAUSE (47)`, `APPCOMMAND_MEDIA_FAST_FORWARD (49)`, `APPCOMMAND_MEDIA_REWIND (50)`.
    - Focused `WM_APPCOMMAND` only: `APPCOMMAND_BROWSER_BACKWARD (1)` and `APPCOMMAND_BROWSER_FORWARD (2)` (mapped to desktop backward/forward history navigation).

---

## 4. Single Instance, Protocol Links, and Command-Line Switches

Evidence: `Spotify.dll` RVAs `0xCBBD0`, `0x10D844`, `0x130F28C`, `0x141091C`, `0x14109D8`, `0x1410AFC`, `0x1410C8C`, `0x14126C4`, `0x1412B80`, `0x185C780`–`0x185D0E0`, `0x1B16F80`; `SpotifyLauncher.exe` RVA `0x26DB0C`.

### 4.1 Single-Instance Synchronization and IPC
- **Mutex name**: **`"SpotifyProcessMutex"`** (created with `CreateMutexA`). If `--mu=<value>` is passed to run an isolated profile/cache, **`"_<value>"`** is appended to both the mutex name and the shared-memory name so separate instances can coexist.
- **Window handle discovery**: The running instance stores its main `HWND` (8 bytes) in a named file mapping **`"SpotifyWindowHandle"`** (`OpenFileMappingA` / `MapViewOfFile`). If the mapping cannot be read, the second instance falls back to `FindWindowA("SpotifyMainWindow", NULL)`.
- **Second-start forwarding**:
  - When `CreateMutexA` returns `ERROR_ALREADY_EXISTS`, the new process resolves the existing main `HWND`, creates a temporary hidden `"EDIT"` window, and sends **`WM_COPYDATA`** via `SendMessageTimeoutA` (`SMTO_BLOCK`, **`5,000 ms`** timeout) with `COPYDATASTRUCT.dwData = 0x4F50454E` (`'OPEN'`) and the UTF-8 argument payload (rejected by receiver if `cbData > 65,536` bytes), then exits.
  - On receipt, if the payload is non-empty, the running instance routes it to the URI/deep-link navigation handler; if empty (a plain second launch with no URI), the running instance restores and brings its existing window to the foreground.
- **Existing-instance termination helper** (used by updater/installer/reset flows): Locates the existing `HWND` via the mutex/mapping and sequentially sends `WM_QUERYENDSESSION`, `WM_CLOSE`, `WM_QUIT`, and `WM_DESTROY` with `5,000 ms` `SendMessageTimeoutA` and `WaitForSingleObject` timeouts on the process handle.

### 4.2 `spotify:` Protocol Links
- **While not running**: Windows protocol registration launches Spotify with **`--protocol-uri=<uri>`** (behaves like `--uri=<uri>` with additional Windows protocol-handler security restrictions). After startup and initialization complete, the client navigates automatically to that URI.
- **While already running**: The second launch forwards the URI via `WM_COPYDATA` (`dwData = 0x4F50454E`) to the active instance, which handles it over the deep-link/navigation pipeline without spawning a second window.

### 4.3 UI-Relevant Command-Line Switches
- `--minimized`: Start with the window minimized (Windows only).
- `--maximized`: Start with the window maximized.
- `--autostart`: Marks launch as OS autostart (combined with `--minimized` when `app.autostart-mode` is `"minimized"`).
- `--uri=<uri>`: Start normally and navigate to the given Spotify URI once initialized.
- `--protocol-uri=<uri>`: Same as `--uri`, reserved for Windows protocol handler activation with stricter validation.
- `--web-to-app-activation`: Marks web-to-app handoff launch.
- `--mu=<value>`: Use a separate cache directory, mutex name, and window-handle mapping so multiple clients can run simultaneously.
- `--disallow-multiple-instances`: Enforces strict single-instance mode.
- `--remote-debugging-port`: Enables Chromium DevTools Protocol on the specified port.
- `--show-console`, `--log-file=<path>` (must end in `.log`), `--append-log-file`, `--debug-level=OFF|MAX|<0-8>` (default `8`): Diagnostic logging controls.
- `--disable-desktop-launcher`: Disables launcher background integration.
- `--disable-update-restarts`, `--force-auto-update`, `--update-immediately`: Update lifecycle overrides.
- `--help`, `--version`: Print public flags or version string.
- `--shell`: Selects shell mode (when shell switching is enabled).

---

## 5. Autostart, Global Hotkeys, Track-Change Toasts, Screen Reader, and Power/Session Events

Evidence: `Spotify.dll` RVAs `0x10AF5C`, `0x10C994`, `0x10D0E0`, `0x10D93C`, `0x10DA30`, `0x10DB34`, `0x14FC6C`, `0x14FE50`, `0x1505AC`, `0x3BC4C4`, `0x3BC8BA`, `0x3F9930`, `0x130F3F8`, `0x130F4EC`, `0x130F588`, `0x130F640`, `0x130F7DD`, `0x13FD578`, `0x141A158`, `0x141A204`, `0x141AF74`, `0x141B38C`, `0x141BEF8`, `0x141C1C0`, `0x141C67C`, `0x18654D8`, `0x1896FA0`–`0x1897650`, `0x1B17628`–`0x1B17908`, `locales/en.mo`, `toast_icon.png`; `SpotifyLauncher.exe`.

### 5.1 Autostart
- **Preference keys**: **`app.autostart-mode`** (`"off"`, `"normal"`, `"minimized"`) and boolean **`app.enable-launcher`**. Settings UI visibility is gated by `enableLauncherAutoStartToggleWindowsStore` (default `true`), `enableLauncherAutoStartToggleWindowsNonStore` (default `false`), and `enableLauncherAutoStartToggleMacOS` (default `false`).
- **Win32 (non-Store) mechanism**: Writes or removes a Registry value under **`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\`** (exact Registry value name is passed in by caller and `unconfirmed` statically).
  - `"normal"` writes `"<exe_path>" --autostart`.
  - `"minimized"` writes `"<exe_path>" --autostart --minimized`.
  - `"off"` removes the Run value.
- **Microsoft Store (MSIX) mechanism**: Uses WinRT **`Windows.ApplicationModel.StartupTask`** to enable or disable the packaged startup task.
- **Launcher integration**: When enabled, registers or unregisters a `SessionConnected` task for `SpotifyLauncher`.

### 5.2 Global Hotkeys
- Neither `Spotify.dll` nor `Spotify.exe` imports or calls `RegisterHotKey`.
- No arbitrary system-wide keyboard hotkeys exist outside media keys (handled via SMTC and `RegisterShellHookWindow` / `HSHELL_APPCOMMAND`). All other shortcuts are active only while the Spotify window is focused (see Section 2.1 and [keyboard-shortcuts.md](./keyboard-shortcuts.md)).

### 5.3 Track-Change Toast Notifications
- **Bridge and WinRT stack**: Bridged to XPUI via `spotify.desktop.notifications.proto.NotificationsService` (`showToast`, `getAvailability` -> `AVAILABLE | UNAUTHORIZED | UNAVAILABLE`, `openNotificationsSetting` which executes `ShellExecuteW("open", "ms-settings:notifications")`). Native implementation (`NotificationsManagerImplWin32`) uses WinRT `Windows.UI.Notifications.ToastNotificationManager` / `ToastNotification` and Windows App SDK `Microsoft.Windows.AppNotifications.AppNotificationManager` under App ID `"Spotify.desktop.client"`.
- **Display conditions**: A track-change toast is posted only when **all** of the following hold:
  1. The main Spotify window is **not focused** (inactive/backgrounded).
  2. Preference **`ui.track_os_notifications_enabled`** is enabled.
  3. A current playable item exists and is **not an advertisement**.
  4. Playback is **actively playing** (not paused).
  5. Playback is **local** (suppressed while playing on a remote Connect device).
  6. The item has a non-empty title, satisfies an internal numeric field guard (`<= 100`, exact field semantics `unconfirmed`), and differs in metadata from the previously notified state.
- **Template and content**:
  - Uses a silent, short-duration `ToastGeneric` Windows toast template (silent audio, three text slots, an `appLogoOverride` image slot, and an actions container; XML template defaults to `launch="noop"`) with launch protocol URI taken from the item's URI when present, falling back to **`"spotify:open"`**.
  - **Title line**: Track or episode name.
  - **Subtitle/body line**: `"<Artist> — <Album>"` (separated by an em-dash `U+2014`; uses show/publisher name for episodes, or whichever single field is non-empty when the other is absent).
  - **Image**: `placement="appLogoOverride"` referencing a local `file://` image (cover art or bundled `toast_icon.png`).
  - **Buttons**: Displays a single **`"Skip"`** button when skip-to-next is permitted by current playback restrictions; no Pause, Previous, or Like buttons are added.

### 5.4 Screen Reader Detection
- The main window procedure intercepts **`WM_GETOBJECT`**. When `lParam == OBJID_CLIENT (-4)` (indicating a screen reader or UI Automation client querying the window), it performs a one-shot call to **`CefBrowserHost::SetAccessibilityState(STATE_ENABLED)`** to activate Chromium's accessibility tree on demand.
- `Spotify.dll` does not query `SystemParametersInfoW(SPI_GETSCREENREADER)`; `SystemParametersInfoW` is used solely for `SPI_GETHIGHCONTRAST`.

### 5.5 Power and Session Events
- **Sleep prevention during playback**: On initialization, creates a Windows power request handle (`PowerCreateRequest`) and calls **`PowerSetRequest(handle, PowerRequestExecutionRequired)`** whenever playback enters the playing state, and **`PowerClearRequest`** when paused or stopped. (Uses `PowerRequestExecutionRequired`, not `PowerRequestDisplayRequired`, so the display may still turn off while audio keeps playing.)
- **System suspend and resume (`WM_POWERBROADCAST`)**:
  - Handles **`PBT_APMSUSPEND` (`0x04`)** (signals suspend / `resuming = false`) and **`PBT_APMRESUMEAUTOMATIC` (`0x12`)** (signals resume / `resuming = true`) and forwards both to the core runtime. Other power broadcast events (such as battery-status notifications) are not handled in the window procedure.
- **Session connect and disconnect (`WM_WTSSESSION_CHANGE`)**:
  - Registers via `WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)` on window creation and unregisters on teardown.
  - Handles **`WTS_CONSOLE_CONNECT` (`1`)** and **`WTS_REMOTE_CONNECT` (`3`)** (`connected = true`) and **`WTS_CONSOLE_DISCONNECT` (`2`)** and **`WTS_REMOTE_DISCONNECT` (`4`)** (`connected = false`). **`WTS_SESSION_LOCK` (`7`)** and **`WTS_SESSION_UNLOCK` (`8`)** are **not** handled.
- **OS shutdown / logoff (`WM_QUERYENDSESSION`)**: Triggers clean application shutdown and returns `TRUE`.
- **Battery / device form-factor detection**: `GetSystemPowerStatus` is called solely to classify the host as `"PC laptop"` (battery present) or `"PC desktop"` (`BatteryFlag` is `0x80` no system battery or `0xFF` unknown status) for device metadata.

---

## 6. Mini Player (Document Picture-in-Picture)

Evidence: `58870`, `92997`, `52016`.

- **Mechanism**: Implemented using the browser **`window.documentPictureInPicture`** API (`requestWindow({ width, height })`), styled by `pip-mini-player-snapshot.css`.
- **Availability**: Enabled (`enablePiPMiniPlayer` default `true`, **live: `true`**; `enablePiPMiniPlayerAutoOpenOnDesktop` default `"off"`, **live: `"off"`** per `live-flags.md`; `isEnabled: true`, `supportsVideo: true`, `supportsAds: true`, `supportsConnect: true`). Allowed whenever a playback context exists, a remote Connect device is active, or a valid context is present.
- **Initial Window Dimensions**:
  - Video or mixed-media **podcast episodes** (`isEpisode(item)` and `mediaType === "video" || "mixed"`): **`425 × 300 px`**.
  - All other content (tracks, music videos, audio episodes, audiobooks): **`300 × 300 px`**.
- **Lifecycle & Interactions**:
  - Opening closes any previous foreign Document PiP window, listens for `pagehide` (`once: true`) to sync close state, and emits `visibility_change` (`true` / `false`).
  - Supports resizing (tracks `innerWidth` / `innerHeight` and emits resize telemetry), `document.startViewTransition` when transitioning layout inside the PiP window, horizontal click/drag scrubbing (RTL-aware), playback controls, `?` to toggle and `Escape` to close PiP settings, and optional Jam QR cover flip every **`5000 ms`** gated by `enablePiPMiniPlayerJamQR` (default `false`, `live: false`; also requires `canInvite` and an available QR invite link).
  - Can also be toggled via native commands `DESKTOP_COMMAND_SHOW_MINI_PLAYER` / `DESKTOP_COMMAND_HIDE_MINI_PLAYER` or the tray menu `"&Open Miniplayer"` item.
- **Legacy Video-Canvas PiP fallback**: Defines a `640 × 640 px` offscreen canvas streaming to a muted `<video>` element, with `static isSupported()` returning `false` on desktop builds that use Document PiP.

---

## 7. Offline Mode and Update Notices

Evidence: `58870`, `63084`, `84365`, `47965`.

### 7.1 Offline Mode
- **Bridge**: Native offline storage and connectivity use `spotify.offline_esperanto.proto.Offline`, `spotify.offline.proto.v2.OfflinePlugin`, and `spotify.offline_playable_cache_esperanto.proto.OfflinePlayableCache`.
- **Top-Bar Offline Indicator** (`itemId: "offline-status-indicator"`):
  - Displayed when the client is offline (`!isOnline`).
  - Displays offline icon (`small`) + `"You're offline"`, with tooltip/popover `"Make sure you're online. Spotify works best with an internet connection."`.
  - Clicking toggles the explanatory tooltip popover.
- **Offline Action Disabling**: Online-only buttons (What's New bell, Friend Activity button, Report, etc.) become disabled with tooltip `"Not available while you're offline."`.
- **Private Session Indicator** (`itemId: "private-session-indicator"`): Shares the same top-bar status indicator framework alongside offline, authorization (`authorization-status-indicator`), and DSA mode (`dsa-mode-status-indicator`) badges.

### 7.2 Update Notice & About Upgrade Banner
- **Bridge**: `spotify.desktop.update_esperanto.proto.DesktopUpdate`:
  - `subscribeStatus` (stream) emits states: `UPDATE_STATE_NONE`, `UPDATE_STATE_PENDING`, `UPDATE_STATE_PROCESSING`, `UPDATE_STATE_READY` (plus target `version`).
  - `triggerDownload({ applyAfterDownload })`: begins downloading a pending update (the About dialog passes `applyAfterDownload: false`).
  - `applyUpdate()`: restarts and installs a ready update.
- **Top-Bar User Widget Indicator** (`data-testid="user-widget-update-available"`):
  - Rendered **only** when `state === UPDATE_STATE_READY`: displays an update indicator dot and the `"Update Spotify now"` menu action in the user dropdown that calls `applyUpdate()`. (Separately, if product state `client-deprecated` is set, displays an `"Unable to update"` menu item.)
- **About Dialog Upgrade Section** (native `<dialog>`, animated):
  - Hidden when state is `UPDATE_NONE`.
  - `UPDATE_PENDING`: `"A new version of Spotify is available (<version>)."` + `"Download update"` (`colorSet="announcement"`).
  - `UPDATE_PROCESSING`: `"Downloading a new version of Spotify..."` + disabled button.
  - `UPDATE_READY`: `"Spotify has been updated to version <version>."` + `"Restart to install update"` (`applyUpdate()`).
- **Platform Architecture Labels** (About dialog): Maps `Win32`, `Win32_x86_64`, `Win32_ARM64`, `OSX`, `OSX_ARM64`, `Linux` to localized platform strings.

---

## 8. Crash, Error Boundary, Watchdog, and "No Connection" Pages

Evidence: `14254`, `28180`, `7773`, `58870`; `Spotify.dll` RVAs `0x3F0738`, `0xDB9210`, `0x1991AC8`.

- **Component / Panel Error Boundaries** (e.g., Your Library and route error boundaries):
  - Display error icon (`xlarge`), `"Something went wrong."` (`titleSmall`), and an `invertedLight` `"Reload"` button that resets the error boundary / retries loading.
- **Top Slide-Down Feedback / Error Bar**:
  - Animates from `y: -50px` to `y: 0` (`250 ms` enter, `200 ms` exit), `aria-live="polite"`, `"Reload"` link (shown when `isError` is true; calls `window.location.reload()`) and close (`×`) button. Pressing `Escape` anywhere on the document calls `onClose()`.
- **404 / Entity Not Found Pages**:
  - Template titles, conditional on reaching the 404 handler: `"Couldn't find that page"`, `"Couldn't find that album"`, `"Couldn't find that playlist"`, `"Couldn't find that podcast"`, with body `"Search for something else?"`.
- **Native Renderer Watchdog**:
  - Gated by preference **`app.enable-desktop-watchdog`**.
  - Renderer pings every `60 s` (`DesktopWatchdog.ping`). The native watchdog flags a missed ping once **`>= 66 s`** have elapsed since the previous ping (logging `"Watchdog: Missed ping from %s"`).
  - After **`3`** consecutive missed pings, the watchdog transitions the monitored view to its hung state and invokes its recovery callback. Exact visible native dialog or automatic reload UX triggered by the recovery callback is `running client: unconfirmed`.

---

## 9. Desktop Login Page (`login` Bundle)

Evidence: `77476`, `decomp/login/login.js`, `decomp/login/i18n/en.json`.

- **Architecture**: Served as a dedicated Chromium view (`login/index.html`, `login.js`, `login.css`) communicating with the native host via `spotify.desktop.login_esperanto.proto.DesktopLogin`.
- **Supported Sign-In & Account-Switching Flows**:
  - **Browser / Accounts OAuth**: `loginWithAccounts` (opens system browser / Spotify Accounts web flow, routes `/login-choice`, `/login-options`, `/login-current-device`, `/login-email-instructions`, `/login-different-device`).
  - **QR Code Login**: `loginWithQRCode` (streaming status updates while scanning from mobile app).
  - **Spotify Connect Login**: `loginWithConnect` / `approveConnectLogin` (routes `/connect`, `/connecting`, `/connected`).
  - **Stored Accounts / Fast Switching**: `getStoredAccounts`, `loginWithStoredCredentials`, `saveCurrentCredentials`, `removeStoredAccount`, `clearAllStoredCredentials`, `setSwitchTarget` / `getSwitchTarget` / `clearSwitchTarget`, `getSessionState`, `logout`.
  - **Sign-Up & Age Flows**: Routes `/signup`, `/signup/confirm-age`, `/signup/ask-parent`, `/signup/managed-account`.
- **Pre-Login Proxy Settings**: Accessible via `"Settings"` (`desktop.login.PreferencesLink`) directly on the login screen and linked from firewall/proxy errors (`"A firewall may be blocking Spotify..."`, `"Your internet network is blocking Spotify..."`).
- **Offline & Error Messages** (exact strings from `login/i18n/en.json`, appended with `"(Error code: <n>)"` when a numeric code is present):
  - No connection / DNS failure: `"No internet connection detected."` (route `/offline-error`).
  - Bad credentials: `"The username or password is incorrect."`
  - Session expired / terminated: `"Your session has expired, please try again."` / `"Your session has been terminated"`.
  - Account disabled / restricted: `"Account disabled."` / `"This app is restricted to Premium users only."` / `"Use of this device is not enabled for your account."`.
  - Region mismatch: `"Your country does not match the one set in your profile. To continue use, update your profile or upgrade your Spotify account."`
  - Critical update: `"Your client is being updated."` / `"Please download the latest version from the Spotify web site."`
  - Service unavailable: `"Service is temporarily unavailable, please try again later."`

---

## 10. Open / Unconfirmed Points

- **DWM attributes inside `libcef.dll`**: `Spotify.dll` and `Spotify.exe` do not call `dwmapi.dll`; whether `libcef.dll` sets explicit `DwmSetWindowAttribute` values (dark-mode caption, corner preference, border color) or relies strictly on Windows 11 defaults is `unconfirmed`.
- **Autostart Registry value name**: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\` and the command-line payloads (`"<exe_path>" --autostart` / `"<exe_path>" --autostart --minimized`) are confirmed in `Spotify.dll`, while the exact value name passed by callers into `0x141b38c`/`0x141bef8` is `unconfirmed`.
- **Live multi-monitor DPI transition**: Per-monitor DPI scaling is delegated to CEF Views; visual transitions when dragging the window across monitors with different scale factors are `running client: unconfirmed`.
- **Close-to-tray notice**: No balloon or toast text is populated in `Spotify.dll` or `locales/en.mo`; confirming that minimizing to tray is completely silent on first close is `running client: unconfirmed`.
- **Taskbar overlay badge and progress bar runtime triggers**: `ITaskbarList3::SetOverlayIcon`, `SetProgressState`, and `SetProgressValue` wrappers exist in `Spotify.dll`, but no live callers were traced statically; whether any current feature activates them on Windows is `unconfirmed`.
- **MSIX static jump-list tasks**: The native jump-list updater writes only `"Recently Played"` items (`--uri=<uri>`); whether MSIX manifest registration adds any static tasks is `unconfirmed`.
- **SMTC during remote Connect playback**: `Spotify.dll` pushes playback state and button flags to SMTC even when playing remotely; confirming the live Windows Media Flyout appearance and button responses while a remote Connect device plays is `running client: unconfirmed`.
- **Watchdog hung-renderer recovery UX**: Thresholds (`>= 66 s` per missed ping, `3` missed pings) are confirmed in code, but the visible recovery behavior (silent reload vs. native prompt) is `running client: unconfirmed`.
- Checks that need the real desktop are still open.

## Read-only Windows 1.3.14.3042 checks

CDP offline emulation triggered the §5.1 indicator and popover. Both What’s New and Listening activity disabled. The malformed album route /album/invalid triggered the generic §6 error boundary with Reload. It persisted across navigation until reload. The unknown route had blank main text after 3.7 s, and the invalid playlist was still loading after 2.6 s. The 404 template and its search link remain unconfirmed for those routes.

## Native frame measurements on Windows 1.3.14.3042

On a 1440 × 900 lab window at 96 DPI, WM_GETMINMAXINFO returned a minimum track size of 800 × 600. UI Automation exposed three 45 × 64 buttons in a 135 × 64 strip and a separate 40 × 64 menu button at client x = 16. The latter offered ExpandCollapse. The three caption controls offered Invoke.

WM_NCHITTEST at y = 30 and 62 returned 8 on x = 1305–1349, 9 on 1350–1394, 20 on 1395–1435 and 11 on 1436–1439. At x = 1418 it returned 12 on y = 0–3, 20 on 4–63 and 1 from 64 through the end of the sample at 86. At y = 1 the top-right resize corner began 16 px from the right. Use the full visual rectangles for layout and give resize borders precedence.

DwmGetWindowAttribute returned dark mode enabled (20 = 1), default corners (33 = 0) and a 1 px visible frame border (37 = 1). Border, caption and text color reads (34–36) returned E_INVALIDARG. These values do not identify which module set them. PrintWindow captured opaque black behind white glyphs at rest. A posted hover did not establish the hover color.

The §2.2 system menu was queried on the lab HWND. After WM_INITMENU its item order was Restore, Move, Size, Minimize, Maximize, separator, Hardware Acceleration (checked, command 65296), separator, Close. No item was invoked.

For §3.1 the operator enabled Close to Tray in the lab settings and checked the value before sending WM_CLOSE. The window became hidden, IsIconic was false and the process stayed alive. Showing the window off-screen without activation restored visibility. The setting was switched back off and verified after restart. A browser animation-frame probe stalled after showing the hidden window this way. A clean lab restart restored frame sampling. This does not establish behavior after a genuine tray interaction.

For §4.1, opening the mutex and mapping with the lab suffix succeeded. Reading the 8-byte mapping returned the lab window handle. No second process or forwarded URI was tested. The track notification preference in §5.3 exposed the OS-permission action. The operator left permissions unchanged.

GetWindowText on the lab HWND returned the product title while paused. In two brief local playback checks it changed, then returned to the paused title. The native title ended in the track name with a spaced hyphen separator. The renderer document title began with the track name. Keep the order distinct. The probes compared strings in memory only.

WM_GETOBJECT with OBJID_CLIENT returned a nonzero result. A UI Automation query read the custom frame controls. This does not verify the internal accessibility state transition or watchdog recovery.

## What gravify does where the client is unconfirmed or cannot be copied

These are our own choices, not findings about the official client. The code is in `crates/gravify-app/src/windows`.

- **Names.** Mutex, message window, AppUserModelID and registry names are ours, so both programs run side by side. A second start sends its address with `WM_COPYDATA` to our message window: at most 65,536 bytes, and only with our own message number. `--updated` waits up to 15 s for the old version to end.
- **Links.** Only `spotify:` addresses with the characters such an address needs are taken from `--protocol-uri`. The command that opened them before is kept and put back when the setting is switched off or gravify is removed. Linux and macOS do the same with the name of the program. A new installation begins with the setting on, a portable copy and whoever has settings do not.
- **Media keys.** One press can arrive three ways: from the media controls, from the shell hook and in the focused window. The hook counts only without media controls. The same key on another way within 300 ms is dropped. Fast forward and rewind move by 10 s.
- **Jump list.** At most ten entries, not in a private session, gone after signing out. Windows shows none while the user has recent items switched off (`Start_TrackDocs` = 0).
- **Notifications.** The unknown number that the client compares with 100 (§5.3) is left out.
- **Power.** The power request is held only while this PC plays. Playback pauses when Windows suspends.
- **Window title.** `<artists> - <track>` while something plays here or on another device, otherwise "gravify". The hyphen and the track name at the end were measured. That the part before it names the artists is `unconfirmed`, as is what the client does with several artists (ours: joined with a comma), episodes (ours: the show) and ads (ours: "gravify").
- **Dialogs.** Folders, icons and covers are chosen in the dialogs of Windows, in front of the window and one at a time. Each kind remembers its own folder. How the client's own dialogs are set up is `unconfirmed`.
- **Notification permission.** Blocked when Windows says so for our AppUserModelID, or, while Windows does not know it yet, when notifications are switched off for everybody (`ToastEnabled` = 0). Looked at again whenever the window gets the focus. Which states the client counts as `UNAUTHORIZED` is `unconfirmed`.
- **Hardware acceleration.** The menus name what the program was started with and offer the opposite, also when the switch in the settings was changed since and waits for a restart.
- **Tray faces.** Our own icon next to the clock has open eyes while a song plays, closed eyes while it is paused or there is none, and closed eyes, broken lines and grey without a connection. Each comes for a dark and a light taskbar. It changes only when that changes. An icon the user chose in the settings stays as it is. On Linux and macOS the icon has no faces yet.
- **Tray click.** One click on the icon shows the window, as on Linux and in most programs. Spotify wants two.
- **Tray hover.** When the pointer comes to the icon of a hidden or minimized window, the graphics card gets ready, at most once a second. Nothing is shown.
- **Reset App Data** removes the login, the settings, songs, pictures and icons, then starts again.

Checked on Windows 11 build 26200 with our own program, signed out, on 29 December 2026: the shell accepts the four toolbar buttons and their clicks come back; the tray icon returns after `TaskbarCreated`; an icon change reaches the window, the relaunch property and shortcuts together; Windows lists the song with title, artist, cover, length and position, and next, pause, seek, shuffle and repeat come back. Notifications and the "Recently Played" category could not be seen, because both are switched off in Windows on that PC.
