//! Full UI benchmark. No transport, session, OS window, readback or synthetic image generation in the timing.
use super::*;
use gravify_state::{PictureAnswer, Query, Route};
use std::time::Instant;

struct Ready<'a> {
    screen: &'a mut Screen,
    events: Vec<AppEvent>,
    pictures: Vec<PictureAnswer>,
    navigate: Option<Location>,
}

impl Host for Ready<'_> {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        if let Some(location) = self.navigate.take() {
            self.screen.asked.extend(self.screen.ui.app.act(Action::Replace(location), ctx.time));
        }
        self.screen.draw(ctx, std::mem::take(&mut self.events), std::mem::take(&mut self.pictures));
    }
}

const PLAYLIST: &str = "/playlist/large";
const DT: f64 = 1. / 240.;

fn frame(lab: &mut Lab, label: &str, input: &[Event], navigate: Option<Location>) {
    let (events, pictures) = lab.screen.prepare(lab.host.ctx.time);
    let bytes: usize = pictures.iter().filter_map(|p| p.picture.as_ref()).map(|p| p.rgba.len()).sum();
    let mut ready = Ready { screen: &mut lab.screen, events, pictures, navigate };
    let start = Instant::now();
    lab.host.step(&mut ready, DT, input);
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let last = lab.host.info.last;
    if !label.is_empty() {
        println!(
            "frame,{label},{:.5},{:.5},{elapsed:.5},{bytes},{:.5},{:.5}",
            last.ui_ms,
            last.encode_ms,
            lab.host.upload_ms,
            last.gpu_ms.unwrap_or(f32::NAN)
        );
    }
}

fn library_origin(lab: &mut Lab) -> Result<f32, String> {
    // The main page's scroll_top stays put while the sidebar scrolls. Read its grid outside timing.
    lab.screen.ui.marks = Some(Vec::new());
    frame(lab, "", &[], None);
    lab.screen
        .ui
        .marks
        .take()
        .into_iter()
        .flatten()
        .find(|m| m.name == "library-grid")
        .map(|m| m.rect.min.y)
        .ok_or_else(|| "missing library grid".into())
}

fn scroll(lab: &mut Lab, label: &str, at: Vec2, distance: f32) -> Result<(), String> {
    frame(lab, "", &[Event::PointerMoved(at)], None);
    let origin = if label == "library" { Some(library_origin(lab)?) } else { None };
    let mut top = 0.0f32;
    for i in 0..480 {
        let dy = if i / 120 % 2 == 0 { -distance } else { distance };
        frame(lab, label, &[Event::ScrollPrecise(vec2(0., dy))], None);
        if let Some(start) = origin {
            if i == 119 {
                top = start - library_origin(lab)?;
            }
        } else {
            top = top.max(lab.app().scroll_top);
        }
    }
    println!("scroll,{label},{top}");
    if top <= 0. {
        return Err(format!("{label} did not scroll"));
    }
    Ok(())
}

/// A line of six words every two seconds, each with its time or none.
fn verses(words: bool) -> gravify_model::Lyrics {
    use gravify_model::{LyricLine, LyricSyllable, Lyrics, LyricsSyncType};
    let text = "Every window keeps a lamp tonight";
    let lines = (0..90u64).map(|i| {
        let start_ms = i * 2000;
        let starts = text.match_indices(' ').map(|(at, _)| at + 1);
        let syllables = std::iter::once(0).chain(starts).zip(0..).filter(|_| words).map(|(start_byte, n)| {
            LyricSyllable { start_byte, start_ms: start_ms + n * 300, end_ms: Some(start_ms + n * 300 + 280) }
        });
        LyricLine { start_ms, words: text.into(), syllables: syllables.collect(), ..Default::default() }
    });
    let sync_type = if words { LyricsSyncType::SyllableSynced } else { LyricsSyncType::LineSynced };
    Lyrics { sync_type, lines: lines.collect(), ..Default::default() }
}

