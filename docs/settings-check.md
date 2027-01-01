# Does every setting do what it says?

Checked on 30 December 2026. "Before" is what the row did on the morning of that day in the build that is given out,
which plays through `BorrowedDeck`. A value that is only stored counts as "nothing", also when a test reads it back.

Verdicts: **works** (it did before), **fixed** (it did not, or not completely, and does now), **removed** (it did nothing and
makes no sense here), **cannot be tested here**, **not part of this check**. "Proof" names tests that look at the effect: samples,
requests, files, what is on the screen. No device was opened, no live request was sent and nothing was changed on the desktop.

Every value goes the same way: `Action::Set` → `crates/gravify-state/src/settings.rs:752` → `Effect::SaveSettings` →
`crates/gravify-app/src/host.rs:331`, which tells the runtime, the tray thread and the engine. That all of them survive a
restart shows `every_setting_of_the_page_survives_a_restart` (`crates/gravify-runtime/tests/pictures_and_settings.rs:623`).
A damaged value costs only itself (`one_damaged_value_does_not_take_the_others_along`; before, one wrong value lost all
settings), a file that is no JSON is set aside, and unknown or missing keys of another version are kept or get their default
(`settings_unknown_fields_survive_…`, `settings_that_cannot_be_read_now_are_not_overwritten`).

Rows for things that a system cannot do are hidden there: exclusive mode, clips and hardware acceleration outside Windows,
the switch for updates in a copy that looks for none, the tray where there is none (`crates/gravify-state/src/settings/rows.rs:65`,
`unavailable_platform_capabilities_hide_their_settings`; exclusive mode and clips stood there without doing anything before).
The code for Linux and macOS was read, not run.

For these the old behaviour was put back for a moment, and the test named in the table failed because of it: app language, reduce
motion, keys in menus, other videos, the names of the fixed lists, the search in Turkish, "Low", crossfade at 0 s, a damaged
value, local files as a list, equalizer above 6 dB, auto-adjust, gapless, maximum volume, cache size, hidden rows. The other
fixes have tests too, but nobody saw those fail: exclusive mode, "Automatic", the lock beside a remote device, playing the
files themselves, zoom 0.

Tests of the page itself are in `crates/gravify-lab/tests/settings.rs`; "lab" below means that file.

## Account, display

| Row | Promise | Before | Kept by | Proof | Verdict |
| --- | --- | --- | --- | --- | --- |
| Login methods | opens the account page | works | `crates/gravify-ui/src/pages/settings.rs:335` | state `login_methods_are_changed_on_the_account_page` | works |
| App language | the interface speaks it | nothing | `crates/gravify-ui/src/lib.rs:135`, `crates/gravify-app/src/host.rs:139`, `crates/gravify-state/src/settings.rs:534` | lab `the_language_changes_every_page_at_once_…`, `the_keys_choose_each_of_the_languages_…`; runtime `requests_ask_in_the_language_of_the_settings`, `only_a_new_installation_starts_in_the_language_of_the_system`; ui `every_language_has_the_gaps_…`, `the_lists_everybody_has_follow_the_language_…`. That the server answers in another language than English is not confirmed | fixed |
| Zoom level, pictures, steps, Reset | everything grows or shrinks | works | `crates/gravify-app/src/host.rs:687` | lab `i6_…`; app `zoom_goes_step_by_step_…`. A damaged 0 made the window empty: `one_damaged_value_…` | works, one fault fixed |
| Reduce motion | nothing slides or grows | no row, nobody set it | `crates/gravify-ui/src/lib.rs:87` | lab `with_reduced_motion_a_page_is_in_its_place_…`, `clips_on_home_…` | fixed (new row) |
| Compact library | narrow rows | works | `crates/gravify-state/src/settings.rs:793` | lab `compact_library_and_friend_activity_…` | works |
| Now playing view | the panel opens on play | works | `crates/gravify-state/src/settings.rs:797` | state `now_playing_closes_without_a_context_and_opens_only_when_asked_to` | works |
| Expanded video view | videos open large | nothing | | A video opens in the panel, and one button makes it large | removed |
| New release announcements | announcements on Home | nothing | | gravify shows no announcements. What's New has the releases | removed |
| Notification on song change | a notification per song | works | `crates/gravify-app/src/windows/thread.rs:578`, `crates/gravify-app/src/windows/toast.rs:27` | app `a_toast_needs_every_condition`; that Windows shows it is not tried here | works |
| … button to the settings of Windows | opens them when Windows blocks us | works | `crates/gravify-app/src/windows/thread.rs:416` | app `permission_comes_from_the_sender_or_the_switch_for_all`. Opening the window of Windows is not tried | cannot be tested here |
| Media overlay | the overlay of Windows and its keys | works | `crates/gravify-app/src/windows/thread.rs:510`, `crates/gravify-app/src/windows/now.rs:252` | app `a_media_key_counts_once` (with and without the overlay). The overlay would appear on the owner's desktop | cannot be tested here |
| See what your friends are playing | the panel opens and closes | works | `crates/gravify-state/src/settings.rs:799` | lab `compact_library_and_friend_activity_…` | works |
| Keyboard shortcuts in context menus | one key per entry, and its letter | nothing | `crates/gravify-ui/src/widgets/menu.rs:273`, `crates/gravify-ui/src/widgets/menu.rs:154` | lab `keys_in_menus_work_in_both_languages_and_can_be_switched_off` | fixed |

