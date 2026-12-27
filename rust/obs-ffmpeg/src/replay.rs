//! `FfmpegReplayOutput`: replay buffer output. It records rolling MP4
//! segments into a temporary directory with FFmpeg's `segment` muxer
//! (`-segment_time 1 -segment_wrap N`) so only the last N seconds stay on
//! disk. `save_replay(path)` joins the segments that exist into one MP4
//! file with the FFmpeg `concat` demuxer (`-c copy`, no re-encode) and then
//! continues recording.
//!
//! Settings:
//! - `replay_ms` (int, default 10000): how much time the buffer keeps.
//! - `replay_dir` (text, default: a folder under the system temp folder):
//!   where the segments live.
//!
//! The replay buffer runs as its own output next to the recording or
//! stream, so it encodes the frames a second time. On low-end PCs keep the
//! main output and the replay buffer short or save from the main file.

use crate::recorder::{FfmpegRecorder, FfmpegSettings};
use obs_core::log_info;
use obs_core::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DEFAULT_REPLAY_MS: u64 = 10_000;

pub struct FfmpegReplayOutput {
    raw: Data,
    dir: PathBuf,
    replay_ms: u64,
    settings: FfmpegSettings,
    inner: Option<FfmpegRecorder>,
    video: Option<VideoInfo>,
    audio: AudioInfo,
}

impl FfmpegReplayOutput {
    pub fn new() -> Self {
        Self {
            raw: Data::new(),
            dir: PathBuf::new(),
            replay_ms: DEFAULT_REPLAY_MS,
            settings: FfmpegSettings::default(),
            inner: None,
            video: None,
            audio: AudioInfo::default(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Segment count that keeps about `replay_ms` of video: one extra 1 s
    /// segment covers the segment that is still being written.
    fn segment_wrap(&self) -> u32 {
        ((self.replay_ms + 999) / 1000 + 1).max(2) as u32
    }

    fn prepared(&self) -> Data {
        let mut data = self.raw.clone();
        data.set("path", self.dir.to_string_lossy().into_owned());
        data.set("stream", false);
        data.set("segment_dir", self.dir.to_string_lossy().into_owned());
        data.set("segment_secs", 1i64);
        data.set("segment_wrap", self.segment_wrap() as i64);
        data
    }

    fn open(&self) -> Result<FfmpegRecorder> {
        let video = self
            .video
            .ok_or_else(|| ObsError::Encoding("ffmpeg_replay is not started".to_string()))?;
        let mut inner = FfmpegRecorder::new();
        inner.update(&self.prepared());
        inner.start(&video, &self.audio, "ffmpeg_rawvideo")?;
        Ok(inner)
    }

    /// Segment files, oldest first (by modification time).
    fn segments(&self) -> Vec<PathBuf> {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("seg_") && name.ends_with(".mp4") {
                let time = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                files.push((time, path));
            }
        }
        files.sort();
        files.into_iter().map(|(_, path)| path).collect()
    }

    fn clear_segments(&self) {
        for path in self.segments() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Default for FfmpegReplayOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl Output for FfmpegReplayOutput {
    fn id(&self) -> &'static str {
        "ffmpeg_replay"
    }

    fn update(&mut self, settings: &Data) {
        self.raw = settings.clone();
        self.replay_ms = settings
            .get_int("replay_ms")
            .filter(|v| *v > 0)
            .unwrap_or(DEFAULT_REPLAY_MS as i64) as u64;
        let dir = match settings.get_string("replay_dir") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => std::env::temp_dir().join(format!("obs-replay-{}", std::process::id())),
        };
        self.dir = dir;
        self.settings = FfmpegSettings::from_data(settings);
    }

    fn start(&mut self, video: &VideoInfo, audio: &AudioInfo, _encoder: &str) -> Result<()> {
        std::fs::create_dir_all(&self.dir).map_err(ObsError::Io)?;
        self.clear_segments();
        self.video = Some(*video);
        self.audio = *audio;
        self.inner = Some(self.open()?);
        Ok(())
    }

    fn on_packet(&mut self, packet: &Packet) -> Result<()> {
        match self.inner.as_mut() {
            Some(inner) => inner.on_packet(packet),
            None => Err(ObsError::Encoding(
                "ffmpeg_replay is not started".to_string(),
            )),
        }
    }

    fn on_audio(&mut self, frame: &AudioFrame) -> Result<()> {
        match self.inner.as_mut() {
            Some(inner) => inner.on_audio(frame),
            None => Ok(()),
        }
    }

    fn save_replay(&mut self, path: &str) -> Result<bool> {
        if self.inner.is_none() {
            return Ok(false);
        }
        // Close the current segment so FFmpeg writes its MP4 index.
        if let Some(mut inner) = self.inner.take() {
            inner.stop();
        }
        let segments = self.segments();
        if segments.is_empty() {
            self.inner = Some(self.open()?);
            return Ok(false);
        }
        let list_path = self.dir.join("concat.txt");
        let mut list = String::new();
        for segment in &segments {
            let absolute = std::fs::canonicalize(segment).unwrap_or_else(|_| segment.clone());
            let text = absolute.to_string_lossy().replace('\'', "'\\''");
            list.push_str(&format!("file '{text}'\n"));
        }
        std::fs::write(&list_path, list).map_err(ObsError::Io)?;
        let executable = self.settings.executable().to_string();
        let status = Command::new(&executable)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "concat",
                "-safe",
                "0",
                "-i",
            ])
            .arg(&list_path)
            .args(["-c", "copy"])
            .arg(path)
            .status();
        let _ = std::fs::remove_file(&list_path);
        // Continue recording for the next replay.
        self.inner = Some(self.open()?);
        match status {
            Ok(status) if status.success() => {
                log_info!(
                    "obs-ffmpeg",
                    "saved replay with {} segment(s) to {path}",
                    segments.len()
                );
                Ok(true)
            }
            Ok(status) => Err(ObsError::Encoding(format!(
                "ffmpeg replay concat exited with {status}"
            ))),
            Err(err) => Err(ObsError::Encoding(format!(
                "cannot start `{executable}` for replay concat: {err}"
            ))),
        }
    }

    fn stop(&mut self) {
        if let Some(mut inner) = self.inner.take() {
            inner.stop();
        }
        self.clear_segments();
        let _ = std::fs::remove_dir(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_reads_replay_settings() {
        let mut out = FfmpegReplayOutput::new();
        out.update(&obs_core::data! {
            "replay_ms" => 3000i64,
            "replay_dir" => "/tmp/obs-replay-test",
        });
        assert_eq!(out.replay_ms, 3000);
        assert_eq!(out.dir, PathBuf::from("/tmp/obs-replay-test"));
        // 3 s of replay: one 1 s segment being written plus the kept ones.
        assert_eq!(out.segment_wrap(), 4);
        let prepared = out.prepared();
        assert_eq!(prepared.get_string("segment_dir"), Some("/tmp/obs-replay-test"));
        assert_eq!(prepared.get_int("segment_wrap"), Some(4));
        assert_eq!(prepared.get_int("segment_secs"), Some(1));
        assert_eq!(prepared.get_bool("stream"), Some(false));
    }
}
