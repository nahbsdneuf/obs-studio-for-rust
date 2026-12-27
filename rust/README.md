# obs-rs workspace

Rust crates of the OBS Studio remake. See `../RUST_PORT.md` for the map to the
C code, the current state and the remaining work.

- `obs-media` - frames, color formats, frame rates, audio, conversions
- `obs-graphics` - math, transforms, software RGBA canvas with fast integer blit paths
- `obs-core` - context, sources, scenes, encoders, outputs, signals, hotkeys, registry, JSON settings, profiles and scene collections
- `obs-builtin` - color/null/tone sources, raw/null encoders, file/null outputs
- `obs-audio` - audio devices: `audio_capture` source and `MonitorSink` playback through `ffmpeg` (ALSA/dshow/avfoundation or `lavfi:` virtual input)
- `obs-capture` - capture sources through `ffmpeg`: `screen_capture`, `window_capture`, `game_capture`, `camera_capture`, `image_source`, `text_source`, `media_source` (x11grab/gdigrab/avfoundation/v4l2/dshow or `lavfi:` virtual input)
- `obs-filters` - filters (`chroma_key`, `color_correction`, `crop`, `scale`, `mask`, `gain`, `noise_gate`) and scene transitions (`cut`, `fade`, `stinger` with a video file or color)
- `obs-ffmpeg` - FFmpeg recording, streaming and replay through the `ffmpeg` binary (video + audio): `ffmpeg_recording`, `ffmpeg_stream` (reconnect, delay), `ffmpeg_replay`
- `obs-services` - streaming services: `twitch`, `youtube`, `rtmp_custom` with presets
- `obs-ui` - native graphical frontend opened by `obs ui` or by `obs` with no arguments (`winit` + `softbuffer`, software framebuffer drawn on the CPU; no HTML, server or browser): preview, scenes/sources docks, audio mixer with faders and meters, scene transitions, controls, properties/transform/filter/settings dialogs, hotkeys, record/stream/replay buttons, `--screenshot` PNG output
- `obs-frontend` - `obs` command line frontend (real-time `record` and `stream`, `collection` and `profile` save/load, `audio devices`, `ui`, capture flags `--screen`, `--camera`, `--media`, `--image`, `--text`)

```sh
cargo test --workspace
cargo run -p obs-frontend -- info
cargo run -p obs-frontend -- record --out demo.mp4 --frames 30
cargo run -p obs-frontend -- stream --url rtmp://host/app/key
cargo run -p obs-frontend -- stream --service twitch --stream-key KEY --frames 60
cargo run -p obs-frontend -- record --out demo.mp4 --frames 45 --replay-out clip.mp4 --replay-ms 1000
cargo run -p obs-frontend -- collection save demo.json
cargo run -p obs-frontend -- record --collection demo.json --out demo.mp4 --frames 30
cargo run -p obs-frontend -- audio devices
cargo run -p obs-frontend -- record --out demo.mp4 --frames 30 --mic "lavfi:sine=frequency=440:sample_rate=48000"
cargo run -p obs-frontend -- record --out demo.mp4 --width 1920 --height 1080 --frames 30 --screen "lavfi:testsrc=size=1920x1080:rate=30" --mic "lavfi:sine=frequency=440:sample_rate=48000"
cargo run -p obs-frontend -- record --out demo.mp4 --text "LIVE" --image logo.png
cargo run -p obs-frontend -- record --out fade.mp4 --frames 45 --demo-switch --transition fade --transition-ms 300
cargo run -p obs-frontend -- record --out key.mp4 --frames 30 --chroma-key 0xFF3050FF
cargo run -p obs-frontend -- ui
cargo run -p obs-frontend -- ui --collection demo.json --settings obs-ui.json
cargo run -p obs-frontend -- ui --screenshot window.png --ui-dialog settings --collection demo.json
```

`obs ui` (or `obs` with no arguments, so a double-click on `obs.exe` works)
opens a native OBS-like window (Scenes and Sources on the left,
preview in the center, Audio Mixer, Scene Transitions and Controls below,
status bar). Recording, streaming, the replay buffer, hotkeys and all
settings come from the window and are saved in the settings JSON file.
`--screenshot` draws the window (or a dialog with `--ui-dialog`) to a PNG
without opening a window.

The MP4/FLV tests need `ffmpeg` and `ffprobe` in `PATH` (or `OBS_FFMPEG` /
`OBS_FFPROBE`). They are skipped when the tools are not found. Audio in
`ffmpeg_recording` needs Unix for now; use `--no-audio` on other systems.
