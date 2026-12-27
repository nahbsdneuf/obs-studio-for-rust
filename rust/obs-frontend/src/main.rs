//! CLI frontend for the Rust OBS remake.
//!
//! The Qt frontend becomes a separate UI crate later. This binary gives a
//! way to drive the core from a terminal: inspect the context, record a test
//! scene to a video file, or stream it to a URL. Both run in real time.

use obs_core::data;
use obs_core::prelude::*;
use obs_core::{Profile, SceneCollection, OBS_API_VERSION, OBS_RUST_VERSION};
use std::process::ExitCode;
use std::time::{Duration, Instant};

type CmdResult = std::result::Result<(), String>;

const HELP: &str = "\
obs - OBS Studio (Rust remake), command line frontend

USAGE:
    obs version                         Show version information
    obs info                            Show video/audio defaults and modules
    obs record [OPTIONS]                Record a demo scene to a video file
    obs stream [OPTIONS]                Stream a demo scene to a URL
    obs collection save <PATH> [OPTIONS]
                                        Save the demo scene as a JSON scene
                                        collection (scenes, sources, transforms)
    obs collection load <PATH>          Load a scene collection and show it
    obs profile save <PATH> [OPTIONS]   Save video/audio settings as JSON
    obs profile load <PATH>             Load a profile and show it
    obs audio devices [--input|--output]
                                        List capture and playback devices
    obs                                 Open the native graphical frontend
                                        (same as `obs ui`, for a double-click)
    obs ui [OPTIONS]                    Open the native graphical frontend
                                        (desktop window: preview, scenes,
                                        sources, mixer, properties, settings,
                                        hotkeys, record/stream/replay
                                        buttons). See `obs ui --help` for
                                        options
    obs help                            Show this help

RECORD / STREAM OPTIONS (both run in real time):
    --out <PATH>                        Output file (record; required)
    --url <URL>                         Stream URL (stream), for example
                                        rtmp://host:1935/live/key
    --service <ID>                      Stream with a service preset instead of
                                        --url: twitch, youtube or rtmp_custom.
                                        The preset sets URL, bitrate, audio
                                        bitrate and (Twitch/YouTube) 1920x1080
                                        at 30 fps when no profile or size/fps
                                        flags are given
    --stream-key <KEY>                  Stream key for --service
    --server <URL>                      Server URL for --service
    --no-reconnect                      stream: stop when the connection is
                                        lost instead of reconnecting
    --reconnect-delay <MS>              stream: wait before a reconnect (2000)
    --max-reconnects <N>                stream: reconnect attempts (default 3)
    --delay-ms <MS>                     stream: delay video and audio by this
                                        time, highest 60000 (default 0)
    --replay-out <PATH>                 Save the last --replay-ms of the
                                        recording or stream to this file at the
                                        end (replay buffer)
    --replay-ms <MS>                    Replay buffer length (default 10000)
    --frames <N>                        Frames to send (record default 30,
                                        stream default 0 = until stopped)
    --width <W> --height <H>            Frame size (default 640x360)
    --fps <N>                           Frames per second (default 30)
    --codec <NAME>                      FFmpeg video encoder (default libx264)
    --crf <N>                           Quality, lower is better (default 20)
    --preset <NAME>                     x264/x265 speed preset (default veryfast)
    --bitrate <RATE>                    Target bitrate, e.g. 6M (replaces --crf)
    --audio-bitrate <RATE>              Audio bitrate, e.g. 160k
    --no-audio                          No tone source, no audio track
    --no-realtime                       Render as fast as possible
    --raw                               record only: write the old uncompressed
                                        .raw stream (obs_file + obs_raw)
    --collection <PATH>                 Use a saved scene collection instead
                                        of the demo scene
    --save-collection <PATH>            Save the scene collection used by this
                                        run to a JSON file
    --profile <PATH>                    Use video/audio settings from a saved
                                        profile (explicit size/fps flags win)
    --mic <DEVICE>                      Add a microphone (audio_capture source)
                                        to the scene. A device name that starts
                                        with lavfi: uses an FFmpeg virtual input,
                                        e.g. lavfi:sine=frequency=440:sample_rate=48000
    --monitor                           Play the mixed scene audio on the
                                        default output device while recording
                                        or streaming (Linux/ALSA for now)
    --monitor-device <DEVICE>           Output device for --monitor
    --screen <DISPLAY>                  Capture the screen (screen_capture) instead
                                        of the demo scene. A value that starts
                                        with lavfi: uses an FFmpeg virtual input,
                                        e.g. lavfi:testsrc=size=1280x720:rate=30
    --camera <DEVICE>                   Add a camera (camera_capture); lavfi: works
    --media <PATH>                      Add a looping media file (media_source)
    --image <PATH>                      Add an image file (image_source)
    --text <TEXT>                       Add a text source (text_source)
    --transition <ID>                   Default transition (saved in the
                                        collection) and transition for
                                        --demo-switch: cut, fade (default)
                                        or stinger
    --transition-ms <N>                 Transition time in ms (default 300)
    --stinger-file <PATH>               Stinger video file (stinger only)
    --stinger-color <COLOR>             Stinger color when no video file is
                                        set (0xRRGGBBAA, default black)
    --mask <PATH>                       Add an image mask filter to the top
                                        video item (white = show, black = hide)
    --demo-switch                       Demo: build scene `Scene B` and switch
                                        to it at frame --switch-frame (default 15)
    --switch-frame <N>                  Frame where --demo-switch switches
    --chroma-key <COLOR>                Add a chroma key filter (0xRRGGBBAA) to
                                        the top video item, e.g. 0xFF3050FF
    --gain-db <DB>                      Add a gain filter (dB) to the top audio
                                        item, e.g. -6

    The container follows the --out extension: .mp4, .mov, .mkv, .flv, ...
    A path without extension gets .mp4 (unless --raw is given).
    FFmpeg is taken from $OBS_FFMPEG, else from PATH. The app starts it when
    the recording or stream starts and closes it when it ends.
