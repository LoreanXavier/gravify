//! A picture of the user, from its file to the texture behind the panels, on a thread of its own. One that moves is read
//! frame by frame: one is on the screen, the next one waits until its time has come, and nothing is done meanwhile.

use super::backdrop::{blur, bright, size, span, vivid, Span};
use gravify_model::RgbColor;
use gravify_state::pictures::{Frames, OpenPicture, Opened};
use gravify_state::Picture;
use rust_glass::Waker;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// So many pixels are looked at for the colors of a picture that moves. After that anything may come, and text gets
/// ready for it.
const LOOKED_AT: u64 = 3 << 30;
/// The most that the picture in the editor has, and the one in which colors are measured.
const SMALL: (u32, u32) = (240, 240);
/// The more blurred a picture is, the closer its colors are. They are measured at these steps of the slider.
const STEPS: [u32; 4] = [0, 30, 60, 90];
/// So many bytes of blurred frames stay in memory, so that a short film is only blurred once. Of a longer one none do.
const KEPT: usize = 32 << 20;
/// How long somebody who writes the file may take from one piece to the next.
const WRITES: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wish {
    pub path: Arc<str>,
    /// In 1/100.
    pub blur: u32,
    /// What is seen where the picture is transparent.
    pub window: RgbColor,
    pub moves: bool,
}

/// The darkest and the lightest color in the frames of a picture that moves, for each of [`STEPS`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Measured {
    version: u64,
    path: Arc<str>,
    window: RgbColor,
    spans: [Span; STEPS.len()],
    /// Of all frames, and not only of those that come next.
    pub all: bool,
}

impl Measured {
    pub fn span(&self, blur: u32) -> Span {
        // The step before it, which has the stronger colors.
        self.spans[STEPS.iter().rposition(|step| *step <= blur).unwrap_or(0)]
    }
}

pub(super) struct First {
    pub picture: Picture,
    /// For the editor, not blurred.
    pub small: Picture,
    pub span: Span,
    /// The mean colors at the left, the right, the upper and the lower edge, then of all of it.
    pub edges: [RgbColor; 4],
    pub mean: RgbColor,
    /// Width by height.
    pub shape: f32,
    /// There is more than one frame.
    pub moves: bool,
    /// How long it stands.
    pub stands: Duration,
}

pub(super) struct Next {
    pub picture: Picture,
    pub stands: Duration,
    /// How long it took to make.
    pub took: Duration,
    /// Text has to be ready for these colors from now on. They only ever get further apart.
    pub known: Option<Measured>,
}

pub(super) enum Told {
    First(Box<First>),
    Next(Box<Next>),
    /// The file is another one now.
    Changed,
}

pub(super) enum News {
    Told(Told),
    /// It comes, and the window is told when.
    Later,
    /// Nothing comes any more. What is seen stays.
    Over,
}

#[derive(Default)]
struct Desk {
    told: Option<Told>,
    /// Somebody looked and found nothing.
    missed: bool,
    /// Nobody looks any more.
    left: bool,
    over: bool,
}

#[derive(Default)]
struct Shared(Mutex<Desk>, Condvar);

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self, mut desk: MutexGuard<'_, Desk>, wake: Option<&Waker>) {
        let missed = std::mem::take(&mut desk.missed);
        drop(desk);
        self.1.notify_all();
        if let Some(wake) = wake.filter(|_| missed) {
            wake.wake();
        }
    }
}

/// The side of the window. The thread ends with it.
pub(super) struct Film(Arc<Shared>);

impl Drop for Film {
    fn drop(&mut self) {
        self.0.desk().left = true;
        self.0 .1.notify_all();
    }
}

/// The side of the thread. However that ends, the window hears of it.
struct Teller(Arc<Shared>, Option<Waker>);

impl Drop for Teller {
    fn drop(&mut self) {
        let mut desk = self.0.desk();
        desk.over = true;
        self.0.changed(desk, self.1.as_ref());
    }
}

