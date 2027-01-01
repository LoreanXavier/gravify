# Now Playing View (NPV) Panel Specification

Clean-room specification of the Spotify Desktop Now Playing View right-sidebar panel (`NowPlayingViewV2`) and its transitions to Cinema Mode and overlay panels, derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Server-controlled flags list their code defaults; their live values on the running account must be read later.

---

## 1. Panel Lifecycle, Empty/DJ/Ad Modes, and Transitions

Evidence: `33069`, `64849`, `90835`, `99973`, `53019`.

- **Host panel**: Right sidebar panel (`panel: NowPlayingView`, `pageId: NOWPLAYINGV2`, `navigationalRoot: NOW_PLAYING_PANEL`, `featureIdentifier: "now_playing_panel"`). When Cinema Mode is in `NOW_PLAYING_VIEW`, the sidebar NPV unmounts (`null`) and NPV renders in the main Cinema pane (`paneMode: MAIN` instead of `AUXILIARY`).
- **Top-level view branching**:
  - **No active context / nothing playing**: Renders the NPV empty-state panel.
  - **Standard audio/video ad**: Renders the dedicated Ad view (replacing the normal NPV header and scrollable content).
  - **Your DJ narrator**: Renders the DJ narrator view with header scroll-background tint disabled (`disableScrollBackground: true`).
  - **Normal media (Track, Episode, Audiobook Chapter, Local File, Kallax)**: Renders the fixed header above the scrollable main content container.
- **Auto-scroll reset on track change**: Whenever the active item URI changes, the NPV scroll container immediately resets `scrollTop = 0`.
- **Overlay panel transition**:
  - Switching between NPV and right-sidebar overlay panels (Queue, Friend Activity, Device Picker, Edit Transition, Assisted Curation) animates the overlay panel vertically by `200px` with opacity fade:
    - **Enter**: `opacity: 0 -> 1`, `translateY(200px) -> translateY(0)` over **`200 ms`** (`cubic-bezier(0.9, 0, 0, 1)`), clearing `transform` to `none` on completion.
    - **Exit**: `opacity: 1 -> 0`, `translateY(0) -> translateY(200px)` over **`300 ms`** (`cubic-bezier(0.5, 0, 0.3, 1)`).
    - When overlay animation is disabled (e.g., non-animated panel switch or reduced animation), duration is `0 ms` with `transform: none`.
  - NPV remains mounted for **`300 ms`** during overlay transitions so panels do not flash.

---

### Motion observed in the client

Modules `33069`, `64849` and `90835` describe the overlay. The lab motion capture
(`web-animations-and-transitions.json`, intervals `panels/queue`, `panels/listening` and `panels/npv`)
recorded a 200 ms entrance with easing (0.9, 0, 0, 1) for Queue and Listening activity. Opening Queue
also recorded a 300 ms animation with easing (0.25, 0.1, 0.35, 1). Returning to Now Playing recorded
300 ms with easing (0.5, 0, 0.3, 1). Which property the additional Queue animation controls remains unconfirmed.

## 2. Fixed Header Bar

Evidence: `33069`, `47136`, `39350`, `39023`, `49151`.

The bar is 64 px high and lies over the contents, which scroll below it: the first card starts 64 px below the top of the
panel, the scroll bar 64 px below it and ends 4 px above its lower edge. At the top the bar has no ground of its own.
Over the first 32 px of scrolling its ground goes from clear to the ground of the panel (`#121212`) and its shadow from
nothing to 6 px down, 10 px soft, black at 60 %, both evenly (rules of `HMwEYfqJnNpFPPs0mEgw`; the clear bar at the top is
confirmed in `npv/song-canvas`, the solid one in `panels/npv-scrolled-mid`). Over a Canvas its icons are white, elsewhere
subdued (confirmed in `npv/song-canvas` and `panels/npv-top`).

