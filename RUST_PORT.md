# Rust remake of OBS Studio

This repository is a Rust-only remake of OBS Studio. The Rust workspace lives
in `rust/` and builds with Cargo from the repository root (`Cargo.toml`). The
original OBS Studio C/C++ sources were removed; the Rust crates are the only
source in the repository.

## Crates and their C counterparts

| Rust crate          | Counterpart in the C code              | State |
|---------------------|----------------------------------------|-------|
| `obs-media`         | `libobs/media-io`                      | frames, formats, frame rate, audio, RGBA/BGRA/NV12 conversion |
| `obs-graphics`      | `libobs/graphics`                      | vec/mat4/quat/bounds math, item transform, software RGBA canvas with scaling, rotation and crop, fast integer blit paths for low-end CPUs |
| `obs-core`          | `libobs` core (`obs.c`, sources, scenes, outputs, encoders, data, properties, signals, hotkeys, modules) | sources, scenes, scene items, context and video clock, output/encoder traits, registry, signals, hotkeys |
| `obs-builtin`       | `plugins/*` built-ins                  | `color_source`, `null_source`, `tone_source`, `obs_raw` and `obs_null` encoders, `obs_file` and `obs_null_output` outputs |
| `obs-filters`       | `plugins/obs-filters`, `plugins/obs-transitions` | filters `chroma_key`, `color_correction`, `crop`, `scale`, `mask`, `gain`, `noise_gate`; transitions `cut`, `fade`, `stinger` (video file or color); scene switching with audio crossfade and saved default transition in the context |
| `obs-audio`         | `libobs/audio-monitoring` + audio capture plugins | device list, `audio_capture` source (microphone through `ffmpeg`: ALSA, dshow, avfoundation, or `lavfi:` virtual input), `MonitorSink` speaker playback |
| `obs-capture`       | `linux-capture`, `win-capture`, `mac-capture`, `image-source`, `obs-text`, `obs-ffmpeg` media source | `screen_capture`, `window_capture`, `game_capture`, `camera_capture`, `image_source`, `text_source`, `media_source` through `ffmpeg` (x11grab, gdigrab, avfoundation, v4l2, dshow, or `lavfi:` virtual input) |
| `obs-ffmpeg`        | `plugins/obs-ffmpeg`                   | `ffmpeg_rawvideo` encoder; `ffmpeg_recording` output (pipes RGBA frames and f32le audio into the `ffmpeg` binary: H.264/H.265/VP9 + AAC to MP4, MOV, MKV, WebM, FLV, ... for files and stream URLs); `ffmpeg_stream` output (reconnect, delay); `ffmpeg_replay` output (replay buffer) |
| `obs-services`      | `plugins/rtmp-services`                | streaming services `twitch`, `youtube`, `rtmp_custom` with server URL, stream key, auth and presets (video/audio bitrate, picture size and fps) |
| `obs-ui`            | `frontend/` (Qt) windows and docks     | native graphical frontend opened by `obs ui` or by `obs` with no arguments (`winit` window + `softbuffer`, software framebuffer drawn on the CPU, no HTML/server/browser): preview, scenes/sources docks, audio mixer with faders and meters, scene transitions, controls, dialogs (properties, transform, filters, settings, add scene/source), hotkey bindings, record/stream/replay buttons, collection save/load; `--screenshot` writes the drawn window to a PNG |
| `obs-frontend`      | `frontend/` (Qt)                       | command line frontend `obs`: `version`, `info`, `record`, `stream` (real time), `collection`, `profile`, `audio`, `ui`; capture flags `--screen`, `--camera`, `--media`, `--image`, `--text` |

## API map

- `obs_data_t` -> `obs_core::data::Data` / `Value` (JSON-like map).
- `obs_properties_t` -> `obs_core::properties::Properties`.
- `obs_source_info` + callbacks -> `obs_core::source::Source` trait.
- `obs_scene_t` / `obs_sceneitem_t` -> `Scene` / `SceneItem` (in `obs-core/src/scene.rs`).
- `obs_encoder_info` -> `Encoder` trait; `obs_output_info` -> `Output` trait
  (`on_packet` for video, `on_audio` for one mixed audio block per frame).
