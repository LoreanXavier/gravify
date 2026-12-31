# Lyrics View Specification

Clean-room specification of the Spotify Desktop Lyrics view (full-page `/lyrics`, Cinema Mode Lyrics, and Now Playing View Lyrics card), including data endpoints, synced line timing, auto-scrolling, lyrics translation, and Sing-Along vocal removal, derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Server-controlled flags list their code defaults; their live values on the running account must be read later.

---

## 1. Routes, Formats, and Data Fetching

Evidence: `5294` (`xpui-routes-lyrics.js`), `58139`, `57716`, `33287`, `52968`, `71139`, `3279`, `59429`, `84196`, `33069`, `58870`.

### 1.1 Entry Surfaces and Formats
- **Full-page `/lyrics`**: Renders the lyrics page with `format="fullscreen"` for the currently playing item. If nothing is playing (`item` is null), renders the error state (`"Couldn't load the lyrics for this song. Try again later."`).
  - Container height is `calc(100vh - 73px)` by default. When a leaderboard ad is active, height shrinks by `90px + 2 * var(--encore-spacing-tighter-2)` (or `2 * var(--encore-spacing-base)` at viewport width `>= 1024px`).
- **Cinema Mode Lyrics**: Renders the same lyrics component with `format="cinema"` while Cinema Mode is in `NOW_PLAYING_VIEW`.
  - `format="cinema"` hides the Translation control.
  - Cinema `NOW_PLAYING_VIEW` state sets container height to `100vh` and adds `padding-block-start: 25vh` above the lyrics column.
- **Now Playing View (NPV) Lyrics Card**: Uses the shared line renderer with `format="card"`. Hidden for videos, non-track URIs, or tracks without lyrics. Supports a collapsed preview mode (`"Lyrics preview"`, static snippet, non-synced, **"Show more"** button) and an expanded card mode (`"Lyrics"`, live time-synced with unconditional auto-scroll, **"Show less"** button, plus Fullscreen and Cinema Mode buttons in the card header).

### 1.2 Two-Step Data Fetch & Prefetching
1. **Availability pre-check**:
   - Enabled only when `enableLyrics` (default `true`) is true AND the URI is a track (`spotify:track:...`).
   - Sends `GET https://spclient.wg.spotify.com/metadata/4/track/{hexTrackId}` (base62 track ID converted to 32-char hex).
   - Cached with `staleTime: 600000 ms` (10 min) and `gcTime: 1800000 ms` (30 min), keeping previous placeholder data while switching.
   - Reads boolean `body.has_lyrics`. If `false` (or non-track / flag disabled), the color-lyrics endpoint is not called and the unavailable state renders immediately.
2. **Color-lyrics request**:
   - Triggered only when `has_lyrics === true`, a track URI exists, and a cover-art URL is available (chosen with desired label `"large"` / desired size `600`, falling back to the first image URL).
   - Sends `GET https://spclient.wg.spotify.com/color-lyrics/v2/track/{base62TrackId}/image/{encodedImageUrl}` with query parameters:
     - `format=json`
     - `vocalRemoval=<true|false>` (true only when `enableSingAlong` is true AND local Sing-Along capability `isSupported` is true)
     - `clientLanguage=<value>` (omitted when `enableLyricsTranslations` is `"CONTROL"`; set to `navigator.language` for `"SYSTEM_LANGUAGE"`; set to `"all"` for `"ALL_LANGUAGES"`)
   - Cached under `["lyrics", { uri, image, vocalRemoval }]` with `staleTime: 600000 ms` and `gcTime: 1800000 ms`.
   - HTTP `404` resolves cleanly as `{ hasLyrics: false }` (unavailable state); any other error triggers the error state.
   - **Next-track prefetch**: Automatically runs the same availability + color-lyrics hook for `nextItems[0]` (`uri` and `images`) to warm the cache before track transition.

