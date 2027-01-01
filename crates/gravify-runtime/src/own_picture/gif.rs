//! The frames of a GIF on one canvas that stays. A frame only costs what it changes, and its colors are worked out for its
//! palette instead of for each pixel.

use super::{smaller, MOVING, USUAL};
use gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod};
use gravify_state::pictures::{Colors, Frames};
use gravify_state::Picture;
use std::fs::File;
use std::io::BufReader;
use std::time::Duration;

/// Part of the canvas: the lines and the columns in it.
#[derive(Clone, Default)]
struct Part {
    lines: std::ops::Range<usize>,
    columns: std::ops::Range<usize>,
}

impl Part {
    fn of<'a>(&self, canvas: &'a mut [u8], width: usize) -> impl Iterator<Item = &'a mut [[u8; 4]]> {
        let Part { lines, columns } = self.clone();
        let canvas = &mut canvas.as_chunks_mut::<4>().0[lines.start * width..lines.end * width];
        canvas.chunks_exact_mut(width).map(move |line| &mut line[columns.clone()])
    }

    fn pixels(&self) -> usize {
        self.lines.len() * self.columns.len()
    }
}

pub(super) struct Gif {
    file: Decoder<BufReader<File>>,
    width: usize,
    height: usize,
    canvas: Vec<u8>,
    /// Where nothing was drawn.
    empty: [u8; 4],
    colors: Option<Colors>,
    indices: Vec<u8>,
    /// What has to go before the next frame, and what comes back there. Nothing of that means `empty`.
    goes: Option<(Part, Option<Vec<u8>>)>,
    changed: bool,
}

impl Gif {
    pub fn new(file: BufReader<File>) -> Option<Self> {
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::Indexed);
        let file = options.read_info(file).ok()?;
        let (width, height) = (usize::from(file.width()), usize::from(file.height()));
        (width > 0 && height > 0 && (width * height) as u64 <= MOVING).then(|| Self {
            file,
            width,
            height,
            canvas: Vec::new(),
            empty: [0; 4],
            colors: None,
            indices: Vec::new(),
            goes: None,
            changed: false,
        })
    }
}

impl Frames for Gif {
    fn next(&mut self) -> Option<Duration> {
        // What cannot be read is where it ends.
        let frame = self.file.next_frame_info().ok()??;
        let [left, top, wide, high] = [frame.left, frame.top, frame.width, frame.height].map(usize::from);
        let (leaves, transparent, delay) = (frame.dispose, frame.transparent, frame.delay);
        if (wide * high) as u64 > MOVING {
            return None;
        }
        self.indices.resize(wide * high, 0);
        self.file.read_into_buffer(&mut self.indices).ok()?;

        if self.canvas.is_empty() {
            self.canvas = self.empty.repeat(self.width * self.height);
            self.changed = true;
        } else {
            self.changed = false;
        }
        let (width, height) = (self.width, self.height);
        if let Some((part, before)) = self.goes.take() {
            self.changed |= part.pixels() > 0;
            match before {
                Some(before) => {
                    let before = before.as_chunks::<4>().0.chunks_exact(part.columns.len().max(1));
                    part.of(&mut self.canvas, width).zip(before).for_each(|(to, from)| to.copy_from_slice(from));
                }
                None => part.of(&mut self.canvas, width).for_each(|line| line.fill(self.empty)),
            }
        }
        let part = Part {
            lines: top.min(height)..(top + high).min(height),
            columns: left.min(width)..(left + wide).min(width),
        };
        self.goes = match leaves {
            DisposalMethod::Background => Some((part.clone(), None)),
            DisposalMethod::Previous => {
                let before = part.of(&mut self.canvas, width).flat_map(|line| line.as_flattened()).copied().collect();
                Some((part.clone(), Some(before)))
            }
            DisposalMethod::Any | DisposalMethod::Keep => None,
        };

        // An index beyond the palette is as transparent as the one that says so.
        let mut palette = [None; 256];
        for (color, [r, g, b]) in palette.iter_mut().zip(self.file.palette().ok()?.as_chunks::<3>().0) {
            let all = [*r, *g, *b, 255];
            *color = Some(self.colors.as_ref().map_or(all, |to| to(all)));
        }
        if let Some(transparent) = transparent {
            palette[usize::from(transparent)] = None;
        }
        let solid = palette.iter().all(Option::is_some).then(|| palette.map(Option::unwrap_or_default));
        // A small one may be there only to let the last one stand longer.
        let look = !self.changed && part.pixels() * 16 <= width * height;
        self.changed |= !look && part.pixels() > 0;
        let lines = self.indices.chunks_exact(wide.max(1)).map(|line| &line[..part.columns.len()]);
        for (to, from) in part.of(&mut self.canvas, width).zip(lines) {
            if let Some(palette) = solid.as_ref().filter(|_| !look) {
                to.iter_mut().zip(from).for_each(|(to, i)| *to = palette[usize::from(*i)]);
                continue;
            }
            for (to, i) in to.iter_mut().zip(from) {
                let color = palette[usize::from(*i)].unwrap_or(*to);
                self.changed |= look && *to != color;
                *to = color;
            }
        }
        Some(if delay <= 1 { USUAL } else { Duration::from_millis(u64::from(delay) * 10) })
    }

    fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn picture(&self, within: (u32, u32)) -> Picture {
        smaller(&self.canvas, self.size(), within)
    }

