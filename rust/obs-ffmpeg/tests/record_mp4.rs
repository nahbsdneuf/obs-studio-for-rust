//! End-to-end checks: scene (video + tone audio) -> ffmpeg_recording ->
//! MP4/FLV. Decodes the result again and checks video color and audio level.
//!
//! Skipped when `ffmpeg` or `ffprobe` is not installed.

use obs_builtin::register as register_builtin;
use obs_core::data;
use obs_core::prelude::*;
use std::path::Path;
use std::process::{Command, Stdio};

fn have_tool(bin: &str) -> bool {
    Command::new(bin)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn ffmpeg_bin() -> String {
    std::env::var("OBS_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_string())
}

fn ffprobe_bin() -> String {
    std::env::var("OBS_FFPROBE").unwrap_or_else(|_| "ffprobe".to_string())
}

fn ffprobe_stream(ffprobe: &str, path: &str, stream: &str) -> String {
    let probe = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            stream,
            "-show_entries",
            "stream=codec_name,width,height,channels,sample_rate",
            "-of",
            "default=nw=1:nk=1",
            path,
        ])
        .output()
        .unwrap();
    assert!(
        probe.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&probe.stderr)
    );
    String::from_utf8_lossy(&probe.stdout).to_string()
}

/// Build a 64x48 @ 10 fps context with a blue background and a 0.5 volume
/// 480 Hz tone.
fn build_recording_context(ffmpeg: &str) -> OBSContext {
    let mut ctx = OBSContext::new(VideoInfo::new(64, 48, Fps::new_unchecked(10, 1)));
    register_builtin(&mut ctx);
    obs_ffmpeg::register(&mut ctx);

    let scene_src = ctx.create_scene("Scene").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x2040C0FFu32 })
        .unwrap();
    let tone = ctx
        .create_source(
            "tone_source",
            "Tone",
            &data! { "frequency" => 480.0f64, "volume" => 0.5f64 },
        )
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(bg, Transform::default());
    scene.add_source(tone, Transform::default());
    let _ = ffmpeg;
    ctx
}