### 1.3 Response Fields Parsed
- `lyrics.syncType`: `"LINE_SYNCED"` or `"SYLLABLE_SYNCED"` sets `isTimeSynced = true`; any other value (e.g., `"UNSYNCED"`) sets `isTimeSynced = false`. Both `"LINE_SYNCED"` and `"SYLLABLE_SYNCED"` render strictly line-by-line (no per-syllable karaoke highlighting).
- `lyrics.lines[]`: Array of `{ startTimeMs, words }`.
- `lyrics.alternatives[]`: Array of `{ language: string, lines: string[] }` containing translated lyric lines indexed 1-to-1 with `lyrics.lines`.
- `lyrics.previewLines[]`: Array of `{ startTimeMs, words }` used when rendering a snippet.
- `lyrics.capStatus`: String; `"CAPPED"` triggers the monthly-limit upsell modal.
- `lyrics.provider`, `lyrics.providerDisplayName`, `lyrics.providerLyricsId`: Attribution and telemetry fields.
- `colors`: `{ text, highlightText, background }` (signed 32-bit integers converted to CSS `rgb(...)`).
- `hasVocalRemoval`: Boolean (defaults to `false`).

### 1.4 View States
- **Loading**: Centered loading spinner (`data-testid="loadingIcon"`).
- **Ad playing**: Centered `"Lyrics will show after the audio ad"`.
- **Error** (network error, offline uncached failure, or nothing playing): Centered `"Couldn't load the lyrics for this song. Try again later."`.
  With nothing playing gravify says "Nothing is playing. Start a song to see its lyrics.": nothing has failed.
- **Unavailable** (`!hasLyrics`): Randomly selects one of 4 messages:
  - `"Hmm. We don't know the lyrics for this one."`
  - `"Looks like we don't have the lyrics for this song."`
  - `"You caught us, we're still working on getting lyrics for this one."`
  - `"You'll have to guess the lyrics for this one."`
  - **Responsive message typography** (white `#fff`, centered vertically and horizontally, `20px` container padding):
    - Default (`< 1024px`): `font-size: 2rem`, `font-weight: 700`, `margin-inline: 50px`.
    - `width >= 1024px`: `font-size: 3rem`, `font-weight: 700`, `margin-inline: 100px`.
    - `width >= 1280px`: `font-size: 4.5rem`, `font-weight: 800`, `margin-inline: 150px`.
- **Unsynced lyrics** (`!isTimeSynced` and not snippet): Prepends `"These lyrics aren't synced to the song yet."` (`bodySmall`, `dir="auto"`, `margin-top: 62px`, `padding: 20px 0`, inactive color). Renders all lines statically without active highlight, click-to-seek, or provider attribution.
- **Snippet & Monthly Cap Upsell**:
  - **Snippet rendering**: Active when (`enableLyricsUpsell` is true AND `showUpsell` is true — note the lyrics mapper currently sets `showUpsell: false`) OR when `forceLyricsUpsell` is `"TRUNCATED_LYRICS"` (slices `lyrics` to the first 5 lines) or `"EMPTY_LYRICS"` (empties `lyrics`). Renders `previewLines` statically (non-clickable, no provider attribution) with a vertical fade gradient overlay (`linear-gradient(to bottom, transparent 0%, var(--lyrics-color-background) 100%)`).
  - **Capped upsell modal**: Triggered solely when `hasLyrics && capStatus === "CAPPED"` (independent of `enableLyricsUpsell`). Renders a dark backdrop overlay and centered modal with `"You've hit your lyrics limit for this month."` (`titleLarge`) and an `invertedLight` small `"Learn more"` button that opens the upgrade URL (via external session transfer or in-app route) with `?ref=lyrics` appended.

---

## 2. Dynamic Color Theming, Layout, and Typography

Evidence: `58139`, `57716`, `33287`, `8926`, `xpui-snapshot.css`.

- **Color resolution** (preferring extracted artwork `dynamicColors.higherContrast`, falling back to server `colors`, then static defaults):
  - `--lyrics-color-active`: `higherContrast.textBase` -> `colors.activeText` -> `#ffffff`.
  - `--lyrics-color-inactive`: `higherContrast.textSubdued` -> `colors.text` -> `#000000`.
  - `--lyrics-color-passed`: `higherContrast.textBase` -> `colors.activeText` at `70%` alpha -> `#000000`.
  - `--lyrics-color-background`: `higherContrast.backgroundBase` -> `colors.background` -> `#333333`. Also tints the top bar; background transitions smoothly (`background-color 0.25s ease-out`).
  - `--lyrics-color-messaging`: `higherContrast.textSubdued` -> `colors.text` -> `#ffffff`.
