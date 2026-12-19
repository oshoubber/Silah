use crate::{
    controller::{Cmd, Notice},
    model::*,
    oled::Action,
    platform::{self, Tray},
    runtime::{self, Draft, Request, Start},
    shell,
    studio::Studio,
    theme::*,
};
use eframe::{egui::*, glow::HasContext};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};
mod confirmation;
mod curve;
mod dashboard;
mod devices;
mod edits;
mod feedback;
mod pacing;
mod preferences;
mod presets;
mod updates;
const TABS: [&str; 5] = ["Dashboard", "Cooling", "Lighting", "Display", "Settings"];

#[derive(Clone, Copy, PartialEq)]
enum Commit {
    Save,
    Activate,
    Display,
}
pub struct App {
    updates: Option<Receiver<runtime::Update>>,
    updater: updates::Editor,
    firmware: crate::oled::firmware::View,
    firmware_warning: bool,
    tray: Option<Tray>,
    panel: bool,
    focus_on_show: bool,
    cfg: Settings,
    saved: Settings,
    live: State,
    before_preview: Option<State>,
    data: Snapshot,
    dir: PathBuf,
    demo: bool,
    armed: bool,
    tab: usize,
    logo: Option<TextureHandle>,
    status: feedback::Status,
    profile_edits: BTreeMap<String, State>,
    tx: Sender<String>,
    rx: Receiver<String>,
    fan: String,
    light: String,
    studio: Studio,
    curve_editor: curve::Editor,
    edits: edits::Pages,
    presets: presets::Picker,
    layout_due: Option<Instant>,
    profile_name: String,
    delete: bool,
    history: dashboard::History,
    last: Instant,
    observing: bool,
    clock: pacing::Clock,
    startup: Option<bool>,
    setup_pending: bool,
    setup_message: String,
    capture: Option<PathBuf>,
    step: u32,
    renderer: String,
    glass: Option<std::sync::Arc<crate::glass::Glass>>,
    confirm: bool,
    since: Instant,
    show_idle: bool,
    rename: String,
    profile_edit: bool,
    renaming: bool,
}
fn notice(ctx: &Context, tx: &Sender<String>) -> Notice {
    let ctx = ctx.clone();
    let tx = tx.clone();
    Box::new(move |s| {
        let _ = tx.send(s);
        ctx.request_repaint();
    })
}
fn demo_data(cfg: &mut Settings) -> Snapshot {
    let mut s = Snapshot {
        cpu: Some(49.),
        gpu: Some(41.),
        liquid: Some(32.),
        pump: Some(2310),
        oled: true,
        telemetry: true,
        cpu_source: "Simulated".into(),
        ..Default::default()
    };
    for (id, name, rpm) in [
        (PUMP, "HydroShift II Pump", 2310),
        ("1", "SL-Infinity  ·  Port 1", 920),
        ("2", "SL-Infinity  ·  Port 2", 884),
        ("3", "SL-Infinity  ·  Port 3", 910),
        (P28, "P28 fan group", 1150),
    ] {
        s.fans.push(Output {
            read_only: false,
            id: id.into(),
            name: name.into(),
            rpm: Some(rpm),
        });
        cfg.state.fan_assignments.insert(
            id.into(),
            Fan {
                mode: 2,
                ..Default::default()
            },
        );
        if id != P28 {
            s.lights.push((
                if id == PUMP { RING } else { id }.into(),
                if id == PUMP {
                    "HydroShift II OLED Curve"
                } else {
                    name
                }
                .into(),
            ));
        }
    }
    s.lights.push((STRIMER.into(), "Strimer Plus".into()));
    for (id, _) in &s.lights {
        cfg.state
            .lighting_assignments
            .insert(id.clone(), Light::default());
    }
    let compact_capture =
        std::env::var_os("SILAH_CAPTURE").is_some() && std::env::args().any(|a| a == "--small");
    if compact_capture {
        cfg.state.fan_assignments.insert(
            PUMP.into(),
            Fan {
                mode: 1,
                static_duty: 80.,
                ..Default::default()
            },
        );
        for l in cfg.state.lighting_assignments.values_mut() {
            l.brightness = 100;
            l.speed = 5;
        }
        cfg.state.screen_brightness = 100;
        s.fans.retain(|f| f.id != P28);
        s.fans.push(Output {
            read_only: false,
            id: "hid:hub:4".into(),
            name: "Unused port".into(),
            rpm: None,
        });
        s.header_status = Some([1, 1]);
        s.header_rpm = [Some(771), Some(1077)];
        for (i, id) in HEADERS.into_iter().enumerate() {
            let name = format!("P28 {}", i + 1);
            cfg.state.fan_aliases.insert(id.into(), name.clone());
            s.fans.push(Output {
                id: id.into(),
                name,
                rpm: s.header_rpm[i],
                read_only: true,
            });
        }
    }
    cfg.state.automatic_cooling = true;
    for (x, kind, name) in [(120., 1, "CPU"), (820., 2, "GPU"), (1620., 3, "Liquid")] {
        for (y, k, size, color) in [(358., 0, 84., "#FF67D2FF"), (500., kind, 190., "#FFFFFFFF")] {
            cfg.state.display_composition.layers.push(Layer {
                kind: k,
                name: if k == 0 { name } else { KINDS[k as usize] }.into(),
                group_name: compact_capture.then(|| format!("{name} readings")),
                text: name.into(),
                x,
                y,
                color: color.into(),
                font_size: size,
                height: size * 1.15,
                width: 590.,
                ..Default::default()
            });
        }
    }
    cfg.profiles.push(Profile {
        id: "demo".into(),
        name: "Balanced".into(),
        state: cfg.state.clone(),
    });
    cfg.active_profile_id = Some("demo".into());
    s
}
impl App {
    pub fn new(demo: bool, mut start: Option<Start>) -> Self {
        let blocked = start.as_ref().is_some_and(|v| v.blocked);
        let dir = home();
        let (mut cfg, status) = if demo {
            (Settings::default(), String::new())
        } else {
            load(&dir)
        };
        let data = if demo {
            demo_data(&mut cfg)
        } else {
            Snapshot {
                blocked,
                ..Default::default()
            }
        };
        let armed = !demo && !data.blocked && status.is_empty();
        let (tx, rx) = channel();
        let mut tab = 0;
        let saved = cfg.clone();
        let live = start
            .as_mut()
            .and_then(|s| s.live.take())
            .unwrap_or_else(|| cfg.state.clone());
        let mut before_preview = None;
        let mut profile_edits = BTreeMap::new();
        if let Some(d) = start.as_mut().and_then(|s| s.draft.take()) {
            cfg = d.cfg;
            before_preview = d.before_preview;
            profile_edits = d.profile_edits;
            tab = d.tab.min(4);
        }
        let fan = if demo && data.header_status.is_some() {
            cfg.state.radiator = Fan {
                mode: 1,
                static_duty: 90.,
                ..Default::default()
            };
            RAD.to_owned()
        } else {
            String::new()
        };
        let tray = None;
        let logo = None;
        let profile_name = cfg
            .profiles
            .iter()
            .find(|p| Some(&p.id) == cfg.active_profile_id.as_ref())
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let capture = if demo {
            std::env::var_os("SILAH_CAPTURE").map(PathBuf::from)
        } else {
            None
        };
        let renderer = String::new();
        Self {
            updates: None,
            updater: Default::default(),
            tray,
            panel: start.is_some(),
            focus_on_show: start.as_ref().is_some_and(|s| s.from_tray),
            saved,
            live,
            before_preview,
            cfg,
            data,
            dir,
            demo,
            armed,
            tab,
            logo,
            status: feedback::Status::new(status),
            profile_edits,
            tx,
            rx,
            fan,
            light: String::new(),
            studio: Studio::default(),
            curve_editor: curve::Editor::default(),
            edits: Default::default(),
            presets: Default::default(),
            layout_due: None,
            profile_name,
            delete: false,
            history: dashboard::History::default(),
            observing: false,
            clock: pacing::Clock::default(),
            last: Instant::now() - Duration::from_secs(20),
            startup: None,
            setup_pending: false,
            firmware: Default::default(),
            firmware_warning: false,
            setup_message: String::new(),
            capture,
            step: 0,
            renderer,
            glass: None,
            confirm: false,
            since: Instant::now(),
            show_idle: false,
            rename: String::new(),
            profile_edit: false,
            renaming: false,
        }
    }
    pub fn open(&mut self, cc: &eframe::CreationContext<'_>) {
        let ctx = &cc.egui_ctx;
        if self.demo && self.capture.is_none() {
            println!(
                "Refresh mHz {:?}",
                cc.winit_window()
                    .and_then(|w| w.current_monitor())
                    .and_then(|m| m.refresh_rate_millihertz())
            );
        }
        theme(ctx);
        self.since = Instant::now();
        if let Some(gl) = &cc.gl {
            match crate::glass::Glass::install(ctx, gl) {
                Ok(g) => self.glass = Some(g),
                Err(e) => eprintln!("Glass effect unavailable: {e}"),
            }
        }
        if self.demo {
            for _ in 0..61 {
                self.demo_tick();
            }
            self.last = Instant::now();
        }
        if self.panel {
            self.updates = Some(runtime::subscribe(ctx.clone(), self.tx.clone()));
        }
        let img = eframe::icon_data::from_png_bytes(crate::ICON).unwrap();
        self.logo = Some(ctx.load_texture(
            "Silah",
            ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.rgba,
            ),
            TextureOptions::LINEAR,
        ));
        self.tray = if self.can_park() {
            Tray::install(shell::window())
        } else {
            None
        };
        self.renderer = cc
            .gl
            .as_ref()
            .map(|g| unsafe { g.get_parameter_string(eframe::glow::RENDERER) })
            .unwrap_or_default();
    }
    pub fn has_tray(&self) -> bool {
        self.tray.is_some() || self.demo && self.can_park()
    }
    pub fn can_park(&self) -> bool {
        self.armed || self.demo && std::env::args().any(|v| v == "--tray-test")
    }
    fn set_service(&self, ctx: &Context, disable: bool) {
        let n = notice(ctx, &self.tx);
        std::thread::spawn(move || {
            n(platform::lconnect(disable)
                .map_or_else(|e| e.to_string(), |()| "L-Connect service updated".into()))
        });
    }
    fn command(&self, c: Cmd) {
        if !self.demo {
            runtime::request(Request::Control(c));
        }
    }
    fn active_index(&self) -> Option<usize> {
        let id = self.cfg.active_profile_id.as_ref()?;
        self.cfg.profiles.iter().position(|p| &p.id == id)
    }
    fn save_changes(&mut self, ctx: &Context) {
        let mut next = self.cfg.clone();
        next.normalize_presets();
        let message = if let Some(i) = self.active_index() {
            next.profiles[i].state = next.state.clone();
            format!("Saved {}", next.profiles[i].name)
        } else {
            "Settings saved".into()
        };
        if self.commit(ctx, &next, Commit::Save) {
            self.cfg = next;
            self.profile_edits
                .retain(|id, _| self.cfg.profiles.iter().any(|p| p.id == *id));
            self.status.flash(message);
        }
    }
    fn switch_profile(&mut self, ctx: &Context, i: usize) {
        let old = self
            .active_index()
            .filter(|&index| index != i)
            .filter(|&index| {
                self.cfg.state != self.saved.state
                    && self.cfg.state != self.cfg.profiles[index].state
            });
        let mut next = self.cfg.clone();
        let profile = &next.profiles[i];
        next.active_profile_id = Some(profile.id.clone());
        next.state = profile.state.clone();
        next.rotation.restart(Rotation::now());
        let message = format!("Selected {}", profile.name);
        if self.armed || self.demo {
            // Switching profiles must not commit a pending Windows service change.
            next.disable_l_connect_on_startup = self.saved.disable_l_connect_on_startup;
            if !self.commit(ctx, &next, Commit::Activate) {
                return;
            }
        }
        // Switching activates the saved profile. Reopen any draft without sending it.
        if let Some(old) = old {
            self.profile_edits
                .insert(self.cfg.profiles[old].id.clone(), self.cfg.state.clone());
        }
        self.cfg.active_profile_id = next.active_profile_id;
        self.cfg.rotation = next.rotation;
        self.cfg.state = if let Some(mut draft) = self.profile_edits.remove(&next.profiles[i].id) {
            draft.copy_layout(&next.state);
            draft
        } else {
            next.state
        };
        self.layout_due = None;
        self.cfg.normalize_presets();
        self.studio.reset();
        self.curve_editor = curve::Editor::default();
        self.edits = Default::default();
        self.rename.clear();
        self.status.flash(message);
        ctx.request_repaint();
    }
    fn apply_speed(&mut self, id: &str) {
        if (!self.armed && !self.demo) || self.data.blocked {
            return;
        }
        if !self.cfg.state.same_speed(&self.saved.state, id) {
            self.before_preview.get_or_insert_with(|| self.live.clone());
        }
        self.live.set_speed_from(&self.cfg.state, id);
        if self.live.same_speeds(&self.saved.state) {
            self.before_preview = None;
        }
        self.command(Cmd::Sync(Box::new(self.live.clone())));
        self.status.flash("Speed settings sent");
    }
    fn commit(&mut self, ctx: &Context, next: &Settings, mode: Commit) -> bool {
        if self.data.blocked {
            self.status
                .error("Exit the original Silah and reopen this app first.");
            return false;
        }
        let mut display_only;
        let next = if mode == Commit::Display {
            display_only = self.saved.clone();
            display_only.rotation = next.rotation;
            display_only
                .display_presets
                .clone_from(&next.display_presets);
            display_only.state.copy_layout(&next.state);
            display_only.normalize_presets();
            display_only.state.screen_brightness = next.state.screen_brightness;
            display_only.state.display_enabled = next.state.display_enabled;
            &display_only
        } else {
            next
        };
        let first = !self.armed && !self.demo;
        if !self.demo
            && let Err(e) = save(&self.dir, next)
        {
            self.status.error(format!("Could not save settings. {e}"));
            return false;
        }
        // Saving and sending an OLED scene must never activate pending speeds.
        // Startup, Take control and a deliberate profile switch use the saved speeds.
        let mut active = next.state.clone();
        if !first && mode != Commit::Activate {
            active.copy_speeds(&self.live);
        }
        let changed = self.live != active;
        // The startup layout can be newer than what the OLED is playing.
        let layout_changed = self.live.display_composition != active.display_composition;
        self.layout_due = None;
        self.live = active;
        if mode != Commit::Display {
            self.before_preview = None;
        }
        if self.demo {
            self.saved = next.clone();
            return true;
        }
        let send = mode == Commit::Display;
        let a = &next.state;
        let b = &self.saved.state;
        let display = first
            || send
            || layout_changed
            || a.display_enabled != b.display_enabled
            || (b.screen_brightness == 0 && a.screen_brightness > 0);
        let brightness = a.screen_brightness != b.screen_brightness;
        if (first && next.disable_l_connect_on_startup)
            || self.saved.disable_l_connect_on_startup != next.disable_l_connect_on_startup
        {
            self.set_service(ctx, next.disable_l_connect_on_startup);
        }
        self.armed = true;
        if first {
            self.tray = Tray::install(shell::window());
        }
        self.saved = next.clone();
        if first || changed {
            self.command(Cmd::Sync(Box::new(self.live.clone())));
        }
        if display {
            runtime::request(Request::Display(runtime::display_action(
                a,
                send || layout_changed,
            )));
        } else if brightness && a.display_enabled {
            runtime::request(Request::Display(Action::Brightness(a.screen_brightness)));
        }
        true
    }
    fn restore(&mut self) {
        self.layout_due = None;
        if let Some(previous) = self.before_preview.take() {
            self.live.copy_speeds(&previous);
            self.command(Cmd::Sync(Box::new(self.live.clone())));
        }
        self.cfg = self.saved.clone();
        self.studio.reset();
        self.curve_editor = curve::Editor::default();
        self.edits = Default::default();
        self.profile_name = self
            .cfg
            .profiles
            .iter()
            .find(|p| Some(&p.id) == self.cfg.active_profile_id.as_ref())
            .map(|p| p.name.clone())
            .unwrap_or_default();
        self.delete = false;
        self.profile_edit = false;
        self.rename.clear();
        self.status.flash("Changes reverted");
    }
    fn chrome(&mut self, parent: &mut Ui, r: Rect) {
        // A transient status row must never renumber the page's widgets.
        // egui uses their IDs to keep popups open and track active drags.
        let ui = &mut parent.new_child(UiBuilder::new().id_salt("chrome").max_rect(r));
        let p = ui.painter().clone();
        let right = r.right();
        p.image(
            self.logo.as_ref().unwrap().id(),
            Rect::from_center_size(pos2(44., 37.), Vec2::splat(39.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        label(ui, pos2(71., 37.), "Silah", 22., TEXT);
        let nav = Rect::from_center_size(pos2(r.center().x, 37.), vec2(516., 48.));
        pane(ui, nav, 24., 0.62);
        let x = ui.ctx().animate_value_with_time(
            Id::unique("tab-x"),
            self.tab.min(3) as f32,
            ui.style().animation_time,
        );
        if self.tab < 4 {
            let a = Rect::from_min_size(nav.min + vec2(4. + x * 127., 4.), vec2(127., 40.));
            p.rect_filled(a, 21, Color32::from_rgba_unmultiplied(76, 205, 255, 45));
            p.rect_stroke(
                a,
                21,
                (1., Color32::from_rgba_unmultiplied(129, 226, 255, 90)),
                StrokeKind::Inside,
            );
        }
        for (i, &name) in TABS.iter().enumerate() {
            let rect = if i < 4 {
                Rect::from_min_size(nav.min + vec2(4. + i as f32 * 127., 4.), vec2(127., 40.))
            } else {
                Rect::from_center_size(pos2(right - 173., 37.), Vec2::splat(40.))
            };
            let sel = self.tab == i;
            let response = hit(ui, rect, name, name, sel);
            let a = ui.ctx().animate_bool(
                response.id.with("hot"),
                response.hovered() || response.has_focus(),
            );
            if !sel || i == 4 {
                p.rect_filled(
                    rect,
                    20,
                    Color32::from_white_alpha(if sel { 25 } else { (a * 14.) as u8 }),
                );
            }
            if response.has_focus() {
                p.rect_stroke(rect, 20, (1., BLUE), StrokeKind::Inside);
            }
            let c = if sel {
                BLUE
            } else {
                DIM.lerp_to_gamma(TEXT, a)
            };
            if i < 4 {
                let shift = if i == 0 { 0. } else { 9. };
                icon(&p, rect.left_center() + vec2(21. + shift, 0.), i, c);
                label(ui, rect.left_center() + vec2(39. + shift, 0.), name, 14., c);
            } else {
                icon(&p, rect.center(), 4, c);
                response.clone().on_hover_text("Settings");
            }
            if response.clicked() {
                self.go(i)
            }
        }
        self.update_badge(ui, right);
        p.vline(right - 147., 25.0..=49., (1., LINE));
        let (c, mode) = if self.demo {
            (BLUE, "Simulated readings")
        } else if self.data.blocked {
            (GOLD, "Devices in use")
        } else if !self.armed {
            (GOLD, "Read only")
        } else if self.data.telemetry {
            (MINT, "Direct USB")
        } else {
            (GOLD, "Disconnected")
        };
        let title = if self.tab == 3 {
            "Display studio"
        } else {
            TABS[self.tab]
        };
        p.text(pos2(29., 107.), Align2::LEFT_CENTER, title, bold(26.), TEXT);
        let mut top = split(
            ui,
            Rect::from_min_max(pos2(right - 540., 85.), pos2(right - 29., 129.)),
            "toolbar",
        );
        let mut dirty = self.cfg != self.saved;
        top.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !self.data.blocked {
                if !self.armed && !self.demo {
                    if primary(ui, "Take control")
                        .on_hover_text("Review settings before enabling hardware control")
                        .clicked()
                    {
                        self.confirm = true
                    }
                } else {
                    let active = self.active_index();
                    let can_save = dirty
                        || active.is_some_and(|i| self.cfg.profiles[i].state != self.cfg.state);
                    let hint = active.map_or_else(
                        || "Save settings  ·  Ctrl+S".to_owned(),
                        |i| format!("Save changes to {}  ·  Ctrl+S", self.cfg.profiles[i].name),
                    );
                    if save_button(ui, can_save).on_hover_text(hint).clicked() {
                        self.save_changes(ui.ctx());
                        dirty = self.cfg != self.saved;
                    }
                }
            }
            if (dirty || self.before_preview.is_some()) && button(ui, "Revert").clicked() {
                self.restore();
                dirty = false;
            }
        });
        if self.confirm {
            self.confirm_control(ui.ctx());
        }
        for (i, name) in ["Minimize", "Maximize or restore", "Close"]
            .iter()
            .enumerate()
        {
            let rect =
                Rect::from_min_size(pos2(right - 139. + i as f32 * 42., 17.), vec2(42., 40.));
            let resp = ui.interact(rect, ui.scope_id().with(name), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, *name));
            let (hover, down) = shell::maximize_feedback();
            let hot = motion(
                ui,
                resp.id.with("hot"),
                resp.hovered() || resp.has_focus() || i == 1 && (hover || down),
            );
            if hot > 0. {
                p.rect_filled(
                    rect,
                    7,
                    if i == 2 {
                        Color32::from_rgb(181, 54, 74)
                    } else {
                        FIELD
                    }
                    .gamma_multiply(hot),
                );
            }
            icon(&p, rect.center(), 8 + i, DIM.lerp_to_gamma(TEXT, hot));
            if resp.clicked() {
                let max = ui
                    .ctx()
                    .input(|i| i.viewport().maximized.unwrap_or_default());
                ui.ctx().send_viewport_cmd(match i {
                    0 => ViewportCommand::Minimized(true),
                    1 => ViewportCommand::Maximized(!max),
                    _ => ViewportCommand::Close,
                })
            }
        }
        let msg = if self.data.blocked {
            "Another Silah instance owns the devices. Exit it and reopen this build to take control."
        } else {
            self.status.text(ui.ctx(), Instant::now())
        };
        let bar = Rect::from_min_max(pos2(0., r.bottom() - 40.), r.max);
        let y = bar.center().y;
        p.circle_filled(pos2(33., y), 3.5, c);
        let state = p.text(
            pos2(46., y),
            Align2::LEFT_CENTER,
            mode,
            FontId::proportional(13.),
            c,
        );
        let mut end = right - 28.;
        if dirty {
            end = p
                .text(
                    pos2(end, y),
                    Align2::RIGHT_CENTER,
                    "Unsaved changes",
                    bold(13.),
                    GOLD,
                )
                .left()
                - 18.;
        }
        if !msg.is_empty() {
            let x = state.right() + 18.;
            p.vline(x, y - 8.0..=y + 8., (1., LINE));
            let mut content = split(
                ui,
                Rect::from_min_max(pos2(x + 16., bar.top()), pos2(end, bar.bottom())),
                "status",
            );
            content.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(msg).color(DIM).size(13.)).truncate())
                    .on_hover_text(msg);
            });
        }
    }
    fn go(&mut self, i: usize) {
        if self.tab != i {
            self.tab = i;
            self.since = Instant::now();
        }
    }
    pub fn test_input(&mut self, ctx: &Context, raw: &mut RawInput) {
        if self.capture.is_some() && self.tab == 4 && self.step < 1000 {
            raw.events.push(Event::PointerMoved(pos2(73., 293.)));
        }
        if self.confirm
            || self.firmware_warning
            || self.capture.is_none()
            || self.step != 1000 && self.step != 1001
        {
            return;
        }
        let next = self.tab + 1;
        let r = raw.screen_rect.unwrap_or_else(|| ctx.content_rect());
        let pos = pos2(
            if next == 4 {
                r.right() - 173.
            } else {
                r.center().x - 190.5 + 127. * next as f32
            },
            37.,
        );
        raw.events.push(Event::PointerMoved(pos));
        raw.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: self.step == 1000,
            modifiers: Modifiers::NONE,
        });
    }
    fn capture(&mut self, ctx: &Context) {
        let Some(dir) = &self.capture else { return };
        self.step += 1;
        if self.step == 5 && self.since.elapsed() < Duration::from_millis(275) {
            self.step = 4;
        }
        if self.step == 5 {
            let name = if self.confirm {
                "TakeControl"
            } else if self.firmware_warning {
                "FirmwareWarning"
            } else if self.tab == 3 && self.studio.widget_modal_open() {
                "Widgets"
            } else {
                TABS[self.tab]
            };
            let file = dir.join(format!("{name}.png"));
            let n = notice(ctx, &self.tx);
            ctx.request_screenshot(move |im| {
                let _ = image::save_buffer(
                    file,
                    im.as_raw(),
                    im.width() as u32,
                    im.height() as u32,
                    image::ColorType::Rgba8,
                );
                n("@captured".to_owned());
            });
        }
        if matches!(self.tab, 0 | 4) && std::env::args().any(|a| a == "--small") {
            self.data.cpu = None;
            self.data.cpu_source = "Setup needed".into();
        }
        if self.step == 1000 && self.confirm {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if self.step == 1000 && self.tab == 4 {
            if !self.firmware_warning && std::env::var_os("SILAH_CAPTURE_FIRMWARE").is_some() {
                self.firmware = crate::oled::firmware::View::Ready(2026042202);
                self.firmware_warning = true;
                self.since = Instant::now();
                self.step = 0;
                ctx.request_repaint();
                return;
            }
            self.firmware_warning = false;
            self.go(0);
            self.confirm = true;
            self.step = 0;
            if std::env::args().any(|a| a == "--small") {
                self.cfg.disable_l_connect_on_startup = true;
                self.cfg.state.motherboard_headers = true;
            }
        }
        if self.step == 1002 {
            self.step = 0;
            if self.tab == 2 {
                self.studio.select_first();
                if std::env::var_os("SILAH_CAPTURE_WIDGETS").is_some() {
                    self.studio.capture_widgets(
                        &mut self.cfg.state.display_composition,
                        std::env::args().any(|arg| arg == "--small"),
                    );
                }
            }
        }
        if self.step > 150 && self.step < 999 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}
impl Drop for App {
    fn drop(&mut self) {
        if self.panel {
            if self.updater.install && self.update_blocker().is_none() {
                runtime::request(Request::Install);
                return;
            }
            let resume =
                self.can_park() && self.has_tray() && !platform::EXIT.load(Ordering::Acquire);
            runtime::request(Request::Closed(resume.then(|| {
                Box::new(Draft {
                    cfg: std::mem::take(&mut self.cfg),
                    tab: self.tab,
                    before_preview: self.before_preview.take(),
                    profile_edits: std::mem::take(&mut self.profile_edits),
                })
            })));
        }
    }
}
impl eframe::App for App {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.flush_layout();
        if let (Some(gl), Some(g)) = (gl, self.glass.take()) {
            g.destroy(gl)
        }
    }
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        if self.capture.is_none()
            && !raw
                .viewports
                .get(&raw.viewport_id)
                .is_some_and(|v| v.minimized == Some(true))
        {
            self.clock.pace(&mut raw.time);
        }
        self.test_input(ctx, raw);
    }

    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        [0.; 4]
    }
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        // eframe shows the window only after its first paint. Once visible,
        // make a single activation request and respect any later focus change.
        if self.focus_on_show {
            self.focus_on_show = !platform::focus_visible_panel(shell::window());
            ctx.request_repaint();
        }
        self.clock.refresh(frame);
        // Keep active cooling reachable via the taskbar if Explorer is unavailable.
        if self.armed
            && !self.updater.install
            && self.tray.is_none()
            && ctx.input(|i| i.viewport().close_requested())
            && !platform::EXIT.load(Ordering::Acquire)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            self.status
                .error("Tray unavailable. Use Exit Silah in Settings to quit.");
        }
        let observe = self.tab == 0 && !ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if observe != self.observing {
            self.observing = observe;
            self.command(Cmd::Observe(observe));
        }
        if let Some(rx) = &self.updates {
            while let Ok(update) = rx.try_recv() {
                self.updater.receive(update.view);
                self.firmware = update.firmware;
                if self.demo {
                    continue;
                }
                let s = update.data;
                if s.sample != self.data.sample {
                    dashboard::record(&mut self.history, &s);
                    self.last = Instant::now();
                }
                self.data = s;
            }
        }
        for msg in self.rx.try_iter() {
            if msg == "@captured" {
                self.step = 999;
            } else if let Some(result) = msg.strip_prefix("@sensor-setup:") {
                self.setup_pending = false;
                self.setup_message = result.into();
                self.status.flash(result);
            } else {
                self.status.notice(msg);
            }
        }
        if self.demo && self.last.elapsed() >= Duration::from_millis(750) {
            self.last = Instant::now();
            self.demo_tick();
        }
        if (self.armed || self.demo)
            && !self.confirm
            && !self.firmware_warning
            && !self.updater.open()
            && !self.presets.open
            && !self.studio.widget_modal_open()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S))
        {
            self.save_changes(ctx);
        }
        if !self.confirm
            && !self.firmware_warning
            && !self.updater.open()
            && !self.studio.widget_modal_open()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5))
        {
            self.command(Cmd::Refresh);
            self.studio.clear_textures();
            self.status.flash("Refreshing devices and media…");
        }
        self.capture(ctx);
        self.rotate_display(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if !self.panel && self.demo && self.capture.is_none() {
            println!("Frame {} {:.6}", self.tab, ui.input(|i| i.time));
        }
        let ctx = ui.ctx().clone();
        shell::pointer::update(&ctx);
        shell::set_caption_state(
            self.confirm
                || self.firmware_warning
                || self.updater.open()
                || self.presets.open
                || self.studio.widget_modal_open(),
            ctx.zoom_factor(),
        );
        CentralPanel::no_frame().show(ui, |ui| {
            let r = ui.max_rect();
            let radius = shell::corner_radius(&ctx);
            crate::glass::advance(ui, shell::window());
            pane(ui, r, radius, -1.);
            if self.updater.open() || self.firmware_warning {
                ui.disable();
            }
            self.chrome(ui, r);
            if self.demo && ctx.input(|i| i.focused) {
                ctx.request_repaint_after(
                    Duration::from_millis(750).saturating_sub(self.last.elapsed()),
                );
            }
            let body = Rect::from_min_max(pos2(28., 141.), r.max - vec2(28., 46.));
            let mut page = split(ui, body, self.tab);
            let mut jog = (0, 0);
            // Display and Settings have independently scrolling side panels.
            // Keep the canvas fixed so a wheel gesture can't move the whole page.
            let tab = self.tab;
            if tab != 3 {
                self.studio.stop_playback();
            }
            let mut content = |ui: &mut Ui| match tab {
                0 => self.dashboard(ui),
                1 | 2 => self.editable_page(ui, tab, |app, ui| app.devices(ui, tab == 2)),
                3 => {
                    let mut error = String::new();
                    let (send, hold, preset_rect) = self.studio.ui(
                        ui,
                        &mut self.cfg,
                        &self.data,
                        self.armed || self.demo,
                        self.status.sending(),
                        &mut error,
                    );
                    if self.cfg.widgets != self.saved.widgets {
                        self.store_widgets();
                    }
                    if self.studio.preset_restored {
                        self.store_presets(
                            self.cfg.clone(),
                            "Display presets restored".into(),
                            true,
                        );
                    }
                    if self.studio.layout_edited {
                        self.queue_layout();
                    }
                    self.preset_picker(&mut split(ui, preset_rect, "display-preset"));
                    if !error.is_empty() {
                        self.status.error(error);
                    }
                    jog = hold;
                    if send {
                        self.cfg.normalize_presets();
                    }
                    if send
                        && self.commit(ui.ctx(), &self.cfg.clone(), Commit::Display)
                        && !self.demo
                    {
                        self.status.expect_display();
                    }
                }
                _ => self.editable_page(ui, tab, Self::settings),
            };
            if (tab == 4 && body.height() >= 462.) || (tab == 3 && body.height() >= 460.) {
                content(&mut page);
            } else {
                ScrollArea::vertical()
                    .id_salt(tab)
                    .auto_shrink([false, false])
                    .show(&mut page, content);
            }
            if !ctx.input(|i| i.focused) {
                jog = (0, 0)
            }
            if let Some(due) = self.layout_due {
                let wait = due.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    ctx.request_repaint_after(wait);
                } else if !ctx.input(|i| i.pointer.any_down()) {
                    self.flush_layout();
                }
            }
            if self.studio.jog != jog {
                self.command(Cmd::Jog(jog.0, jog.1));
                self.studio.jog = jog;
            }
        });
        if self.updater.open() {
            self.firmware_warning = false;
            self.update_modal(&ctx);
        } else if self.firmware_warning && self.confirm_firmware(&ctx) && self.armed && !self.demo {
            self.request_firmware(crate::oled::firmware::Command::Install);
        }
        if self.panel && !self.updater.ready {
            self.updater.ready = true;
            runtime::request(Request::Ready);
        }
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    #[test]
    fn picture_edits_can_be_saved_independently_after_canvas_autosave() {
        for (vibrance, contrast) in [(36, 0), (0, -22)] {
            let mut p = Preview::new();
            p.app.tab = 3;
            p.app.cfg.create_preset("Evening".into());
            p.app.save_changes(&p.ctx);
            let profile = p.app.active_index().unwrap();
            let picture = Picture {
                vibrance,
                contrast,
                ..Default::default()
            };
            p.app.cfg.state.display_composition.picture = picture;
            p.app.queue_layout();
            p.app.flush_layout();
            assert_eq!(p.app.saved.state.display_composition.picture, picture);
            assert_ne!(
                p.app.saved.profiles[profile]
                    .state
                    .display_composition
                    .picture,
                picture
            );
            assert!(p.app.cfg.preset_changed());
            let frame = |p: &mut Preview, click: Option<Pos2>| {
                let mut raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(980., 650.))),
                    ..Default::default()
                };
                if let Some(pos) = click {
                    raw.events.push(Event::PointerMoved(pos));
                    for pressed in [true, false] {
                        raw.events.push(Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::NONE,
                        });
                    }
                }
                p.ctx
                    .run_ui(raw, |ui| {
                        CentralPanel::no_frame().show(ui, |ui| {
                            p.app.chrome(ui, ui.max_rect());
                            let rect = Rect::from_min_size(pos2(180., 155.), vec2(246., 68.));
                            p.app.preset_picker(&mut split(ui, rect, "display-preset"));
                        });
                    })
                    .textures_delta
                    .clear();
            };
            frame(&mut p, None);
            frame(&mut p, Some(pos2(405., 211.)));
            assert_eq!(p.app.saved.display_presets[0].scene.picture, picture);
            assert_ne!(
                p.app.saved.profiles[profile]
                    .state
                    .display_composition
                    .picture,
                picture
            );
            frame(&mut p, Some(pos2(887., 107.)));
            assert_eq!(
                p.app.saved.profiles[profile]
                    .state
                    .display_composition
                    .picture,
                picture
            );
            p.app.cfg.state.display_composition.picture = Picture::default();
            p.app.switch_profile(&p.ctx, profile);
            assert_eq!(p.app.cfg.state.display_composition.picture, picture);
        }
    }

    #[test]
    fn picture_drag_survives_status_changes_and_leaving_the_popup() {
        let mut p = Preview::new();
        p.app.tab = 3;
        p.ctx.all_styles_mut(|s| s.animation_time = 0.);
        let mut render = |events, message: &str| {
            p.app.status = feedback::Status::new(message.into());
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1240., 810.))),
                events,
                ..Default::default()
            };
            let mut out = p.ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let r = ui.max_rect();
                    p.app.chrome(ui, r);
                    let body = Rect::from_min_max(pos2(28., 141.), r.max - vec2(28., 46.));
                    let mut page = split(ui, body, p.app.tab);
                    p.app.studio.ui(
                        &mut page,
                        &mut p.app.cfg,
                        &p.app.data,
                        true,
                        false,
                        &mut String::new(),
                    );
                });
            });
            out.textures_delta.clear();
            let thumb = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Rect(r)
                    if r.round_to_pixels == Some(false)
                        && r.rect.width() <= 22.1
                        && r.rect.top() > 220. =>
                {
                    Some(r.rect.center())
                }
                _ => None,
            });
            (p.app.cfg.state.display_composition.picture.vibrance, thumb)
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let toggle = pos2(893., 169.);
        render(vec![], "Saved");
        render(
            vec![
                Event::PointerMoved(toggle),
                button(toggle, true),
                button(toggle, false),
            ],
            "Saved",
        );
        render(vec![], "Saved");
        let start = render(vec![], "Saved").1.expect("vibrance thumb");
        render(
            vec![Event::PointerMoved(start), button(start, true)],
            "Saved",
        );
        let drag = |dx| vec![Event::PointerMoved(start + vec2(dx, 0.))];
        assert!(render(drag(25.), "Saved").0 > 0);
        assert_eq!(render(drag(190.), "").0, 100);
        assert_eq!(render(drag(-190.), "Preparing video").0, -100);
        assert_eq!(render(drag(0.), "").0, 0);
        let end = start + vec2(190., 0.);
        render(drag(190.), "");
        render(vec![button(end, false)], "");
        let (value, thumb) = render(drag(0.), "");
        assert_eq!(value, 100);
        assert!(thumb.is_some());
        render(
            vec![
                Event::PointerMoved(end),
                button(end, true),
                button(end, false),
            ],
            "",
        );
        assert!(render(vec![], "").1.is_none());
    }
    struct Preview {
        app: App,
        ctx: Context,
        thumb: Option<Pos2>,
    }
    impl Preview {
        fn new() -> Self {
            let ctx = Context::default();
            theme(&ctx);
            let mut app = App::new(true, None);
            app.logo = Some(ctx.load_texture(
                "logo",
                ColorImage::filled([1, 1], BLUE),
                TextureOptions::LINEAR,
            ));
            Self {
                app,
                ctx,
                thumb: None,
            }
        }
        fn cycle(&mut self, tab: usize, events: Vec<Event>) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1240., 670.))),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let mut out = self.ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    if app.confirm {
                        app.confirm_control(ui.ctx());
                    } else if tab == 3 {
                        app.studio
                            .ui(ui, &mut app.cfg, &app.data, true, false, &mut String::new());
                    } else {
                        app.editable_page(ui, tab, |app, ui| app.devices(ui, tab == 2));
                    }
                });
            });
            self.thumb = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Rect(r) if r.round_to_pixels == Some(false) && r.rect.width() <= 22.1 => {
                    Some(r.rect.center())
                }
                _ => None,
            });
            out.textures_delta.clear();
        }
        fn drag(&mut self, tab: usize, start: Pos2, end: Pos2) {
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.cycle(tab, vec![]);
            self.cycle(tab, vec![Event::PointerMoved(start), button(start, true)]);
            self.cycle(tab, vec![Event::PointerMoved(start.lerp(end, 0.2))]);
            self.cycle(tab, vec![Event::PointerMoved(end)]);
            self.cycle(tab, vec![button(end, false)]);
        }
        fn click(&mut self, tab: usize, x: f32, y: f32) {
            self.cycle(tab, vec![]);
            let pos = pos2(x, y);
            for pressed in [true, false] {
                self.cycle(
                    tab,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        }
        fn two_profiles() -> Self {
            let mut p = Self::new();
            let mut quiet = p.app.cfg.profiles[0].clone();
            quiet.id = "quiet".into();
            quiet.name = "Quiet".into();
            quiet.state.screen_brightness = 37;
            quiet.state.automatic_cooling = false;
            p.app.cfg.profiles.push(quiet);
            p.app.saved = p.app.cfg.clone();
            p
        }
    }
    #[test]
    fn firmware_requires_a_second_explicit_click_and_cancels_safely() {
        use crate::oled::firmware::View;
        for (scale, action) in [
            (1., "Escape"),
            (1.25, "Backdrop"),
            (1.5, "Cancel"),
            (1., "Install anyway"),
        ] {
            let mut p = Preview::new();
            p.app.firmware = View::Ready(2026042202);
            let mut frame = |events| {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(990., 535.))),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut install = false;
                let mut out = p.ctx.run_ui(input, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        if p.app.firmware_warning {
                            ui.disable()
                        }
                        p.app.oled_firmware(ui);
                    });
                    if p.app.firmware_warning {
                        install |= p.app.confirm_firmware(ui.ctx());
                    }
                });
                let labels = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) => {
                            Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                        }
                        _ => None,
                    })
                    .collect::<BTreeMap<_, _>>();
                out.textures_delta.clear();
                (install, p.app.firmware_warning, labels)
            };
            let click = |pos| {
                let button = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                vec![Event::PointerMoved(pos), button(true), button(false)]
            };
            frame(vec![]);
            let opener = frame(vec![]).2["Install firmware…"];
            let (install, open, _) = frame(click(opener));
            assert!(open && !install);
            frame(vec![]);
            let (install, open, labels) = frame(vec![]);
            assert!(open && !install && labels.contains_key("OLED firmware warning"));
            let event = match action {
                "Escape" => vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                "Backdrop" => click(pos2(20., 480.)),
                name => click(labels[name]),
            };
            let (install, open, _) = frame(event);
            assert!(!open, "{action}");
            assert_eq!(install, action == "Install anyway");
            assert_eq!(p.app.firmware, View::Ready(2026042202));
        }
    }
    #[test]
    fn firmware_settings_fit_compact_width_and_block_app_updates_while_busy() {
        use crate::oled::firmware::View;
        let mut p = Preview::new();
        for phase in [
            View::Idle,
            View::Ready(2026042202),
            View::Busy("Checking the new firmware version…".into()),
            View::Failed(
                "Windows can’t see the OLED. Check its USB connection before updating.".into(),
            ),
            View::Busy("Verified 2026091101. Restoring display…".into()),
            View::Done("Up to date · Firmware 2026091101 verified. Display restored.".into()),
            View::Failed("Firmware 2026091101 verified. Couldn’t restore the display.".into()),
        ] {
            p.app.firmware = phase;
            if p.app.firmware.busy() {
                assert!(p.app.update_blocker().unwrap().contains("OLED"));
            }
            for scale in [1., 1.25, 1.5] {
                let mut raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(370., 300.))),
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut out = p.ctx.run_ui(raw, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        let available = ui.available_rect_before_wrap();
                        ui.add_enabled_ui(false, |ui| p.app.oled_firmware(ui));
                        assert!(ui.min_rect().right() <= available.right() + 1.);
                        assert!(
                            ui.min_rect().bottom() <= available.bottom() + 1.,
                            "{scale} {:?} {:?} {:?}",
                            p.app.firmware,
                            ui.min_rect(),
                            available
                        );
                    });
                });
                out.textures_delta.clear();
            }
        }
    }
    #[test]
    fn draft_matching_the_next_profile_is_preserved() {
        let mut p = Preview::two_profiles();
        p.app.cfg.state = p.app.cfg.profiles[1].state.clone();
        let draft = p.app.cfg.state.clone();
        p.app.switch_profile(&p.ctx, 1);
        p.app.switch_profile(&p.ctx, 0);
        assert_eq!(p.app.cfg.state, draft);
        assert_ne!(p.app.saved.state, draft);
    }
    #[test]
    fn motherboard_names_require_an_expanded_section_and_enabled_headers() {
        for (width, scale) in [(924., 1.), (1184., 1.5), (924., 2.)] {
            let mut p = Preview::new();
            p.ctx.set_pixels_per_point(scale);
            p.ctx.all_styles_mut(|s| s.animation_time = 0.);
            let state = &mut p.app.cfg.state;
            state
                .fan_aliases
                .insert("/lpc/example".into(), "Header A".into());
            state.fan_aliases.insert(PUMP.into(), "USB pump".into());
            let aliases = state.fan_aliases.clone();
            let mut render = |click: Option<Pos2>| {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 625.))),
                    ..Default::default()
                };
                if let Some(pos) = click {
                    input.events.push(Event::PointerMoved(pos));
                    for pressed in [true, false] {
                        input.events.push(Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        });
                    }
                }
                let mut out = p.ctx.run_ui(input, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| p.app.settings(ui));
                });
                out.textures_delta.clear();
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) => {
                            Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                        }
                        _ => None,
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            render(None);
            let closed = render(None);
            assert!(!closed.contains_key("Motherboard fan control"));
            render(Some(closed["Advanced cooling"]));
            render(None);
            let open = render(None);
            assert!(!open.keys().any(|s| s.starts_with("Saved fans")));
            let toggle = open["Motherboard fan control"] - vec2(132., 0.);
            render(Some(toggle));
            assert!(render(None).contains_key("Saved fans   ·   Header A"));
            render(Some(toggle));
            assert!(!render(None).keys().any(|s| s.starts_with("Saved fans")));
            assert_eq!(p.app.cfg.state.fan_aliases, aliases);
            assert!(!p.app.cfg.state.motherboard_headers);
        }
    }
    #[test]
    fn switching_activates_saved_values_and_keeps_each_profiles_draft_separate() {
        let mut p = Preview::two_profiles();
        let original = p.app.saved.profiles[0].clone();
        p.app.cfg.state.screen_brightness = 63;
        p.app.cfg.disable_l_connect_on_startup = true;
        p.app.switch_profile(&p.ctx, 1);
        assert_eq!(p.app.saved.active_profile_id.as_deref(), Some("quiet"));
        assert_eq!(p.app.saved.state, p.app.cfg.profiles[1].state);
        assert_eq!(p.app.saved.profiles[0], original);
        assert!(!p.app.saved.disable_l_connect_on_startup);
        assert!(p.app.cfg.disable_l_connect_on_startup);
        p.app.cfg.state.screen_brightness = 25;
        p.app.save_changes(&p.ctx);
        assert_eq!(p.app.saved.profiles[1].state.screen_brightness, 25);
        assert_eq!(p.app.saved.profiles[0], original);
        p.app.switch_profile(&p.ctx, 0);
        assert_eq!(p.app.saved.state, original.state);
        assert_eq!(p.app.cfg.state.screen_brightness, 63);
        p.app.restore();
        assert_eq!(p.app.cfg.state, original.state);
    }
    #[test]
    fn selection_cannot_take_control_or_commit_a_failed_save() {
        let mut p = Preview::two_profiles();
        p.app.demo = false;
        let initial = p.app.saved.clone();
        p.app.switch_profile(&p.ctx, 1);
        assert_eq!(p.app.saved, initial);
        assert!(!p.app.armed);
        assert_eq!(p.app.cfg.active_profile_id.as_deref(), Some("quiet"));
        p.app.restore();
        p.app.armed = true;
        // A file cannot be a settings directory. Fail before dispatching any command.
        p.app.dir = std::env::current_exe().unwrap();
        p.app.switch_profile(&p.ctx, 1);
        assert_eq!(p.app.cfg, initial);
        p.app.cfg.state.screen_brightness = 44;
        p.app.save_changes(&p.ctx);
        assert_eq!(p.app.saved, initial);
        assert_eq!(p.app.cfg.profiles, initial.profiles);
        assert_eq!(p.app.cfg.state.screen_brightness, 44);
    }
    #[test]
    fn dashboard_selection_and_toolbar_save_work_in_one_click_each() {
        let mut p = Preview::two_profiles();
        let render = |p: &mut Preview, pos: Option<Pos2>, label: &str| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1240., 810.))),
                ..Default::default()
            };
            if let Some(pos) = pos {
                input.events.push(Event::PointerMoved(pos));
                for pressed in [true, false] {
                    input.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
            let mut out = p.ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let r = ui.max_rect();
                    p.app.chrome(ui, r);
                    let mut page = split(
                        ui,
                        Rect::from_min_max(pos2(28., 141.), r.max - vec2(28., 46.)),
                        0,
                    );
                    p.app.dashboard(&mut page);
                });
            });
            out.textures_delta.clear();
            out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
        };
        let combo = render(&mut p, None, "Balanced").unwrap();
        render(&mut p, Some(combo), "Quiet");
        let quiet = render(&mut p, None, "Quiet").unwrap();
        render(&mut p, Some(quiet), "Save profile");
        assert_eq!(p.app.saved.active_profile_id.as_deref(), Some("quiet"));
        assert_eq!(p.app.saved.state.screen_brightness, 37);
        p.app.cfg.state.screen_brightness = 49;
        let save = render(&mut p, None, "Save profile").unwrap();
        assert!(save.y < 140.);
        render(&mut p, Some(save), "Save profile");
        assert_eq!(p.app.saved.profiles[1].state.screen_brightness, 49);
        assert_eq!(p.app.cfg, p.app.saved);
    }
    #[test]
    fn dismissing_the_confirmation_preserves_the_draft() {
        let mut p = Preview::new();
        p.app.cfg.state.screen_brightness = 43;
        let saved = p.app.saved.clone();
        p.app.confirm = true;
        p.cycle(0, vec![]);
        p.cycle(
            0,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!p.app.confirm);
        p.app.confirm = true;
        p.cycle(0, vec![]);
        p.click(0, 50., 100.);
        assert!(!p.app.confirm);
        assert_eq!(p.app.saved, saved);
        assert_eq!(p.app.cfg.state.screen_brightness, 43);
    }
    #[test]
    fn cooling_renames_in_header_with_enter_and_escape() {
        let mut p = Preview::new();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        p.click(1, 1045., 42.);
        assert_eq!(p.app.rename, PUMP);
        p.cycle(1, vec![]);
        p.cycle(1, vec![Event::Text("Main".into())]);
        assert_eq!(p.app.cfg.state.fan_aliases[PUMP], "Main");
        p.cycle(1, vec![key(Key::Escape)]);
        assert!(p.app.rename.is_empty());
        assert_eq!(p.app.cfg.state.fan_aliases, p.app.saved.state.fan_aliases);
        p.click(1, 1045., 42.);
        p.cycle(1, vec![]);
        p.cycle(1, vec![Event::Text("Pump A".into())]);
        p.cycle(1, vec![key(Key::Enter)]);
        assert!(p.app.rename.is_empty());
        assert_eq!(p.app.cfg.state.fan_aliases[PUMP], "Pump A");
    }
    #[test]
    fn history_shortcuts_are_per_page_and_dont_send_or_save() {
        let mut p = Preview::new();
        let key = |redo| {
            vec![Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers {
                    ctrl: true,
                    command: true,
                    shift: redo,
                    ..Default::default()
                },
            }]
        };
        let original = p.app.cfg.clone();
        p.click(1, 800., 165.);
        let grip = p.thumb.unwrap();
        p.drag(1, grip, grip + vec2(160., 0.));
        let speed = p.app.cfg.state.fan_assignments[PUMP];
        p.click(2, 916., 164.);
        let light = p.app.cfg.state.lighting_assignments[RING].clone();
        p.click(3, 97., 212.);
        p.click(3, 158., 635.);
        let layers = p.app.cfg.state.display_composition.layers.len();
        assert_eq!(layers, 7);
        p.cycle(1, key(false));
        assert_eq!(p.app.cfg.state.fan_assignments[PUMP].static_duty, 45.);
        assert_eq!(p.app.cfg.state.fan_assignments[PUMP].mode, 1);
        assert_eq!(p.app.cfg.state.lighting_assignments[RING], light);
        assert_eq!(p.app.cfg.state.display_composition.layers.len(), layers);
        p.cycle(3, key(false));
        assert_eq!(p.app.cfg.state.display_composition.layers.len(), layers - 1);
        p.cycle(2, key(false));
        assert_eq!(
            p.app.cfg.state.lighting_assignments,
            original.state.lighting_assignments
        );
        p.cycle(1, key(true));
        p.cycle(2, key(true));
        p.cycle(3, key(true));
        assert_eq!(p.app.cfg.state.fan_assignments[PUMP], speed);
        assert_eq!(p.app.cfg.state.lighting_assignments[RING], light);
        assert_eq!(p.app.cfg.state.display_composition.layers.len(), layers);
        assert_eq!(p.app.live, original.state);
        assert_eq!(p.app.saved, original);
    }
    #[test]
    fn display_power_and_brightness_share_the_layer_timeline() {
        let mut p = Preview::new();
        let original = p.app.cfg.state.clone();
        p.cycle(3, vec![]);
        let thumb = p.thumb.unwrap();
        p.drag(3, thumb, thumb - vec2(70., 0.));
        let changed = p.app.cfg.state.screen_brightness;
        assert!(changed < original.screen_brightness);
        p.click(3, 45., 60.);
        assert_ne!(p.app.cfg.state.display_enabled, original.display_enabled);
        p.click(3, 815., 144.);
        assert_eq!(p.app.cfg.state.screen_brightness, changed);
        assert_eq!(p.app.cfg.state.display_enabled, original.display_enabled);
        p.click(3, 815., 144.);
        assert_eq!(p.app.cfg.state, original);
    }
    #[test]
    fn cooling_and_lighting_edit_only_the_draft() {
        let mut p = Preview::new();
        p.click(1, 800., 165.);
        assert_eq!(p.app.cfg.state.fan_assignments[PUMP].mode, 1);
        assert_eq!(p.app.saved.state.fan_assignments[PUMP].mode, 2);
        p.click(1, 1055., 315.);
        assert_eq!(p.app.cfg.state.fan_assignments[PUMP].static_duty, 45.);
        let thumb = p.thumb.expect("pump speed handle");
        p.drag(1, thumb, thumb + vec2(160., 0.));
        assert!(p.app.cfg.state.fan_assignments[PUMP].static_duty > 60.);
        p.click(2, 916., 164.);
        assert_eq!(p.app.cfg.state.lighting_assignments[RING].effect, 1);
        p.app.restore();
        assert_eq!(p.app.cfg, p.app.saved);
    }
    #[test]
    fn p28_apply_is_live_and_local_and_save_is_persistent() {
        let mut p = Preview::two_profiles();
        let original = p.app.saved.clone();
        p.app.data.header_rpm = [Some(771), Some(1077)];
        p.app.data.header_status = Some([1, 1]);
        for id in HEADERS {
            p.app.data.fans.push(Output {
                id: id.into(),
                read_only: true,
                rpm: Some(771),
                ..Default::default()
            });
        }
        p.app.fan = RAD.into();
        p.app.cfg.state.radiator = Fan {
            mode: 1,
            static_duty: 90.,
            ..Default::default()
        };
        p.app.cfg.state.fan_assignments.get_mut(PUMP).unwrap().mode = 1;
        p.app.cfg.state.curve[0].duty = 48.;
        p.app.cfg.state.screen_brightness = 13;
        assert!(!p.app.cfg.state.same_speed(&p.app.live, RAD));
        p.click(1, 1204., 175.);
        assert!(p.app.cfg.state.same_speed(&p.app.live, RAD));
        assert_eq!(p.app.live.radiator.static_duty, 90.);
        assert_eq!(p.app.live.radiator.mode, 1);
        assert_eq!(p.app.live.fan_assignments, original.state.fan_assignments);
        assert_eq!(p.app.live.curve, original.state.curve);
        assert_eq!(
            p.app.live.screen_brightness,
            original.state.screen_brightness
        );
        assert_eq!(p.app.saved, original);
        p.app.restore();
        assert_eq!(p.app.live, original.state);
        p.app.cfg.state.radiator = Fan {
            mode: 1,
            static_duty: 70.,
            ..Default::default()
        };
        p.app.save_changes(&p.ctx);
        assert_eq!(p.app.saved.profiles[0].state.radiator.static_duty, 70.);
        assert_eq!(p.app.live, original.state);
        p.app.switch_profile(&p.ctx, 1);
        p.app.switch_profile(&p.ctx, 0);
        assert_eq!(p.app.live.radiator.static_duty, 70.);
    }
    #[test]
    fn tray_reopen_retains_session_speed_and_revert_baseline() {
        let mut p = Preview::new();
        let saved = p.app.saved.clone();
        p.app.cfg.state.radiator = Fan {
            mode: 1,
            static_duty: 90.,
            ..Default::default()
        };
        p.app.apply_speed(RAD);
        let start = Start {
            from_tray: true,
            live: Some(p.app.live.clone()),
            blocked: false,
            draft: Some(Draft {
                cfg: p.app.cfg.clone(),
                before_preview: p.app.before_preview.clone(),
                tab: 1,
                ..Default::default()
            }),
        };
        let mut reopened = App::new(
            true,
            Some(serde_json::from_slice(&serde_json::to_vec(&start).unwrap()).unwrap()),
        );
        reopened.panel = false;
        assert!(reopened.focus_on_show);
        assert_eq!(reopened.live.radiator.static_duty, 90.);
        assert_eq!(reopened.saved, saved);
        reopened.restore();
        assert_eq!(reopened.live, saved.state);
        assert_eq!(reopened.cfg, saved);
    }
    #[test]
    fn radiator_and_update_notice_fit_compact_and_scaled_editors() {
        for (width, height, scale) in [(980., 650., 1.), (990., 660., 1.25), (1240., 810., 2.)] {
            let mut p = Preview::new();
            p.app.data.fans.retain(|o| o.id != P28);
            for id in HEADERS {
                p.app.data.fans.push(Output {
                    id: id.into(),
                    read_only: true,
                    rpm: Some(1100),
                    ..Default::default()
                });
            }
            p.app.data.header_rpm = [Some(770), Some(1094)];
            p.app.data.header_status = Some([1, 2]);
            p.app.fan = RAD.into();
            p.app.tab = 1;
            p.app.updater.receive(crate::updater::View {
                automatic: true,
                version: Some("8.0.2".into()),
                phase: crate::updater::Phase::Available,
            });
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let mut out = p.ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let r = ui.max_rect();
                    p.app.chrome(ui, r);
                    let mut page = split(
                        ui,
                        Rect::from_min_max(pos2(28., 141.), r.max - vec2(28., 46.)),
                        1,
                    );
                    p.app.devices(&mut page, false);
                });
            });
            out.textures_delta.clear();
            let mut labels = vec![];
            for shape in &out.shapes {
                if let Shape::Text(t) = &shape.shape {
                    let name = t.galley.text();
                    if name.contains("Board ")
                        || matches!(
                            name,
                            "P28 fans"
                                | "Identify"
                                | "Apply"
                                | "Fixed speed"
                                | "Temperature curve"
                                | "SYS_FAN1"
                                | "SYS_FAN3"
                        )
                    {
                        assert!(
                            shape
                                .clip_rect
                                .expand(1.)
                                .contains_rect(Rect::from_min_size(t.pos, t.galley.size())),
                            "Clipped {name} at {width}x{scale}"
                        );
                    }
                    labels.push(name);
                }
            }
            assert_eq!(labels.iter().filter(|s| **s == "Identify").count(), 2);
            assert!(
                !labels
                    .iter()
                    .any(|s| s.contains("Not applied") || *s == "Session only")
            );
            for label in [
                "P28 fans",
                "Apply",
                "770   /   1094 RPM",
                "Fixed speed",
                "Temperature curve",
                "SYS_FAN1",
                "SYS_FAN3",
            ] {
                assert!(
                    labels.contains(&label),
                    "Missing {label} at {width} {labels:?}"
                );
            }
        }
    }
    #[test]
    fn update_defers_for_current_and_parked_drafts_or_setup() {
        let mut p = Preview::two_profiles();
        assert!(p.app.update_blocker().is_none());
        p.app.cfg.state.screen_brightness = 31;
        assert!(p.app.update_blocker().is_some());
        p.app.switch_profile(&p.ctx, 1);
        assert!(p.app.update_blocker().is_some());
        p.app.switch_profile(&p.ctx, 0);
        assert_eq!(p.app.cfg.state.screen_brightness, 31);
        p.app.restore();
        assert!(p.app.update_blocker().is_none());
        p.app.setup_pending = true;
        assert!(p.app.update_blocker().is_some());
    }
    #[test]
    fn named_radiator_banks_fit_beside_three_usb_groups_without_controls() {
        for (width, height, scale) in [(924., 460., 1.), (1184., 623., 1.25), (924., 460., 2.)] {
            let mut p = Preview::new();
            p.app.data.fans.retain(|fan| fan.id != P28);
            for (index, name) in [(1, "P28 1"), (3, "P28 2")] {
                let id = format!("/lpc/it8696e/0/control/{index}");
                p.app.cfg.state.fan_aliases.insert(id.clone(), name.into());
                p.app.fan = id;
            }
            crate::sensors::board::add_readings(
                &p.app.cfg.state,
                crate::sensor_wire::FanSample {
                    chip: 0x8696,
                    rpm: [Some(1900), Some(773), None, Some(1075), None, None],
                },
                &mut p.app.data.fans,
            );
            p.app.data.fans.push(Output {
                id: "hid:hub:4".into(),
                ..Default::default()
            });
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let mut out = p.ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| p.app.devices(ui, false));
            });
            out.textures_delta.clear();
            let mut names = Vec::new();
            for shape in &out.shapes {
                if let Shape::Text(t) = &shape.shape {
                    let text = t.galley.text();
                    if text.starts_with("SL-Infinity") || text.starts_with("P28 ") {
                        assert!(
                            shape
                                .clip_rect
                                .contains_rect(Rect::from_min_size(t.pos, t.galley.size())),
                            "{text} clipped at {scale}"
                        );
                    }
                    names.push(text);
                }
            }
            for label in [
                "6",
                "P28 1",
                "P28 2",
                "773 RPM   ·   Motherboard",
                "1075 RPM   ·   Motherboard",
            ] {
                assert!(names.contains(&label), "{label} missing from {names:?}");
            }
            assert!(!names.iter().any(|t| t.contains("receiver")
                || matches!(*t, "Identify" | "Fan control" | "Fixed speed")));
        }
    }
    #[test]
    fn idle_port_accordion_selects_without_mutating_assignments() {
        let mut p = Preview::new();
        p.app.data.fans.truncate(1);
        p.app.data.fans.push(Output {
            read_only: false,
            id: "empty".into(),
            name: "Unused".into(),
            rpm: None,
        });
        p.click(1, 95., 145.);
        assert!(p.app.show_idle);
        p.click(1, 95., 199.);
        assert_eq!(p.app.fan, "empty");
        p.click(1, 95., 145.);
        p.cycle(1, vec![]);
        assert!(!p.app.show_idle);
        assert_eq!(p.app.fan, PUMP);
        assert_eq!(p.app.cfg, p.app.saved);
    }
    #[test]
    fn dragging_a_layer_changes_the_stack() {
        let mut p = Preview::new();
        let start = pos2(97., 212.);
        let end = pos2(97., 314.);
        p.drag(3, start, end);
        assert_eq!(p.app.cfg.state.display_composition.layers[0].kind, 1);
    }
    #[test]
    fn group_headers_fold_drag_and_move_the_entire_group() {
        let mut p = Preview::new();
        for (i, l) in p
            .app
            .cfg
            .state
            .display_composition
            .layers
            .iter_mut()
            .enumerate()
        {
            l.name = i.to_string();
            l.group_name = Some(format!("Group {}", 1 + i / 2));
        }
        let order = |p: &Preview| {
            p.app
                .cfg
                .state
                .display_composition
                .layers
                .iter()
                .map(|l| l.name.as_str())
                .collect::<String>()
        };
        p.click(3, 97., 207.);
        assert_eq!(order(&p), "012345");
        p.click(3, 97., 635.);
        assert_eq!(order(&p), "230145");
        p.click(3, 36., 635.);
        assert_eq!(order(&p), "012345");
        p.drag(3, pos2(97., 207.), pos2(97., 323.));
        assert_eq!(order(&p), "230145");
        let before = p.app.cfg.state.display_composition.layers.clone();
        p.cycle(
            3,
            vec![Event::Key {
                key: Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(order(&p), "230145");
        for (i, layer) in p
            .app
            .cfg
            .state
            .display_composition
            .layers
            .iter()
            .enumerate()
        {
            let step = if (2..4).contains(&i) { 1. } else { 0. };
            assert_eq!(layer.y, before[i].y - step);
            assert_eq!(layer.x, before[i].x);
        }
        p.click(3, 36., 635.);
        assert_eq!(order(&p), "012345");
        p.click(3, 97., 207.);
        p.click(3, 97., 247.);
        p.click(3, 97., 635.);
        assert_eq!(order(&p), "102345");
        // An expanded group can move past a second expanded group without
        // splitting either group or reversing the children. Undo restores it.
        p.drag(3, pos2(97., 207.), pos2(97., 394.));
        assert_eq!(order(&p), "231045");
        p.click(3, 815., 144.);
        assert_eq!(order(&p), "102345");
    }
    #[test]
    fn layer_actions_select_duplicate_and_undo() {
        let mut p = Preview::new();
        p.click(3, 97., 212.);
        p.click(3, 158., 635.);
        assert_eq!(p.app.cfg.state.display_composition.layers.len(), 7);
        p.click(3, 815., 144.);
        assert_eq!(p.app.cfg.state.display_composition.layers.len(), 6);
    }
}
