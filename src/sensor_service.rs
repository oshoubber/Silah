#![windows_subsystem = "windows"]
//! Optional Silah CPU Sensor service. Only the Windows service manager can
//! start this entry point. It has no command parser, UI, network or plugins.
mod header_service;
mod ite;
mod pawn;
mod sensor_wire;
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicPtr, Ordering},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, SECURITY_ATTRIBUTES},
        System::{Registry::*, Services::*, SystemInformation::GetTickCount64, Threading::*},
    },
    w,
};

const NAME: *const u16 = w!("SilahCpuSensor");
static STOP: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

// Interactive sessions may signal demand only. They cannot change the ACL,
// read driver handles, select registers, supply commands or write a sample.
fn demand_event(name: *const u16) -> Result<Handle, u32> {
    unsafe {
        let mut descriptor = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;SY)(A;;0x00000002;;;IU)"),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(GetLastError());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        SetLastError(0);
        let raw = CreateEventW(&sa, 0, 0, name);
        let err = GetLastError();
        LocalFree(descriptor);
        if raw.is_null() {
            return Err(err);
        }
        let event = Handle(raw);
        if err == ERROR_ALREADY_EXISTS {
            return Err(err);
        }
        Ok(event)
    }
}

fn output_key() -> Result<Key, u32> {
    let mut key = null_mut();
    // Use the machine registry's inherited administrator-write, user-read
    // permissions. Reads use the matching native 64-bit registry view.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            sensor_wire::KEY,
            0,
            null(),
            REG_OPTION_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            null(),
            &mut key,
            null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    Ok(Key(key))
}

