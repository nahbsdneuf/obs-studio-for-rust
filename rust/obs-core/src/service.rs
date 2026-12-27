//! Service trait, counterpart of `struct obs_service_info` (`obs-service.c`).
//!
//! A service holds streaming settings (provider, server, stream key) and the
//! preset the provider recommends: publishing URL, video/audio bitrate and
//! picture size. Streaming outputs use the service to get the URL and the
//! encoder settings (`obs stream --service twitch --stream-key KEY`).
//!
//! Services are created through the registry (`register_service` /
//! `create_service`).

use crate::data::Data;
use crate::properties::Properties;

pub trait Service: Send + Sync {
    /// Unique type id, for example `"twitch"`.
    fn id(&self) -> &'static str;

    /// Display name, for example `"Twitch"`.
    fn name(&self) -> &'static str;

    /// Settings description for a UI.
    fn properties(&self) -> Properties {
        Properties::new()
    }

    /// Apply settings from the service properties.
    fn update(&self, _settings: &Data) {}

    /// Read settings back.
    fn settings(&self) -> Data {
        Data::new()
    }

    /// Server URL without the stream key, for example
    /// `"rtmp://live.twitch.tv/app/"`.
    fn server(&self) -> String {
        String::new()
    }

    /// Stream key.
    fn stream_key(&self) -> String {
        String::new()
    }

    /// Full publishing URL: the server URL and the stream key.
    fn url(&self) -> String {
        format!("{}{}", self.server(), self.stream_key())
    }

    /// Recommended video bitrate such as `"6000k"`.
    fn video_bitrate(&self) -> String {
        "2500k".to_string()
    }

    /// Recommended audio bitrate such as `"160k"`.
    fn audio_bitrate(&self) -> String {
        "160k".to_string()
    }

    /// Recommended picture size and frame rate as `(width, height, fps)`.
    /// `None` keeps the video settings of the profile or command line.
    fn recommended_output(&self) -> Option<(u32, u32, u32)> {
        None
    }
}
