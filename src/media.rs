use crate::model::*;
use image::{
    ImageEncoder, Rgba, RgbaImage,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    imageops,
};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(test)]
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};
mod cache;
mod foundation;
mod movie;
pub(crate) mod mp4;
mod picture;
mod timing;
mod widgets;
pub(crate) use movie::preview_frames;
pub(crate) use picture::FEATHER;
use widgets::widget_image;
pub(crate) use widgets::{WIDGET_PREVIEW_SCALE, widget_texture};
mod pixels;
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
pub const W: u32 = 2288;
pub const H: u32 = 1080;
#[derive(Clone, Copy)]
pub struct CropAxis {
    pub start: f64,
    pub span: f64,
}
impl CropAxis {
    // Destination pixels whose centers map inside the source. A shifted
    // layer leaves the rest of the canvas visible instead of stretching edges.
    fn covered(self, count: usize) -> std::ops::Range<usize> {
        let edge = |v: f64| {
            ((v - self.start) / self.span * count as f64 - 0.5)
                .ceil()
                .clamp(0., count as f64) as usize
        };
        edge(0.)..edge(1.)
    }
}
pub fn crop(layer: &Layer, width: u32, height: u32) -> [CropAxis; 2] {
    let w = f64::from(layer.region().1);
    let h = f64::from(H);
    let scale = (f64::from(width) / w).min(f64::from(height) / h) / layer.media_zoom.clamp(1., 20.);
    let axis = |src: u32, dst: f64, offset: f64| {
        let span = (dst * scale / f64::from(src)).min(1.);
        let limit = if layer.media_free_pan { 1. } else { 1. - span };
        CropAxis {
            start: (1. - span + offset.clamp(-1., 1.) * limit) * 0.5,
            span,
        }
    };
    [
        axis(width, w, layer.media_offset_x),
        axis(height, h, layer.media_offset_y),
    ]
}
const LIMIT: usize = 512000;
// FFmpeg is an independent fixture generator and decoder in tests only.
#[cfg(test)]
pub fn encoder() -> io::Result<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("third_party/FFmpeg/ffmpeg.exe");
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(&path)?, &mut hash)?;
    if format!("{:x}", hash.finalize())
        != "59007e8c6bd78034dcd7f8d75459e241f75b3d6240cbe26004cfdba9c8c5b262"
    {
        return Err(io::Error::other("Test encoder mismatch."));
    }
    Ok(path)
}
#[cfg(test)]
fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.creation_flags(0x08000000)
        .args(["-hide_banner", "-nostdin"])
        .stdin(Stdio::null());
    cmd
}
fn length(times: &[u32]) -> u32 {
    let max = *times.iter().max().unwrap_or(&1800);
    if max > 3600 {
        return 1800;
    }
    let error = |n: u32| {
        times
            .iter()
            .map(|l| (n % l).min(l - n % l) as f64 / *l as f64)
            .sum::<f64>()
    };
    (max..=3600)
        .step_by(max as usize)
        .min_by(|a, b| error(*a).total_cmp(&error(*b)))
        .unwrap_or(max)
}
#[cfg(test)]
pub fn prepare(
    scene: &Scene,
    dir: &Path,
    stop: &AtomicBool,
    progress: impl Fn(u32),
) -> io::Result<Option<PathBuf>> {
    prepare_stream(scene, dir, stop, progress, |_| {})
}
pub fn prepare_stream(
    scene: &Scene,
    dir: &Path,
    stop: &AtomicBool,
    progress: impl Fn(u32),
    buffered: impl FnOnce(&Path) + Send,
) -> io::Result<Option<PathBuf>> {
    let layers: Vec<_> = scene.layers.iter().rev().filter(|l| l.animated()).collect();
    if layers.is_empty() {
        return Ok(None);
    }
    let bake = !scene.layers.iter().any(Layer::live) && scene.layers.iter().any(|l| !l.animated());
    let picture = Picture {
        blend: scene.blending(),
        ..scene.picture
    };
    let edited_timing = layers
        .iter()
        .filter_map(|l| l.path())
        .any(|p| timing::Timeline::read(Path::new(p)).is_some());
    // Only reuse encodes prepared with the new frame-parallel layout.
    // Neither the old Rust cache nor the WPF cache guarantees one slice.
    let mut key = Sha256::new();
    key.update(b"Silah-60-rust-3-frame-parallel");
    if edited_timing {
        key.update(b"mp4-edit-timing-v1");
    }
    if picture != Picture::default() {
        key.update(b"picture-v1");
        key.update(serde_json::to_vec(&picture)?);
    }
    if bake || picture.blend {
        for layer in scene
            .layers
            .iter()
            .filter(|l| !l.animated() && (bake || l.kind == 7))
        {
            key.update(serde_json::to_vec(layer)?);
            if let Some(path) = layer.path() {
                let m = fs::metadata(path)?;
                key.update(serde_json::to_vec(&(m.len(), m.modified()?))?);
            }
        }
    }
    for l in &layers {
        if l.media_free_pan {
            key.update(b"source-center-v1");
        }
        let path = l
            .path()
            .ok_or_else(|| io::Error::other("Missing media path"))?;
        let m = fs::metadata(path).map_err(|e| io::Error::other(format!("{path} · {e}")))?;
        key.update(serde_json::to_vec(&(
            path,
            m.len(),
            m.modified()?,
            l.media_region,
            l.media_zoom,
            l.media_offset_x,
            l.media_offset_y,
        ))?);
    }
    fs::create_dir_all(dir)?;
    let dest = dir.join(format!("{:x}.h264", key.finalize()));
    if dest.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        cache::touch(&dest);
        return Ok(Some(dest));
    }
    movie::encode(scene, &layers, bake, &dest, stop, progress, buffered)?;
    cache::trim(dir, &dest, 256 * 1024 * 1024);
    Ok(Some(dest))
}

