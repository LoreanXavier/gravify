//! Movement as CSS transitions do it: a fixed time, an easing curve, and a new start from the present value when the
//! target changes on the way.

use rust_glass::animation::Tuning;
use rust_glass::{Context, Id};

pub const PROFILE_SPINNER_SECONDS: f64 = 1.0;
pub const PROFILE_TIMEOUT_SECONDS: f64 = 30.0;
pub const FEED_FADE_MS: f32 = 500.;
pub const FEED_WORD_MS: u64 = 1500;
pub const FEED_FRAME: f64 = 1. / 60.;
pub const HOME_GRADIENT: f32 = 1000.0;
pub const SHORTCUT: f32 = 300.0;
pub const STICKY_CHIPS: f32 = 400.0;
/// How long a pointer may rest on its way into a submenu.
pub const MENU_CROSSING: f64 = 0.25;
pub const TOOLTIP_DELAY: f64 = 0.2;
pub const TOOLTIP_FADE: f64 = 0.2;
pub const TOGGLE_MS: f32 = 150.;
pub const CONTROL_MS: f32 = 50.;
/// The words and the line of a link.
pub(crate) const LINK_MS: f32 = 160.;
pub(crate) const PIP_ENTER_MS: f32 = 125.0;
pub(crate) const PIP_EXIT_MS: f32 = 300.0;
/// The content of a miniplayer that has just opened: how long it takes, how small the cover begins, and how much later the
/// song comes below it.
pub(crate) const PIP_ARRIVE_MS: f32 = 260.;
pub(crate) const PIP_ARRIVE_FROM: f32 = 0.86;
pub(crate) const PIP_ARRIVE_LATER: f64 = 0.06;
pub const CARD_MS: f32 = 200.;
pub const SCROLL_IDLE: f64 = 0.8;
pub const SCROLL_FADE_MS: f32 = 200.;
pub const SHIMMER: f64 = 2.;
/// Ours: the two eyes that say that something is on its way. Each closes once in this time, and is closed or moving for
/// this part of its half. What arrives sooner than the wait never shows them.
pub(crate) const BLINK_SECONDS: f64 = 0.96;
pub(crate) const BLINK_CLOSED: f64 = 0.65;
pub(crate) const LOADING_WAIT: f64 = 0.2;
pub(crate) const LOADING_MS: f32 = 120.;
/// Ours: Grave rises from behind his lines when the program starts. At this part of the way he is highest.
pub(crate) const RISE_SECONDS: f64 = 0.42;
pub(crate) const RISE_TOP: f32 = 0.7;
pub(crate) const RISE_OVER: f32 = 0.07;
pub const CODE_IN: (f32, Curve) = (700.0, Curve(0.16, 1.0, 0.3, 1.0));
pub const CODE_OUT: (f32, Curve) = (500.0, Curve(0.4, 0.0, 1.0, 1.0));
pub const EMBED_COPIED: f64 = 5.0;
/// The line of a song takes the shape of the song.
pub const SHAPE: f32 = 450.0;
pub const EQUALIZER_MS: u64 = 30;
pub const IMAGE_MS: f32 = 250.;
/// Ours, the official client changes pages without any motion: a page grows out of what was clicked.
pub const FLIGHT: Tuning = Tuning::new(0.34, 1.);
/// How dark the page below gets.
pub const FLIGHT_DIM: f32 = 0.45;
/// The size of a page that comes from nowhere, as a part of its final size.
pub const FLIGHT_HERE: f32 = 0.94;
/// Seconds until a row is lit and until it is dark again.
pub const HOVER_IN: f32 = 0.05;
pub const HOVER_OUT: f32 = 0.18;
/// How the highlight lets go of the row before.
pub const HOVER_TRAIL: Tuning = Tuning::new(0.16, 1.);
/// A button gives way, and springs back a little too far.
pub const PRESS: Tuning = Tuning::new(0.1, 1.);
pub const RELEASE: Tuning = Tuning::new(0.24, 0.6);
/// A menu unfolds from the pointer, starting at this part of its size.
pub const OPEN_MS: f32 = 130.;
pub const OPEN_FROM: f32 = 0.95;
/// The next song takes the place of the one before.
pub const SWAP_MS: f32 = 240.;
/// From how far the next clip of a viewer comes, in pixels.
pub const WATCH_SLIDE: f32 = 40.;
/// Seconds between two clips while the wheel turns.
pub const WATCH_APART: f64 = 0.3;
/// The play sign turns into the pause sign.
pub const SIGN_MS: f32 = 120.;
/// Ours: Grave closes one eye while the pointer rests on pause.
pub(crate) const WINK_MS: f32 = 160.;
/// Ours: how Grave moves on his buttons and beside what plays. Each line is a list of milliseconds since the press and
/// the value that is reached there, softly from one to the next. The units are those of [`crate::widgets`]' `Pose`.
pub(crate) mod grave {
    pub type Keys = &'static [(f32, f32)];