";

const TONE_FREQUENCY: f64 = 440.0;
const TONE_VOLUME: f64 = 0.2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("version") | Some("--version") | Some("-V") => cmd_version(),
        Some("info") => cmd_info(),
        Some("record") => cmd_record(&args[1..]),
        Some("stream") => cmd_stream(&args[1..]),
        Some("collection") => cmd_collection(&args[1..]),
        Some("profile") => cmd_profile(&args[1..]),
        Some("audio") => cmd_audio(&args[1..]),
        Some("ui") => obs_ui::run(&args[1..]),
        None => obs_ui::run(&[]),
        Some("help") | Some("--help") | Some("-h") => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some(other) => Err(format!("unknown command `{other}`; run `obs help`")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

fn register_all(ctx: &mut OBSContext) {
    obs_builtin::register(ctx);
    obs_ffmpeg::register(ctx);
    obs_audio::register(ctx);
    obs_capture::register(ctx);
    obs_filters::register(ctx);
    obs_services::register(ctx);
}

fn new_context() -> OBSContext {
    let mut ctx = OBSContext::with_defaults();
    register_all(&mut ctx);
    ctx
}

fn cmd_version() -> CmdResult {
    println!("obs-rs {OBS_RUST_VERSION} (Rust remake of OBS Studio)");
    println!("libobs API compatibility: {OBS_API_VERSION}");
    let ffmpeg = std::env::var("OBS_FFMPEG")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| obs_core::bundled_tool("ffmpeg"))
        .unwrap_or_else(|| "ffmpeg".to_string());
    match obs_ffmpeg::ffmpeg_available(&ffmpeg) {
        true => println!("ffmpeg: {ffmpeg} (found)"),
        false => println!("ffmpeg: {ffmpeg} (not found; FFmpeg recording is unavailable)"),
    }
    Ok(())
}

fn cmd_info() -> CmdResult {
    let ctx = new_context();
    let video = ctx.video();
    let audio = ctx.audio();
    println!(
        "video: {}x{} @ {} fps, format {}",
        video.output_width,
        video.output_height,
        video.fps,
        video.format.name()
    );
    println!(
        "audio: {} Hz, {} channels, {:?}",
        audio.sample_rate, audio.channels, audio.format
    );
    println!("modules:");
    for module in ctx.registry().modules() {
        println!("  {} - {}", module.name, module.description);
        println!("    sources:  {}", join_or_dash(&module.sources));
        if !module.filters.is_empty() {
            println!("    filters:  {}", join_or_dash(&module.filters));
        }
        if !module.transitions.is_empty() {
            println!("    transitions: {}", join_or_dash(&module.transitions));
        }
        if !module.services.is_empty() {
            println!("    services: {}", join_or_dash(&module.services));
        }
        println!("    encoders: {}", join_or_dash(&module.encoders));
        println!("    outputs:  {}", join_or_dash(&module.outputs));
    }
    println!("hotkeys: {}", ctx.hotkeys().len());
    println!("sources in context: {}", ctx.source_names().len());
    Ok(())
}

fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "-".to_string()
    } else {
        items.join(", ")
    }
}

fn parse_arg<T: std::str::FromStr>(
    args: &[String],
    i: &mut usize,
    name: &str,
) -> std::result::Result<T, String> {
    *i += 1;
    let raw = args
        .get(*i)
        .ok_or_else(|| format!("missing value for {name}"))?;
    raw.parse::<T>()
        .map_err(|_| format!("invalid value `{raw}` for {name}"))
}

/// Options shared by `record` and `stream`.
struct Options {
    out: Option<String>,
    url: Option<String>,
    frames: Option<u64>,
    width: u32,
    height: u32,
    fps: u32,
    width_set: bool,
    height_set: bool,
    fps_set: bool,
    collection: Option<String>,
    save_collection: Option<String>,
    profile: Option<String>,
    mic: Option<String>,
    screen: Option<String>,
    camera: Option<String>,
    media: Option<String>,
    image: Option<String>,
    text: Option<String>,
    transition: Option<String>,
    transition_ms: u64,
    transition_ms_set: bool,
    stinger_file: Option<String>,
    stinger_color: Option<u32>,
    mask: Option<String>,
    demo_switch: bool,
    switch_frame: Option<u64>,
    chroma_key: Option<u32>,
    gain_db: Option<f64>,
    service: Option<String>,
    stream_key: Option<String>,
    server: Option<String>,
    no_reconnect: bool,
    reconnect_delay_ms: Option<u64>,
    max_reconnects: Option<u32>,
    delay_ms: u64,
    replay_out: Option<String>,
    replay_ms: u64,
    monitor: bool,
    monitor_device: Option<String>,
    raw: bool,
    no_audio: bool,
    realtime: bool,
    codec: Option<String>,
    preset: Option<String>,
    crf: Option<i64>,
    bitrate: Option<String>,
    audio_bitrate: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            out: None,
            url: None,
            frames: None,
            width: 640,
            height: 360,
            fps: 30,
            width_set: false,
            height_set: false,
            fps_set: false,
            collection: None,
            save_collection: None,
            profile: None,
            mic: None,
            screen: None,
            camera: None,
            media: None,
            image: None,
            text: None,
            transition: None,
            transition_ms: 300,
            transition_ms_set: false,
            stinger_file: None,
            stinger_color: None,
            mask: None,
            demo_switch: false,
            switch_frame: None,
            chroma_key: None,
            gain_db: None,
            service: None,
            stream_key: None,
            server: None,
            no_reconnect: false,
            reconnect_delay_ms: None,
            max_reconnects: None,
            delay_ms: 0,
            replay_out: None,
            replay_ms: 10_000,
            monitor: false,
            monitor_device: None,
            raw: false,
            no_audio: false,
            realtime: true,
            codec: None,
            preset: None,
            crf: None,
            bitrate: None,
            audio_bitrate: None,
        }
    }
}

