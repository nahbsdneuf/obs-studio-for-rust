//! Media file source (`media_source`): plays a video file in a loop.
//!
//! Two helper `ffmpeg` processes read the same file in real time (`-re`):
//! - video: raw RGBA frames on stdout, scaled and letterboxed to the source
//!   size. The reader keeps only the newest frame.
//! - audio: raw f32le 48 kHz stereo on stdout. The reader fills a small queue
//!   and `audio_render` takes one video frame worth of samples per tick.
//!
//! Settings: `file` (path), `width` and `height` (default 640x360), `fps`
//! (playback rate hint), `loop` (default true), `audio` (default true),
//! `ffmpeg` (optional executable path).

use crate::pipe::{capture_head_args, RawVideoPipe};
use obs_core::data::Data;
use obs_core::prelude::*;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::ffmpeg_bin;

/// Settings of one media source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSpec {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub loop_: bool,
    pub audio: bool,
}

impl Default for MediaSpec {
    fn default() -> Self {
        Self {
            file: String::new(),
            width: 640,
            height: 360,
            fps: 30,
            loop_: true,
            audio: true,
        }
    }
}

impl MediaSpec {
    pub fn from_settings(settings: &Data) -> Self {
        let d = Self::default();
        Self {
            file: settings.get_string("file").unwrap_or("").to_string(),
            width: settings
                .get_int("width")
                .filter(|v| (2..=7680).contains(v))
                .unwrap_or(d.width as i64) as u32,
            height: settings
                .get_int("height")
                .filter(|v| (2..=4320).contains(v))
                .unwrap_or(d.height as i64) as u32,
            fps: settings
                .get_int("fps")
                .filter(|v| (1..=240).contains(v))
                .unwrap_or(d.fps as i64) as u32,
            loop_: settings.get_bool("loop").unwrap_or(d.loop_),
            audio: settings.get_bool("audio").unwrap_or(d.audio),
        }
    }
}

/// FFmpeg arguments for the video stream of a media file.
pub fn media_video_args(spec: &MediaSpec) -> Vec<String> {
    let mut args = capture_head_args();
    args.push("-re".into());
    if spec.loop_ {
        args.extend(["-stream_loop".into(), "-1".into()]);
    }
    let w = spec.width;
    let h = spec.height;
    args.extend([
        "-i".into(),
        spec.file.clone(),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        // Fit inside the frame and pad with black bars: no stretching.
        "-vf".into(),
        format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
        ),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-s".into(),
        format!("{w}x{h}"),
        "pipe:1".into(),
    ]);
    args
}

/// FFmpeg arguments for the audio stream of a media file.
pub fn media_audio_args(spec: &MediaSpec) -> Vec<String> {
    let mut args = capture_head_args();
    args.push("-re".into());
    if spec.loop_ {
        args.extend(["-stream_loop".into(), "-1".into()]);
    }
    args.extend([
        "-i".into(),
        spec.file.clone(),
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
        "pipe:1".into(),
    ]);
    args
}

/// Audio reader for the media file: 48 kHz stereo f32 samples in a queue.
struct MediaAudio {
    queue: Arc<Mutex<VecDeque<f32>>>,
    child: Mutex<Option<Child>>,
    resampler: Mutex<Option<Resampler>>,
}

impl MediaAudio {
    fn spawn(program: &str, args: &[String]) -> std::io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no media audio stdout"))?;
        let queue: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::new()));
        let queue_reader = queue.clone();
        // Keep at most 2 seconds of audio; drop the oldest samples when the
        // consumer falls behind so latency stays bounded.
        let max_samples = 48_000usize * 2 * 2;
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
            queue,
            child: Mutex::new(Some(child)),
            resampler: Mutex::new(None),
        })
    }
}

impl Drop for MediaAudio {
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
                out.channel_mut(c)
                    .unwrap()
                    .copy_from_slice(&mono[..frames.min(mono.len())]);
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

/// Looping media file source. Implements `Source` (id `media_source`).
pub struct MediaSource {
    spec: MediaSpec,
    video: Option<RawVideoPipe>,
    audio: Option<MediaAudio>,
    error: Mutex<Option<String>>,
}

impl MediaSource {
    pub fn from_settings(settings: &Data) -> Self {
        let spec = MediaSpec::from_settings(settings);
        let ffmpeg = ffmpeg_bin(settings.get_string("ffmpeg"));
        let mut source = Self {
            spec,
            video: None,
            audio: None,
            error: Mutex::new(None),
        };
        if source.spec.file.is_empty() {
            let msg = "media_source needs a \"file\" setting".to_string();
            obs_core::log_error!("obs-capture", "{msg}");
            *source.error.lock().unwrap() = Some(msg);
            return source;
        }
        let vargs = media_video_args(&source.spec);
        match RawVideoPipe::spawn(&ffmpeg, &vargs, source.spec.width, source.spec.height) {
            Ok(pipe) => source.video = Some(pipe),
            Err(err) => {
                let msg = format!(
                    "cannot start media playback `{ffmpeg} {}`: {err}",
                    vargs.join(" ")
                );
                obs_core::log_error!("obs-capture", "{msg}");
                *source.error.lock().unwrap() = Some(msg);
                return source;
            }
        }
        if source.spec.audio {
            let aargs = media_audio_args(&source.spec);
            match MediaAudio::spawn(&ffmpeg, &aargs) {
                Ok(audio) => source.audio = Some(audio),
                Err(err) => {
                    let msg = format!("cannot start media audio `{ffmpeg} {}`: {err}", aargs.join(" "));
                    obs_core::log_error!("obs-capture", "{msg}");
                    *source.error.lock().unwrap() = Some(msg);
                }
            }
        }
        source
    }

