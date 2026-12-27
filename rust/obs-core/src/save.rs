//! Save and load: profiles and scene collections as JSON files.
//!
//! Counterpart of the profile and scene collection files the C frontend
//! writes (a profile holds video/audio settings; a scene collection holds
//! sources, scenes, scene items and transforms). The layout is plain JSON
//! made from `Data`, written with `json::to_json_pretty`.

use crate::audio::AudioSettings;
use crate::context::OBSContext;
use crate::data::{Data, Value};
use crate::error::{ObsError, Result};
use crate::json;
use crate::transition::TransitionSettings;
use crate::video::VideoInfo;
use obs_graphics::{Crop, Transform};
use obs_media::{AudioInfo, ColorFormat, Fps, SampleFormat};
use std::path::Path;

fn parse_err(message: impl Into<String>) -> ObsError {
    ObsError::Parse(message.into())
}

fn write_file(path: &str, text: &str) -> Result<()> {
    std::fs::write(path, text).map_err(ObsError::Io)
}

fn read_file(path: &str) -> Result<String> {
    std::fs::read_to_string(path).map_err(ObsError::Io)
}

// -- transforms ---------------------------------------------------------------

/// Convert a scene item transform to settings: `pos`/`scale` objects with
/// `x` and `y`, `rotation` in degrees and a `crop` object with `left`,
/// `top`, `right` and `bottom`.
pub fn transform_to_data(transform: &Transform) -> Data {
    let mut pos = Data::new();
    pos.set("x", transform.pos.x as f64);
    pos.set("y", transform.pos.y as f64);
    let mut scale = Data::new();
    scale.set("x", transform.scale.x as f64);
    scale.set("y", transform.scale.y as f64);
    let mut crop = Data::new();
    crop.set("left", transform.crop.left as i64);
    crop.set("top", transform.crop.top as i64);
    crop.set("right", transform.crop.right as i64);
    crop.set("bottom", transform.crop.bottom as i64);
    let mut data = Data::new();
    data.set("pos", Value::Object(pos));
    data.set("scale", Value::Object(scale));
    data.set("rotation", transform.rotation_deg as f64);
    data.set("crop", Value::Object(crop));
    data
}

fn float_field(data: &Data, key: &str, default: f64, what: &str) -> Result<f64> {
    match data.get(key) {
        None => Ok(default),
        Some(Value::Float(v)) => Ok(*v),
        Some(Value::Int(v)) => Ok(*v as f64),
        Some(_) => Err(parse_err(format!("{what}.{key} must be a number"))),
    }
}

fn int_field(data: &Data, key: &str, default: i64, what: &str) -> Result<i64> {
    match data.get(key) {
        None => Ok(default),
        Some(Value::Int(v)) => Ok(*v),
        Some(Value::Float(v)) if v.fract() == 0.0 => Ok(*v as i64),
        Some(_) => Err(parse_err(format!("{what}.{key} must be an integer"))),
    }
}

fn object_field<'a>(data: &'a Data, key: &str, what: &str) -> Result<Option<&'a Data>> {
    match data.get(key) {
        None => Ok(None),
        Some(Value::Object(v)) => Ok(Some(v)),
        Some(_) => Err(parse_err(format!("{what}.{key} must be an object"))),
    }
}

/// Read a transform written by `transform_to_data`. Missing fields take the
/// default value of `Transform`.
pub fn transform_from_data(data: &Data) -> Result<Transform> {
    let mut transform = Transform::default();
    if let Some(pos) = object_field(data, "pos", "transform")? {
        transform.pos.x = float_field(pos, "x", 0.0, "transform.pos")? as f32;
        transform.pos.y = float_field(pos, "y", 0.0, "transform.pos")? as f32;
    }
    if let Some(scale) = object_field(data, "scale", "transform")? {
        transform.scale.x = float_field(scale, "x", 1.0, "transform.scale")? as f32;
        transform.scale.y = float_field(scale, "y", 1.0, "transform.scale")? as f32;
    }
    transform.rotation_deg =
        float_field(data, "rotation", 0.0, "transform")? as f32;
    if let Some(crop) = object_field(data, "crop", "transform")? {
        transform.crop = Crop {
            left: int_field(crop, "left", 0, "transform.crop")? as i32,
            top: int_field(crop, "top", 0, "transform.crop")? as i32,
            right: int_field(crop, "right", 0, "transform.crop")? as i32,
            bottom: int_field(crop, "bottom", 0, "transform.crop")? as i32,
        };
    }
    Ok(transform)
}

