//! Signal hub, counterpart of the `calldata`/`signal_handler` system in
//! `obs.c` and `obs-hotkey.c` (for example `source_create`, `output_start`).

use crate::data::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// One event sent to signal handlers.
#[derive(Debug, Clone)]
pub struct SignalEvent {
    pub name: String,
    pub source: Option<String>,
    pub detail: Value,
}

impl SignalEvent {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            source: None,
            detail: Value::None,
        }
    }

    pub fn with_source(mut self, source: &str) -> Self {
        self.source = Some(source.to_string());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<Value>) -> Self {
        self.detail = detail.into();
        self
    }
}

pub type SignalHandler = Arc<dyn Fn(&SignalEvent) + Send + Sync>;

/// Named callback registry.
#[derive(Clone, Default)]
pub struct SignalHub {
    handlers: Arc<Mutex<HashMap<String, Vec<SignalHandler>>>>,
}

impl SignalHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a handler for `name`.
    pub fn connect<F>(&self, name: &str, handler: F)
    where
        F: Fn(&SignalEvent) + Send + Sync + 'static,
    {
        self.handlers
            .lock()
            .unwrap()
            .entry(name.to_string())
            .or_default()
            .push(Arc::new(handler));
    }

    /// Call all handlers of `event.name`.
    pub fn emit(&self, event: SignalEvent) {
        let handlers = self
            .handlers
            .lock()
            .unwrap()
            .get(&event.name)
            .cloned()
            .unwrap_or_default();
        for handler in handlers {
            handler(&event);
        }
    }

    pub fn handler_count(&self, name: &str) -> usize {
        self.handlers
            .lock()
            .unwrap()
            .get(name)
            .map(Vec::len)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn emits_only_matching_handlers() {
        let hub = SignalHub::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        hub.connect("source_create", move |event| {
            assert!(event.source.is_some());
            hits_clone.fetch_add(1, Ordering::SeqCst);
        });
        hub.connect("output_start", |_| panic!("wrong handler called"));

        hub.emit(SignalEvent::new("source_create").with_source("cam"));
        hub.emit(SignalEvent::new("source_create").with_source("mic"));
        hub.emit(SignalEvent::new("unknown"));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(hub.handler_count("source_create"), 1);
    }
}
