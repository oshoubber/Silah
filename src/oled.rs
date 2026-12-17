use crate::{
    controller::Notice,
    media,
    model::*,
    usb::{OLED, Usb, locate, paths},
};
use std::{
    fs::File,
    io::{self, Read, Seek},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Security::Cryptography::*;
pub mod firmware;
mod overlays;

// Match the original ProtocolPackets timestamp: UTC milliseconds relative
// to yesterday's local calendar date, fixed for the lifetime of the session.
// Recomputing time-of-day per packet used to jump backwards at midnight UTC.
fn timestamp() -> u32 {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::{
            SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime},
            Time::SystemTimeToFileTime,
        },
    };
    const DAY: u64 = 86_400_000;
    static EPOCH: OnceLock<u64> = OnceLock::new();
    let millis = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) / 10_000;
    let mut now = FILETIME::default();
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let now = millis(now);
    let base = EPOCH.get_or_init(|| {
        let mut date = SYSTEMTIME::default();
        let mut local = FILETIME::default();
        unsafe { GetLocalTime(&mut date) };
        let today = if unsafe { SystemTimeToFileTime(&date, &mut local) } != 0 {
            millis(local)
        } else {
            now
        };
        (today / DAY - 1) * DAY
    });
    now.wrapping_sub(*base) as u32
}

// The display requires DES-CBC/PKCS7 for the first 500 bytes of a 512-byte
// header. This is device framing only. The payload stays in the same allocation.
fn packet(cmd: u8, value: u8, payload: &[u8], last: bool, tick: u32) -> io::Result<Vec<u8>> {
    packet_at(cmd, value, payload, last, tick, timestamp())
}
fn packet_at(
    cmd: u8,
    value: u8,
    payload: &[u8],
    last: bool,
    tick: u32,
    time: u32,
) -> io::Result<Vec<u8>> {
    frame(header(cmd, value, payload.len(), last, tick, time), payload)
}

const HEADER: usize = 512;
fn header(cmd: u8, value: u8, len: usize, last: bool, tick: u32, time: u32) -> [u8; 500] {
    let mut plain = [0u8; 500];
    plain[0] = cmd;
    plain[2..4].copy_from_slice(&[0x1a, 0x6d]);
    plain[4..8].copy_from_slice(&time.to_le_bytes());
    if len == 0 {
        plain[8] = value
    } else {
        plain[8..12].copy_from_slice(&(len as u32).to_be_bytes())
    }
    if cmd == 0x79 {
        plain[12] = last as u8;
        plain[13] = 1;
        plain[14..18].copy_from_slice(&tick.to_be_bytes())
    }
    plain
}
fn frame(plain: [u8; 500], payload: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = vec![0; HEADER + payload.len()];
    write_header(plain, &mut out[..HEADER])?;
    out[HEADER..].copy_from_slice(payload);
    Ok(out)
}
fn write_header(plain: [u8; 500], out: &mut [u8]) -> io::Result<()> {
    assert_eq!(out.len(), HEADER);
    let mut iv = *b"slv3tuzx";
    // Windows CNG owns the key storage. Output includes four bytes of padding.
    unsafe {
        let mut alg = null_mut();
        let mut key = null_mut();
        let mut size = 0;
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_DES_ALGORITHM, null(), 0) < 0 {
            return Err(io::Error::other("OLED header codec unavailable"));
        }
        let ok = BCryptGenerateSymmetricKey(alg, &mut key, null_mut(), 0, iv.as_ptr(), 8, 0) >= 0
            && BCryptEncrypt(
                key,
                plain.as_ptr(),
                500,
                null(),
                iv.as_mut_ptr(),
                8,
                out.as_mut_ptr(),
                504,
                &mut size,
                BCRYPT_BLOCK_PADDING,
            ) >= 0;
        if !key.is_null() {
            BCryptDestroyKey(key);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        if !ok || size != 504 {
            return Err(io::Error::other("OLED header encoding failed"));
        }
    }
    out[504..510].fill(0);
    out[510..HEADER].copy_from_slice(&[0xa1, 0x1a]);
    Ok(())
}
fn send(dev: &Usb, code: u8, value: u8, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let timeout = match code {
        0x7b => 1000,
        0x11 | 0x7a => 1500,
        _ if bytes.is_empty() => 2000,
        _ => 5000,
    };
    dev.exchange_oled(&packet(code, value, bytes, false, 0)?, code, timeout)
        .map_err(|e| {
            let operation = match code {
                0x0a => "read the firmware version",
                0x34 => "switch from the built-in clock",
                0x67 => "clear the previous overlay",
                0x0e => "set brightness",
                _ => "update the display",
            };
            io::Error::new(
                e.kind(),
                format!("OLED couldn't {operation} (0x{code:02X}). {e}"),
            )
        })
}

fn open_display() -> io::Result<Usb> {
    let devices = paths(false);
    let path = locate(&devices, OLED).ok_or_else(|| io::Error::other("OLED disconnected"))?;
    Usb::try_open(path, 512)
        .map_err(|e| io::Error::new(e.kind(), format!("Cannot open OLED ({e})")))
}

