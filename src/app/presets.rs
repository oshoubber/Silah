use super::*;
use crate::studio::menu_frame;
mod gallery;

#[derive(Default)]
pub(super) struct Picker {
    pub(super) open: bool,
    gallery: gallery::Gallery,
    edit: Option<Edit>,
    name: String,
    focus: bool,
    rotation_check: Option<Instant>,
    interval: Option<[u16; 2]>,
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
        self.open = true;
        self.edit = Some(edit);
        self.name = name;
        self.focus = true;
    }
}

fn copy_name(cfg: &Settings) -> String {
    let base = cfg
        .selected_preset()
        .map_or("Layout", |i| &cfg.display_presets[i].name);
    let base = layer_base(base);
    for number in 2.. {
        let suffix = format!(" {number}");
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
    pub(super) fn queue_layout(&mut self) {
        let state = &self.cfg.state;
        let saved = &self.saved.state;
        let dirty = (self.armed || self.demo)
            && !self.data.blocked
            && (state.display_composition != saved.display_composition
                || state.display_preset_id != saved.display_preset_id);
        self.layout_due = dirty.then(|| Instant::now() + Duration::from_millis(300));
    }

    // Restore the canvas on sign-in without overwriting a named preset or
    // profile. Picture controls are part of the draft just like layer edits.
    pub(super) fn flush_layout(&mut self) {
        if self.layout_due.take().is_none() || self.data.blocked || !(self.armed || self.demo) {
            return;
        }
        let mut stored = self.saved.clone();
        stored.state.copy_layout(&self.cfg.state);
        if !self.demo
            && let Err(error) = save(&self.dir, &stored)
        {
            self.status
                .error(format!("Could not remember the display layout. {error}"));
            return;
        }
        self.saved = stored;
    }

    fn switch_display(&mut self, ctx: &Context, index: usize) {
        let mut next = self.cfg.clone();
        next.select_preset(index);
        next.rotation.restart(Rotation::now());
        if (self.armed || self.demo) && !self.data.blocked {
            if !self.commit(ctx, &next, Commit::Display) {
                return;
            }
            if !self.demo && next.state.display_enabled && next.state.screen_brightness != 0 {
                self.status.expect_display();
            }
        }
        if self.tab == 3 && self.presets.open {
            self.studio.preset_change(&self.cfg, &next);
        } else {
            // Dashboard and scheduled rotation do not create editor actions.
            self.studio.reset();
        }
        self.cfg = next;
        ctx.request_repaint();
    }

    pub(super) fn rotate_display(&mut self, ctx: &Context) {
        if !self.cfg.rotation.enabled()
            || self.presets.open
            || self.cfg.rotation != self.saved.rotation
            || !(self.armed || self.demo)
            || self.data.blocked
            || self
                .presets
                .rotation_check
                .is_some_and(|at| Instant::now() < at)
        {
            return;
        }
        self.presets.rotation_check = Some(Instant::now() + Duration::from_secs(1));
        let now = Rotation::now();
        if now < self.cfg.rotation.next
            || self.firmware.busy()
            || self.status.sending()
            || self.confirm
            || self.firmware_warning
            || self.updater.open()
            || self.studio.widget_modal_open()
            || self.layout_due.is_some()
            || ctx.egui_is_using_pointer()
            || (self.tab == 3 && ctx.egui_wants_keyboard_input())
            || self.cfg.state.screen_brightness != self.saved.state.screen_brightness
            || self.cfg.state.display_enabled != self.saved.state.display_enabled
        {
            return;
        }
        if let Some(index) = self.cfg.rotation_index(now) {
            self.switch_display(ctx, index);
        }
    }

    fn rotation_controls(&mut self, ui: &mut Ui, toggle: Option<usize>) {
        ui.separator();
        let mut rotation = self.cfg.rotation;
        let mut fields = self
            .presets
            .interval
            .unwrap_or_else(|| rotation.interval_parts());
        let before = fields;
        ui.horizontal(|ui| {
            if self.data.blocked || !(self.armed || self.demo) {
                ui.disable();
            }
            let compact = ui.available_width() < 420.;
            let (pair_width, hours, minutes) = if compact {
                (126., "hr", "min")
            } else {
                (184., "Hours", "Minutes")
            };
            let width = (ui.available_width() - pair_width - 56.).clamp(178., 300.);
            ui.allocate_ui_with_layout(vec2(width, 39.), Layout::top_down(Align::Min), |ui| {
                segments(ui, &mut rotation.mode, &["Off", "Cycle", "Random"]);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.allocate_ui_with_layout(
                    vec2(pair_width, 34.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        let [h, m] = &mut fields;
                        number_pair(
                            ui,
                            [
                                (hours, h, 0..=Rotation::MAX_HOURS),
                                (minutes, m, 0..=Rotation::MAX_MINUTES),
                            ],
                        );
                    },
                );
                sub(ui, "Every");
            });
        });
        if fields != before {
            self.presets.interval = Some(rotation.set_interval(fields));
        }
        if fields == [0, 0] {
            ui.colored_label(
                GOLD,
                "Enter at least one minute. The previous interval is still in use.",
            );
        } else if rotation.hours * 60. > f32::from(Rotation::MAX_INTERVAL) {
            sub(
                ui,
                format!(
                    "Your saved {}-hour interval stays active until you edit it.",
                    rotation.hours
                ),
            );
        }
        self.cfg.rotation = rotation;
        if toggle.is_some()
            || self.cfg.rotation.mode != self.saved.rotation.mode
            || (self.cfg.rotation != self.saved.rotation && !ui.input(|i| i.pointer.any_down()))
        {
            let mut stored = self.saved.clone();
            // Save only the rotation change. Never send a scene or commit a draft.
            if let Some(i) = toggle {
                let preset = &self.cfg.display_presets[i];
                let Some(saved) = stored
                    .display_presets
                    .iter_mut()
                    .find(|p| p.id == preset.id)
                else {
                    self.status
                        .error("Save this preset before changing its rotation.");
                    return;
                };
                saved.skip_rotation = !preset.skip_rotation;
            }
            stored.rotation = self.cfg.rotation;
            stored.rotation.restart(Rotation::now());
            if !self.demo
                && let Err(e) = save(&self.dir, &stored)
            {
                self.status.error(format!("Could not save rotation. {e}"));
                self.cfg.rotation = self.saved.rotation;
                self.presets.interval = None;
            } else {
                if let Some(i) = toggle {
                    let preset = &mut self.cfg.display_presets[i];
                    preset.skip_rotation = !preset.skip_rotation;
                }
                self.cfg.rotation = stored.rotation;
                self.saved = stored;
            }
        }
        if self.cfg.rotation.enabled() {
            if self.cfg.rotation_choices().nth(1).is_none() {
                sub(ui, "Rotation paused. Select at least two nonempty presets.");
            } else if self.cfg.selected_preset().is_some() && self.cfg.preset_changed() {
                sub(ui, "Save your preset edits to resume rotation.");
            }
        }
    }

    pub(super) fn store_widgets(&mut self) {
        // Saving a reusable design must not commit unrelated profile or display edits.
        let mut stored = self.saved.clone();
        stored.widgets.clone_from(&self.cfg.widgets);
        if !self.demo
            && let Err(err) = save(&self.dir, &stored)
        {
            self.cfg.widgets.clone_from(&self.saved.widgets);
            self.status.error(format!("Couldn't save widgets. {err}"));
            return;
        }
        self.saved = stored;
        self.status.flash("Widget library updated");
    }

    // Write just the library and current layout. Saving a preset must not
    // enable a device, send an OLED frame, or persist an unrelated profile edit.
    pub(super) fn store_presets(
        &mut self,
        mut next: Settings,
        message: String,
        restoring: bool,
    ) -> bool {
        let mut stored = self.saved.clone();
        stored.state.copy_layout(&next.state);
        // A new or freshly saved layout deserves a full interval, even if
        // the previous timer expired while its unsaved edits paused rotation.
        if next.rotation.enabled()
            && (next.state.display_preset_id != self.cfg.state.display_preset_id
                || (self.cfg.preset_changed() && !next.preset_changed()))
        {
            next.rotation.restart(Rotation::now());
            stored.rotation = next.rotation;
        }
        stored.display_presets.clone_from(&next.display_presets);
        if restoring {
            // Reconnect a restored preset without committing any profile drafts.
            for profile in &mut stored.profiles {
                if let Some(original) = next.profiles.iter().find(|p| p.id == profile.id) {
                    profile
                        .state
                        .display_preset_id
                        .clone_from(&original.state.display_preset_id);
                    profile
                        .state
                        .display_preset_history
                        .clone_from(&original.state.display_preset_history);
                }
            }
        }
        next.normalize_presets();
        stored.normalize_presets();
        if (self.armed || self.demo) && !self.data.blocked {
            if !self.demo
                && let Err(e) = save(&self.dir, &stored)
            {
                self.status
                    .error(format!("Could not save display presets. {e}"));
                return false;
            }
            self.saved = stored;
            self.layout_due = None;
            self.status.flash(message);
        } else {
            self.status
                .flash("Preset changes will be saved when you take control.");
        }
        if !restoring {
            self.studio.preset_change(&self.cfg, &next);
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
        self.store_presets(next, message, false);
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
        self.store_presets(next, message, false)
    }

    fn gallery_button(&mut self, ui: &mut Ui, rect: Rect, name: &str) {
        let response = hit(
            ui,
            rect,
            "display-presets",
            "Open display presets",
            self.presets.open,
        );
        ui.painter().rect_filled(rect, 9, FIELD);
        highlight(ui, &response, self.presets.open, 9);
        let color = TEXT.lerp_to_gamma(BLUE, hover(ui, &response));
        icon(ui.painter(), rect.left_center() + vec2(18., 0.), 0, color);
        text(
            &ui.painter()
                .with_clip_rect(rect.shrink(6.).intersect(ui.clip_rect())),
            rect.left_center() + vec2(35., 0.),
            name,
            14.,
            color,
        );
        if response.on_hover_text("Switch display preset").clicked() {
            self.presets.edit = None;
            self.presets.open = true;
        }
    }

    pub(super) fn quick_display(&mut self, ui: &mut Ui, rect: Rect) {
        if !self.cfg.display_presets.is_empty() {
            self.gallery_button(ui, rect, "Display presets");
            self.preset_gallery(ui.ctx());
        }
    }

    pub(super) fn preset_picker(&mut self, ui: &mut Ui) {
        let selected = self.cfg.selected_preset();
        section(ui, "Display preset");
        let changed = self.cfg.preset_changed();
        ui.horizontal(|ui| {
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width() - 49., 34.), Sense::hover());
            let name = selected.map_or_else(
                || "Choose…".into(),
                |i| self.cfg.display_presets[i].name.clone(),
            );
            self.gallery_button(ui, r, &name);
            let hint = if selected.is_some() {
                format!("Save preset “{name}”")
            } else {
                "Save this canvas as a preset".into()
            };
            if preset_save_button(ui, changed)
                .on_hover_text(hint)
                .on_disabled_hover_text("Preset is saved")
                .clicked()
            {
                if selected.is_some() {
                    self.save_preset();
                } else {
                    self.presets.begin(Edit::SaveAs, String::new());
                }
            }
        });
        self.preset_gallery(ui.ctx());
    }

    fn preset_gallery(&mut self, ctx: &Context) {
        if !self.presets.open {
            return;
        }
        let selected = self.cfg.selected_preset();
        let mut picked = None;
        let dashboard = self.tab == 0;
        let dialog = Modal::new(Id::unique("display-gallery"))
            .frame(menu_frame().inner_margin(18))
            .backdrop_color(Color32::from_black_alpha(135))
            .show(ctx, |ui| {
                if let Some(edit) = self.presets.edit {
                    ui.set_width(350.);
                    self.edit_preset(ui, edit, selected);
                    return;
                }
                let width = match self.cfg.display_presets.len() {
                    0 | 1 => 420.,
                    2 => 490.,
                    _ => 740.,
                };
                ui.set_width((ctx.content_rect().width() - 96.).clamp(360., width));
                ui.horizontal(|ui| {
                    ui.heading("Display presets");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(28.), Sense::hover());
                        let close = hit(ui, r, "dismiss", "Close presets", false);
                        highlight(ui, &close, false, 7);
                        icon(
                            ui.painter(),
                            r.center(),
                            10,
                            TEXT.lerp_to_gamma(BLUE, hover(ui, &close)),
                        );
                        if close.clicked() {
                            ui.close();
                        }
                        if dashboard && self.cfg.rotation.enabled() {
                            let count = self.cfg.rotation_choices().count();
                            let total = self.cfg.display_presets.len();
                            sub(ui, format!("{count} of {total} in rotation"));
                        }
                    });
                });
                if self.cfg.display_presets.is_empty() {
                    sub(ui, "Create a blank layout or duplicate the current canvas.");
                } else {
                    picked = self.presets.gallery.show(
                        ui,
                        &self.cfg,
                        dashboard.then_some(&self.live),
                        self.status.sending(),
                        &self.data,
                        self.armed || self.demo,
                    );
                }
                if dashboard {
                    let toggle = match picked {
                        Some(gallery::Choice::Toggle(i)) => Some(i),
                        _ => None,
                    };
                    self.rotation_controls(ui, toggle);
                } else if self.tab == 3 {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if self.status.sending() {
                            ui.disable();
                        }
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
                        if let Some(i) = selected {
                            if button(ui, "Rename").clicked() {
                                self.presets
                                    .begin(Edit::Rename, self.cfg.display_presets[i].name.clone());
                            }
                            if button(ui, "Delete").clicked() {
                                self.presets.edit = Some(Edit::Delete);
                            }
                        }
                    });
                }
            });
        if let Some(gallery::Choice::Display(index)) = picked {
            self.switch_display(ctx, index);
        }
        if dialog.should_close() {
            self.presets.open = false;
            self.presets.edit = None;
            self.presets.interval = None;
            self.presets.gallery.close();
            ctx.request_repaint();
        }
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
    fn widget_library_survives_restart_without_applying_other_edits() {
        let mut app = App::new(true, None);
        let dir = std::env::temp_dir().join(format!("silah-test-widgets-{}", std::process::id()));
        app.dir = dir.clone();
        app.demo = false;
        let original = app.saved.clone();
        let mut widget = crate::model::Widget::new(ORBIT, 2);
        widget.layout = 1;
        widget.slots[0].limit = 70;
        let layer = Layer::new_widget(widget);
        app.cfg.widgets.push(WidgetTemplate {
            name: "Custom dials".into(),
            scene: crate::model::Scene {
                layers: vec![layer.clone()],
                ..Default::default()
            },
        });
        app.cfg.state.automatic_cooling = !original.state.automatic_cooling;
        app.cfg.state.display_composition.layers.insert(0, layer);
        app.store_widgets();
        let (stored, err) = load(&dir);
        assert!(err.is_empty());
        assert_eq!(stored.widgets, app.cfg.widgets);
        assert_eq!(stored.state, original.state);
        assert_ne!(app.saved.state, app.cfg.state);
        app.cfg.create_preset("Dials".into());
        save(&dir, &app.cfg).unwrap();
        let (restored, _) = load(&dir);
        assert_eq!(restored.display_presets, app.cfg.display_presets);
        assert_eq!(
            restored.state.display_composition,
            app.cfg.state.display_composition
        );
        std::fs::remove_dir_all(dir).unwrap();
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
        assert_eq!(stored.selected_preset(), Some(1));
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
        let snapshot = app.saved.profiles[0].state.display_composition.clone();
        app.cfg.state.display_composition.layers[0].x += 12.;
        app.save_preset();
        assert_eq!(app.saved.profiles[0].state.display_composition, snapshot);
        app.cfg.select_preset(0);
        app.cfg.select_preset(1);
        assert_eq!(
            app.cfg.state.display_composition,
            app.saved.display_presets[1].scene
        );
    }

    #[test]
    fn changing_only_vibrance_on_a_duplicate_waits_for_preset_save() {
        let mut app = App::new(true, None);
        app.cfg.state.display_composition.picture = Picture {
            vibrance: 50,
            contrast: 24,
            blend: true,
        };
        app.cfg.create_preset("Evening".into());
        app.save_changes(&Context::default());
        let original = app.saved.display_presets[0].clone();
        let profiles = app.saved.profiles.clone();
        app.presets.name = copy_name(&app.cfg);
        assert!(app.finish_preset_edit(Edit::Duplicate));
        let dir =
            std::env::temp_dir().join(format!("silah-duplicate-picture-{}", std::process::id()));
        app.dir = dir.clone();
        app.armed = true;
        app.demo = false;
        app.cfg.state.display_composition.picture.vibrance = 0;
        app.queue_layout();
        app.flush_layout();
        let (draft, error) = load(&dir);
        assert!(error.is_empty());
        assert!(draft.preset_changed());
        assert_eq!(draft.selected_preset(), Some(1));
        assert_eq!(
            draft.display_presets[1].scene.picture,
            original.scene.picture
        );
        app.save_preset();
        let (mut saved, error) = load(&dir);
        assert!(error.is_empty());
        assert!(!saved.preset_changed());
        assert_eq!(saved.profiles, profiles);
        assert_eq!(saved.display_presets[0], original);
        saved.select_preset(0);
        assert_eq!(saved.state.display_composition.picture.vibrance, 50);
        saved.select_preset(1);
        assert_eq!(saved.state.display_composition.picture.vibrance, 0);
        assert_eq!(saved.state.display_composition.picture.contrast, 24);
        std::fs::remove_file(dir.join("rust.json")).unwrap();
        std::fs::remove_file(dir.join("rust.bak")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn undo_delete_restores_preset_link_without_saving_speed_or_other_profile_edits() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        theme(&ctx);
        app.tab = 3;
        app.cfg.create_preset("Original".into());
        app.cfg.create_blank_preset("Second".into());
        app.cfg.select_preset(0);
        app.save_changes(&ctx);
        let original = app.saved.clone();
        app.cfg.state.radiator.static_duty = 91.;
        assert!(app.finish_preset_edit(Edit::Delete));
        assert!(app.saved.profiles[0].state.display_preset_id.is_none());
        let step = |app: &mut App, redo| {
            let event = Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers {
                    command: true,
                    ctrl: true,
                    shift: redo,
                    ..Default::default()
                },
            };
            let mut out = ctx.run_ui(
                RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ui| {
                    app.studio
                        .ui(ui, &mut app.cfg, &app.data, true, false, &mut String::new());
                },
            );
            out.textures_delta.clear();
            assert!(app.studio.preset_restored);
            assert!(app.store_presets(app.cfg.clone(), String::new(), true));
            assert_eq!(app.cfg.state.radiator.static_duty, 91.);
            assert_eq!(app.saved.state.radiator, original.state.radiator);
        };
        step(&mut app, false);
        assert_eq!(app.saved, original);
        step(&mut app, true);
        assert_eq!(app.saved.display_presets.len(), 1);
        assert_eq!(app.saved.display_presets[0].name, "Second");
        step(&mut app, false);
        assert_eq!(app.saved, original);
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
        assert_eq!(app.presets.name, "Black Holes 2");
        assert!(app.finish_preset_edit(Edit::Duplicate));
        assert_eq!(copy_name(&app.cfg), "Black Holes 3");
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
                    .ui(ui, &mut app.cfg, &app.data, true, false, &mut String::new());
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
    fn expired_rotation_waits_while_choosing_and_after_saving_a_new_preset() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        app.cfg.create_preset("First".into());
        app.cfg.create_preset("Second".into());
        app.cfg.rotation.mode = 1;
        app.cfg.rotation.next = 1;
        app.save_changes(&ctx);
        let before = app.saved.clone();
        app.presets.open = true;
        app.rotate_display(&ctx);
        assert_eq!(app.cfg, before);
        app.presets.name = "New".into();
        let start = Rotation::now();
        assert!(app.finish_preset_edit(Edit::Duplicate));
        assert!(app.saved.rotation.next >= start + 3600);
        app.presets.open = false;
        app.rotate_display(&ctx);
        assert_eq!(app.saved.selected_preset(), Some(2));
        assert_eq!(app.live, before.state);
        assert_eq!(app.saved.profiles, before.profiles);

        // A timer that elapsed during edits must not undo the save.
        app.cfg.rotation.next = 1;
        app.saved.rotation.next = 1;
        app.cfg.state.display_composition.layers[0].text = "Updated".into();
        app.save_preset();
        assert!(app.saved.rotation.next >= start + 3600);
        assert_eq!(app.saved.rotation, app.cfg.rotation);
        assert_eq!(app.cfg.selected_preset(), Some(2));
    }

    #[test]
    fn automatic_switch_restarts_deadline_without_changing_fans() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        app.cfg.create_preset("First".into());
        app.cfg
            .state
            .display_composition
            .layers
            .push(Layer::default());
        app.cfg.create_preset("Second".into());
        app.cfg.rotation.mode = 1;
        app.save_changes(&ctx);
        let before = app.saved.clone();
        app.cfg.state.automatic_cooling = !before.state.automatic_cooling;
        app.rotate_display(&ctx);
        assert_eq!(app.cfg.selected_preset(), Some(0));
        assert_eq!(
            app.live.display_composition,
            before.display_presets[0].scene
        );
        assert_eq!(app.saved.profiles, before.profiles);
        assert_eq!(
            app.saved.state.automatic_cooling,
            before.state.automatic_cooling
        );
        assert_ne!(
            app.cfg.state.automatic_cooling,
            before.state.automatic_cooling
        );
        assert!(app.saved.rotation.next > Rotation::now());
        assert_eq!(app.cfg.rotation, app.saved.rotation);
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
    fn restart_restores_unsaved_background_and_reapplying_profile_restores_its_snapshot() {
        let mut app = App::new(true, None);
        let ctx = Context::default();
        app.cfg.create_preset("Morning".into());
        app.save_changes(&ctx);
        let profile = app.saved.profiles[0].clone();
        let original = app.saved.display_presets[0].clone();
        let dir = std::env::temp_dir().join(format!("silah-draft-{}", std::process::id()));
        app.dir = dir.clone();
        app.demo = false;
        app.armed = true;
        let state = &mut app.cfg.state;
        state.automatic_cooling = !state.automatic_cooling;
        state.display_composition.picture.vibrance = 27;
        state.display_composition.picture.blend = true;
        state.display_composition.layers.push(Layer {
            kind: 7,
            media_path: Some("night.png".into()),
            ..Default::default()
        });
        app.queue_layout();
        assert!(app.layout_due.is_some());
        app.flush_layout();
        let (stored, err) = load(&dir);
        assert!(err.is_empty());
        assert_eq!(
            stored.state.display_composition,
            app.cfg.state.display_composition
        );
        assert_eq!(
            stored.state.automatic_cooling,
            profile.state.automatic_cooling
        );
        assert_eq!(stored.profiles[0], profile);
        assert_eq!(
            stored.display_presets[0].scene.layers,
            original.scene.layers
        );
        assert_eq!(
            stored.display_presets[0].scene.picture,
            original.scene.picture
        );
        assert!(stored.preset_changed());
        app.demo = true;
        app.cfg = stored;
        app.switch_profile(&ctx, 0);
        assert_eq!(app.cfg.state, profile.state);
        assert_eq!(app.saved.state, profile.state);
        std::fs::remove_file(dir.join("rust.json")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn two_preset_gallery_keeps_cards_still_and_unclipped() {
        for scale in [1.25, 1., 1.5, 2.] {
            let ctx = Context::default();
            theme(&ctx);
            ctx.set_pixels_per_point(scale);
            ctx.run_ui(RawInput::default(), |_| {})
                .textures_delta
                .clear();
            let mut app = App::new(true, None);
            app.cfg.create_blank_preset("First".into());
            app.cfg.create_blank_preset("Second".into());
            app.presets.open = true;
            let mut previous = None;
            let mut spinner = None;
            for frame in 0..36 {
                match frame {
                    12 => app.status.expect_display(),
                    24 => app.status.notice("@display-ready".into()),
                    _ => {}
                }
                let mut events = Vec::new();
                if frame == 18 {
                    let pos = previous.unwrap_or(Rect::NOTHING).center();
                    events.push(Event::PointerMoved(pos));
                    for pressed in [true, false] {
                        events.push(Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::NONE,
                        });
                    }
                }
                let mut output = ctx.run_ui(
                    RawInput {
                        events,
                        time: Some(frame as f64 / 60.),
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(990., 660.))),
                        ..Default::default()
                    },
                    |_| app.preset_gallery(&ctx),
                );
                output.textures_delta.clear();
                if frame < 3 {
                    continue;
                }
                let (card, clip) = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Rect(r)
                            if (180.0..340.).contains(&r.rect.width())
                                && (120.0..210.).contains(&r.rect.height()) =>
                        {
                            Some((r.rect, s.clip_rect))
                        }
                        _ => None,
                    })
                    .expect("preset card");
                assert!(
                    clip.expand(0.5).contains_rect(card),
                    "scale {scale} frame {frame} card {card:?} clipped by {clip:?}"
                );
                if let Some(last) = previous {
                    assert_eq!(card, last, "scale {scale} frame {frame}");
                }
                previous = Some(card);
                let loading = output.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "Loading" => Some(t.pos),
                    _ => None,
                });
                assert_eq!(loading.is_some(), (12..24).contains(&frame));
                assert_eq!(app.cfg.selected_preset(), Some(1));
                assert!(app.presets.open);
                if let Some(pos) = loading {
                    assert!(pos.x > card.right(), "only the second card is loading");
                    let point = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            Shape::Path(path) if path.points[0].x > pos.x => Some(path.points[0]),
                            _ => None,
                        })
                        .expect("spinner beside Loading");
                    assert_ne!(spinner, Some(point));
                    spinner = Some(point);
                }
            }
        }
    }

    #[test]
    fn scrolling_presets_keeps_the_header_and_display_actions_in_place() {
        let ctx = Context::default();
        theme(&ctx);
        let mut app = App::new(true, None);
        app.tab = 3;
        for i in 1..=10 {
            app.cfg.create_blank_preset(format!("Layout {i}"));
        }
        app.presets.open = true;
        let mut fixed = None;
        let mut last_visible = false;
        for frame in 0..45 {
            let mut events = vec![Event::PointerMoved(pos2(490., 300.))];
            if (6..20).contains(&frame) {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., -3.),
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                });
            }
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(980., 600.))),
                    time: Some(frame as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |_| app.preset_gallery(&ctx),
            );
            out.textures_delta.clear();
            if frame < 4 {
                continue;
            }
            let mut controls = Vec::new();
            for shape in out.shapes {
                if let Shape::Text(t) = shape.shape {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    match t.galley.text() {
                        "Layout 10" => last_visible = shape.clip_rect.contains_rect(rect),
                        "Display presets" | "+  Create new" | "Duplicate" | "Rename" | "Delete" => {
                            assert!(shape.clip_rect.contains_rect(rect));
                            controls.push(rect);
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(controls.len(), 5);
            assert_eq!(fixed.get_or_insert_with(|| controls.clone()), &controls);
        }
        assert!(last_visible);
    }

    #[test]
    fn dashboard_interval_fields_validate_typed_values_without_clipping() {
        for (width, scale) in [(360., 1.), (420., 1.25), (490., 2.)] {
            let mut app = App::new(true, None);
            let ctx = Context::default();
            theme(&ctx);
            let frame = |app: &mut App, events| {
                let mut raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 150.))),
                    events,
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut out = ctx.run_ui(raw, |ui| {
                    CentralPanel::no_frame().show(ui, |ui| app.rotation_controls(ui, None));
                });
                out.textures_delta.clear();
                let mut group = None;
                for s in out.shapes {
                    match s.shape {
                        Shape::Rect(r) if r.fill == FIELD => group = Some(r.rect),
                        Shape::Text(t) if !ctx.text_edit_focused() => {
                            let bounds = Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                s.clip_rect.expand(1.).contains_rect(bounds),
                                "{} at {scale}x: {bounds:?} outside {:?}",
                                t.galley.text(),
                                s.clip_rect
                            );
                        }
                        _ => {}
                    }
                }
                group.unwrap()
            };
            let group = frame(&mut app, vec![]);
            let enter = |app: &mut App, column: f32, text: &str| {
                let pos = group.center() + vec2(group.width() * column, 0.);
                let click = |pressed| Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                };
                frame(
                    app,
                    vec![Event::PointerMoved(pos), click(true), click(false)],
                );
                frame(app, vec![]);
                assert!(ctx.text_edit_focused());
                frame(app, vec![Event::Text(text.into())]);
                frame(
                    app,
                    vec![Event::Key {
                        key: Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                );
                frame(app, vec![]);
            };
            enter(&mut app, -0.25, "0");
            assert_eq!(app.saved.rotation.hours, 1.);
            enter(&mut app, 0.25, "30");
            assert_eq!(app.saved.rotation.hours, 0.5);
            enter(&mut app, -0.25, "1.9");
            assert_eq!(app.saved.rotation.hours, 0.5);
            enter(&mut app, -0.25, "99");
            enter(&mut app, 0.25, "61");
            assert_eq!(app.saved.rotation.interval_parts(), [24, 60]);
        }
    }

    #[test]
    fn dashboard_checkboxes_never_play_a_preset_or_commit_other_changes() {
        for scale in [1., 1.25, 2.] {
            let mut app = App::new(true, None);
            let ctx = Context::default();
            theme(&ctx);
            ctx.all_styles_mut(|s| s.animation_time = 0.);
            for name in ["First", "Second", "Third"] {
                app.cfg.create_preset(name.into());
            }
            app.cfg.rotation.mode = 1;
            app.save_changes(&ctx);
            app.presets.open = true;
            let before = app.saved.clone();
            app.cfg.state.automatic_cooling = !before.state.automatic_cooling;
            let frame = |app: &mut App, click: Option<Pos2>| {
                let mut raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850., 500.))),
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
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
                let mut out = ctx.run_ui(raw, |_| app.preset_gallery(&ctx));
                out.textures_delta.clear();
                let mut boxes = vec![];
                let mut labels = BTreeMap::new();
                for s in out.shapes {
                    match s.shape {
                        Shape::Rect(r)
                            if (17.5..=20.5).contains(&r.rect.width())
                                && r.rect.width() == r.rect.height() =>
                        {
                            assert!(s.clip_rect.contains_rect(r.rect.expand(4.)));
                            boxes.push(r.rect.center());
                        }
                        Shape::Text(t) => {
                            labels.insert(t.galley.text().to_owned(), t.pos);
                        }
                        _ => {}
                    }
                }
                (boxes, labels)
            };
            frame(&mut app, None);
            frame(&mut app, None);
            let (boxes, labels) = frame(&mut app, None);
            assert_eq!(boxes.len(), 3);
            assert!(labels.contains_key("3 of 3 in rotation"));
            assert!(labels["Playing"].x > boxes[1].x);
            frame(&mut app, Some(boxes[2]));
            assert!(app.saved.display_presets[2].skip_rotation);
            assert_eq!(app.live, before.state);
            assert!(frame(&mut app, None).1.contains_key("2 of 3 in rotation"));
            frame(&mut app, Some(boxes[0]));
            assert!(app.saved.display_presets[0].skip_rotation);
            assert_eq!(app.saved.state, before.state);
            assert_eq!(app.saved.profiles, before.profiles);
            assert!(app.presets.open);
            let (_, labels) = frame(&mut app, None);
            assert!(labels.keys().any(|s| s.starts_with("Rotation paused")));
            // A near miss just outside the old 42-point check target is
            // still a rotation edit, never a thumbnail click.
            frame(&mut app, Some(boxes[0] - vec2(25., 0.)));
            assert!(!app.saved.display_presets[0].skip_rotation);
            assert_eq!(app.saved.state, before.state);
            assert_eq!(app.live, before.state);
            let (boxes, _) = frame(&mut app, None);
            frame(&mut app, Some(boxes[0]));
            let (_, labels) = frame(&mut app, None);
            frame(&mut app, Some(labels["Off"] + vec2(5., 5.)));
            let (boxes, _) = frame(&mut app, None);
            assert!(boxes.is_empty());
            frame(&mut app, None);
            let (_, labels) = frame(&mut app, None);
            frame(&mut app, Some(labels["Cycle"] + vec2(5., 5.)));
            assert!(app.saved.rotation.next > Rotation::now());
            assert_eq!(app.saved.rotation.mode, 1);
            assert_eq!(app.saved.state, before.state);
            assert_eq!(app.cfg.active_profile_id, before.active_profile_id);
            assert_eq!(app.live, before.state);
            frame(&mut app, None);
            let (_, labels) = frame(&mut app, None);
            frame(&mut app, Some(labels["Random"] + vec2(5., 5.)));
            frame(&mut app, None);
            let (boxes, labels) = frame(&mut app, None);
            assert_eq!(app.saved.rotation.mode, 2);
            assert!(labels.contains_key("1 of 3 in rotation"));
            frame(&mut app, Some(boxes[0] - vec2(70., 60.)));
            assert_eq!(app.saved.selected_preset(), Some(0));
            assert!(app.saved.display_presets[0].skip_rotation);
            app.tab = 3;
            assert!(frame(&mut app, None).0.is_empty());
        }
    }

    #[test]
    fn dashboard_gallery_switches_only_the_display_at_compact_width() {
        for scale in [1., 1.25, 2.] {
            let mut app = App::new(true, None);
            let ctx = Context::default();
            theme(&ctx);
            ctx.set_pixels_per_point(scale);
            ctx.all_styles_mut(|s| s.animation_time = 0.);
            ctx.run_ui(RawInput::default(), |_| {})
                .textures_delta
                .clear();
            app.cfg.create_preset("Morning".into());
            app.cfg.create_blank_preset("Night".into());
            app.save_changes(&ctx);
            let saved = app.saved.clone();
            app.cfg.state.automatic_cooling = !saved.state.automatic_cooling;
            let mut frame = |click: Option<Pos2>| {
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
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(868., 470.))),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        CentralPanel::no_frame().show(ui, |ui| app.dashboard(ui));
                    },
                );
                out.textures_delta.clear();
                let mut labels = BTreeMap::new();
                for s in out.shapes {
                    if let Shape::Text(t) = s.shape {
                        let rect = Rect::from_min_size(t.pos, t.galley.size());
                        if matches!(t.galley.text(), "Morning" | "Night" | "Display presets") {
                            assert!(
                                s.clip_rect.expand(1.).contains_rect(rect),
                                "{rect:?} {:?}",
                                s.clip_rect
                            );
                        }
                        labels.insert(t.galley.text().to_owned(), rect);
                    }
                }
                labels
            };
            let labels = frame(None);
            let button = labels["Display presets"];
            assert!(button.left() > labels["HydroShift II OLED"].right());
            assert!(button.right() < labels["Cooling"].left());
            frame(Some(button.center()));
            frame(None);
            let gallery = frame(None);
            for control in ["Off", "Cycle", "Random", "Every"] {
                assert!(gallery.contains_key(control), "Missing {control}");
            }
            frame(Some(gallery["Cycle"].center()));
            frame(None);
            for action in ["+  Create new", "Duplicate", "Rename", "Delete"] {
                assert!(!gallery.contains_key(action));
            }
            assert!(gallery["Morning"].right() < gallery["Night"].left());
            frame(Some(gallery["Morning"].center() - vec2(0., 60.)));
            assert!(frame(None).contains_key("Night"));
            frame(Some(pos2(15., 15.)));
            assert!(!app.presets.open);
            assert_eq!(app.saved.rotation.mode, 1);
            assert!(app.saved.rotation.next > Rotation::now());
            assert_eq!(app.saved.selected_preset(), Some(0));
            assert_eq!(app.live.display_composition, saved.display_presets[0].scene);
            assert_eq!(app.saved.profiles, saved.profiles);
            assert_eq!(
                app.saved.state.automatic_cooling,
                saved.state.automatic_cooling
            );
            app.switch_profile(&ctx, 0);
            assert_eq!(app.saved.selected_preset(), Some(1));
            assert!(app.live.display_composition.layers.is_empty());
        }
    }

    #[test]
    fn gallery_creates_and_switches_presets_at_compact_width() {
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
        assert!(render(None, "", "Random").is_none());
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
        assert!(render(None, "", "Duplicate").is_some());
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