- `obs_service_info` -> `Service` trait (server, stream key, URL, presets)
  plus registry `register_service` / `create_service`; the `ffmpeg_stream`
  output uses the URL and preset of a service.
- `obs_output_t::save_replay` -> `Output::save_replay` (`ctx.save_replay`).
- `obs_source_update` -> `OBSContext::update_source` (applies settings and
  stores them for saving); filter updates -> `Scene::update_filter` /
  `remove_filter`. Used by the UI properties dialogs.
- Audio controls per scene item -> `obs_core::AudioSettings` (`volume`,
  `muted`, `sync_offset_ms`) on `SceneItem`; mixer tap -> `AudioSink` trait,
  set on the context with `set_audio_monitor`.
- Settings JSON -> `obs_core::json` (`to_json`, `to_json_pretty`, `from_json`,
  `data_from_json`) and `obs_core::save` (`Profile`, `SceneCollection`).
  No external crate is needed. The context keeps the settings each source
  was created with (`source_settings`), so a collection can be written back.
- `struct obs_transform` -> `obs_graphics::Transform` (position, scale, rotation, crop).
- Video formats `RGBA`, `BGRA`, `NV12`, `I420`, `YUY2`; default work format is RGBA8.
- Colors in settings are `0xRRGGBBAA` (the C code stores `0xAABBGGRR`).
- `OBS_API_VERSION` tracks libobs `33.0.1`.

## How the pipeline runs today

1. A context is created with `VideoInfo` (size, fps, format) and an
   `AudioInfo` (48000 Hz, 2 channels).
2. Sources are created from the registry and placed in a `Scene` with a
   `Transform`.
3. `start_output` creates an output and an encoder.
4. `tick_video` renders each active output's scene into a canvas, converts it
   to the output format, encodes it and sends video packets to the output.
   Then it mixes the scene audio (sources with `mix_audio`) for one video
   frame worth of samples and calls `Output::on_audio`.

`obs record --out demo.mp4 --frames 30` runs this path in real time (one tick
per video frame duration) with a background color source, a scaled, rotated
color box and a 440 Hz `tone_source`. By default it uses `ffmpeg_recording`
+ `ffmpeg_rawvideo`: the output starts an `ffmpeg` process and pipes raw RGBA
frames to its stdin (fd 0) and f32le audio to fd 3. FFmpeg encodes and muxes
the file. Options: `--codec` (default `libx264`), `--crf` (default 20),
`--preset` (default `veryfast`), `--bitrate` (replaces CRF), `--no-audio`,
`--no-realtime`. The container follows the file extension (`.mp4` is added
when the path has none).

`obs stream --url rtmp://host/app/key` uses the same output with
`stream: true`. RTMP/RTMPS/HTTP(S) URLs use `-f flv`; SRT/UDP/RTP URLs use
`-f mpegts`. A local file path (for example `out.flv`) works as a test target.
When `--frames` is 0 it runs until Ctrl+C.

FFmpeg is found through `$OBS_FFMPEG`, else the `ffmpeg` setting, else
`ffmpeg` in `PATH`. The app starts and stops the process itself; the user
never starts `ffmpeg`. This is the same helper-process design as the C
`ffmpeg-mux` tool, so it needs no FFmpeg development libraries. Video and
audio go through separate pipes and writer threads, and FFmpeg gets
`-probesize 32 -analyzeduration 0` so it does not wait for seconds of audio
before it starts encoding. Audio through `ffmpeg_recording` needs a Unix
system for now (fd 3 pipe); `--no-audio` works everywhere.

`--raw` keeps the old raw stream (`obs_file` + `obs_raw`): a 28 byte header
(magic `OBSRAW01`, width, height, fps numerator, fps denominator, format id,
u32 little endian each), then one RGBA frame per packet.

## Save and load

`Profile` holds `name`, `video` (widths, heights, fps, pixel format) and
`audio` (sample rate, channels, sample format). `SceneCollection` holds
`name`, `current_scene` and `sources`: each source has `name`, `id` (source
type), `settings`, and, for scenes, `scene.items` with `source` name,
`visible` and `transform` (`pos`, `scale`, `rotation`, `crop`). Both types
read and write JSON files (`save_file` / `load_file`, `to_json` /
`from_json`, `to_data` / `from_data`). `SceneCollection::from_context` takes
a snapshot of a context and `SceneCollection::apply` rebuilds it in another
context. Applied collections load back identical, including transforms,
visibility and drawing order.

