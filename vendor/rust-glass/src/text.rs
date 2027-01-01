//! Text layout. Text uses the interface font of the platform, shaped by
//! cosmic-text. Layouts are cached, so laying out the same text every frame
//! is cheap.

mod label_run;
mod wrapped_run;
pub use wrapped_run::CLOSING;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use cosmic_text::{
    Align as CtAlign, Attrs, Buffer, CacheKey, CacheKeyFlags, Fallback, Family, FontSystem, Metrics,
    PlatformFallback, Shaping, SwashCache, SwashContent, Weight as CtWeight, Wrap, fontdb,
};
use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

use crate::geometry::{Rect, Vec2, vec2};
use crate::icon::IconPaths;

pub(crate) const ATLAS_SIZE: u32 = 512;
/// The glyph atlas grows to this size before it is ever cleared.
pub(crate) const MAX_ATLAS_SIZE: u32 = 4096;
pub(crate) const SPRITE_ATLAS_SIZE: u32 = 1024;

fn is_cyrillic(c: char) -> bool {
    matches!(
        c as u32,
        0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F | 0x1E030..=0x1E08F
    )
}

/// Hebrew, Arabic and the other letters that are read from the right.
fn is_rtl(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF
    )
}

/// Letters that an interface font for Latin and Cyrillic does not have, and the language they are
/// written in where one letter looks different in several.
type Letters = (Script, &'static str);

/// Installed families, the best first, each with its weights and the nearest one first.
type Families = Rc<[(Rc<str>, Vec<(u16, fontdb::ID)>)]>;

/// What draws a part of a text.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Own,
    Cyrillic,
    Other(Letters),
}

/// The language whose forms of the shared Chinese characters fit `text`: kana and Hangul tell it,
/// otherwise the language of the interface does.
fn han_language(text: &str, locale: &str) -> &'static str {
    let has = |all: &[Script]| text.chars().any(|c| all.contains(&c.script()));
    if has(&[Script::Hiragana, Script::Katakana]) {
        return "ja";
    }
    if has(&[Script::Hangul]) {
        return "ko";
    }
    ["ja", "ko", "zh-HK", "zh-TW"].into_iter().find(|l| locale.starts_with(l)).unwrap_or("zh-CN")
}

/// Cuts `text` where another font draws it. Marks and punctuation of other scripts stay with their letters.
fn parts(text: &str, locale: &str) -> Vec<(std::ops::Range<usize>, Part)> {
    let mut han = None;
    let belongs = |c: char| matches!(c as u32, 0x0590..=0x1FFF | 0x2E80..=0xFFEF) && c.script() == Script::Common;
    let eastern = |c: char| (c as u32) >= 0x2E80 && belongs(c);
    let mut out: Vec<(std::ops::Range<usize>, Part)> = Vec::new();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let part = if is_cyrillic(c) {
            Part::Cyrillic
        } else if (c as u32) < 0x0370 {
            Part::Own
        } else {
            match c.script() {
                Script::Hiragana | Script::Katakana => Part::Other((Script::Han, "ja")),
                Script::Hangul => Part::Other((Script::Hangul, "ko")),
                Script::Han | Script::Bopomofo => {
                    Part::Other((Script::Han, *han.get_or_insert_with(|| han_language(text, locale))))
                }
                Script::Latin | Script::Unknown => Part::Own,
                Script::Common | Script::Inherited => match out.last() {
                    Some((_, p @ Part::Other(_))) if c.script() == Script::Inherited || belongs(c) => p.clone(),
                    // After a word in Latin letters, or alone.
                    _ if eastern(c) => Part::Other((Script::Han, *han.get_or_insert_with(|| han_language(text, locale)))),
                    _ => Part::Own,
                },
                script => Part::Other((script, "")),
            }
        };
        match out.last_mut() {
            Some((range, p)) if *p == part => range.end = end,
            // An opening bracket goes with what follows it.
            Some((range, p)) if matches!(part, Part::Other(_)) && text[range.clone()].chars().all(belongs) => {
                (range.end, *p) = (end, part);
            }
            Some((range, Part::Own)) if matches!(part, Part::Other(_)) => {
                let from = range.start + text[range.clone()].trim_end_matches(belongs).len();
                if from == range.start {
                    out.pop();
                } else {
                    range.end = from;
                }
                out.push((from..end, part));
            }
            _ => out.push((i..end, part)),
        }
    }
    out
}

/// Cuts the words that have `missing` letters out of the parts that the font of the interface draws: two fonts within one
/// word look like a mistake. A letter and a mark that is written after it count as the one letter that they make.
fn whole_words(
    text: &str,
    parts: Vec<(std::ops::Range<usize>, Part)>,
    missing: impl Fn(char) -> bool,
) -> Vec<(std::ops::Range<usize>, Part)> {
    let mut out = Vec::with_capacity(parts.len() + 2);
    for (range, part) in parts {
        if part != Part::Own {
            out.push((range, part));
            continue;
        }
        let mut from = range.start;
        let inside = |c: char| c.is_alphabetic() || c.script() == Script::Inherited;
        let mut at = range.start;
        for piece in text[range.clone()].split_inclusive(|c| !inside(c)) {
            let word = piece.trim_end_matches(|c| !inside(c));
            // A mark on a sign that is no letter stays with the sign.
            if word.starts_with(char::is_alphabetic) && word.nfc().any(&missing) {
                if from < at {
                    out.push((from..at, Part::Own));
                }
                from = at + word.len();
                out.push((at..from, Part::Other((Script::Latin, ""))));
            }
            at += piece.len();
        }
        if from < range.end {
            out.push((from..range.end, Part::Own));
        }
    }
    out
}

/// Families for such letters, the best first. The names of all systems are together: only its own are there.
fn families((script, language): Letters, locale: &str) -> Vec<&'static str> {
    let good: &[&str] = match (script, language) {
        (Script::Han, "ja") => &["Yu Gothic UI", "Hiragino Sans", "Noto Sans CJK JP", "Noto Sans JP", "Source Han Sans JP"],
        (Script::Han, "ko") | (Script::Hangul, _) => &["Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans CJK KR", "Noto Sans KR", "NanumGothic"],
        (Script::Han, "zh-HK") => &["Microsoft JhengHei UI", "PingFang HK", "Noto Sans CJK HK", "Noto Sans HK", "Noto Sans CJK TC"],
        (Script::Han, "zh-TW") => &["Microsoft JhengHei UI", "PingFang TC", "Noto Sans CJK TC", "Noto Sans TC"],
        (Script::Han, _) => &["Microsoft YaHei UI", "PingFang SC", "Noto Sans CJK SC", "Noto Sans SC", "WenQuanYi Micro Hei"],
        (Script::Arabic, _) => &["Segoe UI", "Geeza Pro", "Noto Sans Arabic"],
        (Script::Hebrew, _) => &["Segoe UI", "Arial Hebrew", "Noto Sans Hebrew"],
        (Script::Thai, _) => &["Leelawadee UI", "Thonburi", "Noto Sans Thai"],
        (Script::Devanagari, _) => &["Nirmala UI", "Kohinoor Devanagari", "Noto Sans Devanagari"],
        (Script::Greek | Script::Latin, _) => &["Segoe UI", "Helvetica Neue", "Noto Sans", "Inter"],
        _ => &[],
    };
    let platform = PlatformFallback;
    let locale = if language.is_empty() { locale } else { language };
    good.iter().chain(platform.script_fallback(script, locale)).chain(platform.common_fallback()).copied().collect()
}

/// Font weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Weight {
    /// 400.
    #[default]
    Regular,
    /// 500.
    Medium,
    /// 600.
    Semibold,
    /// 700.
    Bold,
    /// 900, for very large titles.
    Black,
    /// Numeric CSS weight, clamped to 1..=1000.
    Numeric(u16),
}

impl Weight {
    fn value(self) -> u16 {
        match self {
            Weight::Regular => 400,
            Weight::Medium => 500,
            Weight::Semibold => 600,
            Weight::Bold => 700,
            Weight::Black => 900,
            Weight::Numeric(n) => n.clamp(1, 1000),
        }
    }
}

/// Horizontal alignment of wrapped lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    /// Lines start at the left edge.
    #[default]
    Left,
    /// Lines are centered.
    Center,
    /// Lines end at the right edge.
    Right,
}

/// How text is set: size, weight, font and wrapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Font size in points.
    pub size: f32,
    /// Font weight.
    pub weight: Weight,
    /// Use the monospace font.
    pub mono: bool,
    /// An explicit font family overrides automatic title selection.
    pub family: Option<&'static str>,
    /// Select equal-width digits through OpenType tnum.
    pub tabular: bool,
    /// Wrap lines at this width in points. `None` keeps one line.
    pub wrap: Option<f32>,
    /// Limit visible lines, with a trailing ellipsis on overflow.
    pub max_lines: Option<usize>,
    /// Alignment of wrapped lines.
    pub align: TextAlign,
    /// Distance between lines, as a multiple of the usual one.
    pub leading: f32,
    /// Explicit line height in points, overriding `leading` when set.
    pub line_height: Option<f32>,
    /// Extra tracking between characters, in em units (0.0 is normal).
    pub letter_spacing: f32,
}

impl TextStyle {
    /// Creates a regular, unwrapped style of `size` points.
    pub fn new(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            mono: false,
            family: None,
            tabular: false,
            wrap: None,
            max_lines: None,
            align: TextAlign::Left,
            leading: 1.0,
            line_height: None,
            letter_spacing: 0.0,
        }
    }
    /// Sets the weight.
    pub fn weight(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }
    /// Choose a registered font family independently of size and weight.
    pub fn family(mut self, name: &'static str) -> Self {
        self.family = Some(name);
        self.mono = false;
        self
    }
    /// Ask for an exact weight on a variable font or the closest available static face.
    pub fn numeric_weight(self, weight: u16) -> Self {
        self.weight(Weight::Numeric(weight))
    }
    /// Request tabular figures for counters and durations.
    pub fn tabular(mut self) -> Self {
        self.tabular = true;
        self
    }
    /// Uses the monospace font.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self.family = None;
        self
    }
    /// Wraps lines at `width` points.
    pub fn wrap(mut self, width: f32) -> Self {
        self.wrap = Some(width);
        self
    }
    /// Fit into at most `lines` visual lines, eliding overflow during layout.
    pub fn clamp_lines(mut self, width: f32, lines: usize) -> Self {
        self.wrap = Some(width.max(0.));
        self.max_lines = Some(lines);
        self
    }
    /// Sets the alignment of wrapped lines.
    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }
    /// Moves lines apart by a multiple of their usual distance.
    pub fn leading(mut self, leading: f32) -> Self {
        self.leading = leading;
        self
    }
    /// Sets an exact line height in points.
    pub fn line_height(mut self, line_height: f32) -> Self {
        self.line_height = Some(line_height);
        self
    }
    /// Sets letter spacing in em units (e.g. `-0.04` for tight display headings).
    pub fn letter_spacing(mut self, em: f32) -> Self {
        self.letter_spacing = em;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    /// UTF-8 start of the shaped cluster, including preceding source lines.
    pub start: usize,
    /// Pen position in points, relative to the layout origin. `y` is the baseline.
    pub pos: Vec2,
    font: fontdb::ID,
    glyph: u16,
    weight: CtWeight,
    flags: CacheKeyFlags,
    width_axis: bool,
}

