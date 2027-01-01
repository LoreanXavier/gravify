# Settings / Preferences Page Specification

Clean-room specification of the Spotify Desktop Settings page (`/preferences`), covering both V1 and V2 layouts, live search filtering, deep-link highlighting, every section and control, defaults, validation rules, remote-device behavior, restart requirements, and platform gating, derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Server-controlled flags list their code defaults; their live values on the running account must be read later.

---

## 1. Layout, Section Order (V1 vs V2), Search Filter, and Deep-Link Highlighting

Evidence: `63757` (`xpui-routes-desktop-settings.js`), `76751`, `xpui-routes-desktop-settings.css`, `52016`.

- **Route & entry**: `/preferences` (desktop native shortcut `Ctrl+,` on Windows/Linux, `Cmd+,` on macOS, or via User Menu -> Settings).
- **Container & grid tokens**:
  - Centered vertical stack (`max-width: 900px`, `padding: 32px`, `gap: 24px`).
  - Standard setting row: 2-column CSS grid (`grid-template-columns: 2fr 1fr`, `gap: 8px 24px`, `padding-block: var(--encore-spacing-tighter-5)`). Controls align right (`justify-content: flex-end`).
  - Disabled row labels dim to `opacity: 0.8`. Disabled native `<select>` elements show `cursor: not-allowed` and `#535353` text.
  - Disabled controls with a `disabledReason` wrap in a keyboard-focusable tooltip group (`role="group"`, `tabIndex: 0`, tooltip `placement="top-end"`, `:focus-visible` outline `2px solid var(--text-base)`, `outline-offset: 2px`).
  - RTL support: Native `<select>` dropdowns adjust inline padding (`padding: 0 12px 0 32px`), and the selected Zoom radio inner dot mirrors horizontally (`translate(50%, -50%)`).
- **Two section layouts** (controlled by `enableDesktopSettingsReorganization`, default `false`):
  - **V1 (default, no section dividers)**:
    1. Account (Edit Login Methods, Age Check)
    2. Parental Controls
    3. Language
    4. Explicit Content *(replaced by Content Preferences when `enableDSASetting` is true, adding Personalized Recommendations)*
    5. Autoplay *(hidden when DSA mode is enabled)*
    6. Audio Quality
    7. Your Library
    8. Show Songs From *(when Show Local Files is on)*
    9. Display
    10. Videos and Canvas
    11. Layout / Zoom
    12. Social (Listening Activity & Insights + *Profile Visibility* sub-heading)
    13. Playback (Crossfade, Gapless, Automix, Smart Shuffle, Normalize Volume, Volume Level, Mono Audio, Dynamic Podcast Volume, Equalizer, Audio Output)
    14. Shuffle *(when `enableShuffleSettings` is true and DSA mode is off)*
    15. Startup and Window Behavior
    16. Storage
    17. Proxy
    18. Compatibility *(Windows only)*
    19. Employee *(employees only)*
  - **V2 (`enableDesktopSettingsReorganization: true`, adds section dividers, row descriptions, and remote-device disable tooltips)**:
    1. Account (Edit Login Methods, Age Check, Parental Controls)
    2. Display Preferences (App Language, Zoom, Compact Library, Now Playing View, Expanded Video View, New Release Announcements, Track Notifications, Media Keys Overlay, Miniplayer Auto-Open, Friend Activity, Context Menu Shortcuts)
    3. Audio Output
    4. Audio Quality
    5. Volume Controls (active remote device banner if connected, Normalize Volume, Volume Level, Dynamic Podcast Volume, Equalizer)
    6. Library Preferences (Local Audio Files, Show Songs From, Import Music)
    7. Content Preferences (Allow Explicit Content, Personalized Recommendations)
    8. Video and Canvas
    9. Profile Visibility
    10. Listening Visibility
    11. Listening Controls (Autoplay, Mono Audio, Shuffle Mode, Smart Shuffle)
    12. Track Transitions (Gapless, Automix, Crossfade)
    13. Startup and Window Behavior
    14. Compatibility *(Windows only)*
    15. Storage
    16. Proxy
    17. Employee *(employees only)*
