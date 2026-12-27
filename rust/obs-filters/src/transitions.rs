//! Scene transitions: cut, fade and stinger. Counterpart of
//! `plugins/obs-transitions`.

use crate::unpack_rgba;
use obs_capture::{capture_head_args, ffmpeg_bin, rawvideo_output_args, RawVideoPipe};
use obs_core::prelude::*;
use std::sync::Mutex;

/// Cut: no blend, the new scene shows at once.
pub struct CutTransition;

impl Transition for CutTransition {
    fn id(&self) -> &'static str {
        "cut"
    }

    fn instant(&self) -> bool {
        true
    }

    fn blend(&self, _from: &Canvas, to: &Canvas, _progress: f32, out: &mut Canvas) {
        out.pixels.copy_from_slice(&to.pixels);
    }
}

/// Fade: crossfade from the old scene to the new scene over the switch
/// time (for example 300 ms). The length comes from `switch_scene`.
pub struct FadeTransition;

impl Transition for FadeTransition {
    fn id(&self) -> &'static str {
        "fade"
    }

    fn blend(&self, from: &Canvas, to: &Canvas, progress: f32, out: &mut Canvas) {
        let p = progress.clamp(0.0, 1.0);
        let len = out.pixels.len().min(from.pixels.len()).min(to.pixels.len());
        if p >= 1.0 {
            out.pixels[..len].copy_from_slice(&to.pixels[..len]);
            return;
        }
        if p <= 0.0 {
            out.pixels[..len].copy_from_slice(&from.pixels[..len]);
            return;
        }
        let q = 1.0 - p;
        for i in 0..len {
            out.pixels[i] = (from.pixels[i] as f32 * q + to.pixels[i] as f32 * p).round() as u8;
        }
    }
}

/// Stinger: play a stinger video over the switch, or (without a video) fade
/// from the old scene to a color and then to the new scene.
///
/// Settings:
/// - `file` (text, default empty): video file played at the switch point.
///   The app decodes it with `ffmpeg` through a raw video pipe. When the
///   file is empty or cannot start, the color fade below is used.
/// - `color` (`0xRRGGBBAA`, default black `0x000000FF`).
/// - `transition_point` (0..=1, default 0.5): the part of the switch time
///   before the cut; before it the old scene is the base, after it the new
///   scene. Audio of the old scene fades out to this point and the audio of
///   the new scene fades in from it.
pub struct StingerTransition {
    params: Mutex<StingerParams>,
    video: Mutex<Option<StingerVideo>>,
}

#[derive(Debug, Clone)]
struct StingerParams {
    color: [u8; 4],
    transition_point: f32,
    file: String,
}

struct StingerVideo {
    width: u32,
    height: u32,
    pipe: RawVideoPipe,
}

impl StingerTransition {
    pub fn from_settings(settings: &Data) -> Self {
        let color = settings
            .get_int("color")
            .map(|c| unpack_rgba(c as u32))
            .unwrap_or([0, 0, 0, 255]);
        let transition_point = settings
            .get_float("transition_point")
            .unwrap_or(0.5)
            .clamp(0.0, 1.0) as f32;
        let file = settings.get_string("file").unwrap_or("").to_string();
        Self {
            params: Mutex::new(StingerParams {
                color,
                transition_point,
                file,
            }),
            video: Mutex::new(None),
        }
    }