// Offline diagnostics exercise the packaged preview and cache with no USB access.
pub fn probe(files: &[String]) -> io::Result<PathBuf> {
    if !(1..=2).contains(&files.len()) {
        return Err(io::Error::other("Choose one or two videos."));
    }
    let mut scene = Scene::default();
    for (i, path) in files.iter().enumerate() {
        let layer = Layer {
            kind: 7,
            media_path: Some(path.clone()),
            media_region: if files.len() == 1 { 0 } else { (i + 1) as _ },
            ..Default::default()
        };
        if !layer.animated() {
            return Err(io::Error::other("Expected a video or GIF."));
        }
        thumbnail(&layer)?;
        scene.layers.push(layer);
    }
    let start = std::time::Instant::now();
    let file = prepare_stream(
        &scene,
        &home().join("rust-cache"),
        &AtomicBool::new(false),
        |_| {},
        |_| println!("Buffered {:?}", start.elapsed()),
    )?
    .ok_or_else(|| io::Error::other("No video prepared"))?;
    println!("Preparation {:?}", start.elapsed());
    Ok(file)
}

fn first_frame(l: &Layer, path: &Path) -> io::Result<image::DynamicImage> {
    let err = |e: image::ImageError| io::Error::other(e);
    let img = if l.animated()
        && !path
            .extension()
            .unwrap_or_default()
            .eq_ignore_ascii_case("gif")
    {
        movie::preview(path)?
    } else {
        image::open(path).map_err(err)?
    };
    Ok(img)
}
fn source(l: &Layer) -> io::Result<RgbaImage> {
    let path = Path::new(l.path().ok_or_else(|| io::Error::other("Missing image"))?);
    if l.kind == 6 {
        let tree = resvg::usvg::Tree::from_data(&fs::read(path)?, &Default::default())
            .map_err(io::Error::other)?;
        let mut px = resvg::tiny_skia::Pixmap::new(
            l.width.clamp(1., 4576.) as u32,
            l.height.clamp(1., 2160.) as u32,
        )
        .ok_or_else(|| io::Error::other("SVG size"))?;
        let scale = resvg::tiny_skia::Transform::from_scale(
            px.width() as f32 / tree.size().width(),
            px.height() as f32 / tree.size().height(),
        );
        resvg::render(&tree, scale, &mut px.as_mut());
        let [r, g, b, a] = rgba(&l.color);
        return Ok(RgbaImage::from_fn(px.width(), px.height(), |x, y| {
            Rgba([
                r,
                g,
                b,
                (px.pixel(x, y).unwrap().alpha() as u16 * a as u16 / 255) as u8,
            ])
        }));
    }
    let img = first_frame(l, path)?;
    let (_, w) = l.region();
    let [x, y] = crop(l, img.width(), img.height());
    let (dx, dy) = (x.covered(w as usize), y.covered(H as usize));
    let source_pixels = |axis: CropAxis, size: u32| {
        let first = ((axis.start.max(0.) * f64::from(size)).floor() as u32).min(size - 1);
        let end =
            (((axis.start + axis.span) * f64::from(size)).ceil() as u32).clamp(first + 1, size);
        (first, end - first)
    };
    let (sx, sw) = source_pixels(x, img.width());
    let (sy, sh) = source_pixels(y, img.height());
    let rendered = img
        .crop_imm(sx, sy, sw, sh)
        .resize_exact(
            dx.len() as u32,
            dy.len() as u32,
            imageops::FilterType::Triangle,
        )
        .into_rgba8();
    if rendered.dimensions() == (w, H) {
        return Ok(rendered);
    }
    let mut canvas = RgbaImage::new(w, H);
    imageops::replace(&mut canvas, &rendered, dx.start as i64, dy.start as i64);
    Ok(canvas)
}
pub fn thumbnail(l: &Layer) -> io::Result<RgbaImage> {
    // Cache a bounded, uncropped frame. Moving, zooming or changing the
    // screen region then needs only a new texture rectangle in the editor.
    if l.kind == 7 {
        let path = Path::new(l.path().ok_or_else(|| io::Error::other("Missing media"))?);
        let img = first_frame(l, path)?;
        return Ok(if img.width().max(img.height()) > 1280 {
            img.thumbnail(1280, 1280).into_rgba8()
        } else {
            img.into_rgba8()
        });
    }
    let img = source(l)?;
    Ok(imageops::thumbnail(
        &img,
        img.width().min(1000),
        ((img.height() as f32) * (1000. / img.width() as f32).min(1.)) as u32,
    ))
}

