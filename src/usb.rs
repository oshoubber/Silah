use crate::model::*;
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr::{null, null_mut},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*, Usb::*},
        Storage::FileSystem::FILE_FLAG_OVERLAPPED,
    },
    core::GUID,
};
pub const COOL: &str = "vid_0416&pid_8051";
pub const OLED: &str = "vid_1cbe&pid_a068";
pub const RECEIVER: &str = "vid_43a8&pid_0105";
pub const UNI: &str = "vid_0cf2&pid_a102";
pub const CABLE: &str = "vid_0cf2&pid_a200";

pub fn paths(hid: bool) -> Vec<String> {
    let guid = GUID::from_u128(if hid {
        0x4d1e55b2_f16f_11cf_88cb_001111000030
    } else {
        0xa5dcbf10_6530_11d2_901f_00c04fb951ed
    });
    // Configuration Manager supplies a UTF-16 MULTI_SZ measured in characters.
    let mut len = 0;
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut len, &guid, null(), 0) != 0 || len > 4_000_000 {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&guid, null(), buf.as_mut_ptr(), len, 0) != 0 {
            return vec![];
        }
        let mut paths: Vec<_> = buf
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf16_lossy(s).to_ascii_lowercase())
            .collect();
        paths.sort();
        paths
    }
}
pub fn locate<'a>(paths: &'a [String], id: &str) -> Option<&'a str> {
    let device = format!("#{id}#");
    let interface = format!("#{id}&");
    paths
        .iter()
        .find(|p| p.contains(&device) || p.contains(&interface))
        .map(String::as_str)
}

pub struct Usb {
    _file: File,
    path: String,
    handle: WINUSB_INTERFACE_HANDLE,
    size: usize,
}
impl Drop for Usb {
    fn drop(&mut self) {
        unsafe {
            WinUsb_Free(self.handle);
        }
    }
}
impl Usb {
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn open(path: &str, size: usize) -> Option<Self> {
        Self::try_open(path, size).ok()
    }
    pub fn try_open(path: &str, size: usize) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(path)?;
        let mut handle = null_mut();
        // The file outlives the interface. All transfers are synchronous on this worker.
        if unsafe { WinUsb_Initialize(file.as_raw_handle(), &mut handle) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            _file: file,
            path: path.to_owned(),
            handle,
            size,
        })
    }
    fn timeout(&self, ep: u8, ms: u32) -> bool {
        unsafe {
            WinUsb_SetPipePolicy(
                self.handle,
                ep,
                PIPE_TRANSFER_TIMEOUT,
                4,
                (&ms as *const u32).cast(),
            ) != 0
        }
    }
    fn write(&self, bytes: &[u8], ms: u32) -> io::Result<()> {
        let mut n = 0;
        if !self.timeout(1, ms)
            || unsafe {
                WinUsb_WritePipe(
                    self.handle,
                    1,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    &mut n,
                    null(),
                )
            } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if n as usize != bytes.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }
    fn read(&self, ms: u32) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; self.size];
        let mut n = 0;
        if !self.timeout(0x81, ms.max(1))
            || unsafe {
                WinUsb_ReadPipe(
                    self.handle,
                    0x81,
                    bytes.as_mut_ptr(),
                    bytes.len() as u32,
                    &mut n,
                    null(),
                )
            } == 0
        {
            return Err(io::Error::last_os_error());
        }
        bytes.truncate(n as usize);
        Ok(bytes)
    }
    pub fn send(&self, bytes: &[u8]) -> bool {
        if self.write(bytes, 120).is_err() {
            return false;
        }
        let _ = self.read(if bytes[0] == 0x61 { 20 } else { 5 });
        true
    }
    pub fn exchange(&self, bytes: &[u8], expected: u8, ms: u32) -> Option<Vec<u8>> {
        self.write(bytes, ms).ok()?;
        matching_reply(Reply::Controller(expected), ms, |remaining| {
            self.read(remaining)
        })
        .ok()
    }
    pub fn exchange_oled(&self, bytes: &[u8], expected: u8, ms: u32) -> io::Result<Vec<u8>> {
        self.write(bytes, ms)
            .map_err(|e| io::Error::new(e.kind(), format!("USB write failed ({e})")))?;
        matching_reply(Reply::Oled(expected), ms, |remaining| self.read(remaining))
    }
    pub fn install_oled(&self, bytes: &[u8]) -> io::Result<InstallAck> {
        // The screen runs the installer synchronously before answering. A
        // failed write must never enter the missing-reply recovery path.
        self.write(bytes, 2000)?;
        install_reply(|remaining| self.read(remaining))
    }
    // Directory replies are text fragments, not command acknowledgements.
    pub fn oled_listing_fragment(&self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        self.write(bytes, 2000)?;
        matching_reply(Reply::Listing, 300, |remaining| self.read(remaining))
    }
    pub fn oled_restart(&self, bytes: &[u8]) -> io::Result<()> {
        self.write(bytes, 2000)
    }
}