// -- scene collections ---------------------------------------------------------

/// One filter in the chain of a saved scene item.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedFilter {
    pub id: String,
    pub settings: Data,
}

/// One source placed in a saved scene. `source` is the name of a source in
/// the same collection.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedSceneItem {
    pub source: String,
    pub transform: Transform,
    pub visible: bool,
    /// Volume, mute and sync offset of the item.
    pub audio: AudioSettings,
    /// Filter chain in apply order (first filter first). Empty for old files.
    pub filters: Vec<SavedFilter>,
}

fn audio_settings_to_data(settings: &AudioSettings) -> Data {
    let mut data = Data::new();
    data.set("volume", settings.volume as f64);
    data.set("muted", settings.muted);
    data.set("sync_offset_ms", settings.sync_offset_ms as i64);
    data
}

fn audio_settings_from_data(data: &Data, what: &str) -> Result<AudioSettings> {
    let volume = float_field(data, "volume", 1.0, what)?;
    if !(0.0..=2.0).contains(&volume) {
        return Err(parse_err(format!("{what}.volume must be between 0.0 and 2.0")));
    }
    let muted = match data.get("muted") {
        None => false,
        Some(Value::Bool(v)) => *v,
        Some(_) => return Err(parse_err(format!("{what}.muted must be a boolean"))),
    };
    let offset = int_field(data, "sync_offset_ms", 0, what)?;
    if !(-60_000..=60_000).contains(&offset) {
        return Err(parse_err(format!("{what}.sync_offset_ms is out of range")));
    }
    Ok(AudioSettings {
        volume: volume as f32,
        muted,
        sync_offset_ms: offset as i32,
    })
}

/// Saved contents of one scene, in draw order (bottom item first).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedScene {
    pub items: Vec<SavedSceneItem>,
}

/// One saved source: type id, settings and, for scenes, the item list.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedSource {
    pub name: String,
    pub id: String,
    pub settings: Data,
    pub scene: Option<SavedScene>,
}

/// A scene collection: all sources and scenes of one setup.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneCollection {
    pub name: String,
    /// Scene to show first.
    pub current_scene: Option<String>,
    /// Default scene-switch transition (id, length, settings). Old files
    /// without the `transition` key get a cut.
    pub transition: TransitionSettings,
    pub sources: Vec<SavedSource>,
}

impl Default for SceneCollection {
    fn default() -> Self {
        Self {
            name: String::new(),
            current_scene: None,
            transition: TransitionSettings::default(),
            sources: Vec::new(),
        }
    }
}

fn required_string(data: &Data, key: &str, what: &str) -> Result<String> {
    match data.get(key) {
        Some(Value::String(v)) => Ok(v.clone()),
        Some(_) => Err(parse_err(format!("{what}.{key} must be a string"))),
        None => Err(parse_err(format!("{what}.{key} is missing"))),
    }
}

impl SceneCollection {
    /// Take a snapshot of all sources and scenes in `ctx`.
    pub fn from_context(ctx: &OBSContext, name: &str) -> Result<Self> {
        let names = ctx.source_names();
        let mut sources = Vec::new();
        for source_name in &names {
            let source = ctx.source(source_name)?;
            let settings = ctx.source_settings(source_name).cloned().unwrap_or_default();
            let scene = match source.as_scene() {
                None => None,
                Some(scene) => {
                    let mut items = Vec::new();
                    for item in scene.items() {
                        // Scene items hold the shared source handle; find its
                        // name by handle identity.
                        let item_name = names
                            .iter()
                            .find(|n| {
                                ctx.get_source(n)
                                    .map(|s| std::sync::Arc::ptr_eq(&s, &item.source))
                                    .unwrap_or(false)
                            })
                            .ok_or_else(|| {
                                parse_err(format!(
                                    "scene `{source_name}` has an item that is not in the context"
                                ))
                            })?;
                        items.push(SavedSceneItem {
                            source: item_name.clone(),
                            transform: item.transform,
                            visible: item.visible,
                            audio: item.audio,
                            filters: item
                                .filter_summaries()
                                .into_iter()
                                .map(|(id, settings)| SavedFilter { id, settings })
                                .collect(),
                        });
                    }
                    Some(SavedScene { items })
                }
            };
            sources.push(SavedSource {
                name: source_name.clone(),
                id: source.id().to_string(),
                settings,
                scene,
            });
        }
        Ok(Self {
            name: name.to_string(),
            current_scene: None,
            transition: ctx.default_transition().clone(),
            sources,
        })
    }