- **Column layout & responsive font size**:
  - Centered column: `width: min(100% - 128px, 1024px)`, `margin-top: 64px` (plus `padding-block-start: 25vh` in Cinema `NOW_PLAYING_VIEW`), `container-type: inline-size`.
  - Font: `var(--encore-title-font-stack)`, `font-weight: 700`, `text-wrap: balance`, `dir="auto"` on every line (supports RTL scripts per line).
  - Container-width font breakpoints:
    - Default (`<= 800px`): `var(--encore-text-size-larger-2)`.
    - `@container (width > 800px)`: `var(--encore-text-size-larger-3)`.
    - `@container (width > 1600px)`: `var(--encore-text-size-larger-4)`.
- **Line states & spacing**:
  - Non-empty lines have `margin-bottom: 0.6em`; when immediately followed by an empty/instrumental line (`!text`), `margin-bottom` increases to `1.4em`.
  - **Active line**: `color: var(--lyrics-color-active)` (full opacity).
  - **Passed line**: `color: var(--lyrics-color-inactive)` at `opacity: 0.5` (note: although `--lyrics-color-passed` is set on the container, passed lines visually use `--lyrics-color-inactive` at `50%` opacity).
  - **Upcoming line**: `color: var(--lyrics-color-inactive)` at `opacity: 1`.
  - **Hover state (synced passed & upcoming lines)**: `cursor: pointer`; transitions `color 0.1s ease-out, opacity 0.1s ease-out` to `color: var(--lyrics-color-active)`, `opacity: 1`, `text-decoration: underline`.
  - **Unsynced / snippet lines**: Rendered in `var(--lyrics-color-inactive)`, non-interactive.
- **Provider attribution**: `"Lyrics provided by <providerDisplayName>"` (`bodySmall`, `dir="auto"`, `color: var(--lyrics-color-inactive)`, `padding: 20px 0`, `margin-bottom: 20px`). Rendered **only** for full time-synced lyrics (omitted for unsynced and snippet views).

---

## 3. Synced Line Timing, Auto-Scroll, Sync Button, and Line Click

Evidence: `57716`, `58139`, `33287`, `8156`, `47500`, `xpui-snapshot.css`.

### 3.1 Line Intervals and Active Index Calculation
- Each lyric line from `lyrics.lines` is mapped to:
  - `start = Number(line.startTimeMs) || 0`
  - `end = nextLine?.startTimeMs ? Number(nextLine.startTimeMs) : Infinity`
  - `text = line.words`
- **Two empty spacer lines** (`{ start: 0, end: 1, text: "" }`) are prepended to the start of the array (indices `0` and `1`; real lyric lines start at index `2`).
- **Position sampling**:
  - Initialized synchronously on mount from current playback position when `playerState.item.uri === trackUri`.
  - Polled every **`500 ms`** while `playerState.item.uri === trackUri`.
  - Active index is the first entry where `positionMs >= start && positionMs < end`.
  - Edge behavior: At exact `positionMs === 0`, index `0` (first empty spacer) matches because `0 >= 0 && 0 < 1`. Between `1 ms` and the first lyric line's `startTimeMs`, no interval matches (`activeLineIndex === -1`) and all lines render in the **upcoming** state.
  - Once `activeLineIndex >= 0`, lines `0 .. activeLineIndex - 1` render as **passed**, `activeLineIndex` renders as **active**, and `activeLineIndex + 1 .. end` render as **upcoming**.

### 3.2 Auto-Scroll Algorithm
- **Manual scroll pause**: Listens to container scroll events and pauses auto-scrolling while the user is scrolling, resuming when native `scrollend` fires (or **`400 ms`** after the last scroll event when `onscrollend` is unavailable).
- **Auto-scroll zone**: Computes a vertical band inside the scroll viewport:
  - Fraction of scroll-port height: `0.8 - 0.3 * clamp((scrollPortHeight - 400) / 200, 0, 1)` (`80%` at `<= 400px` height, linearly narrowing to `50%` at `>= 600px`).
  - `zoneHeight = scrollPortHeight * fraction`.
  - `zoneTop = scrollPortTop + activeLineHeight + (scrollPortHeight - zoneHeight) / 2`.
  - `zoneBottom = min(zoneTop + zoneHeight, scrollPortTop + scrollPortHeight)`.
  - The active line is considered in-zone when `activeLineTop >= zoneTop && activeLineTop <= zoneBottom`.
