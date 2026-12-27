//! Scene and scene items, counterpart of `obs-scene.c`.

use crate::audio::AudioSettings;
use crate::data::Data;
use crate::filter::{Filter, FilterEntry};
use crate::source::{Source, SourceCaps, SourceKind, SourceRef};
use obs_graphics::{Canvas, Transform};
use obs_media::{AudioFrame, AudioInfo};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, RwLock};

/// One source placed in a scene.
#[derive(Clone)]
pub struct SceneItem {
    pub source: SourceRef,
    pub transform: Transform,
    pub visible: bool,
    /// Volume, mute and sync offset used when the scene mixes audio.
    pub audio: AudioSettings,
    /// Delay/skip buffers for the sync offset. Shared by clones of the item
    /// so the scene's state stays in step with `items()` snapshots.
    state: Arc<Mutex<ItemAudioState>>,
    /// Filter chain (video and audio effects) of the item. Shared by clones
    /// like `state`.
    filters: Arc<Mutex<Vec<FilterEntry>>>,
}

impl SceneItem {
    /// Number of filters in the item chain.
    pub fn filter_count(&self) -> usize {
        self.filters.lock().unwrap().len()
    }

    /// Filter type ids in chain order.
    pub fn filter_ids(&self) -> Vec<&'static str> {
        self.filters.lock().unwrap().iter().map(|e| e.id()).collect()
    }

    /// (type id, settings) of each filter, for saving.
    pub fn filter_summaries(&self) -> Vec<(String, Data)> {
        self.filters
            .lock()
            .unwrap()
            .iter()
            .map(|e| (e.id().to_string(), e.settings.clone()))
            .collect()
    }
}

/// Running state of the sync offset of one item.
struct ItemAudioState {
    /// Offset the buffers were built for. `None` before the first block.
    offset_ms: Option<i32>,
    /// Samples still to drop for a negative offset.
    skip_remaining: usize,
    /// Delay lines, one per channel.
    buffers: Vec<VecDeque<f32>>,
}

impl ItemAudioState {
    fn new() -> Self {
        Self {
            offset_ms: None,
            skip_remaining: 0,
            buffers: Vec::new(),
        }
    }

    /// Apply mute, sync offset and volume. Returns `None` when muted.
    fn process(&mut self, frame: &AudioFrame, settings: AudioSettings, info: &AudioInfo) -> Option<AudioFrame> {
        let settings = settings.sanitized();
        if settings.muted || frame.frames == 0 || info.channels == 0 {
            return None;
        }
        let channels = info.channels as usize;
        let frames = frame.frames;
        let rate = info.sample_rate as i64;

        if self.offset_ms != Some(settings.sync_offset_ms) {
            self.offset_ms = Some(settings.sync_offset_ms);
            self.buffers = vec![VecDeque::new(); channels];
            self.skip_remaining = if settings.sync_offset_ms < 0 {
                ((-settings.sync_offset_ms as i64 * rate) / 1000) as usize
            } else {
                0
            };
        }

        let mut out = AudioFrame::silence(*info, frames);
        if self.offset_ms.unwrap_or(0) < 0 {
            // Advance: drop the first samples of the source, then pad the
            // tail with silence so the block keeps its length.
            let skip = self.skip_remaining.min(frames);
            self.skip_remaining -= skip;
            for c in 0..channels {
                let src = frame.channel(c).unwrap_or(&[]);
                let dst = out.channel_mut(c).unwrap();
                let n = frames - skip;
                if n > 0 && src.len() >= frames {
                    dst[..n].copy_from_slice(&src[skip..frames]);
                }
            }
        } else {
            // Delay: push new samples and pop what was pushed `delay`
            // samples ago. The buffer starts empty, so the first `delay`
            // samples are silence.
            let delay = ((self.offset_ms.unwrap_or(0) as i64 * rate) / 1000) as usize;
            for c in 0..channels {
                let src = frame.channel(c).unwrap_or(&[]);
                let dst = out.channel_mut(c).unwrap();
                let buf = &mut self.buffers[c];
                for i in 0..frames {
                    buf.push_back(src.get(i).copied().unwrap_or(0.0));
                    if buf.len() > delay {
                        dst[i] = buf.pop_front().unwrap_or(0.0);
                    }
                }
            }
        }
        if (settings.volume - 1.0).abs() > f32::EPSILON {
            for sample in out.data.iter_mut() {
                *sample *= settings.volume;
            }
        }
        Some(out)
    }
}

