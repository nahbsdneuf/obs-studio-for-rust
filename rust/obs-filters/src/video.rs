//! Video filters: chroma key, color correction, crop, scale and mask.
//!
//! Each filter changes the RGBA layer picture of a scene item in place. The
//! per-pixel loops are simple and stay in one pass, so they are fast on
//! low-end CPUs. Pure black transparent pixels (alpha 0) are skipped.

use crate::unpack_rgba;
use obs_capture::{ffmpeg_bin, ffprobe_bin, load_image};
use obs_core::prelude::*;
use std::sync::Mutex;

/// Chroma key: make pixels close to one color transparent, counterpart of
/// `plugins/obs-filters/chroma-key-filter.c`.
///
/// Settings: `color` (`0xRRGGBBAA`, default green `0x00FF00FF`),
/// `similarity` (0..=1, default 0.10: colors closer than this become fully
/// transparent), `smoothness` (0..=1, default 0.08: colors a little further
/// away fade from transparent to opaque).
pub struct ChromaKeyFilter {
    params: Mutex<ChromaKeyParams>,
}

#[derive(Debug, Clone, Copy)]
struct ChromaKeyParams {
    key: [f32; 3],
    similarity: f32,
    smoothness: f32,
}

impl ChromaKeyFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let filter = Self {
            params: Mutex::new(ChromaKeyParams {
                key: [0.0, 255.0, 0.0],
                similarity: 0.10,
                smoothness: 0.08,
            }),
        };
        filter.apply_settings(settings);
        filter
    }

    fn apply_settings(&self, settings: &Data) {
        let mut params = self.params.lock().unwrap();
        if let Some(color) = settings.get_int("color") {
            let [r, g, b, _] = unpack_rgba(color as u32);
            params.key = [r as f32, g as f32, b as f32];
        }
        if let Some(similarity) = settings.get_float("similarity") {
            params.similarity = similarity.clamp(0.0, 1.0) as f32;
        }
        if let Some(smoothness) = settings.get_float("smoothness") {
            params.smoothness = smoothness.clamp(0.0, 1.0) as f32;
        }
    }

    /// Alpha multiplier (0..=1) for one RGB color.
    fn alpha_for(&self, params: &ChromaKeyParams, r: f32, g: f32, b: f32) -> f32 {
        let d = (r - params.key[0])
            .abs()
            .max((g - params.key[1]).abs())
            .max((b - params.key[2]).abs())
            / 255.0;
        if d <= params.similarity {
            0.0
        } else if params.smoothness > 0.0 && d < params.similarity + params.smoothness {
            (d - params.similarity) / params.smoothness
        } else {
            1.0
        }
    }
}

impl Filter for ChromaKeyFilter {
    fn id(&self) -> &'static str {
        "chroma_key"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_color("color", "Key color", 0x00FF_00FF);
        props
            .add_float("similarity", "Similarity", 0.10)
            .set_range(0.0, 1.0)
            .set_step(0.01);
        props
            .add_float("smoothness", "Smoothness", 0.08)
            .set_range(0.0, 1.0)
            .set_step(0.01);
        props
    }

    fn update(&self, settings: &Data) {
        self.apply_settings(settings);
    }

    fn video(&self, canvas: &mut Canvas, _time_ns: u64) {
        let params = *self.params.lock().unwrap();
        for px in canvas.pixels.chunks_exact_mut(4) {
            let alpha = px[3];
            if alpha == 0 {
                continue;
            }
            let factor = self.alpha_for(&params, px[0] as f32, px[1] as f32, px[2] as f32);
            if factor >= 1.0 {
                continue;
            }
            let new_alpha = (alpha as f32 * factor).round() as u8;
            if new_alpha == 0 {
                px.copy_from_slice(&[0, 0, 0, 0]);
            } else {
                px[3] = new_alpha;
            }
        }
    }
}

