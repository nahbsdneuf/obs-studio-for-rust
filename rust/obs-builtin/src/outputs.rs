//! Built-in outputs: count packets (`NullOutput`) or write packets to a file
//! (`FileOutput`).

use obs_core::prelude::*;
use std::fs::File;
use std::io::{BufWriter, Write};

/// Magic bytes at the start of a file written by `FileOutput`.
pub const FILE_MAGIC: &[u8; 8] = b"OBSRAW01";

/// Header layout: magic (8), width (u32), height (u32), fps num (u32),
/// fps den (u32), color format id (u32). All values are little endian.
pub const FILE_HEADER_LEN: usize = 28;

/// Discards packets and counts them.
pub struct NullOutput {
    encoder: String,
    packets: u64,
    bytes: u64,
}

impl NullOutput {
    pub fn new() -> Self {
        Self {
            encoder: String::new(),
            packets: 0,
            bytes: 0,
        }
    }

    pub fn packets(&self) -> u64 {
        self.packets
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl Default for NullOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl Output for NullOutput {
    fn id(&self) -> &'static str {
        "obs_null_output"
    }

    fn start(&mut self, _video: &VideoInfo, _audio: &AudioInfo, encoder: &str) -> Result<()> {
        self.encoder = encoder.to_string();
        self.packets = 0;
        self.bytes = 0;
        Ok(())
    }

    fn on_packet(&mut self, packet: &Packet) -> Result<()> {
        self.packets += 1;
        self.bytes += packet.data.len() as u64;
        Ok(())
    }

    fn stop(&mut self) {}
}

/// Writes a raw stream to disk: a 28-byte header, then one packet's bytes
/// after another. Settings key: `path`.
pub struct FileOutput {
    path: String,
    writer: Option<BufWriter<File>>,
    frames: u64,
}

impl FileOutput {
    pub fn new() -> Self {
        Self {
            path: String::new(),
            writer: None,
            frames: 0,
        }
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }
}

impl Default for FileOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl Output for FileOutput {
    fn id(&self) -> &'static str {
        "obs_file"
    }

    fn update(&mut self, settings: &Data) {
        if let Some(path) = settings.get_string("path") {
            self.path = path.to_string();
        }
    }

    fn start(&mut self, info: &VideoInfo, _audio: &AudioInfo, _encoder: &str) -> Result<()> {
        if self.path.is_empty() {
            return Err(ObsError::InvalidSettings(
                "obs_file needs a \"path\" setting".to_string(),
            ));
        }
        let file = File::create(&self.path)?;
        let mut writer = BufWriter::new(file);
        writer.write_all(FILE_MAGIC)?;
        writer.write_all(&info.output_width.to_le_bytes())?;
        writer.write_all(&info.output_height.to_le_bytes())?;
        writer.write_all(&info.fps.num.to_le_bytes())?;
        writer.write_all(&info.fps.den.to_le_bytes())?;
        writer.write_all(&info.format.id().to_le_bytes())?;
        self.writer = Some(writer);
        self.frames = 0;
        Ok(())
    }

    fn on_packet(&mut self, packet: &Packet) -> Result<()> {
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| ObsError::InvalidSettings("obs_file is not started".to_string()))?;
        writer.write_all(&packet.data)?;
        self.frames += 1;
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut writer) = self.writer.take() {
            let _ = writer.flush();
        }
    }
}