CLI:

```
obs collection save demo.json --width 1280 --height 720 --fps 30
obs collection load demo.json
obs profile save p720.json --width 1280 --height 720 --fps 30
obs profile load p720.json
obs record --collection demo.json --out demo.mp4 --frames 30
obs record --profile p720.json --collection demo.json --out demo.mp4
obs record --out demo.mp4 --save-collection demo.json
```

`--profile` gives video/audio defaults; explicit `--width`, `--height` and
`--fps` win. `--collection` uses the saved scenes instead of the demo scene;
the recorded scene is `current_scene`, or the first scene in the file.

## Audio devices and monitoring

Each scene item has audio controls: `Scene::set_volume` (linear, 0.0..=2.0,
1.0 = 0 dB), `set_muted`, `set_sync_offset_ms` (positive delays the source,
negative skips its start, 0 = in sync) and `set_audio_settings`. The mixer
applies them in `Scene::mix_audio`; the controls are saved in scene
collections (`audio` object per item).

The `obs-audio` crate (Step 5) adds hardware devices through the `ffmpeg`
binary, the same helper-process design as recording:

- `obs audio devices [--input|--output]`: list devices. Linux reads
  PulseAudio/PipeWire (`pactl`) and `/proc/asound/pcm`; Windows uses
  `ffmpeg -f dshow`; macOS uses `ffmpeg -f avfoundation`.
- `audio_capture` source (microphone / line in): `obs record --mic <DEVICE>`
  or `--collection` with an `audio_capture` source. Settings: `device`,
  `sample_rate` (default 48000), `channels` (1 or 2), `ffmpeg`. The reader
  thread buffers the samples; `audio_render` converts channels and resamples
  to the 48 kHz mix (`obs_media::Resampler`). A device name that starts with
  `lavfi:` uses an FFmpeg virtual input, for example
  `--mic "lavfi:sine=frequency=440:sample_rate=48000"`; it needs no hardware.
- Monitoring: `--monitor` (and `--monitor-device <DEVICE>`) plays the mixed
  scene audio on the speakers while recording or streaming. It uses
  `obs_audio::MonitorSink` through `ctx.set_audio_monitor(scene, sink)`. The
  monitor gets the same mixed block as the output; a scene that feeds several
  outputs or the monitor is mixed once per frame.

Audio through `ffmpeg_recording` needs Unix (fd 3). Monitor playback is
wired for Linux (ALSA) for now; capture argument builders exist for Windows
(DirectShow) and macOS (AVFoundation) but are not tested on those systems.

## Capture sources and the fast canvas (Step 6)

All live inputs run through the `ffmpeg` binary, the same helper-process
design as audio capture and recording, so no system capture headers are
needed. Each source has one reader thread that keeps only the newest frame
and drops older frames; a slow machine loses frames instead of building
delay. A value that starts with `lavfi:` is an FFmpeg virtual input, for
example `lavfi:testsrc=size=1280x720:rate=30`. It needs no display, camera
or GPU.

- `screen_capture`: `display` (`lavfi:<filter>` or a display name), `x`,
  `y`, `width`, `height`, `fps`. Linux: X11 (`x11grab`, default `:0.0`),
  Windows: GDI (`gdigrab`, `desktop`), macOS: AVFoundation (default screen
  `1`).
- `window_capture`: same settings plus `window` (title, Windows GDI only).
  Linux and macOS have no grab-by-title in FFmpeg: use `x`, `y`, `width`,
  `height` for the window region.
- `game_capture`: same display capture with a region. A real game hook
  (OpenGL/Vulkan/DirectX) is not built yet.
- `camera_capture`: `device` (`lavfi:<filter>`, `/dev/videoN`, a dshow name,
  or an AVFoundation index), `width`, `height`, `fps`.
- `image_source`: `file` (any format FFmpeg reads), optional `width` and
  `height` to load at a fixed size; otherwise the native size from
  `ffprobe`. The image is decoded once and then blitted as integers.
