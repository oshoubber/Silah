use super::*;
use crate::model::Widget as Design;
#[cfg(test)]
mod tests;

struct Cached {
    spec: Design,
    family: String,
    sample: u64,
    readings: [Option<i32>; 3],
    texture: TextureHandle,
}

#[derive(Default)]
pub(super) struct Editor {
    open: bool,
    save: Option<String>,
    deleting: Option<usize>,
    selected: usize,
    count: u8,
    category: u8,
    clock_layout: u8,
    textures: BTreeMap<usize, Cached>,
}

impl Editor {
    pub(super) fn open_gallery(&mut self) {
        self.open = true;
        self.count = 2;
    }
    pub(super) fn prune(&mut self, scene: &Scene) {
        self.textures.retain(|&i, _| {
            if i >= usize::MAX - 3 {
                self.open
            } else {
                scene.layers.get(i).is_some_and(|l| l.kind == WIDGET)
            }
        });
    }
    pub(super) fn paint(
        &mut self,
        p: &Painter,
        id: usize,
        bounds: Rect,
        spec: &Design,
        font: &str,
        data: &Snapshot,
    ) {
        if spec.widget_opacity == 0 || !p.clip_rect().intersects(bounds) {
            return;
        }
        // Match the displayed zero-decimal text, including exactly half a degree.
        let readings = data
            .temperatures()
            .map(|v| v.map(|t| t.round_ties_even() as i32));
        let sample = if spec.is_clock() {
            u64::from(local_minute())
        } else {
            data.sample
        };
        // Scale and opacity are applied to the cached texture while drawing.
        if let Some(entry) = self.textures.get_mut(&id) {
            entry.spec.scale = spec.scale;
            entry.spec.widget_opacity = spec.widget_opacity;
        }
        if !self.textures.get(&id).is_some_and(|entry| {
            entry.spec == *spec
                && entry.family == font
                && if spec.style == PULSE || spec.is_clock() {
                    entry.sample == sample
                } else {
                    spec.slots.iter().all(|slot| {
                        let i = slot.sensor as usize;
                        entry.readings[i] == readings[i]
                    })
                }
        }) {
            let Ok(img) = media::widget_texture(spec, font, data, media::WIDGET_PREVIEW_SCALE)
            else {
                p.text(
                    bounds.center(),
                    Align2::CENTER_CENTER,
                    "Preview unavailable",
                    bold(12.),
                    DIM,
                );
                return;
            };
            let image = ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                img.as_raw(),
            );
            let texture = p.ctx().load_texture(
                "Widget",
                image,
                TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear)),
            );
            self.textures.insert(
                id,
                Cached {
                    spec: spec.clone(),
                    family: font.into(),
                    sample,
                    readings,
                    texture,
                },
            );
        }
        p.image(
            self.textures[&id].texture.id(),
            bounds,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::from_white_alpha(spec.alpha()),
        );
    }

    fn gallery(
        &mut self,
        ui: &mut Ui,
        library: &mut Vec<WidgetTemplate>,
        data: &Snapshot,
    ) -> Option<WidgetTemplate> {
        let mut picked = None;
        ui.set_width((ui.ctx().content_rect().width() - 90.).clamp(420., 660.));
        ui.horizontal(|ui| {
            ui.heading("Widgets");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.), Sense::hover());
                let close = hit(ui, rect, "close", "Close widgets", false);
                highlight(ui, &close, false, 8);
                icon(
                    ui.painter(),
                    rect.center(),
                    10,
                    TEXT.lerp_to_gamma(BLUE, hover(ui, &close)),
                );
                if close.clicked() {
                    ui.close();
                }
            });
        });
        let bar = row(ui, 39.);
        let divide = bar.left() + bar.width() * 0.42;
        segments(
            &mut split(ui, bar.with_max_x(divide - 5.), "category"),
            &mut self.category,
            &["Sensors", "Clocks"],
        );
        let mut options = split(ui, bar.with_min_x(divide + 5.), "options");
        let clocks = self.category == 1;
        if clocks {
            segments(
                &mut options,
                &mut self.clock_layout,
                &["Horizontal", "Vertical"],
            );
        } else {
            segments(&mut options, &mut self.count, &["Single", "Pair", "Trio"]);
        }
        let height = (ui.ctx().content_rect().height() - 300.).clamp(208., 335.);
        let columns = if clocks { 3 } else { 4 };
        let space = ui.available_width() / columns as f32 - 28.;
        let fit = ((height - 70.) / Design::new(RELIC, self.count as usize + 1).size().1)
            .min(space / 94.);
        ui.columns(columns, |cols| {
            for (i, ui) in cols.iter_mut().enumerate() {
                let style = if clocks { FLIP as usize + i } else { i };
                let mut w = Design::new(style as u8, self.count as usize + 1);
                if clocks {
                    w.layout = self.clock_layout;
                }
                let r = row(ui, height);
                let resp = hit(ui, r, ("widget", style), STYLES[style], false);
                let hot = hover(ui, &resp);
                ui.painter().rect_filled(
                    r,
                    12,
                    Color32::from_rgb(19, 26, 34).lerp_to_gamma(SELECT, hot * 0.68),
                );
                ui.painter().rect_stroke(
                    r,
                    12,
                    (1., LINE.lerp_to_gamma(BLUE, hot)),
                    StrokeKind::Inside,
                );
                let (width, h) = w.size();
                let fit = if clocks {
                    ((height - 70.) / h).min(space / width)
                } else {
                    fit
                };
                let dst = Rect::from_center_size(
                    r.center() - vec2(0., 23. + hot * 2.),
                    vec2(width, h) * fit,
                );
                self.paint(
                    ui.painter(),
                    usize::MAX - i,
                    dst,
                    &w,
                    Design::font(style as u8),
                    data,
                );
                let name = r.center_bottom() - vec2(0., 36.);
                ui.painter().text(
                    name,
                    Align2::CENTER_CENTER,
                    STYLES[style],
                    bold(15.),
                    TEXT.lerp_to_gamma(BLUE, hot),
                );
                ui.painter().text(
                    name + vec2(0., 19.),
                    Align2::CENTER_CENTER,
                    [
                        "Gilded frame",
                        "Minimal rail",
                        "Dials",
                        "30 s trends",
                        "Split panels",
                        "Progress rings",
                        "Gold filigree",
                    ][style],
                    FontId::proportional(12.),
                    DIM,
                );
                if resp.clicked() {
                    picked = Some(WidgetTemplate {
                        name: STYLES[style].into(),
                        scene: Scene {
                            layers: vec![Layer::new_widget(w)],
                            ..Default::default()
                        },
                    });
                }
            }
        });
        if !library.is_empty() {
            ui.separator();
            section(ui, "My widgets");
            let mut remove = None;
            ScrollArea::vertical()
                .id_salt("my-widgets")
                .max_height(86.)
                .show(ui, |ui| {
                    for (i, item) in library.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                if self.deleting == Some(i) {
                                    if button(ui, "Delete").clicked() {
                                        remove = Some(i);
                                    }
                                    if button(ui, "Cancel").clicked() {
                                        self.deleting = None;
                                    }
                                    ui.add(Label::new(format!("Remove {}?", item.name)).truncate());
                                } else {
                                    let (rect, _) = ui.allocate_exact_size(
                                        vec2(ui.available_width() - 57., 32.),
                                        Sense::hover(),
                                    );
                                    let choose = hit(ui, rect, "insert", &item.name, false);
                                    highlight(ui, &choose, false, 7);
                                    let painter =
                                        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                    icon(&painter, rect.left_center() + vec2(17., 0.), 0, BLUE);
                                    painter.text(
                                        rect.left_center() + vec2(36., 0.),
                                        Align2::LEFT_CENTER,
                                        &item.name,
                                        bold(14.),
                                        TEXT,
                                    );
                                    if choose.clicked() {
                                        picked = Some(item.clone());
                                    }
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::splat(30.), Sense::hover());
                                    let delete = hit(ui, r, "delete", "Delete widget", false);
                                    highlight(ui, &delete, false, 7);
                                    icon(
                                        ui.painter(),
                                        r.center(),
                                        21,
                                        DIM.lerp_to_gamma(TEXT, hover(ui, &delete)),
                                    );
                                    if delete.on_hover_text("Delete widget").clicked() {
                                        self.deleting = Some(i);
                                    }
                                }
                            });
                        });
                    }
                });
            if let Some(i) = remove {
                library.remove(i);
                self.deleting = None;
            }
        }
        picked
    }
}