Three horizontal zones:
1. **Leading — Collapse / Hide Button**:
   - Tooltip & `aria-label`: Hide Now Playing View (`web-player.now-playing-view.hide`).
   - Clicking collapses the right panel and transfers keyboard focus to `NPV_PEEK_EXPAND_BUTTON` (`preventScroll: true`).
2. **Center — Context Title** (`bodyMediumBold`, `dir="auto"`, horizontal marquee scrolling when overflowing):
   Resolved in strict priority order:
   1. **Ad** (`item.type === AD`): Plain text `"Advertisement"` (not clickable, not draggable).
   2. **Autoplay** (`provider === "autoplay"`): Clickable link `"Based on <Context Name>"` navigating to the source context URI (with `?uid=<uid>&uri=<itemUri>` when both exist), draggable, right-click opens context menu.
   3. **Queue** (`provider === "queue"`): Static link `"Queue"` navigating to `spotify:app:queue` (not draggable).
   4. **Your DJ** (DJ context URI or `lexicon_set_type === "your_dj"`): Plain text `"<station_title> • <station_subtitle>"` (omitting empty parts).
   5. **Artist Top Tracks**: Clickable link to `/artist/:id` (no `?uid=&uri=` query params), draggable, right-click opens artist context menu.
   6. **Local Files**: Static link `"Local Files"` navigating to `/collection/local-files` (not draggable).
   7. **Sponsored Playlist**: Context link (with `?uid=&uri=`, draggable, right-click menu) plus advertiser attribution subtitle.
   8. **Default Context** (Playlist, Album, Show, Audiobook, Liked Songs, etc.): Clickable link to the playing context URI with `?uid=<uid>&uri=<itemUri>` (when both are present) so the destination page highlights the active track; draggable; right-click opens that context's menu; middle-click follows standard link behavior.
3. **Trailing Actions**:
   - **More Options (`...`) Button**: Small non-condensed button; hidden for generic `spotify:media:*` URIs. Click opens the current item's context menu with `canToggleCanvas: true` (allowing the user to show/hide Canvas in NPV).
   - **Expand to Cinema Mode Button** (focus key `NPV_OPEN_CINEMA_MODE_BUTTON`): Small icon button; tooltip & `aria-label` expand to Cinema Mode. Click opens Cinema Mode in `NOW_PLAYING_VIEW`.

---

## 3. Visual Frame (Artwork, Canvas, Video, Placeholders, and Embedded Ads)

Evidence: `33069`, `80154`, `44332`, `22446`, `52022`, `52016`.

