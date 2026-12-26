use super::*;
use crate::model::Scene;

type Thumbnail = (String, Scene, Option<TextureHandle>);

pub(super) enum Choice {
    Display(usize),
    Toggle(usize),
}

fn rotation_check(ui: &Ui, card: Rect, preset: &DisplayPreset, editable: bool) -> bool {
    let empty = preset.scene.layers.is_empty();
    let enabled = editable && !empty;
    let checked = !empty && !preset.skip_rotation;
    let center = card.right_bottom() - vec2(21., 18.5);
    let target = card.with_min_y(card.bottom() - 37.);
    let id = ui.scope_id().with(("rotation", &preset.id));
    let mut response = ui.interact(target, id, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            Role::CheckBox,
            enabled,
            checked,
            format!("Include {} in rotation", preset.name),
        )
    });
    let hot = hover(ui, &response);
    let pressed = motion(ui, id.with("press"), response.is_pointer_button_down_on());
    let on = motion(ui, id.with("checked"), checked);
    let painter = ui.painter();
    let rect = Rect::from_center_size(center, Vec2::splat(19. + hot - pressed));
    let fill = FIELD
        .lerp_to_gamma(BLUE, on)
        .lerp_to_gamma(TEXT, hot * 0.14);
    let edge = DIM.lerp_to_gamma(BLUE, hot.max(on));
    let alpha = if enabled { 1. } else { 0.42 };
    painter.rect(
        rect,
        5,
        fill.gamma_multiply(alpha),
        (1.4, edge.gamma_multiply(alpha)),
        StrokeKind::Inside,
    );
    if on > 0. {
        let v = |x, y| center + vec2(x, y) * (0.65 + 0.35 * on);
        painter.add(Shape::line(
            vec![v(-5., 0.), v(-1.5, 3.5), v(5., -3.5)],
            Stroke::new(2., SIDE.gamma_multiply(on * alpha)),
        ));
    }
    if hot > 0. && enabled {
        painter.rect_stroke(
            rect.expand(3.),
            8,
            (1., BLUE.gamma_multiply(hot * 0.75)),
            StrokeKind::Inside,
        );
    }
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    let hint = if empty {
        "Add a layer and save this preset to include it in rotation."
    } else if checked {
        "Remove from rotation"
    } else {
        "Include in rotation"
    };
    response.on_hover_text(hint).clicked() && enabled
}

#[derive(Default)]
pub(super) struct Gallery {
    cache: BTreeMap<String, (Scene, Option<TextureHandle>)>,
    pending: Option<Receiver<Thumbnail>>,
}

impl Gallery {
    pub(super) fn close(&mut self) {
        self.pending = None;
        self.cache.retain(|_, (_, texture)| texture.is_some());
    }

