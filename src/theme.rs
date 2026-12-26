pub use crate::glass::pane;
mod picker;
use eframe::egui::*;
pub use picker::color;
pub const BG: Color32 = Color32::from_rgb(4, 9, 14);
pub const SIDE: Color32 = Color32::from_rgb(13, 21, 30);
pub const CARD: Color32 = Color32::from_rgb(18, 28, 38);
pub const FIELD: Color32 = Color32::from_rgb(26, 40, 50);
pub const LINE: Color32 = Color32::from_rgba_premultiplied(33, 33, 33, 33);
pub const TEXT: Color32 = Color32::from_rgb(239, 248, 253);
pub const DIM: Color32 = Color32::from_rgb(164, 186, 200);
pub const BLUE: Color32 = Color32::from_rgb(101, 221, 255);
pub const MINT: Color32 = Color32::from_rgb(78, 239, 197);
pub const GOLD: Color32 = Color32::from_rgb(255, 203, 124);
pub const SELECT: Color32 = Color32::from_rgb(26, 63, 81);
pub fn theme(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("system".into(), FontData::from_owned(bytes).into());
    }
    for (name, key, bytes) in [
        (
            "DM Sans",
            FontFamily::Proportional,
            include_bytes!("../assets/sans.ttf").as_slice(),
        ),
        (
            "DM Sans Strong",
            FontFamily::Name("semibold".into()),
            include_bytes!("../assets/strong.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        let mut list = vec![name.into()];
        // Local fallback covers file names outside the embedded Latin subset.
        if fonts.font_data.contains_key("system") {
            list.push("system".into());
        }
        fonts.families.insert(key, list);
    }
    fonts.families.insert(
        FontFamily::Monospace,
        fonts.families[&FontFamily::Proportional].clone(),
    );
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.animation_time = if crate::platform::motion() { 0.14 } else { 0. };
        s.spacing.item_spacing = vec2(9., 9.);
        s.spacing.interact_size.y = 30.;
        s.spacing.button_padding = vec2(13., 5.);
        s.spacing.slider_width = 140.;
        s.spacing.combo_width = 154.;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
        s.text_styles.insert(TextStyle::Heading, bold(18.));
        let v = &mut s.visuals;
        *v = Visuals::dark();
        v.override_text_color = Some(TEXT);
        v.window_fill = CARD;
        v.panel_fill = BG;
        v.selection.bg_fill = SELECT;
        v.selection.stroke = Stroke::new(1., BLUE);
        v.hyperlink_color = BLUE;
        v.extreme_bg_color = BG;
        v.faint_bg_color = SIDE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
        for (w, b, c) in [
            (&mut v.widgets.inactive, FIELD, LINE),
            (&mut v.widgets.hovered, SELECT, BLUE),
            (&mut v.widgets.active, SELECT, BLUE),
            (&mut v.widgets.open, SELECT, BLUE),
        ] {
            w.corner_radius = 7.into();
            w.weak_bg_fill = b;
            w.bg_fill = b;
            w.bg_stroke = Stroke::new(1., c);
            w.fg_stroke = Stroke::new(1.5, TEXT);
            w.expansion = 0.;
        }
    });
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn label(ui: &Ui, p: Pos2, text: impl ToString, size: f32, c: Color32) {
    ui.painter()
        .text(p, Align2::LEFT_CENTER, text, bold(size), c);
}
pub fn sub(ui: &mut Ui, t: impl Into<String>) {
    ui.label(RichText::new(t).color(DIM).size(13.));
}
pub fn motion(ui: &Ui, id: Id, target: bool) -> f32 {
    let time = ui.style().animation_time;
    if time == 0. {
        return f32::from(target);
    }
    let t = ui.ctx().animate_bool_with_time(id, target, time);
    t * t * (3. - 2. * t)
}
fn action(ui: &mut Ui, name: &str, prominent: bool, enabled: bool) -> Response {
    let backing = ui.painter().add(Shape::Noop);
    let text = if prominent {
        RichText::new(name).color(BLUE).font(bold(14.))
    } else {
        RichText::new(name).color(TEXT)
    };
    let mut widget = Button::new(text)
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE);
    if prominent {
        widget = widget.min_size(vec2(104., 35.));
    }
    let res = ui.add_enabled(enabled, widget);
    action_surface(ui, &res, name, prominent, backing);
    if res.enabled() {
        res.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        res
    }
}
fn action_surface(
    ui: &Ui,
    res: &Response,
    name: &str,
    prominent: bool,
    backing: layers::ShapeIdx,
) -> f32 {
    let id = res.id.with(name);
    let on = motion(ui, id.with("enabled"), res.enabled());
    let hot = motion(ui, id.with("hover"), res.hovered() || res.has_focus()) * on;
    let down = motion(ui, id.with("press"), res.is_pointer_button_down_on()) * on;
    let (base, line) = if prominent {
        (Color32::from_rgb(12, 44, 55), BLUE.gamma_multiply(0.6))
    } else {
        (FIELD, LINE)
    };
    let fill = SIDE
        .lerp_to_gamma(base, on)
        .lerp_to_gamma(SELECT, hot)
        .lerp_to_gamma(Color32::from_rgb(23, 88, 115), down);
    let edge = LINE
        .lerp_to_gamma(line, on)
        .lerp_to_gamma(BLUE, hot)
        .lerp_to_gamma(TEXT, down);
    ui.painter().set(
        backing,
        epaint::RectShape::new(
            res.rect,
            if prominent { 10 } else { 7 },
            fill,
            (1., edge),
            StrokeKind::Inside,
        ),
    );
    on
}
pub fn button(ui: &mut Ui, name: &str) -> Response {
    action(ui, name, false, true)
}
pub fn enabled_button(ui: &mut Ui, name: &str, enabled: bool) -> Response {
    action(ui, name, false, enabled)
}
pub fn primary(ui: &mut Ui, name: &str) -> Response {
    action(ui, name, true, true)
}
pub fn send_button(ui: &mut Ui, sending: bool) -> Response {
    const NAME: &str = "Send to display";
    // Keep the footer and the canvas hint in place throughout the transfer.
    let backing = ui.painter().add(Shape::Noop);
    let label = ui.painter().layout_no_wrap(NAME.into(), bold(14.), BLUE);
    let width = label.size().x + 2. * ui.spacing().button_padding.x;
    let response = ui.add_enabled(
        !sending,
        Button::new("")
            .min_size(vec2(width.max(104.), 35.))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE),
    );
    action_surface(ui, &response, NAME, true, backing);
    let center = response.rect.center();
    if !sending {
        response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), NAME));
        ui.painter()
            .galley(center - label.size() * 0.5, label, BLUE);
        return response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Save settings and send this composition to the OLED");
    }
    response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, false, "Saving"));
    progress_label(ui, center, "Saving", BLUE);
    response
}
pub fn progress_label(ui: &Ui, center: Pos2, label: &str, color: Color32) {
    let text = ui.painter().layout_no_wrap(label.into(), bold(14.), color);
    let start = center - vec2((text.size().x + 26.) * 0.5, text.size().y * 0.5);
    let spinner = pos2(start.x + text.size().x + 17., center.y);
    ui.painter().galley(start, text, color);
    Spinner::new()
        .color(BLUE)
        .paint_at(ui, Rect::from_center_size(spinner, Vec2::splat(18.)));
}
pub fn apply_button(ui: &mut Ui, enabled: bool) -> Response {
    labeled_action(ui, enabled, "Apply", |p, at, color| {
        p.add(Shape::line(
            vec![at + vec2(-7., 0.), at + vec2(-2., 5.), at + vec2(7., -5.)],
            Stroke::new(2., color),
        ));
    })
}
pub fn save_button(ui: &mut Ui, enabled: bool) -> Response {
    labeled_action(ui, enabled, "Save profile", |p, at, color| {
        icon(p, at, 22, color)
    })
}
pub fn preset_save_button(ui: &mut Ui, enabled: bool) -> Response {
    let backing = ui.painter().add(Shape::Noop);
    let res = ui.add_enabled(
        enabled,
        Button::new("")
            .min_size(vec2(38., 34.))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE),
    );
    res.widget_info(|| WidgetInfo::labeled(Role::Button, res.enabled(), "Save preset"));
    let on = action_surface(ui, &res, "Save preset", true, backing);
    icon(
        ui.painter(),
        res.rect.center(),
        22,
        DIM.gamma_multiply(0.68).lerp_to_gamma(BLUE, on),
    );
    if res.enabled() {
        res.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        res
    }
}
fn labeled_action(
    ui: &mut Ui,
    enabled: bool,
    name: &str,
    glyph: impl FnOnce(&Painter, Pos2, Color32),
) -> Response {
    let backing = ui.painter().add(Shape::Noop);
    let label = ui.painter().layout_no_wrap(name.into(), bold(14.), TEXT);
    let res = ui.add_enabled(
        enabled,
        Button::new("")
            .min_size(vec2((label.size().x + 56.).max(104.), 35.))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE),
    );
    res.widget_info(|| WidgetInfo::labeled(Role::Button, res.enabled(), name));
    let on = action_surface(ui, &res, name, true, backing);
    let color = DIM.gamma_multiply(0.68).lerp_to_gamma(BLUE, on);
    let center = res.rect.center();
    let left = center.x - (label.size().x + 24.) * 0.5;
    glyph(ui.painter(), pos2(left + 8., center.y), color);
    ui.painter().galley_with_override_text_color(
        pos2(left + 24., center.y - label.size().y * 0.5),
        label,
        color,
    );
    res.on_hover_cursor(if enabled {
        CursorIcon::PointingHand
    } else {
        CursorIcon::Default
    })
}
// Glass panels share the same backdrop. The inset is also the clip for overflow.
pub fn panel(ui: &mut Ui, r: Rect, pad: f32, id: &str) -> Ui {
    pane(ui, r, 18., 0.69);
    split(ui, r.shrink(pad), id)
}
pub fn text(p: &Painter, pt: Pos2, t: impl ToString, size: f32, color: Color32) {
    p.text(
        pt,
        Align2::LEFT_CENTER,
        t,
        FontId::proportional(size),
        color,
    );
}
pub fn section(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(bold(14.)).color(TEXT));
}
pub fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}
pub fn hit(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    selected: bool,
) -> Response {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, name));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn highlight(ui: &Ui, resp: &Response, selected: bool, radius: u8) {
    highlight_at(ui, resp.rect, resp, selected, radius);
}
pub fn highlight_at(ui: &Ui, r: Rect, resp: &Response, selected: bool, radius: u8) {
    let p = ui.painter();
    let id = resp.id;
    let a = hover(ui, resp);
    let sel = motion(ui, id.with("sel"), selected);
    let press = motion(ui, id.with("press"), resp.is_pointer_button_down_on());
    p.rect_filled(
        r,
        radius,
        Color32::from_white_alpha((5. + a * 13. + press * 14.) as u8),
    );
    p.rect_filled(
        r,
        radius,
        Color32::from_rgba_unmultiplied(56, 192, 244, (46. * sel) as u8),
    );
    p.rect_stroke(
        r,
        radius,
        (
            1.,
            if resp.has_focus() {
                BLUE
            } else {
                Color32::from_rgba_unmultiplied(145, 231, 255, (12. + 75. * sel + 19. * a) as u8)
            },
        ),
        StrokeKind::Inside,
    );
}
pub fn hover(ui: &Ui, resp: &Response) -> f32 {
    motion(
        ui,
        resp.id.with("hot"),
        resp.enabled() && (resp.hovered() || resp.has_focus()),
    )
}
pub fn switch(ui: &mut Ui, value: &mut bool, name: &str) -> Response {
    let (bounds, mut resp) = ui.allocate_exact_size(vec2(48., 31.), Sense::click());
    let r = bounds.shrink(4.);
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed()
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *value, name));
    let t = motion(ui, resp.id.with("on"), *value);
    let hot = hover(ui, &resp);
    let pressed = motion(ui, resp.id.with("press"), resp.is_pointer_button_down_on());
    let p = ui.painter();
    let track = Color32::from_rgb(48, 65, 78)
        .lerp_to_gamma(BLUE, t)
        .lerp_to_gamma(TEXT, hot * 0.18)
        .lerp_to_gamma(SELECT, pressed * 0.26);
    p.rect_filled(r, 12, track);
    if hot > 0. {
        p.rect_stroke(
            bounds.shrink(1.),
            15,
            (1., BLUE.gamma_multiply(hot)),
            StrokeKind::Inside,
        );
    }
    p.circle_filled(
        r.left_center() + vec2(11.5 + 17. * t, 0.),
        8. + hot * 0.75 - pressed,
        TEXT.lerp_to_gamma(BG, t),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
#[test]
fn switch_rings_clear_every_edge_when_hovered_or_focused() {
    for scale in [1., 1.25, 2.] {
        for on in [false, true] {
            let ctx = Context::default();
            theme(&ctx);
            ctx.set_pixels_per_point(scale);
            let rect = Rect::from_min_size(pos2(32., 30.), vec2(48., 31.));
            let mut value = on;
            for pass in 0..3 {
                let events = if pass < 2 {
                    vec![Event::PointerMoved(rect.center())]
                } else {
                    vec![Event::PointerGone]
                };
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 250.))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        let mut parent = split(ui, rect, "switch-test");
                        let hit = switch(&mut parent, &mut value, "Test switch");
                        if pass == 1 {
                            assert!(hit.hovered());
                            hit.request_focus();
                        }
                        if pass == 2 {
                            assert!(hit.has_focus());
                        }
                    });
                });
                out.textures_delta.clear();
                if pass == 0 {
                    continue;
                }
                let (ring, clip) = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Rect(a) if a.stroke.width > 0. && a.stroke.color.a() > 0 => {
                            Some((a, s.clip_rect))
                        }
                        _ => None,
                    })
                    .expect("Missing focus ring");
                assert_eq!(ring.stroke_kind, StrokeKind::Inside);
                assert!(clip.shrink(0.5).contains_rect(ring.rect));
            }
        }
    }
}
pub fn control(ui: &mut Ui, value: &mut bool, name: &str) -> Response {
    ui.horizontal(|ui| {
        let r = switch(ui, value, name);
        section(ui, name);
        r
    })
    .inner
}
// Numeric fields are for fine adjustments. Keep arrow keys at a full step
// even when the mouse needs 20 logical pixels to cover that same step.
pub fn fine_number<'a, T: emath::Numeric>(ui: &Ui, value: &'a mut T, step: f64) -> DragValue<'a> {
    let editing = ui.memory(|m| m.has_focus(ui.next_auto_id()));
    DragValue::new(value)
        .speed(if editing { step } else { step / 20. })
        .update_while_editing(false)
}

