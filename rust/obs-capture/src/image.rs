//! Image source (`image_source`): loads one image file to an RGBA bitmap
//! once, through the `ffmpeg` binary, and draws it on every frame with a fast
//! integer blit.
//!
//! Settings: `file` (path), `width` and `height` (optional size to load the
//! image at; without them the native image size is used), `ffmpeg` (optional
//! executable path).
//!
//! The image is drawn at its own size with the top-left corner at the canvas
//! origin; the scene item transform moves and scales it.

use obs_core::prelude::*;
use std::process::Command;
use std::sync::Mutex;

/// Source settings of an `ImageSource`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageSpec {
    pub file: String,
    /// Load size. `None` keeps the native image size.
    pub size: Option<(u32, u32)>,
}

impl ImageSpec {
    pub fn from_settings(settings: &Data) -> Self {
        let file = settings.get_string("file").unwrap_or("").to_string();
        let w = settings
            .get_int("width")
            .filter(|v| (1..=16_384).contains(v));
        let h = settings
            .get_int("height")
            .filter(|v| (1..=16_384).contains(v));
        let size = match (w, h) {
            (Some(w), Some(h)) => Some((w as u32, h as u32)),
            _ => None,
        };
        Self { file, size }
    }
}

/// Read the width and height of the first video stream with `ffprobe`.
fn probe_size(ffprobe: &str, file: &str) -> std::result::Result<(u32, u32), String> {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
        ])
        .arg(file)
        .output()
        .map_err(|e| format!("cannot run `{ffprobe}`: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ffprobe failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next().unwrap_or("").trim();
    let sep = if line.contains('x') { 'x' } else { ',' };
    let (w, h) = line
        .split_once(sep)
        .ok_or_else(|| format!("unexpected ffprobe output `{line}`"))?;
    let w: u32 = w
        .trim()
        .parse()
        .map_err(|_| format!("bad width in `{line}`"))?;
    let h: u32 = h
        .trim()
        .parse()
        .map_err(|_| format!("bad height in `{line}`"))?;
    if w == 0 || h == 0 {
        return Err(format!("image has no size: `{line}`"));
    }
    Ok((w, h))
}

/// Decode one image file to a `Canvas`. Uses `ffprobe` for the native size
/// when `size` is `None`.
pub fn load_image(
    ffmpeg: &str,
    ffprobe: &str,
    file: &str,
    size: Option<(u32, u32)>,
) -> std::result::Result<Canvas, String> {
    if file.is_empty() {
        return Err("image_source needs a \"file\" setting".to_string());
    }
    let (width, height) = match size {
        Some(size) => size,
        None => probe_size(ffprobe, file)?,
    };
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-i".into(),
        file.to_string(),
    ];
    if size.is_some() {
        args.extend(["-vf".into(), format!("scale={width}:{height}")]);
    }
    args.extend([
        "-frames:v".into(),
        "1".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "pipe:1".into(),
    ]);
    let out = Command::new(ffmpeg)
        .args(&args)
        .output()
        .map_err(|e| format!("cannot run `{ffmpeg}`: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cannot decode `{file}`: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    // Some inputs decode more than one frame into the pipe. Keep the first.
    let expected = width as usize * height as usize * 4;
    if out.stdout.len() < expected {
        return Err(format!(
            "cannot decode `{file}`: got {} bytes, expected {expected}",
            out.stdout.len()
        ));
    }
    Canvas::from_rgba(width, height, out.stdout[..expected].to_vec())
        .ok_or_else(|| format!("cannot decode `{file}`: bad image size"))
}

/// Image file source. Implements `Source` (id `image_source`).
pub struct ImageSource {
    ffmpeg: String,
    ffprobe: String,
    spec: Mutex<ImageSpec>,
    image: Mutex<Option<Canvas>>,
    error: Mutex<Option<String>>,
}

impl ImageSource {
    pub fn from_settings(settings: &Data) -> Self {
        let spec = ImageSpec::from_settings(settings);
        let ffmpeg = crate::ffmpeg_bin(settings.get_string("ffmpeg"));
        let ffprobe = crate::ffprobe_bin(settings.get_string("ffprobe"));
        let source = Self {
            ffmpeg,
            ffprobe,
            spec: Mutex::new(spec),
            image: Mutex::new(None),
            error: Mutex::new(None),
        };
        source.reload();
        source
    }

    fn reload(&self) {
        let spec = self.spec.lock().unwrap().clone();
        match load_image(&self.ffmpeg, &self.ffprobe, &spec.file, spec.size) {
            Ok(canvas) => {
                *self.image.lock().unwrap() = Some(canvas);
                *self.error.lock().unwrap() = None;
            }
            Err(msg) => {
                obs_core::log_error!("obs-capture", "image_source: {msg}");
                *self.image.lock().unwrap() = None;
                *self.error.lock().unwrap() = Some(msg);
            }
        }
    }

    pub fn spec(&self) -> ImageSpec {
        self.spec.lock().unwrap().clone()
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// Size of the loaded image, if any.
    pub fn image_size(&self) -> Option<(u32, u32)> {
        self.image
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| (c.width, c.height))
    }
}

impl Source for ImageSource {
    fn id(&self) -> &'static str {
        "image_source"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("file", "Image file", "");
        props
            .add_int("width", "Width (0 = image size)", 0)
            .set_range(0.0, 16_384.0);
        props
            .add_int("height", "Height (0 = image size)", 0)
            .set_range(0.0, 16_384.0);
        props
    }

    fn update(&self, settings: &Data) {
        let new_spec = ImageSpec::from_settings(settings);
        let mut spec = self.spec.lock().unwrap();
        if *spec != new_spec {
            *spec = new_spec;
            drop(spec);
            self.reload();
        }
    }

    fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
        if let Some(image) = self.image.lock().unwrap().as_ref() {
            canvas.draw_at(image, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    #[test]
    fn reads_image_settings() {
        let spec = ImageSpec::from_settings(&data! {
            "file" => "logo.png",
            "width" => 320i64,
            "height" => 180i64,
        });
        assert_eq!(spec.file, "logo.png");
        assert_eq!(spec.size, Some((320, 180)));
        let native = ImageSpec::from_settings(&data! { "file" => "logo.png", "width" => 320i64 });
        assert_eq!(native.size, None);
    }

    #[test]
    fn missing_file_reports_an_error() {
        let src = ImageSource::from_settings(&data! { "file" => "" });
        assert!(src.error().unwrap().contains("file"));
        assert!(src.image_size().is_none());
        let mut canvas = Canvas::new(2, 2);
        src.video_render(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
    }
}