- **Offline fallback**: When **offline**, always renders static `1:1` Cover Art regardless of video/Canvas/ad state.
- **Viewport visibility**: An observer at `threshold: 0.5` (`initialInView: true`) only decides which element carries the name for the transition to Cinema Mode. It neither hides nor stops a Canvas.
- **Shared layout animation**: Transitions between visual modes (square artwork, native video aspect ratio, expanded portrait Canvas) animate smoothly under `layoutId="npv-visual-slot"` with **`duration: 1000 ms`**, easing **`cubic-bezier(0, 0, 0, 1)`**.
- **Online visual priority (strict order)**:
  1. **Inline Video** (`"inline"`): Renders the live video player at its native aspect ratio (falling back to the last recorded aspect ratio) and sets video UI flag `npv = true` while NPV is the active right panel. Right-click opens the item context menu (`canToggleCanvas: true`).
     The inline video and the two placeholders below exist only while the playing item is a video. A song shows its Canvas or its cover, also while another device plays it (`33069`; `unconfirmed` in the running client, no capture has another device).
  2. **Picture-in-Picture Placeholder** (`"pip-placeholder"`): Shows `"Playing in Picture-in-Picture"` (`bodySmall`) with a small secondary **"Return playback"** button that clears the `documentPip` video UI flag and closes the PiP window.
  3. **Connect Remote Device Placeholder** (`"connect-placeholder"`): Shows `"Connecting to <device>"` or `"Playing on <device>"` (`bodySmall`) with a small secondary **"Select another device"** button toggling the Device Picker panel. Both placeholders are 16:9, black, as wide as the panel, with corners of 8 px; the text and the button stand below each other in the middle, 16 px apart.
  4. **Looping Canvas** (when `showCanvasInNPV === true`):
     - Plays looping Canvas video (`playbackType: LoopOnPlayback`, `loadingStrategy: "eager"`, `pauseInBackground: false`) or animated Canvas image, with gradient overlay. A pause keeps the last frame, and playing on another device does not take the Canvas away (`33069`, `unconfirmed` in the running client). See "The Canvas behind the contents".
     - **Click**: Toggles Canvas aspect ratio between **`1 / 1`** (square, default) and **`9 / 14.5`** (expanded portrait).
     - **Right-click**: Opens item context menu (`canToggleCanvas: true`).
     - **Drag**: Draggable with `[itemUri]` and item name.
  5. **Embedded Display / Carousel / HTML Ad**:
     - Eligible on non-Canvas tracks (`!metadata["canvas.fileId"]`) while NPV is active, window is focused, sponsorships finished loading, no ad is currently stored, and elapsed time since the previous render exceeds `embeddedAdsRefreshTimeInterval * 1000 ms` (default **`1800 s`**, range `0–86400 s`).
     - Waits **`2000 ms`** after track change before entering.
     - **Slide animation**: Enters from `opacity: 0, translateY(-100%)` to `opacity: 1, translateY(0)` over **`350 ms ease-out`**; exits in reverse over **`350 ms ease-out`**.
     - Formats: single-image display card, interactive horizontal carousel (`enableEmbeddedAdsCarousel`, default `false`; supports `ArrowLeft`/`ArrowRight` when hovered, previous/next buttons, dot indicators), and sandboxed `credentialless="true"` HTML iframe (`enableEmbeddedAdHtmlDisplay`, default `false`; communicates via `postMessage` with a UUID nonce, **`10000 ms`** load timeout, optional video-error hiding under `enableEmbeddedAdHtmlVideoMonitoring`, default `false`).
     - Includes dismiss (`×`) or feedback (`...`) controls (gated by ad feedback kill-switches).
     - While an embedded ad occupies the visual slot, renders a **`56px`** minimized cover-art thumbnail (`desiredLabel: "small"`) inline to the left of the track title in the Item Info Row; clicking it navigates to the album (for tracks) or item URI (for other items), dragging drags the item, and right-clicking opens its context menu.
  6. **Standard Cover Art** (`data-testid="cover-art-slot"`): Square `1:1` artwork; right-click opens item context menu; draggable.

### The Canvas behind the contents

Evidence: `33069` and its styles. Sizes and the picture at rest confirmed in `npv/song-canvas` at the three sizes; the
frame's change and the video's fixed size confirmed in the running client (see below). Scrims under the pointer are read only.

- **Two boxes.** The square in the layout (panel width less 32 px) is only room and takes the click. The video is drawn in
  a box of its own behind all contents: it starts at the top of the panel, below the header bar, is as wide as the panel
  (64 px above the square and 16 px to each side of it), 9:16, with corners of 8 px. The video fills it, cut where needed.
  Clips come in other shapes too: 1620 x 1080, 1988 x 1280 and 590 x 1280 were seen. They keep their shape, and the
  middle is shown.
- **Scrolling.** The video belongs to the contents and scrolls away with them.
- **Expanded.** A click makes the square 9:14.5 and back, over 1 s with (0, 0, 0, 1). The video does not change its size.
- **Scrims.** Three over the whole video, all in the ground of the panel (`#121212`), from top to bottom:
  1. 85 % at the top, clear at 30 %.
  2. Clear down to 55 %, 80 % at 72 %, solid from 90 %. Expanded: 80 %, 93.25 % and 99 %, moving with the square.
  3. 63 % at the top, 53 % from 30 % to 70 %, solid from 95 %. It is there at rest and goes away within 600 ms
     (0, 0, 0, 1) while the pointer is over the video or the keyboard focus is in it.
