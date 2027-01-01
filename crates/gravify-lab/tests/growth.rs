//! Hours of music and hundreds of pages, and what they leave behind. Simulated time, real drawing, no window.
#![cfg(windows)]

use gravify_lab::{fake, Lab, Setup};
use gravify_model::{PlaylistItemContent, Uri};
use gravify_state::{Action, Event, Location, RightPanel};
use std::sync::Arc;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount};

/// Private bytes, handles, GDI objects and USER objects.
fn used() -> (usize, u32, u32, u32) {
    // SAFETY: the handle is always valid, and the sizes are those of what is passed.
    unsafe {
        let (me, mut handles) = (GetCurrentProcess(), 0);
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        memory.cb = size;
        assert_ne!(GetProcessMemoryInfo(me, (&raw mut memory).cast(), size), 0);
        GetProcessHandleCount(me, &mut handles);
        (memory.PrivateUsage, handles, GetGuiResources(me, 0), GetGuiResources(me, 1))
    }
}

#[test]
#[ignore = "takes minutes"]
fn hours_of_music_leave_nothing_behind() {
    let mut lab = Lab::new(&Setup { right: Some(RightPanel::NowPlaying), ..Setup::default() }).unwrap();
    let pages = ["/", "/search/o", "/album/", "/artist/", "/playlist/", "/lyrics", "/show/", "/user/", "/concerts"];
    let mut seen = Vec::new();
    for song in 0..240_usize {
        let mut report = fake::playing();
        let playing = Arc::make_mut(report.playing.as_mut().unwrap());
        playing.item = PlaylistItemContent::Track(Box::new(fake::track(Uri::track(&format!("grow{song}")), song)));
        playing.uid = format!("{song}").into();
        report.position_ms = 0;
        lab.event(Event::Player(Box::new(report)));
        lab.event(Event::Queue(fake::queue(2, 50, song % 300)));
        for page in 0..3 {
            let page = pages[(song + page * 2) % pages.len()];
            let page = if page.len() > 1 && page.ends_with('/') { format!("{page}grow{song}") } else { page.into() };
            lab.act(Action::Go(Location::parse(&page).unwrap()));
            lab.live(2.);
        }
        lab.live(60.);
        if song % 20 == 19 {
            seen.push(used());
            let (bytes, handles, gdi, user) = used();
            println!("{:>3} songs: {:>4} MB, {handles} handles, {gdi} GDI, {user} USER", song + 1, bytes >> 20);
        }
    }
    let (half, end) = (seen[seen.len() / 2], *seen.last().unwrap());
    assert!(end.0 < half.0 + (40 << 20), "the memory grows: {} -> {}", half.0, end.0);
    assert!(end.1 <= half.1 + 20 && end.2 <= half.2 + 2 && end.3 <= half.3 + 2, "{half:?} -> {end:?}");
}
