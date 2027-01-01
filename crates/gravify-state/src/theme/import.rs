//! Theme files of other people: our own format, and `color.ini` of Spicetify with all its schemes.

use super::color::{contrast, mix};
use super::{Colors, Hex, Scheme, Style, Theme};
use gravify_model::RgbColor;
use std::collections::HashMap;

const LARGEST: usize = 256 << 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub theme: Theme,
    /// Schemes without the colors that are needed.
    pub skipped: Vec<String>,
    /// It came from Spicetify, where a style sheet belongs to the colors.
    pub spicetify: bool,
}

/// `file` is the name of the file, with its folder in front: every `color.ini` has the same name.
pub fn import(file: &str, text: &str) -> Result<Imported, String> {
    if text.len() > LARGEST {
        return Err("The file is too large for a theme.".into());
    }
    let text = text.trim_start_matches('\u{feff}');
    let lower = file.to_lowercase();
    if lower.ends_with(".css") {
        return Err("Style sheets can't be used here. Choose the color.ini that belongs to it.".into());
    }
    if lower.ends_with(".json") || text.trim_start().starts_with('{') {
        let mut theme = Theme::parse(text)?;
        // A path from another computer is of no use, and one on a server would tell that server who is here.
        theme.style.forget_picture();
        return Ok(Imported { theme, skipped: Vec::new(), spicetify: false });
    }
    let (schemes, skipped) = schemes(text);
    if schemes.is_empty() {
        return Err("No colors were found in this file.".into());
    }
    let theme = Theme {
        name: name(file),
        about: "Colors from a Spicetify theme.".into(),
        style: Style::default(),
        schemes,
        ..Theme::default()
    };
    Ok(Imported { theme: theme.tidy(), skipped, spicetify: true })
}

fn name(file: &str) -> String {
    let mut parts = file.split(['/', '\\']).rev();
    let last = parts.next().unwrap_or_default();
    let stem = last.rsplit_once('.').map_or(last, |(s, _)| s);
    let folder = parts.next().unwrap_or_default();
    if matches!(stem, "color" | "colors") && !folder.is_empty() && !folder.contains(':') {
        folder.into()
    } else {
        stem.into()
    }
}

/// `ff8800`, `#ff8800` or `255,136,0`, with or without a comment behind it.
fn color(value: &str) -> Option<RgbColor> {
    let value = value.split(';').next()?.trim().trim_matches('"');
    if value.contains(',') {
        let mut parts = value.split(',').map(|p| p.trim().parse::<u8>().ok());
        let rgb = RgbColor::new(parts.next()??, parts.next()??, parts.next()??);
        return parts.next().is_none().then_some(rgb);
    }
    let digits = value.trim_start_matches('#').split_whitespace().next()?;
    (matches!(digits.len(), 3 | 6) && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| RgbColor::from_hex(digits))
        .flatten()
}

fn schemes(text: &str) -> (Vec<Scheme>, Vec<String>) {
    let mut found: Vec<(String, HashMap<String, RgbColor>)> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            found.push((name.trim().into(), HashMap::new()));
        } else if let (Some((key, value)), Some((_, colors))) = (line.split_once('='), found.last_mut()) {
            if let Some(color) = color(value) {
                colors.insert(key.trim().to_lowercase().replace('_', "-"), color);
            }
        }
    }
    let (mut schemes, mut skipped) = (Vec::new(), Vec::new());
    for (name, colors) in found {
        match scheme(&colors) {
            Some(colors) => schemes.push(Scheme { name, colors }),
            None => skipped.push(name),
        }
    }
    (schemes, skipped)
}

/// The names of Spicetify 2 say what a color was first used for. Many themes leave some out.
fn scheme(of: &HashMap<String, RgbColor>) -> Option<Colors> {
    let any = |keys: &[&str]| keys.iter().find_map(|k| of.get(*k).copied());
    let panel = any(&["main"])?;
    let text = any(&["text"])?;
    let accent = any(&["button-active", "accent-active", "accent", "button", "play-button", "spotify-green"])?;
    let window = any(&["sidebar"]).unwrap_or(panel);
    // Some have the same color for the page and for cards, and tell them apart with their style sheet.
    let apart = |c: RgbColor, part: f32| if contrast(c, panel) < 1.06 { mix(panel, text, part) } else { c };
    let raised = apart(any(&["main-elevated", "card"]).unwrap_or(panel), 0.06);
    let hover = apart(any(&["highlight-elevated", "highlight", "tab-active"]).unwrap_or(raised), 0.12);
    // Several mean a filled row with this. As a ground for text it would be useless.
    let hover = if contrast(hover, text) < 2.5 { mix(raised, text, 0.1) } else { hover };
    Some(Colors {
        window: Hex(window),
        panel: Hex(panel),
        raised: Hex(raised),
        hover: Hex(hover),
        text: Hex(text),
        subdued: Hex(any(&["subtext"]).unwrap_or(mix(text, panel, 0.25))),
        accent: Hex(accent),
        sidebar: None,
        sidebar_text: None,
        player: any(&["player"]).map(Hex),
        line: any(&["border-inactive"]).map(Hex),
        error: any(&["notification-error"]).map(Hex),
        glow: None,
        light: None,
    })
}
