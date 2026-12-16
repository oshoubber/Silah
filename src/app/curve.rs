use super::*;
use std::collections::{BTreeSet, VecDeque};

enum Edit {
    Points(Vec<Point>),
    Source(String, u8),
}

#[derive(Default)]
pub(super) struct Editor {
    selected: BTreeSet<usize>,
    undo: VecDeque<Edit>,
    origin: Vec<Point>,
    recorded: bool,
}

impl Editor {
    fn record(&mut self, edit: Edit) {
        self.undo.push_back(edit);
        if self.undo.len() > 50 {
            self.undo.pop_front();
        }
    }

    fn undo(&mut self, output: &str, f: &mut Fan, points: &mut Vec<Point>) {
        // Only the points are shared. Never undo an unseen output's sensor.
        let Some(index) = self.undo.iter().rposition(|edit| match edit {
            Edit::Points(_) => true,
            Edit::Source(id, _) => id == output,
        }) else {
            return;
        };
        match self.undo.remove(index).unwrap() {
            Edit::Points(old) => {
                *points = old;
                self.selected.clear();
            }
            Edit::Source(_, source) => f.source = source,
        }
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        output: &str,
        f: &mut Fan,
        points: &mut Vec<Point>,
        data: &Snapshot,
    ) {
        let source = f.source;
        self.selected.retain(|&i| i < points.len());
        let (held, pressed) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed()));
        // Recompute each drag from the initial curve. Neighbors pushed out of
        // the way recover their original speeds when the pointer moves back.
        if !held || pressed || self.origin.len() != points.len() {
            self.origin.clone_from(points);
            self.recorded = false;
        }
        self.controls(ui, f, points, data);
        if source != f.source {
            self.record(Edit::Source(output.to_owned(), source));
        }
        if self.origin != *points && !self.recorded {
            self.record(Edit::Points(self.origin.clone()));
            self.recorded = held;
        } else if self.recorded && self.origin == *points {
            self.undo.pop_back();
            self.recorded = false;
        }
        if !held
            && ui.is_enabled()
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z))
        {
            self.undo(output, f, points);
            Popup::close_all(ui.ctx());
            ui.ctx().request_repaint();
        }
    }

    fn select(&mut self, index: usize, extend: bool) {
        if !extend {
            self.selected.clear();
        }
        if !self.selected.insert(index) {
            self.selected.remove(&index);
        }
    }

    fn move_selected(&self, points: &mut [Point], delta: Vec2) {
        let mut dt = delta.x.round();
        let mut duty = delta.y.round();
        for &i in &self.selected {
            let p = self.origin[i];
            if i == 0 || !self.selected.contains(&(i - 1)) {
                let min = if i == 0 {
                    0.
                } else {
                    self.origin[i - 1].temperature + 1.
                };
                dt = dt.max((min - p.temperature).min(0.));
            }
            if !self.selected.contains(&(i + 1)) {
                let max = self.origin.get(i + 1).map_or(120., |p| p.temperature - 1.);
                dt = dt.min((max - p.temperature).max(0.));
            }
            duty = duty.clamp(20. - p.duty, 100. - p.duty);
        }
        points.copy_from_slice(&self.origin);
        for &i in &self.selected {
            points[i].temperature += dt;
            points[i].duty += duty;
        }
        // Preserve offsets across disjoint selections. Propagate only as far
        // as necessary, allowing adjacent points to have equal fan speeds.
        if duty < 0. {
            for i in (1..points.len()).rev() {
                points[i - 1].duty = points[i - 1].duty.min(points[i].duty);
            }
        }
        for i in 1..points.len() {
            points[i].duty = points[i].duty.max(points[i - 1].duty);
        }
    }

    fn controls(&mut self, ui: &mut Ui, f: &mut Fan, points: &mut Vec<Point>, data: &Snapshot) {
        ui.horizontal(|ui| {
            section(ui, "Temperature source");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut group = split(
                    ui,
                    Rect::from_min_size(
                        ui.max_rect().right_top() - vec2(294., 0.),
                        vec2(294., 39.),
                    ),
                    "sensor",
                );
                segments(&mut group, &mut f.source, &["Liquid", "CPU", "GPU"]);
                ui.allocate_space(vec2(294., 39.));
                ui.colored_label(BLUE, degrees(data.temp(f.source)));
            });
        });
        if data.temp(f.source).is_none() {
            ui.colored_label(
                GOLD,
                "No reading. When active, the fan runs at full speed after three missed readings.",
            );
        }
        self.graph(ui, points, data.temp(f.source));
        ui.horizontal_wrapped(|ui| {
            sub(ui, "Shared curve   ·   Shift-click to select");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(last) = points.last().copied()
                    && enabled_button(ui, "+  Add point", last.temperature <= 119.)
                        .on_disabled_hover_text("The last point is already at 120 °C.")
                        .clicked()
                {
                    points.push(Point {
                        temperature: (last.temperature + 5.).min(120.),
                        duty: last.duty,
                    });
                    self.select(points.len() - 1, false);
                }
                if button(ui, "Reset").clicked() {
                    *points = balanced();
                    self.selected.clear();
                }
            });
        });
    }

    fn graph(&mut self, ui: &mut Ui, points: &mut Vec<Point>, temp: Option<f32>) {
        let (r, background) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.available_height() - 56.).clamp(152., 350.),
            ),
            Sense::click(),
        );
        if background.clicked() {
            self.selected.clear();
        }
        let p = ui.painter().clone();
        p.rect_filled(r, 12, Color32::from_black_alpha(86));
        let b = Rect::from_min_max(r.min + vec2(47., 19.), r.max - vec2(25., 33.));
        let lo = self
            .origin
            .first()
            .map_or(20., |p| p.temperature.min(20.))
            .clamp(0., 20.);
        let hi = self
            .origin
            .last()
            .map_or(50., |p| p.temperature.max(50.))
            .min(120.);
        let x = |t: f32| remap_clamp(t, lo..=hi, b.x_range());
        let y = |d: f32| remap_clamp(d, 20.0..=100., b.bottom()..=b.top());
        for d in (20..=100).step_by(20) {
            let h = y(d as f32);
            p.hline(b.x_range(), h, (1., LINE));
            p.text(
                pos2(b.left() - 8., h),
                Align2::RIGHT_CENTER,
                format!("{d}%"),
                FontId::proportional(11.),
                DIM,
            );
        }
        let intervals = (b.width() / 52.).floor().clamp(2., 8.);
        let step = ((hi - lo) / (5. * intervals)).ceil() as usize * 5;
        for v in (0..=120).step_by(step) {
            let v = v as f32;
            if !(lo..=hi).contains(&v) {
                continue;
            }
            p.vline(x(v), b.y_range(), (1., LINE.gamma_multiply(0.55)));
            p.text(
                pos2(x(v), b.bottom() + 17.),
                Align2::CENTER_CENTER,
                format!("{v:.0}°C"),
                FontId::proportional(11.),
                DIM,
            );
        }
        if let Some(t) = temp {
            p.vline(x(t), b.y_range(), (1., MINT));
        }
        let position = |p: &Point| pos2(x(p.temperature), y(p.duty));
        let mut del = None;
        let mut handles = Vec::with_capacity(points.len());
        let mut active = None;
        for i in 0..points.len() {
            let dot = position(&points[i]);
            let a = ui
                .interact(
                    Rect::from_center_size(dot, vec2(21., 21.)),
                    ui.scope_id().with(i),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            let hot = motion(
                ui,
                a.id.with("hot"),
                a.hovered() || a.dragged() || a.has_focus(),
            );
            let press = motion(ui, a.id.with("press"), a.is_pointer_button_down_on());
            handles.push((hot, press));
            if a.hovered() || a.dragged() {
                active = Some(i);
            }
            let extend = ui.input(|i| i.modifiers.shift);
            if a.clicked() {
                self.select(i, extend);
            }
            if a.drag_started_by(PointerButton::Primary) && !self.selected.contains(&i) {
                self.select(i, extend);
            }
            if a.dragged_by(PointerButton::Primary)
                && let Some(pos) = a.interact_pointer_pos()
                && let Some(start) = ui.input(|i| i.pointer.press_origin())
            {
                let delta = pos - start;
                self.move_selected(
                    points,
                    vec2(delta.x * (hi - lo) / b.width(), -delta.y * 80. / b.height()),
                );
            }
            Popup::context_menu(&a)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(88.);
                    let mut point = points[i];
                    let temperature = ui.add(
                        DragValue::new(&mut point.temperature)
                            .speed(0.1)
                            .max_decimals(0)
                            .update_while_editing(false)
                            .range(0.0..=120.)
                            .suffix(" °C"),
                    );
                    let speed = ui.add(
                        DragValue::new(&mut point.duty)
                            .speed(0.1)
                            .max_decimals(0)
                            .update_while_editing(false)
                            .range(20.0..=100.)
                            .suffix("%"),
                    );
                    if temperature.changed() || speed.changed() {
                        if !self.selected.contains(&i) {
                            self.select(i, false);
                        }
                        let base = self.origin[i];
                        self.move_selected(
                            points,
                            vec2(point.temperature - base.temperature, point.duty - base.duty),
                        );
                    }
                    if points.len() > 2 && button(ui, "Remove").clicked() {
                        del = Some(i);
                        ui.close();
                    }
                });
            a.on_hover_text("Right-click to edit · Ctrl+Z to undo");
        }
        // Draw from the updated values, with every join behind the handles.
        for pair in points.windows(2) {
            let [a, z] = [position(&pair[0]), position(&pair[1])];
            dashboard::fill_under(&p, a, z, b.bottom(), BLUE);
            p.line_segment([a, z], (2.5, BLUE));
        }
        for (point, &(hot, _)) in points.iter().zip(&handles) {
            if hot > 0. {
                let dot = position(point);
                let guide = (1., BLUE.gamma_multiply(0.52 * hot));
                p.hline(b.left()..=dot.x, dot.y, guide);
                p.vline(dot.x, dot.y..=b.bottom(), guide);
            }
        }
        for (point, (hot, press)) in points.iter().zip(handles) {
            curve_handle(&p, position(point), hot, press);
        }
        for &i in &self.selected {
            p.circle_stroke(position(&points[i]), 9.5, (1.5, BLUE));
        }
        if let Some(i) = active {
            let point = &points[i];
            let dot = position(point);
            let text = format!("{}°C   ·   {}%", point.temperature, point.duty);
            let galley = p.layout_no_wrap(text, bold(12.), TEXT);
            let size = galley.size() + vec2(18., 9.);
            let above = dot.y > r.top() + size.y + 18.;
            let center = dot + vec2(0., if above { -1. } else { 1. }) * (14. + size.y / 2.);
            let center = r.shrink2(size * 0.5 + Vec2::splat(4.)).clamp(center);
            let badge = Rect::from_center_size(center, size);
            p.rect_filled(badge, 8, FIELD);
            p.rect_stroke(badge, 8, (1., BLUE.gamma_multiply(0.6)), StrokeKind::Inside);
            p.galley(badge.center() - galley.size() * 0.5, galley, TEXT);
        }
        if let Some(i) = del {
            points.remove(i);
            self.selected.clear();
        }
    }
}

