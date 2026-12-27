//! Audio device list. Counterpart of device enumeration in
//! `libobs/audio-monitoring` (`pulse`, `alsa`, `wasapi`, `coreaudio`).
//!
//! On Linux the list comes from `/proc/asound/pcm` (ALSA hardware devices) or
//! from `pactl` when PulseAudio/PipeWire is running. On Windows it comes from
//! `ffmpeg -list_devices true -f dshow -i dummy`; on macOS from
//! `ffmpeg -f avfoundation -list_devices true -i ""`.

use std::process::Command;

/// One capture or playback device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// Value to pass as the device name (`--mic <ID>`, `--monitor-device <ID>`).
    pub id: String,
    /// Name for people.
    pub name: String,
    /// `true` for a capture device (microphone, line in), `false` for an
    /// output device (speakers, headphones).
    pub is_input: bool,
}

/// Linux: parse `/proc/asound/pcm`. Lines look like
/// `00-00: ALC892 Analog : ALC892 Analog : playback 1 : capture 1`.
/// Each card/device pair that has capture becomes an input device, and each
/// pair with playback becomes an output device, with id `hw:CARD,DEVICE`.
pub fn parse_proc_asound_pcm(text: &str) -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let mut parts = line.split(" : ");
        let Some(first) = parts.next() else { continue };
        // First column starts with `CARD-DEVICE:` before the device name.
        let id_part = first.split(':').next().unwrap_or("").trim();
        let Some((card_part, dev_part)) = id_part.split_once('-') else {
            continue;
        };
        let (Ok(card), Ok(dev)) = (card_part.trim().parse::<u32>(), dev_part.trim().parse::<u32>())
        else {
            continue;
        };
        let caps = parts.collect::<Vec<_>>().join(" : ").to_lowercase();
        let name_part = line
            .split(" : ")
            .nth(1)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("ALSA device");
        let id = format!("hw:{card},{dev}");
        let name = format!("{name_part} ({id})");
        if caps.contains("capture") {
            devices.push(AudioDevice {
                id: id.clone(),
                name: name.clone(),
                is_input: true,
            });
        }
        if caps.contains("playback") {
            devices.push(AudioDevice {
                id,
                name,
                is_input: false,
            });
        }
    }
    devices
}

/// Windows: parse `ffmpeg ... -list_devices true -f dshow -i dummy` output.
/// Audio devices look like `"Microphone (Realtek)" (audio)`.
pub fn parse_dshow_devices(text: &str) -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let Some(pos) = line.rfind("(audio)") else {
            continue;
        };
        let before = line[..pos].trim_end();
        // The name is the quoted string just before `(audio)`.
        let Some(inner) = before.strip_suffix('"') else {
            continue;
        };
        let Some(open) = inner.rfind('"') else { continue };
        let name = inner[open + 1..].to_string();
        if name.is_empty() {
            continue;
        }
        devices.push(AudioDevice {
            id: name.clone(),
            name,
            is_input: true,
        });
    }
    devices
}

/// macOS: parse `ffmpeg -f avfoundation -list_devices true -i ""` output.
/// Lines under `AVFoundation audio devices:` look like `[1] MacBook Pro Microphone`.
pub fn parse_avfoundation_devices(text: &str) -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    let mut in_audio = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.contains("AVFoundation video devices:") {
            in_audio = false;
            continue;
        }
        if trimmed.contains("AVFoundation audio devices:") {
            in_audio = true;
            continue;
        }
        if !in_audio {
            continue;
        }
        // Format: [AVFoundation indev @ 0x...] [1] Name
        let Some(rest) = line.rsplit_once(']').map(|(left, right)| {
            // `left` ends with the index bracket `[1`.
            let idx = left
                .rsplit_once('[')
                .map(|(_, i)| i.trim().to_string())
                .unwrap_or_default();
            (idx, right.trim())
        }) else {
            continue;
        };
        let (idx, name) = rest;
        if idx.parse::<u32>().is_ok() && !name.is_empty() {
            devices.push(AudioDevice {
                id: idx,
                name: name.to_string(),
                is_input: true,
            });
        }
    }
    devices
}

