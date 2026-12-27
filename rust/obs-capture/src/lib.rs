//! Real capture sources for the Rust OBS remake. Counterpart of the C capture
//! plugins (`linux-capture`, `win-capture`, `mac-capture`, `image-source`,
//! `obs-text`, `obs-ffmpeg` media source).
//!
//! All live inputs run through the `ffmpeg` binary, the same helper-process
//! design as recording and audio capture, so no system capture headers or
//! libraries are needed. Each source keeps only the newest frame and drops
//! older frames, which keeps latency low on slow machines.
//!
//! - `screen_capture`, `window_capture`, `game_capture`: display capture.
//!   The `display` setting or the system picks X11 (Linux), GDI (Windows) or
//!   AVFoundation (macOS); `lavfi:<filter>` is a virtual source.
//! - `camera_capture`: webcam through v4l2, dshow or avfoundation, or
//!   `lavfi:<filter>`.
//! - `image_source`: image file decoded once to RGBA, then integer blit.
//! - `text_source`: built-in 5x7 bitmap font, cached text bitmap.
//! - `media_source`: looping video file with video and audio.

pub mod camera;
pub mod image;
pub mod media;
pub mod pipe;
pub mod screen;
pub mod text;

pub use camera::{camera_args, camera_input_args, CameraCaptureSource, CameraSpec};
pub use image::{load_image, ImageSource, ImageSpec};
pub use media::{media_audio_args, media_video_args, MediaSource, MediaSpec};
pub use pipe::{blit_nearest, capture_head_args, rawvideo_output_args, RawVideoPipe};
pub use screen::{display_args, display_input_args, DisplayCaptureSource, DisplayMode, DisplaySpec};
pub use text::{render_text, TextSource, TextSpec};

use obs_core::prelude::*;

pub const MODULE_NAME: &str = "obs_capture";

/// FFmpeg executable: the explicit setting, else `$OBS_FFMPEG`, else a
/// bundled copy next to this executable, else `ffmpeg` from `PATH`.
pub fn ffmpeg_bin(setting: Option<&str>) -> String {
    if let Some(path) = setting.filter(|s| !s.is_empty()) {
        return path.to_string();
    }
    match std::env::var("OBS_FFMPEG") {
        Ok(path) if !path.is_empty() => path,
        _ => obs_core::bundled_tool("ffmpeg").unwrap_or_else(|| "ffmpeg".to_string()),
    }
}

/// ffprobe executable: the explicit setting, else `$OBS_FFPROBE`, else a
/// bundled copy next to this executable, else `ffprobe` from `PATH`.
pub fn ffprobe_bin(setting: Option<&str>) -> String {
    if let Some(path) = setting.filter(|s| !s.is_empty()) {
        return path.to_string();
    }
    match std::env::var("OBS_FFPROBE") {
        Ok(path) if !path.is_empty() => path,
        _ => obs_core::bundled_tool("ffprobe").unwrap_or_else(|| "ffprobe".to_string()),
    }
}

/// Register the capture sources in `ctx`.
pub fn register(ctx: &mut OBSContext) {
    let reg = ctx.registry_mut();
    reg.register_source("screen_capture", |settings: &Data| {
        Ok(Box::new(DisplayCaptureSource::from_settings(
            DisplayMode::Screen,
            settings,
        )) as Box<dyn Source>)
    });
    reg.register_source("window_capture", |settings: &Data| {
        Ok(Box::new(DisplayCaptureSource::from_settings(
            DisplayMode::Window,
            settings,
        )) as Box<dyn Source>)
    });
    reg.register_source("game_capture", |settings: &Data| {
        Ok(Box::new(DisplayCaptureSource::from_settings(
            DisplayMode::Game,
            settings,
        )) as Box<dyn Source>)
    });
    reg.register_source("camera_capture", |settings: &Data| {
        Ok(Box::new(CameraCaptureSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_source("image_source", |settings: &Data| {
        Ok(Box::new(ImageSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_source("text_source", |settings: &Data| {
        Ok(Box::new(TextSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_source("media_source", |settings: &Data| {
        Ok(Box::new(MediaSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_module(ModuleInfo {
        name: MODULE_NAME.to_string(),
        description: "Capture sources through ffmpeg: screen, window, game region, camera, image, text, media".to_string(),
        sources: vec![
            "screen_capture".into(),
            "window_capture".into(),
            "game_capture".into(),
            "camera_capture".into(),
            "image_source".into(),
            "text_source".into(),
            "media_source".into(),
        ],
        filters: Vec::new(),
        transitions: Vec::new(),
        services: Vec::new(),
        encoders: Vec::new(),
        outputs: Vec::new(),
    });
}