- **Live Settings Search Filter**:
  - Top-right filter box (`debounceFilterChangeTimeout: 0`, instant filtering, `alwaysExpanded: false`).
  - Pressing **`Escape`** anywhere inside the Settings container clears the active filter.
  - Matches query against section headings and per-row searchable strings and highlights matching substrings. If a section heading matches, every row in that section stays visible; otherwise only matching rows render, and empty sections hide.
  - When zero setting rows remain visible (detected via CSS `:has()`), displays `data-testid="no-filter-matches"` (`aria-live="polite"`) with `"No results found for <query>"`.
- **Deep-Link Highlighting (`?highlight=<value>`)**:
  - Lowercase snake_case query parameter values:
    - Wired to controls on the desktop settings page: `dsa`, `crossfade`, `publish_listening_activity`, `output_device_selection`, `audio_quality_streaming`, `audio_quality_streaming_remote` (in V2, remote streaming quality reuses `audio_quality_streaming`).
    - Defined in the highlight enum and linked from Profile's settings button (`publish_new_playlists`), though the *Publish my new playlists on my profile* toggle does not currently bind the highlight ref.
  - On navigation with `?highlight=`, automatically clears any active search filter, focuses the target control, smoothly scrolls it to center (`block: "center"`), and removes `.no-focus-outline` from `<html>` so the keyboard focus ring is visible.

---

## 2. Sections & Controls (Complete Inventory)

Evidence: `63757`, `72609`, `64701`, `72782`, `2470`, `52016`, `43395`.

### 2.1 Account & Parental Controls
1. **Edit Login Methods**: Secondary button opening external account login settings via session transfer.
2. **Age Check / Age Assurance**: Shown when `enableAgeAssuranceSettings` (default `false`) is true AND `productState["age-assurance-enabled-account-settings"] === "1"`.
   - When `enableAgeAssuranceLocalFlow` (default `true`) is true: renders an external verification link (`target="_blank"`, visually disabled until link ready, refreshes link after click) plus a **"Confirm age with phone"** secondary button.
   - Otherwise: renders a single **"Confirm age"** button launching the age-assurance dialog.
3. **Parental Controls**: Shown when `enableParentalControlsSettings` (default `false`) is true AND account can invite a parent (`can-invite-parent-to-manage === "1"`) or manage accounts (`show-managed-account-list-in-parental-controls === "1"` or `show-create-managed-account-in-parental-controls === "1"`). Opens the external parental controls portal via session transfer.

### 2.2 Language
- **App Language Dropdown** (`id="desktop.settings.selectLanguage"`, `dir="auto"`):
  - Lists all supported locales formatted as `"<Native Name> (<English Name>)"`. English is first, the others follow in
    the order of their codes (modules `775` and `50868`), so not by the names that are seen.
  - A code has a region where one language has several texts, such as `pt-BR` and `pt-PT`, `zh-CN` and `zh-TW`, `es-419`
    beside `es`. Norwegian is `nb` (modules `775` and `50868`).
  - The choice is kept as the preference `language`, `en` when there is none. Module `18163` reads it, loads the texts of
    that code and gives the code to what builds the requests. Module `30384` sends it unchanged as `Accept-Language`. A
    shorter form without the region exists for addresses of web pages only (module `71460`). Dates and numbers follow the
    language of the system instead (`18163`). `en` was seen in the recorded requests; every other code in a request is
    `unconfirmed`.
  - In V2, displays an informational restart note below the label.
  - **Restart required**: Whenever the selected locale differs from the active runtime locale (`i18n.getLocaleForTranslation()`), renders a **"Restart app"** button calling `lifecycleApi.restart()`.

### 2.3 Content Preferences / Explicit Content
1. **Allow Explicit Content** (`id="desktop.settings.explicitContentFilter"`):
   - Unlocked title: `"Allow explicit content"`. When `explicitContentForceDisallowed` is true (Family plan lock), title changes to `"Explicit content can't be played on this Family account"` (`63757`, `en.json`).
   - Description lines (confirmed in V2 reference capture `settings/v2-scroll-07-1440x900.png` and `63757`):
     - `"Explicit content (labeled with the "` + Explicit `E` badge (or `19+` badge in South Korea) + `" tag) is playable."`
     - `"When off, explicit music and podcasts are skipped, and explicit audiobooks (where available) are hidden."`
     - `"Changes may take a few minutes to take effect"` notice.
   - **Disabled** when `explicitContentForceDisallowed` is true (plan manager lock; tooltip in V2 explains `"Your plan manager has turned off explicit content."`). Search filter matches the title, locked title, and both description sentences.