impl Studio {
    pub(crate) fn widget_modal_open(&self) -> bool {
        self.widgets.open || self.widgets.save.is_some()
    }

    pub(crate) fn capture_widgets(&mut self, scene: &mut Scene, gallery: bool) {
        scene.layers = (RELIC..=PULSE)
            .map(|style| {
                let mut layer = Layer::new_widget(Design::new(style, 3));
                layer.x = 90. + style as f32 * 532.;
                layer
            })
            .collect();
        self.selection = BTreeSet::from([0]);
        if gallery {
            self.widgets.open_gallery();
        }
    }

    fn insert_widget(&mut self, scene: &mut Scene, template: WidgetTemplate) {
        let mut layers = template.scene.layers;
        if layers.is_empty() {
            return;
        }
        let mut names: BTreeSet<_> = scene.layers.iter().map(|l| l.name.clone()).collect();
        let mut groups: BTreeSet<_> = scene
            .layers
            .iter()
            .filter_map(|l| l.group_name.clone())
            .collect();
        let group = (layers.len() > 1).then(|| {
            if groups.contains(&template.name) {
                numbered_copy(&template.name, &mut groups)
            } else {
                template.name.clone()
            }
        });
        if let Some(name) = &group {
            self.collapsed.remove(name);
        }
        for l in &mut layers {
            if !names.insert(l.name.clone()) {
                l.name = numbered_copy(&l.name, &mut names);
            }
            l.group_name.clone_from(&group);
        }
        self.widgets.selected = 0;
        self.selection = (0..layers.len()).collect();
        scene.layers.splice(0..0, layers);
    }

