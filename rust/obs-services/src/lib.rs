//! Streaming services for the Rust OBS remake. Counterpart of
//! `plugins/rtmp-services` (`rtmp-services.c` and `services.json`).
//!
//! A service keeps the provider settings (server URL, stream key) and the
//! streaming preset the provider recommends:
//! - `twitch`: `rtmp://live.twitch.tv/app/`, 6000k video, 160k audio,
//!   1920x1080 at 30 fps.
//! - `youtube`: `rtmp://a.rtmp.youtube.com/live2/`, 4000k video, 128k audio,
//!   1920x1080 at 30 fps.
//! - `rtmp_custom`: any RTMP server, optional user/password auth, 2500k
//!   video, 160k audio; keeps the video size of the profile or command line.
//!
//! The `ffmpeg_stream` output uses the URL from the service:
//! `obs stream --service twitch --stream-key KEY`.

pub mod services;

pub use services::{CustomRtmpService, TwitchService, YouTubeService};

use obs_core::prelude::*;

pub const MODULE_NAME: &str = "obs_services";

/// Register the streaming services in `ctx`.
pub fn register(ctx: &mut OBSContext) {
    let reg = ctx.registry_mut();
    reg.register_service("twitch", || Box::new(TwitchService::from_settings(&Data::new())));
    reg.register_service("youtube", || Box::new(YouTubeService::from_settings(&Data::new())));
    reg.register_service("rtmp_custom", || {
        Box::new(CustomRtmpService::from_settings(&Data::new()))
    });
    reg.register_module(ModuleInfo {
        name: MODULE_NAME.to_string(),
        description: "Streaming services with presets: Twitch, YouTube, custom RTMP".to_string(),
        sources: Vec::new(),
        filters: Vec::new(),
        transitions: Vec::new(),
        services: vec!["twitch".into(), "youtube".into(), "rtmp_custom".into()],
        encoders: Vec::new(),
        outputs: Vec::new(),
    });
}
