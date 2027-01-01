//! Pictures that the user puts behind the panels, still and moving ones. They are read from their file frame by frame,
//! so that a long film takes no more memory than a short one.

use crate::pictures::{resize, resize_rgba};
use gravify_state::pictures::{Frames, Opened};
use gravify_state::Picture;
use image::codecs::{png::PngDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::BufReader;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

mod gif;

/// Larger files are not opened.
const LARGEST: u64 = 256 << 20;
/// The sides and the pixels of a photograph. It is only whole in memory until it has been made smaller.
const SIDE: u32 = 16_384;
const PIXELS: u64 = 80_000_000;
/// The pixels of one that moves, for which two or three frames stay in memory. A larger one stands still.
const MOVING: u64 = 4096 * 2304;
/// What a frame gets that wants to be shown for no time at all, as in browsers.
const USUAL: Duration = Duration::from_millis(100);

struct Own {
    /// What is still to come.
    frames: image::Frames<'static>,
    now: DynamicImage,
    /// The first one of a still picture, which is there already.
    still: bool,
    version: u64,
    /// So many frames were read.
    read: usize,
}

/// The file whose reader gave up last, and at which frame. Opening it counts as 0.
static BROKEN: Mutex<Option<(u64, usize)>> = Mutex::new(None);

/// The reader of WebP panics at some damaged files. A film begins again and again, and a file that changed is tried
/// several times. Neither must run into the same fault each time: every one of them leaves a note in the crash file.
fn once<T>(version: u64, read: usize, work: impl FnOnce() -> Option<T>) -> Option<T> {
    let broken = || BROKEN.lock().unwrap_or_else(|e| e.into_inner());
    if *broken() == Some((version, read)) {
        return None;
    }
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
        *broken() = Some((version, read));
        None
    })
}

/// The frames of the picture at `path`. `None` when there is none, or when it is too large. The thread that asks for them
/// does nothing else, and lets everything go first that must not wait, such as the music.
pub fn open(path: &str) -> Option<Opened> {
    #[cfg(windows)]
    // SAFETY: the handle means the calling thread and needs no closing.
    unsafe {
        use windows_sys::Win32::System::Threading::*;
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    let about = std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() <= LARGEST)?;
    let mut version = std::hash::DefaultHasher::new();
    (path, about.len(), about.modified().ok()).hash(&mut version);
    let version = version.finish();
    let frames = once(version, 0, || moving(path, version).or_else(|| Some(Box::new(still(path, version)?))))?;
    Some(Opened { frames, version })
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(SIDE), Some(SIDE));
    limits.max_alloc = Some(PIXELS * 4);
    limits
}

fn read(path: &str) -> Option<ImageReader<BufReader<File>>> {
    let file = BufReader::with_capacity(1 << 16, File::open(Path::new(path)).ok()?);
    ImageReader::new(file).with_guessed_format().ok()
}

fn moving(path: &str, version: u64) -> Option<Box<dyn Frames>> {
    let reader = read(path)?;
    let format = reader.format()?;
    let file = reader.into_inner();
    let fits = |(w, h): (u32, u32)| w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MOVING;
    let frames = match format {
        ImageFormat::Gif => return Some(Box::new(gif::Gif::new(file)?)),
        ImageFormat::WebP => {
            WebPDecoder::new(file).ok().filter(|d| d.has_animation() && fits(d.dimensions()))?.into_frames()
        }
        ImageFormat::Png => {
            let png = PngDecoder::with_limits(file, limits()).ok()?;
            let moves = png.is_apng().ok()? && fits(png.dimensions());
            moves.then(|| png.apng().ok())??.into_frames()
        }
        _ => return None,
    };
    Some(Box::new(Own { frames, now: DynamicImage::new_rgba8(0, 0), still: false, version, read: 0 }))
}

fn still(path: &str, version: u64) -> Option<Own> {
    let mut reader = read(path)?;
    if !matches!(reader.format()?, ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif) {
        return None;
    }
    reader.limits(limits());
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > PIXELS {
        return None;
    }
    let turned = decoder.orientation().ok();
    let image = DynamicImage::from_decoder(decoder).ok()?;
    let mut now = match image.color().has_alpha() {
        true => DynamicImage::ImageRgba8(image.into_rgba8()),
        false => DynamicImage::ImageRgb8(image.into_rgb8()),
    };
    if let Some(turned) = turned {
        now.apply_orientation(turned);
    }
    Some(Own { frames: image::Frames::new(Box::new(std::iter::empty())), now, still: true, version, read: 0 })
}

impl Frames for Own {
    fn next(&mut self) -> Option<Duration> {
        if std::mem::take(&mut self.still) {
            return Some(USUAL);
        }
        // What cannot be read is where it ends.
        let frame = once(self.version, self.read + 1, || self.frames.next())?.ok()?;
        self.read += 1;
        let (ms, parts) = frame.delay().numer_denom_ms();
        let stands = Duration::from_secs_f64(f64::from(ms) / f64::from(parts.max(1)) / 1000.);
        self.now = DynamicImage::ImageRgba8(frame.into_buffer());
        Some(if stands <= Duration::from_millis(10) { USUAL } else { stands })
    }

