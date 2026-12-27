//! Sine tone audio source: gives every scene a sound to record and stream
//! until real audio devices exist.

use obs_core::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Generates a continuous sine wave. Settings: `frequency` (Hz, default
/// 440), `volume` (0..=1, default 0.25).
pub struct ToneSource {
    params: Mutex<(f64, f32)>,
    samples: AtomicU64,
}

impl ToneSource {
    pub fn from_settings(settings: &Data) -> Self {
        let frequency = settings.get_float("frequency").unwrap_or(440.0).clamp(1.0, 24_000.0);
        let volume = settings.get_float("volume").unwrap_or(0.25).clamp(0.0, 1.0) as f32;
        Self {
            params: Mutex::new((frequency, volume)),
            samples: AtomicU64::new(0),
        }
    }

    pub fn frequency(&self) -> f64 {
        self.params.lock().unwrap().0
    }

    pub fn volume(&self) -> f32 {
        self.params.lock().unwrap().1
    }
}

impl Source for ToneSource {
    fn id(&self) -> &'static str {
        "tone_source"
    }

    fn caps(&self) -> SourceCaps {
        SourceCaps::AUDIO
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props
            .add_float("frequency", "Frequency (Hz)", 440.0)
            .set_range(20.0, 20_000.0)
            .set_step(1.0);
        props
            .add_float("volume", "Volume", 0.25)
            .set_range(0.0, 1.0)
            .set_step(0.01);
        props
    }

    fn update(&self, settings: &Data) {
        let mut params = self.params.lock().unwrap();
        if let Some(frequency) = settings.get_float("frequency") {
            params.0 = frequency.clamp(1.0, 24_000.0);
        }
        if let Some(volume) = settings.get_float("volume") {
            params.1 = volume.clamp(0.0, 1.0) as f32;
        }
    }

    fn audio_render(&self, info: &AudioInfo, frames: usize) -> Option<AudioFrame> {
        if info.sample_rate == 0 || info.channels == 0 {
            return None;
        }
        let (frequency, volume) = *self.params.lock().unwrap();
        let start = self.samples.fetch_add(frames as u64, Ordering::Relaxed);
        let step = 2.0 * std::f64::consts::PI * frequency / info.sample_rate as f64;

        let mut frame = AudioFrame::silence(*info, frames);
        for i in 0..frames {
            let value = (((start + i as u64) as f64) * step).sin() as f32 * volume;
            for channel in 0..info.channels as usize {
                frame.data[channel * frames + i] = value;
            }
        }
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    #[test]
    fn tone_is_continuous_and_matches_settings() {
        let src = ToneSource::from_settings(&data! { "frequency" => 480.0f64, "volume" => 0.5f64 });
        assert_eq!(src.frequency(), 480.0);
        assert_eq!(src.volume(), 0.5);

        let info = AudioInfo::new(48_000, 2);
        // 100 samples per block, 480 Hz at 48 kHz = one period per 100 samples.
        let first = src.audio_render(&info, 100).unwrap();
        let second = src.audio_render(&info, 100).unwrap();
        assert_eq!(first.frames, 100);
        let ch0 = first.channel(0).unwrap();
        let next = second.channel(0).unwrap();
        // One full period later: same shape, up to rounding.
        for (a, b) in ch0.iter().zip(next.iter()) {
            assert!((a - b).abs() < 1e-5, "phase drift: {a} vs {b}");
        }
        assert_eq!(first.channel(0).unwrap(), first.channel(1).unwrap());
        assert!((first.peak() - 0.5).abs() < 1e-3);
        assert!((first.data[25] - 0.5).abs() < 1e-3); // sin(pi/2)
        assert!(first.data[0].abs() < 1e-6); // starts at zero phase
    }

    #[test]
    fn update_changes_volume() {
        let src = ToneSource::from_settings(&Data::new());
        assert_eq!(src.frequency(), 440.0);
        src.update(&data! { "volume" => 0.0f64 });
        let info = AudioInfo::new(48_000, 1);
        let frame = src.audio_render(&info, 64).unwrap();
        assert_eq!(frame.peak(), 0.0);
        assert_eq!(src.properties().len(), 2);
    }
}
