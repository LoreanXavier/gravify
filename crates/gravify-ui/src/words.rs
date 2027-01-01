//! Every text the interface shows goes through here. The English text is the key of its translation.
//!
//! Turkish is `words/turkish.rs`, which also names every text there is. The other languages are `words/<code>.tsv`: the
//! English text, a tab, the translation. How numbers and dates are written stands in `words/manners.rs`.

use gravify_state::app::Message;
use gravify_state::settings::Language;
use gravify_state::Failure;
use manners::Manner;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

mod manners;
#[cfg(test)]
mod missing;
mod prices;
#[cfg(test)]
mod tests;
mod turkish;

pub use prices::price;

/// By the English text. One without a translation is not in it.
type Table = HashMap<&'static str, &'static str>;

// The texts of each language that has a file, in the order of `turkish::WORDS`.
include!(concat!(env!("OUT_DIR"), "/words.rs"));

/// The words of a language, nothing for English. They are unpacked when they are needed for the first time, and stay:
/// a text that was asked for may be shown for as long as the program runs.
fn table(language: Language) -> Option<&'static Table> {
    static TABLES: [OnceLock<Table>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    if language == Language::English {
        return None;
    }
    Some(TABLES[language as usize].get_or_init(|| match language {
        Language::Turkish => turkish::WORDS.iter().copied().collect(),
        _ => unpacked(packed(language.code())),
    }))
}

fn unpacked(packed: &[u8]) -> Table {
    let mut texts = Vec::new();
    if !packed.is_empty() {
        brotli_decompressor::BrotliDecompress(&mut &packed[..], &mut texts).expect("the texts of this program");
    }
    let texts: &str = String::from_utf8(texts).expect("the texts of this program").leak();
    let known = turkish::WORDS.iter().map(|(english, _)| *english);
    known.zip(texts.split('\0')).filter(|(_, text)| !text.is_empty()).collect()
}

thread_local! {
    static SPOKEN: Cell<Option<Language>> = const { Cell::new(None) };
}

/// For the threads that draw nothing: the menu of the tray, dialogs of the system.
static ELSEWHERE: RwLock<Language> = RwLock::new(Language::English);

/// What this thread says from now on. The interface does it at the start of a frame, so a change is seen at once.
pub fn speak(language: Language) {
    SPOKEN.set(Some(language));
}

pub fn speak_elsewhere(language: Language) {
    *ELSEWHERE.write().unwrap_or_else(|e| e.into_inner()) = language;
}

pub(crate) fn language() -> Language {
    SPOKEN.get().unwrap_or_else(|| *ELSEWHERE.read().unwrap_or_else(|e| e.into_inner()))
}

fn manner() -> &'static Manner {
    manners::of(language())
}

/// The translation with all its forms, which a text for several of something may have.
fn translated(text: &str) -> Option<&'static str> {
    table(language())?.get(text).copied()
}

/// The form for the most, where a text has several and nobody says how many there are.
fn last_form(text: &str) -> &str {
    text.rsplit('|').next().unwrap_or(text)
}

/// The form for `n`. A text with one form has it for all.
fn form(text: &str, n: u64) -> &str {
    text.split('|').nth((manner().form)(n)).unwrap_or(last_form(text))
}

pub fn t(text: &'static str) -> &'static str {
    translated(text).map_or(text, last_form)
}

/// The same for a text from a file, such as the description of a theme. One that gravify did not write stays as it is.
pub fn known(text: &str) -> &str {
    translated(text).map_or(text, last_form)
}

/// Whether gravify itself says these words, in the language that is spoken. For tests.
pub fn ours(text: &str) -> bool {
    match table(language()) {
        None => turkish::WORDS.iter().any(|(english, _)| *english == text),
        Some(table) => table.values().any(|words| words.split('|').any(|words| words == text)),
    }
}

/// All that gravify says in the language that is spoken. For tests.
pub fn everything() -> impl Iterator<Item = &'static str> {
    turkish::WORDS.iter().map(|(english, _)| translated(english).unwrap_or(english))
}

/// What a list is called. Those that everybody has are called what their pages are called, in the language of the page: the
/// server gives them no name when they play.
pub fn called<'a>(list: &gravify_model::Uri, name: &'a str) -> &'a str {
    if list.is_liked_songs() {
        t("Liked Songs")
    } else if list.is_your_episodes() {
        t("Your Episodes")
    } else if list.as_str() == "spotify:collection:local-files" {
        t("Local Files")
    } else {
        name
    }
}

