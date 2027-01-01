# Library Sidebar (`Your Library`)

Behavior specification for the left sidebar library panel (`#Desktop_LeftSidebar_Id`) in Spotify Desktop `1.3.14.3042`.

- Evidence basis: `xpui-routes-your-library-x.css`, modules `7773`, `25798`, `67324`, `44246`, `27465`, `66144`, `58870`, `52016`.
- Verification status: `code: verified`, `running client: confirmed` (rows 27–38 of the checklist, except folders, typeahead under `enableYLXTypeaheadSearch=false`, and playback triggers; live flags in `docs/spec/live-flags.md`).

---

## 1. Layout Modes and View Variants

Evidence: `xpui-routes-your-library-x.css`, modules `7773`, `44246`, `67324`, `27465`.

### 1.1 Sidebar States
- **Collapsed (`72px`)**: renders a cover-only vertical list (`64px` row height) with **`0 ms`** delay right-placed hover tooltips showing title, subtitle/metadata, and playing indicator. Hides filter chips, search bar, sort/view picker, and expand/fullscreen controls; shows only the Collapse/Open toggle and icon-only Create (`+`) button.
- **Default (`280px .. 420px`)**: single-column list or grid below header, filter chips, and search/sort toolbar.
- **Expanded (`584px .. max`, requires window `>= 1024px`)** / **Fullscreen (`LIBRARY` cinema when `enableFullscreenLibrary` is on)**:
  - Moves the search and sort/view toolbar inline onto the right side of the filter-chips row.
  - In List views, switches to a **3-column grid** with sticky header (`Title`, `Date Added`, `Played`, formatted as relative dates in UTC).

### 1.2 Four View-As Modes
Persisted in user view state:
1. **Compact List (`LIST_COMPACT`)**: **`32px`** row height (`24px` inner grid row), no cover thumbnail; shows title `•` type (or album artist when filtered by `Albums`), leading pin icon if pinned, trailing folder toggle / playing icon / download / pre-release / lock icon.
2. **Default List (`LIST_DEFAULT`)**: **`64px`** row height (`48px` inner grid row), `48×48px` cover art (circular for Artists and Authors), two-line title + metadata row, trailing folder toggle or green speaker playing indicator.
3. **Compact Grid (`GRID_COMPACT`)**: cover-only card grid with **`0 ms`** delay right-placed tooltip showing title, subtitle, and playing indicator.
4. **Default Grid (`GRID_DEFAULT`)**: cover + title + metadata card grid (`estimatedItemMaxHeight: 250`).

- **Album release type (`7773`)**: Albums display their release type (`Album`, `Single`, `EP`, `Compilation`) as the type prefix. When the `Albums` filter chip is active, regular `Album` items hide the `"Album"` prefix, while `Single`, `EP`, and `Compilation` keep their release-type prefix in Default List, Default Grid, and Collapsed/Compact Grid tooltips (`!isCompact`); in Compact List under `Albums`, all release types hide the prefix so the artist name is shown. gravify reads `type`/`albumType` when `libraryV3` supplies it and asks for the others on the side (`65175`; album string values `unconfirmed` live).

Notes:
- In Collapsed mode, row height is always `64px` regardless of selected view mode.
- In Collapsed and Grid modes, nested folder children (`folderDepth > 0`) are filtered out.
- In List views, inline-expanded folder children indent by `min(folderDepth, 5) * 16px` (`xpui-routes-your-library-x.css`).

---

## 2. Header Controls

Evidence: `xpui-routes-your-library-x.css`, modules `7773`, `66144`, `52016`.

Standard header icon buttons use the shared **`200 ms`** hover-or-focus tooltip (`66144`).

- **Download Progress Bar**: shown above the header row (hidden when collapsed) whenever global offline sync is active, showing title, `"current / total"` counter, and progress bar.
- **Collapse / Open Your Library button**:
  - Hidden when anonymous (`!canCollapse`) or in Fullscreen Library.
  - Tooltip & `aria-label`: `"Open Your Library"` when collapsed (tooltip placed `"right"`), `"Collapse Your Library"` when open. When open, the collapse icon slides into view while the pointer is over the sidebar or something in it shows the keyboard focus, which includes a clicked text field (`translate(-24px)` LTR, `translate(24px)` RTL).
  - Click toggles between `COLLAPSED` and the last uncollapsed state (`DEFAULT` or `EXPANDED`); if in Fullscreen, exits Cinema to `CLOSED` and switches to `DEFAULT`.
