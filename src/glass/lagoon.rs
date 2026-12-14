//! Two low-resolution snapshots of the moving light field are shared by
//! every panel. Interpolate on each display refresh without redoing the field.
use super::{HasContext, glow, link};

const W: i32 = 384;
const H: i32 = 248;
const SAMPLES_PER_SECOND: f64 = 12.;

pub(super) fn phase(seconds: f64) -> (u64, f32) {
    let t = seconds * SAMPLES_PER_SECOND;
    (2 + t.floor() as u64, t.fract() as f32)
}

struct Target {
    texture: glow::Texture,
    frame: glow::Framebuffer,
}
impl Target {
    // All calls run on eframe's owning GL thread with its context current.
    fn create(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let texture = gl.create_texture()?;
            let frame = gl
                .create_framebuffer()
                .inspect_err(|_| gl.delete_texture(texture))?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (key, val) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, key, val as i32);
            }
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RG16F as i32,
                W,
                H,
                0,
                glow::RG,
                glow::HALF_FLOAT,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(frame));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let target = Self { texture, frame };
            if gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                target.destroy(gl);
                return Err("Floating point rendering unavailable".into());
            }
            gl.clear_buffer_f32_slice(glow::COLOR, 0, &[0.; 4]);
            Ok(target)
        }
    }
    fn destroy(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.frame);
            gl.delete_texture(self.texture);
        }
    }
}
pub(super) struct Simulation {
    program: glow::Program,
    targets: Vec<Target>,
    seconds: Option<glow::UniformLocation>,
}
impl Simulation {
    pub(super) fn create(gl: &glow::Context) -> Result<Self, String> {
        let program = link(gl, include_str!("../lagoon.glsl"))?;
        unsafe {
            let get = |n| gl.get_uniform_location(program, n);
            let mut sim = Self {
                program,
                targets: Vec::with_capacity(2),
                seconds: get("seconds"),
            };
            let old = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            gl.disable(glow::SCISSOR_TEST);
            let result = (0..2).try_for_each(|_| {
                sim.targets.push(Target::create(gl)?);
                Ok::<_, String>(())
            });
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old);
            gl.bind_texture(glow::TEXTURE_2D, None);
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
            result.inspect_err(|_| sim.destroy(gl))?;
            Ok(sim)
        }
    }
    pub(super) fn destroy(&self, gl: &glow::Context) {
        for target in &self.targets {
            target.destroy(gl);
        }
        unsafe {
            gl.delete_program(self.program);
        }
    }
    pub(super) fn texture(&self, tick: u64) -> glow::Texture {
        self.targets[(tick & 1) as usize].texture
    }
    pub(super) fn advance(&self, gl: &glow::Context, start: u64, end: u64) {
        if start >= end {
            return;
        }
        // Preserve the actual render target for egui screenshots and the real
        // window. The callback already has the full-screen triangle VAO bound.
        unsafe {
            let target = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            let blend = gl.is_enabled(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.viewport(0, 0, W, H);
            gl.use_program(Some(self.program));
            for tick in (start + 1).max(end - 1)..=end {
                gl.bind_framebuffer(
                    glow::DRAW_FRAMEBUFFER,
                    Some(self.targets[(tick & 1) as usize].frame),
                );
                gl.uniform_1_f32(
                    self.seconds.as_ref(),
                    ((tick - 1) as f64 / SAMPLES_PER_SECOND) as f32,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
            if blend {
                gl.enable(glow::BLEND);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_refresh_has_a_distinct_flow_position() {
        for rate in [60, 120, 144, 165, 240, 360] {
            let mut prev = phase(0.);
            for i in 1..=rate * 3 {
                let next = phase(i as f64 / rate as f64);
                assert!(next > prev);
                let d = (next.0 - prev.0) as f64 + (next.1 - prev.1) as f64;
                assert!((d - SAMPLES_PER_SECOND / rate as f64).abs() < 1.0e-6);
                prev = next;
            }
        }
    }
    #[test]
    fn starts_with_two_valid_snapshots() {
        assert_eq!(phase(0.), (2, 0.));
        assert_eq!(phase(1. / SAMPLES_PER_SECOND), (3, 0.));
    }
}
