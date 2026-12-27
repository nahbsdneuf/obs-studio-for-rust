//! Microphone / line-in capture source (`audio_capture`).
//!
//! Capture runs through one helper process: `ffmpeg` reads the device and
//! writes raw little-endian 32-bit float samples to its stdout. A reader
//! thread moves the samples into a queue; `audio_render` takes one video
//! frame worth of samples from the queue and converts them to the mix
//! format (channels and sample rate).
//!
//! The device name chooses the backend:
//! - `lavfi:<filter>` uses an FFmpeg virtual source, for example
//!   `lavfi:sine=frequency=440:sample_rate=48000`. It needs no hardware.
//! - Linux: ALSA (`-f alsa -i <device>`), for example `default` or `hw:0,0`.
//! - Windows: DirectShow (`-f dshow -i audio=<device>`).
//! - macOS: AVFoundation (`-f avfoundation -i :<device>`).

use obs_core::prelude::*;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::ffmpeg_bin;

/// FFmpeg input arguments for a capture device name.
pub fn capture_input_args(device: &str) -> Vec<String> {
    if let Some(filter) = device.strip_prefix("lavfi:") {
        return vec!["-f".into(), "lavfi".into(), "-i".into(), filter.to_string()];
    }
    #[cfg(target_os = "windows")]
    {
        vec!["-f".into(), "dshow".into(), "-i".into(), format!("audio={device}")]
    }
    #[cfg(target_os = "macos")]
    {
        vec!["-f".into(), "avfoundation".into(), "-i".into(), format!(":{device}")]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        vec!["-f".into(), "alsa".into(), "-i".into(), device.to_string()]
    }
}

/// Full FFmpeg argument list for capture: input device, then raw f32le on
/// stdout (`pipe:1`).
pub fn capture_args(device: &str, sample_rate: u32, channels: u32) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
    ];
    args.extend(capture_input_args(device));
    args.extend([
        "-vn".into(),
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        sample_rate.to_string(),
        "-ac".into(),
        channels.to_string(),
        "pipe:1".into(),
    ]);
    args
}

/// A live capture device. Implements `Source` (id `audio_capture`).
pub struct AudioCaptureSource {
    device: String,
    /// Sample rate and channel count the helper process produces.
    rate: u32,
    channels: u32,
    /// Interleaved f32 samples waiting to be mixed.
    queue: Arc<Mutex<VecDeque<f32>>>,
    error: Arc<Mutex<Option<String>>>,
    resampler: Mutex<Option<Resampler>>,
    child: Mutex<Option<Child>>,
}

impl AudioCaptureSource {
    /// Start a capture process with ready-made FFmpeg arguments (output must
    /// be raw f32le on `pipe:1`).
    pub fn spawn(ffmpeg: &str, args: &[String], rate: u32, channels: u32) -> std::io::Result<Self> {
        let mut child = Command::new(ffmpeg)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no capture stdout"))?;
        let queue: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::new()));
        let queue_reader = queue.clone();
        // Keep at most 5 seconds of audio; drop the oldest samples when the
        // consumer falls behind so latency stays bounded.
        let max_samples = (rate as usize).saturating_mul(channels as usize).saturating_mul(5);
        std::thread::spawn(move || {
            let mut bytes = vec![0u8; 8192];
            let mut rest: Vec<u8> = Vec::new();
            loop {
                let n = match stdout.read(&mut bytes) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                rest.extend_from_slice(&bytes[..n]);
                let whole = rest.len() / 4 * 4;
                let mut queue = queue_reader.lock().unwrap();
                for chunk in rest[..whole].chunks_exact(4) {
                    let sample = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    queue.push_back(if sample.is_finite() { sample } else { 0.0 });
                }
                rest.drain(..whole);
                while queue.len() > max_samples {
                    queue.pop_front();
                }
            }
        });
        Ok(Self {
            device: String::new(),
            rate: rate.max(1),
            channels: channels.max(1),
            queue,
            error: Arc::new(Mutex::new(None)),
            resampler: Mutex::new(None),
            child: Mutex::new(Some(child)),
        })
    }

    /// Build a capture source from source settings: `device`, `sample_rate`
    /// (default 48000), `channels` (default 2), `ffmpeg` (executable path).
    pub fn from_settings(settings: &Data) -> Self {
        let device = settings
            .get_string("device")
            .filter(|s| !s.is_empty())
            .unwrap_or(crate::devices::default_capture_device())
            .to_string();
        let rate = settings
            .get_int("sample_rate")
            .filter(|r| (8_000..=192_000).contains(r))
            .unwrap_or(48_000) as u32;
        let channels = settings
            .get_int("channels")
            .filter(|c| (1..=2).contains(c))
            .unwrap_or(2) as u32;
        let ffmpeg = ffmpeg_bin(settings.get_string("ffmpeg"));
        let args = capture_args(&device, rate, channels);
        match Self::spawn(&ffmpeg, &args, rate, channels) {
            Ok(mut source) => {
                source.device = device;
                source
            }
            Err(err) => {
                obs_core::log_error!(
                    "obs-audio",
                    "cannot start capture `{ffmpeg} {}`: {err}",
                    args.join(" ")
                );
                Self {
                    device,
                    rate,
                    channels,
                    queue: Arc::new(Mutex::new(VecDeque::new())),
                    error: Arc::new(Mutex::new(Some(err.to_string()))),
                    resampler: Mutex::new(None),
                    child: Mutex::new(None),
                }
            }
        }
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// Number of samples (interleaved) waiting in the queue.
    pub fn queued(&self) -> usize {
        self.queue.lock().unwrap().len()
    }
}