/// Color correction: brightness, contrast and saturation, counterpart of
/// `color-correction-filter.c`.
///
/// Settings: `brightness` (-1..=1, default 0), `contrast` (0..=4, default 1),
/// `saturation` (0..=4, default 1; 0 = gray). Brightness and contrast use a
/// 256-entry lookup table, so each pixel costs one table read per channel.
pub struct ColorCorrectionFilter {
    params: Mutex<ColorParams>,
}

struct ColorParams {
    lut: [u8; 256],
    brightness: f32,
    contrast: f32,
    saturation: f32,
    identity: bool,
}

impl ColorParams {
    fn new(brightness: f32, contrast: f32, saturation: f32) -> Self {
        let mut lut = [0u8; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            let v = (i as f32 / 255.0 - 0.5) * contrast + 0.5 + brightness;
            *slot = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        Self {
            lut,
            brightness,
            contrast,
            saturation,
            identity: (brightness.abs() < 1e-6)
                && (contrast - 1.0).abs() < 1e-6
                && (saturation - 1.0).abs() < 1e-6,
        }
    }
}

impl ColorCorrectionFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let filter = Self {
            params: Mutex::new(ColorParams::new(0.0, 1.0, 1.0)),
        };
        filter.apply_settings(settings);
        filter
    }

    /// Read the settings. Missing keys keep the current value.
    fn apply_settings(&self, settings: &Data) {
        let mut params = self.params.lock().unwrap();
        let brightness = settings
            .get_float("brightness")
            .map(|v| v.clamp(-1.0, 1.0) as f32)
            .unwrap_or(params.brightness);
        let contrast = settings
            .get_float("contrast")
            .map(|v| v.clamp(0.0, 4.0) as f32)
            .unwrap_or(params.contrast);
        let saturation = settings
            .get_float("saturation")
            .map(|v| v.clamp(0.0, 4.0) as f32)
            .unwrap_or(params.saturation);
        *params = ColorParams::new(brightness, contrast, saturation);
    }
}

impl Filter for ColorCorrectionFilter {
    fn id(&self) -> &'static str {
        "color_correction"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props
            .add_float("brightness", "Brightness (-1..1)", 0.0)
            .set_range(-1.0, 1.0)
            .set_step(0.01);
        props
            .add_float("contrast", "Contrast (1 = unchanged)", 1.0)
            .set_range(0.0, 4.0)
            .set_step(0.01);
        props
            .add_float("saturation", "Saturation (1 = unchanged, 0 = gray)", 1.0)
            .set_range(0.0, 4.0)
            .set_step(0.01);
        props
    }

    fn update(&self, settings: &Data) {
        self.apply_settings(settings);
    }

    fn video(&self, canvas: &mut Canvas, _time_ns: u64) {
        let params = self.params.lock().unwrap();
        if params.identity {
            return;
        }
        let lut = &params.lut;
        let saturation = params.saturation;
        for px in canvas.pixels.chunks_exact_mut(4) {
            if px[3] == 0 {
                continue;
            }
            let r = lut[px[0] as usize] as f32;
            let g = lut[px[1] as usize] as f32;
            let b = lut[px[2] as usize] as f32;
            if (saturation - 1.0).abs() > 1e-6 {
                let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                px[0] = (luma + (r - luma) * saturation).clamp(0.0, 255.0).round() as u8;
                px[1] = (luma + (g - luma) * saturation).clamp(0.0, 255.0).round() as u8;
                px[2] = (luma + (b - luma) * saturation).clamp(0.0, 255.0).round() as u8;
            } else {
                px[0] = r as u8;
                px[1] = g as u8;
                px[2] = b as u8;
            }
        }
    }
}

/// Crop filter: hide margins of the picture (set them transparent).
///
/// Settings: `left`, `top`, `right`, `bottom` in pixels (default 0). Pixels
/// outside the kept rectangle become transparent black.
pub struct CropFilter {
    params: Mutex<[u32; 4]>,
}