    /// Create every source and scene in `ctx`. `ctx` must not already hold a
    /// source with the same name.
    pub fn apply(&self, ctx: &mut OBSContext) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for source in &self.sources {
            if !seen.insert(source.name.as_str()) {
                return Err(parse_err(format!("duplicate source name `{}`", source.name)));
            }
            if source.scene.is_some() {
                ctx.create_scene(&source.name)?;
            } else {
                ctx.create_source(&source.id, &source.name, &source.settings)?;
            }
        }
        // Items can point at sources of any type, so link them after all
        // sources exist.
        for source in &self.sources {
            let Some(saved_scene) = &source.scene else {
                continue;
            };
            let scene = ctx.scene(&source.name)?;
            for item in &saved_scene.items {
                let item_source = ctx.source(&item.source).map_err(|_| {
                    parse_err(format!(
                        "scene `{}` refers to unknown source `{}`",
                        source.name, item.source
                    ))
                })?;
                let index = scene.add_source(item_source, item.transform);
                if !item.visible {
                    scene.set_visible(index, false);
                }
                scene.set_audio_settings(index, item.audio);
                for saved in &item.filters {
                    let filter = ctx.registry().create_filter(&saved.id, &saved.settings).map_err(|_| {
                        parse_err(format!(
                            "scene `{}` item `{}`: unknown filter `{}`",
                            source.name, item.source, saved.id
                        ))
                    })?;
                    scene.add_filter(index, filter, &saved.settings);
                }
            }
        }
        let known = ctx
            .registry()
            .transition_ids()
            .iter()
            .any(|id| id == &self.transition.id);
        if known {
            ctx.set_default_transition(
                &self.transition.id,
                self.transition.duration_ms,
                &self.transition.settings,
            )
            .map_err(|_| {
                parse_err(format!(
                    "collection uses unknown transition `{}`",
                    self.transition.id
                ))
            })?;
        } else if self.transition != TransitionSettings::default() {
            return Err(parse_err(format!(
                "collection uses unknown transition `{}`",
                self.transition.id
            )));
        }
        Ok(())
    }

    /// Settings form: `name`, `current_scene`, `transition` and `sources`.
    pub fn to_data(&self) -> Data {
        let sources: Vec<Value> = self
            .sources
            .iter()
            .map(|source| {
                let mut item = Data::new();
                item.set("name", source.name.as_str());
                item.set("id", source.id.as_str());
                item.set("settings", Value::Object(source.settings.clone()));
                if let Some(scene) = &source.scene {
                    let items: Vec<Value> = scene
                        .items
                        .iter()
                        .map(|entry| {
                            let mut data = Data::new();
                            data.set("source", entry.source.as_str());
                            data.set("visible", entry.visible);
                            data.set(
                                "transform",
                                Value::Object(transform_to_data(&entry.transform)),
                            );
                            data.set("audio", Value::Object(audio_settings_to_data(&entry.audio)));
                            if !entry.filters.is_empty() {
                                let filters: Vec<Value> = entry
                                    .filters
                                    .iter()
                                    .map(|f| {
                                        let mut fd = Data::new();
                                        fd.set("id", f.id.as_str());
                                        fd.set("settings", Value::Object(f.settings.clone()));
                                        Value::Object(fd)
                                    })
                                    .collect();
                                data.set("filters", Value::Array(filters));
                            }
                            Value::Object(data)
                        })
                        .collect();
                    let mut scene_data = Data::new();
                    scene_data.set("items", Value::Array(items));
                    item.set("scene", Value::Object(scene_data));
                }
                Value::Object(item)
            })
            .collect();
        let mut data = Data::new();
        data.set("name", self.name.as_str());
        if let Some(current) = &self.current_scene {
            data.set("current_scene", current.as_str());
        }
        let mut transition = Data::new();
        transition.set("id", self.transition.id.as_str());
        transition.set("duration_ms", self.transition.duration_ms as i64);
        transition.set(
            "settings",
            Value::Object(self.transition.settings.clone()),
        );
        data.set("transition", Value::Object(transition));
        data.set("sources", Value::Array(sources));
        data
    }

    /// Read a collection written by `to_data`.
    pub fn from_data(data: &Data) -> Result<Self> {
        let name = match data.get("name") {
            Some(Value::String(v)) => v.clone(),
            _ => "Unnamed".to_string(),
        };
        let current_scene = match data.get("current_scene") {
            None | Some(Value::None) => None,
            Some(Value::String(v)) => Some(v.clone()),
            Some(_) => return Err(parse_err("current_scene must be a string")),
        };
        let transition = match data.get("transition") {
            None | Some(Value::None) => TransitionSettings::default(),
            Some(Value::Object(t)) => {
                let id = required_string(t, "id", "collection.transition")?;
                let duration = int_field(t, "duration_ms", 0, "collection.transition")?;
                if duration < 0 {
                    return Err(parse_err(
                        "collection.transition.duration_ms must be 0 or higher",
                    ));
                }
                let settings = match t.get("settings") {
                    None => Data::new(),
                    Some(Value::Object(v)) => v.clone(),
                    Some(_) => {
                        return Err(parse_err(
                            "collection.transition.settings must be an object",
                        ))
                    }
                };
                TransitionSettings {
                    id,
                    duration_ms: duration as u64,
                    settings,
                }
            }
            Some(_) => return Err(parse_err("collection.transition must be an object")),
        };
        let Some(Value::Array(items)) = data.get("sources") else {
            return Err(parse_err("collection.sources must be an array"));
        };
        let mut sources = Vec::new();
        for (i, value) in items.iter().enumerate() {
            let what = format!("collection.sources[{i}]");
            let Value::Object(item) = value else {
                return Err(parse_err(format!("{what} must be an object")));
            };
            let source_name = required_string(item, "name", &what)?;
            let id = required_string(item, "id", &what)?;
            let settings = match item.get("settings") {
                None => Data::new(),
                Some(Value::Object(v)) => v.clone(),
                Some(_) => return Err(parse_err(format!("{what}.settings must be an object"))),
            };
            let scene = match item.get("scene") {
                None => None,
                Some(Value::Object(scene_data)) => {
                    let what_scene = format!("{what}.scene");
                    let mut entries = Vec::new();
                    let raw_items = match scene_data.get("items") {
                        None => &[][..],
                        Some(Value::Array(list)) => list.as_slice(),
                        Some(_) => {
                            return Err(parse_err(format!("{what_scene}.items must be an array")))
                        }
                    };
                    for (j, entry) in raw_items.iter().enumerate() {
                        let what_item = format!("{what_scene}.items[{j}]");
                        let Value::Object(entry_data) = entry else {
                            return Err(parse_err(format!("{what_item} must be an object")));
                        };
                        let source = required_string(entry_data, "source", &what_item)?;
                        let visible = match entry_data.get("visible") {
                            None => true,
                            Some(Value::Bool(v)) => *v,
                            Some(_) => {
                                return Err(parse_err(format!(
                                    "{what_item}.visible must be a boolean"
                                )))
                            }
                        };
                        let transform = match entry_data.get("transform") {
                            None => Transform::default(),
                            Some(Value::Object(v)) => transform_from_data(v)?,
                            Some(_) => {
                                return Err(parse_err(format!(
                                    "{what_item}.transform must be an object"
                                )))
                            }
                        };
                        let audio = match entry_data.get("audio") {
                            None => AudioSettings::default(),
                            Some(Value::Object(v)) => {
                                audio_settings_from_data(v, &format!("{what_item}.audio"))?
                            }
                            Some(_) => {
                                return Err(parse_err(format!(
                                    "{what_item}.audio must be an object"
                                )))
                            }
                        };
                        let filters = match entry_data.get("filters") {
                            None => Vec::new(),
                            Some(Value::Array(list)) => {
                                let mut parsed = Vec::new();
                                for (k, f) in list.iter().enumerate() {
                                    let what_filter = format!("{what_item}.filters[{k}]");
                                    let Value::Object(fd) = f else {
                                        return Err(parse_err(format!(
                                            "{what_filter} must be an object"
                                        )));
                                    };
                                    let id = required_string(fd, "id", &what_filter)?;
                                    let settings = match fd.get("settings") {
                                        None => Data::new(),
                                        Some(Value::Object(v)) => v.clone(),
                                        Some(_) => {
                                            return Err(parse_err(format!(
                                                "{what_filter}.settings must be an object"
                                            )))
                                        }
                                    };
                                    parsed.push(SavedFilter { id, settings });
                                }
                                parsed
                            }
                            Some(_) => {
                                return Err(parse_err(format!(
                                    "{what_item}.filters must be an array"
                                )))
                            }
                        };
                        entries.push(SavedSceneItem {
                            source,
                            transform,
                            visible,
                            audio,
                            filters,
                        });
                    }
                    Some(SavedScene { items: entries })
                }
                Some(_) => return Err(parse_err(format!("{what}.scene must be an object"))),
            };
            sources.push(SavedSource {
                name: source_name,
                id,
                settings,
                scene,
            });
        }
        Ok(Self {
            name,
            current_scene,
            transition,
            sources,
        })
    }

    pub fn to_json(&self) -> String {
        json::to_json_pretty(&Value::Object(self.to_data()))
    }

    pub fn from_json(text: &str) -> Result<Self> {
        Self::from_data(&json::data_from_json(text)?)
    }

    pub fn save_file(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref().to_string_lossy();
        let mut text = self.to_json();
        text.push('\n');
        write_file(&path, &text)
    }

    pub fn load_file(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_json(&read_file(&path.as_ref().to_string_lossy())?)
    }
}