pub(crate) fn text_mask(
    family: &str,
    size: f32,
    text: &str,
) -> io::Result<(image::GrayImage, image::math::Rect)> {
    let (mask, ink, _) = measured_mask(family, size, text)?;
    Ok((mask, ink))
}

fn measured_mask(
    family: &str,
    size: f32,
    text: &str,
) -> io::Result<(image::GrayImage, image::math::Rect, bool)> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{Foundation::SIZE, Graphics::Gdi::*};
    let name: Vec<u16> = family.encode_utf16().chain([0]).collect();
    let text: Vec<u16> = text.encode_utf16().take(4096).collect();
    // Render only the glyph run, not a second full display. The DC owns no borrowed
    // objects after DeleteDC. Copy coverage before disposing of the DIB.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return Err(io::Error::last_os_error());
        }
        let font = CreateFontW(
            -(size.clamp(4., 600.) as i32),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            name.as_ptr(),
        );
        SelectObject(dc, font);
        let mut metrics = TEXTMETRICW::default();
        let bitmap = GetTextMetricsW(dc, &mut metrics) != 0
            && metrics.tmPitchAndFamily & (TMPF_VECTOR | TMPF_TRUETYPE) == 0;
        let mut size = SIZE::default();
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
        let w = size.cx.clamp(1, 4576);
        let h = size.cy.clamp(1, 1080);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            DeleteDC(dc);
            DeleteObject(font);
            return Err(io::Error::other("Cannot create text mask"));
        }
        SelectObject(dc, bmp);
        SetBkColor(dc, 0);
        SetTextColor(dc, 0xffffff);
        TextOutW(dc, 0, 0, text.as_ptr(), text.len() as i32);
        GdiFlush();
        let b = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize);
        let (mut ix, mut iy) = (w as u32, h as u32);
        let (mut right, mut bottom) = (0, 0);
        let mask = image::GrayImage::from_fn(w as u32, h as u32, |x, y| {
            let alpha = b[((y * w as u32 + x) * 4) as usize];
            if alpha != 0 {
                ix = ix.min(x);
                iy = iy.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
            image::Luma([alpha])
        });
        DeleteDC(dc);
        DeleteObject(font);
        DeleteObject(bmp);
        let ink = image::math::Rect {
            x: ix,
            y: iy,
            width: right.saturating_sub(ix),
            height: bottom.saturating_sub(iy),
        };
        Ok((mask, ink, bitmap))
    }
}
// The device accepts portrait scans. Draw only occupied pixels into that
// orientation so a changed temperature doesn't rotate a second full framebuffer.
fn render(scene: &Scene, s: &Snapshot, overlay: bool, portrait: bool) -> io::Result<RgbaImage> {
    render_layers(scene, s, overlay, portrait, false)
}

