//! Screen, window and game capture (`screen_capture`, `window_capture`,
//! `game_capture`) through a helper `ffmpeg` process.
//!
//! The capture runs through one `ffmpeg` process that reads the display and
//! writes raw RGBA frames to its stdout. A reader thread keeps only the newest
//! frame, so a slow machine drops frames instead of building delay.
//!
//! The input is chosen by the `display` setting or the system:
//! - `lavfi:<filter>` uses an FFmpeg virtual source, for example
//!   `lavfi:testsrc=size=1280x720:rate=30`. It needs no display.
//! - Linux: X11 (`-f x11grab -i <display>+<x>,<y>`), default display `:0.0`.
//! - Windows: GDI (`-f gdigrab -i desktop`, or `title=<window>` when the
//!   `window` setting is set).
//! - macOS: AVFoundation (`-f avfoundation -i <screen>:none`, default `1`).
//!
//! Linux and macOS cannot grab one window by title with FFmpeg: for window
//! capture there, and for `game_capture`, give the region with `x`, `y`,
//! `width` and `height`. `game_capture` is the same display capture with a
//! region; a real game hook (OpenGL/Vulkan/DirectX) is not built yet.

use crate::pipe::{capture_head_args, rawvideo_output_args, RawVideoPipe};
use obs_core::prelude::*;
use std::sync::Mutex;

/// Kind of display capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Screen,
    Window,
    Game,
}

impl DisplayMode {
    /// Source type id in the registry.
    pub fn source_id(self) -> &'static str {
        match self {
            DisplayMode::Screen => "screen_capture",
            DisplayMode::Window => "window_capture",
            DisplayMode::Game => "game_capture",
        }
    }
}

