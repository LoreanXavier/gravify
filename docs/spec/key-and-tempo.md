# Key and tempo

Behaviour of the Key & tempo built-in extension: what Rustify does (as a reference) and how gravify builds its own
version on top of `gravify-pitch`, `gravify-engine`, `gravify-state`, and `gravify-ui`.

## 1. Observed behaviour in Rustify

Read from Rustify's source (`crates/rustify/src/transpose.rs`, `crates/rustify/src/song_tempo.rs`,
`crates/rustify/src/playback.rs`, `crates/rustify-player/src/transpose.rs`, `crates/rustify-player/src/paces.rs`,
`crates/rustify-audio/src/local.rs`). Confirmed by reading source only (not run live in Rustify: `unconfirmed` in a
live Rustify session).

### Bar controls (`playback.rs`)
- Shows the song's BPM stacked above a coloured Camelot key chip near the end of the track metadata in the player bar.
- When transposed, a signed semitone offset (e.g. `+2`, `−3`) appears beside the key chip in the accent colour, and the
  key chip reflects the moved key.
- When tempo is changed, the BPM text switches to the accent colour.
- Clicking the BPM area opens the tempo pop-up; clicking the key chip opens the key pop-up. Both are also reachable
  from the player's overflow menu.

### Key pop-up (`transpose.rs`)
- Width 292 px, anchored above the bar control so the bar stays visible as values change.
- Header shows the current (moved) key name (e.g. `A minor`, `C♯ major`), a subtitle ("As recorded", "Recorded in ...",
  or "The key of this song is not known"), and the Camelot badge (e.g. `8A`).
- Musical key representation: root pitch class `0..=11` (`C, C♯, D, E♭, E, F, F♯, G, A♭/G♯, A, B♭, B`) and mode
  (major or minor). Camelot mapping uses the circle of fifths anchored at `8A = A minor` and `8B = C major`, where each
  step around `1..=12` moves by +7 semitones mod 12.
- When the song's key is known, displays a one-octave piano keyboard (7 white keys, 5 black keys on top). A small dot
  marks the original recorded root; the active key is highlighted in the accent colour. Clicking any key selects the
  shortest semitone shift (`−5..=+6`) from the recorded root to that key.
- Reset chip ("Auto") sets the shift to `0`.
- Stepper (`−`, signed value, `+`) adjusts semitones within `−12..=+12` in steps of 1.
- "For all songs" toggle switches between per-song and global scope: turning it on promotes the current shift to the
  global default and removes the per-song override; turning it off resets global to `0` and saves the shift only for
  the current song. Disabled when shift is `0`.

### Tempo pop-up (`song_tempo.rs`)
- Width 292 px, anchored at the same height as the key pop-up.
- Header shows current BPM (e.g. `124 BPM`) or "Tempo" if unknown, subtitle ("As recorded", "Recorded at ... BPM", or
  "The tempo of this song is not known"), and signed percentage delta (e.g. `+10%`, `−15%`) when changed.
- Range in Rustify: `0.5..=1.5` (50% to 150%).
- Slider in integer BPM steps across the clamped range (or percentage when BPM is unknown), with low, recorded, and
  high ticks beneath.
- Reset chip ("Auto") resets pace to `1.0`.
- Stepper (`−`, value, `+`) steps by 1 BPM (or 1%).
- "For all songs" toggle promotes or demotes the pace between global and per-song scope (same rule as key).
- "Vinyl" toggle (default `true` in Rustify): when on, pitch follows speed like a turntable; when off, time-stretching
  keeps pitch unchanged.

### Eligibility & persistence (`rustify-player/src/transpose.rs`, `paces.rs`)
- Applies only to music tracks (`spotify:track:` and local files), never to podcasts/episodes or spoken narration.
- Only available when playing locally (not when controlling a remote Connect device).
- Stores global default plus a per-URI override map. Setting a song's value equal to the global default removes its
  per-song entry so the map only stores exceptions.
- Settings page offers global controls and a "Reset (N)" button to clear all per-song overrides.

## 2. gravify design ("Key & tempo" built-in extension)

gravify keeps the simplicity of Rustify's controls, unifies key and tempo into a single cohesive pop-up, expands the
tempo range to 50–200%, adds fine tuning in cents and tap tempo, and ships it as a built-in extension.

