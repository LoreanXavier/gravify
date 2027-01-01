//! Themes: data, never code. A theme has colors by role in one or more schemes and says how panels, covers and bars look.
//! The interface turns it into what it draws with. The format is described in `docs/themes.md`.

use gravify_model::RgbColor;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::LazyLock;

mod color;
mod import;
pub use color::{contrast, is_dark, mix, readable, Ground, Resolved};
pub use import::{import, Imported};

pub const VERSION: u32 = 1;
/// The look of the official client. It is drawn with the measured values, not with derived ones.
pub const ORIGINAL: &str = "original";

/// A color as `#rrggbb`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hex(pub RgbColor);

impl Hex {
    pub const fn new(rgb: u32) -> Self {
        Self(RgbColor::from_u32(rgb))
    }
}

impl Serialize for Hex {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&format_args!("#{:06x}", self.0.to_u32()))
    }
}

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let digits = text.trim().trim_start_matches('#');
        if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(serde::de::Error::custom(format!("{text:?} is no color like #1ed760")));
        }
        RgbColor::from_hex(digits).map(Self).ok_or_else(|| serde::de::Error::custom("no color"))
    }
}

/// What a scheme has to say. Everything that is `None` is derived from the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    /// Behind the panels.
    pub window: Hex,
    /// The page, the library and the right panel.
    pub panel: Hex,
    /// Cards, menus and fields.
    pub raised: Hex,
    /// The same under the pointer.
    pub hover: Hex,
    pub text: Hex,
    pub subdued: Hex,
    pub accent: Hex,
    /// The library, when it has a color of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<Hex>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_text: Option<Hex>,
    /// The bar of the player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<Hex>,
    /// Lines between and around things.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Hex>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Hex>,
    /// The other end of a gradient behind the panels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Hex>,
    /// How strong the light of the song is, from 0 to 1, for [`Backdrop::Playing`]. All of it without a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scheme {
    pub name: String,
    #[serde(flatten)]
    pub colors: Colors,
}

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$note:meta])* $item:ident = $label:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$note])* $item),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            pub fn label(self) -> &'static str { match self { $(Self::$item => $label),+ } }
        }
    };
}

choices!(
    /// How the three large panels stand in the window.
    Panels {
        #[default]
        Plain = "Plain",
        /// With a shadow, as if they were above the window.
        Floating = "Floating",
        /// A thin line around each.
        Outlined = "Outlined",
    }
);
choices!(
    /// The bar of the player at the bottom.
    PlayerBar {
        /// Over the whole width, without a ground of its own.
        #[default]
        Full = "Full width",
        /// On a panel of its own.
        Floating = "Floating",
        /// The same with round ends.
        Rounded = "Rounded",
        /// Three panels, each as wide as the one above it. The line of the song fills the middle one.
        Columns = "Under the panels",
    }
);
choices!(
    /// The library on the left.
    Sidebar {
        #[default]
        Panel = "Panel",
        /// Without a panel, directly on the window.
        Open = "No panel",
        /// Up to the edge of the window.
        Edge = "To the edge",
    }
);
choices!(
    Density {
        Compact = "Compact",
        #[default]
        Normal = "Normal",
        Roomy = "Roomy",
    }
);
choices!(
    Font {
        /// The font of Spotify where it is installed, otherwise Figtree.
        #[default]
        Spotify = "Spotify",
        System = "System",
        Mono = "Monospace",
        Serif = "Serif",
    }
);
choices!(
    /// What is behind the panels.
    Backdrop {
        #[default]
        Plain = "Plain",
        Gradient = "Gradient",
        /// The cover of the playing song, blurred.
        Cover = "Playing cover",
        /// A picture of the user.
        Picture = "Own picture",
        /// Light from below on the left in the color of the playing cover. Without a song it is dark.
        Playing = "Light of the song",
    }
);
choices!(
    /// How much of a picture of the user is in the window.
    PictureSize {
        /// Nothing of the window is left over, and what does not fit is cut off.
        #[default]
        Fill = "Fill the window",
        /// All of it. What is left over of the window gets the colors of its edges.
        Whole = "Show all of it",
    }
);
choices!(
    /// What one that can move does.
    PictureMoves {
        #[default]
        Normal = "Normal",
        /// Half as fast.
        Slow = "Slow",
        Still = "Stands still",
    }
);
choices!(
    /// The part of the progress line that was played.
    Progress {
        #[default]
        Even = "Even",
        /// As thick as the song was loud.
        Trail = "As loud as the song",
    }
);
choices!(
    /// What moves along a line, and in a switch.
    Handle {
        #[default]
        Ball = "Ball",
        /// A leaning bar, as the eyes of Grave are.
        Eye = "Eye",
    }
);
choices!(
    /// The ground of something that has a cover.
    Tone {
        #[default]
        Plain = "Plain",
        /// Some of the color of its cover.
        Cover = "Color of the cover",
    }
);

