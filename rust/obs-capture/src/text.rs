//! Text source (`text_source`): draws text with a built-in 5x7 bitmap font.
//!
//! No font library or file is needed, which keeps the binary small and fast
//! on low-end machines. The text bitmap is built once when the settings
//! change; every frame is a fast integer blit.
//!
//! Settings: `text` (multi-line with `\n`), `color` (`0xRRGGBBAA`, default
//! white), `size` (pixel scale of one font pixel, 1..=64, default 3), `x` and
//! `y` (top-left corner on the canvas, default 0).

use obs_core::prelude::*;
use std::sync::Mutex;

use obs_builtin_unpack::unpack_rgba;

/// Small RGBA unpack helper so this crate does not depend on `obs-builtin`.
mod obs_builtin_unpack {
    pub fn unpack_rgba(color: u32) -> [u8; 4] {
        [
            (color >> 24) as u8,
            (color >> 16) as u8,
            (color >> 8) as u8,
            color as u8,
        ]
    }
}

/// 5 columns by 9 rows per glyph, ASCII 32..=126. Bit 4 (0x10) is the left
/// column of each row.
const FONT: [[u8; 9]; 95] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 0],       // space
    [4, 4, 4, 4, 4, 0, 4, 0, 0],       // !
    [10, 10, 10, 0, 0, 0, 0, 0, 0],    // "
    [10, 10, 31, 10, 31, 10, 10, 0, 0], // #
    [4, 15, 20, 14, 5, 30, 4, 0, 0],   // $
    [24, 25, 2, 4, 8, 19, 3, 0, 0],    // %
    [12, 18, 20, 8, 21, 18, 13, 0, 0], // &
    [4, 4, 8, 0, 0, 0, 0, 0, 0],       // '
    [2, 4, 8, 8, 8, 4, 2, 0, 0],       // (
    [8, 4, 2, 2, 2, 4, 8, 0, 0],       // )
    [0, 4, 21, 14, 21, 4, 0, 0, 0],    // *
    [0, 4, 4, 31, 4, 4, 0, 0, 0],      // +
    [0, 0, 0, 0, 4, 4, 8, 0, 0],       // ,
    [0, 0, 0, 31, 0, 0, 0, 0, 0],      // -
    [0, 0, 0, 0, 0, 12, 12, 0, 0],     // .
    [1, 1, 2, 4, 8, 16, 16, 0, 0],     // /
    [14, 17, 19, 21, 25, 17, 14, 0, 0], // 0
    [4, 12, 4, 4, 4, 4, 14, 0, 0],     // 1
    [14, 17, 1, 2, 4, 8, 31, 0, 0],    // 2
    [31, 2, 4, 2, 1, 17, 14, 0, 0],    // 3
    [2, 6, 10, 18, 31, 2, 2, 0, 0],    // 4
    [31, 16, 30, 1, 1, 17, 14, 0, 0],  // 5
    [6, 8, 16, 30, 17, 17, 14, 0, 0],  // 6
    [31, 1, 2, 4, 8, 8, 8, 0, 0],      // 7
    [14, 17, 17, 14, 17, 17, 14, 0, 0], // 8
    [14, 17, 17, 15, 1, 2, 12, 0, 0],  // 9
    [0, 12, 12, 0, 12, 12, 0, 0, 0],   // :
    [0, 12, 12, 0, 4, 4, 8, 0, 0],     // ;
    [2, 4, 8, 16, 8, 4, 2, 0, 0],      // <
    [0, 0, 31, 0, 31, 0, 0, 0, 0],     // =
    [8, 4, 2, 1, 2, 4, 8, 0, 0],       // >
    [14, 17, 1, 2, 4, 0, 4, 0, 0],     // ?
    [14, 17, 23, 21, 23, 16, 14, 0, 0], // @
    [14, 17, 17, 31, 17, 17, 17, 0, 0], // A
    [30, 17, 17, 30, 17, 17, 30, 0, 0], // B
    [14, 17, 16, 16, 16, 17, 14, 0, 0], // C
    [28, 18, 17, 17, 17, 18, 28, 0, 0], // D
    [31, 16, 16, 30, 16, 16, 31, 0, 0], // E
    [31, 16, 16, 30, 16, 16, 16, 0, 0], // F
    [14, 17, 16, 23, 17, 17, 15, 0, 0], // G
    [17, 17, 17, 31, 17, 17, 17, 0, 0], // H
    [14, 4, 4, 4, 4, 4, 14, 0, 0],     // I
    [7, 2, 2, 2, 2, 18, 12, 0, 0],     // J
    [17, 18, 20, 24, 20, 18, 17, 0, 0], // K
    [16, 16, 16, 16, 16, 16, 31, 0, 0], // L
    [17, 27, 21, 21, 17, 17, 17, 0, 0], // M
    [17, 17, 25, 21, 19, 17, 17, 0, 0], // N
    [14, 17, 17, 17, 17, 17, 14, 0, 0], // O
    [30, 17, 17, 30, 16, 16, 16, 0, 0], // P
    [14, 17, 17, 17, 21, 18, 13, 0, 0], // Q
    [30, 17, 17, 30, 20, 18, 17, 0, 0], // R
    [15, 16, 16, 14, 1, 1, 30, 0, 0],  // S
    [31, 4, 4, 4, 4, 4, 4, 0, 0],      // T
    [17, 17, 17, 17, 17, 17, 14, 0, 0], // U
    [17, 17, 17, 17, 17, 10, 4, 0, 0], // V
    [17, 17, 17, 21, 21, 21, 10, 0, 0], // W
    [17, 17, 10, 4, 10, 17, 17, 0, 0], // X
    [17, 17, 10, 4, 4, 4, 4, 0, 0],    // Y
    [31, 1, 2, 4, 8, 16, 31, 0, 0],    // Z
    [14, 8, 8, 8, 8, 8, 14, 0, 0],     // [
    [16, 16, 8, 4, 2, 1, 1, 0, 0],     // \
    [14, 2, 2, 2, 2, 2, 14, 0, 0],     // ]
    [4, 10, 17, 0, 0, 0, 0, 0, 0],     // ^
    [0, 0, 0, 0, 0, 0, 31, 0, 0],      // _
    [8, 4, 2, 0, 0, 0, 0, 0, 0],       // `
    [0, 0, 14, 1, 15, 17, 15, 0, 0],   // a
    [16, 16, 30, 17, 17, 17, 30, 0, 0], // b
    [0, 0, 14, 16, 16, 17, 14, 0, 0],  // c
    [1, 1, 15, 17, 17, 17, 15, 0, 0],  // d
    [0, 0, 14, 17, 31, 16, 14, 0, 0],  // e
    [6, 9, 8, 28, 8, 8, 8, 0, 0],      // f
    [0, 15, 17, 17, 15, 1, 14, 1, 14],  // g
    [16, 16, 30, 17, 17, 17, 17, 0, 0], // h
    [4, 0, 12, 4, 4, 4, 14, 0, 0],     // i
    [2, 0, 6, 2, 2, 18, 12, 18, 12],     // j
    [16, 16, 18, 20, 24, 20, 18, 0, 0], // k
    [12, 4, 4, 4, 4, 4, 14, 0, 0],     // l
    [0, 0, 26, 21, 21, 21, 21, 0, 0],  // m
    [0, 0, 30, 17, 17, 17, 17, 0, 0],  // n
    [0, 0, 14, 17, 17, 17, 14, 0, 0],  // o
    [0, 30, 17, 17, 30, 16, 16, 16, 16], // p
    [0, 15, 17, 17, 15, 1, 1, 1, 1],   // q
    [0, 0, 22, 24, 16, 16, 16, 0, 0],  // r
    [0, 0, 15, 16, 14, 1, 30, 0, 0],   // s
    [8, 8, 28, 8, 8, 9, 6, 0, 0],      // t
    [0, 0, 17, 17, 17, 19, 13, 0, 0],  // u
    [0, 0, 17, 17, 17, 10, 4, 0, 0],   // v
    [0, 0, 17, 17, 21, 21, 10, 0, 0],  // w
    [0, 0, 17, 10, 4, 10, 17, 0, 0],   // x
    [0, 17, 17, 17, 15, 1, 14, 1, 14],  // y
    [0, 0, 31, 2, 4, 8, 31, 0, 0],     // z
    [2, 4, 4, 8, 4, 4, 2, 0, 0],       // {
    [4, 4, 4, 4, 4, 4, 4, 0, 0],       // |
    [8, 4, 4, 2, 4, 4, 8, 0, 0],       // }
    [0, 0, 8, 21, 2, 0, 0, 0, 0],      // ~
];