/// What letters that are shaped together take of a line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cell {
    /// Byte range in the source text.
    pub start: usize,
    pub end: usize,
    pub left: f32,
    pub right: f32,
    /// Read from right to left.
    pub rtl: bool,
}

impl Cell {
    /// Where the caret is before the letters and after them.
    fn edges(&self) -> (f32, f32) {
        if self.rtl { (self.right, self.left) } else { (self.left, self.right) }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub top: f32,
    pub height: f32,
    /// Byte range in the source text.
    pub start: usize,
    pub end: usize,
    /// In the order of the bytes, which text in two directions does not have on the screen.
    pub cells: Vec<Cell>,
    /// The paragraph starts on the right.
    pub rtl: bool,
}

impl Line {
    fn empty(top: f32, height: f32, at: usize) -> Self {
        Self { top, height, start: at, end: at, cells: Vec::new(), rtl: false }
    }
    /// Where the caret before byte `index` is.
    fn caret(&self, index: usize) -> f32 {
        match self.cells.iter().rev().find(|c| c.start <= index) {
            Some(c) if index >= c.end => c.edges().1,
            Some(c) => c.edges().0,
            None => self.cells.first().map_or(0.0, |c| c.edges().0),
        }
    }
}

/// Text that has been shaped and laid out. Paint it with
/// [`Painter::text`](crate::Painter::text).
#[derive(Clone, Debug)]
pub struct TextLayout {
    /// Size of the laid out text in points.
    pub size: Vec2,
    /// Font size it was laid out at.
    pub font_size: f32,
    baseline: f32,
    pub(crate) glyphs: Vec<Glyph>,
    pub(crate) lines: Vec<Line>,
    #[cfg(feature = "marks")]
    pub(crate) text: Rc<str>,
    /// It ends in dots, because there was no room for all of it.
    #[cfg(feature = "marks")]
    pub(crate) cut: bool,
}

impl TextLayout {
    /// The place of each line, as wide as its words.
    pub fn lines(&self) -> impl Iterator<Item = Rect> + '_ {
        self.lines.iter().filter_map(|line| {
            let left = line.cells.iter().map(|c| c.left).reduce(f32::min)?;
            let right = line.cells.iter().map(|c| c.right).reduce(f32::max)?;
            Some(Rect { min: vec2(left, line.top), max: vec2(right, line.top + line.height) })
        })
    }

    /// Where the line `n` ends in the text, when another one follows it.
    pub fn line_end(&self, n: usize) -> Option<usize> {
        self.lines.get(n + 1).and(self.lines.get(n)).map(|l| l.end)
    }

    fn mark_overflow(&mut self, dots: &Self, width: f32, end: usize, blank_end: Option<usize>) {
        #[cfg(feature = "marks")]
        {
            self.cut = true;
        }
        let line = self.lines.last_mut().unwrap();
        self.size.y = line.top + line.height;
        // The space the line was broken at hangs behind it and has no room of its own.
        if let Some(space) = blank_end {
            line.cells.retain(|c| c.start < space);
        }
        let available = width - dots.size.x;
        let mut cut = line.end;
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        for (index, cell) in line.cells.iter().enumerate() {
            let span = right.max(cell.right) - left.min(cell.left);
            if span > available {
                cut = cell.start;
                line.cells.truncate(index);
                break;
            }
            left = left.min(cell.left);
            right = right.max(cell.right);
        }
        // Carets may split a ligature, an ellipsis must replace it as a whole.
        if cut < line.end && !self.glyphs.iter().any(|g| g.start == cut)
            && let Some(previous) = self.glyphs.iter().rev().find(|g| g.start < cut && g.start >= line.start)
        {
            cut = previous.start;
            line.cells.retain(|c| c.start < cut);
            right = line.cells.last().map_or(0., |c| c.right);
        }
        self.glyphs.retain(|g| g.start < cut);
        let mut x = right.max(0.);
        if line.rtl && !line.cells.is_empty() {
            let shift = dots.size.x - left;
            for g in self.glyphs.iter_mut().filter(|g| g.start >= line.start) {
                g.pos.x += shift;
            }
            for c in &mut line.cells {
                c.left += shift;
                c.right += shift;
            }
            x = 0.;
        }
        line.end = end;
        if available >= 0. {
            for mut g in dots.glyphs.iter().copied() {
                g.start = cut;
                g.pos += vec2(x, line.top);
                self.glyphs.push(g);
            }
            line.cells.push(Cell { start: cut, end, left: x, right: x + dots.size.x, rtl: line.rtl });
        }
        self.size.x = self.lines.iter().flat_map(|l| &l.cells).map(|c| c.right).fold(0., f32::max);
    }

    /// The rows the text was broken into: from the first letter to the last, each as high as its line box.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = Rect> + '_ {
        self.lines.iter().map(|l| {
            let left = l.cells.iter().map(|c| c.left).fold(f32::INFINITY, f32::min);
            let right = l.cells.iter().map(|c| c.right).fold(f32::NEG_INFINITY, f32::max);
            let left = if left.is_finite() { left } else { 0.0 };
            Rect { min: vec2(left, l.top), max: vec2(right.max(left), l.top + l.height) }
        })
    }
    /// Distance from the top of the first line box to its baseline, in points.
    pub fn baseline(&self) -> f32 {
        self.baseline
    }

    /// Returns the caret before byte `index` as `(x, top, height)`.
    pub fn caret(&self, index: usize) -> (f32, f32, f32) {
        for (i, l) in self.lines.iter().enumerate() {
            let last = i + 1 == self.lines.len();
            if index <= l.end || last {
                let next_starts_here = !last && self.lines[i + 1].start == index && index == l.end;
                if next_starts_here {
                    continue;
                }
                return (l.caret(index), l.top, l.height);
            }
        }
        (0.0, 0.0, self.font_size * 1.3)
    }

    /// Left and right end of what lies between two bytes, on the line the first of them is on.
    pub fn span(&self, start: usize, end: usize) -> Option<(f32, f32)> {
        let line = self.lines.iter().find(|l| l.start <= start && start < l.end)?;
        let cells = line.cells.iter().filter(|c| (start..end).contains(&c.start));
        cells.fold(None, |found, c| {
            let (a, b) = found.unwrap_or((f32::MAX, f32::MIN));
            Some((a.min(c.left), b.max(c.right)))
        })
    }

    /// What lies between two bytes as (left, right, top, height). A line with text in two directions
    /// can have several pieces.
    pub fn pieces(&self, start: usize, end: usize) -> Vec<(f32, f32, f32, f32)> {
        let mut out: Vec<(f32, f32, f32, f32)> = Vec::new();
        for l in &self.lines {
            let from = out.len();
            let mut cells: Vec<&Cell> = l.cells.iter().filter(|c| c.start < end && start < c.end).collect();
            cells.sort_by(|a, b| a.left.total_cmp(&b.left));
            for c in cells {
                match out[from..].last_mut() {
                    Some(p) if c.left <= p.1 + 0.5 => p.1 = p.1.max(c.right),
                    _ => out.push((c.left, c.right, l.top, l.height)),
                }
            }
        }
        out
    }

    /// Whether the paragraph around byte `index` starts on the right.
    pub(crate) fn rtl(&self, index: usize) -> bool {
        self.lines.iter().rev().find(|l| l.start <= index).is_some_and(|l| l.rtl)
    }

    /// Returns the byte index closest to `point`.
    pub fn hit(&self, point: Vec2) -> usize {
        let p = point;
        let Some(line) = self.lines.iter().find(|l| p.y < l.top + l.height).or(self.lines.last()) else {
            return 0;
        };
        let distance = |c: &Cell| (c.left - p.x).max(p.x - c.right).max(0.0);
        let Some(c) = line.cells.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))) else {
            return line.start;
        };
        let (before, after) = c.edges();
        if (before - p.x).abs() <= (after - p.x).abs() { c.start } else { c.end }
    }
}

/// Where a rasterized glyph lives in its atlas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AtlasEntry {
    pub uv: [f32; 4],
    pub offset: Vec2,
    pub size: Vec2,
    pub color: bool,
}

pub(crate) struct AtlasUpload {
    pub color: bool,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

struct Shelf {
    size: u32,
    x: u32,
    y: u32,
    row: u32,
}

impl Shelf {
    fn new(size: u32) -> Self {
        Self { size, x: 1, y: 1, row: 0 }
    }
    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if self.x + w + 1 > self.size {
            self.x = 1;
            self.y += self.row + 1;
            self.row = 0;
        }
        if self.y + h + 1 > self.size || w + 2 > self.size {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row = self.row.max(h);
        Some(at)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Glyph(CacheKey, bool, usize),
    Icon(usize, u32),
    /// The arrows of shuffle after so many steps.
    Arrows(u32, u32),
}

/// What draws one glyph, see [`TextEngine::faces`].
#[cfg(feature = "marks")]
pub struct Face {
    /// Byte of the text it stands for.
    pub start: usize,
    /// No font has it, so there is only an empty box.
    pub missing: bool,
    /// Name of the font.
    pub family: String,
    /// Its weight. An interface with one that is bold needs bold ones everywhere.
    pub weight: u16,
    /// Upper and lower edge of what is painted, below the top of the text.
    pub ink: Option<(f32, f32)>,
}

#[derive(Clone, Copy)]
struct FaceMetrics {
    id: fontdb::ID,
    width_axis: bool,
    weight: u16,
    ascent: f32,
    descent: f32,
    leading: f32,
    capitals: f32,
    /// How much lower the text stands in its line.
    down: f32,
}

impl FaceMetrics {
    /// Takes the line of `usual`, for which every row and button was made, with its own capitals in the middle where
    /// those of `usual` are.
    fn stand_as(&mut self, usual: Self) {
        let known = self.capitals > 0. && usual.capitals > 0.;
        self.down = if known { ((self.capitals - usual.capitals) * 0.5).clamp(-0.15, 0.15) } else { 0. };
        (self.ascent, self.descent, self.leading) = (usual.ascent, usual.descent, usual.leading);
    }