impl CropFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let parse = |key: &str| {
            settings
                .get_int(key)
                .map(|v| v.clamp(0, 16_384) as u32)
                .unwrap_or(0)
        };
        Self {
            params: Mutex::new([
                parse("left"),
                parse("top"),
                parse("right"),
                parse("bottom"),
            ]),
        }
    }
}

impl Filter for CropFilter {
    fn id(&self) -> &'static str {
        "crop"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        for (key, name) in [
            ("left", "Left"),
            ("top", "Top"),
            ("right", "Right"),
            ("bottom", "Bottom"),
        ] {
            props.add_int(key, name, 0).set_range(0.0, 16_384.0);
        }
        props
    }

    fn update(&self, settings: &Data) {
        let mut params = self.params.lock().unwrap();
        for (i, key) in ["left", "top", "right", "bottom"].iter().enumerate() {
            if let Some(v) = settings.get_int(key) {
                params[i] = v.clamp(0, 16_384) as u32;
            }
        }
    }

    fn video(&self, canvas: &mut Canvas, _time_ns: u64) {
        let [left, top, right, bottom] = *self.params.lock().unwrap();
        if left == 0 && top == 0 && right == 0 && bottom == 0 {
            return;
        }
        let w = canvas.width;
        let h = canvas.height;
        let row_bytes = w as usize * 4;
        let x0 = left.min(w) as usize * 4;
        let x1 = w.saturating_sub(right).max(left.min(w)) as usize * 4;
        let x1 = x1.min(row_bytes);
        for y in 0..h {
            let start = y as usize * row_bytes;
            let row = &mut canvas.pixels[start..start + row_bytes];
            if y < top || y >= h.saturating_sub(bottom) || x1 <= x0 {
                row.fill(0);
            } else {
                row[..x0].fill(0);
                row[x1..].fill(0);
            }
        }
    }
}

/// Scale filter: scale the picture around the center of the canvas.
///
/// Settings: `scale` (0.01..=8, default 1). A value below 1 shrinks the
/// picture and leaves transparent space around it; above 1 zooms in and
/// clips the edges.
pub struct ScaleFilter {
    scale: Mutex<f32>,
}

impl ScaleFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let scale = settings
            .get_float("scale")
            .map(|v| v.clamp(0.01, 8.0) as f32)
            .unwrap_or(1.0);
        Self {
            scale: Mutex::new(scale),
        }
    }
}

impl Filter for ScaleFilter {
    fn id(&self) -> &'static str {
        "scale"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props
            .add_float("scale", "Scale", 1.0)
            .set_range(0.01, 8.0)
            .set_step(0.01);
        props
    }

    fn update(&self, settings: &Data) {
        if let Some(scale) = settings.get_float("scale") {
            *self.scale.lock().unwrap() = scale.clamp(0.01, 8.0) as f32;
        }
    }

    fn video(&self, canvas: &mut Canvas, _time_ns: u64) {
        let scale = *self.scale.lock().unwrap();
        if (scale - 1.0).abs() < 1e-6 || canvas.width == 0 || canvas.height == 0 {
            return;
        }
        let mut out = Canvas::new(canvas.width, canvas.height);
        out.draw_transformed(canvas, &Transform::default().with_scale(scale, scale), 1.0);
        *canvas = out;
    }
}