#[test]
fn records_mp4_with_h264_and_aac() {
    let ffmpeg = ffmpeg_bin();
    let ffprobe = ffprobe_bin();
    if !have_tool(&ffmpeg) || !have_tool(&ffprobe) {
        eprintln!("skipping records_mp4_with_h264_and_aac: ffmpeg/ffprobe not found");
        return;
    }

    let path = std::env::temp_dir().join(format!("obs_rs_ffmpeg_{}.mp4", std::process::id()));
    let path_str = path.to_str().unwrap().to_string();
    let _ = std::fs::remove_file(&path);

    const W: u32 = 64;
    const H: u32 = 48;
    let mut ctx = build_recording_context(&ffmpeg);

    let settings = data! {
        "path" => path_str.as_str(),
        "ffmpeg" => ffmpeg.as_str(),
    };
    ctx.start_output("rec", "ffmpeg_recording", "ffmpeg_rawvideo", "Scene", &settings)
        .unwrap();
    for _ in 0..8 {
        ctx.tick_video().unwrap();
    }
    let stats = ctx.stop_output("rec").unwrap();
    assert_eq!(stats.packets, 8);
    assert_eq!(stats.bytes, 8 * W as u64 * H as u64 * 4);

    let meta = std::fs::metadata(&path).expect("mp4 file was not written");
    assert!(meta.len() > 100, "mp4 file is too small: {} bytes", meta.len());

    // Video stream: H.264, 64x48.
    let video = ffprobe_stream(&ffprobe, &path_str, "v:0");
    let vlines: Vec<&str> = video.lines().collect();
    assert_eq!(vlines.first(), Some(&"h264"), "ffprobe video: {video}");
    assert!(vlines.contains(&"64"), "ffprobe video: {video}");
    assert!(vlines.contains(&"48"), "ffprobe video: {video}");

    // Audio stream: AAC, 2 channels, 48 kHz.
    let audio = ffprobe_stream(&ffprobe, &path_str, "a:0");
    let alines: Vec<&str> = audio.lines().collect();
    assert_eq!(alines.first(), Some(&"aac"), "ffprobe audio: {audio}");
    assert!(alines.contains(&"2"), "ffprobe audio: {audio}");
    assert!(alines.contains(&"48000"), "ffprobe audio: {audio}");

    // Decode the video and check that the color survived encoding.
    let decoded = Command::new(&ffmpeg)
        .args([
            "-v", "error", "-i", &path_str, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt",
            "rgba", "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        decoded.status.success(),
        "decode failed: {}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    assert_eq!(decoded.stdout.len(), (W * H * 4) as usize);
    let got = [
        decoded.stdout[0] as i32,
        decoded.stdout[1] as i32,
        decoded.stdout[2] as i32,
    ];
    let want = [0x20i32, 0x40, 0xC0];
    for c in 0..3 {
        assert!(
            (got[c] - want[c]).abs() <= 12,
            "decoded pixel {got:?} is not close to {want:?}"
        );
    }

    // Decode the audio and check that the tone is in the file.
    let decoded_audio = Command::new(&ffmpeg)
        .args([
            "-v", "error", "-i", &path_str, "-map", "0:a:0", "-f", "f32le", "-ac", "2", "-ar",
            "48000", "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        decoded_audio.status.success(),
        "audio decode failed: {}",
        String::from_utf8_lossy(&decoded_audio.stderr)
    );
    let samples: Vec<f32> = decoded_audio
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    // 8 frames at 10 fps = 0.8 s = ~38400 samples per channel.
    assert!(samples.len() > 70_000, "too few audio samples: {}", samples.len());
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((peak - 0.5).abs() < 0.15, "audio peak {peak} is not close to 0.5");

    let _ = std::fs::remove_file(&path);
    assert!(!Path::new(&path_str).exists());
}

#[test]
fn streams_flv_to_local_target() {
    let ffmpeg = ffmpeg_bin();
    let ffprobe = ffprobe_bin();
    if !have_tool(&ffmpeg) || !have_tool(&ffprobe) {
        eprintln!("skipping streams_flv_to_local_target: ffmpeg/ffprobe not found");
        return;
    }

    // FLV is the container used for RTMP. Writing it to a local file tests
    // the same FFmpeg settings without a streaming server.
    let path = std::env::temp_dir().join(format!("obs_rs_stream_{}.flv", std::process::id()));
    let path_str = path.to_str().unwrap().to_string();
    let _ = std::fs::remove_file(&path);

    let mut ctx = build_recording_context(&ffmpeg);
    let settings = data! {
        "path" => path_str.as_str(),
        "ffmpeg" => ffmpeg.as_str(),
        "stream" => true,
    };
    ctx.start_output("stream", "ffmpeg_recording", "ffmpeg_rawvideo", "Scene", &settings)
        .unwrap();
    for _ in 0..8 {
        ctx.tick_video().unwrap();
    }
    let stats = ctx.stop_output("stream").unwrap();
    assert_eq!(stats.packets, 8);

    let meta = std::fs::metadata(&path).expect("flv file was not written");
    assert!(meta.len() > 100, "flv file is too small: {} bytes", meta.len());

    let video = ffprobe_stream(&ffprobe, &path_str, "v:0");
    assert!(video.lines().next() == Some("h264"), "ffprobe video: {video}");
    let audio = ffprobe_stream(&ffprobe, &path_str, "a:0");
    assert!(audio.lines().next() == Some("aac"), "ffprobe audio: {audio}");

    let format = Command::new(&ffprobe)
        .args(["-v", "error", "-show_entries", "format=format_name", "-of", "default=nw=1:nk=1", &path_str])
        .output()
        .unwrap();
    let format_name = String::from_utf8_lossy(&format.stdout);
    assert!(format_name.contains("flv"), "container is not FLV: {format_name}");

    let _ = std::fs::remove_file(&path);
}