## Sound

| Row | Promise | Before | Kept by | Proof | Verdict |
| --- | --- | --- | --- | --- | --- |
| Device | sound comes from it | works | `crates/gravify-engine/src/borrowed.rs:240` | lab `i4_…`, engine `settings_of_the_sound_reach_the_deck_…`. A device is not opened here | cannot be tested here |
| Exclusive mode | nobody else uses the device | nothing | `borrowed/rustify-audio/src/alone.rs:20` | rustify-audio `a_device_of_our_own_gets_every_frame_…` with a device that exists only in the test. If Windows refuses, the sound is shared as before | built; with a real device: cannot be tested here |
| Maximum volume | the volume stays at the top | nothing | `crates/gravify-engine/src/borrowed.rs:121` | engine `the_settings_of_the_sound_reach_the_player` | fixed |
| Streaming quality | the file that is fetched | three of five did something else than their name | `borrowed/rustify-core/src/spclient.rs:116`, `crates/gravify-engine/src/borrowed.rs:34` | rustify-core `every_quality_survives_being_selected`; lab `the_links_row_and_the_quality_…`. "Low" was "Normal" and is gone; "Automatic" was "Very high" and adjusts now; beside a remote device the row changed only this PC and is locked now | fixed |
| Download quality | the file that is kept | nothing | | gravify has no downloads | removed |
| Auto-adjust quality | smaller files on a slow network | nothing | `borrowed/rustify-player/src/slow.rs:29`, `borrowed/rustify-core/src/spclient.rs:126` | rustify-player `a_slow_connection_asks_for_less_and_a_calm_one_for_more_again`. With "Automatic" it always does, and the row is locked: lab `the_links_row_and_the_quality_…` | fixed |
| Volume normalisation | songs are equally loud | works | `crates/gravify-engine/src/deck.rs:19`, `borrowed/rustify-player/src/level.rs:19` | rustify-player `songs_get_equally_loud_…` | works |
| Volume level | how loud that is | works | `crates/gravify-engine/src/deck.rs:19` | the same test; lab `i8_…` | works |
| Equalizer, 22 presets, six bands, save, delete, Reset | the sound changes | above 6 dB nothing more | `borrowed/rustify-audio/src/eq.rs:8` | rustify-audio `a_slider_is_heard_up_to_its_ends`; engine `the_settings_of_the_sound_reach_the_player` (each preset); lab `i9_…`, `equalizer_rejects_…` | works, one fault fixed |
| Mono audio | both sides are the same | works | `borrowed/rustify-audio/src/eq.rs:38` | rustify-audio `mono_plays_the_same_on_both_sides` | works |
| Gapless playback | no pause between songs | nothing, always a pause | `borrowed/rustify-player/src/lib.rs:787`, `borrowed/rustify-audio/src/playback.rs:1383` | rustify-audio `a_joined_song_begins_right_after_the_last_frame`; rustify-player `songs_follow_each_other_without_a_stop_only_when_that_is_wanted` | fixed |
| Automix | transitions of a mixed playlist | works | `crates/gravify-engine/src/core.rs:419` | engine tests of `mix.rs`; lab `playlist_mixing.rs` | works |
| Crossfade, its duration | songs overlap | on at 0 s: nothing | `crates/gravify-engine/src/deck.rs:44`, `crates/gravify-engine/src/borrowed.rs:51` | engine `a_crossfade_takes_at_most_half_of_either_song_…`; lab `i7_…`, `the_links_row_…` (an old 0) | works, one fault fixed |
| Autoplay | similar songs after the end | works | `crates/gravify-engine/src/core.rs:121` | engine `similar_songs_go_on_after_the_last_one`, `without_similar_songs_the_context_waits_at_its_start` | works |
| Shuffle | fewer repeats | works | `crates/gravify-engine/src/queue.rs:130` | engine `fewer_repeats_brings_what_was_heard_later` | works |
| … Learn more | link | works | `crates/gravify-ui/src/pages/settings.rs:300` | lab `links_in_the_text_open_the_browser` | works |
| Include Smart Shuffle | the third way to shuffle | works | `crates/gravify-state/src/app.rs:591` | state `smart_shuffle_honors_the_setting_…` | works |

