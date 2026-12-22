use super::*;
use std::mem::swap;

// A preset operation changes at most one library item. Keep that item and the
// previous layout, without copying the entire library into each undo entry.
struct Entry {
    index: usize,
    id: String,
    previous: Option<DisplayPreset>,
}

struct Links {
    selected: Option<String>,
    visits: Vec<String>,
}

impl Links {
    fn of(s: &State) -> Self {
        Self {
            selected: s.display_preset_id.clone(),
            visits: s.display_preset_history.clone(),
        }
    }
    fn exchange(&mut self, s: &mut State) {
        swap(&mut self.selected, &mut s.display_preset_id);
        swap(&mut self.visits, &mut s.display_preset_history);
    }
}

pub(super) struct Change {
    scene: Scene,
    custom: Option<Scene>,
    links: Links,
    entry: Option<Entry>,
    detached: BTreeMap<String, Links>,
}

impl Change {
    pub(super) fn exchange(
        &mut self,
        state: &mut State,
        presets: &mut Vec<DisplayPreset>,
        profiles: &mut [Profile],
    ) {
        swap(&mut self.scene, &mut state.display_composition);
        swap(&mut self.custom, &mut state.custom_display);
        self.links.exchange(state);
        if let Some(entry) = &mut self.entry {
            let current = presets
                .iter()
                .position(|p| p.id == entry.id)
                .map(|i| presets.remove(i));
            if let Some(mut previous) = entry.previous.take() {
                // Display undo must not undo later Dashboard rotation choices.
                if let Some(preset) = &current {
                    previous.skip_rotation = preset.skip_rotation;
                }
                presets.insert(entry.index.min(presets.len()), previous);
            } else {
                // The profile may have been saved after creating this preset.
                for profile in profiles.iter() {
                    let s = &profile.state;
                    if s.display_preset_id.as_ref() == Some(&entry.id)
                        || s.display_preset_history.contains(&entry.id)
                    {
                        self.detached.entry(profile.id.clone()).or_insert_with(|| {
                            let mut links = Links::of(s);
                            if links.selected.as_ref() == Some(&entry.id) {
                                links.selected = None;
                                links.visits.clear();
                            }
                            links.visits.retain(|id| id != &entry.id);
                            links
                        });
                    }
                }
            }
            entry.previous = current;
            for profile in profiles {
                if let Some(links) = self.detached.get_mut(&profile.id) {
                    links.exchange(&mut profile.state);
                }
            }
        }
    }
}

impl Studio {
    pub(crate) fn preset_change(&mut self, before: &Settings, after: &Settings) {
        let old = &before.display_presets;
        let new = &after.display_presets;
        let entry = if new.len() > old.len() {
            new.last().map(|p| Entry {
                index: old.len(),
                id: p.id.clone(),
                previous: None,
            })
        } else {
            old.iter()
                .enumerate()
                .find(|(i, p)| new.get(*i) != Some(*p))
                .map(|(index, p)| Entry {
                    index,
                    id: p.id.clone(),
                    previous: Some(p.clone()),
                })
        };
        let s = &before.state;
        if entry.is_none()
            && s.display_preset_id == after.state.display_preset_id
            && s.display_composition == after.state.display_composition
        {
            return;
        }
        let detached = before
            .profiles
            .iter()
            .zip(&after.profiles)
            .filter(|(a, b)| {
                a.state.display_preset_id != b.state.display_preset_id
                    || a.state.display_preset_history != b.state.display_preset_history
            })
            .map(|(a, _)| (a.id.clone(), Links::of(&a.state)))
            .collect();
        self.edits.push(DisplayEdit::Preset(Box::new(Change {
            scene: s.display_composition.clone(),
            custom: s.custom_display.clone(),
            links: Links::of(s),
            entry,
            detached,
        })));
        if s.display_preset_id != after.state.display_preset_id
            || s.display_composition != after.state.display_composition
        {
            let edits = std::mem::take(&mut self.edits);
            self.reset();
            self.edits = edits;
        }
    }
}
