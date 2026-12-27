//! `FfmpegStreamOutput`: a streaming output on top of the FFmpeg recorder
//! that reconnects after a broken connection and can delay the stream.
//!
//! Settings are the `FfmpegSettings` keys plus:
//! - `reconnect` (bool, default true): reconnect when FFmpeg loses the
//!   connection.
//! - `reconnect_delay_ms` (int, default 2000): wait before a new attempt.
//! - `max_reconnects` (int, default 3): reconnect attempts before the output
//!   fails with an error.
//! - `delay_ms` (int, default 0, highest 60000): send video and audio later
//!   by this time (OBS "delay output"). Delayed frames wait in memory, so
//!   keep the delay and the picture size small on low-end PCs.
//!
//! When the connection breaks, the output stops the FFmpeg process, waits
//! `reconnect_delay_ms` (frames are dropped while it waits), starts a new
//! FFmpeg process for the same URL, and sends the newest video frame and
//! audio block to it, so the stream continues.

use crate::recorder::{FfmpegRecorder, FfmpegSettings};
use obs_core::{log_error, log_info};
use obs_core::prelude::*;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const DEFAULT_RECONNECT_DELAY_MS: u64 = 2000;
pub const DEFAULT_MAX_RECONNECTS: u32 = 3;
pub const MAX_DELAY_MS: u64 = 60_000;

enum Item {
    Video(Packet),
    Audio(AudioFrame),
}

struct Delayed {
    due_ns: u64,
    item: Item,
}

pub struct FfmpegStreamOutput {
    raw: Data,
    settings: FfmpegSettings,
    reconnect: bool,
    reconnect_delay_ms: u64,
    max_reconnects: u32,
    delay_ns: u64,
    inner: Option<FfmpegRecorder>,
    video: Option<VideoInfo>,
    audio: AudioInfo,
    now_ns: u64,
    queue: VecDeque<Delayed>,
    last_video: Option<Packet>,
    last_audio: Option<AudioFrame>,
    reconnects: u32,
    retry_at: Option<Instant>,
}

impl FfmpegStreamOutput {
    pub fn new() -> Self {
        Self {
            raw: Data::new(),
            settings: FfmpegSettings::default(),
            reconnect: true,
            reconnect_delay_ms: DEFAULT_RECONNECT_DELAY_MS,
            max_reconnects: DEFAULT_MAX_RECONNECTS,
            delay_ns: 0,
            inner: None,
            video: None,
            audio: AudioInfo::default(),
            now_ns: 0,
            queue: VecDeque::new(),
            last_video: None,
            last_audio: None,
            reconnects: 0,
            retry_at: None,
        }
    }

    /// How many reconnects this output tried so far.
    pub fn reconnects(&self) -> u32 {
        self.reconnects
    }

    fn open(&mut self) -> Result<FfmpegRecorder> {
        let video = self
            .video
            .ok_or_else(|| ObsError::Encoding("ffmpeg_stream is not started".to_string()))?;
        let mut inner = FfmpegRecorder::new();
        inner.update(&self.raw);
        inner.start(&video, &self.audio, "ffmpeg_rawvideo")?;
        Ok(inner)
    }

    /// Flush delayed frames that are due at `now_ns`.
    fn flush_due(&mut self, now_ns: u64) -> Result<()> {
        while let Some(front) = self.queue.front() {
            if front.due_ns > now_ns {
                break;
            }
            let item = self.queue.pop_front().unwrap().item;
            self.deliver(item)?;
        }
        self.try_reconnect()
    }

    fn try_reconnect(&mut self) -> Result<()> {
        let Some(at) = self.retry_at else {
            return Ok(());
        };
        if Instant::now() < at {
            return Ok(());
        }
        if self.reconnects >= self.max_reconnects {
            return Err(ObsError::Encoding(format!(
                "stream stopped: gave up after {} reconnect attempt(s)",
                self.reconnects
            )));
        }
        self.reconnects += 1;
        log_info!(
            "obs-ffmpeg",
            "reconnecting to {} (attempt {}/{})",
            self.settings.path,
            self.reconnects,
            self.max_reconnects
        );
        match self.open() {
            Ok(inner) => {
                self.inner = Some(inner);
                self.retry_at = None;
                self.queue.clear();
                log_info!("obs-ffmpeg", "reconnected to {}", self.settings.path);
                if let Some(packet) = self.last_video.clone() {
                    self.deliver(Item::Video(packet))?;
                }
                if let Some(audio) = self.last_audio.clone() {
                    self.deliver(Item::Audio(audio))?;
                }
                Ok(())
            }
            Err(err) => {
                log_error!("obs-ffmpeg", "reconnect failed: {err}");
                self.inner = None;
                if self.reconnects >= self.max_reconnects {
                    return Err(err);
                }
                self.retry_at = Some(Instant::now() + Duration::from_millis(self.reconnect_delay_ms));
                Ok(())
            }
        }
    }

    fn deliver(&mut self, item: Item) -> Result<()> {
        let result = match (&mut self.inner, &item) {
            (Some(inner), Item::Video(packet)) => inner.on_packet(packet),
            (Some(inner), Item::Audio(audio)) => inner.on_audio(audio),
            // Waiting for the reconnect time: drop frames.
            (None, _) => Ok(()),
        };
        if let Err(err) = result {
            return self.handle_failure(err);
        }
        Ok(())
    }

