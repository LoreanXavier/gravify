# Right panel and panel coordination

Which right panel is open, what each button does while another one is open, where closing leads, and the exact arithmetic
that shares the window width. Complements `global-shell.md` section 4.

- Evidence: module `65296` (state machine), `79659` (events), `73190` (width, playback events), `58870` (coordination effect), `78811`
  (window width), `56772` (valid context), `8654` (peek width), `63577` (episode check), `17921` (podcast sponsorship ad close guard).
- Verification: `code: verified`, `running client: unconfirmed`.

## 1. Panels

`Now Playing View` (NPV), `Friend activity`, `Queue`, `Device picker`, `Edit transition`, `Assisted curation`, or closed.
All except NPV are called overlays here. The code also knows headphone setup, birdhouse, a second device picker and
messaging. Messaging can never open. The others are not part of this account's client and are left out.

The open panel is stored under `ui.right_sidebar_content` and restored at the next start. An unknown value means closed.

## 2. Origin

The machine remembers where a chain of overlays began: `closed` or `NPV`.

- Leaving `closed` or NPV for an overlay sets the origin to the panel that was left.
- Going from one overlay to another keeps the origin.
- Arriving at `closed` or NPV forgets it. After a restart into an overlay there is no origin.

## 3. What a button does

| Open now | Input | Result |
| --- | --- | --- |
| closed | button of a panel | that panel |
| NPV | NPV button, NPV title or close | closed |
| NPV | button of an overlay | that overlay |
| overlay | its own button, or close | closed when the origin is `closed`, otherwise NPV (also when there is no origin) |
| overlay | button of another panel | that panel |
| Edit transition | the row of another transition | stays, shows that transition |
| Assisted curation | the same button for another playlist | stays, shows that playlist |

So: Queue opened from a closed panel closes completely. Queue opened over NPV returns to NPV. Queue opened from closed,
then Devices, then close: closed.

While an advertisement is playing, NPV cannot be left, except that closing via the NPV or close button is allowed for a
podcast creator sponsorship ad when its feature flag is enabled (switching to an overlay remains blocked). A panel may
register a guard, for example for unsaved changes in Edit transition, that is asked before leaving.

## 4. What playback does

"Item changes" is the first event with a new item uri. "Valid context" means a context uri that is not empty and not
`invalid_context_uri`. "Video episode" means an episode whose `mediaType` is `video` or `mixed` (tracks are not matched
here).

| Event | Open now | Result |
| --- | --- | --- |
| item changes to a video episode | closed or any overlay except Edit transition | NPV |
| item changes to an advertisement | anything but NPV | NPV. Closed, Friend activity and Device picker are remembered |
| item changes from an advertisement to something else | NPV, with a remembered panel | the remembered panel |
| item changes, no valid context (when no pre-ad panel is being restored) | NPV | closed |
| context changes to a valid one | closed | NPV, only with the setting that opens NPV automatically |
| the user presses play and the current item is a video episode | anything | NPV |

## 5. Widths

- The window counts as at least `800px` wide.
- Right panel: stored `panel-width`, at least 280. Upper limit for resizing: `min(max(0, window - leftMin - 416 - 32), 420)`,
  where `leftMin` is the lower limit of the current left state.
- `main = window - left - 24 - (right open ? right + 8 : 40)`.

### Edge of the closed panel

Modules `58870` and `71153` with their styles. Confirmed at rest in every capture with a closed panel, and under the
pointer in home/idle at the three sizes.

- The 40 px beside the main view are the edge of the Now Playing view: a surface in the color of the panels from 8 px
  behind the main view to the end of the window. Its left corners have a radius of 8.
- An arrow to the left (16 px, subdued) stands in the middle of its height, 20 px from its left edge. Its button is
  32 px wide and is named "Show Now Playing view". A click anywhere on the surface opens the panel.
- Under the pointer, or when its button has the focus from the keyboard, it slides out by 12 px within 500 ms and swings
  a little too far on the way (cubic-bezier .47, 0, .23, 1.38). The arrow moves 6 px less far and turns white. The main
  view seems to end 12 px earlier, with its round corners. The way back takes 500 ms, ease-out.
- The surface then becomes 10 % transparent within 300 ms. The content of the Now Playing view shows through it.
- The tooltip belongs to the button, not to the whole surface.

**Ours:** "Strip at the right edge" in the settings takes it away. It is there at first. Without it
`main = window - left - 16` while the panel is closed, so the page has the same distance to both edges of the window. The
stored widths and limits stay as they are. The player bar then has a button for the view next to Lyrics
(`now-playing-bar.md`, 5.11). The view opens and closes with the same movement as with the strip. When
it closes, the focus of the keyboard goes to that button. An empty panel, before anything was played, has no ground either.

## 6. Coordination step

Runs after every change of the window, a width, a limit, a state or a stored width, and again after its own changes until
nothing changes. It compares the current values with those of its previous run.

1. **Pressure.** `shrink` is how much narrower the window became since the last run, else 0.
   - `main > 1248`: pressure is `shrink - (main - 1248)`, at least 0.
   - `main < 416`: pressure is `416 - main`.
   - otherwise: pressure is `shrink`.
2. **Slack.** Left: width minus the lower limit of its state. Right: width minus 280. A sidebar that grew since the last
   run has no slack. Exception: if the left sidebar grew because it just entered DEFAULT or EXPANDED, its slack is counted
   from 280 or 584. The right panel width counts even while the panel is closed.
3. **First matching rule:**
   1. `main < 416` and pressure is larger than both slacks together:
      - right panel open, and either the left sidebar grew, or the window shrank while the left sidebar is COLLAPSED or
        cannot collapse: close the right panel, remember it, take its width off the pressure, right slack becomes 0.
        Closing is the same as the close button: an overlay over NPV becomes NPV first, and the next change of the window
        closes that too.
      - otherwise the left sidebar steps down and its state is remembered. From EXPANDED to DEFAULT if
        `main + left - 280 > 416`, else to COLLAPSED. The width won is taken off the pressure. The left slack is what the
        stored DEFAULT width has above 280, or 0.
   2. right panel closed, one is remembered, and `main - right - 8 >= 416`: open it again, forget it. (In module `79659`,
      the restore event mapping covers NPV, Friend activity, Queue, Device picker, Puffin and Messaging; Edit transition
      and Assisted curation fall through to close.)
   3. left DEFAULT, EXPANDED remembered, `main - (stored expanded - left) >= 416`: EXPANDED again, forget it.
   4. left COLLAPSED, DEFAULT remembered, `main - (stored default - left) >= 416`: DEFAULT again, forget it.
   5. the window became wider, pixel ratio and screen size are the same, `main >= 800`, growth is not disabled by
      `enablePanelCoordinationSidebarNoGrow`: hand out as many pixels as the window gained, one by one. Each goes to the
      left sidebar if it is narrower than the right one and below its limit, otherwise to the right one if it is below its
      limit, otherwise nowhere.
4. **Forget.** If the left state (or the right panel) is not what it was in the last run and the remembered value was
   already there in the last run, the change came from the user: forget the remembered value.
5. **Shrink.** If pressure is left and both slacks together cover it, take it one pixel at a time: from the left sidebar if
   it is wider than the right one and has slack, otherwise from the right one if it has slack, otherwise nothing.

**gravify differs here on purpose.** In the official client a window that is narrow for a moment (a monitor that sleeps, a
game with another resolution) leaves the sidebars narrow for good, because rule 5 asks for the same screen. gravify counts
what the sidebars give from the widths they had in the widest window since the user last dragged them, and gives them back
with the room, on any screen. Only those widths are saved.
