pub mod pointer;
use std::{cell::Cell, ffi::c_void, mem::size_of, ptr::null};

use eframe::egui;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmDefWindowProc,
            DwmSetWindowAttribute,
        },
        Gdi::{InvalidateRect, ScreenToClient},
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
            TrackMouseEvent,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_STYLE, GetClientRect, GetWindowLongW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
            HTCAPTION, HTCLIENT, HTLEFT, HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
            IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IsZoomed, LoadCursorW,
            PostMessageW, SC_MAXIMIZE, SC_RESTORE, SetCursor, WM_CANCELMODE, WM_CAPTURECHANGED,
            WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
            WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SETCURSOR,
            WM_SIZE, WM_SYSCOMMAND, WS_MAXIMIZEBOX, WS_SIZEBOX,
        },
    },
};
use winit::{
    platform::windows::WindowExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};

const SUBCLASS_ID: usize = 0;
const BORDER: f32 = 10.0;

const CORNER: f32 = 18.0;

#[derive(Clone, Copy)]
struct CaptionState {
    hwnd: HWND,
    modal_open: bool,
    zoom: f32,
    hovered: bool,
    pressed: bool,
}

impl CaptionState {
    const INITIAL: Self = Self {
        hwnd: std::ptr::null_mut(),
        modal_open: false,
        zoom: 1.0,
        hovered: false,
        pressed: false,
    };
}

thread_local! {
    static CAPTION: Cell<CaptionState> = const { Cell::new(CaptionState::INITIAL) };
}

pub fn attach(cc: &eframe::CreationContext<'_>) -> Result<(), String> {
    let window = cc.winit_window().ok_or("Missing Silah window")?;
    // winit's frameless shadow shifts the client area down one physical pixel.
    // Let the transparent surface own the entire outline, including the last row.
    window.set_undecorated_shadow(false);
    let handle = window.window_handle().map_err(|error| error.to_string())?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err("Silah’s native caption requires a Win32 window".into());
    };
    let hwnd = handle.hwnd.get() as *mut c_void;
    for (attribute, value) in [
        (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32),
        (DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE as u32),
        (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
    ] {
        // A second DWM curve shows through the wider alpha cutouts on light desktops.
        // Older Windows versions can ignore these hints and use the same app-drawn edge.
        unsafe {
            DwmSetWindowAttribute(hwnd, attribute as u32, (&value as *const u32).cast(), 4);
        }
    }
    // eframe creates the application on the thread that owns this HWND.
    if unsafe { SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID, 0) } == 0 {
        return Err("Windows could not install the Silah window subclass".into());
    }
    CAPTION.set(CaptionState {
        hwnd,
        ..CaptionState::INITIAL
    });
    Ok(())
}

/// Logical window pixels, independent of the UI zoom.
pub fn window() -> HWND {
    CAPTION.get().hwnd
}

pub fn corner_radius(ctx: &egui::Context) -> f32 {
    let hwnd = CAPTION.get().hwnd;
    let flush = ctx
        .input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true));
    if flush || (!hwnd.is_null() && unsafe { IsZoomed(hwnd) != 0 || arranged(hwnd) }) {
        0.
    } else {
        CORNER / ctx.zoom_factor()
    }
}

// Resolve the snap query at runtime so older Windows versions can still launch.
unsafe fn arranged(hwnd: HWND) -> bool {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type Query = unsafe extern "system" fn(HWND) -> i32;
    static QUERY: OnceLock<Option<Query>> = OnceLock::new();
    let query = QUERY.get_or_init(|| unsafe {
        let module = GetModuleHandleW(windows_sys::w!("user32.dll"));
        GetProcAddress(module, c"IsWindowArranged".as_ptr().cast())
            .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(f))
    });
    query.is_some_and(|f| unsafe { f(hwnd) != 0 })
}

/// Keep hit testing aligned with egui's current zoom and modal input.
pub fn set_caption_state(modal_open: bool, zoom: f32) {
    CAPTION.with(|cell| {
        let mut state = cell.get();
        if state.hwnd.is_null() {
            return;
        }
        state.modal_open = modal_open;
        if zoom.is_finite() && zoom > 0.0 {
            state.zoom = zoom;
        }
        if modal_open {
            state.hovered = false;
            let release = state.pressed;
            state.pressed = false;
            cell.set(state);
            if release {
                release_capture(state.hwnd);
            }
        } else {
            cell.set(state);
        }
    });
}

