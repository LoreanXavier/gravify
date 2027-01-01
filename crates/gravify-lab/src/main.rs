use gravify_lab::{Lab, Setup, Step};
use gravify_state::RightPanel;
use std::path::{Path, PathBuf};

const HELP: &str = r#"gravify-lab [--page /playlist/x] [--size 1440x900] [--scale 1.25] [--right queue|playing|friends|devices]
            [--right-width 420] [--cinema-lyrics] [--song-panels] [--many-devices] [--nothing-playing] [--update] [--theme nord/Polar] [--language tr] [--extension queue-time]... [--signed-out] [--heard] [--far] [--free] [--open-fonts] [--showcase] [--content folder] [--play album/3@21000] [--film folder] [--film-raw all|0,0,1920,1080] [--sound song.f32] [--steps steps.json] [--png out.png] [--json out.json]

Use --page /miniplayer or append /empty, /remote, /ad, /episode, /video, /lyrics, /queue or /rtl.
Use --frames [nord/Polar] for the 2560x1440 scrolling, menu and navigation benchmark, --look-frames for the theme gravify
while a song plays, --theme-frames while one theme takes the place of another, --lyrics-frames [case] for the lyrics.
For frozen comparisons use --parity <page/state|all> [--size 1440x900] [--offline] or --parity-summary.
Use --update-window out.png [scale] for the small window of an update.
--showcase has the songs and drawn covers of the README, see tools/readme-media.ps1. The step {"film":2} writes every
second frame from there on into the folder of --film, {"film":0} stops, {"theme":"nord/Polar"} changes the theme. A theme can
also be a file: --theme my-theme.json.
--content takes songs and covers from a folder instead: its content.json is described in src/content.rs. --play chooses another song of it, with where it is.
--film-raw writes the pixels of the film to the standard output, four bytes each, of all or of a part of the picture.
{"input":{"at":[300,200],"down":true}} is one frame in which the pointer is there and does this, also "up" and "wheel".
--sound is the playing song, one channel of f32 with 44100 a second: he nods to what the program finds in it. {"listened":[60,80]}
says what was heard of it before.
--open-fonts draws as on a computer without the official client, --signed-out the page to sign in.
--heard gives the playing song a line that shows how loud it was so far and a beat that Grave nods to, --far plays it on another device. {"beat":125} changes that beat, the first nod is now, {"seek":95000} the place.
--free makes the account a free one.
Jam pages: /jam/start, /jam/host, /jam/guest, /jam/one, /jam/many, /jam/members, /jam/nearby, /jam/ended,
 /jam/free, /jam/none, /jam/queue-only and /jam/offline. The own connection: /jam/together- and then asks, host-asks, off,
 looking, guest, host, two, old, file, slow or useless.
Draws a page with made up data. The size is in real pixels. Steps are a list such as
  [{"click":"play-button"},{"hover":[300,200]},{"wheel":3},{"key":"ctrl+Left"},{"wait":200},{"picture":"menu"}]
