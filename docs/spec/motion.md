# Motion of our own

The official client changes pages without motion (docs/spec/images-and-motion.md, 4.2). gravify does the opposite: a
page should not look like it was changed. This file says how gravify moves. Where it differs from the official client that
is on purpose.

## What Rustify does

Read from its page transition, for comparison. None of it is used here.

- A click on a card lets the picture of the card travel to the place of the large cover of the page. Place, size and
  roundness follow one curve that starts fast and ends slowly. The large cover stays hidden until the traveller is there.
- Meanwhile the old page as a whole becomes transparent in the first three quarters of the time, and the new one becomes
  visible over all of it. Both stand still.
- The end of the way follows the page, so a page that arrives late or scrolls moves it.
- Going back plays it the other way, but only to the card that was clicked last. In all other cases pages slide by a few
  points while one fades into the other.
- Without a picture (settings, categories) pages only slide and fade.

## Opening a page

- The page that leaves is kept as a list of the shapes it was painted with last. It costs no texture and nothing is laid
  out for it again. It stays below and gets darker, so there is no empty frame.
- The new page is laid out once, at its final place. Its header stands from the first frame with what the card knows:
  picture, title, kind, owner. What has to be loaded appears below it.
- Only what is painted moves. The page is seen through a rounded window that grows from the clicked card or row to the
  whole panel, and it is scaled so that the cover in its header lies exactly on the way from the cover that was clicked
  to its own place. It is the same picture; a sharper one takes over when it has arrived.
- A click, the wheel or a key during that time finds everything where it will be at the end.
- Going back is the same the other way. The page below is the live one, the one that leaves shrinks into the card it
  belongs to. The nearest card, row or tile that leads to it counts, so it also works after scrolling. Without one the
  page gets a little smaller and fades.
- A page that was scrolled until its cover is out of sight has none to give back. The card below keeps its own cover then,
  in every frame. Of a cover that is half scrolled away the whole picture flies, and it stays below the bar at the top.
- Going back on the way turns the page around where it is, with its speed.
- A round picture of an artist opens as a circle. A tile of Browse floods the page with its color. A row or a link without
  a picture is the outline the page starts from. A page nobody clicked (a key, the menu) starts a little smaller.
- A cover that comes from another panel (library, queue, player bar) flies above both until it has arrived.
- The song in the panel or the bar grows into the large view and full screen in the same way. Ours for the lyrics grows out
  of the cover too, see "Opening and closing" in [lyrics.md](lyrics.md).
- What the opening page covers is not painted. A flight that interrupts another keeps only the uppermost shapes of what was
  there, otherwise each page would hold all pages before it (a held Alt+Left made frames of 46 ms).
- With "reduce motion" the page is simply there.

Tried and left out, from strips of the same clicks:

- Only the cover travels, the ground of the page covers the old one and its rows rise by 24 points. That is still one page
  after the other.
- The page unfolds from the card and moves with its cover, but is not scaled. The cover grows out of a page that has its full
  size from the start, so the two look loose.

`flight.rs` has all of it. `View::leads_to` and `widgets::picture` report the places, so a new list needs no code for it.

## Another theme

Another theme opens as a circle from the pointer, or from the control that has the focus of the keyboard, in 400 ms. It
starts and ends slowly. Around it stays what the last frame painted, kept as a list of shapes like a page that leaves, and
the window below is drawn once, in the new theme. Only the inside of the circle is drawn of the one and only the outside of
the other, and only shapes near its edge have it as a mask. Texts keep the font they had until the circle reaches them. A
theme that is looked at by resting on its card opens the same way, and so does the way back.

- A theme that comes while another one opens gets its own circle over it. A third one takes the place of the second within
  its circle, so shapes do not pile up. There it stays when the circle is through.
- A window that changes its size on the way has the new theme at once.
- The first time a theme is light, every letter is drawn again in the ink for it. Each one is made when the circle comes
  near it: all at once they would take longer than a frame may.
- The accent of the playing cover, a change in the editor and a theme that asks for no motion do not open: the first two
  go over in 280 ms, the last is there at once. "Reduce motion" does the same for all of them. The miniplayer goes over as a
  whole.
- The textures of the old theme (the light of a song, a picture) go when the circle is through.
- At 2560×1440 such a frame takes the graphics card as long as one of the 280 ms fade that was there before, and about
  0.3 ms longer while the circle is nearly as large as the window. `gravify-lab --theme-frames` measures it.