/// Native pointer feedback for the custom-painted maximize/restore button.
pub fn maximize_feedback() -> (bool, bool) {
    let state = CAPTION.get();
    (state.hovered, state.hovered && state.pressed)
}

#[derive(Clone, Copy)]
struct WindowMetrics {
    width: i32,
    height: i32,
    dpi: u32,
    zoom: f32,
    maximized: bool,
    resizable: bool,
    maximizable: bool,
    modal_open: bool,
}

fn client_hit(point: POINT, window: WindowMetrics) -> Option<u32> {
    if !(0..window.width).contains(&point.x) || !(0..window.height).contains(&point.y) {
        return None;
    }

    let scale = if window.dpi == 0 {
        1.0
    } else {
        window.dpi as f32 / 96.0
    };
    let left = point.x as f32 / scale;
    let right = (window.width - point.x) as f32 / scale;
    let top = point.y as f32 / scale;
    let bottom = (window.height - point.y) as f32 / scale;

    if window.resizable && !window.maximized {
        let corner = [
            (left < CORNER && top < CORNER, HTTOPLEFT),
            (right <= CORNER && top < CORNER, HTTOPRIGHT),
            (left < CORNER && bottom <= CORNER, HTBOTTOMLEFT),
            (right <= CORNER && bottom <= CORNER, HTBOTTOMRIGHT),
        ];
        let border = [
            (left < BORDER, HTLEFT),
            (right <= BORDER, HTRIGHT),
            (top < BORDER, HTTOP),
            (bottom <= BORDER, HTBOTTOM),
        ];
        if let Some((_, hit)) = corner.into_iter().chain(border).find(|(inside, _)| *inside) {
            return Some(hit);
        }
    }

    let x = left / window.zoom;
    let y = top / window.zoom;
    let from_right = right / window.zoom;

    if window.modal_open || !(6.0..68.0).contains(&y) || x < 8.0 || from_right < 8.0 {
        return Some(HTCLIENT);
    }

    // Keep the nav capsule and settings control clickable at every zoom.
    if (17.0..57.0).contains(&y) && from_right > 13.0 && from_right <= 139.0 {
        let maximize = from_right > 55.0 && from_right <= 97.0 && window.maximizable;
        return Some(if maximize { HTMAXBUTTON } else { HTCLIENT });
    }
    if (11.0..63.0).contains(&y)
        && ((x - from_right).abs() <= 518. || (149.0..=197.0).contains(&from_right))
    {
        return Some(HTCLIENT);
    }
    Some(HTCAPTION)
}

fn point_from_lparam(lparam: LPARAM) -> POINT {
    // Screen coordinates can be negative on monitors left of or above the primary.
    POINT {
        x: (lparam as i16) as i32,
        y: ((lparam >> 16) as i16) as i32,
    }
}

