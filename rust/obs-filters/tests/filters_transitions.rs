//! End-to-end filter and transition tests.
//!
//! The recording tests need `ffmpeg` in PATH (or `OBS_FFMPEG`) and are
//! skipped when the tool is missing. No hardware is needed.

use obs_core::data;
use obs_core::prelude::*;
use obs_core::{OBSContext, SceneCollection};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn ffmpeg_bin() -> String {
    match std::env::var("OBS_FFMPEG") {
        Ok(v) if !v.is_empty() => v,
        _ => "ffmpeg".to_string(),
    }
}

fn tools_available() -> bool {
    Command::new(ffmpeg_bin())
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("obs-filters-test-{}-{name}", std::process::id()))
}

fn register_all(ctx: &mut OBSContext) {
    obs_builtin::register(ctx);
    obs_ffmpeg::register(ctx);
    obs_filters::register(ctx);
}

/// Decode every video frame of `path` to RGBA.
fn decode_rgba(path: &PathBuf, width: usize, height: usize) -> Vec<Vec<u8>> {
    let out = Command::new(ffmpeg_bin())
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .output()
        .expect("run ffmpeg decode");
    assert!(out.status.success(), "decode failed: {}", String::from_utf8_lossy(&out.stderr));
    let size = width * height * 4;
    assert!(out.stdout.len() % size == 0, "unexpected decoded size");
    out.stdout.chunks_exact(size).map(|c| c.to_vec()).collect()
}

