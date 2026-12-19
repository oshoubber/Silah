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
        let mut choices = self
            .display_presets
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.scene.layers.is_empty())
            .map(|(i, _)| i);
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
