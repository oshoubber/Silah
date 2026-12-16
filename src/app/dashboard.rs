use super::*;
use crate::hardware;

const SLOTS: usize = 40;
// The range spans the last 40 samples. Drawing and hit testing share the
// shorter, current sweep so old readings cannot appear ahead of the dot.
#[derive(Default)]
pub(super) struct History {
    slots: Vec<[Option<f32>; 4]>,
    head: usize,
    axes: [Option<(f32, f32)>; 4],
    moving_tip: bool,
}
impl History {
    fn get(&self, slot: usize, i: usize) -> Option<f32> {
        if slot > self.head {
            return None;
        }
        self.slots.get(slot)?[i]
    }
    fn range(&self, i: usize) -> Option<(f32, f32)> {
        let mut values = self.slots.iter().filter_map(|v| v[i]);
        let v = values.next()?;
        Some(values.fold((v, v), |(lo, hi), n| (lo.min(n), hi.max(n))))
    }
    fn point(&self, slot: usize, i: usize, b: Rect) -> Option<Pos2> {
        let (lo, hi) = self.axes[i]?;
        Some(pos2(
            b.left() + b.width() * slot as f32 / (SLOTS - 1) as f32,
            remap_clamp(self.get(slot, i)?, lo..=hi, b.bottom()..=b.top()),
        ))
    }
}
pub(super) fn record(h: &mut History, s: &Snapshot) {
    h.moving_tip = true;
    let values =
        [s.cpu, s.liquid, s.pump.map(|x| x as f32), s.gpu].map(|v| v.filter(|x| x.is_finite()));
    if h.slots.len() < SLOTS {
        h.head = h.slots.len();
        h.slots.push(values);
    } else {
        h.head = (h.head + 1) % SLOTS;
        h.slots[h.head] = values;
    }
    // Keep the vertical axis fixed through normal fluctuations. Only a
    // genuinely out-of-scale value can extend a bound, with spare headroom.
    for (i, reading) in values.iter().enumerate() {
        let Some(v) = *reading else {
            continue;
        };
        let pad = [12., 2., 45., 6.][i];
        let (lo, hi) = h.axes[i].get_or_insert((v - pad, v + pad));
        if v < *lo {
            *lo = v - pad * 0.5;
        }
        if v > *hi {
            *hi = v + pad * 0.5;
        }
    }
}
pub(super) fn fill_under(p: &Painter, start: Pos2, end: Pos2, y: f32, c: Color32) {
    let mut mesh = Mesh::default();
    for a in [start, end] {
        mesh.colored_vertex(a, c.gamma_multiply(0.23));
        mesh.colored_vertex(pos2(a.x, y), Color32::TRANSPARENT);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    p.add(mesh);
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Interpolate positions, never the measured values in labels, extrema or tooltips.
fn chart(ui: &Ui, boxr: Rect, samples: &History, i: usize, c: Color32, unit: &str, t: f32) {
    if samples.slots.len() < 2 {
        text(
            ui.painter(),
            boxr.left_bottom() + vec2(21., -27.),
            "Collecting readings…",
            13.,
            DIM,
        );
        return;
    }
    let Some((lo, hi)) = samples.range(i) else {
        return;
    };
    let p = ui.painter();
    let b = Rect::from_min_max(
        pos2(boxr.left() + 21., boxr.top() + boxr.height() * 0.5),
        boxr.max - vec2(21., 43.),
    );
    let track = ui.interact(
        b.expand(5.),
        ui.scope_id().with(("plot", i)),
        Sense::hover(),
    );
    if track.hovered() {
        crate::shell::pointer::track();
    }
    let head = samples.head;
    let mut tip = None;
    let mut line = Vec::with_capacity(1 + head * 5);
    let mut fill = Mesh::default();
    let mut prev: Option<Pos2> = None;
    for j in 0..=head {
        let Some(q) = samples.point(j, i, b) else {
            if line.len() > 1 {
                p.add(Shape::line(std::mem::take(&mut line), (2., c)));
            }
            line.clear();
            prev = None;
            continue;
        };
        if let Some(a) = prev {
            // Only the newest segment grows. A finished segment's
            // geometry does not depend on the next sample.
            let progress = if j == head { t } else { 1. };
            for step in 1..=5 {
                let u = progress * step as f32 / 5.;
                let end = pos2(lerp(a.x..=q.x, u), lerp(a.y..=q.y, smooth(u)));
                let k = fill.vertices.len() as u32 - 2;
                fill.colored_vertex(end, c.gamma_multiply(0.23));
                fill.colored_vertex(pos2(end.x, b.bottom() + 6.), Color32::TRANSPARENT);
                fill.add_triangle(k, k + 1, k + 2);
                fill.add_triangle(k + 2, k + 1, k + 3);
                line.push(end);
            }
        } else {
            fill.colored_vertex(q, c.gamma_multiply(0.23));
            fill.colored_vertex(pos2(q.x, b.bottom() + 6.), Color32::TRANSPARENT);
            line.push(q);
            p.circle_filled(q, 1.55, c);
        }
        if j == head {
            tip = line.last().copied();
        }
        prev = Some(q);
    }
    if !fill.indices.is_empty() {
        p.add(fill);
    }
    if line.len() > 1 {
        p.add(Shape::line(line, (2., c)));
    }
    if let Some(q) = tip {
        hardware::glow(p, q, Vec2::splat(13.), c.gamma_multiply(0.55));
        p.circle_filled(q, 3.4, c);
        p.circle_filled(q, 1.6, TEXT);
    }
    if let Some(pos) = track.hover_pos() {
        let j = remap_clamp(pos.x, b.x_range(), 0.0..=(SLOTS - 1) as f32).round() as usize;
        if let Some(v) = samples.get(j, i)
            && let Some(mut q) = samples.point(j, i, b)
        {
            if j == head
                && let Some(dot) = tip
            {
                q = dot;
            }
            p.circle_filled(q, 2.8, TEXT);
            let age = match head - j {
                0 => "Latest".to_owned(),
                1 => "1 reading ago".to_owned(),
                n => format!("{n} readings ago"),
            };
            track.on_hover_text(format!("{v:.1} {unit}   ·   {age}"));
        }
    }
    let format = |v: f32| {
        if v.fract().abs() > 0.04 {
            format!("{v:.1}")
        } else {
            format!("{v:.0}")
        }
    };
    let y = boxr.bottom() - 21.;
    text(
        p,
        pos2(b.left(), y),
        format!("Low   {}", format(lo)),
        12.,
        DIM,
    );
    p.text(
        pos2(b.right(), y),
        Align2::RIGHT_CENTER,
        format!("High   {}", format(hi)),
        FontId::proportional(12.),
        DIM,
    );
}
impl App {
    pub(super) fn demo_tick(&mut self) {
        if !self.demo {
            return;
        }
        self.data.sample += 1;
        let t = self.data.sample as f32;
        let s = &mut self.data;
        s.cpu = Some(
            (48. + 3. * (t * 0.43).sin() + 1.8 * (t * 1.2).cos() + 6. * (t * 0.83).cos().powi(8))
                .round(),
        );
        s.gpu = Some((40. + 1.5 * (t * 0.92).sin() + 3. * (t * 0.29).sin()).round());
        s.liquid = Some((31. + 0.8 * (t * 0.47).cos() + 0.5 * (t * 0.29).cos()).round());
        s.pump = Some((2284. + 18. * (t * 1.64).sin() + 13. * (t * 0.31).cos()) as u32);
        s.record_temperatures();
        if let Some(p) = s.fans.first_mut() {
            p.rpm = s.pump
        }
        record(&mut self.history, s);
    }
    pub(super) fn dashboard(&mut self, ui: &mut Ui) {
        let h = ui.available_height().max(470.);
        let hero = row(ui, (h * 0.2).clamp(96., 132.));
        pane(ui, hero, 18., 0.56);
        let p = ui.painter();
        let x = hero.left() + 26.;
        let y = hero.center().y;
        let s = &self.data;
        let (status, col) = if s.telemetry {
            ("Connected", MINT)
        } else {
            ("No USB connection", GOLD)
        };
        label(ui, pos2(x, y - 13.), "HydroShift II OLED", 25., TEXT);
        p.circle_filled(pos2(x + 4., y + 17.), 3.5, col);
        text(p, pos2(x + 17., y + 17.), status, 13., col);
        let w = hero.width() * 0.215;
        let fan_count = s
            .fans
            .iter()
            .filter(|f| devices::active(f) && f.id != PUMP)
            .count()
            .saturating_sub(usize::from(s.header_rpm.iter().all(Option::is_some)));
        for (i, (name, value)) in [
            (
                "Cooling",
                if !self.live.automatic_cooling {
                    "Off"
                } else if self.armed || self.demo {
                    "Enabled"
                } else {
                    "Read only"
                }
                .to_owned(),
            ),
            ("Fan outputs", fan_count.to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            let x = hero.right() - (2 - i) as f32 * w;
            text(p, pos2(x, y - 13.), name, 13., DIM);
            label(ui, pos2(x, y + 13.), value, 16., TEXT);
            p.vline(x - 23., y - 19.0..=y + 19., (1., LINE));
        }
        ui.add_space(7.);
        let boxes = row(
            ui,
            (h - hero.height() - (h * 0.21).clamp(90., 148.) - 32.).max(178.),
        );
        // A quiet dashboard paints the complete sample in the one frame it
        // gets. Resuming motion must not rewind an already displayed tip.
        self.history.moving_tip &= crate::glass::animating(ui);
        let t = if self.history.moving_tip {
            smooth(self.last.elapsed().as_secs_f32() / 0.56)
        } else {
            1.
        };
        let w = (boxes.width() - 48.) / 4.;
        for (i, (name, k, value, unit, c)) in [
            ("CPU", 5, s.cpu, "°C", BLUE),
            ("Liquid", 6, s.liquid, "°C", MINT),
            (
                "Pump",
                1,
                s.pump.map(|v| v as f32),
                "RPM",
                Color32::from_rgb(191, 161, 255),
            ),
            ("GPU", 7, s.gpu, "°C", Color32::from_rgb(119, 161, 255)),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::from_min_size(
                boxes.min + vec2(i as f32 * (w + 16.), 0.),
                vec2(w, boxes.height()),
            );
            pane(ui, b, 17., 0.76);
            let p = ui.painter();
            icon(p, b.min + vec2(30., 27.), k, c);
            label(ui, b.min + vec2(52., 27.), name, 15., TEXT);
            if let Some(n) = value {
                let a = p.text(
                    b.min + vec2(20., b.height() * 0.32 + 6.),
                    Align2::LEFT_CENTER,
                    format!("{n:.0}"),
                    bold((b.height() * 0.19).clamp(30., 44.)),
                    TEXT,
                );
                label(ui, pos2(a.right() + 7., a.center().y + 6.), unit, 16., DIM);
                chart(ui, b, &self.history, i, c, unit, t);
            } else {
                let origin = b.left_center() + vec2(20., -9.);
                if i != 0 {
                    label(ui, origin, "No reading", 19., DIM);
                    continue;
                }
                let (title, description) = if self.setup_pending {
                    ("Setting up", "Check the Windows prompt")
                } else if s.cpu_source == "Silah CPU Sensor" {
                    ("Waiting for data", "CPU sensor is running")
                } else if s.cpu_source.is_empty() {
                    ("Checking sensor", "")
                } else if crate::setup::available() || self.demo {
                    ("Setup needed", "One-time Windows approval")
                } else {
                    ("Setup needed", "Use the portable build")
                };
                label(ui, origin, title, 18., TEXT);
                text(p, origin + vec2(0., 24.), description, 12., DIM);
                let mut link = split(ui, b.shrink(19.), "cpu");
                link.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if ui.link("Open sensor settings").clicked() {
                        self.tab = 4;
                        self.since = Instant::now();
                    }
                });
            }
        }
        ui.add_space(7.);
        self.profiles(ui);
        let button =
            Rect::from_center_size(pos2(hero.right() - hero.width() * 0.57, y), vec2(156., 36.));
        self.quick_display(ui, button);
    }
    fn profiles(&mut self, ui: &mut Ui) {
        let r = row(ui, ui.available_height().clamp(76., 168.));
        pane(ui, r, 17., 0.72);
        label(ui, r.left_center() + vec2(26., -13.), "Profiles", 19., TEXT);
        text(
            ui.painter(),
            r.left_center() + vec2(26., 14.),
            "Cooling, lighting and display",
            13.,
            DIM,
        );
        let mut inner = split(
            ui,
            Rect::from_min_max(
                pos2(r.left() + 257., r.center().y - 20.),
                r.right_center() + vec2(-24., 20.),
            ),
            "profile-actions",
        );
        inner.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let cfg = &mut self.cfg;
            let active = cfg
                .profiles
                .iter()
                .position(|p| Some(&p.id) == cfg.active_profile_id.as_ref());
            if self.profile_edit {
                if button(ui, "Cancel").clicked() {
                    self.profile_edit = false;
                }
                let name = self.profile_name.trim();
                if !name.is_empty() {
                    if !self.renaming && primary(ui, "Create profile").clicked() {
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        let id = format!("{stamp:x}");
                        cfg.profiles.push(Profile {
                            id: id.clone(),
                            name: name.into(),
                            state: cfg.state.clone(),
                        });
                        cfg.active_profile_id = Some(id);
                        self.curve_editor = curve::Editor::default();
                        self.profile_edit = false;
                    }
                    if self.renaming
                        && let Some(i) = active
                        && button(ui, "Rename").clicked()
                    {
                        cfg.profiles[i].name = name.into();
                        self.profile_edit = false;
                    }
                }
                ui.add(
                    TextEdit::singleline(&mut self.profile_name)
                        .char_limit(40)
                        .hint_text("Profile name")
                        .desired_width(172.),
                );
            } else if self.delete {
                if button(ui, "Cancel").clicked() {
                    self.delete = false;
                }
                if let Some(i) = active {
                    if button(ui, "Delete profile").clicked() {
                        cfg.profiles.remove(i);
                        cfg.active_profile_id = None;
                        self.curve_editor = curve::Editor::default();
                        self.delete = false;
                    } else {
                        ui.label(format!("Delete {}?", cfg.profiles[i].name));
                    }
                }
            } else {
                if let Some(i) = active {
                    ui.menu_button("Manage", |ui| {
                        if button(ui, "Rename").clicked() {
                            self.renaming = true;
                            self.profile_name = cfg.profiles[i].name.clone();
                            self.profile_edit = true;
                            ui.close();
                        }
                        if button(ui, "Delete profile").clicked() {
                            self.delete = true;
                            ui.close();
                        }
                    });
                }
                if button(ui, "+  New profile")
                    .on_hover_text("Create a profile from the current settings")
                    .clicked()
                {
                    self.renaming = false;
                    self.profile_edit = true;
                    self.profile_name.clear();
                }
                let mut picked = None;
                ComboBox::from_id_salt("profiles")
                    .width(186.)
                    .truncate()
                    .selected_text(active.map_or("Select profile", |i| &cfg.profiles[i].name))
                    .show_ui(ui, |ui| {
                        for (i, p) in cfg.profiles.iter().enumerate() {
                            if ui.selectable_label(active == Some(i), &p.name).clicked() {
                                picked = Some(i);
                                ui.close();
                            }
                        }
                    });
                if let Some(i) = picked {
                    self.switch_profile(ui.ctx(), i);
                }
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chart_range_ignores_gaps_and_evicts_old_samples() {
        let mut h = History::default();
        let mut s = Snapshot {
            cpu: Some(95.),
            ..Default::default()
        };
        record(&mut h, &s);
        for i in 0..40 {
            s.cpu = if i == 5 {
                None
            } else {
                Some(37. + (i % 2) as f32)
            };
            record(&mut h, &s);
        }
        assert_eq!(h.slots.len(), 40);
        assert_eq!(h.range(0), Some((37., 38.)));
        assert_eq!(h.range(1), None);
        assert_eq!(h.head, 0);
        assert_eq!(h.get(39, 0), None);
    }
    #[test]
    fn wrapped_trace_and_fill_stop_at_the_moving_dot() {
        let mut h = History::default();
        let mut s = Snapshot::default();
        for n in 0..SLOTS + 17 {
            s.liquid = Some(if n < SLOTS { 27. } else { 26. });
            record(&mut h, &s);
        }
        assert_eq!(h.range(1), Some((26., 27.)));
        assert_eq!(h.get(h.head + 1, 1), None);
        let card = Rect::from_min_size(pos2(20., 20.), vec2(220., 200.));
        let ctx = Context::default();
        theme(&ctx);
        for progress in [0., 0.5, 1.] {
            let mut out = ctx.run_ui(RawInput::default(), |ui| {
                chart(ui, card, &h, 1, MINT, "°C", progress);
            });
            out.textures_delta.clear();
            let dot = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Circle(d) if d.fill == TEXT => Some(d.center),
                    _ => None,
                })
                .expect("missing live dot");
            let mut traces = 0;
            let mut fills = 0;
            for shape in &out.shapes {
                match &shape.shape {
                    Shape::Path(path) => {
                        traces += 1;
                        assert_eq!(path.points.last(), Some(&dot));
                    }
                    Shape::Mesh(mesh) if mesh.vertices[0].pos != dot => {
                        // The glow starts at the dot, the area fill starts at the left.
                        fills += 1;
                        assert!(mesh.vertices.iter().all(|v| v.pos.x <= dot.x));
                    }
                    _ => {}
                }
            }
            assert_eq!((traces, fills), (1, 1));
        }
    }
    #[test]
    fn only_the_tip_advances_even_when_old_extrema_expire() {
        let mut h = History::default();
        let mut s = Snapshot {
            liquid: Some(31.),
            pump: Some(2200),
            gpu: Some(42.),
            ..Default::default()
        };
        let b = Rect::from_min_size(Pos2::ZERO, vec2(240., 80.));
        record(&mut h, &s);
        s.gpu = Some(47.);
        s.liquid = Some(29.);
        s.pump = Some(2240);
        record(&mut h, &s);
        let saved = h.axes;
        s.gpu = Some(43.);
        s.liquid = Some(32.);
        s.pump = Some(2180);
        record(&mut h, &s);

        let points = [1, 2, 3].map(|i| h.point(2, i, b));
        for _ in 0..40 {
            record(&mut h, &s);
        }
        assert_eq!(h.axes, saved);
        assert_eq!(h.head, 2);
        assert_eq!(points, [1, 2, 3].map(|i| h.point(2, i, b)));
        assert_eq!(h.range(3), Some((43., 43.)));
        assert!(h.point(3, 3, b).is_none());
    }
}