### Built-in extension lifecycle
- Registered as a built-in extension `"Key & tempo"` (`BuiltIn::KeyTempo`, key `key-tempo`) in
  `gravify-state/src/builtin.rs` and `gravify-ui/src/extensions/built_in.rs`, listed under "Come with gravify" on the
  Extensions page.
- **Off** (default): nothing is shown in the player bar or big player, and audio passes through completely untouched
  (bit-for-bit identical when disabled or neutral).
- **On**: shows a quiet combined pair in the player bar and in the big player (cinema/fullscreen), e.g. `Am · 124`.
  - When key is unknown, shows `—` for the key slot; when BPM is unknown, shows `—` (or the percentage such as `+10%`
    when tempo is changed) for the tempo slot. Never invents values.
  - When either key (semitones or cents) or tempo is moved away from neutral, the moved part (and the pill accent)
    stands out visually; when transposed, the displayed key reflects the shifted key and shows the offset (e.g.
    `Bm (+2) · 124` or `Am · 132` with accent colour).
  - Applies only to music tracks (`Track` and `Local`), never to podcasts/episodes, audiobooks, or advertisements.

### Unified pop-up
Clicking the bar/big-player pair opens a single compact pop-up anchored cleanly above (in the bar) or below/beside (in
the big player) the trigger:
- **Remote device notice**: when another Connect device is active (`!player.plays_here()`), the pop-up clearly states
  that Key & tempo works on this computer only, and disables live editing controls.
- **Header**:
  - Current key as it is written out (`A minor`) and in Camelot notation (`8A`). Below it "As recorded", "Recorded in …"
    when it was moved, or "Key not known for this song".
  - Reset button (enabled whenever key, fine tune, or tempo is moved).
- **Key section**:
  - One-octave piano keyboard (12 keys: 7 white, 5 black on top). Original root marked with a subtle dot; current root
    highlighted in accent colour. Pressing a key jumps by the shortest semitone interval (`−5..=+6`) from the original
    root (or from C when original key is unknown).
  - Semitone stepper (`−` / signed semitones `−12..=+12` / `+`).
  - Fine-tune control in cents (`−50..=+50`, steps of 5, with Shift of 1, which the tooltips say). A click on its value goes back to `0¢`.
- **Tempo section**:
  - Range `50%..=200%` (`0.50..=2.00`).
  - Interactive BPM field that can be **dragged horizontally** to scrub smoothly, **clicked to type** a numeric BPM (or
    percentage when BPM is unknown), plus `−` / `+` stepper buttons and percentage readout.
  - **Tap tempo** button: tapping repeatedly computes the tempo from recent tap intervals (window up to 8 taps, resets
    after 2.5 s of silence). When the track's base BPM is known, applies the tapped BPM directly (clamped to 50–200%);
    when unknown, displays the tapped BPM readout without fabricating a fake base ratio.
  - **Vinyl mode** toggle (off by default): when off, tempo and pitch stay independent; when on, pitch follows tempo.
- **Scope row**:
  - Segmented toggle: **"This song"** / **"All songs"**.
  - Changing a value in "This song" mode saves an override for the current track URI. A song that is put back to normal
    needs none, unless all songs are changed. One that happens to have the value of all songs keeps its own.
  - Changing a value in "All songs" mode updates the global default, and the current song follows it. Songs with a
    setting of their own keep it, whatever values pass by meanwhile.
  - Going from "This song" to "All songs" gives all songs what is heard now. When this song is played as it is, it
    follows the others instead.
  - Reset puts the active scope back to normal: this song, or the default of all songs. It never touches the settings of
    other songs.
- In a window that is too low for the pop-up the piano makes room. The buttons for semitones do the same.
- In a narrow bar the readout becomes a button with a note. In a window under about 735 to 760 points, depending on the
  theme, there is no room for that either. The menu of the playing song has an entry "Key & tempo" at every width, which
  opens the pop-up over the right end of the bar. An open pop-up stays when the window becomes too narrow for the button.
- Keyboard: Tab goes from the readout into the pop-up, the rail takes the arrows, Home and End, Enter in the tempo field
  starts typing, and Escape first ends that and then closes the pop-up, which gives the focus back to the readout.

