//! Filters and transitions for the Rust OBS remake. Counterpart of
//! `plugins/obs-filters` and `plugins/obs-transitions`.
//!
//! Video filters change the layer picture of a scene item in place:
//! - `chroma_key`: make one color transparent.
//! - `color_correction`: brightness, contrast and saturation.
//! - `crop`: hide pixel margins (left, top, right, bottom).
//! - `scale`: scale the picture around the center.
//! - `mask`: image mask; white parts of the mask image keep the picture,
//!   black parts hide it (optional `invert` swaps the two).
//!
//! Audio filters change the audio block of a scene item:
//! - `gain`: change the level by a number of decibels.
//! - `noise_gate`: silence blocks below a threshold.
//!
//! Transitions blend the old and the new scene during a scene switch:
//! - `cut`: switch at once.
//! - `fade`: crossfade for the switch time (for example 300 ms).
//! - `stinger`: play a stinger video file at switch point, or fade to a
//!   color and then to the new scene when no video file is set.
//!
//! During a fade or stinger the audio of the old and the new scene is mixed
//! with the same transition weights (see `Transition::audio_gain`).

pub mod audio;
pub mod transitions;
pub mod video;

pub use audio::{GainFilter, NoiseGateFilter};
pub use transitions::{CutTransition, FadeTransition, StingerTransition};
pub use video::{ChromaKeyFilter, ColorCorrectionFilter, CropFilter, MaskFilter, ScaleFilter};

use obs_core::prelude::*;

pub const MODULE_NAME: &str = "obs_filters";

/// Unpack `0xRRGGBBAA` into bytes.
pub fn unpack_rgba(color: u32) -> [u8; 4] {
    [
        (color >> 24) as u8,
        (color >> 16) as u8,
        (color >> 8) as u8,
        color as u8,
    ]
}

/// Register all filters and transitions in `ctx`.
pub fn register(ctx: &mut OBSContext) {
    let reg = ctx.registry_mut();
    reg.register_filter("chroma_key", |settings: &Data| {
        Box::new(ChromaKeyFilter::from_settings(settings)) as Box<dyn Filter>
    });
    reg.register_filter("color_correction", |settings: &Data| {
        Box::new(ColorCorrectionFilter::from_settings(settings)) as Box<dyn Filter>
    });
    reg.register_filter("crop", |settings: &Data| {
        Box::new(CropFilter::from_settings(settings)) as Box<dyn Filter>
    });
    reg.register_filter("scale", |settings: &Data| {
        Box::new(ScaleFilter::from_settings(settings)) as Box<dyn Filter>
    });
    reg.register_filter("mask", |settings: &Data| {
        Box::new(MaskFilter::from_settings(settings)) as Box<dyn Filter>
    });
    reg.register_filter("gain", |settings: &Data| {
        Box::new(GainFilter::from_settings(settings)) as Box<dyn Filter>
    });
    reg.register_filter("noise_gate", |settings: &Data| {
        Box::new(NoiseGateFilter::from_settings(settings)) as Box<dyn Filter>
    });

    reg.register_transition("cut", |_settings: &Data| {
        Box::new(CutTransition) as Box<dyn Transition>
    });
    reg.register_transition("fade", |_settings: &Data| {
        Box::new(FadeTransition) as Box<dyn Transition>
    });
    reg.register_transition("stinger", |settings: &Data| {
        Box::new(StingerTransition::from_settings(settings)) as Box<dyn Transition>
    });

    reg.register_module(ModuleInfo {
        name: MODULE_NAME.to_string(),
        description: "Video and audio filters, and scene transitions".to_string(),
        sources: Vec::new(),
        filters: vec![
            "chroma_key".into(),
            "color_correction".into(),
            "crop".into(),
            "scale".into(),
            "mask".into(),
            "gain".into(),
            "noise_gate".into(),
        ],
        transitions: vec!["cut".into(), "fade".into(), "stinger".into()],
        services: Vec::new(),
        encoders: Vec::new(),
        outputs: Vec::new(),
    });
}