2. **Personalized Recommendations (DSA Mode)** (`id="settings.dsaMode"`):
   - Shown when `enableDSASetting` (default `false`) is true AND `productState["dsa-mode-available"] === "1"`.
   - Toggle value is inverted (`!dsaModeEnabled`): turning personalized recommendations **OFF** opens a confirmation modal before setting `productState["dsa-mode-enabled"] = "1"`.
   - Requires being online; updates optimistically and rolls back with an error modal on failure.

### 2.4 Audio Quality
Formats are fetched via `settingsApi.quality.getFormats()` (`staleTime: 600000 ms`, `gcTime: 3600000 ms`).
1. **Streaming Quality** (`id="desktop.settings.streamingQuality"` / `id="desktop.settings.remoteStreamingQuality"`):
   - Available options filtered by `maxSupportedQuality`: **Automatic**, **Low** *(hidden on eligible remote devices)*, **Normal** *(hidden on eligible remote devices)*, **High**, **Very High** (`>= VERY_HIGH`), **Lossless** (`=== LOSSLESS`), and **Petrel** *(when enabled and supported)*.
   - `maxSupportedQuality` is the value `audio-quality` of the product state: `0` standard, `1` very high, `2` lossless
     (modules `18163`, `78509`, `26924`). gravify offers Lossless with `2`. It has no confirmation before it. `unconfirmed`:
     no account with `2` was at hand, so neither the value nor a song without loss was seen in the running client.
   - **Remote Connect device behavior**:
     - Active when lossless/quality menu UI is enabled, connected to a remote device, and `remoteQuality.maxSupportedQuality !== AUTOMATIC`. Shows the remote device icon and name in green (`textBrightAccent`), plus a note if capped at Very High.
     - **V1**: Displays **both** the remote device dropdown AND the local *"This computer"* dropdown below it.
     - **V2**: Replaces the local dropdown with the remote device dropdown (hides *"This computer"* while remote quality is controllable).
   - **Lossless upgrade confirmation modal**: When upgrading from a lower quality to **Lossless** (`selected === LOSSLESS && selected > currentQuality`), opens a `420px`-wide `encore-light-theme` confirmation dialog (`padding: 32px`, `border-radius: 8px`, backdrop `rgba(0,0,0,0.5)`, closes on `Escape`, overlay click, or Cancel) before applying.
2. **Download Quality** (`id="desktop.settings.downloadQuality"`):
   - Includes info icon tooltip (`showDelay: 0`). In V2 while connected to a remote device, displays a subdued `"This computer"` sub-label to clarify it applies locally.
   - Selecting **Lossless** triggers an informational snackbar notice (`download-in-lossless`).
3. **Auto-Adjust Quality** (`id="desktop.settings.automatic-downgrade"`):
   - Toggle with info tooltip (`showDelay: 0`). Disabled in V2 when connected to a remote device (with explanatory tooltip).

### 2.5 Audio Output
Shown only when output device selection is enabled (`(Windows && enableExclusiveModeSetting)` OR `(macOS && enableExclusiveModeSettingOnMac)` OR `(developerMode && enableExclusiveModeDev)`).
1. **Output Device Dropdown** (`id="desktop.settings.outputDevice"`): Lists detected audio outputs; disconnected/unavailable devices render as disabled `<option>` entries.
2. **Exclusive Mode Toggle** (`id="desktop.settings.exclusiveMode"`): Shown **only** when a specific non-default device is selected (`selected !== defaultId`). Includes warning/explanation text and link to `https://support.spotify.com/article/exclusive-mode`.
3. **Force Volume Toggle** (`id="desktop.settings.forceVolume"`): Shown **only** when Exclusive Mode is enabled AND `enableForceVolumeInExclusiveMode` (default `false`) is true.

### 2.6 Volume Controls & Graphic Equalizer
In V2, when connected to a remote Connect device, the *Volume Controls* section header displays an active-device subtitle with the remote device's icon and name in green (`textBrightAccent`).
1. **Normalize Volume** (`id="desktop.settings.normalize"`):
   - Disabled in V2 on remote devices unless `enable_controlling_remote_device_normalization` (default `false`) is true AND `remoteDevice.supportsRemoteNormalization`.
   - **Headphone filter (Puffin) override guard**: When headphone normalization override is active and onboarded, toggling normalization or selecting any Volume Level above Quiet opens a confirmation dialog to disable the override first.