/// Settings of one text source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSpec {
    pub text: String,
    pub color: [u8; 4],
    /// Pixel scale of one font pixel.
    pub size: u32,
    pub x: i32,
    pub y: i32,
}

impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: String::new(),
            color: [255, 255, 255, 255],
            size: 3,
            x: 0,
            y: 0,
        }
    }
}

impl TextSpec {
    pub fn from_settings(settings: &Data) -> Self {
        let d = Self::default();
        let text = settings.get_string("text").unwrap_or("").to_string();
        let color = settings
            .get_int("color")
            .map(|c| unpack_rgba(c as u32))
            .unwrap_or(d.color);
        let size = settings
            .get_int("size")
            .filter(|v| (1..=64).contains(v))
            .unwrap_or(d.size as i64) as u32;
        let x = settings
            .get_int("x")
            .map(|v| v.clamp(-100_000, 100_000) as i32)
            .unwrap_or(d.x);
        let y = settings
            .get_int("y")
            .map(|v| v.clamp(-100_000, 100_000) as i32)
            .unwrap_or(d.y);
        Self {
            text,
            color,
            size,
            x,
            y,
        }
    }
}

/// Build an RGBA bitmap of the text on a transparent background.
/// Glyph rows of `ch`: 5 columns by 9 rows, bit 4 (`0x10`) is the left
/// column of each row. Unknown characters return the space glyph. Also used
/// by the native UI to draw labels with the same built-in font.
pub fn glyph(ch: char) -> &'static [u8; 9] {
    let code = ch as u32;
    if (32..=126).contains(&code) {
        &FONT[(code - 32) as usize]
    } else {
        &FONT[0]
    }
}

