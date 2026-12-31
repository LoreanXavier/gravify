//! The options of the extras for lyrics and full screen, below the cards of the Extensions page.

use super::manage::line;
use crate::theme::{Text, DARK};
use crate::widgets;
use crate::words::{percent, t};
use crate::{Icon, View};
use gravify_state::builtin::{Change, Stage};
use gravify_state::{Action, Setting};
use rust_glass::prelude::*;

const ROW: f32 = 40.;
/// Between the middles of the two buttons. The number stands there.
const APART: f32 = 80.;

pub(super) fn choice(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let y = ui.allocate(vec2(w, 44.)).min.y;
    line(ui, v, rect(x, y + 12., w, 24.), t("Lyrics and full screen extras"), Text::BodyBold, DARK.text);
    let y = ui.allocate(vec2(w, ROW + 16.)).min.y;
    size(ui, v, rect(x, y, w.min(480.), ROW));
}

fn size(ui: &mut Ui, v: &mut View, row: Rect) {
    let size = v.app.settings.built_in.stage.size();
    let y = row.center().y;
    let (less, more) = (vec2(row.max.x - APART - 16., y), vec2(row.max.x - 16., y));
    let label = rect(row.min.x, row.min.y, less.x - 28. - row.min.x, row.height());
    line(ui, v, label, t("Size of the lyrics"), Text::Small, DARK.text);
    let shown = v.figures(ui, &percent(size), Text::Small);
    ui.painter().text(vec2((less.x + more.x - shown.size.x) * 0.5, y - shown.size.y * 0.5), &shown, DARK.subdued);
    v.mark(ui, "lyrics-size", row);
    let steps = [
        ("lyrics-size-less", less, Icon::Minus, size > Stage::SMALLEST, "Smaller lyrics", size - Stage::STEP),
        ("lyrics-size-more", more, Icon::Plus, size < Stage::LARGEST, "Larger lyrics", size + Stage::STEP),
    ];
    for (mark, at, icon, can, tip, to) in steps {
        let r = widgets::icon_button(ui, v, mark, at, icon, 16., false, can, t(tip));
        v.mark(ui, mark, r.rect);
        if r.clicked && can {
            v.act(Action::Set(Setting::BuiltIn(Change::LyricsSize(to))));
        }
    }
}