choices!(
    /// What a button to play looks like.
    PlayShape {
        #[default]
        Circle = "Circle",
        /// The head of the icon. The bars of pause are his eyes.
        Grave = "Grave",
    }
);
choices!(
    /// What stands beside the song and the list that play.
    PlayingSign {
        #[default]
        Bars = "Bars",
        /// The icon, nodding.
        Grave = "Grave",
    }
);
choices!(
    /// How the library shows which page is open.
    OpenMark {
        /// With a lighter ground.
        #[default]
        Ground = "Lighter",
        /// The same, and a line at its left.
        Line = "With a line",
    }
);
choices!(
    /// The button of the menu at the top left.
    MenuButton {
        #[default]
        Dots = "Dots",
        /// The icon beside the dots.
        Logo = "With the logo",
    }
);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub panels: Panels,
    pub player: PlayerBar,
    pub sidebar: Sidebar,
    pub density: Density,
    pub font: Font,
    /// A family that is installed on this computer, by its name. It goes before `font`, which is used where it is missing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font_family: String,

    // What gravify has of its own.
    pub play_shape: PlayShape,
    pub playing_sign: PlayingSign,
    pub open_mark: OpenMark,
    pub menu_button: MenuButton,

    pub backdrop: Backdrop,
    /// Path of the picture for [`Backdrop::Picture`]. It stays on this computer and is never exported.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub picture: String,
    #[serde(skip_serializing_if = "is_usual")]
    pub picture_size: PictureSize,
    /// Where it sits when its shape is another one than that of the window: from 0, at the left and at the top, to 1.
    #[serde(skip_serializing_if = "is_centered")]
    pub picture_at: [f32; 2],
    #[serde(skip_serializing_if = "is_usual")]
    pub picture_moves: PictureMoves,
    /// In points. Between the panels, and around them.
    pub gap: f32,
    pub panel_radius: f32,
    pub card_radius: f32,
    pub control_radius: f32,
    pub cover_radius: f32,
    /// How much of the backdrop is seen through the panels, from 0 to 1.
    pub clear: f32,
    /// How blurred the backdrop is, from 0 to 1.
    pub blur: f32,
    /// How much of a cover's color the header of a page takes, from 0 to 1.
    pub tint: f32,
    /// Things move. Without it changes are immediate.
    pub animated: bool,

    // Line and light. As it was before unless a theme asks for something else.
    pub progress: Progress,
    pub handle: Handle,
    /// The shortcuts at the top of Home.
    pub shortcuts: Tone,
    /// The row of the library whose page is open.
    pub open_row: Tone,
    /// Like `clear`, for the bar of the player. The same as `clear` when it is not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_clear: Option<f32>,
}

const CENTER: [f32; 2] = [0.5; 2];

fn is_centered(at: &[f32; 2]) -> bool {
    *at == CENTER
}

