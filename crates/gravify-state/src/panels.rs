//! Sidebars and right panel: which one is open, how wide, and how they share the window.
//! Behavior: `docs/spec/right-panel.md` and `docs/spec/global-shell.md` section 4.

use crate::library::SavedLibrary;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MIN_WINDOW: i32 = 800;
pub const MAIN_MIN: i32 = 416;
const MAIN_ROOMY: i32 = 1248;
const MAIN_GROW: i32 = 800;
const GAP: i32 = 8;
/// The bar that opens the right panel, without the room next to it.
const PEEK: i32 = 32;
pub const LEFT_COLLAPSED: i32 = 72;
pub const SIDE_MIN: i32 = 280;
pub const SIDE_MAX: i32 = 420;
pub const LEFT_EXPANDED_MIN: i32 = 584;
const MAX_WINDOW: i32 = 1 << 16;
const UNBOUNDED: i32 = i32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeftState {
    #[default]
    Default,
    Collapsed,
    Expanded,
}

impl LeftState {
    fn limits(self) -> (i32, i32) {
        match self {
            Self::Collapsed => (LEFT_COLLAPSED, LEFT_COLLAPSED),
            Self::Default => (SIDE_MIN, SIDE_MAX),
            Self::Expanded => (LEFT_EXPANDED_MIN, UNBOUNDED),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RightPanel {
    NowPlaying,
    FriendActivity,
    Queue,
    Jam,
    Devices,
    Puffin,
    EditTransition,
    AssistedCuration,
}

/// What just started playing, as far as the panels care.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayingKind {
    #[default]
    Audio,
    Video,
    Ad,
}

/// The open right panel and where closing it leads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RightPanelState {
    open: Option<RightPanel>,
    /// `Some(None)`: the overlays were opened from a closed panel. `None`: unknown, after a restart.
    origin: Option<Option<RightPanel>>,
    before_ad: Option<Option<RightPanel>>,
    ad_playing: bool,
}

impl RightPanelState {
    pub fn restored(open: Option<RightPanel>) -> Self {
        Self { open, ..Self::default() }
    }

    pub fn open(&self) -> Option<RightPanel> {
        self.open
    }

    /// Whether this panel is open, or comes back after the advertisement.
    pub fn keeps(&self, panel: RightPanel) -> bool {
        self.open == Some(panel) || self.before_ad == Some(Some(panel))
    }

    fn go(&mut self, to: Option<RightPanel>) {
        let from = self.open;
        if from == to {
            return;
        }
        let is_base = |p: Option<RightPanel>| matches!(p, None | Some(RightPanel::NowPlaying));
        if is_base(to) {
            self.origin = None;
        } else if is_base(from) {
            self.origin = Some(from);
        }
        if from == Some(RightPanel::NowPlaying) {
            self.before_ad = None;
        }
        self.open = to;
    }

    /// The button of a panel was used. `same_subject` is false when Edit transition or Assisted curation is asked for
    /// another row or playlist than the one it shows.
    pub fn button(&mut self, panel: RightPanel, same_subject: bool) {
        if self.open == Some(panel) {
            if same_subject {
                self.close();
            }
        } else if !self.is_locked() {
            self.go(Some(panel));
        }
    }

    pub fn close(&mut self) {
        match self.open {
            None => {}
            Some(RightPanel::NowPlaying) => {
                if !self.is_locked() {
                    self.go(None);
                }
            }
            Some(_) => {
                let to = if self.origin == Some(None) { None } else { Some(RightPanel::NowPlaying) };
                self.go(to);
            }
        }
    }

    /// Now Playing View stays open while an advertisement plays.
    pub fn is_locked(&self) -> bool {
        self.ad_playing && self.open == Some(RightPanel::NowPlaying)
    }

    pub fn item_changed(&mut self, kind: PlayingKind, has_context: bool) {
        use RightPanel::*;
        self.ad_playing = kind == PlayingKind::Ad;
        if self.open == Some(NowPlaying) {
            if kind != PlayingKind::Ad {
                if let Some(before) = self.before_ad {
                    self.go(before);
                } else if !has_context {
                    self.go(None);
                }
            }
            return;
        }
        match kind {
            PlayingKind::Video if self.open != Some(EditTransition) => self.go(Some(NowPlaying)),
            PlayingKind::Ad => {
                let before = self.open;
                self.go(Some(NowPlaying));
                if matches!(before, None | Some(FriendActivity | Devices | EditTransition | Jam)) {
                    self.before_ad = Some(before);
                }
            }
            _ => {}
        }
    }

