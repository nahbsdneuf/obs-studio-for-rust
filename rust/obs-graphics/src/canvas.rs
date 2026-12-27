//! Software RGBA canvas. Sources draw into a `Canvas`; scenes composite them.

use crate::math::Vec2;
use crate::transform::Transform;

/// A width x height RGBA8 image with straight alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize * height as usize) * 4],
        }
    }

    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        (pixels.len() == width as usize * height as usize * 4).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Fill the whole canvas with one color.
    pub fn clear(&mut self, rgba: [u8; 4]) {
        for px in self.pixels.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
    }

    /// Fill a rectangle with one color, alpha blended over the current pixels.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: [u8; 4]) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let src = [rgba[0] as f32, rgba[1] as f32, rgba[2] as f32, rgba[3] as f32];
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px as u32, py as u32, src, 1.0);
            }
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y.min(self.height - 1) * self.width + x.min(self.width - 1)) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// Draw `src` onto this canvas using `transform` and an extra `alpha`
    /// multiplier (0..=1). Scaling, rotation and crop use bilinear sampling.
    pub fn draw_transformed(&mut self, src: &Canvas, transform: &Transform, alpha: f32) {
        if alpha <= 0.0 || src.width == 0 || src.height == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        // Fast path for low-end CPUs: axis-aligned opaque items use nearest
        // sampling and integer blending instead of floating point bilinear
        // math per pixel.
        if alpha >= 1.0 && transform.rotation_deg.abs() < 1e-6 && transform.crop.is_zero() {
            self.draw_axis_aligned(src, transform);
            return;
        }

        let center = Vec2::new(src.width as f32 * 0.5, src.height as f32 * 0.5);
        let crop = transform.crop;
        let x0 = (crop.left.max(0) as f32).min(src.width as f32);
        let y0 = (crop.top.max(0) as f32).min(src.height as f32);
        let x1 = (src.width as f32 - crop.right.max(0) as f32).max(x0);
        let y1 = (src.height as f32 - crop.bottom.max(0) as f32).max(y0);
        if x1 <= x0 || y1 <= y0 {
            return;
        }

        // Bounding box of the transformed source region in output space.
        let corners = [
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for corner in corners {
            let d = transform.map_to_dest(center, corner);
            min_x = min_x.min(d.x);
            min_y = min_y.min(d.y);
            max_x = max_x.max(d.x);
            max_y = max_y.max(d.y);
        }
        let px0 = min_x.floor().max(0.0) as i32;
        let py0 = min_y.floor().max(0.0) as i32;
        let px1 = max_x.ceil().min(self.width as f32) as i32;
        let py1 = max_y.ceil().min(self.height as f32) as i32;

        for py in py0..py1 {
            for px in px0..px1 {
                let dest = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                let q = transform.map_from_dest(center, dest);
                if q.x < x0 || q.x >= x1 || q.y < y0 || q.y >= y1 {
                    continue;
                }
                // Source pixel centers sit at +0.5.
                let sample = src.sample_bilinear(q.x - 0.5, q.y - 0.5, x0, y0, x1, y1);
                self.blend_pixel(px as u32, py as u32, sample, alpha);
            }
        }
    }

    /// Copy `src` onto this canvas with its top-left corner at (`x`, `y`).
    /// The image is clipped at the canvas edge. Opaque pixels are copied,
    /// other pixels are alpha blended with integer math.
    pub fn draw_at(&mut self, src: &Canvas, x: i32, y: i32) {
        if src.width == 0 || src.height == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let sx0 = (-x).max(0) as u32;
        let sy0 = (-y).max(0) as u32;
        let dx0 = x.max(0) as u32;
        let dy0 = y.max(0) as u32;
        let w = src
            .width
            .saturating_sub(sx0)
            .min(self.width.saturating_sub(dx0));
        let h = src
            .height
            .saturating_sub(sy0)
            .min(self.height.saturating_sub(dy0));
        if w == 0 || h == 0 {
            return;
        }
        let src_stride = src.width as usize * 4;
        let dst_stride = self.width as usize * 4;
        let row_bytes = w as usize * 4;
        for row in 0..h as usize {
            let s_start = (sy0 as usize + row) * src_stride + sx0 as usize * 4;
            let d_start = (dy0 as usize + row) * dst_stride + dx0 as usize * 4;
            let s_row = &src.pixels[s_start..s_start + row_bytes];
            let d_row = &mut self.pixels[d_start..d_start + row_bytes];
            for (sp, dp) in s_row.chunks_exact(4).zip(d_row.chunks_exact_mut(4)) {
                let sa = sp[3];
                if sa == 255 {
                    dp.copy_from_slice(sp);
                } else if sa != 0 {
                    blend_u8(dp, sp, sa);
                }
            }
        }
    }

    /// Blit a source with no rotation and no crop. Each output pixel takes
    /// the nearest source pixel. Opaque pixels are copied as 4 bytes.
    fn draw_axis_aligned(&mut self, src: &Canvas, transform: &Transform) {
        let sw = src.width as i32;
        let sh = src.height as i32;
        let cx = src.width as f32 * 0.5;
        let cy = src.height as f32 * 0.5;
        let sx = if transform.scale.x.abs() > 1e-6 {
            transform.scale.x
        } else {
            1e-6
        };
        let sy = if transform.scale.y.abs() > 1e-6 {
            transform.scale.y
        } else {
            1e-6
        };
        let left = cx + (0.0 - cx) * sx + transform.pos.x;
        let right = cx + (sw as f32 - cx) * sx + transform.pos.x;
        let top = cy + (0.0 - cy) * sy + transform.pos.y;
        let bottom = cy + (sh as f32 - cy) * sy + transform.pos.y;
        let px0 = left.min(right).floor().max(0.0) as i32;
        let py0 = top.min(bottom).floor().max(0.0) as i32;
        let px1 = left.max(right).ceil().min(self.width as f32) as i32;
        let py1 = top.max(bottom).ceil().min(self.height as f32) as i32;
        if px1 <= px0 || py1 <= py0 {
            return;
        }
        let inv_sx = 1.0 / sx;
        let inv_sy = 1.0 / sy;
        let src_stride = src.width as usize * 4;
        let dst_stride = self.width as usize * 4;
        for py in py0..py1 {
            let qy = cy + ((py as f32 + 0.5) - cy - transform.pos.y) * inv_sy;
            let iy = qy.floor() as i32;
            if iy < 0 || iy >= sh {
                continue;
            }
            let s_start = iy as usize * src_stride;
            let src_row = &src.pixels[s_start..s_start + src_stride];
            let d_start = py as usize * dst_stride;
            let dst_row = &mut self.pixels[d_start..d_start + dst_stride];
            let mut qx = cx + ((px0 as f32 + 0.5) - cx - transform.pos.x) * inv_sx;
            for px in px0..px1 {
                let ix = qx.floor() as i32;
                qx += inv_sx;
                if ix < 0 || ix >= sw {
                    continue;
                }
                let si = ix as usize * 4;
                let di = px as usize * 4;
                let sa = src_row[si + 3];
                if sa == 255 {
                    dst_row[di..di + 4].copy_from_slice(&src_row[si..si + 4]);
                } else if sa != 0 {
                    blend_u8(
                        &mut dst_row[di..di + 4],
                        &src_row[si..si + 4],
                        sa,
                    );
                }
            }
        }
    }

    fn sample_bilinear(&self, sx: f32, sy: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 4] {
        let max_x = (x1 - 1.0).max(x0);
        let max_y = (y1 - 1.0).max(y0);
        let cx = sx.clamp(x0, max_x);
        let cy = sy.clamp(y0, max_y);
        let ix = cx.floor();
        let iy = cy.floor();
        let fx = cx - ix;
        let fy = cy - iy;
        let ix1 = (ix + 1.0).min(max_x);
        let iy1 = (iy + 1.0).min(max_y);

        let p00 = self.pixel_f(ix as u32, iy as u32);
        let p10 = self.pixel_f(ix1 as u32, iy as u32);
        let p01 = self.pixel_f(ix as u32, iy1 as u32);
        let p11 = self.pixel_f(ix1 as u32, iy1 as u32);

        let mut out = [0.0f32; 4];
        for c in 0..4 {
            let top = p00[c] * (1.0 - fx) + p10[c] * fx;
            let bottom = p01[c] * (1.0 - fx) + p11[c] * fx;
            out[c] = top * (1.0 - fy) + bottom * fy;
        }
        out
    }

    fn pixel_f(&self, x: u32, y: u32) -> [f32; 4] {
        let i = ((y.min(self.height - 1) * self.width + x.min(self.width - 1)) * 4) as usize;
        [
            self.pixels[i] as f32,
            self.pixels[i + 1] as f32,
            self.pixels[i + 2] as f32,
            self.pixels[i + 3] as f32,
        ]
    }

    fn blend_pixel(&mut self, x: u32, y: u32, src: [f32; 4], alpha: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let sa = (src[3] / 255.0) * alpha;
        if sa <= 0.0 {
            return;
        }
        let i = ((y * self.width + x) * 4) as usize;
        if sa >= 0.999 {
            self.pixels[i] = src[0].clamp(0.0, 255.0).round() as u8;
            self.pixels[i + 1] = src[1].clamp(0.0, 255.0).round() as u8;
            self.pixels[i + 2] = src[2].clamp(0.0, 255.0).round() as u8;
            self.pixels[i + 3] = 255;
            return;
        }
        let inv = 1.0 - sa;
        for c in 0..3 {
            let dst = self.pixels[i + c] as f32;
            self.pixels[i + c] = (src[c] * sa + dst * inv).clamp(0.0, 255.0).round() as u8;
        }
        let da = self.pixels[i + 3] as f32 / 255.0;
        self.pixels[i + 3] = ((sa + da * inv) * 255.0).clamp(0.0, 255.0).round() as u8;
    }
}

