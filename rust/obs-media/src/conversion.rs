//! Color space and pixel format conversion.
//!
//! Uses BT.601 limited range for RGB <-> YUV, the same default as OBS for SD
//! and for the software converter.

use crate::video::{ColorFormat, VideoFrame};

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn rgb_to_yuv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    // r, g, b in 0..=255
    let y = 16.0 + (65.481 * r + 128.553 * g + 24.966 * b) / 255.0;
    let u = 128.0 + (-37.797 * r - 74.203 * g + 112.0 * b) / 255.0;
    let v = 128.0 + (112.0 * r - 93.786 * g - 18.214 * b) / 255.0;
    (y, u, v)
}

fn yuv_to_rgb(y: f32, u: f32, v: f32) -> (f32, f32, f32) {
    let y = (y - 16.0) * 1.164_383;
    let u = u - 128.0;
    let v = v - 128.0;
    let r = y + 1.596_027 * v;
    let g = y - 0.391_762 * u - 0.813_0 * v;
    let b = y + 2.017_232 * u;
    (r.clamp(0.0, 255.0), g.clamp(0.0, 255.0), b.clamp(0.0, 255.0))
}

/// Swap red and blue: RGBA -> BGRA.
pub fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    out
}

/// Convert packed RGBA8 to NV12 (full luma plane, then interleaved U/V).
pub fn rgba_to_nv12(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    let mut out = vec![0u8; w * h + cw * ch * 2];

    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (luma, _, _) = rgb_to_yuv(rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32);
            out[y * w + x] = clamp_u8(luma);
        }
    }

    let uv_base = w * h;
    for cy in 0..ch {
        for cx in 0..cw {
            let mut sum = (0.0f32, 0.0f32);
            let mut count = 0.0f32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (x, y) = (cx * 2 + dx, cy * 2 + dy);
                    if x < w && y < h {
                        let i = (y * w + x) * 4;
                        let (_, u, v) = rgb_to_yuv(rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32);
                        sum.0 += u;
                        sum.1 += v;
                        count += 1.0;
                    }
                }
            }
            let idx = uv_base + (cy * cw + cx) * 2;
            out[idx] = clamp_u8(sum.0 / count);
            out[idx + 1] = clamp_u8(sum.1 / count);
        }
    }
    out
}

/// Convert NV12 to packed RGBA8.
pub fn nv12_to_rgba(nv12: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let cw = w.div_ceil(2);
    let uv_base = w * h;
    let mut out = vec![0u8; w * h * 4];

    for y in 0..h {
        for x in 0..w {
            let (u, v) = if uv_base + 2 < nv12.len() {
                let idx = uv_base + ((y / 2) * cw + (x / 2)) * 2;
                (nv12[idx] as f32, nv12[idx + 1] as f32)
            } else {
                (128.0, 128.0)
            };
            let (r, g, b) = yuv_to_rgb(nv12[y * w + x] as f32, u, v);
            let i = (y * w + x) * 4;
            out[i] = clamp_u8(r);
            out[i + 1] = clamp_u8(g);
            out[i + 2] = clamp_u8(b);
            out[i + 3] = 255;
        }
    }
    out
}

/// Convert a frame to another format. Returns `None` for unsupported pairs.
pub fn convert_frame(frame: &VideoFrame, target: ColorFormat) -> Option<VideoFrame> {
    if frame.format == target {
        return Some(frame.clone());
    }
    let data = match (frame.format, target) {
        (ColorFormat::Rgba, ColorFormat::Bgra) => rgba_to_bgra(&frame.data),
        (ColorFormat::Rgba, ColorFormat::Nv12) => rgba_to_nv12(&frame.data, frame.width, frame.height),
        (ColorFormat::Nv12, ColorFormat::Rgba) => nv12_to_rgba(&frame.data, frame.width, frame.height),
        _ => return None,
    };
    VideoFrame::from_data(target, frame.width, frame.height, frame.timestamp_ns, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_black_in_nv12() {
        // White: Y = 235, chroma = 128.
        let white = vec![255u8; 4 * 2 * 2 * 4];
        let nv12 = rgba_to_nv12(&white, 4, 2);
        assert_eq!(nv12.len(), 4 * 2 * 3 / 2);
        assert!((nv12[0] as i32 - 235).abs() <= 1);
        assert!((nv12[8] as i32 - 128).abs() <= 1);
        assert!((nv12[9] as i32 - 128).abs() <= 1);

        // Black: Y = 16, chroma = 128.
        let black = vec![0u8; 4 * 2 * 2 * 4];
        let nv12 = rgba_to_nv12(&black, 4, 2);
        assert!((nv12[0] as i32 - 16).abs() <= 1);
    }

    #[test]
    fn bgra_swaps_red_and_blue() {
        let rgba = [10u8, 20, 30, 255];
        assert_eq!(rgba_to_bgra(&rgba), vec![30, 20, 10, 255]);
    }

    #[test]
    fn nv12_roundtrip_within_tolerance() {
        let w = 8u32;
        let h = 4u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x * 30) as u8, (y * 60) as u8, 100, 255]);
            }
        }
        let nv12 = rgba_to_nv12(&rgba, w, h);
        let back = nv12_to_rgba(&nv12, w, h);
        // Check the luma-only edges: compare per-channel averages.
        let sum_a: u32 = rgba.iter().map(|&v| v as u32).sum();
        let sum_b: u32 = back.iter().map(|&v| v as u32).sum();
        let diff = (sum_a as i64 - sum_b as i64).abs() / (rgba.len() as i64);
        assert!(diff < 12, "average channel diff {diff} too high");
    }
}
