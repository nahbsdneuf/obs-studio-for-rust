//! Output trait, counterpart of `struct obs_output_info` (`obs-output.c`).

use crate::data::Data;
use crate::encoder::Packet;
use crate::error::Result;
use crate::video::VideoInfo;
use obs_media::{AudioFrame, AudioInfo};

/// Send video packets and mixed audio to a destination: a file, a stream
/// service or nowhere.
pub trait Output: Send {
    fn id(&self) -> &'static str;

    /// Apply output settings, counterpart of `obs_output_update`.
    fn update(&mut self, _settings: &Data) {}

    /// Start the output, counterpart of `obs_output_start`. The output gets
    /// the video and audio format it will receive.
    fn start(&mut self, video: &VideoInfo, audio: &AudioInfo, encoder: &str) -> Result<()>;

    /// Receive one encoded video packet.
    fn on_packet(&mut self, packet: &Packet) -> Result<()>;

    /// Receive one block of mixed audio (one block per video frame).
    /// Outputs that carry no audio ignore it.
    fn on_audio(&mut self, _frame: &AudioFrame) -> Result<()> {
        Ok(())
    }

    /// Save a replay clip to `path` (replay buffer outputs). Returns `true`
    /// when a clip was written, `false` when the output has no replay
    /// buffer.
    fn save_replay(&mut self, _path: &str) -> Result<bool> {
        Ok(false)
    }

    /// Stop and flush the output, counterpart of `obs_output_stop`.
    fn stop(&mut self);
}

/// Counters of one active output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputStats {
    pub name: String,
    pub packets: u64,
    pub bytes: u64,
}
