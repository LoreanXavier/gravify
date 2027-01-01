//! Pictures that move, drawn here: a colored ground that turns, and a few discs that go around in it.

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};
use std::path::Path;

pub struct Film {
    pub size: (u32, u32),
    pub frames: u32,
    pub ms: u32,
    pub light: bool,
}

impl Film {
    pub fn frame(&self, n: u32) -> RgbaImage {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let turn = n as f32 / self.frames as f32 * std::f32::consts::TAU;
        let (sin, cos) = turn.sin_cos();
        // From the middle, in heights of the picture.
        let discs: Vec<_> = (0..5)
            .map(|i| {
                let (s, c) = (turn + i as f32 * 1.256).sin_cos();
                (c * 0.34 * w / h, s * 0.34, 0.06 + 0.02 * i as f32)
            })
            .collect();
        RgbaImage::from_fn(self.size.0, self.size.1, |x, y| {
            let (u, v) = ((x as f32 - w / 2.) / h, (y as f32 - h / 2.) / h);
            let part = ((u * cos + v * sin) * 0.6 + 0.5).clamp(0., 1.);
            let disc = discs.iter().any(|(a, b, r)| (u - a).hypot(v - b) < *r);
            let [from, to, over] = match self.light {
                true => [[255., 196., 214.], [226., 240., 255.], [255., 255., 255.]],
                false => [[20., 14., 60.], [96., 24., 84.], [236., 120., 60.]],
            };
            let c = |i: usize| if disc { over[i] } else { from[i] + (to[i] - from[i]) * part } as u8;
            Rgba([c(0), c(1), c(2), 255])
        })
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut out = GifEncoder::new_with_speed(std::io::BufWriter::new(file), 30);
        out.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
        for n in 0..self.frames {
            let frame = Frame::from_parts(self.frame(n), 0, 0, Delay::from_numer_denom_ms(self.ms, 1));
            out.encode_frame(frame).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
