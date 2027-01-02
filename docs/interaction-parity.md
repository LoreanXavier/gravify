# Interaction parity

What every control does in the official Windows client (`1.3.14.3042`) and in gravify. The official side comes from
`docs/spec` and the bundle modules named there, the gravify side from reading `crates/gravify-ui`,
`crates/gravify-state` and `crates/gravify-app`.

## How to read it

- **Code** names the module or route chunk the behavior was read from. `✓` after it means the behavior was also seen in
  the running client. Without `✓` it is read from code only.
- **Status**
  - `matches (walk: <test>)`: same result, and that test in `crates/gravify-lab` checks it, or the main part
    of it when the row lists several inputs. Rows B7 and WN name tests of
    `crates/gravify-app` and `vendor/rust-glass`: they send what Windows would send and check what comes of it.
  - `matches (walk: to write)`: same result by reading both sides. No test covers it yet.
  - `differs: <how>`: gravify does something else.
  - `missing`: gravify has no such control or input.
  - `official side unconfirmed`: code and spec do not settle what the official client does. The number in brackets is the
    entry in [To operate](#to-operate).
- Several inputs share a row when they lead to the same result.
- "Local" is a local file, "chapter" an audiobook chapter, "own" a playlist the user may edit.
- The live switches in `docs/spec/live-flags.md` decide which branch is listed. Controls behind a switch that is off are
  left out.

Three facts apply to many rows and are not repeated in each:

- **Rows T, PL, A, AR and G8** were compared again with the modules on 2026-12-29.
- **Empty pages.** Every address of the program draws its page. Not there: a venue (`/venue/:id`) and the gallery behind
  "See all" on `/concerts`.
- **Window requests.** `crates/gravify-app/src/frame.rs` and `crates/gravify-app/src/windows/` now handle caption
  buttons, window dragging, the system menu, the miniplayer, desktop commands and Windows shell integration.

## Count

| Surface | Matches, walk | Matches, walk to write | Differs | Missing | Official side unconfirmed |
| --- | --- | --- | --- | --- | --- |
| Navigation bar | 30 | 0 | 1 | 0 | 0 |
| Search field and suggestions | 28 | 0 | 0 | 0 | 0 |
| History, focus and scrolling | 6 | 3 | 1 | 0 | 0 |
| Panel borders | 7 | 0 | 0 | 0 | 0 |
| Library | 35 | 14 | 2 | 1 | 0 |
| Player bar | 62 | 0 | 1 | 0 | 2 |
| Now Playing View | 37 | 0 | 2 | 0 | 3 |
| Queue and Recently played | 28 | 0 | 0 | 0 | 3 |
| Devices | 13 | 0 | 0 | 0 | 0 |
| Listening activity | 10 | 0 | 0 | 0 | 1 |
| Jam | 2 | 0 | 4 | 0 | 0 |
| Track rows | 36 | 7 | 2 | 0 | 2 |
| Playlist and Liked Songs | 38 | 0 | 2 | 1 | 0 |
| Album | 16 | 0 | 1 | 1 | 0 |
| Artist | 25 | 0 | 1 | 0 | 1 |
| Address of a song | 3 | 0 | 0 | 0 | 0 |
| Show, episode, audiobook, author | 25 | 0 | 2 | 0 | 0 |
| Home and cards | 21 | 0 | 2 | 0 | 0 |
| Search page | 9 | 0 | 0 | 0 | 0 |
| Profile | 11 | 0 | 0 | 0 | 0 |
| Lyrics and Cinema | 12 | 0 | 0 | 0 | 1 |
| What's New and Your Updates | 7 | 0 | 0 | 0 | 0 |
| Settings | 13 | 0 | 0 | 0 | 0 |
| Context menus | 22 | 0 | 6 | 0 | 0 |
| Windows inside the program | 16 | 0 | 0 | 0 | 0 |
| Messages and tooltips | 6 | 0 | 0 | 0 | 0 |
| Keyboard shortcuts | 21 | 0 | 0 | 0 | 0 |
| Middle button scrolling | 6 | 0 | 0 | 0 | 2 |
| Window, tray and taskbar | 9 | 1 | 2 | 0 | 1 |
| Sign-in | 0 | 0 | 2 | 0 | 0 |
| **All 629 rows** | 554 | 25 | 31 | 3 | 16 |

## Navigation bar

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| N1 Skip link | page just loaded | Tab, Enter | `58870` | First in the Tab order, moves focus to the page | Same | matches (walk: `n1_skip_link_is_first_and_focus_moves_into_main`) |
| N2 Back | history behind | click | `66144` ✓ | Previous page (scroll position: H3) | Same | matches (walk: `navigation_and_window_requests`) |
| N3 Forward | history ahead | click | `66144` ✓ | Next page (scroll position: H3) | Same | matches (walk: `navigation_and_window_requests`) |
| N4 Back, Forward | at the end of the history | click | `66144` ✓ | Disabled | Disabled | matches (walk: `nav_search_and_history_controls_walk`) |
| N5 Back, Forward | any | hover, keyboard focus | `66144` ✓ | "Go back", "Go forward" after 200 ms, below the button | Same delay. Placed above and flips below at the window edge | matches (walk: `n5_n10_the_tip_of_a_button_waits_and_home_is_filled_on_home`, `back_and_forward_show_a_tip_below_on_hover_and_keyboard_focus`) |
| N6 Mouse buttons 4 and 5 | anywhere | press | `58870` ✓ | Back and forward | Same | matches (walk: `n6_mouse_history_buttons_on_the_player_bar`) |
| N7 Home | another page | click | `58870` ✓ | Goes to `/` | Same | matches (walk: `navigation_and_window_requests`) |
| N8 Home | on Home, scrolled | click | `58870` ✓ | Scrolls smoothly to the top | Same | matches (walk: `n8_clicking_home_again_animates_to_the_top`) |
| N9 Home | on Home, Cinema open | click | `58870` | Closes Cinema | Same | matches (walk: `cinema_escape_and_navigation_close_walk`) |
| N10 Home icon | on Home | none | `58870` ✓ | Filled | Filled | matches (walk: `n5_n10_the_tip_of_a_button_waits_and_home_is_filled_on_home`) |
| N11 What's New | online | click | `58870`, `8164` ✓ | Opens `/content-feed`, clears the dot | Same address, clears the dot | matches (walk: `navigation_and_window_requests`) |
| N12 What's New | feed open | click | `58870` ✓ | Goes back, or to `/` when there is nothing behind | Same | matches (walk: `navigation_and_window_requests`) |
| N13 What's New | offline | click, hover | `58870` | Disabled | Disabled | matches (walk: `nav_search_and_history_controls_walk`) |
| N14 Listening activity | panel closed | click | `58870` ✓ | Opens the panel, focus moves into it | Same | matches (walk: `n14_p49_p52_d13_a_panel_that_a_button_opens_takes_the_focus`) |
| N15 Listening activity | panel open | click | `58870` ✓ | Closes it, focus returns to the button | Same | matches (walk: `n15_closing_activity_returns_focus_to_its_button`) |
| N16 Listening activity | offline | hover, click | `58870` | Disabled, "Not available while you're offline." | Same | matches (walk: `n16_offline_activity_has_a_tooltip_and_cannot_open`) |
| N17 Avatar | any | click | `58870` ✓ | Opens the user menu | Same | matches (walk: `navigation_and_window_requests`) |
| N18 Avatar | any | hover | `58870` | Tooltip with the display name | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| N19 User menu: Profile, Recents, Settings | menu open | click, Enter | `58870` ✓ | Goes to the page | Same | matches (walk: `navigation_and_window_requests`) |
| N20 User menu: Account, Support | menu open | click | `58870` | Opens the browser | Same (`frame.rs` opens the URL) | matches (walk: `n20_n21_the_user_menu_asks_the_program`) |
| N21 User menu: Private session | menu open | click | `58870` | Toggles, shows a mark | Same (`frame.rs` toggles `Switch::Private`) | matches (walk: `n20_n21_the_user_menu_asks_the_program`) |
| N22 User menu: Log out | menu open | click | `58870` | Logs out without asking | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| N23 User menu: Update Spotify now | update ready | click | `58870` | Restarts into the update | gravify has its own updater notice | differs: by design |
| N24 User menu: update row | Your Updates | click | `59429` | Marks the row read and goes to the target | Same | matches (walk: `n24_opened_update_loses_its_dot_and_keeps_its_time`) |
| N25 User menu | open | Escape, press outside | `58870` ✓ | Closes, focus back on the avatar | Same | matches (walk: `escape_gives_the_focus_back_to_the_button_that_opened_a_menu`) |
| N26 Empty part of the bar | windowed | drag, double click, right click | `58870` ✓ | Moves, maximizes, opens the system menu | Same (`frame.rs` forwards `StartDrag`, `Maximize`, `SystemMenu`) | matches (walk: `navigation_and_window_requests`, `extra_interaction_parity_walks`) |
| N27 Empty part of the bar | user menu or search open | drag | `58870` ✓ | Window does not move | No request while a menu is open | matches (walk: `nav_search_and_history_controls_walk`) |
| N28 `...` button | any | click, Alt | `Spotify.dll` | Opens the native application menu | Same menu on click and bare Alt | matches (walk: `n28_alt_uses_the_same_menu_as_the_dots`) |
| N29 `...` submenu entry | menu open | hover | `Spotify.dll` | Opens the submenu (native menu) | Opens on hover while keeping the parent | matches (walk: `n29_hovering_across_application_submenus_keeps_the_parent`) |
| N30 `...` entries | menu open | click | `Spotify.dll` | Carry out the command, accelerators shown | Same (`frame.rs` handles desktop commands, accelerators shown) | matches (walk: `n30_commands_show_accelerators_and_dispatch_once`, `n30_edit_menu_targets_the_editor_that_had_focus`) |
| N31 Any page or bar | any | Ctrl and wheel | `58870` ✓ | Zooms the interface, page does not scroll | Same | matches (walk: `n31_ctrl_wheel_zoom_does_not_touch_the_volume`) |

## Search field and suggestions

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 Field | wide window | click | `58870` ✓ | Focus, recent searches open | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S2 Lens | wrapper up to 400 px | click | `58870` ✓ | Expands the field and focuses it | Same | matches (walk: `narrow_search_and_recent_row_actions`) |
| S3 Lens | field open | click | `58870` | Focuses the field | Same | matches (walk: `the_lens_focuses_the_open_search_field`) |
| S4 Field | any page | Ctrl+L | `58870` ✓ | Focus, text selected | Same | matches (walk: `search_opens_with_ctrl_l_only`) |
| S5 Field | any page, also inside the field | Ctrl+K | `58870` ✓ | Opens the quick search window | Same | matches (walk: `s5_quick_search_keeps_the_previous_query_and_blocks_the_page`) |
| S6 Field | text | typing | `76234` ✓ | Stays on the page, suggestions open | Same | matches (walk: `search_stays_put_until_submission`) |
| S7 Field | text, no row marked | Enter | `58870` ✓ | Goes to the results, category kept | Same | matches (walk: `search_stays_put_until_submission`) |
| S8 Field | empty | Enter | `58870` | Goes to Browse | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S9 Field | Spotify URI or link | Enter | `58870` ✓ | Goes to the entity | Same | matches (walk: `search_stays_put_until_submission`) |
| S10 Field | row marked, then text, then empty | Escape three times | `58870` ✓ | Unmarks the row, clears the text, closes and focuses the page | Same | matches (walk: `search_stays_put_until_submission`) |
| S11 Clear | text | click | `58870` ✓ | Empties the field, focus stays in it | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S12 Browse | any | click | `58870` ✓ | Goes to `/search`, icon filled, focus stays in the field | Same | matches (walk: `s12_browse_keeps_typing_in_the_field`) |
| S13 Suggestion row | any | click | `76234` ✓ | Goes to the entity, remembers it | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S14 Song suggestion row | song | click | `58870`, `76234` | Navigates to the address of the song (G1, G2) and focuses main | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S15 Play on a row | playable | click | `76234` ✓ | Plays or pauses without navigating | Same | matches (walk: `s15_s16_s26_a_suggestion_plays_has_a_menu_and_can_be_dragged`) |
| S16 `...` on a row | album, episode, playlist, song, user | click | `76234` ✓ | Opens the entity menu | Same | matches (walk: `s15_s16_s26_a_suggestion_plays_has_a_menu_and_can_be_dragged`) |
| S17 Save, Follow on a row | song, episode, artist | click | `76234` ✓ | Song and episode: curation button. Artist: follow | Same | matches (walk: `s17_follow_is_a_toggle_and_saved_audio_opens_curation`) |
| S18 Remove on a row | recent search | click | `76234` ✓ | Removes the row, list stays open | Same | matches (walk: `narrow_search_and_recent_row_actions`) |
| S19 Suggestion row | any entity | right click | `76234` | Opens the entity menu | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S20 Suggestion row title | cut off | long hover | `76234` | Tooltip after 1000 ms | Same | matches (walk: `s20_only_clipped_suggestion_titles_show_a_delayed_tip`) |
| S21 Rows | list open | Down, Up | `76234` ✓ | Moves the mark, stops at the ends | Same | matches (walk: `search_stays_put_until_submission`, `extra_interaction_parity_walks`) |
| S22 Parts of a row | row marked | Left, Right | `76234` ✓ | Play, title, menu, save, stops at the ends | Same | matches (walk: `s22_the_arrows_reach_the_parts_of_a_marked_suggestion`) |
| S23 Marked row | playable | Shift+Enter | `58870`, `76234` | Plays, pauses or resumes the marked suggestion row without navigating | Same | matches (walk: `narrow_search_and_recent_row_actions`, `extra_interaction_parity_walks`) |
| S24 Clear recent searches | history | click | `76234` ✓ | Asks first | Same | matches (walk: `narrow_search_and_recent_row_actions`) |
| S25 View all results | suggestions | click | `76234` ✓ | Goes to the results | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S26 Suggestion row | any | drag | `76234` | Drags the entity | Same | matches (walk: `s15_s16_s26_a_suggestion_plays_has_a_menu_and_can_be_dragged`) |
| S27 List | open | press outside | `58870` | Closes | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| S28 Field | IME composition | Enter | `58870` ✓ | Commits the text, does not navigate | Same | matches (walk: `s28_enter_during_a_composition_does_not_search`) |

## History, focus and scrolling

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| H1 Any link | target is the open address | click | `58870` | Nothing is added to the history | Same | matches (walk: `submitting_the_address_of_the_open_page_empties_the_field`) |
| H2 Any link | other address | click | `50974` ✓ | New page starts at the top | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| H3 Back, Forward | page was scrolled | click | `50974` ✓ | Scroll position returns as soon as the page is tall enough, up to 3 s | Same limit, stops when the user scrolls | matches (walk: `nav_search_and_history_controls_walk`) |
| H4 Back | between two search categories | click | `50974` | One shared scroll position for all of search | Same key | matches (walk: to write) |
| H5 Page | after a navigation | none | `58870` ✓ | An episode card, Back and an unknown route focused the main landmark. A sidebar artist click left focus on the sidebar button. Closing Devices over Now Playing left focus on the document body. | Same | matches (walk: `h5_a_visit_moves_the_focus_to_the_page_except_from_the_library`) |
| H6 Selection | page changes | any navigation | `72415` | Selection is gone | Same | matches (walk: `nav_search_and_history_controls_walk`) |
| H7 Scrollbar thumb | page | drag | `50974` | Scrolls | Same | matches (walk: to write) |
| H8 Wheel | page | one notch | `50974` ✓ | 100 px in about 200 ms | Same | matches (walk: `a_wheel_notch_preserves_locked_motion_at_the_measured_rate`) |
| H9 Wheel | over a shelf | Shift and wheel | `61637` ✓ | Moves the shelf sideways by 100 px | Same | matches (walk: to write) |
| H10 Unknown address | any | open | `58870` ✓ | The unknown route stayed in history. Main received focus and remained empty on a second check, with no text, buttons or links. | The route stays in history too, and the page says that it was not found | differs: by design, an empty page looks like a fault (walk: `h10_an_unknown_address_stays_in_the_history_and_says_so`) |

## Panel borders

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| R1 Left border | any | hover, focus | `25798` ✓ | 1 px line, resize cursor | Same | matches (walk: `r1_the_border_of_the_library_shows_a_line_under_the_pointer`) |
| R2 Left border | any | drag | `25798` ✓ | 72 or 280 to 420, snaps across the gap | Same | matches (walk: `drag_snap_double_click_and_repeat`) |
| R3 Left border | 280 or 72 | double click | `25798` ✓ | Switches between the two. At 420 it stays | Same | matches (walk: `drag_snap_double_click_and_repeat`) |
| R4 Right border | panel open | hover, drag | `25798` ✓ | 280 to 420 | Same | matches (walk: `peek_drag_resize_and_restore`) |
| R5 Left panel | any | Alt+Shift+Left, Right | `7773` ✓ | 10 px a press | Same | matches (walk: `drag_snap_double_click_and_repeat`) |
| R6 Right panel | open | Alt+Shift+Up, Down | `58870` ✓ | 10 px a press | Same | matches (walk: `peek_drag_resize_and_restore`) |
| R7 Panels | window gets narrow or wide | resize | `44246` ✓ | Left panel collapses and comes back | Same | matches (walk: `peek_drag_resize_and_restore`) |

## Library

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| L1 Collapse, Open Your Library | sidebar | click | `7773` ✓ | Switches between 72 px and the last width | Same | matches (walk: `filters_search_and_rail`) |
| L2 Collapse button | collapsed | hover | `7773` ✓ | Tooltip on the right | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| L3 Expand Your Library | any | click | `7773` ✓ | Library covers the page, page is inert | Same, covers the area left of the open panel | matches (walk: `picker_stays_open_and_fullscreen_restores_the_sidebar`) |
| L4 Create | any | click | `7773` ✓ | Playlist, Blend, Folder, Jam | Playlist, Folder, Jam (Mixed Playlist shown only when enabled) | differs: no Blend (walk: `l4_create_uses_the_available_entries`) |
| L5 Create: Playlist | menu open | click | `7773` | Makes a playlist and opens it | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| L6 Create: Folder | menu open | click | `7773` | Makes "New Folder" | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L7 Create: Blend | menu open | click | `7773` | Opens the invitation page | Not there. The request for the link is in no recording (`docs/spec/blend.md`) | missing |
| L8 Create: Jam | menu open | click | `7773` | Starts a Jam | Same | matches (walk: `l8_create_jam`) |
| L9 Create | drop target | drag a song over it, drop | `7773` ✓ (hover) | Accepts tracks, episodes, books, albums and playlists; green ring on hover; drop creates a playlist from the dropped item(s) | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| L10 Chip | not chosen | click | `7773` ✓ | Filters the list, sub chips appear | Same | matches (walk: `filters_search_and_rail`) |
| L11 Chip | chosen | click | `7773` ✓ | Removes it and what follows it | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| L12 `×` of the chips | filter on | click | `7773` ✓ | Removes the filter, focus on the next chip | Same | matches (walk: to write) |
| L13 Chip | dragging an item | hold over it | `7773` | Long drag-over selects the filter chip | Same | matches (walk: to write) |
| L14 Search in Your Library | any | click, Ctrl+Alt+F | `7773` ✓ | Opens the field and focuses it | Same | matches (walk: `filters_search_and_rail`) |
| L15 Search in Your Library | text, focus in the library | Escape | `7773` ✓ | Clears and closes | Same | matches (walk: `l15_escape_only_clears_library_search_with_focus_inside`) |
| L16 Search in Your Library | empty | focus leaves | `7773` | Closes | Same | matches (walk: to write) |
| L17 Sort and view button | any | click | `7773` ✓ | Menu stays open while choosing | Same | matches (walk: `picker_stays_open_and_fullscreen_restores_the_sidebar`) |
| L18 Active sort | menu open | click | `7773` ✓ | Reverses the order | Same | matches (walk: `picker_stays_open_and_fullscreen_restores_the_sidebar`) |
| L19 Item | any | click | `7773` ✓ | Goes to the page, replaces it when already open | Same | matches (walk: `l21_ctrl_shift_and_middle_click_keep_route_on_library_item`) |
| L20 Item | playable | double click | `7773` ✓ | Goes to the page and plays | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L21 Item | any | Ctrl click, Shift click | `7773` ✓ | Ctrl click kept the route and focused the library item with no selection. A subsequent plain click navigated. | Same | matches (walk: `l21_ctrl_shift_and_middle_click_keep_route_on_library_item`) |
| L22 Item | link | middle click | `4969` ✓ | Middle click left the route unchanged and focused the library row. The row had no anchor and made no observed window.open call. | Same | matches (walk: `l21_ctrl_shift_and_middle_click_keep_route_on_library_item`) |
| L23 Cover of an item | not playing | click on play | `7773` ✓ | Plays, page does not change | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L24 Cover of an item | playing | click on pause | `7773` | Clicking play/pause on the cover toggles playback without navigating | Same | matches (walk: to write) |
| L25 Item | any | right click, Alt+J | `7773` ✓ | Entity menu | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L26 Empty space | list | right click | `7773` ✓ | "Create playlist", "Create folder" | Same | matches (walk: to write) |
| L27 Item | focused | Enter | `7773` ✓ | Opens | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L28 Item | focused | Shift+Enter | `7773` ✓ | Plays or pauses | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L29 Item | playlist, album, artist, folder, book | Delete, Backspace | `7773` ✓ | Asks before removing | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L30 Item | focused | Up, Down, Home, End, Page | `7773` ✓ | Moves the focus | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L31 Item | collapsed sidebar, compact grid | hover | `7773` ✓ | Tooltip at once, on the right | Same | matches (walk: `filters_search_and_rail`) |
| L32 Folder chevron | list | click | `7773` | Expands in place | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L33 Folder row | list | click | `7773` | Clicking a folder row opens the folder in the sidebar | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L34 Folder title | folder open | click | `7773` | Clicking the open folder title opens the Rename Folder modal | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| L35 Folder title | folder open | long hover | `7773` | Open folder title tooltip uses a 1000 ms delay | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| L36 Folder: Back | folder open | click | `7773` | Goes up one level | Same | matches (walk: `folders_playback_navigation_and_menus`) |
| L37 Folder: Back | dragging an item | drop, long hover | `7773` | Drop moves a rootlist item up before the parent folder; long drag-over navigates up | Same | matches (walk: to write) |
| L38 Playlist | dragging a song | hover | `7773` ✓ | Dark overlay on the cover | Same | matches (walk: to write) |
| L39 Own playlist | dragging a song | drop | `7773` | Adds dropped songs to the playlist and runs the cover pulse animation | Same | matches (walk: to write) |
| L40 Other person's playlist | dragging a song | drop | `7773` | Not accepted | Same | matches (walk: to write) |
| L41 Liked Songs, Your Episodes | dragging a song, an episode | drop | `7773` | Saves tracks on Liked Songs and episodes on Your Episodes, with cover pulse | Same | matches (walk: to write) |
| L42 Background | dragging a playlist, album, artist | drop | `7773` | Dropping albums, artists, shows, audiobooks, authors or playlists on the library background saves them to the library | Same | matches (walk: to write) |
| L43 Folder | dragging a playlist | drop | `7773` | Moves it into the folder. A pinned one asks | Same | matches (walk: `scrolling_fetches_later_pages_and_drops_require_the_right_target`) |
| L44 Collapsed sidebar | dragging | hold | `7773` ✓ | Opens | Same | matches (walk: to write) |
| L45 Item | dragging a song | hold | `7773` | Long drag-over on a library item navigates to its page or enters a folder | Same | matches (walk: to write) |
| L46 Item | any | drag out of the sidebar | `7773`, `66713` | Queue, Queue button and playlist pages accept it | Same | matches (walk: `l46_drag_an_album_to_the_queue_button_queue_and_playlist`) |
| L47 Scrollbar thumb | long list | drag | `7773` ✓ | Scrolls, badge shows the place | Same | matches (walk: to write) |
| L48 Categories | any page | Alt+Shift+0 to 7 | `7773` ✓ | Opens the library with that filter | Same | matches (walk: `filters_search_and_rail`) |
| L49 Sidebar | any page | Alt+Shift+L | `7773` ✓ | Collapses or opens | Same | matches (walk: `drag_snap_double_click_and_repeat`) |
| L50 Liked Songs, Local Files | any | right click | `7773` | Liked Songs: queue, Download. Local Files: none | Liked Songs: queue. Local Files: none | differs: no Download (walk: `l50_liked_songs_has_queue_and_local_files_has_no_menu`) |
| L51 Your Episodes, Local Files | any | click | `7773` ✓ | Goes to the page | Same | matches (walk: `l51_local_files_use_the_paged_library_table`, `saved_episodes_have_rows_filters_and_orders_of_their_own`, `extra_interaction_parity_walks`) |
| L52 List | load failed | click on retry | `7773` | Loads again | Same | matches (walk: `loading_error_retry_and_empty_are_distinct`) |

## Player bar

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| P1 Cover | song, episode | click | `37089` ✓ | Opens or closes the Now Playing View, never a page | Same | matches (walk: `playback_and_seek_commit_once`) |
| P2 Cover | Cinema open | click | `37089` | Closes Cinema | Same | matches (walk: `cinema_escape_and_navigation_close_walk`) |
| P3 Cover | any | hover | `37089` ✓ | "Now playing view" | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P4 Cover | song, episode | drag | `37089` | Drags the item | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P5 Cover | chapter, local, ad | drag | `37089` | Nothing | Same | matches (walk: `p5_p16_the_title_can_be_dragged_and_the_cover_of_a_local_file_cannot`) |
| P6 Cover | ad | click | `37089` | Opens the advertiser | Same | matches (walk: `advertiser_links_are_only_opened_when_supplied`) |
| P7 Title | song | click | `68112` ✓ | Its album. Its own address when there is none | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P8 Title | podcast episode | click | `68112` ✓ | The episode page, never a full screen player | `/episode/:id` | matches (walk: `episode_and_connect`) |
| P9 Title | chapter | click | `68112` | The chapter address, which leads to the book | Redirects `/episode/:chapter` to `/show/:book` | matches (walk: `e26_no_tabs_without_content_and_chapters_redirect`, `extra_interaction_parity_walks`) |
| P10 Title | local | click | `68112` | Plain text | Plain text | matches (walk: `the_title_of_a_local_file_is_plain_text`) |
| P11 Title | music video | click | `68112` | First artist | Same | matches (walk: `extra_interaction_parity_walks`) |
| P12 Title | ad | click | `68112` | Opens the advertiser | Same | matches (walk: `advertiser_links_are_only_opened_when_supplied`) |
| P13 Title | song, episode, local | right click | `68112` ✓ | Menu of the item | Same | matches (walk: `player_title_and_checkmark_use_the_playing_song`) |
| P14 Title, artist | link | middle click, Ctrl click | `68112`, `4969` | React Router link ignores middle/Ctrl-click and falls through to native CEF host; live pass suppressed browser default to avoid window activation | Nothing. Ctrl click opens like a click | official side unconfirmed (O1) |
| P15 Title, artists | too long | hover | `37089` | Text runs through | Same | matches (walk: `long_video_titles_move_only_on_hover_and_scrubbing_requests_a_frame`) |
| P16 Title | any | drag | `68112` | Drags the item | Same | matches (walk: `p5_p16_the_title_can_be_dragged_and_the_cover_of_a_local_file_cannot`) |
| P17 Artist | song | click | `68112` ✓ | Artist page | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P18 Artist | song | right click, drag | `68112` | Artist menu, drags the artist | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P19 Show name | episode | click | `68112` ✓ | Show page | `/show/:id` | matches (walk: `episode_and_connect`) |
| P20 Book name | chapter | click | `68112` | Book page | `/show/:id` | matches (walk: `p20_the_byline_of_a_chapter_opens_the_book`) |
| P21 Artist | local | click | `68112` | Plain text | Plain text | matches (walk: `p5_p16_the_title_can_be_dragged_and_the_cover_of_a_local_file_cannot`) |
| P22 `+` | song, not saved | click | `21639` | Saves to Liked Songs, 7 s message with "Change" | Same | matches (walk: `player_title_and_checkmark_use_the_playing_song`) |
| P23 Green check | saved | click | `21639` | Opens the "Add to playlist" sheet | Same | matches (walk: `player_title_and_checkmark_use_the_playing_song`) |
| P23a `+` | local | click | `7159`, `40371` | Saves to Liked Songs, message with "Change". With the green check: opens the "Add to playlist" sheet | Same | matches (walk: `the_round_button_works_for_a_local_song_everywhere`) |
| P24 `+` | episode | click | `21639` | Saves to Your Episodes, message with "Change" | Same | matches (walk: `p24_plus_saves_an_episode_and_offers_to_change_it`) |
| P25 `+` | chapter | click | `21639` | Saves the book | Same | matches (walk: `a_chapter_saves_its_audiobook`) |
| P26 Hide | recommended song | click | `37089` | Hides the song and skips it | Same (respects next permission) | matches (walk: `p26_hide_uses_the_recommendation_context_and_respects_next_permission`) |
| P27 Quality text | quality shown | click | `37089` | Opens the quality panel | Same | matches (walk: `p27_quality_shows_the_current_device_and_only_reported_limits`) |
| P28 Play | song paused, playing | click | `81463` ✓ | Resumes, pauses. At most one press in 100 ms | Same | matches (walk: `playback_and_seek_commit_once`) |
| P29 Previous, Next | song | click | `82441` ✓ | Skips. Repeat one turns off with Next | Same | matches (walk: `next_clears_repeat_one_even_before_the_repeat_reply_arrives`) |
| P30 Next | queue not empty | hover | `82441` ✓ | Small cover, title and artist of the next song | Same | matches (walk: `playback_and_seek_commit_once`) |
| P31 Repeat | any | click | `83704` ✓ | Off, all, one, off | Same | matches (walk: `playback_and_seek_commit_once`) |
| P32 Shuffle | first three uses | click | `23015`, `32639` | Opens the smart shuffle choice. The count is stored | Same | matches (walk: `player_choices_survive_a_saved_settings_round_trip`) |
| P33 Shuffle | later | click | `23015`, `32639` ✓ | Off, on, smart, with a message. It is the choice of the list that plays from then on | Same | matches (walk: `player_choices_survive_a_saved_settings_round_trip`) |
| P34 Any transport button | nothing playing | click | `37089` | Disabled | Same | matches (walk: `volume_and_unavailable_controls`) |
| P35 Speed | episode, chapter | click, choose | `37089` ✓ | 0.5 to 3.5 in steps of 0.1 | Same | matches (walk: `episode_and_connect`) |
| P36 Back 15, forward 15 | episode, chapter | click | `99953` ✓ | Seeks 15 s | Same | matches (walk: `episode_and_connect`) |
| P37 Sleep timer | episode, chapter | click, choose | `37089` ✓ | Times and "End of episode". Countdown from 400 px | Same | matches (walk: `episode_and_connect`) |
| P38 Seek bar | playing | drag | `29723` ✓ | Shows the time while dragging, seeks on release | Same | matches (walk: `playback_and_seek_commit_once`) |
| P39 Seek bar | playing | click | `29723` ✓ | Seeks there | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P40 Seek bar | focused | arrow keys | `29723` | 5 s, 15 s for episodes | Same | matches (walk: `playback_and_seek_commit_once`) |
| P41 Seek bar | video | hover | `29723` | Small picture at that time | Same | matches (walk: `long_video_titles_move_only_on_hover_and_scrubbing_requests_a_frame`) |
| P42 Duration | any | click | `29723` ✓ | Switches to the time left, remembered | Same | matches (walk: `player_choices_survive_a_saved_settings_round_trip`) |
| P43 Chapter mark | episode with chapters | hover | `29723` | Marks the part, tooltip | Same | matches (walk: `chapter_mark_highlights_seeks_and_resumes`, `extra_interaction_parity_walks`) |
| P44 Chapter mark | episode with chapters | click, Enter, arrows | `29723` | Seeks and resumes. Arrows move between marks | Same | matches (walk: `chapter_mark_highlights_seeks_and_resumes`, `extra_interaction_parity_walks`) |
| P45 Lyrics | song | click | `37089` ✓ | Lyrics open in Cinema, the address stays | Same | matches (walk: `player_bar_opens_cinema_and_fullscreen_without_navigating`) |
| P46 Lyrics | lyrics open | click | `37089` ✓ | Closes them | Same | matches (walk: `player_bar_opens_cinema_and_fullscreen_without_navigating`) |
| P47 Lyrics | song without lyrics | hover, click | `37089` ✓ | Disabled, "Looks like we don't have the lyrics for this song." | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P48 Queue | closed, open | click | `37089` ✓ | Opens, closes the panel | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P49 Queue | closed | click, then focus | `37089` ✓ | The side panel itself received focus (aside). | Focus moves into the panel | matches (walk: `n14_p49_p52_d13_a_panel_that_a_button_opens_takes_the_focus`) |
| P50 Queue button | dragging a song | drop | `37089` | Dropping tracks, local tracks or episodes on the Queue button adds them to the queue | Same | matches (walk: `library_and_player_bar_controls_walk`, `l46_drag_an_album_to_the_queue_button_queue_and_playlist`) |
| P51 Queue button | dragging a song | hold | `37089` ✓ | Opens the panel (closed after 240 ms, open after 1340 ms) | Opens after 500 ms | matches (walk: `p51_a_song_held_over_the_queue_button_opens_the_queue`) |
| P52 Connect | any | click | `37089` ✓ | Opens the device list, focus moves into it | Same | matches (walk: `n14_p49_p52_d13_a_panel_that_a_button_opens_takes_the_focus`) |
| P53 Volume icon | sound on | click | `21354`, `18163` | Mutes | Same | matches (walk: `volume_and_unavailable_controls`) |
| P54 Volume icon | muted | click | `21354`, `18163` | Returns to the last level, 0.35 when there is none | Same | matches (walk: `unmute_after_starting_silent_uses_the_fallback`, `library_and_player_bar_controls_walk`) |
| P55 Volume bar | any | drag | `21354` ✓ | Follows the pointer, at most every 25 ms | Same | matches (walk: `a_volume_drag_that_waits_asks_for_the_frame_that_sends_it`) |
| P56 Volume bar | any | wheel | `21354` ✓ | 10 % a notch | Same | matches (walk: `volume_and_unavailable_controls`) |
| P57 Volume bar | focused | arrow keys | `21354` | 10 % a press | Same | matches (walk: `p57_the_arrow_keys_move_the_volume_by_a_tenth`) |
| P58 Volume | device with fixed volume | any | `21354` | Disabled at 100 % | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| P59 Miniplayer | any | click | `37089` | Opens the small window | Same (`frame.rs` toggles `self.mini` window) | matches (walk: `library_and_player_bar_controls_walk`, `wn13_miniplayer_hover_play_settings_escape_and_close`) |
| P60 Full screen | any | click | `37089` | Full screen Cinema | Same | matches (walk: `player_bar_opens_cinema_and_fullscreen_without_navigating`) |
| P61 Connect bar | playing on another device | click | `37089` | Opens or closes the device list with focus | Same | matches (walk: `the_connect_bar_moves_the_focus_to_the_devices`) |
| P62 Connect bar | connecting | none | `37089` | Dark until connected, then green | Same | matches (walk: `p62_connecting_takes_precedence_over_the_previous_remote_and_then_turns_green`) |
| P63 Transport, seek, volume | playing on another device | click, drag | `18163` | Routes remote transport, seek and volume through Connect/dealer; end-to-end remote playback requires a live second Connect device | Sent to that device | official side unconfirmed (O10) |
| P64 Empty part of the bar | any | right click, double click | `37089` | No handler found | A right click offers the buttons of the bar to hide or show (ours, `now-playing-bar.md` 5.11). A double click does nothing | differs: by design, a user asked for it (walk: `library_and_player_bar_controls_walk`) |

## Now Playing View

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| V1 Hide | panel open | click | `33069` | Hide collapsed the panel to its edge strip and focused a button outside the panel | Same (focus moves to peek strip) | matches (walk: `v1_hide_transfers_keyboard_focus`) |
| V2 Strip next to the page | panel closed | hover, click | `33069` | Button that opens the panel again | Same | matches (walk: `v2_peek_opens_now_playing`) |
| V3 Header title | from a playlist, album | click | `33069` ✓ | Goes there and marks the playing row | Same | matches (walk: `now_playing_expands_lyrics_and_returns_to_the_page`) |
| V4 Header title | from the queue | click | `33069` ✓ | "Queue", opens the queue | Same | matches (walk: `v4_v5_the_header_names_the_queue_and_the_autoplay`) |
| V5 Header title | autoplay | click | `33069` ✓ | "Based on …" | Same | matches (walk: `v4_v5_the_header_names_the_queue_and_the_autoplay`) |
| V6 Header title | from an artist, local files | click | `33069` | Artist top-tracks override links to the artist page without a row mark; Local Files override links to `/collection/local-files` | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V7 Header title | context | right click | `33069` | Menu of the context | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V8 `...` | song | click | `33069` | Song menu with "Hide Canvas" | Same | matches (walk: `npv_controls_and_settled_rows_walk`, `canvas_expands_hides_and_falls_back_offline`) |
| V9 Expand | any | click | `33069` ✓ | Cinema over the page | Same | matches (walk: `now_playing_expands_lyrics_and_returns_to_the_page`) |
| V10 Cover | song | click | `33069` | Nothing | Opens the large picture | differs: by design, `npv_controls_and_settled_rows_walk` |
| V11 Cover | song | right click, drag | `33069` | Song menu, drags the song | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V12 Canvas | song | click | `33069` | Switches between 1:1 and 9:14.5 | Same | matches (walk: `canvas_expands_hides_and_falls_back_offline`) |
| V13 Video | music video, video episode | click | `80154` | Plays, pauses (not documented with module in `docs/spec/now-playing-view.md`) | Plays, pauses | official side unconfirmed (O7) |
| V14 Title | song | click | `68112` ✓ | Its album | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V15 Title | music video | click | `68112` | First artist, as in the player bar | Same | matches (walk: `v15_video_title_opens_first_artist`) |
| V16 Title | episode | click | `68112` | Episode page | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V17 Title | chapter | click | `68112` | The book | Same | matches (walk: `v17_chapter_title_opens_book`) |
| V18 Title | local | click | `68112` | Plain text | Plain text | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V19 Title | link | middle click | `4969` | React Router link ignores middle/Ctrl-click and falls through to native CEF host; live pass suppressed browser default to avoid window activation | Opens like a click | official side unconfirmed (O1) |
| V20 Title | fits | long hover | `33069` | Runs through when too long | Same | matches (walk: `v20_long_title_moves_instead_of_opening_a_tooltip`) |
| V21 Artists, show | any | click, right click, drag | `33069` ✓ | Page, menu, drag | Same | matches (walk: `v21_the_artist_below_the_title_opens_has_a_menu_and_can_be_dragged`) |
| V22 Share | any | click | `33069` | Copies the link, message | Same | matches (walk: `v22_share_copies_the_link_and_says_so`) |
| V23 `+` | not saved | click | `33069` | Saves, message | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V24 Green check | saved | click | `33069` | Save / Like / Curation control; exact sheet vs removal behavior is not documented with module in `docs/spec/now-playing-view.md` | Opens the "Add to playlist" sheet | official side unconfirmed (O7) |
| V25 Switch to video | song with video | click | `51351` | Plays the video | Only shown while another device plays, which gets the video. This computer plays the sound of a video, so the button would only begin the song again | differs: by design, `the_video_switch_is_for_other_devices_and_disappears_offline` |
| V26 Chapters | episode with chapters | click | `33069` | Goes to the chapters tab of the episode | Same | matches (walk: `v26_chapters_pill_opens_episode_tab`) |
| V27 Lyrics card: Show more | song with lyrics | click | `33069` ✓ | Live lyrics in the card | Same | matches (walk: `now_playing_expands_lyrics_and_returns_to_the_page`) |
| V28 Lyrics card: two icons | expanded | click | `33069` | Cinema lyrics, full screen lyrics | Same | matches (walk: `now_playing_expands_lyrics_and_returns_to_the_page`) |
| V29 Lyrics line | expanded card | click | `57716` | Seeks there | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V30 Related videos, songs, concerts, merch | online | click | `33069` | Opens the entry (keyboard-reachable, play button on hover/focus) | Same | matches (walk: `v30_related_video_plays_and_opens`, `v30_concert_and_merch_open_real_destinations`) |
| V31 About the artist | song | click | `33069` | Opens the artist's whole text over the page | Same | matches (walk: `v31_the_artist_card_opens_the_whole_text_over_the_page`) |
| V32 About the artist: Follow | song | click | `33069` | Follows, unfollows | Same | matches (walk: `v32_v33_the_artist_is_followed_and_a_name_in_the_credits_opens`) |
| V33 Credits: name | song | click | `33069` | Artist page | Same | matches (walk: `v32_v33_the_artist_is_followed_and_a_name_in_the_credits_opens`) |
| V34 Credits: Show all | song | click | `33069` ✓ | Opens the credits window | Same | matches (walk: `npv_controls_and_settled_rows_walk`) |
| V35 Chapter row | episode | click | `33069` | Seeks and resumes | Same | matches (walk: `v35_chapter_seeks_and_resumes`) |
| V36 About the episode, podcast | episode | click | `33069` | Episode page, show page | Same | matches (walk: `v36_the_cards_of_an_episode_open_the_episode_and_the_show`) |
| V37 Next in queue row | queue not empty | double click, Enter | `2014` | Plays it | Same | matches (walk: `play_next_or_open_queue_and_return`) |
| V38 Next in queue row | queue not empty | click | `2014` | Selects nothing | Same | matches (walk: `v38_a_click_on_the_next_song_does_not_select_or_play_it`) |
| V39 Open queue | any | click | `2014` ✓ | Switches to the queue, closing it returns here | Same | matches (walk: `play_next_or_open_queue_and_return`) |
| V40 Panel | next song | none | `33069` | Scrolls to the top | Same | matches (walk: `v40_the_next_song_brings_the_panel_back_to_the_top`) |
| V41 Device card | playing on another device | click | `33069`, `44332` | Only a video leaves its place to the card of the other device, a song keeps its picture or Canvas. "Select another device" on the card opens the Connect device picker | Same | matches (walk: `npv_controls_and_settled_rows_walk`, `a_song_on_another_device_keeps_its_picture`) |
| V42 Panel | song changes to a video | none | `65296` | Panel opens | Same | matches (walk: `v42_a_video_opens_the_panel`) |

## Queue and Recently played

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Q1 Tabs | any | click | `33069` ✓ | Switches, selection cleared | Same | matches (walk: `queue_walk`) |
| Q2 Row | any | click | `72685` ✓ | Selects only this row | Same | matches (walk: `toggle_extend_and_clear_queue_selection`) |
| Q3 Row | any | Ctrl click, Shift click | `72685` ✓ | Adds one, selects the range | Same | matches (walk: `toggle_extend_and_clear_queue_selection`) |
| Q4 Row | upcoming | double click | `80556` ✓ | Plays it | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| Q5 Row | cannot be played | double click | `18480`, `72685`, `55802` | Banned artists show the artist-ban toast with Undo; non-banned unplayable rows still invoke `triggerPlay` and native player response requires a live run | Nothing | official side unconfirmed (O5) |
| Q6 Row | focused | Enter | `98455` | Plays it | Same | matches (walk: `toggle_extend_and_clear_queue_selection`) |
| Q7 Row | selected, queue | Delete, Backspace | `98455` ✓ | Removes the rows | Same | matches (walk: `queue_walk`) |
| Q8 Row | Recently played | Delete | `98455` | Nothing | Same | matches (walk: `queue_walk`) |
| Q9 Row | selected | Escape | `98455` ✓ | Clears the selection | Same | matches (walk: `toggle_extend_and_clear_queue_selection`) |
| Q10 Row | focused | Up, Down, with Shift | `98455` | Moves, extends | Same | matches (walk: `queue_walk`) |
| Q11 Row | focused | Left, Right | `98455` | Moves over play, title, menu | Same | matches (walk: `queue_horizontal_navigation_opens_the_focused_menu`) |
| Q12 Row | queue | Ctrl+A | `98455` | Selects all | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| Q13 Row | any | right click, `...` | `80556` ✓ | Menu with "Remove from queue" | Same | matches (walk: `move_insert_and_remove_by_uid`) |
| Q14 Row title | any | click | `80556` ✓ | Plain text, selects the row | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| Q15 Row title | cut off | long hover | `80556` | Tooltip after 1000 ms | Same | matches (walk: `q15_cut_off_title_waits_one_second`) |
| Q16 Artist | song | click | `80556` ✓ | Artist page | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| Q17 Artist | song | middle click | `4969` | React Router link ignores middle/Ctrl-click and falls through to native CEF host; live pass suppressed browser default to avoid window activation | Opens like a click | official side unconfirmed (O1) |
| Q18 Cover of a row | any | click on play | `80556` ✓ | Plays, the playing one pauses | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| Q19 Row | Recently played | double click | `98455` ✓ | Plays only this one | Same | matches (walk: `queue_walk`) |
| Q20 Clear queue | own entries | click | `66713` ✓ | Asks first | Same | matches (walk: `queue_walk`) |
| Q21 "Next from: …" | context | click | `66713` ✓ | Goes to the context | Same | matches (walk: `q21_the_heading_of_the_context_leads_to_it`) |
| Q22 Row | Next in queue | drag inside the list | `80556` | Moves it | Same | matches (walk: `move_insert_and_remove_by_uid`) |
| Q23 Next in queue | dragging songs | drop | `80556` | Inserts at the line | Same | matches (walk: `drop_a_track_from_a_playlist`) |
| Q24 Now playing row | dragging songs, album | drop | `80556` | Adds at the end | Same (from pages and sidebar) | matches (walk: `q24_sidebar_album_dropped_on_now_playing_appends`, `drop_a_track_from_a_playlist`) |
| Q25 Now playing row | any | drag into the queue | `80556` | Dropping the Now Playing row onto an upcoming queue row inserts a copy at the drop line | Same | matches (walk: `move_insert_and_remove_by_uid`) |
| Q26 Start a Jam banner | allowed | click, `×` | `66713` ✓ | Starts a Jam. `×` hides it for good, message | Same | matches (walk: `q26_banner_message_and_persistent_dismissal`) |
| Q27 Find something to play | empty | click | `66713` | Goes to Browse | Same | matches (walk: `empty_queue_goes_to_browse`) |
| Q28 Close | opened over the Now Playing View | click | `65296` ✓ | Returns to the Now Playing View | Same | matches (walk: `play_next_or_open_queue_and_return`) |
| Q29 Close | opened from closed | click | `65296` ✓ | Closes everything | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| Q30 Close | any | click, then focus | `65296` ✓ | Closing Queue over Now Playing restored that view and left focus on the document body. | Focus is lost with the panel | matches (walk: `n14_p49_p52_d13_a_panel_that_a_button_opens_takes_the_focus`) |
| Q31 Empty space | selection | click | `98455` | Empty-space and outside-click selection clearing is not documented with module in `docs/spec/queue.md` | Clears the selection on empty panel space and outside clicks | official side unconfirmed (O5) |

## Devices

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| D1 Current device | this computer | click | `55033` ✓ | Nothing, unless the quality panel exists for it | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| D2 Other device | available | click | `55033`, `18163` | Transfers playback to the remote device and closes the picker (asks first if device is in use) | Same | matches (walk: `queue_devices_and_friends_controls_walk`, `device_picker_groups_and_guards_transfers`) |
| D3 This computer | playing elsewhere | click | `55033`, `18163` | Pulls playback back to this computer and closes the picker | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| D4 Device | restricted | click | `61663` | Opens "Sorry, we can't connect to this device" | Same | matches (walk: `d4_restriction_explains_without_transferring`) |
| D5 Device | offline, not supported | hover | `61588` | Subtitle with the reason | Same | matches (walk: `d5_status_gives_the_reason`) |
| D6 Device in a Jam | nearby | click | `55033` | Opens the join window | Same | matches (walk: `d6_nearby_starts_with_the_speaker`) |
| D7 `...` | other device | click | `61663` | Log out of this device, choose how to connect | Same | matches (walk: `d7_choose_connection_and_log_out`) |
| D8 Audio output | more than one | open the list | `55033`, `52016`, capture `panels/devices` | None is listed: the switch `enableSystemAudioOutputsInDevicePicker` is off | Same. The outputs are in the settings | matches (walk: `d8_the_sound_outputs_of_the_computer_are_not_in_the_list`) |
| D9 Start a Jam | allowed | click | `55033` ✓ (shown) | Starts a Jam | Same | matches (walk: `d9_device_start_checks_tier_and_network`) |
| D10 Auto-invite switch | nearby Jam allowed | click | `55033` | Switches | Same | matches (walk: `d10_broadcast_changes_only_on_user_action`) |
| D11 "Don't see your device?", "What can I connect to?" | any | click | `55033` ✓ | Opens the help page in the browser | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| D12 List | no other device | none | `55033` ✓ | Three help rows | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| D13 Panel | opened by the button | none | `65296` ✓ | Focus in the panel | Same | matches (walk: `n14_p49_p52_d13_a_panel_that_a_button_opens_takes_the_focus`) |

## Listening activity

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| F1 Name | friend | click | `60386` | Profile | Same | matches (walk: `friend_links_and_playback`) |
| F2 Name | friend | right click | `60386` ✓ | User menu | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| F3 Song | friend | click | `60386` | Address of the song | Same | matches (walk: `friend_links_and_playback`) |
| F4 Artist, context | friend | click | `60386` | Artist, album, playlist | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| F5 Song, artist, context | friend | right click, drag | `60386` ✓ (menu) | Own menu, drags it | Same | matches (walk: `friend_links_and_playback`, `queue_devices_and_friends_controls_walk`) |
| F6 Any link | friend | middle click | `4969` | React Router link ignores middle/Ctrl-click and falls through to native CEF host; live pass suppressed browser default to avoid window activation | Opens like a click | official side unconfirmed (O1) |
| F7 Avatar | friend | hover | `60386` ✓ | Play button | Same | matches (walk: `f7_the_picture_of_a_friend_plays_their_song`) |
| F8 Avatar | friend | click on play | `60386` | Clicking the friend avatar play/pause button toggles playback (plays, pauses if playing, resumes if paused) | Same | matches (walk: `friend_links_and_playback`, `queue_devices_and_friends_controls_walk`) |
| F9 Avatar | friend | right click | `60386` ✓ | Menu of the context | Same | matches (walk: `queue_devices_and_friends_controls_walk`) |
| F10 Settings | empty list | click | `60386` | `/preferences?highlight=publish_listening_activity` | Same | matches (walk: `f10_empty_activity_opens_the_highlighted_switch`) |
| F11 Jam entry | allowed | click, `×` | `60386` | Starts a Jam, hides it | Same | matches (walk: `f11_friends_start_and_dismiss`) |

## Jam

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| J1 Any entry point | allowed | click | `18163` | Starts, copies the link, message, opens the queue | The same, but opens the panel of the Jam (`jam.md`, "Where gravify differs") | differs: by design (walk: `j1_start_from_playlist_menu`) |
| J2 Invitation link | any | open | `58870` | Goes to `/` and opens the join window | Same | matches (walk: `j2_open_link_then_explicitly_join_or_cancel`) |
| J3 Queue header: avatars, Invite, End, Leave, `×` | in a Jam | click | `66713` | Members, invitation card, asks before ending | One line in the queue that opens the panel of the Jam. Members, card and the way out are there | differs: by design (walk: `j3_invite_card_copy_end_and_leave`) |
| J4 Host switches | host | click | `66713` | Change who may control, message | The same without the switch for the volume: everybody listens at their own | differs: by design (walk: `j4_host_permissions_and_guest_queue_only`) |
| J5 Member | in a Jam | click, right click, Remove | `33069` | Profile, user menu, asks | Same | matches (walk: `j5_guest_profile_menu_and_removal`) |
| J6 Connect bar: Jam part | in a Jam | click | `37089` | Opens the queue | Opens the panel of the Jam | differs: by design (walk: `j6_every_way_leads_back_to_the_jam`) |

## Track rows

Playlist, Liked Songs, album, popular songs, and saved songs lists.

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| T1 Row | any | click | `72415` ✓ | Selects only this row, does not play | Same | matches (walk: `shift_ctrl_middle_and_right_click_keep_row_identities`) |
| T2 Title | song | click | `20708` ✓ | Plain text, selects the row | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |
| T3 Title | audiobook | click | `20708` | Goes to the book | Same | matches (walk: `t3_audiobook_title_opens_book`) |
| T4 Artist, album | song | click | `20708` ✓ | Goes there | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |
| T5 Show name | episode | click | `20708` | Goes to the show | Same | matches (walk: `t5_episode_byline_opens_show`) |
| T6 Artist, album | local | click | `20708` | Plain text | Plain text | matches (walk: `artist_and_album_are_shown_but_lead_nowhere`) |
| T7 Added by | shared playlist | click | `20708` | Profile | Same | matches (walk: to write) |
| T8 Artist, album | link | middle click | `4969` | React Router link ignores middle/Ctrl-click and falls through to native CEF host; live pass suppressed browser default to avoid window activation | Nothing | official side unconfirmed (O1) |
| T9 Row | playable | double click | `20708`, `58463` ✓ | Plays from here | Same | matches (walk: `large_playlist_filter_and_sort_include_the_last_page`) |
| T9a Row | local, its file is not here | double click | `58463`, `20708` | "Unable to play" (unconfirmed) | Same | matches (walk: `the_song_that_is_here_plays_and_the_other_one_says_why_not`) |
| T10 Row | playing | double click | `58463`, `84850` | Starts it again from the beginning. Only the button in front of the song pauses it | Same | matches (walk: `t10_two_clicks_on_the_row_that_plays_start_it_again`) |
| T11 Row | any | two double clicks within 300 ms | `20708` | Second is ignored | Same | matches (walk: `t11_throttle_double_play_per_row`) |
| T12 Link or button in a row | any | double click | `20708` | Row does not play | Same | matches (walk: to write) |
| T13 Row | Ctrl or Shift held | double click | `20708` ✓ | Does not play | Same | matches (walk: to write) |
| T14 Row | cannot be played | double click | `20708` | "Unable to play" message | Same | matches (walk: `t14_unavailable_row_shows_message`) |
| T15 Row | artist blocked, hidden here | double click | `20708` | Message with Undo | Same | matches (walk: `t15_hidden_row_offers_undo`) |
| T16 Row | explicit, blocked in the settings | double click | `20708` | Opens the explicit content window | Same | matches (walk: `t16_disabled_explicit_content_opens_prompt`) |
| T17 Row | locked episode, book | double click | `20708` | Paywall or the book page | Same | matches (walk: `t17_locked_episode_and_book_do_not_start_playback`) |
| T18 Row | any | Ctrl click | `44392` ✓ | Adds or removes it | Same | matches (walk: `shift_ctrl_middle_and_right_click_keep_row_identities`) |
| T19 Row | something selected | Shift click | `44392` ✓ | Selects the range, keeps rows chosen with Ctrl | Same | matches (walk: `shift_ctrl_middle_and_right_click_keep_row_identities`) |
| T20 Row | not selected | right click | `72415` ✓ | Selects it, song menu | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |
| T21 Row | several selected | right click on one | `64047` ✓ | Keeps them, menu for all | Same | matches (walk: `shift_ctrl_middle_and_right_click_keep_row_identities`) |
| T22 Empty part of a row | long page | middle click | `20708` | No handler, starts autoscroll | Same | matches (walk: `a_middle_press_on_a_row_scrolls_its_list`) |
| T23 Row | any | hover | `58463` ✓ | Play in the number cell, `+`, `...` | Same | matches (walk: `t23_more_button_opens_the_song_menu`) |
| T24 Hide | playlist of Spotify, radio | click | `58463` | Hides, 7 s message with Undo | Same | matches (walk: `t24_hide_in_editorial_playlist_has_seven_second_undo`) |
| T25 Play in the number cell | any | click | `58463` ✓ | Plays, pauses | Same | matches (walk: to write) |
| T26 `+`, green check | song | click | `21639` | Saves with message, opens the sheet | Same | matches (walk: to write) |
| T27 Number cell | playing | none | `58463` ✓ | Moving bars, still when the window has no focus | Same | matches (walk: `t27_bars_stop_when_window_loses_focus`) |
| T28 Row | focused | Up, Down | `32440` ✓ | Moves focus and selection | Same | matches (walk: `track_rows_music_pages_and_menus_walk`, `row_arrows_select_cells_and_only_space_plays_and_only_once`) |
| T29 Row | focused | Shift+Up, Shift+Down | `32440` ✓ | Extends the selection | Same | matches (walk: `track_rows_music_pages_and_menus_walk`, `row_arrows_select_cells_and_only_space_plays_and_only_once`) |
| T30 Row | focused | Left, Right | `32440` ✓ | Moves over the cells | Same | matches (walk: `t30_horizontal_arrows_move_cell_focus`) |
| T31 Row | focused | Enter | `32440`, `72415`, `20708`, `46904` | Nothing. Neither the list nor its rows listen to it | Same | matches (walk: `t31_enter_does_not_play_the_focused_row`) |
| T32 Row | focused | Space | `49552` | Plays or pauses the player | Same | matches (walk: `t32_space_on_focused_row_toggles_player`) |
| T33 List | any | Ctrl+A | `46904` ✓ | Selects all | Same | matches (walk: `liked_rows_use_library_mutations_and_support_select_all`) |
| T34 Rows | selected | Ctrl+C | `46904` ✓ | Copies the links | Same | matches (walk: `liked_rows_use_library_mutations_and_support_select_all`) |
| T35 Rows | selected, own | Ctrl+X | `46904` | Copies and removes | The same, with the question of T36. The links are copied after a yes, so Cancel leaves the clipboard as it was | differs: by design (walk: `track_rows_music_pages_and_menus_walk`) |
| T36 Rows | selected, own | Delete, Backspace | `46904` ✓ | Removes without asking | One song goes at once. More than one only after a question, because nothing brings them back | differs: by design (walk: `a_whole_playlist_goes_only_after_a_question`, `one_song_goes_at_once`) |
| T37 Rows | selected, other people's | Delete | `46904` | Nothing | Same | matches (walk: to write) |
| T38 Rows | selected | Escape | `46904` | `Escape` clearing tracklist selection is not documented with module in `docs/spec/track-row.md` | Clears the selection | official side unconfirmed (O3) |
| T39 Selected rows | several | drag | `20708` ✓ | Drags all of them | Same | matches (walk: to write) |
| T40 Row | not selected | drag | `20708` | Drags it, selection stays | Same | matches (walk: `t40_drag_unselected_row_preserves_prior_selection`) |
| T41 Column title | playlist, Liked Songs | click | `46904` ✓, `80282` | Sorts, reverses, back to the own order | Same | matches (walk: `t41_a_column_title_sorts_up_then_down_then_not_at_all`) |
| T42 Column title | list | right click, chevron | `46904` ✓ | Opens the column menu, stays open | Same | matches (walk: `t42_column_picker_stays_open_and_updates_visibility`) |
| T43 Line between columns | list | drag, Left, Right | `46904` ✓ | Changes the width, 10 px a press | Same | matches (walk: `t43_column_drag_and_keyboard_preserve_grid_width`) |
| T44 Row | `?highlight=` | open | `20708` ✓ | Scrolls to it, selects and focuses it | Same | matches (walk: `t44_highlight_selects_and_focuses_the_scrolled_row`) |
| T45 Column titles | scrolled | none | `46904` ✓ | Stay under the top bar | Same | matches (walk: `scrolled_playlist_pins_column_controls_under_topbar`) |
| T46 Date added | playlist | none | `51234` ✓ | In Liked Songs, recent rows showed a number of hours, days or weeks followed by “ago”, with a singular unit for one. Older rows showed an abbreviated month, day, comma and four-digit year. | Same | matches (walk: `a_song_was_added_some_time_ago_or_on_a_day`) |

## Playlist and Liked Songs

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| PL1 Cover, title | own | click | `51234` ✓ | Opens "Edit details" | Same | matches (walk: `playlist_actions_and_edit_request`) |
| PL2 Cover, title | other people's | click | `51234` | Nothing | The cover opens the large picture | differs: by design, `covers_open_from_everywhere` |
| PL3 Cover, title | any | right click, drag | `51234` ✓ | Playlist menu, drags it | Same | matches (walk: `pl3_cover_and_title_have_the_menu_and_can_be_dragged`) |
| PL4 Owner | any | click | `51234` ✓ | Profile | Same | matches (walk: `pl4_the_owner_leads_to_the_profile`) |
| PL5 Play | any | click | `73617` ✓ | Plays, pauses | Same | matches (walk: `playlist_actions_and_edit_request`) |
| PL6 Preview picture | has one | click | `73617`, `80752` ✓ (shown) | Opens the watch feed | Opens the clips (`watchFeedEntity`) with save, queue, copy link, wheel and keys, without sound | differs: no sound (walk: `pl6_a7_ar6_watch_feed_opens_navigates_saves_queues_and_closes`) |
| PL7 Shuffle | any | click | `73617` ✓, `70598`, `18163` | Off, on, smart. For this playlist alone, also while nothing or something else plays | Same, see [list-shuffle.md](spec/list-shuffle.md) | matches (walk: `the_button_of_a_page_works_while_nothing_plays`) |
| PL8 Save | other people's | click | `73617` ✓ | Saves, message | Same | matches (walk: `pl8_save_a_foreign_list`) |
| PL9 Download | any | click | `73617` | Downloads | Not there: gravify downloads nothing | missing |
| PL10 Invite collaborators | own | click | `73617`, `95863`, `92799`, `40074` | Requests a `CONTRIBUTOR` permission grant, copies `…?pt=<token>`, shows "Link copied to clipboard" | Same (action bar button and header `+` circle) | matches (walk: `pl10_and_m17_inviting_copies_a_link`) |
| PL11 More | any | click, right click | `73617`, `38086`, `47200` | Playlist menu on a click. A right click does nothing | Same | matches (walk: `pl11_more_opens_the_menu_of_the_list`) |
| PL12 Search in playlist | any | click, Ctrl+F | `73617` ✓ | Opens the field and focuses it | Same | matches (walk: `large_playlist_filter_and_sort_include_the_last_page`) |
| PL13 Search in playlist | text | Escape | `73617` ✓ | Clears and closes | Same | matches (walk: `pl13_escape_clears_and_closes_the_search`) |
| PL14 Search in playlist | rows selected | typing | `51234` | Clears the selection | Same | matches (walk: `pl14_typing_into_the_search_drops_the_selection`) |
| PL15 Search in playlist | row selected in the result | clear | `51234` ✓ | Scrolls back to the selected row | Same | matches (walk: `pl15_clearing_the_search_scrolls_back_to_the_selected_row`) |
| PL16 Sort and view | menu open | choose | `73617`, `29243` | A sort closes the menu, a view leaves it open | Same | matches (walk: `pl16_a_view_leaves_the_menu_open_and_an_order_closes_it`) |
| PL17 Row | own, own order | drag before or after | `29700` ✓ | Moves it. Upper half before, lower half after | Same | matches (walk: `edit_a_playlist_by_row_uid`) |
| PL18 List | own, sorted by a column | drop | `58463`, `20708` | No line between the rows, they take nothing. The page around them does and adds at the end (`39976`, `51234`) | Same | matches (walk: `pl18_a_sorted_list_takes_songs_only_at_its_end`) |
| PL19 List | own | Ctrl+V | `51234` | Inserts after the last selected row, at most every 500 ms | Same | matches (walk: `edit_a_playlist_by_row_uid`) |
| PL20 Search field at the top | focused | Ctrl+V | `51234` | Goes into the field | Same | matches (walk: `paste_into_global_search_never_changes_the_open_playlist`) |
| PL21 Recommended: row | own | double click | `51234` | Plays | Same | matches (walk: `pl21_and_pl23_a_recommended_song_plays_and_its_artist_is_a_link`) |
| PL22 Recommended: Add, Refresh | own | click | `51234` ✓ | Adds the song, loads others | Same | matches (walk: `empty_playlist_offers_search_and_recommendations`) |
| PL23 Recommended: artist | own | click | `51234` | Artist page | Same | matches (walk: `pl21_and_pl23_a_recommended_song_plays_and_its_artist_is_a_link`) |
| PL24 Bar at the top | scrolled | click on play | `58906` ✓ | Plays, pauses | Same | matches (walk: `pl24_pl25_a15_ar22_the_bar_at_the_top_plays_and_its_title_stands_for_the_page`) |
| PL25 Bar at the top: title | scrolled | right click, drag | `58906` ✓ | Menu, drags it | Same | matches (walk: `pl24_pl25_a15_ar22_the_bar_at_the_top_plays_and_its_title_stands_for_the_page`) |
| PL26 Liked Songs: play, shuffle, search, sort | any | click | `6388` ✓ | As in a playlist, with its own shuffle | Same | matches (walk: `pl26_liked_songs_play_shuffle_search_and_sort`) |
| PL27 Liked Songs: genre chip | any | click, click again | `6388` ✓ | Filters, shows all again | Same | matches (walk: `liked_tags_filter_the_whole_collection`) |
| PL28 Liked Songs: list | dragging songs | drop | `6388`, `58463` | Nothing. Only the entry in the sidebar takes songs | Same | matches (walk: `pl28_the_page_of_liked_songs_takes_no_songs`) |
| PL29 Liked Songs: Find songs | empty | click | `6388` | Empty Liked Songs renders a "Find songs" link to `/search` (Browse) | Same | matches (walk: `pl4_playlist_owner_opens_profile_and_empty_liked_finds_songs`) |
| PL30 Mix button | own playlist | click | `71860` | Turns mixing on or off; asks before clearing non-custom sort; turns shuffle off for that playlist once accepted, whether it plays or not | Same | matches (walk: `owner_mix_button_toggles_and_confirms_sort`) |
| PL31 Mix button | other people's playlist | click | `68418`, `68984` | Toggles AutoMix on non-mixed playlists; shows active green dot | Same | matches (walk: `foreign_mix_button_and_context_menu_toggle`) |
| PL32 Playlist menu: Turn on/off mix | other people's playlist | click | `71310`, `1655` | Toggles AutoMix or listener opt-out (absent on own playlists per `71310`) | Same | matches (walk: `foreign_mix_button_and_context_menu_toggle`) |
| PL33 Sort menu and column headers | mixed playlist | click | `29700`, `70020`, `80282` | Disables non-custom sorts and column-header sorting; offline disables Mix | Same | matches (walk: `mixed_playlist_disables_non_custom_sorts_and_offline_mix`) |
| PL34 Play | foreign mixed playlist with custom transitions, Shuffle on | click | `6918`, `73617` | Shows one-shot shuffle confirmation modal; Turn off shuffle disables Shuffle | Same | matches (walk: `foreign_mixed_playlist_play_warns_when_shuffle_is_on`) |
| PL35 Columns: BPM, Key, Waveform | playlist column menu | click | `51234`, `29700`, `82378` | Toggles Waveform column and separates mixed/standard defaults for BPM, Key, Waveform | Same | matches (walk: `mixed_playlist_shows_bpm_key_waveform_columns_and_key_notation_menu`) |
| PL36 Key notation menu | Key column header | click | `74806`, `21850`, `69582` | Persistent menu toggles Camelot and Standard notations; at least one stays checked | Same | matches (walk: `mixed_playlist_shows_bpm_key_waveform_columns_and_key_notation_menu`) |
| PL37 Waveform column | mixed playlist with Waveform enabled | hover, click | `15250`, `80791`, `11222` | Fetches waveforms on demand, shows 1 s hover timestamp tooltip, click seeks | Same | matches (walk: `mixed_playlist_shows_bpm_key_waveform_columns_and_key_notation_menu`) |
| PL38 Transition row (40 px) | mixed playlist | hover, click | `82736`, `29700`, `79601` | Play transition button seeks to `start_a - 3 s`; chip opens Edit Transition or blocked feedback | Same | matches (walk: `mixed_playlist_shows_40px_transition_rows_and_handles_clicks`) |
| PL39 Edit Transition: presets, ingredients, curves, sliders | Edit Transition panel | click, drag | `33069`, `9032` | Updates presets, ingredient menus, overlap slider, and dragged/preset curves with Undo/Redo; Saving… settles on answer | Same | matches (walk: `edit_transition_panel_edits_presets_curves_saves_and_guards_unsaved_changes`, `mixing_polish_hides_empty_mix_shows_added_by_waveforms_ingredient_menu_curve_drag_and_full_view`) |
| PL40 Edit Transition: unsaved changes | Edit Transition panel dirty | click Close, Mix off, chip, panel, or leave | `33069`, `77093` | Opens Discard changes modal before Close, Mix off, another chip, another panel, or leaving the playlist | Same | matches (walk: `edit_transition_panel_edits_presets_curves_saves_and_guards_unsaved_changes`, `edit_transition_unsaved_guards_chip_panel_and_leaving_playlist`) |
| PL41 Edit Transition: Save on foreign playlist | non-editable mixed playlist | click Save | `33069` | Opens Duplicate Mix modal; confirming duplicates playlist with override | Same | matches (walk: `edit_transition_panel_on_foreign_playlist_opens_duplicate_dialog_on_save`) |

## Album

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| A1 Cover | any | click | `35145` ✓ | Opens the large picture | Same | matches (walk: `album_opens_cover_and_switches_density`) |
| A2 Large picture | open | Escape, press outside, `×` | `35145` ✓ | Closes | Same | matches (walk: `album_opens_cover_and_switches_density`) |
| A3 Cover, title | any | right click, drag | `35145` ✓ | Album menu, drags it | Same | matches (walk: `a3_a4_cover_and_title_of_an_album`) |
| A4 Title | any | click | `35145` | Nothing | Nothing | matches (walk: `a3_a4_cover_and_title_of_an_album`) |
| A5 Artist | any | click | `35145` ✓ | Artist page | Same | matches (walk: `a5_a6_a10_artist_play_shuffle_and_more_of_an_album`) |
| A6 Play, Shuffle | any | click | `35145` ✓ | Plays, pauses. Shuffle on, off, for this album alone | Same | matches (walk: `a5_a6_a10_artist_play_shuffle_and_more_of_an_album`) |
| A7 Preview picture | has one | click | `35145`, `80752` ✓ (shown) | Opens the watch feed | Opens the clips (`watchFeedEntity`) with save, queue, copy link, wheel and keys, without sound | differs: no sound (walk: `pl6_a7_ar6_watch_feed_opens_navigates_saves_queues_and_closes`) |
| A8 Save | not saved, saved | click | `35145` ✓ | Saves, removes, message | Same | matches (walk: `a8_save_an_album_and_take_it_out_again`) |
| A9 Download | any | click | `35145` ✓ (shown) | Downloads | Not there: gravify downloads nothing | missing |
| A10 More | any | click | `35145` ✓ | Album menu | Same | matches (walk: `a5_a6_a10_artist_play_shuffle_and_more_of_an_album`) |
| A11 View | menu open | choose | `35145`, `29243` ✓ | List, compact. Menu stays open | Same | matches (walk: `a11_a_view_leaves_the_menu_of_an_album_open`) |
| A12 Song, `?highlight=` | from a link | open | `15786` ✓ | Scrolls to it and marks it | Same | matches (walk: `album_deep_link_reveals_a_hidden_track`) |
| A13 "1 more release" | other editions | click | `8750` ✓ | Menu with the editions | Same | matches (walk: `a13_the_other_editions_open_from_the_keyboard`) |
| A14 More by the artist | any | click on the title | `35145` | Discography | Same | matches (walk: `a14_more_by_the_artist_leads_to_the_discography`) |
| A15 Bar at the top: play, title | scrolled | click, right click, drag | `58906` ✓ | Plays, album menu, drags it | Same | matches (walk: `pl24_pl25_a15_ar22_the_bar_at_the_top_plays_and_its_title_stands_for_the_page`) |
| A16 Pre-save | not released | click | `15786` | Saves for the release, button changes | Same | matches (walk: `prerelease_buttons_follow_release_time`) |
| A17 Listen now | just released | click | `15786`, `17554` | After release time passes, renders "Listen now" navigating to the released album | Same | matches (walk: `prerelease_buttons_follow_release_time`) |
| A18 Cover | `/prerelease/:id` | click, drag | `15786` | Prerelease cover has a context menu only (no click to enlarge, not draggable) | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |

## Artist

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| AR1 Banner | has a banner | click | `85637` ✓ | Nothing (switch off) | Nothing | matches (walk: `ar1_ar2_ar4_the_banner_and_the_listeners_do_nothing_and_the_name_stands_for_the_artist`) |
| AR2 Name | any | right click, drag | `85637` ✓ | Artist menu, drags it | Same | matches (walk: `ar1_ar2_ar4_the_banner_and_the_listeners_do_nothing_and_the_name_stands_for_the_artist`) |
| AR3 Badge | verified | click | `43395` ✓ | Opens the badges window | Same | matches (walk: `artist_follow_badges_and_popular`) |
| AR4 Monthly listeners | any | click | `85637` ✓ | Plain text | Same | matches (walk: `ar1_ar2_ar4_the_banner_and_the_listeners_do_nothing_and_the_name_stands_for_the_artist`) |
| AR5 Play | any | click | `85637` ✓ | Plays the popular songs | Same | matches (walk: `ar5_ar7_ar10_play_shuffle_and_more_of_an_artist`) |
| AR6 Preview picture | has one | click | `85637`, `80752` ✓ (shown) | Opens the watch feed | Opens the clips (`watchFeedEntity`) with save, queue, copy link, wheel and keys, without sound | differs: no sound (walk: `pl6_a7_ar6_watch_feed_opens_navigates_saves_queues_and_closes`) |
| AR7 Shuffle | any | click | `85637` ✓ | On, off, for this artist alone | Same | matches (walk: `ar5_ar7_ar10_play_shuffle_and_more_of_an_artist`) |
| AR8 Follow | any | click | `85637` ✓ | Follows, unfollows | Same | matches (walk: `artist_follow_badges_and_popular`) |
| AR9 Allow to play this artist | blocked | click | `85637` ✓ | Unblocks, play and Follow return | Same | matches (walk: `ar9_unblocking_brings_play_and_follow_back`) |
| AR10 More | any | click | `85637` ✓ | Artist menu | Same | matches (walk: `ar5_ar7_ar10_play_shuffle_and_more_of_an_artist`) |
| AR11 Popular: See more | more than 5 | click | `85637` ✓ | 10 rows, back to 5 | Same | matches (walk: `artist_follow_badges_and_popular`) |
| AR12 Liked Songs card | has liked songs | click | `85637` | `/artist/:id/saved` | Same | matches (walk: `ar12_ar13_the_cards_beside_the_popular_songs`) |
| AR13 Upcoming release, Artist pick | has one | click | `85637` | Goes to the entry | Same | matches (walk: `ar12_ar13_the_cards_beside_the_popular_songs`) |
| AR14 Artist pick | music video | click on the cover | `85637` | Plays the video, opens the panel | Same | matches (walk: `ar14_a_music_video_as_pick_plays_and_shows`) |
| AR15 Discography chip | any | click | `85637` ✓ | Changes the shelf, "Show all" follows | Same | matches (walk: `ar15_ar16_the_chips_change_the_shelf_and_show_all_follows`) |
| AR16 Show all | shelf | click | `85637` ✓ | Full list of the shelf | Same | matches (walk: `ar15_ar16_the_chips_change_the_shelf_and_show_all_follows`) |
| AR17 Concert row | on tour | click | `85637`, `46334`, `33927` | `/concert/:id` inside the program | Same: line-up, tickets, venue and similar events, see [Concerts](spec/concerts.md). The name of the venue leads to the map, there is no page of a venue. Look `unconfirmed` | matches (walk: `ar17_a_concert_has_a_page`, `ar17_a_concert_shows_its_tickets_line_up_and_venue`, `ar17_the_place_opens_the_map`, `ar17_the_line_up_leads_to_the_artist_and_the_next_concert`) |
| AR18 View all upcoming concerts | on tour | click | `85637`, `33927` | `/artist/:id/concerts` | Same: the concerts near the account and the others, from their own request, see [Concerts](spec/concerts.md#all-concerts-of-an-artist). Look `unconfirmed` | matches (walk: `ar18_all_concerts`, `ar18_all_concerts_of_an_artist_come_from_their_own_request`, `ar18_an_artist_without_concerts_leads_to_all_events`) |
| AR19 About card | any | hover, click | `85637` ✓ | Grows to 1.01, opens the About window | Same | matches (walk: `artist_about_opens_and_closes`) |
| AR20 About window: arrows, links | open | click | `85637` | Next picture, opens the browser | Same | matches (walk: `ar20_links_of_the_about_window_open_the_browser`) |
| AR21 About window: Report | open | click | `85637` | Opens the report page | None | official side unconfirmed (switch `enableReportArtistAbout` is off by default) |
| AR22 Bar at the top: play, name | scrolled | click, right click, drag | `58906` ✓ | Plays, artist menu, drags it | Same | matches (walk: `pl24_pl25_a15_ar22_the_bar_at_the_top_plays_and_its_title_stands_for_the_page`) |
| AR23 Discography: filter | any | choose | `85637` ✓ | Replaces the address | Same | matches (walk: `discography_switches_mode_and_replaces_filter`) |
| AR24 Discography: sort, view | menu open | choose | `85637`, `29243` ✓ | Date, name, list, grid. Every choice closes the menu: unlike the one of a playlist it keeps the default of its menu component | Same | matches (walk: `ar24_ar25_the_discography_sorts_and_leads_to_albums`) |
| AR25 Discography: cover, title | list | click | `85637` | Album | Same | matches (walk: `ar24_ar25_the_discography_sorts_and_leads_to_albums`) |
| AR26 Concerts: Change location | any | click | `85637`, `43618` | Window with a place search, the current place, recent places and a confirmation | Same, also from `/concerts`, there with the distance, see [Concerts](spec/concerts.md#change-location). Without "Use current location". Saving and clearing the place ran against made up answers only. Look `unconfirmed` | matches (walk: `ar26_another_place_and_distance_go_into_the_address`, `ar26_places_are_reached_with_the_keyboard_and_remembered`, `ar26_the_place_of_the_account_is_changed_after_a_question`, `ar26_the_place_of_the_account_is_cleared`, `ar26_the_page_of_an_artist_changes_the_place_of_the_account`) |
| AR27 Concerts: Browse all events | any | click | `85637` ✓, `32532` | `/concerts` | Same: feed, days, genres, distance and the window for several concerts of one artist, see [Concerts](spec/concerts.md#live-events). A venue opens the map, there is no page of one, and no "See all". A failure can be tried again. Look `unconfirmed` | matches (walk: `ar27_the_feed_shows_shelves_groups_and_venues`, `ar27_a_weekend_goes_into_the_address_and_out_again`, `ar27_days_are_chosen_in_a_calendar`, `ar27_genres_are_chosen_in_a_window`, `ar27_days_go_on_with_load_more`) |

## Address of a song

The desktop client has no song page, see [Address of a song](spec/track.md).

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| G1 Song address | paused or nothing loaded, this computer is the active device | open | `58870`, `6150`, `57476`, `41171` ✓ | The album takes the place of the address, the row is marked and in the middle, the song plays from the album | Same | matches (walk: `g1_a_song_address_opens_its_album_and_plays_the_song`) |
| G2 Song address | something plays, or another device is active | open | `41171` | The album opens, the music goes on | Same | matches (walk: `g2_a_song_address_leaves_what_plays_alone`) |
| G3 Song address | a music video, a song without an album | open | `57476` | Video: album of its song, otherwise the first artist, and only the video plays. No album: nothing | Same | matches (walk: `g3_a_video_opens_its_artist_and_a_song_without_an_album_nothing`) |

## Show, episode, audiobook, author

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| E1 Show: cover | any | click | `69127` ✓ | Opens the large picture, not draggable | Same | matches (walk: `e1_show_artwork_opens_without_dragging`) |
| E2 Show: title | any | right click, drag | `69127` ✓ | Show menu, drags it | Same | matches (walk: `e2_show_title`) |
| E3 Show: Follow, `...` | any | click | `69127` ✓ | Follows (disabled offline), show menu | Same | matches (walk: `e3_offline_follow_and_more`) |
| E4 Show: bar at the top | scrolled | click | `69127` ✓ | Title only, no play button | Same | matches (walk: `e4_search_and_sticky_menu`) |
| E5 Show: See more, topic, rating | any | click | `69127` ✓ (shown) | Whole text, topic page, rating window | Same | matches (walk: `e5_description_rating_and_topic`) |
| E6 Show: trailer | has one | click on play | `69127` ✓ | Plays, title green | Same | matches (walk: `e6_trailer`) |
| E7 Show: filter, sort, search | any | choose, type | `69127` ✓ (shown) | All, unplayed, in progress. Newest, oldest. Live filter | Same | matches (walk: `e7_sort_filter_and_mark_an_episode`, `e4_search_and_sticky_menu`) |
| E8 Episode row | show page | click | `69127` | Goes to the episode | Same | matches (walk: `e8_episode_row_opens`) |
| E9 Episode row | show page | click on play | `69127` | Plays, pauses | Same | matches (walk: `e9_episode_play_pause`) |
| E10 Episode row | show page | right click, drag | `69127` | Episode menu, drags it | Same | matches (walk: `e10_episode_row_menu_and_drag`) |
| E11 Episode: cover | own picture | click | `16730` ✓ | Opens the large picture | Same | matches (walk: `e11_episode_cover`) |
| E12 Episode: title | any | right click, drag | `16730` ✓ | Episode menu, drags it | Same | matches (walk: `e12_episode_title`) |
| E13 Episode: show name | any | click | `16730` | Show page | Same | matches (walk: `e13_show_link`) |
| E14 Episode: play | started before | click | `16730` ✓ | Goes on where it stopped | Same | matches (walk: `e14_resume_after_report`) |
| E15 Episode: save, download, `...` | any | click | `16730` ✓ (shown) | Your Episodes, download, menu | Your Episodes, menu | differs: no download (walk: `e15_save_and_menu`) |
| E16 Episode: tabs | transcript, chapters | click | `16730` ✓ | Switches, scrolls back to the tabs | Same | matches (walk: `e16_switch_tabs_after_scroll`) |
| E17 Episode: time in the text | playable | click | `16730` | Seeks there | Same | matches (walk: `e17_description_timestamp`) |
| E18 Episode: transcript time, chapter row | playable | click | `16730` | Seeks there | Same | matches (walk: `e18_transcript_and_chapter_times`) |
| E19 Episode: See all episodes | any | click | `16730` | Show page | Same | matches (walk: `e19_see_all_episodes`) |
| E20 Episode | `?t=90` | open | `16730` ✓ | Plays from there, `t` leaves the address | Same | matches (walk: `e20_deep_link_seeks_only_the_requested_episode_once`) |
| E21 Book: cover, title | any | click, right click, drag | `69127` ✓ | Large picture, book menu, drags it | Same | matches (walk: `e21_book_cover_and_title`) |
| E22 Book: play, save, download, `...` | bought or included | click | `69127` | As named | Play, save, menu | differs: no download (walk: `e22_book_actions`) |
| E23 Book: sample | has one | click | `69127` ✓ (shown) | Plays the sample | Same | matches (walk: `e23_resume_sample_author_and_chapter_actions`) |
| E24 Chapter row | bought or included | double click, play button | `69127` | Plays, pauses | Same | matches (walk: `e24_chapter_play_and_double_click`) |
| E25 Chapter row | bought or included | right click | `69127` | Chapter menu | Same | matches (walk: `e25_chapter_menu`) |
| E26 Chapter address | any | open | `16730` | Goes on to the book | Same | matches (walk: `e26_no_tabs_without_content_and_chapters_redirect`) |
| E27 Author page | any | any | `52001` ✓ | Author header with Follow and More, Audiobooks list with save, book action, More and play controls, then About | Same | matches (walk: `e27_author_header_follow_menu_and_books`) |

## Home and cards

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| C1 Shortcut card | any | click | `60272` ✓ | Goes to the page | Same | matches (walk: `c1_shortcut_opens_playlist`) |
| C2 Shortcut card | any | double click | `60272` | No own handler | Same | matches (walk: `c2_double_clicking_a_shortcut_opens_once`) |
| C3 Shortcut card | playlist, album, episode, book | click on play | `60272` ✓ | Plays, pauses. Not on show and author | Same | matches (walk: `c3_shortcuts_separate_play_menu_and_navigation`) |
| C4 Shortcut card | any | right click, drag | `60272` ✓ | Entity menu, drags it | Same | matches (walk: `c4_shortcut_menu_and_drag`, `extra_interaction_parity_walks`) |
| C5 Shortcut card | any | hover | `60272` ✓ | Lighter, page color follows | Same | matches (walk: `c5_hover_changes_the_gradient_and_leaving_restores_it`) |
| C6 Shortcut card | episode, new episode | long hover on cover, dot | `60272` | Show name, "New episode" | Same | matches (walk: `c6_episode_cover_and_badge_have_delayed_tips`) |
| C7 Chip | not chosen | click | `52036` ✓ | `/home?facet=…`, sub chip appears | Same | matches (walk: `c7_home_facets_expand_and_collapse`) |
| C8 Chip | chosen | click | `52036` ✓ | Back to `/` | Same | matches (walk: `c8_chosen_chip_returns_to_root`) |
| C9 Card | any | click | `61637` ✓ | Goes to the page | Same | matches (walk: `c9_shelf_card_opens_playlist`) |
| C10 Card | any | double click | `61637` | Goes there once | Same | matches (walk: `c10_double_clicking_a_shelf_card_opens_once`) |
| C11 Card | playable | click on play | `61637` ✓ | Plays, page stays | Same | matches (walk: `c11_shelf_card_play_stays_on_home`, `shelf_arrows_reveal_more_cards_and_play_does_not_navigate`) |
| C12 Card | show, author, user, genre | hover | `61637` | No play button | Same | matches (walk: `c12_shows_have_no_card_play_control`) |
| C13 Card | any | right click, Alt+J | `61637` ✓ | Entity menu | Same. None on Liked Songs and Your Episodes | matches (walk: `c13_card_menu_from_mouse_and_keyboard`, `a_card_menu_can_be_opened_from_the_keyboard_and_tab_returns_to_the_page`) |
| C14 Card | any | drag | `61637` | Drags it | Same | matches (walk: `extra_interaction_parity_walks`) |
| C15 Card | any | middle click | `4969` ✓ | Middle click on a Home episode card left the route unchanged. Ctrl click also stayed on the shelf. | Nothing | matches (walk: `nav_search_and_history_controls_walk`) |
| C16 Card | focused | Enter | `61637` | Goes to the page | Same | matches (walk: `c16_enter_opens_focused_card`) |
| C17 Card | focused | arrows, Home, End | `61637` ✓ | On a focused Home shelf row, Down and Up moved to the next and previous cards. Right entered its button and Left returned to the row. End and Home selected the last and first rows. | Same | matches (walk: `c17_shelf_arrows_enter_and_leave_the_card_button`) |
| C18 Shelf title, Show all | any | click | `61637` ✓ | Full list, or Recents | Same | matches (walk: `c18_shelf_title_and_show_all_open_the_same_section`, `recents_filter_play_open_and_scroll`) |
| C19 Arrows of a shelf | more cards | click | `61637` ✓ | One page on | Same | matches (walk: `c19_arrows_page_forward_and_back`, `shelf_arrows_reveal_more_cards_and_play_does_not_navigate`) |
| C20 Big card: preview | feed card | hover, click | `61637` | Plays a muted preview on hover, pauses on leave, and toggles an unmuted preview on click | The silent picture, the words of an episode and the waves under the pointer. No button, because there is no sound | differs: no sound (walk: `c20_the_silent_preview_and_its_words_leave_the_player_paused`, `c22_and_c20_home_watch_and_preview_animate_canvas_while_paused`) |
| C21 Big card: save, `...` | feed card | click | `61637` | Saves, menu | Same | matches (walk: `c21_feed_card_save_and_menu`) |
| C22 Watch feed card | has one | hover, click | `61637` | Plays the loop, opens the feed | Plays the loop while the music rests, opens a viewer with save, queue, wheel and keys, without sound. It has the cards of the section only (`watchFeedView` has no recording) | differs: no sound, no further clips (walk: `c22_watch_requests_canvas_on_hover_and_opens_a_keyboard_viewer`, `c22_and_c20_home_watch_and_preview_animate_canvas_while_paused`) |
| C23 Section page | from Show all | any | `1435` ✓ | Grid of the cards, no more loaded on scroll | Same | matches (walk: `c23_home_show_all_stops_after_page_zero`) |

## Search page

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| X1 Browse tile | Browse | click | `45262` ✓ | Genre page. No play button, no menu | Same | matches (walk: `x1_browse_tiles_have_no_player_or_context_menu`) |
| X2 Category chip | results | click | `45262` ✓ | Changes the list, replaces the address | Same | matches (walk: `x2_category_changes_replace_history_and_page_while_scrolling`) |
| X3 Song row | All | click | `45262` ✓ | Album with the song marked, plays it | Same | matches (walk: `x3_search_keeps_shelves_between_results_and_opens_the_matching_album`) |
| X4 Other row | All | click | `45262` ✓ | Goes to the page | Same | matches (walk: `x4_artist_opens_from_all`) |
| X5 First row | All | double click | `45262` | No own handler | Same | matches (walk: `x5_top_result_double_click_opens_once`) |
| X6 Song row | Songs | double click | `45262` | Plays | Same | matches (walk: `x6_double_click_song_plays_it`) |
| X7 Play, save, `...` | any row | click | `45262` ✓ (shown) | Plays, saves, menu | Same | matches (walk: `x7_play_save_and_menu_leave_results_open`) |
| X8 Row, card | any | right click, drag | `45262` | Entity menu, drags it | Same | matches (walk: `x8_results_and_cards_open_menus_and_drag`, `extra_interaction_parity_walks`) |
| X9 `/search/recent` | any | open | `49179` ✓ | Searches for the word "recent" | Same | matches (walk: `x9_search_empty_and_literal_recent`) |

## Profile

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| U1 Picture | own | click | `87752` | "Profile details" and the file window | Same | matches (walk: `u1_avatar_uses_the_shared_picker_and_a_clean_save_does_not_submit`) |
| U2 Picture | other people's | click | `87752` | Nothing | Same | matches (walk: `u2_foreign_avatar`) |
| U3 Name | own | click, hover | `87752` | "Profile details". Tooltip "Edit details" | Same | matches (walk: `u3_edit_details_tooltip_and_dialog`) |
| U4 Name | other people's | click | `87752` | Nothing | Same | matches (walk: `u4_foreign_name`) |
| U5 Picture, name, bar at the top | any | right click | `35814` | User menu without "Edit profile" | Same | matches (walk: `u5_context_menu_excludes_edit`) |
| U6 Followers, Following | any | click | `87752` | List of the people | Same | matches (walk: `u6_follower_and_following_links`) |
| U7 Settings | own | click | `87752` | `/preferences?highlight=publish_new_playlists` | Same | matches (walk: `u7_settings_link`) |
| U8 Follow | other people's | click | `87752` | Follows, disabled offline | Same | matches (walk: `u8_follow_disabled_offline`) |
| U9 `...` | own, other people's | click | `35814` | Edit profile, Copy link. Follow, Block, Report, Copy link | Same | matches (walk: `u9_own_and_foreign_actions`) |
| U10 Profile details | open | Enter, Escape, press outside | `87752` | Saves, closes, closes | Same | matches (walk: `u10_profile_enter_escape_and_outside`) |
| U11 Shelves | any | click on card, Show all | `87752` | Page, full list | Same | matches (walk: `u11_show_all_and_card`) |

## Lyrics and Cinema

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Y1 Line | timed lyrics | click | `57716` ✓ | Seeks and resumes | Same | matches (walk: `line_seek_and_scroll_away`) |
| Y2 Line | window just got the focus | click | `57716` | Ignored for 50 ms | Same | matches (walk: `y2_y3_a_line_is_underlined_and_ignores_the_click_that_brings_the_window_to_the_front`) |
| Y3 Line | timed lyrics | hover | `57716` ✓ | Underlined | Same | matches (walk: `y2_y3_a_line_is_underlined_and_ignores_the_click_that_brings_the_window_to_the_front`) |
| Y4 Line | timed lyrics | double, right, middle click | `57716` | Nothing of its own | Same | matches (walk: `cinema_escape_and_navigation_close_walk`) |
| Y5 Line | lyrics without times | click | `57716` | Nothing | Same | matches (walk: `static_missing_and_failed_lyrics`) |
| Y6 Text | following | wheel, scrollbar | `57716` ✓ | Stops following, "Sync" appears | Same | matches (walk: `line_seek_and_scroll_away`) |
| Y7 Sync | scrolled away | click | `57716` ✓ | Follows again | Same | matches (walk: `line_seek_and_scroll_away`) |
| Y8 Text | no lyrics, error | none | `57716` | Message | Same | matches (walk: `static_missing_and_failed_lyrics`) |
| Y9 Cinema: Artwork, Lyrics | open | click | `58870` ✓ | Switches | Same | matches (walk: `now_playing_expands_lyrics_and_returns_to_the_page`) |
| Y10 Cinema | open | Escape | `58870` | Closes | Same | matches (walk: `cinema_escape_and_navigation_close_walk`) |
| Y11 Cinema: title, artist | open | click, right click | `58870` | Link and menu as in the player bar | Same | matches (walk: `y11_cinema_uses_the_player_title_and_artist_links`) |
| Y12 Cinema | full screen | Escape | `58870` | Leaves full screen | Same | matches (walk: `player_bar_opens_cinema_and_fullscreen_without_navigating`) |
| Y13 Cinema | open | page changes through search or the right panel | `58870` | Closes in expanded panel mode; behavior in standard Cinema mode is not documented in `docs/spec/global-shell.md` | Closes Cinema on navigation | official side unconfirmed (O22) |

## What's New and Your Updates

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| B1 What's New: chip | any | click, `×` | `75295` ✓ | Filters, shows all again | Same | matches (walk: `b1_whats_new_filters_and_clear`) |
| B2 What's New: row | any | click, play, save, `...` | `75295` | Page, plays, saves, menu | Same | matches (walk: `b2_whats_new_navigation_play_save_and_menu`) |
| B3 What's New: banner | shown | click, `×` | `75295` | Home with a filter, hides it | Same | matches (walk: `b3_banner_links_and_persistent_dismissal`) |
| B4 What's New: Try again | error | click | `75295` | Loads again | Same | matches (walk: `b4_failed_feed_can_retry_and_empty_feed_has_filters`) |
| B5 Your Updates: row | not read | click | `58870`, `59429` | Marks an unread update read locally, converts its URI to an internal path and navigates there | Same | matches (walk: `b5_notification_time_read_transition_navigation_and_close`) |
| B6 Your Updates | empty | none | `59429` ✓ | "You're all caught up" | Same | matches (walk: `b6_empty_updates`) |
| B7 Track change message | window not in front | click, Skip | `Spotify.dll` | Shows the window, skips | Same (`gravify-app/src/windows/toast.rs`). That Windows shows it needs a real desktop | matches (walk: `a_click_on_it_shows_the_window_and_skip_skips`, `a_toast_needs_every_condition`) |

## Settings

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| I1 Search field | any | typing, Escape | `63757` ✓ | Filters at once, clears | Same | matches (walk: `i1_filter_is_immediate_empty_and_escape_restores_all`) |
| I2 `?highlight=` | from a link | open | `63757` ✓ | Scrolls to the control and focuses it | Same | matches (walk: `i2_highlight_centers_and_focuses_the_requested_control`) |
| I3 Switches | any | click, Space | `63757` ✓ | Applies at once | Same | matches (walk: `i3_switch_click_and_keyboard_update_immediately`) |
| I4 Lists | any | choose | `63757` ✓ | Applies at once | Same | matches (walk: `i4_selects_apply_immediately_and_skip_disconnected_outputs`) |
| I5 Proxy, storage place | changed | click on "Restart app" | `63757` | Restarts | Same. A new language needs no restart here (`the_language_changes_every_page_at_once_and_the_service_is_asked_again`) | matches (walk: `i5_restart_after_proxy_and_storage_changes`) |
| I6 Zoom | any | click on a step, a picture, Reset | `63757` ✓ | 70 to 130 %, back to 100 % | Same | matches (walk: `i6_seven_zoom_steps_thumbnails_and_reset`) |
| I7 Crossfade | on, off | drag | `63757` | Applies on release, dimmed when off | Same | matches (walk: `i7_crossfade_only_commits_on_release_and_stays_visible_while_off`) |
| I8 Normalize volume | off | none | `63757` | Volume level is disabled | Same | matches (walk: `i8_volume_level_requires_normalisation`) |
| I9 Equalizer | on | drag, preset, Save, Reset | `63757` | Switches to "Custom", saves a name | Same | matches (walk: `i9_equalizer_drag_preset_save_and_reset`) |
| I10 Clear cache | any | click | `63757` | Asks first | Same. gravify has no downloads to remove | matches (walk: `i10_storage_requires_confirmation_and_rechecks_availability`) |
| I11 Add a source, change storage place | any | click | `63757` | Folder window | Same | matches (walk: `i11_folder_pickers_and_source_toggles`) |
| I12 Disabled control | locked | hover, focus | `63757` | Tooltip with the reason | Same | matches (walk: `i12_disabled_reason_on_hover_and_keyboard_focus`) |
| I13 Private session | on | none | `63757` | Three visibility switches are disabled | Same | matches (walk: `i13_private_session_temporarily_disables_three_settings`) |

## Context menus

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| M1 Menu | opened with the pointer or Alt+J | none | `15412` ✓ | Focus on the menu itself | Same | matches (walk: `submenu_keyboard_search_escape_and_share`, `menus_start_on_the_container_and_wrap_and_return_to_the_page`) |
| M2 Menu | open | Down, Up | `15412` ✓ | Next entry, goes round at the ends | Same | matches (walk: `menus_start_on_the_container_and_wrap_and_return_to_the_page`) |
| M3 Menu | open | Enter, Space | `15412` ✓ | Carries out the entry | Same | matches (walk: `extra_interaction_parity_walks`) |
| M4 Entry with submenu | focused | Right, Enter | `15412` ✓ | Opens it | Same | matches (walk: `submenu_keyboard_search_escape_and_share`) |
| M5 Submenu | open | Left, Escape | `15412` ✓ | Closes it, focus on its entry | Same | matches (walk: `submenu_keyboard_search_escape_and_share`) |
| M6 Entry with submenu | any | hover | `15412` ✓ | Opens it. Crossing a second entry closes it after 60 ms | Same | matches (walk: `submenu_keyboard_search_escape_and_share`) |
| M7 Menu | open | Escape, press outside | `15412` ✓ | Closes, focus back on the control | Same | matches (walk: `menus_start_on_the_container_and_wrap_and_return_to_the_page`, `extra_interaction_parity_walks`) |
| M8 Menu | open | Tab | `15412` ✓ | Closes | Same | matches (walk: `a_card_menu_can_be_opened_from_the_keyboard_and_tab_returns_to_the_page`) |
| M9 Copy link | menu open | hold Alt, click | `48429` ✓ | "Copy Spotify URI", message | Same | matches (walk: `m9_alt_turns_the_link_into_the_address_for_the_program`) |
| M10 Menu | open | single letter | `48429`, `51760` | Carries out the entry with that letter | Same (hints shown and dispatched) | matches (walk: `menu_keys_choose_only_entries_of_the_open_context`) |
| M11 Find a playlist | submenu | typing, Left, Escape | `15412` ✓ | Filters, moves the cursor, closes | Same | matches (walk: `submenu_keyboard_search_escape_and_share`) |
| M12 New playlist | submenu | click | `15412` | Makes a playlist with the songs | Same | matches (walk: `m12_a_new_playlist_gets_the_songs`) |
| M13 Song | any | entries | `35083` ✓ | List of `context-menus.md` §2 | Same entries in the same order. The taste profile entry is disabled until its state is known | matches (walk: `song_menu_order_depends_on_context_permissions_and_timer`) |
| M14 Several songs | any | entries | `64047` ✓ | Queue, Liked Songs, playlist, remove | Same | matches (walk: `multi_selection_and_liked_songs_have_their_own_menus`, `shift_ctrl_middle_and_right_click_keep_row_identities`) |
| M15 Local file | any | entries | `11826` | Add to playlist, Remove from playlist (if uid), Save/Remove Liked Songs, Add to queue, Remove from queue (if uid) | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |
| M16 Album | any | entries | `31638` ✓ | List of §5 | Same list, without Download | differs: no Download |
| M17 Playlist | own | entries | `1655` ✓ | List of §6 | Same list, without Download | differs: no Download (walk: `pl10_and_m17_inviting_copies_a_link`) |
| M18 Playlist | other people's | entries | `1655` ✓ | List of §6 | Same list with Report enabled where `abuseReportingEnabled` is set and the list is no chart (whether it is enabled there in the running client is unconfirmed); without Download, and Leave playlist stays absent (Esperanto `SetMemberPermission`, no HTTP recording) | differs: no Download, Leave playlist is absent (walk: `report_entries_match_official_client_surfaces`) |
| M19 Liked Songs | any | entries | `1655` ✓ | Queue, Download | Queue | differs: no Download (walk: `l50_liked_songs_has_queue_and_local_files_has_no_menu`) |
| M20 Artist | any | entries | `884` ✓ | Follow, Don't play, pin, radio, Report, Share | Same list with radio and Report (enabled online) | matches (walk: `report_entries_match_official_client_surfaces`) |
| M21 Show | any | entries | `28568` ✓ | Show action menu showed Follow (F), Share (S). S focused Share. Hover revealed Copy link and Embed without key labels. | Follow and Share for the unpinned page menu | matches (walk: `e3_offline_follow_and_more`, `extra_interaction_parity_walks`) |
| M22 Episode | any | entries | `24639` ✓ | Add to playlist (P), Add to Your Episodes (L), Add to queue (Q), Download, Mark as finished, Share (S). | Same list, without Download | differs: no Download |
| M23 Audiobook | any | entries | `936` ✓ | Add to playlist (P), Add to Your Library (L), Mark as finished, Rate this audiobook, Download, Share (S), Report. | Same list with Mark as finished, rating and Report; without Download | differs: no Download (walk: `m23_audiobook_mark_as_finished_and_report`) |
| M24 Chapter, author | any | entries | `82730`, `52001` ✓ | Right click on a locked chapter and on the author link showed no menu. Author menu has Follow (F), Report (`enableReportAudiobookAuthors` live `true`), Share (S). Unlocked chapter unconfirmed. | Locked chapter has no menu; unlocked chapter has Queue; author page has Follow, Report, Share | matches (walk: `restricted_chapters_do_not_play_or_open_a_menu`, `e27_author_header_follow_menu_and_books`, `report_entries_match_official_client_surfaces`) |
| M25 Folder | any | entries | `7773` | Rename, Delete, Pin/Unpin, Create playlist, Create folder, Move to folder, Play/Pause when non-empty | Same | matches (walk: `library_and_player_bar_controls_walk`) |
| M26 User | other people's | entries | `35814` ✓ | Follow, activity, Block, Report, Copy link | Same | matches (walk: `m26_user_menu_and_activity_toggle`) |
| M27 Concert | any | entries | `20434` | Pin, Share, not interested | Same: Pin event in Your Library, Share with "Copy link to Concert", Not interested in this event or this artist with Undo. "Not interested" stands behind a flag whose live value is not known. No "Flag an issue", also behind a flag | matches (walk: `m27_the_menu_pins_shares_and_says_no`, `m27_saving_an_event_shows_at_once_and_is_undone_when_refused`) |
| M28 Delete, Make private, Remove | own playlist | click | `97471` ✓ | Asks first | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |

## Windows inside the program

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| W1 Any | open | Escape, press outside, `×` | `574` ✓ | Closes, focus back | Same | matches (walk: `song_menu_opens_credits_and_escape_restores_the_page`) |
| W2 Any | open | Tab, Shift+Tab | `574` ✓ | Stays inside | Same | matches (walk: `queue_confirmation_traps_tab_and_explicit_content_opens_settings`) |
| W3 Question | open | none, Enter | `811` ✓ | Focus on the confirming button | Same | matches (walk: `queue_confirmation_traps_tab_and_explicit_content_opens_settings`, `space_accepts_the_default_confirmation_but_shift_tab_can_cancel_it`) |
| W4 Edit details | open | none | `97471` ✓ | Name selected when opened from the title, not when opened from the menu | Same | matches (walk: `the_title_opens_the_editor_with_its_name_selected_and_a_change_is_not_lost_at_once`, `the_menu_opens_the_editor_without_a_selected_name`) |
| W5 Edit details | changed | Escape twice | `97471` | First warns, second drops the change | Same | matches (walk: `the_title_opens_the_editor_with_its_name_selected_and_a_change_is_not_lost_at_once`) |
| W6 Edit details | changed | Enter | `97471` | Saves | Same | matches (walk: `the_title_opens_the_editor_with_its_name_selected_and_a_change_is_not_lost_at_once`) |
| W7 Edit details: picture | own | click, menu | `97471` | Choose, remove. Wrong files give a message in the window | Same | matches (walk: `a_closed_dialog_and_each_wrong_file_say_so`) |
| W8 Rename folder | open | Enter, empty name | `97471` | Saves. Empty name cannot be saved | Same | matches (walk: `w8_a_folder_needs_a_name`) |
| W9 Delete playlist | it is open | confirm | `97471` | Confirming deletion of the open playlist navigates to `/` with replace | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |
| W10 Add to playlist sheet | text in the search | Escape twice | `21639` ✓ | Clears the text, then closes | Same | matches (walk: `change_opens_checked_sheet_and_dirty_edits_survive_an_outside_press`) |
| W11 Add to playlist sheet | changed | press outside | `21639` | Stays open | Same | matches (walk: `change_opens_checked_sheet_and_dirty_edits_survive_an_outside_press`) |
| W12 Credits: name | open | click | `97471` ✓ | Goes to the artist, closes | Same | matches (walk: `credits_link_only_the_artists_of_the_song`) |
| W13 Embed | open | color, size, Copy | `97471` | Changes the code, copies it | Same | matches (walk: `w13_the_embed_code_follows_the_choices_and_is_copied`) |
| W14 Keyboard shortcuts | open | Ctrl+/, `?`, Escape | `97471` ✓ | Closes | Same | matches (walk: `track_rows_music_pages_and_menus_walk`, `the_layout_section_is_reachable_and_help_can_be_dismissed`) |
| W15 Explicit content | open | click | `97471` | Settings, "Not now" | Same (opened by explicit blocked track double-click) | matches (walk: `t16_disabled_explicit_content_opens_prompt`, `queue_confirmation_traps_tab_and_explicit_content_opens_settings`) |
| W16 Quick search | Ctrl+K | typing, arrows, Enter | `58870` ✓ | Finds and opens | Same | matches (walk: `w16_quick_search_navigates_a_result_with_arrows_and_enter`) |

## Messages and tooltips

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| TT1 Message | shown | click | `92611` | Clicking a toast dismisses it via `closeSnackbar` | Same | matches (walk: `toast_dismissal_and_modal_backdrop_do_not_fall_through`, `offline_and_toasts_stay_visible_over_dialogs`) |
| TT2 Message | "Change", "Undo" | click | `92611` | Carries it out, closes | Same | matches (walk: `tt2_change_opens_the_saved_item_and_retires_the_notification`, `tt4_undo_restores_the_hidden_artist_or_song_in_its_own_context`) |
| TT3 Message | any | wait | `92611` ✓ | 5 s, 7 s with a button, at most 3, none twice | Same | matches (walk: `toasts_stack_dismiss_and_expire_without_focus`) |
| TT4 Message | hide song, block artist | click on the entry | `35814` | Message with Undo | Same | matches (walk: `tt4_undo_restores_the_hidden_artist_or_song_in_its_own_context`) |
| TT5 Tooltip | any button | hover, keyboard focus | `66144` ✓ | After 200 ms, a click hides it | Same | matches (walk: `toolbar_tips_wait_flip_and_stay_closed_after_click`) |
| TT6 Banner | offline | click | `49914` | "You're offline", explains | Same | matches (walk: `tt6_offline_status_stays_at_the_recorded_position_and_explains_itself`) |

## Keyboard shortcuts

Shortcuts of a single surface are listed there.

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| K1 Play, pause | no text field | Space | `49552` ✓ | Plays, pauses, no repeat when held | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`) |
| K2 Next, previous | any | Ctrl+Right, Left | `Spotify.dll` | Skips | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`) |
| K3 Seek | any | Shift+Right, Left | `Spotify.dll` | 5 s, 15 s for episodes | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`, `episodes_use_fifteen_seconds_and_five_hundredths`) |
| K4 Volume | any | Ctrl+Up, Down | `Spotify.dll` | One step | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`) |
| K5 Shuffle, repeat | any | Ctrl+S, Ctrl+R | `Spotify.dll` | Changes them | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`) |
| K6 Like | playing | Alt+Shift+B | `49552` | Saves, removes the song | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`) |
| K7 Speed | episode | Shift+`.`, Shift+`,` | `49552` ✓ | 0.05 a press | Same | matches (walk: `episodes_use_fifteen_seconds_and_five_hundredths`) |
| K8 Subtitles | video | Shift+C | `49552` | On, off | Same | matches (walk: `long_video_titles_move_only_on_hover_and_scrubbing_requests_a_frame`) |
| K9 Back, forward | any | Alt+Left, Right | `49552` ✓ | As the buttons | Same | matches (walk: `history_hubs_panels_and_mouse_buttons`) |
| K10 Home, Liked Songs, Recents | any | Alt+Shift+H, S, Y | `49552` ✓ | Go there | Same | matches (walk: `history_hubs_panels_and_mouse_buttons`) |
| K11 Playing context | any | Alt+Shift+J | `49552` ✓ | Goes there and marks the song | Same | matches (walk: `playback_keys_obey_permissions_and_ignore_repeat`) |
| K12 Made for you, new releases, charts | any | Alt+Shift+M, N, C | `49552` ✓ | Go there | Same | matches (walk: `history_hubs_panels_and_mouse_buttons`) |
| K13 Queue, activity, devices | any | Alt+Shift+Q, U, D | `49552` | Open or close the panel | Same | matches (walk: `history_hubs_panels_and_mouse_buttons`) |
| K14 Right panel | any | Alt+Shift+R | `49552` ✓ | Opens, closes | Same | matches (walk: `history_hubs_panels_and_mouse_buttons`, `peek_drag_resize_and_restore`) |
| K15 New playlist, folder | any | Ctrl+N, Ctrl+Shift+N | `Spotify.dll` | Makes one | Same | matches (walk: `native_requests_and_zoom_do_not_scroll`) |
| K16 Settings | any | Ctrl+`,` | `Spotify.dll` | Goes there | Same | matches (walk: `history_hubs_panels_and_mouse_buttons`) |
| K17 Shortcut list | any | Ctrl+/ | `48429` ✓ | Opens the list | Same | matches (walk: `track_rows_music_pages_and_menus_walk`) |
| K18 Shortcut list | no text field | `?` | `48429` | Opens the list | Same | matches (walk: `a_question_mark_in_the_search_field_is_text`) |
| K19 Menu | anything focused | Alt+J | `48429` ✓ | Opens its menu | Same | matches (walk: `a_card_menu_can_be_opened_from_the_keyboard_and_tab_returns_to_the_page`) |
| K20 Log out | any | Alt+Shift+F6 | `48429` | Logs out | Same | matches (walk: `logout_and_exit_commands`) |
| K21 Zoom | any | Ctrl+`+`, `-`, `0` | `Spotify.dll` | Zooms | Same | matches (walk: `native_requests_and_zoom_do_not_scroll`, `zoom_goes_step_by_step_and_stops_at_the_ends`) |

## Middle button scrolling

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Z1 Page | Home, wide space | middle press and release | host ✓ | Stays on, follows the pointer | Same | matches (walk: `middle_click_locks_on_the_page_and_swallows_the_stop_click`) |
| Z2 Page | Home | middle press, move over 15 px, release | host ✓ | Ends on release | Same | matches (walk: `holding_and_dragging_stops_on_release_even_after_returning_to_the_origin`) |
| Z3 Page | scrolling | Escape, left or middle press | host ✓ | Ends, the press does nothing else | Same | matches (walk: `ignore_controls_and_stop_on_escape_focus_loss_or_another_button`) |
| Z4 Page | scrolling | wheel | host ✓ | Goes on | Same | matches (walk: `a_wheel_notch_preserves_locked_motion_at_the_measured_rate`) |
| Z5 Link, button | any | middle press | host ✓ | Does not start | Same | matches (walk: `ignore_controls_and_stop_on_escape_focus_loss_or_another_button`) |
| Z6 Shelf in a page | Home | sideways, up and down | host ✓ | Shelf moves alone once it goes sideways | Same | matches (walk: `shelf_wins_diagonals_and_target_removal_releases_each_axis`) |
| Z7 Page | scrolling | window loses the focus, page changes | host | Implemented in Chromium/CEF host (`Spotify.dll`), not JS; cannot be settled without a live run | Ends | official side unconfirmed (O18) |
| Z8 Sidebar, panels, lyrics, menus | any | middle press | host | Implemented in Chromium/CEF host (`Spotify.dll`), not JS; cannot be settled outside Home without a live run | Library, panels and lists scroll | official side unconfirmed (O18) |

## Window, tray and taskbar

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| WN1 Minimize, maximize, close | any | click | `Spotify.dll` ✓ | As named | Same (`frame.rs` forwards to `HostCommand`) | matches (walk: `navigation_and_window_requests`) |
| WN2 Maximize | Windows 11 | hover | `Spotify.dll` | Native `WM_NCHITTEST` (`HTMAXBUTTON`) Snap layouts; requires live Windows 11 check | `MaximizeRect` reported to host | official side unconfirmed (O19) |
| WN3 Window border | any | drag | `Spotify.dll` ✓ | Resizes, at least 800 x 600 | Same smallest size. The drag itself needs a real desktop | matches (walk: `the_window_never_gets_smaller_than_800_by_600_points`, `physical_edges_take_precedence_and_layout_scales_with_zoom`) |
| WN4 System menu | any | Alt+Space, right click on the bar | `Spotify.dll` ✓ | Opens, with "Hardware Acceleration" | Same (`windows/window.rs` adds "Hardware Acceleration" to system menu). Alt+Space and the open menu need a real desktop | matches (walk: `the_menu_of_the_window_has_hardware_acceleration_above_close`) |
| WN5 Close | "minimize on close" on | click | `Spotify.dll` ✓ | Window hides, keeps playing | Same (`windows/mod.rs` hides to tray) | matches (walk: to write) |
| WN6 Tray icon | any | click, double click, right click | `Spotify.dll` | Nothing, shows the window, menu | One click shows the window already, as on Linux (`windows/tray.rs`; tests `one_click_on_the_icon_shows_the_window_and_the_right_button_opens_the_menu_once`, `every_item_of_the_native_menu_has_its_choice`). The icon and its open menu need a real desktop | differs: one click is enough |
| WN7 Taskbar preview | any | click on a button | `Spotify.dll` | Like, previous, play, next | Same (`windows/taskbar.rs`). That the taskbar shows them needs a real desktop | matches (walk: `keys_and_taskbar_buttons_become_a_press_each`, `four_buttons_follow_the_player`, `a_press_does_what_the_player_allows`) |
| WN8 Media keys, system player | any | press | `18163`, `Spotify.dll` | Control playback, not while a window is open | They control playback (`windows/media.rs`, `windows/now.rs`; tests `seven_buttons_are_handled`, `a_media_key_counts_once`, `a_media_key_for_everybody_is_heard_without_the_focus`, `a_press_does_what_the_player_allows`), with a window open too. The player of Windows needs a real desktop | differs: they also work while a window is open |
| WN9 Browser keys | any | press | `Spotify.dll` | Back, forward | Same (`windows/now.rs`) | matches (walk: `the_browser_keys_go_back_and_forward_through_the_pages`, `keys_and_taskbar_buttons_become_a_press_each`) |
| WN10 `spotify:` link | client is running | open | `Spotify.dll` | The running client shows it | Same (`windows/instance.rs`, `windows/args.rs`). That Windows starts us for a link needs a real desktop | matches (walk: `a_link_from_a_second_start_reaches_the_one_that_runs`, `links_lose_their_tracking_and_bad_ones_are_dropped`) |
| WN11 Jump list | taskbar | right click | `Spotify.dll` | "Recently Played" | Same (`windows/taskbar.rs`). That Windows shows the list needs a real desktop | matches (walk: `an_entry_of_the_list_starts_the_program_with_its_page`, `recents_are_unique_newest_first_and_ten`) |
| WN12 Window title | playing | none | `58870` ✓ | Names what plays, product name while paused | Same | matches (walk: `wn12_native_title_follows_playback_even_in_cinema`, `the_window_is_called_after_what_plays`) |
| WN13 Miniplayer | open | hover, click, Escape | `92997` | Transport, close | Same | matches (walk: `wn13_miniplayer_hover_play_settings_escape_and_close`) |

## Sign-in

| Control | Context | Input | Code | Official result | gravify result | Status |
| --- | --- | --- | --- | --- | --- | --- |
| LG1 Log in | signed out | click | `77476` | Login page of its own | Opens the browser and shows a code | differs: by design |
| LG2 Cancel, open the browser again | waiting | click | none | No such step | Goes back, opens it again | differs: by design |

## To operate

The groups below identify the original questions. Use the table status for the current result. “Pointer” requires
physical input. Synthetic events alone do not settle those gestures.

### Operator pass on 2026-12-29

The isolated client ran off-screen. CDP sent input at 1440×900. The mute watcher polled every 30 ms. The client was
local, paused and at zero volume before the checks. Media URL blocking remained enabled. The player entered an
unpaused state on direct song navigation and redirected to the album. The local guard paused it. No Windows audio
session was verified, so the client was stopped before any intentional playback trial. No account edits, test lists,
clipboard writes, external browser launches or device transfers were made.

| Group | Evidence and remaining work |
| --- | --- |
| O1 | L22 and C15 cover the non-anchor controls. L21 records Ctrl click. For anchors, a late listener suppressed the browser default to prevent window activation. The table records in-page behavior only. External About links remain open. |
| O2 | H5, H10, P49, Q30 and C17 were observed. H5 includes closing Devices. V1 records the partial focus result on Hide. |
| O8, O9, O16 | No test folder or guaranteed private creation path. No existing item was edited. |
| O11 | M21–M24 record the menus in this state. The author menu came from More. Right click on the author link produced no menu. S moved focus to Share. The Copy link entry had no displayed shortcut. No local file, unlocked chapter or test folder was available. |
| O13, O20 | E27 records the visible author controls. B5 verified navigation on a read row only. Song navigation stopped the session. Concert links, the picker, previews, prereleases and empty Liked Songs remain open. |
| O3–O7, O12, O22 | T46 was observed before the stop. The other playback-dependent results remain open. O6 retains the earlier code comparisons separately from the live checks. |

**Read only, no playback**

- **O1 Middle click and Ctrl click on links** (P14, L22, V19, Q17, F6, T8, C15). On one page, middle click then Ctrl
  click: title and artist in the player bar, artist and album in a track row, a card, a sidebar item, a name in the
  queue, an external link in an About window. Note whether nothing happens, the page changes here, a second window or
  the browser opens.
- **O2 Focus** (H5, H10, P49, Q30, C17). Read the focused element after: clicking a card, clicking a sidebar item, Back,
  opening the queue with its button, closing the queue, closing the device list, closing the Now Playing View. Open an
  unknown address and note text and buttons. Press the arrow keys, Home and End on a focused card.
- **O8 Folders** (L33 to L35). Needs a folder made for the test: chevron, click on the row, click on the title, title
  hovered for 1 s, Back.
- **O11 Menus not opened yet** (M15, M21 to M25). Right click on: a folder, a show, an episode, an audiobook, a chapter,
  an author, a local file. Note the entries in order and the letters shown next to them. Press one harmless letter
  (Copy link) to see that letters work.
- **O13 Content pages** (PL29, A17, A18, AR17, AR26, C20, E27). Treat direct song navigation and preview controls as playback.
  - Artist on tour: where does a concert row lead? What does "Change location" open?
  - `/prerelease/:id`: click and drag on the cover, the button after the release.
  - An author page: all controls. Home feed card: does the preview button play?
  - Liked Songs without songs, if an empty test account exists.
- **O20 Your Updates** (B5). Click a row that leads to a page inside the client.

**With playback, muted**

- **O3 Track rows** (T10, T31, T38, T46). Double click on the row that is playing. Focus a row with the arrow keys, press
  Enter, then Escape. Note how the "Date added" column words a
  date. Double click on a dimmed row and on a hidden song, note the message and Undo.
- **O4 Pausing from a cover** (L24). Playing playlist: pause on its cover in the sidebar, on its card, on its shortcut.
- **O5 Queue** (Q5, Q31). Double click on a row that cannot be played. Select a row, click the empty space below and then
  the page.
- **O6 Player bar with rare items** (P6, P9 to P12, P26, P27, P43, P54, no result assumed beyond the code). Chapter,
  local file and music video: click title and byline. Hide on a recommended song. Quality text. Hover and click a chapter
  mark. Drag the volume to 0, then click the icon.
- **O7 Now Playing View** (V6, V13, V24). Header title for an artist's songs and for local files. Click on a video. Click
  on the green check: does the sheet open or is the song removed?
- **O12 Suggestions** (S14, S23). Click a song in the suggestions: which address, does it play? Shift+Enter on a marked
  row.
- **O14 Listening activity** (F8). Play on a friend's avatar, then again to pause.
- **O22 Cinema** (Y13). Open Cinema, click a sidebar item and a link in the right panel. Does Cinema close? Right click on
  title and artist.

**Changes the account, only in lists made for the test**

- **O9 Drag and drop, pointer** (L9, L13, L37, L39, L41, L42, L45, P50, Q25, PL18, PL28). Drop a song on: Create, an own
  playlist, Liked Songs, the Queue button, a sorted own playlist, the Liked Songs page. Drop a playlist on the empty
  sidebar. Hold a song over a sidebar item, a playlist over a chip and over the folder's Back. Drag the Now playing row
  into the queue.
- **O16 Windows and messages** (W9, TT1). Delete the test playlist while it is open, note address and Back. Click on a
  message without a button.

**Needs a second device, the desktop's keyboard, or consent to act on the account**

- **O10 Second device** (P63, V41, D2, D3). Needs a test device, not one in daily use. Choose it, use play, seek and
  volume, take playback back. Note focus and whether the list closes.
- **O17 Native shortcuts** (K2 to K5, K8, K15, K16, K18, K21, N28). Keys that reach the client only from the desktop:
  Ctrl with arrows, S, R, N, comma, plus, minus, 0; Shift with arrows; Alt alone; `?`.
- **O18 Middle button scrolling, pointer** (Z7, Z8). In a playlist, the sidebar, the queue, the lyrics and an open menu.
  Switch windows while it runs. Note the marker and the cursor.
- **O19 Window and shell, pointer** (WN2, WN6, WN7, WN11). Snap layouts, tray icon clicks and menu, taskbar buttons, jump
  list.
- **O15 Jam** (J1 to J6). Starting one creates an invitation link on the account. Only with consent.
- **O21 Settings** (I5, I7 to I13). Controls that restart the client or change stored settings.
