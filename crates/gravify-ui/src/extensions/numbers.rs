//! The page with what was heard on this PC. What counts is in `gravify_state::builtin::Numbers`.

use super::manage::line;
use crate::theme::{radius, Text, DARK, GREEN, RAISED, TINTED};
use crate::widgets::{self, Fill, Shape, Size};
use crate::words::{count, minutes, put, t};
use crate::View;
use gravify_model::{Image, ImageSet, Uri, UriKind};
use gravify_state::builtin::{BuiltIn, Change, Heard, Intent, Numbers};
use gravify_state::{Action, Route, Setting};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Local {
    /// Made anew when something was counted, not in every frame.
    top: Option<((u64, u64), Rc<Top>)>,
    /// "Forget" was clicked once.
    sure: bool,
}

struct Top {
    songs: Vec<Row>,
    artists: Vec<Row>,
}

struct Row {
    uri: Uri,
    name: Arc<str>,
    below: String,
    ms: u64,
    cover: Option<ImageSet>,
}

/// As many as fit on a page without scrolling far.
const ROWS: usize = 10;
const ROW: f32 = 56.;
const DAYS: i64 = 14;
const GAP: f32 = 16.;

fn plays(n: u64) -> String {
    count("{0} play", "{0} plays", n)
}

impl Top {
    fn new(numbers: &Numbers) -> Self {
        let most = |a: &(u32, u64), b: &(u32, u64)| b.cmp(a);
        let mut songs: Vec<&Heard> = numbers.songs.iter().filter(|heard| heard.plays > 0).collect();
        songs.sort_by(|a, b| most(&(a.plays, a.ms), &(b.plays, b.ms)));
        let mut artists: HashMap<&Uri, (&Arc<str>, u32, u64)> = HashMap::new();
        for heard in &songs {
            if let Some((uri, name)) = heard.artist.as_ref().filter(|(_, name)| !name.is_empty()) {
                let one = artists.entry(uri).or_insert((name, 0, 0));
                (one.1, one.2) = (one.1 + heard.plays, one.2 + heard.ms);
            }
        }
        let mut artists: Vec<_> = artists.into_iter().collect();
        artists.sort_by(|(a, x), (b, y)| most(&(x.1, x.2), &(y.1, y.2)).then_with(|| a.as_str().cmp(b.as_str())));
        let song = |heard: &&Heard| Row {
            uri: heard.uri.clone(),
            name: heard.name.clone(),
            below: match &heard.artist {
                Some((_, artist)) if !artist.is_empty() => format!("{artist} · {}", plays(heard.plays.into())),
                _ => plays(heard.plays.into()),
            },
            ms: heard.ms,
            cover: Some(ImageSet::from_vec(
                heard.cover.iter().map(|url| Image::new(url.clone(), None, None)).collect(),
            )),
        };
        let artist = |(uri, (name, n, ms)): (&Uri, (&Arc<str>, u32, u64))| Row {
            uri: uri.clone(),
            name: name.clone(),
            below: plays(n.into()),
            ms,
            cover: None,
        };
        Self {
            songs: songs.iter().take(ROWS).map(song).collect(),
            artists: artists.into_iter().take(ROWS).map(artist).collect(),
        }
    }
}

fn day(day: i64) -> String {
    let date = i32::try_from(day).ok().and_then(|d| time::Date::from_julian_day(2_440_588 + d).ok());
    date.map_or(String::new(), |date| crate::words::event_day(&date.to_string()))
}

/// The line under the cards of the Extensions page that leads to it.
pub(super) fn way(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let y = ui.allocate(vec2(w, 48.)).min.y;
    line(ui, v, rect(x, y + 8., w - 120., 32.), t("Listening numbers"), Text::BodyBold, DARK.text);
    let label = t("Open");
    let at = vec2(x + w - 32. - v.text(ui, label, Text::SmallBold).size.x, y + 8.);
    let r = widgets::button(ui, v, "open-numbers", at, label, Fill::Outline, Size::Small);
    v.mark(ui, "open-numbers", r.rect);
    if r.clicked {
        v.act(Action::Go(Route::Numbers.into()));
    }
}