    fn size(&self) -> (u32, u32) {
        (self.now.width(), self.now.height())
    }

    fn picture(&self, within: (u32, u32)) -> Picture {
        match &self.now {
            DynamicImage::ImageRgba8(all) => smaller(all.as_raw(), self.size(), within),
            all => resize(all, within),
        }
    }
}

/// An RGBA picture, made smaller until it fits into `within`.
fn smaller(rgba: &[u8], (w, h): (u32, u32), within: (u32, u32)) -> Picture {
    let part = (w / within.0.max(1)).max(h / within.1.max(1)).min(64);
    if part > 1 && w.min(h) > part {
        let few = fewer(rgba, (w, h), part);
        resize_rgba(&few, (w / part, h / part), within)
    } else if w <= within.0 && h <= within.1 {
        Picture::new(w, h, rgba.to_vec())
    } else {
        resize_rgba(rgba, (w, h), within)
    }
}

/// One pixel for each square of `part` by `part`. That leaves little to do for the good filter, which is too slow for a
/// large picture many times a second. What is left at the right and at the lower edge, less than a square, is cut off.
fn fewer(rgba: &[u8], (w, h): (u32, u32), part: u32) -> Vec<u8> {
    let line = w as usize * 4;
    let (w, h) = ((w / part) as usize, (h / part) as usize);
    let part = part as usize;
    let count = (part * part) as u32;
    let mut out = Vec::with_capacity(w * h * 4);
    // At most 64 lines with at most 255 each. Adding whole lines first is what the processor does best.
    let mut lower = vec![0u16; line];
    for lines in rgba.chunks_exact(line * part).take(h) {
        let solid = lines.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        if solid {
            lower.fill(0);
            for line in lines.chunks_exact(line) {
                lower.iter_mut().zip(line).for_each(|(sum, v)| *sum += u16::from(*v));
            }
            out.extend(lower.chunks_exact(part * 4).flat_map(|square| {
                let mut sum = [0u32; 4];
                for p in square.as_chunks::<4>().0 {
                    sum.iter_mut().zip(p).for_each(|(sum, v)| *sum += u32::from(*v));
                }
                sum.map(|sum| (sum / count) as u8)
            }));
            continue;
        }
        for x in 0..w {
            let mut sum = [0u32; 4];
            for p in lines.chunks_exact(line).flat_map(|line| &line.as_chunks::<4>().0[x * part..][..part]) {
                // What cannot be seen gives no color.
                let [r, g, b, a] = p.map(u32::from);
                sum.iter_mut().zip([r * a, g * a, b * a, a]).for_each(|(sum, add)| *sum += add);
            }
            let [r, g, b, a] = sum;
            out.extend([r / a.max(1), g / a.max(1), b / a.max(1), a / count].map(|v| v as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba, RgbaImage};

    fn gif(path: &Path, size: (u32, u32), colors: &[[u8; 4]], ms: u32) {
        let mut out = GifEncoder::new(File::create(path).unwrap());
        out.set_repeat(Repeat::Infinite).unwrap();
        for color in colors {
            let image = RgbaImage::from_pixel(size.0, size.1, Rgba(*color));
            out.encode_frame(Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(ms, 1))).unwrap();
        }
    }

    fn all(path: &Path) -> Vec<(u128, [u8; 4])> {
        let Some(mut opened) = open(path.to_str().unwrap()) else { return Vec::new() };
        let mut out = Vec::new();
        while let Some(stands) = opened.frames.next() {
            out.push((stands.as_millis(), *opened.frames.picture((8, 8)).rgba.first_chunk().unwrap()));
        }
        out
    }

    const COLORS: [[u8; 4]; 3] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];

    #[test]
    fn a_large_frame_is_made_smaller_in_squares() {
        // Red and blue columns, and something green that is not seen.
        let all = RgbaImage::from_fn(11, 9, |x, y| match (x % 2, y) {
            (_, 4..) if x < 4 => Rgba([0, 255, 0, 0]),
            (0, _) => Rgba([200, 0, 0, 255]),
            _ => Rgba([0, 0, 100, 255]),
        });
        let few = RgbaImage::from_raw(2, 2, fewer(all.as_raw(), (11, 9), 4)).unwrap();
        assert_eq!(*few.get_pixel(0, 0), Rgba([100, 0, 50, 255]));
        assert_eq!(*few.get_pixel(0, 1), Rgba([0, 0, 0, 0]));
        assert_eq!(*few.get_pixel(1, 1), Rgba([100, 0, 50, 255]));
        let frames = image::Frames::new(Box::new(std::iter::empty()));
        let own = Own { frames, now: all.into(), still: false, version: 0, read: 0 };
        let p = own.picture((4, 4));
        assert_eq!((p.width, p.height), (4, 3));
    }

    #[test]
    fn squares_without_holes_are_their_mean_at_every_size() {
        let pixel = |x: u32, y: u32| Rgba([(x * 7 + y) as u8, (y * 11) as u8, (x * y) as u8, 255]);
        let all = RgbaImage::from_fn(261, 130, pixel);
        for part in [2, 3, 7, 64] {
            let few = fewer(all.as_raw(), (261, 130), part);
            let (w, h) = (261 / part, 130 / part);
            assert_eq!(few.len(), (w * h * 4) as usize);
            for (i, p) in few.as_chunks::<4>().0.iter().enumerate() {
                let (left, top) = (i as u32 % w * part, i as u32 / w * part);
                let all = (top..top + part).flat_map(|y| (left..left + part).map(move |x| pixel(x, y)));
                let sum = all.fold([0u32; 4], |sum, p| std::array::from_fn(|c| sum[c] + u32::from(p[c])));
                assert_eq!(*p, sum.map(|sum| (sum / (part * part)) as u8));
            }
        }
    }

    #[test]
    fn a_gif_gives_its_frames_with_their_times() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        for (ms, stands) in [(40, 40), (20, 20), (10, 100), (0, 100), (2000, 2000)] {
            gif(&file, (64, 40), &COLORS, ms);
            assert_eq!(all(&file), COLORS.map(|c| (stands, c)), "{ms} ms");
        }
        gif(&file, (64, 40), &COLORS[..1], 40);
        assert_eq!(all(&file).len(), 1);
    }

    #[test]
    fn a_picture_keeps_its_shape_and_never_grows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        gif(&file, (64, 40), &COLORS, 40);
        let mut opened = open(file.to_str().unwrap()).unwrap();
        opened.frames.next().unwrap();
        let size = |within| {
            let p = opened.frames.picture(within);
            assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
            (p.width, p.height)
        };
        assert_eq!(opened.frames.size(), (64, 40));
        assert_eq!([size((32, 32)), size((640, 10)), size((640, 640))], [(32, 20), (16, 10), (64, 40)]);
    }

    #[test]
    fn a_still_picture_has_one_frame_and_is_turned_as_the_camera_was() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        RgbaImage::from_pixel(30, 20, Rgba(COLORS[1])).save(&file).unwrap();
        assert_eq!(all(&file), [(100, COLORS[1])]);

        // Six says that its right side is the upper one.
        let mut jpeg = Vec::new();
        image::RgbImage::new(30, 20).write_to(&mut std::io::Cursor::new(&mut jpeg), ImageFormat::Jpeg).unwrap();
        let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        jpeg.splice(2..2, *exif);
        let file = dir.path().join("a.jpg");
        std::fs::write(&file, jpeg).unwrap();
        let mut opened = open(file.to_str().unwrap()).unwrap();
        opened.frames.next().unwrap();
        assert_eq!(opened.frames.size(), (20, 30));
    }

    #[test]
    fn a_file_that_is_cut_broken_or_something_else_ends_early() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        gif(&file, (64, 40), &COLORS, 40);
        let whole = std::fs::read(&file).unwrap();
        for len in 0..whole.len() {
            std::fs::write(&file, &whole[..len]).unwrap();
            assert!(all(&file).len() <= 3, "{len}");
        }
        std::fs::write(&file, &whole[..whole.len() * 2 / 3]).unwrap();
        assert!(!all(&file).is_empty(), "what could be read is shown");
        for at in 0..whole.len() {
            let mut broken = whole.clone();
            broken[at] ^= 0xff;
            std::fs::write(&file, broken).unwrap();
            assert!(all(&file).len() <= 64, "{at}");
        }
        std::fs::write(&file, "GIF89a is how this text begins").unwrap();
        assert!(all(&file).is_empty());
        assert!(all(dir.path()).is_empty() && all(&dir.path().join("gone.gif")).is_empty());
    }

    #[test]
    fn a_film_ends_where_its_reader_panics_and_does_so_only_once() {
        static PANICS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = |version| {
            let frames = (0..).map(|n| {
                if n == 2 {
                    PANICS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    panic!("damaged");
                }
                Ok(Frame::new(RgbaImage::new(4, 4)))
            });
            let frames = image::Frames::new(Box::new(frames));
            let mut own = Own { frames, now: DynamicImage::new_rgba8(0, 0), still: false, version, read: 0 };
            std::iter::from_fn(|| own.next()).count()
        };
        assert_eq!([count(7), count(7), count(7)], [2; 3]);
        assert_eq!(PANICS.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(count(8), 2);
        assert_eq!(PANICS.load(std::sync::atomic::Ordering::Relaxed), 2, "another file is read");

        let mut tries = 0;
        for _ in 0..3 {
            let opened: Option<()> = once(9, 0, || {
                tries += 1;
                panic!("damaged")
            });
            assert!(opened.is_none());
        }
        assert_eq!(tries, 1, "a file that cannot even be opened");
    }

    /// Only the head of the file says so. Nothing of that size may be asked for.
    #[test]
    fn a_gif_of_huge_size_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        gif(&file, (64, 40), &COLORS, 40);
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[6..10].copy_from_slice(&[0xff; 4]);
        std::fs::write(&file, bytes).unwrap();
        assert!(open(file.to_str().unwrap()).is_none());
    }
}
