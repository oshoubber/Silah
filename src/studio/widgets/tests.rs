use super::*;

#[test]
fn opacity_drag_reuses_the_widget_texture() {
    let ctx = Context::default();
    let mut editor = Editor::default();
    let mut spec = Design::new(PULSE, 3);
    let mut previous = None;
    for opacity in [100, 41, 0, 84] {
        spec.widget_opacity = opacity;
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let r = Rect::from_min_size(pos2(10., 10.), vec2(90., 302.));
            editor.paint(
                ui.painter(),
                0,
                r,
                &spec,
                "Segoe UI Bold",
                &Snapshot::default(),
            );
        });
        let id = editor.textures[&0].texture.id();
        if let Some(old) = previous {
            assert_eq!(old, id);
        }
        previous = Some(id);
        let tint = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Mesh(mesh) if mesh.texture_id == id => Some(mesh.vertices[0].color),
            _ => None,
        });
        assert_eq!(
            tint,
            (opacity > 0).then(|| Color32::from_white_alpha(spec.alpha()))
        );
        out.textures_delta.clear();
    }
}

#[test]
fn gallery_inserts_and_edits_one_undoable_layer() {
    let ctx = Context::default();
    theme(&ctx);
    let mut editor = Studio::default();
    let mut cfg = Settings::default();
    let mut frame = |click: Option<Pos2>, find: &str| {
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
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(980., 650.))),
                ..Default::default()
            },
            |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    editor.ui(
                        ui,
                        &mut cfg,
                        &Snapshot::default(),
                        true,
                        false,
                        &mut String::new(),
                    );
                });
            },
        );
        out.textures_delta.clear();
        let pos = out
            .shapes
            .iter()
            .rev()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == find => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            });
        (
            pos,
            cfg.state
                .display_composition
                .layers
                .first()
                .and_then(|l| l.widget.clone()),
        )
    };
    let mut click = |name: &str| {
        frame(None, "");
        let at = frame(None, name)
            .0
            .unwrap_or_else(|| panic!("Missing {name}"));
        frame(Some(at), "").1
    };
    click("Add layer");
    click("Widgets");
    click("Pair");
    let pair = click("Orbit").unwrap();
    assert_eq!((pair.style, pair.slots.len()), (ORBIT, 2));
    let row = click("Row").unwrap();
    assert_eq!(row.layout, 1);
    let style = click("Pulse").unwrap();
    assert_eq!(style.style, PULSE);
    assert_eq!(click("Undo").unwrap(), row);
    assert_eq!(click("Redo").unwrap(), style);
    click("Add layer");
    click("Widgets");
    click("Single");
    assert_eq!(click("Relic").unwrap().slots.len(), 1);
    let expanded = click("+ Add").unwrap();
    assert_eq!(expanded.slots.len(), 2);
    assert_eq!(expanded.slots[1].sensor, 1);
    assert_eq!(click("Undo").unwrap().slots.len(), 1);
    assert_eq!(click("Undo").unwrap(), style);
    click("Add layer");
    click("Widgets");
    click("Clocks");
    click("Vertical");
    let clock = click("Halo").unwrap();
    assert_eq!((clock.style, clock.layout, clock.slots.len()), (HALO, 1, 1));
    assert!(click("24 hour").unwrap().clock_24h);
    assert_eq!(click("Horizontal").unwrap().layout, 0);
    assert_eq!(click("Crest").unwrap().style, CREST);
}

#[test]
fn widget_save_dialog_keeps_the_template_independent_of_later_edits() {
    let ctx = Context::default();
    theme(&ctx);
    let mut editor = Studio::default();
    let mut scene = Scene {
        layers: vec![Layer::new_widget(Design::new(PULSE, 3))],
        ..Default::default()
    };
    editor.selection.insert(0);
    editor.widgets.save = Some("My readings".into());
    let mut library = vec![];
    let mut dialog = |click: Option<Pos2>| {
        let mut input = RawInput::default();
        if let Some(pos) = click {
            input.events.push(Event::PointerMoved(pos));
            for pressed in [true, false] {
                input.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        let mut out = ctx.run_ui(input, |ui| {
            editor.widget_dialog(ui.ctx(), &mut scene, &mut library, &Snapshot::default())
        });
        out.textures_delta.clear();
        out.shapes.iter().find_map(|shape| match &shape.shape {
            Shape::Text(t) if t.galley.text() == "Save widget" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
    };
    dialog(None);
    let save = dialog(None).unwrap();
    dialog(Some(save));
    assert!(!editor.widget_modal_open());
    assert_eq!(library.len(), 1);
    scene.layers[0].widget.as_mut().unwrap().seconds = 15;
    editor.insert_widget(&mut scene, library[0].clone());
    assert_eq!(scene.layers[0].name, "My readings");
    assert_eq!(scene.layers[0].widget.as_ref().unwrap().seconds, 30);
    assert_eq!(scene.layers[1].widget.as_ref().unwrap().seconds, 15);
}

#[test]
fn templates_recreate_groups_and_split_preserves_each_reading() {
    let mut editor = Studio::default();
    let mut scene = Scene {
        layers: vec![Layer::new_widget(Design::new(RELIC, 3))],
        ..Default::default()
    };
    editor.separate_widget(&mut scene, 0);
    assert_eq!(scene.layers.len(), 3);
    for (i, l) in scene.layers.iter().enumerate() {
        assert!(l.live());
        assert_eq!(
            l.widget.as_ref().unwrap().slots,
            [Slot::new(i as u8, RELIC)]
        );
        if i > 0 {
            assert!(l.y + 1. >= scene.layers[i - 1].y + scene.layers[i - 1].height);
        }
    }
    let template = WidgetTemplate {
        name: "Temperatures".into(),
        scene: scene.clone(),
    };
    editor.insert_widget(&mut scene, template.clone());
    editor.insert_widget(&mut scene, template);
    assert_eq!(editor.selection, BTreeSet::from([0, 1, 2]));
    assert_eq!(
        scene.layers[2].group_name.as_deref(),
        Some("Temperatures 2")
    );
    assert_eq!(scene.layers[3].group_name.as_deref(), Some("Temperatures"));
    assert_eq!(
        scene
            .layers
            .iter()
            .map(|l| &l.name)
            .collect::<BTreeSet<_>>()
            .len(),
        9
    );
}

#[test]
fn widgets_fit_every_layout_and_scale_proportionally() {
    for style in RELIC..=PULSE {
        for count in 1..=MAX_SLOTS {
            for layout in 0..=2 {
                let mut w = Design::new(style, count);
                w.layout = layout;
                w.gap = 48;
                w.scale = 20.;
                let mut l = Layer::new_widget(w);
                l.keep_widget_visible();
                assert!(l.x + l.width <= 2288. && l.y + l.height <= 1080.);
                let old = vec2(l.width, l.height);
                if l.widget.as_ref().unwrap().scale > 1.6 {
                    Resize {
                        index: 0,
                        size: old,
                        font: 0.,
                        vertical: false,
                    }
                    .apply(&mut l, -old * 0.5, false);
                    assert!(
                        (l.width - old.x * 0.5).abs() <= 1. && (l.height - old.y * 0.5).abs() <= 1.
                    );
                }
                assert!(zoom_at(&mut l, None, Vec2::ZERO, -1.));
            }
        }
    }
}