// -- profiles -----------------------------------------------------------------

/// A profile: video and audio settings for one setup, like the profile
/// files of the C frontend in `basic/profiles/<name>/`.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub video: VideoInfo,
    pub audio: AudioInfo,
}

fn sample_format_name(format: SampleFormat) -> &'static str {
    match format {
        SampleFormat::U8 => "U8",
        SampleFormat::S16 => "S16",
        SampleFormat::S32 => "S32",
        SampleFormat::F32 => "F32",
    }
}

fn sample_format_from_name(name: &str) -> Option<SampleFormat> {
    match name {
        "U8" => Some(SampleFormat::U8),
        "S16" => Some(SampleFormat::S16),
        "S32" => Some(SampleFormat::S32),
        "F32" => Some(SampleFormat::F32),
        _ => None,
    }
}

impl Profile {
    pub fn from_context(ctx: &OBSContext, name: &str) -> Self {
        Self {
            name: name.to_string(),
            video: *ctx.video(),
            audio: *ctx.audio(),
        }
    }

    /// Apply the profile to a context. Call this before you start outputs.
    pub fn apply(&self, ctx: &mut OBSContext) {
        ctx.set_video(self.video);
        ctx.set_audio(self.audio);
    }

    pub fn to_data(&self) -> Data {
        let mut video = Data::new();
        video.set("base_width", self.video.base_width as i64);
        video.set("base_height", self.video.base_height as i64);
        video.set("output_width", self.video.output_width as i64);
        video.set("output_height", self.video.output_height as i64);
        video.set("fps_num", self.video.fps.num as i64);
        video.set("fps_den", self.video.fps.den as i64);
        video.set("format", self.video.format.id() as i64);

        let mut audio = Data::new();
        audio.set("sample_rate", self.audio.sample_rate as i64);
        audio.set("channels", self.audio.channels as i64);
        audio.set("format", sample_format_name(self.audio.format));

        let mut data = Data::new();
        data.set("name", self.name.as_str());
        data.set("video", Value::Object(video));
        data.set("audio", Value::Object(audio));
        data
    }

