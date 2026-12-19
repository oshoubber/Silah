use super::*;

// The 2288 × 1080 display fits a 572 × 270 design surface at quarter scale.
// Keep the conversion fixed when the window or monitor DPI changes. Only
// explicit edits may write through to a profile's native OLED pixel size.
pub(super) fn size_field(ui: &mut Ui, native: &mut f32) -> Response {
    const SCALE: f32 = 4.;
    let mut px = *native / SCALE;
    let response = ui
        .add(
            fine_number(ui, &mut px, 1. / f64::from(SCALE))
                .range(1.0..=150.)
                .max_decimals(2)
                .suffix(" px"),
        )
        .accessible_name("Font size")
        .on_hover_text(format!(
            "{} OLED px · 1 design pixel = 4 OLED pixels",
            *native as u32
        ));
    if response.changed() {
        *native = (px * SCALE).round();
    }
    response
}

#[derive(Default)]
pub(super) struct Picker {
    families: Vec<String>,
    query: String,
    cursor: usize,
    preview: Option<(Id, usize, String)>,
    original: String,
}

impl Picker {
    // Search results preview until picked. Arrow keys select immediately.
    pub(super) fn family<'a>(&'a self, ctx: &Context, index: usize, saved: &'a str) -> &'a str {
        match &self.preview {
            Some((popup, layer, name)) if *layer == index && Popup::is_id_open(ctx, *popup) => name,
            _ => saved,
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize, family: &mut String) {
        let id = ui.scope_id().with(("typeface", index));
        let r = row(ui, 30.);
        let anchor = hit(ui, r, id, &format!("Typeface, {family}"), false);
        if anchor.clicked() {
            Popup::toggle_id(ui.ctx(), id);
        }
        let open = Popup::is_id_open(ui.ctx(), id);
        highlight(ui, &anchor, open, 8);
        let p = ui.painter();
        let clip = r.with_max_x(r.right() - 29.).intersect(ui.clip_rect());
        let display = self.family(ui.ctx(), index, family);
        let name = if display.is_empty() {
            "Choose font"
        } else {
            display
        };
        text(
            &p.with_clip_rect(clip),
            r.left_center() + vec2(10., 0.),
            name,
            14.,
            TEXT,
        );
        let at = r.right_center() - vec2(15., 0.);
        let d = 2. - 4. * motion(ui, id.with("expand"), open);
        p.add(Shape::line(
            vec![at + vec2(-4., -d), at + vec2(0., d), at + vec2(4., -d)],
            (1.5, DIM.lerp_to_gamma(BLUE, hover(ui, &anchor))),
        ));
        if !open {
            return;
        }
        let opening = anchor.clicked();
        if opening {
            // Refresh on each opening, so newly installed fonts appear without
            // restarting. Only names are enumerated, never the font files.
            self.families = platform::font_families();
            self.original.clone_from(family);
            self.preview = None;
            self.query.clear();
            self.cursor = self
                .families
                .iter()
                .position(|f| f.eq_ignore_ascii_case(family))
                .unwrap_or(0);
        }
        let screen = ui.ctx().content_rect();
        let below = screen.bottom() - r.bottom();
        let above = r.top() - screen.top();
        let up = below < 315. && above > below;
        let height = (above.max(below) - 85.).clamp(92., 222.);
        let width = r.width().max(274.);
        let mut choice = None;
        Popup::from_response(&anchor)
            .id(id)
            .open_memory(None)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .align(if up {
                RectAlign::TOP_END
            } else {
                RectAlign::BOTTOM_END
            })
            .gap(5.)
            .width(width)
            .frame(menu_frame())
            .show(|ui| {
                ui.set_width(width - 18.);
                let search = id.with("search");
                let focused = ui.memory(|m| m.has_focus(search));
                let key = |k| focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                let (down, up, enter) = (key(Key::ArrowDown), key(Key::ArrowUp), key(Key::Enter));
                let input = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .id(search)
                        .hint_text("Search installed fonts")
                        .desired_width(f32::INFINITY),
                );
                if opening {
                    input.request_focus();
                }
                let query = self.query.trim().to_lowercase();
                let matches: Vec<_> = self
                    .families
                    .iter()
                    .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
                    .collect();
                if input.changed() {
                    self.cursor = 0;
                }
                if matches.is_empty() {
                    if self.preview.take().is_some() {
                        ui.ctx().request_repaint();
                    }
                    ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                        sub(
                            ui,
                            if self.families.is_empty() {
                                "Windows returned no fonts."
                            } else {
                                "No matching fonts"
                            },
                        );
                    });
                    return;
                }
                if down {
                    self.cursor += 1;
                }
                if up {
                    self.cursor = self.cursor.saturating_sub(1);
                }
                self.cursor = self.cursor.min(matches.len() - 1);
                if down || up {
                    family.clone_from(matches[self.cursor]);
                    self.preview = None;
                    ui.ctx().request_repaint();
                } else if input.changed() {
                    self.preview = Some((id, index, matches[self.cursor].clone()));
                    ui.ctx().request_repaint();
                }
                if enter {
                    choice = Some(matches[self.cursor].clone());
                }
                ui.spacing_mut().item_spacing.y = 2.;
                let mut list = ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(height)
                    .auto_shrink([false, false]);
                if opening || input.changed() || down || up {
                    list = list.vertical_scroll_offset(
                        (self.cursor as f32 * 32. - (height - 30.) / 2.).max(0.),
                    );
                }
                list.show_rows(ui, 30., matches.len(), |ui, range| {
                    for i in range {
                        let name = matches[i];
                        let selected = name.eq_ignore_ascii_case(family);
                        let r = row(ui, 30.).shrink2(vec2(3., 0.));
                        let resp = hit(ui, r, name, name, selected);
                        highlight(
                            ui,
                            &resp,
                            if focused { i == self.cursor } else { selected },
                            7,
                        );
                        let tint = if selected { BLUE } else { TEXT };
                        let clip = r.with_max_x(r.right() - 29.).intersect(ui.clip_rect());
                        text(
                            &ui.painter().with_clip_rect(clip),
                            r.left_center() + vec2(8., 0.),
                            name,
                            14.,
                            tint,
                        );
                        if selected {
                            let pt = r.right_center() - vec2(18., 0.);
                            ui.painter().add(Shape::line(
                                vec![pt + vec2(-5., 0.), pt + vec2(-2., 3.), pt + vec2(5., -4.)],
                                (1.6, BLUE),
                            ));
                        }
                        if resp.on_hover_text(name).clicked() {
                            choice = Some(name.clone());
                        }
                    }
                });
            });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(self.original.clone());
        }
        if let Some(name) = choice {
            self.preview = None;
            *family = name;
            Popup::close_id(ui.ctx(), id);
            ui.ctx().request_repaint();
        }
    }
}

