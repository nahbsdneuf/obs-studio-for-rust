//! FFmpeg recording and streaming for the Rust OBS remake.
//!
//! Counterpart of `plugins/obs-ffmpeg` (`obs-ffmpeg-output.c` and the
//! `ffmpeg-mux` helper). Video comes in as raw RGBA from the
//! `ffmpeg_rawvideo` encoder and audio as mixed float frames from the scene.
//! The `ffmpeg_recording` output starts one `ffmpeg` process, pipes the
//! video to its stdin and the audio to fd 3, and lets FFmpeg encode and mux
//! the result: a file (MP4, MKV, MOV, FLV, ...) or a stream URL
//! (`rtmp://`, `srt://`, ...).
//!
//! The app starts and stops `ffmpeg` itself; the user never runs it. The
//! binary is taken from the `OBS_FFMPEG` environment variable or the
//! `ffmpeg` setting, else `ffmpeg` is looked up in `PATH`.

pub mod encoder;
pub mod recorder;
pub mod replay;
pub mod stream;

pub use encoder::RawVideoEncoder;
pub use replay::FfmpegReplayOutput;
pub use stream::FfmpegStreamOutput;
pub use recorder::{
    FfmpegRecorder, FfmpegSettings, AUDIO_FD, DEFAULT_AUDIO_BITRATE, DEFAULT_AUDIO_CODEC,
    DEFAULT_CODEC, DEFAULT_CRF, DEFAULT_PRESET,
};

use obs_core::prelude::*;
use std::process::{Command, Stdio};

pub const MODULE_NAME: &str = "obs_ffmpeg";

/// Check that `bin -version` runs.
pub fn ffmpeg_available(bin: &str) -> bool {
    Command::new(bin)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Register the FFmpeg encoder and recording output in `ctx`.
pub fn register(ctx: &mut OBSContext) {
    let reg = ctx.registry_mut();

    reg.register_encoder("ffmpeg_rawvideo", || {
        Box::new(RawVideoEncoder::new()) as Box<dyn Encoder>
    });
    reg.register_output("ffmpeg_recording", || {
        Box::new(FfmpegRecorder::new()) as Box<dyn Output>
    });
    reg.register_output("ffmpeg_stream", || {
        Box::new(FfmpegStreamOutput::new()) as Box<dyn Output>
    });
    reg.register_output("ffmpeg_replay", || {
        Box::new(FfmpegReplayOutput::new()) as Box<dyn Output>
    });

    reg.register_module(ModuleInfo {
        name: MODULE_NAME.to_string(),
        description: "FFmpeg recording, streaming with reconnect and delay, and replay buffer through the ffmpeg binary".to_string(),
        sources: Vec::new(),
        filters: Vec::new(),
        transitions: Vec::new(),
        services: Vec::new(),
        encoders: vec!["ffmpeg_rawvideo".into()],
        outputs: vec![
            "ffmpeg_recording".into(),
            "ffmpeg_stream".into(),
            "ffmpeg_replay".into(),
        ],
    });
}
