# Themes

A theme is a JSON file with colors and a few numbers. It has no code and no style sheet, so it cannot break a page or
reach the network. The files that come with gravify are in `crates/gravify-state/themes`. The Themes page (profile
menu, or Settings → gravify) shows them, edits copies of them and reads and writes files.

```json
{
  "version": 1,
  "id": "harbor",
  "name": "Harbor",
  "about": "One sentence about the look.",
  "credit": "Whose colors or idea these are.",
  "source": "https://example.org",
  "license": "MIT",
  "style": { "player": "floating", "gap": 10, "panel_radius": 14, "backdrop": "gradient", "clear": 0.3 },
  "schemes": [
    {
      "name": "Night",
      "window": "#0a0d12", "panel": "#12161d", "raised": "#1c222b", "hover": "#262d38",
      "text": "#f2f5f8", "subdued": "#a3adb8", "accent": "#ff9d3d"
    }
  ]
}
```

A new installation starts with the theme "gravify". Whoever has a settings file keeps the theme in it, and without one
in it that is "Original".

## Colors

| Name | Where |
| --- | --- |
| `window` | Behind the panels, and the navigation bar |
| `panel` | The page, the right panel, and the library unless it has its own |
| `raised`, `hover` | Cards, menus and fields, and the same under the pointer |
| `text`, `subdued`, `accent` | As the names say |
| `sidebar`, `sidebar_text`, `player`, `line`, `error`, `glow` | May be left out. `glow` is the other end of a gradient |
| `light` | 0 to 1, may be left out: how strong the light of the song is with `"backdrop": "playing"`. 0 turns it off for this scheme, so that a black window stays black |

A color is `#rrggbb` or `#rgb`. Everything else the interface needs follows from these. Whether a scheme is dark or
light follows from its panel.

Text always has a contrast of at least 4.5 to 1 to what it stands on, and signs 3 to 1. When a scheme does not give
that, gravify moves the text color towards black or white until it does. The same holds for an accent from a cover.

## Style

| Name | Values |
| --- | --- |
| `panels` | `plain`, `floating` (shadow), `outlined` |
| `player` | `full`, `floating`, `rounded`, `columns`: three panels under the library, the page and the panel on the right |
| `sidebar` | `panel`, `open` (on the window), `edge` (up to the edge of the window) |
| `density` | `compact`, `normal`, `roomy`: the height of rows |
| `font` | `spotify` (read from the installed official client, Figtree where it is not found), `system`, `mono`, `serif` |
| `font_family` | The name of a font that is installed on the PC. It goes before `font`. Left out when there is none |
| `backdrop` | `plain`, `gradient`, `cover` (of the playing song), `picture` (of the user), `playing` (light in the color of the playing cover) |
| `picture_size` | `fill` (the window is full, what does not fit is cut off), `whole` (all of it is seen, and what is left of the window gets the colors of its edges) |
| `picture_at` | Two numbers from 0 to 1: where an own picture sits from left to right and from top to bottom, when its shape is not that of the window. `[0.5, 0.5]` is the middle |
| `picture_moves` | `normal`, `slow` (half as fast), `still`: what a GIF, an animated WebP or an animated PNG does |
| `gap`, `panel_radius`, `card_radius`, `control_radius`, `cover_radius` | Points |
| `clear`, `blur`, `tint` | 0 to 1: how much of the backdrop is seen through panels, how blurred it is, how much of a cover's color a page takes |
| `animated` | Whether the change to it is animated |
| `play_shape` | `circle`, `grave`: the button to play as the head of our icon. The bars of pause are his eyes |
| `playing_sign` | `bars`, `grave`: what stands beside the song and the list that play. With `grave` a large one dances in the player too |
| `open_mark` | `ground`, `line`: the open page in the library also gets a line at the left of its row |
| `menu_button` | `dots`, `logo`: the menu at the top left with our icon beside the dots |

### Line and light

These came later. A theme without them looks as it did before.

| Name | Values |
| --- | --- |
| `progress` | `even`, `trail`: each part of the progress line is as thick as the song is loud there |
| `handle` | `ball`, `eye`: a bar that leans like the eyes of Grave, on the progress line, on the volume, on the lines of the settings and in switches |
| `shortcuts` | `plain`, `cover`: the shortcuts at the top of Home take 40 % of the color of their cover at the left and 22 % at the right |
| `open_row` | `plain`, `cover`: the same for the row of the library whose page is open, with 60 % and 30 % of a dark tone of its cover. In a light scheme the row stays grey |
| `player_clear` | 0 to 0.9: like `clear`, for the bar of the player alone. Without it `clear` counts there too |

```json
"style": {
  "progress": "trail", "handle": "eye", "shortcuts": "cover",
  "open_row": "cover", "backdrop": "playing", "clear": 0.08, "player_clear": 0.6
}
```

`"backdrop": "playing"` lights the window from below on the left. In the middle of the window nothing of it is left, so
`clear` can stay small and the panels nearly solid. The light needs a cover: before the first song, and after the last
one, the window is as plain as with `plain`. How bright it may get depends on the cover. gravify takes light away until
text has its 4.5 to 1 again, first from what the bar of the player lets through.

With `trail` the line is thick where the song is loud and thin where it is quiet, from its beginning to its end and
measured against the song itself, so a song that is loud everywhere has its quieter places too. The service knows the
loudness of most songs, and gravify listens to files on this PC. The line is even until that is known, for podcasts, and when the user
turned off "Progress line shows how loud the song is" in the settings.