`theme/circle.rs` has it.

## Scrolling

One spring for the wheel, keys, page keys and a click beside the thumb, in `rust-glass/src/widgets/scroll.rs`: `FOLLOW`.
Before, the library, the queue and other lists that draw themselves went the whole way in one frame while Home was
glided. A press stops the list, otherwise the row leaves before the button is let go and the click is lost. Page keys
move the list under the pointer unless something else wants them. A touchpad, a finger and the thumb move the content
directly. A list that draws itself uses `glide`, everything else is a `ScrollArea`. `crates/gravify-lab/tests/scroll.rs`
walks through the areas and compares each with that spring, frame by frame.

## The row under the pointer

A list has one highlight. A row the pointer enters is lit in the same frame, and the highlight lets go of the row before a
moment later, so it glides instead of blinking. Farther than three rows away it starts anew. Leaving the list fades it.
Text and buttons of a row get visible with it. The number is gone before the play sign comes, they never lie on each other.
`hover.rs` has it. The rows of friends have it too, the official client gives them no ground. Cards and other things that stand alone fade in 50 ms and out in 180 ms.

Tried and left out: a highlight that travels with a spring (it is behind a fast pointer, and the row under the pointer is
dark for a moment) and rows that only fade each for itself (even, but it does not read as one movement).

## Small answers

- Buttons and covers give way under a press and spring back.
- The play sign turns into the pause sign.
- The next song comes in while the last one leaves, in the bar and in the panel.
- Menus unfold from the pointer, the right panel comes in from its side.
- What is in a folder of the library slides out from under it and back. The rows there are stay until the content is
  known. A folder that is entered comes in from the right, the way back from the left.

They count from the first frame and none is longer than 350 ms. `touch.rs` has them, the durations are in `motion.rs`.

## The miniplayer

When its window opens, the cover grows from 86 % to its size while it fades in, and what lies on it follows a moment
later. It is over after 320 ms. "Reduce motion" leaves it out.

It does not grow out of the cover in the player bar. The miniplayer is a window of the system with its own place, often on
another screen, and nothing of ours can be drawn between two windows. The window itself would have to travel and change
its size in every frame. It cannot be smaller than 240 x 52 points, each new size needs a new swap chain, and the two
windows do not show their frames at the same moment, so the cover would be there twice or not at all. That is reasoned
from how the windows are made, it was not tried on a desktop. Closing has no motion: the window is gone at once.

## Grave

Our own, nothing of it is in the official client. The shapes follow `assets/icon/gravify.svg` and are drawn once per
pixel size, so a frame only places them. The first two rows need the theme keys `play_shape` and `playing_sign`
([themes.md](../themes.md)), the others are there in every theme.

| Where | What moves | How long |
| --- | --- | --- |
| Pause under the pointer | One eye closes, and stays closed until the pointer leaves | 160 ms each way |
| Music stops | On every play button that shows it: he shuts his eyes, one opens into the triangle in the middle of his face and the other goes into it. The head gives way and comes back | Shut at 85 ms, the triangle at 260, still at 340 |
| Music starts | The triangle splits into his eyes, he hops by three units and blinks once | Eyes at 240 ms, the blink from 420 to 610 |
| The next song or the one before | On the button of the player: he looks there and leans by five degrees | There at 110 ms, back at 520 |
| The song that plays is saved | On the button of the player: his eyes smile and he bounces twice. From no to yes, and only when it was asked for in this window | 860 ms, still at 960 |
| Music plays | On the button of the player: one blink | 190 ms, every 15 to 30 s without a rhythm |
| Music stops, beside what plays | He falls asleep: his head comes to rest, his eyes droop, he fights it once, then they shut. He wakes when it goes on | 1250 ms, awake after 130 |
| The song and the list that play | He nods on the beat, see below | 170 ms down, 520 up |
| The large one beside the song | He nods with the same head as the small ones, and leans to one side and the other in turn. He smiles for a saved song and for a click, looks where the songs go, and falls asleep on pause | The same |
| Something loads | His eyes close in turn. Nothing is there for the first 200 ms, then they come and the first one closes at once | 120 ms to come, 960 ms for both eyes, each moves for 312 ms of it |
| Start and sign-in | He rises from behind the lines of the icon, a little too far and back | 420 ms |

- A button to play has the triangle alone, in the middle of his face, no matter whether something else plays. Beside a closed eye it was
  taken for the wink on the button that pauses the song.
