//! Places in the song that plays, on the progress line: the part that is repeated and the marks of the user.

use super::built_in::InPlayer;
use crate::shell::{hit, ink};
use crate::theme::{Text, DARK, GREEN};
use crate::widgets::{self, Entry, Fill, Open, Size};
use crate::words::{clock, put, t};
use crate::{Icon, View};
use gravify_state::builtin::{BuiltIn, Change, Intent, LoopIntent, MARK_NAME};
use gravify_state::{Action, Dialog, Setting};
use rust_glass::input::Key;
use rust_glass::prelude::*;

/// Returns where the next button goes.
pub(super) fn buttons(ui: &mut Ui, v: &mut View, mut x: f32, y: f32, shown: InPlayer, apart: f32) -> f32 {
    for (one, button) in
        [(BuiltIn::LoopPart, loop_button as fn(&mut Ui, &mut View, Rect)), (BuiltIn::SongMarks, marks_button)]
    {
        if shown.has(one) {
            button(ui, v, rect(x, y, 32., 32.));
            x += 32. + apart;
        }
    }
    x
}

fn intent(what: LoopIntent) -> Action {
    Action::BuiltIn(Intent::Loop(what))
}

fn loop_button(ui: &mut Ui, v: &mut View, area: Rect) {
    let enabled = v.app.can_loop();
    let part = v.app.looping.as_ref();
    let tip = match part.map(|l| l.to_ms.is_some()) {
        _ if !enabled => "A part can be repeated when a song plays on this device",
        None => "Repeat a part: start here",
        Some(false) => "Repeat a part: end here",
        Some(true) => "Play the whole song again",
    };
    let on = part.is_some();
    let r = hit(ui, v, "loop-part", area, enabled, t(tip));
    ui.painter().icon(area.center(), 16., Icon::LoopPart, ink(&r, on, enabled));
    if r.clicked {
        v.act(intent(LoopIntent::Step));
    }
}

fn mark_entry(v: &View, at_ms: u64) -> Option<Entry> {
    let song = v.app.song_with_places().filter(|_| v.app.has(BuiltIn::SongMarks))?;
    let dialog = Dialog::Mark { song: song.clone(), at_ms, name: "".into() };
    let enabled = !v.app.settings.built_in.marks.is_full(song);
    let label = put("Mark {0}", &clock(at_ms));
    Some(Entry::Item { label, icon: Some(Icon::Flag), enabled, action: Action::ShowDialog(Some(dialog)) })
}

/// A mark as it is written in menus and above the line.
fn label(ms: u64, name: &str) -> String {
    if name.is_empty() {
        clock(ms)
    } else {
        format!("{}  {name}", clock(ms))
    }
}

fn marks_button(ui: &mut Ui, v: &mut View, area: Rect) {
    let song = v.app.song_with_places().cloned();
    let r = hit(ui, v, "song-marks", area, song.is_some(), t("Marks in this song"));
    let marks = song.as_ref().map_or(&[][..], |song| v.app.settings.built_in.marks.of(song));
    ui.painter().icon(area.center(), 16., Icon::Flag, ink(&r, !marks.is_empty(), song.is_some()));
    let Some(song) = song.filter(|_| r.clicked) else { return };
    let mut entries: Vec<_> = mark_entry(v, v.app.player.position_ms(ui.ctx.time)).into_iter().collect();
    let row = |label: String, action| Entry::Item { label, icon: None, enabled: true, action };
    if !marks.is_empty() {
        entries.push(Entry::Line);
        entries.extend(marks.iter().map(|(ms, name)| row(label(*ms, name), Action::Seek(*ms))));
        entries.push(Entry::Line);
        let each = |action: &dyn Fn(u64, &str) -> Action| {
            marks.iter().map(|(ms, name)| row(label(*ms, name), action(*ms, name))).collect()
        };
        let rename = each(&|at_ms, name| {
            Action::ShowDialog(Some(Dialog::Mark { song: song.clone(), at_ms, name: name.into() }))
        });
        let remove =
            each(&|at_ms, _| Action::Set(Setting::BuiltIn(Change::Mark { song: song.clone(), at_ms, name: None })));
        entries.push(Entry::Sub { label: t("Rename").into(), icon: None, entries: rename });
        entries.push(Entry::Sub { label: t("Remove").into(), icon: None, entries: remove });
    }
    let high = widgets::menu::row_top(&entries, entries.len()) + widgets::menu::PAD;
    v.local.menu = Some(Open { at: vec2(area.min.x, area.min.y - 4. - high), entries, since: ui.ctx.time });
}

