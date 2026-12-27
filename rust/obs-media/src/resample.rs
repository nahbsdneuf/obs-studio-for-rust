//! Streaming audio resampler: converts planar float frames between sample
//! rates with linear interpolation. Counterpart of the resampler in
//! `libobs/media-io/audio-resampler.c`.
//!
//! The resampler keeps the fractional read position and the last sample of
//! the previous block, so the output of many small blocks is the same as the
//! output of one big block (up to float rounding).

use crate::audio::{AudioFrame, AudioInfo, SampleFormat};

/// Resamples a stream of `AudioFrame`s to another sample rate.
pub struct Resampler {
    in_rate: u32,
    out_rate: u32,
    channels: u32,
    /// Next read position in input samples, relative to the current block.
    pos: f64,
    /// Last sample of the previous block per channel.
    prev: Vec<f32>,
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32, channels: u32) -> Self {
        Self {
            in_rate: in_rate.max(1),
            out_rate: out_rate.max(1),
            channels: channels.max(1),
            pos: 0.0,
            prev: vec![0.0; channels.max(1) as usize],
        }
    }

    pub fn in_rate(&self) -> u32 {
        self.in_rate
    }

    pub fn out_rate(&self) -> u32 {
        self.out_rate
    }

    /// Drop buffered state (for example after a seek or a pause).
    pub fn reset(&mut self) {
        self.pos = 0.0;
        self.prev.fill(0.0);
    }

    /// Resample one block. Returns a frame at the output rate. For equal
    /// rates the samples are copied unchanged.
    pub fn process(&mut self, input: &AudioFrame) -> AudioFrame {
        let info = AudioInfo {
            sample_rate: self.out_rate,
            channels: self.channels,
            format: SampleFormat::F32,
        };
        let channels = self.channels as usize;
        let frames = input.frames;
        if frames == 0 {
            return AudioFrame::silence(info, 0);
        }
        if self.in_rate == self.out_rate {
            let mut out = AudioFrame::silence(info, frames);
            for c in 0..channels {
                let src = input.channel(c);
                let dst = out.channel_mut(c).unwrap();
                if let Some(src) = src {
                    dst.copy_from_slice(&src[..frames]);
                    self.prev[c] = src[frames - 1];
                }
            }
            return out;
        }

        let step = self.in_rate as f64 / self.out_rate as f64;
        // Upper bound on output samples produced from this block.
        let capacity = ((frames as f64 - self.pos) / step).ceil() as usize + 2;
        let mut out = AudioFrame::silence(info, capacity);
        let mut produced = 0usize;
        let start_pos = self.pos;
        let mut p = start_pos;
        for c in 0..channels {
            let src = match input.channel(c) {
                Some(s) => s,
                None => continue,
            };
            let prev = self.prev[c];
            let dst = out.channel_mut(c).unwrap();
            let mut local = 0usize;
            let mut q = start_pos;
            while q < frames as f64 {
                let i = q.floor() as isize;
                let value = if i < 0 {
                    // Position just before this block: interpolate from the
                    // last sample of the previous block to `src[0]`.
                    let frac = (q + 1.0) as f32;
                    prev + (src[0] - prev) * frac
                } else {
                    let i = i as usize;
                    if i + 1 >= frames {
                        // Need the first sample of the next block.
                        break;
                    }
                    let frac = (q - i as f64) as f32;
                    src[i] + (src[i + 1] - src[i]) * frac
                };
                dst[local] = value;
                local += 1;
                q += step;
            }
            if c == 0 {
                p = q;
                produced = local;
            }
            self.prev[c] = src[frames - 1];
        }
        // `p` is the position after this block; it is in (-1, step) and can
        // be negative when the next sample falls just before the next block.
        self.pos = p - frames as f64;
        let mut trimmed = AudioFrame::silence(info, produced);
        for c in 0..channels {
            let src = out.channel(c).unwrap();
            let dst = trimmed.channel_mut(c).unwrap();
            dst.copy_from_slice(&src[..produced]);
        }
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_frame(rate: u32, channels: u32, frames: usize, freq: f64, start: usize) -> AudioFrame {
        let info = AudioInfo::new(rate, channels);
        let mut frame = AudioFrame::silence(info, frames);
        for i in 0..frames {
            let t = (start + i) as f64 / rate as f64;
            let v = (2.0 * std::f64::consts::PI * freq * t).sin() as f32;
            for c in 0..channels as usize {
                frame.data[c * frames + i] = v;
            }
        }
        frame
    }

    fn zero_crossing_freq(frame: &AudioFrame, rate: u32) -> f64 {
        let ch = frame.channel(0).unwrap();
        let mut crossings = 0usize;
        for w in ch.windows(2) {
            if w[0] <= 0.0 && w[1] > 0.0 {
                crossings += 1;
            }
        }
        crossings as f64 * rate as f64 / ch.len() as f64
    }

    #[test]
    fn same_rate_is_passthrough() {
        let mut r = Resampler::new(48_000, 48_000, 2);
        let input = sine_frame(48_000, 2, 480, 440.0, 0);
        let out = r.process(&input);
        assert_eq!(out.frames, 480);
        assert_eq!(out.data, input.data);
    }

    #[test]
    fn constant_stays_constant() {
        for (in_rate, out_rate) in [(44_100, 48_000), (48_000, 44_100), (22_050, 48_000), (96_000, 48_000)] {
            let mut r = Resampler::new(in_rate, out_rate, 2);
            let info = AudioInfo::new(in_rate, 2);
            let mut input = AudioFrame::silence(info, 4410);
            input.data.fill(0.5);
            let out = r.process(&input);
            let expected = (4410.0 * out_rate as f64 / in_rate as f64).round() as usize;
            assert!((out.frames as i64 - expected as i64).abs() <= 2, "{in_rate}->{out_rate}: {} vs {expected}", out.frames);
            assert_eq!(out.info.sample_rate, out_rate);
            for s in &out.data {
                assert!((*s - 0.5).abs() < 1e-4, "sample {s} drifted");
            }
        }
    }

    #[test]
    fn keeps_tone_frequency_and_length() {
        let mut r = Resampler::new(44_100, 48_000, 2);
        // 1 second of 440 Hz at 44.1 kHz, in one block.
        let input = sine_frame(44_100, 2, 44_100, 440.0, 0);
        let out = r.process(&input);
        assert_eq!(out.info, AudioInfo::new(48_000, 2));
        assert!((out.frames as i64 - 48_000).abs() <= 2, "frames {}", out.frames);
        let freq = zero_crossing_freq(&out, 48_000);
        assert!((freq - 440.0).abs() < 2.0, "frequency {freq}");
        assert!((out.peak() - 1.0).abs() < 0.02);
        assert_eq!(out.channel(0), out.channel(1));
    }

    #[test]
    fn chunked_equals_one_block() {
        let mut whole = Resampler::new(44_100, 48_000, 1);
        let big = sine_frame(44_100, 1, 4410, 440.0, 0);
        let one = whole.process(&big);

        let mut chunked = Resampler::new(44_100, 48_000, 1);
        let mut total = 0usize;
        let mut samples = Vec::new();
        for chunk in 0..10 {
            let part = sine_frame(44_100, 1, 441, 440.0, chunk * 441);
            let out = chunked.process(&part);
            total += out.frames;
            samples.extend_from_slice(out.channel(0).unwrap());
        }
        assert!((total as i64 - one.frames as i64).abs() <= 2);
        assert_eq!(samples.len(), total);
        let n = one.frames.min(total).min(4800);
        for i in 0..n {
            let a = one.channel(0).unwrap()[i];
            let b = samples[i];
            assert!((a - b).abs() < 1e-4, "sample {i}: {a} vs {b}");
        }
    }
}
