//! `FfmpegRecorder`: an output that pipes raw RGBA video and 32-bit float
//! audio into one `ffmpeg` process which encodes and muxes the result to a
//! file or a streaming URL.

use obs_core::prelude::*;
use obs_core::{log_error, log_info};
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub const DEFAULT_CODEC: &str = "libx264";
pub const DEFAULT_PRESET: &str = "veryfast";
pub const DEFAULT_CRF: u32 = 20;
pub const DEFAULT_AUDIO_CODEC: &str = "aac";
pub const DEFAULT_AUDIO_BITRATE: &str = "160k";

/// File descriptor number of the audio pipe in the `ffmpeg` child process.
pub const AUDIO_FD: i32 = 3;

/// Bytes per write call to the FFmpeg pipes.
const WRITE_CHUNK: usize = 8192;

/// Settings of the FFmpeg recording/streaming output. All keys are optional
/// except `path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegSettings {
    /// Output file path or streaming URL. The container follows the
    /// extension (.mp4, .mkv, .mov, .flv, ...) or the URL scheme.
    pub path: String,
    /// FFmpeg executable. Empty means: use `OBS_FFMPEG`, else `ffmpeg`.
    pub ffmpeg_bin: String,
    /// Video encoder name as listed by `ffmpeg -encoders`, for example
    /// `libx264`, `libx265`, `libvpx-vp9`, `mpeg4`.
    pub codec: String,
    /// Speed/size preset for x264/x265.
    pub preset: Option<String>,
    /// Quality (constant rate factor) for x264/x265. Ignored when `bitrate`
    /// is set.
    pub crf: Option<u32>,
    /// Target bitrate such as `"6M"`. Takes priority over `crf`.
    pub bitrate: Option<String>,
    /// Pixel format passed to FFmpeg. `yuv420p` plays in every player.
    pub pixel_format: Option<String>,
    /// Streaming mode: `path` is a URL (for example `rtmp://host/app/key`).
    /// The muxer is chosen by the URL scheme (FLV for RTMP/HTTP).
    pub stream: bool,
    /// Include the audio track.
    pub audio: bool,
    /// Audio encoder name, for example `aac`, `libopus`, `libmp3lame`.
    pub audio_codec: String,
    /// Target audio bitrate such as `"160k"`.
    pub audio_bitrate: String,
    /// Directory for rolling replay-buffer segments. `None` records one
    /// file at `path`. Used by the `ffmpeg_replay` output.
    pub segment_dir: Option<String>,
    /// Length of one replay segment in seconds (default 1).
    pub segment_secs: u64,
    /// Number of replay segments kept; older ones are overwritten. 0 = no
    /// wrap.
    pub segment_wrap: u32,
}

impl Default for FfmpegSettings {
    fn default() -> Self {
        Self {
            path: String::new(),
            ffmpeg_bin: String::new(),
            codec: DEFAULT_CODEC.to_string(),
            preset: Some(DEFAULT_PRESET.to_string()),
            crf: Some(DEFAULT_CRF),
            bitrate: None,
            pixel_format: Some("yuv420p".to_string()),
            stream: false,
            audio: true,
            audio_codec: DEFAULT_AUDIO_CODEC.to_string(),
            audio_bitrate: DEFAULT_AUDIO_BITRATE.to_string(),
            segment_dir: None,
            segment_secs: 0,
            segment_wrap: 0,
        }
    }
}