2. **Volume Level Dropdown** (`id="desktop.settings.loudnessEnvironment"`):
   - Options: **Quiet**, **Normal**, **Loud**. Disabled when Normalize Volume is off (or unsupported on remote device in V2). Forced to **Quiet** while Puffin override is active.
3. **Dynamic Podcast Volume / On-The-Fly Normalization** (`id="desktop.settings.otfn"`):
   - Shown when `enableOtfn` (default `false`) is true. Disabled in V2 on remote devices.
4. **Equalizer Toggle & 6-Band Graphic Equalizer** (`id="settings.equalizer"`, `id="desktop.equalizer.preset"`):
   - Shown when `enableEqualizer` (default `false`) is true AND `equalizerApi.isSupported()` (on Web when unsupported and upsell is active, renders a disabled greyed-out graph plus a desktop download upsell card that switches from column to row at `@container (width >= 600px)`).
   - Disabled in V2 on remote devices unless `enable_controlling_remote_device_equalizer` (default `false`) is true AND `remoteDevice.supportsRemoteEqualizer`, dimming the card to `opacity: 0.3` with a top-end tooltip.
   - **6 frequency bands**: `60 Hz` (`lowshelf`), `150 Hz` (`peaking`), `400 Hz` (`peaking`), `1 kHz` (`peaking`), `2.4 kHz` (`peaking`), `15 kHz` (`highshelf`), formatted as `<Hz>Hz` below `1000` and `<kHz>KHz` at `>= 1000`. At **`@container (width < 280px)`**, alternating frequency labels (`:nth-child(2n)`) shift down `16px` (`translateY(16px)`) to prevent overlap.
   - **Presets**: Built-in presets (`Flat`, `Acoustic`, `Bass Booster`, `Bass Reducer`, `Classical`, `Dance`, `Deep`, `Electronic`, `Hip-Hop`, `Jazz`, `Latin`, `Loudness`, `Lounge`, `Piano`, `Pop`, `R&B`, `Rock`, `Small Speakers`, `Spoken Word`, etc.), `Custom` (when modified), and saved custom presets (`<optgroup>`). Selecting any preset auto-enables EQ.
   - **Save Custom Preset Modal** (`data-testid="save-preset-modal"`, `width: 372px`, shown via *"Save preset"* button when preset is `"custom"`): Auto-focuses input; persists in `localStorage` under `eq_custom_presets`; caps input at **`100` grapheme clusters**; shows a blue (`#2e77d0`) character counter badge at **`>= 90`** clusters; validates non-empty and unique name; submits on `Enter` or Save button.
   - **Delete Custom Preset Button**: Shown when a saved custom preset is selected; deletes it and resets to `"flat"`.
   - **Reset Button**: Resets to `"flat"` and auto-enables EQ (positioned below the graph in V1; inline beside the preset dropdown in V2).
   - **Sliders & Canvas Curve** (`height: 200px`, `dir="ltr"`):
     - Vertical range inputs (`-12 dB` to `+12 dB`, `step: 0.1`, `60px` wide rotated `-90deg`, `cursor: row-resize`, `cursor: not-allowed` when disabled).
     - Moving a slider redraws the Hermite spline (`lineWidth: 4`, green `rgb(11%, 73%, 33%)` active or `rgb(179, 179, 179)` greyed out, `4px` radius white control dots, vertical gradient fill), auto-enables EQ, switches active preset to `custom`, and debounces `equalizerApi.setFilterGain(key, gain)` at **`100 ms`** (`maxWait: 200 ms`).
     - Switching presets animates the spline over **`18` animation frames** with cubic ease-in-out.

### 2.7 Your Library & Local Files
1. **Use Compact Library Layout** (`id="settings.library.compact-mode"`): Toggles Your Library between default and compact list view.
2. **Show Local Files** (`id="settings.showLocalFiles"`): Toggles local audio files visibility.
   - In ours the row "Local Files" stands below the pinned items of Your Library while it is on, also without a folder, with no
     filter and under "Playlists". The answer of the server (`libraryV3`) does not have this row: the official client puts it in
     on the PC (`18163`). Where it puts it when another order is chosen is `unconfirmed`.
