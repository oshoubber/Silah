//! One-time OLED preparation. The editor never encodes while dragging, and
//! playback only reads completed H.264 files.
use super::{
    foundation::{Encoder, Reader, Session},
    pixels::{Pixels, Transform},
    *,
};
use image::{AnimationDecoder, ImageDecoder, codecs::gif::GifDecoder};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Write},
};
use windows::Win32::Media::MediaFoundation::IMFSample;
const SECOND: u64 = 10_000_000;

fn cancelled(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(io::Error::other("Preparation cancelled"));
    }
    Ok(())
}

pub(super) fn preview(path: &Path) -> io::Result<image::DynamicImage> {
    let session = Session::open()?;
    let mut reader = Reader::open(&session, path).map_err(|e| video_error(path, e))?;
    let (_, sample) = reader
        .next()?
        .ok_or_else(|| io::Error::other("No video frame to preview"))?;
    let mut frame = Pixels::default();
    reader.copy(&sample, &mut frame.data)?;
    Ok(image::DynamicImage::ImageRgba8(frame.rgb(
        reader.width,
        reader.height,
        reader.rotation,
        reader.width.max(reader.height),
    )))
}

// Stream uncropped frames with the source presentation time. The editor
// controls pacing and cancels by returning false, including on a long loop.
pub(crate) fn preview_frames(
    path: &Path,
    mut emit: impl FnMut(std::time::Duration, RgbaImage) -> bool,
) -> io::Result<()> {
    const EDGE: usize = 960;
    let timestamp = |ticks: u64| std::time::Duration::from_nanos(ticks.saturating_mul(100));
    let mut base: u64 = 0;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
    {
        loop {
            let mut count = 0;
            for frame in gif_frames(path)? {
                let frame = frame.map_err(io::Error::other)?;
                let (n, d) = frame.delay().numer_denom_ms();
                let delay = u64::from(n) * 10_000 / u64::from(d);
                let image = frame.into_buffer();
                let longest = image.width().max(image.height());
                let image = if longest > EDGE as u32 {
                    let size = |n: u32| ((n * EDGE as u32 + longest / 2) / longest).max(1);
                    imageops::resize(
                        &image,
                        size(image.width()),
                        size(image.height()),
                        imageops::FilterType::Nearest,
                    )
                } else {
                    image
                };
                if !emit(timestamp(base), image) {
                    return Ok(());
                }
                base += if delay < 200_000 { 1_000_000 } else { delay };
                count += 1;
            }
            match count {
                0 => return Err(io::Error::other("Empty GIF")),
                1 => return Ok(()),
                _ => {}
            }
        }
    }
    let session = Session::open()?;
    let mut reader = Reader::open(&session, path).map_err(|e| video_error(path, e))?;
    let mut frame = Pixels::default();
    loop {
        let mut last = None;
        let mut count = 0;
        while let Some((pts, sample)) = reader.next()? {
            if last.is_some_and(|t| t >= pts) {
                continue;
            }
            reader.copy(&sample, &mut frame.data)?;
            let image = frame.rgb(reader.width, reader.height, reader.rotation, EDGE);
            if !emit(timestamp(base.saturating_add(pts)), image) {
                return Ok(());
            }
            last = Some(pts);
            count += 1;
        }
        let last = last.ok_or_else(|| io::Error::other("No video frame to preview"))?;
        if count == 1 {
            return Ok(());
        }
        base = base.saturating_add(reader.duration.max(last.saturating_add(1)));
        reader.rewind()?;
    }
}

