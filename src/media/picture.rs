use super::{H, Layer, Picture, RgbaImage, W, imageops, io};

pub(crate) const FEATHER: usize = 56;
const SEAM: usize = 1504;

// Smoothstep between reflected edge strips. Every column participates once.
fn weight(distance: usize) -> u32 {
    let t = (distance as f32 + 0.5) / FEATHER as f32;
    (128. * (1. - t * t * (3. - 2. * t))).round() as u32
}

fn mix(a: &mut [u8], b: &mut [u8], w: u32) {
    for (left, right) in a.iter_mut().zip(b) {
        let (x, y) = (u32::from(*left), u32::from(*right));
        *left = ((x * (256 - w) + y * w + 128) >> 8) as u8;
        *right = ((y * (256 - w) + x * w + 128) >> 8) as u8;
    }
}

pub(super) fn backgrounds(
    pair: [&Layer; 2],
    picture: Picture,
    still_only: bool,
) -> io::Result<RgbaImage> {
    let mut img = RgbaImage::from_pixel(W, H, image::Rgba([0, 0, 0, 255]));
    for layer in pair {
        if !still_only || !layer.animated() {
            let mut side = super::source(layer)?;
            picture.adjust_image(&mut side);
            imageops::overlay(&mut img, &side, i64::from(layer.region().0), 0);
        }
    }
    Ok(img)
}

pub(super) fn blend_image(image: &mut RgbaImage) {
    for row in image.as_mut().as_chunks_mut::<{ W as usize * 4 }>().0 {
        let (left, right) = row.split_at_mut(SEAM * 4);
        for d in 0..FEATHER {
            let a = (SEAM - 1 - d) * 4;
            mix(&mut left[a..a + 3], &mut right[d * 4..d * 4 + 3], weight(d));
        }
    }
}

pub(super) fn blend_video(data: &mut [u8]) {
    // After rotation each column is a row. UV covers two columns per row.
    let (y, uv) = data.split_at_mut((W * H) as usize);
    let stride = H as usize;
    for (plane, factor) in [(y, 1), (uv, 2)] {
        let (left, right) = plane.split_at_mut(SEAM / factor * stride);
        for (d, (a, b)) in left
            .rchunks_exact_mut(stride)
            .zip(right.chunks_exact_mut(stride))
            .take(FEATHER / factor)
            .enumerate()
        {
            mix(a, b, weight(d * factor));
        }
    }
}

impl Picture {
    // Match the studio-range BT.601 conversion in pixels.rs. Contrast changes
    // luma around middle gray. Vibrance tapers off as chroma approaches full scale.
    pub(crate) fn factors(self) -> [f32; 2] {
        [
            f32::from(self.vibrance) / 100.,
            1. + f32::from(self.contrast) / 100.,
        ]
    }

    pub(super) fn adjust_image(self, image: &mut RgbaImage) {
        if !self.color_changed() {
            return;
        }
        let [vibrance, contrast] = self.factors();
        for pixel in image.pixels_mut() {
            let [r, g, b, _] = pixel.0.map(f32::from);
            let y = 0.299 * r + 0.587 * g + 0.114 * b;
            let chroma = ((b - y).abs() / 0.886).max((r - y).abs() / 0.701) / 255.;
            let scale = 1. + vibrance * (1. - chroma.min(1.));
            let light = ((y - 127.5) * contrast + 127.5).clamp(0., 255.);
            for c in &mut pixel.0[..3] {
                *c = (light + (f32::from(*c) - y) * scale).round() as u8;
            }
        }
    }
}

// A movie uses the same grade for every source and frame. Evaluate the
// original equations once for every possible NV12 value, before resampling.
pub(super) struct VideoGrade {
    luma: Option<[u8; 256]>,
    chroma: Option<Box<[[u8; 2]]>>,
}

impl VideoGrade {
    pub fn new(picture: Picture) -> Self {
        let [vibrance, contrast] = picture.factors();
        let luma = (picture.contrast != 0).then(|| {
            std::array::from_fn(|n| {
                let adjusted = (n as f32 - 125.5) * contrast + 125.5;
                adjusted.round().clamp(16., 235.) as u8
            })
        });
        let chroma = (picture.vibrance != 0).then(|| {
            (0..=u16::MAX)
                .map(|n| {
                    let [u, v] = n.to_le_bytes().map(|x| f32::from(x) - 128.);
                    let chroma = (u.abs().max(v.abs()) / 112.).min(1.);
                    let scale = 1. + vibrance * (1. - chroma);
                    let channel = |n: f32| (128. + n * scale).round().clamp(16., 240.) as u8;
                    [channel(u), channel(v)]
                })
                .collect()
        });
        Self { luma, chroma }
    }