// Retry only setup commands. Never replay a video chunk whose delivery is
// uncertain. Media preparation happens once before opening this session.
fn start_display<D>(
    brightness: u8,
    mut connected: Option<D>,
    mut open: impl FnMut() -> io::Result<D>,
    mut command: impl FnMut(&D, u8, u8) -> io::Result<()>,
    mut wait: impl FnMut(Duration) -> bool,
) -> io::Result<Option<D>> {
    let mut delays = [750, 2500].into_iter();
    loop {
        let attempt = (|| {
            // A preset switch already has a live connection. Stop the old
            // stream once on that handle before setting up the new scene.
            let mut dev = connected.take().map_or_else(&mut open, Ok)?;
            // A display with no stream may ignore Stop. Like the original app,
            // discard the failed handle before asking it to disable the clock.
            if command(&dev, 0x7b, 0).is_err() {
                drop(dev);
                dev = open()?;
            }
            command(&dev, 0x34, 0)?;
            for code in [0x68, 0x67] {
                if command(&dev, code, 0).is_err() {
                    drop(dev);
                    dev = open()?;
                }
            }
            command(&dev, 0x67, 0)?;
            command(&dev, 0x0e, brightness.min(100) / 2)?;
            Ok(dev)
        })();
        match attempt {
            Ok(dev) => return Ok(Some(dev)),
            Err(e) => {
                let Some(delay) = delays.next() else {
                    return Err(e);
                };
                if !wait(Duration::from_millis(delay)) {
                    return Ok(None);
                }
            }
        }
    }
}
// One encoder owns the temporary file. It may publish a separate reader
// before the final rename, but only a finished loop is ever a cache hit.
struct Preparation {
    cancel: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<io::Result<std::path::PathBuf>>>,
}
impl Preparation {
    fn finished(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
    }

    fn finish(&mut self) -> io::Result<std::path::PathBuf> {
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("Video preparation failed"))?
    }
}
impl Drop for Preparation {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
struct Playback {
    file: File,
    len: u64,
    building: Option<Preparation>,
}

// A playable first buffer can arrive many seconds before the full loop.
// Keep at most one displaced encoder alive so switching back can reuse it.
#[derive(Default)]
struct Finishing(Option<(Arc<Scene>, Playback)>);
impl Finishing {
    fn keep(&mut self, scene: &Arc<Scene>, playback: Playback) {
        if playback
            .building
            .as_ref()
            .is_some_and(|job| !job.finished())
        {
            self.0 = Some((scene.clone(), playback));
        }
    }

    fn resume(&mut self, scene: &Scene) -> io::Result<Option<Playback>> {
        let Some((previous, playback)) = &self.0 else {
            return Ok(None);
        };
        if playback.building.as_ref().is_none_or(Preparation::finished) {
            // Completed loops follow the usual disk lookup, which also
            // validates source metadata. A failed job can be retried there.
            self.0 = None;
            return Ok(None);
        }
        if previous.as_ref() != scene {
            return Ok(None);
        }
        let (_, mut playback) = self.0.take().unwrap();
        playback.file.rewind()?;
        Ok(Some(playback))
    }
}

impl Playback {
    fn prepare(
        scene: &Scene,
        mut wait: impl FnMut(u32) -> io::Result<()>,
    ) -> io::Result<Option<Self>> {
        if !scene.layers.iter().any(Layer::animated) {
            return Ok(None);
        }
        let scene = scene.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            media::prepare_stream(
                &scene,
                &home().join("rust-cache"),
                &stop,
                |percent| {
                    let _ = tx.send(Err(percent));
                },
                |path| {
                    if let Ok(file) = File::open(path) {
                        let _ = tx.send(Ok(file));
                    }
                },
            )?
            .ok_or_else(|| io::Error::other("Empty video"))
        });
        let mut job = Preparation {
            cancel,
            worker: Some(worker),
        };
        loop {
            match rx.recv_timeout(Duration::from_millis(30)) {
                Ok(Ok(file)) => {
                    return Ok(Some(Self {
                        file,
                        len: 0,
                        building: Some(job),
                    }));
                }
                Ok(Err(percent)) => wait(percent)?,
                Err(mpsc::RecvTimeoutError::Timeout) => wait(0)?,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let file = File::open(job.finish()?)?;
                    let len = file.metadata()?.len();
                    if len == 0 {
                        return Err(io::Error::other("Empty cached animation"));
                    }
                    return Ok(Some(Self {
                        file,
                        len,
                        building: None,
                    }));
                }
            }
        }
    }
    fn read_block(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, bool)>> {
        let mut pos = self.file.stream_position()?;
        if self.building.as_ref().is_some_and(Preparation::finished) {
            self.building.take().unwrap().finish()?;
            self.len = self.file.metadata()?.len();
        }
        // Hold the very last block until the encoder confirms the real EOF.
        // A temporary write boundary must never be sent as the loop boundary.
        let count = if self.building.is_some() {
            if self.file.metadata()?.len() <= pos + buf.len() as u64 {
                return Ok(None);
            }
            buf.len()
        } else {
            if pos == self.len {
                self.file.rewind()?;
                pos = 0;
            }
            buf.len().min(self.len.saturating_sub(pos) as usize)
        };
        if count == 0 {
            return Err(io::Error::other("Truncated video"));
        }
        self.file.read_exact(&mut buf[..count])?;
        Ok(Some((
            count,
            self.building.is_none() && pos + count as u64 == self.len,
        )))
    }
}
// Record only acknowledged transfers. No extra queries, payload copies or
// per-poll file writes on the playback thread.
#[derive(Default)]
struct Transfers {
    count: u64,
    bytes: u64,
    last: Option<(Instant, usize, Duration)>,
}
impl Transfers {
    fn ack(&mut self, start: Instant, size: usize) {
        let now = Instant::now();
        self.count += 1;
        self.bytes += size as u64;
        self.last = Some((now, size, now.duration_since(start)));
    }
}
impl std::fmt::Display for Transfers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.count)?;
        if let Some((at, size, elapsed)) = self.last {
            if self.bytes > 0 {
                write!(f, " ({} B total, last {size} B)", self.bytes)?;
            }
            write!(
                f,
                " ack {}ms ago in {}ms",
                at.elapsed().as_millis(),
                elapsed.as_millis()
            )?;
        }
        Ok(())
    }
}