/// Decode the audio of `path` to interleaved f32 at 48 kHz stereo.
fn decode_audio(path: &PathBuf) -> Vec<f32> {
    let out = Command::new(ffmpeg_bin())
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-vn", "-f", "f32le", "-ar", "48000", "-ac", "2", "pipe:1"])
        .output()
        .expect("run ffmpeg decode");
    assert!(out.status.success(), "decode failed: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// "Real time" tick loop at the context frame rate, like the frontend.
fn tick_realtime(ctx: &mut OBSContext, frames: u64) {
    let started = Instant::now();
    let frame_ns = ctx.video().frame_duration_ns();
    for i in 1..=frames {
        ctx.tick_video().unwrap();
        let deadline = started + Duration::from_nanos(i * frame_ns);
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
}

#[test]
fn chroma_key_shows_the_background_through_a_green_box() {
    let mut ctx = OBSContext::new(VideoInfo::new(64, 36, Fps::new_unchecked(10, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Main").unwrap();
    let background = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x0000FFFFu32 })
        .unwrap();
    let box_src = ctx
        .create_source("color_source", "GreenBox", &data! { "color" => 0x00FF00FFu32 })
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(background, Transform::default());
    let box_item = scene.add_source(box_src, Transform::default().with_scale(0.5, 0.5));

    let mut canvas = Canvas::new(64, 36);
    scene.render(&mut canvas, 0);
    // The green box covers the center.
    assert_eq!(canvas.pixel(32, 18), [0, 255, 0, 255]);
    assert_eq!(canvas.pixel(0, 0), [0, 0, 255, 255]);

    // Default chroma key color is green: the box becomes transparent.
    let settings = data! { "color" => 0x00FF00FFu32 };
    let filter = ctx.registry().create_filter("chroma_key", &settings).unwrap();
    assert!(scene.add_filter(box_item, filter, &settings));
    scene.render(&mut canvas, 0);
    assert_eq!(canvas.pixel(32, 18), [0, 0, 255, 255]);
    assert_eq!(canvas.pixel(0, 0), [0, 0, 255, 255]);

    // Remove the filter: the green box is back.
    assert!(scene.clear_filters(box_item));
    scene.render(&mut canvas, 0);
    assert_eq!(canvas.pixel(32, 18), [0, 255, 0, 255]);

    // A different key color leaves the green box visible.
    let other = data! { "color" => 0xFF0000FFu32 };
    let filter = ctx.registry().create_filter("chroma_key", &other).unwrap();
    assert!(scene.add_filter(box_item, filter, &other));
    scene.render(&mut canvas, 0);
    assert_eq!(canvas.pixel(32, 18), [0, 255, 0, 255]);
    assert!(!scene.add_filter(9, Box::new(obs_filters::CropFilter::from_settings(&Data::new())), &Data::new()));
    assert!(ctx.registry().create_filter("nope", &Data::new()).is_err());
    assert!(ctx.registry().create_transition("nope", &Data::new()).is_err());
}

#[test]
fn fade_300ms_shows_blended_frames_in_the_recording() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg not found");
        return;
    }
    let (width, height, fps) = (64usize, 36usize, 30u32);
    let mut ctx = OBSContext::new(VideoInfo::new(width as u32, height as u32, Fps::new_unchecked(fps, 1)));
    register_all(&mut ctx);
    let a = ctx.create_scene("A").unwrap();
    let b = ctx.create_scene("B").unwrap();
    let red = ctx
        .create_source("color_source", "Red", &data! { "color" => 0xFF0000FFu32 })
        .unwrap();
    let blue = ctx
        .create_source("color_source", "Blue", &data! { "color" => 0x0000FFFFu32 })
        .unwrap();
    a.as_scene().unwrap().add_source(red, Transform::default());
    b.as_scene().unwrap().add_source(blue, Transform::default());

    let path = temp_path("fade300.mp4");
    let _ = std::fs::remove_file(&path);
    let path_str = path.to_string_lossy().to_string();
    let settings = data! {
        "path" => path_str.as_str(),
        "preset" => "ultrafast",
        "audio" => false,
    };
    ctx.start_output("record", "ffmpeg_recording", "ffmpeg_rawvideo", "A", &settings)
        .unwrap();

    // 5 frames of scene A (0..4), then switch with a 300 ms fade at 30 fps.
    tick_realtime(&mut ctx, 5);
    ctx.switch_scene("B", "fade", 300, &Data::new()).unwrap();
    // Frames 5..14: progress 0, 1/9, ..., 8/9, then 1.0 at frame 14.
    tick_realtime(&mut ctx, 10);
    ctx.stop_output("record").unwrap();
    drop(ctx);

    let frames = decode_rgba(&path, width, height);
    assert!(frames.len() >= 15, "expected 15 frames, got {}", frames.len());
    let pixel = |index: usize| {
        let f = &frames[index];
        [f[0] as i32, f[1] as i32, f[2] as i32]
    };
    let close = |a: i32, b: i32| (a - b).abs() <= 8;
    // Before the switch: red.
    for index in 0..5 {
        let p = pixel(index);
        assert!(close(p[0], 255) && close(p[2], 0), "frame {index} is not red: {p:?}");
    }
    // Frame 5: progress 0 -> still red.
    let p = pixel(5);
    assert!(close(p[0], 255) && close(p[2], 0), "frame 5 is not red: {p:?}");
    // Frame 6: progress 1/9 -> mostly red with some blue (255*1/9 = 28).
    let p = pixel(6);
    assert!(p[0] > 200 && p[2] > 15 && p[2] < 45, "frame 6 blend is wrong: {p:?}");
    // Frame 8: progress 3/9 = 1/3 -> red about 170, blue about 85.
    let p = pixel(8);
    assert!(close(p[0], 170) && close(p[2], 85), "frame 8 blend is wrong: {p:?}");
    // Frame 10: progress 5/9 -> red about 113, blue about 142.
    let p = pixel(10);
    assert!(close(p[0], 113) && close(p[2], 142), "frame 10 blend is wrong: {p:?}");
    // Frame 14: transition finished -> the new scene (blue).
    for index in 14..frames.len() {
        let p = pixel(index);
        assert!(close(p[0], 0) && close(p[2], 255), "frame {index} is not blue: {p:?}");
    }
    // The switch changed the current scene.
    let _ = std::fs::remove_file(&path);
}

#[test]
fn gain_filter_lowers_the_recorded_level() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg not found");
        return;
    }
    let mut ctx = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Main").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x101010FFu32 })
        .unwrap();
    let tone = ctx
        .create_source(
            "tone_source",
            "Tone",
            &data! { "frequency" => 440.0f64, "volume" => 0.5f64 },
        )
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(bg, Transform::default());
    let tone_item = scene.add_source(tone, Transform::default());
    // -6 dB halves the level: 0.5 -> about 0.25.
    let settings = data! { "db" => -6.0f64 };
    let filter = ctx.registry().create_filter("gain", &settings).unwrap();
    assert!(scene.add_filter(tone_item, filter, &settings));

    let path = temp_path("gain.mp4");
    let _ = std::fs::remove_file(&path);
    let path_str = path.to_string_lossy().to_string();
    let output = data! { "path" => path_str.as_str(), "preset" => "ultrafast" };
    ctx.start_output("record", "ffmpeg_recording", "ffmpeg_rawvideo", "Main", &output)
        .unwrap();
    tick_realtime(&mut ctx, 15);
    ctx.stop_output("record").unwrap();
    drop(ctx);

    let samples = decode_audio(&path);
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let peak = left.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        (peak - 0.2506).abs() < 0.02,
        "tone at 0.5 with -6 dB gain should record at about 0.25, peak {peak}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn collections_save_and_load_item_filters() {
    let mut ctx = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Main").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x0000FFFFu32 })
        .unwrap();
    let box_src = ctx
        .create_source("color_source", "Box", &data! { "color" => 0x00FF00FFu32 })
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(bg, Transform::default());
    scene.add_source(box_src, Transform::default());
    let settings = data! { "color" => 0x00FF00FFu32, "similarity" => 0.1f64 };
    let filter = ctx.registry().create_filter("chroma_key", &settings).unwrap();
    assert!(scene.add_filter(1, filter, &settings));

    let collection = SceneCollection::from_context(&ctx, "Main").unwrap();
    let json = collection.to_json();
    assert!(json.contains("\"chroma_key\""), "filter missing in {json}");
    let loaded = SceneCollection::from_json(&json).unwrap();
    assert_eq!(loaded, collection);

    let mut ctx2 = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx2);
    loaded.apply(&mut ctx2).unwrap();
    let restored = ctx2.scene("Main").unwrap();
    assert_eq!(restored.filter_count(1), 1);
    assert_eq!(restored.items()[1].filter_ids(), vec!["chroma_key"]);
    let mut canvas = Canvas::new(32, 18);
    restored.render(&mut canvas, 0);
    // The keyed box is transparent: the blue background shows.
    assert_eq!(canvas.pixel(16, 9), [0, 0, 255, 255]);

    // Unknown filter ids are rejected when the collection is applied.
    let broken = SceneCollection::from_json(
        r#"{"name":"x","sources":[{"name":"S","id":"scene","scene":{"items":[{"source":"T","filters":[{"id":"no_such_filter"}]}]}},{"name":"T","id":"color_source"}]}"#,
    )
    .unwrap();
    let mut ctx3 = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx3);
    assert!(broken.apply(&mut ctx3).is_err());
    // Filters without a settings object default to empty settings.
    let sparse = SceneCollection::from_json(
        r#"{"name":"x","sources":[{"name":"S","id":"scene","scene":{"items":[{"source":"T","filters":[{"id":"crop"}]}]}},{"name":"T","id":"color_source"}]}"#,
    )
    .unwrap();
    let mut ctx4 = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx4);
    sparse.apply(&mut ctx4).unwrap();
    assert_eq!(ctx4.scene("S").unwrap().filter_count(0), 1);
}