// Share the OLED's Windows glyph rasterizer. Retain only the most recent
// glyph run per layer so dragging, recoloring and animation need no GDI work.
#[derive(Default)]
pub(super) struct Preview {
    family: String,
    size: i32,
    text: String,
    image: Option<(TextureHandle, Vec2)>,
    ink_size: Vec2,
}

impl Preview {
    pub(super) fn prepare(&mut self, ctx: &Context, family: &str, size: f32, value: String) {
        let size = size as i32;
        if self.size != size || self.family != family || self.text != value {
            family.clone_into(&mut self.family);
            self.size = size;
            self.text = value;
            self.ink_size = Vec2::ZERO;
            if self.text.is_empty() {
                self.image = None;
                return;
            }
            self.image =
                media::text_mask(family, size as f32, &self.text)
                    .ok()
                    .map(|(mask, ink)| {
                        self.ink_size = vec2(ink.width as f32, ink.height as f32);
                        let size = [mask.width() as usize, mask.height() as usize];
                        let pixels = mask
                            .into_raw()
                            .into_iter()
                            .map(Color32::from_white_alpha)
                            .collect();
                        let texture = ctx.load_texture(
                            "OLED text",
                            ColorImage::new(size, pixels),
                            TextureOptions::LINEAR,
                        );
                        (texture, vec2(ink.x as f32, ink.y as f32))
                    });
        }
    }
    pub(super) fn extent(&self, p: &Painter, layer: &Layer, zoom: f32) -> Vec2 {
        if self.image.is_none() {
            let font = FontId::proportional((self.size as f32 * zoom).max(2.));
            return p.layout_no_wrap(self.text.clone(), font, TEXT).size() / zoom;
        }
        self.ink_size + Vec2::splat(shadow_offset(layer))
    }
    pub(super) fn paint(&self, p: &Painter, layer: &Layer, pos: Pos2, zoom: f32, tint: Color32) {
        if self.text.is_empty() {
            return;
        }
        if let Some((tex, offset)) = &self.image {
            let dst = Rect::from_min_size(pos - *offset * zoom, tex.resolution_vec2() * zoom);
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
            if layer.text_shadow {
                let shadow = shadow_offset(layer) * zoom;
                p.image(
                    tex.id(),
                    dst.translate(Vec2::splat(shadow)),
                    uv,
                    Color32::from_black_alpha(170),
                );
            }
            p.image(tex.id(), dst, uv, tint);
        } else {
            p.text(
                pos,
                Align2::LEFT_TOP,
                &self.text,
                FontId::proportional((self.size as f32 * zoom).max(2.)),
                tint,
            );
        }
    }
}