struct Video {
    playback: Playback,
    buf: Vec<u8>,
    tick: u32,
    started: bool,
    completed_loops: u64,
    queue_depth: u8,
    blocks: Transfers,
    queries: Transfers,
    overlays: Transfers,
    checkpoint: Option<Instant>,
    waiting_since: Option<Instant>,
    deadline: Instant,
}
impl Video {
    fn open(dev: &Usb, playback: Playback) -> io::Result<Self> {
        send(dev, 0x0f, 60, &[])?;
        let block = send(dev, 0x11, 0, &[])
            .ok()
            .and_then(|v| Some(u32::from_be_bytes(v.get(8..12)?.try_into().ok()?)))
            .filter(|n| *n > 4096 && *n < 2000000)
            .unwrap_or(202752);
        Ok(Self {
            playback,
            buf: vec![0; HEADER + block as usize],
            tick: (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                / 100) as u32,
            started: false,
            completed_loops: 0,
            queue_depth: 0,
            blocks: Transfers::default(),
            queries: Transfers::default(),
            overlays: Transfers::default(),
            checkpoint: None,
            waiting_since: None,
            deadline: Instant::now(),
        })
    }
    fn summary(&self) -> String {
        format!(
            "{} completed loops, queue depth {}, blocks {}, queries {}, overlays {}",
            self.completed_loops, self.queue_depth, self.blocks, self.queries, self.overlays
        )
    }
    fn step(&mut self, dev: &Usb) -> io::Result<()> {
        self.step_with(timestamp, |cmd, data| {
            if cmd == 0x7a {
                return send(dev, cmd, 0, &[]);
            }
            dev.exchange_oled(data, cmd, 5000)
        })
    }
    fn step_with(
        &mut self,
        stamp: impl FnOnce() -> u32,
        mut exchange: impl FnMut(u8, &[u8]) -> io::Result<Vec<u8>>,
    ) -> io::Result<()> {
        // A block acknowledgement isn't a queue measurement. Poll separately
        // after every block, including the first and last blocks of a loop.
        let delay = if self.waiting_since.is_some() {
            let start = Instant::now();
            let response = exchange(0x7a, &[])?;
            self.queue_depth = *response
                .get(8)
                .ok_or_else(|| io::Error::other("Short OLED queue reply"))?;
            self.queries.ack(start, 0);
            video_delay(&mut self.waiting_since, self.queue_depth, Instant::now())?
        } else {
            // Read directly into the packet. A short tail must never send the
            // remaining bytes from the previous, usually 1 MiB, block.
            let (prefix, payload) = self.buf.split_at_mut(HEADER);
            let Some((n, end)) = self.playback.read_block(payload)? else {
                self.deadline = Instant::now() + Duration::from_millis(25);
                return Ok(());
            };
            let start = Instant::now();
            write_header(header(0x79, 0, n, end, self.tick, stamp()), prefix)?;
            exchange(0x79, &self.buf[..HEADER + n]).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("OLED video stopped (0x79, {n} bytes, end={end}). {e}"),
                )
            })?;
            self.blocks.ack(start, n);
            self.started = true;
            if end {
                self.completed_loops += 1;
            }
            self.waiting_since = Some(Instant::now());
            Duration::from_millis(50)
        };
        self.deadline = Instant::now() + delay;
        Ok(())
    }
}

fn video_delay(since: &mut Option<Instant>, depth: u8, now: Instant) -> io::Result<Duration> {
    if depth <= 2 {
        *since = None;
        return Ok(Duration::ZERO);
    }
    if now.duration_since(*since.get_or_insert(now)) >= Duration::from_secs(10) {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "OLED playback queue stopped draining",
        ));
    }
    Ok(Duration::from_millis(50))
}

// A reconnect starts a new stream at its beginning, using the normal movie
// cache. Never continue mid-block after a failed acknowledgement.
#[derive(Default)]
struct Recovery {
    due: Option<Instant>,
    failures: usize,
    connected_at: Option<Instant>,
}
impl Recovery {
    fn schedule(&mut self, now: Instant) -> Duration {
        if self
            .connected_at
            .take()
            .is_some_and(|start| now.duration_since(start) >= Duration::from_secs(30))
        {
            self.failures = 0;
        }
        let delay = Duration::from_secs([1, 5, 15, 60][self.failures.min(3)]);
        self.failures = self.failures.saturating_add(1);
        self.due = Some(now + delay);
        delay
    }

