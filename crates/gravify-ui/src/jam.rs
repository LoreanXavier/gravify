//! A Jam has a panel of its own. The queue, the strip below the player and the top bar lead to it.
use crate::{
    theme::{self, Text, DARK, ELEVATED, FRAME, GREEN, RAISED, TEXT_NEGATIVE},
    widgets::{self, Fill, Shape, Size},
    words::{put, t},
    Icon, View,
};
use gravify_model::{
    jam::{Invite, Member, Session, Tier, Token},
    Image, ImageSet, Uri, UriKind,
};
use gravify_state::{
    jam::{Intent, Prompt, TogetherFile, TogetherLink},
    settings::{Switch, TOGETHER_SENTENCE, TOGETHER_SHORT, TOGETHER_TITLE},
    Action, Command, RightPanel, Setting,
};
use qrcodegen::{QrCode, QrCodeEcc};
use rust_glass::{prelude::*, text::TextAlign};

/// The room beside everything in the panel, and inside of its cards.
const SIDE: f32 = 16.;
/// The white square with the code.
const CODE: f32 = 124.;

fn button(ui: &mut Ui, v: &mut View, at: Vec2, label: &'static str, mark: &'static str, fill: Fill) -> bool {
    let r = widgets::button(ui, v, mark, at, t(label), fill, Size::Small);
    v.mark(ui, mark, r.rect);
    r.clicked
}
fn name(m: &Member) -> &str {
    if m.anonymous || m.name.is_empty() {
        t("Guest")
    } else {
        &m.name
    }
}
fn face(ui: &mut Ui, v: &mut View, m: &Member, center: Vec2, d: f32) {
    let a = Rect::from_center_size(center, Vec2::splat(d));
    // The ring keeps those who overlap apart.
    ui.painter().fill(a.expand(1.5), d, DARK.base);
    let images = m
        .image
        .as_ref()
        .filter(|_| !m.anonymous)
        .map(|url| ImageSet::from_vec(vec![Image::new(url.clone(), None, None)]))
        .unwrap_or_default();
    widgets::picture(ui, v, a, &images, UriKind::User, Shape::Round);
}
fn width_of_faces(s: &Session, d: f32) -> f32 {
    d * (1. + 0.74 * (s.members.len().clamp(1, 4) - 1) as f32)
}
fn faces(ui: &mut Ui, v: &mut View, s: &Session, a: Rect, d: f32) {
    let mut x = a.min.x + d / 2.;
    for m in s.members.iter().take(3) {
        face(ui, v, m, vec2(x, a.center().y), d);
        x += d * 0.74;
    }
    if s.members.len() > 3 {
        let badge = Rect::from_center_size(vec2(x, a.center().y), Vec2::splat(d));
        ui.painter().fill(badge, d, ELEVATED.highlight);
        let label = v.fit(ui, &format!("+{}", s.members.len() - 3), Text::MarginalBold, d);
        ui.painter().text_centered(badge, &label, DARK.text, 1.);
    }
}
fn hit(ui: &mut Ui, v: &mut View, a: Rect, mark: &'static str, label: &str) -> bool {
    let id = ui.make_id(mark);
    ui.focusable(id);
    let r = ui.interact(id, a, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Button, a) {
        n.label = label.into();
    }
    ui.focus_ring(id, a, 4.);
    v.mark(ui, mark, a);
    r.clicked
}

pub(crate) fn inline(ui: &mut Ui, v: &mut View, a: Rect, bar: bool) {
    let Some(s) = &v.app.jam.session else { return };
    let title = title(s);
    let d = if bar { 18. } else { 24. };
    let w = width_of_faces(s, d) + 8.;
    let label = v.fit(ui, &title, Text::SmallBold, a.width() - w);
    let mut place = a;
    if bar {
        // In the middle of its strip, in the original at the end of it.
        let wide = w + label.size.x;
        place.min.x = if theme::is_original() { a.max.x - wide } else { a.center().x - wide / 2. }.max(a.min.x);
    }
    faces(ui, v, s, place, d);
    ui.painter().text(
        vec2(place.min.x + w, a.center().y - label.size.y / 2.),
        &label,
        if bar { theme::ACCENT.text } else { DARK.text },
    );
    if hit(ui, v, a, if bar { "connect-bar-jam" } else { "device-picker-jam" }, &title) {
        v.act(Action::Jam(Intent::Show));
    }
}

