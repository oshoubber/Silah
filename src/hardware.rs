//! Vector hardware illustrations. Lighting previews use the same 45 colors as the USB ring.
use crate::{model::Light, theme::*};
use eframe::egui::*;
use std::f32::consts::TAU;

pub fn colors(effect: &Light, t: f32) -> [Color32; 45] {
    let packets = crate::usb::ring(effect, t);
    std::array::from_fn(|i| {
        let k = 4 + i % 15 * 3;
        let a = &packets[i / 15][k..];
        Color32::from_rgb(a[0], a[1], a[2])
    })
}
pub fn glow(p: &Painter, at: Pos2, r: Vec2, c: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(at, c);
    for i in 0..=48 {
        m.colored_vertex(
            at + Vec2::angled(i as f32 * TAU / 48.) * r,
            Color32::TRANSPARENT,
        );
        if i > 0 {
            m.add_triangle(0, i, i + 1)
        }
    }
    p.add(m);
}
fn metal(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}
struct Part<'a> {
    p: &'a Painter,
    origin: Pos2,
    x: Vec2,
    y: Vec2,
    scale: f32,
}
impl Part<'_> {
    fn pos(&self, x: f32, y: f32) -> Pos2 {
        self.origin + self.x * x + self.y * y
    }
    fn circle(&self, x: f32, y: f32, r: f32, c: Color32, w: f32, edge: Color32) {
        let pts = (0..64)
            .map(|i| {
                let v = Vec2::angled(i as f32 * TAU / 64.);
                self.pos(x + v.x * r, y + v.y * r)
            })
            .collect();
        self.p
            .add(Shape::convex_polygon(pts, c, (w * self.scale, edge)));
    }
    fn plate(&self, [x, y, w, h]: [f32; 4], r: f32, fill: u32, edge: u32) {
        let mut outline = Vec::new();
        for i in 0..4 {
            let dx = if i == 0 || i == 3 { w - r } else { r };
            let dy = if i < 2 { h - r } else { r };
            for a in 0..=8 {
                let d = Vec2::angled((i * 8 + a) as f32 * TAU / 32.);
                outline.push(self.pos(x + dx + r * d.x, y + dy + r * d.y));
            }
        }
        self.p.add(Shape::convex_polygon(
            outline,
            metal(fill),
            (self.scale, metal(edge)),
        ));
    }
    fn ring(&self, r: f32, colors: &[Color32; 45], w: f32) {
        for (width, alpha) in [(w * 6., 0.055), (w * 2.5, 0.15), (w, 1.), (w * 0.32, 0.65)] {
            for (i, &c) in colors.iter().enumerate() {
                let pos = |a: f32| {
                    let d = Vec2::angled((a / 45. - 0.25) * TAU);
                    self.pos(d.x * r, d.y * r)
                };
                let color = if width < w {
                    c.lerp_to_gamma(TEXT, 0.38 * c.r().max(c.g()).max(c.b()) as f32 / 255.)
                } else {
                    c
                };
                self.p.line_segment(
                    [pos(i as f32), pos(i as f32 + 1.)],
                    (width * self.scale, color.gamma_multiply(alpha)),
                );
            }
        }
    }
    fn fan(&self, phase: f32, colors: &[Color32; 45]) {
        self.plate([-55., -55., 110., 110.], 10., 0x0d1c2c, 0x497a92);
        self.plate([-53., -53., 106., 106.], 9., 0x122639, 0x223f56);
        for dx in [-47., 47.] {
            for dy in [-47., 47.] {
                self.circle(dx, dy, 3., metal(0x050c16), 0.9, metal(0x477382));
                self.circle(dx, dy, 1., metal(0x3c5364), 0., BG);
            }
        }
        self.circle(0., 0., 50., metal(0x060d1a), 2., metal(0x416075));
        self.circle(0., 0., 44., metal(0x081525), 1., metal(0x203a4b));
        for i in 0..9 {
            let a = phase + i as f32 * TAU / 9.;
            let pos = |s: f32, t: f32| {
                let v = Vec2::angled(a + 0.70 * s + 0.59 * t * (1. - 0.15 * s));
                let r = 10. + 33. * s;
                self.pos(r * v.x, r * v.y)
            };
            let mut m = Mesh::default();
            for j in 0..=10 {
                let s = j as f32 / 10.;
                for k in 0..=1 {
                    let c = if k == 0 {
                        metal(0x0d2536)
                    } else {
                        metal(0x33617b)
                    };
                    m.colored_vertex(
                        pos(s, k as f32),
                        c.lerp_to_gamma(colors[i * 5], 0.30 * s * s),
                    );
                }
                if j > 0 {
                    let o = j * 2;
                    m.add_triangle(o - 2, o - 1, o);
                    m.add_triangle(o, o - 1, o + 1);
                }
            }
            self.p.add(m);
            self.p.add(Shape::line(
                (0..=10).map(|j| pos(j as f32 / 10., 1.)).collect(),
                (0.85 * self.scale, metal(0x72adbe)),
            ));
        }
        self.ring(47.5, colors, 2.6);
        self.circle(0., 0., 14., metal(0x132537), 1., metal(0x7baec8));
        self.circle(0., 0., 11., metal(0x071220), 0.8, metal(0x376782));
        self.circle(0., 0., 7., metal(0x1f3a50), 0.8, metal(0x446782));
        self.p.line_segment(
            [self.pos(-36., 53.), self.pos(36., 53.)],
            (1.6 * self.scale, colors[24]),
        );
    }
}