- **Folder Navigation Header (when inside an opened folder)**:
  - **Back button**: tooltip & `aria-label` `"Back"`; clicking pops back to the parent folder and clears text filter. Also a drag target: dropping a playlist/folder moves it before the parent folder in rootlist; long drag-over automatically pops back to the parent folder.
  - **Folder Title (hidden when collapsed)**: click opens the **Rename Folder** dialog; right-click opens the folder context menu; hover tooltip uses a **`1000 ms`** show delay.
  - **Folder More (`...`) button (hidden when collapsed)**: opens the folder context menu (`aria-haspopup="menu"`).
- **Create button**:
  - Displays `+ Create` pill when sidebar header width `>= 300px` and not collapsed; switches to icon-only `+` when collapsed or width `< 300px`.
  - Tooltip placed `"right"` when collapsed.
  - Click opens the Create menu:
    1. **Playlist** (`global-create-playlist`): creates a new playlist at start of rootlist (or inside the opened folder).
    2. **Mixed Playlist** (conditional on edit capability and mix-playlist flag).
    3. **Prompted Playlist** (conditional on eligibility flags).
    4. **Blend** (`global-create-blend`, conditional, with trailing divider): navigates to `/blend/invitation`.
    5. **Folder** (`global-create-folder`): creates a folder with default name at start / inside opened folder.
    6. **Jam** (`global-create-jam`, conditional): starts a Jam session.
    7. **Library Customization / Import** (conditional).
  - **Drag-and-drop onto Create button**: declared allowed MIME types are `TRACKS`, `EPISODES`, `ALBUMS`, `PLAYLISTS_V2`, and `AUDIOBOOKS` -> creates a new playlist at the top of the library containing the dropped items.
- **Expand / Show Less button**:
  - Shown when `(isDefault && canExpand) || isExpanded`.
  - Tooltip: `"Show more"` / `"Show less"`; `aria-label`: `"Enlarge Your Library"` / `"Reduce Your Library"`. Toggles `DEFAULT` <-> `EXPANDED`.
- **Fullscreen Library toggle**:
  - Shown only when `enableFullscreenLibrary` is true (live value: `true`), not collapsed, and library is non-empty. Live `aria-label`: `"Expand Your Library"` / `"Minimize Your Library"`. Toggles Cinema `LIBRARY` <-> `CLOSED` (with sidebar state `DEFAULT`, marking `#main-view` `inert`).

---

## 3. Filters, Tag Picker, Search, and Sort/View Toolbar

Evidence: `xpui-routes-your-library-x.css`, modules `7773`, `52016`.

### 3.1 Filter Chips
- Horizontal scrollable listbox (drag-to-scroll enabled) showing content-type pills (`Playlists`, `Artists`, `Albums`, `Podcasts & Shows`, `Audiobooks`, `Events`, `Downloaded`, plus sub-filters such as `By you` / `By Spotify` once a primary filter is active).
- Persisted per folder under `"ylx-active-filter-ids"`. Opening a folder inherits the parent's active filters.
- Clicking an active chip removes it (and deeper sub-filters after it); clicking the leading **Clear (`×`)** pill resets all filters and moves focus to the next chip if Clear was focused.
- Maximum active filters before hiding remaining chips: `ylxMaxSelectedFilters` (default `2`, range `1..4`) when `enableYlxExtendedFilters` is enabled; hard-coded to **`2`** otherwise.
- **Offline auto-filter**: when the client goes offline, automatically enables `"downloaded"` (if available and below the active-filter cap) and persists `"ylx-auto-enabled-downloaded-filter-state"`; when returning online, removes it automatically if the user has not manually changed filters.
- **Empty filter auto-clear**: if a filter returns 0 items (and is not a concept tag filter under `enableYlxExtendedFilters` and no text filter is active), automatically pops the last filter.
- **Long drag-over on any filter chip or Clear chip**: activates or clears that filter automatically during a drag so items can be dropped into filtered destinations without releasing the pointer.
- **Tag Filter Picker & Editor**:
  - Shown only when `enableYourLibraryTagFilters` is true AND feature override `"your-library-tags" === "1"`, not inside a folder, no filter currently selected, and `>= 2` tag filters exist.
  - Opens a focus-trapped popover (`role="dialog"`, `bottom-start`) with instant search (`debounce: 0ms`); `Escape` closes and returns focus to trigger; selecting a tag moves focus to `"YOUR_LIBRARY_TAG_FILTERS"`.
  - **Edit Filters modal**: supports drag-to-reorder and removing concept filters; empty search renders `role="status"`, save failure renders `role="alert"`. Overlay-click dismissal is disabled when unsaved changes exist or while saving (`aria-busy`); `Escape` closes unless saving or actively virtual-dragging.

