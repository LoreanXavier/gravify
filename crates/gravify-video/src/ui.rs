//! Canvas integration for the window. Item video belongs to the player.
use crate::{Frame, Request, Video};
use gravify_runtime::Runtime;
use gravify_ui::panel::VideoSource;
use gravify_ui::rust_glass::{vec2, Context, ImageId};
use gravify_ui::{Interface, Todo};

pub struct Canvas {
    video: Video,
    texture: Option<ImageId>,
    // The miniplayer can draw between two main frames and replace the shared UI demand.
    active: Option<VideoSource>,
    /// The music plays, so the clip moves. A pause keeps its last frame, and the decoder sleeps until that is replaced.
    moving: bool,
}

impl Canvas {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { video: Video::start(wake, true), texture: None, active: None, moving: false }
    }

    /// Whether the clip moves: with the music, and in a viewer always.
    fn moves(ui: &Interface) -> bool {
        ui.app.player.is_playing.get() || ui.local.video.animate_while_paused
    }

    /// Whether a clip may be shown. Whoever wants one has asked the settings about it.
    fn enabled(ui: &Interface) -> bool {
        ui.app.online
    }

    /// Call instead of Interface::frame on visible frames.
    pub fn frame(&mut self, ctx: &mut Context, ui: &mut Interface, runtime: Option<&Runtime>) -> Todo {
        let wanted = self.active.as_ref().filter(|_| Self::enabled(ui));
        let moves = Self::moves(ui);
        let local = &mut ui.local.video;
        if wanted.is_none() || wanted != local.frame.as_ref().map(|(source, ..)| source) {
            if let Some(image) = self.texture.take() {
                ctx.remove_image(image);
            }
            if matches!(local.frame, Some((VideoSource::Canvas(_), ..))) {
                local.frame = None;
                local.first_frame = None;
            }
        }
        if let Some(VideoSource::Canvas(url)) = wanted {
            // A clip that begins during a pause shows its first frame; Watch Feed and Home previews animate while paused.
            let due = moves || local.frame.is_none();
            if let Some(frame) = due.then(|| self.video.frame()).flatten().filter(|f| &f.url == url) {
                let source = VideoSource::Canvas(frame.url.clone());
                if local.frame.is_none() {
                    local.first_frame = Some(ctx.time);
                }
                let size = vec2(frame.width as f32, frame.height as f32);
                let image = upload(ctx, self.texture.take(), frame);
                self.texture = Some(image);
                local.frame = Some((source, image, size));
            }
        }
        let todo = ui.frame(ctx);
        let request = runtime.and_then(|rt| {
            let local = &ui.local.video;
            match &local.wanted {
                Some(VideoSource::Canvas(url)) if Self::enabled(ui) => {
                    let request = Request::new(rt, url.clone(), local.height_px);
                    #[cfg(windows)]
                    let request = request.on(ctx.graphics_device());
                    Some(request)
                }
                _ => None,
            }
        });
        self.active = request.as_ref().map(|r| VideoSource::Canvas(r.url.clone()));
        self.video.want(request);
        self.moving = Self::moves(ui);
        todo
    }

    /// While active, ask for a single early minimized_update to stop the worker.
    pub fn active(&self) -> bool {
        self.moving && self.active.is_some()
    }

    /// Also call on minimize, hide and shutdown, when there will be no more UI frames.
    pub fn suspend(&mut self) {
        self.active = None;
        self.video.want(None);
    }
}

// The panel needs rounded corners, UV cropping and a blurred backdrop. All three use RGBA images.
pub(super) fn upload(ctx: &mut Context, old: Option<ImageId>, frame: Frame) -> ImageId {
    #[cfg(windows)]
    if let Some(crate::decoder::Surface { texture, slice, sample }) = frame.surface {
        let surface = gravify_ui::rust_glass::context::VideoSurface { texture, slice, keep: Box::new(sample) };
        return ctx.upload_surface(old, frame.width, frame.height, surface);
    }
    ctx.upload_rgba(old, frame.width, frame.height, frame.pixels)
}

#[test]
fn successive_frames_keep_the_same_texture() {
    let mut ctx = Context::new();
    let frame = |value| Frame {
        url: "test".into(),
        width: 270,
        height: 480,
        stride: 270 * 4,
        pixels: vec![value; 270 * 480 * 4],
        timestamp: Default::default(),
        #[cfg(windows)]
        surface: None,
    };
    let first = upload(&mut ctx, None, frame(0));
    assert_eq!(upload(&mut ctx, Some(first), frame(255)), first);
}

#[test]
fn a_clip_in_a_viewer_moves_while_the_music_rests() {
    let mut app = gravify_state::App::new(1280, &gravify_state::SavedPanels::default());
    app.show_canvas = false; // About the panel beside the page only.
    let mut ui = Interface::new(app);
    assert!(!Canvas::moves(&ui));
    ui.local.video.animate_while_paused = true;
    assert!(Canvas::moves(&ui) && Canvas::enabled(&ui));
    ui.app.online = false;
    assert!(!Canvas::enabled(&ui));
}