    fn line_box(self, px: f32, style: &TextStyle, scale: f32) -> (f32, f32) {
        // Blink rounds the two sides independently in device pixels. Odd
        // leading goes below the baseline. Explicit CSS heights stay fractional.
        let ascent = (self.ascent * px).round();
        let descent = (self.descent * px).round();
        let natural = ascent + descent + (self.leading * px).round();
        let height = style.line_height.map_or(natural * style.leading, |h| h * scale).max(1.);
        (height, ascent + ((height - ascent - descent) * 0.5).floor() + (self.down * px).round())
    }
}

/// Optional opacity transfer for grayscale glyphs, selected once per run by
/// foreground color. Returning None preserves the rasterizer's coverage.
pub type GlyphCoverage = fn(crate::Color) -> Option<&'static [u8; 256]>;

/// Lays out text and keeps the fonts. Reach it through
/// [`Context::text`](crate::Context::text).
pub struct TextEngine {
    pub(crate) fonts: FontSystem,
    swash: SwashCache,
    variable_scaler: swash::scale::ScaleContext,
    buffer: Buffer,
    /// Layouts by key, with the frame and time they were last used.
    layouts: HashMap<u64, (Rc<TextLayout>, u64, f64)>,
    retention: f64,
    time: f64,
    atlas: HashMap<Key, Option<AtlasEntry>>,
    shelf: Shelf,
    sprite_shelf: Shelf,
    pub(crate) uploads: Vec<AtlasUpload>,
    /// Grayscale text only. Icons and color glyphs use their original pixels.
    pub glyph_coverage: Option<GlyphCoverage>,
    /// The middle and the radius, in points, of the only part of the window that is seen for now. A glyph that is not in
    /// the atlas and lies outside is left out until the circle comes near it.
    pub seen: Option<(Vec2, f32)>,
    /// Family name of the interface font. Change it after
    /// [`TextEngine::add_font`] to use your own font.
    pub sans: String,
    /// Family name for Cyrillic runs of the interface font. Empty lets the
    /// platform fallback cover them.
    pub sans_cyrillic: String,
    /// Family name of the display font for big titles (falls back to `sans`).
    pub title: String,
    /// Family name for Cyrillic runs of the display font.
    pub title_cyrillic: String,
    /// Family name of the monospace font.
    pub mono: String,
    /// The interface font has every weight, as the system font of macOS does. Otherwise it is
    /// taken to have only a regular and a bold one.
    all_weights: bool,
    /// The family that draws what the interface font lacks, when that is one the user has chosen. Lines stand as they
    /// would with this one, whatever the other says about its height.
    behind: String,
    /// Families for letters that the interface font lacks, by the weight asked for and that font.
    others: HashMap<(Letters, u16, String), Families>,
    // CSS face resolution and font metrics in em, independent of device scale.
    primary: HashMap<(String, u16), FaceMetrics>,
    frame: u64,
    full: bool,
    ppp: f32,
    /// Width and height of the glyph atlas in pixels.
    pub(crate) atlas_size: u32,
    /// The atlases were emptied since the renderer last uploaded, so what it
    /// shows from the last frame is no longer valid.
    pub(crate) atlas_reset: bool,
    /// How often the glyphs lost their pixels.
    pub(crate) resets: u32,
    grown: bool,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// Loads the system fonts and picks the interface font of the platform.
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Self::from_database(db)
    }

    // A secondary context borrows the primary text engine while active. Its
    // placeholder must never re-scan the system fonts on the window thread.
    #[cfg(windows)]
    pub(crate) fn placeholder() -> Self {
        Self::from_database(fontdb::Database::new())
    }

    fn from_database(db: fontdb::Database) -> Self {
        let has =
            |db: &fontdb::Database, name: &str| db.faces().any(|f| f.families.iter().any(|x| x.0 == name));
        let pick =
            |db: &fontdb::Database, names: &[&str]| names.iter().find(|n| has(db, n)).map(|n| n.to_string());
        // The platform's own interface font, so text matches other native apps.
        let sans = pick(
            &db,
            &[
                "SF Pro Text",
                ".SF NS",
                "Inter",
                "Segoe UI Variable",
                "Segoe UI",
                "Cantarell",
                "Noto Sans",
                "DejaVu Sans",
                "Arial",
            ],
        )
        .unwrap_or_else(|| "sans-serif".into());
        let mono = pick(
            &db,
            &["SF Mono", "Cascadia Mono", "Consolas", "JetBrains Mono", "Menlo", "DejaVu Sans Mono"],
        )
        .unwrap_or_else(|| "monospace".into());
        let mut fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let metrics = Metrics::new(16.0, 20.0);
        let buffer = if fonts.db().faces().next().is_none() {
            // Buffer::new shapes an initial line and requires a default face.
            Buffer::new_empty(metrics)
        } else {
            Buffer::new(&mut fonts, metrics)
        };
        Self {
            fonts,
            swash: SwashCache::new(),
            variable_scaler: Default::default(),
            buffer,
            layouts: HashMap::new(),
            atlas: HashMap::new(),
            glyph_coverage: None,
            seen: None,
            shelf: Shelf::new(ATLAS_SIZE),
            sprite_shelf: Shelf::new(SPRITE_ATLAS_SIZE),
            uploads: Vec::new(),
            title: sans.clone(),
            sans,
            sans_cyrillic: String::new(),
            title_cyrillic: String::new(),
            mono,
            all_weights: false,
            behind: String::new(),
            others: HashMap::new(),
            primary: HashMap::new(),
            frame: 0,
            full: false,
            ppp: 1.0,
            retention: 30.0,
            time: 0.0,
            atlas_size: ATLAS_SIZE,
            atlas_reset: false,
            resets: 0,
            grown: false,
        }
    }

    /// Adds a font file. Its family becomes available by name.
    pub fn add_font(&mut self, bytes: Vec<u8>) {
        self.fonts.db_mut().load_font_data(bytes);
        self.fonts_changed();
    }

    /// The same for a font that is part of the program, which is not copied.
    pub fn add_static_font(&mut self, bytes: &'static [u8]) {
        self.fonts.db_mut().load_font_source(fontdb::Source::Binary(std::sync::Arc::new(bytes)));
        self.fonts_changed();
    }

    /// Registers a read-only, file-backed OpenType or TrueType font at setup.
    /// Store decompressed web fonts in the application's cache first. Windows
    /// keeps the file protected from writes for the lifetime of the mapping.
    #[cfg(windows)]
    pub fn add_font_file(&mut self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        struct FontFile(memmap2::Mmap, #[allow(dead_code)] std::fs::File);
        impl AsRef<[u8]> for FontFile {
            fn as_ref(&self) -> &[u8] { &self.0 }
        }
        const FILE_SHARE_READ: u32 = 1;
        let file = std::fs::File::options().read(true).share_mode(FILE_SHARE_READ).open(path)?;
        // SAFETY: deny writes and replacement until the last reference drops.
        // Fields drop in order, so the map goes before the file handle.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        let source = fontdb::Source::Binary(std::sync::Arc::new(FontFile(map, file)));
        if self.fonts.db_mut().load_font_source(source).is_empty() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid font"));
        }
        self.fonts_changed();
        Ok(())
    }

    /// Registers an OpenType or TrueType font file. Only Windows can keep others from changing a mapped file, so its
    /// content is read into memory here.
    #[cfg(not(windows))]
    pub fn add_font_file(&mut self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let source = fontdb::Source::Binary(std::sync::Arc::new(std::fs::read(path)?));
        if self.fonts.db_mut().load_font_source(source).is_empty() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid font"));
        }
        self.fonts_changed();
        Ok(())
    }

    /// Registers a font file as if it had been installed on this computer before the program began.
    pub fn add_installed_font(&mut self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        self.fonts.db_mut().load_font_file(path)?;
        self.fonts_changed();
        Ok(())
    }

    fn fonts_changed(&mut self) {
        self.primary.clear();
        self.others.clear();
        self.layouts.clear();
    }

    /// Sets the language of the interface, such as `ja`, `ko` or `zh-TW`. It
    /// decides which font draws characters that Chinese, Japanese and Korean
    /// share. The default is `en-US`.
    pub fn set_locale(&mut self, locale: &str) {
        if self.fonts.locale() == locale {
            return;
        }
        let empty = FontSystem::new_with_locale_and_db(String::new(), fontdb::Database::new());
        let (_, db) = std::mem::replace(&mut self.fonts, empty).into_locale_and_db();
        self.fonts = FontSystem::new_with_locale_and_db(locale.into(), db);
        self.buffer = Buffer::new(&mut self.fonts, Metrics::new(16.0, 20.0));
        self.primary.clear();
        self.others.clear();
        self.layouts.clear();
    }

    /// Whether there is a font family of this name.
    pub fn has_family(&mut self, name: &str) -> bool {
        self.fonts.db().faces().any(|f| f.families.iter().any(|x| x.0 == name))
    }

    /// The families that are installed on this computer, by their English names and in the order of the alphabet. Only
    /// what was read about them at the start is looked at, not the files. Those the program brought itself are left out.
    pub fn installed_families(&self) -> Vec<String> {
        let installed = |f: &&fontdb::FaceInfo| !matches!(f.source, fontdb::Source::Binary(_));
        let names = self.fonts.db().faces().filter(installed).filter_map(|f| f.families.first());
        // Names with a point or an at sign in front are meant for the system only.
        let mut names: Vec<String> =
            names.map(|name| name.0.clone()).filter(|name| !name.starts_with(['.', '@'])).collect();
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup();
        names
    }

    /// Whether the regular face of `family` can draw all of `letters`.
    pub fn family_has(&mut self, family: &str, letters: &str) -> bool {
        let Some(face) = self.primary_face(family, 400) else { return false };
        let font = self.fonts.get_font(face.id, CtWeight(face.weight));
        font.is_some_and(|font| letters.chars().all(|c| font.as_swash().charmap().map(c) != 0))
    }

    /// Whether `family` has signs where others have letters, as Wingdings has: it says so itself, or it has the map of
    /// such a font, in which every letter is also at U+F000 and above.
    pub fn draws_signs(&mut self, family: &str) -> bool {
        use harfrust::{FontRef, Tag};
        let Some(face) = self.primary_face(family, 400) else { return false };
        let Some(font) = self.fonts.get_font(face.id, CtWeight(face.weight)) else { return false };
        let map = font.as_swash().charmap();
        let (letter, sign) = (map.map('A'), map.map(0xf041u32));
        let index = self.fonts.db().face(face.id).map_or(0, |f| f.index);
        let about = FontRef::from_index(font.data(), index).ok().and_then(|f| f.table_data(Tag::new(b"OS/2")));
        // The first byte of PANOSE: 5 is a font of symbols.
        about.is_some_and(|table| table.as_bytes().get(32) == Some(&5)) || letter != 0 && letter == sign
    }

