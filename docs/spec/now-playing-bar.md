# Now Playing Bar

Behavior specification for the bottom player bar (`<aside data-testid="now-playing-bar">`) in Spotify Desktop `1.3.14.3042`.

- Evidence basis: `dwp-now-playing-bar.css`, modules `37089`, `99673`, `87101`, `29723`, `81463`, `93075`, `82441`, `89604`, `79704`, `83704`, `32639`, `12700`, `22314`, `99953`, `39267`, `35975`, `21354`, `23015`, `21639`, `3510`, `93322`, `40371`, `68112`, `80704`, `71936`, `32096`, `94449`, `46592`, `89552`, `96945`, `66144`, `73190`, `58870`, `52016`, `43395`.
- Verification status: `code: verified`, `running client: partially confirmed` (non-playback rows 64–66, 75, and DOM/toggle parts of 69–70, 72–74, 76 confirmed in the checklist; playback controls remain open under "needs silent playback"; live flags in `docs/spec/live-flags.md`).

---

## 1. Quick Reference: Title Click and Cover Art Click

### 1.1 Clicking the Title (`data-testid="context-item-link"`)

Evidence: modules `37089`, `99673`, `4969`, `47136`, `68112`, `39023`, `259`.

| Playback item type | Clickable? | Navigation / action on primary click | Right-click | Drag |
| --- | --- | --- | --- | --- |
| Song (`ENTITY_TYPE_TRACK`) | Yes | Navigates to the parent album URI (via `contentHierarchyParent`), falling back to the track's own URI if no parent album URI exists. In the shared/legacy link helper, when a music video is actively playing, the link target switches to the primary artist URI instead of the album URI. | Opens item context menu | Draggable (single item URI) |
| Podcast episode (`ENTITY_TYPE_PODCAST_EPISODE`) | Yes | Navigates to the episode's own URI (`/episode/<id>`). Does not redirect to the parent show. | Opens item context menu | Draggable (single item URI) |
| Audiobook chapter (`ENTITY_TYPE_AUDIOBOOK_CHAPTER`) | Yes | Navigates to the chapter's own URI. The byline below the title navigates to the parent audiobook URI. | Opens item context menu | Draggable (single item URI) |
| Local file (`spotify:local:...`) | No | Non-linkable; renders as plain non-interactive text (`<span>`). | Context menu wrapper remains attached | Drag props still passed from drag hook |
| DJ narrator | No | Renders plain text from track title metadata; no link, no context menu. | None | None |
| Advertisement | Conditional | If an advertiser click URL is present, opens it in a new tab (`target="_blank"`, `rel="noopener noreferrer"`) and logs an advertiser title click; otherwise plain text. | None | None |

### 1.2 Clicking the Cover Art (`data-testid="cover-art-button"`)

Evidence: modules `37089`, `73190`, `78176`, `39023`, `71688`, `47224`, `43395`, `dwp-now-playing-bar.css`.

| Playback item type / UI state | Primary click action | Right-click | Drag |
| --- | --- | --- | --- |
| Song, Episode, Audiobook chapter, Local file, DJ narrator (when Cinema mode is `CLOSED` or `EXPANDED_PANEL`) | **Does not navigate.** Toggles the **Now Playing View** right sidebar panel (`NPV_BUTTON_CLICK` event on the right-panel state machine). | Opens item/context menu (wrapped with current context URI when available) | Draggable **only** for tracks and podcast episodes; drag start is prevented for audiobooks, DJ narration, and other types |
| Any item while Cinema mode is active (`NOW_PLAYING_VIEW` or `LIBRARY`) | Closes Cinema mode (`CLOSED`). | Same as above | Same as above |
| Inline mini-video player (`data-testid="video-player-npb"`, shown when `enableNowPlayingBarVideo` is active and video is parked in the bar) | Same toggle behavior (toggles Now Playing View or closes Cinema). Mouse-down calls `preventDefault` to avoid stealing focus. | None | None |
| Audio/Display Advertisement (standard ad, not podcast creator sponsorship) | Renders the ad logo inside an ad-click wrapper that triggers ad click navigation instead of toggling Now Playing View. | None | None |

- Accessible label on cover button and mini-video button: `"Now playing view"`.
- Cover thumbnail size: `56×56px` in the standard bar; `38×38px` (`border-radius: 2px`) in the Next/compact bar (`enableNPBNext`). Inline mini-video height matches cover height (`56px` standard, `38px` compact at `16:9` aspect ratio).
- While Now Playing View is open (right panel or cinema), cover art requests alternate artwork, except for podcast episodes whose parent show fails the alternate-art check.

---

## 2. Container, Layout Modes, and Accessory Bars

Evidence: modules `37089`, `58870`, `46592`, `71936`, `24747`, `99834`, `48801`, `52016`, `dwp-now-playing-bar.css`.

