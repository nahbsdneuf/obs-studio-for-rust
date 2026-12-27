# OBS Studio for Rust

A Rust-only remake of OBS Studio for live streaming and screen recording.
The app uses a native desktop window (`winit` + `softbuffer`, software
framebuffer drawn on the CPU). It has no HTML, server, or browser.

All source code is in `rust/`. The workspace has 11 crates:

- `obs-core` - context, sources, scenes, encoders, outputs, signals, hotkeys, profiles
- `obs-media` - frames, color formats, frame rates, audio, conversions
- `obs-graphics` - math, transforms, software canvas with fast blit paths
- `obs-builtin` - color/null/tone sources, raw/null encoders, file/null outputs
- `obs-ui` - native graphical frontend: preview, scenes/sources, mixer, transitions, dialogs, hotkeys
- `obs-frontend` - `obs` command line frontend: `ui` (also runs with no arguments), `record`, `stream`, `collection`, `profile`, `audio`
- `obs-capture` - screen, window, game, camera, image, text and media sources through `ffmpeg`
- `obs-audio` - audio devices and monitoring through `ffmpeg`
- `obs-filters` - filters and scene transitions
- `obs-ffmpeg` - recording, streaming and replay buffer through the `ffmpeg` binary
- `obs-services` - Twitch, YouTube and custom RTMP

See `RUST_PORT.md` for the crate details and the map to the original OBS code,
and `rust/README.md` for build and run commands.

## Build and run

The installed app has `ffmpeg.exe` and `ffprobe.exe` next to `obs.exe`.
When you build from source, `ffmpeg` must be in `PATH` (or set `OBS_FFMPEG`).

```sh
cargo build --release -p obs-frontend
cargo run --release -p obs-frontend -- ui
```

`obs ui` (or `obs.exe` with no arguments, so a double-click works) opens the
native window.

## Windows installer

The release page has `obs-setup-windows-x86_64.exe`. It installs `obs.exe`,
`ffmpeg.exe` and `ffprobe.exe` into one folder, adds Start Menu and desktop
shortcuts, and adds an uninstaller. `obs.exe` also has the app icon.

The installer is built by the release workflow from `installer/obs-setup.iss`
(Inno Setup 6). The icon is `installer/assets/obs.ico`.
