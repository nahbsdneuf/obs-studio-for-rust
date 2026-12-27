//! UI application state and actions.
//!
//! `UiApp` owns the `OBSContext`, the saved UI settings (video/audio
//! profile, recording and streaming settings, replay buffer length, hotkey
//! bindings, collection path) and the running recording/streaming/replay
//! outputs. The native UI (`ui.rs`) calls `action` with JSON-like `Data`
//! requests and reads `state()` for drawing.

use obs_core::data;
use obs_core::json;
use obs_core::prelude::*;
use obs_core::SceneCollection;
use std::path::Path;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Two-parameter result for UI actions (the core prelude exports a
/// one-parameter `Result` that would shadow the standard one here).
type Result<T, E = String> = std::result::Result<T, E>;

/// Register every module the UI offers: built-in, FFmpeg, audio, capture,
/// filters/transitions and streaming services.
pub fn register_all(ctx: &mut OBSContext) {
    obs_builtin::register(ctx);
    obs_ffmpeg::register(ctx);
    obs_audio::register(ctx);
    obs_capture::register(ctx);
    obs_filters::register(ctx);
    obs_services::register(ctx);
}

/// Default UI settings. Video defaults to 1280x720 at 30 fps to stay light on
/// low-end machines.
pub fn default_settings() -> Data {
    let mut video = Data::new();
    video.set("width", 1280i64);
    video.set("height", 720i64);
    video.set("fps", 30i64);

    let mut audio = Data::new();
    audio.set("sample_rate", 48_000i64);
    audio.set("channels", 2i64);

    let mut record = Data::new();
    record.set("dir", "recordings");
    record.set("codec", "libx264");
    record.set("preset", "veryfast");
    record.set("crf", 20i64);
    record.set("audio_bitrate", "160k");

    let mut replay = Data::new();
    replay.set("length_ms", 10_000i64);

    let mut stream = Data::new();
    stream.set("service", "rtmp_custom");
    stream.set("server", "");
    stream.set("stream_key", "");
    stream.set("username", "");
    stream.set("password", "");
    stream.set("url", "");
    stream.set("video_bitrate", "");
    stream.set("audio_bitrate", "");
    stream.set("reconnect", true);
    stream.set("reconnect_delay_ms", 2000i64);
    stream.set("max_reconnects", 3i64);
    stream.set("delay_ms", 0i64);

    let mut data = Data::new();
    data.set("video", Value::Object(video));
    data.set("audio", Value::Object(audio));
    data.set("record", Value::Object(record));
    data.set("replay", Value::Object(replay));
    data.set("stream", Value::Object(stream));
    data.set("hotkeys", Value::Object(Data::new()));
    data
}

/// Recursively merge the keys of `patch` into `base`: objects merge key by
/// key, every other value replaces the old one.
pub fn merge_data(base: &mut Data, patch: &Data) {
    for (key, value) in patch.iter() {
        match (base.get(key).cloned(), value) {
            (Some(Value::Object(mut old)), Value::Object(new)) => {
                merge_data(&mut old, new);
                base.set(key, Value::Object(old));
            }
            _ => {
                base.set(key, value.clone());
            }
        }
    }
}

fn scene_names_of(ctx: &OBSContext) -> Vec<String> {
    ctx.source_names()
        .into_iter()
        .filter(|name| {
            ctx.get_source(name)
                .map(|s| s.as_scene().is_some())
                .unwrap_or(false)
        })
        .collect()
}

fn video_from_settings(settings: &Data) -> Result<VideoInfo, String> {
    let video = settings.get_object("video").cloned().unwrap_or_default();
    let width = video.get_int("width").unwrap_or(1280);
    let height = video.get_int("height").unwrap_or(720);
    let fps = video.get_int("fps").unwrap_or(30);
    if !(16..=7680).contains(&width) {
        return Err("video width must be between 16 and 7680".to_string());
    }
    if !(16..=4320).contains(&height) {
        return Err("video height must be between 16 and 4320".to_string());
    }
    if !(1..=240).contains(&fps) {
        return Err("video fps must be between 1 and 240".to_string());
    }
    let fps = Fps::new(fps as u32, 1)?;
    Ok(VideoInfo::new(width as u32, height as u32, fps))
}

fn audio_from_settings(settings: &Data) -> Result<AudioInfo, String> {
    let audio = settings.get_object("audio").cloned().unwrap_or_default();
    let rate = audio.get_int("sample_rate").unwrap_or(48_000);
    let channels = audio.get_int("channels").unwrap_or(2);
    if !(8_000..=192_000).contains(&rate) {
        return Err("audio sample rate must be between 8000 and 192000".to_string());
    }
    if !(1..=8).contains(&channels) {
        return Err("audio channels must be between 1 and 8".to_string());
    }
    Ok(AudioInfo::new(rate as u32, channels as u32))
}

fn load_settings(path: &str) -> Result<Data, String> {
    let mut settings = default_settings();
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let stored = json::data_from_json(&text)
                .map_err(|e| format!("cannot read settings `{path}`: {e}"))?;
            merge_data(&mut settings, &stored);
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("cannot read settings `{path}`: {err}")),
    }
    Ok(settings)
}

fn property_kind(kind: PropertyType) -> &'static str {
    match kind {
        PropertyType::Bool => "bool",
        PropertyType::Int => "int",
        PropertyType::Float => "float",
        PropertyType::Text => "text",
        PropertyType::List => "list",
        PropertyType::Color => "color",
        PropertyType::Path => "path",
        PropertyType::Button => "button",
    }
}

fn need_str(req: &Data, key: &str) -> Result<String, String> {
    req.get_string(key)
        .map(str::to_string)
        .ok_or_else(|| format!("missing `{key}`"))
}

fn need_index(req: &Data, key: &str) -> Result<usize, String> {
    let value = req
        .get_int(key)
        .ok_or_else(|| format!("missing `{key}`"))?;
    if value < 0 {
        return Err(format!("`{key}` must be 0 or higher"));
    }
    Ok(value as usize)
}