    pub fn spec(&self) -> &MediaSpec {
        &self.spec
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// Video frames decoded so far.
    pub fn frames(&self) -> u64 {
        self.video.as_ref().map(RawVideoPipe::frames).unwrap_or(0)
    }

    /// Audio samples (interleaved) waiting in the queue.
    pub fn queued_audio(&self) -> usize {
        self.audio
            .as_ref()
            .map(|a| a.queue.lock().unwrap().len())
            .unwrap_or(0)
    }
}

impl Source for MediaSource {
    fn id(&self) -> &'static str {
        "media_source"
    }

    fn caps(&self) -> SourceCaps {
        if self.spec.audio {
            SourceCaps::VIDEO_AND_AUDIO
        } else {
            SourceCaps::VIDEO
        }
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("file", "Media file", "");
        props
            .add_int("width", "Width", 640)
            .set_range(2.0, 7680.0);
        props
            .add_int("height", "Height", 360)
            .set_range(2.0, 4320.0);
        props.add_bool("loop", "Loop", true);
        props.add_bool("audio", "Play audio", true);
        props
    }

    fn fills_canvas(&self) -> bool {
        true
    }

    fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
        let drawn = self
            .video
            .as_ref()
            .map(|video| video.draw(canvas))
            .unwrap_or(false);
        if !drawn {
            canvas.clear([0, 0, 0, 255]);
        }
    }

    fn audio_render(&self, info: &AudioInfo, frames: usize) -> Option<AudioFrame> {
        if info.channels == 0 || info.sample_rate == 0 || frames == 0 {
            return None;
        }
        let Some(audio) = self.audio.as_ref() else {
            return None;
        };
        let in_frames = if info.sample_rate == 48_000 {
            frames
        } else {
            ((frames as u64 * 48_000 + info.sample_rate as u64 - 1) / info.sample_rate as u64)
                .max(1) as usize
        };
        let need = in_frames * 2;
        let mut interleaved = vec![0.0f32; need];
        {
            let mut queue = audio.queue.lock().unwrap();
            let n = need.min(queue.len());
            for slot in interleaved.iter_mut().take(n) {
                *slot = queue.pop_front().unwrap_or(0.0);
            }
        }
        let cap = AudioFrame::from_interleaved(AudioInfo::new(48_000, 2), in_frames, &interleaved)?;
        let mapped = if info.channels == 2 {
            cap
        } else {
            map_channels(&cap, info.channels)
        };
        let resampled = if info.sample_rate == 48_000 {
            mapped
        } else {
            let mut guard = audio.resampler.lock().unwrap();
            let resampler = guard
                .get_or_insert_with(|| Resampler::new(48_000, info.sample_rate, info.channels));
            resampler.process(&mapped)
        };
        Some(fit_frame(&resampled, info, frames))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_args_loop_in_real_time_and_letterbox() {
        let spec = MediaSpec {
            file: "clip.mp4".into(),
            width: 320,
            height: 180,
            ..MediaSpec::default()
        };
        let video = media_video_args(&spec).join(" ");
        assert!(video.contains("-re -stream_loop -1 -i clip.mp4 -an"));
        assert!(video.contains(
            "-vf scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2"
        ));
        assert!(video.ends_with("-f rawvideo -pix_fmt rgba -s 320x180 pipe:1"));
        let audio = media_audio_args(&spec).join(" ");
        assert!(audio.contains("-re -stream_loop -1 -i clip.mp4 -vn"));
        assert!(audio.ends_with("-f f32le -ar 48000 -ac 2 pipe:1"));

        let once = MediaSpec {
            loop_: false,
            ..spec
        };
        assert!(!media_video_args(&once).join(" ").contains("-stream_loop"));
    }

    #[test]
    fn settings_and_missing_file() {
        let spec = MediaSpec::from_settings(&Data::new());
        assert_eq!((spec.width, spec.height), (640, 360));
        assert!(spec.loop_ && spec.audio);
        let src = MediaSource::from_settings(&Data::new());
        assert!(src.error().unwrap().contains("file"));
        assert!(src.video_render_test());
        // No file: the source fills the canvas with opaque black.
        let mut canvas = Canvas::new(2, 2);
        src.video_render(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 255]);
    }

    impl MediaSource {
        fn video_render_test(&self) -> bool {
            self.video.is_none() && self.audio.is_none()
        }
    }
}
