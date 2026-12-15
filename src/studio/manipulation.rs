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

pub(super) fn nudge(ui: &Ui, canvas: &Response, stack_focus: bool) -> f32 {
    if !ui.is_enabled()
        || Popup::is_any_open(ui.ctx())
        || !(stack_focus || canvas.has_focus() || ui.memory(|m| m.focused().is_none()))
    {
        return 0.;
    }
    ui.input_mut(|input| {
        if input.pointer.any_down() {
            return 0.;
        }
        let mut dx = 0.;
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
                && matches!(key, Key::ArrowLeft | Key::ArrowRight)
            {
                let step = if modifiers.shift { 10. } else { 1. };
                dx += if *key == Key::ArrowLeft { -step } else { step };
                return false;
            }
            true
        });
        dx
    })
}

// Paint in the editor after the artwork. Neither snapping nor guide geometry
// belongs in the scene sent to the display.
pub(super) fn guides(
    p: &Painter,
    screen: Rect,
    seam: f32,
    moving: Rect,
    objects: impl Iterator<Item = Rect>,
) {
    let center = moving.center();
    let pixel = screen.width() / media::W as f32;
    let stroke = |distance: f32| {
        if distance.abs() <= pixel * 0.51 {
            Stroke::new(1.5, Color32::from_rgb(99, 255, 191))
        } else {
            Stroke::new(1., BLUE.gamma_multiply(0.75))
        }
    };
    for x in [
        (screen.left() + seam) * 0.5,
        screen.center().x,
        (seam + screen.right()) * 0.5,
    ] {
        if (center.x - x).abs() <= 10. {
            p.vline(x, screen.y_range(), stroke(center.x - x));
        }
    }
    let y = screen.center().y;
    if (center.y - y).abs() <= 10. {
        p.hline(screen.x_range(), y, stroke(center.y - y));
    }
    // The closest containing object wins for concentric rings and groups.
    let mut inside = None;
    let mut nearest = f32::INFINITY;
    let mut aligned = [None, None];
    let mut distances = [f32::INFINITY; 2];
    for object in objects {
        let d = object.center() - center;
        if object.contains(center) && d.length_sq() < nearest {
            inside = Some(object);
            nearest = d.length_sq();
        }
        for axis in 0..2 {
            if d[axis].abs() < 4. && d.length_sq() < distances[axis] {
                distances[axis] = d.length_sq();
                aligned[axis] = Some(object);
            }
        }
    }
    if let Some(target) = inside.or(aligned[0]) {
        let x = target.center().x;
        p.vline(
            x,
            target.union(moving).expand(6.).y_range(),
            stroke(center.x - x),
        );
    }
    if let Some(target) = inside.or(aligned[1]) {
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
