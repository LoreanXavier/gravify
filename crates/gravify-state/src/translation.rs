//! A translation belongs to one lyric revision. A late completion must never replace
//! the text of a different track or reopen a translation that was switched off.
use crate::{App, Effect};
use gravify_model::{Lyrics, Uri};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    #[default]
    Mozilla,
    MyMemory,
    DeepL,
    LibreTranslate,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Preferences {
    pub target: String,
    pub provider: Provider,
    pub models: Vec<(String, u64)>,
    pub credentials: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Secret(pub String);
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[private]")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Inspect,
    Toggle(Uri),
    Save { target: String, provider: Provider, key: Secret, endpoint: Secret },
    Delete(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Inspect,
    Cancel,
    Save { target: String, provider: Provider, key: Secret, endpoint: Secret },
    Delete(String),
    Translate { serial: u64, uri: Uri, from: String, to: String, lines: Vec<Arc<str>> },
}

#[derive(Clone, Debug)]
pub enum Update {
    Settings(Preferences),
    SettingsError(&'static str),
    Download(u64, String, u8),
    Translating(u64),
    Line(u64, usize, Arc<str>),
    Finished(u64),
    Error(u64, &'static str),
}

#[derive(Clone, Default, Debug, PartialEq)]
pub enum Phase {
    #[default]
    Off,
    Downloading(String, u8),
    Translating,
    Ready,
    Failed(&'static str),
}

#[derive(Default)]
pub struct Translation {
    pub prefs: Option<Preferences>,
    pub loading: bool,
    pub settings_error: Option<&'static str>,
    pub phase: Phase,
    pub track: Option<Uri>,
    pub lines: Vec<Arc<str>>,
    pub(crate) serial: u64,
}
pub fn language(s: &str) -> String {
    let code = s.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    if code == "zh" && matches!(s.to_ascii_lowercase().as_str(), "zh-hant" | "zh_hant" | "zh-tw" | "zh-hk") {
        return "zh_hant".to_string();
    }
    if (2..=3).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_lowercase())
        && !matches!(code.as_str(), "und" | "zxx" | "mis" | "mul")
    {
        code
    } else {
        String::new()
    }
}
pub fn skip(s: &str) -> bool {
    let mut words = s.split(|c: char| !c.is_alphabetic()).filter(|s| !s.is_empty());
    let Some(first) = words.next() else { return true };
    matches!(first.to_lowercase().as_str(), "la" | "na" | "oh" | "ah" | "da" | "ha" | "ooh" | "mm" | "uh")
        && words.all(|w| w.eq_ignore_ascii_case(first))
}

/// Lyrics without a usable language get the one that they are written in.
pub(crate) fn name_language(lyrics: &mut Lyrics) {
    if language(lyrics.language.as_deref().unwrap_or("")).is_empty() {
        lyrics.language = Some(detect(lyrics).into());
    }
}

// Used once when the answer has no usable language. Script evidence wins over isolated loan words.
pub fn detect(lyrics: &Lyrics) -> String {
    let text = lyrics
        .lines
        .iter()
        .take(32)
        .filter(|l| !skip(&l.words))
        .map(|l| l.words.as_ref())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut han = false;
    let mut cyrillic = false;
    for c in text.chars().take(4096) {
        match c {
            'ぁ'..='ヿ' => return "ja".into(),
            '가'..='힣' => return "ko".into(),
            '一'..='龯' => han = true,
            'є' | 'ї' | 'ґ' => return "uk".into(),
            'а'..='я' => cyrillic = true,
            'α'..='ω' => return "el".into(),
            'অ'..='হ' => return "bn".into(),
            'அ'..='ஹ' => return "ta".into(),
            'అ'..='హ' => return "te".into(),
            'ಅ'..='ಹ' => return "kn".into(),
            'അ'..='ഹ' => return "ml".into(),
            'ß' => return "de".into(),
            '¿' | '¡' | 'ñ' => return "es".into(),
            'א'..='ת' => return "he".into(),
            'अ'..='ह' => return "hi".into(),
            'ا'..='ي' => return "ar".into(),
            'ก'..='ฮ' => return "th".into(),
            'ğ' | 'ı' | 'ş' => return "tr".into(),
            _ => {}
        }
    }
    if han {
        return "zh".into();
    }
    if cyrillic {
        return "ru".into();
    }
    if text.contains('ç') && text.contains(['ü', 'ö']) {
        return "tr".into();
    }
    let words = text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect::<Vec<_>>();
    let mut best = (0, "");
    for (lang, hints) in [
        ("en", "the a an of with i we you are is in and to my this for on me your was it that"),
        ("de", "der die das ist mein nicht du ein und auf mit ich im am den eine zu"),
        ("es", "el la los las mi una un del en con que por yo para es y te de"),
        ("tr", "ben sen bir ve bu seni bana ne ile benim gibi gece her mi"),
        ("fr", "je tu nous vous les est des une qui pour le et dans mon"),
        ("it", "io il gli nel che una di per sono della mio"),
        ("pt", "eu os uma de meu com uma não que um para"),
        ("nl", "het mijn ik jij een voor dat op zijn"),
    ] {
        let count = words.iter().filter(|w| hints.split_whitespace().any(|hint| hint == **w)).count();
        if count > best.0 {
            best = (count, lang);
        }
    }
    best.1.into()
}

impl Translation {
    pub fn cancel(&mut self, out: &mut Vec<Effect>) {
        if matches!(self.phase, Phase::Downloading(..) | Phase::Translating) {
            out.push(Effect::Translation(Request::Cancel));
        }
        self.serial = self.serial.wrapping_add(1);
        self.phase = Phase::Off;
        self.lines = Vec::new();
        self.track = None;
    }
    pub fn update(&mut self, value: Update) {
        match value {
            Update::Settings(p) => {
                self.prefs = Some(p);
                self.loading = false;
                self.settings_error = None;
            }
            Update::SettingsError(e) => {
                self.loading = false;
                self.settings_error = Some(e);
            }
            Update::Translating(n) if n == self.serial => self.phase = Phase::Translating,
            Update::Download(n, k, p) if n == self.serial => self.phase = Phase::Downloading(k, p.min(100)),
            Update::Line(n, i, s) if n == self.serial => {
                if let Some(line) = self.lines.get_mut(i) {
                    *line = s;
                    self.phase = Phase::Translating;
                }
            }
            Update::Finished(n) if n == self.serial => self.phase = Phase::Ready,
            Update::Error(n, e) if n == self.serial => self.phase = Phase::Failed(e),
            _ => {}
        }
    }
}

impl App {
    pub(crate) fn translate(&mut self, intent: Intent, out: &mut Vec<Effect>) {
        let t = &mut self.translation;
        let request = match intent {
            Intent::Save { .. } | Intent::Delete(_) if t.loading => return,
            Intent::Inspect if t.loading || t.prefs.is_some() || t.settings_error.is_some() => return,
            Intent::Inspect => Request::Inspect,
            Intent::Delete(pair) => {
                t.cancel(out);
                Request::Delete(pair)
            }
            Intent::Save { target, provider, key, endpoint } => {
                t.cancel(out);
                Request::Save { target, provider, key, endpoint }
            }
            Intent::Toggle(uri) => {
                let was_on = t.track.as_ref() == Some(&uri) && !matches!(t.phase, Phase::Off | Phase::Failed(_));
                t.cancel(out);
                if was_on || t.loading {
                    return;
                }
                let Some(p) = &t.prefs else { return };
                let Some(lyrics) = self.store.lyrics.view(&uri).ready() else { return };
                let to = p.target.clone();
                let from = language(lyrics.language.as_deref().unwrap_or(""));
                if to == from || to.is_empty() {
                    return;
                }
                t.track = Some(uri.clone());
                if let Some(alt) = lyrics.alternatives.iter().find(|a| {
                    language(&a.language) == to
                        && a.lines.len() == lyrics.lines.len()
                        && a.lines.iter().any(|l| !l.is_empty())
                }) {
                    t.lines = alt
                        .lines
                        .iter()
                        .zip(&lyrics.lines)
                        .map(|(s, l)| if skip(&l.words) || s == &l.words { "".into() } else { s.clone() })
                        .collect();
                    t.phase = Phase::Ready;
                    return;
                }
                if from.is_empty() {
                    t.phase = Phase::Failed("Couldn’t identify the song language.");
                    return;
                }
                t.phase = Phase::Translating;
                t.lines = vec![Arc::from(""); lyrics.lines.len()];
                out.push(Effect::Translation(Request::Translate {
                    serial: t.serial,
                    uri,
                    from,
                    to,
                    lines: lyrics.lines.iter().map(|l| l.words.clone()).collect(),
                }));
                return;
            }
        };
        t.loading = true;
        t.settings_error = None;
        out.push(Effect::Translation(request));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn off_invalidates_late_results() {
        let mut state = Translation { phase: Phase::Translating, lines: vec!["".into()], ..Default::default() };
        state.update(Update::Download(0, "en-tr".into(), 31));
        assert_eq!(state.phase, Phase::Downloading("en-tr".into(), 31));
        state.update(Update::Line(0, 0, "Test".into()));
        assert_eq!(state.phase, Phase::Translating);
        let mut effects = vec![];
        state.cancel(&mut effects);
        state.update(Update::Finished(0));
        assert_eq!(state.phase, Phase::Off);
        assert_eq!(effects, [Effect::Translation(Request::Cancel)]);
    }
    #[test]
    fn missing_language_in_an_answer_uses_only_the_words() {
        for (sentence, language) in [
            ("Küçük kedi pencerenin önünde uyuyor.", "tr"),
            ("The little blue boat is waiting near the bridge.", "en"),
            ("La tienda de mi barrio abre a las nueve.", "es"),
            ("Am Montag bringe ich das Fahrrad zur Schule.", "de"),
            ("昨日、駅の近くで赤い傘を買いました。", "ja"),
            ("내일 아침에 공원에서 만나요.", "ko"),
        ] {
            let lyrics = Lyrics {
                lines: vec![gravify_model::LyricLine { words: sentence.into(), ..Default::default() }],
                ..Default::default()
            };
            assert_eq!(detect(&lyrics), language);
        }
    }

    #[test]
    fn refrains_and_tags() {
        for s in ["", "♪", "La, la la!", "oh oh"] {
            assert!(skip(s));
        }
        assert!(!skip("La casa"));
        assert_eq!(language("TR-tr"), "tr");
        assert_eq!(language("und"), "");
    }
}
