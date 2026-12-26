//! The decoder and encoder both speak NV12. Keep video in that format and
//! precompute the crop, zoom, pan and OLED rotation once per layer.
use super::{H, Layer, RgbaImage, W};
const ROW: usize = H as usize;
const AREA: usize = ROW * W as usize;

#[derive(Default)]
pub(super) struct Pixels {
    pub data: Vec<u8>,
    alpha: Vec<u8>,
}
impl Pixels {
    pub fn canvas() -> Self {
        let mut data = vec![128; AREA * 3 / 2];
        data[..AREA].fill(16);
        Self {
            data,
            alpha: Vec::new(),
        }
    }
    // Convert GIFs and the optional static artwork to studio-range YUV.
    // Weight chroma by opacity so clear GIF pixels do not tint edges.
    pub fn rgba(&mut self, image: &RgbaImage) {
        let w = image.width().next_multiple_of(2) as usize;
        let h = image.height().next_multiple_of(2) as usize;
        self.data.resize(w * h * 3 / 2, 0);
        self.alpha.resize(self.data.len(), 0);
        let mut opaque = true;
        for i in (0..h).step_by(2) {
            for j in (0..w).step_by(2) {
                let (mut u, mut v, mut weight) = (0, 0, 0);
                for dy in 0..2 {
                    for dx in 0..2 {
                        let x = ((j + dx) as u32).min(image.width() - 1);
                        let y = ((i + dy) as u32).min(image.height() - 1);
                        let [r, g, b, a] = image.get_pixel(x, y).0.map(i32::from);
                        let pos = (i + dy) * w + j + dx;
                        self.data[pos] = (16 + ((66 * r + 129 * g + 25 * b + 128) >> 8)) as u8;
                        self.alpha[pos] = a as u8;
                        opaque &= a == 255;
                        u += a * (-38 * r - 74 * g + 112 * b);
                        v += a * (112 * r - 94 * g - 18 * b);
                        weight += a;
                    }
                }
                let pos = w * h + (i / 2) * w + j;
                let value = |n: i32| (128 + ((n / weight.max(1) + 128) >> 8)) as u8;
                self.data[pos] = value(u);
                self.data[pos + 1] = value(v);
                self.alpha[pos..pos + 2].fill(((weight + 2) / 4) as u8);
            }
        }
        if opaque {
            self.alpha.clear()
        }
    }

    pub fn rgb(&self, width: usize, height: usize, rotation: u32, limit: usize) -> RgbaImage {
        // Sample the decoder's NV12 buffer directly at canvas resolution.
        let longest = width.max(height).max(limit);
        let w = ((width * limit + longest / 2) / longest).max(1);
        let h = ((height * limit + longest / 2) / longest).max(1);
        let image = RgbaImage::from_fn(w as u32, h as u32, |x, y| {
            let x = (x as usize * width + width / 2) / w;
            let y = (y as usize * height + height / 2) / h;
            let offset = width * height + (y / 2) * width + (x & !1);
            let luma = 298 * (i32::from(self.data[y * width + x]) - 16);
            let u = i32::from(self.data[offset]) - 128;
            let v = i32::from(self.data[offset + 1]) - 128;
            let channel = |n: i32| ((luma + n + 128) >> 8).clamp(0, 255) as u8;
            image::Rgba([
                channel(409 * v),
                channel(-100 * u - 208 * v),
                channel(516 * u),
                255,
            ])
        });
        match rotation {
            90 => image::imageops::rotate90(&image),
            180 => image::imageops::rotate180(&image),
            270 => image::imageops::rotate270(&image),
            _ => image,
        }
    }

    pub fn overlay(&self, target: &mut [u8]) {
        if self.alpha.is_empty() {
            target.copy_from_slice(&self.data);
            return;
        }
        for ((dst, src), a) in target.iter_mut().zip(&self.data).zip(&self.alpha) {
            if *a != 0 {
                *dst = blend(*dst, *src, *a);
            }
        }
    }
}

fn blend(old: u8, new: u8, opacity: u8) -> u8 {
    let a = u32::from(opacity);
    ((u32::from(new) * a + u32::from(old) * (255 - a) + 127) / 255) as u8
}

