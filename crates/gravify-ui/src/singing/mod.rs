//! Our place for lyrics. Behaviour: `docs/spec/lyrics.md`, "Our lyrics". The page of the official client is
//! [`crate::pages::lyrics`].
mod lines;
pub(crate) mod place;
pub(crate) mod score;

use crate::extensions::stage;
use crate::pages::translation;
use crate::theme;
use crate::view::View;
use crate::widgets;
use crate::words::t;
use gravify_model::{Lyrics, Track, UriKind};
use gravify_state::{Action, Failure, Query};
use rust_glass::prelude::*;

/// Where the lines are shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Host {
    Stage,
    /// In the panel on the right. A closed one does not answer to the wheel, which moves the panel.
    Card {
        open: bool,
    },
    Mini,
}

impl Host {
    /// A closed card: how much of the place for its lines dissolves at the bottom, how much there is above it, and how much
    /// stays empty below the last line.
    const CLOSED_FADE: f32 = 48.;
    const CLOSED_TOP: f32 = 12.;
    const CLOSED_END: f32 = 16.;
    /// High enough for a line of two rows and the one after it.
    const CLOSED: f32 = 216.;
    /// What of that is around the lines.
    pub(crate) const AROUND: f32 = 54.;
    /// How high a closed card is. Larger lines need more rows too.
    pub(crate) fn closed(scale: f32) -> f32 {
        Self::AROUND + ((Self::CLOSED - Self::AROUND) * scale.max(1.).powi(2)).round()
    }
    /// It follows the place. `scale` is what the user wants on top of that.
    fn size(self, area: Vec2, scale: f32) -> f32 {
        let size = match self {
            Host::Stage => (area.x * 0.055).min(area.y * 0.075).clamp(20., 60.),
            Host::Card { .. } => (area.x * 0.08).clamp(18., 26.),
            Host::Mini => (area.x * 0.07).min(area.y * 0.1).clamp(15., 26.),
        };
        (size * scale).round()
    }
    fn scrolls(self) -> bool {
        self != Host::Card { open: false }
    }
    /// How far the lines dissolve at the upper and the lower edge.
    fn fades(self, height: f32) -> [f32; 2] {
        match self {
            // The buttons stand over the upper edge.
            Host::Stage => [(height * 0.16).max(120.).min(height * 0.3), height * 0.2],
            _ => [height * 0.12, height * 0.16],
        }
    }
}

/// `colors` are the ground, about as it is behind the lines, and the ink.
pub(crate) fn lines(ui: &mut Ui, v: &mut View, track: &Track, words: &Lyrics, host: Host, colors: [Color; 2]) {
    let translated = translation::lines(v, track);
    lines::draw(ui, v, track, words, host, colors, translated);
}

/// The lines, or what is to say when there are none. The room behind them is drawn already.
pub(crate) fn page(ui: &mut Ui, v: &mut View, host: Host, colors: [Color; 2]) {
    let _cover = theme::enter(theme::Region::Media);
    let (area, ink) = (ui.available(), colors[1]);
    if v.app.player.playing.is_none() {
        return say(ui, v, "Nothing is playing. Start a song to see its lyrics.", "lyrics-nothing", ink);
    }
    let track = v.app.player.playing.as_ref().and_then(|now| now.item.as_track());
    let Some(track) = track.filter(|t| t.uri.kind() == UriKind::Track) else {
        return say(ui, v, "Looks like we don't have the lyrics for this song.", "lyrics-unavailable", ink);
    };
    v.act(Action::Want(Query::NowPlaying(track.uri.clone())));
    v.act(Action::Want(Query::Lyrics(track.uri.clone())));
    if let Some(next) = v.app.player.upcoming().first().filter(|n| n.item.uri().kind() == UriKind::Track) {
        v.act(Action::Want(Query::Lyrics(next.item.uri().clone())));
    }
    match v.app.store.lyrics.view(&track.uri) {
        gravify_state::View::Waiting => {
            widgets::loading(ui, v);
            v.mark(ui, "loadingIcon", area);
        }
        gravify_state::View::Failed(why) if why != Failure::NotFound => {
            say(ui, v, "Couldn't load the lyrics for this song. Try again later.", "lyrics-error", ink)
        }
        gravify_state::View::Ready(words) if !words.lines.is_empty() => {
            if words.lines.iter().all(|l| score::is_pause(&l.words)) {
                say(ui, v, "Instrumental", "lyrics-instrumental", ink);
            } else {
                // The button below stands on the lines, not after them.
                ui.in_rect("lines", area, |ui| lines(ui, v, track, words, host, colors));
                if host == Host::Stage {
                    translation::pill(ui, v, track, words);
                }
            }
        }
        _ => say(ui, v, "Looks like we don't have the lyrics for this song.", "lyrics-unavailable", ink),
    }
    if host == Host::Stage {
        // Without lyrics too: another source may have them.
        stage::controls(ui, v, track, v.app.store.lyrics.view(&track.uri).ready());
    }
}

fn say(ui: &mut Ui, v: &mut View, words: &'static str, mark: &str, ink: Color) {
    let a = ui.available();
    let size = (a.width() * 0.05).clamp(16., 32.);
    let style = theme::verse(size, true).wrap((a.width() - 32.).max(1.)).align(TextAlign::Center);
    let layout = ui.layout_text(t(words), &style);
    ui.painter().text_centered(a, &layout, ink, 1.);
    v.mark(ui, mark, a);
}