    // One worker samples the first frame of each missing preset. Open cards
    // never start a looping decoder or change the user's active composition.
    fn load(&mut self, ctx: &Context, presets: &[DisplayPreset], data: &Snapshot) {
        if let Some(rx) = &self.pending {
            while let Ok((id, scene, texture)) = rx.try_recv() {
                self.cache.insert(id, (scene, texture));
            }
            return;
        }
        self.cache
            .retain(|id, (scene, _)| presets.iter().any(|p| p.id == *id && *scene == p.scene));
        let missing: Vec<_> = presets
            .iter()
            .filter(|p| !self.cache.contains_key(&p.id))
            .cloned()
            .collect();
        let (tx, rx) = channel();
        self.pending = Some(rx);
        if missing.is_empty() {
            return;
        }
        let ctx = ctx.clone();
        let snapshot = data.clone();
        std::thread::spawn(move || {
            for preset in missing {
                let texture = crate::media::preset_preview(&preset.scene, &snapshot)
                    .ok()
                    .map(|im| {
                        let image = ColorImage::from_rgba_unmultiplied(
                            [im.width() as usize, im.height() as usize],
                            im.as_raw(),
                        );
                        ctx.load_texture("Preset preview", image, TextureOptions::LINEAR)
                    });
                if tx.send((preset.id, preset.scene, texture)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cfg: &Settings,
        dashboard: Option<&State>,
        sending: bool,
        data: &Snapshot,
        armed: bool,
    ) -> Option<Choice> {
        let presets = &cfg.display_presets;
        let selected = cfg.selected_preset();
        let checks = dashboard.is_some() && cfg.rotation.enabled();
        let playing = dashboard
            .filter(|s| armed && !data.blocked && s.display_enabled && s.screen_brightness > 0)
            .and_then(|s| s.display_preset_id.as_deref());
        self.load(ui.ctx(), presets, data);
        let mut picked = None;
        let columns = presets
            .len()
            .min(if ui.available_width() >= 640. { 3 } else { 2 });
        let rows = presets.len().div_ceil(columns);
        let gap = ui.spacing().item_spacing;
        let card_size = |available: f32| {
            let width = (available - (columns - 1) as f32 * gap.x) / columns as f32;
            vec2(width, (width - 14.) * 1080. / 2288. + 44.)
        };
        let max_height = (ui.ctx().content_rect().height() - 215.).clamp(140., 480.);
        let content_height = rows as f32 * (card_size(ui.available_width()).y + gap.y) - gap.y;
        let mut grid = |ui: &mut Ui| {
            let size = card_size(ui.available_width());
            for (row, chunk) in presets.chunks(columns).enumerate() {
                ui.horizontal(|ui| {
                    for (col, preset) in chunk.iter().enumerate() {
                        let index = row * columns + col;
                        let active = selected == Some(index);
                        let (r, passive) = ui.allocate_exact_size(size, Sense::hover());
                        // Keep playback and rotation selection disjoint. A click
                        // beside the check mark must never start another video.
                        let image = r.shrink(7.).with_max_y(r.bottom() - 37.);
                        let card = if sending {
                            passive
                        } else {
                            hit(
                                ui,
                                if checks { image } else { r },
                                ("preset", &preset.id),
                                &preset.name,
                                active,
                            )
                        };
                        highlight_at(ui, r, &card, active, 10);
                        let p = ui.painter();
                        p.rect_filled(image, 6, Color32::BLACK);
                        match self.cache.get(&preset.id) {
                            Some((_, Some(texture))) => {
                                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
                                p.add(
                                    epaint::RectShape::filled(image, 6, Color32::WHITE)
                                        .with_texture(texture.id(), uv),
                                );
                            }
                            _ if active && sending => {}
                            entry => {
                                let hint = if entry.is_some() {
                                    "Preview unavailable"
                                } else {
                                    "Loading…"
                                };
                                p.text(
                                    image.center(),
                                    Align2::CENTER_CENTER,
                                    hint,
                                    FontId::proportional(13.),
                                    DIM,
                                );
                            }
                        }
                        let color = if active { BLUE } else { TEXT };
                        let caption = Rect::from_min_max(
                            pos2(r.left() + 10., image.bottom()),
                            r.max - vec2(if checks { 42. } else { 10. }, 0.),
                        );
                        text(
                            &p.with_clip_rect(caption.intersect(ui.clip_rect())),
                            caption.left_center(),
                            &preset.name,
                            14.,
                            color,
                        );
                        if checks
                            && rotation_check(ui, r, preset, armed && !data.blocked && !sending)
                        {
                            picked = Some(Choice::Toggle(index));
                        }
                        if active && sending {
                            card.widget_info(|| {
                                WidgetInfo::labeled(Role::ProgressIndicator, false, "Loading")
                            });
                            p.rect_filled(r.shrink(1.), 9, Color32::from_black_alpha(165));
                            progress_label(ui, r.center(), "Loading", TEXT);
                        } else {
                            if playing == Some(preset.id.as_str()) {
                                let badge =
                                    Rect::from_min_size(image.min + vec2(5., 5.), vec2(58., 21.));
                                p.rect_filled(badge, 6, BG.gamma_multiply(0.88));
                                p.text(
                                    badge.center(),
                                    Align2::CENTER_CENTER,
                                    "Playing",
                                    bold(12.),
                                    TEXT,
                                );
                            }
                            if !sending
                                && card.on_hover_text(&preset.name).clicked()
                                && picked.is_none()
                            {
                                picked = Some(Choice::Display(index));
                            }
                        }
                    }
                });
            }
        };
        // Decide from the full-width grid, never from the previous modal height.
        // Otherwise a fractional overflow can alternate the scrollbar on and off.
        if content_height <= max_height {
            grid(ui);
        } else {
            let scroll = &mut ui.spacing_mut().scroll;
            scroll.floating_allocated_width = scroll.bar_width + 6.;
            ScrollArea::vertical()
                .min_scrolled_height(max_height)
                .max_height(max_height)
                .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysVisible)
                .auto_shrink([false, false])
                .show(ui, grid);
        }
        picked
    }
}
