use super::*;
const GROUP_HEIGHT: f32 = 34.;

#[test]
fn expanded_scrollbar_clears_group_and_layer_rows() {
    for (width, dpi) in [(184., 1.), (224., 1.25), (282., 2.)] {
        let ctx = Context::default();
        theme(&ctx);
        let mut studio = Studio::default();
        let mut scene = Scene::default();
        for i in 0..12 {
            scene.layers.push(Layer {
                name: format!("Temperature label with a long name {i}"),
                group_name: Some(format!("Group {}", i / 2 + 1)),
                ..Default::default()
            });
        }
        let bounds = Rect::from_min_size(pos2(20., 20.), vec2(width, 222.));
        let mut rows = 0;
        let mut expanded = false;
        for frame in 0..20 {
            let mut input = RawInput {
                time: Some(frame as f64 / 60.),
                events: vec![Event::PointerMoved(bounds.right_top() + vec2(-2., 22.))],
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(450., 320.))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            let mut bar = 0.;
            let mut out = ctx.run_ui(input, |ui| {
                bar = ui.spacing().scroll.bar_width;
                let mut stack = split(ui, bounds, "stack");
                studio.stack(&mut stack, &mut scene, bounds.expand(14.));
            });
            out.textures_delta.clear();
            if frame < 2 {
                continue;
            }
            let limit = bounds.right() - bar - 5.;
            for item in &out.shapes {
                match &item.shape {
                    Shape::Rect(r)
                        if r.rect.width() > 110. && (r.rect.height() - 39.).abs() < 1. =>
                    {
                        rows += 1;
                        assert!(r.rect.right() <= limit);
                    }
                    Shape::Text(t) if t.galley.text().starts_with("Group ") => {
                        assert!(item.clip_rect.right() <= limit)
                    }
                    Shape::Rect(r)
                        if (r.rect.right() - bounds.right()).abs() < 1.
                            && (r.rect.width() - bar).abs() < 0.5 =>
                    {
                        expanded = true
                    }
                    _ => {}
                }
            }
        }
        assert!(
            rows > 0 && expanded,
            "rows {rows}, expanded {expanded} at {dpi}x"
        );
    }
}

// Group names identify membership even in older scenes with interleaved layers.
// Folding a group changes the list only, never the canvas or its stacking order.
struct Block<'a> {
    name: Option<&'a str>,
    members: Vec<usize>,
}

fn blocks(layers: &[Layer]) -> Vec<Block<'_>> {
    let mut groups = BTreeMap::<&str, usize>::new();
    let mut list = Vec::<Block>::new();
    for (i, layer) in layers.iter().enumerate() {
        let name = layer.group_name.as_deref().filter(|s| !s.is_empty());
        if let Some(key) = name {
            let slot = *groups.entry(key).or_insert(list.len());
            if let Some(block) = list.get_mut(slot) {
                block.members.push(i);
                continue;
            }
        }
        list.push(Block {
            name,
            members: vec![i],
        });
    }
    list
}

#[test]
fn grouping_uses_available_numbers_and_keeps_interleaved_groups_together() {
    let mut scene = Scene::default();
    for n in [1, 2, 1, 2, 1, 1, 2, 0, 0] {
        scene.layers.push(Layer {
            group_name: (n != 0).then(|| format!("Group {n}")),
            ..Default::default()
        });
    }
    let mut studio = Studio {
        selection: BTreeSet::from([7, 8]),
        ..Default::default()
    };
    studio.group_selection(&mut scene);
    let list = blocks(&scene.layers);
    assert_eq!(list.len(), 3);
    assert_eq!(list[2].name, Some("Group 3"));
    assert_eq!(list[2].members, [7, 8]);
    studio.select_group(&scene, "Group 2");
    for &i in &studio.selection {
        scene.layers[i].group_name = None;
    }
    studio.group_selection(&mut scene);
    assert_eq!(blocks(&scene.layers)[1].name, Some("Group 2"));
    assert_eq!(scene.layers[7].group_name.as_deref(), Some("Group 3"));
}

fn neighbors(list: &[Block], selection: &BTreeSet<usize>) -> [Option<usize>; 2] {
    for (i, block) in list.iter().enumerate() {
        let members = &block.members;
        if members.iter().eq(selection.iter()) {
            return [
                i.checked_sub(1).map(|j| list[j].members[0]),
                list.get(i + 1).map(|next| next.members.last().unwrap() + 1),
            ];
        }
        if selection.len() == 1
            && let Some(j) = members.iter().position(|idx| selection.contains(idx))
        {
            // An individually selected child moves among its siblings.
            return [
                j.checked_sub(1).map(|k| members[k]),
                members.get(j + 1).map(|k| k + 1),
            ];
        }
    }
    [None, None]
}

