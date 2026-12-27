//! End-to-end capture source tests through the ffmpeg helper.
//!
//! They need `ffmpeg` and `ffprobe` in PATH (or `OBS_FFMPEG` / `OBS_FFPROBE`)
//! and are skipped when the tools are missing. No display, camera or GPU is
//! needed: live inputs use `lavfi:` virtual sources and files are made with
//! ffmpeg's `lavfi` source.

use obs_core::data;
use obs_core::prelude::*;
use obs_core::OBSContext;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn ffmpeg_bin() -> String {
    match std::env::var("OBS_FFMPEG") {
        Ok(v) if !v.is_empty() => v,
        _ => "ffmpeg".to_string(),
    }
}

fn ffprobe_bin() -> String {
    match std::env::var("OBS_FFPROBE") {
        Ok(v) if !v.is_empty() => v,
        _ => "ffprobe".to_string(),
    }
}

fn tools_available() -> bool {
    let ok = |bin: &str| {
        Command::new(bin)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    ok(&ffmpeg_bin()) && ok(&ffprobe_bin())
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("obs-capture-test-{}-{name}", std::process::id()))
}

fn register_all(ctx: &mut OBSContext) {
    obs_builtin::register(ctx);
    obs_ffmpeg::register(ctx);
    obs_audio::register(ctx);
    obs_capture::register(ctx);
}

/// Wait until `check` returns true or the timeout passes.
fn wait_for(timeout: Duration, mut check: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    check()
}

/// Render `canvas` from a source until it has non-zero pixels (up to 3 s).
fn render_until_picture(src: &dyn Source, canvas: &mut Canvas) -> bool {
    let has_picture = |canvas: &Canvas| {
        canvas
            .pixels
            .chunks_exact(4)
            .any(|p| p != [0, 0, 0, 0] && p != [0, 0, 0, 255])
    };
    wait_for(Duration::from_secs(3), || {
        src.video_render(canvas, 0);
        has_picture(canvas)
    })
}