/// All of these give `None` when nobody wants to know any more.
impl Teller {
    /// Waits until there is room for the next one.
    fn room(&self) -> Option<MutexGuard<'_, Desk>> {
        let wait = |desk: &mut Desk| desk.told.is_some() && !desk.left;
        let desk = self.0 .1.wait_while(self.0.desk(), wait).unwrap_or_else(|e| e.into_inner());
        (!desk.left).then_some(desk)
    }

    fn tell(&self, told: Told) -> Option<()> {
        let mut desk = self.room()?;
        desk.told = Some(told);
        self.0.changed(desk, self.1.as_ref());
        Some(())
    }

    fn pause(&self, time: Duration) -> Option<()> {
        let all = self.0 .1.wait_timeout_while(self.0.desk(), time, |desk| !desk.left);
        (!all.unwrap_or_else(|e| e.into_inner()).0.left).then_some(())
    }
}

type Work = Box<dyn FnOnce() + Send>;

/// One thread for each file, and the newest work that waits for it. A slider asks for the same picture many times a second,
/// and a path may lead to a computer that does not answer.
#[derive(Clone, Default)]
pub(super) struct Readers(Arc<Mutex<HashMap<Arc<str>, Option<Work>>>>);

impl Readers {
    fn go(&self, path: Arc<str>, work: Work) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(next) = all.get_mut(&path) {
            *next = Some(work);
            return;
        }
        all.insert(path.clone(), None);
        drop(all);
        let readers = self.clone();
        std::thread::spawn(move || {
            let mut next = Some(work);
            while let Some(work) = next {
                // A damaged file must not take more with it than its own work.
                let _ = catch_unwind(AssertUnwindSafe(work));
                let mut all = readers.0.lock().unwrap_or_else(|e| e.into_inner());
                next = all.get_mut(&path).and_then(Option::take);
                if next.is_none() {
                    all.remove(&path);
                }
            }
        });
    }
}

impl Film {
    pub fn start(
        readers: &Readers,
        open: OpenPicture,
        wish: Wish,
        known: Option<Measured>,
        wake: Option<Waker>,
    ) -> Self {
        let shared = Arc::<Shared>::default();
        let (to, path) = (Teller(shared.clone(), wake), wish.path.clone());
        let work = move || {
            if to.room().is_some() {
                run(open, &wish, known, &to);
            }
        };
        readers.go(path, Box::new(work));
        Self(shared)
    }

    pub fn news(&self) -> News {
        let mut desk = self.0.desk();
        match desk.told.take() {
            Some(told) => {
                self.0 .1.notify_all();
                News::Told(told)
            }
            None if desk.over => News::Over,
            None => {
                desk.missed = true;
                News::Later
            }
        }
    }

    /// Waits for the next one. Only the lab and the tests may do that.
    pub fn finish(&self) {
        let wait = |desk: &mut Desk| desk.told.is_none() && !desk.over;
        drop(self.0 .1.wait_while(self.0.desk(), wait));
    }
}

/// The frames of one run through the file, as they are seen.
struct Reader {
    frames: Box<dyn Frames>,
    window: RgbColor,
    /// Nothing is transparent any more, and with `strong` the colors are strong, too.
    ready: bool,
    strong: bool,
}

impl Reader {
    /// `strong` is for frames that are not blurred. The others get their strong colors afterwards.
    fn new(mut frames: Box<dyn Frames>, window: RgbColor, strong: bool) -> Self {
        let seen = move |color| {
            let [r, g, b, _] = over(color, window);
            let c = if strong { vivid([r, g, b]) } else { RgbColor::new(r, g, b) };
            [c.r, c.g, c.b, 255]
        };
        Self { ready: frames.recolor(Box::new(seen)), frames, window, strong }
    }

    fn picture(&self, within: (u32, u32), more: u32) -> Picture {
        let mut p = self.frames.picture(within);
        if !self.ready {
            p.rgba.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] < 255).for_each(|p| *p = over(*p, self.window));
        }
        blur(&mut p, more);
        if !self.ready || !self.strong {
            for pixel in p.rgba.as_chunks_mut::<4>().0 {
                let c = vivid([pixel[0], pixel[1], pixel[2]]);
                *pixel = [c.r, c.g, c.b, 255];
            }
        }
        p
    }
}

/// On the color of the window.
fn over(c: [u8; 4], window: RgbColor) -> [u8; 4] {
    let ground = [window.r, window.g, window.b].map(u32::from);
    let a = u32::from(c[3]);
    let on = |i: usize| ((u32::from(c[i]) * a + ground[i] * (255 - a) + 127) / 255) as u8;
    [on(0), on(1), on(2), 255]
}

