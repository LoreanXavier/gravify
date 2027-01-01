# Jam (Social Connect) Specification

Clean-room specification of Spotify Jam in the official Windows desktop client, derived from `xpui` version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. Eligibility, Product State, and Feature Flags

Evidence: `18163`, `19220`, `47651`, `43395`, `52016`, `98282`.

- **Desktop Social Connect config**: The desktop platform registers Social Connect with configuration state `ENABLED` (as opposed to `RESTRICTED`, which is used on restricted web surfaces that redirect users to download the desktop app).
- **Product-state Jam tier**: Derived from two live product-state keys (subscribed for live changes):
  - `social-session === "1"` -> tier **`PREMIUM`**.
  - Else if `social-session-free-tier === "1"` -> tier **`FREE`**.
  - Else -> tier **`NONE`**.
  - In gravify both keys come with the settings of the account (`nebula/v1/configuration/attributes`, a Boolean each). The
    kept answer of a live run has `social-session` on for this account. The product name of the profile is not used.
- **Eligibility to start a Jam**: Requires all four conditions simultaneously:
  1. Client is online.
  2. Not currently in an active Jam on the front playback stream.
  3. Social Connect config is `ENABLED`.
  4. Jam product-state tier is `PREMIUM`.
- **Eligibility to join a Jam**:
  - `NONE`: Cannot join; opening an invite token displays the generic error modal.
  - `FREE`: Can join **in-person** sessions (`CONTROL` mode on the host's speaker). Selecting **remote** mode (`LISTEN_AND_CONTROL` on this device) switches the primary modal button to a Premium upsell (`"Explore Premium"`, with `?ref=jam`).
  - `PREMIUM`: Can join both **remote** and **in-person** sessions, and can join **Listen Along** sessions when the server offers `listenMode.available === true` and the client Listen Along feature flag is `"full"`.
- **Feature flags**:
  - `listenAlongExperience` (default `"off"`, enum `"off" | "observation-only" | "full"`, `live: "off"`): Controls Listen Along visibility and interactive approval flows. Any non-`"off"` value (`"observation-only"` or `"full"`) enables the Now Playing Bar `"Live"` badge, inline Listen Along status texts, Participant List Listen Along grouping, and the Host Listen Along onboarding popover. Interactive flows (listening-activity join, Queue upgrade banner, `PLAY_NEW_CONTEXT` upgrade sheet, Host approval request modal, approval outcome toasts, and Participant onboarding popover) require `"full"`.
  - `enableJamResolveForDevicePicker` (default `false`, `live: true`): Enables `SocialConnectBroadcastingAPI` (local-network scanning via native `DesktopLocalJam` and broadcast status updates). When `false`, a no-op stub is installed.
  - `enableBLEJamBroadcasting` (default `false`, `live: true`): When `enableJamResolveForDevicePicker` is also `true`, enables native BLE broadcasting (`StartBleBroadcasting` / `StopBleBroadcasting`) whenever the broadcast status update includes a `socialRadarToken`.
  - `enableNowPlayingBarConnectStateInline` (default `false`; **live: `false` — switched off on this account**): Displays the Jam facepile inline next to the Queue button in the trait-based Now Playing Bar.
  - `enablePiPMiniPlayerJamQR` (default `false`, `live: false`): Enables a Jam QR code flip animation on the Picture-in-Picture mini-player cover art.

---

## 2. Entry Points and Deep Links

Evidence: `58870`, `7773`, `95428`, `71178`, `69755`, `38212`, `55033`, `66713`, `70867`, `29659`.

### 2.1 Starting a Jam
All start entry points check the four eligibility conditions from Section 1 (online, not already in a Jam on the front stream, Social Connect `ENABLED`, tier `PREMIUM`):
1. **Global Create menu (top bar / Your Library `+` Create menu)**: Item `"Jam"` with subtitle `"Listen together from anywhere"`. Clicking creates a Jam (`POST /v3/sessions/new`), copies the generated short share link to clipboard (if available), shows toast `"Link copied to clipboard"`, and opens the Queue panel.
2. **Track / Album / Artist / Playlist Context Menu**: Item `"Start a Jam"` (hidden when already in a Jam on the front stream; supports the `START_JAM` menu shortcut). Clicking starts a Jam, copies the invite link, opens the Queue panel, and if the target item/context is not already playing, starts playback of the context (with `skipTo` set to the track URI when invoked on a track inside a non-collection context; `featureIdentifier: "group_session_context_menu"`). On failure, opens the generic error modal.
3. **Connect Device Picker**: Below the current device card, when not in a Jam and `showStartJam` is true, renders subtitle `"Listen with friends anywhere"` and secondary button `"Start a Jam"`. Clicking runs the same create-and-open-Queue flow (opening the error modal on failure).
4. **Queue Panel "Start a Jam" Banner**: Shown between *Now playing* and *Next in queue* when the standard four start-Jam eligibility conditions hold (online, not in a Jam on the front stream, Social Connect `ENABLED`, tier `PREMIUM`). Displays `"Invite others to your Jam, and listen together from anywhere."` with a `"Start a Jam"` button and a close (`×`) button. Dismissing persists under `localStorage` key `dismissStartJamButtonFromQueue` and shows a **`5000 ms`** snackbar `"You can start a Jam anytime by using the right-click menu."`.
5. **Deep Link `/jam/:contextType?/:id?/:play?`**: Checks `PREMIUM` and `ENABLED` (using stream scope `"all"`, so if already in an active Jam it reuses that session via `getOrCreateSession`); immediately redirects the main view to `/` while creating or reusing the Jam, copying the short link, opening the Queue panel, and concurrently playing or queueing up to **200** tracks total (page size 200) of the specified `album`, `artist` (top tracks), or `playlist` URI (`play` truthy calls `playerApi.play` with `featureIdentifier: "jam"`, `referrerIdentifier: "deeplink"`; otherwise resolves tracks and calls `playerApi.addToQueue`).

### 2.2 Joining a Jam
1. **Invite Link / Deep Link (`/socialsession/:id` or `spotify:socialsession:<token>`)**:
   - Immediately redirects the main route to `/` and inspects the token:
     - If the token matches the user's already-active Jam's join token: no-op.
     - If tier is `NONE`: opens the generic error modal.
     - Calls `GET /v2/sessions/info/{token}`. If 404 or null, opens the **Session Ended** modal.
     - If `isSessionOwner` is true or no member matches `sessionOwnerId`: no-op.
     - If Social Connect config is `RESTRICTED`: opens the **Redirect Modal** (`"Join <host>'s Jam"`, `"You can join this Jam from the Spotify app."`, `"Download the free app"` / `"Not now"`).
     - Otherwise opens the **Join Modal** (`join_type: "deeplinking"`, `discovery_methods: ["user"]`, default selection: Remote).
2. **Connect Device Picker (Nearby Jam / Broadcasting Speaker)**:
   - Local-network scanning (`DesktopLocalJam.StartScanning`) hashes Connect device IDs and matches them against scanned local-network devices to retrieve join tokens.
   - Selecting a broadcasting speaker opens the **Join Listening Session** modal (`join_type: "discovered_device"`, default selection: In-Person; subtitle `"Play from <deviceName>"`; tertiary button `"Take over this speaker"`, which calls `transferPlayback` directly to that speaker instead of joining the Jam).
   - Selecting a nearby Jam device opens the **Join Nearby Jam** modal (`join_type: "discovered_device"`, default selection: In-Person; tertiary button `"Not now"`).
3. **Friend / Listening Activity Join** (requires `listenAlongExperience === "full"`):
   - Looks up the friend's listening-activity token (`POST /v1/tokens/lookup`) and resolves it (`POST /v1/token/resolve`).
   - Checks existing active approval requests first (`GET /v2/devices/{id}/jam_status`); if a pending `JOIN` request for that host already exists, opens the **Pending Request** dialog (`"Waiting for <host> to accept your Jam request"`, `"Cancel request"` / `"Dismiss"`, initial focus on `"Dismiss"`).
   - If the user is already in another Jam, shows a **Switch Jam** confirmation modal:
     - As current host: `"End your Jam to join <host>’s?"` / `"You’re hosting right now. To join another Jam, you’ll need to end this one for everyone."` / `"End and join"` / `"Dismiss"`.
     - As current guest: `"Join <host>’s Jam?"` / `"Leave your current Jam to join this one."` / `"Leave and join"` / `"Dismiss"`.
   - When choices include direct join vs approval-required join, shows the Listening Activity Join Sheet allowing choice between `"I’ll listen on this device"` (`LISTEN_AND_CONTROL`, showing a Premium badge if `FREE`) and `"We’ll both listen on <host>’s device"` (`CONTROL`). When approval is required, submits `POST /v2/sessions/approval_request/join` and shows toast `"Request sent"`.
   - Handles specific error payloads: `error_type === "TOO_MANY_PARTICIPANTS"` or `message === "SESSION_FULL"` shows `"This Jam is full"` / `"This Jam has the max amount of listeners right now. Try joining later, or start your own Jam."` / `"Got it"`; unavailable target shows `"Listen along is unavailable"` / `"This person cannot be joined right now."` / `"OK"`; failed cancel shows `"Something went wrong"` / `"We couldn’t cancel your request. Close this and try again."` / `"OK"`.
4. **Participant List Deep Link**: Navigating to the participants page route opens the Queue panel directly to the `PARTICIPANT_LIST` view and redirects the main view to `/`.

---

## 3. Roles, Permissions, and Session Controls

Evidence: `15570`, `18163`, `66713`, `55033`, `33069`.

### 3.1 Roles
Derived strictly from the active session object:
- **`none`**: No active session (`!session?.active`).
- **`host`**: `session.isSessionOwner === true`.
- **`listener`** (Listen Along guest): Not owner, and the member where `isCurrentUser === true` has `listenMode === true`.
- **`participant`** (Full guest): Not owner, and the member where `isCurrentUser === true` has `listenMode === false`.
- **`unknown`**: Active session where no member matches `isCurrentUser`.

### 3.2 Server-Driven Capabilities (`user_capabilities`)
Every session response must contain `user_capabilities` (if absent, parsing throws `"Joined Jam session is missing user capabilities"` and triggers a fallback `fetchCurrentSession`):
- `invite` (boolean): Enables the **Invite** button and QR code card in the Queue header and Participant List.
- `removeParticipants` (boolean): Enables individual guest **Remove** buttons and the **"Remove all guests"** button in the Participant List.
- `manageParticipantSettings` (boolean): Enables the host permission switches in the Queue header.
- `askToUpgrade` (boolean): Allows a `listener` to request an upgrade from Listen Along to full `participant`.

### 3.3 Host Permission Switches
1. **"Let others change what's playing"** (Queue panel, `id="queueOnlyMode"`, visible when `manageParticipantSettings` is true):
   - Toggle value is **inverted** relative to `session.queueOnlyMode` (switch ON = `queueOnlyMode: false`; switch OFF = `queueOnlyMode: true`).
   - Sends `PUT @webgate/social-connect/v2/sessions/current/queue_only_mode/{enabled|disabled}`.
   - When turned OFF (`queueOnlyMode: true`): guests can still add tracks to the shared queue, but attempting restricted playback actions yields a `SESSION_MESSAGE` push with `PERMISSIONS_RESTRICTED_GENERIC` and toast `"Only the host can do this. You can right click on a track to add it to the queue."`.
   - Status change toasts (for `host` and `participant` only):
     - Host enables control (`queueOnlyMode: false`): `"Everyone can now control what's playing and add to the Queue."`
     - Host restricts control (`queueOnlyMode: true`): `"Only you can control what's playing now. Guests can still add to the Queue."`
     - Guest receives control (`queueOnlyMode: false`): `"You can now control what's playing and add to the Queue."`
     - Guest restricted (`queueOnlyMode: true`): `"Only the host can control what's playing now. You can still add to the Queue."`
2. **"Let others change the volume"** (Queue panel, `id="participantVolumeControl"`, visible when `manageParticipantSettings` is true AND `session.participantVolumeControl !== "UNAVAILABLE"`):
   - Toggle ON corresponds to `"ENABLED"`, OFF to `"DISABLED"`.
   - Sends `PUT @webgate/social-connect/v2/sessions/current/volume_control/{ENABLED|DISABLED}`.
   - Status change toasts (fired on `participantVolumeControl` transitions regardless of role):
     - Enabled: `"Everyone on this speaker can now change its volume."`
     - Disabled (host): `"Only you can change the speaker volume for this session."`
     - Disabled (guest): `"Only the host can change the speaker volume."`
3. **"Auto-invite people nearby to a Jam"** (Connect Device Picker, `id="jam.broadcasting"`, visible when broadcast status is neither `BROADCAST_STATUS_UNKNOWN` nor `BROADCAST_UNAVAILABLE`):
   - Optimistically toggles `BROADCAST_ON` / `BROADCAST_OFF` via `POST @webgate/social-connect/v2/devices/set_broadcast_status`. Reverts to prior state and shows the generic error toast on failure.

---

## 4. UI Surfaces, Status Texts, and Modals

Evidence: `66713`, `33069`, `97471`, `55124`, `9969`, `84222`, `68543`, `83626`, `58870`, `xpui-snapshot.css`, `xpui-root-dialogs.css`, `dwp-panel-section.css`.

### 4.1 Queue Panel, Participant List, and Live Status Texts
- **Queue Header**: See [queue.md](./queue.md) for section ordering, facepile (max 3 avatars + `+<n>`), `"Invite"` button (toggles the inline QR card, which is **expanded by default** when `userCapabilities.invite` is true), inline QR card (`background: var(--background-tinted-base)`, `border-radius: 8px`; white `124 × 124 px` container with `12px` padding and `8px` radius holding a `100 × 100 px` QR code), `"Copy link"`, `"End"` (host) / `"Leave Jam"` (guest), and Listen Along upgrade banner (shown only when `listenAlongExperience === "full"`, Social Connect `ENABLED`, `role === "listener"`, `userCapabilities.askToUpgrade === true`, and host is non-anonymous).
- **Now Playing Bar Live Badge**: Rendered when `listenAlongExperience !== "off"` (`"observation-only"` or `"full"`), role is `listener`, and a non-ad item is playing. Displays a `12 × 12 px` 3-bar waveform icon and `"Live"` (`marginalBold`, `background: var(--text-bright-accent)`, `color: #000`, `border-radius: 2px`, `padding-inline: 2px`, `line-height: 16px`, `gap: 2px`; `role="img"`, `aria-label="Live listening session"`).
- **Inline Jam Info Banner (Connect Device Picker & Inline Now Playing Bar)**: Displays `small` facepile + `"<Host>’s Jam"` (clicking opens the Queue panel). In `inline` variant, appends `" • <status>"` when `listenAlongExperience !== "off"`:
  - Listener, `isJamPaused === true`: `"<host> has paused the Jam…"`
  - Listener, `isPaused === true` (and not `isJamPaused`): `"Paused for you, play to rejoin…"`
  - Listener, playing: `"Listening along"`
  - Host, listener count > 0: `"<count> listening along"`
- **Participant List** (`flex-direction: column`, `gap: 24px`; redirects back to Queue view if no active session or host is missing):
  - Title `"In this Jam"`. Subtitle: `"Listen together in real time, from anywhere."` for a `listener` when Listen Along sectioning is active; otherwise `"Listen and add songs together in real time, from anywhere."`.
  - When `userCapabilities.invite` is true, renders an `"Invite"` button that copies the short invite link directly to clipboard (no inline QR card here).
  - Listen Along sectioning activates when `listenAlongExperience !== "off"` AND there is at least one listener (`listeners.totalCount > 0`): splits into **"Participants"** (host sorted first) and **"Listening along (<count>)"** (with host info popover button `"About listening along"`, whose `"Manage access"` action navigates to `/preferences?highlight=publish_listening_activity` when `manageParticipantSettings` is true). When `listenAlongExperience !== "off"`, anonymous members are excluded from named rows and counted below each section as `"<n> anonymous guest"` / `"<n> anonymous guests"`.
  - Clicking a non-anonymous member navigates to their profile; right-clicking opens the User Context Menu.
  - Individual remove button (`aria-label="Remove <displayName> from this Jam"`, or `"Guest"` if anonymous) opens confirmation `"Are you sure you want to remove <displayName> from the Jam?"` (`"Remove"` / `"Cancel"`).
  - **"Remove all guests"** (`invertedLight`, `small`, shown when `removeParticipants` is true and `sessionMembers.length > 1`) calls `kickAllParticipants(sessionId)`.
  - Footer (`marginal`, `textSubdued`): `"People in the Jam can see your username and profile picture."`.
- **Shared Queue & Attribution**:
  - Queue items carry `metadata.queued_by` (Spotify username) directly from the player/Connect state.
  - While in an active Jam on the front stream, XPUI collects unique sorted `queued_by` usernames across the queue and batch-fetches display names and profile images via GraphQL `decorateQueuedByUsers` (persisted query hash `33fe7085b4a9dde404955eeee4f8f93aa7a8e55028058354bc707727d8a7890d`, `staleTime: 1800000 ms`, `gcTime: 3600000 ms`, keeping placeholder data; skipped when not in a Jam or no `queued_by` values exist).
  - Playback, seek, volume, and queue-edit restrictions are enforced by the host/Connect backend and surfaced via standard player/Connect capabilities and `SESSION_MESSAGE` toasts rather than separate client-side transport locks in XPUI.

### 4.2 Modals, Dialogs, and Onboarding
- **Join Modal**: `Escape` and overlay click close; displays `xlarge` facepile (`maxSlots: 3`), title `"Join <host>’s Jam"`, radio group (auto-sized up to `490px` max width) between:
  - Remote: `"Continue on <deviceName or 'this computer'>"` / `"Choose if you're joining remotely"` (with Premium badge when tier is `FREE`).
  - In-Person: `"Play from <host>’s speaker"` / `"Choose if you're joining in person"`.
  - Confirm button (`data-testid="jam-modal-confirm-button"`): `"Join"` (or `"Explore Premium"` with external icon when `FREE` + Remote). Disabled while `JOINING`.
  - Cancel button: `"Not now"` (or `"Take over this speaker"` for `JOIN_LISTENING_SESSION`).
  - Footer privacy notice: `"People in the Jam will see your username, profile picture, and suggested songs based on your taste profile."` (or `"People in the Jam will see your username and profile picture."` when recommendations are disabled).
  - For `FREE` users who join in-person, stays open on success to show `"You're now sharing control of <host>'s Jam"` / `"You can play specific tracks, add to the Queue, and reorder songs while in the Jam."` / `"Got it"`. For `PREMIUM`, closes immediately on join.
- **Invitation Modal**: Automatically creates a session on mount; title `"Listen together on Spotify"`, subtitle `"Invite others to your Jam, and listen together from anywhere."`, `"Copy link"` / `"Cancel"` (cancelling deletes the newly created session).
- **End Jam Confirmation**: `"Are you sure you want to end the Jam for everyone?"` / `"You'll no longer be listening together."` / negative `"End Jam"` / `"Cancel"`.
- **Leave Jam Confirmation**: `"Are you sure you want to leave the Jam?"` / `"You'll no longer be listening together, and your Queue will be cleared."` / `"Leave Jam"` / `"Cancel"`.
- **Session Ended Dialog**: `"The host has ended the Jam"` / `"You're no longer listening together, and the Queue has been cleared."` / `"Got it"`.
- **Generic Error Dialog**: `"Something went wrong"` / `"Wait a moment and try again."` / `"Got it"`.
- **Host Approval Request Modal** (native `<dialog>`, `width: 520px`, `max-width: calc(100vw - 32px)`, `max-block-size: calc(100dvh - 32px)`, `background: #181818`, `padding: 24px 32px`, `gap: 16px`, `border-radius: var(--encore-corner-radius-larger-2)`):
  - Opens only when `listenAlongExperience === "full"`, window is visible and focused, no other Jam modal is open, and no other `<dialog open>` or visible `[aria-modal="true"]` is mounted (watches via `MutationObserver` until clear).
  - Single join: `"<name> wants to join a Jam with you!"` / `"The Jam will start with what you’re playing now."`; single upgrade: `"<name> wants to add songs in the Jam"` / `"They will be able to add songs and reorder the queue"`.
  - Grouped join / upgrade / mixed: `"<name> and <count> other(s) want to join your Jam!"`, `"<name> and <count> other(s) want to add songs in the Jam"`, or `"Jam requests (<count>)"`.
  - Each row has `"Decline"` and `"Accept"` buttons (disabled while any request action is pending). Accepting calls `acceptApprovalRequest` (failure toast: `"We couldn’t accept the Jam request."`); declining calls `rejectApprovalRequest` (success toast: `"Jam request declined"`).
  - Closing the main request view (`×`, backdrop click, or `Escape`) calls `rejectAllApprovalRequests()`.
  - Includes `"Learn more about this Jam request"` sub-view (`"About this Jam request"`, link to `https://support.spotify.com/article/jam/`, and `"Who can view your activity"` button that dismisses locally **without** rejecting requests and navigates to `/preferences?highlight=publish_listening_activity`). Pressing `Escape` or Back inside the sub-view returns to the request list and restores focus to the trigger rather than dismissing or rejecting requests.
- **Listen Along Upgrade Sheet** (native `<dialog>`, `inline-size: 378px`, `background: #181818`, `border-radius: var(--encore-corner-radius-larger-2)`, `box-shadow: var(--encore-overlay-box-shadow)`):
  - Requires `listenAlongExperience === "full"`, Social Connect `ENABLED`, `role === "listener"`, `userCapabilities.askToUpgrade === true`, and a non-anonymous host.
  - Triggered in two places:
    1. From the Queue banner: uses `"paused"` variant (`"<host> has paused the Jam"` / `"Ask <host> to let you play, pause, skip, and add songs."` / `"Ask to continue"`) if `session.isJamPaused` is true, or `"request-queue"` variant (`"Want to pick what plays next?"` / `"Ask <host> to share the queue."` / `"Request"`) otherwise. Its negative `"Leave Jam"` button closes the sheet and opens the standard **Leave Jam Confirmation** modal. Dismissing restores focus to the Queue banner.
    2. Automatically when a `membership_upgrade_messages` push arrives with `trigger === PLAY_NEW_CONTEXT` while the window is visible and focused and no request/action is pending: uses `"request-control"` variant (`"Want to pick what plays next?"` / `"Ask <host> to let you play, pause, skip, and add songs."` / `"Request"`). Its negative `"Leave Jam"` button calls `leaveSession({ keepMembershipOnFailure: true })` directly (showing the offline toast if offline on failure).
- **Listen Along One-Time Onboarding Popovers**:
  - Participant onboarding (gated by `listenAlongExperience === "full"`, Social Connect `ENABLED`, window `"visible"`, `role === "listener"`, non-anonymous host; persisted under `jam-listen-along-participant-onboarding-shown`): `"You’re in a listen-only mode of Jam"` / `"<host> needs to give you access to pick what plays next. They can see that you’re listening."` / `"Got it"`.
  - Host onboarding (gated by `listenAlongExperience !== "off"`, `role === "host"`, non-anonymous host; persisted under `jam-listen-along-host-onboarding-shown`): shown once when listener count transitions from `0` to `> 0` within the same `sessionId`. Title is `"<name> is listening along"` (1 named), `"Someone is listening along"` (1 anonymous), or `"<count> person/people is/are listening along"` (`> 1`).

### 4.3 Join, Leave, End, and Approval Toasts
- **Join & Leave Batching**: Join and leave events are throttled in **`3000 ms`** windows (`leading: true`, `trailing: true`) per session:
  - Join toasts (shown to **`host` and `participant` only**; suppressed for `listener`; `autoHideDuration: 7000 ms`, trailing `"Manage"` button that opens the Participant List and transfers focus to `"QUEUE-HISTORY-PANEL"`):
    - Anonymous only: `"Someone joined <host>’s Jam"`
    - 1 named guest: `"<user> joined your Jam"`
    - 2+ guests: `"<count> others joined your Jam"` (singular `"1 other person joined your Jam"`)
  - Leave toasts (**`host` only**, standard duration):
    - 1 guest: `"<user> left the Jam"`
    - 2 guests: `"<firstUser> + <secondUser> left the Jam"`
    - 3+ guests: `"<lastUser> + <count-1> others left your Jam"`
- **Remote guest leaves**: `"You’ve left the Jam."`
- **Host ends Jam (shown to guests)**: `"<host> ended the Jam"`
- **Approval outcomes** (when `listenAlongExperience === "full"`):
  - Accepted (`autoHideDuration: 7000 ms`, trailing `"Go to Jam"` button opening the Queue panel): `"<host> accepted your Jam request"`
  - Declined: `"Your Jam Request was declined"`

---

## 5. Wire Protocol: HTTP Endpoints, Payloads, and Push Topics

Evidence: `18163`, `57094`, `35868`, `39364`, `70541`, `8801`, `19220`, `83727`, `90186`.

All HTTP endpoints below target host `@webgate/social-connect` (i.e. `https://spclient.wg.spotify.com/social-connect`), use `Content-Type: application/json`, and omit the `market` query parameter.

### 5.1 Session & Control HTTP Endpoints

| Action | Method & Path | Request Body / Params | Response / Notes |
| --- | --- | --- | --- |
| Fetch current Jam, broadcast & approval status | `GET /v2/devices/{localDeviceId}/jam_status` | Waits up to **`5000 ms`** for local Connect device ID. | Returns `{ session?, device_broadcast_status?, device_broadcast_statuses?, active_join_request?, request_queue? }`. `404` -> `null`. Refreshed on transport `CONNECTED` / `RECONNECTED` and on tab `visibilitychange` to `"visible"` if `>= 5000 ms` since last refresh. |
| Start (create) a Jam | `POST /v3/sessions/new` | `{ activate: true, local_device_id?, logical_playback_identifier? }` | Returns session object (Section 5.2). |
| Inspect invite token | `GET /v2/sessions/info/{token}` | Path `token`. | Returns `{ session_id, session_owner_id, session_members, is_session_owner, active }`. `404` -> `null`. |
| Join a Jam | `POST /v3/sessions/join` | `{ join_token, join_type ("deeplinking" \| "discovered_device" \| "listening_activity"), playback_control ("LISTEN_AND_CONTROL" for REMOTE, "CONTROL" for IN_PERSON), local_device_id?, join_attempt_id (UUID), permission_mode ("FULL" \| "LISTEN_ONLY", default "FULL"), logical_playback_identifier? }` | Returns session object. Full session returns `error_type: "TOO_MANY_PARTICIPANTS"` or `message: "SESSION_FULL"`. |
| End Jam (host) | `DELETE /v3/sessions/{sessionId}` | Path `sessionId`. | `404` treated as success (`true`). Cleans up local session & short-link caches. |
| Leave Jam (guest) | `POST /v3/sessions/{sessionId}/leave` | Path `sessionId`. | `404` treated as success (`true`). Emits `left_remote_session` when active, remote, and non-owner. |
| Remove one participant | `POST /v3/sessions/{sessionId}/member/{memberId}/kick` | Path `sessionId`, `memberId`. | Returns updated session object. |
| Remove all participants | `POST /v3/sessions/{sessionId}/participant/all/kick` | Path `sessionId`. | Returns updated session object. |
| Toggle guest playback control | `PUT /v2/sessions/current/queue_only_mode/{enabled\|disabled}` | Path `"enabled"` or `"disabled"`. | Returns updated session object. |
| Toggle guest volume control | `PUT /v2/sessions/current/volume_control/{ENABLED\|DISABLED}` | Path `"ENABLED"` or `"DISABLED"`. | Returns updated session object. |
| Set nearby broadcast status | `POST /v2/devices/set_broadcast_status` | `{ device_broadcast_status: { timestamp, broadcast_status, device_id, output_device_info? } }` (snake_case protobuf JSON; `device_type` and `device_name` are omitted when `UNKNOWN` / `""`) | Updates discoverability for nearby Jam auto-invite. |
| Look up listening-activity token | `POST /v1/tokens/lookup` | `{ lookup_requests: [{ username, discovery_method: "LISTENING_ACTIVITY" }] }` | Returns `{ tokens: [{ username, token?, discovery_method }] }`. `404` -> `null`. |
| Resolve Jam discovery tokens | `POST /v1/token/resolve` | `{ tokens: [{ token, discovery_method, tags }] }` | Returns `{ resolved_jams: [{ available_jam, visibility, resolved_token[], join_options[], correlation_id }], validation_errors[] }`. |
| Request Listen Along upgrade | `POST /v2/sessions/approval_request/upgrade` | `{ session_id, attempt_id }` | Returns `{ active_upgrade_request }`. |
| Request join approval | `POST /v2/sessions/approval_request/join` | `{ join_token, playback_control, join_type: "listening_activity", join_attempt_id }` | Returns `{ active_join_request }`. |
| Cancel approval request | `POST /v2/sessions/approval_request/cancel` | `{ username }` | `404` treated as success. |
| Accept approval request (host) | `POST /v2/sessions/approval_request/accept` | `{ username, local_device_id }` | Returns `{ request_queue: { pending_requests[] } }`. Also refreshes membership when accepting a `JOIN` request. |
| Reject approval request (host) | `POST /v2/sessions/approval_request/reject` | `{ username }` | Returns `{ request_queue: { pending_requests[] } }`. |
| Reject all approval requests (host) | `POST /v2/sessions/approval_request/reject_all` | `{}` | Clears all pending requests. |
| Short invite link & QR URL | `urlDispenserServiceClient.getShortUrl(joinSessionUri, ...)` | Two cached calls per token (`utm_medium: "share-link"` and `"qr"`, `utm_source: "share-options-sheet"`, `customData: [{ssp:"1"}, {app_destination:"socialsession"}]`, preview title `"Join my Jam on Spotify"`, image `https://shareables.scdn.co/publish/socialsession/{token}`). | Returns `{ shareable_url, share_id, spotify_uri }`. Cached in memory per session until `cleanupSession()`. |

### 5.2 Session & Member Answer Fields
- **Session**: `timestamp` (numeric string used for monotonic ordering: incoming updates are applied only if `parseInt(next, 10) > parseInt(current, 10)`), `logical_playback_identifier`, `initialSessionType` (`"REMOTE"` or `"REMOTE_V2"` => `isRemote: true`), `session_id`, `is_session_owner`, `join_session_token`, `session_owner_id`, `session_members[]`, `join_session_uri`, `queue_only_mode`, `participantVolumeControl` (`"ENABLED" | "DISABLED" | "UNAVAILABLE"`, defaults to `"UNAVAILABLE"`), `active`, `is_paused`, `is_jam_paused`, `user_capabilities` (`invite`, `remove_participants`, `manage_participant_settings`, `ask_to_upgrade`), `wifi_broadcast`, `hostActiveDeviceId`, `host_device_info` (`device_name`, `device_type`).
- **Member**: `id`, `username`, `display_name`, `image_url`, `large_image_url`, `is_current_user`, `listen_mode` (boolean), `is_anonymous` (boolean).

### 5.3 Real-Time Push Topics (Dealer / PubSub)
All six topics are subscribed through the PubSub API (UTF-8 JSON payloads):
1. **`social-connect/v2/session_update`**: Payload `{ session, reason }`. Valid `reason` values (18):
   - Departure reasons (clear local session, record departed timestamp to reject stale out-of-order updates): `YOU_LEFT`, `YOU_WERE_KICKED`, `YOU_WERE_REMOVED_UNSUPPORTED_CONTENT`, `SESSION_DELETED`. (`SESSION_DELETED` emits `session_ended`; `YOU_LEFT` emits `left_remote_session` for remote guests.)
   - Member diff reasons (diff `sessionMembers` by `id` and emit `joined` / `left`): `USER_JOINED`, `USER_LEFT`.
   - Full refresh reasons (re-fetch short links before committing state): `YOU_JOINED`, `USER_KICKED`, `UNKNOWN_UPDATE_TYPE`, `NEW_SESSION`, `PARTICIPANT_PROMOTED_TO_HOST`, `VOLUME_CONTROL_PERMISSIONS_CHANGED`, `QUEUE_ONLY_MODE_CONTROL_CHANGED`, `WIFI_BROADCAST_CHANGED`, `ACTIVE_DEVICE_CHANGED`, `SESSION_MEMBER_UPDATED`, `SESSION_ACTIVATED`.
   - Pause state reason: `SESSION_MEMBER_PAUSE_CHANGED` (updates pause flags without re-fetching short links).
2. **`social-connect/v2/session_messages`**: Payload `{ userMessage }`. Valid values: `UNKNOWN`, `PERMISSIONS_RESTRICTED_GENERIC`, `CONNECTIVITY_ISSUES`, `CONTENT_ISSUES`, `NO_HOST_ACTIVE_DEVICE`, `GENERIC_ERROR`. Currently XPUI explicitly displays a toast for `PERMISSIONS_RESTRICTED_GENERIC`; the other values are validated and emitted on `SESSION_MESSAGE` (`running client: unconfirmed` whether native host displays separate notifications for `NO_HOST_ACTIVE_DEVICE` or connectivity/content issues).
3. **`social-connect/v2/membership_upgrade_messages`**: Payload `{ trigger, sessionId }`, where `trigger` enum values are `UNSPECIFIED`, `PLAY_NEW_CONTEXT`, `ADD_TO_QUEUE`, `HOST_PAUSE`. XPUI currently opens the upgrade sheet only when `trigger === PLAY_NEW_CONTEXT`.
4. **`social-connect/v1/join_request_updates`**: Wire JSON payload `{ request_status, request_queue? }` (parsed into `requestStatus` / `requestQueue`), with `request_status` enum `UNKNOWN`, `NEW_JOIN_REQUEST`, `REQUEST_DECLINED_BY_HOST`, `REQUEST_DECLINED_JAM_ENDED`, `REQUEST_CANCELLED_BY_REQUESTER`, `REQUEST_ACCEPTED_BY_HOST`, `REQUEST_CANCELLED_AUTOMATICALLY`, `NEW_UPGRADE_REQUEST`. Triggers both approval feedback reconciliation and a `jam_status` refresh.
5. **`social-connect/v2/approval_state_changed`**: Invalidation signal triggering a `jam_status` refresh.
6. **`social-connect/v2/broadcast_status_update`**: Wire JSON payload `{ deviceBroadcastStatus?, deviceBroadcastStatuses[] }` (camelCase top-level keys; inner objects use snake_case: `timestamp`, `broadcast_status`, `device_id`, `output_device_info`, `mdns_token`, `social_radar_token`, `link_token`, `device_type`, `device_name`, `logical_playback_identifier`). Updates broadcast toggle state (rejecting stale batches whose max timestamp is `<` current) and starts/stops native BLE broadcasting via `spotify.desktop.local_jam.proto.DesktopLocalJam` (`StartScanning`, `StopScanning`, `StartBroadcasting`, `StopBroadcasting`, `StartBleBroadcasting`, `StopBleBroadcasting`, `SubNetworkInterfaces`).

---

## 6. Comparison with what Rustify pull requests #197 and #225 use

Evidence: modules `18163`, `66713`, `57094`, `70867`.

| Area | Rustify pull requests | Official Desktop Client (`1.3.14.3042`) | Match |
| --- | --- | --- | --- |
| Fetch current Jam | `GET /social-connect/v2/sessions/current?local_device_id=<id>` | `GET /social-connect/v2/devices/{localDeviceId}/jam_status` (returns session + broadcast + approval state) | **Disagrees** (newer endpoint) |
| Start Jam | `GET /social-connect/v2/sessions/current_or_new?activate=true&local_device_id=<id>&type=REMOTE` | `POST /social-connect/v3/sessions/new` with JSON body `{ activate: true, local_device_id?, logical_playback_identifier? }` | **Disagrees** (`v3` POST) |
| Inspect invite | `GET /social-connect/v2/sessions/info/<token>` | `GET /social-connect/v2/sessions/info/{token}` | **Agrees** |
| Join Jam | `POST /social-connect/v2/sessions/join/<token>?playback_control=listen_and_control&...` | `POST /social-connect/v3/sessions/join` with JSON body (`join_token`, `join_type`, `playback_control`, `local_device_id`, `join_attempt_id`, `permission_mode`) | **Disagrees** (`v3` JSON body + `permission_mode`) |
| End Jam / Leave Jam | `DELETE /v2/sessions/{id}` and `POST /v2/sessions/{id}/leave` | `DELETE /v3/sessions/{id}` and `POST /v3/sessions/{id}/leave` (404 treated as success) | **Disagrees on version** (`v3` vs `v2`) |
| Relay commands (`commands/from`) | `POST /v2/sessions/{id}/commands/from/{device_id}` + `social-connect-<id>` Connect tag | Not called by XPUI. The native layer sends the same request, see §6.1 | **Agrees** on the request |
| Shared queue attribution (`jam-list`) | `ListReadService/GetLists` protobuf for `spotify:list:jam-list:<session_id>`, capped at 20 items | Not used in XPUI; queue items carry `metadata.queued_by` directly, decorated via GraphQL `decorateQueuedByUsers` with no 20-item client cap | **Disagrees** |
| Host permission switches & kick endpoints | Not implemented in PR #197/#225 | Implemented: `PUT /v2/sessions/current/queue_only_mode/{enabled\|disabled}`, `PUT /v2/sessions/current/volume_control/{ENABLED\|DISABLED}`, `POST /v3/sessions/{id}/member/{memberId}/kick`, `POST /v3/sessions/{id}/participant/all/kick` | **Extends research** |
| Dealer push topics | Mentions `hm://social-connect/v2/session_update` | Subscribes to 6 topics: `session_update`, `session_messages`, `membership_upgrade_messages`, `v1/join_request_updates`, `approval_state_changed`, `broadcast_status_update` | **Agrees + 5 more topics** |
| Invites via Spotify Messages (`speechless/v1`) | Polls `speechless/v1` every 20s | Zero references to `speechless` in desktop `xpui` `1.3.14.3042`; desktop invites use `urlDispenserServiceClient.getShortUrl` (copy link + QR code) and Listen Along approval requests | **Disagrees** (not in desktop XPUI) |
| Participant cap (`32`) | Reported as 32 from Spotify Help | No hardcoded numeric cap in XPUI; server enforces cap and returns `TOO_MANY_PARTICIPANTS` / `SESSION_FULL` | **Server-enforced** (`running client: unconfirmed`) |
| Host gone / promotion | Host leaving ends Jam for all | `SESSION_DELETED` ends Jam for all; `PARTICIPANT_PROMOTED_TO_HOST` exists as a `session_update` reason and refreshes session state | **Extends research** (`running client: unconfirmed`) |
| Native local-net / BLE discovery | Noted as mobile-only | Desktop XPUI has `DesktopLocalJam` IPC (`StartScanning`, `StartBleBroadcasting`) gated by `enableJamResolveForDevicePicker` and `enableBLEJamBroadcasting` | **Disagrees** (present in desktop code, flag-gated) |

### 6.1 Who carries out a command

In a Jam in which each person listens at home, every player plays by itself. What keeps them together is the service: it
gets the commands and tells the players.

**The official client.** Read in `Spotify.dll` 1.3.14.3042 (native code, static only, no Jam was run). The part is called
`social_listening`, its classes are `CommandRedirection` and `SocialListeningApiImpl`.

- The session has a flag `redirect_commands`, next to `session_id`, `is_session_owner`, `active` and `queue_only_mode`.
- The Jam part gives the player two things: a question whether a command is to be redirected, and a function that does it.
  The answer is yes when there is a session and its flag is set. A command that names one stream
  (`logical_playback_identifier`) is redirected only when the session names the same one. Neither the role nor
  `queue_only_mode` is asked.
- Redirecting is `POST /social-connect/v2/sessions/<session_id>/commands/from/<own device id>` with the body
  `{"command": <the command as Connect has it>}`. The answer is JSON and goes back to whoever gave the command.
- After 404 or 410 the client takes the Jam for over and leaves it.
- While a Jam is on, the player gets a mode `jam` = `on`, otherwise `off`. What it changes was not found. gravify does not
  set it.
- When the line is gone for some time, a guest in a Jam at home leaves the session locally and its player is stopped. The
  times come from the server's configuration. gravify does not do this.

**The pull requests** (#197, text and behavior only). Their guests post the same request, and the service then tells the
player of the guest the same song again. The author tried joining and changing songs with two accounts, pausing was not
confirmed. An answer with `status` = `DEVICE_NOT_FOUND` counts as not delivered there.

**gravify.** `Link::ask_jam` in `crates/gravify-engine/src/connect/mod.rs`:

- With the flag set, every command of a person except the volume goes to the Jam, and our own player waits for what comes
  back as an ordinary `player/command` (devices.md §9.3). So a guest whose command is refused has not moved either.
- Without a word about the flag, a guest at home sends and everybody else does not. (ours)
- With `queue_only_mode` a guest only adds songs. Nothing else is sent and nothing is done. (ours, the official client
  leaves the refusal to the service, §3.3)
- Up to 20 songs are added one by one, so that an old idea of the queue does not replace the new one. That goes for the
  songs of an album or a playlist too. More than 20 go out as `set_queue`, which the service may refuse a guest who may
  only add songs. (ours, `unconfirmed`)
- 404 and 410 make gravify ask for the session again. It leaves when that says so. An answer that comes after the Jam was
  left means nothing.
- An answer is waited for 5 s, and nothing is tried a second time by itself. After 403, 404, 410 and 429 the commands that
  still wait are dropped, and after 429 no other goes out before the time the service names, or 5 s. (ours)
- When nothing comes back within 5 s, or the command is refused, a guest stays where it is. The host's own player does what
  was refused, and everything after that until the line is a new one, because the others follow that player. Without any
  answer, or after 5xx, it does not repeat the command, which may have been passed on. (ours)
- Without the line to the service nothing can come back. The host's player then does what it is asked, a guest can only
  pause and go on. (ours)
- The volume is never sent. Everybody in a Jam listens at a volume of their own. (decision of the owner)

**How the others hear of it.** A guest gets `player/command` requests. When the queue changes it is a whole handover of the
song that plays already. What that does to the sound is in devices.md §9.4.

`unconfirmed`, because it takes two accounts:

- That the service sets `redirect_commands` for a guest at home, and whether it does for the host. The log says it.
- That the player of whoever gave the command is left out until the service answers. The names and the single answer say so,
  the last step inside the player was not read.
- Which command the service sends for which change, and whether pausing counts for one person or for all.
- Why a guest that had moved by itself was not brought back by the next song of the host. It cannot happen any more by a
  command of a person, since none moves the guest alone.
- Whether the service needs `logical_playback_identifier` at the start. We do not send it with `new` and `join`, where it
  is optional, and our player names a new one with every song.

---

## Where gravify differs

The official client has the Jam in the queue: faces, "Invite", a card with the code, the switches and the way out above
the songs. People lost it there, and the card took half of the queue. In gravify a Jam has a right panel of its own.

- The queue keeps one line: faces, whose Jam it is, how many take part. It opens the panel.
- The top bar has a button for the panel. During a Jam it is green with the number of people. The theme Original has it
  only during a Jam.
- All of the strip below the player opens the panel, and "Jam" in the Create menu does so while a Jam goes on.
- Without a Jam the panel starts one or takes a link. A pasted link is looked up at once, a typed one after Enter or
  "Join". The question before joining is the same as for a link in the search.
- Starting and joining open the panel. Messages about people who joined lead to it ("Manage").
- There is no switch "Let others change the volume". Everybody in a Jam listens at their own volume, and a guest can always
  change theirs.
- It is not written to the settings as the open panel: after a start the Jam may be over.

---

## 7. Open / Unconfirmed Points

- How the service answers a guest's command while `queueOnlyMode: true`, apart from the message of §3.3.
- Exact UI reaction when `YOU_WERE_KICKED` or `YOU_WERE_REMOVED_UNSUPPORTED_CONTENT` arrives (in the Social Connect update handler, both clean up the session silently without emitting `SESSION_ENDED`; whether native or another layer shows a dialog is `running client: unconfirmed`).
- Whether `PARTICIPANT_PROMOTED_TO_HOST` is triggered in practice when a host disconnects unexpectedly, and exact behavior of `NO_HOST_ACTIVE_DEVICE`, `CONNECTIVITY_ISSUES`, and `CONTENT_ISSUES` session messages.
- Exact numeric participant limit enforced by the server (`32` per Spotify Help; not hardcoded in XPUI).

## Read-only operator check on Windows 1.3.14.3042

The inactive entry points in §2.1 appeared in Create, the track context menu, Connect and the Queue banner. No session was created or joined. QR, invitation and host behavior remain unconfirmed.

## gravify implementation and offline checks

The client uses the routes and request casing in §5.1 (modules 18163 and
57094), including the v3 create, join, leave and end operations. The older
v2 writes in the research comparison are not used. A short link is read
without credentials and with redirects disabled. The client only inspects
a canonical invite found in the response. Inspecting an invite never joins
a session. The search field and launch arguments accept invitations without
registering a protocol handler. The native URL dispenser is unavailable,
so Copy link and the QR card use the canonical HTTPS invite from the join
token. No invite is sent to friends.

The live configuration has Listen Along off. Its upgrade and approval
sheets are outside the active interface. An explicit Social Connect tier
takes priority. Without a product-state feed, gravify uses the account's
premium or free product as a provisional UI hint and treats an unknown
product as ineligible. The server still decides whether a request succeeds.
The mapping to product state, device discovery tokens, QR acceptance, and
wire responses above remain unconfirmed against a live Jam.

The lab uses a fabricated session for /jam/host, /jam/guest, /jam/one,
/jam/many, /jam/members and /jam/queue-only. The /jam/nearby device, the
ended session, and the free, offline and ineligible cases are synthetic.
The Jam walks cover J1–J6, D6, D9, D10, F11, L8 and Q26. Check actual
two-account audio synchronization, remote control, queue attribution,
nearby discovery and participant changes only with a separately authorized
live setup. No live session is needed for the lab.