3. **Show Songs From** (shown only when Show Local Files is on):
   - Fetches sources via `localFilesApi.getSources()` and subscribes to `SOURCES_UPDATE`.
   - Lists default OS sources (`Downloads`, `iTunes`, `My Music`, `Windows Music Library`) and custom folders, each with an enable/disable toggle.
   - **"Add a source"** button opens native OS folder picker (`localFilesApi.browseForFolder()`), adds the folder, refreshes sources, and announces the addition via a screen-reader live region.
4. **Import Music**: External link (`target="_blank"`) to `https://www.spotify.com/import-music`.

### 2.8 Display, Videos & Canvas, and Zoom / Layout Density
1. **Show the Now-Playing Panel on Click of Play** (`id="settings.npv"`).
2. **Open Expanded Video View Automatically** (`id="settings.expandedVideoView"`): Shown when `enableImprovedCinemaModeOpenOnMusicVideoPlayback` (default `false`) is true.
3. **Show Announcements About New Releases** (`id="settings.showMusicAnnouncements"`): Hidden for free-tier accounts (`catalogue === "free"`).
4. **Show Desktop Notifications When the Song Changes** (`id="settings.trackNotifications"`): Shown when `enableTrackChangeNotificationsToggle` (default `false`) is true AND OS notification availability is `AVAILABLE` or `UNAUTHORIZED`. When `UNAUTHORIZED`, displays a permission prompt and replaces the toggle with an **"Open OS settings"** button.
5. **Show Desktop Overlay When Using Media Keys** (`id="settings.systemMediaControlsEnabled"`): Shown when `client_capabilities.can_show_system_media_controls` is true.
6. **Open Miniplayer Automatically When Minimized** (`id="settings.miniplayerAutoOpen"`): Shown when `enablePiPMiniPlayerAutoOpenOnDesktop` (default `"off"`) is not `"off"` (defaults to on when the flag is `DEFAULT_ENABLED`).
7. **See What Your Friends Are Playing** (`id="settings.showFriendActivity"`): Toggles Friend Activity right sidebar panel.
8. **Context Menu Keyboard Shortcuts** (`id="settings.context-menu-shortcuts"`): Shown when `enableContextMenuShortcuts` (default `false`) is true.
9. **Videos and Canvas Section** (includes `"Changes may take a few minutes to take effect"` notice):
   - **Music Videos** (`id="settings.videos-and-canvas.music-videos"`, gated on `showMusicVideoSettings`, default `false`).
   - **Canvas** (`id="settings.videos-and-canvas.canvas"`).
   - **All Other Videos** (`id="settings.videos-and-canvas.all-other-videos"`, includes podcast-video note in V1).
   - Any locked toggle disables itself with tooltip explaining it cannot be changed.
10. **Zoom / Layout Density** (`settingsApi.viewportZoom`):
    - Horizontal radio group of 7 discrete steps: **`70%`, `80%`, `90%`, `100%`, `110%`, `120%`, `130%`** (out-of-step values snap to nearest step).
    - Three clickable preview thumbnails above the radio bar (`tabIndex: -1`, `scale(1.04)` on hover, green `#1db954` accent when selected): **Compact** (`70%`), **Balanced** (`100%`), **Larger** (`130%`).
    - **Reset button** (`id="web-player.settings.zoom.reset-button"`): Resets zoom to `100%`. Shown only while the zoom is not `100%` (module `63757`; the captured V2 page at `100%` has no such button).
    - Displays keyboard shortcut hint (`Ctrl+` / `Ctrl-` on Windows/Linux, `Cmd+` / `Cmd-` on macOS).