- `text_source`: `text` (multi-line with `\n`), `color` (`0xRRGGBBAA`),
  `size` (pixel scale, default 3), `x`, `y`. Uses a built-in 5x7 bitmap
  font, no font file; the text bitmap is built once and cached.
- `media_source`: `file`, `width`, `height`, `loop` (default true), `audio`
  (default true). Video is scaled, letterboxed and looped; audio runs in a
  second `ffmpeg` process and is mixed like a microphone.

CLI:

```
obs record --out demo.mp4 --screen :0.0 --mic default
obs record --out demo.mp4 --width 1920 --height 1080 --frames 30 \
    --screen "lavfi:testsrc=size=1920x1080:rate=30" \
    --mic "lavfi:sine=frequency=440:sample_rate=48000"
obs record --out demo.mp4 --image logo.png --text "LIVE"
obs record --out demo.mp4 --media clip.mp4
obs record --out demo.mp4 --camera "lavfi:testsrc=size=640x360:rate=30"
```

Any capture flag replaces the demo scene (background and box) with a clean
scene: screen, camera, media, image, text, then the tone source unless
`--no-audio`. Capture sources can also be saved and loaded in collections.

Low-end PCs: the canvas is still software, but the hot paths are fast.
Opaque pixels are copied as 4 bytes, translucent pixels use integer alpha
blending, axis-aligned items (no rotation, no crop) use nearest-neighbour
sampling without per-pixel floating point math, and a scene reuses one layer
buffer instead of allocating a full frame for every item on every frame.
Full-screen opaque sources (color, screen, camera, media) report
`fills_canvas()` and draw straight into the output frame without a layer
buffer; transparent sources (text, image) blit with integer alpha blending
so the picture below stays visible.
Capture processes write raw RGBA frames that the source copies or scales
with integers; no GPU or GPU driver is needed.

## Filters and transitions (Step 7)

Every scene item has a filter chain, like the audio controls of Step 5.
`Scene::add_filter(item, filter, &settings)` appends a filter;
`filter_count`, `clear_filters` and `SceneItem::filter_ids` inspect it.
Video filters run on the item layer picture after `video_render`, audio
filters run on the item audio block before volume, mute and sync offset.
Filters are created through the registry (`register_filter` /
`create_filter`) and are saved in scene collections (`filters` array per
item: `id` and `settings`).

- `chroma_key`: settings `color` (`0xRRGGBBAA`, default green), `similarity`
  (default 0.10), `smoothness` (default 0.08). Colors close to the key color
  become transparent.
- `color_correction`: `brightness` (-1..1), `contrast` (0..4), `saturation`
  (0..4). Brightness and contrast use a 256-entry lookup table.
- `crop`: `left`, `top`, `right`, `bottom` pixels become transparent.
- `scale`: `scale` factor around the center (below 1 leaves transparent
  space, above 1 zooms in).
- `mask`: image mask filter, `file` (mask image, decoded once through
  `ffmpeg`), optional `width`/`height`, `invert` (default false). White parts
  of the mask show the picture, black parts hide it; the mask is sampled
  nearest-neighbour and multiplies alpha by mask brightness. This is a mask
  filter, not a per-filter mask of other filters.
- `gain`: `db` (-60..30): level change in decibels (-6 dB = half).
- `noise_gate`: `threshold_db`, `attack_ms`, `release_ms`: silences audio
  below the threshold with a smooth open and close.

Scene switching: `ctx.switch_scene(scene, transition_id, duration_ms, &settings)`
and `ctx.set_current_scene(scene)` (no transition). Outputs that show the
old current scene follow the switch. `tick_video` renders the old and the
new scene picture and blends them while the switch time runs; a cut, a
length of 0, or a switch without outputs changes at once. During a fade or
stinger the audio of the old and the new scene is mixed with the transition
weights from `Transition::audio_gain` (linear for fade, fades out to
`transition_point` and in after it for stinger).

The default transition (id, length, settings) lives in the context:
`ctx.set_default_transition(id, duration_ms, &settings)` validates the id
and `ctx.default_transition()` reads it. Scene collections save it as a
`transition` object and apply it on load; old files without the key get a
cut, and unknown ids fail when the collection is applied.

