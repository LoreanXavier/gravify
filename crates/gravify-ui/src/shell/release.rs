//! What the title bar, the profile menu and the settings say about newer versions.

use super::menu::DesktopCommand;
use super::WindowRequest;
use crate::motion::{self, Curve};
use crate::theme::{update::*, Text, DARK, GREEN, RAISED};
use crate::update_window::grave;
use crate::widgets::Grave;
use crate::words::{percent, put, t};
use crate::View;
use gravify_state::settings::{SettingsTask, UpdateChannel};
use rust_glass::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    /// Nothing newer is known.
    #[default]
    Current,
    Looking,
    /// In percent.
    Loading(u8),
    /// The next start has it.
    Ready,
    /// This copy does not replace itself.
    Page,
    /// Why there is no news.
    Failed(&'static str),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    pub running: String,
    /// The newer version, while one is known.
    pub next: String,
    pub progress: Progress,
    /// Minutes since the last answer.
    pub checked: Option<u64>,
}

impl Release {
    /// Where this build comes from.
    pub fn channel(&self) -> UpdateChannel {
        if self.running.contains("nightly") {
            UpdateChannel::Nightly
        } else {
            UpdateChannel::Stable
        }
    }

    pub(crate) fn label(&self) -> &'static str {
        if self.progress == Progress::Page {
            "Get the update"
        } else {
            "Restart to update"
        }
    }

    pub(crate) fn describe(&self) -> String {
        let news = match self.progress {
            Progress::Current => match self.checked {
                None => t("Not checked yet").to_owned(),
                Some(0) => t("Up to date, checked just now").to_owned(),
                Some(m @ 1..=59) => {
                    crate::words::count("Up to date, checked {0} minute ago", "Up to date, checked {0} minutes ago", m)
                }
                Some(m @ 60..=1439) => {
                    crate::words::count("Up to date, checked {0} hour ago", "Up to date, checked {0} hours ago", m / 60)
                }
                Some(m) => crate::words::count("Last checked {0} day ago", "Last checked {0} days ago", m / 1440),
            },
            Progress::Looking => t("Checking for updates").to_owned(),
            Progress::Loading(part) => put("Downloading {0}", &self.next) + ", " + &percent(part),
            Progress::Ready => put("{0} is ready", &self.next),
            Progress::Page => put("{0} is available. This copy does not replace itself.", &self.next),
            Progress::Failed(why) => t(why).to_owned(),
        };
        format!("{} • {news}", self.running)
    }

    /// The button of the row in the settings.
    pub(crate) fn offer(&self) -> Option<(&'static str, SettingsTask)> {
        match self.progress {
            Progress::Looking | Progress::Loading(_) => None,
            Progress::Ready | Progress::Page => Some((self.label(), SettingsTask::Update)),
            Progress::Current | Progress::Failed(_) => Some(("Check now", SettingsTask::LookForUpdate)),
        }
    }
}

/// The button in the title bar. It ends at `right`, and loses its words where less than its width is `spare`. Returns
/// how much room it takes.
pub(super) fn button(ui: &mut Ui, v: &mut View, right: Vec2, spare: f32) -> f32 {
    let there = v.local.shell.window.update_available;
    let id = ui.make_id("update-button");
    let shown = motion::fade(ui.ctx, id.with("shown"), there, motion::UPDATE_BUTTON_MS, Curve::PRODUCTIVE);
    if shown <= 0. {
        return 0.;
    }
    let label = t(v.local.shell.window.release.label());
    let text = v.text(ui, label, Text::SmallBold);
    let full = BUTTON + text.size.x + 12.;
    let words = spare >= full + 8.;
    let width = if words { full } else { BUTTON };
    let area = rect(right.x - 8. - width, right.y - BUTTON / 2., width, BUTTON);
    let r = super::hit(ui, v, "update-button", area, there, if words { "" } else { label });
    if let Some(node) = ui.access(r.id, rust_glass::accessibility::Role::Button, area) {
        node.label(label);
    }
    // He looks out of his lines and comes all the way when somebody wants him.
    let part = motion::fade(ui.ctx, id.with("up"), r.hovered, motion::UPDATE_BUTTON_MS, Curve::PRODUCTIVE);
    let icon = Rect::from_center_size(area.min + Vec2::splat(BUTTON / 2.), Vec2::splat(BUTTON_ICON));
    let mut p = ui.painter();
    p.opacity *= shown;
    p.fill(area, BUTTON / 2., if r.hovered { RAISED.highlight } else { RAISED.base });
    p.fill(icon, BUTTON_ICON / 2., *GREEN);
    grave(&mut p, icon, PEEK + (1. - PEEK) * part, 0., Grave::Winks, DARK.press);
    if words {
        p.text(vec2(area.min.x + BUTTON, area.center().y - text.size.y / 2.), &text, DARK.text);
    }
    if r.clicked {
        v.window.push(WindowRequest::Desktop(DesktopCommand::Update));
    }
    (width + 8.) * shown
}