impl Drop for AudioCaptureSource {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Copy a planar frame from `src_channels` to `dst_channels` without
/// resampling. Mono to stereo copies the channel; stereo to mono averages.
fn map_channels(frame: &AudioFrame, dst_channels: u32) -> AudioFrame {
    let info = AudioInfo {
        sample_rate: frame.info.sample_rate,
        channels: dst_channels,
        format: SampleFormat::F32,
    };
    let frames = frame.frames;
    let mut out = AudioFrame::silence(info, frames);
    match (frame.info.channels, dst_channels) {
        (1, 2) => {
            let mono = frame.channel(0).unwrap_or(&[]);
            for c in 0..2 {
                out.channel_mut(c).unwrap().copy_from_slice(&mono[..frames.min(mono.len())]);
            }
        }
        (2, 1) => {
            let l = frame.channel(0).unwrap_or(&[]);
            let r = frame.channel(1).unwrap_or(&[]);
            let dst = out.channel_mut(0).unwrap();
            for i in 0..frames.min(l.len()).min(r.len()) {
                dst[i] = (l[i] + r[i]) * 0.5;
            }
        }
        (a, b) => {
            for c in 0..(a.min(b) as usize) {
                let src = frame.channel(c).unwrap_or(&[]);
                let dst = out.channel_mut(c).unwrap();
                dst.copy_from_slice(&src[..frames.min(src.len())]);
            }
        }
    }
    out
}

/// Force a frame to `target` frames and `info`, padding with silence or
/// cutting samples at the end.
fn fit_frame(frame: &AudioFrame, info: &AudioInfo, target: usize) -> AudioFrame {
    if frame.frames == target && frame.info == *info {
        return frame.clone();
    }
    let mut out = AudioFrame::silence(*info, target);
    let channels = info.channels.min(frame.info.channels) as usize;
    for c in 0..channels {
        let src = frame.channel(c).unwrap_or(&[]);
        let n = target.min(src.len());
        let dst = out.channel_mut(c).unwrap();
        dst[..n].copy_from_slice(&src[..n]);
    }
    out
}

impl Source for AudioCaptureSource {
    fn id(&self) -> &'static str {
        "audio_capture"
    }

    fn caps(&self) -> SourceCaps {
        SourceCaps::AUDIO
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("device", "Device", crate::devices::default_capture_device());
        props
            .add_int("sample_rate", "Sample rate (Hz)", 48_000)
            .set_range(8_000.0, 192_000.0);
        props
            .add_int("channels", "Channels (1 or 2)", 2)
            .set_range(1.0, 2.0);
        props
    }

    fn audio_render(&self, info: &AudioInfo, frames: usize) -> Option<AudioFrame> {
        if info.channels == 0 || info.sample_rate == 0 || frames == 0 {
            return None;
        }
        let channels = self.channels as usize;
        // How many device samples cover `frames` output samples.
        let in_frames = if self.rate == info.sample_rate {
            frames
        } else {
            ((frames as u64 * self.rate as u64 + info.sample_rate as u64 - 1) / info.sample_rate as u64)
                .max(1) as usize
        };
        let need = in_frames * channels;
        let mut interleaved = vec![0.0f32; need];
        {
            let mut queue = self.queue.lock().unwrap();
            let n = need.min(queue.len());
            for slot in interleaved.iter_mut().take(n) {
                *slot = queue.pop_front().unwrap_or(0.0);
            }
        }
        let cap_info = AudioInfo::new(self.rate, self.channels);
        let cap = AudioFrame::from_interleaved(cap_info, in_frames, &interleaved)?;
        let mapped = if info.channels == self.channels {
            cap
        } else {
            map_channels(&cap, info.channels)
        };
        let resampled = if self.rate == info.sample_rate {
            mapped
        } else {
            let mut guard = self.resampler.lock().unwrap();
            let resampler = guard.get_or_insert_with(|| {
                Resampler::new(self.rate, info.sample_rate, info.channels)
            });
            resampler.process(&mapped)
        };
        Some(fit_frame(&resampled, info, frames))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_args_for_alsa_and_lavfi() {
        let lavfi = capture_args("lavfi:sine=frequency=440", 48_000, 2);
        let joined = lavfi.join(" ");
        assert!(joined.contains("-f lavfi -i sine=frequency=440"));
        assert!(joined.contains("-f f32le -ar 48000 -ac 2 pipe:1"));
        let alsa = capture_input_args("hw:0,0");
        assert_eq!(alsa[1], "alsa");
        assert_eq!(alsa[3], "hw:0,0");
    }

    #[test]
    fn maps_channels_and_fits_frames() {
        let stereo = AudioFrame::from_interleaved(AudioInfo::new(48_000, 2), 4, &[1.0, 0.5, -1.0, -0.5, 0.25, 0.75, 0.0, 1.0]).unwrap();
        let mono = map_channels(&stereo, 1);
        assert_eq!(mono.channel(0).unwrap(), &[0.75, -0.75, 0.5, 0.5]);
        let back = map_channels(&mono, 2);
        assert_eq!(back.channel(0).unwrap(), &[0.75, -0.75, 0.5, 0.5]);
        assert_eq!(back.channel(1).unwrap(), &[0.75, -0.75, 0.5, 0.5]);

        let info = AudioInfo::new(48_000, 2);
        let longer = fit_frame(&stereo, &info, 6);
        assert_eq!(longer.frames, 6);
        assert_eq!(longer.channel(0).unwrap(), &[1.0, -1.0, 0.25, 0.0, 0.0, 0.0]);
        let shorter = fit_frame(&stereo, &info, 2);
        assert_eq!(shorter.channel(1).unwrap(), &[0.5, -0.5]);
    }
}
