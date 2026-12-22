//! Windows video work runs on the existing preview and preparation threads.
//! No codec is loaded for the shell, live overlays or cached playback.
use super::{H, W, timing::Timeline};
use std::{
    io::{self, Write},
    mem::ManuallyDrop,
    ptr::null_mut,
};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::{Com::*, Variant::VARIANT},
    },
    core::{GUID, Interface},
};

pub(super) struct Session(std::marker::PhantomData<*mut ()>);
impl Session {
    pub fn open() -> io::Result<Self> {
        use windows_sys::{Win32::System::LibraryLoader::*, w};
        // Resolve the delay-loaded imports only when Windows media features
        // are present. Leave the loaded modules mapped for the delay thunks.
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*AVAILABLE.get_or_init(|| unsafe {
            [w!("mfplat.dll"), w!("mfreadwrite.dll")]
                .iter()
                .all(|&name| {
                    !LoadLibraryExW(name, null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null()
                })
        }) {
            return Err(io::Error::other(
                "To prepare videos, enable the Windows Media Feature Pack.",
            ));
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e.into());
            }
        }
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn video_type(format: GUID) -> io::Result<IMFMediaType> {
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &format)?;
        Ok(ty)
    }
}

fn portrait_type(format: GUID) -> io::Result<IMFMediaType> {
    let ty = video_type(format)?;
    unsafe {
        ty.SetUINT64(&MF_MT_FRAME_SIZE, ((H as u64) << 32) | W as u64)?;
        ty.SetUINT64(&MF_MT_FRAME_RATE, (60u64 << 32) | 1)?;
        ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
        ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    }
    Ok(ty)
}

struct Locked<'a>(&'a IMFMediaBuffer);
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Unlock();
        }
    }
}
fn with_bytes<T>(buffer: &IMFMediaBuffer, f: impl FnOnce(&[u8]) -> io::Result<T>) -> io::Result<T> {
    let mut ptr = null_mut();
    let mut size = 0;
    // Lock reports the initialized bytes. No slice escapes the lock.
    unsafe {
        buffer.Lock(&mut ptr, None, Some(&mut size))?;
        let _lock = Locked(buffer);
        if ptr.is_null() || size == 0 {
            return Err(io::Error::other("Empty video sample"));
        }
        f(std::slice::from_raw_parts(ptr, size as usize))
    }
}