### 3.2 In-Library Search
- Expandable search input (`alwaysExpanded` in Fullscreen at container width `>= 800px`), placeholder adapts to active primary filter (`"Search in Playlists"`, `"Search in Albums"`, etc.).
- Debounce is `0ms` when real-time text filtering capability is enabled.
- `Escape` in the field clears its text and leaves it open. With no text it closes the field and gives the focus back
  to the search button (`91358`). Anywhere else inside the library container it clears the text.
- The field also closes when it loses the focus without text (`91358`).
- The search button looks hovered while it has the focus (`91358` style sheet). No ring and no tooltip appear when
  `Escape` gave it the focus (captures `library/compact`, `library/grid-small`, `library/grid-large`). The same holds
  for the order button after its menu was closed (`library/list`), which does not light up.
- **Custom order.** For `libraryV3` its name is `Custom Order`, as the server lists it in `availableSortOrders` with the
  filter Playlists. Another name gives `LibraryInvalidSortOrderIdError` and no items (seen live). The same with
  "By you" as a second filter. `unconfirmed`: that it is also taken inside a folder.
- **Back in the collapsed sidebar** (module `7773`): inside a folder a "back" button of 32 px stands between the library
  button and "Create", and everything below is 40 px lower (measured in a recording of the official client).
- Collapsing the sidebar while a search returns 0 results clears the search text automatically.
- **Typeahead Jump**: when `enableYLXTypeaheadSearch` (default `false`) and `canFetchAllItems` are enabled, typing alphanumeric characters directly while focus is in the sidebar (outside inputs/textareas) highlights and scrolls to the first matching cached item (up to `50,000` cached items), focuses its button, and displays a floating query indicator; buffer clears after **`1000 ms`** of inactivity (`Backspace` deletes the last character).

### 3.3 Sort & View-As Picker
- Trigger button (`role="combobox"`, `aria-controls="sort-and-view-picker"`, `placement="bottom-end"`): displays current sort label + active view icon. Clicking or pressing `ArrowDown` opens the menu.
- **Sort By (`role="menuitemradio"`, `autoClose={false}`)**:
  - Persisted per primary filter under `"ylx-sort-order-and-direction-by-filter-id"`.
  - When reverse-sort capability is enabled, clicking an already-selected non-Custom sort toggles `"forward"` <-> `"reverse"` (updating the arrow icon). Custom sort always has `sortDirection: null`.
- **View As (`role="menuitemradio"`, `autoClose={false}`)**: 4 icon options (Compact List, Default List, Compact Grid, Default Grid) with a sliding selection indicator.
- Menu stays open after picking a sort or view choice so both can be adjusted in one pass.

---

## 4. Library Item Interactions

Evidence: `xpui-routes-your-library-x.css`, modules `7773`, `52016`.

### 4.1 Click, Double-Click, Context Menu, and Keyboard
- **Single click**:
  - Normal items: scrolls row into view (`block: "nearest"`) and navigates to item route (`preventMoveFocus: true`, using history `replace` if already on the same pathname).
  - Folders: opens folder view (in Default/Expanded List view, clicking the trailing expand chevron toggles inline tree expansion persisted in `"ylx-expanded-folders"` without opening folder view; double-clicking the chevron stops propagation).
  - Items with `playInsteadOfNavigating = true`: debounced **`300 ms`** click starts playback if not already playing.
  - **Multi-select (when `enableYlxMultiSelect` is true, non-folders only)**: `Shift+Click` (range) and `Ctrl/Cmd+Click` (toggle) update selection without navigating; right-clicking any selected item when `> 1` selected opens the multi-select context menu (`Remove from Your Library`, plus `Move to folder` when all selected items are playlists).