    /// Switches the interface to a family that the user has chosen from those installed, which can be any. `behind` and
    /// `behind_cyrillic` are the usual ones: they draw the words that it lacks letters of, and the lines keep their place.
    pub fn set_chosen_family(&mut self, name: &str, behind: &str, behind_cyrillic: &str) {
        let cyrillic = if self.family_has(name, "Жжўї") { "" } else { behind_cyrillic };
        self.set_families(name, name, cyrillic, cyrillic);
        self.behind = behind.into();
        self.primary.clear();
        self.others.clear();
        self.layouts.clear();
    }

    /// Switches the interface to one family for text and titles in every script. `all_weights`
    /// tells that it has more than a regular and a bold weight.
    pub fn set_family(&mut self, name: &str, all_weights: bool) {
        if self.sans == name && self.title == name && self.all_weights == all_weights && self.behind.is_empty() {
            return;
        }
        self.sans = name.into();
        self.title = name.into();
        self.sans_cyrillic.clear();
        self.title_cyrillic.clear();
        self.all_weights = all_weights;
        self.behind.clear();
        self.primary.clear();
        self.others.clear();
        self.layouts.clear();
    }

    /// Switches to a family with a separate one for titles, and others for Cyrillic.
    pub fn set_families(&mut self, sans: &str, title: &str, sans_cyrillic: &str, title_cyrillic: &str) {
        let same = self.sans == sans && self.title == title && self.sans_cyrillic == sans_cyrillic && self.title_cyrillic == title_cyrillic;
        if same && !self.all_weights && self.behind.is_empty() {
            return;
        }
        self.sans = sans.into();
        self.title = title.into();
        self.sans_cyrillic = sans_cyrillic.into();
        self.title_cyrillic = title_cyrillic.into();
        self.all_weights = false;
        self.behind.clear();
        self.primary.clear();
        self.others.clear();
        self.layouts.clear();
    }

    /// Keeps layouts that are not drawn for at least `keep`. A layout is
    /// dropped only when both this time and 240 frames have passed since it
    /// was last used. The default is 30 seconds.
    pub fn set_retention(&mut self, keep: std::time::Duration) {
        self.retention = keep.as_secs_f64();
    }

    /// Number of glyphs and icons in the atlas.
    pub fn cached_glyphs(&self) -> usize {
        self.atlas.len()
    }

    /// Number of laid out texts in the cache.
    pub fn cached_layouts(&self) -> usize {
        self.layouts.len()
    }

    /// Drops everything but the fonts themselves. The next renderer starts with an empty atlas.
    pub(crate) fn forget(&mut self) {
        let empty = FontSystem::new_with_locale_and_db(String::new(), fontdb::Database::new());
        let (locale, db) = std::mem::replace(&mut self.fonts, empty).into_locale_and_db();
        self.fonts = FontSystem::new_with_locale_and_db(locale, db);
        self.buffer = Buffer::new(&mut self.fonts, Metrics::new(16.0, 20.0));
        self.swash = SwashCache::new();
        self.variable_scaler = Default::default();
        self.layouts = HashMap::new();
        self.atlas = HashMap::new();
        self.uploads = Vec::new();
        self.atlas_size = ATLAS_SIZE;
        // The next frame empties what is left.
        self.full = true;
    }

    pub(crate) fn begin_frame(&mut self, ppp: f32, time: f64) {
        self.frame += 1;
        self.time = time;
        // Glyph keys already contain physical pixel size. Keep both monitors'
        // layouts and pixels when windows alternate between different scales.
        self.ppp = ppp;
        if self.full {
            // Start over with an empty atlas; visible glyphs are rasterized again
            // during this frame.
            self.full = false;
            self.atlas.clear();
            self.shelf = Shelf::new(self.atlas_size);
            self.sprite_shelf = Shelf::new(SPRITE_ATLAS_SIZE);
            self.uploads.clear();
            self.atlas_reset = true;
            self.resets += 1;
        }
        if self.frame.is_multiple_of(240) {
            let (f, now, keep) = (self.frame, self.time, self.retention);
            // A budget keeps text that changes all the time, such as a clock,
            // from filling memory while the time limit has not passed.
            let keep = if self.layouts.len() > 20_000 { 0.0 } else { keep };
            self.layouts.retain(|_, v| f - v.1 < 240 || now - v.2 < keep);
        }
    }

    /// Lays out `text` in `style`. Results are cached.
    pub fn layout(&mut self, text: &str, style: &TextStyle) -> Rc<TextLayout> {
        let st = style;
        let mut h = std::hash::DefaultHasher::new();
        self.ppp.to_bits().hash(&mut h);
        text.hash(&mut h);
        st.size.to_bits().hash(&mut h);
        st.weight.hash(&mut h);
        st.mono.hash(&mut h);
        st.family.hash(&mut h);
        st.tabular.hash(&mut h);
        st.wrap.map(f32::to_bits).hash(&mut h);
        st.max_lines.hash(&mut h);
        st.align.hash(&mut h);
        st.leading.to_bits().hash(&mut h);
        st.line_height.map(f32::to_bits).hash(&mut h);
        st.letter_spacing.to_bits().hash(&mut h);
        let key = h.finish();
        if let Some((l, used, at)) = self.layouts.get_mut(&key) {
            (*used, *at) = (self.frame, self.time);
            return l.clone();
        }
        let l = Rc::new(self.shape_words(text, st));
        self.layouts.insert(key, (l.clone(), self.frame, self.time));
        l
    }

    /// The font that has all letters of a word in Latin ones, or the first of any others, and the weight it has nearest
    /// to `weight`. Nothing where `own`, the interface font, has them itself. cosmic-text only takes fonts of exactly
    /// the weight asked for, and any font there is when the good ones do not have it.
    fn font_for(&mut self, letters: Letters, word: &str, own: &str, weight: u16) -> Option<(Rc<str>, u16)> {
        let key = (letters, weight, own.to_owned());
        let known = self.others.get(&key).cloned().unwrap_or_else(|| {
            let names = families(letters, self.fonts.locale());
            let behind = Some(self.behind.as_str()).filter(|name| !name.is_empty());
            let all: Families = std::iter::once(own)
                .chain(behind)
                .chain(names)
                .filter_map(|name| {
                    let of_family = |f: &&fontdb::FaceInfo| {
                        f.style == fontdb::Style::Normal && f.families.iter().any(|x| x.0 == name)
                    };
                    let mut faces: Vec<_> = self
                        .fonts
                        .db()
                        .faces()
                        .filter(of_family)
                        .map(|f| (f.stretch.to_number().abs_diff(5), f.weight.0.abs_diff(weight), f.weight.0, f.id))
                        .collect();
                    faces.sort_unstable_by_key(|f| (f.0, f.1, f.2));
                    let faces: Vec<_> = faces.into_iter().map(|f| (f.2, f.3)).collect();
                    (!faces.is_empty()).then(|| (Rc::from(name), faces))
                })
                .collect();
            self.others.insert(key, all.clone());
            all
        });
        let latin = letters.0 == Script::Latin;
        let belongs = |c: &char| c.script() != Script::Common && (latin || c.script() != Script::Inherited);
        let mut all: Vec<char> = if latin { word.nfc().filter(belongs).collect() } else { word.chars().filter(belongs).collect() };
        if all.is_empty() {
            all.extend(word.chars().find(|c| !c.is_whitespace()));
        }
        let first = &all[..all.len().min(1)];
        let mut has = |letters: &[char]| {
            known.iter().find_map(|(name, faces): &(Rc<str>, Vec<(u16, fontdb::ID)>)| {
                faces.iter().find_map(|&(has, id)| {
                    let font = self.fonts.get_font(id, CtWeight(weight))?;
                    let font = font.as_swash();
                    let map = font.charmap();
                    if letters.iter().any(|c| map.map(*c) == 0) {
                        return None;
                    }
                    let axis = font.variations().find(|v| v.tag() == u32::from_be_bytes(*b"wght"));
                    Some((name.clone(), axis.map_or(has, |v| weight.clamp(v.min_value() as u16, v.max_value() as u16))))
                })
            })
        };
        // A word of Latin letters that no font has as a whole stays as it is. In a run of other letters, which can be a
        // whole sentence, a rare one is no reason to write all of it in a worse font.
        let found = if latin { has(&all) } else { has(first) };
        found.filter(|(name, _)| **name != *own)
    }

    fn primary_face(&mut self, family: &str, requested: u16) -> Option<FaceMetrics> {
        let key = (family.to_owned(), requested);
        if let Some(face) = self.primary.get(&key) {
            return Some(*face);
        }
        let id = self.fonts.db().query(&fontdb::Query {
            families: &[Family::Name(family)],
            weight: CtWeight(requested),
            ..Default::default()
        })?;
        let static_weight = self.fonts.db().face(id)?.weight.0;
        let font = self.fonts.get_font(id, CtWeight(requested))?;
        let face = font.as_swash();
        let weight = face.variations().find(|v| v.tag() == u32::from_be_bytes(*b"wght"))
            .map_or(static_weight, |v| requested.clamp(v.min_value() as u16, v.max_value() as u16));
        let m = face.metrics(&[]).scale(1.);
        let width_axis = face.variations().any(|v| v.tag() == u32::from_be_bytes(*b"wdth") && v.default_value() != 100.);
        let mut metrics = FaceMetrics {
            id,
            width_axis,
            weight,
            ascent: m.ascent,
            descent: m.descent,
            leading: m.leading,
            capitals: m.cap_height,
            down: 0.,
        };
        if !self.behind.is_empty() && family == self.sans && family != self.behind {
            let behind = self.behind.clone();
            if let Some(usual) = self.primary_face(&behind, requested) {
                metrics.stand_as(usual);
            }
        }
        self.primary.insert(key, metrics);
        Some(metrics)
    }

    /// Shapes `text` and keeps words such as "either/or" on one line, as browsers do. cosmic-text breaks after the
    /// slash. The space before the word then becomes the end of the line, which leaves every byte in its place.
    fn shape_words(&mut self, text: &str, st: &TextStyle) -> TextLayout {
        let mut laid = self.shape(text, st);
        if st.wrap.is_none() || !text.contains('/') {
            return laid;
        }
        let mut text = text.to_owned();
        for _ in 0..text.matches('/').count() {
            let bytes = text.as_bytes();
            let space = laid.lines.windows(2).find_map(|l| {
                let split = l[0].end == l[1].start
                    && bytes[..l[0].end].ends_with(b"/")
                    && bytes.get(l[1].start).is_some_and(u8::is_ascii_alphanumeric);
                let line = text.get(l[0].start..l[0].end).filter(|_| split)?;
                line.trim_start().rfind(' ').map(|_| l[0].start + line.rfind(' ').unwrap_or(0))
            });
            let Some(space) = space else { break };
            text.replace_range(space..=space, "\n");
            let moved = self.shape(&text, st);
            let word = text[space + 1..].split_whitespace().next().map_or(0, str::len);
            // A word that is wider than a line has to be broken somewhere, and may stay as it was.
            if moved.lines.iter().any(|l| l.start == space + 1 && l.end < space + 1 + word) {
                break;
            }
            laid = moved;
        }
        laid
    }