fn parse_options(args: &[String]) -> std::result::Result<Options, String> {
    let mut o = Options::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                o.out = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --out".to_string())?
                        .clone(),
                );
            }
            "--url" => {
                i += 1;
                o.url = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --url".to_string())?
                        .clone(),
                );
            }
            "--frames" => o.frames = Some(parse_arg(args, &mut i, "--frames")?),
            "--width" => {
                o.width = parse_arg(args, &mut i, "--width")?;
                o.width_set = true;
            }
            "--height" => {
                o.height = parse_arg(args, &mut i, "--height")?;
                o.height_set = true;
            }
            "--fps" => {
                o.fps = parse_arg(args, &mut i, "--fps")?;
                o.fps_set = true;
            }
            "--collection" => o.collection = Some(parse_arg(args, &mut i, "--collection")?),
            "--save-collection" => {
                o.save_collection = Some(parse_arg(args, &mut i, "--save-collection")?)
            }
            "--profile" => o.profile = Some(parse_arg(args, &mut i, "--profile")?),
            "--mic" => o.mic = Some(parse_arg(args, &mut i, "--mic")?),
            "--screen" => o.screen = Some(parse_arg(args, &mut i, "--screen")?),
            "--camera" => o.camera = Some(parse_arg(args, &mut i, "--camera")?),
            "--media" => o.media = Some(parse_arg(args, &mut i, "--media")?),
            "--image" => o.image = Some(parse_arg(args, &mut i, "--image")?),
            "--text" => o.text = Some(parse_arg(args, &mut i, "--text")?),
            "--transition" => o.transition = Some(parse_arg(args, &mut i, "--transition")?),
            "--transition-ms" => {
                o.transition_ms = parse_arg(args, &mut i, "--transition-ms")?;
                o.transition_ms_set = true;
            }
            "--stinger-file" => o.stinger_file = Some(parse_arg(args, &mut i, "--stinger-file")?),
            "--stinger-color" => {
                let raw: String = parse_arg(args, &mut i, "--stinger-color")?;
                o.stinger_color = Some(parse_color(&raw)?);
            }
            "--mask" => o.mask = Some(parse_arg(args, &mut i, "--mask")?),
            "--demo-switch" => o.demo_switch = true,
            "--switch-frame" => o.switch_frame = Some(parse_arg(args, &mut i, "--switch-frame")?),
            "--chroma-key" => {
                let raw: String = parse_arg(args, &mut i, "--chroma-key")?;
                o.chroma_key = Some(parse_color(&raw)?);
            }
            "--gain-db" => o.gain_db = Some(parse_arg(args, &mut i, "--gain-db")?),
            "--service" => o.service = Some(parse_arg(args, &mut i, "--service")?),
            "--stream-key" => o.stream_key = Some(parse_arg(args, &mut i, "--stream-key")?),
            "--server" => o.server = Some(parse_arg(args, &mut i, "--server")?),
            "--no-reconnect" => o.no_reconnect = true,
            "--reconnect-delay" => {
                o.reconnect_delay_ms = Some(parse_arg(args, &mut i, "--reconnect-delay")?)
            }
            "--max-reconnects" => {
                o.max_reconnects = Some(parse_arg(args, &mut i, "--max-reconnects")?)
            }
            "--delay-ms" => o.delay_ms = parse_arg(args, &mut i, "--delay-ms")?,
            "--replay-out" => o.replay_out = Some(parse_arg(args, &mut i, "--replay-out")?),
            "--replay-ms" => o.replay_ms = parse_arg(args, &mut i, "--replay-ms")?,
            "--monitor" => o.monitor = true,
            "--monitor-device" => {
                o.monitor_device = Some(parse_arg(args, &mut i, "--monitor-device")?)
            }
            "--codec" => o.codec = Some(parse_arg(args, &mut i, "--codec")?),
            "--preset" => o.preset = Some(parse_arg(args, &mut i, "--preset")?),
            "--crf" => o.crf = Some(parse_arg(args, &mut i, "--crf")?),
            "--bitrate" => o.bitrate = Some(parse_arg(args, &mut i, "--bitrate")?),
            "--audio-bitrate" => o.audio_bitrate = Some(parse_arg(args, &mut i, "--audio-bitrate")?),
            "--raw" => o.raw = true,
            "--no-audio" => o.no_audio = true,
            "--no-realtime" => o.realtime = false,
            other => return Err(format!("unknown option `{other}`")),
        }
        i += 1;
    }
    Ok(o)
}

/// Build the demo scene: a dark background, a red box, and a sine tone.
fn build_demo_scene(ctx: &mut OBSContext, width: u32, height: u32, no_audio: bool) -> CmdResult {
    let scene_src = ctx.create_scene("Scene").map_err(|e| e.to_string())?;
    let background = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x101828FFu32 })
        .map_err(|e| e.to_string())?;
    let box_src = ctx
        .create_source("color_source", "Box", &data! { "color" => 0xFF3050FFu32 })
        .map_err(|e| e.to_string())?;
    let scene = scene_src.as_scene().ok_or("Scene is not a scene")?;
    scene.add_source(background, Transform::default());
    let transform = Transform::at(width as f32 * 0.05, height as f32 * 0.1)
        .with_scale(0.4, 0.4)
        .with_rotation(8.0);
    scene.add_source(box_src, transform);

    if !no_audio {
        let tone = ctx
            .create_source(
                "tone_source",
                "Tone",
                &data! { "frequency" => TONE_FREQUENCY, "volume" => TONE_VOLUME },
            )
            .map_err(|e| e.to_string())?;
        scene.add_source(tone, Transform::default());
    }
    Ok(())
}