A picture step writes <out>-<name>.png.
{"tap":"card-image#1"} clicks and stops before the first frame of what that starts, {"frames":3} draws frames of a 60th
of a second, {"point":[300,200]} moves the pointer without waiting, and
{"strip":["open",{"count":9,"every":2,"columns":3,"crop":[0,0,900,600],"shrink":2}]} draws the next ones into one picture."#;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn write(path: &Path, bytes: Vec<u8>) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn run() -> Result<(), String> {
    if std::env::args().nth(1).as_deref() == Some("--frames") {
        return gravify_lab::frames::desktop(std::env::args().nth(2).as_deref());
    }
    if std::env::args().nth(1).as_deref() == Some("--look-frames") {
        return gravify_lab::frames::look();
    }
    if std::env::args().nth(1).as_deref() == Some("--theme-frames") {
        return gravify_lab::frames::themes();
    }
    if std::env::args().nth(1).as_deref() == Some("--update-window") {
        let path = std::env::args().nth(2).ok_or(HELP)?;
        let scale = std::env::args().nth(3).map_or(Ok(1.), |v| v.parse()).map_err(|_| "bad scale")?;
        return write(path.as_ref(), gravify_lab::update::strip(scale)?);
    }
    if std::env::args().nth(1).as_deref() == Some("--lyrics-frames") {
        return gravify_lab::frames::lyrics(std::env::args().nth(2).as_deref());
    }
    if matches!(std::env::args().nth(1).as_deref(), Some("--parity" | "--parity-summary")) {
        return parity::run();
    }
    let mut cinema_lyrics = false;
    let mut song_panels = false;
    let mut many_devices = false;
    let mut update = false;
    let mut signed_out = false;
    let (mut heard, mut far, mut free) = (false, false, false);
    let mut right_width = None;
    let mut film = None;
    let mut film_raw = None::<String>;
    let mut sound = None::<String>;
    let (mut setup, mut steps) = (Setup::default(), Vec::<Step>::new());
    let (mut png, mut json) = (None::<PathBuf>, None::<PathBuf>);
    let (mut theme, mut built_in) = (None::<String>, Vec::<String>::new());
    let mut language = None::<String>;
    let (mut content, mut play) = (None, None::<String>);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value\n\n{HELP}"));
        match arg.as_str() {
            "--page" => setup.page = value()?,
            "--size" => {
                let v = value()?;
                let (w, h) = v.split_once('x').ok_or("--size is written 1440x900")?;
                setup.width = w.parse().map_err(|_| "bad width")?;
                setup.height = h.parse().map_err(|_| "bad height")?;
            }
            "--scale" => setup.scale = value()?.parse().map_err(|_| "bad scale")?,
            "--right" => {
                setup.right = Some(match value()?.as_str() {
                    "queue" => RightPanel::Queue,
                    "jam" => RightPanel::Jam,
                    "playing" => RightPanel::NowPlaying,
                    "friends" => RightPanel::FriendActivity,
                    "devices" => RightPanel::Devices,
                    other => return Err(format!("no panel {other}")),
                })
            }
            "--song-panels" => song_panels = true,
            "--many-devices" => many_devices = true,
            "--update" => update = true,
            "--signed-out" => signed_out = true,
            "--heard" => heard = true,
            "--far" => far = true,
            "--free" => free = true,
            "--showcase" => setup.showcase = true,
            "--content" => content = Some(gravify_lab::content::Content::read(value()?.as_ref())?),
            "--play" => play = Some(value()?),
            "--film" => film = Some(PathBuf::from(value()?)),
            "--film-raw" => film_raw = Some(value()?),
            "--sound" => sound = Some(value()?),
            "--open-fonts" => setup.fonts = None,
            "--cinema-lyrics" => cinema_lyrics = true,
            "--right-width" => right_width = Some(value()?.parse().map_err(|_| "bad right width")?),
            "--theme" => theme = Some(value()?),
            "--language" => language = Some(value()?),
            "--extension" => built_in.push(value()?),
            "--nothing-playing" => setup.playing = false,
            "--steps" => {
                let path = value()?;
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                let text = text.trim_start_matches('\u{feff}');
                steps = serde_json::from_str(text).map_err(|e| format!("{path}: {e}"))?;
            }
            "--png" => png = Some(value()?.into()),
            "--json" => json = Some(value()?.into()),
            _ => return Err(HELP.into()),
        }
    }
    if let (Some(content), Some(song)) = (&mut content, &play) {
        content.play(song)?;
    }
    setup.content = content.map(std::sync::Arc::new);
    let mut lab = Lab::new(&setup)?;
    if let Some(folder) = film {
        lab.film(folder);
    }
    if let Some(part) = film_raw {
        let numbers: Vec<u32> = part.split(',').filter_map(|n| n.parse().ok()).collect();
        let part = if part == "all" { None } else { Some(numbers.try_into().map_err(|_| "bad part of the film")?) };
        lab.film_raw(part)?;
    }
    if let Some(theme) = &theme {
        lab.theme(theme)?;
    }
    if let Some(language) = language {
        lab.act(gravify_state::Action::Set(gravify_state::Setting::Language(language)));
        lab.wait(400);
    }
    for key in &built_in {
        lab.built_in(key, true)?;
        if key == "numbers" {
            lab.listened(days_since_1970());
        }
    }
    if let Some(width) = right_width {
        lab.act(gravify_state::Action::DragRight(width));
        lab.wait(400);
    }
    if many_devices {
        lab.many_devices();
    }
    if update {
        lab.newer_version();
    }
    if signed_out {
        lab.sign_out();
    }
    if song_panels {
        lab.song_panels();
    }
    if free {
        lab.free();
    }
    if far {
        lab.far();
    }
    if heard {
        let content = setup.content.as_deref();
        lab.beat(content.map_or(Some(92.), |c| c.beat()));
        lab.act(gravify_state::Action::Seek(content.map_or(95_000, |c| c.position())));
        lab.shape();
        lab.wait(900);
    }
    if let Some(path) = sound {
        let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
        lab.listen(bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect());
    }
    if cinema_lyrics {
        lab.cinema_lyrics();
    }
    for step in &steps {
        lab.step(step)?;
        let (name, picture) = match step {
            Step::Picture(name) => (name, lab.png()?),
            Step::Strip(name, of) => (name, lab.strip(of)?),
            _ => continue,
        };
        if let Some(out) = &png {
            let stem = out.file_stem().unwrap_or_default().to_string_lossy();
            write(&out.with_file_name(format!("{stem}-{name}.png")), picture)?;
        }
    }
    if let Some(path) = &png {
        write(path, lab.png()?)?;
    }
    if let Some(path) = &json {
        write(path, serde_json::to_vec_pretty(&lab.outcome()).map_err(|e| e.to_string())?)?;
    }
    Ok(())
}
mod parity;

fn days_since_1970() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |t| (t.as_secs() / 86_400) as i64)
}
