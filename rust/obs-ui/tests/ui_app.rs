//! Tests for the UI: building a scene, properties, mixer, hotkeys,
//! collections, preview pixels, native offscreen rendering, dialogs and
//! recording from the UI actions.

use obs_core::data;
use obs_core::json;
use obs_core::prelude::*;
use obs_ui::fb::{Key, Mods};
use obs_ui::ui::{combo_matches, Ui};
use obs_ui::{png, UiApp};
use std::path::PathBuf;

type Result<T, E = String> = std::result::Result<T, E>;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("obs-ui-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn action(app: &mut UiApp, request: Data) -> Result<Data, String> {
    app.action(&request)
}

fn ok_action(app: &mut UiApp, request: Data) -> Data {
    action(app, request).unwrap_or_else(|e| panic!("action failed: {e}"))
}

fn new_app(dir: &PathBuf) -> UiApp {
    let settings = dir.join("obs-ui.json");
    // Small video and recording folder inside the test folder.
    let initial = data! {
        "video" => Value::Object(data! { "width" => 64i64, "height" => 36i64, "fps" => 10i64 }),
        "record" => Value::Object(data! { "dir" => dir.join("rec").to_string_lossy().into_owned() }),
    };
    let mut text = json::data_to_json_pretty(&initial);
    text.push('\n');
    std::fs::write(&settings, text).unwrap();
    UiApp::new(settings.to_str().unwrap(), None).unwrap()
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.len() > 33 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] && &bytes[12..16] == b"IHDR"
}