/// The button of the Jam in the top bar. While one goes on it says so and how many take part.
pub(crate) fn top_width(ui: &mut Ui, v: &View) -> f32 {
    match &v.app.jam.session {
        Some(s) => 46. + v.text(ui, &s.members.len().to_string(), Text::SmallBold).size.x,
        // The original has none, it shows one only while there is something to come back to.
        None if theme::is_original() || v.app.jam.tier == Tier::None => 0.,
        None => 32.,
    }
}
pub(crate) fn top(ui: &mut Ui, v: &mut View, a: Rect) {
    let session = v.app.jam.session.clone();
    let open = v.app.panels.right_panel.open() == Some(RightPanel::Jam);
    let enabled = !v.app.panels.right_panel.is_locked();
    let tip = session.as_deref().map_or(t("Jam").to_owned(), title);
    let r = crate::shell::hit(ui, v, "jam-button", a, enabled, &tip);
    let at = vec2(a.min.x + 16., a.center().y);
    if let Some(s) = session {
        let colors = *theme::ACCENT;
        let lit = crate::hover::fade(ui.ctx, r.id, r.hovered);
        ui.painter().fill(a, 16., colors.base.lerp(colors.highlight, lit));
        ui.painter().icon(at + vec2(2., 0.), 16., Icon::Jam, colors.text);
        let many = v.text(ui, &s.members.len().to_string(), Text::SmallBold);
        ui.painter().text(vec2(a.min.x + 32., a.center().y - many.size.y / 2.), &many, colors.text);
    } else {
        ui.painter().icon(at, 16., Icon::Jam, crate::shell::ink(&r, open, enabled));
    }
    if open {
        crate::shell::dot(ui, a);
    }
    if r.clicked {
        v.act(Action::RightButton { panel: RightPanel::Jam, same_subject: true });
        ui.ctx.set_focus(Some(if open { r.id } else { Id::new("right") }));
    }
}