- **Scroll trigger & behavior**:
  - Auto-scrolls inside `setTimeout(..., 0)` when:
    1. `format === "card"` (NPV card always auto-scrolls regardless of scroll zone or manual scroll), OR
    2. Not currently user-scrolling AND (`inZone` OR `|prevIndex - currentIndex| > 4`, such as after seeking).
  - Calls `scrollIntoView({ block: "center", inline: "center", container: "nearest" })`.
  - Uses `behavior: "smooth"` normally; switches to `"auto"` (instant jump) if the page is hidden (`document.visibilityState !== "visible"`), `prefers-reduced-motion` is enabled, the line was outside the zone, or `|prevIndex - currentIndex| > 4`.

### 3.3 Floating "Sync" Button
- Shown only in `fullscreen` and `cinema` formats (never in `card`), and only if the browser supports CSS `timeline-scope`.
- Uses CSS View Timeline (`view-timeline: --scroll-to-viewport-button-anim block` on the active line) to fade in an `invertedLight` centered bottom pill button (`"Sync"`, leading icon) whenever the active lyric line scrolls out of the viewport (`opacity: 0`, `pointer-events: none` while active line is visible).
- Clicking scrolls the active line back to `block: "center", inline: "center"` with `behavior: "smooth"` (`"auto"` when `prefers-reduced-motion` is enabled).

### 3.4 Clicking a Lyric Line
- Enabled **only** when `isTimeSynced === true`, `isSnippet === false`, AND `playerState.restrictions.canSeek === true`.
- **Window-focus guard**: On full-page and Cinema lyrics, clicks are ignored if `mousedown` occurred within **`50 ms`** of the window gaining `focus` (prevents accidental seeks when clicking to focus an inactive window).
- On valid click (`data-testid="lyrics-line"`):
  1. Smoothly centers the clicked line (`scrollIntoView({ behavior: "smooth", block: "center" })`).
  2. Seeks playback to `line.start` (in milliseconds).
  3. If playback is currently paused (or player state is unavailable), resumes playback with `featureIdentifier: "lyrics"`.
- **Middle-click / Right-click / Double-click**: Lines are `<div>` elements (not links) with only an `onClick` handler; no custom right-click menu or double-click action is attached.

### 3.5 Impression Telemetry
- Observes each line with IntersectionObserver (`threshold: 1`) while page visibility is `"visible"`.
- Fires impression once **`1500 ms`** have elapsed since track/format change AND at least **`140` non-empty characters** have been observed (or **`>= 1` character** for snippets/capped views when `enableLyricsSnippetViewEvent` is true).

---

## 4. Lyrics Translation

Evidence: `58139`, `57716`, `33287`, `52968`, `56470`, `69837`, `65260`, `43395`, `xpui-snapshot.css`.

### 4.1 Source, Request, and Data Shape
- Translations come directly from the color-lyrics endpoint (`GET .../color-lyrics/v2/track/{id}/image/{encodedImageUrl}`) when the `clientLanguage` query parameter is sent:
  - Remote config `enableLyricsTranslations` (default `"CONTROL"`):
    - `"CONTROL"`: `clientLanguage` is omitted; translation control is hidden.
    - `"SYSTEM_LANGUAGE"`: sends `clientLanguage=<navigator.language>`; shows single toggle button.
    - `"ALL_LANGUAGES"`: sends `clientLanguage=all`; shows language dropdown menu.
- Returned in `body.lyrics.alternatives` as an array of `{ language: string, lines: string[] }`.
- Each `alternative.lines[k]` corresponds to `lyrics.lines[k]`. Because 2 empty spacer lines are prepended to the rendered array, line index `t` receives `alternative.lines[t - 2]`.

### 4.2 State Persistence, Language Matching, and Fallback
- **State**: Stored in Redux (`ui.lyrics.translationLanguage`, action `SET_LYRICS_ALTERNATIVE_LANGUAGE`). Defaults to `""` (off). Persists across track changes within the session; resets on app restart.
- **Language matching**: Compares the **first 2 characters** (ISO-639-1 code) case-sensitively: `alt.language.substring(0, 2) === selectedLanguage.substring(0, 2)`.
- **Fallback when the current track lacks the chosen language**:
  - Translated sub-lines are omitted (`translationText` is `undefined`); original lyrics render unchanged.
  - The chosen language stays selected in Redux so subsequent tracks with that language automatically display translations.
  - In `ALL_LANGUAGES` mode, the pill button switches to inactive dark styling and displays `"Translation to <Language> not available"`.
  - In `SYSTEM_LANGUAGE` mode, if `data.alternatives` is empty the button hides; if other alternatives exist without matching `navigator.language`, the circular button still renders with active tint while showing original lines only.
