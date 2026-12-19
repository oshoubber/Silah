use super::*;

type Rgb = [u8; 3];

fn opaque([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// Interpolate in display RGB. Four corner samples describe the whole field,
// and seven stops describe the hue strip, including red at both ends.
fn rgb(h: f32, s: f32, v: f32) -> Rgb {
    ecolor::rgb_from_hsv((h, s, v)).map(|channel| (channel * 255.).round() as u8)
}

fn gradient(ui: &Ui, id: Id, rect: Rect, size: [usize; 2], pixels: Vec<Color32>) {
    let texture = ui.ctx().load_texture_cached(
        "picker",
        id,
        ColorImage::new(size, pixels),
        TextureOptions::LINEAR,
    );
    let inset = vec2(0.5 / size[0] as f32, 0.5 / size[1] as f32);
    let uv = Rect::from_min_max(inset.to_pos2(), pos2(1., 1.) - inset);
    ui.painter()
        .add(epaint::RectShape::filled(rect, 7, Color32::WHITE).with_texture(texture.id(), uv));
}

fn marker(ui: &Ui, response: &Response, at: Pos2, fill: Color32) {
    let hot = motion(
        ui,
        response.id.with("active"),
        response.hovered() || response.has_focus(),
    );
    let held = motion(
        ui,
        response.id.with("held"),
        response.is_pointer_button_down_on(),
    );
    let radius = 5. + hot - held * 0.5;
    let p = ui.painter();
    p.circle_filled(at, radius + 1.75, Color32::from_black_alpha(125));
    p.circle(at, radius, fill, (1.8, Color32::WHITE));
    if response.has_focus() {
        p.rect_stroke(response.rect.expand(3.), 9, (1., BLUE), StrokeKind::Outside);
    }
}

fn picker(ui: &mut Ui, color: &mut Rgb) {
    let id = ui.scope_id().with("hsv");
    // Hue disappears in gray and saturation disappears in black. Remember both
    // while the user moves along those edges, including across popup reopens.
    let (mut h, mut s, mut v) = ui
        .data(|d| d.get_temp::<(Rgb, (f32, f32, f32))>(id))
        .filter(|(last, _)| last == color)
        .map(|(_, hsv)| hsv)
        .unwrap_or_else(|| ecolor::hsv_from_rgb(color.map(|x| f32::from(x) / 255.)));
    let before = (h, s, v);
    let side = ui.available_width();
    let (square, field) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let field = field.on_hover_cursor(CursorIcon::Crosshair);
    field.widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, "Saturation and brightness"));
    ui.add_space(5.);
    let (strip, hue) = ui.allocate_exact_size(vec2(side, 18.), Sense::click_and_drag());
    let hue = hue.on_hover_cursor(CursorIcon::PointingHand);
    hue.widget_info(|| WidgetInfo::slider(true, f64::from(h) * 360., "Hue"));
    if let Some(pos) = field.interact_pointer_pos() {
        field.request_focus();
        s = remap_clamp(pos.x, square.x_range(), 0.0..=1.0);
        v = remap_clamp(pos.y, square.y_range(), 1.0..=0.0);
    }
    if let Some(pos) = hue.interact_pointer_pos() {
        hue.request_focus();
        h = remap_clamp(pos.x, strip.x_range(), 0.0..=1.0);
    }
    if field.has_focus() || hue.has_focus() {
        let step = |plus, minus| {
            ui.input_mut(|i| {
                i.count_and_consume_key(Modifiers::NONE, plus) as f32
                    - i.count_and_consume_key(Modifiers::NONE, minus) as f32
            })
        };
        let dx = step(Key::ArrowRight, Key::ArrowLeft);
        if field.has_focus() {
            s = (s + dx * 0.01).clamp(0., 1.);
            v = (v + step(Key::ArrowUp, Key::ArrowDown) * 0.01).clamp(0., 1.);
        } else {
            h = (h + dx / 360.).clamp(0., 1.);
        }
    }
    if before != (h, s, v) {
        *color = rgb(h, s, v);
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(id, (*color, (h, s, v))));
    let pure = opaque(rgb(h, 1., 1.));
    gradient(
        ui,
        field.id,
        square,
        [2, 2],
        vec![Color32::WHITE, pure, Color32::BLACK, Color32::BLACK],
    );
    gradient(
        ui,
        hue.id,
        strip,
        [7, 1],
        (0..=6)
            .map(|i| opaque(rgb(i as f32 / 6., 1., 1.)))
            .collect(),
    );
    marker(
        ui,
        &field,
        square.left_bottom() + vec2(side * s, -side * v),
        opaque(*color),
    );
    marker(ui, &hue, strip.left_center() + vec2(side * h, 0.), pure);
}

