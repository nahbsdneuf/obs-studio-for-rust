//! Built-in encoders. `RawEncoder` passes pixels through as packets;
//! `NullEncoder` discards frames. Real codecs (x264, NVENC, FFmpeg) replace
//! these later.

use obs_core::prelude::*;
use obs_media::conversion::convert_frame;

/// Uncompressed encoder: one packet per frame in RGBA8.
pub struct RawEncoder {
    frames: u64,
}

impl RawEncoder {
    pub fn new() -> Self {
        Self { frames: 0 }
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }
}

impl Default for RawEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder for RawEncoder {
    fn id(&self) -> &'static str {
        "obs_raw"
    }

    fn start(&mut self, _info: &VideoInfo) -> Result<()> {
        self.frames = 0;
        Ok(())
    }

    fn encode_video(&mut self, frame: &VideoFrame) -> Result<Vec<Packet>> {
        let rgba = convert_frame(frame, ColorFormat::Rgba)
            .ok_or_else(|| ObsError::Encoding(format!("cannot convert {} to RGBA", frame.format.name())))?;
        self.frames += 1;
        Ok(vec![Packet {
            data: rgba.data,
            timestamp_ns: frame.timestamp_ns,
            keyframe: true,
        }])
    }

    fn stop(&mut self) {}
}

/// Encoder that drops every frame and sends no packets.
pub struct NullEncoder;

impl Encoder for NullEncoder {
    fn id(&self) -> &'static str {
        "obs_null"
    }

    fn start(&mut self, _info: &VideoInfo) -> Result<()> {
        Ok(())
    }

    fn encode_video(&mut self, _frame: &VideoFrame) -> Result<Vec<Packet>> {
        Ok(Vec::new())
    }

    fn stop(&mut self) {}
}
