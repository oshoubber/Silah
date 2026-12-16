use super::*;

#[test]
fn shift_click_moves_two_groups_and_toggles_a_whole_group_off() {
    let originals: Vec<_> = [("A", 100.), ("B", 800.), ("A", 400.), ("B", 1100.)]
        .into_iter()
        .map(|(name, x)| Layer {
            kind: 4,
            group_name: Some(name.into()),
            x,
            y: 100.,
            width: 200.,
            height: 200.,
            ..Default::default()
        })
        .collect();
    let mut app = Canvas::new(originals.clone());
    app.studio.selection.clear();
    app.frame(vec![], Modifiers::NONE);
    let click = |p| vec![Event::PointerMoved(p), pointer(p, true), pointer(p, false)];
    app.frame(click(pos2(100., 100.)), Modifiers::NONE);
    assert_eq!(app.studio.selection, BTreeSet::from([0, 2]));
    app.frame(click(pos2(450., 100.)), Modifiers::SHIFT);
    assert_eq!(app.studio.selection, BTreeSet::from([0, 1, 2, 3]));
    app.press(pos2(450., 100.));
    app.frame(vec![Event::PointerMoved(pos2(460., 105.))], Modifiers::NONE);
    app.frame(vec![pointer(pos2(460., 105.), false)], Modifiers::NONE);
    for (item, before) in app.scene.layers.iter().zip(originals) {
        assert_eq!(item.x, before.x + 20.);
        assert_eq!(item.y, before.y + 10.);
    }
    app.frame(click(pos2(600., 100.)), Modifiers::SHIFT);
    assert_eq!(app.studio.selection, BTreeSet::from([0, 2]));
    app.frame(click(pos2(450., 100.)), Modifiers::COMMAND);
    assert_eq!(app.studio.selection, BTreeSet::from([0, 1, 2]));
}

#[test]
fn guides_ignore_child_centers_and_snap_to_the_whole_group() {
    let shape = |x, y, width, group: Option<&str>| Layer {
        kind: 4,
        x,
        y,
        width,
        height: 60.,
        group_name: group.map(str::to_owned),
        ..Default::default()
    };
    // The two children have centers at 120 and 180 preview points.
    // Their combined bounds are 100..200, so only 150 should attract the drag.
    let mut app = Canvas::new(vec![
        shape(60., 40., 40., None),
        shape(200., 300., 80., Some("Readings")),
        shape(900., 600., 100., None),
        shape(320., 380., 80., Some("Readings")),
    ]);
    let start = outline(&app.frame(vec![], Modifiers::NONE)).center();
    app.press(start);
    for (x, expected) in [(122., 122.), (148., 150.), (178., 178.)] {
        let shapes = app.frame(vec![Event::PointerMoved(pos2(x, 35.))], Modifiers::NONE);
        assert_eq!(outline(&shapes).center(), pos2(expected, 35.));
        let guides: Vec<_> = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, .. }
                    if points[0].x == points[1].x && points[0].x < 200. =>
                {
                    Some(points[0].x)
                }
                _ => None,
            })
            .collect();
        if expected == 150. {
            assert_eq!(guides, [150.]);
        } else {
            assert!(guides.is_empty());
        }
    }
}

#[test]
fn center_guides_use_each_screen_and_the_combined_canvas() {
    for x in [376., 572., 948.] {
        let mut app = Canvas::new(vec![Layer {
            kind: 5,
            x: x * 2. - 140.,
            y: 400.,
            width: 100.,
            height: 100.,
            ..Default::default()
        }]);
        let start = outline(&app.frame(vec![], Modifiers::NONE)).center();
        app.press(start);
        let shapes = app.frame(
            vec![Event::PointerMoved(pos2(x - 3., 272.))],
            Modifiers::NONE,
        );
        assert_eq!(outline(&shapes).center(), pos2(x, 270.));
        let has = |a, b| {
            shapes
                .iter()
                .any(|s| matches!(s,Shape::LineSegment {points,..} if *points==[a,b]))
        };
        assert!(has(pos2(x, 0.), pos2(x, 540.)));
        assert!(has(pos2(0., 270.), pos2(1144., 270.)));
        for step in -2..=6 {
            let pos = pos2(x + step as f32, 271.);
            let shapes = app.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
            let expected = if step <= 4 { x } else { pos.x };
            assert_eq!(outline(&shapes).center(), pos2(expected, 270.));
        }
        app.frame(vec![pointer(pos2(x + 6., 271.), false)], Modifiers::NONE);
        let before = app.scene.layers[0].x;
        app.arrow(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!(app.scene.layers[0].x, before - 1.);
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}

fn inspect(app: &mut Canvas, click: Option<Pos2>, find: &str) -> Option<Pos2> {
    let events = click
        .map(|p| vec![Event::PointerMoved(p), pointer(p, true), pointer(p, false)])
        .unwrap_or_default();
    let mut out = app.ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(250., 640.))),
            events,
            ..Default::default()
        },
        |ui| {
            CentralPanel::no_frame().show(ui, |ui| app.studio.inspector(ui, &mut app.scene));
        },
    );
    out.textures_delta.clear();
    out.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == find => Some(t.pos + t.galley.size() * 0.5),
        _ => None,
    })
}

