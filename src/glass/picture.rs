use super::*;
use crate::model::Picture;

pub(super) struct Filter {
    pub(super) program: glow::Program,
    rect: Option<glow::UniformLocation>,
    uv: Option<glow::UniformLocation>,
    factors: Option<glow::UniformLocation>,
    peer: Option<glow::UniformLocation>,
    peer_uv: Option<glow::UniformLocation>,
    seam: Option<glow::UniformLocation>,
}

impl Filter {
    pub(super) fn new(gl: &glow::Context) -> Result<Self, String> {
        let program = link(gl, include_str!("picture.glsl"))?;
        let location = |name| unsafe { gl.get_uniform_location(program, name) };
        Ok(Self {
            program,
            rect: location("rect"),
            uv: location("uv"),
            factors: location("factors"),
            peer: location("peer"),
            peer_uv: location("peerUv"),
            seam: location("seam"),
        })
    }
}

// Sample the existing preview texture, including its crop. No texture copies,
// decoder restarts or additional CPU work per pixel while dragging a slider.
pub fn paint_media(
    p: &Painter,
    id: TextureId,
    dst: Rect,
    uv: Rect,
    picture: Picture,
    peer: Option<(TextureId, Rect, bool)>,
) {
    if !dst.is_positive() {
        return;
    }
    let glass = (picture.color_changed() || peer.is_some())
        .then(|| {
            p.ctx()
                .data(|d| d.get_temp::<Arc<Glass>>(Id::unique("glass")))
        })
        .flatten();
    let Some(g) = glass.filter(|g| g.picture.is_some()) else {
        p.image(id, dst, uv, Color32::WHITE);
        return;
    };
    let [vibrance, saturation, contrast] = picture.factors();
    p.add(PaintCallback {
        rect: dst,
        callback: Arc::new(CallbackFn::new(move |info, painter| {
            let Some(texture) = painter.texture(id) else {
                return;
            };
            let f = g.picture.as_ref().unwrap();
            let v = info.viewport_in_pixels();
            let gl = painter.gl();
            // egui_glow restores its program and vertex bindings after the callback.
            unsafe {
                gl.bind_vertex_array(Some(g.vao));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.use_program(Some(f.program));
                gl.uniform_4_f32(
                    f.rect.as_ref(),
                    v.left_px as f32,
                    v.from_bottom_px as f32,
                    v.width_px as f32,
                    v.height_px as f32,
                );
                gl.uniform_4_f32(
                    f.uv.as_ref(),
                    uv.left(),
                    uv.bottom(),
                    uv.width(),
                    -uv.height(),
                );
                gl.uniform_3_f32(f.factors.as_ref(), vibrance, saturation, contrast);
                if let Some((other, crop, front)) = peer
                    && let Some(other) = painter.texture(other)
                {
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(other));
                    gl.uniform_1_i32(f.peer.as_ref(), 1);
                    gl.uniform_4_f32(
                        f.peer_uv.as_ref(),
                        crop.left(),
                        crop.bottom(),
                        crop.width(),
                        -crop.height(),
                    );
                    gl.uniform_1_f32(
                        f.seam.as_ref(),
                        if front {
                            crate::media::FEATHER as f32
                        } else {
                            -(crate::media::FEATHER as f32)
                        },
                    );
                    gl.active_texture(glow::TEXTURE0);
                } else {
                    gl.uniform_1_f32(f.seam.as_ref(), 0.);
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                if peer.is_some() {
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, None);
                    gl.active_texture(glow::TEXTURE0);
                }
            }
        })),
    });
}