- **Language label formatting**: Uses `Intl.DisplayNames([code], { type: "language", fallback: "none" })` to format each language in its **own endonym** with the first character uppercased in that locale (e.g., `"es"` -> `"Español"`). Rejects undetermined/private codes (`und`, `zxx`, `mul`, `mis`, `qaa`–`qtz`), falling back to the raw `language` code string.

### 4.3 Floating Switch Controls and Translated Line Layout
- **Floating bottom action bar**: Sticky at `bottom: 32px` (`padding: 0 32px`, `margin-top: -40px`), placing Translation at inline-start (`margin-inline-end: auto`) and Sing-Along at inline-end (`margin-inline-start: auto`).
  - **Hover/Focus visibility**: Starts hidden (`opacity: 0`) and fades to `opacity: 1` (`transition: opacity 0.2s`) when hovering the lyrics view or focusing any control inside the bar (`:focus-within`).
- **Control visibility**: Hidden in `format === "cinema"`, when `enableLyricsTranslations === "CONTROL"`, or when `!data.hasLyrics` or `data.alternatives.length === 0`.
- **`SYSTEM_LANGUAGE` toggle**: `32 × 32 px` circular button (`rgba(0, 0, 0, 0.25)` inactive, `rgba(0, 0, 0, 0.6)` active) with white translate icon. Clicking toggles between `navigator.language` and `""`.
- **`ALL_LANGUAGES` dropdown pill**: `32px`-tall pill (`border-radius: 24px`, `transition: background-color 0.2s ease-in-out`):
  - **Inactive / Unavailable**: Background `rgba(0, 0, 0, 0.3)` (`rgba(0, 0, 0, 0.5)` hover), white text (`bodySmallBold`, `text-transform: capitalize`), label `"Translate lyrics"` (or `"Translation to <Language> not available"`).
  - **Active (matched)**: Background `rgba(255, 255, 255, 0.9)` (`rgba(255, 255, 255, 0.7)` hover), black text and icon, label `"Translating to <Language>"`.
  - Trailing chevron rotates `0deg -> 180deg` (`0.2s ease-in-out`) while the menu is open.
  - **Inline menu (`role="menuitem"`)**: First option is `"Do not translate"` (`language: ""`), followed by each entry in `data.alternatives` in server order. Exact match (`alt.language === selectedLanguage`) displays a trailing green (`textBrightAccent`) checkmark icon.
- **Translated line layout**: Rendered as a block element directly underneath each original lyric line (`display: block`), at **`0.6em`** font size, **`font-weight: 400`** (normal weight beneath the `700` bold original), and **`opacity: 0.7`**, inheriting the line's active/passed/upcoming color and `dir="auto"`.

---

## 5. Sing-Along (Vocal Removal) Control

Evidence: `58139`, `23407`, `89565`, `xpui-snapshot.css`.

- **Visibility**: Shown at the inline-end of the floating bottom bar **only** when ALL of the following hold:
  1. `enableSingAlong` (default `false`) is true,
  2. Local Sing-Along API capability `isSupported` is true,
  3. Track lyrics response has `hasVocalRemoval === true`,
  4. Active playback device is local (`activeDevice.isLocal === true`).
- **Button appearance**: `background-color: rgba(0, 0, 0, 0.5)` (`#282828` on hover, focus, or when menu is open), `border-radius: 4px`, `padding: 12px`, `gap: 8px`.
  - When Off: displays microphone icon + `"Sing"` in `#b3b3b3`.
  - When active (`More Vocal` or `Less Vocal`): displays active level icon + label in `#eee`.
  - Trailing chevron points down when closed, up when menu is open.
- **Menu (`role="menuitemradio"`, heading `"Sing Along"`)** in exact order:
  1. **Off**: Sets status `DISABLED` and vocal volume `SING_ALONG_OFF`.
  2. **More Vocal**: Sets status `ENABLED` and vocal volume `HIGH`.
  3. **Less Vocal**: Sets status `ENABLED` and vocal volume `LOW`.