- Landmark: `<aside data-testid="now-playing-bar" aria-label="Now playing bar">`, with `data-testadtype="ad-type-ad"` or `"ad-type-none"`.
- Height: `72px` default (`--now-playing-bar-height`); `54px` (`padding-inline: 8px 14px`) when remote-config flag `enableNPBNext` (default `false`) is enabled. Height expand/collapse animates over `0.4s cubic-bezier(0.3, 0, 0, 1)`.
- Two internal bar layouts:
  1. **Standard layout (`enableNPBNext = false`)**: three horizontal flex regions — left widget (`width: 30%`, `min-width: 180px`, `padding-inline-start: 8px`), center controls (`width: 40%`, `max-width: 722px`, transport row above inline progress bar), right extra controls (`width: 30%`, `min-width: 180px`, right-aligned).
  2. **Next / compact layout (`enableNPBNext = true`, `data-testid="desktop-next-now-playing-bar"`)**: thin indicator-only progress bar along the top edge, single-row interior with `38px` cover, merged two-row metadata, compact transport controls (inline seekbar omitted), combined clickable time readout `MM:SS / MM:SS` (`data-testid="npb-playback-time"`), and compact extra controls (vertical hover volume slider of `100px`, Fullscreen button omitted, vertical divider before Cinema NPV button). Background/color transitions use `0.6s ease-in-out`.
- **Anonymous / Free-to-All mode**:
  - Renders a promotional gradient signup bar (`data-testid="signup-bar"`); clicking anywhere on it or its button opens the signup modal.
  - Playback bar enters preview mode: clicking the duration readout does not toggle remaining time, and the Queue and Connect Device Picker buttons are hidden.
- **Remote Connect / Jam bar**:
  - Hidden when inline Connect state is active (when `enableNPBNext`, `enableNowPlayingBarConnectStateInline`, or the inline-connect helper is enabled), or when neither playing remotely nor in a front Jam session.
  - Uses the bright-accent green color set when connected or in a Jam, or shows connecting status while connecting.
  - Clicking the device status (`"Playing on %device_name%"` or `"Connecting to %device_name%"`, announced in an `aria-live="polite"` region) toggles the Device Picker panel and moves focus to the device picker when opening.
  - When both a Jam session and a remote Connect device are active, shows a `1×16px` vertical separator and omits the `"Playing on "` prefix (device name only).
  - Jam listen-along popover (`role="dialog"`, `max-width: 450px`, no close button) announces its title via an off-screen polite live region (`jam-listen-along-announcement-*`) and offers **"Manage access"** (navigates to `/preferences?highlight=publish_listening_activity`) and **"Got it"** (opens Queue panel to the participant list and focuses it). Closing restores focus to the trigger button if focus was inside the dialog.
- **Secondary session ("Dodo") bar**: lazy-loaded whenever a non-front session is active.

---

## 3. Left Region: Now Playing Widget (`data-testid="now-playing-widget-v2"`)

Evidence: modules `37089`, `87101`, `21639`, `3510`, `93322`, `40371`, `20215`, `80704`, `96945`, `46592`, `49893`, `39350`.

- Landmark: `role="region"` with dynamic item `aria-label` (e.g., `"Now playing: <title> by <artist>"`); fires a screen-reader live announcement whenever the playing item URI changes. For ads: `aria-label="Advertisement"`.
- **Sponsored Content disclosure (DSA)**:
  - Inline label: shown above the title in non-compact mode for podcast episodes flagged as containing promotional content (`"Includes promotional content"`). Tooltip is active only when the text overflows/ellipsizes.
  - Automatic notice: fires once per episode URI while actively playing (`!isPaused`):
    - If Cinema/Now Playing View is **not** open: displays a controlled tooltip above the bar for **3600 ms** (dismissible early by clicking it or outside) and announces it to screen readers.
    - If Cinema/Now Playing View **is** open: shows a snackbar instead, closing it on unmount or URI change.
- **Byline / Contributors (`data-testid="now-playing-widget-v2-byline"`)**:
  - **Song**: comma-separated artist links; each navigates to its artist URI, exposes an artist context menu, and is draggable.
  - **Podcast episode**: single link to the parent show.
  - **Audiobook chapter**: single link to the parent audiobook with audiobook context menu and audiobooks drag MIME type.
  - **Podcast chapter**: resolves the parent episode's parent show.
  - **Local file**: unlinked plain text.
  - **DJ narrator**: uses artist metadata from player state.
  - **Ad**: advertiser subtitle; opens external advertiser URL in a new tab if present.
  - Leading badges before the byline (`37089`, `55124`, `53669`): the green **Live** badge for somebody who listens along in a Jam, then the speed badge of a mixed song and the Smart Shuffle sign (`provider === "enhanced_recommendation"`). There is **no explicit badge**: the paired captures play an explicit song and show none. The signs are 12 px large with 4 px between them and the byline (style sheet of `37089`). The Smart Shuffle sign is green and says `Smart Shuffle recommendation` under the pointer. It is not shown for a song from the queue. The speed badge is two chevrons, up for faster and down for slower, with a tooltip of the percentage (`73950`), and is there when the item of the playlist has an `item.speed` other than 1 (`35400`). None of it is confirmed in the running client. gravify draws the Live badge and the Smart Shuffle sign, not the speed badge: its player does not play a song at the `item.speed` of a playlist yet, so the badge would say something that is not heard.
  - Overflowing titles and bylines scroll inside a marquee container. It reaches 6 px beyond the text box on both sides and fades out over these 6 px (`dwp-now-playing-bar.css`). There is no ellipsis. The link keeps its full width behind the edge, measured at 800×600.