In full screen the song fills the window up to its edges in every theme but "Original", and the bar of the player lies on
it as dark glass, whatever its color is in the window. So does the right panel. The accent of a light scheme gets brighter
there, and keeps its strength when that is enough to read it.

With `"backdrop": "picture"` gravify measures the darkest and the lightest place of the picture. As long as text has its
4.5 to 1 on both, `clear` counts as it is. Otherwise text and signs first get stronger, and the share of the picture
that can still be seen is spread over the rest of the slider. So a light picture is seen in full behind light panels, and
about a third of it behind dark ones. The editor says so in a line when it is the case.

On panels that let a background through, cards, fields and lit rows are as clear as the panel: they are as much lighter
or darker than it as `raised` and `hover` are on a solid one. Menus and windows stay solid.

An own picture is a JPEG, PNG, WebP or GIF file of up to 256 MB and 80 megapixels. One that moves and has more than 9.4
megapixels stands still. Any other begins to move at once. Meanwhile a second reader looks at all of its frames for the darkest and the
lightest place. It is always ahead of what is seen, so no frame comes before text and panels are ready for it. They go over
into that within a moment, a few times at most while the film is new, and do not change any more afterwards. It stands while
the window is minimized, hidden or not in front, in full screen, and with "Reduce motion". A frame that asks for 10 ms or less stays for
100 ms, as in browsers.

Values out of range are brought into it. The path of an own picture never gets into an exported file, and
neither do the three settings for it.

"Accent from the playing cover" is a setting and works with every theme.

### Grave

Grave is the head in our icon. The last four names put him into the interface. Each works alone, and one that is left out
means the look of the official client, so older files stay as they are:

```json
"style": { "play_shape": "grave", "playing_sign": "grave", "open_mark": "line", "menu_button": "logo" }
```

The theme "gravify" has all four. In the editor they are under "Shape", and the line under "Line and light". The button has the size
and the click area of the circle and takes its color from `accent`. The signs take `accent` too, and the line takes
`subdued`. None of them can move or hide a part of the window.

### Installed fonts

"Other font" in the editor lists every family that is installed, by its name. The list comes from what gravify knows about
the fonts since its start. No file is opened for it, so the rows are written in the usual font. A font that was installed
while gravify runs is in the list after a restart.

- A theme carries the name only, never the file. Where the font is missing, `font` is used, the editor says so, and the
  name stays in the theme.
- Letters that the font lacks come from our own font, word by word, and after that from the system. A font without any
  letters, such as one of signs, is not used for text. The editor says that too.
- Rows and buttons keep their height. Each line takes the height of our own font, and the capitals of the chosen one stand
  in the middle where ours do.
- Of a family without a bold face, the nearest weight is used. Variable fonts and collections (`.ttc`) work.

## Trying one

`gravify-lab --theme my-theme.json --png out.png` draws the window with a theme file, without starting the program.

Resting on a card shows the whole window in that theme until the pointer leaves. "Preview" on the card keeps it that way:
it stays on over every page. So does a theme whose card is under the pointer when the page changes. A bar at the bottom says so on
each page. "Keep" chooses the theme, "End preview" and a restart go back to the one before. A click on a card chooses it
at once. "Edit" on a card opens the editor with it; a theme that came with gravify is copied first.

## Spicetify

A `color.ini` can be imported with all its schemes. Names that Spicetify themes agree on are read (`main`, `sidebar`,
`card`, `text`, `subtext`, `button`, `player`, `notification-error` and so on). The style sheet `user.css` is not
read: fonts, sizes, moved or hidden parts, animations and pictures in it have no effect. The page says so after an
import and names schemes that were left out.

## In the code

- `gravify-state/src/theme`: the format, the import, the choice of the user, and `Colors::resolve`, which repairs the
  contrast and gives the colors of each place.
- `gravify-ui/src/theme.rs`: widgets write `DARK.text` or `*radius::CARD` as before. Behind each name is a slot of the
  present look, so reading one costs an index. `enter(Region::Side)` changes the colors for what is drawn while its
  result lives, because the library may stand on another color than the page.
- `gravify-ui/src/theme/apply.rs`: goes over from one look to the next. `circle.rs`: opens another theme as a circle. `backdrop.rs`: makes one small blurred texture
  on a thread of its own. `film.rs`: the same for a picture of the user. One that moves is read frame by frame, one ahead of
  what is seen. Only blurred frames are kept, and none of them when all would take more than 32 MiB. `gravify-runtime/src/own_picture.rs` reads the files. A GIF has one canvas that
  stays, and its colors are worked out for its palette and not for each pixel. Nothing is blurred in a frame. The light of the song is such a texture too, of 160 x 100.
- `gravify-ui/src/widgets/eye.rs`: the line of the song and the handle. How loud the parts of a song are is
  worked out in `ThreeBandWaveform::shape`, once per song.
- The color of a cover comes from `Picture::new`, where the picture is decoded, and `Pictures::color` remembers it.
- The theme `original` is drawn with the measured values of the official client, not with derived ones. When this was
  built, 14 pictures of it were byte for byte the same as before there were themes.

New colors in the interface go into `singles!` with two values: the measured one, and how it follows from the ground
for any other theme.