- `cut`: instant.
- `fade`: crossfade, linear in time (300 ms at 30 fps gives 9 blended steps).
- `stinger`: `file` (stinger video, default empty), `color`
  (`0xRRGGBBAA`, default black), `transition_point` (default 0.5). With a
  file the video plays through an `ffmpeg` raw video pipe over the old
  scene before the point and over the new scene after it (the video loops,
  is scaled to the canvas and alpha-blended). Without a file, or when the
  video does not start, it fades to the color and then to the new scene.

CLI (`record` and `stream`):

```
obs record --out fade.mp4 --frames 45 --demo-switch --transition fade --transition-ms 300
obs record --out stinger.mp4 --frames 45 --demo-switch --transition stinger --stinger-file intro.mp4
obs record --out key.mp4 --frames 30 --chroma-key 0xFF3050FF --mask mask.png
obs record --out gain.mp4 --frames 30 --gain-db -6
```

`--demo-switch` builds a second scene `Scene B` and switches from `Scene`
to it at `--switch-frame` (default 15) with the chosen transition (default
`fade`, 300 ms). `--transition`, `--transition-ms`, `--stinger-file` and
`--stinger-color` also set the default transition (saved by
`collection save`). `--chroma-key` adds the key filter to the top video
item, `--mask` adds the mask filter to the top video item, `--gain-db`
adds the gain filter to the top audio item.

## Services and streaming outputs (Step 8)

`Service` trait (`obs-core/src/service.rs`): `server()`, `stream_key()`,
`url()`, `video_bitrate()`, `audio_bitrate()`, `recommended_output()`
(`width, height, fps`), `properties()`, `update`, `settings`. Services are
registered in the registry (`register_service` / `create_service`) and the
`obs-services` crate (`plugins/rtmp-services` counterpart) adds three:

- `twitch`: `rtmp://live.twitch.tv/app/`, 6000k video, 160k audio,
  1920x1080 at 30 fps.
- `youtube`: `rtmp://a.rtmp.youtube.com/live2/`, 4000k video, 128k audio,
  1920x1080 at 30 fps.
- `rtmp_custom`: any RTMP server (default `rtmp://localhost:1935/live`),
  optional `use_auth` with `username`/`password` in the URL, 2500k video,
  160k audio, keeps the size and fps of the profile or command line.

All take `stream_key`, `server`, `bitrate` and `audio_bitrate` settings
(empty bitrate = use the preset value).

`obs stream --service twitch --stream-key KEY` builds the service through
the registry and uses its URL. Where the command line gives no `--bitrate`,
`--crf`, `--audio-bitrate`, `--width`, `--height`, `--fps` or `--profile`,
the service preset fills them in.

Outputs in `obs-ffmpeg`:

- `ffmpeg_stream`: the FFmpeg recorder plus reconnect and delay.
  `reconnect` (default true), `reconnect_delay_ms` (default 2000),
  `max_reconnects` (default 3), `delay_ms` (default 0, highest 60000). On a
  lost connection it stops FFmpeg, drops frames while it waits, starts a
  new FFmpeg process for the same URL and sends the newest video frame and
  audio block to it. With `delay_ms` video and audio go out later; delayed
  frames wait in memory, so keep the delay and picture size small on
  low-end PCs. `obs stream` uses this output; `--no-reconnect`,
  `--reconnect-delay`, `--max-reconnects` and `--delay-ms` set the options.
- `ffmpeg_replay`: replay buffer. Records rolling 1 s MP4 segments into a
  temporary folder with FFmpeg's `segment` muxer (`-segment_wrap` keeps the
  last `replay_ms`, default 10000) and `save_replay(path)` joins them with
  FFmpeg's `concat` demuxer (`-c copy`, no re-encode) and keeps recording.
  In the CLI, `--replay-out PATH --replay-ms MS` on `record` or `stream`
  runs the replay output next to the main output and saves the clip at the
  end. The replay buffer encodes the frames a second time (CPU cost).

```
obs stream --service twitch --stream-key live_key --frames 60
obs stream --service youtube --stream-key KEY --bitrate 3000k
obs stream --service rtmp_custom --server rtmp://host/live --stream-key k --frames 60
obs record --out demo.mp4 --frames 45 --replay-out clip.mp4 --replay-ms 1000
```

