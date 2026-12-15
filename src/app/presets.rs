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
    Duplicate,
    SaveAs,
    Rename,
    Delete,
}

impl Picker {
    fn begin(&mut self, edit: Edit, name: String) {
        self.edit = Some(edit);
        self.name = name;
        self.focus = true;
    }
}

fn copy_name(cfg: &Settings) -> String {
    let base = cfg
        .selected_preset()
        .map_or("Layout", |i| &cfg.display_presets[i].name);
    for number in 1.. {
        let suffix = if number == 1 {
            " copy".to_owned()
        } else {
            format!(" copy {number}")
        };
        let mut name: String = base.chars().take(32 - suffix.len()).collect();
        name.push_str(&suffix);
        if !cfg
            .display_presets
            .iter()
            .any(|p| p.name.to_lowercase() == name.to_lowercase())
        {
            return name;
        }
    }
    unreachable!()
}

impl App {
    // Write just the library and its linked layouts. Saving a preset must not
    // enable a device, send an OLED frame, or persist an unrelated profile edit.
    fn store_presets(&mut self, mut next: Settings, message: String) -> bool {
        let mut stored = self.saved.clone();
        if let Some(i) = stored.selected_preset()
            && !next
                .display_presets
                .iter()
                .any(|p| p.id == stored.display_presets[i].id)
        {
            stored.delete_selected_preset();
        }
        stored.display_presets.clone_from(&next.display_presets);
        if let Some(i) = next.selected_preset() {
            let preset = &next.display_presets[i];
            if let Some(old) = self.cfg.display_presets.iter().find(|p| p.id == preset.id)
                && old.scene != preset.scene
            {
                if stored.state.display_preset_id.as_ref() == Some(&preset.id) {
                    stored.state.display_composition.clone_from(&preset.scene);
                }
                // Leave profile-specific variations and parked drafts alone.
                for state in stored
                    .profiles
                    .iter_mut()
                    .map(|p| &mut p.state)
                    .chain(next.profiles.iter_mut().map(|p| &mut p.state))
                {
                    if state.display_preset_id.as_ref() == Some(&preset.id)
                        && state.display_composition == old.scene
                    {
                        state.display_composition.clone_from(&preset.scene);
                    }
                }
            }
        }
        next.normalize_presets();
        stored.normalize_presets();
        if self.armed || self.demo {
            if !self.demo
                && let Err(e) = save(&self.dir, &stored)
            {
                self.status
                    .error(format!("Could not save display presets. {e}"));
                return false;
            }
            self.saved = stored;
            self.status.flash(message);
        } else {
            self.status
                .flash("Preset changes will be saved when you take control.");
        }
        self.cfg = next;
        true
    }

    fn save_preset(&mut self) {
        let Some(i) = self.cfg.selected_preset() else {
            return;
        };
        let mut next = self.cfg.clone();
        let preset = &mut next.display_presets[i];
        preset.scene.clone_from(&next.state.display_composition);
        let message = format!("Saved preset “{}”", preset.name);
        self.store_presets(next, message);
    }

    fn finish_preset_edit(&mut self, edit: Edit) -> bool {
        let mut next = self.cfg.clone();
        let name = self.presets.name.trim().to_string();
        let message = match edit {
            Edit::Create => {
                next.create_blank_preset(name.clone());
                format!("Created blank preset “{name}”")
            }
            Edit::Duplicate | Edit::SaveAs => {
                next.create_preset(name.clone());
                format!("Saved preset “{name}”")
            }
            Edit::Rename => {
                let Some(i) = next.selected_preset() else {
                    return false;
                };
                next.display_presets[i].name.clone_from(&name);
                format!("Renamed preset to “{name}”")
            }
            Edit::Delete => {
                next.delete_selected_preset();
                "Preset deleted".into()
            }
        };
        if !self.store_presets(next, message) {
            return false;
        }
        if !matches!(edit, Edit::Rename) {
            self.studio.reset();
        }
        true
    }