impl Studio {
    pub(super) fn group_selection(&mut self, scene: &mut Scene) {
        let used: BTreeSet<_> = scene
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.selection.contains(i))
            .filter_map(|(_, l)| l.group_name.as_deref())
            .collect();
        let name = (1..)
            .map(|n| format!("Group {n}"))
            .find(|s| !used.contains(s.as_str()))
            .unwrap();
        self.collapsed.remove(&name);
        for &i in &self.selection {
            scene.layers[i].group_name = Some(name.clone());
        }
    }

    fn group_row(&mut self, ui: &mut Ui, scene: &Scene, name: &str, members: &[usize]) -> Response {
        let b = row(ui, GROUP_HEIGHT);
        let header = ui
            .interact(
                b,
                ui.scope_id().with(("group", name)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::Grab);
        if header.clicked() || header.drag_started() {
            self.select_group(scene, name);
        }
        if header.clicked() && !self.collapsed.remove(name) {
            self.collapsed.insert(name.to_owned());
        }
        if header.drag_started() {
            header.dnd_set_drag_payload(DraggedLayers(self.selection.clone()));
        }
        let selected = members.iter().eq(self.selection.iter());
        let expanded = !self.collapsed.contains(name);
        let action = if expanded { "Collapse" } else { "Expand" };
        header.widget_info(|| {
            WidgetInfo::selected(Role::Button, true, selected, format!("{action} {name}"))
        });
        let hot = hover(ui, &header);
        let down = motion(
            ui,
            header.id.with("press"),
            header.is_pointer_button_down_on(),
        );
        let active = motion(ui, header.id.with("sel"), selected);
        let color = DIM
            .lerp_to_gamma(BLUE, active.max(hot))
            .lerp_to_gamma(TEXT, hot * 0.35)
            .lerp_to_gamma(TEXT, down);
        icon(ui.painter(), b.left_center() + vec2(12., 0.), 15, color);
        let text_rect = b
            .shrink2(vec2(0., 1.))
            .with_min_x(b.left() + 32.)
            .with_max_x(b.right() - 22.);
        let galley = ui
            .painter()
            .layout(name.to_owned(), bold(13.), color, f32::INFINITY);
        ui.painter().with_clip_rect(text_rect).galley(
            text_rect.left_center() - vec2(0., galley.size().y / 2.),
            galley,
            color,
        );
        let d = Vec2::angled(
            motion(ui, header.id.with("expanded"), expanded) * std::f32::consts::FRAC_PI_2,
        );
        let center = b.right_center() - vec2(11., 0.);
        ui.painter().add(Shape::line(
            vec![
                center - d * 2. - d.rot90() * 4.,
                center + d * 2.,
                center - d * 2. + d.rot90() * 4.,
            ],
            (1.6, color),
        ));
        header.on_hover_text(format!("{action} {name}  ·  Drag to reorder"))
    }

    pub(super) fn stack(
        &mut self,
        ui: &mut Ui,
        scene: &mut Scene,
        panel: Rect,
    ) -> [Option<usize>; 2] {
        let list = blocks(&scene.layers);
        let mut dropped = None;
        let mut group_focus = false;
        // Keep the full hover width and a gap outside the layer hit targets.
        let scroll = &mut ui.spacing_mut().scroll;
        scroll.floating_allocated_width = scroll.bar_width + 7.;
        let rows = ScrollArea::vertical()
            .id_salt("layers")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.;
                let pointer = ui.input(|i| i.pointer.interact_pos());
                let drag = DragAndDrop::payload::<DraggedLayers>(ui.ctx());
                if drag.is_some()
                    && let Some(pos) = pointer
                    && ui.clip_rect().contains(pos)
                {
                    // Keep destinations reachable when a group fills the list.
                    let edge = ui.clip_rect().shrink(24.);
                    let speed = (edge.top() - pos.y).max(0.) - (pos.y - edge.bottom()).max(0.);
                    if speed != 0. {
                        ui.scroll_with_delta(vec2(
                            0.,
                            speed * 18. * ui.input(|i| i.stable_dt.min(0.05)),
                        ));
                        ui.ctx().request_repaint();
                    }
                }
                for (index, block) in list.iter().enumerate() {
                    let mut bounds = Rect::NOTHING;
                    let group = block.name;
                    let mut sibling = None;
                    if let Some(name) = group {
                        let header = self.group_row(ui, scene, name, &block.members);
                        bounds = header.rect;
                        group_focus |= header.has_focus();
                    }
                    if !group.is_some_and(|name| self.collapsed.contains(name)) {
                        for &i in &block.members {
                            let l = &scene.layers[i];
                            let mut b = row(ui, 39.);
                            bounds = bounds.union(b);
                            if pointer.is_some_and(|p| b.expand(2.).contains(p)) {
                                sibling = Some((b, i));
                            }
                            if group.is_some() {
                                b.min.x += 12.;
                            }
                            let selected = self.selection.contains(&i);
                            let action = ui
                                .interact(
                                    b,
                                    ui.scope_id().with(("stack-item", i)),
                                    Sense::click_and_drag(),
                                )
                                .on_hover_cursor(CursorIcon::Grab);
                            action.widget_info(|| {
                                WidgetInfo::selected(Role::Button, true, selected, &l.name)
                            });
                            if action.drag_started() && !selected {
                                self.select(scene, i, false);
                            }
                            if action.drag_started() {
                                action.dnd_set_drag_payload(DraggedLayers(self.selection.clone()));
                            }
                            highlight(ui, &action, selected, 8);
                            let c = if selected { BLUE } else { DIM };
                            icon(
                                ui.painter(),
                                b.left_center() + vec2(20., 0.),
                                layer_icon(l.kind),
                                c,
                            );
                            let mut name = split(
                                ui,
                                b.with_min_x(b.left() + 39.).shrink2(vec2(1., 5.)),
                                ("layer", i),
                            );
                            name.horizontal_centered(|ui| {
                                ui.add(
                                    Label::new(RichText::new(&l.name).color(if selected {
                                        BLUE
                                    } else {
                                        TEXT
                                    }))
                                    .truncate()
                                    .selectable(false)
                                    .sense(Sense::hover()),
                                );
                            });
                            if action.on_hover_text(&l.name).clicked() {
                                self.select(
                                    scene,
                                    i,
                                    ui.input(|i| i.modifiers.command || i.modifiers.shift),
                                );
                            }
                        }
                    }
                    if let Some(src) = &drag
                        && let Some(pos) = pointer
                        && ui.clip_rect().contains(pos)
                        && (bounds.expand(2.).contains(pos)
                            || (index + 1 == list.len() && pos.y > bounds.bottom()))
                    {
                        let (target, first, last) =
                            if block.members.iter().any(|i| src.0.contains(i)) {
                                let Some((b, i)) = sibling else { continue };
                                if src.0.contains(&i) {
                                    continue;
                                }
                                (b, i, i)
                            } else {
                                (bounds, block.members[0], *block.members.last().unwrap())
                            };
                        let after = if group.is_some()
                            && target == bounds
                            && pos.y < bounds.top() + GROUP_HEIGHT
                        {
                            pos.y > bounds.top() + GROUP_HEIGHT / 2.
                        } else {
                            pos.y > target.center().y
                        };
                        let y = if after { target.bottom() } else { target.top() };
                        ui.painter().hline(target.x_range(), y, (2., BLUE));
                        if ui.input(|i| i.pointer.any_released()) {
                            dropped = Some((src.clone(), if after { last + 1 } else { first }));
                        }
                    }
                }
                if scene.layers.is_empty() {
                    sub(ui, "Add media, text or a live reading to begin.");
                }
            });
        crate::glass::scroll_edges(ui, panel, &rows);
        let slots = neighbors(&list, &self.selection);
        let target = if let Some((src, slot)) = dropped {
            self.selection = src.0.clone();
            Some(slot)
        } else if (group_focus || ui.memory(|m| m.focused().is_none()))
            && !Popup::is_any_open(ui.ctx())
        {
            [Key::ArrowUp, Key::ArrowDown]
                .into_iter()
                .zip(slots)
                .find_map(|(key, slot)| {
                    slot.filter(|_| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)))
                })
        } else {
            None
        };
        if let Some(slot) = target {
            self.selection = move_layers(&mut scene.layers, &self.selection, slot);
            ui.ctx().request_repaint();
            return neighbors(&blocks(&scene.layers), &self.selection);
        }
        slots
    }
}