### 2.9 Social & Profile Visibility
1. **Private Session** (`id="desktop.settings.privateSession"`): While enabled, disables Listening Activity, Who Can View Your Activity, and Recently Played Artists toggles (with explanatory tooltips in V2).
2. **Share My Listening Activity on Spotify** (`id="desktop.settings.shareListeningActivityInChats"`): Description adapts when `listenAlongExperience` is not `"off"`. Disabled (and visually unchecked) during Private Session.
3. **Who Can View Your Listening Activity** (`id="desktop.settings.whoCanViewActivity"`): Subtitle displays current follower count. Dropdown options: **All followers** (sets both `shareListeningActivity = true` and `shareListeningActivityInChats = true`) vs **People you choose** (sets `shareListeningActivity = false`, `shareListeningActivityInChats = true`). Disabled when Private Session is on OR listening-activity sharing is off. The second option carries the number of people from `POST /listening-activity/v1/audience` (`People you choose (12)`), 0 until the answer is there. The menu is not a list of names: each entry has a title and below it, 4 px apart and subdued, a line that says what it means, and is at least 300 px wide (`63757`, `_Component38`, `unconfirmed` in the running client). The official menu has a check only at All followers. gravify checks the one that is chosen, and leaves the number out until it is known.
4. **Connected Apps**: External link to `https://www.spotify.com/account/apps/`.
5. **Show My Recently Played Artists on My Public Profile** (`id="desktop.settings.publishTopArtists"`): Disabled (and visually unchecked) during Private Session.
6. **Show My Follower and Following Lists on My Public Profile** (`id="desktop.settings.showFollows"`): Updates profile privacy optimistically with rollback + generic error snackbar on failure.
7. **Publish My New Playlists on My Profile** (`id="desktop.settings.newPlaylistsPublic"`).
8. **Show Playlists on My Profile** (`id="desktop.settings.playlistsOnProfile"`): Optimistic profile-privacy update with rollback + error snackbar.
9. **Make New Playlists Public by Default** (`id="desktop.settings.listPrivacy"`, inverted against `listPrivateByDefault`): Gated on `enableListPrivateByDefaultSetting` (default `false`).
10. **View More Account Privacy Options**: External link to `https://www.spotify.com/account/privacy/`.

### 2.10 Playback / Listening Controls & Track Transitions
1. **Autoplay** (`id="global.settings.autoplayInfo"`): Hidden when DSA mode is enabled; disabled in V2 on remote devices.
2. **Crossfade Songs** (`id="desktop.settings.crossfadeTracks"`, gated on `crossfade_enabled`, default `true`):
   - Toggle + slider **`0 s` to `12 s`** (`0–12000 ms`, `step: 1000 ms`; updates preview during drag, commits `audioCrossfadeMs` on drag end).
   - **V1 vs V2**: Slider hides when toggled off in V1; stays visible but dimmed (`opacity: 0.3`, `cursor: not-allowed`, non-interactive) when toggled off in V2.
3. **Gapless Playback** (`id="desktop.settings.gapless"`): Disabled while value is loading (`undefined`).
4. **Automix** (`id="desktop.settings.automixInfo"`, gated on `automix_enabled`, default `true`): Disabled in V2 on remote devices.
5. **Mono Audio** (`id="desktop.settings.monoDownmixer"`): Disabled in V2 on remote devices.
6. **Shuffle Mode** (`id="shuffle-mode-dropdown"`, gated on `enableShuffleSettings`, default `false`, AND `!dsaMode`): Dropdown selecting **Fewer repeats** (value `FRESH` in running client `1.3.14.3042`) vs **Standard** (not `"Classic"` / `"FEWER_REPEATS"`), with link to `https://support.spotify.com/article/shuffle-play/`.
7. **Include Smart Shuffle in Play Modes** (`id="desktop.settings.smartShuffle"`, default `true`): Gated on `enableCentralisedSmartShuffleToggle` (default `false`) + `productState["smart-shuffle"]`, and hidden when DSA mode is enabled.

### 2.11 Startup and Window Behavior
1. **Open Spotify Automatically After You Log Into the Computer** (`id="desktop.settings.autostart"`): Dropdown with **Minimized**, **Yes** (`NORMAL`), **No** (`OFF`).
2. **Enable Launcher** (`id="desktop.settings.enableLauncher"`): Platform/store gated:
   - Windows Store (`windows_store`): `enableLauncherAutoStartToggleWindowsStore` (default `true`).
   - Windows non-Store: `enableLauncherAutoStartToggleWindowsNonStore` (default `false`).
   - macOS: `enableLauncherAutoStartToggleMacOS` (default `false`).
   - Linux: hidden.
3. **Close Button Should Minimize the Spotify Window** (`id="desktop.settings.closeShouldMinimize"`): Hidden on macOS.

### 2.12 Compatibility (Windows Only)
Shown **only** on Windows (`/^win/i.test(navigator.platform)`):
- **Enable Hardware Acceleration** (`id="desktop.settings.enableHardwareAcceleration"`): Displays description and restart note in **V2 only** (V1 shows the toggle label only).

