# Connect and Device Picker Specification

Clean-room specification of Spotify Connect, the Device Picker panel, device discovery, transfer, volume, and the bottom Connect Bar in the official Windows desktop client, derived from `xpui` version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. Section 9 names the source of each point. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. Host Panel, Opening, and Discovery Lifecycle

Evidence: `55033`, `18163`, `29963`, `43395`.

- **Host panel**: Right sidebar panel (`panel: DevicePicker`, title `"Connect"`, `focusTransferId: "DEVICE-PICKER"`, `aria-label="Connect to a device"`). Opening, closing, width limits, and panel transitions follow [global-shell.md](./global-shell.md) and [now-playing-bar.md](./now-playing-bar.md).
- **Native bridge**: Communicates over Esperanto with three services:
  - `spotify.connect.esperanto.proto.ConnectService` (`state`, `performDiscovery`, `refreshCluster`, `wakeSleepingClusterDevices`, `transfer`, `pull`, `logout`, `setPreferredIncarnation`).
  - `spotify.connect.esperanto.proto.ConnectVolumeService` (`volume`, `localVolume`, `volumeSet`, `volumeUp`, `volumeDown`, `onEnablingLocalPlayback`).
  - `spotify.connect.esperanto.proto.DodoService` (multi-stream / Dodo secondary streams).
- **Continuous state subscription**: On initialization, `ConnectService.state` is subscribed with `{ includeLocalDevice: true, showOfflineDevicesInCore: true, showOfflineAmazonDevicesAsOnline: true }`.
  - If no device reports `isActive: true`, the local device (`isLocal: true`) is promoted to `isActive: true` locally.
  - Connection status is derived as:
    - `connecting`: any non-active device has `isConnecting === true`.
    - `connected`: active device exists and `!activeDevice.isLocal`.
    - `not_connected`: active device is local (or none).
- **Discovery triggers**:
  - On Connect API startup: calls `ConnectService.performDiscovery({})` once.
  - Every time the Device Picker mounts: calls `startActiveDiscovery()`, which invokes `performDiscovery({})`, `refreshCluster({})`, and `wakeSleepingClusterDevices({})` in parallel.
  - When `enableJamResolveForDevicePicker` (default `false`) is enabled, also listens to local-network Jam scanning (`DesktopLocalJam.StartScanning`, `SCAN_UPDATE`) and `ConnectService` updates, throttled every **`500 ms`** (`leading: true, trailing: true`) to call `socialConnectApi.resolveJam(...)`, then merges resolved Jam devices into the list after a **`100 ms`** trailing throttle (`leading: false, trailing: true`).

---

## 2. Device List Structure, Grouping, and Ordering

Evidence: `55033`, `42743`, `18163`, `43395`.

### 2.1 Top Card: Current Device Header (`id="device-picker-header"`)
- Always rendered at the top of the panel (`role="group"`, `aria-label="Current device"`).
- Displays the active device's icon tinted `textBrightAccent`, device name, and single-line subtitle joining non-empty parts with `" • "`:
  1. `"This computer"` (when a formatted audio-output device name is displayed as the main title).
  2. `"Google Cast"` (when active device type is `CAST_AUDIO` or `CAST_VIDEO`; not suppressed by `hideCastInfo`).
  3. Audio quality / headphone filter subtitle if active.
- When headphone audio enhancement (Puffin) is available for the active local device **or** product state `is-pigeon === "1"`, clicking the header opens the Puffin / audio-device panel and displays a trailing chevron (`aria-label` from `more.label.context`).
- Below the active device header:
  - **"Auto-invite people nearby to a Jam"** toggle (`id="jam.broadcasting"`, hidden when broadcast status is `BROADCAST_STATUS_UNKNOWN` or `BROADCAST_UNAVAILABLE`). See [jam.md](./jam.md).
  - If in an active Jam on the front stream: displays the Jam facepile and `"<Host>’s Jam"` link (clicking opens the Queue panel).
  - (Seen in capture `panels/devices`, with "Start a Jam".) Otherwise, if Jam creation is eligible and multi-stream (`dodo.canView`) is **not** active (`showStartJam: !canView`): displays `"Listen with friends anywhere"` and secondary button `"Start a Jam"`.
- **Contextual Message Box** (below the Current Device card, only when `currentDevice.isLocal === true`): Priority-sorted dismissible card (`required: 1000`, `high: 500`, `normal: 300`, `low: 100`), currently used for the headphone enhancement onboarding prompt. Dismissals are stored in `localStorage` (`messagebox-usage-store`) and suppressed for `messageBoxMinDaysAfterDismissed` days (default **`30`** days, `live: 30`).

