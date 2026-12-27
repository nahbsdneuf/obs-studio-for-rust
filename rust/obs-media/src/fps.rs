//! Frame rate type, counterpart of `libobs/media-io/frame-rate.h`.

use std::fmt;

/// A rational frame rate `num / den` (for example 30000 / 1001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

impl Fps {
    /// Create a frame rate without validation.
    pub const fn new_unchecked(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    /// Create a frame rate and validate it, like `video_valid_fps` in libobs.
    pub fn new(num: u32, den: u32) -> Result<Self, String> {
        if num == 0 || den == 0 {
            return Err(format!("invalid frame rate {num}/{den}: zero numerator or denominator"));
        }
        let value = num as f64 / den as f64;
        if !(0.0001..=1000.0).contains(&value) {
            return Err(format!("invalid frame rate {num}/{den}: out of range"));
        }
        Ok(Self { num, den })
    }

    /// Frames per second as a float.
    pub fn value(&self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Duration of one frame in nanoseconds.
    pub fn frame_duration_ns(&self) -> u64 {
        let num = self.num.max(1) as u64;
        (self.den as u64 * 1_000_000_000 + num / 2) / num
    }
}

impl Default for Fps {
    fn default() -> Self {
        Self::new_unchecked(30, 1)
    }
}

impl fmt::Display for Fps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_frame_rates() {
        let fps = Fps::new(30000, 1001).unwrap();
        assert!((fps.value() - 29.97).abs() < 0.01);
        assert_eq!(fps.frame_duration_ns(), 33_366_667);
        assert!(Fps::new(0, 1).is_err());
        assert!(Fps::new(1, 0).is_err());
        assert!(Fps::new(1_000_000, 1).is_err());
    }
}