pub fn number_pair<T: emath::Numeric>(
    ui: &mut Ui,
    fields: [(&str, &mut T, std::ops::RangeInclusive<T>); 2],
) {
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
        let mut input = fine_number(&cell, value, 1.);
        if T::INTEGRAL {
            input = input.custom_parser(|s| s.trim().parse::<u32>().ok().map(f64::from));
        }
        let response = cell.add(
            input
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
            "H" => "Height",
            "hr" | "Hours" => "Hours (0–24)",
            "min" | "Minutes" => "Minutes (0–60)",
            _ => name,
        };
        response
            .accessible_name(description)
            .on_hover_text(format!("{description} · Drag to adjust or click to type"));
    }
}

pub fn slider<T: emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    step: f64,
    unit: &str,
) {
    slider_with_action(ui, label, value, range, step, unit, |_| {});
}
pub fn slider_with_action<T: emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    step: f64,
    unit: &str,
    action: impl FnOnce(&mut Ui),
) {
    let lo = range.start().to_f64();
    let hi = range.end().to_f64();
    ui.horizontal(|ui| {
        section(ui, label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            action(ui);
            ui.spacing_mut().interact_size.y = 22.;
            ui.add(
                fine_number(ui, value, step)
                    .range(range)
                    .max_decimals(if step >= 1. { 0 } else { 2 })
                    .suffix(unit),
            )
            .accessible_name(label)
            .on_hover_text("Drag for fine adjustments or click to enter a value");
        });
    });
    let (id, r) = ui.allocate_space(vec2(ui.available_width(), 28.));
    let p = ui.painter();
    // Keep the entire halo inside the control, including at both limits.
    let track = r.shrink2(vec2(20_f32.min(r.width() * 0.4), 0.));
    let center = |value: f64| {
        let t = ((value - lo) / (hi - lo)).clamp(0., 1.) as f32;
        track.left_center() + vec2(t * track.width(), 0.)
    };
    let mut v = value.to_f64();
    let thumb = center(v);
    let mut resp = ui.interact(
        Rect::from_center_size(thumb, vec2(28., 23.)),
        id,
        Sense::click_and_drag(),
    );
    // Hover follows the visible pill. Allow a few extra points to grab its edge.
    let grab = id.with("grab");
    let size_id = id.with("thumb-size");
    let size = ui
        .data(|d| d.get_temp::<Vec2>(size_id))
        .unwrap_or(vec2(18., 12.));
    let contains = |pos: Pos2, padding: f32| {
        let d = (pos - thumb).abs();
        vec2((d.x - (size.x - size.y) * 0.5).max(0.), d.y).length_sq()
            <= (size.y * 0.5 + padding).powi(2)
    };
    let over =
        resp.hovered() && ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| contains(pos, 0.)));
    if resp.hovered() {
        crate::shell::pointer::track();
    }
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.data_mut(|d| d.remove::<f32>(grab));
        if resp.is_pointer_button_down_on()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
            && contains(pos, 3.)
        {
            ui.data_mut(|d| d.insert_temp(grab, pos.x - thumb.x));
        }
    }
    let offset = ui.data(|d| d.get_temp::<f32>(grab));
    let held = resp.is_pointer_button_down_on() && offset.is_some();
    if let Some(dx) = offset
        && (held || resp.drag_stopped())
        && let Some(at) = resp.interact_pointer_pos()
    {
        let t = remap_clamp(at.x - dx, track.x_range(), 0.0..=1.0);
        v = if t >= 1. {
            hi
        } else {
            lo + ((hi - lo) * f64::from(t) / step).round() * step
        };
    }
    if resp.has_focus() {
        for (k, x) in [
            (Key::ArrowLeft, -step),
            (Key::ArrowRight, step),
            (Key::Home, lo - v),
            (Key::End, hi - v),
        ] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, k)) {
                v += x;
            }
        }
    }
    if v != value.to_f64() {
        *value = T::from_f64(v.clamp(lo, hi));
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::slider(ui.is_enabled(), value.to_f64(), label));
    let at = center(value.to_f64());
    p.line_segment(
        [track.left_center(), track.right_center()],
        (4., Color32::from_white_alpha(52)),
    );
    p.line_segment([track.left_center(), at], (4., BLUE));
    let hot = motion(ui, resp.id.with("drag"), resp.enabled() && (over || held));
    let press = motion(ui, resp.id.with("press"), held);
    let focus = motion(ui, resp.id.with("focus"), resp.has_focus());
    crate::hardware::glow(
        p,
        at,
        vec2(16. + 3. * hot, 10. + 3. * hot),
        BLUE.gamma_multiply(0.38 + 0.45 * hot),
    );
    // A three-point transition snapped to whole pixels has only a few
    // poses. Preserve fractional edges through tessellation on every refresh.
    let size = vec2(18., 12.) + vec2(4., 3.) * hot - vec2(2., 1.5) * press;
    ui.data_mut(|d| d.insert_temp(size_id, size));
    let tint = TEXT
        .lerp_to_gamma(Color32::from_rgb(162, 239, 255), hot)
        .lerp_to_gamma(BLUE, press);
    p.add(
        epaint::RectShape::filled(Rect::from_center_size(at, size), 8, tint)
            .with_round_to_pixels(false),
    );
    if focus > 0. {
        p.rect_stroke(r, 12, (1., BLUE.gamma_multiply(focus)), StrokeKind::Inside);
    }
    if over || held {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
}
#[test]
fn saving_replaces_send_in_place_and_prevents_repeat_clicks() {
    for scale in [1., 1.25, 2.] {
        let ctx = Context::default();
        theme(&ctx);
        ctx.set_pixels_per_point(scale);
        ctx.run_ui(RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let render = |sending: bool, time: f64, click: Option<Pos2>| {
            let mut raw = RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(330., 49.))),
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
            let mut rect = Rect::NOTHING;
            let mut clicked = false;
            let mut out = ctx.run_ui(raw, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = send_button(ui, sending);
                    rect = r.rect;
                    clicked = r.clicked();
                });
            });
            out.textures_delta.clear();
            let mut arc = None;
            let mut labels = vec![];
            for s in &out.shapes {
                match &s.shape {
                    Shape::Text(t) if !t.galley.text().is_empty() => labels.push(t.galley.text()),
                    Shape::Path(p) => {
                        assert!(p.points.iter().all(|pt| rect.shrink(1.).contains(*pt)));
                        arc = Some(p.points[0]);
                    }
                    _ => {}
                }
            }
            assert_eq!(labels, [if sending { "Saving" } else { "Send to display" }]);
            assert_eq!(arc.is_some(), sending);
            (rect, clicked, arc)
        };
        let (idle, _, _) = render(false, 0., None);
        assert!(render(false, 0.1, Some(idle.center())).1);
        let (busy, _, first) = render(true, 0.2, None);
        let (_, clicked, second) = render(true, 0.3, Some(idle.center()));
        assert!(!clicked);
        assert_ne!(first, second);
        assert_eq!(idle, busy);
        assert_eq!(render(false, 0.4, None).0, idle);
    }
}
#[test]
fn apply_checkmark_keeps_its_space_and_ignores_disabled_clicks() {
    for dpi in [1., 1.25, 2.] {
        let ctx = Context::default();
        theme(&ctx);
        let mut bounds = Rect::NOTHING;
        let mut clicks = 0;
        for enabled in [false, true, false] {
            for pressed in [None, Some(true), Some(false)] {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(112., 60.))),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(dpi);
                if let Some(pressed) = pressed {
                    let pos = bounds.center();
                    input.events.push(Event::PointerMoved(pos));
                    input.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut out = ctx.run_ui(input, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let res = apply_button(ui, enabled);
                            assert_eq!(res.enabled(), enabled);
                            assert!(ui.clip_rect().contains_rect(res.rect));
                            if bounds != Rect::NOTHING {
                                assert_eq!(bounds, res.rect);
                            }
                            bounds = res.rect;
                            assert_eq!(res.clicked(), enabled && pressed == Some(false));
                            clicks += usize::from(res.clicked());
                        });
                    });
                });
                out.textures_delta.clear();
            }
        }
        assert_eq!(clicks, 1);
    }
}
#[test]
fn slider_thumb_moves_on_subpixel_frames_during_hover_and_release() {
    for dpi in [1., 1.25, 2.] {
        let ctx = Context::default();
        theme(&ctx);
        ctx.all_styles_mut(|s| s.animation_time = 0.14);
        let mut value = 100u8;
        let mut render = |frame: u32, pos: Pos2| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 160.))),
                time: Some(frame as f64 / 240.),
                events: vec![Event::PointerMoved(pos)],
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    slider(ui, "Brightness", &mut value, 0..=100, 1., "%");
                });
            });
            out.textures_delta.clear();
            let thumb = out
                .shapes
                .into_iter()
                .find(|s| {
                    matches!(&s.shape,
                        Shape::Rect(r) if r.round_to_pixels==Some(false) && r.rect.width()<=22.1
                    )
                })
                .unwrap();
            let prim = ctx.tessellate(vec![thumb], out.pixels_per_point);
            let epaint::Primitive::Mesh(mesh) = &prim[0].primitive else {
                panic!("thumb missing")
            };
            let bounds = mesh.calc_bounds();
            assert!(prim[0].clip_rect.contains_rect(bounds));
            bounds
        };
        let outside = pos2(10., 150.);
        let rest = render(0, outside);
        let track = pos2(160., rest.center().y);
        let mut width = rest.width();
        for i in 1..=70 {
            let at = if i <= 35 { rest.center() } else { track };
            let next = render(i, at).width();
            if i <= 33 {
                assert!(next > width, "stalled on entry frame {i} at {dpi}x");
            }
            if (36..=68).contains(&i) {
                assert!(next < width, "stalled on exit frame {i} at {dpi}x");
            }
            width = next;
        }
        assert_eq!(rest.width(), width);
        for dx in [-12., 12.] {
            assert_eq!(render(72, rest.center() + vec2(dx, 0.)).width(), width);
        }
    }
}