- **Nothing is blurred.**

---

## 4. Controls Below Visual Frame & Item Info Row

Evidence: `33069`, `51351`, `84585`, `99673`, `87101`, `52016`.

The entire block below the visual frame animates smoothly (`layout="position"`, `1000 ms`, `cubic-bezier(0, 0, 0, 1)`) whenever the visual frame changes aspect ratio.

### 4.1 Media Action Pills (Online Only)
Hidden completely when offline. Rendered in horizontal order:
1. **Switch to Video / Switch to Audio**: Shown for songs with an associated music video. Uses `overMedia` colorSet when Canvas is displayed behind it (and no inline video is active), otherwise `base`. Switching to video automatically expands into Cinema Mode (`NOW_PLAYING_VIEW`) when `enableImprovedCinemaModeOpenOnMusicVideoPlayback` (default `false`) is true AND the user setting *"Open expanded video view automatically"* is on AND Picture-in-Picture is not open.
2. **Switch to full episode**: Shown when the player exposes signal `SWITCH_TO_FULL_EPISODE` (standalone podcast chapter playback); sends `playerApi.sendSignal(SWITCH_TO_FULL_EPISODE)`.
3. **Chapters**: Shown for podcast episodes with `> 0` chapters (not standalone chapter playback); small tinted secondary button navigating to `/episode/:id?episodeTab=chapters`.

### 4.2 Item Info Row
- **Container-width breakpoints**: `XSMALL` (`0px`), `SMALL` (`280px`), `MEDIUM` (`320px`). Trailing action icon buttons upgrade from `size="small"` (`< 320px`) to `size="medium"` at container width `>= 320px`.
- **Title** (`titleSmall`, `dir="auto"`, horizontal marquee when overflowing): Uses the same linkability rules as the Now Playing Bar (Song -> album, Episode -> episode, Audiobook chapter -> chapter, Local file -> plain `<span>`), draggable, right-click opens item context menu (`canToggleCanvas: true`), middle-click follows standard link behavior when linkable.
- **Subtitle** (`bodySmall`, `textSubdued`, `dir="auto"`, horizontal marquee when overflowing): Preceded by explicit / `19+` badge when applicable; lists clickable contributor links (artists, podcast show, or parent audiobook), each individually draggable and right-clickable for its own context menu.
- **Trailing buttons**: Share / copy link, Save / Like / Curation, and secondary quick action.

---

## 5. Dynamic Info Cards (Ordered Per Content Type)

Evidence: `33069`, `14649`, `52016`, `97263`.

Each card is wrapped in an error boundary and Suspense boundary (`fallback: null` at the section wrapper, with per-card skeleton placeholders inside) so missing or failing cards hide cleanly without disrupting other sections.

| Playing Content Type | Rendered Cards (Exact Top-to-Bottom Order) |
| --- | --- |
| **Song / Track** | 1. Sponsored Playlist card (if sponsored context)<br>2. Lyrics preview card (hidden for videos)<br>3. Related Music Videos (gated on `enableRelatedVideos`, default `false`)<br>4. Related Audio Tracks<br>5. About the Artist<br>6. Credits<br>7. On Tour / Live Events<br>8. Merch Offers |
| **Podcast Episode** | 1. Comments (if enabled)<br>2. Gated / Paid Content banner<br>3. Episode Chapters<br>4. About the Episode<br>5. About the Podcast<br>6. Read-Along / Transcript preview |
| **Library User-Customized (LUC) Talk Episode** | 1. About the Episode<br>2. About the Podcast |
| **Podcast Show** | 1. About the Podcast |
| **Audiobook Chapter** | 1. About the Author |
| **Kallax** | 1. Kallax Details |
| **Local File / Ad / LUC Music** | None (jumps directly to Next in Queue card) |

