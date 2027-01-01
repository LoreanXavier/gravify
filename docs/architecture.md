# How gravify is put together

```text
            user                                       Spotify
             │                                            │
┌────────────▼────────────┐  Todo: effects   ┌────────────▼─────────────┐
│ gravify-ui              │  and pictures    │ gravify-runtime          │
│ Interface::frame        ├─────────────────►│ carries out effects on   │
│ draws, collects actions │                  │ its own threads          │
│   └─ gravify-state::App │◄─────────────────┤   ├─ gravify-api         │
│      decides            │  Event, picture  │   └─ gravify-engine      │
└────────────▲────────────┘                  └──────────────────────────┘
             │ gravify-app: window, tray, media keys, updater
             │ gravify-lab: no window, made up answers, pictures and walks
```

## One frame

1. The host hands events of the runtime to `Interface::event` and pictures to `Interface::picture`.
2. `Interface::frame` draws everything from `App`. Drawing never changes `App`. What the user did is collected as
   `Action`s, and what the page needs is asked for with `Action::Want` or `Action::WantRows` in every frame.
3. After drawing, the actions go through `App::act`, which changes the state and returns `Effect`s: fetch this, play that,
   change a playlist, copy a text. The next frame shows the new state.
4. The host passes the effects to the runtime and sleeps until there is input, an event, or a time at which something
   changes by itself.

`App` knows no clock, no disk and no network. Time comes in as seconds. That makes every rule testable, and the same
interface runs in the window and in the lab.

## The beat

Grave nods to what is heard, and only the player has the sound. While one of him is drawn nodding, `Interface::nods_to` says
so after the frame, and the host asks `Engine::beat`, which notes that for 2.5 s and gives what is known: the place that is heard,
the speed and the next nods. The thread of the player that decodes listens (`gravify_beat::Ear`) only as long as that note
holds. The answer goes into `Local::beat` before the next frame, and `widgets/groove.rs` asks for the next frame at the
moment when he will look different. No message goes back and forth, and nothing waits.

## Rules for the interface

- A function that draws gets `ui: &mut Ui` and `v: &mut View`. It reads `v.app`, calls `v.act(..)` for what the user did,
  and `v.mark(ui, name, rect)` for everything the lab should find. The name is the `data-testid` of the official client
  where there is one, otherwise its label.
- Colors, sizes and text styles come from `theme`, movement from `motion`, texts from `words::t`, menus from `menus`.
  Pages do not contain numbers for colors, fonts or durations.
- Pages are made of `widgets`. When two pages need the same thing, it becomes a widget.
- Lists only lay out what is visible. Nothing in a frame may take time that grows with the length of a list.
- State that only the interface needs lives in `View::local`. State that another part needs or that survives a restart
  belongs to `App`.
- Nothing waits. Data that is not there yet is drawn as a placeholder.
- A repaint is requested only while something moves.

## Adding a page

`pages/playlist.rs` is the pattern: read what the store has with `store.<cache>.view(key)`, hand it to `widgets::view`,
which asks for the data and shows loading and failure, and draw the parts inside `widgets::scroll_page`. Then add the
route in `pages/mod.rs`. The lab opens it at once, because `fake.rs` answers every query:

```text
cargo run -p gravify-lab -- --page /playlist/x --png out.png --json out.json --steps steps.json
```

## What is stored where

| What | Where | Written by |
| --- | --- | --- |
| Session, with the name of its account once the server has said it | encrypted for the Windows user, in the data folder | `gravify-api::session` through the runtime |
| Settings, panel sizes | data folder | `gravify-runtime::settings` |
| Pictures | cache folder, limited in size | `gravify-runtime::pictures` |
| Home, the library and the shuffle of each list of the last time, for the first picture after the start | `startup.json` next to the pictures, deleted when signing out. It has a hash of the name of its account, is shown at once if the name in the session has the same one, and never without a name | `gravify-runtime::startup_cache` |
| Tempo, key and loudness of songs from files | `heard` in the local data folder, a file for each song, 200 MB at most | `gravify-runtime::by_ear` |
| Answers of the server | memory only, `gravify-state::store`, limited in time and number | `App::handle` |
| Pictures on the graphics card | `gravify-ui::pictures`, 96 MiB at most | `Interface::frame` |