fn curve_handle(p: &Painter, at: Pos2, hot: f32, press: f32) {
    let radius = 5.8 + 1.4 * hot - 0.7 * press;
    crate::hardware::glow(
        p,
        at,
        Vec2::splat(12. + 4. * hot),
        BLUE.gamma_multiply(0.48 + 0.36 * hot),
    );
    // A white highlight falls off toward the cool lower edge. The last
    // half-pixel feathers the perimeter without a dark outline.
    const N: u32 = 32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(at - vec2(0.18, 0.32) * radius, Color32::WHITE);
    for (ring, distance) in [radius - 1., radius, radius + 0.65].into_iter().enumerate() {
        let base = 1 + ring as u32 * N;
        for i in 0..N {
            let d = Vec2::angled(std::f32::consts::TAU * i as f32 / N as f32);
            let shade = (0.5 + 0.42 * d.y + 0.12 * d.x).clamp(0., 1.);
            let color = match ring {
                0 => TEXT.lerp_to_gamma(Color32::from_rgb(138, 216, 237), shade),
                1 => Color32::WHITE.lerp_to_gamma(Color32::from_rgb(84, 179, 211), shade),
                _ => Color32::TRANSPARENT,
            };
            mesh.colored_vertex(at + d * distance, color);
            let a = base + i;
            let b = base + (i + 1) % N;
            if ring == 0 {
                mesh.add_triangle(0, a, b);
            } else {
                mesh.add_triangle(a - N, a, b);
                mesh.add_triangle(a - N, b, b - N);
            }
        }
    }
    p.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_a_point_pushes_only_conflicting_neighbors_and_reverses_cleanly() {
        let mut points = balanced();
        let mut editor = Editor {
            origin: points.clone(),
            ..Default::default()
        };
        editor.select(3, false);
        editor.move_selected(&mut points, vec2(0., -40.));
        assert!(points[..4].iter().all(|p| p.duty == 22.));
        assert_eq!(points[4..], editor.origin[4..]);
        editor.move_selected(&mut points, vec2(0., 25.));
        assert_eq!(points[..3], editor.origin[..3]);
        assert_eq!(points[3].duty, 87.);
        assert_eq!(points[4].duty, 87.);
        assert_eq!(points[5].duty, 100.);
        editor.move_selected(&mut points, Vec2::ZERO);
        assert_eq!(points, editor.origin);
        editor.select(1, true);
        for dx in [-100., 0., 100.] {
            for dy in [-100., -10., 25., 100.] {
                editor.move_selected(&mut points, vec2(dx, dy));
                assert!(
                    points.windows(2).all(
                        |w| w[1].temperature >= w[0].temperature + 1. && w[1].duty >= w[0].duty
                    )
                );
                assert_eq!(points[3].temperature - points[1].temperature, 11.);
                assert_eq!(points[3].duty - points[1].duty, 30.);
            }
        }
    }

    #[derive(Default)]
    struct Panel {
        ctx: Context,
        editor: Editor,
        fan: Fan,
        points: Vec<Point>,
        labels: BTreeMap<String, Pos2>,
        dots: Vec<Pos2>,
    }

    impl Panel {
        fn new() -> Self {
            let mut panel = Self {
                points: balanced(),
                ..Default::default()
            };
            theme(&panel.ctx);
            panel.frame(vec![], Modifiers::NONE);
            panel
        }
        fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
            let mut out = self.ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 520.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.input_mut(|input| input.modifiers = modifiers);
                    CentralPanel::no_frame().show(ui, |ui| {
                        self.editor.ui(
                            ui,
                            PUMP,
                            &mut self.fan,
                            &mut self.points,
                            &Snapshot {
                                liquid: Some(29.),
                                cpu: Some(45.),
                                ..Default::default()
                            },
                        );
                    });
                },
            );
            out.textures_delta.clear();
            self.labels.clear();
            self.dots.clear();
            for item in out.shapes {
                match item.shape {
                    Shape::Text(t) => {
                        self.labels
                            .insert(t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5);
                    }
                    Shape::Mesh(m) if m.vertices.len() == 97 => {
                        self.dots.push(m.calc_bounds().center())
                    }
                    _ => {}
                }
            }
        }
        fn pointer(
            &mut self,
            pos: Pos2,
            button: PointerButton,
            pressed: bool,
            modifiers: Modifiers,
        ) {
            self.frame(
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers,
                    },
                ],
                modifiers,
            );
        }
        fn click(&mut self, at: Pos2, button: PointerButton, modifiers: Modifiers) {
            for pressed in [true, false] {
                self.pointer(at, button, pressed, modifiers);
            }
            self.frame(vec![], Modifiers::NONE);
        }
        fn button(&mut self, name: &str) {
            self.click(self.labels[name], PointerButton::Primary, Modifiers::NONE);
        }
        fn drag(&mut self, pos: Pos2, delta: Vec2) {
            self.pointer(pos, PointerButton::Primary, true, Modifiers::NONE);
            for step in 1..=4 {
                self.frame(
                    vec![Event::PointerMoved(pos + delta * (step as f32 / 4.))],
                    Modifiers::NONE,
                );
            }
            self.pointer(pos + delta, PointerButton::Primary, false, Modifiers::NONE);
            self.frame(vec![], Modifiers::NONE);
        }
        fn undo(&mut self) {
            let modifiers = Modifiers::COMMAND | Modifiers::CTRL;
            self.frame(
                vec![Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                modifiers,
            );
            self.frame(vec![], Modifiers::NONE);
        }
    }

    #[test]
    fn shift_click_and_drag_is_one_undo_and_add_always_extends_the_end() {
        let mut p = Panel::new();
        p.click(p.dots[1], PointerButton::Primary, Modifiers::NONE);
        p.click(p.dots[3], PointerButton::Primary, Modifiers::SHIFT);
        assert_eq!(p.editor.selected, BTreeSet::from([1, 3]));
        p.drag(p.dots[3], vec2(23., -38.));
        assert_eq!(
            p.points[1],
            Point {
                temperature: 29.,
                duty: 42.
            }
        );
        assert_eq!(
            p.points[3],
            Point {
                temperature: 40.,
                duty: 72.
            }
        );
        assert_eq!(p.editor.undo.len(), 1);
        p.undo();
        assert_eq!(p.points, balanced());
        p.button("+  Add point");
        assert_eq!(&p.points[..6], &balanced());
        assert_eq!(
            p.points[6],
            Point {
                temperature: 53.,
                duty: 100.
            }
        );
        p.button("Reset");
        assert_eq!(p.points, balanced());
        p.undo();
        assert_eq!(p.points.len(), 7);
        p.undo();
        assert_eq!(p.points, balanced());
        p.points.last_mut().unwrap().temperature = 119.;
        p.button("+  Add point");
        assert_eq!(p.points[6].temperature, 120.);
        p.button("+  Add point");
        assert_eq!(p.points.len(), 7);
    }

    #[test]
    fn popup_drags_move_one_unit_per_ten_points_and_remove_is_undoable() {
        let mut p = Panel::new();
        p.click(p.dots[2], PointerButton::Secondary, Modifiers::NONE);
        // Allow for the drag threshold before egui starts tracking movement.
        p.drag(p.labels["34"], vec2(13., 0.));
        assert_eq!(p.points[2].temperature, 35.);
        p.drag(p.labels["44"], vec2(13., 0.));
        assert_eq!(p.points[2].duty, 45.);
        let changed = p.points.clone();
        p.button("Remove");
        assert_eq!(p.points.len(), 5);
        p.undo();
        assert_eq!(p.points, changed);
        p.undo();
        assert_eq!(p.points[2].duty, 44.);
        p.undo();
        assert_eq!(p.points, balanced());
    }

    #[test]
    fn typed_value_commits_once_and_undo_does_not_steal_text_edits() {
        let mut p = Panel::new();
        p.button("+  Add point");
        p.click(p.dots[3], PointerButton::Secondary, Modifiers::NONE);
        p.button("62");
        assert!(p.ctx.text_edit_focused());
        p.frame(vec![Event::Text("25".into())], Modifiers::NONE);
        p.undo();
        assert_eq!(p.points.len(), 7);
        assert_eq!(p.editor.undo.len(), 1);
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        p.frame(vec![key(Key::A, Modifiers::COMMAND)], Modifiers::COMMAND);
        p.frame(vec![Event::Text("25".into())], Modifiers::NONE);
        p.frame(vec![key(Key::Enter, Modifiers::NONE)], Modifiers::NONE);
        p.frame(vec![], Modifiers::NONE);
        assert!(p.points[..4].iter().all(|p| p.duty == 25.));
        p.undo();
        assert_eq!(p.points[..6], balanced());
        assert_eq!(p.points.len(), 7);
    }

    #[test]
    fn undo_skips_other_outputs_sensor_choices() {
        let mut p = Panel::new();
        p.button("+  Add point");
        p.button("CPU");
        assert_eq!(p.fan.source, 1);
        let mut other = Fan {
            source: 2,
            ..Default::default()
        };
        p.editor.undo(RAD, &mut other, &mut p.points);
        assert_eq!(other.source, 2);
        assert_eq!(p.points, balanced());
        p.undo();
        assert_eq!(p.fan.source, 0);
    }
    #[test]
    fn curve_handles_cover_all_segments_at_both_edges_and_joins() {
        for dpi in [1., 1.5, 2.] {
            let ctx = Context::default();
            theme(&ctx);
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(330., 220.))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            let mut points = [(20., 20.), (35., 60.), (50., 100.)]
                .map(|(temperature, duty)| Point { temperature, duty })
                .to_vec();
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    Editor {
                        origin: points.clone(),
                        ..Default::default()
                    }
                    .graph(ui, &mut points, None)
                });
            });
            out.textures_delta.clear();
            let mut dots = 0;
            let mut units = false;
            for s in out.shapes {
                match s.shape {
                    Shape::LineSegment { .. } => assert_eq!(dots, 0),
                    Shape::Text(t) => units |= t.galley.text().ends_with("°C"),
                    Shape::Mesh(m) if m.vertices.len() == 97 => {
                        assert!(m.is_valid());
                        assert!(s.clip_rect.contains_rect(m.calc_bounds()));
                        assert_eq!(m.vertices[0].color, Color32::WHITE);
                        assert!(
                            m.vertices[65..]
                                .iter()
                                .all(|v| v.color == Color32::TRANSPARENT)
                        );
                        dots += 1;
                    }
                    _ => {}
                }
            }
            assert!(units);
            assert_eq!(dots, points.len());
        }
    }
}