#[test]
fn fade_crossfades_scene_audio() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg not found");
        return;
    }
    let mut ctx = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let a = ctx.create_scene("A").unwrap();
    let b = ctx.create_scene("B").unwrap();
    let red = ctx
        .create_source("color_source", "Red", &data! { "color" => 0xFF0000FFu32 })
        .unwrap();
    let blue = ctx
        .create_source("color_source", "Blue", &data! { "color" => 0x0000FFFFu32 })
        .unwrap();
    let tone = ctx
        .create_source(
            "tone_source",
            "Tone",
            &data! { "frequency" => 440.0f64, "volume" => 0.5f64 },
        )
        .unwrap();
    a.as_scene().unwrap().add_source(red, Transform::default());
    a.as_scene().unwrap().add_source(tone, Transform::default());
    // Scene B has no audio source: it mixes to silence.
    b.as_scene().unwrap().add_source(blue, Transform::default());

    let path = temp_path("fade_audio.mp4");
    let _ = std::fs::remove_file(&path);
    let path_str = path.to_string_lossy().to_string();
    let settings = data! { "path" => path_str.as_str(), "preset" => "ultrafast" };
    ctx.start_output("record", "ffmpeg_recording", "ffmpeg_rawvideo", "A", &settings)
        .unwrap();

    // 5 frames of scene A, then a 300 ms fade to scene B (9 frames at 30 fps).
    tick_realtime(&mut ctx, 5);
    ctx.switch_scene("B", "fade", 300, &Data::new()).unwrap();
    tick_realtime(&mut ctx, 10);
    ctx.stop_output("record").unwrap();
    drop(ctx);

    let samples = decode_audio(&path);
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    // 48 kHz / 30 fps = 1600 samples per frame and channel.
    let peak_of_frames = |from: usize, to: usize| {
        let start = from * 1600;
        let end = (to * 1600).min(left.len());
        left[start.min(left.len())..end]
            .iter()
            .fold(0.0f32, |m, s| m.max(s.abs()))
    };
    // Before the switch: full tone, peak about 0.5.
    let early = peak_of_frames(1, 4);
    assert!(early > 0.4, "tone before the switch is too quiet: {early}");
    // Middle of the fade (frames 10..11, weight about 4/9): about 0.22.
    let mid = peak_of_frames(10, 12);
    assert!(
        mid > 0.10 && mid < 0.32,
        "audio did not fade during the switch: middle peak {mid}"
    );
    // After the fade: scene B is silent.
    let late = peak_of_frames(16, 21);
    assert!(late < 0.03, "audio is not silent after the switch: {late}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn stinger_plays_a_video_file_at_the_switch() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg not found");
        return;
    }
    let stinger = temp_path("stinger.mp4");
    let _ = std::fs::remove_file(&stinger);
    let made = Command::new(ffmpeg_bin())
        .args([
            "-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i",
            "color=c=0x00FF00:s=32x18:d=1:r=30", "-an", "-c:v", "libx264", "-pix_fmt",
            "yuv420p",
        ])
        .arg(&stinger)
        .status()
        .expect("make stinger video");
    if !made.success() {
        eprintln!("skipped: cannot make the stinger test video");
        return;
    }
    let stinger_str = stinger.to_string_lossy().to_string();

    let (width, height) = (32usize, 18usize);
    let mut ctx = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let a = ctx.create_scene("A").unwrap();
    let b = ctx.create_scene("B").unwrap();
    let red = ctx
        .create_source("color_source", "Red", &data! { "color" => 0xFF0000FFu32 })
        .unwrap();
    let blue = ctx
        .create_source("color_source", "Blue", &data! { "color" => 0x0000FFFFu32 })
        .unwrap();
    a.as_scene().unwrap().add_source(red, Transform::default());
    b.as_scene().unwrap().add_source(blue, Transform::default());

    let path = temp_path("stinger_run.mp4");
    let _ = std::fs::remove_file(&path);
    let path_str = path.to_string_lossy().to_string();
    let settings = data! {
        "path" => path_str.as_str(),
        "preset" => "ultrafast",
        "audio" => false,
    };
    ctx.start_output("record", "ffmpeg_recording", "ffmpeg_rawvideo", "A", &settings)
        .unwrap();
    tick_realtime(&mut ctx, 3);
    ctx.switch_scene(
        "B",
        "stinger",
        900,
        &data! { "file" => stinger_str.as_str(), "transition_point" => 0.5f64 },
    )
    .unwrap();
    tick_realtime(&mut ctx, 28);
    ctx.stop_output("record").unwrap();
    drop(ctx);

    let frames = decode_rgba(&path, width, height);
    assert!(frames.len() >= 30, "expected 30 frames, got {}", frames.len());
    let pixel = |index: usize| {
        let f = &frames[index];
        [f[0] as i32, f[1] as i32, f[2] as i32]
    };
    // Before the switch: red.
    let p = pixel(1);
    assert!(p[0] > 200 && p[2] < 40, "frame 1 is not red: {p:?}");
    // During the switch: the green stinger video shows on at least one frame.
    let green = (3..30).any(|index| {
        let p = pixel(index);
        p[1] > 180 && p[0] < 80 && p[2] < 80
    });
    assert!(green, "the green stinger video never showed in the recording");
    // After the switch: the new scene (blue).
    let last = pixel(frames.len() - 1);
    assert!(last[0] < 60 && last[2] > 180, "last frame is not blue: {last:?}");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&stinger);
}