#[test]
fn slider_halo_is_inside_parent_clip_at_both_limits() {
    for scale in [1., 1.25, 2.] {
        let ctx = Context::default();
        theme(&ctx);
        ctx.set_pixels_per_point(scale);
        let mut value = 50u8;
        let rect = Rect::from_min_size(pos2(30., 30.), vec2(180., 80.));
        let mut render = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 250.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let mut parent = split(ui, rect, "slider-test");
                    slider(&mut parent, "Brightness", &mut value, 0..=100, 1., "%");
                });
            });
            out.textures_delta.clear();
            let (halo, clip) = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Mesh(m) if m.vertices.len() == 50 => Some((m, s.clip_rect)),
                    _ => None,
                })
                .expect("Missing gradient");
            for v in &halo.vertices {
                assert!(clip.shrink(0.5).contains(v.pos));
            }
            (value, halo.vertices[0].pos.y)
        };
        let (_, y) = render(vec![]);
        let left = pos2(rect.left() + 1., y);
        let right = pos2(rect.right() - 1., y);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let middle = pos2(rect.center().x, y);
        // Both sides of the handle, including egui's proximity margin, are inert.
        for x in [-13., 13.] {
            let side = middle + vec2(x, 0.);
            render(vec![Event::PointerMoved(side), button(side, true)]);
            assert_eq!(render(vec![Event::PointerMoved(right)]).0, 50);
            render(vec![button(right, false)]);
        }
        render(vec![Event::PointerMoved(left), button(left, true)]);
        assert_eq!(render(vec![Event::PointerMoved(right)]).0, 50);
        render(vec![button(right, false)]);
        // Grab just outside the resting pill, preserving the pointer offset.
        let grip = middle + vec2(11., 0.);
        assert_eq!(
            render(vec![Event::PointerMoved(grip), button(grip, true)]).0,
            50
        );
        assert_eq!(
            render(vec![Event::PointerMoved(grip + vec2(14., 0.))]).0,
            60
        );
        assert_eq!(render(vec![Event::PointerMoved(left + vec2(1., 0.))]).0, 0);
        assert_eq!(render(vec![Event::PointerMoved(right)]).0, 100);
        assert_eq!(render(vec![button(right, false)]).0, 100);
        render(vec![Event::PointerMoved(middle), button(middle, true)]);
        assert_eq!(render(vec![button(middle, false)]).0, 100);
    }
}
pub fn split(ui: &mut Ui, r: Rect, salt: impl std::hash::Hash + std::fmt::Debug) -> Ui {
    let mut c = ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .id_salt(salt)
            .layout(Layout::top_down(Align::Min)),
    );
    c.set_clip_rect(r.intersect(ui.clip_rect()));
    c
}
pub fn segments(ui: &mut Ui, index: &mut u8, names: &[&str]) {
    segmented(ui, index, names, &[]);
}
pub fn segmented(ui: &mut Ui, index: &mut u8, names: &[&str], icons: &[usize]) {
    let r = row(ui, 39.);
    ui.painter()
        .rect_filled(r, 11, Color32::from_black_alpha(80));
    let w = (r.width() - 6.) / names.len() as f32;
    for (i, &name) in names.iter().enumerate() {
        let b = Rect::from_min_size(r.min + vec2(3. + i as f32 * w, 3.), vec2(w, 33.))
            .shrink2(vec2(1., 0.));
        let active = *index == i as u8;
        let resp = hit(ui, b, (ui.next_auto_id(), i), name, active);
        highlight(ui, &resp, active, 8);
        let c = if active { BLUE } else { DIM };
        let p = ui.painter();
        let size = if w < 80. {
            12.
        } else if w < 183. && !icons.is_empty() {
            13.
        } else {
            14.
        };
        let galley = p.layout_no_wrap(name.into(), bold(size), c);
        let mut origin = b.center() - galley.size() * 0.5;
        if let Some(k) = icons.get(i)
            && w > galley.size().x + 30.
        {
            origin.x += 11.;
            icon(p, pos2(origin.x - 17., b.center().y), *k, c);
        }
        p.galley(origin, galley, c);
        if resp.clicked() {
            *index = i as u8;
        }
    }
}