- **Playback Quality & Inline Remote Device row (`data-testid="context-item-info-quality"`)**:
  - Joins audio quality label and playback signifier with `" • "` in bright-accent green.
  - When **online**, clicking the quality text opens the Puffin panel (`togglePuffin` if not already open); when **offline**, renders as non-interactive plain text (`<span>`).
  - When inline Connect state is active and playing remotely, shows the remote device name in this row as a button (`"Connecting to %device_name%"` while connecting) that toggles and focuses the Device Picker.
- **BPM / Camelot Key metadata**:
  - Rendered only for tracks when the active playback context has `metadata.mix === "true"` (Mix/Automix context); shows rounded BPM, speed badge, and Camelot key.
- **Negative feedback / Hide button (left of Add button)**:
  - Shown only for tracks when negative-feedback capability is enabled, not in a front Jam session, and track provider is `"autoplay"` or `"context"` with a supported list format (swaps to DJ/radio feedback control when DJ/radio feedback mode is active).
  - Click bans/hides the track from the current context.
- **Add / Curate / Like button**:
  - Hidden during DJ narration.
  - **Audiobook chapter**: targets the parent audiobook URI; toggles pre-save when `metadata.type === "trailer"` and `is_pre_release === "true"`, otherwise toggles library save.
  - **Songs & Podcast episodes**:
    - **Uncurated (`aria-checked="false"`)**: single click immediately adds to the default destination (Liked Songs for tracks, Your Episodes for episodes), animates to green checkmark, and shows a **7000 ms** snackbar (`"Added to <destination>"`) with a **"Change"** action that opens the curation popover. On error, reverts state and shows an error toast.
    - **Already curated (`aria-checked="true"`)**: single click closes any default-curation snackbar and opens the **Add to playlist / Curation sheet** popover with a search box, playlist checkboxes, **Cancel**, and **Done** (shown only when unsaved edits exist).
    - **Closing curation sheet**: clicking outside closes **only when there are no unsaved changes**. Pressing `Escape` while inside a non-empty `role="searchbox"` clears the filter first; pressing `Escape` otherwise (or on an empty searchbox) closes the sheet.
    - **Local files** work like any other song. Module `7159` counts local tracks among the kinds that can be curated, `89189`
      gives them Liked Songs as the default place, and the button (`40371`, `49370`, `93322`) is disabled for a local file only
      while its upload to the account is running or has failed (the list is in `82450`, filled by `97471`), which gravify does not
      have. Seen in the running client: for a saved local file the button is no gray plus. A recording of the same client has the question about it, `YourLibraryService.IsCurated` with the address of the
      file, answered with yes. An earlier version of this page said that the button is disabled for local files. That was wrong.
    - **Disabled state**: disabled when the item URI is not curatable (e.g., restricted items).

---

## 4. Center Region: Player Controls (`data-testid="player-controls"`)

Evidence: modules `37089`, `32639`, `81463`, `93075`, `82441`, `89604`, `79704`, `23015`, `83704`, `12700`, `22314`, `99953`, `39267`, `35975`, `29723`, `32096`, `71936`, `94449`, `52016`, `43395`, `66144`, `dwp-now-playing-bar.css`.

Landmark `aria-label="Player controls"`, forced `dir="ltr"` even in RTL locales.

### 4.1 Mode Switching (Music vs Talk/Podcast/Audiobook vs Ad)

- **Ad mode (`data-testid="ad-controls"`)**:
  - Left group: Playback Speed (podcast ads only), Ad Negative Feedback (disabled on survey ads), Skip Back (seek `-15 s` on podcast ads, else Previous).
  - Center: Play/Pause.
  - Right group: Skip Forward (seek `+15 s` on podcast ads, else Next), Ad Positive Feedback (disabled on survey ads).
- **Talk / Podcast / Audiobook mode**:
  - Activated for episodes, audiobook chapters, podcast chapters, or podcast ads. When remote-config flag `enableContentExperiencePlayerControls` (default `false`) is enabled and the item has a URI, checks `ContentExperienceTrait === CONTENT_EXPERIENCE_TALK` first and falls back to item type.
  - Left group: **Playback Speed**, **Skip back 15 seconds**, **Previous**.
  - Center: **Play / Pause**.
  - Right group: **Next**, **Skip forward 15 seconds**, **Sleep Timer** (when `enableSleepTimer` is on).