/// Linux: ALSA capture devices; when PulseAudio/PipeWire is present, its
/// sources come first because their names (`default`, `alsa_output...`)
/// work with `pactl` style tools and ALSA's pulse plugin.
#[cfg(target_os = "linux")]
fn list_linux(ffmpeg: &str) -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    // PulseAudio / PipeWire through pactl: `pactl list short sources`.
    if let Ok(out) = Command::new("pactl").args(["list", "short", "sources"]).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() >= 2 {
                    devices.push(AudioDevice {
                        id: cols[1].to_string(),
                        name: format!("{} (pulse)", cols[1]),
                        is_input: true,
                    });
                }
            }
        }
    }
    if let Ok(out) = Command::new("pactl").args(["list", "short", "sinks"]).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() >= 2 {
                    devices.push(AudioDevice {
                        id: cols[1].to_string(),
                        name: format!("{} (pulse)", cols[1]),
                        is_input: false,
                    });
                }
            }
        }
    }
    if let Ok(text) = std::fs::read_to_string("/proc/asound/pcm") {
        devices.extend(parse_proc_asound_pcm(&text));
    }
    let _ = ffmpeg;
    devices
}

#[cfg(target_os = "windows")]
fn list_windows(ffmpeg: &str) -> Vec<AudioDevice> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .output();
    match out {
        Ok(out) => parse_dshow_devices(&String::from_utf8_lossy(&out.stderr)),
        Err(_) => Vec::new(),
    }
}

#[cfg(target_os = "macos")]
fn list_macos(ffmpeg: &str) -> Vec<AudioDevice> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-f", "avfoundation", "-list_devices", "true", "-i", ""])
        .output();
    match out {
        Ok(out) => parse_avfoundation_devices(&String::from_utf8_lossy(&out.stderr)),
        Err(_) => Vec::new(),
    }
}

/// All audio devices of this system. `ffmpeg` is the executable used for
/// listing on Windows and macOS. Returns an empty list when no backend or no
/// device is present.
pub fn list_devices(ffmpeg: &str) -> Vec<AudioDevice> {
    #[cfg(target_os = "linux")]
    {
        list_linux(ffmpeg)
    }
    #[cfg(target_os = "windows")]
    {
        list_windows(ffmpeg)
    }
    #[cfg(target_os = "macos")]
    {
        list_macos(ffmpeg)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = ffmpeg;
        Vec::new()
    }
}

pub fn list_inputs(ffmpeg: &str) -> Vec<AudioDevice> {
    list_devices(ffmpeg).into_iter().filter(|d| d.is_input).collect()
}

pub fn list_outputs(ffmpeg: &str) -> Vec<AudioDevice> {
    list_devices(ffmpeg).into_iter().filter(|d| !d.is_input).collect()
}

/// Name of the default capture device for this system.
pub fn default_capture_device() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "0"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "default"
    }
}

/// Name of the default output device for this system.
pub fn default_output_device() -> &'static str {
    "default"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_asound_pcm() {
        let text = "\
00-00: ALC892 Analog : ALC892 Analog : playback 1 : capture 1
00-03: HDMI 0 : HDMI 0 : playback 1
01-00: USB Audio : USB Audio : capture 1
";
        let devices = parse_proc_asound_pcm(text);
        assert_eq!(devices.len(), 4);
        assert_eq!(
            devices[0],
            AudioDevice {
                id: "hw:0,0".into(),
                name: "ALC892 Analog (hw:0,0)".into(),
                is_input: true,
            }
        );
        assert_eq!(devices[1].id, "hw:0,0");
        assert!(!devices[1].is_input);
        assert_eq!(devices[2].id, "hw:0,3");
        assert_eq!(devices[3].id, "hw:1,0");
        assert!(devices[3].is_input);
        assert!(parse_proc_asound_pcm("garbage\n\n").is_empty());
    }

    #[test]
    fn parses_dshow_and_avfoundation_lists() {
        let dshow = "\
[dshow @ 0x1] \"Integrated Camera\" (video)
[dshow @ 0x1]   Alternative name \"@device_pnp_...\"
[dshow @ 0x1] \"Microphone (Realtek Audio)\" (audio)
[dshow @ 0x1]   Alternative name \"@device_cm_...\"
[dshow @ 0x1] \"Stereo Mix (Realtek Audio)\" (audio)
";
        let devices = parse_dshow_devices(dshow);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "Microphone (Realtek Audio)");
        assert!(devices[1].is_input);

        let avf = "\
[AVFoundation indev @ 0x1] AVFoundation video devices:
[AVFoundation indev @ 0x1] [0] FaceTime HD Camera
[AVFoundation indev @ 0x1] AVFoundation audio devices:
[AVFoundation indev @ 0x1] [0] MacBook Pro Microphone
[AVFoundation indev @ 0x1] [1] External USB Mic
";
        let devices = parse_avfoundation_devices(avf);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "0");
        assert_eq!(devices[0].name, "MacBook Pro Microphone");
        assert_eq!(devices[1].id, "1");
    }
}