fn is_usual<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Default for Style {
    fn default() -> Self {
        Self {
            panels: Panels::Plain,
            player: PlayerBar::Full,
            sidebar: Sidebar::Panel,
            density: Density::Normal,
            font: Font::Spotify,
            font_family: String::new(),
            play_shape: PlayShape::Circle,
            playing_sign: PlayingSign::Bars,
            open_mark: OpenMark::Ground,
            menu_button: MenuButton::Dots,
            backdrop: Backdrop::Plain,
            picture: String::new(),
            picture_size: PictureSize::Fill,
            picture_at: CENTER,
            picture_moves: PictureMoves::Normal,
            gap: 8.0,
            panel_radius: 8.0,
            card_radius: 6.0,
            control_radius: 4.0,
            cover_radius: 4.0,
            clear: 0.0,
            blur: 0.6,
            tint: 1.0,
            animated: true,
            progress: Progress::Even,
            handle: Handle::Ball,
            shortcuts: Tone::Plain,
            open_row: Tone::Plain,
            player_clear: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub version: u32,
    /// Lower case letters, digits and hyphens. Own themes start with `own-`.
    pub id: String,
    pub name: String,
    /// One sentence about the look.
    pub about: String,
    /// Where the colors or the idea come from, with the names of the authors.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub credit: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    pub style: Style,
    pub schemes: Vec<Scheme>,
}

impl Style {
    /// Takes a picture of the user out, with all that was chosen for it. Another background stays, although a picture was
    /// there once.
    pub(crate) fn forget_picture(&mut self) {
        self.picture.clear();
        (self.picture_size, self.picture_at, self.picture_moves) = (Default::default(), CENTER, Default::default());
        if self.backdrop == Backdrop::Picture {
            self.backdrop = Backdrop::Plain;
        }
    }
}

/// At most this many schemes of one theme, and own themes.
const MOST: usize = 64;

impl Theme {
    /// Reads a theme file. Values out of range are brought into it, so that no file can break the interface.
    pub fn parse(text: &str) -> Result<Self, String> {
        let theme: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if theme.version > VERSION {
            return Err("It was made for a newer version of gravify.".into());
        }
        if theme.schemes.is_empty() {
            return Err("It has no colors.".into());
        }
        Ok(theme.tidy())
    }

    pub fn tidy(mut self) -> Self {
        let cut = |s: &mut String, most: usize| {
            *s = s.chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_owned();
        };
        for (text, most) in [
            (&mut self.id, 64),
            (&mut self.name, 40),
            (&mut self.about, 200),
            (&mut self.credit, 200),
            (&mut self.source, 200),
            (&mut self.license, 60),
            (&mut self.style.font_family, 64),
        ] {
            cut(text, most);
        }
        if self.name.is_empty() {
            self.name = "My theme".into();
        }
        self.schemes.truncate(MOST);
        self.schemes.iter_mut().for_each(|s| cut(&mut s.name, 40));
        let s = &mut self.style;
        let fit = |v: &mut f32, most: f32, usual: f32| *v = if v.is_finite() { v.clamp(0., most) } else { usual };
        fit(&mut s.gap, 24., 8.);
        fit(&mut s.panel_radius, 32., 8.);
        fit(&mut s.card_radius, 24., 6.);
        fit(&mut s.control_radius, 16., 4.);
        fit(&mut s.cover_radius, 28., 4.);
        fit(&mut s.clear, 0.9, 0.);
        fit(&mut s.blur, 1., 0.6);
        fit(&mut s.tint, 1., 1.);
        s.picture_at.iter_mut().for_each(|v| fit(v, 1., 0.5));
        s.player_clear.iter_mut().for_each(|v| fit(v, 0.9, 0.));
        self.schemes.iter_mut().flat_map(|s| &mut s.colors.light).for_each(|v| fit(v, 1., 1.));
        self.version = VERSION;
        self
    }

    /// For a file. The path of a picture says something about this computer, so it is left out.
    pub fn export(&self) -> String {
        let mut theme = self.clone();
        theme.style.forget_picture();
        serde_json::to_string_pretty(&theme).unwrap_or_default()
    }

    /// Whether it still has the name that the editor gave it.
    pub fn is_unnamed_copy_of(&self, source: &Self) -> bool {
        !source.is_own() && self.name == copy_name(source)
    }

    pub fn is_own(&self) -> bool {
        self.id.starts_with("own-")
    }

    /// The scheme of this name, or the first one.
    pub fn scheme(&self, name: &str) -> &Scheme {
        self.schemes.iter().find(|s| s.name == name).unwrap_or(&self.schemes[0])
    }
}

macro_rules! files {
    ($($name:literal),+ $(,)?) => { &[$(($name, include_str!(concat!("../../themes/", $name, ".json")))),+] };
}

const FILES: &[(&str, &str)] = files![
    "gravify",
    "original",
    "ember",
    "paper",
    "haze",
    "catppuccin",
    "rose-pine",
    "tokyo-night",
    "dracula",
    "nord",
    "gruvbox",
    "sleek",
    "dribbblish",
    "comfy",
    "bloom",
    "ziro",
    "text",
    "starry-night",
];

/// The themes that come with the program, in the order in which they are shown.
pub fn built_in() -> &'static [Theme] {
    static THEMES: LazyLock<Vec<Theme>> =
        LazyLock::new(|| FILES.iter().filter_map(|(_, text)| Theme::parse(text).ok()).collect());
    &THEMES
}

/// What stands in for a theme that is not there any more, and for colors that a theme leaves out.
pub fn original() -> &'static Theme {
    let themes = built_in();
    themes.iter().find(|t| t.id == ORIGINAL).unwrap_or(&themes[0])
}

/// What the user chose. It is part of the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: String,
    pub scheme: String,
    /// The accent follows the cover of the playing song.
    pub from_cover: bool,
    /// Themes the user made or imported.
    pub own: Vec<Theme>,
    /// What the editor had when the program ended. The whole window shows it, so nobody expects to lose it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Box<Theme>>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { theme: ORIGINAL.into(), scheme: String::new(), from_cover: false, own: Vec::new(), draft: None }
    }
}

