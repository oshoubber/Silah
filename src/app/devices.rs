use super::*;
use crate::hardware;

pub(super) fn active(f: &Output) -> bool {
    // A connected hub reports all four physical headers, including empty sockets.
    matches!(f.id.as_str(), PUMP | P28) || f.rpm.is_some_and(|v| v > 0)
}
fn visible(s: &Snapshot, lighting: bool, all: bool) -> Vec<Output> {
    if lighting {
        s.lights
            .iter()
            .map(|(id, n)| Output {
                read_only: false,
                id: id.clone(),
                name: n.clone(),
                rpm: None,
            })
            .collect()
    } else {
        let mut items = Vec::new();
        let mut grouped = false;
        for f in s.fans.iter().filter(|f| all || active(f)) {
            if s.header_rpm.iter().any(Option::is_some)
                && f.read_only
                && HEADERS.contains(&f.id.as_str())
            {
                if !grouped {
                    items.push(Output {
                        id: RAD.into(),
                        name: "P28 radiator".into(),
                        rpm: s.header_rpm[0].or(s.header_rpm[1]),
                        read_only: true,
                    });
                    grouped = true;
                }
            } else {
                items.push(f.clone());
            }
        }
        items
    }
}
fn fan_mode(item: &Output, live: &State) -> String {
    if item.read_only {
        return "Motherboard".into();
    }
    if !live.automatic_cooling {
        return "Control off".into();
    }
    let f = live.output(&item.id);
    match f.mode {
        1 => format!("Fixed at {:.0}%", f.static_duty),
        2 => format!(
            "{} curve",
            ["Liquid", "CPU", "GPU"][f.source.min(2) as usize]
        ),
        _ => "Device default".into(),
    }
}
fn title<'a>(s: &'a State, item: &'a Output) -> &'a str {
    s.fan_aliases
        .get(&item.id)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(&item.name)
}
// Keep Apply next to the output it controls, even when the curve scrolls.
fn speed_heading(
    ui: &mut Ui,
    id: &str,
    draft: &State,
    live: &State,
    saved: &State,
    enabled: bool,
) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        section(
            ui,
            if id == RAD {
                "Control"
            } else {
                "Speed control"
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let hint = if draft.automatic_cooling != live.automatic_cooling {
                "Apply the fan control switch to all outputs and this speed to the selected output."
            } else if draft.output(id).mode == 2 {
                "Apply this output and the shared curve to all outputs using it."
            } else {
                "Use this speed now. Save keeps it in your profile."
            };
            clicked = ui
                .add_enabled_ui(enabled, |ui| primary(ui, "Apply"))
                .inner
                .on_hover_text(hint)
                .clicked();
            if draft.automatic_cooling != live.automatic_cooling {
                ui.colored_label(
                    GOLD,
                    if draft.automatic_cooling {
                        "Enable all assigned outputs"
                    } else {
                        "Release all outputs"
                    },
                );
            } else if !draft.same_speed(live, id) {
                ui.colored_label(
                    DIM,
                    if draft.same_speed(saved, id) {
                        "Saved · Not applied"
                    } else {
                        "Not applied"
                    },
                );
            } else if !draft.same_speed(saved, id) {
                ui.colored_label(BLUE, "Session only");
            }
        });
    });
    clicked
}
impl App {
    pub(super) fn devices(&mut self, ui: &mut Ui, lighting: bool) {
        let r = row(ui, ui.available_height().max(460.));
        let left = (r.width() * 0.285).clamp(267., 385.);
        let mut list = panel(ui, r.with_max_x(r.left() + left), 16., "device-list");
        let mut items = visible(&self.data, lighting, self.show_idle);
        if !lighting {
            items.sort_by_key(|f| !active(f));
        }
        let idle = if lighting {
            0
        } else {
            self.data.fans.iter().filter(|f| !active(f)).count()
        };
        let count = if lighting {
            items.len()
        } else {
            items.iter().filter(|f| active(f)).count()
        };
        let s = &self.cfg.state;
        let current = if lighting {
            &mut self.light
        } else {
            &mut self.fan
        };
        if !items.iter().any(|v| v.id == *current) {
            *current = items.first().map_or(String::new(), |v| v.id.clone());
            self.rename.clear();
        }
        list.horizontal(|ui| {
            ui.heading(if lighting {
                "Devices"
            } else {
                "Cooling outputs"
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(DIM, count.to_string());
            });
        });
        let space = list.available_rect_before_wrap();
        let mut outputs = split(&mut list, space, "outputs");
        ScrollArea::vertical()
            .id_salt("connections")
            .auto_shrink([false, false])
            .show(&mut outputs, |ui| {
                ui.set_width(ui.available_width());
                if r.height() < 530. {
                    ui.spacing_mut().item_spacing.y = 5.;
                }
                for i in 0..=items.len() {
                    if idle > 0 && i == count {
                        let b = row(ui, 36.);
                        let title = "Ports with no RPM";
                        let response = hit(ui, b, "idle-ports", title, self.show_idle);
                        highlight(ui, &response, false, 9);
                        if response.clicked() {
                            self.show_idle = !self.show_idle;
                        }
                        let pivot = b.left_center() + vec2(19., 0.);
                        let angle = ui
                            .ctx()
                            .animate_bool(response.id.with("open"), self.show_idle)
                            * std::f32::consts::FRAC_PI_2;
                        let dir = Vec2::angled(angle);
                        let side = dir.rot90();
                        ui.painter().add(Shape::line(
                            vec![
                                pivot - dir * 2. - side * 4.,
                                pivot + dir * 2.,
                                pivot - dir * 2. + side * 4.,
                            ],
                            (1.6, DIM),
                        ));
                        text(
                            ui.painter(),
                            b.left_center() + vec2(36., 0.),
                            title,
                            13.,
                            TEXT,
                        );
                        ui.painter().text(
                            b.right_center() - vec2(14., 0.),
                            Align2::RIGHT_CENTER,
                            idle.to_string(),
                            bold(13.),
                            DIM,
                        );
                        if !self.show_idle {
                            break;
                        }
                    }
                    let Some(item) = items.get(i) else { break };
                    let id = &item.id;
                    let name = title(s, item);
                    let selected = *id == *current;
                    let h = if r.height() < 530. { 56. } else { 66. };
                    let mut b = row(ui, h);
                    if i >= count {
                        b.min.x += 12.;
                    }
                    let resp = hit(ui, b, id, name, selected);
                    highlight(ui, &resp, selected, 12);
                    let p = ui
                        .painter()
                        .with_clip_rect(b.shrink(3.).intersect(ui.clip_rect()));
                    let c = if selected { BLUE } else { DIM };
                    let k = match id.as_str() {
                        PUMP | RING => 6,
                        STRIMER => 2,
                        _ => 1,
                    };
                    icon(&p, b.left_center() + vec2(24., 0.), k, c);
                    let msg = if lighting {
                        s.lighting_assignments
                            .get(id)
                            .map_or("Device default", |l| EFFECTS[l.effect.min(7) as usize])
                            .to_owned()
                    } else if item.id == RAD {
                        let labels = self
                            .data
                            .header_rpm
                            .map(|v| v.map_or("—".to_owned(), |x| x.to_string()));
                        format!("{}   /   {} RPM", labels[0], labels[1])
                    } else {
                        format!(
                            "{}   ·   {}",
                            item.rpm.map_or("No RPM".into(), |v| format!("{v} RPM")),
                            fan_mode(item, &self.live)
                        )
                    };
                    let name_layout = p.layout_no_wrap(name.into(), bold(14.), TEXT);
                    let name_pos = b.left_center() + vec2(46., -11.);
                    let title = if name_layout.size().x > b.width() - 54. {
                        let mut n = name.chars().take(22).collect::<String>();
                        n.push('…');
                        n
                    } else {
                        name.into()
                    };
                    p.text(
                        name_pos,
                        Align2::LEFT_CENTER,
                        title,
                        bold(14.),
                        if selected { BLUE } else { TEXT },
                    );
                    text(&p, b.left_center() + vec2(46., 11.), msg, 12.5, DIM);
                    if resp.on_hover_text(name).clicked() {
                        *current = id.clone();
                        self.rename.clear();
                    }
                }
            });
        let selected = items.iter().position(|v| v.id == *current);
        let main = r.with_min_x(r.left() + left + 16.);
        let Some(i) = selected else {
            let mut empty = panel(ui, main, 28., "empty");
            if idle > 0 {
                empty.heading("No active fan readings");
                sub(
                    &mut empty,
                    "Expand Ports with no RPM to inspect stopped fans and empty ports.",
                );
                return;
            }
            empty.heading("No devices detected");
            sub(
                &mut empty,
                if self.data.blocked {
                    "Exit the original Silah and reopen this build to connect."
                } else {
                    "Check the USB connection, then press F5 to rescan."
                },
            );
            return;
        };
        let active = items.remove(i);
        if lighting {
            self.lighting(ui, main, &active, &items)
        } else if active.id == RAD {
            self.radiator(ui, main)
        } else {
            self.cooling(ui, main, &active, &items)
        }
    }
    fn radiator(&mut self, ui: &mut Ui, r: Rect) {
        let top = r.with_max_y(r.top() + 125.);
        let mut header = panel(ui, top, 16., "radiator");
        header.spacing_mut().item_spacing.y = 6.;
        let s = &mut self.cfg.state;
        header.horizontal(|ui| {
            ui.heading("P28 radiator");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                control(ui, &mut s.automatic_cooling, "Fan control")
                    .on_hover_text("Allow Silah to control all assigned fan and pump speeds.");
            });
        });
        let ready = self.data.header_status.is_some();
        header.columns(2, |cols| {
            for (i, ui) in cols.iter_mut().enumerate() {
                let rpm = self.data.header_rpm[i];
                let mode = match self.data.header_status.map(|v| v[i]) {
                    Some(1) => "Board auto".into(),
                    Some(2) => "Board manual".into(),
                    Some(3) => "Control failed".into(),
                    Some(n @ 30..=100) => format!("Silah {n}%"),
                    _ => "Monitoring".into(),
                };
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 90.).max(135.));
                        section(ui, if i == 0 { "SYS_FAN1" } else { "SYS_FAN3" });
                        sub(
                            ui,
                            format!(
                                "{}   ·   {mode}",
                                rpm.map_or("—".into(), |n| format!("{n} RPM"))
                            ),
                        );
                    });
                    if enabled_button(ui, "Identify", ready && rpm.is_some() && self.armed)
                        .on_hover_text("Run just this header at full speed for five seconds")
                        .clicked()
                    {
                        runtime::request(Request::Control(Cmd::Identify(HEADERS[i].to_owned())));
                    }
                });
            }
        });
        let mut body = panel(
            ui,
            r.with_min_y(top.bottom() + 15.),
            18.,
            "radiator-settings",
        );
        if !ready {
            sub(
                &mut body,
                "Update the sensor in Settings to enable speed control.",
            );
            return;
        }
        let apply = speed_heading(
            &mut body,
            RAD,
            s,
            &self.live,
            &self.saved.state,
            self.armed || self.demo,
        );
        ScrollArea::vertical()
            .id_salt("paired")
            .show(&mut body, |ui| {
                ui.set_width(ui.available_width());
                if !s.automatic_cooling {
                    ui.colored_label(GOLD, "Fan control is off.");
                }
                segments(ui, &mut s.radiator_target, &["Both", "SYS_FAN1", "SYS_FAN3"]);
                segments(ui, &mut s.radiator.mode, &["Motherboard", "Fixed speed", "Temperature curve"]);
                match s.radiator.mode {
                    1 => slider(ui, "Fan speed", &mut s.radiator.static_duty, 30.0..=100., 1., "%"),
                    2 => curve_controls(ui, &mut s.radiator, &mut s.curve, &self.data),
                    _ => sub(ui, "Use Identify to hear which fans each header runs. Each test lasts five seconds."),
                }
            });
        if apply {
            self.apply_speed(RAD);
        }
    }
    fn cooling(&mut self, ui: &mut Ui, r: Rect, item: &Output, others: &[Output]) {
        let top = r.with_max_y(r.top() + 85.);
        let mut header = panel(ui, top, 19., "selected-fan");
        let id = &item.id;
        let s = &mut self.cfg.state;
        let mut f = s.fan_assignments.get(id).copied().unwrap_or_default();
        let original = f;
        let name = title(s, item).to_owned();
        header.horizontal(|ui| {
            let (b, _) = ui.allocate_exact_size(Vec2::splat(46.), Sense::hover());
            ui.painter().rect_filled(b, 13, SELECT);
            icon(
                ui.painter(),
                b.center(),
                if id == PUMP { 6 } else { 1 },
                BLUE,
            );
            let text_width = ui.available_width()
                - if item.read_only {
                    106.
                } else if id != PUMP && self.armed {
                    329.
                } else {
                    225.
                };
            let editing = self.rename == *id;
            let field = ui.scope_id().with(("fan-name", id));
            if editing {
                let mut alias = s.fan_aliases.get(id).cloned().unwrap_or_default();
                let edit = ui.add_sized(
                    [text_width, 34.],
                    TextEdit::singleline(&mut alias)
                        .id(field)
                        .font(bold(16.))
                        .char_limit(40)
                        .hint_text(&item.name),
                );
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    alias = ui
                        .data(|d| d.get_temp::<String>(field.with("before")))
                        .unwrap_or_default();
                    self.rename.clear();
                    edit.surrender_focus();
                } else if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.rename.clear();
                }
                if alias.trim().is_empty() {
                    s.fan_aliases.remove(id);
                } else {
                    s.fan_aliases.insert(id.clone(), alias);
                }
            } else {
                ui.vertical(|ui| {
                    ui.set_width(text_width);
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.add(Label::new(RichText::new(&name).font(bold(18.))).truncate())
                        .on_hover_text(&item.name);
                    sub(
                        ui,
                        item.rpm.map_or("No speed reading".into(), |v| {
                            format!("{v} RPM   ·   {}", fan_mode(item, &self.live))
                        }),
                    );
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !item.read_only {
                    control(ui, &mut s.automatic_cooling, "Fan control")
                        .on_hover_text("Allow Silah to control all assigned fan and pump speeds.");
                    if id != PUMP
                        && self.armed
                        && button(ui, "Identify")
                            .on_hover_text("Run at full speed for five seconds")
                            .clicked()
                    {
                        runtime::request(Request::Control(Cmd::Identify(id.clone())));
                    }
                }
                if button(ui, if editing { "Done" } else { "Rename" }).clicked() {
                    if editing {
                        self.rename.clear();
                        ui.memory_mut(|m| m.surrender_focus(field));
                    } else {
                        ui.data_mut(|d| {
                            d.insert_temp(
                                field.with("before"),
                                s.fan_aliases.get(id).cloned().unwrap_or_default(),
                            )
                        });
                        self.rename = id.clone();
                        ui.memory_mut(|m| m.request_focus(field));
                    }
                    ui.ctx().request_repaint();
                }
            });
        });
        let mut body = panel(ui, r.with_min_y(top.bottom() + 15.), 20., "speed");
        let apply = !item.read_only
            && speed_heading(
                &mut body,
                id,
                s,
                &self.live,
                &self.saved.state,
                self.armed || self.demo,
            );
        let scroll = ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("speed", id));
        scroll.show(&mut body, |ui| {
            ui.set_width(ui.available_width());
            if item.read_only {
                fixed_controls(
                    ui,
                    (r.height() - 184.).clamp(150., 320.),
                    item,
                    &mut f,
                    self.logo.as_ref().unwrap().id(),
                );
                return;
            }
            if !s.automatic_cooling {
                ui.colored_label(
                    GOLD,
                    "Fan control is off. Turn it on to use these settings.",
                );
            }
            segments(
                ui,
                &mut f.mode,
                &["Device default", "Fixed speed", "Temperature curve"],
            );
            if f.mode == 2 {
                curve_controls(ui, &mut f, &mut s.curve, &self.data);
            } else {
                let height = (r.height() - 272.).clamp(126., 242.);
                fixed_controls(ui, height, item, &mut f, self.logo.as_ref().unwrap().id());
            }
            if original != f {
                s.fan_assignments.insert(id.clone(), f);
            }
            if id.starts_with("hid:")
                && let Some((prefix, _)) = id.rsplit_once(':')
                && button(ui, "Copy to other ports")
                    .on_hover_text("Copy speed settings to the listed ports on this controller")
                    .clicked()
            {
                for o in others
                    .iter()
                    .filter(|o| o.id.rsplit_once(':').is_some_and(|(k, _)| k == prefix))
                {
                    s.fan_assignments.insert(o.id.clone(), f);
                }
            }
        });
        if apply {
            self.apply_speed(id);
        }
    }
    fn lighting(&mut self, ui: &mut Ui, r: Rect, item: &Output, others: &[Output]) {
        let s = &mut self.cfg.state;
        let id = &item.id;
        let mut l = s.lighting_assignments.get(id).cloned().unwrap_or_default();
        let mut enabled = s.lighting_assignments.contains_key(id);
        let top = r.with_max_y(r.top() + 77.);
        let mut header = panel(ui, top, 20., "selected-light");
        header.horizontal(|ui| {
            let w = ui.available_width() - if enabled { 283. } else { 176. };
            ui.allocate_ui_with_layout(vec2(w, 36.), Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(title(s, item)).font(bold(18.))).truncate())
                    .on_hover_text(&item.name);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                control(ui, &mut enabled, "Control lighting");
                if enabled
                    && !others.is_empty()
                    && button(ui, "Copy to all")
                        .on_hover_text("Use this effect on all detected lighting devices")
                        .clicked()
                {
                    for o in others {
                        s.lighting_assignments.insert(o.id.clone(), l.clone());
                    }
                }
            });
        });
        let section_r = r.with_min_y(top.bottom() + 16.);
        let left = section_r.with_max_x(section_r.left() + section_r.width() * 0.385);
        let mut preview = panel(ui, left, 20., "light-preview");
        let mut editor = panel(ui, section_r.with_min_x(left.right() + 16.), 18., "effects");
        let p = preview.max_rect();
        label(&preview, p.left_top() + vec2(0., 11.), "Preview", 17., TEXT);
        let effect = if enabled {
            EFFECTS[l.effect.min(7) as usize]
        } else {
            "Device default"
        };
        let motion = enabled && !matches!(l.effect, 1 | 7) && ui.style().animation_time > 0.;
        let play_id = ui.scope_id().with("play");
        let mut play = ui.data(|d| d.get_temp::<bool>(play_id)).unwrap_or(true);
        if motion {
            preview.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if button(ui, if play { "Pause" } else { "Play" }).clicked() {
                    play = !play;
                    ui.data_mut(|d| d.insert_temp(play_id, play));
                }
            });
        }
        let time_id = play_id.with("t");
        let t = if play
            && motion
            && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false))
            && ui.is_rect_visible(left)
        {
            // Share the foreground repaint requested by the background.
            let dt = ui.input(|i| i.unstable_dt.min(0.075));
            let t = ui.data(|d| d.get_temp::<f32>(time_id)).unwrap_or_default() + dt;
            ui.data_mut(|d| d.insert_temp(time_id, t));
            t
        } else {
            ui.data(|d| d.get_temp::<f32>(time_id)).unwrap_or(0.)
        };
        let picture = p.shrink2(vec2(0., 45.));
        if id == RING {
            hardware::pump(
                &preview,
                picture,
                self.logo.as_ref().unwrap().id(),
                enabled.then_some(&l),
                t,
            );
        } else {
            hardware::device(&preview, picture, enabled.then_some(&l), t, id == STRIMER);
        }
        ui.painter().text(
            p.center_bottom() - vec2(0., 23.),
            Align2::CENTER_CENTER,
            effect,
            bold(17.),
            if enabled { BLUE } else { DIM },
        );
        if !enabled {
            editor.heading("Device lighting");
            sub(
                &mut editor,
                "Turn on Control lighting to choose an effect for this device.",
            );
            s.lighting_assignments.remove(id);
            return;
        }
        ScrollArea::vertical()
            .id_salt(("effects", id))
            .auto_shrink([false, false])
            .show(&mut editor, |ui| {
                ui.set_width(ui.available_width());
                if section_r.height() < 434. {
                    ui.spacing_mut().item_spacing.y = 5.;
                }
                section(ui, "Effect");
                let wide = ui.available_width() > 392.;
                for j in 0..2 {
                    let row = row(
                        ui,
                        if section_r.height() < 434. {
                            47.
                        } else if wide {
                            62.
                        } else {
                            51.
                        },
                    );
                    let w = (row.width() - 21.) / 4.;
                    for i in 0..4 {
                        let n = j * 4 + i;
                        let name = EFFECTS[n];
                        let b = Rect::from_min_size(
                            row.min + vec2((w + 7.) * i as f32, 0.),
                            vec2(w, row.height()),
                        );
                        let on = n == l.effect as usize;
                        let response = hit(ui, b, name, name, on);
                        highlight(ui, &response, on, 10);
                        if response.clicked() {
                            l.effect = n as u8;
                        }
                        swatch(ui.painter(), b, n, &l);
                        ui.painter().text(
                            b.center_bottom() - vec2(0., row.height() * 0.28),
                            Align2::CENTER_CENTER,
                            name,
                            bold(if wide { 13. } else { 11. }),
                            if on { BLUE } else { TEXT },
                        );
                    }
                }
                if l.effect == 7 {
                    sub(ui, "Turns off the LEDs on this device.");
                    return;
                }
                ui.add_space(5.);
                if matches!(l.effect, 1 | 2) {
                    ui.horizontal(|ui| {
                        section(ui, "Color");
                        color(ui, &mut l.color, false);
                    });
                }
                slider(ui, "Brightness", &mut l.brightness, 0..=100, 1., "%");
                if l.effect != 1 {
                    slider(ui, "Speed", &mut l.speed, 1..=5, 1., " / 5");
                }
                if matches!(l.effect, 0 | 4..=6) {
                    section(ui, "Direction");
                    // The rainbow phase runs opposite to the meteor and runway phases.
                    match (id.as_str(), l.effect) {
                        (RING, 0) => segmented(
                            ui,
                            &mut l.direction,
                            &["Counterclockwise", "Clockwise"],
                            &[11, 12],
                        ),
                        (RING, 4 | 5) => segmented(
                            ui,
                            &mut l.direction,
                            &["Clockwise", "Counterclockwise"],
                            &[12, 11],
                        ),
                        _ => segments(ui, &mut l.direction, &["→   Forward", "←   Reverse"]),
                    }
                }
            });
        s.lighting_assignments.insert(id.clone(), l);
    }
}
fn curve_controls(ui: &mut Ui, f: &mut Fan, points: &mut Vec<Point>, data: &Snapshot) {
    ui.horizontal(|ui| {
        section(ui, "Temperature source");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut group = split(
                ui,
                Rect::from_min_size(ui.max_rect().right_top() - vec2(294., 0.), vec2(294., 39.)),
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
    curve(ui, points, data.temp(f.source));
    ui.horizontal_wrapped(|ui| {
        sub(ui, "Shared curve   ·   Drag points to adjust speed");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, "+  Add point").clicked() {
                insert_point(points);
            }
            if button(ui, "Reset").clicked() {
                *points = balanced();
            }
        });
    });
}
fn fixed_controls(ui: &mut Ui, height: f32, item: &Output, f: &mut Fan, logo: TextureId) {
    let b = row(ui, height);
    let mut target = split(
        ui,
        Rect::from_min_max(
            pos2(b.left() + b.width() * 0.36, b.center().y - 62.),
            b.max - vec2(24., 0.),
        ),
        "fixed",
    );
    let rotor = b.with_max_x(b.left() + b.width() * 0.33);
    if item.id == PUMP {
        hardware::pump(ui, rotor, logo, None, 0.);
    } else {
        let phase = if item.rpm.is_some_and(|v| v > 0) {
            crate::glass::time(ui) * 0.75
        } else {
            0.
        };
        hardware::device(ui, rotor, None, phase, false);
    }
    if item.read_only {
        target.heading(format!("{} RPM", item.rpm.unwrap_or_default()));
        sub(&mut target, &item.name);
        sub(
            &mut target,
            "Silah is monitoring this header. The motherboard controls its speed.",
        );
    } else if f.mode == 1 {
        slider(
            &mut target,
            if item.id == PUMP {
                "Pump speed"
            } else {
                "Fan speed"
            },
            &mut f.static_duty,
            20.0..=100.,
            1.,
            "%",
        );
        if item.id == PUMP {
            target.colored_label(
                BLUE,
                format!(
                    "Target   ·   {:.0} RPM",
                    crate::usb::pump_target(f.static_duty)
                ),
            );
        }
        sub(&mut target, "Keeps this speed regardless of temperature.");
    } else {
        target.heading("Controlled by the device");
        sub(&mut target, "Silah leaves the speed setting unchanged.");
    }
}
fn swatch(p: &Painter, r: Rect, n: usize, l: &Light) {
    let mid = r.center_top() + vec2(0., r.height() * 0.32);
    match n {
        0 => {
            let arch = |v: f32| {
                mid + vec2(
                    (v - 0.5) * r.width().min(102.) * 0.52,
                    4. - (v * std::f32::consts::PI).sin() * 9.,
                )
            };
            for j in 0..36 {
                let v = j as f32 / 36.;
                let ink: Color32 = ecolor::Hsva::new(0.81 * v, 0.78, 1., 1.).into();
                p.line_segment([arch(v), arch(v + 1. / 36.)], (3.8, ink));
            }
            return;
        }
        3 => {
            for i in 0..36 {
                let v = i as f32 / 36.;
                let ring = |v: f32| mid + Vec2::angled(std::f32::consts::TAU * v) * 7.;
                let ink: Color32 = ecolor::Hsva::new(v, 0.78, 1., 1.).into();
                p.line_segment([ring(v), ring(v + 1. / 36.)], (3.4, ink));
            }
            return;
        }
        5 => {
            for j in 0..4 {
                let a = mid + vec2((j as f32 - 1.5) * 10., 0.);
                let color = BLUE
                    .lerp_to_gamma(MINT, j as f32 / 3.)
                    .gamma_multiply(0.30 + 0.23 * j as f32);
                p.add(Shape::line(
                    vec![a + vec2(-3., -5.), a + vec2(2., 0.), a + vec2(-3., 5.)],
                    (2.8, color),
                ));
            }
            return;
        }
        _ => {}
    }
    let mut demo = l.clone();
    demo.effect = n as u8;
    demo.brightness = 100;
    demo.speed = 3;
    demo.direction = 0;
    let colors = hardware::colors(&demo, 1.);
    for i in 0..=12 {
        let v = i as f32 / 12.;
        let color = match n {
            2 => colors[0].gamma_multiply((v * std::f32::consts::PI).sin().max(0.)),
            4 => BLUE.gamma_multiply(v * v),
            7 => DIM.gamma_multiply(0.32),
            _ => colors[i * 44 / 12],
        };
        let pt = mid
            + vec2(
                (v - 0.5) * r.width() * 0.55,
                if n == 6 {
                    (v * std::f32::consts::TAU).sin() * 3.
                } else {
                    0.
                },
            );
        p.circle_filled(pt, 5.5, color.gamma_multiply(0.10));
        p.circle_filled(pt, 2.2, color);
    }
}
fn insert_point(points: &mut Vec<Point>) {
    if let Some((i, p)) = points.windows(2).enumerate().max_by(|(_, a), (_, b)| {
        (a[1].temperature - a[0].temperature).total_cmp(&(b[1].temperature - b[0].temperature))
    }) && p[1].temperature - p[0].temperature >= 2.
    {
        let mid = Point {
            temperature: ((p[0].temperature + p[1].temperature) * 0.5).round(),
            duty: ((p[0].duty + p[1].duty) * 0.5).round(),
        };
        points.insert(i + 1, mid);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_headers_stay_reachable_without_listing_missing_devices() {
        let mut s = Snapshot::default();
        s.fans.push(Output {
            id: "hid:hub:4".into(),
            ..Default::default()
        });
        s.fans.push(Output {
            id: PUMP.into(),
            ..Default::default()
        });
        assert_eq!(visible(&s, false, false).len(), 1);
        assert_eq!(visible(&s, false, true).len(), 2);
        assert!(visible(&s, true, true).is_empty());
    }
}
