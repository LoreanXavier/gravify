use super::*;
use crate::words::{count_short, put, thousands};
use gravify_state::Change;

/// Stands before and after the bold words of a text.
const BOLD: char = '\u{2}';

pub(super) struct Content {
    pub title: String,
    pub body: String,
    pub yes: &'static str,
    pub no: Option<&'static str>,
    /// Between the two.
    pub third: Option<(&'static str, Action)>,
    pub destructive: bool,
}

pub(super) fn content(v: &View, dialog: &Dialog) -> Option<Content> {
    let name = |u: &Uri| v.app.store.playlists.view(u).ready().map_or("", |l| &l.info.name);
    // Those of this PC can be liked too.
    let song = |u: &Uri| matches!(u.kind(), UriKind::Track | UriKind::Local);
    let mut no = Some("Cancel");
    let mut third = None;
    let (title, body, yes, destructive) = match dialog {
        Dialog::Cut { change, .. } => return content(v, &Dialog::Confirm(change.clone())),
        Dialog::Confirm(Change::DeletePlaylist(p)) => (
            t("Delete from Your Library?").into(),
            put("This will delete \u{2}{0}\u{2} from \u{2}Your Library.\u{2}", name(p)),
            "Delete",
            true,
        ),
        Dialog::Confirm(Change::LeavePlaylist(p)) => {
            no = Some("Not now");
            let list = v.app.store.playlists.view(p).ready().map(|l| &l.info);
            let body = if list.is_some_and(|l| l.public == Some(false)) {
                "This is a private playlist. If you leave you will no longer have access to it."
            } else if crate::menus::may(v.app, p, gravify_state::music::editable) {
                "If you leave this playlist, you won’t be able to add songs to it."
            } else {
                "If this playlist is made private you won’t have access to it."
            };
            (t("Are you sure?").into(), t(body).into(), "Leave playlist", false)
        }
        Dialog::Confirm(Change::DeleteFolder(_)) => (
            t("Do you really want to delete this folder and all playlists inside?").into(),
            String::new(),
            "Delete",
            true,
        ),
        Dialog::Confirm(Change::RemoveFromPlaylist { uids, .. }) => (
            count_short("Remove {0} songs from this playlist?", uids.len() as u64, &thousands(uids.len() as u64)),
            t("You can't undo this.").into(),
            "Remove",
            true,
        ),
        Dialog::Confirm(Change::Save { uris, .. }) if uris.len() > 1 && uris.iter().any(song) => (
            count_short("Remove {0} songs from your Liked Songs?", uris.len() as u64, &thousands(uris.len() as u64)),
            t("You can't undo this.").into(),
            "Remove",
            true,
        ),
        Dialog::Confirm(Change::Save { uris, .. }) => {
            let body=match &uris[..] {
                [u]=>match u.kind() {
                    UriKind::Playlist=>"We'll remove this playlist from Your Library, but you'll still be able to search for it on Spotify.",
                    UriKind::Album=>"We'll remove this album from Your Library, but you'll still be able to search for it on Spotify.",
                    UriKind::Artist=>"We'll remove this artist from Your Library, but you'll still be able to search for it on Spotify.",
                    UriKind::Show=>"We'll remove this show from Your Library, but you'll still be able to search for it on Spotify.",
                    UriKind::Author=>"We'll remove this author from Your Library, but you'll still be able to search for it on Spotify.",
                    UriKind::Audiobook=>"We'll remove this audiobook from Your Library, but you'll still be able to search for it on Spotify.",
                    _=>"We'll remove this from Your Library, but you'll still be able to search for it on Spotify."
                },
                _=>""
            };
            (t("Remove from Your Library?").into(), t(body).into(), "Remove", true)
        }
        Dialog::Confirm(Change::PublishPlaylist { playlist, .. }) => return Some(private(name(playlist))),
        Dialog::Confirm(Change::ForgetSearches(None)) => {
            (t("Are you sure?").into(), t("This will clear all recent searches.").into(), "Clear", true)
        }
        Dialog::RestrictedDevice => {
            no = None;
            (
                t("Sorry, we can’t connect to this device").into(),
                t("This device is restricted, please try again later.").into(),
                "Got it",
                false,
            )
        }
        Dialog::ClearStorage(gravify_state::settings::Storage::Cache) => (t("Clear cache?").into(), t("Songs and pictures that gravify has kept on this device will be removed. They are loaded again when you need them.").into(), "Clear cache", true),
        Dialog::Duplicates { found: None, .. } => {
            no = None;
            (t("Looking for duplicates").into(), t("The whole list is read for this.").into(), "Close", false)
        }
        Dialog::Duplicates { found: Some(found), .. } if found.is_empty() => {
            no = None;
            (t("No duplicates").into(), t("Every song is in this list once.").into(), "Close", false)
        }
        Dialog::Duplicates { found: Some(found), .. } => {
            let mut names: Vec<&str> = found.iter().map(|(_, name)| &**name).take(5).collect();
            let rest = (found.len() - names.len()).to_string();
            let more = put("{0} more", &rest);
            if rest != "0" {
                names.push(&more);
            }
            (
                crate::words::count("Remove {0} duplicate?", "Remove {0} duplicates?", found.len() as u64),
                put("One of each stays in the list: {0}.", &names.join(", ")),
                "Remove",
                true,
            )
        }
        Dialog::UnsavedTheme => {
            third = Some(("Don't save", Action::LeaveTheme { save: false }));
            let name = v.app.look.draft.as_ref().map_or("", |theme| &theme.name);
            (
                t("Do you want to save your unsaved changes?").into(),
                put("If you don't save them, the changes to {0} are lost.", name),
                "Save",
                false,
            )
        }
        Dialog::ConfirmClearQueue => (t("Clear queue?").into(), t("You can't undo this.").into(), "Clear", true),
        Dialog::BlockUser { name, .. } => (
            put("Block {0}?", name),
            put("{0} will no longer be able to see your profile, follow you, or see your listening activity.", name),
            "Block",
            true,
        ),
        Dialog::Explicit => {
            no = Some("Not now");
            (
                t("This contains explicit content").into(),
                t("To play it, go to Settings and allow explicit content.").into(),
                "Go to Settings",
                false,
            )
        }
        Dialog::Subscription => {
            no = None;
            (t("This episode is for subscribers only").into(), String::new(), "Close", false)
        }
        Dialog::Unavailable => {
            no = None;
            (t("This content is unavailable.").into(), String::new(), "Close", false)
        }
        Dialog::MixSortConfirm { disables_video, changes_sort, .. } => {
            if *disables_video && *changes_sort {
                (
                    t("Mixing this playlist will change the track order and turn off video").into(),
                    t("This playlist will switch to a custom track order and videos won’t play while Mix is on").into(),
                    "Turn on Mix",
                    false,
                )
            } else if *disables_video {
                (
                    t("Mixing this playlist will turn off video").into(),
                    t("This playlist won’t play videos while Mix is on").into(),
                    "Turn on Mix",
                    false,
                )
            } else {
                (
                    t("Mixing will change your current sort order").into(),
                    t("If you continue and mix this playlist, your sort order will be changed to custom order.").into(),
                    "Continue",
                    false,
                )
            }
        }
        Dialog::MixUnsupportedDevice { device_name } => {
            no = None;
            (
                t("Not available while connected to this device").into(),
                put("Disconnect from {0} if you would like to edit this transition.", device_name),
                "Close",
                false,
            )
        }
        Dialog::MixDuplicate { .. } => {
            no = Some("Close");
            (
                t("You can't edit the transitions in this playlist").into(),
                t("Duplicate this Mix or tap Mix on your own playlists to play with transitions for yourself").into(),
                "Duplicate Mix",
                false,
            )
        }
        Dialog::MixViewerInfo { own: true } => {
            no = None;
            (
                t("Editing transitions is coming to desktop soon").into(),
                t("To make changes, you can use the Spotify mobile app.").into(),
                "Got it",
                false,
            )
        }
        Dialog::MixViewerInfo { own: false } => {
            no = None;
            (
                t("Only the playlist creator can edit transitions").into(),
                t("Use the mobile app and tap Mix on your own playlist to try transitions for yourself.").into(),
                "Got it",
                false,
            )
        }
        Dialog::MixShuffleConfirm { .. } => {
            no = Some("Shuffle anyway");
            (
                t("Mixed playlists sound better in order").into(),
                t("Some transitions may not play while in Shuffle.").into(),
                "Turn off shuffle",
                false,
            )
        }
        Dialog::MixUnsavedChanges { turn_off_mix, .. } => {
            no = Some("Keep editing");
            (
                t("Discard changes?").into(),
                t(if *turn_off_mix {
                    "If you turn Mix off now, you'll lose your changes."
                } else {
                    "If you go back now, you'll lose your changes."
                })
                .into(),
                "Discard",
                true,
            )
        }
        _ => return None,
    };
    Some(Content { title, body, yes, no, third, destructive })
}

pub(super) fn private(name: &str) -> Content {
    Content {
        title: put("Make '{0}' private?", name),
        body: t("Only you and people you invite will be able to view your playlist.").into(),
        yes: "Make private",
        no: Some("Cancel"),
        third: None,
        destructive: false,
    }
}

/// What was clicked.
pub(super) enum Answer {
    Yes,
    Third,
    No,
}

impl Content {
    /// Room for all its buttons beside each other, in every language.
    pub fn width(&self, ui: &mut Ui, v: &View) -> f32 {
        let third = self.third.as_ref().map(|(label, _)| *label);
        let others = [third, self.no].into_iter().flatten().map(|label| (label, 40.));
        let all =
            others.chain([(self.yes, 64.)]).map(|(label, more)| v.text(ui, t(label), Text::BodyBold).size.x + more);
        (all.sum::<f32>() + 64.).ceil().max(420.)
    }

