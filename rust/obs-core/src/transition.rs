//! Transitions: blend the picture of the old scene into the picture of the
//! new scene during a scene switch. Counterpart of the
//! `OBS_SOURCE_TYPE_TRANSITION` source type in `obs-transition.c`.
//!
//! A transition has a type id and is created from settings by a factory in
//! the registry (`Registry::create_transition`). `OBSContext::switch_scene`
//! creates one and `tick_video` calls `blend` for each frame of the switch
//! while `progress` is below 1.0.

use crate::data::Data;
use obs_graphics::Canvas;

/// One transition type.
pub trait Transition: Send + Sync {
    /// Unique type id, for example `"fade"`.
    fn id(&self) -> &'static str;

    /// Apply new settings.
    fn update(&self, _settings: &Data) {}

    /// True when the switch must happen at once (no blend frames).
    fn instant(&self) -> bool {
        false
    }

    /// Blend `from` (picture before the switch) and `to` (picture after the
    /// switch) into `out`. `progress` runs from 0.0 (only `from`) to 1.0
    /// (only `to`). All canvases have the same size.
    fn blend(&self, from: &Canvas, to: &Canvas, progress: f32, out: &mut Canvas);

    /// Audio weights of the old scene and the new scene at `progress`, as
    /// `(from, to)` gains in 0..=1. The default is a linear crossfade; a cut
    /// never reaches the blend path.
    fn audio_gain(&self, progress: f32) -> (f32, f32) {
        let p = progress.clamp(0.0, 1.0);
        (1.0 - p, p)
    }
}

/// The transition a context uses by default, and what a scene collection
/// saves: type id, length in milliseconds and the transition settings.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionSettings {
    pub id: String,
    pub duration_ms: u64,
    pub settings: Data,
}

impl Default for TransitionSettings {
    /// A cut with no length and no settings.
    fn default() -> Self {
        Self {
            id: "cut".to_string(),
            duration_ms: 0,
            settings: Data::new(),
        }
    }
}
