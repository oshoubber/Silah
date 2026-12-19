use crate::history::{self, Direction, History};
use crate::model::Scene;
use crate::{media, model::*, platform, theme::*};
use eframe::egui::*;
mod manipulation;
mod picture;
mod playback;
mod preset_history;
use manipulation::Resize;
mod stack;
mod typeface;
mod widgets;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
};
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
type Import = Receiver<Result<(PathBuf, PathBuf), String>>;

// Position and dimensions share one compact two-cell control across layer types.
fn position_fields(ui: &mut Ui, layer: &mut Layer) {
    let sized = !layer.uses_font() && layer.kind != WIDGET;
    section(
        ui,
        if sized {
            "Position and size"
        } else {
            "Position"
        },
    );
    number_pair(
        ui,
        [
            ("X", &mut layer.x, -4576.0..=2288.),
            ("Y", &mut layer.y, -2160.0..=1080.),
        ],
    );
    if sized {
        number_pair(
            ui,
            [
                ("W", &mut layer.width, 1.0..=4576.),
                ("H", &mut layer.height, 1.0..=2160.),
            ],
        );
    }
}

fn number_pair(ui: &mut Ui, fields: [(&str, &mut f32, std::ops::RangeInclusive<f32>); 2]) {
    let group = row(ui, 34.);
    let p = ui.painter().clone();
    p.rect(group, 8, FIELD, (1., LINE), StrokeKind::Inside);
    p.vline(group.center().x, group.shrink(7.).y_range(), (1., LINE));
    for (i, (name, value, range)) in fields.into_iter().enumerate() {
        let half = if i == 0 {
            group.with_max_x(group.center().x)
        } else {
            group.with_min_x(group.center().x)
        }
        .shrink(2.);
        let mut cell = split(ui, half, ("axis", name));
        cell.spacing_mut().button_padding = vec2(4., 3.);
        let visuals = &mut cell.visuals_mut().widgets;
        for style in [
            &mut visuals.inactive,
            &mut visuals.hovered,
            &mut visuals.active,
        ] {
            style.weak_bg_fill = Color32::TRANSPARENT;
            style.bg_stroke = Stroke::NONE;
        }
        let backing = p.add(Shape::Noop);
        let response = cell.add(
            fine_number(&cell, value, 1.)
                .range(range)
                .clamp_existing_to_range(false)
                .prefix(
                    RichText::new(format!("{name}  "))
                        .font(bold(13.))
                        .color(DIM),
                )
                .max_decimals(0)
                .min_size(half.size()),
        );
        let hot = hover(&cell, &response);
        let down = motion(
            &cell,
            response.id.with("down"),
            response.is_pointer_button_down_on(),
        );
        p.set(
            backing,
            epaint::RectShape::new(
                half,
                6,
                SELECT.gamma_multiply(hot.max(down)),
                (1., BLUE.gamma_multiply(0.55 * hot + 0.45 * down)),
                StrokeKind::Inside,
            ),
        );
        let description = match name {
            "X" => "X position",
            "Y" => "Y position",
            "W" => "Width",
            _ => "Height",
        };
        response
            .accessible_name(description)
            .on_hover_text(format!("{description} · Drag to adjust or click to type"));
    }
}

struct CanvasState {
    scene: Scene,
    brightness: u8,
    enabled: bool,
}

enum DisplayEdit {
    Canvas(CanvasState),
    Widgets(Vec<WidgetTemplate>),
    Preset(Box<preset_history::Change>),
}

#[derive(Default)]
pub struct Studio {
    pub jog: (u8, u8),
    pub layout_edited: bool,
    pub preset_restored: bool,
    selection: BTreeSet<usize>,
    stack_focus: bool,
    resize: Option<Resize>,
    drag_center: Option<Pos2>,
    collapsed: BTreeSet<String>,
    group_edit: Option<(String, String)>,
    edits: History<DisplayEdit>,
    baseline: Option<Scene>,
    library_baseline: Option<Vec<WidgetTemplate>>,
    last_zoom: Option<(usize, f64)>,
    textures: BTreeMap<String, Option<TextureHandle>>,
    players: BTreeMap<String, playback::Player>,
    pending: Option<Preview>,
    imports: VecDeque<PathBuf>,
    importing: Option<Import>,
    typeface: typeface::Picker,
    labels: BTreeMap<usize, typeface::Preview>,
    widgets: widgets::Editor,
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
    if let Some(w) = &mut l.widget {
        let old = (l.width, l.height);
        w.scale *= 1.08_f64.powf(steps) as f32;
        l.fit_widget();
        l.x += (old.0 - l.width) * 0.5;
        l.y += (old.1 - l.height) * 0.5;
        l.keep_widget_visible();
        return old != (l.width, l.height);
    }
    if l.live() {
        return false; // Live labels are sized by their font in the Inspector.
    }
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
    [16, 5, 7, 6, 9, 17, 23, 19, 18, 0]
        .get(kind as usize)
        .copied()
        .unwrap_or(19)
}

