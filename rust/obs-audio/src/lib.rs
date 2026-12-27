//! Audio devices for the Rust OBS remake. Counterpart of
//! `libobs/audio-monitoring` and the audio capture plugins.
//!
//! - `devices`: list capture and playback devices.
//! - `capture`: `audio_capture` source: microphone / line-in through FFmpeg.
//! - `monitor`: `MonitorSink`: play the mixed scene audio on the speakers.
//!
//! Device I/O runs through the `ffmpeg` binary, the same helper-process
//! design as recording, so no system audio development headers are needed.
//! On Linux the backend is ALSA; on Windows DirectShow; on macOS
//! AVFoundation. A device name that starts with `lavfi:` uses an FFmpeg
//! virtual source instead of hardware.

pub mod capture;
pub mod devices;
pub mod monitor;

pub use capture::{capture_args, capture_input_args, AudioCaptureSource};
pub use devices::{
    default_capture_device, default_output_device, list_devices, list_inputs, list_outputs,
    parse_proc_asound_pcm, AudioDevice,
};
pub use monitor::{monitor_args, monitor_supported, MonitorSink};

use obs_core::prelude::*;

pub const MODULE_NAME: &str = "obs_audio";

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

/// Register the audio capture source in `ctx`.
pub fn register(ctx: &mut OBSContext) {
    let reg = ctx.registry_mut();
    reg.register_source("audio_capture", |settings: &Data| {
        Ok(Box::new(AudioCaptureSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_module(ModuleInfo {
        name: MODULE_NAME.to_string(),
        description: "Audio capture and monitoring through ffmpeg (ALSA, dshow, avfoundation, lavfi)".to_string(),
        sources: vec!["audio_capture".to_string()],
        filters: Vec::new(),
        transitions: Vec::new(),
        services: Vec::new(),
        encoders: Vec::new(),
        outputs: Vec::new(),
    });
}