/// Puts `with` in the place of `{0}`.
pub fn put(text: &'static str, with: &str) -> String {
    t(text).replacen("{0}", with, 1)
}

/// Keys that are pressed together, such as "Ctrl+Shift+N", as they are called on the keyboards of the language.
pub fn keys(chord: &str) -> Cow<'_, str> {
    match translated(chord) {
        Some(whole) => whole.into(),
        None => chord.split('+').map(known).collect::<Vec<_>>().join("+").into(),
    }
}

/// "256 MB", or "2 GB" from 1024 MB on.
pub fn size(mib: u32) -> String {
    match mib / 1024 {
        0 => put("{0} MB", &mib.to_string()),
        gib => put("{0} GB", &gib.to_string()),
    }
}

/// A part of a text with gaps.
pub enum Part {
    Words(&'static str),
    /// `{0}` is 0.
    Gap(usize),
}

/// A text whose gaps are filled with something else than words. They stand where the language wants them.
pub fn parts(text: &'static str) -> impl Iterator<Item = Part> {
    t(text).split_inclusive('}').flat_map(|part| {
        let gap = |digit: &str| digit.strip_suffix('}')?.parse().ok();
        let (words, gap) = match part.split_once('{') {
            Some((words, digit)) => (words, gap(digit)),
            None => (part, None),
        };
        [(!words.is_empty()).then_some(Part::Words(words)), gap.map(Part::Gap)].into_iter().flatten()
    })
}

/// The parts of a text after which a line may end: words with their space, and in Chinese and Japanese, which have no
/// spaces, single letters with the signs that belong to them.
pub fn pieces(text: &str) -> impl Iterator<Item = &str> {
    let eastern = |c: char| matches!(c, '\u{2e80}'..'\u{ac00}' | '\u{f900}'..='\u{ffef}');
    text.split_inclusive(' ').flat_map(move |word| {
        let mut from = 0;
        let ends = unicode_linebreak::linebreaks(word).map(|(end, _)| end).filter(move |&end| {
            end == word.len() || word[..end].ends_with(eastern) || word[end..].starts_with(eastern)
        });
        // Cut only where a letter of these stands, so other words stay whole.
        ends.map(move |end| &word[std::mem::replace(&mut from, end)..end])
    })
}

/// `one` for 1, `many` otherwise, with the number in the place of `{0}`.
pub fn count(one: &'static str, many: &'static str, n: u64) -> String {
    of_many(if (manner().single)(n) { one } else { many }, n, &thousands(n))
}

/// The text for `n` of something with `shown` in the place of `{0}`.
fn of_many(text: &'static str, n: u64, shown: &str) -> String {
    form(translated(text).unwrap_or(text), n).replacen("{0}", shown, 1)
}

/// The same for a text without a form of its own for a single one, with what is `shown` for the number, such as
/// "1.2M monthly listeners". A number that is shortened counts as round.
pub fn count_short(many: &'static str, n: u64, shown: &str) -> String {
    of_many(many, if n < 1000 { n } else { 1000 }, shown)
}

/// 1234567 as 1,234,567, or as 1.234.567 in Turkish.
pub fn thousands(n: u64) -> String {
    let m = manner();
    let digits = n.to_string();
    if n < m.group_from {
        return digits;
    }
    let mut out = String::with_capacity(digits.len() * 4 / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(m.group);
        }
        out.push(c);
    }
    out
}

/// 3:07, or 1:02:03 from an hour on.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Fills the pattern of a date. `month` counts from 0.
fn date(pattern: &str, month: usize, day: &str, year: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 24);
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        let (part, after) = after.split_once('}').unwrap_or((after, ""));
        let name = |of: usize| manner().months[of].split('|').nth(month).unwrap_or_default();
        out += before;
        match part {
            "d" => {
                out += day;
                out += manner().day;
            }
            "y" => out += year,
            "m" => out += name(0),
            "a" => out += name(1),
            "l" => out += name(2),
            _ => out += name(3),
        }
        rest = after;
    }
    out + rest
}