- The large one is 44 points high, stands right of the sign to save the song, and needs `playing_sign` and a left part of the
  player of at least 300 points. "Large Grave in the player" in the settings takes him away, and the small ones stay.
- A click on him is for him alone. The button beside him keeps the bars of pause, so that nobody thinks it was pressed too.
- Beside a paused song he sleeps, where the bars of the official client disappear.
- The state changes at once, only the picture takes its time. What happens on the way goes on from where he is.
- The wink waits until every other movement is over. A blink that would fall into a wink or a movement is left out.
- A button moves when it shows another state than in the frame before, also after a media key or another device. One
  that was not there in that frame, such as a row that scrolls into view, is where it should be at once. The bare signs
  on covers and in rows move too. The next song, the smile and the blink belong to the player bar and the miniplayer.
- On his way his head is the drawing of the one at rest, leaning and stretched by the graphics card, and his eyes are
  shapes of four points. So a movement needs no drawings and no memory. The small one has nine, from awake to asleep,
  because his eyes are holes that show what is behind him.
- A blink is one timed wake-up. In between, and after every movement, he asks for no frame.
- He moves wherever he can be seen, with or without the focus: many people have the window beside the one that they work
  in. Without the focus he asks for 30 frames a second at most. He is still when other windows cover all of ours, and when
  Windows or our setting asks for less motion. Then the last picture is there at once.
- Windows does not tell a window of ours that it is covered. `rust-glass/src/app/covered.rs` looks twice a second at the
  windows in front of it, only while it has no focus and draws anyway. A window that something may shine through (layered,
  without a surface of its own, with a shape) does not count, so in doubt he moves. A locked PC counts as covered (`unconfirmed`: read, not tried with a locked one).
- The miniplayer lies above other windows, usually without the focus, and is never told whether it has it. So he moves
  there when something happens (music stops or starts, here or on another device, or a press on next, previous or
  save), as somebody may be looking. He does nothing there on his own: no blink, and under the pointer the eye is shut at once instead of in
  160 ms.
- The start is over as soon as there is something to show. It never delays the window.
- The four drawings of empty pages and errors do not move.

### How he nods

`gravify-beat` finds the beat and moves the head, `widgets/groove.rs` draws it. There is one head for all of him, so the
large one and the small ones nod together.

- **Down on the beat.** The nod begins 170 ms before it, so that he is lowest on it, and going up takes up to 520 ms, a
  little too far and back. Where the beats are close both ways are shorter. His eyes go down further than his head, and
  his lines follow 55 ms later and not as far.
- **How often.** 60 to 110 times a minute as heard. At 60 he does not nod twice, and from about 140 he takes every second beat.
  Between 125 and 145 both are right, and the drums decide.
- **On what.** Kicks draw him down. Snares do so less, and most between two nods, where they draw him up. A
  steady pulse counts for more than one loud hit.
- **How far.** Further where he is sure, where drums are around the nod, and where the part is loud against the rest of the song. In a break without drums he goes on for some seconds, less and less. Without a
  beat, in an episode, and as long as nobody told, he only swings to the sides, once in 6.5 s.
- **After a jump** the first hits fit to more than one beat, and a wrong nod is worse than none. The beat that the song had
  before goes on if they can be on it, up to a minute away from where it was heard. Otherwise he waits until one of them
  is clearly the best, three to five seconds in a song with a difficult rhythm.
- **After a part without drums** (2.5 s, or 2.6 nods if that is longer) it may be another beat. He goes on as before until
  1.25 s of the new part are known, which is before it is heard, and stays with his beat only if it has 70 % of the proof
  of the best one.
- **Not always the same.** With every fourth nod he leans a little further and looks there, with every eighth more so.
- **No jumps.** When the beat is another one, after a seek or with the next song, he goes over to it with a half-life of 60 ms,
  and by the next beat at the latest. A beat that is only known when its nod should have begun gets a smaller nod, and one that is
  over gets none, so he is never late.
- **Another device.** Its sound is not here. With a known tempo (`Query::TrackAudio`) he nods at it, half or double as
  above, but where the beat begins is not known. Without one he keeps a calm rhythm of 0.62 s.