- **Music / General mode (`data-testid="general-controls"`)**:
  - Left group: **Shuffle / Smart Shuffle**, **Previous**.
  - Center: **Play / Pause**.
  - Right group: **Next**, **Repeat**.

### 4.2 Individual Transport Controls

All icon buttons use the shared hover-or-focus tooltip with default **`200 ms`** show delay (`66144`), dismissed on any window click.

| Control (`data-testid`) | Tooltip & `aria-label` | Enabled / visible condition | Click / interaction behavior | Timings & details |
| --- | --- | --- | --- | --- |
| **Play / Pause** (`control-button-playpause`) | `"Play"` when paused, `"Pause"` when playing | Disabled when `!hasContext`, or (paused and `!canResume`), or (playing and `!canPause`). Uses `invertedLight` white circular button. | Resumes or pauses playback (`featureIdentifier: "npb"`). | Throttled **100 ms** (`leading: true`, `trailing: false`). |
| **Previous** (`control-button-skip-back`) | `"Previous"` | Enabled when `hasContext && (canSkipPrevious \|\| canSeek)`. | Calls `skipToPrevious()` (restarts current item or jumps to previous per engine threshold). | Throttled **100 ms** (`leading: true`, `trailing: false`). |
| **Next** (`control-button-skip-forward`) | `aria-label`: `"Next"`. Tooltip: `"Next"` by default; when `enableSkipNextTooltip` (default `"disabled"`) is not `"disabled"` and user is not anonymous, displays a `24×24px` cover thumbnail + `"<title> • <subtitle>"` of the next queued or up-next item (prefetched). `82441`: the subtitle names all contributors and is subdued, the text is 16 px, 12 px beside the cover, both parts share at most `50ch`. Measured 273×40 px at 9 px above the button. | Enabled when `restrictions.canSkipNext` is true. | Calls `skipToNext()`. | Throttled **100 ms** (`leading: true`, `trailing: false`). |
| **Shuffle** (`control-button-shuffle`, simple mode) | `"Enable shuffle"` / `"Disable shuffle"` | Enabled when `canToggleShuffle`. `role="switch"`, `aria-checked="true"\|"false"`. Bright accent green + active dot when on. | Toggles shuffle boolean. | Used when the Smart Shuffle wrapper is inactive. |
| **Shuffle / Smart Shuffle** (`control-button-shuffle`) | `"Enable Shuffle for <name>"`, `"Enable Smart Shuffle for <name>"`, `"Disable Shuffle for <name>"` or `"Disable Smart Shuffle for <name>"`, the name being that of the playing context. Without a name `"Enable Shuffle"` and so on. This is the wrapper for every context, also one without Smart Shuffle (`79704`, `23015`, confirmed on an album). Without a context the disabled button says `"Enable shuffle"`. | Disabled when `!canToggleShuffle`, unsupported context, or fewer than 2 modes available. | If all 3 modes (`OFF`, `ON`, `SMART_SHUFFLE`) are available, not toggle-only, and persisted counter `"smart-shuffle-menu" < 3`, opens a popover menu (`role="menuitemradio"` for Shuffle and Smart Shuffle, plus explanation text and Learn More or DSA restriction note; initial focus moves to `[aria-checked="true"]`). Otherwise cycles modes directly and shows a snackbar on entering/leaving Smart Shuffle. | Counter persisted under `"smart-shuffle-menu"`. |
| **Repeat** (`control-button-repeat`) | Label announces the **next** state (`"Enable repeat"`, `"Enable repeat one"`, `"Disable repeat"`). `role="checkbox"`, `aria-checked`: `"false"` (off), `"true"` (context), `"mixed"` (track). | Disabled when `!hasContext \|\| (!canToggleRepeatContext && !canToggleRepeatTrack)`. Bright accent green + dot when active; swaps to repeat-one icon in track repeat. | If both allowed: `OFF -> CONTEXT -> TRACK -> OFF`. If only context: `OFF -> CONTEXT -> OFF`. If only track: `OFF -> TRACK -> OFF` (and `CONTEXT -> TRACK` if currently in context repeat). | — |
| **Playback Speed** (`control-button-playback-speed`) | Tooltip: `"Change speed"`; `aria-label`: `"Playback speed <N>x"`. | Shown only in Talk/Podcast mode (or podcast ads); **hidden** when `!canChangeSpeed`. Highlighted when `speed !== 1`. Non-integer values render smaller bold (`marginalBold`), integer values use `bodyMedium` + bold `×`. | Opens `top-start` popover menu (`role="menuitemradio"`) with **31 speeds**: `0.5x` to `3.5x` in `0.1x` steps. Initial focus moves to `[aria-checked="true"]` and scrolls it to center. Clicking sets speed and closes menu. | Display rounded to 2 decimal places. |
| **Skip Back 15s** (`control-button-seek-back-15`) | `"Skip back 15 seconds"` | Enabled when `restrictions.canSeek`. | Calls `seekBackward(15000)`. | Talk/Podcast & podcast ads only. |
| **Skip Forward 15s** (`control-button-seek-forward-15`) | `"Skip forward 15 seconds"` | Enabled when `restrictions.canSeek`. | Calls `seekForward(15000)`. | Talk/Podcast & podcast ads only. |
| **Sleep Timer** (`control-button-sleep-timer`) | Tooltip: `"Sleep timer"`; `aria-label` appends remaining time when active. `role="checkbox"`, `aria-checked={isActive}`. | Shown only in Talk/Podcast mode when `enableSleepTimer` (default `false`) is true. Disabled when user has capability but no options (including Off if active) are allowed. Without capability, wraps in an upsell gate. | Opens `top-start` menu (`role="menuitem"`): **5 min, 10 min, 15 min, 30 min, 45 min, 60 min, End of episode/chapter**, plus **Turn off timer** when active. Each option disabled individually per restriction reasons. | Countdown ticks every **1000 ms**; inline countdown label hides at container width `< 400px` (or `< 1100px` in `npb-next`), collapsing button to `32px` icon-only. |