    pub(super) fn save_widget_button(&mut self, ui: &mut Ui, scene: &Scene) {
        if button(ui, "Save as widget").clicked() {
            let layer = &scene.layers[*self.selection.first().unwrap()];
            self.widgets.save = Some(if self.selection.len() > 1 {
                layer.group_name.clone().unwrap_or_default()
            } else {
                layer.name.clone()
            });
        }
    }

    pub(super) fn widget_dialog(
        &mut self,
        ctx: &Context,
        scene: &mut Scene,
        library: &mut Vec<WidgetTemplate>,
        data: &Snapshot,
    ) {
        if !self.widget_modal_open() {
            return;
        }
        let mut picked = None;
        let dialog = Modal::new(Id::unique("widget-gallery"))
            .frame(menu_frame().inner_margin(18))
            .backdrop_color(Color32::from_black_alpha(135))
            .show(ctx, |ui| {
                if let Some(name) = &mut self.widgets.save {
                    ui.set_width(320.);
                    ui.heading("Save as widget");
                    sub(ui, "Widget name");
                    let edit = ui.add(
                        TextEdit::singleline(name)
                            .desired_width(f32::INFINITY)
                            .char_limit(40),
                    );
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let name = name.trim();
                    let duplicate = library
                        .iter()
                        .any(|t| t.name.to_lowercase() == name.to_lowercase());
                    let valid = !duplicate && !name.is_empty() && !self.selection.is_empty();
                    if duplicate {
                        sub(ui, "Choose a different name.");
                    }
                    ui.horizontal(|ui| {
                        if (enabled_button(ui, "Save widget", valid).clicked() || enter) && valid {
                            let mut layers: Vec<_> = self
                                .selection
                                .iter()
                                .map(|&i| scene.layers[i].clone())
                                .collect();
                            if layers.len() == 1 {
                                layers[0].name = name.to_owned();
                            }
                            library.push(WidgetTemplate {
                                name: name.into(),
                                scene: Scene {
                                    layers,
                                    ..Default::default()
                                },
                            });
                            ui.close();
                        }
                        if button(ui, "Cancel").clicked() {
                            ui.close();
                        }
                    });
                } else {
                    picked = self.widgets.gallery(ui, library, data);
                }
            });
        if dialog.should_close() || picked.is_some() {
            self.widgets.open = false;
            self.widgets.save = None;
            self.widgets.deleting = None;
            ctx.request_repaint();
        }
        if let Some(item) = picked {
            self.insert_widget(scene, item);
        }
    }

