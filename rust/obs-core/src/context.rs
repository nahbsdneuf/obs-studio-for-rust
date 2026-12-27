//! The context: owns sources, scenes, outputs and the video/audio clock.
//! Counterpart of the global state in `obs.c`.

use crate::audio::AudioSink;
use crate::data::Data;
use crate::encoder::{Encoder, Packet};
use crate::error::{ObsError, Result};
use crate::hotkey::HotkeyRegistry;
use crate::output::{Output, OutputStats};
use crate::registry::Registry;
use crate::scene::Scene;
use crate::signal::{SignalEvent, SignalHub};
use crate::source::SourceRef;
use crate::transition::{Transition, TransitionSettings};
use crate::video::VideoInfo;
use obs_graphics::Canvas;
use obs_media::conversion::convert_frame;
use obs_media::{AudioFrame, AudioInfo, ColorFormat, VideoFrame};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

struct ActiveOutput {
    name: String,
    scene_source: SourceRef,
    encoder: Box<dyn Encoder>,
    output: Box<dyn Output>,
    packets: u64,
    bytes: u64,
}

/// A scene switch that is blending for a while.
struct ActiveTransition {
    /// Scene that was showing before the switch.
    from: SourceRef,
    /// Scene that is showing after the switch.
    to: SourceRef,
    transition: Box<dyn Transition>,
    /// Context time when the switch started.
    start_time_ns: u64,
    /// Length of the blend in nanoseconds.
    duration_ns: u64,
}

/// Render one frame of a running transition: blend the old scene picture and
/// the new scene picture with `progress` (0..1).
fn transition_frame(
    video: &VideoInfo,
    t: &ActiveTransition,
    time_ns: u64,
    progress: f32,
) -> VideoFrame {
    let mut from = Canvas::new(video.output_width, video.output_height);
    t.from.video_render(&mut from, time_ns);
    let mut to = Canvas::new(video.output_width, video.output_height);
    t.to.video_render(&mut to, time_ns);
    let mut canvas = Canvas::new(video.output_width, video.output_height);
    t.transition.blend(&from, &to, progress, &mut canvas);
    let rgba = VideoFrame::from_data(
        ColorFormat::Rgba,
        video.output_width,
        video.output_height,
        time_ns,
        canvas.pixels,
    )
    .expect("canvas size matches frame size");
    if video.format == ColorFormat::Rgba {
        rgba
    } else {
        convert_frame(&rgba, video.format).unwrap_or(rgba)
    }
}

/// Mix the audio of the old scene and the new scene with weights `wf` and
/// `wt`, for example during a fade.
fn blend_audio(from: &AudioFrame, to: &AudioFrame, wf: f32, wt: f32) -> AudioFrame {
    if from.frames != to.frames || from.info.channels != to.info.channels {
        return from.clone();
    }
    let mut out = AudioFrame::silence(from.info, from.frames);
    for (dst, (a, b)) in out.data.iter_mut().zip(from.data.iter().zip(to.data.iter())) {
        *dst = (a * wf + b * wt).clamp(-1.0, 1.0);
    }
    out
}

/// Audio samples per channel that belong to one video frame. Integer
/// division; a remainder of a fraction of a sample is dropped.
pub fn samples_per_video_frame(video: &VideoInfo, audio: &AudioInfo) -> usize {
    if video.fps.num == 0 || audio.channels == 0 {
        return 0;
    }
    ((audio.sample_rate as u64 * video.fps.den as u64) / video.fps.num as u64) as usize
}

/// The running OBS core.
pub struct OBSContext {
    video: VideoInfo,
    audio: AudioInfo,
    registry: Registry,
    sources: BTreeMap<String, SourceRef>,
    /// Settings each source was created with, kept for save/load.
    source_settings: BTreeMap<String, Data>,
    signals: SignalHub,
    hotkeys: HotkeyRegistry,
    outputs: Vec<ActiveOutput>,
    /// Optional monitor tap: scene source and sink (for example speakers).
    monitor: Option<(SourceRef, Box<dyn AudioSink>)>,
    /// Scene that outputs show; changed by `switch_scene`.
    current_scene: Option<String>,
    /// Transition used for scene switches by default; saved in collections.
    default_transition: TransitionSettings,
    /// Running scene switch, if any.
    transition: Option<ActiveTransition>,
    frame_index: u64,
    lock: RwLock<()>,
}

