//! All panes sample the same continuous light field in screen coordinates.
//! One velocity field is shared by the entire window, including all glass surfaces.
mod lagoon;
use eframe::{
    egui::*,
    egui_glow::CallbackFn,
    glow::{self, HasContext},
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Glass {
    program: glow::Program,
    vao: glow::VertexArray,
    sim: lagoon::Simulation,
    last_tick: AtomicU64,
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
                program,
                vao,
                sim,
                last_tick: AtomicU64::new(0),
                window: get("windowSize"),
                pane: get("pane"),
                style: get("style"),
            });
            gl.use_program(Some(program));
            gl.uniform_1_i32(get("previous").as_ref(), 1);
            gl.use_program(None);
            ctx.data_mut(|d| d.insert_temp(Id::unique("glass"), g.clone()));
            Ok(g)
        }
    }
    pub fn destroy(&self, gl: &glow::Context) {
        unsafe {
            self.sim.destroy(gl);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program)
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Clock {
    previous: Option<f64>,
    elapsed: f64,
    last_action: Option<f64>,
}
impl Clock {
    const IDLE: f64 = 10.;

    fn tick(&mut self, now: f64, visible: bool, interaction: bool) -> bool {
        if !visible {
            self.last_action = None;
            self.previous = None;
            return false;
        }
        if interaction {
            self.last_action = Some(now);
        }
        let remaining = Self::IDLE - (now - *self.last_action.get_or_insert(now));
        if remaining <= 0. {
            self.previous = None;
            return false;
        }
        if let Some(prev) = self.previous {
            // Ease the flow to a stop without reducing the active frame rate.
            self.elapsed += (now - prev).clamp(0., 0.08) * (remaining / 0.5).min(1.);
        }
        self.previous = Some(now);
        true
    }
}
fn interacting(input: &InputState) -> bool {
    // Telemetry and passive mouse movement must not keep the render loop awake.
    input.pointer.any_down()
        || input.events.iter().any(|e| {
            matches!(
                e,
                Event::PointerButton { .. }
                    | Event::MouseWheel { .. }
                    | Event::Key { .. }
                    | Event::Text(_)
                    | Event::Paste(_)
                    | Event::Zoom(_)
                    | Event::Touch { .. }
            )
        })
        || !input.raw.dropped_files.is_empty()
}
pub fn advance(ui: &Ui) {
    let (now, foreground, action) = ui.input(|i| {
        (
            i.time,
            i.focused && !i.viewport().minimized.unwrap_or(false),
            interacting(i),
        )
    });
    let enabled = ui.style().animation_time > 0. && foreground;
    let animate = ui.data_mut(|d| {
        d.get_temp_mut_or_default::<Clock>(Id::unique("lagoon-clock"))
            .tick(now, enabled, action)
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
    if !ui.is_rect_visible(r) {
        return;
    }
    let Some(g) = ui.data(|d| d.get_temp::<Arc<Glass>>(Id::unique("glass"))) else {
        let p = ui.painter();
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
    let (step, blend) = lagoon::phase(elapsed(ui));
    let opacity = ui.opacity();
    ui.painter().add(PaintCallback {
        rect: r,
        callback: Arc::new(CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let px = info.pixels_per_point;
            let [w, h] = info.screen_size_px.map(|n| n as f32);
            let v = info.viewport_in_pixels();
            // egui_glow restores the program, blend and vertex bindings after the callback.
            unsafe {
                gl.bind_vertex_array(Some(g.vao));
                if depth < 0. {
                    let last = g.last_tick.swap(step, Ordering::Relaxed);
                    g.sim.advance(gl, last, step);
                }
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(g.sim.texture(step - 1)));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(g.sim.texture(step)));
                gl.use_program(Some(g.program));
                gl.uniform_4_f32(g.window.as_ref(), w, h, px, blend);
                gl.uniform_4_f32(
                    g.pane.as_ref(),
                    v.left_px as f32,
                    v.from_bottom_px as f32,
                    v.width_px as f32,
                    v.height_px as f32,
                );
                gl.uniform_4_f32(g.style.as_ref(), radius, depth, opacity, 0.);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        })),
    });
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    #[test]
    fn idle_stops_redrawing_and_resume_skips_the_gap() {
        for hz in [60, 240] {
            let mut clock = Clock::default();
            let redraws = (0..60 * hz)
                .filter(|i| clock.tick(f64::from(*i) / f64::from(hz), true, false))
                .count();
            assert_eq!(redraws, 10 * hz as usize);
            let paused = clock.elapsed;
            assert!(clock.tick(61., true, true));
            assert_eq!(paused, clock.elapsed);
            assert!(clock.tick(61.01, true, false));
            assert!(clock.elapsed > paused);
            let held = clock.elapsed;
            assert!(!clock.tick(61.02, false, true));
            assert!(!clock.tick(90., false, false));
            assert!(clock.tick(91., true, false));
            assert_eq!(held, clock.elapsed);
        }
    }
    #[test]
    fn passive_motion_does_not_restart_the_background() {
        let mut input = InputState::default();
        input.events.push(Event::PointerMoved(pos2(40., 50.)));
        assert!(!interacting(&input));
        input.events.push(Event::Text("a".into()));
        assert!(interacting(&input));
    }
}