/// What lies on the progress line `area`, and the menu for the place under the pointer. `line` is the slider.
pub(crate) fn on_line(ui: &mut Ui, v: &mut View, area: Rect, line: &Response) {
    let (repeats, marks) = (v.app.has(BuiltIn::LoopPart), v.app.has(BuiltIn::SongMarks));
    if !repeats && !marks {
        return;
    }
    let Some(song) = v.app.song_with_places().cloned() else { return };
    let length = v.app.player.duration_ms;
    let place = |ms: u64| area.min.x + area.width() * (ms.min(length) as f64 / length as f64) as f32;
    let under = |x: f32| (f64::from((x - area.min.x) / area.width()).clamp(0., 1.) * length as f64) as u64;
    if marks {
        for (ms, name) in v.app.settings.built_in.marks.of(&song) {
            // Higher where the line shows how loud the song is.
            let high = (area.height() - 4.).clamp(10., 20.);
            let mark = rect(place(*ms) - 1.5, area.center().y - high / 2., 3., high);
            let r = ui.interact(ui.make_id(("song-mark", ms)), mark.expand(2.), Sense::Click);
            // What was played is as white as the mark, so a dark edge keeps them apart.
            ui.painter().fill(mark.expand(2.), 3., DARK.base);
            ui.painter().fill(mark, 1.5, if r.hovered { *GREEN } else { DARK.text });
            v.mark(ui, format!("song-mark:{ms}"), mark);
            v.tip(ui, &r, &label(*ms, name));
            if r.hovered {
                ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            }
            if r.clicked {
                v.act(Action::Seek(*ms));
            }
        }
    }
    if let Some(part) = v.app.looping.clone().filter(|_| repeats) {
        let (from, to) = (place(part.from_ms), part.to_ms.map(place));
        if let Some(to) = to {
            ui.painter().fill(rect(from, area.max.y, to - from, 2.), 1., *GREEN);
            v.mark(ui, "loop-line", rect(from, area.max.y, to - from, 2.));
        }
        for (name, x) in [("loop-from", Some(from)), ("loop-to", to)] {
            let Some(x) = x else { continue };
            let handle = rect(x - 1.5, area.min.y - 1., 3., area.height() + 3.);
            let r = ui.interact(ui.make_id(name), handle.expand(3.), Sense::Drag);
            ui.painter().fill(handle, 1.5, if r.hovered || r.held { DARK.text } else { *GREEN });
            v.mark(ui, name, handle);
            if r.hovered || r.held {
                ui.ctx.cursor = rust_glass::context::Cursor::ResizeHorizontal;
            }
            if let Some(pointer) = ui.ctx.input.pointer.filter(|p| r.held && (p.x - x).abs() >= 1.) {
                let ms = under(pointer.x);
                // The ends push nothing: one that is moved over the other stops there.
                v.act(intent(if name == "loop-from" {
                    LoopIntent::From(part.to_ms.map_or(ms, |to| ms.min(to.saturating_sub(1_000))))
                } else {
                    LoopIntent::To(ms.max(part.from_ms + 1_000))
                }));
            }
        }
    }
    if let Some(at) = ui.ctx.input.pointer.filter(|_| line.secondary_clicked) {
        let ms = under(at.x);
        let mut entries = Vec::new();
        if repeats {
            let item = |label: String, what| Entry::Item {
                label,
                icon: None,
                enabled: v.app.can_loop(),
                action: intent(what),
            };
            entries.push(item(put("Repeat from {0}", &clock(ms)), LoopIntent::From(ms)));
            entries.push(item(put("Repeat up to {0}", &clock(ms)), LoopIntent::To(ms)));
            if v.app.looping.is_some() {
                entries.push(item(t("Play the whole song again").into(), LoopIntent::Off));
            }
        }
        entries.extend(mark_entry(v, ms));
        v.local.menu = Some(Open { at, entries, since: ui.ctx.time });
    }
}

/// Asks for the name of a mark. The place was taken when the dialog opened, while the song goes on.
pub(crate) fn name_mark(ui: &mut Ui, v: &mut View, area: Rect, fresh: bool, dialog: &Dialog, text: &mut String) {
    let Dialog::Mark { song, at_ms, name } = dialog else { return };
    if fresh {
        *text = name.to_string();
    }
    v.mark(ui, "mark-dialog", area);
    v.write(ui, area.min + Vec2::splat(24.), &put("Mark {0}", &clock(*at_ms)), Text::TitleSmall, DARK.text);
    let input = rect(area.min.x + 24., area.min.y + 76., area.width() - 48., 40.);
    let enter = ui.ctx.input.key(Key::Enter) && ui.ctx.input.preedit.is_none();
    let focused = ui.ctx.focused();
    let r = widgets::field(ui, v, "mark-name", input, text, t("Name, for example: solo"), widgets::Field::Text);
    ui.ctx.access_label(r.id, t("Name"));
    v.mark(ui, "mark-name", input);
    if fresh {
        ui.ctx.set_focus(Some(r.id));
    }
    if let Some((end, _)) = text.char_indices().nth(MARK_NAME) {
        text.truncate(end);
    }
    let at = area.max - vec2(24., 56.);
    let wide = v.text(ui, t("Save"), Text::SmallBold).size.x + 32.;
    let save = widgets::button(ui, v, "save-mark", at - vec2(wide, 0.), t("Save"), Fill::White, Size::Small);
    v.mark(ui, "save-mark", save.rect);
    if save.clicked || enter && focused == Some(r.id) {
        let change = Change::Mark { song: song.clone(), at_ms: *at_ms, name: Some(text.clone()) };
        v.act(Action::Set(Setting::BuiltIn(change)));
        v.act(Action::ShowDialog(None));
    }
}