    fn resolve(
        &mut self,
        input: Option<Action>,
        now: Instant,
        scene: &Scene,
        brightness: u8,
    ) -> Option<Action> {
        match input {
            Some(Action::Brightness(b @ 1..)) if self.due.is_some() => {
                self.due = None;
                Some(restore_display(scene, b))
            }
            Some(action) => {
                *self = Self::default();
                Some(action)
            }
            None if self.due.is_some_and(|at| now >= at) => {
                self.due = None;
                Some(restore_display(scene, brightness))
            }
            None => None,
        }
    }
}

fn display_log(message: &str) {
    use std::{fs::OpenOptions, io::Write};
    let path = home().join("oled.log");
    let truncate = path.metadata().is_ok_and(|m| m.len() > 64 * 1024);
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!truncate)
        .truncate(truncate)
        .open(path)
    {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let _ = writeln!(file, "{time} {} {message}", env!("CARGO_PKG_VERSION"));
    }
}
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Action {
    Scene(Scene, u8),
    Brightness(u8),
    Firmware(firmware::Command),
    Quit,
}
fn restore_display(scene: &Scene, brightness: u8) -> Action {
    if brightness == 0 || scene.layers.is_empty() {
        Action::Brightness(brightness)
    } else {
        Action::Scene(scene.clone(), brightness)
    }
}
pub struct Screen {
    pub tx: Sender<Action>,
    pub cancel: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}
