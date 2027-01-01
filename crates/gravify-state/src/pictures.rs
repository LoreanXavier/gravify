//! Pictures from the network, as the interface asks for them and the runtime delivers them. They go past [`crate::App`],
//! because there are many and nothing but the drawing needs them.

use gravify_model::RgbColor;
use std::sync::Arc;

/// A picture for a box of `px` real pixels. The runtime may return a smaller one when the original is smaller. It cuts the
/// middle out of pictures with another shape, as `object-fit: cover` does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PictureRequest {
    pub url: Arc<str>,
    pub px: (u32, u32),
    /// The picture across the header of a page keeps its upper part: 15 % of what does not fit goes away above, the
    /// rest below.
    pub high: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Eight bits per channel, sRGB, alpha not multiplied in.
    pub rgba: Vec<u8>,
    /// The color somebody would name who looks at it. `None` when nothing of it can be seen.
    pub color: Option<RgbColor>,
}

impl Picture {
    /// Takes a moment, so it is made where the picture is decoded.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        let color = main_color(width as usize, height as usize, &rgba);
        Self { width, height, rgba, color }
    }
}

/// What is seen of a color that a file has.
pub type Colors = Box<dyn Fn([u8; 4]) -> [u8; 4]>;

/// A picture of the user, one frame after the other. A still one has a single frame.
pub trait Frames {
    /// Goes to the next frame, at first to the first one, and says how long it stands. `None` after the last one.
    fn next(&mut self) -> Option<std::time::Duration>;
    /// The pixels that the present frame has in its file.
    fn size(&self) -> (u32, u32);
    /// The present frame in its own shape, no larger than it is and than `within`.
    fn picture(&self, within: (u32, u32)) -> Picture;
    /// Before the first frame: all frames get other colors. `false` where that costs as much as doing it afterwards, and
    /// was not done.
    fn recolor(&mut self, _: Colors) -> bool {
        false
    }
    /// Whether the present frame may look different from the one before.
    fn changed(&self) -> bool {
        true
    }
}

pub struct Opened {
    pub frames: Box<dyn Frames>,
    /// Another one after the file has changed.
    pub version: u64,
}

/// Reads the file at a path. The interface calls it on a thread of its own, once for each run through the frames.
pub type OpenPicture = fn(&str) -> Option<Opened>;

/// Looks at no more than 32 x 32 points. Strong colors count for more than pale ones, and neighbors on the color wheel
/// count together. What has no color gives a grey.
fn main_color(width: usize, height: usize, rgba: &[u8]) -> Option<RgbColor> {
    const HUES: usize = 24;
    let (mut hues, mut all) = ([[0f32; 4]; HUES], [0f32; 4]);
    for y in (0..height).step_by(height.div_ceil(32).max(1)) {
        for x in (0..width).step_by(width.div_ceil(32).max(1)) {
            let Some(&[r, g, b, a]) = rgba.get((y * width + x) * 4..).and_then(|p| p.first_chunk()) else { continue };
            if a < 128 {
                continue;
            }
            let color = [r, g, b].map(|c| f32::from(c) / 255.);
            let (most, least) = (color.iter().copied().fold(0., f32::max), color.iter().copied().fold(1., f32::min));
            let chroma = most - least;
            let add = |sum: &mut [f32; 4], weight: f32| {
                (0..3).for_each(|i| sum[i] += color[i] * weight);
                sum[3] += weight;
            };
            add(&mut all, 1.);
            if chroma > 0.08 {
                let [r, g, b] = color;
                let sixth = if most == r {
                    (g - b) / chroma + 6.
                } else if most == g {
                    (b - r) / chroma + 2.
                } else {
                    (r - g) / chroma + 4.
                };
                add(&mut hues[(sixth / 6. * HUES as f32) as usize % HUES], chroma * chroma.sqrt());
            }
        }
    }
    if all[3] == 0. {
        return None;
    }
    let near = |i: usize| -> [f32; 4] {
        let three = [hues[(i + HUES - 1) % HUES], hues[i], hues[(i + 1) % HUES]];
        std::array::from_fn(|c| three.iter().map(|hue| hue[c]).sum())
    };
    let best = (0..HUES).map(near).max_by(|a, b| a[3].total_cmp(&b[3])).unwrap_or(all);
    // A spot of color in a black and white photograph is not its color.
    let [r, g, b, weight] = if best[3] > all[3] * 0.012 { best } else { all };
    let byte = |c: f32| (c / weight * 255.).round() as u8;
    Some(RgbColor::new(byte(r), byte(g), byte(b)))
}

#[derive(Clone, Debug)]
pub struct PictureAnswer {
    pub request: PictureRequest,
    /// `None` when it cannot be had. The interface shows the placeholder.
    pub picture: Option<Picture>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(of: impl Fn(u32, u32) -> [u8; 3]) -> Picture {
        let pixels = (0..60 * 60).flat_map(|i| {
            let [r, g, b] = of(i % 60, i / 60);
            [r, g, b, 255]
        });
        Picture::new(60, 60, pixels.collect())
    }

    #[test]
    fn a_picture_has_the_color_that_stands_out() {
        let blue = painted(|x, y| if (x / 20, y / 20) == (1, 1) { [240, 180, 90] } else { [40, 70, 140] });
        assert_eq!(blue.color, Some(RgbColor::new(40, 70, 140)), "the larger part counts");
        let red = painted(|x, _| if x < 20 { [200, 30, 30] } else { [235, 230, 225] });
        let color = red.color.unwrap();
        assert!(color.r > 190 && color.g < 40, "white around it does not make it pale: {color:?}");
        // Red lies on both ends of the color wheel.
        let both = painted(|x, _| [[200, 20, 30], [200, 30, 20], [20, 160, 40]][(x / 25) as usize]);
        assert!(both.color.unwrap().r > 190, "{:?}", both.color);
    }

    #[test]
    fn without_colors_it_is_grey() {
        let grey = painted(|x, y| if (x, y) == (0, 0) { [255, 0, 0] } else { [(x * 4) as u8; 3] }).color.unwrap();
        assert!(grey.r.abs_diff(grey.b) < 4 && grey.g.abs_diff(grey.b) < 4, "{grey:?}");
        assert_eq!(Picture::new(2, 2, vec![0; 16]).color, None);
        assert_eq!(Picture::new(200, 200, Vec::new()).color, None, "too few bytes do no harm");
    }
}