### 4.3 Progress Bar / Seekbar (`data-testid="playback-progressbar"`)

Evidence: modules `29723`, `71936`, `32096`, `94449`, `43395`, `52016`.

- **Time readouts**:
  - Both use tabular digits (`29723`), as do numbers, times and play counts of song lists (`64965`).
  - Elapsed (`data-testid="playback-position"`): formatted `M:SS` / `H:MM:SS`, or `-:--` when `!hasContext`, `duration <= 0`, or `metadata.is_narration === "true"`. Interpolated on a **1000 ms** interval while playing.
  - Duration / Remaining (`data-testid="playback-duration"`): displays total duration by default, or `-M:SS` remaining time when toggled. Clicking toggles persisted preference `"isPlaybackBarRemainingTimeToggled"` (no-op in anonymous preview mode). In `enableNPBNext`, combined into `data-testid="npb-playback-time"` (`MM:SS / MM:SS`, zero-padded to 5 chars, `dir="ltr"`) and clickable for the same toggle.
- **Scrubbing & Seeking**:
  - Interactive when `hasContext && duration > 0 && !isNarration`; `seekTo(ms)` commits only when `restrictions.canSeek` is true.
  - While dragging, elapsed time previews the drag position without sending intermediate seeks; drag end commits `seekTo(ratio * duration)`.
  - Keyboard seek step: **5000 ms** (5 s) for tracks, **15000 ms** (15 s) for episodes, `0` otherwise.
  - Accessible slider label: `"Change progress"`, with `aria-valuetext` combining elapsed and total time.
- **Podcast Chapter Markers**:
  - Loaded for episodes (not standalone chapters) when fewer than 50 chapters exist.
  - Hidden completely when bar width `< 280px`, or when chapter count exceeds width limits: `<= 300px: max 15`, `<= 350px: max 25`, `<= 420px: max 35`, `<= 500px: max 45`, `> 500px: unlimited`. Individual chapters spanning `< 2%` of total duration are visually hidden.
  - Hovering previews the chapter segment (played in accent, preview in `#b3b3b3`, unplayed in `#404040`) and shows `"<time> • <chapterTitle>"`.
  - Keyboard toolbar (`role="toolbar"`): roving `tabIndex` (`0` on focused/first marker, `-1` on others); `ArrowLeft`/`ArrowUp` and `ArrowRight`/`ArrowDown` move focus; `Enter`/`Space` or click seeks to chapter start and **auto-resumes** playback if paused (`featureIdentifier: "episode-npv"`).
- **Video Thumbnail Preview (`data-testid="thumbnail-preview"`)**:
  - Shown on hover/drag when video player is active, bar width `>= 280px`, and remote-config flag `enableVideoThumbnailScrubbing` (default `false`, module `43395`) is true. Updates throttled every **50 ms** (`leading: true`, `maxWait: 50`), offsetting by `pointer.start_position`. Scaled to fit `170px` width.
- **Easter Eggs**:
  - **Star Wars Lightsaber**: activates on specific Star Wars playlists/owners, track/album matching `/Star Wars/i`, or typing `THX1138`. Adds `data-testid="saber-hilt-button"` to cycle 7 sabers (Anakin, Luke, Vader, Rey, Leia, Mace, Ahsoka).
  - **Stranger Things**: activates on playlist `spotify:playlist:37i9dQZF1DXc3KPAjGyPdm` when Cinema is closed, `enableStrangerThingsEasterEgg` (default `false`) is on, and reduced-motion is off; triggers canvas flashlight animation after **5000 ms** of inactivity (with random `5–20 s` flicker intervals).

