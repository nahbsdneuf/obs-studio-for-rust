//! Video frame and color format types.

/// Pixel formats supported by the video pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorFormat {
    Rgba,
    Bgra,
    Nv12,
    I420,
    Yuy2,
}

impl ColorFormat {
    pub fn name(self) -> &'static str {
        match self {
            ColorFormat::Rgba => "RGBA",
            ColorFormat::Bgra => "BGRA",
            ColorFormat::Nv12 => "NV12",
            ColorFormat::I420 => "I420",
            ColorFormat::Yuy2 => "YUY2",
        }
    }

    /// Numeric id used in serialized files.
    pub fn id(self) -> u32 {
        match self {
            ColorFormat::Rgba => 0,
            ColorFormat::Bgra => 1,
            ColorFormat::Nv12 => 2,
            ColorFormat::I420 => 3,
            ColorFormat::Yuy2 => 4,
        }
    }

    pub fn from_id(id: u32) -> Option<Self> {
        Some(match id {
            0 => ColorFormat::Rgba,
            1 => ColorFormat::Bgra,
            2 => ColorFormat::Nv12,
            3 => ColorFormat::I420,
            4 => ColorFormat::Yuy2,
            _ => return None,
        })
    }

    /// Bytes needed for one frame of the given size.
    pub fn frame_size(self, width: u32, height: u32) -> usize {
        let w = width as usize;
        let h = height as usize;
        let cw = w.div_ceil(2);
        let ch = h.div_ceil(2);
        match self {
            ColorFormat::Rgba | ColorFormat::Bgra => w * h * 4,
            ColorFormat::Nv12 => w * h + cw * ch * 2,
            ColorFormat::I420 => w * h + cw * ch * 2,
            ColorFormat::Yuy2 => w * h * 2,
        }
    }
}

/// One picture: format, size, timestamp and pixel bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub format: ColorFormat,
    pub width: u32,
    pub height: u32,
    pub timestamp_ns: u64,
    pub data: Vec<u8>,
}

impl VideoFrame {
    /// Allocate a zero-filled frame.
    pub fn new(format: ColorFormat, width: u32, height: u32, timestamp_ns: u64) -> Self {
        let size = format.frame_size(width, height);
        Self {
            format,
            width,
            height,
            timestamp_ns,
            data: vec![0; size],
        }
    }

    /// Build a frame from existing bytes. Returns `None` if the size is wrong.
    pub fn from_data(
        format: ColorFormat,
        width: u32,
        height: u32,
        timestamp_ns: u64,
        data: Vec<u8>,
    ) -> Option<Self> {
        if data.len() != format.frame_size(width, height) {
            return None;
        }
        Some(Self {
            format,
            width,
            height,
            timestamp_ns,
            data,
        })
    }

    pub fn size_bytes(&self) -> usize {
        self.data.len()
    }

    /// The luma plane of a planar YUV frame (first `width * height` bytes).
    pub fn y_plane(&self) -> Option<&[u8]> {
        match self.format {
            ColorFormat::Nv12 | ColorFormat::I420 => Some(&self.data[..(self.width * self.height) as usize]),
            _ => None,
        }
    }

    pub fn as_rgba(&self) -> Option<&[u8]> {
        (self.format == ColorFormat::Rgba).then_some(self.data.as_slice())
    }

    pub fn as_rgba_mut(&mut self) -> Option<&mut [u8]> {
        (self.format == ColorFormat::Rgba).then_some(self.data.as_mut_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_sizes_match_format() {
        assert_eq!(ColorFormat::Rgba.frame_size(1920, 1080), 1920 * 1080 * 4);
        assert_eq!(ColorFormat::Nv12.frame_size(1920, 1080), 1920 * 1080 * 3 / 2);
        assert_eq!(ColorFormat::I420.frame_size(640, 360), 640 * 360 * 3 / 2);
        let frame = VideoFrame::new(ColorFormat::Nv12, 64, 32, 0);
        assert_eq!(frame.y_plane().unwrap().len(), 64 * 32);
        assert!(VideoFrame::from_data(ColorFormat::Rgba, 2, 2, 0, vec![0; 3]).is_none());
    }
}
