//! Source trait, counterpart of `struct obs_source_info` in `obs-source.h`.
//!
//! In the C code sources implement a callback table. Here each source is a
//! type that implements `Source`. Sources are shared through `SourceRef`
//! (`Arc<dyn Source>`); state that changes after creation lives behind a lock
//! inside the source, because `update` takes `&self`.

use crate::data::Data;
use crate::properties::Properties;
use crate::scene::Scene;
use obs_graphics::Canvas;
use obs_media::{AudioFrame, AudioInfo};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Input,
    Filter,
    Transition,
    Scene,
}

/// What a source can produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SourceCaps {
    pub video: bool,
    pub audio: bool,
}

impl SourceCaps {
    pub const VIDEO: Self = Self {
        video: true,
        audio: false,
    };
    pub const AUDIO: Self = Self {
        video: false,
        audio: true,
    };
    pub const VIDEO_AND_AUDIO: Self = Self {
        video: true,
        audio: true,
    };
}

/// A shared source handle.
pub type SourceRef = Arc<dyn Source>;

/// Source behavior. All methods take `&self` so a source can be shared by
/// several scenes at the same time.
pub trait Source: Send + Sync {
    /// Unique type id, for example `"color_source"`.
    fn id(&self) -> &'static str;

    /// Type of source. Defaults to an input.
    fn kind(&self) -> SourceKind {
        SourceKind::Input
    }

    /// Video/audio capabilities. Defaults to video only.
    fn caps(&self) -> SourceCaps {
        SourceCaps::VIDEO
    }

    /// Settings description for a UI.
    fn properties(&self) -> Properties {
        Properties::new()
    }

    /// Apply new settings, counterpart of `obs_source_update`.
    fn update(&self, _settings: &Data) {}

    /// True when `video_render` writes every pixel of the canvas with an
    /// opaque color. Scenes then render this source directly into the output
    /// and skip the layer buffer, which saves two full-frame copies per frame.
    /// Sources that return true must not leave old pixels in the canvas.
    fn fills_canvas(&self) -> bool {
        false
    }

    /// Draw the current picture into `canvas`. The canvas defines the size.
    /// `time_ns` is the frame timestamp on the context clock.
    fn video_render(&self, _canvas: &mut Canvas, _time_ns: u64) {}

    /// Produce audio for `frames` samples per channel.
    fn audio_render(&self, _info: &AudioInfo, _frames: usize) -> Option<AudioFrame> {
        None
    }

    /// Downcast hook for scenes, counterpart of `obs_scene_from_source`.
    fn as_scene(&self) -> Option<&Scene> {
        None
    }
}