pub fn icon(p: &Painter, center: Pos2, k: usize, c: Color32) {
    let v = |x: f32, y: f32| center + vec2(x, y);
    let st = Stroke::new(1.55, c);
    let line = |a, b| {
        p.line_segment([a, b], st);
    };
    let ring = |x, y, r| {
        p.circle_stroke(v(x, y), r, st);
    };
    let rect = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(v(x, y), vec2(w, h)),
            1.7,
            st,
            StrokeKind::Middle,
        );
    };
    match k {
        0 => {
            for x in [-8., 1.5] {
                for y in [-8., 1.5] {
                    rect(x, y, 6.5, 6.5)
                }
            }
        }
        1 => {
            ring(0., 0., 2.);
            for i in 0..4 {
                let d = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_2);
                let a = center + d * 2.;
                p.add(Shape::CubicBezier(
                    epaint::CubicBezierShape::from_points_stroke(
                        [
                            a,
                            a + d * 10. - d.rot90() * 3.,
                            a + d * 6. + d.rot90() * 10.,
                            center + d.rot90() * 2.,
                        ],
                        false,
                        Color32::TRANSPARENT,
                        st,
                    ),
                ));
            }
        }
        2 => {
            ring(0., 0., 4.);
            for i in 0..8 {
                let d = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                line(center + d * 7., center + d * 9.)
            }
        }
        3 => {
            rect(-9., -7., 18., 12.);
            line(v(-4., 8.), v(4., 8.));
            line(v(0., 5.), v(0., 8.))
        }
        4 => {
            let mut teeth = Vec::with_capacity(48);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                for (offset, radius) in [
                    (-0.29, 7.1),
                    (-0.20, 7.6),
                    (-0.15, 9.4),
                    (0.15, 9.4),
                    (0.20, 7.6),
                    (0.29, 7.1),
                ] {
                    teeth.push(center + Vec2::angled(angle + offset) * radius);
                }
            }
            p.add(Shape::closed_line(teeth, st));
            ring(0., 0., 3.1);
        }
        5 => {
            rect(-6., -6., 12., 12.);
            rect(-2., -2., 4., 4.);
            for i in [-3., 0., 3.] {
                for d in [-1., 1.] {
                    line(v(i, 6. * d), v(i, 9. * d));
                    line(v(6. * d, i), v(9. * d, i))
                }
            }
        }
        6 => {
            let a = v(0., -9.);
            for i in [-1., 1.] {
                p.add(Shape::CubicBezier(
                    epaint::CubicBezierShape::from_points_stroke(
                        [a, v(i * 4., -2.), v(i * 12., 6.), v(0., 9.)],
                        false,
                        Color32::TRANSPARENT,
                        st,
                    ),
                ));
            }
        }
        7 => {
            // Expansion bracket, cooler, vents and PCIe contacts.
            line(v(-11., -8.), v(-8., -8.));
            line(v(-8., -8.), v(-8., 8.));
            rect(-8., -6., 18., 11.);
            ring(4., -0.5, 3.);
            p.circle_filled(v(4., -0.5), 0.9, c);
            for x in [-5., -2.] {
                line(v(x, -3.), v(x, 2.));
            }
            p.add(Shape::line(
                vec![v(-4., 5.), v(-4., 8.), v(5., 8.), v(5., 5.)],
                st,
            ));
        }
        8 => line(v(-5., 0.), v(5., 0.)),
        9 => rect(-5., -5., 10., 10.),
        11 | 12 => {
            // Mirror one continuous arc. The arrow sits in its open quadrant.
            let dir = if k == 11 { -1. } else { 1. };
            let arc = |i: i32| {
                let a = (15. + i as f32 * 7.5).to_radians();
                v(dir * 7.5 * a.cos(), 7.5 * a.sin())
            };
            let tip = v(dir * 7.5, -3.);
            let tail = arc(0);
            let wing = tip + vec2(0., -5.);
            let shaft = tip - vec2(dir * 5., 0.);
            let mut path: Vec<_> = (0..=40).map(arc).collect();
            path.push(tip);
            p.add(Shape::line(path, st));
            p.add(Shape::line(vec![wing, tip, shaft], st));
            for end in [tail, wing, shaft] {
                p.circle_filled(end, st.width * 0.5, c);
            }
        }
        13 | 14 => {
            let d = if k == 13 { -1. } else { 1. };
            line(v(0., -7. * d), v(0., 7. * d));
            for s in [-1., 1.] {
                line(v(s * 6., d), v(0., 7. * d));
            }
        }
        15 => {
            for y in [-5., 0., 5.] {
                line(v(-8., y), v(0., y + 4.));
                line(v(0., y + 4.), v(8., y));
            }
            line(v(-8., -5.), v(0., -9.));
            line(v(0., -9.), v(8., -5.));
        }
        16 => {
            let stroke = Stroke::new(2., c);
            p.line_segment([v(0., -6.), v(0., 7.)], stroke);
            p.line_segment([v(-6.5, -6.), v(6.5, -6.)], stroke);
        }
        17 => ring(0., 0., 7.),
        18 => {
            ring(0., 0., 7.5);
            line(v(0., -5.), v(0., 0.));
            line(v(0., 0.), v(3., 2.));
        }
        19 => {
            rect(-8., -7., 16., 14.);
            ring(-3., -2.5, 1.);
            line(v(-6., 5.), v(3., -2.));
            line(v(3., -2.), v(7., 2.));
        }
        20 => {
            rect(-7., -7., 11., 11.);
            rect(-3., -3., 11., 11.);
        }
        21 => {
            // Rounded handle and a single lid over a gently tapered bin.
            p.add(Shape::line(
                vec![
                    v(-3.2, -5.5),
                    v(-2.9, -7.6),
                    v(-2.5, -8.25),
                    v(-1.8, -8.5),
                    v(1.8, -8.5),
                    v(2.5, -8.25),
                    v(2.9, -7.6),
                    v(3.2, -5.5),
                ],
                st,
            ));
            p.add(Shape::line(
                vec![
                    v(-6.2, -5.5),
                    v(-5.4, 6.4),
                    v(-5.1, 7.35),
                    v(-4.4, 8.),
                    v(-3.5, 8.25),
                    v(3.5, 8.25),
                    v(4.4, 8.),
                    v(5.1, 7.35),
                    v(5.4, 6.4),
                    v(6.2, -5.5),
                ],
                st,
            ));
            for (a, b) in [
                (v(-8., -5.5), v(8., -5.5)),
                (v(-2., -2.), v(-1.75, 4.75)),
                (v(2., -2.), v(1.75, 4.75)),
            ] {
                line(a, b);
                for end in [a, b] {
                    p.circle_filled(end, st.width * 0.5, c);
                }
            }
        }
        24 => {
            for (y, x) in [(-6., -3.), (0., 3.), (6., -2.)] {
                line(v(-8., y), v(x - 2., y));
                line(v(x + 2., y), v(8., y));
                ring(x, y, 2.);
            }
        }
        23 => {
            line(v(-6., 5.), v(0., -6.));
            line(v(0., -6.), v(6., 5.));
            line(v(-6., 5.), v(6., 5.));
            for (x, y) in [(-6., 5.), (0., -6.), (6., 5.)] {
                p.circle_filled(v(x, y), 2., c);
            }
        }
        22 => {
            p.add(Shape::closed_line(
                vec![v(-7., -7.), v(3., -7.), v(7., -3.), v(7., 7.), v(-7., 7.)],
                st,
            ));
            line(v(-4., -7.), v(-4., -2.));
            line(v(-4., -2.), v(2., -2.));
            line(v(2., -2.), v(2., -7.));
            rect(-4., 2., 8., 5.);
        }
        _ => {
            line(v(-5., -5.), v(5., 5.));
            line(v(5., -5.), v(-5., 5.))
        }
    }
}

