//! Raw RGBA video pipes from a helper `ffmpeg` process.
//!
//! The capture sources in this crate all use the same helper-process design
//! as audio capture and recording: `ffmpeg` reads the device or file and
//! writes raw RGBA frames to its stdout. One reader thread keeps only the
//! newest frame in a small buffer and drops older frames, so latency and
//! memory stay low and a slow renderer never builds a queue of old frames.

use obs_core::prelude::*;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Options every capture process starts with.
pub fn capture_head_args() -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
    ]
}

/// Output options: raw RGBA frames to `pipe:1`, no audio or subtitles.
pub fn rawvideo_output_args(width: u32, height: u32) -> Vec<String> {
    vec![
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-s".into(),
        format!("{width}x{height}"),
        "pipe:1".into(),
    ]
}

struct FrameSlot {
    /// Newest RGBA frame. Swapped with the reader thread's buffer.
    data: Vec<u8>,
    has_frame: bool,
}

/// Running `ffmpeg` video capture process and its newest frame.
pub struct RawVideoPipe {
    width: u32,
    height: u32,
    slot: Arc<Mutex<FrameSlot>>,
    frames: Arc<AtomicU64>,
    child: Mutex<Option<Child>>,
}

impl RawVideoPipe {
    /// Start `program` with `args`. The process must write raw RGBA frames of
    /// `width` x `height` to its stdout.
    pub fn spawn(
        program: &str,
        args: &[String],
        width: u32,
        height: u32,
    ) -> std::io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no capture stdout"))?;
        let size = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        let slot = Arc::new(Mutex::new(FrameSlot {
            data: Vec::new(),
            has_frame: false,
        }));
        let slot_reader = slot.clone();
        let frames = Arc::new(AtomicU64::new(0));
        let frames_reader = frames.clone();
        std::thread::spawn(move || {
            if size == 0 {
                return;
            }
            let mut buf = vec![0u8; size];
            loop {
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                {
                    let mut slot = slot_reader.lock().unwrap();
                    // Swap buffers so there is no copy. The old slot buffer
                    // may be empty on the first frame; give it the frame
                    // size again for the next read.
                    std::mem::swap(&mut slot.data, &mut buf);
                    slot.has_frame = true;
                    if buf.len() != size {
                        buf.resize(size, 0);
                    }
                }
                frames_reader.fetch_add(1, Ordering::Relaxed);
            }
        });
        Ok(Self {
            width,
            height,
            slot,
            frames,
            child: Mutex::new(Some(child)),
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Frames received from the process so far.
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// Draw the newest frame into `canvas`, scaled to fill it. Returns
    /// `false` when no frame has arrived yet.
    pub fn draw(&self, canvas: &mut Canvas) -> bool {
        let slot = self.slot.lock().unwrap();
        if !slot.has_frame {
            return false;
        }
        blit_nearest(&slot.data, self.width, self.height, canvas);
        true
    }
}

impl Drop for RawVideoPipe {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Scale `src` (RGBA, `sw` x `sh`) to fill `canvas` with nearest-neighbour
/// sampling. A frame that already matches the canvas size is a memcpy.
pub fn blit_nearest(src: &[u8], sw: u32, sh: u32, canvas: &mut Canvas) {
    let expected = (sw as usize)
        .saturating_mul(sh as usize)
        .saturating_mul(4);
    if sw == 0 || sh == 0 || src.len() != expected {
        return;
    }
    if sw == canvas.width && sh == canvas.height {
        canvas.pixels.copy_from_slice(src);
        return;
    }
    let cw = canvas.width as usize;
    let ch = canvas.height as usize;
    if cw == 0 || ch == 0 {
        return;
    }
    let sw = sw as usize;
    let sh = sh as usize;
    let mut xs = vec![0usize; cw];
    for (x, slot) in xs.iter_mut().enumerate() {
        *slot = (x * sw / cw) * 4;
    }
    for y in 0..ch {
        let sy = y * sh / ch;
        let srow = &src[sy * sw * 4..(sy + 1) * sw * 4];
        let drow = &mut canvas.pixels[y * cw * 4..(y + 1) * cw * 4];
        for (x, &sx) in xs.iter().enumerate() {
            drow[x * 4..x * 4 + 4].copy_from_slice(&srow[sx..sx + 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blit_copies_same_size_and_scales_other_sizes() {
        let mut canvas = Canvas::new(2, 2);
        let frame = vec![
            255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255,
        ];
        blit_nearest(&frame, 2, 2, &mut canvas);
        assert_eq!(canvas.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(canvas.pixel(1, 1), [0, 255, 0, 255]);

        // A 2x2 frame fills a 4x4 canvas: each pixel becomes 2x2.
        let mut big = Canvas::new(4, 4);
        blit_nearest(&frame, 2, 2, &mut big);
        assert_eq!(big.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(big.pixel(1, 1), [255, 0, 0, 255]);
        assert_eq!(big.pixel(2, 2), [0, 255, 0, 255]);
        assert_eq!(big.pixel(3, 3), [0, 255, 0, 255]);

        // Wrong size is ignored.
        let mut same = Canvas::new(2, 2);
        same.clear([1, 2, 3, 4]);
        blit_nearest(&[0; 4], 2, 2, &mut same);
        assert_eq!(same.pixel(0, 0), [1, 2, 3, 4]);
    }
}
