<div align="center">

<img src="assets/icon/gravify.svg" alt="" width="96" height="96">

# gravify

A Spotify client for Windows, Linux and macOS that is a native program, not a web page in a window.

<a href="https://www.patreon.com/loreanxavier"><img src="https://img.shields.io/badge/Support_on-Patreon-f96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Support gravify on Patreon"></a>

<img src="docs/media/demo.gif" alt="An album grows out of its cover on Home, its songs scroll, and the window changes to two other themes" width="100%">

</div>

> [!NOTE]
> I make gravify in my spare time. If you like it, you can support me on [Patreon](https://www.patreon.com/loreanxavier).

gravify has the pages and controls of the Spotify desktop client in the places you know. It is written in Rust and draws
its window itself, without a browser inside.

After a minute on Home, Task Manager shows 33 MB for gravify and 530 MB for Spotify on my PC. [All numbers](#numbers)

I use and test gravify with Spotify Premium. What is known about free accounts is
[further down](#with-a-free-account).

gravify is not affiliated with or endorsed by Spotify.

| | |
| --- | --- |
| <img src="docs/media/home.webp" alt="Home with playlists and albums, the library on the left and the player below"> | <img src="docs/media/playlist.webp" alt="A playlist, with the song that plays in the panel on the right"> |
| Home | A playlist and the song that plays |
| <img src="docs/media/album.webp" alt="An album with its songs"> | <img src="docs/media/lyrics.webp" alt="Lyrics in large letters beside the cover, each line with its translation below"> |
| An album | Lyrics with a translation |

## What it can do

- **Music and more:** Home, Search, your library with folders, playlists, albums, artists, podcasts, audiobooks and concerts.
- **Playing:** queue, shuffle, Smart Shuffle, crossfade, equalizer, playlist mixing, local files and full screen. On
  Windows there is also a miniplayer. Where Spotify has no transition for two songs of a mixed playlist, gravify makes
  one from their tempo, key and shape.
- **Spotify Connect, both ways:** gravify controls your phone or speaker, and your phone controls gravify.
- **Friends:** see what they listen to, and start or join a Jam.

## What is different from the official client

- **Pages open out of what you clicked.** The cover grows into the page and shrinks back when you leave. "Reduce motion"
  in the settings turns this off, and moving covers too.
- **Home is there at once** when you start gravify again: it shows what it had the last time until Spotify answers.
- **Grave**, the face in the icon, is the play button. His eyes are the pause bars. They turn into the
  triangle when you pause. A larger one nods to the beat beside the song and sleeps while it is paused. You can turn
  the larger one off in the settings.
- **The line of the song** shows its shape, thin where it is quiet and thick where it is loud, and the window takes the
  color of the cover that plays. This and Grave as the play button belong to the theme gravify, which a new installation
  starts with. The theme Original looks like the official client.
- **Themes.** Eighteen are included, many with several color schemes. You can edit them, write your own, and import the
  colors of a Spicetify theme. [How themes work](docs/themes.md)
- **Extensions.** Twenty are included, all off until you switch them on: change key and tempo, repeat a part
  of a song, keep the queue as a playlist, sort by tempo or key, choose keys of your own, see what you listened to and
  more. You can add your own in JavaScript. They run in a sandbox
  and ask before they may do anything. [How extensions work](docs/extensions.md)
- **Lyrics** have a place of their own, with a translation below each line if you want one. Where Spotify has none,
  gravify translates on your PC and downloads the language for it first. You can choose an online service instead.
- **Middle click scrolls** everywhere, as in a browser.
- **Updates** come as stable or nightly versions. Nightly gets every change first and can have more faults. If a new
  version does not start, the one before comes back. [How updates work](docs/updates.md)
- **23 languages:** Czech, Danish, Dutch, English, French, German, Hungarian, Indonesian, Italian, Japanese, Korean,
  Norwegian, Polish, Brazilian Portuguese, Romanian, Russian, Simplified and Traditional Chinese, Spanish, Swedish,
  Turkish, Ukrainian and Vietnamese. All but English and Turkish were translated by AI, and nobody who speaks them has
  checked them yet. [Correct a line or report a mistake](docs/languages.md)

<img src="docs/media/grave.gif" alt="The player: Grave nods beside the song and falls asleep on pause, and the line shows the shape of the whole song" width="100%">

<img src="docs/media/themes.webp" alt="The same album page in the themes Ember, Nord and Rosé Pine" width="100%">

| | |
| --- | --- |
| <img width="620" src="docs/media/extensions.webp" alt="The page with the extensions that come with gravify, some of them switched on"> | <img width="230" src="docs/media/miniplayer.webp" alt="The miniplayer with the cover, the title and the controls"> |
| Extensions | Miniplayer |

## With a free account

I use Premium myself, so most of the testing happened with it. One tester with a free account told me that songs of
Spotify play on their PC. That is all I know so far. Files on your PC play without Premium in any case.

When an advertisement plays on your phone or in the Spotify app, gravify shows it as one. It does not skip or mute any.

If something does not work with your free account, please
[tell me](https://github.com/LoreanXavier/gravify/issues/new/choose).

## Install

The downloads for Windows, Linux and macOS are on the [releases page](https://github.com/LoreanXavier/gravify/releases).
At the first start you sign in with your Spotify account in the browser.

### Windows

- `gravify-setup.exe` installs gravify for your user. It needs no administrator rights. Remove it in the settings of
  Windows like any other program. Your settings and your sign-in stay for the next time, see
  [What gravify keeps on your PC](#what-gravify-keeps-on-your-pc).
- `gravify-portable.zip` keeps its settings, its cache and your sign-in in its own folder. The sign-in only works for the
  same Windows user on the same PC. Anywhere else you sign in again.

The files are not signed, so Windows may warn before the first start.

### Linux

For x86-64 PCs. The files are built on Ubuntu 22.04 and need a system that is as new or newer.

- `gravify-0.9.0-x86_64.AppImage` is one file: make it executable and start it.
- `gravify-0.9.0-x86_64-linux.tar.gz` has an `install.sh`, which puts gravify into `~/.local` and the menu of your
  desktop.

gravify stores your sign-in encrypted. The key for it is in the keyring of the desktop, such as GNOME Keyring or KWallet.
Without a keyring you sign in again at each start.

### macOS

macOS 12 or newer, Intel and Apple silicon. Open `gravify-0.9.0-universal-macos.dmg` and drag gravify into Applications.

gravify is not signed by Apple, so macOS blocks the first start. Allow it under System Settings > Privacy & Security with
"Open Anyway". Your sign-in is stored encrypted, with the key in the Keychain.

gravify is new on Linux and macOS and has been tried much less there than on Windows.

## What it does not do

- Download music for listening offline.
- Show music videos. Where Spotify has the song without the video, it plays that.
- Update itself on macOS. It tells you about a new version, and you put it in place.
- On Linux and macOS: show moving covers or the miniplayer, or use a sound device exclusively.
- On macOS: stay in the menu bar when you close the window.

Spotify can change its service at any time. Parts of gravify can then stop working until there is an update.

## What gravify connects to

**Always**

- **Spotify:** `spotify.com`, `scdn.co`, `spotifycdn.com` and `spotify.link`, for signing in, music, pictures and everything
  on the pages. Spotify names the address of each song, podcast and picture, and gravify loads it from there. Some of
  these servers belong to others, for example to the maker of a podcast.
- **GitHub:** `api.github.com`, `github.com` and `githubusercontent.com`, for new versions, at the start and once an
  hour. GitHub learns nothing about your Spotify account. You can switch this off in the settings.

**Only if you switch it on**

- **Lyrics word by word:** `lrclib.net` gets the title, artist, album and length of the song.
- **Another source of lyrics** (*Lyrics and full screen extras* on the Extensions page). Only the one that you choose is
  asked, for the song that plays and the next one. `lrclib.net` gets the title, artist, album and length of the song.
  `lrc.red` gets the code of the recording (ISRC). `music.163.com` (NetEase, in China) and `genius.com` get the title and
  the artist.
- **Translation on your PC:** the language is downloaded once from Mozilla's files at `storage.googleapis.com`. The lyrics
  stay on your PC.
- **Translation by an online service:** `api.mymemory.translated.net`, `api-free.deepl.com`, `api.deepl.com` or the
  LibreTranslate server that you enter gets the lines of the lyrics and the two languages, and your key if the service
  needs one.
- **Extensions of others:** only the servers that you allow for each extension.

gravify has no server of its own and collects nothing about you. Spotify learns what you play, as from its own program.

If the Spotify program is installed, gravify reads its fonts, so that the text looks the same. It only reads them. It
changes none of the files of that program.

## What gravify keeps on your PC

| | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Settings, extensions, what Listening numbers counted | `%APPDATA%\gravify` | `~/.config/gravify` | `~/Library/Application Support/gravify` |
| Your sign-in (encrypted), languages for translations | `%LOCALAPPDATA%\gravify` | `~/.local/share/gravify` | `~/Library/Application Support/gravify` |
| Songs and pictures it loaded, the last Home and library, the log, notes about a crash | `%LOCALAPPDATA%\gravify` | `~/.cache/gravify` | `~/Library/Caches/gravify` |

A portable copy has all of it in the folder `data` beside the program. In the settings, under Storage, you choose how much
room the songs may take, and "Clear cache" empties them, the pictures and the last Home. Signing out deletes the sign-in and
the last Home. Uninstalling on Windows removes the program, the songs and the pictures. The settings and the sign-in stay
until you delete the folders. If you chose another place for the cache in the settings, the songs, the pictures and the last
Home are there, and uninstalling leaves them: use "Clear cache" before.

## Numbers

Measured on one PC: Windows 11, Ryzen 7 7800X3D, GeForce RTX 3090.

**Memory,** 30 December 2026. The page to sign in, window of 1600 × 900, eight seconds after the start. Medians of five
starts, while other builds kept the processor 60 to 90 % busy.

| | |
| --- | ---: |
| Private memory | 69.1 MiB |
| Working set | 60.3 MiB |
| On the graphics card | 32.5 MiB |
| From the start to the window | 376 ms |

**Memory next to the others,** signed in, window of 2560 × 1440, medians of three runs, while builds kept the PC busy.
gravify was measured on 30 December 2026, Rustify 0.2.2 and Spotify 1.3.14 on 29 December. "Task Manager" is the figure
that Windows shows there by default, the private working set.

| MiB | gravify, private | Task Manager | Rustify, private | Task Manager | Spotify, private | Task Manager |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Home, one minute idle | 120 | 33 | 276 | 92 | 687 | 530 |
| After five pages | 135 | 40 | 335 | 99 | 670 | 517 |
| Minimized | 100 | 30 | 275 | 90 | 823 * | 641 * |
| In the tray | 20 | 2 | 203 | 3 | 783 * | 605 * |

\* Music played on another device at that time, and Spotify showed it.

Spotify needs less memory on the graphics card: 19 MiB on Home, gravify 84 and Rustify 211. Memory while music plays has not
been measured again since gravify got its present renderer. [All numbers and how they were taken](docs/bench/baselines.md)

**Frame times,** 30 December 2026. Invented content at 2560 × 1440, drawn without a window, lowest and highest of five
runs. "Own" is what gravify computes for a frame, "whole" adds the wait for the graphics card, which other programs kept
13 to 68 % busy. One frame at 240 Hz is 4.17 ms.

| | Own, median | Own, 99 % below | Whole, median |
| --- | --- | --- | --- |
| A page opens from a card | 1.34 to 1.81 ms | 2.16 to 3.42 ms | 2.40 to 3.43 ms |
| Going back to a card | 1.24 to 1.66 ms | 1.85 to 3.72 ms | 2.10 to 3.20 ms |
| Scrolling | 0.99 to 1.37 ms | 1.44 to 2.31 ms | 1.42 to 2.31 ms |
| A menu | 1.13 to 1.35 ms | 1.35 to 4.40 ms | 1.37 to 2.30 ms |

[All cases and how they were measured](docs/spec/motion.md#what-it-costs)

## Something is wrong?

Open an [issue](https://github.com/LoreanXavier/gravify/issues/new/choose). The form says what is needed. Never attach
`session.json`: it holds your sign-in.

## Build it yourself

You need git, a C compiler and Rust 1.98 or newer, best from [rustup.rs](https://rustup.rs). What else is needed stands
below for each system: install that first. Then get the source, and run the other commands in its folder:

```text
git clone https://github.com/LoreanXavier/gravify
cd gravify
```

A program that is started from `target/release` does not look for updates.

### Build on Windows

The C compiler comes with the Visual Studio Build Tools ("Desktop development with C++"), or with MinGW-w64 and the
`x86_64-pc-windows-gnu` version of Rust.

```text
cargo build --release -p gravify-app
```

The program is then `target\release\gravify.exe`.

### Build on Linux

The names of the packages are those of Ubuntu 22.04, on which gravify is built. The last two are needed to start
it: a Vulkan driver, if your graphics card has none yet, and the keyboard under X11.

```text
sudo apt-get install git build-essential curl pkg-config libssl-dev libasound2-dev libpulse-dev \
  libfontconfig1-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev libxcb1-dev libxkbcommon-dev \
  libwayland-dev mesa-vulkan-drivers libxkbcommon-x11-0
```

In the folder of the source:

```text
cargo build --release -p gravify-app
target/release/gravify
```

To have it in the menu of your desktop, make the archive and install from it:

```text
tools/release-linux.sh
cd target/dist
tar -xzf gravify-*-linux.tar.gz
gravify-*-linux/install.sh
```

With [appimagetool](https://github.com/AppImage/appimagetool) in the `PATH` the script also makes an AppImage.

### Build on macOS

git and the C compiler are in Apple's command line tools:

```text
xcode-select --install
```

In the folder of the source, this makes a disk image for the processor of your Mac and opens it:

```text
tools/release-macos.sh
open target/dist/gravify-*-macos.dmg
```

For one image that runs on Intel and Apple silicon:

```text
rustup target add aarch64-apple-darwin x86_64-apple-darwin
tools/release-macos.sh --universal
```

## License

gravify's own code is under the [GNU GPL, version 3 or later](LICENSE), with an additional permission to combine it with
the PlayPlay module. The data in that module is under CC BY-NC-SA 4.0, which forbids commercial use, so this also holds
for copies of gravify that contain it. [NOTICE.md](NOTICE.md) has the exact words and names the parts
of this repository that others wrote. [THIRD_PARTY.md](THIRD_PARTY.md) has the licenses of everything in the program.

## Credits

- [Rustify](https://github.com/Davidonchik/rustify) inspired gravify. The interface is written from scratch. Parts of the
  engine that plays the music are borrowed from it and are being replaced: about 15,100 lines are left, of 35,266 at the
  start. [Progress](docs/independence.md)
- [rust-glass](https://github.com/MasterKPG/rust-glass) draws the window.
- [Symphonia](https://github.com/pdeljanov/Symphonia) decodes the music.
- [Figtree](https://github.com/erikdkennedy/figtree) is the font where the one of the official client is not installed.
- Grave, the figure in the icon, comes from [gravecord](https://github.com/LoreanXavier/gravecord), my Discord client.

## AI Disclosure

AI coding tools were used in developing and debugging this client. My focus has been on matching the official client and
on how gravify feels: using the builds every day, comparing them with the official client, finding what is wrong and
deciding what to fix and what to do differently.

The translation of lyrics on your PC uses small machine-learning models from Mozilla when you turn it on.

## Support

Patreon is the only way to support gravify: [patreon.com/loreanxavier](https://www.patreon.com/loreanxavier)
