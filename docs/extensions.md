# Extensions

There are two kinds, and the Extensions page (profile menu, or Settings → gravify) has a list for each:

- **Those that come with gravify** are written in Rust and need no permission. All are off until the user turns them on.
- **Those written by others, or by you** are JavaScript in a folder. They run apart from the program and ask first.

## Extensions that come with gravify

| Name | What it does |
| --- | --- |
| Key & tempo | Another key or tempo, from the player |
| Skip songs | Goes past live recordings, remixes, single songs or artists, by rules |
| Sleep timer | Stops the music after some minutes or at the end of the song |
| Jump to playing song | Opens the list that plays, at the song that plays. In the menu of the playing song too |
| Loop a part | A button in the player: the first click is where the part begins, the second where it ends, the third plays the whole song again. Both ends can be moved on the progress line, and a right click on the line sets them too. Only for what plays on this PC. With a crossfade or a mix the part ends before the next song would come in |
| Marks in songs | Named places on the progress line, kept for every song. The flag in the player adds, names and removes them |
| Volume percentage | The volume as a number |
| Lyrics and full screen extras | A panel with options. It opens from the button beside the switch, and from one at the top of the big player. **Size of the lyrics:** 70 % to 150 % of the usual size, in steps of 10 %, in the large view, full screen, the card in the panel and the miniplayer, not in the classic lyrics. The closed card grows with larger lyrics, so that the next line is still seen. **Timing of this song:** shows the lyrics up to 10 seconds earlier or later, in steps of 0.1 seconds, and is kept for the 1,000 songs that were changed last. It is there while a song with timed lyrics plays. **Mode:** Synced lights whole lines, Karaoke lights words where the lyrics have times for them, and says so where they have none. It is also a button on the lyrics, which comes with the pointer. When the extension is turned on for the first time it starts with Karaoke if "Word by word" is on. **In full screen,** and not with the classic lyrics: the lyrics as opened, always or never when it opens, on the left, in the middle or on the right, and below the cover while the window is taller than wide. The player bar, the buttons at the top and the name at the top left are each there always, only while the mouse moves, or never. Escape always leaves full screen, and the Extensions page has the panel too. Below the title: the album, with the day it came out if the page of the album or "Song details" has loaded that. The title, the album and the next song without additions such as "(feat. …)" and "- Remastered", a clock, and the next song always or in the last 10 to 60 seconds, not while one song repeats. **Source of the lyrics:** Spotify alone or LRCLIB, in the panel and from a button on the lyrics. LRCLIB is asked for the song that plays and the next one. This is the only one of these extensions that asks other servers. While it is on it takes the place of *Word by word*, whose choice it starts with. Those of Spotify are shown until it has answered. They stay, with a note, if it has none of the same recording or only ones with worse times. **Mode:** whole lines or single words. **Cover in full screen:** left or right of the lyrics, left, in the middle or right without them, and higher or lower. **Background of full screen:** the colors of the cover, the cover, the picture of the artist (only if gravify has loaded one, otherwise the colors of the cover) or one color. The two pictures can be blurred and made darker, and whatever is too light for white text is darkened. **Start:** full screen can open with the first song, but not when gravify starts in the tray. *Reset to defaults* brings back everything except the timing of songs |
| Queue time | How long the songs in the queue still play |
| Save the queue | Makes a private playlist of the song that plays and of what the queue lists, 80 songs at most. If Spotify stops taking songs in between, a message says that not all are in it. It stays private when the account makes new playlists public. Files of this PC are left out |
| Fair shuffle | A die beside the shuffle button of a playlist, an album or Liked Songs. It loads the rest of the list and plays it in an order where every one is as likely as any other. If a part of the list does not come, it says so and plays nothing. The usual shuffle brings late what was heard lately |
| Full release date | The day an album came out |
| Copy song info | Title and artists from the menu of a song |
| More ways to sort | Plays, tempo and key in the sort menu of a playlist and of Liked Songs. Keys follow the Camelot wheel, so neighbours go well together. Plays are only offered where the rows of the list say them. Tempo and key are asked for in one request, so a list with more than 100 songs whose tempo is not known yet cannot be sorted by them. Songs without a number stand at the end |
| Listening numbers | Hours, plays, songs and artists on this PC, on a page of their own (profile menu, or the Extensions page). Counted here and kept in `listening.json` beside the settings, by a number made from the account, so nobody else who signs in here sees them. A song counts after 30 seconds. Not counted: other devices, private sessions, podcasts, advertisements. One button forgets all of it |
| Copy lyrics | All lyrics of the song that plays, from its menu and from the menu of a line. A right click on a line copies that line or its verse without the extension too, except in the classic view, which gets its menu from it |
| Song details | Release date, label, ISRC, length, plays, tempo and key, from the menu of a song. One request when it is opened, plus one for tempo and key if they are not known yet. A click on a line copies it |
| Remove duplicates | Finds songs that are in a list more than once |
| Discover shortcut | A compass in Your Library opens Discover, including when the sidebar is collapsed |
| Hide podcasts on Home | Only music on Home |
| Your own keys | Twelve commands of the player, each with a key of your own: click on one on the Extensions page and press the key. Letters, signs and function keys, alone or with Ctrl, Alt and Shift. A key that does something in the whole window keeps doing that and is refused. With Vim keys on, your own come first. They rest while you type and while another window is in front |
| Vim keys | Scroll and go back with the keys of vim |