impl FfmpegSettings {
    /// Read settings from a context `Data` block. Keys: `path`, `ffmpeg`,
    /// `codec`, `preset`, `crf`, `bitrate`, `pixel_format`, `stream`,
    /// `audio`, `audio_codec`, `audio_bitrate`.
    pub fn from_data(data: &Data) -> Self {
        let mut s = Self::default();
        if let Some(path) = data.get_string("path") {
            s.path = path.to_string();
        }
        if let Some(bin) = data.get_string("ffmpeg") {
            s.ffmpeg_bin = bin.to_string();
        } else if let Ok(env) = std::env::var("OBS_FFMPEG") {
            if !env.is_empty() {
                s.ffmpeg_bin = env;
            }
        }
        if let Some(codec) = data.get_string("codec") {
            s.codec = codec.to_string();
        }
        if let Some(preset) = data.get_string("preset") {
            s.preset = Some(preset.to_string());
        }
        if let Some(crf) = data.get_int("crf") {
            if crf >= 0 {
                s.crf = Some(crf as u32);
            }
        }
        if let Some(bitrate) = data.get_string("bitrate") {
            s.bitrate = Some(bitrate.to_string());
        }
        if let Some(pf) = data.get_string("pixel_format") {
            s.pixel_format = Some(pf.to_string());
        }
        if let Some(stream) = data.get_bool("stream") {
            s.stream = stream;
        }
        if let Some(audio) = data.get_bool("audio") {
            s.audio = audio;
        }
        if let Some(codec) = data.get_string("audio_codec") {
            s.audio_codec = codec.to_string();
        }
        if let Some(bitrate) = data.get_string("audio_bitrate") {
            s.audio_bitrate = bitrate.to_string();
        }
        if let Some(dir) = data.get_string("segment_dir") {
            s.segment_dir = Some(dir.to_string());
        }
        if let Some(secs) = data.get_int("segment_secs") {
            if secs > 0 {
                s.segment_secs = secs as u64;
            }
        }
        if let Some(wrap) = data.get_int("segment_wrap") {
            if wrap > 0 {
                s.segment_wrap = wrap as u32;
            }
        }
        s
    }

    /// Executable name for `Command`, resolving the fallback to a bundled
    /// copy next to this executable, else `ffmpeg` from `PATH`.
    pub fn executable(&self) -> String {
        if !self.ffmpeg_bin.is_empty() {
            self.ffmpeg_bin.clone()
        } else {
            obs_core::bundled_tool("ffmpeg").unwrap_or_else(|| "ffmpeg".to_string())
        }
    }

    /// True for codecs that take x264/x265 `-preset` and `-crf` options.
    fn uses_x26x_quality_options(&self) -> bool {
        let codec = self.codec.as_str();
        codec == "libx264" || codec == "libx265" || codec.starts_with("libx26")
    }

    /// True when `path` is a streaming URL, not a file.
    pub fn is_stream_url(&self) -> bool {
        has_url_scheme(&self.path)
    }

    /// FFmpeg command line arguments for one recording or stream.
    pub fn args(&self, video: &VideoInfo, audio: &AudioInfo) -> Vec<String> {
        let with_audio = self.audio && audio.channels > 0;

        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            // Video: raw RGBA frames on stdin (fd 0).
            // `-probesize 32 -analyzeduration 0` stop FFmpeg from reading
            // ahead for stream analysis. Without them FFmpeg buffers many
            // seconds of audio before it opens the second input, and the
            // pipes deadlock during real-time recording.
            "-probesize".into(),
            "32".into(),
            "-analyzeduration".into(),
            "0".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "-video_size".into(),
            format!("{}x{}", video.output_width, video.output_height),
            "-framerate".into(),
            format!("{}/{}", video.fps.num, video.fps.den),
            "-i".into(),
            "pipe:0".into(),
        ];
        if with_audio {
            // Audio: interleaved little-endian f32 on fd 3.
            args.extend([
                "-probesize".into(),
                "32".into(),
                "-analyzeduration".into(),
                "0".into(),
                "-f".into(),
                "f32le".into(),
                "-ar".into(),
                audio.sample_rate.to_string(),
                "-ac".into(),
                audio.channels.to_string(),
                "-i".into(),
                format!("pipe:{AUDIO_FD}"),
            ]);
        }
        args.extend(["-c:v".into(), self.codec.clone()]);