    fn separate_widget(&mut self, scene: &mut Scene, i: usize) {
        let layer = &scene.layers[i];
        let Some(spec) = layer.widget.as_deref() else {
            return;
        };
        let (width, height) = spec.size();
        let mut names = scene
            .layers
            .iter()
            .map(|l| l.name.clone())
            .collect::<BTreeSet<_>>();
        let mut parts = Vec::new();
        for (index, slot) in spec.slots.iter().enumerate() {
            let (cx, cy) = spec.center(index);
            let mut part = layer.clone();
            let single = part.widget.as_mut().unwrap();
            single.slots = vec![slot.clone()];
            single.layout = 0;
            // The caps of a standalone frame need their own room.
            let (w, h) = single.size();
            let (cols, rows) = spec.grid();
            if cols > 1 {
                single.scale = single.scale.min(spec.pitch() / w * spec.scale);
            }
            if rows > 1 {
                single.scale = single.scale.min(spec.pitch() / h * spec.scale);
            }
            part.fit_widget();
            part.x = layer.x + cx / width * layer.width - part.width / 2.;
            part.y = layer.y + cy / height * layer.height - part.height / 2.;
            part.keep_widget_visible();
            part.name = format!(
                "{} {}",
                STYLES[spec.style as usize], SENSORS[slot.sensor as usize]
            );
            if !names.insert(part.name.clone()) {
                part.name = numbered_copy(&part.name, &mut names);
            }
            part.group_name = None;
            parts.push(part);
        }
        self.selection = (i..i + parts.len()).collect();
        scene.layers.splice(i..=i, parts);
    }