### Key Card Behaviors
- **Lyrics Preview Card** (`data-testid="lyrics-npv-section"`):
  - Hidden for videos, non-track URIs, or tracks without lyrics. Uses artwork-derived `--lyrics-color-*` theme variables.
  - **Collapsed preview mode (default)**: Heading `"Lyrics preview"`, renders static non-synced snippet (`isSnippet: true`, `isTimeSynced: false`), header action icons hidden, footer shows small `invertedLight` **"Show more"** button.
  - **Expanded card mode**: Heading `"Lyrics"`, renders live time-synced lyrics with unconditional auto-scroll (or unsynced banner `"These lyrics aren't synced to the song yet."`), resets scroll to top on track change, footer shows **"Show less"** button, and header shows up to two small icon buttons:
    - **Fullscreen button** (shown only when fullscreen is supported AND (`enableFullscreenMode` is true OR item supports fullscreen)): Toggles window fullscreen on `document.body`, switches Cinema sub-tab to `"lyrics"`, and opens **Cinema Mode (`NOW_PLAYING_VIEW`)** (does **not** navigate to `/lyrics`).
    - **Cinema Mode button**: Opens Cinema Mode (`NOW_PLAYING_VIEW`) directly on the `"lyrics"` sub-tab.
  - **Capped state**: When `capStatus === "CAPPED"`, replaces the Show more / Show less footer with the monthly-limit notice and `"Learn more"` button.
- **About the Artist**: Displays artist photo, verified / AI Persona (`enableAiPersonaBadge`, default `true`) / Fresh Finds badges, monthly listeners, Follow/Following toggle, and truncated bio; clicking the card opens the **Artist About Modal**.
- **About the Author**: Displays author avatar, clickable author name link, Follow/Following toggle, and truncated bio; clicking opens the **Author Bio Modal**.
- **Credits**: Displays top contributors (artists, writers, producers) with optional AI disclosure (`enableAiDisclosure`, default `false`) and AI-attributed role tags (`enableAiCreditsAttribution`, default `false`), plus **"Show all"** button opening the full **Song Credits Modal**.
- **On Tour / Live Events** (`33069`, `79525`, `46334`): a card "On tour" with the concerts of the first artist of the song who has any, one below the other. Each has a tile of 56 px with month and day, then the city (16 px), the event and "time • venue" (14 px, subdued). The answer has no pictures. "Show all" leads to `/artist/:id/concerts` and is there only when the artist has more concerts than are shown. Look read from the code, `unconfirmed` in the running client. The official row does not change under the pointer; ours is lit, like all other rows.
- **Merch Offers**: Lists artist/track merchandise linking to external merchants.
- **About the Episode**: Displays episode title link (tooltip `showDelay: 1000 ms`, draggable, right-click Episode menu), publish date, Save/Bookmark button, and clickable description linking to `/episode/:id`.

---

## 6. Bottom Static Section: Next in Queue Card

Evidence: `33069`, `2014`, `20907`.

Hidden for anonymous users. Always pinned below dynamic cards:
- **Your DJ context**: Displays the Your DJ queue explanation card (no single next-track preview).
- **Empty queue**: Displays `"Your queue is empty"` (`bodyMediumBold`) with a small secondary button navigating to `/search`.
- **Upcoming item (`queued[0] ?? nextUp[0]`)**:
  - Header: `"Next in queue"` (`bodyMediumBold`) + small tertiary `textSubdued` **"Open queue"** button toggling the right panel to Queue.
  - Single preview row (`padding: 8px`, `tabIndex: 0`, hover background `backgroundTintedHighlight`, active background `backgroundTintedBase`, `hoverAnimationDuration: 0ms`):
    - **Double click** or **`Enter`** key (when the row itself is the focused event target): Starts playback of that item.
    - **Hover play/pause button**: Small transparent condensed play/pause overlay (`stopPropagation`, toggles playback).
    - **Right-click or `...` button**: Opens the item's queue context menu (with queue section `NextInQueue` if from `queued[0]`, else `NextUp`).