fn run(open: OpenPicture, wish: &Wish, known: Option<Measured>, to: &Teller) -> Option<()> {
    let Opened { frames, version } = open(&wish.path)?;
    let mut film = Reader::new(frames, wish.window, wish.blur == 0);
    let stands = film.frames.next()?;
    let mut first = First::of(&film, wish, stands);
    let edges = first.edges;
    let mut next = film.frames.next();
    first.moves = next.is_some();
    let goes_on = first.moves && wish.moves;
    let known = known.filter(|k| (k.version, &k.path, k.window) == (version, &wish.path, wish.window));
    if let Some(known) = known.as_ref().filter(|_| goes_on) {
        first.span = known.span(wish.blur);
    }
    to.tell(Told::First(Box::new(first)))?;
    if !goes_on {
        return None;
    }
    let mut ahead = known.is_none().then(|| Ahead::start(open, wish, version, edges));
    let mut keeps = wish.blur > 0;
    // The first round begins with the second frame.
    let mut n = 1;
    loop {
        let mut kept = (keeps && n == 0).then(Vec::new);
        let mut bytes = 0;
        while let Some(mut stands) = next {
            drop(to.room()?);
            let begun = Instant::now();
            let known = known_before(&mut ahead, n, to)?;
            let picture = film.picture(size_of_frame(wish.blur), wish.blur);
            // What looks the same is not drawn again.
            loop {
                (n, next) = (n + 1, film.frames.next());
                match next {
                    Some(more) if !film.frames.changed() && stands < Duration::from_secs(5) => stands += more,
                    _ => break,
                }
            }
            bytes += picture.rgba.len();
            keeps &= bytes <= KEPT;
            match &mut kept {
                Some(all) if keeps => all.push((picture.clone(), stands)),
                _ => kept = None,
            }
            to.tell(Told::Next(Box::new(Next { picture, stands, took: begun.elapsed(), known })))?;
        }
        loop {
            drop(to.room()?);
            film = match open(&wish.path) {
                Some(opened) if opened.version == version => Reader::new(opened.frames, wish.window, wish.blur == 0),
                other => return settle(open, wish, other.map(|o| o.version), to),
            };
            let Some(all) = &kept else { break };
            for (n, (picture, stands)) in all.iter().enumerate() {
                drop(to.room()?);
                let known = known_before(&mut ahead, n, to)?;
                let (picture, stands) = (picture.clone(), *stands);
                to.tell(Told::Next(Box::new(Next { picture, stands, took: Duration::ZERO, known })))?;
            }
        }
        (n, next) = (0, film.frames.next());
        next?;
    }
}

/// The file is gone, or another one. Whoever writes it may not be through, so it has to stay the same for a moment.
/// When there is none the last frame stays.
fn settle(open: OpenPicture, wish: &Wish, mut last: Option<u64>, to: &Teller) -> Option<()> {
    let tries = if last.is_some() { 60 } else { 6 };
    for _ in 0..tries {
        to.pause(WRITES)?;
        let now = open(&wish.path).map(|opened| opened.version);
        if now.is_some() && now == last {
            return to.tell(Told::Changed);
        }
        last = now;
    }
    None
}

/// What was seen by the [`Ahead`].
#[derive(Default)]
struct Seen {
    look: Look,
    frames: usize,
    /// That were all of them.
    through: bool,
    /// Nobody wants to know any more.
    left: bool,
}

/// A second reader looks for the darkest and the lightest colors while the film plays already. It only needs small
/// frames, so it is always some frames ahead, and no frame is shown before text is ready for it.
struct Ahead {
    seen: Arc<(Mutex<Seen>, Condvar)>,
    about: Measured,
    /// For so many frames the window knows the colors.
    told: usize,
}

impl Drop for Ahead {
    fn drop(&mut self) {
        seen(&self.seen).left = true;
    }
}

fn seen(seen: &(Mutex<Seen>, Condvar)) -> MutexGuard<'_, Seen> {
    seen.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// However that reader ends, the film goes on. Where it could not see everything, anything may come.
struct Looks(Arc<(Mutex<Seen>, Condvar)>);

impl Drop for Looks {
    fn drop(&mut self) {
        let mut now = seen(&self.0);
        if !now.through {
            (now.look, now.through) = (Look::of_anything(), true);
        }
        drop(now);
        self.0 .1.notify_all();
    }
}