pub(crate) fn page(ui: &mut Ui, v: &mut View) {
    v.act(Action::Want(gravify_state::Query::Account));
    widgets::scroll_page(ui, v, widgets::TopBar::default(), |ui, v| {
        let area = ui.available();
        let w = (area.width() - 48.).clamp(1., 1040.);
        let x = area.center().x - w * 0.5;
        let app = v.app;
        let numbers = app.numbers().filter(|n| n.ms > 0);
        let below = match numbers {
            Some(numbers) => {
                put("Songs on this PC since {0}. This stays here and is sent nowhere.", &day(numbers.since))
            }
            None => t("Songs on this PC. This stays here and is sent nowhere.").to_owned(),
        };
        let below = v.wrapped(ui, &below, Text::Small, w, 3);
        let head = 78. + below.size.y;
        let y = ui.allocate(vec2(w, head)).min.y;
        v.mark(ui, "numbers", rect(x, y, w, head));
        v.write(ui, vec2(x, y + 24.), t("Listening numbers"), Text::TitleMedium, DARK.text);
        ui.painter().text(vec2(x, y + 66.), &below, DARK.subdued);
        if !app.has(BuiltIn::Numbers) {
            let y = ui.allocate(vec2(w, 72.)).min.y;
            line(ui, v, rect(x, y, w, 24.), t("Nothing is counted while this is off."), Text::Body, DARK.text);
            let r = widgets::button(ui, v, "numbers-on", vec2(x, y + 32.), t("Turn on"), Fill::White, Size::Small);
            v.mark(ui, "numbers-on", r.rect);
            if r.clicked {
                v.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::Numbers, true))));
            }
        }
        let Some(numbers) = numbers else {
            let y = ui.allocate(vec2(w, 40.)).min.y;
            line(ui, v, rect(x, y, w, 24.), t("A song counts after 30 seconds."), Text::Body, DARK.text);
            return;
        };
        tiles(ui, v, x, w, numbers);
        bars(ui, v, x, w, numbers);
        let key = (numbers.ms, numbers.plays);
        let made = v.local.extensions.numbers.top.take().filter(|(of, _)| *of == key);
        let top = made.map_or_else(|| Rc::new(Top::new(numbers)), |(_, top)| top);
        v.local.extensions.numbers.top = Some((key, top.clone()));
        lists(ui, v, x, w, &top);
        forget(ui, v, x, w);
    });
}

fn tiles(ui: &mut Ui, v: &mut View, x: f32, w: f32, numbers: &Numbers) {
    let today = v.local.today();
    let all = [
        ("Today", minutes_or_none(numbers.recent(today, 1)), String::new()),
        ("Last 7 days", minutes_or_none(numbers.recent(today, 7)), String::new()),
        ("Altogether", minutes(numbers.ms), plays(numbers.plays)),
    ];
    let y = ui.allocate(vec2(w, 84. + GAP)).min.y;
    let wide = (w + GAP) / 3. - GAP;
    // A time that is cut off says nothing.
    let fits = |size: &Text| all.iter().all(|(_, time, _)| v.text(ui, time, *size).size.x <= wide - 32.);
    let size = [Text::TitleSmall, Text::BodyBold, Text::SmallBold].into_iter().find(fits).unwrap_or(Text::MarginalBold);
    for (i, (label, time, more)) in all.iter().enumerate() {
        let tile = rect(x + i as f32 * (wide + GAP), y, wide, 84.);
        ui.painter().fill(tile, *radius::CARD, RAISED.base);
        let inner = rect(tile.min.x + 16., tile.min.y, wide - 32., tile.height());
        line(ui, v, rect(inner.min.x, y + 12., inner.width(), 20.), t(label), Text::Small, DARK.subdued);
        line(ui, v, rect(inner.min.x, y + 36., inner.width(), 32.), time, size, DARK.text);
        let used = v.text(ui, time, size).size.x + 12.;
        if inner.width() - used > v.text(ui, more, Text::Small).size.x {
            line(ui, v, rect(inner.min.x + used, y + 40., inner.width() - used, 26.), more, Text::Small, DARK.subdued);
        }
        v.mark(ui, format!("numbers:{label}"), tile);
    }
}

fn minutes_or_none(ms: u64) -> String {
    if ms == 0 {
        put("{0} min", "0")
    } else {
        minutes(ms)
    }
}