fn native_hit(hwnd: HWND, lparam: LPARAM, screen_coordinates: bool) -> Option<u32> {
    let mut point = point_from_lparam(lparam);
    let mut rect = RECT::default();
    let state = CAPTION.get();
    unsafe {
        if (screen_coordinates && ScreenToClient(hwnd, &mut point) == 0)
            || GetClientRect(hwnd, &mut rect) == 0
        {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        client_hit(
            point,
            WindowMetrics {
                width: rect.right,
                height: rect.bottom,
                dpi: GetDpiForWindow(hwnd),
                zoom: state.zoom,
                maximized: IsZoomed(hwnd) != 0,
                resizable: style & WS_SIZEBOX != 0,
                maximizable: style & WS_MAXIMIZEBOX != 0,
                modal_open: state.modal_open,
            },
        )
    }
}

fn release_capture(hwnd: HWND) {
    unsafe {
        if GetCapture() == hwnd {
            ReleaseCapture();
        }
    }
}

fn feedback(hwnd: HWND, hovered: bool, pressed: bool) {
    CAPTION.with(|cell| {
        let mut state = cell.get();
        if state.hwnd == hwnd && (state.hovered != hovered || state.pressed != pressed) {
            state.hovered = hovered;
            state.pressed = pressed;
            cell.set(state);
            // Request an asynchronous WM_PAINT through winit without entering egui
            // from the subclass callback.
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
    });
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let state = CAPTION.get();
    if !state.pressed && pointer::handle(hwnd, msg, wparam, lparam) {
        return 0;
    }
    // Some Win32 calls below can reenter the subclass. No thread-local state is held borrowed.
    unsafe {
        match msg {
            WM_NCHITTEST => {
                if let Some(hit) = native_hit(hwnd, lparam, true) {
                    return hit as LRESULT;
                }
            }
            WM_SETCURSOR if wparam as HWND == hwnd => {
                let cursor = match lparam as u16 as u32 {
                    HTLEFT | HTRIGHT => IDC_SIZEWE,
                    HTTOP | HTBOTTOM => IDC_SIZENS,
                    HTTOPLEFT | HTBOTTOMRIGHT => IDC_SIZENWSE,
                    HTTOPRIGHT | HTBOTTOMLEFT => IDC_SIZENESW,
                    _ => null(),
                };
                if !cursor.is_null() {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), cursor));
                    return 1;
                }
            }
            WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
                let hovered = msg == WM_NCMOUSEMOVE && wparam == HTMAXBUTTON as usize;
                if hovered && !state.hovered {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
                feedback(hwnd, hovered, state.pressed);
                // Let the system observe non-client hover for its Snap Layouts flyout.
                let mut result = 0;
                if DwmDefWindowProc(hwnd, msg, wparam, lparam, &mut result) != 0 {
                    return result;
                }
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK
                if wparam == HTMAXBUTTON as usize
                    && native_hit(hwnd, lparam, true) == Some(HTMAXBUTTON) =>
            {
                SetCapture(hwnd);
                feedback(hwnd, true, GetCapture() == hwnd);
                return 0;
            }
            WM_MOUSEMOVE if state.pressed => {
                feedback(
                    hwnd,
                    native_hit(hwnd, lparam, false) == Some(HTMAXBUTTON),
                    true,
                );
                return 0;
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP if state.pressed => {
                let activate = native_hit(hwnd, lparam, msg == WM_NCLBUTTONUP) == Some(HTMAXBUTTON);
                feedback(hwnd, activate, false);
                release_capture(hwnd);
                if activate {
                    let command = if IsZoomed(hwnd) != 0 {
                        SC_RESTORE
                    } else {
                        SC_MAXIMIZE
                    };
                    PostMessageW(hwnd, WM_SYSCOMMAND, command as usize, 0);
                }
                return 0;
            }
            WM_CANCELMODE if state.pressed => {
                feedback(hwnd, false, false);
                release_capture(hwnd);
            }
            WM_CAPTURECHANGED if state.pressed => feedback(hwnd, false, false),
            WM_SIZE if state.hovered && !state.pressed => feedback(hwnd, false, false),
            WM_NCDESTROY => {
                if state.hwnd == hwnd {
                    CAPTION.set(CaptionState::INITIAL);
                }
                RemoveWindowSubclass(hwnd, Some(window_proc), id);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: WindowMetrics = WindowMetrics {
        width: 1000,
        height: 680,
        dpi: 96,
        zoom: 1.0,
        maximized: false,
        resizable: true,
        maximizable: true,
        modal_open: false,
    };

    fn assert_hits(window: WindowMetrics, cases: &[((i32, i32), u32)]) {
        for &((x, y), expected) in cases {
            assert_eq!(
                client_hit(POINT { x, y }, window),
                Some(expected),
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn restored_edges_and_corners_take_precedence() {
        assert_hits(
            DEFAULT,
            &[
                ((8, 340), HTLEFT),
                ((992, 340), HTRIGHT),
                ((500, 8), HTTOP),
                ((500, 672), HTBOTTOM),
                ((8, 8), HTTOPLEFT),
                ((992, 8), HTTOPRIGHT),
                ((8, 672), HTBOTTOMLEFT),
                ((992, 672), HTBOTTOMRIGHT),
                ((17, 17), HTTOPLEFT),
                ((983, 663), HTBOTTOMRIGHT),
                ((19, 19), HTCAPTION),
                ((981, 661), HTCLIENT),
                ((10, 340), HTCLIENT),
                ((989, 340), HTCLIENT),
            ],
        );
    }

    #[test]
    fn maximized_and_nonresizable_windows_keep_client_edges() {
        let cases = [
            ((1, 340), HTCLIENT),
            ((999, 340), HTCLIENT),
            ((500, 1), HTCLIENT),
            ((500, 679), HTCLIENT),
            ((1, 1), HTCLIENT),
            ((999, 1), HTCLIENT),
            ((1, 679), HTCLIENT),
            ((999, 679), HTCLIENT),
            ((200, 35), HTCAPTION),
            ((925, 35), HTMAXBUTTON),
        ];
        assert_hits(
            WindowMetrics {
                maximized: true,
                ..DEFAULT
            },
            &cases,
        );
        assert_hits(
            WindowMetrics {
                resizable: false,
                ..DEFAULT
            },
            &cases,
        );
    }

    #[test]
    fn scaled_border_and_caption_follow_window_dpi() {
        assert_hits(
            WindowMetrics {
                width: 1500,
                height: 1020,
                dpi: 144,
                ..DEFAULT
            },
            &[
                ((12, 510), HTLEFT),
                ((15, 510), HTCLIENT),
                ((1485, 510), HTRIGHT),
                ((1484, 510), HTCLIENT),
                ((750, 12), HTTOP),
                ((750, 1008), HTBOTTOM),
                ((25, 25), HTTOPLEFT),
                ((1475, 25), HTTOPRIGHT),
                ((25, 995), HTBOTTOMLEFT),
                ((1475, 995), HTBOTTOMRIGHT),
                ((1387, 53), HTMAXBUTTON),
            ],
        );
        assert_hits(
            WindowMetrics {
                width: 1250,
                height: 850,
                dpi: 120,
                ..DEFAULT
            },
            &[
                ((12, 425), HTLEFT),
                ((13, 425), HTCLIENT),
                ((1240, 840), HTBOTTOMRIGHT),
                ((1157, 46), HTMAXBUTTON),
            ],
        );
        assert_hits(
            WindowMetrics {
                width: 1250,
                height: 850,
                zoom: 1.25,
                ..DEFAULT
            },
            &[((12, 425), HTCLIENT), ((1157, 46), HTMAXBUTTON)],
        );
    }

    #[test]
    fn interactive_header_items_and_open_modals_remain_client_areas() {
        assert_hits(
            DEFAULT,
            &[
                ((70, 37), HTCAPTION),
                ((250, 37), HTCLIENT),
                ((303, 37), HTCLIENT),
                ((304, 37), HTCLIENT),
                ((377, 37), HTCLIENT),
                ((497, 37), HTCLIENT),
                ((617, 37), HTCLIENT),
                ((695, 37), HTCLIENT),
                ((696, 37), HTCLIENT),
                ((800, 37), HTCAPTION),
                ((822, 37), HTCLIENT),
                ((880, 37), HTCLIENT),
                ((922, 37), HTMAXBUTTON),
                ((966, 37), HTCLIENT),
            ],
        );
        assert_hits(
            WindowMetrics {
                modal_open: true,
                ..DEFAULT
            },
            &[
                ((70, 37), HTCLIENT),
                ((922, 37), HTCLIENT),
                ((992, 672), HTBOTTOMRIGHT),
            ],
        );
        assert_hits(
            WindowMetrics {
                maximizable: false,
                ..DEFAULT
            },
            &[((922, 37), HTCLIENT)],
        );
    }

    #[test]
    fn signed_screen_coordinates_and_outside_client_points_are_preserved() {
        let packed = (i32::from(-280_i16 as u16) << 16) | i32::from(-1920_i16 as u16);
        let point = point_from_lparam(packed as LPARAM);
        assert_eq!((point.x, point.y), (-1920, -280));
        for (x, y) in [(-1, 0), (0, -1), (1000, 0), (0, 680)] {
            assert_eq!(client_hit(POINT { x, y }, DEFAULT), None);
        }
    }
}