pub fn render_text(spec: &TextSpec) -> Canvas {
    let scale = spec.size.max(1);
    let lines: Vec<&str> = spec.text.split('\n').collect();
    let cols = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let cell_w = 6 * scale as i32;
    let cell_h = 10 * scale as i32;
    let width = ((cols as i32) * cell_w).max(1) as u32;
    let height = ((lines.len() as i32) * cell_h).max(1) as u32;
    let mut canvas = Canvas::new(width, height);
    for (line_index, line) in lines.iter().enumerate() {
        let base_y = line_index as i32 * cell_h;
        for (char_index, ch) in line.chars().enumerate() {
            let code = ch as u32;
            let glyph = if (32..=126).contains(&code) {
                &FONT[(code - 32) as usize]
            } else {
                &FONT[0]
            };
            let base_x = char_index as i32 * cell_w;
            for (row, bits) in glyph.iter().enumerate() {
                if *bits == 0 {
                    continue;
                }
                for col in 0..5 {
                    if bits & (0x10 >> col) != 0 {
                        canvas.fill_rect(
                            base_x + col * scale as i32,
                            base_y + row as i32 * scale as i32,
                            scale as i32,
                            scale as i32,
                            spec.color,
                        );
                    }
                }
            }
        }
    }
    canvas
}

/// Text source. Implements `Source` (id `text_source`).
pub struct TextSource {
    spec: Mutex<TextSpec>,
    bitmap: Mutex<Option<Canvas>>,
}

impl TextSource {
    pub fn from_settings(settings: &Data) -> Self {
        let spec = TextSpec::from_settings(settings);
        let source = Self {
            bitmap: Mutex::new(None),
            spec: Mutex::new(spec),
        };
        source.rebuild();
        source
    }

    fn rebuild(&self) {
        let spec = self.spec.lock().unwrap().clone();
        *self.bitmap.lock().unwrap() = Some(render_text(&spec));
    }

    pub fn spec(&self) -> TextSpec {
        self.spec.lock().unwrap().clone()
    }

    /// Size of the text bitmap in pixels.
    pub fn bitmap_size(&self) -> Option<(u32, u32)> {
        self.bitmap
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| (c.width, c.height))
    }
}

