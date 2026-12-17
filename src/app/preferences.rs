use super::*;
impl App {
    pub(super) fn oled_firmware(&mut self, ui: &mut Ui) {
        use crate::oled::firmware::{Command, TARGET, View};
        ui.heading("OLED firmware");
        sub(ui, format!("HydroShift II OLED Curved   ·   ZIP {TARGET}"));
        let mut command = None;
        match &self.firmware {
            View::Busy(text) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    sub(ui, text);
                });
                ui.colored_label(GOLD, "Keep power and USB connected.");
            }
            View::Ready(current) => {
                ui.colored_label(MINT, format!("Verified ZIP   ·   {current}  →  {TARGET}"));
                sub(
                    ui,
                    "Experimental update. Review the risks before installing.",
                );
                ui.add_space(6.);
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, "Install firmware…").clicked() {
                        self.firmware_warning = true;
                    }
                    if button(ui, "Cancel").clicked() {
                        command = Some(Command::Cancel)
                    }
                });
            }
            other => {
                match other {
                    View::Failed(s) => {
                        ui.colored_label(GOLD, s);
                    }
                    View::Done(s) => {
                        ui.colored_label(MINT, s);
                    }
                    _ => {}
                }
                if ui
                    .add_enabled_ui(self.armed && !self.demo && !self.status.sending(), |ui| {
                        button(ui, "Check firmware ZIP")
                    })
                    .inner
                    .clicked()
                    && let Some(path) = platform::browse_firmware()
                {
                    command = Some(Command::Inspect(path));
                }
            }
        }
        if let Some(cmd) = command {
            self.request_firmware(cmd);
        }
    }
    pub(super) fn request_firmware(&mut self, cmd: crate::oled::firmware::Command) {
        runtime::request(Request::Display(Action::Firmware(cmd)));
        self.firmware = crate::oled::firmware::View::Busy("Waiting for the display…".into());
    }
    fn sensor_setup(&mut self, ui: &mut Ui, upgrade: bool) {
        if self.setup_pending {
            ui.horizontal(|ui| {
                ui.spinner();
                sub(ui, "Finish setup in the Windows dialog.");
            });
        } else if crate::setup::available() || self.demo {
            let (text, action) = if upgrade {
                (
                    "Update the sensor for slower background sampling and motherboard fan support.",
                    "Update sensor",
                )
            } else {
                (
                    "Included with Silah. Requires one-time Windows approval.",
                    "Enable CPU temperature",
                )
            };
            sub(ui, text);
            ui.add_space(6.);
            if primary(ui, action).clicked() {
                if self.demo {
                    self.setup_message = "Preview only. No changes were made.".into();
                } else {
                    self.setup_pending = true;
                    self.setup_message.clear();
                    let notify = notice(ui.ctx(), &self.tx);
                    std::thread::spawn(move || {
                        let result = crate::setup::run(upgrade);
                        notify(format!("@sensor-setup:{result}"));
                    });
                }
            }
            if !self.setup_message.is_empty() {
                sub(ui, &self.setup_message);
            }
        } else {
            sub(ui, "Use the portable build to install the sensor.");
        }
    }
    fn cpu_card(&mut self, ui: &mut Ui) {
        let installed = self.data.cpu_source == "Silah CPU Sensor";
        let card = Frame::new()
            .fill(Color32::from_black_alpha(52))
            .corner_radius(13)
            .inner_margin(14);
        card.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (b, _) = ui.allocate_exact_size(Vec2::splat(22.), Sense::hover());
                icon(ui.painter(), b.center(), 5, BLUE);
                section(ui, "CPU temperature");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.data.cpu.is_some() {
                        ui.colored_label(MINT, degrees(self.data.cpu));
                    } else {
                        let status = if self.setup_pending {
                            "Setting up"
                        } else if installed {
                            "Waiting for data"
                        } else {
                            "Optional"
                        };
                        ui.colored_label(GOLD, status);
                    }
                });
            });
            if self.data.cpu.is_some() {
                sub(ui, format!("Source  ·  {}", self.data.cpu_source));
            } else if installed {
                sub(ui, "Silah CPU Sensor is running. Waiting for a reading from your processor.");
            }
            if self.data.needs_sensor_update || (!installed && self.data.cpu.is_none()) {
                self.sensor_setup(ui,self.data.needs_sensor_update);
                ui.collapsing("What changes on this PC?", |ui| {
                    sub(ui, "The service reads CPU temperature and supported motherboard fan RPM. It also supports optional P28 speed control on two system fan headers. Setup adds the signed PawnIO driver if needed.");
                    sub(ui, "The service stops reading when Silah exits. Remove Silah CPU Sensor in Windows Settings to uninstall it. The shared driver stays installed.");
                });
            }
        });
    }
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        let r = row(ui, ui.available_height().max(462.));
        let mut left = panel(ui, r.with_max_x(r.center().x - 8.), 23., "system");
        let mut right = panel(ui, r.with_min_x(r.center().x + 8.), 23., "sensors");
        ScrollArea::vertical()
            .id_salt("preferences")
            .show(&mut left, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Windows");
                ui.add_space(10.);
                let on = self
                    .startup
                    .get_or_insert_with(|| !self.demo && platform::startup_status());
                if ui
                    .add_enabled_ui(self.armed, |ui| control(ui, on, "Start Silah with Windows"))
                    .inner
                    .changed()
                    && let Err(e) = platform::startup(*on)
                {
                    *on = platform::startup_status();
                    self.status.error(format!("Could not update startup. {e}"));
                }
                sub(
                    ui,
                    if self.armed {
                        "Opens this copy in the tray when you sign in."
                    } else {
                        "Available when Silah has control of the hardware."
                    },
                );
                ui.add_space(6.);
                control(
                    ui,
                    &mut self.cfg.disable_l_connect_on_startup,
                    "Disable L-Connect services",
                );
                sub(
                    ui,
                    "Takes effect when you save. Requires administrator access.",
                );
                ui.add_space(12.);
                ui.separator();
                ui.add_space(8.);
                ui.heading("About Silah");
                sub(
                    ui,
                    format!(
                        "Version {}   ·   {}",
                        env!("CARGO_PKG_VERSION"),
                        self.renderer
                    ),
                );
                self.update_settings(ui);
                ui.collapsing("Third-party notices", |ui| {
                    ui.collapsing("Silah license (GPL-3.0)", |ui| {
                        ui.label(include_str!("../../LICENSE"));
                    });
                    ui.collapsing("Font license", |ui| {
                        ui.label(include_str!("../../assets/dm-sans-LICENSE.txt"));
                    });
                    const NOTICES: &str = concat!(
                        include_str!("../../third_party/README.md"),
                        "\n",
                        include_str!("../../third_party/licenses/LGPL-2.1.txt"),
                        "\n",
                        include_str!("../../third_party/licenses/MPL-2.0.txt"),
                        "\n",
                        include_str!("../../assets/notices.txt")
                    );
                    if button(ui, "Copy all notices").clicked() {
                        ui.ctx().copy_text(NOTICES.to_owned());
                    }
                    static ROWS: std::sync::OnceLock<Vec<&str>> = std::sync::OnceLock::new();
                    let lines = ROWS.get_or_init(|| NOTICES.lines().collect());
                    ScrollArea::both()
                        .id_salt("notices")
                        .max_height(180.)
                        .show_rows(
                            ui,
                            ui.text_style_height(&TextStyle::Monospace),
                            lines.len(),
                            |ui, rows| {
                                for line in &lines[rows] {
                                    ui.add(Label::new(RichText::new(*line).monospace()).extend());
                                }
                            },
                        );
                });
                ui.add_space(10.);
                if ui
                    .add_enabled_ui(!self.firmware.busy(), |ui| button(ui, "Exit Silah"))
                    .inner
                    .clicked()
                {
                    platform::EXIT.store(true, Ordering::Release);
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
            });
        let sensors = ScrollArea::vertical().id_salt("sensors");
        sensors.show(&mut right, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Sensors and fans");
            ui.add_space(4.);
            self.cpu_card(ui);
            ui.add_space(9.);
            ui.separator();
            ui.add_space(2.);
            ui.collapsing("Advanced cooling", |ui| {
                let s = &mut self.cfg.state;
                control(ui, &mut s.motherboard_headers, "Motherboard fan control");
                sub(
                    ui,
                    if s.paired() {
                        "Leave off for P28 fans. Direct control of other headers requires administrator access."
                    } else {
                        "For fans plugged directly into the X870E AORUS MASTER. Requires PawnIO and administrator access."
                    },
                );
                if s.motherboard_headers {
                    let names = s
                        .fan_aliases
                        .iter()
                        .filter(|(id, name)| id.starts_with("/lpc/") && !name.trim().is_empty())
                        .map(|(_, name)| name.as_str())
                        .collect::<Vec<_>>();
                    if !names.is_empty() {
                        sub(ui, format!("Saved fans   ·   {}", names.join(", ")));
                    }
                }
                ui.separator();
                slider(
                    ui,
                    "Update fan control every",
                    &mut s.poll_interval_ms,
                    750..=10000,
                    250.,
                    " ms",
                );
                slider(
                    ui,
                    "Ignore changes smaller than",
                    &mut s.hysteresis_celsius,
                    0.0..=10.,
                    0.1,
                    " °C",
                );
                slider(
                    ui,
                    "Speed change limit per reading",
                    &mut s.max_ramp_percent_per_tick,
                    1.0..=30.,
                    1.,
                    "%",
                );
            });
            ui.separator();
            ui.add_space(3.);
            self.oled_firmware(ui);
        });
    }
}