#[test]
fn changing_a_duplicated_sensor_updates_the_feed_and_keeps_custom_names() {
    let mut app = Canvas::new(vec![Layer {
        kind: 1,
        name: "CPU Temp".into(),
        ..Default::default()
    }]);
    app.studio.duplicate_selection(&mut app.scene);
    app.studio.duplicate_selection(&mut app.scene);
    assert_eq!(app.scene.layers[0].name, "CPU Temp 3");
    let gpu = inspect(&mut app, None, "GPU").unwrap();
    inspect(&mut app, Some(gpu), "");
    let data = Snapshot {
        cpu: Some(55.),
        gpu: Some(42.),
        liquid: Some(26.),
        ..Default::default()
    };
    assert_eq!(app.scene.layers[0].name, "GPU Temp");
    assert_eq!(app.scene.layers[0].label(&data), "42°C");
    assert_eq!(app.scene.layers[1].label(&data), "55°C");
    app.scene.layers[0].name = "Coolant".into();
    let liquid = inspect(&mut app, None, "Liquid").unwrap();
    inspect(&mut app, Some(liquid), "");
    assert_eq!(app.scene.layers[0].label(&data), "26°C");
    assert_eq!(app.scene.layers[0].name, "Coolant");
}

#[test]
fn renaming_a_group_preserves_folding_and_rejects_an_existing_name() {
    let mut app = Canvas::new(
        ["First", "Other", "First"]
            .map(|n| Layer {
                group_name: Some(n.into()),
                ..Default::default()
            })
            .to_vec(),
    );
    app.studio.select_group(&app.scene, "First");
    app.studio.collapsed.insert("First".into());
    app.studio.group_edit = Some(("First".into(), "other".into()));
    let rename = inspect(&mut app, None, "Rename").unwrap();
    inspect(&mut app, Some(rename), "");
    assert_eq!(app.scene.layers[0].group_name.as_deref(), Some("First"));
    app.studio.group_edit = Some(("First".into(), "Readings".into()));
    inspect(&mut app, None, "");
    inspect(&mut app, Some(rename), "");
    assert!(app.studio.collapsed.contains("Readings"));
    assert_eq!(app.scene.layers[0].group_name.as_deref(), Some("Readings"));
    assert_eq!(
        app.scene.layers[2].group_name,
        app.scene.layers[0].group_name
    );
    assert_eq!(app.scene.layers[1].group_name.as_deref(), Some("Other"));
}

#[test]
fn row_drag_joins_open_and_folded_groups() {
    for collapsed in [false, true] {
        let mut app = Canvas::new(
            ["", "Readings", "Readings"]
                .map(|n| Layer {
                    name: if n.is_empty() {
                        "Outside".into()
                    } else {
                        "Member".into()
                    },
                    group_name: (!n.is_empty()).then(|| n.into()),
                    ..Default::default()
                })
                .to_vec(),
        );
        if collapsed {
            app.studio.collapsed.insert("Readings".into());
        }
        let mut frame = |events| {
            let mut out = app.ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let rect = Rect::from_min_size(pos2(20., 20.), vec2(240., 320.));
                    app.studio.stack(
                        &mut split(ui, rect, "stack"),
                        &mut app.scene,
                        rect.expand(14.),
                    );
                },
            );
            out.textures_delta.clear();
        };
        let from = pos2(85., 40.);
        let to = pos2(85., if collapsed { 80. } else { 130. });
        frame(vec![]);
        frame(vec![Event::PointerMoved(from), pointer(from, true)]);
        frame(vec![Event::PointerMoved(from + vec2(0., 9.))]);
        frame(vec![Event::PointerMoved(to)]);
        frame(vec![pointer(to, false)]);
        assert!(!app.studio.collapsed.contains("Readings"));
        assert!(
            app.scene
                .layers
                .iter()
                .all(|l| l.group_name.as_deref() == Some("Readings"))
        );
        let i = *app.studio.selection.first().unwrap();
        assert_eq!(app.scene.layers[i].name, "Outside");
        assert_eq!(i, if collapsed { 0 } else { 1 });
    }
}

struct Canvas {
    ctx: Context,
    studio: Studio,
    scene: Scene,
}

impl Canvas {
    fn new(layers: Vec<Layer>) -> Self {
        let ctx = Context::default();
        theme(&ctx);
        let mut studio = Studio::default();
        studio.selection.insert(0);
        Self {
            ctx,
            studio,
            scene: Scene {
                layers,
                ..Default::default()
            },
        }
    }

    fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) -> Vec<Shape> {
        let input = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1144., 570.))),
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            ui.input_mut(|input| input.modifiers = modifiers);
            CentralPanel::no_frame().show(ui, |ui| {
                self.studio
                    .canvas(ui, &mut self.scene, &Snapshot::default());
            });
        });
        out.textures_delta.clear();
        out.shapes.into_iter().map(|s| s.shape).collect()
    }

    fn press(&mut self, pos: Pos2) {
        self.frame(
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed: true,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ],
            Modifiers::NONE,
        );
    }
    fn arrow(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );
    }
}

