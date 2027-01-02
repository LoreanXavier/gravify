//! macOS login item (user LaunchAgent plist), `spotify:` default URL scheme handler, and Dock icon.

use crate::platform::common::{self, Handler, Icon};
use gravify_runtime::Autostart;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::{NSBundle, NSData};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

const BUNDLE_ID: &str = "com.loreanxavier.gravify";
/// Who gets the links when nobody wrote down who had them. Without this program it changes nothing.
const SPOTIFY: &str = "com.spotify.client";

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn LSSetDefaultHandlerForURLScheme(in_url_scheme: *const c_void, in_handler_bundle_id: *const c_void) -> i32;
    fn LSCopyDefaultHandlerForURLScheme(in_url_scheme: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: bool,
    ) -> *const c_void;
    fn CFStringGetCString(string: *const c_void, buffer: *mut u8, size: isize, encoding: u32) -> u8;
    fn CFRelease(cf: *const c_void);
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

fn launch_agent_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join("Library/LaunchAgents/com.loreanxavier.gravify.plist"))
}

pub fn set_autostart(mode: Autostart, exe: &Path) -> std::io::Result<()> {
    let Some(path) = launch_agent_file() else { return Ok(()) };
    match common::launch_agent_plist(&exe.display().to_string(), mode) {
        Some(plist) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, plist)
        }
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

/// A string of CoreFoundation, released at the end.
struct Text(*const c_void);

impl Text {
    fn new(text: &str) -> Option<Self> {
        let (bytes, length) = (text.as_ptr(), text.len() as isize);
        let made =
            unsafe { CFStringCreateWithBytes(std::ptr::null(), bytes, length, K_CF_STRING_ENCODING_UTF8, false) };
        (!made.is_null()).then_some(Self(made))
    }

    fn read(&self) -> Option<String> {
        let mut bytes = [0u8; 512];
        let size = bytes.len() as isize;
        let read = unsafe { CFStringGetCString(self.0, bytes.as_mut_ptr(), size, K_CF_STRING_ENCODING_UTF8) };
        let text = std::ffi::CStr::from_bytes_until_nul(&bytes).ok().filter(|_| read != 0)?;
        text.to_str().ok().map(str::to_owned)
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

/// Which program had the links before gravify.
fn before_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join("Library/Application Support/gravify/links-before"))
}

fn handler_now(scheme: &Text) -> Option<String> {
    let now = unsafe { LSCopyDefaultHandlerForURLScheme(scheme.0) };
    (!now.is_null()).then(|| Text(now)).and_then(|now| now.read())
}

pub fn set_spotify_links(on: bool) {
    let ours = NSBundle::mainBundle().bundleIdentifier().map_or_else(|| BUNDLE_ID.to_owned(), |s| s.to_string());
    let (Some(scheme), Some(file)) = (Text::new("spotify"), before_file()) else { return };
    let give = |to: &str| {
        if let Some(to) = Text::new(to) {
            unsafe { LSSetDefaultHandlerForURLScheme(scheme.0, to.0) };
        }
    };
    let before = fs::read_to_string(&file).unwrap_or_else(|_| SPOTIFY.into());
    match common::handler(on, &ours, handler_now(&scheme), Some(before)) {
        Handler::Ours { before } => {
            if let Some(before) = before {
                let _ = fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| fs::write(&file, before));
            }
            give(&ours);
        }
        Handler::Theirs(before) => {
            give(&before);
            let _ = fs::remove_file(file);
        }
        Handler::Stays => {}
    }
}

pub fn apply_dock_icon(mtm: MainThreadMarker, icon: &Icon) {
    let Ok(png) = icon.png_bytes(512) else { return };
    let data = NSData::with_bytes(&png);
    let image = NSImage::initWithData(NSImage::alloc(), &data);
    if let Some(image) = image {
        let app = NSApplication::sharedApplication(mtm);
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

pub fn unregister() {
    set_spotify_links(false);
    if let Some(path) = launch_agent_file() {
        let _ = fs::remove_file(path);
    }
}
