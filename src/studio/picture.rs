use super::*;

const BLEND_HELP: &str = "Blend curve softens the seam between two backgrounds. Use exactly two image or video layers. Set one to Front and the other to Curve. Text and sensor readings stay sharp.";

fn blend_info(ui: &mut Ui) {
    let (rect, info) = ui.allocate_exact_size(Vec2::splat(23.), Sense::click());
    info.widget_info(|| WidgetInfo::labeled(Role::Button, true, "About Blend curve"));
    let hot = hover(ui, &info);
    let c = rect.center();
    let tint = DIM.lerp_to_gamma(BLUE, hot);
    let p = ui.painter();
    p.circle(c, 7.5, BLUE.gamma_multiply(0.13 * hot), (1.3, tint));
    p.circle_filled(c - vec2(0., 3.1), 1., tint);
    p.vline(c.x, c.y - 0.6..=c.y + 3.9, (1.6, tint));
    let info = info.on_hover_cursor(CursorIcon::Help);
    if info.hovered() || info.has_focus() || info.clicked() {
        Tooltip::for_widget(&info).width(250.).show(|ui| {
            ui.label(BLEND_HELP);
        });
    }
}

fn action(ui: &mut Ui, name: &str, glyph: usize, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    highlight(ui, &response, active, 8);
    let on = motion(ui, response.id.with("on"), active);
    let color = DIM.lerp_to_gamma(BLUE, on.max(hover(ui, &response)));
    icon(ui.painter(), rect.center(), glyph, color);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(name)
}

pub(super) fn controls(
    ui: &mut Ui,
    brightness: &mut u8,
    picture: &mut Picture,
    split_background: bool,
) {
    slider_with_action(ui, "Brightness", brightness, 0..=100, 1., "%", |ui| {
        let changed = *picture != Picture::default();
        let button = action(ui, "Picture adjustments", 24, changed);
        Popup::from_toggle_button_response(&button)
            .align(RectAlign::BOTTOM_END)
            .gap(6.)
            .width(294.)
            .frame(menu_frame().inner_margin(14))
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(264.);
                ui.spacing_mut().item_spacing.y = 5.;
                ui.horizontal(|ui| {
                    ui.set_min_height(28.);
                    ui.heading("Picture adjustments");
                    if changed {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action(ui, "Reset picture adjustments", 11, false).clicked() {
                                *picture = Picture::default();
                            }
                        });
                    }
                });
                ui.separator();
                for (name, value) in [
                    ("Vibrance", &mut picture.vibrance),
                    ("Saturation", &mut picture.saturation),
                    ("Contrast", &mut picture.contrast),
                ] {
                    slider(ui, name, value, -100..=100, 1., "%");
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(split_background, |ui| {
                        control(ui, &mut picture.blend, "Blend curve");
                    });
                    ui.spacing_mut().item_spacing.x = 3.;
                    blend_info(ui);
                });
            });
    });
}

#[test]
fn picture_popup_blend_and_reset_fit_compact_layouts() {
    for scale in [1., 1.25, 2.] {
        let ctx = Context::default();
        theme(&ctx);
        ctx.set_pixels_per_point(scale);
        ctx.all_styles_mut(|s| s.animation_time = 0.);
        // Apply the pending zoom before supplying screen dimensions in points.
        ctx.run_ui(RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(924., 600.));
        let header = Rect::from_min_size(pos2(450., 80.), vec2(200., 68.));
        let mut picture = Picture::default();
        let mut frame = |click: Option<Pos2>, split_background: bool| {
            let mut events = vec![];
            if let Some(pos) = click {
                events.push(Event::PointerMoved(pos));
                for pressed in [true, false] {
                    events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        let mut light = split(ui, header, "brightness");
                        light.spacing_mut().interact_size.y = 20.;
                        controls(&mut light, &mut 77, &mut picture, split_background);
                    });
                },
            );
            out.textures_delta.clear();
            let mut labels = BTreeMap::new();
            for s in out.shapes {
                if let Shape::Text(t) = s.shape {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        screen.intersect(s.clip_rect).expand(1.).contains_rect(rect),
                        "{} {rect:?} clip {:?} scale {scale}",
                        t.galley.text(),
                        s.clip_rect
                    );
                    labels.insert(t.galley.text().to_owned(), rect);
                }
            }
            (picture, labels)
        };
        frame(None, true);
        frame(Some(header.right_top() + vec2(-14., 14.)), true);
        frame(None, true);
        let (_, labels) = frame(None, true);
        for name in ["Vibrance", "Saturation", "Contrast", "Blend curve"] {
            assert!(labels.contains_key(name), "{labels:?}");
        }
        let toggle = labels["Blend curve"].left_center() - vec2(31., 0.);
        assert!(frame(Some(toggle), true).0.blend);
        let (_, labels) = frame(None, true);
        let reset = labels["Picture adjustments"].left_center() + vec2(250., 0.);
        assert_eq!(frame(Some(reset), true).0, Picture::default());
        frame(None, false);
        assert!(!frame(Some(toggle), false).0.blend);
        let info = labels["Blend curve"].right_center() + vec2(17., 0.);
        frame(Some(info), false);
        let (picture, labels) = frame(None, false);
        assert!(labels.contains_key(BLEND_HELP), "{labels:?}");
        assert!(!picture.blend);
    }
}
