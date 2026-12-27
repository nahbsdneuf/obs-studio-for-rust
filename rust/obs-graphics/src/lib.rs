//! Graphics support: vectors, matrices, quaternions, bounds, transforms and a
//! software RGBA canvas.
//!
//! Counterpart of `libobs/graphics`. The C code renders through OpenGL, D3D11
//! or Metal; this base renders into an RGBA pixel buffer. A GPU backend can be
//! added later behind the `Canvas` interface.

pub mod canvas;
pub mod math;
pub mod transform;

pub use canvas::Canvas;
pub use math::{Bounds, Mat4, Quat, Vec2, Vec3, Vec4};
pub use transform::{Crop, Transform};