    pub fn from_data(data: &Data) -> Result<Self> {
        let name = match data.get("name") {
            Some(Value::String(v)) => v.clone(),
            None => "Unnamed".to_string(),
            _ => return Err(parse_err("profile.name must be a string")),
        };
        let defaults = VideoInfo::default();
        let video_data = object_field(data, "video", "profile")?;
        let mut video = defaults;
        if let Some(v) = video_data {
            let width = int_field(v, "output_width", defaults.output_width as i64, "profile.video")?;
            let height = int_field(v, "output_height", defaults.output_height as i64, "profile.video")?;
            let base_width = int_field(v, "base_width", width, "profile.video")?;
            let base_height = int_field(v, "base_height", height, "profile.video")?;
            if width <= 0 || height <= 0 || base_width <= 0 || base_height <= 0 {
                return Err(parse_err("profile.video sizes must be greater than zero"));
            }
            let num = int_field(v, "fps_num", defaults.fps.num as i64, "profile.video")?;
            let den = int_field(v, "fps_den", defaults.fps.den as i64, "profile.video")?;
            if num <= 0 || den <= 0 || num > u32::MAX as i64 || den > u32::MAX as i64 {
                return Err(parse_err("profile.video frame rate is out of range"));
            }
            let fps = Fps::new(num as u32, den as u32).map_err(parse_err)?;
            let format_id = int_field(v, "format", defaults.format.id() as i64, "profile.video")?;
            let format = u32::try_from(format_id)
                .ok()
                .and_then(ColorFormat::from_id)
                .ok_or_else(|| parse_err(format!("unknown pixel format id {format_id}")))?;
            video = VideoInfo {
                fps,
                base_width: base_width as u32,
                base_height: base_height as u32,
                output_width: width as u32,
                output_height: height as u32,
                format,
            };
        }

        let defaults_audio = AudioInfo::default();
        let mut audio = defaults_audio;
        if let Some(a) = object_field(data, "audio", "profile")? {
            let sample_rate = int_field(a, "sample_rate", defaults_audio.sample_rate as i64, "profile.audio")?;
            let channels = int_field(a, "channels", defaults_audio.channels as i64, "profile.audio")?;
            if sample_rate <= 0 || channels <= 0 || sample_rate > u32::MAX as i64 || channels > u32::MAX as i64 {
                return Err(parse_err("profile.audio values must be greater than zero"));
            }
            let format = match a.get("format") {
                None => defaults_audio.format,
                Some(Value::String(name)) => sample_format_from_name(name)
                    .ok_or_else(|| parse_err(format!("unknown audio sample format `{name}`")))?,
                Some(_) => return Err(parse_err("profile.audio.format must be a string")),
            };
            audio = AudioInfo {
                sample_rate: sample_rate as u32,
                channels: channels as u32,
                format,
            };
        }

        Ok(Self { name, video, audio })
    }