    pub fn apply(&self, data: &mut [u8]) {
        let (y, uv) = data.split_at_mut(data.len() / 3 * 2);
        if let Some(table) = &self.luma {
            for value in y {
                *value = table[usize::from(*value)];
            }
        }
        if let Some(table) = &self.chroma {
            for pair in uv.as_chunks_mut::<2>().0 {
                *pair = table[usize::from(u16::from_le_bytes(*pair))];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::pixels::Pixels;
    use image::Rgba;

    #[test]
    fn picture_adjustments_match_video_and_keep_alpha() {
        let source = RgbaImage::from_pixel(2, 2, Rgba([141, 90, 80, 184]));
        for (vibrance, contrast) in [(0, 0), (90, 0), (-100, 0), (0, -100), (-30, 42)] {
            let picture = Picture {
                vibrance,
                contrast,
                blend: false,
            };
            let mut video = Pixels::default();
            video.rgba(&source);
            VideoGrade::new(picture).apply(&mut video.data);
            let frame = video.rgb(2, 2, 0, 2);
            let mut image = source.clone();
            picture.adjust_image(&mut image);
            let [r, g, b, a] = image[(0, 0)].0;
            assert_eq!(a, 184);
            if !picture.color_changed() {
                assert_eq!(image, source);
            }
            if vibrance == -100 {
                assert!(r > b && r - b < 20);
            }
            if vibrance > 0 {
                assert!(r > 141 && b < 80);
            }
            for (i, c) in [r, g, b].into_iter().enumerate() {
                assert!(c.abs_diff(frame[(0, 0)][i]) <= 3);
            }
        }
    }

    #[test]
    fn thumbnail_and_device_blend_only_the_background() {
        use crate::model::{Scene, Snapshot};
        let dir = std::env::temp_dir().join(format!("silah-stills-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut scene = Scene::default();
        for (media_region, color) in [(2, [0, 0, 255, 255]), (1, [255, 0, 0, 255])] {
            let path = dir.join(format!("{media_region}.png"));
            RgbaImage::from_pixel(4, 4, Rgba(color))
                .save(&path)
                .unwrap();
            scene.layers.push(Layer {
                kind: 7,
                media_region,
                media_path: Some(path.to_string_lossy().into_owned()),
                ..Default::default()
            });
        }
        scene.layers.insert(
            0,
            Layer {
                kind: 4,
                x: 1454.,
                y: 490.,
                width: 100.,
                height: 100.,
                color: "#00FF00".into(),
                ..Default::default()
            },
        );
        scene.picture.blend = true;
        let snapshot = Snapshot::default();
        let output = crate::media::render(&scene, &snapshot, false, true).unwrap();
        assert_eq!(output[(540, 1504)].0, [0, 255, 0, 255]);
        assert_eq!(output[(100, 1504)].0, [128, 0, 128, 255]);
        scene.picture.contrast = -100;
        let card = crate::media::preset_preview(&scene, &snapshot).unwrap();
        assert_eq!(card.dimensions(), (458, 216));
        assert_eq!(card[(301, 108)].0, [0, 255, 0, 255]);
        assert_eq!(card[(40, 50)].0, [255, 51, 51, 255]);
        scene.layers[1].media_region = 0;
        assert!(!scene.blending());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn feather_is_smooth_and_leaves_the_rest_of_each_side_intact() {
        let mut image = RgbaImage::from_fn(W, 1, |x, _| {
            if x < SEAM as u32 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        blend_image(&mut image);
        let red = |x: usize| image[(x as u32, 0)][0];
        assert_eq!(red(SEAM - FEATHER - 1), 255);
        assert_eq!(red(SEAM + FEATHER), 0);
        assert_eq!(red(SEAM - 1), 128);
        assert_eq!(red(SEAM), 128);
        for x in SEAM - FEATHER..SEAM + FEATHER {
            assert!(red(x) >= red(x + 1) && red(x) - red(x + 1) <= 4);
        }
        let mut video = Pixels::canvas();
        let stride = H as usize;
        video.data[..SEAM * stride].fill(216);
        blend_video(&mut video.data);
        assert_eq!(video.data[(SEAM - 1) * stride], 116);
        assert_eq!(video.data[SEAM * stride], 116);
        assert_eq!(video.data[(SEAM + FEATHER) * stride], 16);
    }
}
