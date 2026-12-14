//! One shared low-resolution flow texture per frame. The field is analytic,
//! so evaluating it at the actual animation time needs no simulation history.
use super::{HasContext, glow, link};

const W: i32 = 384;
const H: i32 = 248;

// All temporal frequencies in lagoon.glsl are multiples of 0.01 rad/s.
// Wrap on their common period to retain sub-frame precision on long runs.
const PERIOD: f64 = std::f64::consts::TAU * 100.;
pub(super) fn phase(seconds: f64) -> f32 {
    (seconds % PERIOD) as f32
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
    target: Target,
    seconds: Option<glow::UniformLocation>,
}
impl Simulation {
    pub(super) fn create(gl: &glow::Context) -> Result<Self, String> {
        let program = link(gl, include_str!("../lagoon.glsl"))?;
        unsafe {
            let old = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            gl.disable(glow::SCISSOR_TEST);
            let result = Target::create(gl);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old);
            gl.bind_texture(glow::TEXTURE_2D, None);
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
            let target = result.inspect_err(|_| gl.delete_program(program))?;
            Ok(Self {
                program,
                target,
                seconds: gl.get_uniform_location(program, "seconds"),
            })
        }
    }
    pub(super) fn destroy(&self, gl: &glow::Context) {
        self.target.destroy(gl);
        unsafe {
            gl.delete_program(self.program);
        }
    }
    pub(super) fn texture(&self) -> glow::Texture {
        self.target.texture
    }
    pub(super) fn advance(&self, gl: &glow::Context, seconds: f32) {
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
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.target.frame));
            gl.uniform_1_f32(self.seconds.as_ref(), seconds);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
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
            for start in [0., 86400.] {
                let mut prev = phase(start);
                for i in 1..=rate * 3 {
                    let next = phase(start + i as f64 / rate as f64);
                    assert!(next > prev);
                    prev = next;
                }
            }
        }
        assert_eq!(phase(PERIOD), phase(0.));
    }
}