/// One bar for each of the last days. The day and its time are in the tooltip.
fn bars(ui: &mut Ui, v: &mut View, x: f32, w: f32, numbers: &Numbers) {
    const HIGH: f32 = 96.;
    let today = v.local.today();
    let area = ui.allocate(vec2(w, HIGH + 56. + GAP));
    let box_ = rect(x, area.min.y, w, HIGH + 56.);
    ui.painter().fill(box_, *radius::CARD, RAISED.base);
    let title = count("The last {0} day", "The last {0} days", DAYS as u64);
    line(ui, v, rect(x + 16., box_.min.y + 10., w - 32., 20.), &title, Text::Small, DARK.subdued);
    let of = |day: i64| numbers.days.get(&day).copied().unwrap_or(0);
    let most = (0..DAYS).map(|i| of(today - i)).max().unwrap_or(0).max(1) as f32;
    let step = (w - 32.) / DAYS as f32;
    for i in 0..DAYS {
        let date = today - (DAYS - 1 - i);
        let ms = of(date);
        let slot = rect(x + 16. + i as f32 * step, box_.min.y + 40., step, HIGH);
        let high = if ms == 0 { 2. } else { (ms as f32 / most * HIGH).max(4.) };
        let r = ui.interact(ui.make_id(("numbers-day", i)), slot, Sense::Hover);
        let color = match (ms, r.hovered) {
            (0, _) => TINTED.base,
            (_, true) => GREEN.lerp(DARK.text, 0.3),
            _ => *GREEN,
        };
        let bar = rect(slot.min.x + 3., slot.max.y - high, (step - 6.).max(2.), high);
        ui.painter().fill(bar, radius::BASE.min(high * 0.5), color);
        v.tip(ui, &r, &format!("{}: {}", day(date), minutes_or_none(ms)));
        v.mark(ui, format!("numbers-day:{i}"), bar);
    }
}

fn lists(ui: &mut Ui, v: &mut View, x: f32, w: f32, top: &Top) {
    let beside = w >= 640.;
    let wide = if beside { (w - GAP) * 0.5 } else { w };
    let height = |rows: usize| 48. + rows as f32 * ROW + GAP;
    let (songs, artists) = (height(top.songs.len()), height(top.artists.len()));
    let whole = if beside { songs.max(artists) } else { songs + artists };
    let y = ui.allocate(vec2(w, whole)).min.y;
    list(ui, v, rect(x, y, wide, songs), "Songs", &top.songs);
    let at = if beside { vec2(x + wide + GAP, y) } else { vec2(x, y + songs) };
    list(ui, v, rect(at.x, at.y, wide, artists), "Artists", &top.artists);
}

fn list(ui: &mut Ui, v: &mut View, area: Rect, title: &'static str, rows: &[Row]) {
    line(ui, v, rect(area.min.x, area.min.y + 12., area.width(), 24.), t(title), Text::BodyBold, DARK.text);
    for (i, one) in rows.iter().enumerate() {
        let row = rect(area.min.x - 8., area.min.y + 44. + i as f32 * ROW, area.width() + 16., ROW);
        let r = ui.interact(ui.make_id(("numbers-row", title, i)), row, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
            ui.painter().fill(row, *radius::BASE, TINTED.base);
        }
        let number = v.figures(ui, &(i + 1).to_string(), Text::Small);
        let mid = row.center().y;
        ui.painter().text(vec2(row.min.x + 28. - number.size.x, mid - number.size.y * 0.5), &number, DARK.subdued);
        let mut left = row.min.x + 44.;
        if let Some(cover) = &one.cover {
            let square = Shape::Square(*radius::BASE);
            widgets::picture(ui, v, rect(left, mid - 20., 40., 40.), cover, UriKind::Track, square);
            left += 52.;
        }
        let time = v.figures(ui, &minutes(one.ms), Text::Small);
        let right = row.max.x - 12. - time.size.x;
        ui.painter().text(vec2(right, mid - time.size.y * 0.5), &time, DARK.subdued);
        let room = right - 12. - left;
        line(ui, v, rect(left, mid - 21., room, 22.), &one.name, Text::Body, DARK.text);
        line(ui, v, rect(left, mid + 1., room, 20.), &one.below, Text::Small, DARK.subdued);
        v.mark(ui, format!("numbers-{title}:{i}"), row);
        v.menu_on(ui, &r, &one.uri, &one.name, None);
        if r.clicked {
            v.act(Action::Open(one.uri.clone()));
        }
    }
}

/// Asks once more, because it cannot be taken back.
fn forget(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let y = ui.allocate(vec2(w, 72.)).min.y;
    let sure = v.local.extensions.numbers.sure;
    let label = t(if sure { "Yes, forget all of it" } else { "Forget these numbers" });
    let r = widgets::button(ui, v, "forget-numbers", vec2(x, y + 8.), label, Fill::Outline, Size::Small);
    v.mark(ui, "forget-numbers", r.rect);
    let mut again = sure;
    if sure {
        let at = vec2(r.rect.max.x + 12., y + 8.);
        let no = widgets::button(ui, v, "keep-numbers", at, t("Cancel"), Fill::Plain, Size::Small);
        v.mark(ui, "keep-numbers", no.rect);
        again &= !no.clicked;
    }
    if r.clicked {
        again = !sure;
        if sure {
            v.act(Action::BuiltIn(Intent::ForgetNumbers));
        }
    }
    v.local.extensions.numbers.sure = again;
}
