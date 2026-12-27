//! Scene item transform: position, scale, rotation and crop.

use crate::math::Vec2;

/// Crop of a source in source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Crop {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Crop {
    pub const fn is_zero(&self) -> bool {
        self.left == 0 && self.top == 0 && self.right == 0 && self.bottom == 0
    }
}

/// Transform of a scene item, like `struct obs_transform` in libobs.
///
/// Scale and rotation act around the source center. `pos` moves the center.
/// Units are output pixels and degrees (clockwise, y points down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub pos: Vec2,
    pub scale: Vec2,
    pub rotation_deg: f32,
    pub crop: Crop,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            pos: Vec2::new(0.0, 0.0),
            scale: Vec2::new(1.0, 1.0),
            rotation_deg: 0.0,
            crop: Crop::default(),
        }
    }
}

impl Transform {
    pub fn at(x: f32, y: f32) -> Self {
        Self {
            pos: Vec2::new(x, y),
            ..Self::default()
        }
    }

    pub fn with_scale(mut self, sx: f32, sy: f32) -> Self {
        self.scale = Vec2::new(sx, sy);
        self
    }

    pub fn with_rotation(mut self, degrees: f32) -> Self {
        self.rotation_deg = degrees;
        self
    }

    pub fn with_crop(mut self, left: i32, top: i32, right: i32, bottom: i32) -> Self {
        self.crop = Crop {
            left,
            top,
            right,
            bottom,
        };
        self
    }

    pub fn is_identity(&self) -> bool {
        self.pos.x.abs() < 1e-6
            && self.pos.y.abs() < 1e-6
            && (self.scale.x - 1.0).abs() < 1e-6
            && (self.scale.y - 1.0).abs() < 1e-6
            && self.rotation_deg.abs() < 1e-6
            && self.crop.is_zero()
    }

    /// Map a source point to output space, relative to `center` in source space.
    pub fn map_to_dest(&self, center: Vec2, p: Vec2) -> Vec2 {
        let d = p - center;
        let scaled = Vec2::new(d.x * self.scale.x, d.y * self.scale.y);
        let (s, c) = self.rotation_deg.to_radians().sin_cos();
        let rotated = Vec2::new(scaled.x * c - scaled.y * s, scaled.x * s + scaled.y * c);
        rotated + center + self.pos
    }

    /// Inverse of `map_to_dest`.
    pub fn map_from_dest(&self, center: Vec2, p: Vec2) -> Vec2 {
        let d = p - center - self.pos;
        let (s, c) = self.rotation_deg.to_radians().sin_cos();
        let unrotated = Vec2::new(d.x * c + d.y * s, -d.x * s + d.y * c);
        let sx = if self.scale.x.abs() > 1e-6 { self.scale.x } else { 1e-6 };
        let sy = if self.scale.y.abs() > 1e-6 { self.scale.y } else { 1e-6 };
        Vec2::new(unrotated.x / sx, unrotated.y / sy) + center
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_roundtrip() {
        let t = Transform::at(30.0, -10.0).with_scale(0.5, 0.25).with_rotation(33.0);
        let center = Vec2::new(100.0, 50.0);
        let p = Vec2::new(120.0, 30.0);
        let back = t.map_from_dest(center, t.map_to_dest(center, p));
        assert!((back.x - p.x).abs() < 1e-3);
        assert!((back.y - p.y).abs() < 1e-3);
    }
}
