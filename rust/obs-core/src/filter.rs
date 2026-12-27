//! Filters: video and audio effects on scene items. Counterpart of the
//! `OBS_SOURCE_TYPE_FILTER` source type and the filter chain of
//! `obs-source.c` (`obs_source_add_filter`).
//!
//! A filter has a type id and is created from settings by a factory in the
//! registry (`Registry::create_filter`). Scene items hold a filter chain (a
//! `Vec` of `FilterEntry`); `Scene::render` calls `Filter::video` on the item
//! layer picture in chain order and `Scene::mix_audio` calls `Filter::audio`
//! on the item audio block before volume, mute and sync offset.

use crate::data::Data;
use crate::properties::Properties;
use obs_graphics::Canvas;
use obs_media::{AudioFrame, AudioInfo};

/// One filter type: video, audio or both.
pub trait Filter: Send + Sync {
    /// Unique type id, for example `"chroma_key"`.
    fn id(&self) -> &'static str;

    /// Settings description for a UI.
    fn properties(&self) -> Properties {
        Properties::new()
    }

    /// Apply new settings, counterpart of `obs_source_update` on a filter.
    fn update(&self, _settings: &Data) {}

    /// Change the layer picture in place. `time_ns` is the frame timestamp.
    fn video(&self, _canvas: &mut Canvas, _time_ns: u64) {}

    /// Change one audio block of the item and return it.
    fn audio(&self, _info: &AudioInfo, frame: AudioFrame) -> AudioFrame {
        frame
    }
}

/// One filter in a chain: the filter plus the settings it was created with
/// (kept so a scene collection can save and rebuild it).
pub struct FilterEntry {
    pub settings: Data,
    pub filter: Box<dyn Filter>,
}

impl FilterEntry {
    pub fn new(filter: Box<dyn Filter>, settings: &Data) -> Self {
        Self {
            settings: settings.clone(),
            filter,
        }
    }

    pub fn id(&self) -> &'static str {
        self.filter.id()
    }
}