/// What a copy is called until somebody gives it a name.
fn copy_name(of: &Theme) -> String {
    format!("My {}", of.name)
}

impl Appearance {
    pub fn find(&self, id: &str) -> Option<&Theme> {
        built_in().iter().chain(&self.own).find(|t| t.id == id)
    }

    /// After loading: files can be changed by hand.
    pub(crate) fn tidy(&mut self) {
        let usable = |t: &Theme| t.is_own() && !t.schemes.is_empty();
        self.own.retain(usable);
        self.draft = self.draft.take().filter(|t| usable(t)).map(|t| Box::new(t.tidy()));
        self.own.truncate(MOST);
        self.own = std::mem::take(&mut self.own).into_iter().map(Theme::tidy).collect();
    }

    fn free_id(&self) -> String {
        let taken = |n: &usize| self.own.iter().any(|t| t.id == format!("own-{n}"));
        format!("own-{}", (1..).find(|n| !taken(n)).unwrap_or(1))
    }
}

/// What the user does on the Themes page.
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Choose {
        theme: String,
        scheme: String,
    },
    /// Shows it until the next one, without choosing it.
    Preview(Option<(String, String)>),
    /// Shows it on every page until the user keeps it or ends that.
    Hold(Option<(String, String)>),
    FromCover(bool),
    /// Opens the editor with a copy of the theme that is on.
    Edit,
    /// What a new copy is called in the language of the user. That is no change of theirs.
    Called(String),
    /// The editor changed something. It is seen at once.
    Draft(Box<Theme>),
    /// Keeps what the editor has and turns it on.
    Save,
    Discard,
    Delete(String),
    /// The host read a file: its name and content.
    Import {
        file: String,
        text: String,
    },
    /// The host has a picture for the editor.
    Picture(String),
    /// The host wrote a file, or could not.
    Exported(Result<String, String>),
}

/// What came of the last file.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Imported(Box<Imported>),
    Exported(String),
    Failed(String),
    /// There are as many own themes as fit.
    Full,
}

/// What lasts only until the program ends.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub preview: Option<(String, String)>,
    /// Like `preview`, and it stays when the page changes.
    pub held: Option<(String, String)>,
    pub draft: Option<Box<Theme>>,
    /// What the editor began with. Not known for a draft of the last time, which was kept because it had changes.
    begun: Option<Box<Theme>>,
    /// Where the user wanted to go. It waits for the answer to [`crate::Dialog::UnsavedTheme`].
    leaving: Option<Box<crate::Action>>,
    pub notice: Option<Notice>,
}

impl Live {
    /// The editor has something that would be lost.
    pub fn unsaved(&self) -> bool {
        self.draft.is_some() && self.draft != self.begun
    }
}

impl crate::App {
    /// The theme and the scheme that are shown now.
    pub fn theme(&self) -> (&Theme, &Scheme) {
        let look = &self.settings.appearance;
        let (theme, scheme) = match (&self.look.draft, self.look.preview.as_ref().or(self.look.held.as_ref())) {
            (_, Some((id, scheme))) => (look.find(id), scheme),
            (Some(draft), None) => (Some(&**draft), &look.scheme),
            _ => (look.find(&look.theme), &look.scheme),
        };
        let theme = theme.unwrap_or(original());
        (theme, theme.scheme(scheme))
    }

    /// The accent of the playing cover, when the user wants that.
    pub fn cover_accent(&self) -> Option<RgbColor> {
        if !self.settings.appearance.from_cover {
            return None;
        }
        let song = self.player.playing.as_ref()?;
        match &song.item {
            gravify_model::PlaylistItemContent::Track(track) => {
                let known = self.store.now_playing.view(&track.uri).ready().and_then(|n| n.palette);
                known.map(|p| p.background).or(track.color)
            }
            gravify_model::PlaylistItemContent::Episode(_) => None,
        }
    }

    /// The panels share the window by the room that the theme leaves between them.
    pub(crate) fn use_theme(&mut self) {
        self.panels.set_gap(self.theme().0.style.gap.round() as i32);
    }

    /// Whether `action` has to wait, because it leads away from a theme with changes that are not saved.
    pub(crate) fn asks_about_theme(&mut self, action: &crate::Action) -> bool {
        use crate::{Action, Dialog, Route};
        let leaves = match action {
            Action::Go(to) => to.route != Route::Themes,
            Action::Open(uri) => Route::of(uri).is_some(),
            Action::Travel(by) => self.history.can_go(*by),
            _ => false,
        };
        if !leaves || self.look.draft.is_none() {
            return false;
        }
        if !self.look.unsaved() {
            self.change_theme(Intent::Discard);
            return false;
        }
        self.look.leaving = Some(Box::new(action.clone()));
        self.dialog = Some(Dialog::UnsavedTheme);
        true
    }