    pub(super) fn preset_picker(&mut self, ui: &mut Ui) {
        let id = ui.scope_id().with("display-presets");
        let selected = self.cfg.selected_preset();
        let name = selected.map_or("Choose…", |i| self.cfg.display_presets[i].name.as_str());
        section(ui, "Display preset");
        let changed = self.cfg.preset_changed();
        let (anchor, save_clicked) = ui
            .horizontal(|ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 49., 34.), Sense::hover());
                let anchor = hit(ui, r, id, &format!("Display preset, {name}"), false);
                if anchor.clicked() {
                    self.presets = Picker::default();
                    Popup::toggle_id(ui.ctx(), id);
                }
                let open = Popup::is_id_open(ui.ctx(), id);
                ui.painter().rect_filled(r, 9, FIELD);
                highlight(ui, &anchor, open, 9);
                let p = ui.painter();
                text(
                    &p.with_clip_rect(r.with_max_x(r.right() - 28.).intersect(ui.clip_rect())),
                    r.left_center() + vec2(10., 0.),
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
                let hint = if selected.is_some() {
                    format!("Save preset “{name}”")
                } else {
                    "Save this canvas as a preset".into()
                };
                let clicked = preset_save_button(ui, changed)
                    .on_hover_text(hint)
                    .on_disabled_hover_text("Preset is saved")
                    .clicked();
                (anchor, clicked)
            })
            .inner;
        if save_clicked {
            if selected.is_some() {
                self.save_preset();
                Popup::close_id(ui.ctx(), id);
            } else {
                self.presets.begin(Edit::SaveAs, String::new());
                Popup::open_id(ui.ctx(), id);
            }
        }
        if !Popup::is_id_open(ui.ctx(), id) {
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
                if !self.cfg.display_presets.is_empty() {
                    let mut picked = None;
                    ScrollArea::vertical()
                        .max_height(190.)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (index, preset) in self.cfg.display_presets.iter().enumerate() {
                                let r = row(ui, 31.);
                                let active = selected == Some(index);
                                let res = hit(ui, r, ("preset", &preset.id), &preset.name, active);
                                highlight(ui, &res, active, 8);
                                text(
                                    &ui.painter()
                                        .with_clip_rect(r.shrink(3.).intersect(ui.clip_rect())),
                                    r.left_center() + vec2(10., 0.),
                                    &preset.name,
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
                ui.horizontal(|ui| {
                    if button(ui, "+  Create new")
                        .on_hover_text("Start with a blank canvas")
                        .clicked()
                    {
                        self.presets.begin(Edit::Create, String::new());
                    }
                    if button(ui, "Duplicate")
                        .on_hover_text("Copy the current canvas, including edits")
                        .clicked()
                    {
                        self.presets.begin(Edit::Duplicate, copy_name(&self.cfg));
                    }
                });
                if let Some(i) = selected {
                    ui.horizontal(|ui| {
                        if button(ui, "Rename").clicked() {
                            self.presets
                                .begin(Edit::Rename, self.cfg.display_presets[i].name.clone());
                        }
                        if button(ui, "Delete").clicked() {
                            self.presets.edit = Some(Edit::Delete);
                        }
                    });
                }
            });
    }

    fn edit_preset(&mut self, ui: &mut Ui, edit: Edit, selected: Option<usize>) {
        let (title, action) = match edit {
            Edit::Create => ("New blank preset", "Create preset"),
            Edit::Duplicate => ("Duplicate preset", "Duplicate"),
            Edit::SaveAs => ("Save canvas as preset", "Save preset"),
            Edit::Rename => ("Rename preset", "Rename"),
            Edit::Delete => ("Delete this preset?", "Delete preset"),
        };
        section(ui, title);
        let mut enter = false;
        let mut valid = true;
        if matches!(edit, Edit::Delete) {
            if selected.is_none() {
                ui.close();
                return;
            }
            if let Some(previous) = self.cfg.previous_preset() {
                sub(
                    ui,
                    format!("The canvas will return to “{}”.", previous.name),
                );
            } else {
                sub(ui, "The current layout will stay on the canvas.");
            }
        } else {
            let input = ui.add(
                TextEdit::singleline(&mut self.presets.name)
                    .char_limit(32)
                    .hint_text("Preset name")
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.presets.focus) {
                input.request_focus();
            }
            enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let name = self.presets.name.trim();
            let duplicate = self.cfg.display_presets.iter().enumerate().any(|(i, p)| {
                (!matches!(edit, Edit::Rename) || Some(i) != selected)
                    && p.name.to_lowercase() == name.to_lowercase()
            });
            if duplicate {
                sub(ui, "Choose a different name.");
            }
            valid = !name.is_empty() && !duplicate;
        }
        ui.horizontal(|ui| {
            if (enabled_button(ui, action, valid).clicked() || enter)
                && valid
                && self.finish_preset_edit(edit)
            {
                ui.close();
            }
            if button(ui, "Cancel").clicked() {
                self.presets.edit = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_detached_edit_reconnects_to_its_preset_without_replacing_the_canvas() {
        let mut app = App::new(true, None);
        app.cfg.create_preset("Black Holes".into());
        app.save_changes(&Context::default());
        let original = app.cfg.display_presets[0].clone();
        app.cfg.create_preset("New layout".into());
        let state = &mut app.cfg.state;
        state.display_composition.layers.truncate(1);
        state
            .display_preset_history
            .push(state.display_preset_id.take().unwrap());
        let dir = std::env::temp_dir().join(format!("silah-relink-{}", std::process::id()));
        save(&dir, &app.cfg).unwrap();
        let (cfg, warning) = load(&dir);
        std::fs::remove_file(dir.join("rust.json")).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert!(warning.is_empty());
        assert_eq!(cfg.selected_preset(), Some(1));
        assert_eq!(cfg.state.display_composition.layers.len(), 1);
        assert_eq!(cfg.previous_preset(), Some(&original));
        assert_eq!(
            cfg.profiles[0].state.display_preset_id.as_ref(),
            Some(&original.id)
        );
        app.saved = cfg.clone();
        app.cfg = cfg;
        app.cfg.state.display_composition.layers[0].x += 30.;
        app.save_preset();
        assert_eq!(
            app.saved.state.display_composition,
            app.cfg.state.display_composition
        );
        assert_eq!(app.saved.display_presets[0], original);
        assert!(app.finish_preset_edit(Edit::Delete));
        assert_eq!(app.saved.selected_preset(), Some(0));
        assert_eq!(app.saved.state.display_composition, original.scene);
    }

    #[test]
    fn preset_save_writes_only_layouts_and_preserves_profile_selection() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        app.cfg.create_preset("Black Holes".into());
        app.save_changes(&ctx);
        let original = app.cfg.display_presets[0].clone();
        let profile = app.cfg.profiles[0].clone();
        let before = app.live.clone();
        let dir = std::env::temp_dir().join(format!("silah-save-{}", std::process::id()));
        app.dir = dir.clone();
        // Exercise the real settings writer with an isolated temp directory.
        app.demo = false;
        app.armed = true;
        app.cfg.state.automatic_cooling = !before.automatic_cooling;
        app.cfg.state.screen_brightness = 3;
        app.presets.name = "New".into();
        assert!(app.finish_preset_edit(Edit::Create));
        assert!(app.cfg.state.display_composition.layers.is_empty());
        assert_eq!(app.cfg.selected_preset(), Some(1));
        app.cfg
            .state
            .display_composition
            .layers
            .push(Layer::default());
        app.cfg.state.display_composition.layers[0].x += 80.;
        assert_eq!(app.cfg.selected_preset(), Some(1));
        assert!(app.cfg.preset_changed());
        app.save_preset();
        assert!(!app.cfg.preset_changed());
        let (stored, err) = load(&dir);
        assert!(err.is_empty());
        assert_eq!(stored.selected_preset(), Some(0));
        assert_eq!(stored.profiles[0], profile);
        assert_eq!(stored.display_presets[0], original);
        assert_eq!(
            stored.display_presets[1].scene,
            app.cfg.state.display_composition
        );
        assert_eq!(stored.state.screen_brightness, before.screen_brightness);
        assert_eq!(stored.state.automatic_cooling, before.automatic_cooling);
        assert_eq!(app.live, before);
        std::fs::remove_file(dir.join("rust.json")).unwrap();
        std::fs::remove_file(dir.join("rust.bak")).unwrap();
        std::fs::remove_dir(dir).unwrap();
        app.demo = true;
        app.save_changes(&ctx);
        assert_eq!(
            app.saved.profiles[0].state.display_preset_id,
            Some(stored.display_presets[1].id.clone())
        );
        app.cfg.state.display_composition.layers[0].x += 12.;
        app.save_preset();
        assert_eq!(
            app.saved.profiles[0].state.display_composition,
            app.cfg.state.display_composition
        );
        app.cfg.select_preset(0);
        app.cfg.select_preset(1);
        assert_eq!(
            app.cfg.state.display_composition,
            app.saved.display_presets[1].scene
        );
    }

    #[test]
    fn duplicate_includes_edits_but_has_an_independent_identity_and_history() {
        let mut app = App::new(true, None);
        app.cfg.create_preset("Black Holes".into());
        app.save_changes(&Context::default());
        let original = app.cfg.display_presets[0].clone();
        app.cfg.state.display_composition.layers[0].x += 27.;
        let edited = app.cfg.state.display_composition.clone();
        app.presets.name = copy_name(&app.cfg);
        assert_eq!(app.presets.name, "Black Holes copy");
        assert!(app.finish_preset_edit(Edit::Duplicate));
        assert_eq!(app.cfg.selected_preset(), Some(1));
        assert_ne!(app.cfg.display_presets[1].id, original.id);
        assert_eq!(app.cfg.state.display_composition, edited);
        assert_eq!(app.cfg.display_presets[1].scene, edited);
        app.cfg.state.display_composition.layers[0].x += 10.;
        assert_eq!(app.cfg.selected_preset(), Some(1));
        app.save_preset();
        assert_eq!(app.saved.display_presets[0], original);
        assert_ne!(app.saved.display_presets[1].scene, edited);
        assert!(app.finish_preset_edit(Edit::Delete));
        assert_eq!(app.cfg.selected_preset(), Some(0));
        assert_eq!(app.cfg.state.display_composition, original.scene);
    }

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
        assert_eq!(app.cfg.selected_preset(), Some(1));
        assert!(app.cfg.preset_changed());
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
        app.cfg.state.custom_display = Some(app.cfg.state.display_composition.clone());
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
                    CentralPanel::no_frame().show(ui, |ui| {
                        let rect = Rect::from_min_size(pos2(180., 155.), vec2(246., 68.));
                        app.preset_picker(&mut split(ui, rect, "display-preset"));
                    });
                },
            );
            out.textures_delta.clear();
            out.shapes.iter().find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
        };
        let choose = render(None, "", "Choose…").unwrap();
        render(Some(pos2(405., choose.y)), "", "");
        assert!(render(None, "", "Save canvas as preset").is_some());
        render(None, "Day", "");
        let save = render(None, "", "Save preset").unwrap();
        render(Some(save), "", "");
        let anchor = render(None, "", "Day").unwrap();
        render(Some(anchor), "", "");
        assert!(render(None, "", "Custom").is_none());
        let add = render(None, "", "+  Create new").unwrap();
        render(Some(add), "", "");
        render(None, "", "");
        render(None, "Night", "");
        let create = render(None, "", "Create preset").unwrap();
        render(Some(create), "", "");
        assert!(render(None, "", "Night").is_some());
        render(Some(anchor), "", "");
        assert!(render(None, "", "Duplicate").is_some());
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
