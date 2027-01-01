# Shuffle of each list

The official client has a choice for shuffle for each list by itself, and keeps it with the account. Client 1.3.14.3042.
Smart Shuffle is in [smart-shuffle.md](smart-shuffle.md), the order of the songs in [engine.md](engine.md).

Words used below: **read** is read from a module or from `Spotify.dll`. **live** was seen on 1 January 2027 with the
account of the lab, in nine requests. **unconfirmed** is neither.

## Where it is kept

With the account, on the server. The program keeps a copy on the PC.

| Point | Source | State |
| --- | --- | --- |
| The pages ask the native part, through a service with the two calls for reading and writing the shuffle of an address | `3644`, `18163` | read |
| The native part has a service of the server behind it, `PlaybackSettingsService`, with three kinds of settings: of a device, of a *content* (speed, shuffle, enhancement, skip finished episodes, language of a translation) and of the user | descriptor `playback-settings.proto` in `Spotify.dll` | read |
| It asks for everything that is stored about contents at once, 1000 at most, with five seconds to answer, and keeps it in a cache with a file | the function that uses the address, `playback-settings-storage.proto` | read |
| When something is changed elsewhere the server sends `playback-settings/content-settings-update` | `18163`, `Spotify.dll` | read. That gravify's own connection gets it is `unconfirmed` |
| With more than 1000 entries the server gives the 1000 that were changed last. A new one pushed the oldest out | two answers compared | live |

## Requests

Both go to `https://spclient.wg.spotify.com/playback-settings/spotify.playbacksettings.PlaybackSettingsService/`, as
`POST` with protobuf.

- **`GetAllStoredContentValues`**: field 1, the limit. Answer: field 1 the names and field 2 the settings, as two lists of
  the same length. Settings: field 1 the numbers of the settings, 2 their values, 3 when each was changed. Live.
- **`WriteContentValue`**: field 1 the name, field 2 a setting, repeated. A setting has 1 its number and 2 its value. Live: a
  new private playlist was set to on and the next answer said so. What was kept about it stays when the playlist is
  deleted. No request for taking something out is known.
- **Settings**: 4 is shuffle, a yes or no (field 2 of a value). 5 is the enhancement, a number (field 3): 0 none,
  1 recommendations, which is Smart Shuffle. Both are always written together, as `18163` does.
- **The message**: field 2 the name, field 3 a setting, repeated.

`GetContentSettings`, for single names, is in the descriptor only. No address for it is in the program, so it is not used.

## Names

| List | Name | State |
| --- | --- | --- |
| Playlist | `spotify:playlist:<id>` | recorded, live |
| Album | `spotify:album:<id>` | recorded, live |
| Liked Songs | `spotify:collection:tracks` | recorded, live |
| Artist | `spotify:list:popular-release-segments-main-roles:artist_<id>`, the list that the page of the artist plays. An entry under `spotify:artist:<id>` exists too, and the page does not look at it | recorded, live |
| Local files | `spotify:local-files` | live. Which page writes it is `unconfirmed` |

There are entries for songs, searches, shows and stations as well. gravify leaves them alone. In the recording of
29 December the pages asked 30 times: 16 answers said that shuffle is off and 14 were empty, which the page takes for off
as well.

## What the official client does

| Rule | Source | State |
| --- | --- | --- |
| The button of a page shows the mode of the player if its list is the one that plays, and the choice of the list otherwise | `18163`, `70598` | read |
| A press counts at once. If the list plays, the player is told, otherwise the choice is written. When that fails, the button asks again what is true | `70598`, `18163` | read |
| A list that does not play can always be switched on and off. What the player allows counts for the one that plays | `18163` | read |
| Starting a playlist or Liked Songs looks the choice up and hands it to the player | `18163`, the function that plays | read |
| Albums and artists are handed over without it. The native player has a part that finds out the shuffle by itself | `18163`; names in `Spotify.dll` | read. That it takes the same choice is `unconfirmed` |
| The button in the player bar writes only to the player. The native part then keeps it as the choice of the list | `18163` | `unconfirmed` for the second half |
| Turning mixing on for an own playlist turns shuffle off for that playlist, also while another list plays | `71860` | read |

## gravify

- **One fact.** `App::shuffle_of` says for every button and for every start how a list is shuffled: as the player does it
  while the list plays, and as the account has it otherwise.
- **Loading.** All choices are asked for once after signing in, and again when a page with the button is opened more than
  half an hour later or the connection comes back. The choices of the last time come from `startup.json` with the first
  picture. Nothing waits for them, and a list without a choice is off. At most 1000 are kept.
- **A press** counts at once. For each list one request is on its way at a time; the last press wins. If the server refuses,
  the button goes back and a message says so. Without a connection it waits until there is one again. If gravify is
  closed before that, the choice is lost.
- **The player bar**, the menu, Ctrl+S and the keys of Windows change the list that plays, in the player and as its choice. If
  only the saving fails, the order that is heard stays as it is.
- **Between a press on play and the list**, the button of its page and the one in the bar are about the list that was asked
  for: the player is told, and the choice is that list's.
- **Starting** a list from its page, a row, a card, the search, the library or "Start a Jam" uses its choice, also in an
  order that was sorted or filtered on the page. Such an order begins with its first row, shuffled or not. What has no
  choice, such as a show or single songs, starts in order.
- **On another device** the choice is sent along with the order to play. As long as the choices are not known, and for
  what has none, nothing is sent, and the device decides.
- **In a Jam** a guest who controls the playback changes the player, and not the own choices, and what a guest starts is
  sent without one. The own pages stay free.
- **Smart Shuffle** is kept as the choice of a playlist. It is offered only while the playlist plays, as before.
  Where the account has it for Liked Songs or another list, gravify shows and plays that as shuffle.
- **Not a choice:** the fair shuffle, the podcasts of Home, and what another device does to the player. Nothing of it is
  written.
- **The first start with this.** gravify never kept its one shuffle when it was closed: every start began without it. So
  nothing is taken over. Lists without a choice start in order, as after every start before, and lists that were shuffled
  in Spotify are shuffled here too, which their button shows. The list that was left last comes back as it was shuffled
  when gravify was closed. After the first start with this nobody knows that, and it goes on in order.

Tests: `crates/gravify-api/tests/list_shuffle.rs`, `crates/gravify-state/src/list_shuffle.rs`,
`crates/gravify-lab/tests/list_shuffle.rs`, `a_list_starts_with_its_own_shuffle` in `crates/gravify-engine/src/core.rs`.
`live_check -- shuffle` and `-- shuffle-write` of `gravify-api` are the live requests.
