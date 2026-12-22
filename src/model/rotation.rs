use super::*;
use std::{
    hash::{BuildHasher, RandomState},
    time::SystemTime,
};

// Global, like the preset library. A single deadline follows the display
// between the editor and tray without modifying any profile snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Rotation {
    pub mode: u8,
    pub hours: f32,
    pub next: u64,
}

impl Default for Rotation {
    fn default() -> Self {
        Self {
            mode: 0,
            hours: 1.,
            next: 0,
        }
    }
}

impl Rotation {
    pub const MAX_HOURS: u16 = 24;
    pub const MAX_MINUTES: u16 = 60;
    pub const MAX_INTERVAL: u16 = Self::MAX_HOURS * 60 + Self::MAX_MINUTES;

    // Keep the existing settings format and deadline until the user edits the interval.
    pub fn interval_parts(self) -> [u16; 2] {
        let total = ((self.hours * 60.).round() as u16).clamp(1, Self::MAX_INTERVAL);
        let hours = (total / 60).min(Self::MAX_HOURS);
        [hours, total - hours * 60]
    }

    pub fn set_interval(&mut self, [hours, minutes]: [u16; 2]) -> [u16; 2] {
        let hours = hours.min(Self::MAX_HOURS);
        let minutes = minutes.min(Self::MAX_MINUTES);
        let total = hours * 60 + minutes;
        if total != 0 {
            self.hours = f32::from(total) / 60.;
        }
        [hours, minutes]
    }

    pub fn now() -> u64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
    pub fn restart(&mut self, now: u64) {
        self.hours = self.hours.clamp(0.01, 8760.);
        self.next = if self.mode == 0 {
            0
        } else {
            now.saturating_add((self.hours * 3600.).round() as u64)
        };
    }
    pub fn enabled(self) -> bool {
        matches!(self.mode, 1 | 2)
    }
}

impl Settings {
    pub fn rotation_choices(&self) -> impl Iterator<Item = usize> + Clone {
        self.display_presets
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.skip_rotation && !p.scene.layers.is_empty())
            .map(|(i, _)| i)
    }

    pub fn rotation_index(&self, now: u64) -> Option<usize> {
        if !self.rotation.enabled()
            || now < self.rotation.next
            || !self.state.display_enabled
            || self.state.screen_brightness == 0
            || (self.selected_preset().is_some() && self.preset_changed())
        {
            return None;
        }
        let current = self.selected_preset();
        let mut choices = self.rotation_choices();
        choices.clone().nth(1)?;
        if self.rotation.mode == 1 {
            let first = choices.clone().next();
            return choices
                .find(|&i| current.is_none_or(|active| i > active))
                .or(first);
        }
        let mut others = choices.filter(|&i| Some(i) != current);
        let pick = RandomState::new().hash_one(now) as usize % others.clone().count();
        others.nth(pick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_edits_keep_whole_minutes_and_legacy_deadlines() {
        let mut rotation = Rotation {
            mode: 1,
            hours: 1.9,
            ..Default::default()
        };
        assert_eq!(rotation.interval_parts(), [1, 54]);
        rotation.restart(100);
        assert_eq!(rotation.next, 100 + 114 * 60);
        rotation.hours = 48.;
        assert_eq!(rotation.interval_parts(), [24, 60]);
        rotation.restart(100);
        assert_eq!(rotation.next, 100 + 48 * 3600);
        for total in 1..=1500 {
            let hours = (total / 60).min(24);
            let fields = [hours, total - hours * 60];
            rotation.set_interval(fields);
            assert_eq!(rotation.interval_parts(), fields);
            rotation.restart(100);
            assert_eq!(rotation.next, 100 + u64::from(total) * 60);
        }
        rotation.set_interval([0, 60]);
        assert_eq!(rotation.interval_parts(), [1, 0]);
        rotation.set_interval([0, 0]);
        assert_eq!(rotation.interval_parts(), [1, 0]);
        rotation.set_interval([25, 61]);
        assert_eq!(rotation.interval_parts(), [24, 60]);
    }

    #[test]
    fn excluded_presets_can_play_manually_but_never_rotate() {
        let mut cfg = Settings::default();
        cfg.state.display_composition.layers.push(Layer::default());
        for name in ["First", "Second", "Third", "Fourth"] {
            cfg.create_preset(name.into());
        }
        let mut legacy = serde_json::to_value(&cfg).unwrap();
        for p in legacy["DisplayPresets"].as_array_mut().unwrap() {
            p.as_object_mut().unwrap().remove("SkipRotation");
        }
        let mut cfg: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(cfg.rotation_choices().count(), 4);
        cfg.display_presets[1].skip_rotation = true;
        cfg.display_presets[3].skip_rotation = true;
        cfg.display_presets[1].name = "Renamed".into();
        cfg.rotation.mode = 1;
        for (manual, expected) in [(0, 2), (1, 2), (2, 0), (3, 0)] {
            cfg.select_preset(manual);
            assert_eq!(cfg.selected_preset(), Some(manual));
            assert_eq!(cfg.rotation_index(1), Some(expected));
        }
        cfg.rotation.mode = 2;
        for i in 0..4 {
            cfg.select_preset(i);
            for _ in 0..32 {
                let next = cfg.rotation_index(1).unwrap();
                assert!(matches!(next, 0 | 2));
                assert_ne!(next, i);
            }
        }
        cfg.display_presets[2].skip_rotation = true;
        for mode in [1, 2] {
            cfg.rotation.mode = mode;
            assert_eq!(cfg.rotation_index(1), None);
        }
    }

    #[test]
    fn rotation_waits_skips_empty_presets_and_preserves_drafts() {
        let mut cfg = Settings::default();
        cfg.state.display_composition.layers.push(Layer::default());
        cfg.create_preset("First".into());
        cfg.create_blank_preset("Empty".into());
        assert_eq!(cfg.rotation_index(9999), None);
        cfg.rotation.mode = 1;
        cfg.rotation.hours = 0.5;
        cfg.rotation.restart(100);
        assert_eq!(cfg.rotation.next, 1900);
        assert_eq!(cfg.rotation_index(1900), None);
        cfg.state.display_composition.layers.push(Layer::default());
        cfg.create_preset("Third".into());
        assert_eq!(cfg.rotation_index(1899), None);
        assert_eq!(cfg.rotation_index(1900), Some(0));
        cfg.select_preset(0);
        assert_eq!(cfg.rotation_index(1900), Some(2));
        cfg.create_preset("Fourth".into());
        cfg.rotation.mode = 2;
        for _ in 0..32 {
            assert!(matches!(cfg.rotation_index(1900), Some(0 | 2)));
        }
        cfg.state.display_enabled = false;
        assert_eq!(cfg.rotation_index(1900), None);
        cfg.state.display_enabled = true;
        cfg.state.display_composition.layers[0].x += 1.;
        assert_eq!(cfg.rotation_index(1900), None);
    }
}