struct Code {
    token: Token,
    size: i32,
    runs: Vec<(i32, i32, i32)>,
}
fn qr(ui: &mut Ui, v: &mut View, token: &Token, center: Vec2) {
    let key = ui.make_id("jam-qr");
    let old = ui.ctx.take::<Option<Code>>(key);
    let code = if let Some(old) = old.filter(|c| c.token == *token) {
        old
    } else {
        let Ok(qr) = QrCode::encode_text(&token.link(), QrCodeEcc::Low) else { return };
        let size = qr.size();
        let mut runs = vec![];
        for y in 0..size {
            let mut start = None;
            for x in 0..=size {
                if x < size && qr.get_module(x, y) {
                    start.get_or_insert(x);
                } else if let Some(first) = start.take() {
                    runs.push((first, y, x));
                }
            }
        }
        Code { token: token.clone(), size, runs }
    };
    // Cameras expect dark on light.
    let _plain = theme::enter(theme::Region::Original);
    let frame = Rect::from_center_size(center, Vec2::splat(CODE));
    ui.painter().fill(frame, *theme::radius::PANEL, DARK.text);
    let origin = frame.min + Vec2::splat(12.);
    let ppp = ui.ctx.pixels_per_point;
    let snap = |start: f32, n: i32| ((start + n as f32 * 100. / code.size as f32) * ppp).round() / ppp;
    let mut painter = ui.painter();
    for &(x, y, end) in &code.runs {
        let (left, top) = (snap(origin.x, x), snap(origin.y, y));
        painter.fill(rect(left, top, snap(origin.x, end) - left, snap(origin.y, y + 1) - top), 0., *FRAME);
    }
    v.mark(ui, "jam-qr-code", frame);
    ui.ctx.set(key, Some(code));
}
fn switch(ui: &mut Ui, v: &mut View, id: &'static str, label: &'static str, on: bool, action: Intent) {
    let a = ui.allocate(vec2(ui.available_width(), 52.)).shrink2(vec2(16., 0.));
    let label = t(label);
    let text = v.wrapped(ui, label, Text::Small, a.width() - 40., 2);
    ui.painter().text(vec2(a.min.x, a.center().y - text.size.y / 2.), &text, DARK.text);
    let right = vec2(a.max.x, a.center().y);
    if ui.add_enabled(!v.app.jam.busy() && v.app.online, |ui| widgets::toggle(ui, v, id, right, on)) {
        v.act(Action::Jam(action));
    }
    ui.ctx.access_label(ui.make_id(id), label);
    v.mark(ui, id, rect(right.x - 28., right.y - 8., 28., 16.));
}
/// Devices in the room, in the list of devices.
pub(crate) fn devices(ui: &mut Ui, v: &mut View) {
    if v.app.jam.session.is_some() {
        let a = ui.allocate(vec2(ui.available_width(), 44.)).shrink2(vec2(SIDE, 0.));
        inline(ui, v, a, false);
    }
    nearby(ui, v);
}
fn nearby(ui: &mut Ui, v: &mut View) {
    if let Some(on) = v.app.jam.broadcast.enabled {
        switch(ui, v, "jam.broadcasting", "Auto-invite people nearby to a Jam", on, Intent::Broadcast(!on));
    }
    for n in v.app.jam.broadcast.nearby.iter() {
        if !v.app.online || v.app.jam.session.as_ref().is_some_and(|s| s.device == n.device) {
            continue;
        }
        let a = ui.allocate(vec2(ui.available_width(), 56.)).shrink2(vec2(SIDE, 0.));
        ui.painter().icon(vec2(a.min.x + 12., a.center().y), 20., Icon::Jam, *GREEN);
        let text = v.fit(ui, &n.name, Text::SmallBold, a.width() - 38.);
        ui.painter().text(a.min + vec2(34., 8.), &text, DARK.text);
        v.write(ui, a.min + vec2(34., 28.), t("Join Jam"), Text::Small, DARK.subdued);
        let clicked = ui.in_rect(&n.device, a, |ui| hit(ui, v, a, "jam-nearby", &n.name));
        if clicked {
            v.act(Action::Jam(Intent::Nearby(n.clone())));
        }
    }
}
pub(crate) fn host_name(v: &View) -> String {
    v.app.jam.session.as_ref().and_then(|s| s.owner()).map_or(t("Guest"), name).into()
}
fn title(s: &Session) -> String {
    put("{0}’s Jam", s.owner().map_or(t("Guest"), name))
}
fn people(s: &Session) -> String {
    crate::words::count("{0} person", "{0} people", s.members.len() as u64)
}
/// Above the queue: whose Jam it is, and the way to everything else of it.
pub(crate) fn header(ui: &mut Ui, v: &mut View) {
    let Some(s) = &v.app.jam.session else { return };
    let card = ui.allocate(vec2(ui.available_width(), 56.)).shrink2(vec2(SIDE, 0.));
    let over = ui.pointer_in(card);
    ui.painter().fill(card, *theme::radius::PANEL, if over { RAISED.highlight } else { RAISED.base });
    let d = 32.;
    let x = card.min.x + 12.;
    faces(ui, v, s, rect(x, card.min.y, card.width(), card.height()), d);
    let x = x + width_of_faces(s, d) + 12.;
    let end = card.max.x - 36.;
    let who = v.fit(ui, &title(s), Text::SmallBold, end - x);
    ui.painter().text(vec2(x, card.min.y + 9.), &who, DARK.text);
    let many = v.fit(ui, &people(s), Text::Small, end - x);
    ui.painter().text(vec2(x, card.min.y + 28.), &many, DARK.subdued);
    let sign = if over { DARK.text } else { DARK.subdued };
    ui.painter().icon(vec2(card.max.x - 20., card.center().y), 16., Icon::ChevronRight, sign);
    if hit(ui, v, card, "jam-avatars", &title(s)) {
        v.act(Action::Jam(Intent::Show));
    }
}

/// What the panel keeps while it is open.
#[derive(Default)]
pub(crate) struct Local {
    link: String,
    /// The text in the field was not the link of a Jam.
    wrong: bool,
    /// All is shown of what the own connection does.
    told: bool,
}