Checked: the Twitch preset has 6000k/160k and 1920x1080 at 30 fps; a local
fake RTMP server that breaks the first handshake saw the stream output
connect again; the replay buffer wrote a valid H.264 clip that holds only
the recent part of the run.

## GUI frontend (Step 9)

`obs ui` (crate `obs-ui`) replaces the Qt windows with a native desktop
window on low-end PCs. It is pure Rust: `winit` opens the window, `softbuffer`
hands the pixels to the operating system, and the UI itself (docks, preview,
mixer, dialogs) is drawn on the CPU into a `u32` framebuffer by `ui.rs` and
`ui_view.rs` with the 5x7 bitmap font. There is no HTML, no server and no
browser, and no GPU toolkit is needed.

```
obs ui [--settings obs-ui.json] [--collection file.json]
obs ui --screenshot out.png [--ui-dialog settings|addscene|addsource|props|transform|filters]
```

The window layout follows OBS Studio:

- Left column: **Scenes** dock (list, click to switch with the default
  transition, `+` / `-` toolbar) and **Sources** dock (list topmost first,
  click to select, `o` / `-` visibility toggle, toolbar `+` add source
  dialog, `-` remove source, `^` / `v` reorder, `Prop` properties, `Filt`
  filters, `Xfrm` transform).
- Center: **Preview** toolbar and the current scene, letterboxed to the
  video aspect ratio, downscaled with nearest-neighbour sampling, red
  frame while recording or streaming. Previews show cuts; transitions play
  on the outputs.
- Bottom: **Audio Mixer** (one strip per audio item of the current scene:
  name, dB readout, vertical fader -60..+6 dB, level meter with green /
  yellow / red segments, MUTE button), **Scene Transitions** (transition
  chooser `<` / `>` and editable duration in ms, Enter to apply),
  **Controls** (Start/Stop Streaming, Start/Recording, Start/Stop Replay
  Buffer, Save Replay, disabled Start Virtual Camera and Studio Mode,
  Settings).
- Status bar: `LIVE: hh:mm:ss`, `REC: hh:mm:ss` (red while active) and the
  video format.
- Dialogs: Add Scene, Add Source (source type list and name), Properties
  built from `Source::properties` / `Filter::properties` (bool, int, float,
  text, list, color, path) applied through `update_source` /
  `update_filter`, Transform (x, y, scale, rotation, crop), Filters (add,
  edit, remove), Settings (tabs: Video, Audio, Recording, Streaming,
  Transition, Collection, Hotkeys). Text fields accept typing,
  Backspace, Tab between fields, Enter = OK, Escape = cancel.
- Hotkeys: the Hotkeys tab binds combos (`F5`, `Ctrl+R`, `Ctrl+Shift+F9`,
  ...) to start/stop recording, start/stop streaming, start/stop replay,
  save replay or switch to a scene. Bindings are saved in the settings JSON
  and work while the window has focus; the actions are also registered in
  the context hotkey list.
- Record, stream, replay: the buttons and hotkeys drive the same `UiApp`
  actions as the tests: `ffmpeg_recording` to `<record dir>/record-<time>.mp4`,
  `ffmpeg_stream` through the chosen service (Twitch/YouTube need a stream
  key) or URL, `ffmpeg_replay` to a temp folder with `save_replay` writing
  `<record dir>/replay-<time>.mp4`. The window loop ticks the context at the
  video frame rate while an output runs.
- `--screenshot <PATH>` draws the window offscreen at 1280x720 and writes a
  PNG (stored deflate, no external crate), so the layout can be checked on
  machines without a display; `--ui-dialog` opens one dialog first.

`UiApp::action` takes JSON-like `Data` with an `op` key (`scene_add`,
`scene_remove`, `scene_switch`, `item_add`, `item_remove`, `item_move`,
`item_visible`, `item_transform`, `item_audio`, `source_add`,
`source_remove`, `source_update`, `filter_add`, `filter_clear`,
`filter_remove`, `filter_update`, `transition`, `record_start`,
`record_stop`, `stream_start`, `stream_stop`, `replay_start`, `replay_stop`,
`replay_save`, `settings_update`, `collection_save`, `collection_load`).