#[derive(Clone, Copy)]
struct Tap {
    a: usize,
    b: usize,
    fraction: u32,
}
fn axis(src: usize, dst: usize, step: usize, crop: super::CropAxis, reverse: bool) -> Vec<Tap> {
    let start = src as f64 * crop.start;
    let scale = src as f64 * crop.span / dst as f64;
    crop.covered(dst)
        .map(|i| {
            let value = (start + (i as f64 + 0.5) * scale - 0.5).clamp(0., (src - 1) as f64);
            let value = if reverse {
                (src - 1) as f64 - value
            } else {
                value
            };
            let a = value as usize;
            Tap {
                a: a * step,
                b: (a + 1).min(src - 1) * step,
                fraction: (value.fract() * 256.).round() as u32,
            }
        })
        .collect()
}
#[inline]
fn sample(data: &[u8], row: Tap, col: Tap, index: usize) -> u8 {
    let horizontal = |base: usize| {
        u32::from(data[base + col.a + index]) * (256 - col.fraction)
            + u32::from(data[base + col.b + index]) * col.fraction
    };
    ((horizontal(row.a) * (256 - row.fraction) + horizontal(row.b) * row.fraction + 32768) >> 16)
        as u8
}

struct Plane {
    rows: Vec<Tap>,
    cols: Vec<Tap>,
    input: usize,
    output: usize,
    left: usize,
}
impl Plane {
    fn paint<const N: usize>(&self, src: &Pixels, dst: &mut [u8]) {
        let data = &src.data[self.input..];
        let Some(alpha) = src.alpha.get(self.input..).filter(|s| !s.is_empty()) else {
            self.paint_opaque::<N>(data, dst);
            return;
        };
        for (&row, output) in self
            .rows
            .iter()
            .zip(dst[self.output..].as_chunks_mut::<ROW>().0)
        {
            for (&col, p) in self
                .cols
                .iter()
                .zip(output[self.left..].as_chunks_mut::<N>().0)
            {
                let weight = sample(alpha, row, col, 0);
                if weight == 0 {
                    continue;
                }
                for (i, d) in p.iter_mut().enumerate() {
                    let n = sample(data, row, col, i);
                    *d = if weight == 255 {
                        n
                    } else {
                        blend(*d, n, weight)
                    };
                }
            }
        }
    }

    fn paint_opaque<const N: usize>(&self, data: &[u8], dst: &mut [u8]) {
        // OLED rotation makes a full output row stride down the entire source.
        // Work in short strips to reuse those cache lines across adjacent rows.
        const STRIP: usize = 32;
        let rows = dst[self.output..].as_chunks_mut::<ROW>().0;
        for (i, cols) in self.cols.chunks(STRIP).enumerate() {
            let start = self.left + i * STRIP * N;
            for (&row, output) in self.rows.iter().zip(&mut *rows) {
                for (&col, pixel) in cols.iter().zip(output[start..].as_chunks_mut::<N>().0) {
                    for (j, value) in pixel.iter_mut().enumerate() {
                        *value = sample(data, row, col, j);
                    }
                }
            }
        }
    }
}