### Sound (`gravify-pitch`)
- Used by both players: the one in `gravify-audio` and the borrowed one that ships today.
- Neutral (no semitones, no cents, 100 %): the samples are not touched.
- Key and tempo without each other: a phase vocoder on both channels together, and a resampler for the pitch. Each
  partial turns by the same angle in both channels, so the stereo image stays. Beats are found ahead of time and pass at
  their own speed, and the sound between them makes up for it, so that they stay short and in their place. The first and
  the last moment of a song pass like a beat.
- Three lengths of pieces at once: 190 ms below 600 Hz, 90 ms up to 3 kHz, 45 ms above (at 44.1 and 48 kHz). All come
  from the same place in the song, and in the range where two of them meet the higher one takes the turn of the lower one.
  The long ones are heard only at those pitches where single tones go on evenly, and not around a beat with deep tones.
- Voices: when the sound between 200 Hz and 2.5 kHz fits again one wave further on, the piece is taken from there, up to
  8 ms beside its place. Almost nothing has to be turned then, and the partials of the voice keep step.
- Pieces that do not fit together lose loudness, above all in noise and high tones. How much is known from how alike
  they are, and it is given back.
- The resampler reaches 64 zero crossings to each side and keeps 96 % of the band.
- Peaks: in another key the waves of a song meet elsewhere, and a song pressed against full scale gets up to twice as
  high. A limiter that sees 3 ms ahead and lets go within 40 ms keeps it below full scale, counted with the gain that the
  song gets for its loudness. With loudness normalization a loud song has room above it, and nothing is held back. In
  `gravify-audio` the limiter of the mix does it.
- Vinyl: only the resampler. Speech of podcasts goes another way, with short pieces laid over each other (`Stretch`).
- It runs on the thread that decodes. The audio callback only copies finished samples.
- Broken samples of a file (NaN, infinity) count as silence.
- Grave listens before any of this, in the time of the song, and his nods go through the tempo of what is heard. So another
  tempo is another tempo of his nods at once, also in a transition that bends the next song. The tempo of the drums is judged as
  heard: at 80 % he may nod to each beat of a song in which he takes every second one at 100 % ([motion.md](motion.md)).

#### How good it is

`cargo run --release -p gravify-pitch --example quality` changes invented music and compares it with the same music
computed in the other key or tempo. Means over ±1, +2 and −3 semitones and 75, 85, 115 and 125 %, in dB, lower is better
unless 0 is best. "Fine" compares the loudness in 40 bands of hearing for each millisecond, and allows each eighth of a
second to come up to 12 ms early or late. Rubber Band 4 (R3, offline) and Signalsmith Stretch were measured with the same
files. They are no part of gravify.

| | One length (before) | Now | Rubber Band R3 | Signalsmith |
| --- | ---: | ---: | ---: | ---: |
| Voice with vibrato, fine | −16.3 | −22.0 | −16.6 | −16.7 |
| Chord, fine | −14.7 | −18.6 | −12.5 | −13.0 |
| Chord, what does not belong to its tones | −15.4 | −29.8 | −10.1 | −13.6 |
| Bass line, fine | −17.3 | −17.5 | −15.0 | −17.2 |
| Drums, fine | −15.9 | −16.0 | −12.8 | −14.2 |
| Drums, sharpness 2 to 40 ms before the hit | −49.6 | −45.9 | −22.8 | −27.9 |
| Drums, peak against mean (0 is best) | 0.8 | 0.8 | 0.6 | 1.6 |
| All together, fine | −12.4 | −12.6 | −12.2 | −12.5 |
| Noise, loudness (0 is best) | −1.25 | −0.23 | −1.23 | −1.02 |
| Pressed against full scale, highest peak | 2.04 | 1.00 | 1.00 | 2.03 |
| The same, loudness (0 is best) | −0.2 | −2.3 | −2.9 | −0.3 |

These numbers have limits. The settings were chosen with the same invented music, and sums of steady tones favour engines
that hold phases rigidly, as both of ours do. Dense real music has no exact answer to compare with. Changed there by
another program and back by each of the four, it comes out within a few tenths of a dB for all of them, except that the
tones above 2.5 kHz now keep their loudness better. So the gain is in single voices, sustained deep tones and high tones,
and little of it is to be expected in a dense mix. Whether it is heard has to be judged by listening (`unconfirmed`).

