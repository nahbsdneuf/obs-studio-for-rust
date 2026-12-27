//! Monitor playback: sends mixed scene audio to an output device so the
//! user can hear what is recorded or streamed.
//!
//! Playback runs through one `ffmpeg` process that reads raw f32le stereo at
//! 48 kHz from its stdin and writes to the device. On Linux the output is
//! ALSA (`-f alsa <device>`). A writer thread feeds the process through a
//! small channel, so the video tick never blocks.

use obs_core::prelude::*;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::ffmpeg_bin;

/// True when monitor playback is wired for this system.
pub fn monitor_supported() -> bool {
    cfg!(target_os = "linux")
}

/// FFmpeg arguments for playback: raw f32le 48 kHz stereo from `pipe:0`, then
/// the output device.
pub fn monitor_args(device: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
        "-i".into(),
        "pipe:0".into(),
    ];
    #[cfg(target_os = "windows")]
    {
        // DirectShow has no audio output in FFmpeg; try SDL/OpenAL style is
        // not in the static build, so keep the device name and let FFmpeg
        // report the error.
        args.extend(["-f".into(), "dshow".into(), device.to_string()]);
    }
    #[cfg(target_os = "macos")]
    {
        args.extend(["-f".into(), "audiotoolbox".into(), device.to_string()]);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        args.extend(["-f".into(), "alsa".into(), device.to_string()]);
    }
    args
}

/// Monitor sink backed by one FFmpeg process.
pub struct MonitorSink {
    device: String,
    tx: Option<SyncSender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
    child: Option<Child>,
    error: Arc<Mutex<Option<String>>>,
    sent_frames: Arc<AtomicU64>,
}

impl MonitorSink {
    /// Start a playback process with ready-made FFmpeg arguments (input must
    /// be raw f32le 48 kHz stereo on `pipe:0`).
    pub fn spawn(program: &str, args: &[String]) -> std::io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no monitor stdin"))?;
        let (tx, rx) = sync_channel::<Vec<u8>>(8);
        let error = Arc::new(Mutex::new(None));
        let error_writer = error.clone();
        let sent_frames = Arc::new(AtomicU64::new(0));
        let frames_writer = sent_frames.clone();
        let thread = std::thread::spawn(move || {
            while let Ok(bytes) = rx.recv() {
                if let Err(err) = stdin.write_all(&bytes) {
                    let mut slot = error_writer.lock().unwrap();
                    if slot.is_none() {
                        *slot = Some(format!("write audio to monitor failed: {err}"));
                    }
                    break;
                }
                frames_writer.fetch_add((bytes.len() / 8) as u64, Ordering::Relaxed);
            }
            // `stdin` drops here and closes the pipe; the player then stops.
        });
        Ok(Self {
            device: String::new(),
            tx: Some(tx),
            thread: Some(thread),
            child: Some(child),
            error,
            sent_frames,
        })
    }

    /// Start playback to an output device using `ffmpeg` from `setting`,
    /// `$OBS_FFMPEG` or `PATH`.
    pub fn default_device(device: &str, setting: Option<&str>) -> std::io::Result<Self> {
        if !monitor_supported() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "monitor playback needs Linux (ALSA) for now; use --no-audio or skip --monitor",
            ));
        }
        let ffmpeg = ffmpeg_bin(setting);
        let mut sink = Self::spawn(&ffmpeg, &monitor_args(device))?;
        sink.device = device.to_string();
        Ok(sink)
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    /// Samples (per channel) handed to the player so far.
    pub fn sent_frames(&self) -> u64 {
        self.sent_frames.load(Ordering::Relaxed)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
}

impl AudioSink for MonitorSink {
    fn write(&mut self, frame: &AudioFrame) -> Result<()> {
        let Some(tx) = self.tx.as_ref() else {
            return Ok(());
        };
        if frame.info.sample_rate != 48_000 {
            return Err(ObsError::Encoding(format!(
                "monitor playback needs 48 kHz audio, got {} Hz",
                frame.info.sample_rate
            )));
        }
        let interleaved: Vec<f32> = match frame.info.channels {
            2 => frame.interleaved(),
            1 => {
                let mono = frame.channel(0).unwrap_or(&[]);
                let mut out = Vec::with_capacity(mono.len() * 2);
                for s in mono {
                    out.push(*s);
                    out.push(*s);
                }
                out
            }
            other => {
                return Err(ObsError::Encoding(format!(
                    "monitor playback needs mono or stereo audio, got {other} channels"
                )))
            }
        };
        let mut bytes = Vec::with_capacity(interleaved.len() * 4);
        for sample in interleaved {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        tx.send(bytes).map_err(|_| {
            let reason = self
                .error
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "monitor process closed its input".to_string());
            ObsError::Encoding(reason)
        })?;
        Ok(())
    }

    fn close(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}

impl Drop for MonitorSink {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_args_target_the_alsa_device() {
        let args = monitor_args("hw:0,0").join(" ");
        assert!(args.contains("-f f32le -ar 48000 -ac 2 -i pipe:0"));
        #[cfg(target_os = "linux")]
        assert!(args.ends_with("-f alsa hw:0,0"));
    }
}