/// Four seconds of singing in the page of the official client and in ours, and ours while it opens and closes. The light
/// behind our lines also alone, and the lines while it stands still. With `only` one of them, to see how much memory it
/// needs.
pub fn lyrics(only: Option<&str>) -> Result<(), String> {
    let setup = Setup { width: 2560, height: 1440, ..Default::default() };
    println!("kind,case,ui_ms,encode_ms,wall_ms,rgba_bytes,upload_ms");
    for label in ["lyrics-classic", "lyrics-still", "lyrics-light", "lyrics-lines", "lyrics-words"] {
        if only.is_some_and(|only| only != label) {
            continue;
        }
        let (classic, words) = (label == "lyrics-classic", label == "lyrics-words");
        let light = !classic && label != "lyrics-still";
        let mut lab = Lab::new(&setup)?;
        lab.prefer(|s| s.classic_lyrics = classic);
        let mut report = fake::playing();
        (report.position_ms, report.is_playing) = (40_000, true);
        let uri = report.playing.as_ref().ok_or("nothing plays")?.item.uri().clone();
        lab.seed_lyrics(uri, Ok(gravify_state::Answer::Lyrics(verses(words))));
        lab.event(AppEvent::Player(Box::new(report)));
        lab.cinema_lyrics();
        lab.wait(1500);
        lab.find(&Target::Name("lyrics-active-line".into()))?;
        if label == "lyrics-light" {
            lab.step(&Step::Click(Target::Name("cinema-artwork".into())))?;
            lab.wait(1500);
            lab.find(&Target::Name("cinema-cover".into()))?;
        }
        lab.screen.ui.marks = None;
        lab.host.set_full_redraw(false);
        for i in 0..960 {
            // As loud as a song with a beat.
            lab.loudness(light.then_some(if i / 60 % 2 == 0 { 0.9 } else { 0.4 }));
            frame(&mut lab, label, &[], None);
        }
        if words {
            for i in 0..960 {
                if i % 160 == 0 {
                    let cinema = &mut lab.screen.ui.local.cinema;
                    if cinema.active() {
                        cinema.close()
                    } else {
                        cinema.open(true, false)
                    }
                    lab.host.ctx.request_repaint();
                }
                frame(&mut lab, "lyrics-opening", &[], None);
            }
        }
    }
    Ok(())
}

fn notches(lab: &mut Lab, label: &str, at: Vec2) {
    frame(lab, "", &[Event::PointerMoved(at)], None);
    for i in 0..480 {
        let dy = if i / 120 % 2 == 0 { -100. } else { 100. };
        let input = [Event::Scroll(vec2(0., dy))];
        frame(lab, label, if i % 24 == 0 { &input } else { &[] }, None);
    }
}

/// A page grows out of a card and goes back into it.
fn flight(lab: &mut Lab, library: Vec2) -> Result<(), String> {
    lab.screen.ui.marks = Some(Vec::new());
    lab.act(Action::Go(Location::parse("/").unwrap()));
    lab.wait(800);
    let card = lab.find(&Target::Name("card-image".into()))?;
    lab.screen.ui.marks = None;
    for (open, back, at) in [("open-card", "back-card", card), ("open-row", "back-row", library)] {
        for _ in 0..10 {
            for input in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
                frame(lab, "", &[input], None);
            }
            (0..96).for_each(|_| frame(lab, open, &[], None));
            if lab.app().page().route == Route::Home {
                return Err(format!("{open} opened nothing"));
            }
            frame(lab, "", &[Event::Back], None);
            (0..96).for_each(|_| frame(lab, back, &[], None));
        }
    }
    rest(lab, "home")?;
    notches(lab, "home-notch", card);
    notches(lab, "library-notch", library);
    rest(lab, "home")
}

/// The theme gravify while a song plays: at rest, in the large view, at the wheel, and while another song begins.
pub fn look() -> Result<(), String> {
    println!("kind,case,ui_ms,encode_ms,wall_ms,rgba_bytes,upload_ms,gpu_ms");
    let setup = Setup { width: 2560, height: 1440, showcase: true, ..Default::default() };
    let mut lab = Lab::new(&setup)?;
    lab.theme("gravify/Night")?;
    lab.shape();
    lab.wait(500);
    let card = lab.find(&Target::Name("card-image".into()))?;
    lab.screen.ui.marks = None;
    lab.host.set_full_redraw(false);
    (0..960).for_each(|_| frame(&mut lab, "look-playing", &[], None));
    scroll(&mut lab, "look-home", card, 5.)?;
    for song in 1..=6 {
        let mut report = showcase::playing();
        let track = showcase::album_track(song, 0);
        let mut playing = (**report.playing.as_ref().ok_or("nothing plays")?).clone();
        playing.item = gravify_model::PlaylistItemContent::Track(Box::new(track));
        report.playing = Some(playing.into());
        lab.event(AppEvent::Player(Box::new(report)));
        for i in 0..240 {
            frame(&mut lab, "look-next", &[], None);
            if i == 24 {
                lab.screen.ui.finish_jobs();
            }
        }
    }
    // Pause and play in turns, which moves Grave on his button and beside the list. Then nothing until the next press.
    lab.screen.ui.marks = Some(Vec::new());
    frame(&mut lab, "", &[], None);
    let play = lab.find(&Target::Name("control-button-playpause".into()))?;
    lab.screen.ui.marks = None;
    lab.wait(1500);
    for i in 0..1440 {
        let input = match i % 240 {
            0 => vec![Event::PointerMoved(play), Event::PointerDown],
            1 => vec![Event::PointerUp, Event::PointerMoved(vec2(1200., 400.))],
            _ => Vec::new(),
        };
        frame(&mut lab, if i % 240 < 90 { "look-press" } else { "look-pressed" }, &input, None);
    }
    lab.cinema();
    lab.wait(1500);
    (0..960).for_each(|_| frame(&mut lab, "look-large", &[], None));
    Ok(())
}