/// "Dec 11, 2019", "Dec 11" or "Dec 2019" in the order of the language. `month` counts from 0.
pub fn calendar(month: usize, day: Option<&str>, year: Option<&str>) -> String {
    let m = manner();
    match (day, year) {
        (Some(day), Some(year)) => date(m.month_day_year, month, day, year),
        (Some(day), None) => date(m.month_day, month, day, ""),
        (None, year) => date(m.month_year, month, "", year.unwrap_or_default()),
    }
}

/// "December 11, 2019" or "December 2019".
pub fn calendar_long(month: usize, day: Option<&str>, year: &str) -> String {
    match day {
        Some(day) => date(manner().long_date, month, day, year),
        None => date(manner().long_month_year, month, "", year),
    }
}

/// The name of a day, 0 is Monday: "Tue", or "Tuesday".
fn weekday(day: usize, long: bool) -> &'static str {
    manner().weekdays[usize::from(long)].split('|').nth(day).unwrap_or_default()
}

/// Year, month from 0 and day of an ISO date.
fn iso(date: &str) -> Option<(&str, usize, Option<&str>)> {
    let mut parts = date.get(..10).unwrap_or(date).splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next());
    let month = month.parse::<usize>().ok()?.checked_sub(1).filter(|m| *m < 12)?;
    Some((year, month, day.map(|day| day.trim_start_matches('0'))))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// The day of an ISO date next to an episode: "Dec 11" in the year `now`, "Jul 2025" in another one.
pub fn published(date: &str, now: i32) -> String {
    let Some((year, month, day)) = iso(date) else { return date.to_owned() };
    match day.filter(|_| year.parse() == Ok(now)) {
        Some(day) => calendar(month, Some(day), None),
        None => calendar(month, None, Some(year)),
    }
}

/// The day of an ISO date: "Dec 11, 2019", or "December 11, 2019".
pub fn released(date: &str, long: bool) -> String {
    match iso(date) {
        Some((year, month, Some(day))) if long => calendar_long(month, Some(day), year),
        Some((year, month, Some(day))) => calendar(month, Some(day), Some(year)),
        _ => date.to_owned(),
    }
}

/// The day of an ISO date in a list of episodes: "Today", "Monday" within this week, then as [`published`].
pub fn day(date: &str, now: time::OffsetDateTime) -> String {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    let Ok(at) = OffsetDateTime::parse(date, &Rfc3339) else { return published(date, now.year()) };
    let (day, today) = (at.date().to_julian_day(), now.date().to_julian_day());
    let monday = today - i32::from(now.weekday().number_days_from_monday());
    if day == today {
        return t("Today").to_owned();
    }
    if (monday..today).contains(&day) {
        let names = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        return t(names[usize::from(at.weekday().number_days_from_monday())]).to_owned();
    }
    published(date, now.year())
}