## Library, content, video

| Row | Promise | Before | Kept by | Proof | Verdict |
| --- | --- | --- | --- | --- | --- |
| Local audio files | in the library, and they play | listed, but silent and without names while playing; until 0.9.2 the library had no row for the list | `crates/gravify-runtime/src/local.rs:95`, `crates/gravify-engine/src/source.rs:102`, `borrowed/rustify-player/src/lib.rs:56` | runtime `local_files_follow_the_settings_and_ask_nobody`; engine `the_songs_of_this_pc_are_a_list_with_names_…`; rustify-audio `files_of_the_listener_play_…` (MP3, MP4, Ogg, FLAC); rustify-player `songs_of_this_pc_play_and_follow_others` | fixed |
| Show songs from: add, switches | those folders | works | `crates/gravify-runtime/src/settings.rs:327` | the same runtime test; lab `i11_…` | works |
| Import | opens the page | works | `crates/gravify-ui/src/pages/settings.rs:336` | lab `links_in_the_text_open_the_browser` | works |
| Allow explicit content | songs are passed over | works | `crates/gravify-app/src/host.rs:348`, `crates/gravify-ui/src/widgets/tracks.rs:828` | engine `explicit_songs_are_passed_over_while_they_are_turned_off` and four more; lab `i12_…` | works |
| Music videos | video or sound only | nothing | | gravify plays the sound of songs that have a video, always | removed |
| Canvas | moving covers | works | `crates/gravify-state/src/settings.rs:798` | lab `canvas_expands_hides_and_falls_back_offline` (`panels.rs`) | works |
| Other videos | clips in the feeds | nothing | `crates/gravify-ui/src/pages/home/watch.rs:13`, `crates/gravify-ui/src/pages/home/previews.rs:84` | lab `clips_on_home_are_not_fetched_when_…` | fixed |

## Visibility (kept by the account)

Tested with recorded answers only.

| Row | Promise | Before | Kept by | Proof | Verdict |
| --- | --- | --- | --- | --- | --- |
| Recently played artists | on the profile | works | `crates/gravify-state/src/settings.rs:566` | api `a_setting_is_written_with_its_own_words`; state `settings_of_the_account_are_read_saved_and_taken_back` | works |
| Followers and following | on the profile | works | `crates/gravify-state/src/app.rs:1061` | api `only_the_changed_privacy_is_named`; state `what_the_profile_shows_is_saved_with_the_account` | works |
| Default playlist visibility | new playlists are public | works | `crates/gravify-state/src/settings.rs:567` | as for artists | works |
| Playlists | on the profile | works | `crates/gravify-state/src/app.rs:1062` | as for followers | works |
| Account privacy | link | works | `crates/gravify-ui/src/pages/settings.rs:229` | lab `links_in_the_text_open_the_browser` | works |
| Private session | | | | | not part of this check |
| Listening activity | friends see it | works | `crates/gravify-state/src/settings.rs:564` | as for artists; lab `i13_…` | works |
| Who can view your activity | all or some | works | `crates/gravify-state/src/settings.rs:565` | api `the_audience_is_not_shared_with_when_it_could_not_be_chosen` | works |
| Connected apps | link | works | `crates/gravify-ui/src/pages/settings.rs:337` | lab `links_in_the_text_open_the_browser` | works |