/// One theme takes the place of another, on Home and on the page of the themes.
pub fn themes() -> Result<(), String> {
    println!("kind,case,ui_ms,encode_ms,wall_ms,rgba_bytes,upload_ms,gpu_ms");
    for (page, label) in [("/", "theme-home"), ("/themes", "theme-page")] {
        let setup = Setup { width: 2560, height: 1440, showcase: true, page: page.into(), ..Default::default() };
        let mut lab = Lab::new(&setup)?;
        lab.wait(800);
        lab.screen.ui.marks = None;
        lab.host.set_full_redraw(false);
        // Not on a theme: it would be tried on, and a second circle would begin.
        frame(&mut lab, "", &[Event::PointerMoved(vec2(1200., 90.))], None);
        for name in ["ember/", "gravify/Night", "dribbblish/White", "nord/"].into_iter().cycle().take(24) {
            let (theme, scheme) = name.split_once('/').unwrap_or((name, ""));
            let choice = gravify_state::theme::Intent::Choose { theme: theme.into(), scheme: scheme.into() };
            let choice = Action::Set(gravify_state::Setting::Theme(choice));
            let asked = lab.screen.ui.app.act(choice, lab.host.ctx.time);
            lab.screen.asked.extend(asked);
            for i in 0..120 {
                // Only while it moves, with the frame that begins it apart.
                let label = if i == 0 { format!("{label}-first") } else { label.to_owned() };
                frame(&mut lab, if i < 60 { &label } else { "" }, &[], None);
                if i == 24 {
                    lab.screen.ui.finish_jobs();
                }
            }
        }
        rest(&mut lab, page)?;
    }
    Ok(())
}

/// Nothing is drawn while nothing happens.
fn rest(lab: &mut Lab, page: &str) -> Result<(), String> {
    lab.wait(3000);
    println!("rest,{page},{}", lab.moving());
    if lab.moving() {
        return Err(format!("{page} never rests"));
    }
    Ok(())
}

/// Write the adapter, fixture checks and individual frame samples to standard output. `theme` as for `--theme`.
pub fn desktop(theme: Option<&str>) -> Result<(), String> {
    let setup = Setup { width: 2560, height: 1440, ..Default::default() };
    let mut lab = Lab::with_library(&setup, 1000)?;
    if let Some(theme) = theme {
        lab.theme(theme)?;
    }
    println!("adapter={} fonts={}", lab.host.describe(), setup.fonts.is_some());
    println!("kind,case,ui_ms,encode_ms,wall_ms,rgba_bytes,upload_ms,gpu_ms");
    lab.host.set_full_redraw(false);
    let library = lab.find(&Target::Name("library-item#4".into()))?;
    let query = lab
        .requests()
        .iter()
        .find_map(|q| match q {
            Query::Library(view, _) => Some(view),
            _ => None,
        })
        .ok_or("no library query")?;
    if lab.app().store.library.view(query).ready().map(|l| l.rows.len()) != Some(1000) {
        return Err("library fixture size changed".into());
    }
    lab.screen.ui.marks = None;
    scroll(&mut lab, "home", vec2(1200., 700.), 5.)?;
    scroll(&mut lab, "library", library, 14.)?;
    lab.screen.ui.marks = Some(Vec::new());
    lab.act(Action::Replace(Location::parse(PLAYLIST).unwrap()));
    lab.wait(500);
    let track = lab.find(&Target::Name("tracklist-row#4".into()))?;
    let uri = gravify_model::Uri::playlist("large");
    if lab.app().store.playlists.view(&uri).ready().map(|l| l.rows.len()) != Some(10_000) {
        return Err("playlist fixture size changed".into());
    }
    lab.screen.ui.marks = None;
    scroll(&mut lab, "playlist", track, 14.)?;
    lab.wait(500);
    lab.screen.ui.marks = Some(Vec::new());
    frame(&mut lab, "", &[Event::PointerMoved(track)], None);
    frame(&mut lab, "", &[Event::SecondaryDown], None);
    lab.wait(50);
    lab.find(&Target::Name("context-menu".into()))?;
    lab.screen.ui.marks = None;
    frame(&mut lab, "", &[Event::Key(Key::Escape)], None);
    for _ in 0..120 {
        frame(&mut lab, "open", &[Event::SecondaryDown], None);
        frame(&mut lab, "menu", &[], None);
        if lab.screen.ui.local.menu.is_none() {
            return Err("menu did not open".into());
        }
        frame(&mut lab, "close", &[Event::Key(Key::Escape)], None);
        if lab.screen.ui.local.menu.is_some() {
            return Err("menu did not close".into());
        }
    }
    for i in 0..480 {
        // Every frame another place, up and down over a dozen rows.
        let y = (i * 11 % 1200 - 600_i32).abs() as f32;
        frame(&mut lab, "hover", &[Event::PointerMoved(track + vec2(0., y))], None);
    }
    rest(&mut lab, "playlist")?;
    notches(&mut lab, "playlist-notch", track);
    flight(&mut lab, library)?;
    for page in ["/", PLAYLIST].into_iter().cycle().take(120) {
        frame(&mut lab, "switch", &[], Location::parse(page));
        for _ in 0..3 {
            frame(&mut lab, "settle", &[], None);
        }
    }
    Ok(())
}