#[cfg(test)]
mod feedback_tests {
    use super::*;

    #[test]
    fn buttons_and_switches_ease_in_and_out() {
        for kind in 0..3 {
            let ctx = Context::default();
            theme(&ctx);
            ctx.all_styles_mut(|s| s.animation_time = 0.14);
            let render = |n: i32, inside: bool| {
                let pos = if inside {
                    pos2(17., 15.)
                } else {
                    pos2(195., 115.)
                };
                let mut bounds = Rect::NOTHING;
                let mut out = ctx.run_ui(
                    RawInput {
                        time: Some(n as f64 / 60.),
                        events: vec![Event::PointerMoved(pos)],
                        ..Default::default()
                    },
                    |ui| {
                        CentralPanel::no_frame().show(ui, |ui| {
                            bounds = match kind {
                                0 => save_button(ui, true),
                                1 => button(ui, "Revert"),
                                _ => switch(ui, &mut false, "Start Silah with Windows"),
                            }
                            .rect;
                        });
                    },
                );
                out.textures_delta.clear();
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Rect(r)
                            if r.rect == if kind == 2 { bounds.shrink(4.) } else { bounds } =>
                        {
                            Some(r.fill)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let idle = render(0, false);
            let entering = render(1, true);
            let mut hot = entering;
            for n in 2..14 {
                hot = render(n, true);
            }
            let leaving = render(14, false);
            assert_ne!(hot, idle);
            assert_ne!(entering, idle);
            assert_ne!(entering, hot);
            assert_ne!(leaving, hot);
            assert_ne!(leaving, idle);
            for n in 15..26 {
                render(n, false);
            }
            assert_eq!(render(26, false), idle);
        }
    }
}