    fn shape(&mut self, text: &str, st: &TextStyle) -> TextLayout {
        use cosmic_text::FeatureTag;
        let ppp = self.ppp;
        let px = st.size * ppp;
        let display = !st.mono && !self.title.is_empty() &&
            st.family.map_or(st.size >= 19. && st.weight.value() >= 700, |f| f == self.title);
        let family = if let Some(name) = st.family {
            name.to_owned()
        } else if st.mono {
            self.mono.clone()
        } else if display {
            self.title.clone()
        } else {
            self.sans.clone()
        };
        let requested = st.weight.value();
        let metrics = self.primary_face(&family, requested);
        let weight = metrics.map_or(requested, |m| m.weight);
        let (line_h, baseline) = metrics.map_or_else(|| {
            let h = st.line_height.map_or(px * 1.28 * st.leading, |h| h * ppp).max(1.);
            (h, (h * 0.5 + px * 0.35).round())
        }, |m| m.line_box(px, st, ppp));
        if (st.wrap.is_none() || (st.max_lines == Some(1) && st.align == TextAlign::Left))
            && let Some(face) = metrics
            && let Some(mut label) = self.label_run(text, st, face, line_h / ppp, baseline / ppp)
        {
            if let Some(limit) = st.wrap && label.size.x > limit {
                let dots = self.layout("…", &TextStyle { wrap: None, max_lines: None, ..*st });
                label.mark_overflow(&dots, limit, text.len(), None);
            }
            return label;
        }
        if !matches!(st.max_lines, Some(0 | 1))
            && let Some(face) = metrics
            && let Some(layout) = self.wrapped_run(text, st, face, line_h / ppp, baseline / ppp)
        {
            return self.cut(layout, text, st);
        }
        let mut attrs = Attrs::new().family(Family::Name(&family)).weight(CtWeight(weight));
        if st.tabular {
            attrs.font_features.enable(FeatureTag::new(b"tnum"));
        }
        if st.letter_spacing != 0.0 {
            attrs = attrs.letter_spacing(st.letter_spacing);
            attrs.font_features.disable(FeatureTag::STANDARD_LIGATURES);
            attrs.font_features.disable(FeatureTag::CONTEXTUAL_LIGATURES);
        }
        let cyrillic = if st.mono {
            ""
        } else if display {
            &self.title_cyrillic
        } else {
            &self.sans_cyrillic
        };
        let cyrillic = cyrillic.to_string();
        let plain = st.mono || text.chars().all(|c| (c as u32) < 0x0370);
        // Only letters that no common font lacks are below this. A text gets here once, then its layout is kept.
        // Except in a font that somebody has chosen: it may be one for signs, or for capitals only.
        let chosen = !self.behind.is_empty() && !st.mono;
        let common = |c: char| (c as u32) < 0x0100 && !(chosen && c.is_alphabetic());
        let own = metrics.filter(|_| !st.mono && !text.chars().all(common));
        let own = own.and_then(|face| self.fonts.get_font(face.id, CtWeight(weight)));
        let missing = |c: char| {
            !common(c)
                && (c.script() == Script::Latin || ('\u{300}'..'\u{370}').contains(&c))
                && own.as_ref().is_some_and(|f| f.as_swash().charmap().map(c) == 0)
        };
        let lacks = text.chars().any(missing);
        let mut parts = if plain && !lacks { Vec::new() } else { parts(text, self.fonts.locale()) };
        if lacks {
            parts = whole_words(text, parts, missing);
        }
        let parts: Vec<_> = parts
            .into_iter()
            .map(|(range, part)| {
                let font = match part {
                    Part::Own => None,
                    Part::Cyrillic => (!cyrillic.is_empty()).then(|| (Rc::from(cyrillic.as_str()), weight)),
                    Part::Other(letters) => self.font_for(letters, &text[range.clone()], &family, weight),
                };
                let latin = matches!(part, Part::Other((Script::Latin, _)));
                (range, part == Part::Cyrillic || latin, font)
            })
            .collect();
        let align = match st.align {
            TextAlign::Left => None,
            TextAlign::Center => Some(CtAlign::Center),
            TextAlign::Right => Some(CtAlign::Right),
        };
        let b = &mut self.buffer;
        b.set_metrics(Metrics::new(px, line_h));
        // Without wrapping cosmic-text loses a number that comes before the first letter read from
        // the right. With no width given such text stays on one line either way.
        let wraps = st.wrap.is_some() || text.chars().any(is_rtl);
        b.set_wrap(if wraps { Wrap::WordOrGlyph } else { Wrap::None });
        b.set_size(st.wrap.map(|w| w * ppp), None);
        // cosmic-text counts visual lines within each hard paragraph. It also fills the last line letter by
        // letter, where a browser breaks it like every other line and puts the dots behind the last word.
        b.set_ellipsize(match st.max_lines.filter(|&n| n == 1 && !text.contains('\n')) {
            Some(lines) => cosmic_text::Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(lines)),
            None => cosmic_text::Ellipsize::None,
        });
        if parts.iter().any(|p| p.2.is_some()) {
            let spans = parts.iter().map(|(range, tracked, font)| {
                let attrs = match font {
                    // The tight tracking is made for Latin and Cyrillic. Arabic letters would run into another.
                    Some((name, w)) if !tracked => Attrs::new().family(Family::Name(name)).weight(CtWeight(*w)),
                    Some((name, w)) => attrs.clone().family(Family::Name(name)).weight(CtWeight(*w)),
                    None => attrs.clone(),
                };
                (&text[range.clone()], attrs)
            });
            b.set_rich_text(spans, &attrs, Shaping::Advanced, align);
        } else {
            b.set_text(text, &attrs, Shaping::Advanced, align);
        }
        b.shape_until_scroll(&mut self.fonts, false);

