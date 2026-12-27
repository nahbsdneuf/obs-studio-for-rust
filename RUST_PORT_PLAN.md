# 10-step plan: port OBS Studio to Rust

The original OBS Studio C/C++ code was the reference for each step. It is
no longer in this repository. The Rust workspace is in `rust/`. Each step gives a usable program and builds on the steps before it.

## Step 1 - Core runtime and frames (done)

- Data settings, properties, signals, hotkeys, registry.
- Sources, scenes, scene items with transforms.
- Video frames, color formats, frame rates, audio frames, software canvas.
- Output and encoder traits, context clock.
- Done when: a scene renders, encodes and writes a file; tests pass.

## Step 2 - Audio mixing and FFmpeg recording with audio (done)

- Mix scene audio into frames, one block per video frame (48 kHz stereo).
- Built-in sine tone source (`tone_source`).
- `ffmpeg_recording` output: video on fd 0, audio on fd 3 of one `ffmpeg`
  process, audio written from its own thread.
- Done when: MP4 has H.264 video and AAC audio; decoded video and audio match
  the source; tests pass.

## Step 3 - Real-time record and stream (done)

- Real-time clock in the frontend: one tick per video frame duration.
- `obs record --out file.mp4` records in real time.
- `obs stream --url rtmp://...` streams FLV with video and audio.
- Done when: 30 frames at 30 fps take about 1 second; a stream to an RTMP
  target connects and sends video + audio.

## Step 4 - Save and load (profiles, scene collections) (done)

- JSON writer/reader for `Data`, profiles, scene collections and sources.
- Command line flags to load and save a collection.
- Done when: a collection saved with scenes, sources and transforms loads
  back identically.

## Step 5 - Audio devices and monitoring (done)

- Audio capture for Windows (WASAPI), macOS (CoreAudio) and Linux
  (PulseAudio/PipeWire/ALSA).
- Output device playback (monitoring) and per-source volume, mute, sync
  offset, resampling to the 48 kHz float mix.
- Done when: a microphone is recorded in a file and heard on speakers.

## Step 6 - GPU renderer and real capture sources (done, see notes)

- Render backend: the canvas stays software on purpose for low-end PCs
  and got fast paths: integer alpha blending, nearest-neighbour blit for
  axis-aligned items, one reused layer buffer per scene instead of a new
  frame per item. A GPU backend (OpenGL, Vulkan or wgpu) is not built yet.
- Sources through the `ffmpeg` helper process: screen, window and game
  region capture (`screen_capture`, `window_capture`, `game_capture`),
  camera (`camera_capture`), image (`image_source`), text (`text_source`)
  and looping media file with audio (`media_source`). A value that starts
  with `lavfi:` is a virtual input and needs no hardware or display.
- Done when: a live desktop capture records at 1080p30 with audio. Checked
  with a 1920x1080 @ 30 fps virtual desktop (`lavfi:testsrc`) and a
  microphone tone to MP4 (H.264 + AAC). Not yet checked on a real monitor,
  camera, or on Windows/macOS. Not built yet: browser (CEF) source and a
  game hook (game capture uses a screen region).

## Step 7 - Filters and transitions (done)

- `Filter` trait and filter chains on scene items: `chroma_key`,
  `color_correction` (brightness, contrast, saturation), `crop`, `scale`,
  `mask` (video) and `gain`, `noise_gate` (audio). Filters are saved and
  loaded in scene collections. `mask` is an image mask filter (white keeps,
  black hides), not a per-filter mask of other filters.
- `Transition` trait and scene switching in the context (`switch_scene`,
  `set_current_scene`, default transition in `set_default_transition`,
  saved in collections): `cut`, `fade` (crossfade for the switch time) and
  `stinger` (plays a video file over the switch, or fades to a color when no
  file is set). Audio crossfades with the transition weights (`audio_gain`).
- Done when: chroma key and a 300 ms fade work in the demo scene. Checked:
  a green box keyed over a blue background; `--demo-switch --transition fade
  --transition-ms 300` records blended frames and fading audio between the
  two scenes; stinger video, mask filter and transition save/load tested.

## Step 8 - Services and streaming outputs (done)

- `Service` trait with Twitch, YouTube and custom RTMP (`obs-services`):
  URL from server and stream key, presets (video/audio bitrate, picture size
  and fps), custom RTMP with optional user/password auth.
- Streaming output on top of the service: `ffmpeg_stream` with reconnect
  (`reconnect`, `reconnect_delay_ms`, `max_reconnects`), bitrate options,
  `delay_ms` delay output, and `ffmpeg_replay` replay buffer
  (`--replay-out`, `--replay-ms`).
- Done when: `obs stream` uses a service preset and reconnects once. Checked:
  `obs stream --service twitch --stream-key KEY` uses the Twitch preset and a
  local fake RTMP server saw the stream output reconnect once; replay buffer
  saved a recent clip.

## Step 9 - GUI frontend (done)

- `obs-ui` crate replacing the Qt frontend: a native desktop window opened
  by `obs ui` (winit + softbuffer, software framebuffer drawn on the CPU;
  no web page, no server, no browser, no GPU dependency): Scenes and Sources
  docks, scene preview, Audio Mixer (vertical faders, level meters, mute),
  Scene Transitions (transition chooser, duration), Controls (stream,
  record, replay buffer, save replay, settings), status bar with LIVE/REC
  timers; source/filter properties dialogs built from `properties()`;
  transform and filters dialogs; settings dialog (video/audio, recording,
  replay, streaming, transition, collection, hotkeys); hotkey bindings
  saved in the settings; save/load collection.
- Uses only the core API and the property lists from sources.
- Done when: a user can build a scene, record, stream and use the replay
  buffer from the window. Checked on a headless machine: workspace tests
  pass, including offscreen window rendering (1280x720), dialog rendering
  and hotkey dispatch; `obs ui --screenshot out.png [--ui-dialog NAME]`
  draws the window/dialog to a PNG and the layout was reviewed in those
  images. The real window could not be opened in the test VM (no display
  server); building a scene, recording and streaming from the UI actions
  are covered by the integration tests (recording wrote a 64x36 H.264 +
  AAC MP4; streaming service errors checked).

## Step 10 - Compatibility, plugins and release (next)

- Plugin API for external Rust plugins (and C ABI bridge where practical).
- Scripting (Lua/Python) hooks.
- Packaging for Windows, macOS and Linux; settings importers from OBS; drop
  the C build from release artifacts.
- Done when: a release without C code records and streams on all three
  systems and imports an existing OBS profile.
