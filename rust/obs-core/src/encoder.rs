//! Encoder trait and packets, counterpart of `struct obs_encoder_info`.

use crate::error::Result;
use crate::video::VideoInfo;
use obs_media::VideoFrame;

/// One encoded chunk of data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub data: Vec<u8>,
    pub timestamp_ns: u64,
    pub keyframe: bool,
}

/// Turn video frames into packets (encoded bitstream or raw bytes).
pub trait Encoder: Send {
    fn id(&self) -> &'static str;

    /// Prepare encoding for the given video settings, counterpart of
    /// `obs_encoder_initialize`.
    fn start(&mut self, info: &VideoInfo) -> Result<()>;

    /// Encode one frame. Returns zero or more packets.
    fn encode_video(&mut self, frame: &VideoFrame) -> Result<Vec<Packet>>;

    /// Release resources, counterpart of `obs_encoder_shutdown`.
    fn stop(&mut self);
}