        // Byte offset of each source line in the full text.
        let mut line_start = vec![0usize];
        for (i, c) in text.char_indices() {
            if c == '\n' {
                line_start.push(i + 1);
            }
        }
        let mut glyphs = Vec::new();
        let mut lines: Vec<Line> = Vec::new();
        let mut width = 0f32;
        let mut last_line = None;
        for run in b.layout_runs() {
            if st.max_lines.is_some_and(|n| lines.len() > n) { break; }
            let continues = last_line == Some(run.line_i);
            last_line = Some(run.line_i);
            let first_glyph = glyphs.len();
            let base = line_start.get(run.line_i).copied().unwrap_or(0);
            let mut cells: Vec<Cell> = Vec::with_capacity(run.glyphs.len());
            let (mut start, mut end) = (usize::MAX, 0);
            for g in run.glyphs {
                glyphs.push(Glyph {
                    start: base + g.start,
                    pos: vec2(
                        (g.x + g.font_size * g.x_offset) / ppp,
                        (run.line_top + baseline + g.y - g.font_size * g.y_offset) / ppp,
                    ),
                    font: g.font_id,
                    glyph: g.glyph_id,
                    weight: g.font_weight,
                    flags: g.cache_key_flags,
                    width_axis: false,
                });
                let (left, right) = (g.x / ppp, (g.x + g.w) / ppp);
                match cells.last_mut() {
                    // An accent is a glyph of its own above its letter.
                    Some(c) if c.start == base + g.start => {
                        c.end = c.end.max(base + g.end);
                        (c.left, c.right) = (c.left.min(left), c.right.max(right));
                    }
                    _ => cells.push(Cell { start: base + g.start, end: base + g.end, left, right, rtl: g.level.is_rtl() }),
                }
                start = start.min(base + g.start);
                end = end.max(base + g.end);
            }
            if start == usize::MAX {
                start = base;
                end = base;
            }
            cells.sort_by_key(|c| c.start);
            // A space that did not fit any more ends the line above. cosmic-text lets it indent the next one.
            let blank = cells.iter().take_while(|c| continues && !run.rtl && text[c.start..c.end] == *" ").count();
            if blank > 0 && blank < cells.len() && st.align == TextAlign::Left {
                let shift = cells[blank].left;
                glyphs[first_glyph..].iter_mut().for_each(|g| g.pos.x = (g.pos.x - shift).max(0.0));
                for c in &mut cells {
                    (c.left, c.right) = ((c.left - shift).max(0.0), (c.right - shift).max(0.0));
                }
            }
            // Glyphs that are read from the right come in that order too.
            let (first_x, last_x) = cells.iter().fold((0f32, 0f32), |(a, b), c| (a.min(c.left), b.max(c.right)));
            width = width.max(last_x - first_x);
            lines.push(Line { top: run.line_top / ppp, height: run.line_height / ppp, start, end, cells, rtl: run.rtl });
        }
        // cosmic-text lays out the empty line after a final newline itself;
        // add it only when it did not.
        if text.ends_with('\n') && last_line.is_none_or(|i| i + 1 < line_start.len()) {
            let top = lines.last().map_or(0.0, |l| l.top + l.height);
            lines.push(Line::empty(top, line_h / ppp, text.len()));
        }
        if lines.is_empty() {
            lines.push(Line::empty(0.0, line_h / ppp, 0));
        }
        if let (Some(w), true) = (st.wrap, st.align != TextAlign::Left) {
            width = w;
        } else if lines.iter().any(|l| l.rtl) {
            // Wrapped text that is read from the right hugs the right of the room it has. Its
            // block starts at the left like any other, no wider than its longest line.
            let left = lines.iter().flat_map(|l| &l.cells).map(|c| c.left).fold(f32::MAX, f32::min);
            if left > 0.0 && left < width {
                width -= left;
                glyphs.iter_mut().for_each(|g| g.pos.x -= left);
                for c in lines.iter_mut().flat_map(|l| &mut l.cells) {
                    (c.left, c.right) = (c.left - left, c.right - left);
                }
            }
        }
        if st.max_lines == Some(0) {
            lines.clear();
            glyphs.clear();
            width = 0.;
        } else if let (Some(_), Some(limit)) = (st.max_lines, st.wrap)
            && width > limit + 0.001 && lines.len() == 1
        {
            // Even the ellipsis would overflow.
            width = 0.;
            glyphs.clear();
            lines[0].cells.clear();
        }
        let height = lines.last().map_or(0., |l| l.top + l.height);
        let layout = TextLayout {
            size: vec2(width, height),
            font_size: st.size,
            baseline: baseline / ppp,
            glyphs,
            lines,
            #[cfg(feature = "marks")]
            text: text.into(),
            #[cfg(feature = "marks")]
            cut: false,
        };
        self.cut(layout, text, st)
    }

    /// Leaves out the lines there is no room for and puts dots behind the last one.
    fn cut(&mut self, mut layout: TextLayout, text: &str, st: &TextStyle) -> TextLayout {
        if let Some(limit) = st.max_lines && limit > 0 && layout.lines.len() > limit {
            layout.lines.truncate(limit);
            let dots = self.layout("…", &TextStyle { wrap: None, max_lines: None, ..*st });
            let last = &layout.lines[limit - 1];
            let written = text[last.start..last.end].trim_end().len();
            let blank = (written > 0 && !last.rtl).then_some(last.start + written);
            layout.mark_overflow(&dots, st.wrap.unwrap_or(layout.size.x), text.len(), blank);
        }
        layout
    }

    /// The font of every glyph of `l`, to check that text looks right in all languages.
    #[cfg(feature = "marks")]
    pub fn faces(&mut self, l: &TextLayout) -> Vec<Face> {
        let px = l.font_size * self.ppp;
        let mut out = Vec::with_capacity(l.glyphs.len());
        for g in &l.glyphs {
            let (family, weight) = self.fonts.db().face(g.font).map(|f| (f.families.first().map_or(String::new(), |x| x.0.clone()), f.weight.0)).unwrap_or_default();
            let key = CacheKey::new(g.font, g.glyph, px, (0.0, 0.0), g.weight, g.flags).0;
            let ink = self.swash.get_image_uncached(&mut self.fonts, key).map(|i| i.placement).filter(|p| p.height > 0);
            let ink = ink.map(|p| (g.pos.y - p.top as f32 / self.ppp, g.pos.y + (p.height as f32 - p.top as f32) / self.ppp));
            out.push(Face { start: g.start, missing: g.glyph == 0, family, weight, ink });
        }
        out
    }

    /// Rasterize (or fetch) a glyph drawn at pixel position `pos`. Returns the
    /// entry plus the integer pixel origin.
    pub(crate) fn glyph(
        &mut self,
        g: &Glyph,
        px: f32,
        pos: Vec2,
        coverage: Option<&'static [u8; 256]>,
    ) -> Option<(AtlasEntry, Vec2)> {
        // The part of a pixel is applied to the outline, whose y axis points
        // up. Given with y down, text that sinks slowly would rise within each
        // pixel and jump back at the next one.
        let (key, x, up) = CacheKey::new(g.font, g.glyph, px, (pos.x, -pos.y), g.weight, g.flags);
        // The same glyph can appear in light and dark ink in one frame.
        // Static tables have stable addresses for the lifetime of the atlas.
        let k = Key::Glyph(key, g.width_axis, coverage.map_or(0, |t| t.as_ptr() as usize));
        let origin = vec2(x as f32, -up as f32);
        if let Some(e) = self.atlas.get(&k) {
            return e.map(|e| (e, origin));
        }
        // Room for the glyph itself, and for a card that rises a little after its text was painted.
        let near = |(middle, radius): (Vec2, f32)| (pos - middle * self.ppp).length() < (radius + 48.0) * self.ppp + px * 2.0;
        if !self.seen.is_none_or(near) {
            return None;
        }
        let image = if g.width_axis {
            self.variable_image(key)
        } else {
            self.swash.get_image_uncached(&mut self.fonts, key)
        };
        let entry = image.and_then(|img| {
            let p = img.placement;
            if p.width == 0 || p.height == 0 {
                return None;
            }
            let color = matches!(img.content, SwashContent::Color);
            let mut data = match img.content {
                SwashContent::SubpixelMask => img.data.as_chunks::<4>().0.iter().map(|c| c[1]).collect(),
                _ => img.data,
            };
            if !color && let Some(table) = coverage {
                for a in &mut data {
                    *a = table[*a as usize];
                }
            }
            self.insert(color, p.width, p.height, &data, vec2(p.left as f32, -p.top as f32))
        });
        self.atlas.insert(k, entry);
        entry.map(|e| (e, origin))
    }

    /// Icon rasterized at `px` by `px` pixels.
    pub(crate) fn icon(&mut self, icon: &'static IconPaths, px: u32) -> Option<AtlasEntry> {
        let k = Key::Icon(std::ptr::from_ref(icon) as usize, px);
        if let Some(e) = self.atlas.get(&k) {
            return *e;
        }
        let (data, w, h) = icon.rasterize(px);
        let entry = self.insert(false, w, h, &data, Vec2::ZERO);
        self.atlas.insert(k, entry);
        entry
    }
    /// The arrows of shuffle on their way, for an icon of `px` pixels.
    pub(crate) fn arrows(&mut self, step: u32, px: u32) -> Option<AtlasEntry> {
        let k = Key::Arrows(step, px);
        if let Some(e) = self.atlas.get(&k) {
            return *e;
        }
        let (data, w, h) = crate::icon::shuffle::rasterize(step, px);
        let entry = self.insert(false, w, h, &data, Vec2::ZERO);
        self.atlas.insert(k, entry);
        entry
    }

    fn insert(&mut self, color: bool, w: u32, h: u32, data: &[u8], offset: Vec2) -> Option<AtlasEntry> {
        let mut place = if color { self.sprite_shelf.allocate(w, h) } else { self.shelf.allocate(w, h) };
        while place.is_none() && !color && self.atlas_size < MAX_ATLAS_SIZE {
            self.grow_atlas();
            place = self.shelf.allocate(w, h);
        }
        let size = if color { SPRITE_ATLAS_SIZE } else { self.atlas_size } as f32;
        let Some((x, y)) = place else {
            // Starting over makes room, except for a glyph larger than the
            // whole atlas, which would start it over in every frame.
            self.full |= w + 2 <= size as u32 && h + 2 <= size as u32;
            return None;
        };
        // Shelf leaves a one-texel gutter. On a repack the GPU texture still
        // contains the old pixels there. Clear the shared gutter as part of
        // this upload so linear filtering never samples a previous neighbor.
        let channels = if color { 4 } else { 1 };
        let row = w as usize * channels;
        let stride = row + 2 * channels;
        let mut padded = vec![0; stride * (h as usize + 2)];
        for (src, dst) in data.chunks_exact(row).zip(padded[stride..].chunks_exact_mut(stride)) {
            dst[channels..channels + row].copy_from_slice(src);
        }
        self.uploads.push(AtlasUpload {
            color, x: x - 1, y: y - 1, w: w + 2, h: h + 2, data: padded,
        });
        Some(AtlasEntry {
            uv: [x as f32 / size, y as f32 / size, (x + w) as f32 / size, (y + h) as f32 / size],
            offset,
            size: vec2(w as f32, h as f32),
            color,
        })
    }

    /// Doubles the glyph atlas instead of emptying it. Glyphs keep their
    /// pixels in the top left quarter; the renderer copies them over.
    fn grow_atlas(&mut self) {
        self.grown = true;
        self.atlas_size *= 2;
        self.shelf.size = self.atlas_size;
        for e in self.atlas.values_mut().flatten() {
            if !e.color {
                e.uv = e.uv.map(|v| v * 0.5);
            }
        }
    }

    /// The atlas grew during this frame.
    pub(crate) fn take_grown(&mut self) -> bool {
        std::mem::take(&mut self.grown)
    }

    /// The atlas overflowed during this frame; it is rebuilt on the next one.
    pub(crate) fn needs_rebuild(&self) -> bool {
        self.full
    }
}