/// A scene: an ordered list of items (bottom first) plus compositing.
pub struct Scene {
    name: String,
    items: RwLock<Vec<SceneItem>>,
    /// Reused layer canvas. Allocating a full HD frame for every item and
    /// every frame is slow on low-end machines, so one buffer is kept and
    /// cleared before each item.
    scratch: Mutex<Canvas>,
}

impl Scene {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            items: RwLock::new(Vec::new()),
            scratch: Mutex::new(Canvas::new(0, 0)),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Add a source on top of the scene. Returns the new item index.
    pub fn add_source(&self, source: SourceRef, transform: Transform) -> usize {
        let mut items = self.items.write().unwrap();
        items.push(SceneItem {
            source,
            transform,
            visible: true,
            audio: AudioSettings::default(),
            state: Arc::new(Mutex::new(ItemAudioState::new())),
            filters: Arc::new(Mutex::new(Vec::new())),
        });
        items.len() - 1
    }

    /// Add `filter` at the end of the filter chain of item `index`.
    pub fn add_filter(&self, index: usize, filter: Box<dyn Filter>, settings: &Data) -> bool {
        let items = self.items.read().unwrap();
        match items.get(index) {
            Some(item) => {
                item.filters
                    .lock()
                    .unwrap()
                    .push(FilterEntry::new(filter, settings));
                true
            }
            None => false,
        }
    }

    /// Number of filters on item `index` (0 when the item does not exist).
    pub fn filter_count(&self, index: usize) -> usize {
        self.items
            .read()
            .unwrap()
            .get(index)
            .map(SceneItem::filter_count)
            .unwrap_or(0)
    }

    /// Remove all filters from item `index`.
    pub fn clear_filters(&self, index: usize) -> bool {
        match self.items.read().unwrap().get(index) {
            Some(item) => {
                item.filters.lock().unwrap().clear();
                true
            }
            None => false,
        }
    }

    /// Replace the settings of filter `filter_index` on item `index` and
    /// apply them, counterpart of `obs_source_update` on a filter. Used by
    /// UI properties dialogs.
    pub fn update_filter(&self, index: usize, filter_index: usize, settings: &Data) -> bool {
        let items = self.items.read().unwrap();
        let Some(item) = items.get(index) else {
            return false;
        };
        let mut filters = item.filters.lock().unwrap();
        let Some(entry) = filters.get_mut(filter_index) else {
            return false;
        };
        entry.filter.update(settings);
        entry.settings = settings.clone();
        true
    }

    /// Remove filter `filter_index` from the chain of item `index`.
    pub fn remove_filter(&self, index: usize, filter_index: usize) -> bool {
        let items = self.items.read().unwrap();
        let Some(item) = items.get(index) else {
            return false;
        };
        let mut filters = item.filters.lock().unwrap();
        if filter_index >= filters.len() {
            return false;
        }
        filters.remove(filter_index);
        true
    }

    pub fn remove_item(&self, index: usize) -> Option<SceneItem> {
        let mut items = self.items.write().unwrap();
        (index < items.len()).then(|| items.remove(index))
    }

    /// Snapshot of the items in draw order.
    pub fn items(&self) -> Vec<SceneItem> {
        self.items.read().unwrap().clone()
    }

    pub fn item_count(&self) -> usize {
        self.items.read().unwrap().len()
    }

    pub fn set_visible(&self, index: usize, visible: bool) -> bool {
        let mut items = self.items.write().unwrap();
        match items.get_mut(index) {
            Some(item) => {
                item.visible = visible;
                true
            }
            None => false,
        }
    }

    pub fn set_transform(&self, index: usize, transform: Transform) -> bool {
        let mut items = self.items.write().unwrap();
        match items.get_mut(index) {
            Some(item) => {
                item.transform = transform;
                true
            }
            None => false,
        }
    }

    /// Move item `from` to position `to` in draw order.
    pub fn move_item(&self, from: usize, to: usize) -> bool {
        let mut items = self.items.write().unwrap();
        if from >= items.len() || to >= items.len() {
            return false;
        }
        let item = items.remove(from);
        items.insert(to, item);
        true
    }