---

## 5. Right Region: Extra Controls

Evidence: modules `37089`, `21354`, `34674`, `46592`, `89552`, `66144`, `52016`, `dwp-now-playing-bar.css`.

- **Standard bar order**: DJ Jump -> Lyrics -> (Jam Avatars if inline Connect active) -> Queue -> Connect Device Picker -> Volume -> Miniplayer -> Fullscreen -> Now Playing View Cinema (no separator).
- **Next / compact bar (`enableNPBNext`) order**: DJ Jump -> Lyrics -> Volume (vertical hover `100px`) -> (Jam Avatars) -> Queue -> Connect Device Picker -> Miniplayer -> vertical divider + Now Playing View Cinema (Fullscreen omitted).
- **Shared toggle button states**: `aria-pressed` for non-dialog toggles, `aria-expanded` + `aria-haspopup="dialog"` for popup toggles (tooltip disabled while dialog is open). Hover/focus-visible turns icon `#ffffff`; active press turns `#ffffffb3`; active state shows `#1db954` + bottom active dot (unless active dot is suppressed). Disabled controls use `0.3` opacity and `cursor: not-allowed`.

### 5.1 DJ Jump Button
- Rendered only during AI DJ playback; triggers DJ vibe refresh.

### 5.2 Lyrics Button (`data-testid="lyrics-button"`)
- Visible only for non-anonymous users playing a track URI without `segment.index` metadata.
- Active when the lyrics route or Cinema mode (`NOW_PLAYING_VIEW` with `"lyrics"` variant and not playing video) is open; while active, remains enabled regardless of availability checks so the user can always exit.
- Otherwise disabled with tooltip `"Looks like we don't have the lyrics for this song."` when unavailable (uses full availability query when `enableLyricsFullAvailabilityCheck` is true; enabled tooltip: `"Lyrics"`).
- Click: when lyrics Cinema is inactive, switches Cinema variant to `"lyrics"` and opens Cinema if closed (tracking whether this button opened it). When already active, closes Cinema if this button opened it, or restores the previous variant (default `"artwork"`).

### 5.3 Jam Session Avatars
- Shown only when inline Connect state is active and a front Jam session has a host.
- Tooltip & `aria-label`: host session title (plus listen-along status). Clicking opens the Queue right panel.

### 5.4 Queue Button (`data-testid="control-button-queue"`)
- Hidden for anonymous users. Disabled if the right-panel state machine cannot accept `QUEUE_BUTTON_CLICK`.
- Tooltip & `aria-label`: `"Queue"`. Focus restore key: `Queue`. Click toggles Queue right panel.
- **Drag-and-drop**: accepts tracks, local tracks, and episodes when `disallowAddToQueueReasons` is empty. Dropping appends dragged URIs to the queue; long-hovering a drag over the button automatically opens the Queue panel.

### 5.5 Connect to a Device
- Hidden for anonymous users. Tooltip & `aria-label`: `"Connect to a device"`.
- Icon reflects remote device type / group / local headphone type, or Puffin icon when Puffin audio enhancement is active.
- **Panel mode (default)** vs **Popup mode (`enableNowPlayingBarConnectPopup`, default `false`)**:
  - **Panel mode**: click toggles the Device Picker right panel and focuses it on open.
  - **Popup mode** (`width: 360px`, `placement: "top"`, `min-height: min(480px, max-height)`, `max-height: min(560px, 75vh)`):
    - Mouse hover opens non-modal preview after **150 ms**.
    - Moving off the trigger toward the popup holds it open for **500 ms** while inside a safe-triangle polygon (`±4px` horizontal padding around popup edges); leaving the triangle or popup closes after **150 ms**.
    - Clicking pins the popup as modal, or closes if already pinned. After closing, hover reopen is suppressed until the pointer leaves the trigger's bounding rect.
    - Clicking outside closes except inside modal portals (`.ReactModalPortal`).
- **Connect Nudge Popover**:
  - Suppressed when window is unfocused, Device Picker is open, or a blocking dialog/fullscreen/overlay is open.
  - Auto-hides after **8000 ms** (paused while hovered; closes on mouse leave once expired, or immediately when Device Picker opens).
  - Trigger 1 (*"Listen from your speaker"*): on play/resume of non-video playback locally when an enabled local-network device of type `AUDIO_DONGLE`, `AVR`, `CAST_AUDIO`, `CAST_VIDEO`, `GAME_CONSOLE`, `SPEAKER`, `STB`, or `TV` is available, default output is neither headphones nor Bluetooth/USB speakers, and **>= 8 hours** have elapsed since `"connect-nudge-triggered-at"` (in Developer Mode, `Shift+Alt+F10` rewinds the timestamp by 8 hours).
  - Trigger 2 (*"In beta, the DJ's voice is unavailable on this speaker"*): on playing DJ (`spotify:playlist:37i9dQZF1EYkqdzj48dyYq`) or switching to a remote device that does not support DJ narration.