#[derive(Debug, PartialEq)]
pub enum InstallAck {
    Received,
    TimedOut,
}

fn install_reply(mut read: impl FnMut(u32) -> io::Result<Vec<u8>>) -> io::Result<InstallAck> {
    let reply = matching_reply(Reply::Oled(0x2b), 90_000, |remaining| {
        read(remaining).map_err(|err| {
            // WinUSB reports a pipe timeout as ERROR_SEM_TIMEOUT.
            if err.raw_os_error() == Some(121) {
                io::Error::new(io::ErrorKind::TimedOut, err)
            } else {
                err
            }
        })
    });
    match reply {
        Ok(bytes) if bytes.get(1) == Some(&200) => Ok(InstallAck::Received),
        Ok(_) => Err(io::Error::other("Unexpected OLED installation reply.")),
        Err(err) if err.kind() == io::ErrorKind::TimedOut => Ok(InstallAck::TimedOut),
        Err(err) => Err(err),
    }
}

enum Reply {
    Controller(u8),
    Oled(u8),
    Listing,
}

fn matching_reply(
    expected: Reply,
    ms: u32,
    mut read: impl FnMut(u32) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<u8>> {
    let start = Instant::now();
    let mut last = None;
    let mut consecutive_empty = 0;
    let error = loop {
        let remaining = ms.saturating_sub(start.elapsed().as_millis() as u32);
        if remaining == 0 {
            break io::Error::from(io::ErrorKind::TimedOut);
        }
        match read(remaining) {
            Ok(reply) if reply.is_empty() => {
                // The OLED can return zero-length terminators between replies.
                // Preserve the existing fail-fast path for cooling controllers.
                if matches!(expected, Reply::Controller(_)) {
                    break io::ErrorKind::UnexpectedEof.into();
                }
                consecutive_empty += 1;
                if consecutive_empty > 2 {
                    sleep(Duration::from_millis(1));
                }
            }
            Ok(reply) => {
                match expected {
                    // A zero-byte USB terminator is not a page. A full page
                    // of padding is, and must advance the listing cursor.
                    Reply::Listing => return Ok(reply),
                    Reply::Oled(code) | Reply::Controller(code) if reply[0] == code => {
                        return Ok(reply);
                    }
                    _ => {}
                }
                consecutive_empty = 0;
                last = reply.first().copied();
            }
            Err(e) => break e,
        }
    };
    let detail = match last {
        Some(code) => format!("Last USB reply was 0x{code:02X} ({error})"),
        None => format!("USB read failed ({error})"),
    };
    Err(io::Error::new(error.kind(), detail))
}
pub fn pump_target(percent: f32) -> f32 {
    (1600. + (percent.clamp(20., 100.) - 20.) * 10.).round_ties_even()
}
pub fn pump_packet(percent: f32) -> [u8; 8] {
    // Calibrated HydroShift II table. Restrict requested speed to 1600–2400 RPM.
    let target = pump_target(percent);
    let points = [
        (1577, 250),
        (1608, 300),
        (1663, 400),
        (1725, 500),
        (1783, 600),
        (1838, 700),
        (1895, 800),
        (1950, 900),
        (2013, 1000),
        (2073, 1100),
        (2130, 1200),
        (2188, 1300),
        (2248, 1400),
        (2305, 1500),
        (2365, 1600),
        (2420, 1700),
    ];
    let mut val = 1700u16;
    for pair in points.windows(2) {
        let (a, x) = pair[0];
        let (b, y) = pair[1];
        if target <= b as f32 {
            val = (x as f32 + (target - a as f32) * (y - x) as f32 / (b - a) as f32)
                .round_ties_even() as u16;
            break;
        }
    }
    let [a, b] = val.to_be_bytes();
    [0x61, a, b, 0, 0, 0, 0, 0]
}
pub fn coolant(r: &[u8]) -> Option<f32> {
    match r {
        [0x60, t @ 1..=254, _, ..] => Some(*t as f32),
        _ => None,
    }
}
pub fn rpm(r: &[u8]) -> Option<u32> {
    if let [0x62, a, b, ..] = r {
        let raw = u16::from_be_bytes([*a, *b]) as u32;
        Some(raw.saturating_sub(match raw {
            0..=1800 => 40,
            1801..=2500 => 50,
            _ => 60,
        }))
    } else {
        None
    }
}
pub fn p28(duty: Option<f32>) -> [u8; 64] {
    let mut p = [0; 64];
    p[0] = 0x13;
    p[1..5].fill(duty.map_or(6, |v| (v.clamp(8., 100.) * 2.55).round_ties_even() as u8));
    p
}
pub fn ring(l: &Light, t: f32) -> [[u8; 64]; 3] {
    let mut packets = [[0u8; 64]; 3];
    let speed = l.speed.clamp(1, 5) as f32;
    let d = if l.direction == 1 { -1. } else { 1. };
    let v = l.brightness.min(100) as f32 / 100.;
    let [r, g, b, _] = rgba(&l.color);
    for i in 0..45 {
        let p = i as f32 / 45.;
        let h = |hue: f32, s: f32, v: f32| {
            let hue = hue.rem_euclid(360.) / 60.;
            [5., 3., 1.].map(|k| {
                let k = (k + hue) % 6.;
                (255. * v * (1. - s * k.min(4. - k).clamp(0., 1.))).round() as u8
            })
        };
        let color = match l.effect {
            1 | 2 => {
                let a = if l.effect == 2 {
                    0.59 + 0.41 * (t * speed * 1.25).sin()
                } else {
                    1.
                };
                [r, g, b].map(|c| (c as f32 * v * a).round() as u8)
            }
            3 => h(t * speed * 18., 1., v),
            4 => {
                let delta = ((t * speed * 0.16 * d - p) * d).rem_euclid(1.);
                h(
                    t * 35. + p * 90.,
                    0.9,
                    v * (1. - delta / 0.24).max(0.).powi(2),
                )
            }
            5 => h(p * 540. - d * t * speed * 55., 1., v),
            6 => h(
                p * 100. + d * t * speed * 22.,
                0.85,
                v * (0.725 + 0.275 * (p * std::f32::consts::TAU * 2. - d * t * speed * 2.).sin()),
            ),
            7 => [0; 3],
            _ => h(p * 360. + d * t * speed * 28., 1., v),
        };
        let buf = &mut packets[i / 15];
        buf[0] = 0x11;
        buf[1] = (i / 15 * 15) as u8;
        let offset = 4 + i % 15 * 3;
        buf[offset..offset + 3].copy_from_slice(&color);
    }
    packets
}

pub struct Hid {
    file: File,
    pub prefix: String,
    output: usize,
    feature: usize,
}
impl Hid {
    pub fn open(path: &str) -> Option<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
        let raw = file.as_raw_handle();
        let mut caps = HIDP_CAPS::default();
        let mut serial = [0u16; 126];
        // Query report sizes from the device before constructing padded writes.
        unsafe {
            let mut info = 0;
            if !HidD_GetPreparsedData(raw, &mut info) {
                return None;
            }
            let status = HidP_GetCaps(info, &mut caps);
            HidD_FreePreparsedData(info);
            if status < 0 {
                return None;
            }
            HidD_GetSerialNumberString(raw, serial.as_mut_ptr().cast(), 252);
        }
        let id = String::from_utf16_lossy(&serial)
            .trim_end_matches('\0')
            .trim()
            .to_lowercase();
        Some(Self {
            file,
            prefix: format!(
                "hid:0cf2:a102:{}:fan",
                if id.is_empty() { "default" } else { &id }
            ),
            output: caps.OutputReportByteLength as usize,
            feature: caps.FeatureReportByteLength as usize,
        })
    }
    fn report(&self) -> Option<[u8; 65]> {
        let mut data = [0; 65];
        data[0] = 0xe0;
        unsafe { HidD_GetInputReport(self.file.as_raw_handle(), data.as_mut_ptr().cast(), 65) }
            .then_some(data)
    }
    pub fn rpms(&self) -> Option<[u32; 4]> {
        let data = self.report()?;
        if data[0] != 0xe0 {
            return None;
        }
        Some(std::array::from_fn(|i| {
            u16::from_be_bytes([data[i * 2 + 1], data[i * 2 + 2]]) as u32
        }))
    }
    fn write(&mut self, data: &[u8]) -> bool {
        if self.output < data.len() {
            return false;
        }
        let mut buf = vec![0; self.output];
        buf[..data.len()].copy_from_slice(data);
        self.file.write(&buf).is_ok_and(|n| n == buf.len())
    }
    fn feature(&self, data: &[u8]) -> bool {
        if self.feature < data.len() {
            return false;
        }
        let mut buf = vec![0; self.feature];
        buf[..data.len()].copy_from_slice(data);
        unsafe {
            HidD_SetFeature(
                self.file.as_raw_handle(),
                buf.as_ptr().cast(),
                buf.len() as u32,
            )
        }
    }
    pub fn port(&self, id: &str) -> Option<u8> {
        id.strip_prefix(&self.prefix)?
            .parse()
            .ok()
            .filter(|i| (1..=4).contains(i))
    }
    pub fn duty(&mut self, id: &str, duty: Option<f32>) -> bool {
        let Some(i) = self.port(id) else { return false };
        let mode = |auto: bool| {
            [
                0xe0,
                0x10,
                0x62,
                (if auto { 0x11 } else { 0x10 }) << (i - 1),
            ]
        };
        if !self.write(&mode(duty.is_none())) {
            return false;
        }
        let Some(d) = duty else { return true };
        sleep(Duration::from_millis(100));
        if self.write(&[
            0xe0,
            31 + i,
            0,
            ((250. + 17.5 * d.clamp(20., 100.)) / 20.) as u8,
        ]) {
            true
        } else {
            self.write(&mode(true));
            false
        }
    }
    pub fn light(&mut self, id: &str, l: &Light) -> bool {
        let cable = id == STRIMER;
        let ports: Vec<u8> = if cable {
            if !self.feature(&[0xe0, 0x50, 1]) {
                return false;
            }
            let Some(count) = self.report().map(|r| r[1]).filter(|v| matches!(v, 4 | 6)) else {
                return false;
            };
            (0..6 + count).collect()
        } else if let Some(i) = self.port(id) {
            vec![i * 2 - 1, i * 2 - 2]
        } else {
            return false;
        };
        let mode = if cable {
            [5, 1, 2, 4, 32, 28, 30, 0]
        } else {
            [5, 1, 2, 24, 25, 26, 45, 0]
        }[l.effect.min(7) as usize];
        let speed = [2, 1, 0, 255, 254][l.speed.clamp(1, 5) as usize - 1];
        let bright = match l.brightness {
            0 if cable => 255,
            0 => 8,
            1..=20 => 4,
            21..=40 => 3,
            41..=60 => 2,
            61..=80 => 1,
            _ => 0,
        };
        let [r, g, b, _] = rgba(&l.color);
        let base = if mode == 0 { [0; 3] } else { [r, b, g] };
        for &port in &ports {
            let conf = [
                0xe0,
                0x10 | port,
                mode,
                speed,
                (l.direction == 1) as u8 ^ cable as u8,
                bright,
                0,
            ];
            let mut data = vec![0xe0, 0x30 | port];
            if mode <= 2 {
                for _ in 0..if cable {
                    27
                } else if port % 2 == 1 {
                    48
                } else {
                    32
                } {
                    data.extend(base)
                }
            } else if cable {
                data.extend([
                    255, 0, 0, 255, 0, 105, 255, 0, 215, 0, 0, 255, 0, 255, 0, 170, 255, 0,
                ])
            } else {
                for _ in 0..4 {
                    data.extend([255, 0, 0, 255, 0, 180, 0, 255, 180, 150, 255, 0])
                }
            }
            if cable {
                if !self.feature(&conf[..6]) {
                    return false;
                }
                sleep(Duration::from_millis(40));
            }
            if !self.write(&data) {
                return false;
            }
            sleep(Duration::from_millis(if cable { 40 } else { 20 }));
            if !cable {
                if !self.feature(&conf) {
                    return false;
                }
                sleep(Duration::from_millis(20));
            }
        }
        if cable {
            let mask = (1u16 << ports.len()) - 1;
            self.feature(&[0xe0, 0x2c, (mask >> 8) as u8, mask as u8])
        } else {
            self.feature(&[0xe0, 0x60, 0, 1, 0, 0, 0])
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_matches_exact_device_and_composite_interfaces_only() {
        let mut paths = vec![format!("usb#{OLED}0#serial"), format!("usb#{OLED}")];
        assert_eq!(locate(&paths, OLED), None);
        paths.push(format!("usb#{OLED}&mi_00#serial"));
        assert_eq!(locate(&paths, OLED), Some(paths[2].as_str()));
        paths[2] = format!("usb#{OLED}#serial");
        assert_eq!(locate(&paths, OLED), Some(paths[2].as_str()));
    }
    #[test]
    fn installation_waits_for_a_slow_reply_and_distinguishes_usb_timeouts() {
        let mut replies = [vec![], vec![0x28, 200], vec![0x2b, 200]].into_iter();
        let ack = install_reply(|remaining| {
            assert!(remaining > 60_000);
            Ok(replies.next().unwrap())
        })
        .unwrap();
        assert_eq!(ack, InstallAck::Received);
        assert_eq!(
            install_reply(|_| Err(io::Error::from_raw_os_error(121))).unwrap(),
            InstallAck::TimedOut
        );
        assert!(install_reply(|_| Err(io::Error::from_raw_os_error(5))).is_err());
        assert!(install_reply(|_| Ok(vec![0x2b, 0])).is_err());
        assert!(install_reply(|_| Ok(vec![0x2b])).is_err());
    }
    #[test]
    fn listing_skips_usb_terminators_but_counts_padded_pages() {
        let mut data = b"result:dir:file:".to_vec();
        data.resize(512, 0);
        let mut replies = [vec![], data.clone(), vec![], vec![0; 512]].into_iter();
        for expected in [data, vec![0; 512]] {
            let page =
                matching_reply(Reply::Listing, 300, |_| Ok(replies.next().unwrap())).unwrap();
            assert_eq!(page, expected);
        }
        assert_eq!(replies.len(), 0);
    }
    #[test]
    fn oled_skips_empty_transfers_before_and_after_a_delayed_stop() {
        for expected in [0x34, 0x67, 0x79] {
            let mut replies = [vec![], vec![0x7b], vec![], vec![expected, 2]].into_iter();
            let reply =
                matching_reply(Reply::Oled(expected), 2000, |_| Ok(replies.next().unwrap()))
                    .unwrap();
            assert_eq!(reply, [expected, 2]);
            assert!(replies.next().is_none());
        }
    }
    #[test]
    fn empty_transfers_do_not_extend_oled_deadline_or_delay_cooling() {
        let mut stop = Some(vec![0x7b]);
        let err = matching_reply(Reply::Oled(0x34), 20, |_| {
            Ok(stop.take().unwrap_or_default())
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(err.to_string().contains("0x7B"));

        let mut replies = [vec![], vec![0x60, 32, 1]].into_iter();
        let err = matching_reply(Reply::Controller(0x60), 550, |_| {
            Ok(replies.next().unwrap())
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(replies.len(), 1);
    }
    #[test]
    fn delayed_ack_is_not_mistaken_for_another_command() {
        let mut replies = [Ok(vec![0x7b]), Ok(vec![0x34, 1])].into_iter();
        assert_eq!(
            matching_reply(Reply::Oled(0x34), 2000, |_| replies.next().unwrap()).unwrap(),
            [0x34, 1]
        );
        let mut replies = [
            Ok(vec![0x7b]),
            Ok(vec![]),
            Err(io::Error::from_raw_os_error(121)),
        ]
        .into_iter();
        let err = matching_reply(Reply::Oled(0x34), 2000, |_| replies.next().unwrap()).unwrap_err();
        assert!(err.to_string().contains("0x7B") && err.to_string().contains("121"));
    }
    #[test]
    fn pump_and_receiver() {
        assert_eq!(pump_packet(0.), pump_packet(20.));
        assert_eq!(pump_packet(100.), pump_packet(110.));
        assert_eq!(rpm(&[0x62, 7, 208]), Some(1950));
        assert_eq!(coolant(&[0x60, 255, 0]), None);
        assert_eq!(coolant(&[0x60, 32, 1]), Some(32.));
        assert_eq!(&p28(None)[..5], &[19, 6, 6, 6, 6]);
    }
    #[test]
    fn static_ring() {
        let l = Light {
            effect: 1,
            color: "#FF00FF".into(),
            brightness: 80,
            ..Default::default()
        };
        let p = ring(&l, 0.);
        assert_eq!(&p[2][..7], &[17, 30, 0, 0, 204, 0, 204]);
        assert_eq!(p, ring(&l, 8.));
    }
}