pub(super) struct Encoder {
    codec: IMFTransform,
    output: IMFSample,
    frames: u32,
}
impl Encoder {
    pub fn new(_session: &Session) -> io::Result<Self> {
        unsafe {
            let codec: IMFTransform =
                CoCreateInstance(&CMSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)?;
            let control: ICodecAPI = codec.cast()?;
            // Parallelize across frames. Low latency splits each portrait frame
            // into slices, with a seam halfway across the rotated OLED.
            let parallel_frames = control
                .SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(false))
                .is_ok();
            // Fall back to one worker if the codec cannot switch modes.
            if !parallel_frames
                || control
                    .SetValue(&CODECAPI_AVEncNumWorkerThreads, &VARIANT::from(2u32))
                    .is_err()
            {
                control.SetValue(&CODECAPI_AVEncNumWorkerThreads, &VARIANT::from(1u32))?;
            }
            control.SetValue(
                &CODECAPI_AVEncCommonRateControlMode,
                &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
            )?;
            for (key, value) in [
                (CODECAPI_AVEncCommonQualityVsSpeed, 0),
                (CODECAPI_AVEncMPVGOPSize, 60),
            ] {
                let _ = control.SetValue(&key, &VARIANT::from(value));
            }
            let compressed = portrait_type(MFVideoFormat_H264)?;
            compressed.SetUINT32(&MF_MT_AVG_BITRATE, 2_400_000)?;
            // Baseline forbids B frames. The display consumes an elementary stream.
            compressed.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            codec.SetOutputType(0, &compressed, 0)?;
            codec.SetInputType(0, &portrait_type(MFVideoFormat_NV12)?, 0)?;
            let output = MFCreateSample()?;
            let size = codec.GetOutputStreamInfo(0)?.cbSize.max(W * H * 2);
            output.AddBuffer(&MFCreateMemoryBuffer(size)?)?;
            codec.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            codec.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                codec,
                output,
                frames: 0,
            })
        }
    }

    pub fn push(&mut self, frame: u32, nv12: &[u8], file: &mut impl Write) -> io::Result<()> {
        if nv12.len() != (W * H * 3 / 2) as usize {
            return Err(io::Error::other("Invalid frame size"));
        }
        unsafe {
            let buffer = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut ptr = null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            {
                let _lock = Locked(&buffer);
                // The buffer was just allocated to the validated frame length.
                std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, nv12.len());
            }
            buffer.SetCurrentLength(nv12.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            let timestamp = |f: u32| i64::from(f) * 10_000_000 / 60;
            sample.SetSampleTime(timestamp(frame))?;
            sample.SetSampleDuration(timestamp(frame + 1) - timestamp(frame))?;
            self.codec.ProcessInput(0, &sample, 0)?;
        }
        self.collect(file)
    }

    fn collect(&mut self, file: &mut impl Write) -> io::Result<()> {
        unsafe {
            loop {
                self.output.GetBufferByIndex(0)?.SetCurrentLength(0)?;
                let mut out = MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(Some(self.output.clone())),
                    ..Default::default()
                };
                let result = self
                    .codec
                    .ProcessOutput(0, std::slice::from_mut(&mut out), &mut 0);
                // windows-rs projects the two owned COM references as ManuallyDrop.
                let sample = ManuallyDrop::take(&mut out.pSample);
                drop(ManuallyDrop::take(&mut out.pEvents));
                if result
                    .as_ref()
                    .is_err_and(|e| e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT)
                {
                    return Ok(());
                }
                result?;
                let data = sample
                    .ok_or_else(|| io::Error::other("Missing encoded frame"))?
                    .ConvertToContiguousBuffer()?;
                with_bytes(&data, |bytes| file.write_all(bytes))?;
                self.frames += 1;
            }
        }
    }
    pub fn finish(mut self, file: &mut impl Write, count: u32) -> io::Result<()> {
        unsafe {
            self.codec
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.codec.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        self.collect(file)?;
        if self.frames != count {
            return Err(io::Error::other(format!(
                "Encoded {} of {count} frames",
                self.frames
            )));
        }
        Ok(())
    }
}
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub(super) struct Reader {
    inner: IMFSourceReader,
    pub width: usize,
    pub height: usize,
    pub duration: u64,
    pub rotation: u32,
    first: Option<i64>,
    timing: Option<Timeline>,
    index: usize,
    coded: (usize, usize),
}

impl Reader {
    pub fn open(_session: &Session, path: &std::path::Path) -> io::Result<Self> {
        use windows::core::HSTRING;
        // Only local files are accepted here. A saved layer cannot supply a URL.
        if !path.is_file() {
            return Err(io::Error::other("Video file not found."));
        }
        let path = std::path::absolute(path)?;
        let url = HSTRING::from(path.as_os_str());
        unsafe {
            let mut attr = None;
            MFCreateAttributes(&mut attr, 1)?;
            let attr = attr.unwrap();
            // File playback needs the decoder's presentation reorder buffer
            // for H.264 B-frames, especially at the start of short loops.
            attr.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let inner = MFCreateSourceReaderFromURL(&url, &attr)?;
            inner.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            inner.SetStreamSelection(VIDEO, true)?;
            let native = inner.GetNativeMediaType(VIDEO, 0)?;
            let rotation = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            inner.SetCurrentMediaType(VIDEO, None, &video_type(MFVideoFormat_NV12)?)?;
            let output = inner.GetCurrentMediaType(VIDEO)?;
            let coded = output.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let size = native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(coded);
            let (width, height) = ((size >> 32) as usize, size as u32 as usize);
            if width < 2
                || height < 2
                || width > 8192
                || height > 8192
                || width % 2 != 0
                || height % 2 != 0
                || width * height > 24_000_000
            {
                return Err(io::Error::other(
                    "Use a video with even dimensions up to 24 megapixels.",
                ));
            }
            let duration = inner
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
            let duration = u64::try_from(&duration)?;
            if duration == 0 {
                return Err(io::Error::other("Video duration is missing."));
            }
            Ok(Self {
                inner,
                width,
                height,
                duration,
                rotation,
                first: None,
                timing: Timeline::read(&path),
                index: 0,
                coded: ((coded >> 32) as usize, coded as u32 as usize),
            })
        }
    }

    pub fn rewind(&mut self) -> io::Result<()> {
        unsafe {
            self.inner
                .SetCurrentPosition(&GUID::zeroed(), &0i64.into())?;
        }
        self.first = None;
        self.index = 0;
        Ok(())
    }