- **Puffin Headphone Upsell**: when audio output switches to non-onboarded headphones, not dismissed (`"npb-tooltip"`), and Puffin panel is closed, opens a `top-start` popover (`max-width: 332px`) offering Cancel or Confirm.

### 5.6 Volume Control (`data-testid="volume-bar"`)
- Forced `dir="ltr"`. Disabled when `volume === -1` (fixed-volume remote device) or volume control is disabled; displays at `100%` when disabled.
- **Mute button (`data-testid="volume-bar-toggle-mute-button"`)**:
  - Tooltip & `aria-label`: `"Mute"` / `"Unmute"` (switches to `"Unmute"` when `volume === 0`).
  - Icon buckets: `0` = off, `< 1/3` = low, `< 2/3` = medium, `>= 2/3` = high.
- **Volume slider**:
  - `min=0`, `max=1`, keyboard `step=0.1` (`10%`), `aria-label="Change volume"`.
  - Dragging throttles `setVolume` every **25 ms** (`leading: true`, `maxWait: 50`) and logs drag analytics after **500 ms** trailing.
  - Hovering either the mute button or slider applies active green slider styling.
- **Mouse wheel**: scrolling over `volume-bar` (when enabled) takes the dominant axis (`|deltaY| > |deltaX| ? deltaY : deltaX`), uses `nativeEvent.wheelDelta || dominantDelta`, clamps to `[-120, 120]`, divides by `1200` (up to `±10%` per notch), and clamps result to `[0, 1]`.
- **Hover / vertical mode**: active when `enableNPBNext` is on (vertical `100px` slider), or when `!isAnonymous && inlineConnectActive && viewport <= 1023px` (vertical `80px` slider). In hover mode, the slider container is omitted completely when volume control is disabled.

### 5.7 Miniplayer / Picture-in-Picture (`data-testid="pip-toggle-button"`)
- Shown only when an item is loaded and miniplayer eligibility is true.
- Tooltip & `aria-label`: `"Open Miniplayer"` / `"Close Miniplayer"`. Toggles the standalone Picture-in-Picture miniplayer window.

### 5.8 Fullscreen Button (`data-testid="fullscreen-mode-button"`)
- Hidden in `enableNPBNext`, or when the fullscreen gate / browser Fullscreen API is unavailable. Disabled when `!hasContext`.
- Tooltip & `aria-label`: `"Enter Full screen"` / `"Exit full screen"`.
- Click toggles fullscreen on `document.body` (with screen wake lock) and after **1 ms** sets Cinema mode to `NOW_PLAYING_VIEW` (entering) or `CLOSED` (exiting).

### 5.9 Now Playing View Cinema Button (`data-testid="now-playing-view-cinema-button"`)
- Shown only when `enableNowPlayingViewCinema` (default `false`) is true.
- Disabled when `!hasContext` (delays disabling until `blur` if currently focused/closing).
- Tooltip & `aria-label`: `"Now Playing View"`. Hides the bottom active dot and uses active button styling instead.
- Click toggles Cinema Now Playing View; resets incompatible open Cinema states to `CLOSED` first.

---

### 5.10 The bar in three panels (ours, the theme gravify)

Not in the official client. With `player: "columns"` the bar is 64 px high and has three panels, each exactly as wide as what is above it:

- **Left**, below the library: cover, song, sign to save. The cover and the text stand under those of the library.
- **Middle**, below the page: Grave, the buttons and the line of the song in one row. The line takes all the room that is left and is up to 23 px
  thick where the song is loud. A song whose loudness is not known, and podcasts, have an even line.
- **Right**, below the panel on the right: everything else. The volume takes the room that is left.

The right one gets wider than the panel above it when extensions put more signs into it than there is room for. A library between 240 and 480 px and a panel on the right between 280 and 480 px give their width; otherwise the outer panels have 280. Below 560 px the middle has the
buttons above the line, below 440 px no Grave, and where it would have less than 340 px the bar is one panel as with `floating`. The strip of another device or
a Jam is a panel of its own, 4 px below.

While nothing plays, the closed panel on the right still has its ground, empty and without an arrow, so that there is no hole above the end of the bar. The page does not get
wider instead, because it would jump when the last song is known a moment after the start. The official look leaves the place blank.
Without the strip (5.11) there is no such ground, and the bar ends where the page ends.

### 5.11 Buttons the user takes out (ours)

Not in the official client. Every button of the bar can be hidden, in all its forms, except what a player needs: play and
pause, and the line of the song. Like and dislike of an advertisement are not in the list and cannot be hidden.

- **Where:** a right click on the bar beside or on its buttons, and "Buttons in the player bar" in the settings. Both open
  the same list with a check mark for each that is shown. It stays open, so that several can be chosen. A click on a row
  that is off brings the button back. The song at the left keeps the menu it had.
