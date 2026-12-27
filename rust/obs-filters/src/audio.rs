//! Audio filters: gain and noise gate. Counterpart of
//! `plugins/obs-filters/gain-filter.c` and `noise-gate-filter.c`.

use obs_core::prelude::*;
use std::sync::Mutex;

/// Gain filter: multiply the audio block by 10^(dB/20).
///
/// Settings: `db` (-60..=30, default 0). +6 dB is about double, -6 dB about
/// half, -60 dB is nearly silent.
pub struct GainFilter {
    factor: Mutex<f32>,
}

impl GainFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let db = settings.get_float("db").unwrap_or(0.0).clamp(-60.0, 30.0) as f32;
        Self {
            factor: Mutex::new(db_factor(db)),
        }
    }
}

fn db_factor(db: f32) -> f32 {
    if db <= -60.0 {
        // -60 dB and lower: treat as silence instead of 0.001.
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

impl Filter for GainFilter {
    fn id(&self) -> &'static str {
        "gain"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props
            .add_float("db", "Gain (dB)", 0.0)
            .set_range(-60.0, 30.0)
            .set_step(0.1);
        props
    }

    fn update(&self, settings: &Data) {
        if let Some(db) = settings.get_float("db") {
            *self.factor.lock().unwrap() = db_factor(db.clamp(-60.0, 30.0) as f32);
        }
    }

    fn audio(&self, _info: &AudioInfo, mut frame: AudioFrame) -> AudioFrame {
        let factor = *self.factor.lock().unwrap();
        if (factor - 1.0).abs() > 1e-6 {
            for sample in frame.data.iter_mut() {
                *sample *= factor;
            }
        }
        frame
    }
}

/// Noise gate: silence audio below a threshold, with an attack and release
/// time so the gate opens and closes smoothly.
///
/// Settings: `threshold_db` (-100..=0, default -50), `attack_ms` (default
/// 25: time to open), `release_ms` (default 150: time to close).
pub struct NoiseGateFilter {
    params: Mutex<GateParams>,
    gain: Mutex<f32>,
}

#[derive(Debug, Clone, Copy)]
struct GateParams {
    threshold_db: f32,
    attack_ms: f32,
    release_ms: f32,
}

impl NoiseGateFilter {
    pub fn from_settings(settings: &Data) -> Self {
        let params = GateParams {
            threshold_db: settings
                .get_float("threshold_db")
                .unwrap_or(-50.0)
                .clamp(-100.0, 0.0) as f32,
            attack_ms: settings
                .get_float("attack_ms")
                .unwrap_or(25.0)
                .clamp(0.1, 1000.0) as f32,
            release_ms: settings
                .get_float("release_ms")
                .unwrap_or(150.0)
                .clamp(1.0, 5000.0) as f32,
        };
        Self {
            params: Mutex::new(params),
            gain: Mutex::new(0.0),
        }
    }

    /// Current gate gain (0 = closed, 1 = open).
    pub fn gain(&self) -> f32 {
        *self.gain.lock().unwrap()
    }
}

impl Filter for NoiseGateFilter {
    fn id(&self) -> &'static str {
        "noise_gate"
    }

    fn properties(&self) -> Properties {
        let mut props = Properties::new();
        props
            .add_float("threshold_db", "Threshold (dB)", -50.0)
            .set_range(-100.0, 0.0)
            .set_step(0.1);
        props
            .add_float("attack_ms", "Attack (ms)", 25.0)
            .set_range(0.1, 1000.0)
            .set_step(0.1);
        props
            .add_float("release_ms", "Release (ms)", 150.0)
            .set_range(1.0, 5000.0)
            .set_step(1.0);
        props
    }

    fn update(&self, settings: &Data) {
        let mut params = self.params.lock().unwrap();
        if let Some(v) = settings.get_float("threshold_db") {
            params.threshold_db = v.clamp(-100.0, 0.0) as f32;
        }
        if let Some(v) = settings.get_float("attack_ms") {
            params.attack_ms = v.clamp(0.1, 1000.0) as f32;
        }
        if let Some(v) = settings.get_float("release_ms") {
            params.release_ms = v.clamp(1.0, 5000.0) as f32;
        }
    }

    fn audio(&self, info: &AudioInfo, mut frame: AudioFrame) -> AudioFrame {
        let params = *self.params.lock().unwrap();
        let channels = info.channels as usize;
        if channels == 0 || frame.frames == 0 {
            return frame;
        }
        let rate = info.sample_rate.max(1) as f32;
        let threshold = 10f32.powf(params.threshold_db / 20.0);
        let peak = frame.peak();
        let target = if peak >= threshold { 1.0f32 } else { 0.0f32 };
        // Per-sample smoothing coefficients: gain moves towards the target
        // with the attack time when opening and the release time when closing.
        let attack = (-1.0 / (params.attack_ms / 1000.0 * rate)).exp();
        let release = (-1.0 / (params.release_ms / 1000.0 * rate)).exp();
        let coeff = if target > 0.0 { attack } else { release };
        let frames = frame.frames;
        let mut gain = self.gain.lock().unwrap();
        for i in 0..frames {
            // Only move the gain when it is not already at the target.
            if (gain.max(0.0) - target).abs() > 1e-4 {
                let g = target + (*gain - target) * coeff;
                *gain = g;
            }
            let g = *gain;
            for c in 0..channels {
                frame.data[c * frames + i] *= g;
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obs_core::data;

    fn constant_frame(info: AudioInfo, frames: usize, value: f32) -> AudioFrame {
        let mut frame = AudioFrame::silence(info, frames);
        frame.data.iter_mut().for_each(|s| *s = value);
        frame
    }

    #[test]
    fn gain_scales_by_decibels() {
        let info = AudioInfo::new(48_000, 2);
        let frame = constant_frame(info, 16, 0.5);
        let plus6 = GainFilter::from_settings(&data! { "db" => 6.0f64 });
        let out = plus6.audio(&info, frame.clone());
        // 10^(6/20) = 1.995 -> about double.
        assert!((out.peak() - 0.9976).abs() < 0.001);
        let minus6 = GainFilter::from_settings(&data! { "db" => -6.0f64 });
        let out = minus6.audio(&info, frame.clone());
        assert!((out.peak() - 0.2506).abs() < 0.001);
        // -60 dB is silence.
        let mute = GainFilter::from_settings(&data! { "db" => -60.0f64 });
        assert_eq!(mute.audio(&info, frame.clone()).peak(), 0.0);
        // 0 dB leaves the frame alone.
        let flat = GainFilter::from_settings(&Data::new());
        assert_eq!(flat.audio(&info, frame.clone()), frame);
        // Update changes the gain.
        flat.update(&data! { "db" => 20.0f64 });
        assert!((flat.audio(&info, frame).peak() - 5.0).abs() < 0.01);
        assert_eq!(flat.properties().len(), 1);
    }

    #[test]
    fn noise_gate_opens_on_loud_audio_and_closes_on_quiet_audio() {
        let info = AudioInfo::new(48_000, 1);
        let gate = NoiseGateFilter::from_settings(&data! {
            "threshold_db" => -20.0f64,
            "attack_ms" => 1.0f64,
            "release_ms" => 5.0f64,
        });
        assert_eq!(gate.gain(), 0.0);
        // Quiet block (0.01 = -40 dB) below the -20 dB (0.1) threshold: stays closed.
        let quiet = constant_frame(info, 480, 0.01);
        let out = gate.audio(&info, quiet);
        assert_eq!(out.peak(), 0.0);
        assert!(gate.gain() < 0.001);

        // Loud block (0.5) opens the gate: the end of the block is near full level.
        let loud = constant_frame(info, 480, 0.5);
        let out = gate.audio(&info, loud);
        let ch = out.channel(0).unwrap();
        assert!(ch[0] < ch[479], "gain must ramp up");
        assert!((ch[479] - 0.5).abs() < 0.01, "gate open at the end: {}", ch[479]);
        assert!(gate.gain() > 0.98);

        // A quiet block ramps the gain down by the release time (5 ms):
        // after 10 ms of quiet the gain is down to about 13 % of its peak.
        let quiet = constant_frame(info, 480, 0.01);
        let out = gate.audio(&info, quiet);
        let ch = out.channel(0).unwrap();
        assert!(ch[0] > ch[479], "gain must ramp down");
        assert!(gate.gain() < 0.2, "gate must be nearly closed: {}", gate.gain());
        assert!(ch[479] < 0.002, "gate nearly closed at the end: {}", ch[479]);
        // Another long quiet block closes it fully: the last sample is silent.
        let quiet = constant_frame(info, 4800, 0.01);
        let out = gate.audio(&info, quiet);
        assert!(out.channel(0).unwrap()[4799].abs() < 0.00001);
        assert!(gate.gain() < 1e-4);

        // A block right at about the threshold passes.
        let gate2 = NoiseGateFilter::from_settings(&data! {
            "threshold_db" => -20.0f64,
            "attack_ms" => 0.1f64,
        });
        let medium = constant_frame(AudioInfo::new(48_000, 2), 4800, 0.2);
        let out = gate2.audio(&AudioInfo::new(48_000, 2), medium);
        assert!(out.peak() > 0.19);
        assert_eq!(gate2.properties().len(), 3);
        gate2.update(&data! { "threshold_db" => -10.0f64 });
        let medium = constant_frame(AudioInfo::new(48_000, 2), 4800, 0.2);
        let out = gate2.audio(&AudioInfo::new(48_000, 2), medium);
        // 0.2 = -14 dB is now below the -10 dB threshold: closes.
        assert!(out.peak() < 0.2);
    }
}