fn shadow_offset(layer: &Layer) -> f32 {
    if layer.text_shadow {
        (layer.font_size * 0.075).max(5.).floor()
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_field_drag_takes_twenty_points_per_quarter_pixel() {
        let ctx = Context::default();
        theme(&ctx);
        let mut native = 96.;
        let mut frame =
            |events| {
                let mut center = Pos2::ZERO;
                let mut out = ctx.run_ui(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        center = size_field(ui, &mut native).rect.center();
                    },
                );
                assert!(!out.shapes.iter().any(
                    |s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains("OLED px"))
                ));
                out.textures_delta.clear();
                (native, center)
            };
        let pos = frame(vec![]).1;
        let mut press = click(pos);
        let release = press.pop().unwrap();
        frame(press);
        for (delta, expected) in [(6., 96.), (20., 97.), (40., 98.), (-20., 95.), (0., 96.)] {
            assert_eq!(
                frame(vec![Event::PointerMoved(pos + vec2(delta, 0.))]).0,
                expected
            );
        }
        frame(vec![release]);
    }

    #[test]
    fn editing_design_pixels_preserves_existing_sizes_and_matches_native_raster() {
        let ctx = Context::default();
        theme(&ctx);
        let frame = |native: &mut f32, events| {
            let mut center = Pos2::ZERO;
            let mut out = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    center = size_field(ui, native).rect.center();
                },
            );
            out.textures_delta.clear();
            center
        };
        for original in [4., 12., 93.75, 96., 600.] {
            let mut native = original;
            frame(&mut native, vec![]);
            assert_eq!(native, original);
        }
        let mut native = 96.;
        let pos = frame(&mut native, vec![]);
        frame(&mut native, click(pos));
        frame(&mut native, vec![]);
        frame(&mut native, vec![Event::Text("12".into()), key(Key::Enter)]);
        assert_eq!(native, 48.);
        let (_, ink) = media::text_mask("Segoe UI", native, "Reading").unwrap();
        assert!((8..=15).contains(&(ink.height / 4)));
    }

    fn click(pos: Pos2) -> Vec<Event> {
        let mut events = vec![Event::PointerMoved(pos)];
        for pressed in [true, false] {
            events.push(Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            });
        }
        events
    }
    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn installed_families_render_distinct_masks() {
        let fonts = platform::font_families();
        assert!(
            fonts
                .windows(2)
                .all(|w| w[0].to_lowercase() < w[1].to_lowercase())
        );
        assert!(fonts.iter().all(|f| !f.is_empty() && !f.starts_with('@')));
        let mask = |family: &str| {
            assert!(fonts.iter().any(|f| f == family));
            media::text_mask(family, 64., "Silah 42").unwrap().0
        };
        assert_ne!(mask("Arial"), mask("Courier New"));
    }

    #[test]
    fn clock_extent_tracks_visible_pixels_across_hour_font_and_shadow_changes() {
        let ctx = Context::default();
        let mut cache = Preview::default();
        let mut layer = Layer {
            kind: 8,
            ..Default::default()
        };
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let mut measure = |time: &str, family: &str, size: f32, shadow: bool| {
                layer.font_size = size;
                layer.text_shadow = shadow;
                cache.prepare(ui.ctx(), family, size, time.into());
                let extent = cache.extent(ui.painter(), &layer, 0.5);
                let (mask, _) = media::text_mask(family, size, time).unwrap();
                let mut ink = Rect::NOTHING;
                for (x, y, pixel) in mask.enumerate_pixels() {
                    if pixel[0] != 0 {
                        ink.extend_with(pos2(x as f32, y as f32));
                    }
                }
                let expected = ink.size() + Vec2::splat(1. + shadow_offset(&layer));
                assert_eq!(extent, expected);
                extent
            };
            let short = measure("9:59 AM", "Segoe UI", 96., false);
            let long = measure("10:00 AM", "Segoe UI", 96., false);
            assert!(long.x > short.x);
            let pm = measure("3:20 PM", "Arial", 144., true);
            assert!(pm.y > long.y);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn preview_reuses_glyphs_until_the_typeface_changes() {
        let ctx = Context::default();
        let mut cache = Preview::default();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let mut paint = |name: &str, x: f32| {
                let layer = Layer {
                    font_family: name.to_string(),
                    font_size: 48.,
                    ..Default::default()
                };
                cache.prepare(ui.ctx(), name, 48., "42".into());
                cache.paint(ui.painter(), &layer, pos2(x, 0.), 0.5, TEXT);
                cache.image.as_ref().unwrap().0.id()
            };
            let first = paint("Arial", 0.);
            assert_eq!(first, paint("Arial", 25.));
            assert_ne!(first, paint("Courier New", 25.));
        });
        out.textures_delta.clear();
    }

    #[test]
    fn pick_by_mouse_or_keyboard_and_cancel_an_empty_search() {
        for (dpi, y) in [(1., 90.), (1.5, 400.), (2., 540.)] {
            let ctx = Context::default();
            theme(&ctx);
            let mut picker = Picker::default();
            let mut family = String::from("Saved font");
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(980., 650.));
            let preview = std::cell::RefCell::new(String::new());
            let mut render = |events, family: &mut String| {
                let mut raw = RawInput {
                    events,
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(dpi);
                let mut out = ctx.run_ui(raw, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| {
                        let mut panel = split(
                            ui,
                            Rect::from_min_size(pos2(740., y), vec2(210., 95.)),
                            "fonts",
                        );
                        picker.show(&mut panel, 0, family);
                        *preview.borrow_mut() = picker.family(panel.ctx(), 0, family).to_string();
                        assert_eq!(picker.family(panel.ctx(), 1, "Other layer"), "Other layer");
                    });
                });
                out.textures_delta.clear();
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) => {
                            Some((t.galley.text().to_string(), t.pos + t.galley.size() * 0.5))
                        }
                        _ => None,
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
            };
            let anchor = render(vec![], &mut family)["Saved font"];
            render(click(anchor), &mut family);
            render(vec![], &mut family);
            render(vec![Event::Text("courier new".into())], &mut family);
            let items = render(vec![], &mut family);
            let item = items["Courier New"];
            assert!(screen.contains(item));
            render(click(item), &mut family);
            assert_eq!(family, "Courier New");
            render(vec![], &mut family);
            render(click(anchor), &mut family);
            render(vec![], &mut family);
            render(vec![Event::Text("Arial".into())], &mut family);
            assert_eq!(&*preview.borrow(), "Arial");
            render(vec![key(Key::ArrowDown)], &mut family);
            assert_ne!(&*preview.borrow(), "Arial");
            assert_eq!(family, *preview.borrow());
            render(vec![key(Key::ArrowUp)], &mut family);
            assert_eq!(&*preview.borrow(), "Arial");
            assert_eq!(family, "Arial");
            render(click(pos2(10., 10.)), &mut family);
            render(vec![], &mut family);
            assert_eq!(family, "Arial");
            render(vec![], &mut family);
            render(click(anchor), &mut family);
            render(vec![], &mut family);
            render(vec![key(Key::ArrowDown)], &mut family);
            assert_ne!(&*preview.borrow(), "Arial");
            render(vec![key(Key::Escape)], &mut family);
            render(vec![], &mut family);
            assert_eq!(&*preview.borrow(), "Arial");
            render(click(anchor), &mut family);
            render(vec![], &mut family);
            let empty = render(
                vec![Event::Text("no such typeface xyz".into())],
                &mut family,
            );
            assert!(empty.contains_key("No matching fonts"));
            render(vec![key(Key::Escape)], &mut family);
            assert!(!render(vec![], &mut family).contains_key("No matching fonts"));
            assert_eq!(family, "Arial");
        }
    }
}
