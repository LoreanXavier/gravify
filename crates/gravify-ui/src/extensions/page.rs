use super::{
    manage::{button, line},
    *,
};
use crate::words::t;
use crate::{
    theme::{radius, Text, DARK, ELEVATED, RAISED},
    widgets::{Fill, Shape},
};
use gravify_ext::{Align as Arrangement, ButtonVariant, PageAction, SpotifyImageId, TextStyle, UiNode};
use gravify_model::{Image, ImageSet};
use gravify_state::{Action, Route};

pub(crate) fn page(ui: &mut Ui, v: &mut View, id: &str, key: &str) {
    let catalog = v.local.extensions.catalog.clone();
    let area = ui.available();
    let stacked = area.width() < 420.;
    let head = rect(area.min.x, area.min.y, area.width(), if stacked { 96. } else { 72. });
    let controls = head.max.y - 52.;
    ui.painter().fill(head, 0., ELEVATED.base);
    v.mark(ui, "extension-banner", head);
    if button(ui, v, vec2(head.min.x + 16., controls), "extensions-back", t("Extensions"), Fill::Plain) {
        v.act(Action::Go(Route::Extensions.into()));
    }
    let Some(a) = catalog.installed.get(id).filter(|a| a.running) else {
        line(
            ui,
            v,
            rect(area.min.x + 16., head.max.y + 16., area.width() - 32., 36.),
            t("This extension is disabled or unavailable."),
            Text::Body,
            DARK.subdued,
        );
        return;
    };
    let name = if stacked {
        rect(head.min.x + 16., head.min.y + 4., head.width() - 32., 36.)
    } else {
        rect(head.min.x + 120., head.min.y, head.width() - 240., 72.)
    };
    line(ui, v, name, &a.name, Text::BodyBold, DARK.text);
    v.mark(ui, "extension-name", name);
    if button(ui, v, vec2(head.max.x - 112., controls), "extension-disable", t("Disable"), Fill::Outline) {
        v.local.extensions.post(Request::Disable(id.into()));
        v.act(Action::Replace(Route::Extensions.into()));
    }
    let Some(root) = a.content.get(key) else { return };
    let body = rect(area.min.x + 16., head.max.y + 8., area.width() - 32., area.height() - head.height() - 16.);
    if !body.is_positive() {
        return;
    }
    ui.in_rect(("extension-content", id, key), body, |ui| {
        ui.clip = ui.clip.intersect(body);
        ScrollArea::new().id("page").show(ui, |ui| {
            let area = ui.allocate(vec2(body.width() - 12., height(root)));
            if let Some(action) = node(ui, v, area, root) {
                v.local.extensions.post(Request::Page(id.into(), key.into(), action));
            }
        });
    });
}

fn height(n: &UiNode) -> f32 {
    match n {
        UiNode::Column { children, gap, .. } => {
            children.iter().map(height).sum::<f32>()
                + children.len().saturating_sub(1) as f32 * f32::from(gap.unwrap_or(8))
        }
        UiNode::Row { children, .. } => children.iter().map(height).fold(0., f32::max),
        UiNode::Text { style: TextStyle::Heading, .. } => 48.,
        UiNode::Text { .. } => 32.,
        UiNode::Image { height, .. } => f32::from(height.unwrap_or(96)),
        UiNode::List { items } => items.len() as f32 * 56.,
        UiNode::Input { .. } => 68.,
        UiNode::Button { .. } => 36.,
    }
}

fn picture(ui: &mut Ui, v: &mut View, r: Rect, image: &SpotifyImageId) {
    let hash = image.as_str().trim_start_matches("spotify:image:");
    let images = ImageSet::from_vec(vec![Image::new(format!("https://i.scdn.co/image/{hash}"), None, None)]);
    widgets::picture(ui, v, r, &images, UriKind::Track, Shape::Square(*radius::BASE));
}

