//! Both the editor and the parked controller receive shell callbacks through
//! their window procedure. GetMessage alone misses synchronously sent events.
use super::{EXIT, OPEN};
use std::{io, mem::size_of, ptr::null, sync::atomic::Ordering};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    w,
};

const ID: u32 = 42;
const CALLBACK: u32 = WM_APP + 143;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const SHOW: i32 = 1;
const QUIT: i32 = 2;

pub struct Tray(HWND);

impl Tray {
    pub fn install(hwnd: HWND) -> Option<Self> {
        // Both HWNDs are created, subclassed and destroyed on their owning thread.
        unsafe {
            let restart = RegisterWindowMessageW(w!("TaskbarCreated"));
            if SetWindowSubclass(hwnd, Some(callback), ID as usize, restart as usize) == 0 {
                return None;
            }
            if !register(hwnd) {
                RemoveWindowSubclass(hwnd, Some(callback), ID as usize);
                return None;
            }
        }
        Some(Self(hwnd))
    }
}
fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    }
}
fn register(hwnd: HWND) -> bool {
    let mut n = icon(hwnd);
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    n.uCallbackMessage = CALLBACK;
    let tip = concat!("Silah ", env!("CARGO_PKG_VERSION"), " · HydroShift control");
    for (ch, value) in n.szTip.iter_mut().zip(tip.encode_utf16()) {
        *ch = value;
    }
    // LoadIcon returns a shared resource owned by this module.
    unsafe {
        n.hIcon = LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1));
        if n.hIcon.is_null() || Shell_NotifyIconW(NIM_ADD, &n) == 0 {
            eprintln!(
                "Windows notification area unavailable: {}",
                io::Error::last_os_error()
            );
            return false;
        }
        n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // On older shells the icon still works with unpacked legacy events.
        Shell_NotifyIconW(NIM_SETVERSION, &n);
    }
    true
}
fn detach(hwnd: HWND) {
    unsafe {
        if RemoveWindowSubclass(hwnd, Some(callback), ID as usize) != 0 {
            Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        detach(self.0);
    }
}

#[derive(PartialEq, Debug)]
enum Event {
    Open,
    Menu,
}
fn decode(wp: WPARAM, lp: LPARAM) -> Option<Event> {
    let id = lp as u32 >> 16;
    let modern = id != 0;
    if (modern && id != ID) || (!modern && wp != ID as usize) {
        return None;
    }
    // Version 4 reports the semantic action as well as raw button events.
    // Acting on both can immediately reopen a dismissed menu.
    match lp as u16 as u32 {
        NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK => Some(Event::Open),
        WM_LBUTTONUP if !modern => Some(Event::Open),
        WM_RBUTTONUP if !modern => Some(Event::Menu),
        WM_CONTEXTMENU => Some(Event::Menu),
        _ => None,
    }
}
// WM_CONTEXTMENU does not guarantee coordinates in the shell callback.
fn anchor(hwnd: HWND) -> POINT {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    };
    let mut rect = RECT::default();
    let mut pt = POINT::default();
    unsafe {
        if Shell_NotifyIconGetRect(&id, &mut rect) == 0
            && rect.right > rect.left
            && rect.bottom > rect.top
        {
            // This works for keyboard activation and negative monitor coordinates.
            pt.x = rect.left + (rect.right - rect.left) / 2;
            pt.y = rect.top + (rect.bottom - rect.top) / 2;
        } else if GetCursorPos(&mut pt) == 0 {
            let pos = GetMessagePos();
            pt = POINT {
                x: pos as i16 as i32,
                y: (pos >> 16) as i16 as i32,
            };
        }
    }
    pt
}
fn menu(hwnd: HWND) -> i32 {
    let pt = anchor(hwnd);
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        AppendMenuW(menu, MF_STRING, SHOW as usize, w!("Open Silah"));
        AppendMenuW(menu, MF_STRING, QUIT as usize, w!("Exit Silah"));
        SetForegroundWindow(hwnd);
        let action = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        // Let Explorer release menu focus before the next right click.
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if action == 0 {
            Shell_NotifyIconW(NIM_SETFOCUS, &icon(hwnd));
        }
        action
    }
}
unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    restart: usize,
) -> LRESULT {
    unsafe {
        if msg == CALLBACK {
            let action = match decode(wp, lp) {
                Some(Event::Open) => SHOW,
                Some(Event::Menu) => menu(hwnd),
                None => return 0,
            };
            match action {
                SHOW if IsWindowVisible(hwnd) == 0 => {
                    PostMessageW(hwnd, OPEN, 0, 0);
                }
                SHOW => {
                    if IsIconic(hwnd) != 0 {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    super::focus_visible_panel(hwnd);
                }
                QUIT => {
                    EXIT.store(true, Ordering::Release);
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                _ => {}
            }
            return 0;
        }
        if msg == WM_NCDESTROY {
            detach(hwnd);
        } else if restart != 0 && msg as usize == restart {
            register(hwnd);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packed(event: u32) -> LPARAM {
        ((ID << 16) | event) as LPARAM
    }
    #[test]
    fn tray_menu_supports_both_protocols_without_relying_on_mouse_position() {
        let pos = ((-40i16 as u16 as usize) << 16) | (-1700i16 as u16 as usize);
        assert_eq!(decode(pos, packed(WM_CONTEXTMENU)), Some(Event::Menu));
        assert_eq!(
            decode(usize::MAX, packed(WM_CONTEXTMENU)),
            Some(Event::Menu)
        );
        assert_eq!(
            decode(ID as usize, WM_RBUTTONUP as LPARAM),
            Some(Event::Menu)
        );
        assert_eq!(
            decode(ID as usize, WM_CONTEXTMENU as LPARAM),
            Some(Event::Menu)
        );
        assert_eq!(decode(pos, packed(WM_RBUTTONUP)), None);
        assert_eq!(decode(pos, packed(WM_RBUTTONDOWN)), None);
    }
    #[test]
    #[ignore = "opens native menus on an isolated Windows test desktop"]
    fn menu_reopens_with_visible_and_parked_owners() {
        use std::{cell::Cell, ptr::null_mut};
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        thread_local! { static POPUP: Cell<bool> = const {Cell::new(false)}; }
        // Observe the native menu loop, then dismiss it on the same thread.
        // No Explorer icon, global input, hardware or app profile is involved.
        unsafe extern "system" fn inspect(hwnd: HWND, _: u32, timer: usize, _: u32) {
            unsafe {
                KillTimer(hwnd, timer);
                let mut info = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                POPUP.set(
                    GetGUIThreadInfo(GetCurrentThreadId(), &mut info) != 0
                        && info.hwndMenuOwner == hwnd
                        && info.flags & GUI_POPUPMENUMODE != 0,
                );
                EndMenu();
            }
        }
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Silah menu test"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!hwnd.is_null());
            assert_ne!(SetWindowSubclass(hwnd, Some(callback), ID as usize, 0), 0);
            assert!(!super::super::focus_visible_panel(hwnd));
            assert!(!super::super::panel_active(hwnd));
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SendMessageW(hwnd, CALLBACK, 0, packed(WM_LBUTTONDBLCLK));
            assert!(super::super::panel_active(hwnd));
            // On tray restore, the Windows UI thread can have focus several
            // frames before egui receives its focus event.
            let ctx = eframe::egui::Context::default();
            let frame = |time, moving| {
                let mut elapsed = 0.;
                let mut out = ctx.run_ui(
                    eframe::egui::RawInput {
                        time: Some(time),
                        focused: false,
                        ..Default::default()
                    },
                    |ui| {
                        assert!(!ui.input(|i| i.focused));
                        crate::glass::advance(ui, hwnd);
                        assert_eq!(crate::glass::animating(ui), moving);
                        elapsed = crate::glass::elapsed(ui);
                    },
                );
                out.textures_delta.clear();
                elapsed
            };
            let start = frame(0., true);
            let advanced = frame(0.016, true);
            assert!(advanced > start);
            assert_eq!(
                windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
                hwnd
            );
            ShowWindow(hwnd, SW_MINIMIZE);
            assert!(!super::super::panel_active(hwnd));
            assert_eq!(frame(1., false), advanced);
            SendMessageW(hwnd, CALLBACK, 0, packed(NIN_SELECT));
            assert_eq!(IsIconic(hwnd), 0);
            assert!(super::super::panel_active(hwnd));
            assert_eq!(frame(2., true), advanced);
            assert!(frame(2.016, true) > advanced);
            assert_eq!(
                windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
                hwnd
            );
            for visible in [true, false] {
                ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
                for _ in 0..2 {
                    POPUP.set(false);
                    assert_ne!(SetTimer(hwnd, 1, 80, Some(inspect)), 0);
                    SendMessageW(hwnd, CALLBACK, 60 | (60 << 16), packed(WM_CONTEXTMENU));
                    assert!(POPUP.get(), "No native menu with visible={visible}");
                }
            }
            SendMessageW(hwnd, CALLBACK, 0, packed(NIN_KEYSELECT));
            assert_ne!(
                PeekMessageW(&mut MSG::default(), hwnd, OPEN, OPEN, PM_REMOVE),
                0
            );
            RemoveWindowSubclass(hwnd, Some(callback), ID as usize);
            DestroyWindow(hwnd);
        }
    }

    #[test]
    fn tray_activation_and_keyboard_ignore_unrelated_icons() {
        assert_eq!(
            decode(ID as usize, WM_LBUTTONUP as LPARAM),
            Some(Event::Open)
        );
        assert_eq!(decode(0, packed(NIN_SELECT)), Some(Event::Open));
        assert_eq!(decode(0, packed(WM_LBUTTONDBLCLK)), Some(Event::Open));
        assert_eq!(
            decode(ID as usize, WM_LBUTTONDBLCLK as LPARAM),
            Some(Event::Open)
        );
        assert_eq!(decode(0, packed(NIN_KEYSELECT)), Some(Event::Open));
        assert_eq!(decode(0, packed(WM_LBUTTONUP)), None);
        assert_eq!(decode(99, WM_RBUTTONUP as LPARAM), None);
        assert_eq!(decode(0, packed(WM_CONTEXTMENU) + (1 << 16)), None);
    }
}
