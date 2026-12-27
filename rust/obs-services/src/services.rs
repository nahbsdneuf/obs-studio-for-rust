//! The streaming services: Twitch, YouTube and custom RTMP.

use obs_core::prelude::*;
use std::sync::Mutex;

/// Default Twitch ingest server.
pub const TWITCH_SERVER: &str = "rtmp://live.twitch.tv/app/";
/// Default YouTube ingest server.
pub const YOUTUBE_SERVER: &str = "rtmp://a.rtmp.youtube.com/live2/";
/// Default custom RTMP server.
pub const CUSTOM_SERVER: &str = "rtmp://localhost:1935/live";

/// Settings of a Twitch or YouTube service.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProviderState {
    stream_key: String,
    server: String,
    bitrate: Option<String>,
    audio_bitrate: Option<String>,
}

impl ProviderState {
    fn new(server: &str) -> Self {
        Self {
            stream_key: String::new(),
            server: server.to_string(),
            bitrate: None,
            audio_bitrate: None,
        }
    }

    fn update(&mut self, settings: &Data) {
        if let Some(key) = settings.get_string("stream_key") {
            self.stream_key = key.trim().to_string();
        }
        if let Some(server) = settings.get_string("server").filter(|s| !s.is_empty()) {
            self.server = server.to_string();
        }
        if let Some(bitrate) = settings.get_string("bitrate").filter(|s| !s.is_empty()) {
            self.bitrate = Some(bitrate.to_string());
        }
        if let Some(bitrate) = settings
            .get_string("audio_bitrate")
            .filter(|s| !s.is_empty())
        {
            self.audio_bitrate = Some(bitrate.to_string());
        }
    }

    fn to_data(&self) -> Data {
        let mut data = Data::new();
        data.set("stream_key", self.stream_key.as_str());
        data.set("server", self.server.as_str());
        if let Some(bitrate) = &self.bitrate {
            data.set("bitrate", bitrate.as_str());
        }
        if let Some(bitrate) = &self.audio_bitrate {
            data.set("audio_bitrate", bitrate.as_str());
        }
        data
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("stream_key", "Stream key", "");
        props.add_text("server", "Server", &self.server);
        props.add_text("bitrate", "Video bitrate (empty = preset)", "");
        props.add_text("audio_bitrate", "Audio bitrate (empty = preset)", "");
        props
    }
}

fn provider_url(server: &str, key: &str) -> String {
    format!("{}{}", server, key)
}

/// Twitch: `rtmp://live.twitch.tv/app/<stream key>`.
pub struct TwitchService {
    state: Mutex<ProviderState>,
}

impl TwitchService {
    pub fn from_settings(settings: &Data) -> Self {
        let mut state = ProviderState::new(TWITCH_SERVER);
        state.update(settings);
        Self {
            state: Mutex::new(state),
        }
    }
}

impl Service for TwitchService {
    fn id(&self) -> &'static str {
        "twitch"
    }

    fn name(&self) -> &'static str {
        "Twitch"
    }

    fn properties(&self) -> Properties {
        self.state.lock().unwrap().properties()
    }

    fn update(&self, settings: &Data) {
        self.state.lock().unwrap().update(settings);
    }

    fn settings(&self) -> Data {
        self.state.lock().unwrap().to_data()
    }

    fn server(&self) -> String {
        self.state.lock().unwrap().server.clone()
    }

    fn stream_key(&self) -> String {
        self.state.lock().unwrap().stream_key.clone()
    }

    fn url(&self) -> String {
        let state = self.state.lock().unwrap();
        provider_url(&state.server, &state.stream_key)
    }

    fn video_bitrate(&self) -> String {
        self.state
            .lock()
            .unwrap()
            .bitrate
            .clone()
            .unwrap_or_else(|| "6000k".to_string())
    }

    fn audio_bitrate(&self) -> String {
        self.state
            .lock()
            .unwrap()
            .audio_bitrate
            .clone()
            .unwrap_or_else(|| "160k".to_string())
    }

    fn recommended_output(&self) -> Option<(u32, u32, u32)> {
        Some((1920, 1080, 30))
    }
}

/// YouTube: `rtmp://a.rtmp.youtube.com/live2/<stream key>`.
pub struct YouTubeService {
    state: Mutex<ProviderState>,
}

impl YouTubeService {
    pub fn from_settings(settings: &Data) -> Self {
        let mut state = ProviderState::new(YOUTUBE_SERVER);
        state.update(settings);
        Self {
            state: Mutex::new(state),
        }
    }
}