- **What is in it:** only what the bar can have now. For music: shuffle, previous, next, repeat. For what is spoken: speed,
  15 seconds back and forward, previous, next, sleep timer. Then the buttons of extensions that are on, Lyrics, Now playing
  view (only without the strip), Queue, Connect to a device, Volume, Miniplayer and Full screen.
- **Extensions:** hiding the button of a built-in extension leaves the extension on. Turning the extension on again shows
  its button again. The number beside the volume goes with the volume. Add-ons of others bring their own buttons beside
  the song; those go with the add-on.
- **No gap:** the others move together, in the order they had. The play button stays in the middle. With the volume, the
  slider takes the room. Without it, the right panel of 5.10 is as wide as its signs while nothing is open above it, and
  the line of the song gets the rest; below an open panel the signs share the width of that. With nothing in it there is
  no such panel.
- **Another way:** View in the menu at the top left has Lyrics, Now playing view, Miniplayer and Full screen. Shuffle,
  repeat, previous, next, 15 seconds back and forward, speed, volume, queue and devices have their shortcuts
  (`keyboard-shortcuts.md`). The menu of the playing song has Key & tempo, the sleep timer and the way to the playing song;
  for what is spoken the sleep timer is there only while its button is hidden. A right click on the line of the song has
  the part to repeat and the marks.
- **Saved** as `hidden_bar_buttons`, a list of names that never change. A name of a newer version is kept.

**The button of the Now Playing view.** It stands between Lyrics and Queue while "Strip at the right edge" is off. It is
pressed while the view is open, and off while nothing was played. Evidence: `dwp-now-playing-bar.js` of the official client
has no such button; there a click on the cover opens and closes the view (reason `NPV_BUTTON_CLICK`), and the nearest thing
is the cinema button of 5.9, which is off by default. Code: read. Running client: unconfirmed.

## 6. Reduced Motion and RTL

Evidence: `dwp-now-playing-bar.css`, modules `37089`, `21354`, `29723`.

- **Reduced motion (`prefers-reduced-motion: reduce`)**: disables bar background/color transitions, height expand/collapse animation, progress bar track transition (`0.25s cubic-bezier(0.4, 0, 0.6, 1)`), divider opacity transition, chevron flip (`0.15s ease-in-out`), and the Stranger Things canvas animation.
- **RTL (`[dir=rtl]`)**: Player Controls (`data-testid="player-controls"`), time readouts, and Volume Bar (`data-testid="volume-bar"`) force `dir="ltr"`. Signup bar text margins and Jam avatar radial cutout masks invert horizontally under `[dir=rtl]`.

---

## 7. Feature Flags Affecting Now Playing Bar

All defaults below come from modules `52016` and `43395`. **The live values for the running account must be read later (`unconfirmed`).**

| Flag name | Module | Client default | Effect |
| --- | --- | --- | --- |
| `enableNPBNext` | `52016` | `false` | Switches to `54px` Next Now Playing Bar layout |
| `enableNowPlayingBarConnectStateInline` | `52016` | `false` | Moves remote device label into quality row and Jam avatars next to Queue button |
| `enableNowPlayingBarConnectPopup` | `52016` | `false` | Opens Connect device picker as a `360px` hover/click popup above the bar |
| `enableNowPlayingViewCinema` | `52016` | `false` | Shows Now Playing View Cinema toggle button |
| `enableSleepTimer` | `52016` | `false` | Shows Sleep Timer button in talk/podcast/audiobook mode |
| `enableLyricsFullAvailabilityCheck` | `52016` | `false` | Uses full availability query before enabling Lyrics button |
| `enableContentExperiencePlayerControls` | `52016` | `false` | Uses `ContentExperienceTrait` to pick talk vs music controls |
| `enableSkipNextTooltip` | `52016` | `"disabled"` | Shows artwork + title/artist preview of next item in Next button tooltip |
| `clearStreamSlotOnSponsoredContextMismatch` | `52016` | `false` | Clears mismatched stream ads in sponsored playlist contexts |
| `enableConnectedStateObserver` | `52016` | `true` | Logs errors related to connected state and ad info |
| `enableStrangerThingsEasterEgg` | `52016` | `false` | Enables Stranger Things progress bar canvas easter egg |
| `enableNowPlayingBarVideo` | `43395` | `false` | Parks inline video player in the cover-art slot when other video surfaces are closed |
| `enableVideoThumbnailScrubbing` | `43395` | `false` | Shows video thumbnail preview on hover/drag over progress bar |

## Transport check on Windows 1.3.14.3042

The §4 controls, album action and active row changed to Pause together. Both skip buttons were enabled. The document title changed during playback and reverted when paused. The seek bar preview showed 1:01 during a drag while the player position remained 544 ms. Release committed 61990 ms without resuming. See [engine.md](./engine.md) for the Previous samples, explicit Next from repeat one and shuffle reversal.
