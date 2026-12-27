//! Audio mixing settings and monitor output, counterpart of the audio
//! controls in `obs-source.c` (volume, mute, sync offset, monitoring) and
//! `obs-output.c` (`obs_output_set_audio_encoder` style audio taps).

use crate::error::Result;
use obs_media::AudioFrame;

/// Per-source audio controls applied when a scene mixes audio. Values are
/// linear: `1.0` is 0 dB (100 %), `0.5` is about -6 dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioSettings {
    /// Linear gain. `0.0` is silent, `1.0` is unchanged, `2.0` doubles.
    pub volume: f32,
    /// Muted sources are not mixed.
    pub muted: bool,
    /// Sync offset in milliseconds. Positive values delay the source, so
    /// its sound comes later. Negative values skip the start of the source
    /// (its sound comes earlier). 0 keeps the source in sync.
    pub sync_offset_ms: i32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            sync_offset_ms: 0,
        }
    }
}

impl AudioSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Clamp fields to their valid ranges.
    pub fn sanitized(self) -> Self {
        Self {
            volume: if self.volume.is_finite() {
                self.volume.clamp(0.0, 2.0)
            } else {
                1.0
            },
            muted: self.muted,
            sync_offset_ms: self.sync_offset_ms.clamp(-60_000, 60_000),
        }
    }
}

/// Receiver of mixed scene audio, for example a monitor speaker or a file.
/// Counterpart of the audio callback of `obs_output_t` and of audio
/// monitoring in `libobs/audio-monitoring`.
pub trait AudioSink: Send {
    /// Take one mixed block. Blocks arrive once per video frame.
    fn write(&mut self, frame: &AudioFrame) -> Result<()>;

    /// Stop and release resources. Called when monitoring stops.
    fn close(&mut self);
}
