//! Media I/O primitives: frames, color formats, frame rates and audio.
//!
//! Counterpart of `libobs/media-io` in the C code base.

pub mod audio;
pub mod conversion;
pub mod fps;
pub mod resample;
pub mod video;

pub use audio::{AudioFrame, AudioInfo, SampleFormat};
pub use resample::Resampler;
pub use fps::Fps;
pub use video::{ColorFormat, VideoFrame};
