//! Built-in plugins: the first replacements for the C plugins in `plugins/`.
//!
//! Each plugin type implements the traits from `obs-core` and is registered
//! in a context with `register`.

pub mod color_source;
pub mod encoders;
pub mod outputs;
pub mod tone_source;

pub use color_source::{ColorSource, NullSource};
pub use encoders::{NullEncoder, RawEncoder};
pub use outputs::{FileOutput, NullOutput, FILE_HEADER_LEN, FILE_MAGIC};
pub use tone_source::ToneSource;

use obs_core::prelude::*;

pub const MODULE_NAME: &str = "obs_builtin";

/// Register all built-in sources, encoders and outputs in `ctx`.
pub fn register(ctx: &mut OBSContext) {
    let reg = ctx.registry_mut();

    reg.register_source("color_source", |settings: &Data| {
        Ok(Box::new(ColorSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_source("tone_source", |settings: &Data| {
        Ok(Box::new(ToneSource::from_settings(settings)) as Box<dyn Source>)
    });
    reg.register_source("null_source", |_settings: &Data| {
        Ok(Box::new(NullSource) as Box<dyn Source>)
    });

    reg.register_encoder("obs_raw", || Box::new(RawEncoder::new()) as Box<dyn Encoder>);
    reg.register_encoder("obs_null", || Box::new(NullEncoder) as Box<dyn Encoder>);

    reg.register_output("obs_file", || Box::new(FileOutput::new()) as Box<dyn Output>);
    reg.register_output("obs_null_output", || Box::new(NullOutput::new()) as Box<dyn Output>);

    reg.register_module(ModuleInfo {
        name: MODULE_NAME.to_string(),
        description: "Built-in sources, encoders and outputs".to_string(),
        sources: vec!["color_source".into(), "tone_source".into(), "null_source".into()],
        filters: Vec::new(),
        transitions: Vec::new(),
        services: Vec::new(),
        encoders: vec!["obs_raw".into(), "obs_null".into()],
        outputs: vec!["obs_file".into(), "obs_null_output".into()],
    });
}