fn video_error(path: &Path, err: io::Error) -> io::Error {
    eprintln!("Video input failed: {err}");
    io::Error::other(format!(
        "Windows couldn't read {}. Try an H.264 MP4 or GIF.",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}

fn gif_frames(path: &Path) -> io::Result<image::Frames<'static>> {
    let mut decoder =
        GifDecoder::new(BufReader::new(File::open(path)?)).map_err(io::Error::other)?;
    decoder
        .set_limits(image::Limits::default())
        .map_err(io::Error::other)?;
    Ok(decoder.into_frames())
}

struct Animation {
    path: PathBuf,
    frames: image::Frames<'static>,
    until: u64,
}
impl Animation {
    fn open(path: &Path, stop: &AtomicBool) -> io::Result<(Self, usize, usize, u64)> {
        // Read GIF timing without decompressing its images or retaining a frame list.
        let mut options = gif::DecodeOptions::new();
        options.skip_frame_decoding(true);
        let mut decoder = options
            .read_info(BufReader::new(File::open(path)?))
            .map_err(io::Error::other)?;
        let (w, h) = (decoder.width() as usize, decoder.height() as usize);
        if w == 0 || h == 0 || w * h > 24_000_000 {
            return Err(io::Error::other(
                "GIF dimensions are outside the supported range.",
            ));
        }
        let mut duration = 0u64;
        while let Some(frame) = decoder.read_next_frame().map_err(io::Error::other)? {
            cancelled(stop)?;
            duration += if frame.delay < 2 {
                10
            } else {
                u64::from(frame.delay)
            } * 100_000;
            if duration > 60 * SECOND {
                break;
            }
        }
        if duration == 0 {
            return Err(io::Error::other("Empty GIF"));
        }
        Ok((
            Self {
                path: path.into(),
                frames: gif_frames(path)?,
                until: 0,
            },
            w.next_multiple_of(2),
            h.next_multiple_of(2),
            duration,
        ))
    }
}

enum Stream {
    Gif(Animation),
    Video {
        reader: Reader,
        next: Option<(u64, IMFSample)>,
    },
}
struct Clip {
    stream: Stream,
    period: u32,
    pixels: Pixels,
    transform: Transform,
}

impl Clip {
    fn open(session: &Session, layer: &Layer, stop: &AtomicBool) -> io::Result<Self> {
        let path = Path::new(
            layer
                .path()
                .ok_or_else(|| io::Error::other("Select a media file"))?,
        );
        let (stream, width, height, rotation, ticks) = if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("gif"))
        {
            let (animation, w, h, t) = Animation::open(path, stop)?;
            (Stream::Gif(animation), w, h, 0, t)
        } else {
            let mut reader = Reader::open(session, path).map_err(|e| video_error(path, e))?;
            let next = reader.next()?;
            if next.is_none() {
                return Err(io::Error::other("Empty video"));
            }
            let (w, h, rotation, t) = (
                reader.width,
                reader.height,
                reader.rotation,
                reader.duration,
            );
            (Stream::Video { reader, next }, w, h, rotation, t)
        };
        let period = ((ticks.min(61 * SECOND) * 60 + SECOND / 2) / SECOND).max(1) as u32;
        Ok(Self {
            stream,
            period,
            pixels: Pixels::default(),
            transform: Transform::new(layer, width, height, rotation),
        })
    }

    fn advance(&mut self, frame: u32, stop: &AtomicBool) -> io::Result<bool> {
        let position = frame % self.period;
        let time = (position as u64 * SECOND + 30) / 60;
        let rewind = position == 0 && frame > 0;
        match &mut self.stream {
            Stream::Video { reader, next } => {
                if rewind {
                    reader.rewind()?;
                    *next = reader.next()?;
                    if next.is_none() {
                        return Err(io::Error::other("Could not restart video"));
                    }
                }
                let mut latest = None;
                while next.as_ref().is_some_and(|(t, _)| *t <= time + 1) {
                    cancelled(stop)?;
                    latest = next.take();
                    *next = reader.next()?;
                }
                if let Some((_, sample)) = latest {
                    reader.copy(&sample, &mut self.pixels.data)?;
                    return Ok(true);
                }
            }
            Stream::Gif(gif) => {
                if rewind {
                    gif.frames = gif_frames(&gif.path)?;
                    gif.until = 0;
                }
                if time >= gif.until {
                    cancelled(stop)?;
                    let Some(frame) = gif.frames.next() else {
                        return Ok(false);
                    };
                    let frame = frame.map_err(io::Error::other)?;
                    let (n, d) = frame.delay().numer_denom_ms();
                    let delay = u64::from(n) * 10_000 / u64::from(d);
                    gif.until += if delay < 200_000 { 1_000_000 } else { delay };
                    self.pixels.rgba(frame.buffer());
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

pub(super) fn encode(
    scene: &Scene,
    layers: &[&Layer],
    bake: bool,
    dest: &Path,
    stop: &AtomicBool,
    progress: impl Fn(u32),
    buffered: impl FnOnce(&Path) + Send,
) -> io::Result<()> {
    cancelled(stop)?;
    let session = Session::open()?;
    let mut clips = layers
        .iter()
        .map(|l| Clip::open(&session, l, stop))
        .collect::<io::Result<Vec<_>>>()?;
    let periods = clips.iter().map(|c| c.period).collect::<Vec<_>>();
    if periods.iter().any(|&n| n > 3600) && scene.layers.iter().any(Layer::live) {
        return Err(io::Error::other(
            "Use clips up to 60 seconds with live overlays",
        ));
    }
    let count = length(&periods);
    let art = if bake {
        let mut overlay = Pixels::default();
        overlay.rgba(&render(scene, &Snapshot::default(), true, true)?);
        Some(overlay)
    } else {
        None
    };
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let tmp = Temporary(dest.with_extension(format!("{}-{serial}.part", std::process::id())));
    // Decode and compose while Media Foundation consumes the previous frame.
    // Bounded handoff keeps memory constant even for a long clip.
    std::thread::scope(|scope| -> io::Result<()> {
        let (frames, input) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
        let (recycle, buffers) = std::sync::mpsc::channel();
        let path = &tmp.0;
        let writer = scope.spawn(move || -> io::Result<()> {
            let session = Session::open()?;
            let mut encoder = Encoder::new(&session).map_err(|e| {
                io::Error::other(format!("Windows H.264 encoder unavailable ({e})"))
            })?;
            let mut file = BufWriter::new(File::create(path)?);
            let mut buffered = Some(buffered);
            let started = std::time::Instant::now();
            for frame in 0..count {
                let Ok(data) = input.recv() else {
                    return Err(io::Error::other("Frame production stopped"));
                };
                cancelled(stop)?;
                encoder.push(frame, &data, &mut file)?;
                let _ = recycle.send(data);
                // Publish only a read handle to the private work file. Keep a lead
                // for slower encoders, and leave short clips on the complete-file path.
                let done = frame + 1;
                if buffered.is_some() && done >= 45 && done < count && done.is_multiple_of(15) {
                    let remaining = count - done;
                    let budget = f64::from(count) / 60.;
                    let estimate =
                        started.elapsed().as_secs_f64() * f64::from(remaining) / f64::from(done);
                    if estimate * 1.12 <= budget && file.get_ref().metadata()?.len() > 220_000 {
                        file.flush()?;
                        buffered.take().unwrap()(path);
                    }
                }
            }
            encoder.finish(&mut file, count)?;
            file.flush()?;
            Ok(())
        });
        let mut canvas = Pixels::canvas();
        let grade = picture::VideoGrade::new(scene.picture);
        let blending = scene.blending();
        if blending
            && let Some(pair) = scene.split_background()
            && pair.iter().any(|l| !l.animated())
        {
            let still = picture::backgrounds(pair, scene.picture, true)?;
            canvas.rgba(&imageops::rotate90(&still));
        }
        // In the common front + curve layout an unchanged 10 Hz GIF can stay
        // in the assembled surface through five 60 Hz video frames.
        let separate = blending
            || !bake
                && (layers.len() == 1
                    || matches!(layers,
        [a,b] if matches!((a.media_region,b.media_region),(1,2)|(2,1))));
        let mut last = 0;
        for frame in 0..count {
            let percent = 100 * frame / count;
            if percent >= last + 2 {
                progress(percent);
                last = percent;
            }
            cancelled(stop)?;
            let mut changed = false;
            for clip in &mut clips {
                if clip.advance(frame, stop)? {
                    // Only grade freshly decoded pixels. Repeated frames retain
                    // the prior result, and overlays are composited afterwards.
                    grade.apply(&mut clip.pixels.data);
                    if separate {
                        clip.transform.replace(&clip.pixels, &mut canvas.data);
                    } else {
                        changed = true;
                    }
                }
            }
            if changed {
                let (y, uv) = canvas.data.split_at_mut((W * H) as usize);
                y.fill(16);
                uv.fill(128);
                for clip in &clips {
                    clip.transform.paint(&clip.pixels, &mut canvas.data);
                }
                if !blending && let Some(art) = &art {
                    art.overlay(&mut canvas.data)
                }
            }
            let mut buffer = buffers.try_recv().unwrap_or_default();
            buffer.clone_from(&canvas.data);
            if blending {
                picture::blend_video(&mut buffer);
                if let Some(art) = &art {
                    art.overlay(&mut buffer);
                }
            }
            if frames.send(buffer).is_err() {
                break;
            }
        }
        drop(frames);
        writer
            .join()
            .map_err(|_| io::Error::other("Video encoder stopped"))?
    })?;
    cancelled(stop)?;
    fs::rename(&tmp.0, dest)?;
    Ok(())
}