/// "36 min 43 sec", or "1 hr 26 min" from an hour on.
pub fn spoken(ms: u64) -> String {
    let s = ms / 1000;
    let part = |text, n: u64| (n > 0).then(|| put(text, &n.to_string()));
    let parts = match s / 3600 {
        0 => [part("{0} min", s / 60), part("{0} sec", s % 60)],
        h => [part("{0} hr", h), part("{0} min", s / 60 % 60)],
    };
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// "2 min", or "1 hr 5 min". A started minute counts.
pub fn minutes(ms: u64) -> String {
    let total = ms.div_ceil(60_000);
    match (total / 60, total % 60) {
        (0, m) => put("{0} min", &m.max(1).to_string()),
        (h, 0) => put("{0} hr", &h.to_string()),
        (h, m) => put("{0} hr", &h.to_string()) + " " + &put("{0} min", &m.to_string()),
    }
}

/// `2030-04-23` and `14:00` as month, day, weekday and hour. Without a time the hour is empty.
struct Moment {
    /// From 0, and from Monday.
    month: usize,
    weekday: usize,
    day: String,
    hour: String,
}

fn moment(date: &str, time: &str) -> Option<Moment> {
    let at = time::OffsetDateTime::parse(
        &format!("{date}T{}:00Z", if time.is_empty() { "00:00" } else { time }),
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    let hour = if time.is_empty() { String::new() } else { hour_of(at.hour(), at.minute()) };
    let month = usize::from(u8::from(at.month())) - 1;
    let weekday = usize::from(at.weekday().number_days_from_monday());
    Some(Moment { month, weekday, day: at.day().to_string(), hour })
}

/// "2:05 PM", or "14:05" where the day has 24 hours.
fn hour_of(hour: u8, minute: u8) -> String {
    let m = manner();
    let shown = if m.halves.is_some() { (hour + 11) % 12 + 1 } else { hour };
    let zero = if m.zero && shown < 10 { "0" } else { "" };
    let time = format!("{zero}{shown}{}{minute:02}", m.time);
    match m.halves {
        Some(halves) => halves[usize::from(hour >= 12)].replacen("{t}", &time, 1),
        None => time,
    }
}

/// The time on a clock on the wall, from the seconds since 1970 there.
pub fn hour(local: i64) -> String {
    let minutes = local.rem_euclid(86_400) / 60;
    hour_of((minutes / 60) as u8, (minutes % 60) as u8)
}

/// `2030-04-23` and `14:00` as "Apr", "23" and "Tue 2:00 PM". Whatever cannot be read stays empty.
pub fn event(date: &str, time: &str) -> [String; 3] {
    let Some(at) = moment(date, time) else { return Default::default() };
    let month = manner().months[1].split('|').nth(at.month).unwrap_or_default();
    [month.into(), at.day, format!("{} {}", weekday(at.weekday, false), at.hour).trim_end().into()]
}

/// Weekday and hour of an event: "Tue", "2:00 PM".
pub fn event_time(date: &str, time: &str) -> [String; 2] {
    moment(date, time).map_or_else(Default::default, |at| [weekday(at.weekday, false).into(), at.hour])
}

/// What the history and the news say in English: "3 songs played", "in 2 days", "1 hr 5 min left", "Mon, Dec 28". Names
/// and everything else stay as they are.
///
/// gravify makes these texts itself, see `feeds.rs` of the runtime. So they are English whatever the service answers.
pub fn told(text: &str) -> Cow<'_, str> {
    if language() == Language::English {
        return text.into();
    }
    if let Some(words) = translated(text) {
        return last_form(words).into();
    }
    if let Some(day) = told_day(text) {
        return day.into();
    }
    if let Some(length) = text.strip_suffix(" left") {
        return put("{0} left", &told(length)).into();
    }
    let counted = |text: &str| {
        let from = text.find(|c: char| c.is_ascii_digit())?;
        let number = &text[from..];
        let number = &number[..number.find(|c: char| !c.is_ascii_digit()).unwrap_or(number.len())];
        let key = format!("{}{{0}}{}", &text[..from], &text[from + number.len()..]);
        let n = number.parse().unwrap_or(u64::MAX);
        translated(&key).map(|words| form(words, n).replacen("{0}", number, 1))
    };
    if let Some(words) = counted(text) {
        return words.into();
    }
    let parts: Vec<_> = text.split(' ').collect();
    let parts: Option<Vec<_>> = parts.chunks(2).map(|part| counted(&part.join(" "))).collect();
    parts.map_or(text.into(), |parts| parts.join(" ").into())
}

/// "Mon, Dec 28", "Dec 28, 2026" and "Mon, Dec 28, 2026".
fn told_day(text: &str) -> Option<String> {
    let mut parts = text.split(", ").peekable();
    let weekday_named = parts.next_if(|d| DAYS.contains(d));
    let (month, day) = parts.next()?.split_once(' ')?;
    let month = MONTHS.iter().position(|m| *m == month)?;
    let year = parts.next();
    if [Some(day), year].into_iter().flatten().any(|n| n.parse::<u16>().is_err()) || parts.next().is_some() {
        return None;
    }
    let date = calendar(month, Some(day), year);
    Some(match DAYS.iter().position(|d| Some(*d) == weekday_named) {
        Some(day) => with_weekday(day, &date),
        None => date,
    })
}

/// "80%", and "%80" in Turkish.
pub fn percent(number: impl std::fmt::Display) -> String {
    percents(&format!("{number}%"))
}

/// A text that may end with a percentage, the way the language writes it: "+12%", and "+%12" in Turkish.
pub fn percents(text: &str) -> String {
    let Some(number) = text.strip_suffix('%') else { return text.to_owned() };
    let (sign, digits) =
        number.split_at(number.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ',')).len());
    let [before, after] = manner().percent;
    format!("{sign}{before}{}{after}", fraction(digits))
}

/// A number with a decimal point the way the language writes it, for decibels and megabytes: "3.5", and "3,5" in German.
pub fn fraction(number: &str) -> String {
    number.replace('.', manner().fraction)
}