    // Keep the decoded sample until its exact timestamp. Only copy the frame
    // which is actually needed when downsampling a higher-rate source.
    pub fn next(&mut self) -> io::Result<Option<(u64, IMFSample)>> {
        unsafe {
            let mut empty = 0;
            while empty < 128 {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                self.inner.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    return Err(io::Error::other("Windows could not decode this video."));
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    let ty = self.inner.GetCurrentMediaType(VIDEO)?;
                    let sz = ty.GetUINT64(&MF_MT_FRAME_SIZE)?;
                    let (w, h) = ((sz >> 32) as usize, sz as u32 as usize);
                    // H.264 decoders can expose a surface rounded up to macroblocks.
                    if ty.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12
                        || !(self.width..=self.width.next_multiple_of(64)).contains(&w)
                        || !(self.height..=self.height.next_multiple_of(64)).contains(&h)
                    {
                        return Err(io::Error::other(
                            "The video changed resolution during playback.",
                        ));
                    }
                    self.coded = (w, h);
                }
                if let Some(sample) = sample {
                    let origin = *self.first.get_or_insert(time);
                    if let Some(timing) = &self.timing
                        && timing.matches(origin)
                    {
                        let Some(pts) = timing.at(self.index) else {
                            return Ok(None);
                        };
                        self.index += 1;
                        if pts < 0 {
                            // Decode keyframe dependencies without presenting them.
                            empty = 0;
                            continue;
                        }
                        if pts as u64 >= self.duration {
                            return Ok(None);
                        }
                        return Ok(Some((pts as u64, sample)));
                    }
                    return Ok(Some((time.saturating_sub(origin).max(0) as u64, sample)));
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                empty += 1;
            }
        }
        Err(io::Error::other("The video has no readable frames."))
    }

    pub fn copy(&self, sample: &IMFSample, bytes: &mut Vec<u8>) -> io::Result<()> {
        let len = self.width * self.height * 3 / 2;
        bytes.resize(len, 0);
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            // A decoder may pad rows to a hardware alignment. Let the 2D
            // buffer remove that padding instead of assuming a fixed pitch.
            if let Ok(surface) = buffer.cast::<IMF2DBuffer>()
                && surface.GetContiguousLength()? as usize == len
            {
                surface.ContiguousCopyTo(bytes)?;
                return Ok(());
            }
            with_bytes(&buffer, |data| {
                if data.len() == len {
                    bytes.copy_from_slice(data);
                    return Ok(());
                }
                let (pitch, lines) = self.coded;
                if pitch < self.width
                    || lines < self.height
                    || pitch > 8192
                    || lines > 8192
                    || data.len() != pitch * lines * 3 / 2
                {
                    return Err(io::Error::other("Unsupported video frame layout."));
                }
                // The chroma plane starts after all padded luma rows.
                let (y, uv) = data.split_at(pitch * lines);
                let rows = y
                    .chunks_exact(pitch)
                    .take(self.height)
                    .chain(uv.chunks_exact(pitch));
                for (out, row) in bytes.chunks_exact_mut(self.width).zip(rows) {
                    out.copy_from_slice(&row[..self.width]);
                }
                Ok(())
            })
        }
    }
}

#[test]
fn native_stream_has_one_slice_per_frame_across_keyframes() {
    const FRAMES: u32 = 65;
    let session = Session::open().unwrap();
    let mut enc = Encoder::new(&session).unwrap();
    let mut frame = vec![128; (W * H * 3 / 2) as usize];
    let mut result = vec![];
    for i in 0..FRAMES {
        // Move a stripe across the former slice boundary in the portrait frame.
        let start = (W / 2 - 64 + 2 * i) as usize * H as usize;
        frame[start..start + 32 * H as usize].fill(210);
        enc.push(i, &frame, &mut result).unwrap();
        frame[start..start + 32 * H as usize].fill(128);
    }
    enc.finish(&mut result, FRAMES).unwrap();
    // Annex B, Baseline profile. The first unsigned Exp-Golomb code
    // after each slice header must be 1 (first_mb_in_slice == 0).
    let mut slices = 0;
    let mut sequence = false;
    for nal in result.windows(5).filter(|v| v[..3] == [0, 0, 1]) {
        match nal[3] & 31 {
            7 => sequence = true,
            1 | 5 => {
                assert!(sequence);
                assert_ne!(nal[4] & 0x80, 0, "extra slice after frame {slices}");
                slices += 1;
            }
            _ => {}
        }
    }
    assert_eq!(slices, FRAMES);
}