    pub fn height(&self, ui: &mut Ui, v: &View) -> f32 {
        let title = v.wrapped(ui, &self.title, Text::TitleSmall, 356.0, 4);
        let body = if self.body.is_empty() {
            0.0
        } else {
            self.words(ui, v, Rect::from_min_size(Vec2::ZERO, vec2(356., 0.)), false) + 8.0
        };
        64.0 + title.size.y + body + 24.0 + 48.0
    }

    /// The text below the title, the words between two signs bold. Returns its height.
    fn words(&self, ui: &mut Ui, v: &View, room: Rect, paint: bool) -> f32 {
        if !self.body.contains(BOLD) {
            let body = v.wrapped(ui, &self.body, Text::Small, room.width(), 5);
            if paint {
                ui.painter().text(room.min, &body, LIGHT.text);
            }
            return body.size.y;
        }
        let mut at = Vec2::ZERO;
        let mut line = 0.;
        // A space at the end of a line has no width of its own.
        let space = v.text(ui, "n n", Text::Small).size.x - v.text(ui, "nn", Text::Small).size.x;
        for (i, part) in self.body.split(BOLD).enumerate() {
            let style = if i % 2 == 1 { Text::SmallBold } else { Text::Small };
            for word in crate::words::pieces(part) {
                let end = v.text(ui, word.trim_end(), style).size.x;
                if at.x > 0. && at.x + end > room.width() {
                    at = vec2(0., at.y + line);
                }
                let shown = v.fit(ui, word, style, room.width());
                line = shown.size.y;
                if paint {
                    ui.painter().text(room.min + at, &shown, LIGHT.text);
                }
                at.x += end + if word.ends_with(' ') { space } else { 0. };
            }
        }
        at.y + line
    }