    // Pause: he shuts his eyes, and each opens into one half of the triangle.
    pub const SHUTS: Keys = &[(85., 1.), (120., 1.), (230., 0.)];
    pub const CLOSES: Keys = &[(85., 0.), (260., 1.)];
    pub const GIVES_WAY: Keys = &[(90., 1.), (240., -0.35), (340., 0.)];
    pub const LOOKS_BACK: Keys = &[(90., 0.)];
    pub const STANDS_UP: Keys = &[(330., 0.)];
    pub const LANDS: Keys = &[(90., 0.)];
    pub const STOPS_SMILING: Keys = &[(60., 0.)];
    // Play: the triangle splits, he hops and blinks once.
    pub const SPLITS: Keys = &[(170., -0.05), (240., 0.)];
    pub const CROUCHES: Keys = &[(80., 0.7), (190., -0.6), (330., 0.25), (420., 0.)];
    pub const HOPS: Keys = &[(80., 0.), (190., 3.), (330., 0.)];
    pub const BLINKS_AWAKE: Keys = &[(120., 0.), (420., 0.), (490., 1.), (520., 1.), (610., 0.)];
    // The next song or the one before: he looks there.
    pub const LOOKS: Keys = &[(110., 3.4), (330., 3.4), (500., 0.)];
    pub const LEANS: Keys = &[(110., 5.), (330., 5.), (520., 0.)];
    // The song is saved: his eyes close and smile, and he bounces twice.
    pub const BEAMS: Keys = &[(70., 1.), (850., 1.), (960., 0.)];
    pub const SMILES: Keys = &[(60., 0.), (150., 1.), (780., 1.), (860., 0.)];
    pub const BOUNCES: Keys = &[(90., 0.), (200., 2.6), (330., 0.), (440., 1.6), (560., 0.)];
    /// Now and then while music plays, this many seconds apart.
    pub const BLINKS: Keys = &[(70., 1.), (100., 1.), (190., 0.)];
    pub const BLINK_APART: (f64, f64) = (15., 30.);
    // The small one: his eyes droop, he fights it once, and sleeps. Awake he is at once.
    pub const DOZES: Keys = &[(260., 0.), (620., 0.45), (760., 0.3), (1250., 1.)];
    pub const WAKES: Keys = &[(130., 0.)];
    // The large one nods, all in units of his drawing and degrees. How long that takes is in `gravify_beat::Head`. While
    // there is a beat he holds his head this much higher, and with each nod it goes down so far.
    pub const RISES: f32 = 2.4;
    pub const BOWS: f32 = 5.;
    /// His eyes go down further than his head, and his lines follow it.
    pub const EYES_BOW: f32 = 1.3;
    pub const LINES_BOW: f32 = 2.2;
    /// To one side and to the other in turn, further with each fourth and eighth nod, when he also looks there.
    pub const LEANS_OVER: f32 = 2.6;
    pub const LEANS_MORE: f32 = 3.4;
    pub const GLANCES: f32 = 2.2;
    /// Without a beat he swings slowly.
    pub const SWINGS: f32 = 4.;
    /// Seconds between two nods when nobody knows the song.
    pub const CALM: f64 = 0.62;
    /// Seconds between two frames while he falls asleep.
    pub const DANCES: f64 = 1. / 120.;
}
/// Seconds the pointer has to stay on a link before its page is fetched.
pub const REST: f64 = 0.12;
/// What had to be loaded appears under the header that was already there.
pub const ARRIVE_MS: f32 = 220.;
/// Another theme opens as a circle from the pointer.
pub const THEME_OPENS: (f32, Curve) = (400., Curve(0.33, 0., 0.4, 1.));
/// The same theme with another color goes over into it.
pub const THEME_MS: f32 = 280.;
/// Seconds the pointer rests on a theme before the window shows it, and after it left before the own one is back.
pub const THEME_REST: f64 = 0.3;
pub const THEME_LEAVE: f64 = 0.15;
/// The picture behind the panels changes with the song.
pub const BACKDROP_MS: f32 = 700.;
/// Seconds from one step of that to the next.
pub(crate) const BACKDROP_STEP: f64 = 1. / 60.;
pub const DIALOG_MS: f32 = 300.0;

