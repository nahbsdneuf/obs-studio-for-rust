//! Core runtime of the Rust OBS remake. This crate is the counterpart of
//! `libobs`: context, sources, scenes, outputs, encoders, signals, hotkeys,
//! settings and properties.

pub mod audio;
pub mod context;
pub mod data;
pub mod encoder;
pub mod error;
pub mod filter;
pub mod hotkey;
pub mod json;
pub mod log;
pub mod output;
pub mod prelude;
pub mod properties;
pub mod registry;
pub mod save;
pub mod scene;
pub mod service;
pub mod signal;
pub mod source;
pub mod transition;
pub mod video;

pub use audio::{AudioSettings, AudioSink};
pub use context::OBSContext;
pub use data::{Data, Value};
pub use encoder::{Encoder, Packet};
pub use error::{ObsError, Result};
pub use filter::{Filter, FilterEntry};
pub use output::{Output, OutputStats};
pub use registry::{ModuleInfo, Registry};
pub use save::{Profile, SceneCollection, SavedFilter, SavedScene, SavedSceneItem, SavedSource};
pub use scene::{Scene, SceneItem};
pub use service::Service;
pub use source::{Source, SourceCaps, SourceKind, SourceRef};
pub use transition::{Transition, TransitionSettings};
pub use video::VideoInfo;

/// Version of this Rust implementation.
pub const OBS_RUST_VERSION: &str = env!("CARGO_PKG_VERSION");

/// libobs API version this base tracks (see `libobs/obs-config.h`).
pub const OBS_API_VERSION: &str = "33.0.1";

/// Path to a helper program (for example `ffmpeg`) that is installed next to
/// the running executable. Returns `None` when the program is not there.
pub fn bundled_tool(name: &str) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let path = dir.join(file);
    if path.is_file() {
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    }
}
