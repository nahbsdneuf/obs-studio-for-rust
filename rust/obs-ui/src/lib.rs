//! Graphical frontend for the Rust OBS remake. Counterpart of the Qt
//! frontend in `frontend/`.
//!
//! The window is a native desktop window drawn by Rust itself: `winit`
//! opens the window, `softbuffer` hands the pixels to the operating system
//! and everything inside (docks, preview, mixer, dialogs) is drawn on the
//! CPU into a `Fb` framebuffer by `ui.rs` / `ui_view.rs`. There is no web
//! page, no server and no browser. On low-end machines the software path
//! keeps memory and CPU use low.
//!
//! - left docks: Scenes and Sources (add, remove, show/hide, order,
//!   properties, filters, transform);
//! - center: preview of the current scene;
//! - bottom: audio mixer (vertical faders, meters, mute), scene transitions
//!   and controls;
//! - status bar: live/record timers and video format;
//! - dialogs built from `Source::properties` / `Filter::properties`;
//! - settings (video, audio, recording, replay, streaming, transition,
//!   collection, hotkeys) and hotkey bindings saved with the settings;
//! - recording (`ffmpeg_recording`), streaming (`ffmpeg_stream` with the
//!   services from `obs-services`) and the replay buffer (`ffmpeg_replay`).
//!
//! `obs ui --screenshot <PATH>` draws the window offscreen to a PNG, so the
//! layout can be checked on machines without a display.

pub mod app;
pub mod fb;
pub mod native;
pub mod png;
pub mod ui;
pub mod ui_view;

pub use app::UiApp;
pub use ui::Ui;

pub const UI_HELP: &str = "\
obs ui [OPTIONS] - native graphical frontend (desktop window)

    --settings <PATH>   Settings file (default obs-ui.json in the current
                        folder): video/audio, recording, streaming, replay,
                        hotkeys
    --collection <PATH> Scene collection to load at start (saved in the
                        settings as the current collection)
    --screenshot <PATH> Do not open a window: draw the window at 1280x720
                        into a PNG file and exit
    --ui-dialog <NAME>  With --screenshot: open this dialog first
                        (settings, addscene, addsource, props, transform,
                        filters)
    --help              Show this help

The window shows the OBS-like layout: Scenes and Sources docks on the left,
the scene preview in the center, the Audio Mixer, Scene Transitions and
Controls below, and a status bar at the bottom.";

/// Run the native UI: open the window, or write a PNG with `--screenshot`.
pub fn run(args: &[String]) -> Result<(), String> {
    let mut settings_path = "obs-ui.json".to_string();
    let mut collection: Option<String> = None;
    let mut screenshot: Option<String> = None;
    let mut dialog: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--settings" => {
                i += 1;
                settings_path = args
                    .get(i)
                    .ok_or("missing value for --settings")?
                    .clone();
            }
            "--collection" => {
                i += 1;
                collection = Some(
                    args.get(i)
                        .ok_or("missing value for --collection")?
                        .clone(),
                );
            }
            "--screenshot" => {
                i += 1;
                screenshot = Some(
                    args.get(i)
                        .ok_or("missing value for --screenshot")?
                        .clone(),
                );
            }
            "--ui-dialog" => {
                i += 1;
                dialog = Some(
                    args.get(i)
                        .ok_or("missing value for --ui-dialog")?
                        .clone(),
                );
            }
            "--help" | "-h" => {
                println!("{UI_HELP}");
                return Ok(());
            }
            other => {
                return Err(format!(
                    "unknown ui option `{other}`; run `obs ui --help`"
                ))
            }
        }
        i += 1;
    }

    let app = UiApp::new(&settings_path, collection.as_deref())?;
    let mut ui = Ui::new(app);

    if let Some(path) = screenshot {
        ui.resize(1280, 720);
        if let Some(name) = dialog {
            ui.debug_open_dialog(&name)?;
        }
        ui.draw();
        let rgba = ui.fb.to_rgba();
        let png = png::encode_rgba(ui.fb.w, ui.fb.h, &rgba);
        std::fs::write(&path, png).map_err(|e| format!("cannot write screenshot `{path}`: {e}"))?;
        println!(
            "wrote screenshot {path} ({}x{})",
            ui.fb.w, ui.fb.h
        );
        return Ok(());
    }
    if let Some(name) = dialog {
        return Err(format!(
            "--ui-dialog `{name}` needs --screenshot <PATH>"
        ));
    }

    native::run(ui, "OBS Studio (Rust remake)")
}