    /// Replace the audio settings (volume, mute, sync offset) of an item.
    pub fn set_audio_settings(&self, index: usize, settings: AudioSettings) -> bool {
        let mut items = self.items.write().unwrap();
        match items.get_mut(index) {
            Some(item) => {
                item.audio = settings.sanitized();
                true
            }
            None => false,
        }
    }

    pub fn audio_settings(&self, index: usize) -> Option<AudioSettings> {
        self.items.read().unwrap().get(index).map(|item| item.audio)
    }

    /// Set the linear volume (`0.0` silent, `1.0` unchanged, max `2.0`).
    pub fn set_volume(&self, index: usize, volume: f32) -> bool {
        let mut items = self.items.write().unwrap();
        match items.get_mut(index) {
            Some(item) => {
                let mut settings = item.audio;
                settings.volume = volume;
                item.audio = settings.sanitized();
                true
            }
            None => false,
        }
    }

    pub fn set_muted(&self, index: usize, muted: bool) -> bool {
        let mut items = self.items.write().unwrap();
        match items.get_mut(index) {
            Some(item) => {
                item.audio.muted = muted;
                true
            }
            None => false,
        }
    }

    /// Positive values delay the source, negative values skip its start.
    pub fn set_sync_offset_ms(&self, index: usize, offset_ms: i32) -> bool {
        let mut items = self.items.write().unwrap();
        match items.get_mut(index) {
            Some(item) => {
                item.audio.sync_offset_ms = offset_ms.clamp(-60_000, 60_000);
                true
            }
            None => false,
        }
    }

    /// Composite all visible items with video into `canvas`, bottom item
    /// first. Audio-only sources draw nothing and are skipped.
    pub fn render(&self, canvas: &mut Canvas, time_ns: u64) {
        let mut scratch = self.scratch.lock().unwrap();
        if scratch.width != canvas.width || scratch.height != canvas.height {
            *scratch = Canvas::new(canvas.width, canvas.height);
        }
        for item in self.items() {
            if !item.visible || !item.source.caps().video {
                continue;
            }
            let filtered = item.filter_count() > 0;
            // A full-screen opaque source with no transform and no filters
            // draws straight into the output: no layer clear, no layer copy.
            if !filtered && item.transform.is_identity() && item.source.fills_canvas() {
                item.source.video_render(canvas, time_ns);
                continue;
            }
            scratch.pixels.fill(0);
            item.source.video_render(&mut scratch, time_ns);
            if filtered {
                for entry in item.filters.lock().unwrap().iter() {
                    entry.filter.video(&mut scratch, time_ns);
                }
            }
            if item.transform.is_identity() {
                // Straight copy with alpha blend; keeps pixels below visible
                // through transparent parts (text, images).
                canvas.draw_at(&scratch, 0, 0);
            } else {
                canvas.draw_transformed(&scratch, &item.transform, 1.0);
            }
        }
    }

    /// Mix audio from all visible items into one frame. Each item gets its
    /// volume, mute and sync offset before it is added to the mix.
    pub fn mix_audio(&self, info: &AudioInfo, frames: usize) -> AudioFrame {
        let mut mix = AudioFrame::silence(*info, frames);
        for item in self.items() {
            if !item.visible || !item.source.caps().audio || item.audio.muted {
                continue;
            }
            let Some(mut audio) = item.source.audio_render(info, frames) else {
                continue;
            };
            // Audio filters run before volume, mute and sync offset.
            if item.filter_count() > 0 {
                for entry in item.filters.lock().unwrap().iter() {
                    audio = entry.filter.audio(info, audio);
                }
            }
            let processed = item.state.lock().unwrap().process(&audio, item.audio, info);
            if let Some(processed) = processed {
                mix.mix_into(&processed);
            }
        }
        mix
    }
}