pub(crate) fn menu_frame() -> Frame {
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
                let (r, res) = ui.allocate_exact_size(vec2(93., 30.), Sense::click());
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
    let height = ((ui.ctx().content_rect().bottom() - pos.y - 108.) / 10.).clamp(22., 34.);
    let menu = Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos)
        .default_size(vec2(width, height * 10. + 90.))
        .fade_in(false)
        .accessibility_parent(anchor.id)
        .show(ui.ctx(), |ui| {
            menu_frame().show(ui, |ui| {
                ui.set_width(width - 18.);
                ui.spacing_mut().item_spacing.y = 2.;
                let mut responses = Vec::with_capacity(10);
                for (title, kinds) in [
                    ("Content", &[7u8, 0, 4, 5, 6][..]),
                    ("Live readings", &[WIDGET, 1, 2, 3, 8][..]),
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
        self.stop_playback();
        self.textures.clear();
        self.labels.clear();
        self.widgets = Default::default();
        self.pending = None;
    }
    fn select_group(&mut self, scene: &Scene, name: &str) {
        self.selection.clear();
        self.toggle_group(scene, name);
    }
    fn toggle_group(&mut self, scene: &Scene, name: &str) {
        let members = scene
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.group_name.as_deref() == Some(name))
            .map(|(i, _)| i);
        if members.clone().all(|i| self.selection.contains(&i)) {
            for i in members {
                self.selection.remove(&i);
            }
        } else {
            self.selection.extend(members);
        }
    }
    fn select(&mut self, scene: &Scene, i: usize, modifiers: Modifiers) {
        let group = scene.layers[i]
            .group_name
            .as_deref()
            .filter(|s| !s.is_empty());
        if modifiers.shift
            && let Some(name) = group
        {
            self.toggle_group(scene, name);
            return;
        }
        if modifiers.command || modifiers.shift {
            if !self.selection.remove(&i) {
                self.selection.insert(i);
            }
            return;
        }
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
    // Copy off the paint thread. Only completed imports enter the scene,
    // autosave and undo history. Studio::reset drops the old scene's queue.
    fn poll_imports(&mut self, ctx: &Context, scene: &mut Scene, status: &mut String) {
        if let Some(rx) = &self.importing {
            match rx.try_recv() {
                Ok(Ok((source, stored))) => {
                    let svg = stored
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
                    self.add(scene, if svg { 6 } else { 7 }, Some((source, stored)));
                }
                Ok(Err(e)) => *status = e,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => *status = "Media import stopped. Try adding the file again.".into(),
            }
            self.importing = None;
        }
        if let Some(path) = self.imports.pop_front() {
            let (tx, rx) = channel();
            self.importing = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = library::import(&home(), &path)
                    .map_err(|e| format!("Could not copy {} into Silah. {e}", path.display()))
                    .map(|stored| (path, stored));
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }
    }
    #[cfg(test)]
    fn finished_import(
        &mut self,
        scene: &mut Scene,
        result: Result<(PathBuf, PathBuf), String>,
    ) -> String {
        let (tx, rx) = channel();
        self.importing = Some(rx);
        tx.send(result).unwrap();
        let mut status = String::new();
        self.poll_imports(&Context::default(), scene, &mut status);
        status
    }
    fn add(&mut self, scene: &mut Scene, kind: u8, file: Option<(PathBuf, PathBuf)>) {
        let mut layer = Layer {
            kind,
            name: KINDS[kind as usize].into(),
            ..Default::default()
        };
        if let Some((source, f)) = file {
            layer.name = source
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
                    self.textures.entry(key(&l)).or_insert(texture);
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
        if let Some(l) = scene.layers.iter().find(|l| {
            l.path().is_some()
                && !self.players.contains_key(&key(l))
                && !self.textures.contains_key(&key(l))
        }) {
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
        // Measure live labels before hit testing, even on the first frame of
        // a new reading. Never write these measurements into the saved scene.
        self.labels
            .retain(|&i, _| scene.layers.get(i).is_some_and(Layer::uses_font));
        self.widgets.prune(scene);
        let prepare = |studio: &mut Self, i: usize, l: &Layer| {
            let family = studio.typeface.family(ui.ctx(), i, &l.font_family);
            studio
                .labels
                .entry(i)
                .or_default()
                .prepare(ui.ctx(), family, l.font_size, l.label(s));
        };
        for (i, l) in scene
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.uses_font())
        {
            prepare(self, i, l);
        }
        let extent = |studio: &Self, i: usize, l: &Layer| {
            if l.uses_font() {
                studio.labels[&i].extent(&p, l, z)
            } else {
                vec2(l.width, l.height)
            }
        };
        let bounds = |studio: &Self, i: usize, l: &Layer| {
            if l.uses_font() {
                let size = extent(studio, i, l);
                return Rect::from_min_size(r.min + vec2(l.x, l.y) * z, size * z).expand(3.);
            }
            let [x, y, w, h] = region(l);
            Rect::from_min_size(r.min + vec2(x, y) * z, vec2(w, h) * z)
        };
        let hit = |studio: &Self, scene: &Scene, pos: Pos2| {
            scene
                .layers
                .iter()
                .enumerate()
                .position(|(i, l)| bounds(studio, i, l).contains(pos))
        };
        if !resp.dragged() || resp.drag_started() {
            self.resize = None;
            self.drag_center = None;
        }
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
                            .is_some_and(|l| l.kind == 7 && bounds(self, i, l).contains(pos))
                })
                .or_else(|| hit(self, scene, pos))
        {
            let l = &mut scene.layers[i];
            let b = bounds(self, i, l);
            let src = if l.kind == 7 {
                self.textures
                    .get(&key(l))
                    .and_then(Option::as_ref)
                    .map(|t| t.resolution_vec2())
            } else {
                None
            };
            if zoom_at(l, src, (pos - b.min) / b.size(), steps) {
                if l.uses_font() {
                    prepare(self, i, l);
                }
                if !self.selection.contains(&i) {
                    self.select(scene, i, Modifiers::NONE);
                }
                zoomed = Some(i);
            }
        }
        if (resp.clicked() || resp.drag_started())
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos())
        {
            if self.selection.len() == 1
                && let Some(&i) = self.selection.first()
                && let Some(l) = scene.layers.get(i)
                && l.kind != 7
                && (!l.live() || l.kind == WIDGET)
                && bounds(self, i, l).max.distance(pos) < 10.
            {
                let delta = resp.total_drag_delta().unwrap_or_default();
                self.resize = Some(Resize {
                    index: i,
                    size: extent(self, i, l),
                    font: l.font_size,
                    vertical: delta.y.abs() > delta.x.abs(),
                });
            } else {
                let selected = self
                    .selection
                    .iter()
                    .copied()
                    .find(|&i| bounds(self, i, &scene.layers[i]).contains(pos));
                let hit = if resp.drag_started() && selected.is_some() {
                    selected
                } else {
                    hit(self, scene, pos)
                };
                let modifiers = ui.input(|i| i.modifiers);
                if let Some(i) = hit {
                    if resp.clicked() || !self.selection.contains(&i) {
                        self.select(scene, i, modifiers);
                    }
                } else if !modifiers.command && !modifiers.shift {
                    self.selection.clear();
                }
            }
        }
        let nudge = if self.selection.is_empty() {
            Vec2::ZERO
        } else {
            manipulation::nudge(ui, &resp, self.stack_focus)
        };
        let x = r.left() + 1504. * z;
        let moving_bounds = |studio: &Self, scene: &Scene| {
            studio
                .selection
                .iter()
                .copied()
                .filter(|&i| scene.layers[i].kind != 7)
                .map(|i| bounds(studio, i, &scene.layers[i]))
                .reduce(Rect::union)
        };
        let moving = (resp.dragged() && self.resize.is_none()) || nudge != Vec2::ZERO;
        let objects = if moving {
            stack::guide_bounds(&scene.layers, &self.selection, |i, layer| {
                bounds(self, i, layer)
            })
        } else {
            Vec::new()
        };
        let targets = |center| manipulation::Targets::new(center, objects.iter().copied());
        if let Some(resize) = self.resize
            && let Some(delta) = resp.total_drag_delta()
            && self.selection.contains(&resize.index)
        {
            let l = &mut scene.layers[resize.index];
            resize.apply(l, delta / z, ui.input(|input| input.modifiers.shift));
            if l.uses_font() {
                prepare(self, resize.index, l);
            }
        } else if moving {
            let raw = resp.drag_delta() / z + nudge;
            let mut d = raw;
            if let Some(delta) = resp.total_drag_delta()
                && let Some(moving) = moving_bounds(self, scene)
            {
                // Track the unsnapped pointer from the press. Slow drags must
                // still escape a guide, even in subpixel steps.
                let center = *self.drag_center.get_or_insert(moving.center()) + delta;
                d = (targets(center).snap(center, r, x) - moving.center()) / z;
            }
            for &i in &self.selection {
                let l = &mut scene.layers[i];
                if l.kind == 7 {
                    if let Some(Some(tex)) = self.textures.get(&key(l)) {
                        pan(l, tex.resolution_vec2(), raw);
                    }
                } else {
                    let size = extent(self, i, l);
                    if d.x != 0. {
                        l.x = (l.x + d.x).clamp(-size.x + 4., 2284.);
                    }
                    if d.y != 0. {
                        l.y = (l.y + d.y).clamp(-size.y + 4., 1076.);
                    }
                }
            }
        }
        let pair = scene.split_background().filter(|_| scene.picture.blend);
        for (i, l) in scene.layers.iter().enumerate().rev() {
            let b = bounds(self, i, l);
            let [red, g, blue, a] = crate::model::rgba(&l.color);
            let c = Color32::from_rgba_unmultiplied(red, g, blue, a);
            match l.kind {
                WIDGET => {
                    if let Some(w) = l.widget.as_deref() {
                        let font = self.typeface.family(ui.ctx(), i, &l.font_family);
                        self.widgets.paint(&p, i, b, w, font, s);
                    }
                }
                4 => {
                    p.rect_filled(b, 28. * z, c);
                }
                5 => {
                    p.add(Shape::ellipse_filled(b.center(), b.size() * 0.5, c));
                }
                6 | 7 => {
                    if let Some(Some(tex)) = self.textures.get(&key(l)) {
                        let (dst, uv) = media_rect(l, tex.resolution_vec2(), b);
                        if l.kind == 7 {
                            let peer = pair.and_then(|[front, curve]| {
                                let other = if l.media_region == 1 { curve } else { front };
                                let texture = self.textures.get(&key(other))?.as_ref()?;
                                Some((
                                    texture.id(),
                                    media_uv(other, texture.resolution_vec2()),
                                    l.media_region == 1,
                                ))
                            });
                            let (dst, uv) = if peer.is_some() {
                                (b, media_uv(l, tex.resolution_vec2()))
                            } else {
                                (dst, uv)
                            };
                            crate::glass::paint_media(&p, tex.id(), dst, uv, scene.picture, peer);
                        } else {
                            p.image(tex.id(), dst, uv, Color32::WHITE);
                        }
                    } else {
                        p.rect_filled(b, 2, FIELD);
                        p.text(b.center(), Align2::CENTER_CENTER, &l.name, bold(14.), DIM);
                    }
                }
                _ => self.labels[&i].paint(&p, l, r.min + vec2(l.x, l.y) * z, z, c),
            }
            if self.selection.contains(&i) {
                p.rect_stroke(b, 1, (1.4, BLUE), StrokeKind::Inside);
                if l.kind != 7 && (!l.live() || l.kind == WIDGET) {
                    p.rect_filled(Rect::from_center_size(b.max, Vec2::splat(8.)), 1, BLUE);
                }
            }
        }
        if pair.is_none() {
            p.vline(x, r.y_range(), (1., Color32::from_white_alpha(74)));
        }
        if moving && let Some(moving) = moving_bounds(self, scene) {
            targets(moving.center()).paint(&p, r, x, moving);
        }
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
            self.group_edit = None;
            ui.add_space(10.);
            section(ui, "No layer selected");
            sub(
                ui,
                "Select a layer on the canvas or in the list to edit its appearance and position.",
            );
            return;
        };
        let grouped = self.group_inspector(ui, scene);
        if self.selection.len() > 1 {
            if grouped {
                self.save_widget_button(ui, scene);
                return;
            }
            sub(ui, format!("{} layers selected", self.selection.len()));
            if button(ui, "Group").clicked() {
                self.group_selection(scene);
            }
            if button(ui, "Ungroup").clicked() {
                for &j in &self.selection {
                    scene.layers[j].group_name = None;
                }
            }
        } else {
            if scene.layers[i].kind != 7 {
                ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.y.min(7.);
            }
            ui.spacing_mut().text_edit_width = ui.available_width() - 12.;
            sub(ui, "Layer name");
            ui.text_edit_singleline(&mut scene.layers[i].name);
            let kind = scene.layers[i].kind;
            if kind == WIDGET {
                self.widget_inspector(ui, scene, i);
                return;
            }
            if matches!(kind, 1..=3) {
                section(ui, "Temperature sensor");
                let mut sensor = kind - 1;
                segments(ui, &mut sensor, &["CPU", "GPU", "Liquid"]);
                if sensor + 1 != kind {
                    let name = KINDS[(sensor + 1) as usize];
                    scene.layers[i].set_sensor(sensor + 1);
                    if scene.layers[i].name == name {
                        let mut used: BTreeSet<_> = scene
                            .layers
                            .iter()
                            .enumerate()
                            .filter(|(idx, _)| *idx != i)
                            .map(|(_, l)| l.name.clone())
                            .collect();
                        if used.contains(name) {
                            scene.layers[i].name = numbered_copy(name, &mut used);
                        }
                    }
                    ui.ctx().request_repaint();
                }
            }
            let l = &mut scene.layers[i];
            if l.kind == 7 {
                section(ui, "Placement");
                let previous = l.media_region;
                segments(ui, &mut l.media_region, &["Both", "Front", "Curve"]);
                if l.media_region != previous {
                    ui.ctx().request_repaint();
                }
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
                ui.horizontal_wrapped(|ui| {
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
                });
            } else {
                if l.kind == 0 {
                    sub(ui, "Text");
                    ui.text_edit_singleline(&mut l.text);
                }
                if l.uses_font() {
                    sub(ui, "Typeface");
                    self.typeface.show(ui, i, &mut l.font_family);
                    ui.horizontal(|ui| {
                        typeface::size_field(ui, &mut l.font_size);
                        control(ui, &mut l.text_shadow, "Shadow");
                    });
                }
                color(ui, &mut l.color, true);
                ui.separator();
                position_fields(ui, l);
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cfg: &mut Settings,
        s: &Snapshot,
        armed: bool,
        sending: bool,
        status: &mut String,
    ) -> (bool, (u8, u8), Rect) {
        let state = &mut cfg.state;
        let mut brightness = state.screen_brightness;
        let mut enabled = state.display_enabled;
        let mut send = false;
        let mut jog = (0, 0);
        let r = row(ui, ui.available_height().max(460.));
        let top = r.with_max_y(r.top() + 96.);
        pane(ui, top, 17., 0.72);
        let inner = top.shrink2(vec2(22., 14.));
        let gap = (inner.width() * 0.028).clamp(18., 40.);
        let power_rect = inner.with_max_x(inner.left() + 106.);
        let preset_left = power_rect.right() + gap;
        let preset_rect = inner
            .with_min_x(preset_left)
            .with_max_x(preset_left + (inner.width() * 0.28).clamp(226., 350.));
        let position_rect =
            inner.with_min_x(inner.right() - (inner.width() * 0.22).clamp(207., 255.));
        let mut power = split(ui, power_rect, "power");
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
            inner
                .with_min_x(preset_rect.right() + gap)
                .with_max_x(position_rect.left() - gap),
            "brightness",
        );
        light.spacing_mut().interact_size.y = 20.;
        let mut position = split(ui, position_rect, "position");
        section(&mut position, "Screen position");
        position.horizontal(|ui| {
            if armed {
                let width = (ui.available_width() - 3. * ui.spacing().item_spacing.x - 2.) / 4.;
                for (i, (name, m, d)) in [
                    ("Rotate left", 1, 2),
                    ("Rotate right", 1, 1),
                    ("Raise screen", 2, 1),
                    ("Lower screen", 2, 2),
                ]
                .into_iter()
                .enumerate()
                {
                    let (r, res) =
                        ui.allocate_exact_size(vec2(width, 34.), Sense::click_and_drag());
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
        self.selection
            .retain(|i| *i < state.display_composition.layers.len());
        let area = r.with_min_y(top.bottom() + 16.);
        let left = (area.width() * 0.213).clamp(212., 310.);
        let right = (area.width() * 0.242).clamp(239., 340.);
        let layer_panel = area.with_max_x(area.left() + left);
        let mut layers = panel(ui, layer_panel, 14., "layers");
        let mid = Rect::from_min_max(
            area.min + vec2(left + 15., 0.),
            area.max - vec2(right + 15., 0.),
        );
        let mut canvas = panel(ui, mid, 17., "oled");
        let inspector_panel = area.with_min_x(area.right() - right);
        let mut inspector = panel(ui, inspector_panel, 16., "inspector");
        let mut direction = history::shortcut(ui);
        canvas.horizontal(|ui| {
            ui.heading("OLED canvas");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if enabled_button(ui, "Redo", self.edits.can_redo())
                    .on_hover_text("Ctrl+Shift+Z")
                    .clicked()
                {
                    direction = Some(Direction::Redo);
                }
                if enabled_button(
                    ui,
                    "Undo",
                    self.edits.len() > 0 || state.custom_display.is_some(),
                )
                .on_hover_text("Ctrl+Z")
                .clicked()
                {
                    direction = Some(Direction::Undo);
                }
            });
        });
        let shortcuts = ui.memory(|m| m.focused().is_none() && m.allows_interaction(ui.layer_id()));
        if direction == Some(Direction::Undo)
            && self.edits.len() == 0
            && let Some(previous) = state.custom_display.take()
        {
            self.edits.record(
                ui,
                Some(DisplayEdit::Canvas(CanvasState {
                    scene: previous,
                    brightness,
                    enabled,
                })),
                false,
            );
        }
        self.preset_restored = false;
        let mut clear_selection = false;
        let restored = direction.is_some_and(|d| {
            self.edits.step(d, |edit| {
                match edit {
                    DisplayEdit::Canvas(snapshot) => {
                        let layers = &state.display_composition.layers;
                        clear_selection = layers.len() != snapshot.scene.layers.len()
                            || layers
                                .iter()
                                .zip(&snapshot.scene.layers)
                                .any(|(a, b)| a.name != b.name || a.kind != b.kind);
                        std::mem::swap(&mut state.display_composition, &mut snapshot.scene);
                        std::mem::swap(&mut state.screen_brightness, &mut snapshot.brightness);
                        std::mem::swap(&mut state.display_enabled, &mut snapshot.enabled);
                    }
                    DisplayEdit::Widgets(library) => std::mem::swap(&mut cfg.widgets, library),
                    DisplayEdit::Preset(change) => {
                        change.exchange(state, &mut cfg.display_presets, &mut cfg.profiles);
                        self.preset_restored = true;
                        clear_selection = true;
                    }
                }
                true
            })
        });
        if restored {
            brightness = state.screen_brightness;
            enabled = state.display_enabled;
            self.last_zoom = None;
            if clear_selection {
                self.selection.clear();
            }
            if self.preset_restored {
                self.imports.clear();
                self.importing = None;
                self.collapsed.clear();
                self.clear_textures();
            }
            Popup::close_all(ui.ctx());
            ui.ctx().request_repaint();
        }
        let scene = &mut state.display_composition;
        // Reuse the undo snapshot across unchanged frames. Profiles, Undo and
        // Revert can replace the scene between calls.
        let before = self
            .baseline
            .take()
            .filter(|prev| prev == scene)
            .unwrap_or_else(|| scene.clone());
        let split_background = scene.split_background().is_some();
        picture::controls(
            &mut light,
            &mut state.screen_brightness,
            &mut scene.picture,
            split_background,
        );
        if let Some(kind) = layer_menu(&mut layers) {
            if kind == WIDGET {
                self.widgets.open_gallery();
            } else if matches!(kind, 6 | 7) {
                if let Some(path) = platform::browse() {
                    self.imports.push_back(path);
                }
            } else {
                self.add(scene, kind, None);
            }
        }
        ui.input(|i| {
            self.imports
                .extend(i.raw.dropped_files.iter().map(|f| f.path().to_owned()))
        });
        self.poll_imports(ui.ctx(), scene, status);
        self.animate(ui.ctx(), scene, status);
        self.thumbnails(ui.ctx(), scene, status);
        sub(
            &mut layers,
            if self.importing.is_some() {
                "Copying media…"
            } else {
                "Drag to reorder   ·   Ctrl to select"
            },
        );
        let list = layers.available_rect_before_wrap();
        let mut stack = split(&mut layers, list.with_max_y(list.bottom() - 48.), "stack");
        let slots = self.stack(&mut stack, scene, layer_panel);
        let mut tools = split(&mut layers, list.with_min_y(list.bottom() - 39.), "tools");
        let selected = !self.selection.is_empty();
        let mut delete = selected && shortcuts && ui.input(|i| i.key_pressed(Key::Delete));
        tools.horizontal_centered(|ui| {
            let w = (ui.available_width() - 27.) / 4.;
            for (i, (name, enabled)) in [
                ("Move forward", slots[0].is_some()),
                ("Move backward", slots[1].is_some()),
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
                            self.selection =
                                move_layers(&mut scene.layers, &self.selection, slots[i].unwrap());
                        }
                        2 => self.duplicate_selection(scene),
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
        footer.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if armed {
                send = send_button(ui, sending).clicked();
            }
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 48.),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    section(ui, "2288 × 1080");
                    let selected = self
                        .selection
                        .first()
                        .filter(|_| self.selection.len() == 1)
                        .map(|&i| scene.layers[i].kind);
                    let compact = ui.available_width() < 190.;
                    let hint = match selected {
                        Some(1..=3 | 8) => "Drag to move",
                        Some(0) => "Drag corner to scale text",
                        Some(WIDGET) => "Scroll to scale",
                        Some(4) => "Shift + drag for square",
                        Some(5) => "Shift + drag for circle",
                        Some(7) if !compact => "Scroll to zoom   ·   Drag to pan",
                        Some(7) => "Scroll to zoom",
                        Some(6) if !compact => "Drag to move   ·   Corner to resize",
                        _ => "Drag to move",
                    };
                    sub(ui, hint);
                },
            );
        });
        let props = ScrollArea::vertical()
            .id_salt(("props", self.selection.first().copied()))
            .auto_shrink([false, false])
            .show(&mut inspector, |ui| {
                ui.set_width(ui.available_width());
                self.inspector(ui, scene);
            });
        crate::glass::scroll_edges(&inspector, inspector_panel, &props);
        let library = self.widget_modal_open().then(|| {
            self.library_baseline
                .take()
                .filter(|old| *old == cfg.widgets)
                .unwrap_or_else(|| cfg.widgets.clone())
        });
        self.widget_dialog(ui.ctx(), scene, &mut cfg.widgets, s);
        let edited = before != *scene;
        self.layout_edited = edited || restored;
        let mut continuing = false;
        let previous = if edited
            || brightness != state.screen_brightness
            || enabled != state.display_enabled
        {
            // One continuous turn of the wheel should take one Undo.
            let now = ui.input(|i| i.time);
            continuing = self
                .last_zoom
                .is_some_and(|(i, t)| zoomed == Some(i) && now - t < 0.35);
            self.last_zoom = zoomed.map(|i| (i, now));
            Some(DisplayEdit::Canvas(CanvasState {
                scene: before,
                brightness,
                enabled,
            }))
        } else {
            self.baseline = Some(before);
            library.and_then(|old| {
                if old == cfg.widgets {
                    self.library_baseline = Some(old);
                    None
                } else {
                    Some(DisplayEdit::Widgets(old))
                }
            })
        };
        self.edits.record(ui, previous, continuing);
        (send, jog, preset_rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_layer_keeps_original_name_and_uses_only_the_library_path() {
        let mut studio = Studio::default();
        let mut scene = Scene::default();
        assert_eq!(
            studio.finished_import(&mut scene, Err("No space".into())),
            "No space"
        );
        assert!(scene.layers.is_empty());
        for (name, path, kind) in [
            ("Star field.mp4", "Media/abc.mp4", 7),
            ("Star field.svg", "Media/def.svg", 6),
        ] {
            assert!(
                studio
                    .finished_import(&mut scene, Ok((name.into(), path.into())))
                    .is_empty()
            );
            let layer = &scene.layers[0];
            assert_eq!(layer.name, "Star field");
            assert_eq!(layer.kind, kind);
            assert_eq!(layer.path(), Some(path));
        }
    }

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
    fn live_labels_fit_the_reading_and_move_from_the_corner_without_resizing() {
        for kind in [1, 2, 3, 8] {
            check_live_label(kind);
        }
    }
    fn check_live_label(kind: u8) {
        let ctx = Context::default();
        theme(&ctx);
        let mut studio = Studio::default();
        studio.selection.insert(0);
        let mut scene = Scene::default();
        // A stale box in an existing profile must not trim the hit area.
        scene.layers.push(Layer {
            kind,
            width: 30.,
            height: 24.,
            x: 120.,
            y: 100.,
            font_size: 128.,
            ..Default::default()
        });
        let original = scene.layers[0].clone();
        let mut render = |events, value| {
            let snapshot = Snapshot {
                cpu: value,
                gpu: value,
                liquid: value,
                ..Default::default()
            };
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1144., 570.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        studio.canvas(ui, &mut scene, &snapshot);
                    });
                },
            );
            out.textures_delta.clear();
            assert!(
                !out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == BLUE))
            );
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Rect(r) if r.stroke.color == BLUE => Some(r.rect),
                    _ => None,
                })
                .expect("live label selection outline")
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let missing = render(vec![], None);
        let single = render(vec![], Some(9.));
        let double = render(vec![], Some(28.));
        let mut bounds = render(vec![], Some(100.));
        assert!(bounds.width() > 120. && bounds.height() > 30.);
        if kind != 8 {
            assert!(missing.width() < single.width() && single.width() < double.width());
            assert!(double.width() < bounds.width());
            assert_eq!(missing.min, bounds.min);
        }
        for corner in [false, true] {
            let start = if corner {
                bounds.max
            } else {
                bounds.right_center()
            } - vec2(2., 2.);
            let end = start + vec2(30., 15.);
            render(
                vec![Event::PointerMoved(start), button(start, true)],
                Some(100.),
            );
            render(vec![Event::PointerMoved(end)], Some(100.));
            let moved = render(vec![button(end, false)], Some(100.));
            assert!(moved.min.x > bounds.min.x && moved.min.y > bounds.min.y);
            bounds = moved;
        }
        let l = &mut scene.layers[0];
        assert!(!zoom_at(l, None, Vec2::ZERO, 1.));
        assert_eq!(
            *l,
            Layer {
                x: l.x,
                y: l.y,
                ..original
            }
        );
        let mut out = ctx.run_ui(RawInput::default(), |ui| studio.inspector(ui, &mut scene));
        out.textures_delta.clear();
        let has = |name: &str| {
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().trim() == name))
        };
        assert!(has("Position") && has("X") && has("Y"));
        assert!(!has("Width") && !has("Height"));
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
    fn grouped_coordinates_fit_and_adjust_each_axis_independently() {
        for scale in [1., 1.25, 2.] {
            let ctx = Context::default();
            theme(&ctx);
            let mut layer = Layer {
                kind: 4,
                x: -4576.,
                y: -2160.,
                width: 4576.,
                height: 2160.,
                ..Default::default()
            };
            let render = |layer: &mut Layer, events| {
                let mut raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(184., 180.))),
                    events,
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut out = ctx.run_ui(raw, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| position_fields(ui, layer));
                });
                out.textures_delta.clear();
                let mut groups = vec![];
                let mut labels = vec![];
                for shape in out.shapes {
                    match shape.shape {
                        Shape::Rect(r) if r.fill == FIELD && r.rect.width() > 160. => {
                            groups.push(r.rect)
                        }
                        Shape::Text(t) if !t.galley.text().is_empty() => {
                            let rect = Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                shape.clip_rect.expand(1.).contains_rect(rect),
                                "{:?} {:?} {}",
                                rect,
                                shape.clip_rect,
                                t.galley.text()
                            );
                            assert!(
                                labels
                                    .iter()
                                    .all(|other| !rect.shrink(0.8).intersects(*other)),
                                "overlap at {scale}x on {}",
                                t.galley.text()
                            );
                            labels.push(rect);
                        }
                        _ => {}
                    }
                }
                groups
            };
            let groups = render(&mut layer, vec![]);
            assert_eq!(groups.len(), 2);
            for kind in [0, 1, 2, 3, 8, WIDGET] {
                layer.kind = kind;
                assert_eq!(render(&mut layer, vec![]), groups[..1]);
            }
            layer.x = 50.;
            layer.y = 100.;
            render(&mut layer, vec![]);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            for x in [0.25, 0.75] {
                let pos = groups[0].lerp_inside(vec2(x, 0.5));
                render(
                    &mut layer,
                    vec![Event::PointerMoved(pos), button(pos, true)],
                );
                let end = pos + vec2(20., 0.);
                render(&mut layer, vec![Event::PointerMoved(end)]);
                render(&mut layer, vec![button(end, false)]);
                assert_eq!(layer.x, 51.);
                assert_eq!(layer.y, if x < 0.5 { 100. } else { 101. });
            }
        }
    }

    #[test]
    fn inspector_fits_default_window_and_scrolls_at_minimum_height() {
        for kind in [0, 1, 4, 7] {
            for scale in [1., 1.25, 1.5, 2.] {
                // The compact shape inspector fits with grouped coordinates.
                for (window, fits) in [(vec2(1240., 810.), true), (vec2(980., 650.), kind == 4)] {
                    let ctx = Context::default();
                    theme(&ctx);
                    let mut studio = Studio::default();
                    studio.selection.insert(0);
                    let mut scene = Scene::default();
                    scene.layers.push(Layer {
                        kind,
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
                                let scroll = ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        studio.inspector(ui, &mut scene);
                                    });
                                let overflow = scroll.content_size.y - scroll.inner_rect.height();
                                assert_eq!(
                                    overflow <= 0.,
                                    fits,
                                    "kind {kind}, scale {scale}, overflow {overflow}"
                                );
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
    }
    #[test]
    fn placement_moves_the_same_texture_in_one_click_even_onto_an_occupied_side() {
        let ctx = Context::default();
        theme(&ctx);
        let mut studio = Studio::default();
        studio.selection.insert(0);
        let media = Layer {
            kind: 7,
            media_region: 1,
            media_path: Some("front.mp4".into()),
            media_zoom: 1.36,
            media_offset_x: 0.04,
            media_offset_y: -0.16,
            ..Default::default()
        };
        let tex = ctx.load_texture(
            "video",
            ColorImage::filled([16, 16], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        let id = tex.id();
        studio.textures.insert(key(&media), Some(tex));
        let mut scene = Scene::default();
        scene.layers.push(media.clone());
        let mut render = |scene: &mut Scene, events, label: &str| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 610.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let props = Rect::from_min_size(pos2(1160., 0.), vec2(270., 610.));
                    studio.inspector(&mut split(ui, props, "inspector"), scene);
                    let canvas = Rect::from_min_size(Pos2::ZERO, vec2(1144., 540.));
                    studio.canvas(
                        &mut split(ui, canvas, "canvas"),
                        scene,
                        &Snapshot::default(),
                    );
                });
            });
            out.textures_delta.clear();
            let bounds = out
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Mesh(m) if m.texture_id == id => Some(m.calc_bounds()),
                    _ => None,
                })
                .expect("selected media must still be painted");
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
            (target, bounds)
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
        let (mut target, _) = render(&mut scene, vec![], "Curve");
        for occupied in [false, true] {
            if occupied {
                scene.layers.push(Layer {
                    media_region: 2,
                    media_path: Some("side.gif".into()),
                    ..media.clone()
                });
            }
            let mut expected = scene.clone();
            // At half scale the seam is at 752, and the right edge is at 1144.
            for (region, next, left, right) in [
                (2, "Both", 752., 1144.),
                (0, "Front", 0., 1144.),
                (1, "Curve", 0., 752.),
            ] {
                let (button, bounds) = render(&mut scene, click(target), next);
                target = button;
                expected.layers[0].media_region = region;
                assert_eq!(scene, expected);
                assert!((bounds.left() - left).abs() < 0.01);
                assert!((bounds.right() - right).abs() < 0.01);
            }
        }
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
        let mut state = Settings::default();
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
            state.state.display_composition.layers.push(l);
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
                        false,
                        &mut String::new(),
                    );
                });
            });
            out.textures_delta.clear();
            let layers = &state.state.display_composition.layers;
            (
                layers[0].media_zoom,
                layers[1].media_zoom,
                studio.edits.len(),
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
            // The editor must present changing frames, then rewind in place.
            let mut samples = Vec::new();
            media::preview_frames(&file, |pts, image| {
                samples.push((pts, image));
                samples.len() < 9
            })
            .unwrap();
            assert_eq!(samples.len(), 9);
            assert!(samples.windows(2).all(|frames| frames[0].0 < frames[1].0));
            assert_ne!(samples[0].1, samples[1].1);
            assert_eq!(samples[0].1, samples[4].1);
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