impl Ahead {
    fn start(open: OpenPicture, wish: &Wish, version: u64, edges: [RgbColor; 4]) -> Self {
        let all = Arc::<(Mutex<Seen>, Condvar)>::default();
        let about = Measured {
            version,
            path: wish.path.clone(),
            window: wish.window,
            spans: [[BLACK; 2]; STEPS.len()],
            all: false,
        };
        let (to, path, window) = (Looks(all.clone()), wish.path.clone(), wish.window);
        std::thread::spawn(move || {
            let opened = open(&path).filter(|opened| opened.version == version)?;
            let mut film = Reader::new(opened.frames, window, true);
            let (mut look, mut left) = (Look::default(), LOOKED_AT);
            while film.frames.next().is_some() {
                let (w, h) = film.frames.size();
                // A frame costs something even when it is small.
                left = left.checked_sub((u64::from(w) * u64::from(h)).max(1 << 16))?;
                if film.frames.changed() {
                    // Whole pixels for one, which is the fastest way to make it smaller.
                    let part = w.div_ceil(SMALL.0).max(h.div_ceil(SMALL.1));
                    look.at(&film.picture(((w / part).max(1), (h / part).max(1)), 0), edges);
                }
                let mut now = seen(&to.0);
                if now.left {
                    return None;
                }
                (now.look, now.frames) = (look, now.frames + 1);
                drop(now);
                to.0 .1.notify_all();
            }
            seen(&to.0).through = true;
            Some(())
        });
        Self { seen: all, about, told: 0 }
    }
}

