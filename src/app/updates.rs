use super::*;
use crate::updater::{Action as UpdateAction, Phase, View};

#[derive(Default)]
pub(super) struct Editor {
    view: View,
    error: Option<String>,
    restart: Option<Instant>,
    pub ready: bool,
    pub install: bool,
}
impl Editor {
    pub(super) fn automatic(&self) -> bool {
        self.view.automatic
    }
    pub fn open(&self) -> bool {
        self.view.phase.busy() || self.error.is_some()
    }
    pub fn receive(&mut self, view: View) {
        if self.view.phase != view.phase
            && let Phase::Failed(msg) | Phase::CheckFailed(msg) = &view.phase
        {
            self.error = Some(msg.clone());
        }
        self.view = view;
    }
}
fn arrow(ui: &Ui, at: Pos2, color: Color32) {
    let stroke = Stroke::new(1.7, color);
    let p = ui.painter();
    p.line_segment([at - vec2(0., 8.), at + vec2(0., 3.)], stroke);
    p.add(Shape::line(
        vec![at + vec2(-5., -2.), at + vec2(0., 3.), at + vec2(5., -2.)],
        stroke,
    ));
    p.line_segment([at + vec2(-7., 7.), at + vec2(7., 7.)], stroke);
}
impl App {
    pub(super) fn update_blocker(&self) -> Option<String> {
        if self.firmware.busy() {
            return Some("Wait for the OLED firmware operation to finish.".into());
        }
        if self.setup_pending {
            return Some("Let sensor setup finish before updating.".into());
        }
        if self.cfg != self.saved
            || self.before_preview.is_some()
            || self.profile_edit
            || !self.rename.is_empty()
        {
            return Some("Save or revert your edits before updating Silah.".into());
        }
        if let Some(p) = self
            .cfg
            .profiles
            .iter()
            .find(|p| self.profile_edits.contains_key(&p.id))
        {
            return Some(format!(
                "Save or revert the changes in “{}” before updating.",
                p.name
            ));
        }
        None
    }
    fn begin_update(&mut self) {
        if self.updater.view.phase.busy() {
            return;
        }
        if let Some(msg) = self.update_blocker() {
            self.updater.error = Some(msg);
            return;
        }
        self.updater.error = None;
        self.updater.restart = None;
        self.updater.view.phase = Phase::Downloading(0, 0);
        runtime::request(Request::Updater(UpdateAction::Install));
    }
    pub(super) fn update_badge(&mut self, ui: &mut Ui, right: f32) {
        let Some(v) = &self.updater.view.version else {
            return;
        };
        let text = format!("Update available · v{v}");
        let rect = Rect::from_center_size(pos2(right - 214., 37.), Vec2::splat(34.));
        let b = hit(ui, rect, "update-now", &text, false);
        let hot = hover(ui, &b);
        let tint = BLUE.lerp_to_gamma(TEXT, hot);
        let p = ui.painter();
        p.circle_filled(rect.center(), 16., BLUE.gamma_multiply(0.14 + hot * 0.12));
        p.circle_stroke(
            rect.center(),
            16.,
            (
                1.,
                if b.has_focus() {
                    BLUE
                } else {
                    tint.gamma_multiply(0.48 + hot * 0.32)
                },
            ),
        );
        arrow(ui, rect.center(), tint);
        ui.painter()
            .circle_filled(rect.right_top() + vec2(-3., 3.), 3.5, MINT);
        if b.on_hover_text(text).clicked() {
            self.begin_update();
        }
    }
    pub(super) fn set_automatic_updates(&mut self, on: bool) {
        self.updater.view.automatic = on;
        if !self.demo {
            runtime::request(Request::Updater(UpdateAction::Auto(on)));
        }
    }
    pub(super) fn update_settings(&mut self, ui: &mut Ui) {
        if !self.panel {
            return;
        }
        let mut on = self.updater.automatic();
        if control(ui, &mut on, "Check for updates daily").changed() {
            self.set_automatic_updates(on);
        }
        let v = &self.updater.view;
        if let Some(version) = &v.version
            && primary(ui, &format!("Update available · v{version}")).clicked()
        {
            self.begin_update();
        }
        ui.horizontal_wrapped(|ui| {
            let checking = self.updater.view.phase == Phase::Checking;
            if enabled_button(
                ui,
                if checking {
                    "Checking…"
                } else {
                    "Check for updates"
                },
                !checking,
            )
            .clicked()
            {
                self.updater.view.phase = Phase::Checking;
                runtime::request(Request::Updater(UpdateAction::Check));
            }
            if self.updater.view.phase == Phase::Current {
                ui.colored_label(MINT, "Up to date");
            }
        });
        ui.add_space(6.);
    }
    pub(super) fn update_modal(&mut self, ctx: &Context) {
        let mut retry = false;
        let mut dismiss = false;
        let u = &self.updater;
        let result = Modal::new(Id::unique("silah-update"))
            .backdrop_color(Color32::TRANSPARENT)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let r = ctx.content_rect();
                ui.painter().with_clip_rect(r).rect_filled(
                    r,
                    shell::corner_radius(ctx),
                    Color32::from_black_alpha(166),
                );
                Frame::new()
                    .fill(Color32::from_rgb(15, 27, 36))
                    .corner_radius(22)
                    .inner_margin(26)
                    .stroke((1., Color32::from_rgba_unmultiplied(151, 208, 223, 75)))
                    .shadow(epaint::Shadow {
                        offset: [0, 10],
                        blur: 42,
                        spread: 2,
                        color: Color32::from_black_alpha(136),
                    })
                    .show(ui, |ui| {
                        ui.set_width(364.);
                        ui.horizontal(|ui| {
                            let (icon, _) =
                                ui.allocate_exact_size(Vec2::splat(36.), Sense::hover());
                            ui.painter().circle_filled(
                                icon.center(),
                                18.,
                                Color32::from_rgb(26, 61, 75),
                            );
                            arrow(ui, icon.center(), BLUE);
                            ui.heading(if u.error.is_some() {
                                "Update paused".into()
                            } else {
                                format!(
                                    "Updating Silah  ·  v{}",
                                    u.view.version.as_deref().unwrap_or_default()
                                )
                            });
                        });
                        ui.add_space(12.);
                        if let Some(msg) = &u.error {
                            ui.label(msg);
                            ui.add_space(10.);
                            ui.horizontal(|ui| {
                                if self.update_blocker().is_none() {
                                    retry = primary(ui, "Retry").clicked();
                                }
                                dismiss = button(ui, "Close").clicked();
                            });
                        } else {
                            let (name, fraction) = match u.view.phase {
                                Phase::Downloading(_, 0) => ("Fetching release".to_string(), 0.),
                                Phase::Downloading(n, total) => (
                                    format!(
                                        "Downloading   ·   {:.1} of {:.1} MB",
                                        n as f64 / 1e6,
                                        total as f64 / 1e6
                                    ),
                                    n as f32 / total as f32,
                                ),
                                Phase::Verifying => ("Verifying".into(), 1.),
                                Phase::Installing => ("Installing".into(), 1.),
                                _ => ("Restarting".into(), 1.),
                            };
                            ui.horizontal(|ui| {
                                ui.label(name);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if fraction > 0. {
                                        ui.colored_label(BLUE, format!("{:.0}%", fraction * 100.));
                                    } else {
                                        ui.spinner();
                                    }
                                });
                            });
                            let track = row(ui, 6.);
                            ui.painter().rect_filled(track, 3, FIELD);
                            if fraction > 0. {
                                ui.painter().rect_filled(
                                    track.with_max_x(track.left() + track.width() * fraction),
                                    3,
                                    BLUE,
                                );
                            }
                            ui.add_space(6.);
                            sub(ui, "Silah will reopen automatically.");
                        }
                        let warning = self.status.text(ctx, Instant::now());
                        if !warning.is_empty() {
                            ui.add_space(8.);
                            ui.colored_label(GOLD, warning);
                        }
                    });
            });
        if u.error.is_some() {
            if dismiss || result.should_close() {
                self.updater.error = None;
                runtime::request(Request::Updater(UpdateAction::Dismiss));
            } else if retry {
                self.updater.error = None;
                if self.updater.view.version.is_some()
                    && !matches!(self.updater.view.phase, Phase::CheckFailed(_))
                {
                    self.begin_update();
                } else {
                    self.updater.view.phase = Phase::Checking;
                    runtime::request(Request::Updater(UpdateAction::Check));
                }
            }
        } else if self.updater.view.phase == Phase::Restarting {
            let start = self.updater.restart.get_or_insert_with(Instant::now);
            let left = Duration::from_millis(340).saturating_sub(start.elapsed());
            if left.is_zero() {
                if let Some(msg) = self.update_blocker() {
                    self.updater.error = Some(msg);
                    runtime::request(Request::Updater(UpdateAction::Cancel));
                } else {
                    self.updater.install = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }
}
