//! What every drawing function gets: the state to read, a list for what the user did, and the pictures.

use crate::autoscroll::Autoscroll;
use crate::menus::{self, Subject};
use crate::pictures::Pictures;
use crate::selection::Selection;
use crate::theme::Text;
use crate::widgets;
use gravify_model::Uri;
use gravify_state::{Action, App, Location};
use rust_glass::{Color, Context, Id, Rect, Response, Ui, Vec2};
use std::rc::Rc;

/// Where an element is, for the lab: it clicks elements by name and compares places with the official client.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// The same name as the `data-testid` of the official client where it has one.
    pub name: String,
    pub rect: Rect,
    /// The part that is not cut off.
    pub visible: Rect,
    /// Only retained while the lab is collecting marks. Never serialized by the UI.
    pub label: Option<(String, f32, Color)>,
}

/// State of the interface alone. It does not survive a restart, and nobody else needs it.
#[derive(Default)]
pub struct Local {
    /// Requires both edit capability and mixed-playlist creation support.
    pub can_create_mixed_playlist: bool,
    /// Height kept free above Home for the promotion the official client shows there. Only the lab sets it.
    pub home_slot: f32,
    /// Upper edge of the player bar while it is drawn. Its tooltips stand above that and cover nothing in it.
    pub(crate) tips_over: Option<f32>,
    /// Seconds since 1970. Only the lab fixes them.
    pub clock: Option<i64>,
    /// Seconds the clock on the wall is ahead of Greenwich.
    pub utc_offset: i64,
    pub extensions: crate::extensions::Extensions,
    pub(crate) look: crate::theme::Engine,
    pub(crate) key_tempo: crate::key_tempo::State,
    pub(crate) stage: crate::extensions::stage::State,
    pub(crate) translation: crate::pages::translation::Draft,
    pub(crate) overlay: crate::dialogs::Overlay,
    pub(crate) cover: crate::dialogs::cover::Local,
    pub(crate) signs: widgets::Signs,
    pub(crate) cues: widgets::Cues,
    pub(crate) groove: widgets::Groove,
    pub(crate) sheet: crate::dialogs::Sheet,
    pub(crate) panel: crate::panel::Overlay,
    pub(crate) edit_transition: crate::panel::edit_transition::Draft,
    pub(crate) feed_filter: gravify_state::feeds::Filter,
    pub(crate) feed_visible: usize,
    /// Heights of the rows of cards on the pages seen last.
    pub(crate) grids: crate::widgets::Grids,
    /// Entries of the listening history that show what is below them, or are closing.
    pub(crate) recents_open: Vec<(usize, Uri, bool)>,
    pub(crate) settings: crate::pages::settings::Local,
    pub(crate) themes: crate::pages::themes::Local,
    pub(crate) music: crate::pages::music::Local,
    pub(crate) home: crate::pages::home::Local,
    pub(crate) watch_feed: Option<(crate::viewer::Viewer, crate::watch_feed::Feed)>,
    pub video: crate::panel::Video,
    /// The card that shows its preview in this frame.
    pub feed_preview: Option<gravify_model::Uri>,
    pub miniplayer: gravify_state::miniplayer::Miniplayer,
    pub cinema: crate::fullscreen::Cinema,
    /// How loud our own player is, 0 to 1. The host sets it before every frame while [`crate::Interface::listens`].
    pub loudness: Option<f32>,
    /// What our own player plays now, with its beat. The host sets it before every frame if
    /// [`crate::Interface::nods_to`] asks for it.
    pub beat: Option<gravify_beat::Heard>,
    pub(crate) air: crate::singing::place::Air,
    pub shell: crate::shell::Shell,
    pub(crate) queue: crate::panel::queue::Local,
    pub(crate) jam: crate::jam::Local,
    pub autoscroll: Autoscroll<Id>,
    /// The one of the miniplayer, while its window is not being drawn.
    pub(crate) mini_autoscroll: Autoscroll<Id>,
    /// The open context menu.
    pub menu: Option<widgets::Open>,
    pub(crate) menu_path: crate::menus::Navigation,
    pub(crate) menu_waits: Option<crate::menus::Waits>,
    /// Selected rows of the list with this context.
    pub selection: Option<(Uri, Selection)>,
    pub(crate) page: Option<Location>,
    pub(crate) turn: crate::pages::Turn,
    pub flight: crate::flight::Flight,
    pub(crate) rest: Rest,
    /// Available dimensions of the monitor showing the main window, in logical pixels.
    pub screen: (i32, i32),
    /// Where the page has to be scrolled to before it is drawn next.
    pub(crate) scroll_to: Option<f32>,
    /// Where the page glides to because of a key.
    pub(crate) pull_to: Option<f32>,
    /// How far a key moves the page.
    pub(crate) scroll_by: Option<f32>,
}

