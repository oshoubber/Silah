//! All panes sample the same continuous light field in screen coordinates.
//! One velocity field is shared by the entire window, including all glass surfaces.
mod lagoon;
mod picture;
use eframe::{
    egui::*,
    egui_glow::CallbackFn,
    glow::{self, HasContext},
};
pub use picture::paint_media;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Glass {
    picture: Option<picture::Filter>,
    program: glow::Program,
    vao: glow::VertexArray,
    sim: lagoon::Simulation,
    last_time: AtomicU32,
    window: Option<glow::UniformLocation>,
    pane: Option<glow::UniformLocation>,
    style: Option<glow::UniformLocation>,
}
const VERTEX: &str = r#"#version 330 core
void main() {
    vec2 xy=vec2(gl_VertexID==1 ? 3.0 : -1.0, gl_VertexID==2 ? 3.0 : -1.0);
    gl_Position=vec4(xy,0.,1.);
}"#;
fn link(gl: &glow::Context, fragment: &str) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        for (kind, src) in [
            (glow::VERTEX_SHADER, VERTEX),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let s = gl
                .create_shader(kind)
                .inspect_err(|_| gl.delete_program(program))?;
            gl.shader_source(s, src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                let err = gl.get_shader_info_log(s);
                gl.delete_shader(s);
                gl.delete_program(program);
                return Err(err);
            }
            gl.attach_shader(program, s);
            gl.delete_shader(s);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let err = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(err);
        }

        Ok(program)
    }
}
impl Glass {
    pub fn install(ctx: &Context, gl: &glow::Context) -> Result<Arc<Self>, String> {
        // The context is current on eframe's render thread during construction and teardown.
        unsafe {
            let program = link(gl, include_str!("glass.glsl"))?;
            let sim = lagoon::Simulation::create(gl).inspect_err(|_| gl.delete_program(program))?;
            let vao = gl.create_vertex_array().inspect_err(|_| {
                sim.destroy(gl);
                gl.delete_program(program)
            })?;
            let get = |n| gl.get_uniform_location(program, n);
            let g = Arc::new(Self {
                picture: picture::Filter::new(gl)
                    .map_err(|e| eprintln!("Picture preview unavailable: {e}"))
                    .ok(),
                program,
                vao,
                sim,
                last_time: AtomicU32::new(f32::NAN.to_bits()),
                window: get("windowSize"),
                pane: get("pane"),
                style: get("style"),
            });

            ctx.data_mut(|d| d.insert_temp(Id::unique("glass"), g.clone()));
            Ok(g)
        }
    }
    pub fn destroy(&self, gl: &glow::Context) {
        unsafe {
            self.sim.destroy(gl);
            if let Some(filter) = &self.picture {
                gl.delete_program(filter.program);
            }
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program)
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Clock {
    previous: Option<f64>,
    elapsed: f64,
    interval: Option<f64>,
}
impl Clock {
    fn tick(&mut self, now: f64, visible: bool) -> bool {
        if !visible {
            self.previous = None;
            self.interval = None;
            return false;
        }
        if let Some(prev) = self.previous.replace(now) {
            // Smooth small CPU scheduling variations without rounding to a
            // particular monitor rate or replaying time spent suspended.
            let dt = (now - prev).clamp(0., 0.05);
            if dt > 0. {
                let interval = self.interval.map_or(dt, |last| last + 0.25 * (dt - last));
                self.interval = Some(interval);
                self.elapsed += interval;
            }
        }
        true
    }
}
pub fn advance(ui: &Ui, hwnd: windows_sys::Win32::Foundation::HWND) {
    let (now, focused, minimized) = ui.input(|i| (i.time, i.focused, i.viewport().minimized));
    let enabled = ui.style().animation_time > 0.
        && ((focused && minimized != Some(true)) || crate::platform::panel_active(hwnd));
    let animate = ui.data_mut(|d| {
        d.get_temp_mut_or_default::<Clock>(Id::unique("lagoon-clock"))
            .tick(now, enabled)
    });
    if animate {
        // One redraw per swap. The display clock, never the simulation
        // frequency, sets the cadence of the animated window.
        ui.ctx().request_repaint();
    }
}
pub fn animating(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<Clock>(Id::unique("lagoon-clock")))
        .is_some_and(|c| c.previous.is_some())
}
pub fn elapsed(ui: &Ui) -> f64 {
    ui.data(|d| d.get_temp::<Clock>(Id::unique("lagoon-clock")))
        .unwrap_or_default()
        .elapsed
}
pub fn time(ui: &Ui) -> f32 {
    elapsed(ui) as f32
}
pub fn pane(ui: &Ui, r: Rect, radius: f32, depth: f32) {
    paint_pane(ui, r, radius, depth, None);
}

// Repaint only the two narrow strips with the panel's own glass. The
// underlying animation stays aligned and the scrollbar stays fully visible.
pub fn scroll_edges(ui: &Ui, panel: Rect, scroll: &scroll_area::ScrollAreaOutput<()>) {
    let view = scroll.inner_rect;
    let overflow = (scroll.content_size.y - view.height()).max(0.);
    let offset = scroll.state.clamped_offset().y.clamp(0., overflow);
    for (edge, direction, remaining) in [
        (view.top(), 1., offset),
        (view.bottom(), -1., overflow - offset),
    ] {
        if remaining <= 0.5 {
            continue;
        }
        let span = remaining.min(24.).min(view.height() * 0.33);
        let other = edge + direction * span;
        let strip = Rect::from_two_pos(pos2(view.left(), edge), pos2(view.right(), other));
        paint_pane(ui, panel, 18., 0.69, Some((strip, edge, direction * span)));
    }
}

fn paint_pane(ui: &Ui, r: Rect, radius: f32, depth: f32, fade: Option<(Rect, f32, f32)>) {
    if !ui.is_rect_visible(r) {
        return;
    }
    let (p, edge, span) = if let Some((strip, edge, span)) = fade {
        (
            ui.painter().with_clip_rect(strip.intersect(ui.clip_rect())),
            edge,
            span,
        )
    } else {
        (ui.painter().clone(), 0., 0.)
    };
    let Some(g) = ui.data(|d| d.get_temp::<Arc<Glass>>(Id::unique("glass"))) else {
        if let Some((strip, _, _)) = fade {
            let mut mesh = Mesh::default();
            for (y, color) in [
                (edge, crate::theme::CARD),
                (edge + span, Color32::TRANSPARENT),
            ] {
                mesh.colored_vertex(pos2(strip.left(), y), color);
                mesh.colored_vertex(pos2(strip.right(), y), color);
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            p.add(mesh);
            return;
        }
        p.rect_filled(
            r,
            radius,
            if depth < 0. {
                crate::theme::BG
            } else {
                crate::theme::CARD
            },
        );
        if depth >= 0. {
            p.rect_stroke(r, radius, (1., crate::theme::LINE), StrokeKind::Inside);
        }
        return;
    };
    let seconds = lagoon::phase(elapsed(ui));
    let opacity = ui.opacity();
    p.add(PaintCallback {
        rect: r,
        callback: Arc::new(CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let px = info.pixels_per_point;
            let [w, h] = info.screen_size_px.map(|n| n as f32);
            let v = info.viewport_in_pixels();
            // egui_glow restores the program, blend and vertex bindings after the callback.
            unsafe {
                gl.bind_vertex_array(Some(g.vao));
                if depth < 0.
                    && g.last_time.swap(seconds.to_bits(), Ordering::Relaxed) != seconds.to_bits()
                {
                    g.sim.advance(gl, seconds);
                }
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(g.sim.texture()));
                gl.use_program(Some(g.program));
                gl.uniform_4_f32(g.window.as_ref(), w, h, px, edge);
                gl.uniform_4_f32(
                    g.pane.as_ref(),
                    v.left_px as f32,
                    v.from_bottom_px as f32,
                    v.width_px as f32,
                    v.height_px as f32,
                );
                gl.uniform_4_f32(g.style.as_ref(), radius, depth, opacity, span);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        })),
    });
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    #[test]
    fn fades_only_cover_edges_with_hidden_rows() {
        for (height, offset, top, bottom) in [
            (80., 0., false, false),
            (400., 0., false, true),
            (400., 100., true, true),
            (400., 300., true, false),
        ] {
            let ctx = Context::default();
            let mut edges = Vec::new();
            for _ in 0..3 {
                let mut out = ctx.run_ui(RawInput::default(), |ui| {
                    let rect = Rect::from_min_size(pos2(20., 20.), vec2(200., 100.));
                    let mut list = crate::theme::split(ui, rect, "list");
                    let scroll = ScrollArea::vertical()
                        .vertical_scroll_offset(offset)
                        .auto_shrink([false, false])
                        .show(&mut list, |ui| {
                            ui.allocate_space(vec2(80., height));
                        });
                    scroll_edges(&list, rect.expand(14.), &scroll);
                });
                out.textures_delta.clear();
                edges = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Mesh(m)
                            if m.vertices.len() == 4
                                && m.vertices[0].color == crate::theme::CARD =>
                        {
                            assert_eq!(m.vertices[2].color, Color32::TRANSPARENT);
                            Some(m.vertices[0].pos.y)
                        }
                        _ => None,
                    })
                    .collect();
            }
            assert_eq!(edges.contains(&20.), top);
            assert_eq!(edges.contains(&120.), bottom);
        }
    }
    #[test]
    fn foreground_flow_never_times_out_and_skips_time_in_tray() {
        for hz in [60, 120, 144, 165, 240, 360] {
            let mut clock = Clock::default();
            let dt = 1. / hz as f64;
            assert!(clock.tick(0., true));
            for i in 1..=60 * hz {
                let before = clock.elapsed;
                assert!(clock.tick(i as f64 * dt, true));
                assert!((clock.elapsed - before - dt).abs() < 1e-9);
            }
            let paused = clock.elapsed;
            assert!(!clock.tick(61., false));
            assert!(clock.tick(120., true));
            assert_eq!(paused, clock.elapsed);
            assert!(clock.tick(120. + dt, true));
            assert!((clock.elapsed - paused - dt).abs() < 1e-9);
        }
    }

    #[test]
    fn jitter_is_smoothed_without_accumulating_drift() {
        let mut clock = Clock::default();
        let dt = 1. / 240.;
        clock.tick(0., true);
        for i in 1..=2400 {
            let before = clock.elapsed;
            let delay = if i % 2 == 0 { 0.001 } else { 0. };
            clock.tick(i as f64 * dt + delay, true);
            assert!((clock.elapsed - before - dt).abs() < 0.0003);
        }
        assert!((clock.elapsed - 10.).abs() < 0.001);
    }
}