### 2.13 Storage
Polls `storageApi.getStatistics()` on a **`1500 ms`** interval while mounted (first read occurs at `1500 ms`; displays `"Loading"` until then, or `"Something went wrong"` on error).
1. **Downloads (`<currentLockedSizeMB> MB`)** (`id="desktop.settings.downloads"`): **"Remove all downloads"** button (disabled when offline, loading/error, or `0 MB`) opens confirmation dialog.
2. **Cache (`<currentSizeMB - currentLockedSizeMB> MB`)** (`id="desktop.settings.cache"`): **"Clear cache"** button (disabled when loading/error or `0 MB`) opens confirmation dialog.
3. **Offline Storage Location** (`id="desktop.settings.offline-storage"`): Displays current path (`word-break: break-all`) + **"Change location"** button opening native directory chooser. Choosing a different path reveals a **"Restart app"** button calling `lifecycleApi.restart()`.

### 2.14 Proxy
Form width `400px`, spanning full row width; text inputs `height: 40px`, background `#333`, white text, `font-size: 14px`.
- **Proxy Type Dropdown** (`id="network.proxy.mode"`):
  - `0`: **Auto-detect** (`data-testid="auto-detect"`)
  - `1`: **No proxy** (`data-testid="no-proxy"`)
  - `2`: **HTTP** (`data-testid="http"`)
  - `3`: **SOCKS4** (`data-testid="socks4"`)
  - `4`: **SOCKS5** (`data-testid="socks5"`)
- **Conditional fields** (shown for HTTP `2`, SOCKS4 `3`, SOCKS5 `4`; hidden for `0` and `1`):
  - **Host** (`id="network.proxy.host"`, text) & **Port** (`id="network.proxy.port"`, `type="number"`): Combined into `proxySettings.address` as `<host>:<port>@<http|socks4|socks5>`.
  - **Username** (`id="network.proxy.user"`).
  - **Password** (`id="network.proxy.pass"`, `type="password"`): **Hidden for SOCKS4 (`3`)**.
- **Restart required**: Changing any proxy field reveals a **"Restart app"** button calling `lifecycleApi.restart()`.

### 2.15 Employee Settings (Internal Only)
Shown only when `settingsApi.employee.isEmployee` is true:
- **Enable Developer Mode** (`id="settings.developerMode"`): Toggling shows a `7000 ms` restart snackbar (`"Restart now"` CTA) plus an inline **"Restart app"** button.
- **Show Chrome Toolbar** (`id="settings.chromiumToolbar"`): Toggling reveals an inline **"Restart app"** button.

---

### 2.16 Measurements (V2)

Read from the style sheet of module `63757` and measured in the captured pages of client `1.3.14.3042` at 800x600,
1440x900 and 1920x1080. Lengths are CSS pixels.

- **Rows** stand 12 px apart. The label takes two thirds of the row, the control one third, with a gap of 24 px. The
  control is centered on the row, except that of "Allow explicit content", which stands at the top.
- **Text**: titles and descriptions are 14 px on lines of 20 px, 4 px apart. In "Storage" the lines are 22 px high and
  2 px apart. A **note** starts with a 12 px information sign and is indented by 16 px. The note about the delay stands
  once under the heading "Video and Canvas".
- **Switch**: 42 x 24, knob 20, white. Ground `#535353` off and `#1db954` on, under the pointer `#b3b3b3` and `#1ed760`.
  Disabled at 40 %.
- **Select**: 32 px high, as wide as its longest option and 64 px, never wider than the column of the control. Its
  letters stand 0.24 px further apart. The text is cut 47 px before the right edge without an ellipsis. **gravify
  differs:** the select grows to its longest option up to half of the row, and the label breaks into more lines instead.
  Only what is longer than that, such as the name of a device, ends with an ellipsis. The presets of the
  equalizer go to a second line when they do not fit beside "Reset". "Download quality" is as wide as "Streaming quality" because it has the option "Automatic" too.
- **Buttons**: 32 px high. The label breaks when the button would be wider than the column: two lines are 48 px high at
  800x600 ("Remove all downloads", "Change location"). A button that opens the browser has a 12 px arrow sign.
- **Key caps** in the text of the zoom: 28 px high, 13 px wider than the letters and at least 24, line 1 px, 4.5 px
  apart. Their line is 32 px high.