/// The name of a note or a key. B is H in some languages, and in most of them B flat is B.
pub fn note(name: &str) -> Cow<'_, str> {
    let [b, flat] = manner().b;
    match (name.strip_prefix("B♭"), name.strip_prefix('B')) {
        (Some(rest), _) => format!("{flat}{rest}").into(),
        (None, Some(rest)) => format!("{b}{rest}").into(),
        _ => name.into(),
    }
}

/// A part of a text as a title, with its first letter large.
pub fn titled(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// Whether a week begins on Monday. In English it is Sunday, as in the official client.
pub fn from_monday() -> bool {
    manner().from_monday
}

/// "Tue, Apr 23". 0 is Monday.
fn with_weekday(day: usize, date: &str) -> String {
    manner().weekday_date.replacen("{w}", weekday(day, false), 1).replacen("{0}", date, 1)
}

/// A concert in one line: "Fri, Apr 23 • 8:00 PM".
pub fn event_line(date: &str, time: &str) -> String {
    let Some(at) = moment(date, time) else { return String::new() };
    let mut line = with_weekday(at.weekday, &calendar(at.month, Some(&at.day), None));
    if !at.hour.is_empty() {
        line += " • ";
        line += &at.hour;
    }
    line
}

/// "Apr 23".
pub fn event_day(date: &str) -> String {
    moment(date, "").map_or_else(String::new, |at| calendar(at.month, Some(&at.day), None))
}

/// The days that were chosen: "Apr 3 - Apr 5".
pub fn chosen_days(from: &str, to: &str) -> String {
    if from == to {
        return event_day(from);
    }
    // The month and its day stay on one line.
    let day = |day| event_day(day).replace(' ', "\u{a0}");
    format!("{} - {}", day(from), day(to))
}

/// From the first to the last of several concerts: "Fri, Apr 23", "Apr 3–5" or "Apr 30–May 2".
pub fn event_range(from: &str, to: &str) -> String {
    let (Some(first), Some(last)) = (moment(from, ""), moment(to, "")) else { return String::new() };
    let on = |at: &Moment| calendar(at.month, Some(&at.day), None);
    if from == to {
        with_weekday(first.weekday, &on(&first))
    } else if first.month == last.month {
        // "3.–5." where the number of a day has a point.
        calendar(first.month, Some(&format!("{}{}–{}", first.day, manner().day, last.day)), None)
    } else {
        format!("{}–{}", on(&first), on(&last))
    }
}

/// "April 2030".
pub fn month_of(year: i64, month: i64) -> String {
    calendar_long((month - 1).rem_euclid(12) as usize, None, &year.to_string())
}

/// "Friday, April 23, 2027 at 10:00 AM", the moment tickets go on sale.
pub fn event_long(date: &str, time: &str) -> String {
    let Some(at) = moment(date, time) else { return String::new() };
    let day = calendar_long(at.month, Some(&at.day), date.get(..4).unwrap_or_default());
    let day = manner().long_weekday_date.replacen("{w}", weekday(at.weekday, true), 1).replacen("{0}", &day, 1);
    if at.hour.is_empty() {
        day
    } else {
        put("{0} at {1}", &day).replacen("{1}", &at.hour, 1)
    }
}

/// 1234567 as 1.2M, 1250 as 1.2K.
pub fn compact(n: u64) -> String {
    let m = manner();
    let Some((unit, name)) = m.units.iter().find(|(unit, _)| n >= *unit) else {
        // Languages without a word for a thousand have no mark in a short number of four digits.
        return if n < 10_000 { n.to_string() } else { thousands(n) };
    };
    let tenths = n / (unit / 10);
    // Two digits at most say something at this size.
    if tenths >= 100 || tenths.is_multiple_of(10) {
        format!("{}{name}", tenths / 10)
    } else {
        format!("{}{}{}{name}", tenths / 10, m.decimal, tenths % 10)
    }
}

/// A number such as "4.4M" the way the language writes it: "4,4 Mn" in Turkish, "440万" in Japanese.
pub fn shortened(number: String) -> String {
    let m = manner();
    let size =
        |c| [('K', 1000), ('M', 1_000_000), ('B', 1_000_000_000)].iter().find(|(unit, _)| *unit == c).map(|u| u.1);
    let Some(size) = number.chars().last().and_then(size) else { return number.replace('.', m.decimal) };
    let value = &number[..number.len() - 1];
    match (m.units.iter().find(|(unit, _)| *unit == size), value.parse::<f64>()) {
        (None, Ok(value)) => compact((value * size as f64).round() as u64),
        (unit, _) => value.replace('.', m.decimal) + unit.map_or("", |(_, name)| name),
    }
}

/// When a song was added: relative for 30 days, then the day in UTC. See "Date added" in docs/spec/track-row.md.
pub fn added(at: &str, now: i64) -> String {
    let Ok(at) = time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339) else {
        return String::new();
    };
    let age = now.saturating_sub(at.unix_timestamp()).max(0);
    if at.unix_timestamp() <= 0 {
        return String::new();
    }
    if age >= 30 * 86400 {
        let day = at.to_offset(time::UtcOffset::UTC);
        let month = usize::from(u8::from(day.month())) - 1;
        return calendar(month, Some(&day.day().to_string()), Some(&day.year().to_string()));
    }
    // Half a unit counts towards the present.
    let whole = |unit: i64| ((2 * age + unit - 1) / (2 * unit)) as u64;
    let [weeks, days, hours, minutes] = [604_800, 86400, 3600, 60].map(whole);
    if days >= 7 {
        count("{0} week ago", "{0} weeks ago", weeks)
    } else if hours >= 24 {
        count("{0} day ago", "{0} days ago", days)
    } else if minutes >= 60 {
        count("{0} hour ago", "{0} hours ago", hours)
    } else if age >= 60 {
        count("{0} minute ago", "{0} minutes ago", minutes)
    } else {
        count("{0} second ago", "{0} seconds ago", age as u64)
    }
}