**Where the beat comes from.** Both players hand each decoded piece to `gravify-beat` before it is heard, up to one and a
half seconds ahead in our own player and two in the shipped one, on the thread that decodes and never in the callback of the sound device. In the first 6 s of a song and after a jump ours keeps
that ring full while he nods, so that the first beat is known before it is heard. It finds where low, middle and high
bands get louder at once, tells kick, snare and the rest apart, and looks four times a second whether its tempo and place still
fit the last twelve seconds. As often, or twice a second once it is sure, it tries all the others. What he expects must then come true, or he nods less. A better beat must stay better for up
to six seconds before he changes. A tempo from the service is a hint and can be wrong. The player hands over the place
that is heard, without what still waits in the device where Windows tells, and the speed, so that another tempo is
another tempo of his nods at once ([key-and-tempo.md](key-and-tempo.md)).

**Who listens.** Finding a beat takes seconds, so it is looked for as long as he would nod if somebody looked: also while the
window is covered, minimized or in the tray, and on a page without him. Whoever comes back finds him on the beat. Nobody
listens with less motion, in a theme without him and to an episode, and on pause there is nothing to hear. Before, the
player stopped listening 2.5 s after the last frame in which he nodded, and he stood still for up to 2.5 s after Alt+Tab.

**What it costs.** It takes 0.26 % of a core and 47 KiB for each song that is decoded, so twice that in a transition (release build, the busiest of the invented songs, three runs).

**How well.** `crates/gravify-beat/tests/nods.rs` invents songs, so where a person nods is known, and has the old way beside
the new one. A nod is right within 40 ms.

## While a song plays

What asks for a frame then, and how often. `crates/gravify-lab/tests/quiet.rs` counts them.

| | With the focus | Without it |
| --- | --- | --- |
| The time | Once a second | The same |
| The handle on the line | Once for each pixel of the way | With the time |
| The bars beside what plays | A step every 30 ms, only while they can be seen | Still |
| Grave, small or large | Each frame in which he looks different, about 25 to 34 a second at 60 to 110 nods a minute and 60 Hz, and none between two nods. Without a beat about 6 | The same, but never more than 30 a second. Behind other windows twice a second, to see whether they are gone |
| The light behind the lyrics (`BREATH_STEP`) | 10 times a second. From one step to the next a color changes by 1 or 2 of 255, and by 4 when silence turns loud | The same, so that it does not seem to be stuck on a second monitor |
| The lyrics | Every frame while they move, 30 times a second while the line of a pause fills, otherwise with the next line or word | The same, as many people keep them on a second monitor |

- A hidden or minimized window draws nothing. One that others cover looks every 5 seconds whether it is still covered.
  This was read in the code of the window and not counted, as the lab has no window.
- The miniplayer counts as a window with the focus here, so its handle moves by pixels.

## Line and light

Ours, for the themes that ask for it (`docs/themes.md`). The official client has none of this.

- **The line of the song.** The part that was played has the thickness of the sound at that place: 3 px where it was
  quiet (-30 dB and less, over 3 seconds), 11 px where it was loud (-9 dB and more). What was not heard is 3 px. The
  player measures before the volume, four levels a second, so turning it down does not change the line. What is drawn
  once stays as it is: the scale does not follow the song. The line gets no frames of its own. It moves when the handle
  does, which is once for each pixel of the way, and once a second without the focus.
- **The light.** A new cover changes the color of the window over 700 ms (`BACKDROP_MS`), and it goes away in the same
  time when nothing plays any more. Then it stands still. It does not follow the beat. It moves 60 times a second at any
  rate of the screen (`BACKDROP_STEP`), as each step draws the lower part of the window again. Above 55 % of the height
  there is no light, so nothing is drawn there.
- **Reduce motion**, a window without the focus and a hidden one: the last picture is there at once.

The line on another device is an even one of 4 px, as nobody measures there. Along the edge of the miniplayer it grows
upwards from 2 to 7 px.

Tried and left out: levels relative to the loudest place of the song. The part that was drawn already would get thinner
whenever a louder one comes.

## What it costs

`gravify-lab --frames` at 2560x1440 on an RTX 3090, 30 December 2026, five runs, in ms. "Own" is the
interface and the encoding. "Whole" adds the wait for the graphics card. No builds ran, but other programs kept the card
13 to 68 % busy, so the whole time says as much about them as about us. Each cell has the lowest and the highest of the
five runs. One frame at 240 Hz is 4.17 ms.