#[test]
#[ignore = "release frame timings on a hardware adapter"]
fn benchmark_fixtures() {
    desktop(None).unwrap();
}

/// What one picture behind the panels costs, see [`backdrop`].
#[derive(Debug, Default)]
pub struct Cost {
    /// Until it stood there, and until all of its frames had been looked at.
    pub ready: f64,
    pub frames: usize,
    pub seconds: f64,
    /// In milliseconds for a frame: the interface, sending it to the graphics card, and what that needed.
    pub ui: f32,
    pub send: f32,
    pub gpu: f32,
}

/// A window of 2560 x 1440 with the picture at `path` behind its panels, or with plain ones, in real time: a frame is
/// drawn when one was asked for. `ready` is called before the time that counts begins.
pub fn backdrop(path: Option<&str>, blur: f32, seconds: f64, ready: impl FnOnce()) -> Result<Cost, String> {
    use gravify_state::theme::{Backdrop, Intent};
    let mut lab = Lab::new(&Setup { width: 2560, height: 1440, playing: false, ..Default::default() })?;
    lab.theme("gravify/Night")?;
    let set = |intent| Action::Set(gravify_state::Setting::Theme(intent));
    lab.act(set(Intent::Edit));
    let mut draft = lab.app().look.draft.clone().ok_or("no draft")?;
    (draft.style.clear, draft.style.blur, draft.style.backdrop) = (0.5, blur, Backdrop::Plain);
    if let Some(path) = path {
        (draft.style.backdrop, draft.style.picture) = (Backdrop::Picture, path.into());
    }
    let begun = Instant::now();
    lab.act(set(Intent::Draft(draft)));
    lab.wait(2000);
    let mut cost = Cost { ready: begun.elapsed().as_secs_f64(), ..Default::default() };
    lab.screen.ui.marks = None;
    lab.host.set_full_redraw(false);
    ready();
    let begun = Instant::now();
    let mut last = begun;
    loop {
        let wait = lab.next_frame().unwrap_or(f64::INFINITY).max(1. / 240.);
        let left = seconds - last.duration_since(begun).as_secs_f64();
        if wait >= left {
            std::thread::sleep(std::time::Duration::from_secs_f64(left.max(0.)));
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs_f64(wait).saturating_sub(last.elapsed()));
        let now = Instant::now();
        let (events, pictures) = lab.screen.prepare(lab.host.ctx.time);
        let mut ready = Ready { screen: &mut lab.screen, events, pictures, navigate: None };
        lab.host.step(&mut ready, now.duration_since(last).as_secs_f64(), &[]);
        last = now;
        let times = lab.host.info.last;
        cost.frames += 1;
        cost.ui += times.ui_ms;
        cost.send += times.encode_ms;
        cost.gpu += times.gpu_ms.unwrap_or(0.);
    }
    cost.seconds = begun.elapsed().as_secs_f64();
    let n = cost.frames.max(1) as f32;
    (cost.ui, cost.send, cost.gpu) = (cost.ui / n, cost.send / n, cost.gpu / n);
    Ok(cost)
}
