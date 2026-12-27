//! Software framebuffer for the native UI.
//!
//! One flat `u32` array (`0x00RRGGBB`), filled with rectangles and the 5x7
//! bitmap font from `obs_capture::text::glyph`. No GPU and no font files:
//! the whole window is drawn on the CPU, which keeps the binary small and
//! works on low-end machines and without a display (screenshots).
//!
//! The colours follow OBS Studio's default "Yami" theme
//! (`frontend/data/themes/Yami.obt`).

use obs_capture::text::glyph;

/// Window background (Yami grey7).
pub const BG: u32 = 0x1d1f26;
/// Dock and panel background (grey6).
pub const PANEL: u32 = 0x272a33;
/// Dock and panel title bar (grey5).
pub const PANEL_TITLE: u32 = 0x323540;
/// Preview background, grooves and pressed faces (grey8).
pub const PANEL_DEEP: u32 = 0x13141a;
/// Selected list row (blue3).
pub const ROW_SEL: u32 = 0x284cb8;
/// Border of the selected list row (blue2).
pub const ROW_SEL_HI: u32 = 0x476bd7;
/// Hovered list row (grey4).
pub const ROW_HI: u32 = 0x3c404d;
/// Button and input face (grey4).
pub const BTN: u32 = 0x3c404d;
/// Hovered button (grey3).
pub const BTN_HI: u32 = 0x464b59;
/// Pressed button (grey7).
pub const BTN_DOWN: u32 = 0x1d1f26;
/// Disabled button (grey6).
pub const BTN_OFF: u32 = 0x272a33;
/// Active control button, like a running stream (primary, blue3).
pub const BTN_ACTIVE: u32 = 0x284cb8;
/// Dialog background (grey6).
pub const DIALOG: u32 = 0x272a33;
/// Dialog title bar (grey5).
pub const DIALOG_TITLE: u32 = 0x323540;
/// Text input background (grey4).
pub const INPUT: u32 = 0x3c404d;
/// Text input background while focused (grey7).
pub const INPUT_FOCUS: u32 = 0x1d1f26;
/// Main text (white1).
pub const TEXT: u32 = 0xffffff;
/// Secondary text (white5).
pub const MUTED: u32 = 0x969696;
/// Dim text for disabled controls.
pub const DISABLED: u32 = 0x6e737d;
/// Accent (focus ring, fader fill, highlight; blue2).
pub const ACCENT: u32 = 0x476bd7;
/// Live / record indicator (red2).
pub const RED: u32 = 0xe33b57;
/// Meter low / OK (green2).
pub const GREEN: u32 = 0x37d247;
/// Meter high / warning (yellow2).
pub const YELLOW: u32 = 0xe5af24;
/// Dim meter segment: nominal (green5).
pub const GREEN_DIM: u32 = 0x17641e;
/// Dim meter segment: warning (yellow5).
pub const YELLOW_DIM: u32 = 0x6e520d;
/// Dim meter segment: error (red5).
pub const RED_DIM: u32 = 0x7d1224;
/// Panel borders and separators (grey4).
pub const LINE: u32 = 0x3c404d;
/// Input border (grey1).
pub const INPUT_BORDER: u32 = 0x5b6273;
/// Preview letterbox (grey8).
pub const LETTERBOX: u32 = 0x13141a;
/// Error message text (red1).
pub const ERROR: u32 = 0xe85e75;

/// Keyboard modifiers held during an event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

/// Keys that are not printable characters (used for editing and dialogs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Backspace,
    Enter,
    Escape,
    Tab,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
}

/// A width x height framebuffer of `0x00RRGGBB` pixels.
pub struct Fb {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
}

/// Left/right inset of row `dist` (0 = edge row) of a rounded corner with
/// radius `r`. Used to cut the corners of buttons and list rows.
pub fn round_inset(dist: i32, r: i32) -> i32 {
    if r <= 0 || dist >= r {
        return 0;
    }
    let rr = r as f32;
    let d = rr - 0.5 - dist as f32;
    (rr - (rr * rr - d * d).max(0.0).sqrt()).round() as i32
}

