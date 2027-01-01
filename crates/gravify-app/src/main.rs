//! The program: a window, the runtime, the player, and the wires between them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cover;
mod crashes;
mod fonts;
mod frame;
mod host;
#[cfg(feature = "memory")]
mod memory;
mod places;
mod platform;
#[cfg(feature = "silent")]
mod script;
mod themes;
mod updates;
#[cfg(windows)]
mod windows;

use gravify_setup::{Kind, Target};
use gravify_ui::rust_glass::app::{run, Options};
use gravify_ui::rust_glass::WindowsFrame;

fn main() {
    // A window without sound that uses the files of the user would only confuse them.
    #[cfg(feature = "silent")]
    if std::env::var_os("GRAVIFY_LAB").is_none() {
        eprintln!("This silent build is for tests: set GRAVIFY_LAB to a folder for its files.");
        std::process::exit(2);
    }
    if std::env::args().skip(1).any(|a| matches!(&*a, "--version" | "--help")) {
        println!("gravify {}", gravify_setup::BUILD);
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let kind = Kind::of(&exe);
    if std::env::args().any(|a| a == "--uninstall") {
        platform::end_running();
        if let Some(target) = Target::current_user() {
            target.uninstall(&std::env::temp_dir());
        }
        platform::unregister(&exe);
        return;
    }
    if kind == Kind::Setup {
        match install(&exe) {
            Ok(()) => return,
            // It still works from where it is.
            Err(e) => eprintln!("gravify could not be installed: {e}"),
        }
    }
    let Some(program) = platform::Program::begin() else { return };
    let places = places::Places::find(&kind, program.apart());
    gravify_ui::rust_glass::crash::watch(places.crash(), &format!("gravify {}", gravify_setup::BUILD));
    let how = if matches!(kind, Kind::Portable(_)) { "portable" } else { "installed" };
    let about = format!("{}, {how}, {}", gravify_setup::BUILD, platform::system());
    gravify_log::begin(places.log(), &about);
    crashes::tell(&places.crash());
    let updates = updates::Updates::find(&exe, &kind, &places);
    // Mostly at once. Otherwise a newer version runs now.
    let program = match &updates {
        Some(updates) => match updates.before(program) {
            Some(program) => program,
            None => return,
        },
        None => program,
    };
    let files = places.everything();
    let trial = updates.as_ref().is_some_and(updates::Updates::on_trial);
    let host = match host::Host::new(places, &program, updates.clone()) {
        Ok(host) => host,
        Err(e) => {
            platform::complain(&gravify_ui::words::put("gravify could not start: {0}", &e.to_string()), trial);
            gravify_log::flush();
            std::process::exit(1);
        }
    };
    let placement = host.placement();
    let frame = places::aside(1600, 900).unwrap_or(WindowsFrame {
        placement,
        activate: program.takes_focus(),
        ..WindowsFrame::default()
    });
    let desktop = Options::desktop();
    // On Windows the frame brings the window to its last place and size.
    let size = placement
        .filter(|_| platform::uses_native_frame())
        .map_or(desktop.size, |p| (p.width.max(800) as f32, p.height.max(600) as f32));
    let options = Options {
        title: platform::PRODUCT.into(),
        app_id: "gravify".into(),
        size,
        windows_frame: (!platform::uses_native_frame()).then_some(frame),
        visible: program.shows_window(),
        // The buttons of macOS stand in our bar, and a title bar of the system is as dark as the interface.
        mac_bar: Some(gravify_ui::shell::NAV),
        title_bar_follows_theme: platform::uses_native_frame(),
        software: !host.hardware_acceleration(),
        ..desktop
    };
    #[cfg(feature = "memory")]
    memory::sample("before_window");
    if let Err(e) = run(options, host) {
        platform::complain(&gravify_ui::words::put("gravify could not open its window: {0}", &e.to_string()), trial);
        gravify_log::flush();
        std::process::exit(1);
    }
    // The window and its scripts are gone. What one of them was just storing may still be on its way to the disk.
    gravify_ui::extensions::wait_for_stores(std::time::Duration::from_secs(2));
    gravify_log::note!("start", "the window is closed");
    gravify_log::flush();
    program.end(&files);
    if let Some(updates) = updates {
        updates.after();
    }
}

/// Installs this copy for the user and starts the installed one.
fn install(exe: &std::path::Path) -> std::io::Result<()> {
    let target = Target::current_user().ok_or(std::io::ErrorKind::NotFound)?;
    platform::end_running();
    let installed = target.install(exe, gravify_setup::BUILD, &gravify_ui::dialogs::third_party())?;
    std::process::Command::new(installed).arg("--updated").spawn().map(drop)
}