## Window, storage, network, ours

| Row | Promise | Before | Kept by | Proof | Verdict |
| --- | --- | --- | --- | --- | --- |
| Open automatically | starts with the PC, or minimized | works | `crates/gravify-app/src/windows/registry.rs:70`, `crates/gravify-app/src/windows/mod.rs:485` | app `autostart_writes_the_command_and_takes_it_back` (key of the test), `switches_are_read_and_unknown_ones_ignored`. A sign-in of Windows is not tried | works |
| Close button minimizes | goes to the tray | works | `crates/gravify-app/src/windows/mod.rs:642` | app `the_close_button_hides_the_window_only_when_…` (the decision; no window) | works |
| Open spotify: links with gravify | links open here | works, but no row to reach it | `crates/gravify-app/src/windows/registry.rs:102` | app `links_go_back_to_the_program_that_had_them`; lab `the_links_row_…` | fixed (new row) |
| Hardware acceleration | who draws | works | `crates/gravify-app/src/main.rs:78` | Measured with `gravify-lab --frames`, which opens its device the same way: on, the adapter is the graphics card; off (`RUST_GLASS_SOFTWARE=1`), it is "Microsoft Basic Render Driver". That the start passes the setting on was read, not measured | works |
| Downloads: Remove all | frees the room | nothing | | gravify has no downloads | removed |
| Cache: Clear cache | frees the room | works | `crates/gravify-app/src/host.rs:318`, `crates/gravify-engine/src/songs.rs:13` | engine `clearing_the_songs_leaves_downloads_and_everything_else`; runtime `clearing_the_pictures_…`; lab `i10_…` | works |
| Cache location | another folder | works | `crates/gravify-runtime/src/runtime.rs:11` | runtime `a_chosen_cache_folder_is_used_from_the_next_start_on` | works |
| Cache size | the cache stays below it | code, but no row, and only from the next start on | `crates/gravify-engine/src/borrowed.rs:251`, `borrowed/rustify-core/src/cache.rs:30` | rustify-core `a_smaller_limit_makes_room_at_once_…`; engine `the_settings_of_the_sound_reach_the_player`; lab `i10_…` | fixed (new row) |
| Proxy: type, host, port, name, password | all connections | works | `crates/gravify-api/src/proxy.rs:76` | api `http_sends_the_whole_address_and_the_login`, `socks5_…`, `socks4_…`, `settings_without_a_usable_proxy_do_not_connect_directly`, `the_password_is_unreadable_on_disk`; engine `the_dealer_is_reached_through_the_proxy`; addons `a_chosen_proxy_closes_the_network_for_extensions`; runtime `the_proxy_password_is_kept_but_not_in_the_settings` | works |
| Restart App | restarts | works | `crates/gravify-app/src/windows/mod.rs:504` | lab `i5_…` (asked for); app `the_close_button_…` (not caught by the tray). The restart itself is not tried | works |
| App icon | three choices | works | `crates/gravify-app/src/windows/mod.rs:422` | app `every_built_in_icon_can_be_shown_in_every_size`, `a_png_becomes_a_square_icon`, `the_choice_survives_the_settings`; lab `gravify_icon_cards_and_support` | works |
| Extensions | | | | | not part of this check |
| Lyrics translation (switch) | translates | nothing | | The button beside the lyrics is the switch | removed |
| Lyrics translation (language, services, keys, models) | who translates | works | `crates/gravify-runtime/src/translation/mod.rs:37` | runtime tests of `translation/`; lab `translation.rs` | works |
| Update automatically | looks for new versions and installs them | the same words on systems where gravify cannot replace itself | `crates/gravify-state/src/settings/rows.rs`, `crates/gravify-app/src/updates.rs` | "Check for updates automatically" with a line of its own there: lab `the_settings_promise_no_update_that_this_copy_cannot_make`; app `only_a_copy_with_a_package_and_a_folder_for_it_replaces_itself` | fixed |
| Support gravify | link | works | `crates/gravify-ui/src/pages/settings.rs:341` | lab `gravify_icon_cards_and_support` | works |
| Search of the page | finds rows | in Turkish only the titles of sections | `crates/gravify-state/src/settings/rows.rs:45` | lab `the_language_changes_…`; ui `the_search_finds_turkish_words_with_every_i` | fixed |