/// True when a capture source flag is set (`--screen`, `--camera`, ...).
fn has_capture(o: &Options) -> bool {
    o.screen.is_some()
        || o.camera.is_some()
        || o.media.is_some()
        || o.image.is_some()
        || o.text.is_some()
}

fn add_source(ctx: &mut OBSContext, scene: &str, id: &str, name: &str, settings: Data) -> CmdResult {
    let src = ctx
        .create_source(id, name, &settings)
        .map_err(|e| format!("cannot add {id}: {e}"))?;
    ctx.scene(scene)
        .map_err(|e| e.to_string())?
        .add_source(src, Transform::default());
    Ok(())
}

/// Add the capture sources given on the command line to `scene`, bottom
/// first: screen, camera, media, image, text. Each fills the scene item
/// transform defaults; later sources draw on top of earlier ones.
fn add_capture_sources(
    ctx: &mut OBSContext,
    scene: &str,
    o: &Options,
    width: u32,
    height: u32,
    fps: Fps,
) -> CmdResult {
    let fps_int = (fps.num / fps.den.max(1)).max(1);
    if let Some(display) = o.screen.as_ref() {
        add_source(
            ctx,
            scene,
            "screen_capture",
            "Screen",
            data! {
                "display" => display.as_str(),
                "width" => width as i64,
                "height" => height as i64,
                "fps" => fps_int,
            },
        )?;
    }
    if let Some(device) = o.camera.as_ref() {
        add_source(
            ctx,
            scene,
            "camera_capture",
            "Camera",
            data! {
                "device" => device.as_str(),
                "width" => width as i64,
                "height" => height as i64,
                "fps" => fps_int,
            },
        )?;
    }
    if let Some(path) = o.media.as_ref() {
        add_source(
            ctx,
            scene,
            "media_source",
            "Media",
            data! {
                "file" => path.as_str(),
                "width" => width as i64,
                "height" => height as i64,
                "fps" => fps_int,
            },
        )?;
    }
    if let Some(path) = o.image.as_ref() {
        add_source(
            ctx,
            scene,
            "image_source",
            "Image",
            data! { "file" => path.as_str() },
        )?;
    }
    if let Some(text) = o.text.as_ref() {
        add_source(
            ctx,
            scene,
            "text_source",
            "Text",
            data! { "text" => text.as_str() },
        )?;
    }
    Ok(())
}

/// Parse a color as `0xRRGGBBAA` or `RRGGBB` (opaque).
fn parse_color(raw: &str) -> std::result::Result<u32, String> {
    let text = raw
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .trim_start_matches('#');
    let value = u32::from_str_radix(text, 16)
        .map_err(|_| format!("invalid color `{raw}`; use 0xRRGGBBAA or RRGGBB"))?;
    Ok(match text.len() {
        6 => (value << 8) | 0xFF,
        8 => value,
        _ => return Err(format!("invalid color `{raw}`; use 0xRRGGBBAA or RRGGBB")),
    })
}

/// One scripted scene switch for the demo (`--demo-switch`).
struct SceneSwitch {
    scene: String,
    transition: String,
    duration_ms: u64,
    at_frame: u64,
    settings: Data,
}

/// Build the second demo scene for `--demo-switch`: other colors, other
/// box placement and a higher tone so a switch is easy to see and hear.
fn build_alt_scene(ctx: &mut OBSContext, width: u32, height: u32, no_audio: bool) -> CmdResult {
    let scene_src = ctx.create_scene("Scene B").map_err(|e| e.to_string())?;
    let background = ctx
        .create_source(
            "color_source",
            "Background B",
            &data! { "color" => 0x203060FFu32 },
        )
        .map_err(|e| e.to_string())?;
    let box_src = ctx
        .create_source(
            "color_source",
            "Box B",
            &data! { "color" => 0x30E090FFu32 },
        )
        .map_err(|e| e.to_string())?;
    let scene = scene_src.as_scene().ok_or("Scene B is not a scene")?;
    scene.add_source(background, Transform::default());
    let transform = Transform::at(width as f32 * 0.45, height as f32 * 0.25)
        .with_scale(0.35, 0.35)
        .with_rotation(-12.0);
    scene.add_source(box_src, transform);
    if !no_audio {
        let tone = ctx
            .create_source(
                "tone_source",
                "Tone B",
                &data! { "frequency" => 660.0f64, "volume" => TONE_VOLUME },
            )
            .map_err(|e| e.to_string())?;
        scene.add_source(tone, Transform::default());
    }
    Ok(())
}

/// Add the `--chroma-key` and `--gain-db` filters requested on the command
/// line. The chroma key goes on the top video item, the gain on the top
/// audio item.
fn add_cli_filters(ctx: &mut OBSContext, scene: &str, o: &Options) -> CmdResult {
    if let Some(color) = o.chroma_key {
        let scene_ref = ctx.scene(scene).map_err(|e| e.to_string())?;
        let index = scene_ref
            .items()
            .iter()
            .rposition(|item| item.source.caps().video)
            .ok_or("--chroma-key needs a video item in the scene")?;
        let settings = data! { "color" => color };
        let filter = ctx
            .registry()
            .create_filter("chroma_key", &settings)
            .map_err(|e| e.to_string())?;
        scene_ref.add_filter(index, filter, &settings);
    }
    if let Some(path) = o.mask.as_ref() {
        let scene_ref = ctx.scene(scene).map_err(|e| e.to_string())?;
        let index = scene_ref
            .items()
            .iter()
            .rposition(|item| item.source.caps().video)
            .ok_or("--mask needs a video item in the scene")?;
        let settings = data! { "file" => path.as_str() };
        let filter = ctx
            .registry()
            .create_filter("mask", &settings)
            .map_err(|e| e.to_string())?;
        scene_ref.add_filter(index, filter, &settings);
    }
    if let Some(db) = o.gain_db {
        let scene_ref = ctx.scene(scene).map_err(|e| e.to_string())?;
        let index = scene_ref
            .items()
            .iter()
            .rposition(|item| item.source.caps().audio)
            .ok_or("--gain-db needs an audio item in the scene")?;
        let settings = data! { "db" => db };
        let filter = ctx
            .registry()
            .create_filter("gain", &settings)
            .map_err(|e| e.to_string())?;
        scene_ref.add_filter(index, filter, &settings);
    }
    Ok(())
}

