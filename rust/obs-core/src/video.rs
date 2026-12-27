//! Video settings and frame rendering, counterpart of the video part of
//! `obs.c` (`obs_reset_video`, `obs_render_main_texture`).

use crate::source::Source;
use obs_graphics::Canvas;
use obs_media::conversion::convert_frame;
use obs_media::{ColorFormat, Fps, VideoFrame};

/// Global video configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoInfo {
    pub fps: Fps,
    pub base_width: u32,
    pub base_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub format: ColorFormat,
}

impl VideoInfo {
    /// Create a configuration with equal base and output size.
    pub fn new(width: u32, height: u32, fps: Fps) -> Self {
        Self {
            fps,
            base_width: width,
            base_height: height,
            output_width: width,
            output_height: height,
            format: ColorFormat::Rgba,
        }
    }

    pub fn frame_duration_ns(&self) -> u64 {
        self.fps.frame_duration_ns()
    }

    /// Render a source to a frame in the configured output format.
    pub fn render_frame(&self, source: &dyn Source, time_ns: u64) -> VideoFrame {
        let mut canvas = Canvas::new(self.output_width, self.output_height);
        source.video_render(&mut canvas, time_ns);
        let rgba = VideoFrame::from_data(
            ColorFormat::Rgba,
            self.output_width,
            self.output_height,
            time_ns,
            canvas.pixels,
        )
        .expect("canvas size matches frame size");
        if self.format == ColorFormat::Rgba {
            rgba
        } else {
            convert_frame(&rgba, self.format).unwrap_or(rgba)
        }
    }
}

impl Default for VideoInfo {
    fn default() -> Self {
        Self::new(1920, 1080, Fps::new_unchecked(30, 1))
    }
}