### 2.2 Available Devices List & Network Sections
- **Items included**:
  - All Connect devices where `!isActive` and `name.length > 0`.
  - System audio outputs (built-in speakers, headphones, USB, Bluetooth, AirPlay) excluding the currently selected system output (and excluding built-in speakers when playback is active on a remote device).
  - Resolved nearby Jam devices (only when `enableJamResolveForDevicePicker` is `true`, `visibility.persistentSurface !== false`, and not matching the active Jam's `hostActiveDeviceId`).
- **Sorting order** (applied before splitting by network):
  1. **Local device first** (`isLocal === true`, or built-in speakers for system audio outputs).
  2. **Recently transferred devices** (devices present in `recentTransfersMap`, keyed by `connectStateId` or `system-audio-output:<id>`), sorted by **most recent transfer timestamp descending**; ties broken alphabetically by lowercase `name` (`localeCompare`).
  3. **All remaining devices**, sorted alphabetically by lowercase `name` (`localeCompare`).
- **Network grouping**:
  - When **any** device has `isLocalNetwork === false` (remote/other-network devices exist), splits into two sections:
    1. Local network section: when empty, renders heading `"No devices found on this network"` (`h3`, `bodyMedium`, `textSubdued`, `id="local-network-heading"`); when non-empty, renders the local-network device list (including system audio outputs and nearby Jams) directly with **no visible heading** above it (the `"On this network"` string is computed but not rendered because the `<h3>` is guarded on `localNetworkDevices.length <= 0`).
    2. Remote network section: heading `"On other networks"` (`h3`, `bodyMedium`, `textSubdued`, `id="other-networks-heading"`) followed by non-local-network devices.
  - When **all** devices are on the local network, renders a single flat list without network subheadings.
- **Google Cast placeholder row** (web player only when Cast framework reports devices available): Row `"Google Cast devices"` with disconnected Cast icon; disabled whenever playback transfer is restricted (`disallowTransferringPlaybackReasons.length > 0`).
- **Multi-stream (Dodo) controls**:
  - If an available device is running a background stream (`!stream.isFront` matching `logicalPlaybackIdentifier`), its subtitle shows `"<Track Name> • <Contributors>"` (or `"In use"` fallback while loading/errored).
  - When multi-stream (`dodo.canView`) is enabled, a sticky footer bar replaces the header's `"Start a Jam"` row and renders up to two side-by-side secondary buttons: `"Start a Jam"` (or negative `"End Jam"` if hosting an active Jam) alongside `"New stream"` (when `<= 1` stream exists and `canCreate` is true) or negative `"End stream"` (when `> 1` streams are active).
- **Footer external links** (always below the device list or troubleshooting list):
  - `"Don’t see your device?"` -> `https://support.spotify.com/article/spotify-connect/` (opens in external browser).
  - `"What can I connect to?"` -> `https://www.spotify.com/connect?utm_campaign=connect&utm_medium=app&utm_source=desktop` — **only shown when the active UI locale is `en` or `en-GB`**.

### 2.3 Empty State ("No other devices found")
Shown when no non-local Connect devices, no Cast placeholder, and no alternate system audio outputs are available:
- Heading (`h2`, `bodyMediumBold`, `textBase`): `"No other devices found"`.
- Troubleshooting checklist (`data-testid="device-picker-troubleshooting-list"`):
  1. Wi-Fi icon — `"Check your WiFi"` / `"Connect the devices you’re using to the same WiFi."`
  2. Multi-device icon — `"Play from another device"` / `"It will automatically appear here."`
  3. On desktop: Speaker icon — `"Restart your speaker"` / `"Or follow setup instructions if it’s a new device."` (On web: `"Switch to the Spotify app"` / `"The app can detect more devices."`, clicking navigates to `/download`.)
- Followed by the external help links above.

---

## 3. Device Types, Icons, Groups, and Per-Device Context Menu

Evidence: `61588`, `61663`, `55033`, `18163`, `43395`.

### 3.1 Device Type & Audio Output Icon Mapping
Priority order when choosing a device's icon:
1. **Local active device with selected system audio output**:
   - Headphones (`BUILT_IN` or `USB` transport) -> **Headphones** icon.
   - Speakers (`USB` transport) -> **Speaker** icon.
   - Bluetooth external accessory: `HEADPHONES` -> **Headphones**; `SPEAKER` -> **Speaker**; `FACE_WEARABLE` -> **Glasses/wearable** icon; `UNKNOWN` falls back to terminal type (`HEADPHONES` -> Headphones, `SPEAKERS` -> Speaker).
2. **Multi-speaker group (`isGroup === true`)**: Overrides device type with the **Multi-speaker group** icon.
3. **Device type enum**:
   - `computer`, `chromebook` -> **Computer** icon.
   - `tablet` -> **Tablet** icon.
   - `smartphone` -> **Smartphone** icon.
   - `speaker`, `cast_audio`, `audio_dongle`, `homething` -> **Speaker** icon.
   - `tv`, `stb`, `cast_video` -> **TV** icon.
   - `avr` -> **AVR (Audio/Video Receiver)** icon.
   - `game_console` -> **Game console** icon.
   - `smartwatch` -> **Smartwatch** icon.
   - `automobile`, `carthing` -> **Car** icon.
   - `unknown` / fallback -> **Generic device** icon.
4. **System Audio Output rows**: `AIRPLAY` -> AirPlay icon; `HEADPHONES` -> Headphones icon; `BUILT_IN` -> Computer icon; `SPEAKERS` -> Speaker icon; fallback -> Generic device icon.
5. **Technology / Subtitle Icons**:
   - Cast devices (`cast_audio`, `cast_video`) show the **Google Cast** icon and subtitle `"Google Cast"` unless `hideCastInfo` (default `false`) is true or a status/error subtitle takes precedence.
   - Local device with Bluetooth output shows the Bluetooth icon and subtitle `"Connected to <device_name>"` (wired/USB headphones show `"Wired Connection"`).

### 3.2 Per-Device Context Menu (`...` button)
Rendered on enabled non-local devices when **either** `canLogout` is true (`supportsLogout && !isLocalNetwork`, where `supportsLogout` excludes the local device and excludes `"spotify"` web/mobile-web players) **or** `incarnation` has both `"cast"` and `"connect"` available; on disabled devices, only `canLogout` is passed (never `incarnation`, and `OnNetworkDeviceList` disabled devices omit the menu button):
1. **"Log out of this device"** (when `canLogout` is true): Calls `ConnectService.logout({ connectDeviceIdentifier: deviceId })`.
2. **"Choose how to connect"** radio group (enabled devices only, when `incarnation` is present and supports both `"cast"` and `"connect"`):
   - `"Auto"` (`aria-checked` when `preferredReason !== "user_selected"`): Calls `ConnectService.setPreferredIncarnation({ deviceId: id.replace("cluster_", ""), preferredLoginType: undefined })`.
   - `"Spotify Connect"` (Connect icon) and `"Google Cast"` (Cast icon): Calls `ConnectService.setPreferredIncarnation` with `CONNECT` or `CAST` (`deviceId` stripped of `"cluster_"` prefix). Selecting the already-active choice logs a no-op interaction.

---

## 4. Playback Transfer, Takeover Confirmation, and System Audio Outputs

Evidence: `55033`, `18163`, `58870`, `29963`.

- **Transfer to a remote device**:
  - If the device is **not** marked in-use and has no resolved Jam token: calls `ConnectService.transfer({ connectDeviceIdentifier: deviceId, loggingParams })` and records `connectStateId` in `recentTransfersMap`.
  - If the device has a **resolved Jam token** (`enableJamResolveForDevicePicker === true`): instead of transferring directly, opens either `JOIN_NEARBY_JAM` or `JOIN_LISTENING_SESSION` modal (the latter includes `"Take over this speaker"`, which calls `transferPlayback` directly). See [jam.md](./jam.md).
- **Pull back to this computer (`"This computer"`)**:
  - Calls `ConnectService.pull({ pullType: PULL_TYPE_MOVE_PLAYBACK, loggingParams })`.
- **In-Use Device Takeover Confirmation (multi-stream / Dodo)**:
  - Clicking an in-use device (local or remote) keeps the picker open and shows a confirmation dialog (`confirmButtonColorSet="brightAccent"`):
    - Title: `"This will stop what's playing on this computer"` (local) or `"This will stop what's playing on <deviceName>"` (remote).
    - Description: `"You'll remove everyone from this device and their queue will be lost."` if that stream has an active Jam; otherwise `"Your stream will move to this device."`.
    - Buttons: `"Continue"` (executes pull/transfer and closes picker) and `"Dismiss"`.
- **Selecting a System Audio Output**:
  - Registers transfer attempt (`system-audio-output:<id>`), switches Spotify's audio output to that OS device, closes the picker, and if playback was active on a remote Connect device (`isActive && !isLocal`), also pulls playback back to the local device (`PULL_TYPE_MOVE_PLAYBACK`).
- **Not on this account.** All of this is behind the switch `enableSystemAudioOutputsInDevicePicker` (52016, 62167, 73513),
  which is off by default. Seen in the running client: capture `panels/devices` was taken on a PC with several outputs
  and lists none, only "No other devices found". gravify lists none either. An output is chosen in the settings.
- **The name of this computer** (16283, 1977) depends on the output in use. A cable (USB, or headphones on the built-in
  sound card) is "Wired Connection", which is what the capture shows. Bluetooth and headphones of any other kind have
  their own name with "This computer" below it. Everything else, such as built-in speakers or a monitor, is "This
  computer". How the client tells the kinds apart on Windows is `unconfirmed`. gravify asks Windows who found the device
  (`USB`, `HDAUDIO`, `BTH...`) and for its form factor.
- **System Audio Output Change Snackbar**:
  - When the OS default audio output changes while Spotify is pinned to a different selected output, displays a custom snackbar (`autoHideDuration: 7000 ms`, `identifier: "system-audio-output-change"`): `"Spotify is still playing on <device_name>"` with trailing CTA `"Change"`, which opens the Device Picker panel.

---

## 5. Volume Control (Local and Remote Devices)

Evidence: `18163`, `29963`, `now-playing-bar.md`, `settings.md`.

- **Wire scale**: `ConnectService` reports device `volume` as an integer in **`0..65535`**, normalized to floating-point **`0.0..1.0`** (`volume / 65535`) in XPUI.
- **Volume adjustment bridge**:
  - User slider/keyboard/mute changes call `PlaybackAPI.setVolume(volume)` -> `_playbackService.setVolume({ source: USER, volume })`.
  - `ConnectVolumeService` (`spotify.connect.esperanto.proto.ConnectVolumeService`) provides native streaming and step RPCs: `volume` (stream), `localVolume` (stream, divided by `65535` for the video player router), `volumeSet`, `volumeUp`, `volumeDown`, and `onEnablingLocalPlayback`.
  - Mute toggles store `_volumeBehindMute` locally (initialized to **`0.35`** before any non-zero volume update) before setting volume to `0`, and restore `_volumeBehindMute` on unmute.
  - Exclusive Mode / Force Full Volume (macOS and Windows): When enabled for the current audio device (`forceVolume:enabled:<deviceId>`), forces volume to `1.0` and locks core volume.
- **Remote device capability limits**: Exact per-device fixed-volume disabling (e.g. Cast/AVR/Jam `participantVolumeControl === "DISABLED"` disabling the slider or stepping volume in discrete hardware increments) is surfaced from native `PlaybackAPI` / `ConnectVolumeService` state into the Now Playing Bar volume slider (see [now-playing-bar.md](./now-playing-bar.md)); exact discrete step count for hardware Connect receivers is `running client: unconfirmed`.

---

## 6. Bottom Connect Bar (While Another Device Plays)

Evidence: `37089`, `58870`, `33069`, `43395`, `52016`, `dwp-now-playing-bar.css`.

### 6.1 Standard Bottom Connect Bar
- **Visibility**: Rendered below the main Now Playing Bar controls whenever **either** playback is active/connecting on a remote device (`isPlayingRemotely && remoteDeviceName && remoteDeviceType`) **or** an active Jam exists on the front playback stream. (Not rendered when local playback with no Jam.)
- **Dimensions & Styling**:
  - Height: **`24px`** (`16px` in compact variant), `border-radius: 4px`, `padding-inline: 2px 8px`, `display: flex`, `justify-content: flex-end`, `align-items: center`.
  - **Connected OR in a Jam**: Applies `encore-bright-accent-set` (Spotify green `#1ed760` background via `--background-base` inside the bright accent set, dark `#000000` text via `--text-base`).
  - **Connecting (and not in a Jam)**: Uses `background-color: var(--background-elevated-base)`.
- **Contents** (left to right inside the right-aligned bar):
  1. **Jam info** (when in an active Jam): Facepile + `"<Host>’s Jam"` (and Listen Along status when active; clicking opens Queue). When Listen Along host onboarding fires, anchors the `"<name> is listening along"` popover (`maxWidth: 450px`) here.
  2. **Vertical separator** (`1 × 16 px` rounded rect in `var(--essential-base)`): Shown only when BOTH a Jam and a remote Connect device are active simultaneously.
  3. **Remote device button**:
     - Leading icon: `small` Connect icon or Google Cast icon (`connected` vs `disconnected` state; hidden for all remote device types when `hideCastInfo` is `true`).
     - Label (`bodySmallBold`, `aria-live="polite"`):
       - Connecting: `"Connecting to <device_name>"`
       - Connected (no Jam): `"Playing on <device_name>"`
       - Connected (while in a Jam): omits `"Playing on "` and displays `<device_name>` alone.
     - **Click behavior**: Toggles the Device Picker right panel and transfers focus to `"DEVICE-PICKER"` when opening.
- **Inline Connect State & Popup Variants**: Both `enableNowPlayingBarConnectStateInline` (default `false`; **live: `false` — switched off on this account**) and `enableNowPlayingBarConnectPopup` (default `false`; **live: `false` — switched off on this account**) are off on the test account; when enabled, the inline flag replaces the full-width bottom Connect bar with the remote device name next to the playback quality label and the Jam facepile next to the Queue button in the trait-based Now Playing Bar.
- **Video-Over-Connect Placeholder**: When playing a video item while connected to a remote device (in the Now Playing View or main video area), replaces the video surface with `"Playing on <device_name>"` / `"Connecting to <device_name>"` and a `"Select another device"` button that opens the Device Picker.
- **Connect Nudge Popover**: Anchored to the Connect button (`maxWidth: 336px`, allowed during Cinema Mode, auto-dismisses after **`8000 ms`**, pauses dismissal on mouse hover and closes on mouse leave once the timer has elapsed, dismissed on close or click; suppressed when window lacks focus, Device Picker is open, or a blocking modal/VTO is open):
  - `"Listen from your speaker"`: triggers on local playback start/resume (non-ad/video) when an enabled local-network speaker/TV/AVR/Cast/console/dongle/STB is available and the default output is not headphones or Bluetooth/USB speakers; rate-limited to once every **`8 hours`** (`localStorage` key `"connect-nudge-triggered-at"`).
  - `"In beta, the DJ’s voice is unavailable on this speaker"`: triggers when playing Spotify DJ (`spotify:playlist:37i9dQZF1EYkqdzj48dyYq`) on a remote device with `!supportsDJNarration`.

---

## 7. Disabled Device States, Restrictions, and Errors

Evidence: `61588`, `61663`, `55033`, `18163`, `97471`, `xpui-root-dialogs.css`.

### 7.1 Disabled / Status Subtitles in Device Picker
Every `statusReason` on a device maps to an exact English subtitle:

| Status Reason | Subtitle Text | Extra Behavior |
| --- | --- | --- |
| `premium_required` | `"Get Spotify Premium to listen"` | Disabled row |
| `not_installed` | `"Install Spotify to listen"` | Disabled row |
| `unsupported_uri` | `"Can’t play this track"` | Disabled row |
| `media_disallow` | `"Can’t play this track"` | Disabled row |
| `incompatible` | `"Update this device and the Spotify app"` | Disabled row |
| `not_authorized` | PlayStation (`ps4` / `ps5` game console): `"Allow 'Turn On from Spotify' in Power Save Settings"`; all others: `"Unavailable"` | Disabled row |
| `unavailable` | `"Unavailable"` | Disabled row |
| `ad_playing` | `"This ad will end soon"` | Disabled row |
| `narration` | `"DJ segment will end soon"` | Disabled row |
| `waking_up` | `"Waking up..."` | Disabled row |
| `timed_out_wakeup` | `"Connect to WiFi and wake device"` | Disabled row |
| `managed_account_on_disallowed_device` | `"Not available for your account"` | Disabled row |
| `unsupported_version` | `"No longer works with Spotify"` (or `"This device is no longer supported. Click to learn more."` when `enableUnsupportedDeviceHelp` — module `52016`, default `false`, `live: false` — is `true`) | When `enableUnsupportedDeviceHelp` is `true`, clicking opens `https://support.spotify.com/article/connect-no-longer-supported/` in a new tab (hint `"Learn more"`) and keeps panel open |
| `restricted` | *(none on row)* | Clicking opens the **Restricted Device Modal** |
| `unknown` / default | `"Try restarting this device"` | Disabled row |

### 7.2 Connect Restrictions Modal
- Triggered when `connectRestrictions.getRestrictionState().isRestricted` is true (which marks every non-local device `isDisabled: true, statusReason: "restricted"`) and the user clicks a restricted device.
- **Appearance**: Light-theme native `<dialog>` modal (`encore-light-theme`, `width: 544px`, `padding: 32px`, `gap: 16px`, `border-radius: 8px`, `background: var(--background-base)`, `color: #000`, animated).
- **Text**: Title `"Sorry, we can’t connect to this device"`, body `"This device is restricted, please try again later."`, confirm button `"Got it"`.

---

## 8. Open / Unconfirmed Points

- Exact native C++ error handling when `ConnectService.transfer` or `ConnectService.pull` fails asynchronously (e.g., unreachable speaker or network timeout — whether native emits a toast, reverts `isConnecting`, or updates `statusReason` to `timed_out_wakeup` / `unavailable`).
- Exact remote volume step granularity (`volumeUp` / `volumeDown` step size and whether fixed-volume receivers hide or disable the volume slider in the live client).
- Exact behavior of multi-stream (Dodo) controls (`"New stream"` / `"End stream"`) and whether they are enabled on standard Windows Desktop accounts.

---

## 9. Dealer and connect-state

What `crates/gravify-engine/src/connect` speaks. Sources:

- **live**: seen on 2026-12-29 with our own login and our own test devices (`examples/connect_probe.rs`).
- **21014**, **85727**, **18163**: modules of `xpui` that were read. Not seen in the running client unless **live** is
  named too.
- **strings**: text constants of `Spotify.dll`. They show that a name exists, not how it is used.
- **librespot**: its `.proto` files (MIT), used for field numbers.
- **ours**: our choice. `unconfirmed` for the official client.

### 9.1 Connection

| Point | Source |
| --- | --- |
| `GET https://apresolve.spotify.com/?type=dealer-g2&type=spclient` names the hosts. Without an answer: `dealer.g2.spotify.com:443` | 85727, live (the fallback is code only) |
| WebSocket to `wss://<host>/?access_token=<token>`. The first message carries the connection id, in the header `Spotify-Connection-Id` or percent-encoded in `hm://pusher/…/connections/<id>` | 21014, live |
| `{"type":"ping"}` right after the connection id and then every 30 s, answered by `{"type":"pong"}`. No answer within 10 s means the connection is gone | 21014 |
| Messages have `uri`, `headers`, `payloads`. A payload is JSON, or base64 that is compressed when `Transfer-Encoding: gzip` is set | 21014, live |
| Requests have `key`, `message_ident`, `payload` (`compressed`: base64 of gzip). The reply is `{"type":"reply","key":…,"payload":{"success":…}}`. Until then the sender waits for the answer to its request | 21014, live |
| Waits between tries: 1 s, doubled up to 120 s, spread by a quarter in both directions. After 403 or 429 what `Retry-After` says, or 120 s. After 60 s of good connection the waits start small again | ours |
| A 401 replaces the token once. A second one, or a login that is gone, ends the tries | ours |

### 9.2 Requests

All go to the spclient host below `connect-state/v1`. With `Content-Type` and `Accept: application/json` both directions
are JSON with the field names of the protocol; 64-bit numbers are text. (live)

| Request | Purpose | Source |
| --- | --- | --- |
| `PUT devices/<id>` with `X-Spotify-Connection-Id` | registers the device and says what it plays. The answer is the cluster | live |
| `GET cluster?device_id=<id>` | the cluster without registering | strings, live |
| `POST player/command/from/<own id>/to/<id>` | `{"command":{"endpoint":…}}`. The answer comes once the other side has replied | live |
| `PUT connect/volume/from/<own id>/to/<id>` | `{"volume":0..65535}` | live |
| `POST connect/transfer/from/<own id>/to/<id>` | moves playback. The same id twice fetches it from the device that has it. `transfer_options.restore_paused`: `restore`, `pause`, `resume` | strings, live for `restore` and `pause` |
| `PUT devices/<id>/inactive?notify=true` | we stop being the active device | librespot, strings. We send it when leaving and do not look at the answer |
| `DELETE devices/<id>` | takes the device off the list at once | live |
| `POST connect/logout/from/<own id>/to/<id>` | the device forgets this account. No body | strings; the method is the text constant next to the address in `Spotify.dll`. Read the same way, volume, transfer and command have the methods that were seen live. Never sent to a real device |

`PUT` and `POST` without a body need `Content-Length: 0`, otherwise the answer is 411. (live)

The device id is 40 hexadecimal digits. An id with the prefix `hobs_` works too, but the official desktop client
registers without it, so we do the same. (live)

What we say about ourselves follows the entry of the official desktop client: type `COMPUTER`, model `PC desktop`,
64 volume steps, `spirc_version` 3.2.6. The brand is `gravify`, which is accepted. (live)

### 9.3 Messages

| Address | Meaning | Source |
| --- | --- | --- |
| `hm://connect-state/v1/cluster` | the cluster changed. JSON for a device that registered with JSON | live |
| `hm://connect-state/v1/player/command` (request) | a command for us: `message_id`, `sent_by_device_id`, `command` | live |
| `hm://connect-state/v1/connect/volume` | a volume for us, as protobuf `SetVolumeCommand`, field 1 | live, librespot |
| `hm://collection/…` | saved items changed | strings, not seen |
| `hm://playlist/…`, with `playlist/<id>` or `rootlist` in the address | that playlist, or the list of playlists changed | strings, not seen |

`hm://connect-state/v1/connect/logout` exists (strings). We do not announce `supports_logout`, so nobody should send it. The
messages of a Jam are described in [jam.md](./jam.md).

### 9.4 Who plays

- The cluster names one `active_device_id`. An empty one means nobody. `player_state` stays as it was. (live)
- A device becomes the active one with `is_active: true` in its `PUT`. While another one is active, `started_playing_at`
  has to be there too: without it Spotify left playback where it was. (live: the same handover to a paused player failed
  without the field and worked with it)
- A paused player stays active, with `is_playing: true` and `is_paused: true`. (live)
- When the cluster names another device, ours pauses and sends nothing. A `PUT` with the reason `BECAME_INACTIVE` was
  answered with 422, `Ignoring BECAME_INACTIVE.` (live) News from before our own claim was answered does not count. (ours)
- After a lost connection a paused player asks for the cluster first and claims nothing if somebody else plays. (ours)
- Which side gets a command of the user is decided in `Link::command`: the other device if one is active, ours if not.
- While another device plays, ours accepts only *transfer*, *play*, *resume* and the volume. (ours)
- A *transfer* or *play* of the song that plays here already does not touch the sound: the queue, the options and the list
  change, the song goes on. A guest of a Jam gets one for every change of the queue. (ours) The position moves only when
  the place is more than 3 s away, since it is that of a third player a moment ago; while either side is paused, 250 ms. The end of a song that repeats is near its beginning.
  (ours, `unconfirmed`: names of such limits are in the strings, no values) Another list is looked up while the song
  plays on. If it does not come, the old one stays.
- A *play* without `seek_to`, or with 0, starts the song over. With another place it is treated like a *transfer*. The
  command `seek_to` always moves. (ours)
- `update_context` names the list that plays and its songs, or only the list. It goes under the song that plays. Another
  list than ours is refused, and so is every change while smart shuffle is on. A shuffled list keeps its order, new songs
  come last. A song that is no longer in it is followed by the one that was behind it. (ours; names from strings and
  librespot, never seen)
- `set_queue` and `add_to_queue` never touch the song that plays. The next one is prepared again only when it is another
  song, not when it has another id. (ours)
- In a Jam a command of the user may go to the service instead, see [jam.md](./jam.md) §6.1.

### 9.5 Player state

- The position is `position_as_of_timestamp` plus the time since `timestamp`, times `playback_speed`. The difference
  between the clocks comes from `server_timestamp_ms`. Nobody is asked for a position.
- A report of a playing song carries the position and the time of the moment it is sent, not of the last change. Readers
  outside of Spotify may add the age of `timestamp` to a position that already counts it. (ours, seen in the log of a
  Discord client: up to 1.1 s too far ahead)
- *Repeat one* sets `repeating_context` and `repeating_track`, *repeat all* only the first. (18163)
- Smart shuffle is `shuffling_context` with `modes.context_enhancement` = `RECOMMENDATION`. (18163) We show it and send
  plain shuffle.
- The coming rows end at the second separator (`spotify:delimiter`, `spotify:meta:delimiter`). Hidden rows and rows with
  an id that was already there are left out. (18163)
- The official desktop client sends 12 coming rows, without names. (live) Whoever shows them looks the names up.
- A single song is queued with `add_to_queue`. Every other change sends all rows with `set_queue`, together with
  `prev_tracks` and `queue_revision`. A row in front of a queued one is queued too. (18163, live for `add_to_queue`)
- A device that does not announce `supports_set_options_command` gets one flag per command. (ours, not seen)
- `disallow_*_reasons` take a button away. `already_paused` and `not_paused` do not. (names from strings, rule is ours)

- A track with `is_advertisement` = `true` in its metadata is an advertisement. (18163, not seen in connect-state) It is
  shown as one, its name is not looked up, and coming ones are not in the queue.
- A transfer hands on `position_as_of_timestamp` and `timestamp` as the player sent them, with the options
  `restore_position: extrapolate`, `restore_track: always_play_something` and `retain_session: do_not_retain` added.
  (live) Both numbers have to belong to the same moment, or the next device starts at the wrong place.
- A transfer does not say that the song is still loading. (live) If the cluster does (`is_buffering`), we start where the
  song stood and do not add the time since. (ours)

### 9.6 What the picker knows of a device

| Picker | Cluster | Source |
| --- | --- | --- |
| Status text of section 7.1 | the first word it has a text for in `disallow_playback_reasons`, then `disallow_transfer_reasons` | the fields and a list of reasons from strings, the texts from 18163. That the words are the same in both is `unconfirmed` |
| *Try restarting this device* | `can_play` is false without a reason, and the device is not offline | 7.1, the condition is ours |
| *Unavailable* | `is_offline` | ours |
| *Log out of this device* | `capabilities.supports_logout`, not for `brand` `spotify` with `model` `web_player` or `mobile_web_player`, only in another network | 18163, 55033, the field from strings |
| *Choose how to connect* | nothing. The official client finds the two ways of a device in the local network | 18163. We do not search there, so it is never offered |
| Restricted Device Modal | nothing. It depends on the account, not on the device (7.2) | We never report it |

Words without a text, such as `sleeping`, do not lock a device that says it can play. (ours)

### 9.7 How often

| Point | State |
| --- | --- |
| Changes within 100 ms go out together, at most one `PUT` a second and one at a time | unconfirmed. The official client has the settings `player_state_changed_putstate_throttling_window` and `buffering_putstate_hold` (strings), their values are not known |
| The volume slider sends at most every 200 ms and only the last value | unconfirmed |
| After a failed `PUT`: 2 s, doubled up to 120 s. After 403 or 429 at least 30 s, or what `Retry-After` says | ours |
| A device that plays but is no longer named by Spotify says so again at most once a minute | ours |
| *Connecting* in the picker ends after 15 s without a change | unconfirmed |

### 9.8 Open

- Commands from and to the official client, a phone and a speaker. Only two of our own players have been tried.
- In one of six live runs the second player took over a paused song at 210 ms. The first had said so, although nobody had
  paused it. It did not happen again with a log of every step, and the reason is not known.
- What the official client does when its `set_queue` is refused because of an old `queue_revision` (18163 knows the error
  `CONFLICT`). We do not check the revision.
- Playback without a context, and a transfer of a queued song, are read as librespot's field names suggest.

## Measured panel, 29 December 2026

Module `16283` and capture `panels/devices` at the three sizes, this computer playing and no other device.

- The name of the active output is green, regular weight, 56 px from the card's left edge. Headphones without a name are
  called "Wired Connection". Built-in speakers have no second line.
- "Listen with friends anywhere" is subdued. The outlined "Start a Jam" button is 2 px wider than a filled one. From a panel
  width of 360 px on it stands beside the words and ends 20 px before the card's edge. In a narrower panel it is below the
  words and begins 20 px behind the card's edge, where the device icon begins too.
- The three hints have icons of 24 px, centred 32 px from the left. Those of the two links at the end are subdued.

### Rows, headings and links

Read from modules `55033`, `60964`, `55802` (row), `89137` (box), `67721`, `61663`, `16283`, `42743` and their styles. No
capture has another device, so the rows of other devices are `unconfirmed` in the running client. Seen there on 29
December 2026: the hints do not answer to the pointer, and a link gets the ground of a row and a line below its words.

- **Row.** From 8 px to 8 px before the edges of the panel, corners of 6 px, 8 px of room above and below and 12 px at the
  sides, at least 56 px high. An icon of 24 px starts at the left room, 12 px behind it stands the text: 16/22 and below it,
  after 2 px, 14/20 in the subdued ink on at most two lines. So a row is 56 px high without, 60 px with one and 80 px with
  two such lines. A device without a second line has its name one pixel higher than a link or an output, since the empty
  line keeps its gap of 2 px. The second line can start with a small icon of 16 px (Google Cast, Bluetooth), 4 px before
  the text.
- **Under the pointer.** The ground of the row is invisible at rest and 12 px smaller on each side. It grows to the whole
  row and becomes `#1f1f1f` in 50 ms, and goes back in 150 ms, both with (0.3, 0, 0, 1). While it is pressed it is black
  and 4 px larger than the row on each side. The keyboard focus has a line 2 px inside. Devices, outputs and links behave
  the same.
- **Not available.** Icon, name and second line are subdued. The row still answers to the pointer. A restricted device
  opens the dialog of 7.2, the others do nothing.
- **More options.** The button stands at the end of the row and is there only while the row has the pointer or the focus or
  its menu is open (300 ms, ease-in-out). The row is tinted `#ffffff0d` while the menu is open. A right click on the row
  opens the same menu. "Choose how to connect" is a heading in this menu with three checked choices below it, not a menu
  of its own.
- **Current device.** The card has the ground `#1f1f1f`, corners of 8 px, 8 px of room above and 20 px at the sides. The
  row in it is 48 px high, with the icon 24 px, centred 32 px from the card's left edge, and the text at 56 px. Icon and
  name are green, the second line is subdued and stays on one line. The list starts 24 px below the card. The arrow at the
  end and the click on the card exist only where the enhancement for headphones does.
- **Headings.** "No devices found on this network" and "On other networks" are 16/22, regular and subdued, 20 px from the
  edge of the panel, 8 px above their list. The second one has 16 px more above it. Both exist only when a device is on
  another network.
- **Links.** "Don’t see your device?" and, only in English, "What can I connect to?" are rows of 56 px at the lower end of
  the panel, white, with an icon of 16 px in the subdued ink that ends 12 px before the end of the row.
- **Icons.** One for each kind in 3.1, all of 24 units with lines of 2 and outer corners of 3. A phone is 14 by 20, a
  tablet 18 by 20, both with a dot near the lower edge; a speaker is 14 by 20 with a dot above a ring; a television is 22
  by 15 on a short line.
- There is no text for a device that is being connected to.