---

## 7. Unresolved Server Flags Summary

Defaults read from `52016`; live values on the running account must be read later (`running client: unconfirmed`):
- `enableRelatedVideos` (default `false`): Gates Related Music Videos card.
- `enableFullscreenMode` (default `false`): Gates Fullscreen icon button in expanded NPV Lyrics card.
- `enableImprovedCinemaModeOpenOnMusicVideoPlayback` (default `false`): Auto-opens Cinema Mode when switching to video.
- `enableNpvCreditsImpressions` (default `false`): Enables NPV credits impression tracking.
- `enableAiDisclosure` (default `false`), `enableAiCreditsAttribution` (default `false`), `enableAiPersonaBadge` (default `true`): Controls AI disclosures and badges in Credits / About the Artist.
- `embeddedAdsRefreshTimeInterval` (default `1800` seconds, range `0–86400`), `enableEmbeddedAdsCarousel` (default `false`), `enableEmbeddedAdHtmlDisplay` (default `false`), `enableEmbeddedAdHtmlVideoMonitoring` (default `false`), `enableEmbeddedNpvVisibleImpression` (default `false`), `enable_ad_feedback_milestone_1` (default `false`), `enable_ad_feedback_embedded_npv_display` (default `true`), `enable_ad_feedback_embedded_npv_carousel` (default `true`).

## Windows 1.3.14.3042 playback check

The §2 header included Queue on a manual song and Based on after autoplay took over. The §3 Canvas frame at 280 px panel width changed from 248 × 248 to 248 × 399.55 CSS px and back on click. The video itself remained 280 × 497.77 px. The frame and scrim animations ran for 1000 ms. Right-click exposed the Canvas action.

## Recorded panel requests, 29 December 2026

Module `33069` selects the track cards. The isolated client recorded `npvV2TrackSupplementalSections` with
related videos on and AI disclosure off. It returned video track addresses, artist concert listings and a
merchandise list. Names and pictures for video tracks come from metadata.

Modules `50248` and `33069` choose the Canvas from the current item's metadata or the track response.
Until an eligible Canvas is available, the online visual uses the cover. The Now Playing video call passes
the clip reference to module `18709` without a thumbnail. That player accepts a separate poster. The feed
in module `61637` passes a thumbnail URL from its data. No rule for deriving one from the video URL was
found in those modules.

The isolated client recorded a visual identity extension with a video ending in `.cnvs.mp4` and requested
a JPEG with the same stem ending in `.thmb.144x256.jpg`. That observation established a matching pair only.
The official player's display between selecting the video and receiving its first frame, including what
happens when a poster fails, is **unconfirmed**. gravify keeps the cover until a supplied poster or a
decoded frame is ready. A failed poster leaves the cover in place.