    fn recolor(&mut self, to: Colors) -> bool {
        self.empty = to([0; 4]);
        self.colors = Some(to);
        true
    }

    fn changed(&self) -> bool {
        self.changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::open;
    use super::*;
    use gif::{Encoder, Frame, Repeat};
    use image::AnimationDecoder;
    use std::borrow::Cow;

    /// Numbers that look like chance and are the same each time.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u16) -> u16 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % u64::from(sides)) as u16
        }
    }

    fn write(path: &std::path::Path, size: (u16, u16), frames: &[Frame<'_>]) {
        let palette: Vec<u8> = (0..8 * 3).map(|i| (i * 37 % 256) as u8).collect();
        let mut out = Encoder::new(File::create(path).unwrap(), size.0, size.1, &palette).unwrap();
        out.set_repeat(Repeat::Infinite).unwrap();
        frames.iter().for_each(|frame| out.write_frame(frame).unwrap());
    }

    /// Parts of the canvas, some beyond its edges, with holes in them, and with each way to leave.
    fn odd(dice: &mut Dice, size: (u16, u16)) -> Frame<'static> {
        let (width, height) = (1 + dice.roll(size.0 + 4), 1 + dice.roll(size.1 + 4));
        let leaves = [DisposalMethod::Any, DisposalMethod::Keep, DisposalMethod::Background, DisposalMethod::Previous];
        let indices: Vec<u8> = (0..width as usize * height as usize).map(|_| dice.roll(8) as u8).collect();
        Frame {
            width,
            height,
            left: dice.roll(size.0 + 2),
            top: dice.roll(size.1 + 2),
            dispose: leaves[usize::from(dice.roll(4))],
            transparent: (dice.roll(2) == 0).then_some(3),
            palette: (dice.roll(3) == 0).then(|| (0..24).map(|_| dice.roll(256) as u8).collect()),
            delay: 4,
            buffer: Cow::Owned(indices),
            ..Frame::default()
        }
    }

    #[test]
    fn a_canvas_that_stays_shows_what_the_image_library_shows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        let mut dice = Dice(7);
        for round in 0..60 {
            let size = (1 + dice.roll(20), 1 + dice.roll(20));
            let frames: Vec<_> = (0..12).map(|_| odd(&mut dice, size)).collect();
            write(&file, size, &frames);
            let other = image::codecs::gif::GifDecoder::new(BufReader::new(File::open(&file).unwrap())).unwrap();
            let mut ours = Gif::new(BufReader::new(File::open(&file).unwrap())).unwrap();
            let mut before = None;
            for (n, frame) in other.into_frames().enumerate() {
                let frame = frame.unwrap().into_buffer();
                assert!(ours.next().is_some());
                // What cannot be seen has any color.
                let seen = |p: &[u8]| {
                    p.as_chunks::<4>().0.iter().map(|p| if p[3] == 0 { [0; 4] } else { *p }).collect::<Vec<_>>()
                };
                let now = seen(&ours.canvas);
                assert!(now == seen(frame.as_raw()), "frame {n} of film {round}");
                assert!(ours.changed() || before.as_ref() == Some(&now), "frame {n} of film {round} is another one");
                before = Some(now);
            }
            assert!(ours.next().is_none());
        }
    }

    #[test]
    fn a_frame_that_changes_nothing_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        let plain = |width, height, color: u8| Frame {
            width,
            height,
            delay: 4,
            buffer: Cow::Owned(vec![color; usize::from(width) * usize::from(height)]),
            ..Frame::default()
        };
        write(&file, (16, 16), &[plain(16, 16, 1), plain(1, 1, 1), plain(1, 1, 2), plain(1, 1, 2), plain(16, 16, 2)]);
        let mut frames = open(file.to_str().unwrap()).unwrap().frames;
        let changed: Vec<_> = std::iter::from_fn(|| frames.next().map(|_| frames.changed())).collect();
        assert_eq!(changed, [true, false, true, false, true]);
    }

    #[test]
    fn a_frame_gets_its_colors_from_outside_and_so_does_what_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        let frame = Frame { width: 1, height: 1, buffer: Cow::Owned(vec![1]), ..Frame::default() };
        write(&file, (2, 1), &[frame]);
        let mut frames = open(file.to_str().unwrap()).unwrap().frames;
        assert!(frames.recolor(Box::new(|c| if c[3] == 0 { [9, 9, 9, 255] } else { [c[0], 0, 0, 255] })));
        frames.next().unwrap();
        assert_eq!(frames.picture((8, 8)).rgba, [111, 0, 0, 255, 9, 9, 9, 255]);
    }

    /// The frame says it has four thousand million pixels, in a film of sixteen.
    #[test]
    fn a_frame_of_huge_size_ends_the_film() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        let frame = Frame { width: 4, height: 4, buffer: Cow::Owned(vec![1; 16]), ..Frame::default() };
        write(&file, (4, 4), &[frame.clone(), frame]);
        let mut bytes = std::fs::read(&file).unwrap();
        let second = bytes.windows(10).rposition(|w| w == [0x2c, 0, 0, 0, 0, 4, 0, 4, 0, 0]).unwrap();
        bytes[second + 5..second + 9].fill(0xff);
        std::fs::write(&file, bytes).unwrap();
        let mut gif = Gif::new(BufReader::new(File::open(&file).unwrap())).unwrap();
        assert!(gif.next().is_some() && gif.next().is_none());
        assert!(gif.indices.len() == 16);
    }
}