fn node(ui: &mut Ui, v: &mut View, r: Rect, n: &UiNode) -> Option<PageAction> {
    if !r.intersect(ui.clip).is_positive() {
        return None;
    }
    let clip = ui.clip;
    ui.clip = clip.intersect(r);
    let mut action = None;
    match n {
        UiNode::Row { children, gap, align } | UiNode::Column { children, gap, align } => {
            let row = matches!(n, UiNode::Row { .. });
            let gap = f32::from(gap.unwrap_or(8));
            let count = children.len().max(1) as f32;
            let width = ((r.width() - gap * (count - 1.)) / count).max(0.);
            let mut y = r.min.y;
            for (i, child) in children.iter().enumerate() {
                let h = height(child);
                let item = if row {
                    let y = match align {
                        Some(Arrangement::Center) => r.center().y - h / 2.,
                        Some(Arrangement::End) => r.max.y - h,
                        _ => r.min.y,
                    };
                    rect(r.min.x + i as f32 * (width + gap), y, width, h)
                } else {
                    let item = rect(r.min.x, y, r.width(), h);
                    y += h + gap;
                    item
                };
                if let Some(a) = ui.in_rect(i, item, |ui| node(ui, v, item, child)) {
                    action = Some(a);
                }
            }
        }
        UiNode::Text { text, style } => {
            let font = match style {
                TextStyle::Heading => Text::TitleMedium,
                TextStyle::Subheading => Text::BodyBold,
                _ => Text::Body,
            };
            line(ui, v, r, text, font, if *style == TextStyle::Muted { DARK.subdued } else { DARK.text });
        }
        UiNode::Image { spotify_id, width, alt, .. } => {
            let area = rect(r.min.x, r.min.y, f32::from(width.unwrap_or(96)).min(r.width()), r.height());
            picture(ui, v, area, spotify_id);
            if let Some(alt) = alt {
                let hit = ui.interact(ui.make_id("image"), area, Sense::Hover);
                v.tip(ui, &hit, alt);
            }
        }
        UiNode::Button { id, label, variant, disabled } => {
            let fill = match variant {
                ButtonVariant::Primary => Fill::Green,
                ButtonVariant::Secondary => Fill::Outline,
                ButtonVariant::Ghost => Fill::Plain,
            };
            ui.enabled &= !disabled;
            if *disabled {
                ui.opacity *= 0.5;
            }
            if button(ui, v, r.min, &format!("extension-action:{id}"), label, fill) && !disabled {
                action = Some(PageAction::ButtonClick { id: id.clone() });
            }
        }
        UiNode::Input { id, value, placeholder, label, disabled } => {
            ui.enabled &= !disabled;
            if let Some(label) = label {
                line(ui, v, rect(r.min.x, r.min.y, r.width(), 22.), label, Text::Small, DARK.subdued);
            }
            // Preserve edits while JavaScript is still processing a previous keystroke.
            let draft = ui.make_id(("extension-draft", id));
            let mut text = ui.ctx.take::<Option<String>>(draft).unwrap_or_else(|| value.clone());
            let field = rect(r.min.x, r.min.y + 26., r.width(), 40.);
            let hint = placeholder.as_deref().unwrap_or("");
            let hit = widgets::field(ui, v, id, field, &mut text, hint, widgets::Field::Text);
            v.mark(ui, format!("extension-input:{id}"), field);
            if hit.changed && !disabled {
                if text.len() > 4096 {
                    text.truncate(text.floor_char_boundary(4096));
                }
                action = Some(PageAction::InputChange { id: id.clone(), value: text.clone() });
            }
            if ui.ctx.has_focus(hit.id) && !disabled {
                ui.ctx.set(draft, Some(text));
            }
        }
        UiNode::List { items } => {
            let start = ((ui.clip.min.y - r.min.y) / 56.) as usize;
            let end = ((ui.clip.max.y - r.min.y) / 56.).ceil() as usize;
            for (i, item) in items.iter().enumerate().take(end).skip(start) {
                let row = rect(r.min.x, r.min.y + i as f32 * 56., r.width(), 56.);
                let key = ui.make_id(("item", &item.id));
                ui.focusable(key);
                let hit = ui.interact(key, row, Sense::Click);
                if hit.hovered {
                    ui.painter().fill(row, *radius::BASE, RAISED.base);
                }
                if hit.clicked {
                    action = Some(PageAction::ListSelect { id: item.id.clone() });
                }
                v.mark(ui, format!("extension-item:{}", item.id), row);
                let mut x = row.min.x + 8.;
                if let Some(image) = &item.image {
                    picture(ui, v, rect(x, row.min.y + 8., 40., 40.), image);
                    x += 48.;
                }
                let mut right = row.max.x - 8.;
                if let Some(text) = &item.trailing {
                    let w = r.width() * 0.3;
                    line(ui, v, rect(right - w, row.min.y, w, 56.), text, Text::Small, DARK.subdued);
                    right -= w + 8.;
                }
                line(ui, v, rect(x, row.min.y + 6., right - x, 24.), &item.title, Text::SmallBold, DARK.text);
                if let Some(sub) = &item.subtitle {
                    line(ui, v, rect(x, row.min.y + 28., right - x, 22.), sub, Text::Small, DARK.subdued);
                }
            }
        }
    }
    ui.clip = clip;
    action
}
