//! Camera capture (`camera_capture`) through a helper `ffmpeg` process.
//!
//! The device name chooses the backend:
//! - `lavfi:<filter>` uses an FFmpeg virtual source, for example
//!   `lavfi:testsrc=size=640x360:rate=30`. It needs no camera.
//! - Linux: Video4Linux2 (`-f v4l2 -i <device>`), default `/dev/video0`.
//! - Windows: DirectShow (`-f dshow -i video=<device>`).
//! - macOS: AVFoundation (`-f avfoundation -i <device>:none`), default `0`.

use crate::pipe::{capture_head_args, rawvideo_output_args, RawVideoPipe};
use obs_core::prelude::*;
use std::sync::Mutex;

/// Settings of one camera capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraSpec {
    /// Device name, or `lavfi:<filter>` for a virtual source.
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for CameraSpec {
    fn default() -> Self {
        Self {
            device: String::new(),
            width: 1280,
            height: 720,
            fps: 30,
        }
    }
}

impl CameraSpec {
    pub fn from_settings(settings: &Data) -> Self {
        let d = Self::default();
        Self {
            device: settings.get_string("device").unwrap_or("").to_string(),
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
        }
    }
}

/// True when `device` is an FFmpeg virtual source name.
pub fn is_lavfi(device: &str) -> bool {
    device.starts_with("lavfi:")
}

/// FFmpeg input arguments for a camera device.
pub fn camera_input_args(spec: &CameraSpec) -> Vec<String> {
    if let Some(filter) = spec.device.strip_prefix("lavfi:") {
        return vec![
            "-re".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            filter.to_string(),
        ];
    }
    #[cfg(target_os = "windows")]
    {
        vec![
            "-f".into(),
            "dshow".into(),
            "-framerate".into(),
            spec.fps.to_string(),
            "-video_size".into(),
            format!("{}x{}", spec.width, spec.height),
            "-i".into(),
            format!("video={}", spec.device),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        let device = if spec.device.is_empty() {
            "0"
        } else {
            spec.device.as_str()
        };
        vec![
            "-f".into(),
            "avfoundation".into(),
            "-framerate".into(),
            spec.fps.to_string(),
            "-video_size".into(),
            format!("{}x{}", spec.width, spec.height),
            "-i".into(),
            format!("{device}:none"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let device = if spec.device.is_empty() {
            "/dev/video0"
        } else {
            spec.device.as_str()
        };
        vec![
            "-f".into(),
            "v4l2".into(),
            "-framerate".into(),
            spec.fps.to_string(),
            "-video_size".into(),
            format!("{}x{}", spec.width, spec.height),
            "-i".into(),
            device.to_string(),
        ]
    }
}

/// Full FFmpeg argument list for a camera capture.
pub fn camera_args(spec: &CameraSpec) -> Vec<String> {
    let mut args = capture_head_args();
    if !is_lavfi(&spec.device) {
        args.extend(["-thread_queue_size".into(), "512".into()]);
    }
    args.extend(camera_input_args(spec));
    args.extend(rawvideo_output_args(spec.width, spec.height));
    args
}

/// Live camera capture. Implements `Source`.
pub struct CameraCaptureSource {
    spec: CameraSpec,
    pipe: Option<RawVideoPipe>,
    error: Mutex<Option<String>>,
}

impl CameraCaptureSource {
    pub fn from_settings(settings: &Data) -> Self {
        let spec = CameraSpec::from_settings(settings);
        let ffmpeg = crate::ffmpeg_bin(settings.get_string("ffmpeg"));
        let args = camera_args(&spec);
        let mut source = Self {
            spec,
            pipe: None,
            error: Mutex::new(None),
        };
        match RawVideoPipe::spawn(&ffmpeg, &args, source.spec.width, source.spec.height) {
            Ok(pipe) => source.pipe = Some(pipe),
            Err(err) => {
                let msg = format!(
                    "cannot start camera capture `{ffmpeg} {}`: {err}",
                    args.join(" ")
                );
                obs_core::log_error!("obs-capture", "{msg}");
                *source.error.lock().unwrap() = Some(msg);
            }
        }
        source
    }

    pub fn spec(&self) -> &CameraSpec {
        &self.spec
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    pub fn frames(&self) -> u64 {
        self.pipe.as_ref().map(RawVideoPipe::frames).unwrap_or(0)
    }
}

impl Source for CameraCaptureSource {
    fn id(&self) -> &'static str {
        "camera_capture"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("device", "Device (`lavfi:<filter>` for a virtual input)", "");
        props
            .add_int("width", "Width", 1280)
            .set_range(2.0, 7680.0);
        props
            .add_int("height", "Height", 720)
            .set_range(2.0, 4320.0);
        props
            .add_int("fps", "Frames per second", 30)
            .set_range(1.0, 240.0);
        props
    }

    fn fills_canvas(&self) -> bool {
        true
    }

    fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
        let drawn = self
            .pipe
            .as_ref()
            .map(|pipe| pipe.draw(canvas))
            .unwrap_or(false);
        if !drawn {
            canvas.clear([0, 0, 0, 255]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    #[test]
    fn camera_args_for_each_input() {
        let mut spec = CameraSpec::from_settings(&data! {
            "device" => "lavfi:testsrc=size=160x90:rate=30",
            "width" => 160i64,
            "height" => 90i64,
        });
        let args = camera_args(&spec).join(" ");
        assert!(args.contains("-re -f lavfi -i testsrc=size=160x90:rate=30"));
        assert!(args.ends_with("-an -sn -dn -f rawvideo -pix_fmt rgba -s 160x90 pipe:1"));

        spec.device = "/dev/video2".into();
        let input = camera_input_args(&spec).join(" ");
        #[cfg(target_os = "linux")]
        assert!(input.contains("-f v4l2 -framerate 30 -video_size 160x90 -i /dev/video2"));
        #[cfg(target_os = "windows")]
        assert!(input.contains("-f dshow -framerate 30 -video_size 160x90 -i video=/dev/video2"));
        #[cfg(target_os = "macos")]
        assert!(input.contains("-f avfoundation -framerate 30 -video_size 160x90 -i /dev/video2:none"));

        // Default device name on Linux.
        let mut empty = CameraSpec::default();
        empty.device.clear();
        empty.width = 640;
        empty.height = 480;
        let input = camera_input_args(&empty).join(" ");
        #[cfg(target_os = "linux")]
        assert!(input.ends_with("-i /dev/video0"));
    }
}