impl Source for Scene {
    fn id(&self) -> &'static str {
        "scene"
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Scene
    }

    fn caps(&self) -> SourceCaps {
        SourceCaps::VIDEO_AND_AUDIO
    }

    fn video_render(&self, canvas: &mut Canvas, time_ns: u64) {
        self.render(canvas, time_ns);
    }

    fn audio_render(&self, info: &AudioInfo, frames: usize) -> Option<AudioFrame> {
        Some(self.mix_audio(info, frames))
    }

    fn as_scene(&self) -> Option<&Scene> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Data;
    use crate::properties::Properties;
    use obs_media::SampleFormat;
    use std::sync::Arc;

    struct Solid([u8; 4]);
    impl Source for Solid {
        fn id(&self) -> &'static str {
            "test_solid"
        }
        fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
            canvas.clear(self.0);
        }
    }

    struct Tone(f32);
    impl Source for Tone {
        fn id(&self) -> &'static str {
            "test_tone"
        }
        fn caps(&self) -> SourceCaps {
            SourceCaps::AUDIO
        }
        fn properties(&self) -> Properties {
            Properties::new()
        }
        fn update(&self, _settings: &Data) {}
        fn audio_render(&self, info: &AudioInfo, frames: usize) -> Option<AudioFrame> {
            let mut frame = AudioFrame::silence(*info, frames);
            for sample in frame.data.iter_mut() {
                *sample = self.0;
            }
            Some(frame)
        }
    }

    fn solid(color: [u8; 4]) -> SourceRef {
        Arc::new(Solid(color))
    }

    #[test]
    fn renders_top_item_last_and_respects_visibility() {
        let scene = Scene::new("main");
        let bottom = scene.add_source(solid([255, 0, 0, 255]), Transform::default());
        let top = scene.add_source(solid([0, 0, 255, 255]), Transform::default().with_scale(0.5, 0.5));
        assert_eq!(scene.item_count(), 2);

        let mut canvas = Canvas::new(4, 4);
        scene.render(&mut canvas, 0);
        // Center is covered by the scaled top item (blue); corner shows red.
        assert_eq!(canvas.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(canvas.pixel(1, 1), [0, 0, 255, 255]);

        scene.set_visible(top, false);
        scene.render(&mut canvas, 0);
        assert_eq!(canvas.pixel(1, 1), [255, 0, 0, 255]);

        // Moving the top item below the bottom item hides the blue again.
        scene.set_visible(top, true);
        assert!(scene.move_item(top, 0));
        scene.render(&mut canvas, 0);
        assert_eq!(canvas.pixel(1, 1), [255, 0, 0, 255]);
        assert!(scene.move_item(bottom, 0));
        assert!(!scene.move_item(9, 0));
    }

    #[test]
    fn volume_and_mute_change_the_mix() {
        let scene = Scene::new("main");
        let tone = scene.add_source(Arc::new(Tone(0.5)), Transform::default());
        let info = AudioInfo::new(48_000, 2);
        assert!((scene.mix_audio(&info, 8).peak() - 0.5).abs() < 1e-6);

        assert!(scene.set_volume(tone, 0.5));
        assert!((scene.mix_audio(&info, 8).peak() - 0.25).abs() < 1e-6);
        assert!(scene.set_volume(tone, 5.0));
        assert_eq!(scene.audio_settings(tone).unwrap().volume, 2.0);
        assert_eq!(scene.mix_audio(&info, 8).peak(), 1.0);

        assert!(scene.set_muted(tone, true));
        assert_eq!(scene.mix_audio(&info, 8).peak(), 0.0);
        assert!(!scene.set_muted(9, true));
        assert!(!scene.set_volume(9, 1.0));
        assert!(scene.audio_settings(9).is_none());
    }

    #[test]
    fn sync_offset_delays_or_skips_the_source() {
        let scene = Scene::new("main");
        let tone = scene.add_source(Arc::new(Tone(0.5)), Transform::default());
        let info = AudioInfo::new(48_000, 2);
        // 10 ms at 48 kHz = 480 samples. Blocks are 100 samples long.
        assert!(scene.set_sync_offset_ms(tone, 10));
        let mut out = Vec::new();
        for _ in 0..8 {
            out.extend_from_slice(scene.mix_audio(&info, 100).channel(0).unwrap());
        }
        assert!(out[..480].iter().all(|s| *s == 0.0), "first 480 samples must be silent");
        assert!(out[480..].iter().all(|s| (*s - 0.5).abs() < 1e-6), "sound starts after the delay");

        // Change the offset: the delay line starts again. Negative offset
        // skips the start of the source once.
        assert!(scene.set_sync_offset_ms(tone, -5));
        let first = scene.mix_audio(&info, 100);
        let second = scene.mix_audio(&info, 100);
        // 5 ms = 240 samples: the first 240 output samples are silent; the
        // third 100-sample block plays its first 60 samples and pads the
        // last 40 with silence to keep the block length.
        let third = scene.mix_audio(&info, 100);
        assert_eq!(first.peak(), 0.0);
        assert_eq!(second.peak(), 0.0);
        assert!(third.channel(0).unwrap()[..60].iter().all(|s| (*s - 0.5).abs() < 1e-6));
        assert!(third.channel(0).unwrap()[60..].iter().all(|s| *s == 0.0));
        assert_eq!(scene.audio_settings(tone).unwrap().sync_offset_ms, -5);
        assert!(!scene.set_sync_offset_ms(9, 5));
    }

    #[test]
    fn filters_change_video_and_audio_of_an_item() {
        use crate::filter::Filter;

        struct InvertRed;
        impl Filter for InvertRed {
            fn id(&self) -> &'static str {
                "test_invert"
            }
            fn video(&self, canvas: &mut Canvas, _time_ns: u64) {
                for p in canvas.pixels.chunks_exact_mut(4) {
                    p[0] = 255 - p[0];
                }
            }
        }
        struct HalfGain;
        impl Filter for HalfGain {
            fn id(&self) -> &'static str {
                "test_half"
            }
            fn audio(&self, _info: &AudioInfo, mut frame: AudioFrame) -> AudioFrame {
                for s in frame.data.iter_mut() {
                    *s *= 0.5;
                }
                frame
            }
        }

        let scene = Scene::new("main");
        scene.add_source(solid([0, 0, 255, 255]), Transform::default());
        let top = scene.add_source(
            solid([10, 20, 30, 255]),
            Transform::default().with_scale(0.25, 0.25),
        );
        let mut canvas = Canvas::new(4, 4);
        scene.render(&mut canvas, 0);
        // The small top item covers only the center pixel (1, 1).
        assert_eq!(canvas.pixel(1, 1), [10, 20, 30, 255]);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 255, 255]);

        assert!(scene.add_filter(top, Box::new(InvertRed), &Data::new()));
        assert_eq!(scene.filter_count(top), 1);
        assert_eq!(scene.items()[top].filter_ids(), vec!["test_invert"]);
        scene.render(&mut canvas, 0);
        assert_eq!(canvas.pixel(1, 1), [245, 20, 30, 255]);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 255, 255]);
        assert!(!scene.add_filter(9, Box::new(InvertRed), &Data::new()));
        assert!(scene.clear_filters(top));
        assert_eq!(scene.filter_count(top), 0);
        assert!(scene.clear_filters(top) ); // still exists, now empty
        assert!(!scene.clear_filters(9));
        scene.render(&mut canvas, 0);
        assert_eq!(canvas.pixel(1, 1), [10, 20, 30, 255]);

        // Audio filter: tone 0.5 halved to 0.25, then item volume 0.5 -> 0.125.
        let audio_scene = Scene::new("audio");
        let tone = audio_scene.add_source(Arc::new(Tone(0.5)), Transform::default());
        let info = AudioInfo::new(48_000, 2);
        assert!(audio_scene.add_filter(tone, Box::new(HalfGain), &Data::new()));
        assert!((audio_scene.mix_audio(&info, 8).peak() - 0.25).abs() < 1e-6);
        assert!(audio_scene.set_volume(tone, 0.5));
        assert!((audio_scene.mix_audio(&info, 8).peak() - 0.125).abs() < 1e-6);
    }

    #[test]
    fn mixes_audio_and_clips() {
        let scene = Scene::new("main");
        scene.add_source(Arc::new(Tone(0.5)), Transform::default());
        scene.add_source(Arc::new(Tone(0.75)), Transform::default());
        let info = AudioInfo {
            sample_rate: 48_000,
            channels: 2,
            format: SampleFormat::F32,
        };
        let mix = scene.mix_audio(&info, 8);
        assert_eq!(mix.frames, 8);
        // 0.5 + 0.75 clips to 1.0.
        assert!((mix.peak() - 1.0).abs() < 1e-6);
        assert_eq!(*mix.channel(0).unwrap(), vec![1.0; 8]);
        assert_eq!(*mix.channel(1).unwrap(), vec![1.0; 8]);
    }
}
