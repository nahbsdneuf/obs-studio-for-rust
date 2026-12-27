//! Pass-through RGBA encoder that feeds `FfmpegRecorder`.

use obs_core::prelude::*;
use obs_media::conversion::convert_frame;

/// Converts each frame to packed RGBA8 and sends it as one packet, the raw
/// input format of the `ffmpeg` process.
pub struct RawVideoEncoder {
    frames: u64,
}

impl RawVideoEncoder {
    pub fn new() -> Self {
        Self { frames: 0 }
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }
}

impl Default for RawVideoEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder for RawVideoEncoder {
    fn id(&self) -> &'static str {
        "ffmpeg_rawvideo"
    }

    fn start(&mut self, _info: &VideoInfo) -> Result<()> {
        self.frames = 0;
        Ok(())
    }

    fn encode_video(&mut self, frame: &VideoFrame) -> Result<Vec<Packet>> {
        let rgba = convert_frame(frame, ColorFormat::Rgba).ok_or_else(|| {
            ObsError::Encoding(format!(
                "cannot convert {} to RGBA for ffmpeg",
                frame.format.name()
            ))
        })?;
        self.frames += 1;
        Ok(vec![Packet {
            data: rgba.data,
            timestamp_ns: frame.timestamp_ns,
            keyframe: true,
        }])
    }

    fn stop(&mut self) {}
}