impl Service for YouTubeService {
    fn id(&self) -> &'static str {
        "youtube"
    }

    fn name(&self) -> &'static str {
        "YouTube"
    }

    fn properties(&self) -> Properties {
        self.state.lock().unwrap().properties()
    }

    fn update(&self, settings: &Data) {
        self.state.lock().unwrap().update(settings);
    }

    fn settings(&self) -> Data {
        self.state.lock().unwrap().to_data()
    }

    fn server(&self) -> String {
        self.state.lock().unwrap().server.clone()
    }

    fn stream_key(&self) -> String {
        self.state.lock().unwrap().stream_key.clone()
    }

    fn url(&self) -> String {
        let state = self.state.lock().unwrap();
        provider_url(&state.server, &state.stream_key)
    }

    fn video_bitrate(&self) -> String {
        self.state
            .lock()
            .unwrap()
            .bitrate
            .clone()
            .unwrap_or_else(|| "4000k".to_string())
    }

    fn audio_bitrate(&self) -> String {
        self.state
            .lock()
            .unwrap()
            .audio_bitrate
            .clone()
            .unwrap_or_else(|| "128k".to_string())
    }

    fn recommended_output(&self) -> Option<(u32, u32, u32)> {
        Some((1920, 1080, 30))
    }
}

/// Custom RTMP server with optional user/password authentication.
/// Settings: `server`, `stream_key`, `use_auth`, `username`, `password`,
/// `bitrate`, `audio_bitrate`.
pub struct CustomRtmpService {
    state: Mutex<CustomState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CustomState {
    server: String,
    stream_key: String,
    use_auth: bool,
    username: String,
    password: String,
    bitrate: String,
    audio_bitrate: String,
}

impl CustomRtmpService {
    pub fn from_settings(settings: &Data) -> Self {
        let mut state = CustomState {
            server: CUSTOM_SERVER.to_string(),
            stream_key: String::new(),
            use_auth: false,
            username: String::new(),
            password: String::new(),
            bitrate: "2500k".to_string(),
            audio_bitrate: "160k".to_string(),
        };
        apply_custom(&mut state, settings);
        Self {
            state: Mutex::new(state),
        }
    }
}

fn apply_custom(state: &mut CustomState, settings: &Data) {
    if let Some(server) = settings.get_string("server").filter(|s| !s.is_empty()) {
        state.server = server.to_string();
    }
    if let Some(key) = settings.get_string("stream_key") {
        state.stream_key = key.trim().to_string();
    }
    if let Some(use_auth) = settings.get_bool("use_auth") {
        state.use_auth = use_auth;
    }
    if let Some(user) = settings.get_string("username") {
        state.username = user.to_string();
    }
    if let Some(password) = settings.get_string("password") {
        state.password = password.to_string();
    }
    if let Some(bitrate) = settings.get_string("bitrate").filter(|s| !s.is_empty()) {
        state.bitrate = bitrate.to_string();
    }
    if let Some(bitrate) = settings
        .get_string("audio_bitrate")
        .filter(|s| !s.is_empty())
    {
        state.audio_bitrate = bitrate.to_string();
    }
}

/// Put `user:password@` into a URL such as `rtmp://host/app`.
fn with_auth(server: &str, username: &str, password: &str) -> String {
    if username.is_empty() {
        return server.to_string();
    }
    match server.find("://") {
        Some(pos) => {
            let (scheme, rest) = server.split_at(pos + 3);
            format!("{scheme}{username}:{password}@{rest}")
        }
        None => format!("{username}:{password}@{server}"),
    }
}

impl CustomRtmpService {
    /// Server URL with the stream key, and the user/password when `use_auth`
    /// is set.
    pub fn full_url(&self) -> String {
        let state = self.state.lock().unwrap();
        let base = if state.use_auth {
            with_auth(&state.server, &state.username, &state.password)
        } else {
            state.server.clone()
        };
        if state.stream_key.is_empty() {
            return base;
        }
        if base.ends_with('/') || state.stream_key.starts_with('/') {
            format!("{}{}", base, state.stream_key)
        } else {
            format!("{}/{}", base, state.stream_key)
        }
    }
}

impl Service for CustomRtmpService {
    fn id(&self) -> &'static str {
        "rtmp_custom"
    }