- **Double-click**:
  - Immediately starts playback on any playable item (Playlist, Album, Artist, Show, Liked Songs, Your Episodes, Local Files, non-empty Folder when `enableFolderPlayback` is on, Audiobook when `enableAudiobookCardPlayButton` is on — opening the consumption-cap modal instead if capped).
  - No-op on Authors, Concerts, Venues, Concert Campaigns, or empty/unplayable folders.
- **Cover hover play button**:
  - Clicking toggles Play / Pause / Resume on that entity without navigating.
- **Keyboard on focused row/card** (key repeats and text-input focus ignored):
  - `Enter`: activates primary click (navigate / open folder).
  - `Shift + Enter`: prevents default and toggles playback on the focused item.
  - `Delete` or `Backspace`: opens the delete / remove-from-library confirmation dialog for removable items (Playlists, Albums, Artists, Audiobooks, Authors, Folders).
- **Right-click**:
  - On an item: opens entity-specific context menu (or multi-select menu when multiple items are selected).
  - On empty sidebar background: opens a minimal menu with `Create playlist` and `Create folder`.

### 4.2 Drag-and-Drop and Reordering
- **Reordering & Pinning**:
  - Allowed on `BEFORE` / `AFTER` drop zones when target item is **pinned** (accepts Albums, Artists, Authors, Playlists, Shows, Folders, Pseudo-playlists -> auto-adds to library if absent and pins at target position) OR when `canReorder` is true (Custom sort; accepts Playlists and Folders).
  - Dropping a **pinned** playlist or folder onto an **unpinned** target opens an **Unpin Confirmation Dialog** before unpinning and moving. Reordering multiple pinned items, mixing playlists with folders, or dropping multiple folders at once is rejected.
- **Dropping ON items**:
  - **Playlist**: adds dropped tracks, local tracks, episodes, or albums to the playlist; pulses cover for **`500 ms`**.
  - **Folder**: dropping playlists/folders moves them into the folder (with unpin confirmation if pinned); dropping tracks/local tracks/episodes or an album creates a new playlist inside the folder; **long drag-over** expands the folder inline (list view) or enters it (grid view).
  - **Liked Songs**: dropping tracks/local tracks adds them and pulses for **`500 ms`**.
  - **Your Episodes**: dropping episodes adds them and pulses for **`500 ms`**.
  - **Other items (hovering drag)**: long drag-over navigates to the hovered item; hovering a drag over the **collapsed** sidebar expands it to `DEFAULT`. Ours: in the collapsed sidebar that comes first, also over a row. What the row does follows when the drag stays over one in the wide sidebar.
- **Dropping ON sidebar background**:
  - Outside a folder: tracks/local tracks create a new playlist; albums, artists, authors, episodes, shows, and audiobooks are saved/followed into library; playlists are added or moved to top; folders move to top.
  - Inside an opened folder: behaves identically to dropping on that folder.

### 4.3 Alphabet / Date Scrollbar Group Indicator
- While scrolling the library list or grid, updates `data-group-by` on the vertical overlay scrollbar handle with the top visible unpinned item's group label (alphabetical letter, or `"MMM YYYY"` formatted from `D:YYYYMMDD` date group keys).
- Rendered as a floating badge (`#282828` background, `#ffffff` text, `4px` radius, `4px 8px` padding, `20px` from `inline-end`) while the vertical scrollbar is actively dragged (`:active`).

---

## 5. Keyboard Shortcuts Registered by Your Library

Evidence: module `7773`.