- **Auto-reset**: Automatically calls `setStatus(DISABLED)` and resets local state to `Off` whenever `currentTrackUri` changes or the Lyrics view unmounts.

---

## 6. Unresolved Server Flags Summary

Defaults read from `52016` and `43395`; live values on the running account must be read later (`running client: unconfirmed`):
- `enableLyrics` (default `true`): Master availability flag for lyrics pre-check and display.
- `enableLyricsTranslations` (default `"CONTROL"`; values: `"CONTROL"`, `"SYSTEM_LANGUAGE"`, `"ALL_LANGUAGES"`): Controls `clientLanguage` request parameter and translation UI mode.
- `enableSingAlong` (default `false`): Enables vocal removal query parameter and Sing-Along control.
- `enableLyricsUpsell` (default `false`): Enables snippet upsell gating when `showUpsell` is true.
- `forceLyricsUpsell` (default `"CONTROL"`; values: `"CONTROL"`, `"TRUNCATED_LYRICS"`, `"EMPTY_LYRICS"`): Testing override for truncated (5-line) or empty lyrics snippets.
- `enableLyricsSnippetViewEvent` (default `false`): Switches snippet impression telemetry to 1-character threshold event.

## Cinema operator check on Windows 1.3.14.3042

The §3 line click resumed a paused song. The selected line became white, the preceding line had opacity 0.5, and the upcoming line retained opacity 1 with an inactive color. A wheel event scrolled the active line out of view. The Sync button reached opacity 1 and returned scrollTop from 1904 to 204 px. A subsequent paused seek to 90 seconds moved the active line to index 22 and jumped to 1680 px with no intermediate scroll positions in the animation frame samples.

## gravify translation evidence, 29 December 2026

The unpacked desktop modules 58139 and 33287 select an alternative by its language tag. Module 57716 indexes its string lines after subtracting the two display spacers. Module 52968 selects the clientLanguage request parameter. The lab snapshot contained 16 successful color-lyrics JSON responses. All 16 had empty alternatives and translationLanguages arrays. The remaining four requests returned 404. Populated alternatives and language coverage in a running desktop session are **unconfirmed**. No recorded text was copied into fixtures.

gravify requests all languages and keeps the original array indices, including blank rows. It discards alternatives with a different line count. The full-page toggle uses the configured target, initially the Windows locale. Where Spotify supplies no matching translation, the default is an on-demand Mozilla model. Optional external services are selected explicitly in Settings. These are gravify features. Cinema and the now playing card retain their existing behavior.

## Our lyrics

The place for lyrics that gravify opens by default. The page described above stays available as a style (*Classic lyrics* in the settings).

### How Rustify does it

Its sources, read on 30 December 2026, in our own words. Every row is `code: read`, `running Rustify: unconfirmed`: that program was not started.

| Behaviour | Read in |
| --- | --- |
| Lyrics are in four places: beside the cover in the big player, in the panel on the right, on a card in the panel about the song, in the miniplayer. The same lines are drawn in all four. The button in the bar opens the panel, or changes the big player to cover with lyrics while that is open | `playback.rs`, `stage.rs`, `sidebar.rs`, `mini.rs` |
| In the big player the cover stands large beside the controls. With lyrics both become a column of about a third of the width: the cover shrinks first, the controls go below it without crossing it, and the lyrics appear at their final place only after more than half of the way. The way back reverses this at any moment. A window without room for two columns gives the place of the cover to the lyrics | `stage.rs` |
| The line that is sung stands at a fixed height, a third to a half of the way down, with sung lines above it. The list goes on by a spring when the line changes, and the line itself grows a little and lights up. Lines further away are fainter | `verse.rs` |
| Lyrics that come into sight are at their line at once. Only the next change moves | `verse.rs` |
| Three ways to light up: a front of light that runs through each word, whole words, whole lines. A word is made of the syllables of the source. Without word times the time of the line is divided by the letters | `sung.rs` |
| A word that is held for long rises letter by letter while the light passes, and settles afterwards | `sung.rs` |
| A pause of some seconds is a row of three dots that light up one after the other. A line of notes counts as a pause. The row takes no room outside of its time | `sung.rs`, `verse.rs` |
| Lines that overlap in time are one row with the second voice smaller below the first | `sung.rs` |
| Japanese gets small kana above the kanji, worked out on the PC with a dictionary. Japanese, Korean and Chinese can have a line in Latin letters below. Both can be switched off | `verse.rs`, settings |
| There is no translation | whole program |
| The wheel moves the list freely and holds the following for three seconds. A click on a line goes to its time and follows again | `verse.rs` |
| Size of the text in three steps, an offset in steps of 100 ms | settings |
| Spotify is asked first, and LRCLIB at the same time. The record with the closer times wins (word, line, none). Among several records of LRCLIB the one with the closest length wins, lines that two independent records place elsewhere are moved | `lyrics.rs`, `lyrics_timing.rs` |
| "Lyrics unavailable" with a button to try again, "Instrumental" for a record without lines | `verse.rs` |