    /// Start the stinger video pipe for a canvas size, once per switch.
    fn ensure_video<'a>(
        &self,
        guard: &'a mut Option<StingerVideo>,
        width: u32,
        height: u32,
    ) -> Option<&'a StingerVideo> {
        let needed = match guard.as_ref() {
            Some(video) => video.width != width || video.height != height,
            None => true,
        };
        if needed {
            let file = self.params.lock().unwrap().file.clone();
            if file.is_empty() || width == 0 || height == 0 {
                return None;
            }
            let mut args = capture_head_args();
            args.extend([
                "-re".into(),
                "-stream_loop".into(),
                "-1".into(),
                "-i".into(),
                file.clone(),
                "-an".into(),
                "-vf".into(),
                format!("scale={width}:{height}"),
            ]);
            args.extend(rawvideo_output_args(width, height));
            match RawVideoPipe::spawn(&ffmpeg_bin(None), &args, width, height) {
                Ok(pipe) => {
                    *guard = Some(StingerVideo {
                        width,
                        height,
                        pipe,
                    });
                }
                Err(err) => {
                    obs_core::log_error!(
                        "obs-filters",
                        "stinger video `{file}` did not start: {err}; using the color fade"
                    );
                    return None;
                }
            }
        }
        guard.as_ref()
    }

    /// Draw the stinger video over the base scene picture. Returns `false`
    /// when there is no video pipe (use the color fade then).
    fn blend_video(
        &self,
        from: &Canvas,
        to: &Canvas,
        progress: f32,
        transition_point: f32,
        out: &mut Canvas,
    ) -> bool {
        let base = if progress < transition_point { from } else { to };
        let mut guard = self.video.lock().unwrap();
        let Some(video) = self.ensure_video(&mut guard, out.width, out.height) else {
            return false;
        };
        let mut overlay = Canvas::new(out.width, out.height);
        let len = out
            .pixels
            .len()
            .min(base.pixels.len())
            .min(overlay.pixels.len());
        if !video.pipe.draw(&mut overlay) {
            // The video has no frame yet: show the base scene picture.
            out.pixels[..len].copy_from_slice(&base.pixels[..len]);
            return true;
        }
        drop(guard);
        let overlay = &overlay.pixels;
        let base = &base.pixels;
        for i in (0..len).step_by(4) {
            let sa = overlay[i + 3] as u32;
            if sa == 0 {
                out.pixels[i..i + 4].copy_from_slice(&base[i..i + 4]);
                continue;
            }
            if sa == 255 {
                out.pixels[i..i + 4].copy_from_slice(&overlay[i..i + 4]);
                continue;
            }
            let inv = 255 - sa;
            for c in 0..3 {
                out.pixels[i + c] =
                    ((base[i + c] as u32 * inv + overlay[i + c] as u32 * sa) / 255) as u8;
            }
            let ba = base[i + 3] as u32;
            out.pixels[i + 3] = (ba + (sa * (255 - ba)) / 255).min(255) as u8;
        }
        true
    }
}

