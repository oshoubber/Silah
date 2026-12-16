use super::*;
const GROUP_HEIGHT: f32 = 34.;

struct DraggedLayers {
    indices: BTreeSet<usize>,
    header: bool,
}

struct DropSlot<'a> {
    index: usize,
    group: Option<&'a str>,
    line: [Pos2; 2],
}

fn drop_slot<'a>(
    drag: &DraggedLayers,
    block: &Block<'a>,
    bounds: Rect,
    sibling: Option<(Rect, usize)>,
    pos: Pos2,
) -> Option<DropSlot<'a>> {
    let first = block.members[0];
    let last = *block.members.last()?;
    let header = pos.y < bounds.top() + GROUP_HEIGHT;
    // A group's interior accepts layers. Its outer edges and left gutter
    // remain available for dropping before or after the whole group.
    let join = block.name.filter(|_| {
        !drag.header
            && pos.y > bounds.top() + 5.
            && pos.y < bounds.bottom() - 5.
            && (header || pos.x >= bounds.left() + 12.)
    });
    let (index, y) = if join.is_some() {
        if let Some((rect, i)) = sibling.filter(|_| !header) {
            if drag.indices.contains(&i) {
                return None;
            }
            if pos.y > rect.center().y {
                (i + 1, rect.bottom())
            } else {
                (i, rect.top())
            }
        } else {
            (first, bounds.top() + GROUP_HEIGHT)
        }
    } else {
        if (drag.header || block.name.is_none()) && drag.indices.contains(&first) {
            return None;
        }
        let middle = if block.name.is_some() && header {
            bounds.top() + GROUP_HEIGHT * 0.5
        } else {
            bounds.center().y
        };
        if pos.y > middle {
            (last + 1, bounds.bottom())
        } else {
            (first, bounds.top())
        }
    };
    let left = bounds.left() + if join.is_some() { 12. } else { 0. };
    Some(DropSlot {
        index,
        group: join,
        line: [pos2(left, y), pos2(bounds.right(), y)],
    })
}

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