impl OBSContext {
    /// New context with the given video settings and default audio
    /// (48 kHz stereo float).
    pub fn new(video: VideoInfo) -> Self {
        Self {
            video,
            audio: AudioInfo::default(),
            registry: Registry::new(),
            sources: BTreeMap::new(),
            source_settings: BTreeMap::new(),
            signals: SignalHub::new(),
            hotkeys: HotkeyRegistry::new(),
            outputs: Vec::new(),
            monitor: None,
            current_scene: None,
            default_transition: TransitionSettings::default(),
            transition: None,
            frame_index: 0,
            lock: RwLock::new(()),
        }
    }

    /// 1920x1080 at 30 fps, RGBA output.
    pub fn with_defaults() -> Self {
        Self::new(VideoInfo::default())
    }

    pub fn video(&self) -> &VideoInfo {
        &self.video
    }

    /// Change video settings. Call this before you start outputs.
    pub fn set_video(&mut self, video: VideoInfo) {
        self.video = video;
    }

    pub fn audio(&self) -> &AudioInfo {
        &self.audio
    }

    pub fn set_audio(&mut self, audio: AudioInfo) {
        self.audio = audio;
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut Registry {
        &mut self.registry
    }

    pub fn signals(&self) -> &SignalHub {
        &self.signals
    }

    pub fn hotkeys(&self) -> &HotkeyRegistry {
        &self.hotkeys
    }

    // -- sources -----------------------------------------------------------

    /// Create a source from a registered type and settings, counterpart of
    /// `obs_source_create`.
    pub fn create_source(&mut self, source_id: &str, name: &str, settings: &Data) -> Result<SourceRef> {
        if self.sources.contains_key(name) {
            return Err(ObsError::SourceExists(name.to_string()));
        }
        let source = self.registry.create_source(source_id, settings)?;
        let source_ref: SourceRef = Arc::from(source);
        self.sources.insert(name.to_string(), source_ref.clone());
        self.source_settings.insert(name.to_string(), settings.clone());
        self.signals
            .emit(SignalEvent::new("source_create").with_source(name));
        Ok(source_ref)
    }

    /// Create an empty scene, stored as a source named `name` with type
    /// `"scene"`.
    pub fn create_scene(&mut self, name: &str) -> Result<SourceRef> {
        if self.sources.contains_key(name) {
            return Err(ObsError::SourceExists(name.to_string()));
        }
        let scene: SourceRef = Arc::new(Scene::new(name));
        self.sources.insert(name.to_string(), scene.clone());
        self.source_settings.insert(name.to_string(), Data::new());
        self.signals
            .emit(SignalEvent::new("source_create").with_source(name));
        Ok(scene)
    }

    pub fn get_source(&self, name: &str) -> Option<SourceRef> {
        self.sources.get(name).cloned()
    }

    pub fn source(&self, name: &str) -> Result<SourceRef> {
        self.get_source(name)
            .ok_or_else(|| ObsError::SourceNotFound(name.to_string()))
    }

    pub fn remove_source(&mut self, name: &str) -> Result<()> {
        self.sources
            .remove(name)
            .ok_or_else(|| ObsError::SourceNotFound(name.to_string()))?;
        self.source_settings.remove(name);
        Ok(())
    }

    /// Settings a source was created with. Used by save/load to rebuild it.
    pub fn source_settings(&self, name: &str) -> Option<&Data> {
        self.source_settings.get(name)
    }

    /// Replace the settings of an existing source and apply them,
    /// counterpart of `obs_source_update`. The stored settings change too, so
    /// a later save writes the new values. Used by UI properties dialogs.
    pub fn update_source(&mut self, name: &str, settings: &Data) -> Result<()> {
        let source = self.source(name)?;
        source.update(settings);
        self.source_settings.insert(name.to_string(), settings.clone());
        Ok(())
    }

    pub fn source_names(&self) -> Vec<String> {
        self.sources.keys().cloned().collect()
    }

    /// Get a scene by source name, counterpart of `obs_scene_from_source`.
    pub fn scene(&self, name: &str) -> Result<&Scene> {
        self.sources
            .get(name)
            .and_then(|s| s.as_scene())
            .ok_or_else(|| ObsError::SourceNotFound(format!("{name} (not a scene)")))
    }

    // -- scene switches -----------------------------------------------------

    /// Name of the current scene: the scene of the first started output, or
    /// the last scene set with `set_current_scene` or `switch_scene`.
    pub fn current_scene(&self) -> Option<&str> {
        self.current_scene.as_deref()
    }

    /// Change the current scene at once, without a transition. Outputs that
    /// show the old current scene follow the switch.
    pub fn set_current_scene(&mut self, scene: &str) -> Result<()> {
        let new_source = self.source(scene)?;
        if new_source.as_scene().is_none() {
            return Err(ObsError::InvalidSettings(format!("{scene} is not a scene")));
        }
        if self.current_scene.as_deref() == Some(scene) {
            return Ok(());
        }
        self.move_outputs_to(&new_source);
        self.current_scene = Some(scene.to_string());
        self.transition = None;
        Ok(())
    }

    /// Default transition of this context (type id, length, settings).
    /// Scene collections save and load it.
    pub fn default_transition(&self) -> &TransitionSettings {
        &self.default_transition
    }

    /// Set the default transition. Fails when `transition_id` is not a
    /// registered transition type.
    pub fn set_default_transition(
        &mut self,
        transition_id: &str,
        duration_ms: u64,
        settings: &Data,
    ) -> Result<()> {
        let transition = self.registry.create_transition(transition_id, settings)?;
        drop(transition);
        self.default_transition = TransitionSettings {
            id: transition_id.to_string(),
            duration_ms,
            settings: settings.clone(),
        };
        Ok(())
    }

    /// Switch the current scene with a transition: `transition_id` names a
    /// registered transition (`cut`, `fade`, `stinger`), `duration_ms` is its
    /// length. A cut, a length of 0, or a switch without outputs changes at
    /// once. Outputs that show the old current scene follow the switch.
    /// Audio switches at the cut: the new scene's audio starts at once.
    pub fn switch_scene(
        &mut self,
        scene: &str,
        transition_id: &str,
        duration_ms: u64,
        settings: &Data,
    ) -> Result<()> {
        let new_source = self.source(scene)?;
        if new_source.as_scene().is_none() {
            return Err(ObsError::InvalidSettings(format!("{scene} is not a scene")));
        }
        let transition = self.registry.create_transition(transition_id, settings)?;
        if self.current_scene.as_deref() == Some(scene) {
            return Ok(());
        }
        let old_source = self.move_outputs_to(&new_source);
        self.current_scene = Some(scene.to_string());
        self.transition = None;
        let duration_ns = duration_ms.saturating_mul(1_000_000);
        if let Some(from) = old_source {
            if duration_ns > 0 && !transition.instant() {
                let start_time_ns = self.frame_index * self.video.frame_duration_ns();
                self.transition = Some(ActiveTransition {
                    from,
                    to: new_source,
                    transition,
                    start_time_ns,
                    duration_ns,
                });
            }
        }
        self.signals
            .emit(SignalEvent::new("switch_scene").with_source(scene));
        Ok(())
    }

    /// Point every output that shows the old current scene to `new_source`.
    /// Returns the old scene source when at least one output moved.
    fn move_outputs_to(&mut self, new_source: &SourceRef) -> Option<SourceRef> {
        let old_name = self.current_scene.clone()?;
        let old_source = self.get_source(&old_name)?;
        let mut moved = false;
        for out in self.outputs.iter_mut() {
            if Arc::ptr_eq(&out.scene_source, &old_source) {
                out.scene_source = new_source.clone();
                moved = true;
            }
        }
        moved.then_some(old_source)
    }

    // -- outputs and the video clock ---------------------------------------

    /// Start an output that records `scene` with `encoder_id`, counterpart of
    /// `obs_output_start` plus `obs_output_set_video_encoder` and
    /// `obs_output_set_video`.
    pub fn start_output(
        &mut self,
        name: &str,
        output_id: &str,
        encoder_id: &str,
        scene: &str,
        settings: &Data,
    ) -> Result<()> {
        if self.outputs.iter().any(|o| o.name == name) {
            return Err(ObsError::InvalidSettings(format!("output already active: {name}")));
        }
        let scene_source = self.source(scene)?;
        if scene_source.as_scene().is_none() {
            return Err(ObsError::InvalidSettings(format!("{scene} is not a scene")));
        }
        let mut output = self.registry.create_output(output_id)?;
        output.update(settings);
        output.start(&self.video, &self.audio, encoder_id)?;
        let mut encoder = self.registry.create_encoder(encoder_id)?;
        encoder.start(&self.video)?;
        let _guard = self.lock.read().unwrap();
        if self.current_scene.is_none() {
            self.current_scene = Some(scene.to_string());
        }
        self.outputs.push(ActiveOutput {
            name: name.to_string(),
            scene_source,
            encoder,
            output,
            packets: 0,
            bytes: 0,
        });
        self.signals
            .emit(SignalEvent::new("output_start").with_source(name));
        Ok(())
    }

    /// Send the mixed audio of `scene` to `sink` once per video frame, for
    /// example to speakers (monitoring). The sink stops when `close` fails
    /// or when `clear_audio_monitor` is called. Call this before ticking.
    pub fn set_audio_monitor(&mut self, scene: &str, sink: Box<dyn AudioSink>) -> Result<()> {
        let source = self.source(scene)?;
        if source.as_scene().is_none() {
            return Err(ObsError::InvalidSettings(format!("{scene} is not a scene")));
        }
        self.clear_audio_monitor();
        self.monitor = Some((source, sink));
        Ok(())
    }

    /// Stop monitoring and close the sink.
    pub fn clear_audio_monitor(&mut self) {
        if let Some((_, mut sink)) = self.monitor.take() {
            sink.close();
        }
    }

    pub fn has_audio_monitor(&self) -> bool {
        self.monitor.is_some()
    }

    /// Render one video frame and one audio block per active output, encode
    /// the video and send the result. Returns the number of video packets.
    /// Advances the context clock by one frame. A scene that feeds several
    /// outputs, or an output plus the monitor, is mixed only once per frame.
    pub fn tick_video(&mut self) -> Result<usize> {
        let _guard = self.lock.read().unwrap();
        let video = self.video;
        let audio = self.audio;
        let time_ns = self.frame_index * video.frame_duration_ns();
        let samples = samples_per_video_frame(&video, &audio);
        let mut total = 0;
        let mut mixed: Vec<(SourceRef, AudioFrame)> = Vec::new();
        // A running scene switch renders the old and the new scene picture and
        // blends them while the transition time runs.
        let transition = self.transition.as_ref();
        let transition_progress = transition.map(|t| {
            if t.duration_ns == 0 {
                1.0f32
            } else {
                let elapsed = time_ns.saturating_sub(t.start_time_ns);
                (elapsed as f64 / t.duration_ns as f64).clamp(0.0, 1.0) as f32
            }
        });
        // Audio during a running switch: blend the audio of the old scene
        // and the new scene with the transition weights. The blend is made
        // once per frame and shared by outputs and the monitor.
        let transition_audio: Option<AudioFrame> = match (transition, transition_progress) {
            (Some(t), Some(progress)) if progress < 1.0 && samples > 0 => {
                let from_audio = t.from.audio_render(&audio, samples);
                let to_audio = t.to.audio_render(&audio, samples);
                match (from_audio, to_audio) {
                    (Some(from_audio), Some(to_audio)) => {
                        let (wf, wt) = t.transition.audio_gain(progress);
                        Some(blend_audio(&from_audio, &to_audio, wf, wt))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let outputs = &mut self.outputs;
        let monitor = &mut self.monitor;
        for out in outputs.iter_mut() {
            let frame = match (transition, transition_progress) {
                (Some(t), Some(progress))
                    if progress < 1.0 && Arc::ptr_eq(&t.to, &out.scene_source) =>
                {
                    transition_frame(&video, t, time_ns, progress)
                }
                _ => video.render_frame(out.scene_source.as_ref(), time_ns),
            };
            let packets: Vec<Packet> = out.encoder.encode_video(&frame)?;
            for packet in &packets {
                out.output.on_packet(packet)?;
                out.packets += 1;
                out.bytes += packet.data.len() as u64;
                total += 1;
            }
            if samples > 0 {
                let transitioning = match (transition, transition_audio.as_ref()) {
                    (Some(t), Some(_)) => Arc::ptr_eq(&t.to, &out.scene_source),
                    _ => false,
                };
                let audio_frame = if transitioning {
                    transition_audio.clone()
                } else {
                    match mixed
                        .iter()
                        .find(|(source, _)| Arc::ptr_eq(source, &out.scene_source))
                    {
                        Some((_, frame)) => Some(frame.clone()),
                        None => out.scene_source.audio_render(&audio, samples).map(|frame| {
                            mixed.push((out.scene_source.clone(), frame.clone()));
                            frame
                        }),
                    }
                };
                if let Some(audio_frame) = audio_frame {
                    out.output.on_audio(&audio_frame)?;
                }
            }
        }
        let mut monitor_error = None;
        if samples > 0 {
            if let Some((scene_source, sink)) = monitor.as_mut() {
                let frame = match (transition, transition_audio.as_ref()) {
                    (Some(t), Some(frame)) if Arc::ptr_eq(&t.to, scene_source) => {
                        Some(frame.clone())
                    }
                    _ => match mixed
                        .iter()
                        .find(|(source, _)| Arc::ptr_eq(source, scene_source))
                    {
                        Some((_, frame)) => Some(frame.clone()),
                        None => scene_source.audio_render(&audio, samples),
                    },
                };
                if let Some(frame) = frame {
                    if let Err(err) = sink.write(&frame) {
                        monitor_error = Some(err);
                    }
                }
            }
        }
        if let Some(err) = monitor_error {
            crate::log_error!("obs-core", "audio monitor stopped: {err}");
            if let Some((_, mut sink)) = monitor.take() {
                sink.close();
            }
        }
        if transition_progress.map(|p| p >= 1.0).unwrap_or(false) {
            self.transition = None;
        }
        self.frame_index += 1;
        Ok(total)
    }

    /// Mix the audio of one scene for `frames` samples per channel.
    pub fn mix_audio(&self, scene: &str, frames: usize) -> Result<AudioFrame> {
        Ok(self.scene(scene)?.mix_audio(&self.audio, frames))
    }

    /// Current counters of active outputs.
    pub fn outputs(&self) -> Vec<OutputStats> {
        self.outputs
            .iter()
            .map(|o| OutputStats {
                name: o.name.clone(),
                packets: o.packets,
                bytes: o.bytes,
            })
            .collect()
    }

    /// Stop one output and return its final counters.
    pub fn stop_output(&mut self, name: &str) -> Option<OutputStats> {
        let _guard = self.lock.write().unwrap();
        let idx = self.outputs.iter().position(|o| o.name == name)?;
        let mut out = self.outputs.remove(idx);
        out.encoder.stop();
        out.output.stop();
        let stats = OutputStats {
            name: out.name.clone(),
            packets: out.packets,
            bytes: out.bytes,
        };
        self.signals
            .emit(SignalEvent::new("output_stop").with_source(&out.name));
        Some(stats)
    }

    /// Ask the output `output` to save a replay clip to `path`. Returns
    /// `true` when a clip was written, `false` when the output has no
    /// replay buffer, and an error when the output does not exist.
    pub fn save_replay(&mut self, output: &str, path: &str) -> Result<bool> {
        let out = self
            .outputs
            .iter_mut()
            .find(|o| o.name == output)
            .ok_or_else(|| ObsError::OutputNotFound(output.to_string()))?;
        out.output.save_replay(path)
    }

    /// Stop all outputs and return their final counters.
    pub fn stop_all_outputs(&mut self) -> Vec<OutputStats> {
        let names: Vec<String> = self.outputs.iter().map(|o| o.name.clone()).collect();
        names
            .iter()
            .filter_map(|name| self.stop_output(name))
            .collect()
    }

    /// Number of frames ticked so far.
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data;
    use crate::source::{Source, SourceCaps, SourceKind};
    use obs_graphics::{Canvas, Transform};
    use obs_media::{ColorFormat, Fps, VideoFrame};
    use std::sync::Mutex;

    struct Solid(u32);
    impl Source for Solid {
        fn id(&self) -> &'static str {
            "test_solid"
        }
        fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
            let c = self.0;
            canvas.clear([(c >> 24) as u8, (c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
    }

    struct ConstantTone(f32);
    impl Source for ConstantTone {
        fn id(&self) -> &'static str {
            "test_tone"
        }
        fn caps(&self) -> SourceCaps {
            SourceCaps::AUDIO
        }
        fn audio_render(&self, info: &AudioInfo, frames: usize) -> Option<AudioFrame> {
            let mut frame = AudioFrame::silence(*info, frames);
            for sample in frame.data.iter_mut() {
                *sample = self.0;
            }
            Some(frame)
        }
    }

    struct CopyEncoder;
    impl Encoder for CopyEncoder {
        fn id(&self) -> &'static str {
            "test_copy"
        }
        fn start(&mut self, _info: &VideoInfo) -> Result<()> {
            Ok(())
        }
        fn encode_video(&mut self, frame: &VideoFrame) -> Result<Vec<Packet>> {
            Ok(vec![Packet {
                data: frame.data.clone(),
                timestamp_ns: frame.timestamp_ns,
                keyframe: true,
            }])
        }
        fn stop(&mut self) {}
    }

    #[derive(Clone, Default)]
    struct Sink {
        packets: Arc<Mutex<Vec<Packet>>>,
        audio: Arc<Mutex<Vec<AudioFrame>>>,
    }

    /// Monitor sink that records the blocks it gets and counts close calls.
    #[derive(Clone, Default)]
    struct MonitorCapture {
        audio: Arc<Mutex<Vec<AudioFrame>>>,
        closed: Arc<Mutex<u32>>,
    }
    impl AudioSink for MonitorCapture {
        fn write(&mut self, frame: &AudioFrame) -> Result<()> {
            self.audio.lock().unwrap().push(frame.clone());
            Ok(())
        }
        fn close(&mut self) {
            *self.closed.lock().unwrap() += 1;
        }
    }

    struct BlendTransition;
    impl Transition for BlendTransition {
        fn id(&self) -> &'static str {
            "test_blend"
        }
        fn blend(&self, from: &Canvas, to: &Canvas, progress: f32, out: &mut Canvas) {
            for i in 0..out.pixels.len() {
                out.pixels[i] = (from.pixels[i] as f32 * (1.0 - progress)
                    + to.pixels[i] as f32 * progress)
                    .round() as u8;
            }
        }
    }

    struct InstantTransition;
    impl Transition for InstantTransition {
        fn id(&self) -> &'static str {
            "test_cut"
        }
        fn instant(&self) -> bool {
            true
        }
        fn blend(&self, _from: &Canvas, to: &Canvas, _progress: f32, out: &mut Canvas) {
            out.pixels.copy_from_slice(&to.pixels);
        }
    }

    struct CaptureOutput {
        encoder: String,
        sink: Sink,
    }
    impl Output for CaptureOutput {
        fn id(&self) -> &'static str {
            "test_capture"
        }
        fn start(&mut self, _video: &VideoInfo, _audio: &AudioInfo, encoder: &str) -> Result<()> {
            self.encoder = encoder.to_string();
            Ok(())
        }
        fn on_packet(&mut self, packet: &Packet) -> Result<()> {
            self.sink.packets.lock().unwrap().push(packet.clone());
            Ok(())
        }
        fn on_audio(&mut self, frame: &AudioFrame) -> Result<()> {
            self.sink.audio.lock().unwrap().push(frame.clone());
            Ok(())
        }
        fn stop(&mut self) {}
    }

    fn build_context(sink: Sink) -> OBSContext {
        let mut ctx = OBSContext::new(VideoInfo::new(4, 4, Fps::new_unchecked(10, 1)));
        ctx.registry_mut().register_source("solid", |settings: &Data| {
            let color = settings.get_int("color").unwrap_or(0x00FF00FF) as u32;
            Ok(Box::new(Solid(color)) as Box<dyn Source>)
        });
        ctx.registry_mut().register_source("tone", |settings: &Data| {
            let volume = settings.get_float("volume").unwrap_or(0.25) as f32;
            Ok(Box::new(ConstantTone(volume)) as Box<dyn Source>)
        });
        ctx.registry_mut().register_transition("blend", |_s: &Data| {
            Box::new(BlendTransition) as Box<dyn Transition>
        });
        ctx.registry_mut().register_transition("cut", |_s: &Data| {
            Box::new(InstantTransition) as Box<dyn Transition>
        });
        ctx.registry_mut().register_encoder("copy", || Box::new(CopyEncoder));
        ctx.registry_mut().register_output("capture", move || {
            Box::new(CaptureOutput {
                encoder: String::new(),
                sink: sink.clone(),
            })
        });
        ctx
    }

    #[test]
    fn creates_sources_and_scenes() {
        let mut ctx = build_context(Sink::default());
        assert_eq!(ctx.video().output_width, 4);
        let src = ctx.create_source("solid", "red", &data! { "color" => 0xFF0000FFu32 }).unwrap();
        assert_eq!(src.id(), "test_solid");
        assert_eq!(src.kind(), SourceKind::Input);
        assert!(matches!(
            ctx.create_source("solid", "red", &Data::new()),
            Err(ObsError::SourceExists(_))
        ));
        assert!(matches!(
            ctx.create_source("nope", "x", &Data::new()),
            Err(ObsError::UnknownSourceType(_))
        ));

        let scene = ctx.create_scene("main").unwrap();
        assert_eq!(scene.id(), "scene");
        assert_eq!(scene.kind(), SourceKind::Scene);
        assert!(ctx.scene("red").is_err());
        assert!(ctx.scene("main").is_ok());
        assert!(ctx.remove_source("red").is_ok());
        assert!(ctx.remove_source("red").is_err());
    }

    #[test]
    fn switch_scene_blends_then_lands_on_the_new_scene() {
        let sink = Sink::default();
        let mut ctx = build_context(sink.clone());
        let a = ctx.create_scene("A").unwrap();
        let b = ctx.create_scene("B").unwrap();
        let red = ctx
            .create_source("solid", "red", &data! { "color" => 0xFF0000FFu32 })
            .unwrap();
        let blue = ctx
            .create_source("solid", "blue", &data! { "color" => 0x0000FFFFu32 })
            .unwrap();
        a.as_scene().unwrap().add_source(red, Transform::default());
        b.as_scene().unwrap().add_source(blue, Transform::default());
        ctx.start_output("rec", "capture", "copy", "A", &Data::new())
            .unwrap();
        assert_eq!(ctx.current_scene(), Some("A"));
        ctx.tick_video().unwrap();

        // 10 fps: one frame is 100 ms. A 300 ms blend runs over 3 frame steps.
        ctx.switch_scene("B", "blend", 300, &Data::new()).unwrap();
        assert_eq!(ctx.current_scene(), Some("B"));
        for _ in 0..5 {
            ctx.tick_video().unwrap();
        }
        // An instant transition (cut) switches at once even with a length.
        ctx.switch_scene("A", "cut", 300, &Data::new()).unwrap();
        ctx.tick_video().unwrap();
        // set_current_scene switches at once too.
        ctx.set_current_scene("B").unwrap();
        ctx.tick_video().unwrap();
        assert_eq!(ctx.current_scene(), Some("B"));
        ctx.stop_output("rec").unwrap();

        let packets = sink.packets.lock().unwrap();
        let px = |i: usize| {
            let d = &packets[i].data;
            [d[0], d[1], d[2], d[3]]
        };
        assert_eq!(px(0), [255, 0, 0, 255]); // before the switch: scene A
        assert_eq!(px(1), [255, 0, 0, 255]); // progress 0: old picture
        let mid = px(2); // progress 1/3
        assert_eq!(mid, [170, 0, 85, 255]);
        assert_eq!(px(3), [85, 0, 170, 255]); // progress 2/3
        assert_eq!(px(4), [0, 0, 255, 255]); // done: scene B
        assert_eq!(px(5), [0, 0, 255, 255]);
        assert_eq!(px(6), [255, 0, 0, 255]); // cut back to A
        assert_eq!(px(7), [0, 0, 255, 255]); // set_current_scene B

        // A switch without outputs only changes the current scene.
        drop(packets);
        ctx.switch_scene("A", "blend", 300, &Data::new()).unwrap();
        assert_eq!(ctx.current_scene(), Some("A"));
        assert!(matches!(
            ctx.switch_scene("nope", "blend", 300, &Data::new()),
            Err(ObsError::SourceNotFound(_))
        ));
        assert!(matches!(
            ctx.switch_scene("B", "nope", 300, &Data::new()),
            Err(ObsError::UnknownTransition(_))
        ));
        assert!(matches!(
            ctx.set_current_scene("red"),
            Err(ObsError::InvalidSettings(_))
        ));
    }

    #[test]
    fn end_to_end_tick_encodes_video_and_audio() {
        let sink = Sink::default();
        let mut ctx = build_context(sink.clone());
        let scene_src = ctx.create_scene("main").unwrap();
        let red = ctx
            .create_source("solid", "red", &data! { "color" => 0xFF0000FFu32 })
            .unwrap();
        let blue = ctx
            .create_source("solid", "blue", &data! { "color" => 0x0000FFFFu32 })
            .unwrap();
        let tone = ctx
            .create_source("tone", "beep", &data! { "volume" => 0.4f64 })
            .unwrap();
        let scene = scene_src.as_scene().unwrap();
        scene.add_source(red, Transform::default());
        scene.add_source(blue, Transform::default().with_scale(0.5, 0.5));
        // Audio-only source: must not hide the video below it.
        scene.add_source(tone, Transform::default());

        ctx.start_output("rec", "capture", "copy", "main", &Data::new())
            .unwrap();
        assert_eq!(ctx.tick_video().unwrap(), 1);
        assert!(matches!(
            ctx.start_output("rec", "capture", "copy", "main", &Data::new()),
            Err(ObsError::InvalidSettings(_))
        ));
        ctx.stop_output("rec").unwrap();
        ctx.stop_all_outputs();

        {
            let packets = sink.packets.lock().unwrap();
            assert_eq!(packets.len(), 1);
            // 4x4 RGBA frame: corner (0,0) is red, center (1,1) is the
            // blue item scaled to 0.5 around the frame center.
            let data = &packets[0].data;
            assert_eq!(data.len(), 4 * 4 * 4);
            assert_eq!(&data[0..4], &[255, 0, 0, 255]);
            let inner = (1 * 4 + 1) * 4;
            assert_eq!(&data[inner..inner + 4], &[0, 0, 255, 255]);
        }

        // Audio: 48 kHz / 10 fps = 4800 samples per channel per tick.
        {
            let audio = sink.audio.lock().unwrap();
            assert_eq!(audio.len(), 1);
            let frame = &audio[0];
            assert_eq!(frame.frames, 4800);
            assert_eq!(frame.info.channels, 2);
            assert!((frame.peak() - 0.4).abs() < 1e-6);
        }

        // Monitor: gets the same mixed block as the output, and the tone
        // source renders only once per tick (4800 samples, not 9600).
        {
            let sink2 = Sink::default();
            let mut ctxm = build_context(sink2.clone());
            let sc = ctxm.create_scene("main").unwrap();
            let tone = ctxm.create_source("tone", "beep", &data! { "volume" => 0.4f64 }).unwrap();
            sc.as_scene().unwrap().add_source(tone, Transform::default());
            let mon = MonitorCapture::default();
            ctxm.set_audio_monitor("main", Box::new(mon.clone())).unwrap();
            assert!(ctxm.has_audio_monitor());
            ctxm.start_output("rec", "capture", "copy", "main", &Data::new()).unwrap();
            ctxm.tick_video().unwrap();
            {
                let out_audio = sink2.audio.lock().unwrap();
                let mon_audio = mon.audio.lock().unwrap();
                assert_eq!(out_audio.len(), 1);
                assert_eq!(mon_audio.len(), 1);
                assert_eq!(out_audio[0], mon_audio[0]);
                assert!((mon_audio[0].peak() - 0.4).abs() < 1e-6);
            }
            let second = MonitorCapture::default();
            ctxm.set_audio_monitor("main", Box::new(second.clone())).unwrap();
            assert_eq!(*mon.closed.lock().unwrap(), 1);
            ctxm.clear_audio_monitor();
            assert!(!ctxm.has_audio_monitor());
            assert_eq!(*second.closed.lock().unwrap(), 1);
            ctxm.stop_output("rec").unwrap();
        }

        // Explicit mix on a scene without audio sources is silence.
        let mut ctx2 = build_context(Sink::default());
        let scene2 = ctx2.create_scene("main").unwrap();
        let red = ctx2.create_source("solid", "red", &Data::new()).unwrap();
        scene2.as_scene().unwrap().add_source(red, Transform::default());
        let mix = ctx2.mix_audio("main", 4).unwrap();
        assert_eq!(mix.peak(), 0.0);
        let _ = ColorFormat::Rgba;
    }
}
