pub(crate) mod library;
mod rotation;
pub use rotation::Rotation;
mod widgets;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};
pub use widgets::*;

pub const RAD: &str = "group:radiator";
pub const HEADERS: [&str; 2] = ["/lpc/it8696e/0/control/1", "/lpc/it8696e/0/control/3"];
impl State {
    pub fn copy_layout(&mut self, from: &State) {
        self.display_composition
            .clone_from(&from.display_composition);
        self.display_preset_id.clone_from(&from.display_preset_id);
        self.display_preset_history
            .clone_from(&from.display_preset_history);
        self.custom_display.clone_from(&from.custom_display);
    }

    // Speed edits stay independent of the profile file until explicitly saved.
    pub fn copy_speeds(&mut self, from: &State) {
        self.automatic_cooling = from.automatic_cooling;
        self.fan_assignments.clone_from(&from.fan_assignments);
        self.radiator = from.radiator;
        self.radiator_target = from.radiator_target;
        self.curve.clone_from(&from.curve);
    }
    pub fn same_speeds(&self, other: &State) -> bool {
        self.automatic_cooling == other.automatic_cooling
            && self.fan_assignments == other.fan_assignments
            && self.radiator == other.radiator
            && self.radiator_target == other.radiator_target
            && self.curve == other.curve
    }
    pub fn output(&self, id: &str) -> Fan {
        if id == RAD {
            self.radiator
        } else {
            self.fan_assignments.get(id).copied().unwrap_or_default()
        }
    }
    pub fn same_speed(&self, other: &State, id: &str) -> bool {
        let fan = self.output(id);
        if self.automatic_cooling != other.automatic_cooling {
            return false;
        }
        if !self.automatic_cooling {
            return true;
        }
        let current = other.output(id);
        if fan.mode != current.mode {
            return false;
        }
        // Editing a hidden slider or switching back to motherboard control
        // should not leave Apply active when the command is unchanged.
        if fan.mode == 0 {
            return true;
        }
        if id == RAD && self.radiator_target != other.radiator_target {
            return false;
        }
        match fan.mode {
            1 => fan.static_duty == current.static_duty,
            2 => fan.source == current.source && self.curve == other.curve,
            _ => fan == current,
        }
    }
    pub fn set_speed_from(&mut self, draft: &State, id: &str) {
        self.automatic_cooling = draft.automatic_cooling;
        let fan = draft.output(id);
        if id == RAD {
            self.radiator = fan;
            self.radiator_target = draft.radiator_target;
        } else {
            self.fan_assignments.insert(id.to_string(), fan);
        }
        if fan.mode == 2 {
            self.curve.clone_from(&draft.curve);
        }
    }
    pub fn paired(&self) -> bool {
        HEADERS.iter().all(|id| {
            self.fan_aliases
                .get(*id)
                .is_some_and(|name| name.to_ascii_lowercase().contains("p28"))
        })
    }
}
pub const PUMP: &str = "usb:0416:8051:pump";
pub const P28: &str = "usb:p28";
pub const RING: &str = "usb:0416:8051:ring";
pub const STRIMER: &str = "hid:0cf2:a200:lighting";
pub const EFFECTS: [&str; 8] = [
    "Rainbow",
    "Static",
    "Breathing",
    "Color cycle",
    "Meteor",
    "Runway",
    "Tide",
    "Off",
];
pub const KINDS: [&str; 10] = [
    "Text",
    "CPU Temp",
    "GPU Temp",
    "Liquid Temp",
    "Rectangle",
    "Ellipse",
    "SVG",
    "Media",
    "Clock",
    "Widgets",
];

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub profiles: Vec<Profile>,
    pub display_presets: Vec<DisplayPreset>,
    pub rotation: Rotation,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub widgets: Vec<WidgetTemplate>,
    pub active_profile_id: Option<String>,
    pub disable_l_connect_on_startup: bool,
    #[serde(flatten)]
    pub state: State,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct DisplayPreset {
    pub id: String,
    pub name: String,
    pub scene: Scene,
    // Older libraries and new presets participate by default.
    #[serde(default)]
    pub skip_rotation: bool,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub state: State,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct State {
    pub motherboard_headers: bool,
    pub radiator: Fan,
    pub radiator_target: u8,
    pub automatic_cooling: bool,
    pub fan_assignments: BTreeMap<String, Fan>,
    pub fan_aliases: BTreeMap<String, String>,
    pub lighting_assignments: BTreeMap<String, Light>,
    pub screen_brightness: u8,
    pub display_enabled: bool,
    pub display_composition: Scene,
    pub display_preset_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub display_preset_history: Vec<String>,
    // One recovery step for unnamed work, never an entry in the preset library.
    pub custom_display: Option<Scene>,
    pub curve: Vec<Point>,
    pub poll_interval_ms: u64,
    pub hysteresis_celsius: f32,
    pub max_ramp_percent_per_tick: f32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            motherboard_headers: false,
            radiator: Fan::default(),
            radiator_target: 0,
            automatic_cooling: false,
            fan_assignments: BTreeMap::new(),
            fan_aliases: BTreeMap::new(),
            lighting_assignments: BTreeMap::new(),
            screen_brightness: 80,
            display_enabled: true,
            display_composition: Scene::default(),
            display_preset_id: None,
            display_preset_history: Vec::new(),
            custom_display: None,
            curve: balanced(),
            poll_interval_ms: 2000,
            hysteresis_celsius: 0.5,
            max_ramp_percent_per_tick: 8.,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Fan {
    pub mode: u8,
    pub source: u8,
    pub static_duty: f32,
}
impl Default for Fan {
    fn default() -> Self {
        Self {
            mode: 0,
            source: 0,
            static_duty: 45.,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Light {
    pub effect: u8,
    pub speed: u8,
    pub brightness: u8,
    pub direction: u8,
    pub color: String,
}
impl Default for Light {
    fn default() -> Self {
        Self {
            effect: 0,
            speed: 3,
            brightness: 80,
            direction: 0,
            color: "#41C8FA".into(),
        }
    }
}
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Picture {
    pub blend: bool,
    pub vibrance: i8,
    pub contrast: i8,
}
impl Picture {
    pub fn color_changed(self) -> bool {
        self.vibrance != 0 || self.contrast != 0
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Scene {
    pub layers: Vec<Layer>,
    pub picture: Picture,
    pub background_path: Option<String>,
    pub crop_preset: u8,
    pub image_zoom: f32,
    pub image_offset_x: f32,
    pub image_offset_y: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Layer {
    pub kind: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widget: Option<Box<Widget>>,
    pub name: String,
    pub text: String,
    pub svg_path: Option<String>,
    pub group_name: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub font_family: String,
    pub color: String,
    pub text_shadow: bool,
    pub media_path: Option<String>,
    pub media_region: u8,
    pub media_zoom: f64,
    pub media_offset_x: f64,
    pub media_offset_y: f64,
    // Older profiles normalize offsets to the cropped margin. Free pan uses
    // the source center so even an exact fit can move in either direction.
    pub media_free_pan: bool,
}
impl Default for Layer {
    fn default() -> Self {
        Self {
            kind: 0,
            widget: None,
            name: "Text".into(),
            text: "Text".into(),
            svg_path: None,
            group_name: None,
            x: 160.,
            y: 160.,
            width: 600.,
            height: 180.,
            font_size: 96.,
            font_family: "Segoe UI".into(),
            color: "#FFFFFFFF".into(),
            text_shadow: false,
            media_path: None,
            media_region: 0,
            media_zoom: 1.,
            media_offset_x: 0.,
            media_offset_y: 0.,
            media_free_pan: false,
        }
    }
}
pub fn layer_base(name: &str) -> &str {
    let name = name.trim_end_matches(" copy");
    match name.rsplit_once(' ') {
        Some((base, n)) if n.parse::<u32>().is_ok() => base.trim_end_matches(" copy"),
        _ => name,
    }
}

pub fn numbered_copy(name: &str, used: &mut BTreeSet<String>) -> String {
    let base = layer_base(name);
    let base = if base.is_empty() { "Layer" } else { base };
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|candidate| used.insert(candidate.clone()))
        .unwrap()
}

impl Layer {
    pub fn set_sensor(&mut self, kind: u8) {
        if !(1..=3).contains(&self.kind) || !(1..=3).contains(&kind) {
            return;
        }
        let current = KINDS[self.kind as usize];
        let base = layer_base(&self.name);
        if base == current || current.strip_suffix(" Temp") == Some(base) {
            let suffix = if self.kind == kind {
                &self.name[base.len()..]
            } else {
                ""
            };
            self.name = format!("{}{suffix}", KINDS[kind as usize]);
        }
        self.kind = kind;
    }

    pub fn region(&self) -> (u32, u32) {
        match self.media_region {
            1 => (0, 1504),
            2 => (1504, 784),
            _ => (0, 2288),
        }
    }
    pub fn path(&self) -> Option<&str> {
        self.media_path.as_deref().or(self.svg_path.as_deref())
    }
    pub fn animated(&self) -> bool {
        self.kind == 7 && self.path().is_some_and(|p| is_video(Path::new(p)))
    }
    pub fn live(&self) -> bool {
        matches!(self.kind, 1..=3 | 8 | WIDGET)
    }
    pub fn uses_font(&self) -> bool {
        !matches!(self.kind, 4..=7 | WIDGET)
    }
    pub fn label(&self, s: &Snapshot) -> String {
        match self.kind {
            1 => degrees(s.cpu),
            2 => degrees(s.gpu),
            3 => degrees(s.liquid),
            8 => clock(),
            WIDGET => self
                .widget
                .as_ref()
                .map_or_else(String::new, |w| w.signature(s)),
            _ => self.text.clone(),
        }
    }
}
pub fn is_video(path: &Path) -> bool {
    matches!(
        path.extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .as_str(),
        "gif" | "mp4" | "mov" | "webm" | "avi" | "mkv" | "m4v"
    )
}
pub fn local_minute() -> u16 {
    let mut t = Default::default();
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    t.wHour * 60 + t.wMinute
}
pub fn clock() -> String {
    let minute = local_minute();
    format!(
        "{}:{:02} {}",
        (minute / 60 + 11) % 12 + 1,
        minute % 60,
        if minute >= 720 { "PM" } else { "AM" }
    )
}
pub fn degrees(t: Option<f32>) -> String {
    t.map_or("—".into(), |v| format!("{v:.0}°C"))
}
pub fn rgba(s: &str) -> [u8; 4] {
    let s = s.trim_start_matches('#');
    let [a, r, g, b] = u32::from_str_radix(s, 16).unwrap_or(u32::MAX).to_be_bytes();
    [r, g, b, if s.len() == 8 { a } else { 255 }]
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Point {
    pub temperature: f32,
    pub duty: f32,
}
pub fn balanced() -> Vec<Point> {
    [(20, 28), (28, 32), (34, 44), (39, 62), (44, 82), (48, 100)]
        .map(|(t, d)| Point {
            temperature: t as f32,
            duty: d as f32,
        })
        .to_vec()
}
pub fn evaluate(points: &[Point], t: f32) -> f32 {
    if points.len() < 2 {
        return 100.;
    }
    if t <= points[0].temperature {
        return points[0].duty;
    }
    for p in points.windows(2) {
        let (a, b) = (p[0], p[1]);
        if t <= b.temperature {
            let dt = b.temperature - a.temperature;
            return if dt < 0.01 {
                a.duty.max(b.duty)
            } else {
                a.duty + (t - a.temperature) * (b.duty - a.duty) / dt
            };
        }
    }
    points.last().unwrap().duty
}
#[derive(Default)]
pub struct Ramp {
    pub last: Option<f32>,
    reference: Option<f32>,
    miss: u8,
}
impl Ramp {
    pub fn next(&mut self, f: Fan, s: &State, temp: Option<f32>) -> Option<f32> {
        let value = match f.mode {
            1 => f.static_duty,
            2 => {
                if let Some(t) = temp.filter(|v| v.is_finite()) {
                    self.miss = 0;
                    let r = *self.reference.get_or_insert(t);
                    if (r - t).abs() >= s.hysteresis_celsius.clamp(0., 10.) {
                        self.reference = Some(t)
                    }
                    let d = evaluate(&s.curve, self.reference.unwrap_or(t));
                    let step = s.max_ramp_percent_per_tick.clamp(1., 30.);
                    self.last
                        .map_or(d, |last| d.clamp(last - step, last + step))
                } else {
                    self.miss = self.miss.saturating_add(1);
                    if self.miss < 3 {
                        return None;
                    }
                    self.reference = None;
                    100.
                }
            }
            _ => return None,
        }
        .clamp(20., 100.);
        self.last
            .is_none_or(|l| (l - value).abs() >= 0.5)
            .then_some(value)
    }
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    #[serde(default)]
    pub read_only: bool,
    pub id: String,
    pub name: String,
    pub rpm: Option<u32>,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub sample: u64,
    #[serde(default)]
    pub trends: Vec<TemperatureSample>,
    pub cpu: Option<f32>,
    pub liquid: Option<f32>,
    pub gpu: Option<f32>,
    pub pump: Option<u32>,
    pub fans: Vec<Output>,
    pub lights: Vec<(String, String)>,
    pub oled: bool,
    pub telemetry: bool,
    #[serde(default)]
    pub needs_sensor_update: bool,
    #[serde(default)]
    pub header_rpm: [Option<u32>; 2],
    #[serde(default)]
    pub header_status: Option<[u8; 2]>,
    pub cpu_source: String,
    pub blocked: bool,
}
impl Snapshot {
    pub fn temp(&self, source: u8) -> Option<f32> {
        match source {
            0 => self.liquid,
            1 => self.cpu,
            2 => self.gpu,
            _ => None,
        }
    }
}
pub fn home() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Silah")
}
// Older WPF files sometimes contain explicit nulls for non-null DTO fields.
fn decode(bytes: &[u8]) -> Option<Settings> {
    let bytes = bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes);
    if let Ok(s) = serde_json::from_slice(bytes) {
        return Some(s);
    }
    fn prune(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Array(items) => {
                items.retain(|v| !v.is_null());
                items.iter_mut().for_each(prune);
            }
            serde_json::Value::Object(fields) => {
                fields.retain(|_, v| !v.is_null());
                fields.values_mut().for_each(prune);
            }
            _ => {}
        }
    }
    let mut root = serde_json::from_slice(bytes).ok()?;
    prune(&mut root);
    serde_json::from_value(root).ok()
}
impl Scene {
    // A continuous image or a stack of overlapping layers has no unique seam.
    pub fn split_background(&self) -> Option<[&Layer; 2]> {
        let mut media = self.layers.iter().filter(|l| l.kind == 7);
        let (a, b) = (media.next()?, media.next()?);
        if media.next().is_some() {
            return None;
        }
        match (a.media_region, b.media_region) {
            (1, 2) => Some([a, b]),
            (2, 1) => Some([b, a]),
            _ => None,
        }
    }

    pub fn blending(&self) -> bool {
        self.picture.blend && self.split_background().is_some()
    }

    fn normalize(&mut self) {
        self.picture.vibrance = self.picture.vibrance.clamp(-100, 100);
        self.picture.contrast = self.picture.contrast.clamp(-100, 100);
        if self.layers.iter().all(|l| l.kind != 7)
            && let Some(path) = self.background_path.take().filter(|p| !p.is_empty())
        {
            self.layers.push(Layer {
                kind: 7,
                name: "Background".into(),
                media_path: Some(path),
                media_region: self.crop_preset,
                media_zoom: self.image_zoom as f64,
                media_offset_x: self.image_offset_x as f64,
                media_offset_y: self.image_offset_y as f64,
                ..Default::default()
            });
        }
        for l in &mut self.layers {
            // Upgrade legacy default names, including copies, without renaming custom layers.
            l.set_sensor(l.kind);
            if l.kind == WIDGET {
                l.widget.get_or_insert_with(Default::default).normalize();
                l.fit_widget();
            }
            l.width = l.width.clamp(1., 4576.);
            l.height = l.height.clamp(1., 2160.);
            l.font_size = l.font_size.clamp(4., 600.);
            l.media_zoom = l.media_zoom.clamp(1., 20.);
        }
        if self.layers.iter().any(|l| l.name.ends_with(" copy")) {
            let mut used = self.layers.iter().map(|l| l.name.clone()).collect();
            for l in self
                .layers
                .iter_mut()
                .rev()
                .filter(|l| l.name.ends_with(" copy"))
            {
                l.name = numbered_copy(&l.name, &mut used);
            }
        }
    }
}
impl State {
    // Store each previous selection once, in visit order.
    fn change_preset(&mut self, next: Option<String>) {
        if self.display_preset_id == next {
            return;
        }
        let previous = std::mem::replace(&mut self.display_preset_id, next);
        self.display_preset_history.retain(|id| {
            Some(id) != previous.as_ref() && Some(id) != self.display_preset_id.as_ref()
        });
        if let Some(id) = previous {
            self.display_preset_history.push(id);
        }
    }
}
impl Settings {
    // Moving a layer changes the canvas, never the identity of its preset.
    pub fn selected_preset(&self) -> Option<usize> {
        let id = self.state.display_preset_id.as_ref()?;
        self.display_presets.iter().position(|p| &p.id == id)
    }

    pub fn preset_changed(&self) -> bool {
        self.selected_preset()
            .is_none_or(|i| self.display_presets[i].scene != self.state.display_composition)
    }

    pub fn normalize_presets(&mut self) {
        for s in
            std::iter::once(&mut self.state).chain(self.profiles.iter_mut().map(|p| &mut p.state))
        {
            if s.custom_display.as_ref() == Some(&s.display_composition) {
                s.custom_display = None;
            }
            if let Some(id) = &s.display_preset_id
                && !self.display_presets.iter().any(|p| &p.id == id)
            {
                // A deleted link is intentionally empty, unlike an old detached edit.
                s.display_preset_id = None;
                s.display_preset_history.clear();
            }
            s.display_preset_history
                .retain(|id| self.display_presets.iter().any(|p| &p.id == id));
        }
    }

    pub fn previous_preset(&self) -> Option<&DisplayPreset> {
        let saved = self
            .profiles
            .iter()
            .find(|p| Some(&p.id) == self.active_profile_id.as_ref())
            .and_then(|p| p.state.display_preset_id.as_ref());
        self.state
            .display_preset_history
            .iter()
            .rev()
            .chain(saved)
            .filter(|id| Some(*id) != self.state.display_preset_id.as_ref())
            .find_map(|id| self.display_presets.iter().find(|p| &p.id == id))
    }

    pub fn delete_selected_preset(&mut self) {
        let Some(index) = self.selected_preset() else {
            return;
        };
        // Restore only the open canvas. Other profiles keep their saved layouts.
        if let Some(previous) = self.previous_preset().cloned() {
            self.state.change_preset(Some(previous.id));
            self.state.display_composition = previous.scene;
        }
        self.display_presets.remove(index);
        self.normalize_presets();
    }

    pub fn select_preset(&mut self, index: usize) {
        let keep_edits = self.preset_changed();
        let state = &mut self.state;
        let preset = &self.display_presets[index];
        if state.display_composition != preset.scene {
            let previous = std::mem::replace(&mut state.display_composition, preset.scene.clone());
            if keep_edits {
                state.custom_display = Some(previous);
            }
        }
        state.change_preset(Some(preset.id.clone()));
    }

    pub fn create_blank_preset(&mut self, name: String) {
        let keep_edits = self.preset_changed();
        let previous = std::mem::take(&mut self.state.display_composition);
        if keep_edits && !previous.layers.is_empty() {
            self.state.custom_display = Some(previous);
        }
        self.create_preset(name);
    }

    pub fn create_preset(&mut self, name: String) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let id = format!("{stamp:x}");
        self.state.change_preset(Some(id.clone()));
        self.display_presets.push(DisplayPreset {
            id,
            name,
            scene: self.state.display_composition.clone(),
            skip_rotation: false,
        });
    }
}

pub fn load(dir: &Path) -> (Settings, String) {
    for (name, note) in [
        ("rust.json", ""),
        ("rust.bak", "Recovered Rust settings"),
        ("settings.json", "Imported original settings"),
        ("settings.json.bak", "Imported backup"),
    ] {
        let Ok(bytes) = fs::read(dir.join(name)) else {
            continue;
        };
        if let Some(mut cfg) = decode(&bytes) {
            for s in
                std::iter::once(&mut cfg.state).chain(cfg.profiles.iter_mut().map(|p| &mut p.state))
            {
                s.curve
                    .sort_by(|a, b| a.temperature.total_cmp(&b.temperature));
                if s.curve.len() < 2 {
                    s.curve = balanced()
                }
                s.display_composition.normalize();
                // 0.4.20 moved the selected ID to the end of history as soon
                // as a layer changed. Recover only the link, never the old scene.
                if s.display_preset_id.is_none()
                    && let Some(id) = s.display_preset_history.last()
                    && cfg.display_presets.iter().any(|p| &p.id == id)
                {
                    s.display_preset_id = s.display_preset_history.pop();
                }
                if let Some(scene) = &mut s.custom_display {
                    scene.normalize();
                }
            }
            for preset in &mut cfg.display_presets {
                preset.scene.normalize();
            }
            for template in &mut cfg.widgets {
                template.scene.normalize();
            }
            cfg.normalize_presets();
            // Never disarm cooling because an older layout's media is offline.
            // Keep unresolved paths for a retry and report copy failures on save.
            let _ = library::protect(dir, &mut cfg);
            return (cfg, note.into());
        }
    }
    (
        Settings::default(),
        "No settings found · outputs unmanaged".into(),
    )
}
pub fn save(dir: &Path, cfg: &Settings) -> io::Result<()> {
    let mut stored = cfg.clone();
    library::protect(dir, &mut stored)?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join("rust.tmp");
    let dest = dir.join("rust.json");
    fs::write(&tmp, serde_json::to_vec_pretty(&stored)?)?;
    if fs::read(&dest)
        .ok()
        .is_some_and(|v| serde_json::from_slice::<Settings>(&v).is_ok())
    {
        fs::copy(&dest, dir.join("rust.bak"))?;
    }
    fs::rename(tmp, dest)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_picture_drops_saturation_without_losing_other_settings() {
        let picture: Picture =
            serde_json::from_str(r#"{"Vibrance":26,"Saturation":75,"Contrast":-14,"Blend":true}"#)
                .unwrap();
        assert_eq!(
            serde_json::to_value(picture).unwrap(),
            serde_json::json!({"Vibrance":26,"Contrast":-14,"Blend":true})
        );
    }

    #[test]
    fn pending_speed_tracks_only_the_active_controls() {
        let mut live = State {
            automatic_cooling: true,
            ..Default::default()
        };
        let mut draft = live.clone();
        draft.radiator_target = 1;
        draft.radiator.static_duty = 90.;
        assert!(draft.same_speed(&live, RAD));
        draft.radiator.mode = 1;
        assert!(!draft.same_speed(&live, RAD));
        live.set_speed_from(&draft, RAD);
        draft.radiator.static_duty = 80.;
        assert!(!draft.same_speed(&live, RAD));
        draft.radiator.static_duty = 90.;
        draft.curve[0].duty += 1.;
        assert!(draft.same_speed(&live, RAD));
        draft.radiator_target = 2;
        assert!(!draft.same_speed(&live, RAD));
        assert!(draft.same_speed(&live, PUMP));
        draft.radiator.mode = 2;
        live.set_speed_from(&draft, RAD);
        draft.radiator.static_duty = 70.;
        assert!(draft.same_speed(&live, RAD));
        draft.curve[0].duty += 1.;
        assert!(!draft.same_speed(&live, RAD));
        draft.automatic_cooling = false;
        assert!(!draft.same_speed(&live, RAD));
        live.automatic_cooling = false;
        assert!(draft.same_speed(&live, RAD));
    }
    #[test]
    fn recovers_and_preserves_files() {
        let dir = std::env::temp_dir().join(format!("silah-restore-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let original=br#"{"Profiles":null,"FanAliases":null,"DisplayComposition":{"BackgroundPath":"test.png","Layers":[null]}}"#;
        fs::write(dir.join("settings.json"), original).unwrap();
        let (mut s, msg) = load(&dir);
        assert_eq!(msg, "Imported original settings");
        assert_eq!(
            s.state.display_composition.layers[0].path(),
            Some("test.png")
        );
        save(&dir, &s).unwrap();
        s.state.screen_brightness = 10;
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir).0, s);
        fs::write(dir.join("rust.json"), b"{").unwrap();
        assert_eq!(load(&dir).0.state.screen_brightness, 80);
        assert_eq!(fs::read(dir.join("settings.json")).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn preserves_wpf() {
        let j = r##"{"AutomaticCooling":true,"FanAssignments":{"x":{"Mode":2,"Source":1,"StaticDuty":35}},"DisplayComposition":{"Layers":[{"Kind":7,"Name":"X","GroupName":null,"MediaRegion":2,"MediaZoom":3.425943}]},"Profiles":[{"Id":"old","Name":"old","State":{"ScreenBrightness":38}}]}"##;
        let cfg: Settings = serde_json::from_str(j).unwrap();
        assert_eq!(cfg.state.fan_assignments["x"].source, 1);
        assert_eq!(cfg.profiles[0].state.screen_brightness, 38);
        assert_eq!(
            cfg.state.display_composition.layers[0].region(),
            (1504, 784)
        );
        assert_eq!(
            cfg,
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap()
        );
    }
    #[test]
    fn curve_and_failsafe() {
        let s = State::default();
        let mut r = Ramp::default();
        let f = Fan {
            mode: 2,
            ..Default::default()
        };
        for (v, want) in [
            (Some(20.), Some(28.)),
            (Some(39.), Some(36.)),
            (Some(39.), Some(44.)),
            (None, None),
            (None, None),
            (None, Some(100.)),
            (Some(39.), Some(92.)),
        ] {
            let d = r.next(f, &s, v);
            assert_eq!(d, want);
            if d.is_some() {
                r.last = d
            }
        }
    }
}
