//! A separate, bounded edit timeline for each editable page.
use eframe::egui::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Direction {
    Undo,
    Redo,
}

pub fn shortcut(ui: &Ui) -> Option<Direction> {
    if !ui.is_enabled()
        || ui.ctx().text_edit_focused()
        || !ui.memory(|m| m.allows_interaction(ui.layer_id()))
        || ui.input(|i| i.pointer.any_down())
    {
        return None;
    }
    ui.input_mut(|i| {
        // Match the longer chord first. egui permits extra Shift on Ctrl+Z.
        if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            || i.consume_key(Modifiers::COMMAND, Key::Y)
        {
            Some(Direction::Redo)
        } else if i.consume_key(Modifiers::COMMAND, Key::Z) {
            Some(Direction::Undo)
        } else {
            None
        }
    })
}

pub struct History<T> {
    past: VecDeque<T>,
    future: Vec<T>,
    dragging: bool,
    typing: Option<Id>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            past: VecDeque::new(),
            future: vec![],
            dragging: false,
            typing: None,
        }
    }
}

impl<T> History<T> {
    pub fn len(&self) -> usize {
        self.past.len()
    }
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn push(&mut self, previous: T) {
        self.past.push_back(previous);
        if self.past.len() > 50 {
            self.past.pop_front();
        }
        self.future.clear();
        self.dragging = false;
        self.typing = None;
    }

    pub fn record(&mut self, ui: &Ui, previous: Option<T>, merge: bool) {
        let (down, pressed) = ui.input(|i| (i.pointer.any_down(), i.pointer.any_pressed()));
        let field = if ui.ctx().text_edit_focused() {
            ui.memory(|m| m.focused())
        } else {
            None
        };
        if pressed {
            self.dragging = false;
        }
        if self.typing != field {
            self.typing = None;
        }
        if let Some(previous) = previous {
            if self.past.is_empty() || !(merge || self.dragging || self.typing.is_some()) {
                self.push(previous);
            }
            self.future.clear();
            self.dragging = down;
            self.typing = field;
        }
        self.dragging &= down;
    }

    // Exchange only this edit's values. Failed external changes remain retryable.
    pub fn step(&mut self, direction: Direction, swap: impl FnOnce(&mut T) -> bool) -> bool {
        let entry = match direction {
            Direction::Undo => self.past.back_mut(),
            Direction::Redo => self.future.last_mut(),
        };
        if !entry.is_some_and(swap) {
            return false;
        }
        match direction {
            Direction::Undo => self.future.push(self.past.pop_back().unwrap()),
            Direction::Redo => self.past.push_back(self.future.pop().unwrap()),
        }
        self.dragging = false;
        self.typing = None;
        true
    }
}
