use super::*;
use crate::history::{self, History};

// Keep histories independent even when one profile contains all four pages.
// Only capture the fields owned by this screen, never live device state.
#[derive(Default)]
pub(super) struct Pages {
    cooling: Timeline,
    lighting: Timeline,
    settings: Timeline,
}
#[derive(Default)]
struct Timeline {
    history: History<Edit>,
    baseline: Option<Edit>,
}
impl Pages {
    fn page(&mut self, tab: usize) -> &mut Timeline {
        match tab {
            1 => &mut self.cooling,
            2 => &mut self.lighting,
            4 => &mut self.settings,
            _ => unreachable!("not an editable device or settings page"),
        }
    }
    #[cfg(test)]
    pub(super) fn cooling_count(&self) -> usize {
        self.cooling.history.len()
    }
}

enum Edit {
    Cooling {
        output: String,
        state: Box<State>,
    },
    Lighting {
        output: String,
        assignments: BTreeMap<String, Light>,
    },
    Settings {
        headers: bool,
        interval: u64,
        hysteresis: f32,
        ramp: f32,
        disable: bool,
    },
    Startup(bool),
    Automatic(bool),
}

impl Edit {
    fn capture(app: &App, tab: usize) -> Self {
        let s = &app.cfg.state;
        match tab {
            1 => {
                let mut state = Box::<State>::default();
                state.copy_speeds(s);
                state.fan_aliases.clone_from(&s.fan_aliases);
                Self::Cooling {
                    output: app.fan.clone(),
                    state,
                }
            }
            2 => Self::Lighting {
                output: app.light.clone(),
                assignments: s.lighting_assignments.clone(),
            },
            4 => Self::Settings {
                headers: s.motherboard_headers,
                interval: s.poll_interval_ms,
                hysteresis: s.hysteresis_celsius,
                ramp: s.max_ramp_percent_per_tick,
                disable: app.cfg.disable_l_connect_on_startup,
            },
            _ => unreachable!(),
        }
    }

    fn unchanged(&self, cfg: &Settings) -> bool {
        let s = &cfg.state;
        match self {
            Self::Cooling { state, .. } => {
                state.same_speeds(s) && state.fan_aliases == s.fan_aliases
            }
            Self::Lighting { assignments, .. } => *assignments == s.lighting_assignments,
            Self::Settings {
                headers,
                interval,
                hysteresis,
                ramp,
                disable,
            } => {
                *headers == s.motherboard_headers
                    && *interval == s.poll_interval_ms
                    && *hysteresis == s.hysteresis_celsius
                    && *ramp == s.max_ramp_percent_per_tick
                    && *disable == cfg.disable_l_connect_on_startup
            }
            Self::Startup(_) | Self::Automatic(_) => false,
        }
    }

    fn exchange(&mut self, app: &mut App) -> bool {
        use std::mem::swap;
        let s = &mut app.cfg.state;
        match self {
            Self::Cooling { state, output } => {
                swap(&mut state.automatic_cooling, &mut s.automatic_cooling);
                swap(&mut state.radiator, &mut s.radiator);
                swap(&mut state.radiator_target, &mut s.radiator_target);
                swap(&mut state.fan_assignments, &mut s.fan_assignments);
                swap(&mut state.fan_aliases, &mut s.fan_aliases);
                swap(&mut state.curve, &mut s.curve);
                app.fan.clone_from(output);
                app.rename.clear();
                app.curve_editor = Default::default();
            }
            Self::Lighting {
                assignments,
                output,
            } => {
                swap(assignments, &mut s.lighting_assignments);
                app.light.clone_from(output);
            }
            Self::Settings {
                headers,
                interval,
                hysteresis,
                ramp,
                disable,
            } => {
                swap(headers, &mut s.motherboard_headers);
                swap(interval, &mut s.poll_interval_ms);
                swap(hysteresis, &mut s.hysteresis_celsius);
                swap(ramp, &mut s.max_ramp_percent_per_tick);
                swap(disable, &mut app.cfg.disable_l_connect_on_startup);
            }
            Self::Startup(on) => {
                if !app.demo
                    && let Err(e) = platform::startup(*on)
                {
                    app.status.error(format!("Could not update startup. {e}"));
                    return false;
                }
                *on = app.startup.replace(*on).unwrap_or(false);
            }
            Self::Automatic(on) => {
                let current = app.updater.automatic();
                app.set_automatic_updates(*on);
                *on = current;
            }
        }
        true
    }
}

impl App {
    pub(super) fn editable_page(
        &mut self,
        ui: &mut Ui,
        tab: usize,
        draw: impl FnOnce(&mut App, &mut Ui),
    ) {
        let mut timeline = std::mem::take(self.edits.page(tab));
        if !self.confirm
            && !self.firmware_warning
            && !self.updater.open()
            && !self.presets.open
            && !self.studio.widget_modal_open()
            && let Some(direction) = history::shortcut(ui)
            && timeline.history.step(direction, |edit| edit.exchange(self))
        {
            Popup::close_all(ui.ctx());
            ui.ctx().request_repaint();
        }
        // Keep the baseline across animation frames, without cloning device maps.
        let mut before = timeline
            .baseline
            .take()
            .filter(|old| old.unchanged(&self.cfg))
            .unwrap_or_else(|| Edit::capture(self, tab));
        let startup = self.startup;
        let automatic = self.updater.automatic();
        draw(self, ui);
        let previous = if before.unchanged(&self.cfg) {
            timeline.baseline = Some(before);
            if tab == 4 && automatic != self.updater.automatic() {
                Some(Edit::Automatic(automatic))
            } else if tab == 4 && self.startup != startup {
                startup.map(Edit::Startup)
            } else {
                None
            }
        } else {
            match &mut before {
                Edit::Cooling { output, .. } => output.clone_from(&self.fan),
                Edit::Lighting { output, .. } => output.clone_from(&self.light),
                _ => {}
            }
            Some(before)
        };
        timeline.history.record(ui, previous, false);
        *self.edits.page(tab) = timeline;
    }
}

#[test]
fn settings_history_keeps_immediate_switches_separate_and_discards_stale_redo() {
    let mut app = App::new(true, None);
    let ctx = Context::default();
    app.startup = Some(false);
    app.set_automatic_updates(false);
    let frame = |app: &mut App, shift: Option<bool>, edit: fn(&mut App)| {
        let events = shift
            .into_iter()
            .map(|shift| Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers {
                    ctrl: true,
                    command: true,
                    shift,
                    ..Default::default()
                },
            })
            .collect();
        ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                app.editable_page(ui, 4, |a, _| edit(a));
            },
        )
        .textures_delta
        .clear();
    };
    frame(&mut app, None, |a| a.cfg.state.poll_interval_ms = 3000);
    frame(&mut app, None, |a| a.startup = Some(true));
    frame(&mut app, None, |a| a.set_automatic_updates(true));
    frame(&mut app, Some(false), |_| {});
    assert!(!app.updater.automatic());
    assert_eq!(app.startup, Some(true));
    frame(&mut app, Some(false), |_| {});
    assert_eq!(app.startup, Some(false));
    assert_eq!(app.cfg.state.poll_interval_ms, 3000);
    frame(&mut app, Some(true), |_| {});
    assert_eq!(app.startup, Some(true));
    frame(&mut app, None, |a| a.cfg.state.motherboard_headers = true);
    frame(&mut app, Some(true), |_| {});
    assert!(!app.updater.automatic());
    assert!(app.cfg.state.motherboard_headers);
}
