use crate::{
    pawn::{Cpu, Dll, valid},
    sensor_wire,
};
use std::{
    ffi::c_void,
    io::{BufRead, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    ptr::null_mut,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::*, Registry::*, SystemInformation::GetTickCount64, Threading::*},
    },
    w,
};

pub mod board;

// Demand events themselves carry no payload, paths, bus addresses, commands or settings.
fn signal(name: *const u16) -> bool {
    unsafe {
        let wake = OpenEventW(EVENT_MODIFY_STATE, 0, name);
        if wake.is_null() {
            return false;
        }
        let signaled = SetEvent(wake);
        CloseHandle(wake);
        signaled != 0
    }
}
pub fn request_fast_samples() {
    signal(sensor_wire::FAST_WAKE);
}

pub fn supports_adaptive_sampling() -> bool {
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, sensor_wire::FAST_WAKE);
        if event.is_null() {
            return false;
        }
        CloseHandle(event);
        true
    }
}

pub fn header_status() -> Option<[u8; 2]> {
    let mut word = 0u64;
    let mut len = 8;
    unsafe {
        let result = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sensor_wire::KEY,
            sensor_wire::STATUS,
            RRF_RT_REG_QWORD | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            (&mut word as *mut u64).cast(),
            &mut len,
        );
        if result != ERROR_SUCCESS || len != 8 {
            return None;
        }
        sensor_wire::unpack(word, GetTickCount64(), 1800)
    }
}
pub fn request_headers(duties: [u8; 2]) -> bool {
    let path: Vec<u16> = sensor_wire::USER_KEY.encode_utf16().chain([0]).collect();
    unsafe {
        let mut key = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            null_mut(),
            REG_OPTION_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            null_mut(),
            &mut key,
            null_mut(),
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let data = sensor_wire::pack(GetTickCount64(), duties).to_le_bytes();
        let result = RegSetValueExW(key, sensor_wire::REQUEST, 0, REG_QWORD, data.as_ptr(), 8);
        RegCloseKey(key);
        result == ERROR_SUCCESS && signal(sensor_wire::FAN_WAKE) && signal(sensor_wire::WAKE)
    }
}
pub fn fan_sample() -> Option<sensor_wire::FanSample> {
    if !signal(sensor_wire::FAN_WAKE) || !signal(sensor_wire::WAKE) {
        return None;
    }
    let mut buf = [0u8; sensor_wire::FAN_BYTES];
    let mut len = buf.len() as u32;
    unsafe {
        let result = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sensor_wire::KEY,
            sensor_wire::FAN_VALUE,
            RRF_RT_REG_BINARY | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        );
        if result != ERROR_SUCCESS || len as usize != buf.len() {
            return None;
        }
        sensor_wire::FanSample::decode(&buf, GetTickCount64())
    }
}

fn read_service() -> Option<Option<f32>> {
    if !signal(sensor_wire::WAKE) {
        return None;
    }
    unsafe {
        let mut sample = 0u64;
        let mut len = 8;
        let status = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sensor_wire::KEY,
            sensor_wire::VALUE,
            RRF_RT_REG_QWORD | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            (&mut sample as *mut u64).cast(),
            &mut len,
        );
        if status != ERROR_SUCCESS || len != 8 {
            return Some(None);
        }
        Some(sensor_wire::decode(sample, GetTickCount64()))
    }
}

#[derive(Default)]
pub struct Temperatures {
    cpu: Option<Cpu>,
    last_try: Option<Instant>,
    misses: u8,
}
impl Temperatures {
    pub fn sample(&mut self) -> (Option<f32>, String) {
        if let Some(reading) = read_service() {
            self.cpu = None;
            return (reading, "Silah CPU Sensor".into());
        }
        // Preserve direct access for machines where the existing account
        // already has it. Never request elevation in the editor or controller.
        if self.cpu.is_none() && self.last_try.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            self.last_try = Some(Instant::now());
            self.cpu = Cpu::open();
        }
        let value = self.cpu.as_ref().and_then(Cpu::read);
        if value.is_some() {
            self.misses = 0;
        } else if self.cpu.is_some() {
            self.misses = self.misses.saturating_add(1);
            if self.misses >= 3 {
                self.cpu = None;
                self.last_try = None;
                self.misses = 0;
            }
        }
        (
            value,
            if value.is_some() {
                "Direct sensor"
            } else {
                "Setup needed"
            }
            .into(),
        )
    }
}

// Never load NVML in the cooling process. Restrict imports to GPU 0 temperature.
pub fn gpu_child() -> Option<()> {
    type Init = unsafe extern "C" fn() -> i32;
    type Device = *mut c_void;
    type Get = unsafe extern "C" fn(u32, *mut Device) -> i32;
    type Temp = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
    unsafe {
        let lib = Dll(LoadLibraryExW(
            w!("nvml.dll"),
            null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        ));
        if lib.0.is_null() {
            return None;
        }
        let init = symbol!(lib, "nvmlInit_v2", Init);
        let close = symbol!(lib, "nvmlShutdown", Init);
        let get = symbol!(lib, "nvmlDeviceGetHandleByIndex_v2", Get);
        let temp = symbol!(lib, "nvmlDeviceGetTemperature", Temp);
        let mut device = null_mut();
        if init() != 0 {
            return None;
        }
        if get(0, &mut device) == 0 {
            for request in std::io::stdin().lock().lines() {
                if request.as_deref().ok() != Some("t") {
                    break;
                }
                let mut c = 0;
                if temp(device, 0, &mut c) != 0 || valid(c as f32).is_none() {
                    break;
                }
                if writeln!(std::io::stdout(), "{c}").is_err() {
                    break;
                }
            }
        }
        close();
        Some(())
    }
}
pub struct Gpu {
    value: Arc<Mutex<Option<(Instant, f32)>>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Gpu {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
impl Gpu {
    pub fn read(&self) -> Option<f32> {
        let (time, temp) = (*self.value.lock().ok()?)?;
        (time.elapsed().as_secs() < 4).then_some(temp)
    }
    pub fn new() -> Self {
        let value = Arc::new(Mutex::new(None));
        let out = value.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        std::thread::spawn(move || {
            let mut delay = 2;
            while !done.load(Ordering::Acquire) {
                if let Ok(mut child) = std::env::current_exe().and_then(|p| {
                    Command::new(p)
                        .arg("--gpu")
                        .creation_flags(0x08000000)
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .spawn()
                }) {
                    let mut stdin = child.stdin.take().unwrap();
                    let stdout = child.stdout.take().unwrap();
                    let (tx, rx) = std::sync::mpsc::sync_channel(1);
                    std::thread::spawn(move || {
                        for line in std::io::BufReader::new(stdout)
                            .lines()
                            .map_while(Result::ok)
                        {
                            if tx.send(line).is_err() {
                                break;
                            }
                        }
                    });
                    while !done.load(Ordering::Acquire) && stdin.write_all(b"t\n").is_ok() {
                        let Some(temp) = rx
                            .recv_timeout(Duration::from_secs(3))
                            .ok()
                            .and_then(|s| s.parse().ok())
                            .and_then(valid)
                        else {
                            break;
                        };
                        *out.lock().unwrap() = Some((Instant::now(), temp));
                        delay = 2;
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    *out.lock().unwrap() = None;
                    drop(stdin);
                    let _ = child.kill();
                    let _ = child.wait();
                }
                std::thread::sleep(Duration::from_secs(delay));
                delay = (delay * 2).min(60);
            }
        });
        Self { value, stop }
    }
}