Checked: `cargo test --workspace` passes (native UI offscreen render of the
window and every dialog, click and dialog flows, hotkey dispatch, fader
drag, recording and streaming errors); screenshots of the window and all
dialogs were reviewed. The real window could not be opened in the test VM
(no display server), so mouse/keyboard handling in a live window and
hotkeys with a real keyboard are untested.

Not in the UI yet: drag-and-drop and on-canvas handles for transforms,
multi-select, preview during transitions, a virtual camera output, Studio
Mode, and scrolling for very long property/hotkey lists.

## Status: what is not there yet

This is a base, not a finished OBS. Still missing, in rough order:

1. Audio device I/O is done through `ffmpeg` helper processes (ALSA,
   dshow, avfoundation) and monitoring is wired for Linux/ALSA. Still
   missing: native WASAPI/CoreAudio/PulseAudio backends, Windows/macOS
   monitor playback, per-source monitoring modes and volume in dB, audio
   filters (gain, noise gate, compressor).
2. A GPU renderer (OpenGL, D3D11, Metal, Vulkan) behind the canvas. The
   software canvas has fast integer paths and is the default on purpose
   (low-end PCs often have a weak or no GPU); rotated items still use
   floating point bilinear sampling.
3. Recording and streaming through the `ffmpeg` binary work with audio
   (files and RTMP/SRT style URLs), with reconnect, a delay output and a
   replay buffer (`ffmpeg_stream`, `ffmpeg_replay`). Still missing:
   in-process libav/libx264 bindings (GPU encoders like
   NVENC/QSV/AMF/VideoToolbox, hardware frames) and RTMP servers; the
   replay buffer costs extra CPU and the delay output holds frames in RAM.
4. Capture gaps: browser (CEF) source, a real game hook (game capture
   uses a screen region), window grab by title on Linux/macOS, and native
   capture backends that avoid the `ffmpeg` helper process.
5. Services: Twitch, YouTube and custom RTMP with presets are in
   `obs-services`; still missing: a full service list (more providers and
   ingest servers), service updates from the network, OAuth login.
6. Filter and transition gaps: the native filter types of the C plugins
   beyond `chroma_key`, `color_correction`, `crop`, `scale`, `mask`, `gain`
   and `noise_gate`, and per-filter masks (masks of other filters; the
   `mask` filter is an image mask only).
7. Importers for existing OBS profiles/collections (JSON files in the OBS
   format).
8. GUI gaps: the `obs ui` native window works (preview, docks, mixer with
   faders and meters, scene transitions, replay buffer, properties,
   transform, filters, settings, hotkeys, record/stream) but has no
   drag-and-drop, on-canvas transform handles, multi-select, virtual camera,
   Studio Mode, tray icon, preview during transitions, or scrolling for
   long lists.
9. Plugin loading for external (non built-in) plugins and scripting (Lua,
   Python).

## Build and check

```
cargo test --workspace
cargo run -p obs-frontend -- record --out demo.mp4 --frames 30
cargo run -p obs-frontend -- stream --url rtmp://host/app/key
cargo run -p obs-frontend -- audio devices
cargo run -p obs-frontend -- record --out demo.mp4 --mic "lavfi:sine=frequency=440:sample_rate=48000"
cargo run -p obs-frontend -- record --out demo.mp4 --width 1920 --height 1080 --frames 30 \
    --screen "lavfi:testsrc=size=1920x1080:rate=30" --mic "lavfi:sine=frequency=440:sample_rate=48000"
cargo run -p obs-frontend -- record --out demo.mp4 --text "LIVE" --image logo.png
cargo run -p obs-frontend -- record --out fade.mp4 --frames 45 --demo-switch --transition fade --transition-ms 300
cargo run -p obs-frontend -- record --out key.mp4 --frames 30 --chroma-key 0xFF3050FF
cargo run -p obs-frontend -- record --out demo.mp4 --frames 45 --replay-out clip.mp4 --replay-ms 1000
cargo run -p obs-frontend -- stream --service twitch --stream-key KEY --frames 60
cargo run -p obs-frontend -- ui --collection demo.json
cargo run -p obs-frontend -- ui --screenshot window.png --collection demo.json
```

See `RUST_PORT_PLAN.md` for the 10-step plan to the full port.