    pub fn to_json(&self) -> String {
        json::to_json_pretty(&Value::Object(self.to_data()))
    }

    pub fn from_json(text: &str) -> Result<Self> {
        Self::from_data(&json::data_from_json(text)?)
    }

    pub fn save_file(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref().to_string_lossy();
        let mut text = self.to_json();
        text.push('\n');
        write_file(&path, &text)
    }

    pub fn load_file(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_json(&read_file(&path.as_ref().to_string_lossy())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data;
    use crate::source::{Source, SourceCaps};
    use obs_graphics::Canvas;
    use std::sync::Mutex;

    struct TestColor(Mutex<[u8; 4]>);
    impl Source for TestColor {
        fn id(&self) -> &'static str {
            "color_source"
        }
        fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
            canvas.clear(*self.0.lock().unwrap());
        }
    }

    struct TestTone;
    impl Source for TestTone {
        fn id(&self) -> &'static str {
            "tone_source"
        }
        fn caps(&self) -> SourceCaps {
            SourceCaps::AUDIO
        }
    }

    fn new_ctx() -> OBSContext {
        let mut ctx = OBSContext::new(VideoInfo::new(64, 36, Fps::new_unchecked(25, 1)));
        ctx.registry_mut().register_source("color_source", |settings: &Data| {
            let c = settings.get_int("color").unwrap_or(0x0000_00FF) as u32;
            Ok(Box::new(TestColor(Mutex::new([
                (c >> 24) as u8,
                (c >> 16) as u8,
                (c >> 8) as u8,
                c as u8,
            ]))) as Box<dyn Source>)
        });
        ctx.registry_mut().register_source("tone_source", |_settings: &Data| {
            Ok(Box::new(TestTone) as Box<dyn Source>)
        });
        ctx
    }

    fn demo_collection() -> OBSContext {
        let mut ctx = new_ctx();
        let main = ctx.create_scene("Main").unwrap();
        let backup = ctx.create_scene("Backup").unwrap();
        let background = ctx
            .create_source("color_source", "Background", &data! { "color" => 0x101828FFu32 })
            .unwrap();
        let box_src = ctx
            .create_source("color_source", "Box", &data! { "color" => 0xFF3050FFu32 })
            .unwrap();
        let tone = ctx
            .create_source("tone_source", "Tone", &data! { "frequency" => 440.0f64, "volume" => 0.2f64 })
            .unwrap();
        let main_scene = main.as_scene().unwrap();
        main_scene.add_source(background.clone(), Transform::default());
        main_scene.add_source(
            box_src.clone(),
            Transform::at(12.5, -7.5)
                .with_scale(0.4, 0.4)
                .with_rotation(8.0)
                .with_crop(1, 2, 3, 4),
        );
        main_scene.add_source(tone.clone(), Transform::default());
        main_scene.set_visible(2, false);
        main_scene.set_volume(1, 0.5);
        main_scene.set_sync_offset_ms(2, 25);
        backup.as_scene().unwrap().add_source(box_src, Transform::at(3.0, 4.0));
        backup.as_scene().unwrap().add_source(background, Transform::default());
        ctx
    }

    #[test]
    fn transform_roundtrip() {
        let t = Transform::at(10.0, -20.5)
            .with_scale(0.25, 2.0)
            .with_rotation(-33.5)
            .with_crop(1, 2, 3, 4);
        let data = transform_to_data(&t);
        assert_eq!(transform_from_data(&data).unwrap(), t);
        assert_eq!(transform_from_data(&Data::new()).unwrap(), Transform::default());
        let mut bad = Data::new();
        bad.set("rotation", "fast");
        assert!(transform_from_data(&bad).is_err());
    }

    #[test]
    fn collection_roundtrip_through_file_is_identical() {
        let ctx = demo_collection();
        let mut collection = SceneCollection::from_context(&ctx, "Demo").unwrap();
        collection.current_scene = Some("Main".to_string());
        assert_eq!(collection.sources.len(), 5);

        let dir = std::env::temp_dir().join(format!("obs-rs-save-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("demo.json");
        collection.save_file(&path).unwrap();

        let loaded = SceneCollection::load_file(&path).unwrap();
        assert_eq!(loaded, collection);
        assert_eq!(loaded.current_scene.as_deref(), Some("Main"));
        let _ = std::fs::remove_dir_all(&dir);

        let mut ctx2 = new_ctx();
        loaded.apply(&mut ctx2).unwrap();
        let snapshot = SceneCollection::from_context(&ctx2, "Demo").unwrap();
        assert_eq!(snapshot.name, collection.name);
        assert_eq!(snapshot.sources, collection.sources);

        // The restored scene draws the same picture and keeps visibility.
        let mut canvas1 = Canvas::new(64, 36);
        let mut canvas2 = Canvas::new(64, 36);
        ctx.scene("Main").unwrap().render(&mut canvas1, 0);
        ctx2.scene("Main").unwrap().render(&mut canvas2, 0);
        assert_eq!(canvas1.pixels, canvas2.pixels);
        assert_eq!(
            ctx2.scene("Main").unwrap().items()[2].visible,
            false
        );
        assert_eq!(ctx2.scene("Backup").unwrap().item_count(), 2);
        assert_eq!(
            ctx2.source_settings("Tone").unwrap().get_float("volume"),
            Some(0.2)
        );
        // Audio controls (volume, mute, sync offset) survive too.
        let restored = ctx2.scene("Main").unwrap();
        assert_eq!(restored.audio_settings(1).unwrap().volume, 0.5);
        assert_eq!(restored.audio_settings(2).unwrap().sync_offset_ms, 25);
        assert_eq!(restored.audio_settings(0).unwrap(), AudioSettings::default());
        // A file without the `audio` key loads with default audio controls.
        let old = SceneCollection::from_json(
            r#"{"name":"old","sources":[{"name":"S","id":"scene","scene":{"items":[{"source":"T","transform":{"pos":{"x":1,"y":2}}}]}},{"name":"T","id":"tone_source"}]}"#,
        )
        .unwrap();
        let mut ctx3 = new_ctx();
        old.apply(&mut ctx3).unwrap();
        let item = ctx3.scene("S").unwrap().items().remove(0);
        assert_eq!(item.audio, AudioSettings::default());
        assert_eq!(item.transform.pos.x, 1.0);

        // Bad audio values are rejected.
        let bad = |json: &str| {
            SceneCollection::from_json(json)
        };
        assert!(bad(r#"{"name":"x","sources":[{"name":"S","id":"scene","scene":{"items":[{"source":"T","audio":{"volume":9.0}}]}}]}"#).is_err());
        assert!(bad(r#"{"name":"x","sources":[{"name":"S","id":"scene","scene":{"items":[{"source":"T","audio":{"muted":"yes"}}]}}]}"#).is_err());
        assert!(bad(r#"{"name":"x","sources":[{"name":"S","id":"scene","scene":{"items":[{"source":"T","audio":{"sync_offset_ms":100000}}]}}]}"#).is_err());
    }

    #[test]
    fn invalid_collections_are_rejected() {
        assert!(SceneCollection::from_json("not json").is_err());
        assert!(SceneCollection::from_data(&data! { "name" => "x" }).is_err());
        assert!(SceneCollection::from_json(
            r#"{"name":"x","sources":[{"name":"a","id":"color_source","settings":{},"scene":{"items":[{"source":"missing"}]}}]}"#
        )
        .is_ok());
        // Applying a broken reference fails instead of panicking.
        let broken = SceneCollection::from_json(
            r#"{"name":"x","sources":[{"name":"S","id":"scene","settings":{},"scene":{"items":[{"source":"Ghost"}]}}]}"#,
        )
        .unwrap();
        let mut ctx = new_ctx();
        assert!(broken.apply(&mut ctx).is_err());

        // Duplicate names are rejected.
        let dup = SceneCollection::from_json(
            r#"{"name":"x","sources":[{"name":"a","id":"color_source"},{"name":"a","id":"color_source"}]}"#,
        )
        .unwrap();
        let mut ctx = new_ctx();
        assert!(dup.apply(&mut ctx).is_err());
    }

    #[test]
    fn profile_roundtrip() {
        let ctx = new_ctx();
        let profile = Profile::from_context(&ctx, "1080p60");
        assert_eq!(profile.video.output_width, 64);
        assert_eq!(profile.video.fps.num, 25);
        let back = Profile::from_data(&profile.to_data()).unwrap();
        assert_eq!(back, profile);

        let mut ctx2 = OBSContext::with_defaults();
        back.apply(&mut ctx2);
        assert_eq!(*ctx2.video(), profile.video);
        assert_eq!(*ctx2.audio(), profile.audio);

        let dir = std::env::temp_dir().join(format!("obs-rs-profile-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile.json");
        profile.save_file(&path).unwrap();
        assert_eq!(Profile::load_file(&path).unwrap(), profile);
        let _ = std::fs::remove_dir_all(&dir);

        // Defaults fill missing keys; bad values fail.
        let sparse = Profile::from_json(r#"{"name":"minimal","video":{"output_width":1280,"output_height":720,"fps_num":30000,"fps_den":1001}}"#).unwrap();
        assert_eq!(sparse.video.output_width, 1280);
        assert_eq!(sparse.video.base_width, 1280);
        assert_eq!(sparse.video.fps, Fps::new_unchecked(30000, 1001));
        assert_eq!(sparse.audio, AudioInfo::default());
        assert!(Profile::from_json(r#"{"video":{"output_width":0,"output_height":720}}"#).is_err());
        assert!(Profile::from_json(r#"{"video":{"fps_num":0,"fps_den":1}}"#).is_err());
        assert!(Profile::from_json(r#"{"audio":{"format":"MP3"}}"#).is_err());
        assert!(Profile::from_json("[]").is_err());
    }
}