pub fn color(ui: &mut Ui, value: &mut String, alpha: bool) {
    let [r, g, b, a] = crate::model::rgba(value);
    let mut chosen = [r, g, b];
    ui.horizontal(|ui| {
        section(ui, "Color");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, res) =
                ui.allocate_exact_size(vec2(ui.available_width().min(174.), 30.), Sense::click());
            let res = res.on_hover_cursor(CursorIcon::PointingHand);
            res.widget_info(|| WidgetInfo::labeled(Role::ColorWell, ui.is_enabled(), "Color"));
            let popup = Popup::from_toggle_button_response(&res);
            let open = popup.is_open();
            ui.painter().rect_filled(rect, 8, FIELD);
            highlight(ui, &res, open, 8);
            let at = rect.right_center() - vec2(14., 0.);
            let dy = 2. - 4. * motion(ui, res.id.with("expanded"), open);
            ui.painter().add(Shape::line(
                vec![at + vec2(-4., -dy), at + vec2(0., dy), at + vec2(4., -dy)],
                (1.5, DIM),
            ));
            popup
                .align(RectAlign::BOTTOM_END)
                .frame(crate::studio::menu_frame().inner_margin(12))
                .width(246.)
                .gap(6.)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(220.);
                    picker(ui, &mut chosen);
                });
            let swatch = rect.shrink(5.).with_max_x(rect.right() - 28.);
            ui.painter().rect_filled(swatch, 4, opaque(chosen));
        });
    });
    let mut opacity = (f32::from(a) * 100. / 255.).round() as u8;
    let before = opacity;
    if alpha {
        slider(ui, "Opacity", &mut opacity, 0..=100, 1., "%");
    }
    if chosen != [r, g, b] || opacity != before {
        let [r, g, b] = chosen;
        *value = if alpha {
            let a = if opacity == before {
                a
            } else {
                ((u16::from(opacity) * 255 + 50) / 100) as u8
            };
            format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
        } else {
            format!("#{r:02X}{g:02X}{b:02X}")
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    }
    fn frame(ctx: &Context, value: &mut String, alpha: bool, events: Vec<Event>) -> Vec<Shape> {
        let mut out = ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(540., 560.))),
                ..Default::default()
            },
            |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let rect = Rect::from_min_size(pos2(290., 395.), vec2(230., 140.));
                    color(&mut split(ui, rect, "controls"), value, alpha);
                });
            },
        );
        out.textures_delta.clear();
        out.shapes.into_iter().map(|s| s.shape).collect()
    }

    #[test]
    fn popup_has_only_shade_and_hue_and_preserves_alpha() {
        for alpha in [true, false] {
            let ctx = Context::default();
            theme(&ctx);
            let mut value = String::from(if alpha { "#74FFFFFF" } else { "#FFFFFF" });
            let before = frame(&ctx, &mut value, alpha, vec![]);
            assert_eq!(
                before
                    .iter()
                    .any(|s| matches!(s, Shape::Text(t) if t.galley.text()=="Opacity")),
                alpha
            );
            let click = |pos: Pos2, color: &mut String| {
                frame(&ctx, color, alpha, press(pos, true));
                frame(&ctx, color, alpha, press(pos, false));
                frame(&ctx, color, alpha, vec![])
            };
            let open = click(pos2(420., 410.), &mut value);
            let panels: Vec<_> = open
                .iter()
                .filter_map(|s| match s {
                    Shape::Rect(r) if r.brush.is_some() => Some(r.rect),
                    _ => None,
                })
                .collect();
            assert_eq!(panels.len(), 2);
            let (field, strip) = (panels[0], panels[1]);
            assert_eq!(field.size(), vec2(220., 220.));
            assert!(field.bottom() < strip.top());
            assert!(open.iter().all(
                |s| !matches!(s, Shape::Text(t) if field.union(strip).expand(12.).contains(t.pos))
            ));
            let original = value.clone();
            click(strip.center(), &mut value);
            assert_eq!(value, original);
            click(field.center(), &mut value);
            let [r, g, b, a] = crate::model::rgba(&value);
            assert!(g > r && b == g);
            assert_eq!(a, if alpha { 116 } else { 255 });
            assert_eq!(value.len(), if alpha { 9 } else { 7 });
            let cyan = value.clone();
            click(field.center_bottom() - vec2(0., 0.1), &mut value);
            assert_eq!(crate::model::rgba(&value), [0, 0, 0, a]);
            click(field.center(), &mut value);
            assert_eq!(value, cyan);
            let hidden = click(pos2(510., 510.), &mut value);
            assert!(
                !hidden
                    .iter()
                    .any(|s| matches!(s, Shape::Rect(r) if r.brush.is_some()))
            );
        }
    }

    fn percent_field(ctx: &Context, value: &mut String) -> Pos2 {
        let shapes = frame(ctx, value, true, vec![]);
        shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Text(t) if t.galley.text() == "%" => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .expect("opacity percentage")
    }

    #[test]
    fn layer_opacity_thumb_tracks_pointer_and_preserves_rgb() {
        let ctx = Context::default();
        theme(&ctx);
        let mut value = "#FF1234CD".to_string();
        let thumb = frame(&ctx, &mut value, true, vec![])
            .iter()
            .find_map(|shape| match shape {
                Shape::Rect(r) if r.round_to_pixels == Some(false) && r.rect.width() <= 22.1 => {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .expect("opacity slider thumb");
        frame(&ctx, &mut value, true, press(thumb, true));
        // 230 points wide, with a 20-point inset on each side.
        for (dx, expected) in [(95., "#801234CD"), (190., "#001234CD"), (0., "#FF1234CD")] {
            frame(
                &ctx,
                &mut value,
                true,
                vec![Event::PointerMoved(thumb - vec2(dx, 0.))],
            );
            assert_eq!(value, expected);
        }
        frame(&ctx, &mut value, true, press(thumb, false));
    }

    #[test]
    fn opacity_number_drags_one_percent_per_twenty_points() {
        let ctx = Context::default();
        theme(&ctx);
        let mut value = String::from("#FF1234CD");
        let pos = percent_field(&ctx, &mut value);
        frame(&ctx, &mut value, true, press(pos, true));
        for (distance, expected) in [
            (6., "#FF1234CD"),
            (20., "#FC1234CD"),
            (60., "#F71234CD"),
            (40., "#FA1234CD"),
            (0., "#FF1234CD"),
        ] {
            let moved = pos - vec2(distance, 0.);
            frame(&ctx, &mut value, true, vec![Event::PointerMoved(moved)]);
            assert_eq!(value, expected);
        }
        frame(&ctx, &mut value, true, press(pos, false));
        assert_eq!(value, "#FF1234CD");
    }

    #[test]
    fn typing_opacity_preserves_rgb_at_both_limits_and_escape_cancels() {
        let ctx = Context::default();
        theme(&ctx);
        let mut value = String::from("#741234CD");
        for (text, key, expected) in [
            ("65", Key::Escape, "#741234CD"),
            ("0", Key::Enter, "#001234CD"),
            ("47", Key::Enter, "#781234CD"),
            ("100", Key::Enter, "#FF1234CD"),
        ] {
            let pos = percent_field(&ctx, &mut value);
            for down in [true, false] {
                frame(&ctx, &mut value, true, press(pos, down));
            }
            frame(&ctx, &mut value, true, vec![]);
            assert!(ctx.text_edit_focused());
            frame(&ctx, &mut value, true, vec![Event::Text(text.into())]);
            frame(
                &ctx,
                &mut value,
                true,
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            frame(&ctx, &mut value, true, vec![]);
            assert_eq!(value, expected);
        }
    }
}