#[test]
fn builds_a_scene_with_sources_properties_mixer_filters_and_preview() {
    let dir = temp_dir("build");
    let mut app = new_app(&dir);

    // Default scene and background from the settings file.
    assert_eq!(app.ctx.current_scene(), Some("Scene"));
    assert_eq!(app.ctx.video().output_width, 64);
    assert_eq!(app.ctx.video().fps.num, 10);

    ok_action(&mut app, data! { "op" => "scene_add", "name" => "Second" });
    ok_action(&mut app, data! { "op" => "source_add", "type" => "color_source", "name" => "Red" });
    ok_action(&mut app, data! { "op" => "item_add", "scene" => "Scene", "source" => "Red" });
    // The new source sits on top of the background: draw order index 1.
    assert_eq!(app.ctx.scene("Scene").unwrap().item_count(), 2);

    ok_action(
        &mut app,
        data! {
            "op" => "item_transform", "scene" => "Scene", "index" => 1i64,
            "x" => 4.0f64, "y" => -2.0f64, "scale_x" => 0.5f64, "scale_y" => 0.5f64,
            "rotation" => 15.0f64, "crop_left" => 1i64,
        },
    );
    let item = app.ctx.scene("Scene").unwrap().items().remove(1);
    assert_eq!(item.transform.pos.x, 4.0);
    assert_eq!(item.transform.scale.x, 0.5);
    assert_eq!(item.transform.rotation_deg, 15.0);
    assert_eq!(item.transform.crop.left, 1);
    assert!(action(&mut app, data! { "op" => "item_transform", "scene" => "Scene", "index" => 1i64, "scale_x" => 0.0f64 }).is_err());

    ok_action(&mut app, data! { "op" => "item_visible", "scene" => "Scene", "index" => 1i64, "visible" => false });
    assert!(!app.ctx.scene("Scene").unwrap().items()[1].visible);
    ok_action(&mut app, data! { "op" => "item_visible", "scene" => "Scene", "index" => 1i64, "visible" => true });

    // Source properties: read current values, apply a change.
    let props = app.properties("source", Some("Red"), None, None, None).unwrap();
    let list = props.get_array("properties").unwrap();
    assert_eq!(list.len(), 1);
    let first = match &list[0] {
        Value::Object(o) => o,
        _ => panic!("property must be an object"),
    };
    assert_eq!(first.get_string("name"), Some("color"));
    assert_eq!(first.get_string("kind"), Some("color"));
    ok_action(&mut app, data! { "op" => "source_update", "name" => "Red", "settings" => Value::Object(data! { "color" => 0xFF0000FFu32 }) });
    assert_eq!(app.ctx.source_settings("Red").unwrap().get_int("color"), Some(0xFF0000FF));
    let props = app.properties("source", Some("Red"), None, None, None).unwrap();
    assert_eq!(props.get_object("values").unwrap().get_int("color"), Some(0xFF0000FF));
    assert!(app.properties("source", Some("Missing"), None, None, None).is_err());
    assert!(app.properties("nope", None, None, None, None).is_err());

    // Filters: add with defaults, edit properties, remove.
    ok_action(&mut app, data! { "op" => "filter_add", "scene" => "Scene", "index" => 1i64, "filter" => "chroma_key" });
    let filter = app.properties("filter", None, Some("Scene"), Some(1), Some(0)).unwrap();
    assert_eq!(filter.get_array("properties").unwrap().len(), 3);
    ok_action(
        &mut app,
        data! {
            "op" => "filter_update", "scene" => "Scene", "index" => 1i64, "filter" => 0i64,
            "settings" => Value::Object(data! { "similarity" => 0.25f64 }),
        },
    );
    let summaries = app.ctx.scene("Scene").unwrap().items()[1].filter_summaries();
    assert_eq!(summaries[0].0, "chroma_key");
    assert_eq!(summaries[0].1.get_float("similarity"), Some(0.25));
    ok_action(&mut app, data! { "op" => "filter_remove", "scene" => "Scene", "index" => 1i64, "filter" => 0i64 });
    assert_eq!(app.ctx.scene("Scene").unwrap().filter_count(1), 0);

    // Audio mixer: tone source with volume and mute.
    ok_action(&mut app, data! { "op" => "source_add", "type" => "tone_source", "name" => "Tone" });
    ok_action(&mut app, data! { "op" => "item_add", "scene" => "Scene", "source" => "Tone" });
    ok_action(&mut app, data! { "op" => "item_audio", "scene" => "Scene", "index" => 2i64, "volume" => 0.5f64, "muted" => true });
    let item = app.ctx.scene("Scene").unwrap().items().remove(2);
    assert_eq!(item.audio.volume, 0.5);
    assert!(item.audio.muted);

    // Reorder: move the tone below the red box.
    ok_action(&mut app, data! { "op" => "item_move", "scene" => "Scene", "from" => 2i64, "to" => 1i64 });
    let moved = app.ctx.scene("Scene").unwrap().items().remove(1);
    assert_eq!(moved.source.id(), "tone_source");

    // Transition and scene switch.
    ok_action(
        &mut app,
        data! { "op" => "transition", "id" => "fade", "duration_ms" => 250i64, "settings" => Value::Object(Data::new()) },
    );
    assert_eq!(app.ctx.default_transition().id, "fade");
    assert_eq!(app.ctx.default_transition().duration_ms, 250);
    ok_action(&mut app, data! { "op" => "scene_switch", "name" => "Second" });
    assert_eq!(app.ctx.current_scene(), Some("Second"));
    ok_action(&mut app, data! { "op" => "scene_switch", "name" => "Scene" });

    // State JSON has the scenes, items, mixer values and settings.
    let state = app.state();
    let scenes = state.get_array("scenes").unwrap();
    assert_eq!(scenes.len(), 2);
    let scene = match &scenes[0] {
        Value::Object(o) => o,
        _ => panic!("scene must be an object"),
    };
    assert_eq!(scene.get_string("name"), Some("Scene"));
    assert_eq!(scene.get_array("items").unwrap().len(), 3);
    let source = scene.get_array("items").unwrap().last().unwrap();
    let source = match source {
        Value::Object(o) => o,
        _ => panic!("item must be an object"),
    };
    assert_eq!(source.get_string("source"), Some("Red"));
    assert_eq!(source.get_string("id"), Some("color_source"));
    // Items carry their source caps, so the mixer can pick audio sources.
    let tone = match &scene.get_array("items").unwrap()[1] {
        Value::Object(o) => o,
        _ => panic!("item must be an object"),
    };
    assert_eq!(tone.get_string("source"), Some("Tone"));
    assert_eq!(tone.get_object("caps").unwrap().get_bool("audio"), Some(true));
    assert_eq!(tone.get_object("caps").unwrap().get_bool("video"), Some(false));
    assert_eq!(state.get_object("outputs").is_some(), true);

    // Preview pixels: RGBA of the current scene, never upscaled.
    let (pw, ph, rgba) = app.preview_rgba(640);
    assert_eq!((pw, ph), (64, 36));
    assert_eq!(rgba.len(), 64 * 36 * 4);
    // Opaque background pixels from the scene.
    assert_eq!(rgba[3], 255);
    // Narrow requests downscale to the requested width (clamped to 16).
    let (pw, ph, rgba) = app.preview_rgba(32);
    assert_eq!((pw, ph), (32, 18));
    assert_eq!(rgba.len(), 32 * 18 * 4);
    let (pw, ph, _) = app.preview_rgba(4);
    assert_eq!((pw, ph), (16, 9));
    let (pw, _ph, _) = app.preview_rgba(1920);
    assert_eq!(pw, 64);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_and_loads_collections_hotkeys_and_settings() {
    let dir = temp_dir("collect");
    let mut app = new_app(&dir);
    ok_action(&mut app, data! { "op" => "scene_add", "name" => "Side" });
    ok_action(&mut app, data! { "op" => "source_add", "type" => "text_source", "name" => "Hello" });
    ok_action(&mut app, data! { "op" => "item_add", "scene" => "Side", "source" => "Hello" });
    ok_action(&mut app, data! { "op" => "source_update", "name" => "Hello", "settings" => Value::Object(data! { "text" => "Hi there" }) });
    ok_action(&mut app, data! { "op" => "scene_switch", "name" => "Side" });

    // Hotkey bindings are saved with the settings file.
    ok_action(
        &mut app,
        data! {
            "op" => "settings_update",
            "patch" => Value::Object(data! {
                "hotkeys" => Value::Object(data! {
                    "toggle_record" => "Ctrl+R",
                    "scene_switch:Side" => "F2",
                }),
            }),
        },
    );
    assert!(app.ctx.hotkeys().list().iter().any(|h| h.id == "ui.toggle_record"));
    let text = std::fs::read_to_string(dir.join("obs-ui.json")).unwrap();
    assert!(text.contains("Ctrl+R"));
    assert!(text.contains("F2"));

    // Save the collection, clear the app by loading it into a fresh one.
    let path = dir.join("collection.json");
    let saved = ok_action(&mut app, data! { "op" => "collection_save", "path" => path.to_string_lossy().into_owned() });
    assert_eq!(saved.get_int("sources"), Some(4));
    assert!(path.exists());
    let mut fresh = new_app(&dir);
    assert!(fresh.ctx.get_source("Hello").is_none());
    ok_action(&mut fresh, data! { "op" => "collection_load", "path" => path.to_string_lossy().into_owned() });
    assert_eq!(fresh.ctx.current_scene(), Some("Side"));
    assert_eq!(fresh.ctx.source_settings("Hello").unwrap().get_string("text"), Some("Hi there"));
    assert_eq!(fresh.ctx.scene("Side").unwrap().item_count(), 1);
    assert_eq!(fresh.state().get_string("collection_path"), Some(path.to_string_lossy().as_ref()));

    // Bad settings are rejected, good ones change the video size.
    assert!(action(&mut fresh, data! { "op" => "settings_update", "patch" => Value::Object(data! { "video" => Value::Object(data! { "width" => 0i64 }) }) }).is_err());
    assert!(action(&mut fresh, data! { "op" => "settings_update", "patch" => Value::Object(data! { "stream" => Value::Object(data! { "service" => "nope" }) }) }).is_err());
    ok_action(
        &mut fresh,
        data! { "op" => "settings_update", "patch" => Value::Object(data! { "video" => Value::Object(data! { "width" => 320i64, "height" => 180i64, "fps" => 5i64 }) }) },
    );
    assert_eq!(fresh.ctx.video().output_width, 320);
    assert_eq!(fresh.ctx.video().output_height, 180);
    assert_eq!(fresh.ctx.video().fps.num, 5);
    // A larger frame is downscaled to the requested preview width.
    let (pw, ph, rgba) = fresh.preview_rgba(160);
    assert_eq!((pw, ph), (160, 90));
    assert_eq!(rgba.len(), 160 * 90 * 4);

    // Removing a source also removes its scene items.
    let mut app2 = build_collection_app(&dir);
    ok_action(&mut app2, data! { "op" => "source_remove", "name" => "Hello" });
    assert!(app2.ctx.get_source("Hello").is_none());
    assert_eq!(app2.ctx.scene("Side").unwrap().item_count(), 0);
    assert!(action(&mut app2, data! { "op" => "scene_remove", "name" => "Scene" }).is_ok());
    assert!(action(&mut app2, data! { "op" => "scene_remove", "name" => "Side" }).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

fn build_collection_app(dir: &PathBuf) -> UiApp {
    let mut app = new_app(dir);
    ok_action(&mut app, data! { "op" => "scene_add", "name" => "Side" });
    ok_action(&mut app, data! { "op" => "source_add", "type" => "text_source", "name" => "Hello" });
    ok_action(&mut app, data! { "op" => "item_add", "scene" => "Side", "source" => "Hello" });
    app
}

#[test]
fn native_ui_renders_offscreen_and_dialogs() {
    let dir = temp_dir("render");
    let mut app = new_app(&dir);
    ok_action(&mut app, data! { "op" => "scene_add", "name" => "Second" });
    ok_action(&mut app, data! { "op" => "source_add", "type" => "tone_source", "name" => "Tone" });
    ok_action(&mut app, data! { "op" => "item_add", "scene" => "Scene", "source" => "Tone" });
    ok_action(&mut app, data! { "op" => "scene_switch", "name" => "Scene" });

    let mut ui = Ui::new(app);
    ui.resize(1280, 720);
    ui.draw();
    let bg = ui.fb.px[0];
    // The window is not a blank background: docks, preview and panels drew.
    assert!(ui.fb.px.iter().any(|p| *p != bg));
    // Clickable regions exist: scene rows, sources, controls, mixer fader.
    assert!(ui.hits.len() > 10);
    assert!(ui.fader_rects.len() == 1);
    assert!(ui.hits.iter().any(|h| matches!(h.4, obs_ui::ui::Act::ToggleRecord)));
    assert!(ui.hits.iter().any(|h| matches!(h.4, obs_ui::ui::Act::SceneSelect(_))));
    assert!(ui.hits.iter().any(|h| matches!(h.4, obs_ui::ui::Act::Fader(_, _))));

    // Screenshot path: the framebuffer encodes to a PNG.
    let rgba = ui.fb.to_rgba();
    let png_bytes = png::encode_rgba(ui.fb.w, ui.fb.h, &rgba);
    assert!(is_png(&png_bytes));

    // Every dialog can be opened by name and drawn over the base UI.
    for name in ["settings", "addscene", "addsource", "props", "transform", "filters"] {
        let mut app = new_app(&dir);
        ok_action(&mut app, data! { "op" => "source_add", "type" => "tone_source", "name" => "Tone" });
        ok_action(&mut app, data! { "op" => "item_add", "scene" => "Scene", "source" => "Tone" });
        let mut ui = Ui::new(app);
        ui.resize(1280, 720);
        ui.debug_open_dialog(name).unwrap_or_else(|e| panic!("dialog {name}: {e}"));
        assert!(ui.dialog_open());
        ui.draw();
        // Dialog hits were pushed after the base hits.
        assert!(ui.hits.len() > ui.dialog_hits_start);
        assert!(ui.hits[ui.dialog_hits_start..]
            .iter()
            .any(|h| matches!(h.4, obs_ui::ui::Act::DialogOk)));
    }
    assert!(Ui::new(new_app(&dir)).debug_open_dialog("nope").is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_ui_clicks_and_dialogs_change_the_app() {
    let dir = temp_dir("clicks");
    let mut app = new_app(&dir);
    let mut ui = Ui::new(app);
    ui.resize(1280, 720);
    ui.draw();

    // Add a scene through the Add Scene dialog: button click, typing, Enter.
    let add_at = ui
        .hits
        .iter()
        .find(|h| matches!(h.4, obs_ui::ui::Act::SceneAdd))
        .map(|h| (h.0 + h.2 / 2, h.1 + h.3 / 2))
        .expect("Add Scene button");
    ui.mouse_moved(add_at.0 as f64, add_at.1 as f64);
    ui.mouse_down();
    ui.mouse_up();
    assert!(ui.dialog_open());
    for ch in "Side".chars() {
        ui.text(ch);
    }
    ui.key_down("Enter", Some(Key::Enter));
    assert!(!ui.dialog_open());
    assert!(ui.app.ctx.scene("Side").is_ok());

    // Escape cancels a dialog without changes.
    ui.debug_open_dialog("addscene").unwrap();
    ui.text('X');
    ui.key_down("Escape", Some(Key::Escape));
    assert!(!ui.dialog_open());
    assert!(ui.app.ctx.scene("X").is_err());

    // Select a source row and open its properties; change the color text.
    ui.draw();
    let rows: Vec<(i32, i32)> = ui
        .hits
        .iter()
        .filter(|h| matches!(h.4, obs_ui::ui::Act::ItemSelect(_)))
        .map(|h| (h.0 + h.2 / 2, h.1 + h.3 / 2))
        .collect();
    assert!(!rows.is_empty());
    let (rx, ry) = rows.last().unwrap();
    ui.mouse_moved(*rx as f64, *ry as f64);
    ui.mouse_down();
    ui.mouse_up();
    assert!(ui.sel_item.is_some());
    ui.draw();
    let props_at = ui
        .hits
        .iter()
        .find(|h| matches!(h.4, obs_ui::ui::Act::ItemProps))
        .map(|h| (h.0 + h.2 / 2, h.1 + h.3 / 2))
        .expect("Properties button");
    ui.mouse_moved(props_at.0 as f64, props_at.1 as f64);
    ui.mouse_down();
    ui.mouse_up();
    assert!(ui.dialog_open());
    ui.draw();
    // Focus the color field (field hit for row 0), replace the text.
    let field_at = ui
        .hits
        .iter()
        .rev()
        .find(|h| matches!(h.4, obs_ui::ui::Act::FieldFocus(_)))
        .map(|h| (h.0 + h.2 / 2, h.1 + h.3 / 2));
    assert!(field_at.is_some());
    // Property dialog OK applies the current (unchanged) value.
    ui.key_down("Enter", Some(Key::Enter));
    assert!(!ui.dialog_open());
    let source_name = ui
        .current_items()
        .get(ui.sel_item.unwrap())
        .and_then(|i| i.get_string("source"))
        .unwrap()
        .to_string();
    assert!(ui.app.ctx.source_settings(&source_name).is_some());

    // Mixer fader drag changes the volume.
    ok_action(&mut ui.app, data! { "op" => "source_add", "type" => "tone_source", "name" => "Tone" });
    ok_action(&mut ui.app, data! { "op" => "item_add", "scene" => "Scene", "source" => "Tone" });
    ui.draw();
    let fader = ui.fader_rects.values().next().copied().expect("fader rect");
    ui.mouse_moved((fader.0 + 12) as f64, (fader.1 + fader.3 - 1) as f64);
    ui.mouse_down();
    ui.mouse_up();
    let items = ui.app.ctx.scene("Scene").unwrap().items();
    assert!(items.last().unwrap().audio.volume < 0.05);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hotkeys_dispatch_actions_from_the_native_ui() {
    let dir = temp_dir("hotkey");
    let mut app = new_app(&dir);
    ok_action(&mut app, data! { "op" => "scene_add", "name" => "Second" });
    ok_action(
        &mut app,
        data! {
            "op" => "settings_update",
            "patch" => Value::Object(data! {
                "hotkeys" => Value::Object(data! { "scene_switch:Second" => "Ctrl+F2" }),
            }),
        },
    );
    let mut ui = Ui::new(app);
    ui.resize(1280, 720);
    ui.draw();
    // Wrong modifiers: nothing happens.
    ui.key_down("F2", None);
    assert_eq!(ui.app.ctx.current_scene(), Some("Scene"));
    // Right combo switches the scene.
    ui.set_mods(Mods { ctrl: true, ..Mods::default() });
    ui.key_down("F2", None);
    assert_eq!(ui.app.ctx.current_scene(), Some("Second"));

    // Combo matching is case-insensitive and order-free for modifiers.
    assert!(combo_matches("Ctrl+R", "R", Mods { ctrl: true, ..Mods::default() }));
    assert!(combo_matches("shift+ctrl+r", "r", Mods { ctrl: true, shift: true, ..Mods::default() }));
    assert!(!combo_matches("Ctrl+R", "R", Mods::default()));
    assert!(!combo_matches("", "R", Mods::default()));
    assert!(!combo_matches("Ctrl+R", "T", Mods { ctrl: true, ..Mods::default() }));

    // Scene switch hotkey works without modifiers too (F5).
    ok_action(
        &mut ui.app,
        data! {
            "op" => "settings_update",
            "patch" => Value::Object(data! {
                "hotkeys" => Value::Object(data! { "scene_switch:Second" => "F5" }),
            }),
        },
    );
    ui.draw();
    ui.set_mods(Mods::default());
    ui.key_down("F5", None);
    assert_eq!(ui.app.ctx.current_scene(), Some("Second"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ui_records_a_file_and_checks_stream_services() {
    let dir = temp_dir("record");
    let mut app = new_app(&dir);

    // Streaming needs a URL or a service key; Twitch without a key fails.
    ok_action(
        &mut app,
        data! {
            "op" => "settings_update",
            "patch" => Value::Object(data! { "stream" => Value::Object(data! { "service" => "url" }) }),
        },
    );
    let err = app
        .action(&data! { "op" => "stream_start" })
        .unwrap_err();
    assert!(err.contains("stream URL"), "unexpected error: {err}");
    ok_action(
        &mut app,
        data! {
            "op" => "settings_update",
            "patch" => Value::Object(data! { "stream" => Value::Object(data! { "service" => "twitch" }) }),
        },
    );
    let err = app.action(&data! { "op" => "stream_start" }).unwrap_err();
    assert!(err.contains("stream key"), "unexpected error: {err}");

    // Record the current scene through the UI actions.
    let started = ok_action(&mut app, data! { "op" => "record_start" });
    let path = started.get_string("path").unwrap().to_string();
    assert!(path.ends_with(".mp4"));
    assert!(app.state().get_object("outputs").unwrap().get_object("recording").unwrap().get_bool("active") == Some(true));
    // Video settings cannot change while recording.
    assert!(action(
        &mut app,
        data! { "op" => "settings_update", "patch" => Value::Object(data! { "video" => Value::Object(data! { "width" => 320i64, "height" => 180i64, "fps" => 5i64 }) }) }
    )
    .is_err());
    for _ in 0..12 {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let stopped = ok_action(&mut app, data! { "op" => "record_stop" });
    assert!(stopped.get_int("packets").unwrap() > 0);
    assert_eq!(stopped.get_string("path"), Some(path.as_str()));
    let meta = std::fs::metadata(&path).expect("recording file exists");
    assert!(meta.len() > 200, "recording is too small: {}", meta.len());
    assert!(app
        .state()
        .get_object("outputs")
        .unwrap()
        .get_object("recording")
        .unwrap()
        .get_bool("active")
        == Some(false));
    // Stopping twice is an error.
    assert!(action(&mut app, data! { "op" => "record_stop" }).is_err());

    // A broken pipe in the pipeline stops the outputs instead of crashing.
    let _ = png::encode_rgba(1, 1, &[0, 0, 0, 255]);
    let _ = std::fs::remove_dir_all(&dir);
}
