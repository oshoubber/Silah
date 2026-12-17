use super::*;

fn quantity(n: usize, what: &str) -> String {
    match n {
        0 => "Device defaults".into(),
        1 => format!("1 {what}"),
        _ => format!("{n} {what}s"),
    }
}
impl App {
    fn summary(&self, ui: &mut Ui) {
        let s = &self.cfg.state;
        let summary = row(ui, 134.);
        let p = ui.painter();
        p.rect_filled(summary, 14, Color32::from_black_alpha(67));
        p.rect_stroke(summary, 14, (1., LINE), StrokeKind::Inside);
        let count = self
            .data
            .lights
            .iter()
            .filter(|(id, _)| s.lighting_assignments.contains_key(id))
            .count();
        let outputs = self
            .data
            .fans
            .iter()
            .filter(|o| {
                s.fan_assignments
                    .get(&o.id)
                    .is_some_and(|f| matches!(f.mode, 1 | 2))
            })
            .count();
        for (i, (title, k, col, value)) in [
            (
                "Cooling",
                1,
                BLUE,
                if !s.automatic_cooling {
                    "Device defaults".into()
                } else {
                    quantity(outputs, "output")
                },
            ),
            (
                "Lighting",
                2,
                Color32::from_rgb(192, 164, 255),
                quantity(count, "device"),
            ),
            (
                "OLED display",
                3,
                MINT,
                if s.display_enabled {
                    format!("{}% brightness", s.screen_brightness)
                } else {
                    "Off".into()
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let pos = summary.min + vec2(26., 23. + i as f32 * 44.);
            if i > 0 {
                p.hline(
                    summary.left() + 16.0..=summary.right() - 16.,
                    pos.y - 22.,
                    (1., LINE),
                );
            }
            icon(p, pos, k, col);
            label(ui, pos + vec2(22., 0.), title, 14., TEXT);
            p.text(
                pos2(summary.right() - 17., pos.y),
                Align2::RIGHT_CENTER,
                value,
                FontId::proportional(14.),
                DIM,
            );
        }
        if self.cfg.disable_l_connect_on_startup || s.motherboard_headers {
            ui.add_space(14.);
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(255, 189, 71, 16))
                .corner_radius(12)
                .inner_margin(14)
                .show(ui, |ui| {
                    ui.set_width(386.);
                    ui.spacing_mut().item_spacing.y = 5.;
                    if self.cfg.disable_l_connect_on_startup {
                        ui.colored_label(GOLD, "Silah will disable L-Connect services.");
                    }
                    if s.motherboard_headers {
                        ui.colored_label(
                            GOLD,
                            "Silah will enable motherboard fan control with PawnIO.",
                        );
                    }
                });
        }
    }
    fn confirm_content(&self, ui: &mut Ui) -> (bool, bool) {
        let mut apply = false;
        ui.set_width(414.);
        ui.spacing_mut().item_spacing.y = 0.;
        let header = row(ui, 42.);
        let logo = Rect::from_center_size(header.left_center() + vec2(18., 0.), Vec2::splat(36.));
        crate::hardware::glow(
            ui.painter(),
            logo.center(),
            Vec2::splat(39.),
            BLUE.gamma_multiply(0.17),
        );
        if let Some(image) = &self.logo {
            ui.painter().image(
                image.id(),
                logo,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        label(
            ui,
            header.left_center() + vec2(49., 0.),
            "Take hardware control?",
            23.,
            TEXT,
        );
        let close = Rect::from_center_size(header.right_center() - vec2(15., 0.), Vec2::splat(32.));
        let x = hit(ui, close, "dismiss-control", "Close", false);
        let hot = hover(ui, &x);
        ui.painter()
            .rect_filled(close, 10, FIELD.gamma_multiply(hot));
        icon(
            ui.painter(),
            close.center(),
            10,
            DIM.lerp_to_gamma(TEXT, hot),
        );
        let mut cancel = x.on_hover_text("Close  ·  Esc").clicked();
        ui.add_space(14.);
        ui.label(
            RichText::new(
                "Silah will save these settings and apply them now and each time you open Silah.",
            )
            .size(15.)
            .color(DIM),
        );
        ui.add_space(20.);
        self.summary(ui);
        ui.add_space(24.);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let primary = ui.add(
                Button::new(RichText::new("Take control").font(bold(15.)).color(BG))
                    .min_size(vec2(148., 43.))
                    .corner_radius(12)
                    .fill(BLUE)
                    .stroke(Stroke::NONE),
            );
            let hot = hover(ui, &primary);
            if hot > 0. {
                ui.painter().rect_stroke(
                    primary.rect.expand(2.),
                    14,
                    (1., TEXT.gamma_multiply(hot)),
                    StrokeKind::Inside,
                );
            }
            apply = primary.clicked();
            cancel |= button(ui, "Cancel").clicked();
        });

        (apply, cancel)
    }
    pub(super) fn confirm_control(&mut self, ctx: &Context) {
        if let Some(apply) = Self::confirmation(ctx, Id::unique("take-control"), |ui| {
            self.confirm_content(ui)
        }) {
            self.confirm = false;
            if apply && self.commit(ctx, &self.cfg.clone(), Commit::Activate) {
                self.status.flash("Hardware control enabled");
            }
        }
    }

    pub(super) fn confirm_firmware(&mut self, ctx: &Context) -> bool {
        use crate::oled::firmware::{TARGET, View};
        let View::Ready(current) = self.firmware else {
            self.firmware_warning = false;
            return false;
        };
        let decision = Self::confirmation(ctx, Id::unique("firmware-warning"), |ui| {
            ui.set_width(428.);
            ui.spacing_mut().item_spacing.y = 0.;
            let red = Color32::from_rgb(255, 124, 125);
            ui.label(
                RichText::new("OLED firmware warning")
                    .font(bold(22.))
                    .color(red),
            );
            ui.add_space(7.);
            sub(
                ui,
                format!("HydroShift II OLED Curved   ·   {current}  →  {TARGET}"),
            );
            ui.add_space(19.);
            ui.label(RichText::new("This update is highly experimental. It could damage or permanently disable your OLED screen.").font(bold(16.)).color(TEXT));
            ui.add_space(12.);
            ui.label(RichText::new("Continue only if you understand and accept the risk. Keep power and USB connected until the update finishes.").size(15.).color(DIM));
            ui.add_space(24.);
            let mut accept = false;
            let mut cancel = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let backing = ui.painter().add(Shape::Noop);
                let install = ui
                    .add(
                        Button::new(
                            RichText::new("Install anyway")
                                .font(bold(15.))
                                .color(Color32::WHITE),
                        )
                        .min_size(vec2(156., 43.))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                let hot = hover(ui, &install);
                let down = motion(
                    ui,
                    install.id.with("press"),
                    install.is_pointer_button_down_on(),
                );
                let fill = Color32::from_rgb(182, 40, 56)
                    .lerp_to_gamma(Color32::from_rgb(206, 50, 63), hot)
                    .lerp_to_gamma(Color32::from_rgb(145, 26, 44), down);
                ui.painter().set(
                    backing,
                    epaint::RectShape::new(
                        install.rect,
                        12,
                        fill,
                        (1., red.lerp_to_gamma(TEXT, hot)),
                        StrokeKind::Inside,
                    ),
                );
                accept = install.clicked();
                cancel = button(ui, "Cancel").clicked();
            });
            (accept, cancel)
        });
        self.firmware_warning = decision.is_none();
        decision == Some(true)
    }

    fn confirmation(
        ctx: &Context,
        id: Id,
        content: impl FnOnce(&mut Ui) -> (bool, bool),
    ) -> Option<bool> {
        let mut cancel = false;
        let mut apply = false;
        let modal = Modal::new(id)
            .backdrop_color(Color32::TRANSPARENT)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                // Modal's default rectangular scrim would fill the transparent corners.
                let r = ctx.content_rect();
                ui.painter().with_clip_rect(r).rect_filled(
                    r,
                    shell::corner_radius(ctx),
                    Color32::from_black_alpha(166),
                );
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 27, 36, 251))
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
                        (apply, cancel) = content(ui);
                    });
            });
        if modal.should_close() || cancel {
            Some(false)
        } else if apply {
            Some(true)
        } else {
            None
        }
    }
}