The [Canvas protobuf field definitions](https://protodoc.io/kokarare1212/librespot-python/com.spotify.canvazcache)
describe the request to `/canvaz-cache/v0/canvases` and the corresponding response. This HTTP exchange is
unconfirmed in the desktop recording. The replay test puts the recorded video reference into a test response
and checks that the reference alone generates no poster request.

Module `33069` uses a video relation to find the matching audio track and contributor information for the
audiobook author. Modules `30108` and `65175` describe the extension kinds and their fields. The relation
and author responses remain unconfirmed in the recording. Invented responses exercise both mappings.

Episodes use the chapter list and its start positions in modules `29723` and `79666`. The HTTP source for
that list remains unconfirmed. gravify currently leaves the chapter marker list empty.

## Measured panel, 29 December 2026

Read from modules `33069`, `32753`, `53187`, `66342`, `66455`, `82065`, `2366`, `21639` and their styles. Confirmed in the
captures `npv/song-canvas`, `npv/playing`, `panels/npv-top`, `panels/npv-scrolled-mid` and `panels/npv-scrolled-bottom`
at the three sizes, unless marked.

- **Pointer over the panel.** Without the pointer or keyboard focus the header shows only the context name, 16 px from the
  edge. With it the hide button comes in from the left and the name moves 28 px to the right; the menu and expand buttons
  fade in and the name ends 64 px earlier. 300 ms, ease-out. The resting state is confirmed, the movement was only read.
- **Share.** The share button next to the title is there only while the panel has the pointer or focus. It grows from
  nothing to 24 px in 300 ms. Its gap stays. Read only.
- **Hide song.** An X stands left of the add button while a recommended song plays (`npv/song-canvas`).
- **Colours.** The byline, the add button and the X are white over a Canvas and subdued elsewhere. The byline has no
  explicit badge.
- **gravify.** The header uses the theme's panel colors once it covers the Canvas. The title over a shaded artist
  photo stays white. If the listener count and the wider of the two Follow labels cannot share a line, the
  button moves to the next line. Verified in `panel_walks.rs` with a 280 pixel panel. These theme and wrapping
  choices are specific to gravify.
- **Too long.** Context name, title and byline fade out over the last 6 px of their room. The room of the title ends
  24 px before the add button (box 346 px wide from 6 px left of the text, text 334, `shell/idle`), that of the context
  name 16 px before the edge of the panel (box 254, text 242, `menus/player-bar-title` at 800x600, without the pointer).
  The byline uses the room of the title. No capture has a byline that is too long, so its end is `unconfirmed`, as is that
  of the context name with the pointer over the panel. They move under the pointer.
- **Pills.** Switch to video or audio and Chapters share one row, 32 px high, 8 px apart, 16 px under the picture. The
  first uses the over-media colours over a Canvas. Its icon is a frame with a triangle.
- **Chapters card.** The first four chapters: 64 x 36 px picture, name on at most two lines, length, save button. The list
  fades at its lower edge. "Show all (n)" stands in the heading.
- **About the episode and About the podcast.** Confirmed with one episode. The description has three lines.
- **Lyrics preview.** The lines fade between 64 and 16 px above the lower edge. "Show more" comes with the pointer over the
  card (200 ms); read only.
- **About the artist, Credits.** Read only, no capture shows them. A person appears once with all roles, artists first.
- **Next in queue.** The heading starts 21 px below the card's edge, "Open queue" ends 16 px before its right edge.
- **Corners.** 8 px here and for friends' activity. The queue and the devices have square corners.

## Buttons over Cinema, 29 December 2026

Read from module `58870` and its styles. Confirmed in the captures `fullscreen/song-artwork` and `fullscreen/song-cinema`,
unless marked.

- **Which view.** A video always shows the video. Otherwise the chosen view shows only if the item has it: lyrics if there
  are lines, the artist if there is a wide header picture (the round one does not count), the Canvas if there is one. In
  any other case the cover shows. The choice is kept. Read only.
- **Four views to choose.** Artwork, Canvas, artist picture, lyrics, 40 px apart. The chosen one has a filled icon in the
  text colour and a round dot of 4 px, whose center is 12 px below that of the button. A view that the song does not have
  is a disabled button. The four are absent for a video and for anything but a song (read only).
- **Line.** Between the views and "More options": 2 x 24 px, round ends, white with 10 % opacity. Over the artist picture
  and over a video 30 % (read only).
- **Corners.** The panel has square corners, in the window and in full screen. The cover has 16 px.
- **Names.** The last button is "Minimize Now Playing view". In full screen it is absent.
- The filled Canvas icon and the filled icon of the artist picture are `unconfirmed`, no capture shows them chosen.