`crates/gravify-state/src/builtin.rs` has the table: the group on the page, a key for the settings, a name and one sentence each. To add one:

1. Add a line to `table!`. The key never changes afterwards.
2. Give it an icon in `icon()` of `crates/gravify-ui/src/extensions/built_in.rs`. The switch on the page is there now.
3. Ask `app.has(BuiltIn::YourOwn)` where it does something, and do nothing else when it is off.

| It wants to | Place |
| --- | --- |
| add to the menu of a song, a playlist or an artist | `built_in::menu` |
| have a button in the player | `IN_PLAYER` in `extensions/built_in.rs`. In a narrow bar key and tempo lose their text first, then the last of them goes first. Each needs another way for that case: the menu of the song, a right click on the progress line, or a tooltip |
| lie on the progress line | `on_line` in the same file |
| do something on a click | a variant of `Intent` in `builtin.rs` |
| react to a song that begins | `App::follow_rules` in `builtin.rs`, called once per song, also while the window is hidden |
| have keys | `built_in::vim` shows how. A key that is typed into a field never arrives there |
| change what a page shows | the page itself, with one `if`. `pages/home.rs` and `pages/album.rs` have examples |
| have options | a field in `BuiltIns`, a variant of `Change`, and rows below the cards, like `rules()`, or for many of them a panel like the one in `extensions/stage.rs` |

It has to do something that can be seen at once, use data that is loaded anyway, and draw nothing that grows with
the length of a list. A single request on a click is fine, one per row or per song that plays is not. Each has a test in `crates/gravify-lab/tests/built_ins.rs`. Nothing that works against ads,
downloads, limits of the account, or plays nobody hears is accepted.

## Write one in JavaScript

Open **Profile → Extensions → Written by others or you → New extension** for an editable starter. Choose **Open folder** to see the files. To run the example below, save both files in a new folder, choose **Install**, and paste the folder path or the path to either file. gravify runs the files in place. Review the permissions and click **Allow**.

### Show the current track

Save this as `manifest.json`.

```json
{
  "id": "example.current-track",
  "name": "Current track",
  "version": "1.0.0",
  "minApiVersion": 1,
  "main": "main.js",
  "permissions": ["playback.read", "ui.commands", "ui.toasts"]
}
```

Save this as `main.js`.

```js
export function activate() {
  gravify.commands.register({
    id: "show",
    title: "Show current track",
    button: "player",
    shortcut: "Ctrl+Alt+Shift+T",
    run() {
      const track = gravify.playback.getTrack();
      gravify.toasts.show({
        message: track ? track.name : "Nothing playing"
      });
    }
  });
}
```

Run **Show current track** on the Extensions page or use the button in the player. Save a change to either file to reload. If you request another permission, the extension stops until the user approves it. Removing the extension forgets the grants and keeps the source files.

### Interface and permissions

- Commands support `button: "player"` or `"navigation"` when space permits. Use **Ctrl+Alt+Shift** and one letter for shortcuts. Other shortcuts are ignored. The first matching extension by ID wins.
- With `ui.menus`, use a target of `track`, `album`, `artist`, `playlist` or `player`. Optional `when` values are `single`, `multiple`, `saved`, `unsaved`, `playing` and `paused`. Playback conditions and player metadata require `playback.read`.
- With `ui.pages`, return a tree of rows, columns, text, buttons, inputs, lists and Spotify images. Handle events in `onAction`. gravify supplies the page banner and Disable button.
- With `theme.write`, register opaque colors. gravify uses the first active theme by extension ID and falls back to built-in colors when text contrast would drop below 4.5 to 1. Permission prompts always use built-in colors.
- Request `net.fetch:example.org` for each exact HTTPS host you need. Redirects, private addresses and Spotify hosts are blocked. While a proxy is entered in the settings, extensions reach no server at all. Use `storage.local` for small persistent values. The first value a callback stores is on the disk when `set` returns, the others when the callback is through, so many at once cost two writes. Extensions run in a separate QuickJS runtime with limits on time, memory and output.

See the [API types](../crates/gravify-ext/gravify.d.ts), [track logger](../examples/extensions/track-logger), [interactive inspector](../examples/extensions/track-inspector) and [theme](../examples/extensions/midnight-theme).