#[test]
fn mask_filter_hides_dark_mask_areas() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg not found");
        return;
    }
    let mask_path = temp_path("mask.png");
    let mask_str = mask_path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&mask_path);
    // Mask image: left half white, right half black.
    let made = Command::new(ffmpeg_bin())
        .args([
            "-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i",
            "color=c=black:s=16x16", "-vf",
            "drawbox=x=0:y=0:w=8:h=16:color=white:t=fill", "-frames:v", "1",
        ])
        .arg(&mask_path)
        .status()
        .expect("make mask image");
    if !made.success() {
        eprintln!("skipped: cannot make the mask test image");
        return;
    }

    let mut ctx = OBSContext::new(VideoInfo::new(32, 16, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Main").unwrap();
    let red = ctx
        .create_source("color_source", "Red", &data! { "color" => 0xFF0000FFu32 })
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(red, Transform::default());

    let settings = data! { "file" => mask_str.as_str() };
    let filter = ctx.registry().create_filter("mask", &settings).unwrap();
    assert!(scene.add_filter(0, filter, &settings));
    let mut canvas = Canvas::new(32, 16);
    scene.render(&mut canvas, 0);
    assert_eq!(canvas.pixel(4, 8), [255, 0, 0, 255]);
    assert_eq!(canvas.pixel(24, 8), [0, 0, 0, 0]);

    // Invert swaps the two halves (replace the first mask filter).
    assert!(scene.clear_filters(0));
    let inverted = data! { "file" => mask_str.as_str(), "invert" => true };
    let filter = ctx.registry().create_filter("mask", &inverted).unwrap();
    assert!(scene.add_filter(0, filter, &inverted));
    canvas.clear([0, 0, 0, 0]);
    scene.render(&mut canvas, 0);
    assert_eq!(canvas.pixel(4, 8), [0, 0, 0, 0]);
    assert_eq!(canvas.pixel(24, 8), [255, 0, 0, 255]);
    let _ = std::fs::remove_file(&mask_path);
}

#[test]
fn collections_save_and_load_the_default_transition() {
    let mut ctx = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Main").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x102030FFu32 })
        .unwrap();
    scene_src.as_scene().unwrap().add_source(bg, Transform::default());

    // Default is a cut.
    assert_eq!(ctx.default_transition().id, "cut");
    assert_eq!(ctx.default_transition().duration_ms, 0);
    // Unknown transitions are rejected.
    assert!(ctx.set_default_transition("nope", 100, &Data::new()).is_err());

    let settings = data! { "color" => 0x112233FFu32, "transition_point" => 0.4f64 };
    ctx.set_default_transition("stinger", 500, &settings).unwrap();
    let collection = SceneCollection::from_context(&ctx, "Main").unwrap();
    assert_eq!(collection.transition.id, "stinger");
    assert_eq!(collection.transition.duration_ms, 500);
    assert_eq!(collection.transition.settings, settings);
    let json = collection.to_json();
    assert!(json.contains("\"transition\""), "transition missing in {json}");
    let loaded = SceneCollection::from_json(&json).unwrap();
    assert_eq!(loaded, collection);

    let mut ctx2 = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx2);
    loaded.apply(&mut ctx2).unwrap();
    assert_eq!(ctx2.default_transition(), &collection.transition);

    // Old files without a transition load as a cut.
    let old = SceneCollection::from_json(
        r#"{"name":"old","sources":[{"name":"S","id":"scene"}]}"#,
    )
    .unwrap();
    assert_eq!(old.transition.id, "cut");
    assert_eq!(old.transition.duration_ms, 0);

    // Unknown transition ids fail when the collection is applied.
    let broken = SceneCollection::from_json(
        r#"{"name":"x","transition":{"id":"no_such_transition","duration_ms":100},"sources":[]}"#,
    )
    .unwrap();
    assert!(broken.apply(&mut ctx2).is_err());
}