fn finite(value: f64, what: &str) -> Result<f32, String> {
    if value.is_finite() {
        Ok(value as f32)
    } else {
        Err(format!("{what} must be a number"))
    }
}

/// The running UI: context, settings file, output bookkeeping.
pub struct UiApp {
    pub ctx: OBSContext,
    pub settings_path: String,
    pub settings: Data,
    record_path: Option<String>,
    record_started: Option<Instant>,
    stream_started: Option<Instant>,
    replay_dir: Option<String>,
    replay_started: Option<Instant>,
    replay_last_path: Option<String>,
    started: Instant,
}

impl UiApp {
    /// Build the app from the settings file. `collection` loads that scene
    /// collection at once (and stores the path in the settings); without it
    /// a default `Scene` with a background color is created.
    pub fn new(settings_path: &str, collection: Option<&str>) -> Result<Self, String> {
        let mut settings = load_settings(settings_path)?;
        if let Some(path) = collection {
            settings.set("collection_path", path);
        }
        let ctx = build_ctx(&settings)?;
        let mut app = Self {
            ctx,
            settings_path: settings_path.to_string(),
            settings,
            record_path: None,
            record_started: None,
            stream_started: None,
            replay_dir: None,
            replay_started: None,
            replay_last_path: None,
            started: Instant::now(),
        };
        if let Some(path) = collection {
            app.load_collection(path)?;
            app.save_settings()?;
        } else {
            app.create_default_scene()?;
        }
        app.register_hotkeys();
        Ok(app)
    }