impl Source for TextSource {
    fn id(&self) -> &'static str {
        "text_source"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("text", "Text", "");
        props.add_color("color", "Color", 0xFFFF_FFFF);
        props.add_int("size", "Size (pixel scale)", 3).set_range(1.0, 64.0);
        props
            .add_int("x", "Left (pixels)", 0)
            .set_range(-100_000.0, 100_000.0);
        props
            .add_int("y", "Top (pixels)", 0)
            .set_range(-100_000.0, 100_000.0);
        props
    }

    /// Change only the settings keys that are present; other values stay.
    fn update(&self, settings: &Data) {
        let mut spec = self.spec.lock().unwrap();
        let mut new_spec = spec.clone();
        if let Some(text) = settings.get_string("text") {
            new_spec.text = text.to_string();
        }
        if let Some(color) = settings.get_int("color") {
            new_spec.color = unpack_rgba(color as u32);
        }
        if let Some(size) = settings.get_int("size").filter(|v| (1..=64).contains(v)) {
            new_spec.size = size as u32;
        }
        if let Some(x) = settings.get_int("x") {
            new_spec.x = x.clamp(-100_000, 100_000) as i32;
        }
        if let Some(y) = settings.get_int("y") {
            new_spec.y = y.clamp(-100_000, 100_000) as i32;
        }
        if *spec != new_spec {
            *spec = new_spec;
            drop(spec);
            self.rebuild();
        }
    }

    fn video_render(&self, canvas: &mut Canvas, _time_ns: u64) {
        let spec = self.spec.lock().unwrap().clone();
        if let Some(bitmap) = self.bitmap.lock().unwrap().as_ref() {
            canvas.draw_at(bitmap, spec.x, spec.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    #[test]
    fn font_has_one_glyph_per_printable_ascii_char() {
        assert_eq!(FONT.len(), 95);
        // Every glyph other than space has at least one pixel.
        for (i, glyph) in FONT.iter().enumerate() {
            if i != 0 {
                assert!(glyph.iter().any(|row| *row != 0), "glyph {i} is empty");
            }
        }
        // Letter A: top row has two pixels at columns 1..4.
        assert_eq!(FONT[(b'A' - 32) as usize][0], 0b01110);
        assert_eq!(FONT[(b'A' - 32) as usize][3], 0b11111);
    }

    #[test]
    fn text_bitmap_has_glyph_pixels_on_transparent_background() {
        let spec = TextSpec {
            text: "A".into(),
            color: [255, 255, 255, 255],
            size: 2,
            x: 0,
            y: 0,
        };
        let bitmap = render_text(&spec);
        assert_eq!((bitmap.width, bitmap.height), (12, 20));
        // Top-left font pixel of A is column 1, row 0 → canvas (2, 0).
        assert_eq!(bitmap.pixel(2, 0), [255, 255, 255, 255]);
        assert_eq!(bitmap.pixel(0, 0), [0, 0, 0, 0]);
        // Middle bar row 3, columns 0..5 are filled.
        assert_eq!(bitmap.pixel(0, 7), [255, 255, 255, 255]);

        let two_lines = render_text(&TextSpec {
            text: "AB\nCD".into(),
            ..spec
        });
        assert_eq!((two_lines.width, two_lines.height), (24, 40));
        let empty = render_text(&TextSpec {
            text: String::new(),
            ..spec
        });
        assert_eq!(empty.width, 1);
        assert!(empty.pixels.iter().all(|b| *b == 0));
    }

    #[test]
    fn source_updates_text_and_draws_at_its_offset() {
        let src = TextSource::from_settings(&data! {
            "text" => "hi",
            "size" => 1i64,
            "x" => 2i64,
            "y" => 1i64,
            "color" => 0xFF0000FFu32,
        });
        assert_eq!(src.bitmap_size(), Some((12, 10)));
        let mut canvas = Canvas::new(20, 12);
        src.video_render(&mut canvas, 0);
        // Background is transparent: (0, 0) is untouched.
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
        // 'h' starts at bitmap column 0 with its stem at column 0, row 0.
        assert_eq!(canvas.pixel(2, 1), [255, 0, 0, 255]);

        src.update(&data! { "text" => "hii", "size" => 1i64, "x" => 0i64, "y" => 0i64 });
        assert_eq!(src.bitmap_size(), Some((18, 10)));
        let mut canvas2 = Canvas::new(20, 12);
        src.video_render(&mut canvas2, 0);
        assert_eq!(canvas2.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(src.properties().len(), 5);
    }
}