/// Image mask filter: show the picture only where the mask image is
/// bright, and hide it where the mask is dark. The mask image is decoded
/// once with `ffmpeg` and sampled nearest-neighbour on every frame.
///
/// Settings: `file` (mask image path), `width` and `height` (optional size
/// to load the mask at), `invert` (bool, default false: black keeps the
/// picture and white hides it).
///
/// The mask is a filter, not a per-filter mask of other filters.
pub struct MaskFilter {
    spec: Mutex<MaskSpec>,
    mask: Mutex<Option<Canvas>>,
    error: Mutex<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MaskSpec {
    file: String,
    size: Option<(u32, u32)>,
    invert: bool,
}

impl MaskSpec {
    fn from_settings(settings: &Data) -> Self {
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
        Self {
            file,
            size,
            invert: settings.get_bool("invert").unwrap_or(false),
        }
    }
}

impl MaskFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let filter = Self {
            spec: Mutex::new(MaskSpec::from_settings(settings)),
            mask: Mutex::new(None),
            error: Mutex::new(None),
        };
        filter.reload();
        filter
    }

    fn reload(&self) {
        let spec = self.spec.lock().unwrap().clone();
        if spec.file.is_empty() {
            *self.mask.lock().unwrap() = None;
            *self.error.lock().unwrap() = Some("mask needs a \"file\" setting".to_string());
            return;
        }
        match load_image(&ffmpeg_bin(None), &ffprobe_bin(None), &spec.file, spec.size) {
            Ok(canvas) => {
                *self.mask.lock().unwrap() = Some(canvas);
                *self.error.lock().unwrap() = None;
            }
            Err(msg) => {
                obs_core::log_error!("obs-filters", "mask: {msg}");
                *self.mask.lock().unwrap() = None;
                *self.error.lock().unwrap() = Some(msg);
            }
        }
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
}