    fn handle_failure(&mut self, err: ObsError) -> Result<()> {
        if let Some(mut inner) = self.inner.take() {
            inner.stop();
        }
        if !self.reconnect {
            return Err(err);
        }
        if self.reconnects >= self.max_reconnects {
            return Err(ObsError::Encoding(format!(
                "stream stopped after {} reconnect attempt(s): {err}",
                self.reconnects
            )));
        }
        if self.retry_at.is_none() {
            log_error!(
                "obs-ffmpeg",
                "stream connection lost: {err}; reconnect in {} ms",
                self.reconnect_delay_ms
            );
            self.retry_at =
                Some(Instant::now() + Duration::from_millis(self.reconnect_delay_ms));
            self.queue.clear();
        }
        Ok(())
    }
}

impl Default for FfmpegStreamOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl Output for FfmpegStreamOutput {
    fn id(&self) -> &'static str {
        "ffmpeg_stream"
    }

    fn update(&mut self, settings: &Data) {
        self.raw = settings.clone();
        self.settings = FfmpegSettings::from_data(settings);
        self.reconnect = settings.get_bool("reconnect").unwrap_or(true);
        self.reconnect_delay_ms = settings
            .get_int("reconnect_delay_ms")
            .filter(|v| *v >= 0)
            .unwrap_or(DEFAULT_RECONNECT_DELAY_MS as i64) as u64;
        self.max_reconnects = settings
            .get_int("max_reconnects")
            .filter(|v| *v >= 0)
            .unwrap_or(DEFAULT_MAX_RECONNECTS as i64) as u32;
        self.delay_ns = settings
            .get_int("delay_ms")
            .filter(|v| *v >= 0)
            .unwrap_or(0)
            .min(MAX_DELAY_MS as i64) as u64
            * 1_000_000;
    }

    fn start(&mut self, video: &VideoInfo, audio: &AudioInfo, _encoder: &str) -> Result<()> {
        if self.settings.path.is_empty() {
            return Err(ObsError::InvalidSettings(
                "ffmpeg_stream needs a \"path\" setting".to_string(),
            ));
        }
        self.video = Some(*video);
        self.audio = *audio;
        self.now_ns = 0;
        self.queue.clear();
        self.last_video = None;
        self.last_audio = None;
        self.reconnects = 0;
        self.retry_at = None;
        self.inner = Some(self.open()?);
        Ok(())
    }

    fn on_packet(&mut self, packet: &Packet) -> Result<()> {
        self.now_ns = packet.timestamp_ns;
        self.flush_due(packet.timestamp_ns)?;
        self.last_video = Some(packet.clone());
        if self.delay_ns > 0 {
            self.queue.push_back(Delayed {
                due_ns: packet.timestamp_ns + self.delay_ns,
                item: Item::Video(packet.clone()),
            });
            return self.try_reconnect();
        }
        self.deliver(Item::Video(packet.clone()))
    }

    fn on_audio(&mut self, frame: &AudioFrame) -> Result<()> {
        self.last_audio = Some(frame.clone());
        if self.delay_ns > 0 {
            self.queue.push_back(Delayed {
                due_ns: self.now_ns + self.delay_ns,
                item: Item::Audio(frame.clone()),
            });
            return Ok(());
        }
        self.deliver(Item::Audio(frame.clone()))
    }

    fn stop(&mut self) {
        if let Some(mut inner) = self.inner.take() {
            inner.stop();
        }
        self.queue.clear();
        self.retry_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;
    use obs_media::Fps;

    #[test]
    fn update_reads_reconnect_and_delay_settings() {
        let mut out = FfmpegStreamOutput::new();
        assert!(out.reconnect);
        assert_eq!(out.reconnect_delay_ms, 2000);
        assert_eq!(out.max_reconnects, 3);
        assert_eq!(out.delay_ns, 0);

        out.update(&data! {
            "path" => "rtmp://localhost/live/key",
            "stream" => true,
            "reconnect" => false,
            "reconnect_delay_ms" => 250i64,
            "max_reconnects" => 5i64,
            "delay_ms" => 500i64,
        });
        assert!(!out.reconnect);
        assert_eq!(out.reconnect_delay_ms, 250);
        assert_eq!(out.max_reconnects, 5);
        assert_eq!(out.delay_ns, 500_000_000);
        assert!(out.settings.path.starts_with("rtmp://"));
    }

    #[test]
    fn delay_holds_frames_until_their_time() {
        let video = VideoInfo::new(2, 2, Fps::new_unchecked(1, 1));
        let mut out = FfmpegStreamOutput::new();
        out.update(&data! {
            "path" => "/tmp/never-used.mp4",
            "delay_ms" => 2000i64,
        });
        // Set the video info without starting FFmpeg: frames go into the
        // delay queue only.
        out.video = Some(video);
        out.audio = AudioInfo::default();
        let frame = vec![0u8; ColorFormat::Rgba.frame_size(2, 2)];
        let packet = |timestamp_ns: u64| Packet {
            data: frame.clone(),
            timestamp_ns,
            keyframe: true,
        };
        out.on_packet(&packet(0)).unwrap();
        out.on_packet(&packet(1_000_000_000)).unwrap();
        assert_eq!(out.queue.len(), 2);
        // At 2.0 s the first frame is due and goes to the (missing)
        // recorder: it is dropped, not kept.
        out.on_packet(&packet(2_000_000_000)).unwrap();
        assert_eq!(out.queue.len(), 2);
        assert_eq!(out.queue.front().unwrap().due_ns, 3_000_000_000);
    }
}
