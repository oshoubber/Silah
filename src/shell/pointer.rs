// Avoid redrawing for mouse motion that did not change a hover target. Compare
// every intersecting hit region, since child buttons can overlap scroll areas.
use eframe::egui::{self, Pos2, Rect};
use std::cell::RefCell;
use windows_sys::Win32::{
    Foundation::*,
    UI::{Shell::DefSubclassProc, WindowsAndMessaging::*},
};
#[derive(Default)]
struct Hits {
    regions: Vec<Rect>,
    radius_sq: f32,
    last: Option<Pos2>,
    enabled: bool,
}
thread_local! {static HITS:RefCell<Hits>=RefCell::new(Hits::default());}
impl Hits {
    fn moved(&mut self, pos: Pos2) -> bool {
        let same = self.enabled
            && self.last.is_some_and(|old| {
                self.regions.iter().all(|r| {
                    // egui can hover the nearest control just outside its rect.
                    // Deliver the exit from that margin too, even over empty glass.
                    r.contains(old) == r.contains(pos)
                        && (r.distance_sq_to_pos(old) <= self.radius_sq)
                            == (r.distance_sq_to_pos(pos) <= self.radius_sq)
                })
            });
        if !same {
            self.last = Some(pos);
        }
        !same
    }
}
pub fn update(ctx: &egui::Context) {
    let scale = ctx.pixels_per_point();
    let radius_sq = (ctx.global_style().interaction.interact_radius * scale).powi(2);
    let regions = ctx
        .interactive_rects_last_pass()
        .into_iter()
        .map(|r| r * scale)
        .collect();
    let enabled = !ctx.egui_is_using_pointer()
        && !ctx.input(|i| i.pointer.any_down())
        && !egui::Popup::is_any_open(ctx);
    HITS.with_borrow_mut(|state| {
        state.regions = regions;
        state.radius_sq = radius_sq;
        state.enabled = enabled;
    });
}
// A graph tooltip follows individual samples within one hit region.
pub fn track() {
    HITS.with_borrow_mut(|state| state.enabled = false);
}
pub fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    const CLIENT_LEAVE: u32 = 0x2a3;
    match msg {
        WM_MOUSEMOVE if wp == 0 => {
            let pt = super::point_from_lparam(lp);
            return !HITS
                .with_borrow_mut(|state| state.moved(egui::pos2(pt.x as f32, pt.y as f32)));
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK => {
            // winit stores the last *delivered* position. Sync it before starting a gesture.
            HITS.with_borrow_mut(|s| s.last = None);
            unsafe {
                DefSubclassProc(hwnd, WM_MOUSEMOVE, 0, lp);
            }
        }
        WM_MOUSEWHEEL => {
            // Mouse moves within the canvas may have been suppressed. Wheel coordinates
            // are in screen pixels, while winit expects WM_MOUSEMOVE in client pixels.
            HITS.with_borrow_mut(|s| s.last = None);
            let mut pt = super::point_from_lparam(lp);
            unsafe {
                if super::ScreenToClient(hwnd, &mut pt) != 0 {
                    let xy = pt.x as u16 as LPARAM | ((pt.y as u16 as LPARAM) << 16);
                    DefSubclassProc(hwnd, WM_MOUSEMOVE, wp & 0xffff, xy);
                }
            }
        }
        WM_MOUSEMOVE | WM_MOUSEHWHEEL | CLIENT_LEAVE | WM_SIZE | WM_DPICHANGED
        | WM_CAPTURECHANGED | WM_KILLFOCUS | WM_NCMOUSEMOVE => {
            HITS.with_borrow_mut(|s| s.last = None)
        }
        _ => {}
    }
    false
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_leave_across_slider_margin_reaches_egui() {
        for scale in [1., 1.25, 2.] {
            let point = |y| egui::pos2(40., y) * scale;
            let mut hits = Hits {
                enabled: true,
                regions: vec![
                    Rect::from_min_max(egui::pos2(10., 10.), egui::pos2(80., 38.)) * scale,
                ],
                radius_sq: (5.0f32 * scale).powi(2),
                last: Some(point(24.)),
            };
            assert!(hits.moved(point(39.)));
            assert!(!hits.moved(point(41.)));
            assert!(hits.moved(point(44.)));
            assert!(!hits.moved(point(75.)));
            assert!(hits.moved(point(42.)));
            assert!(hits.moved(point(36.)));
        }
    }
    #[test]
    fn rest_and_crossings() {
        let p = |x| egui::pos2(x, 10.);
        let mut h = Hits {
            regions: vec![
                Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(100., 40.)),
                Rect::from_min_max(egui::pos2(30., 0.), egui::pos2(90., 20.)),
            ],
            enabled: true,
            radius_sq: 25.,
            last: None,
        };
        assert!(h.moved(p(3.)));
        assert!(!h.moved(p(20.)));
        assert!(h.moved(p(35.)));
        assert!(!h.moved(p(70.)));
        assert!(h.moved(p(99.)));
        h.enabled = false;
        assert!(h.moved(p(98.)));
    }
}