### What the data has

The recorded snapshot has 16 answers with 883 lines. None has word times, none has the end of a line, none has a transliteration. 48 lines are empty or a note, and one pair of lines shares its start. So with the lyrics of Spotify a line lights up as a whole, and pauses are known only where such a line says so.

### Ours

**Places.** The lyrics button of the player bar and the two buttons of the card open one surface over the main view, with the player bar left where it is. The card in the panel, the miniplayer, `/lyrics` and full screen draw the same lines.

**Opening and closing.** The surface grows out of the cover in the player bar until it fills the view, whichever button was pressed. The cover leaves the bar and flies to its place on that surface, never beside it, the title and the lyrics come in beside it when there is room. The page below stays drawn until it is covered. Closing reverses that. All of it hangs on one spring, so it can turn round at any moment without a jump. The empty place in the bar has an arrow: a press brings the cover back. A press on the large cover leaves it alone in the middle. While the surface goes away it takes no clicks, they reach the page below. Between *artwork* and *lyrics* the cover glides from the middle to its column. Nothing fades to black. With *reduce motion* it is simply there. Without a cover in the bar the surface grows out of what was pressed.

**Layout.** From 620 points of width and 330 of height: the cover with title and artists in a column of a third, the lyrics in the rest. Below that a small cover with the title above the lyrics.

**Lines.**
- The line that is sung stands 40 % down. When it changes, each line runs after its place on a spring of its own, those further down a little later.
- On the card in the panel the first line stands at the top and the last one, with who provided the lyrics, at the bottom.
  In between the open card keeps the sung line 40 % down. The closed card is 216 px high and has the sung line at its top,
  so that the next one is always seen before the card fades out. At the end of the song the fade is gone.
- The size follows the width and the height of the place. The extension *Lyrics and full screen extras* makes it 70 % to 150 % of that. The closed card is higher then by the square of it, because larger lines need more rows too. Smaller lyrics leave its height alone. Lines are laid out only when they can be seen.
- The same extension keeps an offset for each song: −10 s to 10 s in steps of 0.1 s, added to the position of the player and cut at the ends of the song. Lines, words, pauses and scrolling follow that place, in the classic lyrics too. A click on a line goes to its time minus the offset, so that this line is the sung one.
- With the extension on, its mode decides whether words light up one by one: Karaoke uses the times that the lyrics have and never makes some up, Synced lights whole lines. A song without word times says so for 6 s, and again under the pointer. The choice stays. While it is off words light up wherever their times are known.
- Its options for full screen leave the view in the window alone. Left means right for Arabic and Hebrew. The lyrics go below the cover only while the view is taller than wide and the cover has at least 160 points.
- What comes with the mouse stays for 3 s after it moved, and as long as the pointer is on it or something that it opened is there. The bar keeps its place meanwhile. If it never comes, the song gets its place, and the view with only the cover shows title and artists below it. What is hidden takes no input.
- The cover stands left or right of the lines, and left, in the middle or right without them, each at the top, in the middle or at the bottom. Below the buttons and above the edge it always has its whole room. While the lyrics are below it, it stays in the middle.
- A picture behind the lines is cut, blurred and measured on a thread of its own, the last one stays until then. It is drawn at most as bright as white text needs it on its brightest point (4.5 : 1). A color of its own is darkened in the same way. The artist mode, Canvas and videos keep their own ground.
- A line without word times lights up as a whole. With word times the light runs from left to right, or from right to left, through each syllable until the next one begins. If neither its end nor a next syllable is known, it lights up at once. Nothing is estimated from the number of letters.
- A syllable whose end is known and that lasts at least 0.8 s is held: its letters rise one after the other and settle.
- Lines that begin together, or overlap by at least 150 ms by their known ends, are voices of one part. The others are smaller below the first.
- The wheel and the scroll bar move the lines. They stay there for 4 s after the last movement, or for as long as the bar is held, then go back with the song. *Sync* goes back at once and appears while the sung line is out of sight.
- A click on a line goes to its time, and starts a paused song. The first press that brings the window to the front does not.
- A right click copies the line or the verse. A verse ends at a pause or an empty line.
- Translations stand below their line, transliterations of the source too if *Lyrics in Latin letters* is switched on.
- Without times nothing is lit and nothing follows, and a note says so.
- Lyrics from right to left are drawn in solid ink, mixed with the colour behind them. The letters of Arabic overlap where they join, and ink that lets the ground through is brighter there.