impl Filter for MaskFilter {
    fn id(&self) -> &'static str {
        "mask"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("file", "Mask image (white = show, black = hide)", "");
        props.add_bool("invert", "Invert mask", false);
        props
            .add_int("width", "Mask width (0 = image size)", 0)
            .set_range(0.0, 16_384.0);
        props
            .add_int("height", "Mask height (0 = image size)", 0)
            .set_range(0.0, 16_384.0);
        props
    }

    fn update(&self, settings: &Data) {
        let new_spec = MaskSpec::from_settings(settings);
        let mut spec = self.spec.lock().unwrap();
        if *spec != new_spec {
            *spec = new_spec;
            drop(spec);
            self.reload();
        }
    }

    fn video(&self, canvas: &mut Canvas, _time_ns: u64) {
        let mask = self.mask.lock().unwrap();
        let Some(mask) = mask.as_ref() else {
            return;
        };
        let invert = self.spec.lock().unwrap().invert;
        let cw = canvas.width as usize;
        let ch = canvas.height as usize;
        let mw = mask.width as usize;
        let mh = mask.height as usize;
        if cw == 0 || ch == 0 || mw == 0 || mh == 0 {
            return;
        }
        let mut column = vec![0usize; cw];
        for (x, slot) in column.iter_mut().enumerate() {
            *slot = (x * mw / cw) * 4;
        }
        for y in 0..ch {
            let my = y * mh / ch;
            let mask_row = &mask.pixels[my * mw * 4..(my + 1) * mw * 4];
            let row = &mut canvas.pixels[y * cw * 4..(y + 1) * cw * 4];
            for (x, &mx) in column.iter().enumerate() {
                let px = &mut row[x * 4..x * 4 + 4];
                if px[3] == 0 {
                    continue;
                }
                // Brightness of the mask pixel, 0..=255 (Rec. 601 luma).
                let mut luma = ((mask_row[mx] as u32 * 77
                    + mask_row[mx + 1] as u32 * 150
                    + mask_row[mx + 2] as u32 * 29)
                    >> 8) as u8;
                if invert {
                    luma = 255 - luma;
                }
                if luma == 255 {
                    continue;
                }
                if luma == 0 {
                    px.copy_from_slice(&[0, 0, 0, 0]);
                    continue;
                }
                let alpha = (px[3] as u32 * luma as u32 / 255) as u8;
                if alpha == 0 {
                    px.copy_from_slice(&[0, 0, 0, 0]);
                } else {
                    px[3] = alpha;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    fn canvas_with(colors: &[[u8; 4]]) -> Canvas {
        let mut canvas = Canvas::new(colors.len() as u32, 1);
        for (i, c) in colors.iter().enumerate() {
            canvas.pixels[i * 4..i * 4 + 4].copy_from_slice(c);
        }
        canvas
    }

    #[test]
    fn chroma_key_makes_the_key_color_transparent() {
        let filter = ChromaKeyFilter::from_settings(&data! {
            "color" => 0x00FF00FFu32,
            "similarity" => 0.10f64,
            "smoothness" => 0.08f64,
        });
        let mut canvas = canvas_with(&[
            [0, 255, 0, 255],     // pure key color -> transparent
            [255, 0, 0, 255],     // far away -> opaque
            [10, 240, 10, 255],   // distance 15/255 = 0.059 < 0.10 -> transparent
            [60, 200, 60, 255],   // distance 55/255 = 0.216 -> opaque
            [0, 0, 0, 0],         // already transparent
        ]);
        filter.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(1, 0), [255, 0, 0, 255]);
        assert_eq!(canvas.pixel(2, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(3, 0), [60, 200, 60, 255]);
        assert_eq!(canvas.pixel(4, 0), [0, 0, 0, 0]);

        // Smoothness gives partial alpha in the fade zone:
        // color (0, 221, 0): distance 34/255 = 0.133, between 0.10 and 0.18.
        let mut canvas = canvas_with(&[[0, 221, 0, 255]]);
        filter.video(&mut canvas, 0);
        let alpha = canvas.pixel(0, 0)[3];
        assert!(alpha > 40 && alpha < 120, "soft alpha {alpha}");
        assert_eq!(canvas.pixel(0, 0)[1], 221);

        // Update changes the key color.
        let filter = ChromaKeyFilter::from_settings(&data! { "color" => 0xFF0000FFu32 });
        let mut canvas = canvas_with(&[[255, 0, 0, 255], [0, 0, 255, 255]]);
        filter.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(1, 0), [0, 0, 255, 255]);
        assert_eq!(filter.properties().len(), 3);
    }

    #[test]
    fn color_correction_brightness_contrast_saturation() {
        let mut canvas = Canvas::new(3, 1);
        canvas.pixels.copy_from_slice(&[
            100, 100, 100, 255, 200, 100, 50, 255, 0, 0, 0, 0,
        ]);
        // Identity leaves the picture alone.
        let identity = ColorCorrectionFilter::from_settings(&Data::new());
        identity.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [100, 100, 100, 255]);

        // Brightness +0.1 adds about 25.5 to each channel.
        let bright = ColorCorrectionFilter::from_settings(&data! { "brightness" => 0.1f64 });
        bright.video(&mut canvas, 0);
        assert!((canvas.pixel(0, 0)[0] as i32 - 126).abs() <= 1);
        assert_eq!(canvas.pixel(2, 0), [0, 0, 0, 0]);

        // Contrast 2 doubles the distance from mid gray (128).
        let mut canvas = Canvas::new(1, 1);
        canvas.pixels.copy_from_slice(&[160, 160, 160, 255]);
        let contrast = ColorCorrectionFilter::from_settings(&data! { "contrast" => 2.0f64 });
        contrast.video(&mut canvas, 0);
        let expected = (((160.0f32 / 255.0 - 0.5) * 2.0 + 0.5) * 255.0).round() as u8;
        assert_eq!(canvas.pixel(0, 0)[0], expected);

        // Saturation 0 turns colors to gray (luma).
        let mut canvas = canvas_with(&[[200, 100, 50, 255]]);
        let gray = ColorCorrectionFilter::from_settings(&data! { "saturation" => 0.0f64 });
        gray.video(&mut canvas, 0);
        let p = canvas.pixel(0, 0);
        assert_eq!(p[0], p[1]);
        assert_eq!(p[1], p[2]);
        let luma = (0.299f32 * 200.0 + 0.587 * 100.0 + 0.114 * 50.0).round() as u8;
        assert!((p[0] as i32 - luma as i32).abs() <= 1);
        assert_eq!(p[3], 255);

        // Update replaces the values.
        let filter = ColorCorrectionFilter::from_settings(&Data::new());
        filter.update(&data! { "brightness" => -0.5f64 });
        let mut canvas = canvas_with(&[[128, 128, 128, 255]]);
        filter.video(&mut canvas, 0);
        assert!(canvas.pixel(0, 0)[0] < 10);
        assert_eq!(filter.properties().len(), 3);
    }

    #[test]
    fn crop_hides_margins_and_scale_shrinks_around_center() {
        let mut canvas = Canvas::new(4, 4);
        canvas.clear([10, 20, 30, 255]);
        let crop = CropFilter::from_settings(&data! {
            "left" => 1i64, "top" => 1i64, "right" => 1i64, "bottom" => 1i64,
        });
        crop.video(&mut canvas, 0);
        // Only the 2x2 center stays.
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(1, 1), [10, 20, 30, 255]);
        assert_eq!(canvas.pixel(2, 2), [10, 20, 30, 255]);
        assert_eq!(canvas.pixel(3, 3), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(1, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(0, 1), [0, 0, 0, 0]);

        // A crop wider than the canvas hides everything, without a panic.
        let mut tiny = Canvas::new(2, 2);
        tiny.clear([1, 2, 3, 255]);
        let big = CropFilter::from_settings(&data! { "left" => 100i64 });
        big.video(&mut tiny, 0);
        assert!(tiny.pixels.iter().all(|b| *b == 0));

        // Scale 0.5 shrinks a 4x4 picture to the center 2x2.
        let mut canvas = Canvas::new(4, 4);
        canvas.clear([200, 0, 0, 255]);
        let scale = ScaleFilter::from_settings(&data! { "scale" => 0.5f64 });
        scale.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(1, 1)[0], 200);
        assert_eq!(canvas.pixel(2, 2)[0], 200);
        assert_eq!(canvas.pixel(3, 3), [0, 0, 0, 0]);
        // Scale 1.0 is a no-op.
        let mut same = Canvas::new(2, 2);
        same.clear([5, 6, 7, 255]);
        ScaleFilter::from_settings(&data! { "scale" => 1.0f64 }).video(&mut same, 0);
        assert_eq!(same.pixel(0, 0), [5, 6, 7, 255]);
    }

    #[test]
    fn mask_without_a_file_leaves_the_picture_alone() {
        let filter = MaskFilter::from_settings(&Data::new());
        assert!(filter.error().unwrap().contains("file"));
        let mut canvas = canvas_with(&[[10, 20, 30, 255]]);
        filter.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [10, 20, 30, 255]);
        assert_eq!(filter.properties().len(), 4);
    }

    #[test]
    fn mask_multiplies_alpha_by_mask_brightness() {
        // Build the filter with a ready mask canvas, no ffmpeg needed.
        let filter = MaskFilter {
            spec: Mutex::new(MaskSpec {
                file: "memory".to_string(),
                size: None,
                invert: false,
            }),
            mask: Mutex::new(Some(canvas_with(&[
                [255, 255, 255, 255],
                [128, 128, 128, 255],
                [0, 0, 0, 255],
            ]))),
            error: Mutex::new(None),
        };
        let mut canvas = canvas_with(&[
            [200, 100, 50, 255],
            [200, 100, 50, 255],
            [200, 100, 50, 255],
        ]);
        filter.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [200, 100, 50, 255]);
        let mid = canvas.pixel(1, 0);
        assert_eq!(mid[3], 128);
        assert_eq!(mid[0], 200);
        assert_eq!(canvas.pixel(2, 0), [0, 0, 0, 0]);

        // Invert swaps bright and dark.
        filter.update(&data! { "file" => "memory", "invert" => true });
        let mut canvas = canvas_with(&[[10, 20, 30, 255], [10, 20, 30, 255]]);
        // The update keeps no loaded mask for `memory`; put the 2-pixel
        // white/black mask back to check the inverted maths.
        *filter.mask.lock().unwrap() = Some(canvas_with(&[
            [255, 255, 255, 255],
            [0, 0, 0, 255],
        ]));
        filter.video(&mut canvas, 0);
        assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(canvas.pixel(1, 0), [10, 20, 30, 255]);
    }
}
