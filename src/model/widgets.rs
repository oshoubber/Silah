use super::*;

pub const WIDGET: u8 = 9;
pub const RELIC: u8 = 0;
pub const SPINE: u8 = 1;
pub const ORBIT: u8 = 2;
pub const PULSE: u8 = 3;
pub const FLIP: u8 = 4;
pub const HALO: u8 = 5;
pub const CREST: u8 = 6;
pub const STYLES: [&str; 7] = ["Relic", "Spine", "Orbit", "Pulse", "Flip", "Halo", "Crest"];
pub const SENSORS: [&str; 3] = ["CPU", "Liquid", "GPU"];
pub const MAX_SLOTS: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct WidgetTemplate {
    pub name: String,
    pub scene: Scene,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TemperatureSample {
    pub ms: u64,
    pub values: [Option<f32>; 3],
}

impl Snapshot {
    pub fn temperatures(&self) -> [Option<f32>; 3] {
        [self.cpu, self.liquid, self.gpu]
    }

    pub fn record_temperatures(&mut self) {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        // Retain a minute at the actual polling cadence, including missing readings.
        self.trends.retain(|p| p.ms <= ms && ms - p.ms <= 60_000);
        if self.trends.last().is_some_and(|p| ms - p.ms < 200) {
            self.trends.pop();
        }
        self.trends.push(TemperatureSample {
            ms,
            values: self.temperatures(),
        });
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct Slot {
    pub sensor: u8,
    pub accent: String,
    pub limit: u8,
}

impl Slot {
    pub fn new(sensor: u8, style: u8) -> Self {
        let color = if matches!(style, RELIC | CREST) {
            "#E8BD80"
        } else if style == HALO {
            "#58E9CE"
        } else if style == FLIP {
            "#90C7FF"
        } else {
            ["#FFB46C", "#78E1FF", "#CCB0FF"][sensor as usize]
        };
        Self {
            sensor,
            accent: color.into(),
            limit: 100,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Widget {
    pub style: u8,
    pub slots: Vec<Slot>,
    pub layout: u8,
    pub scale: f32,
    pub gap: u8,
    // Older presets store the background alone under "Opacity".
    pub opacity: u8,
    pub widget_opacity: u8,
    pub icons: bool,
    pub labels: bool,
    pub units: u8,
    pub seconds: u8,
    pub clock_24h: bool,
}

impl Default for Widget {
    fn default() -> Self {
        Self::new(RELIC, 3)
    }
}

impl Widget {
    pub fn alpha(&self) -> u8 {
        ((u16::from(self.widget_opacity.min(100)) * 255 + 50) / 100) as u8
    }
    pub fn is_clock(&self) -> bool {
        matches!(self.style, FLIP..=CREST)
    }
    pub fn new(style: u8, count: usize) -> Self {
        let count = if style >= FLIP { 1 } else { count };
        Self {
            style,
            slots: (0..count.clamp(1, MAX_SLOTS))
                .map(|i| Slot::new((i % 3) as u8, style))
                .collect(),
            layout: 0,
            scale: 3.,
            gap: [12, 22, 22, 17, 0, 0, 0][style as usize],
            opacity: 86,
            widget_opacity: 100,
            icons: true,
            labels: true,
            units: 0,
            seconds: 30,
            clock_24h: false,
        }
    }
    pub fn normalize(&mut self) {
        self.style = self.style.min(CREST);
        self.layout = self.layout.min(if self.is_clock() { 1 } else { 2 });
        self.slots
            .truncate(if self.is_clock() { 1 } else { MAX_SLOTS });
        if self.slots.is_empty() {
            self.slots.push(Slot::new(0, self.style));
        }
        for slot in &mut self.slots {
            slot.sensor = slot.sensor.min(2);
            slot.limit = slot.limit.clamp(30, 125);
        }
        self.opacity = self.opacity.min(100);
        self.widget_opacity = self.widget_opacity.min(100);
        self.gap = self.gap.min(48);
        self.seconds = self.seconds.clamp(5, 60);
        self.units = self.units.min(2);
    }
    pub fn font(style: u8) -> &'static str {
        if matches!(style, RELIC | CREST) {
            "Georgia"
        } else {
            "Segoe UI Bold"
        }
    }
    pub fn restyle(&mut self, style: u8) {
        for slot in &mut self.slots {
            if slot.accent == Slot::new(slot.sensor, self.style).accent {
                slot.accent = Slot::new(slot.sensor, style).accent;
            }
        }
        self.style = style;
    }
    pub fn grid(&self) -> (usize, usize) {
        let n = self.slots.len().max(1);
        let cols = match self.layout {
            1 => n,
            2 => (n as f32).sqrt().ceil() as usize,
            _ => 1,
        };
        (cols, n.div_ceil(cols))
    }
    pub fn pitch(&self) -> f32 {
        84. + self.gap as f32
    }
    pub fn size(&self) -> (f32, f32) {
        if self.is_clock() {
            return if self.layout == 1 {
                (100., 200.)
            } else {
                (200., 100.)
            };
        }
        let (cols, rows) = self.grid();
        let (w, h) = match self.style {
            RELIC => (92., 124.),
            PULSE => (90., 100.),
            SPINE => (94., 84.),
            _ => (84., 84.),
        };
        (
            w + self.pitch() * (cols - 1) as f32,
            h + self.pitch() * (rows - 1) as f32,
        )
    }
    pub fn center(&self, i: usize) -> (f32, f32) {
        let (cols, rows) = self.grid();
        let (width, height) = self.size();
        let count = cols.min(self.slots.len() - (i / cols) * cols);
        (
            width * 0.5 + ((i % cols) as f32 - (count - 1) as f32 * 0.5) * self.pitch(),
            height * 0.5 + ((i / cols) as f32 - (rows - 1) as f32 * 0.5) * self.pitch(),
        )
    }
    pub fn max_scale(&self) -> f32 {
        let (w, h) = self.size();
        (2288. / w).min(1080. / h).min(10.)
    }
    pub fn signature(&self, s: &Snapshot) -> String {
        if self.is_clock() {
            return clock();
        }
        if self.style == PULSE {
            return s.sample.to_string();
        }
        self.slots
            .iter()
            .map(|slot| match s.temperatures()[slot.sensor as usize] {
                Some(t) => format!("{t:.0},"),
                None => "-,".to_owned(),
            })
            .collect()
    }
}

impl Layer {
    pub fn new_widget(w: Widget) -> Self {
        let mut l = Self {
            kind: WIDGET,
            name: STYLES[w.style as usize].into(),
            font_family: Widget::font(w.style).into(),
            widget: Some(Box::new(w)),
            x: 32.,
            ..Default::default()
        };
        l.fit_widget();
        l.y = ((1080. - l.height) * 0.5).round();
        l
    }
    pub fn fit_widget(&mut self) {
        if let Some(w) = &mut self.widget {
            w.scale = w.scale.clamp(0.75, w.max_scale());
            let (width, height) = w.size();
            self.width = (width * w.scale).round();
            self.height = (height * w.scale).round();
        }
    }
    pub fn keep_widget_visible(&mut self) {
        self.x = self.x.clamp(0., (2288. - self.width).max(0.));
        self.y = self.y.clamp(0., (1080. - self.height).max(0.));
    }
}