/// Seconds without an answer until a page says that the server is slow.
pub(crate) const SLOW: f64 = 8.;
/// So long the menu of a selection waits for songs that are not there yet.
pub(crate) const MENU_WAITS: f64 = 10.;
/// Seconds until the first window says that it waits for the stored session.
pub(crate) const LOCKED: f64 = 3.;
/// From the plus to the check and back. The check starts to grow at `TICK_START` of the way.
pub(crate) const SAVE_SECONDS: f64 = 0.136 + 0.182;
pub(crate) const SAVE_OFF_SECONDS: f64 = 0.333;
pub(crate) const TICK_START: f32 = 0.43;
/// The sparks around a sign that was clicked, and the ring that leaves it.
pub(crate) const BURST_START: f32 = 0.12;
pub(crate) const BURST_SECONDS: f64 = 0.65;
pub(crate) const HALO: (f32, f32) = (0.033, 0.4);
/// Ours: the sheet with the playlists comes out of the sign and goes back into it.
pub(crate) const SHEET_IN: (f32, Curve) = (180., Curve(0.2, 0.9, 0.3, 1.0));
pub(crate) const SHEET_OUT: (f32, Curve) = (110., Curve::EASE_IN);
/// How long the pointer rests on a folder before it opens, and on another row before the open one closes.
pub(crate) const SHEET_REST: f64 = 0.15;
pub(crate) const SHEET_CROSSING: f64 = 0.5;

/// The window of an update: one step of the progress, and the icon that opens into a window.
pub(crate) const UPDATE_RISE_MS: f32 = 400.0;
pub(crate) const UPDATE_OPEN_MS: f32 = 600.0;
pub(crate) const UPDATE_BUTTON_MS: f32 = 240.0;
/// The large cover on its way out of the page and back into it.
pub(crate) const COVER_FLIGHT: Tuning = Tuning::new(0.4, 0.86);
pub(crate) const COVER_BACK: Tuning = Tuning::new(0.3, 1.);
/// How it follows the pointer.
pub(crate) const COVER_LEAN: Tuning = Tuning::new(0.45, 0.72);
pub(crate) const COVER_LIFT: Tuning = Tuning::new(0.3, 1.);
pub const COPIED_SECONDS: f64 = 2.;

pub const LIBRARY_SLIDE_MS: f32 = 150.0;
/// What is in a folder slides out from under it.
pub const LIBRARY_FOLD: Tuning = Tuning::new(0.2, 1.);
pub const LIBRARY_SEARCH_MS: f32 = 300.0;
pub const LIBRARY_SEARCH: Curve = Curve(0.3, 0.0, 0.4, 1.0);
pub const LIBRARY_POPUP_MS: f32 = 100.0;
pub(crate) const CREATE_MS: f32 = 200.0;
pub const DROP_PULSE: f64 = 0.5;
pub const DRAG_HOVER: f64 = 0.5;
pub const LIBRARY_TIP: f64 = 0.2;
pub const FOLDER_TIP: f64 = 1.0;

pub const PLAYLIST_SEARCH: f32 = 220.;
pub const ABOUT_ZOOM: f32 = 250.;
/// One picture of an artist pushes the last one out.
pub const PICTURE_TURN_MS: f32 = 500.;
pub const PIN_ALBUM: f32 = 300.;
pub const COUNTDOWN_TICK: std::time::Duration = std::time::Duration::from_secs(1);
pub const PASTE_INTERVAL: f64 = 0.5;

/// `cubic-bezier(x1, y1, x2, y2)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve(pub f32, pub f32, pub f32, pub f32);