impl Local {
    pub(crate) fn unix_time(&self) -> i64 {
        self.clock.unwrap_or_else(|| {
            std::time::UNIX_EPOCH.elapsed().map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        })
    }

    /// Days since 1970 on the calendar on the wall.
    pub(crate) fn today(&self) -> i64 {
        self.unix_time().saturating_add(self.utc_offset).div_euclid(86_400)
    }
}

/// How the page was laid out in this frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Scroll {
    pub top: f32,
    pub content: f32,
    pub view: f32,
}

/// What the pointer rests on. Its page is fetched before the click.
#[derive(Default)]
pub(crate) struct Rest {
    over: Option<(Uri, bool)>,
    since: Option<(Uri, f64)>,
}

impl Rest {
    /// After every frame. A pointer that only passes by asks for nothing.
    pub fn ask(&mut self, ctx: &mut Context) -> Option<Uri> {
        let Some((uri, pressed)) = self.over.take() else {
            self.since = None;
            return None;
        };
        let since = match &self.since {
            Some((last, since)) if *last == uri => *since,
            _ => ctx.time,
        };
        let left = crate::motion::REST - (ctx.time - since);
        self.since = Some((uri.clone(), since));
        if since == f64::NEG_INFINITY {
            // Asked already.
            return None;
        }
        if pressed || left <= 0. {
            self.since = Some((uri.clone(), f64::NEG_INFINITY));
            return Some(uri);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        None
    }
}

pub struct View<'a> {
    pub app: &'a App,
    pub local: &'a mut Local,
    pub pictures: &'a mut Pictures,
    pub(crate) window: Vec<crate::WindowRequest>,
    pub(crate) actions: Vec<Action>,
    pub(crate) marks: Option<Vec<Mark>>,
    pub(crate) scroll: Scroll,
    /// How far the content under the header of the page has appeared.
    pub(crate) arriving: f32,
    /// The window is narrower than 768 and uses the small sizes.
    pub narrow: bool,
}

impl View<'_> {
    /// The ground of the present region over `area`. With a clear theme a part of the backdrop shines through.
    pub(crate) fn ground(&self, ui: &mut Ui, area: Rect, radius: f32, opacity: f32) {
        let corner = rust_glass::Corner::Circular(radius);
        self.local.look.backdrop.ground(ui, area, corner, crate::theme::clear(), opacity);
    }
}

