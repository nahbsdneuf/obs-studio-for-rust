//! Reconnect and replay buffer tests for the FFmpeg outputs.
//!
//! The reconnect test needs no network: a local TCP socket plays a broken
//! RTMP server. Both tests need `ffmpeg`/`ffprobe` and are skipped when the
//! tools are missing.

use obs_core::data;
use obs_core::prelude::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

fn tools_available() -> bool {
    have_tool(&ffmpeg_bin()) && have_tool(&ffprobe_bin())
}

/// 32x18 @ 10 fps context with a blue background and a 0.4 volume tone.
fn build_ctx() -> OBSContext {
    let mut ctx = OBSContext::new(VideoInfo::new(32, 18, Fps::new_unchecked(10, 1)));
    obs_builtin::register(&mut ctx);
    obs_ffmpeg::register(&mut ctx);
    let scene_src = ctx.create_scene("Scene").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x2040C0FFu32 })
        .unwrap();
    let tone = ctx
        .create_source(
            "tone_source",
            "Tone",
            &data! { "frequency" => 440.0f64, "volume" => 0.4f64 },
        )
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(bg, Transform::default());
    scene.add_source(tone, Transform::default());
    ctx
}

/// Tick in real time like the frontend.
fn tick_realtime(ctx: &mut OBSContext, frames: u64) -> Result<()> {
    let started = Instant::now();
    let frame_ns = ctx.video().frame_duration_ns();
    for i in 1..=frames {
        ctx.tick_video()?;
        let deadline = started + Duration::from_nanos(i * frame_duration_ns(frame_ns));
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    Ok(())
}

fn frame_duration_ns(ns: u64) -> u64 {
    ns
}

#[test]
fn stream_output_reconnects_after_a_broken_connection() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    // Local fake RTMP server: the first connection gets a bad answer and
    // closes (FFmpeg fails), the second connection is kept open.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel::<u32>();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_server = stop.clone();
    std::thread::spawn(move || {
        let mut count = 0u32;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            count += 1;
            let _ = tx.send(count);
            if count == 1 {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let mut buf = [0u8; 64];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"NOT RTMP\r\n");
                let _ = stream.flush();
                drop(stream);
            } else {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let mut buf = [0u8; 4096];
                while !stop_server.load(Ordering::Relaxed) {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                || e.kind() == std::io::ErrorKind::TimedOut => {}
                        Err(_) => break,
                    }
                }
                break;
            }
        }
    });

    let mut ctx = build_ctx();
    let url = format!("rtmp://127.0.0.1:{port}/live/key");
    let settings = data! {
        "path" => url.as_str(),
        "stream" => true,
        "reconnect" => true,
        "reconnect_delay_ms" => 100i64,
        "max_reconnects" => 3i64,
        "audio" => false,
        "preset" => "ultrafast",
    };
    ctx.start_output("stream", "ffmpeg_stream", "ffmpeg_rawvideo", "Scene", &settings)
        .unwrap();

    let started = Instant::now();
    let mut accepts = 0u32;
    let mut pipeline_error: Option<String> = None;
    while started.elapsed() < Duration::from_secs(10) {
        if let Err(err) = ctx.tick_video() {
            pipeline_error = Some(err.to_string());
            break;
        }
        while let Ok(n) = rx.try_recv() {
            accepts = n;
        }
        if accepts >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    stop.store(true, Ordering::Relaxed);
    let _ = ctx.stop_output("stream");
    assert!(
        pipeline_error.is_none(),
        "stream output failed before reconnecting: {pipeline_error:?}"
    );
    assert!(
        accepts >= 2,
        "stream did not reconnect: the server saw {accepts} connection(s)"
    );
}

#[test]
fn replay_buffer_saves_a_recent_clip() {
    if !tools_available() {
        eprintln!("skipped: ffmpeg/ffprobe not found");
        return;
    }
    let clip = std::env::temp_dir().join(format!("obs_rs_replay_{}.mp4", std::process::id()));
    let seg_dir = std::env::temp_dir().join(format!("obs_rs_replay_seg_{}", std::process::id()));
    let clip_str = clip.to_string_lossy().to_string();
    let dir_str = seg_dir.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&clip);
    let _ = std::fs::remove_dir_all(&seg_dir);

    let mut ctx = build_ctx();
    let settings = data! {
        "replay_ms" => 1000i64,
        "replay_dir" => dir_str.as_str(),
        "preset" => "ultrafast",
    };
    ctx.start_output("replay", "ffmpeg_replay", "ffmpeg_rawvideo", "Scene", &settings)
        .unwrap();
    // 4.5 s at 10 fps; the buffer keeps about the last second.
    tick_realtime(&mut ctx, 45).unwrap();
    let saved = ctx.save_replay("replay", &clip_str).unwrap();
    assert!(saved, "replay buffer did not write a clip");
    ctx.stop_output("replay");
    drop(ctx);

    let meta = std::fs::metadata(&clip).expect("replay clip was not written");
    assert!(meta.len() > 200, "replay clip is too small: {} bytes", meta.len());
    let probe = Command::new(ffprobe_bin())
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_name",
            "-of",
            "default=nw=1:nk=1",
            &clip_str,
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let duration: f64 = lines
        .iter()
        .find_map(|l| l.parse::<f64>().ok())
        .unwrap_or_else(|| panic!("cannot read clip duration from ffprobe: {text}"));
    assert!(
        duration > 0.5 && duration < 3.0,
        "replay clip should hold about the last second of 4.5 s, duration {duration}, ffprobe: {text}"
    );
    assert!(lines.contains(&"h264"), "replay clip is not H.264: {text}");

    let _ = std::fs::remove_file(&clip);
    let _ = std::fs::remove_dir_all(&seg_dir);
}