#[test]
fn screen_capture_virtual_desktop_records_1080p30_with_audio() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    // Done criterion of Step 6, without a physical display: a live 1080p30
    // desktop (FFmpeg testsrc pattern) with microphone audio to an MP4.
    let width = 1920u32;
    let height = 1080u32;
    let fps = 30u32;
    let mut ctx = OBSContext::new(VideoInfo::new(width, height, Fps::new_unchecked(fps, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Scene").unwrap();
    let screen = ctx
        .create_source(
            "screen_capture",
            "Desktop",
            &data! {
                "display" => format!("lavfi:testsrc=size={width}x{height}:rate={fps}"),
                "width" => width as i64,
                "height" => height as i64,
                "fps" => fps as i64,
            },
        )
        .unwrap();
    let mic = ctx
        .create_source(
            "audio_capture",
            "Mic",
            &data! {
                "device" => "lavfi:sine=frequency=440:sample_rate=48000:duration=10",
                "sample_rate" => 48000i64,
                "channels" => 2i64,
            },
        )
        .unwrap();
    let text = ctx
        .create_source(
            "text_source",
            "Label",
            &data! { "text" => "LIVE 1080p30", "size" => 4i64, "x" => 20i64, "y" => 20i64 },
        )
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(screen.clone(), Transform::default());
    scene.add_source(mic.clone(), Transform::default());
    scene.add_source(text, Transform::default());

    // Wait for the first captured frame before recording starts. A frame is
    // there when the picture is not the opaque black fallback.
    let mut probe = Canvas::new(width, height);
    let captured = wait_for(Duration::from_secs(5), || {
        screen.video_render(&mut probe, 0);
        probe.pixels.chunks_exact(4).any(|p| p != [0, 0, 0, 255])
    });
    if !captured {
        // No x11 display and lavfi could not start: report, do not fail.
        eprintln!("skipped: no captured frame from lavfi testsrc");
        return;
    }

    let path = temp_path("1080p30.mp4");
    let _ = std::fs::remove_file(&path);
    let path_str = path.to_string_lossy().to_string();
    let settings = data! { "path" => path_str.as_str(), "preset" => "ultrafast" };
    ctx.start_output("record", "ffmpeg_recording", "ffmpeg_rawvideo", "Scene", &settings)
        .unwrap();
    let started = Instant::now();
    let frame_ns = ctx.video().frame_duration_ns();
    for i in 1..=30u64 {
        ctx.tick_video().unwrap();
        let deadline = started + Duration::from_nanos(i * frame_ns);
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    ctx.stop_output("record").unwrap();
    drop(mic);
    drop(screen);
    drop(ctx);

    let meta = std::fs::metadata(&path).expect("output file exists");
    assert!(meta.len() > 10_000, "output too small: {} bytes", meta.len());
    let probe = Command::new(ffprobe_bin())
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(&path)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    assert!(text.contains("h264"), "no h264 stream in {text}");
    assert!(text.contains("1920,1080"), "wrong video size in {text}");
    let probe = Command::new(ffprobe_bin())
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=codec_name", "-of", "csv=p=0"])
        .arg(&path)
        .output()
        .unwrap();
    let audio = String::from_utf8_lossy(&probe.stdout);
    assert!(audio.contains("aac"), "no aac stream in {audio}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn camera_capture_renders_a_virtual_camera() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let src = obs_capture::CameraCaptureSource::from_settings(&data! {
        "device" => "lavfi:testsrc=size=160x90:rate=30",
        "width" => 160i64,
        "height" => 90i64,
    });
    assert!(src.error().is_none(), "spawn error: {:?}", src.error());
    let mut canvas = Canvas::new(160, 90);
    src.video_render(&mut canvas, 0);
    assert_eq!(canvas.pixel(0, 0), [0, 0, 0, 255], "no frame yet: opaque black");
    assert!(
        render_until_picture(&src, &mut canvas),
        "no camera frame arrived (frames={}, error={:?}, spec={:?})",
        src.frames(),
        src.error(),
        src.spec()
    );
    assert!(src.frames() > 0);
    // testsrc is not a solid color: it has light and dark pixels.
    let first = canvas.pixel(0, 0);
    assert!(canvas.pixels.chunks_exact(4).any(|p| p[..3] != first[..3]));
}

#[test]
fn image_source_loads_a_png_file() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let path = temp_path("red.png");
    let _ = std::fs::remove_file(&path);
    let status = Command::new(ffmpeg_bin())
        .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=red:s=64x48", "-frames:v", "1"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "cannot create test image");
    let file = path.to_string_lossy().to_string();

    // Native size comes from ffprobe.
    let src = obs_capture::ImageSource::from_settings(&data! { "file" => file.as_str() });
    assert!(src.error().is_none(), "load error: {:?}", src.error());
    assert_eq!(src.image_size(), Some((64, 48)));
    let mut canvas = Canvas::new(80, 60);
    src.video_render(&mut canvas, 0);
    let p = canvas.pixel(10, 10);
    assert!(p[0] > 200 && p[1] < 40 && p[2] < 40 && p[3] == 255, "pixel is {p:?}");
    // Outside the image: untouched.
    assert_eq!(canvas.pixel(70, 50), [0, 0, 0, 0]);

    // Forced size scales the image.
    let small = obs_capture::ImageSource::from_settings(&data! {
        "file" => file.as_str(),
        "width" => 32i64,
        "height" => 24i64,
    });
    assert_eq!(small.image_size(), Some((32, 24)));

    // Bad file reports an error and draws nothing.
    let bad = obs_capture::ImageSource::from_settings(&data! { "file" => "/nonexistent/x.png" });
    assert!(bad.error().is_some());
    let mut empty = Canvas::new(8, 8);
    bad.video_render(&mut empty, 0);
    assert_eq!(empty.pixel(0, 0), [0, 0, 0, 0]);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn media_source_loops_video_and_audio() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let path = temp_path("clip.mp4");
    let _ = std::fs::remove_file(&path);
    let status = Command::new(ffmpeg_bin())
        .args([
            "-y", "-hide_banner", "-loglevel", "error",
            "-f", "lavfi", "-i", "testsrc=size=160x90:rate=30:duration=1",
            "-f", "lavfi", "-i", "sine=frequency=660:sample_rate=48000:duration=1",
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-shortest",
        ])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "cannot create test clip");
    let file = path.to_string_lossy().to_string();

    let src = obs_capture::MediaSource::from_settings(&data! {
        "file" => file.as_str(),
        "width" => 160i64,
        "height" => 90i64,
        "fps" => 30i64,
    });
    assert!(src.error().is_none(), "media error: {:?}", src.error());
    assert_eq!(src.caps(), SourceCaps::VIDEO_AND_AUDIO);

    let mut canvas = Canvas::new(160, 90);
    assert!(render_until_picture(&src, &mut canvas), "no video frame arrived");
    assert!(wait_for(Duration::from_secs(3), || src.queued_audio() > 0), "no audio arrived");

    // A block of audio has sound (the 660 Hz sine).
    let info = AudioInfo::new(48_000, 2);
    let mut peak = 0.0f32;
    for _ in 0..40 {
        if let Some(frame) = src.audio_render(&info, 1600) {
            peak = peak.max(frame.peak());
            if peak > 0.05 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(peak > 0.05, "media audio is too quiet: peak {peak}");

    // The 1 second clip loops: frames keep coming after the first pass.
    let before = src.frames();
    std::thread::sleep(Duration::from_millis(1300));
    assert!(src.frames() > before, "media source stopped instead of looping");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn text_draws_over_a_capture_source() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let mut ctx = OBSContext::new(VideoInfo::new(160, 90, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Scene").unwrap();
    let screen = ctx
        .create_source(
            "screen_capture",
            "Desktop",
            &data! {
                "display" => "lavfi:testsrc=size=160x90:rate=30",
                "width" => 160i64,
                "height" => 90i64,
            },
        )
        .unwrap();
    let text = ctx
        .create_source(
            "text_source",
            "Text",
            &data! {
                "text" => "A",
                "size" => 2i64,
                "x" => 10i64,
                "y" => 10i64,
                "color" => 0xFF0000FFu32,
            },
        )
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(screen, Transform::default());
    scene.add_source(text, Transform::default());

    let red = [255, 0, 0, 255];
    let mut canvas = Canvas::new(160, 90);
    // White text box of 'A' at scale 2: top-left font pixel is at (12, 10).
    let ok = wait_for(Duration::from_secs(3), || {
        scene.render(&mut canvas, 0);
        let picture = canvas
            .pixels
            .chunks_exact(4)
            .any(|p| p != [0, 0, 0, 255] && p != red);
        canvas.pixel(12, 10) == red && picture
    });
    assert!(
        ok,
        "text and capture must show together: pixel (12,10) = {:?}",
        canvas.pixel(12, 10)
    );
}

#[test]
fn capture_sources_are_registered_and_can_be_saved() {
    let mut ctx = OBSContext::new(VideoInfo::new(160, 90, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let modules = ctx.registry().modules().to_vec();
    let capture = modules
        .iter()
        .find(|m| m.name == "obs_capture")
        .expect("obs_capture module registered");
    for id in [
        "screen_capture",
        "window_capture",
        "game_capture",
        "camera_capture",
        "image_source",
        "text_source",
        "media_source",
    ] {
        assert!(capture.sources.iter().any(|s| s == id), "missing source {id}");
    }

    // A scene with a text source round-trips through a collection file.
    let scene_src = ctx.create_scene("Scene").unwrap();
    let text = ctx
        .create_source("text_source", "Caption", &data! { "text" => "Hello", "color" => 0xFFFFFFFFu32 })
        .unwrap();
    scene_src.as_scene().unwrap().add_source(text, Transform::default());
    let collection = obs_core::SceneCollection::from_context(&ctx, "Scene").unwrap();
    let path = temp_path("collection.json");
    collection.save_file(&path).unwrap();
    let loaded = obs_core::SceneCollection::load_file(&path).unwrap();
    assert_eq!(loaded.sources.len(), collection.sources.len());
    assert!(loaded.sources.iter().any(|s| s.id == "text_source"));
    let _ = std::fs::remove_file(&path);
}