- `TOGGLE_LEFT_SIDEBAR` (swaps to `TOGGLE_NPV_SIDEBAR` in RTL): toggles Collapsed <-> Open.
- `GO_TO_LIBRARY`: clears active filters and opens sidebar if collapsed.
- `FOCUS_YLX_TEXT_FILTER`: clears active filters, opens sidebar if collapsed (focusing on the next animation frame), and focuses the library search input.
- Category filter shortcuts (`GO_TO_PLAYLISTS`, `GO_TO_PODCASTS`, `GO_TO_ARTISTS`, `GO_TO_ALBUMS`, `GO_TO_AUDIOBOOKS`, `GO_TO_AUTHORS`, `GO_TO_EVENTS`): selects that primary filter and opens sidebar if collapsed.

---

## 6. Empty, Loading, Error, Offline, DSA, Reduced Motion, and RTL States

Evidence: `xpui-routes-your-library-x.css`, module `7773`.

- **Unauthenticated / Anonymous**: displays empty-state cards (*Create your first playlist* and *Find podcasts to follow*) and `left-sidebar-footer` (legal links delayed **`1100 ms`** on mount + language selector).
- **Loading**: renders virtualized placeholder rows (`64px` or `32px`) or grid skeleton cards. Placeholder SVGs mirror horizontally under `[dir=rtl]`.
- **Error / Offline**: if library fetch fails while collapsed, automatically opens the sidebar to `DEFAULT` and renders a retry state. Invalid folder URI resets to root; invalid sort resets to default; invalid filter resets filters.
- **DSA Notice**: when open, renders an inline message with an interactive link; when collapsed, shows an icon with a **`0 ms`** right-placed tooltip.
- **Library Import Promo**: shown when `/eligible` returns true, max 2 sessions (`>= 24 hours` / `86,400,000 ms` apart, recorded on `pagehide`), permanently hidden when dismissed (`localStorage["libImpDisplayState"]`).
- **Live cache invalidation**: virtualized in `50`-item pages (caching up to `50,000` items when `canFetchAllItems` is true), refresh throttled every **`200 ms`** (`leading: true`, `trailing: true`, `maxWait: 1000 ms`) on collection updates, pin updates, rootlist changes, prerelease changes, and recent-play updates (when sorted by Recents).
- **Reduced motion & RTL**: filter-chip ring animation is enabled only under `prefers-reduced-motion: no-preference`. Under `[dir=rtl]`, collapse button slide direction, skeleton placeholders, and sidebar toggle shortcuts mirror.

---

## 7. Feature Flags Affecting Library Sidebar

All defaults below come from module `52016`. **The live values for the running account must be read later (`unconfirmed`).**

| Flag name | Module | Client default | Effect |
| --- | --- | --- | --- |
| `enableYourLibraryTagFilters` | `52016` | `false` | Enables tag-filter picker button (requires override `your-library-tags=1`) |
| `enableYlxExtendedFilters` | `52016` | `false` | Enables extended/concept filters, updated labels, and tag sort choices |
| `ylxMaxSelectedFilters` | `52016` | `2` (`1..4`) | Max simultaneous active filters (applied when `enableYlxExtendedFilters` is true) |
| `enableYlxCustomFilterOrder` | `52016` | `false` | Uses custom filter order and Edit Filters modal |
| `enableYLXPrereleaseAlbums` | `52016` | `false` | Includes pre-release albums in library list/grid |
| `enableYLXTypeaheadSearch` | `52016` | `false` | Enables direct key-typing jump-to-item with `1000 ms` buffer |
| `enableYLXAddEventsCTA` | `52016` | `false` | Shows "Add events & venues" row at bottom of Events filter |
| `enableYlxMultiSelect` | `52016` | `false` | Enables Shift/Ctrl multi-select on non-folder library items |
| `enableFolderPlayback` | `52016` | `true` | Enables Play/Pause hover button, double-click play, and menu play on non-empty folders |
| `enableAudiobookCardPlayButton` | `52016` | `false` | Enables play button and double-click playback on audiobook items |
| `enableFullscreenLibrary` | `52016` | `false` | Shows Fullscreen Library expand/minimize button in header |

## Playback check on Windows 1.3.14.3042

In the §4.1 playlist list, a CDP double-click on the body navigated and started that context. Clicking Play on a second cover changed context without changing the route. A Pause action on that same row was not verified after the change.