The resampler alone (`quality band`): a tone of 19 kHz played 6 % faster kept −4.6 dB before and loses nothing now. What
does not belong there stays below −90 dB for everything that remains audible.

Tried and left out, because the numbers got worse or did not move: more overlap (seven eighths), the long pieces for
everything deep, pieces of 23 ms for the high tones, high tones laid over each other without following their phases, and
the resampler before the vocoder when the key goes up (half the cost at an octave, but more is heard before a hit).

Not tried: splitting the sound into a tonal and a percussive signal, random phases for noise, and keeping the formants of
a voice.

What stays worse than the recording: tones closer than about 20 Hz are not fully told apart, tones that come from
different instruments lose the way their waves lay to each other, a decay between two beats gets longer or shorter with
the tempo, and a voice in another key also gets another size, because its formants move along.

### In the shipped player (`rustify-audio::playback`)
- Each song carries its own setting, vinyl included, from the moment its decoder starts. Two songs that overlap in a
  crossfade or a transition, or follow each other, each keep theirs.
- A change while a song plays: the decoder goes back a little, makes the sound anew from 60 ms ahead of what is heard,
  and goes over into it within 25 ms, at the place within 5 ms where the waves fit best. Nothing stops, and quick
  changes are taken together. (Rustify makes a new cut each time: the sound stops and fades in.)
- The place in the song is counted by the tempo at each moment. It is what the bar, the lyrics, the system's media
  controls and Connect get, with the tempo as the speed. The plays reported to the service
  divide the way through the song by that speed, so they tell the time in which it was heard (`plays.rs`).
  Connect: `playback_speed` in the state that is published. What the official clients make of a speed other than 1 for a
  song is `unconfirmed`.
- A crossfade lasts as long as chosen in the settings, at any tempo, and takes at most half of either song. A transition
  of a mixed playlist keeps its two places in the songs and its number of bars, so it is shorter in a fast song. The
  next song is bent to the beat of the first one if that takes at most 10 %. Beyond that both keep their own.
- Episodes have a speed of their own and take nothing from here.

### Track key & BPM data
- Songs of the service: `Query::TrackAudio` (Spotify `AUDIO_ATTRIBUTES_V2`, already fetched and cached for Mix). Without a
  BPM or a key there, `—` is shown. gravify does not listen to them.
- Songs from files on this PC: what gravify finds out by itself, see the next part. The same question brings the answer, so
  it is used wherever the values of the service are: this button and its window, the details of a song, the orders by tempo
  and key, the columns of a mixed playlist, and the choice of a transition ([playlist-mixing.md](playlist-mixing.md)).

### Songs from files (`gravify-beat::song`, `gravify-runtime::by_ear`)
This is ours. Neither the official client nor Rustify does it, and nothing of it was read there.

- **Tags first.** Tempo: `TBPM`, `tmpo`, `BPM`, from 30 to 300. Key: `TKEY`, `INITIALKEY`, `initialkey` of iTunes, also as
  `TXXX`. `Am`, `A minor`, `Dbmaj`, `C#`, `8A`, and `1m` or `1d` of Open Key, which begins at A minor and C major. A tag that
  makes no sense, such as 0 or `o` for "off key", counts as none. Only what is missing is listened for.
- **Listening** means decoding the whole file once, faster than it plays and without any sound. One pass finds the tempo,
  the key and the loudness of three bands. The last gives the line of the player and the waveform of a mixed playlist, in
  the form in which the service sends it (`237`), with 20 ms for each value.
- **Tempo.** 18 bands from 30 Hz to 10.7 kHz are looked at 86 times a second. How much louder they get is added up for deep,
  middle, high and all tones, and each of these four is compared with itself up to 5 seconds later. For 216 tempos from 40
  to 240 the likeness after a quarter of a beat to four beats goes into a small network (8 cells), together with where the
  tempo lies. That decides between a tempo and its half or double. Then the tempo is made exact with the likeness after up
  to 16 beats, and, when the beats of the whole song stay where one tempo puts them, with that. A song that drifts has the
  tempo that fits it best on the whole. Less than 70 % belief in one tempo means none: speech, noise, long tones.