pub(super) struct Transform {
    y: Plane,
    uv: Plane,
}
impl Transform {
    pub fn new(layer: &Layer, width: usize, height: usize, rotation: u32) -> Self {
        let (x, w) = layer.region();
        let swap = matches!(rotation, 90 | 270);
        let (sw, sh) = if swap {
            (height, width)
        } else {
            (width, height)
        };
        let [horizontal, vertical] = super::crop(layer, sw as u32, sh as u32);
        let plane = |factor: usize| {
            let rows = axis(
                sw / factor,
                w as usize / factor,
                if swap { width } else { factor },
                horizontal,
                matches!(rotation, 90 | 180),
            );
            let mut cols = axis(
                sh / factor,
                ROW / factor,
                if swap { factor } else { width },
                vertical,
                matches!(rotation, 180 | 270),
            );
            cols.reverse();
            Plane {
                rows,
                cols,
                input: if factor == 2 { width * height } else { 0 },
                output: (if factor == 2 { AREA } else { 0 })
                    + ROW * (x as usize / factor + horizontal.covered(w as usize / factor).start),
                left: ROW - vertical.covered(ROW / factor).end * factor,
            }
        };
        Self {
            y: plane(1),
            uv: plane(2),
        }
    }
    // A transparent animation in a dedicated region only needs its own
    // previous pixels cleared. Opaque video overwrites every pixel.
    pub fn replace(&self, src: &Pixels, dst: &mut [u8]) {
        if !src.alpha.is_empty() {
            for (plane, black) in [(&self.y, 16), (&self.uv, 128)] {
                dst[plane.output..][..ROW * plane.rows.len()].fill(black);
            }
        }
        self.paint(src, dst);
    }
    pub fn paint(&self, src: &Pixels, dst: &mut [u8]) {
        self.y.paint::<1>(src, dst);
        self.uv.paint::<2>(src, dst);
    }
}
#[test]
fn opaque_strips_match_scalar_sampling_for_crops_and_rotations() {
    let mut src = Pixels::canvas();
    for (i, byte) in src.data.iter_mut().enumerate() {
        *byte = (i ^ (i >> 9)) as u8;
    }
    for (rotation, media_region) in [(0, 0), (90, 1), (180, 2), (270, 0)] {
        let layer = Layer {
            kind: 7,
            media_region,
            media_zoom: 1.17,
            media_offset_x: 0.71,
            media_offset_y: -0.53,
            media_free_pan: true,
            ..Default::default()
        };
        let transform = Transform::new(&layer, W as usize, H as usize, rotation);
        let mut opaque = Pixels::canvas();
        transform.paint(&src, &mut opaque.data);
        let mut reference = Pixels::canvas();
        src.alpha.resize(src.data.len(), 255);
        transform.paint(&src, &mut reference.data);
        src.alpha.clear();
        assert!(opaque.data == reference.data, "rotation {rotation}");
    }
}

#[test]
fn placement_covers_the_selected_oled_region_with_one_continuous_crop() {
    // A left-to-right ramp would restart at the seam if Both repeated the video.
    let mut src = Pixels::default();
    src.rgba(&RgbaImage::from_fn(64, 32, |x, _| {
        let v = 32 + x as u8 * 3;
        image::Rgba([v, v, v, 255])
    }));
    for (media_region, start, end) in [(1, 0, 1504), (2, 1504, 2288), (0, 0, 2288)] {
        let layer = Layer {
            kind: 7,
            media_region,
            ..Default::default()
        };
        let mut dst = Pixels::canvas();
        Transform::new(&layer, 64, 32, 0).replace(&src, &mut dst.data);
        let mut previous = 16;
        for (x, column) in dst.data[..AREA].as_chunks::<ROW>().0.iter().enumerate() {
            let y = column[ROW / 2];
            if (start..end).contains(&x) {
                assert!(y > 16 && y >= previous, "placement {media_region} at {x}");
                previous = y;
            } else {
                assert_eq!(y, 16, "placement {media_region} at {x}");
            }
        }
        assert!(previous > 120);
    }
}
#[test]
fn free_pan_leaves_uncovered_pixels_alone_on_both_planes() {
    let mut src = Pixels::default();
    src.rgba(&RgbaImage::from_pixel(
        16,
        16,
        image::Rgba([255, 0, 0, 255]),
    ));
    for (side, offset) in [(1, 0), (2, 1504)] {
        let l = Layer {
            kind: 7,
            media_region: side,
            media_free_pan: true,
            media_offset_x: 1.,
            media_offset_y: 1.,
            ..Default::default()
        };
        let mut dst = Pixels::canvas();
        Transform::new(&l, 16, 16, 0).replace(&src, &mut dst.data);
        let width = l.region().1 as usize;
        let filled = (offset + width / 4) * ROW + 810;
        let blank = (offset + width * 3 / 4) * ROW + 270;
        assert!(dst.data[filled] > 70);
        assert_eq!(dst.data[blank], 16);
        assert_ne!(dst.data[AREA + filled / 2 / ROW * ROW + 810], 128);
        assert_eq!(dst.data[AREA + blank / 2 / ROW * ROW + 270], 128);
    }
}
#[test]
fn nv12_rotation_and_alpha() {
    let img = RgbaImage::from_fn(8, 4, |x, _| {
        if x >= 4 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    let mut src = Pixels::default();
    src.rgba(&img);
    let mut dst = Pixels::canvas();
    let layer = Layer {
        media_region: 1,
        ..Default::default()
    };
    Transform::new(&layer, 8, 4, 0).paint(&src, &mut dst.data);
    assert_eq!(dst.data[ROW * 80], 16);
    assert!(dst.data[ROW * 1300] > 70);
    assert_eq!(dst.data[ROW * 1700], 16);
}