/// Settings for the stinger transition from the command line.
fn transition_settings(o: &Options) -> Data {
    let mut settings = Data::new();
    if let Some(file) = o.stinger_file.as_ref() {
        settings.set("file", file.as_str());
    }
    if let Some(color) = o.stinger_color {
        settings.set("color", color);
    }
    settings
}

/// Build the context and scene for a command. The scene comes from
/// `--collection` when given, else from the demo scene. `--profile` supplies
/// video/audio defaults; explicit `--width`, `--height` and `--fps` win.
/// Returns the context, frame rate and scene name.
fn prepare_context(o: &Options) -> std::result::Result<(OBSContext, Fps, String), String> {
    if o.demo_switch && o.collection.is_some() {
        return Err("--demo-switch works with the demo scene; do not pass --collection".to_string());
    }
    let mut width = o.width;
    let mut height = o.height;
    let mut fps = Fps::new(o.fps, 1)?;
    let mut audio = AudioInfo::default();
    if let Some(path) = o.profile.as_ref() {
        let profile = Profile::load_file(path)
            .map_err(|e| format!("cannot load profile `{path}`: {e}"))?;
        if !o.width_set {
            width = profile.video.output_width;
        }
        if !o.height_set {
            height = profile.video.output_height;
        }
        if !o.fps_set {
            fps = profile.video.fps;
        }
        audio = profile.audio;
    }
    if width == 0 || height == 0 {
        return Err("width and height must be greater than zero".to_string());
    }
    let mut ctx = OBSContext::new(VideoInfo::new(width, height, fps));
    ctx.set_audio(audio);
    register_all(&mut ctx);

    let scene = if let Some(path) = o.collection.as_ref() {
        let collection = SceneCollection::load_file(path)
            .map_err(|e| format!("cannot load collection `{path}`: {e}"))?;
        collection
            .apply(&mut ctx)
            .map_err(|e| format!("cannot apply collection `{path}`: {e}"))?;
        let scene = collection
            .current_scene
            .clone()
            .or_else(|| {
                collection
                    .sources
                    .iter()
                    .find(|s| s.scene.is_some())
                    .map(|s| s.name.clone())
            })
            .ok_or_else(|| format!("collection `{path}` has no scene"))?;
        let is_scene = ctx
            .get_source(&scene)
            .map(|s| s.as_scene().is_some())
            .unwrap_or(false);
        if !is_scene {
            return Err(format!("collection `{path}`: `{scene}` is not a scene"));
        }
        println!("using collection {} (scene `{}`)", path, scene);
        add_capture_sources(&mut ctx, &scene, o, width, height, fps)?;
        scene
    } else if has_capture(o) {
        // Capture scene: real sources instead of the demo background and box.
        ctx.create_scene("Scene").map_err(|e| e.to_string())?;
        add_capture_sources(&mut ctx, "Scene", o, width, height, fps)?;
        if !o.no_audio {
            let tone = ctx
                .create_source(
                    "tone_source",
                    "Tone",
                    &data! { "frequency" => TONE_FREQUENCY, "volume" => TONE_VOLUME },
                )
                .map_err(|e| e.to_string())?;
            ctx.scene("Scene")
                .map_err(|e| e.to_string())?
                .add_source(tone, Transform::default());
        }
        "Scene".to_string()
    } else {
        build_demo_scene(&mut ctx, width, height, o.no_audio)?;
        if o.demo_switch {
            build_alt_scene(&mut ctx, width, height, o.no_audio)?;
        }
        "Scene".to_string()
    };

    if let Some(device) = o.mic.as_ref() {
        let mic = ctx
            .create_source(
                "audio_capture",
                "Mic",
                &data! { "device" => device.as_str() },
            )
            .map_err(|e| format!("cannot add microphone `{device}`: {e}"))?;
        ctx.scene(&scene)
            .map_err(|e| e.to_string())?
            .add_source(mic, Transform::default());
    }

    add_cli_filters(&mut ctx, &scene, o)?;

    // Transition flags also set the default transition of the context, so
    // `collection save` stores it and a loaded collection keeps it.
    if o.transition.is_some()
        || o.transition_ms_set
        || o.stinger_file.is_some()
        || o.stinger_color.is_some()
    {
        let id = o.transition.clone().unwrap_or_else(|| "cut".to_string());
        let settings = transition_settings(o);
        ctx.set_default_transition(&id, o.transition_ms, &settings)
            .map_err(|e| format!("cannot use transition `{id}`: {e}"))?;
    }

    if let Some(path) = o.save_collection.as_ref() {
        let mut collection =
            SceneCollection::from_context(&ctx, &scene).map_err(|e| e.to_string())?;
        collection.current_scene = Some(scene.clone());
        collection
            .save_file(path)
            .map_err(|e| format!("cannot save collection `{path}`: {e}"))?;
        println!(
            "saved collection {} ({} source(s), scene `{}`)",
            path,
            collection.sources.len(),
            scene
        );
    }
    Ok((ctx, fps, scene))
}