impl View<'_> {
    /// What the user did. It takes effect after this frame, and the next one shows it.
    pub fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn mark(&mut self, ui: &Ui, name: impl Into<String>, rect: Rect) {
        if let Some(marks) = &mut self.marks {
            marks.push(Mark { name: name.into(), rect, visible: rect.intersect(ui.clip), label: None });
        }
    }

    pub fn mark_label(&mut self, name: &str, text: &str, style: Text, color: Color) {
        self.mark_sized(name, text, style.size(self.narrow), color);
    }

    pub fn mark_sized(&mut self, name: &str, text: &str, size: f32, color: Color) {
        if let Some(mark) = self.marks.as_mut().and_then(|m| m.iter_mut().rev().find(|m| m.name == name)) {
            mark.label = Some((text.into(), size, color));
        }
    }

    pub fn text(&self, ui: &mut Ui, text: &str, style: Text) -> Rc<rust_glass::text::TextLayout> {
        style.layout(ui, text, self.narrow, None)
    }

    /// Digits of one width, for numbers that stand in columns.
    pub fn figures(&self, ui: &mut Ui, text: &str, style: Text) -> Rc<rust_glass::text::TextLayout> {
        ui.layout_text(text, &style.style(self.narrow).tabular())
    }

    /// One line of text with its top left at `at`. Returns its size.
    pub fn write(&self, ui: &mut Ui, at: Vec2, text: &str, style: Text, color: Color) -> Vec2 {
        let layout = self.text(ui, text, style);
        ui.painter().text(at, &layout, color);
        layout.size
    }

    /// One line, with an ellipsis at the end when it is wider than `width`.
    pub fn fit(&self, ui: &mut Ui, text: &str, style: Text, width: f32) -> Rc<rust_glass::text::TextLayout> {
        self.wrapped(ui, text, style, width, 1)
    }

    /// At most `lines` lines of at most `width`, with an ellipsis at the end when that is not enough. The lines of a
    /// title are about equally long.
    pub fn wrapped(
        &self,
        ui: &mut Ui,
        text: &str,
        style: Text,
        width: f32,
        lines: usize,
    ) -> Rc<rust_glass::text::TextLayout> {
        if lines < 2 || !style.is_title() {
            return style.layout(ui, text, self.narrow, Some((width, lines)));
        }
        rebroken(ui, text, style, self.narrow, width, lines, |_| true)
    }

    /// Like `wrapped`, but no short word is left alone on the last line.
    pub fn pretty(
        &self,
        ui: &mut Ui,
        text: &str,
        style: Text,
        width: f32,
        lines: usize,
    ) -> Rc<rust_glass::text::TextLayout> {
        rebroken(ui, text, style, self.narrow, width, lines, |last| last < width / 3.)
    }

    /// Like a clamped block of the browser: lines end between words, and the ellipsis follows the last word that fits.
    /// Only when there is no room for it, letters give way.
    pub fn clamped(
        &self,
        ui: &mut Ui,
        text: &str,
        style: Text,
        width: f32,
        lines: usize,
    ) -> Rc<rust_glass::text::TextLayout> {
        let full = ui.layout_text(text, &style.style(self.narrow).wrap(width.max(1.)));
        match full.line_end(lines.saturating_sub(1)) {
            Some(end) => self.wrapped(ui, &format!("{}…", text[..end].trim_end()), style, width, lines),
            None => full,
        }
    }

    /// The tooltip of a control. It is also its name for screen readers.
    pub fn tip(&mut self, ui: &mut Ui, r: &Response, text: &str) {
        ui.ctx.access_label(r.id, text);
        let r = Response { rect: self.tip_anchor(r.rect), ..*r };
        widgets::tooltip::offer(ui, &r, text, crate::motion::TOOLTIP_DELAY);
    }

    /// What the tooltip of a control stands above.
    pub(crate) fn tip_anchor(&self, mut control: Rect) -> Rect {
        if let Some(edge) = self.local.tips_over {
            control.min.y = control.min.y.min(edge + widgets::tooltip::GAP - 4.);
        }
        control
    }

    pub fn open_menu(&mut self, ui: &Ui, about: Subject) {
        self.open_menu_at(ui.ctx.input.pointer.unwrap_or_default(), ui.ctx.time, about);
    }

    pub(crate) fn open_menu_at(&mut self, at: Vec2, since: f64, about: Subject) {
        let mut entries = menus::entries(self.app, &about);
        crate::extensions::menu(self, &about, &mut entries);
        if entries.is_empty() {
            return;
        }
        self.local.menu_waits = menus::Waits::new(self.app, about, &mut entries, since);
        if let Some(waits) = &self.local.menu_waits {
            self.actions.extend(waits.asks());
        }
        self.local.menu = Some(widgets::Open { at, entries, since });
    }

    /// A click on `r` opens `uri`.
    pub(crate) fn leads_to(&mut self, ui: &Ui, r: &Response, uri: &Uri) {
        self.local.flight.spot(ui, uri, r.rect);
        if r.hovered || r.held {
            self.local.rest.over = Some((uri.clone(), r.held));
        }
    }

    /// Opens the menu of `uri` when `r` was clicked with the right button.
    pub fn menu_on(&mut self, ui: &Ui, r: &Response, uri: &Uri, name: &str, context: Option<&Uri>) {
        self.leads_to(ui, r, uri);
        self.menu_for(ui, r, || Subject::one(uri, name, context));
    }

    pub(crate) fn menu_for(&mut self, ui: &Ui, r: &Response, about: impl FnOnce() -> Subject) {
        let keyboard = ui.ctx.shows_focus(r.id)
            && ui.ctx.input.modifiers.alt
            && ui.ctx.input.key(rust_glass::input::Key::Char('j'));
        if r.secondary_clicked || keyboard {
            self.open_menu(ui, about());
            if let Some(menu) = self.local.menu.as_mut().filter(|_| keyboard) {
                menu.at = rust_glass::vec2(r.rect.center().x, r.rect.max.y);
            }
        }
    }
}

