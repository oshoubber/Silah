use crate::model::Scene;
use crate::{media, model::*, platform, theme::*};
use eframe::egui::*;
mod typeface;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
};
#[derive(Clone)]
struct DraggedLayers(BTreeSet<usize>);

fn move_layers(
    layers: &mut Vec<Layer>,
    selection: &BTreeSet<usize>,
    slot: usize,
) -> BTreeSet<usize> {
    if selection.is_empty()
        || selection.last().is_some_and(|&i| i >= layers.len())
        || slot > layers.len()
    {
        return selection.clone();
    }
    let at = slot - selection.range(..slot).count();
    let mut moved: Vec<_> = selection.iter().rev().map(|&i| layers.remove(i)).collect();
    moved.reverse();
    layers.splice(at..at, moved);
    (at..at + selection.len()).collect()
}

type Preview = Receiver<(Layer, Result<ColorImage, String>)>;
#[derive(Default)]
pub struct Studio {
    pub jog: (u8, u8),
    selection: BTreeSet<usize>,
    undo: VecDeque<Scene>,
    redo: Vec<Scene>,
    baseline: Option<Scene>,
    last_drag: bool,
    last_zoom: Option<(usize, f64)>,
    single_side: Option<(usize, u8)>,
    textures: BTreeMap<String, Option<TextureHandle>>,
    pending: Option<Preview>,
    typeface: typeface::Picker,
    labels: BTreeMap<usize, typeface::Preview>,
}
fn key(l: &Layer) -> String {
    let path = l.path().unwrap_or_default();
    if l.kind == 6 {
        format!("svg|{}|{}|{}|{path}", l.width, l.height, l.color)
    } else {
        format!("media|{path}")
    }
}
// A viewport in source coordinates. Pan can reveal space outside the image.
fn media_uv(l: &Layer, src: Vec2) -> Rect {
    if l.kind != 7 {
        return Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    }
    let [x, y] = media::crop(l, src.x as u32, src.y as u32);
    Rect::from_min_size(
        pos2(x.start as f32, y.start as f32),
        vec2(x.span as f32, y.span as f32),
    )
}
fn media_rect(l: &Layer, src: Vec2, bounds: Rect) -> (Rect, Rect) {
    let uv = media_uv(l, src);
    let clipped = uv.intersect(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
    let size = bounds.size() / uv.size();
    (
        Rect::from_min_size(
            bounds.min + (clipped.min - uv.min) * size,
            clipped.size() * size,
        ),
        clipped,
    )
}
fn pan(l: &mut Layer, src: Vec2, d: Vec2) {
    if d == Vec2::ZERO {
        return;
    }
    let uv = media_uv(l, src);
    let delta = d / vec2(l.region().1 as f32, 1080.) * uv.size();
    let center = uv.center() - delta;
    l.media_free_pan = true;
    l.media_offset_x = (2. * f64::from(center.x) - 1.).clamp(-1., 1.);
    l.media_offset_y = (2. * f64::from(center.y) - 1.).clamp(-1., 1.);
}
fn center_media(l: &mut Layer) {
    l.media_offset_x = 0.;
    l.media_offset_y = 0.;
    l.media_free_pan = false;
}
fn zoom_at(l: &mut Layer, src: Option<Vec2>, anchor: Vec2, steps: f64) -> bool {
    let factor = 1.08_f64.powf(steps);
    match l.kind {
        7 => {}
        4..=6 => {
            let width = (l.width * factor as f32).clamp(1., 4576.);
            let height = (l.height * factor as f32).clamp(1., 2160.);
            if (l.width, l.height) == (width, height) {
                return false;
            }
            l.x = (l.x + (l.width - width) * 0.5).clamp(-width + 1., 2287.);
            l.y = (l.y + (l.height - height) * 0.5).clamp(-height + 1., 1079.);
            l.width = width;
            l.height = height;
            return true;
        }
        _ => {
            let size = (l.font_size * factor as f32).clamp(4., 600.);
            let changed = l.font_size != size;
            l.font_size = size;
            return changed;
        }
    }
    let zoom = (l.media_zoom * factor).clamp(1., 20.);
    if zoom == l.media_zoom {
        return false;
    }
    let Some(src) = src else {
        // The first frame may still be decoding. Keep the current pan.
        l.media_zoom = zoom;
        return true;
    };
    let old = media_uv(l, src).size();
    l.media_zoom = zoom;
    let new = media_uv(l, src).size();
    // Preserve the source pixel under the pointer. Offsets are normalized
    // against the unused part of each axis, which changes with the crop.
    let offset = |value: f64, from: f32, to: f32, at: f32| {
        let (from, to) = (f64::from(from), f64::from(to));
        if l.media_free_pan {
            return (value + (from - to) * (2. * f64::from(at) - 1.)).clamp(-1., 1.);
        }
        if to >= 1. - 1e-6 {
            return 0.;
        }
        (((1. - from) * value + (from - to) * (2. * f64::from(at) - 1.)) / (1. - to)).clamp(-1., 1.)
    };
    l.media_offset_x = offset(l.media_offset_x, old.x, new.x, anchor.x);
    l.media_offset_y = offset(l.media_offset_y, old.y, new.y, anchor.y);
    true
}

fn wheel_steps(input: &InputState) -> Option<f64> {
    if input.pointer.any_down() {
        return None;
    }
    // Use only this frame's events. A scroll tail from the layer list
    // must not zoom media when the pointer crosses onto the canvas.
    let steps: f64 = input
        .events
        .iter()
        .map(|event| match event {
            Event::MouseWheel { unit, delta, .. } => {
                let y = f64::from(delta.y);
                match unit {
                    MouseWheelUnit::Line => y,
                    MouseWheelUnit::Point => y / 40.,
                    MouseWheelUnit::Page => y * 5.,
                }
            }
            _ => 0.,
        })
        .sum();
    (steps != 0. && steps.is_finite()).then_some(steps)
}

fn region(l: &Layer) -> [f32; 4] {
    if l.kind == 7 {
        let (x, w) = l.region();
        [x as f32, 0., w as f32, 1080.]
    } else {
        [l.x, l.y, l.width, l.height]
    }
}
fn layer_icon(kind: u8) -> usize {
    [16, 5, 7, 6, 9, 17, 23, 19, 18]
        .get(kind as usize)
        .copied()
        .unwrap_or(19)
}

fn menu_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgb(22, 35, 43))
        .stroke((1., Color32::from_rgba_unmultiplied(138, 214, 238, 92)))
        .inner_margin(8)
        .corner_radius(14)
        .shadow(epaint::Shadow {
            offset: [0, 5],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(100),
        })
}
fn layer_menu(ui: &mut Ui) -> Option<u8> {
    let id = ui.scope_id().with("add-layer");
    let width = ui.available_width();
    let anchor = ui
        .horizontal(|ui| {
            ui.heading("Layers");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, res) = ui.allocate_exact_size(vec2(106., 30.), Sense::click());
                res.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Add layer"));
                if res.clicked() {
                    Popup::toggle_id(ui.ctx(), id);
                }
                let open = Popup::is_id_open(ui.ctx(), id);
                highlight(ui, &res, open, 9);
                let c = BLUE.lerp_to_gamma(TEXT, hover(ui, &res) * 0.5);
                let plus = r.left_center() + vec2(14., 0.);
                ui.painter()
                    .hline(plus.x - 4.0..=plus.x + 4., plus.y, (1.5, c));
                ui.painter()
                    .vline(plus.x, plus.y - 4.0..=plus.y + 4., (1.5, c));
                label(ui, r.left_center() + vec2(25., 0.), "Add layer", 13., c);
                let arrow = r.right_center() - vec2(12., 0.);
                let d = 2. - 4. * motion(ui, id.with("expanded"), open);
                ui.painter().add(Shape::line(
                    vec![
                        arrow + vec2(-3.5, -d),
                        arrow + vec2(0., d),
                        arrow + vec2(3.5, -d),
                    ],
                    (1.5, c),
                ));
                res.on_hover_cursor(CursorIcon::PointingHand)
            })
            .inner
        })
        .inner;
    if !Popup::is_id_open(ui.ctx(), id) {
        return None;
    }
    Popup::open_id(ui.ctx(), id);
    let mut picked = None;
    let pos = anchor.rect.right_bottom() + vec2(-width, 6.);
    let height = ((ui.ctx().content_rect().bottom() - pos.y - 108.) / 9.).clamp(26., 34.);
    let menu = Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos)
        .default_size(vec2(width, height * 9. + 90.))
        .fade_in(false)
        .accessibility_parent(anchor.id)
        .show(ui.ctx(), |ui| {
            menu_frame().show(ui, |ui| {
                ui.set_width(width - 18.);
                ui.spacing_mut().item_spacing.y = 2.;
                let mut responses = Vec::with_capacity(9);
                for (title, kinds) in [
                    ("Content", &[7u8, 0, 4, 5, 6][..]),
                    ("Live readings", &[1u8, 2, 3, 8][..]),
                ] {
                    let r = row(ui, 24.);
                    let caption = ui.painter().text(
                        r.left_center() + vec2(9., 0.),
                        Align2::LEFT_CENTER,
                        title,
                        bold(12.),
                        DIM,
                    );
                    ui.painter().hline(
                        caption.right() + 10.0..=r.right() - 10.,
                        r.center().y,
                        (1., LINE),
                    );
                    for &kind in kinds {
                        let name = KINDS[kind as usize];
                        let r = row(ui, height);
                        let res = hit(ui, r, kind, name, false);
                        let a = hover(ui, &res);
                        let down = motion(ui, res.id.with("down"), res.is_pointer_button_down_on());
                        ui.painter().rect_filled(r, 8, SELECT.gamma_multiply(a));
                        ui.painter().rect_stroke(
                            r,
                            8,
                            (1., BLUE.gamma_multiply(a * 0.5 + down * 0.5)),
                            StrokeKind::Inside,
                        );
                        icon(
                            ui.painter(),
                            r.left_center() + vec2(20., 0.),
                            layer_icon(kind),
                            DIM.lerp_to_gamma(BLUE, a),
                        );
                        label(
                            ui,
                            r.left_center() + vec2(40., 0.),
                            name,
                            14.,
                            TEXT.lerp_to_gamma(BLUE, a),
                        );
                        if res.clicked() {
                            picked = Some(kind);
                        }
                        responses.push(res);
                    }
                }
                for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, responses.len() - 1)] {
                    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                        let next = responses
                            .iter()
                            .position(Response::has_focus)
                            .map_or(if step == 1 { 0 } else { responses.len() - 1 }, |i| {
                                (i + step) % responses.len()
                            });
                        responses[next].request_focus();
                    }
                }
            });
        });
    let escape = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if picked.is_some() || escape || (!anchor.clicked() && menu.response.clicked_elsewhere()) {
        Popup::close_id(ui.ctx(), id);
        if escape {
            anchor.request_focus();
        }
        ui.ctx().request_repaint();
    }
    picked
}
impl Studio {
    fn place_media(&mut self, scene: &mut Scene, index: usize, target: u8) {
        // A label or a shape on the other side is not a replacement background.
        // Keep one continuous crop when moving the only media off that side.
        let leaves_blank = target != 0
            && !scene.layers.iter().enumerate().any(|(i, l)| {
                i != index && l.kind == 7 && l.media_region != target && l.path().is_some()
            });
        self.single_side = leaves_blank.then_some((index, target));
        scene.layers[index].media_region = if leaves_blank { 0 } else { target };
    }
    pub fn select_first(&mut self) {
        self.selection.insert(1);
    }
    pub fn reset(&mut self) {
        *self = Self {
            jog: self.jog,
            ..Default::default()
        };
    }
    pub fn clear_textures(&mut self) {
        self.textures.clear();
        self.labels.clear();
        self.pending = None;
    }
    fn select_group(&mut self, scene: &Scene, name: &str) {
        self.selection = scene
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.group_name.as_deref() == Some(name))
            .map(|(i, _)| i)
            .collect();
    }
    fn select(&mut self, scene: &Scene, i: usize, add: bool) {
        if add {
            if !self.selection.remove(&i) {
                self.selection.insert(i);
            }
            return;
        }
        let group = scene.layers[i]
            .group_name
            .as_deref()
            .filter(|s| !s.is_empty());
        // Enter a group on the first click, then address its members directly.
        if let Some(name) = group
            && (self.selection.is_empty()
                || !self
                    .selection
                    .iter()
                    .all(|&j| scene.layers[j].group_name.as_deref() == group))
        {
            self.select_group(scene, name);
        } else {
            self.selection = BTreeSet::from([i]);
        }
    }
    fn add(&mut self, scene: &mut Scene, kind: u8, file: Option<PathBuf>) {
        let mut layer = Layer {
            kind,
            name: KINDS[kind as usize].into(),
            ..Default::default()
        };
        if let Some(f) = file {
            layer.name = f
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if kind == 6 {
                layer.svg_path = Some(f.to_string_lossy().into_owned());
                layer.width = 260.;
                layer.height = 260.;
            } else {
                layer.media_path = Some(f.to_string_lossy().into_owned());
            }
        }
        let i = if kind == 7 {
            scene
                .layers
                .iter()
                .position(|l| l.kind == 7)
                .unwrap_or(scene.layers.len())
        } else {
            0
        };
        scene.layers.insert(i, layer);
        self.selection = BTreeSet::from([i]);
    }
    fn thumbnails(&mut self, ctx: &Context, scene: &Scene, status: &mut String) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok((l, im)) => {
                    let texture = match im {
                        Ok(c) => Some(ctx.load_texture("OLED", c, TextureOptions::LINEAR)),
                        Err(e) => {
                            *status = e;
                            None
                        }
                    };
                    self.textures.insert(key(&l), texture);
                    self.pending = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(_) => return,
            }
        }
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.textures.retain(|k, _| {
            scene
                .layers
                .iter()
                .any(|l| l.path().is_some() && key(l) == *k)
        });
        if let Some(l) = scene
            .layers
            .iter()
            .find(|l| l.path().is_some() && !self.textures.contains_key(&key(l)))
        {
            let l = l.clone();
            let (tx, rx) = channel();
            self.pending = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let image = media::thumbnail(&l)
                    .map(|im| {
                        ColorImage::from_rgba_unmultiplied(
                            [im.width() as usize, im.height() as usize],
                            im.as_raw(),
                        )
                    })
                    .map_err(|e| e.to_string());
                let _ = tx.send((l, image));
                ctx.request_repaint();
            });
        }
    }
    fn canvas(&mut self, ui: &mut Ui, scene: &mut Scene, s: &Snapshot) -> Option<usize> {
        let w = ui.available_width();
        let z = w / 2288.;
        let (r, resp) = ui.allocate_exact_size(vec2(w, z * 1080.), Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(r, 6, Color32::BLACK);
        let bounds = |l: &Layer| {
            let [x, y, w, h] = region(l);
            Rect::from_min_size(r.min + vec2(x, y) * z, vec2(w, h) * z)
        };
        let resize_id = resp.id.with("resize");
        let mut zoomed = None;
        if let Some(pos) = resp.hover_pos()
            && let Some(steps) = ui.input_mut(|input| {
                // Claim the whole gesture, including momentum, gaps and crop limits.
                input.smooth_scroll_delta.y = 0.;
                wheel_steps(input)
            })
            && let Some(i) = self
                .selection
                .first()
                .copied()
                .filter(|&i| {
                    // A clock or sensor label can overlap the selected video.
                    self.selection.len() == 1
                        && scene
                            .layers
                            .get(i)
                            .is_some_and(|l| l.kind == 7 && bounds(l).contains(pos))
                })
                .or_else(|| scene.layers.iter().position(|l| bounds(l).contains(pos)))
        {
            let l = &mut scene.layers[i];
            let b = bounds(l);
            let src = if l.kind == 7 {
                self.textures
                    .get(&key(l))
                    .and_then(Option::as_ref)
                    .map(|t| t.resolution_vec2())
            } else {
                None
            };
            if zoom_at(l, src, (pos - b.min) / b.size(), steps) {
                if !self.selection.contains(&i) {
                    self.select(scene, i, false);
                }
                zoomed = Some(i);
            }
        }
        if (resp.clicked() || resp.drag_started())
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos())
        {
            let resize = self.selection.len() == 1
                && self.selection.first().is_some_and(|&i| {
                    scene.layers[i].kind != 7 && bounds(&scene.layers[i]).max.distance(pos) < 12.
                });
            ui.data_mut(|d| d.insert_temp(resize_id, resize));
            if !resize {
                let selected = self
                    .selection
                    .iter()
                    .copied()
                    .find(|&i| bounds(&scene.layers[i]).contains(pos));
                let hit = if resp.drag_started() && selected.is_some() {
                    selected
                } else {
                    scene.layers.iter().position(|l| bounds(l).contains(pos))
                };
                let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                if let Some(i) = hit {
                    if resp.clicked() || !self.selection.contains(&i) {
                        self.select(scene, i, add);
                    }
                } else if !add {
                    self.selection.clear();
                }
            }
        }
        if resp.dragged() {
            let resize = ui
                .data(|d| d.get_temp::<bool>(resize_id))
                .unwrap_or_default();
            let d = resp.drag_delta() / z;
            for &i in &self.selection {
                let l = &mut scene.layers[i];
                if l.kind == 7 {
                    if let Some(Some(tex)) = self.textures.get(&key(l)) {
                        pan(l, tex.resolution_vec2(), d);
                    }
                } else if resize {
                    l.width = (l.width + d.x).clamp(12., 4576.);
                    l.height = (l.height + d.y).clamp(12., 2160.);
                } else {
                    l.x = (l.x + d.x).clamp(-l.width + 4., 2284.);
                    l.y = (l.y + d.y).clamp(-l.height + 4., 1076.);
                }
            }
        }
        self.labels.retain(|&i, _| {
            scene
                .layers
                .get(i)
                .is_some_and(|l| !matches!(l.kind, 4..=7))
        });
        for (i, l) in scene.layers.iter().enumerate().rev() {
            let b = bounds(l);
            let [red, g, blue, a] = crate::model::rgba(&l.color);
            let c = Color32::from_rgba_unmultiplied(red, g, blue, a);
            match l.kind {
                4 => {
                    p.rect_filled(b, 28. * z, c);
                }
                5 => {
                    p.add(Shape::ellipse_filled(b.center(), b.size() * 0.5, c));
                }
                6 | 7 => {
                    if let Some(Some(tex)) = self.textures.get(&key(l)) {
                        let (dst, uv) = media_rect(l, tex.resolution_vec2(), b);
                        p.image(tex.id(), dst, uv, Color32::WHITE);
                    } else {
                        p.rect_filled(b, 2, FIELD);
                        p.text(b.center(), Align2::CENTER_CENTER, &l.name, bold(14.), DIM);
                    }
                }
                _ => {
                    let family = self.typeface.family(ui.ctx(), i, &l.font_family);
                    let preview = self.labels.entry(i).or_default();
                    preview.prepare(ui.ctx(), family, l.font_size, l.label(s));
                    preview.paint(&p, l, b.min, z, c);
                }
            }
            if self.selection.contains(&i) {
                p.rect_stroke(b, 1, (1.4, BLUE), StrokeKind::Inside);
                if l.kind != 7 {
                    p.rect_filled(Rect::from_center_size(b.max, Vec2::splat(8.)), 1, BLUE);
                }
            }
        }
        let x = r.left() + 1504. * z;
        p.vline(x, r.y_range(), (1., Color32::from_white_alpha(74)));
        if scene.layers.is_empty() {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "Drop an image or video here",
                bold(15.),
                DIM,
            );
        }
        p.rect_stroke(r, 6, (1., LINE), StrokeKind::Inside);
        let (a, _) = ui.allocate_exact_size(vec2(w, 18.), Sense::hover());
        ui.painter().text(
            pos2((a.left() + x) * 0.5, a.center().y),
            Align2::CENTER_CENTER,
            "Front   ·   1504 × 1080",
            FontId::proportional(12.),
            DIM,
        );
        ui.painter().text(
            pos2((a.right() + x) * 0.5, a.center().y),
            Align2::CENTER_CENTER,
            "Curve",
            FontId::proportional(12.),
            DIM,
        );
        zoomed
    }
    fn inspector(&mut self, ui: &mut Ui, scene: &mut Scene) {
        if ui.available_height() < 420. {
            ui.spacing_mut().item_spacing.y = 5.;
        }
        ui.heading("Inspector");
        ui.separator();
        let Some(&i) = self.selection.first() else {
            ui.add_space(10.);
            section(ui, "No layer selected");
            sub(
                ui,
                "Select a layer on the canvas or in the list to edit its appearance and position.",
            );
            return;
        };
        if self.selection.len() > 1 {
            sub(ui, format!("{} layers selected", self.selection.len()));
            if button(ui, "Group").clicked() {
                let label = format!(
                    "Group {}",
                    scene
                        .layers
                        .iter()
                        .filter(|l| l.group_name.is_some())
                        .count()
                        + 1
                );
                for &j in &self.selection {
                    scene.layers[j].group_name = Some(label.clone());
                }
            }
            if button(ui, "Ungroup").clicked() {
                for &j in &self.selection {
                    scene.layers[j].group_name = None;
                }
            }
        } else {
            ui.spacing_mut().text_edit_width = ui.available_width() - 12.;
            sub(ui, "Layer name");
            ui.text_edit_singleline(&mut scene.layers[i].name);
            if scene.layers[i].kind == 7 {
                section(ui, "Placement");
                let mut requested = scene.layers[i].media_region;
                segments(ui, &mut requested, &["Both", "Front", "Curve"]);
                if requested != scene.layers[i].media_region {
                    self.place_media(scene, i, requested);
                    ui.ctx().request_repaint();
                }
                if let Some((index, side)) = self.single_side
                    && index == i
                    && scene.layers[i].media_region == 0
                {
                    let (kept, only) = if side == 2 {
                        ("Keeping Front visible.", "Use Curve only")
                    } else {
                        ("Keeping Curve visible.", "Use Front only")
                    };
                    ui.horizontal_wrapped(|ui| {
                        sub(ui, kept);
                        if ui.link(only).clicked() {
                            scene.layers[i].media_region = side;
                            self.single_side = None;
                        }
                    });
                }
                let l = &mut scene.layers[i];
                slider(ui, "Zoom", &mut l.media_zoom, 1.0..=20., 0.01, "");
                let mut offset = [l.media_offset_x, l.media_offset_y];
                if !l.media_free_pan
                    && let Some(Some(tex)) = self.textures.get(&key(l))
                {
                    let center = media_uv(l, tex.resolution_vec2()).center();
                    offset = [2. * f64::from(center.x) - 1., 2. * f64::from(center.y) - 1.];
                }
                let before = offset;
                slider(ui, "Horizontal", &mut offset[0], -1.0..=1., 0.01, "");
                slider(ui, "Vertical", &mut offset[1], -1.0..=1., 0.01, "");
                if before != offset {
                    l.media_free_pan = true;
                    [l.media_offset_x, l.media_offset_y] = offset;
                }
            } else {
                let l = &mut scene.layers[i];
                if l.kind == 0 {
                    sub(ui, "Text");
                    ui.text_edit_singleline(&mut l.text);
                }
                if !matches!(l.kind, 4..=7) {
                    sub(ui, "Typeface");
                    self.typeface.show(ui, i, &mut l.font_family);
                    ui.horizontal(|ui| {
                        ui.add(
                            DragValue::new(&mut l.font_size)
                                .range(4.0..=600.)
                                .suffix(" px"),
                        );
                        control(ui, &mut l.text_shadow, "Shadow");
                    });
                }
                sub(ui, "Color and opacity");
                color(ui, &mut l.color, true);
                ui.separator();
                section(ui, "Position and size");
                ui.columns(2, |cols| {
                    for (i, (name, v, lo, hi)) in [
                        ("X", &mut l.x, -4576., 2288.),
                        ("Y", &mut l.y, -2160., 1080.),
                        ("Width", &mut l.width, 1., 4576.),
                        ("Height", &mut l.height, 1., 2160.),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let ui = &mut cols[i % 2];
                        ui.spacing_mut().item_spacing.y = 4.;
                        sub(ui, name);
                        ui.add_sized(
                            [ui.available_width(), 27.],
                            DragValue::new(v).range(lo..=hi).max_decimals(0),
                        );
                    }
                });
            }
            let l = &mut scene.layers[i];
            if matches!(l.kind, 6 | 7) {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().button_padding.x =
                        if ui.available_width() < 230. { 5. } else { 9. };
                    ui.spacing_mut().item_spacing.x = 6.;
                    if l.kind == 7 {
                        if button(ui, "Center")
                            .on_hover_text("Center without changing zoom")
                            .clicked()
                        {
                            center_media(l);
                        }
                        if button(ui, "Reset")
                            .on_hover_text("Reset crop and zoom")
                            .clicked()
                        {
                            l.media_zoom = 1.;
                            center_media(l);
                        }
                    }
                    if button(ui, "Replace file").clicked()
                        && let Some(f) = platform::browse()
                    {
                        let path = Some(f.to_string_lossy().into_owned());
                        if l.kind == 7 {
                            l.media_path = path;
                        } else {
                            l.svg_path = path;
                        }
                        self.clear_textures();
                    }
                });
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        state: &mut State,
        s: &Snapshot,
        armed: bool,
        status: &mut String,
    ) -> (bool, (u8, u8)) {
        let mut send = false;
        let mut jog = (0, 0);
        let r = row(ui, ui.available_height().max(460.));
        let top = r.with_max_y(r.top() + 96.);
        pane(ui, top, 17., 0.72);
        let inner = top.shrink2(vec2(22., 14.));
        let mut power = split(ui, inner.with_max_x(inner.left() + 151.), "power");
        section(&mut power, "OLED display");
        power.add_space(4.);
        let on = state.display_enabled;
        control(
            &mut power,
            &mut state.display_enabled,
            if on { "On" } else { "Off" },
        );
        let mut light = split(
            ui,
            Rect::from_min_max(inner.min + vec2(168., 0.), inner.max - vec2(302., 0.)),
            "brightness",
        );
        slider(
            &mut light,
            "Brightness",
            &mut state.screen_brightness,
            0..=100,
            1.,
            "%",
        );
        let mut position = split(ui, inner.with_min_x(inner.right() - 259.), "position");
        section(&mut position, "Screen position");
        position.horizontal(|ui| {
            if armed {
                for (i, (name, m, d)) in [
                    ("Rotate left", 1, 2),
                    ("Rotate right", 1, 1),
                    ("Raise screen", 2, 1),
                    ("Lower screen", 2, 2),
                ]
                .into_iter()
                .enumerate()
                {
                    let (r, res) = ui.allocate_exact_size(vec2(55., 34.), Sense::click_and_drag());
                    res.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                    highlight(ui, &res, res.is_pointer_button_down_on(), 8);
                    icon(
                        ui.painter(),
                        r.center(),
                        11 + i,
                        TEXT.lerp_to_gamma(BLUE, hover(ui, &res)),
                    );
                    if res
                        .on_hover_text(format!("{name}   ·   Hold to move"))
                        .is_pointer_button_down_on()
                    {
                        jog = (m, d);
                    }
                }
            } else {
                sub(ui, "Take control to move the screen.");
            }
        });
        let scene = &mut state.display_composition;
        self.selection.retain(|i| *i < scene.layers.len());
        let area = r.with_min_y(top.bottom() + 16.);
        let left = (area.width() * 0.213).clamp(212., 310.);
        let right = (area.width() * 0.242).clamp(239., 340.);
        let mut layers = panel(ui, area.with_max_x(area.left() + left), 14., "layers");
        let mid = Rect::from_min_max(
            area.min + vec2(left + 15., 0.),
            area.max - vec2(right + 15., 0.),
        );
        let mut canvas = panel(ui, mid, 17., "oled");
        let mut inspector = panel(ui, area.with_min_x(area.right() - right), 16., "inspector");
        let mut undo = false;
        let mut redo = false;
        canvas.horizontal(|ui| {
            ui.heading("OLED canvas");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                redo = enabled_button(ui, "Redo", !self.redo.is_empty())
                    .on_hover_text("Ctrl+Y")
                    .clicked();
                undo = enabled_button(ui, "Undo", !self.undo.is_empty())
                    .on_hover_text("Ctrl+Z")
                    .clicked();
            });
        });
        if !ui.ctx().memory(|m| m.focused().is_some()) {
            undo |= ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
            redo |= ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y));
        }
        if undo && let Some(prev) = self.undo.pop_back() {
            self.last_zoom = None;
            self.redo.push(std::mem::replace(scene, prev));
            self.selection.clear();
        }
        if redo && let Some(next) = self.redo.pop() {
            self.last_zoom = None;
            self.undo.push_back(std::mem::replace(scene, next));
            self.selection.clear();
        }
        // Reuse the undo snapshot across unchanged frames. Profiles, Undo and
        // Revert can replace the scene between calls.
        let before = self
            .baseline
            .take()
            .filter(|prev| prev == scene)
            .unwrap_or_else(|| scene.clone());
        if let Some(kind) = layer_menu(&mut layers) {
            if matches!(kind, 6 | 7) {
                if let Some(path) = platform::browse() {
                    let svg = path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
                    self.add(scene, if svg { 6 } else { 7 }, Some(path));
                }
            } else {
                self.add(scene, kind, None);
            }
        }
        for f in ui.input(|i| i.raw.dropped_files.clone()) {
            {
                let f = f.path().to_owned();
                self.add(
                    scene,
                    if f.extension().is_some_and(|x| x.eq_ignore_ascii_case("svg")) {
                        6
                    } else {
                        7
                    },
                    Some(f),
                );
            }
        }
        self.thumbnails(ui.ctx(), scene, status);
        sub(&mut layers, "Drag to reorder   ·   Ctrl to select");
        let mut dropped = None;
        let list = layers.available_rect_before_wrap();
        let mut stack = split(&mut layers, list.with_max_y(list.bottom() - 48.), "stack");
        ScrollArea::vertical()
            .id_salt("layers")
            .auto_shrink([false, false])
            .show(&mut stack, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.;
                let mut previous = None;
                for (i, l) in scene.layers.iter().enumerate() {
                    let group = l.group_name.as_deref().filter(|s| !s.is_empty());
                    if let Some(name) = group
                        && previous != group
                    {
                        let b = row(ui, 24.);
                        let header = hit(ui, b, ("group", i), name, false);
                        let hot = hover(ui, &header);
                        let down = motion(
                            ui,
                            header.id.with("press"),
                            header.is_pointer_button_down_on(),
                        );
                        let color = DIM.lerp_to_gamma(BLUE, hot).lerp_to_gamma(TEXT, down);
                        if header.clicked() {
                            self.select_group(scene, name);
                        }
                        icon(ui.painter(), b.left_center() + vec2(12., 0.), 15, color);
                        label(ui, b.left_center() + vec2(32., 0.), name, 13., color);
                    }
                    previous = group;
                    let mut b = row(ui, 39.);
                    if group.is_some() {
                        b.min.x += 12.;
                    }
                    let selected = self.selection.contains(&i);
                    let action = ui
                        .interact(
                            b,
                            ui.scope_id().with(("stack-item", i)),
                            Sense::click_and_drag(),
                        )
                        .on_hover_cursor(CursorIcon::Grab);
                    action.widget_info(|| {
                        WidgetInfo::selected(Role::Button, true, selected, &l.name)
                    });
                    if action.drag_started() && !selected {
                        self.select(scene, i, false);
                    }
                    action.dnd_set_drag_payload(DraggedLayers(self.selection.clone()));
                    if let Some(src) = action.dnd_hover_payload::<DraggedLayers>()
                        && !src.0.contains(&i)
                    {
                        let after =
                            ui.input(|i| i.pointer.hover_pos().is_some_and(|v| v.y > b.center().y));
                        let y = if after { b.bottom() } else { b.top() };
                        ui.painter().hline(b.x_range(), y, (2., BLUE));
                        if let Some(src) = action.dnd_release_payload::<DraggedLayers>() {
                            dropped = Some((src, i + usize::from(after)));
                        }
                    }
                    highlight(ui, &action, selected, 8);
                    let c = if selected { BLUE } else { DIM };
                    icon(
                        ui.painter(),
                        b.left_center() + vec2(20., 0.),
                        layer_icon(l.kind),
                        c,
                    );
                    let mut name = split(
                        ui,
                        b.with_min_x(b.left() + 39.).shrink2(vec2(1., 5.)),
                        ("layer", i),
                    );
                    name.horizontal_centered(|ui| {
                        ui.add(
                            Label::new(RichText::new(&l.name).color(if selected {
                                BLUE
                            } else {
                                TEXT
                            }))
                            .truncate()
                            .selectable(false)
                            .sense(Sense::hover()),
                        );
                    });
                    if action.on_hover_text(&l.name).clicked() {
                        self.select(
                            scene,
                            i,
                            ui.input(|i| i.modifiers.command || i.modifiers.shift),
                        );
                    }
                }
                if scene.layers.is_empty() {
                    sub(ui, "Add media, text or a live reading to begin.");
                }
            });
        if let Some((src, to)) = dropped {
            self.selection = move_layers(&mut scene.layers, &src.0, to);
        }
        let mut tools = split(&mut layers, list.with_min_y(list.bottom() - 39.), "tools");
        let single = self.selection.len() == 1;
        let index = self.selection.first().copied().unwrap_or(0);
        let selected = !self.selection.is_empty();
        let mut delete = selected
            && !ui.ctx().memory(|m| m.focused().is_some())
            && ui.input(|i| i.key_pressed(Key::Delete));
        tools.horizontal_centered(|ui| {
            let w = (ui.available_width() - 27.) / 4.;
            for (i, (name, enabled)) in [
                ("Move forward", single && index > 0),
                ("Move backward", single && index + 1 < scene.layers.len()),
                ("Duplicate", selected),
                ("Delete", selected),
            ]
            .into_iter()
            .enumerate()
            {
                let (b, res) = ui.allocate_exact_size(
                    vec2(w, 34.),
                    if enabled {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                res.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
                if enabled {
                    highlight(ui, &res, false, 9);
                }
                icon(
                    ui.painter(),
                    b.center(),
                    [13, 14, 20, 21][i],
                    if !enabled {
                        DIM.gamma_multiply(0.38)
                    } else {
                        DIM.lerp_to_gamma(BLUE, hover(ui, &res))
                    },
                );
                if enabled && res.on_hover_text(name).clicked() {
                    match i {
                        0 | 1 => {
                            let j = if i == 0 { index - 1 } else { index + 1 };
                            scene.layers.swap(index, j);
                            self.selection = BTreeSet::from([j]);
                        }
                        2 => {
                            let mut copies: Vec<_> = self
                                .selection
                                .iter()
                                .map(|i| scene.layers[*i].clone())
                                .collect();
                            for l in &mut copies {
                                l.x += 32.;
                                l.y += 32.;
                                l.group_name = None;
                                l.name.push_str(" copy");
                            }
                            self.selection = (0..copies.len()).collect();
                            scene.layers.splice(0..0, copies);
                        }
                        _ => delete = true,
                    }
                }
            }
        });
        if delete {
            for i in self.selection.iter().rev() {
                scene.layers.remove(*i);
            }
            self.selection.clear();
        }
        let bounds = canvas.available_rect_before_wrap();
        let stage = bounds.with_max_y(bounds.bottom() - 54.);
        let w = stage.width().min((stage.height() - 34.) * 2288. / 1080.);
        let b = Rect::from_center_size(stage.center(), vec2(w, w * 1080. / 2288. + 28.));
        for i in 0..(stage.width() / 18.) as i32 {
            for j in 0..(stage.height() / 18.) as i32 {
                let pt = stage.min + vec2(i as f32 * 18. + 9., j as f32 * 18. + 9.);
                if !b.contains(pt) {
                    ui.painter().circle_filled(pt, 0.9, LINE);
                }
            }
        }
        let mut display = split(&mut canvas, b.expand(1.), "canvas");
        let zoomed = self.canvas(&mut display, scene, s);
        let mut footer = split(
            &mut canvas,
            bounds.with_min_y(bounds.bottom() - 49.),
            "send",
        );
        footer.horizontal_centered(|ui| {
            let space = if armed { 139. } else { 0. };
            ui.allocate_ui_with_layout(
                vec2(ui.available_width() - space, 48.),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    section(ui, "2288 × 1080");
                    sub(
                        ui,
                        if scene.layers.iter().any(Layer::animated) {
                            "First frame   ·   Scroll to zoom"
                        } else if scene.layers.iter().any(|l| l.kind == 7) {
                            "Scroll to zoom   ·   Drag to pan"
                        } else {
                            "Drag to move   ·   Corner to resize"
                        },
                    );
                },
            );
            if armed
                && primary(ui, "Send to display")
                    .on_hover_text("Save settings and send this composition to the OLED")
                    .clicked()
            {
                send = true;
            }
        });
        if self.single_side.is_some_and(|(i, _)| {
            self.selection.len() != 1
                || !self.selection.contains(&i)
                || before.layers.len() != scene.layers.len()
        }) {
            self.single_side = None;
        }
        ScrollArea::vertical()
            .id_salt(("props", self.selection.first().copied()))
            .auto_shrink([false, false])
            .show(&mut inspector, |ui| {
                ui.set_width(ui.available_width());
                self.inspector(ui, scene);
            });
        let dragging = ui.input(|i| i.pointer.any_down());
        if before != *scene {
            // One continuous turn of the wheel should take one Undo.
            let now = ui.input(|i| i.time);
            let continuing = self
                .last_zoom
                .is_some_and(|(i, t)| zoomed == Some(i) && now - t < 0.35);
            self.last_zoom = zoomed.map(|i| (i, now));
            if !self.last_drag && !continuing {
                self.undo.push_back(before);
                if self.undo.len() > 50 {
                    self.undo.pop_front();
                }
            }
            self.redo.clear();
            self.last_drag = dragging;
        } else {
            self.baseline = Some(before);
        }
        if !dragging {
            self.last_drag = false;
        }
        (send, jog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layer_picker_stays_inside_the_column_and_selects_from_the_last_row() {
        for (size, width) in [(vec2(980., 650.), 184.), (vec2(1240., 810.), 224.)] {
            let ctx = Context::default();
            theme(&ctx);
            let render = |click: Option<Pos2>, label: &str| {
                let mut events = vec![];
                if let Some(pos) = click {
                    events.push(Event::PointerMoved(pos));
                    for pressed in [true, false] {
                        events.push(Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::NONE,
                        });
                    }
                }
                let mut choice = None;
                let mut out = ctx.run_ui(
                    RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ui| {
                        CentralPanel::no_frame().show(ui, |ui| {
                            let mut panel = split(
                                ui,
                                Rect::from_min_size(pos2(42., 267.), vec2(width, 320.)),
                                "layers-test",
                            );
                            choice = layer_menu(&mut panel);
                        });
                    },
                );
                out.textures_delta.clear();
                let location = out.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                });
                (choice, location)
            };
            let anchor = render(None, "Add layer").1.unwrap();
            render(Some(anchor), "Clock");
            let clock = render(None, "Clock").1.unwrap();
            assert!(clock.x > 42. && clock.x < 42. + width && clock.y < size.y - 12.);
            assert_eq!(render(Some(clock), "Clock").0, Some(8));
            assert!(render(None, "Clock").1.is_none());
        }
    }
    #[test]
    fn zoom_out_then_recenter_at_exact_fit_and_after_switching_sides() {
        let src = vec2(1000., 1000.);
        let mut layer = Layer {
            kind: 7,
            media_region: 1,
            media_path: Some("disk.gif".into()),
            media_zoom: 2.,
            ..Default::default()
        };
        for side in [1, 2, 0] {
            layer.media_region = side;
            zoom_at(&mut layer, Some(src), vec2(0.04, 0.6), -100.);
            assert_eq!(layer.media_zoom, 1.);
            let size = vec2(layer.region().1 as f32, 1080.);
            let old = media_uv(&layer, src);
            let drag = vec2(-110., 51.);
            pan(&mut layer, src, drag);
            let new = media_uv(&layer, src);
            assert!(((old.min - new.min) / old.size() * size - drag).length() < 0.001);
            let (dest, uv) = media_rect(&layer, src, Rect::from_min_size(Pos2::ZERO, size));
            assert!(dest.left() >= -0.001 && dest.right() <= size.x + 0.001);
            assert!(uv.left() >= 0. && uv.right() <= 1.);
            let serialized = serde_json::to_vec(&layer).unwrap();
            layer = serde_json::from_slice(&serialized).unwrap();
            assert_eq!(new, media_uv(&layer, src));
            pan(&mut layer, src, -drag);
            assert!(media_uv(&layer, src).center().distance(old.center()) < 1e-5);
            layer.media_zoom = 1.36;
            center_media(&mut layer);
            assert_eq!(layer.media_zoom, 1.36);
            assert!(media_uv(&layer, src).center().distance(pos2(0.5, 0.5)) < 1e-5);
        }
    }
    #[test]
    fn clicks_drill_into_a_group_and_drag_only_the_chosen_child() {
        let ctx = Context::default();
        let mut studio = Studio::default();
        let mut scene = Scene::default();
        for x in [100., 400.] {
            scene.layers.push(Layer {
                kind: 4,
                x,
                y: 100.,
                width: 250.,
                height: 250.,
                group_name: Some("G".into()),
                ..Default::default()
            });
        }
        let mut render = |events| {
            let mut out = ctx.run_ui(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1144., 570.))),
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        studio.canvas(ui, &mut scene, &Snapshot::default());
                    });
                },
            );
            out.textures_delta.clear();
            studio.selection.clone()
        };
        let p = pos2(100., 100.);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let click = || vec![Event::PointerMoved(p), button(p, true), button(p, false)];
        render(vec![]);
        assert_eq!(render(click()), BTreeSet::from([0, 1]));
        assert_eq!(render(click()), BTreeSet::from([0]));
        render(vec![button(p, true)]);
        let q = p + vec2(25., 5.);
        render(vec![Event::PointerMoved(q)]);
        render(vec![button(q, false)]);
        assert!(scene.layers[0].x > 100.);
        assert_eq!(scene.layers[1].x, 400.);
        assert_eq!(scene.layers[0].group_name, scene.layers[1].group_name);
    }
    #[test]
    fn media_inspector_fits_default_window_and_scrolls_at_minimum_height() {
        for scale in [1., 1.25, 1.5, 2.] {
            for (window, fits) in [(vec2(1240., 810.), true), (vec2(980., 650.), false)] {
                let ctx = Context::default();
                theme(&ctx);
                let mut studio = Studio::default();
                studio.selection.insert(0);
                let mut scene = Scene::default();
                scene.layers.push(Layer {
                    kind: 7,
                    name: "NASA-Black-Hole-2048-square-background-video.mp4".into(),
                    media_region: 1,
                    media_zoom: 1.36,
                    ..Default::default()
                });
                // Match the page insets, display controls and Inspector padding.
                let size = vec2(
                    ((window.x - 56.) * 0.242).clamp(239., 340.) - 32.,
                    window.y - 187. - 112. - 32.,
                );
                for dy in [0., -3., 0.] {
                    let mut input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        events: vec![Event::PointerMoved(pos2(60., 100.))],
                        ..Default::default()
                    };
                    input
                        .viewports
                        .get_mut(&ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    if dy != 0. {
                        input.events.push(Event::MouseWheel {
                            unit: MouseWheelUnit::Line,
                            delta: vec2(0., dy),
                            phase: TouchPhase::Move,
                            source: MouseWheelSource::Unknown,
                            modifiers: Modifiers::NONE,
                        });
                    }
                    let mut out = ctx.run_ui(input, |ui| {
                        CentralPanel::no_frame().show(ui, |ui| {
                            let scroll =
                                ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        studio.inspector(ui, &mut scene);
                                    });
                            let overflow = scroll.content_size.y - scroll.inner_rect.height();
                            assert_eq!(overflow <= 0., fits, "scale {scale}, overflow {overflow}");
                            if fits {
                                assert_eq!(scroll.state.unclamped_offset().y, 0.);
                            }
                        });
                    });
                    out.textures_delta.clear();
                }
            }
        }
    }
    #[test]
    fn curve_button_offers_a_deliberate_single_side_override() {
        let ctx = Context::default();
        theme(&ctx);
        let mut studio = Studio::default();
        studio.selection.insert(0);
        let mut scene = Scene::default();
        scene.layers.push(Layer {
            kind: 7,
            media_region: 1,
            media_path: Some("front.mp4".into()),
            ..Default::default()
        });
        let mut render = |events, label: &str| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(270., 610.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| studio.inspector(ui, &mut scene));
            });
            out.textures_delta.clear();
            let target = out
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        let row = t.galley.rows[0].rect_without_leading_space();
                        Some(t.pos + row.center().to_vec2())
                    }
                    _ => None,
                })
                .expect("missing placement control");
            (target, scene.layers[0].media_region)
        };
        let click = |pos| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let (curve, _) = render(vec![], "Curve");
        let (only, placement) = render(click(curve), "Use Curve only");
        assert_eq!(placement, 0);
        assert_eq!(render(click(only), "Curve").1, 2);
    }
    #[test]
    fn moving_front_video_to_occupied_curve_keeps_front_filled() {
        let mut studio = Studio::default();
        let mut scene = Scene::default();
        let front = Layer {
            kind: 7,
            media_path: Some("front.mp4".into()),
            media_region: 1,
            media_zoom: 1.36,
            media_offset_x: 0.04,
            media_offset_y: -0.16,
            ..Default::default()
        };
        let curve = Layer {
            media_path: Some("side.gif".into()),
            media_region: 2,
            ..front.clone()
        };
        scene.layers = vec![Layer::default(), curve.clone(), front.clone()];
        studio.place_media(&mut scene, 2, 2);
        assert_eq!(
            scene.layers[2],
            Layer {
                media_region: 0,
                ..front
            }
        );
        assert_eq!(scene.layers[2].region(), (0, 2288));
        assert_eq!(scene.layers[1], curve);
        assert_eq!(studio.single_side, Some((2, 2)));
        // Returning to the split is valid because the side GIF covers Curve.
        studio.place_media(&mut scene, 2, 1);
        assert_eq!(scene.layers[2].region(), (0, 1504));
        assert_eq!(studio.single_side, None);
        studio.place_media(&mut scene, 1, 1);
        assert_eq!(scene.layers[1].region(), (0, 2288));
        assert_eq!(studio.single_side, Some((1, 1)));
    }
    #[test]
    fn wheel_scales_labels_and_keeps_shape_centers_fixed() {
        let mut l = Layer::default();
        let font = l.font_size;
        assert!(zoom_at(&mut l, None, Vec2::ZERO, 1.));
        assert!(l.font_size > font);
        l.kind = 4;
        let center = |l: &Layer| pos2(l.x + l.width * 0.5, l.y + l.height * 0.5);
        let old = center(&l);
        let size = l.width;
        assert!(zoom_at(&mut l, None, Vec2::ZERO, -1.));
        assert!(l.width < size);
        assert!(center(&l).distance(old) < 1e-4);
    }
    #[test]
    fn wheel_zoom_keeps_the_source_point_and_respects_crop_limits() {
        let anchor = vec2(0.81, 0.23);
        for media_region in 0..=2 {
            let mut layer = Layer {
                kind: 7,
                media_region,
                media_zoom: 1.6,
                media_offset_x: -0.3,
                media_offset_y: 0.6,
                ..Default::default()
            };
            let src = vec2(1280., 720.);
            let point = |l: &Layer| {
                let uv = media_uv(l, src);
                uv.min + uv.size() * anchor
            };
            let start = point(&layer);
            zoom_at(&mut layer, Some(src), anchor, 3.);
            assert!(layer.media_zoom > 1.6);
            assert!(point(&layer).distance(start) < 1e-5);
            zoom_at(&mut layer, Some(src), anchor, -3.);
            assert!(point(&layer).distance(start) < 1e-5);
            zoom_at(&mut layer, Some(src), anchor, 100.);
            assert_eq!(layer.media_zoom, 20.);
            zoom_at(&mut layer, Some(src), anchor, -100.);
            assert_eq!(layer.media_zoom, 1.);
        }
    }
    #[test]
    fn selected_video_zooms_through_a_label_without_scrolling_the_page() {
        let ctx = Context::default();
        let mut studio = Studio::default();
        let mut scene = Scene::default();
        scene.layers.push(Layer {
            x: 0.,
            y: 0.,
            width: 1100.,
            height: 700.,
            ..Default::default()
        });
        scene.layers.push(Layer {
            kind: 7,
            ..Default::default()
        });
        studio.selection.insert(1);
        let mut render = |dy: f32| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 240.))),
                events: vec![Event::PointerMoved(pos2(110., 90.))],
                ..Default::default()
            };
            if dy != 0. {
                input.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., dy),
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                });
            }
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let page = ScrollArea::vertical().show(ui, |ui| {
                        studio.canvas(ui, &mut scene, &Snapshot::default());
                        ui.add_space(600.);
                    });
                    assert_eq!(page.state.unclamped_offset().y, 0.);
                });
            });
            out.textures_delta.clear();
            assert_eq!(scene.layers[0].font_size, 96.);
            scene.layers[1].media_zoom
        };
        render(0.);
        assert_eq!(render(1.), 1.08);
        assert_eq!(render(-1.), 1.);
        assert_eq!(render(-3.), 1.);
        for _ in 0..15 {
            assert_eq!(render(0.), 1.);
        }
    }
    #[test]
    fn wheel_targets_only_the_hovered_media_and_groups_undo() {
        let ctx = Context::default();
        theme(&ctx);
        let mut studio = Studio::default();
        let mut state = State::default();
        for region in [1, 2] {
            let l = Layer {
                kind: 7,
                media_region: region,
                media_path: Some(format!("preview{region}.mp4")),
                ..Default::default()
            };
            let tex = ctx.load_texture(
                "fixture",
                ColorImage::filled([32, 24], BLUE),
                TextureOptions::LINEAR,
            );
            studio.textures.insert(key(&l), Some(tex));
            state.display_composition.layers.push(l);
        }
        let mut render = |x, dy| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1240., 670.))),
                events: vec![
                    Event::PointerMoved(pos2(x, 350.)),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta: vec2(0., dy),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Unknown,
                        modifiers: Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    studio.ui(
                        ui,
                        &mut state,
                        &Snapshot::default(),
                        true,
                        &mut String::new(),
                    );
                });
            });
            out.textures_delta.clear();
            let layers = &state.display_composition.layers;
            (
                layers[0].media_zoom,
                layers[1].media_zoom,
                studio.undo.len(),
            )
        };
        render(400., 0.);
        assert_eq!(render(400., 1.), (1.08, 1., 1));
        assert_eq!(render(400., -1.), (1., 1., 1));
        assert_eq!(render(820., 1.), (1., 1.08, 2));
        assert_eq!(render(1100., 1.), (1., 1.08, 2));
    }
    #[test]
    fn crop_follows_the_pointer_without_reloading_the_texture() {
        for file in ["black-hole.mp4", "swirl.gif"] {
            let mut l = Layer {
                kind: 7,
                media_region: 1,
                media_path: Some(file.into()),
                media_zoom: 2.,
                ..Default::default()
            };
            let src = vec2(900., 900.);
            let k = key(&l);
            let a = media_uv(&l, src);
            pan(&mut l, src, vec2(44., -70.));
            let b = media_uv(&l, src);
            let moved = (a.min - b.min) / a.size() * vec2(1504., 1080.);
            assert!((moved - vec2(44., -70.)).length() < 0.01);
            l.media_region = 2;
            l.media_zoom = 1.;
            pan(&mut l, src, Vec2::splat(1e5));
            assert_eq!(key(&l), k);
            let (_, rect) = media_rect(&l, src, Rect::from_min_size(Pos2::ZERO, vec2(784., 1080.)));
            assert_eq!(rect.left(), 0.);
            assert!(rect.right() <= 1. && rect.bottom() <= 1.);
        }
    }
    #[test]
    #[ignore = "requires the pinned optional encoder to create MP4 and GIF fixtures"]
    fn animated_files_stay_textured_through_drag_and_release() {
        use std::{os::windows::process::CommandExt, process::Command};
        let dir = std::env::temp_dir().join(format!("silah-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = media::encoder().unwrap();
        for ext in ["mp4", "gif"] {
            let file = dir.join(format!("motion.{ext}"));
            assert!(
                Command::new(&exe)
                    .creation_flags(0x08000000)
                    .args([
                        "-nostdin",
                        "-y",
                        "-loglevel",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=s=200x200:r=12:d=0.3"
                    ])
                    .arg(&file)
                    .status()
                    .unwrap()
                    .success()
            );
            let ctx = Context::default();
            let mut studio = Studio::default();
            let mut scene = Scene::default();
            let l = Layer {
                kind: 7,
                media_path: Some(file.to_string_lossy().into_owned()),
                media_region: 1,
                media_zoom: 2.,
                ..Default::default()
            };
            let frame = media::thumbnail(&l).unwrap();
            let tex = ctx.load_texture(
                "media",
                ColorImage::from_rgba_unmultiplied(
                    [frame.width() as usize, frame.height() as usize],
                    frame.as_raw(),
                ),
                TextureOptions::LINEAR,
            );
            let id = tex.id();
            studio.textures.insert(key(&l), Some(tex));
            scene.layers.push(l);
            // Removing the source makes an accidental second decode observable.
            std::fs::remove_file(&file).unwrap();
            let mut render = |events| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1144., 540.))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        studio.thumbnails(&ctx, &scene, &mut String::new());
                        studio.canvas(ui, &mut scene, &Snapshot::default());
                    });
                });
                out.textures_delta.clear();
                let mesh = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Mesh(m) if m.texture_id == id => Some(m),
                        _ => None,
                    })
                    .expect("The canvas must keep painting the decoded frame");
                assert!(studio.pending.is_none());
                mesh.vertices[0].uv
            };
            let a = pos2(240., 180.);
            let b = a + vec2(40., 24.);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let before = render(vec![]);
            render(vec![Event::PointerMoved(a), button(a, true)]);
            render(vec![Event::PointerMoved(a + vec2(8., 6.))]);
            let during = render(vec![Event::PointerMoved(b)]);
            assert!(during.x < before.x && during.y < before.y);
            assert_eq!(render(vec![button(b, false)]), during);
            assert_eq!(render(vec![]), during);
        }
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn reorder_keeps_stack_order_and_moves_selection() {
        let mut layers: Vec<_> = (0..5)
            .map(|i| Layer {
                name: i.to_string(),
                ..Default::default()
            })
            .collect();
        let selection = move_layers(&mut layers, &BTreeSet::from([0, 2]), 5);
        assert_eq!(selection, BTreeSet::from([3, 4]));
        assert_eq!(
            layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            ["1", "3", "4", "0", "2"]
        );
        let front = move_layers(&mut layers, &selection, 0);
        assert_eq!(front, BTreeSet::from([0, 1]));
        assert_eq!(layers[1].name, "2");
    }
}