/// The place of everything about a Jam: to start one, to join with a link, and the one that goes on.
pub(crate) fn panel(ui: &mut Ui, v: &mut View) {
    let head = crate::panel::header(ui, v, "");
    let session = v.app.jam.session.clone();
    let name = session.as_deref().map_or(t("Jam").to_owned(), title);
    let name = v.fit(ui, &name, Text::BodyBold, head.width() - SIDE - 56.);
    ui.painter().text(head.min + vec2(SIDE, 21.), &name, DARK.text);
    let area = ui.available();
    let Some(s) = session else {
        return ScrollArea::new().id("jam").show(ui, |ui| {
            ui.spacing = 0.;
            alone(ui, v);
        });
    };
    // The way out stays in its place however many take part.
    let foot = rect(area.min.x, area.max.y - 64., area.width(), 64.);
    let rest = Rect { min: area.min, max: vec2(area.max.x, foot.min.y) };
    ui.in_rect("jam-body", rest, |ui| {
        ScrollArea::new().id("jam").show(ui, |ui| {
            ui.spacing = 0.;
            together(ui, v, &s);
        });
    });
    let (label, ask) = if s.host { ("End Jam", Prompt::End) } else { ("Leave Jam", Prompt::Leave) };
    let place = rect(foot.min.x + SIDE, foot.min.y + 16., foot.width() - 2. * SIDE, 32.);
    if wide(ui, v, place, label, "jam-end", Fill::Outline) {
        v.act(Action::Jam(Intent::Ask(ask)));
    }
}
fn wide(ui: &mut Ui, v: &mut View, place: Rect, label: &'static str, mark: &'static str, fill: Fill) -> bool {
    let r = widgets::button_in(ui, v, mark, place, t(label), fill, Size::Small);
    v.mark(ui, mark, r.rect);
    r.clicked
}
fn middle(ui: &mut Ui, v: &View, text: &str, style: Text, width: f32) -> std::rc::Rc<rust_glass::text::TextLayout> {
    ui.layout_text(text, &style.style(v.narrow).wrap(width).align(TextAlign::Center))
}
fn card(ui: &mut Ui, height: f32) -> Rect {
    let card = ui.allocate(vec2(ui.available_width(), height)).shrink2(vec2(SIDE, 0.));
    ui.painter().fill(card, *theme::radius::PANEL, RAISED.base);
    card
}

fn alone(ui: &mut Ui, v: &mut View) {
    let jam = &v.app.jam;
    let inner = ui.available_width() - 4. * SIDE;
    let can = jam.tier == Tier::Premium;
    let words = if !v.app.online {
        t("Not available while you're offline.")
    } else {
        match jam.tier {
            Tier::Premium => t("Invite others to your Jam, and listen together from anywhere."),
            Tier::Free => t("Starting a Jam needs Premium. With a link you can join one."),
            Tier::None => t("A Jam is not available for this account."),
        }
    };
    let text = middle(ui, v, words, Text::Small, inner);
    let high = 16. + 64. + 12. + text.size.y + if can { 16. + 32. } else { 0. } + 16.;
    let a = card(ui, high);
    pair(ui, vec2(a.center().x, a.min.y + 16. + 32.));
    let y = a.min.y + 92.;
    ui.painter().text_centered(rect(a.min.x, y, a.width(), text.size.y), &text, DARK.subdued, 1.);
    if can {
        let place = rect(a.min.x + SIDE, a.max.y - 48., a.width() - 2. * SIDE, 32.);
        let free = jam.can_start(v.app.online);
        if ui.add_enabled(free, |ui| wide(ui, v, place, "Start a Jam", "Start a Jam", Fill::Green)) {
            v.act(Action::Jam(Intent::Start(None)));
        }
    }
    ui.space(16.);
    if jam.tier != Tier::None {
        join(ui, v);
        ui.space(8.);
    }
    nearby(ui, v);
}
/// Two of them, who listen together.
fn pair(ui: &mut Ui, center: Vec2) {
    if !theme::grave().nods {
        return ui.painter().icon(center, 48., Icon::Jam, *GREEN);
    }
    for (side, lean) in [(-1., 2.), (1., -12.)] {
        let pose = widgets::Pose { lean, look: -1.5 * side, ..Default::default() };
        widgets::whole_grave(&mut ui.painter(), center + vec2(30. * side, 0.), 64., &pose, 0., *GREEN, *FRAME);
    }
}
/// A link that was pasted is used at once. One that is typed waits for the button or Enter.
fn join(ui: &mut Ui, v: &mut View) {
    let mut local = std::mem::take(&mut v.local.jam);
    let words = if local.wrong { t("This is not the link of a Jam.") } else { t("Paste the link you were sent.") };
    let text = v.wrapped(ui, words, Text::Small, ui.available_width() - 4. * SIDE, 3);
    let a = card(ui, 16. + 22. + 4. + text.size.y + 12. + 40. + 16.);
    let at = a.min + Vec2::splat(SIDE);
    v.write(ui, at, t("Join a Jam"), Text::BodyBold, DARK.text);
    ui.painter().text(at + vec2(0., 26.), &text, if local.wrong { *TEXT_NEGATIVE } else { DARK.subdued });
    let button = widgets::button_size(ui, v, t("Join"), Fill::White, Size::Small).x;
    let field = rect(at.x, a.max.y - 56., a.max.x - SIDE - button - 8. - at.x, 40.);
    let before = local.link.len();
    let r = widgets::field(ui, v, "jam-link", field, &mut local.link, t("Link"), widgets::Field::Text);
    v.mark(ui, "jam-link", field);
    let more = local.link.len().saturating_sub(before);
    if local.link.len() != before {
        local.wrong = false;
    }
    let link = local.link.trim();
    let invite = Invite::parse(link);
    let enter = r.focused && ui.ctx.input.key(rust_glass::input::Key::Enter);
    let place = rect(field.max.x + 8., field.center().y - 16., button, 32.);
    let ready = !link.is_empty() && v.app.online && !v.app.jam.busy();
    let pressed = ui.add_enabled(ready, |ui| wide(ui, v, place, "Join", "jam-join", Fill::White));
    if ready && (pressed || enter || more > 8) {
        match invite {
            Some(invite) => {
                local.link.clear();
                v.act(Action::Jam(Intent::Open(invite)));
            }
            None => local.wrong = true,
        }
    }
    v.local.jam = local;
}