        if self.uses_x26x_quality_options() {
            if let Some(preset) = self.preset.as_ref().filter(|p| !p.is_empty()) {
                args.push("-preset".into());
                args.push(preset.clone());
            }
            if self.bitrate.is_none() {
                if let Some(crf) = self.crf {
                    args.push("-crf".into());
                    args.push(crf.to_string());
                }
            }
        }
        if let Some(bitrate) = self.bitrate.as_ref().filter(|b| !b.is_empty()) {
            args.push("-b:v".into());
            args.push(bitrate.clone());
        }
        if let Some(pf) = self.pixel_format.as_ref().filter(|p| !p.is_empty()) {
            args.push("-pix_fmt".into());
            args.push(pf.clone());
        }
        if with_audio {
            args.push("-c:a".into());
            args.push(self.audio_codec.clone());
            if !self.audio_bitrate.is_empty() {
                args.push("-b:a".into());
                args.push(self.audio_bitrate.clone());
            }
        } else {
            args.push("-an".into());
        }

        if let Some(dir) = self.segment_dir.as_ref().filter(|d| !d.is_empty()) {
            // Replay buffer: rolling MP4 segments; the oldest segment is
            // overwritten after `segment_wrap` files.
            let secs = if self.segment_secs == 0 { 1 } else { self.segment_secs };
            args.extend([
                "-f".into(),
                "segment".into(),
                "-segment_time".into(),
                secs.to_string(),
                "-reset_timestamps".into(),
                "1".into(),
                "-segment_format".into(),
                "mp4".into(),
                // One keyframe at every segment boundary so the muxer can
                // split there.
                "-force_key_frames".into(),
                format!("expr:gte(t,n_forced*{secs})"),
            ]);
            if self.segment_wrap > 0 {
                args.push("-segment_wrap".into());
                args.push(self.segment_wrap.to_string());
            }
            args.push(format!("{}/seg_%03d.mp4", dir.trim_end_matches('/')));
            return args;
        }
        if self.is_stream_url() {
            // Streaming targets need an explicit muxer.
            if let Some(muxer) = stream_muxer(&self.path) {
                args.push("-f".into());
                args.push(muxer.into());
            }
        } else if is_mp4_family(&self.path) {
            // Put the index at the front so players can start before the
            // file is fully downloaded.
            args.push("-movflags".into());
            args.push("+faststart".into());
        }
        args.push(self.path.clone());
        args
    }
}

fn has_url_scheme(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    ["rtmp://", "rtmps://", "rtmpt://", "http://", "https://", "srt://", "udp://", "rtp://"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn stream_muxer(url: &str) -> Option<&'static str> {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("rtmp://")
        || lower.starts_with("rtmps://")
        || lower.starts_with("rtmpt://")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
    {
        Some("flv")
    } else if lower.starts_with("srt://") || lower.starts_with("udp://") || lower.starts_with("rtp://") {
        Some("mpegts")
    } else {
        None
    }
}

/// True for containers that support MP4-style faststart.
fn is_mp4_family(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".mp4") || lower.ends_with(".mov") || lower.ends_with(".m4v")
}

/// Create an OS pipe `(reader, writer)` with both ends close-on-exec.
#[cfg(unix)]
fn make_pipe() -> std::io::Result<(std::fs::File, std::fs::File)> {
    use std::os::unix::io::FromRawFd;
    let mut fds = [0 as libc::c_int; 2];
    let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    unsafe {
        libc::fcntl(fds[0], libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(fds[1], libc::F_SETFD, libc::FD_CLOEXEC);
        Ok((std::fs::File::from_raw_fd(fds[0]), std::fs::File::from_raw_fd(fds[1])))
    }
}

/// Reader thread helper: take byte blocks from a channel and write them to
/// `writer`. On the first write error, the message is stored in `error_slot`
/// and the thread ends (closing the pipe).
fn spawn_writer<W: Write + Send + 'static>(
    mut writer: W,
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    error_slot: Arc<Mutex<Option<String>>>,
    label: &'static str,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        while let Ok(bytes) = rx.recv() {
            let mut failed = None;
            for chunk in bytes.chunks(WRITE_CHUNK) {
                if let Err(err) = writer.write_all(chunk) {
                    failed = Some(err);
                    break;
                }
            }
            if let Some(err) = failed {
                let mut slot = error_slot.lock().unwrap();
                if slot.is_none() {
                    *slot = Some(format!("write {label} to ffmpeg failed: {err}"));
                }
                break;
            }
        }
        // `writer` drops here and closes the pipe.
    })
}

