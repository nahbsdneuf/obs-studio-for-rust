//! End-to-end check: scene -> render -> raw encoder -> file output.

use obs_builtin::outputs::{FILE_HEADER_LEN, FILE_MAGIC};
use obs_builtin::{self, register};
use obs_core::data;
use obs_core::prelude::*;
use obs_media::ColorFormat;

#[test]
fn records_scene_to_raw_file() {
    let mut ctx = OBSContext::new(VideoInfo::new(4, 4, Fps::new_unchecked(10, 1)));
    register(&mut ctx);
    {
        let video = ctx.video();
        assert_eq!(video.fps.num, 10);
        assert_eq!(video.format, ColorFormat::Rgba);
    }

    let scene_src = ctx.create_scene("Scene").unwrap();
    let bg = ctx
        .create_source("color_source", "Background", &data! { "color" => 0x102030FFu32 })
        .unwrap();
    let box_src = ctx
        .create_source("color_source", "Box", &data! { "color" => 0xFF0000FFu32 })
        .unwrap();
    let scene = scene_src.as_scene().unwrap();
    scene.add_source(bg, Transform::default());
    scene.add_source(box_src, Transform::default().with_scale(0.5, 0.5));

    let path = std::env::temp_dir().join(format!("obs_rs_test_{}.raw", std::process::id()));
    let settings = data! { "path" => path.to_str().unwrap() };
    ctx.start_output("record", "obs_file", "obs_raw", "Scene", &settings)
        .unwrap();
    for _ in 0..2 {
        ctx.tick_video().unwrap();
    }
    let stopped = ctx.stop_output("record").unwrap();
    assert_eq!(stopped.packets, 2);
    assert_eq!(stopped.bytes, 2 * 4 * 4 * 4);

    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert_eq!(&bytes[..8], FILE_MAGIC);
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 4);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 4);
    assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 10);
    assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), ColorFormat::Rgba.id());
    assert_eq!(bits::len(&bytes), FILE_HEADER_LEN + 2 * 4 * 4 * 4);

    // First frame, pixel (0,0): background only. Pixel (2,2): red box.
    let frame0 = &bytes[FILE_HEADER_LEN..FILE_HEADER_LEN + 64];
    assert_eq!(&frame0[0..4], &[0x10, 0x20, 0x30, 0xFF]);
    let center = (2 * 4 + 2) * 4;
    assert_eq!(&frame0[center..center + 4], &[0xFF, 0, 0, 0xFF]);
    // And the last pixel (3,3) is again background (outside the 0.5 scale box).
    assert_eq!(&frame0[60..64], &[0x10, 0x20, 0x30, 0xFF]);

    // Second frame repeats the same picture (timestamp differs in the packet).
    assert_eq!(&bytes[FILE_HEADER_LEN + 64..FILE_HEADER_LEN + 128], frame0);
}

mod bits {
    pub fn len(bytes: &[u8]) -> usize {
        bytes.len()
    }
}