    pub fn context_changed(&mut self, has_context: bool, open_automatically: bool) {
        if self.open.is_none() && has_context && open_automatically {
            self.go(Some(RightPanel::NowPlaying));
        }
    }

    pub fn play_pressed(&mut self, kind: PlayingKind) {
        if kind == PlayingKind::Video && self.open != Some(RightPanel::EditTransition) {
            self.go(Some(RightPanel::NowPlaying));
        }
    }
}

/// What is written to disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedPanels {
    pub remaining: bool,
    pub shuffle_menu_count: u8,
    pub jam_dismissed: [bool; 2],
    pub library: Arc<SavedLibrary>,
    pub left: LeftState,
    pub left_default: Option<i32>,
    pub left_expanded: Option<i32>,
    pub right: Option<RightPanel>,
    pub right_width: Option<i32>,
}

impl Default for SavedPanels {
    fn default() -> Self {
        Self {
            remaining: false,
            shuffle_menu_count: 0,
            jam_dismissed: [false; 2],
            library: Default::default(),
            left: LeftState::Default,
            left_default: None,
            left_expanded: None,
            right: None,
            right_width: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Screen {
    scale_percent: u32,
    width: i32,
    height: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    window: i32,
    screen: Screen,
    left: LeftState,
    left_width: i32,
    left_default: i32,
    left_expanded: i32,
    left_remembered: Option<LeftState>,
    right: Option<RightPanel>,
    right_width: i32,
    right_remembered: Option<RightPanel>,
}

/// The widths of the sidebars before a narrower window took something from them, and the window they belong to.
#[derive(Clone, Copy, Debug)]
struct Chosen {
    window: i32,
    screen: Screen,
    left_default: i32,
    left_expanded: i32,
    right_width: i32,
}

#[derive(Clone, Debug)]
pub struct Panels {
    pub remaining: bool,
    pub shuffle_menu_count: u8,
    pub jam_dismissed: [bool; 2],
    pub library: Arc<SavedLibrary>,
    pub library_fullscreen: bool,
    pub right_panel: RightPanelState,
    window: i32,
    screen: Screen,
    left: LeftState,
    left_default: i32,
    left_expanded: i32,
    right_width: i32,
    left_remembered: Option<LeftState>,
    right_remembered: Option<RightPanel>,
    /// False on this account: `enableFullscreenLibrary` replaces the expanded library.
    pub may_expand: bool,
    pub may_grow: bool,
    /// The room between the panels, which the theme decides.
    gap: i32,
    /// The closed right panel leaves a strip that opens it.
    strip: bool,
    last: Option<Snapshot>,
    chosen: Option<Chosen>,
}

impl Panels {
    pub fn new(window: i32, saved: &SavedPanels) -> Self {
        let window = window.clamp(MIN_WINDOW, MAX_WINDOW);
        let share = |part: f64| (f64::from(window) * part).round() as i32;
        let mut panels = Self {
            remaining: saved.remaining,
            shuffle_menu_count: saved.shuffle_menu_count.min(3),
            jam_dismissed: saved.jam_dismissed,
            library: saved.library.clone(),
            library_fullscreen: false,
            right_panel: RightPanelState::restored(saved.right),
            window,
            screen: Screen { scale_percent: 100, width: 0, height: 0 },
            left: saved.left,
            left_default: saved.left_default.unwrap_or(share(0.23)).clamp(SIDE_MIN, SIDE_MAX),
            left_expanded: saved.left_expanded.unwrap_or(share(0.55)).clamp(LEFT_EXPANDED_MIN, MAX_WINDOW),
            right_width: saved.right_width.unwrap_or(share(0.23)).clamp(SIDE_MIN, SIDE_MAX),
            left_remembered: None,
            right_remembered: None,
            may_expand: false,
            may_grow: true,
            gap: GAP,
            strip: true,
            last: None,
            chosen: None,
        };
        if panels.left == LeftState::Expanded && !panels.can_expand() {
            panels.left = LeftState::Default;
        }
        let (chosen, missing) = (panels.chosen(), MAIN_MIN - panels.page_width());
        panels.settle();
        if missing > 0 {
            // A window that is maximized begins with its other width.
            panels.chosen = Some(Chosen { window: chosen.window + missing, ..chosen });
        }
        panels
    }

    /// Widths that only a narrow window asks for are not what the user chose.
    pub fn save(&self) -> SavedPanels {
        let chosen = self.chosen();
        SavedPanels {
            remaining: self.remaining,
            shuffle_menu_count: self.shuffle_menu_count,
            jam_dismissed: self.jam_dismissed,
            library: self.library.clone(),
            left: self.left,
            left_default: Some(chosen.left_default),
            left_expanded: Some(chosen.left_expanded),
            // An older version would not know this one, and after a start the Jam may be over.
            right: self.right_panel.open().filter(|p| *p != RightPanel::Jam),
            right_width: Some(chosen.right_width),
        }
    }

    fn chosen(&self) -> Chosen {
        self.chosen.unwrap_or(Chosen {
            window: self.window,
            screen: self.screen,
            left_default: self.left_default,
            left_expanded: self.left_expanded,
            right_width: self.right_width,
        })
    }

    pub fn gap(&self) -> i32 {
        self.gap
    }

    pub fn set_gap(&mut self, gap: i32) {
        if self.gap != gap {
            self.gap = gap;
            self.last = None;
            self.settle();
        }
    }

    pub fn strip(&self) -> bool {
        self.strip
    }

    /// The page gets or gives the room, as if the window had another width. So what the library had to give comes back.
    pub fn set_strip(&mut self, strip: bool) {
        let (before, mut chosen, narrow) = (self.beside(), self.chosen(), self.chosen.is_some());
        self.strip = strip;
        let more = self.beside() - before;
        if more == 0 {
            return;
        }
        chosen.window += more;
        (self.left_default, self.left_expanded) = (chosen.left_default, chosen.left_expanded);
        self.right_width = chosen.right_width;
        self.last = None;
        self.settle();
        let gave = (self.left_default, self.left_expanded, self.right_width)
            != (chosen.left_default, chosen.left_expanded, chosen.right_width);
        // Where nothing had to give, the next size of the window takes nothing either.
        self.chosen = (self.window < chosen.window && (narrow || gave)).then_some(chosen);
    }

    /// What the closed right panel takes from the page, with the gap before it.
    pub fn closed_width(&self) -> i32 {
        if self.strip {
            PEEK + self.gap
        } else {
            0
        }
    }

    /// The same for the right panel as it is now.
    fn beside(&self) -> i32 {
        if self.right_panel.open().is_some() {
            self.right_width + self.gap
        } else {
            self.closed_width()
        }
    }

    /// The room left and right of everything, and next to the library.
    fn chrome(&self) -> i32 {
        3 * self.gap
    }

    pub fn window(&self) -> i32 {
        self.window
    }

    pub fn left_state(&self) -> LeftState {
        self.left
    }

    pub fn left_width(&self) -> i32 {
        if self.library_fullscreen {
            return self.window - 2 * self.gap - self.beside();
        }
        self.sidebar_width()
    }

    fn sidebar_width(&self) -> i32 {
        match self.left {
            LeftState::Collapsed => LEFT_COLLAPSED,
            LeftState::Default => self.left_default,
            LeftState::Expanded => self.left_expanded,
        }
    }

    pub fn right_width(&self) -> i32 {
        self.right_width
    }

    pub fn main_width(&self) -> i32 {
        if self.library_fullscreen {
            0
        } else {
            self.page_width()
        }
    }

    fn page_width(&self) -> i32 {
        self.window - self.sidebar_width() - self.chrome() - self.beside()
    }

    pub fn can_expand(&self) -> bool {
        self.may_expand && self.window >= LEFT_EXPANDED_MIN + self.chrome() + MAIN_MIN
    }

    /// The window also becomes narrow without the user, for a moment: when a monitor sleeps, when a game changes the
    /// screen, or on its way from the taskbar. So what the sidebars give is always counted from what they had, on any
    /// screen, and they get it back with the room. Only a window that is wider than that lets them grow.
    pub fn set_window(&mut self, width: i32, scale_percent: u32, screen: (i32, i32)) {
        let width = width.clamp(MIN_WINDOW, MAX_WINDOW);
        let chosen = self.chosen();
        (self.left_default, self.left_expanded) = (chosen.left_default, chosen.left_expanded);
        self.right_width = chosen.right_width;
        (self.window, self.screen) = (chosen.window, chosen.screen);
        let before = self.snapshot();
        self.window = width;
        self.screen = Screen { scale_percent, width: screen.0, height: screen.1 };
        // Also when it is back at the old width: a sidebar that made room comes back then.
        let now = self.snapshot();
        self.coordinate(Some(&before), &now);
        self.last = Some(now);
        self.settle();
        self.chosen = (width < chosen.window).then_some(chosen);
    }

    pub fn set_left_state(&mut self, state: LeftState) {
        self.library_fullscreen = false;
        if state != LeftState::Expanded || self.can_expand() {
            self.left = state;
            self.settle();
        }
    }

    /// Runs `change` on the right panel and lets the widths follow.
    pub fn with_right(&mut self, change: impl FnOnce(&mut RightPanelState)) {
        change(&mut self.right_panel);
        self.settle();
    }

    fn left_ranges(&self) -> Vec<(i32, i32)> {
        let room = self.window - MAIN_MIN - self.chrome() - self.closed_width();
        let mut states = vec![LeftState::Collapsed, LeftState::Default];
        if self.can_expand() {
            states.push(LeftState::Expanded);
        }
        states.into_iter().map(LeftState::limits).map(|(lo, hi)| (lo, hi.min(room))).collect()
    }

    pub fn right_range(&self) -> (i32, i32) {
        let room = (self.window - self.left.limits().0 - MAIN_MIN - 4 * self.gap).max(0);
        (SIDE_MIN, room.clamp(SIDE_MIN, SIDE_MAX))
    }

    fn set_left_width(&mut self, width: i32) {
        self.chosen = None;
        if width < SIDE_MIN {
            self.left = LeftState::Collapsed;
        } else if width <= SIDE_MAX {
            self.left = LeftState::Default;
            self.left_default = width;
        } else if width >= LEFT_EXPANDED_MIN {
            self.left = LeftState::Expanded;
            self.left_expanded = width;
        }
        self.settle();
    }

    /// The left edge is dragged to `width`. Between two ranges it snaps to the nearer end.
    pub fn drag_left(&mut self, width: i32) {
        if self.library_fullscreen {
            return;
        }
        let nearest = self
            .left_ranges()
            .into_iter()
            .map(|(lo, hi)| width.clamp(lo, hi.max(lo)))
            .min_by_key(|w| w.abs_diff(width));
        if let Some(w) = nearest {
            self.set_left_width(w);
        }
    }

    pub fn drag_right(&mut self, width: i32) {
        let (lo, hi) = self.right_range();
        self.chosen = None;
        self.right_width = width.clamp(lo, hi);
        self.settle();
    }

    /// Double click on the resize bar: from the end of one range to the start of the next, or back.
    pub fn double_click_left(&mut self) {
        let ranges = self.left_ranges();
        let width = self.left_width();
        let up = ranges.windows(2).find(|w| w[0].1 == width).map(|w| w[1].0);
        let down = ranges.windows(2).find(|w| w[1].0 == width).map(|w| w[0].1);
        if let Some(to) = up.or(down) {
            self.set_left_width(to);
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            window: self.window,
            screen: self.screen,
            left: self.left,
            left_width: self.sidebar_width(),
            left_default: self.left_default,
            left_expanded: self.left_expanded,
            left_remembered: self.left_remembered,
            right: self.right_panel.open(),
            right_width: self.right_width,
            right_remembered: self.right_remembered,
        }
    }

    fn settle(&mut self) {
        // Every step is followed by another one until nothing changes. The bound only guards against a cycle.
        for _ in 0..32 {
            let now = self.snapshot();
            if self.last.as_ref() == Some(&now) {
                return;
            }
            self.coordinate(self.last.clone().as_ref(), &now);
            self.last = Some(now);
        }
    }

    fn coordinate(&mut self, last: Option<&Snapshot>, now: &Snapshot) {
        let main = self.page_width();
        let (left_min, left_max) = now.left.limits();
        let window_delta = last.map_or(0, |l| now.window - l.window);
        let left_grew = last.is_some_and(|l| now.left_width > l.left_width);
        let right_grew = last.is_some_and(|l| now.right_width > l.right_width);
        let entered = |state| now.left == state && last.map(|l| l.left) != Some(state);

        let shrink = (-window_delta).max(0);
        let mut pressure = if main > MAIN_ROOMY {
            (shrink - (main - MAIN_ROOMY)).max(0)
        } else if main < MAIN_MIN {
            MAIN_MIN - main
        } else {
            shrink.min(MAIN_ROOMY - main)
        };
        let mut left_slack = if !left_grew || entered(now.left) && now.left != LeftState::Collapsed {
            now.left_width - left_min
        } else {
            0
        };
        let mut right_slack = if right_grew { 0 } else { now.right_width - SIDE_MIN };
        let (mut left, mut right) = (now.left_width, now.right_width);

        let mut left_state = now.left;
        let mut left_remembered = now.left_remembered;
        let mut right_remembered = now.right_remembered;
        let mut right_panel = now.right;

        if main < MAIN_MIN && pressure > left_slack + right_slack {
            if now.right.is_some() && (left_grew || shrink > 0 && now.left == LeftState::Collapsed) {
                right_panel = None;
                right_remembered = now.right;
                pressure -= right;
                right_slack = 0;
            } else {
                if now.left == LeftState::Expanded && main + left - SIDE_MIN > MAIN_MIN {
                    left_state = LeftState::Default;
                    pressure -= left - now.left_default;
                    left_slack = now.left_default - SIDE_MIN;
                } else {
                    left_state = LeftState::Collapsed;
                    pressure -= left - LEFT_COLLAPSED;
                    left_slack = 0;
                }
                left_remembered = Some(now.left);
            }
        } else if now.right.is_none() && now.right_remembered.is_some() && main - right - self.gap >= MAIN_MIN {
            right_panel = now.right_remembered;
            right_remembered = None;
        } else if now.left == LeftState::Default
            && now.left_remembered == Some(LeftState::Expanded)
            && main - (now.left_expanded - left) >= MAIN_MIN
        {
            left_state = LeftState::Expanded;
            left_remembered = None;
        } else if now.left == LeftState::Collapsed
            && now.left_remembered == Some(LeftState::Default)
            && main - (now.left_default - left) >= MAIN_MIN
        {
            left_state = LeftState::Default;
            left_remembered = None;
        } else if window_delta > 0 && last.is_some_and(|l| l.screen == now.screen) && main >= MAIN_GROW && self.may_grow
        {
            for _ in 0..window_delta {
                if left < right && left < left_max {
                    left += 1;
                } else if right < SIDE_MAX {
                    right += 1;
                } else {
                    break;
                }
            }
        }

        // The user chose something else than what was remembered.
        if let Some(l) = last {
            if now.left != l.left && now.left_remembered.is_some() && now.left_remembered == l.left_remembered {
                left_remembered = None;
            }
            if now.right != l.right && now.right_remembered.is_some() && now.right_remembered == l.right_remembered {
                right_remembered = None;
            }
        }

        if pressure > 0 && pressure <= left_slack + right_slack {
            for _ in 0..pressure {
                if left > right && left > left_min && left_slack > 0 {
                    left -= 1;
                    left_slack -= 1;
                } else if right > SIDE_MIN && right_slack > 0 {
                    right -= 1;
                    right_slack -= 1;
                } else {
                    break;
                }
            }
        }

        if left != now.left_width {
            match now.left {
                LeftState::Collapsed => {}
                LeftState::Default => self.left_default = left,
                LeftState::Expanded => self.left_expanded = left,
            }
        }
        self.left = left_state;
        self.right_width = right;
        self.left_remembered = left_remembered;
        self.right_remembered = right_remembered;
        if right_panel != now.right {
            match right_panel {
                Some(panel) => self.right_panel.button(panel, true),
                None => self.right_panel.close(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RightPanel::*;
    use super::*;

    const SCREEN: (i32, i32) = (2560, 1400);

    fn panels(window: i32, right: Option<RightPanel>) -> Panels {
        let mut p = Panels::new(
            window,
            &SavedPanels { left_default: Some(300), right, right_width: Some(300), ..Default::default() },
        );
        p.set_window(window, 100, SCREEN);
        p
    }

    #[test]
    fn closing_an_overlay_leads_back_to_where_the_chain_began() {
        let mut r = RightPanelState::default();
        r.button(Queue, true);
        r.button(Devices, true);
        r.close();
        assert_eq!(r.open(), None);

        r.button(NowPlaying, true);
        r.button(Queue, true);
        r.button(Devices, true);
        r.button(Devices, true);
        assert_eq!(r.open(), Some(NowPlaying));
        r.button(NowPlaying, true);
        assert_eq!(r.open(), None);
    }

    #[test]
    fn an_overlay_restored_at_start_closes_to_now_playing() {
        let mut r = RightPanelState::restored(Some(Queue));
        r.close();
        assert_eq!(r.open(), Some(NowPlaying));
    }

    #[test]
    fn another_transition_row_keeps_the_editor_open() {
        let mut r = RightPanelState::default();
        r.button(EditTransition, false);
        r.button(EditTransition, false);
        assert_eq!(r.open(), Some(EditTransition));
        r.button(EditTransition, true);
        assert_eq!(r.open(), None);
    }

    #[test]
    fn a_video_opens_now_playing_except_over_the_transition_editor() {
        for before in [None, Some(Queue), Some(FriendActivity)] {
            let mut r = RightPanelState::restored(before);
            r.item_changed(PlayingKind::Video, true);
            assert_eq!(r.open(), Some(NowPlaying));
        }
        let mut r = RightPanelState::restored(Some(EditTransition));
        r.item_changed(PlayingKind::Video, true);
        assert_eq!(r.open(), Some(EditTransition));
    }

    #[test]
    fn an_ad_holds_now_playing_and_gives_the_panel_back() {
        let mut r = RightPanelState::restored(Some(FriendActivity));
        r.item_changed(PlayingKind::Ad, true);
        r.close();
        r.button(Queue, true);
        assert_eq!(r.open(), Some(NowPlaying));
        r.item_changed(PlayingKind::Audio, true);
        assert_eq!(r.open(), Some(FriendActivity));

        let mut r = RightPanelState::restored(Some(EditTransition));
        r.item_changed(PlayingKind::Ad, true);
        assert!(r.open() == Some(NowPlaying) && r.keeps(EditTransition), "a draft must not be thrown away");
        r.item_changed(PlayingKind::Video, true);
        assert_eq!(r.open(), Some(EditTransition));
        r.play_pressed(PlayingKind::Video);
        assert_eq!(r.open(), Some(EditTransition));
        r.close();
        assert!(!r.keeps(EditTransition));
    }

    #[test]
    fn now_playing_closes_without_a_context_and_opens_only_when_asked_to() {
        let mut r = RightPanelState::restored(Some(NowPlaying));
        r.item_changed(PlayingKind::Audio, false);
        assert_eq!(r.open(), None);
        r.context_changed(true, false);
        assert_eq!(r.open(), None);
        r.context_changed(true, true);
        assert_eq!(r.open(), Some(NowPlaying));
    }

    #[test]
    fn dragging_the_left_edge_snaps_over_the_gap() {
        let mut p = panels(1600, None);
        p.drag_left(150);
        assert_eq!((p.left_state(), p.left_width()), (LeftState::Collapsed, 72));
        p.drag_left(200);
        assert_eq!((p.left_state(), p.left_width()), (LeftState::Default, 280));
        p.drag_left(900);
        assert_eq!(p.left_width(), 420);
        p.may_expand = true;
        p.drag_left(700);
        assert_eq!((p.left_state(), p.left_width()), (LeftState::Expanded, 700));
    }

    #[test]
    fn double_click_jumps_between_the_ranges() {
        let mut p = panels(1600, None);
        p.drag_left(280);
        p.double_click_left();
        assert_eq!(p.left_width(), 72);
        p.double_click_left();
        assert_eq!(p.left_width(), 280);
        p.drag_left(350);
        p.double_click_left();
        assert_eq!(p.left_width(), 350);
    }

    #[test]
    fn a_shrinking_window_takes_the_slack_first_and_then_steps_down() {
        let mut p = panels(1048, Some(Queue));
        assert_eq!(p.main_width(), 416);
        p.set_window(1010, 100, SCREEN);
        assert_eq!((p.left_width(), p.right_width(), p.main_width()), (281, 281, 416));
        // Two pixels of slack are not enough: the library folds up, and comes back with the room.
        p.set_window(1000, 100, SCREEN);
        assert_eq!(p.left_state(), LeftState::Collapsed);
        assert!(p.main_width() >= MAIN_MIN);
        p.set_window(1048, 100, SCREEN);
        assert_eq!(p.left_state(), LeftState::Default);
        assert_eq!(p.right_panel.open(), Some(Queue));
    }

    #[test]
    fn opening_the_library_in_a_narrow_window_closes_the_right_panel_until_there_is_room() {
        let mut p = panels(900, Some(NowPlaying));
        p.set_left_state(LeftState::Collapsed);
        assert_eq!(p.right_panel.open(), Some(NowPlaying));
        p.set_left_state(LeftState::Default);
        assert_eq!((p.left_state(), p.right_panel.open()), (LeftState::Default, None));
        assert!(p.main_width() >= MAIN_MIN);
        // The rule counts the strip at the right edge, which would go away, as taken. So 1048 is not enough.
        p.set_window(1087, 100, SCREEN);
        assert_eq!(p.right_panel.open(), None);
        p.set_window(1088, 100, SCREEN);
        assert_eq!(p.right_panel.open(), Some(NowPlaying));
    }

    #[test]
    fn both_fit_next_to_each_other_in_the_smallest_window() {
        let mut p = panels(1048, Some(Queue));
        p.set_left_state(LeftState::Collapsed);
        p.set_window(MIN_WINDOW, 100, SCREEN);
        assert_eq!((p.right_panel.open(), p.right_width(), p.main_width()), (Some(Queue), 280, 416));
    }

    #[test]
    fn a_choice_of_the_user_is_not_undone_when_the_window_grows() {
        let mut p = panels(1048, Some(Queue));
        p.set_window(960, 100, SCREEN);
        assert_eq!(p.left_state(), LeftState::Collapsed);
        p.with_right(RightPanelState::close);
        p.set_left_state(LeftState::Default);
        p.set_left_state(LeftState::Collapsed);
        p.set_window(1400, 100, SCREEN);
        assert_eq!(p.left_state(), LeftState::Collapsed);
    }

    #[test]
    fn growth_goes_to_both_sidebars_but_not_when_the_monitor_changed() {
        let mut p = panels(1500, Some(Queue));
        p.set_window(1540, 100, SCREEN);
        assert_eq!((p.left_width(), p.right_width()), (320, 320));
        p.set_window(1600, 150, (3840, 2100));
        assert_eq!((p.left_width(), p.right_width()), (320, 320));
    }

    #[test]
    fn a_window_that_is_small_for_a_moment_leaves_the_sidebars_as_they_were() {
        // A monitor that sleeps, a game with another resolution, and the way from the taskbar over the normal size.
        for (narrow, screen) in [(1024, (1024, 728)), (1280, (1280, 680)), (1600, SCREEN), (MIN_WINDOW, SCREEN)] {
            for right in [Some(NowPlaying), None] {
                let mut p = panels(2560, right);
                p.drag_left(390);
                p.drag_right(350);
                let before = p.save();
                p.set_window(narrow, 100, screen);
                assert!(p.main_width() >= MAIN_MIN);
                p.set_window(narrow + 60, 100, screen);
                let saved = p.save();
                assert_eq!((saved.left_default, saved.right_width), (Some(390), Some(350)), "closed meanwhile");
                p.set_window(2560, 100, SCREEN);
                assert_eq!(p.save(), before);
                assert_eq!((p.left_width(), p.right_width()), (390, 350), "after {narrow}");
            }
        }
    }

    #[test]
    fn a_width_chosen_in_a_narrow_window_counts_from_then_on() {
        let mut p = panels(2560, Some(Queue));
        p.drag_right(400);
        p.set_window(1300, 100, SCREEN);
        p.drag_right(310);
        p.set_window(1200, 100, SCREEN);
        p.set_window(1300, 100, SCREEN);
        assert_eq!(p.right_width(), 310);
    }

    #[test]
    fn a_start_in_a_window_that_is_maximized_a_moment_later_keeps_the_widths() {
        let saved = SavedPanels {
            left_default: Some(400),
            right: Some(NowPlaying),
            right_width: Some(410),
            ..Default::default()
        };
        let mut p = Panels::new(900, &saved);
        p.set_window(900, 100, SCREEN);
        assert_eq!((p.save().left_default, p.save().right_width), (Some(400), Some(410)));
        p.set_window(2560, 100, (3840, 2100));
        assert_eq!((p.left_width(), p.right_width(), p.right_panel.open()), (400, 410, Some(NowPlaying)));
    }

    #[test]
    fn widths_always_settle_and_leave_room_for_the_page() {
        for right in [None, Some(NowPlaying)] {
            let mut p = panels(2560, right);
            for w in (800..=2560).rev().step_by(7).chain((800..=2560).step_by(13)) {
                p.set_window(w, 100, SCREEN);
                assert!(p.main_width() >= MAIN_MIN, "main {} at {w}", p.main_width());
                assert!((LEFT_COLLAPSED..=SIDE_MAX).contains(&p.left_width()));
                assert!((SIDE_MIN..=SIDE_MAX).contains(&p.right_width()));
            }
        }
    }

    #[test]
    fn without_the_strip_the_page_gets_its_room_and_the_widths_stay() {
        for right in [None, Some(NowPlaying)] {
            let mut p = panels(1440, right);
            let (page, before) = (p.main_width(), p.save());
            p.set_strip(false);
            assert_eq!(p.main_width(), page + if right.is_none() { 40 } else { 0 });
            assert_eq!(p.save(), before);
            p.with_right(|r| r.button(NowPlaying, true));
            p.with_right(|r| r.button(NowPlaying, true));
            assert_eq!(p.save(), before);
            p.library_fullscreen = true;
            assert_eq!(p.left_width(), if right.is_none() { 1440 - 16 } else { 1440 - 24 - 300 });
            p.library_fullscreen = false;
            p.set_strip(true);
            assert_eq!((p.main_width(), p.save()), (page, before));
        }
    }

    /// Windows tells the size of the window again and again, also when it is the old one.
    #[test]
    fn a_look_at_the_strip_moves_nothing_at_the_next_size_of_the_window() {
        for w in (800..2200).step_by(7) {
            for to in [200, 280, 360, SIDE_MAX] {
                let mut p = panels(w, None);
                p.drag_left(to);
                let before = (p.left_width(), p.main_width());
                p.set_strip(false);
                p.set_strip(true);
                p.set_window(w, 100, SCREEN);
                assert_eq!((p.left_width(), p.main_width()), before, "{to} at {w}");
            }
        }
    }

    /// The start knows nothing of the strip until the settings are read.
    #[test]
    fn without_the_strip_a_library_as_wide_as_it_can_be_stays_so_after_a_restart() {
        for w in (800..2000).step_by(37) {
            let mut p = panels(w, None);
            p.set_strip(false);
            for to in [360, SIDE_MAX] {
                p.drag_left(to);
                let widths = (p.left_width(), p.main_width());
                let mut again = Panels::new(w, &p.save());
                again.set_strip(false);
                assert_eq!(((again.left_width(), again.main_width()), again.save()), (widths, p.save()), "at {w}");
                again.set_strip(true);
                assert_eq!(again.save(), p.save(), "at {w}");
                again.set_strip(false);
                assert_eq!((again.left_width(), again.main_width()), widths, "at {w}, after a look at the strip");
            }
        }
    }

    #[test]
    fn without_the_strip_the_widths_settle_too() {
        for right in [None, Some(NowPlaying)] {
            let mut p = panels(2560, right);
            p.set_strip(false);
            for w in (800..=2560).rev().step_by(7).chain((800..=2560).step_by(13)) {
                p.set_window(w, 100, SCREEN);
                assert!(p.main_width() >= MAIN_MIN, "main {} at {w}", p.main_width());
                let open = p.right_panel.open();
                p.settle();
                assert_eq!((p.right_panel.open(), p.last.clone()), (open, Some(p.snapshot())), "at {w}");
            }
            assert_eq!(p.right_panel.open(), right);
        }
    }

    #[test]
    fn drag_left_and_huge_saved_widths_do_not_panic() {
        let mut p = panels(1600, None);
        p.drag_left(i32::MIN);
        assert_eq!(p.left_state(), LeftState::Collapsed);
        p.drag_left(i32::MAX);
        assert_eq!(p.left_width(), SIDE_MAX);

        let mut wide = Panels::new(
            1200,
            &SavedPanels { left: LeftState::Expanded, left_expanded: Some(i32::MAX), ..Default::default() },
        );
        wide.may_expand = true;
        wide.set_left_state(LeftState::Expanded);
        assert!(wide.main_width() >= MAIN_MIN);
    }

    #[test]
    fn settle_converges_when_closed_right_panel_shares_shrink() {
        let p = Panels::new(
            MIN_WINDOW,
            &SavedPanels { left_default: Some(SIDE_MAX), right_width: Some(SIDE_MAX), ..Default::default() },
        );
        assert!(p.main_width() >= MAIN_MIN);
        assert_eq!(p.last, Some(p.snapshot()));
    }
}