fn encode(value: Option<f32>, now: u64) -> u64 {
    let centi = value
        .and_then(pawn::valid)
        .map_or(0, |v| (v * 100.).round() as u16);
    (now << 16) | u64::from(centi)
}
fn publish(key: &Key, value: Option<f32>) -> Result<(), u32> {
    let now = unsafe { GetTickCount64() };
    let word = encode(value, now);
    debug_assert_eq!(sensor_wire::decode(word, now).is_some(), value.is_some());
    let data = word.to_le_bytes();
    let status = unsafe {
        RegSetValueExW(
            key.0,
            sensor_wire::VALUE,
            0,
            REG_QWORD,
            data.as_ptr(),
            data.len() as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(status)
    }
}

fn fan_bytes(sample: Option<&sensor_wire::FanSample>, now: u64) -> [u8; sensor_wire::FAN_BYTES] {
    let mut bytes = [0; sensor_wire::FAN_BYTES];
    bytes[..8].copy_from_slice(&now.to_le_bytes());
    if let Some(sample) = sample {
        bytes[8..10].copy_from_slice(&sample.chip.to_le_bytes());
        for (slot, rpm) in bytes[10..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(sample.rpm)
        {
            *slot = (rpm.unwrap_or(0) as u16).to_le_bytes();
        }
    }
    debug_assert_eq!(sensor_wire::FanSample::decode(&bytes, now).as_ref(), sample);
    bytes
}

#[derive(Default)]
struct FanMonitor {
    reader: Option<ite::Drive>,
    owner: Option<Vec<u16>>,
    next_open: u64,
    until: u64,
    next_sample: u64,
}
impl FanMonitor {
    fn tick(&mut self, key: &Key, wake: HANDLE, now: u64) {
        if unsafe { WaitForSingleObject(wake, 0) } == WAIT_OBJECT_0 {
            self.until = now + 12500;
        }
        if now >= self.until {
            self.reader = None;
            return;
        }
        if now < self.next_sample {
            return;
        }
        self.next_sample = now + 950;
        if self.reader.is_none() && now >= self.next_open {
            self.reader = ite::Drive::open();
            self.next_open = now + 10000;
        }
        let sample = self.reader.as_ref().and_then(|d| d.reader.sample());
        if let (Some(reader), Some(owner)) = (&mut self.reader, &self.owner) {
            let request = header_service::read(owner, now);
            let rpm = sample.as_ref().map_or([None; 6], |s| s.rpm);
            let result = header_service::update(reader, request, rpm);
            let data = sensor_wire::pack(now, result).to_le_bytes();
            unsafe {
                RegSetValueExW(key.0, sensor_wire::STATUS, 0, REG_QWORD, data.as_ptr(), 8);
            }
        }
        let bytes = fan_bytes(sample.as_ref(), now);
        // A failed fan read must not interrupt CPU temperature monitoring.
        unsafe {
            RegSetValueExW(
                key.0,
                sensor_wire::FAN_VALUE,
                0,
                REG_BINARY,
                bytes.as_ptr(),
                bytes.len() as u32,
            );
        }
    }
}

unsafe extern "system" fn control(code: u32) {
    if matches!(code, SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN) {
        let stop = STOP.load(Ordering::Acquire);
        if !stop.is_null() {
            unsafe {
                SetEvent(stop);
            }
        }
    }
}
fn status(handle: SERVICE_STATUS_HANDLE, state: u32, error: u32) {
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: error,
        dwWaitHint: if state == SERVICE_START_PENDING {
            3000
        } else {
            0
        },
        ..Default::default()
    };
    unsafe {
        SetServiceStatus(handle, &s);
    }
}

fn run(handle: SERVICE_STATUS_HANDLE, stop: HANDLE) -> Result<(), u32> {
    let key = output_key()?;
    publish(&key, None)?;
    let event = demand_event(sensor_wire::WAKE)?;
    let fast = demand_event(sensor_wire::FAST_WAKE)?;
    let fan_event = demand_event(sensor_wire::FAN_WAKE)?;
    status(handle, SERVICE_RUNNING, 0);
    let result = monitor(stop, event.0, fast.0, |v, fans| {
        publish(&key, v)?;
        fans.tick(&key, fan_event.0, unsafe { GetTickCount64() });
        Ok(())
    });
    let _ = publish(&key, None);
    result
}
// Renew the faster cadence from live dashboard reads. A short lease spans
// adjacent polls and expires even if the editor exits unexpectedly.
#[derive(Default)]
struct Cadence {
    fast_until: u64,
}
impl Cadence {
    fn delay(&mut self, now: u64, fast: bool, next_fan_sample: u64) -> u32 {
        if fast {
            self.fast_until = now + 1800;
        }
        // Finish the second half of an existing fan interval before slowing
        // down. This keeps RPM and header control on their usual cadence.
        if now < self.fast_until || (now < next_fan_sample && next_fan_sample - now <= 600) {
            600
        } else {
            sensor_wire::BACKGROUND_MS
        }
    }
}
fn monitor(
    stop: HANDLE,
    event: HANDLE,
    fast: HANDLE,
    mut write: impl FnMut(Option<f32>, &mut FanMonitor) -> Result<(), u32>,
) -> Result<(), u32> {
    let signals = [stop, event];
    loop {
        // No polling or open driver handle while Silah is closed.
        match unsafe { WaitForMultipleObjects(2, signals.as_ptr(), 0, INFINITE) } {
            WAIT_OBJECT_0 => return Ok(()),
            1 => {}
            _ => return Err(unsafe { GetLastError() }),
        }
        let mut fans = FanMonitor {
            owner: header_service::owner_key(),
            ..Default::default()
        };
        let mut cpu = None;
        let mut next_open = 0;
        let mut misses = 0;
        let mut last_demand = unsafe { GetTickCount64() };
        let mut cadence = Cadence::default();
        loop {
            let now = unsafe { GetTickCount64() };
            if unsafe { WaitForSingleObject(event, 0) } == WAIT_OBJECT_0 {
                last_demand = now;
            }
            if now.saturating_sub(last_demand) > 12500 {
                write(None, &mut fans)?;
                break;
            }
            if cpu.is_none() && now >= next_open {
                cpu = pawn::Cpu::open();
                next_open = now + 10000;
            }
            let reading = cpu.as_ref().and_then(pawn::Cpu::read);
            if reading.is_some() {
                misses = 0;
            } else {
                misses += 1;
                if misses >= 3 {
                    cpu = None;
                    misses = 0;
                }
            }
            write(reading, &mut fans)?;
            let requested = unsafe { WaitForSingleObject(fast, 0) } == WAIT_OBJECT_0;
            let delay = cadence.delay(now, requested, fans.next_sample);
            match unsafe { WaitForSingleObject(stop, delay) } {
                WAIT_OBJECT_0 => return Ok(()),
                WAIT_TIMEOUT => {}
                _ => return Err(unsafe { GetLastError() }),
            }
        }
    }
}
unsafe extern "system" fn service_main(_: u32, _: *mut *mut u16) {
    let handle = unsafe { RegisterServiceCtrlHandlerW(NAME, Some(control)) };
    if handle.is_null() {
        return;
    }
    status(handle, SERVICE_START_PENDING, 0);
    let stop = unsafe { CreateEventW(null(), 1, 0, null()) };
    if stop.is_null() {
        status(handle, SERVICE_STOPPED, unsafe { GetLastError() });
        return;
    }
    // Process-lifetime event. A concurrent shutdown callback may still be
    // finishing when the service reports STOPPED.
    STOP.store(stop, Ordering::Release);
    let result = run(handle, stop);
    STOP.store(null_mut(), Ordering::Release);
    status(handle, SERVICE_STOPPED, result.err().unwrap_or(0));
}
fn main() {
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: NAME.cast_mut(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        std::process::exit(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demand_uses_a_signal_only_and_idle_stop_does_not_contact_a_driver() {
        let event = demand_event(null()).unwrap();
        let stop = Handle(unsafe { CreateEventW(null(), 1, 1, null()) });
        assert!(!stop.0.is_null());
        let fast = demand_event(null()).unwrap();
        monitor(stop.0, event.0, fast.0, |_, _| panic!("Unexpected sample")).unwrap();
    }
    #[test]
    fn dashboard_demand_expires_without_delaying_the_next_fan_read() {
        let mut cadence = Cadence::default();
        assert_eq!(cadence.delay(0, false, 0), 1200);
        assert_eq!(cadence.delay(1200, true, 2150), 600);
        assert_eq!(cadence.delay(1800, false, 2150), 600);
        assert_eq!(cadence.delay(2400, false, 3350), 600);
        assert_eq!(cadence.delay(3000, false, 3350), 600);
        assert_eq!(cadence.delay(3600, false, 4550), 1200);
        assert_eq!(cadence.delay(4800, true, 5750), 600);
    }
    #[test]
    fn motherboard_sample_requires_a_known_chip_and_recent_readings() {
        use sensor_wire::FanSample;
        let sample = FanSample {
            chip: 0x8696,
            rpm: [Some(2149), Some(781), None, Some(1075), None, None],
        };
        let now = 40_000;
        let mut bytes = fan_bytes(Some(&sample), now);
        assert_eq!(FanSample::decode(&bytes, now + 1200), Some(sample));
        assert!(FanSample::decode(&bytes, now + 1801).is_none());
        assert!(FanSample::decode(&bytes, now - 1).is_none());
        bytes[9] = 0xff;
        assert!(FanSample::decode(&bytes, now).is_none());
        assert!(FanSample::decode(&fan_bytes(None, now), now).is_none());
    }
    #[test]
    fn service_wire_round_trip() {
        let now = 49_000_000_000u64;
        for t in [33., 72.25, 100.] {
            assert_eq!(sensor_wire::decode(encode(Some(t), now), now + 20), Some(t));
        }
        for t in [None, Some(f32::NAN), Some(300.)] {
            assert_eq!(sensor_wire::decode(encode(t, now), now), None);
        }
    }
}