// Match the layer hierarchy even for older scenes with interleaved groups.
// A moving child can align to the rest of its group without targeting itself.
pub(super) fn guide_bounds(
    layers: &[Layer],
    selection: &BTreeSet<usize>,
    bounds: impl Fn(usize, &Layer) -> Rect,
) -> Vec<Rect> {
    blocks(layers)
        .into_iter()
        .filter_map(|block| {
            block
                .members
                .into_iter()
                .filter(|i| !selection.contains(i) && layers[*i].kind != 7)
                .map(|i| bounds(i, &layers[i]))
                .reduce(Rect::union)
        })
        .collect()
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

fn next_group(used: &BTreeSet<String>) -> String {
    (1..)
        .map(|n| format!("Group {n}"))
        .find(|name| !used.contains(name))
        .unwrap()
}

impl Studio {
    fn selected_group<'a>(&self, scene: &'a Scene) -> Option<&'a str> {
        let name = scene.layers[*self.selection.first()?]
            .group_name
            .as_deref()?;
        (!name.is_empty()
            && scene.layers.iter().enumerate().all(|(i, l)| {
                self.selection.contains(&i) == (l.group_name.as_deref() == Some(name))
            }))
        .then_some(name)
    }

    pub(super) fn group_inspector(&mut self, ui: &mut Ui, scene: &mut Scene) -> bool {
        let Some(name) = self.selected_group(scene) else {
            self.group_edit = None;
            return false;
        };
        if self.group_edit.as_ref().is_none_or(|(old, _)| old != name) {
            self.group_edit = Some((name.to_owned(), name.to_owned()));
        }
        let (_, draft) = self.group_edit.as_mut().unwrap();
        sub(ui, "Group name");
        let field = ui.add(
            TextEdit::singleline(draft)
                .char_limit(64)
                .desired_width(ui.available_width() - 12.),
        );
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            name.clone_into(draft);
        }
        let candidate = draft.trim();
        let changed = !candidate.is_empty() && candidate != name;
        let conflict = changed
            && scene.layers.iter().any(|l| {
                l.group_name
                    .as_deref()
                    .is_some_and(|g| g != name && g.to_lowercase() == candidate.to_lowercase())
            });
        let valid = changed && !conflict;
        let (rename, ungroup) = ui
            .horizontal_wrapped(|ui| {
                (
                    enabled_button(ui, "Rename", valid).clicked(),
                    button(ui, "Ungroup").clicked(),
                )
            })
            .inner;
        if conflict {
            sub(ui, "Another group already uses that name.");
        }
        if ungroup || (valid && (rename || enter)) {
            let new = (!ungroup).then(|| candidate.to_owned());
            let folded = self.collapsed.remove(name);
            if let Some(n) = &new {
                self.collapsed.remove(n);
                if folded {
                    self.collapsed.insert(n.clone());
                }
            }
            for &i in &self.selection {
                scene.layers[i].group_name.clone_from(&new);
            }
            self.group_edit = None;
            ui.ctx().request_repaint();
        }
        true
    }

    pub(super) fn duplicate_selection(&mut self, scene: &mut Scene) {
        let mut used: BTreeSet<_> = scene
            .layers
            .iter()
            .filter_map(|l| l.group_name.clone())
            .collect();
        let mut groups = BTreeMap::new();
        for block in blocks(&scene.layers) {
            if let Some(name) = block.name
                && block.members.iter().all(|i| self.selection.contains(i))
            {
                let copy = if layer_base(name) == "Group" {
                    next_group(&used)
                } else {
                    numbered_copy(name, &mut used)
                };
                self.collapsed.remove(&copy);
                used.insert(copy.clone());
                groups.insert(name, copy);
            }
        }
        let mut names = scene.layers.iter().map(|l| l.name.clone()).collect();
        let copies: Vec<_> = self
            .selection
            .iter()
            .map(|&i| {
                let mut layer = scene.layers[i].clone();
                layer.x += 32.;
                layer.y += 32.;
                layer.group_name = layer
                    .group_name
                    .as_deref()
                    .and_then(|n| groups.get(n))
                    .cloned();
                layer.name = numbered_copy(&layer.name, &mut names);
                layer
            })
            .collect();
        self.selection = (0..copies.len()).collect();
        scene.layers.splice(0..0, copies);
    }

    pub(super) fn group_selection(&mut self, scene: &mut Scene) {
        let used: BTreeSet<_> = scene
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.selection.contains(i))
            .filter_map(|(_, l)| l.group_name.clone())
            .collect();
        let name = next_group(&used);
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
        if header.clicked() && ui.input(|i| i.modifiers.shift) {
            self.toggle_group(scene, name);
        } else if header.clicked() {
            self.select_group(scene, name);
            if !self.collapsed.remove(name) {
                self.collapsed.insert(name.to_owned());
            }
        }
        if header.drag_started() {
            if !members.iter().all(|i| self.selection.contains(i)) {
                self.select_group(scene, name);
            }
            header.dnd_set_drag_payload(DraggedLayers {
                indices: self.selection.clone(),
                header: true,
            });
        }
        let selected = members.iter().all(|i| self.selection.contains(i));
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
        header.on_hover_text(format!(
            "{action} {name}  ·  Drag to reorder  ·  Rename in Inspector"
        ))
    }

    pub(super) fn stack(
        &mut self,
        ui: &mut Ui,
        scene: &mut Scene,
        panel: Rect,
    ) -> [Option<usize>; 2] {
        let list = blocks(&scene.layers);
        let mut dropped = None;
        let mut stack_focus = false;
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
                        stack_focus |= header.has_focus();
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
                            stack_focus |= action.has_focus();
                            action.widget_info(|| {
                                WidgetInfo::selected(Role::Button, true, selected, &l.name)
                            });
                            if action.drag_started() {
                                if !selected || self.selected_group(scene).is_some() {
                                    self.selection = BTreeSet::from([i]);
                                }
                                action.dnd_set_drag_payload(DraggedLayers {
                                    indices: self.selection.clone(),
                                    header: false,
                                });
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
                                self.select(scene, i, ui.input(|i| i.modifiers));
                            }
                        }
                    }
                    let target = drag.as_ref().zip(pointer).and_then(|(src, pos)| {
                        if ui.clip_rect().contains(pos)
                            && (bounds.expand(2.).contains(pos)
                                || (index + 1 == list.len() && pos.y > bounds.bottom()))
                        {
                            drop_slot(src, block, bounds, sibling, pos).map(|slot| (src, slot))
                        } else {
                            None
                        }
                    });
                    if let Some(name) = group {
                        let joining = target
                            .as_ref()
                            .is_some_and(|(_, slot)| slot.group.is_some());
                        let glow = motion(ui, ui.scope_id().with(("drop-group", name)), joining);
                        if glow > 0. {
                            let header = bounds.with_max_y(bounds.top() + GROUP_HEIGHT);
                            ui.painter()
                                .rect_filled(header, 7, BLUE.gamma_multiply(glow * 0.16));
                        }
                    }
                    if let Some((src, slot)) = target {
                        ui.painter().line_segment(slot.line, (2., BLUE));
                        if ui.input(|i| i.pointer.any_released()) {
                            dropped = Some((src.clone(), slot));
                        }
                    }
                }
                if scene.layers.is_empty() {
                    sub(ui, "Add media, text or a live reading to begin.");
                }
            });
        crate::glass::scroll_edges(ui, panel, &rows);
        self.stack_focus = stack_focus;
        if let Some((src, slot)) = dropped {
            let index = slot.index;
            self.selection = src.indices.clone();
            if !src.header {
                let group = slot.group.map(str::to_owned);
                if let Some(name) = &group {
                    self.collapsed.remove(name);
                }
                for &i in &self.selection {
                    scene.layers[i].group_name.clone_from(&group);
                }
            }
            self.selection = move_layers(&mut scene.layers, &self.selection, index);
            ui.ctx().request_repaint();
            return neighbors(&blocks(&scene.layers), &self.selection);
        }
        neighbors(&list, &self.selection)
    }
}
