use std::{
    io,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    ptr::{null, null_mut},
    sync::atomic::AtomicBool,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*, Threading::*},
        UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
    },
    w,
};

mod tray;
pub use tray::Tray;
pub static EXIT: AtomicBool = AtomicBool::new(false);
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub struct Lease(HANDLE);
impl Lease {
    // Holding the original mutex keeps WPF and Rust from claiming the same controllers.
    pub fn take(name: &str) -> Option<Self> {
        unsafe {
            SetLastError(0);
            let h = CreateMutexW(null(), 1, wide(name).as_ptr());
            if h.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(h);
                return None;
            }
            Some(Self(h))
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}
pub fn activate() {
    unsafe {
        let window = FindWindowW(null(), w!("Silah · HydroShift II OLED"));
        if !window.is_null() && IsWindowVisible(window) == 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            AllowSetForegroundWindow(pid);
            PostMessageW(window, OPEN, 0, 0);
            return;
        }
        if !window.is_null() {
            ShowWindow(window, SW_RESTORE);
            SetForegroundWindow(window);
        }
    }
}
const OPEN: u32 = WM_APP + 144;
// eframe may still have the previous focus state when the tray callback
// finishes. Query the owning UI thread without changing keyboard routing.
pub fn panel_active(hwnd: HWND) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus};
    !hwnd.is_null()
        && unsafe {
            IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && (GetForegroundWindow() == hwnd
                    || (GetActiveWindow() == hwnd && GetFocus() == hwnd))
        }
}
pub fn focus_visible_panel(hwnd: HWND) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return false;
        }
        if IsIconic(hwnd) == 0 {
            // Desktop foreground permission and this UI thread's keyboard
            // focus are separate. Only call this on the panel's own thread.
            SetForegroundWindow(hwnd);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(hwnd);
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, null(), 0);
        }
        true
    }
}

pub struct TrayOwner(HWND);
impl TrayOwner {
    // Keep the window that received the user's action alive through process creation.
    pub fn hand_off(self, pid: u32) {
        unsafe {
            AllowSetForegroundWindow(pid);
        }
    }
}
impl Drop for TrayOwner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
pub enum TrayExit {
    Open(TrayOwner),
    Unavailable,
    Quit,
}
// This hidden HWND has no graphics context. Hardware workers outlive the UI.
pub fn wait_in_tray(demo: bool, mut next_wake: impl FnMut() -> Option<u32>) -> TrayExit {
    unsafe {
        let name = if demo {
            w!("Silah tray test")
        } else {
            w!("Silah · HydroShift II OLED")
        };
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            name,
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return TrayExit::Unavailable;
        }
        let owner = TrayOwner(hwnd);
        let tray = Tray::install(hwnd);
        if tray.is_none() {
            eprintln!("Notification icon unavailable");
            if !demo {
                return TrayExit::Unavailable;
            }
        }
        // Only arm a Windows timer when the user has enabled rotation.
        if let Some(ms) = next_wake() {
            SetTimer(hwnd, 1, ms, None);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd {
                match msg.message {
                    WM_TIMER if msg.wParam == 1 => {
                        KillTimer(hwnd, 1);
                        if let Some(ms) = next_wake() {
                            SetTimer(hwnd, 1, ms, None);
                        }
                        continue;
                    }
                    OPEN => {
                        SetForegroundWindow(hwnd);
                        return TrayExit::Open(owner);
                    }
                    WM_CLOSE | WM_ENDSESSION => break,
                    _ => {}
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        TrayExit::Quit
    }
}
pub fn browse() -> Option<PathBuf> {
    browse_filtered(
        "OLED media\0*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.svg;*.gif;*.mp4;*.mov;*.mkv;*.m4v;*.avi;*.webm\0All files\0*.*\0",
    )
}
pub fn browse_firmware() -> Option<PathBuf> {
    browse_filtered("HydroShift II OLED Curved firmware\0*.zip\0")
}
fn browse_filtered(filter: &str) -> Option<PathBuf> {
    let mut path = vec![0u16; 32768];
    let types = wide(filter);
    let mut data = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: crate::shell::window(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: types.as_ptr(),
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut data) } == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(
        &path[..path.iter().position(|x| *x == 0)?],
    )))
}
pub fn motion() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        );
    }
    enabled != 0
}