| | Own, median | Own, p99 | Whole, median | Whole over 4.17 ms |
| --- | --- | --- | --- | --- |
| A page opens from a card | 1.34 to 1.81 | 2.16 to 3.42 | 2.40 to 3.43 | 0.3 to 25 % |
| A page opens from a row | 1.45 to 1.72 | 2.07 to 3.30 | 2.45 to 3.71 | 2 to 31 % |
| Going back to a card | 1.24 to 1.66 | 1.85 to 3.72 | 2.10 to 3.20 | 0 to 21 % |
| Going back to a row | 1.27 to 1.48 | 1.83 to 2.04 | 2.02 to 2.99 | 0 to 12 % |
| Pages that change every 12 ms | 1.91 to 2.15 | 2.45 to 3.23 | 2.94 to 5.37 | 5 to 85 % |
| Gliding lists | 0.99 to 1.37 | 1.44 to 2.31 | 1.42 to 2.31 | 0 to 7.5 % |
| The pointer over rows | 0.99 to 1.31 | 1.41 to 2.16 | 1.30 to 2.05 | 0 to 0.6 % |
| A menu opens, stays, closes | 1.13 to 1.35 | 1.35 to 4.40 | 1.37 to 2.30 | 0 to 5 % |

A sixth run found the card nearly idle (4 % when it began):

| | Own, median | Own, p99 | Whole, median | Whole, p95 | Whole over 4.17 ms |
| --- | --- | --- | --- | --- | --- |
| A page opens from a card | 1.30 | 1.94 | 2.24 | 3.22 | 0.3 % |
| A page opens from a row | 1.33 | 1.92 | 2.35 | 3.14 | 0.1 % |
| Going back | 1.11 to 1.18 | 1.64 to 1.73 | 1.88 to 1.97 | 2.63 to 2.81 | 0 |
| Pages that change every 12 ms | 1.53 | 2.00 | 2.50 | 3.64 | 1.7 % |
| Gliding lists | 0.84 to 1.15 | 1.38 to 1.55 | 1.03 to 1.84 | 1.83 to 2.98 | 0 to 0.2 % |
| The pointer over rows | 1.06 | 1.43 | 1.33 | 2.07 | 0 |
| A menu opens, stays, closes | 1.17 to 1.24 | 1.50 to 1.65 | 1.36 to 1.46 | 1.78 to 2.06 | 0 |

Our own part stays below a frame at 240 Hz in 99 of 100 frames of each case, with one exception: closing a menu in the run
that began with the card 55 % busy (p99 4.40 ms, 120 frames in a run). While the card is free the whole frame does so in 98
of 100 frames. The lab draws with wgpu. The app on Windows draws with Direct3D 11, which costs less of its own
([renderer.md](../bench/renderer.md)).

With Grave, 30 December 2026, before and after, same screen and card, five runs of each in turn. Release
without the optimization across crates. Builds of other people ran beside it, so only the difference says something. Own
part, median in ms, with the lowest and the highest of the five runs:

| | Original, before | Original, after | gravify, before | gravify, after |
| --- | --- | --- | --- | --- |
| Gliding over Home | 0.96 (0.91 to 1.26) | 0.95 (0.88 to 1.24) | 0.96 (0.91 to 1.25) | 1.15 (0.95 to 1.30) |
| Gliding over the library | 1.14 (0.89 to 1.25) | 1.16 (0.85 to 1.20) | 1.12 (0.90 to 1.26) | 1.17 (1.06 to 1.23) |
| Gliding over a playlist | 1.34 (1.26 to 1.43) | 1.30 (1.16 to 1.37) | 1.38 (1.35 to 1.43) | 1.35 (1.33 to 1.44) |
| The pointer over rows | 1.29 (1.26 to 1.36) | 1.26 (1.19 to 1.27) | 1.29 (1.26 to 1.31) | 1.24 (1.21 to 1.29) |
| A page opens from a card | 1.73 (1.57 to 1.84) | 1.63 (1.62 to 1.72) | 1.79 (1.72 to 1.82) | 1.63 (1.61 to 1.70) |
| Pages that change every 12 ms | 2.08 (1.97 to 2.27) | 2.00 (1.91 to 2.10) | 2.10 (1.82 to 2.24) | 2.01 (1.95 to 2.09) |

Home in gravify is the only case with a higher median that stands out, and its runs overlap. The p99 of the own part stayed
below 3 ms everywhere. No song plays in this measurement, so the nodding Grave is not in it.

Nothing is drawn once everything has arrived. `--frames` fails if a page does not come to rest.