/// Alpha blend `src` over `dst` with straight alpha `sa` (1..=254).
/// `dst` and `src` are 4 byte RGBA pixels.
#[inline]
fn blend_u8(dst: &mut [u8], src: &[u8], sa: u8) {
    let a = sa as u32;
    let inv = 255 - a;
    for c in 0..3 {
        dst[c] = ((src[c] as u32 * a + dst[c] as u32 * inv + 127) / 255) as u8;
    }
    let da = dst[3] as u32;
    dst[3] = (a + (da * inv + 127) / 255) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_and_pixel() {
        let mut canvas = Canvas::new(4, 4);
        canvas.clear([10, 20, 30, 255]);
        assert_eq!(canvas.pixel(3, 3), [10, 20, 30, 255]);
    }

    #[test]
    fn fill_rect_clips_and_blends() {
        let mut canvas = Canvas::new(4, 4);
        canvas.clear([0, 0, 0, 255]);
        canvas.fill_rect(-2, -2, 4, 4, [255, 0, 0, 255]);
        assert_eq!(canvas.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(canvas.pixel(2, 2), [0, 0, 0, 255]);

        // Half alpha red over black gives about 128.
        canvas.fill_rect(2, 2, 2, 2, [255, 0, 0, 128]);
        let p = canvas.pixel(3, 3);
        assert!((p[0] as i32 - 128).abs() <= 2);
    }

    #[test]
    fn scaled_draw_halves_the_size() {
        let mut src = Canvas::new(4, 4);
        src.clear([0, 255, 0, 255]);
        let mut dst = Canvas::new(4, 4);
        dst.clear([0, 0, 0, 255]);
        // Scale 0.5 around the center: covers output pixels 1..3.
        let t = Transform::default().with_scale(0.5, 0.5);
        dst.draw_transformed(&src, &t, 1.0);
        assert_eq!(dst.pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(dst.pixel(1, 1), [0, 255, 0, 255]);
        assert_eq!(dst.pixel(2, 2), [0, 255, 0, 255]);
        assert_eq!(dst.pixel(3, 3), [0, 0, 0, 255]);
    }

    #[test]
    fn axis_aligned_draw_handles_offset_and_alpha() {
        let mut src = Canvas::new(2, 2);
        src.clear([0, 255, 0, 255]);
        let mut dst = Canvas::new(4, 4);
        dst.clear([0, 0, 0, 255]);
        dst.draw_transformed(&src, &Transform::at(1.0, 1.0), 1.0);
        assert_eq!(dst.pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(dst.pixel(1, 1), [0, 255, 0, 255]);
        assert_eq!(dst.pixel(2, 2), [0, 255, 0, 255]);
        assert_eq!(dst.pixel(3, 3), [0, 0, 0, 255]);

        // Translucent source: integer blend, same result as the float path.
        let mut half = Canvas::new(2, 2);
        half.clear([255, 0, 0, 128]);
        let mut dst2 = Canvas::new(4, 4);
        dst2.clear([0, 0, 0, 255]);
        dst2.draw_transformed(&half, &Transform::at(1.0, 1.0), 1.0);
        let p = dst2.pixel(1, 1);
        assert!((p[0] as i32 - 128).abs() <= 2);
        assert_eq!(p[3], 255);
        assert_eq!(dst2.pixel(0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn draw_at_copies_and_clips() {
        let mut src = Canvas::new(2, 2);
        src.clear([255, 0, 0, 255]);
        let mut dst = Canvas::new(4, 4);
        dst.clear([0, 0, 0, 255]);
        dst.draw_at(&src, 3, 3);
        assert_eq!(dst.pixel(3, 3), [255, 0, 0, 255]);
        assert_eq!(dst.pixel(1, 1), [0, 0, 0, 255]);
        dst.draw_at(&src, -1, -1);
        assert_eq!(dst.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(dst.pixel(1, 1), [0, 0, 0, 255]);
    }

    #[test]
    fn crop_limits_the_drawn_region() {
        let mut src = Canvas::new(4, 4);
        src.clear([0, 0, 255, 255]);
        let mut dst = Canvas::new(4, 4);
        dst.clear([0, 0, 0, 255]);
        let t = Transform::default().with_crop(2, 0, 0, 0);
        dst.draw_transformed(&src, &t, 1.0);
        assert_eq!(dst.pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(dst.pixel(3, 3), [0, 0, 255, 255]);
    }
}