- **Explicit badge** in the text: 16 x 16. **"Beta"** beside "Audio output": 16 px high, green.
- **Zoom panel**: 209 px high, radius 8. Three pictures of 84 x 65 at the first, fourth and seventh step, the steps
  below them with circles of 16 px, a line of 1 px between them, the percentages under them.
- **Crossfade**: the rail takes 60 % of the label column, "5 sec" stands 8 px beside it. Turned off, the rail is empty
  and both are at 30 %.
- **Equalizer**: panel of 390 px, the graph of 200 px starts 111 px below its top, `+12dB` and `-12dB` at its left. The
  curve stays green while the equalizer is off. The search field finds the panel under "Equalizer".

At 800x600 the select of the proxy keeps its 400 px and the page scrolls sideways. gravify keeps it inside the page.

## 3. Unresolved Server Flags Summary

Defaults read from `52016` and `43395`; live values on the running account must be read later (`running client: unconfirmed`):
- `enableDesktopSettingsReorganization` (default `false`): Switches between V1 and V2 settings layouts.
- `enableAgeAssuranceSettings` (default `false`), `enableAgeAssuranceLocalFlow` (default `true`).
- `enableParentalControlsSettings` (default `false`).
- `enableDSASetting` (default `false`).
- `enableExclusiveModeSetting` (default `false`), `enableExclusiveModeSettingOnMac` (default `false`), `enableForceVolumeInExclusiveMode` (default `false`).
- `enableEqualizer` (default `false`), `enable_controlling_remote_device_equalizer` (default `false`), `enable_controlling_remote_device_normalization` (default `false`), `enableOtfn` (default `false`).
- `enableContextMenuShortcuts` (default `false`), `enableTrackChangeNotificationsToggle` (default `false`), `enablePiPMiniPlayerAutoOpenOnDesktop` (default `"off"`), `enableImprovedCinemaModeOpenOnMusicVideoPlayback` (default `false`), `showMusicVideoSettings` (default `false`).
- `listenAlongExperience` (default `"off"`), `enableListPrivateByDefaultSetting` (default `false`).
- `crossfade_enabled` (default `true`), `automix_enabled` (default `true`), `enableShuffleSettings` (default `false`), `enableCentralisedSmartShuffleToggle` (default `false`).
- `enableLauncherAutoStartToggleWindowsStore` (default `true`), `enableLauncherAutoStartToggleWindowsNonStore` (default `false`), `enableLauncherAutoStartToggleMacOS` (default `false`).

## 4. Where gravify differs

What every row does and how that is known stands in `docs/settings-check.md`. The page leaves out rows that would do nothing:
expanded video view, new release announcements, download quality, downloads, music videos and the switch for the
translation of lyrics (the button beside the lyrics is one).

- **Language**: 23 languages by the names they give themselves, in the order of the official client, at once and without
  a restart. See `docs/languages.md`. Numbers and dates follow the chosen language, not the system. The requests name the
  language with the code of 2.2, and what was fetched before is outdated. That the server then answers in that language is
  `unconfirmed`. A new installation starts in the language of the system, others keep theirs.
- **Search**: finds the English words and those of the language of the page. `I`, `İ`, `ı` and `i` count as one letter.
- **Reduce motion**: a row of our own. Off at first. Pages, menus and dialogs change without moving and clips do not play.
- **Other videos**: the clips of the feeds on Home. Switched off, their addresses are not asked for either.
- **Streaming quality**: no "Low", because no format below the one of "Normal" is played. An old "Low" counts as "Normal".
  While another device plays, the row is locked: it says nothing to that device.
- **Auto-adjust quality**: see `audio.md`, 6. "Automatic" always adjusts.
- **Crossfade**: begins at 5 s. The official client begins at 0 s, where the switch alone is not heard. An old 0 becomes 5 s.
- **Cache size**: a row of our own, 256 MB to 8 GB. It is for songs; pictures keep up to 256 MB beside it. A smaller size
  makes room at once.
- **Buttons in the player bar**: a row of our own, see `now-playing-bar.md`, 5.11. "Choose" opens the list of the right click.
- **Strip at the right edge**: a row of our own, on at first. See `right-panel.md`, 5.
- **Links**: a row of our own. `spotify:` addresses open in gravify, and go back to the program that had them.
- **A damaged value** in the settings file falls back to its default; the others stay.