// Use the same Windows font mapper as the OLED renderer, including fonts
// installed for just this user. A family can appear under several charsets.
pub fn font_families() -> Vec<String> {
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe extern "system" fn collect(
        font: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        data: LPARAM,
    ) -> i32 {
        // EnumFontFamiliesExW calls synchronously while the vector is borrowed.
        let face = unsafe { &(*font).lfFaceName };
        let end = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        if end > 0 && face[0] != b'@' as u16 {
            unsafe { &mut *(data as *mut Vec<String>) }
                .push(String::from_utf16_lossy(&face[..end]));
        }
        1
    }
    let mut names = Vec::<String>::new();
    let query = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if !dc.is_null() {
            EnumFontFamiliesExW(
                dc,
                &query,
                Some(collect),
                (&mut names as *mut Vec<String>) as LPARAM,
                0,
            );
            DeleteDC(dc);
        }
    }
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}
pub fn system_tool(name: &str) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut path = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if n == 0 || n >= path.len() {
        return Err(io::Error::other("Windows system folder was not found."));
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&path[..n])).join(name))
}
fn run(exe: &str, args: &[&str]) -> io::Result<String> {
    let p = system_tool(exe)?;
    let o = Command::new(p)
        .creation_flags(0x08000000)
        .args(args)
        .output()?;
    if !o.status.success() {
        return Err(io::Error::other(
            "Windows denied this change. Run Silah as administrator.",
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}
// Per-user startup requires no elevation. Match this installation specifically:
// an old copy or a stale scheduled task must not turn on the switch.
const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
fn startup_command() -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let exe = std::env::current_exe()?;
    let command: Vec<_> = std::iter::once(b'"' as u16)
        .chain(exe.as_os_str().encode_wide())
        .chain(wide("\" --minimized"))
        .collect();
    if command.len() > 260 {
        return Err(io::Error::other(
            "Move Silah to a shorter path to enable startup.",
        ));
    }
    Ok(command)
}
pub fn startup_status() -> bool {
    let Ok(expected) = startup_command() else {
        return false;
    };
    let mut stored = [0u16; 260];
    let mut bytes = std::mem::size_of_val(&stored) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("Silah"),
            RRF_RT_REG_SZ,
            null_mut(),
            stored.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    result == ERROR_SUCCESS && stored.get(..bytes as usize / 2) == Some(expected.as_slice())
}
pub fn startup(on: bool) -> io::Result<()> {
    let result = if on {
        let command = startup_command()?;
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                w!("Silah"),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        }
    } else if startup_status() {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Silah")) }
    } else {
        return Ok(());
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}
pub fn lconnect(disable: bool) -> io::Result<()> {
    let mut names = vec![];
    // Restrict changes to the L-Connect service family, never arbitrary user input.
    unsafe {
        let mut key = null_mut();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Services"),
            0,
            KEY_READ,
            &mut key,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        for i in 0..10000 {
            let mut name = [0; 256];
            let mut n = 256;
            if RegEnumKeyExW(
                key,
                i,
                name.as_mut_ptr(),
                &mut n,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            ) != 0
            {
                break;
            }
            let name = String::from_utf16_lossy(&name[..n as usize]);
            if name.to_ascii_lowercase().starts_with("lconnectservice") {
                names.push(name)
            }
        }
        RegCloseKey(key);
    }
    if names.is_empty() {
        return Err(io::Error::other("No L-Connect service found"));
    }
    names.sort_by_key(|n| !n.contains("Watcher"));
    for name in names {
        run(
            "sc.exe",
            &[
                "config",
                &name,
                "start=",
                if disable { "disabled" } else { "auto" },
            ],
        )?;
        if disable && run("sc.exe", &["query", &name])?.contains("RUNNING") {
            run("sc.exe", &["stop", &name])?;
        }
    }
    Ok(())
}