    pub(super) fn widget_inspector(&mut self, ui: &mut Ui, scene: &mut Scene, i: usize) {
        let layer = &mut scene.layers[i];
        let Some(spec) = layer.widget.as_deref_mut() else {
            return;
        };
        let old = (layer.width, layer.height);
        section(ui, "Style");
        let clock = spec.is_clock();
        let base = if clock { FLIP } else { 0 };
        let mut style = spec.style - base;
        segments(
            ui,
            &mut style,
            if clock {
                &STYLES[FLIP as usize..]
            } else {
                &STYLES[..FLIP as usize]
            },
        );
        let style = style + base;
        if style != spec.style {
            if layer.font_family == Design::font(spec.style) {
                layer.font_family = Design::font(style).into();
            }
            if layer.name == STYLES[spec.style as usize] {
                layer.name = STYLES[style as usize].into();
            }
            spec.restyle(style);
        }
        if clock {
            section(ui, "Layout");
            segments(ui, &mut spec.layout, &["Horizontal", "Vertical"]);
            section(ui, "Format");
            let mut format = u8::from(spec.clock_24h);
            segments(ui, &mut format, &["12 hour", "24 hour"]);
            spec.clock_24h = format == 1;
            color(ui, &mut spec.slots[0].accent, false);
        } else {
            if spec.slots.len() > 1 {
                section(ui, "Layout");
                segments(ui, &mut spec.layout, &["Column", "Row", "Grid"]);
            }
            let selected = &mut self.widgets.selected;
            *selected = (*selected).min(spec.slots.len() - 1);
            ui.horizontal(|ui| {
                section(ui, "Readings");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if enabled_button(ui, "+ Add", spec.slots.len() < MAX_SLOTS).clicked() {
                        *selected = spec.slots.len();
                        let sensor = (0..3)
                            .find(|&s| spec.slots.iter().all(|slot| slot.sensor != s))
                            .unwrap_or((*selected % 3) as u8);
                        spec.slots.push(Slot::new(sensor, spec.style));
                    }
                });
            });
            for (index, slot) in spec.slots.iter().enumerate() {
                let rect = row(ui, 29.);
                let name = SENSORS[slot.sensor as usize];
                let res = hit(ui, rect, ("slot", index), name, *selected == index);
                highlight(ui, &res, *selected == index, 7);
                let [r, g, b, _] = rgba(&slot.accent);
                icon(
                    ui.painter(),
                    rect.left_center() + vec2(17., 0.),
                    [5, 6, 7][slot.sensor as usize],
                    Color32::from_rgb(r, g, b),
                );
                label(ui, rect.left_center() + vec2(36., 0.), name, 13., TEXT);
                if res.clicked() {
                    *selected = index;
                }
            }
            if spec.slots.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    if enabled_button(ui, "Up", *selected > 0).clicked() {
                        spec.slots.swap(*selected, *selected - 1);
                        *selected -= 1;
                    }
                    if enabled_button(ui, "Down", *selected + 1 < spec.slots.len()).clicked() {
                        spec.slots.swap(*selected, *selected + 1);
                        *selected += 1;
                    }
                    if button(ui, "Remove").clicked() {
                        spec.slots.remove(*selected);
                        *selected = (*selected).min(spec.slots.len() - 1);
                    }
                });
            }
            let slot = &mut spec.slots[*selected];
            ui.separator();
            section(ui, "Sensor");
            let mut sensor = slot.sensor;
            segments(ui, &mut sensor, &SENSORS);
            if sensor != slot.sensor {
                if slot.accent == Slot::new(slot.sensor, spec.style).accent {
                    slot.accent = Slot::new(sensor, spec.style).accent;
                }
                slot.sensor = sensor;
            }
            color(ui, &mut slot.accent, false);
            if style == ORBIT {
                slider(ui, "Dial maximum", &mut slot.limit, 30..=125, 1., " °C");
            }
        }
        ui.separator();
        let max = spec.max_scale();
        slider(ui, "Scale", &mut spec.scale, 0.75..=max, 0.01, "×");
        slider(ui, "Opacity", &mut spec.widget_opacity, 0..=100, 1., "%");
        slider(ui, "Background", &mut spec.opacity, 0..=100, 1., "%");
        if spec.slots.len() > 1 {
            slider(ui, "Spacing", &mut spec.gap, 0..=48, 1., "");
        }
        if style == PULSE {
            slider(ui, "History", &mut spec.seconds, 5..=60, 1., " s");
        }
        if !clock {
            section(ui, "Sensor label");
            let mut label = u8::from(spec.icons) | (u8::from(spec.labels) << 1);
            segments(ui, &mut label, &["None", "Icon", "Text", "Both"]);
            spec.icons = label & 1 != 0;
            spec.labels = label & 2 != 0;
            section(ui, "Units");
            segments(ui, &mut spec.units, &["°", "°C", "None"]);
        }
        section(ui, "Value typeface");
        self.typeface.show(ui, i, &mut layer.font_family);
        let multiple = spec.slots.len() > 1;
        layer.fit_widget();
        if old != (layer.width, layer.height) {
            layer.x += (old.0 - layer.width) / 2.;
            layer.y += (old.1 - layer.height) / 2.;
            layer.keep_widget_visible();
        }
        position_fields(ui, layer);
        ui.separator();
        self.save_widget_button(ui, scene);
        if multiple && button(ui, "Ungroup into layers").clicked() {
            self.separate_widget(scene, i);
        }
    }
}