**Our touch.**
1. *The quiet line.* A pause is a thin line that fills until the singing goes on. It keeps its room all the time, so nothing jumps when it comes and goes. It appears where the source marks a pause, before the first line if that begins after 3 s, and after a line whose end is known when 4 s follow.
2. *The room breathes.* The background has the colours of the cover. Slow light in it moves faster and shines a little more in loud parts. The level is measured in our own player, nothing is asked for. It is compared with the loudest of the last 20 s or so, so the volume does not matter. While another device plays, while paused and with *reduce motion* it stands still and draws nothing.

**Second source.** Off by default: *Word by word* in the settings asks LRCLIB (`https://lrclib.net`) with title, first artist, album and length of the song that plays and of the next one, whose lyrics are fetched ahead. When Spotify has word times already, or could not be reached, it is not asked. Its documentation, read on 30 December 2026, says the API "is openly accessible to all users and applications", needs no key and wants clients to say who they are; `Retry-After` must be obeyed. It says nothing about rights in the lyrics or about commercial use: `unconfirmed`. Word times are in `lyricsfile`, a YAML format whose draft specification is CC0. Its names (`lines`, `words`, `text`, `start_ms`, `end_ms`) are from that draft. No real answer has been read yet: `unconfirmed`. The record is used when
- its length is within 2 s, and
- it has more precise times than the lyrics of Spotify, and
- if Spotify has lines with times, at least half of them are in the record too, at most 1.5 s apart.

Otherwise the lyrics of Spotify stay. The name of the source stands below the last line.

**A chosen source.** With *Lyrics and full screen extras* on, *Word by word* rests and the user chooses who is asked besides Spotify. Lyrics of that one then come before those of Spotify, even if their times are no better, also when Spotify could not be reached. The lyrics of another song are worse than none, so each has to name the same recording:

| Source | Receives | Accepted when | Has |
| --- | --- | --- | --- |
| LRCLIB | title, first artist, album, length | as above, without the rule about better times | lines, words |
| lrc.red (`/s/<ISRC>.lyricsfile.yaml`) | the ISRC. gravify asks Spotify for it, only for this source. `X-Client-ID` and `User-Agent` name gravify | the length in the file is within 2 s | lines, words |
| NetEase (`music.163.com/api/search/get`, `/api/song/lyric`) | title and first artist, then the number of the song found | same title and an artist in common, length within 2 s, half of the lines where Spotify has them | lines, words (`yrc`), Chinese translations, which the button for translations uses |
| Genius (`genius.com/api/search/song`, then the page) | title and first artist, then the address of the page found | same title and an artist in common. It does not say how long a song is | plain lines |

Titles are compared without additions such as "(feat. …)" and "- Remastered", and without signs. "Live" and "Remix" count. Credits between the lines of NetEase and headings such as "[Chorus]" of Genius are left out. Each answer has 8 s and at most 1 MiB (a page of Genius 4 MiB), nothing is followed to another address, there are no cookies, and `Retry-After` counts for each source alone. Whatever fails leaves the lyrics of Spotify. All four answered without a key on 1 January 2027. NetEase and Genius have no documentation for these addresses, so they can stop at any time.

Without lyrics from the chosen source the view says that these are from Spotify. While another source than Spotify is chosen, the name of whoever gave the lyrics is in the corner. In full screen it comes and goes with the player bar.

**Not built.** Kana above kanji (needs a dictionary of some 10 MiB), estimated word times, moving lines by a vote of several records.
