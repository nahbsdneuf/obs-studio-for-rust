//! Color source, counterpart of `plugins/image-source/color-source.c`.

use obs_core::prelude::*;
use std::sync::Mutex;

/// Unpack `0xRRGGBBAA` into bytes.
pub fn unpack_rgba(color: u32) -> [u8; 4] {
    [
        (color >> 24) as u8,
        (color >> 16) as u8,
        (color >> 8) as u8,
        color as u8,
    ]
}

/// Fills the whole canvas with one solid color.
pub struct ColorSource {
    color: Mutex<[u8; 4]>,
}

impl ColorSource {
    pub fn new(rgba: u32) -> Self {
        Self {
            color: Mutex::new(unpack_rgba(rgba)),
        }
    }

    /// Settings key `color` is `0xRRGGBBAA`, default opaque black.
    pub fn from_settings(settings: &Data) -> Self {
        let color = settings.get_int("color").unwrap_or(0x0000_00FF) as u32;
        Self::new(color)
    }

    pub fn color(&self) -> [u8; 4] {
        *self.color.lock().unwrap()
    }
}

impl Source for ColorSource {
    fn id(&self) -> &'static str {
        "color_source"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_color("color", "Color", 0x0000_00FF);
        props
    }

    fn update(&self, settings: &Data) {
        if let Some(color) = settings.get_int("color") {
            *self.color.lock().unwrap() = unpack_rgba(color as u32);
        }
    }

    fn fills_canvas(&self) -> bool {
        true
    }

    fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
        canvas.clear(self.color());
    }
}

/// Source that renders nothing, counterpart of `plugins/obs-*` null sources.
pub struct NullSource;

impl Source for NullSource {
    fn id(&self) -> &'static str {
        "null_source"
    }

    fn caps(&self) -> SourceCaps {
        SourceCaps {
            video: false,
            audio: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    #[test]
    fn color_source_fills_canvas_and_updates() {
        let src = ColorSource::from_settings(&data! { "color" => 0x112233FFu32 });
        assert_eq!(src.color(), [0x11, 0x22, 0x33, 0xFF]);
        let mut canvas = Canvas::new(2, 2);
        src.video_render(&mut canvas, 0);
        assert_eq!(canvas.pixel(1, 1), [0x11, 0x22, 0x33, 0xFF]);

        src.update(&data! { "color" => 0xAABBCCDDu32 });
        src.video_render(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(src.properties().len(), 1);
    }
}
