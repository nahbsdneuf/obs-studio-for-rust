//! Hotkey registry, counterpart of `obs-hotkey.c`.

use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotkey {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Default)]
pub struct HotkeyRegistry {
    hotkeys: Mutex<Vec<Hotkey>>,
}

impl HotkeyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a hotkey. Duplicate ids are ignored.
    pub fn register(&self, id: &str, name: &str, description: &str) -> bool {
        let mut hotkeys = self.hotkeys.lock().unwrap();
        if hotkeys.iter().any(|h| h.id == id) {
            return false;
        }
        hotkeys.push(Hotkey {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
        });
        true
    }

    pub fn list(&self) -> Vec<Hotkey> {
        self.hotkeys.lock().unwrap().clone()
    }

    pub fn len(&self) -> usize {
        self.hotkeys.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_duplicate_ids() {
        let reg = HotkeyRegistry::new();
        assert!(reg.register("setup.stream.start", "Start streaming", ""));
        assert!(!reg.register("setup.stream.start", "Duplicate", ""));
        assert_eq!(reg.len(), 1);
    }
}