/// Moves words down line by line while `more` wants that for the width of the last line and no line is added.
fn rebroken(
    ui: &mut Ui,
    text: &str,
    style: Text,
    narrow: bool,
    width: f32,
    lines: usize,
    more: impl Fn(f32) -> bool,
) -> Rc<rust_glass::text::TextLayout> {
    let greedy = style.layout(ui, text, narrow, Some((width, lines)));
    let count = greedy.lines().count();
    let at = |ui: &mut Ui, width| style.layout(ui, text, narrow, Some((width, count + 1)));
    // Words that are cut off are no better cut off elsewhere.
    if count < 2 || (count == lines && at(ui, width).lines().count() > count) {
        return greedy;
    }
    let widths = |l: &rust_glass::text::TextLayout| {
        l.lines().fold((0f32, 0.), |(most, _), line| (most.max(line.width()), line.width()))
    };
    let mut best = greedy;
    // Each step moves at least one word, so a few are enough for any title.
    for _ in 0..16 {
        let (widest, last) = widths(&best);
        if !more(last) || last >= widest {
            break;
        }
        let next = at(ui, widest - 0.5);
        let between_words = |end: usize| text[..end].ends_with([' ', '-']) || text[end..].starts_with(' ');
        if next.lines().count() != count || !(0..count - 1).filter_map(|n| next.line_end(n)).all(between_words) {
            break;
        }
        best = next;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_broken_where_they_look_best() {
        let mut ctx = Context::new();
        let mut ui = Ui::new(&mut ctx, 0, Id::new("text"), rust_glass::rect(0., 0., 600., 300.));
        let words = "Alone among these four";
        let one = Text::Body.layout(&mut ui, words, false, None).size.x;
        // Room for all but the last word.
        let width = one - 4.;
        let shape = |l: &rust_glass::text::TextLayout| l.lines().map(|r| r.width()).collect::<Vec<_>>();
        let greedy = shape(&Text::Body.layout(&mut ui, words, false, Some((width, 2))));
        let mut broken = |lines, share: f32| {
            shape(&rebroken(&mut ui, words, Text::Body, false, width, lines, |last| last < width * share))
        };
        assert!(greedy.len() == 2 && greedy[1] < width / 3., "{greedy:?}");
        let pretty = broken(2, 1. / 3.);
        assert!(pretty.len() == 2 && pretty[1] >= width / 3., "{pretty:?}");
        let even = broken(2, 9.);
        assert_eq!(broken(1, 9.).len(), 1);
        assert!((even[0] - even[1]).abs() < (greedy[0] - greedy[1]).abs() / 2., "{even:?}");
        let long = "Unbreakable";
        let width = Text::Body.layout(&mut ui, long, false, None).size.x + 1.;
        let l = rebroken(&mut ui, "Unbreakable i", Text::Body, false, width, 2, |_| true);
        assert_eq!(l.line_end(0).map(|end| "Unbreakable i"[..end].trim_end()), Some(long));
    }
}