impl Transition for StingerTransition {
    fn id(&self) -> &'static str {
        "stinger"
    }

    fn update(&self, settings: &Data) {
        let mut params = self.params.lock().unwrap();
        if let Some(color) = settings.get_int("color") {
            params.color = unpack_rgba(color as u32);
        }
        if let Some(point) = settings.get_float("transition_point") {
            params.transition_point = point.clamp(0.0, 1.0) as f32;
        }
        let new_file = settings.get_string("file").unwrap_or("").to_string();
        if new_file != params.file {
            params.file = new_file;
            // Drop the old pipe so the next blend starts the new file.
            *self.video.lock().unwrap() = None;
        }
    }

    fn audio_gain(&self, progress: f32) -> (f32, f32) {
        let tp = self.params.lock().unwrap().transition_point;
        let p = progress.clamp(0.0, 1.0);
        if tp <= 0.0 || tp >= 1.0 {
            return (1.0 - p, p);
        }
        if p < tp {
            (1.0 - p / tp, 0.0)
        } else {
            (0.0, (p - tp) / (1.0 - tp))
        }
    }

    fn blend(&self, from: &Canvas, to: &Canvas, progress: f32, out: &mut Canvas) {
        let params = self.params.lock().unwrap().clone();
        let p = progress.clamp(0.0, 1.0);
        let tp = params.transition_point;
        if !params.file.is_empty() && self.blend_video(from, to, p, tp, out) {
            return;
        }
        let len = out.pixels.len().min(from.pixels.len()).min(to.pixels.len());
        for i in 0..len {
            let (a, b, t) = if tp <= 0.0 {
                // No fade to color: blend straight from the old scene.
                (from.pixels[i], to.pixels[i], p)
            } else if p < tp {
                // Stage one: old scene fades to the stinger color.
                if tp >= 1.0 {
                    (from.pixels[i], params.color[i % 4], p)
                } else {
                    (from.pixels[i], params.color[i % 4], p / tp)
                }
            } else if tp >= 1.0 {
                // transition_point 1.0: the color stays until the end.
                (from.pixels[i], params.color[i % 4], 1.0)
            } else {
                // Stage two: stinger color fades to the new scene.
                (params.color[i % 4], to.pixels[i], (p - tp) / (1.0 - tp))
            };
            out.pixels[i] = (a as f32 * (1.0 - t) + b as f32 * t).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    fn solid(color: [u8; 4]) -> Canvas {
        let mut canvas = Canvas::new(2, 2);
        canvas.clear(color);
        canvas
    }

    #[test]
    fn cut_shows_the_new_scene_at_once() {
        let red = solid([255, 0, 0, 255]);
        let blue = solid([0, 0, 255, 255]);
        let mut out = Canvas::new(2, 2);
        let cut = CutTransition;
        assert!(cut.instant());
        cut.blend(&red, &blue, 0.1, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 0, 255, 255]);
    }

    #[test]
    fn fade_blends_linearly_and_audio_crossfades() {
        let red = solid([255, 0, 0, 255]);
        let blue = solid([0, 0, 255, 255]);
        let mut out = Canvas::new(2, 2);
        let fade = FadeTransition;
        assert!(!fade.instant());
        fade.blend(&red, &blue, 0.0, &mut out);
        assert_eq!(out.pixel(1, 1), [255, 0, 0, 255]);
        fade.blend(&red, &blue, 0.25, &mut out);
        let p = out.pixel(1, 1);
        assert_eq!(p, [191, 0, 64, 255]);
        fade.blend(&red, &blue, 0.5, &mut out);
        assert_eq!(out.pixel(1, 1), [128, 0, 128, 255]);
        fade.blend(&red, &blue, 1.0, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 0, 255, 255]);
        // Out of range values clamp.
        fade.blend(&red, &blue, 2.0, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 0, 255, 255]);
        // Audio: linear crossfade, old scene out, new scene in.
        let (from, to) = fade.audio_gain(0.0);
        assert_eq!((from, to), (1.0, 0.0));
        let (from, to) = fade.audio_gain(0.25);
        assert!((from - 0.75).abs() < 1e-6 && (to - 0.25).abs() < 1e-6);
        let (from, to) = fade.audio_gain(1.0);
        assert_eq!((from, to), (0.0, 1.0));
    }

    #[test]
    fn stinger_fades_to_color_then_to_new_scene() {
        let red = solid([255, 0, 0, 255]);
        let blue = solid([0, 0, 255, 255]);
        let mut out = Canvas::new(2, 2);
        let stinger = StingerTransition::from_settings(&data! {
            "color" => 0x00FF00FFu32,
            "transition_point" => 0.5f64,
        });
        assert!(!stinger.instant());
        // Start: old scene (red).
        stinger.blend(&red, &blue, 0.0, &mut out);
        assert_eq!(out.pixel(0, 0), [255, 0, 0, 255]);
        // Quarter: halfway from red to green.
        stinger.blend(&red, &blue, 0.25, &mut out);
        assert_eq!(out.pixel(0, 0), [128, 128, 0, 255]);
        // Midpoint: the stinger color.
        stinger.blend(&red, &blue, 0.5, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 255, 0, 255]);
        // Three quarters: halfway from green to blue.
        stinger.blend(&red, &blue, 0.75, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 128, 128, 255]);
        // End: new scene (blue).
        stinger.blend(&red, &blue, 1.0, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 0, 255, 255]);
        // Audio fades out to the transition point, then the new scene fades
        // in; the two never overlap.
        assert_eq!(stinger.audio_gain(0.25), (0.5, 0.0));
        assert_eq!(stinger.audio_gain(0.5), (0.0, 0.0));
        let (from, to) = stinger.audio_gain(0.75);
        assert_eq!((from, to), (0.0, 0.5));
        assert_eq!(stinger.audio_gain(1.0), (0.0, 1.0));
        // Default color is black and update changes it.
        let plain = StingerTransition::from_settings(&Data::new());
        plain.blend(&red, &blue, 0.5, &mut out);
        assert_eq!(out.pixel(0, 0), [0, 0, 0, 255]);
        plain.update(&data! { "color" => 0xFFFFFFFFu32, "transition_point" => 0.2f64 });
        plain.blend(&red, &blue, 0.2, &mut out);
        assert_eq!(out.pixel(0, 0), [255, 255, 255, 255]);
    }
}