fn together(ui: &mut Ui, v: &mut View, s: &Session) {
    let width = ui.available_width();
    if let Some(token) = s.token.as_ref().filter(|_| s.capabilities.invite) {
        let words = t("On a phone the link opens Spotify. In gravify, your friends paste it in this panel.");
        // The question below needs the room, so that the members stay in sight.
        let text = (!(s.remote && asks(v))).then(|| middle(ui, v, words, Text::Small, width - 4. * SIDE));
        let high = text.as_ref().map_or(0., |text| 12. + text.size.y);
        let a = card(ui, 16. + CODE + high + 16. + 32. + 16.);
        if a.intersects(&ui.clip) {
            qr(ui, v, token, vec2(a.center().x, a.min.y + 16. + CODE / 2.));
            if let Some(text) = text {
                let y = a.min.y + 28. + CODE;
                ui.painter().text_centered(rect(a.min.x, y, a.width(), text.size.y), &text, DARK.subdued, 1.);
            }
            let place = rect(a.min.x + SIDE, a.max.y - 48., a.width() - 2. * SIDE, 32.);
            if wide(ui, v, place, "Copy link", "jam-copy", Fill::White) {
                v.act(Action::Jam(Intent::Copy));
            }
        }
        ui.space(8.);
    }
    if s.capabilities.manage {
        let only = Intent::QueueOnly(!s.queue_only);
        switch(ui, v, "queueOnlyMode", "Let others change what's playing", !s.queue_only, only);
    }
    if s.remote {
        ui.space(8.);
        connection(ui, v);
    }
    members(ui, v, s);
}
/// What goes on between the gravify of the host and that of a guest.
fn said(v: &View) -> Vec<String> {
    let host = host_name(v);
    let now = &v.app.jam.together;
    let link = match now.link {
        TogetherLink::Off => return Vec::new(),
        TogetherLink::Looking => t("Looking for the gravify of the host").into(),
        TogetherLink::Host => t("Connected with the gravify of the host").into(),
        TogetherLink::Guests(0) => t("No guest with gravify is connected yet").into(),
        TogetherLink::Guests(n) => crate::words::count(
            "{0} guest with gravify is connected",
            "{0} guests with gravify are connected",
            n as u64,
        ),
        TogetherLink::OtherVersion => t("The host has another version of gravify. Update both to connect them.").into(),
        TogetherLink::TwoHosts => {
            t("Two people say they are the host. gravify can't tell who is right, and connects with neither.").into()
        }
    };
    let file = now.file.map(|file| match file {
        TogetherFile::Comes(part) => put("Waiting for the host's file: {0}", &crate::words::percent(part)),
        TogetherFile::Slow => t("The connection is too slow for the host's file. You go on with the next song.").into(),
        TogetherFile::Useless => t("The host's file can't be played here. You go on with the next song.").into(),
    });
    let tune =
        crate::key_tempo::of_the_host(v).map(|tune| format!("{tune}. {}", put("Set by {0} for this Jam", &host)));
    [Some(link), tune, file].into_iter().flatten().collect()
}
/// Nobody has said yet whether the own connection may be.
fn asks(v: &View) -> bool {
    !v.app.settings.jam_together_asked && !v.app.settings.jam_together
}
/// The way of our own to the others who use gravify. It is asked for once, and can be turned on and off here.
fn connection(ui: &mut Ui, v: &mut View) {
    let set = |v: &mut View, switch, on| v.act(Action::Set(Setting::Switch(switch, on)));
    let (on, asks) = (v.app.settings.jam_together, asks(v));
    let inner = ui.available_width() - 4. * SIDE;
    let (told, more) = (v.local.jam.told, if v.local.jam.told { "Show less" } else { "Show more" });
    let title = v.wrapped(ui, t(TOGETHER_TITLE), Text::SmallBold, inner - if asks { 0. } else { 44. }, 3);
    // All of it stays within reach, also after the answer.
    let about = match (told, asks) {
        (true, _) => Some(TOGETHER_SENTENCE),
        (false, asks) => asks.then_some(TOGETHER_SHORT),
    };
    let mut lines = if asks { Vec::new() } else { said(v) };
    lines.extend(about.map(|about| t(about).to_owned()));
    let lines: Vec<_> = lines.iter().map(|l| v.wrapped(ui, l, Text::Small, inner, 20)).collect();
    let text: f32 = lines.iter().map(|l| l.size.y + 6.).sum();
    let a = card(ui, 16. + title.size.y + text + 24. + if asks { 10. + 32. + 16. } else { 18. });
    let at = a.min + Vec2::splat(SIDE);
    ui.painter().text(at, &title, DARK.text);
    let mut y = at.y + title.size.y + 6.;
    for line in &lines {
        ui.painter().text(vec2(at.x, y), line, DARK.subdued);
        y += line.size.y + 6.;
    }
    v.mark(ui, "jam-together", a);
    let all = widgets::signed_link(ui, v, "jam-together-more", vec2(at.x, y), None, t(more), inner, DARK.subdued);
    v.mark(ui, "jam-together-more", all.rect);
    if all.clicked {
        v.local.jam.told = !told;
    }
    if asks {
        let (gap, high) = (8., a.max.y - 48.);
        let half = (inner - gap) / 2.;
        if wide(ui, v, rect(at.x, high, half, 32.), "Not now", "jam-together-no", Fill::Outline) {
            set(v, Switch::JamTogetherAsked, true);
            v.local.jam.told = false;
        }
        if wide(ui, v, rect(at.x + half + gap, high, half, 32.), "Turn on", "jam-together-yes", Fill::White) {
            set(v, Switch::JamTogetherAsked, true);
            set(v, Switch::JamTogether, true);
            v.local.jam.told = false;
        }
        return;
    }
    let right = vec2(a.max.x - SIDE, at.y + title.size.y / 2.);
    v.mark(ui, "jam-together-switch", rect(right.x - 32., right.y - 8., 32., 16.));
    if widgets::toggle(ui, v, "jam-together-switch", right, on) {
        set(v, Switch::JamTogether, !on);
    }
    ui.ctx.access_label(ui.make_id("jam-together-switch"), t(TOGETHER_TITLE));
}
fn members(ui: &mut Ui, v: &mut View, s: &Session) {
    let width = ui.available_width();
    let top = ui.allocate(vec2(width, 48.)).shrink2(vec2(SIDE, 0.));
    let many = people(s);
    let end = top.max.x - v.text(ui, &many, Text::Small).size.x;
    let label = v.fit(ui, t("In this Jam"), Text::BodyBold, end - 12. - top.min.x);
    ui.painter().text(top.min + vec2(0., 17.), &label, DARK.text);
    v.write(ui, vec2(end, top.min.y + 19.), &many, Text::Small, DARK.subdued);
    let area = ui.allocate(vec2(width, 56. * s.members.len() as f32));
    let first = ((ui.clip.min.y - area.min.y).max(0.) / 56.) as usize;
    let end = (((ui.clip.max.y - area.min.y).max(0.) / 56.).ceil() as usize).min(s.members.len());
    for (i, m) in s.members.iter().enumerate().take(end).skip(first) {
        let a = rect(area.min.x + 8., area.min.y + i as f32 * 56., width - 16., 56.);
        let id = ui.make_id(("member", &m.id));
        let clickable = !m.anonymous && !m.username.is_empty();
        if clickable {
            ui.focusable(id);
        }
        let room = rect(a.min.x, a.min.y, a.width() - 40., 56.);
        let r = ui.interact(id, room, if clickable { Sense::Click } else { Sense::Hover });
        v.mark(ui, "jam-member", r.rect);
        let over = ui.pointer_in(a);
        let rows = ui.make_id("jam-members");
        crate::hover::row(ui, rows, a, over, *theme::radius::CARD, RAISED.base);
        face(ui, v, m, vec2(a.min.x + 28., a.center().y), 40.);
        let text = v.fit(ui, name(m), Text::SmallBold, a.width() - 104.);
        let host = m.id == s.owner;
        ui.painter().text(a.min + vec2(60., if host { 9. } else { 18. }), &text, DARK.text);
        if host {
            v.write(ui, a.min + vec2(60., 28.), t("Host"), Text::Small, DARK.subdued);
        }
        if clickable {
            let uri = Uri::user(&m.username);
            v.menu_on(ui, &r, &uri, name(m), None);
            if r.clicked {
                v.act(Action::Open(uri));
            }
        }
        if s.capabilities.remove && !host && !m.current {
            let remove = widgets::icon_button(
                ui,
                v,
                ("remove", &m.id),
                vec2(a.max.x - 24., a.center().y),
                Icon::MinusCircle,
                16.,
                false,
                !v.app.jam.busy(),
                &put("Remove {0} from this Jam", name(m)),
            );
            v.mark(ui, "jam-remove", remove.rect);
            if remove.clicked {
                v.act(Action::Jam(Intent::Ask(Prompt::Remove(m.id.clone()))));
            }
        }
    }
    if s.capabilities.remove && s.members.len() > 1 {
        let a = ui.allocate(vec2(width, 48.)).shrink2(vec2(SIDE, 8.));
        if wide(ui, v, a, "Remove all guests", "jam-remove-all", Fill::Outline) {
            v.act(Action::Jam(Intent::RemoveAll));
        }
    }
    let note = t("People in the Jam can see your username and profile picture.");
    let text = v.wrapped(ui, note, Text::Marginal, width - 2. * SIDE, 3);
    let a = ui.allocate(vec2(width, text.size.y + 24.));
    ui.painter().text(a.min + vec2(SIDE, 8.), &text, DARK.subdued);
}
pub(crate) fn prompt(ui: &mut Ui, v: &mut View, a: Rect, prompt: &Prompt) {
    let jam = &v.app.jam;
    let host = jam.preview.as_ref().and_then(|s| s.owner()).map_or(t("Guest"), name);
    let mut at = a.min + Vec2::splat(28.);
    let mut confirm = t("Got it");
    let mut cancel = false;
    let mut body = t("");
    let title = match prompt {
        Prompt::Join => {
            if let Some(s) = &jam.preview {
                faces(ui, v, s, rect(at.x, at.y, 160., 56.), 52.);
            }
            at.y += 72.;
            cancel = true;
            confirm = if jam.remote && jam.tier == Tier::Free { t("Explore Premium") } else { t("Join") };
            put("Join {0}’s Jam", host)
        }
        Prompt::Joined => {
            body = t("You can play specific tracks, add to the Queue, and reorder songs while in the Jam.");
            put("You're now sharing control of {0}'s Jam", host)
        }
        Prompt::End => {
            cancel = true;
            confirm = t("End Jam");
            body = t("You'll no longer be listening together.");
            t("Are you sure you want to end the Jam for everyone?").into()
        }
        Prompt::Leave => {
            cancel = true;
            confirm = t("Leave Jam");
            body = t("You'll no longer be listening together, and your Queue will be cleared.");
            t("Are you sure you want to leave the Jam?").into()
        }
        Prompt::Remove(id) => {
            cancel = true;
            confirm = t("Remove");
            let guest =
                jam.session.as_ref().and_then(|s| s.members.iter().find(|m| m.id == *id)).map_or(t("Guest"), name);
            put("Are you sure you want to remove {0} from the Jam?", guest)
        }
        Prompt::Ended => {
            body = t("You're no longer listening together, and the Queue has been cleared.");
            t("The host has ended the Jam").into()
        }
        Prompt::Full => {
            body = t("This Jam has the max amount of listeners right now. Try joining later, or start your own Jam.");
            t("This Jam is full").into()
        }
        Prompt::Error => {
            body = t("Wait a moment and try again.");
            t("Something went wrong").into()
        }
    };
    let title = v.wrapped(ui, &title, Text::TitleSmall, a.width() - 86., 2);
    ui.painter().text(at, &title, DARK.text);
    at.y += title.size.y + 12.;
    if *prompt == Prompt::Join {
        for remote in [true, false] {
            let option = rect(at.x, at.y, a.width() - 56., 72.);
            let mark = if remote { "jam-remote" } else { "jam-in-person" };
            let label =
                if remote { t("Continue on this computer").to_owned() } else { put("Play from {0}’s speaker", host) };
            if hit(ui, v, option, mark, &label) {
                v.act(Action::Jam(Intent::Mode(remote)));
            }
            let selected = jam.remote == remote;
            let dot = rect(at.x, at.y + 20., 18., 18.);
            ui.painter().stroke(dot, 9., 2., if selected { *GREEN } else { DARK.subdued });
            if selected {
                ui.painter().fill(dot.shrink(4.), 5., *GREEN);
            }
            let text = v.fit(ui, &label, Text::BodyBold, option.width() - 36.);
            ui.painter().text(at + vec2(32., 6.), &text, DARK.text);
            let sub =
                if remote { t("Choose if you're joining remotely") } else { t("Choose if you're joining in person") };
            v.write(ui, at + vec2(32., 30.), sub, Text::Small, DARK.subdued);
            if remote && jam.tier == Tier::Free {
                v.write(ui, at + vec2(option.width() - 68., 30.), t("Premium"), Text::MarginalBold, *GREEN);
            }
            at.y += 72.;
        }
        body=t("People in the Jam will see your username, profile picture, and suggested songs based on your taste profile.");
    }
    let text = v.wrapped(ui, body, Text::Small, a.width() - 56., 3);
    ui.painter().text(at, &text, DARK.subdued);
    let x = a.max.x - 60. - v.text(ui, confirm, Text::SmallBold).size.x;
    let y = a.max.y - 56.;
    let fill = match prompt {
        Prompt::End | Prompt::Leave | Prompt::Remove(_) => Fill::Negative,
        Prompt::Join => Fill::Green,
        _ => Fill::White,
    };
    let submit = ui.add_enabled(!jam.busy(), |ui| button(ui, v, vec2(x, y), confirm, "jam-modal-confirm-button", fill));
    if submit {
        v.act(if cancel { Action::Jam(Intent::Confirm) } else { Action::ShowDialog(None) });
    }
    if cancel {
        let speaker = jam.nearby.as_ref().filter(|n| n.speaker && *prompt == Prompt::Join);
        let label = if speaker.is_some() {
            t("Take over this speaker")
        } else if *prompt == Prompt::Join {
            t("Not now")
        } else {
            t("Cancel")
        };
        let dx = v.text(ui, label, Text::SmallBold).size.x + 24.;
        if button(ui, v, vec2(x - dx, y), label, "jam-modal-cancel", Fill::Plain) {
            if let Some(n) = speaker {
                v.act(Action::Player(Command::TransferTo { device: n.device.clone(), play: None }));
            }
            v.act(Action::ShowDialog(None));
        }
    }
}