fn outline(shapes: &[Shape]) -> Rect {
    shapes
        .iter()
        .find_map(|s| match s {
            Shape::Rect(r) if r.stroke.color == BLUE => Some(r.rect),
            _ => None,
        })
        .unwrap()
}

#[test]
fn shift_can_lock_and_unlock_during_a_single_corner_drag() {
    for kind in [4, 5] {
        let mut app = Canvas::new(vec![Layer {
            kind,
            width: 240.,
            height: 160.,
            ..Default::default()
        }]);
        let start = outline(&app.frame(vec![], Modifiers::NONE)).max;
        app.press(start);
        let moved = Event::PointerMoved(start + vec2(40., 15.));
        let square = outline(&app.frame(vec![moved], Modifiers::SHIFT));
        assert_eq!(square.size(), vec2(160., 160.));
        let free = outline(&app.frame(vec![], Modifiers::NONE));
        assert_eq!(free.size(), vec2(160., 95.));
        assert_eq!(free.min, square.min);
        let smaller = outline(&app.frame(
            vec![Event::PointerMoved(start - vec2(20., 0.))],
            Modifiers::SHIFT,
        ));
        assert_eq!(smaller.size(), vec2(100., 100.));
    }
}

#[test]
fn dragging_a_text_corner_scales_the_glyphs_and_keeps_the_origin() {
    for delta in [vec2(52., 3.), vec2(1., 20.)] {
        let mut app = Canvas::new(vec![Layer {
            text: "CPU long title".into(),
            ..Default::default()
        }]);
        let a = app.frame(vec![], Modifiers::NONE);
        app.press(outline(&a).max);
        let b = app.frame(
            vec![Event::PointerMoved(outline(&a).max + delta)],
            Modifiers::NONE,
        );
        let texture = |shapes: &[Shape]| {
            shapes
                .iter()
                .find_map(|s| match s {
                    Shape::Mesh(m) => Some(m.calc_bounds().size()),
                    _ => None,
                })
                .unwrap()
        };
        assert!(texture(&b).x > texture(&a).x && texture(&b).y > texture(&a).y);
        assert_eq!(outline(&a).min, outline(&b).min);
        assert!(app.scene.layers[0].font_size > Layer::default().font_size);
    }
}

#[test]
fn duplicate_preserves_group_and_arrows_move_only_the_copy() {
    let layers: Vec<_> = [0, 2, 5]
        .into_iter()
        .map(|kind| Layer {
            kind,
            group_name: Some("Group 1".into()),
            ..Default::default()
        })
        .collect();
    let mut app = Canvas::new(layers.clone());
    app.studio.select_group(&app.scene, "Group 1");
    app.studio.duplicate_selection(&mut app.scene);
    assert_eq!(app.studio.selection, BTreeSet::from([0, 1, 2]));
    app.frame(vec![], Modifiers::NONE);
    app.arrow(Key::ArrowRight, Modifiers::NONE);
    app.arrow(Key::ArrowLeft, Modifiers::SHIFT);
    app.arrow(Key::ArrowDown, Modifiers::SHIFT);
    app.arrow(Key::ArrowUp, Modifiers::NONE);
    for (copy, original) in app.scene.layers.iter().zip(&layers) {
        assert_eq!(copy.group_name.as_deref(), Some("Group 2"));
        assert_eq!(copy.kind, original.kind);
        assert_eq!(copy.x, original.x + 32. + 1. - 10.);
        assert_eq!(copy.y, original.y + 32. + 10. - 1.);
    }
    assert_eq!(&app.scene.layers[3..], &layers);
    app.studio.selection = BTreeSet::from([0]);
    app.studio.duplicate_selection(&mut app.scene);
    assert_eq!(app.scene.layers[0].group_name, None);
}

#[test]
fn dragging_over_an_ellipse_draws_center_guides_above_it_and_clears_on_release() {
    let mut app = Canvas::new(vec![
        Layer {
            kind: 4,
            x: 200.,
            y: 200.,
            width: 80.,
            height: 80.,
            ..Default::default()
        },
        Layer {
            kind: 5,
            x: 100.,
            y: 100.,
            width: 400.,
            height: 400.,
            ..Default::default()
        },
    ]);
    let start = outline(&app.frame(vec![], Modifiers::NONE)).center();
    app.press(start);
    let pos = pos2(150., 150.);
    let lines = |shapes: Vec<Shape>| {
        shapes
            .into_iter()
            .filter_map(|s| match s {
                Shape::LineSegment { points, .. }
                    if points[0].x == pos.x || points[0].y == pos.y =>
                {
                    Some(points)
                }
                _ => None,
            })
            .count()
    };
    let near = pos + vec2(-2., 3.);
    let shapes = app.frame(vec![Event::PointerMoved(near)], Modifiers::NONE);
    assert_eq!(outline(&shapes).center(), pos);
    assert_eq!(lines(shapes), 2);
    assert_eq!(
        lines(app.frame(
            vec![Event::PointerButton {
                pos: near,
                pressed: false,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE
            }],
            Modifiers::NONE
        )),
        0
    );
}