pub fn message(m: &Message) -> Cow<'static, str> {
    let text = match m {
        Message::Extension(name, text) => return format!("{name} · {text}").into(),
        Message::Jam(n) => {
            use gravify_state::jam::Notice::*;
            return match n {
                Dismissed => t("You can start a Jam anytime by using the right-click menu.").into(),
                Restricted => {
                    t("Only the host can do this. You can right click on a track to add it to the queue.").into()
                }
                Left => t("You’ve left the Jam.").into(),
                Ended(host) => put("{0} ended the Jam", host).into(),
                Error => t("Something went wrong").into(),
                Joined(names) if names.len() == 1 && names[0].is_empty() => t("Someone joined the Jam").into(),
                Joined(names) if names.len() == 1 => put("{0} joined your Jam", &names[0]).into(),
                Joined(names) => {
                    let n = names.len();
                    count_short("{0} others joined your Jam", n as u64, &n.to_string()).into()
                }
                Departed(names) => {
                    let label = |i: usize| if names[i].is_empty() { t("Guest") } else { names[i].as_ref() };
                    match names.len() {
                        0 => t("Someone left the Jam").into(),
                        1 => put("{0} left the Jam", label(0)).into(),
                        2 => put("{0} + {1} left the Jam", label(0)).replace("{1}", label(1)).into(),
                        n => count_short("{0} + {1} others left your Jam", n as u64 - 1, label(n - 1))
                            .replace("{1}", &(n - 1).to_string())
                            .into(),
                    }
                }
                Control { host, only } => t(match (host, only) {
                    (true, false) => "Everyone can now control what's playing and add to the Queue.",
                    (true, true) => "Only you can control what's playing now. Guests can still add to the Queue.",
                    (false, false) => "You can now control what's playing and add to the Queue.",
                    (false, true) => "Only the host can control what's playing now. You can still add to the Queue.",
                })
                .into(),
                Volume { host, on } => t(if *on {
                    "Everyone on this speaker can now change its volume."
                } else if *host {
                    "Only you can change the speaker volume for this session."
                } else {
                    "Only the host can change the speaker volume."
                })
                .into(),
            };
        }
        Message::PlaylistUnfinished(name) => {
            return put("{0} was made, but not all songs could be added.", name).into();
        }
        Message::AddedTo(Some(name)) => return put("Added to {0}", name).into(),
        Message::InfoCopied => "Copied to clipboard",
        Message::Skipped(name) => return put("Skipped {0}", name).into(),
        Message::SkippedEnough => "Many songs in a row matched your skip rules, so this one plays",
        Message::AddedTo(None) => "Added to Playlist",
        Message::Curated(true, name, _) => return put("Added to {0}.", name).into(),
        Message::Curated(false, name, _) => return put("Removed from {0}.", name).into(),
        Message::ChangesSaved => "Changes saved.",
        Message::SelectionLoading => "The selected songs are still loading. Try again in a moment.",
        Message::AddedToLiked => return put("Added to {0}.", t("Liked Songs")).into(),
        Message::AddedToEpisodes => return put("Added to {0}.", t("Your Episodes")).into(),
        Message::AddedToLibrary => "Added to Your Library.",
        Message::AddedToQueue => "Added to queue",
        Message::RemovedFromEpisodes => "Removed from Your Episodes",
        Message::Blocked(true) => "You have blocked this account.",
        Message::Blocked(false) => "You have unblocked this account.",
        Message::SmartShuffle(true) => "Added Smart Shuffle recommendations to Queue.",
        Message::SmartShuffle(false) => "Removed Smart Shuffle recommendations.",
        Message::HiddenTrack(name) if !name.is_empty() => return put("Hidden in {0}.", name).into(),
        Message::HiddenTrack(_) => "Removed. We won't recommend this song in this playlist.",
        Message::HiddenArtist => "Ok, we won’t play music from this artist again.",
        Message::TimerSet => "OK, your sleep timer is set.",
        Message::RemovedFromLiked => "Removed from Liked Songs",
        Message::RemovedFromLibrary => "Removed from Your Library",
        Message::LinkCopied => "Link copied to clipboard",
        Message::UriCopied => "URI copied to clipboard",
        Message::LyricsCopied => "Lyrics copied to clipboard",
        Message::PlaylistPublic(true) => "Playlist has been made public.",
        Message::PlaylistPublic(false) => "Playlist has been made private.",
        Message::UnableToPlay => "Unable to play",
        Message::ArtistBanned => "You asked us not to play this artist.",
        Message::HiddenFrom(name) => return put("Hidden from {0}", name).into(),
        Message::MixCustomOrder => "This Mix is set to Custom order.",
        Message::MixAutoReordered => "Playlist has been mixed and reordered for smooth transitions",
        Message::MixAutoDisabled => "Mix turned off for you",
        Message::MixUnsupportedDevice => "Heads up, transitions won't play on this device.",
        Message::MixVideoDisabled => "Video can’t be enabled when playlist is Mixed",
        Message::MixUnmixable => {
            "Episodes, audiobooks and certain tracks on Spotify can't be mixed. Try replacing with something else."
        }
        Message::MixOffline => {
            "We're having trouble playing this transition. Please check your connection and try again."
        }
        Message::Concerts(notice) => {
            use gravify_state::concerts::Notice::*;
            match notice {
                Saved(true) => "Saved to Your Library. We'll remind you about this event.",
                Saved(false) => "Removed from Your Library.",
                NotSaved => "Something went wrong. Please try again.",
                HiddenEvent => "You won't see recommendations for this event",
                HiddenArtist => "You won't see recommendations for this artist",
                NotHidden => "There was an issue saving your preferences",
            }
        }
        Message::MixDuplicateFailed => "Couldn't duplicate this mix. Please try again.",
        Message::MixSaveFailed => {
            "We're having trouble saving this transition. Please check your connection and try again."
        }
        Message::CantPlay => "Can't play the current song.",
        Message::NoOutput if cfg!(target_os = "linux") => {
            "No sound output found, so nothing can be heard. Start PipeWire or PulseAudio."
        }
        Message::NoOutput => "No sound output found, so nothing can be heard. Connect headphones or speakers.",
        Message::NoPlayer => "The player didn't start, so nothing can be played.",
        // The official client has no such limit and so no words for it.
        Message::Rests(seconds, again) => {
            let time = match seconds.div_ceil(60) {
                0 | 1 => count("{0} second", "{0} seconds", u64::from(*seconds)),
                minutes => count("{0} minute", "{0} minutes", u64::from(minutes)),
            };
            return put(
                if *again {
                    "Spotify is limiting new songs right now. Trying again in {0}."
                } else {
                    "Spotify is limiting new songs right now. Try again in {0}."
                },
                &time,
            )
            .into();
        }
        Message::HomeOutdated => "Home couldn't be updated. This is how it looked last time.",
        Message::Failed(Failure::Offline) => "You're offline.",
        Message::Failed(_) => "Something went wrong. Please try again.",
    };
    t(text).into()
}