impl Drop for Screen {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        let _ = self.tx.send(Action::Quit);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
impl Screen {
    pub fn new(
        snapshot: Arc<Mutex<Snapshot>>,
        note: Notice,
        fw: firmware::Shared,
        wake_ui: mpsc::SyncSender<()>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let join = Some(thread::spawn(move || {
            let mut maintenance = firmware::Session::default();
            let mut dev: Option<Usb> = None;
            let mut queued = None;
            let mut movie: Option<Video> = None;
            let mut finishing = Finishing::default();
            let mut active = Arc::new(Scene::default());
            let mut active_brightness = 0;
            let mut recovery = Recovery::default();
            let mut previous = vec![];
            let mut next = Instant::now();
            let mut overlays = overlays::Overlays::default();
            let mut live = false;
            let mut starting = false;
            loop {
                let now = Instant::now();
                let mut wake = movie.as_ref().map_or(Duration::from_secs(30), |m| {
                    m.deadline.saturating_duration_since(now)
                });
                if maintenance.paused {
                    wake = Duration::from_secs(30);
                } else if let Some(due) = recovery.due {
                    wake = wake.min(due.saturating_duration_since(now));
                } else if dev.is_some() && live {
                    wake = wake.min(next.saturating_duration_since(now))
                }
                if overlays.pending() {
                    wake = wake.min(Duration::from_millis(50))
                }
                let action = match queued.take().map_or_else(|| rx.recv_timeout(wake), Ok) {
                    Ok(Action::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(a) => Some(a),
                    Err(_) => None,
                };
                if let Some(Action::Firmware(cmd)) = action {
                    if maintenance.handle(cmd, &fw, &wake_ui, &mut dev) {
                        if let Some(old) = movie.take() {
                            finishing.keep(&active, old.playback)
                        }
                        overlays.cancel();
                        starting = false;
                        recovery = Recovery::default();
                        if !maintenance.paused && !stop.load(Ordering::Acquire) {
                            queued = Some(restore_display(&active, active_brightness));
                        }
                    }
                    continue;
                }
                if maintenance.paused {
                    if action.is_some() {
                        note("@display-error:Check OLED firmware in Settings before resuming playback.".into())
                    }
                    continue;
                }
                let action = recovery.resolve(action, Instant::now(), &active, active_brightness);
                let mut interrupted_switch = None;
                let result = (|| -> io::Result<()> {
                    match action {
                        Some(Action::Scene(scene, mut brightness)) => {
                            let mut stream_error = None;
                            let cached = if active.as_ref() == &scene
                                && let Some(current) =
                                    movie.take_if(|m| m.playback.building.is_some())
                            {
                                let mut playback = current.playback;
                                playback.file.rewind()?;
                                Ok(Some(playback))
                            } else if let Some(playback) = finishing.resume(&scene)? {
                                Ok(Some(playback))
                            } else {
                                Playback::prepare(&scene, |percent| {
                                    if stop.load(Ordering::Acquire) {
                                        return Err(io::Error::other("Stopped"));
                                    }
                                    match rx.try_recv() {
                                        Ok(Action::Brightness(b @ 1..)) => brightness = b,
                                        Ok(Action::Firmware(_)) => {
                                            *fw.lock().unwrap()=firmware::View::Failed("Wait for video preparation to finish, then check the ZIP again.".into());
                                            let _ = wake_ui.try_send(());
                                        }
                                        Ok(newer) => {
                                            queued = Some(newer);
                                            return Err(io::Error::other("Superseded"));
                                        }
                                        Err(TryRecvError::Disconnected) => {
                                            return Err(io::Error::other("Stopped"));
                                        }
                                        _ => {}
                                    }
                                    if percent > 0 {
                                        note(format!(
                                            "@display-progress:Preparing video   {percent}%"
                                        ));
                                    }
                                    if let (Some(usb), Some(current)) = (&dev, &mut movie)
                                        && Instant::now() >= current.deadline
                                        && let Err(err) = current.step(usb)
                                    {
                                        stream_error = Some(err);
                                        return Err(io::Error::other(
                                            "Previous stream interrupted",
                                        ));
                                    }
                                    Ok(())
                                })
                            };
                            if queued.is_some() || stop.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            // A failed USB exchange during preparation is not a
                            // local encoder error. Never continue past an unacknowledged block.
                            if let Some(err) = stream_error {
                                interrupted_switch = Some((scene, brightness));
                                return Err(err);
                            }
                            let cached = match cached {
                                Ok(value) => value,
                                Err(e) => {
                                    maintenance.display_result(&fw, &wake_ui, false);
                                    note(format!("@display-error:{e}"));
                                    return Ok(());
                                }
                            };
                            let v = display_sample(&snapshot.lock().unwrap(), &scene);
                            // A minute can turn over while setup waits for the OLED.
                            // Compare against the clock we rendered, not the later one.
                            let rendered_labels = labels(&scene, &v);
                            let png = cached.is_some();
                            let pixels = if !png || scene.layers.iter().any(Layer::live) {
                                match media::encode(&scene, &v, png) {
                                    Ok(frame) => Some(frame),
                                    Err(err) => {
                                        maintenance.display_result(&fw, &wake_ui, false);
                                        note(format!("@display-error:{err}"));
                                        return Ok(());
                                    }
                                }
                            } else {
                                None
                            };
                            if stop.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            if let Some(old) = movie.take() {
                                finishing.keep(&active, old.playback);
                            }
                            // Keep the desired layout even if the very first USB
                            // command fails. A manual switch or Off supersedes it.
                            active = Arc::new(scene);
                            live = active.layers.iter().any(Layer::live);
                            active_brightness = brightness;
                            previous.clear();
                            overlays.cancel();
                            starting = false;
                            let Some(connected) = start_display(
                                brightness,
                                dev.take(),
                                open_display,
                                |d, code, value| send(d, code, value, &[]).map(drop),
                                |delay| {
                                    note(
                                        "@display-progress:OLED did not respond. Reconnecting…"
                                            .into(),
                                    );
                                    match rx.recv_timeout(delay) {
                                        Err(mpsc::RecvTimeoutError::Timeout) => {
                                            !stop.load(Ordering::Acquire)
                                        }
                                        Ok(action) => {
                                            if matches!(action, Action::Firmware(_)) {
                                                recovery.due =
                                                    Some(Instant::now() + Duration::from_secs(5));
                                            }
                                            queued = Some(action);
                                            false
                                        }
                                        Err(_) => false,
                                    }
                                },
                            )?
                            else {
                                // A brightness change alone still needs the interrupted scene.
                                if let Some(Action::Brightness(b @ 1..)) = queued {
                                    queued = Some(Action::Scene((*active).clone(), b));
                                }
                                return Ok(());
                            };
                            let usb = dev.insert(connected);
                            maintenance.check_startup(usb, &fw);
                            if let Some(playback) = cached {
                                let mut video = Video::open(usb, playback)?;
                                video.step(usb)?;
                                movie = Some(video);
                            }
                            if let Some(bytes) = pixels {
                                if png {
                                    overlays.initial(bytes);
                                } else {
                                    send(usb, 0x65, 0, &bytes)?;
                                }
                            }
                            previous = rendered_labels;
                            starting = true;
                            next = Instant::now() + Duration::from_secs(1);
                        }
                        Some(Action::Brightness(b)) => {
                            if b == 0 {
                                active_brightness = 0;
                                finishing = Finishing::default();
                                if movie.take().is_some()
                                    && let Some(usb) = dev.as_ref()
                                {
                                    let _ = send(usb, 0x7b, 0, &[]);
                                }
                                active = Arc::new(Scene::default());
                                live = false;
                                previous.clear();
                                overlays.cancel();
                                starting = false;
                            } else {
                                active_brightness = b;
                            }
                            let usb = match dev.as_ref() {
                                Some(current) => current,
                                None => dev.insert(open_display()?),
                            };
                            send(usb, 0x0e, b.min(100) / 2, &[])?;
                            maintenance.check_startup(usb, &fw);
                            if !starting {
                                note("@display-ready".into());
                            }
                        }
                        _ => {}
                    }
                    let Some(usb) = &dev else { return Ok(()) };
                    if let Some(m) = movie.as_mut()
                        && Instant::now() >= m.deadline
                    {
                        m.step(usb)?;
                    }
                    // The video receiver is also the destination for the PNG.
                    // Keep at most one overlay queued until the receiver drains.
                    let started = movie.as_ref().is_none_or(|v| v.started);
                    if started
                        && movie.as_ref().is_none_or(|v| v.waiting_since.is_none())
                        && let Some(result) = overlays.take_ready()
                    {
                        match result {
                            Ok(buf) => {
                                if let Some(m) = movie.as_mut() {
                                    let start = Instant::now();
                                    send(usb, 0x66, 0, &buf).map_err(|e| {
                                        io::Error::new(
                                            e.kind(),
                                            format!("Overlay ({} bytes). {e}", buf.len()),
                                        )
                                    })?;
                                    m.overlays.ack(start, buf.len());
                                } else {
                                    send(usb, 0x65, 0, &buf)?;
                                }
                            }
                            Err(err) => {
                                // A local overlay error should leave the video running.
                                starting = false;
                                maintenance.display_result(&fw, &wake_ui, false);
                                note(format!("@display-error:{err}"));
                            }
                        }
                    }
                    if starting && started && !overlays.pending() {
                        starting = false;
                        recovery.connected_at = Some(Instant::now());
                        if recovery.failures > 0 {
                            display_log("OLED stream restored");
                        }
                        note("@display-ready".into());
                    }
                    if let Some(m) = movie.as_mut()
                        && m.started
                        && !overlays.pending()
                        && m.checkpoint
                            .is_none_or(|at| at.elapsed() >= Duration::from_secs(900))
                    {
                        display_log(&format!("OLED playback: {}", m.summary()));
                        m.checkpoint = Some(Instant::now());
                    }
                    // A live overlay can still be waiting for the first video
                    // block to drain. Wait for both acknowledgements.
                    if maintenance.restoring() && started && !overlays.pending() {
                        maintenance.display_result(&fw, &wake_ui, true);
                    }
                    if live && Instant::now() >= next {
                        next = Instant::now() + Duration::from_secs(1);
                        if !overlays.pending() {
                            let s = display_sample(&snapshot.lock().unwrap(), &active);
                            let update = labels(&active, &s);
                            if update != previous
                                && overlays.request(active.clone(), s, movie.is_some())
                            {
                                previous = update;
                            }
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    dev = None;
                    if let Some(old) = movie.take() {
                        display_log(&format!(
                            "Interrupted stream: {}, {}s since setup · {e}",
                            old.summary(),
                            recovery.connected_at.map_or(0, |t| t.elapsed().as_secs())
                        ));
                        finishing.keep(&active, old.playback);
                    }
                    // Keep any displaced encoder paired with its original scene,
                    // but recover the new selection the user actually requested.
                    if let Some((scene, brightness)) = interrupted_switch {
                        active = Arc::new(scene);
                        active_brightness = brightness;
                        live = active.layers.iter().any(Layer::live);
                    }
                    overlays.cancel();
                    starting = false;
                    previous.clear();
                    if active_brightness > 0 && !stop.load(Ordering::Acquire) {
                        let delay = recovery.schedule(Instant::now()).as_secs();
                        if recovery.failures >= 3 {
                            maintenance.display_result(&fw, &wake_ui, false);
                        }
                        display_log(&format!("{e} · retry in {delay}s"));
                        note(format!(
                            "@display-retry:OLED reconnecting in {delay}s · {e}"
                        ));
                    } else {
                        maintenance.display_result(&fw, &wake_ui, false);
                        note(format!("@display-error:{e}"));
                    }
                }
            }
            if let Some(dev) = dev
                && movie.is_some()
            {
                let _ = send(&dev, 0x7b, 0, &[]);
            }
        }));
        Self { tx, cancel, join }
    }
}
// The OLED needs temperatures, plus a minute of history only for a chart.
fn display_sample(s: &Snapshot, scene: &Scene) -> Snapshot {
    let mut sample = Snapshot {
        cpu: s.cpu,
        gpu: s.gpu,
        liquid: s.liquid,
        sample: s.sample,
        ..Default::default()
    };
    if scene
        .layers
        .iter()
        .any(|l| l.widget.as_ref().is_some_and(|w| w.style == PULSE))
    {
        sample.trends.clone_from(&s.trends);
    }
    sample
}
fn labels(scene: &Scene, v: &Snapshot) -> Vec<String> {
    scene
        .layers
        .iter()
        .filter(|l| l.live())
        .map(|l| l.label(v))
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_restart_restores_the_active_layout_brightness_or_off_state() {
        let scene = Scene {
            layers: vec![Layer::new_widget(Widget::default()), Layer::default()],
            ..Default::default()
        };
        assert!(matches!(restore_display(&scene, 67),Action::Scene(s,67) if s == scene));
        assert!(matches!(restore_display(&scene, 0), Action::Brightness(0)));
        assert!(matches!(
            restore_display(&Scene::default(), 88),
            Action::Brightness(88)
        ));
    }

    #[test]
    fn interrupted_video_restarts_the_correct_scene_and_backs_off() {
        let mut recovery = Recovery::default();
        let scene = Scene {
            layers: vec![Layer::new_widget(Widget::default())],
            ..Default::default()
        };
        let mut now = Instant::now();
        for seconds in [1, 5, 15, 60, 60] {
            let delay = recovery.schedule(now);
            assert_eq!(delay, Duration::from_secs(seconds));
            assert!(recovery.resolve(None, now, &scene, 44).is_none());
            now += delay;
            assert!(
                matches!(recovery.resolve(None,now,&scene,44),Some(Action::Scene(s,44)) if s==scene)
            );
            assert!(recovery.resolve(None, now, &scene, 44).is_none());
        }
        recovery.connected_at = Some(now);
        assert_eq!(
            recovery.schedule(now + Duration::from_secs(31)),
            Duration::from_secs(1)
        );
    }

    #[test]
    fn brightness_changes_preserve_interrupted_scene_but_off_quit_and_newer_scene_cancel_it() {
        let mut recovery = Recovery::default();
        let scene = Scene {
            layers: vec![Layer::default()],
            ..Default::default()
        };
        let now = Instant::now();
        recovery.schedule(now);
        assert!(
            matches!(recovery.resolve(Some(Action::Brightness(27)),now,&scene,50),Some(Action::Scene(s,27)) if s==scene)
        );
        for command in [
            Action::Brightness(0),
            Action::Quit,
            Action::Scene(Scene::default(), 42),
        ] {
            recovery.schedule(now);
            let result = recovery.resolve(Some(command), now, &scene, 50);
            match result {
                Some(Action::Brightness(0) | Action::Quit) => {}
                Some(Action::Scene(s, 42)) => assert!(s.layers.is_empty()),
                _ => panic!("Lost newer display command"),
            }
            assert!(
                recovery
                    .resolve(None, now + Duration::from_secs(90), &scene, 50)
                    .is_none()
            );
        }
    }

    fn sample_video() -> Video {
        let file = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        Video {
            playback: Playback {
                file,
                len: 8,
                building: None,
            },
            buf: vec![0; HEADER + 4],
            tick: 1,
            started: false,
            completed_loops: 0,
            queue_depth: 0,
            blocks: Transfers::default(),
            queries: Transfers::default(),
            overlays: Transfers::default(),
            checkpoint: None,
            waiting_since: None,
            deadline: Instant::now(),
        }
    }

    #[test]
    fn failed_query_preserves_last_acknowledged_transfers_after_many_loops() {
        let mut video = sample_video();
        for _ in 0..625 {
            for _ in 0..2 {
                for (cmd, depth) in [(0x79, 0), (0x7a, 3), (0x7a, 2)] {
                    video
                        .step_with(timestamp, |actual, _| {
                            assert_eq!(actual, cmd);
                            Ok(vec![0, 0, 0, 0, 0, 0, 0, 0, depth])
                        })
                        .unwrap();
                }
            }
            video.overlays.ack(Instant::now(), 40000);
        }
        video.step_with(timestamp, |_, _| Ok(vec![])).unwrap();
        let err = video
            .step_with(timestamp, |cmd, _| {
                assert_eq!(cmd, 0x7a);
                Err(io::Error::from_raw_os_error(31))
            })
            .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(31));
        assert_eq!(video.completed_loops, 625);
        assert_eq!((video.blocks.count, video.blocks.bytes), (1251, 5004));
        assert_eq!((video.queries.count, video.queue_depth), (2500, 2));
        assert!(
            video
                .summary()
                .contains("overlays 625 (25000000 B total, last 40000 B)")
        );
    }

    #[test]
    fn video_requires_a_separate_queue_check_between_blocks_even_at_wrap() {
        let mut video = sample_video();
        let mut sent = vec![];
        for depth in [0, 3, 2, 0, 1, 0] {
            let start = Instant::now();
            video
                .step_with(timestamp, |cmd, data| {
                    sent.push((cmd, data.len()));
                    Ok(vec![cmd, 0, 0, 0, 0, 0, 0, 0, depth])
                })
                .unwrap();
            if video.waiting_since.is_some() {
                assert!(video.started);
                assert!(video.deadline >= start + Duration::from_millis(50))
            }
        }
        assert_eq!(
            sent,
            vec![
                (0x79, HEADER + 4),
                (0x7a, 0),
                (0x7a, 0),
                (0x79, HEADER + 4),
                (0x7a, 0),
                (0x79, HEADER + 4)
            ]
        );
        assert_eq!(video.completed_loops, 1);
    }

    #[test]
    fn reused_packet_has_exact_header_and_short_tail_then_wraps() {
        let mut video = sample_video();
        video.playback.len = 6;
        let original = include_bytes!("../Cargo.toml");
        for (offset, n, end) in [(0, 4, false), (4, 2, true), (0, 4, false)] {
            let stamp = 123456789;
            let expected = packet_at(
                0x79,
                0,
                &original[offset..offset + n],
                end,
                video.tick,
                stamp,
            )
            .unwrap();
            video
                .step_with(
                    || stamp,
                    |cmd, data| {
                        assert_eq!(cmd, 0x79);
                        assert_eq!(data, expected);
                        Ok(vec![])
                    },
                )
                .unwrap();
            video.step_with(timestamp, |_, _| Ok(vec![0; 9])).unwrap();
        }
        assert_eq!(video.completed_loops, 1);
    }

    #[test]
    fn a_full_video_queue_must_drain_before_the_deadline() {
        let mut waiting = None;
        let now = Instant::now();
        let sec = Duration::from_secs(1);
        assert_eq!(
            video_delay(&mut waiting, 3, now).unwrap(),
            Duration::from_millis(50)
        );
        assert_eq!(
            video_delay(&mut waiting, 2, now + 9 * sec).unwrap(),
            Duration::ZERO
        );
        assert!(waiting.is_none());
        video_delay(&mut waiting, 5, now + 10 * sec).unwrap();
        video_delay(&mut waiting, 4, now + 19 * sec).unwrap();
        assert_eq!(
            video_delay(&mut waiting, 4, now + 20 * sec)
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
    }

    #[test]
    fn growing_movie_holds_last_block_until_encoder_finishes_and_wraps_exactly() {
        use std::fs;
        let path =
            std::env::temp_dir().join(format!("silah-buffer-test-{}.part", std::process::id()));
        let dest = path.with_extension("h264");
        fs::write(&path, b"abcdefgh").unwrap();
        let file = File::open(&path).unwrap();
        let (tx, rx) = mpsc::channel();
        let target = dest.clone();
        let worker = thread::spawn(move || {
            rx.recv().unwrap();
            fs::rename(path, &target)?;
            Ok(target)
        });
        let mut playback = Playback {
            file,
            len: 0,
            building: Some(Preparation {
                cancel: Arc::new(AtomicBool::new(false)),
                worker: Some(worker),
            }),
        };
        let mut buf = [0; 4];
        assert_eq!(playback.read_block(&mut buf).unwrap(), Some((4, false)));
        assert_eq!(&buf, b"abcd");
        assert_eq!(playback.read_block(&mut buf).unwrap(), None);
        tx.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        while playback.read_block(&mut buf).unwrap() != Some((4, true)) {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(&buf, b"efgh");
        assert_eq!(playback.read_block(&mut buf).unwrap(), Some((4, false)));
        assert_eq!(&buf, b"abcd");
        drop(playback);
        fs::remove_file(dest).unwrap();
    }
    #[test]
    fn clock_command_matches_original_dotnet_header() {
        use sha2::{Digest, Sha256};
        // SHA-256 of ProtocolPackets.OledSimpleCommand(0x34, 0) at the supplied timestamp.
        let frame = packet_at(0x34, 0, &[], false, 0, 123456789).unwrap();
        assert_eq!(
            format!("{:X}", Sha256::digest(frame)),
            "B6D1320380A630B4BED4F2299858534E4DF9CD23F90D6E669EF5E5CA9FE75F85"
        );
    }
    #[test]
    fn switching_back_rewinds_a_buffered_loop_without_cancelling_the_encoder() {
        let path = std::env::temp_dir().join(format!("silah-resume-{}.part", std::process::id()));
        std::fs::write(&path, b"abcdefgh").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(std::path::PathBuf::new())
        });
        let mut first = Playback {
            file: File::open(&path).unwrap(),
            len: 0,
            building: Some(Preparation {
                cancel: cancel.clone(),
                worker: Some(worker),
            }),
        };
        let mut buf = [0; 4];
        assert_eq!(first.read_block(&mut buf).unwrap(), Some((4, false)));
        let scene = Arc::new(Scene::default());
        let mut pending = Finishing::default();
        pending.keep(&scene, first);
        let mut edited = (*scene).clone();
        edited.picture.contrast = 10;
        assert!(pending.resume(&edited).unwrap().is_none());
        let mut resumed = pending.resume(&scene).unwrap().unwrap();
        assert!(!cancel.load(Ordering::Relaxed));
        assert_eq!(resumed.read_block(&mut buf).unwrap(), Some((4, false)));
        assert_eq!(&buf, b"abcd");
        tx.send(()).unwrap();
        drop(resumed);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn switching_presets_uses_one_stop_on_the_existing_connection() {
        let mut commands = Vec::new();
        let dev = start_display(
            80,
            Some(7),
            || panic!("unexpected USB reopen"),
            |&id, cmd, _| {
                assert_eq!(id, 7);
                commands.push(cmd);
                Ok(())
            },
            |_| panic!("unexpected retry"),
        )
        .unwrap();
        assert_eq!(dev, Some(7));
        assert_eq!(commands, [0x7b, 0x34, 0x68, 0x67, 0x67, 0x0e]);
    }

    #[test]
    fn missing_stop_and_clock_acknowledgements_discard_their_handles() {
        let mut opens = 1;
        let mut calls = vec![];
        let mut delays = vec![];
        let dev = start_display(
            100,
            Some(1),
            || {
                opens += 1;
                Ok(opens)
            },
            |&id, cmd, v| {
                calls.push((id, cmd, v));
                if id < 3 {
                    Err(io::ErrorKind::TimedOut.into())
                } else {
                    Ok(())
                }
            },
            |dt| {
                delays.push(dt.as_millis());
                true
            },
        )
        .unwrap();
        assert_eq!(dev, Some(3));
        assert_eq!(delays, [750]);
        assert_eq!(
            calls,
            [
                (1, 0x7b, 0),
                (2, 0x34, 0),
                (3, 0x7b, 0),
                (3, 0x34, 0),
                (3, 0x68, 0),
                (3, 0x67, 0),
                (3, 0x67, 0),
                (3, 0x0e, 50)
            ]
        );
    }
    #[test]
    fn persistent_clock_failure_is_bounded_and_never_starts_playback() {
        let mut attempts = 0;
        let error = start_display(
            100,
            None,
            || Ok(()),
            |_, cmd, _| match cmd {
                0x7b => Ok(()),
                0x34 => {
                    attempts += 1;
                    Err(io::Error::other("clock error"))
                }
                _ => panic!("advanced without clock acknowledgement"),
            },
            |_| true,
        )
        .unwrap_err();
        assert_eq!(attempts, 3);
        assert_eq!(error.to_string(), "clock error");
    }
    #[test]
    fn newer_action_cancels_reconnect() {
        let mut opens = 0;
        let result = start_display::<()>(
            80,
            None,
            || {
                opens += 1;
                Err(io::ErrorKind::NotFound.into())
            },
            |_, _, _| panic!(),
            |_| false,
        )
        .unwrap();
        assert_eq!(opens, 1);
        assert!(result.is_none());
    }
    #[test]
    fn device_frame() {
        let b = packet(0x79, 0, &[3, 4, 5], true, 123).unwrap();
        assert_eq!(b.len(), 515);
        assert_eq!(&b[510..], &[161, 26, 3, 4, 5]);
        assert_ne!(&b[..4], &[0x79, 0, 26, 109]);
    }
}