#[cfg(test)]
mod metrics_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn secondary_context_needs_no_default_font_to_open() {
        let engine = TextEngine::placeholder();
        assert_eq!(engine.fonts.db().faces().count(), 0);
    }

    #[test]
    fn alternating_window_dpi_keeps_both_layouts_and_the_atlas() {
        let mut text = TextEngine::new();
        let style = TextStyle::new(15.);
        text.begin_frame(1., 0.);
        let a = text.layout("Shared", &style);
        text.begin_frame(1.5, 0.01);
        let b = text.layout("Shared", &style);
        assert!(!Rc::ptr_eq(&a, &b));
        text.begin_frame(1., 0.02);
        assert!(Rc::ptr_eq(&a, &text.layout("Shared", &style)));
        assert!(!text.atlas_reset);
    }

    /// The usual font is part of the program, and its titles stand for one that somebody has installed.
    fn with_a_font_of_the_user() -> TextEngine {
        let of = |name: &str| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts").join(name);
        let mut text = TextEngine::new();
        for name in ["figtree-text-regular.ttf", "figtree-text-bold.ttf"] {
            text.add_font(std::fs::read(of(name)).unwrap());
        }
        text.add_installed_font(of("figtree-title-bold.ttf")).unwrap();
        text.add_installed_font(of("figtree-title-extrabold.ttf")).unwrap();
        text.set_families("Gravify Figtree", "Gravify Figtree", "", "");
        text.begin_frame(1., 0.);
        text
    }

    #[test]
    fn only_installed_families_are_listed_and_each_of_them_once() {
        let names = with_a_font_of_the_user().installed_families();
        assert_eq!(names.iter().filter(|name| *name == "Gravify Figtree Title").count(), 1, "it has two files");
        assert!(!names.iter().any(|name| name == "Gravify Figtree" || name.starts_with(['.', '@'])));
        assert!(names.windows(2).all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase()));
    }

    #[test]
    fn a_font_of_signs_is_known_by_what_it_says_about_itself() {
        let mut text = with_a_font_of_the_user();
        assert!(!text.draws_signs("Gravify Figtree Title") && !text.draws_signs("Nobody Has This"));
        #[cfg(windows)]
        for name in ["Wingdings", "Webdings", "Symbol"] {
            assert!(text.draws_signs(name), "{name}");
        }
        #[cfg(windows)]
        for name in ["Georgia", "Segoe UI", "Segoe UI Emoji", "Segoe UI Symbol"] {
            assert!(!text.draws_signs(name), "{name}");
        }
        // The same font, which now says that it has signs.
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/figtree-title-bold.ttf");
        let mut bytes = std::fs::read(file).unwrap();
        let entry = bytes.windows(4).position(|tag| tag == b"OS/2").unwrap();
        let table = u32::from_be_bytes(bytes[entry + 8..entry + 12].try_into().unwrap()) as usize;
        bytes[table + 32] = 5;
        let own = text.fonts.db().faces().filter(|f| f.families[0].0 == "Gravify Figtree Title").map(|f| f.id);
        own.collect::<Vec<_>>().into_iter().for_each(|id| text.fonts.db_mut().remove_face(id));
        text.add_font(bytes);
        assert!(text.draws_signs("Gravify Figtree Title"));
    }

    /// Whatever is installed where this runs. A font may say that it is twice as high, or have no letters at all.
    #[cfg(all(windows, feature = "marks"))]
    #[test]
    fn every_installed_family_stands_on_the_lines_of_the_usual_one() {
        let mut text = with_a_font_of_the_user();
        let words = ["Midnight Şarkı", "Жизнь"];
        let middle = |text: &mut TextEngine, layout: &TextLayout| {
            let faces = text.faces(layout);
            assert!(faces.iter().all(|face| !face.missing), "a letter is missing in {:?}", faces[0].family);
            let (top, bottom) = faces.iter().find(|face| face.start == 0).unwrap().ink.unwrap();
            (top + bottom) / 2.
        };
        let sizes = [11., 14., 16., 24., 48.];
        let usual = sizes.map(|size| words.map(|word| text.layout(word, &TextStyle::new(size)).size.y));
        let capital = { let layout = text.layout("H", &TextStyle::new(48.)); middle(&mut text, &layout) };
        for name in text.installed_families() {
            text.set_chosen_family(&name, "Gravify Figtree", "");
            for (size, usual) in sizes.into_iter().zip(usual) {
                for bold in [Weight::Regular, Weight::Bold] {
                    let layouts = words.map(|word| text.layout(word, &TextStyle::new(size).weight(bold)));
                    assert_eq!(layouts.each_ref().map(|l| l.size.y), usual, "{name} at {size}");
                    layouts.iter().for_each(|layout| { middle(&mut text, layout); });
                }
            }
            let layout = text.layout("H", &TextStyle::new(48.));
            let off = middle(&mut text, &layout) - capital;
            println!("{off:.1} {name}");
            assert!(off.abs() < 8., "{name} stands {off} too low");
        }
        text.set_families("Gravify Figtree", "Gravify Figtree", "", "");
        let layout = text.layout("H", &TextStyle::new(48.));
        assert_eq!(middle(&mut text, &layout), capital, "back to the usual font");
    }

    #[test]
    fn large_glyph_grows_past_multiple_shelves_in_one_frame() {
        let mut text = TextEngine::new();
        let w = ATLAS_SIZE * 2;
        let entry = text.insert(false, w, 1, &vec![255; w as usize], Vec2::ZERO).unwrap();
        assert_eq!(entry.size.x, w as f32);
        assert!(text.atlas_size >= w + 2);
        assert!(!text.full);
    }

    #[cfg(windows)]
    #[test]
    fn mapped_face_stays_read_only_and_releases_its_handle() {
        let source = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/segoeui.ttf");
        let path = std::env::temp_dir().join(format!("glass-font-{}.ttf", std::process::id()));
        std::fs::copy(source, &path).unwrap();
        let mut text = TextEngine::new();
        let count = text.fonts.db().faces().count();
        text.add_font_file(&path).unwrap();
        assert!(text.fonts.db().faces().count() > count);
        assert!(std::fs::File::options().write(true).open(&path).is_err());
        drop(text);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn icon_edges_survive_atlas_reuse() {
        use crate::prelude::*;
        struct Buttons(bool);
        impl App for Buttons {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                if self.0 {
                    ctx.text.insert(false, 128, 24, &[255; 128 * 24], Vec2::ZERO);
                    return;
                }
                use crate::icon::Icon;
                for (i, glyph) in [Icon::Play, Icon::Pause, Icon::ChevronLeft].into_iter().enumerate() {
                    let at = vec2(20.25 + 40. * i as f32, 20.25);
                    ctx.background().icon(at, 18.7, glyph, Color::WHITE);
                }
            }
        }
        let mut host = crate::headless::Headless::new(120, 40, 1.).unwrap();
        host.ctx.clear_color = Color::black(1.);
        host.step(&mut Buttons(false), 0.016, &[]);
        let clean = host.pixels();
        host.ctx.text.full = true;
        host.step(&mut Buttons(true), 0.016, &[]);
        host.ctx.text.full = true;
        host.step(&mut Buttons(false), 0.016, &[]);
        let changed = host.pixels().iter().zip(&clean).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 0, "neighbor pixels leaked into the filtered icon");
    }

    #[test]
    fn coverage_is_part_of_the_glyph_cache_key() {
        static CLEAR: [u8; 256] = [0; 256];
        let mut engine = TextEngine::new();
        let layout = engine.layout("A", &TextStyle::new(16.));
        let g = &layout.glyphs[0];
        engine.glyph(g, 16., Vec2::ZERO, None).unwrap();
        assert!(engine.uploads.last().unwrap().data.iter().any(|&v| v != 0));
        engine.glyph(g, 16., Vec2::ZERO, Some(&CLEAR)).unwrap();
        assert!(engine.uploads.last().unwrap().data.iter().all(|&v| v == 0));
        engine.glyph(g, 16., Vec2::ZERO, None).unwrap();
        assert_eq!(engine.uploads.len(), 2);
    }

    #[test]
    fn a_text_is_cut_where_another_font_draws_it() {
        let cut = |s: &str, locale: &str| -> Vec<(String, Part)> {
            parts(s, locale).into_iter().map(|(r, p)| (s[r].to_string(), p)).collect()
        };
        let han = |l| Part::Other((Script::Han, l));
        assert_eq!(cut("Ода 2", "en-US"), [("Ода".into(), Part::Cyrillic), (" 2".into(), Part::Own)]);
        // Kana tells that the characters next to it are Japanese, whatever the language of the interface is.
        assert_eq!(cut("東京タワー", "zh-CN"), [("東京タワー".into(), han("ja"))]);
        assert_eq!(cut("東京", "ja"), [("東京".into(), han("ja"))]);
        assert_eq!(cut("東京", "en-US"), [("東京".into(), han("zh-CN"))]);
        // Brackets and marks stay with their letters, spaces and digits have the font of the interface.
        assert_eq!(cut("Mix「東京」。 5", "ja"), [("Mix".into(), Part::Own), ("「東京」。".into(), han("ja")), (" 5".into(), Part::Own)]);
        assert_eq!(cut("ที่", "th"), [("ที่".into(), Part::Other((Script::Thai, "")))]);
        assert_eq!(cut("“a” – …", "en-US").len(), 1);
    }

    #[test]
    fn a_word_that_the_font_lacks_a_letter_of_is_cut_out_as_a_whole() {
        let cut = |s: &str| -> Vec<(String, bool)> {
            let all = whole_words(s, parts(s, "en-US"), |c| "ưạ".contains(c));
            all.into_iter().map(|(r, p)| (s[r].to_string(), p == Part::Own)).collect()
        };
        assert_eq!(cut("Bài hát ưa thích"), [("Bài hát ".into(), true), ("ưa".into(), false), (" thích".into(), true)]);
        assert_eq!(cut("Thoạt"), [("Thoạt".into(), false)]);
        assert_eq!(cut("(tạm) 5"), [("(".into(), true), ("tạm".into(), false), (") 5".into(), true)]);
        assert_eq!(cut("Bài hát"), [("Bài hát".into(), true)]);
        // As macOS writes the names of files.
        assert_eq!(cut("mot ta\u{323}m"), [("mot ".into(), true), ("ta\u{323}m".into(), false)]);
    }

    #[test]
    fn eastern_marks_after_latin_letters_are_no_part_of_them() {
        let cut = |s: &str| -> Vec<(String, Part)> {
            parts(s, "ja").into_iter().map(|(r, p)| (s[r].to_string(), p)).collect()
        };
        let han = Part::Other((Script::Han, "ja"));
        assert_eq!(cut("BPM："), [("BPM".into(), Part::Own), ("：".into(), han.clone())]);
        assert_eq!(cut("、"), [("、".into(), han)]);
        assert_eq!(cut("A「서울」")[1], ("「서울」".into(), Part::Other((Script::Hangul, "ko"))));
    }

    /// Before, large titles in these scripts got any font that had the weight, sometimes two for one word.
    #[test]
    fn a_large_title_has_one_font_in_every_script() {
        for (locale, s) in [("ja", "東京タワー"), ("ja", "別々の音楽"), ("ko", "서울의밤"), ("zh-CN", "上一个"), ("zh-TW", "什麼"), ("el", "Ελλάδα"), ("he", "שלום"), ("ar", "مرحبا"), ("th", "สวัสดี"), ("hi", "नमस्ते")] {
            let mut t = TextEngine::new();
            t.set_locale(locale);
            let usual = t.layout(s, &TextStyle::new(14.0));
            let title = t.layout(s, &TextStyle::new(60.0).weight(Weight::Black));
            if usual.glyphs.iter().chain(&title.glyphs).any(|g| g.glyph == 0) {
                // No font on this system has it.
                continue;
            }
            let family = |g: &Glyph| t.fonts.db().face(g.font).unwrap().families[0].0.clone();
            let mut all: Vec<String> = usual.glyphs.iter().chain(&title.glyphs).map(family).collect();
            all.dedup();
            assert_eq!(all.len(), 1, "{s} in {all:?}");
        }
    }

    #[test]
    fn caret_and_hit_agree() {
        let mut t = TextEngine::new();
        let l = t.layout("Hello glass", &TextStyle::new(16.0));
        for i in 0..=11 {
            let (x, top, h) = l.caret(i);
            assert_eq!(l.hit(vec2(x, top + h * 0.5)), i);
        }
    }

    #[test]
    fn a_span_covers_its_bytes_and_stays_on_the_line() {
        let mut t = TextEngine::new();
        let l = t.layout("Hello glass\nab", &TextStyle::new(16.0));
        let (a, b) = l.span(6, 11).unwrap();
        assert_eq!((a, b), (l.caret(6).0, l.caret(11).0));
        assert_eq!(l.span(6, 14), l.span(6, 11));
        assert_eq!(l.span(12, 13).unwrap().0, 0.0);
        assert_eq!(l.span(14, 15), None);
        // From right to left the first letter is on the right.
        let l = t.layout("שלום", &TextStyle::new(16.0));
        assert!(l.span(0, 2).unwrap().0 > l.span(2, 4).unwrap().0);
    }

    #[test]
    fn the_caret_follows_the_direction_of_the_text() {
        let mut t = TextEngine::new();
        let l = t.layout("\u{5d0}", &TextStyle::new(16.0));
        assert!(l.rtl(0) && l.caret(0).0 > l.caret(2).0, "one letter starts on its right");
        let l = t.layout("\u{5e9}\u{5dc}\u{5d5}\u{5dd}", &TextStyle::new(16.0));
        for i in [0, 2, 4, 6, 8] {
            let (x, top, h) = l.caret(i);
            assert_eq!(l.hit(vec2(x, top + h * 0.5)), i);
            assert!(i == 0 || x < l.caret(i - 2).0);
        }
        assert_eq!(l.hit(vec2(-9.0, 1.0)), 8, "the text ends on the left");

        // Latin letters around it keep their order, so what is selected can be in two pieces.
        let l = t.layout("ab \u{5d0}\u{5d1} cd", &TextStyle::new(16.0));
        assert!(!l.rtl(0));
        assert_eq!(l.pieces(0, l.lines[0].end).len(), 1);
        assert_eq!(l.pieces(0, 5).len(), 2, "the first Hebrew letter is not next to the Latin ones");
        let (left, right) = l.span(3, 5).unwrap();
        assert_eq!(l.hit(vec2(right - 0.5, 1.0)), 3);
        assert_eq!(l.hit(vec2(left + 0.5, 1.0)), 5);
    }

    #[test]
    fn text_read_from_the_right_takes_the_room_of_its_letters() {
        let mut t = TextEngine::new();
        let ends = |l: &TextLayout| {
            let cells = || l.lines.iter().flat_map(|l| &l.cells);
            (cells().map(|c| c.left).fold(f32::MAX, f32::min), cells().map(|c| c.right).fold(0.0, f32::max))
        };
        for text in ["שלום עולם", "مرحبا بالعالم", "שלום Spotify 320"] {
            let st = TextStyle::new(16.0);
            let one = t.layout(text, &st);
            assert!(one.size.x > 60.0, "{text}: {:?}", one.size);
            assert!(ends(&one).0.abs() < 0.5 && (ends(&one).1 - one.size.x).abs() < 0.5, "{text}: {:?}", ends(&one));
            // With more room than it needs it is the same, and starts at the left as well.
            let roomy = t.layout(text, &st.wrap(500.0));
            assert!((roomy.size.x - one.size.x).abs() < 1.0 && ends(&roomy).0.abs() < 0.5, "{text}: {:?}", ends(&roomy));
            // Its lines keep to the right of each other.
            let two = t.layout(text, &st.wrap(one.size.x * 0.75));
            let right = |l: &Line| l.cells.iter().map(|c| c.right).fold(0.0, f32::max);
            assert!(two.lines.len() == 2 && (right(&two.lines[0]) - right(&two.lines[1])).abs() < 6.0, "{text}");
            let right = t.layout(text, &st.wrap(500.0).align(TextAlign::Right));
            assert!(right.size.x == 500.0 && (ends(&right).1 - 500.0).abs() < 1.0, "{text}");
        }
    }

    #[test]
    fn wrapped_text_is_as_wide_as_the_same_words_on_one_line() {
        let mut t = TextEngine::new();
        let st = TextStyle::new(14.0);
        let text = "To Ye, Av. Yoko, To. AV, Ta (V, A), Yes. To, we, Va.";
        let one = t.layout(text, &st).size.x;
        assert!((t.layout(text, &st.wrap(one + 0.1)).size.x - one).abs() < 0.01);
        for room in 30..400 {
            let l = t.layout(text, &st.wrap(room as f32));
            for line in &l.lines {
                let words = text[line.start..line.end].trim_end();
                let alone = t.layout(words, &st).size.x;
                let right = line.cells.iter().map(|c| c.right).fold(0., f32::max);
                let last = line.end == text.len();
                assert!((right - alone).abs() < 0.3 && (last || right <= room as f32 + 0.1), "{room} {words}: {right} {alone}");
            }
            let covered = l.lines.windows(2).all(|w| w[0].end == w[1].start);
            assert!(covered && l.lines.last().unwrap().end == text.len());
        }
    }

    #[test]
    fn a_wrapped_line_never_starts_with_a_space() {
        let mut t = TextEngine::new();
        let text = "listen together from anywhere with others";
        for room in 40..280 {
            let l = t.layout(text, &TextStyle::new(14.0).wrap(room as f32));
            for line in &l.lines[1..] {
                let first = line.cells.iter().find(|c| text[c.start..c.end] != *" ").unwrap();
                assert!(first.left.abs() < 0.5, "{room}: {}", first.left);
            }
        }
    }

    #[test]
    fn a_word_that_is_broken_keeps_a_letter_before_the_sign_that_closes_it() {
        let mut t = TextEngine::new();
        let text = "Unbreakable?!";
        let word = t.layout("Unbreakable", &TextStyle::new(14.0)).size.x;
        let l = t.layout(text, &TextStyle::new(14.0).wrap(word + 1.0));
        assert_eq!(l.lines.iter().map(|l| &text[l.start..l.end]).collect::<Vec<_>>(), ["Unbreakabl", "e?!"]);
        for room in 20..100 {
            let l = t.layout(text, &TextStyle::new(14.0).wrap(room as f32));
            assert!(l.lines.iter().all(|l| !text[l.start..].starts_with(CLOSING)), "{room}");
        }
    }

    #[test]
    fn no_letter_is_lost_in_text_of_two_directions() {
        let mut t = TextEngine::new();
        for text in ["34 שירים • 2 שע", "34 شيء", "7 34 שיר", "2026", "Album • שלום 3", "שלום 34 abc", "12 abc שלום 5", "(34) שלום!"] {
            let l = t.layout(text, &TextStyle::new(14.0));
            let mut at: Vec<_> = l.lines.iter().flat_map(|l| &l.cells).map(|c| (c.start, c.end)).collect();
            at.sort_unstable();
            let whole = at.windows(2).all(|w| w[0].1 == w[1].0) && at[0].0 == 0 && at.last().unwrap().1 == text.len();
            assert!(whole && l.lines.len() == 1, "{text}: {at:?}");
        }
        let long = "34 שלום ".repeat(200);
        assert_eq!(t.layout(&long, &TextStyle::new(14.0)).lines.len(), 1, "it does not wrap on its own");
    }

    #[test]
    fn multi_line_offsets() {
        let mut t = TextEngine::new();
        let l = t.layout("ab\ncd", &TextStyle::new(16.0));
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.caret(3).1, l.lines[1].top);
        assert_eq!(l.hit(vec2(0.0, l.lines[1].top + 1.0)), 3);
    }

    #[test]
    fn caret_after_a_final_newline_sits_on_the_next_line() {
        let mut t = TextEngine::new();
        let l = t.layout("ab\n", &TextStyle::new(16.0));
        assert_eq!(l.lines.len(), 2);
        let typed = t.layout("ab\nc", &TextStyle::new(16.0));
        assert_eq!(l.caret(3).1, typed.caret(3).1);
        assert_eq!(l.size.y, typed.size.y);
    }

    #[test]
    fn the_locale_changes_without_losing_a_font() {
        let mut t = TextEngine::new();
        t.begin_frame(1.0, 0.0);
        let (st, faces) = (TextStyle::new(16.0), t.fonts.db().len());
        let wide = t.layout("Title 骨", &st).size.x;
        t.set_locale("ja");
        assert_eq!((t.fonts.locale(), t.fonts.db().len(), t.cached_layouts()), ("ja", faces, 0));
        assert!((t.layout("Title 骨", &st).size.x - wide).abs() < 4.0);
        t.set_locale("ja");
        assert_eq!(t.cached_layouts(), 1, "the same one changes nothing");
    }

    #[test]
    fn fractional_line_heights_and_tracking_survive_scale_changes() {
        let mut engine = TextEngine::new();
        for scale in [1., 1.25, 1.5] {
            engine.begin_frame(scale, 0.);
            let st = TextStyle::new(16.).line_height(22.);
            let normal = engine.layout("0123456789", &st);
            let spaced = engine.layout("0123456789", &st.letter_spacing(0.05));
            assert!((normal.size.y - 22.).abs() < 0.001);
            assert!((spaced.size.x - normal.size.x - 8.).abs() < 0.01);
            assert_eq!(normal.glyphs[0].pos.y, normal.baseline());
            assert!(!Rc::ptr_eq(&normal, &engine.layout("0123456789", &st.tabular())));
        }
    }

    #[test]
    fn clamp_is_one_cached_layout_and_resets_for_plain_text() {
        let mut t = TextEngine::new();
        let st = TextStyle::new(16.);
        let text = "This is a rather long title with many words and 東京";
        let a = t.layout(text, &st.clamp_lines(80., 1));
        assert!(t.cached_layouts() <= 2);
        assert!(Rc::ptr_eq(&a, &t.layout(text, &st.clamp_lines(80., 1))));
        let dots = t.layout("…", &st);
        for (input, n) in [(text, 1), (text, 2), ("one\ntwo\nthree", 2)] {
            let l = t.layout(input, &st.clamp_lines(80., n));
            assert_eq!(l.lines.len(), n);
            assert!(l.size.x <= 80.);
            assert_eq!(l.glyphs.last().unwrap().glyph, dots.glyphs[0].glyph);
        }
        assert!(t.layout(text, &st.wrap(80.)).lines.len() > 2);
        // The last line ends with a whole word when the dots fit behind it.
        let words = "one two extraordinarily long";
        let cut = t.layout(words, &st.clamp_lines(110., 1).clamp_lines(110., 2));
        let free = t.layout(words, &st.wrap(110.));
        assert_eq!(words[free.lines[1].start..free.lines[1].end].trim_end(), "extraordinarily");
        assert!(cut.size.x > free.size.x - 0.01, "the dots follow the last word");
        assert!(t.layout(text, &st.clamp_lines(0., 1)).glyphs.is_empty());
        assert_eq!(t.layout(text, &st.clamp_lines(80., 0)).size, Vec2::ZERO);
    }

    #[test]
    fn a_word_with_a_slash_stays_on_one_line() {
        let mut t = TextEngine::new();
        let st = TextStyle::new(14.);
        let words = "Steve Rowland/CultureWorks and more";
        let room = t.layout("Rowland/CultureWorks", &st).size.x + 2.;
        let l = t.layout(words, &st.wrap(room));
        let lines: Vec<_> = l.lines.iter().map(|l| words[l.start..l.end].trim()).collect();
        assert_eq!(lines, ["Steve", "Rowland/CultureWorks", "and more"]);
        // A word that is too wide for a line breaks after the slash.
        let narrow = t.layout("Steve Rowland/Cul", &st).size.x;
        let l = t.layout(words, &st.wrap(narrow));
        assert_eq!(words[l.lines[0].start..l.lines[0].end].trim(), "Steve Rowland/");
    }

    #[test]
    fn layout_is_cached() {
        let mut t = TextEngine::new();
        let a = t.layout("same", &TextStyle::new(14.0));
        let b = t.layout("same", &TextStyle::new(14.0));
        assert!(Rc::ptr_eq(&a, &b));
    }
}