fn ice(i: usize) -> Color32 {
    BLUE.lerp_to_gamma(
        metal(0x7183ff),
        0.5 - 0.5 * (TAU * i as f32 / 45. - 0.5).cos(),
    )
}

fn device_colors(light: &Light, t: f32) -> [Color32; 45] {
    // The ring's rainbow hue increases with both time and LED index. Linear
    // previews need decreasing phase for the pattern to travel to the right.
    colors(light, if light.effect == 0 { -t } else { t })
}
#[test]
fn rainbow_advances_in_the_arrow_direction() {
    for direction in [0, 1] {
        let l = Light {
            effect: 0,
            speed: 5,
            direction,
            ..Default::default()
        };
        let before = device_colors(&l, 0.);
        let after = device_colors(&l, 8. / (28. * 5.));
        assert_eq!(before[20], after[if direction == 0 { 21 } else { 19 }]);
    }
}
pub fn device(ui: &Ui, r: Rect, l: Option<&Light>, t: f32, cable: bool) {
    let p = &ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let z = (r.height().min(r.width()) / 147.).min(2.5);
    let colors = l.map_or_else(|| std::array::from_fn(ice), |l| device_colors(l, t));
    let part = Part {
        p,
        origin: r.center(),
        x: vec2(z, 0.),
        y: vec2(0., z),
        scale: z,
    };
    for i in (0..45).step_by(3) {
        let dir = Vec2::angled((i as f32 / 45. - 0.25) * TAU);
        glow(
            p,
            r.center() + dir * 42. * z,
            Vec2::splat(32. * z),
            colors[i].gamma_multiply(0.16),
        );
    }
    if cable {
        for j in 0..10 {
            for (i, &c) in colors.iter().enumerate() {
                let pos = |k: f32| {
                    part.pos(
                        (k - 22.5) * 2.7,
                        (k * 0.11).cos() * 13. + (j as f32 - 4.5) * 6.,
                    )
                };
                p.line_segment([pos(i as f32), pos(i as f32 + 1.)], (3.7 * z, c));
            }
        }
    } else {
        part.fan(if l.is_some() { 0. } else { t }, &colors)
    }
}
pub fn pump(ui: &Ui, r: Rect, logo: TextureId, l: Option<&Light>, t: f32) {
    let p = &ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let z = (r.width().min(r.height()) / 154.).min(2.5);
    let colors = l.map_or_else(|| std::array::from_fn(ice), |l| colors(l, t));
    let part = Part {
        p,
        origin: r.center() + vec2(0., -3. * z),
        x: vec2(z, 0.),
        y: vec2(0., z),
        scale: z,
    };
    for i in (0..45).step_by(3) {
        let dir = Vec2::angled((i as f32 / 45. - 0.25) * TAU);
        glow(
            p,
            part.origin + dir * 52. * z,
            Vec2::splat(26. * z),
            colors[i].gamma_multiply(0.28),
        );
    }
    for (y, c, e) in [
        (9., 0x071520, 0x263749),
        (6., 0x1a2d3f, 0x3d5665),
        (0., 0x152839, 0x628293),
    ] {
        part.plate([-56., -56. + y, 112., 112.], 23., c, e);
    }
    part.plate([-53., -53., 106., 106.], 21., 0x060d19, 0x375568);
    part.plate([-50., -50., 100., 100.], 18., 0x0b1725, 0x1e3241);
    part.circle(0., 0., 43., metal(0x060c15), 0.9, metal(0x203341));
    part.ring(44., &colors, 3.2);
    for i in (0..45).step_by(3) {
        let dir = Vec2::angled((i as f32 / 45. - 0.25) * TAU);
        glow(
            p,
            part.origin + dir * 43. * z,
            Vec2::splat(22. * z),
            colors[i].gamma_multiply(0.15),
        );
    }
    part.circle(0., 0., 34., metal(0x071420), 0.6, metal(0x244055));
    p.image(
        logo,
        Rect::from_center_size(part.origin, Vec2::splat(52. * z)),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
}