    pub fn draw(&self, ui: &mut Ui, v: &mut View, area: Rect, fresh: bool) {
        match self.answer(ui, v, area, fresh) {
            Some(Answer::Yes) if v.app.dialog == Some(Dialog::UnsavedTheme) => v.act(Action::LeaveTheme { save: true }),
            Some(Answer::Yes) => v.act(Action::Confirmed),
            Some(Answer::Third) => v.actions.extend(self.third.as_ref().map(|(_, action)| action.clone())),
            Some(Answer::No) => v.act(Action::ShowDialog(None)),
            None => {}
        }
    }

    pub fn answer(&self, ui: &mut Ui, v: &mut View, area: Rect, fresh: bool) -> Option<Answer> {
        let inner = area.shrink(32.0);
        let heading = v.wrapped(ui, &self.title, Text::TitleSmall, inner.width(), 4);
        ui.painter().text(inner.min, &heading, LIGHT.text);
        if !self.body.is_empty() {
            let below = Rect { min: inner.min + vec2(0., heading.size.y + 8.), max: inner.max };
            self.words(ui, v, below, true);
        }
        let mut right = inner.max.x;
        let third = self.third.as_ref().map(|(label, _)| *label);
        for (answer, label) in [(Answer::Yes, Some(self.yes)), (Answer::Third, third), (Answer::No, self.no)] {
            let Some(label) = label else { continue };
            let yes = matches!(answer, Answer::Yes);
            let layout = v.text(ui, t(label), Text::BodyBold);
            let width = layout.size.x + if yes { 64.0 } else { 32.0 };
            let r = rect(right - width, inner.max.y - 48.0, width, 48.0);
            let id = match answer {
                Answer::Third => ui.make_id("confirm-third"),
                _ => ui.make_id(("confirm", yes)),
            };
            ui.focusable(id);
            if fresh && yes {
                ui.ctx.set_focus(Some(id));
            }
            let hit = ui.interact(id, r, Sense::Click);
            let colors = if !yes {
                *LIGHT
            } else if self.destructive {
                NEGATIVE
            } else {
                *ACCENT
            };
            let shown = widgets::grown(ui, &hit, r);
            let scale = shown.height() / r.height();
            let corner = Corner::Circular(shown.height() / 2.);
            let opacity = ui.opacity;
            if hit.held {
                ui.opacity *= PRESSED;
            }
            if yes {
                let back = if hit.held {
                    colors.press
                } else if hit.hovered {
                    colors.highlight
                } else {
                    colors.base
                };
                ui.painter().fill(shown, corner, back);
            }
            ui.painter().text_centered(shown, &layout, colors.text, scale);
            ui.opacity = opacity;
            if ui.ctx.shows_focus(id) {
                ui.painter().stroke(shown.expand(3.0), corner, 2.0, LIGHT.text);
            }
            v.mark(ui, label, r);
            if hit.clicked
                || (hit.focused && !fresh && (ui.ctx.input.take_key(Key::Enter) || ui.ctx.input.take_key(Key::Space)))
            {
                return Some(answer);
            }
            right -= width + 8.0;
        }
        None
    }
}