impl Fb {
    pub fn new(w: u32, h: u32) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        Self {
            w,
            h,
            px: vec![BG; w as usize * h as usize],
        }
    }

    /// Filled rectangle, clipped to the framebuffer.
    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(0) as i64;
        let y0 = y.max(0) as i64;
        let x1 = (x as i64 + w as i64).min(self.w as i64);
        let y1 = (y as i64 + h as i64).min(self.h as i64);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let color = color & 0x00ff_ffff;
        let stride = self.w as usize;
        for row in y0..y1 {
            let start = row as usize * stride + x0 as usize;
            let end = row as usize * stride + x1 as usize;
            self.px[start..end].fill(color);
        }
    }

    /// Filled rectangle with rounded corners of radius `r`.
    pub fn fill_round(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        if r == 0 {
            self.fill(x, y, w, h, color);
            return;
        }
        for row in 0..h {
            let inset = round_inset(row, r).max(round_inset(h - 1 - row, r));
            self.fill(x + inset, y + row, w - inset * 2, 1, color);
        }
    }

    /// Filled circle of diameter `d` (drawn as a rounded square).
    pub fn dot(&mut self, x: i32, y: i32, d: i32, color: u32) {
        self.fill_round(x, y, d, d, d / 2, color);
    }

    /// 1 pixel rectangle outline.
    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill(x, y, w, 1, color);
        self.fill(x, y + h - 1, w, 1, color);
        self.fill(x, y, 1, h, color);
        self.fill(x + w - 1, y, 1, h, color);
    }

    /// Mix `color` over the pixels with the given `alpha` (0..=255).
    pub fn blend(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: u8) {
        let x0 = x.max(0) as i64;
        let y0 = y.max(0) as i64;
        let x1 = (x as i64 + w as i64).min(self.w as i64);
        let y1 = (y as i64 + h as i64).min(self.h as i64);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let a = alpha as u32;
        let inv = 255 - a;
        let sr = (color >> 16) & 0xff;
        let sg = (color >> 8) & 0xff;
        let sb = color & 0xff;
        let stride = self.w as usize;
        for row in y0..y1 {
            for col in x0..x1 {
                let i = row as usize * stride + col as usize;
                let d = self.px[i];
                let r = ((d >> 16) & 0xff) * inv / 255 + sr * a / 255;
                let g = ((d >> 8) & 0xff) * inv / 255 + sg * a / 255;
                let b = (d & 0xff) * inv / 255 + sb * a / 255;
                self.px[i] = (r << 16) | (g << 8) | b;
            }
        }
    }

    /// Pixel width of `text` at the given font pixel scale.
    pub fn text_w(text: &str, scale: u32) -> i32 {
        text.chars().count() as i32 * 6 * scale.max(1) as i32
    }

    /// Draw `text` with the top-left corner at `(x, y)`.
    pub fn text(&mut self, x: i32, y: i32, text: &str, color: u32, scale: u32) {
        let max_x = self.w as i32;
        self.text_clip(x, y, text, color, scale, max_x);
    }

    /// Draw `text`, stopping before column `max_x` (clipped on the right).
    pub fn text_clip(&mut self, x: i32, y: i32, text: &str, color: u32, scale: u32, max_x: i32) {
        let scale = scale.max(1) as i32;
        let cell = 6 * scale;
        for (i, ch) in text.chars().enumerate() {
            let gx = x + i as i32 * cell;
            if gx >= max_x {
                break;
            }
            let bits = glyph(ch);
            for (row, bits) in bits.iter().enumerate() {
                if *bits == 0 {
                    continue;
                }
                for col in 0..5 {
                    if bits & (0x10 >> col) != 0 {
                        let px = gx + col * scale;
                        if px < max_x {
                            self.fill(px, y + row as i32 * scale, scale, scale, color);
                        }
                    }
                }
            }
        }
    }

    /// Draw `text` centered inside `[x, x + w)` (clipped to `w`).
    pub fn text_center(&mut self, x: i32, y: i32, w: i32, text: &str, color: u32, scale: u32) {
        let tw = Self::text_w(text, scale);
        let tx = (x + (w - tw) / 2).max(x);
        self.text_clip(tx, y, text, color, scale, x + w);
    }

    /// Blit RGBA pixels (`rw * rh * 4` bytes) at `(x, y)`; no scaling.
    pub fn blit_rgba(&mut self, x: i32, y: i32, rw: u32, rh: u32, rgba: &[u8]) {
        let rw = rw as i32;
        let rh = rh as i32;
        if rw <= 0 || rh <= 0 || rgba.len() < (rw * rh * 4) as usize {
            return;
        }
        let stride = self.w as i32;
        for row in 0..rh {
            let dy = y + row;
            if dy < 0 || dy >= self.h as i32 {
                continue;
            }
            for col in 0..rw {
                let dx = x + col;
                if dx < 0 || dx >= stride {
                    continue;
                }
                let si = ((row * rw + col) * 4) as usize;
                let d = ((rgba[si] as u32) << 16) | ((rgba[si + 1] as u32) << 8) | rgba[si + 2] as u32;
                self.px[dy as usize * stride as usize + dx as usize] = d;
            }
        }
    }

    /// Copy the pixels out as RGBA bytes (for PNG screenshots).
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for &p in &self.px {
            out.push(((p >> 16) & 0xff) as u8);
            out.push(((p >> 8) & 0xff) as u8);
            out.push((p & 0xff) as u8);
            out.push(255);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_frame_and_clip_stay_inside_the_buffer() {
        let mut fb = Fb::new(10, 8);
        fb.fill(-4, -4, 6, 6, 0x00ff00);
        assert_eq!(fb.px[0], 0x00ff00);
        assert_eq!(fb.px[1 * 10 + 1], 0x00ff00);
        // Outside the clipped fill the background stays.
        assert_eq!(fb.px[2 * 10 + 2], BG);
        fb.fill(8, 6, 10, 10, 0x00ff00);
        assert_eq!(fb.px[7 * 10 + 9], 0x00ff00);
        assert_eq!(*fb.px.last().unwrap(), 0x00ff00);
        fb.frame(0, 0, 4, 3, 0x0000ff);
        assert_eq!(fb.px[0], 0x0000ff);
        assert_eq!(fb.px[3], 0x0000ff);
        assert_eq!(fb.px[2 * 10 + 3], 0x0000ff);
    }

    #[test]
    fn rounded_rects_cut_the_corners_only() {
        let mut fb = Fb::new(12, 12);
        fb.fill(0, 0, 12, 12, BG);
        fb.fill_round(0, 0, 12, 12, 4, 0xffffff);
        // Corner pixels are cut, the center and edge middles are filled.
        assert_eq!(fb.px[0], BG);
        assert_eq!(fb.px[11], BG);
        assert_eq!(fb.px[11 * 12], BG);
        assert_eq!(fb.px[11 * 12 + 11], BG);
        assert_eq!(fb.px[6 * 12 + 6], 0xffffff);
        assert_eq!(fb.px[0 * 12 + 6], 0xffffff);
        assert_eq!(fb.px[6 * 12 + 0], 0xffffff);
        // A zero radius is a plain rectangle.
        let mut sq = Fb::new(6, 6);
        sq.fill_round(0, 0, 6, 6, 0, 0x123456);
        assert_eq!(sq.px[0], 0x123456);
    }

    #[test]
    fn text_draws_glyph_pixels_and_clips_at_max_x() {
        let mut fb = Fb::new(40, 16);
        fb.text(0, 0, "A", 0xffffff, 1);
        // Top row of A has pixels at columns 1..4.
        assert_eq!(fb.px[1], 0xffffff);
        assert_eq!(fb.px[6], BG);
        let mut clipped = Fb::new(6, 8);
        clipped.text_clip(0, 0, "AB", 0xffffff, 1, 6);
        assert_eq!(clipped.px[1], 0xffffff);
        assert_eq!(Fb::text_w("abc", 2), 36);
    }
}