/// Recording and streaming output backed by one `ffmpeg` process.
///
/// The app starts `ffmpeg` itself when the output starts and closes it when
/// the output stops. The user never starts `ffmpeg` separately.
///
/// FFmpeg reads its two pipe inputs (video on fd 0, audio on fd 3) on its
/// own schedule and can block on one while the other has data waiting. So
/// neither pipe is written from the caller thread: video and audio each go
/// through a small channel to their own writer thread. This keeps the tick
/// loop free and prevents deadlocks in real-time recording.
pub struct FfmpegRecorder {
    settings: FfmpegSettings,
    video_tx: Option<SyncSender<Vec<u8>>>,
    video_thread: Option<JoinHandle<()>>,
    audio_tx: Option<SyncSender<Vec<u8>>>,
    audio_thread: Option<JoinHandle<()>>,
    write_error: Arc<Mutex<Option<String>>>,
    child: Option<Child>,
    frame_bytes: usize,
    frames: u64,
    bytes: u64,
    audio_bytes: u64,
}

impl FfmpegRecorder {
    pub fn new() -> Self {
        Self {
            settings: FfmpegSettings::default(),
            video_tx: None,
            video_thread: None,
            audio_tx: None,
            audio_thread: None,
            write_error: Arc::new(Mutex::new(None)),
            child: None,
            frame_bytes: 0,
            frames: 0,
            bytes: 0,
            audio_bytes: 0,
        }
    }

    pub fn settings(&self) -> &FfmpegSettings {
        &self.settings
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn audio_bytes(&self) -> u64 {
        self.audio_bytes
    }

    fn send(
        sender: Option<&SyncSender<Vec<u8>>>,
        bytes: Vec<u8>,
        write_error: &Arc<Mutex<Option<String>>>,
    ) -> Result<()> {
        let Some(tx) = sender else {
            return Ok(());
        };
        tx.send(bytes).map_err(|_| {
            let reason = write_error
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "ffmpeg closed its input".to_string());
            ObsError::Encoding(reason)
        })
    }
}