## Windows 1.3.14.3042 drag feedback

Synthetic dragenter and dragover from an album track were accepted over both a library playlist and Create. During the drag, Create had a 2 px inset shadow in rgb(30, 215, 96) on a pill background of rgb(31, 31, 31). The playlist cover had a 50% black overlay. Dragleave and dragend ended the test without a drop. The post-drop pulse remains unconfirmed.

## Create menu and sidebar walks on Windows 1.3.14.3042

The four base actions in module 7773 are Playlist, Blend, Folder and Jam. gravify leaves out Blend, see [Blend](blend.md).
The conditional Mixed Playlist row in §4 is present in the operator's
create-menu-open captures at 800×600, 1440×900 and 1920×1080. Each has
five menu items, with the second row 64 px tall and a 34×16 px badge.
The menu is 350×361 px. A four-action menu without mixing is unconfirmed
in these captures. Its expected height is 297 px after removing that row.

gravify's L4 walk covers both capability states. The HTTP adapter does
not support creating mixed playlists, so the host defaults to three entries.
L15 checks that Escape stays with the focused surface. L46 checks album
drops on the queue button, the current queue row and an editable playlist
(modules 7773 and 66713, actual account drops unconfirmed). L50 checks
the two Liked Songs entries from module 1655 and the absence of a Local
Files menu. gravify has no Download, because it downloads nothing for offline use.

## Measurements on Windows 1.3.14.3042

Read from modules `7773` and `42369` and the style sheet `xpui-routes-your-library-x.css`. Confirmed in the
running client by the captures `library/*` at 800×600, 1440×900 and 1920×1080, unless a line says otherwise.

### The row with the search and the order

- Beside a page it is the first thing inside the scroll area, so it scrolls away with the items. The captures
  report 4210 px of content for 4160 px of rows and 7666 for 7616, and the scrollbar begins right below the chips.
- Collapsed it is absent. In the full library it stands in the header and stays.
- While the list is scrolled, the header casts a shadow of `0 6px 10px rgba(0,0,0,.6)` on it. The full library in a
  list view has none, because its column header stays there. The shadow is `unconfirmed` in the running client: no
  capture is scrolled.
- Each folder and the list around it keep their own scroll position (`7773`, `unconfirmed` in the running client).

### Second line of an item

- The kind is written when it differs from the kind of the chosen filter: `Playlist • Mira` without a filter,
  `Mira` below the Playlists chip. The kind of an album (Album, Single, EP) is always written.
- A folder says only its count (`2 playlists`). Your Episodes says `Saved & downloaded episodes`, in gravify `Saved episodes`.
- Compact list: the name is 16 px, then a dot and the kind in 14 px, all on one line.

### Create menu

- Surface `#282828`, radius 8, shadows of a context menu. The divider keeps 12 px to both sides. The signs stand in
  circles of 48 px filled with `rgba(255,255,255,.1)`.
- Opened by the pointer no entry is chosen. The keyboard chooses the first one.
- The plus of the button turns into a cross within 200 ms and back.
- Mixed Playlist carries a green badge `Beta` with black text, 34×16 px.
- Under the pointer a sign turns green, grows to 1.05 of its size and turns by 5° clockwise, all within 200 ms (`42369`
  and its style sheet, `unconfirmed` in the running client). The sign of Blend is made of two circles of its own
  (`56828` passes it on without the class of the others): it only changes its colors.

### Order and view menu

- 216 px wide, radius 8. The dividing line keeps 16 px to both sides. The trigger keeps its color while the menu is
  open.
- Behind the chosen order stands a thin arrow of 16 px: up for `forward`, down for `reverse`, a check for the custom
  order, which has no direction.
- The four views have signs of 16 px. The chosen one is green on a 48×32 px ground of `rgba(255,255,255,.1)` with
  radius 4.

### Chips, covers and the full library

- Where the chips continue, 120 px fade into the ground of the sidebar below the arrow.
- Covers in both grids have a shadow of `0 8px 24px rgba(0,0,0,.5)`.
- With the right panel closed, the full library leaves 56 px free at the right: a strip of 40 px of the panel and a
  gap of 8 px on both sides. That is 1384 px at a window of 1440.