- **Key.** The tones that stand out are measured from 41 Hz to 2 kHz, five times a second. How far the song is from 440 Hz is
  known from all of them together, up to half a semitone. Each part of 5 seconds counts the same. For each of the 24 keys
  36 weights say how much each step of its scale should be heard in the bass, in the middle and above. With 85 % belief in
  one key or more it counts as known. From 55 % on it is an estimate. Less means none, and so do fewer steady tones than any
  music has, such as in speech. A song that changes its key has the one of most of its parts.
- **An estimate** has a `~` in front wherever a key is shown: `~Am` in the button, `~8A` in the column. The tooltips say
  "Estimated key", the window says "An estimate, may be wrong". It counts for the order by key. No transition is chosen by it:
  for those a wrong key is worse than none. A key from the tags of a file is never an estimate.
- **When.** The song that plays or is open goes first, and a transition asks for its two songs. A list that is put in order
  by tempo or key, or shows these columns, wants its songs one after the other. One file at a time, on a thread that lets
  everything else go first. Leaving the page or choosing another order ends it. Nobody listens to a folder that is only shown.
  A list gets a new order every 2 seconds while its songs become known, and once at the end.
- **Shown.** After half a second without an answer the button shows three moving dots (standing ones with reduced motion),
  and its window says "Listening to the song". When nothing clear was heard, `—` stays.
- **Kept** in `heard` in the local data folder: one file of about 30 KB for a song, named by a hash of its path, with the
  size and the date of the file. When one of them is another one, somebody listens again. 200 MB at most, the oldest go
  first. Resetting gravify removes the folder. "Nothing clear" is kept too. What a version before 0.9.1 has kept counts as
  well. It has no estimates, so a song without a clear key is listened to once more, when somebody asks for its key.
- **How often it is right.** The weights were learned from one half of two public collections, GiantSteps (electronic, 2
  minutes each) and GTZAN (ten kinds of music, 30 seconds each), and counted on the other half. "Right" for a tempo is
  within 4 %, as is usual for these notes. Many of them are rounded or tapped.

  | | Songs | With a value | Of these right | Half or double | Other |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | Tempo, GiantSteps | 101 | 88 % | 89 % | 7 % | 4 % |
  | Tempo, GTZAN | 511 | 72 % | 90 % | 8 % | 2 % |

  | | Songs | With a value | Of these right | Relative or parallel | A fifth off | Other |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: |
  | Key, GiantSteps | 312 | 21 % | 88 % | 5 % | 5 % | 3 % |
  | Key, GTZAN | 432 | 9 % | 85 % | 5 % | 8 % | 2 % |

  How exact it is shows in electronic music, which is made at whole numbers: of 690 songs with a tempo 93 % are within 0.02
  of one, where 4 % would be chance. Whole songs were not counted, because nobody has written down theirs. Keys are
  weakest in blues, jazz and hip-hop.

  The table is about keys without a `~`. Their limit is where the most of them are right, 87 % of both collections together.
  Most songs have no such key.
  With less belief more songs have one and more are wrong: at 75 % belief 28 % of the songs and 85 % right, at 55 % belief
  56 % of the songs and 78 % right. So of the estimates alone, between 55 % and 85 %, about 75 % are right. Above 85 % it does
  not get better.
- **Files that are not listened to:** those that gravify cannot play, and those that a cloud service would have to fetch
  first. Of a file longer than 3 hours only the first 3 count.

### Persistence
- Stored in a dedicated small JSON file `key-tempo.json` in the settings folder (beside `settings.json`).
- Written atomically (write temp + sync + replace), debounced like `settings.json`.
- At most 512 songs. The one that was changed the longest time ago goes first.
- An entry that makes no sense is left out and the others stay. A file that cannot be read at all, or is larger than
  1 MB, is put aside as `key-tempo.damaged.json`.
- What was changed right before the end is written before the program closes.
- Songs are known by the URI that the queue has. A song the service relinks to another file keeps its setting, because
  the relinked URI is only used to load it. Local files have one too, by their `spotify:local:` URI.