    fn name(&self) -> &'static str {
        "Custom RTMP"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props.add_text("server", "Server", CUSTOM_SERVER);
        props.add_text("stream_key", "Stream key", "");
        props.add_bool("use_auth", "Use user name and password", false);
        props.add_text("username", "User name", "");
        props.add_text("password", "Password", "");
        props.add_text("bitrate", "Video bitrate", "2500k");
        props.add_text("audio_bitrate", "Audio bitrate", "160k");
        props
    }

    fn update(&self, settings: &Data) {
        apply_custom(&mut self.state.lock().unwrap(), settings);
    }

    fn settings(&self) -> Data {
        let state = self.state.lock().unwrap();
        let mut data = Data::new();
        data.set("server", state.server.as_str());
        data.set("stream_key", state.stream_key.as_str());
        data.set("use_auth", state.use_auth);
        data.set("username", state.username.as_str());
        data.set("password", state.password.as_str());
        data.set("bitrate", state.bitrate.as_str());
        data.set("audio_bitrate", state.audio_bitrate.as_str());
        data
    }

    fn server(&self) -> String {
        self.state.lock().unwrap().server.clone()
    }

    fn stream_key(&self) -> String {
        self.state.lock().unwrap().stream_key.clone()
    }

    fn url(&self) -> String {
        self.full_url()
    }

    fn video_bitrate(&self) -> String {
        self.state.lock().unwrap().bitrate.clone()
    }

    fn audio_bitrate(&self) -> String {
        self.state.lock().unwrap().audio_bitrate.clone()
    }

    fn recommended_output(&self) -> Option<(u32, u32, u32)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    #[test]
    fn twitch_preset_and_url() {
        let twitch = TwitchService::from_settings(&data! { "stream_key" => "live_123_abc" });
        assert_eq!(twitch.id(), "twitch");
        assert_eq!(twitch.name(), "Twitch");
        assert_eq!(twitch.server(), TWITCH_SERVER);
        assert_eq!(twitch.stream_key(), "live_123_abc");
        assert_eq!(twitch.url(), "rtmp://live.twitch.tv/app/live_123_abc");
        assert_eq!(twitch.video_bitrate(), "6000k");
        assert_eq!(twitch.audio_bitrate(), "160k");
        assert_eq!(twitch.recommended_output(), Some((1920, 1080, 30)));
    }

    #[test]
    fn youtube_defaults_and_overrides() {
        let youtube = YouTubeService::from_settings(&data! { "stream_key" => "abcd-efgh" });
        assert_eq!(youtube.id(), "youtube");
        assert_eq!(youtube.url(), "rtmp://a.rtmp.youtube.com/live2/abcd-efgh");
        assert_eq!(youtube.video_bitrate(), "4000k");
        assert_eq!(youtube.audio_bitrate(), "128k");
        youtube.update(&data! {
            "stream_key" => "new-key",
            "server" => "rtmp://backup.example/live/",
            "bitrate" => "9000k",
            "audio_bitrate" => "192k",
        });
        assert_eq!(youtube.url(), "rtmp://backup.example/live/new-key");
        assert_eq!(youtube.video_bitrate(), "9000k");
        assert_eq!(youtube.audio_bitrate(), "192k");
        assert_eq!(youtube.settings().get_string("stream_key"), Some("new-key"));
        assert_eq!(youtube.properties().len(), 4);
    }

    #[test]
    fn custom_rtmp_url_auth_and_presets() {
        let custom = CustomRtmpService::from_settings(&data! {
            "server" => "rtmp://ingest.example/live",
            "stream_key" => "key42",
        });
        assert_eq!(custom.id(), "rtmp_custom");
        assert_eq!(custom.url(), "rtmp://ingest.example/live/key42");
        assert_eq!(custom.video_bitrate(), "2500k");
        assert_eq!(custom.audio_bitrate(), "160k");
        assert_eq!(custom.recommended_output(), None);

        custom.update(&data! {
            "use_auth" => true,
            "username" => "alice",
            "password" => "secret",
            "bitrate" => "3500k",
        });
        assert_eq!(custom.url(), "rtmp://alice:secret@ingest.example/live/key42");
        assert_eq!(custom.video_bitrate(), "3500k");
        // Trailing slash on the server and leading slash on the key.
        custom.update(&data! {
            "server" => "rtmp://ingest.example/live/",
            "stream_key" => "/key42",
            "use_auth" => false,
        });
        assert_eq!(custom.url(), "rtmp://ingest.example/live//key42");
        assert_eq!(custom.properties().len(), 7);
    }

    #[test]
    fn registry_creates_services_with_settings() {
        let mut ctx = OBSContext::with_defaults();
        crate::register(&mut ctx);
        assert_eq!(
            ctx.registry().service_ids(),
            vec!["rtmp_custom", "twitch", "youtube"]
        );
        let twitch = ctx
            .registry()
            .create_service("twitch", &data! { "stream_key" => "k" })
            .unwrap();
        assert_eq!(twitch.url(), "rtmp://live.twitch.tv/app/k");
        let err = ctx.registry().create_service("nope", &Data::new());
        assert!(err.is_err());
        let modules = ctx.registry().modules();
        assert!(modules.iter().any(|m| m.name == crate::MODULE_NAME && m.services.len() == 3));
    }
}