/// Settings of one display capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplaySpec {
    /// Display name, or `lavfi:<filter>` for a virtual source.
    pub display: String,
    /// Window title (Windows GDI `title=`). Empty means the whole screen.
    pub window: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for DisplaySpec {
    fn default() -> Self {
        Self {
            display: String::new(),
            window: String::new(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            fps: 30,
        }
    }
}

impl DisplaySpec {
    pub fn from_settings(settings: &Data) -> Self {
        let d = Self::default();
        Self {
            display: settings.get_string("display").unwrap_or("").to_string(),
            window: settings.get_string("window").unwrap_or("").to_string(),
            x: settings
                .get_int("x")
                .map(|v| v.clamp(-100_000, 100_000) as i32)
                .unwrap_or(d.x),
            y: settings
                .get_int("y")
                .map(|v| v.clamp(-100_000, 100_000) as i32)
                .unwrap_or(d.y),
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

/// FFmpeg input arguments for the display.
pub fn display_input_args(spec: &DisplaySpec) -> Vec<String> {
    if let Some(filter) = spec.display.strip_prefix("lavfi:") {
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
        let mut args: Vec<String> = vec![
            "-f".into(),
            "gdigrab".into(),
            "-framerate".into(),
            spec.fps.to_string(),
        ];
        if !spec.window.is_empty() {
            args.extend(["-i".into(), format!("title={}", spec.window)]);
        } else {
            args.extend([
                "-video_size".into(),
                format!("{}x{}", spec.width, spec.height),
                "-offset_x".into(),
                spec.x.to_string(),
                "-offset_y".into(),
                spec.y.to_string(),
                "-i".into(),
                "desktop".into(),
            ]);
        }
        args
    }
    #[cfg(target_os = "macos")]
    {
        let screen = if spec.display.is_empty() {
            "1"
        } else {
            spec.display.as_str()
        };
        vec![
            "-f".into(),
            "avfoundation".into(),
            "-framerate".into(),
            spec.fps.to_string(),
            "-capture_cursor".into(),
            "1".into(),
            "-i".into(),
            format!("{screen}:none"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let display = if spec.display.is_empty() {
            ":0.0"
        } else {
            spec.display.as_str()
        };
        vec![
            "-f".into(),
            "x11grab".into(),
            "-framerate".into(),
            spec.fps.to_string(),
            "-video_size".into(),
            format!("{}x{}", spec.width, spec.height),
            "-i".into(),
            format!("{display}+{},{}", spec.x, spec.y),
        ]
    }
}

/// Full FFmpeg argument list for a display capture.
pub fn display_args(spec: &DisplaySpec) -> Vec<String> {
    let mut args = capture_head_args();
    if !spec.display.starts_with("lavfi:") {
        // A larger input queue lets slow x11grab/gdigrab reads catch up
        // without warnings; old frames are dropped by the reader thread.
        args.extend(["-thread_queue_size".into(), "512".into()]);
    }
    args.extend(display_input_args(spec));
    args.extend(rawvideo_output_args(spec.width, spec.height));
    args
}

/// Live screen, window or game capture. Implements `Source`.
pub struct DisplayCaptureSource {
    mode: DisplayMode,
    spec: DisplaySpec,
    pipe: Option<RawVideoPipe>,
    error: Mutex<Option<String>>,
}

impl DisplayCaptureSource {
    pub fn from_settings(mode: DisplayMode, settings: &Data) -> Self {
        let spec = DisplaySpec::from_settings(settings);
        let ffmpeg = crate::ffmpeg_bin(settings.get_string("ffmpeg"));
        let args = display_args(&spec);
        let mut source = Self {
            mode,
            spec,
            pipe: None,
            error: Mutex::new(None),
        };
        match RawVideoPipe::spawn(&ffmpeg, &args, source.spec.width, source.spec.height) {
            Ok(pipe) => source.pipe = Some(pipe),
            Err(err) => {
                let msg = format!(
                    "cannot start {} capture `{ffmpeg} {}`: {err}",
                    mode.source_id(),
                    args.join(" ")
                );
                obs_core::log_error!("obs-capture", "{msg}");
                *source.error.lock().unwrap() = Some(msg);
            }
        }
        source
    }

    pub fn mode(&self) -> DisplayMode {
        self.mode
    }

    pub fn spec(&self) -> &DisplaySpec {
        &self.spec
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// Frames received from the capture process so far.
    pub fn frames(&self) -> u64 {
        self.pipe.as_ref().map(RawVideoPipe::frames).unwrap_or(0)
    }
}

impl Source for DisplayCaptureSource {
    fn id(&self) -> &'static str {
        self.mode.source_id()
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("display", "Display (`lavfi:<filter>` for a virtual input)", "");
        props.add_text("window", "Window title (Windows GDI; empty = full screen)", "");
        props
            .add_int("x", "Left (pixels)", 0)
            .set_range(-100_000.0, 100_000.0);
        props
            .add_int("y", "Top (pixels)", 0)
            .set_range(-100_000.0, 100_000.0);
        props
            .add_int("width", "Width", 1920)
            .set_range(2.0, 7680.0);
        props
            .add_int("height", "Height", 1080)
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
        // Before the first frame (or when capture failed) show opaque black.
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
    fn reads_spec_from_settings() {
        let spec = DisplaySpec::from_settings(&data! {
            "display" => ":1.0",
            "x" => 10i64,
            "y" => -5i64,
            "width" => 640i64,
            "height" => 360i64,
            "fps" => 60i64,
        });
        assert_eq!(spec.display, ":1.0");
        assert_eq!(spec.x, 10);
        assert_eq!(spec.y, -5);
        assert_eq!(spec.width, 640);
        assert_eq!(spec.height, 360);
        assert_eq!(spec.fps, 60);
        let bad = DisplaySpec::from_settings(&data! { "width" => 0i64, "fps" => 0i64 });
        assert_eq!(bad.width, 1920);
        assert_eq!(bad.fps, 30);
    }

    #[test]
    fn lavfi_args_need_no_display() {
        let mut spec = DisplaySpec::default();
        spec.display = "lavfi:testsrc=size=320x240:rate=30".into();
        spec.width = 320;
        spec.height = 240;
        let args = display_args(&spec).join(" ");
        assert!(args.contains("-re -f lavfi -i testsrc=size=320x240:rate=30"));
        assert!(args.ends_with("-an -sn -dn -f rawvideo -pix_fmt rgba -s 320x240 pipe:1"));
        assert!(!args.contains("-thread_queue_size"));
    }

    #[test]
    fn system_input_args_match_the_platform() {
        let mut spec = DisplaySpec::default();
        spec.display = ":0.0+0,0".into();
        spec.x = 10;
        spec.y = 20;
        spec.width = 640;
        spec.height = 360;
        spec.fps = 60;
        let args = display_input_args(&spec);
        #[cfg(target_os = "linux")]
        {
            assert_eq!(args[0], "-f");
            assert_eq!(args[1], "x11grab");
            assert!(args.contains(&"-framerate".to_string()));
            assert!(args.contains(&"640x360".to_string()));
            // Display name plus region offset.
            assert_eq!(args.last().unwrap(), ":0.0+0,0+10,20");
        }
        #[cfg(target_os = "windows")]
        {
            assert_eq!(args[1], "gdigrab");
            assert_eq!(args.last().unwrap(), "desktop");
            let mut window = spec.clone();
            window.window = "Notepad".into();
            let wargs = display_input_args(&window).join(" ");
            assert!(wargs.contains("-f gdigrab -framerate 60 -i title=Notepad"));
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(args[1], "avfoundation");
            assert_eq!(args.last().unwrap(), ":0.0+0,0:none");
        }
    }
}
