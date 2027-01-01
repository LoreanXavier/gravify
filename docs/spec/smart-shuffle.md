# Smart Shuffle

## What the Windows client asks for

In desktop 1.3.14.3042, modules `23015` and `70598` show the shuffle modes that the platform makes
available. The early menu and later cycle are described in [Now Playing](now-playing-bar.md).
The isolated playback check confirmed the ordinary shuffle toggle and preservation of the current
song. The Smart Shuffle transitions below are from the unpacked modules and **unconfirmed** live.

- Module `18163` looks up eligibility by context. Modules `30108` and `65175` identify metadata
  extension 86 and its two fields, enabled and an optional lens URI. The 29 December recording contains
  enabled answers for seven distinct playlists. The client also handles Liked Songs specially when
  changing the active context. No fixed minimum song count was found in the mode selector. The playlist
  action bar requires a nonempty list and excludes booklists. Eligibility for other contexts, precise
  length limits and the server's mixing rules are **unconfirmed**.
- Modules `63757`, `18163` and `3644` connect the product's Smart Shuffle flag, centralized toggle
  and inverted disable setting. The settings check recorded the control on this build. DSA mode blocks
  Smart Shuffle and module `18163` moves an active Smart session to ordinary shuffle when DSA
  becomes active. A playing device also reports shuffle and context enhancement restrictions.
- Module `18163` sets context shuffling with the recommendation enhancement for an active context.
  Module `47136` distinguishes playlist and collection contexts in the playback and signal paths.
  For an inactive context the platform stores contextual shuffle settings. Playback reports supply
  the mode and enhanced context flag. Switching off clears the recommendation enhancement. The
  Connect handler reads the active device and sends a reset signal for local playback or a context
  outside the active player. An active remote context skips this reset. The recording contains
  shuffle-state bridge calls. The inspected code delegates ordering to the player. It gives no
  reproducible request for the complete mixed queue, skip policy, repeat boundary or final ratio.
- Modules `53669`, `74623` and `24686` distinguish an enhanced recommendation with a positive-color
  sparkle badge. A manually queued copy is excluded. Module `4169` offers playlist addition when
  permitted, a library fallback, and removal with feedback and undo. Removing the playing
  recommendation can skip it. The signal path uses the context or its lens. Exact placement within
  the editable playlist and behavior after an ordinary skip or at end of context are **unconfirmed**.

## Source of suggestions

Modules `59429`, `18163`, `10871` and `7092` use the playlist extender. The 29 December isolated
recording contains six successful POSTs to `/playlistextender/extendp/`. The JSON body carries
`playlistURI`, `trackSkipIDs` (bare IDs) and `numResults`. Five requests asked for 20 results without
exclusions and one asked for 11 with 19 exclusions. Responses contain `recommendedTracks` with
track ID, name, artists, album, artwork, duration in milliseconds and explicit flag. This is the
playlist curation service. Its use as the source of Smart Shuffle in the official player is
**unconfirmed**.

## gravify's local order

For an active playlist gravify requires a positive eligibility response and honors the local
Smart Shuffle preference. It disables the option for a remote active device and while offline.
gravify requests extension 86 through the existing extended metadata HTTP envelope. Only the bridge
response was recorded, so the HTTP mapping is **unconfirmed** live.

gravify uses the playlist extender as a local substitute. It inserts one
suggestion after about three playlist songs, keeps manual queue entries first and leaves the saved
playlist unchanged. An eligible playlist with fewer than three songs gets one at the end. The engine
requests up to 20 candidates at a time. It filters duplicate and previously played items, ignores late
answers after mode and context changes, and falls back to ordinary shuffle on an empty first batch.
After a batch plays, the next request excludes earlier suggestion IDs. A skip advances normally.
Turning the mode off removes pending suggestions and keeps the current item playing. Repeat-all
wraps the mixed list. Otherwise autoplay follows the last row when available.

The queue marks injected rows with a sparkle. The playlist shows them in a separate section below
the saved rows to keep editing and drag positions intact. "Add to playlist" uses the existing
destination picker. "Remove suggestion" affects this local order and skips a current suggestion
when a next item exists.

There are no recommendation feedback writes, or remote device commands. That a playlist keeps its mode is in [list-shuffle.md](list-shuffle.md).
The private player protocol, Liked Songs suggestions and exact product and DSA state synchronization
remain unimplemented. The local replay test decoded 108 tracks across the six recorded responses.
No live account request was made for this work.