/// The colors that text has to be ready for before the frame `n` is shown, when that is something new.
fn known_before(ahead: &mut Option<Ahead>, n: usize, to: &Teller) -> Option<Option<Measured>> {
    let Some(Ahead { seen: all, about, told }) = ahead else { return Some(None) };
    let mut now = seen(all);
    while now.frames <= n && !now.through {
        now = all.1.wait_timeout(now, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        drop(to.room()?);
    }
    if n < *told && !now.through {
        return Some(None);
    }
    (*told, about.all) = (now.frames, now.through);
    about.spans = now.look.0.map(|span| span.map(|(_, color)| color));
    let known = about.clone();
    drop(now);
    if known.all {
        *ahead = None;
    }
    Some(Some(known))
}

/// A blurred frame needs fewer pixels than a picture that is made only once.
fn size_of_frame(blur: u32) -> (u32, u32) {
    let (w, h) = size(blur);
    if blur == 0 {
        (w, h)
    } else {
        (w.min(640), h.min(400))
    }
}

/// The colors at both ends of all that was looked at, with how bright they are.
#[derive(Clone, Copy)]
struct Look([[(f32, RgbColor); 2]; STEPS.len()]);

const BLACK: RgbColor = RgbColor::new(0, 0, 0);

impl Default for Look {
    fn default() -> Self {
        Self([[(f32::INFINITY, BLACK), (-1., BLACK)]; STEPS.len()])
    }
}

impl Look {
    fn of_anything() -> Self {
        Self([[(0., BLACK), (1., RgbColor::new(255, 255, 255))]; STEPS.len()])
    }

    /// `p` is not blurred.
    fn at(&mut self, p: &Picture, edges: [RgbColor; 4]) {
        for (ends, step) in self.0.iter_mut().zip(STEPS) {
            let mut p = p.clone();
            blur(&mut p, step);
            for color in span(&p).into_iter().chain(edges) {
                let light = bright([color.r, color.g, color.b]);
                if light < ends[0].0 {
                    ends[0] = (light, color);
                }
                if light > ends[1].0 {
                    ends[1] = (light, color);
                }
            }
        }
    }
}

impl First {
    fn of(film: &Reader, wish: &Wish, stands: Duration) -> Self {
        let small = film.picture(SMALL, 0);
        let picture = film.picture(size(wish.blur), wish.blur);
        let (w, h) = (small.width as usize, small.height as usize);
        let pixels = small.rgba.as_chunks::<4>().0;
        let edges = [
            mean(pixels.iter().step_by(w)),
            mean(pixels.iter().skip(w - 1).step_by(w)),
            mean(pixels[..w].iter()),
            mean(pixels[(h - 1) * w..].iter()),
        ];
        let (w, h) = film.frames.size();
        Self {
            span: span(&picture),
            edges,
            mean: mean(pixels.iter()),
            shape: w as f32 / h as f32,
            small,
            picture,
            moves: false,
            stands,
        }
    }
}

fn mean<'a>(pixels: impl Iterator<Item = &'a [u8; 4]>) -> RgbColor {
    let (mut sum, mut count) = ([0u64; 3], 0);
    for pixel in pixels {
        sum.iter_mut().zip(pixel).for_each(|(sum, c)| *sum += u64::from(*c));
        count += 1;
    }
    let [r, g, b] = sum.map(|sum| (sum / count.max(1)) as u8);
    RgbColor::new(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    /// One color for each frame. The path says which file it is.
    struct Plain(Vec<[u8; 4]>, usize);

    impl Frames for Plain {
        fn next(&mut self) -> Option<Duration> {
            self.1 += 1;
            (self.1 <= self.0.len()).then_some(Duration::from_millis(40))
        }

        fn size(&self) -> (u32, u32) {
            (16, 10)
        }

        fn picture(&self, _: (u32, u32)) -> Picture {
            Picture::new(16, 10, self.0[self.1 - 1].repeat(160))
        }
    }

    const GREYS: [u8; 5] = [90, 200, 30, 120, 90];

    fn greys() -> Vec<[u8; 4]> {
        GREYS.map(|g| [g, g, g, 255]).to_vec()
    }

    fn opened(frames: Vec<[u8; 4]>, version: u64) -> Option<Opened> {
        Some(Opened { frames: Box::new(Plain(frames, 0)), version })
    }

    fn wish(blur: u32) -> Wish {
        Wish { path: "a".into(), blur, window: RgbColor::new(0, 0, 255), moves: true }
    }

    fn start(open: OpenPicture, wish: Wish, known: Option<Measured>) -> Film {
        Film::start(&Readers::default(), open, wish, known, None)
    }

    fn told(film: &Film) -> Option<Told> {
        film.finish();
        match film.news() {
            News::Told(told) => Some(told),
            News::Over => None,
            News::Later => panic!("it was waited for"),
        }
    }

    fn grey(p: &Picture) -> u8 {
        p.rgba[0]
    }

    fn next(film: &Film) -> Next {
        match told(film) {
            Some(Told::Next(next)) => *next,
            _ => panic!("no frame"),
        }
    }

    #[test]
    fn a_film_begins_at_once_goes_round_and_says_which_colors_come() {
        let film = start(|_| opened(greys(), 1), wish(0), None);
        let Some(Told::First(first)) = told(&film) else { panic!() };
        assert!(first.moves && grey(&first.picture) == 90 && first.shape == 1.6);
        assert_eq!((first.stands, first.span.map(|c| c.r)), (Duration::from_millis(40), [90; 2]));
        let (mut seen, mut known) = (Vec::new(), None::<Measured>);
        for _ in 0..12 {
            let next = next(&film);
            if let Some(new) = next.known {
                let wider = |old: &Measured| {
                    (0..=90).all(|b| {
                        let ([a, b], [c, d]) = (old.span(b), new.span(b));
                        !old.all && c.r <= a.r && d.r >= b.r
                    })
                };
                assert!(known.as_ref().is_none_or(wider));
                known = Some(new);
            }
            let (grey, [dark, light]) = (grey(&next.picture), known.as_ref().unwrap().span(0));
            assert!((dark.r..=light.r).contains(&grey), "text is ready for it");
            seen.push(grey);
        }
        assert_eq!(seen, [200, 30, 120, 90, 90, 200, 30, 120, 90, 90, 200, 30]);
        // Another thread looks at all of it, and nobody says how fast that one is.
        let end = Instant::now() + Duration::from_secs(20);
        while !known.as_ref().is_some_and(|known| known.all) && Instant::now() < end {
            known = next(&film).known.or(known);
        }
        let known = known.filter(|known| known.all).unwrap();
        for blur in [0, 50, 100] {
            assert_eq!(known.span(blur).map(|c| c.r), [30, 200], "over all frames");
        }

        // With another blur nothing has to be looked at again, and the first frame has the whole span.
        let film = start(|_| opened(greys(), 1), wish(40), Some(known.clone()));
        let Some(Told::First(first)) = told(&film) else { panic!() };
        assert_eq!(first.span, known.span(40));
        assert!((0..12).all(|_| next(&film).known.is_none()));
    }

    /// It is made for a while, and comes from memory afterwards.
    #[test]
    fn a_short_blurred_film_is_only_read_twice_and_looks_the_same_afterwards() {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        struct Counted(Plain);
        impl Frames for Counted {
            fn next(&mut self) -> Option<Duration> {
                self.0.next()
            }
            fn size(&self) -> (u32, u32) {
                self.0.size()
            }
            fn picture(&self, within: (u32, u32)) -> Picture {
                if within == size_of_frame(40) {
                    MADE.fetch_add(1, Ordering::SeqCst);
                }
                self.0.picture(within)
            }
        }
        let open: OpenPicture = |_| {
            let frames = Box::new(Counted(Plain(greys(), 0)));
            Some(Opened { frames, version: 1 })
        };
        let film = start(open, wish(40), None);
        told(&film).unwrap();
        let seen: Vec<_> = (0..34).map(|_| grey(&next(&film).picture)).collect();
        assert!(seen.iter().zip(GREYS.iter().cycle().skip(1)).all(|(a, b)| a == b), "{seen:?}");
        assert_eq!(MADE.load(Ordering::SeqCst), 10, "the first one, four more, and one whole round");
    }

    #[test]
    fn frames_that_look_the_same_are_one() {
        struct Holds(Plain);
        impl Frames for Holds {
            fn next(&mut self) -> Option<Duration> {
                self.0.next()
            }
            fn size(&self) -> (u32, u32) {
                self.0.size()
            }
            fn picture(&self, within: (u32, u32)) -> Picture {
                self.0.picture(within)
            }
            fn changed(&self) -> bool {
                self.0 .1 < 2 || self.0 .0[self.0 .1 - 1] != self.0 .0[self.0 .1 - 2]
            }
        }
        let open: OpenPicture = |_| {
            let frames = [10, 20, 20, 20, 30].map(|g| [g, g, g, 255]).to_vec();
            Some(Opened { frames: Box::new(Holds(Plain(frames, 0))), version: 1 })
        };
        let film = start(open, wish(0), None);
        told(&film).unwrap();
        let seen: Vec<_> = (0..4).map(|_| next(&film)).map(|n| (grey(&n.picture), n.stands.as_millis())).collect();
        assert_eq!(seen, [(20, 120), (30, 40), (10, 40), (20, 120)]);
    }

    /// A slider asks for another blur many times a second.
    #[test]
    fn a_file_has_one_reader_and_the_last_wish_counts() {
        static NOW: AtomicUsize = AtomicUsize::new(0);
        static ALL: AtomicUsize = AtomicUsize::new(0);
        let open: OpenPicture = |_| {
            ALL.fetch_add(1, Ordering::SeqCst);
            assert_eq!(NOW.fetch_add(1, Ordering::SeqCst), 0, "another one reads it");
            std::thread::sleep(Duration::from_millis(40));
            NOW.fetch_sub(1, Ordering::SeqCst);
            opened(vec![[9, 9, 9, 255]], 1)
        };
        let readers = Readers::default();
        let mut film = None;
        for blur in 0..50 {
            film = Some(Film::start(&readers, open, wish(blur), None, None));
        }
        let film = film.unwrap();
        assert!(matches!(told(&film), Some(Told::First(_))));
        assert!(told(&film).is_none());
        assert!(ALL.load(Ordering::SeqCst) <= 3);
        // Another file does not wait for one that hangs.
        let hangs: OpenPicture = |_| {
            std::thread::sleep(Duration::from_secs(5));
            None
        };
        let _hangs = Film::start(&readers, hangs, wish(0), None, None);
        let begun = Instant::now();
        let other = Film::start(&readers, |_| opened(greys(), 1), Wish { path: "b".into(), ..wish(0) }, None, None);
        assert!(matches!(told(&other), Some(Told::First(_))) && begun.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn nothing_is_read_ahead_while_nobody_takes_it_and_the_thread_ends_with_the_window() {
        static READ: AtomicUsize = AtomicUsize::new(0);
        struct Counted(Plain);
        impl Frames for Counted {
            fn next(&mut self) -> Option<Duration> {
                READ.fetch_add(1, Ordering::SeqCst);
                self.0.next()
            }
            fn size(&self) -> (u32, u32) {
                self.0.size()
            }
            fn picture(&self, within: (u32, u32)) -> Picture {
                self.0.picture(within)
            }
        }
        impl Drop for Counted {
            fn drop(&mut self) {
                READ.fetch_add(1000, Ordering::SeqCst);
            }
        }
        let open: OpenPicture = |_| {
            let frames = Box::new(Counted(Plain(greys(), 0)));
            Some(Opened { frames, version: 1 })
        };
        let film = start(open, wish(0), None);
        for _ in 0..3 {
            told(&film).unwrap();
        }
        film.finish();
        std::thread::sleep(Duration::from_millis(50));
        let read = READ.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(READ.load(Ordering::SeqCst), read);
        assert!(read < 1100, "one reader looked ahead and is through, the other one waits: {read}");
        drop(film);
        for _ in 0..200 {
            if READ.load(Ordering::SeqCst) >= 2000 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the thread goes on");
    }

    #[test]
    fn what_cannot_be_read_ends_at_once_and_a_still_picture_after_its_first_frame() {
        for open in [(|_| None) as OpenPicture, |_| opened(Vec::new(), 1), |_| panic!("a broken file")] {
            assert!(told(&start(open, wish(0), None)).is_none());
        }
        let film = start(|_| opened(vec![[9, 9, 9, 255]], 1), wish(0), None);
        assert!(matches!(told(&film), Some(Told::First(first)) if !first.moves));
        assert!(told(&film).is_none());
        let film = start(|_| opened(greys(), 1), Wish { moves: false, ..wish(0) }, None);
        assert!(matches!(told(&film), Some(Told::First(first)) if first.moves));
        assert!(told(&film).is_none());
    }

    #[test]
    fn a_frame_says_how_long_it_took() {
        struct Slow(Plain);
        impl Frames for Slow {
            fn next(&mut self) -> Option<Duration> {
                std::thread::sleep(Duration::from_millis(60));
                self.0.next()
            }
            fn size(&self) -> (u32, u32) {
                self.0.size()
            }
            fn picture(&self, within: (u32, u32)) -> Picture {
                self.0.picture(within)
            }
        }
        let open: OpenPicture = |_| Some(Opened { frames: Box::new(Slow(Plain(greys(), 0))), version: 1 });
        let film = start(open, wish(0), None);
        let mut seen = 0;
        while seen < 3 {
            if let Told::Next(next) = told(&film).unwrap() {
                let Next { stands, took, .. } = *next;
                assert!(stands == Duration::from_millis(40) && took >= Duration::from_millis(60), "{took:?}");
                seen += 1;
            }
        }
    }

    #[test]
    fn another_file_in_the_same_place_is_noticed_at_the_next_round() {
        static VERSION: AtomicU64 = AtomicU64::new(1);
        let film = start(|_| opened(greys(), VERSION.load(Ordering::SeqCst)), wish(0), None);
        for _ in 0..3 {
            told(&film).unwrap();
        }
        VERSION.store(2, Ordering::SeqCst);
        let rest: Vec<_> = std::iter::from_fn(|| told(&film)).collect();
        assert!(matches!(rest.last(), Some(Told::Changed)) && rest.len() <= 5);
    }

    /// A film without an end, as far as anybody can tell: text has to be ready for anything in it.
    #[test]
    fn an_endless_film_begins_anyway() {
        struct Endless(u32);
        impl Frames for Endless {
            fn next(&mut self) -> Option<Duration> {
                self.0 += 1;
                Some(Duration::from_millis(40))
            }
            fn size(&self) -> (u32, u32) {
                (4096, 2304)
            }
            fn picture(&self, _: (u32, u32)) -> Picture {
                Picture::new(1, 1, vec![100, 100, 100, 255])
            }
        }
        let film = start(|_| Some(Opened { frames: Box::new(Endless(0)), version: 1 }), wish(0), None);
        assert!(matches!(told(&film), Some(Told::First(_))));
        let known = (0..).find_map(|_| next(&film).known.filter(|known| known.all)).unwrap();
        assert_eq!(known.span(0).map(|c| c.r), [0, 255]);
        next(&film);
    }

    #[test]
    fn what_is_transparent_shows_the_window() {
        let window = RgbColor::new(40, 40, 40);
        assert_eq!(
            [[255, 0, 0, 0], [10, 10, 10, 255]].map(|c| over(c, window)),
            [[40, 40, 40, 255], [10, 10, 10, 255]]
        );
    }
}
