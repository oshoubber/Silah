use super::*;

#[cfg(test)]
mod tests;

// Always resize from the press, so releasing Shift restores free sizing
// and rounding the font size cannot accumulate errors during a slow drag.
#[derive(Clone, Copy)]
pub(super) struct Resize {
    pub index: usize,
    pub size: Vec2,
    pub font: f32,
    pub vertical: bool,
}

impl Resize {
    pub fn apply(self, l: &mut Layer, delta: Vec2, shift: bool) {
        match l.kind {
            WIDGET => {
                if let Some(w) = &mut l.widget {
                    let (width, height) = w.size();
                    w.scale = if self.vertical {
                        (self.size.y + delta.y) / height
                    } else {
                        (self.size.x + delta.x) / width
                    };
                    l.fit_widget();
                }
            }
            0 => {
                let ratio = if self.vertical {
                    delta.y / self.size.y.max(1.)
                } else {
                    delta.x / self.size.x.max(1.)
                };
                l.font_size = (self.font * (1. + ratio)).round().clamp(4., 600.);
            }
            4 | 5 if shift => {
                let free = self.size + delta;
                let side = (if self.vertical { free.y } else { free.x }).clamp(12., 2160.);
                l.width = side;
                l.height = side;
            }
            4..=6 => {
                l.width = (self.size.x + delta.x).clamp(12., 4576.);
                l.height = (self.size.y + delta.y).clamp(12., 2160.);
            }
            _ => {}
        }
    }
}

pub(super) fn nudge(ui: &Ui, canvas: &Response, stack_focus: bool) -> Vec2 {
    if !ui.is_enabled()
        || !ui.memory(|m| m.allows_interaction(ui.layer_id()))
        || Popup::is_any_open(ui.ctx())
        || !(stack_focus || canvas.has_focus() || ui.memory(|m| m.focused().is_none()))
    {
        return Vec2::ZERO;
    }
    ui.input_mut(|input| {
        if input.pointer.any_down() {
            return Vec2::ZERO;
        }
        let mut delta = Vec2::ZERO;
        input.events.retain(|e| {
            if let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = e
                && !modifiers.command
                && !modifiers.alt
                && !modifiers.ctrl
            {
                let step = if modifiers.shift { 10. } else { 1. };
                match key {
                    Key::ArrowLeft => delta.x -= step,
                    Key::ArrowRight => delta.x += step,
                    Key::ArrowUp => delta.y -= step,
                    Key::ArrowDown => delta.y += step,
                    _ => return true,
                }
                return false;
            }
            true
        });
        delta
    })
}

// Distances are in preview points, independent of the OLED scale.
const SNAP: f32 = 4.;

fn centers(screen: Rect, seam: f32) -> [f32; 3] {
    [
        (screen.left() + seam) * 0.5,
        screen.center().x,
        (seam + screen.right()) * 0.5,
    ]
}

#[derive(Default)]
pub(super) struct Targets {
    inside: Option<Rect>,
    aligned: [Option<Rect>; 2],
}

impl Targets {
    pub fn new(center: Pos2, objects: impl Iterator<Item = Rect>) -> Self {
        let mut result = Self::default();
        let mut nearest = f32::INFINITY;
        let mut distances = [f32::INFINITY; 2];
        for object in objects {
            let d = object.center() - center;
            if object.contains(center) && d.length_sq() < nearest {
                result.inside = Some(object);
                nearest = d.length_sq();
            }
            for axis in 0..2 {
                if d[axis].abs() <= SNAP && d[axis].abs() < distances[axis] {
                    distances[axis] = d[axis].abs();
                    result.aligned[axis] = Some(object);
                }
            }
        }
        result
    }

    pub fn snap(&self, mut center: Pos2, screen: Rect, seam: f32) -> Pos2 {
        for axis in 0..2 {
            let mut best = SNAP;
            let mut target = center[axis];
            let mut consider = |value: f32| {
                let distance = (center[axis] - value).abs();
                if distance <= best {
                    best = distance;
                    target = value;
                }
            };
            if axis == 0 {
                for x in centers(screen, seam) {
                    consider(x);
                }
            } else {
                consider(screen.center().y);
            }
            if let Some(other) = self.aligned[axis] {
                consider(other.center()[axis]);
            }
            center[axis] = target;
        }
        center
    }

    pub fn paint(&self, p: &Painter, screen: Rect, seam: f32, moving: Rect) {
        let center = moving.center();
        let pixel = screen.width() / media::W as f32;
        let stroke = |distance: f32| {
            if distance.abs() <= pixel * 0.51 {
                Stroke::new(1.5, Color32::from_rgb(99, 255, 191))
            } else {
                Stroke::new(1., BLUE.gamma_multiply(0.75))
            }
        };
        for x in centers(screen, seam) {
            if (center.x - x).abs() <= 10. {
                p.vline(x, screen.y_range(), stroke(center.x - x));
            }
        }
        let y = screen.center().y;
        if (center.y - y).abs() <= 10. {
            p.hline(screen.x_range(), y, stroke(center.y - y));
        }
        let Self { inside, aligned } = *self;
        if let Some(target) = aligned[0].or(inside) {
            let x = target.center().x;
            p.vline(
                x,
                target.union(moving).expand(6.).y_range(),
                stroke(center.x - x),
            );
        }
        if let Some(target) = aligned[1].or(inside) {
            let y = target.center().y;
            p.hline(
                target.union(moving).expand(6.).x_range(),
                y,
                stroke(center.y - y),
            );
        }
        if let Some(target) = inside {
            p.circle_stroke(center, 3., stroke(center.distance(target.center())));
        }
    }
}