/// Start speaker monitoring for `scene` when `--monitor` is set.
fn start_monitor(ctx: &mut OBSContext, scene: &str, o: &Options) -> CmdResult {
    if !o.monitor {
        return Ok(());
    }
    let device = o
        .monitor_device
        .clone()
        .unwrap_or_else(|| obs_audio::default_output_device().to_string());
    let sink = obs_audio::MonitorSink::default_device(&device, None)
        .map_err(|e| format!("cannot start audio monitor on `{device}`: {e}"))?;
    ctx.set_audio_monitor(scene, Box::new(sink))
        .map_err(|e| e.to_string())?;
    println!("monitoring audio on {device}");
    Ok(())
}

fn apply_ffmpeg_options(settings: &mut Data, o: &Options) -> CmdResult {
    if let Some(c) = o.codec.as_ref() {
        settings.set("codec", c.as_str());
    }
    if let Some(p) = o.preset.as_ref() {
        settings.set("preset", p.as_str());
    }
    if let Some(c) = o.crf {
        if c < 0 {
            return Err("--crf must be 0 or higher".to_string());
        }
        settings.set("crf", c);
    }
    if let Some(b) = o.bitrate.as_ref() {
        settings.set("bitrate", b.as_str());
    }
    if let Some(b) = o.audio_bitrate.as_ref() {
        settings.set("audio_bitrate", b.as_str());
    }
    if o.no_audio {
        settings.set("audio", false);
    }
    Ok(())
}

/// Scene switch for `--demo-switch`: from `Scene` to `Scene B` at the chosen
/// frame with the chosen transition (fade 300 ms by default).
fn demo_switch(o: &Options) -> Option<SceneSwitch> {
    o.demo_switch.then(|| SceneSwitch {
        scene: "Scene B".to_string(),
        transition: o.transition.clone().unwrap_or_else(|| "fade".to_string()),
        duration_ms: o.transition_ms,
        at_frame: o.switch_frame.unwrap_or(15),
        settings: transition_settings(o),
    })
}

/// Start the replay buffer output next to the main output when
/// `--replay-out` is set. Returns the temporary segment folder.
fn start_replay(ctx: &mut OBSContext, o: &Options, scene: &str) -> std::result::Result<Option<String>, String> {
    let Some(path) = o.replay_out.as_ref() else {
        return Ok(None);
    };
    if o.replay_ms == 0 {
        return Err("--replay-ms must be greater than zero".to_string());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("obs-replay-{}-{stamp}", std::process::id()));
    let dir_text = dir.to_string_lossy().into_owned();
    let settings = data! {
        "replay_ms" => o.replay_ms as i64,
        "replay_dir" => dir_text.as_str(),
    };
    ctx.start_output("replay", "ffmpeg_replay", "ffmpeg_rawvideo", scene, &settings)
        .map_err(|e| format!("cannot start replay buffer for `{path}`: {e}"))?;
    Ok(Some(dir_text))
}

/// Save the replay clip at the end and remove the segment folder.
fn finish_replay(ctx: &mut OBSContext, o: &Options, dir: Option<&str>) -> CmdResult {
    let Some(path) = o.replay_out.as_ref() else {
        return Ok(());
    };
    let result = match ctx.save_replay("replay", path) {
        Ok(true) => {
            println!("saved replay buffer to {path}");
            Ok(())
        }
        Ok(false) => {
            println!("replay buffer was empty; no clip saved to {path}");
            Ok(())
        }
        Err(err) => Err(format!("cannot save replay buffer `{path}`: {err}")),
    };
    ctx.stop_output("replay");
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    result
}