impl Default for FfmpegRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Output for FfmpegRecorder {
    fn id(&self) -> &'static str {
        "ffmpeg_recording"
    }

    fn update(&mut self, settings: &Data) {
        self.settings = FfmpegSettings::from_data(settings);
    }

    fn start(&mut self, video: &VideoInfo, audio: &AudioInfo, _encoder: &str) -> Result<()> {
        if self.settings.path.is_empty() {
            return Err(ObsError::InvalidSettings(
                "ffmpeg_recording needs a \"path\" setting".to_string(),
            ));
        }
        let with_audio = self.settings.audio && audio.channels > 0;
        let executable = self.settings.executable().to_string();
        let args = self.settings.args(video, audio);
        log_info!("obs-ffmpeg", "starting {} {}", executable, args.join(" "));

        let mut command = Command::new(&executable);
        command
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());

        // Audio goes over a second pipe that becomes fd 3 in the child.
        let mut audio_reader: Option<std::fs::File> = None;
        let mut audio_writer: Option<std::fs::File> = None;
        if with_audio {
            #[cfg(unix)]
            {
                use std::os::unix::io::AsRawFd;
                use std::os::unix::process::CommandExt;
                let (reader, writer) = make_pipe().map_err(ObsError::Io)?;
                let read_fd = reader.as_raw_fd();
                unsafe {
                    command.pre_exec(move || {
                        // Move the audio read end to fd 3. dup2 clears
                        // close-on-exec on the new fd, but it does nothing
                        // when both numbers are equal, so clear the flag
                        // explicitly in that case.
                        if read_fd != AUDIO_FD && libc::dup2(read_fd, AUDIO_FD) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        if libc::fcntl(AUDIO_FD, libc::F_SETFD, 0) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        Ok(())
                    });
                }
                audio_reader = Some(reader);
                audio_writer = Some(writer);
            }
            #[cfg(not(unix))]
            {
                return Err(ObsError::Encoding(
                    "audio through ffmpeg_recording needs Unix for now; set the \"audio\" setting to false"
                        .to_string(),
                ));
            }
        }

        let mut child = command.spawn().map_err(|err| {
            ObsError::Encoding(format!(
                "cannot start `{executable}`: {err}. Install FFmpeg, or set OBS_FFMPEG or the \"ffmpeg\" setting"
            ))
        })?;
        // Close the parent's read end so ffmpeg gets EOF when we close the
        // write end. (The child got its own copy as fd 3.)
        drop(audio_reader);

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ObsError::Encoding("ffmpeg stdin pipe is not available".to_string()))?;

        self.write_error = Arc::new(Mutex::new(None));

        // Video writer thread (owns the child's stdin pipe).
        let (video_tx, video_rx) = sync_channel::<Vec<u8>>(4);
        self.video_thread = Some(spawn_writer(
            stdin,
            video_rx,
            self.write_error.clone(),
            "video",
        ));
        self.video_tx = Some(video_tx);

        // Audio writer thread (owns the audio pipe write end).
        self.audio_tx = None;
        self.audio_thread = None;
        if let Some(writer) = audio_writer {
            let (audio_tx, audio_rx) = sync_channel::<Vec<u8>>(64);
            self.audio_thread = Some(spawn_writer(
                writer,
                audio_rx,
                self.write_error.clone(),
                "audio",
            ));
            self.audio_tx = Some(audio_tx);
        }

        self.child = Some(child);
        self.frame_bytes = ColorFormat::Rgba.frame_size(video.output_width, video.output_height);
        self.frames = 0;
        self.bytes = 0;
        self.audio_bytes = 0;
        Ok(())
    }

    fn on_packet(&mut self, packet: &Packet) -> Result<()> {
        if packet.data.len() != self.frame_bytes {
            return Err(ObsError::Encoding(format!(
                "ffmpeg_recording expects RGBA frames of {} bytes (use the ffmpeg_rawvideo encoder), got {} bytes",
                self.frame_bytes,
                packet.data.len()
            )));
        }
        if self.video_tx.is_none() {
            return Err(ObsError::InvalidSettings(
                "ffmpeg_recording is not started".to_string(),
            ));
        }
        let bytes = packet.data.clone();
        Self::send(self.video_tx.as_ref(), bytes, &self.write_error)?;
        self.frames += 1;
        self.bytes += packet.data.len() as u64;
        Ok(())
    }

    fn on_audio(&mut self, frame: &AudioFrame) -> Result<()> {
        if self.audio_tx.is_none() || frame.info.channels == 0 {
            return Ok(());
        }
        let interleaved = frame.interleaved();
        let mut bytes = Vec::with_capacity(interleaved.len() * 4);
        for sample in interleaved {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let len = bytes.len() as u64;
        Self::send(self.audio_tx.as_ref(), bytes, &self.write_error)?;
        self.audio_bytes += len;
        Ok(())
    }

    fn stop(&mut self) {
        // Closing the channels ends the writer threads, which close the
        // pipes so ffmpeg sees EOF on video and audio.
        drop(self.video_tx.take());
        drop(self.audio_tx.take());
        if let Some(handle) = self.video_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.audio_thread.take() {
            let _ = handle.join();
        }
        if let Some(child) = self.child.take() {
            match child.wait_with_output() {
                Ok(output) => {
                    if !output.status.success() {
                        log_error!(
                            "obs-ffmpeg",
                            "ffmpeg exited with {}: {}",
                            output.status,
                            String::from_utf8_lossy(&output.stderr).trim()
                        );
                    }
                }
                Err(err) => log_error!("obs-ffmpeg", "waiting for ffmpeg failed: {err}"),
            }
        }
        if let Some(err) = self.write_error.lock().unwrap().take() {
            log_error!("obs-ffmpeg", "{err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;
    use obs_media::Fps;

    fn video() -> VideoInfo {
        VideoInfo::new(1280, 720, Fps::new_unchecked(30000, 1001))
    }

    #[test]
    fn builds_mp4_h264_with_audio_arguments() {
        let mut settings = FfmpegSettings::default();
        settings.path = "/tmp/out.mp4".to_string();
        let args = settings.args(&video(), &AudioInfo::new(48_000, 2));
        let joined = args.join(" ");
        assert!(joined.starts_with("-y -hide_banner -loglevel error -nostdin"));
        assert!(joined.contains(
            "-probesize 32 -analyzeduration 0 -f rawvideo -pix_fmt rgba -video_size 1280x720 -framerate 30000/1001 -i pipe:0 -probesize 32 -analyzeduration 0 -f f32le -ar 48000 -ac 2 -i pipe:3"
        ));
        assert!(joined.contains("-c:v libx264 -preset veryfast -crf 20 -pix_fmt yuv420p -c:a aac -b:a 160k"));
        assert!(joined.ends_with("-movflags +faststart /tmp/out.mp4"));
    }

    #[test]
    fn audio_can_be_switched_off() {
        let settings = FfmpegSettings::from_data(&data! {
            "path" => "/tmp/out.mp4",
            "audio" => false,
        });
        let joined = settings.args(&video(), &AudioInfo::default()).join(" ");
        assert!(!joined.contains("pipe:3"));
        assert!(!joined.contains("-c:a"));
        assert!(joined.contains("-an"));
    }

    #[test]
    fn rtmp_stream_uses_flv_and_no_faststart() {
        let settings = FfmpegSettings::from_data(&data! {
            "path" => "rtmp://localhost:1935/live/secret-key",
            "stream" => true,
            "bitrate" => "6M",
        });
        let args = settings.args(&video(), &AudioInfo::new(48_000, 2));
        let joined = args.join(" ");
        assert!(settings.is_stream_url());
        assert!(joined.contains("-c:v libx264 -preset veryfast -b:v 6M -pix_fmt yuv420p -c:a aac -b:a 160k -f flv"));
        assert!(joined.ends_with("rtmp://localhost:1935/live/secret-key"));
        assert!(!joined.contains("-crf"));
        assert!(!joined.contains("-movflags"));
        assert!(joined.contains("-b:v 6M"));
    }

    #[test]
    fn srt_stream_uses_mpegts_and_mkv_file_has_no_faststart() {
        let srt = FfmpegSettings::from_data(&data! { "path" => "srt://host:9000?mode=caller", "stream" => true });
        assert!(srt.args(&video(), &AudioInfo::default()).join(" ").contains("-f mpegts"));
        let mkv = FfmpegSettings::from_data(&data! { "path" => "/tmp/out.mkv" });
        assert!(!mkv.is_stream_url());
        assert!(!mkv.args(&video(), &AudioInfo::default()).join(" ").contains("-movflags"));
    }

    #[test]
    fn non_x26x_codec_gets_no_preset_or_crf() {
        let settings = FfmpegSettings::from_data(&data! { "path" => "a.webm", "codec" => "libvpx-vp9" });
        let args = settings.args(&video(), &AudioInfo::default()).join(" ");
        assert!(args.contains("-c:v libvpx-vp9"));
        assert!(!args.contains("-preset"));
        assert!(!args.contains("-crf"));
    }

    #[test]
    fn executable_falls_back_to_ffmpeg() {
        let mut settings = FfmpegSettings::default();
        settings.ffmpeg_bin.clear();
        assert_eq!(settings.executable(), "ffmpeg");
        settings.ffmpeg_bin = "/opt/ffmpeg/bin/ffmpeg".to_string();
        assert_eq!(settings.executable(), "/opt/ffmpeg/bin/ffmpeg");
    }
}