    fn create_default_scene(&mut self) -> Result<(), String> {
        if !scene_names_of(&self.ctx).is_empty() {
            return Ok(());
        }
        self.ctx.create_scene("Scene").map_err(|e| e.to_string())?;
        let background = self
            .ctx
            .create_source(
                "color_source",
                "Background",
                &data! { "color" => 0x101828FFu32 },
            )
            .map_err(|e| e.to_string())?;
        if let Ok(scene) = self.ctx.scene("Scene") {
            scene.add_source(background, Transform::default());
        }
        self.ctx
            .set_current_scene("Scene")
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn register_hotkeys(&self) {
        let hotkeys = self.ctx.hotkeys();
        hotkeys.register("ui.toggle_record", "Start/Stop recording", "");
        hotkeys.register("ui.toggle_stream", "Start/Stop streaming", "");
        for scene in scene_names_of(&self.ctx) {
            hotkeys.register(
                &format!("ui.switch_scene:{scene}"),
                &format!("Switch to scene {scene}"),
                "",
            );
        }
    }

    pub fn save_settings(&self) -> Result<(), String> {
        let mut text = json::data_to_json_pretty(&self.settings);
        text.push('\n');
        std::fs::write(&self.settings_path, text)
            .map_err(|e| format!("cannot write settings `{}`: {e}", self.settings_path))
    }

    /// Load a scene collection into a fresh context (the current video and
    /// audio settings stay). The running outputs must be stopped first.
    pub fn load_collection(&mut self, path: &str) -> Result<(), String> {
        if self.has_active_outputs() {
            return Err("stop recording and streaming before loading a collection".to_string());
        }
        let collection = SceneCollection::load_file(path)
            .map_err(|e| format!("cannot load collection `{path}`: {e}"))?;
        let mut ctx = build_ctx(&self.settings)?;
        collection
            .apply(&mut ctx)
            .map_err(|e| format!("cannot apply collection `{path}`: {e}"))?;
        let scenes = scene_names_of(&ctx);
        let scene = collection
            .current_scene
            .clone()
            .filter(|name| ctx.scene(name).is_ok())
            .or_else(|| scenes.first().cloned())
            .ok_or_else(|| format!("collection `{path}` has no scene"))?;
        ctx.set_current_scene(&scene).map_err(|e| e.to_string())?;
        self.ctx = ctx;
        self.settings.set("collection_path", path);
        self.register_hotkeys();
        Ok(())
    }

    pub fn has_active_outputs(&self) -> bool {
        !self.ctx.outputs().is_empty()
    }

    /// True while the output called `name` (`record`, `stream`, `replay`)
    /// is running.
    pub fn output_active(&self, name: &str) -> bool {
        self.output_stats(name).is_some()
    }

    fn output_stats(&self, name: &str) -> Option<OutputStats> {
        self.ctx
            .outputs()
            .into_iter()
            .find(|output| output.name == name)
    }

    /// Render one frame into the running outputs. Called by the UI loop
    /// at the video frame rate while a recording, stream or replay buffer is
    /// active.
    pub fn tick(&mut self) {
        if self.ctx.outputs().is_empty() {
            return;
        }
        if let Err(err) = self.ctx.tick_video() {
            eprintln!("obs ui: pipeline error: {err}; outputs stopped");
            self.ctx.stop_all_outputs();
            self.record_path = None;
            self.record_started = None;
            self.stream_started = None;
            if let Some(dir) = self.replay_dir.take() {
                let _ = std::fs::remove_dir_all(dir);
            }
            self.replay_started = None;
        }
    }

    fn scene_handle(&self, name: &str) -> Result<SourceRef, String> {
        let source = self.ctx.source(name).map_err(|e| e.to_string())?;
        if source.as_scene().is_none() {
            return Err(format!("`{name}` is not a scene"));
        }
        Ok(source)
    }

    fn source_name(&self, target: &SourceRef) -> Option<String> {
        for name in self.ctx.source_names() {
            if let Some(source) = self.ctx.get_source(&name) {
                if Arc::ptr_eq(&source, target) {
                    return Some(name);
                }
            }
        }
        None
    }

    /// Remove every scene item that shows the source named `name`.
    fn detach_source(&mut self, name: &str) {
        let Some(target) = self.ctx.get_source(name) else {
            return;
        };
        for scene_name in scene_names_of(&self.ctx) {
            let Ok(handle) = self.ctx.source(&scene_name) else {
                continue;
            };
            let Some(scene) = handle.as_scene() else {
                continue;
            };
            let items = scene.items();
            for (index, item) in items.iter().enumerate().rev() {
                if Arc::ptr_eq(&item.source, &target) {
                    scene.remove_item(index);
                }
            }
        }
    }

    // -- preview and state --------------------------------------------------

    /// Render the current scene and return RGBA pixels, at most `max_width`
    /// pixels wide, as `(width, height, rgba)`. The native preview blits these
    /// directly. Previews show hard cuts; transitions play on the outputs.
    pub fn preview_rgba(&self, max_width: u32) -> (u32, u32, Vec<u8>) {
        let time_ns = self.started.elapsed().as_nanos() as u64;
        let video = *self.ctx.video();
        let (width, height) = (video.output_width.max(1), video.output_height.max(1));
        let mut canvas = Canvas::new(width, height);
        if let Some(name) = self.ctx.current_scene() {
            if let Ok(source) = self.ctx.source(name) {
                source.video_render(&mut canvas, time_ns);
            }
        }
        let target_width = max_width.clamp(16, 3840).min(width);
        let target_height = ((height as u64 * target_width as u64 / width as u64).max(1)) as u32;
        let pixels = if (target_width, target_height) == (width, height) {
            canvas.pixels
        } else {
            crate::png::downscale_rgba(width, height, &canvas.pixels, target_width, target_height)
        };
        (target_width, target_height, pixels)
    }

    /// Current audio peak of one scene item (volume applied, 0 when muted or
    /// silent). Used by the mixer level meters.
    pub fn item_peak(&self, scene: &str, index: usize, frames: usize) -> f32 {
        let Ok(handle) = self.ctx.source(scene) else {
            return 0.0;
        };
        let Some(scene) = handle.as_scene() else {
            return 0.0;
        };
        let items = scene.items();
        let Some(item) = items.get(index) else {
            return 0.0;
        };
        if item.audio.muted || !item.source.caps().audio {
            return 0.0;
        }
        match item.source.audio_render(&self.ctx.audio(), frames.max(1)) {
            Some(frame) => frame.peak() * item.audio.volume,
            None => 0.0,
        }
    }

    /// Full state for the native UI as JSON-ready `Data`.
    pub fn state(&self) -> Data {
        let video = self.ctx.video();
        let audio = self.ctx.audio();
        let names = self.ctx.source_names();

        let mut video_data = Data::new();
        video_data.set("width", video.output_width as i64);
        video_data.set("height", video.output_height as i64);
        video_data.set("fps", video.fps.value());
        video_data.set("fps_text", video.fps.to_string());

        let mut audio_data = Data::new();
        audio_data.set("sample_rate", audio.sample_rate as i64);
        audio_data.set("channels", audio.channels as i64);

        let mut scenes = Vec::new();
        let mut sources = Vec::new();
        for name in &names {
            let Some(source) = self.ctx.get_source(name) else {
                continue;
            };
            let caps = source.caps();
            let mut caps_data = Data::new();
            caps_data.set("video", caps.video);
            caps_data.set("audio", caps.audio);
            if let Some(scene) = source.as_scene() {
                let mut items = Vec::new();
                for (index, item) in scene.items().iter().enumerate() {
                    let mut obj = Data::new();
                    obj.set("index", index as i64);
                    obj.set(
                        "source",
                        self.source_name(&item.source).unwrap_or_default(),
                    );
                    obj.set("id", item.source.id());
                    let item_caps = item.source.caps();
                    let mut item_caps_data = Data::new();
                    item_caps_data.set("video", item_caps.video);
                    item_caps_data.set("audio", item_caps.audio);
                    obj.set("caps", Value::Object(item_caps_data));
                    obj.set("visible", item.visible);
                    let t = &item.transform;
                    let mut td = Data::new();
                    td.set("x", t.pos.x as f64);
                    td.set("y", t.pos.y as f64);
                    td.set("scale_x", t.scale.x as f64);
                    td.set("scale_y", t.scale.y as f64);
                    td.set("rotation", t.rotation_deg as f64);
                    let mut crop = Data::new();
                    crop.set("left", t.crop.left as i64);
                    crop.set("top", t.crop.top as i64);
                    crop.set("right", t.crop.right as i64);
                    crop.set("bottom", t.crop.bottom as i64);
                    td.set("crop", Value::Object(crop));
                    obj.set("transform", Value::Object(td));
                    let mut ad = Data::new();
                    ad.set("volume", item.audio.volume as f64);
                    ad.set("muted", item.audio.muted);
                    ad.set("sync_offset_ms", item.audio.sync_offset_ms as i64);
                    obj.set("audio", Value::Object(ad));
                    let filters: Vec<Value> = item
                        .filter_summaries()
                        .into_iter()
                        .map(|(id, settings)| {
                            let mut fd = Data::new();
                            fd.set("id", id);
                            fd.set("settings", Value::Object(settings));
                            Value::Object(fd)
                        })
                        .collect();
                    obj.set("filters", Value::Array(filters));
                    items.push(Value::Object(obj));
                }
                let mut sd = Data::new();
                sd.set("name", name.as_str());
                sd.set("items", Value::Array(items));
                scenes.push(Value::Object(sd));
            } else {
                let mut od = Data::new();
                od.set("name", name.as_str());
                od.set("id", source.id());
                od.set("caps", Value::Object(caps_data));
                sources.push(Value::Object(od));
            }
        }

        let transition = self.ctx.default_transition();
        let mut transition_data = Data::new();
        transition_data.set("id", transition.id.as_str());
        transition_data.set("duration_ms", transition.duration_ms as i64);
        transition_data.set("settings", Value::Object(transition.settings.clone()));

        let mut record = Data::new();
        let mut stream = Data::new();
        match self.output_stats("record") {
            Some(stats) => {
                record.set("active", true);
                record.set("packets", stats.packets as i64);
                record.set("bytes", stats.bytes as i64);
                record.set("path", self.record_path.clone().unwrap_or_default());
                record.set(
                    "elapsed_ms",
                    self.record_started
                        .map(|t| t.elapsed().as_millis() as i64)
                        .unwrap_or(0),
                );
            }
            None => {
                record.set("active", false);
                record.set("packets", 0i64);
                record.set("bytes", 0i64);
                record.set("path", "");
                record.set("elapsed_ms", 0i64);
            }
        }
        match self.output_stats("stream") {
            Some(stats) => {
                stream.set("active", true);
                stream.set("packets", stats.packets as i64);
                stream.set("bytes", stats.bytes as i64);
                stream.set(
                    "elapsed_ms",
                    self.stream_started
                        .map(|t| t.elapsed().as_millis() as i64)
                        .unwrap_or(0),
                );
            }
            None => {
                stream.set("active", false);
                stream.set("packets", 0i64);
                stream.set("bytes", 0i64);
                stream.set("elapsed_ms", 0i64);
            }
        }
        let mut replay = Data::new();
        match self.output_stats("replay") {
            Some(stats) => {
                replay.set("active", true);
                replay.set("packets", stats.packets as i64);
                replay.set("bytes", stats.bytes as i64);
                replay.set(
                    "elapsed_ms",
                    self.replay_started
                        .map(|t| t.elapsed().as_millis() as i64)
                        .unwrap_or(0),
                );
                replay.set(
                    "last_path",
                    self.replay_last_path.clone().unwrap_or_default(),
                );
            }
            None => {
                replay.set("active", false);
                replay.set("packets", 0i64);
                replay.set("bytes", 0i64);
                replay.set("elapsed_ms", 0i64);
                replay.set("last_path", "");
            }
        }
        let mut outputs = Data::new();
        outputs.set("recording", Value::Object(record));
        outputs.set("streaming", Value::Object(stream));
        outputs.set("replay", Value::Object(replay));

        let hotkeys: Vec<Value> = self
            .ctx
            .hotkeys()
            .list()
            .into_iter()
            .map(|hotkey| {
                let mut hd = Data::new();
                hd.set("id", hotkey.id.as_str());
                hd.set("name", hotkey.name.as_str());
                Value::Object(hd)
            })
            .collect();

        let registry = self.ctx.registry();
        let source_types: Vec<Value> = registry
            .source_ids()
            .into_iter()
            .map(Value::String)
            .collect();
        let filter_types: Vec<Value> = registry
            .filter_ids()
            .into_iter()
            .map(Value::String)
            .collect();
        let transitions: Vec<Value> = registry
            .transition_ids()
            .into_iter()
            .map(Value::String)
            .collect();
        let services: Vec<Value> = registry
            .service_ids()
            .into_iter()
            .map(Value::String)
            .collect();

        let mut out = Data::new();
        out.set("video", Value::Object(video_data));
        out.set("audio", Value::Object(audio_data));
        out.set("scenes", Value::Array(scenes));
        out.set(
            "current_scene",
            match self.ctx.current_scene() {
                Some(name) => Value::String(name.to_string()),
                None => Value::None,
            },
        );
        out.set("sources", Value::Array(sources));
        out.set("source_types", Value::Array(source_types));
        out.set("filter_types", Value::Array(filter_types));
        out.set("transitions", Value::Array(transitions));
        out.set("services", Value::Array(services));
        out.set("transition", Value::Object(transition_data));
        out.set("outputs", Value::Object(outputs));
        out.set("settings", Value::Object(self.settings.clone()));
        out.set(
            "collection_path",
            self.settings.get_string("collection_path").unwrap_or(""),
        );
        out.set("hotkeys", Value::Array(hotkeys));
        out.set("frame", self.ctx.frame_index() as i64);
        out
    }

    /// Property list and current values for a source or for a filter of a
    /// scene item, for the properties dialog.
    pub fn properties(
        &self,
        kind: &str,
        name: Option<&str>,
        scene: Option<&str>,
        index: Option<usize>,
        filter: Option<usize>,
    ) -> Result<Data, String> {
        let (props, current) = match kind {
            "source" => {
                let name = name.ok_or("missing `name`")?;
                let source = self.ctx.source(name).map_err(|e| e.to_string())?;
                let props = source.properties();
                let saved = self.ctx.source_settings(name).cloned().unwrap_or_default();
                (props, saved)
            }
            "filter" => {
                let scene_name = scene.ok_or("missing `scene`")?;
                let index = index.ok_or("missing `index`")?;
                let filter_index = filter.ok_or("missing `filter`")?;
                let handle = self.scene_handle(scene_name)?;
                let scene = handle.as_scene().ok_or("not a scene")?;
                let items = scene.items();
                let item = items
                    .get(index)
                    .ok_or_else(|| format!("no scene item at index {index}"))?;
                let summaries = item.filter_summaries();
                let (id, saved) = summaries
                    .get(filter_index)
                    .ok_or_else(|| format!("no filter at index {filter_index}"))?;
                let probe = self
                    .ctx
                    .registry()
                    .create_filter(id, saved)
                    .map_err(|e| e.to_string())?;
                let props = probe.properties();
                (props, saved.clone())
            }
            other => return Err(format!("unknown properties kind `{other}`")),
        };

        let mut list = Vec::new();
        let mut values = Data::new();
        for prop in props.iter() {
            let value = current
                .get(&prop.name)
                .cloned()
                .unwrap_or_else(|| prop.default.clone());
            values.set(&prop.name, value.clone());
            let mut obj = Data::new();
            obj.set("name", prop.name.as_str());
            obj.set("description", prop.description.as_str());
            obj.set("kind", property_kind(prop.kind));
            obj.set("default", prop.default.clone());
            obj.set("value", value);
            if let Some(min) = prop.min {
                obj.set("min", min);
            }
            if let Some(max) = prop.max {
                obj.set("max", max);
            }
            if let Some(step) = prop.step {
                obj.set("step", step);
            }
            if !prop.items.is_empty() {
                obj.set(
                    "items",
                    Value::Array(prop.items.iter().map(|s| Value::String(s.clone())).collect()),
                );
            }
            obj.set("visible", prop.visible);
            list.push(Value::Object(obj));
        }
        let mut out = Data::new();
        out.set("properties", Value::Array(list));
        out.set("values", Value::Object(values));
        Ok(out)
    }

    // -- actions ------------------------------------------------------------

    /// Run one UI action. The request has an `op` key and action-specific
    /// fields.
    pub fn action(&mut self, req: &Data) -> Result<Data, String> {
        let op = req.get_string("op").ok_or("missing `op`")?;
        match op {
            "scene_add" => self.scene_add(req),
            "scene_remove" => self.scene_remove(req),
            "scene_switch" => self.scene_switch(req),
            "item_add" => self.item_add(req),
            "item_remove" => {
                let handle = self.scene_handle(&need_str(req, "scene")?)?;
                let scene = handle.as_scene().ok_or("not a scene")?;
                let index = need_index(req, "index")?;
                scene
                    .remove_item(index)
                    .map(|_| Data::new())
                    .ok_or_else(|| format!("no scene item at index {index}"))
            }
            "item_move" => self.item_move(req),
            "item_visible" => self.item_visible(req),
            "item_transform" => self.item_transform(req),
            "item_audio" => self.item_audio(req),
            "source_add" => self.source_add(req),
            "source_remove" => self.source_remove(req),
            "source_update" => self.source_update(req),
            "filter_add" => self.filter_add(req),
            "filter_clear" => {
                let handle = self.scene_handle(&need_str(req, "scene")?)?;
                let scene = handle.as_scene().ok_or("not a scene")?;
                let index = need_index(req, "index")?;
                if scene.clear_filters(index) {
                    Ok(Data::new())
                } else {
                    Err(format!("no scene item at index {index}"))
                }
            }
            "filter_remove" => self.filter_remove(req),
            "filter_update" => self.filter_update(req),
            "transition" => self.set_transition(req),
            "record_start" => self.record_start(),
            "record_stop" => self.record_stop(),
            "stream_start" => self.stream_start(),
            "stream_stop" => self.stream_stop(),
            "replay_start" => self.replay_start(),
            "replay_stop" => self.replay_stop(),
            "replay_save" => self.replay_save(),
            "settings_update" => self.settings_update(req),
            "collection_save" => self.collection_save(req),
            "collection_load" => self.collection_load(req),
            other => Err(format!("unknown action `{other}`")),
        }
    }

    fn scene_add(&mut self, req: &Data) -> Result<Data, String> {
        let name = need_str(req, "name")?.trim().to_string();
        if name.is_empty() {
            return Err("scene name is required".to_string());
        }
        self.ctx.create_scene(&name).map_err(|e| e.to_string())?;
        if self.ctx.current_scene().is_none() {
            self.ctx
                .set_current_scene(&name)
                .map_err(|e| e.to_string())?;
        }
        self.register_hotkeys();
        Ok(Data::new())
    }

    fn scene_remove(&mut self, req: &Data) -> Result<Data, String> {
        let name = need_str(req, "name")?;
        if self.has_active_outputs() {
            return Err("stop recording and streaming before removing a scene".to_string());
        }
        if self.ctx.scene(&name).is_err() {
            return Err(format!("`{name}` is not a scene"));
        }
        let scenes = scene_names_of(&self.ctx);
        if scenes.len() <= 1 {
            return Err("the last scene cannot be removed".to_string());
        }
        if self.ctx.current_scene() == Some(name.as_str()) {
            if let Some(other) = scenes.iter().find(|s| **s != name).cloned() {
                self.ctx
                    .set_current_scene(&other)
                    .map_err(|e| e.to_string())?;
            }
        }
        self.detach_source(&name);
        self.ctx.remove_source(&name).map_err(|e| e.to_string())?;
        Ok(Data::new())
    }

    fn scene_switch(&mut self, req: &Data) -> Result<Data, String> {
        let name = need_str(req, "name")?;
        let transition = self.ctx.default_transition().clone();
        self.ctx
            .switch_scene(&name, &transition.id, transition.duration_ms, &transition.settings)
            .map_err(|e| e.to_string())?;
        Ok(Data::new())
    }

    fn item_add(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let source = self
            .ctx
            .source(&need_str(req, "source")?)
            .map_err(|e| e.to_string())?;
        if Arc::ptr_eq(&handle, &source) {
            return Err("a scene cannot contain itself".to_string());
        }
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = scene.add_source(source, Transform::default());
        Ok(data! { "index" => index as i64 })
    }

    fn item_move(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let from = need_index(req, "from")?;
        let to = need_index(req, "to")?;
        if scene.move_item(from, to) {
            Ok(Data::new())
        } else {
            Err(format!("cannot move scene item {from} to {to}"))
        }
    }

    fn item_visible(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = need_index(req, "index")?;
        let visible = req
            .get_bool("visible")
            .ok_or("missing `visible` boolean")?;
        if scene.set_visible(index, visible) {
            Ok(Data::new())
        } else {
            Err(format!("no scene item at index {index}"))
        }
    }

    fn item_transform(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = need_index(req, "index")?;
        let items = scene.items();
        let item = items
            .get(index)
            .ok_or_else(|| format!("no scene item at index {index}"))?;
        let mut transform = item.transform;
        if let Some(v) = req.get_float("x") {
            transform.pos.x = finite(v, "x")?;
        }
        if let Some(v) = req.get_float("y") {
            transform.pos.y = finite(v, "y")?;
        }
        if let Some(v) = req.get_float("scale_x") {
            let v = finite(v, "scale_x")?;
            if v <= 0.0 {
                return Err("scale_x must be greater than zero".to_string());
            }
            transform.scale.x = v.clamp(0.01, 20.0);
        }
        if let Some(v) = req.get_float("scale_y") {
            let v = finite(v, "scale_y")?;
            if v <= 0.0 {
                return Err("scale_y must be greater than zero".to_string());
            }
            transform.scale.y = v.clamp(0.01, 20.0);
        }
        if let Some(v) = req.get_float("rotation") {
            transform.rotation_deg = finite(v, "rotation")?;
        }
        for (key, field) in [
            ("crop_left", &mut transform.crop.left),
            ("crop_top", &mut transform.crop.top),
            ("crop_right", &mut transform.crop.right),
            ("crop_bottom", &mut transform.crop.bottom),
        ] {
            if let Some(v) = req.get_int(key) {
                if !(0..=16_384).contains(&v) {
                    return Err(format!("{key} must be between 0 and 16384"));
                }
                *field = v as i32;
            }
        }
        scene.set_transform(index, transform);
        Ok(Data::new())
    }

    fn item_audio(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = need_index(req, "index")?;
        let items = scene.items();
        let item = items
            .get(index)
            .ok_or_else(|| format!("no scene item at index {index}"))?;
        let mut settings = item.audio;
        if let Some(v) = req.get_float("volume") {
            if !v.is_finite() {
                return Err("volume must be a number".to_string());
            }
            settings.volume = v.clamp(0.0, 2.0) as f32;
        }
        if let Some(v) = req.get_bool("muted") {
            settings.muted = v;
        }
        if let Some(v) = req.get_int("sync_offset_ms") {
            settings.sync_offset_ms = v.clamp(-60_000, 60_000) as i32;
        }
        scene.set_audio_settings(index, settings);
        Ok(Data::new())
    }

    fn source_add(&mut self, req: &Data) -> Result<Data, String> {
        let type_id = need_str(req, "type")?;
        let name = need_str(req, "name")?.trim().to_string();
        if name.is_empty() {
            return Err("source name is required".to_string());
        }
        if self.ctx.get_source(&name).is_some() {
            return Err(format!("a source named `{name}` already exists"));
        }
        let probe = self
            .ctx
            .registry()
            .create_source(&type_id, &Data::new())
            .map_err(|e| e.to_string())?;
        let defaults = probe.properties().defaults();
        drop(probe);
        self.ctx
            .create_source(&type_id, &name, &defaults)
            .map_err(|e| e.to_string())?;
        Ok(data! { "name" => name })
    }

    fn source_remove(&mut self, req: &Data) -> Result<Data, String> {
        let name = need_str(req, "name")?;
        if self.has_active_outputs() {
            return Err("stop recording and streaming before removing a source".to_string());
        }
        let source = self.ctx.source(&name).map_err(|e| e.to_string())?;
        if source.as_scene().is_some() {
            return Err("use scene_remove for scenes".to_string());
        }
        self.detach_source(&name);
        self.ctx.remove_source(&name).map_err(|e| e.to_string())?;
        Ok(Data::new())
    }

    fn source_update(&mut self, req: &Data) -> Result<Data, String> {
        let name = need_str(req, "name")?;
        let patch = req
            .get_object("settings")
            .ok_or("missing `settings` object")?;
        let mut merged = self.ctx.source_settings(&name).cloned().unwrap_or_default();
        merge_data(&mut merged, patch);
        self.ctx
            .update_source(&name, &merged)
            .map_err(|e| e.to_string())?;
        Ok(Data::new())
    }

    fn filter_add(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = need_index(req, "index")?;
        if index >= scene.item_count() {
            return Err(format!("no scene item at index {index}"));
        }
        let id = need_str(req, "filter")?;
        let probe = self
            .ctx
            .registry()
            .create_filter(&id, &Data::new())
            .map_err(|e| e.to_string())?;
        let defaults = probe.properties().defaults();
        drop(probe);
        let filter = self
            .ctx
            .registry()
            .create_filter(&id, &defaults)
            .map_err(|e| e.to_string())?;
        scene.add_filter(index, filter, &defaults);
        Ok(Data::new())
    }

    fn filter_remove(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = need_index(req, "index")?;
        let filter = need_index(req, "filter")?;
        if scene.remove_filter(index, filter) {
            Ok(Data::new())
        } else {
            Err(format!("no filter at index {filter}"))
        }
    }

    fn filter_update(&mut self, req: &Data) -> Result<Data, String> {
        let handle = self.scene_handle(&need_str(req, "scene")?)?;
        let scene = handle.as_scene().ok_or("not a scene")?;
        let index = need_index(req, "index")?;
        let filter_index = need_index(req, "filter")?;
        let patch = req
            .get_object("settings")
            .ok_or("missing `settings` object")?;
        let items = scene.items();
        let item = items
            .get(index)
            .ok_or_else(|| format!("no scene item at index {index}"))?;
        let summaries = item.filter_summaries();
        let (_, existing) = summaries
            .get(filter_index)
            .ok_or_else(|| format!("no filter at index {filter_index}"))?;
        let mut merged = existing.clone();
        merge_data(&mut merged, patch);
        if scene.update_filter(index, filter_index, &merged) {
            Ok(Data::new())
        } else {
            Err(format!("no filter at index {filter_index}"))
        }
    }

    fn set_transition(&mut self, req: &Data) -> Result<Data, String> {
        let id = req.get_string("id").unwrap_or("cut").to_string();
        let duration = req.get_int("duration_ms").unwrap_or(300);
        if duration < 0 {
            return Err("transition time must be 0 or higher".to_string());
        }
        let settings = match req.get_object("settings") {
            Some(settings) => settings.clone(),
            None if self.ctx.default_transition().id == id => {
                self.ctx.default_transition().settings.clone()
            }
            None => Data::new(),
        };
        self.ctx
            .set_default_transition(&id, duration as u64, &settings)
            .map_err(|e| format!("cannot use transition `{id}`: {e}"))?;
        Ok(Data::new())
    }

    // -- recording and streaming --------------------------------------------

    fn record_start(&mut self) -> Result<Data, String> {
        if self.output_stats("record").is_some() {
            return Err("recording is already running".to_string());
        }
        let scene = self
            .ctx
            .current_scene()
            .ok_or("there is no scene to record")?
            .to_string();
        let record = self.settings.get_object("record").cloned().unwrap_or_default();
        let dir = record
            .get_string("dir")
            .unwrap_or("recordings")
            .trim()
            .to_string();
        if !dir.is_empty() {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("cannot make recording folder `{dir}`: {e}"))?;
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let file = format!("record-{secs}.mp4");
        let path = if dir.is_empty() {
            file
        } else {
            Path::new(&dir).join(file).to_string_lossy().into_owned()
        };
        let codec = record
            .get_string("codec")
            .filter(|s| !s.is_empty())
            .unwrap_or("libx264")
            .to_string();
        let preset = record
            .get_string("preset")
            .filter(|s| !s.is_empty())
            .unwrap_or("veryfast")
            .to_string();
        let crf = record.get_int("crf").unwrap_or(20).clamp(0, 51);
        let audio_bitrate = record
            .get_string("audio_bitrate")
            .filter(|s| !s.is_empty())
            .unwrap_or("160k")
            .to_string();
        let settings = data! {
            "path" => path.as_str(),
            "codec" => codec.as_str(),
            "preset" => preset.as_str(),
            "crf" => crf,
            "audio_bitrate" => audio_bitrate.as_str(),
        };
        self.ctx
            .start_output(
                "record",
                "ffmpeg_recording",
                "ffmpeg_rawvideo",
                &scene,
                &settings,
            )
            .map_err(|e| format!("cannot start recording: {e}"))?;
        self.record_path = Some(path.clone());
        self.record_started = Some(Instant::now());
        Ok(data! { "path" => path })
    }

    fn record_stop(&mut self) -> Result<Data, String> {
        let stats = self
            .ctx
            .stop_output("record")
            .ok_or("recording is not running")?;
        let path = self.record_path.take().unwrap_or_default();
        self.record_started = None;
        let mut out = Data::new();
        out.set("path", path);
        out.set("packets", stats.packets as i64);
        out.set("bytes", stats.bytes as i64);
        Ok(out)
    }

    fn stream_start(&mut self) -> Result<Data, String> {
        if self.output_stats("stream").is_some() {
            return Err("streaming is already running".to_string());
        }
        let scene = self
            .ctx
            .current_scene()
            .ok_or("there is no scene to stream")?
            .to_string();
        let stream = self.settings.get_object("stream").cloned().unwrap_or_default();
        let service_id = stream
            .get_string("service")
            .unwrap_or("")
            .trim()
            .to_string();
        let url: String;
        let mut preset_video = None;
        let mut preset_audio = None;
        let mut service_label = String::new();
        if !service_id.is_empty() && service_id != "url" {
            let mut service_settings = Data::new();
            let key = stream.get_string("stream_key").unwrap_or("");
            if !key.is_empty() {
                service_settings.set("stream_key", key);
            }
            let server = stream.get_string("server").unwrap_or("");
            if !server.is_empty() {
                service_settings.set("server", server);
            }
            let user = stream.get_string("username").unwrap_or("");
            if !user.is_empty() {
                service_settings.set("use_auth", true);
                service_settings.set("username", user);
                let password = stream.get_string("password").unwrap_or("");
                if !password.is_empty() {
                    service_settings.set("password", password);
                }
            }
            let service = self
                .ctx
                .registry()
                .create_service(&service_id, &service_settings)
                .map_err(|e| {
                    format!(
                        "{e}; known services: {}",
                        self.ctx.registry().service_ids().join(", ")
                    )
                })?;
            if matches!(service_id.as_str(), "twitch" | "youtube")
                && service.stream_key().trim().is_empty()
            {
                return Err(format!("service `{service_id}` needs a stream key"));
            }
            url = service.url();
            preset_video = Some(service.video_bitrate());
            preset_audio = Some(service.audio_bitrate());
            service_label = service_id.clone();
        } else {
            url = stream
                .get_string("url")
                .unwrap_or("")
                .trim()
                .to_string();
        }
        if url.is_empty() {
            return Err("set a stream URL, or a service with a stream key".to_string());
        }
        let reconnect = stream.get_bool("reconnect").unwrap_or(true);
        let reconnect_delay = stream
            .get_int("reconnect_delay_ms")
            .unwrap_or(2000)
            .clamp(0, 60_000);
        let max_reconnects = stream.get_int("max_reconnects").unwrap_or(3).clamp(0, 100);
        let delay_ms = stream.get_int("delay_ms").unwrap_or(0).clamp(0, 60_000);
        let mut settings = data! {
            "path" => url.as_str(),
            "stream" => true,
            "reconnect" => reconnect,
            "reconnect_delay_ms" => reconnect_delay,
            "max_reconnects" => max_reconnects,
            "delay_ms" => delay_ms,
        };
        let video_bitrate = stream
            .get_string("video_bitrate")
            .unwrap_or("")
            .trim()
            .to_string();
        let chosen_video = if !video_bitrate.is_empty() {
            Some(video_bitrate)
        } else {
            preset_video
        };
        if let Some(bitrate) = chosen_video {
            settings.set("bitrate", bitrate);
        }
        let audio_bitrate = stream
            .get_string("audio_bitrate")
            .unwrap_or("")
            .trim()
            .to_string();
        let chosen_audio = if !audio_bitrate.is_empty() {
            Some(audio_bitrate)
        } else {
            preset_audio
        };
        if let Some(bitrate) = chosen_audio {
            settings.set("audio_bitrate", bitrate);
        }
        self.ctx
            .start_output(
                "stream",
                "ffmpeg_stream",
                "ffmpeg_rawvideo",
                &scene,
                &settings,
            )
            .map_err(|e| format!("cannot start streaming: {e}"))?;
        self.stream_started = Some(Instant::now());
        let mut out = Data::new();
        out.set("url", url);
        out.set("service", service_label);
        Ok(out)
    }

    fn stream_stop(&mut self) -> Result<Data, String> {
        let stats = self
            .ctx
            .stop_output("stream")
            .ok_or("streaming is not running")?;
        self.stream_started = None;
        let mut out = Data::new();
        out.set("packets", stats.packets as i64);
        out.set("bytes", stats.bytes as i64);
        Ok(out)
    }

    // -- replay buffer ------------------------------------------------------

    fn replay_length_ms(&self) -> i64 {
        self.settings
            .get_object("replay")
            .and_then(|r| r.get_int("length_ms"))
            .unwrap_or(10_000)
            .clamp(1_000, 60_000)
    }

    fn replay_start(&mut self) -> Result<Data, String> {
        if self.output_stats("replay").is_some() {
            return Err("replay buffer is already running".to_string());
        }
        let scene = self
            .ctx
            .current_scene()
            .ok_or("there is no scene for the replay buffer")?
            .to_string();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir()
            .join(format!("obs-ui-replay-{}-{stamp}", std::process::id()))
            .to_string_lossy()
            .into_owned();
        let settings = data! {
            "replay_ms" => self.replay_length_ms(),
            "replay_dir" => dir.as_str(),
        };
        self.ctx
            .start_output("replay", "ffmpeg_replay", "ffmpeg_rawvideo", &scene, &settings)
            .map_err(|e| format!("cannot start replay buffer: {e}"))?;
        self.replay_dir = Some(dir);
        self.replay_started = Some(Instant::now());
        Ok(Data::new())
    }

    fn replay_stop(&mut self) -> Result<Data, String> {
        self.ctx
            .stop_output("replay")
            .ok_or("replay buffer is not running")?;
        if let Some(dir) = self.replay_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
        self.replay_started = None;
        Ok(Data::new())
    }

    fn replay_save(&mut self) -> Result<Data, String> {
        if self.output_stats("replay").is_none() {
            return Err("start the replay buffer first".to_string());
        }
        let record = self.settings.get_object("record").cloned().unwrap_or_default();
        let dir = record
            .get_string("dir")
            .unwrap_or("recordings")
            .trim()
            .to_string();
        if !dir.is_empty() {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("cannot make recording folder `{dir}`: {e}"))?;
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let file = format!("replay-{secs}.mp4");
        let path = if dir.is_empty() {
            file
        } else {
            Path::new(&dir).join(file).to_string_lossy().into_owned()
        };
        if !self.ctx.save_replay("replay", &path).map_err(|e| e.to_string())? {
            return Err("the replay buffer wrote no clip".to_string());
        }
        self.replay_last_path = Some(path.clone());
        Ok(data! { "path" => path })
    }

    // -- settings and collections -------------------------------------------

    fn validate_settings(&self, settings: &Data) -> Result<(), String> {
        video_from_settings(settings)?;
        audio_from_settings(settings)?;
        if let Some(record) = settings.get_object("record") {
            if let Some(crf) = record.get_int("crf") {
                if !(0..=51).contains(&crf) {
                    return Err("recording crf must be between 0 and 51".to_string());
                }
            }
        }
        if let Some(replay) = settings.get_object("replay") {
            if let Some(length) = replay.get_int("length_ms") {
                if !(1_000..=60_000).contains(&length) {
                    return Err("replay length must be between 1000 and 60000 ms".to_string());
                }
            }
        }
        if let Some(stream) = settings.get_object("stream") {
            let service = stream.get_string("service").unwrap_or("");
            if !service.is_empty()
                && service != "url"
                && !self
                    .ctx
                    .registry()
                    .service_ids()
                    .iter()
                    .any(|id| id == service)
            {
                return Err(format!(
                    "unknown service `{service}`; known services: {}",
                    self.ctx.registry().service_ids().join(", ")
                ));
            }
        }
        if let Some(Value::Object(hotkeys)) = settings.get("hotkeys") {
            for (action, binding) in hotkeys.iter() {
                if !matches!(binding, Value::String(_)) {
                    return Err(format!("hotkey `{action}` must be a string"));
                }
            }
        }
        if let Some(value) = settings.get("collection_path") {
            if !matches!(value, Value::String(_)) {
                return Err("collection_path must be a string".to_string());
            }
        }
        Ok(())
    }

    fn settings_update(&mut self, req: &Data) -> Result<Data, String> {
        let patch = req.get_object("patch").ok_or("missing `patch` object")?;
        let video_changed = patch.get_object("video").is_some();
        let audio_changed = patch.get_object("audio").is_some();
        if (video_changed || audio_changed) && self.has_active_outputs() {
            return Err(
                "stop recording and streaming before changing video or audio settings".to_string(),
            );
        }
        let mut merged = self.settings.clone();
        merge_data(&mut merged, patch);
        self.validate_settings(&merged)?;
        if video_changed {
            self.ctx.set_video(video_from_settings(&merged)?);
        }
        if audio_changed {
            self.ctx.set_audio(audio_from_settings(&merged)?);
        }
        self.settings = merged;
        self.save_settings()?;
        Ok(Data::new())
    }

    fn collection_path(&self, req: &Data) -> Result<String, String> {
        req.get_string("path")
            .map(str::to_string)
            .or_else(|| self.settings.get_string("collection_path").map(str::to_string))
            .filter(|path| !path.is_empty())
            .ok_or_else(|| "set a collection file path first".to_string())
    }

    fn collection_save(&mut self, req: &Data) -> Result<Data, String> {
        let path = self.collection_path(req)?;
        let name = self
            .ctx
            .current_scene()
            .unwrap_or("Collection")
            .to_string();
        let mut collection =
            SceneCollection::from_context(&self.ctx, &name).map_err(|e| e.to_string())?;
        collection.current_scene = self.ctx.current_scene().map(str::to_string);
        collection
            .save_file(&path)
            .map_err(|e| format!("cannot save collection `{path}`: {e}"))?;
        self.settings.set("collection_path", path.as_str());
        self.save_settings()?;
        Ok(data! {
            "path" => path,
            "sources" => collection.sources.len() as i64,
        })
    }

    fn collection_load(&mut self, req: &Data) -> Result<Data, String> {
        let path = self.collection_path(req)?;
        self.load_collection(&path)?;
        self.save_settings()?;
        Ok(data! { "path" => path })
    }
}

fn build_ctx(settings: &Data) -> Result<OBSContext, String> {
    let video = video_from_settings(settings)?;
    let audio = audio_from_settings(settings)?;
    let mut ctx = OBSContext::new(video);
    ctx.set_audio(audio);
    register_all(&mut ctx);
    Ok(ctx)
}

