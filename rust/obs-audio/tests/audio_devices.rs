//! End-to-end audio device tests through the ffmpeg helper.
//!
//! They need `ffmpeg` and `ffprobe` in PATH (or `OBS_FFMPEG` / `OBS_FFPROBE`)
//! and are skipped when the tools are missing. No audio hardware is needed:
//! capture uses the `lavfi:` virtual input and monitor playback writes a WAV
//! file in place of the speakers.

use obs_core::prelude::*;
use obs_core::{data, OBSContext};
use std::path::{Path, PathBuf};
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
    std::env::temp_dir().join(format!("obs-audio-test-{}-{name}", std::process::id()))
}

/// Decode the first audio stream to interleaved f32 at 48 kHz stereo.
fn decode_audio(path: &Path) -> Vec<f32> {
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

/// Left channel samples from interleaved stereo.
fn left_channel(interleaved: &[f32]) -> Vec<f32> {
    interleaved.iter().step_by(2).copied().collect()
}

/// Frequency estimate in Hz from positive zero crossings after the first
/// audible sample.
fn tone_frequency(mono: &[f32], rate: f64) -> f64 {
    let peak = mono.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak <= 0.02 {
        return 0.0;
    }
    let Some(start) = mono.iter().position(|s| s.abs() > peak * 0.3) else {
        return 0.0;
    };
    let part = &mono[start..];
    // Hysteresis: one cycle = goes below -30 % of peak, then above +30 %.
    // Encoder noise near zero crossings does not count as a cycle.
    let hi = peak * 0.3;
    let lo = -hi;
    let mut below = false;
    let mut cycles = 0usize;
    for s in part {
        if *s < lo {
            below = true;
        } else if *s > hi && below {
            cycles += 1;
            below = false;
        }
    }
    cycles as f64 * rate / part.len() as f64
}

fn register_all(ctx: &mut OBSContext) {
    obs_builtin::register(ctx);
    obs_ffmpeg::register(ctx);
    obs_audio::register(ctx);
}

#[test]
fn microphone_is_recorded_to_mp4() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let mut ctx = OBSContext::new(VideoInfo::new(160, 90, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Scene").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x101828FFu32 })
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
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(bg, Transform::default());
    scene.add_source(mic.clone(), Transform::default());

    let path = temp_path("mic.mp4");
    let _ = std::fs::remove_file(&path);
    let path_str = path.to_string_lossy().to_string();
    let settings = data! { "path" => path_str.as_str() };
    ctx.start_output("record", "ffmpeg_recording", "ffmpeg_rawvideo", "Scene", &settings)
        .unwrap();

    // 30 frames at 30 fps = 1 second of real time.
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
    drop(ctx);

    let samples = decode_audio(&path);
    let mono = left_channel(&samples);
    let peak = mono.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    // FFmpeg's lavfi sine source has a peak of about 0.088.
    assert!(peak > 0.05, "recorded microphone audio is too quiet: peak {peak}");
    let freq = tone_frequency(&mono, 48_000.0);
    assert!((freq - 440.0).abs() < 15.0, "recorded tone frequency {freq} Hz, expected 440 Hz");
    // One second of audio, within a frame or two.
    assert!(mono.len() > 44_000 && mono.len() < 54_000, "audio length {} samples", mono.len());

    // The file has both video and audio streams.
    let probe = Command::new(ffprobe_bin())
        .args(["-v", "error", "-show_entries", "stream=codec_type,codec_name", "-of", "csv=p=0"])
        .arg(&path)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    assert!(text.contains("h264"), "no h264 stream in {text}");
    assert!(text.contains("aac"), "no aac stream in {text}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn monitor_plays_the_mixed_scene_audio() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let peak_of = |samples: &[f32]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let wav = temp_path("monitor.wav");
    let _ = std::fs::remove_file(&wav);
    let wav_str = wav.to_string_lossy().to_string();
    // Same raw f32le 48 kHz stereo input as the ALSA monitor, but written to
    // a WAV file instead of the speakers.
    let args: Vec<String> = [
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "f32le",
        "-ar",
        "48000",
        "-ac",
        "2",
        "-i",
        "pipe:0",
        "-c:a",
        "pcm_s16le",
        wav_str.as_str(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let sink = obs_audio::MonitorSink::spawn(&ffmpeg_bin(), &args).expect("spawn monitor sink");

    let mut ctx = OBSContext::new(VideoInfo::new(64, 36, Fps::new_unchecked(30, 1)));
    register_all(&mut ctx);
    let scene_src = ctx.create_scene("Main").unwrap();
    let tone = ctx
        .create_source(
            "tone_source",
            "Tone",
            &data! { "frequency" => 440.0f64, "volume" => 0.5f64 },
        )
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    let tone_item = scene.add_source(tone, Transform::default());
    ctx.set_audio_monitor("Main", Box::new(sink)).unwrap();
    assert!(ctx.has_audio_monitor());

    ctx.start_output("rec", "obs_null_output", "obs_null", "Main", &Data::new())
        .unwrap();
    // 30 frames at 30 fps = 48000 samples = 1 second.
    for _ in 0..30 {
        ctx.tick_video().unwrap();
    }
    ctx.stop_output("rec");
    ctx.clear_audio_monitor();
    assert!(!ctx.has_audio_monitor());

    let samples = decode_audio(&wav);
    let mono = left_channel(&samples);
    assert_eq!(mono.len(), 48_000, "monitor played {} samples, expected 48000", mono.len());
    let first_peak = peak_of(&mono[..1600]);
    assert!((first_peak - 0.5).abs() < 0.02, "first block should be the 0.5 tone, peak {first_peak}");
    let freq = tone_frequency(&mono, 48_000.0);
    assert!((freq - 440.0).abs() < 5.0, "monitor tone frequency {freq} Hz");

    // Muting the item silences the monitor; volume scales it.
    let sink2 = obs_audio::MonitorSink::spawn(&ffmpeg_bin(), &args).expect("spawn monitor sink 2");
    ctx.set_audio_monitor("Main", Box::new(sink2)).unwrap();
    assert!(scene.set_volume(tone_item, 0.25));
    ctx.start_output("rec", "obs_null_output", "obs_null", "Main", &Data::new())
        .unwrap();
    for _ in 0..10 {
        ctx.tick_video().unwrap();
    }
    ctx.stop_output("rec");
    ctx.clear_audio_monitor();
    let samples2 = decode_audio(&wav);
    let mono2 = left_channel(&samples2);
    // Tone source volume 0.5 times item volume 0.25 = 0.125.
    let second_peak = peak_of(&mono2[..1600]);
    assert!((second_peak - 0.125).abs() < 0.02, "volume 0.25 should play at 0.125, peak {second_peak}");
    let _ = std::fs::remove_file(&wav);
}
