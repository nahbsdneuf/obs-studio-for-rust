//! Audio types: sample format, stream info and planar float frames.

/// Sample format of an audio stream. The pipeline works in 32-bit float.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SampleFormat {
    U8,
    S16,
    S32,
    F32,
}

/// Audio stream description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u32,
    pub format: SampleFormat,
}

impl AudioInfo {
    pub fn new(sample_rate: u32, channels: u32) -> Self {
        Self {
            sample_rate,
            channels,
            format: SampleFormat::F32,
        }
    }
}

impl Default for AudioInfo {
    fn default() -> Self {
        Self::new(48_000, 2)
    }
}

/// One block of audio. Samples are planar: channel `c` starts at
/// `c * frames`.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioFrame {
    pub info: AudioInfo,
    pub frames: usize,
    pub data: Vec<f32>,
}

impl AudioFrame {
    /// All-zero frame.
    pub fn silence(info: AudioInfo, frames: usize) -> Self {
        Self {
            info,
            frames,
            data: vec![0.0; frames * info.channels.max(1) as usize],
        }
    }

    pub fn channel(&self, channel: usize) -> Option<&[f32]> {
        if channel >= self.info.channels as usize {
            return None;
        }
        let start = channel * self.frames;
        Some(&self.data[start..start + self.frames])
    }

    pub fn channel_mut(&mut self, channel: usize) -> Option<&mut [f32]> {
        if channel >= self.info.channels as usize {
            return None;
        }
        let start = channel * self.frames;
        Some(&mut self.data[start..start + self.frames])
    }

    /// Convert to interleaved samples (L, R, L, R ...).
    pub fn interleaved(&self) -> Vec<f32> {
        let channels = self.info.channels as usize;
        let mut out = Vec::with_capacity(self.frames * channels);
        for i in 0..self.frames {
            for c in 0..channels {
                out.push(self.data[c * self.frames + i]);
            }
        }
        out
    }

    /// Build a planar frame from interleaved samples.
    pub fn from_interleaved(info: AudioInfo, frames: usize, samples: &[f32]) -> Option<Self> {
        let channels = info.channels as usize;
        if channels == 0 || samples.len() != frames * channels {
            return None;
        }
        let mut frame = Self::silence(info, frames);
        for i in 0..frames {
            for c in 0..channels {
                frame.data[c * frames + i] = samples[i * channels + c];
            }
        }
        Some(frame)
    }

    /// Largest absolute sample value (0..=1 for normal audio).
    pub fn peak(&self) -> f32 {
        self.data.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    /// Add another frame into this one. Clips to -1..=1. Frames with a
    /// different layout are ignored.
    pub fn mix_into(&mut self, other: &AudioFrame) {
        if self.frames != other.frames || self.info.channels != other.info.channels {
            return;
        }
        for (dst, src) in self.data.iter_mut().zip(other.data.iter()) {
            *dst = (*dst + *src).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_roundtrip() {
        let info = AudioInfo::new(48_000, 2);
        let samples = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        let frame = AudioFrame::from_interleaved(info, 3, &samples).unwrap();
        assert_eq!(frame.channel(0).unwrap(), &[0.1, 0.3, 0.5]);
        assert_eq!(frame.channel(1).unwrap(), &[0.2, 0.4, 0.6]);
        assert_eq!(frame.interleaved(), samples);
    }
}