pub fn preset_preview(scene: &Scene, s: &Snapshot) -> io::Result<RgbaImage> {
    let image = render_layers(scene, s, false, false, true)?;
    Ok(imageops::thumbnail(&image, 458, 216))
}

fn render_layers(
    scene: &Scene,
    s: &Snapshot,
    overlay: bool,
    portrait: bool,
    preview: bool,
) -> io::Result<RgbaImage> {
    let (width, height) = if portrait { (H, W) } else { (W, H) };
    let mut img = if overlay {
        RgbaImage::new(width, height)
    } else {
        RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]))
    };
    let blend = |dst: &mut RgbaImage, src: &RgbaImage, x: i64, y: i64| {
        if !portrait {
            return imageops::overlay(dst, src, x, y);
        }
        use image::Pixel;
        for (a, b, p) in src.enumerate_pixels() {
            let i = x + a as i64;
            let j = y + b as i64;
            if p[3] != 0 && (0..W as i64).contains(&i) && (0..H as i64).contains(&j) {
                let pixel = dst.get_pixel_mut(H - 1 - j as u32, i as u32);
                if p[3] == 255 {
                    *pixel = *p
                } else {
                    pixel.blend(p)
                }
            }
        }
    };
    let blending = scene.blending();
    if blending
        && let Some(pair) = scene.split_background()
        && (preview || !pair.iter().any(|l| l.animated()))
    {
        let mut background = picture::backgrounds(pair, scene.picture, false)?;
        picture::blend_image(&mut background);
        img = if portrait {
            imageops::rotate90(&background)
        } else {
            background
        };
    }
    for l in scene
        .layers
        .iter()
        .rev()
        .filter(|l| (!blending || l.kind != 7) && (preview || !l.animated()))
    {
        let x = l.x.clamp(-5000., 5000.) as i64;
        let y = l.y.clamp(-3000., 3000.) as i64;
        let color = rgba(&l.color);
        match l.kind {
            WIDGET => {
                if let Some(w) = &l.widget
                    && w.widget_opacity != 0
                {
                    blend(
                        &mut img,
                        &widget_image(w, &l.font_family, s, w.scale)?,
                        x,
                        y,
                    );
                }
            }
            6 => blend(&mut img, &source(l)?, x, y),
            7 => {
                let mut image = source(l)?;
                scene.picture.adjust_image(&mut image);
                blend(&mut img, &image, l.region().0 as i64, 0);
            }
            4 | 5 => {
                let (w, h) = (
                    l.width.clamp(1., 4576.) as u32,
                    l.height.clamp(1., 2160.) as u32,
                );
                let shape = RgbaImage::from_fn(w, h, |a, b| {
                    let dx = (a as f32 + 0.5 - w as f32 / 2.).abs();
                    let dy = (b as f32 + 0.5 - h as f32 / 2.).abs();
                    let inside = if l.kind == 5 {
                        (dx * 2. / w as f32).powi(2) + (dy * 2. / h as f32).powi(2) <= 1.
                    } else {
                        let r = 28f32.min(w.min(h) as f32 / 2.);
                        (dx - w as f32 / 2. + r).max(0.).powi(2)
                            + (dy - h as f32 / 2. + r).max(0.).powi(2)
                            <= r * r
                    };
                    if inside { Rgba(color) } else { Rgba([0; 4]) }
                });
                blend(&mut img, &shape, x, y)
            }
            _ => {
                let text = l.label(s);
                if text.is_empty() {
                    continue;
                }
                let (mask, ink) = text_mask(&l.font_family, l.font_size, &text)?;
                let mut draw = |c: [u8; 4], offset: i64| {
                    let run = RgbaImage::from_fn(mask.width(), mask.height(), |a, b| {
                        Rgba([
                            c[0],
                            c[1],
                            c[2],
                            (mask.get_pixel(a, b)[0] as u16 * c[3] as u16 / 255) as u8,
                        ])
                    });
                    blend(
                        &mut img,
                        &run,
                        x - ink.x as i64 + offset,
                        y - ink.y as i64 + offset,
                    )
                };
                if l.text_shadow {
                    draw([0, 0, 0, 170], (l.font_size * 0.075).max(5.) as i64)
                }
                draw(color, 0);
            }
        }
    }
    Ok(img)
}
pub fn encode(scene: &Scene, s: &Snapshot, png: bool) -> io::Result<Vec<u8>> {
    let frame = render(scene, s, png, true)?;
    let mut out = vec![];
    if png {
        // Overlays without a still background are mostly transparent, with repeated RGBA runs.
        // Keep the same pixels and dimensions while reducing USB payload size.
        let still = scene.layers.iter().any(|l| l.kind == 7 && !l.animated());
        let modes = [
            (CompressionType::Default, FilterType::NoFilter),
            (CompressionType::Fast, FilterType::Sub),
            (CompressionType::Default, FilterType::Adaptive),
        ];
        for (compression, filter) in modes.into_iter().skip(usize::from(still)) {
            out.clear();
            PngEncoder::new_with_quality(&mut out, compression, filter)
                .write_image(&frame, H, W, image::ExtendedColorType::Rgba8)
                .map_err(io::Error::other)?;
            if out.len() <= LIMIT {
                break;
            }
        }
    } else {
        let rgb = image::DynamicImage::ImageRgba8(frame).into_rgb8();
        for q in [94, 88, 80, 70, 58, 45, 32, 20] {
            out.clear();
            JpegEncoder::new_with_quality(&mut out, q)
                .encode(&rgb, H, W, image::ExtendedColorType::Rgb8)
                .map_err(io::Error::other)?;
            if out.len() <= LIMIT {
                break;
            }
        }
    }
    if out.len() > LIMIT {
        return Err(io::Error::other("Image exceeds the OLED 512 KB limit"));
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relic_overlay_preserves_every_pixel_with_smaller_transfers() {
        for layer in [
            Layer::new_widget(Widget {
                scale: 2.67,
                ..Widget::default()
            }),
            Layer {
                kind: 1,
                ..Default::default()
            },
        ] {
            let scene = Scene {
                layers: vec![layer],
                ..Scene::default()
            };
            let sample = Snapshot {
                cpu: Some(65.),
                liquid: Some(31.),
                gpu: Some(53.),
                ..Default::default()
            };
            let frame = render(&scene, &sample, true, true).unwrap();
            let mut previous = vec![];
            PngEncoder::new_with_quality(&mut previous, CompressionType::Fast, FilterType::Sub)
                .write_image(&frame, H, W, image::ExtendedColorType::Rgba8)
                .unwrap();
            let png = encode(&scene, &sample, true).unwrap();
            assert!(
                png.len() < previous.len(),
                "{} vs {}",
                png.len(),
                previous.len()
            );
            assert_eq!(image::load_from_memory(&png).unwrap().into_rgba8(), frame);
        }
    }
    #[test]
    #[ignore = "requires the pinned optional encoder"]
    fn two_screen_video_cache() {
        let dir = std::env::temp_dir().join(format!("silah-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = encoder().unwrap();
        let mut scene = Scene::default();
        for (region, color) in [(1, "blue"), (2, "red")] {
            let file = dir.join(format!("{region}.mp4"));
            assert!(
                command(&exe)
                    .args([
                        "-y",
                        "-loglevel",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        &format!("color={color}:s=160x120:r=30:d=0.2"),
                        "-an",
                        "-c:v",
                        "libx264"
                    ])
                    .arg(&file)
                    .status()
                    .unwrap()
                    .success()
            );
            scene.layers.push(Layer {
                kind: 7,
                media_path: Some(file.to_str().unwrap().into()),
                media_region: region,
                ..Default::default()
            });
        }
        let stop = AtomicBool::new(false);
        let now = std::time::Instant::now();
        let file = prepare(&scene, &dir, &stop, |_| {}).unwrap().unwrap();
        let elapsed = now.elapsed();
        assert!(file.metadata().unwrap().len() > 1000);
        let old = file.metadata().unwrap().modified().unwrap();
        scene.layers.insert(
            0,
            Layer {
                kind: 1,
                ..Default::default()
            },
        );
        let now = std::time::Instant::now();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(
            prepare(&scene, &dir, &stop, |_| {}).unwrap(),
            Some(file.clone())
        );
        println!("First encode {elapsed:?}, warm cache {:?}", now.elapsed());
        assert_eq!(old, file.metadata().unwrap().modified().unwrap());
        let decode = |path: &Path| {
            command(&exe)
                .args(["-loglevel", "error", "-i"])
                .arg(path)
                .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                .output()
                .unwrap()
                .stdout
        };
        let data = decode(&file);
        assert_eq!(data.len(), 1080 * 2288 * 3);
        assert!(data[(500 * 1080 + 540) * 3 + 2] > 220);
        assert!(data[(1920 * 1080 + 540) * 3] > 220);
        scene.picture.blend = true;
        assert!(prepare(&scene, &dir, &stop, |_| {}).is_err());
        stop.store(false, Ordering::Relaxed);
        let blended = prepare(&scene, &dir, &stop, |_| {}).unwrap().unwrap();
        assert_ne!(file, blended);
        let frame = decode(&blended);
        for x in [1503, 1504] {
            let i = (x * 1080 + 540) * 3;
            assert!((90..165).contains(&frame[i]) && (90..165).contains(&frame[i + 2]));
        }
        // One still and one moving side need the same seam even when there
        // is a separate, live temperature overlay.
        let mut mixed = scene.clone();
        let still = dir.join("curve.png");
        RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]))
            .save(&still)
            .unwrap();
        mixed.layers[2].media_path = Some(still.to_string_lossy().into_owned());
        mixed.picture.contrast = -100;
        let mixed_file = prepare(&mixed, &dir, &stop, |_| {}).unwrap().unwrap();
        let pixels = decode(&mixed_file);
        // At zero contrast, video blue has mid-gray luma and retains its UV.
        // It mixes with the clamped red still before conversion back to RGB.
        for (x, expected) in [
            (500, [99, 99, 255]),
            (1504, [177, 75, 203]),
            (1920, [255, 51, 51]),
        ] {
            let rgb = &pixels[(x * 1080 + 540) * 3..][..3];
            assert!(
                rgb.iter()
                    .zip(expected)
                    .all(|(v, want)| v.abs_diff(want) < 9),
                "{x} {rgb:?}"
            );
        }
        stop.store(true, Ordering::Relaxed);
        scene.picture.blend = false;
        scene.picture.vibrance = -100;
        assert!(prepare(&scene, &dir, &stop, |_| {}).is_err());
        scene.picture.vibrance = 0;
        scene.layers[1].media_zoom = 2.;
        assert!(prepare(&scene, &dir, &stop, |_| {}).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn aligned_loops() {
        assert_eq!(length(&[120, 180]), 360);
        assert_eq!(length(&[6000]), 1800)
    }
    #[test]
    fn sparse_text_matches_reference_rotation() {
        let scene = Scene {
            layers: vec![
                Layer {
                    kind: 1,
                    text_shadow: true,
                    color: "#B036DEF4".into(),
                    ..Default::default()
                },
                Layer {
                    kind: 5,
                    width: 500.,
                    height: 280.,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let snapshot = Snapshot {
            cpu: Some(52.),
            ..Default::default()
        };
        let reference = imageops::rotate90(&render(&scene, &snapshot, true, false).unwrap());
        let start = std::time::Instant::now();
        let png = encode(&scene, &snapshot, true).unwrap();
        println!(
            "Sparse OLED frame in {:?}, {} bytes",
            start.elapsed(),
            png.len()
        );
        let actual = image::load_from_memory(&png).unwrap().into_rgba8();
        for ((x, y, p), q) in actual.enumerate_pixels().zip(reference.pixels()) {
            assert_eq!(p, q, "pixel {x},{y}");
        }
    }
    #[test]
    fn rotates_and_preserves_alpha() {
        let scene = Scene {
            layers: vec![Layer {
                kind: 4,
                color: "#FFAA1122".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let b = encode(&scene, &Snapshot::default(), true).unwrap();
        let p = image::load_from_memory(&b).unwrap().into_rgba8();
        assert_eq!(p.dimensions(), (1080, 2288));
        assert_eq!(p[(0, 0)][3], 0);
        assert_eq!(p[(850, 300)].0, [170, 17, 34, 255]);
    }
}