/// Stop the replay buffer after a pipeline error and remove its folder.
fn abort_replay(ctx: &mut OBSContext, dir: Option<&str>) {
    ctx.stop_output("replay");
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Tick the context `frames` times (0 = until killed) and pace the loop to
/// the video clock when `realtime` is set.
fn run_pipeline(
    ctx: &mut OBSContext,
    frames: u64,
    realtime: bool,
    switch: Option<&SceneSwitch>,
) -> std::result::Result<u64, String> {
    let started = Instant::now();
    let frame_ns = ctx.video().frame_duration_ns();
    let mut rendered: u64 = 0;
    loop {
        if frames > 0 && rendered >= frames {
            break;
        }
        if let Some(s) = switch {
            if rendered == s.at_frame {
                ctx.switch_scene(&s.scene, &s.transition, s.duration_ms, &s.settings)
                    .map_err(|e| e.to_string())?;
            }
        }
        ctx.tick_video().map_err(|e| e.to_string())?;
        rendered += 1;
        if realtime {
            let deadline = started + Duration::from_nanos(rendered.saturating_mul(frame_ns));
            if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
    }
    Ok(rendered)
}

fn has_extension(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .map(|ext| !ext.is_empty())
        .unwrap_or(false)
}

fn cmd_record(args: &[String]) -> CmdResult {
    let o = parse_options(args)?;
    let mut out = o.out.clone().ok_or_else(|| "record needs --out <PATH>".to_string())?;
    if o.raw && (o.codec.is_some() || o.preset.is_some() || o.crf.is_some() || o.bitrate.is_some()) {
        eprintln!("note: --codec/--preset/--crf/--bitrate are ignored with --raw");
    }
    if !o.raw && !has_extension(&out) {
        out.push_str(".mp4");
    }
    let frames = o.frames.unwrap_or(30);
    let (mut ctx, fps, scene) = prepare_context(&o)?;

    let (output_id, encoder_id) = if o.raw {
        ("obs_file", "obs_raw")
    } else {
        ("ffmpeg_recording", "ffmpeg_rawvideo")
    };
    let mut settings = data! { "path" => out.as_str() };
    if !o.raw {
        apply_ffmpeg_options(&mut settings, &o)?;
    }

    ctx.start_output("record", output_id, encoder_id, &scene, &settings)
        .map_err(|e| e.to_string())?;
    let replay_dir = match start_replay(&mut ctx, &o, &scene) {
        Ok(dir) => dir,
        Err(err) => {
            ctx.stop_output("record");
            return Err(err);
        }
    };
    if let Err(err) = start_monitor(&mut ctx, &scene, &o) {
        abort_replay(&mut ctx, replay_dir.as_deref());
        ctx.stop_output("record");
        return Err(err);
    }

    let switch = demo_switch(&o);
    let started = Instant::now();
    let rendered = match run_pipeline(&mut ctx, frames, o.realtime, switch.as_ref()) {
        Ok(rendered) => rendered,
        Err(err) => {
            // Stop the outputs anyway so FFmpeg is closed cleanly.
            ctx.clear_audio_monitor();
            abort_replay(&mut ctx, replay_dir.as_deref());
            ctx.stop_output("record");
            return Err(err);
        }
    };
    ctx.clear_audio_monitor();
    finish_replay(&mut ctx, &o, replay_dir.as_deref())?;
    let stats = ctx
        .stop_output("record")
        .ok_or("record output was not active")?;
    let elapsed = started.elapsed();

    println!(
        "recorded {} frame(s) at {}x{} @ {} fps in {:.2?}{}",
        rendered,
        ctx.video().output_width,
        ctx.video().output_height,
        fps,
        elapsed,
        if o.realtime { " (real time)" } else { "" }
    );
    println!(
        "output `{}`: {} packet(s), {} raw video bytes",
        stats.name, stats.packets, stats.bytes
    );
    match std::fs::metadata(&out) {
        Ok(meta) => println!("wrote {} ({} bytes)", out, meta.len()),
        Err(err) => return Err(format!("output file `{out}` is missing: {err}")),
    }
    Ok(())
}

fn cmd_stream(args: &[String]) -> CmdResult {
    let o = parse_options(args)?;
    if o.raw {
        return Err("--raw is only for record".to_string());
    }
    if o.service.is_some() && o.url.is_some() {
        return Err("use either --url or --service, not both".to_string());
    }
    if o.service.is_none() && o.url.is_none() {
        return Err("stream needs --url <URL> or --service <ID>".to_string());
    }
    if o.service.is_none() && o.stream_key.is_some() {
        return Err("--stream-key needs --service".to_string());
    }
    let frames = o.frames.unwrap_or(0);
    let (mut ctx, mut fps, scene) = prepare_context(&o)?;

    // Service: build it from the registry, check the key, and use its URL
    // and preset values where the command line gave none.
    let mut url = o.url.clone().unwrap_or_default();
    let mut preset: Option<(String, String)> = None;
    if let Some(id) = o.service.as_ref() {
        let mut svc_settings = Data::new();
        if let Some(key) = o.stream_key.as_ref() {
            svc_settings.set("stream_key", key.as_str());
        }
        if let Some(server) = o.server.as_ref() {
            svc_settings.set("server", server.as_str());
        }
        let service = ctx
            .registry()
            .create_service(id, &svc_settings)
            .map_err(|e| format!("{e}; known services: {}", ctx.registry().service_ids().join(", ")))?;
        if matches!(id.as_str(), "twitch" | "youtube") && service.stream_key().trim().is_empty() {
            return Err(format!("--service {id} needs --stream-key <KEY>"));
        }
        url = service.url();
        if let Some((w, h, rate)) = service.recommended_output() {
            if !o.width_set && !o.height_set && !o.fps_set && o.profile.is_none() {
                let new_fps = Fps::new(rate, 1)?;
                ctx.set_video(VideoInfo::new(w, h, new_fps));
                fps = new_fps;
                println!("service preset: {w}x{h} at {rate} fps");
            }
        }
        println!(
            "using service `{id}`: video {} audio {}",
            service.video_bitrate(),
            service.audio_bitrate()
        );
        preset = Some((service.video_bitrate(), service.audio_bitrate()));
    }
    if url.is_empty() {
        return Err("the service has an empty server URL".to_string());
    }

    let mut settings = data! {
        "path" => url.as_str(),
        "stream" => true,
        "reconnect" => !o.no_reconnect,
        "reconnect_delay_ms" => o.reconnect_delay_ms.unwrap_or(2000) as i64,
        "max_reconnects" => o.max_reconnects.unwrap_or(3) as i64,
        "delay_ms" => o.delay_ms as i64,
    };
    apply_ffmpeg_options(&mut settings, &o)?;
    if let Some((video_bitrate, audio_bitrate)) = preset.as_ref() {
        if o.bitrate.is_none() && o.crf.is_none() {
            settings.set("bitrate", video_bitrate.as_str());
        }
        if o.audio_bitrate.is_none() {
            settings.set("audio_bitrate", audio_bitrate.as_str());
        }
    }

    ctx.start_output("stream", "ffmpeg_stream", "ffmpeg_rawvideo", &scene, &settings)
        .map_err(|e| e.to_string())?;
    let replay_dir = match start_replay(&mut ctx, &o, &scene) {
        Ok(dir) => dir,
        Err(err) => {
            ctx.stop_output("stream");
            return Err(err);
        }
    };
    if let Err(err) = start_monitor(&mut ctx, &scene, &o) {
        abort_replay(&mut ctx, replay_dir.as_deref());
        ctx.stop_output("stream");
        return Err(err);
    }
    if let Some(id) = o.service.as_ref() {
        println!("streaming with service `{id}` ... (press Ctrl+C to stop when frames = 0)");
    } else {
        println!("streaming to {url} ... (press Ctrl+C to stop when frames = 0)");
    }

    let switch = demo_switch(&o);
    let started = Instant::now();
    let rendered = match run_pipeline(&mut ctx, frames, o.realtime, switch.as_ref()) {
        Ok(rendered) => rendered,
        Err(err) => {
            ctx.clear_audio_monitor();
            abort_replay(&mut ctx, replay_dir.as_deref());
            ctx.stop_output("stream");
            return Err(err);
        }
    };
    ctx.clear_audio_monitor();
    finish_replay(&mut ctx, &o, replay_dir.as_deref())?;
    let stats = ctx
        .stop_output("stream")
        .ok_or("stream output was not active")?;
    let elapsed = started.elapsed();

    println!(
        "streamed {} frame(s) at {}x{} @ {} fps in {:.2?}{}",
        rendered,
        ctx.video().output_width,
        ctx.video().output_height,
        fps,
        elapsed,
        if o.realtime { " (real time)" } else { "" }
    );
    println!(
        "output `{}`: {} packet(s), {} raw video bytes",
        stats.name, stats.packets, stats.bytes
    );
    Ok(())
}

fn print_collection(c: &SceneCollection) {
    println!("collection: {}", c.name);
    if let Some(scene) = &c.current_scene {
        println!("current scene: {scene}");
    }
    println!("sources: {}", c.sources.len());
    for source in &c.sources {
        match &source.scene {
            Some(scene) => {
                println!("  {} (scene, {} item(s))", source.name, scene.items.len());
                for item in &scene.items {
                    let t = &item.transform;
                    println!(
                        "    - {} pos=({}, {}) scale=({}, {}) rotation={} visible={}",
                        item.source,
                        t.pos.x,
                        t.pos.y,
                        t.scale.x,
                        t.scale.y,
                        t.rotation_deg,
                        item.visible
                    );
                }
            }
            None => println!("  {} ({})", source.name, source.id),
        }
    }
}

fn cmd_collection(args: &[String]) -> CmdResult {
    match args.first().map(String::as_str) {
        Some("save") => {
            let path = args
                .get(1)
                .ok_or_else(|| "collection save needs <PATH>".to_string())?;
            let o = parse_options(&args[2..])?;
            if o.collection.is_some() {
                return Err("collection save builds the demo scene; do not pass --collection".to_string());
            }
            let (ctx, _fps, scene) = prepare_context(&o)?;
            let mut collection =
                SceneCollection::from_context(&ctx, &scene).map_err(|e| e.to_string())?;
            collection.current_scene = Some(scene);
            collection
                .save_file(path)
                .map_err(|e| format!("cannot save collection `{path}`: {e}"))?;
            println!("saved collection {path}");
            print_collection(&collection);
            Ok(())
        }
        Some("load") => {
            let path = args
                .get(1)
                .ok_or_else(|| "collection load needs <PATH>".to_string())?;
            let collection = SceneCollection::load_file(path)
                .map_err(|e| format!("cannot load collection `{path}`: {e}"))?;
            print_collection(&collection);
            Ok(())
        }
        _ => Err("usage: obs collection save <PATH> [OPTIONS] | obs collection load <PATH>".to_string()),
    }
}

fn cmd_profile(args: &[String]) -> CmdResult {
    match args.first().map(String::as_str) {
        Some("save") => {
            let path = args
                .get(1)
                .ok_or_else(|| "profile save needs <PATH>".to_string())?;
            let o = parse_options(&args[2..])?;
            let (ctx, _fps, _scene) = prepare_context(&o)?;
            let name = std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "default".to_string());
            let profile = Profile::from_context(&ctx, &name);
            profile
                .save_file(path)
                .map_err(|e| format!("cannot save profile `{path}`: {e}"))?;
            println!("saved profile {path}");
            print_profile(&profile);
            Ok(())
        }
        Some("load") => {
            let path = args
                .get(1)
                .ok_or_else(|| "profile load needs <PATH>".to_string())?;
            let profile = Profile::load_file(path)
                .map_err(|e| format!("cannot load profile `{path}`: {e}"))?;
            print_profile(&profile);
            Ok(())
        }
        _ => Err("usage: obs profile save <PATH> [OPTIONS] | obs profile load <PATH>".to_string()),
    }
}

fn print_profile(p: &Profile) {
    println!("profile: {}", p.name);
    println!(
        "video: {}x{} @ {} fps, format {}",
        p.video.output_width,
        p.video.output_height,
        p.video.fps,
        p.video.format.name()
    );
    println!(
        "audio: {} Hz, {} channels, {:?}",
        p.audio.sample_rate, p.audio.channels, p.audio.format
    );
}

fn cmd_audio(args: &[String]) -> CmdResult {
    match args.first().map(String::as_str) {
        Some("devices") => {
            let mut want_input = true;
            let mut want_output = true;
            let mut ffmpeg: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--input" => {
                        want_input = true;
                        want_output = false;
                    }
                    "--output" => {
                        want_input = false;
                        want_output = true;
                    }
                    "--ffmpeg" => {
                        i += 1;
                        ffmpeg = Some(
                            args.get(i)
                                .ok_or_else(|| "missing value for --ffmpeg".to_string())?
                                .clone(),
                        );
                    }
                    other => return Err(format!("unknown option `{other}`")),
                }
                i += 1;
            }
            let bin = obs_audio::ffmpeg_bin(ffmpeg.as_deref());
            let mut found = 0usize;
            if want_input {
                let list = obs_audio::list_inputs(&bin);
                found += list.len();
                println!("input devices ({}):", list.len());
                for device in &list {
                    println!("  {}  {}", device.id, device.name);
                }
                if list.is_empty() {
                    println!("  (none found)");
                }
            }
            if want_output {
                let list = obs_audio::list_outputs(&bin);
                found += list.len();
                println!("output devices ({}):", list.len());
                for device in &list {
                    println!("  {}  {}", device.id, device.name);
                }
                if list.is_empty() {
                    println!("  (none found)");
                }
            }
            if found == 0 {
                println!(
                    "No audio hardware found. You can still test capture with a virtual input:\n  obs record --out demo.mp4 --mic \"lavfi:sine=frequency=440:sample_rate=48000\""
                );
            }
            Ok(())
        }
        _ => Err("usage: obs audio devices [--input|--output] [--ffmpeg <PATH>]".to_string()),
    }
}