impl Curve {
    pub const LINEAR: Self = Self(0.0, 0.0, 1.0, 1.0);
    pub const EASE: Self = Self(0.25, 0.1, 0.25, 1.0);
    pub const EASE_IN: Self = Self(0.42, 0.0, 1.0, 1.0);
    pub const EASE_OUT: Self = Self(0.0, 0.0, 0.58, 1.0);
    pub const EASE_IN_OUT: Self = Self(0.42, 0.0, 0.58, 1.0);
    pub const PRODUCTIVE: Self = Self(0.3, 0.0, 0.0, 1.0);
    pub const ENTER: Self = Self(0.0, 0.0, 0.2, 1.0);
    pub const EXIT: Self = Self(0.8, 0.0, 1.0, 1.0);
    /// Goes too far and comes back.
    pub const SPRING: Self = Self(0.34, 1.56, 0.64, 1.0);
    pub const TOAST: Self = Self(0.4, 0.0, 0.2, 1.0);

    pub fn at(self, x: f32) -> f32 {
        if x <= 0.0 || x >= 1.0 || self == Self::LINEAR {
            return x.clamp(0.0, 1.0);
        }
        let point = |a: f32, b: f32, t: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        // x grows with t, so halving always finds it.
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let middle = (low + high) / 2.0;
            if point(self.0, self.2, middle) < x {
                low = middle;
            } else {
                high = middle;
            }
        }
        point(self.1, self.3, (low + high) / 2.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Transition {
    from: f32,
    to: f32,
    start: f64,
}

/// The value on its way to `target`. The first call starts at the target.
pub fn transition(ctx: &mut Context, id: Id, target: f32, ms: f32, curve: Curve) -> f32 {
    let id = id.with("transition");
    let now = ctx.time;
    let seconds = if ctx.theme.reduce_motion { 0.0 } else { f64::from(ms) / 1000.0 };
    let mut t = ctx.try_get(id).unwrap_or(Transition { from: target, to: target, start: f64::NEG_INFINITY });
    let value = |t: &Transition| {
        let part = if seconds > 0.0 { ((now - t.start) / seconds).min(1.0) as f32 } else { 1.0 };
        t.from + (t.to - t.from) * curve.at(part)
    };
    if t.to != target {
        t = Transition { from: value(&t), to: target, start: now };
    }
    ctx.set(id, t);
    if now - t.start < seconds {
        ctx.request_repaint();
    }
    value(&t)
}

pub fn fade(ctx: &mut Context, id: Id, on: bool, ms: f32, curve: Curve) -> f32 {
    transition(ctx, id, if on { 1.0 } else { 0.0 }, ms, curve)
}

/// How far something is that began at `start`. Unlike [`fade`] it also runs for what was not there before.
pub(crate) fn part_of(ctx: &mut Context, start: f64, ms: f32, curve: Curve) -> f32 {
    let part = ((ctx.time - start) * 1000.0 / f64::from(ms)) as f32;
    if ctx.theme.reduce_motion || part >= 1.0 {
        return 1.0;
    }
    ctx.request_repaint();
    curve.at(part.max(0.0))
}

/// The edge of the closed Now Playing view swings out a little too far and back.
pub(crate) const PEEK_MS: f32 = 500.;
pub(crate) const PEEK_IN: Curve = Curve(0.47, 0., 0.23, 1.38);
pub(crate) const STORAGE_POLL: f64 = 1.5;
pub(crate) const EQ_TRANSITION_MS: f32 = 300.;
pub(crate) const LYRIC_TRANSLATE_MS: f32 = 200.;
pub(crate) const LYRIC_COLOR_MS: f32 = 250.0;
pub(crate) const LYRIC_HOVER_MS: f32 = 100.0;
pub(crate) const LYRIC_FOCUS_GUARD: f64 = 0.05;
pub(crate) const LYRIC_SCROLL_PAUSE: f64 = 0.4;
/// Our lyrics. A line runs after its place, and one further away a little later.
pub(crate) const VERSE: Tuning = Tuning::new(0.44, 0.92);
pub(crate) const VERSE_LATER: f32 = 0.035;
pub(crate) const VERSE_LIGHT: Tuning = Tuning::new(0.3, 1.0);
pub(crate) const VERSE_ARRIVES: Tuning = Tuning::new(0.5, 1.0);
/// Seconds the lines stay where the wheel left them.
pub(crate) const LYRIC_FREE: f64 = 4.0;
pub(crate) const ROOM_MS: f32 = 700.0;
/// The light behind the lyrics: how fast it answers to the sound, and how far it goes in a second.
pub(crate) const BREATH_IN: Tuning = Tuning::new(0.5, 1.0);
pub(crate) const BREATH_OUT: Tuning = Tuning::new(2.4, 1.0);
pub(crate) const BREATH_MEMORY: f32 = 20.0;
/// Seconds from one step of it to the next. In this time a color changes by 1 or 2 of 255, and by 4 when silence
/// turns loud.
pub(crate) const BREATH_STEP: f64 = 0.1;
pub(crate) const DRIFT: f32 = 0.12;
pub(crate) const DRIFT_LOUD: f32 = 0.5;
pub(crate) const CARD_GROWS_MS: f32 = 300.0;
pub(crate) const OVERLAY_IN: f64 = 0.2;
pub(crate) const QUEUE_IN: f64 = 0.3;
pub(crate) const QUEUE_CURVE: Curve = Curve(0.25, 0.1, 0.35, 1.0);
pub(crate) const OVERLAY_ENTER: Curve = Curve(0.9, 0.0, 0.0, 1.0);
pub(crate) const OVERLAY_EXIT: Curve = Curve(0.5, 0.0, 0.3, 1.0);
pub(crate) const OVERLAY_OUT: f64 = 0.3;
pub(crate) const VISUAL_RESIZE_MS: f32 = 1000.0;

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::vec2;

    #[test]
    fn curves_match_the_values_of_a_browser() {
        // Known values of the named CSS curves.
        for (curve, x, y) in [
            (Curve::EASE, 0.5, 0.8024),
            (Curve::EASE_IN_OUT, 0.25, 0.1291),
            (Curve::EASE_OUT, 0.5, 0.6846),
            (Curve::LINEAR, 0.3, 0.3),
        ] {
            assert!((curve.at(x) - y).abs() < 0.001, "{curve:?} at {x}: {}", curve.at(x));
        }
        assert_eq!((Curve::EXIT.at(0.0), Curve::EXIT.at(1.0), Curve::EXIT.at(7.0)), (0.0, 1.0, 1.0));
    }

    #[test]
    fn a_new_target_starts_from_where_it_is() {
        let mut ctx = Context::new();
        let id = Id::new("x");
        let mut at = |time: f64, to: f32| {
            ctx.begin_frame(vec2(10.0, 10.0), 1.0, time, &[]);
            let v = transition(&mut ctx, id, to, 100.0, Curve::LINEAR);
            let more = ctx.wants_repaint();
            ctx.end_frame();
            (v, more)
        };
        assert_eq!(at(1.0, 0.0).0, 0.0);
        assert_eq!(at(2.0, 1.0).0, 0.0);
        assert!((at(2.05, 1.0).0 - 0.5).abs() < 1e-3);
        assert!((at(2.05, 0.0).0 - 0.5).abs() < 1e-3);
        assert!((at(2.1, 0.0).0 - 0.25).abs() < 1e-3);
        assert_eq!(at(2.3, 0.0).0, 0.0);
    }
}

pub mod shell {
    pub const TRANSPORT: f64 = 0.1;
    pub const MARQUEE_SPEED: f64 = 30.;
    pub const VIDEO_PREVIEW: f64 = 0.05;
    pub const VOLUME: f64 = 0.025;
    pub const SUGGESTION_TIP: f64 = 1.;
    pub const SEARCH: f64 = 0.2;
    pub const TIP: f64 = 0.2;
    pub const QUEUE_HOVER: f64 = 0.5;
}

pub(crate) const QUEUE_TITLE_DELAY: f64 = 1.0;
pub(crate) const TITLE_MARQUEE_DELAY: f64 = 1.0;
pub(crate) const TITLE_MARQUEE_SPEED: f32 = 40.0;

pub const DOUBLE_HIT: f64 = 0.300;
/// Finding the key and tempo of a song is shown when it takes longer than this, and one round of its dots.
pub(crate) const LISTENS_AFTER: f64 = 0.5;
pub(crate) const LISTENS_SECONDS: f64 = 1.2;
pub const KEY_TEMPO_POPUP_MS: f32 = 140.0;
pub const KEY_TEMPO_KEY_MS: f32 = 80.0;
pub const TAP_TEMPO_RESET: f64 = 2.5;
