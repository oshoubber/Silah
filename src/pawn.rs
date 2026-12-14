//! Shared CPU-only reads and fixed driver entry points. No user-selected modules.
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::*, Threading::*},
    },
    w,
};
pub(crate) struct Dll(pub(crate) HMODULE);
impl Drop for Dll {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
macro_rules! symbol {
    ($dll:expr,$name:literal,$ty:ty) => {
        GetProcAddress($dll.0, concat!($name, "\0").as_ptr())
            .map(|proc| std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(proc))?
    };
}

// Only pinned, unmodified modules can be loaded by the two private sensor adapters.
type Close = unsafe extern "system" fn(HANDLE) -> i32;
type Execute = unsafe extern "system" fn(
    HANDLE,
    *const u8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
pub(crate) struct Pawn {
    _lib: Dll,
    pub(crate) handle: HANDLE,
    pub(crate) execute: Execute,
    close: Close,
}
pub(crate) struct Cpu {
    driver: Pawn,
    amd: bool,
}
impl Drop for Pawn {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
        }
    }
}
pub(crate) fn valid(v: f32) -> Option<f32> {
    (v > 0. && v <= 145.).then_some(v)
}
fn zen(raw: u32) -> Option<f32> {
    valid((raw >> 21) as f32 / 8. - if raw & 0x80000 != 0 { 49. } else { 0. })
}
fn driver_path() -> Option<Vec<u16>> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFilesX64, SHGetKnownFolderPath};
    // Read the machine's native Program Files location. The service must
    // never search the application folder, working directory or PATH.
    unsafe {
        let mut folder = null_mut();
        let result = SHGetKnownFolderPath(&FOLDERID_ProgramFilesX64, 0, null_mut(), &mut folder);
        if folder.is_null() {
            return None;
        }
        let path = (result >= 0).then(|| {
            let mut buf = windows::core::PWSTR(folder).as_wide().to_vec();
            buf.extend(r"\PawnIO\PawnIOLib.dll".encode_utf16().chain([0]));
            buf
        });
        windows::Win32::System::Com::CoTaskMemFree(Some(folder.cast()));
        path
    }
}
impl Pawn {
    pub(crate) fn load(module: &[u8]) -> Option<Self> {
        type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
        type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
        // The fixed installed DLL owns the executor. ABI and element counts follow PawnIOLib.h.
        unsafe {
            let lib = Dll(LoadLibraryExW(
                driver_path()?.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            ));
            if lib.0.is_null() {
                return None;
            }
            let open = symbol!(lib, "pawnio_open", Open);
            let load = symbol!(lib, "pawnio_load", Load);
            let execute = symbol!(lib, "pawnio_execute", Execute);
            let close = symbol!(lib, "pawnio_close", Close);
            let mut handle = null_mut();
            let code = open(&mut handle);
            if code < 0 || handle.is_null() {
                eprintln!("PawnIO open {code:#x}");
                return None;
            }
            let cpu = Self {
                _lib: lib,
                handle,
                close,
                execute,
            };
            let code = load(handle, module.as_ptr(), module.len());
            if code < 0 {
                eprintln!("PawnIO module load {code:#x}");
                return None;
            }
            Some(cpu)
        }
    }
}
impl Cpu {
    pub(crate) fn open() -> Option<Self> {
        let vendor = std::arch::x86_64::__cpuid(0);
        let id = std::arch::x86_64::__cpuid(1).eax;
        let family = ((id >> 8) & 15) + ((id >> 20) & 255);
        let amd =
            vendor.ebx == u32::from_le_bytes(*b"Auth") && matches!(family, 0x17 | 0x19 | 0x1a);
        let module: &[u8] = if amd {
            include_bytes!("../assets/AMDFamily17.bin")
        } else if vendor.ebx == u32::from_le_bytes(*b"Genu")
            && family == 6
            && std::arch::x86_64::__cpuid(6).eax & 64 != 0
        {
            include_bytes!("../assets/IntelMSR.bin")
        } else {
            return None;
        };
        Some(Self {
            driver: Pawn::load(module)?,
            amd,
        })
    }
    pub(crate) fn read(&self) -> Option<f32> {
        let read = |key: u64| {
            let mut result = 0;
            let mut size = 0;
            let f = if self.amd {
                c"ioctl_read_smn"
            } else {
                c"ioctl_read_msr"
            };
            let hr = unsafe {
                (self.driver.execute)(
                    self.driver.handle,
                    f.as_ptr().cast(),
                    &key,
                    1,
                    &mut result,
                    1,
                    &mut size,
                )
            };
            if hr < 0 {
                eprintln!("PawnIO read {hr:#x}")
            }
            (hr >= 0 && size == 1).then_some(result as u32)
        };
        if self.amd {
            // Share LibreHardwareMonitor's PCI lock. A busy bus is a missing sample.
            let raw = with_bus(w!("Global\\Access_PCI"), || read(0x59800))??;
            zen(raw)
        } else {
            let target = (read(0x1a2)? >> 16) & 255;
            let status = read(0x1b1)?;
            if status & 0x80000000 == 0 || !(60..=125).contains(&target) {
                return None;
            }
            valid(target as f32 - ((status >> 16) & 127) as f32)
        }
    }
}
pub fn with_bus<T>(name: *const u16, f: impl FnOnce() -> T) -> Option<T> {
    unsafe {
        let mutex = CreateMutexW(null(), 0, name);
        if mutex.is_null() {
            return None;
        }
        let result = if matches!(
            WaitForSingleObject(mutex, 15),
            WAIT_OBJECT_0 | WAIT_ABANDONED
        ) {
            let v = f();
            ReleaseMutex(mutex);
            Some(v)
        } else {
            None
        };
        CloseHandle(mutex);
        result
    }
}

#[test]
fn cpu_readings() {
    assert_eq!(zen(400 << 21), Some(50.));
    assert_eq!(zen((800 << 21) | 0x80000), Some(51.));
    assert_eq!(zen(0), None);
    assert_eq!(zen(u32::MAX), None);
}
