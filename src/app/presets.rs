use super::*;
use crate::studio::menu_frame;

#[derive(Default)]
pub(super) struct Picker {
    edit: Option<Edit>,
    name: String,
    focus: bool,
}

#[derive(Clone, Copy)]
enum Edit {
    Create,
    Rename,
    Delete,
}

impl App {
    pub(super) fn preset_picker(&mut self, ui: &mut Ui) {
        let id = ui.scope_id().with("display-presets");
        let selected = self.cfg.selected_preset();
        let name = selected.map_or("Choose…", |i| self.cfg.display_presets[i].name.as_str());
        let r = Rect::from_min_size(pos2(234., 90.), vec2(202., 34.));
        let anchor = hit(ui, r, id, &format!("Display preset, {name}"), false);
        if anchor.clicked() {
            self.presets = Picker::default();
            Popup::toggle_id(ui.ctx(), id);
        }
        let open = Popup::is_id_open(ui.ctx(), id);
        ui.painter().rect_filled(r, 10, FIELD);
        highlight(ui, &anchor, open, 10);
        let p = ui.painter();
        text(p, r.left_center() + vec2(11., 0.), "Preset", 13., DIM);
        text(
            &p.with_clip_rect(r.with_max_x(r.right() - 28.)),
            r.left_center() + vec2(62., 0.),
            name,
            14.,
            TEXT,
        );
        let at = r.right_center() - vec2(15., 0.);
        let d = 2. - 4. * motion(ui, id.with("expanded"), open);
        p.add(Shape::line(
            vec![at + vec2(-4., -d), at + vec2(0., d), at + vec2(4., -d)],
            (1.5, DIM.lerp_to_gamma(BLUE, hover(ui, &anchor))),
        ));
        if !open {
            return;
        }
        Popup::from_response(&anchor)
            .id(id)
            .open_memory(None)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .align(RectAlign::BOTTOM_START)
            .gap(6.)
            .width(302.)
            .frame(menu_frame())
            .show(|ui| {
                ui.set_width(284.);
                if let Some(edit) = self.presets.edit {
                    self.edit_preset(ui, edit, selected);
                    return;
                }
                section(ui, "Display presets");
                ui.add_space(3.);
                if self.cfg.display_presets.is_empty() {
                    sub(ui, "Save this canvas to reuse it in any profile.");
                } else {
                    let mut picked = None;
                    ScrollArea::vertical()
                        .max_height(220.)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (index, preset) in self.cfg.display_presets.iter().enumerate() {
                                let title = &preset.name;
                                let r = row(ui, 31.);
                                let active = selected == Some(index);
                                let res = hit(ui, r, ("preset", index), title, active);
                                highlight(ui, &res, active, 8);
                                text(
                                    &ui.painter()
                                        .with_clip_rect(r.shrink(3.).intersect(ui.clip_rect())),
                                    r.left_center() + vec2(10., 0.),
                                    title,
                                    14.,
                                    if active { BLUE } else { TEXT },
                                );
                                if res.clicked() {
                                    picked = Some(index);
                                }
                            }
                        });
                    if let Some(choice) = picked {
                        if Some(choice) != selected {
                            self.cfg.select_preset(choice);
                            self.studio.reset();
                        }
                        ui.close();
                        return;
                    }
                    ui.separator();
                }
                if button(ui, "+  Save as preset")
                    .on_hover_text("Create a shared layout from this canvas")
                    .clicked()
                {
                    self.presets.edit = Some(Edit::Create);
                    self.presets.name.clear();
                    self.presets.focus = true;
                }
                if let Some(i) = selected {
                    ui.horizontal(|ui| {
                        if button(ui, "Rename").clicked() {
                            self.presets.edit = Some(Edit::Rename);
                            self.presets
                                .name
                                .clone_from(&self.cfg.display_presets[i].name);
                            self.presets.focus = true;
                        }
                        if button(ui, "Delete").clicked() {
                            self.presets.edit = Some(Edit::Delete);
                        }
                    });
                }
            });
    }

    fn edit_preset(&mut self, ui: &mut Ui, edit: Edit, selected: Option<usize>) {
        let mut cancel = false;
        if matches!(edit, Edit::Delete) {
            if selected.is_none() {
                ui.close();
                return;
            }
            section(ui, "Delete this preset?");
            if let Some(previous) = self.cfg.previous_preset() {
                sub(
                    ui,
                    format!("The canvas will return to “{}”.", previous.name),
                );
            } else {
                sub(ui, "The current layout will stay on the canvas.");
            }
            ui.horizontal(|ui| {
                if button(ui, "Delete preset").clicked() {
                    self.cfg.delete_selected_preset();
                    self.studio.reset();
                    ui.close();
                }
                cancel = button(ui, "Cancel").clicked();
            });
        } else {
            let rename = matches!(edit, Edit::Rename);
            section(
                ui,
                if rename {
                    "Rename preset"
                } else {
                    "Save canvas as preset"
                },
            );
            let input = ui.add(
                TextEdit::singleline(&mut self.presets.name)
                    .char_limit(32)
                    .hint_text("Preset name")
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.presets.focus) {
                input.request_focus();
            }
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let name = self.presets.name.trim();
            let duplicate = self.cfg.display_presets.iter().enumerate().any(|(i, p)| {
                (!rename || Some(i) != selected) && p.name.to_lowercase() == name.to_lowercase()
            });
            if duplicate {
                sub(ui, "Choose a different name.");
            }
            let valid = !name.is_empty() && !duplicate;
            ui.horizontal(|ui| {
                if (enabled_button(ui, if rename { "Rename" } else { "Create preset" }, valid)
                    .clicked()
                    || enter)
                    && valid
                {
                    if rename {
                        if let Some(i) = selected {
                            self.cfg.display_presets[i].name = name.into();
                        }
                    } else {
                        self.cfg.create_preset(name.into());
                        self.status
                            .flash("Preset created. Save to keep it with this profile.");
                    }
                    ui.close();
                }
                cancel = button(ui, "Cancel").clicked();
            });
        }
        if cancel {
            self.presets.edit = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_new_preset_returns_to_black_holes_after_reload() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        let original = app.cfg.state.display_composition.clone();
        app.cfg.create_preset("Black Holes".into());
        app.save_changes(&ctx);
        app.cfg.state.display_composition.layers[0].text = "New design".into();
        app.cfg.create_preset("Experiment".into());
        app.save_changes(&ctx);
        let dir = std::env::temp_dir().join(format!("silah-delete-preset-{}", std::process::id()));
        save(&dir, &app.saved).unwrap();
        let (mut cfg, warning) = load(&dir);
        std::fs::remove_file(dir.join("rust.json")).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert!(warning.is_empty());
        assert_eq!(cfg.previous_preset().unwrap().name, "Black Holes");
        cfg.delete_selected_preset();
        assert_eq!(cfg.selected_preset(), Some(0));
        assert_eq!(cfg.display_presets[0].name, "Black Holes");
        assert_eq!(cfg.state.display_composition, original);
        assert_eq!(
            cfg.profiles[0].state.display_composition.layers[0].text,
            "New design"
        );
        assert!(cfg.state.display_preset_history.is_empty());
        cfg.delete_selected_preset();
        assert_eq!(cfg.selected_preset(), None);
        assert_eq!(cfg.state.display_composition, original);
    }

    #[test]
    fn deletion_follows_recent_selections_even_after_edits_or_renames() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        app.cfg.create_preset("First".into());
        app.cfg.create_preset("Second".into());
        app.cfg.create_preset("Third".into());
        app.cfg.select_preset(0);
        app.cfg.state.display_composition.layers.clear();
        app.save_changes(&ctx);
        app.cfg.create_preset("Fourth".into());
        app.cfg.display_presets[0].name = "Renamed".into();
        assert!(app.commit(&ctx, &app.cfg.clone(), Commit::Display));
        assert_eq!(app.saved.previous_preset().unwrap().name, "Renamed");
        app.cfg.delete_selected_preset();
        assert_eq!(app.cfg.selected_preset(), Some(0));
        assert!(!app.cfg.state.display_composition.layers.is_empty());
        app.cfg.delete_selected_preset();
        assert_eq!(
            app.cfg.display_presets[app.cfg.selected_preset().unwrap()].name,
            "Third"
        );
        app.cfg.delete_selected_preset();
        assert_eq!(
            app.cfg.display_presets[app.cfg.selected_preset().unwrap()].name,
            "Second"
        );
    }

    #[test]
    fn preset_choice_round_trips_per_profile_and_keeps_custom_work() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        let mut other = app.cfg.profiles[0].clone();
        other.id = "night".into();
        other.state.screen_brightness = 18;
        app.cfg.profiles.push(other);
        let original = app.cfg.state.display_composition.clone();
        app.cfg.create_preset("Readings".into());
        app.save_changes(&ctx);
        app.switch_profile(&ctx, 1);
        app.cfg.state.display_composition.layers[0].text = "Night".into();
        let custom = app.cfg.state.display_composition.clone();
        app.cfg.select_preset(0);
        assert_eq!(app.cfg.state.screen_brightness, 18);
        assert_eq!(app.cfg.state.display_composition, original);
        let mut out = ctx.run_ui(
            RawInput {
                events: vec![Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |ui| {
                app.studio
                    .ui(ui, &mut app.cfg.state, &app.data, true, &mut String::new());
            },
        );
        out.textures_delta.clear();
        assert_eq!(app.cfg.state.display_composition, custom);
        app.cfg.create_preset("Night".into());
        app.save_changes(&ctx);
        let dir = std::env::temp_dir().join(format!("silah-presets-{}", std::process::id()));
        save(&dir, &app.saved).unwrap();
        let (loaded, error) = load(&dir);
        assert_eq!(error, "");
        assert_eq!(loaded.selected_preset(), Some(1));
        assert_eq!(loaded.profiles[1].state, loaded.state);
        std::fs::remove_file(dir.join("rust.json")).unwrap();
        std::fs::remove_dir(dir).unwrap();
        app.cfg = loaded;
        app.switch_profile(&ctx, 0);
        assert_eq!(app.cfg.selected_preset(), Some(0));
        assert_eq!(app.cfg.state.display_composition, original);
        app.cfg.display_presets[0].name = "Day".into();
        app.cfg.select_preset(1);
        app.restore();
        assert_eq!(app.cfg.selected_preset(), Some(0));
        app.switch_profile(&ctx, 1);
        assert_eq!(app.cfg.selected_preset(), Some(1));
        app.cfg.state.display_composition.layers[0].text = "Edited".into();
        app.save_changes(&ctx);
        assert_eq!(app.cfg.selected_preset(), None);
        assert_eq!(app.saved.display_presets[1].scene, custom);
        app.cfg.display_presets.remove(0);
        app.save_changes(&ctx);
        app.switch_profile(&ctx, 0);
        assert_eq!(app.cfg.selected_preset(), None);
        assert_eq!(app.cfg.state.display_composition, original);
    }

    #[test]
    fn sending_a_preset_does_not_save_pending_cooling_or_replace_the_profile() {
        let mut app = App::new(true, None);
        let before = app.saved.clone();
        app.cfg.state.automatic_cooling = !before.state.automatic_cooling;
        app.cfg.create_preset("Daily".into());
        assert!(app.commit(&Context::default(), &app.cfg.clone(), Commit::Display));
        assert_eq!(app.saved.selected_preset(), Some(0));
        assert_eq!(app.saved.profiles, before.profiles);
        assert_eq!(
            app.saved.state.automatic_cooling,
            before.state.automatic_cooling
        );
    }

    #[test]
    fn popup_creates_and_switches_presets_at_compact_width() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        theme(&ctx);
        app.tab = 3;
        app.cfg.create_preset("Day".into());
        app.cfg.state.custom_display = Some(app.cfg.state.display_composition.clone());
        app.cfg.state.display_composition.layers.clear();
        let mut render = |click: Option<Pos2>, input: &str, label: &str| {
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
            if !input.is_empty() {
                events.push(Event::Text(input.into()));
            }
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(980., 650.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::no_frame().show(ui, |ui| app.preset_picker(ui));
                },
            );
            out.textures_delta.clear();
            out.shapes.iter().find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
        };
        let anchor = render(None, "", "Preset").unwrap();
        render(Some(anchor), "", "");
        assert!(render(None, "", "Custom").is_none());
        let add = render(None, "", "+  Save as preset").unwrap();
        render(Some(add), "", "");
        render(None, "", "");
        render(None, "Night", "");
        let create = render(None, "", "Create preset").unwrap();
        render(Some(create), "", "");
        assert!(render(None, "", "Night").is_some());
        render(Some(anchor), "", "");
        let day = render(None, "", "Day").unwrap();
        render(Some(day), "", "");
        assert!(render(None, "", "Day").is_some());
        render(Some(anchor), "", "");
        assert!(render(None, "", "Custom").is_none());
        let delete = render(None, "", "Delete").unwrap();
        render(Some(delete), "", "");
        let confirm = render(None, "", "Delete preset").unwrap();
        render(Some(confirm), "", "");
        assert!(render(None, "", "Night").is_some());
        assert_eq!(app.cfg.display_presets.len(), 1);
        assert_eq!(app.cfg.selected_preset(), Some(0));
        assert!(app.cfg.state.display_composition.layers.is_empty());
    }
}