    /// The answer. Gives back what has waited for it.
    pub(crate) fn leave_theme(&mut self, save: bool) -> Option<crate::Action> {
        let to = self.look.leaving.take();
        self.change_theme(if save { Intent::Save } else { Intent::Discard });
        to.map(|to| *to)
    }

    pub(crate) fn stay_with_theme(&mut self) {
        self.look.leaving = None;
    }

    /// Returns whether the settings have to be written.
    pub(crate) fn change_theme(&mut self, intent: Intent) -> bool {
        let look = &mut self.settings.appearance;
        let before = look.clone();
        match intent {
            Intent::Choose { theme, scheme } => {
                if look.find(&theme).is_some() {
                    (look.theme, look.scheme) = (theme, scheme);
                    (self.look.preview, self.look.held, self.look.draft) = (None, None, None);
                }
            }
            Intent::Preview(what) => self.look.preview = what,
            Intent::Hold(what) => (self.look.preview, self.look.held) = (None, what),
            Intent::FromCover(on) => look.from_cover = on,
            Intent::Edit => {
                let mut theme = look.find(&look.theme).unwrap_or(original()).clone();
                if !theme.is_own() {
                    if look.own.len() >= MOST {
                        self.look = Live { notice: Some(Notice::Full), ..Live::default() };
                        self.use_theme();
                        return false;
                    }
                    // The editor changes one scheme. A copy with twenty others would be hard to understand.
                    let scheme = theme.scheme(&look.scheme).clone();
                    theme.id = look.free_id();
                    if !theme.credit.is_empty() {
                        theme.credit = format!("Made from {}. {}", theme.name, theme.credit);
                    }
                    theme.name = copy_name(&theme);
                    look.scheme = scheme.name.clone();
                    theme.schemes = vec![scheme];
                }
                let theme = Box::new(theme.tidy());
                self.look = Live { draft: Some(theme.clone()), begun: Some(theme), ..Live::default() };
            }
            Intent::Called(name) => {
                for theme in [&mut self.look.draft, &mut self.look.begun].into_iter().flatten() {
                    theme.name.clone_from(&name);
                }
            }
            Intent::Draft(theme) => {
                if self.look.draft.is_some() && !theme.schemes.is_empty() {
                    self.look.draft = Some(Box::new(theme.tidy()));
                }
            }
            Intent::Save => {
                let Some(theme) = self.look.draft.take() else { return false };
                look.theme = theme.id.clone();
                match look.own.iter().position(|t| t.id == theme.id) {
                    Some(at) => look.own[at] = *theme,
                    None => look.own.push(*theme),
                }
            }
            Intent::Discard => self.look.draft = None,
            Intent::Delete(id) => {
                look.own.retain(|t| t.id != id);
                if look.theme == id {
                    (look.theme, look.scheme) = (ORIGINAL.into(), String::new());
                }
                (self.look.draft, self.look.preview, self.look.held) = (None, None, None);
            }
            Intent::Import { .. } if look.own.len() >= MOST => {
                self.look = Live { notice: Some(Notice::Full), ..Live::default() };
            }
            Intent::Import { file, text } => {
                let found = import(&file, &text).map(|mut found| {
                    found.theme.id = look.free_id();
                    found
                });
                if let Ok(found) = &found {
                    look.own.push(found.theme.clone());
                    (look.theme, look.scheme) = (found.theme.id.clone(), String::new());
                }
                let notice = found.map_or_else(Notice::Failed, |found| Notice::Imported(Box::new(found)));
                self.look = Live { notice: Some(notice), ..Live::default() };
            }
            Intent::Exported(result) => self.look.notice = Some(result.map_or_else(Notice::Failed, Notice::Exported)),
            Intent::Picture(path) => {
                if let Some(draft) = &mut self.look.draft {
                    // Where the last one sat says nothing about this one.
                    (draft.style.picture, draft.style.picture_at) = (path, CENTER);
                    draft.style.backdrop = Backdrop::Picture;
                    if draft.style.clear < 0.05 {
                        draft.style.clear = 0.3;
                    }
                }
            }
        }
        self.settings.appearance.draft = self.look.draft.clone().filter(|_| self.look.unsaved());
        let saved = self.settings.appearance != before;
        self.use_theme();
        saved
    }
}

#[cfg(test)]
mod tests;
